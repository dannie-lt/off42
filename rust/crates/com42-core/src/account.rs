//! Dannie ID sign-in: OIDC Authorization Code + PKCE (S256) on `https://login.dannie.cc/realms/projects`, client
//! `off42`, in the system browser with a loopback redirect `http://localhost:<port>/callback` (RFC 8252), the redirect
//! the Mac and iOS apps register.
//!
//! The host opens the URLs this module builds in the default browser; no browser crate is used here. There are no
//! password, email or phone forms: "Account & contacts" (`kc_action=dncc-passport`) and account deletion
//! (`kc_action=zp-delete-account`) are pages of login.dannie.cc. Country restrictions are enforced there as well.
//!
//! Stored: `account.json` holds only `userId` (`sub`), `dnccId` and the display name (and `callsAllowed`), like iOS.
//! Tokens live behind [`TokenStore`]: [`FileTokenStore`] writes `tokens.json` with 0600 permissions on Unix; hosts
//! with an OS keychain (Windows Credential Manager, Android Keystore, Secret Service) implement the trait instead.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::util::{base64url, base64url_decode, build_query, html_escape, parse_query, random_bytes, write_atomic};
use crate::ComError;

/// The production issuer.
pub const ISSUER: &str = "https://login.dannie.cc/realms/projects";
/// The OIDC client of the OFF42 apps.
pub const CLIENT_ID: &str = "off42";
/// Scopes asked for at sign-in (as iOS: no `email` scope; the profile never stores contacts).
pub const SCOPE: &str = "openid profile";
/// Keycloak application-initiated action of the "Account & contacts" page.
pub const KC_ACTION_ACCOUNT_CONTACTS: &str = "dncc-passport";
/// Keycloak application-initiated action that deletes the account (confirmed on login.dannie.cc).
pub const KC_ACTION_DELETE_ACCOUNT: &str = "zp-delete-account";
/// The profile file (as iOS).
pub const PROFILE_FILE: &str = "account.json";
/// The token file of [`FileTokenStore`].
pub const TOKENS_FILE: &str = "tokens.json";

/// The endpoints of an issuer (Keycloak layout `<issuer>/protocol/openid-connect/…`; no discovery request needed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OidcEndpoints {
    pub issuer: String,
    pub authorization: String,
    pub token: String,
    pub logout: String,
}

impl OidcEndpoints {
    pub fn for_issuer(issuer: &str) -> OidcEndpoints {
        let i = issuer.trim_end_matches('/');
        OidcEndpoints {
            issuer: i.to_string(),
            authorization: format!("{i}/protocol/openid-connect/auth"),
            token: format!("{i}/protocol/openid-connect/token"),
            logout: format!("{i}/protocol/openid-connect/logout"),
        }
    }

    /// login.dannie.cc.
    pub fn production() -> OidcEndpoints {
        OidcEndpoints::for_issuer(ISSUER)
    }
}

/// A PKCE pair: a random 43-character verifier and its S256 challenge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    pub fn generate() -> Pkce {
        let mut b = [0u8; 32];
        random_bytes(&mut b);
        let verifier = base64url(&b);
        Pkce { challenge: pkce_challenge(&verifier), verifier }
    }
}

/// `BASE64URL(SHA256(verifier))` without padding (RFC 7636 S256).
pub fn pkce_challenge(verifier: &str) -> String {
    base64url(&Sha256::digest(verifier.as_bytes()))
}

/// A random `state` value (128 bits, base64url).
pub fn random_state() -> String {
    let mut b = [0u8; 16];
    random_bytes(&mut b);
    base64url(&b)
}

/// The loopback redirect for a port: `http://localhost:<port>/callback`.
pub fn loopback_redirect_uri(port: u16) -> String {
    format!("http://localhost:{port}/callback")
}

/// The authorization URL. Parameter order follows AGENTS.md: `client_id, redirect_uri, response_type=code, scope,
/// [kc_action], state, code_challenge, code_challenge_method=S256`.
pub fn authorize_url(
    endpoints: &OidcEndpoints,
    client_id: &str,
    redirect_uri: &str,
    scope: &str,
    state: &str,
    code_challenge: &str,
    kc_action: Option<&str>,
) -> String {
    let mut q: Vec<(&str, &str)> =
        vec![("client_id", client_id), ("redirect_uri", redirect_uri), ("response_type", "code"), ("scope", scope)];
    if let Some(a) = kc_action.filter(|a| !a.is_empty()) {
        q.push(("kc_action", a));
    }
    q.extend([("state", state), ("code_challenge", code_challenge), ("code_challenge_method", "S256")]);
    format!("{}?{}", endpoints.authorization, build_query(&q))
}

/// The "Account & contacts" page (email, phone, Dannie ID) on login.dannie.cc: an authorization URL with
/// `scope=openid` and `kc_action=dncc-passport`, exactly as AGENTS.md describes for direct OIDC clients.
pub fn account_contacts_url(
    endpoints: &OidcEndpoints,
    client_id: &str,
    redirect_uri: &str,
    state: &str,
    code_challenge: &str,
) -> String {
    authorize_url(endpoints, client_id, redirect_uri, "openid", state, code_challenge, Some(KC_ACTION_ACCOUNT_CONTACTS))
}

/// The account deletion page on login.dannie.cc (`kc_action=zp-delete-account`). Sign out afterwards.
pub fn delete_account_url(
    endpoints: &OidcEndpoints,
    client_id: &str,
    redirect_uri: &str,
    state: &str,
    code_challenge: &str,
) -> String {
    authorize_url(endpoints, client_id, redirect_uri, "openid", state, code_challenge, Some(KC_ACTION_DELETE_ACCOUNT))
}

/// Form body of the authorization-code exchange.
pub fn code_exchange_form(client_id: &str, code: &str, redirect_uri: &str, verifier: &str) -> String {
    build_query(&[
        ("grant_type", "authorization_code"),
        ("client_id", client_id),
        ("code", code),
        ("redirect_uri", redirect_uri),
        ("code_verifier", verifier),
    ])
}

/// Form body of a refresh.
pub fn refresh_form(client_id: &str, refresh_token: &str) -> String {
    build_query(&[("grant_type", "refresh_token"), ("client_id", client_id), ("refresh_token", refresh_token)])
}

/// Form body of the back-channel logout (ends the login.dannie.cc session of this refresh token).
pub fn logout_form(client_id: &str, refresh_token: &str) -> String {
    build_query(&[("client_id", client_id), ("refresh_token", refresh_token)])
}

// MARK: Tokens and claims

/// Tokens of a signed-in user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
    pub id_token: String,
    /// When the access token expires, ms since the epoch (0: unknown).
    pub expires_at_ms: i64,
}

impl Tokens {
    /// Whether the access token expires within `margin_ms` of `now_ms` (unknown expiry counts as fresh).
    pub fn expires_within(&self, now_ms: i64, margin_ms: i64) -> bool {
        self.expires_at_ms != 0 && self.expires_at_ms - margin_ms <= now_ms
    }
}

/// Parses a token endpoint answer. A refresh answer without `refresh_token`/`id_token` keeps those of `previous`.
pub fn parse_token_response(text: &str, now_ms: i64, previous: Option<&Tokens>) -> Result<Tokens, ComError> {
    let v: Value = serde_json::from_str(text).map_err(|e| ComError::Json(format!("token answer: {e}")))?;
    if let Some(err) = v.get("error").and_then(Value::as_str) {
        let d = v.get("error_description").and_then(Value::as_str).unwrap_or(err);
        return Err(ComError::Auth(d.to_string()));
    }
    let access = v
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ComError::Auth("no access token in the answer".into()))?;
    let keep = |k: &str, old: Option<&str>| {
        v.get(k).and_then(Value::as_str).map(str::to_string).or(old.map(str::to_string)).unwrap_or_default()
    };
    let expires_in = v.get("expires_in").and_then(Value::as_i64).unwrap_or(0);
    Ok(Tokens {
        access_token: access.to_string(),
        refresh_token: keep("refresh_token", previous.map(|p| p.refresh_token.as_str())),
        id_token: keep("id_token", previous.map(|p| p.id_token.as_str())),
        expires_at_ms: if expires_in > 0 { now_ms + expires_in * 1000 } else { 0 },
    })
}

/// The claims COM42 reads from an ID token. `email` is decoded for completeness but never stored or sent anywhere.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdClaims {
    pub sub: String,
    pub dncc_id: Option<String>,
    pub name: Option<String>,
    pub given_name: Option<String>,
    pub family_name: Option<String>,
    pub preferred_username: Option<String>,
    pub email: Option<String>,
    pub calls_allowed: Option<bool>,
    /// Expiry, seconds since the epoch.
    pub exp: Option<i64>,
}

/// Decodes the payload of a JWT. The signature is not verified: the token came straight from the token endpoint
/// over TLS (OIDC Core 3.1.3.7), and the relay validates access tokens itself.
pub fn decode_jwt_claims(jwt: &str) -> Result<Value, ComError> {
    let payload = jwt.split('.').nth(1).ok_or_else(|| ComError::Auth("not a JWT".into()))?;
    let bytes = base64url_decode(payload).ok_or_else(|| ComError::Auth("JWT payload is not base64url".into()))?;
    serde_json::from_slice(&bytes).map_err(|e| ComError::Auth(format!("JWT payload: {e}")))
}

pub fn decode_id_claims(jwt: &str) -> Result<IdClaims, ComError> {
    let v = decode_jwt_claims(jwt)?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string).filter(|x| !x.is_empty());
    Ok(IdClaims {
        sub: s("sub").unwrap_or_default(),
        dncc_id: s("dncc_id"),
        name: s("name"),
        given_name: s("given_name"),
        family_name: s("family_name"),
        preferred_username: s("preferred_username"),
        email: s("email"),
        calls_allowed: v.get("calls_allowed").and_then(Value::as_bool),
        exp: v.get("exp").and_then(Value::as_i64),
    })
}

/// What this device keeps about the signed-in user (`account.json`, same keys as iOS `ComAccount.Profile`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    /// OIDC `sub`.
    pub user_id: String,
    /// `dncc_id`, DN-XXXXXXXXXX.
    pub dncc_id: String,
    pub display_name: String,
    #[serde(default = "yes")]
    pub calls_allowed: bool,
}

fn yes() -> bool {
    true
}

impl Default for Profile {
    fn default() -> Self {
        Profile { user_id: String::new(), dncc_id: String::new(), display_name: String::new(), calls_allowed: true }
    }
}

/// The profile after a sign-in: id and Dannie ID from the claims; the name from `name`, else given + family name,
/// else `preferred_username` unless it is an email address, else the previous name, else the Dannie ID.
pub fn profile_from_claims(claims: &IdClaims, previous: &Profile) -> Profile {
    let mut p = previous.clone();
    if !claims.sub.is_empty() {
        p.user_id = claims.sub.clone();
    }
    if let Some(d) = &claims.dncc_id {
        p.dncc_id = d.clone();
    }
    p.calls_allowed = claims.calls_allowed.unwrap_or(true);
    let joined = [claims.given_name.as_deref(), claims.family_name.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    let name = claims
        .name
        .clone()
        .or_else(|| (!joined.is_empty()).then_some(joined))
        .or_else(|| claims.preferred_username.clone().filter(|u| !u.contains('@') && !u.starts_with('+')));
    match name {
        Some(n) => p.display_name = n,
        None if p.display_name.is_empty() => p.display_name = p.dncc_id.clone(),
        None => {}
    }
    p
}

// MARK: Token storage

/// Where tokens are kept. Hosts with an OS keychain implement this; [`FileTokenStore`] is the portable default.
pub trait TokenStore: Send {
    fn load(&self) -> Result<Option<Tokens>, ComError>;
    fn save(&self, tokens: &Tokens) -> Result<(), ComError>;
    fn clear(&self) -> Result<(), ComError>;
}

/// `tokens.json` in a folder, readable by the owner only (0600) on Unix.
#[derive(Debug, Clone)]
pub struct FileTokenStore {
    path: PathBuf,
}

impl FileTokenStore {
    pub fn new(dir: impl AsRef<Path>) -> FileTokenStore {
        FileTokenStore { path: dir.as_ref().join(TOKENS_FILE) }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl TokenStore for FileTokenStore {
    fn load(&self) -> Result<Option<Tokens>, ComError> {
        match std::fs::read(&self.path) {
            Ok(b) => serde_json::from_slice(&b)
                .map(Some)
                .map_err(|e| ComError::Json(format!("{}: {e}", self.path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(ComError::io(&self.path, e)),
        }
    }

    fn save(&self, tokens: &Tokens) -> Result<(), ComError> {
        let data = serde_json::to_vec(tokens).map_err(|e| ComError::Json(e.to_string()))?;
        write_private(&self.path, &data)
    }

    fn clear(&self) -> Result<(), ComError> {
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(ComError::io(&self.path, e)),
        }
    }
}

/// Tokens in memory only (tests, kiosk sessions).
#[derive(Debug, Default)]
pub struct MemoryTokenStore {
    tokens: std::sync::Mutex<Option<Tokens>>,
}

impl TokenStore for MemoryTokenStore {
    fn load(&self) -> Result<Option<Tokens>, ComError> {
        Ok(self.tokens.lock().unwrap().clone())
    }
    fn save(&self, tokens: &Tokens) -> Result<(), ComError> {
        *self.tokens.lock().unwrap() = Some(tokens.clone());
        Ok(())
    }
    fn clear(&self) -> Result<(), ComError> {
        *self.tokens.lock().unwrap() = None;
        Ok(())
    }
}

/// An atomic write whose file is created with mode 0600 on Unix (before any secret is written to it).
fn write_private(path: &Path, data: &[u8]) -> Result<(), ComError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let dir = path.parent().ok_or_else(|| ComError::Io("no parent folder".into()))?;
        std::fs::create_dir_all(dir).map_err(|e| ComError::io(dir, e))?;
        let tmp = dir.join(format!(".{}.{}.tmp", TOKENS_FILE, crate::util::random_hex(6)));
        let result = (|| {
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
            f.write_all(data)?;
            f.sync_all()?;
            drop(f);
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
            std::fs::rename(&tmp, path)
        })();
        if let Err(e) = result {
            let _ = std::fs::remove_file(&tmp);
            return Err(ComError::io(path, e));
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        // Windows: the file inherits the per-user ACL of the application data folder.
        write_atomic(path, data)
    }
}

// MARK: Account state

/// The signed-in state of this device: the profile file plus tokens in a [`TokenStore`].
pub struct Account {
    dir: PathBuf,
    profile: Profile,
    tokens: Option<Tokens>,
    token_store: Box<dyn TokenStore>,
}

impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account")
            .field("dir", &self.dir)
            .field("profile", &self.profile)
            .field("signed_in", &self.is_signed_in())
            .finish()
    }
}

impl Account {
    /// Loads `account.json` from `dir` and the tokens from `token_store`. Signed in only when both are present.
    pub fn open(dir: impl AsRef<Path>, token_store: Box<dyn TokenStore>) -> Result<Account, ComError> {
        let dir = dir.as_ref().to_path_buf();
        let path = dir.join(PROFILE_FILE);
        let profile = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| ComError::Json(format!("{}: {e}", path.display())))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Profile::default(),
            Err(e) => return Err(ComError::io(&path, e)),
        };
        let tokens = token_store.load()?;
        Ok(Account { dir, profile, tokens, token_store })
    }

    /// `open` with [`FileTokenStore`] in the same folder.
    pub fn open_with_file_tokens(dir: impl AsRef<Path>) -> Result<Account, ComError> {
        let store = FileTokenStore::new(dir.as_ref());
        Account::open(dir, Box::new(store))
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    pub fn tokens(&self) -> Option<&Tokens> {
        self.tokens.as_ref()
    }

    /// The bearer token for the relay, when signed in.
    pub fn access_token(&self) -> Option<String> {
        self.is_signed_in().then(|| self.tokens.as_ref().map(|t| t.access_token.clone())).flatten()
    }

    pub fn is_signed_in(&self) -> bool {
        !self.profile.user_id.is_empty() && self.tokens.as_ref().is_some_and(|t| !t.access_token.is_empty())
    }

    /// Whether the access token should be refreshed now (expires within a minute).
    pub fn needs_refresh(&self, now_ms: i64) -> bool {
        self.tokens.as_ref().is_some_and(|t| t.expires_within(now_ms, 60_000) && !t.refresh_token.is_empty())
    }

    /// Takes new tokens (sign-in or refresh): reads the profile from the ID token (else the access token), stores
    /// the profile and the tokens, and returns the profile.
    pub fn apply_tokens(&mut self, tokens: Tokens) -> Result<Profile, ComError> {
        let claims = [tokens.id_token.as_str(), tokens.access_token.as_str()]
            .iter()
            .filter(|t| !t.is_empty())
            .find_map(|t| decode_id_claims(t).ok().filter(|c| !c.sub.is_empty()));
        let profile = match claims {
            Some(c) => profile_from_claims(&c, &self.profile),
            None if !self.profile.user_id.is_empty() => self.profile.clone(),
            None => return Err(ComError::Auth("the tokens carry no user id".into())),
        };
        self.token_store.save(&tokens)?;
        let data = serde_json::to_vec_pretty(&profile).map_err(|e| ComError::Json(e.to_string()))?;
        write_atomic(&self.dir.join(PROFILE_FILE), &data)?;
        self.profile = profile.clone();
        self.tokens = Some(tokens);
        Ok(profile)
    }

    /// Forgets the profile and the tokens on this device. Returns the refresh token so the host can end the
    /// login.dannie.cc session (`TokenClient::logout`); clear `ComStore.config.my_user_id` too.
    pub fn sign_out(&mut self) -> Result<Option<String>, ComError> {
        let refresh = self.tokens.take().map(|t| t.refresh_token).filter(|r| !r.is_empty());
        self.profile = Profile::default();
        self.token_store.clear()?;
        match std::fs::remove_file(self.dir.join(PROFILE_FILE)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(ComError::io(&self.dir.join(PROFILE_FILE), e)),
        }
        Ok(refresh)
    }

    /// The relay directory identity: `(userId, dnccId, displayName)` only.
    pub fn relay_identity(&self) -> (String, String, String) {
        (self.profile.user_id.clone(), self.profile.dncc_id.clone(), self.profile.display_name.clone())
    }
}

// MARK: Loopback redirect

/// The page the browser shows after the redirect. The caller supplies localized texts; defaults are English.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallbackPage {
    /// BCP 47 language of the texts (`<html lang>`).
    pub lang: String,
    pub title: String,
    pub heading: String,
    pub message: String,
    pub failure_heading: String,
    pub failure_message: String,
}

impl Default for CallbackPage {
    fn default() -> Self {
        CallbackPage {
            lang: "en".into(),
            title: "Signed in · OFF42".into(),
            heading: "Signed in".into(),
            message: "You're signed in to OFF42. You can close this tab and return to the app.".into(),
            failure_heading: "Sign-in didn't finish".into(),
            failure_message: "Return to the app and try again. You can close this tab.".into(),
        }
    }
}

impl CallbackPage {
    /// The HTML document (all texts escaped).
    pub fn html(&self, success: bool) -> String {
        let (h, m, color, bg, mark) = if success {
            (&self.heading, &self.message, "#166534", "#e6f6ec", "M20 6 9 17l-5-5")
        } else {
            (&self.failure_heading, &self.failure_message, "#991b1b", "#fdecec", "M18 6 6 18M6 6l12 12")
        };
        format!(
            "<!doctype html><html lang=\"{lang}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>{title}</title><style>*{{box-sizing:border-box}}body{{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;\
background:#f3f5f7;color:#18212e;font-family:system-ui,-apple-system,'Segoe UI',Roboto,sans-serif;padding:24px}}\
.card{{background:#fff;border:1px solid #e1e6ec;border-radius:16px;padding:36px 32px;max-width:400px;width:100%;text-align:center}}\
.icon{{width:48px;height:48px;border-radius:999px;background:{bg};color:{color};display:inline-flex;align-items:center;justify-content:center;margin-bottom:16px}}\
h1{{margin:0 0 8px;font-size:21px}}p{{margin:0;font-size:14px;line-height:1.5;color:#526071}}</style></head><body><main class=\"card\">\
<div class=\"icon\" aria-hidden=\"true\"><svg width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2.2\" \
stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"{mark}\"/></svg></div><h1>{h}</h1><p>{m}</p></main>\
<script>try{{history.replaceState(null,'','/callback')}}catch(e){{}}</script></body></html>",
            lang = html_escape(&self.lang),
            title = html_escape(&self.title),
            h = html_escape(h),
            m = html_escape(m),
        )
    }
}

/// A one-shot HTTP listener on 127.0.0.1 (and `[::1]` on the same port when available, since browsers may resolve
/// `localhost` to either) that receives the authorization redirect.
#[derive(Debug)]
pub struct LoopbackListener {
    listeners: Vec<TcpListener>,
    port: u16,
}

impl LoopbackListener {
    /// Binds a random free port.
    pub fn bind() -> Result<LoopbackListener, ComError> {
        let v4 = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .map_err(|e| ComError::Io(format!("loopback listener: {e}")))?;
        let port = v4.local_addr().map_err(|e| ComError::Io(e.to_string()))?.port();
        let mut listeners = vec![v4];
        if let Ok(v6) = TcpListener::bind(SocketAddr::from(([0u16, 0, 0, 0, 0, 0, 0, 1], port))) {
            listeners.push(v6);
        }
        for l in &listeners {
            l.set_nonblocking(true).map_err(|e| ComError::Io(e.to_string()))?;
        }
        Ok(LoopbackListener { listeners, port })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// `http://localhost:<port>/callback`.
    pub fn redirect_uri(&self) -> String {
        loopback_redirect_uri(self.port)
    }

    /// Waits for `GET /callback?code=…&state=…`, answers the browser with `page` and returns the code. Requests for
    /// other paths (favicon) get 404 and the wait goes on. An `error` from login.dannie.cc, a wrong `state` or a
    /// missing code end the wait with an error (the browser gets the failure page); so does the timeout.
    pub fn wait_for_code(
        &self,
        expected_state: &str,
        timeout: Duration,
        page: &CallbackPage,
    ) -> Result<String, ComError> {
        self.wait_for_code_cancellable(expected_state, timeout, page, &|| false)
    }

    /// `wait_for_code` that also stops when `cancelled()` returns true (checked every 25 ms), e.g. when the user
    /// closes the sign-in sheet in the app.
    pub fn wait_for_code_cancellable(
        &self,
        expected_state: &str,
        timeout: Duration,
        page: &CallbackPage,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<String, ComError> {
        let deadline = Instant::now() + timeout;
        loop {
            for l in &self.listeners {
                match l.accept() {
                    Ok((stream, _)) => {
                        if let Some(result) = handle_redirect(stream, expected_state, page) {
                            return result;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(ComError::Io(format!("loopback listener: {e}"))),
                }
            }
            if cancelled() {
                return Err(ComError::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(ComError::Timeout);
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

/// Serves one connection. `None`: not the redirect (keep waiting).
fn handle_redirect(
    mut stream: TcpStream,
    expected_state: &str,
    page: &CallbackPage,
) -> Option<Result<String, ComError>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    while buf.len() < 16_384 && !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let head = String::from_utf8_lossy(&buf);
    let line = head.lines().next().unwrap_or("");
    let mut parts = line.split(' ');
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if method != "GET" || path != "/callback" {
        respond(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "Not found");
        return None;
    }
    let q = parse_query(query);
    let get = |k: &str| q.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let result = if let Some(err) = get("error") {
        Err(ComError::Auth(get("error_description").unwrap_or(err)))
    } else if get("state").as_deref() != Some(expected_state) {
        Err(ComError::StateMismatch)
    } else {
        match get("code").filter(|c| !c.is_empty()) {
            Some(code) => Ok(code),
            None => Err(ComError::Auth("no authorization code in the redirect".into())),
        }
    };
    let ok = result.is_ok();
    respond(&mut stream, if ok { "200 OK" } else { "400 Bad Request" }, "text/html; charset=utf-8", &page.html(ok));
    Some(result)
}

fn respond(stream: &mut TcpStream, status: &str, content_type: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

/// One browser sign-in (or account page) in progress: the PKCE pair, the state, the loopback listener and the URL
/// the host opens in the system browser.
#[derive(Debug)]
pub struct SignInSession {
    pub endpoints: OidcEndpoints,
    pub client_id: String,
    pub pkce: Pkce,
    pub state: String,
    pub listener: LoopbackListener,
    /// Open this in the default browser.
    pub authorize_url: String,
}

impl SignInSession {
    /// Starts a sign-in at login.dannie.cc (`kc_action` None), the "Account & contacts" page
    /// ([`KC_ACTION_ACCOUNT_CONTACTS`]) or account deletion ([`KC_ACTION_DELETE_ACCOUNT`]).
    pub fn start(kc_action: Option<&str>) -> Result<SignInSession, ComError> {
        SignInSession::start_with(OidcEndpoints::production(), CLIENT_ID, kc_action)
    }

    /// `start` for another issuer or client (tests, staging realms).
    pub fn start_with(
        endpoints: OidcEndpoints,
        client_id: &str,
        kc_action: Option<&str>,
    ) -> Result<SignInSession, ComError> {
        let listener = LoopbackListener::bind()?;
        let pkce = Pkce::generate();
        let state = random_state();
        let redirect = listener.redirect_uri();
        let scope = if kc_action.is_some() { "openid" } else { SCOPE };
        let url = authorize_url(&endpoints, client_id, &redirect, scope, &state, &pkce.challenge, kc_action);
        Ok(SignInSession { endpoints, client_id: client_id.to_string(), pkce, state, listener, authorize_url: url })
    }

    pub fn redirect_uri(&self) -> String {
        self.listener.redirect_uri()
    }

    /// Waits for the browser to come back (3 minutes is what the Mac allows).
    pub fn wait_for_code(&self, timeout: Duration, page: &CallbackPage) -> Result<String, ComError> {
        self.listener.wait_for_code(&self.state, timeout, page)
    }

    /// The form body that exchanges `code` (for hosts that send it themselves).
    pub fn exchange_form(&self, code: &str) -> String {
        code_exchange_form(&self.client_id, code, &self.redirect_uri(), &self.pkce.verifier)
    }
}

/// The default wait for the browser (as the Mac: 3 minutes).
pub const DEFAULT_SIGN_IN_TIMEOUT: Duration = Duration::from_secs(180);

#[cfg(feature = "net")]
pub use token_client::TokenClient;

#[cfg(feature = "net")]
mod token_client {
    use std::time::Duration;

    use super::*;
    use crate::relay::client::{agent, map_err};
    use crate::util::now_ms;

    /// Token endpoint client (exchange, refresh, logout).
    #[derive(Clone)]
    pub struct TokenClient {
        pub endpoints: OidcEndpoints,
        pub client_id: String,
        agent: ureq::Agent,
    }

    impl std::fmt::Debug for TokenClient {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("TokenClient")
                .field("endpoints", &self.endpoints)
                .field("client_id", &self.client_id)
                .finish()
        }
    }

    impl TokenClient {
        /// login.dannie.cc, client `off42`, 20 s timeout.
        pub fn production() -> TokenClient {
            TokenClient::new(OidcEndpoints::production(), CLIENT_ID)
        }

        pub fn new(endpoints: OidcEndpoints, client_id: &str) -> TokenClient {
            TokenClient { endpoints, client_id: client_id.to_string(), agent: agent(Duration::from_secs(20)) }
        }

        fn post(&self, url: &str, form: String) -> Result<String, ComError> {
            let mut resp = self
                .agent
                .post(url)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .header("Accept", "application/json")
                .send(form.into_bytes())
                .map_err(map_err)?;
            let status = resp.status().as_u16();
            let text = resp.body_mut().with_config().limit(1 << 20).read_to_string().map_err(map_err)?;
            if status >= 300 {
                // OAuth errors carry `error`/`error_description`; anything else is an HTTP failure.
                if let Err(e @ ComError::Auth(_)) = parse_token_response(&text, 0, None) {
                    return Err(e);
                }
                return Err(ComError::Http { status: status as i64, message: text.chars().take(200).collect() });
            }
            Ok(text)
        }

        pub fn exchange_code(&self, code: &str, redirect_uri: &str, verifier: &str) -> Result<Tokens, ComError> {
            let text =
                self.post(&self.endpoints.token, code_exchange_form(&self.client_id, code, redirect_uri, verifier))?;
            parse_token_response(&text, now_ms(), None)
        }

        pub fn refresh(&self, previous: &Tokens) -> Result<Tokens, ComError> {
            if previous.refresh_token.is_empty() {
                return Err(ComError::NotSignedIn);
            }
            let text = self.post(&self.endpoints.token, refresh_form(&self.client_id, &previous.refresh_token))?;
            parse_token_response(&text, now_ms(), Some(previous))
        }

        /// Ends the login.dannie.cc session of a refresh token.
        pub fn logout(&self, refresh_token: &str) -> Result<(), ComError> {
            self.post(&self.endpoints.logout, logout_form(&self.client_id, refresh_token)).map(|_| ())
        }

        /// The whole browser round trip after the host opened `session.authorize_url`: waits for the redirect,
        /// exchanges the code and stores the result in `account`.
        pub fn complete(
            &self,
            session: &SignInSession,
            account: &mut Account,
            timeout: Duration,
            page: &CallbackPage,
        ) -> Result<Profile, ComError> {
            let code = session.wait_for_code(timeout, page)?;
            let tokens = self.exchange_code(&code, &session.redirect_uri(), &session.pkce.verifier)?;
            account.apply_tokens(tokens)
        }

        /// Refreshes the account's tokens if they expire within a minute. `Ok(false)`: nothing to do.
        pub fn refresh_if_needed(&self, account: &mut Account) -> Result<bool, ComError> {
            if !account.needs_refresh(now_ms()) {
                return Ok(false);
            }
            let prev = account.tokens().cloned().ok_or(ComError::NotSignedIn)?;
            let fresh = self.refresh(&prev)?;
            account.apply_tokens(fresh)?;
            Ok(true)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn jwt(claims: &Value) -> String {
        format!("{}.{}.sig", base64url(br#"{"alg":"RS256"}"#), base64url(claims.to_string().as_bytes()))
    }

    #[test]
    fn pkce_matches_rfc7636_example() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let p = Pkce::generate();
        assert_eq!(p.verifier.len(), 43);
        assert_eq!(p.challenge, pkce_challenge(&p.verifier));
        assert_ne!(random_state(), random_state());
    }

    #[test]
    fn urls_follow_agents_md() {
        let e = OidcEndpoints::production();
        assert_eq!(e.token, "https://login.dannie.cc/realms/projects/protocol/openid-connect/token");
        let u = account_contacts_url(&e, CLIENT_ID, "http://localhost:5000/callback", "st", "ch");
        assert_eq!(
            u,
            "https://login.dannie.cc/realms/projects/protocol/openid-connect/auth?client_id=off42&redirect_uri=http%3A%2F%2Flocalhost%3A5000%2Fcallback\
&response_type=code&scope=openid&kc_action=dncc-passport&state=st&code_challenge=ch&code_challenge_method=S256"
        );
        assert!(delete_account_url(&e, CLIENT_ID, "r", "s", "c").contains("&kc_action=zp-delete-account&"));
        let sign_in = authorize_url(&e, CLIENT_ID, "r", SCOPE, "s", "c", None);
        assert!(sign_in.contains("scope=openid%20profile") && !sign_in.contains("kc_action"));
        assert_eq!(
            code_exchange_form("off42", "a b", "http://localhost:1/callback", "v"),
            "grant_type=authorization_code&client_id=off42&code=a%20b&redirect_uri=http%3A%2F%2Flocalhost%3A1%2Fcallback&code_verifier=v"
        );
    }

    #[test]
    fn claims_to_profile_never_keeps_contacts() {
        let t = jwt(
            &serde_json::json!({"sub":"s-1","dncc_id":"DN-1234567890","email":"a@b.c","phone_number":"+37060000000",
            "preferred_username":"a@b.c","given_name":"Anna","family_name":"B"}),
        );
        let c = decode_id_claims(&t).unwrap();
        assert_eq!(c.email.as_deref(), Some("a@b.c"));
        let p = profile_from_claims(&c, &Profile::default());
        assert_eq!(
            p,
            Profile {
                user_id: "s-1".into(),
                dncc_id: "DN-1234567890".into(),
                display_name: "Anna B".into(),
                calls_allowed: true
            }
        );
        let only_mail =
            decode_id_claims(&jwt(&serde_json::json!({"sub":"s","dncc_id":"DN-1","preferred_username":"x@y.z"})))
                .unwrap();
        assert_eq!(profile_from_claims(&only_mail, &Profile::default()).display_name, "DN-1");
        assert!(decode_id_claims("garbage").is_err());
    }

    #[test]
    fn token_parsing_and_expiry() {
        let t = parse_token_response(
            r#"{"access_token":"A","refresh_token":"R","id_token":"I","expires_in":300}"#,
            1000,
            None,
        )
        .unwrap();
        assert_eq!(t.expires_at_ms, 301_000);
        assert!(!t.expires_within(1000, 60_000) && t.expires_within(250_000, 60_000));
        let r = parse_token_response(r#"{"access_token":"A2","expires_in":300}"#, 0, Some(&t)).unwrap();
        assert_eq!((r.refresh_token.as_str(), r.id_token.as_str()), ("R", "I"));
        assert!(
            matches!(parse_token_response(r#"{"error":"invalid_grant","error_description":"Code not valid"}"#, 0, None), Err(ComError::Auth(m)) if m == "Code not valid")
        );
    }

    #[test]
    fn account_files_hold_only_ids_and_name() {
        let dir = tempfile::tempdir().unwrap();
        let mut acc = Account::open_with_file_tokens(dir.path()).unwrap();
        assert!(!acc.is_signed_in());
        let id = jwt(
            &serde_json::json!({"sub":"s-9","dncc_id":"DN-9","name":"Max","email":"max@example.com","phone_number":"+37061234567"}),
        );
        let p = acc
            .apply_tokens(Tokens {
                access_token: "AT".into(),
                refresh_token: "RT".into(),
                id_token: id,
                expires_at_ms: 0,
            })
            .unwrap();
        assert_eq!(p.display_name, "Max");
        let profile_text = std::fs::read_to_string(dir.path().join(PROFILE_FILE)).unwrap();
        assert!(!profile_text.contains("example.com") && !profile_text.contains("+370"), "{profile_text}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(TOKENS_FILE)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let again = Account::open_with_file_tokens(dir.path()).unwrap();
        assert!(again.is_signed_in());
        assert_eq!(again.access_token().as_deref(), Some("AT"));
        let mut again = again;
        assert_eq!(again.sign_out().unwrap().as_deref(), Some("RT"));
        assert!(!dir.path().join(TOKENS_FILE).exists() && !dir.path().join(PROFILE_FILE).exists());
        assert!(!Account::open_with_file_tokens(dir.path()).unwrap().is_signed_in());
    }

    fn browser_get(port: u16, target: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(s, "GET {target} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n").unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn loopback_validates_state_and_ignores_other_paths() {
        let l = LoopbackListener::bind().unwrap();
        assert!(l.redirect_uri().starts_with("http://localhost:"));
        let port = l.port();
        let browser = std::thread::spawn(move || {
            let fav = browser_get(port, "/favicon.ico");
            let page = browser_get(port, "/callback?code=C%2F1&state=good");
            (fav, page)
        });
        let page =
            CallbackPage { lang: "ru".into(), heading: "Вход выполнен <ok>".into(), ..Default::default() };
        let code = l.wait_for_code("good", Duration::from_secs(10), &page).unwrap();
        assert_eq!(code, "C/1");
        let (fav, html) = browser.join().unwrap();
        assert!(fav.starts_with("HTTP/1.1 404"));
        assert!(
            html.starts_with("HTTP/1.1 200")
                && html.contains("lang=\"ru\"")
                && html.contains("Вход выполнен &lt;ok&gt;")
        );

        let l = LoopbackListener::bind().unwrap();
        let port = l.port();
        let t = std::thread::spawn(move || browser_get(port, "/callback?code=X&state=evil"));
        assert!(matches!(
            l.wait_for_code("good", Duration::from_secs(10), &CallbackPage::default()),
            Err(ComError::StateMismatch)
        ));
        assert!(t.join().unwrap().starts_with("HTTP/1.1 400"));

        let l = LoopbackListener::bind().unwrap();
        let port = l.port();
        let t = std::thread::spawn(move || {
            browser_get(port, "/callback?error=access_denied&error_description=User+cancelled&state=good")
        });
        assert!(
            matches!(l.wait_for_code("good", Duration::from_secs(10), &CallbackPage::default()), Err(ComError::Auth(m)) if m == "User cancelled")
        );
        t.join().unwrap();

        let l = LoopbackListener::bind().unwrap();
        assert!(matches!(
            l.wait_for_code("s", Duration::from_millis(100), &CallbackPage::default()),
            Err(ComError::Timeout)
        ));
        assert!(matches!(
            l.wait_for_code_cancellable("s", Duration::from_secs(5), &CallbackPage::default(), &|| true),
            Err(ComError::Cancelled)
        ));
    }
}
