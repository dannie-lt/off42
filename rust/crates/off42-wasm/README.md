# off42-wasm

The browser engine of the OFF42 web apps: plain Rust functions (tested natively with `cargo test -p off42-wasm`)
and their wasm-bindgen exports, compiled only for `wasm32`. The office editors' exports are in `src/bindings.rs`
and per-app modules; the build, page and worker are described in [web/README.md](../../../web/README.md).

This file documents the modules for mail, calendar, notes, contacts and calls (EML42, CAL42, NOT42, the shared
address book and COM42): `src/mail.rs`, `src/calendar.rs`, `src/notes.rs`, `src/contacts.rs`, `src/calls.rs`
(shared helpers in `src/comm.rs`). Each has a plain Rust API (`mail_parse`, …) and a `js` submodule with the
camelCase exports below. They sit on the portable cores `eml42-core`, `cal42-core`, `not42-core`,
`contacts42-core` and `com42-core`, used with `default-features = false` (no `net`, no `fs`).

## Conventions

- Structured values cross as JSON strings in the cores' serde shapes: eml42-core, contacts42-core and com42-core
  use camelCase (`textBody`, `com42Slug`, `timestampISO`, …); cal42-core and not42-core use snake_case
  (`calendar_id`, `start_local`, `file_name`, `wall_id`, …). Optional single results are `null`; optional string
  arguments are `""`.
- Bytes are `Uint8Array`. Errors throw (`JsError` with the core's English message).
- Numbers that are times cross as JavaScript numbers (f64): Unix seconds (mail, calendar, calls) or ms (notes).
- wasm has no clock: pass the time from JavaScript (`mailBuild` options `nowUnix`, `calOpen`/`calSetNow`,
  `notesOpen`/`notesSetNow`, `callsParseTokenResponse(…, nowMs, …)`). Randomness (ids, PKCE, Message-IDs) comes
  from Web Crypto.
- Persistence is the page's job (IndexedDB): calendar sessions hand back `calSnapshot` JSON, notes sessions
  `notesFiles` (`[{path, modifiedMs, dataBase64}]`), contacts are the `contacts.json` array the page passes to every
  call, mail and chats are the raw messages / `comstore.json`-shaped rooms and messages the page keeps.
- Sessions (calendar, notes) are numeric handles like edit sessions (`calOpen` → id … `calClose`), at most 64 open
  per kind; they live in the engine worker and are lost when the worker is replaced after a trap.

## Exports

**Mail** (`mail*`): `mailParse(raw)` → `Message` + `displayText` + `snippet` (attachment bytes left out),
`mailSummary(raw)`, `mailAttachment(raw, index)` → bytes, `mailBuild(draftJson, optionsJson)` → RFC 5322 bytes
(options `{nowUnix, tzOffsetMinutes, messageId?, keepBccHeader}`; draft attachments may give `dataBase64` instead of
`data`, `size`/`contentId`/`inline` may be left out), `mailRecipients(draft)`, `mailGenerateMessageId(domain)`,
`mailReply(raw, "reply"|"replyAll"|"forward", contextJson)` → `Draft`, `mailDraftFromMessage(raw)`,
`mailMessageToEml(messageJson)`, `mailMboxCount(data)`, `mailMboxMessage(data, index)`, `mailMboxSummaries(data)`,
`mailMboxJoin(concatenated, lengths: Uint32Array)`, `mailSearch(query, summariesJson, bodiesJson)` → ids,
`mailMatches(query, raw)`, `mailThreads(summariesJson)`, `mailDetectProvider(email)`, `mailParseAddresses`,
`mailFormatAddresses`, `mailReplySubject`, `mailForwardSubject`, `mailHtmlToText`.

**Calendar** (`cal*`): session `calOpen(snapshotJson|"", localTz, nowUtc)`, `calClose`, `calSetNow`, `calSnapshot`,
`calSetTimeZone`, `calUndo`, `calRedo`, `calUndoState`; calendars `calCalendars`, `calDefaultCalendarId`,
`calAddCalendar(id, name, color)`, `calUpdateCalendar`, `calSetCalendarVisible`, `calRemoveCalendar`; events
`calEvents(id, calendarId|"")`, `calEvent`, `calAddEvent`, `calUpdateEvent`, `calDeleteEvent`, `calMoveEvent`,
`calResizeEvent`, `calMoveEventToCalendar`, `calSearch`, `calDeleteOccurrence`, `calUpdateOccurrence`,
`calSplitSeries`; views `calOccurrencesInRange(id, startUtc, endUtc, tz, onlyVisible)`,
`calOccurrencesOnDay(id, y, m, d, tz)`, `calOccurrencesInWeek(id, y, m, d, "monday"|"sunday"|"saturday", tz)`,
`calOccurrencesInMonth(id, y, m, weekStart, tz)`, `calConflicts`; interchange `calImportIcs(id, text, calendarId|"")`,
`calExportCalendarIcs`, `calExportAllIcs`, `calExportEventIcs`; subscriptions `calAddSubscription(id, url, name,
color, refreshMinutes)`, `calSubscriptionsDue`, `calSubscriptionRequest` → `{url, if_none_match,
if_modified_since}` (the page fetches it; feeds need CORS) → `calApplySubscriptionResponse(id, calId, {status, body,
etag, last_modified})`. Pure: `calIcsParse`, `calIcsExport(eventsJson, name, nowUtc)`,
`calEventOccurrences(eventJson, overridesJson, startUtc, endUtc, tz)`, `calQuickAdd(text, nowWall)`,
`calMonthGrid`, `calWeekDays`, `calDayLayout`, `calAllDayBanners`, `calNormalizeSubscriptionUrl`, `calTimeZones`,
`calIsValidTimeZone`, `calUtcToLocal`, `calLocalToUtc`, `calNewUid`.

**Notes** (`notes*`): session `notesOpen(filesJson|"", nowMs, seed)`, `notesClose`, `notesFiles`, `notesSetNow`,
`notesSetLabels`, `notesSeedWelcome`; notes `notesList(id, filterJson|"")`, `notesNote`, `notesSearch`, `notesTags`,
`notesRead`, `notesWrite`, `notesCreate(id, newNoteJson)`, `notesRename`, `notesSetTitle`, `notesDelete` (to trash),
`notesTrash`, `notesRestore`, `notesDeleteFromTrash`, `notesEmptyTrash`, `notesSetPinned`, `notesTogglePin`,
`notesSetTint`, `notesSetKind`, `notesSetLinkUrl`, `notesToggleTask`, `notesSetTask`, `notesAppendTask`,
`notesTasks`, `notesBlocks`, `notesOutline`, `notesResolveLink`, `notesLinks`, `notesBacklinks`; files
`notesAttachFile(id, name, bytes, wallId, positionJson|"")`, `notesReadFileCard`, `notesAddAttachment`,
`notesReadAttachment`; walls `notesWalls`, `notesDefaultWallId`, `notesWallOf`, `notesCreateWall`,
`notesRenameWall`, `notesDeleteWall`, `notesMoveToWall`, `notesWallBoard`, `notesMoveCard`, `notesResizeCard`,
`notesArrangeWall`, `notesIsConnected`, `notesConnect`, `notesDisconnect`, `notesToggleConnection`,
`notesCreateGroup`, `notesGroupMembers`, `notesMoveGroup`, `notesResizeGroup`, `notesRenameGroup`,
`notesSetGroupTint`, `notesDeleteGroup`; import/export `notesImportFile(id, name, bytes, modifiedMs|-1, wallId)`
(md/txt, Evernote .enex, NOT42/Markdown .zip; other files become file cards), `notesExportNote(id, name,
"markdown"|"text"|"html")`, `notesExportFileName`, `notesExportArchive(id, wallId|"", name)` → zip. Pure Markdown:
`notesMarkdownBlocks`, `notesMarkdownHtml`, `notesMarkdownTasks`, `notesMarkdownToggleTask`, `notesMarkdownTitle`,
`notesMarkdownTags`, `notesMarkdownLinks`, `notesMarkdownPlainText`.

**Contacts** (`contacts*`, over the `contacts.json` array): `contactsParse(bytes)` (vCard 2.1/3.0/4.0 or CSV,
detected), `contactsExportVcard(list, "3.0"|"4.0")`, `contactsExportCsv(list, "google"|"outlook")`,
`contactsNormalize`, `contactsMerge(book, incoming, overwriteFromSystem)` → `{book, result: {added, updated}}`,
`contactsUpsert(book, contact)` → book, `contactsDelete(book, id)` → book, `contactsSearch`, `contactsFindByEmail`,
`contactsFindByPhone`, `contactsFindByUser`, `contactsDisplayNameForEmail`,
`contactsSuggestions(book, "email"|"phone"|"address", query, limit)`, `contactsCompleteAddressField`,
`contactsDuplicates`, `contactsMergeDuplicateGroup(book, group)` → `{book, kept}`, `contactsNormalizePhone`,
`contactsPhoneHash`, `contactsNewId`.

**Calls** (`calls*`): links `callsNewSlug`, `callsNewHostToken`, `callsNewFileId`, `callsNewMessageId`,
`callsRoomIdForSlug`, `callsDirectSlug`, `callsSavedSlug`, `callsSanitizeSlug`, `callsInviteLink(baseUrl|"", slug)`,
`callsDeepLink`, `callsParseInviteSlug`, `callsJoinLinkInText`, `callsPageUrl(baseUrl, roomJson, {displayName,
audioOnly, callingName?, autojoin, roomToken?})` (the room's host key and a `rt1.` room token go into the fragment
`#hk=…&rt=…`: open, never share; an access token is never put into the URL); chats
`callsExportText`/`callsExportHtml(room, messages, baseUrl, lang)`, `callsExportJson`, `callsImportJson` →
`{room, messages}`, `callsCallLog(rooms, messages)`, `callsReplyPreview`, `callsDisplaySystemText`,
`callsAppForExtension`, `callsEventDraft(room, baseUrl, nowSecs)`, `callsEventIcs(draft, uid, stampSecs)`,
`callsParseIcsSummary`; relay requests (each → `{method, path, body, auth}`; the page `fetch`es `base + path` with
`Authorization: Bearer` — `auth` `"account"`: the login.dannie.cc access token only (`/api/users/*`,
`/api/rooms/summaries`; a room token gets 401 `account_required`); `"room"`: the access token, or else a room token
of that room; `"none"`: health and the room token request, with the access token when signed in)
`callsRelayRoomToken(slug, displayName, hostKey|"", previousRoomToken|"")` → `callsParseRoomToken` `{token,
expiresAt, principal, isHost}` (12 h; renew about an hour early, or once after a 401 that
`callsIsCredentialError(status, text)` recognises), `callsRelayCreateRoom(slug, hostKey, hostName, waitingRoom)`
(sends `hostKey`; without a credential the answer carries the organiser's room token: `callsParseCreateRoom` →
`{isHost, waitingRoom, roomToken|null}`), `callsRelayHeartbeat(ignored)` → `callsParseHeartbeat`,
`callsRelaySyncIdentity(ignored, ignored, displayName)` → `callsParseSyncIdentity` `{userId, dnccId, displayName}`,
`callsRelayUnlinkIdentity()` → `callsParseUnlink`, `callsRelayLookup(dnccId)` (exact `DN-XXXXXXXXXX` only, 20 per
10 min) → `callsParseLookup` `{userId, dnccId, displayName, online}|null`, `callsRelayPoll`,
`callsRelaySend(slug, messageJson, ignored)`, `callsRelayUploadFile` (≤ 8 MiB), `callsRelayDownloadFile`,
`callsRelayAck(slug, ignored, idsJson, "delivered"|"read", ignored)` (recipients only), `callsRelayReact(slug,
messageId, emoji, ignored)`, `callsRelayDeleteMessage` (author or host), `callsRelayMembers` → `callsParseMembers`
`{isHost, hostId, members: [{id, kind, name, isHost}], bans: [{id, name, at}]}`, host actions
`callsRelayRemoveMember`/`callsRelayBanMember`/`callsRelayUnbanMember(slug, memberId)` or
`callsRelayRoomHostAction(slug, "remove"|"ban"|"unban", memberId)` → `callsParseRoomHostAction` `{memberId,
waitingRoom}`, `callsRelayIce(slug|"")`, `callsRelayRoomSummary`, `callsRelayRoomSummaries`, `callsRelayPresence`,
`callsRelayInCall(ignored, slug|"")`, `callsRelayCallInvite(ignored, fromName, toUserId, slug, audioOnly)`,
`callsRelayCallRespond(callId, ignored, ignored, ignored, "accept"|"decline"|"cancel"|"busy", quickText)`,
`callsRelayEvents(ignored, inCallSlug|"")`; helpers `callsRequestAuth(path)`, `callsIsRoomToken`,
`callsNormalizeDnccId`; answers `callsParseError`, `callsParsePoll(text, roomId)` (also `isHost`), `callsParseSend`,
`callsParseUpload`, `callsParseDownload` (metadata) / `callsParseDownloadData` (bytes), `callsParseReact`,
`callsParsePresence`, `callsParseCallInvite`, `callsParseEvents`, `callsParseRoomSummary`,
`callsParseRoomSummaries`, `callsParseOk`. Parameters marked "ignored" stay for compatibility: the relay of
2026-12-20 takes the sender, reacting person, recipient and caller from the credential. Do not send Saved Messages
to the relay. Dannie ID `callsOidcEndpoints(issuer|"")`, `callsPkce()` →
`{verifier, challenge, state}`, `callsPkceChallenge`, `callsAuthorizeUrl(issuer, clientId, redirectUri, state,
challenge, kcAction|"")`, `callsAccountContactsUrl` (`kc_action=dncc-passport`), `callsDeleteAccountUrl`
(`kc_action=zp-delete-account`), `callsCodeExchangeForm`, `callsRefreshForm`, `callsLogoutForm`,
`callsParseTokenResponse(text, nowMs, previousTokens|"")`, `callsDecodeIdClaims`, `callsProfileFromClaims`,
`callsBase64`. `issuer`/`clientId` `""` mean login.dannie.cc and the `off42` client; a web app registers its own
OIDC client and redirect URI in realm `projects`.

**COM42 safety** (`src/calls_safety.rs`, no network): the page keeps the block list per account as the Mac/iOS
`blocked-<account>.json` text (e.g. in `localStorage`) and passes it in: `callsBlockListPeople(list)` →
`[{key, id, name, roomSlug, isAccount, blockedAtMs}]`, `callsBlockListBlock(list, personJson, nowMs)` → new list,
`callsBlockListUnblock(list, id)`, `callsBlockListUnblockEntry(list, key)`, `callsBlockListIsBlocked(list, id)`,
`callsBlockListIsBlockedPerson`, `callsMessageSender(message, room, myUserId, myName, knownAccountsJson|"")` → person
JSON `{id, name, roomSlug?, isAccount}` or `""`, `callsIsMessageHidden(message, room, list)`,
`callsVisibleMessages(messages, room, list)`, `callsShouldAutoDecline(eventJson, list)` (answer `decline` without
ringing), `callsVisiblePresence(presenceJson, list)`; reports `callsReportReasons()` → `[{id, title}]`,
`callsNewReport(reasonId, personJson, roomSlug|"", messageJson|"")` → draft JSON (set `details`, `reporterId`,
`reporterAccount`, `reportedAt` = `callsIso8601Utc(Date.now())`, `platform` "COM42 for Web"), `callsReportBody`,
`callsReportMailto` (open it; the user sends the email), `callsReportEmail`; terms `callsTermsVersion()`
("2026-12-20"), `callsTermsUrl(lang)`, `callsTermsNeedsAcceptance(storedText|"")`,
`callsTermsAcceptedOlderVersion`, `callsTermsAccept(nowMs)` → the text to store.

## Not available on the web

- IMAP/SMTP (no sockets): no account sync or sending from the page; mail here is parsing, composing, threads,
  search and .eml/.mbox. The native apps (Android through off42-mobile) use eml42-core's `net` feature.
- The loopback sign-in listener: the page redirects to login.dannie.cc itself and exchanges the code with `fetch`
  using the form builders.
- HTTP of the relay, the token endpoint and calendar feeds: the page sends the requests built here; calendar feeds
  must allow CORS.
- The system address book, files on disk (`MailStore`, `ContactsStore`, `ComStore`, `NotesStore::open`) and
  WebRTC (calls run in the relay's call page, `callsPageUrl`).

## Rebuild and test

```sh
cargo test -p off42-wasm                                   # native tests, including these modules
cargo check -p off42-wasm --target wasm32-unknown-unknown
web/scripts/build-wasm.sh                                  # or: cd web && npm run build:wasm
```

`build-wasm.sh` runs `cargo rustc -p off42-wasm --profile wasm-release --target wasm32-unknown-unknown --crate-type
cdylib` and `wasm-bindgen --target web --out-dir web/src/wasm` (wasm-bindgen-cli 0.2.130, matching the crate), then
copies the label fonts. The generated `web/src/wasm` is not committed.
