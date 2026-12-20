//! A fake of server/com42-relay (API of 2026-12-20: same JSON, same credential rules) for the endpoints the clients
//! use, and a fake Dannie ID token endpoint with a simulated browser, on a tiny HTTP server on 127.0.0.1. Shared by com42-core's end-to-end tests and the COM42 desktop app's tests.
#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use com42_core::account::{self, OidcEndpoints};
use com42_core::links;
use serde_json::{json, Value};

// MARK: A tiny HTTP server

pub struct Req {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

pub fn read_request(s: &mut TcpStream) -> Option<Req> {
    s.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        let n = s.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_string();
    let target = first.next()?.to_string();
    let headers: HashMap<String, String> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let len: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = s.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    let (path, q) = target.split_once('?').unwrap_or((&target, ""));
    let query = com42_core::parse_query(q).into_iter().collect();
    Some(Req { method, path: com42_core::percent_decode(path, false), query, headers, body })
}

pub fn write_json(s: &mut TcpStream, status: u16, v: &Value) {
    let body = v.to_string();
    let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
}

/// Serves requests on a background thread until the test ends; returns the base URL.
pub fn serve<F>(handler: F) -> String
where
    F: Fn(&Req) -> (u16, Value) + Send + Sync + 'static,
{
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let handler = Arc::new(handler);
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let h = handler.clone();
            std::thread::spawn(move || {
                if let Some(req) = read_request(&mut s) {
                    let (status, v) = h(&req);
                    write_json(&mut s, status, &v);
                }
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

// MARK: Fake relay (server/com42-relay API of 2026-12-20, same JSON and the same authorization rules)
//
// Credentials as on the real relay: `/api/users/*` and `/api/rooms/summaries` need a login.dannie.cc access token
// (a fake JWT from `access_token`, checked for `typ` Bearer, `azp` off42, issuer, `exp` and a well-formed `sub`; the
// signature is the literal `sig` instead of RS256), room endpoints take that token or a room token (`rt1.…`, HMAC
// replaced by a keyed SHA-256) from `POST /api/room/<slug>/token`. Identity always comes from the credential.

const ROOM_SECRET: &str = "fake-relay-room-token-secret-0123456789";
const UUID_LEN: usize = 36;

pub fn now() -> i64 {
    com42_core::now_ms()
}

fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
}

fn unb64(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s).ok()
}

/// A login.dannie.cc-shaped access token for the fake relay (the fake IdP issues these too).
pub fn access_token(sub: &str, dncc_id: &str, name: &str) -> String {
    access_token_with(&json!({"iss": account::ISSUER, "typ": "Bearer", "azp": "off42", "sub": sub, "dncc_id": dncc_id,
        "name": name, "iat": now() / 1000, "exp": now() / 1000 + 3600}))
}

/// An access token with exactly these claims (expired ones, ID tokens, other clients).
pub fn access_token_with(claims: &Value) -> String {
    format!("{}.{}.sig", b64(br#"{"alg":"RS256","typ":"JWT","kid":"fake-1"}"#), b64(claims.to_string().as_bytes()))
}

#[derive(Debug, Clone)]
pub struct AccountClaims {
    pub sub: String,
    pub dncc_id: String,
    pub name: String,
}

fn verify_access_token(token: &str) -> Result<AccountClaims, (u16, &'static str)> {
    let parts: Vec<&str> = token.split('.').collect();
    let bad = (401, "invalid_token");
    if parts.len() != 3 {
        return Err(bad);
    }
    let header: Value = unb64(parts[0]).and_then(|b| serde_json::from_slice(&b).ok()).ok_or(bad)?;
    let claims: Value = unb64(parts[1]).and_then(|b| serde_json::from_slice(&b).ok()).ok_or(bad)?;
    if !matches!(header["alg"].as_str(), Some("RS256" | "ES256"))
        || header["kid"].as_str().is_none()
        || parts[2] != "sig"
    {
        return Err(bad);
    }
    if claims["iss"] != account::ISSUER {
        return Err(bad);
    }
    let secs = now() / 1000;
    match claims["exp"].as_i64() {
        Some(exp) if exp + 60 >= secs => {}
        _ => return Err((401, "token_expired")),
    }
    if claims["typ"] != "Bearer" {
        return Err(bad);
    }
    if claims["azp"] != "off42" {
        return Err((401, "wrong_audience"));
    }
    let sub = claims["sub"].as_str().unwrap_or("").trim().to_string();
    if sub.is_empty() || sub.len() > 64 || !sub.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(bad);
    }
    Ok(AccountClaims {
        sub: sub.to_lowercase(),
        dncc_id: claims["dncc_id"].as_str().unwrap_or("").to_string(),
        name: claims["name"].as_str().unwrap_or("").to_string(),
    })
}

fn room_sig(payload: &str) -> String {
    account::pkce_challenge(&format!("{ROOM_SECRET}|rt1.{payload}"))
}

/// A room token as the relay signs it (tests use it for expired or foreign tokens).
pub fn room_token_for(slug: &str, principal: &str, name: &str, exp_ms: i64) -> String {
    let payload = b64(json!({"r": slug, "p": principal, "n": name, "iat": now() / 1000, "exp": exp_ms / 1000})
        .to_string()
        .as_bytes());
    format!("rt1.{payload}.{}", room_sig(&payload))
}

/// `(principal, name)` of a room token for `slug`.
fn verify_room_token(token: &str, slug: &str) -> Result<(String, String), (u16, &'static str)> {
    let bad = (401, "invalid_token");
    let rest = token.strip_prefix("rt1.").ok_or(bad)?;
    let (payload, sig) = rest.split_once('.').ok_or(bad)?;
    if room_sig(payload) != sig {
        return Err(bad);
    }
    let p: Value = unb64(payload).and_then(|b| serde_json::from_slice(&b).ok()).ok_or(bad)?;
    if p["r"] != slug {
        return Err((403, "wrong_room"));
    }
    if p["exp"].as_i64().unwrap_or(0) * 1000 < now() {
        return Err((401, "token_expired"));
    }
    Ok((p["p"].as_str().unwrap_or("").to_string(), p["n"].as_str().unwrap_or("").to_string()))
}

fn private_members(slug: &str) -> Option<Vec<String>> {
    let is_uuid = |s: &str| {
        s.len() == UUID_LEN
            && s.chars().enumerate().all(|(i, c)| {
                if [8, 13, 18, 23].contains(&i) {
                    c == '-'
                } else {
                    c.is_ascii_hexdigit() && !c.is_ascii_uppercase()
                }
            })
    };
    if let Some(rest) = slug.strip_prefix("dm-") {
        if rest.len() == 2 * UUID_LEN + 1 && is_uuid(&rest[..UUID_LEN]) && is_uuid(&rest[UUID_LEN + 1..]) {
            return Some(vec![format!("u:{}", &rest[..UUID_LEN]), format!("u:{}", &rest[UUID_LEN + 1..])]);
        }
    }
    if let Some(rest) = slug.strip_prefix("saved-") {
        if is_uuid(rest) {
            return Some(vec![format!("u:{rest}")]);
        }
    }
    None
}

fn public_id(principal: &str) -> String {
    principal.strip_prefix("u:").unwrap_or(principal).to_string()
}

/// Who is calling inside a room.
#[derive(Debug, Clone)]
pub struct Caller {
    pub principal: String,
    pub name: String,
    pub kind: &'static str,
}

#[derive(Default, Debug, Clone)]
pub struct FakeRoom {
    /// The host's principal (`u:<sub>` or `g:<id>`), empty while unowned.
    pub creator: String,
    /// SHA-256 (base64url) of the host key: the key itself is never stored.
    pub host_key_hash: String,
    pub host_name: String,
    pub waiting_room: bool,
    /// principal → (name, kind)
    pub members: BTreeMap<String, (String, String)>,
    /// principal → (name, at)
    pub bans: BTreeMap<String, (String, i64)>,
    /// call peer id → principal (live call)
    pub peers: BTreeMap<String, String>,
    pub tokens_issued: usize,
}

#[derive(Default, Debug, Clone)]
pub struct FakeUser {
    pub dncc_id: String,
    pub name: String,
    pub online: bool,
}

#[derive(Default)]
pub struct Relay {
    /// slug → stored messages (with the relay's private fields `_p` sender principal, `_to`, `_pending`, `_open`,
    /// `_reactors`).
    pub messages: HashMap<String, Vec<Value>>,
    /// slug → message id → `{sender, to, acks, status}`
    pub receipts: HashMap<String, BTreeMap<String, Value>>,
    /// file id → `{room, uploader, messageId, fileName, mimeType, dataBase64}`
    pub files: HashMap<String, Value>,
    pub users: HashMap<String, FakeUser>,
    pub in_call: HashMap<String, String>,
    pub events: HashMap<String, Vec<Value>>,
    /// call id → (from, to, slug)
    pub calls: HashMap<String, (String, String, String)>,
    pub rooms: HashMap<String, FakeRoom>,
    pub lookups: HashMap<String, usize>,
    pub auth_seen: Vec<String>,
    pub bodies: Vec<String>,
    /// Every `METHOD path` served, in order.
    pub requests: Vec<String>,
    seq: u64,
}

pub fn relay_slug(raw: &str) -> String {
    links::relay_slug(raw)
}

type Answer = (u16, Value);

fn fail(status: u16, code: &str) -> Answer {
    (status, json!({"ok": false, "error": code}))
}

fn auth_fail(e: (u16, &str)) -> Answer {
    fail(e.0, e.1)
}

fn bearer(r: &Req) -> Option<String> {
    let h = r.headers.get("authorization")?.trim().to_string();
    let rest = h.strip_prefix("Bearer ").or_else(|| h.strip_prefix("bearer "))?;
    Some(rest.trim().to_string()).filter(|t| !t.is_empty())
}

fn clean_id(raw: &Value) -> String {
    raw.as_str()
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect()
}

fn require_account(r: &Req) -> Result<AccountClaims, Answer> {
    let token = bearer(r).ok_or_else(|| fail(401, "missing_token"))?;
    if token.starts_with("rt1.") {
        return Err(fail(401, "account_required"));
    }
    verify_access_token(&token).map_err(auth_fail)
}

fn room_caller(r: &Req, slug: &str) -> Result<Caller, Answer> {
    let token = bearer(r).ok_or_else(|| fail(401, "missing_token"))?;
    if token.starts_with("rt1.") {
        let (p, n) = verify_room_token(&token, slug).map_err(auth_fail)?;
        let kind = if p.starts_with("u:") { "user" } else { "guest" };
        return Ok(Caller { principal: p, name: n, kind });
    }
    let a = verify_access_token(&token).map_err(auth_fail)?;
    Ok(Caller { principal: format!("u:{}", a.sub), name: a.name, kind: "user" })
}

impl Relay {
    fn room(&mut self, slug: &str) -> &mut FakeRoom {
        self.rooms.entry(slug.to_string()).or_insert_with(|| {
            let mut room = FakeRoom { waiting_room: true, ..Default::default() };
            for p in private_members(slug).unwrap_or_default() {
                room.members.insert(p, (String::new(), "user".into()));
            }
            room
        })
    }

    fn is_host(&mut self, slug: &str, principal: &str) -> bool {
        let r = self.room(slug);
        !r.creator.is_empty() && r.creator == principal
    }

    /// Access check, then the caller becomes (or stays) a member; open messages wait for the first newcomer.
    fn enter(&mut self, slug: &str, c: &Caller) -> Result<(), Answer> {
        if private_members(slug).is_some_and(|m| !m.contains(&c.principal)) {
            return Err(fail(403, "not_a_member"));
        }
        let room = self.room(slug);
        if room.bans.contains_key(&c.principal) {
            return Err(fail(403, "banned"));
        }
        let new = !room.members.contains_key(&c.principal);
        let entry = room.members.entry(c.principal.clone()).or_insert((String::new(), c.kind.to_string()));
        if !c.name.is_empty() {
            entry.0 = c.name.clone();
        }
        if new {
            for m in self.messages.entry(slug.to_string()).or_default().iter_mut() {
                if m["_open"] == true && m["_p"] != c.principal.as_str() {
                    m["_open"] = json!(false);
                    m["_to"] = json!([c.principal]);
                    m["_pending"] = json!([c.principal]);
                    let id = m["id"].as_str().unwrap_or("").to_string();
                    if let Some(rc) = self.receipts.entry(slug.to_string()).or_default().get_mut(&id) {
                        rc["to"] = json!([c.principal]);
                    }
                }
            }
        }
        Ok(())
    }

    fn drop_member(&mut self, slug: &str, principal: &str) {
        self.room(slug).members.remove(principal);
        self.room(slug).peers.retain(|_, p| p != principal);
        let mut gone = Vec::new();
        for m in self.messages.entry(slug.to_string()).or_default().iter_mut() {
            let mut pending: Vec<Value> = m["_pending"].as_array().cloned().unwrap_or_default();
            if pending.iter().any(|p| p == principal) {
                pending.retain(|p| p != principal);
                if pending.is_empty() {
                    gone.push(m["id"].as_str().unwrap_or("").to_string());
                }
                m["_pending"] = json!(pending);
            }
        }
        for id in gone {
            self.delete_message(slug, &id);
        }
    }

    fn delete_message(&mut self, slug: &str, id: &str) -> bool {
        let msgs = self.messages.entry(slug.to_string()).or_default();
        let Some(i) = msgs.iter().position(|m| m["id"] == id) else {
            return false;
        };
        let m = msgs.remove(i);
        if let Some(f) = m["fileId"].as_str() {
            self.files.remove(f);
        }
        true
    }

    fn public_message(&self, slug: &str, m: &Value) -> Value {
        let mut out = serde_json::Map::new();
        for (k, v) in m.as_object().unwrap() {
            if !k.starts_with('_') {
                out.insert(k.clone(), v.clone());
            }
        }
        let p = m["_p"].as_str().unwrap_or("");
        out.insert("senderId".into(), json!(public_id(p)));
        out.insert("senderKind".into(), json!(if p.starts_with("u:") { "user" } else { "guest" }));
        let status =
            self.receipts.get(slug).and_then(|r| r.get(m["id"].as_str().unwrap_or(""))).map(|r| r["status"].clone());
        out.insert("deliveryStatus".into(), status.unwrap_or(json!("sent")));
        let mut reactions = serde_json::Map::new();
        for (emoji, list) in m["_reactors"].as_object().cloned().unwrap_or_default() {
            reactions.insert(emoji, json!(list.as_array().unwrap().iter().map(|x| x[1].clone()).collect::<Vec<_>>()));
        }
        out.insert("reactions".into(), Value::Object(reactions));
        Value::Object(out)
    }

    fn visible(m: &Value, p: &str) -> bool {
        m["_p"] == p || m["_to"].as_array().is_some_and(|a| a.iter().any(|x| x == p))
    }

    fn claim_if_unowned(&mut self, slug: &str, principal: &str, host_key: Option<&str>) {
        if private_members(slug).is_some() {
            return;
        }
        let room = self.room(slug);
        if room.creator.is_empty() {
            room.creator = principal.to_string();
            if let Some(k) = host_key.filter(|k| !k.is_empty()) {
                room.host_key_hash = account::pkce_challenge(k);
            }
        } else if room.creator == principal && room.host_key_hash.is_empty() {
            if let Some(k) = host_key.filter(|k| !k.is_empty()) {
                room.host_key_hash = account::pkce_challenge(k);
            }
        }
    }

    fn issue_token(&mut self, slug: &str, account: Option<AccountClaims>, body: &Value) -> Answer {
        {
            let room = self.room(slug);
            room.tokens_issued += 1;
            if room.tokens_issued > 30 {
                return fail(429, "rate_limited");
            }
        }
        let name_in = body["name"].as_str().unwrap_or("").trim().to_string();
        let host_key = body["hostKey"].as_str().filter(|k| !k.is_empty());
        let mut who: Option<Caller> = account.map(|a| Caller {
            principal: format!("u:{}", a.sub),
            name: if a.name.is_empty() { name_in.clone() } else { a.name },
            kind: "user",
        });
        if who.is_none() {
            if let Some(t) = body["roomToken"].as_str() {
                if let Ok((p, n)) = verify_room_token(t, slug) {
                    let kind = if p.starts_with("u:") { "user" } else { "guest" };
                    who =
                        Some(Caller { principal: p, name: if name_in.is_empty() { n } else { name_in.clone() }, kind });
                }
            }
        }
        if who.is_none() {
            if let Some(k) = host_key {
                let room = self.room(slug).clone();
                if !room.creator.is_empty() && room.host_key_hash == account::pkce_challenge(k) {
                    let kind = if room.creator.starts_with("u:") { "user" } else { "guest" };
                    let name = if name_in.is_empty() {
                        room.members.get(&room.creator).map(|m| m.0.clone()).unwrap_or_default()
                    } else {
                        name_in.clone()
                    };
                    who = Some(Caller { principal: room.creator.clone(), name, kind });
                }
            }
        }
        let who = who.unwrap_or_else(|| {
            self.seq += 1;
            Caller { principal: format!("g:guest{}", self.seq), name: name_in.clone(), kind: "guest" }
        });
        if let Err(e) = self.enter(slug, &who) {
            return e;
        }
        if host_key.is_some() {
            self.claim_if_unowned(slug, &who.principal, host_key);
        }
        let exp = now() + 12 * 3600 * 1000;
        let token = room_token_for(slug, &who.principal, &who.name, exp);
        let is_host = self.is_host(slug, &who.principal);
        (
            200,
            json!({"ok": true, "token": token, "expiresAt": exp / 1000 * 1000, "principal": public_id(&who.principal), "isHost": is_host}),
        )
    }

    fn host_target(&mut self, slug: &str, body: &Value) -> String {
        if let Some(peer) = body["targetPeerId"].as_str() {
            return self.room(slug).peers.get(peer).cloned().unwrap_or_default();
        }
        let t = body["target"].as_str().unwrap_or("").trim().to_string();
        let ok = |s: &str| {
            !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        };
        if let Some(g) = t.strip_prefix("g:").filter(|g| ok(g)) {
            return format!("g:{g}");
        }
        if let Some(u) = t.strip_prefix("u:").filter(|u| ok(u)) {
            return format!("u:{}", u.to_lowercase());
        }
        if ok(&t) {
            return format!("u:{}", t.to_lowercase());
        }
        String::new()
    }
}

pub fn handle_relay(state: &Mutex<Relay>, r: &Req) -> (u16, Value) {
    let mut st = state.lock().unwrap();
    st.requests.push(format!("{} {}", r.method, r.path));
    if let Some(a) = r.headers.get("authorization") {
        st.auth_seen.push(a.clone());
    }
    if !r.body.is_empty() {
        st.bodies.push(String::from_utf8_lossy(&r.body).to_string());
    }
    let body: Value = serde_json::from_slice::<Value>(&r.body).ok().filter(Value::is_object).unwrap_or(json!({}));
    let p = r.path.as_str();
    // Native clients send no Origin; browsers on other sites are refused.
    if p.starts_with("/api/") && r.headers.contains_key("origin") && r.headers["origin"] != "https://com.off42.cc" {
        return fail(403, "origin_not_allowed");
    }
    if r.method == "GET" && p == "/api/health" {
        return (200, json!({"ok": true}));
    }
    if r.method == "GET" && p == "/api/ice" {
        let Some(token) = bearer(r) else {
            return fail(401, "missing_token");
        };
        if token.starts_with("rt1.") {
            let slug = relay_slug(r.query.get("room").map(String::as_str).unwrap_or(""));
            if slug.is_empty() {
                return fail(401, "invalid_token");
            }
            if let Err(e) = verify_room_token(&token, &slug) {
                return auth_fail(e);
            }
        } else if let Err(e) = verify_access_token(&token) {
            return auth_fail(e);
        }
        return (200, json!({"iceServers": [{"urls": "stun:stun.cloudflare.com:3478"}], "turnEnabled": false}));
    }
    if let Some(action) = p.strip_prefix("/api/users/") {
        const ROUTES: &[&str] = &[
            "POST sync-dnn",
            "POST unlink-dnn",
            "POST heartbeat",
            "GET lookup",
            "POST presence",
            "POST in-call",
            "POST call-invite",
            "POST call-respond",
            "GET events",
        ];
        if !ROUTES.contains(&format!("{} {action}", r.method).as_str()) {
            return fail(404, "not_found");
        }
        let a = match require_account(r) {
            Ok(a) => a,
            Err(e) => return e,
        };
        let me = a.sub.clone();
        return match action {
            "sync-dnn" => {
                let existing = st.users.get(&me).cloned().unwrap_or_default();
                let dncc = if a.dncc_id.is_empty() { existing.dncc_id } else { a.dncc_id.clone() };
                let name = [
                    a.name.clone(),
                    body["displayName"].as_str().unwrap_or("").trim().to_string(),
                    existing.name,
                    dncc.clone(),
                ]
                .into_iter()
                .find(|n| !n.is_empty())
                .unwrap_or_default();
                st.users.insert(me.clone(), FakeUser { dncc_id: dncc.clone(), name: name.clone(), online: true });
                (200, json!({"ok": true, "user": {"userId": me, "dnccId": dncc, "displayName": name}}))
            }
            "unlink-dnn" => {
                let removed = st.users.remove(&me).is_some();
                st.in_call.remove(&me);
                st.events.remove(&me);
                (200, json!({"ok": true, "removed": removed}))
            }
            "heartbeat" => match st.users.get_mut(&me) {
                Some(u) => {
                    u.online = true;
                    (200, json!({"ok": true, "registered": true}))
                }
                None => (200, json!({"ok": true, "registered": false})),
            },
            "lookup" => {
                let n = st.lookups.entry(me.clone()).or_default();
                *n += 1;
                if *n > 20 {
                    return fail(429, "rate_limited");
                }
                let q: String = r
                    .query
                    .get("q")
                    .cloned()
                    .unwrap_or_default()
                    .to_uppercase()
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect();
                let digits = q.strip_prefix("DN-").or_else(|| q.strip_prefix("DN")).unwrap_or("");
                if digits.len() != 10 || !digits.bytes().all(|b| b.is_ascii_digit()) {
                    return (200, json!({"ok": true, "matches": []}));
                }
                let dn = format!("DN-{digits}");
                let found = st.users.iter().find(|(_, u)| u.dncc_id == dn).map(
                    |(sub, u)| json!({"userId": sub, "dnccId": u.dncc_id, "displayName": u.name, "online": u.online}),
                );
                (200, json!({"ok": true, "matches": found.into_iter().collect::<Vec<_>>()}))
            }
            "presence" => {
                let mut out = serde_json::Map::new();
                for u in body["userIds"].as_array().cloned().unwrap_or_default().iter().take(200) {
                    let u = u.as_str().unwrap_or("").to_lowercase();
                    if u.is_empty() {
                        continue;
                    }
                    let online = st.users.get(&u).is_some_and(|x| x.online);
                    out.insert(u.clone(), json!({"online": online, "inCall": st.in_call.contains_key(&u)}));
                }
                (200, json!({"ok": true, "presence": out}))
            }
            "in-call" => {
                match body["roomSlug"].as_str().map(relay_slug).filter(|s| !s.is_empty()) {
                    Some(slug) => st.in_call.insert(me, slug),
                    None => st.in_call.remove(&me),
                };
                (200, json!({"ok": true}))
            }
            "call-invite" => {
                let to = body["toUserId"].as_str().unwrap_or("").to_lowercase();
                let slug = relay_slug(body["roomSlug"].as_str().unwrap_or(""));
                if to.is_empty() || slug.is_empty() || to == me {
                    return fail(400, "bad_request");
                }
                st.seq += 1;
                let call_id = format!("call-{}", st.seq);
                let dir_name = st.users.get(&me).map(|u| u.name.clone()).unwrap_or_default();
                let from_name = [a.name.clone(), dir_name, body["fromName"].as_str().unwrap_or("").to_string()]
                    .into_iter()
                    .find(|n| !n.is_empty())
                    .unwrap_or_default();
                st.calls.insert(call_id.clone(), (me.clone(), to.clone(), slug.clone()));
                let ev = json!({"id": call_id, "type": "call_ring", "fromUserId": me, "fromName": from_name, "toUserId": to,
                    "roomSlug": slug, "audioOnly": body["audioOnly"] != json!(false), "createdAt": now()});
                let online = st.users.get(&to).is_some_and(|u| u.online);
                let busy = st.in_call.contains_key(&to);
                st.events.entry(to).or_default().push(ev);
                st.in_call.insert(me, slug);
                (200, json!({"ok": true, "callId": call_id, "targetOnline": online, "targetBusy": busy}))
            }
            "call-respond" => {
                let cid = body["callId"].as_str().unwrap_or("").to_string();
                let act = body["action"].as_str().unwrap_or("").to_string();
                let Some((from, to, slug)) = st.calls.get(&cid).cloned() else {
                    return fail(404, "unknown_call");
                };
                let other = if act == "cancel" && me == from {
                    to.clone()
                } else if ["accept", "decline", "busy", "quick_reply"].contains(&act.as_str()) && me == to {
                    from.clone()
                } else {
                    return fail(403, "forbidden");
                };
                if let Some(q) = st.events.get_mut(&to) {
                    q.retain(|e| e["id"] != cid.as_str());
                }
                if act != "accept" {
                    st.calls.remove(&cid);
                }
                st.events
                    .entry(other)
                    .or_default()
                    .push(json!({"id": cid, "type": format!("call_{act}"), "fromUserId": me,
                    "roomSlug": slug, "quickText": body["quickText"].as_str().unwrap_or(""), "createdAt": now()}));
                (200, json!({"ok": true}))
            }
            "events" => {
                if let Some(u) = st.users.get_mut(&me) {
                    u.online = true;
                }
                if let Some(slug) = r.query.get("inCall").map(|s| relay_slug(s)).filter(|s| !s.is_empty()) {
                    st.in_call.insert(me.clone(), slug);
                }
                let q = st.events.remove(&me).unwrap_or_default();
                let rings: Vec<Value> = q.iter().filter(|e| e["type"] == "call_ring").cloned().collect();
                if !rings.is_empty() {
                    st.events.insert(me, rings);
                }
                (200, json!({"ok": true, "events": q}))
            }
            _ => fail(404, "not_found"),
        };
    }
    if r.method == "POST" && p == "/api/rooms/summaries" {
        let a = match require_account(r) {
            Ok(a) => a,
            Err(e) => return e,
        };
        let me = format!("u:{}", a.sub);
        let mut out = serde_json::Map::new();
        for raw in body["slugs"].as_array().cloned().unwrap_or_default().iter().take(60) {
            let slug = relay_slug(raw.as_str().unwrap_or(""));
            if slug.is_empty()
                || !st
                    .rooms
                    .get(&slug)
                    .is_some_and(|room| room.members.contains_key(&me) && !room.bans.contains_key(&me))
            {
                continue;
            }
            out.insert(slug.clone(), summary(&mut st, &slug, &me));
        }
        return (200, json!({"ok": true, "summaries": out}));
    }
    if let Some(rest) = p.strip_prefix("/api/room/") {
        let parts: Vec<&str> = rest.split('/').collect();
        let slug = relay_slug(parts[0]);
        let action = parts.get(1).copied().unwrap_or("");
        if slug.is_empty() || action.is_empty() {
            return fail(404, "not_found");
        }
        if r.method == "POST" && action == "token" {
            let account = match bearer(r).filter(|t| !t.starts_with("rt1.")) {
                Some(t) => match verify_access_token(&t) {
                    Ok(a) => Some(a),
                    Err(e) => return auth_fail(e),
                },
                None => None,
            };
            return st.issue_token(&slug, account, &body);
        }
        if r.method == "POST" && action == "create" {
            let (caller, token) = if bearer(r).is_some() {
                match room_caller(r, &slug) {
                    Ok(c) => {
                        if let Err(e) = st.enter(&slug, &c) {
                            return e;
                        }
                        (c, None)
                    }
                    Err(e) => return e,
                }
            } else {
                let (status, t) = st.issue_token(&slug, None, &body);
                if status != 200 {
                    return (status, t);
                }
                let pid = t["principal"].as_str().unwrap_or("").to_string();
                let principal = if pid.starts_with("g:") { pid } else { format!("u:{pid}") };
                (Caller { principal, name: String::new(), kind: "guest" }, Some(t))
            };
            let key = body["hostKey"].as_str().or_else(|| body["hostToken"].as_str()).map(str::to_string);
            st.claim_if_unowned(&slug, &caller.principal, key.as_deref());
            let is_host = st.is_host(&slug, &caller.principal);
            let room = st.room(&slug);
            if is_host {
                if let Some(w) = body["waitingRoom"].as_bool() {
                    room.waiting_room = w;
                }
                if let Some(n) = body["hostName"].as_str().filter(|n| !n.is_empty()) {
                    room.host_name = n.to_string();
                }
            }
            let mut out = json!({"ok": true, "isHost": is_host, "waitingRoom": room.waiting_room});
            if let Some(t) = token {
                out["roomToken"] = t["token"].clone();
                out["expiresAt"] = t["expiresAt"].clone();
            }
            return (200, out);
        }
        const ROUTES: &[&str] = &[
            "POST join",
            "POST leave",
            "POST moderate",
            "POST send",
            "POST file",
            "POST ack",
            "POST react",
            "POST delete-msg",
            "POST remove",
            "POST ban",
            "POST unban",
            "GET members",
            "GET summary",
            "GET poll",
            "GET state",
            "GET file",
        ];
        if !ROUTES.contains(&format!("{} {action}", r.method).as_str()) {
            return fail(404, "not_found");
        }
        let c = match room_caller(r, &slug) {
            Ok(c) => c,
            Err(e) => return e,
        };
        if action == "summary" {
            let ok = st
                .rooms
                .get(&slug)
                .is_some_and(|room| room.members.contains_key(&c.principal) && !room.bans.contains_key(&c.principal));
            if !ok || private_members(&slug).is_some_and(|m| !m.contains(&c.principal)) {
                return fail(404, "not_found");
            }
            return (200, summary(&mut st, &slug, &c.principal));
        }
        if let Err(e) = st.enter(&slug, &c) {
            return e;
        }
        let me = c.principal.clone();
        return match (r.method.as_str(), action) {
            ("POST", "join") => {
                let peer = clean_id(&body["peerId"]);
                if peer.is_empty() {
                    return fail(400, "bad_peer");
                }
                let room = st.room(&slug);
                if room.peers.get(&peer).is_some_and(|p| *p != me) {
                    return fail(409, "peer_taken");
                }
                room.peers.insert(peer, me.clone());
                let is_host = st.is_host(&slug, &me);
                (200, json!({"ok": true, "status": "admitted", "isHost": is_host}))
            }
            ("POST", "leave") => {
                let peer = clean_id(&body["peerId"]);
                let room = st.room(&slug);
                if room.peers.get(&peer) == Some(&me) {
                    room.peers.remove(&peer);
                }
                (200, json!({"ok": true}))
            }
            ("POST", "moderate") => {
                let (actor, target) = (clean_id(&body["actorId"]), clean_id(&body["targetId"]));
                let room = st.room(&slug).clone();
                let host_peer = room.peers.iter().find(|(_, p)| **p == room.creator).map(|(id, _)| id.clone());
                let owns = room.peers.get(&actor) == Some(&me);
                let moderator = owns && (room.creator == me || host_peer.is_none());
                if !moderator {
                    return fail(403, "host_only");
                }
                let Some(tp) = room.peers.get(&target).cloned().filter(|_| actor != target) else {
                    return fail(404, "not_found");
                };
                if tp == room.creator && room.creator != me {
                    return fail(403, "host_only");
                }
                match body["action"].as_str() {
                    Some("kick") => {
                        st.room(&slug).peers.remove(&target);
                        (200, json!({"ok": true}))
                    }
                    Some("force_mute" | "stop_share") => (200, json!({"ok": true})),
                    _ => fail(400, "unknown_action"),
                }
            }
            ("POST", "send") => {
                let text = body["body"].as_str().unwrap_or("").trim().chars().take(4000).collect::<String>();
                let fid = clean_id(&body["fileId"]);
                if text.is_empty() && fid.is_empty() {
                    return fail(400, "empty_message");
                }
                let id = if body["id"].is_null() {
                    st.seq += 1;
                    format!("m{}", st.seq)
                } else {
                    clean_id(&body["id"])
                };
                if id.is_empty() {
                    return fail(400, "bad_id");
                }
                if let Some(existing) =
                    st.messages.get(&slug).and_then(|v| v.iter().find(|m| m["id"] == id.as_str())).cloned()
                {
                    if existing["_p"] != me.as_str() {
                        return fail(409, "id_taken");
                    }
                    let public = st.public_message(&slug, &existing);
                    return (200, json!({"ok": true, "message": public}));
                }
                if st.receipts.get(&slug).is_some_and(|r| r.contains_key(&id)) {
                    return fail(409, "id_taken");
                }
                let file = if fid.is_empty() {
                    None
                } else {
                    match st.files.get(&fid) {
                        Some(f)
                            if f["uploader"] == me.as_str()
                                && f["messageId"].is_null()
                                && f["room"] == slug.as_str() =>
                        {
                            Some(f.clone())
                        }
                        _ => return fail(400, "unknown_file"),
                    }
                };
                let room = st.room(&slug).clone();
                let to: Vec<String> =
                    room.members.keys().filter(|p| **p != me && !room.bans.contains_key(*p)).cloned().collect();
                let sender =
                    if c.name.is_empty() { body["sender"].as_str().unwrap_or("").to_string() } else { c.name.clone() };
                let mut msg = json!({"id": id, "sender": sender, "body": text, "timestampISO": "12:00", "createdAt": now(),
                    "isSystem": false, "_p": me, "_to": to, "_pending": to, "_open": to.is_empty(), "_reactors": {}});
                for k in ["replyToId", "replyPreview"] {
                    if let Some(v) = body.get(k).filter(|v| v.is_string()) {
                        msg[k] = v.clone();
                    }
                }
                if let Some(f) = &file {
                    msg["attachmentName"] = f["fileName"].clone();
                    msg["fileId"] = json!(fid);
                    msg["fileSize"] = f["size"].clone();
                    st.files.get_mut(&fid).unwrap()["messageId"] = json!(id);
                } else if let Some(a) = body["attachmentName"].as_str() {
                    msg["attachmentName"] = json!(a);
                }
                st.messages.entry(slug.clone()).or_default().push(msg.clone());
                st.receipts
                    .entry(slug.clone())
                    .or_default()
                    .insert(id, json!({"sender": me, "to": to, "acks": {}, "status": "sent"}));
                let public = st.public_message(&slug, &msg);
                (200, json!({"ok": true, "message": public}))
            }
            ("GET", "poll") | ("GET", "state") => {
                let msgs: Vec<Value> = st
                    .messages
                    .get(&slug)
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .filter(|m| Relay::visible(m, &me))
                    .map(|m| st.public_message(&slug, m))
                    .collect();
                let rc: serde_json::Map<String, Value> = st
                    .receipts
                    .get(&slug)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|(_, r)| r["sender"] == me.as_str())
                    .map(|(k, r)| (k, r["status"].clone()))
                    .collect();
                let is_host = st.is_host(&slug, &me);
                let peers = st.room(&slug).peers.len();
                (
                    200,
                    json!({"ok": true, "status": "chat", "activeCallPeers": peers, "messages": msgs, "receipts": rc, "closed": false, "isHost": is_host}),
                )
            }
            ("POST", "file") => {
                let b64data: String =
                    body["dataBase64"].as_str().unwrap_or("").chars().filter(|c| !c.is_whitespace()).collect();
                if b64data.is_empty() {
                    return fail(400, "empty_file");
                }
                let size = b64data.len() * 3 / 4 - b64data.chars().rev().take_while(|c| *c == '=').count();
                if size > 8 * 1024 * 1024 {
                    return fail(413, "file_too_large");
                }
                let fid = {
                    let f = clean_id(&body["fileId"]);
                    if f.is_empty() {
                        st.seq += 1;
                        format!("f{}", st.seq)
                    } else {
                        f
                    }
                };
                if let Some(existing) = st.files.get(&fid) {
                    if existing["uploader"] != me.as_str() || !existing["messageId"].is_null() {
                        return fail(409, "id_taken");
                    }
                }
                st.files.insert(fid.clone(), json!({"room": slug, "uploader": me, "messageId": null, "size": size,
                    "fileName": body["fileName"].as_str().unwrap_or("file"), "mimeType": body["mimeType"].as_str().unwrap_or("application/octet-stream"),
                    "dataBase64": b64data}));
                (200, json!({"ok": true, "fileId": fid, "sizeBytes": size}))
            }
            ("GET", "file") => {
                let fid = parts.get(2).copied().unwrap_or("");
                let Some(f) = st.files.get(fid).cloned().filter(|f| f["room"] == slug.as_str()) else {
                    return fail(404, "not_found");
                };
                let msg = f["messageId"]
                    .as_str()
                    .and_then(|mid| st.messages.get(&slug).and_then(|v| v.iter().find(|m| m["id"] == mid)).cloned());
                let allowed = f["uploader"] == me.as_str()
                    || msg.is_some_and(|m| m["_to"].as_array().is_some_and(|a| a.iter().any(|x| x == me.as_str())));
                if !allowed {
                    return fail(404, "not_found");
                }
                (
                    200,
                    json!({"ok": true, "fileId": fid, "fileName": f["fileName"], "mimeType": f["mimeType"], "dataBase64": f["dataBase64"]}),
                )
            }
            ("POST", "ack") => {
                let rank = |s: &str| match s {
                    "read" => 3,
                    "delivered" => 2,
                    "sent" => 1,
                    _ => 0,
                };
                let status = body["status"].as_str().filter(|s| rank(s) > 0).unwrap_or("delivered").to_string();
                let r = rank(&status);
                let ids: Vec<String> =
                    body["messageIds"].as_array().cloned().unwrap_or_default().iter().take(500).map(clean_id).collect();
                let mut purged = 0;
                for id in ids {
                    let msg = st.messages.get(&slug).and_then(|v| v.iter().find(|m| m["id"] == id.as_str())).cloned();
                    let rc = st.receipts.get(&slug).and_then(|x| x.get(&id)).cloned();
                    let to = rc
                        .as_ref()
                        .map(|x| x["to"].clone())
                        .or_else(|| msg.as_ref().map(|m| m["_to"].clone()))
                        .unwrap_or(json!([]));
                    if !to.as_array().is_some_and(|a| a.iter().any(|x| x == me.as_str())) {
                        continue;
                    }
                    if let Some(rc) = st.receipts.get_mut(&slug).and_then(|x| x.get_mut(&id)) {
                        let prev = rc["acks"][&me].as_i64().unwrap_or(1);
                        rc["acks"][&me] = json!(prev.max(r));
                        let min = rc["to"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|p| rc["acks"][p.as_str().unwrap()].as_i64().unwrap_or(1))
                            .min()
                            .unwrap_or(1);
                        rc["status"] = json!(match min {
                            3 => "read",
                            2 => "delivered",
                            _ => "sent",
                        });
                    }
                    if r >= 2 {
                        let mut gone = false;
                        if let Some(m) =
                            st.messages.get_mut(&slug).and_then(|v| v.iter_mut().find(|m| m["id"] == id.as_str()))
                        {
                            let mut pending = m["_pending"].as_array().cloned().unwrap_or_default();
                            if pending.iter().any(|p| p == me.as_str()) {
                                pending.retain(|p| p != me.as_str());
                                gone = pending.is_empty();
                                m["_pending"] = json!(pending);
                            }
                        }
                        if gone && st.delete_message(&slug, &id) {
                            purged += 1;
                        }
                    }
                }
                (200, json!({"ok": true, "status": status, "purgedCount": purged}))
            }
            ("POST", "react") => {
                let mid = clean_id(&body["messageId"]);
                let emoji: String = body["emoji"].as_str().unwrap_or("").chars().take(16).collect();
                let name = c.name.clone();
                let Some(m) = st
                    .messages
                    .entry(slug.clone())
                    .or_default()
                    .iter_mut()
                    .find(|m| m["id"] == mid.as_str() && Relay::visible(m, &me))
                else {
                    return fail(404, "not_found");
                };
                if emoji.is_empty() {
                    return fail(400, "bad_request");
                }
                let mut list = m["_reactors"][&emoji].as_array().cloned().unwrap_or_default();
                if let Some(i) = list.iter().position(|x| x[0] == me.as_str()) {
                    list.remove(i);
                } else {
                    list.push(json!([me, name]));
                }
                if list.is_empty() {
                    m["_reactors"].as_object_mut().unwrap().remove(&emoji);
                } else {
                    m["_reactors"][&emoji] = json!(list);
                }
                let m = m.clone();
                let public = st.public_message(&slug, &m);
                (200, json!({"ok": true, "reactions": public["reactions"]}))
            }
            ("POST", "delete-msg") => {
                let mid = clean_id(&body["messageId"]);
                let Some(m) = st.messages.get(&slug).and_then(|v| v.iter().find(|m| m["id"] == mid.as_str())).cloned()
                else {
                    return fail(404, "not_found");
                };
                if m["_p"] != me.as_str() && !st.is_host(&slug, &me) {
                    return fail(403, "forbidden");
                }
                st.delete_message(&slug, &mid);
                st.receipts.entry(slug).or_default().remove(&mid);
                (200, json!({"ok": true}))
            }
            ("GET", "members") => {
                let is_host = st.is_host(&slug, &me);
                let room = st.room(&slug).clone();
                let members: Vec<Value> = room
                    .members
                    .iter()
                    .map(|(p, (n, k))| json!({"id": public_id(p), "kind": k, "name": n, "isHost": *p == room.creator}))
                    .collect();
                let bans: Vec<Value> = if is_host {
                    room.bans.iter().map(|(p, (n, at))| json!({"id": public_id(p), "name": n, "at": at})).collect()
                } else {
                    vec![]
                };
                let host_id = if room.creator.is_empty() { Value::Null } else { json!(public_id(&room.creator)) };
                (200, json!({"ok": true, "isHost": is_host, "hostId": host_id, "members": members, "bans": bans}))
            }
            ("POST", act @ ("remove" | "ban" | "unban")) => {
                if !st.is_host(&slug, &me) {
                    return fail(403, "host_only");
                }
                let target = st.host_target(&slug, &body);
                if target.is_empty() {
                    return fail(400, "unknown_target");
                }
                if target == me {
                    return fail(400, "cannot_target_self");
                }
                let name = st.room(&slug).members.get(&target).map(|m| m.0.clone()).unwrap_or_default();
                match act {
                    "remove" => {
                        st.drop_member(&slug, &target);
                        (200, json!({"ok": true, "removed": public_id(&target)}))
                    }
                    "ban" => {
                        st.room(&slug).bans.insert(target.clone(), (name, now()));
                        st.drop_member(&slug, &target);
                        let room = st.room(&slug);
                        if target.starts_with("g:") {
                            room.waiting_room = true;
                        }
                        (200, json!({"ok": true, "banned": public_id(&target), "waitingRoom": room.waiting_room}))
                    }
                    _ => {
                        st.room(&slug).bans.remove(&target);
                        (200, json!({"ok": true}))
                    }
                }
            }
            _ => fail(404, "not_found"),
        };
    }
    // Endpoints of the previous relay (own sign-in, contact matching, registration) are gone.
    (404, json!({"ok": false, "error": "not_found"}))
}

fn summary(st: &mut Relay, slug: &str, me: &str) -> Value {
    let visible: Vec<Value> =
        st.messages.get(slug).cloned().unwrap_or_default().into_iter().filter(|m| Relay::visible(m, me)).collect();
    let last = visible.last().map(|m| json!({"sender": m["sender"], "body": if m["body"] == "" { m["attachmentName"].clone() } else { m["body"].clone() }, "timestampISO": m["timestampISO"]}));
    let peers = st.room(slug).peers.len();
    json!({"activeCallPeers": peers, "messageCount": visible.len(), "lastMessage": last})
}

pub fn fake_relay() -> (String, Arc<Mutex<Relay>>) {
    let state = Arc::new(Mutex::new(Relay::default()));
    let s2 = state.clone();
    (serve(move |r| handle_relay(&s2, r)), state)
}

// MARK: Dannie ID sign-in against a fake token endpoint and a simulated browser

pub fn jwt(claims: &Value) -> String {
    let e = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    format!("{}.{}.sig", e.encode(br#"{"alg":"RS256","typ":"JWT"}"#), e.encode(claims.to_string()))
}

/// The access tokens the fake IdP issues for Anna Berg (`jti` AT-1 at sign-in, AT-2 after a refresh): relay-valid
/// until 2100, so the same string every time.
pub fn idp_access_token(jti: &str) -> String {
    access_token_with(&json!({"iss": account::ISSUER, "typ": "Bearer", "azp": "off42", "sub": "0b6f-sub",
        "dncc_id": "DN-4820017359", "name": "Anna Berg", "jti": jti, "iat": 1_700_000_000i64, "exp": 4_102_444_800i64}))
}

#[derive(Default)]
pub struct Idp {
    /// code → (redirect_uri, code_challenge)
    pub codes: HashMap<String, (String, String)>,
    pub refreshed: usize,
    pub logged_out: Vec<String>,
}

pub fn fake_idp() -> (OidcEndpoints, Arc<Mutex<Idp>>) {
    let state = Arc::new(Mutex::new(Idp::default()));
    let s2 = state.clone();
    let base = serve(move |r| {
        let form: HashMap<String, String> =
            com42_core::parse_query(&String::from_utf8_lossy(&r.body)).into_iter().collect();
        assert_eq!(r.headers.get("content-type").map(String::as_str), Some("application/x-www-form-urlencoded"));
        let mut st = s2.lock().unwrap();
        let id = jwt(
            &json!({"sub":"0b6f-sub","dncc_id":"DN-4820017359","name":"Anna Berg","email":"anna@example.com","phone_number":"+37061234567"}),
        );
        match r.path.as_str() {
            "/realms/projects/protocol/openid-connect/token" => match form.get("grant_type").map(String::as_str) {
                Some("authorization_code") => {
                    assert_eq!(form["client_id"], "off42");
                    let Some((redirect, challenge)) = st.codes.remove(&form["code"]) else {
                        return (400, json!({"error":"invalid_grant","error_description":"Code not valid"}));
                    };
                    if form["redirect_uri"] != redirect || account::pkce_challenge(&form["code_verifier"]) != challenge
                    {
                        return (400, json!({"error":"invalid_grant","error_description":"PKCE verification failed"}));
                    }
                    (
                        200,
                        json!({"access_token":idp_access_token("AT-1"),"refresh_token":"RT-1","id_token":id,"expires_in":2,"token_type":"Bearer"}),
                    )
                }
                Some("refresh_token") if form["refresh_token"] == "RT-1" => {
                    st.refreshed += 1;
                    (200, json!({"access_token":idp_access_token("AT-2"),"expires_in":300}))
                }
                _ => (400, json!({"error":"invalid_grant","error_description":"Token is not active"})),
            },
            "/realms/projects/protocol/openid-connect/logout" => {
                st.logged_out.push(form["refresh_token"].clone());
                (204, json!({}))
            }
            _ => (404, json!({})),
        }
    });
    (OidcEndpoints::for_issuer(&format!("{base}/realms/projects")), state)
}

/// The browser: follows the authorize URL by "signing in" at the fake IdP and hitting the loopback redirect.
pub fn simulate_browser(authorize_url: &str, idp: &Arc<Mutex<Idp>>, tamper_state: bool) -> String {
    let query = authorize_url.split_once('?').unwrap().1;
    let q: HashMap<String, String> = com42_core::parse_query(query).into_iter().collect();
    assert_eq!(q["response_type"], "code");
    assert_eq!(q["code_challenge_method"], "S256");
    let redirect = q["redirect_uri"].clone();
    assert!(redirect.starts_with("http://localhost:") && redirect.ends_with("/callback"));
    let code = format!("code-{}", q["state"].len());
    idp.lock().unwrap().codes.insert(code.clone(), (redirect.clone(), q["code_challenge"].clone()));
    let state = if tamper_state { "forged".to_string() } else { q["state"].clone() };
    let port: u16 = redirect.trim_start_matches("http://localhost:").trim_end_matches("/callback").parse().unwrap();
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        s,
        "GET /callback?state={}&session_state=x&code={} HTTP/1.1\r\nHost: localhost\r\n\r\n",
        com42_core::percent_encode(&state),
        code
    )
    .unwrap();
    let mut page = String::new();
    s.read_to_string(&mut page).unwrap();
    page
}
