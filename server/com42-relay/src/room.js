// CallRoom: one Durable Object per room slug. Holds the room's chat relay (messages until every intended recipient
// has them, at most MESSAGE_TTL), its files, membership, bans, and the live call state (peers, waiting room,
// WebRTC signals, annotations — memory only). Every method receives the caller's verified identity (`auth`) from the
// Worker; ids in request bodies never decide who the caller is.
//
// Principals: "u:<sub>" for a login.dannie.cc account, "g:<id>" for a guest holding a room token.

import { DurableObject } from "cloudflare:workers";
import {
  FILE_CHUNK_CHARS,
  MAX_FILE_BYTES,
  MAX_RECEIPTS,
  MAX_ROOM_FILE_BYTES,
  MAX_MESSAGE_CHARS,
  MAX_ROOM_MESSAGES,
  MAX_STROKES, REJOIN_WINDOW,
  MAX_SYSTEM_NOTES,
  MESSAGE_TTL,
  PEER_STALE,
  LOST_PEER_WINDOW,
  ABSENT_CREATOR_TTL,
  CALL_RESTORE_WINDOW,
  CALL_SAVE_INTERVAL,
  RECEIPT_TTL,
  ROOM_IDLE_TTL,
  ROOM_TOKEN_LIMIT,
  ROOM_TOKEN_TTL,
  SYSTEM_NOTE_TTL,
  UNCLAIMED_FILE_TTL,
  WAITING_STALE,
  HOUR,
} from "./constants.js";
import { AuthError, cleanName, issueRoomToken, randomId, sameHex, sha256Hex, verifyRoomToken } from "./auth.js";

const UUID = "[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}";
const DM_RE = new RegExp(`^dm-(${UUID})-(${UUID})$`);
const SAVED_RE = new RegExp(`^saved-(${UUID})$`);
const RANK = { sent: 1, delivered: 2, read: 3 };
const STATUS = { 1: "sent", 2: "delivered", 3: "read" };

/** A direct-message room `dm-<subA>-<subB>` or Saved Messages `saved-<sub>` admits only its own accounts. */
export function privateRoomMembers(slug) {
  const dm = DM_RE.exec(slug);
  if (dm) return [`u:${dm[1]}`, `u:${dm[2]}`];
  const saved = SAVED_RE.exec(slug);
  if (saved) return [`u:${saved[1]}`];
  return null;
}

/** The id clients see: the account `sub` for people signed in, `g:<id>` for guests. */
export function publicId(principal) {
  return principal.startsWith("u:") ? principal.slice(2) : principal;
}

function fail(status, error, extra = {}) {
  return { ok: false, status, error, ...extra };
}

function hhmm(ms) {
  const d = new Date(ms);
  return `${String(d.getUTCHours()).padStart(2, "0")}:${String(d.getUTCMinutes()).padStart(2, "0")}`;
}

function cleanId(raw, max = 64) {
  return String(raw || "").replace(/[^a-zA-Z0-9_-]/g, "").slice(0, max);
}

export class CallRoom extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.clock = () => Date.now();
    this.loaded = false;
    this.meta = null;            // { slug, creator, hostKeyHash, hostName, waitingRoom, createdAt, lastActivity, savedActivity }
    this.members = new Map();    // principal -> { p, name, kind, joinedAt, lastSeen, ok?: let into the call or the chat, no?: declined }
    this.bans = new Map();       // principal -> { name, at }
    this.messages = new Map();   // id -> message (stored as "msg:<id>")
    this.receipts = new Map();   // id -> { sender, to, acks, status, updatedAt } (stored in "receipts")
    this.files = new Map();      // fileId -> meta (stored as "filemeta:<id>")
    this.notes = [];             // system notes, memory only
    this.seq = 0;
    // Live call. Peers and rights are also kept in "call", so a restart of this object does not end the call.
    this.peers = new Map();      // peerId -> { peerId, principal, name, lastSeen, sharingScreen, micMuted, camOff }
    this.waiting = new Map();    // peerId -> { peerId, principal, name, lastSeen, requestedAt, micMuted, camOff }
    this.rejected = new Set();
    this.signals = new Map();      // peerId -> [{ n, id?, from, to, type, payload }], kept until the poll confirms n
    this.signalNo = 0;
    this.signalIds = new Set();    // ids of recent signals, against repeated requests
    this.strokes = [];
    this.strokesRev = 1;           // grows with every change of the drawing
    this.noDraw = new Set();       // principals who may neither draw nor erase in this call
    this.drawLocked = false;       // only moderators draw
    this.dropped = new Map();      // principal -> when an admitted peer was lost without leaving
    this.lost = new Map();         // peerId -> { principal, at }: silent peers whose media may still flow
    this.callDirty = false;
    this.callSaved = 0;
    this.endedForAll = false;
    this.hostPeerId = null;
    this.hostHasJoined = false;
    this.wasActive = false;
    this.closed = false;
    this.tokenBuckets = new Map();
  }

  // ---------- storage ----------

  async ensureLoaded(slug) {
    if (this.loaded) {
      if (slug && !this.meta.slug) this.meta.slug = slug;
      return;
    }
    // Contents of attached files ("file:…") stay on the disk: a room may hold far more of them than fits in memory.
    const all = new Map([...await this.ctx.storage.list({ end: "file:" }), ...await this.ctx.storage.list({ start: "file;" })]);
    let meta = all.get("meta");
    if (!meta && all.size) {
      // Data of the old relay (messages acked by the first reader, files without owners, host secrets in clear)
      // is discarded rather than migrated.
      await this.ctx.storage.deleteAll();
      all.clear();
    }
    const now = this.clock();
    this.meta = meta || { slug: slug || "", creator: "", hostKeyHash: "", hostName: "", waitingRoom: true,
      createdAt: now, lastActivity: now, savedActivity: 0 };
    if (slug && !this.meta.slug) this.meta.slug = slug;
    for (const [k, v] of Object.entries(all.get("members") || {})) this.members.set(k, v);
    for (const [k, v] of Object.entries(all.get("bans") || {})) this.bans.set(k, v);
    for (const [k, v] of Object.entries(all.get("receipts") || {})) this.receipts.set(k, v);
    for (const [key, value] of all) {
      if (key.startsWith("msg:")) {
        this.messages.set(value.id, value);
        this.seq = Math.max(this.seq, value.seq || 0);
      } else if (key.startsWith("filemeta:")) {
        this.files.set(value.fileId, value);
      }
    }
    const priv = privateRoomMembers(this.meta.slug);
    if (priv) for (const p of priv) if (!this.members.has(p)) this.members.set(p, { p, name: "", kind: "user", joinedAt: now, lastSeen: 0 });
    this.restoreCall(all.get("call"));
    this.loaded = true;
  }

  /** The call as it was before this object restarted. Its peers get a fresh chance to poll; an old record only keeps rights. */
  restoreCall(c) {
    if (!c) return;
    const now = this.clock();
    this.hostHasJoined = !!c.hostHasJoined;
    this.endedForAll = !!c.endedForAll;
    this.closed = !!c.closed;
    this.drawLocked = !!c.drawLocked;
    for (const p of c.noDraw || []) this.noDraw.add(p);
    for (const [p, at] of c.dropped || []) if (now - at < REJOIN_WINDOW) this.dropped.set(p, at);
    if (now - c.at < CALL_RESTORE_WINDOW) {
      for (const p of c.peers || []) this.peers.set(p.peerId, { ...p, lastSeen: now });
      this.hostPeerId = this.peers.has(c.hostPeerId) ? c.hostPeerId : null;
      this.wasActive = this.peers.size > 0;
    } else if (now - c.at < REJOIN_WINDOW) {
      for (const p of c.peers || []) this.dropped.set(p.principal, c.at);
    }
  }

  async saveCall() {
    this.callDirty = false;
    this.callSaved = this.clock();
    await this.ctx.storage.put("call", { at: this.callSaved, hostHasJoined: this.hostHasJoined, hostPeerId: this.hostPeerId,
      endedForAll: this.endedForAll, closed: this.closed, drawLocked: this.drawLocked, noDraw: [...this.noDraw],
      dropped: [...this.dropped], peers: [...this.peers.values()] });
  }

  async saveMeta() { await this.ctx.storage.put("meta", this.meta); }
  async saveMembers() { await this.ctx.storage.put("members", Object.fromEntries(this.members)); }
  async saveBans() { await this.ctx.storage.put("bans", Object.fromEntries(this.bans)); }
  async saveReceipts() {
    // The oldest receipts of messages that are gone make room for new ones.
    let extra = this.receipts.size - MAX_RECEIPTS;
    if (extra > 0) for (const id of [...this.receipts.keys()]) {
      if (extra <= 0) break;
      if (!this.messages.has(id)) { this.receipts.delete(id); extra--; }
    }
    await this.ctx.storage.put("receipts", Object.fromEntries(this.receipts));
  }

  async touch() {
    const now = this.clock();
    this.meta.lastActivity = now;
    if (now - (this.meta.savedActivity || 0) > HOUR) {
      this.meta.savedActivity = now;
      await this.saveMeta();
      await this.scheduleAlarm();
    }
  }

  nextAlarmTime() {
    const times = [this.meta.lastActivity + ROOM_IDLE_TTL];
    for (const m of this.messages.values()) times.push(m.expiresAt);
    for (const f of this.files.values()) if (!f.messageId) times.push(f.uploadedAt + UNCLAIMED_FILE_TTL);
    for (const r of this.receipts.values()) times.push(r.updatedAt + RECEIPT_TTL);
    for (const mem of this.members.values()) if (mem.kind === "guest") times.push(mem.lastSeen + ROOM_TOKEN_TTL);
    return Math.min(...times);
  }

  async scheduleAlarm() {
    const next = Math.max(this.nextAlarmTime(), this.clock() + 1000);
    const current = await this.ctx.storage.getAlarm();
    if (current === null || next < current || current < this.clock()) await this.ctx.storage.setAlarm(next);
  }

  /** Retention: expired messages and their files, unclaimed files, old receipts, lapsed guests, idle rooms. */
  async alarm() {
    await this.ensureLoaded();
    await this.sweep();
  }

  async sweep() {
    const now = this.clock();
    if (now - this.meta.lastActivity >= ROOM_IDLE_TTL) {
      await this.ctx.storage.deleteAll();
      this.resetMemory();
      return { deletedRoom: true };
    }
    for (const m of [...this.messages.values()]) if (m.expiresAt <= now) await this.deleteMessage(m.id);
    for (const f of [...this.files.values()]) {
      if (!f.messageId && f.uploadedAt + UNCLAIMED_FILE_TTL <= now) await this.purgeFile(f.fileId);
    }
    let receiptsChanged = false;
    for (const [id, r] of this.receipts) {
      if (r.updatedAt + RECEIPT_TTL <= now && !this.messages.has(id)) { this.receipts.delete(id); receiptsChanged = true; }
    }
    if (receiptsChanged) await this.saveReceipts();
    for (const mem of [...this.members.values()]) {
      if (mem.kind === "guest" && mem.lastSeen + ROOM_TOKEN_TTL <= now) await this.dropMember(mem.p, false);
    }
    await this.saveMembers();
    await this.scheduleAlarm();
    return { deletedRoom: false };
  }

  resetMemory() {
    this.loaded = false;
    this.meta = null;
    this.members.clear();
    this.bans.clear();
    this.messages.clear();
    this.receipts.clear();
    this.files.clear();
    this.notes = [];
    this.peers.clear();
    this.waiting.clear();
    this.signals.clear();
    this.signalIds.clear();
    this.dropped.clear();
    this.lost.clear();
    this.resetDrawing();
    this.hostPeerId = null;
    this.hostHasJoined = false;
    this.wasActive = false;
    this.callDirty = false;
  }

  // ---------- identity and membership ----------

  isHost(principal) {
    return Boolean(this.meta.creator) && principal === this.meta.creator;
  }

  /** May this principal use the room at all? */
  accessError(principal) {
    const priv = privateRoomMembers(this.meta.slug);
    if (priv && !priv.includes(principal)) return fail(403, "not_a_member");
    if (this.bans.has(principal)) return fail(403, "banned");
    return null;
  }

  /** Checks access and records the caller as a member; members are the intended recipients of new messages. */
  async enter(auth) {
    const err = this.accessError(auth.principal);
    if (err) return err;
    const now = this.clock();
    const existing = this.members.get(auth.principal);
    if (existing) {
      const changed = (auth.name && existing.name !== auth.name) || now - existing.lastSeen > HOUR;
      existing.lastSeen = now;
      if (auth.name) existing.name = auth.name;
      if (changed) await this.saveMembers();
    } else {
      this.members.set(auth.principal, { p: auth.principal, name: auth.name || "", kind: auth.kind, joinedAt: now, lastSeen: now });
      await this.saveMembers();
    }
    if (!this.chatShut(auth.principal)) await this.takeHeldMessages(auth.principal);
    await this.touch();
    return null;
  }

  /** Messages sent while nobody else was in the room wait for the first person who may read them. */
  async takeHeldMessages(principal) {
    let opened = false;
    for (const m of this.messages.values()) {
      if (!m.open || m.senderId === principal) continue;
      m.open = false;
      m.to = [principal];
      m.pending = [principal];
      const r = this.receipts.get(m.id);
      if (r) r.to = [principal];
      await this.ctx.storage.put(`msg:${m.id}`, m);
      opened = true;
    }
    if (opened) await this.saveReceipts();
  }

  /**
   * A room's chat is open to whoever holds the link until the host turns someone away. A declined person is then shut
   * out, and because a guest can return under a new identity, so is every new guest nobody has let into the call.
   */
  chatShut(principal) {
    if (this.isHost(principal) || privateRoomMembers(this.meta.slug)) return false;
    const m = this.members.get(principal);
    if (!m || m.ok) return false;
    return !!m.no || (!!this.meta.guarded && m.kind === "guest");
  }

  async enterChat(auth) {
    const err = await this.enter(auth);
    if (err) return err;
    return this.chatShut(auth.principal) ? fail(403, "not_admitted") : null;
  }

  /** From now on new guests need the host's approval for the chat too. People already in the room keep it. */
  async guardChat(except) {
    if (this.meta.guarded || privateRoomMembers(this.meta.slug)) return;
    const waiting = new Set([...this.waiting.values()].map(w => w.principal));
    for (const m of this.members.values()) if (m.p !== except && !waiting.has(m.p) && !m.no) m.ok = true;
    this.meta.guarded = true;
    await this.saveMeta();
    await this.saveMembers();
  }

  /** Declined: no more messages, and those only this person was to get wait for someone else. */
  async shutOut(principal) {
    const m = this.members.get(principal);
    if (!m || m.ok || this.isHost(principal)) return;
    m.no = true;
    let changed = false;
    for (const msg of this.messages.values()) {
      if (msg.senderId === principal || !msg.to.includes(principal)) continue;
      msg.to = msg.to.filter(p => p !== principal);
      msg.pending = msg.pending.filter(p => p !== principal);
      const r = this.receipts.get(msg.id);
      if (r) { r.to = r.to.filter(p => p !== principal); delete r.acks[principal]; changed = true; }
      if (msg.to.length === 0) msg.open = true;
      if (msg.to.length && msg.pending.length === 0) await this.deleteMessage(msg.id);
      else await this.ctx.storage.put(`msg:${msg.id}`, msg);
    }
    if (changed) await this.saveReceipts();
    await this.guardChat(principal);
    await this.saveMembers();
  }

  async letIn(principal) {
    const m = this.members.get(principal);
    if (!m || (m.ok && !m.no)) return;
    m.ok = true;
    delete m.no;
    await this.saveMembers();
    await this.takeHeldMessages(principal);
  }

  /** Removes a member from the room and from every pending delivery; messages nobody else waits for are deleted. */
  async dropMember(principal, persist = true) {
    this.members.delete(principal);
    for (const m of [...this.messages.values()]) {
      if (!m.pending.includes(principal)) continue;
      m.pending = m.pending.filter(p => p !== principal);
      if (m.pending.length === 0) await this.deleteMessage(m.id);
      else await this.ctx.storage.put(`msg:${m.id}`, m);
    }
    for (const [id, p] of [...this.peers]) {
      if (p.principal === principal) this.kickPeer(id, "removed", "");
    }
    this.dropped.delete(principal);
    for (const [id, l] of [...this.lost]) if (l.principal === principal) this.lost.delete(id);
    this.callDirty = true;
    for (const [id, w] of [...this.waiting]) if (w.principal === principal) { this.waiting.delete(id); this.rejected.add(id); }
    if (persist) await this.saveMembers();
  }

  tokenRateLimited(ip) {
    const now = this.clock();
    const key = ip || "unknown";
    const list = (this.tokenBuckets.get(key) || []).filter(t => now - t < ROOM_TOKEN_LIMIT.window);
    if (list.length >= ROOM_TOKEN_LIMIT.count) { this.tokenBuckets.set(key, list); return true; }
    list.push(now);
    this.tokenBuckets.set(key, list);
    return false;
  }

  /**
   * Room token: a signed-in caller (account) gets one for its own account; otherwise a still valid room token keeps
   * its holder, the room's host key gives the creator's identity, and anyone else becomes a new guest.
   */
  async resolveTokenPrincipal(slug, account, body) {
    if (account) return { principal: `u:${account.sub}`, name: account.name || cleanName(body.name), kind: "user" };
    if (body.roomToken) {
      try {
        const t = await verifyRoomToken(this.env, body.roomToken, slug, this.clock());
        return { principal: t.principal, name: cleanName(body.name) || t.name, kind: t.principal.startsWith("u:") ? "user" : "guest" };
      } catch (_) { /* expired or foreign: continue as below */ }
    }
    if (body.hostKey && this.meta.creator && this.meta.hostKeyHash
        && sameHex(await sha256Hex(String(body.hostKey)), this.meta.hostKeyHash)) {
      const c = this.meta.creator;
      return { principal: c, name: cleanName(body.name) || this.members.get(c)?.name || "", kind: c.startsWith("u:") ? "user" : "guest" };
    }
    return { principal: `g:${randomId(9)}`, name: cleanName(body.name), kind: "guest" };
  }

  /** Becomes creator when the room has none; records the host key (SHA-256 only). */
  async claimIfUnowned(principal, hostKey) {
    if (privateRoomMembers(this.meta.slug)) return;
    if (!this.meta.creator) {
      this.meta.creator = principal;
      if (hostKey) this.meta.hostKeyHash = await sha256Hex(String(hostKey).slice(0, 200));
      await this.saveMeta();
    } else if (this.meta.creator === principal && hostKey && !this.meta.hostKeyHash) {
      this.meta.hostKeyHash = await sha256Hex(String(hostKey).slice(0, 200));
      await this.saveMeta();
    }
  }

  async issueToken(slug, account, body = {}, ip = "") {
    await this.ensureLoaded(slug);
    if (this.tokenRateLimited(ip)) return fail(429, "rate_limited");
    const who = await this.resolveTokenPrincipal(slug, account, body);
    const err = await this.enter(who);
    if (err) return err;
    if (body.hostKey) await this.claimIfUnowned(who.principal, body.hostKey);
    let issued;
    try {
      issued = await issueRoomToken(this.env, { slug, principal: who.principal, name: who.name }, this.clock());
    } catch (e) {
      if (e instanceof AuthError) return fail(e.status, e.code);
      throw e;
    }
    return { ok: true, token: issued.token, expiresAt: issued.expiresAt, principal: publicId(who.principal),
      isHost: this.isHost(who.principal) };
  }

  /** The organizer registers the room: first caller becomes its creator (host); later calls only update settings. */
  async createRoom(slug, auth, account, body = {}, ip = "") {
    await this.ensureLoaded(slug);
    let who = auth;
    let token = null;
    if (!who) {
      const res = await this.issueToken(slug, null, body, ip);
      if (!res.ok) return res;
      token = { token: res.token, expiresAt: res.expiresAt };
      who = { principal: res.principal.startsWith("g:") ? res.principal : `u:${res.principal}` };
    } else {
      const err = await this.enter(auth);
      if (err) return err;
    }
    await this.claimIfUnowned(who.principal, body.hostKey || body.hostToken);
    const isHost = this.isHost(who.principal);
    if (isHost) {
      if (typeof body.waitingRoom === "boolean") this.meta.waitingRoom = body.waitingRoom;
      if (body.hostName) this.meta.hostName = cleanName(body.hostName);
      this.closed = false;
      await this.saveMeta();
    }
    return { ok: true, isHost, waitingRoom: this.meta.waitingRoom, ...(token ? { roomToken: token.token, expiresAt: token.expiresAt } : {}) };
  }

  // ---------- chat ----------

  visibleTo(m, principal) {
    return m.senderId === principal || m.to.includes(principal);
  }

  publicMessage(m) {
    const r = this.receipts.get(m.id);
    const reactions = {};
    for (const [emoji, list] of Object.entries(m.reactors || {})) reactions[emoji] = list.map(x => x.n);
    return {
      id: m.id, sender: m.sender, senderId: publicId(m.senderId), senderKind: m.senderId.startsWith("u:") ? "user" : "guest",
      body: m.body, timestampISO: m.timestampISO, createdAt: m.createdAt, expiresAt: m.expiresAt, isSystem: false,
      replyToId: m.replyToId, replyPreview: m.replyPreview, attachmentName: m.attachmentName, fileId: m.fileId,
      fileSize: m.fileSize, deliveryStatus: r ? r.status : "sent", reactions,
    };
  }

  pruneNotes() {
    const now = this.clock();
    this.notes = this.notes.filter(n => now - n.createdAt < SYSTEM_NOTE_TTL).slice(-MAX_SYSTEM_NOTES);
  }

  /** `code` and `names` let clients show the note in their own language; `body` is the English text. */
  pushSystem(code, names, body) {
    const now = this.clock();
    this.notes.push({ id: crypto.randomUUID(), sender: "COM42", body, code, names, timestampISO: hhmm(now), createdAt: now,
      isSystem: true });
    this.pruneNotes();
  }

  chatFor(principal) {
    this.pruneNotes();
    const list = [...this.messages.values()].filter(m => this.visibleTo(m, principal))
      .sort((a, b) => a.seq - b.seq).map(m => this.publicMessage(m));
    return [...list, ...this.notes].sort((a, b) => a.createdAt - b.createdAt);
  }

  receiptsFor(principal) {
    const out = {};
    for (const [id, r] of this.receipts) if (r.sender === principal) out[id] = r.status;
    return out;
  }

  async send(slug, auth, body = {}) {
    await this.ensureLoaded(slug);
    const err = await this.enterChat(auth);
    if (err) return err;
    const text = String(body.body || "").trim().slice(0, MAX_MESSAGE_CHARS);
    const fileId = body.fileId ? cleanId(body.fileId) : "";
    if (!text && !fileId) return fail(400, "empty_message");
    const id = body.id ? cleanId(body.id) : crypto.randomUUID();
    if (!id) return fail(400, "bad_id");
    const existing = this.messages.get(id);
    if (existing) {
      if (existing.senderId !== auth.principal) return fail(409, "id_taken");
      return { ok: true, message: this.publicMessage(existing) };
    }
    if (this.receipts.has(id)) return fail(409, "id_taken");
    let file = null;
    if (fileId) {
      file = this.files.get(fileId);
      if (!file || file.uploader !== auth.principal || file.messageId) return fail(400, "unknown_file");
    }
    const now = this.clock();
    const to = [...this.members.keys()].filter(p => p !== auth.principal && !this.bans.has(p) && !this.chatShut(p));
    const msg = {
      id, seq: ++this.seq, sender: auth.name || cleanName(body.sender) || "", senderId: auth.principal,
      body: text, timestampISO: hhmm(now), createdAt: now, expiresAt: now + MESSAGE_TTL,
      replyToId: body.replyToId ? cleanId(body.replyToId) : undefined,
      replyPreview: body.replyPreview ? String(body.replyPreview).slice(0, 120) : undefined,
      attachmentName: file ? file.fileName : (body.attachmentName ? String(body.attachmentName).slice(0, 140) : undefined),
      fileId: file ? fileId : undefined,
      fileSize: file ? file.size : undefined,
      to, pending: [...to], open: to.length === 0, reactors: {},
    };
    if (auth.kind === "user" && !auth.name && body.sender) msg.sender = cleanName(body.sender);
    this.messages.set(id, msg);
    await this.ctx.storage.put(`msg:${id}`, msg);
    if (file) { file.messageId = id; await this.ctx.storage.put(`filemeta:${fileId}`, file); }
    this.receipts.set(id, { sender: auth.principal, to, acks: {}, status: "sent", updatedAt: now });
    await this.saveReceipts();
    await this.evictOverflow();
    await this.scheduleAlarm();
    return { ok: true, message: this.publicMessage(msg) };
  }

  async evictOverflow() {
    if (this.messages.size <= MAX_ROOM_MESSAGES) return;
    const ordered = [...this.messages.values()].sort((a, b) => a.seq - b.seq);
    for (const m of ordered.slice(0, this.messages.size - MAX_ROOM_MESSAGES)) await this.deleteMessage(m.id);
  }

  async deleteMessage(id) {
    const m = this.messages.get(id);
    if (!m) return false;
    this.messages.delete(id);
    await this.ctx.storage.delete(`msg:${id}`);
    if (m.fileId) await this.purgeFile(m.fileId);
    return true;
  }

  async ack(slug, auth, body = {}) {
    await this.ensureLoaded(slug);
    const err = await this.enterChat(auth);
    if (err) return err;
    const rank = RANK[body.status] || RANK.delivered;
    const ids = Array.isArray(body.messageIds) ? body.messageIds.slice(0, 500).map(x => cleanId(x)) : [];
    let purged = 0, updated = 0;
    const now = this.clock();
    for (const id of ids) {
      const r = this.receipts.get(id);
      const m = this.messages.get(id);
      const recipients = r ? r.to : (m ? m.to : []);
      if (!recipients.includes(auth.principal)) continue;
      if (r) {
        r.acks[auth.principal] = Math.max(r.acks[auth.principal] || 1, rank);
        const ranks = r.to.map(p => r.acks[p] || 1);
        r.status = STATUS[Math.min(...ranks)] || "sent";
        r.updatedAt = now;
        updated++;
      }
      if (m && rank >= RANK.delivered && m.pending.includes(auth.principal)) {
        m.pending = m.pending.filter(p => p !== auth.principal);
        if (m.pending.length === 0) { await this.deleteMessage(id); purged++; }
        else await this.ctx.storage.put(`msg:${id}`, m);
      }
    }
    if (updated) await this.saveReceipts();
    return { ok: true, status: STATUS[rank], purgedCount: purged };
  }

  async react(slug, auth, body = {}) {
    await this.ensureLoaded(slug);
    const err = await this.enterChat(auth);
    if (err) return err;
    const m = this.messages.get(cleanId(body.messageId));
    if (!m || !this.visibleTo(m, auth.principal)) return fail(404, "not_found");
    const emoji = String(body.emoji || "").slice(0, 16);
    if (!emoji) return fail(400, "bad_request");
    const list = m.reactors[emoji] || [];
    const idx = list.findIndex(x => x.p === auth.principal);
    if (idx >= 0) list.splice(idx, 1);
    else list.push({ p: auth.principal, n: auth.name || cleanName(body.actor) || "" });
    if (list.length) m.reactors[emoji] = list; else delete m.reactors[emoji];
    await this.ctx.storage.put(`msg:${m.id}`, m);
    return { ok: true, reactions: this.publicMessage(m).reactions };
  }

  /** Only the author, or the room's host, may delete a message. */
  async deleteMsg(slug, auth, body = {}) {
    await this.ensureLoaded(slug);
    const err = await this.enterChat(auth);
    if (err) return err;
    const id = cleanId(body.messageId);
    const m = this.messages.get(id);
    if (!m) return fail(404, "not_found");
    if (m.senderId !== auth.principal && !this.isHost(auth.principal)) return fail(403, "forbidden");
    await this.deleteMessage(id);
    this.receipts.delete(id);
    await this.saveReceipts();
    return { ok: true };
  }

  // ---------- files ----------

  async storeFile(slug, auth, body = {}) {
    await this.ensureLoaded(slug);
    const err = await this.enterChat(auth);
    if (err) return err;
    const fileId = cleanId(body.fileId) || crypto.randomUUID();
    const b64 = String(body.dataBase64 || "").replace(/\s+/g, "");
    if (!b64) return fail(400, "empty_file");
    const size = Math.floor(b64.length * 3 / 4) - (b64.endsWith("==") ? 2 : b64.endsWith("=") ? 1 : 0);
    if (size > MAX_FILE_BYTES) return fail(413, "file_too_large");
    const existing = this.files.get(fileId);
    if (existing) {
      if (existing.uploader !== auth.principal || existing.messageId) return fail(409, "id_taken");
      await this.purgeFile(fileId);
    }
    let stored = size;
    for (const f of this.files.values()) stored += f.size || 0;
    if (stored > MAX_ROOM_FILE_BYTES) return fail(413, "room_storage_full");
    const totalChunks = Math.ceil(b64.length / FILE_CHUNK_CHARS);
    for (let i = 0; i < totalChunks; i++) {
      await this.ctx.storage.put(`file:${fileId}:${i}`, b64.slice(i * FILE_CHUNK_CHARS, (i + 1) * FILE_CHUNK_CHARS));
    }
    const meta = {
      fileId, uploader: auth.principal, messageId: null, totalChunks, size, uploadedAt: this.clock(),
      fileName: String(body.fileName || "file").replace(/[\/\\]/g, "_").slice(0, 140),
      mimeType: String(body.mimeType || "application/octet-stream").slice(0, 100),
    };
    this.files.set(fileId, meta);
    await this.ctx.storage.put(`filemeta:${fileId}`, meta);
    await this.scheduleAlarm();
    return { ok: true, fileId, sizeBytes: size };
  }

  async fetchFile(slug, auth, rawId) {
    await this.ensureLoaded(slug);
    const err = await this.enterChat(auth);
    if (err) return err;
    const fileId = cleanId(rawId);
    const meta = this.files.get(fileId);
    if (!meta) return fail(404, "not_found");
    const m = meta.messageId ? this.messages.get(meta.messageId) : null;
    const allowed = meta.uploader === auth.principal || (m && m.to.includes(auth.principal));
    if (!allowed) return fail(404, "not_found");
    let b64 = "";
    for (let i = 0; i < meta.totalChunks; i++) {
      const part = await this.ctx.storage.get(`file:${fileId}:${i}`);
      if (typeof part === "string") b64 += part;
    }
    return { ok: true, fileId, fileName: meta.fileName, mimeType: meta.mimeType, dataBase64: b64 };
  }

  async purgeFile(fileId) {
    const meta = this.files.get(fileId) || await this.ctx.storage.get(`filemeta:${fileId}`);
    this.files.delete(fileId);
    if (!meta) return;
    const keys = [`filemeta:${fileId}`];
    for (let i = 0; i < meta.totalChunks; i++) keys.push(`file:${fileId}:${i}`);
    for (let i = 0; i < keys.length; i += 128) await this.ctx.storage.delete(keys.slice(i, i + 128));
  }

  // ---------- host moderation of the room (not only the call) ----------

  resolveTarget(body) {
    if (body.targetPeerId) {
      const p = this.peers.get(body.targetPeerId) || this.waiting.get(body.targetPeerId);
      return p ? p.principal : "";
    }
    const t = String(body.target || "").trim();
    if (/^[ug]:[A-Za-z0-9_-]{1,64}$/.test(t)) return t.startsWith("u:") ? `u:${t.slice(2).toLowerCase()}` : t;
    if (/^[a-z0-9_-]{1,64}$/i.test(t)) return `u:${t.toLowerCase()}`;
    return "";
  }

  async hostAction(slug, auth, body, fn) {
    await this.ensureLoaded(slug);
    const err = await this.enter(auth);
    if (err) return err;
    if (!this.isHost(auth.principal)) return fail(403, "host_only");
    const target = this.resolveTarget(body || {});
    if (!target) return fail(400, "unknown_target");
    if (target === auth.principal) return fail(400, "cannot_target_self");
    return fn(target);
  }

  /** Host: remove someone from the room's chat (and call). They may come back by link unless banned. */
  async removeMember(slug, auth, body) {
    return this.hostAction(slug, auth, body, async (target) => {
      const name = this.members.get(target)?.name || "";
      await this.dropMember(target);
      this.pushSystem("removed_from_room", [name], name ? `${name} was removed from the room` : "A participant was removed from the room");
      return { ok: true, removed: publicId(target) };
    });
  }

  /** Host: ban — removed now, refused room tokens, joining and posting later. A banned guest's link stays valid for
   *  others, so banning a guest also turns the waiting room on (a guest could return under a new guest identity). */
  async ban(slug, auth, body) {
    return this.hostAction(slug, auth, body, async (target) => {
      const name = this.members.get(target)?.name || "";
      this.bans.set(target, { name, at: this.clock() });
      await this.saveBans();
      if (target.startsWith("g:")) await this.guardChat(target);
      await this.dropMember(target);
      if (target.startsWith("g:") && !this.meta.waitingRoom) { this.meta.waitingRoom = true; await this.saveMeta(); }
      this.pushSystem("banned", [name], name ? `${name} was banned from the room` : "A participant was banned from the room");
      return { ok: true, banned: publicId(target), waitingRoom: this.meta.waitingRoom };
    });
  }

  async unban(slug, auth, body) {
    return this.hostAction(slug, auth, body, async (target) => {
      this.bans.delete(target);
      await this.saveBans();
      return { ok: true };
    });
  }

  async listMembers(slug, auth) {
    await this.ensureLoaded(slug);
    const err = await this.enterChat(auth);
    if (err) return err;
    const host = this.isHost(auth.principal);
    const members = [...this.members.values()].map(m => ({ id: publicId(m.p), kind: m.kind, name: m.name,
      isHost: this.isHost(m.p) }));
    return { ok: true, isHost: host, hostId: this.meta.creator ? publicId(this.meta.creator) : null, members,
      bans: host ? [...this.bans].map(([p, b]) => ({ id: publicId(p), name: b.name, at: b.at })) : [] };
  }

  // ---------- live call ----------

  ownsPeer(peerId, principal) {
    const p = this.peers.get(peerId) || this.waiting.get(peerId);
    return Boolean(p && p.principal === principal);
  }

  canModerateCall(actorPeerId, principal) {
    const actor = this.peers.get(actorPeerId);
    if (!actor || actor.principal !== principal) return false;
    return this.isHost(principal) || this.hostPeerId === null || this.hostPeerId === actorPeerId;
  }

  /** Numbers grow with the clock, so they keep growing after a restart of this object. */
  addSignal(sig) {
    const n = this.signalNo = Math.max(this.signalNo + 1, this.clock());
    const q = this.signals.get(sig.to) || [];
    q.push({ n, ...sig });
    this.signals.set(sig.to, q.slice(-200));
  }

  kickPeer(peerId, type, by) {
    this.addSignal({ from: "", to: peerId, type: type === "removed" ? "kicked" : type, payload: JSON.stringify({ by }) });
    this.lost.delete(peerId);
    this.callDirty = true;
    const kicked = this.peers.get(peerId);
    if (kicked) this.dropped.delete(kicked.principal);
    this.peers.delete(peerId);
    if (this.hostPeerId === peerId) this.hostPeerId = null;
  }

  pruneStale() {
    const now = this.clock();
    const before = this.peers.size;
    let hostTimedOut = false;
    for (const [id, p] of this.peers) {
      if (now - p.lastSeen > PEER_STALE) {
        if (id === this.hostPeerId) hostTimedOut = true;
        this.dropped.set(p.principal, now);
        this.lost.set(id, { principal: p.principal, at: now });
        this.callDirty = true;
        this.peers.delete(id);
        this.signals.delete(id);
      }
    }
    for (const [id, l] of this.lost) if (now - l.at > LOST_PEER_WINDOW) this.lost.delete(id);
    for (const [id, w] of this.waiting) if (now - w.lastSeen > WAITING_STALE) this.waiting.delete(id);
    if (hostTimedOut) {
      this.hostPeerId = null;
      if (this.peers.size > 0) this.pushSystem("host_left", [], "The host left — everyone in the call now has equal rights.");
    }
    if (before > 0 && this.peers.size === 0 && this.waiting.size === 0 && this.wasActive) {
      this.wasActive = false;
      this.closed = true;
      this.hostPeerId = null;
      this.resetDrawing();
      this.pushSystem("call_ended", [], "The call ended: everyone left.");
    }
  }

  setStrokes(list) {
    this.strokes = list;
    this.strokesRev = Math.max(this.strokesRev + 1, this.clock());
  }

  resetDrawing() {
    this.setStrokes([]);
    this.noDraw.clear();
    this.drawLocked = false;
    this.callDirty = true;
  }

  /** The drawing is common: strokes have no owner. Moderators can stop anyone from drawing and erasing. */
  canDraw(p) {
    if (this.isHost(p.principal)) return true;
    if (this.noDraw.has(p.principal)) return false;
    // Without a host everyone has equal rights, so the lock holds only while there is one.
    return !this.drawLocked || !this.hostPeerId || this.hostPeerId === p.peerId;
  }

  peerView(p) {
    return { peerId: p.peerId, name: p.name, lastSeen: p.lastSeen, sharingScreen: p.sharingScreen, micMuted: p.micMuted,
      camOff: p.camOff, isHost: this.isHost(p.principal), canDraw: this.canDraw(p) };
  }

  waitingView(w) {
    return { peerId: w.peerId, name: w.name, lastSeen: w.lastSeen, requestedAt: w.requestedAt };
  }

  /**
   * A guest who opened an unregistered room is recognised only by that browser tab. When the tab is gone and the call is
   * empty, the next person becomes the host: otherwise nobody could ever let anyone in.
   */
  async replaceAbsentCreator(principal) {
    const c = this.meta.creator;
    if (!c || !c.startsWith("g:") || c === principal || this.meta.hostKeyHash || this.peers.size) return false;
    const seen = Math.max(this.members.get(c)?.lastSeen || 0, this.dropped.get(c) || 0);
    if (this.clock() - seen < ABSENT_CREATOR_TTL) return false;
    if (this.members.get(principal)?.no) return false;
    this.meta.creator = principal;
    this.meta.hostName = "";
    await this.saveMeta();
    return true;
  }

  async join(slug, auth, body = {}) {
    await this.ensureLoaded(slug);
    const err = await this.enter(auth);
    if (err) return err;
    this.pruneStale();
    const peerId = cleanId(body.peerId);
    if (!peerId) return fail(400, "bad_peer");
    const other = this.peers.get(peerId) || this.waiting.get(peerId);
    if (other && other.principal !== auth.principal) return fail(409, "peer_taken");
    const name = auth.name || cleanName(body.sender) || "";
    const priv = privateRoomMembers(slug);
    if (!priv && !this.meta.creator && this.peers.size === 0) {
      this.meta.creator = auth.principal;
      await this.saveMeta();
    }
    await this.replaceAbsentCreator(auth.principal);
    const isHost = this.isHost(auth.principal);
    const hostNotYetArrived = Boolean(this.meta.creator && !this.hostHasJoined && !isHost);
    const now = this.clock();
    // Someone already let in, whose connection was lost, returns without asking again.
    const returning = now - (this.dropped.get(auth.principal) ?? -Infinity) < REJOIN_WINDOW;
    const requiresApproval = !priv && !isHost && !returning && (hostNotYetArrived || this.meta.waitingRoom);
    if (requiresApproval) {
      this.rejected.delete(peerId);
      this.waiting.set(peerId, { peerId, principal: auth.principal, name, lastSeen: now, requestedAt: now,
        micMuted: !!body.micMuted, camOff: !!body.camOff });
      return { ok: true, status: "waiting", hostPresent: this.hostPeerId !== null, hostName: this.meta.hostName,
        waitingRoom: this.meta.waitingRoom };
    }
    await this.letIn(auth.principal);
    this.closed = false;
    this.endedForAll = false;
    this.dropped.delete(auth.principal);
    this.lost.delete(peerId);
    const resumed = this.peers.has(peerId);
    this.wasActive = true;
    this.waiting.delete(peerId);
    this.rejected.delete(peerId);
    if (isHost) {
      this.hostPeerId = peerId;
      this.hostHasJoined = true;
      if (name) this.meta.hostName = name;
    }
    this.peers.set(peerId, { peerId, principal: auth.principal, name, lastSeen: now, sharingScreen: false,
      micMuted: !!body.micMuted, camOff: !!body.camOff });
    await this.saveCall();
    if (!resumed) this.pushSystem(isHost ? "host_joined" : "joined", [name], isHost ? `${name} joined as the host` : `${name} joined the call`);
    return { ok: true, status: "admitted", peers: [...this.peers.values()].map(p => this.peerView(p)),
      waiting: this.canModerateCall(peerId, auth.principal) ? [...this.waiting.values()].map(w => this.waitingView(w)) : [],
      hostPeerId: this.hostPeerId, isHost, waitingRoom: this.meta.waitingRoom };
  }

  async admit(slug, auth, body = {}) {
    await this.ensureLoaded(slug);
    const err = await this.enter(auth);
    if (err) return err;
    this.pruneStale();
    if (!this.canModerateCall(body.actorId, auth.principal)) return fail(403, "host_only");
    const actor = this.peers.get(body.actorId);
    const admitOne = async (id, w) => {
      await this.letIn(w.principal);
      this.callDirty = true;
      this.waiting.delete(id);
      this.peers.set(id, { peerId: id, principal: w.principal, name: w.name, lastSeen: this.clock(), sharingScreen: false,
        micMuted: !!w.micMuted, camOff: !!w.camOff });
    };
    if (body.admitAll) {
      let count = 0;
      for (const [id, w] of [...this.waiting]) { await admitOne(id, w); count++; }
      if (count) this.pushSystem("admitted_all", [actor.name, String(count)], `${actor.name} let everyone in (${count}).`);
      return { ok: true, admitted: count };
    }
    const w = this.waiting.get(body.targetId);
    if (!w) return fail(404, "not_waiting");
    if (body.allow !== false) {
      await admitOne(body.targetId, w);
      this.pushSystem("admitted", [actor.name, w.name], `${actor.name} let ${w.name} in.`);
    } else {
      this.waiting.delete(body.targetId);
      this.rejected.add(body.targetId);
      await this.shutOut(w.principal);
      this.pushSystem("declined", [actor.name, w.name], `${actor.name} declined ${w.name}.`);
    }
    return { ok: true };
  }

  async setWaitingRoom(slug, auth, body = {}) {
    await this.ensureLoaded(slug);
    const err = await this.enter(auth);
    if (err) return err;
    this.pruneStale();
    if (!this.canModerateCall(body.actorId, auth.principal)) return fail(403, "host_only");
    this.meta.waitingRoom = !!body.enabled;
    await this.saveMeta();
    return { ok: true, waitingRoom: this.meta.waitingRoom };
  }

  async status(slug, auth, body = {}) {
    await this.ensureLoaded(slug);
    const err = await this.enter(auth);
    if (err) return err;
    const p = this.peers.get(body.peerId);
    if (!p || p.principal !== auth.principal) return fail(403, "not_your_peer");
    p.lastSeen = this.clock();
    if (typeof body.sharingScreen === "boolean") {
      if (p.sharingScreen && !body.sharingScreen) this.setStrokes([]);
      p.sharingScreen = body.sharingScreen;
    }
    if (body.newSource === true && p.sharingScreen) this.setStrokes([]);   // marks belong to the previous picture
    if (typeof body.micMuted === "boolean") p.micMuted = body.micMuted;
    if (typeof body.camOff === "boolean") p.camOff = body.camOff;
    this.callDirty = true;
    return { ok: true };
  }

  async moderate(slug, auth, body = {}) {
    await this.ensureLoaded(slug);
    const err = await this.enter(auth);
    if (err) return err;
    this.pruneStale();
    if (!this.canModerateCall(body.actorId, auth.principal)) return fail(403, "host_only");
    if (body.action === "draw_lock" || body.action === "draw_unlock") {
      this.drawLocked = body.action === "draw_lock";
      this.callDirty = true;
      return { ok: true, drawLocked: this.drawLocked };
    }
    const actor = this.peers.get(body.actorId);
    const target = this.peers.get(body.targetId);
    const gone = !target && body.action === "kick" && this.lost.get(body.targetId);
    if (gone && !this.isHost(gone.principal)) {   // silent for a moment, but could return without approval
      this.dropped.delete(gone.principal);
      this.kickPeer(body.targetId, "kicked", actor.name);
      return { ok: true };
    }
    if (!target || body.actorId === body.targetId) return fail(404, "not_found");
    // In a call without its host, nobody may act on the room's creator.
    if (this.isHost(target.principal) && !this.isHost(auth.principal)) return fail(403, "host_only");
    const payload = JSON.stringify({ by: actor.name });
    if (body.action === "kick") {
      this.kickPeer(body.targetId, "kicked", actor.name);
      this.pushSystem("kicked", [actor.name, target.name], `${actor.name} removed ${target.name} from the call.`);
      return { ok: true };
    }
    if (body.action === "draw_off" || body.action === "draw_on") {
      if (body.action === "draw_off") this.noDraw.add(target.principal);
      else this.noDraw.delete(target.principal);
      this.callDirty = true;
      return { ok: true };
    }
    if (body.action === "force_mute") {
      target.micMuted = true;
      this.callDirty = true;
      this.addSignal({ from: body.actorId, to: body.targetId, type: "force_mute", payload });
      return { ok: true };
    }
    if (body.action === "stop_share") {
      target.sharingScreen = false;
      this.callDirty = true;
      this.addSignal({ from: body.actorId, to: body.targetId, type: "stop_share", payload });
      return { ok: true };
    }
    return fail(400, "unknown_action");
  }

  async leave(slug, auth, body = {}) {
    await this.ensureLoaded(slug);
    const err = await this.enter(auth);
    if (err) return err;
    const peerId = body.peerId;
    if (!this.ownsPeer(peerId, auth.principal)) return { ok: true, hostPeerId: this.hostPeerId };
    if (this.waiting.has(peerId)) { this.waiting.delete(peerId); return { ok: true, hostPeerId: this.hostPeerId }; }
    const leaver = this.peers.get(peerId)?.name || "";
    const allowEndForAll = body.endForAll && (this.isHost(auth.principal) || this.hostPeerId === null || this.hostPeerId === peerId);
    if (allowEndForAll) {
      for (const id of this.peers.keys()) {
        if (id === peerId) continue;
        this.addSignal({ from: peerId, to: id, type: "room_closed", payload: "{}" });
      }
      for (const id of this.waiting.keys()) this.rejected.add(id);
      this.peers.clear();
      this.waiting.clear();
      this.hostPeerId = null;
      this.wasActive = false;
      this.closed = true;
      this.endedForAll = true;
      this.dropped.clear();
      this.lost.clear();
      this.resetDrawing();
      this.pushSystem("ended_for_all", [leaver], `${leaver} ended the call for everyone.`);
    } else {
      const wasHost = this.hostPeerId === peerId;
      this.peers.delete(peerId);
      this.signals.delete(peerId);
      if (wasHost) this.hostPeerId = null;
      if (this.peers.size === 0 && this.waiting.size === 0 && this.wasActive) {
        this.wasActive = false;
        this.closed = true;
        this.resetDrawing();
        this.pushSystem("call_ended", [], "The call ended: everyone left.");
      } else {
        this.pushSystem("left", [leaver], `${leaver} left the call`);
      }
    }
    await this.saveCall();
    return { ok: true, hostPeerId: this.hostPeerId };
  }

  async signal(slug, auth, body = {}) {
    await this.ensureLoaded(slug);
    const err = await this.enter(auth);
    if (err) return err;
    const from = this.peers.get(body.from);
    if (!from || from.principal !== auth.principal) return fail(403, "not_your_peer");
    if (!body.to || !this.peers.has(body.to) || !body.type) return fail(400, "bad_signal");
    if (!["offer", "answer", "ice", "reaction", "renew"].includes(body.type)) return fail(400, "bad_signal");
    const id = cleanId(body.id);
    if (id) {   // the sender repeats a request whose answer was lost
      const key = `${body.from}:${id}`;
      if (this.signalIds.has(key)) return { ok: true };
      this.signalIds.add(key);
      if (this.signalIds.size > 1000) this.signalIds.delete(this.signalIds.values().next().value);
    }
    this.addSignal({ from: body.from, to: body.to, type: body.type, payload: String(body.payload || "").slice(0, 64000) });
    return { ok: true };
  }

  async annotate(slug, auth, body = {}) {
    await this.ensureLoaded(slug);
    const err = await this.enter(auth);
    if (err) return err;
    const own = [...this.peers.values()].filter(p => p.principal === auth.principal);
    if (!own.length) return fail(403, "not_in_call");
    if (!own.some(p => this.canDraw(p))) return fail(403, "draw_disabled");
    if (body.clear) this.setStrokes([]);
    else if (Array.isArray(body.erase)) {
      const ids = new Set(body.erase.slice(0, MAX_STROKES).map(String));
      this.setStrokes(this.strokes.filter(s => !ids.has(s.id)));
    }
    else {
      const list = (Array.isArray(body.strokes) ? body.strokes.slice(0, MAX_STROKES) : [body.stroke])
        .filter(s => s && typeof s === "object")
        .map(s => ({ id: String(s.id || "").slice(0, 40), x1: +s.x1 || 0, y1: +s.y1 || 0, x2: +s.x2 || 0, y2: +s.y2 || 0,
          color: String(s.color || "#ff3b30").slice(0, 20), width: Math.min(20, +s.width || 3.5) }));
      const all = this.strokes.concat(list);
      if (list.length) this.setStrokes(all.length > MAX_STROKES ? all.slice(-1500) : all);
    }
    return { ok: true };
  }

  async summary(slug, auth) {
    await this.ensureLoaded(slug);
    const err = this.accessError(auth.principal);
    if (err || !this.members.has(auth.principal)) return null;
    this.pruneStale();
    const visible = [...this.messages.values()].filter(m => this.visibleTo(m, auth.principal)).sort((a, b) => a.seq - b.seq);
    const last = visible[visible.length - 1];
    return { activeCallPeers: this.peers.size, messageCount: visible.length,
      lastMessage: last ? { sender: last.sender, body: last.body || last.attachmentName || "", timestampISO: last.timestampISO } : null };
  }

  /** `ack`: the number of the last signal the page has handled. Without it (older pages) signals go out once.
   *  `drawing`: the revision of the drawing the page already has; an unchanged one is not sent again. */
  async poll(slug, auth, peerId, chatOnly, ack = null, drawing = null) {
    await this.ensureLoaded(slug);
    const err = await this.enter(auth);
    if (err) return err;
    const now = this.clock();
    if (peerId) {
      const own = this.peers.get(peerId) || this.waiting.get(peerId);
      if (own && own.principal !== auth.principal) return fail(403, "not_your_peer");
      if (own) own.lastSeen = now;
    }
    this.pruneStale();
    if (this.callDirty || (this.peers.size && now - this.callSaved > CALL_SAVE_INTERVAL)) await this.saveCall();
    const shut = this.chatShut(auth.principal);
    if (chatOnly || !peerId) {
      return { ok: true, status: "chat", activeCallPeers: this.peers.size, messages: shut ? [] : this.chatFor(auth.principal),
        receipts: this.receiptsFor(auth.principal), closed: this.closed, isHost: this.isHost(auth.principal) };
    }
    if (this.rejected.has(peerId)) {
      this.rejected.delete(peerId);
      return { ok: true, status: "rejected", peers: [], signals: [], messages: [], strokes: [], closed: this.closed };
    }
    if (this.waiting.has(peerId) && await this.replaceAbsentCreator(auth.principal)) {
      const w = this.waiting.get(peerId);
      await this.join(slug, auth, { peerId, sender: w.name, micMuted: w.micMuted, camOff: w.camOff });
    }
    if (this.waiting.has(peerId)) {
      return { ok: true, status: "waiting", hostPresent: this.hostPeerId !== null, hostName: this.meta.hostName,
        waitingRoom: this.meta.waitingRoom, peers: [], signals: [], messages: [], strokes: [], closed: this.closed };
    }
    let sigs = this.signals.get(peerId) || [];
    if (ack !== null && this.peers.has(peerId)) {
      sigs = sigs.filter(x => x.n > ack);
      if (sigs.length) this.signals.set(peerId, sigs); else this.signals.delete(peerId);
    } else this.signals.delete(peerId);
    if (!this.peers.has(peerId)) {
      return { ok: true, status: "removed", peers: [], waiting: [], hostPeerId: this.hostPeerId,
        waitingRoom: this.meta.waitingRoom, signals: sigs, messages: [], strokes: [], closed: this.closed,
        ended: this.endedForAll };
    }
    return {
      ok: true, status: "admitted", peers: [...this.peers.values()].map(p => this.peerView(p)), lost: [...this.lost.keys()],
      waiting: this.canModerateCall(peerId, auth.principal) ? [...this.waiting.values()].map(w => this.waitingView(w)) : [],
      hostPeerId: this.hostPeerId, isHost: this.isHost(auth.principal), waitingRoom: this.meta.waitingRoom,
      signals: sigs, messages: this.chatFor(auth.principal), ...(drawing === this.strokesRev ? {} : { strokes: this.strokes }), strokesRev: this.strokesRev, drawLocked: this.drawLocked, closed: this.closed,
    };
  }

  /** Test hook: the stored state, without file contents. */
  async debugState() {
    await this.ensureLoaded();
    return {
      meta: this.meta, members: [...this.members.keys()], bans: [...this.bans.keys()],
      messages: [...this.messages.values()].map(m => ({ id: m.id, pending: m.pending, to: m.to, open: m.open, fileId: m.fileId || null })),
      files: [...this.files.keys()], receipts: Object.fromEntries([...this.receipts].map(([k, v]) => [k, v.status])),
      storageKeys: [...(await this.ctx.storage.list()).keys()], alarm: await this.ctx.storage.getAlarm(),
    };
  }
}
