//! PPTX package overlay. Unowned package parts and XML elements remain intact.
use super::*;
mod notes;
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Read, Write},
    ops::Range,
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

/// `p:pic/p:blipFill/a:srcRect` as fractions (left, top, right, bottom); `None` without one, for an all-zero one, or
/// for one that leaves nothing of the image to show.
fn picture_crop(pic: roxmltree::Node<'_, '_>) -> Option<[f64; 4]> {
    let fill = pic.children().find(|n| n.is_element() && n.tag_name().name() == "blipFill")?;
    let rect = fill.children().find(|n| n.is_element() && n.tag_name().name() == "srcRect")?;
    let mut crop = [0.0; 4];
    for (slot, name) in ["l", "t", "r", "b"].into_iter().enumerate() {
        if let Some(value) = rect.attribute(name) {
            crop[slot] = value.trim().parse::<f64>().ok().filter(|v| v.is_finite())? / 100_000.0;
        }
    }
    let shown = |a: f64, b: f64| 1.0 - a - b > 1e-6 && 1.0 - a.max(0.0) - b.max(0.0) > 1e-6 && a > -100.0 && b > -100.0;
    (crop != [0.0; 4] && shown(crop[0], crop[2]) && shown(crop[1], crop[3])).then_some(crop)
}
#[derive(Clone)]
struct ObjectSource {
    object_id: u64,
    xml_id: String,
    xml_type: String,
    original: SlideObject,
    text_editable: bool,
    writable_cells: Vec<Vec<bool>>,
    transform: [f64; 4],
    inherited_geometry: bool,
    rich_safe: bool,
    outline_role: Option<OutlineRole>,
    chart_part: Option<String>,
    /// A picture's `a:srcRect` (left, top, right, bottom) as fractions of the image; negative values pad.
    crop: Option<[f64; 4]>,
}
#[derive(Clone)]
struct SlideSource {
    unsupported_visual: Option<String>,
    slide_id: u64,
    path: String,
    presentation_entry: String,
    rel_id: String,
    layout_target: Option<String>,
    has_notes: bool,
    notes_path: Option<String>,
    notes_cloneable: bool,
    notes: String,
    notes_editable: bool,
    background: [u8; 3],
    decorations: Vec<SlideObject>,
    objects: Vec<ObjectSource>,
    timing: SlideTiming,
    hidden: bool,
    timing_editable: bool,
    animations: Vec<crate::animation::Animation>,
    animations_editable: bool,
}
pub struct Source {
    bytes: Vec<u8>,
    slides: Vec<SlideSource>,
    width: f64,
    height: f64,
    can_delete: bool,
    notes_master: Option<notes::Master>,
}
impl Source {
    /// First visual element the portable scene cannot place on this slide.
    pub fn unsupported_visual(&self, slide: u64) -> Option<&str> {
        self.slides.iter().find(|entry| entry.slide_id == slide)?.unsupported_visual.as_deref()
    }
    /// The part of a picture's image the slide shows (`a:srcRect`): left, top, right and bottom insets as fractions
    /// of the image (negative values add space). `None` when the whole image is shown.
    pub fn picture_crop(&self, slide: u64, object: u64) -> Option<[f64; 4]> {
        self.slides.iter().find(|entry| entry.slide_id == slide)?
            .objects.iter().find(|entry| entry.object_id == object)?.crop
    }
    pub fn outline_role(&self, slide: u64, object: u64) -> Option<OutlineRole> {
        self.slides.iter().find(|entry| entry.slide_id == slide)?
            .objects.iter().find(|entry| entry.object_id == object)?.outline_role
    }
    pub fn can_edit_notes(&self, slide: u64) -> bool {
        let Some(record) = self.slides.iter().find(|record| record.slide_id == slide) else {
            return self.notes_master.is_some();
        };
        if !record.has_notes {
            return self.notes_master.is_some();
        }
        record.notes_editable
            && self.slides.iter().filter(|other| other.notes_path == record.notes_path).count() == 1
    }
    pub fn can_edit_timing(&self, slide: u64) -> bool {
        self.slides
            .iter()
            .find(|s| s.slide_id == slide)
            .is_none_or(|s| s.timing_editable)
    }
    pub fn can_rotate(&self, slide: u64, object: u64) -> bool {
        let transform = self
            .slides
            .iter()
            .find(|s| s.slide_id == slide)
            .and_then(|s| s.objects.iter().find(|o| o.object_id == object))
            .map(|o| o.transform)
            .unwrap_or([1.0, 1.0, 0.0, 0.0]);
        ((transform[0] * 720.0 / self.width) - (transform[1] * 405.0 / self.height)).abs() <= 1e-9
    }
    /// Whether the slide's animation timeline can be rewritten without losing effects.
    pub fn can_edit_animations(&self, slide: u64) -> bool {
        self.slides.iter().find(|s| s.slide_id == slide).is_none_or(|s| s.animations_editable)
    }
    pub fn can_edit_rich(&self, slide: u64, object: u64) -> bool {
        self.slides
            .iter()
            .find(|s| s.slide_id == slide)
            .and_then(|s| s.objects.iter().find(|o| o.object_id == object))
            .map(|o| o.rich_safe)
            .unwrap_or(true)
    }
    pub fn background(&self, slide: u64) -> Option<[u8; 3]> {
        self.slides
            .iter()
            .find(|s| s.slide_id == slide)
            .map(|s| s.background)
    }
    pub fn decorations(&self, slide: u64) -> &[SlideObject] {
        self.slides
            .iter()
            .find(|s| s.slide_id == slide)
            .map(|s| s.decorations.as_slice())
            .unwrap_or(&[])
    }
    pub fn size_points(&self) -> (f64, f64) {
        (self.width / 12700.0, self.height / 12700.0)
    }
    pub fn can_delete(&self) -> bool {
        self.can_delete
    }
    pub fn can_add(&self) -> bool {
        self.slides
            .iter()
            .any(|s| s.layout_target.is_some() && s.path.starts_with("ppt/slides/"))
    }
    pub fn can_duplicate(&self, slide: u64) -> bool {
        self.slides
            .iter()
            .find(|s| s.slide_id == slide)
            .map(|s| !s.has_notes || s.notes_cloneable)
            .unwrap_or(true)
    }
    pub fn can_edit_text(&self, slide: u64, object: u64) -> bool {
        self.slides
            .iter()
            .find(|s| s.slide_id == slide)
            .and_then(|s| s.objects.iter().find(|o| o.object_id == object))
            .map(|o| o.text_editable)
            .unwrap_or(true)
    }
    pub fn can_edit_cell(&self, slide: u64, object: u64, row: usize, column: usize) -> bool {
        let entry = self
            .slides
            .iter()
            .find(|s| s.slide_id == slide)
            .and_then(|s| s.objects.iter().find(|o| o.object_id == object));
        let Some(entry) = entry else { return true };
        entry
            .writable_cells
            .get(row)
            .and_then(|r| r.get(column))
            .copied()
            .unwrap_or(false)
    }
    pub fn is_original_object(&self, slide: u64, object: u64) -> bool {
        self.slides
            .iter()
            .find(|s| s.slide_id == slide)
            .is_some_and(|s| s.objects.iter().any(|o| o.object_id == object))
    }
}
fn read(z: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<Vec<u8>, String> {
    const MAX_PART: u64 = 32 * 1024 * 1024;
    let f = z.by_name(name).map_err(|e| e.to_string())?;
    if f.size() > MAX_PART {
        return Err("PPTX part too large".into());
    }
    let mut v = Vec::new();
    f.take(MAX_PART + 1).read_to_end(&mut v).map_err(|e| e.to_string())?;
    if v.len() as u64 > MAX_PART {
        return Err("PPTX part too large".into());
    }
    Ok(v)
}
fn xml<'a>(bytes: &'a [u8]) -> Result<roxmltree::Document<'a>, String> {
    roxmltree::Document::parse(std::str::from_utf8(bytes).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}
fn local<'a>(node: roxmltree::Node<'a, 'a>, name: &str) -> Option<roxmltree::Node<'a, 'a>> {
    node.descendants()
        .find(|n| n.is_element() && n.tag_name().name() == name)
}
fn attr<'a>(node: roxmltree::Node<'a, 'a>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}
fn num(node: roxmltree::Node<'_, '_>, name: &str) -> Option<f64> {
    attr(node, name)?.parse::<f64>().ok().filter(|v| v.is_finite())
}
fn parse_timing(root: roxmltree::Node<'_, '_>) -> Option<SlideTiming> {
    let Some(node) = root
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "transition")
    else {
        return Some(SlideTiming::default());
    };
    if node
        .attributes()
        .any(|a| !matches!(a.name(), "advTm" | "spd" | "dur" | "advClick"))
        || matches!(attr(node, "advClick"), Some("0" | "false"))
    {
        return None;
    }
    let children = node
        .children()
        .filter(|n| n.is_element())
        .collect::<Vec<_>>();
    let transition = match children.as_slice() {
        [] => Transition::Cut,
        [n] if n.tag_name().name() == "cut" && n.attributes().len() == 0 => Transition::Cut,
        [n] if n.tag_name().name() == "fade" && n.attributes().len() == 0 => Transition::Fade,
        [n] if n.tag_name().name() == "push"
            && matches!(attr(*n, "dir"), Some("l"))
            && n.attributes().len() == 1 =>
        {
            Transition::PushLeft
        }
        _ => return None,
    };
    let advance_ms = attr(node, "advTm")
        .map(str::parse::<u32>)
        .transpose()
        .ok()?;
    let duration_ms = if let Some(d) = attr(node, "dur") {
        d.parse().ok()?
    } else {
        match attr(node, "spd").unwrap_or("med") {
            "slow" => 1000,
            "med" => 500,
            "fast" => 250,
            _ => return None,
        }
    };
    if advance_ms.is_some_and(|v| !(100..=86_400_000).contains(&v))
        || !(100..=10_000).contains(&duration_ms)
    {
        return None;
    }
    Some(SlideTiming {
        advance_ms,
        transition,
        duration_ms,
    })
}
fn visibility_attr(hidden: bool) -> &'static str {
    if hidden { " show=\"0\"" } else { "" }
}

fn timing_xml(t: SlideTiming) -> String {
    let advance = t
        .advance_ms
        .map(|v| format!(" advTm=\"{v}\""))
        .unwrap_or_default();
    let effect = match t.transition {
        Transition::Cut => "<p:cut/>",
        Transition::PushLeft => "<p:push dir=\"l\"/>",
        Transition::Fade => "<p:fade/>",
    };
    format!("<p:transition xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" xmlns:p14=\"http://schemas.microsoft.com/office/powerpoint/2010/main\" p14:dur=\"{}\"{advance}>{effect}</p:transition>", t.duration_ms)
}
fn group_transform(node: roxmltree::Node<'_, '_>) -> Option<[f64; 4]> {
    let (mut sx, mut sy, mut tx, mut ty) = (1.0, 1.0, 0.0, 0.0);
    for group in node
        .ancestors()
        .filter(|n| n.is_element() && n.tag_name().name() == "grpSp")
    {
        let props = group
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "grpSpPr")?;
        let transform = props
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "xfrm")?;
        if attr(transform, "rot").is_some_and(|v| v != "0")
            || matches!(attr(transform, "flipH"), Some("1" | "true"))
            || matches!(attr(transform, "flipV"), Some("1" | "true"))
        {
            return None;
        }
        let (off, ext, child_off, child_ext) = (
            local(transform, "off")?,
            local(transform, "ext")?,
            local(transform, "chOff")?,
            local(transform, "chExt")?,
        );
        let (ox, oy, w, h, cx, cy, cw, ch) = (
            num(off, "x")?,
            num(off, "y")?,
            num(ext, "cx")?,
            num(ext, "cy")?,
            num(child_off, "x")?,
            num(child_off, "y")?,
            num(child_ext, "cx")?,
            num(child_ext, "cy")?,
        );
        if w <= 0.0 || h <= 0.0 || cw <= 0.0 || ch <= 0.0 {
            return None;
        }
        let gx = w / cw;
        let gy = h / ch;
        tx = (tx - cx) * gx + ox;
        ty = (ty - cy) * gy + oy;
        sx *= gx;
        sy *= gy;
    }
    Some([sx, sy, tx, ty])
}
fn placeholder<'a>(
    doc: &'a roxmltree::Document<'a>,
    idx: Option<&str>,
    kind: Option<&str>,
) -> Option<roxmltree::Node<'a, 'a>> {
    doc.descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "sp")
        .find(|n| {
            local(*n, "ph").is_some_and(|ph| {
                if let Some(index) = idx {
                    attr(ph, "idx") == Some(index)
                } else {
                    attr(ph, "type").unwrap_or("body") == kind.unwrap_or("body")
                }
            })
        })
}
fn content(node: roxmltree::Node<'_, '_>) -> String {
    node.descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "p")
        .map(|p| {
            p.descendants()
                .filter(|n| n.is_element() && n.tag_name().name() == "t")
                .filter_map(|n| n.text())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
fn rich_paragraphs(node: roxmltree::Node<'_, '_>, base: &TextStyle) -> Vec<RichParagraph> {
    let Some(body) = node
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "txBody")
    else {
        return Vec::new();
    };
    let mut paragraphs = Vec::new();
    for p in body
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "p")
    {
        let properties = p
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "pPr");
        let align = match properties.and_then(|n| attr(n, "algn")) {
            Some("ctr") => TextAlign::Center,
            Some("r") => TextAlign::Right,
            _ => TextAlign::Left,
        };
        let bullet = properties.is_some_and(|n| {
            n.children()
                .any(|v| v.is_element() && matches!(v.tag_name().name(), "buChar" | "buAutoNum"))
        });
        let mut runs = Vec::new();
        for run in p
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "r")
        {
            let Some(text) = run
                .children()
                .find(|n| n.is_element() && n.tag_name().name() == "t")
            else {
                continue;
            };
            let mut style = base.clone();
            style.align = align;
            if let Some(pr) = run
                .children()
                .find(|n| n.is_element() && n.tag_name().name() == "rPr")
            {
                if let Some(v) = attr(pr, "sz").and_then(|v| v.parse::<f64>().ok()) {
                    let v = v / 100.0;
                    if (1.0..=512.0).contains(&v) {
                        style.points = v;
                    }
                }
                if let Some(v) = attr(pr, "b") {
                    style.bold = matches!(v, "1" | "true");
                }
                if let Some(v) = attr(pr, "i") {
                    style.italic = matches!(v, "1" | "true");
                }
                if let Some(v) = attr(pr, "u") {
                    style.underline = v != "none";
                }
                if let Some(f) = local(pr, "latin").and_then(|n| attr(n, "typeface")) {
                    if !f.is_empty() && f.len() <= 256 {
                        style.family = f.into();
                    }
                }
                if let Some(c) = color(pr, "solidFill") {
                    style.color = c;
                }
            }
            runs.push(RichRun {
                text: text.text().unwrap_or("").into(),
                style,
            });
        }
        if runs.is_empty() {
            runs.push(RichRun {
                text: String::new(),
                style: base.clone(),
            });
        }
        paragraphs.push(RichParagraph {
            runs,
            align,
            bullet,
        });
    }
    if paragraphs.len() == 1 && paragraphs[0].runs.len() == 1 && !paragraphs[0].bullet {
        Vec::new()
    } else {
        paragraphs
    }
}
fn rich_edit_safe(node: roxmltree::Node<'_, '_>) -> bool {
    let Some(body) = node
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "txBody")
    else {
        return false;
    };
    let paragraphs = body
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "p")
        .collect::<Vec<_>>();
    if paragraphs.is_empty() {
        return false;
    }
    paragraphs.iter().all(|p| {
        p.children()
            .filter(|n| n.is_element())
            .all(|child| match child.tag_name().name() {
                "pPr" => {
                    child.attributes().all(|a| a.name() == "algn")
                        && child
                            .children()
                            .filter(|n| n.is_element())
                            .all(|n| matches!(n.tag_name().name(), "buChar" | "buNone"))
                }
                "r" => {
                    child
                        .children()
                        .filter(|n| n.is_element())
                        .all(|n| match n.tag_name().name() {
                            "t" => true,
                            "rPr" => {
                                n.attributes()
                                    .all(|a| matches!(a.name(), "sz" | "b" | "i" | "u"))
                                    && n.children().filter(|c| c.is_element()).all(|c| {
                                        match c.tag_name().name() {
                                            "latin" => {
                                                c.attributes().all(|a| a.name() == "typeface")
                                            }
                                            "solidFill" => c
                                                .children()
                                                .filter(|v| v.is_element())
                                                .all(|v| v.tag_name().name() == "srgbClr"),
                                            _ => false,
                                        }
                                    })
                            }
                            _ => false,
                        })
                }
                _ => false,
            })
    })
}
fn target(base: &str, value: &str) -> Option<String> {
    if value.contains([':', '\\', '?', '#']) || value.chars().any(char::is_control)
        || matches!(value.rsplit('/').next(), None | Some("" | "." | ".."))
    {
        return None;
    }
    let (parent, path) = match value.strip_prefix('/') {
        Some(path) => (None, path),
        None => (base.rsplit_once('/').map(|(parent, _)| parent), value),
    };
    let mut parts: Vec<_> = parent.into_iter().flat_map(|dir| dir.split('/')).collect();
    for segment in path.split('/') {
        match segment {
            "" => return None,
            "." => {}
            ".." => {
                parts.pop()?;
            }
            x => parts.push(x),
        }
    }
    Some(parts.join("/"))
}
fn internal_relationship(rel: roxmltree::Node<'_, '_>) -> bool {
    rel.attribute("TargetMode").is_none_or(|mode| mode == "Internal")
}
fn color(node: roxmltree::Node<'_, '_>, name: &str) -> Option<[u8; 3]> {
    let shape = local(node, name)?;
    let val = attr(local(shape, "srgbClr")?, "val")?;
    if val.len() != 6 || !val.is_ascii() {
        return None;
    }
    Some([
        u8::from_str_radix(&val[0..2], 16).ok()?,
        u8::from_str_radix(&val[2..4], 16).ok()?,
        u8::from_str_radix(&val[4..6], 16).ok()?,
    ])
}
fn resolved_color(
    node: roxmltree::Node<'_, '_>,
    palette: &HashMap<String, [u8; 3]>,
    aliases: &HashMap<String, String>,
) -> Option<[u8; 3]> {
    if let Some(c) = local(node, "srgbClr").and_then(|n| attr(n, "val")) {
        if c.len() == 6 && c.is_ascii() {
            return Some([
                u8::from_str_radix(&c[0..2], 16).ok()?,
                u8::from_str_radix(&c[2..4], 16).ok()?,
                u8::from_str_radix(&c[4..6], 16).ok()?,
            ]);
        }
    }
    if let Some(value) = local(node, "schemeClr").and_then(|n| attr(n, "val")) {
        return palette
            .get(aliases.get(value).map(String::as_str).unwrap_or(value))
            .copied();
    }
    None
}
fn decoration(
    node: roxmltree::Node<'_, '_>,
    width: f64,
    height: f64,
    palette: &HashMap<String, [u8; 3]>,
    aliases: &HashMap<String, String>,
) -> Option<SlideObject> {
    if local(node, "ph").is_some() {
        return None;
    }
    let xfrm = local(node, "xfrm")?;
    if attr(xfrm, "rot").is_some_and(|v| v != "0") {
        return None;
    }
    let (off, ext) = (local(xfrm, "off")?, local(xfrm, "ext")?);
    let t = group_transform(node)?;
    let (x, y, w, h) = (
        num(off, "x")?,
        num(off, "y")?,
        num(ext, "cx")?,
        num(ext, "cy")?,
    );
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let preset = local(node, "prstGeom")
        .and_then(|n| attr(n, "prst"))
        .unwrap_or("rect");
    let kind = match preset {
        "rect" => ObjectKind::Rectangle,
        "ellipse" => ObjectKind::Ellipse,
        "line" => ObjectKind::Line,
        name if crate::geometry::definition(name).is_some() => ObjectKind::Rectangle,
        _ => return None,
    };
    let fill = local(node, "solidFill").and_then(|n| resolved_color(n, palette, aliases))?;
    let stroke = local(node, "ln")
        .and_then(|n| resolved_color(n, palette, aliases))
        .unwrap_or(fill);
    Some(SlideObject {
        id: 0,
        group_id: None,
        x: (x * t[0] + t[2]) / width * 720.0,
        y: (y * t[1] + t[3]) / height * 405.0,
        width: w * t[0] / width * 720.0,
        height: h * t[1] / height * 405.0,
        rotation_degrees: 0.0,
        kind,
        preset: read_preset(node).ok()?,
        fill,
        stroke,
        fill_visible: true,
        stroke_visible: true,
        text: content(node),
        text_style: TextStyle::default(),
        paragraphs: Vec::new(),
        media: Default::default(),
        cells: Vec::new(),
        chart: None,
    })
}
/// Shapes of a SmartArt drawing part (`dsp:drawing`), placed in the frame at `frame` (EMU origin and scale).
fn smartart_shapes(
    bytes: &[u8],
    frame: [f64; 4],
    width: f64,
    height: f64,
    palette: &HashMap<String, [u8; 3]>,
    aliases: &HashMap<String, String>,
) -> Vec<SlideObject> {
    let Ok(doc) = xml(bytes) else { return Vec::new() };
    fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
        n.children().find(|c| c.is_element() && c.tag_name().name() == name)
    }
    let mut out = Vec::new();
    for sp in doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "sp").take(500) {
        let Some(props) = child(sp, "spPr") else { continue };
        let Some(xfrm) = child(props, "xfrm") else { continue };
        if attr(xfrm, "rot").is_some_and(|v| v != "0") || attr(xfrm, "flipH").is_some_and(|v| v != "0") || attr(xfrm, "flipV").is_some_and(|v| v != "0") {
            continue;
        }
        let (Some(off), Some(ext)) = (child(xfrm, "off"), child(xfrm, "ext")) else { continue };
        let (Some(x), Some(y), Some(w), Some(h)) = (num(off, "x"), num(off, "y"), num(ext, "cx"), num(ext, "cy")) else { continue };
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        let preset = child(props, "prstGeom").and_then(|n| attr(n, "prst")).unwrap_or("rect");
        let kind = match preset {
            "rect" => ObjectKind::Rectangle,
            "ellipse" => ObjectKind::Ellipse,
            "line" => ObjectKind::Line,
            name if crate::geometry::definition(name).is_some() => ObjectKind::Rectangle,
            _ => continue,
        };
        let style = child(sp, "style");
        let style_color = |name: &str| style.and_then(|s| child(s, name)).and_then(|n| resolved_color(n, palette, aliases));
        let no_fill = child(props, "noFill").is_some();
        let fill = child(props, "solidFill").and_then(|n| resolved_color(n, palette, aliases)).or_else(|| style_color("fillRef"));
        let line = child(props, "ln");
        let no_line = line.is_some_and(|l| child(l, "noFill").is_some());
        let stroke = line.and_then(|l| child(l, "solidFill")).and_then(|n| resolved_color(n, palette, aliases)).or_else(|| style_color("lnRef"));
        let mut text_style = TextStyle { align: TextAlign::Center, ..TextStyle::default() };
        if let Some(color) = local(sp, "rPr").and_then(|r| child(r, "solidFill")).and_then(|n| resolved_color(n, palette, aliases)).or_else(|| style_color("fontRef")) {
            text_style.color = color;
        }
        if let Some(points) = local(sp, "rPr").and_then(|r| attr(r, "sz")).and_then(|v| v.parse::<f64>().ok()).map(|v| v / 100.0).filter(|v| (1.0..=512.0).contains(v)) {
            text_style.points = points;
        }
        let [fx, fy, sx, sy] = frame;
        out.push(SlideObject {
            id: 0,
            group_id: None,
            x: (fx + x * sx) / width * 720.0,
            y: (fy + y * sy) / height * 405.0,
            width: w * sx / width * 720.0,
            height: h * sy / height * 405.0,
            rotation_degrees: 0.0,
            kind,
            preset: if preset == "rect" || matches!(preset, "ellipse" | "line") { None } else { read_preset(sp).ok().flatten() },
            fill: fill.unwrap_or([255, 255, 255]),
            stroke: stroke.or(fill).unwrap_or([0, 0, 0]),
            fill_visible: fill.is_some() && !no_fill,
            stroke_visible: stroke.is_some() && !no_line,
            text: content(sp),
            text_style,
            paragraphs: Vec::new(),
            media: Default::default(),
            cells: Vec::new(),
            chart: None,
        });
    }
    out
}
/// Opens ordinary PPTX packages, retaining all original parts for lossless overlay.
/// Objects outside the editable subset remain in the package, but may not appear on the canvas.
pub fn import(bytes: &[u8]) -> Result<(Presentation, Source), String> {
    if bytes.len() as u64 > MAX_MEDIA_FILE {
        return Err("PPTX exceeds limit".into());
    }
    let mut z = ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let presentation_bytes = read(&mut z, "ppt/presentation.xml")?;
    let rel = read(&mut z, "ppt/_rels/presentation.xml.rels")?;
    let p = xml(&presentation_bytes)?;
    let rel = xml(&rel)?;
    let mut targets = HashMap::new();
    for r in rel
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "Relationship" && internal_relationship(*n)
            && attr(*n, "Type").is_some_and(|kind| kind.ends_with("/slide")))
    {
        if let (Some(id), Some(t)) = (attr(r, "Id"), attr(r, "Target")) {
            if let Some(path) = target("ppt/presentation.xml", t) {
                targets.insert(id.to_owned(), path);
            }
        }
    }
    let size = local(p.root_element(), "sldSz");
    let width = size.and_then(|n| num(n, "cx")).unwrap_or(9144000.0);
    let height = size.and_then(|n| num(n, "cy")).unwrap_or(5143500.0);
    if width <= 0.0 || height <= 0.0 {
        return Err("Invalid slide size".into());
    }
    let presentation_text = std::str::from_utf8(&presentation_bytes).map_err(|e| e.to_string())?;
    let mut paths = Vec::new();
    if let Some(list) = p.root_element().children().find(|n| n.is_element() && n.tag_name().name() == "sldIdLst") {
        for slide in list.children().filter(|n| n.is_element() && n.tag_name().name() == "sldId") {
            let id = slide.attribute(("http://schemas.openxmlformats.org/officeDocument/2006/relationships", "id"))
                .ok_or("Missing or invalid PPTX slide list")?;
            let path = targets.get(id).ok_or("Missing or invalid PPTX slide list")?;
            paths.push((path.clone(), id.to_owned(), presentation_text[slide.range()].to_owned()));
        }
    }
    if paths.is_empty() || paths.len() > MAX_SLIDES {
        return Err("Missing or invalid PPTX slide list".into());
    }
    let mut deck = Presentation::new();
    let mut slides = Vec::new();
    let mut notes_theme = None;
    for (index, (path, rel_id, presentation_entry)) in paths.into_iter().enumerate() {
        if index > 0 {
            deck.add()?;
        }
        let slide_bytes = read(&mut z, &path)?;
        let tree = xml(&slide_bytes)?;
        let parsed_timing = parse_timing(tree.root_element());
        let timing = parsed_timing.unwrap_or_default();
        deck.set_timing(timing)?;
        let hidden = matches!(tree.root_element().attribute("show"), Some("0" | "false"));
        deck.set_hidden(hidden)?;
        let mut objects = Vec::new();
        let mut group_ids: HashMap<usize, u64> = HashMap::new();
        let (directory, filename) = path.rsplit_once('/').ok_or("Invalid slide path")?;
        let relpath = format!("{directory}/_rels/{filename}.rels");
        let relbytes = read(&mut z, &relpath).ok();
        let mut slide_targets = HashMap::new();
        let mut layout_target = None;
        let mut note_links = 0;
        let mut notes_path = None;
        if let Some(ref relbytes) = relbytes {
            let relationships = xml(relbytes)?;
            for r in relationships
                .descendants()
                .filter(|n| n.is_element() && n.tag_name().name() == "Relationship")
            {
                let kind = attr(r, "Type").unwrap_or("");
                if kind.ends_with("/notesSlide") {
                    note_links += 1;
                    if internal_relationship(r) {
                        notes_path = attr(r, "Target").and_then(|v| target(&path, v));
                    }
                }
                if !internal_relationship(r) {
                    continue;
                }
                if kind.ends_with("/slideLayout") {
                    layout_target = attr(r, "Target").filter(|v| target(&path, v).is_some()).map(str::to_owned);
                }
                if let (Some(id), Some(value)) = (attr(r, "Id"), attr(r, "Target")) {
                    if let Some(target) = target(&path, value) {
                        slide_targets.insert(id.to_owned(), target);
                    }
                }
            }
        }
        let has_notes = note_links > 0;
        if note_links != 1 {
            notes_path = None;
        }
        let layout_path = layout_target.as_deref().and_then(|v| target(&path, v));
        let layout_bytes = layout_path.as_deref().and_then(|p| read(&mut z, p).ok());
        let layout_doc = layout_bytes.as_ref().and_then(|b| xml(b).ok());
        let master_path = layout_path.as_ref().and_then(|p| {
            let (dir, file) = p.rsplit_once('/')?;
            let bytes = read(&mut z, &format!("{dir}/_rels/{file}.rels")).ok()?;
            let doc = xml(&bytes).ok()?;
            let v = doc
                .descendants()
                .find(|n| {
                    n.is_element()
                        && n.tag_name().name() == "Relationship"
                        && internal_relationship(*n)
                        && attr(*n, "Type").is_some_and(|v| v.ends_with("/slideMaster"))
                })
                .and_then(|n| attr(n, "Target"))?;
            target(p, v)
        });
        let master_bytes = master_path.as_deref().and_then(|p| read(&mut z, p).ok());
        let master_doc = master_bytes.as_ref().and_then(|b| xml(b).ok());
        let theme_path = master_path.as_ref().and_then(|p| {
            let (dir, file) = p.rsplit_once('/')?;
            let bytes = read(&mut z, &format!("{dir}/_rels/{file}.rels")).ok()?;
            let doc = xml(&bytes).ok()?;
            let value = doc
                .descendants()
                .find(|n| {
                    n.is_element()
                        && n.tag_name().name() == "Relationship"
                        && internal_relationship(*n)
                        && attr(*n, "Type").is_some_and(|v| v.ends_with("/theme"))
                })
                .and_then(|n| attr(n, "Target"))?;
            target(p, value)
        });
        let theme_bytes = theme_path.as_deref().and_then(|p| read(&mut z, p).ok());
        let theme_doc = theme_bytes.as_ref().and_then(|b| xml(b).ok());
        if notes_theme.is_none() && theme_doc.is_some() {
            notes_theme = theme_path;
        }
        let mut palette = HashMap::new();
        if let Some(theme) = theme_doc.as_ref() {
            if let Some(scheme) = local(theme.root_element(), "clrScheme") {
                for entry in scheme.children().filter(|n| n.is_element()) {
                    let value = local(entry, "srgbClr")
                        .and_then(|n| attr(n, "val"))
                        .or_else(|| local(entry, "sysClr").and_then(|n| attr(n, "lastClr")));
                    if let Some(v) = value {
                        if v.len() == 6 && v.is_ascii() {
                            if let (Ok(r), Ok(g), Ok(b)) = (
                                u8::from_str_radix(&v[0..2], 16),
                                u8::from_str_radix(&v[2..4], 16),
                                u8::from_str_radix(&v[4..6], 16),
                            ) {
                                palette.insert(entry.tag_name().name().to_owned(), [r, g, b]);
                            }
                        }
                    }
                }
            }
        }
        let mut aliases = HashMap::new();
        if let Some(master) = master_doc.as_ref() {
            if let Some(map) = local(master.root_element(), "clrMap") {
                for a in map.attributes() {
                    aliases.insert(a.name().to_owned(), a.value().to_owned());
                }
            }
        }
        let background = [Some(&tree), layout_doc.as_ref(), master_doc.as_ref()]
            .into_iter()
            .flatten()
            .find_map(|doc| {
                local(doc.root_element(), "bg")
                    .and_then(|bg| resolved_color(bg, &palette, &aliases))
            })
            .unwrap_or([255, 255, 255]);
        let mut decorations = Vec::new();
        for doc in [master_doc.as_ref(), layout_doc.as_ref()]
            .into_iter()
            .flatten()
        {
            for shape in doc.descendants().filter(|n| {
                n.is_element()
                    && n.tag_name().name() == "sp"
                    && n.parent()
                        .is_some_and(|p| matches!(p.tag_name().name(), "spTree" | "grpSp"))
            }) {
                if let Some(o) = decoration(shape, width, height, &palette, &aliases) {
                    decorations.push(o);
                }
            }
        }
        for node in tree.descendants().filter(|n| {
            n.is_element()
                && matches!(n.tag_name().name(), "sp" | "pic" | "graphicFrame")
                && n.parent()
                    .is_some_and(|p| matches!(p.tag_name().name(), "spTree" | "grpSp"))
        }) {
            let Some(id) = local(node, "cNvPr").and_then(|n| attr(n, "id")) else {
                continue;
            };
            let ph = local(node, "ph");
            let idx = ph.and_then(|n| attr(n, "idx"));
            let ph_type = ph.and_then(|n| attr(n, "type"));
            let inherited = if ph.is_some() {
                layout_doc
                    .as_ref()
                    .and_then(|doc| placeholder(doc, idx, ph_type))
                    .or_else(|| {
                        master_doc
                            .as_ref()
                            .and_then(|doc| placeholder(doc, idx, ph_type))
                    })
            } else {
                None
            };
            let outline_role = ph.map(|_| {
                let kind = ph_type.or_else(|| inherited.and_then(|shape| local(shape, "ph")).and_then(|n| attr(n, "type")));
                match kind {
                    Some("title" | "ctrTitle") => OutlineRole::Title,
                    Some("dt" | "ftr" | "hdr" | "sldNum") => OutlineRole::Footer,
                    _ => OutlineRole::Body,
                }
            });
            let explicit = local(node, "xfrm");
            let Some(xfrm) = explicit
                .or_else(|| inherited.and_then(|n| local(n, "xfrm")))
                .or_else(|| {
                    if ph.is_some() {
                        master_doc
                            .as_ref()
                            .and_then(|doc| placeholder(doc, idx, ph_type))
                            .and_then(|n| local(n, "xfrm"))
                    } else {
                        None
                    }
                })
            else {
                continue;
            };
            if matches!(attr(xfrm, "flipH"), Some("1" | "true"))
                || matches!(attr(xfrm, "flipV"), Some("1" | "true"))
            {
                continue;
            }
            let Some(transform) = group_transform(node) else {
                continue;
            };
            let rotation = attr(xfrm, "rot")
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(0.0)
                / 60000.0;
            if rotation.rem_euclid(360.0) != 0.0
                && ((transform[0] * 720.0 / width) - (transform[1] * 405.0 / height)).abs() > 1e-9
            {
                continue;
            }
            let (Some(off), Some(ext)) = (local(xfrm, "off"), local(xfrm, "ext")) else {
                continue;
            };
            let (Some(x), Some(y), Some(w), Some(h)) =
                (num(off, "x"), num(off, "y"), num(ext, "cx"), num(ext, "cy"))
            else {
                continue;
            };
            if w <= 0.0 || h <= 0.0 {
                continue;
            }
            let preset = local(node, "prstGeom")
                .and_then(|n| attr(n, "prst"))
                .unwrap_or("rect");
            let mut chart_part = None;
            let mut chart_data = None;
            let kind = if node.tag_name().name() == "pic" {
                ObjectKind::Picture
            } else if node.tag_name().name() == "graphicFrame" && local(node, "tbl").is_some() {
                ObjectKind::Table
            } else if node.tag_name().name() == "graphicFrame"
                && local(node, "graphicData").and_then(|n| attr(n, "uri")) == Some("http://schemas.openxmlformats.org/drawingml/2006/diagram")
            {
                // SmartArt: show the cached shapes of its drawing part; the diagram parts stay untouched.
                let drawing = local(node, "relIds")
                    .and_then(|n| attr(n, "dm"))
                    .and_then(|rid| slide_targets.get(rid))
                    .and_then(|data| read(&mut z, data).ok())
                    .and_then(|bytes| {
                        let doc = xml(&bytes).ok()?;
                        let id = local(doc.root_element(), "dataModelExt").and_then(|n| attr(n, "relId"))?.to_owned();
                        slide_targets.get(&id).cloned()
                    });
                if let Some(bytes) = drawing.and_then(|path| read(&mut z, &path).ok()) {
                    decorations.extend(smartart_shapes(
                        &bytes,
                        [x * transform[0] + transform[2], y * transform[1] + transform[3], transform[0], transform[1]],
                        width,
                        height,
                        &palette,
                        &aliases,
                    ));
                }
                continue;
            } else if node.tag_name().name() == "graphicFrame" {
                let Some(part) = local(node, "graphicData")
                    .filter(|n| attr(*n, "uri") == Some("http://schemas.openxmlformats.org/drawingml/2006/chart"))
                    .and_then(|n| local(n, "chart"))
                    .and_then(|n| attr(n, "id"))
                    .and_then(|rid| slide_targets.get(rid))
                    .cloned()
                else {
                    continue;
                };
                let Some(parsed) = read(&mut z, &part).ok().and_then(|bytes| crate::chart::from_drawingml(&bytes)) else {
                    continue;
                };
                chart_part = Some(part);
                chart_data = Some(parsed);
                ObjectKind::Chart
            } else {
                match preset {
                    "rect" => {
                        if local(node, "txBody").is_some() {
                            ObjectKind::Text
                        } else {
                            ObjectKind::Rectangle
                        }
                    }
                    "ellipse" => ObjectKind::Ellipse,
                    "line" => ObjectKind::Line,
                    name if crate::geometry::definition(name).is_some() => ObjectKind::Rectangle,
                    _ => continue,
                }
            };
            let parsed_preset = if matches!(kind, ObjectKind::Rectangle) { match read_preset(node) { Ok(p) => p, Err(_) => continue } } else { None };
            let media = if matches!(kind, ObjectKind::Picture) {
                let Some(embed) = local(node, "blip").and_then(|n| attr(n, "embed")) else {
                    continue;
                };
                let Some(target) = slide_targets.get(embed) else {
                    continue;
                };
                read(&mut z, target)?
            } else {
                Vec::new()
            };
            let cells = if matches!(kind, ObjectKind::Table) {
                let table = local(node, "tbl").unwrap();
                let rows = table
                    .children()
                    .filter(|n| n.is_element() && n.tag_name().name() == "tr")
                    .map(|r| {
                        r.children()
                            .filter(|n| n.is_element() && n.tag_name().name() == "tc")
                            .map(content)
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>();
                if rows.is_empty()
                    || rows[0].is_empty()
                    || rows.iter().any(|r| r.len() != rows[0].len())
                {
                    continue;
                }
                rows
            } else {
                Vec::new()
            };
            let text = if matches!(kind, ObjectKind::Picture | ObjectKind::Table | ObjectKind::Chart) {
                String::new()
            } else {
                content(node)
            };
            let object_id = match chart_data {
                Some(chart) => deck.insert_chart(chart)?,
                None => deck.insert_content(kind, text, media, cells)?,
            };
            let mut object = deck.slides()[index]
                .objects
                .iter()
                .find(|o| o.id == object_id)
                .unwrap()
                .clone();
            if let Some(group) = node
                .ancestors()
                .filter(|n| n.is_element() && n.tag_name().name() == "grpSp")
                .last()
            {
                let key = group.range().start;
                let id = *group_ids.entry(key).or_insert(object.id);
                object.group_id = Some(id);
            }
            object.x = (x * transform[0] + transform[2]) / width * 720.0;
            object.y = (y * transform[1] + transform[3]) / height * 405.0;
            object.width = w * transform[0] / width * 720.0;
            object.height = h * transform[1] / height * 405.0;
            object.rotation_degrees = rotation.rem_euclid(360.0);
            object.preset = parsed_preset;
            let props = node
                .children()
                .find(|n| n.is_element() && n.tag_name().name() == "spPr");
            let inherited_props = inherited.and_then(|n| {
                n.children()
                    .find(|c| c.is_element() && c.tag_name().name() == "spPr")
            });
            let fill_node = props
                .and_then(|p| {
                    p.children().find(|n| {
                        n.is_element() && matches!(n.tag_name().name(), "solidFill" | "noFill")
                    })
                })
                .or_else(|| {
                    inherited_props.and_then(|p| {
                        p.children().find(|n| {
                            n.is_element() && matches!(n.tag_name().name(), "solidFill" | "noFill")
                        })
                    })
                });
            object.fill_visible = fill_node.is_some_and(|n| n.tag_name().name() == "solidFill");
            if let Some(c) = fill_node.and_then(|n| resolved_color(n, &palette, &aliases)) {
                object.fill = c;
            }
            let line_node = props
                .and_then(|p| {
                    p.children()
                        .find(|n| n.is_element() && n.tag_name().name() == "ln")
                })
                .or_else(|| {
                    inherited_props.and_then(|p| {
                        p.children()
                            .find(|n| n.is_element() && n.tag_name().name() == "ln")
                    })
                });
            object.stroke_visible = line_node.is_some_and(|n| {
                !n.children()
                    .any(|c| c.is_element() && c.tag_name().name() == "noFill")
            });
            if let Some(c) = line_node.and_then(|n| resolved_color(n, &palette, &aliases)) {
                object.stroke = c;
            }
            if let Some(properties) = local(node, "rPr")
                .or_else(|| inherited.and_then(|n| local(n, "rPr").or_else(|| local(n, "defRPr"))))
            {
                let style = &mut object.text_style;
                if let Some(v) = attr(properties, "sz").and_then(|v| v.parse::<f64>().ok()) {
                    let points = v / 100.0;
                    if (1.0..=512.0).contains(&points) {
                        style.points = points;
                    }
                }
                style.bold = matches!(attr(properties, "b"), Some("1" | "true"));
                style.italic = matches!(attr(properties, "i"), Some("1" | "true"));
                style.underline = attr(properties, "u").is_some_and(|v| v != "none");
                if let Some(family) = local(properties, "latin").and_then(|n| attr(n, "typeface")) {
                    if !family.is_empty() && family.len() <= 256 {
                        style.family = family.to_owned();
                    }
                }
                if let Some(c) = color(properties, "solidFill") {
                    style.color = c;
                }
            }
            if let Some(properties) =
                local(node, "pPr").or_else(|| inherited.and_then(|n| local(n, "pPr")))
            {
                object.text_style.align = match attr(properties, "algn") {
                    Some("ctr") => TextAlign::Center,
                    Some("r") => TextAlign::Right,
                    _ => TextAlign::Left,
                };
            }
            object.paragraphs = rich_paragraphs(node, &object.text_style);
            if !object.paragraphs.is_empty()
                && object
                    .paragraphs
                    .iter()
                    .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
                    .collect::<Vec<_>>()
                    .join("\n")
                    != object.text
            {
                object.paragraphs.clear();
            }
            deck.update_object(object.clone())?;
            objects.push(ObjectSource {
                object_id,
                xml_id: id.into(),
                xml_type: node.tag_name().name().into(),
                original: object,
                text_editable: node.tag_name().name() == "sp"
                    && node
                        .descendants()
                        .any(|n| n.is_element() && n.tag_name().name() == "t"),
                writable_cells: local(node, "tbl")
                    .map(|table| {
                        table
                            .children()
                            .filter(|n| n.is_element() && n.tag_name().name() == "tr")
                            .map(|r| {
                                r.children()
                                    .filter(|n| n.is_element() && n.tag_name().name() == "tc")
                                    .map(|c| {
                                        c.descendants()
                                            .any(|n| n.is_element() && n.tag_name().name() == "t")
                                    })
                                    .collect()
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                transform,
                inherited_geometry: explicit.is_none(),
                rich_safe: node.tag_name().name() == "sp" && rich_edit_safe(node),
                outline_role,
                chart_part,
                crop: if node.tag_name().name() == "pic" { picture_crop(node) } else { None },
            });
        }
        let (animations, animations_editable) = match local(tree.root_element(), "timing") {
            None => (Vec::new(), true),
            Some(timing) => {
                let (found, complete) = crate::animation::read_pptx_timing(timing);
                let mut mapped = Vec::new();
                let mut complete = complete;
                for mut a in found {
                    match objects.iter().find(|o| o.xml_id.parse::<u64>().ok() == Some(a.object)) {
                        Some(o) => {
                            a.object = o.object_id;
                            mapped.push(a);
                        }
                        None => complete = false,
                    }
                }
                (mapped, complete)
            }
        };
        let animations = if deck.set_slide_animations(animations.clone()).is_ok() { animations } else { Vec::new() };
        let animations_editable = animations_editable && deck.slides()[index].animations == animations;
        let notes_cloneable = if let Some(ref note) = notes_path {
            if note.starts_with("ppt/notesSlides/") {
                if let Some((dir, file)) = note.rsplit_once('/') {
                    let relpath = format!("{dir}/_rels/{file}.rels");
                    read(&mut z, note).is_ok()
                        && read(&mut z, &relpath)
                            .ok()
                            .and_then(|bytes| {
                                xml(&bytes).ok().map(|doc| {
                                    doc.descendants().any(|n| {
                                        n.is_element()
                                            && n.tag_name().name() == "Relationship"
                                            && attr(n, "Type")
                                                .is_some_and(|v| v.ends_with("/slide"))
                                    })
                                })
                            })
                            .unwrap_or(false)
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            !has_notes
        };
        let (notes, notes_editable) = notes_path.as_deref()
            .and_then(|name| read(&mut z, name).ok())
            .and_then(|bytes| notes::read(&bytes).ok())
            .unwrap_or_default();
        let represented: HashSet<_> = objects.iter().map(|o| o.xml_id.as_str()).collect();
        let unsupported_visual = tree.descendants().filter(|n| n.is_element()).find_map(|n| {
            let name = n.tag_name().name();
            if matches!(name, "gradFill" | "pattFill" | "custGeom" | "videoFile" | "audioFile" | "oleObj")
                // A picture's own crop is drawn (see `picture_crop`); a crop anywhere else is not.
                || (name == "srcRect"
                    && n.attributes().any(|a| a.value() != "0")
                    && !(n.parent_element().is_some_and(|p| p.tag_name().name() == "blipFill")
                        && n.ancestors().nth(2).is_some_and(|a| a.tag_name().name() == "pic")
                        && picture_crop(n.ancestors().nth(2).unwrap()).is_some()))
                || (name == "blipFill" && !n.ancestors().any(|a| a.is_element() && a.tag_name().name() == "pic"))
            {
                return Some(name.to_owned());
            }
            let in_tree = n.parent_element().is_some_and(|p| matches!(p.tag_name().name(), "spTree" | "grpSp"));
            if in_tree && !matches!(name, "nvGrpSpPr" | "grpSpPr" | "grpSp" | "extLst") {
                let id = local(n, "cNvPr").and_then(|tag| attr(tag, "id"));
                if id.is_none_or(|id| !represented.contains(id)) {
                    return Some(format!("{name} {}", id.unwrap_or("")));
                }
            }
            None
        }).or_else(|| [layout_doc.as_ref(), master_doc.as_ref()].into_iter().flatten().find_map(|doc| {
            doc.descendants().find(|n| n.is_element() && (matches!(n.tag_name().name(), "pic" | "graphicFrame" | "cxnSp")
                || n.tag_name().name() == "bg" && n.descendants().any(|child| child.is_element() && matches!(child.tag_name().name(), "gradFill" | "blipFill" | "pattFill"))))
                .map(|n| format!("master/layout {}", n.tag_name().name()))
        }));
        slides.push(SlideSource {
            unsupported_visual,
            slide_id: deck.slides()[index].id,
            path,
            presentation_entry,
            rel_id,
            layout_target,
            has_notes,
            notes_path,
            notes_cloneable,
            notes,
            notes_editable,
            background,
            decorations,
            objects,
            timing,
            hidden,
            timing_editable: parsed_timing.is_some(),
            animations,
            animations_editable,
        });
    }
    for (index, slide) in slides.iter_mut().enumerate().filter(|(_, slide)| !slide.notes.is_empty()) {
        deck.select(index)?;
        if deck.set_notes(&slide.notes).is_err() {
            slide.notes.clear();
            slide.notes_editable = false;
        }
    }
    deck.select(0)?;
    let state = deck.history.snapshot();
    deck.history = SnapshotHistory::new(state, HISTORY_LIMIT);
    let can_delete = read(&mut z, "_rels/.rels")
        .ok()
        .and_then(|bytes| {
            xml(&bytes).ok().map(|doc| {
                doc.descendants().any(|n| {
                    n.is_element()
                        && n.tag_name().name() == "Relationship"
                        && internal_relationship(n)
                        && attr(n, "Type").is_some_and(|v| v.ends_with("/officeDocument"))
                        && attr(n, "Target")
                            .and_then(|s| target("root.xml", s))
                            .as_deref()
                            == Some("ppt/presentation.xml")
                })
            })
        })
        .unwrap_or(false);
    let notes_master = notes::Master::plan(&mut z, p.root_element(), rel.root_element(), notes_theme);
    Ok((
        deck,
        Source {
            bytes: bytes.to_vec(),
            slides,
            width,
            height,
            can_delete,
            notes_master,
        },
    ))
}
fn replace_attr(
    node: roxmltree::Node<'_, '_>,
    name: &str,
    value: String,
    source: &str,
    patches: &mut Vec<(Range<usize>, String)>,
) -> Result<(), String> {
    let a = node
        .attributes()
        .find(|a| a.name() == name)
        .ok_or("Missing PPTX geometry")?;
    let range = a.range();
    let original = &source[range.clone()];
    let q = original.find('=').ok_or("Invalid attribute")?;
    patches.push((range, format!("{}=\"{}\"", &original[..q], value)));
    Ok(())
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\r', "&#13;")
}
fn patch_text(
    node: roxmltree::Node<'_, '_>,
    value: &str,
    source: &str,
    patches: &mut Vec<(Range<usize>, String)>,
) -> Result<(), String> {
    let texts = node
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "t")
        .collect::<Vec<_>>();
    if texts.is_empty() || value.contains('\n') {
        return Err("Saving this PPTX text edit is not supported yet".into());
    }
    for (i, n) in texts.iter().enumerate() {
        let range = n.range();
        let fragment = &source[range.clone()];
        if let Some(open) = fragment.strip_suffix("/>") {
            let tag = open
                .strip_prefix('<')
                .and_then(|s| s.split_whitespace().next())
                .ok_or("Invalid text element")?;
            if i == 0 {
                patches.push((range, format!("{open}>{}</{tag}>", escape(value))));
            }
            continue;
        }
        let begin = fragment.find('>').ok_or("Invalid text element")? + 1;
        let end = fragment.rfind('<').ok_or("Invalid text element")?;
        if begin > end {
            return Err("Invalid text element".into());
        }
        patches.push((
            range.start + begin..range.start + end,
            if i == 0 { escape(value) } else { String::new() },
        ));
    }
    Ok(())
}
fn style_attrs(old: &TextStyle, new: &TextStyle) -> Vec<(&'static str, String)> {
    let mut attrs = Vec::new();
    if old.points != new.points {
        attrs.push(("sz", format!("{:.0}", new.points * 100.0)));
    }
    if old.bold != new.bold {
        attrs.push(("b", if new.bold { "1" } else { "0" }.into()));
    }
    if old.italic != new.italic {
        attrs.push(("i", if new.italic { "1" } else { "0" }.into()));
    }
    if old.underline != new.underline {
        attrs.push(("u", if new.underline { "sng" } else { "none" }.into()));
    }
    attrs
}
fn update_element(
    node: roxmltree::Node<'_, '_>,
    source: &str,
    attrs: &[(&str, String)],
    children: &[(&str, String)],
) -> Result<String, String> {
    let range = node.range();
    let mut value = source[range.clone()].to_owned();
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut missing = String::new();
    for (name, v) in attrs {
        if let Some(a) = node.attributes().find(|a| a.name() == *name) {
            let r = a.range();
            let original = &source[r.clone()];
            let eq = original.find('=').ok_or("Invalid style attribute")?;
            edits.push((
                r.start - range.start..r.end - range.start,
                format!("{}=\"{}\"", &original[..eq], escape(v)),
            ));
        } else {
            missing.push_str(&format!(" {name}=\"{}\"", escape(v)));
        }
    }
    let mut appended = String::new();
    for (name, xml) in children {
        if let Some(child) = node
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == *name)
        {
            let r = child.range();
            edits.push((r.start - range.start..r.end - range.start, xml.clone()));
        } else {
            appended.push_str(xml);
        }
    }
    let end = value.find('>').ok_or("Invalid style element")?;
    let insert = if value.as_bytes().get(end.wrapping_sub(1)) == Some(&b'/') {
        end - 1
    } else {
        end
    };
    if !missing.is_empty() {
        edits.push((insert..insert, missing));
    }
    edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    for (r, v) in edits {
        value.replace_range(r, &v)
    }
    if !appended.is_empty() {
        append_element_content(&mut value, &appended)?;
    }
    Ok(value)
}
fn patch_text_style(
    node: roxmltree::Node<'_, '_>,
    old: &TextStyle,
    new: &TextStyle,
    source: &str,
    patches: &mut Vec<(Range<usize>, String)>,
) -> Result<(), String> {
    let attrs = style_attrs(old, new);
    let mut children = Vec::new();
    if old.family != new.family {
        children.push(("latin",format!("<a:latin xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" typeface=\"{}\"/>",escape(&new.family))));
    }
    if old.color != new.color {
        children.push(("solidFill",format!("<a:solidFill xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:srgbClr val=\"{:02X}{:02X}{:02X}\"/></a:solidFill>",new.color[0],new.color[1],new.color[2])));
    }
    if !attrs.is_empty() || !children.is_empty() {
        let runs = node
            .descendants()
            .filter(|n| {
                n.is_element()
                    && matches!(n.tag_name().name(), "r" | "fld")
                    && n.children()
                        .any(|c| c.is_element() && c.tag_name().name() == "t")
            })
            .collect::<Vec<_>>();
        if runs.is_empty() {
            return Err("This PPTX text structure cannot be formatted".into());
        }
        for run in runs {
            if let Some(properties) = run
                .children()
                .find(|n| n.is_element() && n.tag_name().name() == "rPr")
            {
                patches.push((
                    properties.range(),
                    update_element(properties, source, &attrs, &children)?,
                ));
            } else {
                let start = run.range().start;
                let end = source[start..run.range().end]
                    .find('>')
                    .ok_or("Invalid PPTX text run")?
                    + start
                    + 1;
                let attributes = attrs
                    .iter()
                    .map(|(n, v)| format!(" {n}=\"{}\"", escape(v)))
                    .collect::<String>();
                let child = children.iter().map(|(_, v)| v.as_str()).collect::<String>();
                patches.push((end..end,format!("<a:rPr xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"{attributes}>{child}</a:rPr>")));
            }
        }
    }
    if old.align != new.align {
        let value = match new.align {
            TextAlign::Left => "l",
            TextAlign::Center => "ctr",
            TextAlign::Right => "r",
        };
        for paragraph in node
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "p")
        {
            if let Some(properties) = paragraph
                .children()
                .find(|n| n.is_element() && n.tag_name().name() == "pPr")
            {
                patches.push((
                    properties.range(),
                    update_element(properties, source, &[("algn", value.into())], &[])?,
                ));
            } else {
                let range = paragraph.range();
                let fragment = &source[range.clone()];
                let ppr = format!("<a:pPr xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" algn=\"{value}\"/>");
                if let Some(open) = fragment.strip_suffix("/>") {
                    let tag = open
                        .strip_prefix('<')
                        .and_then(|s| s.split_whitespace().next())
                        .ok_or("Invalid paragraph")?;
                    patches.push((range, format!("{open}>{ppr}</{tag}>")));
                } else {
                    let end = fragment.find('>').ok_or("Invalid paragraph")? + range.start + 1;
                    patches.push((end..end, ppr));
                }
            }
        }
    }
    Ok(())
}
fn rich_xml(paragraphs: &[RichParagraph]) -> String {
    paragraphs.iter().map(|p|{let align=match p.align{TextAlign::Left=>"l",TextAlign::Center=>"ctr",TextAlign::Right=>"r"};let bullet=if p.bullet{"<a:buChar char=\"•\"/>"}else{"<a:buNone/>"};let runs=p.runs.iter().map(|r|{let s=&r.style;let underline=if s.underline{"sng"}else{"none"};format!("<a:r><a:rPr sz=\"{:.0}\" b=\"{}\" i=\"{}\" u=\"{underline}\"><a:solidFill><a:srgbClr val=\"{:02X}{:02X}{:02X}\"/></a:solidFill><a:latin typeface=\"{}\"/></a:rPr><a:t xml:space=\"preserve\">{}</a:t></a:r>",s.points*100.0,s.bold as u8,s.italic as u8,s.color[0],s.color[1],s.color[2],escape(&s.family),escape(&r.text))}).collect::<String>();format!("<a:p xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:pPr algn=\"{align}\">{bullet}</a:pPr>{runs}</a:p>")}).collect()
}
fn relation_owner(path: &str) -> Option<String> {
    if path == "_rels/.rels" {
        return Some(String::new());
    }
    let (dir, file) = path.rsplit_once("/_rels/")?;
    Some(format!("{dir}/{}", file.strip_suffix(".rels")?))
}
fn prune_deleted(
    input: &mut ZipArchive<Cursor<&[u8]>>,
    source: &Source,
    deck: &Presentation,
    replacements: &mut HashMap<String, Vec<u8>>,
) -> Result<HashSet<String>, String> {
    let deleted = source
        .slides
        .iter()
        .filter(|r| !deck.slides().iter().any(|s| s.id == r.slide_id))
        .collect::<Vec<_>>();
    if deleted.is_empty() {
        return Ok(HashSet::new());
    }
    let deleted_ids = deleted
        .iter()
        .map(|s| s.rel_id.as_str())
        .collect::<HashSet<_>>();
    let mut graph: HashMap<String, Vec<String>> = HashMap::new();
    let mut rel_files = HashMap::new();
    let names = (0..input.len())
        .map(|i| {
            input
                .by_index(i)
                .map(|f| f.name().to_owned())
                .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    for name in names.iter().filter(|n| n.ends_with(".rels")) {
        let Some(owner) = relation_owner(name) else {
            continue;
        };
        let bytes = read(input, name)?;
        let document = xml(&bytes)?;
        let mut edges = Vec::new();
        let mut removed = Vec::new();
        for rel in document
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "Relationship")
        {
            if owner == "ppt/presentation.xml"
                && attr(rel, "Id").is_some_and(|id| deleted_ids.contains(id))
            {
                removed.push(rel.range());
                continue;
            }
            if !internal_relationship(rel) {
                continue;
            }
            if let Some(value) = attr(rel, "Target") {
                let base = if owner.is_empty() { "root.xml" } else { &owner };
                if let Some(path) = target(base, value) {
                    edges.push(path);
                }
            }
        }
        if !removed.is_empty() {
            let mut updated = String::from_utf8(bytes).map_err(|e| e.to_string())?;
            for range in removed.into_iter().rev() {
                updated.replace_range(range, "");
            }
            replacements.insert(name.clone(), updated.into_bytes());
        }
        rel_files.insert(owner.clone(), name.clone());
        graph.insert(owner, edges);
    }
    if !graph
        .get("")
        .is_some_and(|v| v.iter().any(|p| p == "ppt/presentation.xml"))
    {
        return Err(
            "Cannot safely remove slides: package root relationships are unavailable".into(),
        );
    }
    fn closure(
        graph: &HashMap<String, Vec<String>>,
        starts: impl IntoIterator<Item = String>,
    ) -> HashSet<String> {
        let mut visited = HashSet::new();
        let mut pending = starts.into_iter().collect::<Vec<_>>();
        while let Some(node) = pending.pop() {
            if visited.insert(node.clone()) {
                if let Some(next) = graph.get(&node) {
                    pending.extend(next.iter().cloned());
                }
            }
        }
        visited
    }
    let reachable = closure(&graph, [String::new()]);
    let removed = closure(&graph, deleted.iter().map(|s| s.path.clone()));
    let mut prune = HashSet::new();
    for part in removed.difference(&reachable) {
        prune.insert(part.clone());
        if let Some(rels) = rel_files.get(part) {
            prune.insert(rels.clone());
        }
    }
    if let Ok(bytes) = read(input, "[Content_Types].xml") {
        let doc = xml(&bytes)?;
        let mut ranges = doc
            .descendants()
            .filter(|n| {
                n.is_element()
                    && n.tag_name().name() == "Override"
                    && attr(*n, "PartName")
                        .is_some_and(|s| prune.contains(s.trim_start_matches('/')))
            })
            .map(|n| n.range())
            .collect::<Vec<_>>();
        if !ranges.is_empty() {
            ranges.sort_by_key(|r| std::cmp::Reverse(r.start));
            let mut content = String::from_utf8(bytes).map_err(|e| e.to_string())?;
            for r in ranges {
                content.replace_range(r, "");
            }
            replacements.insert("[Content_Types].xml".into(), content.into_bytes());
        }
    }
    Ok(prune)
}
/// Patches only geometry and text of imported supported shapes; all other ZIP
/// entries and slide XML remain unchanged. Unsupported edits return an error.
pub fn export(deck: &Presentation, source: &Source) -> Result<Vec<u8>, String> {
    if source.slides.iter().any(|r| {
        !deck.slides().iter().any(|s| s.id == r.slide_id)
            && deck
                .slides()
                .iter()
                .any(|s| s.source_identity() == r.slide_id)
    }) {
        return Err("Remove duplicates before deleting their original PPTX slide".into());
    }
    let mut input =
        ZipArchive::new(Cursor::new(source.bytes.as_slice())).map_err(|e| e.to_string())?;
    let mut replacements = HashMap::new();
    let mut added_files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut image_extensions = HashSet::new();
    let prune = prune_deleted(&mut input, source, deck, &mut replacements)?;
    let mut new_slide_entries = HashMap::new();
    let mut slide_overrides = String::new();
    let mut presentation_relationships = String::new();
    let new_slides = deck
        .slides()
        .iter()
        .filter(|s| !source.slides.iter().any(|r| r.slide_id == s.id))
        .collect::<Vec<_>>();
    if !new_slides.is_empty() {
        if !source.can_add() {
            return Err("Cannot add slides without a compatible layout".into());
        }
        let bytes = read(&mut input, "ppt/presentation.xml")?;
        let doc = xml(&bytes)?;
        let mut next = doc
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "sldId")
            .filter_map(|n| attr(n, "id").and_then(|v| v.parse::<u32>().ok()))
            .max()
            .unwrap_or(255);
        let relbytes = if let Some(v) = replacements.get("ppt/_rels/presentation.xml.rels") {
            v.clone()
        } else {
            read(&mut input, "ppt/_rels/presentation.xml.rels")?
        };
        let reltext = std::str::from_utf8(&relbytes).map_err(|e| e.to_string())?;
        for slide in &new_slides {
            if let Some(origin) = source
                .slides
                .iter()
                .find(|r| r.slide_id == slide.source_identity())
            {
                if origin.has_notes && !origin.notes_cloneable {
                    return Err("Duplicating PPTX slides with notes is not supported yet".into());
                }
            }
            next = next.checked_add(1).ok_or("PPTX slide ID exhausted")?;
            let id = format!("suite42Slide{}", slide.id);
            let path = format!("ppt/slides/suite42_{}.xml", slide.id);
            if reltext.contains(&format!("\"{id}\"")) || input.by_name(&path).is_ok() {
                return Err("PPTX slide identifier collision".into());
            }
            new_slide_entries.insert(slide.id,(path.clone(),format!("<p:sldId xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" id=\"{next}\" r:id=\"{id}\"/>")));
            presentation_relationships.push_str(&format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"slides/suite42_{}.xml\"/>",slide.id));
            slide_overrides.push_str(&format!("<Override PartName=\"/{path}\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>"));
        }
        let mut rels = String::from_utf8(relbytes).map_err(|e| e.to_string())?;
        append_element_content(&mut rels, &presentation_relationships)?;
        replacements.insert("ppt/_rels/presentation.xml.rels".into(), rels.into_bytes());
    }
    if deck.slides().len() != source.slides.len()
        || deck
            .slides()
            .iter()
            .zip(&source.slides)
            .any(|(s, r)| s.id != r.slide_id)
    {
        let bytes = read(&mut input, "ppt/presentation.xml")?;
        let original = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
        let tree = xml(&bytes)?;
        let entries = tree
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "sldId")
            .collect::<Vec<_>>();
        if entries.len() != source.slides.len() {
            return Err("PPTX slide list changed unexpectedly".into());
        }
        let replacement = deck
            .slides()
            .iter()
            .map(|s| {
                source
                    .slides
                    .iter()
                    .find(|r| r.slide_id == s.id)
                    .map(|r| r.presentation_entry.as_str())
                    .unwrap_or_else(|| new_slide_entries.get(&s.id).unwrap().1.as_str())
            })
            .collect::<String>();
        let mut modified = original.to_owned();
        for (index, node) in entries.iter().enumerate().rev() {
            modified.replace_range(node.range(), if index == 0 { &replacement } else { "" });
        }
        replacements.insert("ppt/presentation.xml".to_owned(), modified.into_bytes());
    }
    for slide in deck.slides() {
        let record = source
            .slides
            .iter()
            .find(|r| r.slide_id == slide.source_identity());
        let Some(record) = record else {
            let path = new_slide_entries
                .get(&slide.id)
                .ok_or("New slide path missing")?
                .0
                .clone();
            let layout = source
                .slides
                .iter()
                .filter(|r| r.path.starts_with("ppt/slides/"))
                .find_map(|r| r.layout_target.as_deref())
                .ok_or("No PPTX slide layout")?;
            let (fragments, relationships, media, chart_overrides) =
                appended_objects(slide, &slide.objects, 1, source.width, source.height)?;
            slide_overrides.push_str(&chart_overrides);
            let group="<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>";
            let transition = timing_xml(slide.timing);
            let animations = crate::animation::pptx_timing(&slide.animations, |object| {
                slide.objects.iter().position(|o| o.id == object).map(|k| k as u64 + 2)
            })?;
            let visibility = visibility_attr(slide.hidden);
            let xml=format!("<p:sld xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"{visibility}><p:cSld><p:spTree>{group}{fragments}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>{transition}{animations}</p:sld>");
            let rels=format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"layout\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"{}\"/>{relationships}</Relationships>",escape(layout));
            let (dir, file) = path.rsplit_once('/').ok_or("Invalid slide path")?;
            added_files.push((format!("{dir}/_rels/{file}.rels"), rels.into_bytes()));
            added_files.push((path, xml.into_bytes()));
            for (path, bytes) in media {
                register_extension(&path, &mut image_extensions);
                added_files.push((path, bytes));
            }
            continue;
        };
        let cloned = record.slide_id != slide.id;
        let output_path = if cloned {
            new_slide_entries
                .get(&slide.id)
                .ok_or("Duplicate slide path missing")?
                .0
                .clone()
        } else {
            record.path.clone()
        };
        let extras = slide
            .objects
            .iter()
            .filter(|o| !record.objects.iter().any(|r| r.object_id == o.id))
            .cloned()
            .collect::<Vec<_>>();
        let bytes = read(&mut input, &record.path)?;
        let content = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
        let tree = xml(&bytes)?;
        let mut patches = Vec::new();
        if slide.hidden != record.hidden {
            let root = tree.root_element();
            let value = if slide.hidden { "0" } else { "1" };
            if let Some(attribute) = root.attribute_node("show") {
                patches.push((attribute.range_value(), value.into()));
            } else {
                let at = super::xml_name_end(root, content)?;
                patches.push((at..at, format!(" show=\"{value}\"")));
            }
        }
        if slide.animations != record.animations {
            if !record.animations_editable {
                return Err("This PPTX animation timeline cannot be safely edited".into());
            }
            let first_new = tree
                .descendants()
                .filter(|n| n.is_element() && n.tag_name().name() == "cNvPr")
                .filter_map(|n| attr(n, "id").and_then(|v| v.parse::<u64>().ok()))
                .max()
                .unwrap_or(1);
            let timing = crate::animation::pptx_timing(&slide.animations, |object| {
                record
                    .objects
                    .iter()
                    .find(|o| o.object_id == object)
                    .and_then(|o| o.xml_id.parse().ok())
                    .or_else(|| extras.iter().position(|o| o.id == object).map(|k| first_new + k as u64 + 1))
            })?;
            let root = tree.root_element();
            if let Some(node) = root.children().find(|n| n.is_element() && n.tag_name().name() == "timing") {
                patches.push((node.range(), timing));
            } else {
                let insertion = root
                    .children()
                    .find(|n| n.is_element() && n.tag_name().name() == "extLst")
                    .map(|n| n.range().start)
                    .unwrap_or_else(|| content.rfind("</").unwrap_or(root.range().end));
                patches.push((insertion..insertion, timing));
            }
        }
        if slide.timing != record.timing {
            if !record.timing_editable {
                return Err("This PPTX transition cannot be safely edited".into());
            }
            let transition = timing_xml(slide.timing);
            if let Some(node) = tree
                .root_element()
                .children()
                .find(|n| n.is_element() && n.tag_name().name() == "transition")
            {
                patches.push((node.range(), transition));
            } else {
                let root = tree.root_element();
                let insertion = root
                    .children()
                    .find(|n| n.is_element() && matches!(n.tag_name().name(), "timing" | "extLst"))
                    .map(|n| n.range().start)
                    .unwrap_or_else(|| content.rfind("</").unwrap_or(root.range().end));
                patches.push((insertion..insertion, transition));
            }
        }
        let mut added_fragment = String::new();
        if !extras.is_empty() {
            let max_id = tree
                .descendants()
                .filter(|n| n.is_element() && n.tag_name().name() == "cNvPr")
                .filter_map(|n| attr(n, "id").and_then(|v| v.parse::<u64>().ok()))
                .max()
                .unwrap_or(1);
            let (fragments, relationships, media, chart_overrides) =
                appended_objects(slide, &extras, max_id, source.width, source.height)?;
            slide_overrides.push_str(&chart_overrides);
            added_fragment = fragments;
            if !relationships.is_empty() {
                let (dir, file) = record.path.rsplit_once('/').ok_or("Invalid slide path")?;
                let relpath = format!("{dir}/_rels/{file}.rels");
                let (out_dir, out_file) = output_path
                    .rsplit_once('/')
                    .ok_or("Invalid slide output path")?;
                let output_relpath = format!("{out_dir}/_rels/{out_file}.rels");
                let mut rels=match read(&mut input,&relpath){Ok(bytes)=>String::from_utf8(bytes).map_err(|e|e.to_string())?,Err(_)=>"<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>".into()};
                for object in extras
                    .iter()
                    .filter(|o| matches!(o.kind, ObjectKind::Picture | ObjectKind::Chart))
                {
                    if rels.contains(&format!("suite42_{}_{}", slide.id, object.id)) {
                        return Err("PPTX relationship ID collision".into());
                    }
                }
                append_element_content(&mut rels, &relationships)?;
                if !cloned && input.by_name(&output_relpath).is_ok() {
                    replacements.insert(output_relpath, rels.into_bytes());
                } else {
                    added_files.push((output_relpath, rels.into_bytes()));
                }
            }
            for (path, bytes) in media {
                register_extension(&path, &mut image_extensions);
                added_files.push((path, bytes));
            }
        }
        for item in &record.objects {
            let node = tree
                .descendants()
                .find(|n| {
                    n.is_element()
                        && n.tag_name().name() == item.xml_type
                        && local(*n, "cNvPr").and_then(|v| attr(v, "id"))
                            == Some(item.xml_id.as_str())
                })
                .ok_or("PPTX shape missing")?;
            let Some(object) = slide.objects.iter().find(|o| o.id == item.object_id) else {
                patches.push((node.range(), String::new()));
                continue;
            };
            if object.kind != item.original.kind
                || object.group_id != item.original.group_id
                || object.fill != item.original.fill
                || object.stroke != item.original.stroke
                || object.fill_visible != item.original.fill_visible
                || object.stroke_visible != item.original.stroke_visible
                || object.media != item.original.media
            {
                return Err("Saving this PPTX object formatting is not supported yet".into());
            }
            if object.preset != item.original.preset {
                let geom = local(node, "prstGeom").ok_or("PPTX preset geometry missing")?;
                if item.inherited_geometry && (object.x != item.original.x || object.y != item.original.y || object.width != item.original.width || object.height != item.original.height || object.rotation_degrees != item.original.rotation_degrees) {
                    return Err("Changing inherited transform and preset together is unsupported".into());
                }
                patches.push((geom.range(), geometry_xml(object.preset.as_ref(), "rect")));
            }
            if object.chart != item.original.chart {
                let chart = object.chart.as_ref().ok_or("PPTX chart data missing")?;
                if cloned {
                    return Err("Edit the chart on the original slide before duplicating it".into());
                }
                let part = item.chart_part.as_deref().ok_or("PPTX chart part missing")?;
                let (dir, file) = part.rsplit_once('/').ok_or("Invalid PPTX chart path")?;
                let workbook = read(&mut input, &format!("{dir}/_rels/{file}.rels")).ok().and_then(|bytes| {
                    let doc = xml(&bytes).ok()?;
                    doc.descendants()
                        .filter(|n| n.is_element() && n.tag_name().name() == "Relationship")
                        .find(|n| {
                            attr(*n, "Type").is_some_and(|t| t.ends_with("/package"))
                                && n.attribute("TargetMode").is_none_or(|m| m == "Internal")
                                && attr(*n, "Target").is_some_and(|t| t.ends_with(".xlsx"))
                        })
                        .and_then(|n| Some((attr(n, "Id")?.to_owned(), target(part, attr(n, "Target")?)?)))
                });
                let workbook = workbook.filter(|(_, path)| input.by_name(path).is_ok());
                replacements.insert(
                    part.to_owned(),
                    crate::chart::to_drawingml(chart, workbook.as_ref().map(|w| w.0.as_str())).into_bytes(),
                );
                if let Some((_, path)) = workbook {
                    replacements.insert(path, crate::chart::workbook(chart)?);
                }
            }
            if object.cells != item.original.cells {
                let table = local(node, "tbl").ok_or("PPTX table missing")?;
                let rows = table
                    .children()
                    .filter(|n| n.is_element() && n.tag_name().name() == "tr")
                    .collect::<Vec<_>>();
                if object.cells.len() != rows.len()
                    || object.cells.len() != item.original.cells.len()
                {
                    return Err("Changing PPTX table size is not supported yet".into());
                }
                for (r, row) in rows.iter().enumerate() {
                    let cells = row
                        .children()
                        .filter(|n| n.is_element() && n.tag_name().name() == "tc")
                        .collect::<Vec<_>>();
                    if cells.len() != object.cells[r].len()
                        || cells.len() != item.original.cells[r].len()
                    {
                        return Err("Changing PPTX table size is not supported yet".into());
                    }
                    for (c, cell) in cells.iter().enumerate() {
                        if object.cells[r][c] != item.original.cells[r][c] {
                            patch_text(*cell, &object.cells[r][c], content, &mut patches)?;
                        }
                    }
                }
            }
            let changed_geometry = object.x != item.original.x
                || object.y != item.original.y
                || object.width != item.original.width
                || object.height != item.original.height
                || object.rotation_degrees != item.original.rotation_degrees;
            if object.rotation_degrees.rem_euclid(360.0) != 0.0
                && ((item.transform[0] * 720.0 / source.width)
                    - (item.transform[1] * 405.0 / source.height))
                    .abs()
                    > 1e-9
            {
                return Err(
                    "Rotating objects under a nonuniform PPTX transform is not supported".into(),
                );
            }
            if item.inherited_geometry && changed_geometry {
                let props = node
                    .children()
                    .find(|n| n.is_element() && n.tag_name().name() == "spPr")
                    .ok_or("PPTX shape properties missing")?;
                let x = (object.x / 720.0 * source.width - item.transform[2]) / item.transform[0];
                let y = (object.y / 405.0 * source.height - item.transform[3]) / item.transform[1];
                let w = object.width / 720.0 * source.width / item.transform[0];
                let h = object.height / 405.0 * source.height / item.transform[1];
                let rot = object.rotation_degrees.rem_euclid(360.0) * 60000.0;
                let addition=format!("<a:xfrm xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" rot=\"{rot:.0}\"><a:off x=\"{x:.0}\" y=\"{y:.0}\"/><a:ext cx=\"{w:.0}\" cy=\"{h:.0}\"/></a:xfrm>");
                let mut element = content[props.range()].to_owned();
                prepend_element_content(&mut element, &addition)?;
                patches.push((props.range(), element));
            } else if !item.inherited_geometry {
                let transform = local(node, "xfrm").ok_or("PPTX transform missing")?;
                if object.rotation_degrees != item.original.rotation_degrees {
                    let value =
                        format!("{:.0}", object.rotation_degrees.rem_euclid(360.0) * 60000.0);
                    if attr(transform, "rot").is_some() {
                        replace_attr(transform, "rot", value, content, &mut patches)?;
                    } else {
                        let start = transform.range().start;
                        let end =
                            content[start..].find('>').ok_or("Invalid PPTX transform")? + start;
                        let at = if content.as_bytes().get(end.wrapping_sub(1)) == Some(&b'/') {
                            end - 1
                        } else {
                            end
                        };
                        patches.push((at..at, format!(" rot=\"{value}\"")));
                    }
                }
                let off = local(transform, "off").ok_or("PPTX offset missing")?;
                let ext = local(transform, "ext").ok_or("PPTX extent missing")?;
                if object.x != item.original.x {
                    replace_attr(
                        off,
                        "x",
                        format!(
                            "{:.0}",
                            (object.x / 720.0 * source.width - item.transform[2])
                                / item.transform[0]
                        ),
                        content,
                        &mut patches,
                    )?
                }
                if object.y != item.original.y {
                    replace_attr(
                        off,
                        "y",
                        format!(
                            "{:.0}",
                            (object.y / 405.0 * source.height - item.transform[3])
                                / item.transform[1]
                        ),
                        content,
                        &mut patches,
                    )?
                }
                if object.width != item.original.width {
                    replace_attr(
                        ext,
                        "cx",
                        format!(
                            "{:.0}",
                            object.width / 720.0 * source.width / item.transform[0]
                        ),
                        content,
                        &mut patches,
                    )?
                }
                if object.height != item.original.height {
                    replace_attr(
                        ext,
                        "cy",
                        format!(
                            "{:.0}",
                            object.height / 405.0 * source.height / item.transform[1]
                        ),
                        content,
                        &mut patches,
                    )?
                }
            }
            let rich_changed = object.paragraphs != item.original.paragraphs;
            if rich_changed {
                if !item.rich_safe || object.paragraphs.is_empty() {
                    return Err(
                        "This PPTX text structure cannot be safely edited as rich text".into(),
                    );
                }
                let body = node
                    .children()
                    .find(|n| n.is_element() && n.tag_name().name() == "txBody")
                    .ok_or("PPTX text body missing")?;
                let paragraphs = body
                    .children()
                    .filter(|n| n.is_element() && n.tag_name().name() == "p")
                    .collect::<Vec<_>>();
                if paragraphs.is_empty() {
                    return Err("PPTX paragraph missing".into());
                }
                let replacement = rich_xml(&object.paragraphs);
                for (index, p) in paragraphs.iter().enumerate() {
                    patches.push((
                        p.range(),
                        if index == 0 {
                            replacement.clone()
                        } else {
                            String::new()
                        },
                    ));
                }
            }
            if !rich_changed && object.text != item.original.text {
                patch_text(node, &object.text, content, &mut patches)?;
            }
            if !rich_changed && object.text_style != item.original.text_style {
                patch_text_style(
                    node,
                    &item.original.text_style,
                    &object.text_style,
                    content,
                    &mut patches,
                )?;
            }
        }
        // Insertions wrap the entire shape tree, so apply existing-object patches
        // first and append the generated elements to the resulting tree below.
        patches.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        let mut updated = content.to_owned();
        for (range, value) in patches {
            updated.replace_range(range, &value)
        }
        if !added_fragment.is_empty() {
            let parsed = roxmltree::Document::parse(&updated).map_err(|e| e.to_string())?;
            let range = local(parsed.root_element(), "spTree")
                .ok_or("PPTX shape tree missing")?
                .range();
            drop(parsed);
            let mut current = updated[range.clone()].to_owned();
            append_element_content(&mut current, &added_fragment)?;
            updated.replace_range(range, &current);
        }
        let updated_notes = if record.has_notes && slide.notes != record.notes {
            if !source.can_edit_notes(record.slide_id) {
                return Err("This PPTX speaker-notes part cannot be safely edited".into());
            }
            let path = record.notes_path.as_deref().ok_or("PPTX notes part missing")?;
            Some(notes::patch(&read(&mut input, path)?, &slide.notes)?)
        } else {
            None
        };
        if cloned {
            let (dir, file) = record.path.rsplit_once('/').ok_or("Invalid slide path")?;
            let source_relpath = format!("{dir}/_rels/{file}.rels");
            let (out_dir, out_file) = output_path
                .rsplit_once('/')
                .ok_or("Invalid output slide path")?;
            let output_relpath = format!("{out_dir}/_rels/{out_file}.rels");
            let index = added_files.iter().position(|(n, _)| n == &output_relpath);
            let mut rels = if let Some(index) = index {
                added_files.remove(index).1
            } else {
                read(&mut input, &source_relpath)?
            };
            if let Some(note) = record.notes_path.as_deref() {
                if !record.notes_cloneable {
                    return Err("Cannot safely duplicate this slide's notes".into());
                }
                let new_note = format!("ppt/notesSlides/suite42_{}.xml", slide.id);
                let new_note_rels = format!("ppt/notesSlides/_rels/suite42_{}.xml.rels", slide.id);
                let (note_dir, note_file) = note.rsplit_once('/').ok_or("Invalid notes path")?;
                let note_rels = format!("{note_dir}/_rels/{note_file}.rels");
                let note_xml = match updated_notes {
                    Some(bytes) => bytes,
                    None => read(&mut input, note)?,
                };
                let note_rel_xml = read(&mut input, &note_rels)?;
                rels = retarget_relationship(
                    &rels,
                    "/notesSlide",
                    &format!("../notesSlides/suite42_{}.xml", slide.id),
                )?;
                let cloned_note_rels = retarget_relationship(
                    &note_rel_xml,
                    "/slide",
                    &format!("../slides/suite42_{}.xml", slide.id),
                )?;
                slide_overrides.push_str(&format!("<Override PartName=\"/{new_note}\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml\"/>"));
                added_files.push((new_note, note_xml));
                added_files.push((new_note_rels, cloned_note_rels));
            }
            added_files.push((output_relpath, rels));
            added_files.push((output_path, updated.into_bytes()));
        } else {
            if let Some(notes) = updated_notes {
                replacements.insert(record.notes_path.clone().ok_or("PPTX notes part missing")?, notes);
            }
            replacements.insert(record.path.clone(), updated.into_bytes());
        }
    }
    let new_notes = deck.slides().iter().filter(|slide| {
        !slide.notes.is_empty() && !source.slides.iter().any(|record| {
            record.slide_id == slide.source_identity() && record.has_notes
        })
    }).collect::<Vec<_>>();
    if !new_notes.is_empty() {
        let master = source.notes_master.as_ref().ok_or("Cannot add notes to this PPTX notes master")?;
        let presentation_path = "ppt/presentation.xml";
        let rels_path = notes::PRESENTATION_RELS;
        let presentation = replacements.remove(presentation_path).map_or_else(|| read(&mut input, presentation_path), Ok)?;
        let rels = replacements.remove(rels_path).map_or_else(|| read(&mut input, rels_path), Ok)?;
        let updated = master.add_to_presentation(&presentation, &rels, &mut added_files, &mut slide_overrides)?;
        let (presentation, rels) = updated.unwrap_or((presentation, rels));
        replacements.insert(presentation_path.into(), presentation);
        replacements.insert(rels_path.into(), rels);
        for slide in new_notes {
            let path = new_slide_entries.get(&slide.id).map(|entry| entry.0.as_str())
                .or_else(|| source.slides.iter().find(|record| record.slide_id == slide.id).map(|record| record.path.as_str()))
                .ok_or("PPTX slide path missing")?;
            let (dir, file) = path.rsplit_once('/').ok_or("Invalid PPTX slide path")?;
            let relpath = format!("{dir}/_rels/{file}.rels");
            let existing = input.by_name(&relpath).is_ok();
            let rels = if let Some(index) = added_files.iter().position(|(name, _)| name == &relpath) {
                Some(added_files.swap_remove(index).1)
            } else if let Some(bytes) = replacements.remove(&relpath) {
                Some(bytes)
            } else if existing {
                Some(read(&mut input, &relpath)?)
            } else {
                None
            };
            let note_path = notes::unused_part(&input, "notesSlides", &format!("off42_{}", slide.id));
            let updated = master.add_to_slide(note_path, path, &slide.notes, rels.as_deref(), &mut added_files, &mut slide_overrides)?;
            if existing {
                replacements.insert(relpath, updated);
            } else {
                added_files.push((relpath, updated));
            }
        }
    }
    if !image_extensions.is_empty() || !slide_overrides.is_empty() {
        let bytes = if let Some(v) = replacements.remove("[Content_Types].xml") {
            v
        } else {
            read(&mut input, "[Content_Types].xml")?
        };
        let mut types = String::from_utf8(bytes).map_err(|e| e.to_string())?;
        let tree = roxmltree::Document::parse(&types).map_err(|e| e.to_string())?;
        let mut additions = slide_overrides;
        for ext in image_extensions {
            if !tree.descendants().any(|n| {
                n.is_element()
                    && n.tag_name().name() == "Default"
                    && attr(n, "Extension").is_some_and(|v| v.eq_ignore_ascii_case(&ext))
            }) {
                let mime = match ext.as_str() {
                    "png" => "image/png",
                    "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                    _ => "image/jpeg",
                };
                additions.push_str(&format!(
                    "<Default Extension=\"{ext}\" ContentType=\"{mime}\"/>"
                ));
            }
        }
        drop(tree);
        append_element_content(&mut types, &additions)?;
        replacements.insert("[Content_Types].xml".into(), types.into_bytes());
    }
    let mut output = ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..input.len() {
        let file = input.by_index(i).map_err(|e| e.to_string())?;
        let name = file.name().to_owned();
        if prune.contains(&name) {
            continue;
        }
        if let Some(bytes) = replacements.remove(&name) {
            output
                .start_file(
                    name,
                    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
                )
                .map_err(|e| e.to_string())?;
            output.write_all(&bytes).map_err(|e| e.to_string())?;
        } else {
            output.raw_copy_file(file).map_err(|e| e.to_string())?;
        }
    }
    for (name, bytes) in added_files {
        if input.by_name(&name).is_ok() {
            return Err("PPTX generated package path collision".into());
        }
        output
            .start_file(
                name,
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .map_err(|e| e.to_string())?;
        output.write_all(&bytes).map_err(|e| e.to_string())?;
    }
    Ok(output.finish().map_err(|e| e.to_string())?.into_inner())
}
fn retarget_relationship(bytes: &[u8], suffix: &str, value: &str) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let doc = xml(bytes)?;
    let nodes = doc
        .descendants()
        .filter(|n| {
            n.is_element()
                && n.tag_name().name() == "Relationship"
                && attr(*n, "Type").is_some_and(|t| t.ends_with(suffix))
        })
        .collect::<Vec<_>>();
    if nodes.len() != 1 {
        return Err("Unsupported notes relationship structure".into());
    }
    let mut patches = Vec::new();
    replace_attr(nodes[0], "Target", value.into(), text, &mut patches)?;
    let mut out = text.to_owned();
    for (r, v) in patches {
        out.replace_range(r, &v);
    }
    Ok(out.into_bytes())
}

#[cfg(test)]
mod tests {
    #[test]
    fn rooted_office_relationships_keep_all_slides_pictures_tables_and_package_parts() {
        use super::*;
        let original = include_bytes!("../fixtures/rooted-slide-relationships.pptx").as_slice();
        let (mut deck, source) = import(original).unwrap();
        let mut original_zip = ZipArchive::new(Cursor::new(original)).unwrap();
        let image = read(&mut original_zip, "ppt/media/image.jpeg").unwrap();
        let verify = |deck: &Presentation, surface: &str| {
            let slides = deck.slides();
            assert_eq!(slides.len(), 3);
            for (slide, title) in slides.iter().zip(["The materials library", "Paper and texture", "Next session"]) {
                assert!(slide.objects.iter().any(|object| object.text == title), "{title}");
            }
            let photo = slides[0].objects.iter().find(|object| object.kind == ObjectKind::Picture).unwrap();
            assert_eq!(photo.media.as_ref(), image.as_slice());
            let table = slides[1].objects.iter().find(|object| object.kind == ObjectKind::Table).unwrap();
            assert_eq!(table.cells, [
                ["Sample", "Surface", "Use"], ["Cotton rag", surface, "Drawing"],
                ["Linen", "Visible weave", "Book binding"], ["Recycled fiber", "Speckled", "Test prints"],
            ]);
        };
        verify(&deck, "Soft and matte");
        deck.select(1).unwrap();
        let mut table = deck.slides()[1].objects.iter().find(|object| object.kind == ObjectKind::Table).unwrap().clone();
        table.cells[1][1] = "Edited surface".into();
        deck.update_object(table).unwrap();
        let saved = export(&deck, &source).unwrap();
        verify(&import(&saved).unwrap().0, "Edited surface");
        let mut result_zip = ZipArchive::new(Cursor::new(saved.as_slice())).unwrap();
        let names: Vec<_> = original_zip.file_names().map(str::to_owned).collect();
        assert_eq!(names.len(), result_zip.len());
        for name in names.iter().filter(|name| name.as_str() != "ppt/slides/slide2.xml") {
            assert_eq!(read(&mut original_zip, name).unwrap(), read(&mut result_zip, name).unwrap(), "{name}");
        }
    }

    #[test]
    fn internal_targets_resolve_only_within_the_package() {
        use super::*;
        let source = "ppt/slides/slide1.xml";
        for path in ["/ppt/media/photo.jpg", "../media/photo.jpg", "./../media/photo.jpg"] {
            assert_eq!(target(source, path).as_deref(), Some("ppt/media/photo.jpg"));
        }
        for path in ["//host/pic", "/../pic", "../../../pic", "https://host/pic", r"..\pic", "img.png#remote", ""] {
            assert_eq!(target(source, path), None, "{path}");
        }
    }

    #[test]
    fn slide_visibility_roundtrips_and_only_updates_the_selected_part() {
        use super::*;
        let mut deck = Presentation::new();
        deck.add().unwrap();
        deck.set_hidden(true).unwrap();
        let original = export_new(&deck).unwrap();
        let (mut opened, source) = import(&original).unwrap();
        assert_eq!(opened.slides().iter().map(|slide| slide.hidden).collect::<Vec<_>>(), [false, true]);
        let first = "ppt/slides/slide1.xml";
        let second = "ppt/slides/slide2.xml";
        let mut package = ZipArchive::new(Cursor::new(original.as_slice())).unwrap();
        let first_xml = read(&mut package, first).unwrap();
        let second_xml = read(&mut package, second).unwrap();
        opened.select(1).unwrap();
        opened.set_hidden(false).unwrap();
        let updated = export(&opened, &source).unwrap();
        let mut package = ZipArchive::new(Cursor::new(updated.as_slice())).unwrap();
        assert_eq!(read(&mut package, first).unwrap(), first_xml);
        assert_eq!(
            String::from_utf8(read(&mut package, second).unwrap()).unwrap(),
            String::from_utf8(second_xml.clone()).unwrap().replace(" show=\"0\"", " show=\"1\""),
        );
        assert!(!import(&updated).unwrap().0.slides()[1].hidden);
        assert!(opened.undo());
        assert!(opened.slides()[1].hidden);
        let undone = export(&opened, &source).unwrap();
        let mut package = ZipArchive::new(Cursor::new(undone.as_slice())).unwrap();
        assert_eq!(read(&mut package, second).unwrap(), second_xml);
        assert!(opened.redo());
        assert!(!opened.slides()[1].hidden);
    }

    #[test]
    fn timing_roundtrip_and_source_overlay() {
        use super::*;
        let mut deck = Presentation::new();
        let timing = SlideTiming {
            advance_ms: Some(2500),
            transition: Transition::PushLeft,
            duration_ms: 700,
        };
        deck.set_timing(timing).unwrap();
        assert!(deck.undo());
        assert_eq!(deck.slides()[0].timing, SlideTiming::default());
        assert!(deck.redo());
        let (mut opened, source) = import(&export_new(&deck).unwrap()).unwrap();
        assert_eq!(opened.slides()[0].timing, timing);
        let modified = SlideTiming {
            advance_ms: None,
            transition: Transition::Fade,
            duration_ms: 300,
        };
        opened.set_timing(modified).unwrap();
        let (again, _) = import(&export(&opened, &source).unwrap()).unwrap();
        assert_eq!(again.slides()[0].timing, modified);
    }

    #[test]
    fn unsupported_transition_is_preserved_and_locked() {
        use super::*;
        let original = export_new(&Presentation::new()).unwrap();
        let mut input = ZipArchive::new(Cursor::new(original)).unwrap();
        let mut output = ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..input.len() {
            let mut part = input.by_index(i).unwrap();
            let name = part.name().to_owned();
            let mut bytes = Vec::new();
            part.read_to_end(&mut bytes).unwrap();
            if name == "ppt/slides/slide1.xml" {
                let xml = String::from_utf8(bytes).unwrap();
                let tree = roxmltree::Document::parse(&xml).unwrap();
                let range = tree
                    .root_element()
                    .children()
                    .find(|n| n.is_element() && n.tag_name().name() == "transition")
                    .unwrap()
                    .range();
                let mut changed = xml.clone();
                changed.replace_range(range, "<p:transition><p:dissolve/></p:transition>");
                bytes = changed.into_bytes();
            }
            output
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            output.write_all(&bytes).unwrap();
        }
        let bytes = output.finish().unwrap().into_inner();
        let (mut deck, source) = import(&bytes).unwrap();
        assert!(!source.can_edit_timing(deck.slides()[0].source_identity()));
        let saved = export(&deck, &source).unwrap();
        let mut zip = ZipArchive::new(Cursor::new(saved.as_slice())).unwrap();
        let xml = String::from_utf8(read(&mut zip, "ppt/slides/slide1.xml").unwrap()).unwrap();
        assert!(xml.contains("<p:dissolve/>"));
        deck.set_timing(SlideTiming {
            advance_ms: Some(1000),
            ..Default::default()
        })
        .unwrap();
        assert!(export(&deck, &source).is_err());
    }
    #[test]
    fn rotation_roundtrips_new_and_source_overlay_with_history() {
        use super::*;
        let mut deck = Presentation::new();
        let id = deck
            .insert_object(ObjectKind::Rectangle, String::new())
            .unwrap();
        let mut object = deck.slides()[0]
            .objects
            .iter()
            .find(|o| o.id == id)
            .unwrap()
            .clone();
        object.rotation_degrees = 37.0;
        deck.update_object(object).unwrap();
        assert!(deck.undo());
        assert_eq!(deck.slides()[0].objects[0].rotation_degrees, 0.0);
        assert!(deck.redo());
        let bytes = export_new(&deck).unwrap();
        let (mut reopened, source) = import(&bytes).unwrap();
        assert_eq!(reopened.slides()[0].objects[0].rotation_degrees, 37.0);
        let mut object = reopened.slides()[0].objects[0].clone();
        object.rotation_degrees = 82.0;
        reopened.update_object(object).unwrap();
        let bytes = export(&reopened, &source).unwrap();
        let (reopened, _) = import(&bytes).unwrap();
        assert_eq!(reopened.slides()[0].objects[0].rotation_degrees, 82.0);
    }
    use super::*;
    #[test]
    fn duplicate_slide_clones_notes_and_backlink() {
        let deck = Presentation::new();
        let base = export_new(&deck).unwrap();
        let mut input = ZipArchive::new(Cursor::new(base.as_slice())).unwrap();
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        let opt = SimpleFileOptions::default();
        for i in 0..input.len() {
            let mut f = input.by_index(i).unwrap();
            let name = f.name().to_owned();
            if name == "ppt/slides/_rels/slide1.xml.rels" {
                let mut xml = String::new();
                f.read_to_string(&mut xml).unwrap();
                append_element_content(&mut xml,"<Relationship Id=\"notes\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide\" Target=\"../notesSlides/notesSlide1.xml\"/>").unwrap();
                out.start_file(name, opt).unwrap();
                out.write_all(xml.as_bytes()).unwrap();
            } else {
                out.raw_copy_file(f).unwrap();
            }
        }
        out.start_file("ppt/notesSlides/notesSlide1.xml", opt)
            .unwrap();
        out.write_all(b"<notes>important speaker notes</notes>")
            .unwrap();
        out.start_file("ppt/notesSlides/_rels/notesSlide1.xml.rels", opt)
            .unwrap();
        out.write_all(br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="back" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="../slides/slide1.xml"/></Relationships>"#).unwrap();
        let input = out.finish().unwrap().into_inner();
        let (mut deck, source) = import(&input).unwrap();
        assert!(source.can_duplicate(deck.slides()[0].id));
        deck.duplicate().unwrap();
        let copied_id = deck.slides()[1].id;
        let bytes = export(&deck, &source).unwrap();
        let mut z = ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap();
        let note = format!("ppt/notesSlides/suite42_{copied_id}.xml");
        assert_eq!(
            read(&mut z, &note).unwrap(),
            b"<notes>important speaker notes</notes>"
        );
        let rels = String::from_utf8(
            read(
                &mut z,
                &format!("ppt/notesSlides/_rels/suite42_{copied_id}.xml.rels"),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(rels.contains(&format!("../slides/suite42_{copied_id}.xml")));
        let slide_rels = String::from_utf8(
            read(
                &mut z,
                &format!("ppt/slides/_rels/suite42_{copied_id}.xml.rels"),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(slide_rels.contains(&format!("../notesSlides/suite42_{copied_id}.xml")));
    }
    #[test]
    fn new_pptx_roundtrips_native_shapes_image_table_and_slides() {
        let mut deck = Presentation::new();
        deck.insert_object(ObjectKind::Rectangle, "hello".into())
            .unwrap();
        deck.insert_object(ObjectKind::Line, String::new()).unwrap();
        deck.insert_picture(b"\x89PNG\r\n\x1a\nfixture".to_vec())
            .unwrap();
        let id = deck.insert_table(1, 1).unwrap();
        let mut t = deck.slides()[0]
            .objects
            .iter()
            .find(|o| o.id == id)
            .unwrap()
            .clone();
        t.cells[0][0] = "cell".into();
        deck.update_object(t).unwrap();
        deck.add().unwrap();
        deck.insert_object(ObjectKind::Ellipse, "second".into())
            .unwrap();
        let bytes = export_new(&deck).unwrap();
        let (reopened, _) = import(&bytes).unwrap();
        assert_eq!(reopened.slides().len(), 2);
        assert_eq!(reopened.slides()[0].objects.len(), 4);
        assert_eq!(reopened.slides()[0].objects[0].text, "hello");
        assert_eq!(reopened.slides()[0].objects[1].kind, ObjectKind::Line);
        assert_eq!(
            reopened.slides()[0].objects[2].media.as_ref(),
            b"\x89PNG\r\n\x1a\nfixture"
        );
        assert_eq!(reopened.slides()[0].objects[3].cells[0][0], "cell");
        assert_eq!(reopened.slides()[1].objects[0].kind, ObjectKind::Ellipse);
        let (mut external, source) = import(&bytes).unwrap();
        external
            .insert_object(ObjectKind::Text, "inserted".into())
            .unwrap();
        external
            .insert_picture(b"\xff\xd8\xfffixture".to_vec())
            .unwrap();
        external.insert_table(1, 1).unwrap();
        let expanded = export(&external, &source).unwrap();
        let (loaded, _) = import(&expanded).unwrap();
        assert_eq!(loaded.slides()[0].objects.len(), 7);
        assert_eq!(loaded.slides()[0].objects[4].text, "inserted");
        assert_eq!(loaded.slides()[0].objects[5].media.as_ref(), b"\xff\xd8\xfffixture");
        let (mut extended, original) = import(&bytes).unwrap();
        extended.duplicate().unwrap();
        let mut copied = extended.slides()[1].objects[0].clone();
        copied.text = "copy".into();
        extended.update_object(copied).unwrap();
        extended.add().unwrap();
        extended
            .insert_object(ObjectKind::Text, "new slide".into())
            .unwrap();
        let result = export(&extended, &original).unwrap();
        let (loaded, _) = import(&result).unwrap();
        assert_eq!(loaded.slides().len(), 4);
        assert_eq!(loaded.slides()[1].objects[0].text, "copy");
        assert_eq!(loaded.slides()[2].objects[0].text, "new slide");
        external.move_slide(1, 0).unwrap();
        let reordered = export(&external, &source).unwrap();
        let (again, _) = import(&reordered).unwrap();
        assert_eq!(again.slides()[0].objects[0].kind, ObjectKind::Ellipse);
        external.delete().unwrap();
        let reduced = export(&external, &source).unwrap();
        let mut package = ZipArchive::new(Cursor::new(reduced.as_slice())).unwrap();
        assert!(package.by_name("ppt/slides/slide2.xml").is_err());
        assert!(package.by_name("ppt/slides/slide1.xml").is_ok());
        let (again, _) = import(&reduced).unwrap();
        assert_eq!(again.slides().len(), 1);
    }
    #[test]
    fn external_package_overlay_preserves_unknown_parts_and_updates_geometry() {
        let mut z = ZipWriter::new(Cursor::new(Vec::new()));
        let opt = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let files = [
            (
                "ppt/presentation.xml",
                r#"<p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst><p:sldSz cx="9144000" cy="5143500"/></p:presentation>"#,
            ),
            (
                "ppt/_rels/presentation.xml.rels",
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Target="slides/slide1.xml" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide"/></Relationships>"#,
            ),
            (
                "ppt/slides/slide1.xml",
                r#"<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:spTree><p:sp><p:nvSpPr><p:cNvPr id="2" name="Text"/></p:nvSpPr><p:spPr><a:xfrm><a:off x="1270000" y="635000"/><a:ext cx="2540000" cy="1270000"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr><p:txBody><a:p><a:r><a:rPr b="1"/><a:t>Source</a:t></a:r></a:p></p:txBody></p:sp><p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="3" name="opaque"/></p:nvGraphicFramePr></p:graphicFrame></p:spTree></p:cSld></p:sld>"#,
            ),
            (
                "ppt/notesSlides/notesSlide1.xml",
                "<opaque>important notes</opaque>",
            ),
        ];
        for (name, body) in files {
            z.start_file(name, opt).unwrap();
            if name == "ppt/slides/slide1.xml" {
                let additions = r#"<p:pic><p:nvPicPr><p:cNvPr id="4" name="Picture"/></p:nvPicPr><p:blipFill><a:blip r:embed="img"/></p:blipFill><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1270000" cy="1270000"/></a:xfrm></p:spPr></p:pic><p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="5" name="Table"/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="1270000" cy="1270000"/></p:xfrm><a:graphic><a:graphicData><a:tbl><a:tr><a:tc><a:txBody><a:p><a:r><a:t>Cell</a:t></a:r></a:p></a:txBody></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#;
                let group = r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="6" name="Group"/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="1000000" y="500000"/><a:ext cx="2000000" cy="2000000"/><a:chOff x="0" y="0"/><a:chExt cx="1000000" cy="1000000"/></a:xfrm></p:grpSpPr><p:sp><p:nvSpPr><p:cNvPr id="7" name="Child"/></p:nvSpPr><p:spPr><a:xfrm><a:off x="100000" y="100000"/><a:ext cx="300000" cy="300000"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr></p:sp></p:grpSp>"#;
                let placeholder = r#"<p:sp><p:nvSpPr><p:cNvPr id="8" name="Placeholder"/><p:nvPr><p:ph idx="2"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:p><a:r><a:t>Inherited</a:t></a:r></a:p></p:txBody></p:sp>"#;
                let extended=body.replace("<p:sld ","<p:sld xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" ").replace("</p:spTree>",&format!("{additions}{group}{placeholder}</p:spTree>"));
                z.write_all(extended.as_bytes()).unwrap();
            } else {
                z.write_all(body.as_bytes()).unwrap();
            }
        }
        z.start_file("ppt/slides/_rels/slide1.xml.rels", opt)
            .unwrap();
        z.write_all(br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="img" Target="../media/image1.png" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image"/><Relationship Id="layout" Target="../slideLayouts/slideLayout1.xml" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout"/></Relationships>"#).unwrap();
        z.start_file("ppt/slideLayouts/slideLayout1.xml", opt)
            .unwrap();
        z.write_all(br#"<p:sldLayout xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:sp><p:nvSpPr><p:nvPr><p:ph idx="2"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="2540000" y="1270000"/><a:ext cx="2540000" cy="1270000"/></a:xfrm></p:spPr></p:sp></p:sldLayout>"#).unwrap();
        z.start_file("ppt/slideLayouts/_rels/slideLayout1.xml.rels", opt)
            .unwrap();
        z.write_all(br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="master" Target="../slideMasters/slideMaster1.xml" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster"/></Relationships>"#).unwrap();
        z.start_file("ppt/slideMasters/slideMaster1.xml", opt)
            .unwrap();
        z.write_all(br#"<p:sldMaster xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:bg><p:bgPr><a:solidFill><a:schemeClr val="bg1"/></a:solidFill></p:bgPr></p:bg><p:spTree><p:sp><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1270000" cy="1270000"/></a:xfrm><a:prstGeom prst="rect"/><a:solidFill><a:srgbClr val="AABBCC"/></a:solidFill></p:spPr></p:sp></p:spTree></p:cSld><p:clrMap bg1="lt1"/></p:sldMaster>"#).unwrap();
        z.start_file("ppt/slideMasters/_rels/slideMaster1.xml.rels", opt)
            .unwrap();
        z.write_all(br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="theme" Target="../theme/theme1.xml" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme"/></Relationships>"#).unwrap();
        z.start_file("ppt/theme/theme1.xml", opt).unwrap();
        z.write_all(br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:clrScheme><a:lt1><a:srgbClr val="123456"/></a:lt1></a:clrScheme></a:themeElements></a:theme>"#).unwrap();
        z.start_file("ppt/media/image1.png", opt).unwrap();
        z.write_all(b"image bytes").unwrap();
        let input = z.finish().unwrap().into_inner();
        let (mut deck, source) = import(&input).unwrap();
        assert_eq!(deck.slides()[0].objects.len(), 5);
        assert_eq!(
            source.background(deck.slides()[0].id),
            Some([0x12, 0x34, 0x56])
        );
        assert_eq!(source.decorations(deck.slides()[0].id).len(), 1);
        let mut placeholder = deck.slides()[0].objects[4].clone();
        let original_x = placeholder.x;
        placeholder.x += 30.0;
        deck.update_object(placeholder).unwrap();
        let mut child = deck.slides()[0].objects[3].clone();
        let x = child.x;
        child.x += 25.0;
        deck.update_object(child).unwrap();
        assert_eq!(deck.slides()[0].objects[1].media.as_ref(), b"image bytes");
        let mut table = deck.slides()[0].objects[2].clone();
        table.cells[0][0] = "Edited cell".into();
        deck.update_object(table).unwrap();
        let mut object = deck.slides()[0].objects[0].clone();
        object.x += 72.0;
        object.text = "Changed & safe".into();
        object.text_style.family = "Calibri".into();
        object.text_style.points = 24.0;
        object.text_style.color = [12, 34, 56];
        object.text_style.align = TextAlign::Center;
        deck.update_object(object).unwrap();
        let out = export(&deck, &source).unwrap();
        let (reopened, _) = import(&out).unwrap();
        assert_eq!(reopened.slides()[0].objects[0].text, "Changed & safe");
        let style = &reopened.slides()[0].objects[0].text_style;
        assert_eq!(style.family, "Calibri");
        assert_eq!(style.points, 24.0);
        assert_eq!(style.color, [12, 34, 56]);
        assert_eq!(style.align, TextAlign::Center);
        assert!(style.bold);
        assert_eq!(reopened.slides()[0].objects[2].cells[0][0], "Edited cell");
        assert_eq!(reopened.slides()[0].objects[1].media.as_ref(), b"image bytes");
        assert!((reopened.slides()[0].objects[3].x - (x + 25.0)).abs() < 0.001);
        assert!((reopened.slides()[0].objects[4].x - (original_x + 30.0)).abs() < 0.001);
        let mut archive = ZipArchive::new(Cursor::new(out.as_slice())).unwrap();
        assert_eq!(
            read(&mut archive, "ppt/notesSlides/notesSlide1.xml").unwrap(),
            b"<opaque>important notes</opaque>"
        );
        let slide =
            String::from_utf8(read(&mut archive, "ppt/slides/slide1.xml").unwrap()).unwrap();
        assert!(slide.contains("graphicFrame"));
        assert!(slide.contains("b=\"1\""));
    }
}

/// Builds a standards-based PPTX package for a native deck; media remain embedded.
pub fn export_new(deck: &Presentation) -> Result<Vec<u8>, String> {
    fn emu(v: f64, extent: f64, canvas: f64) -> i64 {
        (v / canvas * extent).round() as i64
    }
    fn run_piece(s: &str, style: &TextStyle) -> String {
        let underline = if style.underline { "sng" } else { "none" };
        format!("<a:r><a:rPr sz=\"{:.0}\" b=\"{}\" i=\"{}\" u=\"{underline}\"><a:solidFill><a:srgbClr val=\"{:02X}{:02X}{:02X}\"/></a:solidFill><a:latin typeface=\"{}\"/></a:rPr><a:t xml:space=\"preserve\">{}</a:t></a:r>",style.points*100.0,style.bold as u8,style.italic as u8,style.color[0],style.color[1],style.color[2],escape(&style.family),escape(s))
    }
    fn paragraph(runs: &[RichRun], align: TextAlign, bullet: bool) -> String {
        let align = match align {
            TextAlign::Left => "l",
            TextAlign::Center => "ctr",
            TextAlign::Right => "r",
        };
        let bullet = if bullet {
            "<a:buChar char=\"•\"/>"
        } else {
            "<a:buNone/>"
        };
        let runs = runs
            .iter()
            .map(|r| run_piece(&r.text, &r.style))
            .collect::<String>();
        format!("<a:p><a:pPr algn=\"{align}\">{bullet}</a:pPr>{runs}</a:p>")
    }
    fn run(s: &str, style: &TextStyle) -> String {
        let _align = match style.align {
            TextAlign::Left => "l",
            TextAlign::Center => "ctr",
            TextAlign::Right => "r",
        };
        s.split('\n')
            .map(|p| {
                paragraph(
                    &[RichRun {
                        text: p.into(),
                        style: style.clone(),
                    }],
                    style.align,
                    false,
                )
            })
            .collect()
    }
    let pns = "http://schemas.openxmlformats.org/presentationml/2006/main";
    let ans = "http://schemas.openxmlformats.org/drawingml/2006/main";
    let rns = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let pkg = "http://schemas.openxmlformats.org/package/2006/relationships";
    let width = 9144000.0;
    let height = 5143500.0;
    let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
    let mut overrides = String::new();
    let mut slide_ids = String::new();
    let mut pres_rels=format!("<Relationship Id=\"master\" Type=\"{rns}/slideMaster\" Target=\"slideMasters/slideMaster1.xml\"/>");
    let group="<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>";
    let notes_master = if deck.slides().iter().any(|slide| !slide.notes.is_empty()) {
        pres_rels.push_str(&format!("<Relationship Id=\"notesMaster\" Type=\"{rns}/notesMaster\" Target=\"notesMasters/notesMaster1.xml\"/>"));
        overrides.push_str("<Override PartName=\"/ppt/notesMasters/notesMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml\"/>");
        parts.push(("ppt/notesMasters/notesMaster1.xml".into(), notes::master()));
        parts.push(("ppt/notesMasters/_rels/notesMaster1.xml.rels".into(), notes::master_relationships()));
        "<p:notesMasterIdLst><p:notesMasterId r:id=\"notesMaster\"/></p:notesMasterIdLst>"
    } else {
        ""
    };
    for (i, slide) in deck.slides().iter().enumerate() {
        let n = i + 1;
        slide_ids.push_str(&format!("<p:sldId id=\"{}\" r:id=\"slide{n}\"/>", 255 + n));
        pres_rels.push_str(&format!(
            "<Relationship Id=\"slide{n}\" Type=\"{rns}/slide\" Target=\"slides/slide{n}.xml\"/>"
        ));
        overrides.push_str(&format!("<Override PartName=\"/ppt/slides/slide{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>"));
        let mut objects = slide.objects.clone();
        let mut next = objects
            .iter()
            .map(|o| o.id)
            .max()
            .unwrap_or(0)
            .saturating_add(2);
        for (row, value) in [&slide.title, &slide.body].iter().enumerate() {
            if !value.is_empty() {
                objects.push(SlideObject {
                    id: next,
                    group_id: None,
                    x: 35.0,
                    y: 30.0 + row as f64 * 55.0,
                    width: 650.0,
                    height: 50.0,
                    rotation_degrees: 0.0,
                    kind: ObjectKind::Text,
                    preset: None,
                    fill: [255, 255, 255],
                    stroke: [255, 255, 255],
                    fill_visible: false,
                    stroke_visible: false,
                    text: (*value).clone(),
                    text_style: themed_style(deck.theme(), row == 0),
                    paragraphs: Vec::new(),
                    media: Default::default(),
                    cells: Vec::new(),
                    chart: None,
                });
                next = next.saturating_add(1);
            }
        }
        let mut shapes = String::new();
        let mut group_shapes: HashMap<u64, String> = HashMap::new();
        let mut group_order = Vec::new();
        let mut rels=format!("<Relationship Id=\"layout\" Type=\"{rns}/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/>");
        for (j, o) in objects.iter().enumerate() {
            if let Some(group_id) = o.group_id {
                if !group_shapes.contains_key(&group_id) {
                    shapes.push_str(&format!("<!--suite42-group-{group_id}-->"));
                    group_shapes.insert(group_id, String::new());
                    group_order.push(group_id);
                }
            }
            let target = if let Some(group_id) = o.group_id {
                group_shapes.get_mut(&group_id).unwrap()
            } else {
                &mut shapes
            };
            let id = j + 2;
            let x = emu(o.x, width, 720.0);
            let y = emu(o.y, height, 405.0);
            let cx = emu(o.width, width, 720.0).max(1);
            let cy = emu(o.height, height, 405.0).max(1);
            let xfrm = format!(
                "<a:xfrm rot=\"{:.0}\"><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>", o.rotation_degrees.rem_euclid(360.0) * 60000.0
            );
            let fill = format!("{:02X}{:02X}{:02X}", o.fill[0], o.fill[1], o.fill[2]);
            let line = format!("{:02X}{:02X}{:02X}", o.stroke[0], o.stroke[1], o.stroke[2]);
            let rot = (o.rotation_degrees.rem_euclid(360.0) * 60000.0).round() as i64;
            match o.kind {
                ObjectKind::Rectangle
                | ObjectKind::Ellipse
                | ObjectKind::Line
                | ObjectKind::Text => {
                    let geom = match o.kind {
                        ObjectKind::Ellipse => "ellipse",
                        ObjectKind::Line => "line",
                        _ => "rect",
                    };
                    let geometry = geometry_xml(o.preset.as_ref(), geom);
                    let body = if o.text.is_empty() && !matches!(o.kind, ObjectKind::Text) {
                        String::new()
                    } else {
                        format!(
                            "<p:txBody><a:bodyPr/><a:lstStyle/>{}</p:txBody>",
                            if o.paragraphs.is_empty() {
                                run(&o.text, &o.text_style)
                            } else {
                                o.paragraphs
                                    .iter()
                                    .map(|p| paragraph(&p.runs, p.align, p.bullet))
                                    .collect()
                            }
                        )
                    };
                    let fill_xml = if o.fill_visible {
                        format!("<a:solidFill><a:srgbClr val=\"{fill}\"/></a:solidFill>")
                    } else {
                        "<a:noFill/>".into()
                    };
                    let line_xml = if o.stroke_visible {
                        format!(
                            "<a:ln><a:solidFill><a:srgbClr val=\"{line}\"/></a:solidFill></a:ln>"
                        )
                    } else {
                        "<a:ln><a:noFill/></a:ln>".into()
                    };
                    target.push_str(&format!("<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Object {id}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{xfrm}{geometry}{fill_xml}{line_xml}</p:spPr>{body}</p:sp>"));
                }
                ObjectKind::Picture => {
                    let (ext, _mime) = if o.media.starts_with(b"\x89PNG\r\n\x1a\n") {
                        ("png", "image/png")
                    } else if o.media.starts_with(b"\xff\xd8\xff") {
                        ("jpg", "image/jpeg")
                    } else {
                        return Err("Unsupported picture encoding".into());
                    };
                    let rid = format!("image{id}");
                    let name = format!("image{n}_{id}.{ext}");
                    rels.push_str(&format!("<Relationship Id=\"{rid}\" Type=\"{rns}/image\" Target=\"../media/{name}\"/>"));
                    parts.push((format!("ppt/media/{name}"), o.media.to_vec()));
                    target.push_str(&format!("<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Picture {id}\"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{xfrm}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>"));
                }
                ObjectKind::Table => {
                    let cols = o.cells.first().map_or(0, Vec::len);
                    if cols == 0 || o.cells.is_empty() || o.cells.iter().any(|r| r.len() != cols) {
                        return Err("Invalid table".into());
                    }
                    let mut grid = String::new();
                    for _ in 0..cols {
                        grid.push_str(&format!("<a:gridCol w=\"{}\"/>", cx / cols as i64));
                    }
                    let mut rows = String::new();
                    for row in &o.cells {
                        rows.push_str(&format!("<a:tr h=\"{}\">", cy / o.cells.len() as i64));
                        for cell in row {
                            rows.push_str(&format!("<a:tc><a:txBody><a:bodyPr/><a:lstStyle/>{}</a:txBody><a:tcPr/></a:tc>",run(cell,&TextStyle::default())));
                        }
                        rows.push_str("</a:tr>");
                    }
                    target.push_str(&format!("<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Table {id}\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm rot=\"{rot}\"><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr/><a:tblGrid>{grid}</a:tblGrid>{rows}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>"));
                }
                ObjectKind::Chart => {
                    let chart = o.chart.as_ref().ok_or("Chart data missing")?;
                    let rid = format!("chart{id}");
                    let name = format!("chart{n}_{id}");
                    rels.push_str(&format!("<Relationship Id=\"{rid}\" Type=\"{rns}/chart\" Target=\"../charts/{name}.xml\"/>"));
                    parts.extend(chart_parts(chart, &name, &mut overrides)?);
                    target.push_str(&format!("<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Chart {id}\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm rot=\"{rot}\"><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"{rid}\"/></a:graphicData></a:graphic></p:graphicFrame>"));
                }
            }
        }
        for (index, group_id) in group_order.iter().enumerate() {
            let id = objects.len() + 2 + index;
            let children = group_shapes.remove(group_id).unwrap();
            let xml=format!("<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"Group {id}\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"9144000\" cy=\"5143500\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"9144000\" cy=\"5143500\"/></a:xfrm></p:grpSpPr>{children}</p:grpSp>");
            shapes = shapes.replace(&format!("<!--suite42-group-{group_id}-->"), &xml);
        }
        if !slide.notes.is_empty() {
            rels.push_str(&format!("<Relationship Id=\"notes\" Type=\"{rns}/notesSlide\" Target=\"../notesSlides/notesSlide{n}.xml\"/>"));
            overrides.push_str(&format!("<Override PartName=\"/ppt/notesSlides/notesSlide{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml\"/>"));
            parts.push((format!("ppt/notesSlides/notesSlide{n}.xml"), notes::slide(&slide.notes)));
            parts.push((format!("ppt/notesSlides/_rels/notesSlide{n}.xml.rels"), notes::relationships(n)));
        }
        let transition = timing_xml(slide.timing);
        let animations = crate::animation::pptx_timing(&slide.animations, |object| {
            slide.objects.iter().position(|o| o.id == object).map(|k| k as u64 + 2)
        })?;
        let visibility = visibility_attr(slide.hidden);
        parts.push((format!("ppt/slides/slide{n}.xml"),format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><p:sld xmlns:p=\"{pns}\" xmlns:a=\"{ans}\" xmlns:r=\"{rns}\"{visibility}><p:cSld><p:spTree>{group}{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>{transition}{animations}</p:sld>").into_bytes()));
        parts.push((
            format!("ppt/slides/_rels/slide{n}.xml.rels"),
            format!("<Relationships xmlns=\"{pkg}\">{rels}</Relationships>").into_bytes(),
        ));
    }
    parts.push(("ppt/presentation.xml".into(),format!("<p:presentation xmlns:p=\"{pns}\" xmlns:r=\"{rns}\"><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"master\"/></p:sldMasterIdLst>{notes_master}<p:sldIdLst>{slide_ids}</p:sldIdLst><p:sldSz cx=\"9144000\" cy=\"5143500\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>").into_bytes()));
    parts.push((
        "ppt/_rels/presentation.xml.rels".into(),
        format!("<Relationships xmlns=\"{pkg}\">{pres_rels}</Relationships>").into_bytes(),
    ));
    parts.push(("_rels/.rels".into(),format!("<Relationships xmlns=\"{pkg}\"><Relationship Id=\"main\" Type=\"{rns}/officeDocument\" Target=\"ppt/presentation.xml\"/></Relationships>").into_bytes()));
    let background = if deck.theme().is_some() {
        "<p:bg><p:bgPr><a:solidFill><a:schemeClr val=\"bg1\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>"
    } else {
        ""
    };
    let master=format!("<p:sldMaster xmlns:p=\"{pns}\" xmlns:a=\"{ans}\" xmlns:r=\"{rns}\"><p:cSld>{background}<p:spTree>{group}</p:spTree></p:cSld><p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/><p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"layout\"/></p:sldLayoutIdLst><p:txStyles/></p:sldMaster>");
    parts.push((
        "ppt/slideMasters/slideMaster1.xml".into(),
        master.into_bytes(),
    ));
    parts.push(("ppt/slideMasters/_rels/slideMaster1.xml.rels".into(),format!("<Relationships xmlns=\"{pkg}\"><Relationship Id=\"layout\" Type=\"{rns}/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/><Relationship Id=\"theme\" Type=\"{rns}/theme\" Target=\"../theme/theme1.xml\"/></Relationships>").into_bytes()));
    parts.push(("ppt/slideLayouts/slideLayout1.xml".into(),format!("<p:sldLayout xmlns:p=\"{pns}\" xmlns:a=\"{ans}\" xmlns:r=\"{rns}\" type=\"blank\" preserve=\"1\"><p:cSld name=\"Blank\"><p:spTree>{group}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>").into_bytes()));
    parts.push(("ppt/slideLayouts/_rels/slideLayout1.xml.rels".into(),format!("<Relationships xmlns=\"{pkg}\"><Relationship Id=\"master\" Type=\"{rns}/slideMaster\" Target=\"../slideMasters/slideMaster1.xml\"/></Relationships>").into_bytes()));
    let mut colors = String::new();
    for (key, value) in [
        ("dk1", "000000"),
        ("lt1", "FFFFFF"),
        ("dk2", "44546A"),
        ("lt2", "E7E6E6"),
        ("accent1", "4472C4"),
        ("accent2", "ED7D31"),
        ("accent3", "A5A5A5"),
        ("accent4", "FFC000"),
        ("accent5", "5B9BD5"),
        ("accent6", "70AD47"),
        ("hlink", "0563C1"),
        ("folHlink", "954F72"),
    ] {
        colors.push_str(&format!("<a:{key}><a:srgbClr val=\"{value}\"/></a:{key}>"));
    }
    let solid = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    let theme = match deck.theme() {
        Some(theme) => theme.drawingml(),
        None => format!("<a:theme xmlns:a=\"{ans}\" name=\"Suite42\"><a:themeElements><a:clrScheme name=\"Suite42\">{colors}</a:clrScheme><a:fontScheme name=\"Suite42\"><a:majorFont><a:latin typeface=\"Arial\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:majorFont><a:minorFont><a:latin typeface=\"Arial\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont></a:fontScheme><a:fmtScheme name=\"Suite42\"><a:fillStyleLst>{}</a:fillStyleLst><a:lnStyleLst>{}</a:lnStyleLst><a:effectStyleLst>{}</a:effectStyleLst><a:bgFillStyleLst>{}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>",solid.repeat(3),format!("<a:ln>{solid}</a:ln>").repeat(3),"<a:effectStyle><a:effectLst/></a:effectStyle>".repeat(3),solid.repeat(3)),
    };
    parts.push(("ppt/theme/theme1.xml".into(), theme.into_bytes()));
    let types=format!("<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpg\" ContentType=\"image/jpeg\"/><Default Extension=\"xlsx\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet\"/><Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/><Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/><Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/><Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>{overrides}</Types>");
    parts.push(("[Content_Types].xml".into(), types.into_bytes()));
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let opt = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, data) in parts {
        zip.start_file(name, opt).map_err(|e| e.to_string())?;
        zip.write_all(&data).map_err(|e| e.to_string())?;
    }
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

/// Text style of the legacy title (`title`) or body under the deck theme.
pub(crate) fn themed_style(theme: Option<&crate::theme::Theme>, title: bool) -> TextStyle {
    let mut style = TextStyle::default();
    if let Some(theme) = theme {
        style.color = theme.text();
        style.family = if title { theme.major_font.clone() } else { theme.minor_font.clone() };
    }
    style
}
/// Chart part, its relationships and embedded workbook for a new chart named `name`.
fn chart_parts(chart: &crate::chart::Chart, name: &str, overrides: &mut String) -> Result<Vec<(String, Vec<u8>)>, String> {
    overrides.push_str(&format!("<Override PartName=\"/ppt/charts/{name}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawingml.chart+xml\"/>"));
    Ok(vec![
        (format!("ppt/charts/{name}.xml"), crate::chart::to_drawingml(chart, Some("workbook")).into_bytes()),
        (format!("ppt/charts/_rels/{name}.xml.rels"), format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"workbook\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/package\" Target=\"../embeddings/{name}.xlsx\"/></Relationships>").into_bytes()),
        (format!("ppt/embeddings/{name}.xlsx"), crate::chart::workbook(chart)?),
    ])
}
/// Records a generated part's extension when it needs a default content type.
fn register_extension(path: &str, extensions: &mut HashSet<String>) {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    if !matches!(ext.as_str(), "xml" | "rels") {
        extensions.insert(ext);
    }
}
fn append_element_content(element: &mut String, addition: &str) -> Result<(), String> {
    if let Some(end) = element.rfind("</") {
        element.insert_str(end, addition);
        return Ok(());
    }
    let close = element.rfind("/>").ok_or("Invalid XML element")?;
    let start = element[..close].rfind('<').ok_or("Invalid XML element")? + 1;
    let name = element[start..close]
        .split_whitespace()
        .next()
        .ok_or("Invalid XML element")?
        .to_owned();
    element.replace_range(close..close + 2, &format!(">{addition}</{name}>"));
    Ok(())
}
fn prepend_element_content(element: &mut String, addition: &str) -> Result<(), String> {
    let end = element.find('>').ok_or("Invalid XML element")?;
    if element.as_bytes().get(end.wrapping_sub(1)) == Some(&b'/') {
        return append_element_content(element, addition);
    }
    element.insert_str(end + 1, addition);
    Ok(())
}
fn appended_objects(
    slide: &Slide,
    extras: &[SlideObject],
    max_id: u64,
    width: f64,
    height: f64,
) -> Result<(String, String, Vec<(String, Vec<u8>)>, String), String> {
    let mut temp_slide = slide.clone();
    temp_slide.objects = extras
        .iter()
        .cloned()
        .map(|mut o| {
            o.x *= width / 9144000.0;
            o.width *= width / 9144000.0;
            o.y *= height / 5143500.0;
            o.height *= height / 5143500.0;
            o
        })
        .collect();
    temp_slide.animations.clear();
    temp_slide.title.clear();
    temp_slide.body.clear();
    temp_slide.title_text = TextValue::from_raw(String::new());
    temp_slide.body_text = TextValue::from_raw(String::new());
    let next_id = slide.id.checked_add(1).ok_or("slide identity exhausted")?;
    let state = State {
        deck: Deck {
            version: 2,
            next_id,
            slides: vec![temp_slide],
            theme: None,
        },
        selected: slide.id,
    };
    let temp = Presentation {
        history: SnapshotHistory::new(state, HISTORY_LIMIT),
    };
    let bytes = export_new(&temp)?;
    let mut z = ZipArchive::new(Cursor::new(bytes.as_slice())).map_err(|e| e.to_string())?;
    let xmlbytes = read(&mut z, "ppt/slides/slide1.xml")?;
    let xmltext = std::str::from_utf8(&xmlbytes).map_err(|e| e.to_string())?;
    let doc = xml(&xmlbytes)?;
    let tree = local(doc.root_element(), "spTree").ok_or("Generated shape tree missing")?;
    let nodes = tree
        .children()
        .filter(|n| n.is_element() && matches!(n.tag_name().name(), "sp" | "pic" | "graphicFrame"))
        .collect::<Vec<_>>();
    if nodes.len() != extras.len() {
        return Err("Generated shape mismatch".into());
    }
    let mut fragments = String::new();
    let mut relationships = String::new();
    let mut media = Vec::new();
    let mut overrides = String::new();
    for (index, (node, object)) in nodes.iter().zip(extras).enumerate() {
        let old = index + 2;
        let new = max_id
            .checked_add(index as u64 + 1)
            .ok_or("PPTX object ID exhausted")?;
        let mut fragment = xmltext[node.range()].to_owned();
        fragment = fragment.replacen(
            &format!("<p:cNvPr id=\"{old}\""),
            &format!("<p:cNvPr id=\"{new}\""),
            1,
        );
        let insert = fragment
            .find(|c: char| c == '>' || c.is_whitespace())
            .ok_or("Invalid generated shape")?;
        fragment.insert_str(insert," xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"");
        if matches!(object.kind, ObjectKind::Picture) {
            let ext = if object.media.starts_with(b"\x89PNG\r\n\x1a\n") {
                "png"
            } else if object.media.starts_with(b"\xff\xd8\xff") {
                "jpg"
            } else {
                return Err("Unsupported image encoding".into());
            };
            let rid = format!("suite42_{}_{}", slide.id, object.id);
            let file = format!("suite42_{}_{}.{ext}", slide.id, object.id);
            fragment = fragment.replace(
                &format!("r:embed=\"image{old}\""),
                &format!("r:embed=\"{rid}\""),
            );
            relationships.push_str(&format!("<Relationship Id=\"{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"../media/{file}\"/>"));
            media.push((format!("ppt/media/{file}"), object.media.to_vec()));
        }
        if let Some(chart) = object.chart.as_ref().filter(|_| matches!(object.kind, ObjectKind::Chart)) {
            let name = format!("suite42_{}_{}", slide.id, object.id);
            fragment = fragment.replace(&format!("r:id=\"chart{old}\""), &format!("r:id=\"{name}\""));
            relationships.push_str(&format!("<Relationship Id=\"{name}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart\" Target=\"../charts/{name}.xml\"/>"));
            media.extend(chart_parts(chart, &name, &mut overrides)?);
        }
        fragments.push_str(&fragment);
    }
    Ok((fragments, relationships, media, overrides))
}

fn read_preset(node: roxmltree::Node<'_, '_>) -> Result<Option<crate::geometry::Preset>, String> {
    let Some(geom) = local(node, "prstGeom") else {
        return Ok(None);
    };
    let name = attr(geom, "prst").unwrap_or("rect");
    if matches!(name, "rect" | "ellipse" | "line") {
        return Ok(None);
    }
    let mut preset = crate::geometry::Preset::new(name)?;
    if let Some(list) = geom
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "avLst")
    {
        for gd in list
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "gd")
        {
            let name = attr(gd, "name").ok_or("Missing adjustment name")?;
            let f = attr(gd, "fmla")
                .ok_or("Missing adjustment formula")?
                .split_whitespace()
                .collect::<Vec<_>>();
            if f.len() != 2 || f[0] != "val" {
                return Err("Unsupported adjustment formula".into());
            }
            let value = f[1].parse().map_err(|_| "Invalid adjustment value")?;
            if preset.adjustments.insert(name.into(), value).is_some() || !preset.valid() {
                return Err("Invalid preset adjustments".into());
            }
        }
    }
    Ok(Some(preset))
}
fn geometry_xml(preset: Option<&crate::geometry::Preset>, fallback: &str) -> String {
    let name = preset.map(|p| p.name.as_str()).unwrap_or(fallback);
    let adjustments = preset
        .map(|p| {
            p.adjustments
                .iter()
                .map(|(name, v)| format!("<a:gd name=\"{name}\" fmla=\"val {v}\"/>"))
                .collect::<String>()
        })
        .unwrap_or_default();
    format!("<a:prstGeom xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" prst=\"{name}\"><a:avLst>{adjustments}</a:avLst></a:prstGeom>")
}
#[cfg(test)]
mod smartart_tests {
    use super::*;

    fn rewrite(bytes: &[u8], edit: impl Fn(&str, Vec<u8>) -> Vec<u8>, extra: &[(&str, &str)]) -> Vec<u8> {
        let mut input = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..input.len() {
            let mut file = input.by_index(i).unwrap();
            let name = file.name().to_owned();
            let mut data = Vec::new();
            file.read_to_end(&mut data).unwrap();
            out.start_file(name.clone(), SimpleFileOptions::default()).unwrap();
            out.write_all(&edit(&name, data)).unwrap();
        }
        for (name, data) in extra {
            out.start_file(*name, SimpleFileOptions::default()).unwrap();
            out.write_all(data.as_bytes()).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    #[test]
    fn smartart_drawing_shapes_are_shown_and_diagram_parts_survive_edits() {
        let mut deck = Presentation::new();
        deck.insert_object(ObjectKind::Rectangle, "Box".into()).unwrap();
        let base = export_new(&deck).unwrap();
        let frame = r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="40" name="Diagram"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="914400" y="914400"/><a:ext cx="3657600" cy="1828800"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"><dgm:relIds xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" r:dm="dm1" r:lo="lo1" r:qs="qs1" r:cs="cs1"/></a:graphicData></a:graphic></p:graphicFrame>"#;
        let drawing = r#"<dsp:drawing xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><dsp:spTree><dsp:nvGrpSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvGrpSpPr/></dsp:nvGrpSpPr><dsp:grpSpPr/><dsp:sp modelId="{1}"><dsp:nvSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1828800" cy="914400"/></a:xfrm><a:prstGeom prst="roundRect"><a:avLst/></a:prstGeom><a:solidFill><a:schemeClr val="accent1"/></a:solidFill></dsp:spPr><dsp:style><a:lnRef idx="2"><a:scrgbClr r="0" g="0" b="0"/></a:lnRef><a:fillRef idx="1"><a:scrgbClr r="0" g="0" b="0"/></a:fillRef><a:effectRef idx="0"><a:scrgbClr r="0" g="0" b="0"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="lt1"/></a:fontRef></dsp:style><dsp:txBody><a:bodyPr/><a:p><a:r><a:rPr sz="2000"/><a:t>Plan</a:t></a:r></a:p></dsp:txBody></dsp:sp><dsp:sp modelId="{2}"><dsp:nvSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr><a:xfrm><a:off x="1828800" y="914400"/><a:ext cx="1828800" cy="914400"/></a:xfrm><a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="70AD47"/></a:solidFill></dsp:spPr><dsp:txBody><a:bodyPr/><a:p><a:r><a:t>Do</a:t></a:r></a:p></dsp:txBody></dsp:sp></dsp:spTree></dsp:drawing>"#;
        let data = r#"<dgm:dataModel xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><dgm:ptLst/><dgm:extLst><a:ext uri="http://schemas.microsoft.com/office/drawing/2008/diagram"><dsp:dataModelExt xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" relId="dr1" minVer="http://schemas.openxmlformats.org/drawingml/2006/diagram"/></a:ext></dgm:extLst></dgm:dataModel>"#;
        let package = rewrite(
            &base,
            |name, data| match name {
                "ppt/slides/slide1.xml" => String::from_utf8(data).unwrap().replace("</p:spTree>", &format!("{frame}</p:spTree>")).into_bytes(),
                "ppt/slides/_rels/slide1.xml.rels" => String::from_utf8(data).unwrap().replace("</Relationships>", "<Relationship Id=\"dm1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramData\" Target=\"../diagrams/data1.xml\"/><Relationship Id=\"dr1\" Type=\"http://schemas.microsoft.com/office/2007/relationships/diagramDrawing\" Target=\"../diagrams/drawing1.xml\"/></Relationships>").into_bytes(),
                _ => data,
            },
            &[("ppt/diagrams/data1.xml", data), ("ppt/diagrams/drawing1.xml", drawing)],
        );
        let (mut opened, source) = import(&package).unwrap();
        assert_eq!(opened.slides()[0].objects.len(), 1, "the diagram is not an editable object");
        let shapes = source.decorations(opened.slides()[0].id);
        assert_eq!(shapes.len(), 2);
        let (box_, circle) = (&shapes[0], &shapes[1]);
        assert_eq!((box_.x, box_.y, box_.width, box_.height), (72.0, 72.0, 144.0, 72.0));
        assert_eq!(box_.fill, [0x44, 0x72, 0xC4]);
        assert_eq!(box_.text, "Plan");
        assert_eq!(box_.text_style.color, [255, 255, 255]);
        assert_eq!(box_.text_style.points, 20.0);
        assert_eq!(box_.preset.as_ref().map(|p| p.name.as_str()), Some("roundRect"));
        assert_eq!((circle.kind.clone(), circle.x, circle.y, circle.fill), (ObjectKind::Ellipse, 216.0, 144.0, [0x70, 0xAD, 0x47]));
        let mut object = opened.slides()[0].objects[0].clone();
        object.x += 10.0;
        opened.update_object(object).unwrap();
        let saved = export(&opened, &source).unwrap();
        let read_entry = |bytes: &[u8], name: &str| {
            let mut z = ZipArchive::new(Cursor::new(bytes)).unwrap();
            let mut out = Vec::new();
            z.by_name(name).unwrap().read_to_end(&mut out).unwrap();
            out
        };
        for part in ["ppt/diagrams/data1.xml", "ppt/diagrams/drawing1.xml", "ppt/slides/_rels/slide1.xml.rels"] {
            assert_eq!(read_entry(&saved, part), read_entry(&package, part));
        }
        assert!(String::from_utf8(read_entry(&saved, "ppt/slides/slide1.xml")).unwrap().contains("r:dm=\"dm1\""));
    }
}
