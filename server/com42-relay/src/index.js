import { DurableObject } from "cloudflare:workers";
import guestHtml from "../../../web/com42-guest/index.html";

const CORS_HEADERS = {
  "Access-Control-Allow-Origin": "*",
  "Access-Control-Allow-Methods": "GET, POST, OPTIONS",
  "Access-Control-Allow-Headers": "Content-Type, Authorization",
};

function jsonResponse(data, status = 200) {
  return new Response(JSON.stringify(data), {
    status,
    headers: { "Content-Type": "application/json; charset=utf-8", ...CORS_HEADERS },
  });
}

function nowTime() {
  const d = new Date();
  return `${String(d.getUTCHours()).padStart(2, "0")}:${String(d.getUTCMinutes()).padStart(2, "0")}`;
}

function normalizePhone(raw) {
  const digits = String(raw || "").replace(/[^0-9]/g, "");
  if (digits.length < 7) return "";
  if (digits.length === 11 && digits.startsWith("8")) return "+7" + digits.slice(1);
  return "+" + digits;
}

async function sha256Hex(text) {
  const data = new TextEncoder().encode(text);
  const hash = await crypto.subtle.digest("SHA-256", data);
  return Array.from(new Uint8Array(hash)).map(b => b.toString(16).padStart(2, "0")).join("");
}

function normalizeEmail(raw) {
  const e = String(raw || "").trim().toLowerCase();
  if (!e || !e.includes("@") || !e.includes(".") || e.length > 160) return "";
  return e;
}

function randomOtp6() {
  const arr = new Uint32Array(1);
  crypto.getRandomValues(arr);
  return String(100000 + (arr[0] % 900000));
}

export class UserDirectory extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.loaded = false;
    this.usersById = new Map();      // userId -> AccountRecord
    this.userIdByEmail = new Map();  // email -> userId
    this.userIdByHash = new Map();   // phoneHash or emailHash -> userId
    this.sessions = new Map();       // sessionToken -> userId
    this.pendingCodes = new Map();   // "email:<addr>" -> { code, expiresAt, purpose, userId? }
    this.pendingEvents = new Map();  // userId -> [CallEvent] (TTL 45s)
    this.activeCalls = new Map();    // userId -> { roomSlug, updatedAt }
  }

  async ensureLoaded() {
    if (this.loaded) return;
    const storedUsers = await this.ctx.storage.get("accounts_v2");
    if (Array.isArray(storedUsers)) {
      for (const u of storedUsers) {
        if (u && u.userId) this.indexUser(u);
      }
    }
    const storedSessions = await this.ctx.storage.get("sessions_v2");
    if (storedSessions && typeof storedSessions === "object") {
      for (const [tok, uid] of Object.entries(storedSessions)) {
        if (this.usersById.has(uid)) this.sessions.set(tok, uid);
      }
    }
    // Migrate legacy v1 users if present
    const legacy = await this.ctx.storage.get("users");
    if (Array.isArray(legacy)) {
      for (const u of legacy) {
        if (u && u.userId && !this.usersById.has(u.userId)) {
          this.indexUser({
            userId: u.userId,
            displayName: u.displayName || "Пользователь",
            username: u.username || "",
            primaryEmail: "",
            secondaryEmails: [],
            phone: "",
            phoneHash: u.phoneHash || "",
            phoneVerified: false,
            contactHashes: u.phoneHash ? [u.phoneHash] : [],
            lastSeen: u.lastSeen || Date.now(),
            registeredAt: u.registeredAt || Date.now(),
          });
        }
      }
    }
    this.loaded = true;
  }

  indexUser(u) {
    this.usersById.set(u.userId, u);
    if (u.primaryEmail) this.userIdByEmail.set(u.primaryEmail, u.userId);
    for (const se of (u.secondaryEmails || [])) this.userIdByEmail.set(se, u.userId);
    if (u.phoneHash) this.userIdByHash.set(u.phoneHash, u.userId);
    for (const h of (u.contactHashes || [])) this.userIdByHash.set(h, u.userId);
  }

  rebuildIndexes() {
    this.userIdByEmail.clear();
    this.userIdByHash.clear();
    for (const u of this.usersById.values()) this.indexUser(u);
  }

  async persist() {
    await this.ctx.storage.put("accounts_v2", Array.from(this.usersById.values()));
    const sessObj = {};
    for (const [k, v] of this.sessions.entries()) sessObj[k] = v;
    await this.ctx.storage.put("sessions_v2", sessObj);
  }

  publicUser(u) {
    return {
      userId: u.userId,
      displayName: u.displayName,
      username: u.username || "",
      primaryEmail: u.primaryEmail || "",
      secondaryEmails: u.secondaryEmails || [],
      phone: u.phone || "",
      phoneVerified: !!u.phoneVerified,
      lastSeen: u.lastSeen || 0,
      registeredAt: u.registeredAt || 0,
    };
  }

  authUser(token) {
    if (!token) return null;
    const uid = this.sessions.get(token);
    if (!uid) return null;
    return this.usersById.get(uid) || null;
  }

  async sendEmailOtp(email, code) {
    if (this.env && this.env.RESEND_API_KEY) {
      const from = this.env.AUTH_EMAIL_FROM || "OFF42 ID <auth@off42.cc>";
      const r = await fetch("https://api.resend.com/emails", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${this.env.RESEND_API_KEY}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify({
          from,
          to: [email],
          subject: `Код входа OFF42 ID: ${code}`,
          text: `Ваш код подтверждения OFF42 ID: ${code}\nКод действует 10 минут.`,
        }),
      }).catch(() => null);
      if (r && r.ok) return { sent: true, mode: "email" };
    }
    return { sent: false, mode: "dev_preview", previewCode: code };
  }

  async requestEmailCode({ email, purpose, token }) {
    await this.ensureLoaded();
    const norm = normalizeEmail(email);
    if (!norm) return { ok: false, status: 400, error: "Укажите корректный email" };

    // For login, if email is a secondary email of an account, guide user to sign in with primary email
    const existingUid = this.userIdByEmail.get(norm);
    if ((!purpose || purpose === "login") && existingUid) {
      const owner = this.usersById.get(existingUid);
      if (owner && owner.primaryEmail && owner.primaryEmail !== norm) {
        return {
          ok: false,
          status: 400,
          error: `Этот адрес привязан как дополнительный. Для входа используйте основной email (${owner.primaryEmail}).`,
        };
      }
    }
    if (purpose === "add_email") {
      const me = this.authUser(token);
      if (!me) return { ok: false, status: 401, error: "Требуется вход в OFF42 ID" };
      if (existingUid && existingUid !== me.userId) {
        return { ok: false, status: 409, error: "Этот email уже привязан к другому аккаунту OFF42" };
      }
    }

    const code = randomOtp6();
    this.pendingCodes.set(`email:${norm}`, {
      code,
      expiresAt: Date.now() + 10 * 60 * 1000,
      purpose: purpose || "login",
    });
    const delivery = await this.sendEmailOtp(norm, code);
    return {
      ok: true,
      email: norm,
      deliveryMode: delivery.mode,
      devPreviewCode: delivery.previewCode,
    };
  }

  async verifyEmailCode({ email, code, displayName, username }) {
    await this.ensureLoaded();
    const norm = normalizeEmail(email);
    const rec = this.pendingCodes.get(`email:${norm}`);
    if (!rec || rec.expiresAt < Date.now() || String(code || "").trim() !== rec.code) {
      return { ok: false, status: 400, error: "Неверный или просроченный код подтверждения" };
    }
    this.pendingCodes.delete(`email:${norm}`);

    const emailHash = await sha256Hex(norm);
    let user = null;
    const existingUid = this.userIdByEmail.get(norm);
    if (existingUid) {
      user = this.usersById.get(existingUid);
      if (user && user.primaryEmail && user.primaryEmail !== norm) {
        return { ok: false, status: 403, error: "Вход возможен только по основному email" };
      }
    }

    const now = Date.now();
    if (!user) {
      const cleanName = String(displayName || norm.split("@")[0]).trim().slice(0, 64) || "Пользователь";
      const cleanUser = String(username || "").trim().toLowerCase().replace(/^@/, "").replace(/[^a-z0-9_]/g, "").slice(0, 32);
      user = {
        userId: "u-" + emailHash.slice(0, 12),
        displayName: cleanName,
        username: cleanUser,
        primaryEmail: norm,
        secondaryEmails: [],
        phone: "",
        phoneHash: "",
        phoneVerified: false,
        contactHashes: [emailHash],
        lastSeen: now,
        registeredAt: now,
      };
      this.indexUser(user);
    } else {
      user.lastSeen = now;
      if (displayName && String(displayName).trim()) user.displayName = String(displayName).trim().slice(0, 64);
    }

    const sessionToken = crypto.randomUUID().replace(/-/g, "") + crypto.randomUUID().replace(/-/g, "");
    this.sessions.set(sessionToken, user.userId);
    await this.persist();
    return { ok: true, sessionToken, user: this.publicUser(user) };
  }

  async requestPhoneCode({ phone }) {
    const norm = normalizePhone(phone);
    if (!norm) return { ok: false, status: 400, error: "Укажите корректный номер телефона" };
    if (!this.env || !this.env.SMS_WEBHOOK_URL) {
      return {
        ok: false,
        status: 501,
        smsAvailable: false,
        error: "Подтверждение телефона по SMS будет доступно сразу после подключения SMS-шлюза. Сейчас используйте вход и подтверждение по email.",
      };
    }
    return { ok: true, smsAvailable: true };
  }

  async getMe(token) {
    await this.ensureLoaded();
    const u = this.authUser(token);
    if (!u) return { ok: false, status: 401, error: "Сессия недействительна" };
    u.lastSeen = Date.now();
    return { ok: true, user: this.publicUser(u), smsAvailable: Boolean(this.env && this.env.SMS_WEBHOOK_URL) };
  }

  async updateProfile(token, { displayName, username }) {
    await this.ensureLoaded();
    const u = this.authUser(token);
    if (!u) return { ok: false, status: 401, error: "Требуется вход" };
    if (typeof displayName === "string" && displayName.trim()) {
      u.displayName = displayName.trim().slice(0, 64);
    }
    if (typeof username === "string") {
      u.username = username.trim().toLowerCase().replace(/^@/, "").replace(/[^a-z0-9_]/g, "").slice(0, 32);
    }
    u.lastSeen = Date.now();
    await this.persist();
    return { ok: true, user: this.publicUser(u) };
  }

  async addVerifiedEmail(token, { email, code, makePrimary }) {
    await this.ensureLoaded();
    const u = this.authUser(token);
    if (!u) return { ok: false, status: 401, error: "Требуется вход" };
    const norm = normalizeEmail(email);
    const rec = this.pendingCodes.get(`email:${norm}`);
    if (!rec || rec.expiresAt < Date.now() || String(code || "").trim() !== rec.code) {
      return { ok: false, status: 400, error: "Неверный или просроченный код подтверждения" };
    }
    const existingUid = this.userIdByEmail.get(norm);
    if (existingUid && existingUid !== u.userId) {
      return { ok: false, status: 409, error: "Этот email уже привязан к другому аккаунту" };
    }
    this.pendingCodes.delete(`email:${norm}`);

    const emailHash = await sha256Hex(norm);
    if (!u.contactHashes) u.contactHashes = [];
    if (!u.contactHashes.includes(emailHash)) u.contactHashes.push(emailHash);
    if (!u.secondaryEmails) u.secondaryEmails = [];

    if (!u.primaryEmail || makePrimary) {
      if (u.primaryEmail && u.primaryEmail !== norm && !u.secondaryEmails.includes(u.primaryEmail)) {
        u.secondaryEmails.push(u.primaryEmail);
      }
      u.secondaryEmails = u.secondaryEmails.filter(e => e !== norm);
      u.primaryEmail = norm;
    } else if (u.primaryEmail !== norm && !u.secondaryEmails.includes(norm)) {
      u.secondaryEmails.push(norm);
    }

    this.rebuildIndexes();
    await this.persist();
    return { ok: true, user: this.publicUser(u) };
  }

  async setPrimaryEmail(token, { email }) {
    await this.ensureLoaded();
    const u = this.authUser(token);
    if (!u) return { ok: false, status: 401, error: "Требуется вход" };
    const norm = normalizeEmail(email);
    if (u.primaryEmail === norm) return { ok: true, user: this.publicUser(u) };
    if (!(u.secondaryEmails || []).includes(norm)) {
      return { ok: false, status: 400, error: "Сначала привяжите и подтвердите этот email" };
    }
    const oldPrimary = u.primaryEmail;
    u.secondaryEmails = u.secondaryEmails.filter(e => e !== norm);
    if (oldPrimary) u.secondaryEmails.push(oldPrimary);
    u.primaryEmail = norm;
    this.rebuildIndexes();
    await this.persist();
    return { ok: true, user: this.publicUser(u) };
  }

  async removeEmail(token, { email }) {
    await this.ensureLoaded();
    const u = this.authUser(token);
    if (!u) return { ok: false, status: 401, error: "Требуется вход" };
    const norm = normalizeEmail(email);
    const isPrimary = u.primaryEmail === norm;
    const isSecondary = (u.secondaryEmails || []).includes(norm);
    if (!isPrimary && !isSecondary) return { ok: false, status: 404, error: "Email не найден в аккаунте" };

    if (isPrimary) {
      const remainingSecondaries = (u.secondaryEmails || []).filter(e => e !== norm);
      if (remainingSecondaries.length > 0) {
        u.primaryEmail = remainingSecondaries[0];
        u.secondaryEmails = remainingSecondaries.slice(1);
      } else if (u.phoneVerified && u.phone) {
        u.primaryEmail = "";
      } else {
        return { ok: false, status: 400, error: "Нельзя удалить единственный способ входа — сначала привяжите другой email или телефон." };
      }
    } else {
      u.secondaryEmails = (u.secondaryEmails || []).filter(e => e !== norm);
    }

    const emailHash = await sha256Hex(norm);
    u.contactHashes = (u.contactHashes || []).filter(h => h !== emailHash);
    this.rebuildIndexes();
    await this.persist();
    return { ok: true, user: this.publicUser(u) };
  }

  async removePhone(token) {
    await this.ensureLoaded();
    const u = this.authUser(token);
    if (!u) return { ok: false, status: 401, error: "Требуется вход" };
    if (!u.primaryEmail) {
      return { ok: false, status: 400, error: "Нельзя удалить телефон — сначала привяжите и подтвердите email." };
    }
    if (u.phoneHash) {
      u.contactHashes = (u.contactHashes || []).filter(h => h !== u.phoneHash);
    }
    u.phone = "";
    u.phoneHash = "";
    u.phoneVerified = false;
    this.rebuildIndexes();
    await this.persist();
    return { ok: true, user: this.publicUser(u) };
  }

  async deleteAccount(token) {
    await this.ensureLoaded();
    const u = this.authUser(token);
    if (!u) return { ok: false, status: 401, error: "Требуется вход" };
    const uid = u.userId;
    this.usersById.delete(uid);
    for (const [tok, ownerId] of Array.from(this.sessions.entries())) {
      if (ownerId === uid) this.sessions.delete(tok);
    }
    this.rebuildIndexes();
    await this.persist();
    return { ok: true, deletedUserId: uid };
  }

  // Legacy quick register kept for backwards compatibility with existing clients
  async register({ phone, displayName, username }) {
    await this.ensureLoaded();
    const norm = normalizePhone(phone);
    if (!norm) return { ok: false, status: 400, error: "Укажите корректный номер телефона" };
    const phoneHash = await sha256Hex(norm);
    const cleanName = String(displayName || "Пользователь").trim().slice(0, 64) || "Пользователь";
    const cleanUser = String(username || "").trim().toLowerCase().replace(/^@/, "").replace(/[^a-z0-9_]/g, "").slice(0, 32);
    const existingUid = this.userIdByHash.get(phoneHash);
    const existing = existingUid ? this.usersById.get(existingUid) : null;
    const now = Date.now();
    const record = existing || {
      userId: "u-" + phoneHash.slice(0, 12),
      displayName: cleanName,
      username: cleanUser,
      primaryEmail: "",
      secondaryEmails: [],
      phone: norm,
      phoneHash,
      phoneVerified: false,
      contactHashes: [phoneHash],
      lastSeen: now,
      registeredAt: now,
    };
    record.displayName = cleanName;
    if (cleanUser) record.username = cleanUser;
    record.lastSeen = now;
    this.indexUser(record);
    await this.persist();
    return { ok: true, user: { ...this.publicUser(record), phoneHash }, smsVerificationRequired: false };
  }

  async matchContacts(hashes) {
    await this.ensureLoaded();
    const now = Date.now();
    const matches = [];
    const seen = new Set();
    for (const h of (Array.isArray(hashes) ? hashes.slice(0, 2000) : [])) {
      const key = String(h || "").toLowerCase();
      const uid = this.userIdByHash.get(key);
      const u = uid ? this.usersById.get(uid) : null;
      if (u && !seen.has(key)) {
        seen.add(key);
        matches.push({
          userId: u.userId,
          phoneHash: key,
          displayName: u.displayName,
          username: u.username || "",
          online: (now - (u.lastSeen || 0)) < 60000,
          lastSeen: u.lastSeen || 0,
        });
      }
    }
    return { ok: true, matches };
  }

  async lookup(query) {
    await this.ensureLoaded();
    const q = String(query || "").trim();
    if (!q) return { ok: true, matches: [] };
    const now = Date.now();
    const qLower = q.toLowerCase();
    const qCompact = q.toUpperCase().replace(/[^A-Z0-9]/g, "");
    const normP = normalizePhone(q);
    const phoneHash = normP ? await sha256Hex(normP) : "";
    const normE = normalizeEmail(q);
    const out = [];
    for (const u of this.usersById.values()) {
      const uDnccCompact = (u.dnccId || "").toUpperCase().replace(/[^A-Z0-9]/g, "");
      const matchId = (u.userId && u.userId.toLowerCase() === qLower) || (uDnccCompact && uDnccCompact === qCompact);
      const matchPhone = Boolean(phoneHash && u.phoneHash && u.phoneHash === phoneHash);
      const matchPrimaryEmail = Boolean(normE && u.primaryEmail && u.primaryEmail === normE);
      if (matchId || matchPhone || matchPrimaryEmail) {
        out.push({
          userId: u.userId,
          dnccId: u.dnccId || "",
          phoneHash: u.phoneHash || "",
          primaryEmail: u.primaryEmail || "",
          displayName: u.displayName,
          username: u.username || "",
          online: (now - (u.lastSeen || 0)) < 60000,
          lastSeen: u.lastSeen || 0,
        });
      }
    }
    return { ok: true, matches: out };
  }

  async syncDnnUser({ userId, dnccId, primaryEmail, displayName, phone, secondaryEmails }) {
    await this.ensureLoaded();
    const uid = String(userId || "").trim().slice(0, 64);
    const normE = normalizeEmail(primaryEmail);
    const normP = normalizePhone(phone);
    if (!uid || (!normE && !normP)) return { ok: false, status: 400 };
    const cleanDncc = String(dnccId || "").trim().toUpperCase().replace(/[^A-Z0-9-]/g, "").slice(0, 24);
    const hashes = [];
    let phoneHash = "";
    if (normE) hashes.push(await sha256Hex(normE));
    if (normP) { phoneHash = await sha256Hex(normP); hashes.push(phoneHash); }
    const existing = this.usersById.get(uid);
    const now = Date.now();
    const record = {
      userId: uid,
      dnccId: cleanDncc || existing?.dnccId || "",
      displayName: String(displayName || normE.split("@")[0] || normP).trim().slice(0, 64),
      username: existing?.username || "",
      primaryEmail: normE || existing?.primaryEmail || "",
      secondaryEmails: Array.isArray(secondaryEmails) ? secondaryEmails.map(normalizeEmail).filter(Boolean) : (existing?.secondaryEmails || []),
      phone: normP || existing?.phone || "",
      phoneHash: phoneHash || existing?.phoneHash || "",
      phoneVerified: existing?.phoneVerified || false,
      contactHashes: hashes,
      lastSeen: now,
      registeredAt: existing?.registeredAt || now,
    };
    this.indexUser(record);
    this.rebuildIndexes();
    await this.persist();
    return { ok: true, user: this.publicUser(record) };
  }

  async unlinkDnnUser(userId) {
    await this.ensureLoaded();
    const uid = String(userId || "").trim();
    if (!uid) return { ok: false };
    this.usersById.delete(uid);
    this.rebuildIndexes();
    await this.persist();
    return { ok: true };
  }

  async heartbeat(userId) {
    await this.ensureLoaded();
    const u = this.usersById.get(userId);
    if (u) {
      u.lastSeen = Date.now();
      return { ok: true };
    }
    return { ok: false };
  }

  isUserOnline(userId) {
    const u = this.usersById.get(userId);
    if (!u) return false;
    return (Date.now() - (u.lastSeen || 0)) < 45000;
  }

  pruneCallState() {
    const now = Date.now();
    for (const [uid, evs] of this.pendingEvents.entries()) {
      const fresh = evs.filter(e => (now - (e.createdAt || 0)) < 45000);
      if (fresh.length) this.pendingEvents.set(uid, fresh);
      else this.pendingEvents.delete(uid);
    }
    for (const [uid, ac] of this.activeCalls.entries()) {
      if (now - (ac.updatedAt || 0) > 60000) this.activeCalls.delete(uid);
    }
  }

  async getPresence(userIds) {
    await this.ensureLoaded();
    this.pruneCallState();
    const out = {};
    for (const raw of (Array.isArray(userIds) ? userIds.slice(0, 200) : [])) {
      const uid = String(raw || "").trim();
      if (!uid) continue;
      const u = this.usersById.get(uid);
      out[uid] = {
        online: this.isUserOnline(uid),
        lastSeen: u?.lastSeen || 0,
        inCall: this.activeCalls.has(uid),
      };
    }
    return { ok: true, presence: out };
  }

  async setInCall({ userId, roomSlug }) {
    const uid = String(userId || "").trim();
    if (!uid) return { ok: false };
    if (roomSlug) this.activeCalls.set(uid, { roomSlug: String(roomSlug).slice(0, 80), updatedAt: Date.now() });
    else this.activeCalls.delete(uid);
    return { ok: true };
  }

  async sendCallInvite({ fromUserId, fromName, toUserId, roomSlug, audioOnly }) {
    await this.ensureLoaded();
    this.pruneCallState();
    const fromId = String(fromUserId || "").trim();
    const toId = String(toUserId || "").trim();
    const slug = String(roomSlug || "").trim().slice(0, 80);
    if (!fromId || !toId || !slug) return { ok: false, status: 400, error: "Некорректные параметры вызова" };

    const targetOnline = this.isUserOnline(toId);
    const targetBusy = this.activeCalls.has(toId);
    const callId = crypto.randomUUID();
    const ev = {
      id: callId,
      type: "call_ring",
      fromUserId: fromId,
      fromName: String(fromName || "Собеседник").slice(0, 64),
      toUserId: toId,
      roomSlug: slug,
      audioOnly: audioOnly !== false,
      createdAt: Date.now(),
    };
    const q = this.pendingEvents.get(toId) || [];
    q.push(ev);
    this.pendingEvents.set(toId, q);
    this.activeCalls.set(fromId, { roomSlug: slug, updatedAt: Date.now() });
    return { ok: true, callId, targetOnline, targetBusy };
  }

  async respondCall({ callId, fromUserId, toUserId, roomSlug, action, quickText }) {
    await this.ensureLoaded();
    this.pruneCallState();
    const act = String(action || "").trim();
    const cid = String(callId || "").trim();
    const fromId = String(fromUserId || "").trim();
    const toId = String(toUserId || "").trim();
    if (!cid || !act) return { ok: false, status: 400 };

    // Remove the ring event for the callee so other devices stop ringing
    if (fromId && this.pendingEvents.has(fromId)) {
      const filtered = this.pendingEvents.get(fromId).filter(e => e.id !== cid);
      if (filtered.length) this.pendingEvents.set(fromId, filtered);
      else this.pendingEvents.delete(fromId);
    }
    if (toId && act === "cancel" && this.pendingEvents.has(toId)) {
      const filtered = this.pendingEvents.get(toId).filter(e => e.id !== cid);
      if (filtered.length) this.pendingEvents.set(toId, filtered);
      else this.pendingEvents.delete(toId);
    }

    if (act === "accept" && fromId && roomSlug) {
      this.activeCalls.set(fromId, { roomSlug: String(roomSlug).slice(0, 80), updatedAt: Date.now() });
    } else if (act === "cancel" && fromId) {
      this.activeCalls.delete(fromId);
    }

    if (toId) {
      const q = this.pendingEvents.get(toId) || [];
      q.push({
        id: cid,
        type: `call_${act}`,
        fromUserId: fromId,
        roomSlug: String(roomSlug || "").slice(0, 80),
        quickText: quickText ? String(quickText).slice(0, 160) : "",
        createdAt: Date.now(),
      });
      this.pendingEvents.set(toId, q);
    }
    return { ok: true };
  }

  async pollEvents(userId, inCallRoom) {
    await this.ensureLoaded();
    this.pruneCallState();
    const uid = String(userId || "").trim();
    if (!uid) return { ok: true, events: [] };
    const u = this.usersById.get(uid);
    if (u) u.lastSeen = Date.now();
    if (inCallRoom) {
      this.activeCalls.set(uid, { roomSlug: String(inCallRoom).slice(0, 80), updatedAt: Date.now() });
    }
    const q = this.pendingEvents.get(uid) || [];
    // Keep active rings until responded or expired, drain response/cancel notifications once delivered
    const toReturn = q.slice();
    const remaining = q.filter(e => e.type === "call_ring");
    if (remaining.length) this.pendingEvents.set(uid, remaining);
    else this.pendingEvents.delete(uid);
    return { ok: true, events: toReturn };
  }
}

export class CallRoom extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.peers = new Map();       // peerId -> { peerId, name, lastSeen, sharingScreen, micMuted, camOff }
    this.waiting = new Map();     // peerId -> { peerId, name, lastSeen, requestedAt }
    this.rejected = new Set();    // peerId rejected by host
    this.signals = new Map();     // peerId -> [Signal]
    this.messages = [];           // ChatMessage[]
    this.strokes = [];            // AnnotationStroke[]
    this.hostToken = null;        // Secret token of room creator (never in guest invite URL)
    this.hostName = null;
    this.hostPeerId = null;       // Active host peerId; null = horizontal mode (after host leaves)
    this.hostHasJoined = false;   // True once organizer has entered at least once
    this.waitingRoom = false;     // True when organizer requires admission approval
    this.wasActive = false;
    this.closed = false;
    this.historyLoaded = false;
    this.receipts = new Map(); // messageId -> { status: "sent"|"delivered"|"read", updatedAt }
  }

  async ensureHistory() {
    if (this.historyLoaded) return;
    const saved = await this.ctx.storage.get("messages");
    if (Array.isArray(saved)) this.messages = saved;
    const savedReceipts = await this.ctx.storage.get("receipts");
    if (savedReceipts && typeof savedReceipts === "object") {
      for (const [k, v] of Object.entries(savedReceipts)) this.receipts.set(k, v);
    }
    this.historyLoaded = true;
  }

  async saveHistory() {
    if (this.messages.length > 300) this.messages = this.messages.slice(-300);
    await this.ctx.storage.put("messages", this.messages);
    const obj = {};
    for (const [k, v] of this.receipts.entries()) obj[k] = v;
    await this.ctx.storage.put("receipts", obj);
  }

  pushSystem(body) {
    this.messages.push({
      id: crypto.randomUUID(),
      sender: "COM42",
      body,
      timestampISO: nowTime(),
      isSystem: true,
    });
    if (this.messages.length > 200) this.messages = this.messages.slice(-200);
  }

  canModerate(actorId) {
    if (!actorId || !this.peers.has(actorId)) return false;
    // Host always has rights; if hostPeerId === null (horizontal mode), everyone in room has equal rights
    return this.hostPeerId === null || this.hostPeerId === actorId;
  }

  pruneStale() {
    const now = Date.now();
    const before = this.peers.size;
    let hostTimedOut = false;
    for (const [id, p] of this.peers.entries()) {
      if (now - p.lastSeen > 12000) {
        if (id === this.hostPeerId) hostTimedOut = true;
        this.peers.delete(id);
        this.signals.delete(id);
      }
    }
    for (const [id, w] of this.waiting.entries()) {
      if (now - w.lastSeen > 15000) {
        this.waiting.delete(id);
      }
    }
    if (hostTimedOut) {
      this.hostPeerId = null;
      if (this.peers.size > 0) {
        this.pushSystem("Хозяин вышел — встреча перешла в горизонтальный режим (у всех равные права).");
      }
    }
    if (before > 0 && this.peers.size === 0 && this.waiting.size === 0 && this.wasActive) {
      this.wasActive = false;
      this.closed = true;
      this.hostPeerId = null;
      this.strokes = [];
      this.pushSystem("Конференция автоматически закрыта — все участники вышли.");
    }
  }

  async createRoom(hostToken, hostName, waitingRoom) {
    if (hostToken && (!this.hostToken || this.hostToken === hostToken)) {
      this.hostToken = String(hostToken).slice(0, 128);
      this.hostName = String(hostName || "Организатор").slice(0, 64);
      this.waitingRoom = waitingRoom !== false; // default true for organized meetings
      this.closed = false;
    }
    return { ok: true, waitingRoom: this.waitingRoom };
  }

  async joinPeer(peerId, sender, hostToken, micMuted, camOff) {
    this.pruneStale();
    const name = (sender || "Гость").slice(0, 64);
    const isCreator = Boolean(hostToken && this.hostToken && hostToken === this.hostToken);
    const claimNewHost = Boolean(hostToken && !this.hostToken && this.peers.size === 0);

    if (claimNewHost) {
      this.hostToken = String(hostToken).slice(0, 128);
      this.hostName = name;
      this.waitingRoom = true;
    }

    const isHost = isCreator || claimNewHost || (!this.hostToken && this.peers.size === 0);

    // If waiting room is enabled (or organizer hasn't arrived yet) and this is a guest -> Waiting Room!
    const hostNotYetArrived = Boolean(this.hostToken && !this.hostHasJoined && !isHost);
    const requiresApproval = !isHost && (hostNotYetArrived || this.waitingRoom);

    if (requiresApproval) {
      this.rejected.delete(peerId);
      this.waiting.set(peerId, {
        peerId,
        name,
        lastSeen: Date.now(),
        requestedAt: Date.now(),
        micMuted: !!micMuted,
        camOff: !!camOff,
      });
      return {
        status: "waiting",
        hostPresent: this.hostPeerId !== null,
        hostName: this.hostName,
        waitingRoom: this.waitingRoom,
      };
    }

    // Admitted directly (Host, or waiting room is disabled)
    this.closed = false;
    this.wasActive = true;
    this.waiting.delete(peerId);
    this.rejected.delete(peerId);

    if (isHost) {
      this.hostPeerId = peerId;
      this.hostHasJoined = true;
      this.hostName = name;
    }

    this.peers.set(peerId, {
      peerId,
      name,
      lastSeen: Date.now(),
      sharingScreen: false,
      micMuted: !!micMuted,
      camOff: !!camOff,
    });
    this.pushSystem(
      this.hostPeerId === peerId
        ? `${name} вошёл как хозяин встречи`
        : `${name} подключился к звонку`
    );
    return {
      status: "admitted",
      peers: Array.from(this.peers.values()),
      waiting: this.canModerate(peerId) ? Array.from(this.waiting.values()) : [],
      hostPeerId: this.hostPeerId,
      waitingRoom: this.waitingRoom,
    };
  }

  async admitGuest(actorId, targetId, allow, admitAll) {
    this.pruneStale();
    if (!this.canModerate(actorId)) {
      return { ok: false, status: 403, error: "Только хозяин может одобрять вход" };
    }
    const actor = this.peers.get(actorId);
    if (admitAll) {
      let count = 0;
      for (const [id, w] of Array.from(this.waiting.entries())) {
        this.waiting.delete(id);
        this.peers.set(id, {
          peerId: id,
          name: w.name,
          lastSeen: Date.now(),
          sharingScreen: false,
          micMuted: !!w.micMuted,
          camOff: !!w.camOff,
        });
        count++;
      }
      if (count > 0) this.pushSystem(`${actor.name} впустил всех ожидающих (${count}).`);
      return { ok: true, admitted: count };
    }
    const w = this.waiting.get(targetId);
    if (!w) return { ok: false, status: 404, error: "Гость уже не в комнате ожидания" };
    this.waiting.delete(targetId);
    if (allow) {
      this.peers.set(targetId, {
        peerId: targetId,
        name: w.name,
        lastSeen: Date.now(),
        sharingScreen: false,
        micMuted: !!w.micMuted,
        camOff: !!w.camOff,
      });
      this.pushSystem(`${actor.name} одобрил вход для ${w.name}.`);
    } else {
      this.rejected.add(targetId);
      this.pushSystem(`${actor.name} отклонил запрос на вход от ${w.name}.`);
    }
    return { ok: true };
  }

  async setWaitingRoom(actorId, enabled) {
    this.pruneStale();
    if (!this.canModerate(actorId)) {
      return { ok: false, status: 403, error: "Нет прав" };
    }
    this.waitingRoom = !!enabled;
    const actor = this.peers.get(actorId);
    this.pushSystem(
      this.waitingRoom
        ? `${actor.name} включил комнату ожидания (вход по одобрению).`
        : `${actor.name} отключил комнату ожидания (свободный вход).`
    );
    return { ok: true, waitingRoom: this.waitingRoom };
  }

  async updatePeerStatus(peerId, status) {
    const p = this.peers.get(peerId);
    if (!p) return { ok: false };
    p.lastSeen = Date.now();
    if (typeof status.sharingScreen === "boolean") p.sharingScreen = status.sharingScreen;
    if (typeof status.micMuted === "boolean") p.micMuted = status.micMuted;
    if (typeof status.camOff === "boolean") p.camOff = status.camOff;
    return { ok: true };
  }

  async moderate(actorId, targetId, action) {
    this.pruneStale();
    if (!this.canModerate(actorId)) {
      return { ok: false, status: 403, error: "Только хозяин встречи может управлять участниками" };
    }
    const actor = this.peers.get(actorId);
    const target = this.peers.get(targetId);
    if (!actor || !target || actorId === targetId) {
      return { ok: false, status: 404, error: "Участник не найден" };
    }
    const q = this.signals.get(targetId) || [];
    if (action === "kick") {
      q.push({ from: actorId, to: targetId, type: "kicked", payload: JSON.stringify({ by: actor.name }) });
      this.signals.set(targetId, q);
      this.peers.delete(targetId);
      if (this.hostPeerId === targetId) this.hostPeerId = null;
      this.pushSystem(`${actor.name} отключил участника ${target.name}.`);
      return { ok: true };
    }
    if (action === "force_mute") {
      target.micMuted = true;
      q.push({ from: actorId, to: targetId, type: "force_mute", payload: JSON.stringify({ by: actor.name }) });
      this.signals.set(targetId, q);
      this.pushSystem(`${actor.name} выключил микрофон у ${target.name}.`);
      return { ok: true };
    }
    if (action === "stop_share") {
      target.sharingScreen = false;
      q.push({ from: actorId, to: targetId, type: "stop_share", payload: JSON.stringify({ by: actor.name }) });
      this.signals.set(targetId, q);
      this.pushSystem(`${actor.name} перехватил показ экрана у ${target.name}.`);
      return { ok: true };
    }
    return { ok: false, status: 400, error: "Неизвестное действие" };
  }

  async leavePeer(peerId, endForAll) {
    if (this.waiting.has(peerId)) {
      this.waiting.delete(peerId);
      return { ok: true, hostPeerId: this.hostPeerId };
    }
    const leaver = this.peers.get(peerId)?.name || "Участник";
    const allowEndForAll = endForAll && (this.hostPeerId === null || this.hostPeerId === peerId);
    if (allowEndForAll) {
      for (const [id] of this.peers.entries()) {
        if (id !== peerId) {
          const q = this.signals.get(id) || [];
          q.push({ from: peerId, to: id, type: "room_closed", payload: "{}" });
          this.signals.set(id, q);
        }
      }
      for (const [id] of this.waiting.entries()) {
        this.rejected.add(id);
      }
      this.peers.clear();
      this.waiting.clear();
      this.hostPeerId = null;
      this.wasActive = false;
      this.closed = true;
      this.strokes = [];
      this.pushSystem(`${leaver} завершил конференцию для всех.`);
    } else {
      const wasHost = this.hostPeerId === peerId;
      this.peers.delete(peerId);
      this.signals.delete(peerId);
      if (wasHost) this.hostPeerId = null;
      if (this.peers.size === 0 && this.waiting.size === 0 && this.wasActive) {
        this.wasActive = false;
        this.closed = true;
        this.hostPeerId = null;
        this.strokes = [];
        this.pushSystem("Конференция автоматически закрыта — все участники вышли.");
      } else if (wasHost) {
        this.pushSystem(`${leaver} (хозяин) вышел — встреча перешла в горизонтальный режим (у всех равные права).`);
      } else {
        this.pushSystem(`${leaver} вышел из звонка`);
      }
    }
    return { ok: true, hostPeerId: this.hostPeerId };
  }

  async enqueueSignal(sig) {
    if (!sig || !sig.to || !sig.type) return { ok: false };
    if (!this.peers.has(sig.from)) return { ok: false };
    const q = this.signals.get(sig.to) || [];
    q.push(sig);
    this.signals.set(sig.to, q);
    return { ok: true };
  }

  async addChat(req) {
    await this.ensureHistory();
    if (req.peerId && !this.peers.has(req.peerId) && !req.userId) return { ok: false };
    const text = String(req.body || "").trim().slice(0, 4000);
    const hasFile = Boolean(req.attachmentName || req.fileId);
    if (!text && !hasFile) return { ok: false };
    const msgId = req.id ? String(req.id).slice(0, 64) : crypto.randomUUID();
    const msg = {
      id: msgId,
      sender: String(req.sender || "Гость").slice(0, 64),
      senderId: String(req.userId || req.peerId || "").slice(0, 64),
      body: text,
      timestampISO: nowTime(),
      isSystem: false,
      replyToId: req.replyToId ? String(req.replyToId).slice(0, 64) : undefined,
      replyPreview: req.replyPreview ? String(req.replyPreview).slice(0, 120) : undefined,
      attachmentName: req.attachmentName ? String(req.attachmentName).slice(0, 140) : undefined,
      fileId: req.fileId ? String(req.fileId).slice(0, 64) : undefined,
      fileSize: typeof req.fileSize === "number" ? req.fileSize : undefined,
      deliveryStatus: "sent",
      ephemeral: req.ephemeral !== false,
      reactions: {},
    };
    this.messages.push(msg);
    this.receipts.set(msgId, { status: "sent", updatedAt: Date.now() });
    await this.saveHistory();
    return { ok: true, message: msg };
  }

  async storeFile(fileId, fileName, mimeType, dataBase64) {
    // Store ephemeral file payload in chunks (<= 100KB each for DO storage value limits, max ~8 MB total)
    const cleanId = String(fileId || crypto.randomUUID()).replace(/[^a-zA-Z0-9_-]/g, "").slice(0, 64);
    const b64 = String(dataBase64 || "");
    if (!b64 || b64.length > 11_000_000) {
      return { ok: false, status: 413, error: "Файл слишком большой для временной пересылки (макс. 8 МБ)" };
    }
    const chunkSize = 90000;
    const totalChunks = Math.ceil(b64.length / chunkSize);
    for (let i = 0; i < totalChunks; i++) {
      await this.ctx.storage.put(`file:${cleanId}:${i}`, b64.slice(i * chunkSize, (i + 1) * chunkSize));
    }
    await this.ctx.storage.put(`filemeta:${cleanId}`, {
      fileId: cleanId,
      fileName: String(fileName || "file").slice(0, 140),
      mimeType: String(mimeType || "application/octet-stream").slice(0, 100),
      totalChunks,
      uploadedAt: Date.now(),
    });
    return { ok: true, fileId: cleanId, sizeBytes: Math.floor(b64.length * 0.75) };
  }

  async fetchFile(fileId) {
    const cleanId = String(fileId || "").replace(/[^a-zA-Z0-9_-]/g, "").slice(0, 64);
    const meta = await this.ctx.storage.get(`filemeta:${cleanId}`);
    if (!meta) return { ok: false, status: 404, error: "Файл уже доставлен и удалён с сервера" };
    let b64 = "";
    for (let i = 0; i < meta.totalChunks; i++) {
      const part = await this.ctx.storage.get(`file:${cleanId}:${i}`);
      if (typeof part === "string") b64 += part;
    }
    return { ok: true, fileId: cleanId, fileName: meta.fileName, mimeType: meta.mimeType, dataBase64: b64 };
  }

  async purgeFile(fileId) {
    const cleanId = String(fileId || "").replace(/[^a-zA-Z0-9_-]/g, "").slice(0, 64);
    const meta = await this.ctx.storage.get(`filemeta:${cleanId}`);
    if (!meta) return;
    const keys = [`filemeta:${cleanId}`];
    for (let i = 0; i < meta.totalChunks; i++) keys.push(`file:${cleanId}:${i}`);
    await this.ctx.storage.delete(keys);
  }

  async ackMessages(actorId, messageIds, status, purgeOnDelivery = true) {
    await this.ensureHistory();
    const ids = Array.isArray(messageIds) ? messageIds : [];
    const rank = { sent: 1, delivered: 2, read: 3 };
    const newRank = rank[status] || 2;
    let purgedCount = 0;

    for (const id of ids) {
      const prev = this.receipts.get(id)?.status || "sent";
      if (newRank >= (rank[prev] || 0)) {
        this.receipts.set(id, { status, updatedAt: Date.now() });
      }
      const idx = this.messages.findIndex(m => m.id === id);
      if (idx >= 0) {
        const msg = this.messages[idx];
        // Only recipient (not sender) triggers delivery purge!
        const isRecipient = !actorId || !msg.senderId || msg.senderId !== actorId;
        if (isRecipient && newRank >= 2 && purgeOnDelivery) {
          if (msg.fileId) await this.purgeFile(msg.fileId);
          this.messages.splice(idx, 1);
          purgedCount++;
        } else {
          msg.deliveryStatus = status;
        }
      }
    }
    await this.saveHistory();
    return { ok: true, status, purgedCount };
  }

  async reactMessage(messageId, emoji, actor) {
    await this.ensureHistory();
    const m = this.messages.find(x => x.id === messageId);
    if (!m) return { ok: false, status: 404 };
    if (!m.reactions) m.reactions = {};
    const list = Array.isArray(m.reactions[emoji]) ? m.reactions[emoji] : [];
    const idx = list.indexOf(actor);
    if (idx >= 0) list.splice(idx, 1);
    else list.push(actor);
    if (list.length === 0) delete m.reactions[emoji];
    else m.reactions[emoji] = list;
    await this.saveHistory();
    return { ok: true, reactions: m.reactions };
  }

  async deleteMessage(messageId) {
    await this.ensureHistory();
    const before = this.messages.length;
    this.messages = this.messages.filter(x => x.id !== messageId);
    if (this.messages.length !== before) await this.saveHistory();
    return { ok: true };
  }

  async summary() {
    await this.ensureHistory();
    this.pruneStale();
    const last = this.messages.length ? this.messages[this.messages.length - 1] : null;
    return {
      activeCallPeers: this.peers.size,
      messageCount: this.messages.length,
      lastMessage: last ? { sender: last.sender, body: last.body || last.attachmentName || "", timestampISO: last.timestampISO } : null,
    };
  }

  async addAnnotation(req) {
    if (req.clear) {
      this.strokes = [];
    } else if (req.stroke) {
      this.strokes.push(req.stroke);
      if (this.strokes.length > 2000) this.strokes = this.strokes.slice(-1500);
    }
    return { ok: true };
  }

  async poll(peerId, includeChatOnly = false) {
    await this.ensureHistory();
    if (peerId && this.peers.has(peerId)) {
      this.peers.get(peerId).lastSeen = Date.now();
    } else if (peerId && this.waiting.has(peerId)) {
      this.waiting.get(peerId).lastSeen = Date.now();
    }
    this.pruneStale();

    if (includeChatOnly) {
      const receiptsObj = {};
      for (const [k, v] of this.receipts.entries()) receiptsObj[k] = v.status;
      return {
        status: "chat",
        activeCallPeers: this.peers.size,
        messages: this.messages,
        receipts: receiptsObj,
        closed: this.closed,
      };
    }

    // If this peer was rejected from waiting room -> return rejected status with zero room data!
    if (peerId && this.rejected.has(peerId)) {
      this.rejected.delete(peerId);
      return { status: "rejected", peers: [], signals: [], messages: [], strokes: [], closed: this.closed };
    }

    // If this peer is still waiting -> NEVER leak peers, signals, chat, or strokes!
    if (peerId && this.waiting.has(peerId)) {
      return {
        status: "waiting",
        hostPresent: this.hostPeerId !== null,
        hostName: this.hostName,
        waitingRoom: this.waitingRoom,
        peers: [],
        signals: [],
        messages: [],
        strokes: [],
        closed: this.closed,
      };
    }

    const sigs = peerId ? (this.signals.get(peerId) || []) : [];
    if (peerId) this.signals.delete(peerId);

    // If peer is neither in peers nor waiting (e.g. kicked), only return their pending signals (e.g. 'kicked')
    if (peerId && !this.peers.has(peerId)) {
      return {
        status: "removed",
        peers: [],
        waiting: [],
        hostPeerId: this.hostPeerId,
        waitingRoom: this.waitingRoom,
        signals: sigs,
        messages: [],
        strokes: [],
        closed: this.closed,
      };
    }

    return {
      status: "admitted",
      peers: Array.from(this.peers.values()),
      waiting: this.canModerate(peerId) ? Array.from(this.waiting.values()) : [],
      hostPeerId: this.hostPeerId,
      waitingRoom: this.waitingRoom,
      signals: sigs,
      messages: this.messages,
      strokes: this.strokes,
      closed: this.closed,
    };
  }
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const path = url.pathname;

    if (request.method === "OPTIONS") {
      return new Response(null, { status: 204, headers: CORS_HEADERS });
    }

    if (request.method === "GET" && path === "/api/ice") {
      const fallback = {
        iceServers: [
          { urls: "stun:stun.cloudflare.com:3478" },
          { urls: "stun:stun.l.google.com:19302" },
          { urls: "stun:stun1.l.google.com:19302" },
        ],
        turnEnabled: false,
      };
      if (env.CF_TURN_KEY_ID && env.CF_TURN_API_TOKEN) {
        try {
          const r = await fetch(
            `https://rtc.live.cloudflare.com/v1/turn/keys/${env.CF_TURN_KEY_ID}/credentials/generate-ice-servers`,
            {
              method: "POST",
              headers: {
                Authorization: `Bearer ${env.CF_TURN_API_TOKEN}`,
                "Content-Type": "application/json",
              },
              body: JSON.stringify({ ttl: 86400 }),
            }
          );
          if (r.ok) {
            const data = await r.json();
            if (data.iceServers) {
              return jsonResponse({ iceServers: data.iceServers, turnEnabled: true });
            }
          }
        } catch (_) {}
      }
      return jsonResponse(fallback);
    }

    if (request.method === "GET" && (path === "/" || path.startsWith("/join/"))) {
      return new Response(guestHtml, {
        status: 200,
        headers: {
          "Content-Type": "text/html; charset=utf-8",
          "Cache-Control": "no-cache",
        },
      });
    }

    const bearer = (request.headers.get("Authorization") || "").replace(/^Bearer\s+/i, "").trim();

    if (path.startsWith("/api/auth/")) {
      const action = path.slice("/api/auth/".length);
      const dir = env.USER_DIRECTORY.getByName("global");
      const body = request.method === "POST" ? await request.json().catch(() => ({})) : {};
      if (request.method === "POST" && action === "request-email-code") {
        const res = await dir.requestEmailCode({ ...body, token: bearer });
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "verify-email-code") {
        const res = await dir.verifyEmailCode(body);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "request-phone-code") {
        const res = await dir.requestPhoneCode(body);
        return jsonResponse(res, res.status || 200);
      }
    }

    if (path.startsWith("/api/account/")) {
      const action = path.slice("/api/account/".length);
      const dir = env.USER_DIRECTORY.getByName("global");
      const body = request.method === "POST" ? await request.json().catch(() => ({})) : {};
      if (request.method === "GET" && action === "me") {
        const res = await dir.getMe(bearer);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "profile") {
        const res = await dir.updateProfile(bearer, body);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "email/add") {
        const res = await dir.addVerifiedEmail(bearer, body);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "email/set-primary") {
        const res = await dir.setPrimaryEmail(bearer, body);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "email/remove") {
        const res = await dir.removeEmail(bearer, body);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "phone/remove") {
        const res = await dir.removePhone(bearer);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "delete") {
        const res = await dir.deleteAccount(bearer);
        return jsonResponse(res, res.status || 200);
      }
    }

    if (path.startsWith("/api/users/")) {
      const action = path.slice("/api/users/".length);
      const dir = env.USER_DIRECTORY.getByName("global");
      if (request.method === "POST" && action === "register") {
        const body = await request.json().catch(() => ({}));
        const res = await dir.register(body);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "match-contacts") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await dir.matchContacts(body.hashes || []));
      }
      if (request.method === "GET" && action === "lookup") {
        const q = url.searchParams.get("q") || "";
        return jsonResponse(await dir.lookup(q));
      }
      if (request.method === "POST" && action === "sync-dnn") {
        const body = await request.json().catch(() => ({}));
        const res = await dir.syncDnnUser(body);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "unlink-dnn") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await dir.unlinkDnnUser(body.userId));
      }
      if (request.method === "POST" && action === "heartbeat") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await dir.heartbeat(body.userId));
      }
      if (request.method === "POST" && action === "presence") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await dir.getPresence(body.userIds || []));
      }
      if (request.method === "POST" && action === "in-call") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await dir.setInCall(body));
      }
      if (request.method === "POST" && action === "call-invite") {
        const body = await request.json().catch(() => ({}));
        const res = await dir.sendCallInvite(body);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "call-respond") {
        const body = await request.json().catch(() => ({}));
        const res = await dir.respondCall(body);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "GET" && action === "events") {
        const uid = url.searchParams.get("userId") || "";
        const inCall = url.searchParams.get("inCall") || "";
        return jsonResponse(await dir.pollEvents(uid, inCall));
      }
    }

    if (request.method === "POST" && path === "/api/rooms/summaries") {
      const body = await request.json().catch(() => ({}));
      const slugs = Array.isArray(body.slugs) ? body.slugs.slice(0, 60) : [];
      const out = {};
      await Promise.all(slugs.map(async (raw) => {
        const slug = String(raw).toLowerCase().replace(/[^a-z0-9_-]/g, "");
        if (!slug) return;
        const stub = env.CALL_ROOM.getByName(slug);
        out[slug] = await stub.summary();
      }));
      return jsonResponse({ ok: true, summaries: out });
    }

    if (path.startsWith("/api/room/")) {
      const rest = path.slice("/api/room/".length).split("/");
      if (rest.length < 2) return jsonResponse({ error: "Not found" }, 404);
      const slug = decodeURIComponent(rest[0]).toLowerCase().replace(/[^a-z0-9_-]/g, "") || "general";
      const action = rest[1];
      const stub = env.CALL_ROOM.getByName(slug);

      if (request.method === "POST" && action === "create") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.createRoom(body.hostToken, body.hostName, body.waitingRoom));
      }
      if (request.method === "POST" && action === "join") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.joinPeer(body.peerId, body.sender, body.hostToken, body.micMuted, body.camOff));
      }
      if (request.method === "POST" && action === "admit") {
        const body = await request.json().catch(() => ({}));
        const res = await stub.admitGuest(body.actorId, body.targetId, body.allow !== false, !!body.admitAll);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "waiting-room") {
        const body = await request.json().catch(() => ({}));
        const res = await stub.setWaitingRoom(body.actorId, body.enabled);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "leave") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.leavePeer(body.peerId, !!body.endForAll));
      }
      if (request.method === "POST" && action === "status") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.updatePeerStatus(body.peerId, body));
      }
      if (request.method === "POST" && action === "moderate") {
        const body = await request.json().catch(() => ({}));
        const res = await stub.moderate(body.actorId, body.targetId, body.action);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "signal") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.enqueueSignal(body));
      }
      if (request.method === "POST" && action === "send") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.addChat(body));
      }
      if (request.method === "POST" && action === "file") {
        const body = await request.json().catch(() => ({}));
        const res = await stub.storeFile(body.fileId, body.fileName, body.mimeType, body.dataBase64);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "GET" && action === "file" && rest.length >= 3) {
        const res = await stub.fetchFile(rest[2]);
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "ack") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.ackMessages(body.actorId, body.messageIds, body.status || "delivered", body.purge !== false));
      }
      if (request.method === "POST" && action === "react") {
        const body = await request.json().catch(() => ({}));
        const res = await stub.reactMessage(body.messageId, body.emoji, body.actor || "Гость");
        return jsonResponse(res, res.status || 200);
      }
      if (request.method === "POST" && action === "delete-msg") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.deleteMessage(body.messageId));
      }
      if (request.method === "GET" && action === "summary") {
        return jsonResponse(await stub.summary());
      }
      if (request.method === "POST" && action === "annotate") {
        const body = await request.json().catch(() => ({}));
        return jsonResponse(await stub.addAnnotation(body));
      }
      if (request.method === "GET" && (action === "poll" || action === "state")) {
        const peerId = url.searchParams.get("peerId") || "";
        const chatOnly = url.searchParams.get("chatOnly") === "1";
        return jsonResponse(await stub.poll(peerId, chatOnly));
      }
    }

    return new Response("Not found", { status: 404 });
  },
};
