//! Editing sessions and page operations for the mobile editors: DOCX/XLSX edit sessions over edit42 (the command
//! layer the web editor and the assistant use), cell formats and sheets, pictures drawn into PDF page content, PDF
//! annotations, new blank PDFs and images, searchable scans and single-slide PDFs for thumbnails.

use std::sync::{Arc, Mutex};

use crate::{core, invalid, FileKind, Off42Error, Result};

fn engine<T>(result: std::result::Result<T, String>) -> Result<T> {
    core(result)
}

// MARK: - Edit sessions (edit42)

/// Undo/Redo availability and whether the content changed since it was opened or marked saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct EditStatus {
    pub can_undo: bool,
    pub can_redo: bool,
    pub dirty: bool,
}

/// An open document (docx, odt, rtf, md, html, txt) or workbook (xlsx, ods, xls, csv) with up to 100 Undo steps.
/// Commands are edit42 JSON (`{"command": "insert_text", ...}` or an array of them); one `apply` is one Undo step
/// and a request that fails changes nothing. Thread-safe.
#[derive(uniffi::Object)]
pub struct EditSession {
    inner: Mutex<edit42::Session>,
}

#[derive(uniffi::Record)]
pub struct SavedDocument {
    pub bytes: Vec<u8>,
    pub preview: crate::DocumentPreview,
}

impl EditSession {
    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, edit42::Session> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn sheet<T>(&self, f: impl FnOnce(&mut edit42::SpreadsheetSession) -> Result<T>) -> Result<T> {
        match &mut *self.lock() {
            edit42::Session::Spreadsheet(sheet) => f(sheet),
            edit42::Session::Document(_) => Err(invalid("Select a spreadsheet: documents have no cell formats")),
        }
    }
}

#[uniffi::export]
impl EditSession {
    /// Opens a file by its extension or name ("docx", "Report.xlsx").
    #[uniffi::constructor]
    pub fn open(bytes: Vec<u8>, ext: String) -> Result<Arc<Self>> {
        let session = engine(edit42::Session::open(&bytes, &crate::extension_of(&ext)))?;
        Ok(Arc::new(Self { inner: Mutex::new(session) }))
    }

    /// A blank document (`FileKind::Document`) or workbook (`FileKind::Spreadsheet`).
    #[uniffi::constructor]
    pub fn blank(kind: FileKind) -> Result<Arc<Self>> {
        let kind = match kind {
            FileKind::Document => "document",
            FileKind::Spreadsheet => "spreadsheet",
            _ => return Err(invalid("Select a document or spreadsheet")),
        };
        Ok(Arc::new(Self { inner: Mutex::new(engine(edit42::Session::blank(kind))?) }))
    }

    /// `FileKind::Document` or `FileKind::Spreadsheet`.
    pub fn kind(&self) -> FileKind {
        match &*self.lock() {
            edit42::Session::Document(_) => FileKind::Document,
            edit42::Session::Spreadsheet(_) => FileKind::Spreadsheet,
        }
    }

    /// Opt in only for editors with host-managed Undo/Redo.
    pub fn use_file_history(&self) {
        self.lock().use_file_history();
    }

    /// Applies a request (one command object or an array) as one Undo step; returns the command results as JSON
    /// (an array for an array request). Call `snapshot` afterwards for the content to draw.
    pub fn apply(&self, command_json: String) -> Result<String> {
        engine(self.lock().apply(&command_json))
    }

    /// What to draw, as JSON: documents `{blocks, selection, page, stats, editable, ...}`, workbooks
    /// `{sheets, active, sheet: {cells, inputs, styles, ...}}`; plus `canUndo`, `canRedo`, `dirty`. `options_json`
    /// may be empty; for workbooks `{"sheet": 0, "maxRows": 1000, "maxCols": 100}`.
    pub fn snapshot(&self, options_json: String) -> Result<String> {
        engine(self.lock().snapshot(&options_json))
    }

    /// `apply` followed by `snapshot("")`: the new content to draw after a typing command.
    pub fn apply_and_snapshot(&self, command_json: String) -> Result<String> {
        let mut session = self.lock();
        engine(session.apply(&command_json))?;
        engine(session.snapshot(""))
    }

    pub fn undo(&self) -> bool {
        self.lock().undo()
    }

    pub fn redo(&self) -> bool {
        self.lock().redo()
    }

    pub fn status(&self) -> EditStatus {
        let session = self.lock();
        EditStatus { can_undo: session.can_undo(), can_redo: session.can_redo(), dirty: session.is_dirty() }
    }

    /// The content in a format (extension). For documents `drop_package_parts` accepts losing the Word or
    /// OpenDocument parts only a same-format save keeps (`PackagePartsWouldBeLost` asks for it).
    pub fn save(&self, ext: String, drop_package_parts: bool) -> Result<Vec<u8>> {
        engine(self.lock().save(&crate::extension_of(&ext), drop_package_parts))
    }

    /// Both outputs describe one revision, even if typing resumes during the save.
    pub fn save_document_with_preview(&self, ext: String) -> Result<SavedDocument> {
        let session = self.lock();
        let edit42::Session::Document(d) = &*session else {
            return Err(invalid("Select a document"));
        };
        let bytes = engine(session.save(&crate::extension_of(&ext), false))?;
        let (html, info) = crate::core(crate::api::open_document_preview(d.document()))?;
        let preview = crate::DocumentPreview { html, info: crate::parse(&info)? };
        Ok(SavedDocument { bytes, preview })
    }

    /// Marks the current content as saved (after the host wrote `save`'s bytes).
    pub fn mark_saved(&self) {
        self.lock().mark_saved()
    }

    /// The bytes of a document image block (`image` ids come from the snapshot's blocks).
    pub fn image(&self, id: u64) -> Result<Vec<u8>> {
        match &*self.lock() {
            edit42::Session::Document(d) => engine(d.image(id).map(|(_, bytes)| bytes)),
            edit42::Session::Spreadsheet(_) => Err(invalid("Select a document: workbooks have no image blocks")),
        }
    }

    /// The format of one cell ("B3") of a sheet (0-based; `None` for the active sheet).
    pub fn cell_format(&self, sheet: Option<u32>, address: String) -> Result<CellFormat> {
        self.sheet(|s| engine(s.cell_format(sheet.map(|i| i as usize), &address)).map(CellFormat::from))
    }

    /// Gives every cell of `range` ("A1:C4" or "B3") exactly this format as one Undo step; true when it changed.
    pub fn set_cell_format(&self, sheet: Option<u32>, range: String, format: CellFormat) -> Result<bool> {
        self.sheet(|s| engine(s.set_cell_format(sheet.map(|i| i as usize), &range, &format.into())))
    }
}

/// [`EditSession::open`] as a function (the DOCX editor's entry point for direct typing).
#[uniffi::export]
pub fn document_session_open(bytes: Vec<u8>, ext: String) -> Result<Arc<EditSession>> {
    EditSession::open(bytes, ext)
}

// MARK: - Cell formats and sheets

/// The complete format of a cell. Colours are "#RRGGBB" or "" (automatic text colour, no fill). When written,
/// `number_format` (an Excel code, "" for General) has its placeholders rewritten for `decimals`, `thousands` and
/// `negative_red` (dates, times and text codes are kept). ODS saves only single-section codes (no red negatives).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CellFormat {
    pub number_format: String,
    pub decimals: u8,
    pub thousands: bool,
    pub negative_red: bool,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// "" is the workbook default.
    pub font: String,
    /// Points; 0 is the default size.
    pub font_size: u16,
    pub color: String,
    pub fill: String,
    pub border_top: bool,
    pub border_right: bool,
    pub border_bottom: bool,
    pub border_left: bool,
    /// "general", "left", "center" or "right".
    pub align: String,
    /// "bottom", "middle" or "top".
    pub valign: String,
    pub wrap: bool,
}

impl From<edit42::CellFormat> for CellFormat {
    fn from(f: edit42::CellFormat) -> Self {
        Self {
            number_format: f.number_format,
            decimals: f.decimals,
            thousands: f.thousands,
            negative_red: f.negative_red,
            bold: f.bold,
            italic: f.italic,
            underline: f.underline,
            font: f.font,
            font_size: f.font_size,
            color: f.color,
            fill: f.fill,
            border_top: f.border_top,
            border_right: f.border_right,
            border_bottom: f.border_bottom,
            border_left: f.border_left,
            align: f.align,
            valign: f.valign,
            wrap: f.wrap,
        }
    }
}

impl From<CellFormat> for edit42::CellFormat {
    fn from(f: CellFormat) -> Self {
        Self {
            number_format: f.number_format,
            decimals: f.decimals,
            thousands: f.thousands,
            negative_red: f.negative_red,
            bold: f.bold,
            italic: f.italic,
            underline: f.underline,
            font: f.font,
            font_size: f.font_size,
            color: f.color,
            fill: f.fill,
            border_top: f.border_top,
            border_right: f.border_right,
            border_bottom: f.border_bottom,
            border_left: f.border_left,
            align: f.align,
            valign: f.valign,
            wrap: f.wrap,
        }
    }
}

/// The number format code `CellFormat` writes (for a preview): `code` with `decimals`, `thousands` and
/// `negative_red` applied.
#[uniffi::export]
pub fn number_format_code(code: String, decimals: u8, thousands: bool, negative_red: bool) -> String {
    edit42::compose_number_format(&code, decimals, thousands, negative_red)
}

fn workbook(bytes: &[u8], ext: &str) -> Result<(edit42::Session, String)> {
    let ext = crate::extension_of(ext);
    match engine(edit42::Session::open(bytes, &ext))? {
        session @ edit42::Session::Spreadsheet(_) => Ok((session, ext)),
        edit42::Session::Document(_) => Err(Off42Error::UnsupportedFormat { message: format!("Unsupported spreadsheet format: {ext}") }),
    }
}

fn workbook_edit(bytes: &[u8], ext: &str, command: serde_json::Value) -> Result<Vec<u8>> {
    let (mut session, ext) = workbook(bytes, ext)?;
    engine(session.apply_value(command))?;
    engine(session.save(&ext, false))
}

/// The format of one cell ("B3") of sheet `sheet` (0-based) of an xlsx, ods, xls or csv file.
#[uniffi::export]
pub fn spreadsheet_cell_format(bytes: Vec<u8>, ext: String, sheet: u32, address: String) -> Result<CellFormat> {
    let (session, _) = workbook(&bytes, &ext)?;
    let edit42::Session::Spreadsheet(s) = &session else { unreachable!() };
    engine(s.cell_format(Some(sheet as usize), &address)).map(CellFormat::from)
}

/// Gives every cell of `range` ("A1:C4") on sheet `sheet` exactly this format; returns the file in the same format.
#[uniffi::export]
pub fn spreadsheet_set_format(bytes: Vec<u8>, ext: String, sheet: u32, range: String, format: CellFormat) -> Result<Vec<u8>> {
    let (mut session, ext) = workbook(&bytes, &ext)?;
    let edit42::Session::Spreadsheet(s) = &mut session else { unreachable!() };
    engine(s.set_cell_format(Some(sheet as usize), &range, &format.into()))?;
    engine(session.save(&ext, false))
}

/// Adds an empty sheet named `name` after the last one.
#[uniffi::export]
pub fn spreadsheet_add_sheet(bytes: Vec<u8>, ext: String, name: String) -> Result<Vec<u8>> {
    workbook_edit(&bytes, &ext, serde_json::json!({ "command": "add_sheet", "name": name }))
}

#[uniffi::export]
pub fn spreadsheet_rename_sheet(bytes: Vec<u8>, ext: String, sheet: u32, name: String) -> Result<Vec<u8>> {
    workbook_edit(&bytes, &ext, serde_json::json!({ "command": "rename_sheet", "sheet": sheet, "name": name }))
}

/// Deletes sheet `sheet` (0-based); the last sheet cannot be deleted.
#[uniffi::export]
pub fn spreadsheet_delete_sheet(bytes: Vec<u8>, ext: String, sheet: u32) -> Result<Vec<u8>> {
    workbook_edit(&bytes, &ext, serde_json::json!({ "command": "delete_sheet", "sheet": sheet }))
}

// MARK: - PDF pages, pictures and annotations

/// A page's media box in PDF points and its clockwise display rotation (0, 90, 180, 270).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct PdfPage {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub rotation: i32,
}

/// Page boxes and rotations, for turning screen positions into PDF points (origin at the bottom left, unrotated).
#[uniffi::export]
pub fn pdf_pages(bytes: Vec<u8>) -> Result<Vec<PdfPage>> {
    let doc = engine(pdf42_core::PdfDocument::open_bytes(&bytes))?;
    (0..doc.page_count())
        .map(|i| {
            let b = engine(doc.page_box(i))?;
            let rotation = engine(doc.rotation(i))?;
            Ok(PdfPage { x0: b[0], y0: b[1], x1: b[2], y1: b[3], rotation: rotation.rem_euclid(360) as i32 })
        })
        .collect()
}

/// Decodes PNG or JPEG bytes (EXIF orientation applied) to RGBA pixels.
fn rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    use image::ImageDecoder;
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| invalid(format!("Invalid image: {e}")))?;
    let mut decoder = reader.into_decoder().map_err(|e| invalid(format!("Invalid image: {e}")))?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut picture = image::DynamicImage::from_decoder(decoder).map_err(|e| invalid(format!("Invalid image: {e}")))?;
    picture.apply_orientation(orientation);
    let picture = picture.into_rgba8();
    Ok((picture.width(), picture.height(), picture.into_raw()))
}

/// Draws a PNG or JPEG picture (a signature, a stamp) into the content of page `page` (0-based), filling the
/// rectangle at `x`, `y` (bottom left) of `width` × `height` PDF points in the page's unrotated space (`pdf_pages`).
/// The picture becomes part of the page, not an annotation; transparency is kept; on a rotated page it reads
/// upright. Password-protected and digitally signed PDFs are refused.
#[uniffi::export]
pub fn pdf_place_image(bytes: Vec<u8>, page: u32, x: f64, y: f64, width: f64, height: f64, image: Vec<u8>) -> Result<Vec<u8>> {
    let (w, h, pixels) = rgba(&image)?;
    engine(pdf42_core::place_image(&bytes, page as usize, [x, y, x + width, y + height], w, h, &pixels))
}

/// PDF annotation kinds the mobile editors add.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PdfAnnotationKind {
    /// Freehand stroke; geometry: points [x0, y0, x1, y1, ...] (at least two points).
    Ink,
    /// Text drawn on the page (FreeText); geometry: rectangle [x0, y0, x1, y1]; `text` required.
    Text,
    /// Sticky note; geometry: rectangle; `text` required.
    Note,
    /// Geometry: rectangle.
    Rectangle,
    Ellipse,
    /// Geometry: [x0, y0, x1, y1], the two ends.
    Line,
    /// Text markup; geometry: one rectangle per line, [x0, y0, x1, y1, x0, y0, ...].
    Highlight,
    Underline,
    StrikeOut,
}

fn colour(text: &str) -> Result<Option<[f64; 3]>> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let hex = text
        .strip_prefix('#')
        .filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| invalid(format!("Invalid colour {text}: use #RRGGBB")))?;
    let n = u32::from_str_radix(hex, 16).map_err(|_| invalid("Invalid colour"))?;
    Ok(Some([(n >> 16) as f64 / 255.0, ((n >> 8) & 255) as f64 / 255.0, (n & 255) as f64 / 255.0]))
}

/// Adds one annotation to page `page` (0-based). `geometry` is in PDF points of the unrotated page (see
/// [`PdfAnnotationKind`]); `color` "#RRGGBB" or "" for the default; `line_width` in points, 0 for the default.
#[uniffi::export]
pub fn pdf_add_annotation(
    bytes: Vec<u8>,
    page: u32,
    kind: PdfAnnotationKind,
    geometry: Vec<f64>,
    color: String,
    line_width: f64,
    text: String,
) -> Result<Vec<u8>> {
    use pdf42_core::{AnnotationKind as K, AnnotationStyle};
    if geometry.iter().any(|v| !v.is_finite()) {
        return Err(invalid("Invalid annotation coordinates"));
    }
    if !line_width.is_finite() {
        return Err(invalid("Invalid annotation line width"));
    }
    let stroke = colour(&color)?;
    let style = if stroke.is_none() && line_width <= 0.0 {
        None
    } else {
        let width = if line_width > 0.0 { line_width } else if kind == PdfAnnotationKind::Ink { 2.0 } else { 1.0 };
        Some(AnnotationStyle { stroke: stroke.unwrap_or([0.0, 0.0, 0.0]), width, fill: None })
    };
    let rect = || -> Result<[f64; 4]> {
        <[f64; 4]>::try_from(geometry.as_slice()).map_err(|_| invalid("Invalid annotation rectangle: give [x0, y0, x1, y1]"))
    };
    let mut doc = engine(pdf42_core::PdfDocument::open_bytes(&bytes))?;
    if !doc.allows_changes() {
        return Err(Off42Error::Failed { message: "This PDF is read-only".into() });
    }
    let index = page as usize;
    match kind {
        PdfAnnotationKind::Ink => {
            if geometry.len() < 4 || geometry.len() % 2 != 0 {
                return Err(invalid("Invalid ink stroke: give [x0, y0, x1, y1, ...]"));
            }
            let points: Vec<[f64; 2]> = geometry.chunks_exact(2).map(|p| [p[0], p[1]]).collect();
            engine(doc.add_styled_ink(index, &points, style))?;
        }
        PdfAnnotationKind::Highlight | PdfAnnotationKind::Underline | PdfAnnotationKind::StrikeOut => {
            if geometry.is_empty() || geometry.len() % 4 != 0 {
                return Err(invalid("Invalid text markup: give one [x0, y0, x1, y1] per line"));
            }
            let quads: Vec<[f64; 4]> = geometry.chunks_exact(4).map(|q| [q[0], q[1], q[2], q[3]]).collect();
            let k = match kind {
                PdfAnnotationKind::Highlight => K::Highlight,
                PdfAnnotationKind::Underline => K::Underline,
                _ => K::StrikeOut,
            };
            engine(doc.add_styled_text_markup(index, k, &quads, style))?;
        }
        _ => {
            let k = match kind {
                PdfAnnotationKind::Text => K::FreeText,
                PdfAnnotationKind::Note => K::Note,
                PdfAnnotationKind::Rectangle => K::Rectangle,
                PdfAnnotationKind::Ellipse => K::Ellipse,
                _ => K::Line,
            };
            engine(doc.add_styled_annotation(index, k, rect()?, &text, style))?;
        }
    }
    engine(doc.save_snapshot().map(|(bytes, _)| bytes))
}

/// A new PDF of `pages` empty pages. `size`: "A4", "A5", "A3", "B5", "Letter", "Legal", "Tabloid", "Executive",
/// optionally followed by "landscape", or "WIDTHxHEIGHT" in points.
#[uniffi::export]
pub fn pdf_blank(pages: u32, size: String) -> Result<Vec<u8>> {
    let (width, height) = pdf42_core::paper_size(&size).ok_or_else(|| invalid(format!("Unknown page size {size}")))?;
    engine(pdf42_core::blank_pdf(pages as usize, width, height))
}

// MARK: - Images and scans

/// A new PNG of `width` × `height` pixels (1–16384) filled with `background` ("#RRGGBB"; "" for white,
/// "transparent" for no fill).
#[uniffi::export]
pub fn image_blank(width: u32, height: u32, background: String) -> Result<Vec<u8>> {
    if !(1..=16384).contains(&width) || !(1..=16384).contains(&height) || u64::from(width) * u64::from(height) > 100_000_000 {
        return Err(invalid("Enter an image size of 1 to 16,384 pixels per side"));
    }
    let fill = if background.trim().eq_ignore_ascii_case("transparent") {
        [0, 0, 0, 0]
    } else {
        let [r, g, b] = colour(&background)?.unwrap_or([1.0; 3]).map(|c| (c * 255.0).round() as u8);
        [r, g, b, 255]
    };
    let picture = image::RgbaImage::from_pixel(width, height, image::Rgba(fill));
    let mut out = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut out, image::ImageFormat::Png).map_err(|e| Off42Error::Failed { message: e.to_string() })?;
    Ok(out.into_inner())
}

/// A recognised word: its text and pixel box (origin top left) in the page image as shown (EXIF orientation
/// applied).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ScanTextBox {
    pub text: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// One scanned page: a PNG or JPEG image, its resolution (0 for 150 dpi; it sets the PDF page size) and the words
/// the host recognised on it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ScanPage {
    pub image: Vec<u8>,
    pub dpi: u32,
    pub words: Vec<ScanTextBox>,
}

/// A searchable PDF: each page image with an invisible text layer from its words (select, search and copy work
/// in any viewer). `jpeg_quality` 1–100 stores pages as JPEG (at most 300 dpi); 0 stores them losslessly.
#[uniffi::export]
pub fn scan_pdf_with_text(pages: Vec<ScanPage>, jpeg_quality: u8) -> Result<Vec<u8>> {
    if pages.is_empty() {
        return Err(invalid("Select a page to save"));
    }
    let mut converted = Vec::with_capacity(pages.len());
    for (i, page) in pages.into_iter().enumerate() {
        let (width, height, pixels) = rgba(&page.image)?;
        let dpi = if page.dpi == 0 { 150 } else { page.dpi };
        converted.push(scn42_core::Page {
            id: i as u64 + 1,
            ocr_language: "und".into(),
            width,
            height,
            dpi_x: dpi,
            dpi_y: dpi,
            pixels: pixels.into(),
            words: page
                .words
                .into_iter()
                .map(|w| scn42_core::OcrWord { text: w.text, x: w.x, y: w.y, width: w.width, height: w.height })
                .collect::<Vec<_>>()
                .into(),
        });
    }
    let raster = match jpeg_quality {
        0 => scn42_core::PdfRaster::Lossless,
        q => scn42_core::PdfRaster::Jpeg { dpi: 300, quality: q.min(100) },
    };
    let options = scn42_core::PdfExportOptions { raster, searchable: true, compress_streams: true };
    engine(scn42_core::searchable_pdf(&converted, options))
}

// MARK: - Slides

/// One slide (`index`, 0-based, hidden slides counted) as a one-page PDF drawn as PPT42 draws it, for thumbnails
/// and previews: render it with PdfRenderer (Android) or PDFKit (iOS). The engine has no raster renderer for
/// slides on mobile.
#[uniffi::export]
pub fn presentation_slide_pdf(bytes: Vec<u8>, from: String, index: u32) -> Result<Vec<u8>> {
    let deck = core(suite42_app::print_pdf::presentation_pdf(&bytes, &crate::extension_of(&from), r#"{"hidden":true}"#))?;
    let count = engine(pdf42_core::PdfDocument::open_bytes(&deck))?.page_count();
    if index as usize >= count {
        return Err(invalid(format!("No such slide: {index} (the deck has {count})")));
    }
    core(crate::api::pdf_page_output(&deck, index as usize, true))
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
