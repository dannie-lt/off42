import { runInDurableObject } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { ALICE, BOB, CAROL, accessToken, call, directory, guestToken } from "./helpers.js";

const USER_ENDPOINTS = [
  ["POST", "/api/users/sync-dnn", {}],
  ["POST", "/api/users/unlink-dnn", {}],
  ["POST", "/api/users/heartbeat", {}],
  ["GET", "/api/users/lookup?q=DN-1234567890", undefined],
  ["POST", "/api/users/presence", { userIds: [BOB] }],
  ["POST", "/api/users/in-call", { roomSlug: "x" }],
  ["POST", "/api/users/call-invite", { toUserId: BOB, roomSlug: "x" }],
  ["POST", "/api/users/call-respond", { callId: "nope", action: "decline" }],
  ["GET", "/api/users/events", undefined],
];

describe("account token on every user endpoint", () => {
  for (const [method, path, body] of USER_ENDPOINTS) {
    it(`${method} ${path}`, async () => {
      const missing = await call(method, path, { body });
      expect(missing.status).toBe(401);
      expect(missing.data.error).toBe("missing_token");

      const garbage = await call(method, path, { body, token: "not-a-jwt" });
      expect(garbage.status).toBe(401);

      const forged = await call(method, path, { body, token: await accessToken(ALICE, {}, "stranger") });
      expect(forged.status).toBe(401);
      expect(forged.data.error).toBe("invalid_token");

      const now = Math.floor(Date.now() / 1000);
      const expired = await call(method, path, { body, token: await accessToken(ALICE, { claims: { iat: now - 900, exp: now - 600 } }) });
      expect(expired.status).toBe(401);
      expect(expired.data.error).toBe("token_expired");

      const wrongClient = await call(method, path, { body, token: await accessToken(ALICE, { claims: { azp: "company-bomprice" } }) });
      expect(wrongClient.status).toBe(401);
      expect(wrongClient.data.error).toBe("wrong_audience");

      const idToken = await call(method, path, { body, token: await accessToken(ALICE, { claims: { typ: "ID", aud: "off42" } }) });
      expect(idToken.status).toBe(401);

      const otherIssuer = await call(method, path, { body, token: await accessToken(ALICE, { claims: { iss: "https://auth.nomoreda.com/realms/projects" } }) });
      expect(otherIssuer.status).toBe(401);

      const future = await call(method, path, { body, token: await accessToken(ALICE, { claims: { nbf: now + 3600 } }) });
      expect(future.status).toBe(401);

      const unknownKid = await call(method, path, { body, token: await accessToken(ALICE, { kid: "rotated-away" }) });
      expect(unknownKid.status).toBe(401);

      const roomTok = (await guestToken("users-room")).token;
      const withRoomToken = await call(method, path, { body, token: roomTok });
      expect(withRoomToken.status).toBe(401);
      expect(withRoomToken.data.error).toBe("account_required");

      const ok = await call(method, path, { body, token: await accessToken(ALICE) });
      expect([200, 404]).toContain(ok.status); // call-respond to an unknown call answers 404 after authenticating
      if (ok.status === 404) expect(ok.data.error).toBe("unknown_call");
    });
  }

  it("accepts ES256 tokens", async () => {
    const r = await call("POST", "/api/users/heartbeat", { token: await accessToken(ALICE, {}, "ec") });
    expect(r.status).toBe(200);
  });
});

describe("directory stores only sub, Dannie ID and name", () => {
  it("ignores emails, phones and ids sent by the client", async () => {
    const token = await accessToken(ALICE, { dncc_id: "DN-1000000001", claims: { email: "a@example.com", phone_number: "+37060000000" } });
    const r = await call("POST", "/api/users/sync-dnn", { token, body: {
      userId: BOB, dnccId: "DN-9999999999", primaryEmail: "x@example.com", phone: "+37061111111", displayName: "Client name" } });
    expect(r.status).toBe(200);
    expect(r.data.user).toEqual({ userId: ALICE, dnccId: "DN-1000000001", displayName: "Name 1111" });
    const stored = await runInDurableObject(directory(), async (_, state) => Object.fromEntries(await state.storage.list()));
    expect(Object.keys(stored)).toEqual([`user:${ALICE}`]);
    expect(Object.keys(stored[`user:${ALICE}`]).sort()).toEqual(["dnccId", "lastSeen", "name", "sub", "updatedAt"]);
    expect(JSON.stringify(stored)).not.toMatch(/example\.com|\+3706/);
  });

  it("takes the name from the request only when the token has none, and never a Dannie ID", async () => {
    const token = await accessToken(BOB, { name: "", dncc_id: undefined });
    const r = await call("POST", "/api/users/sync-dnn", { token, body: { displayName: "Bob B", dnccId: "DN-1000000001" } });
    expect(r.data.user).toEqual({ userId: BOB, dnccId: "", displayName: "Bob B" });
  });

  it("deletes the old relay's emails, phones and sessions on first use", async () => {
    await runInDurableObject(directory(), async (instance, state) => {
      await state.storage.put("accounts_v2", [{ userId: "u-1", primaryEmail: "old@example.com", phone: "+37060000001" }]);
      await state.storage.put("sessions_v2", { tok: "u-1" });
      await state.storage.put("users", [{ userId: "u-2", phoneHash: "abc" }]);
      instance.loaded = false;
    });
    await call("POST", "/api/users/heartbeat", { token: await accessToken(ALICE) });
    const stored = await runInDurableObject(directory(), async (_, state) => Object.fromEntries(await state.storage.list()));
    expect(Object.keys(stored).filter(k => !k.startsWith("user:"))).toEqual([]);
    expect(JSON.stringify(stored)).not.toMatch(/old@example|\+3706|phoneHash|tok/);
  });

  it("unlink removes the caller's own entry only", async () => {
    await call("POST", "/api/users/sync-dnn", { token: await accessToken(ALICE, { dncc_id: "DN-1000000001" }) });
    await call("POST", "/api/users/sync-dnn", { token: await accessToken(BOB, { dncc_id: "DN-1000000002" }) });
    const r = await call("POST", "/api/users/unlink-dnn", { token: await accessToken(BOB), body: { userId: ALICE } });
    expect(r.data).toEqual({ ok: true, removed: true });
    const look = await call("GET", "/api/users/lookup?q=DN-1000000001", { token: await accessToken(CAROL) });
    expect(look.data.matches.map(m => m.userId)).toEqual([ALICE]);
    const gone = await call("GET", "/api/users/lookup?q=DN-1000000002", { token: await accessToken(CAROL) });
    expect(gone.data.matches).toEqual([]);
  });
});

describe("lookup", () => {
  it("finds only an exact Dannie ID and answers no contacts", async () => {
    await call("POST", "/api/users/sync-dnn", { token: await accessToken(ALICE, { dncc_id: "DN-1000000001", claims: { email: "a@example.com" } }) });
    const t = await accessToken(BOB);
    for (const q of ["DN-1000000001", "dn1000000001", "DN 1000000001"]) {
      const r = await call("GET", `/api/users/lookup?q=${encodeURIComponent(q)}`, { token: t });
      expect(r.data.matches).toEqual([{ userId: ALICE, dnccId: "DN-1000000001", displayName: "Name 1111", online: true }]);
    }
    for (const q of ["a@example.com", ALICE, "DN-100000000", "1000000001", "1000000001x", "+37060000000", "Name 1111"]) {
      const r = await call("GET", `/api/users/lookup?q=${encodeURIComponent(q)}`, { token: t });
      expect(r.data.matches).toEqual([]);
    }
  });

  it("is rate limited per account", async () => {
    const t = await accessToken(CAROL);
    let last;
    for (let i = 0; i < 21; i++) last = await call("GET", "/api/users/lookup?q=DN-1000000009", { token: t });
    expect(last.status).toBe(429);
    expect(last.data.error).toBe("rate_limited");
    expect(Number(last.headers.get("Retry-After"))).toBeGreaterThan(0);
    const other = await call("GET", "/api/users/lookup?q=DN-1000000009", { token: await accessToken(BOB) });
    expect(other.status).toBe(200);
  });
});

describe("presence and calls act only as the token's account", () => {
  it("heartbeat, presence and in-call", async () => {
    const a = await accessToken(ALICE, { dncc_id: "DN-1000000001" });
    await call("POST", "/api/users/sync-dnn", { token: a });
    await call("POST", "/api/users/in-call", { token: a, body: { userId: BOB, roomSlug: "room-1" } });
    const p = await call("POST", "/api/users/presence", { token: await accessToken(CAROL), body: { userIds: [ALICE, BOB] } });
    expect(p.data.presence[ALICE]).toEqual({ online: true, inCall: true });
    expect(p.data.presence[BOB]).toEqual({ online: false, inCall: false });
  });

  it("invites and answers", async () => {
    const a = await accessToken(ALICE), b = await accessToken(BOB), c = await accessToken(CAROL);
    const inv = await call("POST", "/api/users/call-invite", { token: a, body: { fromUserId: CAROL, toUserId: BOB, roomSlug: "dm-x", audioOnly: true } });
    expect(inv.status).toBe(200);
    const evs = await call("GET", `/api/users/events?userId=${ALICE}`, { token: b });
    expect(evs.data.events).toHaveLength(1);
    expect(evs.data.events[0]).toMatchObject({ type: "call_ring", fromUserId: ALICE, toUserId: BOB, roomSlug: "dm-x" });
    const callId = inv.data.callId;
    // Someone else's events are not readable by passing their id.
    const spy = await call("GET", `/api/users/events?userId=${BOB}`, { token: c });
    expect(spy.data.events).toEqual([]);
    expect((await call("POST", "/api/users/call-respond", { token: c, body: { callId, action: "accept" } })).status).toBe(403);
    expect((await call("POST", "/api/users/call-respond", { token: a, body: { callId, action: "accept" } })).status).toBe(403);
    expect((await call("POST", "/api/users/call-respond", { token: b, body: { callId, action: "cancel" } })).status).toBe(403);
    const acc = await call("POST", "/api/users/call-respond", { token: b, body: { callId, action: "accept", fromUserId: CAROL } });
    expect(acc.status).toBe(200);
    const aEvents = await call("GET", "/api/users/events", { token: a });
    expect(aEvents.data.events).toEqual([expect.objectContaining({ type: "call_accept", fromUserId: BOB, id: callId })]);
    expect((await call("GET", "/api/users/events", { token: b })).data.events).toEqual([]);
  });

  it("caller cancels", async () => {
    const a = await accessToken(ALICE), b = await accessToken(BOB);
    const inv = await call("POST", "/api/users/call-invite", { token: a, body: { toUserId: BOB, roomSlug: "r" } });
    expect((await call("POST", "/api/users/call-respond", { token: a, body: { callId: inv.data.callId, action: "cancel" } })).status).toBe(200);
    const evs = await call("GET", "/api/users/events", { token: b });
    expect(evs.data.events.map(e => e.type)).toEqual(["call_cancel"]);
  });

  it("refuses inviting oneself and rate limits invitations", async () => {
    const a = await accessToken(ALICE);
    expect((await call("POST", "/api/users/call-invite", { token: a, body: { toUserId: ALICE, roomSlug: "r" } })).status).toBe(400);
    let last;
    for (let i = 0; i < 31; i++) last = await call("POST", "/api/users/call-invite", { token: a, body: { toUserId: BOB, roomSlug: "r" } });
    expect(last.status).toBe(429);
  });

  it("rings expire", async () => {
    const a = await accessToken(ALICE), b = await accessToken(BOB);
    await call("POST", "/api/users/call-invite", { token: a, body: { toUserId: BOB, roomSlug: "r" } });
    await runInDurableObject(directory(), (instance) => { const base = Date.now(); instance.clock = () => base + 46_000; });
    expect((await call("GET", "/api/users/events", { token: b })).data.events).toEqual([]);
  });
});

describe("directory retention", () => {
  it("removes entries not seen for 180 days", async () => {
    await call("POST", "/api/users/sync-dnn", { token: await accessToken(ALICE, { dncc_id: "DN-1000000001" }) });
    const keys = await runInDurableObject(directory(), async (instance, state) => {
      expect(await state.storage.getAlarm()).not.toBeNull();
      const base = Date.now();
      instance.clock = () => base + 181 * 24 * 3600 * 1000;
      await instance.alarm();
      return [...(await state.storage.list()).keys()];
    });
    expect(keys).toEqual([]); // every entry in this object was older than 180 days at the moved clock
  });
});
