import { runDurableObjectAlarm, runInDurableObject } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { ALICE, BOB, DAY, HOUR, accessToken, advanceRoom, call, guestToken, room, roomState } from "./helpers.js";

describe("retention", () => {
  it("an undelivered message and its file are deleted after 30 days, by the room alarm", async () => {
    const slug = "ret-expiry";
    const a = await accessToken(ALICE), b = await accessToken(BOB);
    await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: b });
    await call("POST", `/api/room/${slug}/file`, { token: a, body: { fileId: "rf", dataBase64: btoa("data") } });
    await call("POST", `/api/room/${slug}/send`, { token: a, body: { id: "e1", fileId: "rf" } });
    let st = await roomState(slug);
    expect(st.alarm).not.toBeNull();
    expect(st.alarm).toBeLessThanOrEqual(Date.now() + 30 * DAY + 1000);
    await advanceRoom(slug, 29 * DAY);
    expect((await roomState(slug)).messages.map(m => m.id)).toEqual(["e1"]);
    // The alarm fires with the clock past 30 days.
    await runInDurableObject(room(slug), (instance) => { const base = Date.now(); instance.clock = () => base + 30 * DAY + 1000; });
    expect(await runDurableObjectAlarm(room(slug))).toBe(true);
    st = await roomState(slug);
    expect(st.messages).toEqual([]);
    expect(st.files).toEqual([]);
    expect(st.storageKeys.filter(k => k.startsWith("file") || k.startsWith("msg"))).toEqual([]);
  });

  it("a file never attached to a message is deleted after 24 hours", async () => {
    const slug = "ret-unclaimed";
    const a = await accessToken(ALICE);
    await call("POST", `/api/room/${slug}/file`, { token: a, body: { fileId: "lonely", dataBase64: btoa("x") } });
    await advanceRoom(slug, 23 * HOUR);
    expect((await roomState(slug)).files).toEqual(["lonely"]);
    await advanceRoom(slug, 25 * HOUR);
    const st = await roomState(slug);
    expect(st.files).toEqual([]);
    expect(st.storageKeys.filter(k => k.startsWith("file"))).toEqual([]);
  });

  it("files leave with messages evicted by the 300-message cap", async () => {
    const slug = "ret-evict";
    const a = await accessToken(ALICE), b = await accessToken(BOB);
    await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: b });
    await call("POST", `/api/room/${slug}/file`, { token: a, body: { fileId: "first", dataBase64: btoa("first") } });
    await call("POST", `/api/room/${slug}/send`, { token: a, body: { id: "m0", fileId: "first" } });
    for (let i = 1; i <= 300; i++) await call("POST", `/api/room/${slug}/send`, { token: a, body: { id: `m${i}`, body: `n${i}` } });
    const st = await roomState(slug);
    expect(st.messages).toHaveLength(300);
    expect(st.messages.some(m => m.id === "m0")).toBe(false);
    expect(st.files).toEqual([]);
    expect(st.storageKeys.filter(k => k.startsWith("file"))).toEqual([]);
  });

  it("deleting a message deletes its file", async () => {
    const slug = "ret-delete-file";
    const a = await accessToken(ALICE), b = await accessToken(BOB);
    await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: b });
    await call("POST", `/api/room/${slug}/file`, { token: a, body: { fileId: "df", dataBase64: btoa("x") } });
    await call("POST", `/api/room/${slug}/send`, { token: a, body: { id: "dm1", fileId: "df" } });
    await call("POST", `/api/room/${slug}/delete-msg`, { token: a, body: { messageId: "dm1" } });
    expect((await roomState(slug)).storageKeys.filter(k => k.startsWith("file"))).toEqual([]);
  });

  it("a guest whose token lapsed stops holding messages for others", async () => {
    const slug = "ret-guest";
    const a = await accessToken(ALICE), b = await accessToken(BOB);
    const g = await guestToken(slug);
    await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: b });
    await call("POST", `/api/room/${slug}/send`, { token: a, body: { id: "gm", body: "x" } });
    await call("POST", `/api/room/${slug}/ack`, { token: b, body: { messageIds: ["gm"], status: "read" } });
    expect((await roomState(slug)).messages[0].pending).toEqual([g.principal]);
    await advanceRoom(slug, 13 * HOUR);
    const st = await roomState(slug);
    expect(st.messages).toEqual([]);
    expect(st.members).not.toContain(g.principal);
  });

  it("a room without activity for 30 days is deleted completely", async () => {
    const slug = "ret-idle";
    const a = await accessToken(ALICE);
    await call("POST", `/api/room/${slug}/create`, { token: a, body: { hostKey: "k" } });
    await call("POST", `/api/room/${slug}/send`, { token: a, body: { id: "i1", body: "x" } });
    const st = await roomState(slug);
    expect(st.storageKeys).toContain("meta");
    expect((await advanceRoom(slug, 29 * DAY)).deletedRoom).toBe(false);
    expect((await advanceRoom(slug, 30 * DAY)).deletedRoom).toBe(true);
    const keys = await runInDurableObject(room(slug), async (_, state) => [...(await state.storage.list()).keys()]);
    expect(keys).toEqual([]);
    // The slug starts fresh: someone else may now create it.
    const again = await call("POST", `/api/room/${slug}/create`, { token: await accessToken(BOB), body: {} });
    expect(again.data.isHost).toBe(true);
  });

  it("receipts older than 30 days are dropped", async () => {
    const slug = "ret-receipts";
    const a = await accessToken(ALICE), b = await accessToken(BOB);
    await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: b });
    await call("POST", `/api/room/${slug}/send`, { token: a, body: { id: "rc", body: "x" } });
    await call("POST", `/api/room/${slug}/ack`, { token: b, body: { messageIds: ["rc"], status: "read" } });
    expect((await roomState(slug)).receipts).toEqual({ rc: "read" });
    await runInDurableObject(room(slug), (i) => { i.meta.lastActivity = Date.now() + 20 * DAY; });
    await advanceRoom(slug, 31 * DAY);
    expect((await roomState(slug)).receipts).toEqual({});
  });

  it("data of the old relay in a room is discarded", async () => {
    const slug = "ret-legacy";
    await runInDurableObject(room(slug), async (_, state) => {
      await state.storage.put("messages", [{ id: "old", body: "legacy", senderId: "u-1" }]);
      await state.storage.put("filemeta:old", { fileId: "old", totalChunks: 1 });
      await state.storage.put("file:old:0", "AAAA");
    });
    const r = await call("GET", `/api/room/${slug}/poll?chatOnly=1`, { token: await accessToken(ALICE) });
    expect(r.data.messages).toEqual([]);
    const st = await roomState(slug);
    expect(st.storageKeys.filter(k => k !== "meta" && k !== "members")).toEqual([]);
  });
});
