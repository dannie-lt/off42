# OFF42 for Android

Eleven independent Android apps use Kotlin, Jetpack Compose and the shared [Rust engine](../rust/crates/off42-mobile): seven file editors and four communication apps. Each has its own launcher entry, private storage and Google Play package. Android 8.0 (API 26) is the minimum and API 36 is the target.

| App | Google Play package | First screen |
| --- | --- | --- |
| DOC42 | `cc.off42.doc42` | Documents |
| XLS42 | `cc.off42.xls42` | Spreadsheets |
| PPT42 | `cc.off42.ppt42` | Presentations |
| PDF42 | `cc.off42.pdf42` | PDFs |
| IMG42 | `cc.off42.img42` | Images |
| SCN42 | `cc.off42.scn42` | Scan pages using the system camera or import an image, then save one or more pages to PDF |
| LBL42 | `cc.off42.lbl42` | Labels, codes and product marks |
| EML42 | `cc.off42.eml42` | Mail (IMAP/SMTP), with Contacts in its menu |
| COM42 | `cc.off42.com42` | Calls and chats over the COM42 relay, with Contacts in its menu |
| CAL42 | `cc.off42.cal42` | Calendar |
| NOT42 | `cc.off42.not42` | Notes |

Each file editor accepts its own formats through Android's system picker, **Open with** and sharing. SCN42 can hand a temporary output URI to the device's camera app. The seven editors have no network permission, and neither has NOT42. The original combined **OFF42** preview keeps its `cc.off42.office` package for existing installations; its drawer also opens Mail, Calls, Calendar, Notes and Contacts.

## Screens

The Android apps follow OFF42's cross-platform design system, shared with Windows, Linux and the web. They do not copy the iPhone and iPad screens. See [DESIGN.md](../DESIGN.md#two-design-systems--decided-2026-12-19).

In the combined preview on a portrait phone the home screen's bottom bar switches between **Recent**, **Starred** and **On this device**; the menu button opens the drawer with storages, the other apps, Settings and About. Wider windows keep the drawer open beside the files, and editors use a navigation rail. A wide tablet shows the file list beside its viewer. A short landscape window gives the viewer the full width beside the rail. A sheet or slide selection and text being edited stay in place when you rotate the screen.

In a narrow viewer, tap **Save as** and choose the format. A wide viewer shows the formats directly. Android opens its save dialog with the suggested filename.

| Section | What it does |
| --- | --- |
| Documents | Create a DOCX or edit a paragraph in an opened document. Opens DOCX, Word 97 DOC, ODT, RTF, EPUB, Markdown, HTML, TXT, logs and source/configuration files (JSON, XML, YAML, Python, …). The view buttons at the right end of the bottom status bar follow the format (Ctrl+1/2/3 on a hardware keyboard; the last choice per group is remembered): DOCX/DOC/ODT/RTF have **Pages** (the engine's paginated layout, the same pages as Save As PDF, drawn by `PdfRenderer` as separate sheets on a grey desk; vertical scrolling, two-finger zoom 100–400%; read-only, laid out again 0.4 s after an edit from **Edit**; a page-wide HTML sheet if the engine cannot lay the document out) and **Continuous** (text to the screen width), EPUB has **Continuous** only, Markdown and HTML have **Continuous** and **Text**, and plain-text/source files open in the text editor with no buttons. DOCX/ODT/RTF: preview of the engine's HTML in a WebView with JavaScript off, no file/content access and every network or subresource load blocked; format, word, character and paragraph counts in the status bar. Markdown and HTML open as their own text: the Continuous view draws headings, paragraphs, quotes, lists, code, rules, tables, `data:` pictures, pictures chosen with Insert Image and pictures read from the file's folder once access to it is granted (others by their address) and bold/italic/strikethrough/underline/code/link spans; tap a paragraph or table cell to edit it in place; the toolbar has Undo/Redo, Bold, Italic, Strikethrough, Underline (HTML only), Code, Body/Heading 1–3/Quote, bulleted and numbered lists, Insert/Edit/Remove Link, Insert Image (an address, or a picture chosen on the device referenced by its file name), Insert Table and Replace All. Markup and text files use the text editor: monospaced, line numbers, caret line tint, colouring by language, Return keeps the indentation, Tab/Shift Left/Shift Right keys above the keyboard (Tab and Shift-Tab on a hardware keyboard), Toggle Comment (Ctrl+/), Go to Line (Ctrl+L), find and Replace All, Wrap Lines and text size (remembered), and a status line with line/column, language, encoding and line ending. **Save** writes the file in its own format, encoding, byte order mark and line endings (byte-exact when unedited); **Save As…** lists the file's own format, DOCX/ODT/RTF/MD/HTML/TXT/EPUB and PDF, with one line saying what the chosen format drops, and converts through the rich path; after saving in another editable format the screen shows the saved file. PDF is the engine's paginated layout of the current text (edits included) and is saved as a copy: the screen stays on the original file with its unsaved state, as the PDF line in the list says. EPUB is saved as EPUB. A Word 97 file is read-only: **Save** opens Save As with DOCX chosen and the line “Word 97 files are saved as .docx”, and the screen then shows the DOCX; it has no **Edit**. PDF (Pages and Save As) carries the file name as title when the document has none, the file name and the device's local date and time for fields; Arabic, Hebrew, Chinese/Japanese/Korean, Thai and other scripts use the device's own fonts (the engine reads `/system/fonts`; no font packs are bundled), and colour emoji come from Android's own emoji font, drawn by the engine (COLR layers or bitmaps) with their text kept. Markdown/HTML pictures chosen with Insert Image in this session are printed. Android's picker grants the file, not its folder: when an opened Markdown/HTML file uses relative pictures the app cannot read, a notice offers once per folder to **Allow folder access** (the system folder picker, `ACTION_OPEN_DOCUMENT_TREE`, opened at the file) or **Not now**; the grant is kept as a persisted URI permission and pictures inside that folder and its subfolders are then shown in Continuous and printed. Pictures outside the file's folder (`../`) and pictures not found print as links. There is no Export. When a conversion would drop opaque Word/OpenDocument package parts, the app asks first. |
| Spreadsheets | Create a workbook, tap a cell to edit its value or formula, or enter another address. Opens XLSX, ODS, CSV and XLS (read-only). Virtualised grid (rows in a `LazyColumn`, sticky column header, row numbers, shared horizontal scroll, numbers right-aligned), sheet tabs, first 1000 rows × 100 columns. Save as XLSX/ODS/CSV or PDF (the sheet on screen with its page setup and charts, as XLS42 prints it; **PDF, all sheets** prints a workbook of several sheets whole; a copy, the screen stays on the workbook); "Sheet values as CSV". XLS saves as PDF or sheet values as CSV only. |
| Presentations | Create a deck, edit a slide title, body and notes, or add a slide. Opens PPTX and ODP as outline cards (title, bullets, tables, embedded raster pictures, notes, hidden slides) in an adaptive grid. Save as PPTX/ODP or PDF (one page per visible slide, as PPT42 draws them; a copy, the screen stays on the deck). |
| Images | View and export PNG, JPEG, BMP, still GIF and still WebP. Rotate in either direction, flip horizontally or vertically, undo and redo. Videos (MP4, MOV, 3GP, WebM, MKV) open in the video player: play/pause, ±10 s, speed 0.5–2×, seek. **Trim** sets the start and end of the current clip (at the playhead or with the range slider) and splits it at the playhead; **Clips** reorders, removes and adds clips; **Text** adds titles (text, start and end at the playhead, top/middle/bottom, three sizes, six colours) and opens subtitles: SRT, WebVTT or ASS/SSA in UTF-8, UTF-16 or Windows-1251 (the engine's parser); a subtitle file with the video's name is opened with the video when the app can read its folder (a file address, or a folder granted for pictures). Subtitles are shown over the picture in time with playback and can be hidden, shifted in 0.1/0.5 s steps, edited cue by cue and saved as SRT. **Export** saves an MP4 with or without sound. Without titles or burned-in subtitles clips are copied without re-encoding: no quality loss, each clip starts at the key frame at or before its start, and joined clips must share their format (otherwise the app names the clip that differs); subtitles can then be saved as a separate SRT on the saved video's timeline (a second save dialog) or left out. With titles, or subtitles burned into the picture, the picture is re-encoded as H.264 at the first clip's upright size (halved if the device's encoder cannot take it): cuts are exact, rotated videos are drawn upright, clips of other picture sizes are fitted in, sound is copied (so its format must match), with progress and Cancel. The video is played from its address and not read into memory; videos do not appear in Recent. No transitions or colour changes on Android; ASS styling and positions are not kept (text only). |
| PDF | Pages rendered on the device by Android's `PdfRenderer` at the shown width, plus the engine's page count, metadata, bookmarks, attachments and form fields. Rotate the current page, undo or redo the rotation, extract a page as a separate PDF, save a copy or share. From an open PDF, **Signatures & stamps** generates graphics for export as transparent PNG. Password-protected PDFs show a notice. |
| Labels & codes | QR, Data Matrix, Code 128 and Aztec with a live preview; save PNG or SVG, share. A4 label sheets from `text \| code \| copies` lines on any of the built-in stocks (searchable) or a custom size, with a preview of the first page; save or share the PDF. The 97 product marks with search, category filter and a detail view (purpose, warnings, licence notes); save SVG or PNG at any width. |

### Mail, calls, calendar, notes and contacts

These screens (source set `src/comm`, built into `office`, `eml42`, `com42`, `cal42` and `not42`; the editors build
`src/nocomm` instead) call the engine's `MailEngine`, `CallsEngine`/`CallsSafety`, `CalendarEngine`, `NotesEngine` and
`ContactsEngine` through UniFFI; protocols, storage, parsing and recurrence stay in Rust. Each app keeps its data in its
own private storage (`files/EML42`, `COM42`, `CAL42`, `NOT42`, `Contacts`); separate apps cannot share contacts. Nothing
in them is uploaded except what the user sends: mail through their own servers, chats and calls through the relay.

| App | What it does |
| --- | --- |
| EML42 | Accounts by address (provider settings from the engine) or by server (IMAP/SMTP host, port, TLS/STARTTLS/none, user name), **Test connection** before adding. Passwords are encrypted with an Android Keystore AES-GCM key through the engine's `MailSecrets` store and never written in plain text. Mailboxes (special folders first), All/Unread/Flagged filters, search, pull to check. Reading: headers, text or HTML in a WebView with JavaScript, file and content access off and every network load blocked until **Load remote content** for that message; links open in the browser; attachments are saved with the system dialog; **Share** sends the message as `.eml`. Reply, Reply All, Forward (attachments kept), Archive, Delete. Compose: To/Cc/Bcc with suggestions from Contacts, attachments from the picker, draft kept or discarded on close; failed sends stay in the Outbox. Import `.eml`/`.mbox` (Open with or the menu), export a mailbox as `.mbox`. A background check (WorkManager, every 15 minutes, only with a network and only when turned on in Settings) posts one notification per new message that opens it. Opens `mailto:` links and files shared to it. |
| COM42 | Sign in with Dannie ID in the browser (Custom Tabs; PKCE at `login.dannie.cc`, redirect to a loopback address on the device, RFC 8252); **Account & contacts** (`kc_action=dncc-passport`) and **Delete Account** (`kc_action=zp-delete-account`) open the same pages. No password or contact fields in the app. Meetings and chats: new video/voice meeting or chat, join by `com42://` or `https://com.off42.cc/join/<slug>` link (Open with, paste, or the Join sheet), saved messages; a direct chat with a contact who has a Dannie ID, or **Add by Dannie ID…** (signed in; the exact
`DN-XXXXXXXXXX`, looked up on the relay). **Room Details** lists the room's people as the relay sees them (host, guests,
you); the host can **Remove from Room** (they may come back by the link), **Ban** and **Unban**, each after a
confirmation. Without a Dannie ID the engine gets a room token from the relay for each room (kept in memory, renewed);
signed in, the 5-minute access token is renewed (`refreshIfNeeded`) before account requests (heartbeat, presence,
invitations, events), and an ended session signs the app out. Sign out also unlinks the account from the relay. Messages: text, files up to 8 MB (opened through the app's `FileProvider`), replies, reactions, delete for me or for everyone, delivery/read marks, export as text, presence of the other person. Calls: an invitation by Dannie ID rings the other side; the call itself runs in a WebView of the relay's call page with camera and microphone granted only after the runtime permissions and only for the relay's own origin, with native controls (mute, camera, flip, participants with admit/admit all/mute/**Remove from Call**, copy link, leave or **End for Everyone** for the host). Incoming calls: a notification with Answer/Decline and a full-screen dialog with a busy reply, while COM42 is open (no push service, see Limits). Safety: the terms are accepted before the first message, file, call or join, also for guests; **Report…** (reasons, details, optional **Also block**) opens a mail to info@dnn.cc with the report, or copies it when no mail app exists; blocked people are hidden in chats and calls, their calls are declined, and Settings lists them with **Unblock**. |
| CAL42 | Day, Week and Month views (engine layout and month grid, the week start of the locale), events with all-day, start/end, time zone of the device, repeat (daily … yearly; edit one occurrence or all), alert (at start, 5/15/60 minutes, 1 day before; exact alarms where allowed, rescheduled after boot, time or time-zone change), location, notes, calendar, and a COM42 call link to add or join. Quick add from a sentence. Calendars: show/hide, add a local one, subscribe to an `https`/`webcal` address (fetched when added, **Refresh subscriptions** in the menu), remove. Import `.ics` (Open with or the menu), export as `.ics`. **Device calendars** (off by default; asks for calendar access only when turned on) mirrors the phone's calendars read-only into CAL42 and lets an event be copied to a device calendar. |
| NOT42 | Notes on walls (a default wall plus your own), list with pins, tints, tags and search; the editor writes Markdown with an autosave, tasks (`- [ ]`) can be ticked in place, `[[wiki links]]` open or create the linked note and backlinks are listed. Trash with restore and empty. Import Markdown/text files or an export archive, export a wall as a ZIP. Opens Markdown and text files shared to it. No network permission. |
| Contacts | Shared by the communication screens of one app (EML42 and COM42 show it in their menu; the combined preview in its drawer): list, search, add and edit (name, e-mail, phone, company, Dannie ID, note), write a mail, start a video call (when the contact's Dannie ID is registered) or dial. vCard import and export. **Sync with device contacts** (off by default; asks for contact access only when turned on) reads the phone's address book into Contacts; edits of linked contacts are written back when the app may write. Never uploaded. |

The communication screens use the cross-platform kit (app bar, sheets, quick actions, lists) with each app's accent.
Interface icons come from the suite set; the call controls use `wave`/`xCircle` for the microphone and
`camera`/`eyeOff` for the camera, because the set has no microphone icons.

Files are opened with the section's **Open file** button (`ACTION_OPEN_DOCUMENT`), from other apps ("Open with",
`ACTION_VIEW`) or by sharing to OFF42 (`ACTION_SEND`). Results are saved with the system save dialog
(`ACTION_CREATE_DOCUMENT`) or shared through a `FileProvider` limited to the app's `cache/shared` folder. Engine calls
run on `Dispatchers.Default`. Each open file and its undo or redo step have a private, backup-excluded working copy. Android restores these copies when returning to the same task after process death. Closing a file removes its working copy. Before showing the save dialog, the app stages the output in private, backup-excluded storage so the selected destination can still be written after process recreation. Each shared attachment has its own temporary URI.

The navigation and editor headings use the same full-colour product icons as the desktop and web apps. Each independent app has its own launcher icon. The combined preview uses the OFF42 group mark (files on a shelf, `scripts/export-suite-icon.py`) as an adaptive icon with a monochrome layer for themed icons. The theme follows the system light/dark setting.

### Languages

The UI is in the 20 languages of the site and the web app (Arabic right-to-left), with Android 13's per-app language
setting (`res/xml/locales_config.xml`). `res/values*/strings.xml` are generated by
[`scripts/generate-strings.py`](scripts/generate-strings.py) from the web app's `web/src/locales/*.json` and the
Android-only strings in [`scripts/strings-android.json`](scripts/strings-android.json); rerun it after changing either.
As in the web app, messages from the engine are in English, stamp template titles exist in English, Russian and
Turkish only, and their field labels and categories are English.

### Limits

Opening a file from a provider, reading a thumbnail source or importing a referenced picture stops at one quarter of the maximum Java heap, including streams with no reported length. Sharing and copying use streams. Shared items with identical names have separate paths. Old share copies are eligible for cleanup on the next share after seven days.

Each older Undo or Redo stack also has a byte budget of one eighth of the maximum Java heap, capped at 96 MiB. One version per stack can exceed this estimate. Live files, previews and editor data use additional memory.

Office edits cover paragraph text, cell input and slide text and notes (Markdown, HTML and text files: see
Documents). Android's file picker gives no folder: Markdown/HTML pictures next to a file are read only after the user
grants access to its folder (offered once per folder; Android 11 and later do not let apps be granted the root of
the storage or the Download folder itself), and a picture inserted from the device is referenced by its file name only. Markdown/HTML and text
files keep up to 200 Undo steps in memory; after the process is recreated one step is kept, as for other files. Adding pictures or tables, arranging slide
objects, annotating PDFs and OCR remain outside the tablet editor. The signature
tool exports a drawn image. Large files are read into memory.

Communication apps: there is no push service (no Firebase): incoming calls and chat messages arrive only while COM42 is
open and polling the relay (every 2.5 s), and mail is checked at most every 15 minutes by WorkManager. Sign-in returns
to a loopback address on the device, the only redirect registered for the `off42` client; a custom-scheme or App Link
redirect would need a client change at `login.dannie.cc`. The call page is opened with `callPageUrlWithCredentials`: this
device's room token (and, for rooms it organises, the host key) in the URL fragment, never the account's access token.
`window.COM42_BEARER` is not set on Android because the engine does not hand the access token to the app; in a call
the page acts with the room token as this device. `https://com.off42.cc/join/`
links are offered to COM42 without App Link verification (the relay publishes no `assetlinks.json`), so Android asks
which app opens them. Alerts are exact only where Android allows (`USE_EXACT_ALARM` on Android 13 and later,
`SCHEDULE_EXACT_ALARM` granted on 12), otherwise inexact. A message shown at the bottom (snackbar) covers the action
bar until it disappears (about 4 s).

## Build

Requirements: JDK 17, the Android SDK (`ANDROID_HOME`; Gradle installs the missing platform), the Rust toolchain with
`rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android`, `cargo install cargo-ndk`, and
an NDK (`ANDROID_NDK_HOME`).

```sh
android/scripts/build-rust.sh            # engine .so for arm64-v8a, armeabi-v7a, x86_64 + Kotlin bindings + host library
cd android
./gradlew assembleDoc42Debug             # app/build/outputs/apk/doc42/debug/app-doc42-debug.apk
./gradlew testOfficeDebugUnitTest lintOfficeRelease  # JVM tests use the host engine
./gradlew bundleDoc42Release             # app/build/outputs/bundle/doc42Release/app-doc42-release.aab
```

For a different product, replace `Doc42` in the task name with `Xls42`, `Ppt42`, `Pdf42`, `Img42`, `Scn42`, `Lbl42`, `Eml42`, `Com42`, `Cal42` or `Not42`. Use `Office` for the combined preview. `connectedDoc42DebugAndroidTest` exercises the document app on an emulator or device. The corresponding task for each product captures its own screenshots.

`build-rust.sh` writes `app/rust-out/` (ignored by git): `jniLibs/<abi>/liboff42_mobile.so` (profile
`mobile-release`: LTO, stripped), `kotlin/cc/off42/mobile/off42_mobile.kt` (generated by UniFFI from the built library)
and `host/` (the library for the machine that builds, for unit tests). Gradle stops with a hint when the bindings are
missing. `OFF42_SKIP_ANDROID=1 android/scripts/build-rust.sh` builds only the bindings and host library: enough to
compile, lint and unit-test, but the APK then has no engine library and cannot run.

## Tests

- `cargo test -p off42-mobile`: the bindings against the cores (formats, typed errors, generators).
- `./gradlew testOfficeDebugUnitTest`: Kotlin engine layer on the JVM (grid geometry, language codes, MIME mapping, file
  loading, typed exceptions, deterministic generators); `TextFilesTest` covers Markdown/HTML/text routing, the
  formatted view's blocks and commands (typing, formatting, styles, lists, links, pictures, tables, Replace All, Undo
  as a source edit), byte-exact saving and the text editor's Return/Tab/shift/comment edits, tokens and encodings.
- `./gradlew testOfficeDebugUnitTest` also runs [`CommGlueTest`](app/src/testComm/java/cc/off42/office/comm/CommGlueTest.kt):
  mail sync, reply and send against local fake IMAP/SMTP servers
  ([`FakeMail.kt`](app/src/fakesComm/java/cc/off42/office/comm/fakes/FakeMail.kt), 127.0.0.1 only), passwords kept only in
  the secret store, a wrong password as an authentication error, the sign-in links' `kc_action` values, terms, blocking
  and the report mail, the incoming-call notification payload and remote-content detection.
- `./gradlew connectedOfficeDebugAndroidTest` also runs
  [`CommUiTest`](app/src/androidTestComm/java/cc/off42/office/comm/CommUiTest.kt) and `CommProductTest`: mail account
  setup through the sheet, reading with remote content blocked and a reply delivered to the fake SMTP server, a `mailto:`
  link; calendar event with an alert (the alarm list is checked) and deletion, `.ics` opened from another app, quick add;
  notes with a task and a wiki link; contacts add/search/export; COM42 terms gate, chat through a fake relay
  ([`FakeRelay.kt`](app/src/androidTestComm/java/cc/off42/office/comm/FakeRelay.kt), with a stand-in call page), report
  mail with Also block, Unblock in Settings, the call screen's native controls (mute, admit, Remove from Call,
  leave), and the host removing, banning and unbanning people in Room Details. The fake relay follows the relay API of
  2026-12-20 (`server/com42-relay/API.md`): room tokens from `token`/`create`, `Authorization: Bearer` required on room
  endpoints, sender identity from the token, `members`/`remove`/`ban`/`unban`. Debug builds allow plain HTTP to 127.0.0.1 only for these fakes (`src/debug`); release builds do not. Each
  standalone app runs the tests of its own screens (`connectedEml42DebugAndroidTest`, …); the others are skipped.
- `./gradlew connectedOfficeDebugAndroidTest` (needs a device or emulator):
  [`AppTest`](app/src/androidTest/java/cc/off42/office/AppTest.kt) opens every fixture format
  ([`app/src/androidTest/assets/fixtures`](app/src/androidTest/assets/fixtures)) in its viewer, opens a file through an
  `ACTION_VIEW` content URI, converts MD → DOCX, DOCX → ODT (through the package-parts question), CSV → ODS and
  PPTX → ODP through the real Save button with the system save dialog answered by an Espresso-Intents stub and checks
  the written files with the engine, edits Markdown in the formatted view (typing, Bold, Undo/Redo, Heading 2) and
  saves it, applies a Text-view edit as one step when switching back, checks the view buttons per format (DOCX, MD, HTML, TXT, RS) and their place in the status bar, and the Save As… format list, loss line and the switch to the saved file, edits a CRLF/BOM Python file in the text editor
  (Return indentation, Toggle Comment, Undo, Go to Line, Wrap Lines) and checks the saved bytes, saves a text file as
  DOCX, generates codes, a label sheet, marks, signatures and a stamp, rotates the device with an unapplied edit on the second worksheet, checks the saved cells, and switches to dark mode with a file open. A GIF opened by MIME type is rotated, undone, redone and exported with its pixels checked. It writes the Play screenshots to test storage.
  [`ProductArtworkTest`](app/src/androidTest/java/cc/off42/office/ProductArtworkTest.kt) compares the rendered colours of all seven section icons with their product artwork.

- `python3 scripts/ui-tests.py` runs the emulator tests in levels: first one smoke test per area (home, doc, xls, ppt,
  pdf, image, label, scan, text, tablet, files, video, system, product, mail, calendar, notes, contacts, calls —
  19 tests); only if one fails, every test of
  the failed areas (a smoke failure that passes there is reported as flaky); if that still fails, the whole suite.
  `--level smoke|area|full`, `--areas xls,home` and `--list` (areas and their tests) choose a level by hand. A full
  `connectedOfficeDebugAndroidTest` before a release stays the complete check.

The fixtures were made by the engine from `web/test/fixtures` (`OFF42_FIXTURES=<dir> cargo test -p off42-mobile --
--ignored fixtures`), except `sample.xls`, which LibreOffice 25 wrote from `sample.xlsx`
(`soffice --headless --convert-to xls`) because the engine cannot write XLS.

## CI

[`.github/workflows/android.yml`](../.github/workflows/android.yml) on `ubuntu-latest`:

1. **engine**: `cargo test -p off42-mobile`, cargo-ndk build of the three ABIs with the runner's NDK, Kotlin bindings.
2. **build** creates the preview artifacts and the seven independently installable release AABs. It checks the package identities, API targets, declared permissions, three native ABIs, and 16 KB alignment for 64-bit ELF libraries.
3. **emulator** runs the preview tests and individual product scenarios on a Pixel 6 and Pixel Tablet emulator. The workflow saves screenshots and test reports as artifacts.

The iOS build of the same bindings runs in the iOS workflow ([ios/README.md](../ios/README.md)).

## Release

The release bundle is minified with R8 (`proguard-rules.pro` keeps JNA and the bindings). CI signs it only when the
repository has the secrets `ANDROID_KEYSTORE_BASE64` (base64 of the keystore), `ANDROID_KEYSTORE_PASSWORD`,
`ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD`; locally, set `ANDROID_KEYSTORE_FILE` and the same variables. Without
them the AAB is unsigned. `OFF42_VERSION_CODE` sets the version code (default 1). Store listing, data-safety answers
and what is still needed for Play are in [play/README.md](play/README.md).
