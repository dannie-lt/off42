# OFF42 for Android

Seven independent Android apps use Kotlin, Jetpack Compose and the shared [Rust engine](../rust/crates/off42-mobile). Each has its own launcher entry, private storage and Google Play package. Android 8.0 (API 26) is the minimum and API 36 is the target.

| App | Google Play package | First screen |
| --- | --- | --- |
| DOC42 | `cc.off42.doc42` | Documents |
| XLS42 | `cc.off42.xls42` | Spreadsheets |
| PPT42 | `cc.off42.ppt42` | Presentations |
| PDF42 | `cc.off42.pdf42` | PDFs |
| IMG42 | `cc.off42.img42` | Images |
| SCN42 | `cc.off42.scn42` | Scan pages using the system camera or import an image, then save one or more pages to PDF |
| LBL42 | `cc.off42.lbl42` | Labels, codes and product marks |

Each file editor accepts its own formats through Android's system picker, **Open with** and sharing. SCN42 can hand a temporary output URI to the device's camera app. The seven products have no network permission. The original combined **OFF42** preview keeps its `cc.off42.office` package for existing installations.

## Screens

The Android apps follow OFF42's cross-platform design system, shared with Windows, Linux and the web. They do not copy the iPhone and iPad screens. See [DESIGN.md](../DESIGN.md#two-design-systems--decided-2026-12-19).

In the combined preview on a portrait phone the home screen's bottom bar switches between **Recent**, **Starred** and **On this device**; the menu button opens the drawer with storages, the other apps, Settings and About. Wider windows keep the drawer open beside the files, and editors use a navigation rail. A wide tablet shows the file list beside its viewer. A short landscape window gives the viewer the full width beside the rail. A sheet or slide selection and text being edited stay in place when you rotate the screen.

In a narrow viewer, tap **Save as** and choose the format. A wide viewer shows the formats directly. Android opens its save dialog with the suggested filename.

| Section | What it does |
| --- | --- |
| Documents | Create a DOCX or edit a paragraph in an opened document. Opens DOCX, Word 97 DOC, ODT, RTF, EPUB, Markdown, HTML, TXT, logs and source/configuration files (JSON, XML, YAML, Python, …). The view buttons at the right end of the bottom status bar follow the format (Ctrl+1/2/3 on a hardware keyboard; the last choice per group is remembered): DOCX/DOC/ODT/RTF have **Pages** (the engine's paginated layout, the same pages as Save As PDF, drawn by `PdfRenderer` as separate sheets on a grey desk; vertical scrolling, two-finger zoom 100–400%; read-only, laid out again 0.4 s after an edit from **Edit**; a page-wide HTML sheet if the engine cannot lay the document out) and **Continuous** (text to the screen width), EPUB has **Continuous** only, Markdown and HTML have **Continuous** and **Text**, and plain-text/source files open in the text editor with no buttons. DOCX/ODT/RTF: preview of the engine's HTML in a WebView with JavaScript off, no file/content access and every network or subresource load blocked; format, word, character and paragraph counts in the status bar. Markdown and HTML open as their own text: the Continuous view draws headings, paragraphs, quotes, lists, code, rules, tables, `data:` pictures, pictures chosen with Insert Image and pictures read from the file's folder once access to it is granted (others by their address) and bold/italic/strikethrough/underline/code/link spans; tap a paragraph or table cell to edit it in place; the toolbar has Undo/Redo, Bold, Italic, Strikethrough, Underline (HTML only), Code, Body/Heading 1–3/Quote, bulleted and numbered lists, Insert/Edit/Remove Link, Insert Image (an address, or a picture chosen on the device referenced by its file name), Insert Table and Replace All. Markup and text files use the text editor: monospaced, line numbers, caret line tint, colouring by language, Return keeps the indentation, Tab/Shift Left/Shift Right keys above the keyboard (Tab and Shift-Tab on a hardware keyboard), Toggle Comment (Ctrl+/), Go to Line (Ctrl+L), find and Replace All, Wrap Lines and text size (remembered), and a status line with line/column, language, encoding and line ending. **Save** writes the file in its own format, encoding, byte order mark and line endings (byte-exact when unedited); **Save As…** lists the file's own format, DOCX/ODT/RTF/MD/HTML/TXT/EPUB and PDF, with one line saying what the chosen format drops, and converts through the rich path; after saving in another editable format the screen shows the saved file. PDF is the engine's paginated layout of the current text (edits included) and is saved as a copy: the screen stays on the original file with its unsaved state, as the PDF line in the list says. EPUB is saved as EPUB. A Word 97 file is read-only: **Save** opens Save As with DOCX chosen and the line “Word 97 files are saved as .docx”, and the screen then shows the DOCX; it has no **Edit**. PDF (Pages and Save As) carries the file name as title when the document has none, the file name and the device's local date and time for fields; Arabic, Hebrew, Chinese/Japanese/Korean, Thai and other scripts use the device's own fonts (the engine reads `/system/fonts`; no font packs are bundled), and colour emoji come from Android's own emoji font, drawn by the engine (COLR layers or bitmaps) with their text kept. Markdown/HTML pictures chosen with Insert Image in this session are printed. Android's picker grants the file, not its folder: when an opened Markdown/HTML file uses relative pictures the app cannot read, a notice offers once per folder to **Allow folder access** (the system folder picker, `ACTION_OPEN_DOCUMENT_TREE`, opened at the file) or **Not now**; the grant is kept as a persisted URI permission and pictures inside that folder and its subfolders are then shown in Continuous and printed. Pictures outside the file's folder (`../`) and pictures not found print as links. There is no Export. When a conversion would drop opaque Word/OpenDocument package parts, the app asks first. |
| Spreadsheets | Create a workbook, tap a cell to edit its value or formula, or enter another address. Opens XLSX, ODS, CSV and XLS (read-only). Virtualised grid (rows in a `LazyColumn`, sticky column header, row numbers, shared horizontal scroll, numbers right-aligned), sheet tabs, first 1000 rows × 100 columns. Save as XLSX/ODS/CSV or PDF (the sheet on screen with its page setup and charts, as XLS42 prints it; **PDF, all sheets** prints a workbook of several sheets whole; a copy, the screen stays on the workbook); "Sheet values as CSV". XLS saves as PDF or sheet values as CSV only. |
| Presentations | Create a deck, edit a slide title, body and notes, or add a slide. Opens PPTX and ODP as outline cards (title, bullets, tables, embedded raster pictures, notes, hidden slides) in an adaptive grid. Save as PPTX/ODP or PDF (one page per visible slide, as PPT42 draws them; a copy, the screen stays on the deck). |
| Images | View and export PNG, JPEG, BMP, still GIF and still WebP. Rotate in either direction, flip horizontally or vertically, undo and redo. Videos (MP4, MOV, 3GP, WebM, MKV) open in the video player: play/pause, ±10 s, speed 0.5–2×, seek. **Trim** sets the start and end of the current clip (at the playhead or with the range slider) and splits it at the playhead; **Clips** reorders, removes and adds clips; **Export** saves an MP4 with or without sound. Clips are copied without re-encoding: no quality loss, each clip starts at the key frame at or before its start, and joined clips must share their format (otherwise the app names the clip that differs). The video is played from its address and not read into memory; videos do not appear in Recent. No titles, subtitles, transitions or colour changes on Android. |
| PDF | Pages rendered on the device by Android's `PdfRenderer` at the shown width, plus the engine's page count, metadata, bookmarks, attachments and form fields. Rotate the current page, undo or redo the rotation, extract a page as a separate PDF, save a copy or share. From an open PDF, **Signatures & stamps** generates graphics for export as transparent PNG. Password-protected PDFs show a notice. |
| Labels & codes | QR, Data Matrix, Code 128 and Aztec with a live preview; save PNG or SVG, share. A4 label sheets from `text \| code \| copies` lines on any of the built-in stocks (searchable) or a custom size, with a preview of the first page; save or share the PDF. The 97 product marks with search, category filter and a detail view (purpose, warnings, licence notes); save SVG or PNG at any width. |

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

For a different product, replace `Doc42` in the task name with `Xls42`, `Ppt42`, `Pdf42`, `Img42`, `Scn42` or `Lbl42`. Use `Office` for the combined preview. `connectedDoc42DebugAndroidTest` exercises the document app on an emulator or device. The corresponding task for each product captures its own screenshots.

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
  pdf, image, label, scan, text, tablet, files, video, system, product — 14 tests); only if one fails, every test of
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
