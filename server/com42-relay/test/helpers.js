import { env, runInDurableObject } from "cloudflare:test";
import { exports } from "cloudflare:workers";

export const ISSUER = "https://login.dannie.cc/realms/projects";
export const DAY = 24 * 60 * 60 * 1000;
export const HOUR = 60 * 60 * 1000;

export const ALICE = "11111111-1111-4111-8111-111111111111";
export const BOB = "22222222-2222-4222-8222-222222222222";
export const CAROL = "33333333-3333-4333-8333-333333333333";

const enc = new TextEncoder();
const b64u = (bytes) => btoa(String.fromCharCode(...new Uint8Array(bytes))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
const b64uText = (s) => b64u(enc.encode(s));

async function signingKey(jwkText) {
  const jwk = JSON.parse(jwkText);
  if (jwk.kty === "EC") {
    return { key: await crypto.subtle.importKey("jwk", jwk, { name: "ECDSA", namedCurve: "P-256" }, false, ["sign"]),
      algo: { name: "ECDSA", hash: "SHA-256" }, alg: "ES256", kid: jwk.kid };
  }
  return { key: await crypto.subtle.importKey("jwk", jwk, { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" }, false, ["sign"]),
    algo: { name: "RSASSA-PKCS1-v1_5" }, alg: "RS256", kid: jwk.kid };
}

/** A login.dannie.cc-style access token. `opts` overrides claims; `key` picks the signing key. */
export async function accessToken(sub, opts = {}, key = "rsa") {
  const jwkText = { rsa: env.TEST_RSA_JWK, ec: env.TEST_EC_JWK, stranger: env.TEST_STRANGER_JWK }[key];
  const k = await signingKey(jwkText);
  const now = Math.floor(Date.now() / 1000);
  const claims = {
    iss: ISSUER, sub, typ: "Bearer", azp: "off42", aud: "account", iat: now, exp: now + 300,
    name: opts.name ?? "Name " + sub.slice(0, 4), dncc_id: opts.dncc_id, ...opts.claims,
  };
  for (const [k2, v] of Object.entries(claims)) if (v === undefined) delete claims[k2];
  const header = b64uText(JSON.stringify({ alg: k.alg, kid: opts.kid ?? k.kid, typ: "JWT" }));
  const payload = b64uText(JSON.stringify(claims));
  const sig = await crypto.subtle.sign(k.algo, k.key, enc.encode(`${header}.${payload}`));
  return `${header}.${payload}.${b64u(sig)}`;
}

export async function call(method, path, { token, body, origin, headers = {} } = {}) {
  const h = { ...headers };
  if (token) h.Authorization = `Bearer ${token}`;
  if (origin) h.Origin = origin;
  if (body !== undefined) h["Content-Type"] = "application/json";
  const res = await exports.default.fetch(new Request(`https://com.off42.cc${path}`, {
    method, headers: h, body: body !== undefined ? JSON.stringify(body) : undefined,
  }));
  const text = await res.text();
  let data = null;
  try { data = JSON.parse(text); } catch (_) { data = text; }
  return { status: res.status, data, headers: res.headers };
}

export async function guestToken(slug, body = {}, token) {
  const r = await call("POST", `/api/room/${slug}/token`, { body, token });
  if (r.status !== 200) throw new Error(`token ${r.status} ${JSON.stringify(r.data)}`);
  return r.data;
}

export function room(slug) {
  return env.CALL_ROOM.getByName(slug);
}

export function directory() {
  return env.USER_DIRECTORY.getByName("global");
}

export async function roomState(slug) {
  return runInDurableObject(room(slug), (instance) => instance.debugState());
}

/** Moves the room object's clock forward and runs its retention sweep. */
export async function advanceRoom(slug, ms) {
  return runInDurableObject(room(slug), async (instance) => {
    const base = instance.clock();
    instance.clock = () => base + ms;
    return instance.sweep();
  });
}

export function dmSlug(a, b) {
  const [x, y] = [a, b].sort();
  return `dm-${x}-${y}`;
}
