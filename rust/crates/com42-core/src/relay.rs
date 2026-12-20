//! The COM42 relay protocol (server/com42-relay on com.off42.cc, API of 2026-12-20).
//!
//! [`api`] builds every request (method, path, JSON body) and parses every response without doing I/O, so a web host
//! can send them with `fetch`. With the `net` feature [`RelayClient`] sends them over HTTPS (ureq + rustls), chooses
//! the credential of each request and runs the Mac/iOS chat sync ([`RelayClient::sync_room`]).
//!
//! Credentials (server/com42-relay/API.md): every request but `token`, an unauthenticated `create` and `/api/health`
//! carries `Authorization: Bearer <token>`:
//!
//! * the login.dannie.cc **access token** of a signed-in account: required for `/api/users/*` and
//!   `/api/rooms/summaries` (a room token there gets 401 `account_required`), and accepted in every room;
//! * a **room token** (`rt1.…`, 12 hours, one room) from `POST /api/room/<slug>/token` for people without an account.
//!   The organiser's app keeps a random **host key** per room (`Room::host_token`); sending it with `create`/`token`
//!   makes the caller the room's host again. Identity (sender, reactor, host) always comes from the credential: no
//!   request body names the caller.
//!
//! Privacy: the relay receives the access token (whose claims carry the account `sub`, `dncc_id` and name), room
//! slugs, the messages and files sent to a room, and presence/call signalling. Address books, email addresses, phone
//! numbers and contact hashes are never sent; people are found only by their exact Dannie ID (`lookup`). Relayed
//! messages and files are deleted from the relay once every recipient has acknowledged them.

pub mod api {
    use serde::{Deserialize, Serialize};
    use serde_json::{json, Value};

    use crate::model::{
        CallEvent, CallEventType, CallInviteResult, CallResponse, ChatMessage, DeliveryStatus, Presence, Receipt,
        RoomSummary,
    };
    use crate::util::{base64_decode, base64_encode, percent_encode};
    use crate::ComError;

    /// The relay keeps files up to 8 MiB (decoded).
    pub const RELAY_FILE_LIMIT: usize = 8 * 1024 * 1024;
    /// Room tokens start with this; anything else sent as a Bearer is an account access token.
    pub const ROOM_TOKEN_PREFIX: &str = "rt1.";
    /// Room tokens are renewed when they have less than this left (the relay issues them for 12 hours).
    pub const ROOM_TOKEN_RENEW_MS: i64 = 60 * 60 * 1000;
    /// Longest display name the relay keeps.
    pub const MAX_NAME_CHARS: usize = 64;

    /// One relay request: `method` (`GET`/`POST`), `path` (with query, relative to the base URL) and a JSON body.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct RelayRequest {
        pub method: String,
        pub path: String,
        /// JSON text for POST requests.
        pub body: Option<String>,
    }

    impl RelayRequest {
        fn get(path: String) -> RelayRequest {
            RelayRequest { method: "GET".into(), path, body: None }
        }
        fn post(path: String, body: Value) -> RelayRequest {
            RelayRequest { method: "POST".into(), path, body: Some(body.to_string()) }
        }
        /// The absolute URL for a base such as `https://com.off42.cc`.
        pub fn url(&self, base_url: &str) -> String {
            format!("{}{}", base_url.trim_end_matches('/'), self.path)
        }
        /// Which credential the relay expects for this request.
        pub fn auth(&self) -> RequestAuth {
            request_auth(&self.path)
        }
    }

    /// The credential a request needs (API.md "Who may call what").
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum RequestAuth {
        /// `/api/health`, `POST /api/room/<slug>/token` (an account token is optional there).
        None,
        /// `/api/users/*`, `/api/rooms/summaries`: the account access token only.
        Account,
        /// `/api/room/<slug>/*`: the account access token, or a room token for this slug.
        Room(String),
    }

    /// The credential `path` needs.
    pub fn request_auth(path: &str) -> RequestAuth {
        let p = path.split('?').next().unwrap_or(path);
        if p.starts_with("/api/users/") || p == "/api/rooms/summaries" {
            return RequestAuth::Account;
        }
        if let Some(rest) = p.strip_prefix("/api/room/") {
            let mut parts = rest.splitn(2, '/');
            let slug = crate::util::percent_decode(parts.next().unwrap_or(""), false);
            if parts.next() == Some("token") {
                return RequestAuth::None;
            }
            return RequestAuth::Room(slug);
        }
        RequestAuth::None
    }

    /// Whether a Bearer token is a relay room token (`rt1.…`) rather than an account access token.
    pub fn is_room_token(token: &str) -> bool {
        token.starts_with(ROOM_TOKEN_PREFIX)
    }

    fn room_path(slug: &str, action: &str) -> String {
        format!("/api/room/{}/{}", percent_encode(slug), action)
    }

    fn name(raw: &str) -> String {
        raw.trim().chars().take(MAX_NAME_CHARS).collect()
    }

    /// `DN-` followed by exactly ten digits (a missing hyphen and spaces are tolerated, the `DN` is required), as the
    /// relay normalises the Dannie ID for `lookup`. `None` for anything else (email, phone, names are not searchable).
    pub fn normalize_dncc_id(raw: &str) -> Option<String> {
        let s: String = raw.trim().to_uppercase().chars().filter(|c| !c.is_whitespace()).collect();
        let digits = s.strip_prefix("DN-").or_else(|| s.strip_prefix("DN"))?;
        (digits.len() == 10 && digits.bytes().all(|b| b.is_ascii_digit())).then(|| format!("DN-{digits}"))
    }

    // MARK: Requests: credentials and rooms

    /// `POST /api/room/<slug>/token {name?, hostKey?, roomToken?}`: a room token. Sent with the account access token
    /// (the token is then for the account), or without a credential: a still valid `previous` room token keeps its
    /// holder, the room's `host_key` gives back the organiser's identity, anyone else becomes a new guest.
    pub fn room_token(slug: &str, display_name: &str, host_key: Option<&str>, previous: Option<&str>) -> RelayRequest {
        let mut body = json!({});
        let n = name(display_name);
        if !n.is_empty() {
            body["name"] = json!(n);
        }
        if let Some(k) = host_key.filter(|k| !k.is_empty()) {
            body["hostKey"] = json!(k);
        }
        if let Some(t) = previous.filter(|t| is_room_token(t)) {
            body["roomToken"] = json!(t);
        }
        RelayRequest::post(room_path(slug, "token"), body)
    }

    /// `POST /api/room/<slug>/create {hostKey, hostName, waitingRoom}`: registers a room this device organises. The
    /// first caller becomes its host; the host may call it again to change `waitingRoom` and `hostName`. Without a
    /// credential the answer also carries a room token for the (guest) organiser.
    pub fn create_room(slug: &str, host_key: &str, host_name: &str, waiting_room: bool) -> RelayRequest {
        let n = name(host_name);
        // `name` names a guest organiser's room token (sent without a credential).
        let mut body = json!({ "hostName": n, "name": n, "waitingRoom": waiting_room });
        if !host_key.is_empty() {
            body["hostKey"] = json!(host_key);
        }
        RelayRequest::post(room_path(slug, "create"), body)
    }

    /// A message to send (`/api/room/<slug>/send`). The relay takes the sender and its id from the credential;
    /// `sender` is used only when the credential carries no name.
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct OutgoingMessage {
        pub id: String,
        pub sender: String,
        pub body: String,
        pub reply_to_id: Option<String>,
        pub reply_preview: Option<String>,
        pub attachment_name: Option<String>,
        /// A file this caller uploaded with [`upload_file`] and has not attached yet.
        pub file_id: Option<String>,
    }

    impl OutgoingMessage {
        /// The relay message for a message of the store (`ComStore::add_message`).
        pub fn from_message(m: &ChatMessage) -> OutgoingMessage {
            OutgoingMessage {
                id: m.id.clone(),
                sender: m.sender.clone(),
                body: m.body.clone(),
                reply_to_id: m.reply_to_id.clone(),
                reply_preview: m.reply_preview.clone(),
                attachment_name: m.attachment_name.clone(),
                file_id: m.file_id.clone(),
            }
        }
    }

    /// `GET /api/room/<slug>/poll?chatOnly=1`: the messages addressed to the caller and its own, the receipts of its
    /// own messages.
    pub fn poll(slug: &str) -> RelayRequest {
        RelayRequest::get(room_path(slug, "poll?chatOnly=1"))
    }

    /// `POST /api/room/<slug>/send`.
    pub fn send(slug: &str, m: &OutgoingMessage) -> RelayRequest {
        let mut body = json!({ "id": m.id, "body": m.body });
        let sender = name(&m.sender);
        if !sender.is_empty() {
            body["sender"] = json!(sender);
        }
        if let Some(r) = &m.reply_to_id {
            body["replyToId"] = json!(r);
        }
        if let Some(r) = &m.reply_preview {
            body["replyPreview"] = json!(r.chars().take(120).collect::<String>());
        }
        if let Some(a) = &m.attachment_name {
            body["attachmentName"] = json!(a);
        }
        if let Some(f) = &m.file_id {
            body["fileId"] = json!(f);
        }
        RelayRequest::post(room_path(slug, "send"), body)
    }

    /// `POST /api/room/<slug>/file {fileId, fileName, mimeType, dataBase64}`. Fails for files over 8 MiB.
    pub fn upload_file(
        slug: &str,
        file_id: &str,
        file_name: &str,
        mime_type: &str,
        data: &[u8],
    ) -> Result<RelayRequest, ComError> {
        if data.len() > RELAY_FILE_LIMIT {
            return Err(ComError::FileTooLarge { size: data.len() as i64, limit: RELAY_FILE_LIMIT as i64 });
        }
        if data.is_empty() {
            return Err(ComError::InvalidInput("the file is empty".into()));
        }
        Ok(RelayRequest::post(
            room_path(slug, "file"),
            json!({ "fileId": file_id, "fileName": file_name, "mimeType": mime_type, "dataBase64": base64_encode(data) }),
        ))
    }

    /// `GET /api/room/<slug>/file/<fileId>` (the uploader and the message's recipients only).
    pub fn download_file(slug: &str, file_id: &str) -> RelayRequest {
        RelayRequest::get(room_path(slug, &format!("file/{}", percent_encode(file_id))))
    }

    /// `POST /api/room/<slug>/ack {messageIds, status}`. Only the caller's own receipts count (ids it is not a
    /// recipient of are ignored); a message is deleted from the relay once every recipient acked `delivered`.
    pub fn ack(slug: &str, message_ids: &[String], status: DeliveryStatus) -> RelayRequest {
        let ids: Vec<&String> = message_ids.iter().take(500).collect();
        RelayRequest::post(room_path(slug, "ack"), json!({ "messageIds": ids, "status": status.as_str() }))
    }

    /// `POST /api/room/<slug>/react {messageId, emoji}`: toggles the caller's reaction.
    pub fn react(slug: &str, message_id: &str, emoji: &str) -> RelayRequest {
        RelayRequest::post(room_path(slug, "react"), json!({ "messageId": message_id, "emoji": emoji }))
    }

    /// `POST /api/room/<slug>/delete-msg {messageId}`: the author or the room's host deletes a message (and its file)
    /// from the relay; 403 `forbidden` for anyone else.
    pub fn delete_message(slug: &str, message_id: &str) -> RelayRequest {
        RelayRequest::post(room_path(slug, "delete-msg"), json!({ "messageId": message_id }))
    }

    /// What a host does to another participant of a call (`/api/room/<slug>/moderate`).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ModerationAction {
        /// Removes the participant from the call (`kick`): they get a `kicked` signal and leave; the link still works.
        Kick,
        /// Turns their microphone off (`force_mute`).
        ForceMute,
        /// Stops their screen sharing (`stop_share`).
        StopShare,
    }

    impl ModerationAction {
        pub fn as_str(self) -> &'static str {
            match self {
                ModerationAction::Kick => "kick",
                ModerationAction::ForceMute => "force_mute",
                ModerationAction::StopShare => "stop_share",
            }
        }
    }

    /// `POST /api/room/<slug>/moderate {actorId, targetId, action}`. `actor_peer_id` must be one of the caller's own
    /// call peers (bound to its credential on `join`) and the call's moderator: the host's peer, or any admitted peer
    /// while the host is not in the call; nobody but the host may act on the host. Answers `{ok:true}`, or HTTP 403
    /// `host_only` / 404 `not_found` / 400 `unknown_action`.
    pub fn moderate(slug: &str, actor_peer_id: &str, target_peer_id: &str, action: ModerationAction) -> RelayRequest {
        RelayRequest::post(
            room_path(slug, "moderate"),
            json!({ "actorId": actor_peer_id, "targetId": target_peer_id, "action": action.as_str() }),
        )
    }

    /// Removes a participant from the current call ([`moderate`] with [`ModerationAction::Kick`]). Not a ban: the
    /// person can join again with the link (to the waiting room when it is on).
    pub fn kick_participant(slug: &str, actor_peer_id: &str, target_peer_id: &str) -> RelayRequest {
        moderate(slug, actor_peer_id, target_peer_id, ModerationAction::Kick)
    }

    /// What the host does to a member of the room (not only the call): `/api/room/<slug>/remove|ban|unban`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub enum RoomHostAction {
        /// Removed from the chat and the call and no longer a recipient; may come back through the link.
        Remove,
        /// Removed and refused afterwards (tokens, posting, joining, files). Banning a guest also turns the waiting
        /// room on, since a guest can come back by the link as a new guest.
        Ban,
        /// Lifts a ban.
        Unban,
    }

    impl RoomHostAction {
        pub fn as_str(self) -> &'static str {
            match self {
                RoomHostAction::Remove => "remove",
                RoomHostAction::Ban => "ban",
                RoomHostAction::Unban => "unban",
            }
        }

        pub fn parse(s: &str) -> Option<RoomHostAction> {
            match s {
                "remove" => Some(RoomHostAction::Remove),
                "ban" => Some(RoomHostAction::Ban),
                "unban" => Some(RoomHostAction::Unban),
                _ => None,
            }
        }
    }

    /// `POST /api/room/<slug>/<remove|ban|unban> {target}`: host only. `member_id` is a member id of
    /// [`members`] (the account `sub`, or `g:<id>` for a guest). 403 `host_only`, 400 `unknown_target` /
    /// `cannot_target_self`.
    pub fn room_host_action(slug: &str, action: RoomHostAction, member_id: &str) -> RelayRequest {
        RelayRequest::post(room_path(slug, action.as_str()), json!({ "target": member_id }))
    }

    /// [`room_host_action`] for a participant of the live call, by its call-page peer id (`targetPeerId`).
    pub fn room_host_action_by_peer(slug: &str, action: RoomHostAction, peer_id: &str) -> RelayRequest {
        RelayRequest::post(room_path(slug, action.as_str()), json!({ "targetPeerId": peer_id }))
    }

    /// `GET /api/room/<slug>/members`: the room's members, its host and (for the host only) its bans.
    pub fn members(slug: &str) -> RelayRequest {
        RelayRequest::get(room_path(slug, "members"))
    }

    /// `GET /api/room/<slug>/summary` (members only; 404 `not_found` otherwise).
    pub fn room_summary(slug: &str) -> RelayRequest {
        RelayRequest::get(room_path(slug, "summary"))
    }

    /// `POST /api/rooms/summaries {slugs}` (at most 60; account token only).
    pub fn room_summaries(slugs: &[String]) -> RelayRequest {
        let s: Vec<&String> = slugs.iter().take(60).collect();
        RelayRequest::post("/api/rooms/summaries".into(), json!({ "slugs": s }))
    }

    /// `GET /api/ice?room=<slug>`: STUN/TURN servers (an account token, or a room token for `slug`).
    pub fn ice(slug: Option<&str>) -> RelayRequest {
        match slug.filter(|s| !s.is_empty()) {
            Some(s) => RelayRequest::get(format!("/api/ice?room={}", percent_encode(s))),
            None => RelayRequest::get("/api/ice".into()),
        }
    }

    /// `GET /api/health`.
    pub fn health() -> RelayRequest {
        RelayRequest::get("/api/health".into())
    }

    // MARK: Requests: directory, presence and calls (account token only)

    /// `POST /api/users/heartbeat {}`: marks the signed-in account online for 45 s.
    pub fn heartbeat() -> RelayRequest {
        RelayRequest::post("/api/users/heartbeat".into(), json!({}))
    }

    /// `POST /api/users/sync-dnn {displayName}`: creates/refreshes the account's directory entry from its token
    /// (`sub`, `dncc_id`, name); `display_name` is used only when the token has no name. Call after sign-in and on
    /// app start.
    pub fn sync_identity(display_name: &str) -> RelayRequest {
        let mut body = json!({});
        let n = name(display_name);
        if !n.is_empty() {
            body["displayName"] = json!(n);
        }
        RelayRequest::post("/api/users/sync-dnn".into(), body)
    }

    /// `POST /api/users/unlink-dnn {}`: deletes the account's directory entry (sign-out, account deletion).
    pub fn unlink_identity() -> RelayRequest {
        RelayRequest::post("/api/users/unlink-dnn".into(), json!({}))
    }

    /// `GET /api/users/lookup?q=DN-XXXXXXXXXX`: finds an account by its exact Dannie ID (20 per 10 minutes).
    /// [`ComError::InvalidInput`] for anything that is not a Dannie ID: there is no email, phone or name search.
    pub fn lookup(dncc_id: &str) -> Result<RelayRequest, ComError> {
        let dn = normalize_dncc_id(dncc_id)
            .ok_or_else(|| ComError::InvalidInput("people are found only by their Dannie ID (DN-XXXXXXXXXX)".into()))?;
        Ok(RelayRequest::get(format!("/api/users/lookup?q={}", percent_encode(&dn))))
    }

    /// `POST /api/users/presence {userIds}` (at most 200, empty ids dropped, duplicates removed).
    pub fn presence(user_ids: &[String]) -> RelayRequest {
        let mut ids: Vec<&String> = user_ids.iter().filter(|s| !s.is_empty()).collect();
        ids.sort();
        ids.dedup();
        ids.truncate(200);
        RelayRequest::post("/api/users/presence".into(), json!({ "userIds": ids }))
    }

    /// `POST /api/users/in-call {roomSlug}`; `None` (empty slug) clears the busy flag.
    pub fn in_call(room_slug: Option<&str>) -> RelayRequest {
        RelayRequest::post("/api/users/in-call".into(), json!({ "roomSlug": room_slug.unwrap_or("") }))
    }

    /// `POST /api/users/call-invite {toUserId, roomSlug, audioOnly, fromName}`: rings another account for 45 s. The
    /// caller and its name come from the token (`from_name` only when the token and directory have none).
    pub fn call_invite(to_user_id: &str, room_slug: &str, audio_only: bool, from_name: &str) -> RelayRequest {
        let mut body = json!({ "toUserId": to_user_id, "roomSlug": room_slug, "audioOnly": audio_only });
        let n = name(from_name);
        if !n.is_empty() {
            body["fromName"] = json!(n);
        }
        RelayRequest::post("/api/users/call-invite".into(), body)
    }

    /// `POST /api/users/call-respond {callId, action[, quickText]}`: the callee accepts, declines (optionally with a
    /// quick text, up to 160 characters) or is busy; the caller cancels its own ring.
    pub fn call_respond(call_id: &str, action: CallResponse, quick_text: Option<&str>) -> RelayRequest {
        let mut body = json!({ "callId": call_id, "action": action.as_str() });
        if let Some(q) = quick_text.filter(|q| !q.is_empty()) {
            body["quickText"] = json!(q.chars().take(160).collect::<String>());
        }
        RelayRequest::post("/api/users/call-respond".into(), body)
    }

    /// `GET /api/users/events[?inCall=<slug>]`: pending call events; also marks the account online (and busy in
    /// `in_call_room`).
    pub fn events(in_call_room: Option<&str>) -> RelayRequest {
        match in_call_room.filter(|s| !s.is_empty()) {
            Some(slug) => RelayRequest::get(format!("/api/users/events?inCall={}", percent_encode(slug))),
            None => RelayRequest::get("/api/users/events".into()),
        }
    }

    // MARK: Responses

    pub(crate) fn parse_json(text: &str) -> Result<Value, ComError> {
        serde_json::from_str(text).map_err(|e| ComError::Json(format!("relay answer: {e}")))
    }

    fn s(v: &Value, k: &str) -> String {
        v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
    }

    fn os(v: &Value, k: &str) -> Option<String> {
        v.get(k).and_then(Value::as_str).map(str::to_string)
    }

    fn created_at_ms(m: &Value) -> Option<i64> {
        m.get("createdAt").and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64))).filter(|ms| *ms > 0)
    }

    /// The message's time label in the device's local time from the relay's `createdAt` (ms since the epoch);
    /// the relay's own `timestampISO` is "HH:MM" in UTC and is only the fallback for answers without `createdAt`.
    pub(crate) fn local_time_label(m: &Value) -> String {
        use chrono::TimeZone;
        created_at_ms(m)
            .and_then(|ms| chrono::Local.timestamp_millis_opt(ms).single())
            .map(|t| t.format("%H:%M").to_string())
            .unwrap_or_else(|| s(m, "timestampISO"))
    }

    fn i(v: &Value, k: &str) -> i64 {
        v.get(k).and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64))).unwrap_or(0)
    }

    fn b(v: &Value, k: &str) -> bool {
        v.get(k).and_then(Value::as_bool).unwrap_or(false)
    }

    /// The relay's `error` code of a failed answer (e.g. `account_required`, `banned`, `host_only`), if any.
    pub fn error_message(text: &str) -> Option<String> {
        serde_json::from_str::<Value>(text).ok().and_then(|v| os(&v, "error"))
    }

    /// Whether an error means the credential must be renewed: HTTP 401 `token_expired` or `invalid_token`.
    pub fn is_credential_error(e: &ComError) -> bool {
        matches!(e, ComError::Http { status: 401, message } if message == "token_expired" || message == "invalid_token")
    }

    /// `{ok:false}` answers.
    fn require_ok(v: &Value, what: &str) -> Result<(), ComError> {
        if v.get("ok").and_then(Value::as_bool) == Some(false) {
            return Err(ComError::Relay(os(v, "error").unwrap_or_else(|| format!("{what} was refused"))));
        }
        Ok(())
    }

    /// A room token (`POST /api/room/<slug>/token`, or a guest's `create`).
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct RoomToken {
        /// `rt1.…`, opaque: send it as `Authorization: Bearer` to this room's endpoints only.
        pub token: String,
        /// ms since the epoch (12 hours after issue).
        pub expires_at: i64,
        /// The member id it stands for: the account `sub`, or `g:<id>` for a guest. Empty when the relay did not say
        /// (a guest organiser's `create`).
        pub principal: String,
        pub is_host: bool,
    }

    impl RoomToken {
        /// Still usable for at least `margin_ms`.
        pub fn valid_for(&self, now_ms: i64, margin_ms: i64) -> bool {
            !self.token.is_empty() && self.expires_at - now_ms > margin_ms
        }
    }

    pub fn parse_room_token(text: &str) -> Result<RoomToken, ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "the room token")?;
        let token = s(&v, "token");
        if !is_room_token(&token) {
            return Err(ComError::Json("the relay answered without a room token".into()));
        }
        Ok(RoomToken { token, expires_at: i(&v, "expiresAt"), principal: s(&v, "principal"), is_host: b(&v, "isHost") })
    }

    /// The answer to [`create_room`].
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CreatedRoom {
        pub is_host: bool,
        pub waiting_room: bool,
        /// A room token for the organiser when `create` was sent without a credential.
        pub room_token: Option<RoomToken>,
    }

    pub fn parse_create_room(text: &str) -> Result<CreatedRoom, ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "the room")?;
        let is_host = b(&v, "isHost");
        let room_token = os(&v, "roomToken").filter(|t| is_room_token(t)).map(|token| RoomToken {
            token,
            expires_at: i(&v, "expiresAt"),
            principal: String::new(),
            is_host,
        });
        Ok(CreatedRoom { is_host, waiting_room: b(&v, "waitingRoom"), room_token })
    }

    /// Relayed messages of a poll answer (Swift `parseMessages`): entries without id or sender are skipped. System
    /// notes (`isSystem`, sender `COM42`) carry the relay's English text in `body`.
    pub fn parse_messages(raw: &Value, room_id: &str) -> Vec<ChatMessage> {
        raw.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|m| {
                        let id = m.get("id")?.as_str()?.to_string();
                        let sender = m.get("sender")?.as_str()?.to_string();
                        let reactions = m
                            .get("reactions")
                            .and_then(|r| {
                                serde_json::from_value::<std::collections::BTreeMap<String, Vec<String>>>(r.clone())
                                    .ok()
                            })
                            .unwrap_or_default();
                        Some(ChatMessage {
                            id,
                            room_id: room_id.to_string(),
                            sender,
                            sender_id: os(m, "senderId").filter(|x| !x.is_empty()),
                            body: s(m, "body"),
                            timestamp_iso: local_time_label(m),
                            created_at_ms: created_at_ms(m),
                            is_system: b(m, "isSystem"),
                            reply_to_id: os(m, "replyToId"),
                            reply_preview: os(m, "replyPreview"),
                            attachment_name: os(m, "attachmentName"),
                            file_id: os(m, "fileId"),
                            file_size: m
                                .get("fileSize")
                                .and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64))),
                            local_file_path: None,
                            delivery_status: Some(
                                m.get("deliveryStatus")
                                    .and_then(Value::as_str)
                                    .and_then(DeliveryStatus::parse)
                                    .unwrap_or(DeliveryStatus::Sent),
                            ),
                            reactions: crate::model::reactions_from_map(reactions),
                            deleted: false,
                            received_at_ms: 0,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A chat poll answer.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct PollResult {
        pub active_call_peers: i64,
        pub messages: Vec<ChatMessage>,
        pub receipts: Vec<Receipt>,
        /// The call in this room ended (everyone left).
        pub closed: bool,
        /// The caller is the room's host (organiser).
        pub is_host: bool,
    }

    pub fn parse_poll(text: &str, room_id: &str) -> Result<PollResult, ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "the poll")?;
        let mut receipts: Vec<Receipt> = v
            .get("receipts")
            .and_then(Value::as_object)
            .map(|o| {
                o.iter()
                    .filter_map(|(k, st)| {
                        Some(Receipt { message_id: k.clone(), status: DeliveryStatus::parse(st.as_str()?)? })
                    })
                    .collect()
            })
            .unwrap_or_default();
        receipts.sort_by(|a, b| a.message_id.cmp(&b.message_id));
        Ok(PollResult {
            active_call_peers: i(&v, "activeCallPeers"),
            messages: parse_messages(v.get("messages").unwrap_or(&Value::Null), room_id),
            receipts,
            closed: b(&v, "closed"),
            is_host: b(&v, "isHost"),
        })
    }

    /// The message id the relay stored (`{ok, message:{id}}`).
    pub fn parse_send(text: &str) -> Result<String, ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "the message")?;
        Ok(v.get("message").map(|m| s(m, "id")).unwrap_or_default())
    }

    /// The relay's file id and size of an upload.
    pub fn parse_upload(text: &str) -> Result<(String, i64), ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "the file")?;
        Ok((s(&v, "fileId"), i(&v, "sizeBytes")))
    }

    /// A downloaded relay file.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct RelayFile {
        pub file_id: String,
        pub file_name: String,
        pub mime_type: String,
        pub data: Vec<u8>,
    }

    pub fn parse_download(text: &str) -> Result<RelayFile, ComError> {
        let v = parse_json(text)?;
        if !b(&v, "ok") {
            return Err(ComError::Relay(
                os(&v, "error").unwrap_or_else(|| "the file is no longer on the relay".into()),
            ));
        }
        let data =
            base64_decode(&s(&v, "dataBase64")).ok_or_else(|| ComError::Json("file data is not base64".into()))?;
        Ok(RelayFile { file_id: s(&v, "fileId"), file_name: s(&v, "fileName"), mime_type: s(&v, "mimeType"), data })
    }

    /// The answer to [`ack`]: `(status, purged_count)`.
    pub fn parse_ack(text: &str) -> Result<(String, i64), ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "the receipt")?;
        Ok((s(&v, "status"), i(&v, "purgedCount")))
    }

    /// The new reactions of a `react` answer (`{ok, reactions}`).
    pub fn parse_react(text: &str) -> Result<Vec<crate::model::Reaction>, ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "the reaction")?;
        let map = v
            .get("reactions")
            .and_then(|r| serde_json::from_value::<std::collections::BTreeMap<String, Vec<String>>>(r.clone()).ok())
            .unwrap_or_default();
        Ok(crate::model::reactions_from_map(map))
    }

    /// A member of a room ([`members`]).
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct RoomMember {
        /// The account `sub`, or `g:<id>` for a guest: the target of [`room_host_action`].
        pub id: String,
        /// `user` (an account) or `guest`.
        pub kind: String,
        pub name: String,
        pub is_host: bool,
    }

    /// A banned person (shown to the host only).
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct RoomBan {
        pub id: String,
        pub name: String,
        /// ms since the epoch.
        pub at: i64,
    }

    /// The answer to [`members`].
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct RoomMembers {
        /// The caller is the room's host.
        pub is_host: bool,
        /// The host's member id (None while nobody organises the room, and in private rooms).
        pub host_id: Option<String>,
        pub members: Vec<RoomMember>,
        /// Empty for everyone but the host.
        pub bans: Vec<RoomBan>,
    }

    pub fn parse_members(text: &str) -> Result<RoomMembers, ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "the member list")?;
        let list = |k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
        Ok(RoomMembers {
            is_host: b(&v, "isHost"),
            host_id: os(&v, "hostId").filter(|h| !h.is_empty()),
            members: list("members")
                .iter()
                .map(|m| RoomMember { id: s(m, "id"), kind: s(m, "kind"), name: s(m, "name"), is_host: b(m, "isHost") })
                .filter(|m| !m.id.is_empty())
                .collect(),
            bans: list("bans")
                .iter()
                .map(|m| RoomBan { id: s(m, "id"), name: s(m, "name"), at: i(m, "at") })
                .filter(|m| !m.id.is_empty())
                .collect(),
        })
    }

    /// The answer to [`room_host_action`].
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct RoomHostResult {
        /// The member removed or banned (empty for `unban`).
        pub member_id: String,
        /// After a ban: whether the waiting room is on now.
        pub waiting_room: Option<bool>,
    }

    pub fn parse_room_host_action(text: &str) -> Result<RoomHostResult, ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "the host action")?;
        let member_id = os(&v, "removed").or_else(|| os(&v, "banned")).unwrap_or_default();
        Ok(RoomHostResult { member_id, waiting_room: v.get("waitingRoom").and_then(Value::as_bool) })
    }

    /// Presence of each requested user, sorted by id (`last_seen` is no longer reported: 0).
    pub fn parse_presence(text: &str) -> Result<Vec<Presence>, ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "presence")?;
        let mut out: Vec<Presence> = v
            .get("presence")
            .and_then(Value::as_object)
            .map(|o| {
                o.iter()
                    .map(|(uid, info)| Presence {
                        user_id: uid.clone(),
                        online: b(info, "online"),
                        last_seen: i(info, "lastSeen"),
                        in_call: b(info, "inCall"),
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.sort_by(|a, b| a.user_id.cmp(&b.user_id));
        Ok(out)
    }

    /// The account's directory entry after [`sync_identity`].
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct RelayUser {
        pub user_id: String,
        pub dncc_id: String,
        pub display_name: String,
    }

    pub fn parse_sync_identity(text: &str) -> Result<RelayUser, ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "the directory entry")?;
        let u = v.get("user").cloned().unwrap_or(Value::Null);
        Ok(RelayUser { user_id: s(&u, "userId"), dncc_id: s(&u, "dnccId"), display_name: s(&u, "displayName") })
    }

    /// `registered` of a heartbeat answer: false until [`sync_identity`] created the directory entry.
    pub fn parse_heartbeat(text: &str) -> Result<bool, ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "the heartbeat")?;
        Ok(b(&v, "registered"))
    }

    /// `removed` of an unlink answer.
    pub fn parse_unlink(text: &str) -> Result<bool, ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "unlinking")?;
        Ok(b(&v, "removed"))
    }

    /// An account found by its Dannie ID.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct DirectoryMatch {
        pub user_id: String,
        pub dncc_id: String,
        pub display_name: String,
        pub online: bool,
    }

    /// The (at most one) account of a lookup answer.
    pub fn parse_lookup(text: &str) -> Result<Option<DirectoryMatch>, ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "the lookup")?;
        Ok(v.get("matches").and_then(Value::as_array).and_then(|a| a.first()).map(|m| DirectoryMatch {
            user_id: s(m, "userId"),
            dncc_id: s(m, "dnccId"),
            display_name: s(m, "displayName"),
            online: b(m, "online"),
        }))
    }

    pub fn parse_call_invite(text: &str) -> Result<CallInviteResult, ComError> {
        let v = parse_json(text)?;
        if !b(&v, "ok") {
            return Err(ComError::Relay(os(&v, "error").unwrap_or_else(|| "the call could not be placed".into())));
        }
        Ok(CallInviteResult {
            call_id: s(&v, "callId"),
            target_online: b(&v, "targetOnline"),
            target_busy: b(&v, "targetBusy"),
        })
    }

    pub fn parse_events(text: &str) -> Result<Vec<CallEvent>, ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "call events")?;
        Ok(v.get("events")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|e| {
                        let raw = s(e, "type");
                        CallEvent {
                            id: s(e, "id"),
                            event_type: CallEventType::from_relay(&raw),
                            raw_type: raw,
                            from_user_id: s(e, "fromUserId"),
                            from_name: s(e, "fromName"),
                            to_user_id: s(e, "toUserId"),
                            room_slug: s(e, "roomSlug"),
                            audio_only: b(e, "audioOnly"),
                            quick_text: s(e, "quickText"),
                            created_at: i(e, "createdAt"),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn summary_from(slug: &str, v: &Value) -> RoomSummary {
        let last = v.get("lastMessage").filter(|l| l.is_object());
        RoomSummary {
            slug: slug.to_string(),
            active_call_peers: i(v, "activeCallPeers"),
            message_count: i(v, "messageCount"),
            last_sender: last.and_then(|l| os(l, "sender")),
            last_body: last.and_then(|l| os(l, "body")),
            last_time: last.and_then(|l| os(l, "timestampISO")),
        }
    }

    pub fn parse_room_summary(text: &str, slug: &str) -> Result<RoomSummary, ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "the room summary")?;
        Ok(summary_from(slug, &v))
    }

    pub fn parse_room_summaries(text: &str) -> Result<Vec<RoomSummary>, ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "room summaries")?;
        let mut out: Vec<RoomSummary> = v
            .get("summaries")
            .and_then(Value::as_object)
            .map(|o| o.iter().map(|(k, sv)| summary_from(k, sv)).collect())
            .unwrap_or_default();
        out.sort_by(|a, b| a.slug.cmp(&b.slug));
        Ok(out)
    }

    /// The answer to [`moderate`]: `Ok` for `{ok:true}`, [`ComError::Relay`] with the relay's code otherwise.
    pub fn parse_moderate(text: &str) -> Result<(), ComError> {
        let v = parse_json(text)?;
        require_ok(&v, "the host action")?;
        if v.get("ok").and_then(Value::as_bool) != Some(true) {
            return Err(ComError::Relay(os(&v, "error").unwrap_or_else(|| "the host action was refused".into())));
        }
        Ok(())
    }

    /// Whether a `{ok}` answer reports success.
    pub fn parse_ok(text: &str) -> Result<bool, ComError> {
        Ok(parse_json(text)?.get("ok").and_then(Value::as_bool).unwrap_or(false))
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn message_time_is_local_from_created_at() {
            use chrono::TimeZone;
            let ms = 1_766_224_260_000_i64; // 2025-12-20 09:51 UTC
            let want = chrono::Local.timestamp_millis_opt(ms).single().unwrap().format("%H:%M").to_string();
            let raw: serde_json::Value = serde_json::from_str(&format!(
                r#"[{{"id":"m1","sender":"Ann","body":"hi","timestampISO":"09:51","createdAt":{ms}}},
                    {{"id":"m2","sender":"Bob","body":"old","timestampISO":"07:00"}}]"#
            ))
            .unwrap();
            let got = super::parse_messages(&raw, "r");
            assert_eq!(got[0].timestamp_iso, want);
            assert_eq!(got[0].created_at_ms, Some(ms));
            assert_eq!(got[1].created_at_ms, None);
            assert_eq!(got[1].timestamp_iso, "07:00", "no createdAt: the relay's label stays");
        }

        use super::*;

        fn body(r: &RelayRequest) -> Value {
            serde_json::from_str(r.body.as_ref().unwrap()).unwrap()
        }

        #[test]
        fn request_shapes_match_the_relay() {
            let r = send(
                "team",
                &OutgoingMessage { id: "m1".into(), sender: "A".into(), body: "hi".into(), ..Default::default() },
            );
            assert_eq!((r.method.as_str(), r.path.as_str()), ("POST", "/api/room/team/send"));
            assert_eq!(
                body(&r),
                json!({"id":"m1","sender":"A","body":"hi"}),
                "no userId: the sender is the credential"
            );
            assert_eq!(poll("a b").path, "/api/room/a%20b/poll?chatOnly=1");
            assert_eq!(events(None).path, "/api/users/events");
            assert_eq!(events(Some("r 1")).path, "/api/users/events?inCall=r%201");
            assert_eq!(download_file("r", "f1").url("https://x.test/"), "https://x.test/api/room/r/file/f1");
            assert_eq!(body(&presence(&["b".into(), "".into(), "a".into(), "b".into()])), json!({"userIds":["a","b"]}));
            let cr = body(&call_respond("c", CallResponse::Decline, Some("later")));
            assert_eq!(cr, json!({"callId":"c","action":"decline","quickText":"later"}));
            assert_eq!(
                body(&call_invite("u2", "r", false, "Ann")),
                json!({"toUserId":"u2","roomSlug":"r","audioOnly":false,"fromName":"Ann"})
            );
            assert_eq!(body(&in_call(None)), json!({"roomSlug":""}));
            assert_eq!(body(&heartbeat()), json!({}));
            assert_eq!(body(&sync_identity("Anna")), json!({"displayName":"Anna"}));
            assert_eq!(
                body(&ack("r", &["m1".into()], DeliveryStatus::Read)),
                json!({"messageIds":["m1"],"status":"read"})
            );
            assert_eq!(body(&react("r", "m1", "👍")), json!({"messageId":"m1","emoji":"👍"}));
            assert_eq!(
                body(&create_room("r", "hk", "Anna", true)),
                json!({"hostKey":"hk","hostName":"Anna","name":"Anna","waitingRoom":true})
            );
            assert_eq!(
                body(&room_token("r", "Anna", Some("hk"), Some("rt1.x.y"))),
                json!({"name":"Anna","hostKey":"hk","roomToken":"rt1.x.y"})
            );
            assert_eq!(body(&room_token("r", "", None, Some("not-a-room-token"))), json!({}));
            let ban = room_host_action("r", RoomHostAction::Ban, "g:abc");
            assert_eq!((ban.path.as_str(), body(&ban)), ("/api/room/r/ban", json!({"target":"g:abc"})));
            assert_eq!(
                body(&room_host_action_by_peer("r", RoomHostAction::Remove, "p1")),
                json!({"targetPeerId":"p1"})
            );
            assert_eq!(members("r").path, "/api/room/r/members");
            assert_eq!(lookup(" dn 4820017359 ").unwrap().path, "/api/users/lookup?q=DN-4820017359");
            for bad in ["anna@example.com", "+37061234567", "Anna", "DN-123", "4820017359"] {
                assert!(matches!(lookup(bad), Err(ComError::InvalidInput(_))), "{bad}");
            }
            assert!(matches!(
                upload_file("r", "f", "n", "x", &vec![0u8; RELAY_FILE_LIMIT + 1]),
                Err(ComError::FileTooLarge { .. })
            ));
            // Every request body is free of contact data and caller ids.
            for r in
                [sync_identity("A"), heartbeat(), in_call(Some("r")), call_respond("c", CallResponse::Accept, None)]
            {
                let b = r.body.unwrap();
                for k in ["userId", "fromUserId", "actorId", "email", "phone", "hash"] {
                    assert!(!b.contains(k), "{k} in {b}");
                }
            }
        }

        #[test]
        fn credentials_per_endpoint() {
            assert_eq!(request_auth("/api/users/lookup?q=x"), RequestAuth::Account);
            assert_eq!(request_auth("/api/rooms/summaries"), RequestAuth::Account);
            assert_eq!(request_auth("/api/room/team/token"), RequestAuth::None);
            assert_eq!(request_auth("/api/room/a%20b/poll?chatOnly=1"), RequestAuth::Room("a b".into()));
            assert_eq!(request_auth("/api/health"), RequestAuth::None);
            assert!(is_room_token("rt1.a.b") && !is_room_token("eyJ.x.y"));
            assert_eq!(normalize_dncc_id("dn4820017359").as_deref(), Some("DN-4820017359"));
        }

        #[test]
        fn parses_relay_answers() {
            let poll = r#"{"ok":true,"status":"chat","activeCallPeers":2,"closed":false,"isHost":true,"receipts":{"m1":"read","m2":"bogus"},
                "messages":[{"id":"m1","sender":"A","senderId":"u-a","senderKind":"user","body":"x","timestampISO":"10:00","isSystem":false,"reactions":{"👍":["B"]},"fileSize":5.0},
                {"sender":"no id"},{"id":"s1","sender":"COM42","code":"left","names":["Max"],"body":"Max left the call","timestampISO":"10:01","isSystem":true}]}"#;
            let p = parse_poll(poll, "room-x").unwrap();
            assert_eq!((p.active_call_peers, p.is_host), (2, true));
            assert_eq!(p.messages.len(), 2);
            assert_eq!(p.messages[0].file_size, Some(5));
            assert_eq!(p.messages[0].reactions[0].actors, vec!["B".to_string()]);
            assert_eq!(p.receipts, vec![Receipt { message_id: "m1".into(), status: DeliveryStatus::Read }]);
            let ev = parse_events(r#"{"ok":true,"events":[{"id":"c1","type":"call_ring","fromUserId":"u1","fromName":"Ann","toUserId":"u2","roomSlug":"r","audioOnly":false,"createdAt":5}]}"#).unwrap();
            assert_eq!(
                (ev[0].event_type, ev[0].audio_only, ev[0].from_name.as_str()),
                (CallEventType::Ring, false, "Ann")
            );
            assert!(
                matches!(parse_download(r#"{"ok":false,"error":"not_found"}"#), Err(ComError::Relay(e)) if e == "not_found")
            );
            assert!(matches!(parse_poll("<html>", "r"), Err(ComError::Json(_))));
            let sums = parse_room_summaries(r#"{"ok":true,"summaries":{"b":{"activeCallPeers":0,"messageCount":0,"lastMessage":null},"a":{"activeCallPeers":1,"messageCount":3,"lastMessage":{"sender":"S","body":"B","timestampISO":"T"}}}}"#).unwrap();
            assert_eq!(sums[0].slug, "a");
            assert_eq!(sums[0].last_body.as_deref(), Some("B"));
            assert_eq!(sums[1].last_sender, None);
            let t = parse_room_token(
                r#"{"ok":true,"token":"rt1.p.s","expiresAt":43200000,"principal":"g:abc","isHost":false}"#,
            )
            .unwrap();
            assert_eq!(
                (t.principal.as_str(), t.expires_at, t.valid_for(0, ROOM_TOKEN_RENEW_MS)),
                ("g:abc", 43_200_000, true)
            );
            assert!(!t.valid_for(43_200_000 - 1000, ROOM_TOKEN_RENEW_MS));
            assert!(
                matches!(parse_room_token(r#"{"ok":false,"error":"banned"}"#), Err(ComError::Relay(e)) if e == "banned")
            );
            let c = parse_create_room(
                r#"{"ok":true,"isHost":true,"waitingRoom":true,"roomToken":"rt1.a.b","expiresAt":9}"#,
            )
            .unwrap();
            assert!(c.is_host && c.room_token.as_ref().is_some_and(|t| t.token == "rt1.a.b" && t.is_host));
            assert_eq!(parse_create_room(r#"{"ok":true,"isHost":false,"waitingRoom":true}"#).unwrap().room_token, None);
            let m = parse_members(r#"{"ok":true,"isHost":true,"hostId":"sub-a","members":[{"id":"sub-a","kind":"user","name":"Anna","isHost":true},{"id":"g:x","kind":"guest","name":"Max","isHost":false}],"bans":[{"id":"g:y","name":"Bot","at":7}]}"#).unwrap();
            assert_eq!((m.host_id.as_deref(), m.members.len(), m.bans[0].at), (Some("sub-a"), 2, 7));
            assert_eq!(
                parse_room_host_action(r#"{"ok":true,"banned":"g:x","waitingRoom":true}"#).unwrap(),
                RoomHostResult { member_id: "g:x".into(), waiting_room: Some(true) }
            );
            assert_eq!(parse_lookup(r#"{"ok":true,"matches":[]}"#).unwrap(), None);
            assert_eq!(
                parse_lookup(
                    r#"{"ok":true,"matches":[{"userId":"s","dnccId":"DN-1","displayName":"A","online":true}]}"#
                )
                .unwrap()
                .unwrap()
                .user_id,
                "s"
            );
            assert!(parse_heartbeat(r#"{"ok":true,"registered":true}"#).unwrap());
            assert_eq!(
                parse_sync_identity(r#"{"ok":true,"user":{"userId":"s","dnccId":"DN-1","displayName":"A"}}"#)
                    .unwrap()
                    .dncc_id,
                "DN-1"
            );
            assert!(is_credential_error(&ComError::Http { status: 401, message: "token_expired".into() }));
            assert!(!is_credential_error(&ComError::Http { status: 401, message: "account_required".into() }));
        }
    }
}

#[cfg(feature = "net")]
pub use client::{CallPageCredentials, RelayClient, SyncOutcome};

#[cfg(feature = "net")]
pub(crate) mod client {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, MutexGuard};
    use std::time::Duration;

    use super::api::{self, OutgoingMessage, RelayRequest, RequestAuth, RoomHostAction, RoomToken};
    use crate::model::{
        CallEvent, CallInviteResult, CallResponse, ChatMessage, DeliveryStatus, Presence, Reaction, Room, RoomKind,
        RoomSummary,
    };
    use crate::store::{is_from_other, ComStore};
    use crate::ComError;

    /// What one `sync_room` did.
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct SyncOutcome {
        /// People in the room's call right now.
        pub active_call_peers: i64,
        pub closed: bool,
        pub new_message_ids: Vec<String>,
        pub updated_message_ids: Vec<String>,
        /// Messages from others acknowledged as read (the relay deletes them once every recipient has them).
        pub acked_message_ids: Vec<String>,
        /// (message id, local path) of files downloaded into `Files`.
        pub downloaded: Vec<(String, String)>,
        /// Files that could not be downloaded (message id, error), retried on the next sync.
        pub download_errors: Vec<(String, String)>,
    }

    /// What the relay's call page needs to act as this device in a room, passed in the URL fragment
    /// (`links::call_page_url`): never the account access token.
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct CallPageCredentials {
        /// The organiser's host key (`#hk=`), for rooms this device organises.
        pub host_key: Option<String>,
        /// A room token for this room (`#rt=`): the account's when signed in, else this device's guest identity.
        pub room_token: Option<String>,
    }

    /// Room credentials shared by every clone of a client: host keys of rooms this device organises and the room
    /// tokens issued to it (keyed by slug and whether they stand for the signed-in account).
    #[derive(Default)]
    struct Rooms {
        name: String,
        host_keys: HashMap<String, String>,
        tokens: HashMap<(String, bool), RoomToken>,
    }

    /// HTTPS client of the relay. Cheap to clone (clones share host keys and room tokens); safe to share between
    /// threads. With an access token (`set_access_token`) it acts as the signed-in account everywhere; without one it
    /// gets a room token per room, as a guest or, with the room's host key, as its organiser.
    #[derive(Clone)]
    pub struct RelayClient {
        base_url: String,
        bearer: Option<String>,
        rooms: Arc<Mutex<Rooms>>,
        /// Held while a room token is fetched, so concurrent requests of one device share one identity.
        fetching: Arc<Mutex<()>>,
        agent: ureq::Agent,
        file_agent: ureq::Agent,
    }

    impl std::fmt::Debug for RelayClient {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("RelayClient")
                .field("base_url", &self.base_url)
                .field("signed_in", &self.bearer.is_some())
                .finish()
        }
    }

    /// rustls with *ring*: builds for Windows (mingw), Linux and Android with only a C compiler. rustls marks it
    /// deprecated because it has no post-quantum key exchange (X25519/P-256 only); aws-lc-rs would add that at the
    /// cost of CMake/NASM toolchains per target.
    #[allow(deprecated)]
    fn crypto_provider() -> std::sync::Arc<rustls::crypto::CryptoProvider> {
        std::sync::Arc::new(rustls::crypto::ring::default_provider())
    }

    pub(crate) fn agent(timeout: Duration) -> ureq::Agent {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .timeout_connect(Some(Duration::from_secs(10).min(timeout)))
            .http_status_as_error(false)
            .user_agent("COM42/1.0")
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .provider(ureq::tls::TlsProvider::Rustls)
                    .unversioned_rustls_crypto_provider(crypto_provider())
                    .build(),
            )
            .build();
        ureq::Agent::new_with_config(config)
    }

    /// Reads a response as text, mapping transport failures and HTTP errors (with the relay's `error` code).
    pub(crate) fn finish(
        result: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
        limit: u64,
    ) -> Result<String, ComError> {
        let mut resp = result.map_err(map_err)?;
        let status = resp.status().as_u16();
        let text = resp.body_mut().with_config().limit(limit).read_to_string().map_err(map_err)?;
        if status >= 300 {
            let message = api::error_message(&text).unwrap_or_else(|| text.chars().take(200).collect());
            return Err(ComError::Http { status: status as i64, message });
        }
        Ok(text)
    }

    pub(crate) fn map_err(e: ureq::Error) -> ComError {
        match e {
            ureq::Error::Timeout(_) => ComError::Timeout,
            ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::TimedOut => ComError::Timeout,
            other => ComError::Network(other.to_string()),
        }
    }

    impl RelayClient {
        /// A client for `base_url` (e.g. `https://com.off42.cc`) with 20 s timeouts (120 s for files), as iOS.
        pub fn new(base_url: &str) -> RelayClient {
            RelayClient::with_timeouts(base_url, Duration::from_secs(20), Duration::from_secs(120))
        }

        pub fn with_timeouts(base_url: &str, timeout: Duration, file_timeout: Duration) -> RelayClient {
            RelayClient {
                base_url: base_url.trim_end_matches('/').to_string(),
                bearer: None,
                rooms: Arc::new(Mutex::new(Rooms::default())),
                fetching: Arc::new(Mutex::new(())),
                agent: agent(timeout),
                file_agent: agent(file_timeout),
            }
        }

        pub fn base_url(&self) -> &str {
            &self.base_url
        }

        fn rooms(&self) -> MutexGuard<'_, Rooms> {
            self.rooms.lock().unwrap_or_else(|e| e.into_inner())
        }

        /// The login.dannie.cc access token sent as `Authorization: Bearer` (None when signed out). Room tokens kept
        /// for the account stay valid across token refreshes; call [`RelayClient::forget_room_tokens`] on sign-out.
        pub fn set_access_token(&mut self, token: Option<String>) {
            self.bearer = token.filter(|t| !t.is_empty() && !api::is_room_token(t));
        }

        pub fn is_signed_in(&self) -> bool {
            self.bearer.is_some()
        }

        /// The name other people see for this device's guest identity (room tokens without an account).
        pub fn set_display_name(&self, name: &str) {
            self.rooms().name = name.trim().to_string();
        }

        /// The host key of a room this device organises (`Room::host_token`); `None` forgets it.
        pub fn set_host_key(&self, slug: &str, host_key: Option<&str>) {
            let mut r = self.rooms();
            match host_key.filter(|k| !k.is_empty()) {
                Some(k) => {
                    r.host_keys.insert(slug.to_string(), k.to_string());
                }
                None => {
                    r.host_keys.remove(slug);
                }
            }
        }

        /// Remembers a store room's host key and the store's display name before talking about it.
        pub fn remember_room(&self, room: &Room, display_name: &str) {
            if let Some(k) = room.host_token.as_deref().filter(|k| !k.is_empty()) {
                self.set_host_key(&room.slug, Some(k));
            }
            if !display_name.trim().is_empty() {
                self.set_display_name(display_name);
            }
        }

        /// Drops every room token (sign-out, sign-in as someone else). Host keys are kept: they belong to the rooms.
        pub fn forget_room_tokens(&self) {
            self.rooms().tokens.clear();
        }

        /// The room token this client holds for `slug` in its current mode (account or guest), if any.
        pub fn cached_room_token(&self, slug: &str) -> Option<RoomToken> {
            self.rooms().tokens.get(&(slug.to_string(), self.bearer.is_some())).cloned()
        }

        /// A room token for `slug`: the cached one while it has more than an hour left, else a new one from
        /// `POST /api/room/<slug>/token` (for the account when signed in; otherwise the previous token, the host key
        /// or a new guest identity).
        pub fn room_token(&self, slug: &str) -> Result<RoomToken, ComError> {
            let key = (slug.to_string(), self.bearer.is_some());
            let _one_at_a_time = self.fetching.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(t) = self.rooms().tokens.get(&key) {
                if t.valid_for(crate::now_ms(), api::ROOM_TOKEN_RENEW_MS) && !t.principal.is_empty() {
                    return Ok(t.clone());
                }
            }
            self.fetch_room_token(slug)
        }

        /// Asks the relay for a new room token for `slug` now (a guest keeps its identity while its token is valid).
        pub fn renew_room_token(&self, slug: &str) -> Result<RoomToken, ComError> {
            let _one_at_a_time = self.fetching.lock().unwrap_or_else(|e| e.into_inner());
            self.fetch_room_token(slug)
        }

        fn fetch_room_token(&self, slug: &str) -> Result<RoomToken, ComError> {
            let account = self.bearer.is_some();
            let key = (slug.to_string(), account);
            let (name, host_key, previous) = {
                let r = self.rooms();
                let previous = r.tokens.get(&key).filter(|t| t.valid_for(crate::now_ms(), 0)).map(|t| t.token.clone());
                (r.name.clone(), r.host_keys.get(slug).cloned(), previous)
            };
            let req =
                api::room_token(slug, &name, host_key.as_deref(), if account { None } else { previous.as_deref() });
            let token = api::parse_room_token(&self.send(&self.agent, &req, self.bearer.as_deref(), 1 << 20)?)?;
            self.rooms().tokens.insert(key, token.clone());
            Ok(token)
        }

        /// What the call page needs (`#hk=…&rt=…`) to be this device in `slug`: the room's host key if this device
        /// organises it, and a room token (the account's when signed in). Never the account access token.
        pub fn call_page_credentials(&self, slug: &str) -> Result<CallPageCredentials, ComError> {
            let host_key = self.rooms().host_keys.get(slug).cloned();
            let token = self.room_token(slug)?;
            Ok(CallPageCredentials { host_key, room_token: Some(token.token) })
        }

        /// Sends one request with the credential its endpoint needs ([`api::RequestAuth`]): the access token for
        /// account endpoints (else [`ComError::NotSignedIn`]); for rooms the access token, or a room token fetched
        /// and renewed as needed (once more after a 401 `token_expired`/`invalid_token`).
        pub fn execute(&self, req: &RelayRequest) -> Result<String, ComError> {
            self.run(&self.agent, req, 1 << 20)
        }

        /// Sends one request with exactly this Bearer (or none): no credential handling.
        pub fn execute_as(&self, req: &RelayRequest, bearer: Option<&str>) -> Result<String, ComError> {
            self.send(&self.agent, req, bearer, 1 << 20)
        }

        fn run(&self, agent: &ureq::Agent, req: &RelayRequest, limit: u64) -> Result<String, ComError> {
            match req.auth() {
                RequestAuth::None => self.send(agent, req, self.bearer.as_deref(), limit),
                RequestAuth::Account => match &self.bearer {
                    Some(b) => self.send(agent, req, Some(b), limit),
                    None => Err(ComError::NotSignedIn),
                },
                RequestAuth::Room(slug) => {
                    if let Some(b) = &self.bearer {
                        return self.send(agent, req, Some(b), limit);
                    }
                    let token = self.room_token(&slug)?;
                    match self.send(agent, req, Some(&token.token), limit) {
                        Err(e) if api::is_credential_error(&e) => {
                            let fresh = self.renew_room_token(&slug)?;
                            self.send(agent, req, Some(&fresh.token), limit)
                        }
                        other => other,
                    }
                }
            }
        }

        fn send(
            &self,
            agent: &ureq::Agent,
            req: &RelayRequest,
            bearer: Option<&str>,
            limit: u64,
        ) -> Result<String, ComError> {
            let url = req.url(&self.base_url);
            let auth = bearer.map(|t| format!("Bearer {t}"));
            let result = if req.method == "GET" {
                let mut r = agent.get(&url);
                if let Some(a) = &auth {
                    r = r.header("Authorization", a);
                }
                r.call()
            } else {
                let mut r = agent.post(&url).header("Content-Type", "application/json");
                if let Some(a) = &auth {
                    r = r.header("Authorization", a);
                }
                r.send(req.body.clone().unwrap_or_default().into_bytes())
            };
            finish(result, limit)
        }

        // MARK: Directory, presence and calls (signed in)

        /// Marks the account online. `Ok(false)`: the directory has no entry yet (call `sync_identity`).
        pub fn heartbeat(&self) -> Result<bool, ComError> {
            api::parse_heartbeat(&self.execute(&api::heartbeat())?)
        }

        /// Creates/refreshes the account's directory entry from its token (`sub`, `dncc_id`, name).
        pub fn sync_identity(&self, display_name: &str) -> Result<api::RelayUser, ComError> {
            api::parse_sync_identity(&self.execute(&api::sync_identity(display_name))?)
        }

        /// Deletes the account's directory entry (before signing out). Returns whether there was one.
        pub fn unlink_identity(&self) -> Result<bool, ComError> {
            api::parse_unlink(&self.execute(&api::unlink_identity())?)
        }

        /// Finds an account by its exact Dannie ID.
        pub fn lookup(&self, dncc_id: &str) -> Result<Option<api::DirectoryMatch>, ComError> {
            api::parse_lookup(&self.execute(&api::lookup(dncc_id)?)?)
        }

        pub fn presence(&self, user_ids: &[String]) -> Result<Vec<Presence>, ComError> {
            if user_ids.iter().all(|u| u.is_empty()) {
                return Ok(Vec::new());
            }
            api::parse_presence(&self.execute(&api::presence(user_ids))?)
        }

        pub fn set_in_call(&self, room_slug: Option<&str>) -> Result<(), ComError> {
            self.execute(&api::in_call(room_slug)).map(|_| ())
        }

        /// Rings `to_user_id` (an account `sub`) to `room_slug`.
        pub fn call_invite(
            &self,
            to_user_id: &str,
            room_slug: &str,
            audio_only: bool,
            from_name: &str,
        ) -> Result<CallInviteResult, ComError> {
            api::parse_call_invite(&self.execute(&api::call_invite(to_user_id, room_slug, audio_only, from_name))?)
        }

        pub fn call_respond(
            &self,
            call_id: &str,
            action: CallResponse,
            quick_text: Option<&str>,
        ) -> Result<(), ComError> {
            self.execute(&api::call_respond(call_id, action, quick_text)).map(|_| ())
        }

        /// Pending call events (incoming rings, answers to this account's calls). Poll every 2–3 s while signed in.
        pub fn events(&self, in_call_room: Option<&str>) -> Result<Vec<CallEvent>, ComError> {
            api::parse_events(&self.execute(&api::events(in_call_room))?)
        }

        pub fn room_summaries(&self, slugs: &[String]) -> Result<Vec<RoomSummary>, ComError> {
            api::parse_room_summaries(&self.execute(&api::room_summaries(slugs))?)
        }

        // MARK: Rooms

        /// Registers a room this device organises (keeping its host key for later room tokens). Without an account
        /// the relay answers with a room token for the organiser, which is kept.
        pub fn create_room(
            &self,
            slug: &str,
            host_key: &str,
            host_name: &str,
            waiting_room: bool,
        ) -> Result<api::CreatedRoom, ComError> {
            self.set_host_key(slug, Some(host_key));
            if !host_name.trim().is_empty() {
                self.set_display_name(host_name);
            }
            let req = api::create_room(slug, host_key, host_name, waiting_room);
            let bearer = match &self.bearer {
                Some(b) => Some(b.clone()),
                None => self.cached_room_token(slug).filter(|t| t.valid_for(crate::now_ms(), 60_000)).map(|t| t.token),
            };
            let _one_at_a_time = self.fetching.lock().unwrap_or_else(|e| e.into_inner());
            let created = api::parse_create_room(&self.send(&self.agent, &req, bearer.as_deref(), 1 << 20)?)?;
            if let Some(t) = &created.room_token {
                self.rooms().tokens.insert((slug.to_string(), false), t.clone());
            }
            Ok(created)
        }

        pub fn room_summary(&self, slug: &str) -> Result<RoomSummary, ComError> {
            api::parse_room_summary(&self.execute(&api::room_summary(slug))?, slug)
        }

        pub fn poll(&self, slug: &str, room_id: &str) -> Result<api::PollResult, ComError> {
            api::parse_poll(&self.run(&self.file_agent, &api::poll(slug), 32 << 20)?, room_id)
        }

        /// Sends a message; returns the id the relay stored.
        pub fn send_message(&self, slug: &str, m: &OutgoingMessage) -> Result<String, ComError> {
            api::parse_send(&self.execute(&api::send(slug, m))?)
        }

        /// Uploads a file (≤ 8 MiB) for a message sent next; returns the size the relay reports.
        pub fn upload_file(&self, slug: &str, file_id: &str, file_name: &str, data: &[u8]) -> Result<i64, ComError> {
            let req = api::upload_file(slug, file_id, file_name, "application/octet-stream", data)?;
            api::parse_upload(&self.run(&self.file_agent, &req, 1 << 20)?).map(|(_, size)| size)
        }

        /// A file of a message addressed to this device (or uploaded by it). A file the relay no longer has, or that
        /// is not this device's to read, is [`ComError::Relay`] `not_found`.
        pub fn download_file(&self, slug: &str, file_id: &str) -> Result<api::RelayFile, ComError> {
            let text = match self.run(&self.file_agent, &api::download_file(slug, file_id), 16 << 20) {
                Err(ComError::Http { status: 404, message }) => return Err(ComError::Relay(message)),
                other => other?,
            };
            api::parse_download(&text)
        }

        /// Acknowledges messages addressed to this device. Returns how many the relay deleted (every recipient had
        /// them).
        pub fn ack(&self, slug: &str, message_ids: &[String], status: DeliveryStatus) -> Result<i64, ComError> {
            let mut purged = 0;
            for chunk in message_ids.chunks(500) {
                purged += api::parse_ack(&self.execute(&api::ack(slug, chunk, status))?)?.1;
            }
            Ok(purged)
        }

        /// Toggles this device's reaction (the relay names it after the credential).
        pub fn react(&self, slug: &str, message_id: &str, emoji: &str) -> Result<Vec<Reaction>, ComError> {
            api::parse_react(&self.execute(&api::react(slug, message_id, emoji))?)
        }

        /// Deletes a message from the relay: only its author or the room's host may (HTTP 403 `forbidden`).
        pub fn delete_message(&self, slug: &str, message_id: &str) -> Result<(), ComError> {
            self.execute(&api::delete_message(slug, message_id)).map(|_| ())
        }

        /// The room's members, host and (for the host) bans.
        pub fn members(&self, slug: &str) -> Result<api::RoomMembers, ComError> {
            api::parse_members(&self.execute(&api::members(slug))?)
        }

        /// Host only: remove, ban or unban a member (by member id: account `sub` or `g:<id>`).
        pub fn room_host_action(
            &self,
            slug: &str,
            action: RoomHostAction,
            member_id: &str,
        ) -> Result<api::RoomHostResult, ComError> {
            api::parse_room_host_action(&self.execute(&api::room_host_action(slug, action, member_id))?)
        }

        pub fn remove_member(&self, slug: &str, member_id: &str) -> Result<api::RoomHostResult, ComError> {
            self.room_host_action(slug, RoomHostAction::Remove, member_id)
        }

        pub fn ban_member(&self, slug: &str, member_id: &str) -> Result<api::RoomHostResult, ComError> {
            self.room_host_action(slug, RoomHostAction::Ban, member_id)
        }

        pub fn unban_member(&self, slug: &str, member_id: &str) -> Result<api::RoomHostResult, ComError> {
            self.room_host_action(slug, RoomHostAction::Unban, member_id)
        }

        /// A host action on another call participant (see [`api::moderate`]); HTTP 403/404 come back as
        /// [`ComError::Http`] with the relay's code.
        pub fn moderate(
            &self,
            slug: &str,
            actor_peer_id: &str,
            target_peer_id: &str,
            action: api::ModerationAction,
        ) -> Result<(), ComError> {
            api::parse_moderate(&self.execute(&api::moderate(slug, actor_peer_id, target_peer_id, action))?)
        }

        /// Removes a participant from the current call (see [`api::kick_participant`]).
        pub fn kick_participant(&self, slug: &str, actor_peer_id: &str, target_peer_id: &str) -> Result<(), ComError> {
            self.moderate(slug, actor_peer_id, target_peer_id, api::ModerationAction::Kick)
        }

        // MARK: The store

        /// Sends a message of the store (written with `ComStore::add_message`) and marks it `sent`. Saved Messages
        /// stay on this device: nothing is sent for them.
        pub fn send_stored(&self, store: &mut ComStore, message_id: &str) -> Result<(), ComError> {
            let m: ChatMessage =
                store.message(message_id).cloned().ok_or_else(|| ComError::NotFound(message_id.to_string()))?;
            let room = store.room(&m.room_id).cloned().ok_or_else(|| ComError::NotFound(m.room_id.clone()))?;
            if room.kind != RoomKind::Saved {
                self.remember_room(&room, &store.config.display_name);
                self.send_message(&room.slug, &OutgoingMessage::from_message(&m))?;
            }
            if m.delivery_status.is_none_or(|s| s < DeliveryStatus::Sent) {
                store.set_delivery_status(message_id, DeliveryStatus::Sent)?;
            }
            Ok(())
        }

        /// Uploads the stored attachment of a message and then sends the message (Mac/iOS file sending).
        pub fn send_stored_file(&self, store: &mut ComStore, message_id: &str) -> Result<(), ComError> {
            let m = store.message(message_id).cloned().ok_or_else(|| ComError::NotFound(message_id.to_string()))?;
            let room = store.room(&m.room_id).cloned().ok_or_else(|| ComError::NotFound(m.room_id.clone()))?;
            let (Some(fid), Some(path)) = (m.file_id.as_deref(), m.local_file_path.as_deref()) else {
                return Err(ComError::InvalidInput("the message has no attachment".into()));
            };
            if room.kind != RoomKind::Saved {
                let data = std::fs::read(path).map_err(|e| ComError::io(std::path::Path::new(path), e))?;
                let name = m.attachment_name.clone().unwrap_or_else(|| "file".into());
                self.remember_room(&room, &store.config.display_name);
                self.upload_file(&room.slug, fid, &name, &data)?;
            }
            self.send_stored(store, message_id)
        }

        /// The Mac/iOS chat sync for one room: poll, merge new messages and receipts, acknowledge text messages from
        /// others as read, download their files into `Files` and acknowledge those once saved.
        pub fn sync_room(&self, store: &mut ComStore, room_id: &str) -> Result<SyncOutcome, ComError> {
            let room = store.room(room_id).cloned().ok_or_else(|| ComError::NotFound(room_id.to_string()))?;
            self.remember_room(&room, &store.config.display_name);
            let poll = self.poll(&room.slug, &room.id)?;
            let me = self.my_member_id(&room.slug, &store.config.my_user_id);
            let my_name = store.config.display_name.clone();
            let from_peer: Vec<ChatMessage> =
                poll.messages.iter().filter(|m| is_from_other(m, &me, &my_name)).cloned().collect();
            let merged = store.merge_remote(&room.id, poll.messages, &poll.receipts)?;
            let mut out = SyncOutcome {
                active_call_peers: poll.active_call_peers,
                closed: poll.closed,
                new_message_ids: merged.new_message_ids,
                updated_message_ids: merged.updated_message_ids,
                ..Default::default()
            };
            let text_ids: Vec<String> = from_peer.iter().filter(|m| !m.has_file()).map(|m| m.id.clone()).collect();
            self.ack(&room.slug, &text_ids, DeliveryStatus::Read)?;
            out.acked_message_ids.extend(text_ids);
            for fm in from_peer.iter().filter(|m| m.has_file()) {
                let fid = fm.file_id.clone().unwrap_or_default();
                let have = store
                    .message(&fm.id)
                    .and_then(|m| m.local_file_path.clone())
                    .is_some_and(|p| std::path::Path::new(&p).exists());
                if !have {
                    match self.download_file(&room.slug, &fid) {
                        Ok(file) => {
                            let name = fm.attachment_name.clone().unwrap_or_else(|| "file".into());
                            let path = store.save_downloaded_file(&file.data, &fid, &name)?;
                            store.set_local_file_path(&fm.id, &path)?;
                            out.downloaded.push((fm.id.clone(), path));
                        }
                        Err(e) => {
                            out.download_errors.push((fm.id.clone(), e.to_string()));
                            continue;
                        }
                    }
                }
                self.ack(&room.slug, std::slice::from_ref(&fm.id), DeliveryStatus::Read)?;
                out.acked_message_ids.push(fm.id.clone());
            }
            Ok(out)
        }

        /// This device's member id in a room: the account `sub` when signed in, else the guest id of its room token
        /// (empty when unknown).
        pub fn my_member_id(&self, slug: &str, my_user_id: &str) -> String {
            if self.bearer.is_some() && !my_user_id.is_empty() {
                return my_user_id.to_string();
            }
            self.cached_room_token(slug).map(|t| t.principal).unwrap_or_default()
        }
    }
}
