# eml42-core

The portable mail engine of EML42, the OFF42 mail app, for Windows, Linux, Android and the web. It follows the
Mac (`Sources/EML42`) and iOS (`ios/OFF42/Views/Suite/Eml*.swift`) apps: the same provider table, mailbox kinds,
`Re:`/`Fwd:` subject rules, mboxrd exchange format and `mailstore.json` field names. Desktop (egui/Win32), UniFFI
(`off42-mobile`) and wasm (`off42-wasm`) bindings sit on top of this crate.

All calls are synchronous and blocking; hosts run network work on worker threads. Public model types are plain
data (`String`, `Vec`, integers, `bool`, `Option`), derive serde `Serialize`/`Deserialize` with camelCase field
names, and are `Send`. `MailStore` is `Send + Sync` but not internally locked: share it behind a `Mutex`.

## Modules

| module | contents |
|---|---|
| `mime` | MIME parser: folded headers, multipart trees (mixed/alternative/related/digest, nested, depth-limited), base64 / quoted-printable / 7bit / 8bit, charsets, attachments and inline parts |
| `encoding` | base64, quoted-printable, RFC 2047 encoded words (B/Q, any `encoding_rs` charset), RFC 2231 parameters, IMAP modified UTF-7 |
| `address` | RFC 5322 address lists: display names, quoting, encoded names, comments, groups |
| `date` | RFC 5322 / ISO 8601 dates ↔ unix seconds |
| `html` | HTML → plain text |
| `builder` | composing (`Draft` → RFC 5322 bytes), Reply / Reply All / Forward |
| `thread`, `search` | conversations and the search query language |
| `interchange` | `.eml` and `.mbox` (mboxrd) |
| `store` | `MailStore`, the on-disk store |
| `providers` | server settings of well-known providers |
| `net` (feature `net`) | IMAP and SMTP clients, store sync, outbox sending |

## Public API

Model (`eml42_core::*`):

- `Message` (`id, account_id, mailbox, uid, message_id, in_reply_to, references, from, sender, reply_to, to, cc,
  bcc, subject, date, date_header, text_body, html_body, attachments, flags, size, headers`);
  `Message::parse(&[u8]) -> Message`, `display_text()`, `snippet()`, `header(name)`, `summary()`.
- `MessageSummary` (index entry without bodies; `attachment_names`, `snippet`), `has_attachments()`.
- `Attachment { filename, mime_type, size, content_id, inline, data }`, `Header { name, value }`.
- `Address { name, email }`: `Address::parse`, `to_header`, `display_name`, `domain`; `parse_address_list`,
  `format_address_list`.
- `Flags { seen, flagged, answered, deleted, draft }`: `to_imap`, `from_imap`.
- `Account` (`id, display_name, email, provider, imap_host, imap_port, smtp_host, smtp_port, username,
  imap_security, smtp_security, auth, signature, aliases`): `Account::for_email(email, name)`, `address()`,
  `own_addresses()`.
- `Security { Auto, Tls, StartTls, Plain }` (`resolve(port)`), `AuthKind { Password, OAuth2 }`,
  `Credentials { username, secret, kind }` (`Credentials::password`, `Credentials::oauth2`; `Debug` hides the secret).
- `Mailbox { path, name, delimiter, role, attributes, selectable, local_only, uid_validity, uid_next, total, unread }`,
  `MailboxRole { Inbox, Sent, Drafts, Trash, Archive, Junk, Outbox, All, Flagged, Other }`.
- `MailError { Io, Parse, NotFound, InvalidInput, Network, Timeout, Tls, Auth, Protocol, Unsupported }`
  (each with a `String`; `message()`), `Result<T>`.

Parsing and composing:

- `parse_mime(&[u8]) -> MimePart`, `mime::parse_headers`, `mime::parse_msg_ids`.
- `Draft { from, to, cc, bcc, reply_to, subject, text_body, html_body, attachments, in_reply_to, references,
  extra_headers }`, `Draft::recipients()`, `Draft::from_message(&Message)`.
- `BuildOptions { now_unix, tz_offset_minutes, message_id, keep_bcc_header }`: `BuildOptions::now()`,
  `BuildOptions::at(unix, offset_minutes)`.
- `build_message(&Draft, &BuildOptions) -> Result<BuiltMessage { raw, message_id, envelope_from, recipients }>`.
- `generate_message_id(domain)`, `reply_subject(s)`, `forward_subject(s)`.
- `make_reply(&Message, ReplyKind { Reply, ReplyAll, Forward }, &ReplyContext { from, self_addresses, attribution,
  forward_header, date_text }) -> Draft`; templates `DEFAULT_ATTRIBUTION` (`{date}`, `{name}`, `{email}`,
  `{subject}`) and `DEFAULT_FORWARD_HEADER` (also `{from}`, `{to}`) are English defaults the host replaces with
  localized strings.
- `html_to_text`, `parse_rfc5322_date`, `format_rfc5322_date`, `now_unix`.

Threads, search, interchange, providers:

- `build_threads(&[MessageSummary]) -> Vec<Thread { id, subject, message_ids, last_date, unread, flagged,
  has_attachments, participants }>`, `normalize_subject`.
- `SearchQuery::parse(q)`, `matches(&Message)`, `matches_summary(&MessageSummary, Option<&str>)`,
  `needs_body()`. Words match sender, recipients, subject, body and attachment names; operators `from:`, `to:`,
  `cc:`, `subject:`, `body:`, `filename:`, `in:`, `has:attachment`, `is:unread|read|flagged|starred|important|
  answered|draft`, `-` negation, `"phrases"`. (The Mac and iOS apps filter by free text only.)
- `split_mbox(&[u8]) -> Vec<Vec<u8>>`, `join_mbox(&[MboxEntry { raw, sender, date }])`, `MboxEntry::from_raw`,
  `message_to_eml(&Message)`.
- `detect_provider(email) -> ProviderSettings { provider, known, imap_host, imap_port, imap_security, smtp_host,
  smtp_port, smtp_security, help_url, saves_sent_copy }` — Gmail, iCloud, Outlook/Hotmail/Live/MSN, Yandex,
  Mail.ru (inbox/list/bk), Rambler, Fastmail, Yahoo, Zoho (the Apple apps' table); others get
  `imap.<domain>:993` / `smtp.<domain>:465`.

Store (`MailStore`):

- `open(dir)`, `open_with_secrets(dir, Box<dyn SecretStore>)`, `dir()`.
- Accounts: `accounts()`, `account(id)`, `add_account(Account) -> Account`, `update_account`, `remove_account`,
  `set_secret`, `secret`, `credentials(id) -> Credentials`.
- Mailboxes: `mailboxes(account)` (with counts), `mailbox_for_role`, `ensure_mailbox(account, role)`,
  `create_local_mailbox`.
- Messages: `messages(account, mailbox)`, `all_messages`, `flagged_messages`, `summary`, `message`,
  `raw_message` (the `.eml` export), `add_message`, `set_flags`, `set_seen`, `set_flagged`, `move_message`,
  `delete_message` (to Trash; for good from Trash, Drafts, Outbox), `delete_permanently`.
- Drafts and outbox: `save_draft(account, &Draft, replace_id, &BuildOptions)`, `load_draft`,
  `queue_outbox(account, &Draft, &BuildOptions)`, `outbox`.
- `search(account, query, mailbox)`, `threads(account, mailbox)`, `import_eml`, `import_mbox`, `export_mbox`,
  `import_mac_mailstore(json)`, `pending_ops(account) -> Vec<PendingOp>`.
- `SecretStore` trait (`get`, `set`, `delete`) with `FileSecretStore` (default) and `MemorySecretStore`.

Network (`eml42_core::net`, feature `net`):

- `NetOptions { timeout_secs (30), extra_roots_der, use_native_roots (true) }`.
- `sync_account(&mut MailStore, account_id, &Credentials, &SyncOptions { max_new_per_mailbox (200), mailboxes,
  net }) -> SyncReport { mailboxes_synced, new_messages, flags_updated, removed, pushed, errors }`.
- `send_outbox(&mut MailStore, account_id, &Credentials, &NetOptions) -> OutboxReport { sent, failed }`,
  `send_draft(store, account_id, &Draft, &BuildOptions, &Credentials, &NetOptions)`,
  `test_account(&Account, &Credentials, &NetOptions)`, `connect_imap`, `connect_smtp`.
- `ImapClient`: `connect(host, port, Security, &NetOptions)`, `capabilities`, `has_capability`,
  `refresh_capabilities`, `is_tls`, `login`, `authenticate_plain`, `authenticate_xoauth2`, `authenticate(&Credentials)`,
  `list -> Vec<ImapFolder>`, `select`/`examine -> SelectInfo`, `uid_search(criteria)`,
  `uid_fetch(set, items) -> Vec<FetchedMessage { seq, uid, flags, size, internal_date, envelope, body }>`,
  `uid_store(set, StoreMode, flags)`, `uid_copy`, `uid_move` (COPY + `\Deleted` + EXPUNGE without MOVE),
  `append(mailbox, flags, raw) -> Option<uid>`, `expunge`, `uid_expunge`, `noop`, `idle(timeout) -> bool`,
  `logout`; `uid_set(&[u32])`.
- `SmtpClient`: `connect(host, port, Security, &NetOptions)`, `extensions`, `has_extension`, `auth_mechanisms`,
  `is_tls`, `auth_plain`, `auth_login`, `auth_xoauth2`, `authenticate(&Credentials)`,
  `send(from, recipients, raw)`, `command(line)`, `quit`; `dot_stuff`, `remove_header`.

## Persistence

```text
<dir>/accounts.json                      {"version":1,"accounts":[Account…]}   no passwords
<dir>/secrets/<key>.secret               password or token (FileSecretStore), file 0600, folder 0700 on Unix
<dir>/accounts/<key>/mailboxes.json      [Mailbox…]
<dir>/accounts/<key>/index.json          [MessageSummary + uidValidity…]
<dir>/accounts/<key>/pending.json        [PendingOp…]   offline changes for the next sync
<dir>/accounts/<key>/messages/<key>.eml  raw RFC 5322 bytes of each message
```

`<key>` is a file-name-safe form of the id plus a 64-bit hash. Every file is written atomically (temporary file in
the same folder, fsync, rename). A corrupt JSON file makes `open` fail with `MailError::Parse` instead of silently
starting empty. Server messages have ids `s<mailbox-hash>-<uidvalidity>-<uid>`; local ones `l<random>`. Local
mailboxes have paths starting with `@` (`@outbox`, and `@drafts`, `@sent`, `@trash` when the server has no such
mailbox). The Mac `mailstore.json` (`{accounts, messages}`) can be imported once with `import_mac_mailstore`.

`FileSecretStore` keeps the secret unencrypted, protected only by file permissions. OS keychain integration
(Windows Credential Manager, libsecret/Secret Service, Android Keystore, browser storage) is the host's job: pass
an implementation of `SecretStore` to `MailStore::open_with_secrets`.

## Feature flags

- `net` (default): IMAP/SMTP over TCP with rustls 0.23 (ring provider; Mozilla roots from `webpki-roots` plus the
  OS store via `rustls-native-certs`). Certificates are always verified; `NetOptions::extra_roots_der` adds trust
  anchors (a company CA; the tests use it for their generated CA).
- Without `net` (`--no-default-features`) the crate builds for `wasm32-unknown-unknown`: parsing, composing,
  threads, search, interchange and the store (which needs a file system; in browsers hosts keep messages through
  the pure functions instead). There `now_unix()` returns 0, so pass time with `BuildOptions::at`; randomness comes
  from Web Crypto (`getrandom` `wasm_js`).

## How a host uses it

```rust
use eml42_core::{*, net::*};

let mut store = MailStore::open(&data_dir)?;
let account = store.add_account(Account::for_email("me@gmail.com", "Me"))?;   // provider servers filled in
store.set_secret(&account.id, &app_password)?;

// Worker thread:
let creds = store.credentials(&account.id)?;
let report = sync_account(&mut store, &account.id, &creds, &SyncOptions::default())?;

// UI:
let boxes = store.mailboxes(&account.id)?;
let list = store.messages(&account.id, "INBOX")?;          // or store.threads(&account.id, Some("INBOX"))
let msg = store.message(&account.id, &list[0].id)?;        // bodies, attachments
store.set_seen(&account.id, &msg.id, true)?;               // pushed on the next sync

let reply = make_reply(&msg, ReplyKind::Reply, &ReplyContext {
    from: account.address(),
    self_addresses: account.own_addresses(),
    attribution: localized("{date}, {name} wrote:"),
    date_text: localized_date(msg.date),
    ..Default::default()
});
let sent = send_draft(&mut store, &account.id, &reply, &BuildOptions::now(), &creds, &NetOptions::default())?;
```

`send_outbox` retries everything still queued (after a network failure). Sent messages leave the Outbox, go to Sent
without Bcc (uploaded on the next sync unless the provider stores sent mail itself, as Gmail does) and mark the
message they answer `\Answered`.

## Not supported

- OAuth sign-in flows (browser consent, token refresh): the host obtains the access token and passes
  `Credentials::oauth2`; XOAUTH2 is used for IMAP and SMTP. OAUTHBEARER is not implemented.
- POP3, Exchange/EWS, JMAP, ManageSieve; server-side search (search runs over the local store).
- S/MIME and OpenPGP (signed/encrypted parts appear as attachments), DKIM verification.
- CONDSTORE/QRESYNC, COMPRESS, NOTIFY; IDLE is a single bounded wait (`ImapClient::idle`) — a push loop is the
  host's choice. Partial body fetch: messages are downloaded whole (newest `max_new_per_mailbox` per mailbox per run).
- Creating, renaming or deleting server mailboxes; local mailboxes only.
- Internationalized (non-ASCII) addresses: `SMTPUTF8` is requested only when the server announces it; headers use
  UTF-8 encoded words, not RFC 6532 raw UTF-8.
- UTF-7 (RFC 2152) message charset and `message/global`; `encoding_rs` covers the WHATWG charsets.
- No time zone database: dates are written with the offset the host passes (`BuildOptions::tz_offset_minutes`,
  default UTC).

## Tests

`cargo test -p eml42-core` runs unit tests (parser, encodings, builder, threads, search, mbox, providers) and
integration tests: `tests/store.rs` (store on disk) and `tests/net.rs` (fake IMAP and SMTP servers on 127.0.0.1:
plain TCP, STARTTLS and implicit TLS with a CA generated by `rcgen`; LOGIN with literals, AUTHENTICATE PLAIN,
XOAUTH2, certificate and STARTTLS enforcement, LIST with special-use and modified UTF-7 names, FETCH, STORE, MOVE
and its COPY/EXPUNGE fallback, APPEND, IDLE, timeouts, SMTP AUTH PLAIN/LOGIN, dot-stuffing, Bcc handling, rejected
recipients, and a full sync/outbox round trip). Real provider servers are not contacted by the tests.
