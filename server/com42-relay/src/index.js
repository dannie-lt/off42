// COM42 relay (com.off42.cc): the call page, the user directory for signed-in OFF42 accounts and per-room chat/call
// relays. Sign-in happens only on login.dannie.cc; this Worker verifies its access tokens and issues short-lived
// room tokens for guests. See README.md (what is stored, for how long) and API.md (endpoints).

import guestHtml from "../../../web/com42-guest/index.html";
import rnnoiseWasm from "../../../web/com42-guest/voice/rnnoise.bin";
import rnnoiseScript from "../../../web/com42-guest/voice/rnnoise.txt";
import voiceNotice from "../../../web/com42-guest/voice/NOTICE.txt";
import { ALLOWED_ORIGINS, MAX_SUMMARY_SLUGS } from "./constants.js";
import { AuthError, bearerOf, isRoomToken, verifyAccessToken, verifyRoomToken } from "./auth.js";
import { cleanSlug } from "./directory.js";

export { UserDirectory } from "./directory.js";
export { CallRoom } from "./room.js";

function allowedOrigins(env) {
  const extra = String(env?.ALLOWED_ORIGINS || "").split(",").map(s => s.trim()).filter(Boolean);
  return new Set([...ALLOWED_ORIGINS, ...extra]);
}

function corsHeaders(request, env) {
  const origin = request.headers.get("Origin");
  if (!origin || !allowedOrigins(env).has(origin)) return {};
  return {
    "Access-Control-Allow-Origin": origin,
    "Access-Control-Allow-Methods": "GET, POST, OPTIONS",
    "Access-Control-Allow-Headers": "Content-Type, Authorization",
    "Access-Control-Max-Age": "600",
    Vary: "Origin",
  };
}

function json(request, env, data, status = 200, extraHeaders = {}) {
  return new Response(JSON.stringify(data), {
    status,
    headers: { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-store", ...corsHeaders(request, env), ...extraHeaders },
  });
}

function result(request, env, res) {
  if (res && res.ok === false) {
    const { status = 400, ...rest } = res;
    const headers = rest.retryAfter ? { "Retry-After": String(rest.retryAfter) } : {};
    return json(request, env, rest, status, headers);
  }
  return json(request, env, res);
}

function authFailure(request, env, e) {
  if (e instanceof AuthError) {
    const headers = e.status === 401 ? { "WWW-Authenticate": `Bearer error="${e.code}"` } : {};
    return json(request, env, { ok: false, error: e.code }, e.status, headers);
  }
  throw e;
}

async function readJson(request) {
  if (request.method !== "POST") return {};
  const text = await request.text();
  if (!text) return {};
  try {
    const v = JSON.parse(text);
    return v && typeof v === "object" && !Array.isArray(v) ? v : {};
  } catch (_) {
    return {};
  }
}

/** A signed-in OFF42 account (login.dannie.cc access token), or an AuthError. */
async function requireAccount(request, env) {
  const token = bearerOf(request);
  if (!token) throw new AuthError("missing_token");
  if (isRoomToken(token)) throw new AuthError("account_required", 401);
  return verifyAccessToken(token, env);
}

/** The caller inside one room: account token (principal u:<sub>) or a room token for this slug. */
async function roomAuth(request, env, slug) {
  const token = bearerOf(request);
  if (!token) throw new AuthError("missing_token");
  if (isRoomToken(token)) {
    const t = await verifyRoomToken(env, token, slug);
    return { principal: t.principal, name: t.name, kind: t.principal.startsWith("u:") ? "user" : "guest" };
  }
  const a = await verifyAccessToken(token, env);
  return { principal: `u:${a.sub}`, name: a.name, kind: "user", account: a };
}

async function optionalAccount(request, env) {
  const token = bearerOf(request);
  if (!token || isRoomToken(token)) return null;
  return verifyAccessToken(token, env);
}

async function iceServers(env, ip) {
  const fallback = {
    iceServers: [
      { urls: "stun:stun.cloudflare.com:3478" },
      { urls: "stun:stun.l.google.com:19302" },
    ],
    turnEnabled: false,
  };
  if (!env.CF_TURN_KEY_ID || !env.CF_TURN_API_TOKEN) return fallback;
  if (!await env.USER_DIRECTORY.getByName("global").allowTurn(ip)) return fallback;
  try {
    const r = await fetch(`https://rtc.live.cloudflare.com/v1/turn/keys/${env.CF_TURN_KEY_ID}/credentials/generate-ice-servers`, {
      method: "POST",
      headers: { Authorization: `Bearer ${env.CF_TURN_API_TOKEN}`, "Content-Type": "application/json" },
      body: JSON.stringify({ ttl: 43200 }),
    });
    if (r.ok) {
      const data = await r.json();
      if (data.iceServers) return { iceServers: data.iceServers, turnEnabled: true };
    }
  } catch (_) { /* STUN only */ }
  return fallback;
}

const USER_ROUTES = {
  "POST sync-dnn": (dir, a, body) => dir.sync(a, body),
  "POST unlink-dnn": (dir, a) => dir.unlink(a),
  "POST heartbeat": (dir, a) => dir.heartbeat(a),
  "GET lookup": (dir, a, body, url) => dir.lookup(a, url.searchParams.get("q") || ""),
  "POST presence": (dir, a, body) => dir.presence(a, body.userIds),
  "POST in-call": (dir, a, body) => dir.setInCall(a, body.roomSlug),
  "POST call-invite": (dir, a, body) => dir.callInvite(a, body),
  "POST call-respond": (dir, a, body) => dir.callRespond(a, body),
  "GET events": (dir, a, body, url) => dir.pollEvents(a, url.searchParams.get("inCall") || ""),
};

const ROOM_ROUTES = {
  "POST join": (s, slug, a, b) => s.join(slug, a, b),
  "POST admit": (s, slug, a, b) => s.admit(slug, a, b),
  "POST waiting-room": (s, slug, a, b) => s.setWaitingRoom(slug, a, b),
  "POST leave": (s, slug, a, b) => s.leave(slug, a, b),
  "POST status": (s, slug, a, b) => s.status(slug, a, b),
  "POST moderate": (s, slug, a, b) => s.moderate(slug, a, b),
  "POST signal": (s, slug, a, b) => s.signal(slug, a, b),
  "POST send": (s, slug, a, b) => s.send(slug, a, b),
  "POST file": (s, slug, a, b) => s.storeFile(slug, a, b),
  "POST ack": (s, slug, a, b) => s.ack(slug, a, b),
  "POST react": (s, slug, a, b) => s.react(slug, a, b),
  "POST delete-msg": (s, slug, a, b) => s.deleteMsg(slug, a, b),
  "POST annotate": (s, slug, a, b) => s.annotate(slug, a, b),
  "POST remove": (s, slug, a, b) => s.removeMember(slug, a, b),
  "POST ban": (s, slug, a, b) => s.ban(slug, a, b),
  "POST unban": (s, slug, a, b) => s.unban(slug, a, b),
  "GET members": (s, slug, a) => s.listMembers(slug, a),
  "GET summary": async (s, slug, a) => (await s.summary(slug, a)) || { ok: false, status: 404, error: "not_found" },
  "GET poll": (s, slug, a, b, url) => s.poll(slug, a, url.searchParams.get("peerId") || "", url.searchParams.get("chatOnly") === "1", numberParam(url, "ack"), numberParam(url, "strokes")),
  "GET state": (s, slug, a, b, url) => s.poll(slug, a, url.searchParams.get("peerId") || "", url.searchParams.get("chatOnly") === "1", numberParam(url, "ack"), numberParam(url, "strokes")),
};

function numberParam(url, name) {
  const n = Number(url.searchParams.get(name) ?? NaN);
  return Number.isFinite(n) ? n : null;
}

export async function handle(request, env) {
  const url = new URL(request.url);
  const path = url.pathname;
  const origin = request.headers.get("Origin");

  if (request.method === "OPTIONS") {
    return new Response(null, { status: 204, headers: corsHeaders(request, env) });
  }
  // Browsers on other sites may not call the API (native apps send no Origin; the call page is same-origin).
  if (path.startsWith("/api/") && origin && !allowedOrigins(env).has(origin)) {
    return json(request, env, { ok: false, error: "origin_not_allowed" }, 403);
  }

  if (request.method === "GET" && (path === "/" || path.startsWith("/join/"))) {
    return new Response(guestHtml, {
      status: 200,
      headers: {
        "Content-Type": "text/html; charset=utf-8",
        "Cache-Control": "no-cache",
        "Referrer-Policy": "no-referrer",
        "X-Content-Type-Options": "nosniff",
      },
    });
  }

  // Noise suppression for the call page. Bump the number in the path here and in the page when a file changes.
  const voiceFile = request.method === "GET" && {
    "/voice/1/rnnoise.js": [rnnoiseScript, "text/javascript; charset=utf-8"],
    "/voice/1/rnnoise.wasm": [rnnoiseWasm, "application/wasm"],
    "/voice/1/notice.txt": [voiceNotice, "text/plain; charset=utf-8"],
  }[path];
  if (voiceFile) {
    return new Response(voiceFile[0], {
      headers: { "Content-Type": voiceFile[1], "Cache-Control": "public, max-age=31536000, immutable", "X-Content-Type-Options": "nosniff" },
    });
  }

  // The large modules of the background replacement leave compressed in advance. The second one is above the size
  // limit for a file here, so it exists only in this form; without br the page goes on with the small model.
  if (request.method === "GET" && ["/scene/1/vision_wasm_module_internal.wasm", "/scene/2/ort.wasm"].includes(path)) {
    const accepts = request.cf?.clientAcceptEncoding || request.headers.get("Accept-Encoding") || "";
    if (!/\bbr\b/.test(accepts)) return env.ASSETS.fetch(request);
    const file = await env.ASSETS.fetch(new Request(url.href + ".br"));
    if (!file.ok) return env.ASSETS.fetch(request);
    const headers = new Headers(file.headers);
    headers.set("Content-Type", "application/wasm");
    headers.set("Content-Encoding", "br");
    headers.set("Vary", "Accept-Encoding");
    headers.delete("Content-Length");
    headers.delete("ETag");
    return new Response(file.body, { headers, encodeBody: "manual" });
  }

  if (request.method === "GET" && path === "/api/health") return json(request, env, { ok: true });

  try {
    if (request.method === "GET" && path === "/api/ice") {
      // TURN credentials cost money: only for signed-in accounts or holders of a room token.
      const token = bearerOf(request);
      if (!token) throw new AuthError("missing_token");
      if (isRoomToken(token)) {
        const slug = cleanSlug(url.searchParams.get("room"));
        if (!slug) throw new AuthError("invalid_token");
        await verifyRoomToken(env, token, slug);
      } else {
        await verifyAccessToken(token, env);
      }
      return json(request, env, await iceServers(env, request.headers.get("CF-Connecting-IP") || ""));
    }

    if (path.startsWith("/api/users/")) {
      const action = path.slice("/api/users/".length);
      const route = USER_ROUTES[`${request.method} ${action}`];
      if (!route) return json(request, env, { ok: false, error: "not_found" }, 404);
      const account = await requireAccount(request, env);
      const body = await readJson(request);
      const dir = env.USER_DIRECTORY.getByName("global");
      return result(request, env, await route(dir, account, body, url));
    }

    if (request.method === "POST" && path === "/api/rooms/summaries") {
      const account = await requireAccount(request, env);
      const body = await readJson(request);
      const slugs = Array.isArray(body.slugs) ? body.slugs.slice(0, MAX_SUMMARY_SLUGS) : [];
      const auth = { principal: `u:${account.sub}`, name: account.name, kind: "user" };
      const out = {};
      await Promise.all(slugs.map(async (raw) => {
        const slug = cleanSlug(raw);
        if (!slug) return;
        const s = await env.CALL_ROOM.getByName(slug).summary(slug, auth);
        if (s) out[slug] = s;
      }));
      return json(request, env, { ok: true, summaries: out });
    }

    if (path.startsWith("/api/room/")) {
      const rest = path.slice("/api/room/".length).split("/");
      const slug = cleanSlug(decodeURIComponent(rest[0] || ""));
      const action = rest[1] || "";
      if (!slug || !action) return json(request, env, { ok: false, error: "not_found" }, 404);
      const stub = env.CALL_ROOM.getByName(slug);
      const ip = request.headers.get("CF-Connecting-IP") || "";

      if (request.method === "POST" && action === "token") {
        const account = await optionalAccount(request, env);
        return result(request, env, await stub.issueToken(slug, account, await readJson(request), ip));
      }
      if (request.method === "POST" && action === "create") {
        const token = bearerOf(request);
        const auth = token ? await roomAuth(request, env, slug) : null;
        return result(request, env, await stub.createRoom(slug, auth ? strip(auth) : null, null, await readJson(request), ip));
      }
      if (request.method === "GET" && action === "file" && rest[2]) {
        const auth = await roomAuth(request, env, slug);
        return result(request, env, await stub.fetchFile(slug, strip(auth), rest[2]));
      }
      const route = ROOM_ROUTES[`${request.method} ${action}`];
      if (!route) return json(request, env, { ok: false, error: "not_found" }, 404);
      const auth = await roomAuth(request, env, slug);
      const body = await readJson(request);
      return result(request, env, await route(stub, slug, strip(auth), body, url));
    }
  } catch (e) {
    return authFailure(request, env, e);
  }

  return new Response("Not found", { status: 404 });
}

function strip(auth) {
  return { principal: auth.principal, name: auth.name, kind: auth.kind };
}

export default {
  fetch: handle,
};
