# OFF42 for iPad and iPhone

The iPhone and iPad editions run on iOS/iPadOS 17 or later. They share the SwiftUI editors and the [Rust engine](../rust/crates/off42-mobile). Each store app has its own home-screen icon, file associations, bundle ID and signing profile. The same ID identifies its Mac counterpart in App Store Connect.

| Xcode scheme | Bundle ID | iPhone and iPad edition |
| --- | --- | --- |
| DOC42 | cc.off42.doc42 | Documents |
| XLS42 | cc.off42.xls42 | Spreadsheets |
| PPT42 | cc.off42.ppt42 | Presentations |
| PDF42 | cc.off42.pdf42 | PDF pages, signatures and stamp images |
| IMG42 | cc.off42.img42 | Images |
| SCN42 | cc.off42.scn42 | Scan pages with the system document camera or create a PDF from images chosen in Files |
| LBL42 | cc.off42.lbl42 | Label sheets, barcodes and marks |

The OFF42 scheme and its bundle ID `cc.off42.office` remain available for integration tests and development. Its six sections are described below. It has no document camera. On a supported iPhone or iPad, SCN42 requests camera access when the user starts a scan. Pages stay on the device. SCN42 can also open a PDF, rotate a page or save a selected page separately.

## Screens

On iPhone, sections, the file list and the editor open one screen at a time in both orientations.
On iPad, the sidebar, list and editor share the window when space permits. Narrow iPad windows use the stacked navigation.
The six sections are Documents, Spreadsheets, Presentations, PDF, Images and Labels & codes. The sidebar, file rows and empty editor use the same product icons as the desktop and web apps.

| Section | What it does |
| --- | --- |
| Documents | Create a DOCX or edit a paragraph in an opened document. The view buttons at the right end of the bottom status bar follow the format (⌘1/⌘2/⌘3 on a hardware keyboard; the last choice per group is remembered): DOCX/DOC/ODT/RTF have **Pages** and **Continuous**, EPUB has **Continuous** only, Markdown and HTML have **Continuous** and **Text**, and plain-text/source files open in the code editor with no buttons. Markdown and HTML open as their own text: the Continuous view is drawn natively from the engine's blocks (headings, lists, quotes, code, rules, tables as tab-aligned rows, pictures from `data:` URLs or the file's folder when readable, links and inline styles) and edited in place through the engine's commands (typing, Return, paste, Bold/Italic/Strikethrough, Underline for HTML only, Code, Body/Heading 1–3/Quote, bulleted and numbered lists, Insert/Edit/Remove Link, Insert Image, Insert Table, Find, Replace All, Undo/Redo with typing runs as one step; ⌘B/⌘I/⌘U/⌘K on a hardware keyboard); the Text view and plain-text/source files (TXT, LOG, JSON, XML, YAML, Python, Swift, ... as listed by the engine) use a code editor with line numbers, the caret line tinted, colouring by language, Return/Tab indentation in the file's own unit, an accessory row (shift, tab, comment, go to line, symbols), ⌘/ ⌘L ⌘] ⌘[ ⇧Tab ⌘+ ⌘−, Wrap Lines and text size (remembered), system find and replace, and a status line with Line/Column, language, encoding and line ending. Saving in the file's own format writes the source in its encoding, BOM and line ending (byte-exact when unedited); other formats convert through the rich path. DOCX, ODT and RTF: Pages shows the engine's paginated layout (the same pages as Save As PDF) in PDFKit as separate sheets on a grey canvas with pinch zoom; it is read-only, laid out again 0.4 s after an edit from **Edit**, and falls back to a page-wide HTML sheet if the engine cannot lay the document out. Continuous shows the engine's HTML flowing to the screen width in a `WKWebView` with JavaScript off, a non-persistent data store, every navigation but the initial page cancelled and a Content-Security-Policy that allows no network, frame or script (only inline styles and `data:` images/fonts); format, word, character and paragraph counts in the status bar. The save menu has **Save** and **Save As…**: a format list (the file's own format, DOCX/ODT/RTF/MD/HTML/TXT/EPUB and PDF) with one line saying what the chosen format drops; after saving in another editable format the screen shows the saved file. PDF is the engine's paginated layout of the current text (edits included) and is saved as a copy: the screen stays on the original file with its unsaved state, as the PDF line in the list says. EPUB and Word 97 DOC open from Files and "Open in" (both apps' document types). EPUB is saved as EPUB. A Word 97 file is read-only: **Save** opens Save As with DOCX chosen and the line “Word 97 files are saved as .docx”, and the screen then shows the DOCX; it has no **Edit**. PDF (Pages and Save As) carries the file name as title when the document has none, the file name and the device's local date and time for fields, and the Markdown/HTML pictures readable in the file's folder (others print as links). iOS apps cannot list the system fonts, so before laying a document out the app registers with the engine the Core Text faces iOS uses for the scripts it needs (Arabic, Hebrew, Chinese/Japanese, Korean, Thai, …) and the document's own families when iOS has them, by their font files (the URL Core Text gives; the engine maps the file and reads only what it prints) or, when a file cannot be read, table by table from Core Text; the engine draws colour emoji itself from the system's Apple Color Emoji (its sbix bitmaps, including the compressed `emjc` images of current iOS) and embeds them as pictures with their text. No font packs are bundled. There is no Export. When a conversion would drop opaque Word/OpenDocument package parts, the app asks first. |
| Spreadsheets | Create a workbook, tap a cell to edit its value or formula, or enter another address. XLSX, ODS, CSV and XLS (read-only): grid with lazy rows and pinned column letters, numbers right-aligned, sheet tabs along the bottom, first 1000 rows × 100 columns. Save as XLSX/ODS/CSV or PDF (the sheet on screen with its page setup and charts, as XLS42 prints it; **PDF, all sheets** in the same menu prints a workbook of several sheets whole; a copy, the screen stays on the workbook); "Sheet values as CSV". XLS saves as PDF or sheet values as CSV only. |
| Presentations | Create a deck, edit a slide title, body and notes, or add a slide. PPTX and ODP show each slide's title, bullets, tables and embedded raster pictures, with speaker notes below and hidden slides dimmed. Thumbnails move below the slide when the editor is narrower than 600 points and sit beside it in wider editors. Save as PPTX/ODP or PDF (one page per visible slide, as PPT42 draws them; a copy, the screen stays on the deck). |
| Images | View and export PNG, JPEG, BMP, still GIF and still WebP. Rotate in either direction, flip horizontally or vertically, undo and redo. |
| PDF | Pages rendered by PDFKit (`PDFView`, continuous, with a page indicator); the engine's page count, metadata, bookmarks, attachments and form fields in an info sheet; rotate the current page with undo and redo, extract a page as a separate PDF, save a copy or share. In an open editable PDF, the page menu opens **Handwritten signature** and **Stamp**. Each tool displays the current PDF filename and saves or shares its artwork as a transparent PNG. Password-protected PDFs show a notice. |
| Labels & codes | Codes: QR, Data Matrix, Code 128, Aztec with a live preview; save PNG or SVG, share. Label sheets: A4 sheets from `text \| code \| copies` lines on a built-in stock (searchable) or a custom size, with a preview of the first page; save or share the PDF. Product marks: the 97 marks with search, category filter and a detail sheet (purpose, warnings, licence notes); save SVG or PNG at any width. |

Engine calls are synchronous; the app runs them in detached tasks (`Engine.run`) and keeps the UI on the main actor.
Open files live in memory in `AppModel` for the session, so rotation, size-class changes and dark mode keep them.
A file received through "Open in" is copied by iOS into `Documents/Inbox`; the app reads it and deletes that copy
(`LSSupportsOpeningDocumentsInPlace` is off). ShareLink writes the shared bytes to the app's temporary folder only
when a destination asks for them.

Mail, calls, calendar and notes take files and links from other apps through the same `AppModel.open(url:)`: `.eml`
and `.mbox` go to EML42 (imported, a single message opens), `.ics` and `webcal://`/`webcals://` links to CAL42 (import,
subscription), `.vcf` contact cards and `com42://` call links to COM42 (contacts are added; a link joins its call). The
combined app declares these document types and URL schemes; the store editions declare only their own (EML42: mail
message; COM42: contact card, calendar invitations, `com42`; CAL42: calendar, `webcal`; NOT42: Markdown and plain text,
which it imports as notes). Privacy texts are kept where the code asks for that access: camera and microphone for COM42
calls and voice messages, Contacts for EML42 address suggestions and COM42 contact import, full calendar access for
CAL42's system calendars (contact pickers and the system event editor need none). Photos are only picked through the
system picker, so no Photos text is declared.

COM42 safety (2026-12-20): Block (message, direct chat, contact or call participant; per Dannie account, on the
device: hidden messages with Show, call invitations declined without ringing, presence hidden, no adding or calling),
Report… (a prefilled email to info@dnn.cc in Mail that the user sends; reason, details, reporter Dannie ID, reported
person, room, message ID, time and text; optional Also block) and, for the host, Remove from Call. Settings ›
Blocked People lists and unblocks. Deleting the account also removes the COM42 directory entry
(`/api/users/unlink-dnn`), as on the Mac. Relay requests carry the login.dannie.cc access token (refreshed a minute
before it expires) or, for guests, a room token from the relay; the organizer's host key and room token reach the call
page only in the URL fragment (`server/com42-relay/API.md`; relay rework of 2026-12-20, not yet deployed).

Network and privacy per edition (2026-12-20). The screens of the four suite apps live in `OFF42/Views/Suite`;
[`project.yml`](project.yml) adds them only to the apps that show them (OFF42: all four; EML42 `Eml*`, COM42 `Com*`,
CAL42 `Cal*`, NOT42 `Not*`), with the compilation conditions `SUITE_MAIL`, `SUITE_COM`, `SUITE_CAL` and `SUITE_NOTES`
guarding `RootView.suiteRoot`. The seven editors therefore contain no mail, call or calendar-subscription code:

| Edition | Network | Data the publisher receives | Privacy manifest |
| --- | --- | --- | --- |
| DOC42, XLS42, PPT42, PDF42, IMG42, SCN42, LBL42, NOT42 | none | none | [`PrivacyInfo/Editors`](PrivacyInfo/Editors/PrivacyInfo.xcprivacy) |
| EML42 | IMAP/SMTP (Network.framework) to the user's own mail servers; remote content in messages is blocked | none | [`PrivacyInfo/EML42`](PrivacyInfo/EML42/PrivacyInfo.xcprivacy) |
| CAL42 | `URLSession` fetches of the webcal/https subscriptions the user adds | none | [`PrivacyInfo/CAL42`](PrivacyInfo/CAL42/PrivacyInfo.xcprivacy) |
| COM42 | relay `https://com.off42.cc` (rooms, chat, files, presence, call page in `WKWebView`, media through TURN); Dannie ID sign-in at `login.dannie.cc` (PKCE, loopback redirect) | Dannie ID and display name, chat messages, files and voice messages sent in chats; call media is relayed, not stored; address books are never uploaded | [`PrivacyInfo/COM42`](PrivacyInfo/COM42/PrivacyInfo.xcprivacy) |
| OFF42 (combined) | all of the above | as COM42 | [`PrivacyInfo/OFF42`](PrivacyInfo/OFF42/PrivacyInfo.xcprivacy) |

[`scripts/check-app-bundle.sh`](scripts/check-app-bundle.sh) checks this table on a built `.app`: which suite screens
are compiled in, the networking APIs (none allowed for the editors and NOT42), the publisher's addresses (COM42 and
OFF42 only), the declared collected data types and the URL schemes. The App Store answers are in
[appstore/ios/README.md](../appstore/ios/README.md#app-privacy-nutrition-label).

Style: the Apple design system shared with the Mac apps (see [DESIGN.md](../DESIGN.md#phone-and-tablet-editors)): system colours, OFF42's Apple interface icons, rounded rectangles instead of capsules, editor tools in a floating dock with labels, "+" and Places in the files screen's top row, the large title and a full-width search field; native iOS idioms (inset grouped lists, toolbar menus, sheets, searchable lists), the accent colours of the
approved redesign per section (documents `#2f6fde`, spreadsheets `#1e8e4f`, presentations `#e0891b`, PDF `#d23f31`,
labels `#0b8a8a`), light and dark mode from the system, Dynamic Type for all UI text (slides are
drawn at the slide's own scale), VoiceOver labels (grid cells read their address and value, slides their number and
title, images their content). The store icons use the corresponding Mac app artwork. The combined app uses the OFF42 group mark, files on a shelf (`scripts/make-icon.py`, drawn by `scripts/make_icon.swift`).

### Languages

The 20 languages of the site and the web app, Arabic right to left. [`OFF42/Localizable.xcstrings`](OFF42/Localizable.xcstrings)
is generated by [`scripts/generate-strings.py`](scripts/generate-strings.py) from the web app's `web/src/locales/*.json`
(through the key table of the Android generator, `android/scripts/generate-strings.py`), the Android-only strings
(`android/scripts/strings-android.json`) and the iOS wording in [`scripts/strings-ios.json`](scripts/strings-ios.json);
rerun it after changing any of them (CI fails when the catalog is out of date). Strings whose keys the redesigned web
app dropped (`save_as`, `doc_stats`) are kept, with their 20 translations, in `strings-ios.json`. As on Android and the web, engine
messages are in English, and stamp template titles exist in English, Russian and Turkish only.
The privacy texts of Info.plist are localized in the 20 languages by
[`InfoPlist/InfoPlist.xcstrings`](InfoPlist/InfoPlist.xcstrings) (combined app, EML42, COM42, CAL42) and
`SCN42/InfoPlist.xcstrings` (SCN42's camera text); `scripts/prepare-store-targets.py` keeps their English sources in
each edition's Info.plist.

### Limits

DOC42, XLS42 and PPT42 keep pending edits in the open editor until serialization succeeds. Leaving the editor, including a back swipe, and background saving first apply pending changes. CSV export uses the latest workbook. AutoSum leaves occupied destinations and selections ending on the last grid row unchanged. File replacement history keeps up to 50 groups with a lower ceiling for large files, estimated from 96 MiB and the largest version seen. The most recent group is retained. Search in Recents uses up to 4,000 characters.

Office edits cover paragraph text, cell input and slide text and notes. Markdown/HTML pictures in other folders
are not readable by path on iOS: they show a placeholder, and Insert Image embeds a picture from another folder as a
`data:` URL. The text editor has no page view (Pages | Text) on iPhone and iPad. Adding pictures or tables, arranging slide
objects, annotating PDFs and OCR remain outside the tablet editor. The signature
tool exports a drawn image. Large files are read into memory. There is no share extension: OFF42 appears in the share sheet's
app row and in "Open in" through its document types. Printing is not offered.

## Build

Use bindings generated from the matching Rust tree. Environment-driven launch hooks require the Swift compilation condition `DEBUG` or `OFF42_AUDIT` and are excluded from ordinary Release builds.

The Xcode project is generated by [XcodeGen](https://github.com/yonaskolb/XcodeGen) from [`project.yml`](project.yml);
`*.xcodeproj` is not committed. Requirements: Xcode 16 or later with the iOS SDK, `brew install xcodegen`, the Rust
toolchain with `rustup target add aarch64-apple-ios aarch64-apple-ios-sim`.

```sh
sh rust/scripts/build-mobile-apple.sh     # rust/build/apple: Off42MobileFFI.xcframework, swift/Off42Mobile.swift
cd ios && xcodegen generate               # seven store editions and the OFF42 integration scheme
xcodebuild -project OFF42.xcodeproj -scheme OFF42 -destination 'platform=iOS Simulator,name=iPhone 16 Pro Max' test
```

The app target compiles the generated `Off42Mobile.swift` and links the static engine library from the XCFramework
(`liboff42_mobile.a`, profile `mobile-release`: LTO, stripped). `ExportOptions.plist` is the template for App Store
exports. Strings, listing texts and the icon are regenerated with `python3 ios/scripts/generate-strings.py`,
`python3 appstore/ios/make_listings.py` and `python3 ios/scripts/make-icon.py` (Pillow).

The iOS build prepares an isolated copy of the locked Rust workspace. Its ZIP readers accept unencrypted Office
entries. Core Graphics and PDFKit handle protected PDFs on the device. Files that require a password show the lock
notice. For a protected PDF readable without typing a password, the editor can display the pages and document info,
and Save a Copy preserves the original bytes. The page editor requires an unprotected document for rotation and extraction.
The dependency patches and their ZIP regression checks are in [apple-store-deps](../rust/scripts/apple-store-deps/).

GitHub Actions runs the device build and simulator tests. The same tests run locally on a Mac with Xcode and an
installed iOS Simulator runtime. Use an iPhone or iPad listed by `xcrun simctl list devices available` as the destination.

## Tests

- `cargo test -p off42-mobile` (Android workflow): the bindings against the cores.
- `OFF42Tests` (XCTest, hosted in the app, real engine): every fixture of
  [`android/app/src/androidTest/assets/fixtures`](../android/app/src/androidTest/assets/fixtures) opens in its
  viewer's content (document HTML text, spreadsheet A1, slide titles, PDF pages, with PDFKit's page count equal to the
  engine's); conversions MD→DOCX, DOCX→ODT (package-parts error, then with consent), CSV→ODS, PPTX→ODP, XLS values →
  CSV; the model's Save as flow including the question and the bytes handed to the save dialog; file names and types;
  grid helpers; Markdown/HTML and text files (`TextFileTests`: routing, byte-exact saving, formatted-view commands,
  typing coalesced into one Undo step, the Markup view applied as one step, BOM/CRLF/UTF-16 kept, code editor
  helpers, the model's Save as and close question); the seven product icons in the compiled asset catalog; the page's Content-Security-Policy; codes, label sheets, marks, signatures (deterministic per seed)
  and stamps; language codes; and the compiled String Catalog: all keys in all 20 languages with the same format
  arguments as English.
- `OFF42UITests` (XCUITest, iPhone and iPad simulators): opens every fixture format in its viewer and checks what is
  shown (web page text, cell values, slides, PDF pages and info); converts MD→DOCX, DOCX→ODT (answering the
  package-parts alert), CSV→ODS, PPTX→ODP and XLS→CSV values through the toolbar Save as menu and checks the written
  files with the engine. Markdown: typing in the formatted view, the Markup view, Undo/Redo, Bold and Save as
  MD (byte-exact when unedited)/DOCX; HTML: Insert Link; a Python file with CRLF: status line, Go to Line, Toggle
  Comment, Undo/Redo and Save in its own line ending. The workbook test also attaches the XLSX containing the value entered in B2. The suite generates and saves a QR code, a label sheet, a product mark, a signature and a stamp and
  checks the PNG/PDF bytes; rotates a two-colour image and checks the saved PNG after Undo and Redo; rotates with a
  slide selected and checks its title, thumbnail layout and editor; switches the system to dark mode with a file open and checks the
  screen pixels; launches in Arabic and checks the right-to-left layout; and checks that the real document picker and
  save dialog appear. Files are opened through the same `AppModel.open(url:)` as "Open in" (launch environment
  `OFF42_UITEST_OPEN`); the system save dialog is replaced by writing into a test folder (`OFF42_UITEST_EXPORT_DIR`),
  except in the picker test.

### Focused simulator tests

Append `-only-testing:OFF42UITests/AppUITests/testSaveAsConvertsThroughTheSaveFlow` to the existing simulator test command to check all five conversions. For the presentation editor use `-only-testing:OFF42UITests/PhoneScreensUITests/testPresentationEditSlidesAndShow`. Set `TEST_RUNNER_OFF42_V2_STORE_APPS=cc.off42.ppt42` to target a previously installed PPT42 simulator build. Otherwise the presentation test can run against the combined app. Check the bundle ID in the launch log.

For a local functional run set `TEST_RUNNER_OFF42_UITEST_SKIP_GALLERY=1` to omit optional gallery images and their settling time. Leave it unset for the usual attachments and gallery generation. Pixel assertions and the independent store capture tests keep their own image checks.

In debug simulator builds, the presentation, format conversion, source editor and workbook rotation tests turn off UIKit animations for their own app launches. These tests exercise real controls and check the resulting data. They do not assess animation quality. The PDF form and scan edge tests generate disposable inputs inside the test's creation directory and wait for the edited PDF on disk before exporting a separate copy. External fixtures are still copied before editing.

## CI

[`.github/workflows/ios.yml`](../.github/workflows/ios.yml), on `macos-latest`:

1. **engine**: String Catalog and App Store listing checks, `build-mobile-apple.sh` (device and simulator libraries,
   Swift bindings, XCFramework), type-check of the bindings.
2. **build**: XcodeGen, separate Release archives for the seven editions and the combined development target, [`scripts/check-app-bundle.sh`](scripts/check-app-bundle.sh)
   (privacy manifest, document types, every required-reason C API the binary references declared in the manifest, no
   networking API in the editors, the network use and collected data of the suite apps as in the table above), the IPA as
   artifacts `<APP>-ios-ipa` for the editions and `off42-ios-ipa` for the combined target. See the job summary for sizes and signing status.
3. **test** (iPhone and iPad): a fresh simulator of the newest 6.9-inch iPhone ("Pro Max") and 13-inch iPad Pro with
   the newest iOS runtime ([`scripts/create-simulator.py`](scripts/create-simulator.py)), status bar at 9:41, unit
   and UI tests. The store galleries are `store-editors-iphone` and `store-editors-ipad`, with two captures from each installed edition. The combined target's regression screenshots are `ios-screenshots-iphone-6.9` and `ios-screenshots-ipad-13`. CI retains the result bundle after a failure.

## Signing and release

For a local export, install the team’s Apple Distribution identity and place the seven current App Store provisioning profiles in one directory, named `DOC42.mobileprovision`, `XLS42.mobileprovision`, `PPT42.mobileprovision`, `PDF42.mobileprovision`, `IMG42.mobileprovision`, `SCN42.mobileprovision` and `LBL42.mobileprovision`. Replace `YOUR_TEAM_ID` with the identifier shown under **Membership details** in Apple Developer. Set `IOS_PROFILES_DIR` to the folder holding those files. Run the command at the repository root after generating the Xcode project.

```sh
IOS_TEAM_ID=YOUR_TEAM_ID IOS_PROFILES_DIR="$HOME/off42-profiles/ios" \
IOS_STORE_OUTPUT=build/store-ios/signed ios/scripts/archive-store.sh
```

Each edition gets an XCArchive under `archives/<APP>.xcarchive` and a verified IPA under `ipa/<APP>/<APP>.ipa` in the output directory. To rebuild one edition, append its scheme name to the command. Set `IOS_BUILD_NUMBER` when incrementing the version's build number. An isolated Xcode project using a reviewed engine snapshot can be selected with `IOS_XCODE_PROJECT`.

CI can sign the archive and export an App Store IPA with `app-store-connect` and the manual signing profile for the selected edition. Without signing credentials the workflow produces inspection archives.

| Secret | Content |
| --- | --- |
| `IOS_TEAM_ID` | The Apple Developer Team ID |
| `IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64` | base64 of the "Apple Distribution" certificate with its private key (.p12) |
| `IOS_DISTRIBUTION_CERTIFICATE_PASSWORD` | the .p12 password |
| `IOS_<APP>_APP_STORE_PROFILE_BASE64` | base64 of the corresponding edition's App Store provisioning profile, such as `IOS_DOC42_APP_STORE_PROFILE_BASE64` |
| `IOS_APP_STORE_PROFILE_BASE64` | optional App Store provisioning profile for the combined development target `cc.off42.office`, encoded as base64 |
| `APP_STORE_CONNECT_API_KEY_ID`, `APP_STORE_CONNECT_API_ISSUER_ID`, `APP_STORE_CONNECT_API_KEY_BASE64` | an App Store Connect API key (base64 of the .p8); used only when the workflow is started by hand with "upload" |

The build number is the workflow run number. A manual upload applies to the selected signed store editions. The listing, privacy
answers and the owner's steps are in [appstore/ios/README.md](../appstore/ios/README.md).

### Saving copies

When the original is editable in place, saving a copy under another name keeps the original open.
The copy and the original have separate save states. The original still participates in automatic saving.
For files without a writable source, a successful export of the current revision in its own format still marks the draft as saved.

### Check saving without a simulator

After generating the Swift bindings and matching host library with `sh rust/scripts/build-mobile-apple.sh`,
run these commands from the repository root on a Mac. They use the default Cargo target directory.

```sh
mkdir -p build
swiftc -parse-as-library -j1 -Xcc "-fmodule-map-file=$PWD/rust/build/apple/swift/Off42MobileFFI.modulemap" \
  rust/build/apple/swift/Off42Mobile.swift ios/OFF42/Support/EditorSaveQueue.swift \
  ios/scripts/check-mobile-bindings.swift rust/target/debug/liboff42_mobile.dylib -o build/check-mobile
build/check-mobile
```

The check uses the editor queue and Rust host engine to exercise failed saves, retries, concurrent requests,
DOCX previews, XLSX cell values and PPTX notes. It does not exercise Files, UIKit or background execution.
