import { runInDurableObject } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { ALICE, BOB, CAROL, accessToken, call, dmSlug, guestToken, room, roomState } from "./helpers.js";

const ROOM_ENDPOINTS = [
  ["POST", "join", { peerId: "p1" }], ["POST", "admit", { actorId: "p1", targetId: "p2" }],
  ["POST", "waiting-room", { actorId: "p1", enabled: false }], ["POST", "leave", { peerId: "p1" }],
  ["POST", "status", { peerId: "p1" }], ["POST", "moderate", { actorId: "p1", targetId: "p2", action: "kick" }],
  ["POST", "signal", { from: "p1", to: "p2", type: "offer" }], ["POST", "send", { body: "hi" }],
  ["POST", "file", { fileId: "f1", dataBase64: "aGk=" }], ["GET", "file/f1", undefined],
  ["POST", "ack", { messageIds: ["m"] }], ["POST", "react", { messageId: "m", emoji: "👍" }],
  ["POST", "delete-msg", { messageId: "m" }], ["POST", "annotate", { clear: true }],
  ["POST", "remove", { target: BOB }], ["POST", "ban", { target: BOB }], ["POST", "unban", { target: BOB }],
  ["GET", "members", undefined], ["GET", "summary", undefined], ["GET", "poll?chatOnly=1", undefined],
  ["GET", "state?peerId=p1", undefined],
];

describe("room endpoints require an account token or this room's token", () => {
  for (const [method, action, body] of ROOM_ENDPOINTS) {
    it(`${method} ${action}`, async () => {
      const path = `/api/room/auth-room/${action}`;
      const missing = await call(method, path, { body });
      expect(missing.status).toBe(401);
      expect((await call(method, path, { body, token: await accessToken(ALICE, {}, "stranger") })).status).toBe(401);
      const now = Math.floor(Date.now() / 1000);
      expect((await call(method, path, { body, token: await accessToken(ALICE, { claims: { exp: now - 600 } }) })).status).toBe(401);
      expect((await call(method, path, { body, token: await accessToken(ALICE, { claims: { azp: "nomoreda" } }) })).status).toBe(401);
      const foreign = (await guestToken("another-room")).token;
      const wrongRoom = await call(method, path, { body, token: foreign });
      expect(wrongRoom.status).toBe(403);
      expect(wrongRoom.data.error).toBe("wrong_room");
      const own = (await guestToken("auth-room")).token;
      const [head, payload, sig] = own.split(".").slice(0, 1).concat(own.slice(4).split("."));
      const tampered = `rt1.${payload.slice(0, -2)}AA.${sig}`;
      expect((await call(method, path, { body, token: tampered })).status).toBe(401);
      const ok = await call(method, path, { body, token: own });
      expect(ok.status).not.toBe(401);
    });
  }

  it("rejects an expired room token", async () => {
    const t = await guestToken("exp-room");
    // Issue a token from a clock 13 hours in the past.
    const old = await runInDurableObject(room("exp-room"), async (instance) => {
      const base = Date.now();
      instance.clock = () => base - 13 * 3600 * 1000;
      const r = await instance.issueToken("exp-room", null, {}, "1.1.1.1");
      instance.clock = () => Date.now();
      return r.token;
    });
    expect((await call("GET", "/api/room/exp-room/poll?chatOnly=1", { token: t.token })).status).toBe(200);
    const r = await call("GET", "/api/room/exp-room/poll?chatOnly=1", { token: old });
    expect(r.status).toBe(401);
    expect(r.data.error).toBe("token_expired");
  });
});

describe("chat: authenticated senders, recipients and deletion", () => {
  it("records the authenticated sender whatever the body claims", async () => {
    const slug = "chat-sender";
    const a = await accessToken(ALICE, { name: "Alice" });
    const g = await guestToken(slug, { name: "Gus" });
    const s = await call("POST", `/api/room/${slug}/send`, { token: a, body: { id: "m1", body: "hi", userId: BOB, sender: "Bob", peerId: "x" } });
    expect(s.status).toBe(200);
    expect(s.data.message).toMatchObject({ id: "m1", senderId: ALICE, sender: "Alice", senderKind: "user" });
    const gs = await call("POST", `/api/room/${slug}/send`, { token: g.token, body: { id: "m2", body: "yo", userId: ALICE } });
    expect(gs.data.message).toMatchObject({ senderId: g.principal, sender: "Gus", senderKind: "guest" });
    expect(g.principal).toMatch(/^g:/);
    // Reusing someone else's message id is refused.
    expect((await call("POST", `/api/room/${slug}/send`, { token: g.token, body: { id: "m1", body: "x" } })).status).toBe(409);
  });

  it("deletes a message only for its author or the host", async () => {
    const slug = "chat-delete";
    const host = await accessToken(ALICE, { name: "Alice" });
    expect((await call("POST", `/api/room/${slug}/create`, { token: host, body: { hostKey: "k1" } })).data.isHost).toBe(true);
    const b = await accessToken(BOB), c = await accessToken(CAROL);
    await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: c });
    await call("POST", `/api/room/${slug}/send`, { token: b, body: { id: "b1", body: "from bob" } });
    await call("POST", `/api/room/${slug}/send`, { token: b, body: { id: "b2", body: "from bob 2" } });
    const byCarol = await call("POST", `/api/room/${slug}/delete-msg`, { token: c, body: { messageId: "b1" } });
    expect(byCarol.status).toBe(403);
    expect((await call("POST", `/api/room/${slug}/delete-msg`, { token: b, body: { messageId: "b1" } })).status).toBe(200);
    expect((await call("POST", `/api/room/${slug}/delete-msg`, { token: host, body: { messageId: "b2" } })).status).toBe(200);
    expect((await roomState(slug)).messages).toEqual([]);
  });

  it("keeps a message until every intended recipient acknowledged it", async () => {
    const slug = "chat-acks";
    const a = await accessToken(ALICE), b = await accessToken(BOB), c = await accessToken(CAROL);
    for (const t of [a, b, c]) await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: t });
    await call("POST", `/api/room/${slug}/send`, { token: a, body: { id: "g1", body: "group" } });
    // The sender's own ack and a stranger's ack do not count.
    await call("POST", `/api/room/${slug}/ack`, { token: a, body: { messageIds: ["g1"], status: "read" } });
    const late = await guestToken(slug);
    await call("POST", `/api/room/${slug}/ack`, { token: late.token, body: { messageIds: ["g1"], status: "read" } });
    expect((await roomState(slug)).messages[0].pending.sort()).toEqual([`u:${BOB}`, `u:${CAROL}`]);
    const first = await call("POST", `/api/room/${slug}/ack`, { token: b, body: { messageIds: ["g1"], status: "read" } });
    expect(first.data.purgedCount).toBe(0);
    const carolSees = await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: c });
    expect(carolSees.data.messages.map(m => m.id)).toContain("g1");
    const second = await call("POST", `/api/room/${slug}/ack`, { token: c, body: { messageIds: ["g1"], status: "delivered" } });
    expect(second.data.purgedCount).toBe(1);
    expect((await roomState(slug)).messages).toEqual([]);
    const receipts = await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: a });
    expect(receipts.data.receipts.g1).toBe("delivered");
    // A later joiner never saw it, and other people's receipts are not shown.
    expect(late.principal).toMatch(/^g:/);
    expect((await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: b })).data.receipts).toEqual({});
  });

  it("a message sent to an empty room waits for the first person who comes", async () => {
    const slug = "chat-open";
    const a = await accessToken(ALICE);
    await call("POST", `/api/room/${slug}/send`, { token: a, body: { id: "o1", body: "anyone?" } });
    expect((await roomState(slug)).messages[0]).toMatchObject({ open: true, pending: [] });
    const g = await guestToken(slug);
    const seen = await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: g.token });
    expect(seen.data.messages.map(m => m.id)).toEqual(["o1"]);
    await call("POST", `/api/room/${slug}/ack`, { token: g.token, body: { messageIds: ["o1"], status: "read" } });
    expect((await roomState(slug)).messages).toEqual([]);
  });

  it("reactions are toggled by the authenticated person", async () => {
    const slug = "chat-react";
    const a = await accessToken(ALICE, { name: "Alice" }), b = await accessToken(BOB, { name: "Bob" });
    await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: b });
    await call("POST", `/api/room/${slug}/send`, { token: a, body: { id: "r1", body: "x" } });
    const r1 = await call("POST", `/api/room/${slug}/react`, { token: b, body: { messageId: "r1", emoji: "👍", actor: "Alice" } });
    expect(r1.data.reactions).toEqual({ "👍": ["Bob"] });
    const r2 = await call("POST", `/api/room/${slug}/react`, { token: b, body: { messageId: "r1", emoji: "👍" } });
    expect(r2.data.reactions).toEqual({});
    const stranger = await guestToken(slug);
    expect((await call("POST", `/api/room/${slug}/react`, { token: stranger.token, body: { messageId: "r1", emoji: "👍" } })).status).toBe(404);
  });
});

describe("files", () => {
  it("only the uploader and the message's recipients can download", async () => {
    const slug = "files-access";
    const a = await accessToken(ALICE), b = await accessToken(BOB);
    await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: b });
    const up = await call("POST", `/api/room/${slug}/file`, { token: a, body: { fileId: "f1", fileName: "../a.txt", dataBase64: btoa("hello") } });
    expect(up.data).toMatchObject({ ok: true, fileId: "f1", sizeBytes: 5 });
    // Before it is attached to a message, only the uploader sees it.
    expect((await call("GET", `/api/room/${slug}/file/f1`, { token: b })).status).toBe(404);
    // Someone else cannot attach it.
    expect((await call("POST", `/api/room/${slug}/send`, { token: b, body: { id: "x", fileId: "f1" } })).status).toBe(400);
    await call("POST", `/api/room/${slug}/send`, { token: a, body: { id: "fm", fileId: "f1", attachmentName: "a.txt" } });
    const g = await guestToken(slug);
    expect((await call("GET", `/api/room/${slug}/file/f1`, { token: g.token })).status).toBe(404);
    const got = await call("GET", `/api/room/${slug}/file/f1`, { token: b });
    expect(got.data).toMatchObject({ ok: true, fileName: ".._a.txt", dataBase64: btoa("hello") });
    await call("POST", `/api/room/${slug}/ack`, { token: b, body: { messageIds: ["fm"], status: "read" } });
    const st = await roomState(slug);
    expect(st.files).toEqual([]);
    expect(st.storageKeys.filter(k => k.startsWith("file"))).toEqual([]);
  });

  it("refuses files over 8 MB", async () => {
    const a = await accessToken(ALICE);
    const big = "A".repeat(Math.ceil((8 * 1024 * 1024 + 3) / 3) * 4);
    const r = await call("POST", "/api/room/files-big/file", { token: a, body: { fileId: "big", dataBase64: big } });
    expect(r.status).toBe(413);
  });
});

describe("private rooms", () => {
  it("a direct-message room admits only its two accounts", async () => {
    const slug = dmSlug(ALICE, BOB);
    const a = await accessToken(ALICE), b = await accessToken(BOB), c = await accessToken(CAROL);
    expect((await call("POST", `/api/room/${slug}/send`, { token: a, body: { id: "d1", body: "hi" } })).status).toBe(200);
    expect((await roomState(slug)).messages[0].pending).toEqual([`u:${BOB}`]);
    expect((await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: c })).status).toBe(403);
    expect((await call("POST", `/api/room/${slug}/token`, { body: {} })).status).toBe(403);
    expect((await call("POST", `/api/room/${slug}/token`, { token: c, body: {} })).status).toBe(403);
    const bobToken = await call("POST", `/api/room/${slug}/token`, { token: b, body: {} });
    expect(bobToken.status).toBe(200);
    expect(bobToken.data.principal).toBe(BOB);
    const viaRoomToken = await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: bobToken.data.token });
    expect(viaRoomToken.data.messages.map(m => m.id)).toEqual(["d1"]);
    // Nobody owns a direct room: no host, no bans.
    expect((await call("POST", `/api/room/${slug}/create`, { token: a, body: { hostKey: "z" } })).data.isHost).toBe(false);
    expect((await call("POST", `/api/room/${slug}/ban`, { token: a, body: { target: BOB } })).status).toBe(403);
  });

  it("Saved Messages admit only their owner", async () => {
    const slug = `saved-${ALICE}`;
    expect((await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: await accessToken(ALICE) })).status).toBe(200);
    expect((await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: await accessToken(BOB) })).status).toBe(403);
  });
});

describe("host, host key and bans", () => {
  it("an anonymous creator gets a guest identity tied to the host key", async () => {
    const slug = "host-key";
    const c = await call("POST", `/api/room/${slug}/create`, { body: { hostKey: "secret-key", hostName: "Org", waitingRoom: true } });
    expect(c.status).toBe(200);
    expect(c.data).toMatchObject({ ok: true, isHost: true, waitingRoom: true });
    expect(c.data.roomToken).toMatch(/^rt1\./);
    const again = await guestToken(slug, { hostKey: "secret-key" });
    expect(again.isHost).toBe(true);
    const wrong = await guestToken(slug, { hostKey: "guess" });
    expect(wrong.isHost).toBe(false);
    expect(wrong.principal).not.toBe(again.principal);
    const renewed = await guestToken(slug, { roomToken: again.token });
    expect(renewed.principal).toBe(again.principal);
    const st = await roomState(slug);
    expect(JSON.stringify(st.meta)).not.toContain("secret-key");
  });

  it("a later create by someone else does not take the room", async () => {
    const slug = "host-taken";
    await call("POST", `/api/room/${slug}/create`, { token: await accessToken(ALICE), body: { hostKey: "a" } });
    const other = await call("POST", `/api/room/${slug}/create`, { token: await accessToken(BOB), body: { hostKey: "b", waitingRoom: false } });
    expect(other.data).toMatchObject({ isHost: false, waitingRoom: true });
  });

  it("ban: removed, cannot rejoin, post or get tokens; only the host may ban", async () => {
    const slug = "ban-room";
    const host = await accessToken(ALICE);
    await call("POST", `/api/room/${slug}/create`, { token: host, body: { hostKey: "hk", waitingRoom: false } });
    const g = await guestToken(slug, { name: "Troll" });
    const b = await accessToken(BOB);
    await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: b });
    expect((await call("POST", `/api/room/${slug}/ban`, { token: b, body: { target: g.principal } })).status).toBe(403);
    expect((await call("POST", `/api/room/${slug}/ban`, { token: g.token, body: { target: BOB } })).status).toBe(403);
    await call("POST", `/api/room/${slug}/send`, { token: host, body: { id: "h1", body: "before ban" } });
    expect((await roomState(slug)).messages[0].pending).toContain(g.principal);
    const banned = await call("POST", `/api/room/${slug}/ban`, { token: host, body: { target: g.principal } });
    expect(banned.data).toMatchObject({ ok: true, banned: g.principal, waitingRoom: true });
    expect((await roomState(slug)).messages[0].pending).not.toContain(g.principal);
    for (const [m, p, body] of [["POST", "send", { body: "x" }], ["POST", "join", { peerId: "t1" }], ["GET", "poll?chatOnly=1"]]) {
      const r = await call(m, `/api/room/${slug}/${p}`, { token: g.token, body });
      expect(r.status).toBe(403);
      expect(r.data.error).toBe("banned");
    }
    expect((await call("POST", `/api/room/${slug}/token`, { body: { roomToken: g.token } })).status).toBe(403);
    // A banned account stays banned even with a fresh login.
    await call("POST", `/api/room/${slug}/ban`, { token: host, body: { target: BOB } });
    expect((await call("POST", `/api/room/${slug}/send`, { token: await accessToken(BOB), body: { body: "x" } })).status).toBe(403);
    expect((await call("POST", `/api/room/${slug}/token`, { token: await accessToken(BOB), body: {} })).status).toBe(403);
    const members = await call("GET", `/api/room/${slug}/members`, { token: host });
    expect(members.data.bans.map(x => x.id).sort()).toEqual([BOB, g.principal].sort());
    await call("POST", `/api/room/${slug}/unban`, { token: host, body: { target: BOB } });
    expect((await call("POST", `/api/room/${slug}/send`, { token: await accessToken(BOB), body: { body: "back" } })).status).toBe(200);
  });

  it("ban by call peer id and removal from the chat", async () => {
    const slug = "remove-room";
    const host = await accessToken(ALICE, { name: "Alice" });
    await call("POST", `/api/room/${slug}/create`, { token: host, body: { waitingRoom: false } });
    await call("POST", `/api/room/${slug}/join`, { token: host, body: { peerId: "hostpeer" } });
    const c = await accessToken(CAROL, { name: "Carol" });
    const j = await call("POST", `/api/room/${slug}/join`, { token: c, body: { peerId: "carolpeer" } });
    expect(j.data.status).toBe("admitted");
    await call("POST", `/api/room/${slug}/send`, { token: host, body: { id: "x1", body: "hello" } });
    const removed = await call("POST", `/api/room/${slug}/remove`, { token: host, body: { targetPeerId: "carolpeer" } });
    expect(removed.data).toEqual({ ok: true, removed: CAROL });
    expect((await roomState(slug)).messages).toEqual([]); // Carol was its only recipient
    const kicked = await call("GET", `/api/room/${slug}/state?peerId=carolpeer`, { token: c });
    expect(kicked.data.status).toBe("removed");
    expect(kicked.data.signals.map(s => s.type)).toEqual(["kicked"]);
    // Removed, not banned: Carol may come back by the link.
    expect((await call("POST", `/api/room/${slug}/join`, { token: c, body: { peerId: "carolpeer2" } })).data.status).toBe("admitted");
  });
});

describe("call actions bind peer ids to their owner", () => {
  it("status, signal, leave and moderation", async () => {
    const slug = "call-peers";
    const host = await accessToken(ALICE, { name: "Alice" });
    await call("POST", `/api/room/${slug}/create`, { token: host, body: { waitingRoom: true } });
    const hj = await call("POST", `/api/room/${slug}/join`, { token: host, body: { peerId: "h" } });
    expect(hj.data).toMatchObject({ status: "admitted", isHost: true });
    const g = await guestToken(slug, { name: "Guest" });
    const gj = await call("POST", `/api/room/${slug}/join`, { token: g.token, body: { peerId: "g" } });
    expect(gj.data.status).toBe("waiting");
    // The guest cannot admit itself or pose as the host's peer.
    expect((await call("POST", `/api/room/${slug}/admit`, { token: g.token, body: { actorId: "h", targetId: "g" } })).status).toBe(403);
    expect((await call("POST", `/api/room/${slug}/join`, { token: g.token, body: { peerId: "h" } })).status).toBe(409);
    expect((await call("GET", `/api/room/${slug}/state?peerId=h`, { token: g.token })).status).toBe(403);
    expect((await call("POST", `/api/room/${slug}/admit`, { token: host, body: { actorId: "h", targetId: "g" } })).status).toBe(200);
    expect((await call("POST", `/api/room/${slug}/signal`, { token: g.token, body: { from: "h", to: "g", type: "offer", payload: "x" } })).status).toBe(403);
    expect((await call("POST", `/api/room/${slug}/signal`, { token: g.token, body: { from: "g", to: "h", type: "offer", payload: "x" } })).status).toBe(200);
    expect((await call("POST", `/api/room/${slug}/status`, { token: g.token, body: { peerId: "h", micMuted: true } })).status).toBe(403);
    expect((await call("POST", `/api/room/${slug}/moderate`, { token: g.token, body: { actorId: "g", targetId: "h", action: "kick" } })).status).toBe(403);
    const leaveOther = await call("POST", `/api/room/${slug}/leave`, { token: g.token, body: { peerId: "h", endForAll: true } });
    expect(leaveOther.status).toBe(200);
    const still = await call("GET", `/api/room/${slug}/state?peerId=h`, { token: host });
    expect(still.data.peers.map(p => p.peerId).sort()).toEqual(["g", "h"]);
    expect(still.data.signals.map(s => s.type)).toEqual(["offer"]);
    expect((await call("POST", `/api/room/${slug}/annotate`, { token: g.token, body: { stroke: { x1: 0, y1: 0, x2: 1, y2: 1 } } })).status).toBe(200);
    const outsider = await guestToken(slug);
    expect((await call("POST", `/api/room/${slug}/annotate`, { token: outsider.token, body: { clear: true } })).status).toBe(403);
    expect((await call("POST", `/api/room/${slug}/moderate`, { token: host, body: { actorId: "h", targetId: "g", action: "kick" } })).status).toBe(200);
  });
});

describe("shared drawing and lost connections", () => {
  async function meeting(slug) {
    const host = await accessToken(ALICE, { name: "Alice" });
    await call("POST", `/api/room/${slug}/create`, { token: host, body: { waitingRoom: true } });
    await call("POST", `/api/room/${slug}/join`, { token: host, body: { peerId: "h" } });
    const g = (await guestToken(slug, { name: "Guest" })).token;
    await call("POST", `/api/room/${slug}/join`, { token: g, body: { peerId: "g" } });
    await call("POST", `/api/room/${slug}/admit`, { token: host, body: { actorId: "h", targetId: "g" } });
    const post = (token, action, body) => call("POST", `/api/room/${slug}/${action}`, { token, body });
    const state = async () => (await call("GET", `/api/room/${slug}/state?peerId=h`, { token: host })).data;
    return { host, g, post, state };
  }
  const stroke = id => ({ stroke: { id, x1: 0, y1: 0, x2: 1, y2: 1 } });

  it("anyone erases any stroke until a moderator stops them", async () => {
    const { host, g, post, state } = await meeting("draw-common");
    await post(host, "annotate", stroke("a"));
    await post(g, "annotate", stroke("b"));
    expect((await post(g, "annotate", { erase: ["a"] })).status).toBe(200);
    expect((await state()).strokes.map(s => s.id)).toEqual(["b"]);
    expect((await post(g, "moderate", { actorId: "g", targetId: "h", action: "draw_off" })).status).toBe(403);
    expect((await post(host, "moderate", { actorId: "h", targetId: "g", action: "draw_off" })).status).toBe(200);
    for (const body of [stroke("c"), { erase: ["b"] }, { clear: true }]) {
      const refused = await post(g, "annotate", body);
      expect([refused.status, refused.data.error]).toEqual([403, "draw_disabled"]);
    }
    const now = await state();
    expect(now.strokes.map(s => s.id)).toEqual(["b"]);
    expect(now.peers.map(p => [p.peerId, p.canDraw]).sort()).toEqual([["g", false], ["h", true]]);
    await post(host, "moderate", { actorId: "h", targetId: "g", action: "draw_on" });
    expect((await post(g, "annotate", stroke("d"))).status).toBe(200);
    await post(host, "moderate", { actorId: "h", action: "draw_lock" });
    expect((await post(g, "annotate", stroke("e"))).status).toBe(403);
    expect((await post(host, "annotate", stroke("f"))).status).toBe(200);
    expect((await state()).drawLocked).toBe(true);
  });

  it("a lost guest returns without approval, a removed one does not", async () => {
    const { host, g, post } = await meeting("rejoin");
    const stub = room("rejoin");
    await runInDurableObject(stub, r => { r.peers.get("g").lastSeen -= 13000; });
    const lost = await call("GET", "/api/room/rejoin/state?peerId=gone", { token: g });
    expect(lost.data).toMatchObject({ status: "removed", ended: false });
    expect((await post(g, "join", { peerId: "g2" })).data.status).toBe("admitted");
    await post(host, "moderate", { actorId: "h", targetId: "g2", action: "kick" });
    expect((await post(g, "join", { peerId: "g3" })).data.status).toBe("waiting");
  });
});

describe("summaries", () => {
  it("answer only rooms the caller belongs to", async () => {
    const a = await accessToken(ALICE), b = await accessToken(BOB), c = await accessToken(CAROL);
    await call("GET", "/api/room/sum-1/poll?chatOnly=1", { token: b });
    await call("POST", "/api/room/sum-1/send", { token: a, body: { id: "s1", body: "secret" } });
    const forBob = await call("POST", "/api/rooms/summaries", { token: b, body: { slugs: ["sum-1"] } });
    expect(forBob.data.summaries["sum-1"].lastMessage.body).toBe("secret");
    const forCarol = await call("POST", "/api/rooms/summaries", { token: c, body: { slugs: ["sum-1"] } });
    expect(forCarol.data.summaries).toEqual({});
    expect((await call("POST", "/api/rooms/summaries", { body: { slugs: ["sum-1"] } })).status).toBe(401);
  });
});
