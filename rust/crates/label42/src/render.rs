//! Drawing one label. A single display list in millimetres (origin top-left, y down) feeds SVG, PDF and raster
//! output, so the preview, the PDF and the printer file show the same shapes. Text is drawn as glyph outlines of the
//! bundled fonts: no font on the printing machine can change the result.
use std::fmt::Write as _;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::Serialize;

use crate::design::{parse_color, parse_template, Align, Blend, Brush, Code, Element, Kind, LabelDocument, Part, Style, Text, VAlign};
pub(crate) use crate::geometry::{ellipse, rounded_rect, Seg};
use crate::geometry::{self, Matrix};
use crate::{encode_value, fonts, Barcode, Shape};

const PT: f64 = 25.4 / 72.0;
const LINE: f64 = 1.2;
const BLACK: [u8; 3] = [0, 0, 0];

pub(crate) type Rgb = [u8; 3];

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Fill {
    Color(Rgb),
    /// From (x1, y1) to (x2, y2) in the group's coordinates; stops are (offset, colour).
    Linear { x1: f64, y1: f64, x2: f64, y2: f64, stops: Vec<(f64, Rgb)> },
    Radial { cx: f64, cy: f64, r: f64, stops: Vec<(f64, Rgb)> },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    pub color: Rgb,
    pub width: f64,
    pub dash: Vec<f64>,
    pub round: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Paint {
    pub fill: Option<Fill>,
    pub stroke: Option<Line>,
}

impl Paint {
    pub fn fill(color: Rgb) -> Self {
        Self { fill: Some(Fill::Color(color)), stroke: None }
    }
    pub fn stroke(color: Rgb, width: f64) -> Self {
        Self { fill: None, stroke: Some(Line { color, width, dash: vec![], round: false }) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ImageData {
    Png(Vec<u8>),
    Jpeg(Vec<u8>),
    Svg(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Draw {
    Path { segs: Vec<Seg>, paint: Paint },
    Image { x: f64, y: f64, w: f64, h: f64, data: ImageData },
    /// `items` drawn only inside `segs` (pattern fills).
    Clip { segs: Vec<Seg>, items: Vec<Draw> },
}

/// Drawings of one element in its own box coordinates, placed by `matrix` and clipped to its box (`clip`) and to
/// another shape's outline in label coordinates (`outer`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Group {
    pub matrix: Matrix,
    pub clip: Option<[f64; 2]>,
    pub outer: Option<Vec<Seg>>,
    pub opacity: f64,
    pub blend: Blend,
    pub items: Vec<Draw>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picture {
    pub width: f64,
    pub height: f64,
    pub shape: Shape,
    pub corner: f64,
    pub bleed: f64,
    pub groups: Vec<Group>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProblemKind {
    MissingColumn,
    EmptyValue,
    InvalidCode,
    CodeTooSmall,
    TextOverflow,
    OutOfBounds,
    MissingGlyph,
    BadImage,
    BadCopies,
    /// Text runs into a picture, icon, mark or code.
    Overlap,
    /// A code printed in a colour too light for scanners.
    LowContrast,
    /// The text's font is not loaded yet (browser), so it is drawn in Noto Sans for now.
    FontNotLoaded,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub element: String,
    pub kind: ProblemKind,
    pub message: String,
}

/// Values one label is filled with.
pub(crate) struct Values<'a> {
    pub headers: &'a [String],
    pub row: Option<&'a [String]>,
    pub serial: &'a str,
}

impl Values<'_> {
    /// The template with columns and the serial number filled in; `Err` names the first missing column.
    pub fn resolve(&self, template: &str) -> Result<String, String> {
        let mut out = String::new();
        for part in parse_template(template) {
            match part {
                Part::Literal(text) => out.push_str(&text),
                Part::Serial => out.push_str(self.serial),
                Part::Column(name) => {
                    let index = self.headers.iter().position(|h| h.trim() == name).ok_or_else(|| name.clone())?;
                    out.push_str(self.row.and_then(|r| r.get(index)).map(String::as_str).unwrap_or(""));
                }
            }
        }
        Ok(out)
    }
}

/// The text each element shows for these values (for caching checks: equal values draw equal labels).
pub(crate) fn resolved_contents(doc: &LabelDocument, fill: &Values) -> Vec<Result<String, String>> {
    doc.elements
        .iter()
        .map(|e| match &e.kind {
            Kind::Text(t) => fill.resolve(&t.content),
            Kind::Code(c) => fill.resolve(&c.content),
            _ => Ok(String::new()),
        })
        .collect()
}

/// What an element is for the overlap check.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Text,
    /// Pictures, icons, marks and codes: text must keep clear of them.
    Art,
    /// Shapes and lines: text may sit on them.
    Decor,
}

/// (element index, role, ink boxes in label coordinates, element box area). Text has one box per letter outline,
/// so curved or ragged lines are judged by their letters rather than the rectangle around them.
type Ink = (usize, Role, Vec<(f64, f64, f64, f64)>, f64);

pub(crate) fn picture(doc: &LabelDocument, fill: &Values) -> (Picture, Vec<Issue>) {
    let mut groups = vec![];
    let mut issues = vec![];
    let (lw, lh) = (doc.label.width, doc.label.height);
    // Ink boxes in label coordinates for the overlap check: (element index, role, box, element area).
    let mut inks: Vec<Ink> = vec![];
    for (index, element) in doc.elements.iter().enumerate().filter(|(_, e)| !e.hidden) {
        let mut issue = |kind, message: String| issues.push(Issue { element: element.id.clone(), kind, message });
        let content = matches!(element.kind, Kind::Text(_) | Kind::Code(_) | Kind::Mark { .. });
        let (bx, by, bw, bh) = bounds(element);
        if content && (bx < -0.1 || by < -0.1 || bx + bw > lw + 0.1 || by + bh > lh + 0.1) {
            issue(ProblemKind::OutOfBounds, format!("{} goes past the edge of the label.", label_of(element)));
        }
        let (w, h) = (element.width, element.height);
        let style = &element.style;
        let items = match &element.kind {
            Kind::Text(t) => match fill.resolve(&t.content) {
                Err(column) => {
                    issue(ProblemKind::MissingColumn, format!("The list has no column “{column}”."));
                    vec![]
                }
                Ok(text) => {
                    let (items, problem) = layout_text(t, style, &text, w, h);
                    if let Some((kind, message)) = problem {
                        issue(kind, message);
                    }
                    items
                }
            },
            Kind::Code(c) => match fill.resolve(&c.content) {
                Err(column) => {
                    issue(ProblemKind::MissingColumn, format!("The list has no column “{column}”."));
                    vec![]
                }
                Ok(value) if value.trim().is_empty() => {
                    issue(ProblemKind::EmptyValue, format!("{} has no value.", label_of(element)));
                    vec![]
                }
                Ok(value) => {
                    let color = solid(style.fill.as_ref()).unwrap_or(BLACK);
                    if luminance(color) > 110.0 {
                        issue(ProblemKind::LowContrast, format!("{} is too light for scanners; print it dark.", label_of(element)));
                    }
                    match layout_code(c, &value, w, h, color) {
                        Ok(items) => items,
                        Err((kind, message)) => {
                            issue(kind, message);
                            vec![]
                        }
                    }
                }
            },
            Kind::Image(image) => match decode_image(image) {
                Ok((data, iw, ih)) => vec![fit_image(data, iw, ih, w, h)],
                Err(message) => {
                    issue(ProblemKind::BadImage, message);
                    vec![]
                }
            },
            Kind::Mark { symbol } => match crate::symbols().iter().find(|s| s.id == symbol) {
                Some(s) => match svg_size(s.svg) {
                    Ok((iw, ih)) => vec![fit_image(ImageData::Svg(s.svg.to_owned()), iw, ih, w, h)],
                    Err(message) => {
                        issue(ProblemKind::BadImage, message);
                        vec![]
                    }
                },
                None => vec![],
            },
            Kind::Icon { icon, weight } => icon_draws(icon, *weight, style, w, h),
            Kind::Line { stroke } => line_draws(*stroke, style, w, h),
            _ => shape_draws(element),
        };
        if items.is_empty() {
            continue;
        }
        let matrix = matrix(element);
        // Round and oval stickers: the box can sit inside the label's square while letters reach past the curve.
        let out_of_box = content && (bx < -0.1 || by < -0.1 || bx + bw > lw + 0.1 || by + bh > lh + 0.1);
        if content && !out_of_box && !doc.label.shape.is_rectangle() && past_ellipse(&items, &matrix, lw, lh) {
            issues.push(Issue {
                element: element.id.clone(),
                kind: ProblemKind::OutOfBounds,
                message: format!("{} goes past the round edge of the label.", label_of(element)),
            });
        }
        let role = match element.kind {
            Kind::Text(_) => Role::Text,
            Kind::Image(_) | Kind::Mark { .. } | Kind::Icon { .. } | Kind::Code(_) | Kind::Path { .. } => Role::Art,
            _ => Role::Decor,
        };
        if role == Role::Text {
            let boxes = letter_boxes(&items, &matrix);
            if !boxes.is_empty() {
                inks.push((index, role, boxes, w * h));
            }
        } else if role != Role::Decor {
            if let Some(ink) = ink_extent(&items, &matrix) {
                inks.push((index, role, vec![ink], w * h));
            }
        }
        let clip = matches!(element.kind, Kind::Text(_)).then_some([w, h]);
        let outer = (!element.clip.is_empty())
            .then(|| doc.elements.iter().find(|t| t.id == element.clip))
            .flatten()
            .and_then(|target| shape_outline(target, 0.0).map(|segs| geometry::transform(&segs, &self::matrix(target))));
        groups.push(Group { matrix, clip, outer, opacity: style.opacity(), blend: style.blend, items });
    }
    overlaps(doc, &inks, &mut issues);
    let picture =
        Picture { width: lw, height: lh, shape: doc.label.shape, corner: doc.label.corner_radius, bleed: doc.label.bleed, groups };
    (picture, issues)
}

/// Text whose letters run into a picture, icon, drawing, mark or code. One whose box covers most of the label is a
/// background and is not counted.
fn overlaps(doc: &LabelDocument, inks: &[Ink], issues: &mut Vec<Issue>) {
    let area = doc.label.width * doc.label.height;
    for (ti, role, letters, _) in inks {
        if *role != Role::Text {
            continue;
        }
        for (ai, other, art, size) in inks {
            if *other != Role::Art || *size > area * 0.6 {
                continue;
            }
            let gap = 0.2;
            let a = art[0];
            let hit = letters.iter().any(|t| t.0 + gap < a.0 + a.2 && a.0 + gap < t.0 + t.2 && t.1 + gap < a.1 + a.3 && a.1 + gap < t.1 + t.3);
            if hit {
                let text = &doc.elements[*ti];
                let art = &doc.elements[*ai];
                issues.push(Issue {
                    element: text.id.clone(),
                    kind: ProblemKind::Overlap,
                    message: format!("{} runs into {}.", label_of(text), label_of(art).to_lowercase_first()),
                });
                break;
            }
        }
    }
}

trait LowerFirst {
    fn to_lowercase_first(&self) -> String;
}

impl LowerFirst for String {
    fn to_lowercase_first(&self) -> String {
        if self.starts_with('“') {
            return self.clone();
        }
        let mut c = self.chars();
        match c.next() {
            Some(f) => f.to_lowercase().chain(c).collect(),
            None => String::new(),
        }
    }
}

/// Whether any outline point of the drawings lies outside the ellipse inscribed in the label (0.1 mm tolerance).
fn past_ellipse(items: &[Draw], m: &Matrix, w: f64, h: f64) -> bool {
    let (a, b) = (w / 2.0 + 0.1, h / 2.0 + 0.1);
    let outside = |x: f64, y: f64| {
        let (dx, dy) = ((x - w / 2.0) / a, (y - h / 2.0) / b);
        dx * dx + dy * dy > 1.0
    };
    let mut segs = vec![];
    for item in items {
        match item {
            Draw::Path { segs: s, .. } | Draw::Clip { segs: s, .. } => segs.extend_from_slice(s),
            Draw::Image { x, y, w, h, .. } => segs.extend(geometry::rect(*x, *y, *w, *h)),
        }
    }
    geometry::transform(&segs, m).iter().any(|s| match *s {
        Seg::M(x, y) | Seg::L(x, y) => outside(x, y),
        // Control points lie outside the curve itself; the end point decides.
        Seg::C(_, _, _, _, x, y) => outside(x, y),
        Seg::Z => false,
    })
}

/// Boxes around each outline (subpath) of the drawings, in label coordinates.
fn letter_boxes(items: &[Draw], m: &Matrix) -> Vec<(f64, f64, f64, f64)> {
    let mut out = vec![];
    for item in items {
        if let Draw::Path { segs, .. } = item {
            let segs = geometry::transform(segs, m);
            let mut start = 0;
            for i in 1..=segs.len() {
                if i == segs.len() || matches!(segs[i], Seg::M(..)) {
                    out.extend(geometry::extent(&segs[start..i]));
                    start = i;
                }
            }
        }
    }
    out
}

/// Where the drawings put ink, in label coordinates.
fn ink_extent(items: &[Draw], m: &Matrix) -> Option<(f64, f64, f64, f64)> {
    let mut segs = vec![];
    fn collect(items: &[Draw], segs: &mut Vec<Seg>) {
        for item in items {
            match item {
                Draw::Path { segs: s, .. } => segs.extend_from_slice(s),
                Draw::Image { x, y, w, h, .. } => segs.extend(geometry::rect(*x, *y, *w, *h)),
                Draw::Clip { segs: s, .. } => segs.extend_from_slice(s),
            }
        }
    }
    collect(items, &mut segs);
    geometry::extent(&geometry::transform(&segs, m))
}

fn label_of(element: &Element) -> String {
    if !element.name.is_empty() {
        return format!("“{}”", element.name);
    }
    match &element.kind {
        Kind::Text(_) => "The text".into(),
        Kind::Code(c) => format!("The {} code", c.format.name()),
        Kind::Image(_) => "The picture".into(),
        Kind::Mark { .. } => "The mark".into(),
        Kind::Icon { .. } => "The icon".into(),
        Kind::Path { .. } => "The drawing".into(),
        _ => "The shape".into(),
    }
}

/// Box on the label after rotation (the axis-aligned box around the turned element).
pub(crate) fn bounds(e: &Element) -> (f64, f64, f64, f64) {
    let corners = geometry::transform(&geometry::rect(0.0, 0.0, e.width, e.height), &matrix(e));
    geometry::extent(&corners).unwrap_or((e.x, e.y, e.width, e.height))
}

fn matrix(e: &Element) -> Matrix {
    let r = e.rotation.rem_euclid(360.0);
    // Quarter turns exactly, so straight elements stay on whole hundredths.
    let (sin, cos) = if r == 0.0 {
        (0.0, 1.0)
    } else if r == 90.0 {
        (1.0, 0.0)
    } else if r == 180.0 {
        (0.0, -1.0)
    } else if r == 270.0 {
        (-1.0, 0.0)
    } else {
        r.to_radians().sin_cos()
    };
    let (hw, hh) = (e.width / 2.0, e.height / 2.0);
    let (cx, cy) = (e.x + hw, e.y + hh);
    [cos, sin, -sin, cos, cx - (cos * hw - sin * hh), cy - (sin * hw + cos * hh)]
}

pub(crate) fn outline(shape: Shape, w: f64, h: f64, corner: f64) -> Vec<Seg> {
    match shape {
        Shape::Rectangle => rounded_rect(0.0, 0.0, w, h, corner),
        Shape::Round | Shape::Oval => ellipse(0.0, 0.0, w, h),
    }
}

/// The label outline grown by `by` mm on every side (bleed).
pub(crate) fn outline_grown(shape: Shape, w: f64, h: f64, corner: f64, by: f64) -> Vec<Seg> {
    match shape {
        Shape::Rectangle => rounded_rect(-by, -by, w + 2.0 * by, h + 2.0 * by, if corner > 0.0 { corner + by } else { 0.0 }),
        Shape::Round | Shape::Oval => ellipse(-by, -by, w + 2.0 * by, h + 2.0 * by),
    }
}

// ---------------------------------------------------------------- style

fn rgb(color: &str) -> Rgb {
    parse_color(color).unwrap_or(BLACK)
}

fn luminance(c: Rgb) -> f64 {
    0.299 * f64::from(c[0]) + 0.587 * f64::from(c[1]) + 0.114 * f64::from(c[2])
}

/// The colour of a solid brush (or the first colour of a gradient or pattern, for things that take one colour).
fn solid(brush: Option<&Brush>) -> Option<Rgb> {
    match brush? {
        Brush::None => None,
        Brush::Solid { color } => Some(rgb(color)),
        Brush::Linear { stops, .. } | Brush::Radial { stops } => stops.first().map(|s| rgb(&s.color)),
        Brush::Pattern { color, .. } => Some(rgb(color)),
    }
}

/// Drawings filling `segs` with `brush`; `(w, h)` is the box gradients and patterns span.
fn brush_draws(brush: &Brush, segs: Vec<Seg>, w: f64, h: f64) -> Vec<Draw> {
    let stops = |stops: &[crate::design::Stop]| stops.iter().map(|s| (s.offset, rgb(&s.color))).collect::<Vec<_>>();
    match brush {
        Brush::None => vec![],
        Brush::Solid { color } => vec![Draw::Path { segs, paint: Paint::fill(rgb(color)) }],
        Brush::Linear { stops: s, angle } => {
            let (sin, cos) = angle.to_radians().sin_cos();
            let half = (w * cos.abs() + h * sin.abs()) / 2.0;
            let (cx, cy) = (w / 2.0, h / 2.0);
            let fill = Fill::Linear { x1: cx - half * cos, y1: cy - half * sin, x2: cx + half * cos, y2: cy + half * sin, stops: stops(s) };
            vec![Draw::Path { segs, paint: Paint { fill: Some(fill), stroke: None } }]
        }
        Brush::Radial { stops: s } => {
            let fill = Fill::Radial { cx: w / 2.0, cy: h / 2.0, r: w.max(h) / 2.0, stops: stops(s) };
            vec![Draw::Path { segs, paint: Paint { fill: Some(fill), stroke: None } }]
        }
        Brush::Pattern { pattern, color, background, size, angle } => {
            let mut out = vec![];
            if let Some(b) = background {
                out.push(Draw::Path { segs: segs.clone(), paint: Paint::fill(rgb(b)) });
            }
            let (x, y, bw, bh) = geometry::extent(&segs).unwrap_or((0.0, 0.0, w, h));
            let (marks, line) = geometry::pattern(*pattern, x, y, bw, bh, *size, *angle);
            if !marks.is_empty() {
                let paint = if line > 0.0 { Paint::stroke(rgb(color), line) } else { Paint::fill(rgb(color)) };
                out.push(Draw::Clip { segs, items: vec![Draw::Path { segs: marks, paint }] });
            }
            out
        }
    }
}

fn line_of(stroke: &crate::design::Stroke) -> Option<Line> {
    (stroke.width > 0.0).then(|| Line { color: rgb(&stroke.color), width: stroke.width, dash: stroke.dash.clone(), round: stroke.round })
}

/// The element's outline in its box, grown inward by `inset` mm (shapes only).
pub(crate) fn shape_outline(e: &Element, inset: f64) -> Option<Vec<Seg>> {
    let (w, h) = (e.width - 2.0 * inset, e.height - 2.0 * inset);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let (x, y) = (inset, inset);
    Some(match &e.kind {
        Kind::Rect { radius, .. } => rounded_rect(x, y, w, h, (radius - inset).max(0.0)),
        Kind::Ellipse { .. } => ellipse(x, y, w, h),
        Kind::Polygon { sides } => geometry::polygon(x, y, w, h, *sides),
        Kind::Star { points, inner } => geometry::star(x, y, w, h, *points, *inner),
        Kind::Scallop { bumps, depth } => geometry::scallop(x, y, w, h, *bumps, *depth),
        Kind::Tag { notch, hole } => geometry::tag(x, y, w, h, (notch - inset * 0.41).max(0.0), if inset > 0.0 { 0.0 } else { *hole }),
        Kind::Path { d, view } => {
            let segs = geometry::parse_path(d).ok()?;
            let m = [w / view[0], 0.0, 0.0, h / view[1], x, y];
            geometry::transform(&segs, &m)
        }
        _ => return None,
    })
}

/// Fill, outline and double outline of a shape. Classic rectangles and ovals keep their `fill`/`stroke` fields
/// unless the style sets a fill or line.
fn shape_draws(e: &Element) -> Vec<Draw> {
    let (legacy_fill, legacy_stroke) = match e.kind {
        Kind::Rect { stroke, fill, .. } | Kind::Ellipse { stroke, fill } => {
            (fill.then(|| Brush::solid("#000000")), (!fill).then_some(stroke))
        }
        // New shapes: a thin black outline until they get a fill or a line of their own.
        _ => (None, e.style.fill.is_none().then_some(0.3)),
    };
    let brush = e.style.fill.clone().or(legacy_fill);
    let line = match &e.style.stroke {
        Some(s) => line_of(s),
        None => legacy_stroke.filter(|w| *w > 0.0).map(|width| Line { color: BLACK, width, dash: vec![], round: false }),
    };
    let double = e.style.stroke.as_ref().map_or(0.0, |s| s.double);
    let free = matches!(e.kind, Kind::Path { .. });
    let mut out = vec![];
    if let Some(brush) = &brush {
        if let Some(segs) = shape_outline(e, 0.0) {
            out.extend(brush_draws(brush, segs, e.width, e.height));
        }
    }
    if let Some(line) = line {
        // Lines stay inside the box (a pen path keeps its line centred on the drawing).
        let inset = if free { 0.0 } else { line.width / 2.0 };
        if let Some(segs) = shape_outline(e, inset) {
            out.push(Draw::Path { segs, paint: Paint { fill: None, stroke: Some(line.clone()) } });
        }
        if double > 0.0 && !free {
            if let Some(segs) = shape_outline(e, inset + line.width + double) {
                out.push(Draw::Path { segs, paint: Paint { fill: None, stroke: Some(line) } });
            }
        }
    }
    out
}

fn line_draws(legacy: f64, style: &Style, w: f64, h: f64) -> Vec<Draw> {
    let line = match &style.stroke {
        Some(s) => line_of(s),
        None => (legacy > 0.0).then(|| Line { color: BLACK, width: legacy, dash: vec![], round: false }),
    };
    let Some(line) = line else { return vec![] };
    let double = style.stroke.as_ref().map_or(0.0, |s| s.double);
    if double <= 0.0 {
        return vec![Draw::Path { segs: vec![Seg::M(0.0, 0.0), Seg::L(w, h)], paint: Paint { fill: None, stroke: Some(line) } }];
    }
    let len = (w * w + h * h).sqrt().max(1e-9);
    let off = (line.width + double) / 2.0;
    let (nx, ny) = (-h / len * off, w / len * off);
    [1.0, -1.0]
        .iter()
        .map(|k| Draw::Path {
            segs: vec![Seg::M(nx * k, ny * k), Seg::L(w + nx * k, h + ny * k)],
            paint: Paint { fill: None, stroke: Some(line.clone()) },
        })
        .collect()
}

/// An icon centred in its box at the largest square size, drawn with round lines.
fn icon_draws(id: &str, weight: f64, style: &Style, w: f64, h: f64) -> Vec<Draw> {
    let Some(segs) = crate::icons::segments(id) else { return vec![] };
    let s = w.min(h) / 24.0;
    let m = [s, 0.0, 0.0, s, (w - 24.0 * s) / 2.0, (h - 24.0 * s) / 2.0];
    let color = style.stroke.as_ref().map(|l| rgb(&l.color)).or_else(|| solid(style.fill.as_ref())).unwrap_or(BLACK);
    vec![Draw::Path {
        segs: geometry::transform(segs, &m),
        paint: Paint { fill: None, stroke: Some(Line { color, width: weight * s, dash: vec![], round: true }) },
    }]
}

// ---------------------------------------------------------------- text

/// A font as text layout uses it.
pub(crate) struct Font {
    face: &'static ttf_parser::Face<'static>,
    /// Extra advance per letter in ems.
    tracking: f64,
    fake_bold: bool,
}

impl Font {
    pub fn new(id: &str, bold: bool, tracking: f64) -> Self {
        let (face, fake_bold) = fonts::face(if id.is_empty() { fonts::DEFAULT } else { id }, bold);
        Self { face, tracking: tracking / 1000.0, fake_bold }
    }

    pub fn plain() -> Self {
        Self::new("", false, 0.0)
    }

    fn upem(&self) -> f64 {
        f64::from(self.face.units_per_em())
    }

    /// Width in ems of one line; letters the font lacks come from the fallback for their script.
    pub fn measure(&self, text: &str) -> f64 {
        let (glyphs, _) = crate::scripts::line_glyphs(self.face, text);
        let advances = glyphs.iter().map(|g| g.advance).sum::<f64>() + self.tracking * glyphs.len().saturating_sub(1) as f64;
        // Script and italic faces draw past the advance box (a final swash, a leading overhang): count that ink too,
        // so fitted text is never clipped by the text box.
        let ink = |g: &crate::scripts::Glyph| g.face.glyph_bounding_box(g.id);
        let right = glyphs.last().and_then(|g| ink(g).map(|b| (f64::from(b.x_max) * g.unit + g.dx - g.advance).max(0.0))).unwrap_or(0.0);
        let left = glyphs.first().and_then(|g| ink(g).map(|b| (-(f64::from(b.x_min) * g.unit + g.dx)).max(0.0))).unwrap_or(0.0);
        advances + right + left
    }

    pub(crate) fn ascent(&self) -> f64 {
        f64::from(self.face.ascender()) / self.upem()
    }

    pub(crate) fn descent(&self) -> f64 {
        f64::from(self.face.descender()) / self.upem()
    }

    /// Lines of `text` no wider than `width` ems where words allow.
    fn wrap(&self, text: &str, width: f64, wrap: bool) -> Vec<String> {
        let mut lines = vec![];
        for paragraph in text.split('\n') {
            let paragraph = paragraph.trim_end_matches('\r');
            if !wrap {
                lines.push(paragraph.to_owned());
                continue;
            }
            let mut line = String::new();
            for word in paragraph.split(' ') {
                // Chinese and Japanese break between characters as well as at spaces.
                let mut parts: Vec<String> = vec![];
                for c in word.chars() {
                    match parts.last_mut() {
                        Some(p) if !p.chars().last().is_some_and(|prev| crate::scripts::breaks_between(prev, c)) => p.push(c),
                        _ => parts.push(c.to_string()),
                    }
                }
                if parts.is_empty() {
                    parts.push(String::new());
                }
                for (i, part) in parts.into_iter().enumerate() {
                    let gap = if i == 0 { " " } else { "" };
                    let candidate = if line.is_empty() { part.clone() } else { format!("{line}{gap}{part}") };
                    if !line.is_empty() && self.measure(&candidate) > width + 1e-9 {
                        lines.push(std::mem::replace(&mut line, part));
                    } else {
                        line = candidate;
                    }
                }
            }
            lines.push(line);
        }
        lines
    }

    /// Glyph outlines of `line`, each placed by `place(x_em)`: the matrix taking glyph space (mm, y down, origin on
    /// the baseline at the glyph's left) to the box. Returns a character the font lacks.
    fn outline(&self, line: &str, em: f64, segs: &mut Vec<Seg>, mut place: impl FnMut(f64, f64) -> Matrix) -> Option<char> {
        struct Builder<'a> {
            segs: &'a mut Vec<Seg>,
            m: Matrix,
            k: f64,
            dx: f64,
            dy: f64,
            last: (f64, f64),
        }
        impl Builder<'_> {
            fn p(&self, x: f32, y: f32) -> (f64, f64) {
                geometry::apply(&self.m, f64::from(x) * self.k + self.dx, -f64::from(y) * self.k - self.dy)
            }
        }
        impl ttf_parser::OutlineBuilder for Builder<'_> {
            fn move_to(&mut self, x: f32, y: f32) {
                let p = self.p(x, y);
                self.segs.push(Seg::M(p.0, p.1));
                self.last = p;
            }
            fn line_to(&mut self, x: f32, y: f32) {
                let p = self.p(x, y);
                self.segs.push(Seg::L(p.0, p.1));
                self.last = p;
            }
            fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
                let (a, b) = self.last;
                let (c1, d1) = self.p(x1, y1);
                let (e, f) = self.p(x, y);
                self.segs.push(Seg::C(a + (c1 - a) * 2.0 / 3.0, b + (d1 - b) * 2.0 / 3.0, e + (c1 - e) * 2.0 / 3.0, f + (d1 - f) * 2.0 / 3.0, e, f));
                self.last = (e, f);
            }
            fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
                let a = self.p(x1, y1);
                let b = self.p(x2, y2);
                let c = self.p(x, y);
                self.segs.push(Seg::C(a.0, a.1, b.0, b.1, c.0, c.1));
                self.last = c;
            }
            fn close(&mut self) {
                self.segs.push(Seg::Z);
            }
        }
        let (glyphs, missing) = crate::scripts::line_glyphs(self.face, line);
        let mut x = 0.0;
        for g in glyphs {
            let m = place(x, g.advance);
            let mut b = Builder { segs, m, k: em * g.unit, dx: g.dx * em, dy: g.dy * em, last: (m[4], m[5]) };
            g.face.outline_glyph(g.id, &mut b);
            x += g.advance + self.tracking;
        }
        missing
    }
}

pub(crate) struct TextFit {
    pub size: f64,
    pub lines: Vec<String>,
    pub fits: bool,
}

/// The largest size from `size` down to `min` (in 0.5 pt steps) at which the text fits `w` × `h` mm.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fit_text_in(font: &Font, text: &str, size: f64, min: f64, w: f64, h: f64, wrap_lines: bool, line: f64) -> TextFit {
    let mut size = size.max(min);
    loop {
        let em = size * PT;
        let lines = font.wrap(text, w / em, wrap_lines);
        let widest = lines.iter().map(|l| font.measure(l)).fold(0.0, f64::max) * em;
        let fits = widest <= w + 1e-6 && lines.len() as f64 * em * line <= h + 1e-6;
        if fits || size <= min + 1e-9 {
            return TextFit { size, lines, fits };
        }
        size = (size - 0.5).max(min);
    }
}

pub(crate) fn fit_text(text: &str, size: f64, min: f64, w: f64, h: f64, wrap_lines: bool) -> TextFit {
    fit_text_in(&Font::plain(), text, size, min, w, h, wrap_lines, LINE)
}

fn layout_text(t: &Text, style: &Style, text: &str, w: f64, h: f64) -> (Vec<Draw>, Option<(ProblemKind, String)>) {
    if text.is_empty() {
        return (vec![], None);
    }
    let text = if t.caps { text.to_uppercase() } else { text.to_owned() };
    let font = Font::new(&t.font, t.bold, t.tracking);
    let pending = !t.font.is_empty() && !fonts::is_loaded(&t.font);
    let (segs, size, fits, missing) = if t.arc != 0.0 { arc_text(&font, t, &text, w, h) } else { straight_text(&font, t, &text, w, h) };
    let mut problem = (!fits).then(|| {
        (ProblemKind::TextOverflow, format!("“{}” does not fit even at {} pt.", short(&text), fmt_num(t.min_size)))
    });
    if let (Some(c), None) = (missing, &problem) {
        problem = Some((ProblemKind::MissingGlyph, match crate::scripts::script_of(c) {
            Some(s) => format!("No font for {} text is available (“{c}”).", s.name),
            None => format!("The label font has no “{c}”."),
        }));
    }
    if pending && problem.is_none() {
        problem = Some((ProblemKind::FontNotLoaded, format!("The font {} is still loading.", fonts::find(&t.font).map_or("", |f| f.name))));
    }
    if segs.is_empty() {
        return (vec![], problem);
    }
    let brush = style.fill.clone().unwrap_or_else(|| Brush::solid("#000000"));
    let mut items = brush_draws(&brush, segs.clone(), w, h);
    if font.fake_bold {
        // Thicken the letters with an outline in the text colour.
        let color = solid(Some(&brush)).unwrap_or(BLACK);
        let width = size * PT * 0.045;
        items.push(Draw::Path { segs, paint: Paint { fill: None, stroke: Some(Line { color, width, dash: vec![], round: true }) } });
    }
    (items, problem)
}

/// Lines in the box: (outlines, size used, fits, missing character).
fn straight_text(font: &Font, t: &Text, text: &str, w: f64, h: f64) -> (Vec<Seg>, f64, bool, Option<char>) {
    let line = t.line_height.unwrap_or(LINE);
    let fit = fit_text_in(font, text, t.size, t.min_size, w, h, t.wrap, line);
    let em = fit.size * PT;
    let baseline_in_line = (line - (font.ascent() - font.descent())) / 2.0 + font.ascent();
    let block = fit.lines.len() as f64 * em * line;
    let top = match t.valign {
        VAlign::Top => 0.0,
        VAlign::Middle => (h - block) / 2.0,
        VAlign::Bottom => h - block,
    }
    .max(if fit.fits { f64::NEG_INFINITY } else { 0.0 });
    let mut segs = vec![];
    let mut missing = None;
    for (i, text_line) in fit.lines.iter().enumerate() {
        let width = font.measure(text_line) * em;
        let x0 = match t.align {
            Align::Left => 0.0,
            Align::Center => (w - width) / 2.0,
            Align::Right => w - width,
        };
        let baseline = top + (i as f64 * line + baseline_in_line) * em;
        if let Some(c) = font.outline(text_line, em, &mut segs, |x, _| [1.0, 0.0, 0.0, 1.0, x0 + x * em, baseline]) {
            missing.get_or_insert(c);
        }
    }
    (segs, fit.size, fit.fits, missing)
}

/// One line along a circle of radius `t.arc`, centred in the box: positive arches over the top, negative sags
/// along the bottom. Shrinks down to `min_size` until the letters stay inside the box and within 300°.
fn arc_text(font: &Font, t: &Text, text: &str, w: f64, h: f64) -> (Vec<Seg>, f64, bool, Option<char>) {
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let r = t.arc.abs();
    let up = t.arc > 0.0;
    let mut size = t.size.max(t.min_size);
    loop {
        let em = size * PT;
        let total = font.measure(&text) * em;
        let mut segs = vec![];
        let missing = if up {
            // Baselines on the circle; the apex letter's top touches the box top.
            let (cx, cy) = (w / 2.0, font.ascent() * em + r);
            font.outline(&text, em, &mut segs, |x, adv| {
                let s = x * em + adv * em / 2.0;
                let theta = (s - total / 2.0) / r;
                let (sin, cos) = theta.sin_cos();
                let (px, py) = (cx + r * sin, cy - r * cos);
                // Glyph space: origin on the baseline at the glyph's left; rotate around its centre.
                let o = -adv * em / 2.0;
                [cos, sin, -sin, cos, px + cos * o, py + sin * o]
            })
        } else {
            let (cx, cy) = (w / 2.0, h + font.descent() * em - r);
            font.outline(&text, em, &mut segs, |x, adv| {
                let s = x * em + adv * em / 2.0;
                let psi = (s - total / 2.0) / r;
                let (sin, cos) = psi.sin_cos();
                let (px, py) = (cx + r * sin, cy + r * cos);
                let o = -adv * em / 2.0;
                [cos, -sin, sin, cos, px + cos * o, py - sin * o]
            })
        };
        let inside = geometry::extent(&segs).is_none_or(|(x, y, ew, eh)| x >= -1e-6 && y >= -1e-6 && x + ew <= w + 1e-6 && y + eh <= h + 1e-6);
        let fits = inside && total / r <= 300f64.to_radians();
        if fits || size <= t.min_size + 1e-9 {
            return (segs, size, fits, missing);
        }
        size = (size - 0.5).max(t.min_size);
    }
}

fn short(text: &str) -> String {
    let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 40 {
        format!("{}…", one.chars().take(39).collect::<String>())
    } else {
        one
    }
}

pub(crate) fn fmt_num(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

// ---------------------------------------------------------------- codes

fn layout_code(c: &Code, value: &str, w: f64, h: f64, color: Rgb) -> Result<Vec<Draw>, (ProblemKind, String)> {
    let barcode = Barcode::new(c.format, value).map_err(|e| (ProblemKind::InvalidCode, format!("{}: {e}", c.format.name())))?;
    let (_, caption) = encode_value(c.format, value).map_err(|e| (ProblemKind::InvalidCode, e))?;
    let quiet = c.format.quiet_zone();
    let (mw, mh) = (barcode.matrix.getWidth(), barcode.matrix.getHeight());
    let min = c.format.min_module();
    let mut segs = vec![];
    let mut items = vec![];
    if c.format.is_linear() {
        let columns = f64::from(mw + 2 * quiet);
        let module = w / columns;
        if module + 1e-9 < min {
            return Err((
                ProblemKind::CodeTooSmall,
                format!("The {} code needs a box at least {} mm wide for this value.", c.format.name(), fmt_num((columns * min * 10.0).ceil() / 10.0)),
            ));
        }
        let caption_h = if c.caption && !caption.is_empty() { (h * 0.28).min(3.2) } else { 0.0 };
        let bars = h - caption_h;
        if bars < 3.0 {
            return Err((ProblemKind::CodeTooSmall, format!("The {} code needs a box at least {} mm high.", c.format.name(), fmt_num(3.0 + caption_h))));
        }
        barcode.runs(|col, row, length| {
            if row == 0 {
                let x = f64::from(col + quiet) * module;
                segs.extend(geometry::rect(x, 0.0, f64::from(length) * module, bars));
            }
        });
        if caption_h > 0.0 {
            let font = Font::plain();
            let fit = fit_text(&caption, caption_h / LINE / PT, 4.0, w, caption_h, false);
            let em = fit.size * PT;
            let width = font.measure(&caption) * em;
            let baseline = (bars + (caption_h - em * LINE) / 2.0 + em * font.ascent()).min(h);
            let x0 = (w - width) / 2.0;
            let mut text = vec![];
            font.outline(&caption, em, &mut text, |x, _| [1.0, 0.0, 0.0, 1.0, x0 + x * em, baseline]);
            items.push(Draw::Path { segs: text, paint: Paint::fill(color) });
        }
    } else {
        let (cols, rows) = (f64::from(mw + 2 * quiet), f64::from(mh + 2 * quiet));
        let module = (w / cols).min(h / rows);
        if module + 1e-9 < min {
            let need = (cols.max(rows) * min * 10.0).ceil() / 10.0;
            return Err((
                ProblemKind::CodeTooSmall,
                format!("The {} code needs at least {need} × {need} mm for this value; shorten it or enlarge the box.", c.format.name()),
            ));
        }
        let (x0, y0) = ((w - cols * module) / 2.0, (h - rows * module) / 2.0);
        barcode.runs(|col, row, length| {
            segs.extend(geometry::rect(
                x0 + f64::from(col + quiet) * module,
                y0 + f64::from(row + quiet) * module,
                f64::from(length) * module,
                module,
            ));
        });
    }
    items.insert(0, Draw::Path { segs, paint: Paint::fill(color) });
    Ok(items)
}

// ---------------------------------------------------------------- images

pub(crate) fn decode_image(image: &crate::design::Image) -> Result<(ImageData, f64, f64), String> {
    let bytes = STANDARD.decode(image.data.trim()).map_err(|_| "The picture data is damaged.".to_string())?;
    if bytes.len() > crate::design::MAX_IMAGE_BYTES {
        return Err("The picture is larger than 8 MB.".into());
    }
    match image.mime.as_str() {
        "image/png" => {
            let decoder = png::Decoder::new(std::io::Cursor::new(&bytes));
            let reader = decoder.read_info().map_err(|_| "The PNG picture cannot be read.".to_string())?;
            let info = reader.info();
            Ok((ImageData::Png(bytes.clone()), f64::from(info.width), f64::from(info.height)))
        }
        "image/jpeg" => {
            let (w, h, _) = jpeg_info(&bytes).ok_or("The JPEG picture cannot be read.")?;
            Ok((ImageData::Jpeg(bytes), f64::from(w), f64::from(h)))
        }
        "image/svg+xml" => {
            let text = String::from_utf8(bytes).map_err(|_| "The SVG picture is not text.".to_string())?;
            let (w, h) = svg_size(&text)?;
            Ok((ImageData::Svg(text), w, h))
        }
        _ => Err("Use a PNG, JPEG or SVG picture.".into()),
    }
}

/// Width, height and components from the first SOF marker.
pub(crate) fn jpeg_info(data: &[u8]) -> Option<(u16, u16, u8)> {
    if data.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut i = 2;
    while i + 9 < data.len() {
        if data[i] != 0xFF {
            return None;
        }
        let marker = data[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([data[i + 2], data[i + 3]]));
        if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            let h = u16::from_be_bytes([data[i + 5], data[i + 6]]);
            let w = u16::from_be_bytes([data[i + 7], data[i + 8]]);
            return (w > 0 && h > 0).then_some((w, h, data[i + 9]));
        }
        i += 2 + len;
    }
    None
}

pub(crate) fn svg_size(svg: &str) -> Result<(f64, f64), String> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).map_err(|_| "The SVG picture cannot be read.".to_string())?;
    Ok((f64::from(tree.size().width()), f64::from(tree.size().height())))
}

fn fit_image(data: ImageData, iw: f64, ih: f64, w: f64, h: f64) -> Draw {
    let scale = (w / iw).min(h / ih);
    let (dw, dh) = (iw * scale, ih * scale);
    Draw::Image { x: (w - dw) / 2.0, y: (h - dh) / 2.0, w: dw, h: dh, data }
}

// ---------------------------------------------------------------- SVG

fn path_data(segs: &[Seg]) -> String {
    let mut d = String::new();
    for s in segs {
        match *s {
            Seg::M(x, y) => write!(d, "M{x:.3} {y:.3}"),
            Seg::L(x, y) => write!(d, "L{x:.3} {y:.3}"),
            Seg::C(a, b, c, e, x, y) => write!(d, "C{a:.3} {b:.3} {c:.3} {e:.3} {x:.3} {y:.3}"),
            Seg::Z => write!(d, "Z"),
        }
        .unwrap();
    }
    d
}

fn data_uri(data: &ImageData) -> String {
    let (mime, bytes) = match data {
        ImageData::Png(b) => ("image/png", b.as_slice()),
        ImageData::Jpeg(b) => ("image/jpeg", b.as_slice()),
        ImageData::Svg(s) => ("image/svg+xml", s.as_bytes()),
    };
    format!("data:{mime};base64,{}", STANDARD.encode(bytes))
}

fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// Writes SVG with ids unique within one page.
struct SvgWriter<'a> {
    out: &'a mut String,
    id: &'a str,
    n: usize,
}

impl SvgWriter<'_> {
    fn next(&mut self, kind: &str) -> String {
        self.n += 1;
        format!("{}-{kind}{}", self.id, self.n)
    }

    fn stops(&mut self, stops: &[(f64, Rgb)]) {
        for (offset, color) in stops {
            write!(self.out, "<stop offset=\"{offset:.4}\" stop-color=\"{}\"/>", hex(*color)).unwrap();
        }
    }

    fn items(&mut self, items: &[Draw]) {
        for item in items {
            match item {
                Draw::Path { segs, paint } => {
                    let fill = match &paint.fill {
                        None => "none".to_owned(),
                        Some(Fill::Color(c)) if *c == BLACK => String::new(),
                        Some(Fill::Color(c)) => hex(*c),
                        Some(Fill::Linear { x1, y1, x2, y2, stops }) => {
                            let id = self.next("g");
                            write!(self.out, "<linearGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" x1=\"{x1:.3}\" y1=\"{y1:.3}\" x2=\"{x2:.3}\" y2=\"{y2:.3}\">").unwrap();
                            self.stops(stops);
                            self.out.push_str("</linearGradient>");
                            format!("url(#{id})")
                        }
                        Some(Fill::Radial { cx, cy, r, stops }) => {
                            let id = self.next("g");
                            write!(self.out, "<radialGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" cx=\"{cx:.3}\" cy=\"{cy:.3}\" r=\"{r:.3}\">").unwrap();
                            self.stops(stops);
                            self.out.push_str("</radialGradient>");
                            format!("url(#{id})")
                        }
                    };
                    write!(self.out, "<path d=\"{}\"", path_data(segs)).unwrap();
                    if !fill.is_empty() {
                        write!(self.out, " fill=\"{fill}\"").unwrap();
                    }
                    if let Some(line) = &paint.stroke {
                        write!(self.out, " stroke=\"{}\" stroke-width=\"{:.3}\"", hex(line.color), line.width).unwrap();
                        if line.round {
                            self.out.push_str(" stroke-linecap=\"round\" stroke-linejoin=\"round\"");
                        }
                        if !line.dash.is_empty() {
                            let dash: Vec<String> = line.dash.iter().map(|d| format!("{d:.3}")).collect();
                            write!(self.out, " stroke-dasharray=\"{}\"", dash.join(" ")).unwrap();
                        }
                    }
                    self.out.push_str("/>");
                }
                Draw::Image { x, y, w, h, data } => {
                    write!(self.out, "<image x=\"{x:.3}\" y=\"{y:.3}\" width=\"{w:.3}\" height=\"{h:.3}\" preserveAspectRatio=\"none\" href=\"{}\"/>", data_uri(data)).unwrap();
                }
                Draw::Clip { segs, items } => {
                    let id = self.next("c");
                    write!(self.out, "<clipPath id=\"{id}\"><path d=\"{}\"/></clipPath><g clip-path=\"url(#{id})\">", path_data(segs)).unwrap();
                    self.items(items);
                    self.out.push_str("</g>");
                }
            }
        }
    }
}

impl Picture {
    /// SVG elements of the label at its own origin; `id` keeps clip ids unique when several labels share a page.
    /// Previews cut at the label edge; `bleed` shows the artwork running past it.
    pub(crate) fn svg_body_with(&self, id: &str, white: bool, bleed: bool) -> String {
        let mut out = String::new();
        let edge = path_data(&outline(self.shape, self.width, self.height, self.corner));
        let cut = if bleed && self.bleed > 0.0 { path_data(&outline_grown(self.shape, self.width, self.height, self.corner, self.bleed)) } else { edge.clone() };
        write!(out, "<clipPath id=\"{id}\"><path d=\"{cut}\"/></clipPath>").unwrap();
        if white {
            write!(out, "<path d=\"{edge}\" fill=\"#fff\"/>").unwrap();
        }
        write!(out, "<g clip-path=\"url(#{id})\">").unwrap();
        let mut w = SvgWriter { out: &mut out, id, n: 0 };
        for g in &self.groups {
            let mut close = 0;
            if let Some(outer) = &g.outer {
                let cid = w.next("o");
                write!(w.out, "<clipPath id=\"{cid}\"><path d=\"{}\"/></clipPath><g clip-path=\"url(#{cid})\">", path_data(outer)).unwrap();
                close += 1;
            }
            let m = g.matrix;
            write!(w.out, "<g transform=\"matrix({:.6} {:.6} {:.6} {:.6} {:.3} {:.3})\"", m[0], m[1], m[2], m[3], m[4], m[5]).unwrap();
            if g.opacity < 1.0 {
                write!(w.out, " opacity=\"{:.3}\"", g.opacity).unwrap();
            }
            if g.blend == Blend::Multiply {
                w.out.push_str(" style=\"mix-blend-mode:multiply\"");
            }
            w.out.push('>');
            close += 1;
            if let Some([cw, ch]) = g.clip {
                let cid = w.next("b");
                write!(w.out, "<clipPath id=\"{cid}\"><rect width=\"{cw:.3}\" height=\"{ch:.3}\"/></clipPath><g clip-path=\"url(#{cid})\">").unwrap();
                close += 1;
            }
            w.items(&g.items);
            for _ in 0..close {
                w.out.push_str("</g>");
            }
        }
        out.push_str("</g>");
        out
    }

    pub(crate) fn svg_body(&self, id: &str, white: bool) -> String {
        self.svg_body_with(id, white, false)
    }

    pub(crate) fn svg(&self, white: bool) -> String {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {w} {h}\">{}</svg>",
            self.svg_body("label", white),
            w = fmt_num(self.width),
            h = fmt_num(self.height)
        )
    }

    /// RGBA pixels at `dpi` on white.
    pub(crate) fn pixmap(&self, dpi: f64) -> Result<resvg::tiny_skia::Pixmap, String> {
        let svg = self.svg(true);
        render_svg(&svg, self.width, self.height, dpi, true)
    }
}

pub(crate) fn render_svg(svg: &str, width_mm: f64, height_mm: f64, dpi: f64, white: bool) -> Result<resvg::tiny_skia::Pixmap, String> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).map_err(|e| e.to_string())?;
    let pw = (width_mm * dpi / 25.4).round().max(1.0);
    let ph = (height_mm * dpi / 25.4).round().max(1.0);
    if pw * ph > 40_000_000.0 {
        return Err("The image would be too large; choose a lower resolution.".into());
    }
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pw as u32, ph as u32).ok_or("Could not create the image.")?;
    if white {
        pixmap.fill(resvg::tiny_skia::Color::WHITE);
    }
    let sx = pw as f32 / tree.size().width();
    let sy = ph as f32 / tree.size().height();
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(sx, sy), &mut pixmap.as_mut());
    Ok(pixmap)
}

pub(crate) fn png_bytes(pixmap: &resvg::tiny_skia::Pixmap, dpi: f64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, pixmap.width(), pixmap.height());
    encoder.set_color(png::ColorType::Rgba);
    let ppm = (dpi / 0.0254).round() as u32;
    encoder.set_pixel_dims(Some(png::PixelDimensions { xppu: ppm, yppu: ppm, unit: png::Unit::Meter }));
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    // tiny-skia keeps premultiplied alpha; labels are drawn on white, so pixels are opaque except outside a shape.
    let mut data = pixmap.data().to_vec();
    for px in data.chunks_exact_mut(4) {
        let a = u16::from(px[3]);
        if a > 0 && a < 255 {
            for c in &mut px[..3] {
                *c = ((u16::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    writer.write_image_data(&data).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

// ---------------------------------------------------------------- PDF

pub(crate) type PdfImage = (String, lopdf::Stream, Option<lopdf::Stream>);

/// Resources a label's content stream uses.
#[derive(Default)]
pub(crate) struct PdfResources {
    pub images: Vec<PdfImage>,
    pub shadings: Vec<(String, lopdf::Dictionary)>,
    pub states: Vec<(String, lopdf::Dictionary)>,
}

fn rgb_ops(c: Rgb) -> String {
    format!("{:.3} {:.3} {:.3}", f64::from(c[0]) / 255.0, f64::from(c[1]) / 255.0, f64::from(c[2]) / 255.0)
}

fn rgb_array(c: Rgb) -> Vec<lopdf::Object> {
    c.iter().map(|v| lopdf::Object::Real(f32::from(*v) / 255.0)).collect()
}

/// A PDF function from 0…1 to the gradient's colours (stitched linear pieces; flat before the first and after
/// the last stop).
fn gradient_function(stops: &[(f64, Rgb)]) -> lopdf::Dictionary {
    use lopdf::{dictionary, Object};
    let mut points: Vec<(f64, Rgb)> = stops.to_vec();
    if points.first().is_some_and(|p| p.0 > 0.0) {
        points.insert(0, (0.0, points[0].1));
    }
    if points.last().is_some_and(|p| p.0 < 1.0) {
        points.push((1.0, points[points.len() - 1].1));
    }
    // Bounds must increase.
    for i in 1..points.len() {
        if points[i].0 <= points[i - 1].0 {
            points[i].0 = (points[i - 1].0 + 1e-4).min(1.0);
        }
    }
    let piece = |a: Rgb, b: Rgb| dictionary! {"FunctionType" => 2, "Domain" => vec![0.into(), 1.into()], "C0" => rgb_array(a), "C1" => rgb_array(b), "N" => 1};
    if points.len() == 2 {
        return piece(points[0].1, points[1].1);
    }
    let functions: Vec<Object> = points.windows(2).map(|w| Object::Dictionary(piece(w[0].1, w[1].1))).collect();
    let bounds: Vec<Object> = points[1..points.len() - 1].iter().map(|p| Object::Real(p.0 as f32)).collect();
    let encode: Vec<Object> = (0..functions.len()).flat_map(|_| [Object::Integer(0), Object::Integer(1)]).collect();
    dictionary! {"FunctionType" => 3, "Domain" => vec![0.into(), 1.into()], "Functions" => functions, "Bounds" => bounds, "Encode" => encode}
}

struct PdfOps<'a> {
    out: String,
    res: PdfResources,
    prefix: &'a str,
}

impl PdfOps<'_> {
    fn stroke_state(&mut self, line: &Line) {
        write!(self.out, "{} RG {:.4} w {} ", rgb_ops(line.color), line.width, if line.round { "1 J 1 j" } else { "0 J 0 j" }).unwrap();
        if line.dash.is_empty() {
            self.out.push_str("[] 0 d ");
        } else {
            let dash: Vec<String> = line.dash.iter().map(|d| format!("{d:.4}")).collect();
            write!(self.out, "[{}] 0 d ", dash.join(" ")).unwrap();
        }
    }

    fn items(&mut self, items: &[Draw]) -> Result<(), String> {
        use lopdf::{dictionary, Object};
        for item in items {
            match item {
                Draw::Path { segs, paint } => {
                    let path = pdf_path(segs);
                    match (&paint.fill, &paint.stroke) {
                        (Some(Fill::Color(c)), Some(line)) => {
                            write!(self.out, "{} rg ", rgb_ops(*c)).unwrap();
                            self.stroke_state(line);
                            writeln!(self.out, "{path}B").unwrap();
                        }
                        (Some(Fill::Color(c)), None) => writeln!(self.out, "{} rg {path}f", rgb_ops(*c)).unwrap(),
                        (None, Some(line)) => {
                            self.stroke_state(line);
                            writeln!(self.out, "{path}S").unwrap();
                        }
                        (None, None) => {}
                        (Some(gradient), line) => {
                            let name = format!("{}S{}", self.prefix, self.res.shadings.len());
                            let dict = match gradient {
                                Fill::Linear { x1, y1, x2, y2, stops } => dictionary! {
                                    "ShadingType" => 2, "ColorSpace" => "DeviceRGB",
                                    "Coords" => vec![Object::Real(*x1 as f32), Object::Real(*y1 as f32), Object::Real(*x2 as f32), Object::Real(*y2 as f32)],
                                    "Function" => gradient_function(stops), "Extend" => vec![true.into(), true.into()],
                                },
                                Fill::Radial { cx, cy, r, stops } => dictionary! {
                                    "ShadingType" => 3, "ColorSpace" => "DeviceRGB",
                                    "Coords" => vec![Object::Real(*cx as f32), Object::Real(*cy as f32), 0.into(), Object::Real(*cx as f32), Object::Real(*cy as f32), Object::Real(*r as f32)],
                                    "Function" => gradient_function(stops), "Extend" => vec![true.into(), true.into()],
                                },
                                Fill::Color(_) => unreachable!(),
                            };
                            self.res.shadings.push((name.clone(), dict));
                            writeln!(self.out, "q {path}W n /{name} sh Q").unwrap();
                            if let Some(line) = line {
                                self.stroke_state(line);
                                writeln!(self.out, "{path}S").unwrap();
                            }
                        }
                    }
                }
                Draw::Image { x, y, w, h, data } => {
                    let name = format!("{}I{}", self.prefix, self.res.images.len());
                    let (image, mask) = image_xobject(data, *w, *h)?;
                    self.res.images.push((name.clone(), image, mask));
                    writeln!(self.out, "q {w:.4} 0 0 {:.4} {x:.4} {:.4} cm /{name} Do Q", -h, y + h).unwrap();
                }
                Draw::Clip { segs, items } => {
                    writeln!(self.out, "q {}W n", pdf_path(segs)).unwrap();
                    self.items(items)?;
                    self.out.push_str("Q\n");
                }
            }
        }
        Ok(())
    }
}

/// Content-stream operators drawing the label in millimetres with y down (the caller sets up the flip), cut at
/// the label edge grown by `bleed` mm.
pub(crate) fn pdf_ops(picture: &Picture, prefix: &str, bleed: f64) -> Result<(String, PdfResources), String> {
    use lopdf::dictionary;
    let mut ops = PdfOps { out: String::new(), res: PdfResources::default(), prefix };
    ops.out.push_str("q ");
    let edge = if bleed > 0.0 { outline_grown(picture.shape, picture.width, picture.height, picture.corner, bleed) } else { outline(picture.shape, picture.width, picture.height, picture.corner) };
    ops.out.push_str(&pdf_path(&edge));
    ops.out.push_str("W n 0 g 0 G\n");
    for g in &picture.groups {
        ops.out.push_str("q ");
        if let Some(outer) = &g.outer {
            write!(ops.out, "{}W n ", pdf_path(outer)).unwrap();
        }
        let m = g.matrix;
        writeln!(ops.out, "{:.6} {:.6} {:.6} {:.6} {:.4} {:.4} cm", m[0], m[1], m[2], m[3], m[4], m[5]).unwrap();
        if g.opacity < 1.0 || g.blend != Blend::Normal {
            let name = format!("{prefix}G{}", ops.res.states.len());
            let mut state = dictionary! {"Type" => "ExtGState", "CA" => g.opacity as f32, "ca" => g.opacity as f32};
            if g.blend == Blend::Multiply {
                state.set("BM", "Multiply");
            }
            ops.res.states.push((name.clone(), state));
            writeln!(ops.out, "/{name} gs").unwrap();
        }
        if let Some([w, h]) = g.clip {
            writeln!(ops.out, "0 0 {w:.4} {h:.4} re W n").unwrap();
        }
        ops.items(&g.items)?;
        ops.out.push_str("Q\n");
    }
    ops.out.push_str("Q\n");
    Ok((ops.out, ops.res))
}

fn pdf_path(segs: &[Seg]) -> String {
    let mut d = String::new();
    for s in segs {
        match *s {
            Seg::M(x, y) => write!(d, "{x:.4} {y:.4} m "),
            Seg::L(x, y) => write!(d, "{x:.4} {y:.4} l "),
            Seg::C(a, b, c, e, x, y) => write!(d, "{a:.4} {b:.4} {c:.4} {e:.4} {x:.4} {y:.4} c "),
            Seg::Z => write!(d, "h "),
        }
        .unwrap();
    }
    d
}

fn image_xobject(data: &ImageData, w_mm: f64, h_mm: f64) -> Result<(lopdf::Stream, Option<lopdf::Stream>), String> {
    use lopdf::{dictionary, Stream};
    match data {
        ImageData::Jpeg(bytes) => {
            let (w, h, components) = jpeg_info(bytes).ok_or("The JPEG picture cannot be read.")?;
            let mut dict = dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => i64::from(w), "Height" => i64::from(h),
                "BitsPerComponent" => 8, "Filter" => "DCTDecode",
                "ColorSpace" => match components { 1 => "DeviceGray", 4 => "DeviceCMYK", _ => "DeviceRGB" },
            };
            if components == 4 {
                dict.set("Decode", vec![1.into(), 0.into(), 1.into(), 0.into(), 1.into(), 0.into(), 1.into(), 0.into()]);
            }
            Ok((Stream::new(dict, bytes.clone()).with_compression(false), None))
        }
        ImageData::Png(bytes) => {
            let decoder = {
                let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
                d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
                d
            };
            let mut reader = decoder.read_info().map_err(|_| "The PNG picture cannot be read.")?;
            let mut buf = vec![0; reader.output_buffer_size().ok_or("The PNG picture is too large.")?];
            let info = reader.next_frame(&mut buf).map_err(|_| "The PNG picture cannot be read.")?;
            let (w, h) = (info.width, info.height);
            let pixels = &buf[..info.buffer_size()];
            let (rgb, alpha, gray) = split_pixels(pixels, info.color_type);
            raw_image(w, h, rgb, alpha, gray)
        }
        ImageData::Svg(svg) => {
            // 600 dpi at the printed size, at least 64 px across.
            let dpi = (64.0 * 25.4 / w_mm.max(0.1)).max(600.0).min(1200.0);
            let pixmap = render_svg(svg, w_mm, h_mm, dpi, false)?;
            let mut rgb = Vec::with_capacity((pixmap.width() * pixmap.height() * 3) as usize);
            let mut alpha = Vec::with_capacity((pixmap.width() * pixmap.height()) as usize);
            for px in pixmap.pixels() {
                let c = px.demultiply();
                rgb.extend([c.red(), c.green(), c.blue()]);
                alpha.push(c.alpha());
            }
            raw_image(pixmap.width(), pixmap.height(), rgb, Some(alpha), false)
        }
    }
}

fn split_pixels(pixels: &[u8], color: png::ColorType) -> (Vec<u8>, Option<Vec<u8>>, bool) {
    match color {
        png::ColorType::Grayscale => (pixels.to_vec(), None, true),
        png::ColorType::GrayscaleAlpha => {
            (pixels.chunks_exact(2).map(|p| p[0]).collect(), Some(pixels.chunks_exact(2).map(|p| p[1]).collect()), true)
        }
        png::ColorType::Rgba => (
            pixels.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect(),
            Some(pixels.chunks_exact(4).map(|p| p[3]).collect()),
            false,
        ),
        _ => (pixels.to_vec(), None, false),
    }
}

/// The image and its soft mask; the writer adds the mask as an object and links it with /SMask.
fn raw_image(w: u32, h: u32, color: Vec<u8>, alpha: Option<Vec<u8>>, gray: bool) -> Result<(lopdf::Stream, Option<lopdf::Stream>), String> {
    use lopdf::{dictionary, Stream};
    if u64::from(w) * u64::from(h) > 40_000_000 {
        return Err("The picture has too many pixels.".into());
    }
    let dict = dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => i64::from(w), "Height" => i64::from(h),
        "BitsPerComponent" => 8, "ColorSpace" => if gray { "DeviceGray" } else { "DeviceRGB" },
    };
    let mask = alpha.filter(|a| a.iter().any(|v| *v != 255)).map(|alpha| {
        let mut mask = Stream::new(
            dictionary! {"Type" => "XObject", "Subtype" => "Image", "Width" => i64::from(w), "Height" => i64::from(h), "BitsPerComponent" => 8, "ColorSpace" => "DeviceGray"},
            alpha,
        );
        let _ = mask.compress();
        mask
    });
    let mut stream = Stream::new(dict, color);
    let _ = stream.compress();
    Ok((stream, mask))
}

#[cfg(test)]
mod ink_tests {
    use super::*;

    /// Regression (2026-12-19): the blank template's "Ваш текст" in Caveat Bold was fitted by advances only and its
    /// final swash was clipped by the text box. The measured width must cover every glyph's ink.
    #[test]
    fn measure_covers_glyph_ink() {
        let font = Font::new("caveat", true, 0.0);
        for text in ["Ваш текст", "Your text", "f", "т"] {
            let (glyphs, _) = crate::scripts::line_glyphs(font.face, text);
            let mut x = 0.0;
            let (mut lo, mut hi) = (0.0f64, 0.0f64);
            for g in &glyphs {
                if let Some(b) = g.face.glyph_bounding_box(g.id) {
                    lo = lo.min(x + f64::from(b.x_min) * g.unit + g.dx);
                    hi = hi.max(x + f64::from(b.x_max) * g.unit + g.dx);
                }
                x += g.advance + font.tracking;
            }
            assert!(font.measure(text) + 1e-9 >= hi - lo, "{text}: measured {} < ink {}", font.measure(text), hi - lo);
        }
    }
}
