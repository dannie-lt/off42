# COM42 relay API (com.off42.cc)

Version of 2026-12-20, replacing the API with its own sign-in (`/api/auth/*`, `/api/account/*`, `/api/users/register`,
`/api/users/match-contacts`), which now answer 404. What is stored and for how long: [README.md](README.md). All
limits and durations are constants in `src/constants.js`.

## Conventions

- JSON in and out (`Content-Type: application/json`). Bodies that are missing or not a JSON object are read as `{}`.
- Success: HTTP 200 with `"ok": true` (except the call page and `/api/ice`, which has no `ok`).
- Failure: `{"ok": false, "error": "<code>"}` with the HTTP status below. 429 adds `Retry-After` (seconds) where known;
  401 adds `WWW-Authenticate: Bearer error="<code>"`.
- Ids: an **account id** (`userId`) is the login.dannie.cc `sub` (lower-case UUID). A **guest id** is `g:<random>`.
  A member id in room answers is the account id for accounts and the guest id for guests.
- Room slug: `[a-zA-Z0-9_-]`, at most 80 characters (other characters are removed). Special slugs:
  `dm-<subA>-<subB>` (direct messages) admits only those two accounts; `saved-<sub>` only that account.
- Browser origins: only `https://com.off42.cc`, `https://off42.cc`, `https://www.off42.cc` (and `ALLOWED_ORIGINS`) are
  answered with CORS headers. Any `/api/` request carrying another `Origin` gets **403 `origin_not_allowed`**. Native
  clients must not send an `Origin` header.

## Credentials

Every endpoint except `/`, `/join/*`, `/api/health`, `POST /api/room/<slug>/token` and an unauthenticated
`POST /api/room/<slug>/create` needs `Authorization: Bearer <token>`, where the token is one of:

### 1. Account access token (login.dannie.cc)

The OIDC **access token** of client `off42` from `https://login.dannie.cc/realms/projects` (Authorization Code + PKCE).
Checked: JWS `alg` RS256 or ES256 with a `kid` from the realm JWKS; `iss` = the issuer; `typ` = `Bearer`; `azp` = `off42`;
`exp` (+60 s skew) not passed; `nbf`/`iat` not in the future (−60 s); `sub` = `[A-Za-z0-9_-]{1,64}`. Used claims:
`sub` (account id), `dncc_id` (Dannie ID `DN-XXXXXXXXXX`), `name` (or `given_name` + `family_name`).

Access tokens live 5 minutes: refresh them with the refresh token (`grant_type=refresh_token`, `client_id=off42`)
about a minute before `exp`, and on a 401 `token_expired`.

Errors (all 401 unless noted): `missing_token`; `token_expired`; `wrong_audience` (another `azp`); `invalid_token`
for everything else (malformed, other `alg`, bad signature, unknown key, other issuer, `nbf`/`iat` in the future, not
`typ` Bearer — ID and refresh tokens —, bad `sub`); 503 `jwks_unavailable` (login.dannie.cc keys could not be fetched and
none are cached).

### 2. Room token (issued by the relay)

`rt1.<base64url(payload)>.<base64url(HMAC-SHA256)>`, payload `{"r": slug, "p": principal, "n": name, "iat": ms, "exp": ms}`,
`p` = `u:<sub>` or `g:<id>`. Valid **12 hours**, only for the room `r`. Clients treat it as opaque, keep it in memory
(the call page: `sessionStorage`), renew it about an hour before `expiresAt` by calling `/token` again with it, and on
a 401 fetch a new one once.

Errors: 401 `invalid_token` (malformed or bad signature), 401 `token_expired`, 403 `wrong_room`;
503 `room_tokens_unavailable` (no `ROOM_TOKEN_SECRET` on the server).

### Who may call what

| Endpoint group | Account token | Room token |
| --- | --- | --- |
| `/api/users/*`, `/api/rooms/summaries` | yes | no → 401 `account_required` |
| `/api/room/<slug>/*` | yes (as `u:<sub>`) | yes, for that slug only |
| `/api/ice` | yes | yes, with `?room=<slug>` |

### Room access

Inside a room every request first checks: private room (`dm-`/`saved-`) and caller not one of its accounts → 403
`not_a_member`; caller banned → 403 `banned`. Otherwise the caller becomes (or stays) a **member**: members when a
message is sent are its intended recipients. The **host** (organizer) is the room's creator principal: the first caller
of `create` or `token` with a `hostKey` (or, if nobody registered the room, the first to `join` the call). Private rooms
have no host.

## Public endpoints

### `GET /` and `GET /join/<slug>`
The call page (HTML). Fragment parameters, never sent to a server: `#hk=<hostKey>` (organizer), `#rt=<roomToken>`.
Query parameters: `audio=1`, `embed=1`, `autojoin=1`, `name=<display name>`, `calling=<name>`. The legacy
`?hostToken=` is still read as the host key. In apps' WebViews a signed-in account's access token is provided as the
global `window.COM42_BEARER` (document-start user script); the page exchanges it for a room token.

### `GET /api/health`
`{"ok": true}`.

### `GET /api/ice[?room=<slug>]`  — account token, or room token with `room`
`{"iceServers": [...], "turnEnabled": bool}` — Cloudflare TURN credentials (12 h) when configured, else STUN only. At most 120 requests in 10 minutes from one address get TURN.

## Directory, presence and calls — account token only

All under `/api/users/`. Unknown actions → 404 `not_found` (checked before the token).

| Method, path | Body / query | Answer |
| --- | --- | --- |
| `POST sync-dnn` | `{"displayName"?: string}` — used only when the token has no name | `{"ok", "user": {"userId", "dnccId", "displayName"}}`. Creates/refreshes the caller's directory entry from the token. Call after sign-in and on app start. |
| `POST unlink-dnn` | `{}` | `{"ok", "removed": bool}`. Deletes the caller's entry (sign-out, account deletion). |
| `POST heartbeat` | `{}` | `{"ok", "registered": bool}`. Marks the caller online (45 s). |
| `GET lookup?q=<DN-XXXXXXXXXX>` | `DN-` (hyphen optional, spaces ignored) + exactly 10 digits | `{"ok", "matches": [{"userId", "dnccId", "displayName", "online"}]}` — at most one; `[]` for anything else (no email, phone or name search). 20 per 10 min per account → 429 `rate_limited`. |
| `POST presence` | `{"userIds": [sub, …]}` (≤ 200) | `{"ok", "presence": {sub: {"online": bool, "inCall": bool}}}` |
| `POST in-call` | `{"roomSlug": slug \| ""}` | `{"ok"}`. Sets/clears the caller's busy flag (expires after 60 s without refresh). |
| `POST call-invite` | `{"toUserId": sub, "roomSlug": slug, "audioOnly"?: bool (default true), "fromName"?: string}` | `{"ok", "callId", "targetOnline", "targetBusy"}`. Rings the callee for 45 s. 400 `bad_request` (missing fields or calling oneself); 30 per 10 min → 429 `rate_limited`. The caller name comes from the token (else directory, else `fromName`). |
| `POST call-respond` | `{"callId", "action", "quickText"?: string (≤ 160)}` | `{"ok"}`. `action`: `accept`, `decline`, `busy`, `quick_reply` — callee only; `cancel` — caller only; otherwise 403 `forbidden`. Unknown or expired call → 404 `unknown_call`. Stops the ring and sends `call_<action>` to the other person. |
| `GET events?inCall=<slug>` | `inCall` optional: refreshes the busy flag | `{"ok", "events": [...]}`. Ring: `{"id": callId, "type": "call_ring", "fromUserId", "fromName", "toUserId", "roomSlug", "audioOnly", "createdAt"}` (repeated on each poll until answered or 45 s). Answer: `{"id", "type": "call_accept" \| "call_decline" \| "call_busy" \| "call_quick_reply" \| "call_cancel", "fromUserId", "roomSlug", "quickText", "createdAt"}` (delivered once). Also marks the caller online. |

### `POST /api/rooms/summaries` — account token only
Body `{"slugs": [slug, …]}` (≤ 60). Answer `{"ok", "summaries": {slug: {"activeCallPeers", "messageCount",
"lastMessage": {"sender", "body", "timestampISO"} | null}}}` — only rooms where the caller is a member and not banned.

## Rooms — `/api/room/<slug>/<action>`

### `POST token` — no credential, or an account token
Body `{"name"?: string, "hostKey"?: string, "roomToken"?: string}`. Answer
`{"ok", "token": "rt1…", "expiresAt": ms, "principal": memberId, "isHost": bool}`.
Who the token is for: the account (if an account token is sent); else the holder of a still valid `roomToken` for this
room; else the room's creator if `hostKey` matches; else a **new guest**. With a `hostKey`, an unowned room is claimed
by that principal. 30 per 10 min per IP address and room → 429 `rate_limited`; 403 `banned` / `not_a_member`.

### `POST create` — no credential, an account token or a room token
Body `{"hostKey"?: string (≤ 200; legacy name "hostToken"), "hostName"?: string, "waitingRoom"?: bool, "name"?: string}`.
The first caller becomes the host and the host key's SHA-256 is stored. The host may change `waitingRoom` (default
true) and `hostName` by calling it again. Answer `{"ok", "isHost", "waitingRoom"}`, plus `"roomToken"` and `"expiresAt"`
when called without a credential (a guest organizer). Private rooms: never owned.

### Chat

A declined person, and in a room where someone was declined or a guest was banned also a new guest not yet let into the
call, gets 403 `not_admitted` from every action below and from `GET members`, and an empty `messages` from `poll`.
Being admitted to the call opens the chat.

| Action | Who | Body | Answer / errors |
| --- | --- | --- | --- |
| `POST send` | any member | `{"id"?: string (client id, `[A-Za-z0-9_-]` ≤ 64), "body"?: string (≤ 4000), "sender"?: name used only if the credential has none, "replyToId"?, "replyPreview"? (≤ 120), "attachmentName"?, "fileId"?: id of the caller's own uploaded, unattached file}` | `{"ok", "message": Message}`. Sender and sender id come from the credential. Re-sending the same id by the same sender returns the stored message; another sender's id → 409 `id_taken`. 400 `empty_message`, `bad_id`, `unknown_file`. |
| `POST ack` | recipients | `{"messageIds": [id, …] (≤ 500), "status": "delivered" \| "read"}` | `{"ok", "status", "purgedCount"}`. Ids the caller is not a recipient of are ignored. The message (and its file) is deleted once **every** intended recipient has acked at least `delivered`. |
| `POST react` | members who can see the message | `{"messageId", "emoji" (≤ 16)}` | `{"ok", "reactions": {emoji: [name, …]}}` — toggles the caller's reaction. 404 `not_found`, 400 `bad_request`. |
| `POST delete-msg` | the author or the host | `{"messageId"}` | `{"ok"}`; deletes message, file and receipt. 404 `not_found`, 403 `forbidden`. |
| `POST file` | any member | `{"fileId"?: id, "fileName", "mimeType", "dataBase64"}` | `{"ok", "fileId", "sizeBytes"}`. ≤ 8 MiB decoded → else 413 `file_too_large`; 413 `room_storage_full` when the room's files reach 512 MiB; 400 `empty_file`; reusing someone else's or an attached file id → 409 `id_taken`. Attach it with `send` within 24 h or it is deleted. |
| `GET file/<fileId>` | the uploader and the message's recipients | — | `{"ok", "fileId", "fileName", "mimeType", "dataBase64"}`; anyone else 404 `not_found`. |
| `GET poll?chatOnly=1` | any member | — | `{"ok", "status": "chat", "activeCallPeers", "messages": [Message \| SystemNote], "receipts": {id: "sent" \| "delivered" \| "read"} (the caller's own messages), "closed", "isHost"}` |

**Message**: `{"id", "sender", "senderId": memberId, "senderKind": "user" | "guest", "body", "timestampISO": "HH:MM" (UTC),
"createdAt": ms, "expiresAt": ms, "isSystem": false, "replyToId", "replyPreview", "attachmentName", "fileId",
"fileSize", "deliveryStatus", "reactions": {emoji: [name, …]}}`. Each member sees only messages addressed to them and
their own.

**SystemNote** (memory only, 2 h): `{"id", "sender": "COM42", "isSystem": true, "code", "names": [string], "body":
English text, "timestampISO", "createdAt"}`. Codes: `joined`, `host_joined`, `left`, `host_left`, `call_ended`,
`ended_for_all`, `admitted`, `admitted_all` (names: actor, count), `declined`, `kicked` (actor, target),
`removed_from_room`, `banned`. Clients should localize by `code`/`names`.

### Members and moderation of the room

| Action | Who | Body | Answer |
| --- | --- | --- | --- |
| `GET members` | any member | — | `{"ok", "isHost", "hostId", "members": [{"id", "kind", "name", "isHost"}], "bans": [{"id", "name", "at"}] (host only, else [])}` |
| `POST remove` | host | `{"target": memberId}` or `{"targetPeerId": peerId}` | `{"ok", "removed": memberId}` — removed from the chat and the call, no longer a recipient; may come back through the link. |
| `POST ban` | host | same | `{"ok", "banned": memberId, "waitingRoom"}` — removed and refused afterwards (tokens, posting, joining, files). Banning a guest also turns the waiting room on: a guest can return as a new guest by the link. |
| `POST unban` | host | same | `{"ok"}` |

Errors: 403 `host_only`, 400 `unknown_target`, 400 `cannot_target_self`.

### Live call

Peers are identified by a client-chosen `peerId` (`[A-Za-z0-9_-]` ≤ 64) bound to the caller's principal on `join`;
every action naming a peer as "own" (`peerId`, `from`, `actorId`) must be one of the caller's peers.

| Action | Body | Answer / rules |
| --- | --- | --- |
| `POST join` | `{"peerId", "sender"?: name, "micMuted"?, "camOff"?}` | `{"ok", "status": "admitted", "peers": [Peer], "waiting": [Waiting] (moderators), "hostPeerId", "isHost", "waitingRoom"}` or `{"ok", "status": "waiting", "hostPresent", "hostName", "waitingRoom"}`. Non-hosts wait while the waiting room is on or the host has not yet arrived. Joining again with the same `peerId` resumes the place in the call. A room whose guest creator registered no host key and has been away for 2 minutes gets the next person as host when the call is empty. 409 `peer_taken`, 400 `bad_peer`. |
| `GET poll?peerId=<id>&ack=<n>` (alias `GET state`) | — | `ack` (optional): `n` of the last signal handled, 0 at first; signals are then repeated until confirmed. `strokes` (optional): the `strokesRev` last seen; the drawing is sent only when it differs. Without it they are sent once. `status` `admitted`: `{"peers", "lost": [peerId] (silent for 12-72 s, their media may still flow), "waiting", "hostPeerId", "isHost", "waitingRoom", "signals": [Signal], "messages", "strokes", "drawLocked", "closed"}`; `waiting`; `rejected`; `removed` (with pending `signals`; `ended` when the call was ended for everyone). An admitted person dropped without leaving may `join` again within 10 minutes without approval. Keeps the peer alive (dropped after 12 s without polls; waiting after 15 s). 403 `not_your_peer`. |
| `POST status` | `{"peerId", "sharingScreen"?, "micMuted"?, "camOff"?}` | `{"ok"}`; 403 `not_your_peer` |
| `POST signal` | `{"id"?: string (a repeat with the same id is ignored), "from": ownPeerId, "to": peerId, "type": "offer" \| "answer" \| "ice" \| "reaction" \| "renew" (asks for a new offer), "payload": string (≤ 64000)}` | `{"ok"}`; 403 `not_your_peer`, 400 `bad_signal` |
| `POST leave` | `{"peerId", "endForAll"?: bool}` | `{"ok", "hostPeerId"}`; `endForAll` only by the host (or anyone when the host is not in the call) |
| `POST admit` | `{"actorId": ownPeerId, "targetId", "allow"?: bool (default true)}` or `{"actorId", "admitAll": true}` | `{"ok"}` / `{"ok", "admitted": n}`; 403 `host_only`, 404 `not_waiting` |
| `POST waiting-room` | `{"actorId", "enabled": bool}` | `{"ok", "waitingRoom"}`; 403 `host_only` |
| `POST moderate` | `{"actorId", "targetId", "action": "kick" \| "force_mute" \| "stop_share" \| "draw_off" \| "draw_on"}`, or for everyone but moderators `{"actorId", "action": "draw_lock" \| "draw_unlock"}` | `{"ok"}`; 403 `host_only` (nobody but the host may act on the host), 404 `not_found`, 400 `unknown_action` |
| `POST annotate` | `{"stroke": {"id", "x1", "y1", "x2", "y2", "color", "width"}}` or `{"strokes": [stroke]}` or `{"erase": [strokeId]}` or `{"clear": true}`. Strokes have no owner. | `{"ok"}`; 403 `not_in_call`, `draw_disabled`. The relay also clears strokes when a presenter's `status` turns `sharingScreen` off or carries `newSource: true`. |

Call moderators (`admit`, `waiting-room`, `moderate`): the host's own peer; when the host is not in the call, any
admitted peer (equal rights).

**Peer** `{"peerId", "name", "lastSeen", "sharingScreen", "micMuted", "camOff", "isHost", "canDraw"}`;
**Waiting** `{"peerId", "name", "lastSeen", "requestedAt"}`;
**Signal** `{"n" (grows), "from", "to", "type", "payload"}` — types also include `kicked` (removed/banned/kicked; payload `{"by"}`),
`force_mute`, `stop_share`, `room_closed`.

## Changes for clients of the previous API

- Remove all `/api/auth/*`, `/api/account/*`, `/api/users/register`, `/api/users/match-contacts` use. Sign in only via
  login.dannie.cc and send its access token.
- Remove `userId`, `actorId` (as an account id), `fromUserId`, `actorName`-as-identity and `hostToken` query
  parameters from requests: identity comes from the credential. `send` no longer takes `senderId`; `ack`, `react`,
  `call-respond`, `in-call`, `events`, `heartbeat`, `unlink-dnn` no longer take `userId`; `call-invite` no longer takes
  `fromUserId`; `call-respond` no longer takes `toUserId`.
- `sync-dnn`: the relay ignores `userId`, `dnccId`, email, phone and hashes in the body.
- `lookup` answers `userId`, `dnccId`, `displayName`, `online` (no `primaryEmail`), only for `DN-` ids.
- Rooms: get a room token (`POST token`, or `create` without a credential) when not signed in; pass the host key in
  `create`/`token` instead of `hostToken`.
- `/api/room//…` (empty slug) no longer maps to `general`: 404.
