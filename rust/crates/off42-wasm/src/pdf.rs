//! PDF: engine calls for the web editor that go beyond the shared office conversions. Logic lives in plain functions
//! (tested natively in this module); the JavaScript exports sit in the `js` submodule, which only builds for wasm32.
//! Each web app stream owns its module so parallel work does not touch `bindings.rs` or `lib.rs`.
//!
//! The web PDF editor keeps one `pdf42_core::PdfDocument` open per editor, addressed by a numeric handle, and edits it
//! with JSON commands (`pdf_command`); every command is one Undo step in the core's history. The page renders the
//! saved snapshot (`pdf_save`) with PDFium in its own worker.

use crate::Result;
use pdf42_core::{
    decorations::{DecorationKind, HeaderFooter, NumberFormat, PageNumbers, Watermark},
    AnnotationKind, AnnotationSelection, AnnotationStyle, ImageStamp, PageLabelStyle, PdfDocument, PdfOpenProbe,
    SignatureDraft,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

struct Open {
    next: u32,
    docs: HashMap<u32, PdfDocument>,
    drafts: HashMap<u32, SignatureDraft>,
}

fn open() -> std::sync::MutexGuard<'static, Open> {
    static OPEN: OnceLock<Mutex<Open>> = OnceLock::new();
    OPEN.get_or_init(|| Mutex::new(Open { next: 1, docs: HashMap::new(), drafts: HashMap::new() }))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn with_doc<T>(handle: u32, f: impl FnOnce(&mut PdfDocument) -> Result<T>) -> Result<T> {
    let mut all = open();
    let doc = all.docs.get_mut(&handle).ok_or("This PDF is no longer open in the engine; open it again.")?;
    f(doc)
}

fn keep(doc: PdfDocument) -> Result<u32> {
    let mut all = open();
    if all.docs.len() >= 32 {
        return Err("Too many open PDFs: close one first".into());
    }
    let id = all.next;
    all.next = all.next.checked_add(1).ok_or("Too many PDFs")?;
    all.docs.insert(id, doc);
    Ok(id)
}

/// Opens PDF bytes; `{"handle": n}`, or `{"password": true}` when the file needs a password that was not given or
/// did not match (`"wrong": true` after a password was tried).
pub fn pdf_open(bytes: &[u8], password: &str) -> Result<String> {
    let doc = if password.is_empty() {
        // Signed PDFs open read-only (their bytes are kept as they are, so the signatures stay valid).
        let probe = PdfDocument::probe_open_bytes(bytes).or_else(|error| {
            PdfDocument::probe_view_bytes(std::sync::Arc::from(bytes)).map_err(|_| error)
        })?;
        match probe {
            PdfOpenProbe::Ready(doc) => doc,
            PdfOpenProbe::PasswordRequired => return Ok(json!({ "password": true }).to_string()),
        }
    } else {
        match PdfDocument::try_open_with_password_bytes(bytes, password)? {
            Some(doc) => doc,
            None => return Ok(json!({ "password": true, "wrong": true }).to_string()),
        }
    };
    Ok(json!({ "handle": keep(doc)? }).to_string())
}

pub fn pdf_close(handle: u32) {
    open().docs.remove(&handle);
}

fn selection_id(s: AnnotationSelection) -> String {
    match s {
        AnnotationSelection::New(i) => format!("n{i}"),
        AnnotationSelection::Existing((object, generation)) => format!("e{object}_{generation}"),
    }
}

fn parse_selection(id: &str) -> Result<AnnotationSelection> {
    let bad = || "Invalid annotation id".to_string();
    if let Some(i) = id.strip_prefix('n') {
        return Ok(AnnotationSelection::New(i.parse().map_err(|_| bad())?));
    }
    let rest = id.strip_prefix('e').ok_or_else(bad)?;
    let (object, generation) = rest.split_once('_').ok_or_else(bad)?;
    Ok(AnnotationSelection::Existing((object.parse().map_err(|_| bad())?, generation.parse().map_err(|_| bad())?)))
}

fn style_json(style: Option<AnnotationStyle>) -> Value {
    style.map_or(Value::Null, |s| json!({ "stroke": s.stroke, "width": s.width, "fill": s.fill }))
}

/// Everything the editor shows besides the pages' pixels, as JSON.
pub fn pdf_state(handle: u32) -> Result<String> {
    with_doc(handle, |doc| state_json(doc).map(|v| v.to_string()))
}

fn state_json(doc: &PdfDocument) -> Result<Value> {
    let pages = (0..doc.page_count())
        .map(|i| Ok(json!({ "box": doc.page_box(i)?, "rotation": doc.rotation(i)? })))
        .collect::<Result<Vec<_>>>()?;
    let metadata: serde_json::Map<String, Value> = ["Title", "Author", "Subject", "Keywords", "Creator", "Producer"]
        .iter()
        .filter_map(|k| doc.metadata(k).ok().flatten().map(|v| (k.to_string(), Value::String(v))))
        .collect();
    let widgets: Vec<Value> = doc
        .form_widgets()
        .into_iter()
        .map(|w| {
            json!({ "name": w.name, "kind": w.kind, "page": w.page, "rect": w.rect, "value": w.value,
                "options": w.options, "multiline": w.multiline })
        })
        .collect();
    Ok(json!({
        "pages": pages,
        "current": doc.current(),
        "canUndo": doc.can_undo(), "canRedo": doc.can_redo(), "dirty": doc.is_dirty(),
        "editable": doc.allows_changes() && doc.signature_source().is_none(),
        "signed": doc.signature_source().is_some(),
        "canReorder": doc.can_reorder(), "canRestructure": doc.can_restructure(), "canRedact": doc.can_redact(),
        "protected": doc.was_password_protected(),
        "metadata": metadata,
        "bookmarks": doc.bookmarks().unwrap_or_default(),
        "attachments": doc.attachments().unwrap_or_default(),
        "formFields": doc.form_fields().into_iter().map(|(name, kind, value)| json!({"name": name, "kind": kind, "value": value})).collect::<Vec<_>>(),
        "widgets": widgets,
        "pageLabels": doc.page_labels().ok().flatten(),
        "decorations": {
            "watermark": doc.has_decorations(DecorationKind::Watermark),
            "pageNumbers": doc.has_decorations(DecorationKind::PageNumber),
            "headerFooter": doc.has_decorations(DecorationKind::HeaderFooter),
        },
    }))
}

/// The annotations on a page (for selection boxes), as JSON.
pub fn pdf_annotations(handle: u32, page: usize) -> Result<String> {
    with_doc(handle, |doc| {
        let list = doc.annotation_list(page)?;
        Ok(Value::Array(
            list.into_iter()
                .map(|a| {
                    json!({ "id": selection_id(a.selection), "subtype": a.subtype, "rect": a.rect, "contents": a.contents,
                        "new": a.new, "image": a.image, "style": style_json(a.style) })
                })
                .collect(),
        )
        .to_string())
    })
}

fn get<'a>(v: &'a Value, key: &str) -> Result<&'a Value> {
    v.get(key).ok_or_else(|| format!("Missing \"{key}\""))
}
fn num(v: &Value, key: &str) -> Result<f64> {
    get(v, key)?.as_f64().filter(|x| x.is_finite()).ok_or_else(|| format!("\"{key}\" must be a number"))
}
fn index(v: &Value, key: &str) -> Result<usize> {
    get(v, key)?
        .as_u64()
        .and_then(|x| usize::try_from(x).ok())
        .ok_or_else(|| format!("\"{key}\" must be a page index"))
}
fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}
fn rect(v: &Value, key: &str) -> Result<[f64; 4]> {
    let a = get(v, key)?.as_array().filter(|a| a.len() == 4).ok_or_else(|| format!("\"{key}\" must be [x0, y0, x1, y1]"))?;
    let mut r = [0.0; 4];
    for (i, x) in a.iter().enumerate() {
        r[i] = x.as_f64().filter(|x| x.is_finite()).ok_or("Invalid rectangle")?;
    }
    Ok(r)
}
fn indices(v: &Value, key: &str, count: usize) -> Result<Vec<usize>> {
    match v.get(key) {
        None | Some(Value::Null) => Ok((0..count).collect()),
        Some(Value::Array(a)) => a
            .iter()
            .map(|x| {
                x.as_u64()
                    .and_then(|x| usize::try_from(x).ok())
                    .ok_or_else(|| "Invalid page list".to_string())
            })
            .collect(),
        _ => Err("Invalid page list".into()),
    }
}
fn colour3(v: &Value) -> Option<[f64; 3]> {
    let a = v.as_array().filter(|a| a.len() == 3)?;
    Some([a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?])
}
fn colour_bytes(v: &Value, key: &str, default: [u8; 3]) -> [u8; 3] {
    v.get(key).and_then(colour3).map(|c| c.map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8)).unwrap_or(default)
}
fn style(v: &Value) -> Result<Option<AnnotationStyle>> {
    match v.get("style") {
        None | Some(Value::Null) => Ok(None),
        Some(s) => Ok(Some(AnnotationStyle {
            stroke: s.get("stroke").and_then(colour3).ok_or("Invalid annotation colour")?,
            width: num(s, "width")?,
            fill: s.get("fill").and_then(colour3),
        })),
    }
}
fn kind(name: &str) -> Result<AnnotationKind> {
    Ok(match name {
        "rectangle" => AnnotationKind::Rectangle,
        "ellipse" => AnnotationKind::Ellipse,
        "line" => AnnotationKind::Line,
        "ink" => AnnotationKind::Ink,
        "highlight" => AnnotationKind::Highlight,
        "underline" => AnnotationKind::Underline,
        "strikeout" => AnnotationKind::StrikeOut,
        "note" => AnnotationKind::Note,
        "freetext" => AnnotationKind::FreeText,
        "stamp" => AnnotationKind::Stamp,
        "link" => AnnotationKind::Link,
        _ => return Err(format!("Unknown annotation kind {name}")),
    })
}

/// Applies one editing command (JSON `{"op": …}`; binary payloads such as images or PDFs in `data`) as one Undo
/// step; returns `{"state": …, "result": …}`.
pub fn pdf_command(handle: u32, request: &str, data: &[u8]) -> Result<String> {
    let c: Value = serde_json::from_str(request).map_err(|e| format!("Invalid command: {e}"))?;
    with_doc(handle, |doc| {
        let result = command(doc, &c, data)?;
        Ok(json!({ "state": state_json(doc)?, "result": result }).to_string())
    })
}

fn command(doc: &mut PdfDocument, c: &Value, data: &[u8]) -> Result<Value> {
    let op = text(c, "op");
    let page = || index(c, "page");
    let id = || parse_selection(text(c, "id"));
    Ok(match op {
        "undo" => json!(doc.undo()),
        "redo" => json!(doc.redo()),
        "select" => {
            doc.select(page()?)?;
            Value::Null
        }
        "rotate" => {
            let degrees = c.get("degrees").and_then(Value::as_i64).unwrap_or(90);
            let targets = match c.get("pages") {
                None | Some(Value::Null) => vec![page()?],
                Some(_) => {
                    let list = indices(c, "pages", 0)?;
                    if list.is_empty() { vec![page()?] } else { list }
                }
            };
            for i in targets {
                doc.rotate(i, degrees)?;
            }
            Value::Null
        }
        "crop" => {
            doc.crop_page(page()?, rect(c, "rect")?)?;
            Value::Null
        }
        "insertBlank" => {
            doc.insert_blank_after(index(c, "after")?)?;
            Value::Null
        }
        "deletePage" => {
            doc.delete(page()?)?;
            Value::Null
        }
        "movePage" => {
            doc.move_page(index(c, "from")?, index(c, "to")?)?;
            Value::Null
        }
        "insertPdf" => {
            doc.insert_pdf_bytes_after(index(c, "after")?, data, text(c, "name"))?;
            Value::Null
        }
        "annotate" => {
            let s = doc.add_styled_annotation(page()?, kind(text(c, "kind"))?, rect(c, "rect")?, text(c, "text"), style(c)?)?;
            json!(selection_id(s))
        }
        "ink" => {
            let points = get(c, "points")?
                .as_array()
                .ok_or("Invalid ink points")?
                .iter()
                .map(|p| {
                    let p = p.as_array().filter(|p| p.len() == 2).ok_or("Invalid ink point")?;
                    Ok([p[0].as_f64().ok_or("Invalid ink point")?, p[1].as_f64().ok_or("Invalid ink point")?])
                })
                .collect::<Result<Vec<_>>>()?;
            json!(selection_id(doc.add_styled_ink(page()?, &points, style(c)?)?))
        }
        "markup" => {
            let quads = get(c, "quads")?
                .as_array()
                .ok_or("Invalid text quads")?
                .iter()
                .map(|q| rect(&json!({ "q": q }), "q"))
                .collect::<Result<Vec<_>>>()?;
            json!(selection_id(doc.add_styled_text_markup(page()?, kind(text(c, "kind"))?, &quads, style(c)?)?))
        }
        "moveAnnotation" => {
            doc.move_annotation(id()?, [num(c, "dx")?, num(c, "dy")?])?;
            Value::Null
        }
        "resizeAnnotation" => {
            doc.set_annotation_rect(id()?, rect(c, "rect")?)?;
            Value::Null
        }
        "styleAnnotation" => {
            doc.set_annotation_style(id()?, style(c)?.ok_or("Missing style")?)?;
            Value::Null
        }
        "deleteAnnotation" => {
            doc.delete_annotation(id()?)?;
            Value::Null
        }
        "noteText" => {
            doc.set_note_text(id()?, text(c, "text"))?;
            Value::Null
        }
        "imageStamp" => {
            let (width, height) = (num(c, "width")? as u32, num(c, "height")? as u32);
            if width == 0 || height == 0 || width > 8192 || height > 8192 || data.len() != width as usize * height as usize * 4 {
                return Err("Stamp image must be RGBA pixels of the given size (up to 8192 px)".into());
            }
            let page = page()?;
            doc.add_image_stamp(page, rect(c, "rect")?, ImageStamp { width, height, rgba: data.into() })?;
            // The new stamp is the last annotation added in this session.
            let list = doc.annotation_list(page)?;
            json!(list.iter().rev().find(|a| a.new).map(|a| selection_id(a.selection)))
        }
        "formValue" => {
            doc.set_form_value(text(c, "name"), text(c, "value"))?;
            Value::Null
        }
        "watermark" => {
            let pages = indices(c, "pages", doc.page_count())?;
            let defaults = Watermark::default();
            doc.add_watermark(
                &pages,
                Watermark {
                    text: c.get("text").and_then(Value::as_str).unwrap_or(&defaults.text).to_owned(),
                    image: None,
                    size: c.get("size").and_then(Value::as_f64).unwrap_or(defaults.size),
                    color: colour_bytes(c, "color", defaults.color),
                    opacity: c.get("opacity").and_then(Value::as_f64).unwrap_or(defaults.opacity),
                    degrees: c.get("degrees").and_then(Value::as_f64).unwrap_or(defaults.degrees),
                },
            )?;
            Value::Null
        }
        "headerFooter" => {
            let pages = indices(c, "pages", doc.page_count())?;
            let mut spec = HeaderFooter::default();
            if let Some(texts) = c.get("texts").and_then(Value::as_array) {
                for (slot, t) in spec.texts.iter_mut().zip(texts) {
                    *slot = t.as_str().unwrap_or("").to_owned();
                }
            }
            spec.size = c.get("size").and_then(Value::as_f64).unwrap_or(spec.size);
            spec.color = colour_bytes(c, "color", spec.color);
            spec.horizontal = c.get("horizontal").and_then(Value::as_f64).unwrap_or(spec.horizontal);
            spec.vertical = c.get("vertical").and_then(Value::as_f64).unwrap_or(spec.vertical);
            spec.bates_prefix = text(c, "batesPrefix").to_owned();
            spec.bates_suffix = text(c, "batesSuffix").to_owned();
            spec.bates_start = c.get("batesStart").and_then(Value::as_u64).unwrap_or(1);
            spec.date = text(c, "date").to_owned();
            spec.file_name = text(c, "fileName").to_owned();
            json!(doc.add_header_footer(&pages, &spec)?)
        }
        "pageNumbers" => {
            let pages = indices(c, "pages", doc.page_count())?;
            let slot = match c.get("slot") {
                None | Some(Value::Null) => 4,
                Some(v) => v
                    .as_u64()
                    .and_then(|x| usize::try_from(x).ok())
                    .ok_or("Invalid page number slot")?,
            };
            doc.add_page_numbers(
                &pages,
                &PageNumbers {
                    slot,
                    start: c.get("start").and_then(Value::as_u64).unwrap_or(1),
                    skip_first: c.get("skipFirst").and_then(Value::as_bool).unwrap_or(false),
                    format: match text(c, "format") {
                        "pageOfTotal" => NumberFormat::PageOfTotal,
                        "dashes" => NumberFormat::Dashes,
                        _ => NumberFormat::Plain,
                    },
                    size: c.get("size").and_then(Value::as_f64).unwrap_or(10.0),
                    margin: c.get("margin").and_then(Value::as_f64).unwrap_or(28.0),
                },
            )?;
            Value::Null
        }
        "removeDecorations" => {
            let kinds: Vec<DecorationKind> = get(c, "kinds")?
                .as_array()
                .ok_or("Invalid decoration kinds")?
                .iter()
                .filter_map(|k| match k.as_str()? {
                    "watermark" => Some(DecorationKind::Watermark),
                    "pageNumbers" => Some(DecorationKind::PageNumber),
                    "headerFooter" => Some(DecorationKind::HeaderFooter),
                    _ => None,
                })
                .collect();
            doc.remove_decorations(&kinds);
            Value::Null
        }
        "bookmarkAdd" => {
            if let Some(p) = c.get("page").and_then(Value::as_u64) {
                let p = usize::try_from(p).map_err(|_| "Invalid page index")?;
                doc.select(p)?;
            }
            match c.get("parent").and_then(Value::as_u64) {
                Some(parent) => {
                    let parent = usize::try_from(parent).map_err(|_| "Invalid parent bookmark")?;
                    doc.add_child_bookmark(parent, text(c, "title"))?
                }
                None => doc.add_bookmark(text(c, "title"))?,
            }
            Value::Null
        }
        "bookmarkRename" => {
            doc.rename_bookmark(index(c, "index")?, text(c, "title"))?;
            Value::Null
        }
        "bookmarkDelete" => {
            doc.delete_bookmark(index(c, "index")?)?;
            Value::Null
        }
        "bookmarkMove" => {
            doc.move_bookmark(index(c, "from")?, index(c, "to")?)?;
            Value::Null
        }
        "bookmarkGo" => {
            doc.select_bookmark(index(c, "index")?)?;
            json!(doc.current())
        }
        "attachmentAdd" => {
            doc.add_attachment_bytes(text(c, "name"), data)?;
            Value::Null
        }
        "attachmentDelete" => {
            doc.delete_attachment(text(c, "name"))?;
            Value::Null
        }
        "metadata" => {
            let values: Vec<(String, String)> = get(c, "values")?
                .as_object()
                .ok_or("Invalid metadata")?
                .iter()
                .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_owned()))
                .collect();
            doc.set_metadata(&values)?;
            Value::Null
        }
        "pageLabels" => {
            let style = match text(c, "style") {
                "upperRoman" => PageLabelStyle::UpperRoman,
                "lowerRoman" => PageLabelStyle::LowerRoman,
                "upperLetters" => PageLabelStyle::UpperLetters,
                "lowerLetters" => PageLabelStyle::LowerLetters,
                "prefixOnly" => PageLabelStyle::PrefixOnly,
                _ => PageLabelStyle::Decimal,
            };
            doc.set_page_labels(index(c, "first")?, index(c, "last")?, style, text(c, "prefix"), c.get("start").and_then(Value::as_i64).unwrap_or(1))?;
            Value::Null
        }
        "clearPageLabels" => {
            doc.clear_page_labels();
            Value::Null
        }
        "redact" => {
            let r = rect(c, "rect")?;
            doc.redact_raster(
                page()?,
                num(c, "width")? as u32,
                num(c, "height")? as u32,
                data,
                [r[0].max(0.0) as u32, r[1].max(0.0) as u32, r[2].max(0.0) as u32, r[3].max(0.0) as u32],
            )?;
            Value::Null
        }
        "compress" => {
            doc.compress_streams();
            Value::Null
        }
        _ => return Err(format!("Unknown PDF command {op}")),
    })
}

/// The edited PDF; `mark_saved` after a download makes the editor clean.
pub fn pdf_save(handle: u32, mark_saved: bool) -> Result<Vec<u8>> {
    with_doc(handle, |doc| {
        let (bytes, state) = doc.save_snapshot()?;
        if mark_saved {
            doc.mark_saved_snapshot(state);
        }
        Ok(bytes)
    })
}

/// The edited PDF encrypted with a password (AES); the open document stays unencrypted.
pub fn pdf_save_encrypted(handle: u32, password: &str) -> Result<Vec<u8>> {
    with_doc(handle, |doc| Ok(doc.save_encrypted_snapshot(password)?.0))
}

/// A new PDF with the given pages (JSON array of indices, in order).
pub fn pdf_extract(handle: u32, pages: &str) -> Result<Vec<u8>> {
    let pages: Vec<usize> = serde_json::from_str(pages).map_err(|e| format!("Invalid page list: {e}"))?;
    with_doc(handle, |doc| doc.prepare_page_extraction()?.extract(&pages))
}

/// The bytes of an embedded file.
pub fn pdf_attachment(handle: u32, name: &str) -> Result<Vec<u8>> {
    with_doc(handle, |doc| doc.attachment_bytes(name))
}

/// Combines PDFs into one: `data` holds the files back to back, `parts` their `[{"name", "length"}]` in order.
pub fn pdf_merge(data: &[u8], parts: &str) -> Result<Vec<u8>> {
    let parts: Vec<Value> = serde_json::from_str(parts).map_err(|e| format!("Invalid file list: {e}"))?;
    let mut inputs = Vec::new();
    let mut at = 0usize;
    for part in &parts {
        let length = part
            .get("length")
            .and_then(Value::as_u64)
            .and_then(|x| usize::try_from(x).ok())
            .ok_or("Invalid file length")?;
        let end = at.checked_add(length).filter(|e| *e <= data.len()).ok_or("File list does not match the data")?;
        inputs.push((part.get("name").and_then(Value::as_str).unwrap_or("PDF"), &data[at..end]));
        at = end;
    }
    if at != data.len() {
        return Err("File list does not match the data".into());
    }
    pdf42_core::merge_bytes(&inputs)
}

/// Starts a certificate signature on `page`: returns `{"draft": n}`; `pdf_sign_bytes` gives the bytes to sign and
/// `pdf_sign_finish` embeds the CMS signature and returns the signed PDF.
pub fn pdf_sign_prepare(handle: u32, request: &str) -> Result<String> {
    let c: Value = serde_json::from_str(request).map_err(|e| format!("Invalid request: {e}"))?;
    let draft = with_doc(handle, |doc| {
        if let Some(p) = c.get("page").and_then(Value::as_u64) {
            let p = usize::try_from(p).map_err(|_| "Invalid page index")?;
            doc.select(p)?;
        }
        let visible = c.get("visible").and_then(Value::as_bool).unwrap_or(false);
        doc.capture_signature(visible, text(&c, "reason"))?.prepare(text(&c, "subject"), text(&c, "pdfDate"), text(&c, "displayedDate"))
    })?;
    let mut all = open();
    if all.drafts.len() >= 16 {
        return Err("Too many open signature drafts".into());
    }
    let id = all.next;
    all.next = all.next.checked_add(1).ok_or("Too many PDFs")?;
    all.drafts.insert(id, draft);
    Ok(json!({ "draft": id }).to_string())
}

/// Discards a prepared signature draft without finishing it.
pub fn pdf_sign_cancel(draft: u32) {
    open().drafts.remove(&draft);
}

/// The byte ranges a signature covers, concatenated (what the CMS message digest is computed over).
pub fn pdf_sign_bytes(draft: u32) -> Result<Vec<u8>> {
    let all = open();
    let draft = all.drafts.get(&draft).ok_or("Signature draft expired")?;
    Ok(draft.signed_bytes().concat())
}

/// Embeds a DER CMS SignedData and returns the signed PDF (the draft is consumed).
pub fn pdf_sign_finish(draft: u32, cms: &[u8]) -> Result<Vec<u8>> {
    let draft = open().drafts.remove(&draft).ok_or("Signature draft expired")?;
    draft.finish(cms)
}

#[cfg(target_arch = "wasm32")]
mod js {
    use wasm_bindgen::prelude::*;
    type JsResult<T> = std::result::Result<T, JsError>;
    fn js<T>(result: crate::Result<T>) -> JsResult<T> {
        result.map_err(|e| JsError::new(&e))
    }

    #[wasm_bindgen(js_name = pdfOpen)]
    pub fn pdf_open(bytes: &[u8], password: &str) -> JsResult<String> {
        js(super::pdf_open(bytes, password))
    }
    #[wasm_bindgen(js_name = pdfClose)]
    pub fn pdf_close(handle: u32) {
        super::pdf_close(handle)
    }
    #[wasm_bindgen(js_name = pdfState)]
    pub fn pdf_state(handle: u32) -> JsResult<String> {
        js(super::pdf_state(handle))
    }
    #[wasm_bindgen(js_name = pdfAnnotations)]
    pub fn pdf_annotations(handle: u32, page: usize) -> JsResult<String> {
        js(super::pdf_annotations(handle, page))
    }
    #[wasm_bindgen(js_name = pdfCommand)]
    pub fn pdf_command(handle: u32, request: &str, data: &[u8]) -> JsResult<String> {
        js(super::pdf_command(handle, request, data))
    }
    #[wasm_bindgen(js_name = pdfSave)]
    pub fn pdf_save(handle: u32, mark_saved: bool) -> JsResult<Vec<u8>> {
        js(super::pdf_save(handle, mark_saved))
    }
    #[wasm_bindgen(js_name = pdfSaveEncrypted)]
    pub fn pdf_save_encrypted(handle: u32, password: &str) -> JsResult<Vec<u8>> {
        js(super::pdf_save_encrypted(handle, password))
    }
    #[wasm_bindgen(js_name = pdfExtract)]
    pub fn pdf_extract(handle: u32, pages: &str) -> JsResult<Vec<u8>> {
        js(super::pdf_extract(handle, pages))
    }
    #[wasm_bindgen(js_name = pdfAttachment)]
    pub fn pdf_attachment(handle: u32, name: &str) -> JsResult<Vec<u8>> {
        js(super::pdf_attachment(handle, name))
    }
    #[wasm_bindgen(js_name = pdfMerge)]
    pub fn pdf_merge(data: &[u8], parts: &str) -> JsResult<Vec<u8>> {
        js(super::pdf_merge(data, parts))
    }
    #[wasm_bindgen(js_name = pdfSignPrepare)]
    pub fn pdf_sign_prepare(handle: u32, request: &str) -> JsResult<String> {
        js(super::pdf_sign_prepare(handle, request))
    }
    #[wasm_bindgen(js_name = pdfSignBytes)]
    pub fn pdf_sign_bytes(draft: u32) -> JsResult<Vec<u8>> {
        js(super::pdf_sign_bytes(draft))
    }
    #[wasm_bindgen(js_name = pdfSignFinish)]
    pub fn pdf_sign_finish(draft: u32, cms: &[u8]) -> JsResult<Vec<u8>> {
        js(super::pdf_sign_finish(draft, cms))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pdf(pages: usize) -> Vec<u8> {
        use lopdf::{dictionary, Document, Object, Stream};
        let mut doc = Document::with_version("1.7");
        let pages_id = doc.new_object_id();
        let kids: Vec<Object> = (0..pages)
            .map(|i| {
                let content = doc.add_object(Stream::new(dictionary! {}, format!("0 0 1 rg {} 100 50 50 re f", 50 + i * 60).into_bytes()));
                doc.add_object(dictionary! {"Type"=>"Page","Parent"=>pages_id,"MediaBox"=>vec![0.into(),0.into(),612.into(),792.into()],"Contents"=>content,"Resources"=>dictionary!{}})
                    .into()
            })
            .collect();
        doc.objects.insert(pages_id, Object::Dictionary(dictionary! {"Type"=>"Pages","Kids"=>kids,"Count"=>pages as i64}));
        let catalog = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages_id});
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    fn handle(bytes: &[u8]) -> u32 {
        let v: Value = serde_json::from_str(&pdf_open(bytes, "").unwrap()).unwrap();
        v["handle"].as_u64().unwrap() as u32
    }

    fn run(h: u32, c: Value) -> Value {
        run_with(h, c, &[])
    }
    fn run_with(h: u32, c: Value, data: &[u8]) -> Value {
        serde_json::from_str(&pdf_command(h, &c.to_string(), data).unwrap()).unwrap()
    }

    fn reopen(h: u32) -> u32 {
        handle(&pdf_save(h, false).unwrap())
    }

    #[test]
    fn opens_reports_state_and_saves_through_a_handle() {
        let h = handle(&pdf(3));
        let state: Value = serde_json::from_str(&pdf_state(h).unwrap()).unwrap();
        assert_eq!(state["pages"].as_array().unwrap().len(), 3);
        assert_eq!(state["pages"][0]["box"], json!([0.0, 0.0, 612.0, 792.0]));
        assert_eq!(state["editable"], true);
        assert_eq!(state["canUndo"], false);
        assert!(pdf_save(h, true).unwrap().starts_with(b"%PDF"));
        pdf_close(h);
        assert!(pdf_state(h).is_err());
        assert!(pdf_open(b"nope", "").is_err());
    }

    #[test]
    fn page_commands_undo_redo_and_survive_a_save() {
        let h = handle(&pdf(3));
        run(h, json!({"op": "rotate", "page": 1, "degrees": 90}));
        run(h, json!({"op": "insertBlank", "after": 2}));
        let s = run(h, json!({"op": "movePage", "from": 0, "to": 2}));
        assert_eq!(s["state"]["pages"].as_array().unwrap().len(), 4);
        assert_eq!(s["state"]["pages"][0]["rotation"], 90);
        let s = run(h, json!({"op": "deletePage", "page": 3}));
        assert_eq!(s["state"]["pages"].as_array().unwrap().len(), 3);
        run(h, json!({"op": "crop", "page": 1, "rect": [10, 10, 300, 400]}));
        let s = run(h, json!({"op": "undo"}));
        assert_eq!(s["state"]["pages"][1]["box"], json!([0.0, 0.0, 612.0, 792.0]));
        let s = run(h, json!({"op": "redo"}));
        assert_eq!(s["state"]["pages"][1]["box"], json!([10.0, 10.0, 300.0, 400.0]));
        let r = reopen(h);
        let state: Value = serde_json::from_str(&pdf_state(r).unwrap()).unwrap();
        assert_eq!(state["pages"].as_array().unwrap().len(), 3);
        assert_eq!(state["pages"][0]["rotation"], 90);
        let one = pdf_extract(h, "[0, 2]").unwrap();
        let e: Value = serde_json::from_str(&pdf_state(handle(&one)).unwrap()).unwrap();
        assert_eq!(e["pages"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn annotations_move_resize_restyle_delete_and_reopen() {
        let h = handle(&pdf(1));
        let style = json!({"stroke": [0, 0, 1], "width": 3, "fill": null});
        let id = run(h, json!({"op": "annotate", "page": 0, "kind": "rectangle", "rect": [100, 100, 200, 200], "style": style}))["result"].clone();
        assert_eq!(id, "n0");
        run(h, json!({"op": "annotate", "page": 0, "kind": "freetext", "rect": [300, 300, 450, 340], "text": "Hello"}));
        run(h, json!({"op": "annotate", "page": 0, "kind": "note", "rect": [50, 700, 70, 720], "text": "A note"}));
        run(h, json!({"op": "ink", "page": 0, "points": [[10, 10], [40, 60], [80, 20]], "style": style}));
        run(h, json!({"op": "markup", "page": 0, "kind": "highlight", "quads": [[100, 500, 300, 512]]}));
        run(h, json!({"op": "annotate", "page": 0, "kind": "line", "rect": [10, 400, 200, 420]}));
        run(h, json!({"op": "moveAnnotation", "id": "n0", "dx": 10, "dy": -10}));
        run(h, json!({"op": "resizeAnnotation", "id": "n0", "rect": [110, 90, 260, 240]}));
        run(h, json!({"op": "styleAnnotation", "id": "n0", "style": {"stroke": [1, 0, 0], "width": 1, "fill": [1, 1, 1]}}));
        run(h, json!({"op": "noteText", "id": "n2", "text": "Changed"}));
        let list: Value = serde_json::from_str(&pdf_annotations(h, 0).unwrap()).unwrap();
        assert_eq!(list.as_array().unwrap().len(), 6);
        assert_eq!(list[0]["rect"], json!([110.0, 90.0, 260.0, 240.0]));
        assert_eq!(list[2]["contents"], "Changed");
        run(h, json!({"op": "deleteAnnotation", "id": "n5"}));
        let r = reopen(h);
        let list: Value = serde_json::from_str(&pdf_annotations(r, 0).unwrap()).unwrap();
        assert_eq!(list.as_array().unwrap().len(), 5);
        let existing = list[0]["id"].as_str().unwrap().to_owned();
        assert!(existing.starts_with('e'));
        // Annotations from the file move and delete too.
        run(r, json!({"op": "moveAnnotation", "id": existing, "dx": 5, "dy": 5}));
        run(r, json!({"op": "deleteAnnotation", "id": existing}));
        let list: Value = serde_json::from_str(&pdf_annotations(r, 0).unwrap()).unwrap();
        assert_eq!(list.as_array().unwrap().len(), 4);
        assert!(pdf_command(r, &json!({"op": "annotate", "page": 0, "kind": "nope", "rect": [0, 0, 9, 9]}).to_string(), &[]).is_err());
    }

    #[test]
    fn image_stamps_are_placed_resized_and_kept() {
        let h = handle(&pdf(1));
        let rgba: Vec<u8> = (0..8 * 4).flat_map(|i| [200, 20, (i % 255) as u8, 255]).collect();
        let s = run_with(h, json!({"op": "imageStamp", "page": 0, "rect": [100, 100, 260, 140], "width": 8, "height": 4}), &rgba);
        let id = s["result"].as_str().unwrap().to_owned();
        let list: Value = serde_json::from_str(&pdf_annotations(h, 0).unwrap()).unwrap();
        assert_eq!(list[0]["image"], true);
        run(h, json!({"op": "resizeAnnotation", "id": id, "rect": [50, 50, 290, 110]}));
        run(h, json!({"op": "moveAnnotation", "id": id, "dx": 20, "dy": 0}));
        let saved = pdf_save(h, false).unwrap();
        assert!(String::from_utf8_lossy(&saved).contains("/Stamp"));
        let list: Value = serde_json::from_str(&pdf_annotations(handle(&saved), 0).unwrap()).unwrap();
        assert_eq!(list.as_array().unwrap().len(), 1);
        assert_eq!(list[0]["subtype"], "Stamp");
        assert_eq!(list[0]["rect"], json!([70.0, 50.0, 310.0, 110.0]));
        assert!(pdf_command(h, &json!({"op": "imageStamp", "page": 0, "rect": [0, 0, 9, 9], "width": 8, "height": 4}).to_string(), &[0; 4]).is_err());
    }

    #[test]
    fn decorations_metadata_bookmarks_labels_and_attachments() {
        let h = handle(&pdf(3));
        run(h, json!({"op": "watermark", "text": "DRAFT", "opacity": 0.3}));
        run(h, json!({"op": "pageNumbers", "format": "pageOfTotal"}));
        run(h, json!({"op": "headerFooter", "texts": ["Left", "", "", "", "", "<<page>>"]}));
        run(h, json!({"op": "metadata", "values": {"Title": "Report", "Author": "Ann"}}));
        run(h, json!({"op": "bookmarkAdd", "title": "Start", "page": 0}));
        run(h, json!({"op": "bookmarkAdd", "title": "End", "page": 2}));
        run(h, json!({"op": "bookmarkRename", "index": 1, "title": "Finish"}));
        let go = run(h, json!({"op": "bookmarkGo", "index": 1}));
        assert_eq!(go["result"], 2);
        run(h, json!({"op": "pageLabels", "first": 0, "last": 0, "style": "lowerRoman", "start": 1}));
        run_with(h, json!({"op": "attachmentAdd", "name": "data.csv"}), b"a,b\n1,2\n");
        let s = run(h, json!({"op": "compress"}));
        assert_eq!(s["state"]["decorations"]["watermark"], true);
        assert_eq!(s["state"]["decorations"]["pageNumbers"], true);
        assert_eq!(s["state"]["decorations"]["headerFooter"], true);
        assert_eq!(pdf_attachment(h, "data.csv").unwrap(), b"a,b\n1,2\n");
        let r = reopen(h);
        let state: Value = serde_json::from_str(&pdf_state(r).unwrap()).unwrap();
        assert_eq!(state["metadata"]["Title"], "Report");
        assert_eq!(state["bookmarks"], json!(["Start", "Finish"]));
        assert_eq!(state["attachments"], json!(["data.csv"]));
        assert_eq!(state["pageLabels"][0], "i");
        assert_eq!(pdf_attachment(r, "data.csv").unwrap(), b"a,b\n1,2\n");
        let s = run(h, json!({"op": "removeDecorations", "kinds": ["watermark"]}));
        assert_eq!(s["state"]["decorations"]["watermark"], false);
        run(h, json!({"op": "attachmentDelete", "name": "data.csv"}));
        run(h, json!({"op": "bookmarkDelete", "index": 0}));
        run(h, json!({"op": "clearPageLabels"}));
    }

    #[test]
    fn insert_merge_redact_and_encrypt() {
        let h = handle(&pdf(2));
        let s = run_with(h, json!({"op": "insertPdf", "after": 1, "name": "more.pdf"}), &pdf(3));
        assert_eq!(s["state"]["pages"].as_array().unwrap().len(), 5);
        let (a, b) = (pdf(1), pdf(2));
        let mut data = a.clone();
        data.extend_from_slice(&b);
        let parts = json!([{"name": "a.pdf", "length": a.len()}, {"name": "b.pdf", "length": b.len()}]).to_string();
        let merged = pdf_merge(&data, &parts).unwrap();
        let m: Value = serde_json::from_str(&pdf_state(handle(&merged)).unwrap()).unwrap();
        assert_eq!(m["pages"].as_array().unwrap().len(), 3);
        assert!(pdf_merge(&data[1..], &parts).is_err());
        // Raster redaction replaces the page with the given pixels and a black box.
        let (w, hgt) = (61u32, 79u32);
        let pixels = vec![255u8; (w * hgt * 4) as usize];
        run_with(h, json!({"op": "redact", "page": 0, "width": w, "height": hgt, "rect": [5, 5, 30, 30]}), &pixels);
        let encrypted = pdf_save_encrypted(h, "secret").unwrap();
        let locked: Value = serde_json::from_str(&pdf_open(&encrypted, "").unwrap()).unwrap();
        assert_eq!(locked["password"], true);
        let wrong: Value = serde_json::from_str(&pdf_open(&encrypted, "nope").unwrap()).unwrap();
        assert_eq!(wrong["wrong"], true);
        let open: Value = serde_json::from_str(&pdf_open(&encrypted, "secret").unwrap()).unwrap();
        let state: Value = serde_json::from_str(&pdf_state(open["handle"].as_u64().unwrap() as u32).unwrap()).unwrap();
        assert_eq!(state["pages"].as_array().unwrap().len(), 5);
        assert_eq!(state["protected"], true);
    }

    #[test]
    fn signing_draft_embeds_cms_in_the_reserved_gap() {
        let h = handle(&pdf(1));
        let d: Value = serde_json::from_str(&pdf_sign_prepare(h, r#"{"page":0,"reason":"Approved"}"#).unwrap()).unwrap();
        let draft = d["draft"].as_u64().unwrap() as u32;
        let signed = pdf_sign_bytes(draft).unwrap();
        assert!(signed.starts_with(b"%PDF"));
        let out = pdf_sign_finish(draft, &[0x30, 0x03, 0x02, 0x01, 0x01]).unwrap();
        assert!(String::from_utf8_lossy(&out).contains("/ByteRange"));
        assert!(pdf_sign_finish(draft, &[1]).is_err());
        // A signed PDF opens read-only.
        let r: Value = serde_json::from_str(&pdf_state(handle(&out)).unwrap()).unwrap();
        assert_eq!(r["signed"], true);
    }

    #[test]
    fn multi_page_rotate_without_single_page_field_succeeds() {
        let h = handle(&pdf(2));
        let res = run(h, json!({"op": "rotate", "pages": [0, 1], "degrees": 90}));
        assert_eq!(res["state"]["pages"][0]["rotation"], 90);
        assert_eq!(res["state"]["pages"][1]["rotation"], 90);
    }
}
