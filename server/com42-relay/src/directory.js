// UserDirectory: one global Durable Object. Stores, per signed-in account, only its login.dannie.cc `sub`, Dannie ID
// (`dncc_id`), display name and when it was last seen. Presence, "in a call" flags, call invitations and rate-limit
// counters live only in memory. Every method receives the caller's verified `sub`; nothing is keyed by an id taken
// from the request body.

import { DurableObject } from "cloudflare:workers";
import {
  CALL_EVENT_TTL,
  CALL_INVITE_LIMIT,
  CALL_RING_TTL,
  DIRECTORY_IDLE_TTL,
  DIRECTORY_SWEEP_INTERVAL,
  IN_CALL_TTL,
  LOOKUP_LIMIT,
  TURN_LIMIT,
  MAX_PRESENCE_IDS,
  MAX_SLUG_CHARS,
  ONLINE_WINDOW,
} from "./constants.js";
import { cleanName, normalizeDnccId } from "./auth.js";

const LEGACY_KEYS = ["accounts_v2", "sessions_v2", "users"];

export function cleanSlug(raw) {
  return String(raw || "").toLowerCase().replace(/[^a-z0-9_-]/g, "").slice(0, MAX_SLUG_CHARS);
}

function cleanSub(raw) {
  const s = String(raw || "").trim().toLowerCase();
  return /^[a-z0-9_-]{1,64}$/.test(s) ? s : "";
}

export class UserDirectory extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.loaded = false;
    this.users = new Map();      // sub -> { sub, dnccId, name, lastSeen, updatedAt }
    this.byDncc = new Map();     // DN-XXXXXXXXXX -> sub
    this.events = new Map();     // sub -> [event]
    this.calls = new Map();      // callId -> { from, to, roomSlug, createdAt }
    this.inCall = new Map();     // sub -> { roomSlug, updatedAt }
    this.buckets = new Map();    // "<kind>:<sub>" -> [timestamps]
    this.clock = () => Date.now();
  }

  async ensureLoaded() {
    if (this.loaded) return;
    // Records of the old relay (emails, phone numbers, phone hashes, OTP sessions) are deleted, not migrated.
    const legacy = await this.ctx.storage.get(LEGACY_KEYS);
    if ([...legacy.keys()].length) await this.ctx.storage.delete(LEGACY_KEYS);
    const stored = await this.ctx.storage.list({ prefix: "user:" });
    for (const u of stored.values()) {
      if (u && u.sub) {
        this.users.set(u.sub, u);
        if (u.dnccId) this.byDncc.set(u.dnccId, u.sub);
      }
    }
    this.loaded = true;
    if ((await this.ctx.storage.getAlarm()) === null && this.users.size) {
      await this.ctx.storage.setAlarm(this.clock() + DIRECTORY_SWEEP_INTERVAL);
    }
  }

  async alarm() {
    await this.ensureLoaded();
    const now = this.clock();
    const stale = [];
    for (const u of this.users.values()) {
      if (now - (u.lastSeen || 0) > DIRECTORY_IDLE_TTL) stale.push(u);
    }
    for (const u of stale) await this.removeUser(u.sub);
    if (this.users.size) await this.ctx.storage.setAlarm(now + DIRECTORY_SWEEP_INTERVAL);
  }

  async removeUser(sub) {
    const u = this.users.get(sub);
    if (!u) return false;
    this.users.delete(sub);
    if (u.dnccId && this.byDncc.get(u.dnccId) === sub) this.byDncc.delete(u.dnccId);
    await this.ctx.storage.delete(`user:${sub}`);
    return true;
  }

  /** Counts TURN credentials per IP address; the address is only in memory and only while the count matters. */
  allowTurn(ip) { return !this.rateLimited("turn", ip || "unknown", TURN_LIMIT); }

  rateLimited(kind, sub, limit) {
    const now = this.clock();
    if (this.buckets.size > 2000) {
      for (const [k, times] of this.buckets) if (now - times.at(-1) >= limit.window) this.buckets.delete(k);
    }
    const key = `${kind}:${sub}`;
    const list = (this.buckets.get(key) || []).filter(t => now - t < limit.window);
    if (list.length >= limit.count) {
      this.buckets.set(key, list);
      return Math.ceil((limit.window - (now - list[0])) / 1000);
    }
    list.push(now);
    this.buckets.set(key, list);
    return 0;
  }

  /** Creates or refreshes the caller's entry from the verified token (Dannie ID and name from its claims). */
  async sync(account, body = {}) {
    await this.ensureLoaded();
    const now = this.clock();
    const existing = this.users.get(account.sub);
    const dnccId = account.dnccId || existing?.dnccId || "";
    const name = account.name || cleanName(body.displayName) || existing?.name || dnccId || "";
    if (dnccId) {
      const owner = this.byDncc.get(dnccId);
      if (owner && owner !== account.sub) {
        // The realm guarantees a Dannie ID belongs to one account; a stale index entry is replaced.
        const other = this.users.get(owner);
        if (other) { other.dnccId = ""; await this.ctx.storage.put(`user:${owner}`, other); }
      }
      if (existing?.dnccId && existing.dnccId !== dnccId) this.byDncc.delete(existing.dnccId);
      this.byDncc.set(dnccId, account.sub);
    }
    const record = { sub: account.sub, dnccId, name, lastSeen: now, updatedAt: now };
    this.users.set(account.sub, record);
    await this.ctx.storage.put(`user:${account.sub}`, record);
    if ((await this.ctx.storage.getAlarm()) === null) await this.ctx.storage.setAlarm(now + DIRECTORY_SWEEP_INTERVAL);
    return { ok: true, user: { userId: record.sub, dnccId: record.dnccId, displayName: record.name } };
  }

  async unlink(account) {
    await this.ensureLoaded();
    const removed = await this.removeUser(account.sub);
    this.inCall.delete(account.sub);
    this.events.delete(account.sub);
    return { ok: true, removed };
  }

  async heartbeat(account) {
    await this.ensureLoaded();
    const u = this.users.get(account.sub);
    if (!u) return { ok: true, registered: false };
    u.lastSeen = this.clock();
    // lastSeen is written to storage at most once an hour; presence uses the in-memory value.
    if (u.lastSeen - (u.updatedAt || 0) > 60 * 60 * 1000) {
      u.updatedAt = u.lastSeen;
      await this.ctx.storage.put(`user:${u.sub}`, u);
    }
    return { ok: true, registered: true };
  }

  online(sub) {
    const u = this.users.get(sub);
    return Boolean(u && this.clock() - (u.lastSeen || 0) < ONLINE_WINDOW);
  }

  prune() {
    const now = this.clock();
    for (const [sub, evs] of this.events) {
      const fresh = evs.filter(e => now - e.createdAt < (e.type === "call_ring" ? CALL_RING_TTL : CALL_EVENT_TTL));
      if (fresh.length) this.events.set(sub, fresh); else this.events.delete(sub);
    }
    for (const [id, c] of this.calls) if (now - c.createdAt > CALL_RING_TTL) this.calls.delete(id);
    for (const [sub, ic] of this.inCall) if (now - ic.updatedAt > IN_CALL_TTL) this.inCall.delete(sub);
  }

  /** Exact Dannie ID only; answers sub, Dannie ID, name and online state — never contacts. */
  async lookup(account, query) {
    await this.ensureLoaded();
    const retry = this.rateLimited("lookup", account.sub, LOOKUP_LIMIT);
    if (retry) return { ok: false, status: 429, error: "rate_limited", retryAfter: retry };
    const dn = normalizeDnccId(query);
    if (!dn) return { ok: true, matches: [] };
    const sub = this.byDncc.get(dn);
    const u = sub ? this.users.get(sub) : null;
    if (!u) return { ok: true, matches: [] };
    return { ok: true, matches: [{ userId: u.sub, dnccId: u.dnccId, displayName: u.name, online: this.online(u.sub) }] };
  }

  async presence(account, userIds) {
    await this.ensureLoaded();
    this.prune();
    const out = {};
    for (const raw of (Array.isArray(userIds) ? userIds.slice(0, MAX_PRESENCE_IDS) : [])) {
      const sub = cleanSub(raw);
      if (!sub) continue;
      out[sub] = { online: this.online(sub), inCall: this.inCall.has(sub) };
    }
    return { ok: true, presence: out };
  }

  async setInCall(account, roomSlug) {
    const slug = cleanSlug(roomSlug);
    if (slug) this.inCall.set(account.sub, { roomSlug: slug, updatedAt: this.clock() });
    else this.inCall.delete(account.sub);
    return { ok: true };
  }

  pushEvent(sub, ev) {
    const q = this.events.get(sub) || [];
    q.push(ev);
    this.events.set(sub, q.slice(-50));
  }

  async callInvite(account, body = {}) {
    await this.ensureLoaded();
    this.prune();
    const to = cleanSub(body.toUserId);
    const slug = cleanSlug(body.roomSlug);
    if (!to || !slug || to === account.sub) return { ok: false, status: 400, error: "bad_request" };
    const retry = this.rateLimited("invite", account.sub, CALL_INVITE_LIMIT);
    if (retry) return { ok: false, status: 429, error: "rate_limited", retryAfter: retry };
    const now = this.clock();
    const callId = crypto.randomUUID();
    const me = this.users.get(account.sub);
    const fromName = account.name || me?.name || cleanName(body.fromName) || me?.dnccId || "";
    this.calls.set(callId, { from: account.sub, to, roomSlug: slug, createdAt: now });
    this.pushEvent(to, {
      id: callId, type: "call_ring", fromUserId: account.sub, fromName, toUserId: to, roomSlug: slug,
      audioOnly: body.audioOnly !== false, createdAt: now,
    });
    this.inCall.set(account.sub, { roomSlug: slug, updatedAt: now });
    return { ok: true, callId, targetOnline: this.online(to), targetBusy: this.inCall.has(to) };
  }

  /**
   * The callee answers (accept, decline, busy, quick_reply) or the caller cancels. Only the two people of the call
   * may answer it, and the event goes to the other one.
   */
  async callRespond(account, body = {}) {
    await this.ensureLoaded();
    this.prune();
    const callId = String(body.callId || "").slice(0, 64);
    const action = String(body.action || "");
    const call = this.calls.get(callId);
    if (!call) return { ok: false, status: 404, error: "unknown_call" };
    const calleeActions = ["accept", "decline", "busy", "quick_reply"];
    let other;
    if (action === "cancel" && account.sub === call.from) other = call.to;
    else if (calleeActions.includes(action) && account.sub === call.to) other = call.from;
    else return { ok: false, status: 403, error: "forbidden" };
    // The ring stops on every device of the callee.
    const q = (this.events.get(call.to) || []).filter(e => e.id !== callId);
    if (q.length) this.events.set(call.to, q); else this.events.delete(call.to);
    const now = this.clock();
    if (action === "accept") this.inCall.set(account.sub, { roomSlug: call.roomSlug, updatedAt: now });
    if (action === "cancel") this.inCall.delete(account.sub);
    if (action !== "accept") this.calls.delete(callId);
    this.pushEvent(other, {
      id: callId, type: `call_${action}`, fromUserId: account.sub, roomSlug: call.roomSlug,
      quickText: body.quickText ? String(body.quickText).slice(0, 160) : "", createdAt: now,
    });
    return { ok: true };
  }

  async pollEvents(account, inCallRoom) {
    await this.ensureLoaded();
    this.prune();
    const u = this.users.get(account.sub);
    if (u) u.lastSeen = this.clock();
    const slug = cleanSlug(inCallRoom);
    if (slug) this.inCall.set(account.sub, { roomSlug: slug, updatedAt: this.clock() });
    const q = this.events.get(account.sub) || [];
    const rings = q.filter(e => e.type === "call_ring");
    if (rings.length) this.events.set(account.sub, rings); else this.events.delete(account.sub);
    return { ok: true, events: q };
  }
}
