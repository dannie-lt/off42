//! Calls and chats (COM42 on the web) over com42-core without HTTP: join links and the call page URL, chat export
//! and import, the relay protocol as request builders and answer parsers (the browser sends each request with
//! `fetch`), the Dannie ID PKCE helpers (the browser redirects to login.dannie.cc itself; there is no loopback
//! listener in a page) and call invitations. Rooms and messages are com42-core's `comstore.json` shapes (`Room`,
//! `ChatMessage` with `timestampISO`, reactions as `{emoji: [names]}`); the browser keeps them itself.
//!
//! A relay request is `{method, path, body, auth}` JSON: `fetch(base + path, {method, body, headers: {"Content-Type":
//! "application/json", Authorization: "Bearer …"}})`, then hand the answer text to the matching `calls_parse_*`.
//!
//! Credentials (relay of 2026-12-20; `auth` of each request says which): `"account"` — `/api/users/*` and
//! `/api/rooms/summaries` take only the login.dannie.cc access token (401 `account_required` for room tokens);
//! `"room"` — `/api/room/<slug>/*` take the access token or a room token `rt1.…` of that room, which
//! `calls_relay_room_token` requests (guests, and the organiser with the host key); `"none"` — health and the room
//! token request itself (send the access token there too when signed in). The relay takes the sender, the
//! reacting person, the acknowledging recipient and the caller from the credential, never from the body: the
//! `user_id`/`actor` parameters some builders still take for API stability are ignored.

use com42_core::account::{
    self, account_contacts_url, authorize_url, code_exchange_form, decode_id_claims, delete_account_url,
    logout_form, parse_token_response, pkce_challenge, profile_from_claims, random_state, IdClaims, OidcEndpoints,
    Pkce, Profile, Tokens,
};
use com42_core::interchange::{self, CallEventDraft, ExportOptions};
use com42_core::links::{self, CallPageOptions};
use com42_core::relay::api::{self, OutgoingMessage, RelayRequest};
use com42_core::{calllog, ChatMessage, ComError, DeliveryStatus, Room};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::comm::{arg, b64, non_empty, opt, out};
use crate::Result;

fn com_err(e: ComError) -> String {
    e.to_string()
}

fn auth_name(a: api::RequestAuth) -> &'static str {
    match a {
        api::RequestAuth::None => "none",
        api::RequestAuth::Account => "account",
        api::RequestAuth::Room(_) => "room",
    }
}

fn request(r: RelayRequest) -> Result<String> {
    out(&json!({ "method": r.method, "path": r.path, "body": r.body, "auth": auth_name(r.auth()) }))
}

fn strings(json: &str, what: &str) -> Result<Vec<String>> {
    if json.trim().is_empty() {
        return Ok(Vec::new());
    }
    arg(json, what)
}

// MARK: - Links

/// A new random room slug.
pub fn calls_new_slug() -> String {
    links::new_call_slug()
}

/// A new host key for a room this device organises (kept on this device; the relay stores only its hash).
pub fn calls_new_host_token() -> String {
    links::new_host_token()
}

pub fn calls_new_file_id() -> String {
    links::new_file_id()
}

pub fn calls_new_message_id() -> String {
    links::new_message_id()
}

/// The local room id of a slug (as Mac/iOS derive it).
pub fn calls_room_id_for_slug(slug: &str) -> String {
    links::room_id_for_slug(slug)
}

/// The slug of a direct chat between two Dannie IDs (same on both sides).
pub fn calls_direct_slug(my_user_id: &str, peer_user_id: &str) -> String {
    links::direct_slug(my_user_id, peer_user_id)
}

/// The slug of the user's "Saved messages" room.
pub fn calls_saved_slug(my_user_id: &str) -> String {
    links::saved_slug(my_user_id)
}

/// A slug cleaned of characters the relay does not accept.
pub fn calls_sanitize_slug(raw: &str) -> String {
    links::sanitize_slug(raw)
}

/// The shareable link `https://com.off42.cc/join/<slug>` (`base_url` "" = the production relay).
pub fn calls_invite_link(base_url: &str, slug: &str) -> String {
    links::invite_link(non_empty(base_url).unwrap_or(links::DEFAULT_BASE_URL), slug)
}

/// `com42://join/<slug>`.
pub fn calls_deep_link(slug: &str) -> String {
    links::deep_link(slug)
}

/// The room slug of an invite link, deep link or bare slug ("" when the text is none of these).
pub fn calls_parse_invite_slug(input: &str) -> String {
    links::parse_invite_slug(input).unwrap_or_default()
}

/// The first COM42 join link in a text ("" when none).
pub fn calls_join_link_in_text(text: &str) -> String {
    links::join_link_in_text(text).unwrap_or_default()
}

/// Call page options from JavaScript (`{displayName, audioOnly, callingName?, autojoin, roomToken?}`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct PageOptions {
    display_name: String,
    audio_only: bool,
    calling_name: Option<String>,
    autojoin: bool,
    room_token: Option<String>,
}

/// The relay's call page for a room. The host key of rooms this device organises (`room.hostToken`) and a room
/// token (`options.roomToken`, `rt1.…` only) go into the fragment, `#hk=…&rt=…`, which the page keeps in its tab
/// and never sends to a server: open the URL, never share it (share `calls_invite_link`). Never pass the account
/// access token here.
pub fn calls_page_url(base_url: &str, room: &str, options: &str) -> Result<String> {
    let r: Room = arg(room, "room")?;
    let o: PageOptions = if options.trim().is_empty() { PageOptions::default() } else { arg(options, "call page options")? };
    let opts = CallPageOptions {
        display_name: o.display_name,
        audio_only: o.audio_only,
        calling_name: o.calling_name,
        autojoin: o.autojoin,
        room_token: o.room_token.filter(|t| api::is_room_token(t)),
    };
    Ok(links::call_page_url(non_empty(base_url).unwrap_or(links::DEFAULT_BASE_URL), &r, &opts))
}

// MARK: - Chat export and import

fn export_options(base_url: &str, lang: &str) -> ExportOptions {
    let d = ExportOptions::default();
    ExportOptions {
        base_url: non_empty(base_url).map(str::to_string).unwrap_or(d.base_url),
        lang: non_empty(lang).map(str::to_string).unwrap_or(d.lang),
    }
}

fn room_and_messages(room: &str, messages: &str) -> Result<(Room, Vec<ChatMessage>)> {
    Ok((arg(room, "room")?, arg(messages, "messages")?))
}

/// A chat as plain text (`lang`: language of call event texts).
pub fn calls_export_text(room: &str, messages: &str, base_url: &str, lang: &str) -> Result<String> {
    let (r, m) = room_and_messages(room, messages)?;
    Ok(interchange::export_text(&r, &m, &export_options(base_url, lang)))
}

/// A chat as an HTML page.
pub fn calls_export_html(room: &str, messages: &str, base_url: &str, lang: &str) -> Result<String> {
    let (r, m) = room_and_messages(room, messages)?;
    Ok(interchange::export_html(&r, &m, &export_options(base_url, lang)))
}

/// A chat as the `com42-chat` JSON archive (organiser token and local paths left out).
pub fn calls_export_json(room: &str, messages: &str) -> Result<String> {
    let (r, m) = room_and_messages(room, messages)?;
    Ok(interchange::export_json(&r, &m))
}

/// A `com42-chat` archive as `{room, messages}`.
pub fn calls_import_json(text: &str) -> Result<String> {
    out(&interchange::import_json(text).map_err(com_err)?)
}

/// A system message (call events) in a language (`en`, `ru`, …).
pub fn calls_display_system_text(body: &str, lang: &str) -> String {
    calllog::display_system_text(body, lang)
}

/// The calls history (`CallLogEntry[]`) of rooms and their messages.
pub fn calls_call_log(rooms: &str, messages: &str) -> Result<String> {
    let r: Vec<Room> = arg(rooms, "rooms")?;
    let m: Vec<ChatMessage> = arg(messages, "messages")?;
    out(&calllog::build_call_log(&r, &m))
}

/// `"<sender>: <first 80 chars>"` for the reply strip.
pub fn calls_reply_preview(message: &str) -> Result<String> {
    let m: ChatMessage = arg(message, "message")?;
    Ok(com42_core::store::reply_preview_of(&m))
}

/// Which OFF42 app opens an attachment (`doc42`, `xls42`, …; "" for none).
pub fn calls_app_for_extension(ext: &str) -> String {
    interchange::off42_app_for_extension(ext).unwrap_or_default()
}

/// A scheduled call (`{title, start, minutes, link, notesTemplate}`, seconds since 1970).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CallEvent {
    title: String,
    start: i64,
    minutes: i64,
    link: String,
    notes_template: String,
}

/// The Mac default for a room's scheduled call (next full hour, 30 minutes), as JSON to edit.
pub fn calls_event_draft(room: &str, base_url: &str, now_secs: i64) -> Result<String> {
    let r: Room = arg(room, "room")?;
    let d = CallEventDraft::for_room(&r, non_empty(base_url).unwrap_or(links::DEFAULT_BASE_URL), now_secs);
    out(&CallEvent { title: d.title, start: d.start, minutes: d.minutes, link: d.link, notes_template: d.notes_template })
}

/// The .ics invitation of a scheduled call (`calls_event_draft` JSON).
pub fn calls_event_ics(draft: &str, uid: &str, stamp_secs: i64) -> Result<String> {
    let e: CallEvent = arg(draft, "call event")?;
    let d = CallEventDraft { title: e.title, start: e.start, minutes: e.minutes, link: e.link, notes_template: e.notes_template };
    Ok(interchange::call_event_ics(&d, uid, stamp_secs))
}

/// The card fields of an .ics invitation (`{title, start, end, url, joinLink}`), or `null`.
pub fn calls_parse_ics_summary(text: &str) -> Result<String> {
    opt(interchange::parse_ics_summary(text).map(|s| {
        json!({ "title": s.title, "start": s.start, "end": s.end, "url": s.url, "joinLink": s.join_link })
    }))
}

// MARK: - Relay requests

/// Which credential a relay path needs: `"none"`, `"account"` or `"room"`.
pub fn calls_request_auth(path: &str) -> String {
    auth_name(api::request_auth(path)).to_string()
}

/// Whether a token is a relay room token (`rt1.…`) rather than an account access token.
pub fn calls_is_room_token(token: &str) -> bool {
    api::is_room_token(token)
}

/// `DN-XXXXXXXXXX` of a typed Dannie ID (spaces, dashes and case tolerated), or "" when it is not one.
pub fn calls_normalize_dncc_id(raw: &str) -> String {
    api::normalize_dncc_id(raw).unwrap_or_default()
}

/// Account (`user_id` is ignored: the relay takes the account from the access token).
pub fn calls_relay_heartbeat(user_id: &str) -> Result<String> {
    let _ = user_id;
    request(api::heartbeat())
}

/// Account: creates/refreshes the directory entry (`sync-dnn`). Only `display_name` is sent; `sub` and the Dannie ID
/// come from the access token (`user_id`, `dncc_id` are ignored).
pub fn calls_relay_sync_identity(user_id: &str, dncc_id: &str, display_name: &str) -> Result<String> {
    let _ = (user_id, dncc_id);
    request(api::sync_identity(display_name))
}

/// Account: removes the directory entry (`unlink-dnn`, e.g. at sign-out).
pub fn calls_relay_unlink_identity() -> Result<String> {
    request(api::unlink_identity())
}

/// Account: finds an account by its exact Dannie ID (`DN-XXXXXXXXXX`; anything else is an error, no name search;
/// 20 per 10 minutes).
pub fn calls_relay_lookup(dncc_id: &str) -> Result<String> {
    request(api::lookup(dncc_id).map_err(com_err)?)
}

/// A room token for `slug` (`POST /api/room/<slug>/token`): send it with the access token when signed in (the
/// account's token), else with no credential. `host_key` ("" = none) makes the organiser the host; `previous`
/// ("" = none) keeps a guest's identity; `display_name` is the guest's name.
pub fn calls_relay_room_token(slug: &str, display_name: &str, host_key: &str, previous: &str) -> Result<String> {
    request(api::room_token(slug, display_name, non_empty(host_key), non_empty(previous)))
}

/// Registers a room this device organises: `host_key` is sent as `hostKey` (the relay keeps its hash). Without a
/// credential the answer carries the organiser's room token (`calls_parse_create_room`).
pub fn calls_relay_create_room(slug: &str, host_key: &str, host_name: &str, waiting_room: bool) -> Result<String> {
    request(api::create_room(slug, host_key, host_name, waiting_room))
}

pub fn calls_relay_poll(slug: &str) -> Result<String> {
    request(api::poll(slug))
}

/// Sends a stored message (`ChatMessage` JSON). The relay takes the sender from the credential (`user_id` is
/// ignored). Do not send Saved Messages: they stay on the device.
pub fn calls_relay_send(slug: &str, message: &str, user_id: &str) -> Result<String> {
    let _ = user_id;
    let m: ChatMessage = arg(message, "message")?;
    request(api::send(slug, &OutgoingMessage::from_message(&m)))
}

/// Uploads a file (up to 8 MiB).
pub fn calls_relay_upload_file(slug: &str, file_id: &str, file_name: &str, mime_type: &str, data: &[u8]) -> Result<String> {
    request(api::upload_file(slug, file_id, file_name, mime_type, data).map_err(com_err)?)
}

pub fn calls_relay_download_file(slug: &str, file_id: &str) -> Result<String> {
    request(api::download_file(slug, file_id))
}

/// Acknowledges messages as their recipient (`message_ids` JSON array, at most 500; `status` delivered|read). The
/// relay purges a message once every recipient has it; `actor_id` and `purge` are ignored.
pub fn calls_relay_ack(slug: &str, actor_id: &str, message_ids: &str, status: &str, purge: bool) -> Result<String> {
    let _ = (actor_id, purge);
    let ids = strings(message_ids, "message ids")?;
    let s = DeliveryStatus::parse(status).ok_or_else(|| format!("Unknown delivery status: {status}"))?;
    request(api::ack(slug, &ids, s))
}

/// Toggles the caller's reaction (`actor` is ignored: the relay takes it from the credential).
pub fn calls_relay_react(slug: &str, message_id: &str, emoji: &str, actor: &str) -> Result<String> {
    let _ = actor;
    request(api::react(slug, message_id, emoji))
}

/// Deletes a message for everyone (its author or the host; else 403 `forbidden`).
pub fn calls_relay_delete_message(slug: &str, message_id: &str) -> Result<String> {
    request(api::delete_message(slug, message_id))
}

/// The people of a room (the host also gets the banned list): `calls_parse_members`.
pub fn calls_relay_members(slug: &str) -> Result<String> {
    request(api::members(slug))
}

/// Host only: `action` remove|ban|unban of `member_id` (`id` from `calls_parse_members`: an account `sub` or
/// `g:<id>`): `calls_parse_room_host_action`.
pub fn calls_relay_room_host_action(slug: &str, action: &str, member_id: &str) -> Result<String> {
    let a = api::RoomHostAction::parse(action).ok_or_else(|| format!("Unknown host action: {action} (remove, ban, unban)"))?;
    request(api::room_host_action(slug, a, member_id))
}

/// Host only: removes a member from the room (they may come back with the link).
pub fn calls_relay_remove_member(slug: &str, member_id: &str) -> Result<String> {
    request(api::room_host_action(slug, api::RoomHostAction::Remove, member_id))
}

/// Host only: removes a member and keeps them out (banning a guest turns the waiting room on).
pub fn calls_relay_ban_member(slug: &str, member_id: &str) -> Result<String> {
    request(api::room_host_action(slug, api::RoomHostAction::Ban, member_id))
}

/// Host only: lifts a ban.
pub fn calls_relay_unban_member(slug: &str, member_id: &str) -> Result<String> {
    request(api::room_host_action(slug, api::RoomHostAction::Unban, member_id))
}

/// ICE servers for a call (`slug` "" = none; room credential when given).
pub fn calls_relay_ice(slug: &str) -> Result<String> {
    request(api::ice(non_empty(slug)))
}

pub fn calls_relay_room_summary(slug: &str) -> Result<String> {
    request(api::room_summary(slug))
}

/// Account: summaries of several rooms (`slugs` JSON array).
pub fn calls_relay_room_summaries(slugs: &str) -> Result<String> {
    request(api::room_summaries(&strings(slugs, "slugs")?))
}

/// Account: presence of accounts (`user_ids` JSON array of `sub`).
pub fn calls_relay_presence(user_ids: &str) -> Result<String> {
    request(api::presence(&strings(user_ids, "user ids")?))
}

/// Account: marks the caller in a call (`room_slug`) or out of calls (""); `user_id` is ignored.
pub fn calls_relay_in_call(user_id: &str, room_slug: &str) -> Result<String> {
    let _ = user_id;
    request(api::in_call(non_empty(room_slug)))
}

/// Account: rings another account (`to_user_id` = its `sub`, e.g. from `calls_parse_lookup`). The caller is the
/// access token's account (`from_user_id` is ignored); `from_name` is the name the callee sees.
pub fn calls_relay_call_invite(from_user_id: &str, from_name: &str, to_user_id: &str, room_slug: &str, audio_only: bool) -> Result<String> {
    let _ = from_user_id;
    request(api::call_invite(to_user_id, room_slug, audio_only, from_name))
}

/// Account: answers a ring as the callee (`action` accept|decline|busy, a decline may carry `quick_text`) or cancels
/// it as the caller (cancel). The relay knows the call by `call_id`: `from_user_id`, `to_user_id` and `room_slug`
/// are ignored.
pub fn calls_relay_call_respond(call_id: &str, from_user_id: &str, to_user_id: &str, room_slug: &str, action: &str, quick_text: &str) -> Result<String> {
    let _ = (from_user_id, to_user_id, room_slug);
    let a = serde_json::from_value(json!(action)).map_err(|_| format!("Unknown call response: {action} (accept, decline, cancel, busy)"))?;
    request(api::call_respond(call_id, a, non_empty(quick_text)))
}

/// Account: pending call events (poll every 2–3 s while signed in); `user_id` is ignored.
pub fn calls_relay_events(user_id: &str, in_call_room: &str) -> Result<String> {
    let _ = user_id;
    request(api::events(non_empty(in_call_room)))
}

// MARK: - Relay answers

/// The relay's `error` text of an answer ("" when none).
pub fn calls_parse_error(text: &str) -> String {
    api::error_message(text).unwrap_or_default()
}

/// Whether an error answer (HTTP status and body) means the room token must be renewed (401 `token_expired` /
/// `invalid_token`): request a
/// new one with `calls_relay_room_token` (passing the old one as `previous`) and repeat the request once.
pub fn calls_is_credential_error(status: u16, text: &str) -> bool {
    let code = api::error_message(text).unwrap_or_else(|| text.trim().to_string());
    api::is_credential_error(&ComError::Http { status: i64::from(status), message: code })
}

/// A poll answer: `{activeCallPeers, messages: ChatMessage[], receipts: [{messageId, status}], closed, isHost}`.
pub fn calls_parse_poll(text: &str, room_id: &str) -> Result<String> {
    let p = api::parse_poll(text, room_id).map_err(com_err)?;
    out(&json!({ "activeCallPeers": p.active_call_peers, "messages": p.messages, "receipts": p.receipts, "closed": p.closed,
        "isHost": p.is_host }))
}

/// `{token, expiresAt, principal, isHost}` of a room token answer (`expiresAt` ms; renew about an hour before).
pub fn calls_parse_room_token(text: &str) -> Result<String> {
    out(&api::parse_room_token(text).map_err(com_err)?)
}

/// `{isHost, waitingRoom, roomToken: {token, expiresAt, principal, isHost} | null}` of a create answer.
pub fn calls_parse_create_room(text: &str) -> Result<String> {
    out(&api::parse_create_room(text).map_err(com_err)?)
}

/// `{userId, dnccId, displayName}` of a `sync-dnn` answer.
pub fn calls_parse_sync_identity(text: &str) -> Result<String> {
    out(&api::parse_sync_identity(text).map_err(com_err)?)
}

/// `registered` of a heartbeat answer.
pub fn calls_parse_heartbeat(text: &str) -> Result<bool> {
    api::parse_heartbeat(text).map_err(com_err)
}

/// `removed` of an `unlink-dnn` answer.
pub fn calls_parse_unlink(text: &str) -> Result<bool> {
    api::parse_unlink(text).map_err(com_err)
}

/// `{userId, dnccId, displayName, online}` of a lookup answer, or `null` when nobody has that Dannie ID.
pub fn calls_parse_lookup(text: &str) -> Result<String> {
    opt(api::parse_lookup(text).map_err(com_err)?)
}

/// `{isHost, hostId, members: [{id, kind, name, isHost}], bans: [{id, name, at}]}` of a members answer.
pub fn calls_parse_members(text: &str) -> Result<String> {
    out(&api::parse_members(text).map_err(com_err)?)
}

/// `{memberId, waitingRoom}` of a remove/ban/unban answer (`waitingRoom` only after a ban).
pub fn calls_parse_room_host_action(text: &str) -> Result<String> {
    out(&api::parse_room_host_action(text).map_err(com_err)?)
}

/// The id the relay gave a sent message.
pub fn calls_parse_send(text: &str) -> Result<String> {
    api::parse_send(text).map_err(com_err)
}

/// `{fileId, size}` of an upload answer.
pub fn calls_parse_upload(text: &str) -> Result<String> {
    let (file_id, size) = api::parse_upload(text).map_err(com_err)?;
    out(&json!({ "fileId": file_id, "size": size }))
}

/// `{fileId, fileName, mimeType, size}` of a download answer (the bytes: `calls_parse_download_data`).
pub fn calls_parse_download(text: &str) -> Result<String> {
    let f = api::parse_download(text).map_err(com_err)?;
    out(&json!({ "fileId": f.file_id, "fileName": f.file_name, "mimeType": f.mime_type, "size": f.data.len() }))
}

/// The bytes of a download answer.
pub fn calls_parse_download_data(text: &str) -> Result<Vec<u8>> {
    api::parse_download(text).map(|f| f.data).map_err(com_err)
}

/// Reactions (`[{emoji, actors}]`) after a react request.
pub fn calls_parse_react(text: &str) -> Result<String> {
    out(&api::parse_react(text).map_err(com_err)?)
}

/// `Presence[]`.
pub fn calls_parse_presence(text: &str) -> Result<String> {
    out(&api::parse_presence(text).map_err(com_err)?)
}

/// `{callId, targetOnline, targetBusy}`.
pub fn calls_parse_call_invite(text: &str) -> Result<String> {
    out(&api::parse_call_invite(text).map_err(com_err)?)
}

/// `CallEvent[]` (`eventType` ring|accept|decline|cancel|other).
pub fn calls_parse_events(text: &str) -> Result<String> {
    out(&api::parse_events(text).map_err(com_err)?)
}

pub fn calls_parse_room_summary(text: &str, slug: &str) -> Result<String> {
    out(&api::parse_room_summary(text, slug).map_err(com_err)?)
}

pub fn calls_parse_room_summaries(text: &str) -> Result<String> {
    out(&api::parse_room_summaries(text).map_err(com_err)?)
}

/// `ok` of a plain answer.
pub fn calls_parse_ok(text: &str) -> Result<bool> {
    api::parse_ok(text).map_err(com_err)
}

// MARK: - Dannie ID (login.dannie.cc, OIDC PKCE)

fn endpoints(issuer: &str) -> OidcEndpoints {
    non_empty(issuer).map(OidcEndpoints::for_issuer).unwrap_or_else(OidcEndpoints::production)
}

fn client(client_id: &str) -> &str {
    non_empty(client_id).unwrap_or(account::CLIENT_ID)
}

/// `{issuer, authorization, token, logout}` (`issuer` "" = production).
pub fn calls_oidc_endpoints(issuer: &str) -> Result<String> {
    out(&endpoints(issuer))
}

/// A new PKCE pair `{verifier, challenge}` and a random `state`: `{verifier, challenge, state}`.
pub fn calls_pkce() -> Result<String> {
    let p = Pkce::generate();
    out(&json!({ "verifier": p.verifier, "challenge": p.challenge, "state": random_state() }))
}

/// The S256 challenge of a verifier.
pub fn calls_pkce_challenge(verifier: &str) -> String {
    pkce_challenge(verifier)
}

/// The sign-in URL (`kc_action` "" for a plain sign-in; scope "openid profile", or "openid" with a kc_action;
/// `issuer`/`client_id` "" = production `off42`; the web app registers its own client and redirect).
pub fn calls_authorize_url(issuer: &str, client_id: &str, redirect_uri: &str, state: &str, code_challenge: &str, kc_action: &str) -> String {
    let scope = if kc_action.is_empty() { account::SCOPE } else { "openid" };
    authorize_url(&endpoints(issuer), client(client_id), redirect_uri, scope, state, code_challenge, non_empty(kc_action))
}

/// The "Account & contacts" page (`kc_action=dncc-passport`).
pub fn calls_account_contacts_url(issuer: &str, client_id: &str, redirect_uri: &str, state: &str, code_challenge: &str) -> String {
    account_contacts_url(&endpoints(issuer), client(client_id), redirect_uri, state, code_challenge)
}

/// The account deletion page (`kc_action=zp-delete-account`); sign out afterwards.
pub fn calls_delete_account_url(issuer: &str, client_id: &str, redirect_uri: &str, state: &str, code_challenge: &str) -> String {
    delete_account_url(&endpoints(issuer), client(client_id), redirect_uri, state, code_challenge)
}

/// The form body (`application/x-www-form-urlencoded`) that exchanges an authorization code at the token endpoint.
pub fn calls_code_exchange_form(client_id: &str, code: &str, redirect_uri: &str, verifier: &str) -> String {
    code_exchange_form(client(client_id), code, redirect_uri, verifier)
}

/// The refresh form body.
pub fn calls_refresh_form(client_id: &str, refresh_token: &str) -> String {
    account::refresh_form(client(client_id), refresh_token)
}

/// The logout form body (POST to the `logout` endpoint).
pub fn calls_logout_form(client_id: &str, refresh_token: &str) -> String {
    logout_form(client(client_id), refresh_token)
}

/// `Tokens` JSON (`{accessToken, refreshToken, idToken, expiresAtMs}`) of a token endpoint answer; `previous`
/// (`Tokens` JSON or "") keeps the refresh/ID token a refresh answer leaves out.
pub fn calls_parse_token_response(text: &str, now_ms: i64, previous: &str) -> Result<String> {
    let prev: Option<Tokens> = if previous.trim().is_empty() { None } else { Some(arg(previous, "tokens")?) };
    out(&parse_token_response(text, now_ms, prev.as_ref()).map_err(com_err)?)
}

/// The claims of an ID (or access) token (`sub`, `dncc_id`, `name`, …; the signature is not checked).
pub fn calls_decode_id_claims(jwt: &str) -> Result<String> {
    out(&decode_id_claims(jwt).map_err(com_err)?)
}

/// The profile (`{userId, dnccId, displayName, callsAllowed}`) from claims and the previous profile ("" = none).
pub fn calls_profile_from_claims(claims: &str, previous: &str) -> Result<String> {
    let c: IdClaims = arg(claims, "claims")?;
    let p: Profile = if previous.trim().is_empty() { Profile::default() } else { arg(previous, "profile")? };
    out(&profile_from_claims(&c, &p))
}

/// Base64 of bytes (for relay files the page shows).
pub fn calls_base64(data: &[u8]) -> String {
    b64(data)
}

#[cfg(target_arch = "wasm32")]
mod js {
    use wasm_bindgen::prelude::*;

    type JsResult<T> = std::result::Result<T, JsError>;

    fn js<T>(r: crate::Result<T>) -> JsResult<T> {
        r.map_err(|e| JsError::new(&e))
    }

    macro_rules! export {
        ($($js_name:ident => fn $name:ident($($a:ident: $t:ty),*) -> $r:ty;)*) => {$(
            #[wasm_bindgen(js_name = $js_name)]
            pub fn $name($($a: $t),*) -> JsResult<$r> {
                js(super::$name($($a),*))
            }
        )*};
    }

    macro_rules! plain {
        ($($js_name:ident => fn $name:ident($($a:ident: $t:ty),*) -> $r:ty;)*) => {$(
            #[wasm_bindgen(js_name = $js_name)]
            pub fn $name($($a: $t),*) -> $r {
                super::$name($($a),*)
            }
        )*};
    }

    plain! {
        callsNewSlug => fn calls_new_slug() -> String;
        callsNewHostToken => fn calls_new_host_token() -> String;
        callsNewFileId => fn calls_new_file_id() -> String;
        callsNewMessageId => fn calls_new_message_id() -> String;
        callsRoomIdForSlug => fn calls_room_id_for_slug(slug: &str) -> String;
        callsDirectSlug => fn calls_direct_slug(my_user_id: &str, peer_user_id: &str) -> String;
        callsSavedSlug => fn calls_saved_slug(my_user_id: &str) -> String;
        callsSanitizeSlug => fn calls_sanitize_slug(raw: &str) -> String;
        callsInviteLink => fn calls_invite_link(base_url: &str, slug: &str) -> String;
        callsDeepLink => fn calls_deep_link(slug: &str) -> String;
        callsParseInviteSlug => fn calls_parse_invite_slug(input: &str) -> String;
        callsJoinLinkInText => fn calls_join_link_in_text(text: &str) -> String;
        callsDisplaySystemText => fn calls_display_system_text(body: &str, lang: &str) -> String;
        callsAppForExtension => fn calls_app_for_extension(ext: &str) -> String;
        callsParseError => fn calls_parse_error(text: &str) -> String;
        callsRequestAuth => fn calls_request_auth(path: &str) -> String;
        callsIsRoomToken => fn calls_is_room_token(token: &str) -> bool;
        callsNormalizeDnccId => fn calls_normalize_dncc_id(raw: &str) -> String;
        callsIsCredentialError => fn calls_is_credential_error(status: u16, text: &str) -> bool;
        callsPkceChallenge => fn calls_pkce_challenge(verifier: &str) -> String;
        callsAuthorizeUrl => fn calls_authorize_url(issuer: &str, client_id: &str, redirect_uri: &str, state: &str, code_challenge: &str, kc_action: &str) -> String;
        callsAccountContactsUrl => fn calls_account_contacts_url(issuer: &str, client_id: &str, redirect_uri: &str, state: &str, code_challenge: &str) -> String;
        callsDeleteAccountUrl => fn calls_delete_account_url(issuer: &str, client_id: &str, redirect_uri: &str, state: &str, code_challenge: &str) -> String;
        callsCodeExchangeForm => fn calls_code_exchange_form(client_id: &str, code: &str, redirect_uri: &str, verifier: &str) -> String;
        callsRefreshForm => fn calls_refresh_form(client_id: &str, refresh_token: &str) -> String;
        callsLogoutForm => fn calls_logout_form(client_id: &str, refresh_token: &str) -> String;
        callsBase64 => fn calls_base64(data: &[u8]) -> String;
    }

    export! {
        callsPageUrl => fn calls_page_url(base_url: &str, room: &str, options: &str) -> String;
        callsExportText => fn calls_export_text(room: &str, messages: &str, base_url: &str, lang: &str) -> String;
        callsExportHtml => fn calls_export_html(room: &str, messages: &str, base_url: &str, lang: &str) -> String;
        callsExportJson => fn calls_export_json(room: &str, messages: &str) -> String;
        callsImportJson => fn calls_import_json(text: &str) -> String;
        callsCallLog => fn calls_call_log(rooms: &str, messages: &str) -> String;
        callsReplyPreview => fn calls_reply_preview(message: &str) -> String;
        callsEventIcs => fn calls_event_ics_js(draft: &str, uid: &str, stamp_secs: f64) -> String;
        callsEventDraft => fn calls_event_draft_js(room: &str, base_url: &str, now_secs: f64) -> String;
        callsParseIcsSummary => fn calls_parse_ics_summary(text: &str) -> String;
        callsRelayHeartbeat => fn calls_relay_heartbeat(user_id: &str) -> String;
        callsRelaySyncIdentity => fn calls_relay_sync_identity(user_id: &str, dncc_id: &str, display_name: &str) -> String;
        callsRelayUnlinkIdentity => fn calls_relay_unlink_identity() -> String;
        callsRelayLookup => fn calls_relay_lookup(dncc_id: &str) -> String;
        callsRelayRoomToken => fn calls_relay_room_token(slug: &str, display_name: &str, host_key: &str, previous: &str) -> String;
        callsRelayCreateRoom => fn calls_relay_create_room(slug: &str, host_key: &str, host_name: &str, waiting_room: bool) -> String;
        callsRelayMembers => fn calls_relay_members(slug: &str) -> String;
        callsRelayRoomHostAction => fn calls_relay_room_host_action(slug: &str, action: &str, member_id: &str) -> String;
        callsRelayRemoveMember => fn calls_relay_remove_member(slug: &str, member_id: &str) -> String;
        callsRelayBanMember => fn calls_relay_ban_member(slug: &str, member_id: &str) -> String;
        callsRelayUnbanMember => fn calls_relay_unban_member(slug: &str, member_id: &str) -> String;
        callsRelayIce => fn calls_relay_ice(slug: &str) -> String;
        callsRelayPoll => fn calls_relay_poll(slug: &str) -> String;
        callsRelaySend => fn calls_relay_send(slug: &str, message: &str, user_id: &str) -> String;
        callsRelayUploadFile => fn calls_relay_upload_file(slug: &str, file_id: &str, file_name: &str, mime_type: &str, data: &[u8]) -> String;
        callsRelayDownloadFile => fn calls_relay_download_file(slug: &str, file_id: &str) -> String;
        callsRelayAck => fn calls_relay_ack(slug: &str, actor_id: &str, message_ids: &str, status: &str, purge: bool) -> String;
        callsRelayReact => fn calls_relay_react(slug: &str, message_id: &str, emoji: &str, actor: &str) -> String;
        callsRelayDeleteMessage => fn calls_relay_delete_message(slug: &str, message_id: &str) -> String;
        callsRelayRoomSummary => fn calls_relay_room_summary(slug: &str) -> String;
        callsRelayRoomSummaries => fn calls_relay_room_summaries(slugs: &str) -> String;
        callsRelayPresence => fn calls_relay_presence(user_ids: &str) -> String;
        callsRelayInCall => fn calls_relay_in_call(user_id: &str, room_slug: &str) -> String;
        callsRelayCallInvite => fn calls_relay_call_invite(from_user_id: &str, from_name: &str, to_user_id: &str, room_slug: &str, audio_only: bool) -> String;
        callsRelayCallRespond => fn calls_relay_call_respond(call_id: &str, from_user_id: &str, to_user_id: &str, room_slug: &str, action: &str, quick_text: &str) -> String;
        callsRelayEvents => fn calls_relay_events(user_id: &str, in_call_room: &str) -> String;
        callsParsePoll => fn calls_parse_poll(text: &str, room_id: &str) -> String;
        callsParseRoomToken => fn calls_parse_room_token(text: &str) -> String;
        callsParseCreateRoom => fn calls_parse_create_room(text: &str) -> String;
        callsParseSyncIdentity => fn calls_parse_sync_identity(text: &str) -> String;
        callsParseHeartbeat => fn calls_parse_heartbeat(text: &str) -> bool;
        callsParseUnlink => fn calls_parse_unlink(text: &str) -> bool;
        callsParseLookup => fn calls_parse_lookup(text: &str) -> String;
        callsParseMembers => fn calls_parse_members(text: &str) -> String;
        callsParseRoomHostAction => fn calls_parse_room_host_action(text: &str) -> String;
        callsParseSend => fn calls_parse_send(text: &str) -> String;
        callsParseUpload => fn calls_parse_upload(text: &str) -> String;
        callsParseDownload => fn calls_parse_download(text: &str) -> String;
        callsParseDownloadData => fn calls_parse_download_data(text: &str) -> Vec<u8>;
        callsParseReact => fn calls_parse_react(text: &str) -> String;
        callsParsePresence => fn calls_parse_presence(text: &str) -> String;
        callsParseCallInvite => fn calls_parse_call_invite(text: &str) -> String;
        callsParseEvents => fn calls_parse_events(text: &str) -> String;
        callsParseRoomSummary => fn calls_parse_room_summary(text: &str, slug: &str) -> String;
        callsParseRoomSummaries => fn calls_parse_room_summaries(text: &str) -> String;
        callsParseOk => fn calls_parse_ok(text: &str) -> bool;
        callsOidcEndpoints => fn calls_oidc_endpoints(issuer: &str) -> String;
        callsPkce => fn calls_pkce() -> String;
        callsParseTokenResponse => fn calls_parse_token_response_js(text: &str, now_ms: f64, previous: &str) -> String;
        callsDecodeIdClaims => fn calls_decode_id_claims(jwt: &str) -> String;
        callsProfileFromClaims => fn calls_profile_from_claims(claims: &str, previous: &str) -> String;
    }
}

// Times as f64 for JavaScript.
#[cfg(target_arch = "wasm32")]
fn calls_event_ics_js(draft: &str, uid: &str, stamp_secs: f64) -> Result<String> {
    calls_event_ics(draft, uid, stamp_secs as i64)
}
#[cfg(target_arch = "wasm32")]
fn calls_event_draft_js(room: &str, base_url: &str, now_secs: f64) -> Result<String> {
    calls_event_draft(room, base_url, now_secs as i64)
}
#[cfg(target_arch = "wasm32")]
fn calls_parse_token_response_js(text: &str, now_ms: f64, previous: &str) -> Result<String> {
    calls_parse_token_response(text, now_ms as i64, previous)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn v(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    fn room() -> String {
        json!({"id": "room-abc", "slug": "abc-def", "title": "Team", "kind": "meeting", "participants": [],
               "hostToken": "secret-host", "unreadCount": 0})
        .to_string()
    }

    fn messages() -> String {
        json!([{"id": "m1", "roomId": "room-abc", "sender": "Ann", "senderId": "u-ann", "body": "Hello", "timestampISO": "09:30",
                "isSystem": false, "reactions": {"👍": ["Bob"]}},
               {"id": "m2", "roomId": "room-abc", "sender": "Bob", "body": "Hi", "timestampISO": "09:31", "isSystem": false,
                "replyToId": "m1", "deliveryStatus": "read"}])
        .to_string()
    }

    #[test]
    fn links_and_ids() {
        assert!(!calls_new_slug().is_empty());
        assert!(!calls_new_host_token().is_empty());
        assert!(!calls_new_file_id().is_empty());
        assert_ne!(calls_new_message_id(), calls_new_message_id());
        assert!(!calls_room_id_for_slug("abc-def").is_empty());
        assert_eq!(calls_direct_slug("a", "b"), calls_direct_slug("b", "a"));
        assert!(!calls_saved_slug("u1").is_empty());
        assert_eq!(calls_sanitize_slug("abc-def"), "abc-def");
        let link = calls_invite_link("", "abc-def");
        assert_eq!(link, "https://com.off42.cc/join/abc-def");
        assert_eq!(calls_parse_invite_slug(&link), "abc-def");
        assert_eq!(calls_parse_invite_slug(&calls_deep_link("abc-def")), "abc-def");
        assert_eq!(calls_join_link_in_text(&format!("join: {link} now")), link);
        assert_eq!(calls_join_link_in_text("nothing"), "");
        let page = calls_page_url("", &room(), r#"{"displayName":"Ann Lee","audioOnly":true,"autojoin":true}"#).unwrap();
        assert!(page.starts_with("https://com.off42.cc/join/abc-def?autojoin=1&name=Ann%20Lee"), "{page}");
        assert!(page.contains("audioOnly=1") && page.ends_with("#hk=secret-host") && !page.contains("hostToken"), "{page}");
        let with_token = calls_page_url("", &room(), r#"{"displayName":"Ann","roomToken":"rt1.p.s"}"#).unwrap();
        assert!(with_token.ends_with("#hk=secret-host&rt=rt1.p.s"), "{with_token}");
        // An access token is never put into the URL.
        let not_a_room_token = calls_page_url("", &room(), r#"{"roomToken":"eyJhbGciOi.eyJzdWIi.sig"}"#).unwrap();
        assert!(!not_a_room_token.contains("eyJ"), "{not_a_room_token}");
        assert!(calls_page_url("", "{}", "").is_err());
        assert_eq!(calls_app_for_extension("docx"), "DOC42");
        assert_eq!(calls_base64(b"hi"), "aGk=");
    }

    #[test]
    fn chat_export_import_and_invitations() {
        let text = calls_export_text(&room(), &messages(), "", "en").unwrap();
        assert!(text.contains("Ann") && text.contains("Hello"));
        assert!(calls_export_html(&room(), &messages(), "", "ru").unwrap().contains("<html"));
        let archive = calls_export_json(&room(), &messages()).unwrap();
        assert!(!archive.contains("secret-host"));
        let back = v(&calls_import_json(&archive).unwrap());
        assert_eq!(back["messages"][0]["reactions"]["👍"], json!(["Bob"]));
        assert!(calls_import_json("{}").is_err());
        assert_eq!(calls_reply_preview(&v(&messages())[0].to_string()).unwrap(), "Ann: Hello");
        assert!(v(&calls_call_log(&format!("[{}]", room()), &messages()).unwrap()).as_array().unwrap().is_empty());
        assert_eq!(calls_display_system_text("plain", "en"), "plain");
        let draft = v(&calls_event_draft(&room(), "", 1_767_225_000).unwrap());
        assert_eq!(draft["start"], 1_767_225_600);
        let ics = calls_event_ics(&draft.to_string(), "uid-1", 1_767_225_000).unwrap();
        assert!(ics.contains("UID:uid-1"));
        let summary = v(&calls_parse_ics_summary(&ics).unwrap());
        assert_eq!(summary["joinLink"], "https://com.off42.cc/join/abc-def");
        assert_eq!(calls_parse_ics_summary("nope").unwrap(), "null");
    }

    #[test]
    fn relay_requests_and_answers() {
        let hb = v(&calls_relay_heartbeat("ignored").unwrap());
        assert_eq!((hb["path"].as_str(), hb["auth"].as_str()), (Some("/api/users/heartbeat"), Some("account")));
        let sync = v(&calls_relay_sync_identity("ignored", "DN-ignored", "Ann").unwrap());
        assert_eq!(sync["path"], "/api/users/sync-dnn");
        assert_eq!(v(sync["body"].as_str().unwrap()), json!({"displayName": "Ann"}), "only the name is sent");
        assert_eq!(v(&calls_relay_unlink_identity().unwrap())["path"], "/api/users/unlink-dnn");
        let lookup = v(&calls_relay_lookup("dn-482 001 7359").unwrap());
        assert_eq!((lookup["method"].as_str(), lookup["path"].as_str()), (Some("GET"), Some("/api/users/lookup?q=DN-4820017359")));
        assert!(calls_relay_lookup("Anna").is_err() && calls_relay_lookup("anna@example.com").is_err());
        assert_eq!(calls_normalize_dncc_id("dn 4820017359"), "DN-4820017359");
        assert_eq!(calls_normalize_dncc_id("+37061234567"), "");

        // Room tokens: guests and the organiser (with its host key) ask for one; the create body says hostKey.
        let rt = v(&calls_relay_room_token("abc-def", "Ann", "secret-host", "").unwrap());
        assert_eq!((rt["path"].as_str(), rt["auth"].as_str()), (Some("/api/room/abc-def/token"), Some("none")));
        assert_eq!(v(rt["body"].as_str().unwrap()), json!({"name": "Ann", "hostKey": "secret-host"}));
        let renew = v(&calls_relay_room_token("abc-def", "Ann", "", "rt1.p.s").unwrap());
        assert_eq!(v(renew["body"].as_str().unwrap()), json!({"name": "Ann", "roomToken": "rt1.p.s"}));
        let create = v(&calls_relay_create_room("abc-def", "t", "Ann", true).unwrap());
        let body = v(create["body"].as_str().unwrap());
        assert_eq!(body["hostKey"], "t");
        assert!(body.get("hostToken").is_none(), "{body}");
        assert_eq!(v(&calls_relay_poll("abc-def").unwrap())["auth"], "room");
        let send = v(&calls_relay_send("abc-def", &v(&messages())[0].to_string(), "u-ann").unwrap());
        let sent = v(send["body"].as_str().unwrap());
        assert_eq!(sent["body"], "Hello");
        assert!(sent.get("userId").is_none() && sent.get("senderId").is_none(), "the relay takes the sender from the token: {sent}");
        assert!(v(&calls_relay_upload_file("abc-def", "f1", "a.txt", "text/plain", b"hi").unwrap())["body"]
            .as_str()
            .unwrap()
            .contains("aGk="));
        assert!(calls_relay_upload_file("abc-def", "f1", "a", "x", &vec![0u8; 9 * 1024 * 1024]).is_err());
        assert!(v(&calls_relay_download_file("abc-def", "f1").unwrap())["path"].as_str().unwrap().ends_with("/file/f1"));
        let ack = v(&calls_relay_ack("abc-def", "ignored", r#"["m1"]"#, "read", true).unwrap());
        assert_eq!(v(ack["body"].as_str().unwrap()), json!({"messageIds": ["m1"], "status": "read"}));
        assert!(calls_relay_ack("abc-def", "u1", "[]", "nope", true).is_err());
        let react = v(&calls_relay_react("abc-def", "m1", "👍", "ignored").unwrap());
        assert!(!react["body"].as_str().unwrap().contains("ignored"));
        calls_relay_delete_message("abc-def", "m1").unwrap();
        calls_relay_room_summary("abc-def").unwrap();
        assert_eq!(v(&calls_relay_room_summaries(r#"["abc-def"]"#).unwrap())["auth"], "account");
        calls_relay_presence(r#"["u1","u2"]"#).unwrap();
        assert_eq!(v(v(&calls_relay_in_call("ignored", "").unwrap())["body"].as_str().unwrap()), json!({"roomSlug": ""}));
        let invite = v(&calls_relay_call_invite("ignored", "Ann", "u2", "abc-def", false).unwrap());
        assert_eq!(v(invite["body"].as_str().unwrap()), json!({"toUserId": "u2", "roomSlug": "abc-def", "audioOnly": false, "fromName": "Ann"}));
        let respond = v(&calls_relay_call_respond("c1", "u2", "u1", "abc-def", "decline", "Busy now").unwrap());
        assert_eq!(v(respond["body"].as_str().unwrap()), json!({"callId": "c1", "action": "decline", "quickText": "Busy now"}));
        assert!(calls_relay_call_respond("c1", "u2", "u1", "abc-def", "maybe", "").is_err());
        assert!(v(&calls_relay_events("u1", "abc-def").unwrap())["path"].as_str().unwrap().contains("inCall=abc-def"));

        // Host actions and members.
        assert_eq!(v(&calls_relay_members("abc-def").unwrap())["path"], "/api/room/abc-def/members");
        for (f, path) in [
            (calls_relay_remove_member as fn(&str, &str) -> Result<String>, "remove"),
            (calls_relay_ban_member, "ban"),
            (calls_relay_unban_member, "unban"),
        ] {
            let r = v(&f("abc-def", "g:x").unwrap());
            assert_eq!(r["path"], format!("/api/room/abc-def/{path}"));
            assert_eq!(v(r["body"].as_str().unwrap()), json!({"target": "g:x"}));
            assert_eq!(v(&calls_relay_room_host_action("abc-def", path, "g:x").unwrap()), r);
        }
        assert!(calls_relay_room_host_action("abc-def", "kick", "g:x").is_err());
        assert!(v(&calls_relay_ice("abc-def").unwrap())["path"].as_str().unwrap().starts_with("/api/ice?room=abc-def"));
        assert_eq!(calls_request_auth("/api/users/presence"), "account");
        assert_eq!(calls_request_auth("/api/room/abc-def/send"), "room");
        assert_eq!(calls_request_auth("/api/health"), "none");
        assert!(calls_is_room_token("rt1.p.s") && !calls_is_room_token("eyJ.a.b"));
        assert!(calls_is_credential_error(401, r#"{"ok":false,"error":"token_expired"}"#));
        assert!(!calls_is_credential_error(401, r#"{"ok":false,"error":"account_required"}"#));
        assert!(!calls_is_credential_error(403, r#"{"ok":false,"error":"banned"}"#));

        // Answers of the new endpoints.
        let token = v(&calls_parse_room_token(r#"{"ok":true,"token":"rt1.p.s","expiresAt":5,"principal":"g:x","isHost":false}"#).unwrap());
        assert_eq!(token, json!({"token": "rt1.p.s", "expiresAt": 5, "principal": "g:x", "isHost": false}));
        let created = v(&calls_parse_create_room(r#"{"ok":true,"isHost":true,"waitingRoom":true,"roomToken":"rt1.h.s","expiresAt":9}"#).unwrap());
        assert_eq!((created["isHost"].as_bool(), created["roomToken"]["token"].as_str()), (Some(true), Some("rt1.h.s")));
        let user = v(&calls_parse_sync_identity(r#"{"ok":true,"user":{"userId":"s","dnccId":"DN-4820017359","displayName":"Ann"}}"#).unwrap());
        assert_eq!(user["dnccId"], "DN-4820017359");
        assert!(calls_parse_heartbeat(r#"{"ok":true,"registered":true}"#).unwrap());
        assert!(calls_parse_unlink(r#"{"ok":true,"removed":true}"#).unwrap());
        let found = v(&calls_parse_lookup(r#"{"ok":true,"matches":[{"userId":"s","dnccId":"DN-4820017359","displayName":"Ann","online":true}]}"#).unwrap());
        assert_eq!((found["userId"].as_str(), found["online"].as_bool()), (Some("s"), Some(true)));
        assert_eq!(calls_parse_lookup(r#"{"ok":true,"matches":[]}"#).unwrap(), "null");
        assert!(calls_parse_lookup(r#"{"ok":false,"error":"rate_limited"}"#).unwrap_err().contains("rate_limited"));
        let members = v(&calls_parse_members(r#"{"ok":true,"isHost":true,"hostId":"s","members":[{"id":"g:x","kind":"guest","name":"Bob","isHost":false}],"bans":[{"id":"g:y","name":"Eve","at":3}]}"#).unwrap());
        assert_eq!((members["members"][0]["id"].as_str(), members["bans"][0]["name"].as_str()), (Some("g:x"), Some("Eve")));
        let banned = v(&calls_parse_room_host_action(r#"{"ok":true,"banned":"g:x","waitingRoom":true}"#).unwrap());
        assert_eq!(banned, json!({"memberId": "g:x", "waitingRoom": true}));
        assert!(calls_parse_room_host_action(r#"{"ok":false,"error":"host_only"}"#).unwrap_err().contains("host_only"));
        let poll = v(&calls_parse_poll(r#"{"activeCallPeers":0,"messages":[],"receipts":[],"isHost":true}"#, "r").unwrap());
        assert_eq!(poll["isHost"], true);

        assert_eq!(calls_parse_error(r#"{"ok":false,"error":"nope"}"#), "nope");
        let poll = v(&calls_parse_poll(r#"{"activeCallPeers":2,"messages":[{"id":"r1","sender":"Bob","body":"yo","timestampISO":"10:00","isSystem":false}],"receipts":[]}"#, "room-abc").unwrap());
        assert_eq!(poll["activeCallPeers"], 2);
        assert_eq!(poll["messages"][0]["roomId"], "room-abc");
        assert!(calls_parse_poll("not json", "r").is_err());
        assert_eq!(calls_parse_send(r#"{"ok":true,"message":{"id":"m9"}}"#).unwrap(), "m9");
        assert_eq!(v(&calls_parse_upload(r#"{"ok":true,"fileId":"f1","sizeBytes":2}"#).unwrap()), json!({"fileId":"f1","size":2}));
        let dl = r#"{"ok":true,"fileId":"f1","fileName":"a.txt","mimeType":"text/plain","dataBase64":"aGk="}"#;
        assert_eq!(v(&calls_parse_download(dl).unwrap())["size"], 2);
        assert_eq!(calls_parse_download_data(dl).unwrap(), b"hi");
        assert!(calls_parse_download(r#"{"ok":false,"error":"purged"}"#).unwrap_err().contains("purged"));
        assert_eq!(v(&calls_parse_react(r#"{"ok":true,"reactions":{"👍":["Ann"]}}"#).unwrap())[0]["actors"], json!(["Ann"]));
        let presence = v(&calls_parse_presence(r#"{"presence":{"u2":{"online":true,"lastSeen":5,"inCall":false}}}"#).unwrap());
        assert_eq!(presence[0]["userId"], "u2");
        assert_eq!(presence[0]["online"], true);
        let invite = v(&calls_parse_call_invite(r#"{"ok":true,"callId":"c1","targetOnline":true,"targetBusy":false}"#).unwrap());
        assert_eq!(invite["callId"], "c1");
        let events = v(&calls_parse_events(r#"{"events":[{"id":"e1","type":"call_ring","fromUserId":"u1","fromName":"Ann","roomSlug":"abc-def","audioOnly":true,"createdAt":7}]}"#).unwrap());
        assert_eq!(events[0]["eventType"], "ring");
        assert_eq!(events[0]["audioOnly"], true);
        let one = v(&calls_parse_room_summary(r#"{"activeCallPeers":1,"messageCount":3,"lastMessage":{"sender":"Ann","body":"x","timestampISO":"10:00"}}"#, "abc-def").unwrap());
        assert_eq!(one["lastSender"], "Ann");
        let many = v(&calls_parse_room_summaries(r#"{"summaries":{"b":{"messageCount":1},"a":{"messageCount":2}}}"#).unwrap());
        assert_eq!(many[0]["slug"], "a");
        assert!(calls_parse_ok(r#"{"ok":true}"#).unwrap());
        assert!(calls_parse_upload("{").is_err());
    }

    #[test]
    fn dannie_id_helpers() {
        let p = v(&calls_pkce().unwrap());
        let verifier = p["verifier"].as_str().unwrap();
        assert_eq!(calls_pkce_challenge(verifier), p["challenge"].as_str().unwrap());
        let url = calls_authorize_url("", "", "https://web.off42.cc/callback", "st", "ch", "");
        assert!(url.starts_with("https://login.dannie.cc/realms/projects/protocol/openid-connect/auth?client_id=off42&redirect_uri="));
        assert!(url.contains("scope=openid%20profile") || url.contains("scope=openid+profile"), "{url}");
        let contacts = calls_account_contacts_url("", "web", "https://x/cb", "st", "ch");
        assert!(contacts.contains("kc_action=dncc-passport") && contacts.contains("client_id=web"));
        assert!(calls_delete_account_url("", "", "https://x/cb", "st", "ch").contains("kc_action=zp-delete-account"));
        assert!(calls_code_exchange_form("", "c0de", "https://x/cb", verifier).contains("grant_type=authorization_code"));
        assert!(calls_refresh_form("", "r1").contains("refresh_token=r1"));
        assert!(calls_logout_form("", "r1").contains("refresh_token=r1"));
        assert_eq!(v(&calls_oidc_endpoints("https://login.example/realms/x").unwrap())["token"], "https://login.example/realms/x/protocol/openid-connect/token");
        // An unsigned JWT with the claims login.dannie.cc sends.
        let payload = crate::comm::b64(br#"{"sub":"u-1","dncc_id":"DN-1234567890","given_name":"Ann","family_name":"Lee"}"#)
            .replace('+', "-")
            .replace('/', "_")
            .trim_end_matches('=')
            .to_string();
        let jwt = format!("e30.{payload}.sig");
        let answer = json!({"access_token": "at", "refresh_token": "rt", "id_token": jwt, "expires_in": 300}).to_string();
        let tokens = v(&calls_parse_token_response(&answer, 1000, "").unwrap());
        assert_eq!(tokens["expiresAtMs"], 301_000);
        let refreshed = v(&calls_parse_token_response(r#"{"access_token":"at2"}"#, 2000, &tokens.to_string()).unwrap());
        assert_eq!(refreshed["refreshToken"], "rt");
        assert!(calls_parse_token_response(r#"{"error":"invalid_grant","error_description":"expired"}"#, 0, "").unwrap_err().contains("expired"));
        let claims = calls_decode_id_claims(&jwt).unwrap();
        let profile = v(&calls_profile_from_claims(&claims, "").unwrap());
        assert_eq!(profile["displayName"], "Ann Lee");
        assert_eq!(profile["dnccId"], "DN-1234567890");
        assert!(calls_decode_id_claims("x").is_err());
    }
}
