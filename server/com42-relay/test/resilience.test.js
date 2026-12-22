import { describe, expect, it } from "vitest";
import { env, evictDurableObject, runInDurableObject } from "cloudflare:test";
import { ALICE, BOB, accessToken, call, guestToken } from "./helpers.js";

const stub = slug => env.CALL_ROOM.getByName(slug);
const post = (slug, token, action, body) => call("POST", `/api/room/${slug}/${action}`, { token, body });
const poll = async (slug, token, peerId, extra = "") => (await call("GET", `/api/room/${slug}/poll?peerId=${peerId}${extra}`, { token })).data;
const chat = async (slug, token) => (await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token })).data;
/** The same storage under a new object, as after a deploy. */
const restart = slug => evictDurableObject(stub(slug));

async function meeting(slug) {
  const host = await accessToken(ALICE, { name: "Alice" });
  await post(slug, host, "create", { waitingRoom: true });
  await post(slug, host, "join", { peerId: "h" });
  const guest = (await guestToken(slug, { name: "Guest" })).token;
  await post(slug, guest, "join", { peerId: "g" });
  await post(slug, host, "admit", { actorId: "h", targetId: "g" });
  return { host, guest };
}

describe("chat of a room whose host turned someone away", () => {
  it("is closed to the declined person and to new guests, not to people already in it", async () => {
    const slug = "declined-chat";
    const { host, guest } = await meeting(slug);
    const old = (await guestToken(slug, { name: "Chat only" })).token;
    const bad = (await guestToken(slug, { name: "Stranger" })).token;
    await post(slug, bad, "join", { peerId: "x" });
    await post(slug, host, "admit", { actorId: "h", targetId: "x", allow: false });
    const again = (await guestToken(slug, { name: "Stranger again" })).token;
    await post(slug, host, "send", { id: "m1", body: "secret" });
    for (const t of [bad, again]) {
      expect((await chat(slug, t)).messages).toEqual([]);
      for (const [method, action, body] of [["POST", "send", { body: "x" }], ["GET", "members"], ["POST", "react", { messageId: "m1", emoji: "👍" }],
        ["POST", "ack", { messageIds: ["m1"] }], ["POST", "file", { dataBase64: "eA==" }]]) {
        const r = await call(method, `/api/room/${slug}/${action}`, { token: t, body });
        expect([action, r.status, r.data.error]).toEqual([action, 403, "not_admitted"]);
      }
    }
    for (const t of [guest, old]) expect((await chat(slug, t)).messages.filter(m => !m.isSystem).map(m => m.body)).toEqual(["secret"]);
    // An account that never asked to enter keeps the documented access by link.
    expect((await post(slug, await accessToken(BOB), "send", { body: "hi" })).status).toBe(200);
    // Let in later, the same person can read what comes next.
    await post(slug, again, "join", { peerId: "y" });
    await post(slug, host, "admit", { actorId: "h", targetId: "y" });
    await post(slug, host, "send", { id: "m2", body: "welcome" });
    expect((await poll(slug, again, "y")).messages.filter(m => !m.isSystem).map(m => m.body)).toEqual(["welcome"]);
  });

  it("stays closed to a banned guest with a new identity, also after a restart", async () => {
    const slug = "banned-chat";
    const { host } = await meeting(slug);
    await post(slug, host, "ban", { targetPeerId: "g" });
    await restart(slug);
    const back = (await guestToken(slug, { name: "Back" })).token;
    await post(slug, host, "send", { body: "after ban" });
    expect((await chat(slug, back)).messages).toEqual([]);
  });

  it("a message only the declined person was to get waits for the next one", async () => {
    const slug = "declined-held";
    const host = await accessToken(ALICE);
    await post(slug, host, "create", { waitingRoom: true });
    await post(slug, host, "join", { peerId: "h" });
    await post(slug, host, "send", { id: "first", body: "hello" });
    const bad = (await guestToken(slug)).token;
    await post(slug, bad, "join", { peerId: "x" });
    await post(slug, host, "admit", { actorId: "h", targetId: "x", allow: false });
    expect((await chat(slug, bad)).messages).toEqual([]);
    expect((await chat(slug, await accessToken(BOB))).messages.filter(m => !m.isSystem).map(m => m.id)).toEqual(["first"]);
  });
});

describe("a restart of the relay during a call", () => {
  it("keeps the peers, the host and the drawing rights", async () => {
    const slug = "restart-call";
    const { host, guest } = await meeting(slug);
    await post(slug, host, "moderate", { actorId: "h", targetId: "g", action: "draw_off" });
    await post(slug, guest, "status", { peerId: "g", micMuted: true });
    await poll(slug, host, "h");
    await restart(slug);
    const now = await poll(slug, guest, "g");
    expect(now).toMatchObject({ status: "admitted", hostPeerId: "h" });
    expect(now.peers.map(p => [p.peerId, p.micMuted, p.canDraw]).sort()).toEqual([["g", true, false], ["h", false, true]]);
    expect(await poll(slug, host, "h")).toMatchObject({ status: "admitted", isHost: true });
  });

  it("does not bring back a finished call or someone removed from it", async () => {
    const slug = "restart-ended";
    const { host, guest } = await meeting(slug);
    await post(slug, host, "moderate", { actorId: "h", targetId: "g", action: "kick" });
    await poll(slug, host, "h");
    await restart(slug);
    expect((await poll(slug, host, "h")).peers.map(p => p.peerId)).toEqual(["h"]);
    expect((await post(slug, guest, "join", { peerId: "g2" })).data.status).toBe("waiting");
    await post(slug, host, "leave", { peerId: "h", endForAll: true });
    await restart(slug);
    expect(await poll(slug, host, "h")).toMatchObject({ status: "removed", ended: true });
  });

  it("an old record returns nobody to the call but keeps the approval for ten minutes", async () => {
    const slug = "restart-late";
    const { guest } = await meeting(slug);
    await runInDurableObject(stub(slug), async r => {
      await r.saveCall();
      const c = await r.ctx.storage.get("call");
      await r.ctx.storage.put("call", { ...c, at: c.at - 200000 });
    });
    await restart(slug);
    expect(await poll(slug, guest, "g")).toMatchObject({ status: "removed", ended: false });
    expect((await post(slug, guest, "join", { peerId: "g" })).data.status).toBe("admitted");
  });
});

describe("signals", () => {
  it("stay until the page confirms them and are not doubled by a repeated request", async () => {
    const slug = "signal-ack";
    const { host, guest } = await meeting(slug);
    const offer = { from: "h", to: "g", type: "offer", payload: "1", id: "same" };
    await post(slug, host, "signal", offer);
    await post(slug, host, "signal", offer);
    const first = (await poll(slug, guest, "g", "&ack=0")).signals;
    expect(first.map(s => s.type)).toEqual(["offer"]);
    expect((await poll(slug, guest, "g", "&ack=0")).signals).toEqual(first); // the first answer may have been lost
    await post(slug, host, "signal", { ...offer, id: "next", payload: "2" });
    const second = (await poll(slug, guest, "g", "&ack=" + first[0].n)).signals;
    expect(second.map(s => s.payload)).toEqual(["2"]);
    expect((await poll(slug, guest, "g", "&ack=" + second[0].n)).signals).toEqual([]);
    // Pages of earlier versions do not confirm.
    await post(slug, host, "signal", { ...offer, id: "old" });
    expect((await poll(slug, guest, "g")).signals.length).toBe(1);
    expect((await poll(slug, guest, "g")).signals.length).toBe(0);
  });
});

describe("people who went silent", () => {
  it("are listed as lost, resume with the same peer id and can be removed meanwhile", async () => {
    const slug = "lost-peer";
    const { host, guest } = await meeting(slug);
    const silence = () => runInDurableObject(stub(slug), r => { r.peers.get("g").lastSeen -= 13000; });
    await silence();
    const seen = await poll(slug, host, "h");
    expect([seen.peers.map(p => p.peerId), seen.lost]).toEqual([["h"], ["g"]]);
    expect((await post(slug, guest, "join", { peerId: "g" })).data.status).toBe("admitted");
    expect((await poll(slug, host, "h")).lost).toEqual([]);
    await silence();
    await poll(slug, host, "h");
    expect((await post(slug, host, "moderate", { actorId: "h", targetId: "g", action: "kick" })).status).toBe(200);
    expect((await poll(slug, guest, "g")).signals.map(s => s.type)).toEqual(["kicked"]);
    expect((await post(slug, guest, "join", { peerId: "g" })).data.status).toBe("waiting");
  });

  it("removal from the room also ends the right to return", async () => {
    const slug = "lost-removed";
    const { host, guest } = await meeting(slug);
    const id = (await call("GET", `/api/room/${slug}/members`, { token: host })).data.members.find(m => m.kind === "guest").id;
    await runInDurableObject(stub(slug), r => { r.peers.get("g").lastSeen -= 13000; });
    await poll(slug, host, "h");
    await post(slug, host, "remove", { target: id });
    expect((await post(slug, guest, "join", { peerId: "g" })).data.status).toBe("waiting");
  });
});

describe("a room opened by a guest who is gone", () => {
  const away = slug => runInDurableObject(stub(slug), r => { r.members.get(r.meta.creator).lastSeen -= 130000; });
  it("gets the next person as host, but only when empty, abandoned and without a host key", async () => {
    const slug = "absent-host";
    const anna = (await guestToken(slug, { name: "Anna" })).token;
    expect((await post(slug, anna, "join", { peerId: "a" })).data.isHost).toBe(true);
    await post(slug, anna, "leave", { peerId: "a" });
    const boris = (await guestToken(slug, { name: "Boris" })).token;
    expect((await post(slug, boris, "join", { peerId: "b" })).data.status).toBe("waiting");
    expect((await poll(slug, boris, "b")).status).toBe("waiting");
    await away(slug);
    expect(await poll(slug, boris, "b")).toMatchObject({ status: "admitted", isHost: true });

    const kept = "absent-registered";
    await post(kept, undefined, "create", { hostKey: "key", waitingRoom: true });
    await away(kept);
    const g = (await guestToken(kept)).token;
    expect((await post(kept, g, "join", { peerId: "g" })).data.status).toBe("waiting");
  });
});

describe("a drawing", () => {
  it("arrives in one request and is sent again only after a change", async () => {
    const slug = "draw-batch";
    const { host, guest } = await meeting(slug);
    const line = id => ({ id, x1: 0, y1: 0, x2: 1, y2: 1 });
    await post(slug, guest, "annotate", { strokes: [line("a"), line("b"), null] });
    const first = await poll(slug, host, "h", "&strokes=0");
    expect(first.strokes.map(s => s.id)).toEqual(["a", "b"]);
    expect((await poll(slug, host, "h", "&strokes=" + first.strokesRev)).strokes).toBeUndefined();
    await post(slug, host, "annotate", { erase: ["a"] });
    expect((await poll(slug, host, "h", "&strokes=" + first.strokesRev)).strokes.map(s => s.id)).toEqual(["b"]);
    expect((await poll(slug, host, "h")).strokes.map(s => s.id)).toEqual(["b"]); // earlier pages always get all of it
    await restart(slug);
    expect((await poll(slug, host, "h", "&strokes=" + first.strokesRev)).strokes).toEqual([]);
  });
});

describe("limits of storage", () => {
  it("files stay readable after a restart without being loaded into memory", async () => {
    const slug = "file-restart";
    const { host, guest } = await meeting(slug);
    const f = (await post(slug, host, "file", { fileName: "a.txt", dataBase64: "eA==" })).data;
    await post(slug, host, "send", { id: "withfile", body: "see", fileId: f.fileId, attachmentName: "a.txt" });
    await restart(slug);
    const got = await call("GET", `/api/room/${slug}/file/${f.fileId}`, { token: guest });
    expect([got.status, got.data.dataBase64]).toEqual([200, "eA=="]);
    await runInDurableObject(stub(slug), r => { r.files.set("big", { fileId: "big", size: 512 * 1024 * 1024 }); });
    expect((await post(slug, host, "file", { dataBase64: "eA==" })).data.error).toBe("room_storage_full");
  });

  it("old receipts of delivered messages make room, others stay", async () => {
    const slug = "many-receipts";
    const { host } = await meeting(slug);
    await post(slug, host, "send", { id: "alive", body: "x" });
    const left = await runInDurableObject(stub(slug), async r => {
      for (let i = 0; i < 1200; i++) r.receipts.set("old" + i, { sender: "u:x", to: [], acks: {}, status: "read", updatedAt: r.clock() });
      await r.saveReceipts();
      return [r.receipts.size, r.receipts.has("alive"), r.receipts.has("old0"), r.receipts.has("old1199")];
    });
    expect(left).toEqual([1000, true, false, true]);
  });

  it("TURN credentials are counted per address over all rooms", async () => {
    const dir = env.USER_DIRECTORY.getByName("turn-test");
    const answers = await runInDurableObject(dir, d => Array.from({ length: 121 }, () => d.allowTurn("192.0.2.1")).concat(d.allowTurn("192.0.2.2")));
    expect([answers[119], answers[120], answers[121]]).toEqual([true, false, true]);
  });
});
