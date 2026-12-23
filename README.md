# OFF42

OFF42 is an open-source office toolkit for documents, spreadsheets, presentations, PDFs, images, scans, labels, mail (`EML42`), voice/video calls & chat (`COM42`), calendar (`CAL42`) and notes (`NOT42`). Edit files on your phone, tablet or computer, automate jobs with the `off42` CLI, or embed the Rust libraries in your own app.

[Open the web editor](https://off42.cc/app/en/documents/) · [Website](https://off42.cc/) · [Сайт на русском](https://off42.cc/ru/) · [CLI and Rust libraries](#command-line-and-rust-libraries)

<a id="install"></a>
<a id="downloads"></a>
<a id="current-status"></a>

## Apps and downloads

| Platform | Edition | Get it |
| --- | --- | --- |
| **Android 8+** | Eleven product flavors for phones and tablets in the current source tree. Each has its own package, file associations and launcher icon. The combined preview is also available from earlier builds. | [Android build workflow](https://github.com/dannie-lt/off42/blob/main/.github/workflows/android.yml) · [Build guide](android/) |
| **iOS / iPadOS 17+** | Eleven independent product targets for devices and simulators in the current source tree. Choose the editor's scheme in Xcode. Device distribution requires the profile for that bundle ID. | [Xcode build guide](ios/README.md#build) · [iOS build workflow](https://github.com/dannie-lt/off42/blob/main/.github/workflows/ios.yml) |
| **Browser** | Eleven installable web apps for documents, spreadsheets, presentations, PDFs, images, scans, labels, mail, calls, calendars and notes. In SCN42, ask it to count or move pages. | [Choose a web editor](https://off42.cc/en/download/#web) · [Web guide](web/README.md) |
| **macOS 14+** | Eleven native apps for Apple silicon, signed with Developer ID and notarized by Apple. Download one app as a ZIP or get all eleven in the disk image. | [COM42 1.2.0](https://github.com/dannie-lt/off42/releases/tag/com42-v1.2.0-macos-notarized) · [Individual apps](https://github.com/dannie-lt/off42/releases/tag/v1.1.2-macos-notarized) · [Download DMG](https://github.com/dannie-lt/off42/releases/download/v1.1.2-macos-notarized/off42-1.1.2-arm64.dmg) |
| **Windows 10 / 11** | Seven native x64 apps. Extract the full preview ZIP to run the unsigned executables. | [Download ZIP](https://github.com/dannie-lt/off42/releases/download/v1.0.0-windows-preview.10/off42-1.0.0-windows-preview.10-x64.zip) |
| **Linux** | Experimental x86_64 desktop apps and command line. | [Download tar.gz](https://github.com/dannie-lt/off42/releases/download/v1.0.0-linux-preview.4/off42-1.0.0-linux-preview.4-x86_64.tar.gz) |

On Android, iPhone and iPad, use DOC42 to edit a paragraph, XLS42 to change a formula, PPT42 to update slide notes, PDF42 to extract pages, IMG42 to rotate a photo, SCN42 to turn page images into a PDF and LBL42 to make codes and label sheets. To create a signature or stamp image, open a document in PDF42. [Store materials and product IDs](appstore/mobile/README.md) · [Compare features across platforms](PARITY.md)

In the Android source build, sharing files from different folders keeps both attachments even when they have the same name. The app copies one file at a time into temporary storage. When you send a converted copy from an editor, the file is prepared before the sharing sheet opens.

The Windows and Linux release workflows also build a download for each individual editor. A Windows ZIP contains the editor and the runtime files it uses. On Linux, extract one editor's archive and run `./install.sh` inside it to add just that editor to your applications menu. The preview links above are the existing suite downloads.

On iPhone the editor uses the full width in either orientation. On iPad the file list can stay beside the editor, and slide thumbnails move below the slide when the editor is narrow. On Android a narrow editor groups export formats under **Save as**. A wide tablet window can show the file list and the editor together. [iPhone and iPad guide](ios/README.md#screens) · [Android guide](android/README.md#screens)

### Formula support in the working tree

The Mac apps and the Rust spreadsheet engine support `ARRAYTOTEXT`, `VALUETOTEXT` and binary search in
`XLOOKUP` and `XMATCH` for sorted keys. DOC42 on macOS evaluates single-level table formulas such as
`=SUM(A2:B5)` and `=SUM(LEFT,ABOVE)`. See [Mac formula limits](docs/macos.md) before relying on imported fields.

For the Mac command line, `DOC42 --export` and `XLS42 --convert` return 2 on input errors and 3 on output errors.
`XLS42 --lo-compare --strict` also fails on differences from LibreOffice. These changes apply to the source tree.
The binaries linked above have separate release histories.

## Command line and Rust libraries

**Automate file work.** Convert office files, extract text, merge or split PDFs, and generate labels or barcodes with `off42`. Download the [notarized CLI for Apple silicon](https://github.com/dannie-lt/off42/releases/download/v1.1.0-macos-notarized/off42-cli-1.1.0-macos-arm64.tar.gz). The Linux archive includes the CLI. To install the current CLI from this checkout on macOS, Windows or Linux, run `cargo install --locked --path rust/apps/off42-cli` from the repository root. [Command reference](rust/README.md#off42-command-line-and-the-linux-preview)

```sh
off42 convert notes.md notes.docx
off42 pdf extract contract.pdf 1-3 excerpt.pdf
off42 eml parse message.eml
off42 com link team-standup --voice
off42 cal parse schedule.ics
off42 not info plan.md
```

The source build adds four groups of local commands. Run `off42 eml read message.eml` to inspect a message or `off42 not index ./notes --json` to list Markdown notes and backlinks. Use `off42 cal list calendar.ics` for simple events. The CLI calendar writer supports a subset of iCalendar. Use a new output file for `cal add` because rewriting can omit recurrence rules, alarms and time zones. `off42 com new --json` generates invitation links locally. It does not reserve a room or start a call.

**Embed the editor.** The format crates read and write files in memory. The `edit42` crate adds commands and undo for documents and workbooks. To generate a workbook from another Rust app, clone this repository alongside your project and add `edit42 = { path = "../off42/rust/crates/edit42" }` to its `[dependencies]`.

```rust
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut book = edit42::Session::blank("spreadsheet")?;
    book.apply(r#"{"command":"set_cells","range":"A1","values":[[19,23,"=A1+B1"]]}"#)?;
    std::fs::write("totals.xlsx", book.save("xlsx", false)?)?;
    Ok(())
}
```

**Current source limits.** Large documents may retain fewer Undo steps. On Android, opening a document through a provider is limited to one quarter of the app's maximum Java heap. Sharing and copying files stream the data separately. On iOS, AutoSum needs an empty destination inside the grid. The editor keeps the draft if it cannot serialize a change. See the [Android](android/README.md#limits) and [iOS](ios/README.md#limits) limits.

The browser editor uses WebAssembly bindings. The Android and iOS apps use Kotlin and Swift bindings generated with UniFFI. [Rust crates](rust/crates/) · [Editing API](rust/crates/edit42/src/lib.rs) · [WebAssembly](rust/crates/off42-wasm/) · [Mobile bindings](rust/crates/off42-mobile/README.md)

<a id="build-and-install-on-macos"></a>
<a id="regression-checks"></a>
<a id="windows-rust-workspace"></a>

**Fonts.** Documents that use Calibri, Cambria, Arial, Times New Roman or Courier New keep their line and page breaks
on computers without those fonts: the open-source [font library](rust/crates/fonts42/README.md) draws them with
metric-compatible substitutes (Carlito, Caladea, Liberation) and adds more families to the font menus. The browser
loads each font only when a document uses it. On the desktop the library is an optional font pack (Font Pack… in
DOC42 on macOS, Help ▸ Font Pack… on Linux); it is not yet published at its download address. In the Mac App Store edition, use **Install from Folder…** with a folder containing the pack's manifest. Network download is disabled there. The Windows apps draw
with a pack installed in `%LOCALAPPDATA%\off42\fonts` (or `OFF42_FONTS_DIR`) but have no menu to install it yet.

The desktop apps are DOC42 for documents, XLS42 for spreadsheets, PPT42 for slides, PDF42 for PDFs, IMG42 for images, SCN42 for scanning and OCR, and LBL42 for labels, plus four communication and productivity apps. The Mac editions include **EML42** (offline IMAP/SMTP & `.eml` mail with shared OFF42 contacts and inline quick reply), **COM42** (browser & native voice/video calls on `com.off42.cc` with acoustic stage, screen sharing + annotations and messaging), **CAL42** (24-hour week/month calendar with macOS sync, `.ics`/`webcal://` subscriptions and COM42 call links) and **NOT42** (infinite walls with pan/zoom, group frames on the canvas, cards edited in place, multi-format cards and arbitrary file attachments, plus a clean Markdown List mode). The notarized 1.1.0 disk image includes all eleven Mac apps and the command-line tool. The source tree also includes the four new apps for iPhone, iPad, Android, Windows, Linux and the browser. Features vary by platform. OFF42 account sign-in uses login.dannie.cc. See [account access](docs/OFF42-ID-AUTH.md).

All eleven Mac apps are products of one Swift package (`Package.swift`) and are built by `build.sh` and `scripts/build-mac.sh`; the four communication apps share the `SharedContacts` module and are left out of App Store builds (`SUITE42_APP_STORE=1`). Since 2026-12-19 (local builds, not yet released) the Mac apps use the Apple design system: a mode switch in the title bar, the current mode's tools in a labelled dock at the bottom, formatting next to the selection, the inspector hidden until asked for, and **View › Commands… (⇧⌘O)** to find any menu command by name. DOC42 opens in Write mode without rulers (rulers come with Layout or ⌘R); XLS42 shows sheets and selection totals in floating panels instead of a status bar; LBL42 moved Icon… to ⌥⇧⌘I to give ⌥⌘I to the inspector. EML42 adds quick reply, Undo Send (10 s), ⌃⌘A archive and ⇧⌘N get new mail; CAL42 adds event cards next to the event, natural-language quick add and ⌘T/⌘1–4; NOT42 adds separate walls, ⌘N card at the cursor and ⌥⌘G group. A polish pass on the same day added complete Russian and Turkish text to EML42 and CAL42, a PDF42 Markups list (⌃⌥⌘M) with Sign Here into signature fields, and fixed content hidden under the docks. XLS42 keeps CSV/TSV fields that start with = as text (formula-injection safety and exact round trips); such formulas are not evaluated on import.

**COM42 meetings on Mac and by invitation link (2026-12-21).** A new meeting link includes its full display title in the URL fragment. Anyone with the link can see the title. Older links without a title display the room code. The host key stays out of copied invitations. If the browser blocks playback, click **Включить звук**. If the microphone is unavailable, check the input device and permission, then click **Включить микрофон** to retry in the same call. Camera changes and collapsing the Mac call leave remote audio playing.

**COM42 release packages.** The hosted meeting page updates independently. The Mac download uses Developer ID and notarization. The standalone iOS scheme covers iPhone and iPad. After preparing the mobile engine and generating the Xcode project, run `bash ios/scripts/archive-store.sh COM42`. Set `IOS_TEAM_ID` and `IOS_PROFILES_DIR` with the corresponding `COM42.mobileprovision` to export a signed IPA. Without them this produces an inspection archive. See [iOS signing](ios/README.md#signing-and-release).

For Android, build the engine with `sh android/scripts/build-rust.sh`. From `android/`, run `OFF42_VERSION_CODE=4 ./gradlew :app:testCom42DebugUnitTest :app:lintVitalCom42Release :app:assembleCom42Release :app:bundleCom42Release` for 1.1.1 (4). Follow [Android signing](android/README.md#release) and verify the upload certificate for `cc.off42.com42` before submitting. An APK and a Play upload bundle serve different distribution channels.

On Windows and Linux build the standalone desktop client from `rust/` with `cargo build --release --locked -p com42 --bin COM42`. The standalone Windows client omits the document OCR library. To package the staged executable with licenses and Linux launcher files, use `python3 scripts/package-individual.py linux STAGE OUTPUT --app COM42` or replace `linux` with `windows`. Choose a separate output folder per platform and edition. This packaging step does not sign executables or submit packages to stores.

**COM42 1.1.1 on Mac and the meeting page.** The Mac app reads an existing login without recreating the Keychain item. Refresh updates it in place. Camera and microphone access follows macOS permissions for the main call page at `https://com.off42.cc`. A first grant, a locked Keychain or an expired login can still require interaction. Browser guests manage site permissions separately.

On a phone, tap **На весь экран** to expand the call. Some browsers only fill the tab. Tap **Без кнопок** to hide controls and tap the video to restore them. Open **•••** for more actions. Sharing your own display requires browser support. Tap **Выбрать аватар** before joining or **Мой аватар** during a call. In the published version the first tile uses initials, followed by 100 characters. The local version of 2026-12-22 has 26 moving characters and initials; **Камера** opens a menu with the camera, the camera with another background, a character that speaks for you, and a black screen with the character as a small icon. Backgrounds start with a light and a strong blur of your own room, followed by your own picture and 41 photos: homes, offices, beaches and cities. The person is cut out on your device; the first use downloads about 4 MB. The edge of hair and hands may show a little of the room, more so in a dark room or with clothes that match the chair. If the background cannot be replaced, the camera turns off. A new call starts with the camera and offers the character and background used last; returning to the same call within ten minutes after a lost connection or a closed page keeps the mode. The mouth follows your voice, and gestures grow when you raise it above your usual loudness. **V** switches between the camera and the last mode without video. Clear **Запомнить на этом устройстве** to use the selection for this meeting only. A saved choice stays in the current browser or app profile.

**Записать звонок** asks everyone for consent. Anyone can stop recording. Changes in participants end the recording. On Mac, look in **Фильмы → COM42** (8 GiB file cap). In a supported browser, choose **Скачать видео** before leaving. The browser writes to its own disk storage, or stops at about 256 MiB when it has none. Recordings combine cameras, voices and the selected shared display locally.

With current clients, expanding a camera requests higher quality for that viewer. Dense grids request live thumbnails down to 160 pixels wide. The selected display has its own quality target. Actual quality depends on the source, browser and network. Calls use direct peer connections or TURN. A layout of 100 tiles does not establish capacity for 100 callers.
**NOT42 import from Google Keep and Apple Notes (2026-12-22, Mac, NOT42 1.1.2).** **File → Import…** takes the Google Takeout `.zip` or folder: text, lists, labels, colours, pins, dates and attachments. Archived notes get their own wall, trashed ones are skipped. **File → Import from Apple Notes…** asks macOS for permission to control Notes and copies notes by folder. Locked and recently deleted notes are skipped, and checklist marks arrive as plain lists.


**Views in COM42 (2026-12-22).** **Вид** switches between an equal grid, one large person with a strip, and a presentation with a strip or with only the speaker's window. Click a tile to enlarge it, click the large one to fill the display, click or press Esc to return. A grid holds nine places on a computer and eight on a phone; **Ещё** opens the list of everyone. Someone hidden who speaks takes the place of the person silent the longest. **Следить за говорящим** gives the large place to the voice. A view changes only your own picture.

**Drawing over a presentation (2026-12-22).** Lines are common: anyone can draw and erase any line with **Ластик**. In the list of people the host, or any participant when there is no host, can stop one person from both drawing and erasing. The host can also turn off **Рисовать могут все**.

**Return after a lost network (2026-12-22).** The page keeps trying to restore a call and enters again by itself, with the same devices and shared screen. A guest admitted earlier needs no new approval for 10 minutes. The person removed by the host does. Run `node web/test/com42-layout.mjs` with the local relay for views, controls, drawing and reconnection.

**Clean voice in COM42 (2026-12-22).** The page repairs short clicks, removes noise with RNNoise, evens the voice level and slightly brightens the tone. Typing becomes quieter but does not vanish, most of all while you speak. Processing runs on your computer, adds about 40 ms, and is on by default. Turn it off for music in **Ещё → Чистый голос**. If the computer cannot keep up or the browser lacks support, the plain microphone is used. Run `node web/test/com42-voice.mjs` on macOS with the local relay and FFmpeg. Licences: `web/com42-guest/voice/NOTICE.txt`.

**COM42 call privacy and interrupted calls (2026-12-22).** A call link opened in a browser always shows the entry screen first; only the OFF42 apps enter by themselves. Push-to-talk ends when the window loses focus or is hidden. A camera that opens after you left, or after you chose the black screen or an avatar, is stopped at once. People the host declined have no access to the room's chat, and after a refusal or a guest ban neither do new guests until they are let in. A short restart of the call server, or a loss of the server alone, keeps the existing connections, the host and the approvals. Two people whose connection did not start try again by themselves.

**Poor connections in COM42.** The meeting page reduces video and voice bitrate limits for the affected connection. In the local version of 2026-12-22 a shared screen keeps its size and lowers the frame rate instead, voice may use up to 48 kbit/s plus a spare copy, and the notice appears only for serious trouble that lasts six seconds. Severe loss pauses outgoing video. Quality returns in stages. On current clients with AudioWorklet and a working call data channel, the sender keeps a short microphone history in memory for gap detection. After a sustained interruption, it can catch up the last eight seconds of speech at a faster pace through the same voice connection. Pauses shorten first. Click **Пропустить** to drop pending speech. Muting the mic, including releasing push-to-talk, clears the queue. No separate audio file is saved or uploaded for recovery.

Recovery is best effort. Short interruptions rely on WebRTC. A word near the boundary may repeat or be missed. Up to four listeners per sender can catch up at once. Older clients, suspended tabs and connections that close or leave the room may lose speech. Start the local relay and run `node web/test/com42-recovery.mjs` with Playwright Chromium to simulate packet loss with generated tones. The optional `--live` uses a new isolated meeting.

Run `node web/test/com42-media.mjs` with the local relay, Playwright Chromium and FFmpeg for generated audio, video, sharing, recording consent, avatars, mobile controls and per-viewer quality. Add `--live` for an isolated meeting on com.off42.cc. Run `node web/test/com42-scene.mjs` for replaced backgrounds and `node web/test/com42-avatars.mjs` for characters, camera modes, raised voice and the recording picture.

**Screen sharing in COM42.** In a call, choose **Показ экрана** and select the display, window or supported browser tab in the system picker. The local preview shows the captured image and the label supplied by the system. **Сменить** keeps the current source live until the replacement starts. **Стоп** ends capture. The microphone supplies sound. Current clients share the camera and display separately while the camera is on. Guests can swap the presentation and cameras, press **На весь экран**, or choose **Другой экран** when two people present.

**Скрыть звонок** leaves sharing active. On Mac, click **● COM42** in the menu bar to restore the hidden call. Right-click it for microphone and stop-sharing controls. In a browser, switch to the content you want to show after hiding. The tab title identifies the live call. Return to the tab, click the page or press Esc to restore. The page cannot minimize the browser window. To keep other windows private, share an individual window or tab.

Run `node web/test/com42-share.mjs` with the local relay for a three-person call with generated displays. The optional `--live` uses a separate meeting on com.off42.cc.

To test with generated media, start the local relay as described in [the relay README](server/com42-relay/README.md), install the web development dependencies and Playwright Chromium, and run `node web/test/com42-call.mjs` from the project root. The optional `--live` flag creates a temporary meeting on com.off42.cc and requires working TURN. The test uses two browser contexts and does not use hardware capture.

COM42 safety (2026-12-20, Mac and iPhone/iPad, local, not released): **Block** a person from a message, a direct chat, a contact or a call's participants — their messages become a hidden line with Show, their call invitations are declined without ringing, their presence is hidden and they cannot be added or called from this device; the list is kept on the device per Dannie account and managed in COM42 Settings › Blocked People. **Report…** a message or a person opens a prefilled email to info@dnn.cc (reason, details, your Dannie ID, the reported person's ID and name, room, message ID, time and text) that you send yourself, optionally blocking them too. A call's host can **Remove from Call** (the relay's kick; the person can rejoin with the link unless the waiting room is on). Blocking stays local. The COM42 relay in `server/com42-relay` accepts only login.dannie.cc access tokens or short-lived room tokens, finds people only by their Dannie ID, never receives address books, deletes a message once every recipient has it (30 days at most), and lets a room's organizer remove or ban someone (on the call page: "Заблокировать"). EML42 on the Mac now blocks remote images and style sheets in HTML mail until **Load Remote Content** is clicked for that message (as on iPhone and iPad).

In DOC42 the view buttons sit at the right of the status bar, as in Word: Word, OpenDocument and RTF files have Pages and Continuous, Markdown and HTML have Continuous and Text, EPUB has Continuous, and text and source files open in the text editor. File › Save As… picks the format — saving in another format is the conversion, and PDF is saved as a copy while the window stays on the original. There is no separate Export.

In PPT42 Play starts from the current slide (⌥ or ⇧⌘↩ from the beginning) and its menu opens the presenter view, which shows the next slide, notes, a timer you can pause, all slides and a pointer. Save As… also writes PDF, PDF with notes, slide images, a movie or an outline beside the deck. Movie export uses cross-fades for transitions and holds each slide for at least one frame. The Magic Move transition moves matching objects between slides; PowerPoint files store it as Morph, OpenDocument files as a fade.
**After the second call (2026-12-23).** On com.off42.cc and in [COM42 1.2.0 for Mac](https://github.com/dannie-lt/off42/releases/tag/com42-v1.2.0-macos-notarized).

- **Files in the call chat.** The paperclip, a drop or a paste sends files up to 8 MB each. Everybody gets a copy at once, and the relay deletes its own. **Скачать чат** saves the text of the chat; the Mac app saves into Downloads.
- **Who records.** The badge and the list of people name everyone who records. Someone who agrees can choose **Разрешить и записать себе**, or join a running recording later.
- **Several computers in one room.** COM42 notices them and asks both **Вы и … в одной комнате?**. After one **Да** the call plays from one computer, the neighbours do not hear each other through it, and the microphone nearest to the talker has the word. The chip at the top opens the panel: move the sound to another computer, **Я в наушниках**, or **Я в другой комнате**. If the computer with the sound leaves, another one takes over. Join by hand with **Ещё → Рядом другой компьютер…**.
- **Speech to text, COM42 for Mac only.** **Ещё → Расшифровка речи** writes down what each person says, with names and times. The first use downloads the open model Qwen3-ASR 1.7B (1.5 GB, from huggingface.co) after a click. Recognition runs on your Mac and the sound is not sent anywhere. Everyone is asked first and nothing is written down until all agree. A newcomer is asked too, and the transcript pauses until the answer. A badge names whoever is transcribing; anyone can stop it. The text stays with you until you press **Отправить в чат**. Unsent text is saved to Downloads when the call ends. Browsers, phones, Windows and Linux do not have it.
- **Who is recording.** Point at the record button or the badge to see every name. A phone shows one short badge for recording and transcript; tap it for the names and the stop button.
- **The call panel** holds ten buttons on a computer: microphone, camera, screen, **Вид**, reactions, people, chat, recording, three dots and **Выйти**. A pencil joins them while somebody shares a screen. Full screen is in **Вид** (or press F). A phone has six. The three dots hold, as icons, only what the panel does not show; the name appears under the pointer, and on a touch screen each icon has one short word.
- **Inviting.** Alone in a call you see **Позвать**: a computer copies the link, a phone opens its list of apps. Later the link stands at the top of **Участники**, which opens from the button with people, on a phone from the number beside the clock.
- **Better cut-out for backgrounds.** With WebGPU the page also loads MODNet (about 17 MB once) and picks its size by the speed of the computer. Slower computers and browsers without it keep the small model.
- **Quieter picture.** The number of people hides with the other controls, and arrivals and departures appear for everybody for a few seconds.

Run `node web/test/com42-second.mjs`, `com42-room.mjs` and `com42-speech.mjs` with the local relay.

**Updates of the Mac apps (2026-12-23).** Published in COM42 1.2.0 only; the other apps get it with their next release. COM42 1.1.2 has no updater, so install 1.2.0 by hand. The application menu has **Проверить обновления…** and **Обновлять автоматически**, on by default and shared by all OFF42 apps. A Developer ID build asks GitHub for a newer release every six hours, checks the checksum, the publisher's signature and Apple's notarization, and puts the new version in place when you quit. It never closes an app, and does nothing during a COM42 call. The previous version stays in `~/Library/Application Support/OFF42/Previous Versions`. App Store builds and builds from source have no updater. The first version with it has to be installed by hand.

**Languages of the COM42 call page (2026-12-22).** The page opens in the browser's language, or in English when it has none of the 19. Change it on the entry screen or in **Ещё → Язык**, also during a call; the browser remembers it. A link may name one with `?lang=de`. Names and chat are not translated.

**Shared screen on a weak link (2026-12-22).** A shared screen loses frames before it loses sharpness, and a still screen costs about 20 kbit/s. On a very narrow link the picture may be smaller for a while. In COM42 1.1.2 for Mac **Весь экран** offers whole displays.


IMG42 opens images in a viewer: Edit (E) shows the editing strip and becomes Done. Adjustments are in the inspector's Adjust tab, where holding M or Before / After shows the original. The crop frame shows a thirds grid and its size in pixels, with a straighten ruler under the image. The object tool selects the thing you click and offers Remove Background, Copy, Select Background and Refine. Save As shows the estimated file size and can remove the location. File › New Drawing (⌘N) opens an empty layered drawing, and New Vector Image (⌥⌘N) opens an artboard for shapes, paths and text. SVG files are edited as vectors and save back to SVG; PDF, Illustrator (PDF-compatible) and EPS files (preview only) open as copies kept with Save As. IMG42 cannot read Illustrator files saved without PDF compatibility or convert EPS PostScript, and vector import leaves out clipping, gradients beyond the first colour, masks and filters.

SCN42 keeps its inspector open with Scan, Page and Document tabs. ⌘R scans, ⇧⌘R scans the area marked on the overview, and ⌘. stops. Blank pages are left out by default and can be restored from the banner. Save As can name the file from the recognised text and split a stack into separate documents at blank pages.

In LBL42 the toolbar switches between A4 sheets and a label printer, Print… (⌘P) is the only print button, and a check box on each table row chooses what is printed. Use Missing Labels on a started sheet to mark the places where a label has been peeled off; printing skips them.

In PDF42 the markup strip is shown by default; the status bar switches between one page, two pages and a page grid with rotate and delete on each thumbnail, counts markups (a click goes to the next) and shows the signature state with a popover of signer details. Sign ▾ places a stamp where you click and signs from a popover that lists only certificates able to sign documents. Markup › Find and Redact… opens an inspector that finds text or names, phone and card numbers, e-mail addresses and passport numbers and redacts the checked matches. Save As… writes a smaller PDF, a password-protected PDF, PDF/A, Word, RTF, plain text, HTML or page images beside the PDF; there is no Export menu. Double-clicking page text with the selection tool edits it, with a notice when the document's font is not installed.

Use `sh scripts/build-mac.sh` for the full macOS source build. SwiftPM only links the Rust libraries explicitly passed to it. The SCN42 conversion CLI reports actual output sizes and skips the preliminary estimate.

[macOS app and format guide](docs/macos.md) · [Mac build instructions](docs/macos.md#build-and-install-on-macos) · [Regression checks](docs/macos.md#regression-checks) · [Windows guide](rust/README.md#implemented-scope-and-limits) · [MIT license](LICENSE)

For a quick check without editor windows, the macOS debug builds of `XLS42` and `DOC42` accept
`--selftest-functions`. XLS42 checks formula values and array round trips. DOC42 checks table fields and a DOCX round trip.
XLS42 also accepts `--selftest-history` to check single-cell edits, recalculation, undo and redo on temporary data.
Build DOC42 with `OFF42_MAC_MARKUP_LIBRARY` for the Markdown and HTML source-preservation checks in the document CLI audit.
Debug builds of `PDF42`, `IMG42` and `LBL42` accept `--selftest-files` for file checks. PDF42 also accepts
`--selftest-core`, `--selftest-icons`, `--selftest-marks` and `--selftest-signing-local` separately.
These use test data and omit the Secure Enclave test. LBL42 also accepts
`--selftest-data` for a 5,000-row table. The full `LBL42 --selftest` creates editor windows.
Build LBL42 with the matching Rust library for its combined sheet and bitmap preview.
These focused checks leave window interaction, physical printing and store packaging untested.
[Check local store candidates](appstore/README.md#check-local-candidates-without-launching-an-app) with
`python3 scripts/check-store-candidates.py` before signing. Android reads documents and inserted files in chunks,
with an input limit of one quarter of the Java heap per file. Sharing streams each file to a separate temporary path.

The macOS image, scan and PDF command-line audits accept `--case list` and repeated `--case NAME` options.
For example, `python3 scripts/audit-pdf-cli.py --case ocr --case ocr_failure` checks searchable text, links,
bookmarks and preservation of an existing output on failure. Focused reports go to separate directories.
When creating a PDF from images, PDF42 stops if it cannot read a selected image. The command
`--images-to-pdf` leaves existing output intact on an input error.
IMG42 reports recognition errors through a nonzero exit code. PDF42 leaves the destination untouched if OCR fails on any page.

### Recheck an existing Windows build

In **Actions**, open **Rust Windows** and choose **Run workflow**. Select the branch containing the audit scripts.
Enable `audit_only` and `audit_full`. Enter the run ID of a build that uploaded `off42-windows-x64` in
`audit_run_id`. Leave `quick_ui` off and click **Run workflow**. The **native-ui** job runs the packaged
command tests on that ZIP and uploads the **native-windows-ui** report. Changes to the application itself
require a fresh build. This check leaves the published downloads unchanged.

## Developer and support

OFF42 has two design systems, each with its own interface icon set: one for macOS, iPhone and iPad, and one shared by Windows, Linux, Android and the browser. [Design notes](DESIGN.md#two-design-systems--decided-2026-12-19)

Dannie LT UAB publishes OFF42. For help with any of the eleven apps, email [info@dnn.cc](mailto:info@dnn.cc). [Company website](https://dnn.cc/)
