# off42 — design systems

## Two design systems — decided 2026-12-19

OFF42 has exactly two design systems. Every interface belongs to one of them.

| System | Platforms | Basis |
|---|---|---|
| **Apple** | macOS, iOS and iPadOS | Apple's Human Interface Guidelines: AppKit/SwiftUI/UIKit, system fonts, system materials and colours, Apple's window, toolbar, sidebar and inspector patterns. Its own layouts, components and tokens. |
| **Cross-platform** | Windows, Linux, Android and web | One shared look across these four. The web kit (`web/src/shell`) is its reference; win42, egui42 and the Android app follow it, each with its native controls and menus. |

- Neither system copies the other's layouts, chrome or components. A cross-platform screen is not modelled on the Mac,
  and an Apple screen is not modelled on the web app.
- Shared by both: product names, command names and shortcuts' meaning, localization catalogs, file behaviour and
  results, app icons and the group mark, and each app's accent hue. Interface icons are not shared (below).
- Each system keeps its own tokens (spacing, radii, sizes, materials) and component specs. Sections below that describe
  a platform belong to that platform's system.
- **Two interface icon sets** (decided 2026-12-19). The cross-platform system uses the suite icon set (below).
  The Apple system gets its own set, drawn by OFF42: as close as possible to the suite icons (same metaphors and
  shapes), adjusted for Apple platforms — stroke weights and optical sizes matched to SF Symbols, outline and filled
  variants, alignment to the text baseline and cap height. It does not switch to stock SF Symbols. Until the Apple
  set exists, Apple code keeps drawing the suite set through `NSImage.suite` and `Image(suite:)`.
  The Apple set is drawn (2026-12-19): all 209 suite names, three weights, sizes 16/18/22 pt, 109 with a fill.
  Its rules and owner decisions are in [design/icons/APPLE-ICONS.md](design/icons/APPLE-ICONS.md), its source is
  `design/icons/apple-icons.json`, and `scripts/apple-icons.py` checks it and writes the preview sheet. Since
  2026-12-19 it is wired in: `scripts/gen-apple-icons.py` generates `Sources/Shared/AppleIconData.swift`,
  `AppleIcon` draws it in Core Graphics, `NSImage.suite`/`SuiteIcon.image` use it first on Apple platforms, and
  SwiftUI apps use `AppleIconView`. The suite-icon selftest draws every Apple icon at 16/18/22 pt in light and
  semibold and checks that fills are not lighter than outlines. Ten Apple-only icons with no suite counterpart yet
  were added on 2026-12-19 (`appleOnly` in the JSON): handset, hangUp, video (video camera), inbox (tray), send
  (paper plane), reply, forward, replyAll, percent and currency (banknote). The JSON's own `sfSymbols` map is checked
  before the suite's: "phone"/"phone.fill"/"phone.arrow.up.right" draw the call handset (the suite name `phone`, a
  smartphone, stays reachable as "iphone"), "phone.down.fill" hangUp, "video*" the video camera while "camera" stays
  the photo camera, "tray*", "paperplane*", "arrowshape.turn.up.*", "percent", "dollarsign"/"eurosign"/"banknote".
  Apple `rotateLeft` is now the mirror image of `rotate` (counterclockwise; it used to turn clockwise like Rotate
  Right). The selftest asserts these resolutions, that a mapped name maps to itself, and the rotate mirror. The suite
  set's own `rotateLeft` still turns clockwise (cross-platform fix pending).
- **Apple system shapes — decided 2026-12-19, implemented in code 2026-12-19 (`Stage42` constants).** Rounded rectangles, not capsules. Corner radii in
  pt: windows and floating cards 14, the bottom tool dock 16, buttons 10 (the dock's primary button 12), text fields 8,
  small tags and key labels 6. Dock items are an icon with a label below. A full circle is used only for call, record
  and capture buttons and for avatars. The Mac interface sketches (a private canvas from the 2026-12-19 UI/UX
  audit) follow these values, and so does the Mac code since the redesign below.
- **Apple shell — implemented 2026-12-19, local, not released.** Shared parts (`Sources/Shared`):
  - `ToolStrip` floats as a `FloatingDock` at the bottom of the editor (icon + label, radius 16, material popover),
    above the status line, hidden while typing and back after a pause or when the pointer nears the bottom; groups
    are split by thin separators; `.labeledTool(Command, label)` gives a tool a short dock name;
    `OFF42_CLASSIC_STRIP=1` restores the old title-bar strip. "Hide All Panels" also hides docks.
  - Commands palette: View › Commands… ⇧⌘O in every app (`CommandPalette`), searching all enabled menu commands.
    ⌘K keeps its Mac meaning (Insert Link) where an editor has links, so the palette does not use it.
  - Inspector section headers are sentence case, 13 pt semibold; status line has no top rule; the toolbar search
    field is 150–200 pt; the welcome window's location buttons are rounded rectangles.
  - Per app: a mode switch in the title bar with its own dock and one primary labelled button — DOC42
    Write/Review/Layout (rulers only in Layout, format bar next to the selection, empty-document actions), XLS42
    Data/Formulas/Print (sheet segments and selection totals in floating panels), PPT42 Slides/Animation/Rehearse
    (dark stage, insert dock with Show, format dock over the selection, glass inspector card), PDF42
    Read/Markup/Forms/Pages (Read without a dock, colour card at a text selection, Sign walks signature fields,
    page deletion confirms), IMG42 View/Markup/Adjust (dark stage, Adjust dock with Reset/Done, 4-line info),
    SCN42 dark stage with a round Scan button (Space) and presets, LBL42 Label/Sheet with an insert dock and a hidden
    inspector. EML42, CAL42, NOT42 and COM42 follow their sketches (see README) and share the package.
- **Polish pass — 2026-12-19, local, not released.** Rules added after a visual review of all eleven apps:
  - Content is never hidden under a floating dock: scroll views reserve a bottom inset of dock height + 24 pt and
    follow the dock when it fades out while typing (DOC42, XLS42 incl. sheet tabs, SCN42, PDF42). A dock is centred
    on its own stage pane, not on a window with a sidebar (PDF42, SCN42, PPT42 next to the inspector card).
  - Docks never show disabled tools (they hide or go to More), labels stay short in every language
    (`.labeledTool`), at most ~7 tools plus colour/More (IMG42 markup: Pointer, Selection▾, Sketch, Shapes▾, Text,
    Sign, Style▾, colours, More▾). Dock button icon and label are centred as one block.
  - Side-panel tab switches are rounded rectangles with an accent-tinted selected tab (PDF42 sidebar and inspector,
    COM42 Chats/Contacts/Calls, EML42 filter, LBL42 data modes) — no capsule `NSSegmentedControl` in panels.
  - Transient messages are toast cards (radius 14) under the title bar that fade after ~3 s; warnings and messages
    with an action stay with a close button (SCN42, LBL42). The Shared `BannerView` remains for errors with an action.
  - Selection cards sit above the selection (below when there is no room) and never cover it: PPT42 format card
    (material, radius 12, 36 pt clear of the rotation handle), PDF42 colour card (10 pt gap).
  - Mode-bound panels: a document opens in its first mode (IMG42 View); Adjust and Markup never show together;
    opening a panel never resizes the window. IMG42 fades the title bar and View dock after 2 s without pointer
    movement in View mode.
  - PPT42 fits the slide left of the inspector card; inspector labels sit above fields (PPT42); colours are swatch
    wells (theme colours + Other…). PDF42 has a Markups list (⌃⌥⌘M) with numbered margin markers and Sign Here
    places a signature into the chosen field. DOC42 margin comment cards narrow, then collapse to initials markers.
    SCN42 is always dark with the page strip on the right. EML42 shows attachments right under the body.
  - EML42 HTML mail blocks remote content by default on the Mac as on iPhone/iPad (2026-12-20): a strip above the
    body ("Remote content is hidden to protect your privacy.", `eyeOff`, secondary text, rounded rectangle radius 10)
    with a small Load Remote Content button that allows it for that message only.
  - The toolbar mode switch's accessibility/customization label is the key "Work Mode" (the key "Mode" is the
    statistics term in XLS42).

off42 has native macOS and Windows implementations of PDF42, DOC42, XLS42, IMG42, PPT42 and SCN42.
The Swift/macOS apps share the **Shared** module (`Sources/Shared`); the Rust/Windows apps share native Windows infrastructure.
The Shared module, AppKit and Swift contracts below describe macOS; the Windows workspace has its own implementation
and feature scope. Shared product names do not imply identical capabilities.
This describes the source as of 2026-11-07. [README.md](README.md#regression-checks) documents verification commands
and scope; detailed build logs, executable identities and installation history are retained with each local audit.

## Principles

- **Native on each platform, within its design system.** macOS uses AppKit, system fonts and system colours
  (light/dark) under the Apple system. Windows uses Rust and native Windows controls under the cross-platform system. Core editing works offline; each implementation documents its
  own framework and runtime dependencies.
- **Quiet main toolbar.** Only frequent actions; tools for the current mode live in the tool strip.
- **One command — one definition.** A `Command` (title, SF Symbol, shortcut, selector) builds the menu item,
  toolbar button and strip button, keeping their labels and shortcuts in one place.
- **Undo follows the active editor.** Document changes use the owning document/controller's `UndoManager`;
  text views can have a separate native text undo history (for example PPT42 notes). Commit pending field/text edits
  before saving or switching context. Not every background operation is undoable; SCN42 OCR is one exception.
- **Use banners for ongoing status.** Signatures, read-only and compatibility information use `BannerView`;
  confirmations and errors can use native alerts or sheets.
- **English text is British** (Colour, Grey, Centre). Title case for menu items, buttons, toolbar labels and undo
  names; sentence case for tooltips, field labels and checkboxes. One command keeps one label in every app.
- **Twenty interface languages, English by default.** The picker follows emshandbook.com's language set and order:
  `en`, `zh-Hans`, `zh-Hant`, `es`, `ar`, `fr`, `pt`, `id`, `ru`, `de`, `ja`, `vi`, `tr`, `fil`, `ko`, `th`,
  `it`, `pl`, `ms`, `hu`. Labels use native language names. Explicit Chinese script tags take precedence over regions;
  `zh-TW/HK/MO` map to Traditional, `zh-CN/SG` to Simplified, and `tl` maps to Filipino.
  Every string in code is English inside `L("…")`. Existing `[en, ru, tr]` tables remain in
  `Shared/Strings.swift` and `<App>/Strings.swift`, registered in `main.swift`; the other 17 languages use shared
  English-keyed JSON catalogs in `Shared/Resources/Translations`. Registering legacy rows merges translations
  without discarding other languages. Missing or empty translations fall back to the English key.
  The language is picked on the welcome screen and is shared by all seven apps (`com.sfzorin.suite42` › `language`);
  switching restarts the app. `-Suite42Language <code>` overrides only the current process for audits.
  `AppleLanguages` is set in the volatile argument domain before AppKit loads its strings. Arabic labels use native
  Unicode text rendering; document geometry is not globally mirrored. An ellipsis "…" marks commands that open a dialog.
  `Suite42_Shared.bundle` is copied into each app and Quick Look extension's `Contents/Resources` before signing;
  runtime lookup checks that location before SwiftPM's development bundle. `check_strings.py` checks all catalog
  keys, nonempty values and printf argument identity/type/width/precision, including positional reordering;
  document template fields, shortcut symbols and executable command/formula syntax must also remain intact.
  The formula audit accepts XLS42's existing Russian SUM alias and localized sheet names in reference examples.
  Welcome action buttons share the width required by their longest translated title plus its shortcut; the identity
  pane and window grow to fit that width and the wrapped tagline. The first action is the primary one (accent fill,
  Return); every action shows its menu-bar shortcut, read from the built main menu. Recent files list name, folder
  (Finder display names joined by "›" below Home) and modification date in the interface language; the language
  picker sits at the bottom of the identity pane. `audit-localization.py` launches isolated copies and checks the
  native picker, current language, translated File menu, catalog loading and visible label/action widths before
  capturing each welcome window. It does not establish editing behavior or full dialog coverage.
  Interface language does not translate document content, add OCR languages or alter the accepted formula syntax.

## Rust Windows workspace

The separate Windows apps use `windows-rs` and shared `win42` native windows, command registry, menus, toolbars,
dialogs and controls. The `App` contract between models and the host, its scene/print/dialog types and the portable
app services (recovery, recents, preferences, localization, labels, generators, PDF/sheet/scan/slide helpers) live in
`suite42-app`; `win42` re-exports the contract under its old names. App models own history and document state; shared save snapshots detect conflicts and use atomic
replacement. Multi-file saves stage sidecars first with verified reuse and best-effort rollback, not OS-atomic
replacement of the whole bundle. Async open retains the existing document/session through verification, cancellation
and progress. The UI provides canvas drawing, rich text and scaled images, asynchronous jobs with generation-based
cancellation, and printing using twips and DPI. DOC42 separates its editable RichEdit model from the read-only
paginated preview. PDF password retries use the captured source bytes; async open rechecks identity before replacing the prior session.
DOC42 reserves note space in preview/print and explicitly refreshes linked TOC entries, invalidating cached page numbers.
XLS42 maps visible grid positions to physical cells for filtered, hidden and frozen areas. Typed clipboard preserves
source cells and styles, translates formulas per destination and validates the whole sparse paste as one history step.
Its registered payload is bound to the published Unicode text; invalid or mismatched payloads fall back to text.
SCN42 shares immutable pixel/OCR data across history, bounds retained snapshots and OCR allocations, and commits a
successful batch OCR as one undo step. Scene transforms rotate objects
and groups; where a printer lacks `SB_PIXEL_ALPHA`, scene printing uses a bounded white raster fallback at up to
200 DPI. Common controls v6 and PerMonitorV2 are declared in the application manifest.

These are implementation contracts, not evidence of native event dispatch, rendering, printing or lifecycle behavior.
See [rust/README.md](rust/README.md) for formats, dependencies and verification limits.

### Windows window layout

The Win32 shell (`win42`, `chrome.rs` and `native.rs`) follows the cross-platform design system: the same structure
as the web apps, so that the web, Windows and Linux versions look alike. Every element stays a native control or the native menu bar; the host only
paints them.

```
┌──────────────────────────────────────────────────────────────────────────────┐
│ File  Edit  View  …                       (native menu bar, drawn flat)       │
│ [▤] Name  .docx  Edited                                            ( ⤓ Save ) │  title row
│ ( ↶ ↷ 🖶 │ app actions │ app commands …                                   ⋯ ) │  one toolbar strip
├──────────┬───────────────────────────────────────────────────────────────────┤
│ side list│ grey canvas · white page / slide with a soft shadow                │
│ (1 px    │                                                                    │
│  line)   │                                                                    │
├──────────┴───────────────────────────────────────────────────────────────────┤
│ status line                                    [Saved: Name.docx] (snackbar)  │
└──────────────────────────────────────────────────────────────────────────────┘
```

- Start window (`start_window.rs`, geometry in `start_layout.rs`), shown at launch without a file and by File > New
  Window, the same window as egui42's and the web app's: a tinted 280 px left column (app mark, product name, tagline,
  the primary "New …" pill with Ctrl+N — "Open …" for IMG42 —, Open… with Ctrl+O, IMG42's Open Folder…, the language
  at the bottom, which restarts the app in the chosen language, and "Version …" under it) and on the right the "New"
  and "Recent" tabs. "New"
  has the app's filters (up to three options as segmented pills, longer lists as a drop-down menu with a caption),
  the blank card first, then the app's template cards (preview, title, subtitle, detail line in the accent) and the
  app's note under them. "Recent" has a search field and rows with the app mark, name, folder and date ("Missing"
  when the file is gone). It opens on Recent when recent files exist. Cards, rows and actions are owner-drawn
  `BUTTON`s (Tab order, Space/Enter, focus ring, accessible name = window text); the tabs and the segmented filter
  options are push-like radio `BUTTON`s painted through `NM_CUSTOMDRAW`, so their check state tells screen readers
  which one is selected. The pane scrolls with the wheel, the scroll bar and to the focused card. While the app is
  still working its cards out (`App::templates_pending`, LBL42's roll gallery) the note says "Preparing preview…"
  and a timer asks again. The version line is an owner-drawn `STATIC`, so screen readers and UI automation read it.
  It is modal before the main window appears; closing it quits. Only a launch with nothing to open shows it
  (`start_layout::launch`): a file on the command line (also a language restart from the menu or New Window with a
  document) opens that file, crash-recovery data opens the document window with the recovery choice at once, and
  File > New opens a blank document. SCN42 (`StartLayout::Hidden`) opens straight into its window. Each Windows window is its
  own process: closing the last document window ends the app instead of returning to the start window as on the
  Mac; New Window shows the start window again.
- Title row: app mark in the app accent, file name, a format badge (the file's extension, or the app's native one
  for an untitled document), "Edited"/"Opening…" while that applies, and the primary Save pill (a `BUTTON` with the
  Save command, enabled with File > Save). It is not a panel and stays visible when panels are hidden.
- Toolbar strip: one rounded row (`#edf1f7`). Undo, Redo and Print come first, then the app's `toolbar_actions`
  (existing menu commands), then its visible `command_specs`. Groups are separated by 1 px dividers. Buttons are native
  `BUTTON`s painted through `NM_CUSTOMDRAW` (hover, pressed, accent-tinted check state, focus ring). Every command is
  a 32 px icon button (`chrome::toolbar_icon`: the command's icon from `chrome::icon_for`, or the generic command
  glyph) whose label is its tooltip and window text (accessible name); there are no text buttons. Buttons that do not
  fit move to "More…". Only real commands appear; there are no placeholder buttons. An app's `toolbar_primary`
  command (LBL42: Print…) is an accent pill at the right end of the strip, with its `toolbar_caption` (the sheet or
  printer) right-aligned just before it. A command with an `App::toolbar_menu` (LBL42's Shape) opens that menu
  under its button (`TrackPopupMenu`, separators included) instead of running; in "More…" it is a submenu.
- Side list: flat owner-drawn `LISTBOX` (`LBS_HASSTRINGS`, so `LB_GETTEXT` and accessibility keep the item text)
  separated from the document by a 1 px line. Selection is an accent-tinted pill. Apps with `list_thumbnail_size`
  (PPT42) get a slide strip: number, thumbnail of `presenter_preview(index)` and an accent ring on the selection.
- Spreadsheets: a formula bar above a full-width grid (name box with the cell or range, a native `STATIC` with
  control id 104, `fx`, the one-line cell editor) and sheet tabs at the bottom (`LBS_MULTICOLUMN` list) with the
  app's `add_sheet_command` as "+". The tab bar is the window's last strip: spreadsheets have no status row. Their
  status is a rounded chip (strip colour) at the right end of the tab bar, sized to its text and shown only when
  there is something the tabs and name box do not already say — "Sum: 31,500 · Count: 4" for a selection with at
  least two numbers (the web app's chip; numbers grouped for the UI language), "Read only", the external-source
  limit or "Chart preview". It never repeats the sheet name or the cell address. View > Show Status Bar hides the
  chip; the grid keeps its height. A new workbook's first sheet takes the UI language's name ("Sheet%d": "Лист1");
  opened files keep theirs.
- Canvas: `#f8f9fb` (dark: `#17181b`). Pages from `canvas_pages` (PDF42 page, PPT42 slide) are white sheets with a
  shadow, offset from the canvas edge by `CANVAS_MARGIN` (24 logical px); pointer mapping uses the same viewport.
  Images (IMG42, SCN42) keep their fit-to-window geometry and get the same shadow. The DOC42 Rich Edit desk is
  document paper and stays light in both appearances.
- Snackbar: one non-activating popup (`Off42Snackbar`) at the bottom left, "Saved: name" for four seconds after a
  successful save, above the status line or the sheet-tab bar; it hides when the window moves or resizes.
- File > Save As is a submenu when the app declares save formats: "Save As…" (the full dialog, Ctrl+Shift+S) and
  one entry per format, which opens the same dialog with that format selected.
- Colours (`chrome::LIGHT`/`DARK`): background `#f8f9fb`, strip `#edf1f7`, separators `#e1e3e6`, text `#1f1f1f`,
  secondary `#5b5f66`; app accents DOC `#2f6fde`, XLS `#1e8e4f`, PPT `#e0891b`, PDF `#d23f31`, IMG `#7b4fc4`,
  SCN `#0b8a8a`. Accent fills and their text keep a WCAG contrast of at least 4.5 in both appearances (unit test).
- Icons are the suite icon set (see *Suite icon set*), flattened to polylines and anti-aliased by 4× supersampling.
- Interface font: Segoe UI Variable Text where installed, otherwise Segoe UI, sized per monitor DPI (14 px body,
  13 px panels, 18 px file name). Rich text and the sheet grid keep their document fonts.
- Dark mode follows the system app mode (`theme.rs`): chrome, menu bar (drawn through `WM_UAHDRAWMENU*`), strip and
  panels turn dark; pages, slides and the DOC42 editor stay white.

**Windows pane host (`win42::pane`, added 2026-12-20).** EML42, CAL42, NOT42 and COM42 run on Windows through
`win42::pane::run(Box<dyn pane42::PaneApp>)`. The window (class `OFF42.<APP>.Pane`) keeps win42's 40 px title row
with the app icon and a menu bar built from `Screen::menus`; the host adds View ▸ Appearance (System, Light, Dark,
saved in `%LOCALAPPDATA%\off42\Preferences\appearance.json`) and View ▸ Language (applies on restart, as in the
other apps) and Help ▸ About. Menu shortcuts come from `MenuItem::shortcut`; plain keys and Ctrl+A/C/V/X/Y/Z stay
with a focused text field. Below the title row the host draws the cross-platform kit from `pane_layout.rs`
(portable, unit-tested): 48 px top bar (app icon, title and subtitle, navigation, search capsule, segmented control
with 8/6 px radii, actions, busy text), the optional tool strip, sidebar (tinted) / list / detail separated by 1 px
lines, each a scrolling child window with pinned footer blocks and an overlay scroll thumb, the status text at the
bottom right and the shared snackbar at the bottom left. Text fields, editors, search, choices and form checkboxes
are native EDIT/COMBOBOX/BUTTON controls drawn borderless inside kit outlines; they are created once per id and
keep caret and selection across renders. Dialogs (the app's and the host's confirmations) are owned rounded popups;
Escape sends `<id>:cancel`, Enter the primary button. KIT accents for the four apps equal `pane42::accent`.
A chat bubble with a non-empty `id` is a button: clicking it sends `Event::Click(id)` (COM42 opens the message's
actions — Reply, reactions, Copy, Delete own, Report…, Block… — in a dialog); system lines have no id and are inert.

## Web editing (`web/`, `crates/edit42`)

The document and spreadsheet editors follow the approved mockups. Their toolbars and the web assistant use the same
editing commands. In the web scanner, manual and assistant moves update the same ordered page list. Each change increments its revision so a delayed command cannot move a different page. The scanner obtains separate consent for its page count, list revision and busy state. See [the assistant architecture](ARCHITECTURE.md#d13-ai-assistant-in-the-editors--agreed-2026-11-26).

- **Commands, not DOM edits.** Every change is an `edit42` command (JSON) applied to the open file's edit session in
  the engine; the page is redrawn from the session's snapshot. The document page is `contenteditable` only to get a
  caret, selection, IME and spelling: every `beforeinput` is cancelled and turned into a command (composition text is
  committed when it ends). One user action — a keystroke group, a toolbar click, a paste — is one request and one
  Undo step; a failing request changes nothing and its reason goes to the snackbar. Positions are paragraph id +
  character offset; cells and ranges are A1 references with a sheet index.
- **Home**: the shared start screen (see "Web kit and app layout"); its New tab starts with the blank card (a white
  page with a plus in the app accent, label under it). File ▸ New … is the first File item.
- **Title row**: after the first edit, "· Edited" (text colour) until the content is downloaded, then "· Saved"
  (muted). Download returns the file as opened until it is edited, then saves the edited content in its format.
  Closing, replacing or leaving a file with changes that were not downloaded asks first ("Close without saving").
- **Document toolbar**, in this order, only working controls: Undo, Redo, Print | zoom | paragraph style (150 px
  dropdown: Normal text, Heading 1–3), font (140 px dropdown, below) | Bold, Italic, Underline | align left, centre, right | bulleted, numbered list
  | word count (opens Document statistics). Toggles show `aria-pressed` with the pressed tint and do not take focus
  from the page; Undo/Redo are disabled when there is nothing to undo or redo.
- **Spreadsheet toolbar**: Undo, Redo, Print | zoom | currency symbol of the interface language, %, .0, .00, 123 ▾
  number formats | Bold, Italic | insert row above, delete rows, insert column left, delete columns | sort A→Z,
  Z→A. The formula bar shows and edits the active cell's input (monospace, focus ring inside the bar); the cell editor
  is an input inside the cell with the 2 px selection outline.
- **Menus**: Documents — File, Edit (Undo, Redo, Cut, Copy, Paste, Select all), View, Insert (today's date, lists),
  Format (styles, B/I/U, alignment, lists), Help. Spreadsheets — File, Edit (Undo, Redo, Cut, Copy, Paste, Delete
  contents, Delete rows, Delete columns), View, Insert (rows above/below, columns left/right), Format (number formats,
  decimals, bold, italic), Data (sort), Sheet, Help. Read-only workbooks (XLS) have no Edit/Insert/Format/Data menus
  and no editing tools; documents with tracked changes show the sandboxed HTML preview with a *View only* badge.
- **Page**: the document page is A4 (794 px wide, at least 1123 px high), 96/84 px margins, Arial 12 pt with
  headings 20/16/13 pt bold; it stays white in the dark theme. Tables, pictures and section breaks are drawn but not
  editable (`contenteditable=false`); links are shown underlined and never followed.
- **Text files (DOC42, 2026-12-07)** — `apps/text-documents.ts`, `apps/code-editor.ts`, pure helpers in
  `apps/text-model.ts`. Markdown/HTML open as markup sessions (`markupOpen`): the formatted page is one `.md-block`
  element per engine block with runs `[data-r][data-len]` (block-relative UTF-16), so DOM and rendered positions map
  both ways; `beforeinput` becomes `replace`/`toggle`/`style`/`list`/`link`/`image`/`table`/`replaceAll` commands and
  only the blocks a Change names are drawn again. Undo/Redo apply `source` snapshots (typing in a row is one step).
  Commands the markup cannot hold (fonts, colours, alignment, page setup, tracked changes) are absent. Plain-text and
  source files — also files known by name (`Makefile`, `Dockerfile*`, `.gitignore`, `.env*`, shell rc files) — open in
  the text editor: a transparent `<textarea>` over coloured line elements whose CSS counters are the line numbers;
  Return/Tab/Shift-Tab/Ctrl-/ call the engine helpers; Undo/Redo is the editor's own history (`TextHistory`), so the
  toolbar buttons and menu items are disabled when there is nothing to undo or redo; the Markup view uses the same
  editor. Both kinds have a status bar under the text (Line n, Column n; language · encoding · LF/CRLF). Its right end
  holds the DOC42 view buttons (Word-style icons, approved 2026-12-08, same in every cross-platform host; Apple apps follow the Apple system), then zoom. Views adapt
  to the format: docx/odt/rtf/doc = Pages + Continuous; md/html = Continuous + Text; epub = Continuous only;
  txt/source = Text only (no buttons). Shortcuts ⌘/Ctrl+1/2/3 on desktop; ⌥⌘/Ctrl+Alt+1/2/3 on the web (browsers keep
  ⌘/Ctrl+digits for tabs). Wrap Lines is remembered in `localStorage` (`off42.doc.text.wrap`). There is no Export or
  Download-as in DOC42: File › Save As… picks the format (one loss line in the dialog when the target holds less);
  another editable format becomes the open file, PDF is written as a copy and the window stays on the original.

### COM42 browser calls (2026-12-21)

The room title wraps in the lobby and on the stage. A short code identifies the room when the invitation contains no title. Pre-join device buttons have their own sizing and stack when the labels would overlap. During a call, size the controls to the space left after opening the inspector. Keep microphone, camera, chat and hang-up reachable. Position banners and video controls below the measured title area. A failed audio start keeps a visible retry action until playback succeeds.

On narrow screens keep fullscreen and clean view discoverable. A tap on the stage restores controls. Keep recording status and the stop action visible in clean view. The overflow sheet provides camera switching, sharing, recording, reactions and avatar selection. Explain when the browser can only receive a presentation. Keep the last saved character when a meeting-only avatar is used. Show initials or a character whenever the camera is off.

Focus belongs to the viewer. Request live video sized for the grid, full detail for the selected camera and a separate high-resolution stream for the presentation. Require all current participants to approve before starting a local recording. Stop on a change in membership. Show the save location or download action when finished.

Weak connections use the stage status area. Keep the microphone usable while reducing video. Distinguish waiting for connectivity, sending delayed speech and hearing delayed speech. Show **Пропустить** while local speech is queued or catching up. Muting discards queued microphone audio. Reuse the existing voice track sender for an affected listener so that delayed and current speech cannot play over each other.

### COM42 entering and interrupted calls (2026-12-22)

- In a browser the entry screen is always shown, with its button focused; `autojoin=1` skips it only inside an OFF42 app.
- No microphone or camera stays on beyond what the controls show: push-to-talk ends with the window's focus, a late camera
  is stopped if the choice has changed.
- Trouble with the server alone changes nothing in the picture: tiles, sound and the host stay. "Связь восстановлена" is
  shown only after a connection was really rebuilt.

### COM42 call views (2026-12-22)

Approved sketch: `design/com42/call-layouts.html`. `layoutStage()` in `web/com42-guest/index.html` places every tile and the presentation, so a change of view moves the same video. Do not place tiles with CSS grid rules.

- Two people: the other fills the window, the small window swaps them. Three and more: equal tiles, the last row centred, nine places on a computer and eight on a phone, the last one becomes **Ещё N**.
- Large and strip: the strip is on the right on a wide stage and below on a phone. The presentation uses the same places and never lies under the dock.
- Seats are stable. Only a hidden person who speaks takes a seat, from the one silent the longest. A green frame marks the voice.
- Full view shows one person or the screen without controls, names or strip. Click or Esc returns to the previous view.
- Animate a change of view, follow a window resize at once.
- Controls return after a deliberate move of 24 px, not from jitter, and rest during a presentation too. Only the presenter keeps the stop button.
- The connection notice appears for serious trouble that lasts 6 s, or at once when speech is delayed or the relay is unreachable.
- Marks are placed on the picture, not on the bars around it. Drawing rights cover drawing and erasing together.

- A tile without video shows a crossed camera beside the name, next to the crossed microphone.

### COM42 live avatars (2026-12-22, local, not published)

- 26 characters: people of different ages, animals and objects. Sample `design/com42/live-avatars.html`; engine `design/com42/live-avatars.js`, copied into the call page.
- Three modes on the camera button and in the lobby: camera, live character filling the tile, black screen with the same character as a small still icon.
- The listener's page draws the character. The mouth follows the received sound. No video is sent.
- Calm speech moves the mouth and eyes and leaves the arms almost still. Gestures grow with a raised voice, judged on the speaker's computer from the plain microphone against that person's usual loudness, because clean voice levels the sound.
- Crossed microphone and camera icons stay on other people's tiles while the controls rest; clean view hides them.
- With reduced motion set in the system there are no gestures; the mouth and blinking remain.

### COM42 background (2026-12-22, local, not published)

- Fourth camera mode. The picker has two groups: **Свой фон** (**Размыть слабо**, **Размыть сильно**) first, then **Чужой фон**: the person's own picture, then photographs under **Дом**, **Офис**, **Пляж и море** and **Город**. Photographs are bright, believable places that could be the person's real room, office or holiday; no gloomy mountains or forests. No drawn or joke scenes here; characters cover that.
- The picker shows the live result above the choices while the camera is on. **Готово** stays visible on low screens.
- The outline is soft. The old room's colour is removed at the edge, the new room lends a little light and tone, and photographs are slightly out of focus.
- Before the first finished frame others see a plain cover. A failure turns the camera off instead of showing the room.
- A new call starts with the camera. The last character and background are preselected. The mode returns only in the same call.

### COM42 after the second call (2026-12-23, local, not published)

- **One room.** Computers in one room behave as one: one plays, the nearest microphone speaks. Ask one question in both, one answer is enough; never mute anybody without a visible reason. State is always visible: a chip in the top bar and a badge on each tile of the room (**звук здесь**, **рядом**, **наушники**). A closed microphone of the room is not shown as muted.
- **Arrivals** appear at the top for everybody for a few seconds, even in the clean view. The number of people is a control and hides with the rest.
- **Recording** names the people who record. Consent offers recording for oneself in the same dialog.
- **Transcript** is the third tab beside People and Chat and exists only where the app can recognise speech. Size and place of the model are named before the download. Everybody agrees first, each request has its own number, and a newcomer pauses the transcript until the answer; one refusal, withdrawal or 60 s without an answer stops it. The text is private until **Отправить в чат**.
- **Badges.** Recording is red, transcript is blue, both under the top bar, and a guest's request moves below them. On a narrow or touch screen one short badge replaces both and opens the list. Names of everyone who writes show under the pointer.
- **Call panel.** In sight is only what every call needs: ten buttons on a computer, six on a phone; no buttons at the edges of the screen. Reactions open from one button. The pencil exists only while a screen is shared. The corner button of a tile shows under the pointer, because a click on the tile does the same.
- **Top right** holds only the clock. The number of people stands once: at their button, or on a phone beside the clock. Words appear there only for a state: waiting, calling, no connection.
- **Side panel.** People, chat and transcript in one panel, 320 px from a window width of 1100, otherwise 272 px. **Участники** starts with the link as the main button; if the browser refuses to copy, the address is selected for copying by hand.
- **Three dots.** A four-column grid of icons, no headings or sentences. A tile is hidden while its button is visible in the panel (`data-twin`) and while it can do nothing. Switched-off functions are grey and crossed out. Checked by `web/test/com42-menu.mjs`.
- **Edge of the person.** The MODNet mask is mixed with its blurred copy (60%), then narrowed a little, so hair and shoulders melt into the room without a bright line.
- **Cut-out model by computer:** MODNet at 512×288, then 384×224, then the small model, by measured time per frame. The small model holds MODNet near the person, so parts of the room do not appear. Compared on five real people: larger MODNet makes holes in faces; BEN2 is slightly cleaner at 2.3 s a frame; BiRefNet takes 0.7–1.2 s and gives a wrong mask in the browser; Apple Vision loses hair and dark clothes.

### Updates in the Mac apps (2026-12-23, local, not published)

Two items directly under **About**: check, and a checkmark for automatic updates. No windows by themselves: a downloaded version only changes the first item to **Перезапустить и обновить до …**. The app is replaced on quit.

### COM42 page language (2026-12-22)

The language list stands under the title on the entry screen and at the end of **Ещё**. Languages are named in themselves. In Arabic only dialogs and the chat run right to left; the picture and the call controls keep their places. Phrases are keyed by the Russian text in `web/com42-guest/assets/lang/1/`; `web/test/com42-language.mjs` fails when one is missing.

### COM42 screen sharing (2026-12-21)

The presenter keeps the camera stage and a live source card with the local source name, switch, stop and hide controls. The viewer starts with the shared image and a strip of people; the speaker's window in the corner is the other view. Swap these views without changing the transmitted tracks. Fullscreen includes the picker, leave modal and chat. Remove focus when its owner leaves. A hidden browser call keeps its media active and identifies itself in the tab title. Restore on return to the tab, click or Escape.

## Web kit and app layout (`web/src/shell`, `web/src/apps`, `web/src/shared`) — added 2026-12-03

The web apps share one frame and one set of controls. This kit is the reference of the cross-platform design system:
Windows, Linux and Android follow it. It is not modelled on the Mac apps, which follow the Apple system.
Apps compose these pieces; they do not style their own controls.

- **Shape and navigation rules — approved 2026-12-20** on the Android canvas and the desktop canvas "OFF42 для
  Windows, Linux и веба" (generator `design/desktop/gen.py`, previews `build/desktop-design-preview/`), applied the same
  day to the web (`web/src/style.css`, section "Cross-platform kit: shape and navigation rules"), Linux
  (`rust/crates/egui42/src/{theme,frame,ui}.rs`), Windows (`rust/crates/win42/src/{chrome,native,inspector,start_window,theme}.rs`)
  and Android (above, "Phone and tablet editors"). Local, not released.
  - Capsules only for action buttons (primary: app soft container with on-text; secondary: outlined) and search fields.
  - Radius 8: chips (the chosen one on the soft container), toggles, counters/badges, tool groups, menus and popovers,
    context bars, toasts. Segmented controls 8 outside / 6 inside. Cards and dialogs 12. Text fields 6. Bottom sheets
    20 at the top. FAB 16. Badges under ~16 px high (format, read-only) stay 4.
  - Section switches in inspectors and panels, and worksheet tabs, are underline tabs: the label in the app accent, a
    3 px accent bar under it, a 1 px divider under the row. Many tabs wrap (web) rather than scroll.
  - Tool strip on the toolbar colour: tools in groups (fill 4.5 % of the text colour, 1 px border 8 %, radius 8), tool
    buttons radius 6 (web 30 px, desktop 30×28, Android 40×36), the active tool's icon in the accent on the soft
    container.
  - Navigation (drawers, rails, side lists, bottom bars): no indicator pill. The chosen item is its accent icon and
    bold label; a soft row background at radius 8 is allowed in side lists.
  - Each app's accent, soft and on-text: DOC #1659D6/#D6E3FB/#0B2F6B, XLS #0E8A4A/#CDEBD9/#073D21, PPT
    #E5671A/#FBDDC9/#5C2606, PDF #D81E35/#F8D3D8/#5E0A15, IMG #6A2BD9/#E2D5F8/#2C0F66, SCN #0F7C86/#CBE9EC/#053A3F,
    LBL #E2522C/#F9D8CE/#5A1C0B; web EML, COM, CAL and NOT below ("Communication apps"). Inside an app the selected states use its accent, not system blue (the spreadsheet
    cell selection on the web still uses `--select`).
  - Native window frames stay native (Windows title bar, Linux client-side header); only the content follows the kit.

- **Communication apps (web) — added 2026-12-20** (`apps/comm.ts`, `mail.ts`, `calls.ts`, `calendar.ts`, `notes.ts`,
  `contacts.ts`; style.css section "Communication apps"), after the desktop boards WebEml and WebNot: no start screen;
  a 56 px bar (logo button opening the drawer, product code in the accent, title, search capsule, actions, settings),
  a 256 px side column on `--chrome` (primary pill, navigation list without indicator pill — current row on the soft
  container at radius 8 —, section lists, a note) with the storage note at its foot, and the content. Lists use
  `comm-row` rows (avatar, title, time, one line), sheets use `formSheet` (`sheet-form`, `sheet-row`, pill primary,
  text-button secondary), filters are `chips`, view switches `kit-segmented`, NOT42's tools the standard tool strip.
  Accents (icon darker end) EML `#1D4ED8`/`#D8E1FB`/`#0B2266`, COM `#4338CA`/`#DDDBF7`/`#1E1760`, CAL
  `#E11D48`/`#FAD2DB`/`#5F0A1D`, NOT `#D97706`/`#FBE3C2`/`#5A3002`; NOT42 card tints are tokens on `.app-not`
  (`--tint-*`, dark variants); calendar colours come from the calendar (`--cal`). Below 900 px the side column stacks
  above the content. COM42 is the only page allowed to connect to other origins (README, "Website distribution").
- **Code layout**: `shell/util.ts` (names, MIME, downloads), `shell/ui.ts` (snackbar, buttons, dialogs, menus, menu
  bar), `shell/app.ts` (app list, routing, top bar, recent files, home screen, editor frame, zoom, edit sessions),
  `shell/kit.ts` (controls below), `apps/<app>.ts` (one module per app), `shared/marks.ts` (signatures and stamps).
  Engine calls specific to one app live in `rust/crates/off42-wasm/src/<app>.rs` with a `js` submodule for exports.
- **Editor frame** (`openEditor`, the `Editor` contract): toolbar row starting with the clickable app logo
  (`.app-logo-button`, opening `#drawer` to switch apps, return to the Start window or open any file), optional sidebar
  toggle, title block, menu bar (`☰` at ≤ 900 px), suite-wide New (`.new-file-button`, creating in any OFF42 editor or
  from a template) and Open File… (`.open-file-button`, routing any supported format to its matching app) beside
  Undo/Redo and Insert ▾, then search, Share, assistant and inspector toggles; under it the tool strip, then a workspace
  with an optional left `sidebar` (thumbnails, 200 px) and right `inspector` (272 px). The Start window header
  (`.app-title`) also carries `.app-switch-button` right beside the app title to open `#drawer`. The shell adds panel
  show/hide toggles and remembers them per app; below 900 px they open over the canvas. The three grid columns are
  fixed (sidebar, canvas, inspector), so an editor with only an inspector (Spreadsheets) keeps its canvas in the middle;
  a hidden panel has no border and adds nothing to the page width.
- **Tool strip**: `toolbar` entries separated by `'sep'` become capsule groups — 4.5 % text
  fill, 8 % hairline, radius 8, 3/4 px padding, 8 px between groups and 2 px between controls; buttons 30 × 26 with
  17 px symbols, hover 7 %, "on" (`aria-pressed`/`aria-checked`) = app accent 18 % with an accent icon.
- **Inspector**: `section(title, rows)` (collapsible, 12 px semibold header), `row(label, control)` (84 px label
  column), `pair()`, `numberField` (unit, arrows step, Shift ×10, Enter commits), `stepper` ("− 12 +"), `slider`,
  `segmented`, `colorWell`.
- **Colours**: never large wells in the strip — `colorButton` is an icon over a colour bar; a click opens the shared
  `PALETTE` (4 rows × 7: greys, app hues, tints, shades) with "No colour" and "More colours…".
- **Thumbnail rail** (`thumbRail`): pages or slides on white with their number below; the selected one has a 3 px
  accent outline; drag or Alt+↑/↓ reorders; thumbnails render lazily as they scroll into view.
- **Object layer** (`ObjectLayer`): selection boxes over content the app draws; content units with a scale. Click
  selects (Shift adds), drag moves, 8 handles resize (Shift or `keepRatio` keeps proportions), the top knob rotates
  (Shift snaps 15°), arrows nudge (Shift ×10), Delete removes. Edges and centres snap to other items and the canvas
  with pink guides. Apps receive `preview` changes while dragging and one `commit` per gesture (one Undo step).
  An app may call `setItems` during a drag (an async re-render); the commit reports the current items' geometry.
- **Signatures and stamps** (`chooseMark`): one dialog with the user's saved marks (IndexedDB, this browser only),
  the handwritten-signature generator (name, form, pen, ink, six designs) and the stamp templates. Saved marks are
  recipes, so every insertion is a fresh impression; the result is a PNG with a suggested size (signatures 20 mm tall,
  stamps at the engine scale). Apps place it — PDF as an image stamp, documents and images as pictures.
- **App accents** follow the icons (`make_icon.swift`, darker end of each gradient): DOC `#1659D6`, XLS `#0E8A4A`,
  PPT `#E5671A`, PDF `#D81E35`, IMG `#6A2BD9`, LBL `#E2522C`; lighter variants in the dark theme.
- **App icons** come from `scripts/make_icon.swift`. The web drawer, iPhone and iPad library, and Android navigation display the full-colour artwork for each editor. `scripts/export-app-icons.sh` copies the artwork to the platform resources and exports desktop icons. Run `sh scripts/export-app-icons.sh --check` to compare the seven mobile and web sets with the desktop PNGs. The suite's group mark (combined apps, favicons) is exported by `python3 scripts/export-suite-icon.py`.
- **Start screen** (`buildFileApp`, approved 2026-12-04; the same structure on Windows, Linux and web; the Mac start window follows
  the Apple system): under a slim
  top bar (☰ drawer, wordmark, Help) a 280 px left column (`.home-side`, `--chrome` tint, border on its inner edge) with
  the 64 px app icon, name, one line (`home.about.<app>`), *New …* (`pill-button`, primary) and *Open…*
  (`outline-button`, Ctrl/⌘+O shown), the formats and the language menu at the bottom. Right: a segmented tab list
  (`role=tablist`, arrows/Home/End) with *New* (cards: the blank card first, titled like the New action with "Start
  with an empty file" under it, then templates) and *Recent* (search field at the top right, rows with icon, name, time
  opened, size). The tab follows the recent files each time the screen is shown (Recent if any, else New) until the
  viewer picks one. As on the Mac: PDF's New document makes a one-page A4 PDF (`blankPdf`); Presentations adds one
  card per built-in theme (name, "Theme", its title slide drawn by the core) that opens a new deck in that theme
  (`deckNew(theme)`, no Undo step); LBL42's New tab is its chooser. Only Images has no New tab: *Open…* is its primary
  action, a "Recent" heading replaces the tabs and pictures still in memory form a thumbnail grid. Ctrl/⌘+N is not
  shown on the web because browsers keep it. Colours come from theme tokens (`--paper` keeps blank pages white); below 760 px the column stacks above
  the tabs with no horizontal scroll.
- **LBL42 (web)** — revised 2026-12-04 after the owner rejected wizard steps and tabs. Home: the start screen's New tab
  is one template chooser (blank label first) with "Print on: A4 sheets | Label printer" (printer and label size for rolls; Brother
  offers only its DK sizes), categories on the left, cards drawn by the core on the whole sheet or on the roll label;
  templates that do not fit the label are listed by name. Editor: the standard frame, no steps. The strip switches the
  canvas between the label and the sheet/roll (`.lbl-view`) and toggles the data table under the canvas (paste, open
  a table, add a column, numbering, copies, "skip stickers" for a started sheet). Columns a label uses are marked on
  the canvas with a coloured outline and a name chip in the table's column colour. The inspector shows the selection
  (or layouts, palettes, layers) in the label view, and "Print on", the sheet or printer, the check and print/save in
  the sheet view. Used stickers are only set by the skip count; they show hatched on the sheet.

## Font library (`crates/fonts42`) — added 2026-12-03

One catalogue (`rust/crates/fonts42/catalogue.json`) serves every platform; see its README for the families.

- **Names stay, drawing substitutes.** A document keeps the font name it was written with. Only when the computer
  lacks that font is it drawn with the library font the catalogue names for it: metric matches first (Calibri →
  Carlito, Cambria → Caladea, Arial → Liberation Sans, Times New Roman → Liberation Serif, Courier New → Liberation
  Mono), then look-alikes (Segoe UI → Noto Sans). The same normalisation everywhere: case, spaces and punctuation
  ignored; a trailing weight word (Light, Semibold, Bold…) is tried without it. Rust `fonts42::resolve`, Swift
  `FontLibrary.substitute`, TypeScript `resolveFont` implement the same rules.
- **Font menu** (web DOC42, macOS DOC42, egui Font dialog): the document's own fonts first, then the library grouped
  as Sans serif, Serif, Monospace, Display, Handwriting, each name drawn in its own font. The web menu draws names from
  `previews.json` outlines, so opening it downloads no font; metric substitutes show "≈ Calibri" as a hint. macOS ends
  the menu with Font Pack…; egui has Help ▸ Font Pack….
- **Web**: faces load on demand into `document.fonts` under the family `off42 <Name>` (never shadowing an installed
  font of that name); the CSS stack is the document's name, the library family, then the editor defaults. Latin is
  always loaded, Cyrillic and Greek files only when the text has those letters. Files stay in Cache Storage
  (`off42-fonts-v1`, keyed with the file's SHA-256 prefix). A font that fails to load leaves the fallback.
- **Desktop font pack**: optional, about 20 MB, in `<off42 data folder>/fonts` (`~/Library/Application
  Support/off42/fonts`, the App Group container's equivalent in the App Store edition, `%LOCALAPPDATA%\off42\fonts`,
  `$XDG_DATA_HOME/off42/fonts`). Installing checks every file's size and SHA-256 against the manifest and replaces
  the old pack only when all files check out. Registered for the process only (Core Text `.process`, egui font
  families), never system-wide.
- **macOS DOCX**: runs whose font is missing are imported with the substitute and marked with the original name
  (`NSAttributedString.Key.documentFontFamily`); the DOCX writer saves the original name while the text still uses
  that substitute.
- **Print layout and PDF** (doc42-core `rich/pdf/fonts.rs`, 2026-12-08): runs are set in the document's family
  (real bold/italic faces when they exist, synthesised otherwise), then its library substitute, then a mono or serif
  generic, then the bundled Noto Sans. Characters the face lacks take a per-script fallback chain (emoji, CJK with a
  Japanese/Korean hint from kana/Hangul, Korean, Arabic, Hebrew, Thai, Indic scripts, …, symbols); fonts a host
  registers are tried before system fonts. Faces come from a `FontProvider`: system font folders on desktop and
  mobile (headers read on first use; `OFF42_FONT_DIRS` overrides, `none` disables), `registerFont` bytes on the web
  (the page fetches only the app's own `fonts/suite/` and `fonts/scripts/` files that `documentFontNeeds` lists).
  Text is shaped with rustybuzz (kerning, Arabic joining, marks), ordered with the Unicode bidirectional algorithm
  and broken at UAX #14 opportunities; every face is embedded as a subset with a `ABCDEF+` name and a ToUnicode map,
  so copied text is the document's text in logical order.

## Linux window (`crates/egui42`)

The egui host follows the cross-platform design system: the web app's approved layout, so the web, Windows and Linux
apps look alike. One host draws all
seven apps from the `App` contract; app models are unchanged.

- **Start window** (no file argument), the same window as win42's and the web app's (`suite42_app::start`): a 280 pt
  tinted left column with the drawer button and app mark, product name, tagline, the primary "New …" (IMG42: "Open
  …"), Open…, IMG42's Open Folder… and the language at the bottom (applies after restart); on the right the "New"
  tab (the app's filters as segmented buttons or drop-downs, the blank card, the app's template cards with preview,
  subtitle and detail line, the app's note, "Preparing preview…" while the app works its cards out) and the "Recent"
  tab (search, name, folder, date); "Version …" sits under the language. It opens on Recent when recent files exist.
  SCN42 has none. LBL42 keeps the New tab's shelf, target, printer and label size between launches
  (`LBL42/home.json` in the local data folder, as the Mac keeps `LBL42.home.*`). The drawer lists the seven Linux apps and starts the sibling executable.
- **Document window**, top to bottom: title row (app mark = Home, file name, format badge, the human save state —
  "Saved on this computer", "Edited" or "Not saved yet", never `App::status` fields —, primary **Save** pill in the
  app's light accent tint), an egui menu bar (File, Edit, View, one menu
  per `CommandSpec::group`, Help), one rounded toolbar strip, then the canvas. File has New, Open…, Open recent ▸,
  Save, Save as ▸ (save formats, then export file actions), Import ▸ and Close; View has the app's view actions, zoom,
  Appearance ▸ (System/Light/Dark) and Language ▸.
- **Toolbar strip** (`#edf1f7`, radius 20, 40 pt): Undo, Redo, the zoom combo, then the app's
  `toolbar_command_visible` commands that have a suite icon (all of them when an app curates twelve or fewer, with a
  generic command glyph where the suite has none), with group separators. Every command is a 30 pt icon button whose
  label is its tooltip and accessible name; there are no text buttons. An app's `toolbar_primary` command is an accent
  pill at the right end, after its `toolbar_caption`; a command with an `App::toolbar_menu` opens that menu as a
  drop-down under its button (a submenu in More). Commands that do not fit go to a More menu. Checked commands use the toggled tint
  (`#d3e2fd`/`#0b2f6b`).
- **Canvases**: neutral background `#f8f9fb`; paper (pages, slides, pictures) is white with a soft shadow in both
  themes. Text documents: a 816×1056 pt page with 96/84 pt margins; typed text reaches the model after a pause, on
  focus loss and before any command. Spreadsheets: formula bar (name box, `fx`, editor), full-width grid with letter
  and number headers, 2 pt selection outline, sheet tabs and Add sheet at the bottom and a Sum chip for numeric
  ranges. Presentations: slide strip (scene thumbnails from `presenter_preview`, accent ring on the current slide),
  the `canvas_scene` slide in the centre and the slide's title/body text below it. PDF: page strip and a placeholder
  page until PDFium exists on Linux. Images and scans: the picture centred and fitted.
- **Side panels** are flat with a 1 px separator; there are no bordered cards or frames.
- **One snackbar** at the bottom left reports results and errors (6 s, errors 10 s, Dismiss); in spreadsheets it
  sits above the sheet-tab bar.
- **Status chip** at the bottom right: the readable first field of `App::status` (word count, page or slide
  position, picture size); fields that look like debug output are dropped. Spreadsheets show the sheet and cell in
  the tabs and the formula bar instead.
- **Icons** are the suite icon set (see *Suite icon set*) rasterised once with resvg and tinted; there are no text or
  emoji glyph icons. App marks are drawn as shapes in the app accent.
- **Accents**: documents `#2f6fde`, spreadsheets `#1e8e4f`, presentations `#e0891b`, PDF `#d23f31`, images
  `#7b4fc4`, scans `#0b8a8a`. Selection is blue `#1a73e8` in every app.
- **Type**: Inter Regular and SemiBold are bundled (`crates/egui42/fonts`, SIL OFL); installed Noto CJK, Arabic, Thai
  and DejaVu fonts are added as fallbacks when present.
- **Dark mode** follows the system or View ▸ Appearance; it swaps the chrome palette (`theme::DARK`) and keeps paper
  white.
- Print commands are left out. Commands needing Windows-only dialogs or clipboard reads are disabled in menus ("Not
  available on Linux yet") and left out of the toolbar. A model that refuses a plain-text edit (rich DOC42 documents)
  keeps its text; the page reverts and the snackbar shows the reason. Confirmation, information, list-choice and colour dialogs and input forms are
  egui modals; file choice uses an in-window file browser.
- `egui42::testing` (feature `kittest`) drives these states headlessly and asserts the named regions; CI renders them
  to PNG (`linux-ui-shots` artifact).
- **Pane host** (`egui42::pane`, added 2026-12-20) draws the communication apps EML42, CAL42, NOT42 and COM42 from
  their `pane42::Screen` with the same theme, fonts, icons, menus and snackbar: a 48 pt top bar on the chrome colour
  (the app icon, which opens a switcher that starts the other OFF42 apps as sibling executables; title and subtitle;
  navigation buttons; the search capsule; the segmented switch, 8 outside / 6 inside; actions; a busy spinner with its
  tooltip; the close button under client-side decorations), the egui menu bar (the app's menus with their shortcuts,
  plus View ▸ Appearance and Language and Help ▸ About), the optional tool strip (groups and 30×28 tools as in the
  editors), then flat columns separated by 1 px lines — the sidebar on the start window's chrome tint, the list and
  the detail on the background — each scrolling on its own with its footer pinned at the bottom (a conversation that
  ends its column stays at the latest message). Blocks follow the kit: capsule primary/secondary buttons, chips 8,
  underline tabs, list rows with avatars, swatches, checkboxes, marks and trailing time on a soft row at radius 8, file
  cards 12 with a 1 px border, forms with a 110 pt label column (labels above in narrow columns), chat bubbles 16 with
  a 4 pt corner (own messages on the soft container), Markdown-like rich text with task boxes, the CAL42 day/week grid
  (52 pt hours, today tinted, events on a soft mix of their colour with a 3 pt bar, the now line in the accent), month
  cells with chips and "+N", the mini month and NOT42's dotted wall (cards 12 with shadow, tinted groups, dashed
  connections, pan and Ctrl+wheel zoom). Dialogs and confirmations are egui modals (radius 12, Escape cancels); toasts
  and notifications use the one snackbar; the status line is the chip at the bottom right, above a detail footer.
  `egui42::testing::{pane_harness, pane_shot}` drive pane apps headlessly; links, files and choosers stay inside the
  harness (`PaneHost::opened`, `answer_pick`, `answer_confirm`).
  Chat bubbles with an id are click targets (accessibility role Button, labelled with the text) that send
  `Event::Click(id)`; their text is not selectable, so Copy is in the message's actions.
- **COM42 safety on Windows and Linux (2026-12-20).** The terms-of-use sheet (summary points, Read the Terms of Use,
  Cancel / I Agree) comes before the first message, file, meeting, join or call, also for guests; Settings shows the
  accepted version, Blocked People (select a row → Unblock confirmation) and the report address. Block… and Report…
  are in a message's actions, in the person header of a direct chat and on the incoming-call dialog; Report opens a
  form (reason choice, details, Also block this person, the note on what the email contains) whose primary button is
  Continue in Mail — it opens a prefilled `mailto:` and nothing is sent by the app. Removing people from a call is
  only on the browser call page (the room dialog says so to the host).

## Window layout (macOS)

This section belongs to the Apple design system. It records the current macOS layout; the system may change it.

Typical PDF42 layout; other apps add their own formula bar, notes, inspectors or scan settings:

```
┌───────────────┬─────────────────────────────────────────────────────────────┐
│ ● ● ●  [▤]    │ Name.ext            [− +] [↺] [✎] [✍] [✓]    [ Поиск       ] │  toolbar (unified)
│               │ subtitle: status                                            │
│               ├─────────────────────────────────────────────────────────────┤
│ sidebar       │          tool strip (ToolStrip, toggle ⇧⌘A in PDF42)         │  titlebar accessory
│ (NSSplitView  ├─────────────────────────────────────────────────────────────┤
│  sidebar)     │ ⚠ banner (BannerView, when there is something to say)       │
│               │                                                             │
│               │                 document                                    │
└───────────────┴─────────────────────────────────────────────────────────────┘
```

- App windows use native toolbar/titlebar controls. Split-view sidebars use `NSSplitViewItem(sidebarWithViewController:)`;
  not every app has the same split-view structure.
- Toolbar order: `toggleSidebar · sidebarTrackingSeparator · flexibleSpace · view group · document actions · mode toggle · search`.
- The sidebar toggle keeps the system label. Format bars are toggled from View only (DOC42 toolbar item "Format Bar"
  is optional). DOC42 (macOS, 2026-12-08, canvas page 5) has two panels, both closed by default and remembered
  (`doc.navigatorShown`, `doc.inspectorShown`): the navigator on the left (toolbar sidebar button, View › Navigator)
  with tabs Outline | Pages | Bookmarks (`DocNavigatorSidebar`: chapter outline, page thumbnails that jump to the page,
  bookmarks), and the inspector on the right (toolbar inspector button, View › Inspector ⌥⌘I) with tabs
  Text | Paragraph | Document — Text is the style list (⌥⌘T), Paragraph alignment, line spacing, spacing and indents,
  Document the page (size, orientation, columns, column spacing), margins (preset, diagram, four fields), headers and
  footers (page number at the bottom, different first page, "Header and Footer…"), proofing language and Track Changes.
  File › Document Setup… opens the Document tab instead of a dialog. The format bar keeps character and paragraph
  controls; PPT42's "Format" button opens its Inspector.
- Toolbars are icon-only by default (`NSToolbar.displayMode = .iconOnly`); View › Show Toolbar Labels adds labels.
  Signing in PDF42 is one `Sign` menu button (Signatures and Stamps, Sign, Verify).
- Toolbar contract (variant C, approved 2026-12-08): left — sidebar toggle, then the editor's tools; right — search,
  Share (`ToolbarElement.share`, the window's saved file), inspector. Insert tools are one labelled pull-down
  `.labeledMenu` "Insert ▾" (DOC42, XLS42, PPT42, LBL42); one or two main actions per editor keep their label
  (`.labeled`): PDF42 Markup and Sign ▾, IMG42 Markup and Adjust, PPT42 Play (from the current slide), SCN42 Scan,
  LBL42 Print. Zoom lives in the status bar; the items moved out stay in Customize Toolbar (`optional`). Saved toolbar
  layouts were reset once (identifier suffix ".6").
- Toolbar labels are short nouns or short verbs and the same command keeps the same label in every app
  (Rotate ← → group in PDF42, IMG42 and SCN42; Highlight). Known exception: the Russian "Zoom" key is shared with
  Window › Zoom, so IMG42's zoom group reads "Масштабировать" while PDF42/DOC42 override it as "Масштаб". Related variants share one
  `ToolbarElement.menu` button (`NSMenuToolbarItem`; XLS42 Sort: Ascending, Descending, Sort…).
- A control with only one possible value is shown as text, not as a one-segment control (SCN42 single scanner source).
- SCN42 chooses the scanner source in the Settings panel under the preset summary, not above the preview: it is a
  scan setting like colour and resolution. A source the driver has not announced yet stays remembered (`unavailableChoice`).
- Decimal values in editable fields go through `LocalizedDecimal` (region decimal comma/point, ASCII digits, no
  grouping); field parsers accept both separators. File formats and CLI output keep ".".
- Default toolbars hold only frequent actions. A command that already has a home elsewhere (zoom when the window has
  a zoom slider, print/export in File, page tools in a menu) goes to `ToolbarController(optional:)`: it stays in
  Customize Toolbar but is not placed by default. Never put the same action twice in one window (toolbar and inspector).
- Subtitle: position and state only ("Стр. 3 из 12", "Лист 2 · A1:C4"). Counts (words, characters) belong in the
  status bar; the two never repeat each other.
- Inspector pattern (approved 2026-12-08, canvas page 3; `Sources/Shared/Inspector.swift`): the selection's properties
  live in the right-hand inspector and apply at once, each change one ⌘Z step, with no OK/Apply. Its tabs are one
  `InspectorTabs` bar (equal segments, text labels; icons with tooltips only where text cannot fit, as PPT42's five)
  pinned 12 pt below the top, 14 pt from the sides (`Inspector42.top`, `.inset`). Sections start with
  `Inspector42.header` (11 pt bold, uppercase, secondary); a panel never repeats its tab's name as a title. Tabs now:
  DOC42 Text | Paragraph | Document (2026-12-08), PPT42 Slide | Object | Text | Animation, with Document (theme, slide
  size, show options) when nothing is selected and Comments opened from the toolbar (2026-12-08), IMG42 Info | Adjust
  (one inspector, the tab follows the View command), SCN42 Settings | History, XLS42 Cell | Text | Sheet (2026-12-08;
  replaces the Format Cells window, which stays only for regression scenarios). The remaining tab sets approved on pages
  6–11 (SCN42 Scan | Page, LBL42 Element | Label | Sheet) are not built yet.
- Popovers: a quick pick opened from a control is a transient popover attached to it by its arrow, never a free
  window or a modal form. `NSPopover.present(_:from:toolbarItems:fallback:)` attaches to the clicked view, else to the
  first visible toolbar item given (a command chosen from the Insert ▾ or Sign ▾ menu opens at that button), else to the
  fallback rect. A sheet is only for a question about the whole document (save, replace, sign with certificate).
- Status bar (approved 2026-12-08): every editor has one, `StatusBar42` (Shared/StatusBar.swift), 28 pt under the
  document, window background with a top separator. Left: position and counters as `StatusValue`s (11 pt secondary);
  a value with more to show is clickable (hand cursor, underline on hover, accessibility press): DOC42 words →
  Statistics, XLS42 sum → the function menu. Right: the editor's accessories (DOC42 view buttons, SCN42 view switch,
  LBL42 problems) then `StatusZoom` (−, mini slider 100 pt, +, percentage; a click on the percentage fits the page,
  sheet width, slide or image). Zoom is no longer a default toolbar item (it stays in Customize Toolbar). Contents:
  DOC42 "Page n of m" (Pages view only), words, proofing language (a click picks it: automatic or one of the
  spelling languages, per window, not saved with the file), "● Tracking Changes" in red while tracking (a click opens the review popover)
  and "Changes: n · Comments: n" (a click goes to the next change or comment); XLS42 selection functions and sheet info; PDF42 page size; PPT42 layout name; IMG42
  position, pixel size, edited/slideshow state (the window subtitle is empty); SCN42 device state and page count;
  LBL42 what will print, no zoom. View › Hide/Show Status Bar in every editor, remembered per app
  (`doc.`, `ppt.`, `pdf.`, `img.`, `scn.`, `lbl.statusBar`; XLS42 keeps its own).
- DOC42 review (macOS, 2026-12-08): the toolbar Comments button opens a popover (New Comment ⌥⌘M; Comments in Margin
  ⇧⌘K, Changes in Text, Track Changes ⇧⌘E; Accept All, Reject All). Comment and change cards in the margin are flat,
  with an initials avatar coloured per author, and are raised with a shadow when active; insertions are underlined in
  the author's colour, deletions struck through in red. Review › Next Change or Comment. Shortcut moves: Styles ⌥⌘T,
  Ruler ⌘R, Comments in Margin ⇧⌘K; Insert Table and Stamps lost theirs.
- DOC42 views (macOS, 2026-12-08): Pages (paginated, as printed), Continuous (the same formatted document in a
  centred column of at most 640 pt of text, narrower only with the window, no rulers or page numbers; each page or
  section break starts a new sheet sized to its section's text — `PagedView.ViewMode.web`) and Text (the file's own text).
  Each format shows only its views: DOCX/DOC/ODT/RTF Pages + Continuous (Pages first), Markdown/HTML Continuous +
  Text (Continuous first; their formatted view is never paginated, printing still is), an imported EPUB Continuous
  only, plain-text/source files Text only. `DocViewButtons` puts one small icon button per view (Pages, Continuous,
  Text order) at the right end of the status bar, immediately left of the zoom slider; the active one has an accent
  tint background and accent icon; tooltips/accessibility labels read "Pages ⌘1", "Continuous ⌘2", "Text ⌘3"
  (identifiers `DOC42.view.pages|continuous|text`). With a single view there are no buttons. View › Pages ⌘1,
  Continuous ⌘2, Text ⌘3 are radio-checked and hidden when the format lacks the view; a hidden ⌥⌘U item toggles Text.
  The page-arrangement segments (Single, Book, Multiple) show only in the Pages view. The last chosen view is
  remembered per kind (`doc.view.document`, `doc.view.markup`). Switching never edits or converts the file.
  Markdown/HTML show their format before the text language on the status bar's left.
- The Text view replaces the page area (rulers included); the side panel and format bar step aside and come back
  with the formatted view. Commands that edit the formatted text are disabled while the text is shown; find and
  search act on it. In the formatted view of Markdown/HTML only commands the file's markup can express stay enabled
  (text, Bold/Italic/Strikethrough, HTML Underline, paragraph styles, lists, find/replace, view and zoom).
- DOC42 has no Export commands (macOS, 2026-12-08). File › Save As… (and Save of a new document) shows a Format popup
  with every format DOC42 writes — Word .docx, Word 97 .doc, ODT, RTF, Markdown, HTML, plain text, EPUB, PDF (a
  source file's own type first) — defaulting to the current one; the choice changes the file extension. One
  secondary line in the panel names what the target loses (only when the document holds more formatting than the
  target). Editable formats convert: the window then refers to the new file, and a conversion into Markdown, HTML or
  plain text rereads the saved file so views and tools are that format's. PDF (with the former Export-as-PDF range,
  picture quality, bookmarks and comments options in the panel) and EPUB are written beside the document; the window
  stays with the original file.
- Plain-text and source files (DOC42 `.txt`, `.json`, `.py`, `.swift`…, 2026-12-07) use the same text pane and open
  only in the Text view.
  The text pane (`MarkupSourcePane` + `CodeEditor.swift`) is shared with the Markup view: monospaced text, a
  line-number gutter, the caret line tinted, highlighting by language, Return keeps (and after `{ [ (`, Python `:`
  deepens) indentation in the file's own unit, Tab/⇧Tab and ⌘]/⌘[ shift lines, ⌘/ toggles comments, Go to Line
  (⌘L), Wrap Lines (View), zoom changes the text size. The status bar shows "Line n, Column n" on the left and
  language · encoding · line ending on the right, before the view buttons and zoom.
- Start window on macOS (`WelcomeWindowController`, approved 2026-12-08, canvas page "start"; the Rust hosts still
  draw the 2026-12-04 layout from `suite42_app::start` until the Windows/Linux step). 900×580. The left 260 pt sidebar
  is centred: app icon (84), code name, caption (`App.caption`), the action buttons (32 pt high, title plus the menu
  shortcut, the first in accent) and "Version …". The right side lists recent files (56 pt rows: Quick Look thumbnail,
  name, folder, date) with a search field; pinned files (context menu Pin/Unpin, key `Suite42.pinnedRecents`) come
  first with a red pin. With no recent files it shows a dashed drop area with place chips (iCloud Drive, Documents,
  Downloads, Desktop) that open the Open panel there. Files dropped on the window open. The language picker moved to
  Settings (⌘,, `SettingsWindowController`, the default when an app has no settings of its own).
  Actions: DOC42/XLS42/PPT42 New, From Template…, Open…; PDF42 Open PDF…, New Document; IMG42 Open…, Open Folder…;
  SCN42 New Scan, Scan with iPhone…, Open… (SCN42 still launches into a scan window); LBL42 New Label, From Template…,
  Open….
- Templates window (`TemplatesWindowController`, `TemplateSource`): File > New from Template… (⇧⌘N, `spec.newFromTemplate`)
  and the start window's From Template… open one 900×580 window: title, search, category chips ("All" first), a
  selectable card grid (click selects, double-click or Return creates, Esc cancels) and an optional extra button at
  the bottom left (PPT42 "Open Template File…"). `.cards` gives cards with categories; `.custom` hosts an app view
  (LBL42 chooser, whose first card grid is switched to selection mode). Creating closes both windows. DOC42
  (`DocTemplates`: letters, contracts, reports, personal) and XLS42 (`SheetTemplates`: finance, work, home) have six
  templates each, with body text in en/ru/tr; PPT42 lists its themes. Shortcut moves: PPT42 New Slide and XLS42
  Insert Sheet are ⌥⇧⌘N.
- LBL42 editor frame (2026-12-04), shared with the web and Rust hosts: toolbar with Undo/Redo, a Label | Sheet view
  switch (⌘1/⌘2), insert tools (Text, Code, Picture, Icon and the Shape drop-down: Frame, Line | Ellipse, Polygon,
  Star, Seal, Wavy shape, Tag | Mark…), the stock or printer name and the accent
  "Print…" button; the label (or the whole sheet/roll) in the middle; the data area under it (fill mode, Paste from
  Excel, Open Table…, + Column, the table with columns used on the label marked ●); the inspector on the right.
  In Label view the inspector edits the selected element or the label and ends with the check of the shown label;
  in Sheet view it holds the print target, sheet or printer settings, used stickers, test print and printing.
- `Panels.toggleAll` saves the current visibility per window and restores it. App-specific panels must do the same;
  temporary hiding must not overwrite preferences for later windows (DOC42 ruler/comments use non-persisting setters).
- At narrow widths, `ToolStrip` moves groups into its More menu; native toolbars use their overflow menu.
- DOC42 has a 30 pt horizontal ruler above the document viewport and a 30 pt vertical ruler to its left, in the Pages
  view only (Continuous and Text have none). One View command (⌘R) shows/hides both. While a margin or indent is
  dragged a dashed guide line crosses the pages and the tooltip names the value ("Left margin: 3,0 cm"); a double click
  on the ruler opens the Document tab with the nearest margin's field focused. The approved 22 pt height and a 1 mm
  step with ⌥ were not adopted: the grips and triangles need 30 pt, and ⌥ keeps moving freely. Horizontal page-margin grips occupy the middle band, separately from paragraph-indent triangles;
  native down/drag/up events preview the value and commit one undoable change on release. Geometry tracks scroll,
  zoom, sections and the active column/header. Web layout disables print-margin grips. Test actions as well as
  appearance: a visible ruler is not evidence that its controls work.

## PDF42 editing and output contracts

- Window (approved 2026-12-08): toolbar sidebar, Insert ▾ (from file, image, text box), Sign ▾ (signatures and stamps,
  Sign…, Verify), Comment; right — search, Share, inspector (⌃⌥⌘I). The markup strip is visible by default
  (`pdf.markupBar`) and grouped select | highlight, underline, strike | ink, rectangle, oval | text, note | edit text,
  white-out, redact, form fields, crop | colour, width, font size.
- Status bar: "Page n of m", "Markups: n" (click → next markup), signature state (green signed, orange changed after
  signing or "Saving removes the signature", grey not verified; click → signer cards, Show on Page, Verification
  Report…) and a Page / Two Pages / Thumbnails switch. The page grid's thumbnails carry rotate left/right and delete;
  page commands act on the grid selection while it is shown.
- Stamps from Sign ▾ follow the pointer as a ghost and are placed with a click (Esc cancels). Sign Digitally is a
  popover (certificate, reason, location, More…) listing only identities valid now with digital-signature or
  non-repudiation key usage; without one it explains how to get a certificate.
- The inspector holds Find and Redact: a query plus sets (names, phones, e-mail, Luhn-valid card numbers, passports),
  a checked match list highlighted on the page, and Redact Checked…, which adds one redaction per line in one Undo
  group and then applies them.
- Save As chooses the format (PDF, smaller PDF, password PDF, PDF/A, Word, RTF, text, HTML, PNG/JPEG per page); every
  format other than PDF is written beside the file and the window stays with the original.

- Pending in-place text participates in dirty state. Save/export commits the visible draft before taking a snapshot;
  unchanged edits do not create Undo. Revert parses first: failed reads preserve the live model/draft; successful reads
  cancel interactions and restore document metadata and views with stale Undo cleared.
- Save and export render a separate snapshot. They preserve live annotation order, rotation and editability and fail
  if redaction/rendering cannot complete. They must not substitute the original unredacted document on failure.
  Apply Redactions and Compress This Document replace the same model that Save uses, with complete Undo/Redo.
- Markup selection drives the colour/line-width controls. Width targets rectangle/ellipse/ink/widget borders; it is
  disabled for text boxes, stamps, text markup and page overlays. Form tools select widgets; other markup cannot be moved by
  mistake through a form tool. Escape or a tool switch rolls back an unfinished gesture. Undo after deletion restores
  the annotation's stacking position. Edited text retains its source cover even when moved.
- Page changes preserve page identity, current page and thumbnail selection. Multi-selection commands operate on all
  selected pages. Destinations, attachment lookup and per-link magnification metadata follow reordered/replaced pages;
  Undo restores these together. Crop/size/numbering controls validate before mutation and reject nonfinite/overflowing input.
- Page-size scaling transforms annotation bounds, fonts and local drawing geometry. Pending page-content overlays are
  safely baked into a resized page while Undo retains the original editable annotations. Custom annotation drawing
  classes must be copied explicitly when retained; generic PDFAnnotation copying alone does not preserve their appearance.
- Initial View metadata and the app's opening behavior are separate. PDF42 applies supported layout/sidebar/page and
  magnification settings; window/title/tool/menu-bar and full-screen preferences remain serialized metadata for other viewers.
- OCR operates on captured input and applies only to the document state that requested it. It must not mutate source
  annotation/rotation state while rendering or overwrite intervening edits with an obsolete result.
- Outputs validate allocation bounds and replace each destination only after successful generation. Multi-file split/
  batch output is not an atomic group. Missing merge inputs are errors; a no-reduction compression still writes the
  requested unchanged copy. Unsupported formats and invalid ranges must not produce a success-shaped no-op.

These contracts describe the current source. README lists scenario boundaries; each audit records the actual checked
binary, failures/skips, installation and publication state. Native UI assertions complement saved-file inspection.

Windows DOC42 Navigator projects stable model positions into the actual Rich Edit UTF-16 buffer.
It checks text, exact hyperlink instructions and image-marker order before moving the selection,
including across tables and pictures. The live sidebar reloads independently from the editor
and adds no history entries.

## XLS42 editing and output contracts

- Commit the visible cell/formula draft before Save, Print, export, Find or a sheet/context change. The commit result
  is part of the command contract: a validation failure retains the text, focus and selection and stops the command.
  Pending text participates in the document's edited state. Successful Revert discards the draft and restores a valid
  sheet/selection; a failed read must leave both draft and workbook intact.
- Cell-content mutations preflight the actual destination, including Skip blanks and stopped fill series. Reject
  writes crossing protection, worksheet bounds, the 100,000-cell operation limit or part of a legacy array before
  changing cells or undo history. A complete array replacement removes its metadata in the same undo transaction;
  format-only paste can change a subset without changing array formulas. Large sparse clears visit stored cells.
- Windows list validation resolves fixed same-sheet ranges from the current calculated values. The grid commits
  the selected typed value and runs validation before publishing the edit. Native XLSX uses absolute addresses.
  Imported stop-style rules retain their original XML through value edits.
- Format Cells represents mixed border selections explicitly. Opening and accepting the dialog without changing a
  border preserves every edge, including imported line styles. None, Outline and All are explicit actions over the
  complete selection; Outline clears inner lines. Changing a border style/colour changes existing lines without
  inventing new ones. Native font/background colour wells turn off Automatic/No fill when a colour is selected.
  Number-format controls and their preview stay synchronized with typed values and category changes.
- Row Autofit is a document mutation with Undo/Redo, including shrinking a previously tall row. Formatting controls
  and preview rendering are separate from applying the final selection-wide change.
- Date serials retain the workbook's 1900/1904 epoch. Rendering, editing, Find, fill series and CSV/PDF output receive
  that context; import/export must not silently shift raw values. Text typed as a forced string remains a string after
  save/reopen even when it resembles a formula or date.
- Print and PDF use the same layout and explicit scope. Workbook scope contains visible sheets; selection scope
  contains the selection. Fit to width uses the required scale even for very wide tables. Frozen title repetition is
  disabled when it would consume at least 80% of the printable body. PDF export does not substitute a screenshot for
  complete sheet layout or mutate the user's print settings.

- Window (approved 2026-12-08, canvas page "XLS42"): toolbar Insert ▾ (Table, Function, Picture, Link, Note, rows,
  columns, sheet, symbols), Σ, Filter, Freeze, Notes | search, Share, inspector. The only f(x) button is in the formula
  bar, which sits right under the toolbar: name box (`NSComboBox`, defined names and Print Area; typing a cell, range,
  `Sheet!A1:B2` or a name goes there), fx, content. The format bar is optional (View, `xls.formatBar`, off by default).
- Sheet tabs (`SheetTabBar`): "+" on the left; the open sheet is a white tab hanging from the grid, the others text with
  separators; tab-colour dot; drag to reorder; double-click renames in place. Each sheet's active cell, selection and
  first visible cell are kept in the model (`Sheet.view`) and in .xlsx `sheetView`/`selection`/`activeTab`.
- The sheet is white in both appearances; only headers and gutters follow dark mode (`SheetPalette`).
- Freeze from A1 freezes the header row; the freeze line is 2 pt grey and dragging it changes the frozen rows/columns.
- Fill handle: numbers/dates continue their step, month and weekday names (system language and English) and trailing
  numbers continue; the last value shows under the outline while dragging; ⌥ on release copies.
- Editing a formula — and on the web, selecting a cell that contains a formula — colours each reference (same
  reference, same colour) in the cell, the formula bar and as a box on
  the grid (including whole-row `3:7`, whole-column `B:D` and sheet-qualified `'Лист 2'!C3` references on the active
  sheet); on macOS the box's border moves it and its bottom-right square resizes it, keeping `$` markers, and the
  function hint sits under the edited cell with the current argument bold. Across macOS, Windows (`win42`), Linux
  (`egui42`), Web, iOS/iPadOS and Android (`suite42_app::sheet::formula_edit` for the Rust hosts), the grid takes
  initial keyboard focus on open so pressing `=` (or activating `fx`, which tints in the app accent while editing a
  formula) enters Formula Point Mode at once. While the caret in either the cell editor or the formula bar sits after
  `=`, `(`, `,`, `;` or an operator (`+ - * / ^ & < > :`, ignoring trailing whitespace outside string or sheet quotes)
  — or immediately after the just-pointed reference — clicking, tapping or dragging cells (`B3`, `B3:D10`), row headers
  (`3:3`, `3:7`), column headers (`B:B`, `B:D`), the corner header (`1:1048576`) or another sheet tab (`Sheet2!B3`,
  `'Лист 2'!3:5`, quoting spaces, non-ASCII characters, leading digits, `TRUE`/`FALSE` and cell-like sheet names)
  inserts or replaces that reference instead of committing the draft. On hardware keyboards, arrow keys (+ `Shift`)
  move or extend the pointed cell/range (`F2` toggles point vs. caret movement), `Return`/`Tab` commit back to the
  origin sheet and cell, and `Escape` cancels and restores the origin sheet and cell.
- Notes are cards (`NoteCardView`): yellow corner marker, author initials and name, edited in place; the Notes button
  shows all. Authors round-trip through .xlsx comment authors.
- Filter popover: sort, one condition (the standard filter operators), a search over the values, the value list.
  .xlsx keeps either a value list or a condition per column.
- Insert › Table makes ordinary content: bold tinted header, AutoFilter, a conditional-format band rule and a totals row
  of `SUBTOTAL(109,…)` (only when the row below is empty). It is not a separate table object.
- Page Layout (status-bar Normal | Page Layout switch, View menu) draws the pages `SheetPrintView` would print: dimmed
  non-printed cells, page numbers, dashed automatic and solid manual breaks; a row break is dragged to a new row and
  becomes `Sheet.rowBreaks`, which printing honours. No rulers and no column breaks yet.
- Save As holds every format (xlsx, ods, xml, csv, tsv, pdf) with a loss warning; PDF and CSV/TSV of a multi-sheet
  workbook are written alongside and the window stays with the workbook. There is no Export.
- Status bar: Sum/Average/Min/Max with digit grouping (the active cell's number format when it has one).

These describe the source implementation. Keep scenario coverage in README and
dated binary/test/installation evidence with each audit; native action tests and PDFs establish more than panel snapshots.

## PPT42 editing and output contracts

- Window (approved 2026-12-08): toolbar Slide ▾ (layout thumbnails in the theme's colours), Insert ▾, comment; on the
  right the accent Play button (from the current slide; ⌥ or ⇧⌘↩ from the start) with a menu (From Beginning, presenter
  view, Rehearse, in a window), search, Share, inspector. The format strip is contextual: text — style, font, size,
  emphasis, colour, alignment, lists; shapes, pictures, charts — fill, line, shadow, order, align/distribute; nothing in
  it repeats the inspector, and it is empty in the sorter and outline. Status bar: "Slide n of m", theme, layout, Notes;
  right — Normal/Sorter switch and zoom (⌘+ / ⌘− / ⌘0 zoom the slide, or the thumbnails in the sorter).
- Moving objects snaps to slide edges/centre and other objects (pink guides) and to equal spacing with the neighbours
  in a row or column (brackets labelled in pt); ⌘ while dragging disables snapping.
- Sorter: large thumbnails, blue insertion line while dragging, hidden slides faded with a hidden badge.
- Save As converts; there is no Export. Formats: PPTX/ODP and templates, PDF, PDF with notes pages, slide images
  (folder), movie, outline (RTF/Markdown). Non-presentation formats are written beside the deck and the window stays
  with it; the panel shows a one-line warning per format.
- Magic Move transition: objects on both slides (same name, then same text, same picture, same placeholder) move,
  resize and rotate into place, changed ones cross-fade, the rest fade. Saved to PPTX as Morph inside
  AlternateContent with a fade fallback; ODP stores a fade.
- Presenter view: current and next slide, large notes, elapsed time (a click pauses it, orange while paused), clock,
  Previous/Next, All Slides, Pointer (the laser dot on the audience screen follows the mouse over the current slide),
  Black Screen, End Show.

- Visible in-place and outline text drafts participate in document dirty state. Commit in-place text before object
  commands; Save/export also flushes pending outline typing synchronously. Successful Revert discards drafts and delayed
  outline updates only after the replacement file has parsed. Failed reads retain the original model and draft. Opening
  and leaving unchanged text must not create a document Undo step.
- Text editing owns a text UndoManager; format changes while editing separate typing bursts. Object/document actions
  restore model and selection together. A command that commits a pending draft and changes an object can form one
  native undo group; regressions must check the complete before/after state of that group. Notes editors clear their
  local Undo when the slide/content changes; Revert clears local notes/outline histories so they cannot edit stale content.
- On Windows, accepting the modal speaker-notes editor adds one slide-scoped history entry. Office overlays patch
  supported note text and preserve other shapes and parts. Adding a PPTX note reuses a compatible notes master or
  adds a standard master using the slide theme. Unsupported layouts retain their original package data.
- Windows rehearsal reuses the normal slide-show order, transitions and navigation. The host lays out the current
  canvas alongside an independent next-slide preview and a read-only, scrollable notes control. Blanking affects
  the current canvas alone. Ending rehearsal destroys its controls and restores the editor window.
- Windows laser and pen overlays belong to the active slide show. A captured stroke stays on its slide
  until erased or the show ends. Pointer leave clears the laser, and canvas-only cursor hiding never
  changes the system cursor visibility counter. Saving, exporting and editing use the unmarked scene.
- The Windows show overview renders at most twelve thumbnails for the current page and uses the
  active show order. Keyboard and pointer selection jump by slide identity. Closing the overview
  resumes the existing timing budget. Choosing another slide starts that slide's timing.
- Windows slide image exports render the presentation scene in a bounded, opaque offscreen buffer. Batch output
  preserves original slide numbering and stages every file before publication. A destination conflict leaves
  existing files intact and rollback removes only outputs whose identities still match the published files.
- Windows slide PDF export uses the original slide dimensions and the same offscreen renderer. A4 notes pages
  use GDI for glyph measurement and raster rendering with a Unicode text layer. Long notes continue on pages
  without a slide thumbnail. The exporter preserves source bytes and publishes only a complete new PDF.
- Windows handouts use the same A4 grid for PDF export and printing. Notes and handouts go through the
  shared native printer path with fit to paper and a page range. Normal slide printing retains its scene path.
- Character/paragraph commands visit visible text containers in nested groups and table cells. Vertical alignment
  targets the edited table cell when one is active, otherwise all selected text containers. Empty-paragraph properties
  are data and must survive commit. The inspector reports effective styles from the same text-container traversal.
- Find navigates individual occurrences in objects, cells and notes. Replacement can span run boundaries, retains
  surrounding formatting, and uses the first matched character's properties for inserted text. Dynamic fields stay
  fields. Notes replacement uses the notes text view's Undo path; whole-deck replacement is a document transaction.
- Insert/delete table rows and columns transforms merged rectangles and their covered cells together. Removing an
  anchor from a surviving span retains its content at the surviving anchor. Fill/line inspector controls mutate the
  actual table style and grouped child shapes and reflect that effective style in the panel. Table No Fill is explicit
  transparency, not absent data that inherits the header theme. Unsupported table dash/autofit controls are disabled.
  Master/layout placeholder commits retain shadow, opacity and shape adjustment values as well as fill/line/text.
- Canvas transformations and Ungroup preserve the rendered child geometry, including reflections. Cross-document
  paste imports media under noncolliding names and remaps references in the same Undo transaction as inserted objects.
  Inspector numeric fields reject invalid/nonfinite geometry before a mutation, and controls re-enable when their
  mode/selection becomes eligible again.
- Notes PDF and printed notes paginate the complete text. The on-screen Notes Page is a first-page preview. PDF/image
  scope omits hidden slides unless included explicitly. Validate bitmap dimensions before allocating; export failures
  must preserve existing destination files where the exporter promises replacement safety.
- Show startup plays its first automatic animation group. Delayed animation callbacks are tied to the navigation that
  scheduled them; moving elsewhere must not reveal a build on the wrong slide.

These are local implementation contracts. Record exercised scenarios, limitations and the exact build's results in
README and the audit artifacts; passing model tests do not replace native actions, rendered-pixel assertions or saved-file checks.

## IMG42 editing and output contracts

- Viewer first (approved 2026-12-08): images open without the editing strip; Edit (toolbar, E) shows it and turns into
  Done. The strip reads select, selection ▾, object, crop, adjust | pencil, draw, shapes ▾, text, loupe, pixelate,
  stamps, size | style controls. Adjustments live only in the inspector's Adjust tab (Lighting / Colour / Detail,
  zero-centred sliders, double-click resets, Before / After button, M held shows the original).
- Crop: aspect presets include 9:16; the rectangle shows a thirds grid and its pixel size above it; a straighten ruler
  under the image (±45°, applied on release as one Undo step, double-click 0°) crops to the largest same-ratio rectangle.
- Object tool: a click asks Vision for the foreground instance under the pointer, darkens the rest and opens a popover:
  Remove Background (keeps the object on transparency), Copy, Select Background, Refine with Brush (Smart Lasso).
- Status bar: "n of m · folder", pixel size, format and file size; while edited "Edited · edits: n" (restored by Undo).
- Save As: format, quality, size, Remove location (drops the GPS dictionary), estimated file size encoded live. Export
  is gone from the File menu; Image › Revert to Original.
- New Drawing (⌘N, welcome window): a layered raster canvas at once (pasteboard image size or last size), brushes,
  layers panel, Brush / Document inspector; OpenRaster keeps layers, PNG/JPEG/TIFF flatten.
- New Vector Image (⌥⌘N, welcome window): an artboard editor with layers outline, tool strip (select, direct
  selection, rectangle, ellipse, line, pen, text, eyedropper, artboard) and Appearance / Path / Text / Arrange /
  Artboard inspector. SVG saves to itself; PDF, Illustrator (PDF-compatible) and EPS (embedded preview) open read-only
  and keep changes with Save As (SVG, PDF, PNG, JPEG, WebP if available). Illustrator/EPS files open straight in it;
  Edit on an SVG in the viewer opens the vector editor, Edit on an OpenRaster file opens the drawing editor.

- Pixel edits, markup, adjustments, image description and print resolution belong to one editing state. Undo/Redo
  restores the source pixels, markup, pixel selection, selected mark and effective inspector/markup controls together.
  A click, unchanged style or same-size resize must not create a phantom Undo entry. Native slider keyboard actions
  have the same Undo boundary as mouse drags; Reset and Look changes preserve the complete previous adjustment state.
- In-place text reads the active field editor. Only changed drafts participate in dirty state; Save/export/Print
  commits visible text. Escape discards the draft, and restoring/resetting another state cancels stale editors and
  unfinished gestures. Tool changes and Escape roll back unfinished mark movement, resizing and selection gestures.
- The displayed animated frame is the frame frozen for editing/output. Pixel edits to animated or multipage input
  produce a still image of the displayed frame/page; a successful output must not silently switch to the first frame.
  File navigation/loading clears obsolete editing sources so a new destination cannot receive a previous image's pixels.
  File-level Undo/Redo (lossless orientation and Trash) remains bound to its original URL across navigation; changing
  another file must preserve the current image. Exporting over an existing image invalidates its decoded cache and thumbnail.
- Show Original is a temporary view of the original bitmap at its original geometry, including after Crop/Resize.
  Releasing it restores the edited geometry. Delayed full-resolution adjustment renders must not overwrite that preview.
  Mutable Core Image filter instances are not shared between concurrent preview/full-resolution renders.
- Background removal, Smart Lasso, Instant Alpha and text recognition apply only to their captured image/request
  state. Revert, navigation, replacement, a newer request or intervening relevant edits invalidate older work. A stale
  asynchronous result must not clear a newer selection, overwrite edits or act on another file.
- Pixel masks match the image dimensions. Nonrectangular Crop retains transparency outside the selection; mask/render
  failure aborts output rather than returning an unmasked rectangle. Instant Alpha follows a connected colour component.
  Finite positive size/allocation checks precede bitmap creation; Smart Lasso also bounds contour resampling work.
- Resize unit switches preserve exact pixel dimensions. Proportional resize updates both dimensions; invalid dimensions
  stay invalid when units change. With Resample off, pixel dimensions are read-only and resolution changes print size.
  Mark geometry and image stamps follow pixel transforms; text annotations retain their established upright orientation.
- Output commits visible edits and checks adjustment/markup rendering. Failed rendering cannot save original pixels
  without the requested effects. Per-file destination replacement is atomic after successful encoding; a batch is not
  one atomic transaction. Do not mark the document clean or switch its file identity before a write succeeds.
- Crash recovery (Shared `RecoveryJournal`) records the dirty editing state of the shown image/page: lossless TIFF
  working pixels (bit depth, alpha and colour space kept), marks with archived colours and stamp images, adjustments,
  description and resolution. Every Undo registration, load, Save/Revert and showing another image re-evaluates the
  record; a clean state removes it, closing a window or a confirmed Quit discards it. A restored state is applied only
  after its own file/page has loaded, as one Undo step, and the window then owns the record. The original path is
  never a recovery destination; a missing original is materialized under the journal's `Recovered Files`.

These are source contracts; each audit records the exact tested binary, exercised scenarios and remaining limits.

## LBL42 macOS window (approved 2026-12-08)

- Toolbar: Label | Sheet view, Insert ▾, Shape ▾; in the centre "A4 Sheets | Label Printer"; the sheet name and the
  single Print… button (also ⌘P) at the right. The inspector no longer has a Print button.
- Data table under the canvas: the first column is a print check box per row. The checked rows are stored as the
  batch's row list ("1-3, 5", empty = all, "0" = none), so older files and the core are unchanged. Columns bound to the
  label have a blue "⟶ Name" chip header.
- A started sheet: places whose label is gone are marked "Missing Labels" (stored in `output.used`) and printing goes
  round them; "New Sheet — All Labels in Place" clears them. The word "used" is not shown. Double-clicking a label on
  the sheet opens it drawn large.

## SCN42 editing and output contracts

- Window (approved 2026-12-08): pages left, preview centre, inspector right and open by default with tabs Scan | Page |
  Document. Scan holds every scanner setting and ends in a large Scan button; Page shows the selected pages' clean-up,
  colour, rotation, Delete, Rescan This Page and the recognised text; Document lists saved scans.
- Scan is ⌘R (Return stays with text fields); ⇧⌘R scans the area marked on the overview; rotation moved to ⌘[ / ⌘].
  While scanning, the inspector button, the toolbar button and the empty-window button become a red Stop (⌘.). With
  several photos detected on the glass the button reads "Scan n Photos". An empty window has a large Scan button.
- Remove Blank Pages is on by default; pages it leaves out can be put back from the result banner (Restore).
- Save As is the save sheet (no Export items): formats, file size, name from the first recognised line ({title}) and
  "Split into documents at blank pages", which writes one file per run of pages and leaves the blank pages out.

- Pages have stable identities. Selection, insertion anchors, rescan targets and queued work refer to those identities,
  not rows that may have moved. Undo/Redo restores the complete page snapshot (base/output pixels, DPI, processing
  options/report and text) plus selection. Empty or unchanged operations do not register Undo. Dirty state compares
  complete current contents with the saved snapshot. Save completion installs the exact written snapshot as the new
  baseline, including when Undo ran during the write; Redo to that written content becomes clean again.
- Cleanup, straightening and OCR run against captured immutable pixels/options. Applying results requires the original
  page object and content revision to remain current. Pixel changes invalidate OCR; failed recognition is not cached
  as an empty page. Rendering/processing failures report an error without publishing an unprocessed fallback as success.
- Scanning, overview, source preparation, processing, OCR and saving share the controller's busy/availability state.
  Device/source changes, cancellation and window closure invalidate obsolete callbacks. Stop prevents additional scan
  callbacks from adding pages; pages already handed to processing may finish. A cancelled scan-and-print job must not
  send a partial job to the printer. Received-page processing has a separate generation from edits/OCR on existing
  pages, so starting an edit cannot discard an already acquired page. Close preserves pending work and closes after
  Save only when the document is clean.
- Scan areas are finite, bounded to the glass and nondegenerate. Source capabilities are read after the functional unit
  is selected; saved duplex/resolution settings survive the period before those capabilities are known. Bitmap/render
  scratch allocations are bounded to 32,768 pixels per side and 256,000,000 pixels; invalid
  numbers and geometry are rejected before integer conversion, allocation or Core Image operations. B&W thresholding
  preserves the dark Otsu class, including an already black/white original; packed rows account for padding bits.
- UI image import applies orientation and uses at most 6,000 pixels on the longest side. Valid source DPI is scaled
  with any pixel reduction. PDF import uses up to 250 dpi with the same pixel bound and preserves page rotation and
  effective physical size. All TIFF/PDF pages are imported, with a 2,000-page bound per input and an error for an unreadable
  page. Batches remain in memory without an aggregate page/memory budget. Raster CLI input uses full resolution within
  the larger processing bound; PDF CLI input shares the PDF rasterizer.
- Save/export capture one immutable output snapshot. OCR must finish successfully when requested. Clean state, history
  counts/thumbnails and the completion callback refer to the saved snapshot, not later pages. PDF compression preserves
  physical page size and corresponding OCR geometry. Single-page encoders cannot silently drop extra pages. Each output
  file is atomically replaced after successful encoding; a multi-file batch is not one atomic transaction. History
  removal deletes its entry/thumbnail, not the saved document.
- Windows batch PNG and JPEG export preserves each page's dimensions and DPI. It stages every file
  before publication and refuses destination conflicts. History records the actual files after success.
- Windows SCN42 filename templates prefill the editable native save field. OCR appears in that field
  only when the template asks for the first line. Preferences store the template and next number
  under a file lock, and only a completed export advances the number.
- Signature/stamp placement belongs to one page identity. Return or Print into Page commits the mark into both the
  displayed pixels and the geometry-corrected base with multiply blending; Escape, changing the shown page or its
  pixel revision, and closing the window cancel unfinished placement. Existing OCR text/geometry is preserved because
  page geometry is unchanged; pending results from the previous pixel revision are discarded. The mutation is one
  complete Undo step. Preserve grayscale/1-bit page
  kinds. Saved output contains the resulting page pixels, including PDF; no independent PDF annotation is created.
- Crash recovery (Shared `RecoveryJournal`) records all pages of a dirty, non-empty document: output pixels as lossless
  TIFF (1-bit pages repacked to 1 bit), the JPEG-held geometry base as a maximum-quality JPEG, DPI, processing options,
  report and OCR text. Every document change, including OCR and Save completion, re-evaluates the record; a clean
  document removes it, closing with Don't Save or a confirmed Quit discards it. Restored pages get fresh identities,
  open dirty without Undo history, and the window then owns the record.
- Native regression scenarios must exercise actions, mouse/key controls, complete Undo/Redo and rendered/saved data.
  Keep deterministic pixel/document checks separate from real Vision recognition/detection and virtual-scanner jobs.
  None of these substitutes for physical scanner, Continuity Camera, external sharing or printer testing. Each audit records
  the tested binary, actual results, hardware used or absent, publication state and remaining limits.

## Menu bar (`MenuBarSpec` → `MenuBar.build`)

Same skeleton and order in every app; empty Insert and Format menus are omitted. Applications can adapt or disable
standard commands to match their document model:

| Menu | Shared provides | App adds |
|---|---|---|
| **App** | About, updates (outside the App Store), Settings (optional), Services, Hide, Quit | — |
| **Файл** | New, Open, Open Recent, Close, Save, Save As, Duplicate, Revert, Page Setup, Print | `fileExtras`: export, password, … |
| **Правка** | Undo/Redo, Cut/Copy/Paste, Select All, Find ▸ | `editExtras`, `find` |
| **Вид** | Sidebar ⌃⌘S, Toolbar ⌥⌘T, Toolbar Labels, Customize, Hide All Panels ⇧⌘\, Full Screen ⌃⌘F | `view`: zoom, modes, navigation |
| **Вставка** | — | images, signatures, pages / tables / rows |
| **Формат** | — | font, paragraph / cell format |
| *App menus* | — | See the application menu list below |
| **Окно** | Minimise, Zoom, Bring All to Front | — |
| **Справка** | system search | shortcuts, welcome window |

Custom top-level menus (`Commands.swift`, localized in the app):

- PDF42: Markup, Form, Page, Signature (signing and verification, then page marks for paper copies: Electronic
  Signature Mark, Initial Every Page, Cross-Page Seal, Certification Note, then certificates).
- DOC42: Review, Table.
- XLS42: Table, Sheet, Data, Tools.
- IMG42: Image, Markup.
- PPT42: Slide, Slide Show.
- SCN42: Scan, Page, Tools.

`RecentDocumentsMenu` rebuilds Open Recent from `NSDocumentController.shared.recentDocumentURLs` when opened.
Entries route through the app's document controller; Clear Menu is disabled when empty. IMG42 and SCN42 use custom
controllers, so recent-file actions must not assume every app has an `NSDocument` editor.

### Shortcuts reserved across the suite

| Shortcut | Shared meaning where supported |
|---|---|
| ⌘N ⌘O ⌘S ⇧⌘S ⌘W ⌘P | standard file commands |
| ⌘Z ⇧⌘Z ⌘X ⌘C ⌘V ⌘A | standard edit commands |
| ⌘F ⌘G ⇧⌘G | find, next, previous |
| ⌘+ ⌘- ⌘0 ⌥⌘0 | zoom in, out, actual size, fit |
| ⌃⌘S ⌥⌘T ⌃⌘F | sidebar, toolbar, full screen |
| ⇧⌘\ | temporarily hide/restore all panels |
| ⌘1…⌘9 | tools / modes of the current tool strip |
| ⇧⌘K | insert signature or seal (shared library) |
| ⇧⌘O | Commands palette (Apple system) |
| ⌘K | Insert Link where the editor has links; not the palette |
| ⇧⌘I | insert image |
| ⌘B ⌘I ⌘U | bold, italic, underline in document/text editing contexts; SCN42 uses ⌘B for Scan |
| ⌥⌘D / ⌥⌘V | digital signature: sign / verify |
| ⇧⌘0 | welcome window |

Prefer ⌥⌘ or ⇧⌘ for app-specific shortcuts and check the assembled menu for collisions. Deliberate exceptions are
documented by the app: PPT42 uses ⇧⌘P for Play from Current Slide and removes that shortcut from Page Setup.

## Signature and stamp library

- PDF42, DOC42, XLS42, IMG42, PPT42 and SCN42 use the same local library and generator. A generated item stores a preview
  and a JSON recipe; an imported stamp also keeps its original source. Insert renders a fresh impression from the
  recipe. Importing a fixed picture retains a fixed image. Visual signatures and stamps are separate from the
  certificate-based digital-signature commands.
- **My Signature…** accepts strokes from `SignaturePad` or traces an imported picture. The pad records points,
  time and available event pressure; picture samples have no measured timing. Rendering uses stroke geometry and
  captured or modelled durations, blends structurally compatible samples, and varies each copy. The recipe keeps
  the samples, ink and chosen pen locally. Picture tracing also stores an estimated stroke-width ratio, used within
  the renderer's bounds when making copies. It does not send samples to a training service.
- Generated and learned signatures share the renderer. A smooth path defines geometry; overlapping lognormal
  movement impulses define speed along it. Ballpoint, gel, fountain and felt-tip pens convert that motion into
  different widths and ink textures. Recipes without a pen field retain the ballpoint default.
- Learned samples use one scale for both axes, with a width-aware floor for very flat strokes. Raw input, spline,
  spatial resampling, timing integration and output bitmaps have explicit work/size bounds. Reject invalid/nonfinite
  recipes before those operations; keep pixel and JSON-round-trip regressions for valid flat and wide samples.
- The signature blind-test commands create a numbered, shuffled sheet and score a tester's selected cells against its
  key. They normalize ink presentation and retain measured answers separately from generated fixtures. Correct/inverted
  fixture answers validate scoring mechanics only; a human comparison requires real reference images and independent judgments.

## Shared components

| Type | Purpose |
|---|---|
| `Command`, `Shortcut`, `commandTag(of:)` | action description; the command tag (tool, mode) arrives in `sender` |
| `MenuBarSpec`, `MenuBar.build` | menu bar |
| `RecentDocumentsMenu` | live recent-file list with custom-controller routing and Clear validation |
| `Panels`, `PanelHiding`, `ToolbarLabelsToggle` | temporary panel hiding/restoration, toolbar labels and full-screen behavior |
| `ToolbarController`, `ToolbarElement` | toolbar from commands (button, group, menu, search, view) |
| `ToolStrip` | slim bar under the toolbar; controls in rounded groups (`.group`, `.tools` exclusive, `.buttons`, `.view`) |
| `StripButton` | borderless icon button: soft hover, accent when on, optional drop-down menu (alignment, lists, borders) |
| `ColorButton` + palette | icon with a colour bar; click opens a curated palette with "No colour" and "More colours…" |
| `SizeStepper`, `stripPopUp` | compact "− 12 +" for sizes; borderless pop-ups for font/style/format |
| `PaginatedPDF` | paginated PDF of any view through the print system (exports) |
| `DocxWriter` | .docx writer (paragraphs, runs, tables, images) — the system writer drops tables |
| `BannerView` | status bar (`info / success / warning / error`); takes no height while hidden. `BannerView.install(in: root)` puts one at the top of a constraint-based window and moves the views that hung from the safe-area top below it (DOC42, XLS42); `DocumentSignatureState` drives it for signed Office/ODF files |
| `WelcomeWindowController` | start window |
| `StampLibrary`, `StampLibraryViewController`, `ImageTools` | shared library of signatures and seals, background removal; `K42_STAMP_LIBRARY=DIR` uses a separate library (audits) |
| `SigmaLognormal`, `PenRenderer`, `PenType` | sigma-lognormal timing along a smooth line (geometry and time separated); ink from speed and direction for ballpoint, gel, fountain and felt-tip pens, paper fibres |
| `SignatureBench` | measurement bench: fluency (normalized jerk, velocity peaks, hesitation), line wobble, DTW variability, Vision legibility, calibration references, `--check` thresholds |
| `SignatureLearning`, `LearnedSignature`, `SignaturePad` | user's samples: timed pad strokes or traced picture strokes (threshold, Zhang–Suen thinning, good-continuation tracing); RDP via-points with captured or modelled durations; compatible samples blended into varied copies |
| `SignatureGenerator`, `PenAlphabet` | hand-drawn letter centre lines, centripetal spline and low-pass hand; sigma-lognormal speed along that smooth path; 1320 styles (design seed low bits); impression seeds vary drift, letter position/scale and flourishes |
| `SealGenerator`, `SealCatalog` | 132 stamp templates in 15 categories built from layout families (round, oval, rect rows, office word, CJK grid, dater, table, triangle); `impress` gives imported pictures the same impression |
| `MarkGeneratorController`, `GeneratedMark`, `InkTexture` | generator window; library items keep a JSON recipe (and imported originals in `Stamps/Sources`) so each insertion renders a new impression |
| `InkColorPopUp` | ink colour presets with swatches plus Other Colour… |
| `CertificateStore`, `SigningIdentity` | certificates from the Keychain, .p12 import, self-signed creation |
| `KeyVault`, `StoredKey`, `CertificateSubject` | signing keys for Get a Certificate…: Secure Enclave P-256 or Keychain keys, PKCS#10 requests, pairing issued certificates with their keys, SHA-256 signing |
| `Theme42` | sizes, app accent colours, `NSAlert.form` |
| `RecoveryJournal`, `RecoveryAutosaver` | crash recovery for windows without NSDocument (IMG42, SCN42): one hashed, atomically written record per editing session in `~/Library/Autosave Information/<app>`; the autosaver writes 30 s after a change and clears at once when the session is clean; launch prompt `askToRestore` |
| `DebugSnapshot` | `K42_SNAPSHOT=out.png` renders a window, requests app activation, then exits unless kept open; `K42_APPEARANCE=dark\|light` forces appearance; `K42_AUDIT_RECENT=1` checks recent-menu behavior |

## Suite icon set — approved 2026-12-08

One drawing per icon in the brand's own style (canvas page 15, "Значки и графика"). This is the cross-platform
system's icon set (Windows, Linux, Android, web). The Apple system will have its own set derived from it; until then
Apple code uses this set too (see "Two design systems").

- Source: `design/icons/suite-icons.json` — SVG path data on a 24-unit grid, stroke 1.6, round caps and joins, corner
  radius 2–3; `F:` marks a filled shape. `aliases` gives second names; `sfSymbols` maps the SF Symbol names Apple
  code still uses to suite icons.
- `python3 scripts/gen-icons.py` normalises every path to absolute move/line/cubic/close and writes
  `Sources/Shared/SuiteIconData.swift`, `ios/OFF42/Support/SuiteIconData.swift`, Android `ui/SuiteIconData.kt`,
  `rust/crates/{egui42,win42}/src/suite_icons.rs` and `web/src/icons.generated.ts`; `--check` reports stale files.
  Never edit the generated files.
- Platform entry points: macOS `NSImage.suite(sfName, label, pointSize:)` (13 pt → 18 px; `.fill`/`.filled` names give
  the solid variant; an unmapped name falls back to the SF Symbol); iOS `Image(suite:)`, `Label(_:suite:)`,
  `UIImage.suite(_:)` (22 pt, scaled with Dynamic Type); Android `SuiteIcons.named("undo")` (an `ImageVector`, tinted by
  `Icon`; Material icons are no longer a dependency); Linux `egui42::icons` and Windows `chrome::marks` via
  `suite_name(icon)`; web `icon(name)`.
- Sizes: 16 menu/strip, 18 toolbar, 20–24 mobile, 28+ empty states. Colour is the text colour; the accent only for an
  "on" state; disabled 35 %. Never Unicode glyphs or emoji as interface icons.
- Adding an icon: draw it on the 24 grid in the JSON, add an SF mapping if Apple code names it, run the generator,
  then the macOS `--selftest` (every path inside the grid, every mapping and alias resolves, sample images carry ink).

## Visual parameters

- App accents (icon, details; `Theme42.App.colors` = `make_icon.swift` palette): PDF red `#FF6A5C→#D81E35`,
  DOC blue `#4FA3FF→#1659D6`, XLS green `#3FD486→#0E8A4A`, IMG purple `#B57CFF→#6A2BD9`,
  PPT orange `#FFB547→#E5671A`, SCN cyan `#3FD8E0→#0B8FA6`.
- Icons are drawn in code (`scripts/make_icon.swift`, redrawn by `build.sh` when the script changes, `./build.sh icons`
  forces it; the `.icns` files are committed). Apple's grid: 1024 px canvas, 824 px squircle body (superellipse n = 5)
  with 100 px margins and a soft drop shadow; body = vertical gradient of the app colour with a top light.
  On it each app shows its tool, not a generic sheet: PDF — tilted page with a signature and a red seal, DOC — tilted written
  page with a blue fountain-pen nib finishing its last line, XLS — panel with bars and a trend line, IMG — two photos and a sparkle, PPT — screen on a tripod,
  SCN — page coming out of a dark scanner over a glowing beam. Glyphs are drawn on a 100-unit grid (`path()` accepts a
  small SVG subset) and shadows scale with the output size. ≤ 32 px use a silhouette-only drawing.
- The group mark (`make_icon.swift … OFF42`, approved 2026-12-08) stands for the suite: six lever-arch files, four
  and two (a quiet "42"), in app colours on a warm shelf board that runs off both edges, on an ivory body
  (`#FFFCF3→#E9DFC9`). It keeps the family's squircle, light and shadows but inverts the colours: light ground,
  coloured objects. `scripts/export-suite-icon.py [site]` writes the macOS `.icns` (`Resources/OFF42`), the combined
  iOS icon (`--bleed`, a full square), the combined Android adaptive icon (`--layer` foreground and a monochrome layer
  over an ivory gradient drawable) and the favicons (`favicon.svg`, simplified, no text; `.ico`; the site's 192/512
  and apple-touch icons). The brief and the review sheets of the selection are in `design/suite-logo/`; the round 7 drafts can be redrawn
  as `OFF42-<VARIANT>-<FOREST|IVORY>`.
- Dark mode: only semantic colours (`labelColor`, `separatorColor`, `controlAccentColor` …) in Shared drawing; layer
  colours (`cgColor`) are resolved again in `viewDidChangeEffectiveAppearance`. Paper-like things (stamp tiles,
  document pages) stay white on purpose.
- Ink marks in PDF42 (signatures, stamps, page marks) are stamp annotations that draw with multiply blending:
  `ImageStampAnnotation` (raster) and `VectorMarkAnnotation` (text and frames, e.g. the e-signature mark). Both take
  the page's `/Rotate` so they read upright, and call `compensatePageRotation`, because PDFKit hands thumbnail renders
  of rotated pages an unrotated context (PDFView and saving draw in the appearance space). Place them through
  `PageMarks.pageRect` (displayed → page space). The e-signature mark is blue `#1F3D94` on an 85 mm rounded frame.
- Shared defaults (`Theme.swift`): inspector 272 pt (`Theme42.inspectorWidth`; `NSSplitViewController.fitInspector` sets it
  on open; controls stack a small caption above a full-width control, as in SCN42 Settings), desk `Theme42.desk`
  (`#f2f2f5` light, `#1a1a1c` dark; pages stay white), tool strip 36 pt (approved frame, 2026-12-08), banner 36 pt, sidebar 180 pt, spacing 8 pt, corner radius 8 pt.
  Individual window controllers set their own sidebar/inspector minimums and maximums.
- Strip: capsules fit their controls with 3 pt vertical / 4 pt horizontal padding (radius 8, 4.5 % label fill,
  hairline border), 8 pt between groups and 2 pt between controls. Buttons are 30×26 pt, or 38×26 with a menu;
  symbols 13 pt medium, hover 7 % fill, "on" = accent 18 % with accent icon.
- Group outline is a `labelColor` 8 % hairline: `separatorColor` resolves much darker on non-vibrant backgrounds.
- Related choices collapse into one drop-down that shows the current state (alignment, lists, borders, line width).
- Colours are never big wells: icon + colour bar, palette in a popover.
- Thumbnails (PDF42 sidebar, IMG42 filmstrip): one centred column in sidebars; selection is an accent outline around
  the page or picture, never a filled cell.
- Inspector/panel sections start with a bold 13 pt sentence-case header (no grey capitals); field labels carry no
  trailing colon (keys may keep it, the panel strips it). PPT42 picks layouts from thumbnails in the layout menu,
  steps transition duration with a stepper, and leaves Theme/Slide Size to the Format menu.
- IMG42 Adjust: histogram (R/G/B/luma, recomputed for the displayed image off the main thread), groups Tone / Colour /
  Detail each with a reset button, editable value fields, and sliders whose accent fill runs from zero (bipolar) or
  from the minimum. Untouched values are drawn muted.
- SCN42 settings: preset summary line under the preset ("300 dpi · Colour · A4"), sentence-case section headers,
  Scan as the only prominent button and Overview as a link beside the hint.
- PDF42 page thumbnails follow the sidebar width (104–240 pt boxes, rendered at up to 360×460 px).
- Segmented tab bars use either all text or all icons with translated tooltips (PPT42 inspector uses icons because
  five translated text labels do not fit its 290 pt width). Check intrinsic label widths across all 20 languages;
  long translations must not be clipped to the English width.
- Prominent buttons use the system accent (`bezelColor` unset); app colours are for icons only.
- Menu items carry the command's SF Symbol; cells/pages have context menus built from the same commands.
- For newly generated document text, prefer document fonts such as Helvetica Neue instead of SF, whose Cyrillic
  characters have caused PDF extraction problems. Preserve fonts from imported documents; UI text uses system fonts.

## Adding a macOS app

1. Add `Sources/<App>/`, an executable product/target depending on Shared in `Package.swift`, and `Resources/<App>/Info.plist`.
2. `Commands.swift`: every `Command` plus `menuBar: MenuBarSpec` and `toolbar: [ToolbarElement]`.
3. Window controller: actions `@objc func …(_ sender: Any?)`, validation via `validateMenuItem` / `validateToolbarItem`.
4. Add the app to `Theme42.App`, `scripts/make_icon.swift` and `build.sh`'s `ALL` list; register its translations in `main.swift`.
5. Add Quick Look type mappings only if needed, and include the app in `scripts/audit-ui.py` with representative fixtures.
6. Run `./build.sh <App>` and verify both appearances and a narrow window. Update README and the dated status report.

## Interface verification (macOS)

`python3 scripts/audit-ui.py` builds isolated test bundles from already-built debug executables and runs native
controller checks plus light/dark snapshots. It needs a logged-in desktop; bundle identifiers isolate app-specific
defaults, while the suite language remains shared. See [README.md](README.md#regression-checks) for commands.
Snapshots use AppKit view rendering, which can omit native composited material layers. Suspect artifacts must be
checked in a live window before changing layout. For example, the XLS42 Format Cells tabs were black in a cached-view
snapshot but rendered correctly in the live dialog. Responder-action tests do not simulate physical keyboard input.
For PDF42, `--app PDF42` runs markup, pages/dialogs, core controls and lifecycle regressions. Pair it with
`PDF42 --selftest` and `scripts/audit-pdf-cli.py --binary …`; keep skipped signing checks and limits of the local
self-signed fixtures explicit. Use `--binary` with `--app` to audit a packaged release executable.
For XLS42, `--app XLS42` runs the editing/formatting/lifecycle and print-layout regressions as well as snapshots.
Pair it with `XLS42 --selftest` for calculation/model checks and `scripts/audit-spreadsheets-cli.py --binary …` for
independent XLSX/ODS/CSV fixture conversions and PDF text/page checks. A fixture's scope and any skipped PDF checks
must remain visible in the recorded result.
For PPT42, `--app PPT42` adds canvas/editing, text/table/show, lifecycle and inspector suites. Pair those with
`PPT42 --selftest` and `scripts/audit-presentations-cli.py --binary …`; record skipped PDF/movie checks explicitly.
Native control tests include rendered fill/border samples and complete-document output assertions where relevant.

For IMG42, use `IMG42 --selftest`, `scripts/audit-ui.py --app IMG42` and
`scripts/audit-images-cli.py --binary …` together. Pixel fixtures cover actual masks/transforms/adjustments, native
scenarios cover controls and Undo/lifecycle, and independent saved-file checks cover encoding and metadata. Record
codec- or Vision-dependent skips explicitly; successful panel toggles are not editing/output verification.
The IMG42 native suite also exercises disposable-file Trash/Undo/Redo across navigation, actual full-screen Spaces,
VisionKit text-selection gestures and Escape, and real Vision subject segmentation. The model-dependent scenario
preserves its generated source, alpha output and masks; it must fail visibly if recognition or segmentation fails.
Native audit bundles use isolated identifiers and are re-signed. Reports distinguish original executable hashes from
the launched copies and verify unsigned Mach-O equivalence, resource manifests and unchanged inputs after the run.
For SCN42, pair `SCN42 --selftest` with `scripts/audit-scans-cli.py --binary …` and
`scripts/audit-ui.py --app SCN42 --binary …`. Native core/scanner/editing/files scenarios exercise settings, cancellation,
page gestures, complete Undo/Redo, saved snapshots and Copy-to-PDF. A separate real Vision scenario covers OCR,
orientation, document crop and photo separation. The runner also retains legacy checks and light/dark captures.
Record physical-device absence explicitly; virtual backend and print-to-file checks do not verify scanner drivers,
hardware duplex, Continuity Camera or printer output.

`localization42audit` checks the language set and aliases, process-only overrides, bundled lookup, registration
merging, formatting and English fallback without XCTest. `scripts/check_strings.py` checks catalog structure and
protected literals; `scripts/audit-localization.py` checks native welcome screens and menu language in each app.
These complement the behavioral suites and must not be reported as editing or complete linguistic review.

## Quick Look

- Only formats macOS shows as plain text or not at all get extensions (checked with `qlmanage`): Markdown
  (hosted by DOC42), `.ods` and `.tsv` (XLS42). `.docx/.xlsx/.xls/.csv/.rtf/.odt` are left to the system.
- Previews are data-based HTML (`QLIsDataBasedPreview`) with `prefers-color-scheme` light/dark CSS; thumbnails are drawn
  on white paper (portrait page for documents, zoomed grid for spreadsheets).
- One binary per kind (`QLPreview42`, `QLThumbnail42`); `build.sh` writes each host's Info.plist with its
  `QLSupportedContentTypes` (`QL_TYPES` in build.sh), bundle id `<app id>.preview|thumbnail`.
- Extensions are sandboxed (`Resources/QuickLook/Extension.entitlements`) and signed before the app; the app is
  signed without `--deep`, which would strip their entitlements.
- Extension strings use `PL("…")` (legacy rows in `Previews42/Strings.swift`, additional languages in the Shared
  catalogs) and follow the first supported system language: the sandbox cannot read the suite's language choice.

## OFF42 website contracts

The public product website lives in the standalone `off42-site` repository, independently of the macOS and Windows app builds.
A dependency-free Node generator renders 14 route types for the same 20 language
codes as `Shared.Language`. Routes use `/<locale>/`; Arabic sets `dir=rtl`. Shared
header, footer, feature illustrations, download cards and language navigation use
one renderer and stylesheet. Language changes preserve the current route. Navigation
and page content work without JavaScript; the small script closes menus on Escape/outside click.

The visual system uses warm ivory, dark green, accessible burnt-orange buttons,
large headings, a generated paper still life and clearly identified CSS/SVG workflow
illustrations. These illustrations are not screenshots or evidence of app behavior.
Responsive grids collapse for small screens; screen-reader labels must use clipping,
not negative horizontal positioning (which creates RTL overflow). Normal text contrast
must remain at least 4.5:1. The site repository’s `QA.md` retains the reproduced regression scenarios.

Every page has localized HTML, a unique title/canonical, 20 hreflang links plus
x-default, social metadata and a single H1. Feature FAQs have matching JSON-LD. Each localized home page
embeds that language's demo video (MP4 with a JPEG poster); the build check requires both for all 20 languages.
The sitemap enumerates 300 localized product routes and 140 editor routes. The root selects English
through an HTTP redirect; the site does not silently change language based on location.

The site repository’s `site.config.json` owns the GitHub destination and nullable platform release
entries. A null entry renders an unavailable status and real source/release links.
Direct downloads require a real HTTPS installer URL, version, architecture and system
requirements; SHA-256 can be shown. Publishing the website never builds, installs,
signs or notarises applications. Platform-specific capabilities and installer availability are user-visible.
Copy for both macOS and Windows must follow the implemented scope and configured releases; changes to either
platform require explicit content updates.

## Technical elements and label output (macOS)

`Shared.TechnicalElement` is the shared editable recipe. The offline encoder produces integral-module PNG
and vector PDF with quiet zones. PNG Description metadata stores the bounded versioned JSON recipe;
PDF42 annotations store the same recipe in an annotation key and draw a normal-blend vector appearance.
DOCX/XLSX/ODS preserve original technical PNG bytes, including metadata. Code values and physical sizes
are validated before insertion; editing replaces one object with normal Undo/Redo. There is no cell-link
expression or remote rendering service. Third-party resource licences/provenance live alongside assets.

Marks come from `Technical/marks.json` (imported from Lably, 2026-11-25): 97 artworks, one per file, whose id is
the file name so the earlier 14 symbol ids keep resolving. The symbol popup lists category headings (disabled
items) with indented marks carrying their id as `representedObject`; search ranks exact id/name matches first and
selects the best match. Under the preview a notice shows the mark's purpose and, in orange, its conditions of use
(conformity marks, trademarks, required registration numbers, artwork Lably had withheld as unverified). All marks
are insertable; the notice informs, it does not block. Mark names follow the interface language where Lably has
copy (11 languages), otherwise English. Raster marks (OSHA GHS PNGs, a WebKit render of the ETL file that
NSImage cannot draw) are loaded like SVGs by file extension.

Label sheets are made in LBL42 only. XLS42 → Create Labels… sends the selected range (first row as column
names when the range has more than one row, hidden rows skipped, at most 5,000 rows) through `LabelHandoff` to
LBL42, which opens it as a list of labels; DOC42 and PDF42 no longer have label commands. The LBL42 layout,
checks and outputs live in the `label42` Rust core: a template is a style plus layouts per proportion class
(strip, rectangle, square, round, tall); `variants` returns only the layouts that pass every check on a given
stock, dropping decoration by priority on small labels. The LBL42 editor (macOS inspector and the egui forms) edits
fill (solid, linear, radial, pattern), outline (colour, width, dash, round, double), opacity, blending, text
type (font, tracking, capitals, line height, arc) and shapes/icons; stacking order, groups and palettes go
through the core calls `arrange`, `group`, `ungroup`, `withGroups` and `applyPalette`, so every editor applies
the same rules. Each edit is one undo step.

`ProductionPrint` keeps calibration in NSPrintInfo, keyed by printer and paper for saved profiles.
It transforms each complete printed page, including DOC subviews and XLS images, with positive Y
meaning down on paper. Export renderers never read calibration. PDF and mixed-size DOC print paths
use a shared vector print view; the existing XLS print options remain available in their accessory.
There are no permanent sidebars or new default toolbar buttons. These shared macOS technical-element and
calibration contracts apply to macOS; the Windows apps have their own barcode and label-sheet tools, described in
[rust/README.md](rust/README.md#labels-barcodes-and-signatures).

`production42audit` verifies actual code decoding, vector/PNG output and print-to-file geometry. App native technical scenarios additionally cover
commands, controls, complete Undo/Redo and disk save/reopen. The shared UI test is opt-in with `--ui`;
coordinate it with other desktop audits. These checks do not certify physical printer alignment.

Windows spreadsheet pictures use shared grid object hooks for immutable decoded pixels, selection and a
single movement commit at pointer release. Drag previews stay in the host; document history stores cell
anchors, point offsets and physical size. Frozen panes clip objects using the same geometry as cells.
XLS42 preserves original PNG bytes (including technical recipes) in projects and Office exports; imported
Office pictures retain provenance so only the corresponding original drawing node is replaced.

Shared Windows technical-object commands pass an immutable rendered object to an app adapter. Each
adapter inserts or replaces the object in one document-history transaction and retains the portable
recipe. Object choice uses current document identities; PDF recipes share the macOS annotation key.

PDF technical appearances contain only bounded path operators, with glyph outlines and independent
physical bounds. The core validates the operator allowlist and graphics-state balance before recording
a vector stamp. Raster pixels are transient for vector placement and are not retained in its history
or emitted as an image resource. Standard image signatures continue to use their alpha image appearance.

Label inputs are immutable source snapshots. Apps can enumerate named sources; the source chooser only
appears when there is a choice. DOC tables are explicitly named because the current linear selection
API does not cover table cells. Label preferences separate tabular and text workflows, hash source
headers before restoring mappings, and exclude document contents and barcode payloads.

The Windows host defers real menu/toolbar commands received while refreshing native controls. RichEdit
and TSF can pump messages inside a refresh; generated control notifications remain suppressed, while
user commands are posted back in order after the refresh releases the model. Deferred commands are also
flushed after smaller guarded control updates and normal command dispatch.

## Windows language host

The Rust host bundles exported macOS catalogs (reproduce with `rust/scripts/export-localizations.py`).
Windows-specific labels are supplemented by `suite42-app/resources/windows-translations.json`; these override imported
keys without changing their source catalogs. `suite42_app::localization` (re-exported as `win42::localization`) owns the twenty-language set, matching, process overrides and bounded atomic preferences
in `%LOCALAPPDATA%/off42/Preferences/language.json`. View → Language confirms unsaved changes and restarts
with the current saved path. Only UI keys pass through lookup; field data and document strings stay untouched.
Choice prompts retain original values/indices independently from translated display labels. Prompt label heights
are measured with the GUI font; Arabic labels align right without mirroring document geometry. Missing Windows
keys use English. This does not establish full translation or proofing coverage.

## Windows recent documents

Each app has a bounded atomic JSON path list in `%LOCALAPPDATA%/off42/Recent Documents/`. Only successful
normal session opens and saved snapshots update it. Asynchronous opens enter the list after identity validation
and commit. File → Open Recent uses stable command IDs and the same `open_paths`/unsaved confirmation as Open.
Menu display escapes filename mnemonics and never translates paths. Clear Menu changes preferences only.
There is no document content in this file and no cloud synchronization. Import-only scan sources are excluded.

## Windows exports with settings

`App::file_input_request` optionally collects export settings before the file picker. Neither Cancel invokes the app.
`file_action_with_input` receives both confirmed values and destination, leaving ordinary `file_action` unchanged.
File action menu states now use the same app availability checks as their dispatch. PDF42 page export captures
`PageExtraction` once; each worker output clones/prunes its committed graph and remaps effective page labels.
Source state/history stay untouched. Split outputs stream into one temporary ZIP, with bounded total data,
progress, cancellation and final no-clobber publication. No partial destination is exposed.

PDF page-label overrides live in the core snapshot state, keyed by page object identity. A range edit expands only
its effective rules and commits one history transaction; unaffected labels retain their values. Clear uses an explicit
empty override to remove the catalog tree. Saving, reordering and extraction rebuild rules in the current page order.
Roman/letter display matches the macOS bounded implementation. `App::input_choices` supplies stable underlying
values for translated native choice controls, reused by page-label numbering styles.

Windows Save As uses a host-only ID outside application tool IDs. Earlier ID 18 collided with IMG/SCN crop and PDF
rectangle tools; those app tool IDs remain stable, while Save As now uses 65507. The audit detects old/new Save As
IDs so it can still inspect older downloadable previews. Canvas pointer moves update tools/redraw only during a
captured gesture; current tools have no passive-hover state. This keeps idle synthesized moves out of caption/
paint updates and lets background timers run. Native regressions check full crop pixels/history and drawn PDF
annotations, alongside the pending asynchronous-open scenario.

## Windows engineering calculations

The formula parser recognizes a complete function token (including digits/dots and Excel compatibility prefixes)
before considering A1 references; reference parsing remains separate. Scalar engineering arguments reuse bounded
expression parsing. Signed radix conversions and 48-bit operations enforce bounds before integer conversion/shifting.
Unit constants are exported reproducibly from the macOS source by `rust/scripts/export-unit-conversions.py`; the
bundled catalog is lazy and case sensitive. Dimensions, SI powers, binary-information prefixes and temperature
scale/offset handling remain separate. Explicit scalar Boolean/numeric-text coercion does not affect range filtering.

Office export obtains typed formula results from one evaluator/cache per sheet. The XLSX writer infers types from
string values, so generated text formula caches are corrected to `t="str"` before computing the embedded project
digest. The patch retains formula XML, other cell attributes and unrelated ZIP entries. Spreadsheet string escapes
preserve literal `_xHHHH_` text and encode invalid XML characters. ODS gets typed scalar values directly; error
cache display is textual because that writer has no error variant. External imports are tested after changing an
input, ensuring recomputation cannot pass solely through a saved cached result.

## Windows runtime dependency gate

The explicit MSVC target uses `+crt-static`; Cargo host tools/proc macros remain separate. CI stages binaries from
the target-specific output directory and tests with PDFium beside target-specific test executables. A bounded Python
PE reader examines import and delay-import tables, requires x64 PE32+ images and rejects redistributable C++ runtimes
and unknown libraries. OS/API-set imports and bundled PDFium are allowed. Reports record each binary's SHA-256.
The archive is created only after this gate passes. The source handoff includes the target configuration.


## PDF text export and configured file actions

A file action can resolve its extension/filter after its settings prompt and before the system picker. The
`configured_file_action` hook is read-only; prompt cancellation, invalid settings and picker cancellation start
no work. Choice controls use the same stable underlying values as ordinary command prompts.

PDF text export takes the same committed `save_snapshot` as other outputs. A worker owns the immutable bytes,
serializes PDFium use with existing search/edit sessions, and closes every native handle through RAII. It reads
pages in the requested order, coalesces equal character styles, normalizes line endings, and preserves blank page
boundaries. DOC42 adapters serialize RTF/HTML/DOCX; the HTML adapter now round-trips explicit page breaks. Font
names are sanitized before entering rich-text output. Paragraph/text/style-run limits bound allocation, and
cancellation is checked between pages and during glyph iteration. Final publication is atomic and no-clobber.


## XLS scalar text arguments and parity reporting

The extended text dispatcher preserves omitted arguments separately from explicit values. Text aggregators read
bounded row-major ranges and preserve truly blank cells as empty strings; ordinary numeric aggregation retains
its existing type-filtering rules. Existing scalar formula values remain authoritative, and Office caches use
the previously established typed result path. Text functions live behind one dispatcher with explicit argument,
output and search-work limits. Wildcard SEARCH uses bounded dynamic programming rather than repeated regex or
quadratic suffix scans. Tests strip internal Office project data and edit inputs before checking recalculation.

The reference-case exporter reads only the macOS fixed fixture list and records its SHA-256. A standalone report
compares actual portable calculation results with those examples and retains all gaps. It is a diagnostic report,
not an all-pass test or a feature-count claim; locale-dependent examples are identified separately.


The math dispatcher shares numeric coercion with the established evaluator and receives both flattened numeric
values and the original argument count. This keeps range filtering intact while rejecting invalid arities even
when ranges contain no numbers. GCD/LCM use bounded exact integers and checked products; combinatorial loops stop
when no finite f64 result is possible. Stable reciprocal/asymptotic forms avoid needless overflow for ACOTH and
SQRTPI. Calculation never substitutes NaN/Inf for a visible formula error.


## Independent native windows

The Windows host keeps one document session per process. File → New opens a blank sibling process for apps that
create documents, matching the macOS document model; it does not replace the current session, ask to discard it
or cancel its asynchronous open. File → New Window (Ctrl+Shift+N) is available in all seven apps, including viewers.
Both blank windows and additional dropped/opened documents use the same spawn helper, forwarding the current
language override and a `--` path separator. Save paths, histories and native handles remain process-local. Shared
library/preferences/recents retain their established local-file behavior.


Window placement is a separate bounded preference per app: normal workspace rectangle and maximized state only.
GetWindowPlacement/SetWindowPlacement are paired so taskbar/workspace coordinates are not mixed with screen
coordinates. Windows relocates entirely offscreen rectangles after display changes. Fullscreen slideshow windows
save their pre-fullscreen placement; minimized state is never restored. Preferences are validated and published
atomically only after close is confirmed, and preference failures do not block document closure. No document path
or text is stored in layout files.


## Rich document search and anchored replacement

Native Rich Edit Find searches its actual projection through EM_FINDTEXTEXW, using native character ranges and
wraparound. A plain model projection cannot represent table/image offsets. The host retains the existing app
adapter for plain editors and uses Rich Edit selection APIs for rich results. This fixes literal search through
structured documents without claiming new regex/whole-word behavior.

Literal body replacement is isolated in DOC42's search module. It plans bounded nonoverlapping matches before
mutating a disposable transaction, includes table paragraphs and skips images/section separators, indexes run
boundaries to retain formatting/links without rescanning all runs per match, and remaps bookmarks/comments/notes
from right to left. Matches covering invisible note markers are refused so a plain text query cannot silently remove a note. Revision/field
anchors and cached TOC content remain guarded. One history entry contains the entire operation; invalid/oversized
results commit nothing. The ODT reader isolates outer bookmark markers while parsing inline note paragraphs.


An additional preflight bounds matches multiplied by document annotation/field/revision/TOC contexts. The generic
anchor remapper is deliberately reused for consistent gravity, and excessive aggregate work is refused before
any rewrite. This prevents the independent match/document caps from multiplying into a long UI-blocking operation.

### Windows vector paths

`SceneItem::VectorPath` (`suite42_app`, re-exported by `win42`) carries compound Move/Line/Cubic/Close paths with independent optional fill
and stroke. The GDI host uses an even-odd path at the destination resolution for canvas, show and printer
output, with saved/restored DC state. PPT42 evaluates the shared preset catalog at the current shape size,
then applies the existing object transform. Yellow handles edit a temporary drag object; pointer-up commits
one model history step and cancellation drops the preview. Text uses the preset's evaluated text rectangle.
Preset identity and adjustment values remain editable across project/PPTX/ODP output. Generated MPL data
ships with source, notice and license in the Windows archive.

### Windows PDF page decorations

PDF decorations live in the PDF snapshot history and are keyed by stable page identity. A selection is validated
before committing a single multi-page operation. Header/footer and Bates tokens resolve in document order at insertion;
future page reorder retains the assigned text. Rendering and export use the current crop/quarter-turn transform.
Save snapshots add isolated Form XObjects, preserve inherited/shared page resources, and wrap original content state.
Repeated watermark forms/images and font character sets are shared. Watermarks use glyph outlines; headers and numbers
carry embedded Unicode text. Reopening leaves baked page content. Filename tokens follow only successful save callbacks.
The shared configured file action validates image-watermark settings before showing its PNG/JPEG picker.


### Windows read-only statistics and typed statistical arguments

`DialogRequest::Information` displays a localized read-only message without producing a model callback.
DOC42 statistics traverse rich body paragraphs and table cells directly; they do not flatten the Rich Edit
caret projection or alter history. Style runs are joined before Unicode word/grapheme segmentation.

XLS extended arguments preserve scalar/reference provenance and actual blank flags alongside evaluated values.
Statistical families use that information for standard and A-variant coercion and paired observations.
Distribution iterations charge the evaluator's shared step budget; argument text charges a separate cumulative
8 MiB budget before accumulation, including cache hits. Tail and inverse-tail functions avoid `1-p` cancellation.
The independent high-precision numeric fixture is QA data, not an installed runtime dependency.

Office snapshot embedding rebuilds fresh ZIP containers, preserves unrelated parts and declares the JSON part
in standard package metadata before hashing. Re-embedding removes prior private declarations/parts. ODS import
repairs only a dangling own optional snapshot declaration in its working copy. Formula token mapping operates
outside quoted literals and distinguishes ODF native F left tails from legacy Excel right-tail names.


### Windows spreadsheet financial and calendar arithmetic

Financial functions reuse typed scalar/reference arguments and the global calculation budget. IRR and RATE
solve in log-rate space, normalize residuals and use bounded bracket fallback; cash-flow sign and date-shape
checks precede solving. Loan interest discounts remaining payments rather than advancing a rounded payment
through many periods. Long-term future balances retain compensated cancellation terms.

Calendar functions work in absolute Excel serial days with a workbook offset. Explicit components preserve
day 60 without constructing an invalid Gregorian date. Business-day intervals count whole weeks and holiday
sets; WORKDAY finds the first distance reaching the requested count with bounded monotone search. Real ISO
entry values are typed dates. Native XLSX uses serial values/date formatting; ODS uses date-time values, and
external XLSX edits use the standard ISO date cell kind. Explicit imported text remains text.


The plain Windows EDIT subclass brackets native text replacement, paste/cut/clear and character operations.
Intermediate EN_CHANGE notifications are suppressed until the outer native operation returns; the host then
commits its final text once. REFRESHING notifications remain ignored, and Rich Edit keeps its existing path.
This preserves one history step when replacing a selected cell value instead of first committing its deletion.


### Windows conditions and reference information

The scalar evaluator retains the original formula-cell coordinates through nested/lazy/fallback parsers.
Reference metadata operations inspect reference syntax and cell kinds without calculating the referenced formula
when that is unnecessary. Error literals and imported error cells feed the same typed error path; error-looking
text remains text. Typed logical ranges ignore reference text/blank values and propagate errors across all operands.
IF/IFS/SWITCH/CHOOSE retain selected-branch evaluation; native result caches preserve Boolean/text/error types.


### Windows native reports and PDF comparison

`ReportRequest` presents a resizable native list, a copyable read-only detail field and explicit keep/clear
controls. Stable row indices produce `ReportEvent` callbacks; the owning app retains the data and performs
navigation/model transactions. The owner is disabled while the report is open, background completion/rendering
continues, and pending print dialogs wait until it closes. A pending report is consumed once on the UI thread.
The report does not add toolbar controls to every app.

PDF comparison reads two committed snapshots in a worker, keeps UTF-8 positions and PDF-space glyph bounds,
and compares Unicode words per page using bounded linear-memory LCS with common-prefix/suffix/disjoint fast
paths. It groups removed/replaced words into line rectangles. Temporary highlights multiply into disposable
view pixels; explicit keeping adds colored highlight annotations in one validated history transaction. Tagged
live marks can be cleared without affecting ordinary annotations; saved/reopened marks become ordinary PDF
annotations. Source/document and history identities invalidate stale results while allowing navigation and Save.

`SnapshotHistory::current_id` is opaque and follows the exact state through Undo/Redo; new branches and unequal
replacement get new identities. Saving leaves the identity unchanged. PDF snapshot guards combine it with a
unique source identity, so PDFs with matching object IDs cannot accept one another's asynchronous results.


### Windows file batches and separate results

`DialogRequest::CombineFiles` uses a native multi-select picker and a new save destination, then returns typed
paths to the app. Cancellation dispatches no model transaction. A completed background result can request a new
independent document window; its originating document/session is retained. Print/report modal work remains ordered.
Application command IDs are checked against host menus and native control-notification IDs before building UI.

PDF batch merge reads bounded inputs into disposable documents and shares the existing structural insertion
adapter. Its temporary model retains no user Undo history. Imported page-label rules resolve indirect standard
values before object renumbering and map old/new page identities; existing labels and default numbering remain
separate. Bookmarks/forms retain the existing namespace/resource validation. A fully prepared output is written to
a same-directory temporary file, checked for cancellation and published without clobbering. No input is rewritten.

Windows PDF header batches use the shared multi-file/folder dialog and return per-file outcomes in the native
report component. Report clients choose whether highlight controls and a compact first column are relevant.
App-requested continuation commands and output windows are delivered after modal owners become enabled;
settings can therefore continue into another picker without re-entering the previous input dialog. Large
settings forms use monitor-aware column placement. Batch files publish individually without replacing existing
paths, and cancellation preserves the copies already completed.


### Windows calculated spreadsheet arrays

A calculation owns disposable typed values and spill rectangles; authoritative worksheet cells own user input.
Formula anchors retain their source and calculated children never enter document history. An occupied input,
protected array span, merge or competing spill produces a blocked anchor. Matrix shape, work and cumulative text
are checked before replication. Parser-local LET bindings are scoped to the current expression. Scalar operations
lift through the existing evaluator, while conditional operations select branches before broadcasting.

Display, clipboard and export consume a single calculation per operation. Plain clipboard text uses formatted
results; private payloads preserve formulas and source coordinates. Partial spills become typed values, while
copied anchors keep calculated children empty. Export adapters write standard XLSX dynamic ranges/typed caches
and ODS matrix spans independently of the optional native project payload. External array structure preservation
remains a separate adapter responsibility; existing legacy-array edit guards are retained.


External array adapters distinguish authoritative input from cached children using standard format metadata.
Only pure, explicitly dynamic XLSX metadata records unlock caches; mixed records and legacy ranges remain guarded.
ODS matrix anchors use supported dynamic functions. Import validates overlap and bounded total range work before
clearing child inputs. Modern XLSX errors are sanitized in a disposable reader package and restored from original XML.

External scalar and array exports share one calculation/clock per sheet. Surgical XML updates preserve styles,
unknown attributes and objects, materialize only required ODS repeat runs, and clear old cache ranges without erasing
explicit inputs. XLSX registration preserves existing metadata records. Core ODS preservation checks remain strict;
a writer-injected default style is removed only where an unchanged source cell had no explicit style. Array metadata
updates occur separately from the general opaque-content preservation pass.


A spreadsheet calculation keeps full precision. Presentation formats only typed numeric results and never feeds
rounded grid strings back into arithmetic or typed Office caches. `calculated_cells` supplies sparse data-processing text;
`display_grid` and plain clipboard text share the presentation projection, while private clipboard payloads retain
source formulas/types/styles. The common cell formatter accepts an explicit sheet identity so filter/summary
references across sheets use the owning sheet's format. XLSX visibility uses the same calculation and disables the
writer's independent filter pass, preventing it from hiding formula rows that passed the application filter.

Windows PDF/scan recognition shares borrowed RGBA input and source-pixel word rectangles. The native OCR
SDK is pinned separately from Cargo, statically linked with the CRT, and ships verified offline models and
licenses. PDF workers retain only text between pages and commit against an exact source/history token;
selected-page capture normalizes disposable render geometry while the saved page retains original boxes,
rotation and annotations. Invisible font CIDs retain Unicode mappings even where a visible outline is absent.
Native backend and GUI verification is pending; the package remains a development build.

Image analysis captures an immutable shared raster and checks its pixel identity before displaying/copying
recognized words. Viewing sessions reset on file/frame navigation; drawing changes invalidate the cache
before another worker result can be accepted. Selection tint is a disposable display buffer. Applications
may omit infrequent command specifications from the toolbar while retaining menu items and accelerators.

PDF label artwork is an independent single-page snapshot. Native PDFium flattening runs under the shared
PDFium lock; the portable label renderer clips and normalizes page geometry inside one reusable form and
prunes unrelated source objects. Layout preferences retain stock/copies only. Source choices can carry
individual capture failures, so unavailable artwork does not disable other label inputs.

Document picture label sources carry encoded images and displayed dimensions; decoding is deferred until
the user chooses that source. The bounded bitmap wrapper preserves aspect ratio and composites alpha on
white paper, then reuses the PDF artwork assembly path. Other document content never enters that snapshot.

A shared PDFium mutex now covers search/edit/preview/printing initialization and teardown. Disposable
preview documents live on workers; only one BGRA page buffer enters the modal preview. UI callbacks run
outside window-state borrows, allowing standard save/print/settings dialogs without retaining engine locks.
Actual-size PDF print jobs retain immutable bytes and native document/font resources until spooling ends.

A document gesture may queue the shared label action and provide one ephemeral source override. The host
consumes it once, outside document-state borrows and after normal mouse release. PDF area selection
checks document epoch, save-state identity and current page before extracting an immutable single-page
snapshot. Selection outlines are display items only; cancellation or rerender clears the queued area.

Native rich-content label capture streams only the current selection, then formats an isolated editor.
A temporary EMF measures actual ink before allocating one bounded bitmap; the PDF stores only the
resulting selected pixels. No clipboard round trip or live-editor layout mutation is needed. Native
selected-text label sources use the same editor's UTF-16 projection rather than model-only offsets.
The initial mixed-content output is raster artwork; vector text fidelity remains a separate parity gap.

Recovery uses a readonly app snapshot contract, separate from user-save revision capture. Imported Office
containers remain in their original format; an inline presentation draft is applied only to an independent
state copy. The shared host tracks a recovered document's unsaved state independently of its newly decoded
model, so it cannot silently close or save over the original. Protected PDF sessions do not produce automatic
plaintext copies. File-menu/startup recovery is limited to inactive sessions holding no exclusive file lock.

Each journal writes one bounded, length/hash-checked atomic record on a serial worker. A failed write leaves
the previous record intact; a later Save/Discard still queues its cleanup. Claimed copies stay locked until
saved/discarded. Recovery storage is an owned cache, never an allowed document-save destination; cleanup
removes only known journal/materialization files and preserves unrelated files. Errors appear in status.

Each app exposes one ordinary print command to the shared host. The host places it in File, registers
Ctrl+P once, and retains normal command-state checks. PDF jobs distinguish actual-size label sheets from
centered/shrink-only document pages. Pure placement math uses physical sheet dimensions, separate axis
DPI and hard-margin offsets, then applies printer calibration. PDF/font resources survive through EndDoc;
queued background print jobs wait until the owner is enabled. Raster printing remains an explicit fallback.

Presentation scenes read an active inline text draft for both display and print while keeping the model's
history unchanged. Recovery deletion takes an exclusive claim and validates the record envelope but does
not require decoding/checksumming a damaged payload; recovery itself still verifies the full payload hash.

Apps may opt individual character commands into native Rich Edit formatting. The host derives command
states from the current native range and applies only the requested character mask, preserving mixed
attributes elsewhere. Empty character selections set typing attributes without a model/history mutation;
paragraph alignment changes its paragraphs even with a collapsed caret. Content changes pass through the
existing guarded projection adapter exactly once; generated control notifications
are suppressed during this operation, and a rejected projection restores the native snapshot and range.
Successful character formatting avoids a model-to-control reload, which would erase insertion attributes.

Image recovery uses an internal versioned sample/metadata record per frame, wrapped in an animation/session
record and the common hashed journal. It bypasses export codecs, retains 16-bit samples and conversion guards,
and captures readonly references to all active/inactive frames without consuming a pending save. Decoders
bound frames, dimensions, lengths, metadata counts and aggregate allocation; normal recovery produces a fresh
model and the shared host supplies the unsaved-copy lifecycle. Original paths are not output destinations.

Goal Seek freezes a workbook task before starting a cancelable worker. Numerical trials use a private model
with the ordinary formula evaluator and frozen calculation time; no trial writes enter live history or export
caches. A sealed result carries its source state/history identity and can be committed only against that state
through normal cell validation. The host's confirmation contract delivers an explicit boolean result; closing
or declining it does not apply the proposed change. Worker/session disposal signals cancellation without a UI join.

Rich Edit's projection may inject fixed view defaults and re-encode PNG resources. Only known default
padding and inline-picture properties are accepted in projection mode; regular imports stay strict.
The picture matcher tries exact resources first, then compares bounded decoded sample hashes and geometry,
restoring original compressed data/MIME/metadata on a match. It caches each source digest and bounds aggregate
pixel work; any removed or visually changed source picture still rejects the transaction. Unknown placement
properties are not silently discarded. Regression fixtures are the exact isolated native-audit source/RTF.

SCN acquisition captures generation plus an optional rescan page identity. A replacement validates the entire
batch against a private candidate that excludes the target's current slot/allocation, then replaces the target
with a fresh page and appends further feeder images in one history commit. Neither selection changes nor
index reuse redirect that callback; project generation or missing identity refuses it. Ordinary WIA acquisition
uses the same STA/result channel. Only explicit audit environment variables enable a WIC image fixture with
a bounded file barrier for deterministic cancellation/delayed callbacks; it never establishes hardware coverage.

Toolbar commands may declare toggle semantics. Native pushlike check controls receive the same checked state
as menus, while dialog/action buttons retain ordinary button semantics. Control updates occur outside model
borrows to avoid synchronous native notification reentrancy.

Windows constrained optimization runs through a sealed XLS42 task/result boundary. Tasks own a frozen private
workbook, share one evaluator per trial point and carry the source history identity; trial writes bypass live
history. Accepted values are first validated in a private candidate workbook, then the sheet model and all
values enter live history together. Discard keeps only the model. The native form declares its multiline
field indices through `input_multiline_fields`; existing first-field multiline forms retain their behavior.

Windows explicit proofing uses the installed `ISpellChecker` providers in the UI's existing COM apartment. It
checks an immutable GT_RAWTEXT UTF-16 projection, masks structural delimiters without changing positions and
validates returned ranges. Dialogs expose only installed languages and readonly source words. A correction
maps the captured UTF-16 text to the authoritative paragraph/table runs and prepares a sealed model change;
font substitutions from exported native RTF are not imported. The host loads and validates the new projection
before committing the prepared change, suppressing generated control notifications. Refusal discards it and
restores the prior native projection and selection. DOC retains source run styles/links; PPT retains its exact
style precision and object geometry. No dictionary writes or automatic correction are performed; Skip All is
limited to that checker session.

Shared Windows panel visibility belongs to each native window, separately from document history. It combines
application availability with user visibility, and the existing DPI layout reclaims sidebar/toolbar/status/ruler
space. `Window Layout` preferences persist the visibility flags with the normal placement; default flags are
omitted to retain the old placement representation. Generated UI controls still exist while hidden, so their
commands and document models remain available. Menu checks reflect availability and current visibility.

The Windows inspector keeps a pending change for the current live property form. After 250 ms of inactivity
or a click on **Done**, it asks the parent window to read and apply the fields before they can be destroyed.
A failed edit keeps the form open for correction. Opening or closing a form clears its pending state.
The parent keeps successive changes to the same property form in one Undo step. If the fields, validation
message and buttons would exceed the available height, the host opens its multi-column dialog instead.

PDF header/footer font programs are bounded immutable values, shared across decoration history and batch
workers. Windows GDI resolves the requested family/style to its actual TrueType bytes; substitution to a
missing family is refused. The shared PDF font layer validates outline-embedding permissions and preserves
full programs when subsetting is prohibited. Embedded metrics and Unicode maps come from that face. A
process-local program identity separates glyph-subset caches; actual data equality defines settings equality.
The default Noto Sans path stays available without system-font access. This font-program boundary does not
implement new shaping or font fallback behavior. Machine-readable embedding rules follow the
[OpenType OS/2 specification](https://learn.microsoft.com/typography/opentype/spec/os2).

### Windows sparse worksheet projection

`Workbook::display_cells` and `calculated_cells` calculate once and return occupied/spilled coordinates;
formatting, safe external caches and typed booleans keep the existing display semantics. Filtering, clipboard,
labels, charts, pivots, validation and printing consume sparse maps. Clipboard rectangles retain an independent
100,000-cell operation bound. Dense projections are test-only helpers; production consumers use sparse maps.
`App::sparse_table` supplies an immutable `SparseTable` with shared text storage and explicit dimensions;
legacy `table` adapters remain available. The host caches the chosen source on refresh, shows/layouts the grid
for either representation, and painting reads missing coordinates as empty text. The XLS physical row map is
shared, sorted and binary searched; hidden/filtered rows keep their physical editing/clipboard coordinates.
This removes empty-cell text allocation; the shared sparse axes below handle native grid geometry.

`App::grid_axes` optionally supplies sparse `GridAxis` geometry: default length plus overrides and cumulative
64-bit deltas in shared immutable storage. Prefix/hit queries binary search; visible traversal skips zero-length
runs and visits only cells intersecting the frozen/scrolled viewport. XLS translates physical size overrides
through its existing row map. Row labels are requested only while painting visible headers. The grid keeps a
64-bit origin, uses clipped 32-bit GDI pixels, and scales only the native scrollbar thumb when total geometry
exceeds the OS range; both scrollbar endpoints retain exact logical coordinates. Existing custom grids can use
the bounded legacy length adapter. Geometry/hit/merge/resize/editor/picture paths use the same axes.

External XLSX values and shared-formula text are read through Calamine's pinned `worksheet_cells_reader`
stream, one actual XML cell record at a time. No worksheet-range matrix is constructed. Types, dates,
modern error substitutions, per-cell formula caches, layout imports and original-package preservation retain
existing policy; record count and cumulative input text are checked before model insertion. XLS retains its legacy reader; ODS uses the sparse record import described below.

ODS import visits namespace-qualified XML cell records and expands only meaningful bounded repetitions
(up to one million records, four MB cumulative text). Empty repeated rows/columns advance coordinates.
ODF text spaces, tabs, line breaks and paragraphs are decoded explicitly with a bounded depth. Style/merge
projection and unedited-style verification visit actual coordinates; structural style shifts visit explicit styles.
Value-only ODS changes with unchanged sheet layout/styles and no active filter use the existing surgical XML
patcher extended with typed inputs. Unedited rich text, metadata and ZIP parts remain byte-for-byte; scalar
and dynamic-array caches still refresh through the common pipeline. Layout/style/structural/filter edits retain
the existing reconstruction and preservation guards. Missing XML attribute namespaces are introduced locally,
and nonexistent attribute removals need no namespace declaration. Newly materialized gaps use ODF repetition.


Worksheet capacity is now 1,048,576 by 16,384. It is independent of one-million stored-cell/four-MB text
budgets and the 100,000-cell rectangle-operation budget. Copy/paste/style/fill/CSV and native print
check operation area before expansion; native merge encoders have the same bound. Full-range validation
visits stored coordinates, checking implicit blanks algebraically. Chart series retain the old 1,000-point
maximum independently of sheet dimensions. Dense text APIs compile only for core tests; examples and app
consumers use sparse projections. Grid refresh brings a changed focus into view without snapping ordinary
scrolling back to an unchanged focus; headers fit seven-digit row numbers. Viewport expansion and full-column formula aggregation are described below.

The Windows XLS open boundary validates stored editor inputs from `Workbook::cell_inputs` across all
sheets before replacing the live session. It does not iterate the logical worksheet rectangle; implicit
blanks cannot contain unsupported control characters. Refusal preserves the previous document and caches.

Reference aggregates traverse the union of stored nonempty coordinates and ordered spill entries, in row-major
order, charging stored-data scans against the common calculation budget. SUM/AVERAGE/MIN/MAX/COUNT/COUNTA/
PRODUCT and aggregate math retain their typed range rules without visiting implicit blanks. COUNTBLANK uses
reference area minus calculated nonempty coordinates, including empty-string formula results and spill values.
Other operations still enforce their materialization budgets. This does not add whole-column reference syntax.

Native XLSX literal error inputs are emitted as formatted placeholders and corrected through the existing typed
cache XML writer to standard `t="e"` cells without formulas. Supported legacy/modern codes retain their exact
raw errors; unrecognized literal XLSX error codes are refused. Native ODS literal errors are tagged by the shared
surgical typed-input patcher. Ordinary error-looking strings stay strings. The disposable Calamine working copy
also normalizes GETTING_DATA before restoring the original code, and the evaluator recognizes the supported
modern errors without changing ERROR.TYPE's explicit mappings.

Grid selection/frozen-row queries binary-search the shared physical-row map. Picture moves use the same
sparse 64-bit axes as painting and hit testing for both prefix positions and destination lookup; no per-row
walk is needed to move an object near the bottom of a large sheet. The existing visible-anchor/point-unit
policy and one-transaction history remain intact.

Whole-axis reference parsing accepts optional absolute markers, quoted sheet qualifiers and global Excel
row/column endpoints. Valid formula references into unallocated blank area evaluate as blanks/zero without
changing sheet data/extent; past-capacity references still fail. INDEX's reference form resolves its source
rectangle before materializing only the chosen result; array-valued first arguments retain the array path.
INDIRECT accepts whole-axis address text while still refusing arbitrary expressions. ODF conversion retains
whole-axis operands in bracket notation, including row-only endpoints. Native Office writers and importers
use the standard activeTab/ActiveTable metadata, independently of the private snapshot. External tab-state
saves surgically update the first workbook view and its sheet selection flags; ODS reads/writes ActiveTable
by namespace URI and creates missing settings with a manifest entry. Other views, cell XML, styles and
unknown ZIP members remain unchanged. Same-active-sheet reordering preserves existing grouping flags.
Existing allocated-coordinate editing bounds and array budgets remain.

Conditional reference aggregates collect the union of occupied relative offsets from all criteria and the
optional target, including spill coordinates. Counting adds the area of omitted offsets only when all
criteria accept a physical blank. Summing/averaging/extrema inspect typed occupied target values; numeric
counts exclude blank/text/logical targets, while selected errors propagate. Criteria use computed emptiness,
so formula-empty strings and nonempty spill cells are distinguished. Work for stored traversal, predicates
and wildcard matching shares the existing evaluation budget. SUMIF/AVERAGEIF target anchoring follows the
criteria dimensions with global bounds; IFS validates equal shapes before traversal.

Windows blank-grid growth is per-document viewport state, keyed by sheet identity. Scroll/keyboard edges
request extra rows/columns through App::extend_grid_view; the native host refreshes its sparse projection
without mutating document data or history. Out-of-allocation selections remain in the viewport until edited.
Workbook::edit_expanding runs an edit against a private bounded state and commits dimensions/selection/data
as one history step. Errors and no-ops preserve the original state and redo branch. Mapped typed/TSV paste
validates global mapping axes, then grows to the actually used destinations in its existing atomic edit.
External ODS positive blank allocation growth does not shift references; value-only saves normalize this
allocation difference when choosing the surgical XML path. Shrinking/structural changes keep their guards.

Native grid snapshots now carry a document/sheet identity independent of ordinary edits and focus
coordinates. The grid resets scroll and transient drag state on identity changes before extending blank
space or revealing the selected cell. Successful Open/New advance the document generation; rejected Open
preserves it, and sheet identity distinguishes same-focus tab changes. A small sheet's scroll clamping is
not relied on as a document-reset mechanism. Range commands use bounded growth transactions; mapped
serial output grows only its actual destinations.

A lexical formula normalization layer shares the macOS Russian alias table. It supplies disposable
canonical text to evaluation, spill discovery and standard Office writers without replacing authoritative
editor input. Semicolons become argument separators only outside inline arrays; quoted strings/sheets and
structured headers are copied intact. Unicode unquoted sheet prefixes are quoted for standard output.
Error constants are normalized before ODF reference tokenization (OpenFormula 1.3 §5.12). Tests inspect
independent packages and retain exact original-state Undo for external edits.

Stable sorting uses typed keys from one bounded evaluation session. Nonempty-key line indexes are ordered
explicitly; omitted all-blank lines map algebraically into the stable trailing group. Only stored cells move,
including styles and relative formula inputs. This removes rectangular materialization from sorting. Rows
and columns share the same permutation, with optional headers, multiple directions, natural ASCII number
segments and custom priorities. Key slots and evaluation work are independently bounded; failed rules,
merged/array/spill blocks and unsupported external sources leave the original history untouched. The basic
sort dialog stays compact; advanced options have their own menu dialog.

Common ODS numeric formats are encoded as standard number-style/percentage-style definitions with
explicit decimal/minimum digit/grouping and en-US punctuation. Native cell styles reference deduplicated
definitions; numeric values remain unrounded while numeric text caches are formatted independently.
Import resolves namespace-qualified definitions and parent number styles. Surgical input/array/scalar cache
updates carry number-format context, keeping percentage type and display text separate from numeric data.
Formatting changes are bounded by XML size and unique-style counts; unsupported code families remain
guarded. Unchanged style definitions and unknown ZIP parts survive value-only external saves.

## macOS format adapters

The document and presentation importers preserve the source when converting reflowable EPUB or editable Keynote content. The spreadsheet XML adapter reads and writes the Excel 2003 XML format. IMG42 uses the OpenRaster merged preview and writes flattened images. PDF42 converts supported raster printer jobs to and from pages through Shared codecs.

## Browser tool entry pages

Each tool opens at `/app/<language>/<tool>/`. The entry page explains the available operations beside the open and create controls. The drawer and browser history switch tools in the current tab. Document, spreadsheet and presentation editors offer a blank file. The image editor shows the opened image, its pixel dimensions, rotation, horizontal reflection and Undo/Redo.

## Phone and tablet editors

iPhone and iPad follow the Apple design system with macOS. Android and the browser follow the cross-platform system.

- **Apple system on iPhone and iPad — implemented 2026-12-19, local, not released.** Until then the iOS screens used
  the mobile kit shared with Android (capsule chips and buttons, a floating FAB, a drawer, Material icons). The kit
  (`ios/OFF42/Views/Phone/Kit.swift`, `Theme.swift`) now follows the Mac's Apple system; screens keep their layout
  where it already fits iOS and change where it did not:
  - System semantic colours (`systemBackground`, `secondarySystemBackground`, `tertiarySystemFill`, `label`,
    `secondaryLabel`, `separator`), system text styles with Dynamic Type, bars in the system `.bar` material.
    The app accent hues stay the shared ones; the "on" container is the accent tint with accent text.
  - OFF42's Apple icon set (`ios/OFF42/Support/AppleIconData.swift`, generated with the Mac's by
    `scripts/gen-apple-icons.py`; drawn by `AppleIcon`): `Image(suite:)` draws it first, the suite set only for a
    name the Apple set lacks. Back is the chevron, More the horizontal ellipsis, the device place is "iphone".
  - Radii as on the Mac (`Theme.cardRadius` 14, `dockRadius` 16, `buttonRadius` 10, `primaryRadius` 12,
    `fieldRadius` 8, `tagRadius` 6). No capsules: choice buttons, search fields, tags and page hints are rounded
    rectangles; circles only for colour swatches, avatars, capture and close-sheet buttons.
  - Home (files): a top row with Places (left), list/grid and "+" (right), the large title, a full-width search
    field, choice buttons for the file types. Places open as a system sheet on iPhone (not a drawer with a scrim) and
    stay docked as a sidebar at regular width. "+" in the top row replaces the floating Create button; inside a
    folder the Create button stays at the bottom right as the accent rounded rectangle (radius 12).
  - Editor tools: the bottom action bar is a floating dock (material, radius 16, icon over a short label, at most
    five, active tool accent-tinted, centred, at most 460 pt wide), as on the Mac. The keyboard tool strip is a
    material bar. Edit mode ends with the word Done in the accent. Sheets use the system corners and grabber with a
    round grey close button; toasts and banners are cards (radius 14).
  - Per app (same pass): DOC42 keeps a light bar over the white page in Dark Mode on iPhone (reading and Pages);
    find hides the page hint and Edit. XLS42 sheet tabs sit under the formula bar (rounded rectangles, current one
    accent-tinted, "+" first, 44 pt rows); dock Format, Insert, Sum, Sort, Filter, Chart; Freeze in More; the dock
    hides while typing. PPT42: Edit is the word in the bar next to Play (no floating button); edit-mode dock Format,
    Insert, Text, Layout, Notes; the stage stays light for editing, dark only in the slide show. PDF42 markup tools
    and SCN42 Add Pages are floating docks; page number and tool hint float as small cards above the dock. IMG42
    viewer and markup and SCN42 Edges are black stages with a dark-scheme navigation bar; dock labels are short
    (Rotate, Flip). SCN42's home is titled Scans with its own empty text. LBL42's Print is the fifth dock item.
  - iPad (regular width): one top bar — back chevron, sidebar switch, title and state at the left, the app's tools
    centred, Undo/Redo and the screen's own items at the right; when the tools do not fit (portrait, Split View) they
    move to a centred format bar under it. The inspector is 320 pt, the status bar 32 pt on the bar material. Every
    editor takes its product's accent (SCN42 teal, not PDF red). Settings is an inset-grouped form.
  - **COM42 Mac calls (2026-12-21).** Participants sits beside the window controls, leaving the top right for collapse and elapsed time. The meeting title has a separate row. The floating capsule wraps the name and keeps the call view mounted while the user works in chat.

  - **COM42 Mac presentation controls (2026-12-21).** During capture the menu bar item belongs to the active call view. Hiding leaves WebKit mounted. Click the item to bring the hidden call forward. Right-click for the current source, microphone and stop actions. Remove the item on stop or teardown.

  - **COM42 blocking, reporting and removing people — added 2026-12-20 (Mac and iPhone/iPad, local, not released).**
    Same model on both (`Sources/COM42/ComSafety.swift`, `ios/OFF42/Views/Suite/ComSafety.swift`): Block, Report… and
    (host, in a call) Remove from Call are menu items wherever a person appears — the message context menu, the direct
    chat's More menu, a contact row's context menu and the call's Participants list (Mac: a "person.2" button over
    the expanded call opens a popover; iPhone/iPad: the participants sheet, swipe or long-press). Icons from the Apple
    set: Block/Unblock `xCircle`, Report `warn`, hidden message `eyeOff`, Remove from Call `close`. Block and Remove
    from Call always confirm in a system alert with a destructive button; Unblock does not. A blocked person's
    message is a one-line placeholder ("Message from a blocked person", `eyeOff`, secondary text) with a Show button
    that reveals that one message; previews skip it. Report is a sheet: six reasons as a single-choice list, an
    optional details field, "Also block this person" (hidden when already blocked), a note naming info@dnn.cc, and
    Cancel / Continue in Mail — it opens a prefilled email the user sends; nothing is sent automatically. Settings
    lists Blocked People with Unblock per row and an empty-state line. Blocked contacts lose their presence dot and
    Call action; Add Contact shows "Blocked" and disables Add. Mac sheets/popovers are AppKit-styled; iPhone/iPad use
    a Form sheet, `.contextMenu` and `.alert`.
  - **COM42 terms of use — added 2026-12-20 (Mac and iPhone/iPad, local, not released).** Same model on both
    (`Sources/COM42/ComTerms.swift`, `ios/OFF42/Views/Suite/ComTerms.swift`; the page is off42-site `/<lang>/terms/`).
    Before the first message, file (voice messages too), reaction, new room or meeting link, scheduled call, quick reply
    to a ring, and before starting, joining by link or answering a call — for guests too — a sheet asks for the terms;
    the Saved Messages room is exempt. Sheet: title "COM42 Terms of Use", one intro line (or "have changed" when an
    older version was accepted), five short points (13+, what is not allowed, the user's responsibility, Report… or
    info@dnn.cc with the 24-hour working-day target, blocking and host removal), "Read the Terms of Use" (link to the
    site in the app's language), Cancel and "I Agree". Mac: a 460 pt AppKit-styled sheet with bullet points, Cancel /
    I Agree (default) at the bottom right. iPhone/iPad: a large navigation sheet, Cancel in the toolbar, the points on a
    `Theme.fill` card with accent dots, the full-width primary card button "I Agree"; swipe-to-dismiss is off. Cancel
    sends and creates nothing and keeps the draft in the composer; I Agree closes the sheet and then runs the waiting
    action once. The sheet waits until any other sheet has closed (join-by-link, new meeting, share-to-chat). Settings
    has a "Terms of Use" section with "Version of <effective date>, accepted on <date>" (or "Not accepted yet…") and the
    link. The acceptance (version + date) is `terms.json` in COM42's data folder; a new `ComTerms.version` asks again.

- **Cross-platform system on Android — approved 2026-12-20; kit moved to it the same day (local, not released).**
  In code: `ui/theme/KitColors.kt` and `Theme.kt` (tokens and app tones), `ui/Kit.kt` (`KitToolGroup`, `KitTool` 40×36,
  `KitTabs` fixed equal-width underline tabs for 2–3 sections, `KitSegmented` 8/6, `KitChip` 8, capsule `KitPrimaryButton`/`KitSecondaryButton` 48 in the
  soft container, `KitFab` 16, `KitActionBar` without an indicator); worksheet tabs on the phone are underline tabs;
  the rail and drawer items have no pill. The phone home has the bottom navigation of places (Recent, Starred, On this
  device; `KitActionBar`, accent icon and bold label, tags `home-nav-*`); the drawer keeps storages, the apps, Settings
  and About, and on wide screens it stays open in place of the bottom bar. The Create row starts with the Blank tile
  in the app's soft colour with its mark and a "+" badge, then the templates' previews (radius 8). IMG42 opens videos
  in its player (`ui/VideoScreen.kt`): the picture on black in its own aspect, titles and subtitles drawn over it by the
  same painter that draws them into a saved video (`VideoOverlay.kt`; sizes are shares of the picture's shorter side,
  titles bold with an outline in the opposite tone, subtitles white on a 67 % black plate at radius 0.2 × letter size),
  a transport row (±10 s, play/pause, speed, subtitles on/off in the accent when shown) and four short underline tabs
  Trim / Clips / Text / Export. Text has a segmented Titles | Subtitles switch: titles are rows (radius 12, the
  chosen one on the soft container) opening a text field, Start/End here chips, Position, Size and Colour choices
  (white, near-black, yellow and the IMG, PDF and DOC accents); subtitles show the file, a Show switch, the shift with
  ±0.1/±0.5 s chips and the cues (tap: go to it and edit its text). Export offers Keep sound and, with subtitles, a
  separate SRT file / burn into the picture / leave out. Without titles or burned-in subtitles `VideoEdit.kt` copies
  the clips without re-encoding; with them `VideoRender.kt` re-encodes the picture (exact cuts, sound copied) with
  progress and Cancel. Generator `design/android/gen.py`, previews `design/android/*.png`. Sketches: the canvas "OFF42 для Android — дизайн-система и эскизы" (13 phone screens and a tablet
  DOC42). Not modelled on the iPhone or Mac screens; the web kit's tokens with Material 3 structure:
  - Colours from the web kit unchanged (`--bg` #FFFFFF, `--chrome` #F6F6F7 for bars, `--field` #EEF1F5 for search,
    `--line` #E2E2E5, `--text` #1D1D1F, `--muted` #6E6E73, `--snack` #30333A; dark `--bg` #1F1F21, `--chrome`
    #262628, `--surface` #2C2C2E). Each app has an accent, a soft container and on-container text (DOC #1659D6 /
    #D6E3FB / #0B2F6B, XLS #0E8A4A, PPT #E5671A, PDF #D81E35, IMG #6A2BD9, SCN #0F7C86, LBL #E2522C, EML #2563EB,
    COM #5B53F0, CAL #E11D48, NOT #D97706). The page, sheet and slide stay white in the dark theme.
  - Roboto (Roboto Mono for formulas); scale 28/22/18/16/14/12; 4 dp grid.
  - Shapes: a capsule only for action buttons (40 dp) and search (48 dp). Chips, toggles and counters 8 dp, inner
    segments 6 dp; tool groups and menus 8 dp; cards 12 dp; bottom sheets 20 dp at the top; text fields 6 dp; FAB
    16 dp. Sections inside a sheet and worksheet tabs are underline tabs in the accent. Shadows only on floating
    items (FAB, menus, snackbar).
  - Editors: top app bar (back, title with state, Undo and the screen's actions, More), then the web kit's tool strip
    of groups (40×36 buttons, 20 dp suite icons, on = soft container with accent icon) that scrolls sideways. The
    inspector is a bottom sheet on the phone and a 320 dp side panel on the tablet. Viewer and camera screens (IMG42,
    SCN42, calls) are dark.
  - Home: search, file-type chips, Create tiles in each app's soft container with its icon, recent files, extended
    FAB, bottom navigation (the selected item is its icon and bold label in the accent, no indicator pill; the
    same on the rail). Below 600 dp bottom navigation; 600–840 dp rail; from 840 dp rail, file list beside the
    editor and the inspector.
  - Suite icon set only (stroke 1.6, 24 grid); no Apple icons. Touch targets at least 48 dp; list rows 56 dp,
    spreadsheet rows 44 dp.
- **Communication apps on Android (EML42, COM42, CAL42, NOT42, Contacts) — added 2026-12-20, local, not released.**
  Source set `android/app/src/comm` (`CommGate.kt` routes, one `Scaffold` with a snackbar for messages tagged
  `comm-toast`). Same kit as the editors, each screen in its app's accent (EML, COM, CAL, NOT; Contacts uses COM's):
  - Navigation: a standalone app opens straight into its screen; EML42 and COM42 add Contacts, and the combined preview
    adds all five plus Files, in a modal drawer opened by the app bar's menu button (`comm-menu`, items
    `comm-nav-*`). No bottom navigation in these apps.
  - Lists: `KitAppBar` with search and More; rows 56–72 dp with avatar/initial, bold when unread; filter chips (mail
    All/Unread/Flagged, note tags) below the bar. A `KitFab` for the main new item (message, meeting, event, note,
    contact) with `KitFabClearance` under the list.
  - Sheets (`KitSheet`, primary button below the scrolling content): account setup, mailboxes, event editor, calendars,
    subscribe, quick add, walls, trash, contact, new/join meeting, report, terms, call participants. Choices use
    `KitChoices` chips; switches `KitOption` rows. Destructive rows red and confirmed in a dialog.
  - Reading mail: header block, a `KitBanner` for blocked remote content, the body in a WebView, `KitActionBar` with
    Reply / Reply All / Forward / Archive / Delete. Compose is a full screen with the send arrow in the accent.
  - Calendar: `KitTabs` Day / Week / Month; month cells with up to three event chips in the calendar's colour and the
    selected day's list below; the time grid draws lanes from the engine's day layout, all-day row on top, a now line.
  - Chats: bubbles (own messages in the accent's soft container, right; others left with the sender), reply preview,
    reactions under the bubble, delivery marks; long press opens a sheet with reactions, Reply, Copy, Report…, Block,
    Delete. Blocked people and a "hidden messages" count are shown as a line, not as bubbles. The chat's More menu has
    **Room Details**: a sheet with People (role line Host · Guest · You) and, for the host, a close (Remove from Room)
    and a red `xCircle` (Ban) on each other person and a Banned section with Unban; every action asks first in a
    dialog whose confirm button is red (Unban in the accent). **Add by Dannie ID…** is a row of the New sheet (signed
    in only): a field, Find, and the match as a row that opens the direct chat.
  - Calls: dark full screen (the relay page in a WebView, its own bars hidden), title and status at the top, a row of
    56 dp round buttons at the bottom (microphone `wave`/`xCircle`, camera `camera`/`eyeOff`, flip, participants, leave
    in red; the suite set has no microphone icon). Incoming call: notification with Answer/Decline, and a dialog with
    a busy reply while the app is open.
  - Notification icon `res/drawable/ic_stat_comm.xml` (a speech bubble, monochrome); channels for mail, calls and
    calendar alerts.

- On iPhone, section, file list and editor use successive screens in both orientations. iPad uses the system split view. The width of the slide editor itself determines whether thumbnails are beside the slide (600 pt or more) or below it. Spreadsheet rows and sheet tabs provide at least 44 pt of touch height.
- Android uses bottom navigation in compact windows and a navigation rail in wider windows. The file list and editor share a row only when the window is expanded and has enough height. At less than 600 dp of editor width the export toolbar groups formats in the **Save as** menu. Changing the window layout preserves the selected worksheet and its pending edit.
- In the browser, shrinking the window to 760 CSS pixels or less closes docked panels. Opening a panel at that width overlays it on the editor and dismisses the other panel. Returning to a wider window restores the user's docked panel settings. Touch toolbar controls and menu items are at least 44 CSS pixels high. Both slideshow modes provide touch controls for the previous slide, next slide and exit. In portrait windows up to 1024 CSS pixels wide the presenter sees the current slide above the next slide and notes.

## Desktop notifications in egui

A notification stays on screen for six seconds, or ten seconds for an error. Its timer starts with the first frame that shows it, so opening a large file leaves the full reading time.

## Independently installed editors

The launcher name, icon, file types and initial screen identify the editor the user installed. The seven mobile products use separate bundle or application IDs and independent private storage. PDF42 and SCN42 can both produce PDFs. PDF42 opens existing PDF documents, while SCN42 opens its page-capture workflow. LBL42 opens the tools for making codes and labels.

Signatures and stamps are document tools. On phones and tablets the user opens them from the current PDF and returns to the same document when finished. Launcher icons and store galleries represent the seven products. LBL42 includes product markings such as CE alongside its barcodes and label sheets.

The web build provides a separate manifest ID for each editor across all supported languages. Installing two editors creates two launcher entries. An installed editor opens on its own localized start URL. The existing shared navigation remains available when browsing the suite.
