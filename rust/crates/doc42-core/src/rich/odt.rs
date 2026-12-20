//! OpenDocument Text package adapter for common text, styles, lists, tables and pictures.
use super::*;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{Cursor, Read, Write},
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};
const O: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
const T: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const S: &str = "urn:oasis:names:tc:opendocument:xmlns:style:1.0";
const F: &str = "urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0";
const TB: &str = "urn:oasis:names:tc:opendocument:xmlns:table:1.0";
const D: &str = "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0";
const SVG: &str = "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0";
const XL: &str = "http://www.w3.org/1999/xlink";
const MIME: &str = "application/vnd.oasis.opendocument.text";
mod drawing;
mod sections;
/// The page settings of the first page layout of a styles document (for tests of other modules).
#[cfg(test)]
pub(super) fn sections_page_of(styles: &roxmltree::Document<'_>) -> Result<PageSettings, Error> {
    sections::page_of(styles, None)
}
const NS:&str="xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" xmlns:xlink=\"http://www.w3.org/1999/xlink\"";
fn bad(e: impl std::fmt::Display) -> Error {
    Error::Invalid(e.to_string())
}
fn unsupported(s: impl Into<String>) -> Error {
    Error::Unsupported(s.into())
}
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
fn attr<'a>(n: roxmltree::Node<'a, 'a>, ns: &str, name: &str) -> Option<&'a str> {
    n.attribute((ns, name))
}
fn length(value: &str) -> Result<i32, Error> {
    let s = value.trim();
    let (n, factor) = if let Some(v) = s.strip_suffix("pt") {
        (v, 20.0)
    } else if let Some(v) = s.strip_suffix("cm") {
        (v, 1440.0 / 2.54)
    } else if let Some(v) = s.strip_suffix("mm") {
        (v, 1440.0 / 25.4)
    } else if let Some(v) = s.strip_suffix("in") {
        (v, 1440.0)
    } else if let Some(v) = s.strip_suffix("px") {
        (v, 15.0)
    } else if s == "0" {
        ("0", 1.0)
    } else {
        return Err(unsupported("ODT length unit"));
    };
    let n = n.parse::<f64>().map_err(bad)? * factor;
    if !n.is_finite() || !(-2_000_000.0..=2_000_000.0).contains(&n) {
        return Err(bad("ODT length"));
    }
    Ok(n.round() as i32)
}
fn nonnegative(v: &str) -> Result<u32, Error> {
    u32::try_from(length(v)?).map_err(|_| bad("negative ODT length"))
}
fn color(v: &str) -> Result<u32, Error> {
    let h = v
        .strip_prefix('#')
        .ok_or_else(|| unsupported("ODT color"))?;
    if h.len() != 6 {
        return Err(unsupported("ODT color"));
    }
    u32::from_str_radix(h, 16).map_err(bad)
}
#[derive(Clone, Default)]
struct Def {
    parent: Option<String>,
    run: RunPatch,
    para: ParaPatch,
}
#[derive(Clone, Default)]
struct RunPatch {
    font: Option<String>,
    size: Option<u16>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    color: Option<u32>,
    highlight: Option<u32>,
    extra: BTreeMap<String, String>,
}
#[derive(Clone, Default)]
struct ParaPatch {
    align: Option<Alignment>,
    left: Option<i32>,
    right: Option<i32>,
    first: Option<i32>,
    before: Option<u32>,
    after: Option<u32>,
    line: Option<(i32, u32)>,
    tabs: Option<Vec<i32>>,
    extra: BTreeMap<String, String>,
}
struct Styles {
    defs: HashMap<(String, String), Def>,
    list_types: HashMap<(String, u8), bool>,
    /// Graphic styles of frames and shapes by name.
    graphics: HashMap<String, Graphic>,
    /// Gradients, stroke dashes and markers of drawn shapes by name.
    drawing: drawing::Definitions,
    /// Number formats of list styles by name (level 0 is text:level 1).
    list_levels: HashMap<String, BTreeMap<u8, ListLevel>>,
    cell_fills: HashMap<String, Option<u32>>,
    cell_borders: HashMap<String, Option<Border>>,
    column_widths: HashMap<String, u32>,
    unsupported_column_styles: HashSet<String>,
    unsupported_cell_styles: HashSet<String>,
    default_paragraph: Def,
    default_text: Def,
    named: HashSet<(String, String)>,
}
impl Styles {
    fn new(docs: &[&roxmltree::Document<'_>]) -> Result<Self, Error> {
        let mut out = Self {
            defs: HashMap::new(),
            list_types: HashMap::new(),
            list_levels: HashMap::new(),
            graphics: HashMap::new(),
            drawing: drawing::Definitions::default(),
            cell_fills: HashMap::new(),
            cell_borders: HashMap::new(),
            column_widths: HashMap::new(),
            unsupported_column_styles: HashSet::new(),
            unsupported_cell_styles: HashSet::new(),
            default_paragraph: Def::default(),
            default_text: Def::default(),
            named: HashSet::new(),
        };
        let mut fonts = HashMap::new();
        for doc in docs {
            for n in doc
                .descendants()
                .filter(|n| n.has_tag_name((S, "font-face")))
            {
                if let (Some(name), Some(face)) = (attr(n, S, "name"), attr(n, SVG, "font-family"))
                {
                    fonts.insert(name.to_owned(), face.trim_matches(['\'', '"']).to_owned());
                }
            }
        }
        for doc in docs {
            for n in doc
                .descendants()
                .filter(|n| n.has_tag_name((S, "default-style")))
            {
                let family = attr(n, S, "family").unwrap_or("");
                let mut d = Def::default();
                for p in n.children().filter(|n| n.is_element()) {
                    match p.tag_name().name() {
                        "text-properties" => d.run = run_patch(p)?,
                        "paragraph-properties" => d.para = para_patch(p)?,
                        _ => {}
                    }
                }
                match family {
                    "paragraph" => out.default_paragraph = d,
                    "text" => out.default_text = d,
                    _ => {}
                }
            }
            for n in doc.descendants().filter(|n| n.has_tag_name((S, "style"))) {
                let Some(name) = attr(n, S, "name") else {
                    continue;
                };
                let family = attr(n, S, "family").unwrap_or("");
                if family == "table-column" {
                    let mut width = None;
                    let mut unsupported_style = attr(n, S, "parent-style-name").is_some();
                    for property in n.children().filter(|p| p.is_element()) {
                        if !property.has_tag_name((S, "table-column-properties"))
                            || property.children().any(|c| c.is_element())
                        {
                            unsupported_style = true;
                            continue;
                        }
                        for a in property.attributes() {
                            if a.namespace() == Some(S) && a.name() == "column-width" {
                                match nonnegative(a.value()) {
                                    Ok(v) if v > 0 && v <= 2_000_000 => width = Some(v),
                                    _ => unsupported_style = true,
                                }
                            } else {
                                unsupported_style = true;
                            }
                        }
                    }
                    if let Some(width) = width {
                        out.column_widths.insert(name.into(), width);
                    } else {
                        unsupported_style = true;
                    }
                    if unsupported_style {
                        out.unsupported_column_styles.insert(name.into());
                    }
                    continue;
                }
                if family == "table-cell" {
                    let mut fill = None;
                    let mut border = None;
                    let mut unsupported_style = attr(n, S, "parent-style-name").is_some();
                    for property in n.children().filter(|p| p.is_element()) {
                        if !property.has_tag_name((S, "table-cell-properties"))
                            || property.children().any(|c| c.is_element())
                        {
                            unsupported_style = true;
                            continue;
                        }
                        for a in property.attributes() {
                            if a.namespace() == Some(F) && a.name() == "background-color" {
                                if a.value() != "transparent" {
                                    match color(a.value()) {
                                        Ok(value) => fill = Some(value),
                                        Err(_) => unsupported_style = true,
                                    }
                                }
                            } else if a.namespace() == Some(F) && a.name() == "border" {
                                if a.value() != "none" {
                                    let parts = a.value().split_whitespace().collect::<Vec<_>>();
                                    if parts.len() != 3 || parts[1] != "solid" {
                                        unsupported_style = true;
                                    } else {
                                        match (nonnegative(parts[0]), color(parts[2])) {
                                            (Ok(width), Ok(color))
                                                if width > 0 && width <= u16::MAX as u32 =>
                                            {
                                                border = Some(Border {
                                                    width_twips: width as u16,
                                                    color,
                                                })
                                            }
                                            _ => unsupported_style = true,
                                        }
                                    }
                                }
                            } else {
                                unsupported_style = true;
                            }
                        }
                    }
                    out.cell_fills.insert(name.into(), fill);
                    out.cell_borders.insert(name.into(), border);
                    if unsupported_style {
                        out.unsupported_cell_styles.insert(name.into());
                    }
                    continue;
                }
                if !matches!(family, "paragraph" | "text") {
                    continue;
                }
                if n.parent().is_some_and(|p| p.has_tag_name((O, "styles"))) {
                    out.named.insert((family.into(), name.into()));
                }
                let mut d = Def {
                    parent: attr(n, S, "parent-style-name").map(str::to_owned),
                    ..Def::default()
                };
                for p in n.children().filter(|n| n.is_element()) {
                    match p.tag_name().name() {
                        "text-properties" => d.run = run_patch(p)?,
                        "paragraph-properties" => d.para = para_patch(p)?,
                        _ => {}
                    }
                }
                out.defs.insert((family.into(), name.into()), d);
            }
            out.drawing.read(doc);
            for n in doc.descendants().filter(|n| n.has_tag_name((S, "style")) && attr(*n, S, "family") == Some("graphic")) {
                if let Some(name) = attr(n, S, "name") {
                    let mut g = attr(n, S, "parent-style-name").and_then(|p| out.graphics.get(p)).cloned().unwrap_or_default();
                    if let Some(props) = n.children().find(|c| c.has_tag_name((S, "graphic-properties"))) {
                        g.read(props);
                    }
                    out.graphics.insert(name.into(), g);
                }
            }
            for n in doc
                .descendants()
                .filter(|n| n.has_tag_name((T, "list-style")))
            {
                if let Some(name) = attr(n, S, "name") {
                    for child in n.children().filter(|c| c.is_element()) {
                        let numbered = match child.tag_name().name() {
                            "list-level-style-number" => true,
                            "list-level-style-bullet" => false,
                            _ => return Err(unsupported("ODT list level style")),
                        };
                        let level = attr(child, T, "level")
                            .unwrap_or("1")
                            .parse::<u8>()
                            .map_err(bad)?;
                        out.list_types.insert((name.into(), level), numbered);
                        if (1..=10).contains(&level) {
                            out.list_levels.entry(name.into()).or_default().insert(level - 1, list_level(child, level, numbered));
                        }
                    }
                }
            }
        }
        for d in out
            .defs
            .values_mut()
            .chain([&mut out.default_paragraph, &mut out.default_text])
        {
            if let Some(font) = &d.run.font {
                if let Some(face) = fonts.get(font) {
                    d.run.font = Some(face.clone());
                }
            }
        }
        Ok(out)
    }
    fn defaults(&self, run: &mut TextStyle, para: &mut ParagraphStyle) {
        apply_run(run, &self.default_text.run);
        apply_run(run, &self.default_paragraph.run);
        apply_para(para, &self.default_paragraph.para);
    }
    fn resolve(
        &self,
        family: &str,
        name: &str,
        run: &mut TextStyle,
        para: &mut ParagraphStyle,
        seen: &mut HashSet<String>,
    ) -> Result<(), Error> {
        if !seen.insert(name.into()) {
            return Err(bad("cyclic ODT style"));
        }
        let d = self
            .defs
            .get(&(family.into(), name.into()))
            .ok_or_else(|| unsupported(format!("ODT style {name}")))?;
        if let Some(parent) = &d.parent {
            self.resolve(family, parent, run, para, seen)?
        }
        apply_run(run, &d.run);
        apply_para(para, &d.para);
        Ok(())
    }
    fn named_source(&self, family: &str, name: Option<&str>) -> Option<String> {
        let mut current = name?;
        let mut seen = HashSet::new();
        loop {
            if !seen.insert(current.to_owned()) {
                return None;
            }
            if self.named.contains(&(family.into(), current.into())) {
                return Some(current.into());
            }
            current = self
                .defs
                .get(&(family.into(), current.into()))?
                .parent
                .as_deref()?;
        }
    }
    fn apply(
        &self,
        family: &str,
        name: Option<&str>,
        run: &mut TextStyle,
        para: &mut ParagraphStyle,
    ) -> Result<(), Error> {
        if let Some(name) = name {
            self.resolve(family, name, run, para, &mut HashSet::new())?;
        }
        Ok(())
    }
}
/// Is it a frame or a drawn shape?
fn is_drawing(n: roxmltree::Node<'_, '_>) -> bool {
    n.is_element() && n.tag_name().namespace() == Some(D) && matches!(n.tag_name().name(), "frame" | "rect" | "ellipse" | "line" | "custom-shape")
}
fn is_text_box(n: roxmltree::Node<'_, '_>) -> bool {
    n.has_tag_name((D, "frame")) && n.children().any(|c| c.has_tag_name((D, "text-box")))
}
/// What the layout needs of a graphic style: wrapping, position references, clip, fill and outline.
#[derive(Clone, Debug, Default)]
struct Graphic {
    wrap: Option<super::extras::Wrap>,
    x_from: super::AnchorFrom,
    y_from: super::AnchorFrom,
    /// fo:clip lengths: top, right, bottom, left.
    clip: Option<[i32; 4]>,
    fill: Option<u32>,
    fill_none: bool,
    stroke: Option<u32>,
    stroke_none: bool,
    stroke_width: Option<i32>,
    /// draw:fill="gradient" and the draw:fill-gradient-name.
    gradient_fill: bool,
    gradient: Option<String>,
    /// draw:fill="hatch" or "bitmap", its definition's name, and whether a hatch is drawn on the fill colour.
    hatch_fill: bool,
    hatch: Option<String>,
    hatch_solid: bool,
    bitmap_fill: bool,
    bitmap: Option<String>,
    /// draw:stroke="dash" and the draw:stroke-dash name.
    dashed: bool,
    dash: Option<String>,
    /// draw:marker-start and draw:marker-end names.
    marker_start: Option<String>,
    marker_end: Option<String>,
    /// draw:marker-start-width and draw:marker-end-width (twips).
    marker_start_width: Option<i32>,
    marker_end_width: Option<i32>,
}
impl Graphic {
    fn read(&mut self, p: roxmltree::Node<'_, '_>) {
        use super::extras::Wrap;
        if let Some(wrap) = attr(p, S, "wrap") {
            self.wrap = Some(match wrap {
                "none" => Wrap::TopBottom,
                "run-through" if attr(p, S, "run-through") == Some("background") => Wrap::Behind,
                "run-through" => Wrap::InFront,
                _ => Wrap::Square,
            });
        }
        let relation = |v: Option<&str>| match v {
            Some("page") => Some(super::AnchorFrom::Page),
            Some("page-content" | "page-content-left" | "page-content-right") => Some(super::AnchorFrom::Margin),
            Some(_) => Some(super::AnchorFrom::Paragraph),
            None => None,
        };
        if let Some(r) = relation(attr(p, S, "horizontal-rel")) {
            self.x_from = r;
        }
        if let Some(r) = relation(attr(p, S, "vertical-rel")) {
            self.y_from = r;
        }
        if let Some(clip) = attr(p, F, "clip").and_then(|c| c.trim().strip_prefix("rect(")).and_then(|c| c.strip_suffix(')')) {
            let values: Vec<i32> = clip.split([',', ' ']).filter(|v| !v.is_empty()).filter_map(|v| length(v).ok()).collect();
            if let [t, r, b, l] = values[..] {
                self.clip = Some([t, r, b, l]);
            }
        }
        match attr(p, D, "fill") {
            Some("none") => (self.fill_none, self.gradient_fill) = (true, false),
            Some(fill) => {
                (self.fill_none, self.gradient_fill) = (false, fill == "gradient");
                (self.hatch_fill, self.bitmap_fill) = (fill == "hatch", fill == "bitmap");
            }
            None => {}
        }
        if let Some(name) = attr(p, D, "fill-hatch-name") {
            self.hatch = Some(name.into());
        }
        if let Some(solid) = attr(p, D, "fill-hatch-solid") {
            self.hatch_solid = solid == "true";
        }
        if let Some(name) = attr(p, D, "fill-image-name") {
            self.bitmap = Some(name.into());
        }
        if let Some(name) = attr(p, D, "fill-gradient-name") {
            self.gradient = Some(name.into());
        }
        if let Some(name) = attr(p, D, "stroke-dash") {
            self.dash = Some(name.into());
        }
        if let Some(name) = attr(p, D, "marker-start") {
            self.marker_start = Some(name.into());
        }
        if let Some(name) = attr(p, D, "marker-end") {
            self.marker_end = Some(name.into());
        }
        if let Some(w) = attr(p, D, "marker-start-width").and_then(|w| length(w).ok()) {
            self.marker_start_width = Some(w);
        }
        if let Some(w) = attr(p, D, "marker-end-width").and_then(|w| length(w).ok()) {
            self.marker_end_width = Some(w);
        }
        if let Some(c) = attr(p, D, "fill-color").and_then(|c| color(c).ok()) {
            self.fill = Some(c);
        }
        match attr(p, D, "stroke") {
            Some("none") => (self.stroke_none, self.dashed) = (true, false),
            Some(stroke) => (self.stroke_none, self.dashed) = (false, stroke == "dash"),
            None => {}
        }
        if let Some(c) = attr(p, SVG, "stroke-color").and_then(|c| color(c).ok()) {
            self.stroke = Some(c);
        }
        if let Some(w) = attr(p, SVG, "stroke-width").and_then(|w| length(w).ok()) {
            self.stroke_width = Some(w);
        }
    }
}
/// The number format of an OpenDocument list level style: `style:num-format` with its prefix and suffix,
/// `text:display-levels` and `text:start-value`, or the bullet character.
fn list_level(n: roxmltree::Node<'_, '_>, level: u8, numbered: bool) -> ListLevel {
    if !numbered {
        let bullet = attr(n, T, "bullet-char").filter(|b| !b.trim().is_empty()).unwrap_or("•");
        return ListLevel { format: "bullet".into(), text: bullet.into(), start: 1 };
    }
    let format = match attr(n, S, "num-format").unwrap_or("1") {
        "" => "none",
        "a" => "lowerLetter",
        "A" => "upperLetter",
        "i" => "lowerRoman",
        "I" => "upperRoman",
        _ => "decimal",
    };
    let shown = attr(n, T, "display-levels").and_then(|v| v.parse::<u8>().ok()).unwrap_or(1).clamp(1, level);
    let numbers: Vec<String> = (level + 1 - shown..=level).map(|l| format!("%{l}")).collect();
    let numbers = if format == "none" { String::new() } else { numbers.join(".") };
    let text = format!("{}{numbers}{}", attr(n, S, "num-prefix").unwrap_or(""), attr(n, S, "num-suffix").unwrap_or(""));
    let start = attr(n, T, "start-value").and_then(|v| v.parse().ok()).unwrap_or(1);
    ListLevel { format: format.into(), text, start }
}
/// The OpenDocument attributes of a list level (the reverse of [`list_level`]); None for bullets.
fn list_level_attributes(l: &ListLevel) -> Option<String> {
    let format = match l.format.as_str() {
        "bullet" => return None,
        "none" => "",
        "lowerLetter" => "a",
        "upperLetter" => "A",
        "lowerRoman" => "i",
        "upperRoman" => "I",
        _ => "1",
    };
    let first = l.text.find('%');
    let last = l.text.rfind('%').map(|i| i + 1 + l.text[i + 1..].chars().take_while(char::is_ascii_digit).map(char::len_utf8).sum::<usize>());
    let (prefix, suffix) = match (first, last) {
        (Some(a), Some(b)) => (&l.text[..a], &l.text[b..]),
        _ => ("", l.text.as_str()),
    };
    let shown = l.text.matches('%').count().max(1);
    let mut out = format!(" style:num-format=\"{format}\"");
    if !prefix.is_empty() {
        out.push_str(&format!(" style:num-prefix=\"{}\"", esc(prefix)));
    }
    if !suffix.is_empty() {
        out.push_str(&format!(" style:num-suffix=\"{}\"", esc(suffix)));
    }
    if shown > 1 {
        out.push_str(&format!(" text:display-levels=\"{shown}\""));
    }
    if l.start != 1 {
        out.push_str(&format!(" text:start-value=\"{}\"", l.start));
    }
    Some(out)
}
fn attr_key(a: roxmltree::Attribute<'_, '_>) -> Result<String, Error> {
    let prefix = match a.namespace() {
        Some(F) => "fo",
        Some(S) => "style",
        Some(T) => "text",
        Some(SVG) => "svg",
        _ => return Err(unsupported("unknown ODT style namespace")),
    };
    Ok(format!("{prefix}:{}", a.name()))
}
fn extra_attrs(extra: &BTreeMap<String, String>) -> Result<String, Error> {
    let mut out = String::new();
    for (k, v) in extra {
        let (prefix, local) = k.split_once(':').ok_or_else(|| bad("ODT attribute name"))?;
        if !matches!(prefix, "fo" | "style" | "text" | "svg")
            || local.is_empty()
            || !local
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return Err(bad("ODT attribute name"));
        }
        out.push_str(&format!(" {k}=\"{}\"", esc(v)));
    }
    Ok(out)
}
fn run_patch(n: roxmltree::Node<'_, '_>) -> Result<RunPatch, Error> {
    let mut p = RunPatch::default();
    for a in n.attributes() {
        match (a.namespace(), a.name()) {
            (Some(S), "font-name") => p.font = Some(a.value().into()),
            (Some(F), "font-family") => p.font = Some(a.value().trim_matches(['\'', '"']).into()),
            (Some(F), "font-size") => {
                let n = length(a.value())?;
                p.size = Some(u16::try_from((n + 5) / 10).map_err(|_| bad("ODT font size"))?)
            }
            (Some(F), "font-weight") => {
                p.bold = Some(matches!(a.value(), "bold" | "700" | "800" | "900"))
            }
            (Some(F), "font-style") => p.italic = Some(matches!(a.value(), "italic" | "oblique")),
            (Some(S), "text-underline-style") => p.underline = Some(a.value() != "none"),
            (Some(S), "text-line-through-style") => p.strike = Some(a.value() != "none"),
            (Some(F), "color") => p.color = Some(color(a.value())?),
            (Some(F), "background-color") if a.value() != "transparent" => {
                p.highlight = Some(color(a.value())?)
            }
            _ => {
                p.extra.insert(attr_key(a)?, a.value().into());
            }
        }
    }
    Ok(p)
}
fn para_patch(n: roxmltree::Node<'_, '_>) -> Result<ParaPatch, Error> {
    let mut p = ParaPatch::default();
    for a in n.attributes() {
        match (a.namespace(), a.name()) {
            (Some(F), "text-align") => {
                p.align = Some(match a.value() {
                    "start" | "left" => Alignment::Left,
                    "center" => Alignment::Center,
                    "end" | "right" => Alignment::Right,
                    "justify" => Alignment::Justify,
                    _ => return Err(unsupported("ODT alignment")),
                })
            }
            // A page-number restart starts a section (read with the master page, see `sections`).
            (Some(S), "page-number") => {}
            (Some(F), "margin-left") => p.left = Some(length(a.value())?),
            (Some(F), "margin-right") => p.right = Some(length(a.value())?),
            (Some(F), "text-indent") => p.first = Some(length(a.value())?),
            (Some(F), "margin-top") => p.before = Some(nonnegative(a.value())?),
            (Some(F), "margin-bottom") => p.after = Some(nonnegative(a.value())?),
            (Some(F), "line-height") => {
                if a.value().ends_with('%') {
                    let percent: f64 = a.value().trim_end_matches('%').parse().map_err(bad)?;
                    if !percent.is_finite() || percent <= 0.0 || percent * 2.4 > u32::MAX as f64 {
                        return Err(unsupported("ODT line-height percentage"));
                    }
                    p.line = Some((0, (percent * 2.4).round() as u32));
                    p.extra.insert(attr_key(a)?, a.value().into());
                } else {
                    p.line = Some((length(a.value())?, 0))
                }
            }
            _ => {
                p.extra.insert(attr_key(a)?, a.value().into());
            }
        }
    }
    if let Some(stops) = n.children().find(|c| c.has_tag_name((S, "tab-stops"))) {
        let mut tabs = Vec::new();
        for tab in stops.children().filter(|c| c.is_element()) {
            if !tab.has_tag_name((S, "tab-stop"))
                || !matches!(attr(tab, S, "type"), None | Some("left"))
            {
                return Err(unsupported("ODT tab type"));
            }
            tabs.push(length(
                attr(tab, S, "position").ok_or_else(|| bad("ODT tab position"))?,
            )?);
        }
        tabs.sort_unstable();
        tabs.dedup();
        p.tabs = Some(tabs);
    }
    Ok(p)
}
fn apply_run(t: &mut TextStyle, p: &RunPatch) {
    t.odt_extra.extend(p.extra.clone());
    if let Some(v) = &p.font {
        t.font = v.clone()
    }
    if let Some(v) = p.size {
        t.size_half_points = v
    }
    if let Some(v) = p.bold {
        t.bold = v
    }
    if let Some(v) = p.italic {
        t.italic = v
    }
    if let Some(v) = p.underline {
        t.underline = v
    }
    if let Some(v) = p.strike {
        t.strike = v
    }
    if let Some(v) = p.color {
        t.color = Some(v)
    }
    if let Some(v) = p.highlight {
        t.highlight = Some(v)
    }
}
fn apply_para(t: &mut ParagraphStyle, p: &ParaPatch) {
    if let Some(v) = &p.tabs {
        t.tabs_twips = v.clone();
    }
    if p.line.is_some() {
        t.odt_extra.remove("fo:line-height");
    }
    t.odt_extra.extend(p.extra.clone());
    if let Some(v) = p.align {
        t.alignment = v
    }
    if let Some(v) = p.left {
        t.left_twips = v
    }
    if let Some(v) = p.right {
        t.right_twips = v
    }
    if let Some(v) = p.first {
        t.first_line_twips = v
    }
    if let Some(v) = p.before {
        t.before_twips = v
    }
    if let Some(v) = p.after {
        t.after_twips = v
    }
    if let Some(v) = p.line {
        (t.line_twips, t.line_multiple_240) = v
    }
}
fn read_parts(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, Error> {
    let mut z = ZipArchive::new(Cursor::new(bytes)).map_err(bad)?;
    if z.len() > 1024 {
        return Err(Error::Limit);
    }
    let mut total = 0u64;
    let mut out = BTreeMap::new();
    for i in 0..z.len() {
        let f = z.by_index(i).map_err(bad)?;
        if f.is_dir() {
            continue;
        }
        let name = f.name().to_owned();
        if name.starts_with('/')
            || name.contains('\\')
            || name.split('/').any(|x| x == ".." || x.is_empty())
            || out.contains_key(&name)
        {
            return Err(bad("invalid ODT package path"));
        }
        let remaining = (MAX_BYTES as u64).saturating_sub(total);
        let mut data = Vec::new();
        f.take(remaining.saturating_add(1))
            .read_to_end(&mut data)
            .map_err(bad)?;
        total = total.checked_add(data.len() as u64).ok_or(Error::Limit)?;
        if total > MAX_BYTES as u64 {
            return Err(Error::Limit);
        }
        out.insert(name, data);
    }
    if out.get("mimetype").map(Vec::as_slice) != Some(MIME.as_bytes()) {
        return Err(bad("not an ODT package"));
    }
    Ok(out)
}
struct OdtComment {
    author: String,
    text: String,
    date: Option<String>,
}
fn read_comment(node: roxmltree::Node<'_, '_>) -> Result<OdtComment, Error> {
    for attr in node.attributes() {
        if attr.namespace() != Some(O) || attr.name() != "name" {
            return Err(unsupported("ODT comment metadata"));
        }
    }
    let mut author = String::new();
    let mut date = None;
    let mut paragraphs = Vec::new();
    for child in node.children().filter(|n| n.is_element()) {
        if child.has_tag_name((DC, "creator")) {
            author = child.text().unwrap_or("").into();
        } else if child.has_tag_name((DC, "date")) {
            date = Some(child.text().unwrap_or("").into());
        } else if child.has_tag_name((T, "p")) {
            if child.attributes().len() != 0 {
                return Err(unsupported("formatted ODT comment"));
            }
            let mut text = String::new();
            for node in child.children() {
                if node.is_text() {
                    text.push_str(node.text().unwrap_or(""));
                } else if node.has_tag_name((T, "s")) {
                    let count = attr(node, T, "c")
                        .unwrap_or("1")
                        .parse::<usize>()
                        .map_err(bad)?;
                    if count > 1_000_000 {
                        return Err(Error::Limit);
                    }
                    text.push_str(&" ".repeat(count));
                } else if node.has_tag_name((T, "tab")) {
                    text.push('\t');
                } else if node.is_element() {
                    return Err(unsupported("formatted ODT comment"));
                }
            }
            paragraphs.push(text);
        } else {
            return Err(unsupported("ODT comment content"));
        }
    }
    Ok(OdtComment {
        author,
        text: paragraphs.join("\n"),
        date,
    })
}
fn standalone_xml(node: roxmltree::Node<'_, '_>) -> Result<String, Error> {
    let mut xml = node.document().input_text()[node.range()].to_owned();
    let bytes = xml.as_bytes();
    let mut end = None;
    let mut quote = None;
    for (i, &byte) in bytes.iter().enumerate() {
        match (quote, byte) {
            (Some(q), b) if b == q => quote = None,
            (None, b'\'' | b'"') => quote = Some(byte),
            (None, b'>') => {
                end = Some(i);
                break;
            }
            _ => {}
        }
    }
    let end = end.ok_or_else(|| bad("ODT source element"))?;
    // Namespace declarations are not exposed as ordinary attributes by roxmltree.
    // Tokenize only the start tag to distinguish xmlns:t from xmlns:text and
    // avoid matching declaration-like text inside attribute values.
    let mut declared = HashSet::new();
    let mut i = 1;
    while i < end && !bytes[i].is_ascii_whitespace() && bytes[i] != b'/' {
        i += 1;
    }
    while i < end {
        while i < end && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i == end || bytes[i] == b'/' {
            break;
        }
        let start = i;
        while i < end && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        let name = std::str::from_utf8(&bytes[start..i]).map_err(bad)?;
        while i < end && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i == end || bytes[i] != b'=' {
            return Err(bad("ODT source attribute"));
        }
        i += 1;
        while i < end && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i == end || !matches!(bytes[i], b'\'' | b'"') {
            return Err(bad("ODT source attribute quote"));
        }
        let q = bytes[i];
        i += 1;
        while i < end && bytes[i] != q {
            i += 1;
        }
        if i == end {
            return Err(bad("ODT source attribute quote"));
        }
        i += 1;
        if name == "xmlns" || name.starts_with("xmlns:") {
            declared.insert(name.to_owned());
        }
    }
    let mut insert = end;
    while insert > 0 && bytes[insert - 1].is_ascii_whitespace() {
        insert -= 1;
    }
    if insert > 0 && bytes[insert - 1] == b'/' {
        insert -= 1;
    }
    let mut declarations = String::new();
    // roxmltree's node namespaces are the complete in-scope set, with the
    // nearest declaration winning for re-bound prefixes.
    for ns in node.namespaces() {
        let name = match ns.name() {
            Some("xml") => continue,
            Some(prefix) => format!("xmlns:{prefix}"),
            None => "xmlns".to_owned(),
        };
        if !declared.contains(&name) {
            declarations.push_str(&format!(" {name}=\"{}\"", esc(ns.uri())));
        }
    }
    xml.insert_str(insert, &declarations);
    Ok(xml)
}

struct PendingToc {
    entries: Vec<(u64, String)>,
    cache: OdtTocCache,
    max_level: u8,
}
struct Reader<'a> {
    styles: Styles,
    parts: &'a BTreeMap<String, Vec<u8>>,
    state: State,
    next: u64,
    pending_fields: Vec<(usize, FieldKind)>,
    pending_comments: Vec<(usize, String, bool)>,
    pending_notes: Vec<(usize, Vec<Paragraph>, bool, Option<String>)>,
    inside_note: bool,
    comment_marks: Vec<(u64, usize, String, bool)>,
    comment_data: BTreeMap<String, OdtComment>,
    point_counter: u64,
    bookmarks: BTreeMap<String, u64>,
    pending_bookmarks: Vec<(usize, String, u8)>,
    bookmark_marks: Vec<(Position, String, u8)>,
    pending_tocs: Vec<PendingToc>,
    /// The list style of each list read (nested lists without a style of their own use their parent's).
    list_style_names: HashMap<u64, String>,
    source_automatic_styles: BTreeMap<String, (String, Vec<String>)>,
    /// Where sections begin in the body.
    sections: sections::Marks,
    /// The paragraph read next is a body paragraph, whose drawings `blocks` reads.
    body_paragraph: bool,
    /// The paragraph whose inline content is being read is a body paragraph.
    body_paragraph_inline: bool,
}
impl Reader<'_> {
    fn index_styles(&self, node: roxmltree::Node<'_, '_>) -> String {
        let mut pending = node
            .descendants()
            .filter(|n| n.is_element())
            .flat_map(|n| n.attributes())
            .filter(|a| a.name().ends_with("style-name"))
            .map(|a| a.value().to_owned())
            .collect::<Vec<_>>();
        let mut selected = std::collections::BTreeSet::new();
        while let Some(name) = pending.pop() {
            if !selected.insert(name.clone()) {
                continue;
            }
            if let Some((_, dependencies)) = self.source_automatic_styles.get(&name) {
                pending.extend(dependencies.iter().cloned());
            }
        }
        selected
            .into_iter()
            .filter_map(|name| {
                self.source_automatic_styles
                    .get(&name)
                    .map(|(xml, _)| xml.as_str())
            })
            .collect()
    }
    fn id(&mut self) -> u64 {
        let id = self.next;
        self.next += 1;
        id
    }
    fn inline(
        &mut self,
        n: roxmltree::Node<'_, '_>,
        run: &TextStyle,
        para: &ParagraphStyle,
        link: Option<String>,
        out: &mut Vec<Run>,
    ) -> Result<(), Error> {
        if n.is_text() {
            let text = n.text().unwrap_or("");
            if !text.is_empty() {
                out.push(Run {
                    text: text.into(),
                    style: run.clone(),
                    link,
                })
            }
            return Ok(());
        }
        if !n.is_element() {
            return Ok(());
        }
        if n.has_tag_name((T, "note")) {
            if self.inside_note {
                return Err(unsupported("nested ODT note"));
            }
            let endnote = match attr(n, T, "note-class") {
                None | Some("footnote") => false,
                Some("endnote") => true,
                _ => return Err(unsupported("ODT note class")),
            };
            for a in n.attributes() {
                if a.namespace() != Some(T) || !["id", "note-class"].contains(&a.name()) {
                    return Err(unsupported("ODT note metadata"));
                }
            }
            let citation =
                if let Some(c) = n.children().find(|c| c.has_tag_name((T, "note-citation"))) {
                    if c.attributes().len() != 0 || c.children().any(|n| n.is_element()) {
                        return Err(unsupported("ODT note citation metadata"));
                    }
                    Some(c.text().unwrap_or("").to_owned())
                } else {
                    None
                };
            let body = n
                .children()
                .find(|c| c.has_tag_name((T, "note-body")))
                .ok_or_else(|| bad("missing ODT note body"))?;
            if n.children()
                .filter(|c| c.is_element())
                .any(|c| !c.has_tag_name((T, "note-citation")) && !c.has_tag_name((T, "note-body")))
            {
                return Err(unsupported("ODT note content"));
            }
            let fields = std::mem::take(&mut self.pending_fields);
            let comments = std::mem::take(&mut self.pending_comments);
            let notes = std::mem::take(&mut self.pending_notes);
            let bookmarks = std::mem::take(&mut self.pending_bookmarks);
            let old_marks = self.comment_marks.len();
            let old_fields = self.state.fields.len();
            let old_notes = self.state.footnotes.len();
            self.inside_note = true;
            let mut paragraphs = Vec::new();
            for paragraph in body.children().filter(|c| c.is_element()) {
                if !paragraph.has_tag_name((T, "p")) {
                    return Err(unsupported("ODT note body"));
                }
                paragraphs.push(self.para(paragraph, None)?);
            }
            self.inside_note = false;
            if paragraphs.is_empty()
                || !self.pending_fields.is_empty()
                || !self.pending_comments.is_empty()
                || !self.pending_notes.is_empty()
                || self.comment_marks.len() != old_marks
                || self.state.fields.len() != old_fields
                || self.state.footnotes.len() != old_notes
            {
                return Err(unsupported("ODT note body metadata"));
            }
            self.pending_fields = fields;
            self.pending_comments = comments;
            self.pending_notes = notes;
            self.pending_bookmarks = bookmarks;
            self.pending_notes.push((
                out.iter().map(|r| r.text.len()).sum(),
                paragraphs,
                endnote,
                citation,
            ));
            return Ok(());
        }
        if n.has_tag_name((O, "annotation")) {
            let offset = out.iter().map(|r| r.text.len()).sum();
            let named = attr(n, O, "name");
            let name = if let Some(name) = named {
                name.to_owned()
            } else {
                self.point_counter += 1;
                format!("__DOC42_POINT_{}", self.point_counter)
            };
            let item = read_comment(n)?;
            if self.comment_data.insert(name.clone(), item).is_some() {
                return Err(bad("duplicate ODT comment name"));
            }
            self.pending_comments.push((offset, name.clone(), true));
            if named.is_none() {
                self.pending_comments.push((offset, name, false));
            }
            return Ok(());
        }
        if n.has_tag_name((O, "annotation-end")) {
            let name = attr(n, O, "name").ok_or_else(|| bad("missing ODT comment name"))?;
            if n.attributes().len() != 1 || n.children().any(|c| c.is_element()) {
                return Err(unsupported("ODT comment end"));
            }
            self.pending_comments.push((
                out.iter().map(|r| r.text.len()).sum(),
                name.to_owned(),
                false,
            ));
            return Ok(());
        }
        match n.tag_name().name() {
            "bookmark" | "bookmark-start" | "bookmark-end"
                if n.tag_name().namespace() == Some(T) =>
            {
                if attr(n, T, "name").is_none()
                    || n.attributes().len() != 1
                    || n.children().any(|c| c.is_element())
                {
                    return Err(unsupported("ODT bookmark metadata"));
                }
                if self.inside_note {
                    return Err(unsupported("ODT note bookmark"));
                }
                let name = attr(n, T, "name").unwrap().to_owned();
                let kind = match n.tag_name().name() {
                    "bookmark" => 0,
                    "bookmark-start" => 1,
                    _ => 2,
                };
                self.pending_bookmarks
                    .push((out.iter().map(|r| r.text.len()).sum(), name, kind));
                Ok(())
            }
            "span" => {
                let mut t = run.clone();
                let mut p = para.clone();
                self.styles
                    .apply("text", attr(n, T, "style-name"), &mut t, &mut p)?;
                t.source_style = self.styles.named_source("text", attr(n, T, "style-name"));
                for c in n.children() {
                    self.inline(c, &t, &p, link.clone(), out)?
                }
                Ok(())
            }
            "a" => {
                if n.attributes().any(|a| !match (a.namespace(), a.name()) {
                    (Some(XL), "href") => true,
                    (Some(XL), "type") => a.value() == "simple",
                    (Some(XL), "show") => a.value() == "replace",
                    (Some(XL), "actuate") => a.value() == "onRequest",
                    (Some(T), "style-name") => true,
                    _ => false,
                }) {
                    return Err(unsupported("ODT hyperlink metadata"));
                }
                let target = attr(n, XL, "href")
                    .ok_or_else(|| bad("ODT link"))?
                    .to_owned();
                let mut t = run.clone();
                let mut p = para.clone();
                self.styles
                    .apply("text", attr(n, T, "style-name"), &mut t, &mut p)?;
                if let Some(name) = self.styles.named_source("text", attr(n, T, "style-name")) {
                    t.source_style = Some(name);
                }
                for c in n.children() {
                    self.inline(c, &t, &p, Some(target.clone()), out)?
                }
                Ok(())
            }
            "s" => {
                let count = attr(n, T, "c")
                    .unwrap_or("1")
                    .parse::<usize>()
                    .map_err(bad)?;
                if count > 1_000_000 {
                    return Err(Error::Limit);
                }
                out.push(Run {
                    text: " ".repeat(count),
                    style: run.clone(),
                    link,
                });
                Ok(())
            }
            "tab" => {
                out.push(Run {
                    text: "\t".into(),
                    style: run.clone(),
                    link,
                });
                Ok(())
            }
            "page-number" | "page-count" if n.tag_name().namespace() == Some(T) => {
                if n.tag_name().name() == "page-number"
                    && !matches!(attr(n, T, "select-page"), None | Some("current"))
                {
                    return Err(unsupported("ODT page field selection"));
                }
                let offset = out.iter().map(|r| r.text.len()).sum();
                let count = n.tag_name().name() == "page-count";
                // A number format of the field's own (`style:num-format`); settled after reading (see
                // `extras::settle_page_fields`).
                let format = match attr(n, S, "num-format") {
                    Some("1") => Some(PageNumberFormat::Decimal),
                    Some("i") => Some(PageNumberFormat::LowerRoman),
                    Some("I") => Some(PageNumberFormat::UpperRoman),
                    Some("a") => Some(PageNumberFormat::LowerLetter),
                    Some("A") => Some(PageNumberFormat::UpperLetter),
                    _ => None,
                };
                let kind = match format {
                    Some(f) => FieldKind::Custom(extras::page_instruction(count, Some(f))),
                    None if count => FieldKind::PageCount,
                    None => FieldKind::PageNumber,
                };
                self.pending_fields.push((offset, kind));
                Ok(())
            }
            "frame" | "rect" | "ellipse" | "line" | "custom-shape"
                if n.tag_name().namespace() == Some(D)
                    && (attr(n, T, "anchor-type") != Some("as-char") || !self.body_paragraph_inline) =>
            {
                // Read by `blocks` as a floating picture or a shape of the paragraph (by `para` outside the body,
                // where drawings set as characters are kept too).
                Ok(())
            }
            "date" | "time" | "title" | "subject" | "initial-creator" | "author-name" | "file-name"
                if n.tag_name().namespace() == Some(T) =>
            {
                let offset = out.iter().map(|r| r.text.len()).sum();
                let kind = match n.tag_name().name() {
                    "date" => FieldKind::Date,
                    "time" => FieldKind::Custom("TIME".into()),
                    "title" => FieldKind::Custom("TITLE".into()),
                    "subject" => FieldKind::Custom("SUBJECT".into()),
                    "file-name" => FieldKind::Custom("FILENAME".into()),
                    _ => FieldKind::Custom("AUTHOR".into()),
                };
                self.pending_fields.push((offset, kind));
                Ok(())
            }
            "line-break" => Err(unsupported("ODT line break inside paragraph")),
            name => Err(unsupported(format!("ODT inline element {name}"))),
        }
    }
    fn para(
        &mut self,
        n: roxmltree::Node<'_, '_>,
        list: Option<ListMarker>,
    ) -> Result<Paragraph, Error> {
        // Drawings of body paragraphs are read by `blocks`; those of cells, headers, footers, notes and text
        // boxes here.
        let body = std::mem::take(&mut self.body_paragraph);
        let mut run = TextStyle::default();
        let mut para = ParagraphStyle::default();
        self.styles.defaults(&mut run, &mut para);
        let name = attr(n, T, "style-name");
        self.styles.apply("paragraph", name, &mut run, &mut para)?;
        para.source_style = self.styles.named_source("paragraph", name);
        if n.tag_name().name() == "h" {
            let l = attr(n, T, "outline-level")
                .unwrap_or("1")
                .parse::<u8>()
                .map_err(bad)?;
            para.outline_level = Some(l.saturating_sub(1));
        }
        para.list = list;
        let mut runs = Vec::new();
        let outer = std::mem::replace(&mut self.body_paragraph_inline, body);
        for c in n.children() {
            self.inline(c, &run, &para, None, &mut runs)?
        }
        self.body_paragraph_inline = outer;
        let id = self.id();
        for (offset, name, kind) in std::mem::take(&mut self.pending_bookmarks) {
            if kind != 2 && self.bookmarks.insert(name.clone(), id).is_some() {
                return Err(bad("duplicate ODT bookmark"));
            }
            self.bookmark_marks.push((
                Position {
                    paragraph: id,
                    offset,
                },
                name,
                kind,
            ));
        }
        for (offset, paragraphs, endnote, citation) in std::mem::take(&mut self.pending_notes) {
            let note_id = self.id();
            self.state.footnotes.push(Footnote {
                id: note_id,
                at: Position {
                    paragraph: id,
                    offset,
                },
                paragraphs,
                endnote,
                citation,
            });
        }
        for (offset, name, start) in std::mem::take(&mut self.pending_comments) {
            self.comment_marks.push((id, offset, name, start));
        }
        for (offset, kind) in std::mem::take(&mut self.pending_fields) {
            let field_id = self.id();
            self.state.fields.push(Field {
                id: field_id,
                at: Position {
                    paragraph: id,
                    offset,
                },
                kind,
            });
        }
        if !body {
            // Drawings set in the line as characters (`as-char`) outside the body are kept at the paragraph's start.
            let drawings: Vec<_> = n.children().filter(|c| is_drawing(*c)).collect();
            self.anchored_drawings(&drawings, id)?;
        }
        Ok(Paragraph {
            id,
            style: para,
            runs,
        })
    }
    fn blocks(
        &mut self,
        parent: roxmltree::Node<'_, '_>,
        level: u8,
        active: Option<(u64, bool)>,
    ) -> Result<(), Error> {
        for n in parent.children().filter(|n| n.is_element()) {
            match n.tag_name().name() {
                "p" | "h" | "table" if !self.inside_note => {
                    let style = if n.tag_name().name() == "table" { attr(n, TB, "style-name") } else { attr(n, T, "style-name") };
                    self.sections.block(style, self.state.blocks.len());
                }
                _ => {}
            }
            match n.tag_name().name() {
                "section" if n.tag_name().namespace() == Some(T) && !self.inside_note => {
                    self.sections.section(n, self.state.blocks.len());
                    self.blocks(n, level, active)?;
                    self.sections.marks.push((self.state.blocks.len(), sections::Mark::Resume));
                }
                "p" | "h" => {
                    // Frames and shapes anchored to the paragraph (not set in its line as characters).
                    let anchored: Vec<_> = n.children().filter(|c| is_drawing(*c) && attr(*c, T, "anchor-type") != Some("as-char")).collect();
                    let text = n.children().any(|c| {
                        (c.is_text() && !c.text().unwrap_or("").trim().is_empty()) || (c.is_element() && !is_drawing(c))
                    });
                    let only_frame = anchored.len() == 1 && !text && anchored[0].has_tag_name((D, "frame")) && !self.floating(anchored[0]) && !is_text_box(anchored[0]);
                    if only_frame {
                        let image = self.image(anchored[0])?;
                        self.state.blocks.push(Block::Image(image));
                    } else if !anchored.is_empty() {
                        let mut shapes = Vec::new();
                        for d in &anchored {
                            if d.has_tag_name((D, "frame")) && !is_text_box(*d) {
                                let image = self.image(*d)?;
                                let (anchor, crop) = self.placement(*d, &image)?;
                                self.state.layout.floats.insert(image.id, anchor);
                                if !crop.is_empty() {
                                    self.state.layout.crops.insert(image.id, crop);
                                }
                                self.state.blocks.push(Block::Image(image));
                            } else {
                                shapes.push(self.shape(*d)?);
                            }
                        }
                        let list = active.map(|(id, numbered)| ListMarker { id, numbered, level });
                        self.body_paragraph = true;
                        let p = if text || !shapes.is_empty() { Some(self.para(n, list)?) } else { None };
                        self.body_paragraph = false;
                        if let Some(p) = p {
                            for mut shape in shapes {
                                shape.anchor = p.id;
                                self.state.layout.shapes.push(shape);
                            }
                            self.state.blocks.push(Block::Paragraph(p));
                        }
                    } else {
                        let list = active.map(|(id, numbered)| ListMarker {
                            id,
                            numbered,
                            level,
                        });
                        self.body_paragraph = true;
                        let p = self.para(n, list)?;
                        self.state.blocks.push(Block::Paragraph(p));
                    }
                }
                "list" => {
                    let name = attr(n, T, "style-name").unwrap_or("");
                    let actual_level = if active.is_some() {
                        level.checked_add(1).ok_or(Error::Limit)?
                    } else {
                        level
                    };
                    let numbered = self
                        .styles
                        .list_types
                        .get(&(name.into(), actual_level + 1))
                        .copied()
                        .or(active.map(|v| v.1))
                        .unwrap_or(false);
                    let id = self.id();
                    // Nested lists continue the numbering of their style; a top-level list starts again unless it
                    // continues the one before it.
                    let style_name = if name.is_empty() { active.and_then(|(parent, _)| self.list_style_names.get(&parent).cloned()) } else { Some(name.to_owned()) };
                    if let Some(style_name) = style_name {
                        if let Some(levels) = self.styles.list_levels.get(&style_name) {
                            let continues = matches!(attr(n, T, "continue-numbering"), Some("true")) || attr(n, T, "continue-list").is_some();
                            self.state.layout.list_styles.insert(
                                id,
                                ListStyle { name: Some(style_name.clone()), levels: levels.clone(), restart: active.is_none() && !continues },
                            );
                        }
                        self.list_style_names.insert(id, style_name);
                    }
                    for item in n.children().filter(|n| n.is_element()) {
                        if !item.has_tag_name((T, "list-item")) {
                            return Err(unsupported("ODT list item"));
                        }
                        self.blocks(item, actual_level, Some((id, numbered)))?;
                    }
                }
                "table-of-content" if n.tag_name().namespace() == Some(T) => {
                    let source = n
                        .children()
                        .find(|c| c.has_tag_name((T, "table-of-content-source")))
                        .ok_or_else(|| bad("ODT index source"))?;
                    if n.attributes().any(|a| {
                        a.namespace() != Some(T)
                            || !match a.name() {
                                "name" | "style-name" => true,
                                "protected" => matches!(a.value(), "true" | "false"),
                                _ => false,
                            }
                    }) || source.attributes().any(|a| {
                        a.namespace() != Some(T)
                            || !match a.name() {
                                "outline-level" => {
                                    a.value().parse::<u8>().is_ok_and(|n| (1..=10).contains(&n))
                                }
                                "index-scope" => a.value() == "document",
                                "use-outline-level" => a.value() == "true",
                                "use-index-marks" | "use-index-source-styles" => {
                                    a.value() == "false"
                                }
                                _ => false,
                            }
                    }) {
                        return Err(unsupported("ODT index options"));
                    }
                    let max_level = attr(source, T, "outline-level")
                        .unwrap_or("10")
                        .parse::<u8>()
                        .map_err(bad)?
                        - 1;
                    if source.children().filter(|c| c.is_element()).any(|c| {
                        !c.has_tag_name((T, "table-of-content-entry-template"))
                            && !c.has_tag_name((T, "index-title-template"))
                    }) {
                        return Err(unsupported("ODT index source options"));
                    }
                    let body = n
                        .children()
                        .find(|c| c.has_tag_name((T, "index-body")))
                        .ok_or_else(|| bad("ODT index body"))?;
                    let has_pages = source
                        .descendants()
                        .any(|c| c.has_tag_name((T, "index-entry-page-number")))
                        && (body.descendants().any(|c| c.has_tag_name((T, "tab")))
                            || body
                                .children()
                                .filter(|n| n.has_tag_name((T, "p")))
                                .any(|p| {
                                    p.descendants().filter(|n| n.has_tag_name((T, "a"))).count() > 1
                                }));
                    let mut cache = OdtTocCache {
                        title_xml: None,
                        title_paragraphs: Vec::new(),
                        index_xml: standalone_xml(n)?,
                        source_xml: standalone_xml(source)?,
                        automatic_styles: self.index_styles(n),
                        has_pages,
                        needs_refresh: false,
                    };
                    if n.children().filter(|c| c.is_element()).any(|c| {
                        !c.has_tag_name((T, "index-body"))
                            && !c.has_tag_name((T, "table-of-content-source"))
                    }) {
                        return Err(unsupported("ODT index content"));
                    }
                    let mut entries = Vec::new();
                    for item in body.children().filter(|c| c.is_element()) {
                        if item.has_tag_name((T, "index-title")) {
                            if cache.title_xml.is_some() || !entries.is_empty() {
                                return Err(unsupported("ODT index title position"));
                            }
                            cache.title_xml = Some(standalone_xml(item)?);
                            for title in item.children().filter(|c| c.is_element()) {
                                if !title.has_tag_name((T, "p")) {
                                    return Err(unsupported("ODT index title content"));
                                }
                                let marks = (
                                    self.comment_marks.len(),
                                    self.bookmark_marks.len(),
                                    self.state.footnotes.len(),
                                    self.state.fields.len(),
                                );
                                let p = self.para(title, None)?;
                                if marks
                                    != (
                                        self.comment_marks.len(),
                                        self.bookmark_marks.len(),
                                        self.state.footnotes.len(),
                                        self.state.fields.len(),
                                    )
                                {
                                    return Err(unsupported("annotations in ODT index title"));
                                }
                                cache.title_paragraphs.push(p.id);
                                self.state.blocks.push(Block::Paragraph(p));
                            }
                            if cache.title_paragraphs.is_empty() {
                                return Err(unsupported("empty ODT index title"));
                            }
                            continue;
                        }
                        if !item.has_tag_name((T, "p")) {
                            return Err(unsupported("ODT index entry"));
                        }
                        let p = self.para(item, None)?;
                        let target = p
                            .runs
                            .iter()
                            .filter_map(|r| r.link.as_deref())
                            .next()
                            .and_then(|v| v.strip_prefix('#'))
                            .ok_or_else(|| unsupported("ODT unlinked index entry"))?
                            .to_owned();
                        if p.runs
                            .iter()
                            .filter_map(|r| r.link.as_deref())
                            .any(|link| link != format!("#{target}"))
                        {
                            return Err(unsupported("ODT index entry with multiple targets"));
                        }
                        entries.push((p.id, target));
                        self.state.blocks.push(Block::Paragraph(p));
                    }
                    if entries.is_empty() {
                        return Err(unsupported("empty ODT index"));
                    }
                    self.pending_tocs.push(PendingToc {
                        entries,
                        cache,
                        max_level,
                    });
                }
                "sequence-decls" if n.tag_name().namespace() == Some(T) => {}
                "table" if n.tag_name().namespace() == Some(TB) => {
                    let table = self.table(n)?;
                    self.state.blocks.push(Block::Table(table));
                }
                _ => {
                    return Err(unsupported(format!(
                        "ODT content element {}",
                        n.tag_name().name()
                    )))
                }
            }
        }
        Ok(())
    }
    fn image(&mut self, frame: roxmltree::Node<'_, '_>) -> Result<Image, Error> {
        let image = frame
            .children()
            .find(|c| c.has_tag_name((D, "image")))
            .ok_or_else(|| unsupported("ODT frame"))?;
        let href = attr(image, XL, "href")
            .ok_or_else(|| bad("ODT image href"))?
            .trim_start_matches("./");
        if href.starts_with('/') || href.contains(':') || href.split('/').any(|x| x == "..") {
            return Err(unsupported("external ODT image"));
        }
        let data = self
            .parts
            .get(href)
            .ok_or_else(|| bad("missing ODT image"))?
            .clone();
        let mime = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if data.starts_with(&[0xff, 0xd8, 0xff]) {
            "image/jpeg"
        } else {
            return Err(unsupported("ODT image format"));
        };
        let width = nonnegative(attr(frame, SVG, "width").ok_or_else(|| bad("ODT image width"))?)?;
        let height =
            nonnegative(attr(frame, SVG, "height").ok_or_else(|| bad("ODT image height"))?)?;
        let alt = frame
            .children()
            .find(|n| n.has_tag_name((SVG, "desc")))
            .and_then(|n| n.text())
            .unwrap_or("")
            .to_owned();
        Ok(Image {
            id: self.id(),
            mime: mime.into(),
            data,
            width_twips: width,
            height_twips: height,
            alt,
        })
    }
    /// Whether a frame alone in its paragraph is placed at a position (has svg:x or svg:y, or text wraps around it)
    /// rather than standing in the flow as a picture of its own.
    fn floating(&self, frame: roxmltree::Node<'_, '_>) -> bool {
        attr(frame, SVG, "x").is_some()
            || attr(frame, SVG, "y").is_some()
            || attr(frame, D, "style-name").and_then(|n| self.styles.graphics.get(n)).is_some_and(|g| g.wrap.is_some_and(|w| w != super::extras::Wrap::TopBottom))
    }
    /// The anchor and crop of a floating frame.
    fn placement(&self, frame: roxmltree::Node<'_, '_>, image: &Image) -> Result<(super::Anchor, super::Crop), Error> {
        let graphic = attr(frame, D, "style-name").and_then(|n| self.styles.graphics.get(n)).cloned().unwrap_or_default();
        let anchor = super::Anchor {
            x_twips: attr(frame, SVG, "x").map(length).transpose()?.unwrap_or(0),
            y_twips: attr(frame, SVG, "y").map(length).transpose()?.unwrap_or(0),
            x_from: graphic.x_from,
            y_from: if attr(frame, T, "anchor-type") == Some("page") { super::AnchorFrom::Page } else { graphic.y_from },
            wrap: graphic.wrap.unwrap_or_default(),
        };
        let mut crop = super::Crop::default();
        if let Some(clip) = &graphic.clip {
            // fo:clip cuts lengths of the picture at its own size (96 pixels per inch when it gives none).
            if let Ok((w, h)) = image::ImageReader::new(std::io::Cursor::new(&image.data)).with_guessed_format().map_err(bad).and_then(|r| r.into_dimensions().map_err(bad)) {
                let natural = [w as f64 * 15.0, h as f64 * 15.0];
                let fraction = |v: i32, side: usize| ((f64::from(v) / natural[side]).clamp(0.0, 0.99) * 100_000.0).round() as i32;
                crop = super::Crop { top: fraction(clip[0], 1), right: fraction(clip[1], 0), bottom: fraction(clip[2], 1), left: fraction(clip[3], 0) };
            }
        }
        Ok((anchor, crop))
    }
    /// Pictures and shapes anchored to paragraph `id` of a table cell, header, footer, note or text box.
    fn anchored_drawings(&mut self, drawings: &[roxmltree::Node<'_, '_>], id: u64) -> Result<(), Error> {
        for d in drawings {
            if d.has_tag_name((D, "frame")) && !is_text_box(*d) {
                let image = self.image(*d)?;
                let (mut position, crop) = self.placement(*d, &image)?;
                if attr(*d, T, "anchor-type") == Some("as-char") {
                    position = super::Anchor { wrap: super::extras::Wrap::TopBottom, ..Default::default() };
                }
                self.state.layout.anchored_pictures.push(super::AnchoredPicture { anchor: id, image, position, crop });
            } else {
                let mut shape = self.shape(*d)?;
                if attr(*d, T, "anchor-type") == Some("as-char") {
                    shape.position = super::Anchor { wrap: super::extras::Wrap::TopBottom, ..Default::default() };
                }
                shape.anchor = id;
                self.state.layout.shapes.push(shape);
            }
        }
        Ok(())
    }
    /// A drawn shape: draw:rect, draw:ellipse, draw:line, draw:custom-shape (as its bounding rectangle) or a frame
    /// with a text box (its paragraphs). A text box may hold drawings of its own: in its paragraphs, or directly in
    /// `draw:text-box` (anchored to the frame, `text:anchor-type="frame"`), which are anchored to its first paragraph.
    fn shape(&mut self, n: roxmltree::Node<'_, '_>) -> Result<super::Shape, Error> {
        use super::extras::ShapeKind;
        let graphic = attr(n, D, "style-name").and_then(|name| self.styles.graphics.get(name)).cloned().unwrap_or_default();
        let len = |name: &str| attr(n, SVG, name).map(length).transpose();
        let mut kind = match n.tag_name().name() {
            "ellipse" => ShapeKind::Ellipse,
            "line" => ShapeKind::Line,
            "frame" => ShapeKind::TextBox,
            _ => ShapeKind::Rectangle,
        };
        let (mut x, mut y) = (len("x")?.unwrap_or(0), len("y")?.unwrap_or(0));
        let (mut w, mut h) = (len("width")?.unwrap_or(0), len("height")?.unwrap_or(0));
        let mut flip = false;
        // A DOC42 line starts at its left end (the top end of a vertical line); the ODF line at (x1, y1).
        let mut reversed = false;
        if kind == ShapeKind::Line {
            let (x1, y1, x2, y2) = (len("x1")?.unwrap_or(0), len("y1")?.unwrap_or(0), len("x2")?.unwrap_or(0), len("y2")?.unwrap_or(0));
            (x, y, w, h) = (x1.min(x2), y1.min(y2), (x2 - x1).abs(), (y2 - y1).abs());
            flip = (x2 - x1).signum() * (y2 - y1).signum() < 0;
            reversed = x1 > x2 || x1 == x2 && y1 > y2;
        }
        let mut warp = None;
        if n.tag_name().name() == "custom-shape" {
            let geometry = n.children().find(|c| c.has_tag_name((D, "enhanced-geometry"))).and_then(|g| attr(g, D, "type"));
            // Fontwork: the shape's text bent along a path (WordArt).
            warp = geometry.and_then(super::extras::TextWarp::from_odf);
            if geometry == Some("ellipse") {
                kind = ShapeKind::Ellipse;
            } else if let Some(preset) = geometry.and_then(ShapeKind::from_odf_type) {
                kind = preset;
            }
        }
        let mut paragraphs = Vec::new();
        if let Some(text_box) = n.children().find(|c| c.has_tag_name((D, "text-box"))) {
            let mut loose = Vec::new();
            for p in text_box.children().filter(|c| c.is_element()) {
                if is_drawing(p) {
                    loose.push(p);
                    continue;
                }
                if !(p.has_tag_name((T, "p")) || p.has_tag_name((T, "h"))) {
                    return Err(unsupported("ODT text box content"));
                }
                paragraphs.push(self.para(p, None)?);
            }
            if !loose.is_empty() {
                if paragraphs.is_empty() {
                    let mut run = TextStyle::default();
                    let mut style = ParagraphStyle::default();
                    self.styles.defaults(&mut run, &mut style);
                    paragraphs.push(Paragraph { id: self.id(), style, runs: vec![Run { text: String::new(), style: run, link: None }] });
                }
                let first = paragraphs[0].id;
                self.anchored_drawings(&loose, first)?;
            }
        } else {
            // Text typed into a shape.
            for p in n.children().filter(|c| c.has_tag_name((T, "p"))) {
                paragraphs.push(self.para(p, None)?);
            }
            if !paragraphs.is_empty() && kind == ShapeKind::Rectangle || warp.is_some() {
                kind = ShapeKind::TextBox;
            }
        }
        let to_twips = |v: i32| u32::try_from(v.max(0)).unwrap_or(0);
        let defs = &self.styles.drawing;
        let gradient = graphic
            .gradient
            .as_deref()
            .filter(|_| graphic.gradient_fill && !graphic.fill_none && kind != ShapeKind::Line)
            .and_then(|name| defs.gradient(name));
        // Drawn shapes are filled by default (LibreOffice's default blue); frames (text boxes) are not.
        let default_fill = if matches!(kind, ShapeKind::Line) || n.tag_name().name() == "frame" { None } else { Some(0x729fcf) };
        // Hatches and small two-colour bitmaps as patterns: a hatch's lines on the fill colour (white when the hatch
        // is drawn without it), a bitmap's darker cells on its lighter ones.
        let patterned = !graphic.fill_none && kind != ShapeKind::Line;
        let pattern = if patterned && graphic.hatch_fill {
            graphic.hatch.as_deref().and_then(|name| defs.hatch(name)).map(|(style, colour, distance, rotation)| {
                let back = if graphic.hatch_solid { graphic.fill.or(default_fill).unwrap_or(0xFF_FFFF) } else { 0xFF_FFFF };
                super::fill::pattern(super::fill::hatch(&style, rotation, distance), colour, back)
            })
        } else if patterned && graphic.bitmap_fill {
            graphic
                .bitmap
                .as_deref()
                .and_then(|name| defs.fill_image(name))
                .and_then(|href| self.parts.get(href.trim_start_matches("./")))
                .and_then(|data| super::fill::from_picture(data))
                .map(|(cells, fore, back)| super::fill::pattern(cells, fore, back))
        } else {
            None
        };
        let fill = if graphic.fill_none {
            None
        } else {
            gradient.map(|(from, _)| from).or(pattern.map(|p| p.average())).or(graphic.fill).or(default_fill)
        };
        let stroke = if graphic.stroke_none { None } else { Some(graphic.stroke.unwrap_or(0x3465a4)) };
        let dash = match graphic.dash.as_deref() {
            Some(name) if graphic.dashed && stroke.is_some() => defs.dash(name, graphic.stroke_width.unwrap_or(0)),
            _ => super::extras::LineDash::Solid,
        };
        let marker = |name: &Option<String>| match name {
            Some(name) if kind == ShapeKind::Line => defs.marker(name),
            _ => super::extras::Arrowhead::None,
        };
        let (mut head, mut tail) = (marker(&graphic.marker_start), marker(&graphic.marker_end));
        // An arrowhead's size relative to the line's width: about two widths small, three medium, five large.
        let line_points = (f64::from(graphic.stroke_width.unwrap_or(0)) / 20.0).max(0.25);
        let size = |width: Option<i32>| {
            width.map_or(super::ArrowSize::Medium, |w| {
                let ratio = f64::from(w) / 20.0 / line_points.max(1.5);
                if ratio < 2.5 {
                    super::ArrowSize::Small
                } else if ratio < 4.0 {
                    super::ArrowSize::Medium
                } else {
                    super::ArrowSize::Large
                }
            })
        };
        let (mut head_size, mut tail_size) = (size(graphic.marker_start_width), size(graphic.marker_end_width));
        if reversed {
            std::mem::swap(&mut head, &mut tail);
            std::mem::swap(&mut head_size, &mut tail_size);
        }
        // Fontwork's fill and outline are its glyphs' (the text's colour), not a box's.
        let (fill, stroke, pattern, gradient) = if warp.is_some() { (None, None, None, None) } else { (fill, stroke, pattern, gradient) };
        Ok(super::Shape {
            id: self.id(),
            anchor: 0,
            kind,
            position: super::Anchor {
                x_twips: x,
                y_twips: y,
                x_from: graphic.x_from,
                y_from: if attr(n, T, "anchor-type") == Some("page") { super::AnchorFrom::Page } else { graphic.y_from },
                wrap: graphic.wrap.unwrap_or(super::extras::Wrap::InFront),
            },
            width_twips: to_twips(w),
            height_twips: to_twips(h),
            fill,
            stroke,
            stroke_twips: graphic.stroke_width.unwrap_or(0).max(0) as u32,
            flip,
            paragraphs,
            gradient: gradient.map(|(_, g)| g),
            dash,
            head,
            tail,
            head_width: head_size,
            head_length: head_size,
            tail_width: tail_size,
            tail_length: tail_size,
            pattern,
            warp,
        })
    }
    fn table(&mut self, n: roxmltree::Node<'_, '_>) -> Result<Table, Error> {
        let mut widths = Vec::new();
        for column in n
            .children()
            .filter(|c| c.has_tag_name((TB, "table-column")))
        {
            let count = attr(column, TB, "number-columns-repeated")
                .unwrap_or("1")
                .parse::<usize>()
                .map_err(bad)?;
            if count == 0 || count > 256 || widths.len() + count > 256 {
                return Err(Error::Limit);
            }
            let width = if let Some(name) = attr(column, TB, "style-name") {
                if self.styles.unsupported_column_styles.contains(name) {
                    return Err(unsupported("ODT table column style"));
                }
                *self
                    .styles
                    .column_widths
                    .get(name)
                    .ok_or_else(|| unsupported("unknown ODT table column style"))?
            } else {
                1440
            };
            widths.extend(std::iter::repeat_n(width, count));
        }
        let mut rows = Vec::new();
        let mut pending: Vec<u16> = Vec::new();
        // Rows of table:table-header-rows come first and repeat on every page.
        let mut header_rows = 0u16;
        let mut row_nodes = Vec::new();
        for c in n.children().filter(|c| c.is_element()) {
            if c.has_tag_name((TB, "table-header-rows")) {
                if !row_nodes.is_empty() {
                    return Err(unsupported("ODT table header rows after body rows"));
                }
                for r in c.children().filter(|r| r.has_tag_name((TB, "table-row"))) {
                    row_nodes.push(r);
                    header_rows = header_rows.saturating_add(1);
                }
            } else if c.has_tag_name((TB, "table-row")) {
                row_nodes.push(c);
            }
        }
        for r in row_nodes {
            let repeat = attr(r, TB, "number-rows-repeated")
                .unwrap_or("1")
                .parse::<usize>()
                .map_err(bad)?;
            if repeat != 1 {
                return Err(unsupported("repeated ODT table rows"));
            }
            let mut cells = Vec::new();
            let mut covered = 0u16;
            for c in r.children().filter(|c| c.is_element()) {
                if c.has_tag_name((TB, "covered-table-cell")) {
                    if c.attributes().len() != 0
                        || c.children().any(|n| {
                            n.is_element() || n.text().is_some_and(|t| !t.trim().is_empty())
                        })
                    {
                        return Err(unsupported("ODT covered table cell content"));
                    }
                    if covered > 0 {
                        covered -= 1;
                    } else if pending.get(cells.len()).copied().unwrap_or(0) > 0 {
                        pending[cells.len()] -= 1;
                    } else {
                        return Err(unsupported("unexpected ODT covered cell"));
                    }
                    let id = self.id();
                    cells.push(Cell {
                        paragraphs: vec![Paragraph {
                            id,
                            style: ParagraphStyle::default(),
                            runs: vec![Run {
                                text: String::new(),
                                style: TextStyle::default(),
                                link: None,
                            }],
                        }],
                        row_span: 1,
                        col_span: 1,
                        border: None,
                        fill: None,
                    });
                    continue;
                }
                if covered != 0
                    || pending.get(cells.len()).copied().unwrap_or(0) > 0
                    || !c.has_tag_name((TB, "table-cell"))
                {
                    return Err(unsupported("ODT covered table cell"));
                }
                let row_span = attr(c, TB, "number-rows-spanned")
                    .unwrap_or("1")
                    .parse::<u16>()
                    .map_err(bad)?;
                if row_span == 0 || row_span > 256 {
                    return Err(bad("ODT table row span"));
                }
                let span = attr(c, TB, "number-columns-spanned")
                    .unwrap_or("1")
                    .parse::<u16>()
                    .map_err(bad)?;
                if span == 0 || span > 256 {
                    return Err(bad("ODT table span"));
                }
                covered = span - 1;
                let start = cells.len();
                let end = start.checked_add(span as usize).ok_or(Error::Limit)?;
                if end > 256 {
                    return Err(Error::Limit);
                }
                if pending.len() < end {
                    pending.resize(end, 0);
                }
                if pending[start..end].iter().any(|n| *n != 0) {
                    return Err(bad("overlapping ODT table spans"));
                }
                for entry in &mut pending[start..end] {
                    *entry = row_span - 1;
                }
                let repeats = attr(c, TB, "number-columns-repeated")
                    .unwrap_or("1")
                    .parse::<usize>()
                    .map_err(bad)?;
                if repeats != 1 {
                    return Err(unsupported("repeated ODT table cells"));
                }
                let fill = if let Some(name) = attr(c, TB, "style-name") {
                    if self.styles.unsupported_cell_styles.contains(name) {
                        return Err(unsupported("ODT table cell style"));
                    }
                    *self
                        .styles
                        .cell_fills
                        .get(name)
                        .ok_or_else(|| unsupported("unknown ODT table cell style"))?
                } else {
                    None
                };
                let border = if let Some(name) = attr(c, TB, "style-name") {
                    self.styles
                        .cell_borders
                        .get(name)
                        .ok_or_else(|| unsupported("unknown ODT table cell style"))?
                        .clone()
                } else {
                    None
                };
                let mut paragraphs = Vec::new();
                for p in c.children().filter(|n| n.is_element()) {
                    if !p.has_tag_name((T, "p")) {
                        return Err(unsupported("ODT table cell content"));
                    }
                    paragraphs.push(self.para(p, None)?)
                }
                cells.push(Cell {
                    paragraphs,
                    row_span,
                    col_span: span,
                    border,
                    fill,
                });
            }
            if covered != 0 {
                return Err(bad("missing ODT covered cells"));
            }
            if cells.is_empty()
                || rows
                    .first()
                    .is_some_and(|x: &Vec<Cell>| x.len() != cells.len())
            {
                return Err(unsupported("irregular ODT table"));
            }
            rows.push(cells);
        }
        if pending.iter().any(|n| *n != 0) {
            return Err(bad("ODT row span exceeds table"));
        }
        if rows.is_empty() {
            return Err(unsupported("empty ODT table"));
        }
        if !widths.is_empty() && rows.iter().any(|row| row.len() != widths.len()) {
            return Err(unsupported("ODT table columns do not match cells"));
        }
        let id = self.id();
        if header_rows > 0 {
            self.state.layout.header_rows.insert(id, header_rows);
        }
        Ok(Table {
            id,
            rows,
            column_widths_twips: widths,
        })
    }
}
pub(super) fn decode(bytes: &[u8]) -> Result<State, Error> {
    let mut parts = read_parts(bytes)?;
    let content = parts
        .remove("content.xml")
        .ok_or_else(|| bad("missing ODT content"))?;
    let styles_bytes = parts
        .get("styles.xml")
        .ok_or_else(|| bad("missing ODT styles"))?;
    let content = std::str::from_utf8(&content).map_err(bad)?;
    let styles_str = std::str::from_utf8(styles_bytes).map_err(bad)?;
    let content_doc = roxmltree::Document::parse(content).map_err(bad)?;
    let styles_doc = roxmltree::Document::parse(styles_str).map_err(bad)?;
    let style_map = Styles::new(&[&styles_doc, &content_doc])?;
    let master = styles_doc
        .descendants()
        .find(|n| n.has_tag_name((S, "master-page")) && attr(*n, S, "name") == Some("Standard"))
        .or_else(|| {
            styles_doc
                .descendants()
                .find(|n| n.has_tag_name((S, "master-page")))
        });
    let layout_name = master.and_then(|n| attr(n, S, "page-layout-name"));
    let layout = styles_doc.descendants().find(|n| {
        n.has_tag_name((S, "page-layout"))
            && (layout_name.is_none() || attr(*n, S, "name") == layout_name)
    });
    let page = sections::page_of(&styles_doc, layout.and_then(|n| attr(n, S, "name")))?;
    let body = content_doc
        .descendants()
        .find(|n| n.has_tag_name((O, "text")))
        .ok_or_else(|| bad("missing ODT text"))?;
    let mut r = Reader {
        styles: style_map,
        parts: &parts,
        state: State::default(),
        next: 1,
        pending_fields: vec![],
        pending_comments: vec![],
        pending_notes: vec![],
        inside_note: false,
        comment_marks: vec![],
        comment_data: BTreeMap::new(),
        point_counter: 0,
        bookmarks: BTreeMap::new(),
        pending_bookmarks: vec![],
        bookmark_marks: vec![],
        pending_tocs: vec![],
        list_style_names: HashMap::new(),
        sections: sections::Marks::new(&[&styles_doc, &content_doc])?,
        body_paragraph: false,
        body_paragraph_inline: false,
        source_automatic_styles: {
            let mut map = BTreeMap::new();
            if let Some(node) = content_doc
                .descendants()
                .find(|n| n.has_tag_name((O, "automatic-styles")))
            {
                for child in node.children().filter(|n| n.is_element()) {
                    if let Some(name) = attr(child, S, "name") {
                        let dependencies = child
                            .descendants()
                            .filter(|n| n.is_element())
                            .flat_map(|n| n.attributes())
                            .filter(|a| a.name().ends_with("style-name"))
                            .map(|a| a.value().to_owned())
                            .collect();
                        if map
                            .insert(name.to_owned(), (standalone_xml(child)?, dependencies))
                            .is_some()
                        {
                            return Err(bad("duplicate ODT automatic style"));
                        }
                    }
                }
            }
            map
        },
    };
    r.state.blocks.clear();
    r.blocks(body, 0, None)?;
    for pending in std::mem::take(&mut r.pending_tocs) {
        let id = r.id();
        let mut entries = Vec::new();
        for (paragraph, bookmark) in pending.entries {
            let heading = *r
                .bookmarks
                .get(&bookmark)
                .ok_or_else(|| unsupported("unresolved ODT index link"))?;
            let p =
                paragraph_mut(&mut r.state, paragraph).ok_or_else(|| bad("ODT index paragraph"))?;
            for run in &mut p.runs {
                run.link = Some(format!("#DOC42_H{heading}"));
            }
            entries.push(TocEntry { paragraph, heading });
        }
        r.state.tables_of_contents.push(TableOfContents {
            id,
            entries,
            min_level: 0,
            max_level: pending.max_level,
            docx_cached: None,
            odt_cached: Some(pending.cache),
        });
    }
    if r.state.blocks.is_empty() {
        return Err(bad("empty ODT document"));
    }
    if let Some(master) = master {
        let mut header = Vec::new();
        let mut footer = Vec::new();
        for section in master
            .children()
            .filter(|n| n.is_element() && matches!(n.tag_name().name(), "header" | "footer"))
        {
            let target = if section.has_tag_name((S, "header")) {
                &mut header
            } else {
                &mut footer
            };
            for p in section.children().filter(|n| n.is_element()) {
                if !p.has_tag_name((T, "p")) {
                    return Err(unsupported("ODT header content"));
                }
                target.push(r.para(p, None)?);
            }
        }
        // Left (even) pages and the first page may have their own header and footer (style:header-left,
        // style:header-first of ODF 1.3); one that is switched off (style:display="false") is not used.
        for child in master.children().filter(|n| n.is_element() && n.tag_name().namespace() == Some(S)) {
            let name = child.tag_name().name();
            if !matches!(name, "header-left" | "footer-left" | "header-first" | "footer-first") || attr(child, S, "display") == Some("false") {
                continue;
            }
            let mut paras = Vec::new();
            for p in child.children().filter(|n| n.is_element()) {
                if !p.has_tag_name((T, "p")) {
                    return Err(unsupported("ODT header content"));
                }
                paras.push(r.para(p, None)?);
            }
            let variants = r.state.layout.section(0);
            match name {
                "header-left" => variants.even_header = Some(paras),
                "footer-left" => variants.even_footer = Some(paras),
                "header-first" => variants.first_header = Some(paras),
                _ => variants.first_footer = Some(paras),
            }
            if name.ends_with("-first") {
                variants.title_page = true;
            } else {
                r.state.layout.even_and_odd_headers = true;
            }
        }
        r.state.sections[0].header = header.clone();
        r.state.sections[0].footer = footer.clone();
        let header_ids: HashSet<_> = header.iter().chain(&footer).map(|p| p.id).collect();
        extras::settle_page_fields(&mut r.state);
        r.state.odt_source_header_fields = Some(
            r.state
                .fields
                .iter()
                .filter(|f| header_ids.contains(&f.at.paragraph))
                .cloned()
                .collect(),
        );
        r.state.odt_source_headers = Some((header, footer));
    }
    let mut grouped: BTreeMap<String, (Option<Position>, Option<Position>)> = BTreeMap::new();
    for (paragraph, offset, name, start) in std::mem::take(&mut r.comment_marks) {
        let pair = grouped.entry(name).or_default();
        let slot = if start { &mut pair.0 } else { &mut pair.1 };
        if slot.replace(Position { paragraph, offset }).is_some() {
            return Err(bad("duplicate ODT comment marker"));
        }
    }
    for (name, (start, end)) in grouped {
        let item = r
            .comment_data
            .remove(&name)
            .ok_or_else(|| bad("ODT comment without content"))?;
        let start = start.ok_or_else(|| bad("ODT comment start"))?;
        let end = end.ok_or_else(|| bad("ODT comment end"))?;
        let id = r.id();
        r.state.comments.push(Annotation {
            id,
            start,
            end,
            author: item.author,
            text: item.text,
            resolved: false,
            date: item.date,
            initials: None,
        });
    }
    if !r.comment_data.is_empty() {
        return Err(unsupported("unanchored ODT comment"));
    }
    let mut ranges: BTreeMap<String, (Option<Position>, Option<Position>)> = BTreeMap::new();
    for (position, name, kind) in std::mem::take(&mut r.bookmark_marks) {
        let pair = ranges.entry(name).or_default();
        match kind {
            0 if pair.0.is_none() && pair.1.is_none() => {
                pair.0 = Some(position.clone());
                pair.1 = Some(position);
            }
            1 if pair.0.is_none() => pair.0 = Some(position),
            2 if pair.1.is_none() => pair.1 = Some(position),
            _ => return Err(bad("duplicate ODT bookmark marker")),
        }
    }
    for (name, (start, end)) in ranges {
        let id = r.id();
        r.state.bookmarks.push(Bookmark {
            id,
            name,
            start: start.ok_or_else(|| bad("ODT bookmark start"))?,
            end: end.ok_or_else(|| bad("ODT bookmark end"))?,
        });
    }
    r.state.sections[0].page = page.clone();
    let marks = std::mem::take(&mut r.sections.marks);
    sections::build(&mut r, &styles_doc, marks)?;
    extras::settle_page_fields(&mut r.state);
    r.state.next_id = r.next;
    r.state.odt_source_page = Some(page);
    let mut state = r.state;
    state.odt_parts = parts;
    Ok(state)
}
struct Writer {
    automatic: String,
    next: usize,
    pictures: Vec<(String, String, Vec<u8>)>,
    used: HashSet<String>,
    fields: Vec<Field>,
    comments: Vec<Annotation>,
    notes: Vec<Footnote>,
    bookmarks: Vec<Bookmark>,
    layout: super::LayoutExtras,
    /// Frames of floating pictures waiting for the paragraph they are anchored to.
    pending_frames: String,
    /// Body paragraphs (drawings anchored elsewhere are anchored to their paragraph even when placed from the page:
    /// headers, cells and notes hold no page-anchored frames).
    top_level: HashSet<u64>,
    /// Gradients, stroke dashes and markers of drawn shapes (for office:styles), by name.
    draw_definitions: BTreeMap<String, String>,
}
impl Writer {
    fn name(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("DOC42{prefix}{}", self.next)
    }
    fn paragraph(&mut self, p: &Paragraph) -> Result<String, Error> {
        let name = self.name("P");
        let align = match p.style.alignment {
            Alignment::Left => "left",
            Alignment::Center => "center",
            Alignment::Right => "right",
            Alignment::Justify => "justify",
        };
        let parent = p
            .style
            .source_style
            .as_ref()
            .map(|s| format!(" style:parent-style-name=\"{}\"", esc(s)))
            .unwrap_or_default();
        let keep = if p.style.keep_with_next {
            " fo:keep-with-next=\"always\""
        } else {
            ""
        };
        let together = if p.style.keep_lines {
            " fo:keep-together=\"always\""
        } else {
            ""
        };
        let pagebreak = if p.style.page_break_before {
            " fo:break-before=\"page\""
        } else {
            ""
        };
        let line = if p.style.line_multiple_240 > 0 && !p.style.odt_extra.contains_key("fo:line-height") {
            format!(r#" fo:line-height="{}%""#, f64::from(p.style.line_multiple_240) / 2.4)
        } else if p.style.line_twips == 0 {
            String::new()
        } else {
            format!(" fo:line-height=\"{}pt\"", p.style.line_twips as f64 / 20.0)
        };
        let extra = extra_attrs(&p.style.odt_extra)?;
        let tabs = if p.style.tabs_twips.is_empty() {
            String::new()
        } else {
            format!(
                "<style:tab-stops>{}</style:tab-stops>",
                p.style
                    .tabs_twips
                    .iter()
                    .map(|n| format!(
                        "<style:tab-stop style:position=\"{}pt\" style:type=\"left\"/>",
                        *n as f64 / 20.0
                    ))
                    .collect::<String>()
            )
        };
        self.automatic.push_str(&format!("<style:style style:name=\"{name}\" style:family=\"paragraph\"{parent}><style:paragraph-properties fo:text-align=\"{align}\" fo:margin-left=\"{}pt\" fo:margin-right=\"{}pt\" fo:text-indent=\"{}pt\" fo:margin-top=\"{}pt\" fo:margin-bottom=\"{}pt\"{line}{keep}{together}{pagebreak}{extra}>{tabs}</style:paragraph-properties></style:style>",p.style.left_twips as f64/20.0,p.style.right_twips as f64/20.0,p.style.first_line_twips as f64/20.0,p.style.before_twips as f64/20.0,p.style.after_twips as f64/20.0));
        let (tag, outline) = if let Some(l) = p.style.outline_level {
            if l >= 10 {
                return Err(unsupported("ODT outline level"));
            }
            ("h", format!(" text:outline-level=\"{}\"", l + 1))
        } else {
            ("p", String::new())
        };
        let mut out = format!("<text:{tag} text:style-name=\"{name}\"{outline}>");
        #[derive(Clone)]
        enum Marker {
            Field(FieldKind, Option<PageNumberFormat>),
            Start(Annotation),
            End(u64),
            Note(String),
            BookmarkStart(String),
            BookmarkEnd(String),
            BookmarkPoint(String),
        }
        let mut markers: Vec<(usize, u8, Marker)> = self
            .fields
            .iter()
            .filter(|f| f.at.paragraph == p.id)
            .map(|f| (f.at.offset, 1, Marker::Field(f.kind.clone(), self.layout.field_formats.get(&f.id).copied())))
            .collect();
        for comment in &self.comments {
            if comment.start.paragraph == p.id {
                markers.push((comment.start.offset, 0, Marker::Start(comment.clone())));
            }
            if comment.end.paragraph == p.id {
                markers.push((comment.end.offset, 2, Marker::End(comment.id)));
            }
        }
        for bookmark in &self.bookmarks {
            if bookmark.start == bookmark.end {
                if bookmark.start.paragraph == p.id {
                    markers.push((
                        bookmark.start.offset,
                        1,
                        Marker::BookmarkPoint(bookmark.name.clone()),
                    ));
                }
            } else {
                if bookmark.start.paragraph == p.id {
                    markers.push((
                        bookmark.start.offset,
                        0,
                        Marker::BookmarkStart(bookmark.name.clone()),
                    ));
                }
                if bookmark.end.paragraph == p.id {
                    markers.push((
                        bookmark.end.offset,
                        2,
                        Marker::BookmarkEnd(bookmark.name.clone()),
                    ));
                }
            }
        }
        let notes = self
            .notes
            .iter()
            .filter(|n| n.at.paragraph == p.id)
            .cloned()
            .collect::<Vec<_>>();
        for note in notes {
            let number = self
                .notes
                .iter()
                .filter(|n| n.endnote == note.endnote)
                .position(|n| n.id == note.id)
                .unwrap_or(0)
                + 1;
            let label = note.citation.clone().unwrap_or_else(|| number.to_string());
            let mut body = String::new();
            for paragraph in &note.paragraphs {
                body.push_str(&self.paragraph(paragraph)?);
            }
            let class = if note.endnote { "endnote" } else { "footnote" };
            let markup = format!("<text:note text:id=\"DOC42N{}\" text:note-class=\"{class}\"><text:note-citation>{}</text:note-citation><text:note-body>{body}</text:note-body></text:note>", note.id, esc(&label));
            markers.push((note.at.offset, 1, Marker::Note(markup)));
        }
        markers.sort_by_key(|(offset, priority, _)| (*offset, *priority));
        let emit = |marker: &Marker| -> Result<String, Error> {
            Ok(match marker {
                Marker::Field(kind, format) => odt_field_in(kind, *format)?,
                Marker::Start(comment) => {
                    if comment
                        .text
                        .chars()
                        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
                    {
                        return Err(unsupported("ODT comment text"));
                    }
                    let date = comment
                        .date
                        .as_ref()
                        .map(|d| format!("<dc:date xmlns:dc=\"{DC}\">{}</dc:date>", esc(d)))
                        .unwrap_or_default();
                    let text = comment
                        .text
                        .split('\n')
                        .map(|p| format!("<text:p>{}</text:p>", odt_text(p.trim_end_matches('\r'))))
                        .collect::<String>();
                    format!("<office:annotation office:name=\"DOC42C{}\"><dc:creator xmlns:dc=\"{DC}\">{}</dc:creator>{date}{text}</office:annotation>", comment.id, esc(&comment.author))
                }
                Marker::End(id) => format!("<office:annotation-end office:name=\"DOC42C{id}\"/>"),
                Marker::Note(markup) => markup.clone(),
                Marker::BookmarkStart(name) => {
                    format!("<text:bookmark-start text:name=\"{}\"/>", esc(name))
                }
                Marker::BookmarkEnd(name) => {
                    format!("<text:bookmark-end text:name=\"{}\"/>", esc(name))
                }
                Marker::BookmarkPoint(name) => {
                    format!("<text:bookmark text:name=\"{}\"/>", esc(name))
                }
            })
        };
        let mut marker_index = 0;
        let mut base = 0usize;
        for run in &p.runs {
            if run.style.theme_color.is_some() {
                return Err(unsupported("ODT theme color"));
            }
            let style = self.name("T");
            let t = &run.style;
            let parent = t
                .source_style
                .as_ref()
                .map(|s| format!(" style:parent-style-name=\"{}\"", esc(s)))
                .unwrap_or_default();
            let c = t
                .color
                .map(|c| format!(" fo:color=\"#{:06x}\"", c & 0xffffff))
                .unwrap_or_default();
            let h = t
                .highlight
                .map(|c| format!(" fo:background-color=\"#{:06x}\"", c & 0xffffff))
                .unwrap_or_default();
            let extra = extra_attrs(&t.odt_extra)?;
            self.automatic.push_str(&format!("<style:style style:name=\"{style}\" style:family=\"text\"{parent}><style:text-properties fo:font-family=\"{}\" fo:font-size=\"{}pt\" fo:font-weight=\"{}\" fo:font-style=\"{}\" style:text-underline-style=\"{}\" style:text-line-through-style=\"{}\"{c}{h}{extra}/></style:style>",esc(&t.font),t.size_half_points as f64/2.0,if t.bold{"bold"}else{"normal"},if t.italic{"italic"}else{"normal"},if t.underline{"solid"}else{"none"},if t.strike{"solid"}else{"none"}));
            let end = base + run.text.len();
            let mut cursor = base;
            let mut inner = String::new();
            while marker_index < markers.len() && markers[marker_index].0 <= end {
                let marker = &markers[marker_index];
                let piece = run
                    .text
                    .get(cursor - base..marker.0 - base)
                    .ok_or_else(|| bad("ODT field boundary"))?;
                inner.push_str(&odt_text(piece));
                inner.push_str(&emit(&marker.2)?);
                cursor = marker.0;
                marker_index += 1;
            }
            inner.push_str(&odt_text(
                run.text
                    .get(cursor - base..)
                    .ok_or_else(|| bad("ODT field boundary"))?,
            ));
            base = end;
            let content = format!("<text:span text:style-name=\"{style}\">{inner}</text:span>");
            if let Some(link) = &run.link {
                out.push_str(&format!(
                    "<text:a xlink:href=\"{}\">{content}</text:a>",
                    esc(link)
                ))
            } else {
                out.push_str(&content)
            }
        }
        while marker_index < markers.len() {
            if markers[marker_index].0 != base {
                return Err(bad("ODT anchor position"));
            }
            out.push_str(&emit(&markers[marker_index].2)?);
            marker_index += 1;
        }
        out.push_str(&format!("</text:{tag}>"));
        // Floating pictures and shapes anchored to this paragraph come first in it.
        let mut drawings = std::mem::take(&mut self.pending_frames);
        let in_body = self.top_level.contains(&p.id);
        let pictures: Vec<super::AnchoredPicture> = self.layout.anchored_pictures.iter().filter(|x| x.anchor == p.id).cloned().collect();
        for picture in &pictures {
            let crop = Some(&picture.crop).filter(|c| !c.is_empty());
            drawings.push_str(&self.floating_frame(&picture.image, &picture.position, crop, in_body)?);
        }
        let shapes: Vec<super::Shape> = self.layout.shapes.iter().filter(|x| x.anchor == p.id).cloned().collect();
        for shape in &shapes {
            drawings.push_str(&self.shape(shape, in_body)?);
        }
        if !drawings.is_empty() {
            let at = opening_tag_end(&out, 0)? + 1;
            out.insert_str(at, &drawings);
        }
        Ok(out)
    }
    /// A graphic style for a floating object: wrapping, position references, and clip, fill and outline.
    fn graphic_style(&mut self, anchor: &super::Anchor, extra: &str) -> String {
        use super::extras::Wrap;
        let name = self.name("G");
        let wrap = match anchor.wrap {
            Wrap::TopBottom => r#" style:wrap="none""#,
            Wrap::Square => r#" style:wrap="parallel""#,
            Wrap::InFront => r#" style:wrap="run-through" style:run-through="foreground""#,
            Wrap::Behind => r#" style:wrap="run-through" style:run-through="background""#,
        };
        let rel = |from: super::AnchorFrom| match from {
            super::AnchorFrom::Paragraph => "paragraph",
            super::AnchorFrom::Margin => "page-content",
            super::AnchorFrom::Page => "page",
        };
        self.automatic.push_str(&format!(
            "<style:style style:name=\"{name}\" style:family=\"graphic\"><style:graphic-properties{wrap} style:horizontal-pos=\"from-left\" style:horizontal-rel=\"{}\" style:vertical-pos=\"from-top\" style:vertical-rel=\"{}\"{extra}/></style:style>",
            rel(anchor.x_from),
            rel(anchor.y_from)
        ));
        name
    }
    /// A floating picture as a frame placed in the next paragraph.
    fn floating_image(&mut self, i: &Image, anchor: &super::Anchor) -> Result<(), Error> {
        let crop = self.layout.crops.get(&i.id).cloned();
        let frame = self.floating_frame(i, anchor, crop.as_ref(), true)?;
        self.pending_frames.push_str(&frame);
        Ok(())
    }
    /// The frame of a picture placed at a position; `in_body`: its paragraph is a body paragraph.
    fn floating_frame(&mut self, i: &Image, anchor: &super::Anchor, crop: Option<&super::Crop>, in_body: bool) -> Result<String, Error> {
        let plain = self.image(i)?;
        let frame_start = plain.find("<draw:frame").ok_or_else(|| bad("ODT frame"))?;
        let frame_end = plain.rfind("</text:p>").ok_or_else(|| bad("ODT frame"))?;
        let mut frame = plain[frame_start..frame_end].to_owned();
        let mut clip = String::new();
        if let Some(crop) = crop.filter(|c| !c.is_empty()) {
            if let Ok((w, h)) = image::ImageReader::new(std::io::Cursor::new(&i.data)).with_guessed_format().map_err(bad).and_then(|r| r.into_dimensions().map_err(bad)) {
                let (w, h) = (f64::from(w) * 0.75, f64::from(h) * 0.75);
                let pt = |v: i32, side: f64| f64::from(v.clamp(0, 99_000)) / 100_000.0 * side;
                clip = format!(
                    " fo:clip=\"rect({:.3}pt, {:.3}pt, {:.3}pt, {:.3}pt)\"",
                    pt(crop.top, h),
                    pt(crop.right, w),
                    pt(crop.bottom, h),
                    pt(crop.left, w)
                );
            }
        }
        let style = self.graphic_style(anchor, &clip);
        let anchor_type = if anchor.y_from == super::AnchorFrom::Page && in_body { "page" } else { "paragraph" };
        frame = frame.replacen(
            "<draw:frame text:anchor-type=\"paragraph\"",
            &format!(
                "<draw:frame draw:style-name=\"{style}\" text:anchor-type=\"{anchor_type}\" svg:x=\"{}pt\" svg:y=\"{}pt\"",
                f64::from(anchor.x_twips) / 20.0,
                f64::from(anchor.y_twips) / 20.0
            ),
            1,
        );
        Ok(frame)
    }
    /// Frames still waiting for a paragraph (at the end, or before a table) get one of their own.
    fn flush_frames(&mut self) -> String {
        let frames = std::mem::take(&mut self.pending_frames);
        if frames.is_empty() { frames } else { format!("<text:p>{frames}</text:p>") }
    }
    /// A drawn shape: draw:rect, draw:ellipse, draw:line or a frame with a text box.
    fn shape(&mut self, shape: &super::Shape, in_body: bool) -> Result<String, Error> {
        use super::extras::ShapeKind;
        let pt = |v: i64| v as f64 / 20.0;
        let mut extra = String::new();
        match (shape.fill, shape.gradient) {
            (Some(_), None) if shape.kind != ShapeKind::Line && shape.pattern.is_some() => {
                // A pattern as a hatch on the background colour when it is one, otherwise as a repeated bitmap.
                let p = shape.pattern.unwrap_or_default();
                if let Some((style, angle, distance)) = super::fill::as_hatch(&p.cells) {
                    let (name, definition) = drawing::hatch_definition(style, angle, distance, p.fore);
                    extra.push_str(&format!(
                        " draw:fill=\"hatch\" draw:fill-hatch-name=\"{name}\" draw:fill-hatch-solid=\"true\" draw:fill-color=\"#{:06x}\"",
                        p.back & 0xFF_FFFF
                    ));
                    self.draw_definitions.insert(name, definition);
                } else {
                    let cells: String = p.cells.iter().map(|r| format!("{r:02x}")).collect();
                    let name = format!("DOC42Pattern_{cells}_{:06x}_{:06x}", p.fore & 0xFF_FFFF, p.back & 0xFF_FFFF);
                    let path = format!("Pictures/{name}.png");
                    if self.used.insert(path.clone()) {
                        self.pictures.push((path.clone(), "image/png".into(), super::fill::png(&p.cells, p.fore, p.back)));
                    }
                    extra.push_str(&format!(
                        " draw:fill=\"bitmap\" draw:fill-image-name=\"{name}\" style:repeat=\"repeat\" draw:fill-color=\"#{:06x}\"",
                        p.average() & 0xFF_FFFF
                    ));
                    self.draw_definitions.insert(name.clone(), drawing::fill_image_definition(&name, &path));
                }
            }
            (Some(c), Some(g)) if shape.kind != ShapeKind::Line => {
                let (name, definition) = drawing::gradient_definition(c, g);
                extra.push_str(&format!(" draw:fill=\"gradient\" draw:fill-gradient-name=\"{name}\" draw:fill-color=\"#{:06x}\"", c & 0xFF_FFFF));
                self.draw_definitions.insert(name, definition);
            }
            (Some(c), None) if shape.kind != ShapeKind::Line => extra.push_str(&format!(" draw:fill=\"solid\" draw:fill-color=\"#{:06x}\"", c & 0xFF_FFFF)),
            _ => extra.push_str(" draw:fill=\"none\""),
        }
        match shape.stroke {
            Some(c) => {
                let dash = drawing::dash_definition(shape.dash);
                extra.push_str(&format!(
                    " draw:stroke=\"{}\" svg:stroke-color=\"#{:06x}\" svg:stroke-width=\"{}pt\"",
                    if dash.is_some() { "dash" } else { "solid" },
                    c & 0xFF_FFFF,
                    pt(i64::from(shape.stroke_twips))
                ));
                if let Some((name, definition)) = dash {
                    extra.push_str(&format!(" draw:stroke-dash=\"{name}\""));
                    self.draw_definitions.insert(name, definition);
                }
                // The ODF line is written from its left end, where a DOC42 line starts.
                if shape.kind == ShapeKind::Line {
                    let line = (f64::from(shape.stroke_twips) / 20.0).max(0.25);
                    let ends = [("start", shape.head, shape.head_width, shape.head_length), ("end", shape.tail, shape.tail_width, shape.tail_length)];
                    for (end, a, width, length) in ends {
                        let size = super::pdf::arrow_dims(line, width, length).1;
                        if let Some((name, definition, centred)) = drawing::marker_definition(a) {
                            extra.push_str(&format!(" draw:marker-{end}=\"{name}\" draw:marker-{end}-width=\"{size:.2}pt\" draw:marker-{end}-center=\"{centred}\""));
                            self.draw_definitions.insert(name, definition);
                        }
                    }
                }
            }
            None => extra.push_str(" draw:stroke=\"none\""),
        }
        if shape.warp.is_some() {
            // Fontwork glyphs are filled with the shape's fill: the colour of the text.
            extra = format!(" draw:fill=\"solid\" draw:fill-color=\"#{:06x}\" draw:stroke=\"none\"", super::fill::text_colour(shape));
        }
        let style = self.graphic_style(&shape.position, &extra);
        let a = &shape.position;
        let anchor_type = if a.y_from == super::AnchorFrom::Page && in_body { "page" } else { "paragraph" };
        let (x, y, w, h) = (i64::from(a.x_twips), i64::from(a.y_twips), i64::from(shape.width_twips), i64::from(shape.height_twips));
        let head = format!("draw:style-name=\"{style}\" text:anchor-type=\"{anchor_type}\"");
        Ok(match shape.kind {
            ShapeKind::Line => {
                let (y1, y2) = if shape.flip { (y + h, y) } else { (y, y + h) };
                format!("<draw:line {head} svg:x1=\"{}pt\" svg:y1=\"{}pt\" svg:x2=\"{}pt\" svg:y2=\"{}pt\"/>", pt(x), pt(y1), pt(x + w), pt(y2))
            }
            ShapeKind::TextBox if shape.warp.is_none() => {
                let mut inner = String::new();
                for p in &shape.paragraphs {
                    inner.push_str(&self.paragraph(p)?);
                }
                format!("<draw:frame {head} svg:x=\"{}pt\" svg:y=\"{}pt\" svg:width=\"{}pt\" svg:height=\"{}pt\"><draw:text-box>{inner}</draw:text-box></draw:frame>", pt(x), pt(y), pt(w), pt(h))
            }
            // WordArt as fontwork: the text on a path of the warp's shape.
            ShapeKind::TextBox if shape.warp.is_some() => {
                let mut inner = String::new();
                for p in &shape.paragraphs {
                    inner.push_str(&self.paragraph(p)?);
                }
                format!(
                    "<draw:custom-shape {head} svg:x=\"{}pt\" svg:y=\"{}pt\" svg:width=\"{}pt\" svg:height=\"{}pt\">{inner}<draw:enhanced-geometry svg:viewBox=\"0 0 21600 21600\" draw:type=\"{}\" draw:text-path=\"true\" draw:text-path-mode=\"shape\" draw:text-path-scale=\"shape\"/></draw:custom-shape>",
                    pt(x),
                    pt(y),
                    pt(w),
                    pt(h),
                    shape.warp.map_or("fontwork-plain-text", |w| w.odf())
                )
            }
            kind if kind.is_preset() => {
                let mut inner = String::new();
                for p in &shape.paragraphs {
                    inner.push_str(&self.paragraph(p)?);
                }
                format!(
                    "<draw:custom-shape {head} svg:x=\"{}pt\" svg:y=\"{}pt\" svg:width=\"{}pt\" svg:height=\"{}pt\">{inner}<draw:enhanced-geometry svg:viewBox=\"0 0 21600 21600\" draw:type=\"{}\"/></draw:custom-shape>",
                    pt(x),
                    pt(y),
                    pt(w),
                    pt(h),
                    kind.odf_type().unwrap_or("rectangle")
                )
            }
            kind => format!(
                "<draw:{} {head} svg:x=\"{}pt\" svg:y=\"{}pt\" svg:width=\"{}pt\" svg:height=\"{}pt\"/>",
                if kind == ShapeKind::Ellipse { "ellipse" } else { "rect" },
                pt(x),
                pt(y),
                pt(w),
                pt(h)
            ),
        })
    }
    fn image(&mut self, i: &Image) -> Result<String, Error> {
        let ext = match i.mime.as_str() {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            _ => return Err(unsupported("ODT image format")),
        };
        let mut n = 0;
        let path = loop {
            let candidate = format!("Pictures/DOC42-{}-{n}.{ext}", i.id);
            if self.used.insert(candidate.clone()) {
                break candidate;
            }
            n += 1;
        };
        self.pictures
            .push((path.clone(), i.mime.clone(), i.data.clone()));
        Ok(format!("<text:p><draw:frame text:anchor-type=\"paragraph\" svg:width=\"{}pt\" svg:height=\"{}pt\"><draw:image xlink:href=\"{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/><svg:desc>{}</svg:desc></draw:frame></text:p>",i.width_twips as f64/20.0,i.height_twips as f64/20.0,esc(&path),esc(&i.alt)))
    }
    fn table(&mut self, t: &Table) -> Result<String, Error> {
        let mut out = String::from("<table:table>");
        for width in &t.column_widths_twips {
            let name = self.name("W");
            self.automatic.push_str(&format!("<style:style style:name=\"{name}\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"{}pt\"/></style:style>", *width as f64 / 20.0));
            out.push_str(&format!(
                "<table:table-column table:style-name=\"{name}\"/>"
            ));
        }
        let layout = super::table_edit::table_layout(t)?;
        let header_rows = self.layout.header_rows.get(&t.id).map_or(0, |n| usize::from(*n)).min(t.rows.len());
        for (row_index, row) in t.rows.iter().enumerate() {
            if row_index == 0 && header_rows > 0 {
                out.push_str("<table:table-header-rows>");
            }
            if row_index == header_rows && header_rows > 0 {
                out.push_str("</table:table-header-rows>");
            }
            out.push_str("<table:table-row>");
            for (index, cell) in row.iter().enumerate() {
                if layout[row_index][index] != (row_index, index) {
                    out.push_str("<table:covered-table-cell/>");
                    continue;
                }
                if cell.paragraphs.is_empty() {
                    return Err(unsupported("ODT merged or styled table cells"));
                }
                let mut attributes = String::new();
                if cell.col_span > 1 {
                    attributes.push_str(&format!(
                        " table:number-columns-spanned=\"{}\"",
                        cell.col_span
                    ));
                }
                if cell.row_span > 1 {
                    attributes
                        .push_str(&format!(" table:number-rows-spanned=\"{}\"", cell.row_span));
                }
                if cell.fill.is_some() || cell.border.is_some() {
                    let name = self.name("C");
                    let mut properties = String::new();
                    if let Some(fill) = cell.fill {
                        if fill > 0xffffff {
                            return Err(bad("invalid table cell background"));
                        }
                        properties.push_str(&format!(" fo:background-color=\"#{fill:06x}\""));
                    }
                    if let Some(border) = &cell.border {
                        if border.width_twips == 0 || border.color > 0xffffff {
                            return Err(bad("invalid cell border"));
                        }
                        properties.push_str(&format!(
                            " fo:border=\"{}pt solid #{:06x}\"",
                            border.width_twips as f64 / 20.0,
                            border.color
                        ));
                    }
                    self.automatic.push_str(&format!("<style:style style:name=\"{name}\" style:family=\"table-cell\"><style:table-cell-properties{properties}/></style:style>"));
                    attributes.push_str(&format!(" table:style-name=\"{name}\""));
                }
                out.push_str(&format!("<table:table-cell{attributes}>"));
                for p in &cell.paragraphs {
                    if p.style.list.is_some() {
                        return Err(unsupported("ODT list inside table"));
                    }
                    out.push_str(&self.paragraph(p)?);
                }
                out.push_str("</table:table-cell>");
            }
            out.push_str("</table:table-row>");
        }
        if header_rows == t.rows.len() && header_rows > 0 {
            out.push_str("</table:table-header-rows>");
        }
        out.push_str("</table:table>");
        Ok(out)
    }
}
/// The OpenDocument field of a field, with the field's own number format (`style:num-format`) for page fields.
fn odt_field_in(kind: &FieldKind, format: Option<PageNumberFormat>) -> Result<String, Error> {
    let format = match kind {
        FieldKind::Custom(instruction) => extras::page_field_instruction(instruction).and_then(|(_, f)| f).or(format),
        _ => format,
    };
    let page = match kind {
        FieldKind::PageNumber => Some(false),
        FieldKind::PageCount => Some(true),
        FieldKind::Custom(instruction) => extras::page_field_instruction(instruction).map(|(count, _)| count),
        _ => None,
    };
    match (page, format) {
        (Some(count), Some(f)) => {
            let value = match f {
                PageNumberFormat::Decimal => "1",
                PageNumberFormat::LowerRoman => "i",
                PageNumberFormat::UpperRoman => "I",
                PageNumberFormat::LowerLetter => "a",
                PageNumberFormat::UpperLetter => "A",
            };
            let shown = f.format(1);
            Ok(if count {
                format!("<text:page-count style:num-format=\"{value}\">{shown}</text:page-count>")
            } else {
                format!("<text:page-number style:num-format=\"{value}\" text:select-page=\"current\">{shown}</text:page-number>")
            })
        }
        (Some(count), None) => odt_field(if count { &FieldKind::PageCount } else { &FieldKind::PageNumber }).map(str::to_owned),
        _ => odt_field(kind).map(str::to_owned),
    }
}
fn odt_field(kind: &FieldKind) -> Result<&'static str, Error> {
    match kind {
        FieldKind::PageNumber => {
            Ok("<text:page-number text:select-page=\"current\">1</text:page-number>")
        }
        FieldKind::PageCount => Ok("<text:page-count>1</text:page-count>"),
        FieldKind::Date => Ok("<text:date/>"),
        FieldKind::Custom(instruction) => match odt_custom_field(instruction) {
            Some(xml) => Ok(xml),
            None => Err(unsupported("ODT field")),
        },
    }
}
/// The OpenDocument field of a Word-style field instruction (TIME, TITLE, SUBJECT, AUTHOR, FILENAME).
fn odt_custom_field(instruction: &str) -> Option<&'static str> {
    match instruction.split_whitespace().next()?.to_ascii_uppercase().as_str() {
        "TIME" => Some("<text:time/>"),
        "DATE" => Some("<text:date/>"),
        "TITLE" => Some("<text:title/>"),
        "SUBJECT" => Some("<text:subject/>"),
        "AUTHOR" => Some("<text:initial-creator/>"),
        "FILENAME" => Some("<text:file-name/>"),
        _ => None,
    }
}
fn odt_text(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            ' ' => out.push_str("<text:s/>"),
            '\t' => out.push_str("<text:tab/>"),
            _ => out.push_str(&esc(&c.to_string())),
        }
    }
    out
}
fn close_lists(out: &mut String, stack: &mut Vec<(u64, bool)>) {
    while stack.pop().is_some() {
        out.push_str("</text:list-item></text:list>")
    }
}
fn xml_insert(xml: &mut String, addition: &str) -> Result<(), Error> {
    let i = xml.rfind("</").ok_or_else(|| bad("invalid ODT manifest"))?;
    xml.insert_str(i, addition);
    Ok(())
}
fn opening_tag_end(xml: &str, start: usize) -> Result<usize, Error> {
    let mut quote = None;
    for (offset, byte) in xml.as_bytes()[start..].iter().copied().enumerate() {
        match (quote, byte) {
            (Some(q), c) if q == c => quote = None,
            (None, b'\'' | b'"') => quote = Some(byte),
            (None, b'>') => return Ok(start + offset),
            _ => {}
        }
    }
    Err(bad("invalid ODT element"))
}
// Apply narrowly scoped XML edits so unrelated ODT package styles survive.
fn overlay_styles(
    xml: &str,
    state: &State,
    writer: &mut Writer,
    page_changed: bool,
    headers_changed: bool,
) -> Result<String, Error> {
    let doc = roxmltree::Document::parse(xml).map_err(bad)?;
    let master = doc
        .descendants()
        .find(|n| n.has_tag_name((S, "master-page")) && attr(*n, S, "name") == Some("Standard"))
        .or_else(|| {
            doc.descendants()
                .find(|n| n.has_tag_name((S, "master-page")))
        })
        .ok_or_else(|| unsupported("ODT master page missing"))?;
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    if page_changed {
        let layout_name = attr(master, S, "page-layout-name");
        let layout = doc
            .descendants()
            .find(|n| {
                n.has_tag_name((S, "page-layout"))
                    && (layout_name.is_none() || attr(*n, S, "name") == layout_name)
            })
            .and_then(|n| {
                n.children()
                    .find(|c| c.has_tag_name((S, "page-layout-properties")))
            })
            .ok_or_else(|| unsupported("ODT page layout missing"))?;
        let p = &state.sections[0].page;
        let values = [
            ("page-width", p.width_twips),
            ("page-height", p.height_twips),
            ("margin-left", p.margin_left),
            ("margin-right", p.margin_right),
            ("margin-top", p.margin_top),
            ("margin-bottom", p.margin_bottom),
        ];
        let mut prefix = String::from("doc42fo");
        while xml.contains(&format!("xmlns:{prefix}")) {
            prefix.push('_');
        }
        let mut missing = String::new();
        for (name, value) in values {
            let value = format!("{}pt", value as f64 / 20.0);
            if let Some(a) = layout
                .attributes()
                .find(|a| a.namespace() == Some(F) && a.name() == name)
            {
                edits.push((a.range_value(), value));
            } else {
                missing.push_str(&format!(" {prefix}:{name}=\"{value}\""));
            }
        }
        if !missing.is_empty() {
            let start = layout.range().start;
            let end = opening_tag_end(xml, start)?;
            let at = if xml.as_bytes().get(end.wrapping_sub(1)) == Some(&b'/') {
                end - 1
            } else {
                end
            };
            edits.push((at..at, format!(" xmlns:{prefix}=\"{F}\"{missing}")));
        }
    }
    if headers_changed {
        let auto_start = writer.automatic.len();
        let mut fragments = Vec::new();
        for (tag, paragraphs) in [
            ("header", &state.sections[0].header),
            ("footer", &state.sections[0].footer),
        ] {
            let mut text = String::new();
            if !paragraphs.is_empty() {
                text.push_str(&format!("<style:{tag} {NS}>"));
                for p in paragraphs {
                    text.push_str(&writer.paragraph(p)?);
                }
                text.push_str(&format!("</style:{tag}>"));
            }
            fragments.push((tag, text));
        }
        let styles = &writer.automatic[auto_start..];
        let styles = styles.replace("<style:style ", &format!("<style:style {NS} "));
        let automatic = doc
            .descendants()
            .find(|n| n.has_tag_name((O, "automatic-styles")))
            .ok_or_else(|| unsupported("ODT automatic styles missing"))?;
        insert_child(xml, automatic, &styles, &mut edits)?;
        let mut additions = String::new();
        for (tag, text) in fragments {
            if let Some(existing) = master.children().find(|n| n.has_tag_name((S, tag))) {
                if existing.attributes().len() != 0 {
                    return Err(unsupported(
                        "editing ODT header/footer with container attributes",
                    ));
                }
                edits.push((existing.range(), text));
            } else {
                additions.push_str(&text);
            }
        }
        if !additions.is_empty() {
            insert_child(xml, master, &additions, &mut edits)?;
        }
    }
    edits.sort_by(|a, b| b.0.start.cmp(&a.0.start));
    let mut out = xml.to_owned();
    for (range, value) in edits {
        out.replace_range(range, &value);
    }
    Ok(out)
}
fn insert_child(
    xml: &str,
    node: roxmltree::Node<'_, '_>,
    text: &str,
    edits: &mut Vec<(std::ops::Range<usize>, String)>,
) -> Result<(), Error> {
    if text.is_empty() {
        return Ok(());
    }
    let range = node.range();
    let source = &xml[range.clone()];
    if source.ends_with("/>") {
        let tag_end = source
            .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
            .ok_or_else(|| bad("invalid ODT element"))?;
        let tag = &source[1..tag_end];
        edits.push((
            range,
            format!("{}>{text}</{tag}>", &source[..source.len() - 2]),
        ));
    } else {
        let at = range.start
            + source
                .rfind("</")
                .ok_or_else(|| bad("invalid ODT element"))?;
        edits.push((at..at, text.into()));
    }
    Ok(())
}
pub(super) fn encode(s: &State) -> Result<Vec<u8>, Error> {
    if !s.revisions.is_empty() || s.sections.iter().any(|sec| !(1..=12).contains(&sec.page.columns)) {
        return Err(unsupported("ODT columns or review content"));
    }
    if s.blocks.iter().enumerate().any(|(index, b)| {
        matches!(b, Block::SectionBreak) && !s.sections.iter().any(|sec| sec.start_block == index + 1)
    }) {
        return Err(unsupported("ODT section break"));
    }
    if s.layout.section_headers.keys().any(|k| *k >= s.sections.len()) {
        return Err(unsupported("ODT section headers"));
    }
    if let Some(original) = &s.odt_source_page {
        let current = &s.sections[0].page;
        let columns = |p: &PageSettings| (p.columns, p.column_gap, p.column_widths_twips.clone(), p.column_gaps_twips.clone(), p.column_rule);
        if columns(original) != columns(current) && (original.columns > 1 || current.columns > 1) {
            return Err(unsupported("editing ODT page columns"));
        }
    }
    let modes = sections::modes(s);
    let body_ids: HashSet<_> = s
        .blocks
        .iter()
        .flat_map(|b| match b {
            Block::Paragraph(p) => vec![p.id],
            Block::Table(t) => t
                .rows
                .iter()
                .flatten()
                .flat_map(|c| c.paragraphs.iter().map(|p| p.id))
                .collect(),
            _ => vec![],
        })
        .collect();
    if s.footnotes
        .iter()
        .any(|n| !body_ids.contains(&n.at.paragraph))
    {
        return Err(unsupported("ODT note anchors outside body"));
    }
    if s.comments.iter().any(|c| {
        !body_ids.contains(&c.start.paragraph)
            || !body_ids.contains(&c.end.paragraph)
            || c.resolved
            || c.initials.is_some()
    }) {
        return Err(unsupported("ODT comment metadata or anchors"));
    }
    let header_ids: HashSet<_> = s.sections[0]
        .header
        .iter()
        .chain(&s.sections[0].footer)
        .map(|p| p.id)
        .collect();
    let section_header_ids: HashSet<_> =
        s.sections.iter().skip(1).flat_map(|sec| sec.header.iter().chain(&sec.footer)).map(|p| p.id).collect();
    let extra_ids: HashSet<u64> = s.layout.paragraphs().map(|p| p.id).collect();
    if s.fields.iter().any(|f| {
        !(header_ids.contains(&f.at.paragraph)
            || section_header_ids.contains(&f.at.paragraph)
            || body_ids.contains(&f.at.paragraph)
            || extra_ids.contains(&f.at.paragraph))
            || odt_field_in(&f.kind, None).is_err()
    }) {
        return Err(unsupported("ODT custom fields"));
    }
    if s.odt_source_page.is_none()
        && (s.sections[0].page.header_distance_twips
            != PageSettings::default().header_distance_twips
            || s.sections[0].page.footer_distance_twips
                != PageSettings::default().footer_distance_twips)
    {
        return Err(unsupported("ODT header/footer distance"));
    }
    if let Some(original) = &s.odt_source_page {
        let current = &s.sections[0].page;
        if original.header_distance_twips != current.header_distance_twips
            || original.footer_distance_twips != current.footer_distance_twips
        {
            return Err(unsupported("editing ODT header/footer distance"));
        }
    }
    if s.tables_of_contents
        .iter()
        .flat_map(|t| &t.entries)
        .any(|entry| {
            s.bookmarks.iter().any(|b| {
                b.name == format!("DOC42_H{}", entry.heading)
                    && (b.start.paragraph != entry.heading || b.start.offset != 0)
            })
        })
    {
        return Err(unsupported("ODT bookmark conflicts with TOC target"));
    }
    let mut parts = s.odt_parts.clone();
    if parts
        .keys()
        .any(|k| k.to_ascii_lowercase().contains("signature"))
    {
        return Err(unsupported("signed ODT package"));
    }
    parts.remove("mimetype");
    parts.remove("content.xml");
    let mut w = Writer {
        automatic: String::new(),
        next: 0,
        pictures: vec![],
        used: parts.keys().cloned().collect(),
        fields: s.fields.clone(),
        comments: s.comments.clone(),
        notes: s.footnotes.clone(),
        bookmarks: s.bookmarks.clone(),
        layout: s.layout.clone(),
        pending_frames: String::new(),
        draw_definitions: BTreeMap::new(),
        top_level: s.blocks.iter().filter_map(|b| if let Block::Paragraph(p) = b { Some(p.id) } else { None }).collect(),
    };
    if let Some(styles) = parts.get("styles.xml") {
        let xml = std::str::from_utf8(styles).map_err(bad)?;
        let doc = roxmltree::Document::parse(xml).map_err(bad)?;
        for node in doc.descendants().filter(|n| n.is_element()) {
            if let Some(number) = attr(node, S, "name")
                .and_then(|name| {
                    name.strip_prefix("DOC42P")
                        .or_else(|| name.strip_prefix("DOC42T"))
                        .or_else(|| name.strip_prefix("DOC42C"))
                        .or_else(|| name.strip_prefix("DOC42W"))
                        .or_else(|| name.strip_prefix("DOC42G"))
                })
                .and_then(|n| n.parse::<usize>().ok())
            {
                if number.checked_add(MAX_BYTES).is_none() {
                    return Err(Error::Limit);
                }
                w.next = w.next.max(number);
            }
        }
    }
    let mut source_by_name = BTreeMap::<String, String>::new();
    for cache in s
        .tables_of_contents
        .iter()
        .filter_map(|t| t.odt_cached.as_ref())
    {
        let wrap = format!("<root>{}</root>", cache.automatic_styles);
        let doc = roxmltree::Document::parse(&wrap).map_err(bad)?;
        for child in doc.root_element().children().filter(|n| n.is_element()) {
            let name =
                attr(child, S, "name").ok_or_else(|| unsupported("unnamed cached ODT style"))?;
            let raw = standalone_xml(child)?;
            if let Some(prior) = source_by_name.insert(name.to_owned(), raw.clone()) {
                if prior != raw {
                    return Err(unsupported("conflicting cached ODT style"));
                }
            }
        }
    }
    let mut style_names = source_by_name.keys().cloned().collect::<HashSet<_>>();
    for name in source_by_name.keys() {
        if let Some(number) = ["DOC42P", "DOC42T", "DOC42C", "DOC42W"]
            .iter()
            .find_map(|prefix| name.strip_prefix(prefix))
            .and_then(|n| n.parse::<usize>().ok())
        {
            if number.checked_add(MAX_BYTES).is_none() {
                return Err(Error::Limit);
            }
            w.next = w.next.max(number);
        }
    }
    let source_styles = source_by_name.into_values().collect::<String>();
    let mut lists = String::new();
    let mut list_names: HashMap<(u64, bool), String> = HashMap::new();
    // Lists that share a list style name (read from OpenDocument) share one style again.
    let mut named: HashMap<(String, bool), String> = HashMap::new();
    let mut seen = HashSet::new();
    for p in s.blocks.iter().filter_map(|b| {
        if let Block::Paragraph(p) = b {
            Some(p)
        } else {
            None
        }
    }) {
        if let Some(l) = &p.style.list {
            if l.level > 8 {
                return Err(unsupported("ODT list depth"));
            }
            if seen.insert((l.id, l.numbered)) {
                let own = s.layout.list_styles.get(&l.id);
                if let Some(existing) = own.and_then(|o| o.name.clone()).and_then(|n| named.get(&(n, l.numbered))) {
                    list_names.insert((l.id, l.numbered), existing.clone());
                    continue;
                }
                let kind = if l.numbered { "number" } else { "bullet" };
                let base = format!("DOC42L{}{}", l.id, if l.numbered { "N" } else { "B" });
                let mut name = base.clone();
                let mut suffix = 0usize;
                while style_names.contains(&name) {
                    suffix += 1;
                    name = format!("{base}_{suffix}");
                }
                style_names.insert(name.clone());
                list_names.insert((l.id, l.numbered), name.clone());
                if let Some(source) = own.and_then(|o| o.name.clone()) {
                    named.insert((source, l.numbered), name.clone());
                }
                lists.push_str(&format!("<text:list-style style:name=\"{}\">", esc(&name)));
                for level in 1..=9u8 {
                    let given = own.and_then(|o| o.levels.get(&(level - 1)));
                    let extra = match given {
                        Some(g) if l.numbered => list_level_attributes(g).unwrap_or_else(|| " style:num-format=\"1\"".into()),
                        Some(g) if g.format == "bullet" => format!(" text:bullet-char=\"{}\"", esc(g.text.chars().next().map(String::from).as_deref().unwrap_or("•"))),
                        _ if l.numbered => " style:num-format=\"1\"".into(),
                        _ => " text:bullet-char=\"•\"".into(),
                    };
                    lists.push_str(&format!(
                        "<text:list-level-style-{kind} text:level=\"{level}\"{extra}/>"
                    ));
                }
                lists.push_str("</text:list-style>");
            }
        }
    }
    let mut body = String::new();
    let mut stack: Vec<(u64, bool)> = Vec::new();
    // Where sections with a master page of their own begin in the body, and whether a text:section is open.
    let mut master_marks: Vec<(usize, usize)> = Vec::new();
    // The first section numbers its pages from its own start: its first paragraph or table names the first master
    // page with the page number (`style:page-number`).
    if s.layout.section_start(0).page_number_start.is_some() {
        master_marks.push((body.len(), 0));
    }
    let mut open_section = false;
    for (index, block) in s.blocks.iter().enumerate() {
        if let Some(k) = s.sections.iter().position(|sec| sec.start_block == index).filter(|k| *k > 0) {
            close_lists(&mut body, &mut stack);
            if std::mem::take(&mut open_section) {
                body.push_str("</text:section>");
            }
            match modes[k] {
                sections::Mode::Text => {
                    let frames = w.flush_frames();
                    body.push_str(&frames);
                    body.push_str(&sections::text_section(&mut w, s, k));
                    open_section = true;
                }
                sections::Mode::Master => master_marks.push((body.len(), k)),
            }
        }
        if let Block::Paragraph(p) = block {
            if let Some(toc) = s.tables_of_contents.iter().find(|t| {
                t.odt_cached
                    .as_ref()
                    .is_some_and(|c| c.title_paragraphs.contains(&p.id))
            }) {
                let cache = toc.odt_cached.as_ref().unwrap();
                if s.comments
                    .iter()
                    .any(|c| c.start.paragraph == p.id || c.end.paragraph == p.id)
                    || s.footnotes.iter().any(|n| n.at.paragraph == p.id)
                    || s.bookmarks
                        .iter()
                        .any(|b| b.start.paragraph == p.id || b.end.paragraph == p.id)
                    || s.fields.iter().any(|f| f.at.paragraph == p.id)
                {
                    return Err(unsupported("annotations in ODT index title"));
                }
                if cache.title_paragraphs.first() == Some(&p.id) {
                    close_lists(&mut body, &mut stack);
                    if !cache.needs_refresh {
                        body.push_str(&cache.index_xml);
                    } else {
                        body.push_str(&format!(
                            "<text:table-of-content text:name=\"DOC42_T{}\">",
                            toc.id
                        ));
                        body.push_str(&cache.source_xml);
                        body.push_str("<text:index-body>");
                        body.push_str(
                            cache
                                .title_xml
                                .as_deref()
                                .ok_or_else(|| bad("ODT index title"))?,
                        );
                    }
                }
                continue;
            }
        }
        if let Block::Paragraph(p) = block {
            if let Some(toc) = s.tables_of_contents.iter().find(|t| {
                t.odt_cached.as_ref().is_some_and(|c| !c.needs_refresh)
                    && t.entries.iter().any(|e| e.paragraph == p.id)
            }) {
                if s.comments
                    .iter()
                    .any(|c| c.start.paragraph == p.id || c.end.paragraph == p.id)
                    || s.footnotes.iter().any(|n| n.at.paragraph == p.id)
                    || s.bookmarks
                        .iter()
                        .any(|b| b.start.paragraph == p.id || b.end.paragraph == p.id)
                    || s.fields.iter().any(|f| f.at.paragraph == p.id)
                {
                    return Err(unsupported("annotations in cached ODT index"));
                }
                if toc.entries.first().is_some_and(|e| e.paragraph == p.id)
                    && toc.odt_cached.as_ref().unwrap().title_paragraphs.is_empty()
                {
                    body.push_str(&toc.odt_cached.as_ref().unwrap().index_xml);
                }
                continue;
            }
        }
        if let Block::Paragraph(p) = block {
            if let Some(list) = &p.style.list {
                let level = list.level as usize;
                while stack.len() > level + 1 {
                    stack.pop();
                    body.push_str("</text:list-item></text:list>");
                }
                if stack.len() == level + 1 {
                    if stack[level] == (list.id, list.numbered) {
                        body.push_str("</text:list-item>")
                    } else {
                        stack.pop();
                        body.push_str("</text:list-item></text:list>");
                    }
                }
                if stack.len() < level {
                    return Err(unsupported("discontinuous ODT list depth"));
                }
                if stack.len() == level {
                    let name = list_names
                        .get(&(list.id, list.numbered))
                        .ok_or_else(|| bad("ODT list style"))?;
                    let continues = level == 0 && s.layout.list_styles.get(&list.id).is_some_and(|o| !o.restart && o.name.is_some());
                    body.push_str(&format!(
                        "<text:list text:style-name=\"{}\"{}>",
                        esc(name),
                        if continues { " text:continue-numbering=\"true\"" } else { "" }
                    ));
                    stack.push((list.id, list.numbered));
                }
                body.push_str("<text:list-item>");
                body.push_str(&w.paragraph(p)?);
                continue;
            }
        }
        close_lists(&mut body, &mut stack);
        if let Block::Paragraph(p) = block {
            if let Some(toc) = s.tables_of_contents.iter().find(|t| {
                t.entries.first().is_some_and(|e| e.paragraph == p.id)
                    && t.odt_cached
                        .as_ref()
                        .is_none_or(|c| c.title_paragraphs.is_empty())
            }) {
                body.push_str(&format!(
                    "<text:table-of-content text:name=\"DOC42_T{}\">",
                    toc.id
                ));
                if let Some(cache) = &toc.odt_cached {
                    body.push_str(&cache.source_xml);
                } else {
                    if toc.min_level != 0 {
                        return Err(unsupported("ODT index minimum heading level"));
                    }
                    body.push_str(&format!(
                        "<text:table-of-content-source text:outline-level=\"{}\">",
                        toc.max_level + 1
                    ));
                    for level in 1..=toc.max_level + 1 {
                        body.push_str(&format!("<text:table-of-content-entry-template text:outline-level=\"{level}\"><text:index-entry-link-start/><text:index-entry-text/><text:index-entry-link-end/></text:table-of-content-entry-template>"));
                    }
                    body.push_str("</text:table-of-content-source>");
                }
                body.push_str("<text:index-body>");
            }
        }
        match block {
            Block::Paragraph(p) => {
                let mut xml = w.paragraph(p)?;
                if s.tables_of_contents
                    .iter()
                    .filter(|t| t.odt_cached.as_ref().is_none_or(|c| c.needs_refresh))
                    .flat_map(|t| &t.entries)
                    .any(|e| e.heading == p.id)
                    && !s.bookmarks.iter().any(|b| {
                        b.name == format!("DOC42_H{}", p.id)
                            && b.start.paragraph == p.id
                            && b.start.offset == 0
                    })
                {
                    let start = xml.find('>').ok_or_else(|| bad("ODT paragraph"))? + 1;
                    xml.insert_str(
                        start,
                        &format!("<text:bookmark text:name=\"DOC42_H{}\"/>", p.id),
                    );
                }
                body.push_str(&xml);
            }
            Block::Image(i) => match s.layout.floats.get(&i.id) {
                Some(anchor) => w.floating_image(i, anchor)?,
                None => {
                    let frames = w.flush_frames();
                    body.push_str(&frames);
                    body.push_str(&w.image(i)?)
                }
            },
            Block::Table(t) => {
                let frames = w.flush_frames();
                body.push_str(&frames);
                body.push_str(&w.table(t)?)
            }
            Block::SectionBreak => {}
        }
        if let Block::Paragraph(p) = block {
            if s.tables_of_contents
                .iter()
                .any(|t| t.entries.last().is_some_and(|e| e.paragraph == p.id))
            {
                body.push_str("</text:index-body></text:table-of-content>");
            }
        }
    }
    close_lists(&mut body, &mut stack);
    let frames = w.flush_frames();
    body.push_str(&frames);
    if open_section {
        body.push_str("</text:section>");
    }
    sections::apply_masters(&mut body, &mut w, s, &master_marks)?;
    let content=format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content {NS} office:version=\"1.3\"><office:automatic-styles>{source_styles}{lists}{}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>",w.automatic);
    parts.insert("content.xml".into(), content.into_bytes());
    let section_styles_from = w.automatic.len();
    let (section_layouts, section_masters) = sections::masters(&mut w, s, &modes)?;
    let section_styles = w.automatic[section_styles_from..].to_owned();
    if let Some(existing) = parts.get("styles.xml").cloned() {
        let text = String::from_utf8(existing).map_err(bad)?;
        let changed_page = s
            .odt_source_page
            .as_ref()
            .is_some_and(|p| p != &s.sections[0].page);
        let changed_headers = s
            .odt_source_headers
            .as_ref()
            .is_some_and(|(h, f)| h != &s.sections[0].header || f != &s.sections[0].footer)
            || s.odt_source_header_fields.as_ref().is_some_and(|original| {
                let current: Vec<_> = s
                    .fields
                    .iter()
                    .filter(|f| header_ids.contains(&f.at.paragraph))
                    .cloned()
                    .collect();
                *original != current
            });
        if changed_page || changed_headers {
            // Start beyond every generated name present in the original style package.
            let source = roxmltree::Document::parse(&text).map_err(bad)?;
            for node in source.descendants().filter(|n| n.is_element()) {
                if let Some(name) = attr(node, S, "name") {
                    if let Some(number) = name
                        .strip_prefix("DOC42P")
                        .or_else(|| name.strip_prefix("DOC42T"))
                        .or_else(|| name.strip_prefix("DOC42C"))
                        .or_else(|| name.strip_prefix("DOC42W"))
                        .or_else(|| name.strip_prefix("DOC42G"))
                        .and_then(|n| n.parse::<usize>().ok())
                    {
                        if number.checked_add(MAX_BYTES).is_none() {
                            return Err(Error::Limit);
                        }
                        w.next = w.next.max(number);
                    }
                }
            }
            let updated = overlay_styles(&text, s, &mut w, changed_page, changed_headers)?;
            parts.insert("styles.xml".into(), updated.into_bytes());
        }
        // The master pages of later sections (replacing those of an earlier save).
        let text = String::from_utf8(parts.get("styles.xml").cloned().unwrap_or_default()).map_err(bad)?;
        let updated = sections::into_styles(&text, &format!("{section_styles}{section_layouts}"), &section_masters)?;
        if updated != text {
            parts.insert("styles.xml".into(), updated.into_bytes());
        }
    }
    if !parts.contains_key("styles.xml") {
        let p = &s.sections[0].page;
        let header = if s.sections[0].header.is_empty() {
            String::new()
        } else {
            let mut out = String::from("<style:header>");
            for paragraph in &s.sections[0].header {
                out.push_str(&w.paragraph(paragraph)?)
            }
            out.push_str("</style:header>");
            out
        };
        let footer = if s.sections[0].footer.is_empty() {
            String::new()
        } else {
            let mut out = String::from("<style:footer>");
            for paragraph in &s.sections[0].footer {
                out.push_str(&w.paragraph(paragraph)?)
            }
            out.push_str("</style:footer>");
            out
        };
        // First-page and left-page headers and footers (ODF 1.3 style:header-first, style:header-left).
        let mut variants = String::new();
        if let Some(v) = s.layout.section_headers.get(&0) {
            let even = s.layout.even_and_odd_headers;
            for (tag, paras, used) in [
                ("header-left", &v.even_header, even),
                ("header-first", &v.first_header, v.title_page),
                ("footer-left", &v.even_footer, even),
                ("footer-first", &v.first_footer, v.title_page),
            ] {
                if !used {
                    continue;
                }
                let mut out = format!("<style:{tag}>");
                for paragraph in paras.as_deref().unwrap_or_default() {
                    out.push_str(&w.paragraph(paragraph)?)
                }
                out.push_str(&format!("</style:{tag}>"));
                variants.push_str(&out);
            }
        }
        // style:header-left and style:header-first follow style:header; footers follow the headers.
        let (header, footer) = {
            let split = variants.find("<style:footer-").unwrap_or(variants.len());
            (format!("{header}{}", &variants[..split]), format!("{footer}{}", &variants[split..]))
        };
        let styles=format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-styles {NS} office:version=\"1.3\"><office:styles/><office:automatic-styles>{}<style:page-layout style:name=\"DOC42Page\"><style:page-layout-properties fo:page-width=\"{}pt\" fo:page-height=\"{}pt\" fo:margin-left=\"{}pt\" fo:margin-right=\"{}pt\" fo:margin-top=\"{}pt\" fo:margin-bottom=\"{}pt\"{}>{}</style:page-layout-properties></style:page-layout>{section_layouts}</office:automatic-styles><office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"DOC42Page\">{header}{footer}</style:master-page>{section_masters}</office:master-styles></office:document-styles>",w.automatic,p.width_twips as f64/20.0,p.height_twips as f64/20.0,p.margin_left as f64/20.0,p.margin_right as f64/20.0,p.margin_top as f64/20.0,p.margin_bottom as f64/20.0,sections::number_format_xml(p),sections::columns_xml(p));
        parts.insert("styles.xml".into(), styles.into_bytes());
    }
    // Gradients, dashes and markers of drawn shapes belong to office:styles.
    if let Some(styles) = parts.get("styles.xml") {
        let text = std::str::from_utf8(styles).map_err(bad)?;
        let updated = drawing::with_definitions(text, &w.draw_definitions)?;
        if updated != text {
            parts.insert("styles.xml".into(), updated.into_bytes());
        }
    }
    let mut manifest = if let Some(bytes) = parts.remove("META-INF/manifest.xml") {
        let text = String::from_utf8(bytes).map_err(bad)?;
        if text.contains("encryption-data") {
            return Err(unsupported("encrypted ODT package"));
        }
        text
    } else {
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\"><manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"{MIME}\"/><manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/><manifest:file-entry manifest:full-path=\"styles.xml\" manifest:media-type=\"text/xml\"/></manifest:manifest>")
    };
    for (path, mime, data) in w.pictures {
        xml_insert(
            &mut manifest,
            &format!(
                "<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{}\"/>",
                esc(&path),
                esc(&mime)
            ),
        )?;
        parts.insert(path, data);
    }
    parts.insert("META-INF/manifest.xml".into(), manifest.into_bytes());
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(
        "mimetype",
        SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
    )
    .map_err(bad)?;
    zip.write_all(MIME.as_bytes()).map_err(bad)?;
    for (name, data) in parts {
        zip.start_file(
            name,
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
        )
        .map_err(bad)?;
        zip.write_all(&data).map_err(bad)?;
    }
    let out = zip.finish().map_err(bad)?.into_inner();
    if out.len() > MAX_BYTES {
        return Err(Error::Limit);
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cached_odt_preserves_self_closing_styles_and_inherited_rebound_namespaces() {
        let content = format!(
            r##"<office:document-content xmlns:office="{O}" xmlns:text="{T}" xmlns:ctx="urn:wrong-index" xmlns:style="urn:wrong-style" xmlns:xlink="{XL}"><office:automatic-styles xmlns:style="{S}"><style:style style:name="PIndex" style:family="paragraph"/></office:automatic-styles><office:body><office:text xmlns="{T}" xmlns:ctx="{T}" xmlns:t="{T}"><ctx:table-of-content xmlns:text="{T}" text:name="Table > 1"><table-of-content-source text:outline-level="1"><table-of-content-entry-template text:outline-level="1" text:style-name="PIndex"><index-entry-link-start/><index-entry-text/><index-entry-tab-stop/><index-entry-page-number/><index-entry-link-end/></table-of-content-entry-template></table-of-content-source><index-body><p text:style-name="PIndex"><a xlink:href="#Target">Heading</a><tab/><a xlink:href="#Target">4</a></p></index-body></ctx:table-of-content><p>Body</p><h text:outline-level="1"><bookmark text:name="Target"/>Heading</h></office:text></office:body></office:document-content>"##
        );
        let styles = format!("<office:document-styles {NS}><office:automatic-styles><style:page-layout style:name=\"P\"><style:page-layout-properties/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"P\"/></office:master-styles></office:document-styles>");
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [
            ("mimetype", MIME.as_bytes()),
            ("content.xml", content.as_bytes()),
            ("styles.xml", styles.as_bytes()),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        let mut doc =
            RichDocument::decode(&zip.finish().unwrap().into_inner(), Format::Odt).unwrap();
        let projection = String::from_utf8(doc.rich_edit_projection().unwrap())
            .unwrap()
            .replacen("Body", "Body edited", 1);
        doc.apply_rich_edit_projection(projection.as_bytes(), (0, 0))
            .unwrap();
        let reopened =
            RichDocument::decode(&doc.encode(Format::Odt).unwrap(), Format::Odt).unwrap();
        let cache = reopened.state().tables_of_contents[0]
            .odt_cached
            .as_ref()
            .unwrap();
        let index = roxmltree::Document::parse(&cache.index_xml).unwrap();
        assert!(index.root_element().has_tag_name((T, "table-of-content")));
        assert_eq!(
            index.root_element().lookup_namespace_uri(Some("ctx")),
            Some(T)
        );
        assert_eq!(
            index.root_element().lookup_namespace_uri(Some("t")),
            Some(T)
        );
        assert_eq!(index.root_element().lookup_namespace_uri(None), Some(T));
        assert!(index.descendants().any(|n| n.has_tag_name((T, "p"))));
        assert!(index
            .descendants()
            .any(|n| n.has_tag_name((T, "a")) && n.text() == Some("4")));
        let style = roxmltree::Document::parse(&cache.automatic_styles).unwrap();
        assert!(style.root_element().has_tag_name((S, "style")));
        assert_eq!(attr(style.root_element(), S, "name"), Some("PIndex"));
        assert!(style.root_element().children().all(|n| !n.is_element()));
        assert!(reopened.state().blocks.iter().any(|b| matches!(b, Block::Paragraph(p) if p.runs.iter().map(|r| r.text.as_str()).collect::<String>() == "Body edited")));
    }
    #[test]
    fn external_odt_toc_cache_and_styles_survive_body_edit_and_update() {
        let content = format!(
            r##"<office:document-content {NS}><office:automatic-styles><style:style style:name="PIndex" style:family="paragraph"><style:paragraph-properties fo:margin-left="12pt"/></style:style><style:style style:name="PTitle" style:family="paragraph"><style:paragraph-properties fo:text-align="center"/></style:style></office:automatic-styles><office:body><office:text><text:table-of-content text:name="Table1" text:protected="true"><text:table-of-content-source text:outline-level="3" text:use-outline-level="true"><text:index-title-template>Contents</text:index-title-template><text:table-of-content-entry-template text:outline-level="1" text:style-name="PIndex"><text:index-entry-link-start/><text:index-entry-text/><text:index-entry-tab-stop/><text:index-entry-page-number/><text:index-entry-link-end/></text:table-of-content-entry-template></text:table-of-content-source><text:index-body><text:index-title text:name="Title1"><text:p text:style-name="PTitle">Contents</text:p></text:index-title><text:p text:style-name="PIndex"><text:a xlink:type="simple" xlink:href="#Target">Heading</text:a><text:tab/><text:a xlink:type="simple" xlink:href="#Target">7</text:a></text:p></text:index-body></text:table-of-content><text:p>Body</text:p><text:h text:outline-level="1"><text:bookmark-start text:name="Target"/>Heading<text:bookmark-end text:name="Target"/></text:h></office:text></office:body></office:document-content>"##
        );
        let styles = format!("<office:document-styles {NS}><office:automatic-styles><style:page-layout style:name=\"P\"><style:page-layout-properties/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"P\"/></office:master-styles></office:document-styles>");
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [
            ("mimetype", MIME.as_bytes()),
            ("content.xml", content.as_bytes()),
            ("styles.xml", styles.as_bytes()),
            ("custom/keep.bin", b"opaque".as_slice()),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        let mut doc =
            RichDocument::decode(&zip.finish().unwrap().into_inner(), Format::Odt).unwrap();
        let toc = doc.state().tables_of_contents[0].id;
        assert_eq!(doc.state().tables_of_contents[0].max_level, 2);
        assert!(
            doc.state().tables_of_contents[0]
                .odt_cached
                .as_ref()
                .unwrap()
                .has_pages
        );
        let projection = String::from_utf8(doc.rich_edit_projection().unwrap())
            .unwrap()
            .replacen("Body", "Body edited", 1);
        doc.apply_rich_edit_projection(projection.as_bytes(), (0, 0))
            .unwrap();
        let reopened =
            RichDocument::decode(&doc.encode(Format::Odt).unwrap(), Format::Odt).unwrap();
        let cache = reopened.state().tables_of_contents[0]
            .odt_cached
            .as_ref()
            .unwrap();
        assert!(cache.index_xml.contains(">7</text:a>"));
        assert!(cache.index_xml.contains("index-title"));
        assert!(cache.automatic_styles.contains("PIndex"));
        assert!(cache.automatic_styles.contains("PTitle"));
        assert_eq!(reopened.state().odt_parts["custom/keep.bin"], b"opaque");
        doc.update_toc(toc).unwrap();
        let updated = RichDocument::decode(&doc.encode(Format::Odt).unwrap(), Format::Odt).unwrap();
        let cache = updated.state().tables_of_contents[0]
            .odt_cached
            .as_ref()
            .unwrap();
        assert!(!cache.has_pages);
        assert!(cache.index_xml.contains("index-title"));
        assert!(cache.source_xml.contains("index-entry-page-number"));
        assert_eq!(updated.state().tables_of_contents[0].max_level, 2);
    }
    #[test]
    fn external_odt_links_and_bookmarks_survive_resave() {
        let content = format!(
            r##"<office:document-content xmlns:office="{O}" xmlns:text="{T}" xmlns:xlink="{XL}"><office:body><office:text><text:p><text:bookmark-start text:name="Target"/>Heading<text:bookmark-end text:name="Target"/></text:p><text:p><text:a xlink:type="simple" xlink:href="#Target">Jump</text:a> <text:a xlink:type="simple" xlink:href="https://example.org/">Visit</text:a></text:p></office:text></office:body></office:document-content>"##
        );
        let styles = format!("<office:document-styles {NS}><office:automatic-styles><style:page-layout style:name=\"P\"><style:page-layout-properties/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"P\"/></office:master-styles></office:document-styles>");
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [
            ("mimetype", MIME.as_bytes()),
            ("content.xml", content.as_bytes()),
            ("styles.xml", styles.as_bytes()),
            ("custom/keep.bin", b"opaque".as_slice()),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        let doc = RichDocument::decode(&zip.finish().unwrap().into_inner(), Format::Odt).unwrap();
        assert_eq!(doc.state().bookmarks[0].name, "Target");
        let Block::Paragraph(p) = &doc.state().blocks[1] else {
            panic!()
        };
        assert!(p.runs.iter().any(|r| r.link.as_deref() == Some("#Target")));
        assert!(p
            .runs
            .iter()
            .any(|r| r.link.as_deref() == Some("https://example.org/")));
        let reopened =
            RichDocument::decode(&doc.encode(Format::Odt).unwrap(), Format::Odt).unwrap();
        assert_eq!(reopened.state().bookmarks[0].name, "Target");
        assert_eq!(reopened.state().odt_parts["custom/keep.bin"], b"opaque");
    }
    fn paragraph(id: u64, text: &str) -> Paragraph {
        Paragraph {
            id,
            style: ParagraphStyle::default(),
            runs: vec![Run {
                text: text.into(),
                style: TextStyle::default(),
                link: None,
            }],
        }
    }
    #[test]
    fn external_odt_note_preserves_class_citation_and_text() {
        let content = format!(
            r#"<office:document-content xmlns:office="{O}" xmlns:text="{T}"><office:body><office:text><text:p><text:bookmark-start text:name="BodyRange"/>Hello<text:note text:id="ftn1" text:note-class="endnote"><text:note-citation>i</text:note-citation><text:note-body><text:p>External note</text:p></text:note-body></text:note><text:bookmark-end text:name="BodyRange"/></text:p></office:text></office:body></office:document-content>"#
        );
        let styles = format!("<office:document-styles {NS}><office:automatic-styles><style:page-layout style:name=\"P\"><style:page-layout-properties/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"P\"/></office:master-styles></office:document-styles>");
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [
            ("mimetype", MIME.as_bytes()),
            ("content.xml", content.as_bytes()),
            ("styles.xml", styles.as_bytes()),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        let doc = RichDocument::decode(&zip.finish().unwrap().into_inner(), Format::Odt).unwrap();
        let Block::Paragraph(body) = &doc.state().blocks[0] else { panic!() };
        let bookmark = &doc.state().bookmarks[0];
        assert_eq!((bookmark.start.paragraph,bookmark.end.paragraph),(body.id,body.id));
        assert_eq!((bookmark.start.offset,bookmark.end.offset),(0,5));
        assert_eq!(doc.state().footnotes[0].at.paragraph,body.id);
        assert!(doc.state().footnotes[0].endnote);
        assert_eq!(doc.state().footnotes[0].citation.as_deref(), Some("i"));
        assert_eq!(doc.state().footnotes[0].at.offset, 5);
        let reopened =
            RichDocument::decode(&doc.encode(Format::Odt).unwrap(), Format::Odt).unwrap();
        assert_eq!(reopened.state().footnotes[0].citation.as_deref(), Some("i"));
        assert_eq!(
            reopened.state().footnotes[0].paragraphs[0]
                .runs
                .iter()
                .map(|r| r.text.as_str())
                .collect::<String>(),
            "External note"
        );
    }
    #[test]
    fn external_odt_annotation_survives_edit_and_resave() {
        let content = format!(
            r#"<office:document-content xmlns:office="{O}" xmlns:text="{T}" xmlns:dc="{DC}"><office:body><office:text><text:p>Hello <office:annotation office:name="review"><dc:creator>Ada</dc:creator><dc:date>2026-01-02</dc:date><text:p>Review<text:s/>this</text:p></office:annotation>world<office:annotation-end office:name="review"/></text:p></office:text></office:body></office:document-content>"#
        );
        let styles = format!("<office:document-styles {NS}><office:automatic-styles><style:page-layout style:name=\"P\"><style:page-layout-properties/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"P\"/></office:master-styles></office:document-styles>");
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [
            ("mimetype", MIME.as_bytes()),
            ("content.xml", content.as_bytes()),
            ("styles.xml", styles.as_bytes()),
            ("custom/keep.bin", b"opaque".as_slice()),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        let mut doc =
            RichDocument::decode(&zip.finish().unwrap().into_inner(), Format::Odt).unwrap();
        assert_eq!(doc.state().comments[0].text, "Review this");
        assert_eq!(
            (
                doc.state().comments[0].start.offset,
                doc.state().comments[0].end.offset
            ),
            (6, 11)
        );
        let id = doc.state().comments[0].id;
        doc.edit_comment(id, "Updated".into(), false).unwrap();
        let reopened =
            RichDocument::decode(&doc.encode(Format::Odt).unwrap(), Format::Odt).unwrap();
        assert_eq!(reopened.state().comments[0].text, "Updated");
        assert_eq!(
            reopened.state().comments[0].date.as_deref(),
            Some("2026-01-02")
        );
        assert_eq!(reopened.state().odt_parts["custom/keep.bin"], b"opaque");
    }
    #[test]
    fn external_style_overlay_preserves_package_and_uses_namespace_aliases() {
        let content = format!("<o:document-content xmlns:o=\"{O}\" xmlns:t=\"{T}\"><o:body><o:text><t:p>External</t:p></o:text></o:body></o:document-content>");
        let styles = format!("<o:document-styles xmlns:o=\"{O}\" xmlns:s=\"{S}\" xmlns:f=\"{F}\"><o:automatic-styles><s:page-layout s:name=\"P\"><s:page-layout-properties f:margin=\"2cm\"/></s:page-layout></o:automatic-styles><o:master-styles><s:master-page s:name=\"Standard\" s:page-layout-name=\"P\"/></o:master-styles></o:document-styles>");
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [
            ("mimetype", MIME.as_bytes()),
            ("content.xml", content.as_bytes()),
            ("styles.xml", styles.as_bytes()),
            ("custom/data.bin", b"keep me".as_slice()),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        let input = zip.finish().unwrap().into_inner();
        let mut d = RichDocument::decode(&input, Format::Odt).unwrap();
        d.transact(|s| {
            s.sections[0].page.margin_left = 1200;
            let p = paragraph(s.next_id, "Page ");
            s.next_id += 1;
            let id = p.id;
            s.sections[0].header.push(p);
            let field_id = s.next_id;
            s.next_id += 1;
            s.fields.push(Field {
                id: field_id,
                at: Position {
                    paragraph: id,
                    offset: 5,
                },
                kind: FieldKind::PageNumber,
            });
            Ok(())
        })
        .unwrap();
        let bytes = d.encode(Format::Odt).unwrap();
        let reopened = RichDocument::decode(&bytes, Format::Odt).unwrap();
        assert_eq!(reopened.state().sections[0].page.margin_left, 1200);
        assert_eq!(reopened.state().fields.len(), 1);
        assert_eq!(reopened.state().odt_parts["custom/data.bin"], b"keep me");
    }
    #[test]
    fn retained_style_attributes_survive_rich_projection_and_save() {
        let mut s = State::default();
        let Block::Paragraph(p) = &mut s.blocks[0] else {
            panic!()
        };
        p.runs[0].text = "hello".into();
        p.runs[0]
            .style
            .odt_extra
            .insert("fo:language".into(), "en".into());
        p.style
            .odt_extra
            .insert("fo:line-height".into(), "120%".into());
        let bytes = encode(&s).unwrap();
        let mut d = RichDocument::decode(&bytes, Format::Odt).unwrap();
        let projection = d.rich_edit_projection().unwrap();
        d.apply_rich_edit_projection(&projection, (0, 0)).unwrap();
        let output = d.encode(Format::Odt).unwrap();
        let reopened = RichDocument::decode(&output, Format::Odt).unwrap();
        let Block::Paragraph(p) = &reopened.state().blocks[0] else {
            panic!()
        };
        assert_eq!(
            p.style.odt_extra.get("fo:line-height").map(String::as_str),
            Some("120%")
        );
        assert_eq!(
            p.runs[0]
                .style
                .odt_extra
                .get("fo:language")
                .map(String::as_str),
            Some("en")
        );
    }
    #[test]
    fn styled_list_table_image_page_and_header_round_trip() {
        let mut s = State::default();
        let Block::Paragraph(p) = &mut s.blocks[0] else {
            panic!()
        };
        p.runs[0].text = "Hello world".into();
        p.runs[0].style.bold = true;
        p.runs[0].style.color = Some(0x336699);
        p.style.alignment = Alignment::Center;
        s.sections[0].page.margin_top = 1000;
        let mut list = paragraph(2, "first");
        list.style.list = Some(ListMarker {
            id: 3,
            level: 0,
            numbered: true,
        });
        s.blocks.push(Block::Paragraph(list));
        let mut child = paragraph(4, "nested");
        child.style.list = Some(ListMarker {
            id: 5,
            level: 1,
            numbered: false,
        });
        s.blocks.push(Block::Paragraph(child));
        s.blocks.push(Block::Table(Table {
            column_widths_twips: Vec::new(),
            id: 6,
            rows: vec![vec![Cell {
                paragraphs: vec![paragraph(7, "cell")],
                row_span: 1,
                col_span: 1,
                border: None,
                fill: None,
            }]],
        }));
        s.blocks.push(Block::Image(Image {
            id: 8,
            mime: "image/png".into(),
            data: vec![137, 80, 78, 71, 13, 10, 26, 10, 0, 0],
            width_twips: 1440,
            height_twips: 720,
            alt: "picture".into(),
        }));
        s.sections[0].header.push(paragraph(9, "header"));
        s.next_id = 10;
        let bytes = encode(&s).unwrap();
        let decoded = decode(&bytes).unwrap();
        assert_eq!(decoded.blocks.len(), 5);
        let Block::Paragraph(p) = &decoded.blocks[0] else {
            panic!()
        };
        assert!(p.runs[0].style.bold);
        assert_eq!(p.runs[0].style.color, Some(0x336699));
        assert_eq!(p.style.alignment, Alignment::Center);
        let Block::Paragraph(child) = &decoded.blocks[2] else {
            panic!()
        };
        assert_eq!(child.style.list.as_ref().unwrap().level, 1);
        let Block::Table(table) = &decoded.blocks[3] else {
            panic!()
        };
        assert_eq!(table.rows[0][0].paragraphs[0].runs[0].text, "cell");
        let Block::Image(image) = &decoded.blocks[4] else {
            panic!()
        };
        assert_eq!(image.alt, "picture");
        assert_eq!(decoded.sections[0].page.margin_top, 1000);
        assert_eq!(decoded.sections[0].header[0].runs[0].text, "header");
        let reopened = decode(&encode(&decoded).unwrap()).unwrap();
        assert_eq!(reopened.blocks.len(), 5);
    }
}
