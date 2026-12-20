# off42 web

The web editors are the reference of OFF42's cross-platform design system, which Windows, Linux and Android follow. The Mac and iPhone/iPad apps use a separate Apple design system. See [DESIGN.md](../DESIGN.md#two-design-systems--decided-2026-12-19).

A build served at `/app/` over HTTPS or localhost offers eleven separate Chrome installations. For example, open `/app/en/scans/`, choose **Install SCN42** in Chrome and open SCN42 from the installed apps. DOC42, XLS42, PPT42, IMG42, PDF42, LBL42, EML42, COM42, CAL42 and NOT42 each have their own icon and launch directly into their app. The installed app uses the language of its installation page. After the service worker has downloaded the editor, it can reopen offline. Optional fonts are cached when used.

SCN42 accepts pages from images and unencrypted PDFs. **Add files** opens the file picker. On a supported phone, **Take a photo** offers the device camera. Move or remove pages in the list, then choose **Save PDF** to download the current order. Pages stay in the tab until saved; direct access to a desktop scanner and OCR are available in the native scanner where supported.

OFF42 opens and saves files in the browser with its Rust cores compiled to WebAssembly. The round chat button opens the assistant in all seven web editors. In SCN42, it counts pages and can move a page to a numbered position. Scanner consent covers the chat, page count, list revision and busy status. Page images, file names and text stay on the device. It uses the active editor’s commands for document and spreadsheet changes, presentation slides, PDF pages, markup, forms, signatures and stamps, image adjustments and labels. In documents it can search Wikimedia Commons for an illustration and embed the image with attribution. Downloads use the existing export handlers. Actions that need a browser gesture, such as opening a local file, appear as buttons in the chat. The conversation stays in memory while that file is open. After consent, the editor sends each request, recent messages from the same chat and limited file context to its same-origin Worker. Turnstile runs in a separate verification frame. Editing files offline works once the editor has loaded.

## What it does

Each tool has a localized entry page at `/app/<language>/<tool>/`. The tool names are `documents`, `spreadsheets`, `presentations`, `pdf`, `images`, `scans`, `lbl42`, `mail`, `calls`, `calendar` and `notes`. The former `labels` and `signatures` paths open LBL42 and PDF. Older bookmarks such as `/app/#signatures` also open the corresponding editor. Each page includes the tool description, canonical URL, language alternates and navigation in its initial HTML. The drawer switches tools while preserving open files in the tab.

- **Top bar** (start screens): ☰ opens a slide-in drawer with all eleven apps, a link to the site's download
  page, About/Privacy links and the engine version (scrim, Esc, focus kept inside); the wordmark; Help opens About.
- **Start screen**, the same in every app: a left column with the app icon, name and one line about it, *New …*
  (primary; also File ▸ New in the editor; a new file is called "Untitled document.docx" and so on until renamed) and
  *Open…* (Ctrl/⌘+O, or drop a file anywhere on the page; a file opened in the wrong app goes to its own), the formats
  and the language menu (all 20 languages) at the bottom. On the right two tabs, *New* and *Recent*; the screen opens
  on *Recent* when the app has recent files, otherwise on *New*. *New* starts with the blank card, named after the New
  action with "Start with an empty file" under it, as on the Mac. Presentations follows it with one card per built-in
  theme (Classic, Midnight, Sunrise, Forest, Slate, Paper; its title slide drawn by the core), which opens a new deck in
  that theme; PDF's *New document* makes a one-page A4 PDF that edits and downloads like any other; LBL42 shows its
  template chooser (below). *Recent* has a search field and the list with name, time opened and size.
  Only those three are stored, in this browser's `localStorage`; the file contents are not. Files opened in this tab
  stay in memory and reopen at once; an older entry asks for the file again with the file picker. Entries can be
  removed from the list. New files are not in the list (they have no bytes until downloaded). Images, as on the Mac,
  creates nothing: *Open…* is its primary action and it shows only the recent files under a heading, with pictures
  still in memory as thumbnails. On a phone the left column stacks above the tabs.
  Ctrl/⌘+N is not offered: browsers keep that shortcut for a new window.
- **Editor**: a title row (app logo back to the home screen, file name — renaming changes the name of downloads —,
  format badge, "On this device", "Edited"/"Saved" once something was edited, a *Download* pill), a menu bar (File,
  Edit, View, Insert, Format and the app's own menus, Help; keyboard navigable) and one rounded toolbar, then the
  content on a grey canvas. Menus and toolbar carry only what works: New, Open, Download, *Download as ▸* every export
  format (DOC42: *Save As…* instead, below), Rename, Print, Close, Undo/Redo, clipboard, zoom, full screen, and per app the items below. *Download*
  returns the file exactly as opened until it is edited, then saves the edited content in the file's format; any
  download of the edited content turns "Edited" into "Saved". Closing an editor, opening another file in its place or
  leaving the page with changes that were not downloaded asks first. Messages appear in one snackbar at the bottom
  start, above the sheet tabs in spreadsheets; a new message replaces the previous one.
- On phones up to 600 CSS pixels wide, the toolbar moves to the bottom. Tap ⋮ beside the file name to reach the editor menus.
  On touch tablets, toolbar buttons and menu commands provide at least 44 pixels of tap height. At widths up to 760 pixels,
  the sidebar and inspector open one at a time over the canvas. Widening the window restores the docked panels.
- During a slideshow on a touch screen, tap the arrows to move between slides or tap × to return to the editor.
  Presenter view on a portrait phone or tablet places the next slide and speaker notes below the current slide.

DOC42 has no *Download as ▸*/Export: **File ▸ Save As…** (⇧⌘S / Ctrl+Shift+S) asks for the name and a format — every
format DOC42 writes in the browser: DOCX, ODT, RTF, EPUB, Markdown, HTML, plain text and PDF, plus a source file's own format;
the current format is chosen, and the name's extension follows the choice. When the chosen format drops formatting the
file has, one line in the dialog says what is lost (Markdown from Word/HTML, plain text from any formatted file, HTML from
Word/ODT/RTF). The file downloads in that format and then becomes the open file (name, format badge, views and tools
follow it). PDF is the exception: DOC42 cannot edit PDF, so the dialog says the window stays with the open file; the
PDF (the document as it is now, unsaved edits included, laid out in pages by the engine) downloads as a copy named
`<name>.pdf`, and the open file keeps its name, format and unsaved state. The PDF carries the file name as its title
and prints DATE/TIME fields with the computer's local date and time. Before laying it out, the engine lists the fonts
the text needs: the font library's substitutes (`fonts/suite/pack`) and one Noto file per writing system (Arabic,
Chinese/Japanese, Korean, Hebrew, Thai, Indic…, `fonts/scripts/`) are fetched from the app's own folders only, with a
notice while they download, and kept in the browser's font cache, so the next PDF works offline. Text whose font
cannot be had (offline before it was ever fetched; emoji, for which no font is published) is printed in a fallback
font and a warning names the writing system. Pictures inserted into a Markdown or HTML file in this tab are passed to
the engine by the relative name the text uses. Print still goes through the browser's print dialog.

EPUB books open in *Continuous* only and save as EPUB. Word 97 files (`.doc`) open in Pages and Continuous but are not
written: Save (⌘/Ctrl+S) opens Save As on Word (.docx) with the line "Word 97 files are saved as .docx", and the saved
.docx becomes the open file.

DOC42's views adapt to the format and sit at the end of the status bar, just before the zoom: **Pages** (⌘/Ctrl+1,
laid out on paper), **Continuous** (⌘/Ctrl+2, the same formatted document flowing to the window's width) and **Text**
(⌘/Ctrl+3, the file's own text). Word/ODT/RTF: Pages and Continuous; Markdown/HTML: Continuous and Text; plain-text and
source files: Text only, no buttons. The View menu lists the same views; the last one chosen is remembered in this
browser for Word-like files and for Markdown/HTML. The assistant's round button stays above the status bar.

| Input | Shown as | Save As / Download as |
| --- | --- | --- |
| Markdown (`.md`, `.markdown`), HTML (`.html`, `.htm`, `.xhtml`) | Edited as the file's own text. *Continuous* (default): the formatted text drawn from the engine's blocks, as wide as the window (printing still lays out pages) — headings, paragraphs, quotes, lists with their markers, code, rules, tables as grids, links (shown, not followed), bold/italic/strikethrough/code (underline in HTML only), pictures given as `data:` URLs or picked with *Insert Image* in this tab (others show their address: a web page cannot read the file's folder, and remote pictures are not fetched). Typing, Enter, Backspace/Delete, paste, the style menu (Normal, Heading 1–3, Quote), lists, *Insert Link* (edit/remove), *Insert Image* (referred to by its file name), *Insert table*, find and Replace all are edits of the source; Undo/Redo put source text back, typing in a row is one step. *Text*: the source in the text editor (below); its edits become one Undo step when switching back or downloading. Download writes the source in its own encoding — byte for byte when unchanged | Save As: the file's own format; DOCX, ODT, RTF, EPUB, Markdown, HTML, text converted (the converted file becomes the open file), or a PDF copy. Pictures inserted in this tab are embedded in the copy; pictures the page cannot read (next to the file, remote) become their alternative text; an HTML picture the converter cannot place inside a line of text leaves the copy without pictures |
| Plain text (`.txt`, `.log`, `.text`) and source/configuration files (`.json`, `.py`, `.js`, `.ts`, `.rs`, `.swift`, `.yaml`, `.xml`, `.sh`…), also files known by name: `Makefile`, `GNUmakefile`, `Dockerfile`, `Dockerfile.*`, `.gitignore`, `.gitattributes`, `.dockerignore`, `.npmrc`, `.env`, `.env.*`, `.bashrc`, `.zshrc`, `.profile` (dropped or reopened from recent files; a browser's Open dialog may hide names without an extension) | The text editor: monospaced, line numbers, the caret line tinted, colouring by language, Return keeps (and after `{ [ (` or Python `:` deepens) the indentation, Tab/Shift-Tab and Ctrl/⌘+]/[ shift lines, Ctrl/⌘+/ toggles comments, Go to Line (Ctrl/⌘+L), View ▸ Wrap Lines (remembered in this browser), zoom changes the text size, find and Replace all, Undo/Redo kept by the editor (typing in a row and a run of Backspace/Delete are one step each; the toolbar buttons are off when there is nothing to undo or redo). The status bar shows *Line n, Column n*, language · encoding · LF/CRLF and the zoom (Text is the only view). Download keeps the encoding, byte order mark and CRLF line endings | Save As: the file's own format; DOCX, ODT, RTF, EPUB, Markdown, HTML, text converted (the converted file becomes the open file), or a PDF copy |
| DOCX, DOC (Word 97, saved as DOCX), ODT, RTF, EPUB (Continuous only) or a blank document | Pages (default): an editable page of the document's paper size drawn by the engine; Continuous: the same editor without paper, as wide as the window. Both show paragraphs with their bold/italic/underline/strike, size, font and colour runs, headings, lists, alignment and indents, links (shown, not followed); tables with editable cells and pictures. Word count in the toolbar, *Document statistics* (words, characters, paragraphs, format, size); zoom; print with the document's page size and margins. Tracked changes are shown in the text (insertions underlined, deletions struck through) and listed in the inspector's Review section; the document stays read-only until they are accepted or rejected and Track Changes is off | Save As: DOCX, ODT, RTF, EPUB, Markdown, HTML, text (another format becomes the open file; leaving out Word package parts asks first), or a PDF copy |
| XLSX, ODS, XLS (read-only), CSV, or a blank workbook | A full-width grid with column letters and row numbers, sticky headers and the selected row/column highlighted; a formula bar with the cell address (or range) and the cell's input (a formula, not its result), editable; click, shift-click, drag and arrow-key selection with the sum and count of numbers in a status chip; sheet tabs at the bottom, a sheet list and a Sheet menu; calculated, formatted values (bold, italic, underline shown); first 1000 rows × 100 columns; print of the current sheet | XLSX, ODS, CSV, displayed values of a sheet as CSV |
| PPTX, ODP, or a blank deck | Slides drawn by the PPT42 core (backgrounds, theme colours, shapes, lines, tables, pictures, rich text in the document's fonts) in a slide strip with thumbnails (drag to reorder, context menu) and on a zoomable stage. Edit in place: double-click a text box to type, with bold/italic/underline, font, size, colour, alignment and bullets; insert text boxes, shapes (basic, arrows, stars, callouts, flowchart, all presets), lines, pictures, tables (edit cells, add or delete rows/columns), signatures and stamps; move, resize, rotate, align, change stacking, fill and line colour, duplicate and delete objects; new slides with six layouts, duplicate, delete, hide and reorder slides; six themes; speaker notes. Every change is one Undo step (up to 100). Slide show: full screen, keys (arrows, Space, PgUp/PgDn, Home/End, number + Enter, B/W blank screen, Esc), click/right-click, presenter view with the next slide, notes and a timer. Print of every slide | PPTX, ODP, PDF (a copy laid out by the engine, selectable text; the deck stays open) |
| PDF (also password-protected) | Every page in one scrolling column rendered by a bundled PDFium worker from the edited file, with zoom (fit width, fit page, steps), go to page, thumbnails (drag to reorder, context menu) and search with highlighted hits; text selection and copy. Markup through the pdf42 core: highlight, underline, strikeout, pen, line, arrow, rectangle, ellipse, text box, note and white-out with colour and width, moved by dragging (annotations added in the session also resize) and restyled in the inspector. **Sign**: a generated handwritten signature or a stamp from the shared marks dialog placed as an image stamp you move and resize; *Sign with certificate…* adds a PAdES signature from a .p12/.pfx file. Forms filled on the page; text edited in place in its own font (or Noto Sans when that font lacks the characters). Pages: rotate, delete, insert blank, insert pages from a PDF, crop, move, page labels, extract a range, combine files; watermark, header/footer and page numbers; bookmarks, attachments and metadata; compress; redact an area (asks first; the page becomes an image); download a password-protected copy. Every edit is one Undo step | PDF |
| PNG, JPEG, BMP, WebP, GIF (first frame) | The image on a canvas with zoom (fit, steps, Ctrl/⌘+wheel, pinch, double-click), panning (Hand tool, Space-drag, middle button) and a checkerboard behind transparency. Tools: crop frame with handles, aspect presets (free, original, 1:1, 4:3, 3:2, 16:9) and numeric X/Y/W/H; resize dialog (pixels or percent, keep proportions, Lanczos/bicubic/bilinear/nearest); Adjust colour inspector (brightness, contrast, saturation, exposure, gamma, temperature, shadows, highlights, sharpness) with a live preview, Reset and Apply; pen, highlighter, line, arrow, rectangle, ellipse, text and eraser with colour and width; signature or stamp from the shared marks dialog, placed with a movable, resizable, rotatable frame; rotate and flip. Every operation is one Undo step (the history keeps 4–64 steps depending on image size, about 640 MB). Image ▸ Add images… or dropping files opens several pictures in a filmstrip, each with its own history (← / → switch) | PNG, JPEG with a quality choice, BMP, lossless WebP, GIF; Download writes the current picture in its own format |

The magnifying glass in each editor finds commands from its current menus. Type part of a command or its menu name, then press Enter. Arrow keys move through the matches and Escape returns to the editor. The shortcut is Alt+Q on Windows and Linux, and Shift+Command+K on Mac.

### Mail, calls, calendar and notes (added 2026-12-20)

EML42, COM42, CAL42 and NOT42 have no files to open like the editors; each opens straight into its window (bar with
the app logo, code, title and search; a side column with the primary action, navigation and where the data is kept;
the content). Their data is kept in this browser's IndexedDB (`off42-comm`); if the browser refuses storage, the side
column says that it is lost when the tab closes. Their logic is the shared core through the engine worker: `mail*`
(MIME parse, search, reply/forward, .eml build, mbox), `cal*` (calendars, RRULE, layout, ICS, Undo), `notes*` (walls,
Markdown, tasks, archives), `contacts*` (vCard/CSV, merge) and `calls*` (Dannie ID, relay requests, safety).

- **EML42** opens `.eml` files and `.mbox` mailboxes (Open, or drop them on the window) into Inbox; Flagged, Drafts,
  Trash and Contacts. Reading shows plain text, or HTML in a sandboxed frame with its own policy (`default-src 'none'`)
  after scripts, forms, frames and every remote picture, style and font are removed ("Remote content is hidden to
  protect your privacy."); `cid:` pictures inside the message are shown. Attachments save or open in the matching
  OFF42 app. Reply, Reply all and Forward come from the core; a message is written in a sheet with address
  suggestions from Contacts and attachments, then **downloaded as .eml** (kept in Drafts) or handed to the email app as
  a `mailto:` link (text only; the files must be attached there). Search covers headers and text. A folder exports as
  `.mbox`, a message as `.eml`.
- **CAL42**: day, week and month, a month in the side column, calendars (Work, Meetings, Personal, Family by default;
  add, rename, recolour, hide, delete), events with all-day, repeat (daily/weekly/monthly/yearly; other rules from
  imported files are kept), an alert and "this event only / all events" for a repeating event. Drag an event to move
  it (15-minute steps). Quick add reads phrases like "Lunch tomorrow at 1pm". Undo/Redo (⌘/Ctrl+Z, ⇧⌘Z/Ctrl+Y), search,
  `.ics` import (also by drop) and export of one calendar or all. Reminders appear while the page is open — as system
  notifications after **Allow reminders**, otherwise in the page.
- **NOT42**: walls of cards (notes, checklists, links, files), groups, connections, arrange and zoom; drag and resize
  cards; a list view, tags and search; the open note as Markdown with its tasks, colour, pin, links back to it and
  move to another wall; trash with restore. Imports Markdown, text, Evernote `.enex` and NOT42 `.zip`; exports a note
  as Markdown, text or HTML and a wall or everything as a `.zip` archive the Mac and desktop apps open.
- **Contacts** (in EML42 and COM42): add, edit, delete, import vCard or CSV, export vCard 4.0 or Google CSV, merge
  duplicates. Contacts are never uploaded.
- **COM42**: sign in with Dannie ID (`login.dannie.cc`, OpenID Connect authorization code with PKCE; the page never
  shows a password field). Chats (rooms by name or invitation link, direct chats with people from a room or Contacts,
  **Add by Dannie ID…** for an exact `DN-` ID, local **Saved Messages** that never go to the relay),
  messages and files up to 8 MiB through the COM42 relay, read receipts, reply, delete own messages, presence, export
  and import of a chat (JSON, HTML, text) and a scheduled call as `.ics`. A voice or video call opens the relay's call
  page in a new tab (in a direct chat the other person is rung); an incoming call shows Answer / Decline. Before the
  first message, file, call or room the COM42 Terms of Use (version 2026-12-20) must be accepted. **Report…** opens the
  email app with a report to info@dnn.cc (reason, details, "Also block"); blocked people's messages are hidden and
  their calls declined; **Blocked people** lists them with Unblock. The account menu has **Account & contacts** and
  **Delete account…** (both on login.dannie.cc) and Sign out; sign-in registers the name in the relay's directory
  and sign-out removes it. Without Dannie ID, **Join by link as a guest** takes part in that one room under a name.
  Every relay request carries `Authorization: Bearer` with the access token, or for a guest the room's token (12 h, one
  room, renewed before expiry; a refused credential is renewed and the request repeated once). The call page gets the
  room token and the room's host key in its URL fragment (`#hk=…&rt=…`), never the access token. **Room details…**
  lists members; the host (the creator, whose random host key stays in this browser and is never exported) can
  **Remove…**, **Ban…** and **Unban** with confirmation. A banned member sees a note and can no longer write.

### Editing

Document and spreadsheet edits use the editing layer (`rust/crates/edit42`, ARCHITECTURE.md D13). The engine applies each command to the open edit session, and the document editor updates only changed blocks from the snapshot. One user action (or one paste, one toolbar
click) is one request and one Undo step; consecutive typing at the caret is one step until the caret moves or another
command runs. Sessions keep 100 steps. The assistant sends edits through the same JSON commands.

- **Documents**: typing, Enter (a new paragraph; after a heading it is normal text; in an empty list item it ends the
  list), Backspace/Delete (characters, words with Alt/Ctrl, joining paragraphs; at the start of a heading or list item
  it first makes the paragraph normal text), typing over a selection, paste of plain text (lines become paragraphs),
  cut, input methods (the composed text is committed when composition ends). Toolbar: Undo, Redo, Print, zoom,
  paragraph style (normal text, heading 1–3), bold, italic, underline (with a caret they apply to what is typed next),
  align left/centre/right, bulleted and numbered list, word count. Edit menu: Undo, Redo, Cut, Copy, Paste (Paste
  reads the clipboard through the browser, which may ask; Ctrl/⌘+V always works), Select all. Insert: today's date,
  lists. Format: the styles, bold/italic/underline, the four alignments (justify too), lists. Shortcuts: Ctrl/⌘+Z,
  Ctrl+Y or ⇧⌘Z, Ctrl/⌘+B/I/U.
  Also: strikethrough; font size (toolbar list, inspector, ⇧⌘. / ⇧⌘,); text colour and highlight (or none);
  Find and replace (⌘F: next/previous with highlighted matches, match case, replace, replace all); tables (Insert ▸
  Table with a size dialog; typing, Enter and Backspace inside a cell; row above/below, column left/right, delete
  row/column, merge the selected cells, split, delete table — Table menu and inspector); pictures (Insert ▸ Picture…,
  PNG/JPEG kept, other browser-readable formats converted to PNG; click to select, width in the inspector, Delete
  removes); Insert ▸ Signature… / Stamp… from the shared marks dialog at its real size; Page setup (paper size A3–A5,
  Letter, Legal or custom, orientation, margins in mm; applied to all sections); Review (show/hide marks, jump to,
  accept or reject one change or all, stop tracking). Every action is one Undo step and is kept in DOCX downloads.
- **Spreadsheets**: typing in a selected cell replaces it, F2 or a double click edits its input, Enter/Tab (with
  Shift: back) commit and move, arrows commit when typing started the edit, Escape cancels; the formula bar edits the
  active cell (Enter commits); Delete/Backspace clear the selection; Ctrl/⌘+C/X/V copy, cut and paste displayed values
  as tab-separated text. Toolbar: Undo, Redo, Print, zoom, font (families on the sheet, then the font library) and size,
  bold, italic, underline, text and fill colour, left/centre/right alignment, wrap, merge, a borders menu (all, outside,
  inside, one edge, none), currency (the interface language's currency: $, €, ₽, ¥, …), percent, fewer/more decimal
  places, number formats (automatic, number, currency, percent, scientific, date, long date, time, date and time, text,
  custom code), insert/delete rows and columns, sort A→Z and Z→A by the active column (a single cell sorts the table
  around it, keeping a text header row), filter, Insert function and Insert chart. The inspector shows the same cell
  formatting (font, size, colours, horizontal and vertical alignment, wrap, merge, borders, number format, column width
  and row height in pixels, the conditional-format rules of the selection) or, for a selected chart, its type, title and
  data range. Column and row header edges resize by dragging (all selected columns/rows at once) and fit their content
  on a double click; header context menus insert, delete, hide, show and size them. The fill handle at the corner of the
  selection AutoFills down, up, left or right: numbers, dates and "Item 1" continue their step, other values and
  formulas repeat with adjusted references. While typing a formula a hint shows the function's arguments with the
  current one highlighted, and clicking or dragging over cells inserts their reference. Insert ▸ Function (⇧F3, the fx
  button) lists 383 functions of the engine with search, category, signature and description (in the interface language
  where the macOS catalogue has a translation), one field per argument and the result computed on a private copy before
  inserting. Edit ▸ Find and replace (Ctrl/⌘+F) finds next/previous in values or formulas, with case and whole-cell
  options, replaces one or all, on the sheet or on all sheets. View: freeze at the active cell, top row or first
  column, unfreeze. Data: filter (rows whose cell in one column contains a text), clear filter. Format ▸ Conditional
  formatting: greater than, less than, equal to or text contains, with a red, yellow or green fill or bold red text.
  Charts (column, line, pie, scatter) are drawn on the sheet from the core's computed series; they are selected, dragged
  to another cell, edited in the inspector and deleted with Delete. Sheet tabs: + adds a sheet, double click renames in
  place, drag reorders, the context menu duplicates, moves and deletes; a protected sheet shows a lock and a note.
  Every command is one edit-session request and one Undo step. Shortcuts: Ctrl/⌘+Z, Ctrl+Y or ⇧⌘Z, Ctrl/⌘+B/I/U,
  Ctrl/⌘+F, F2, ⇧F3. Inserted or deleted rows and columns shift formula references (the core's structural edit).
  Commands act on the sheet shown.

Print uses the browser's print dialog: the printable content (document, current sheet, slides) is placed in
`#print-root` and print CSS hides the rest of the app.

Conversions use the cores' own encoders and their fidelity rules: a conversion that would lose content the target
format cannot carry is refused with the core's message (for example bookmarks to Markdown, or plain text from a
formatted document). Word and OpenDocument files keep opaque package parts (settings, unknown styles) that only a
same-format save can preserve; converting them to another format asks first and then drops only those parts.
doc42-core refuses digitally signed DOCX files rather than silently dropping the signature.

**Labels (LBL42)** — an editor in the same frame as the other apps (the shared start screen, menu bar, capsule
toolbar, canvas, inspector on the right). The start screen's *New* tab is one template chooser, the blank label first: *Print on* A4 sheets
or a label printer (choose the printer and the label size; Brother QL offers its DK sizes), categories (all, home,
warehouse and production) and the 15 templates drawn by the label42 core — on the whole sheet with the labels per
sheet and size, or laid out for the chosen roll label (the core picks a layout variant by the label's proportions);
templates that do not fit that label are named under the grid. There are no wizard steps: the toolbar switches the
canvas between the label itself and the whole sheet (or roll), and toggles the data table under the canvas. The
sheet view shows the real A4 sheet with filled places, problems outlined in red and skipped places hatched; its
inspector holds *Print on*, the sheet (packs with the same die-cut, *Change sheet…*) or the printer, the check and the
print buttons. The status bar counts labels, sheets, skipped and free places and lists problems. The data table
takes a paste from Excel or an opened CSV/TSV/XLSX/ODS (cells stay as written, `000742` stays `000742`), added
columns, copies (or copies from a column) and *Numbering* (prefix, start, step, digits); *Skip stickers* leaves the
first places of a started sheet empty. Columns used on the label are outlined on the canvas with their name.
The inspector edits the selected element: text (fonts loaded on demand, size, bold, alignment, letter
spacing, line height, caps, text on an arc, column chips like `{SKU}`), codes in the core's formats (QR, Data Matrix, Code 128 and others) with an optional caption, product
marks, icons from the library, pictures and shapes (line, rectangle, ellipse, polygon, star, seal, scallop, tag) with
fill (colour, linear or radial gradient, pattern), outline (colour, width, dashes, dots, double), opacity and blend,
position and size; with nothing selected it offers the template's layout variants for this sticker, palettes and
the label size and shape. Elements are moved and resized on the label canvas (arrow keys nudge), grouped, ordered,
duplicated and deleted; every change is one Undo step and typing in one field within a second is one step.
*Print…* saves a test sheet, keeps a per-browser shift (across/down in 0.5 mm steps) and saves the sheet PDF; for the
label printer it saves a printer command file (ZPL, EZPL, TSPL, SBPL or Brother raster) and a roll PDF. Download saves the
`.lbl42` file with the list, skipped places and shift. Physical printing was not tested.
Label text in scripts the label fonts lack (Chinese and Japanese, Korean, Arabic, Hebrew, Thai, Indic, Georgian,
Armenian, Ethiopic and others) is drawn with a Noto fallback the page fetches only for the scripts a label uses
(`fonts/scripts/`, 50 KB to 10.6 MB per script, cached by the browser; built by `scripts/script-fonts.py` from
google/fonts at a pinned commit and checked against `scripts/script-fonts.lock.json`). Offline before a script's file
was ever fetched, those letters are reported as missing on the label.

**Signatures & stamps** live in the editors (PDF ▸ Sign, and Insert in documents, slides and images): six generated
handwritten signature variants at a time (form, pen, ink; new variants on request) and a stamp editor with a live
preview, kept in *My marks*. Randomness comes from Web Crypto; the date in date stamps comes from the browser.

**Loading** — the browser loads the interface language and the engine in parallel. The home screen accepts a file as soon
as the interface appears. The progress indicator shows the engine download while a Web Worker compiles it.
If the engine cannot load, choose *Reload* to retry with the file already selected.

### Limitations

- Mail has no mail server connection (no IMAP, POP or SMTP; a web page cannot open those connections): messages come
  from files and go out as `.eml` downloads or through the email app (`mailto:` carries no attachments). Remote
  content in messages is never loaded. S/MIME, PGP and threads are not shown.
- Calendar has no subscriptions by URL: under the page's policy (`connect-src 'self'`) it cannot fetch other sites, so
  a feed is downloaded and imported as `.ics`. Reminders work only while the page is open. Time zones follow the browser.
- Notes and Calendar keep no history between sessions besides their content; NOT42 has no Undo for card edits.
- COM42 on the web: calls run on the relay's call page in a new tab, not inside OFF42. Finding a person needs their exact
  Dannie ID (no search by name, email or phone). Reactions, editing sent messages and the waiting room are not in the
  web app. The relay gives only the time of day of a message: one received later is dated when it arrives. New messages arrive by polling every 4 s while the
  page is visible; there are no push notifications when it is closed. Sign-in needs the redirect address
  `https://off42.cc/app/en/calls/` registered for the `off42` client and the site's per-page CSP (below).
- Presentations: no transitions, animations, media, comments, object groups, chart editing, slide masters, outline or sorter views, copy/paste of objects, Find/Replace or notes pages. Rows and columns of tables imported from a file cannot be added or deleted (their cells can be edited); text boxes whose formatting the file cannot keep after an edit open read-only. *Download as ▸ PDF* is laid out by the engine, one page per visible slide; only when the engine cannot write it does the download fall back to one JPEG picture per slide drawn by the browser. Slide PDFs are not given the font library's or the Noto script fonts the way documents are. Older XLS workbooks open for viewing.
- PDF: certificate signing reads a .p12/.pfx file in the browser (RSA or ECDSA keys) and writes an `adbe.pkcs7.detached`
  signature without a trusted timestamp or long-term validation data; smart cards, the operating system's certificate
  store and timestamp servers (no CORS) are out of reach of a web page. A signed PDF opens read-only so its signatures
  stay valid. Annotations already in the file can be moved, restyled and deleted but not resized; an arrow is saved as an
  ink line. In-place text editing changes one text object at a time and refuses text inside form XObjects. Redaction turns
  the page into an image and removes the file's accessibility tags (they can hold the hidden words); it works in files
  with bookmarks, forms and fonts shared between pages, and is refused when the page's content is also drawn on another
  page or when the page has annotations. Any save that adds annotation appearances embeds the core's Noto Sans font in full (about
  2 MB), the same as the desktop PDF42.
- The image editor opens and exports PNG, JPEG, BMP, still WebP and single-frame GIF; animated images, TIFF/HEIC/RAW, metadata panels, Live Text, selections (lasso, Instant Alpha) and editable markup objects require the native app. Markup, text and signatures are drawn into the pixels when a gesture or placement is finished (one Undo step each), not kept as movable objects until saving as IMG42 does. Text uses the browser's system font. WebP is written lossless, so the quality choice applies to JPEG only.
- Documents: one continuous page — no page breaks, headers/footers or footnotes are drawn (they are kept). Pictures,
  signatures and stamps are blocks between paragraphs, not inline or floating, and are not moved by dragging. Review
  is accept/reject only: there are no comments, and edits are not recorded as tracked changes (a document with
  Track Changes on is read-only until it is turned off). There is no cell shading, borders or column widths. Headings are saved as outline levels (Word's navigation
  pane and tables of contents see them; a new DOCX has no heading styles, so Word may show them in the body style while
  ODT, RTF, HTML and Markdown show them as headings). Markdown cannot hold alignment and refuses it with the core's
  message. Rich clipboard content is pasted as plain text.
- Spreadsheets: borders are thin lines only; the filter is one "contains" condition on one column (no value
  checklist); conditional formats are value and text rules (no colour scales, data bars or duplicate rules); no hidden
  sheets, solver, pivot tables or chart styling. Protection is shown, not edited. ODS export refuses workbooks with
  charts, conditional formats, validation or date/scientific number formats in use (the engine reports this instead of
  dropping them). XLSX and ODS files written by other programs keep their original package in the core, which cannot
  take structural edits (fill, charts, filters, conditional formats, sorting); the editor then asks to convert the file
  for full editing, after which it saves from the workbook model and parts the model does not represent (macros,
  pictures, unsupported formatting) are not written again. Files saved by off42 reopen fully editable. *Download as ▸ PDF* is a copy
  laid out by the engine as XLS42 prints it (every sheet, page setup, print area, charts), unsaved edits included. Function descriptions come from the macOS catalogue (English, plus
  translations where they exist); LAMBDA is not listed because it works only through defined names. Currency formats use a symbol before or after the
  number (`"€"#,##0.00`, `#,##0.00 "₽"`); bracketed locale codes (`[$€-407]`) are shown unformatted.
- Documents, spreadsheets and presentations are written to PDF by the engine; the DOC42 Pages view and Print are
  still drawn by the browser, and the PDF viewer uses a separate bundled PDFium module.
- Stamps use only the bundled Noto Sans font (Latin, Cyrillic, Greek); stamp templates for Chinese, Japanese,
  Korean, Arabic or Hebrew text need fonts that a browser does not expose to WebAssembly.
- Large spreadsheets show their first 1000 rows and 100 columns. Conversion and printing use the complete sheet.
  Print divides populated regions into page-sized bands with their original row and column headings.
  When the grid has focus, Tab and Shift+Tab move to the surrounding controls. While editing a cell, Tab commits the value and moves to the adjacent cell.
- Messages from the engine (conversion refusals, parse errors) are in English. Stamp template names exist in English,
  Russian and Turkish only, stamp categories and field names in English only; product mark names and descriptions
  exist in 11 languages (other languages show English).
- The engine is one wasm file of 13.2 MB (5.4 MB with gzip -9, 5.2 MB with zstd -3, 4.2 MB with brotli -11; measured with the editing layer of stage 2). The
  site-wide `Cache-Control: no-transform` is replaced for hashed files under `/app/assets/*` in `public/_headers` in the site repository, so Cloudflare may
  compress it (its compression list includes `application/wasm`); whether it does can only be checked after
  deployment, by requesting the wasm file with `Accept-Encoding: br, gzip` and looking at `Content-Encoding`.
  Cloudflare's static assets have no documented support for serving precompressed `.br`/`.gz` copies, so none are
  shipped.

## Languages

The interface uses the 20 languages of off42.cc: `src/locales/<code>.json` are flat catalogs with the same keys
as `en.json` (English is the fallback for a missing key; `{name}` placeholders are filled in by `t()` in
`src/i18n.ts`). The localized tool path sets the language. At the generic entry the app uses the browser preference and falls back to English. The language menu opens the same tool in the selected language. Arabic uses right-to-left layout. The entry description is already in the initial HTML while the engine downloads in parallel. The language is passed to the engine where the cores have translations: `productMarks(lang)`
(label42 mark copy) and `stampTemplates(lang)` (marks42 template titles). Signature forms, pens and inks are
translated in the catalogs (keys `sig.form.<n>`, `sig.pen.<n>`, `ink.<name>`).

## Layout

- `rust/crates/off42-wasm` — the bytes-in/bytes-out API (plain Rust, tested natively with `cargo test`) and its
  wasm-bindgen exports (`src/bindings.rs`, compiled only for `wasm32`). The mail, calendar, notes, contacts and
  calls exports (`mail*`, `cal*`, `notes*`, `contacts*`, `calls*`) are documented in
  [rust/crates/off42-wasm/README.md](../rust/crates/off42-wasm/README.md).
- `web/src` — the page (`index.html`, `src/main.ts`, `src/style.css`, SVG line icons and app logos in
  `src/icons.ts`; system fonts only, no font downloads), the engine
  worker (`src/engine.worker.ts`) and its async wrapper (`src/engine.ts`: every export becomes
  `call(name, ...args)`; after a wasm trap the worker is replaced, and open edit sessions are lost with it: the page
  reports that the file must be opened again); `src/wasm` is generated and not committed.
- `web/test/smoke.mjs` — Node loads the wasm package and exercises every export on fixtures.
- `web/test/offline.mjs` — checks that the production build is self-contained (CSP, no remote URLs).
- `web/test/text-files.mjs` — Node, no browser: DOC42 text files through the wasm package and the page's pure helpers
  (`src/apps/text-model.ts`): routing by extension and by name (Makefile, Dockerfile, dot files), byte-exact saving, trailing
  spaces typed at the end of a paragraph, blocks cut into runs, markup commands, source-snapshot Undo/Redo
  with typing runs, the Text view diff, conversion (pictures embedded or replaced by alt text), the text editor's Undo history, text encodings and line endings, the editor's Return/Tab/Shift-Tab/comment
  helpers, token colouring, line/column and find.
- `web/test/text-files-ui.mjs` — Playwright scenario for the same files in the browser (formatted typing and Undo/Redo,
  toolbar formatting, Insert Link, the Text view, the view buttons per format (Markdown, HTML, DOCX, Python, `.txt`,
  Rust) next to the zoom with ⌘/Ctrl+1/2/3 and the View menu, the assistant button clear of the status bar, Save As
  (format list, loss lines, Markdown → Word becoming the open file, cp1251 Markdown → Word), HTML underline, a Python
  file with BOM/CRLF edited by keys, Go to Line, Wrap Lines, find and Replace all in a `.txt`); standalone:
  `node test/text-files-ui.mjs`.
- `web/test/comm-ui.mjs` — run from `ui.mjs` (steps `EML42:`, `CAL42:`, `NOT42:`, `COM42:`, areas `eml`, `cal`, `not`,
  `com` in `test/levels.mjs`): mail files with remote content and scripts blocked, attachments, reply all as `.eml`,
  search, contacts/vCard, Trash and reload; a weekly event with an alert, Undo/Redo, month, `.ics` export/import,
  reload; notes with tasks and tags, drag, list, search, wall archive, reload, trash/restore; COM42 against a fake
  relay and a fake Dannie ID inside Playwright (no request reaches com.off42.cc or login.dannie.cc; the relay's paths
  come from the core's request builders): PKCE sign-in and the return to the starting language, terms gate, room,
  directory sync, Saved Messages kept local, an expired token renewed and the request repeated, Add by Dannie ID,
  message and file with the bearer token and the sender taken from the credential, the call page with `#hk=`/`#rt=`,
  a guest in a second browser with a room token only (account endpoints answer 401 `account_required`), Room
  details with Ban/Unban confirmed and the banned guest shut out, unlink on sign-out, a message from someone else, the call page, an incoming call declined,
  Report… as a `mailto:` to info@dnn.cc with Also block, automatic decline of a blocked caller, Unblock, Account &
  contacts (`kc_action=dncc-passport`), the mail page unable to reach the relay, Sign out.
- `web/test/ui.mjs` — headless Chromium (Playwright) drives the built page served at `/app/` with the hosting headers in
  `test/fixtures/hosting-headers` by default (`test/serve.mjs`, so the site's Content-Security-Policy applies as on off42.cc): the
  loading screen and the worker; the start screen in every app (left column with New…/Open… and the language menu, the New and Recent tabs and which one
opens, the Images exception, picture thumbnails, a new PDF that edits, downloads and reopens, the six theme cards and a deck opened in a theme, light/dark and phone layout); the drawer (focus
  trap, Esc, scrim, switching apps); About and the language menu (20 languages, current one checked, keyboard);
  each editor through its menu bar, toolbar and keyboard — creating and editing a blank document (typing, Enter,
  Backspace, heading 1 from the style menu, bold with Ctrl/⌘+B, a bulleted list from the toolbar, Undo/Redo from the
  toolbar, keyboard and Edit menu, Edited/Saved, the DOCX download reopened and checked for text, heading, bold and
  list, HTML with the package-parts question, the close question for changes that were not downloaded) and a blank
  workbook (values and a SUM formula typed with Enter, the formula bar, a row inserted above the summed range moving
  and widening the formula, Tab, Undo/Redo, F2, Delete, the formula bar editing a cell, bold, currency format, the
  XLSX download reopened and checked for values, formula, format and bold, values CSV); documents (original download, no Download as/Export, *Save As* DOCX, ODT,
  RTF, Markdown and HTML with their bytes, each conversion becoming the open file, the view buttons and assistant button, statistics, rename, print content and print CSS, zoom, menu keyboard
  navigation, DOCX → ODT package-parts confirmation; `test/documents-ui.mjs` on `test/fixtures/review.docx`: review
  list, accept/reject one and all with Undo/Redo, find and replace, size/colour/highlight/strike, cell typing and table
  structure, a new table, a picture and a signature, page setup, then the DOCX download reopened and checked), recent files (search, reopening from memory, re-prompt after
  a reload, removal), spreadsheets (formula bar, header highlight, range sum, XLSX/ODS/CSV, values CSV, a two-sheet
  workbook `test/fixtures/sheets.xlsx` with tabs, sheet list and Sheet menu, print; AutoFill by the fill handle with
  Undo/Redo, Insert function with its live result, the formula hint and point-to-reference, text/fill colour, centring,
  borders, merge and wrap with Undo/Redo, scientific and date formats, column width by value, row height by dragging,
  frozen top row, find and replace all, filter and clear, a conditional rule, a column chart and its title, adding and
  renaming a sheet with Undo/Redo, then XLSX and ODS downloads reopened and checked for all of it), routing of a file to its app,
  presentations (rendered slide text with fonts and pixels, slide strip and keys, slide show and presenter view,
  in-place typing, Format ▸ Bold, inserted text boxes, notes, seven Undo and Redo steps, a layout slide typed into its
  prompt, the PDF with one picture per slide and its pixels checked, PPTX/ODP downloads reopened with text, notes and
  picture, print of every slide) and PDF (`test/fixtures/sample.pdf` and the five-page `multi-page.pdf`: page column, thumbnails, go to
  page, zoom, search hits, inspector; highlight, rectangle and pen with Undo/Redo; PDF ▸ Sign and Stamp with the
  signature moved; a form value; download and reopen with every annotation and the value; thumbnail menu rotation
  with Undo/Redo, drag reorder, Insert pages from PDF, watermark and page numbers; redaction on the five-page file with bookmarks and a form and on a
  file with a shared font, refused where two pages draw one content stream, cancelled and then confirmed, with the text
  gone after reopening; Protect with password, a wrong and the right password); one
  snackbar replacing the previous message; codes, label sheets, marks, signature variants and the stamp editor (through PDF ▸ Sign);
  languages (language path with the catalog held back to show that no English appears, language menu, browser default,
  RTL drawer, bar and menus, localized names from the cores), the dark theme and the phone layout (bar sizes, ⋮
  menu with the same commands, bottom toolbar, 44 px targets, no horizontal scrolling); the snackbar never overlaps
  the sheet-tab bar or the phone toolbar. It fails on any request
  outside the page's origin or any page error.
  `--dir /path/to/site/dist/app --headers /path/to/site/public/_headers` tests a site build; `--url <app URL>` tests an app served elsewhere, for
  example by `npx wrangler dev` in the site repository; `--screenshots <dir>` saves screenshots of the main screens.
  To run the phone and tablet checks with the WebKit engine, install it with `npx playwright install webkit` in `web/`
  and run `npm run test:ui -- --webkit --only 'touch workspace|touch slideshow|phone width|images on a phone'`.
- `web/scripts/package.sh` and `web/scripts/site-build.mjs` build and verify the website distribution.

To measure picker readiness and visible document content in Chromium, run `node test/performance.mjs dist` from
`web/` with a production build. The local server shares 4 Mbit/s between responses and adds 80 ms of latency per
response. For four alternating pairs of warm opens and 160 individual keystrokes per document size and build,
run `node test/performance.mjs --compare /path/to/baseline/dist dist`. Keystroke timing ends at the DOM mutation.

## Build

Tested with Rust 1.98 (stable), Node 22, wasm-bindgen 0.2.130, Vite 8.3.8, TypeScript 5.9.3 and Playwright 1.65.1.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked   # must equal the crate's wasm-bindgen version

cd web
npm ci
npm run build:wasm   # cargo rustc -p off42-wasm --profile wasm-release --target wasm32-unknown-unknown
                     #   --crate-type cdylib, then wasm-bindgen --target web --out-dir src/wasm; also copies the
                     #   label fonts and builds public/fonts/suite and public/fonts/scripts (needs Python with
                     #   fontTools and network access on the first run; downloads are cached under rust/target)
npm run build        # type-check and bundle into dist/
npm test             # Node smoke test + self-contained build check + text-file checks
npx playwright install --only-shell chromium && npm run test:ui   # headless browser test
```

`npm run test:levels` checks in levels to keep the usual run short: `npm test` first, then one browser step per area
(shell, phone, doc, xls, ppt, pdf, image, label, scan, assistant, i18n, frame — about a minute); only if one fails,
every step of the failed areas (a smoke failure that passes there is reported as flaky); if that still fails, the whole
of `test/ui.mjs`. `--level smoke|area|full`, `--areas xls,doc`, `--list` and `--build` are passed after `--`. Steps
that share the main page run after the loading step; `npm run test:ui` stays the complete check before a release, and
`test/ui.mjs --keep-going` reports every failed step instead of stopping at the first.

`npm run dev` serves the page with hot reload (without the Content Security Policy, which the dev server's
inline scripts would break); `npm run preview` serves `dist/`. Any static file server works for `dist/`; it must
serve `.wasm` as `application/wasm`.

The `wasm-release` Cargo profile (in `rust/Cargo.toml`) optimises for size (`opt-level = "z"`, LTO, one codegen
unit, `panic = "abort"`, stripped symbols); native profiles are unchanged. Against the previous `opt-level = "s"`
without stripping, the engine went from 16,008,161 to 12,885,801 bytes (gzip -9: 6,056,802 → 5,275,968; brotli
-11: 4,534,208 → 4,120,992). `wasm-opt -Oz` (binaryen 132) shrinks it further to 12,262,426 bytes but makes the
compressed file slightly larger (gzip -9 5,299,407, brotli -11 4,159,525) and adds over a minute to the build, so
the build does not run it.
The cdylib crate type is requested on the command line only, so native workspace builds of `off42-wasm` stay a
plain library.

## Website distribution

From this office checkout, build the browser editor and its matching assistant interface with

```sh
npm --prefix web ci
npm --prefix web run package
npm --prefix web run check:package
npm --prefix web run test:ui -- --dir release/app
```

The artifact `web/release/` contains the static app, localized tool names, the server prompt, document and spreadsheet tool definitions, and the schema validator. `BUILD.txt` identifies the inputs by SHA-256 and records the size and SHA-256 of every output. The Web workflow exercises the same package and uploads it as `off42-web`.

In the separate `off42-site` checkout, run `npm run editor:import -- /absolute/path/to/web/release`, then `npm run build && npm run check && npm run test:assistant`. Commit the imported version to update the site's pinned editor. These commands run locally. The product and site can ship on independent schedules.

The bundle uses shared assets under `/app/assets/`. The Worker handles video ranges and `/api/assistant`. Localized tool pages are served
as static assets, whose MIME type follows the file extension (`.wasm` → `application/wasm`, checked with
`wrangler dev` 4.166 and the browser test). Responses carry the site-wide headers from `public/_headers` in the site repository;
its Content-Security-Policy allows `'wasm-unsafe-eval'` and `blob:` images for the app, and the page's own
`<meta>` policy (scripts, styles, wasm and fetches from its own origin only) applies on top of it. The engine
worker is a same-origin script, allowed by `script-src 'self'`. Editor pages revalidate on every visit and carry `no-transform` to prevent edge script injection. Content-hashed
files under `/app/assets/` can be compressed and cached for a year.

**COM42 is the one page that connects elsewhere.** `scripts/tool-pages.mjs` (`networkOrigins`) gives only
`/app/<lang>/calls/` a meta policy with `connect-src 'self' https://com.off42.cc https://login.dannie.cc` and marks
its `<html>` with `data-network="com42"`; every other page, `/app/` itself and the bundle keep `connect-src 'self'`.
Because a meta policy cannot widen the site's header policy, the site's `public/_headers` needs the matching per-path
rule (as in `test/fixtures/hosting-headers`):

```
/app/:lang/calls/*
  ! Content-Security-Policy
  Content-Security-Policy: default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' https://com.off42.cc https://login.dannie.cc; object-src 'none'; base-uri 'self'; frame-ancestors 'none'; form-action 'self'
```

All apps share one bundle and switch in place, so moving between COM42 and another app crosses the policy boundary
with a full page load (`crossesPolicy` in `shell/app.ts`; a session flag stops a reload loop when an offline copy of
the wrong page is served). The bundle holds no remote address: the relay and Dannie ID come from `com42-core`
(`callsInviteLink`, `callsOidcEndpoints`). In a production build COM42 refuses to connect from any page without the
marker and says so. `test/offline.mjs` checks all 260 pages (meta policy, marker, the hosting rule per path) and that
the two origins equal the core's. Owner steps outside this repository: register `https://off42.cc/app/en/calls/` (and
`http://127.0.0.1:*/app/en/calls/` for local runs if wanted) as a redirect URI and `https://off42.cc` as a Web Origin
of the `off42` client in the `projects` realm; the relay already allows `https://off42.cc` (CORS with
`Authorization`).

## Core crates on wasm32-unknown-unknown

All core crates build for `wasm32-unknown-unknown` (CI checks this): `suite42-core`, `suite42-pdf-text`,
`doc42-core`, `xls42-core`, `ppt42-core`, `pdf42-core`, `img42-core`, `scn42-core`, `label42`, `marks42`.
Changes made for it, all limited to `cfg(target_arch = "wasm32")` dependencies:

- `pdf42-core`, `suite42-pdf-text`: `getrandom` with the `wasm_js` backend (Web Crypto).
- `xls42-core`: `chrono` `wasmbind`, `time` `wasm-bindgen` and `rust_xlsxwriter` `wasm`, so clock reads (formula
  `NOW()`/`TODAY()`, workbook timestamps, ZIP entry dates) go to JavaScript instead of panicking.
- `xls42-core`: `Workbook::from_csv_bytes` (CSV from memory; `open_csv` now reads the file and calls it).

Compiling is not the same as working: code paths that read `std::time::SystemTime`, the file system or threads
panic or fail at run time in the browser. The exported API avoids them (for example the host passes seeds and
dates), and the smoke tests run every export inside wasm. Known paths that would still fail if exposed later:
`marks42::seal::today` and `SeededRandom::fresh_seed`, `doc42-core` revision timestamps (`now_iso8601`),
file-path APIs (`open`, `save_as`, attachments) and `tempfile` users in `img42-core`, `scn42-core` and
`suite42-core`.
