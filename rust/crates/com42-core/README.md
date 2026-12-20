# com42-core

The portable COM42 client (calls and chats) for Windows, Linux, Android and the web. It matches the Mac app
(`Sources/COM42`) and the iPhone/iPad app (`ios/OFF42/Views/Suite/Com*.swift`): the same `comstore.json`, the same
relay protocol on `https://com.off42.cc` (server/com42-relay), the same join links and the same Dannie ID sign-in.
Desktop apps (egui/Win32), UniFFI (`off42-mobile`) and wasm (`off42-wasm`) bindings are built on top of it; the
public model types are plain serde records (String, Vec, i64, bool, Option, enums) without lifetimes.

## Modules

| Module | What it does |
| --- | --- |
| `model` | Rooms, messages, reactions, delivery states, relay settings, presence, call events, calls history. Re-exported at the crate root. |
| `store` | `ComStore`: one device's rooms and messages in `comstore.json` (Mac/iOS format) plus `Files/`, atomic writes, relay merge, unread counts. |
| `links` | New room slugs and secrets, invite links, `com42://` deep links, parsing any of them, the call page URL. |
| `relay` | `relay::api`: every relay request and answer as pure functions (usable from wasm with `fetch`). `relay::RelayClient` (feature `net`): HTTPS client and the Mac/iOS chat sync. |
| `account` | Dannie ID sign-in on login.dannie.cc: PKCE, loopback redirect listener, token exchange/refresh/logout, profile and token storage, "Account & contacts" and account deletion URLs. |
| `interchange` | Chat export (text, HTML, JSON), JSON import, call invitations (.ics), invitation summaries, which OFF42 app opens an attachment. |
| `calllog` | Call event texts in all 20 shipped languages plus the relay's own Russian texts; the calls history. |

## Public API

Crate root: `ComError` (`Io`, `Json`, `Http { status, message }`, `Relay`, `Network`, `Timeout`, `Auth`, `StateMismatch`,
`Cancelled`, `NotSignedIn`, `FileTooLarge { size, limit }`, `NotFound`, `InvalidInput`), `ComStore`, `MergeResult`,
`MessageDraft`, all `model` types, and the helpers `percent_encode`, `percent_decode`, `parse_query`, `build_query`,
`html_escape`, `now_ms`, `utc_hhmm`.

**model**: `RoomKind { Channel, Direct, Meeting, Saved }`, `DeliveryStatus { Pending, Sent, Delivered, Read }`
(`as_str`, `parse`), `Reaction { emoji, actors }`, `ChatMessage` (`id, room_id, sender, sender_id, body,
timestamp_iso, is_system, reply_to_id, reply_preview, attachment_name, file_id, file_size, local_file_path,
delivery_status, reactions, deleted, received_at_ms`; `preview`, `has_file`), `Room` (`id, slug, title, kind,
participants, host_token, peer_user_id, last_message_preview, last_message_time, unread_count`), `ServerConfig`
(`public_base_url, sfu_ws_url, display_name, my_phone, my_username, my_user_id, my_phone_hash,
always_relay_when_offline`; `base_url`, `relay_user_id`), `Receipt`, `Presence { user_id, online, last_seen, in_call }`,
`CallEventType { Ring, Accept, Decline, Cancel, Other }` (`from_relay`), `CallEvent { id, event_type, raw_type,
from_user_id, from_name, to_user_id, room_slug, audio_only, quick_text, created_at }`, `CallInviteResult { call_id,
target_online, target_busy }`, `CallResponse { Accept, Decline, Cancel, Busy }` (`as_str`), `CallLogKind
{ MissedVoice, MissedVideo, Ended, Joined, Left }`, `CallLogEntry` (`is_missed`), `RoomSummary`.

**store**: `STORE_FILE`, `FILES_DIR`, `ComStore::open(dir)`, `save`, `dir`, `store_path`, `files_dir`, `set_config`
(and the public field `config`), `rooms`, `room`, `room_by_slug`, `ensure_room(slug, title, kind, as_host)`,
`create_quick_meeting(title)`, `ensure_saved_messages_room(title)`, `open_direct_chat(peer_user_id, peer_name,
fallback_slug)`, `rename_room`, `delete_room`, `mark_read`, `total_unread`, `messages`, `messages_for`, `message`,
`add_message(room_slug, MessageDraft)`, `merge_remote(room_id, messages, receipts)`, `set_delivery_status`,
`set_local_file_path`, `set_reactions`, `toggle_reaction`, `mark_deleted`, `remove_message`, `save_local_file_copy`,
`save_downloaded_file`, `apply_profile(user_id, display_name)`, `call_log`, `import_archive`; free functions
`reply_preview_of`, `is_from_other`.

**links**: `DEFAULT_BASE_URL`, `DEEP_LINK_SCHEME`, `new_call_slug`, `new_host_token`, `new_file_id`,
`new_message_id`, `room_id_for_slug`, `sanitize_slug`, `relay_slug`, `direct_slug`, `saved_slug`, `invite_link`,
`deep_link`, `parse_invite_slug`, `meeting_link_in`, `join_link_in_text`, `CallPageOptions { display_name,
audio_only, calling_name, autojoin, room_token }`, `call_page_url(base_url, room, options)` (host key and room token
in the fragment `#hk=…&rt=…`).

**relay::api** (always available; relay of 2026-12-20, `server/com42-relay/API.md`): `RELAY_FILE_LIMIT`,
`ROOM_TOKEN_PREFIX` (`rt1.`), `ROOM_TOKEN_RENEW_MS`, `RelayRequest { method, path, body }` (`url`, `auth`),
`RequestAuth { None, Account, Room(slug) }` / `request_auth(path)`, `is_room_token`, `normalize_dncc_id`,
`OutgoingMessage` (`from_message`; no sender id: the relay takes it from the credential), request builders
`room_token(slug, name, host_key, previous)`, `create_room(slug, host_key, host_name, waiting_room)` (sends `hostKey`),
`poll`, `send`, `upload_file`, `download_file`, `ack(slug, ids, status)`, `react(slug, id, emoji)`, `delete_message`,
`members`, `room_host_action(slug, RoomHostAction::{Remove, Ban, Unban}, member_id)`, `room_host_action_by_peer`,
`moderate`, `kick_participant`, `room_summary`, `room_summaries`, `ice`, `health`, `heartbeat()`,
`sync_identity(display_name)`, `unlink_identity()`, `lookup(dncc_id)` (exact `DN-…` only), `presence`, `in_call`,
`call_invite(to, slug, audio_only, from_name)`, `call_respond(call_id, action, quick_text)`, `events`; answer parsers
`error_message`, `is_credential_error`, `parse_room_token` (`RoomToken`), `parse_create_room` (`CreatedRoom`),
`parse_messages`, `parse_poll` (`PollResult`, with `is_host`), `parse_send`, `parse_upload`, `parse_download`
(`RelayFile`), `parse_ack`, `parse_react`, `parse_members` (`RoomMembers`, `RoomMember`, `RoomBan`),
`parse_room_host_action` (`RoomHostResult`), `parse_presence`, `parse_sync_identity` (`RelayUser`), `parse_heartbeat`,
`parse_unlink`, `parse_lookup` (`DirectoryMatch`), `parse_call_invite`, `parse_events`, `parse_room_summary`,
`parse_room_summaries`, `parse_moderate`, `parse_ok`.

**relay** (feature `net`): `RelayClient::new(base_url)` (20 s timeout, 120 s for files), `with_timeouts`, `base_url`,
`set_access_token` (refuses room tokens), `is_signed_in`, `set_display_name`, `set_host_key`, `remember_room(room,
name)`, `forget_room_tokens` (sign-out), `room_token`/`renew_room_token`/`cached_room_token`,
`call_page_credentials(slug)` → `CallPageCredentials { host_key, room_token }`, `execute` (picks the credential per
endpoint, renews a room token once after 401 `token_expired`/`invalid_token`), `execute_as`, `heartbeat`,
`sync_identity`, `unlink_identity`, `lookup`, `presence`, `set_in_call`, `call_invite`, `call_respond`, `events`,
`room_summaries`, `create_room` → `CreatedRoom`, `room_summary`, `poll`, `send_message`, `upload_file`,
`download_file`, `ack`, `react`, `delete_message`, `members`, `room_host_action`, `remove_member`, `ban_member`,
`unban_member`, `moderate`, `kick_participant`, `my_member_id`, `send_stored(store, message_id)`,
`send_stored_file(store, message_id)` (Saved Messages are not sent), `sync_room(store, room_id)` → `SyncOutcome {
active_call_peers, closed, new_message_ids, updated_message_ids, acked_message_ids, downloaded, download_errors }`.
Clones share host keys and room tokens: keep one client per device.

**account**: `ISSUER`, `CLIENT_ID` (`off42`), `SCOPE`, `KC_ACTION_ACCOUNT_CONTACTS` (`dncc-passport`),
`KC_ACTION_DELETE_ACCOUNT` (`zp-delete-account`), `PROFILE_FILE`, `TOKENS_FILE`, `DEFAULT_SIGN_IN_TIMEOUT`,
`OidcEndpoints` (`for_issuer`, `production`), `Pkce` (`generate`), `pkce_challenge`, `random_state`,
`loopback_redirect_uri`, `authorize_url`, `account_contacts_url`, `delete_account_url`, `code_exchange_form`,
`refresh_form`, `logout_form`, `Tokens` (`expires_within`), `parse_token_response`, `IdClaims`, `decode_jwt_claims`,
`decode_id_claims`, `Profile { user_id, dncc_id, display_name, calls_allowed }`, `profile_from_claims`, trait
`TokenStore { load, save, clear }`, `FileTokenStore`, `MemoryTokenStore`, `Account` (`open`, `open_with_file_tokens`,
`profile`, `tokens`, `access_token`, `is_signed_in`, `needs_refresh`, `apply_tokens`, `sign_out`, `relay_identity`),
`CallbackPage` (`html`), `LoopbackListener` (`bind`, `port`, `redirect_uri`, `wait_for_code`,
`wait_for_code_cancellable`), `SignInSession` (`start`, `start_with`, `redirect_uri`, `wait_for_code`,
`exchange_form`); with `net`: `TokenClient` (`production`, `new`, `exchange_code`, `refresh`, `logout`, `complete`,
`refresh_if_needed`).

**interchange**: `ARCHIVE_FORMAT`, `ARCHIVE_VERSION`, `ExportOptions { base_url, lang }`, `export_text`,
`export_html`, `export_json`, `import_json` → `ChatArchive { room, messages }`, `safe_file_name`, `CallEventDraft`
(`for_room`, `end`, `notes`), `call_event_ics`, `IcsSummary`, `parse_ics_summary`, `off42_app_for_extension`.

**calllog**: `SystemTextMatch`, `match_system_text`, `system_text_template`, `display_system_text`, `build_call_log`.

## Typical use

```rust
let mut store = ComStore::open(data_dir)?;                       // %APPDATA%\COM42, ~/.local/share/COM42, …
let mut account = Account::open_with_file_tokens(data_dir)?;     // or Account::open(dir, Box::new(MyKeychain))
let mut relay = RelayClient::new(&store.config.base_url());
relay.set_access_token(account.access_token());

// Sign in: the host opens session.authorize_url in the default browser.
let session = SignInSession::start(None)?;
open_in_browser(&session.authorize_url);
let profile = TokenClient::production().complete(&session, &mut account, DEFAULT_SIGN_IN_TIMEOUT, &localized_page)?;
store.apply_profile(&profile.user_id, &profile.display_name)?;

// A call by link, then the chat.
let room = store.create_quick_meeting(None)?;
relay.create_room(&room.slug, room.host_token.as_deref().unwrap(), &store.config.display_name, true)?;
let invite = links::invite_link(&store.config.base_url(), &room.slug);     // share this
let m = store.add_message(&room.slug, MessageDraft { body: "Hi".into(), ..Default::default() })?;
relay.send_stored(&mut store, &m.id)?;
relay.sync_room(&mut store, &room.id)?;                                    // every few seconds while open
```

"Account & contacts" and account deletion: `SignInSession::start(Some(KC_ACTION_ACCOUNT_CONTACTS))` /
`Some(KC_ACTION_DELETE_ACCOUNT)`, open its URL, then `complete` as above (after deletion, `account.sign_out()`).
These pages and all email/phone/password handling are on login.dannie.cc; this crate has no such forms. In UI text the
page is called "Account & contacts".

## Stored files

All in the folder the host passes (`ComStore::open`, `Account::open*`):

* `comstore.json`: `{config, rooms, messages}` with the Mac/iOS keys (`publicBaseURL`, `timestampISO`, `roomId`,
  reactions as `{emoji: [names]}` …). Fields this crate adds (`unreadCount`, `deleted`, `receivedAtMs`) are optional
  and ignored by the Swift apps. Written atomically (temporary file, fsync, rename); a damaged file is reported, never
  overwritten on open.
* `Files/<fileId>-<name>`: attachments sent or received (the Mac/iOS folder name; path separators and leading dots in
  names are neutralised).
* `account.json`: only `userId` (OIDC `sub`), `dnccId`, `displayName`, `callsAllowed`, like iOS. No email, phone or
  token.
* `tokens.json` (`FileTokenStore`): access, refresh and ID token plus expiry, mode 0600 on Unix, per-user ACL of the
  app data folder on Windows. Hosts with an OS keychain implement `TokenStore` instead (Windows Credential Manager,
  Android Keystore, Secret Service); iOS and the Mac use the Keychain item `cc.off42.account`.

## Features

* `net` (default): `RelayClient`, `TokenClient`, `SyncOutcome` over ureq 3 + rustls with the *ring* provider and the
  webpki (Mozilla) root store, no gzip. ring needs a C compiler for the target (mingw-w64 for `x86_64-pc-windows-gnu`,
  the NDK clang for Android). rustls marks its ring provider as deprecated because it lacks post-quantum key exchange;
  it is used deliberately to avoid aws-lc-sys's CMake/NASM toolchains.
* Without `net` (`--no-default-features`) everything else builds, including for `wasm32-unknown-unknown`, where a web
  host sends `relay::api` requests itself. On wasm32 `now_ms()` returns 0 (no clock in `std`): pass times explicitly
  (`MessageDraft.time`); the loopback listener and file storage do not work in a browser.

## Privacy: what goes where

* Relay (com.off42.cc): the access token as `Authorization: Bearer` when signed in (the relay reads `sub`, `dncc_id`
  and the name from it; `sync-dnn` sends only the display name), otherwise per-room tokens; room slugs, the host key
  of rooms this device organises (the relay keeps only its hash), messages and files sent to a room, receipts,
  reactions and deletions. Address books, contacts, contact hashes, email addresses and phone numbers are never sent;
  directory lookup is by exact Dannie ID. Saved Messages stay on the device. A message is purged from the relay once
  every recipient has acknowledged it.
* login.dannie.cc: the browser sign-in (PKCE S256, random `state`), the code exchange, refresh and logout. Country
  restrictions are enforced there, not here.
* The call page URL (`call_page_url`) carries the host key and a room token in its fragment (`#hk=…&rt=…`, kept by the
  page in its tab, not sent to servers): open it, never share it; share `invite_link`. The account access token never
  goes into a URL (app WebViews may set `window.COM42_BEARER`).

## Limits

* Calls: there is no native WebRTC in this crate. Desktop hosts open `call_page_url(...)` in the default browser (the
  relay's call page runs the call); the Mac/iOS native in-app call controls have no equivalent here. Android can host
  the same page in a WebView.
* Incoming calls are polled (`RelayClient::events`, every 2–3 s while signed in); there is no push.
* The relay keeps files up to 8 MiB and at most 300 messages per room; anything not yet delivered when it is purged
  is lost for that recipient.
* Room tokens last 12 hours; a guest's identity (`g:<id>`) lives as long as the device keeps renewing its token in
  memory: after a restart a guest is a new member of the room.
* Message times are `HH:mm` labels (UTC from the relay) as on Mac/iOS; there is no full date per message on the relay.
* ID token signatures are not verified (the token comes directly from the token endpoint over TLS); the relay
  validates access tokens.
* Tests use local fakes of the relay and the token endpoint; `live_relay_tls` (ignored by default) checks TLS against
  the real relay with a read-only `GET /api/health`. The fake checks access tokens by claims (issuer, expiry, `typ`,
  `azp`) only: RS256 signatures and the real JWKS are not exercised.
