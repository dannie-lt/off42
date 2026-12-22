import { describe, expect, it } from "vitest";
import { exports } from "cloudflare:workers";
import { ALICE, accessToken, call, guestToken } from "./helpers.js";

describe("the old sign-in and account system is gone", () => {
  for (const [m, p] of [
    ["POST", "/api/auth/request-email-code"], ["POST", "/api/auth/verify-email-code"], ["POST", "/api/auth/request-phone-code"],
    ["GET", "/api/account/me"], ["POST", "/api/account/profile"], ["POST", "/api/account/email/add"],
    ["POST", "/api/account/email/remove"], ["POST", "/api/account/phone/remove"], ["POST", "/api/account/delete"],
    ["POST", "/api/users/register"], ["POST", "/api/users/match-contacts"],
  ]) {
    it(`${m} ${p}`, async () => {
      const r = await call(m, p, { body: m === "POST" ? { email: "a@example.com", phone: "+37060000000", hashes: ["x"] } : undefined,
        token: await accessToken(ALICE) });
      expect(r.status).toBe(404);
      expect(JSON.stringify(r.data)).not.toMatch(/previewCode|devPreviewCode|\d{6}/);
    });
  }
});

describe("CORS", () => {
  it("echoes only the OFF42 origins, never *", async () => {
    const pre = await call("OPTIONS", "/api/users/heartbeat", { origin: "https://off42.cc" });
    expect(pre.status).toBe(204);
    expect(pre.headers.get("Access-Control-Allow-Origin")).toBe("https://off42.cc");
    expect(pre.headers.get("Access-Control-Allow-Headers")).toContain("Authorization");
    const evil = await call("OPTIONS", "/api/users/heartbeat", { origin: "https://evil.example" });
    expect(evil.headers.get("Access-Control-Allow-Origin")).toBeNull();
    const evilPost = await call("POST", "/api/room/x/token", { origin: "https://evil.example", body: {} });
    expect(evilPost.status).toBe(403);
    expect(evilPost.data.error).toBe("origin_not_allowed");
    const same = await call("POST", "/api/room/cors-room/token", { origin: "https://com.off42.cc", body: {} });
    expect(same.status).toBe(200);
    expect(same.headers.get("Access-Control-Allow-Origin")).toBe("https://com.off42.cc");
    const native = await call("POST", "/api/room/cors-room/token", { body: {} });
    expect(native.status).toBe(200);
    expect(native.headers.get("Access-Control-Allow-Origin")).toBeNull();
  });
});

describe("ICE servers", () => {
  it("need an account or a room token for that room", async () => {
    expect((await call("GET", "/api/ice")).status).toBe(401);
    const g = await guestToken("ice-room");
    expect((await call("GET", "/api/ice?room=ice-room", { token: g.token })).status).toBe(200);
    expect((await call("GET", "/api/ice?room=other", { token: g.token })).status).toBe(403);
    const r = await call("GET", "/api/ice", { token: await accessToken(ALICE) });
    expect(r.status).toBe(200);
    expect(r.data.turnEnabled).toBe(false);
  });
});

describe("room tokens", () => {
  it("are rate limited per address and room", async () => {
    let last;
    for (let i = 0; i < 31; i++) last = await call("POST", "/api/room/rl-room/token", { body: {}, headers: { "CF-Connecting-IP": "203.0.113.9" } });
    expect(last.status).toBe(429);
    const elsewhere = await call("POST", "/api/room/rl-room/token", { body: {}, headers: { "CF-Connecting-IP": "203.0.113.10" } });
    expect(elsewhere.status).toBe(200);
  });

  it("carry the account for a signed-in caller", async () => {
    const r = await call("POST", "/api/room/acct-room/token", { token: await accessToken(ALICE, { name: "Alice" }), body: { name: "Mallory" } });
    expect(r.data).toMatchObject({ ok: true, principal: ALICE });
    const sent = await call("POST", "/api/room/acct-room/send", { token: r.data.token, body: { body: "hi" } });
    expect(sent.data.message).toMatchObject({ senderId: ALICE, sender: "Alice" });
  });

  it("refuse a token whose signature is not this relay's", async () => {
    const r = await call("GET", "/api/room/x/poll?chatOnly=1", { token: "rt1.eyJyIjoieCIsInAiOiJnOmEiLCJleHAiOjk5OTk5OTk5OTl9.AAAA" });
    expect(r.status).toBe(401);
  });
});

describe("the call page", () => {
  it("is served for /join/<slug>", async () => {
    const r = await call("GET", "/join/team-42");
    expect(r.status).toBe(200);
    expect(r.headers.get("Content-Type")).toContain("text/html");
    expect(r.data).toContain("apiPath('token')");
    expect(r.data).not.toContain("sendBeacon");
    expect(r.headers.get("Referrer-Policy")).toBe("no-referrer");
  });

  it("gets its noise suppression from the same origin, cached by version", async () => {
    const page = (await call("GET", "/join/team-42")).data;
    for (const [file, type] of [["rnnoise.js", "text/javascript"], ["rnnoise.wasm", "application/wasm"], ["notice.txt", "text/plain"]]) {
      const r = await exports.default.fetch(`https://com.off42.cc/voice/1/${file}`);
      expect([r.status, r.headers.get("Content-Type").split(";")[0]]).toEqual([200, type]);
      expect(r.headers.get("Cache-Control")).toContain("immutable");
      const bytes = new Uint8Array(await r.arrayBuffer());
      if (file.endsWith(".wasm")) expect([...bytes.subarray(0, 4)]).toEqual([0, 97, 115, 109]);
      if (file !== "notice.txt") expect(page).toContain(`/voice/1/${file}`);
    }
  });
});
