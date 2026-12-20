//! Office editing calls for the mobile v3 screens: presentation sessions (the slide command layer the web editor
//! uses), document review and formatting additions to [`EditSession`], Markdown task items, text encodings, and
//! LBL42 label templates, data, barcodes and printer files.

use std::sync::{Arc, Mutex};

use off42_wasm::presentation::Deck;
use serde::Deserialize;

use crate::{core, invalid, EditStatus, EditSession, MarkupDocument, Off42Error, Result};

fn failed(message: impl Into<String>) -> Off42Error {
    Off42Error::Failed { message: message.into() }
}

/// Maps a core message to the error kind the UI handles (`Off42Error::classify`).
fn engine<T>(result: std::result::Result<T, String>) -> Result<T> {
    core(result)
}

// MARK: - Presentations

/// An open presentation (PPTX, ODP, or a new deck) with up to 100 Undo steps. Commands are JSON, one object or an
/// array (one Undo step per `apply`; a request that fails changes nothing):
///
/// - Slides (`slide` is the 0-based slide the command works on): `add_slide {after?, layout?, title?, body?,
///   notes?}` (layouts: title, title-content, section, two-content, title-only, blank), `duplicate_slide {slide}`,
///   `delete_slide {slide}`, `move_slide {from, to}`, `set_hidden {slide, hidden}`, `set_notes {slide, notes}`,
///   `edit_slide {slide, title?, body?, notes?}`, `set_layout {slide, layout}`, `set_theme {name | null}`.
/// - Objects: `insert {slide, kind: text|rectangle|ellipse|line|shape|table|picture|chart, preset?, rows?,
///   columns?, text?, x?, y?, width?, height?, chartType?, grid?, title?}` (picture bytes go in `media`),
///   `update {slide, objects: [{id, x?, y?, width?, height?, rotation?, fill?, stroke?, fillVisible?,
///   strokeVisible?}]}` (geometry in slide units, see `state().space`), `set_text {slide, object, text? |
///   paragraphs?}`, `format {slide, objects, bold?, italic?, underline?, points?, family?, color?, align?,
///   bullet?}`, `format_runs {slide, object, paragraph, from, to, bold?, italic?, underline?, points?, family?,
///   color?}`, `set_chart {slide, object, chartType?, grid?, title?, legend?}`, `set_cells`, `table`, `arrange`,
///   `align`, `delete_objects`, `duplicate_objects`.
///
/// The full reference is `rust/crates/off42-wasm/src/presentation/commands.rs`.
#[derive(uniffi::Object)]
pub struct PresentationSession {
    inner: Mutex<Deck>,
}

impl PresentationSession {
    fn lock(&self) -> std::sync::MutexGuard<'_, Deck> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn status_of(deck: &Deck) -> EditStatus {
    EditStatus { can_undo: deck.can_undo(), can_redo: deck.can_redo(), dirty: deck.is_dirty() }
}

#[uniffi::export]
impl PresentationSession {
    /// Opens a PPTX or ODP file (`ext` is "pptx", "odp" or a file name).
    #[uniffi::constructor]
    pub fn open(bytes: Vec<u8>, ext: String) -> Result<Arc<Self>> {
        let deck = engine(Deck::open(&bytes, &crate::extension_of(&ext)))?;
        Ok(Arc::new(Self { inner: Mutex::new(deck) }))
    }

    /// A new deck with one title slide, in a built-in theme ("" for none; names are in `state().themes`).
    #[uniffi::constructor]
    pub fn blank(theme: String) -> Result<Arc<Self>> {
        Ok(Arc::new(Self { inner: Mutex::new(engine(Deck::blank_themed(&theme))?) }))
    }

    /// Opt in only for editors with host-managed Undo/Redo.
    pub fn use_file_history(&self) {
        self.lock().use_file_history();
    }

    /// Applies a request; `media` carries the bytes of an inserted picture (empty otherwise). Returns
    /// `{result, current, status}` as JSON.
    pub fn apply(&self, command_json: String, media: Vec<u8>) -> Result<String> {
        engine(self.lock().apply(&command_json, &media))
    }

    /// The deck for the slide strip and inspector: `{slides: [{id, title, body, notes, hidden, objects, canDelete,
    /// canDuplicate, canHide, canEditNotes}], current, space, size, textScale, theme, themes, format, canAdd, status}`.
    pub fn state(&self) -> String {
        self.lock().state().to_string()
    }

    /// One slide: `{svg, objects?}`; with `{"objects": true}` the editable objects with their geometry, text and
    /// formatting. The SVG uses `foreignObject` text (for web views); draw pixels from `slide_pdf`.
    pub fn slide(&self, index: u32, options_json: String) -> Result<String> {
        engine(self.lock().slide_json(index as usize, &options_json)).map(|v| v.to_string())
    }

    pub fn undo(&self) -> bool {
        self.lock().undo()
    }

    pub fn redo(&self) -> bool {
        self.lock().redo()
    }

    pub fn status(&self) -> EditStatus {
        status_of(&self.lock())
    }

    /// The deck as "pptx" or "odp".
    pub fn save(&self, ext: String) -> Result<Vec<u8>> {
        engine(self.lock().save(&crate::extension_of(&ext)))
    }

    pub fn mark_saved(&self) {
        self.lock().mark_saved()
    }

    /// The deck as a PDF with the options of `presentation_pdf` (`{"layout": "notes"|"handouts", "hidden": true}`).
    pub fn pdf(&self, options_json: String) -> Result<Vec<u8>> {
        engine(self.lock().pdf(&options_json))
    }

    /// One slide (0-based, hidden slides counted) as a one-page PDF, for thumbnails and the editor canvas.
    pub fn slide_pdf(&self, index: u32) -> Result<Vec<u8>> {
        let deck = engine(self.lock().pdf(r#"{"hidden":true}"#))?;
        let count = engine(pdf42_core::PdfDocument::open_bytes(&deck))?.page_count();
        if index as usize >= count {
            return Err(invalid(format!("No such slide: {index} (the deck has {count})")));
        }
        core(crate::api::pdf_page_output(&deck, index as usize, true))
    }
}

/// Layout names for `add_slide` and `set_layout`.
#[uniffi::export]
pub fn presentation_layouts() -> Vec<String> {
    ["title", "title-content", "section", "two-content", "title-only", "blank"].map(String::from).to_vec()
}

/// Preset shape names for `insert {kind: "shape", preset}`.
#[uniffi::export]
pub fn presentation_shapes() -> Vec<String> {
    ppt42_core_catalog()
}

fn ppt42_core_catalog() -> Vec<String> {
    serde_json::from_str(&off42_wasm::presentation::deck_shapes()).unwrap_or_default()
}

/// Chart type labels for `chartType` ("Column", "Stacked bar", "Pie", ...).
#[uniffi::export]
pub fn presentation_chart_types() -> Vec<String> {
    ppt42_core::chart::TYPES.iter().map(|t| t.0.to_owned()).collect()
}

// MARK: - Documents

/// A comment of a document (`EditSession::comments`). Replies are comments on the same text; `reply_to` is the
/// first comment of the thread.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DocComment {
    pub id: u64,
    pub author: String,
    pub date: Option<String>,
    pub text: String,
    pub resolved: bool,
    /// The commented text (up to 200 characters).
    pub quote: String,
    pub paragraph: u64,
    /// Character offsets in `paragraph`.
    pub start: u32,
    pub end: u32,
    pub reply_to: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommentJson {
    id: u64,
    author: String,
    date: Option<String>,
    text: String,
    resolved: bool,
    quote: String,
    start: PosJson,
    end: PosJson,
    reply_to: Option<u64>,
}

#[derive(Deserialize)]
struct PosJson {
    id: u64,
    offset: u32,
}

impl EditSession {
    fn document<T>(&self, f: impl FnOnce(&mut edit42::DocumentSession) -> Result<T>) -> Result<T> {
        match &mut *self.lock() {
            edit42::Session::Document(d) => f(d),
            edit42::Session::Spreadsheet(_) => Err(invalid("Select a document: workbooks have no pages or comments")),
        }
    }
}

#[uniffi::export]
impl EditSession {
    /// Number of printed pages of the document as it is now (the pages `pdf` writes): the reading view's count.
    pub fn page_count(&self) -> Result<u32> {
        self.document(|d| d.document().page_count().map(|n| n as u32).map_err(|e| failed(e.to_string())))
    }

    /// The document as it is now as a paginated PDF. Options as `document_pdf_with_resources`
    /// (`{"title", "author", "fileName", "date", "time", "utcOffset"}`). Every font used is embedded (TrueType
    /// subsets): Noto fonts that ship with the app and fonts registered with `register_font*`.
    pub fn pdf(&self, options_json: String) -> Result<Vec<u8>> {
        let options = core(crate::api::pdf_options(&options_json))?;
        self.document(|d| {
            doc42_core::rich::pdf::state_pdf(d.document().state(), &options).map_err(|e| failed(e.to_string()))
        })
    }

    /// Comments in reading order. Change them with `apply`: `add_comment {from, to, text, author?}`,
    /// `reply_comment {id, text, author?}`, `edit_comment {id, text?, resolved?}`, `delete_comment {id}`.
    pub fn comments(&self) -> Result<Vec<DocComment>> {
        let json = engine(self.lock().apply(r#"{"command":"list_comments"}"#))?;
        #[derive(Deserialize)]
        struct List {
            comments: Vec<CommentJson>,
        }
        let list: List = crate::parse(&json)?;
        Ok(list
            .comments
            .into_iter()
            .map(|c| DocComment {
                id: c.id,
                author: c.author,
                date: c.date,
                text: c.text,
                resolved: c.resolved,
                quote: c.quote,
                paragraph: c.start.id,
                start: c.start.offset,
                end: if c.end.id == c.start.id { c.end.offset } else { c.start.offset },
                reply_to: c.reply_to,
            })
            .collect())
    }
}

// MARK: - Markdown task items

/// A Markdown task list item (`- [ ]` / `- [x]`). Positions are UTF-16 code units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct MarkupTask {
    pub block: u32,
    /// Position of the box (☐ or ☑) in the formatted text.
    pub rendered: u32,
    /// The `[ ]` marker in the source.
    pub source_start: u32,
    pub source_end: u32,
    pub checked: bool,
}

fn tasks(session: &doc42_core::markup::Session) -> Vec<MarkupTask> {
    session
        .tasks()
        .into_iter()
        .map(|t| MarkupTask {
            block: t.block as u32,
            rendered: t.rendered as u32,
            source_start: t.source[0] as u32,
            source_end: t.source[1] as u32,
            checked: t.checked,
        })
        .collect()
}

/// Task items of an open Markdown file, in order (empty for HTML).
#[uniffi::export]
pub fn markup_tasks(document: Arc<MarkupDocument>) -> Vec<MarkupTask> {
    document.with(|session, _| tasks(session))
}

/// Ticks (`checked` true), clears (false) or toggles (`None`) task `index` by writing `[x]`/`[ ]` into the source
/// as one edit (one Undo step for the host); returns the change as JSON, as `MarkupDocument.apply` does.
#[uniffi::export]
pub fn markup_set_task(document: Arc<MarkupDocument>, index: u32, checked: Option<bool>) -> Result<String> {
    document.with(|session, _| {
        let change = session.set_task(index as usize, checked).map_err(|e| match e {
            doc42_core::markup::Error::OutOfRange => invalid(format!("No task item {index}")),
            other => failed(other.to_string()),
        })?;
        serde_json::to_string(&change).map_err(|e| failed(e.to_string()))
    })
}

/// Task items of Markdown source text (stateless).
#[uniffi::export]
pub fn markup_tasks_of(source: String) -> Vec<MarkupTask> {
    tasks(&doc42_core::markup::Session::new(doc42_core::markup::Kind::Markdown, &source))
}

// MARK: - Text encodings

const ENCODINGS: [&str; 7] = ["utf-8", "utf-16le", "utf-16be", "windows-1251", "koi8-r", "iso-8859-1", "windows-1252"];

/// Encodings `text_decode` and `text_encode` accept.
#[uniffi::export]
pub fn text_encodings() -> Vec<String> {
    ENCODINGS.map(String::from).to_vec()
}

fn encoding(name: &str) -> Result<&'static encoding_rs::Encoding> {
    Ok(match name.trim().to_ascii_lowercase().replace('_', "-").as_str() {
        "utf-8" | "utf8" => encoding_rs::UTF_8,
        "utf-16le" | "utf-16" => encoding_rs::UTF_16LE,
        "utf-16be" => encoding_rs::UTF_16BE,
        "windows-1251" | "cp1251" => encoding_rs::WINDOWS_1251,
        "koi8-r" | "koi8r" => encoding_rs::KOI8_R,
        // ISO-8859-1 is every byte as the code point of the same number (encoding_rs maps the label to 1252).
        "iso-8859-1" | "latin1" | "latin-1" => return Err(invalid("latin-1 is handled separately")),
        "windows-1252" | "cp1252" => encoding_rs::WINDOWS_1252,
        other => return Err(invalid(format!("Unknown encoding: {other}"))),
    })
}

fn is_latin1(name: &str) -> bool {
    matches!(name.trim().to_ascii_lowercase().replace('_', "-").as_str(), "iso-8859-1" | "latin1" | "latin-1")
}

/// A text file's bytes read in a chosen encoding (a matching byte order mark is skipped). UTF-8 and UTF-16 bytes
/// that are not valid in that encoding are refused rather than replaced; single-byte encodings read any bytes.
#[uniffi::export]
pub fn text_decode(bytes: Vec<u8>, encoding_name: String) -> Result<String> {
    if is_latin1(&encoding_name) {
        return Ok(bytes.iter().map(|&b| b as char).collect());
    }
    let enc = encoding(&encoding_name)?;
    let body: &[u8] = match enc.name() {
        "UTF-8" => bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes),
        "UTF-16LE" => bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(&bytes),
        "UTF-16BE" => bytes.strip_prefix(&[0xFE, 0xFF]).unwrap_or(&bytes),
        _ => &bytes,
    };
    if enc.name().starts_with("UTF-16") && body.len() % 2 != 0 {
        return Err(failed(format!("These bytes are not {encoding_name}: odd length")));
    }
    enc.decode_without_bom_handling_and_without_replacement(body)
        .map(|t| t.into_owned())
        .ok_or_else(|| failed(format!("These bytes are not valid {encoding_name}")))
}

/// Text written in an encoding with "lf" or "crlf" line breaks (any CR LF, CR or LF becomes the chosen break) and,
/// for UTF-8 and UTF-16, an optional byte order mark. Characters the encoding cannot hold are refused (the error
/// names the first one) rather than replaced.
#[uniffi::export]
pub fn text_encode(text: String, encoding_name: String, bom: bool, line_ending: String) -> Result<Vec<u8>> {
    let lf = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = match line_ending.trim().to_ascii_lowercase().as_str() {
        "lf" => lf,
        "crlf" => lf.replace('\n', "\r\n"),
        other => return Err(invalid(format!("Unknown line ending: {other}"))),
    };
    if is_latin1(&encoding_name) {
        if let Some(c) = text.chars().find(|c| (*c as u32) > 0xFF) {
            return Err(invalid(format!("ISO-8859-1 cannot hold “{c}”")));
        }
        return Ok(text.chars().map(|c| c as u8).collect());
    }
    let enc = encoding(&encoding_name)?;
    let mut out = Vec::new();
    match enc.name() {
        "UTF-8" => {
            if bom {
                out.extend([0xEF, 0xBB, 0xBF]);
            }
            out.extend(text.as_bytes());
        }
        "UTF-16LE" | "UTF-16BE" => {
            let le = enc.name() == "UTF-16LE";
            if bom {
                out.extend(if le { [0xFF, 0xFE] } else { [0xFE, 0xFF] });
            }
            out.extend(text.encode_utf16().flat_map(|u| if le { u.to_le_bytes() } else { u.to_be_bytes() }));
        }
        _ => {
            if let Some(c) = text.chars().find(|c| {
                let mut buf = [0u8; 4];
                enc.encode(c.encode_utf8(&mut buf)).2
            }) {
                return Err(invalid(format!("{encoding_name} cannot hold “{c}”")));
            }
            out.extend(enc.encode(&text).0.iter());
        }
    }
    Ok(out)
}

// MARK: - Labels

/// LBL42's JSON interface (the one the Mac, Windows/Linux and web label editors use): `name` is a request such as
/// "new", "templates", "template", "validate", "check", "labelSvg", "labelPng", "labelPdf", "sheetPdf", "rollPdf",
/// "printerFile", "printers", "formats", "import"; `request_json` its arguments (`{"document": {...}, "index": 0}`).
/// Files travel as base64 in the JSON.
#[uniffi::export]
pub fn label_call(name: String, request_json: String) -> Result<String> {
    engine(label42::api::call(&name, &request_json))
}

/// A blank label design (`LabelDocument` JSON) of a size in millimetres.
#[uniffi::export]
pub fn label_new(width_mm: f64, height_mm: f64) -> Result<String> {
    engine(label42::api::call("new", &serde_json::json!({ "width": width_mm, "height": height_mm }).to_string()))
}

/// Rows read from a file for a label batch.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LabelTable {
    /// Column names (the first row, or "Column 1"... when `header` was false).
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Where the rows came from ("Parts.xlsx — Sheet1").
    pub source: String,
}

/// Reads rows from CSV/TSV/TXT (UTF-8 or Windows-1251) or a spreadsheet (XLSX, XLS, ODS: the first sheet's
/// displayed values). `name` gives the file type by its extension. Cells stay as written ("000742").
#[uniffi::export]
pub fn label_import(name: String, bytes: Vec<u8>, header: bool) -> Result<LabelTable> {
    let table = engine(label42::api::import_file(&name, &bytes, header))?;
    Ok(LabelTable { headers: table.headers, rows: table.rows, source: table.source })
}

fn label_document(json: &str) -> Result<label42::LabelDocument> {
    let doc = label42::LabelDocument::from_json(json).map_err(|e| invalid(format!("This is not an LBL42 label: {e}")))?;
    engine(doc.validate())?;
    Ok(doc)
}

fn label_json(doc: &label42::LabelDocument) -> Result<String> {
    engine(doc.validate())?;
    Ok(doc.to_json())
}

/// The design with these rows as its data (each label of a list batch takes one row).
#[uniffi::export]
pub fn label_set_data(document_json: String, table: LabelTable) -> Result<String> {
    let mut doc = label_document(&document_json)?;
    doc.data = Some(label42::design::DataTable { headers: table.headers, rows: table.rows, row_numbers: vec![], source: table.source });
    doc.batch.mode = label42::design::Mode::List;
    label_json(&doc)
}

/// Columns the design's text and barcodes use (`{Column}` fields), in order of first use.
#[uniffi::export]
pub fn label_used_columns(document_json: String) -> Result<Vec<String>> {
    Ok(label_document(&document_json)?.used_columns())
}

/// Adds a text field (`format` empty) or a barcode (`format` such as "ean13", "code128", "qr", "datamatrix")
/// filled from data column `column`, at x, y with a size in millimetres. Returns the design; the new element's id
/// is `field-N`.
#[uniffi::export]
pub fn label_add_field(
    document_json: String,
    column: String,
    format: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<String> {
    let mut doc = label_document(&document_json)?;
    let column = column.trim();
    if column.is_empty() || column.contains(['{', '}']) {
        return Err(invalid("Enter a column name without braces"));
    }
    if let Some(data) = &doc.data {
        if !data.headers.iter().any(|h| h == column) {
            return Err(invalid(format!("No such column: {column}")));
        }
    }
    let content = format!("{{{column}}}");
    let kind = if format.trim().is_empty() {
        serde_json::from_value(serde_json::json!({ "type": "text", "content": content }))
    } else {
        let format = engine(label42::Format::parse(&format))?;
        serde_json::from_value(serde_json::json!({ "type": "code", "format": format, "content": content }))
    }
    .map_err(|e| failed(e.to_string()))?;
    let n = (1..).find(|n| !doc.elements.iter().any(|e| e.id == format!("field-{n}"))).unwrap_or(1);
    let mut element = label42::design::Element::new(format!("field-{n}"), x, y, width, height, kind);
    element.name = column.to_owned();
    doc.elements.push(element);
    label_json(&doc)
}

/// What a barcode encodes for a value: the encoded value (EAN-13/UPC-A with their check digit completed, GS1-128
/// with FNC1) and the caption printed under it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BarcodeValue {
    pub encoded: String,
    pub caption: String,
}

/// Checks a value for a symbology ("ean13", "code128", "qr", "datamatrix", ...). A wrong EAN/UPC/GS1 check digit is
/// an `InvalidInput` error that names the right one.
#[uniffi::export]
pub fn barcode_check(format: String, value: String) -> Result<BarcodeValue> {
    let format = engine(label42::Format::parse(&format))?;
    let (encoded, caption) = label42::encode_value(format, &value).map_err(invalid)?;
    Ok(BarcodeValue { encoded, caption })
}

/// The label for data row `row` (0-based) as PNG at `dpi` (36–1200).
#[uniffi::export]
pub fn label_row_png(document_json: String, row: u32, dpi: f64) -> Result<Vec<u8>> {
    let doc = label_document(&document_json)?;
    engine(label42::output::row_png(&doc, row as usize, dpi)).map_err(|e| match e {
        Off42Error::Failed { message } if message.starts_with("The table has") || message.starts_with("Choose") => {
            invalid(message)
        }
        other => other,
    })
}

/// A roll label printer profile.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LabelPrinter {
    pub id: String,
    pub name: String,
    /// "zpl", "ezpl", "tspl", "brother-raster" or "sbpl".
    pub language: String,
    pub dpi: u32,
    pub min_width_mm: f64,
    pub max_width_mm: f64,
    pub min_height_mm: f64,
    pub max_height_mm: f64,
    pub default_width_mm: f64,
    pub default_height_mm: f64,
    pub default_gap_mm: f64,
    /// Highest darkness the file can set (0: set it on the printer).
    pub darkness_max: u8,
    pub cutter: bool,
}

#[uniffi::export]
pub fn label_printers() -> Vec<LabelPrinter> {
    label42::printers::printers()
        .iter()
        .map(|p| LabelPrinter {
            id: p.id.into(),
            name: p.name.into(),
            language: serde_json::to_value(p.language).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default(),
            dpi: p.dpi,
            min_width_mm: p.min_width_mm,
            max_width_mm: p.max_width_mm.min(f64::from(p.max_width_dots) / p.dots_per_mm),
            min_height_mm: p.min_height_mm,
            max_height_mm: p.max_height_mm,
            default_width_mm: p.default_width_mm,
            default_height_mm: p.default_height_mm,
            default_gap_mm: p.default_gap_mm,
            darkness_max: p.darkness_max,
            cutter: p.cutter,
        })
        .collect()
}

/// Output settings of a design: sheet or roll, sheet stock, roll printer, gap, darkness and cutter.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LabelOutput {
    /// "sheet" or "roll".
    pub target: String,
    pub stock: String,
    pub printer: String,
    pub roll_gap_mm: f64,
    pub darkness: Option<u8>,
    pub cut: bool,
}

#[uniffi::export]
pub fn label_output(document_json: String) -> Result<LabelOutput> {
    let doc = label_document(&document_json)?;
    let target = serde_json::to_value(doc.output.target).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
    Ok(LabelOutput {
        target,
        stock: doc.output.stock.clone(),
        printer: doc.output.printer.clone(),
        roll_gap_mm: doc.output.roll_gap,
        darkness: doc.output.darkness,
        cut: doc.output.cut,
    })
}

/// Sets the output settings; darkness and cut are checked against the roll printer's profile.
#[uniffi::export]
pub fn label_set_output(document_json: String, output: LabelOutput) -> Result<String> {
    let mut doc = label_document(&document_json)?;
    doc.output.target = serde_json::from_value(serde_json::Value::String(output.target.clone()))
        .map_err(|_| invalid(format!("Unknown target: {}", output.target)))?;
    doc.output.stock = output.stock;
    doc.output.printer = output.printer;
    doc.output.roll_gap = output.roll_gap_mm;
    doc.output.darkness = output.darkness;
    doc.output.cut = output.cut;
    if matches!(doc.output.target, label42::design::Target::Roll) {
        let printer = engine(label42::printers::find(&doc.output.printer))?;
        printer.check_settings(doc.output.darkness, doc.output.cut).map_err(invalid)?;
    }
    label_json(&doc)
}

/// The command file for the design's roll printer: bytes and file extension ("zpl", "tspl", "bin", ...).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PrinterFile {
    pub data: Vec<u8>,
    pub extension: String,
}

#[uniffi::export]
pub fn label_printer_file(document_json: String) -> Result<PrinterFile> {
    let doc = label_document(&document_json)?;
    let (data, extension) = engine(label42::output::printer_file(&doc))?;
    Ok(PrinterFile { data, extension: extension.into() })
}

#[cfg(test)]
#[path = "office_tests.rs"]
mod tests;
