//! WebAssembly bindings and browser-owned handles over the shared Rust editor.
#[cfg(target_arch = "wasm32")]
pub mod bindings;
pub use suite42_app::office::*;
use serde_json::json;
pub mod media;
// One module per web app (see each module's header).
pub mod document;
// Engine calls shared with the mobile editors: cell formats, page content, blank files, searchable scans.
pub mod engine;
pub mod image;
pub mod pdf;
pub mod presentation;
// Image provenance (AI generation, Content Credentials) for the Images editor's status bar and Info panel.
pub mod provenance;
pub mod spreadsheet;
// Mail, calendar, notes, contacts and calls (README.md): JSON in/out over the portable cores, no sockets.
pub mod calendar;
pub mod calls;
pub mod calls_safety;
mod comm;
pub mod contacts;
pub mod mail;
pub mod notes;

// MARK: - Edit sessions (edit42)
//
// An edit session holds one open document or workbook and its Undo history in the engine. The host keeps the
// numeric handle, sends commands as JSON (edit42 defines them; one request is one Undo step) and asks for a
// snapshot to draw. Sessions live until `edit_close`; the browser keeps one per open editor.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

struct Sessions {
    next: u32,
    open: HashMap<u32, edit42::Session>,
}

fn sessions() -> std::sync::MutexGuard<'static, Sessions> {
    static SESSIONS: OnceLock<Mutex<Sessions>> = OnceLock::new();
    SESSIONS
        .get_or_init(|| Mutex::new(Sessions { next: 1, open: HashMap::new() }))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn keep(session: edit42::Session) -> Result<u32> {
    let mut all = sessions();
    if all.open.len() >= 64 {
        return Err("Too many open files: close one first".into());
    }
    let id = all.next;
    all.next = all.next.checked_add(1).ok_or("Too many sessions")?;
    all.open.insert(id, session);
    Ok(id)
}

fn with_session<T>(id: u32, f: impl FnOnce(&mut edit42::Session) -> Result<T>) -> Result<T> {
    let mut all = sessions();
    let session = all.open.get_mut(&id).ok_or("This file is no longer open in the engine; open it again.")?;
    f(session)
}

/// A new blank document (`"document"`) or workbook (`"spreadsheet"`); returns the session handle.
pub fn edit_new(kind: &str) -> Result<u32> {
    keep(edit42::Session::blank(kind)?)
}

/// Opens a document (docx, odt, rtf, md, html, txt) or workbook (xlsx, ods, xls, csv) for editing.
pub fn edit_open(bytes: &[u8], format: &str) -> Result<u32> {
    keep(edit42::Session::open(bytes, format)?)
}

/// Applies a command or an array of commands (JSON) as one Undo step; returns the results as JSON.
pub fn edit_apply(id: u32, request: &str) -> Result<String> {
    with_session(id, |s| s.apply(request))
}

/// Undo; returns `{changed, canUndo, canRedo, dirty}`.
pub fn edit_undo(id: u32) -> Result<String> {
    with_session(id, |s| Ok(changed(s.undo(), s)))
}

/// Redo; returns `{changed, canUndo, canRedo, dirty}`.
pub fn edit_redo(id: u32) -> Result<String> {
    with_session(id, |s| Ok(changed(s.redo(), s)))
}

fn changed(changed: bool, s: &edit42::Session) -> String {
    json!({ "changed": changed, "canUndo": s.can_undo(), "canRedo": s.can_redo(), "dirty": s.is_dirty() }).to_string()
}

/// What to draw, as JSON (edit42 snapshot); `options` as JSON, for workbooks `{sheet, maxRows, maxCols}`.
pub fn edit_snapshot(id: u32, options: &str) -> Result<String> {
    with_session(id, |s| s.snapshot(options))
}

/// The edited content in a format (same formats and fidelity rules as the conversions above).
pub fn edit_save(id: u32, format: &str, drop_package_parts: bool) -> Result<Vec<u8>> {
    with_session(id, |s| s.save(format, drop_package_parts))
}

/// Marks the current state as saved (after the host delivered a download).
pub fn edit_mark_saved(id: u32) -> Result<()> {
    with_session(id, |s| {
        s.mark_saved();
        Ok(())
    })
}

/// The bytes of an image block of a document session.
pub fn edit_image(id: u32, image: u64) -> Result<Vec<u8>> {
    with_session(id, |s| match s {
        edit42::Session::Document(d) => d.image(image).map(|(_, data)| data),
        _ => Err("Not a document".into()),
    })
}

/// The edited document of a session as a paginated PDF, laid out as DOC42 prints it (see `document_pdf`);
/// `title` goes into the PDF's metadata. The session is not marked saved.
pub fn edit_pdf(id: u32, title: &str) -> Result<Vec<u8>> {
    with_session(id, |s| match s {
        edit42::Session::Document(d) => {
            d.document().pdf(&doc42_core::rich::PdfOptions::titled(title)).map_err(|e| e.to_string())
        }
        _ => Err("Not a document".into()),
    })
}

// MARK: - Print fonts and pictures

/// Pictures that Markdown and HTML documents use by relative path, supplied by the page before printing.
fn pdf_resources() -> std::sync::MutexGuard<'static, HashMap<String, Vec<u8>>> {
    static RESOURCES: OnceLock<Mutex<HashMap<String, Vec<u8>>>> = OnceLock::new();
    RESOURCES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Adds a picture a Markdown or HTML document refers to by relative path (`images/a.png`) for the next PDFs.
pub fn add_pdf_resource(path: &str, bytes: Vec<u8>) {
    pdf_resources().insert(path.to_owned(), bytes);
}

/// Forgets the pictures added with [`add_pdf_resource`].
pub fn clear_pdf_resources() {
    pdf_resources().clear();
}

/// A document as a paginated PDF with options JSON (`title`, `author`, `fileName`, `date` "YYYY-MM-DD", `time`
/// "HH:MM") and the pictures added with [`add_pdf_resource`].
pub fn document_pdf_with_options(bytes: &[u8], from: &str, options: &str) -> Result<Vec<u8>> {
    let resources = pdf_resources().clone();
    document_pdf_with(bytes, from, options, &resources)
}

/// The edited document of a session as a paginated PDF with options JSON (see [`document_pdf_with_options`]); for
/// a spreadsheet session, the workbook as XLS42 prints it with the options of [`spreadsheet_pdf`].
pub fn edit_pdf_with(id: u32, options: &str) -> Result<Vec<u8>> {
    let is_sheet = with_session(id, |s| Ok(matches!(s, edit42::Session::Spreadsheet(_))))?;
    if is_sheet {
        return with_session(id, |s| match s {
            edit42::Session::Spreadsheet(sheet) => suite42_app::print_pdf::workbook_pdf(sheet.workbook_mut(), options),
            _ => Err("Not a spreadsheet".into()),
        });
    }
    let options = pdf_options(options)?;
    with_session(id, |s| match s {
        edit42::Session::Document(d) => d.document().pdf(&options).map_err(|e| e.to_string()),
        _ => Err("Not a document".into()),
    })
}

/// A workbook (xlsx, ods, xls, csv) as the PDF XLS42 prints: page setup, print area, repeated titles, fit-to-page
/// scaling, headers/footers, then one page per chart. `options` is JSON, empty for the defaults:
/// `{"allSheets": false, "sheet": 0 | "Name", "charts": true}` (`sheet`: one sheet by 0-based position or name, with
/// its charts).
pub fn spreadsheet_pdf(bytes: &[u8], from: &str, options: &str) -> Result<Vec<u8>> {
    suite42_app::print_pdf::spreadsheet_pdf(bytes, from, options)
}

/// A presentation (pptx, odp) as a PDF: `options` JSON `{"layout": "slides" | "notes" | "handouts", "handouts":
/// 1 | 2 | 3 | 4 | 6 | 9, "hidden": false}`, empty for one page per visible slide.
pub fn presentation_pdf(bytes: &[u8], from: &str, options: &str) -> Result<Vec<u8>> {
    suite42_app::print_pdf::presentation_pdf(bytes, from, options)
}

/// The fonts the edited document of a session needs to print (JSON as [`document_font_needs`]).
pub fn edit_font_needs(id: u32) -> Result<String> {
    with_session(id, |s| match s {
        edit42::Session::Document(d) => {
            serde_json::to_string(&doc42_core::rich::pdf::font_needs(d.document().state())).map_err(|e| e.to_string())
        }
        _ => Err("Not a document".into()),
    })
}

pub fn edit_fork(id: u32) -> Result<u32> {
    let copy = with_session(id, |s| Ok(s.editing_copy()))?;
    keep(copy)
}

/// Closes a session and frees its memory.
pub fn edit_close(id: u32) {
    sessions().open.remove(&id);
}

// MARK: - Text files: Markdown/HTML as their own text, plain text and source code (doc42-core)
//
// A Markdown or HTML file is edited as its source text, as on the Mac: `markup_open` keeps a doc42-core markup
// session (the formatted view as blocks, every rendered character mapped to its source range) and
// `markup_apply` turns one command into one source edit. All positions are UTF-16 code units (JavaScript
// strings). Sessions live until `markup_close`.
//
// Plain-text and source files need no session: the host holds the text and calls the stateless `source_*`
// helpers for highlighting and editing commands; `source_open`/`source_save` keep encoding, BOM and CRLF.

use doc42_core::markup::{Command as MarkupCommand, Kind as MarkupKind, Session as MarkupSession};
use doc42_core::source::{self, FileMeta, Language, TextFile};

struct MarkupFile {
    session: MarkupSession,
    meta: FileMeta,
}

struct MarkupFiles {
    next: u32,
    open: HashMap<u32, MarkupFile>,
}

fn markup_files() -> std::sync::MutexGuard<'static, MarkupFiles> {
    static FILES: OnceLock<Mutex<MarkupFiles>> = OnceLock::new();
    FILES
        .get_or_init(|| Mutex::new(MarkupFiles { next: 1, open: HashMap::new() }))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn with_markup<T>(id: u32, f: impl FnOnce(&mut MarkupFile) -> Result<T>) -> Result<T> {
    let mut all = markup_files();
    let file = all.open.get_mut(&id).ok_or("This file is no longer open in the engine; open it again.")?;
    f(file)
}

/// `markdown`/`md` or `html`/`htm` (any case, with or without a dot); also a file name.
pub fn markup_kind(kind: &str) -> Result<MarkupKind> {
    let kind = kind.trim().to_ascii_lowercase();
    let ext = kind.rsplit('.').next().unwrap_or(&kind);
    MarkupKind::from_extension(ext).ok_or_else(|| format!("Unsupported markup kind: {kind}"))
}

/// Opens a Markdown or HTML file (bytes in any supported text encoding); returns the session handle.
pub fn markup_open(bytes: &[u8], kind: &str) -> Result<u32> {
    let kind = markup_kind(kind)?;
    let file = TextFile::open_raw(bytes);
    let mut all = markup_files();
    if all.open.len() >= 64 {
        return Err("Too many open files: close one first".into());
    }
    let id = all.next;
    all.next = all.next.checked_add(1).ok_or("Too many sessions")?;
    all.open.insert(id, MarkupFile { session: MarkupSession::new(kind, &file.text), meta: file.meta });
    Ok(id)
}

/// `{kind: "markdown"|"html", encoding, bom, lineEnding}` of an open markup file.
pub fn markup_info(id: u32) -> Result<String> {
    with_markup(id, |f| {
        let mut info = serde_json::to_value(f.meta).map_err(|e| e.to_string())?;
        info["kind"] = serde_json::to_value(f.session.kind()).map_err(|e| e.to_string())?;
        Ok(info.to_string())
    })
}

/// The formatted view: a JSON array of blocks (doc42-core `markup::Block`).
pub fn markup_blocks(id: u32) -> Result<String> {
    with_markup(id, |f| serde_json::to_string(f.session.blocks()).map_err(|e| e.to_string()))
}

/// The formatted text: block texts joined by `\n` (what rendered positions address).
pub fn markup_text(id: u32) -> Result<String> {
    with_markup(id, |f| Ok(f.session.text()))
}

/// The source text (the file as text).
pub fn markup_source(id: u32) -> Result<String> {
    with_markup(id, |f| Ok(f.session.source().to_owned()))
}

/// Applies one command (JSON, doc42-core `markup::Command`); returns the change as JSON. On error the text is
/// unchanged.
pub fn markup_apply(id: u32, command: &str) -> Result<String> {
    let command: MarkupCommand = serde_json::from_str(command).map_err(|e| format!("Invalid command: {e}"))?;
    with_markup(id, |f| {
        let change = f.session.apply(&command).map_err(|e| e.to_string())?;
        serde_json::to_string(&change).map_err(|e| e.to_string())
    })
}

/// The file's bytes: the source in the encoding and byte order mark it was read with.
pub fn markup_save(id: u32) -> Result<Vec<u8>> {
    with_markup(id, |f| Ok(source::save(f.session.source(), &f.meta)))
}

pub fn markup_close(id: u32) {
    markup_files().open.remove(&id);
}

/// Reads a plain-text or source file: `{text, language, encoding, bom, lineEnding, indentUnit}`. `text` holds LF
/// when the file used CRLF throughout; pass the object back to `source_save`.
pub fn source_open(bytes: &[u8], file_name: Option<&str>) -> Result<String> {
    let file = TextFile::open(bytes);
    let language = source::detect(file_name, &file.text);
    let mut out = serde_json::to_value(&file).map_err(|e| e.to_string())?;
    out["language"] = language.id.into();
    out["indentUnit"] = source::indent_unit(&file.text, language).into();
    Ok(out.to_string())
}

/// Bytes of an edited text; `meta` is `{encoding, bom?, lineEnding?}` as `source_open` returned (other fields are
/// ignored).
pub fn source_save(text: &str, meta: &str) -> Result<Vec<u8>> {
    let meta: FileMeta = serde_json::from_str(meta).map_err(|e| format!("Invalid file settings: {e}"))?;
    Ok(source::save(text, &meta))
}

/// Whether a file name is a source or configuration file for the text editor (json, py, rs, xml, Makefile, ...).
/// Markdown and HTML are not (they open with `markup_open`), nor are txt and log (plain text).
pub fn source_is_source_file(name: &str) -> bool {
    let name = name.trim();
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or(&lower);
    MarkupKind::from_extension(ext).is_none()
        && (source::language_for_file_name(name).is_some() || source::language_for_file_name(&format!("x.{ext}")).is_some())
}

/// Language id for a file name and text (`#!` line), `"text"` when none applies.
pub fn source_detect(file_name: Option<&str>, text: &str) -> String {
    source::detect(file_name, text).id.into()
}

/// `[{id, name, lineComment?, blockComment?: [open, close]}]` in menu order.
pub fn source_languages() -> String {
    let all: Vec<_> = Language::all()
        .iter()
        .map(|l| json!({ "id": l.id, "name": l.name, "lineComment": l.line_comment(), "blockComment": l.block_comment().map(|(a, b)| [a, b]) }))
        .collect();
    serde_json::Value::from(all).to_string()
}

/// Colouring as a flat JSON array `[start, end, kind, start, end, kind, ...]`: UTF-16 ranges, kind 0 comment,
/// 1 string, 2 key, 3 number, 4 keyword.
pub fn source_tokens(text: &str, language: &str) -> String {
    let flat: Vec<usize> = source::tokens(Language::named(language), text)
        .iter()
        .flat_map(|t| [t.start, t.end, t.kind as usize])
        .collect();
    serde_json::Value::from(flat).to_string()
}

fn edit_json(edit: &source::Edit) -> String {
    serde_json::to_string(edit).unwrap_or_default()
}

/// Return: `{from, to, text, selection: [start, end]}` (UTF-16; replace `from..to` with `text`, then select).
pub fn source_newline(text: &str, from: usize, to: usize, language: &str, indent_unit: &str) -> String {
    edit_json(&source::newline(text, [from, to], Language::named(language), indent_unit))
}

/// Tab/Shift-Tab on the selected lines (`right` false outdents); same edit JSON as `source_newline`.
pub fn source_shift(text: &str, from: usize, to: usize, right: bool, indent_unit: &str) -> String {
    edit_json(&source::shift_lines(text, [from, to], right, indent_unit))
}

/// Tab: one indentation step at the selection, or the lines shifted when it spans lines.
pub fn source_tab(text: &str, from: usize, to: usize, indent_unit: &str) -> String {
    edit_json(&source::tab(text, [from, to], indent_unit))
}

/// Toggle Comment; `null` when the language has no comments (plain text, JSON).
pub fn source_comment(text: &str, from: usize, to: usize, language: &str) -> String {
    source::toggle_comment(text, [from, to], Language::named(language)).map_or_else(|| "null".into(), |e| edit_json(&e))
}

/// The file's indentation step: `"\t"` or 2-4 spaces.
pub fn source_indent_unit(text: &str, language: &str) -> String {
    source::indent_unit(text, Language::named(language))
}

#[cfg(test)]
mod tests;

// MARK: - LBL42 labels

/// One LBL42 request (`label42::api`): `name` and JSON in, JSON out. Files travel as base64 inside the JSON.
pub fn label_call(name: &str, request: &str) -> Result<String> {
    label42::api::call(name, request)
}
