//! Files LBL42 produces from a label document: A4 sheets, a test sheet for plain paper, roll PDFs, single labels and
//! label-printer command files. All of them draw the same pictures (`render`), so they match the preview.
use std::{collections::HashMap, fmt::Write as _};

use lopdf::{dictionary, Document, Object, ObjectId, Stream};
use serde::Serialize;

use crate::batch::{self, Instance, Painter};
use crate::design::LabelDocument;
use crate::printers::{self, Printer};
use crate::render::{self, Picture};
use crate::{PT_PER_MM, A4};

const MAX_PAGES: usize = 500;

/// One label (0-based in print order) as SVG; the first label when the batch is empty.
pub fn label_svg(doc: &LabelDocument, index: usize) -> Result<String, String> {
    Ok(label_picture(doc, index)?.svg(true))
}

pub fn label_png(doc: &LabelDocument, index: usize, dpi: f64) -> Result<Vec<u8>, String> {
    if !(36.0..=1200.0).contains(&dpi) {
        return Err("Choose 36–1200 dpi.".into());
    }
    let picture = label_picture(doc, index)?;
    render::png_bytes(&picture.pixmap(dpi)?, dpi)
}

/// One label as a PDF page of the label's size.
pub fn label_pdf(doc: &LabelDocument, index: usize) -> Result<Vec<u8>, String> {
    let picture = label_picture(doc, index)?;
    let mut writer = PdfWriter::new();
    let form = writer.form(&picture, 0.0)?;
    writer.page(picture.width, picture.height, &[(form, 0.0, 0.0, 1.0, 1.0)], "");
    writer.finish()
}

/// The label of data row `row` (0-based in the table, whatever the batch prints) as PNG at `dpi`.
pub fn row_png(doc: &LabelDocument, row: usize, dpi: f64) -> Result<Vec<u8>, String> {
    if !(36.0..=1200.0).contains(&dpi) {
        return Err("Choose 36–1200 dpi.".into());
    }
    let rows = doc.data.as_ref().map_or(0, |d| d.rows.len());
    if row >= rows {
        return Err(format!("The table has {rows} rows."));
    }
    let inst = Instance { row: Some(row), serial: doc.batch.serial.value(row as u64)? };
    let picture = render::picture(doc, &batch::fill(doc, &inst)).0;
    render::png_bytes(&picture.pixmap(dpi)?, dpi)
}

fn label_picture(doc: &LabelDocument, index: usize) -> Result<Picture, String> {
    let plan = batch::plan(doc)?;
    let fallback = Instance { row: doc.data.as_ref().filter(|d| !d.rows.is_empty()).map(|_| 0), serial: doc.batch.serial.value(0)? };
    let inst = plan.instances.get(index).unwrap_or(&fallback);
    Ok(render::picture(doc, &batch::fill(doc, inst)).0)
}

/// A4 sheets ready to print at 100 %. `test` draws the die-cut outlines for a trial print on plain paper.
pub fn sheet_pdf(doc: &LabelDocument, test: bool) -> Result<Vec<u8>, String> {
    let plan = batch::plan(doc)?;
    if plan.instances.is_empty() && !test {
        return Err("There are no labels to print.".into());
    }
    let (stock, places) = batch::placements(doc, plan.instances.len())?;
    let pages = places.last().map(|p| p.0 + 1).unwrap_or(1);
    if pages > MAX_PAGES {
        return Err(format!("The batch needs more than {MAX_PAGES} sheets; print it in parts."));
    }
    let cal = &doc.output.calibration;
    let mut painter = Painter::new(doc);
    let mut writer = PdfWriter::new();
    let mut forms: HashMap<usize, ObjectId> = HashMap::new();
    let mut per_page: Vec<Vec<(ObjectId, f64, f64, f64, f64)>> = vec![vec![]; pages];
    for (inst, (page, slot)) in plan.instances.iter().zip(&places) {
        let p = painter.paint(inst);
        let form = match forms.get(&p) {
            Some(f) => *f,
            None => {
                let f = writer.form(&painter.pictures[p].0, doc.label.bleed)?;
                forms.insert(p, f);
                f
            }
        };
        let (x, y) = slot_origin(&stock, *slot);
        per_page[*page].push((form, x * cal.scale_x + cal.offset_x, y * cal.scale_y + cal.offset_y, cal.scale_x, cal.scale_y));
    }
    for placed in &per_page {
        let mut extra = String::new();
        if test {
            // Die-cut outlines in mid grey, 0.2 mm, where the sheet's labels are.
            extra.push_str("q 0.55 G 0.2 w\n");
            let capacity = stock.columns * stock.rows;
            for slot in 0..capacity {
                let (x, y) = slot_origin(&stock, slot);
                let (x, y) = (x * cal.scale_x + cal.offset_x, y * cal.scale_y + cal.offset_y);
                write!(extra, "q {} 0 0 {} {x:.4} {y:.4} cm ", cal.scale_x, cal.scale_y).unwrap();
                let segs = render::outline(stock.shape, stock.width, stock.height, 0.0);
                extra.push_str(&pdf_segs(&segs));
                extra.push_str("S Q\n");
            }
            extra.push_str("Q\n");
        }
        writer.page(A4[0], A4[1], placed, &extra);
    }
    writer.finish()
}

fn pdf_segs(segs: &[render::Seg]) -> String {
    let mut d = String::new();
    for s in segs {
        match *s {
            render::Seg::M(x, y) => write!(d, "{x:.4} {y:.4} m "),
            render::Seg::L(x, y) => write!(d, "{x:.4} {y:.4} l "),
            render::Seg::C(a, b, c, e, x, y) => write!(d, "{a:.4} {b:.4} {c:.4} {e:.4} {x:.4} {y:.4} c "),
            render::Seg::Z => write!(d, "h "),
        }
        .unwrap();
    }
    d
}

/// Top-left corner of a place on the sheet, in mm from the page's top-left.
pub fn slot_origin(stock: &crate::Stock, slot: usize) -> (f64, f64) {
    let (col, row) = (slot % stock.columns, slot / stock.columns);
    (
        stock.margin_left + col as f64 * (stock.width + stock.gap_x),
        stock.margin_top + row as f64 * (stock.height + stock.gap_y),
    )
}

/// What is on one sheet page, for previews: the page as SVG and, per place, the label printed there.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetPreview {
    pub svg: String,
    pub pages: usize,
    /// Per place on this page: `null` when empty or used, else the label index (print order).
    pub slots: Vec<Option<usize>>,
    /// Per place: the table row it shows (List mode).
    pub rows: Vec<Option<usize>>,
    /// Places with a problem on this page.
    pub problems: Vec<usize>,
    pub places: Vec<[f64; 4]>,
}

/// Page `page` of the A4 output as SVG with outlines and used places shown, for the window and the web.
pub fn sheet_preview(doc: &LabelDocument, page: usize) -> Result<SheetPreview, String> {
    let plan = batch::plan(doc)?;
    let (stock, places) = batch::placements(doc, plan.instances.len())?;
    let capacity = stock.columns * stock.rows;
    let pages = places.last().map(|p| p.0 + 1).unwrap_or(1);
    let used = if page == 0 { batch::used_on(doc, capacity) } else { vec![] };
    let mut slots = vec![None; capacity];
    let mut rows = vec![None; capacity];
    for (i, (p, s)) in places.iter().enumerate() {
        if *p == page {
            slots[*s] = Some(i);
            rows[*s] = plan.instances[i].row;
        }
    }
    let mut painter = Painter::new(doc);
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"210mm\" height=\"297mm\" viewBox=\"0 0 210 297\"><rect width=\"210\" height=\"297\" fill=\"#fff\"/><defs><pattern id=\"used\" width=\"2\" height=\"2\" patternUnits=\"userSpaceOnUse\" patternTransform=\"rotate(45)\"><rect width=\"2\" height=\"2\" fill=\"#efedea\"/><rect width=\"1\" height=\"2\" fill=\"#e2dfda\"/></pattern></defs>"
    );
    let mut problems = vec![];
    let mut boxes = Vec::with_capacity(capacity);
    let d = svg_path(&render::outline(stock.shape, stock.width, stock.height, 0.0));
    for slot in 0..capacity {
        let (x, y) = slot_origin(&stock, slot);
        boxes.push([x, y, stock.width, stock.height]);
        write!(svg, "<g transform=\"translate({x:.3} {y:.3})\">").unwrap();
        if used.binary_search(&slot).is_ok() {
            write!(svg, "<path d=\"{d}\" fill=\"url(#used)\" stroke=\"#cfcbc4\" stroke-width=\"0.25\"/>").unwrap();
        } else {
            if let Some(i) = slots[slot] {
                let p = painter.paint(&plan.instances[i]);
                let (picture, issues) = &painter.pictures[p];
                if !issues.is_empty() {
                    problems.push(slot);
                }
                svg.push_str(&picture.svg_body(&format!("s{slot}"), true));
            }
            write!(svg, "<path d=\"{d}\" fill=\"none\" stroke=\"#b9b5ae\" stroke-width=\"0.2\" stroke-dasharray=\"1 0.8\"/>").unwrap();
        }
        svg.push_str("</g>");
    }
    svg.push_str("</svg>");
    Ok(SheetPreview { svg, pages, slots, rows, problems, places: boxes })
}

fn svg_path(segs: &[render::Seg]) -> String {
    let mut d = String::new();
    for s in segs {
        match *s {
            render::Seg::M(x, y) => write!(d, "M{x:.3} {y:.3}"),
            render::Seg::L(x, y) => write!(d, "L{x:.3} {y:.3}"),
            render::Seg::C(a, b, c, e, x, y) => write!(d, "C{a:.3} {b:.3} {c:.3} {e:.3} {x:.3} {y:.3}"),
            render::Seg::Z => write!(d, "Z"),
        }
        .unwrap();
    }
    d
}

/// Page `page` as PNG `width` pixels wide (desktop previews that do not draw SVG).
pub fn sheet_png(doc: &LabelDocument, page: usize, width: u32) -> Result<Vec<u8>, String> {
    sheet_preview_png(doc, page, width).map(|(_, png)| png)
}

/// Paint once for clients that need both the displayed pixels and the row under each sticker.
pub(crate) fn sheet_preview_png(doc: &LabelDocument, page: usize, width: u32) -> Result<(SheetPreview, Vec<u8>), String> {
    if !(100..=4000).contains(&width) {
        return Err("Choose a width of 100–4000 pixels.".into());
    }
    let preview = sheet_preview(doc, page)?;
    let dpi = f64::from(width) * 25.4 / 210.0;
    let pixmap = render::render_svg(&preview.svg, 210.0, 297.0, dpi, true)?;
    Ok((preview, render::png_bytes(&pixmap, dpi)?))
}

/// One label per page at the label's size, for roll printers driven by the system print dialog.
pub fn roll_pdf(doc: &LabelDocument) -> Result<Vec<u8>, String> {
    let plan = batch::plan(doc)?;
    if plan.instances.is_empty() {
        return Err("There are no labels to print.".into());
    }
    let mut painter = Painter::new(doc);
    let mut writer = PdfWriter::new();
    let mut forms: HashMap<usize, ObjectId> = HashMap::new();
    for inst in &plan.instances {
        let p = painter.paint(inst);
        let form = match forms.get(&p) {
            Some(f) => *f,
            None => {
                let f = writer.form(&painter.pictures[p].0, 0.0)?;
                forms.insert(p, f);
                f
            }
        };
        writer.page(doc.label.width, doc.label.height, &[(form, 0.0, 0.0, 1.0, 1.0)], "");
    }
    writer.finish()
}

/// A command file for the chosen label printer: (bytes, file extension).
pub fn printer_file(doc: &LabelDocument) -> Result<(Vec<u8>, &'static str), String> {
    let printer = printers::find(&doc.output.printer)?;
    printer.check_label(doc.label.width, doc.label.height, &doc.output.media)?;
    printer.check_settings(doc.output.darkness, doc.output.cut)?;
    let plan = batch::plan(doc)?;
    if plan.instances.is_empty() {
        return Err("There are no labels to print.".into());
    }
    let (wd, hd) = printer.dots(doc.label.width, doc.label.height);
    let per_label = printer.estimated_bytes(wd, hd);
    if per_label * plan.instances.len() > 64 * 1024 * 1024 {
        return Err("The printer file would be larger than 64 MB; print fewer labels at a time.".into());
    }
    let mut painter = Painter::new(doc);
    let mut rasters: HashMap<usize, printers::Raster> = HashMap::new();
    let mut out = vec![];
    let count = plan.instances.len();
    for (i, inst) in plan.instances.iter().enumerate() {
        let p = painter.paint(inst);
        if !rasters.contains_key(&p) {
            rasters.insert(p, raster(&painter.pictures[p].0, printer, wd, hd, doc.output.dither)?);
        }
        out.extend(printer.encode(&rasters[&p], doc.label.width, doc.label.height, doc.output.roll_gap, &doc.output.media, i, i + 1 == count, doc.output.darkness, doc.output.cut)?);
    }
    Ok((out, printer.extension()))
}

/// The label in printer dots: black where luminance is below 160 (as Lably's encoders expect), or with `dither`
/// colours and gradients shaded by error diffusion (Floyd–Steinberg) so tints survive on a black-only printer.
pub(crate) fn raster(picture: &Picture, printer: &Printer, wd: u32, hd: u32, dither: bool) -> Result<printers::Raster, String> {
    let dpi = printer.dots_per_mm * 25.4;
    let pixmap = picture.pixmap(dpi)?;
    let (w, h) = (wd.min(pixmap.width()) as usize, hd.min(pixmap.height()) as usize);
    let mut lum = vec![255.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let px = pixmap.pixel(x as u32, y as u32).expect("inside").demultiply();
            let a = f32::from(px.alpha()) / 255.0;
            lum[y * w + x] = (0.299 * f32::from(px.red()) + 0.587 * f32::from(px.green()) + 0.114 * f32::from(px.blue())) * a + 255.0 * (1.0 - a);
        }
    }
    let bytes_per_row = wd.div_ceil(8) as usize;
    let mut data = vec![0u8; bytes_per_row * hd as usize];
    for y in 0..h {
        for x in 0..w {
            let old = lum[y * w + x];
            let black = if dither { old < 128.0 } else { old < 160.0 };
            if black {
                data[y * bytes_per_row + x / 8] |= 0x80 >> (x % 8);
            }
            if dither {
                let err = old - if black { 0.0 } else { 255.0 };
                let mut spread = |dx: isize, dy: usize, k: f32| {
                    let nx = x as isize + dx;
                    if nx >= 0 && (nx as usize) < w && y + dy < h {
                        lum[(y + dy) * w + nx as usize] += err * k;
                    }
                };
                spread(1, 0, 7.0 / 16.0);
                spread(-1, 1, 3.0 / 16.0);
                spread(0, 1, 5.0 / 16.0);
                spread(1, 1, 1.0 / 16.0);
            }
        }
    }
    Ok(printers::Raster { width: wd, height: hd, bytes_per_row, data })
}

/// Minimal PDF assembly: label pictures become Form XObjects, pages place them in millimetres.
struct PdfWriter {
    doc: Document,
    pages: ObjectId,
    kids: Vec<ObjectId>,
    /// Label height of each form in mm (its BBox includes the bleed).
    heights: HashMap<ObjectId, f64>,
}

impl PdfWriter {
    fn new() -> Self {
        let mut doc = Document::with_version("1.5");
        let pages = doc.new_object_id();
        Self { doc, pages, kids: vec![], heights: HashMap::new() }
    }

    /// The label as a Form XObject. `bleed` lets artwork run that far past the edge (sheets only: on a sheet it
    /// lands in the gaps between stickers).
    fn form(&mut self, picture: &Picture, bleed: f64) -> Result<ObjectId, String> {
        let (ops, res) = render::pdf_ops(picture, "", bleed)?;
        let mut xobjects = lopdf::Dictionary::new();
        for (name, mut image, mask) in res.images {
            if let Some(mask) = mask {
                let mask = self.doc.add_object(mask);
                image.dict.set("SMask", mask);
            }
            xobjects.set(name.as_str(), self.doc.add_object(image));
        }
        let mut resources = dictionary! {"XObject" => xobjects};
        if !res.shadings.is_empty() {
            let mut shadings = lopdf::Dictionary::new();
            for (name, dict) in res.shadings {
                shadings.set(name.as_str(), self.doc.add_object(dict));
            }
            resources.set("Shading", shadings);
        }
        if !res.states.is_empty() {
            let mut states = lopdf::Dictionary::new();
            for (name, dict) in res.states {
                states.set(name.as_str(), dict);
            }
            resources.set("ExtGState", states);
        }
        // Form space is millimetres with y down; the BBox is in that space.
        let k = PT_PER_MM;
        let b = bleed.max(0.0);
        let mut stream = Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Form",
                "BBox" => vec![real(-b), real(-b), real(picture.width + b), real(picture.height + b)],
                "Matrix" => vec![real(k), 0.into(), 0.into(), real(-k), 0.into(), real(picture.height * k)],
                "Resources" => resources,
            },
            ops.into_bytes(),
        );
        let _ = stream.compress();
        if stream.content.len() > 64 * 1024 * 1024 {
            return Err("The label is too complex to print.".into());
        }
        let id = self.doc.add_object(stream);
        self.heights.insert(id, picture.height);
        Ok(id)
    }

    /// A page `w` × `h` mm with forms placed at (x, y) mm from the top-left, scaled by (sx, sy).
    fn page(&mut self, w: f64, h: f64, placed: &[(ObjectId, f64, f64, f64, f64)], extra_mm: &str) {
        let k = PT_PER_MM;
        let mut ops = String::new();
        let mut xobjects = lopdf::Dictionary::new();
        for (i, (form, x, y, sx, sy)) in placed.iter().enumerate() {
            let name = format!("L{i}");
            xobjects.set(name.as_str(), *form);
            // The form maps its height to the bottom; place its top-left corner at (x, y) from the page top.
            let fh = self.form_height(*form);
            writeln!(ops, "q {sx} 0 0 {sy} {:.4} {:.4} cm /{name} Do Q", x * k, (h - y - fh * sy) * k).unwrap();
        }
        if !extra_mm.is_empty() {
            writeln!(ops, "q {k} 0 0 {} 0 {:.4} cm {extra_mm} Q", -k, h * k).unwrap();
        }
        let mut content = Stream::new(dictionary! {}, ops.into_bytes());
        let _ = content.compress();
        let content = self.doc.add_object(content);
        let page = self.doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => self.pages,
            "MediaBox" => vec![0.into(), 0.into(), real(w * k), real(h * k)],
            "Contents" => content,
            "Resources" => dictionary! {"XObject" => xobjects},
        });
        self.kids.push(page);
    }

    fn form_height(&self, form: ObjectId) -> f64 {
        self.heights.get(&form).copied().unwrap_or(0.0)
    }

    fn finish(mut self) -> Result<Vec<u8>, String> {
        if self.kids.len() > MAX_PAGES {
            return Err(format!("More than {MAX_PAGES} pages."));
        }
        let count = self.kids.len() as i64;
        let kids: Vec<Object> = self.kids.into_iter().map(Object::Reference).collect();
        self.doc.objects.insert(self.pages, Object::Dictionary(dictionary! {"Type" => "Pages", "Kids" => kids, "Count" => count}));
        let catalog = self.doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => self.pages,
            "ViewerPreferences" => dictionary! {"PrintScaling" => "None"},
        });
        self.doc.trailer.set("Root", catalog);
        let info = self.doc.add_object(dictionary! {"Producer" => Object::string_literal("LBL42")});
        self.doc.trailer.set("Info", info);
        let mut out = vec![];
        self.doc.save_to(&mut out).map_err(|e| e.to_string())?;
        Ok(out)
    }
}

fn real(v: f64) -> Object {
    Object::Real(v as f32)
}
