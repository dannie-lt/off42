//! Byte-based and inspection variants for hosts without a file system (the browser): insert/merge PDFs and
//! attachments from memory, styled annotations, annotation and form-widget listings for on-page editing.
//! Everything here builds on the same history transactions as the path-based API.
use super::*;

/// Optional pen for new annotations: stroke (or highlight) colour, line width and an optional fill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnnotationStyle {
    pub stroke: [f64; 3],
    pub width: f64,
    pub fill: Option<[f64; 3]>,
}

/// One annotation on a page as the host draws its selection box.
#[derive(Clone, Debug, PartialEq)]
pub struct AnnotationInfo {
    pub selection: AnnotationSelection,
    /// PDF subtype name (Square, Circle, Line, Ink, Highlight, Underline, StrikeOut, Text, FreeText, Stamp, Link).
    pub subtype: String,
    pub rect: [f64; 4],
    pub contents: String,
    /// Added in this session (its geometry and style may still change).
    pub new: bool,
    pub image: bool,
    pub style: Option<AnnotationStyle>,
}

/// One form widget with its field, for filling forms directly on the page.
#[derive(Clone, Debug, PartialEq)]
pub struct FormWidget {
    pub name: String,
    /// text, choice, multi-choice, checkbox or radio.
    pub kind: String,
    pub page: usize,
    pub rect: [f64; 4],
    pub value: String,
    /// Choice export values, or the button's "on" appearance state.
    pub options: Vec<String>,
    pub multiline: bool,
}

fn valid_style(style: &AnnotationStyle) -> Result<(), String> {
    let colour = |c: &[f64; 3]| c.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v));
    if !colour(&style.stroke)
        || !style.fill.as_ref().map_or(true, colour)
        || !style.width.is_finite()
        || !(0.0..=48.0).contains(&style.width)
    {
        return Err("Invalid annotation colour or line width".into());
    }
    Ok(())
}

fn rgb(c: [f64; 3]) -> String {
    format!("{} {} {}", c[0], c[1], c[2])
}

/// The appearance stream of a styled annotation (relative to its rectangle's lower-left corner).
pub(super) fn styled_drawing(
    kind: AnnotationKind,
    style: &AnnotationStyle,
    rect: [f64; 4],
    points: &[[f64; 2]],
    quads: &[[f64; 4]],
) -> Option<String> {
    let [x1, y1, x2, y2] = rect;
    let (left, bottom) = (x1.min(x2), y1.min(y2));
    let (w, h) = ((x2 - x1).abs(), (y2 - y1).abs());
    let width = style.width;
    let pen = format!("{} RG {width} w 1 J 1 j ", rgb(style.stroke));
    let fill = style.fill.map(|f| format!("{} rg ", rgb(f))).unwrap_or_default();
    let paint = match (style.fill.is_some(), width > 0.0) {
        (true, true) => "B",
        (true, false) => "f",
        (false, _) => "S",
    };
    let inset = width / 2.0;
    Some(match kind {
        AnnotationKind::Rectangle => format!(
            "{pen}{fill}{inset} {inset} {} {} re {paint}",
            (w - width).max(0.),
            (h - width).max(0.)
        ),
        AnnotationKind::Ellipse => {
            let (cx, cy) = (w / 2., h / 2.);
            let (rx, ry) = ((w / 2. - inset).max(0.), (h / 2. - inset).max(0.));
            let k = 0.55228475;
            format!(
                "{pen}{fill}{} {cy} m {} {} {} {} {cx} {} c {} {} {} {} {} {cy} c {} {} {} {} {cx} {} c {} {} {} {} {} {cy} c {paint}",
                cx + rx, cx + rx, cy + k * ry, cx + k * rx, cy + ry, cy + ry,
                cx - k * rx, cy + ry, cx - rx, cy + k * ry, cx - rx,
                cx - rx, cy - k * ry, cx - k * rx, cy - ry, cy - ry,
                cx + k * rx, cy - ry, cx + rx, cy - k * ry, cx + rx
            )
        }
        AnnotationKind::Line => {
            format!("{pen}{} {} m {} {} l S", x1 - left, y1 - bottom, x2 - left, y2 - bottom)
        }
        AnnotationKind::Ink => {
            let mut path = pen;
            for (i, p) in points.iter().enumerate() {
                path.push_str(&format!("{} {} {} ", p[0] - left, p[1] - bottom, if i == 0 { "m" } else { "l" }));
            }
            path.push('S');
            path
        }
        AnnotationKind::Highlight | AnnotationKind::Underline | AnnotationKind::StrikeOut => {
            let quads = if quads.is_empty() { vec![[left, bottom, left + w, bottom + h]] } else { quads.to_vec() };
            let mut drawing = if kind == AnnotationKind::Highlight {
                format!("/GS gs {} rg ", rgb(style.stroke))
            } else {
                format!("{} RG {} w ", rgb(style.stroke), width.max(0.5))
            };
            for q in quads {
                let (x, y, qw, qh) = (q[0] - left, q[1] - bottom, q[2] - q[0], q[3] - q[1]);
                drawing.push_str(&match kind {
                    AnnotationKind::Highlight => format!("{x} {y} {qw} {qh} re f "),
                    AnnotationKind::Underline => format!("{x} {} m {} {} l S ", y + 0.5, x + qw, y + 0.5),
                    _ => format!("{x} {} m {} {} l S ", y + qh / 2., x + qw, y + qh / 2.),
                });
            }
            drawing
        }
        _ => return None,
    })
}

fn subtype(kind: AnnotationKind) -> &'static str {
    match kind {
        AnnotationKind::Rectangle => "Square",
        AnnotationKind::Ellipse => "Circle",
        AnnotationKind::Line => "Line",
        AnnotationKind::Ink => "Ink",
        AnnotationKind::Highlight => "Highlight",
        AnnotationKind::Underline => "Underline",
        AnnotationKind::StrikeOut => "StrikeOut",
        AnnotationKind::Note => "Text",
        AnnotationKind::Link => "Link",
        AnnotationKind::FreeText => "FreeText",
        AnnotationKind::Stamp | AnnotationKind::ImageStamp => "Stamp",
    }
}

impl PdfDocument {
    /// Sets the style of the annotation added by the latest history step (same Undo step).
    fn style_last(&mut self, style: Option<AnnotationStyle>) -> Result<AnnotationSelection, String> {
        let mut state = self.history.current().clone();
        let index = state.annotations.len().checked_sub(1).ok_or("No annotation was added")?;
        state.annotations[index].style = style;
        self.history.amend(state);
        Ok(AnnotationSelection::New(index))
    }

    /// `add_annotation` with an optional pen; returns the new annotation.
    pub fn add_styled_annotation(
        &mut self,
        index: usize,
        kind: AnnotationKind,
        rect: [f64; 4],
        contents: &str,
        style: Option<AnnotationStyle>,
    ) -> Result<AnnotationSelection, String> {
        if let Some(style) = &style {
            valid_style(style)?;
        }
        self.add_annotation(index, kind, rect, contents)?;
        self.style_last(style)
    }

    /// `add_ink` with an optional pen; returns the new annotation.
    pub fn add_styled_ink(
        &mut self,
        index: usize,
        points: &[[f64; 2]],
        style: Option<AnnotationStyle>,
    ) -> Result<AnnotationSelection, String> {
        if let Some(style) = &style {
            valid_style(style)?;
        }
        self.add_ink(index, points)?;
        if let Some(style) = style {
            // Widen the box so thick strokes are not clipped.
            let mut state = self.history.current().clone();
            let a = state.annotations.last_mut().ok_or("No annotation was added")?;
            let grow = (style.width / 2.0 - 2.0).max(0.0);
            a.rect = [a.rect[0] - grow, a.rect[1] - grow, a.rect[2] + grow, a.rect[3] + grow];
            self.history.amend(state);
        }
        self.style_last(style)
    }

    /// `add_text_markup` with an optional colour; returns the new annotation.
    pub fn add_styled_text_markup(
        &mut self,
        index: usize,
        kind: AnnotationKind,
        quads: &[[f64; 4]],
        style: Option<AnnotationStyle>,
    ) -> Result<AnnotationSelection, String> {
        if let Some(style) = &style {
            valid_style(style)?;
        }
        self.add_text_markup(index, kind, quads)?;
        self.style_last(style)
    }

    /// Restyles an annotation added in this session (one Undo step).
    pub fn set_annotation_style(&mut self, selection: AnnotationSelection, style: AnnotationStyle) -> Result<(), String> {
        valid_style(&style)?;
        let AnnotationSelection::New(i) = selection else {
            return Err("Only annotations added in this session can be restyled".into());
        };
        let mut state = self.history.current().clone();
        let a = state.annotations.get_mut(i).ok_or("Annotation selection is no longer valid")?;
        if styled_drawing(a.kind, &style, a.rect, &a.points, &a.quads).is_none() {
            return Err("This annotation has no line or colour to change".into());
        }
        a.style = Some(style);
        self.apply_edit(state)
    }

    /// Moves and resizes an annotation added in this session to `rect` (ink points and markup quads scale with it).
    pub fn set_annotation_rect(&mut self, selection: AnnotationSelection, rect: [f64; 4]) -> Result<(), String> {
        let AnnotationSelection::New(i) = selection else {
            return Err("Only annotations added in this session can be resized; move it instead".into());
        };
        if rect.iter().any(|v| !v.is_finite()) || (rect[2] - rect[0]).abs() < 2. || (rect[3] - rect[1]).abs() < 2. {
            return Err("Drag a larger annotation".into());
        }
        let mut state = self.history.current().clone();
        let a = state.annotations.get(i).ok_or("Annotation selection is no longer valid")?;
        let index = state.pages.iter().position(|p| *p == a.page).ok_or("Page is no longer present")?;
        let b = self.page_box(index)?;
        let r = [rect[0].min(rect[2]), rect[1].min(rect[3]), rect[0].max(rect[2]), rect[1].max(rect[3])];
        if r[0] < b[0] - 0.01 || r[2] > b[2] + 0.01 || r[1] < b[1] - 0.01 || r[3] > b[3] + 0.01 {
            return Err("The annotation must stay within the visible page".into());
        }
        let a = &mut state.annotations[i];
        let old = a.rect;
        let (ox, oy) = (old[0].min(old[2]), old[1].min(old[3]));
        let sx = (r[2] - r[0]) / (old[2] - old[0]).abs().max(1e-6);
        let sy = (r[3] - r[1]) / (old[3] - old[1]).abs().max(1e-6);
        let map = |x: f64, y: f64| [r[0] + (x - ox) * sx, r[1] + (y - oy) * sy];
        for p in &mut a.points {
            *p = map(p[0], p[1]);
        }
        for q in &mut a.quads {
            let [x0, y0] = map(q[0], q[1]);
            let [x1, y1] = map(q[2], q[3]);
            *q = [x0, y0, x1, y1];
        }
        // A line keeps its direction: map both end points through the same transform.
        a.rect = if a.kind == AnnotationKind::Line {
            let [x0, y0] = map(old[0], old[1]);
            let [x1, y1] = map(old[2], old[3]);
            [x0, y0, x1, y1]
        } else {
            r
        };
        self.apply_edit(state)
    }

    /// Annotations on a page, bottom to top, with the selection handle the editing calls take.
    pub fn annotation_list(&self, index: usize) -> Result<Vec<AnnotationInfo>, String> {
        let state = self.history.current();
        let page = *state.pages.get(index).ok_or("page index out of range")?;
        let mut out = Vec::new();
        for (id, rect) in self.existing_annotations(page) {
            if state.deleted_annotations.contains(&id) {
                continue;
            }
            let d = self.doc.get_dictionary(id).map_err(|e| e.to_string())?;
            let subtype = d
                .get(b"Subtype")
                .ok()
                .and_then(|v| v.as_name().ok())
                .map(|v| String::from_utf8_lossy(v).into_owned())
                .unwrap_or_default();
            let selection = AnnotationSelection::Existing(id);
            out.push(AnnotationInfo {
                selection,
                subtype,
                rect,
                contents: self.annotation_contents(selection).unwrap_or_default(),
                new: false,
                image: false,
                style: None,
            });
        }
        for (i, a) in state.annotations.iter().enumerate() {
            if a.page != page {
                continue;
            }
            out.push(AnnotationInfo {
                selection: AnnotationSelection::New(i),
                subtype: subtype(a.kind).into(),
                rect: a.rect,
                contents: if a.kind == AnnotationKind::ImageStamp { String::new() } else { a.contents.clone() },
                new: true,
                image: a.image.is_some() || a.vector.is_some(),
                style: a.style,
            });
        }
        Ok(out)
    }

    /// Inserts the pages of another PDF (bytes) after `index` as one history transaction.
    pub fn insert_pdf_bytes_after(&mut self, index: usize, data: &[u8], name: &str) -> Result<(), String> {
        self.ensure_position_safe()?;
        if index >= self.page_count() {
            return Err("page index out of range".into());
        }
        if data.len() as u64 > MAX_FILE {
            return Err("PDF exceeds the 256 MB limit".into());
        }
        let source = PdfDocument::open_bytes(data)?;
        self.insert_document_after(index, source, if name.is_empty() { "PDF" } else { name })
    }

    /// Embeds a file from memory (one history transaction).
    pub fn add_attachment_bytes(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        if name.is_empty()
            || name.len() > 1024
            || name.chars().any(|c| c.is_control() || c == '/' || c == '\\')
            || self.attachments()?.iter().any(|n| n == name)
        {
            return Err("Attachment filename is empty, too long or already exists".into());
        }
        if data.len() > 16 * 1024 * 1024 {
            return Err("Attachment exceeds 16 MB limit".into());
        }
        let mut state = self.history.current().clone();
        if state.attachments_added.iter().map(|(_, v)| v.len()).sum::<usize>().saturating_add(data.len())
            > 64 * 1024 * 1024
        {
            return Err("Added attachments exceed 64 MB".into());
        }
        state.attachments_added.push((name.to_owned(), data.into()));
        self.apply_edit(state)
    }

    /// The decoded bytes of an embedded file.
    pub fn attachment_bytes(&self, name: &str) -> Result<Vec<u8>, String> {
        let state = self.history.current();
        if let Some((_, data)) = state.attachments_added.iter().find(|(n, _)| n == name) {
            return Ok(data.to_vec());
        }
        if state.attachments_removed.contains(name) {
            return Err("Attachment not found".into());
        }
        let matches: Vec<_> = self.embedded_entries()?.into_iter().filter(|(n, _, _)| n == name).collect();
        if matches.len() != 1 {
            return Err("Attachment not found or ambiguous".into());
        }
        let spec = self.doc.dereference(&matches[0].2).map_err(|e| e.to_string())?.1.as_dict().map_err(|e| e.to_string())?;
        let ef = self
            .doc
            .dereference(spec.get(b"EF").map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?
            .1
            .as_dict()
            .map_err(|e| e.to_string())?;
        let stream = ef.get(b"UF").or_else(|_| ef.get(b"F")).map_err(|e| e.to_string())?;
        let stream = self.doc.dereference(stream).map_err(|e| e.to_string())?.1.as_stream().map_err(|e| e.to_string())?;
        let data = if stream.dict.get(b"Filter").is_ok() {
            stream.decompressed_content_with_limit(16 * 1024 * 1024).map_err(|e| e.to_string())?
        } else {
            stream.content.clone()
        };
        if data.len() > 16 * 1024 * 1024 {
            return Err("Attachment exceeds 16 MB limit".into());
        }
        Ok(data)
    }

    /// Fillable widgets with their page and rectangle (fields `set_form_value` accepts).
    pub fn form_widgets(&self) -> Vec<FormWidget> {
        let state = self.history.current();
        let values: HashMap<String, (String, String)> =
            self.form_fields().into_iter().map(|(name, kind, value)| (name, (kind, value))).collect();
        let page_of = |widget: ObjectId| -> Option<usize> {
            let d = self.doc.get_dictionary(widget).ok()?;
            if let Ok(page) = d.get(b"P").and_then(Object::as_reference) {
                if let Some(i) = state.pages.iter().position(|p| *p == page) {
                    return Some(i);
                }
            }
            state.pages.iter().position(|page| {
                self.doc
                    .get_dictionary(*page)
                    .ok()
                    .and_then(|d| d.get(b"Annots").ok())
                    .and_then(|v| self.doc.dereference(v).ok())
                    .and_then(|(_, v)| v.as_array().ok())
                    .is_some_and(|a| a.iter().any(|v| v.as_reference().ok() == Some(widget)))
            })
        };
        let mut out = Vec::new();
        for field in self.form_definitions() {
            let Some((kind, value)) = values.get(&field.name).cloned() else { continue };
            let kind = match kind.as_str() {
                "multi-choice (comma separated)" => "multi-choice".to_string(),
                other => other.to_string(),
            };
            for widget in &field.widgets {
                let Some(page) = page_of(*widget) else { continue };
                let Some(rect) = self
                    .doc
                    .get_dictionary(*widget)
                    .ok()
                    .and_then(|d| d.get(b"Rect").ok())
                    .and_then(|v| self.doc.dereference(v).ok())
                    .and_then(|(_, v)| v.as_array().ok())
                    .filter(|a| a.len() == 4)
                    .and_then(|a| {
                        let mut r = [0.0; 4];
                        for (i, v) in a.iter().enumerate() {
                            r[i] = v.as_float().ok()? as f64;
                        }
                        Some([r[0].min(r[2]), r[1].min(r[3]), r[0].max(r[2]), r[1].max(r[3])])
                    })
                else {
                    continue;
                };
                let options = if field.kind == b"Btn" {
                    self.button_states(*widget)
                        .into_iter()
                        .filter(|s| s != b"Off")
                        .map(|s| String::from_utf8_lossy(&s).into_owned())
                        .collect()
                } else {
                    field.options.iter().map(|(export, _)| export.clone()).collect()
                };
                out.push(FormWidget {
                    name: field.name.clone(),
                    kind: kind.clone(),
                    page,
                    rect,
                    value: value.clone(),
                    options,
                    multiline: field.kind == b"Tx" && field.flags & (1 << 12) != 0,
                });
            }
        }
        out
    }
}

/// Merges PDFs held in memory (name, bytes) in order into one new file.
pub fn merge_bytes(inputs: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    if inputs.is_empty() || inputs.len() > 128 {
        return Err("Choose between 1 and 128 PDF files".into());
    }
    if inputs.iter().map(|(_, b)| b.len() as u64).sum::<u64>() > MAX_FILE {
        return Err("Merge inputs exceed 256 MB in total".into());
    }
    let mut merged: Option<PdfDocument> = None;
    for (name, bytes) in inputs {
        let source = PdfDocument::open_bytes(bytes).map_err(|e| format!("{name}: {e}"))?;
        if let Some(doc) = &mut merged {
            doc.insert_document_after(doc.page_count() - 1, source, name).map_err(|e| format!("{name}: {e}"))?;
        } else {
            let state = source.history.snapshot();
            let mut source = source;
            source.history = SnapshotHistory::new(state, 0);
            merged = Some(source);
        }
    }
    let mut merged = merged.ok_or("No PDFs selected")?;
    merged.select(0)?;
    Ok(merged.save_snapshot()?.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pdf(pages: usize) -> Vec<u8> {
        let mut doc = Document::with_version("1.7");
        let pages_id = doc.new_object_id();
        let kids: Vec<Object> = (0..pages)
            .map(|i| {
                let content = doc.add_object(lopdf::Stream::new(lopdf::dictionary! {}, format!("BT ET % page {i}").into_bytes()));
                doc.add_object(lopdf::dictionary! {"Type"=>"Page","Parent"=>pages_id,"MediaBox"=>vec![0.into(),0.into(),612.into(),792.into()],"Contents"=>content,"Resources"=>lopdf::dictionary!{}})
                    .into()
            })
            .collect();
        doc.objects.insert(pages_id, Object::Dictionary(lopdf::dictionary! {"Type"=>"Pages","Kids"=>kids,"Count"=>pages as i64}));
        let catalog = doc.add_object(lopdf::dictionary! {"Type"=>"Catalog","Pages"=>pages_id});
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn inserts_and_merges_pdfs_from_bytes() {
        let mut doc = PdfDocument::open_bytes(&pdf(2)).unwrap();
        doc.insert_pdf_bytes_after(0, &pdf(3), "three.pdf").unwrap();
        assert_eq!(doc.page_count(), 5);
        assert!(doc.undo());
        assert_eq!(doc.page_count(), 2);
        assert!(doc.redo());
        let (saved, _) = doc.save_snapshot().unwrap();
        assert_eq!(PdfDocument::open_bytes(&saved).unwrap().page_count(), 5);
        let merged = merge_bytes(&[("a.pdf", &pdf(1)), ("b.pdf", &pdf(2)), ("c.pdf", &pdf(3))]).unwrap();
        assert_eq!(PdfDocument::open_bytes(&merged).unwrap().page_count(), 6);
        assert!(merge_bytes(&[]).is_err());
        assert!(doc.insert_pdf_bytes_after(0, b"not a pdf", "x.pdf").is_err());
    }

    #[test]
    fn styled_annotations_round_trip_and_undo_as_one_step() {
        let mut doc = PdfDocument::open_bytes(&pdf(1)).unwrap();
        let style = AnnotationStyle { stroke: [0., 0., 1.], width: 4., fill: Some([1., 1., 1.]) };
        let rect = doc.add_styled_annotation(0, AnnotationKind::Rectangle, [100., 100., 200., 150.], "", Some(style)).unwrap();
        let ink = doc.add_styled_ink(0, &[[10., 10.], [50., 60.], [90., 20.]], Some(style)).unwrap();
        let mark = doc.add_styled_text_markup(0, AnnotationKind::Highlight, &[[300., 300., 400., 312.]], Some(style)).unwrap();
        let list = doc.annotation_list(0).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].selection, rect);
        assert_eq!(list[0].subtype, "Square");
        assert_eq!(list[1].selection, ink);
        assert_eq!(list[2].selection, mark);
        assert_eq!(list[0].style, Some(style));
        doc.set_annotation_rect(rect, [50., 50., 250., 250.]).unwrap();
        assert_eq!(doc.annotation_list(0).unwrap()[0].rect, [50., 50., 250., 250.]);
        doc.set_annotation_style(rect, AnnotationStyle { stroke: [1., 0., 0.], width: 1., fill: None }).unwrap();
        let (saved, _) = doc.save_snapshot().unwrap();
        let text = String::from_utf8_lossy(&saved).into_owned();
        assert!(text.contains("/Square") && text.contains("/Ink") && text.contains("/Highlight"));
        let reopened = PdfDocument::open_bytes(&saved).unwrap();
        let existing = reopened.annotation_list(0).unwrap();
        assert_eq!(existing.len(), 3);
        assert!(existing.iter().all(|a| !a.new));
        // Each styled add is one Undo step.
        assert!(doc.undo()); // style
        assert!(doc.undo()); // rect
        assert!(doc.undo()); // highlight
        assert_eq!(doc.annotation_list(0).unwrap().len(), 2);
        assert!(doc.set_annotation_style(rect, AnnotationStyle { stroke: [2., 0., 0.], width: 1., fill: None }).is_err());
    }

    #[test]
    fn attachments_from_bytes_round_trip() {
        let mut doc = PdfDocument::open_bytes(&pdf(1)).unwrap();
        doc.add_attachment_bytes("notes.txt", b"hello").unwrap();
        assert!(doc.add_attachment_bytes("notes.txt", b"again").is_err());
        assert_eq!(doc.attachment_bytes("notes.txt").unwrap(), b"hello");
        let (saved, _) = doc.save_snapshot().unwrap();
        let reopened = PdfDocument::open_bytes(&saved).unwrap();
        assert_eq!(reopened.attachments().unwrap(), vec!["notes.txt".to_string()]);
        assert_eq!(reopened.attachment_bytes("notes.txt").unwrap(), b"hello");
    }

    #[test]
    fn form_widgets_report_page_and_rect() {
        let mut doc = Document::with_version("1.7");
        let pages_id = doc.new_object_id();
        let page_id = doc.new_object_id();
        let field = doc.add_object(lopdf::dictionary! {"FT"=>"Tx","T"=>lopdf::text_string("Name"),"Subtype"=>"Widget","Rect"=>vec![100.into(),700.into(),300.into(),720.into()],"P"=>page_id,"V"=>lopdf::text_string("Ann")});
        doc.objects.insert(page_id, Object::Dictionary(lopdf::dictionary! {"Type"=>"Page","Parent"=>pages_id,"MediaBox"=>vec![0.into(),0.into(),612.into(),792.into()],"Annots"=>vec![field.into()],"Resources"=>lopdf::dictionary!{}}));
        doc.objects.insert(pages_id, Object::Dictionary(lopdf::dictionary! {"Type"=>"Pages","Kids"=>vec![page_id.into()],"Count"=>1}));
        let catalog = doc.add_object(lopdf::dictionary! {"Type"=>"Catalog","Pages"=>pages_id,"AcroForm"=>lopdf::dictionary!{"Fields"=>vec![field.into()]}});
        doc.trailer.set("Root", catalog);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        let mut pdf = PdfDocument::open_bytes(&bytes).unwrap();
        let widgets = pdf.form_widgets();
        assert_eq!(widgets.len(), 1);
        assert_eq!(widgets[0].name, "Name");
        assert_eq!(widgets[0].kind, "text");
        assert_eq!(widgets[0].page, 0);
        assert_eq!(widgets[0].rect, [100., 700., 300., 720.]);
        assert_eq!(widgets[0].value, "Ann");
        pdf.set_form_value("Name", "Bob").unwrap();
        assert_eq!(pdf.form_widgets()[0].value, "Bob");
    }
}
