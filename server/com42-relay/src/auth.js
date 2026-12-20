// Who is calling: a login.dannie.cc account (access token, verified against the realm JWKS) or a room token issued by
// this relay (HMAC, scoped to one room). The relay keeps no passwords, sessions, emails or phone numbers.

import {
  CLOCK_SKEW,
  DEFAULT_OIDC_CLIENTS,
  DEFAULT_OIDC_ISSUER,
  JWKS_CACHE_TTL,
  JWKS_REFETCH_MIN_INTERVAL,
  MAX_NAME_CHARS,
  ROOM_TOKEN_PREFIX,
  ROOM_TOKEN_TTL,
} from "./constants.js";

const enc = new TextEncoder();
const dec = new TextDecoder();

export class AuthError extends Error {
  constructor(code, status = 401) {
    super(code);
    this.code = code;
    this.status = status;
  }
}

export function b64urlEncode(bytes) {
  const arr = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  let s = "";
  for (let i = 0; i < arr.length; i++) s += String.fromCharCode(arr[i]);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

export function b64urlDecode(text) {
  const s = String(text).replace(/-/g, "+").replace(/_/g, "/");
  const padded = s + "=".repeat((4 - (s.length % 4)) % 4);
  const bin = atob(padded);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

export function oidcIssuer(env) {
  return String(env?.OIDC_ISSUER || DEFAULT_OIDC_ISSUER).replace(/\/+$/, "");
}

function oidcClients(env) {
  const raw = env?.OIDC_CLIENT_IDS;
  if (!raw) return DEFAULT_OIDC_CLIENTS;
  return String(raw).split(",").map(s => s.trim()).filter(Boolean);
}

// --- JWKS cache (per isolate) ---

const jwks = { url: "", keys: [], fetchedAt: 0, imported: new Map() };

async function loadJwks(env, force) {
  const url = env?.OIDC_JWKS_URL || `${oidcIssuer(env)}/protocol/openid-connect/certs`;
  const now = Date.now();
  if (jwks.url !== url) {
    jwks.url = url;
    jwks.keys = [];
    jwks.fetchedAt = 0;
    jwks.imported.clear();
  }
  const fresh = jwks.fetchedAt && now - jwks.fetchedAt < JWKS_CACHE_TTL;
  if (fresh && !force) return jwks.keys;
  if (force && jwks.fetchedAt && now - jwks.fetchedAt < JWKS_REFETCH_MIN_INTERVAL) return jwks.keys;
  let res;
  try {
    res = await fetch(url, { headers: { Accept: "application/json" } });
  } catch (_) {
    if (jwks.keys.length) return jwks.keys;
    throw new AuthError("jwks_unavailable", 503);
  }
  if (!res.ok) {
    if (jwks.keys.length) return jwks.keys;
    throw new AuthError("jwks_unavailable", 503);
  }
  const body = await res.json().catch(() => ({}));
  jwks.keys = Array.isArray(body.keys) ? body.keys : [];
  jwks.fetchedAt = now;
  jwks.imported.clear();
  return jwks.keys;
}

async function importJwk(jwk, alg) {
  const cacheKey = `${jwk.kid}|${alg}`;
  if (jwks.imported.has(cacheKey)) return jwks.imported.get(cacheKey);
  let key;
  if (alg === "RS256" && jwk.kty === "RSA") {
    key = await crypto.subtle.importKey("jwk", { kty: "RSA", n: jwk.n, e: jwk.e, alg: "RS256", ext: true },
      { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" }, false, ["verify"]);
  } else if (alg === "ES256" && jwk.kty === "EC" && jwk.crv === "P-256") {
    key = await crypto.subtle.importKey("jwk", { kty: "EC", crv: "P-256", x: jwk.x, y: jwk.y, ext: true },
      { name: "ECDSA", namedCurve: "P-256" }, false, ["verify"]);
  } else {
    return null;
  }
  jwks.imported.set(cacheKey, key);
  return key;
}

function parseJson(bytes) {
  try { return JSON.parse(dec.decode(bytes)); } catch (_) { return null; }
}

/**
 * Verifies a login.dannie.cc access token. Accepts RS256/ES256 signatures by a key of the realm JWKS, `iss` equal to
 * the issuer, `typ` "Bearer" (ID and refresh tokens are refused), `azp` one of the OFF42 clients, a valid `exp`, `nbf`
 * and `iat` (60 s skew), and a `sub`. Returns the account: sub, Dannie ID, display name.
 */
export async function verifyAccessToken(token, env, now = Date.now()) {
  const parts = String(token || "").split(".");
  if (parts.length !== 3) throw new AuthError("invalid_token");
  const header = parseJson(safeDecode(parts[0]));
  const claims = parseJson(safeDecode(parts[1]));
  if (!header || !claims) throw new AuthError("invalid_token");
  const alg = header.alg;
  if (alg !== "RS256" && alg !== "ES256") throw new AuthError("invalid_token");
  if (!header.kid) throw new AuthError("invalid_token");

  let keys = await loadJwks(env, false);
  let jwk = keys.find(k => k.kid === header.kid);
  if (!jwk) {
    keys = await loadJwks(env, true);
    jwk = keys.find(k => k.kid === header.kid);
  }
  if (!jwk || (jwk.use && jwk.use !== "sig")) throw new AuthError("invalid_token");
  const key = await importJwk(jwk, alg);
  if (!key) throw new AuthError("invalid_token");
  const algo = alg === "RS256" ? { name: "RSASSA-PKCS1-v1_5" } : { name: "ECDSA", hash: "SHA-256" };
  const ok = await crypto.subtle.verify(algo, key, safeDecode(parts[2]), enc.encode(`${parts[0]}.${parts[1]}`));
  if (!ok) throw new AuthError("invalid_token");

  if (claims.iss !== oidcIssuer(env)) throw new AuthError("invalid_token");
  const nowSec = now / 1000;
  const skew = CLOCK_SKEW / 1000;
  if (typeof claims.exp !== "number" || claims.exp + skew < nowSec) throw new AuthError("token_expired");
  if (typeof claims.nbf === "number" && claims.nbf - skew > nowSec) throw new AuthError("invalid_token");
  if (typeof claims.iat === "number" && claims.iat - skew > nowSec) throw new AuthError("invalid_token");
  if (claims.typ !== "Bearer") throw new AuthError("invalid_token");
  if (!oidcClients(env).includes(claims.azp)) throw new AuthError("wrong_audience");
  const sub = typeof claims.sub === "string" ? claims.sub.trim() : "";
  if (!sub || sub.length > 64 || !/^[A-Za-z0-9_-]+$/.test(sub)) throw new AuthError("invalid_token");

  const given = typeof claims.given_name === "string" ? claims.given_name : "";
  const family = typeof claims.family_name === "string" ? claims.family_name : "";
  const name = (typeof claims.name === "string" && claims.name.trim()) || [given, family].filter(Boolean).join(" ");
  return {
    sub: sub.toLowerCase(),
    dnccId: normalizeDnccId(claims.dncc_id || claims.dnn_id) || "",
    name: cleanName(name),
    exp: claims.exp,
  };
}

function safeDecode(part) {
  try { return b64urlDecode(part); } catch (_) { throw new AuthError("invalid_token"); }
}

/** `DN-` followed by exactly ten digits (the realm's `dncc_id`); spaces and a missing hyphen are tolerated, the `DN` is required. */
export function normalizeDnccId(raw) {
  const s = String(raw || "").trim().toUpperCase().replace(/\s+/g, "");
  const m = /^DN-?(\d{10})$/.exec(s);
  return m ? `DN-${m[1]}` : "";
}

export function cleanName(raw, fallback = "") {
  const s = String(raw || "").replace(/[\u0000-\u001f\u007f]/g, " ").replace(/\s+/g, " ").trim().slice(0, MAX_NAME_CHARS);
  return s || fallback;
}

// --- Room tokens ---

async function hmacKey(secret) {
  return crypto.subtle.importKey("raw", enc.encode(secret), { name: "HMAC", hash: "SHA-256" }, false, ["sign", "verify"]);
}

export function roomTokenSecret(env) {
  const s = env?.ROOM_TOKEN_SECRET;
  return typeof s === "string" && s.length >= 32 ? s : "";
}

/** `rt1.<payload>.<HMAC-SHA256>`; payload `{ r: slug, p: principal, n: name, iat, exp }` (seconds). */
export async function issueRoomToken(env, { slug, principal, name }, now = Date.now()) {
  const secret = roomTokenSecret(env);
  if (!secret) throw new AuthError("room_tokens_unavailable", 503);
  const iat = Math.floor(now / 1000);
  const exp = iat + Math.floor(ROOM_TOKEN_TTL / 1000);
  const payload = b64urlEncode(enc.encode(JSON.stringify({ r: slug, p: principal, n: cleanName(name), iat, exp })));
  const sig = await crypto.subtle.sign("HMAC", await hmacKey(secret), enc.encode(`${ROOM_TOKEN_PREFIX}${payload}`));
  return { token: `${ROOM_TOKEN_PREFIX}${payload}.${b64urlEncode(sig)}`, expiresAt: exp * 1000 };
}

export function isRoomToken(token) {
  return String(token || "").startsWith(ROOM_TOKEN_PREFIX);
}

export async function verifyRoomToken(env, token, slug, now = Date.now()) {
  const secret = roomTokenSecret(env);
  if (!secret) throw new AuthError("room_tokens_unavailable", 503);
  const raw = String(token || "");
  if (!raw.startsWith(ROOM_TOKEN_PREFIX)) throw new AuthError("invalid_token");
  const rest = raw.slice(ROOM_TOKEN_PREFIX.length).split(".");
  if (rest.length !== 2) throw new AuthError("invalid_token");
  let sig;
  try { sig = b64urlDecode(rest[1]); } catch (_) { throw new AuthError("invalid_token"); }
  const ok = await crypto.subtle.verify("HMAC", await hmacKey(secret), sig, enc.encode(`${ROOM_TOKEN_PREFIX}${rest[0]}`));
  if (!ok) throw new AuthError("invalid_token");
  let payload;
  try { payload = JSON.parse(dec.decode(b64urlDecode(rest[0]))); } catch (_) { throw new AuthError("invalid_token"); }
  if (!payload || typeof payload.p !== "string" || typeof payload.r !== "string") throw new AuthError("invalid_token");
  if (payload.r !== slug) throw new AuthError("wrong_room", 403);
  if (typeof payload.exp !== "number" || payload.exp * 1000 < now) throw new AuthError("token_expired");
  return { principal: payload.p, name: cleanName(payload.n), expiresAt: payload.exp * 1000 };
}

export function bearerOf(request) {
  const h = request.headers.get("Authorization") || "";
  const m = /^Bearer\s+(.+)$/i.exec(h.trim());
  return m ? m[1].trim() : "";
}

export function randomId(bytes = 16) {
  const a = new Uint8Array(bytes);
  crypto.getRandomValues(a);
  return b64urlEncode(a);
}

export async function sha256Hex(text) {
  const hash = await crypto.subtle.digest("SHA-256", enc.encode(String(text)));
  return Array.from(new Uint8Array(hash)).map(b => b.toString(16).padStart(2, "0")).join("");
}

/** Constant-time comparison of two hex strings of equal length. */
export function sameHex(a, b) {
  if (typeof a !== "string" || typeof b !== "string" || a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}
