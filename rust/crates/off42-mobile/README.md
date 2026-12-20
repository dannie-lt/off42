# off42-mobile

UniFFI bindings over the off42 cores for the native mobile apps: Kotlin for Android (`android/`, phase 5) and Swift for
iPadOS/iOS (phase 6). See [ARCHITECTURE.md](../../../ARCHITECTURE.md), decisions D10 and D11.

## API

Android and iPadOS use `suite42_app::office` through UniFFI. The browser uses the same Rust services through its WebAssembly binding. Mobile calls accept in-memory bytes and return typed records or output bytes. Each host owns file access, presentation and scheduling.

| Area | Functions |
| --- | --- |
| Files | `file_kind`, `normalized_extension`, `save_formats`, `mime_type`, `version` |
| Documents | `document_convert`, `document_html`, `document_info` |
| Fonts for printing | `register_font(bytes)` (up to 64 MB), `register_font_file(path)` (memory-mapped, read only where printed: pass CoreText font URLs on iOS, for example Apple Color Emoji), `register_font_tables(source)` (a `FontTableSource` callback: whole tables, `sbix` bitmaps read one glyph at a time, for `CTFontCopyTable`), `register_font_folder(path)`. Colour emoji (sbix, CBDT, COLR v0/v1) print as pictures, so apps need not rasterise emoji into a font of their own |
| Spreadsheets | `spreadsheet_open` (→ `Workbook`/`Sheet`/`Cell`), `spreadsheet_convert`, `spreadsheet_values_csv`, `spreadsheet_pdf(bytes, from, options)` (the desktop print: print area, page setup, repeated titles, headers/footers, charts; options JSON `{"allSheets":bool,"sheet":index|"name","charts":bool}`, `""` for the active sheet with charts; `sheet` prints one sheet, 0-based or by name, with its charts) |
| Presentations | `presentation_outline` (→ `Slide`/`SlideObject`), `slide_title_object`, `presentation_convert`, `presentation_pdf(bytes, from, options)` (slides at their size, or A4 notes pages or handouts; options JSON `{"layout":"slides"\|"notes"\|"handouts","handouts":1\|2\|3\|4\|6\|9,"hidden":bool}`) |
| PDF | `pdf_info` (→ `PdfInfo`) |
| Codes, labels, marks | `barcode_png`, `barcode_svg`, `label_stocks`, `parse_label_lines`, `label_sheet_pdf`, `product_marks`, `product_mark_svg`, `product_mark_png` |
| Signatures, stamps | `signature_options`, `signature_designs`, `signature_png`, `stamp_templates`, `stamp_png` |

Errors are `Off42Error` (Kotlin `Off42Exception`, Swift `Off42Error`): `UnsupportedFormat`, `PackagePartsWouldBeLost`
(ask the user, then convert again with `drop_package_parts`), `InvalidInput` and `Failed`, each with the core's English
message. Calls are synchronous; clients run them off the UI thread. Seeds are `u64` supplied by the client from a
secure random source.

The native editing UI creates a blank Office file with `office_blank`, reads a paragraph, spreadsheet cell or slide with `office_read`, and writes it with `office_write`. File contents, formula input, speaker notes and source package handling come from the portable editor.

## Mail, calendar, notes, contacts and calls

Five engine objects for the Android EML42, CAL42, NOT42, shared contacts and COM42 apps (`src/mail.rs`,
`calendar.rs`, `notes.rs`, `contacts.rs`, `calls.rs`) over `eml42-core`, `cal42-core`, `not42-core`,
`contacts42-core` and `com42-core` (each core's README has the behaviour and file formats). Kotlin names are UniFFI's
camelCase: `MailEngine.open(dir)`, `engine.syncAccount(accountId, 0u, emptyList())`, `mailDetectProvider(email)`.

| Object (constructor) | Data folder (suggested) | What it does |
| --- | --- | --- |
| `MailEngine.open(dir)` | `filesDir/EML42` | accounts (`addAccountForEmail`, `setPassword` → `secrets/`, app-private, unencrypted), mailboxes, `messages`/`message`/`attachment`, `search` (query language with `from:` … `is:unread`), `threads`, flags, `moveMessage`, `deleteMessage`, `saveDraft`/`loadDraft`, `replyDraft`, `queueOutbox`, `.eml`/`.mbox` import/export; network: `syncAccount`, `sendOutbox`, `send`, `testAccount` |
| `CalendarEngine.open(dir, localTimeZone)` | `filesDir/CAL42` | calendars, events CRUD, `deleteOccurrence`/`updateOccurrence`/`splitSeries`, `occurrencesOnDay`/`InWeek`/`InMonth`/`InRange`, `conflicts`, `quickAdd`, `.ics` import/export, `undo`/`redo`, subscriptions (`addSubscription`, `subscriptionsDue`; network: `refreshSubscription`, `refreshDueSubscriptions`; or `subscriptionRequest` + `applySubscriptionResponse` with the app's own HTTP) |
| `NotesEngine.open(folder)` / `NotesEngine.openRoot(root)` | `filesDir/NOT42` (`openRoot`: Apple layout) | list/filter/search, `read`/`write`, create/rename/trash/restore, pin/tint/kind, tasks, `blocks` for rendering, links/backlinks, walls, cards, groups, connections, file cards, `importFile` (md, zip, enex, NOT42 archive), `exportNote`, `exportArchive`, `rescan` |
| `ContactsEngine.open(dir)` | `filesDir/Contacts` (shared by the apps) | `upsert`, `delete`, `merge`, `importFile` (vCard/CSV), `search`, `findByEmail`/`Phone`, suggestions for address fields, duplicates, vCard/CSV export; phone sync through the callback interface `SystemAddressBook` (Android implements it over `ContactsContract`: `source`, `listContacts`, `canWrite`, `updateCard`, `addCard`) |
| `CallsEngine.open(dir)` | `filesDir/COM42` | rooms and messages (`comstore.json`, `Files/`), files, reactions, chat export/import, invite link, `callPageUrl` (load in a WebView, no network; carries the host key of rooms this device organises in the fragment `#hk=…`, never share it; set `window.COM42_BEARER` to the access token in the WebView when signed in) and `callPageUrlWithCredentials` (adds a room token `#rt=…`; never the access token); network (relay of 2026-12-20: the access token when signed in, otherwise room tokens the engine requests, keeps in memory and renews): `sendMessage`, `sendFile`, `syncRoom`, `downloadFile`, `react`, `deleteMessageEverywhere` (Saved Messages stay on the device), `registerRoom` (sends the host key; the relay keeps its hash), `roomToken(roomId)` → `CallsRoomToken`, `roomMembers(roomId)` → `CallsRoomMembers` (`isHost`, `hostId`, `members` `CallsRoomMember{id, kind, name, isHost}`, `bans` `CallsRoomBan{id, name, at}`, `myMemberId`), host actions `removeMember`/`banMember`/`unbanMember(roomId, memberId)` → `CallsRoomHostResult{memberId, waitingRoom}`; account only (`NotSignedIn` otherwise): `heartbeat`, `syncIdentity` (sends only the display name), `unlinkIdentity` (also done by `signOut`), `lookup(dnccId)` → `CallsDirectoryMatch?` (exact `DN-XXXXXXXXXX`, else `InvalidInput`), `presence`, `setInCall`, `callInvite`/`callRespond` (`toUserId`/`roomSlug` of `callRespond` are no longer sent)/`events`; Dannie ID: `startSignIn(SignIn/AccountContacts/DeleteAccount)` → open `authorizeUrl` in Custom Tabs → `waitForSignIn(timeoutSecs, page)` (loopback `http://localhost:<port>/callback`, cancellable with `cancelSignIn`), `completeSignIn` for a registered redirect, `refreshIfNeeded`, `signOut`, `profile` |
| `CallsSafety.open(dir, accountKey)` | `filesDir/COM42` (same folder) | blocking and the terms gate (`calls_safety.rs`; Mac/iOS files `blocked-<sub or local>.json`, `terms.json`): `blocked`, `isBlocked`, `isBlockedPerson`, `block(person, nowMs)`, `unblock`, `unblockEntry(key)`, `switchAccount` after sign-in/out, `messageSender(message, room, myUserId, myName, knownAccounts)` → `CallsPersonRef?`, `isMessageHidden`, `visibleMessages`, `shouldAutoDecline(event)` (answer `Decline` without ringing), `presenceVisible`; `termsNeedsAcceptance`, `termsAcceptedOlderVersion`, `termsAccepted`, `acceptTerms(nowMs)` |

Free functions: `mail_parse`, `mail_build`, `mail_reply`, `mail_split_mbox`, `mail_join_mbox`, `mail_threads`,
`mail_attachment`, `mail_parse_addresses`, `mail_format_addresses`, `mail_html_to_text`, `mail_detect_provider`;
`cal_parse_ics`, `cal_export_ics`, `cal_event_occurrences`, `cal_parse_quick_add`, `cal_month_grid`, `cal_week_days`,
`cal_day_layout`, `cal_all_day_banners`, `cal_time_zones`, `cal_is_valid_time_zone`, `cal_utc_to_local`,
`cal_local_to_utc`, `cal_normalize_subscription_url`; `notes_markdown_*`; `contacts_parse_file`,
`contacts_export_vcard`, `contacts_export_csv`, `contacts_normalize_phone`, `contacts_phone_hash`,
`contacts_complete_address_field`; `calls_invite_link`, `calls_deep_link`, `calls_parse_invite_slug`,
`calls_join_link_in_text`, `calls_parse_invitation`, `calls_app_for_extension`, `calls_new_pkce`,
`calls_authorize_url`, `calls_default_base_url`; reports and terms `calls_report_reasons`, `calls_report_reason_id`,
`calls_report_reason_title`, `calls_new_report(reason, person, roomSlug, message)` → `CallsReportDraft` (fill
`details`, `reporterId`, `reporterAccount`, `reportedAt` = `calls_iso8601_utc(nowMs)`, `platform`),
`calls_report_body`, `calls_report_mailto` (open with an `ACTION_SENDTO` intent; the user sends it, the app never
does), `calls_report_email`, `calls_report_subject`, `calls_terms_version` ("2026-12-20"), `calls_terms_url(lang)`.

- **Threading.** Every call blocks. Each object wraps its store in a mutex and is safe to share; call it from
  `Dispatchers.IO`. Network calls hold the store while they run (a sync blocks other calls of the same engine until
  it ends). `waitForSignIn` does not hold the store and is stopped by `cancelSignIn` from another thread.
- **Records** mirror the core models with plain fields and app prefixes (`MailMessage`, `CalendarEvent`, `NoteInfo`,
  `ContactEntry`, `CallsRoom`, …). Names avoid the iOS app's own Swift models (`CalEvent`, `Contact`, `ComRoom`, …),
  because the generated Swift is compiled into the same module. Messages carry attachment metadata only; bytes come from `attachment(accountId, id,
  index)`. Times: mail and calls Unix seconds; calendar events wall-clock seconds in `timeZone` (occurrences also
  `*Utc`); notes milliseconds. Android has no `TZ`: pass `TimeZone.getDefault().id` to `CalendarEngine.open`.
- **Errors** are `CommError` (Kotlin `CommException`, Swift `CommError`), one variant per kind with a `reason`:
  `Io`, `Format` (damaged files are never overwritten), `NotFound`, `InvalidInput`, `Network`, `Timeout`, `Tls`,
  `Auth`, `Protocol`, `Unsupported`, `Http(status, reason)`, `ReadOnly` (subscribed calendars), `System` (phone
  address book), `NotSignedIn`, `StateMismatch`, `Cancelled`, `FileTooLarge(size, limit)`, `Unavailable`.
- **iOS.** The network methods (mail sync/send/test, subscription refresh, every relay and Dannie ID call) are
  compiled only for targets other than iOS (`cfg(not(target_os = "ios"))`), and the cores' `net` features (rustls,
  ring, ureq) are enabled only there, so the iOS store engine stays free of TLS code; the Swift apps have their own
  networking and use these engines (if at all) for local data. `sha2` (hashing, no encryption) is linked on all
  targets by contacts42-core and com42-core.
- **Not here.** OAuth sign-in for mail providers (pass an access token with `MailAuthKind.OAuth2`), CalDAV and
  `CalendarContract`, native WebRTC (calls run in the relay's call page), push (poll `events`), keychain storage
  (passwords and tokens are app-private files), folder sync of notes (`sync_with_path`).

## Building

Workspace builds compile only the Rust library (`cargo test -p off42-mobile` runs anywhere). The platform libraries
are requested per build with `--crate-type`, as for off42-wasm:

- Android: [`android/scripts/build-rust.sh`](../../../android/scripts/build-rust.sh) (cargo-ndk, `cdylib`; set
  `ANDROID_NDK_HOME`, e.g. `~/Library/Android/sdk/ndk/<version>`, or the `ring` build for the network cores fails).
- iPadOS/iOS: [`rust/scripts/build-mobile-apple.sh`](../../scripts/build-mobile-apple.sh) builds `staticlib`s for
  `aarch64-apple-ios` and `aarch64-apple-ios-sim`, generates `Off42Mobile.swift`, `Off42MobileFFI.h` and the module
  map, and with Xcode creates `Off42MobileFFI.xcframework` in `rust/build/apple`. The iOS workflow
  (`.github/workflows/ios.yml`) runs it on `macos-latest`, type-checks the Swift file against the simulator SDK and builds
  and tests the app in [`ios/`](../../../ios).

Bindings are generated in UniFFI library mode from a built library by the crate's own `uniffi-bindgen` binary
(`--features cli`), so the generator always matches the pinned `uniffi` version (0.33.0). Package and module names are
in [uniffi.toml](uniffi.toml): Kotlin `cc.off42.mobile`, Swift `Off42Mobile`.
