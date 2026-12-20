//! PDF and image tools for the mobile editors: form filling, positioned text search, page commands, file-size
//! reduction, sanitising and passwords over pdf42-core; photo edits, annotations, perspective correction,
//! capture metadata and location removal over img42-core and scn42-core.
//!
//! Every call is stateless: bytes in, new bytes (or a reading) out. PDF coordinates are PDF points of the
//! unrotated page with the origin at the bottom left, as in `pdf_pages`; image coordinates are pixels with the
//! origin at the top left, after EXIF orientation.

use serde::Deserialize;

use crate::{core, invalid, Off42Error, Result};

fn engine<T>(result: std::result::Result<T, String>) -> Result<T> {
    core(result)
}

fn pdf(bytes: &[u8]) -> Result<pdf42_core::PdfDocument> {
    let doc = engine(pdf42_core::PdfDocument::open_bytes(bytes))?;
    if !doc.allows_changes() {
        return Err(Off42Error::Failed { message: "This PDF is read-only".into() });
    }
    Ok(doc)
}

fn saved(doc: &pdf42_core::PdfDocument) -> Result<Vec<u8>> {
    Ok(engine(doc.save_snapshot())?.0)
}

// MARK: - PDF forms

/// One fillable widget of a form field. A field shown in several places (or a radio group) has one entry per
/// widget, each with the field's name and value.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PdfFormWidget {
    /// Fully qualified field name ("person.name"); pass it to `pdf_set_form_fields`.
    pub name: String,
    /// "text", "choice", "multi-choice", "checkbox" or "radio".
    pub kind: String,
    /// Zero-based page.
    pub page: u32,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    /// Text; the chosen export value (multi-choice: comma separated); a button's state name or "Off".
    pub value: String,
    /// Choices' export values, or the state name that turns this checkbox / radio button on.
    pub options: Vec<String>,
    pub multiline: bool,
}

/// The form's fillable widgets (text, checkbox, radio, choice); signature and push-button fields are left out.
#[uniffi::export]
pub fn pdf_form_fields(bytes: Vec<u8>) -> Result<Vec<PdfFormWidget>> {
    let doc = engine(pdf42_core::PdfDocument::open_bytes(&bytes))?;
    Ok(doc
        .form_widgets()
        .into_iter()
        .map(|w| PdfFormWidget {
            name: w.name,
            kind: w.kind,
            page: w.page as u32,
            x0: w.rect[0],
            y0: w.rect[1],
            x1: w.rect[2],
            y1: w.rect[3],
            value: w.value,
            options: w.options,
            multiline: w.multiline,
        })
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PdfFieldValue {
    pub name: String,
    /// Text; a choice export value (multi-choice: comma separated); for a checkbox or radio button its "on"
    /// state from `PdfFormWidget.options`, or "Off".
    pub value: String,
}

/// Fills form fields and returns the saved PDF with regenerated appearances. All values are checked first:
/// an unknown field, a value that is not one of the choices or states, or text the form font cannot show
/// fails the whole call.
#[uniffi::export]
pub fn pdf_set_form_fields(bytes: Vec<u8>, values: Vec<PdfFieldValue>) -> Result<Vec<u8>> {
    if values.is_empty() {
        return Err(invalid("Enter at least one field value"));
    }
    let mut doc = pdf(&bytes)?;
    for v in &values {
        doc.set_form_value(&v.name, &v.value)
            .map_err(|e| invalid(format!("Field \"{}\": {e}", v.name)))?;
    }
    saved(&doc)
}

// MARK: - PDF search

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PdfRect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PdfSearchHit {
    /// Zero-based page.
    pub page: u32,
    /// One rectangle per line the match covers (PDF points, as `pdf_pages`).
    pub rects: Vec<PdfRect>,
    /// The match with up to 40 characters on each side ("…" where cut).
    pub snippet: String,
}

/// Finds `query` in the text of every page, including invisible scan text layers. White space in the query
/// matches any white space or line break on the page. At most 1000 hits.
#[uniffi::export]
pub fn pdf_search(bytes: Vec<u8>, query: String, match_case: bool) -> Result<Vec<PdfSearchHit>> {
    let hits = engine(pdf42_core::search_text(&bytes, &query, match_case))?;
    Ok(hits
        .into_iter()
        .map(|h| PdfSearchHit {
            page: h.page as u32,
            rects: h.rects.into_iter().map(|r| PdfRect { x0: r[0], y0: r[1], x1: r[2], y1: r[3] }).collect(),
            snippet: h.snippet,
        })
        .collect())
}

// MARK: - PDF pages

/// Reorders pages. `order` lists every current page index once, in the new order (new position → old index).
#[uniffi::export]
pub fn pdf_reorder_pages(bytes: Vec<u8>, order: Vec<u32>) -> Result<Vec<u8>> {
    let mut doc = pdf(&bytes)?;
    let order: Vec<usize> = order.into_iter().map(|i| i as usize).collect();
    doc.reorder_pages(&order).map_err(|e| if e.starts_with("The page order") { invalid(e) } else { Off42Error::classify(e) })?;
    saved(&doc)
}

/// Deletes the pages at `indices` (zero-based, any order). At least one page must remain.
#[uniffi::export]
pub fn pdf_delete_pages(bytes: Vec<u8>, indices: Vec<u32>) -> Result<Vec<u8>> {
    let mut doc = pdf(&bytes)?;
    let count = doc.page_count();
    if indices.is_empty() || indices.iter().any(|&i| i as usize >= count) {
        return Err(invalid(format!("Select pages between 0 and {}", count.saturating_sub(1))));
    }
    let indices: Vec<usize> = indices.into_iter().map(|i| i as usize).collect();
    doc.delete_pages(&indices).map_err(|e| if e == "cannot delete last page" { invalid("At least one page must remain") } else { Off42Error::classify(e) })?;
    saved(&doc)
}

/// Inserts all pages of `other` so its first page becomes page `at` (0 = at the start, the page count = at
/// the end). Form fields and bookmarks of `other` come along.
#[uniffi::export]
pub fn pdf_insert_pages(bytes: Vec<u8>, at: u32, other: Vec<u8>) -> Result<Vec<u8>> {
    let mut doc = pdf(&bytes)?;
    if at as usize > doc.page_count() {
        return Err(invalid(format!("Select a position between 0 and {}", doc.page_count())));
    }
    engine(doc.insert_pdf_bytes_at(at as usize, &other, "Inserted"))?;
    saved(&doc)
}

// MARK: - PDF compression, sanitising, password

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PdfCompressionLevel {
    /// Pictures at 100 dpi, JPEG quality 50.
    Smallest,
    /// 150 dpi, quality 62.
    Balanced,
    /// 220 dpi, quality 78.
    High,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PdfCompressed {
    /// The smaller PDF, or the original bytes when `reduced` is false.
    pub bytes: Vec<u8>,
    pub images_resampled: u32,
    pub reduced: bool,
}

/// Reduces the file size as PDF42 on the Mac does: pictures above the level's resolution are downsampled and
/// stored as JPEG, streams compressed, objects packed. Text and vector graphics are unchanged. Never returns a
/// bigger file. Password-protected and signed PDFs are refused.
#[uniffi::export]
pub fn pdf_compress(bytes: Vec<u8>, level: PdfCompressionLevel) -> Result<PdfCompressed> {
    let level = match level {
        PdfCompressionLevel::Smallest => pdf42_core::CompressionLevel::Smallest,
        PdfCompressionLevel::Balanced => pdf42_core::CompressionLevel::Balanced,
        PdfCompressionLevel::High => pdf42_core::CompressionLevel::High,
    };
    let result = engine(pdf42_core::compress_pdf(&bytes, level))?;
    Ok(PdfCompressed { bytes: result.bytes, images_resampled: result.images_resampled as u32, reduced: result.reduced })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct PdfSanitizeOptions {
    /// Document information, XMP metadata and the file identifier.
    pub metadata: bool,
    /// Document JavaScript, open and additional actions, JavaScript and Launch actions.
    pub javascript: bool,
    /// Attachments, private application data, thumbnails, XFA data, portfolio settings.
    pub hidden_data: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PdfSanitized {
    pub bytes: Vec<u8>,
    /// What was found and removed, as English labels: "earlier revisions", "document information",
    /// "XMP metadata", "JavaScript", "attachments", "private application data", "thumbnails", "XFA form data",
    /// "portfolio settings", "unused objects". Empty when the file had none of these.
    pub removed: Vec<String>,
}

/// Removes metadata, earlier revisions (always: the result is a single-revision rewrite), JavaScript and
/// hidden data. Password-protected and signed PDFs are refused.
#[uniffi::export]
pub fn pdf_sanitize(bytes: Vec<u8>, options: PdfSanitizeOptions) -> Result<PdfSanitized> {
    let options = pdf42_core::SanitizeOptions {
        metadata: options.metadata,
        javascript: options.javascript,
        hidden_data: options.hidden_data,
    };
    let (bytes, removed) = engine(pdf42_core::sanitize_pdf(&bytes, options))?;
    Ok(PdfSanitized { bytes, removed })
}

/// Protects the PDF with a password (AES-128; the same password opens it and allows changes). The password
/// is 1–32 printable ASCII characters. Already protected and signed PDFs are refused.
#[uniffi::export]
pub fn pdf_encrypt(bytes: Vec<u8>, password: String) -> Result<Vec<u8>> {
    if password.is_empty() || password.len() > 32 || !password.bytes().all(|b| (32..=126).contains(&b)) {
        return Err(invalid("Enter a password of 1–32 printable ASCII characters"));
    }
    let doc = pdf(&bytes)?;
    Ok(engine(doc.save_encrypted_snapshot(&password))?.0)
}

// MARK: - Images

fn image_error(e: img42_core::Error) -> Off42Error {
    match e {
        img42_core::Error::InvalidImage => invalid("Invalid image operation: check sizes, coordinates and values"),
        img42_core::Error::UnsupportedFormat => Off42Error::UnsupportedFormat { message: e.to_string() },
        other => Off42Error::Failed { message: other.to_string() },
    }
}

fn number(op: &serde_json::Value, key: &str, default: f64) -> Result<f64> {
    match op.get(key) {
        None | Some(serde_json::Value::Null) => Ok(default),
        Some(v) => v.as_f64().filter(|v| v.is_finite()).ok_or_else(|| invalid(format!("\"{key}\" must be a number"))),
    }
}

fn int(op: &serde_json::Value, key: &str, default: i64, range: std::ops::RangeInclusive<i64>) -> Result<i64> {
    let v = number(op, key, default as f64)?.round() as i64;
    if !range.contains(&v) {
        return Err(invalid(format!("\"{key}\" must be between {} and {}", range.start(), range.end())));
    }
    Ok(v)
}

fn rgb(op: &serde_json::Value, default: [u8; 3]) -> Result<[u8; 3]> {
    let Some(text) = op.get("color").and_then(|c| c.as_str()).filter(|c| !c.trim().is_empty()) else { return Ok(default) };
    let hex = text
        .trim()
        .strip_prefix('#')
        .filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| invalid(format!("Invalid colour {text}: use #RRGGBB")))?;
    let n = u32::from_str_radix(hex, 16).map_err(|_| invalid("Invalid colour"))?;
    Ok([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// Runs a scanner-core page operation (perspective, grayscale, black and white) on the picture.
fn via_scan(
    doc: &mut img42_core::ImageDocument,
    edit: impl FnOnce(&mut scn42_core::ScanDocument) -> std::result::Result<(), String>,
) -> Result<()> {
    let mut scan = scn42_core::ScanDocument::new();
    engine(scan.add_rgba(doc.width(), doc.height(), doc.pixels().to_vec()))
        .map_err(|_| invalid("The picture is too large for this operation (at most 10000 pixels a side)"))?;
    edit(&mut scan).map_err(|e| if e.contains("Invalid") || e.contains("Degenerate") { invalid(e) } else { Off42Error::Failed { message: e } })?;
    let page = &scan.pages()[0];
    doc.replace_rgba(page.width, page.height, page.pixels.to_vec()).map_err(image_error)
}

fn point_list(op: &serde_json::Value, key: &str) -> Result<Vec<(f64, f64)>> {
    let values: Vec<f64> = op
        .get(key)
        .and_then(|p| p.as_array())
        .ok_or_else(|| invalid(format!("\"{key}\" must be a list of numbers")))?
        .iter()
        .map(|v| v.as_f64().filter(|v| v.is_finite()).ok_or_else(|| invalid(format!("\"{key}\" must be a list of numbers"))))
        .collect::<Result<_>>()?;
    if values.len() % 2 != 0 || values.len() < 2 {
        return Err(invalid(format!("\"{key}\" must hold x, y pairs")));
    }
    Ok(values.chunks(2).map(|p| (p[0], p[1])).collect())
}

fn annotate(doc: &mut img42_core::ImageDocument, shapes: &[serde_json::Value]) -> Result<()> {
    let (w, h) = (doc.width(), doc.height());
    let clamp = |(x, y): (f64, f64)| (x.round().clamp(0.0, (w - 1) as f64) as u32, y.round().clamp(0.0, (h - 1) as f64) as u32);
    for shape in shapes {
        doc.discard_history();
        let kind = shape.get("kind").and_then(|k| k.as_str()).unwrap_or("");
        let colour = rgb(shape, [230, 40, 40])?;
        let rgba = [colour[0], colour[1], colour[2], 255];
        let stroke = int(shape, "stroke", 4, 1..=100)? as u32;
        let rect = || -> Result<(f64, f64, f64, f64)> {
            let (x, y) = (number(shape, "x", 0.0)?, number(shape, "y", 0.0)?);
            let (rw, rh) = (number(shape, "width", 0.0)?, number(shape, "height", 0.0)?);
            if rw <= 0.0 || rh <= 0.0 {
                return Err(invalid(format!("A {kind} needs a positive width and height")));
            }
            Ok((x, y, rw, rh))
        };
        match kind {
            "line" | "arrow" | "pen" => {
                let points = point_list(shape, "points")?;
                if points.len() < 2 && kind != "pen" {
                    return Err(invalid(format!("A {kind} needs two points")));
                }
                let mut strokes = vec![points.iter().map(|p| clamp(*p)).collect::<Vec<_>>()];
                if kind == "arrow" {
                    let (a, b) = (points[points.len() - 2], points[points.len() - 1]);
                    let angle = (b.1 - a.1).atan2(b.0 - a.0);
                    let head = (stroke as f64 * 4.0).max(12.0);
                    for side in [-1.0, 1.0] {
                        let t = angle + std::f64::consts::PI - side * 0.5;
                        strokes.push(vec![clamp(b), clamp((b.0 + head * t.cos(), b.1 + head * t.sin()))]);
                    }
                }
                for s in strokes {
                    doc.draw_stroke(&s, rgba, stroke).map_err(image_error)?;
                }
            }
            "box" => {
                let (x, y, rw, rh) = rect()?;
                let corners = [(x, y), (x + rw, y), (x + rw, y + rh), (x, y + rh), (x, y)];
                doc.draw_stroke(&corners.map(clamp), rgba, stroke).map_err(image_error)?;
            }
            "text" => {
                let text = shape.get("text").and_then(|t| t.as_str()).unwrap_or("");
                if text.trim().is_empty() {
                    return Err(invalid("Enter the text to draw"));
                }
                let (x, y) = clamp((number(shape, "x", 0.0)?, number(shape, "y", 0.0)?));
                let size = int(shape, "size", 32, 4..=512)? as u32;
                doc.draw_text(x, y, size, text, colour).map_err(|e| match e {
                    img42_core::Error::UnsupportedFormat => invalid("The text has characters the drawing font lacks"),
                    other => image_error(other),
                })?;
            }
            "blur" => {
                let (x, y, rw, rh) = rect()?;
                let (x0, y0) = clamp((x, y));
                let (x1, y1) = clamp((x + rw, y + rh));
                let radius = number(shape, "radius", 12.0)?;
                doc.blur_region(x0, y0, (x1 - x0).max(1), (y1 - y0).max(1), radius as f32).map_err(image_error)?;
            }
            other => return Err(invalid(format!("Unknown shape kind: {other:?} (use line, arrow, pen, box, text or blur)"))),
        }
    }
    Ok(())
}

fn apply_operation(doc: &mut img42_core::ImageDocument, op: &serde_json::Value) -> Result<()> {
    let name = op.get("op").and_then(|o| o.as_str()).ok_or_else(|| invalid("Each operation needs an \"op\""))?;
    let max = i64::from(img42_core::MAX_DIMENSION);
    match name {
        "crop" => {
            let (x, y) = (int(op, "x", 0, 0..=max)?, int(op, "y", 0, 0..=max)?);
            let (w, h) = (int(op, "width", 0, 1..=max)?, int(op, "height", 0, 1..=max)?);
            doc.crop(x as u32, y as u32, w as u32, h as u32).map_err(image_error)
        }
        "resize" => {
            let (mut w, mut h) = (int(op, "width", 0, 0..=max)? as u32, int(op, "height", 0, 0..=max)? as u32);
            match (w, h) {
                (0, 0) => return Err(invalid("Enter a width or a height")),
                (0, _) => w = ((doc.width() as f64 * h as f64 / doc.height() as f64).round() as u32).max(1),
                (_, 0) => h = ((doc.height() as f64 * w as f64 / doc.width() as f64).round() as u32).max(1),
                _ => {}
            }
            doc.resize_quality(w, h, "lanczos").map_err(image_error)
        }
        "adjust" => {
            let brightness = int(op, "brightness", 0, -100..=100)?;
            let contrast = int(op, "contrast", 0, -100..=100)?;
            let saturation = int(op, "saturation", 0, -100..=100)?;
            let warmth = int(op, "warmth", 0, -100..=100)?;
            if brightness != 0 || contrast != 0 || saturation != 0 {
                doc.adjust((brightness as f64 * 2.55).round() as i32, contrast as i32, saturation as i32).map_err(image_error)?;
            }
            if warmth != 0 {
                doc.develop(0, 100, warmth as i32, 0, 0, 0).map_err(image_error)?;
            }
            Ok(())
        }
        "filter" => match op.get("name").and_then(|n| n.as_str()).unwrap_or("") {
            "gray" => via_scan(doc, |s| s.document_cleanup(0, None)),
            "bw" => {
                let threshold = int(op, "threshold", 128, 1..=255)? as u8;
                via_scan(doc, |s| s.document_cleanup(0, Some(threshold)))
            }
            "sharpen" => {
                let amount = int(op, "amount", 60, 1..=100)? as i32;
                doc.develop(0, 100, 0, 0, 0, amount).map_err(image_error)
            }
            "color" => doc.adjust(0, 15, 40).map_err(image_error),
            other => Err(invalid(format!("Unknown filter: {other:?} (use gray, bw, sharpen or color)"))),
        },
        "perspective" => {
            let points = point_list(op, "points")?;
            if points.len() != 4 {
                return Err(invalid("Perspective correction needs four corners: top left, top right, bottom right, bottom left"));
            }
            let corners = [points[0], points[1], points[2], points[3]];
            let distance = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1);
            let mut w = int(op, "width", 0, 0..=10_000)? as u32;
            let mut h = int(op, "height", 0, 0..=10_000)? as u32;
            if w == 0 {
                w = (distance(corners[0], corners[1]).max(distance(corners[3], corners[2])).round() as u32).saturating_add(1);
            }
            if h == 0 {
                h = (distance(corners[0], corners[3]).max(distance(corners[1], corners[2])).round() as u32).saturating_add(1);
            }
            via_scan(doc, |s| s.perspective(0, corners, w.min(10_000), h.min(10_000)))
        }
        "annotate" => {
            let shapes = op.get("shapes").and_then(|s| s.as_array()).ok_or_else(|| invalid("\"shapes\" must be a list"))?;
            annotate(doc, shapes)
        }
        "rotate" | "rotate_left" | "flip" | "flip_vertical" => engine(suite42_app::office::apply_image_action(doc, name)),
        other => Err(invalid(format!("Unknown image operation: {other:?}"))),
    }
}

fn encode(doc: &mut img42_core::ImageDocument, source: &[u8], format: &str) -> Result<Vec<u8>> {
    let format = match format.trim().to_ascii_lowercase().as_str() {
        "" => match image::guess_format(source) {
            Ok(image::ImageFormat::Jpeg) => "jpeg".to_string(),
            Ok(image::ImageFormat::WebP) => "webp".to_string(),
            Ok(image::ImageFormat::Bmp) => "bmp".to_string(),
            Ok(image::ImageFormat::Gif) => "gif".to_string(),
            _ => "png".to_string(),
        },
        "jpg" => "jpeg".to_string(),
        other => other.to_string(),
    };
    if !suite42_app::office::RASTER_SAVE_FORMATS.contains(&format.as_str()) {
        return Err(Off42Error::UnsupportedFormat { message: format!("Unsupported image format: {format}") });
    }
    engine(suite42_app::office::image_encode(doc, &format, false))
}

fn open_image(bytes: &[u8]) -> Result<img42_core::ImageDocument> {
    img42_core::ImageDocument::open_raster_bytes(bytes).map_err(|e| match e {
        img42_core::Error::UnsupportedFormat => Off42Error::UnsupportedFormat { message: e.to_string() },
        other => Off42Error::Failed { message: other.to_string() },
    })
}

#[derive(Deserialize)]
#[serde(transparent)]
struct Operations(Vec<serde_json::Value>);

/// Applies a list of operations in order and encodes the result (`format` png, jpeg, webp, bmp or gif;
/// "" keeps the input's format). EXIF (except orientation, now applied), ICC profile and resolution are kept.
///
/// `operations_json` is a JSON array; pixel coordinates refer to the picture as it is at that step:
/// - `{"op":"crop","x":0,"y":0,"width":100,"height":80}`
/// - `{"op":"resize","width":800,"height":0}` (0 keeps the aspect ratio)
/// - `{"op":"adjust","brightness":0,"contrast":0,"saturation":0,"warmth":0}` (each −100…100)
/// - `{"op":"filter","name":"gray"}`, `"bw"` (with optional `"threshold"` 1–255, default 128), `"sharpen"`
///   (optional `"amount"` 1–100, default 60) or `"color"` (colour boost)
/// - `{"op":"perspective","points":[x,y, x,y, x,y, x,y],"width":0,"height":0}`: the four corners of the
///   document (top left, top right, bottom right, bottom left) become the whole picture; 0 sizes are taken
///   from the corners (SCN42 Edges)
/// - `{"op":"annotate","shapes":[…]}` (see `image_annotate`)
/// - `{"op":"rotate"}`, `"rotate_left"`, `"flip"`, `"flip_vertical"`
#[uniffi::export]
pub fn image_edit(bytes: Vec<u8>, operations_json: String, format: String) -> Result<Vec<u8>> {
    let Operations(operations) =
        serde_json::from_str(&operations_json).map_err(|e| invalid(format!("Invalid operation list: {e}")))?;
    if operations.is_empty() {
        return Err(invalid("Enter at least one operation"));
    }
    let mut doc = open_image(&bytes)?;
    for op in &operations {
        apply_operation(&mut doc, op)?;
        doc.discard_history();
    }
    encode(&mut doc, &bytes, &format)
}

/// Draws shapes on the picture and encodes it (`format` as in `image_edit`). `shapes_json` is a JSON array;
/// colours are "#RRGGBB" (default red), `stroke` is the line width in pixels (1–100, default 4):
/// - `{"kind":"arrow","points":[x0,y0,x1,y1]}`: the head is at the last point
/// - `{"kind":"line","points":[…]}`, `{"kind":"pen","points":[x,y,x,y,…]}` (freehand)
/// - `{"kind":"box","x":10,"y":10,"width":100,"height":50}` (outline)
/// - `{"kind":"text","x":10,"y":10,"text":"Note","size":32}` (top-left corner, Noto Sans; Latin, Cyrillic, Greek)
/// - `{"kind":"blur","x":10,"y":10,"width":100,"height":50,"radius":12}` (hides faces, numbers, addresses)
#[uniffi::export]
pub fn image_annotate(bytes: Vec<u8>, shapes_json: String, format: String) -> Result<Vec<u8>> {
    let Operations(shapes) = serde_json::from_str(&shapes_json).map_err(|e| invalid(format!("Invalid shape list: {e}")))?;
    if shapes.is_empty() {
        return Err(invalid("Enter at least one shape"));
    }
    let mut doc = open_image(&bytes)?;
    annotate(&mut doc, &shapes)?;
    encode(&mut doc, &bytes, &format)
}

/// What a photo says about itself (EXIF). Absent text is "", absent numbers are null.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ImageMetadata {
    /// Stored pixel size, before EXIF orientation.
    pub width: u32,
    pub height: u32,
    /// EXIF orientation 1–8 (1 when absent).
    pub orientation: u16,
    /// "YYYY-MM-DD HH:MM:SS" (DateTimeOriginal, else DateTime).
    pub date_taken: String,
    pub camera_make: String,
    pub camera_model: String,
    pub lens: String,
    pub software: String,
    /// Decimal degrees, north and east positive.
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    /// Metres above sea level.
    pub altitude: Option<f64>,
}

/// Reads the capture date, camera, lens and location of a JPEG, PNG, WebP, TIFF, GIF or BMP.
#[uniffi::export]
pub fn image_metadata(bytes: Vec<u8>) -> Result<ImageMetadata> {
    let m = img42_core::photo_metadata(&bytes).map_err(|e| match e {
        img42_core::Error::Decode(_) | img42_core::Error::Io(_) => Off42Error::UnsupportedFormat { message: format!("Unsupported image: {e}") },
        other => image_error(other),
    })?;
    Ok(ImageMetadata {
        width: m.width,
        height: m.height,
        orientation: m.orientation,
        date_taken: m.date_taken,
        camera_make: m.camera_make,
        camera_model: m.camera_model,
        lens: m.lens,
        software: m.software,
        latitude: m.latitude,
        longitude: m.longitude,
        altitude: m.altitude,
    })
}

/// Removes the location (EXIF GPS, and XMP packets with GPS values) from a JPEG, PNG, WebP or TIFF without
/// re-encoding the picture; every other byte stays. Returns the input unchanged when it has no location.
/// Other formats fail only if they carry a location.
#[uniffi::export]
pub fn image_strip_location(bytes: Vec<u8>) -> Result<Vec<u8>> {
    let (out, _) = img42_core::strip_location(&bytes).map_err(|e| match e {
        img42_core::Error::UnsupportedFormat => {
            Off42Error::UnsupportedFormat { message: "Removing the location from this image format is not supported".into() }
        }
        img42_core::Error::InvalidImage => Off42Error::Failed { message: "The image file is damaged".into() },
        other => image_error(other),
    })?;
    Ok(out)
}

#[cfg(test)]
#[path = "pdf_image_tests.rs"]
mod tests;
