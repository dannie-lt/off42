# COM42 relay (com.off42.cc)

Cloudflare Worker with two Durable Object classes:

- **UserDirectory** (one global object): the COM42 directory of signed-in OFF42 accounts, presence, "in a call"
  flags and direct-call invitations.
- **CallRoom** (one object per room slug): the room's chat relay (messages and files until their recipients have them),
  membership and bans, and the live call (peers, waiting room, WebRTC signalling, annotations).

The Worker also serves the call page `web/com42-guest/index.html` at `/` and `/join/<slug>`.

The endpoint reference is [API.md](API.md).

## Sign-in

The relay has **no sign-in, password, OTP, email, phone or account system of its own**. People sign in only on
login.dannie.cc (`https://login.dannie.cc/realms/projects`, browser OIDC Authorization Code + PKCE, client `off42`),
and the apps send the login.dannie.cc **access token** as `Authorization: Bearer …`. The relay verifies it on every
request: RS256/ES256 signature by a key of the realm JWKS (`…/protocol/openid-connect/certs`, cached 10 minutes,
refetched at most every 30 s for an unknown `kid`), `iss` equal to the issuer, `typ` = `Bearer` (ID and refresh tokens
are refused), `azp` = `off42`, `exp`/`nbf`/`iat` with 60 s clock skew. Accounts are identified by `sub`; the Dannie ID
(`dncc_id`) and the display name come from the token's claims.

People **without an account** (guests opening an invitation link) get a **room token**: an HMAC-SHA256-signed token
issued by the relay for one room, valid 12 hours (`ROOM_TOKEN_SECRET`). A room's organizer is the first caller who
registers it (account or guest); a random **host key** chosen by the organizer's app (only its SHA-256 is stored) gives
the organizer's identity back to that app and to its call page.

Account deletion, contact changes and everything else about the account happen on login.dannie.cc
("Account & contacts", `kc_action=dncc-passport`; deletion `kc_action=zp-delete-account`).

## What the relay stores, and for how long

| Data | Where | Kept |
| --- | --- | --- |
| Directory entry: account `sub`, Dannie ID (`DN-XXXXXXXXXX`), display name, last seen | UserDirectory storage | until the user removes it (`unlink-dnn`, done by the apps on sign-out/account deletion) or **180 days** without the app being used |
| Presence, "in a call", call invitations, rate-limit counters | memory only | online = seen in the last 45 s; in-call flag 60 s; an unanswered ring **45 s**; answers to a ring 45 s |
| Chat message (text, sender's `sub` or guest id and name, reply preview, reactions) | CallRoom storage | until **every intended recipient** has acknowledged it (delivered/read); at most **30 days**; at most **300** messages per room (older ones are evicted) |
| File attached to a message (≤ 8 MB) | CallRoom storage | deleted together with its message (all acks, author/organizer deletion, 30-day expiry or eviction); a file never attached to a message after **24 hours** |
| Delivery receipts (sent/delivered/read per message id) | CallRoom storage | 30 days after their last change |
| Room: organizer (`sub` or guest id), SHA-256 of the host key, waiting-room setting, members (`sub`/guest id and name), bans | CallRoom storage | the whole room is deleted after **30 days** without any request from any member; a guest member drops out 12 hours after its last request |
| System notes ("X joined the call") | memory only | 2 hours, at most 50 |
| Live call: peers (peer id, `sub`/guest id, name, microphone/camera/screen flags), drawing rights, people who lost the connection | CallRoom storage, so that a restart of the relay does not end the call | rewritten on every change and every 30 s; not resumed when older than 90 s; the last record stays until the next call or the deletion of the room |
| Waiting room, WebRTC signals, annotation strokes | memory only | while the call lasts (a peer that stops polling for 12 s is dropped) |

Intended recipients of a message are the room's members when it was sent, except the sender and banned people. A
direct-message room `dm-<subA>-<subB>` admits only those two accounts and Saved Messages `saved-<sub>` only its owner;
everything else is open to anyone holding the link, until the host turns someone away. A person declined at the door has
no chat, members list or files; after the first refusal or guest ban the same holds for every new guest whom nobody has
let into the call, because a guest can return under a new identity. Signed-in accounts that were not declined, people
who were already in the room and the host are not affected. A message sent while nobody else is in a room waits for the first
person who comes. Retention runs from Durable Object alarms; the values are constants in `src/constants.js`.

The relay never stores email addresses, phone numbers, phone/email hashes, address books, passwords or sessions. Data
left by the old relay (email accounts, OTP sessions, phone hashes, messages deleted by their first reader) is deleted
when each object is first used by this version: the directory on its first request, each room on its next request.
Rooms nobody opens again keep that old data until the owner removes it (see Deployment).

Lookups find a person only by their exact Dannie ID and answer `sub`, Dannie ID, name and online state — never
contacts. They are limited to 20 per 10 minutes per account; call invitations to 30 per 10 minutes; room tokens to 30
per 10 minutes per IP address and room.

## Configuration

| Name | Kind | Purpose |
| --- | --- | --- |
| `ROOM_TOKEN_SECRET` | secret, required | HMAC key for room tokens (at least 32 characters, e.g. `openssl rand -base64 48`). Without it guests cannot join and room tokens are refused (503). Rotating it ends every guest's current room token (they get a new one by reopening the link; a guest organizer is recognised again by the host key). |
| `CF_TURN_KEY_ID`, `CF_TURN_API_TOKEN` | secrets, optional | Cloudflare Realtime TURN key; `/api/ice` then returns TURN credentials (12 h) to callers with an account or a room token. Without them it returns STUN only. |
| `OIDC_ISSUER` | var, optional | Defaults to `https://login.dannie.cc/realms/projects`. |
| `OIDC_CLIENT_IDS` | var, optional | Comma-separated accepted `azp` values; default `off42`. |
| `OIDC_JWKS_URL` | var, optional | Defaults to `<issuer>/protocol/openid-connect/certs`. |
| `ALLOWED_ORIGINS` | var, optional | Extra browser origins for CORS (comma-separated). Built in: `https://com.off42.cc`, `https://off42.cc`, `https://www.off42.cc`. |

CORS: only those origins get `Access-Control-Allow-Origin` (echoed, never `*`); an API request from any other browser
origin is refused (403). The native apps send no `Origin`; the call page and the apps' WebViews load it from
com.off42.cc (same origin).

## Running locally

```sh
cd server/com42-relay
npm install
cp .dev.vars.example .dev.vars     # local ROOM_TOKEN_SECRET; never commit .dev.vars
npm test                           # vitest in the Workers runtime (Miniflare), fully offline
npm run dev                        # wrangler dev --local → http://localhost:8787/join/<room>
```

The tests sign tokens with local keys whose public half Miniflare serves at the realm's JWKS URL; they never reach
login.dannie.cc or com.off42.cc. Locally, guests (room tokens) work without network; signed-in requests need
login.dannie.cc's JWKS and a real access token.

## Deployment (the owner's step)

Nothing in this repository deploys. To publish:

1. `npx wrangler secret put ROOM_TOKEN_SECRET` (and, for TURN, `CF_TURN_KEY_ID`, `CF_TURN_API_TOKEN` if not set yet).
2. Optionally delete the old relay's secrets that are no longer used: `RESEND_API_KEY`, `AUTH_EMAIL_FROM`,
   `SMS_WEBHOOK_URL` (`npx wrangler secret delete …`).
3. `npm test`, then `npx wrangler deploy`.
4. Release the apps built against this API at the same time: the apps and the call page of the previous version send
   no tokens and stop working with this relay (and the new apps do not work with the old one).

The Durable Object classes and their names are unchanged, so no migration is needed. Messages and files queued on the
old relay at that moment are discarded when each room is next opened.
