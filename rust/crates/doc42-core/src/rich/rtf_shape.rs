//! RTF drawing objects (`{\shp ...}`): floating pictures with their position and wrapping, and drawn rectangles,
//! ellipses, lines and text boxes. Read into `State::layout` and written back from it.
use super::extras::{Anchor, AnchorFrom, Arrowhead, Crop, Gradient, LineDash, Shape, ShapeKind, Wrap};
use super::*;

/// What a `{\shp}` group holds.
pub(super) enum Drawing {
    Picture(Image, Anchor, Crop),
    Shape(Shape),
}

/// Every `\word` with its number in `data`, outside nested groups deeper than `depth_limit`.
fn number_after(data: &[u8], word: &[u8]) -> Option<i64> {
    let mut i = 0;
    while let Some(found) = data[i..].windows(word.len()).position(|w| w == word) {
        let at = i + found + word.len();
        // The control word must end here (followed by a digit or '-').
        if data.get(at).is_some_and(|c| c.is_ascii_digit() || *c == b'-') {
            let mut end = at + 1;
            while data.get(end).is_some_and(u8::is_ascii_digit) {
                end += 1;
            }
            return std::str::from_utf8(&data[at..end]).ok()?.parse().ok();
        }
        i = at;
    }
    None
}

fn has_word(data: &[u8], word: &[u8]) -> bool {
    let mut i = 0;
    while let Some(found) = data[i..].windows(word.len()).position(|w| w == word) {
        let at = i + found + word.len();
        if !data.get(at).is_some_and(|c| c.is_ascii_alphabetic()) {
            return true;
        }
        i = at;
    }
    false
}

/// The `{\sp{\sn name}{\sv value}}` properties of a shape instance.
fn properties(data: &[u8]) -> Result<Vec<(String, (usize, usize))>, Error> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(found) = data[i..].windows(5).position(|w| w == b"{\\sp{") {
        let start = i + found;
        let end = super::rtf_lists::group_end(data, start)?;
        let group = &data[start..end];
        let name_at = group.windows(5).position(|w| w == b"{\\sn ").ok_or_else(|| Error::Invalid("RTF shape property".into()))? + 5;
        let name_end = name_at + group[name_at..].iter().position(|c| *c == b'}').ok_or_else(|| Error::Invalid("RTF shape property".into()))?;
        let name = String::from_utf8_lossy(&group[name_at..name_end]).trim().to_owned();
        if let Some(v) = group.windows(5).position(|w| w == b"{\\sv ") {
            let value_start = start + v;
            let value_end = super::rtf_lists::group_end(data, value_start)?;
            out.push((name, (value_start + 5, value_end - 1)));
        }
        i = end;
    }
    Ok(out)
}

/// A BGR colour number of a shape property as 0xRRGGBB.
fn bgr(v: i64) -> u32 {
    let v = v as u32;
    ((v & 0xFF) << 16) | (v & 0xFF00) | ((v >> 16) & 0xFF)
}

/// The paragraphs of a text box's `{\shptxt ...}`: plain text split at `\par`, control words and groups left out
/// (`\'hh` and `\uN` characters are kept).
fn text_paragraphs(data: &[u8], next_id: &mut u64) -> Vec<Paragraph> {
    let mut paragraphs = Vec::new();
    let mut text = String::new();
    let mut i = 0;
    let mut skip_depth: Option<usize> = None;
    let mut depth = 0usize;
    let mut fallback = 0usize;
    let push = |text: &mut String, paragraphs: &mut Vec<Paragraph>, next_id: &mut u64| {
        let id = *next_id;
        *next_id += 1;
        paragraphs.push(Paragraph {
            id,
            style: ParagraphStyle::default(),
            runs: vec![Run { text: std::mem::take(text).trim_end().to_owned(), style: TextStyle::default(), link: None }],
        });
    };
    while i < data.len() {
        let c = data[i];
        i += 1;
        match c {
            b'{' => {
                depth += 1;
                if data[i..].starts_with(b"\\*") && skip_depth.is_none() {
                    skip_depth = Some(depth);
                }
            }
            b'}' => {
                if skip_depth == Some(depth) {
                    skip_depth = None;
                }
                depth = depth.saturating_sub(1);
            }
            _ if skip_depth.is_some() => {}
            b'\\' => {
                let start = i;
                if data.get(i) == Some(&b'\'') {
                    if let Some(v) = data.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                        if fallback > 0 {
                            fallback -= 1;
                        } else {
                            text.push(encoding_rs::WINDOWS_1252.decode(&[v]).0.chars().next().unwrap_or('?'));
                        }
                    }
                    i += 3;
                    continue;
                }
                if data.get(i).is_some_and(|c| matches!(c, b'\\' | b'{' | b'}')) {
                    text.push(data[i] as char);
                    i += 1;
                    continue;
                }
                while data.get(i).is_some_and(u8::is_ascii_alphabetic) {
                    i += 1;
                }
                let word = &data[start..i];
                let n_start = i;
                if data.get(i) == Some(&b'-') {
                    i += 1;
                }
                while data.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                }
                let arg: Option<i32> = std::str::from_utf8(&data[n_start..i]).ok().and_then(|n| n.parse().ok());
                if data.get(i) == Some(&b' ') {
                    i += 1;
                }
                match word {
                    b"par" => push(&mut text, &mut paragraphs, next_id),
                    b"tab" => text.push('\t'),
                    b"u" => {
                        if let Some(c) = arg.and_then(|n| char::from_u32(u32::from(n as i16 as u16))) {
                            text.push(c);
                        }
                        fallback = 1;
                    }
                    _ => {}
                }
            }
            b'\r' | b'\n' => {}
            c => {
                if fallback > 0 {
                    fallback -= 1;
                } else if c.is_ascii() {
                    text.push(c as char);
                }
            }
        }
    }
    if !text.trim().is_empty() || paragraphs.is_empty() {
        push(&mut text, &mut paragraphs, next_id);
    }
    paragraphs
}

/// The end of the font and colour tables at the start of an RTF document (0 when it has neither).
fn tables_end(document: &[u8]) -> usize {
    let mut end = 0;
    for word in [&b"{\\fonttbl"[..], b"{\\colortbl"] {
        if let Some(at) = document.windows(word.len()).position(|w| w == word) {
            if let Ok(group_end) = super::rtf_lists::group_end(document, at) {
                end = end.max(group_end);
            }
        }
    }
    end
}

/// Drawings anchored in the paragraphs of a text box: shapes and pictures, with the text box's paragraph ids.
pub(super) type Inner = (Vec<Shape>, Vec<AnchoredPicture>);

/// The formatted paragraphs of a text box's `{\shptxt ...}`, read like body text: its content is read as an RTF
/// document with the font and colour tables of the document it is in (`before`, the document up to the shape).
/// Pictures and shapes in it are kept, anchored to its paragraphs (`inner`). None when that reader refuses the
/// content (a table or an inline picture in the text box, for example).
fn formatted_paragraphs(inner_text: &[u8], before: &[u8], next_id: &mut u64, inner: &mut Inner) -> Option<Vec<Paragraph>> {
    let end = tables_end(before);
    let mut document = if end > 0 && before.starts_with(b"{\\rtf1") { before[..end].to_vec() } else { b"{\\rtf1\\ansi ".to_vec() };
    document.extend_from_slice(inner_text);
    document.push(b'}');
    let mut state = super::rtf_read::decode(&document).ok()?;
    let mut ids: std::collections::HashMap<u64, u64> = Default::default();
    fn fresh(old: u64, ids: &mut std::collections::HashMap<u64, u64>, next_id: &mut u64) -> u64 {
        let id = *next_id;
        *next_id += 1;
        ids.insert(old, id);
        id
    }
    let mut paragraphs = Vec::new();
    // Floating pictures come before the paragraph they are anchored to.
    let mut floating: Vec<(Image, Crop, Anchor)> = Vec::new();
    for block in std::mem::take(&mut state.blocks) {
        match block {
            Block::Paragraph(mut p) => {
                let old = p.id;
                p.id = fresh(old, &mut ids, next_id);
                p.style.list = None;
                for (mut image, crop, position) in floating.drain(..) {
                    image.id = *next_id;
                    *next_id += 1;
                    inner.1.push(AnchoredPicture { anchor: p.id, image, position, crop });
                }
                paragraphs.push(p);
            }
            Block::Image(image) => {
                let position = state.layout.floats.get(&image.id).copied()?;
                let crop = state.layout.crops.get(&image.id).cloned().unwrap_or_default();
                floating.push((image, crop, position));
            }
            _ => return None,
        }
    }
    if !floating.is_empty() {
        return None;
    }
    let mut shapes = std::mem::take(&mut state.layout.shapes);
    for shape in &mut shapes {
        shape.id = *next_id;
        *next_id += 1;
        for p in &mut shape.paragraphs {
            p.id = fresh(p.id, &mut ids, next_id);
        }
    }
    for mut shape in shapes {
        if let Some(anchor) = ids.get(&shape.anchor) {
            shape.anchor = *anchor;
            inner.0.push(shape);
        }
    }
    for mut picture in std::mem::take(&mut state.layout.anchored_pictures) {
        if let Some(anchor) = ids.get(&picture.anchor) {
            picture.anchor = *anchor;
            picture.image.id = *next_id;
            *next_id += 1;
            inner.1.push(picture);
        }
    }
    Some(paragraphs)
}

/// A gradient of shape properties: `fillType` 4 to 8 (shades; all read as linear) from `fillColor` to
/// `fillBackColor`. `fillAngle` (16.16 fixed-point degrees) turns the gradient counterclockwise from running bottom
/// to top; a `fillFocus` beyond ±50% puts the colours the other way round.
fn read_gradient(fill_type: i64, color: u32, back: u32, angle: Option<i64>, focus: Option<i64>) -> Option<(u32, Gradient)> {
    if !(4..=8).contains(&fill_type) {
        return None;
    }
    let angle = angle.map_or(0.0, |v| if v != 0 && v.abs() < 65536 { v as f64 } else { v as f64 / 65536.0 });
    let (from, to) = if focus.is_some_and(|f| f.abs() > 50) { (back, color) } else { (color, back) };
    Some((from, Gradient { to, angle: (270.0 - angle).round().rem_euclid(360.0) as i32 }))
}

/// RTF `lineDashing` values (MSOLINEDASHING) as dash styles: system dashes and dots (1, 2, 5) are dots, the
/// dash-dot-dot system dash is the long dash-dot-dot.
fn read_dash(v: i64) -> LineDash {
    match v {
        1 | 2 | 5 => LineDash::Dot,
        6 => LineDash::Dash,
        3 | 8 => LineDash::DashDot,
        7 => LineDash::LongDash,
        9 => LineDash::LongDashDot,
        4 | 10 => LineDash::LongDashDotDot,
        _ => LineDash::Solid,
    }
}
/// The `lineDashing` written for a dash style: dots are the round system dot (2, Word's `sysDot`), the rest the
/// matching dash presets (6 dash, 8 dash-dot, 7 long dash, 9 long dash-dot, 10 long dash-dot-dot).
fn write_dash(d: LineDash) -> i64 {
    match d {
        LineDash::Solid => 0,
        LineDash::Dot => 2,
        LineDash::Dash => 6,
        LineDash::DashDot => 8,
        LineDash::LongDash => 7,
        LineDash::LongDashDot => 9,
        LineDash::LongDashDotDot => 10,
    }
}
/// `lineStartArrowhead` and `lineEndArrowhead` values: 1 triangle, 2 stealth, 3 diamond, 4 oval, 5 open.
fn read_arrow(v: Option<i64>) -> Arrowhead {
    match v {
        Some(1) => Arrowhead::Triangle,
        Some(2) => Arrowhead::Stealth,
        Some(3) => Arrowhead::Diamond,
        Some(4) => Arrowhead::Oval,
        Some(5) => Arrowhead::Open,
        _ => Arrowhead::None,
    }
}
fn write_arrow(a: Arrowhead) -> i64 {
    match a {
        Arrowhead::None => 0,
        Arrowhead::Triangle => 1,
        Arrowhead::Stealth => 2,
        Arrowhead::Diamond => 3,
        Arrowhead::Oval => 4,
        Arrowhead::Open => 5,
    }
}

/// Reads a `{\shp ...}` group: a picture shape (shapeType 75 or a `pib` picture) or a drawn shape. `before` is the
/// document up to the group, for the font and colour tables of text box text. The drawings anchored in its text
/// box's paragraphs come with it.
pub(super) fn parse_nested(group: &[u8], before: &[u8], next_id: &mut u64) -> Result<(Drawing, Inner), Error> {
    let mut inner: Inner = Default::default();
    let drawing = parse_into(group, before, next_id, &mut inner)?;
    Ok((drawing, inner))
}

fn parse_into(group: &[u8], before: &[u8], next_id: &mut u64, inner: &mut Inner) -> Result<Drawing, Error> {
    let instance = group
        .windows(8)
        .position(|w| w == b"\\shpinst")
        .map(|at| &group[at..])
        .ok_or_else(|| Error::Unsupported("RTF shape without instance".into()))?;
    // The properties of the shape itself, not those of the drawings in its text box.
    let instance = match instance.windows(8).position(|w| w == b"{\\shptxt") {
        Some(at) => &instance[..at],
        None => instance,
    };
    let n = |word: &[u8]| number_after(instance, word).unwrap_or(0);
    let (left, top, right, bottom) = (n(b"\\shpleft"), n(b"\\shptop"), n(b"\\shpright"), n(b"\\shpbottom"));
    let from = |page: &[u8], margin: &[u8]| {
        if has_word(instance, page) {
            AnchorFrom::Page
        } else if has_word(instance, margin) {
            AnchorFrom::Margin
        } else {
            AnchorFrom::Paragraph
        }
    };
    let props = properties(instance)?;
    let prop = |name: &str| props.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, (a, b))| &instance[*a..*b]);
    let number = |name: &str| prop(name).and_then(|v| std::str::from_utf8(v).ok()).and_then(|v| v.trim().parse::<i64>().ok());
    let behind = number("fBehindDocument") == Some(1) || number_after(instance, b"\\shpfblwtxt") == Some(1);
    let wrap = match number_after(instance, b"\\shpwr").unwrap_or(3) {
        1 => Wrap::TopBottom,
        2 | 4 | 5 => Wrap::Square,
        _ if behind => Wrap::Behind,
        _ => Wrap::InFront,
    };
    let anchor = Anchor {
        x_twips: left.clamp(-2_000_000, 2_000_000) as i32,
        y_twips: top.clamp(-2_000_000, 2_000_000) as i32,
        x_from: from(b"\\shpbxpage", b"\\shpbxmargin"),
        y_from: from(b"\\shpbypage", b"\\shpbymargin"),
        wrap,
    };
    let (width, height) = (
        right.saturating_sub(left).clamp(0, 2_000_000) as u32,
        bottom.saturating_sub(top).clamp(0, 2_000_000) as u32,
    );
    let shape_type = number("shapeType").unwrap_or(1);
    if let Some(pib) = prop("pib") {
        let start = pib.windows(5).position(|w| w == b"{\\pic").ok_or_else(|| Error::Unsupported("RTF shape picture".into()))?;
        let end = super::rtf_picture::group_end(pib, start)?;
        let id = *next_id;
        *next_id += 1;
        let mut image = super::rtf_picture::parse(&pib[start..end], id)?;
        let crop_of = |name: &str| number(name).map_or(0, |v| ((v as f64) / 65536.0 * 100_000.0).round() as i32);
        let crop = Crop { left: crop_of("cropFromLeft"), top: crop_of("cropFromTop"), right: crop_of("cropFromRight"), bottom: crop_of("cropFromBottom") };
        if width > 0 && height > 0 {
            image.width_twips = width;
            image.height_twips = height;
        }
        return Ok(Drawing::Picture(image, anchor, crop));
    }
    let kind = match shape_type {
        3 => ShapeKind::Ellipse,
        20 => ShapeKind::Line,
        202 => ShapeKind::TextBox,
        t => u16::try_from(t).ok().and_then(ShapeKind::from_office_art_type).unwrap_or(ShapeKind::Rectangle),
    };
    let text = group.windows(8).position(|w| w == b"{\\shptxt").map(|at| -> Result<Vec<Paragraph>, Error> {
        let end = super::rtf_lists::group_end(group, at)?;
        let text = &group[at + 8..end - 1];
        // The space that ends the control word is not text.
        let text = text.strip_prefix(b" ").unwrap_or(text);
        let mut found = Inner::default();
        Ok(match formatted_paragraphs(text, before, next_id, &mut found) {
            Some(paragraphs) => {
                inner.0.extend(found.0);
                inner.1.extend(found.1);
                paragraphs
            }
            None => text_paragraphs(text, next_id),
        })
    });
    let mut paragraphs = text.transpose()?.unwrap_or_default();
    // WordArt (geometry text shape types): its fill is the colour of its text (gtextUNICODE when the text box has no
    // text of its own), and it has no box fill or outline.
    let warp = u16::try_from(shape_type).ok().and_then(super::extras::TextWarp::from_office_art);
    let fill_color = number("fillColor").map_or(0xFFFFFF, bgr);
    if warp.is_some() && paragraphs.is_empty() {
        if let Some(text) = prop("gtextUNICODE") {
            paragraphs = text_paragraphs(text, next_id);
            let font = prop("gtextFont").map(|f| String::from_utf8_lossy(f).trim().to_owned()).unwrap_or_default();
            for p in &mut paragraphs {
                p.style.alignment = super::Alignment::Center;
                for r in &mut p.runs {
                    r.style.color = (number("fFilled").unwrap_or(1) != 0).then_some(fill_color);
                    r.style.font = font.clone();
                }
            }
        }
    }
    let kind = if kind == ShapeKind::Rectangle && !paragraphs.is_empty() || warp.is_some() { ShapeKind::TextBox } else { kind };
    let filled = number("fFilled").unwrap_or(1) != 0 && kind != ShapeKind::Line && warp.is_none();
    let lined = number("fLine").unwrap_or(1) != 0 && warp.is_none();
    // A pattern fill (fillType 1): the dark cells of its bitmap (fillBlip) in the fill colour, the others in the back
    // colour.
    let pattern = (filled && number("fillType") == Some(1))
        .then(|| {
            let blip = prop("fillBlip")?;
            let start = blip.windows(5).position(|w| w == b"{\\pic")?;
            let end = super::rtf_picture::group_end(blip, start).ok()?;
            let image = super::rtf_picture::parse(&blip[start..end], 0).ok()?;
            let (cells, _, _) = super::fill::from_picture(&image.data)?;
            Some(super::fill::pattern(cells, fill_color, number("fillBackColor").map_or(0xFFFFFF, bgr)))
        })
        .flatten();
    let gradient = filled
        .then(|| {
            let back = number("fillBackColor").map_or(0xFFFFFF, bgr);
            read_gradient(number("fillType").unwrap_or(0), fill_color, back, number("fillAngle"), number("fillFocus"))
        })
        .flatten();
    // A line runs from its start to its end; mirrored horizontally it starts at the right, where the DOC42 line
    // ends.
    let (mut head, mut tail) = if kind == ShapeKind::Line {
        (read_arrow(number("lineStartArrowhead")), read_arrow(number("lineEndArrowhead")))
    } else {
        (Arrowhead::None, Arrowhead::None)
    };
    let size = |name: &str| number(name).map_or(super::ArrowSize::Medium, super::ArrowSize::from_office_art);
    let (mut head_size, mut tail_size) =
        ((size("lineStartArrowWidth"), size("lineStartArrowLength")), (size("lineEndArrowWidth"), size("lineEndArrowLength")));
    if number("fFlipH") == Some(1) {
        std::mem::swap(&mut head, &mut tail);
        std::mem::swap(&mut head_size, &mut tail_size);
    }
    let id = *next_id;
    *next_id += 1;
    Ok(Drawing::Shape(Shape {
        id,
        anchor: 0,
        kind,
        position: anchor,
        width_twips: width,
        height_twips: height,
        fill: filled.then(|| gradient.map_or(pattern.map_or(fill_color, |p| p.average()), |(from, _)| from)),
        stroke: lined.then(|| number("lineColor").map_or(0, bgr)),
        stroke_twips: number("lineWidth").map_or(20, |emu| (emu / 635).clamp(0, 2_000) as u32),
        flip: kind == ShapeKind::Line && (number("fFlipV") == Some(1)) != (number("fFlipH") == Some(1)),
        paragraphs,
        gradient: gradient.map(|(_, g)| g),
        dash: if lined { number("lineDashing").map_or(LineDash::Solid, read_dash) } else { LineDash::Solid },
        head,
        tail,
        head_width: head_size.0,
        head_length: head_size.1,
        tail_width: tail_size.0,
        tail_length: tail_size.1,
        pattern,
        warp,
    }))
}

/// The position, size and wrapping controls of a shape instance.
fn instance_head(anchor: &Anchor, width: u32, height: u32, id: u64) -> String {
    let bx = match anchor.x_from {
        AnchorFrom::Page => "\\shpbxpage",
        AnchorFrom::Margin => "\\shpbxmargin",
        AnchorFrom::Paragraph => "\\shpbxcolumn",
    };
    let by = match anchor.y_from {
        AnchorFrom::Page => "\\shpbypage",
        AnchorFrom::Margin => "\\shpbymargin",
        AnchorFrom::Paragraph => "\\shpbypara",
    };
    let (wr, below) = match anchor.wrap {
        Wrap::TopBottom => (1, 0),
        Wrap::Square => (2, 0),
        Wrap::InFront => (3, 0),
        Wrap::Behind => (3, 1),
    };
    format!(
        "{{\\*\\shpinst\\shpleft{}\\shptop{}\\shpright{}\\shpbottom{}{bx}\\shpbxignore{by}\\shpbyignore\\shpwr{wr}\\shpwrk0\\shpfblwtxt{below}\\shpz0\\shplid{}",
        anchor.x_twips,
        anchor.y_twips,
        i64::from(anchor.x_twips) + i64::from(width),
        i64::from(anchor.y_twips) + i64::from(height),
        1025 + id % 100_000
    )
}

fn sp(name: &str, value: impl std::fmt::Display) -> String {
    format!("{{\\sp{{\\sn {name}}}{{\\sv {value}}}}}")
}

fn to_bgr(rgb: u32) -> u32 {
    bgr(i64::from(rgb))
}

/// A floating picture as a picture shape.
pub(super) fn write_picture(image: &Image, anchor: &Anchor, crop: Option<&Crop>) -> Result<String, Error> {
    let mut out = String::from("{\\shp");
    out.push_str(&instance_head(anchor, image.width_twips, image.height_twips, image.id));
    out.push_str(&sp("shapeType", 75));
    if let Some(c) = crop.filter(|c| !c.is_empty()) {
        let v = |f: i32| (f64::from(f.clamp(0, 99_000)) / 100_000.0 * 65536.0).round() as i64;
        out.push_str(&sp("cropFromLeft", v(c.left)));
        out.push_str(&sp("cropFromTop", v(c.top)));
        out.push_str(&sp("cropFromRight", v(c.right)));
        out.push_str(&sp("cropFromBottom", v(c.bottom)));
    }
    if anchor.wrap == Wrap::Behind {
        out.push_str(&sp("fBehindDocument", 1));
    }
    out.push_str(&format!("{{\\sp{{\\sn pib}}{{\\sv {}}}}}", super::rtf_picture::write(image)?));
    out.push_str("}}");
    Ok(out)
}

/// A drawn shape; `paragraph` writes the paragraphs of a text box (with their formatting, as body text).
pub(super) fn write_shape(shape: &Shape, mut paragraph: impl FnMut(&mut String, &Paragraph) -> Result<(), Error>) -> Result<String, Error> {
    let mut out = String::from("{\\shp");
    out.push_str(&instance_head(&shape.position, shape.width_twips, shape.height_twips, shape.id));
    let kind = match shape.kind {
        ShapeKind::Rectangle => 1,
        ShapeKind::Ellipse => 3,
        ShapeKind::Line => 20,
        ShapeKind::TextBox => shape.warp.map_or(202, |w| i64::from(w.office_art())),
        preset => preset.office_art_type().map_or(1, i64::from),
    };
    out.push_str(&sp("shapeType", kind));
    if shape.warp.is_some() && shape.kind == ShapeKind::TextBox {
        // WordArt: its text (also in the text box below, with its formatting) filled with the text's colour.
        let text: Vec<String> = shape.paragraphs.iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        let mut value = String::new();
        super::rtf::rtf_text(&mut value, &text.join("\n"));
        out.push_str(&sp("gtextUNICODE", value));
        if let Some(font) = shape.paragraphs.iter().flat_map(|p| &p.runs).map(|r| r.style.font.as_str()).find(|f| !f.is_empty()) {
            let mut value = String::new();
            super::rtf::rtf_text(&mut value, font);
            out.push_str(&sp("gtextFont", value));
        }
        out.push_str(&sp("fFilled", 1));
        out.push_str(&sp("fillColor", to_bgr(super::fill::text_colour(shape))));
        out.push_str(&sp("fLine", 0));
    }
    match shape.fill.filter(|_| shape.kind != ShapeKind::Line && shape.warp.is_none()) {
        Some(c) => {
            out.push_str(&sp("fFilled", 1));
            let pattern = shape.pattern.filter(|_| shape.gradient.is_none());
            out.push_str(&sp("fillColor", to_bgr(pattern.map_or(c, |p| p.fore))));
            if let Some(p) = pattern {
                // A pattern: its bitmap's black cells in fillColor, its white ones in fillBackColor.
                let image = Image {
                    id: shape.id,
                    mime: "image/png".into(),
                    data: super::fill::png(&p.cells, 0, 0xFF_FFFF),
                    width_twips: 120,
                    height_twips: 120,
                    alt: String::new(),
                };
                out.push_str(&sp("fillType", 1));
                out.push_str(&sp("fillBackColor", to_bgr(p.back)));
                out.push_str(&format!("{{\\sp{{\\sn fillBlip}}{{\\sv {}}}}}", super::rtf_picture::write(&image)?));
            }
            if let Some(g) = shape.gradient {
                // A linear shade from fillColor to fillBackColor (see `read_gradient` for the angle), written from 0
                // to 359 degrees (LibreOffice reads negative angles differently).
                let angle = (270 - i64::from(g.angle).rem_euclid(360)).rem_euclid(360);
                out.push_str(&sp("fillType", 7));
                out.push_str(&sp("fillBackColor", to_bgr(g.to)));
                out.push_str(&sp("fillAngle", angle * 65536));
                out.push_str(&sp("fillFocus", 0));
            }
        }
        None if shape.warp.is_some() => {}
        None => out.push_str(&sp("fFilled", 0)),
    }
    match shape.stroke.filter(|_| shape.warp.is_none()) {
        Some(c) => {
            out.push_str(&sp("fLine", 1));
            out.push_str(&sp("lineColor", to_bgr(c)));
            out.push_str(&sp("lineWidth", u64::from(shape.stroke_twips) * 635));
            if shape.dash != LineDash::Solid {
                out.push_str(&sp("lineDashing", write_dash(shape.dash)));
            }
            // A line starts at its left end; mirrored vertically (flip) it still does.
            if shape.kind == ShapeKind::Line {
                if shape.head != Arrowhead::None {
                    out.push_str(&sp("lineStartArrowhead", write_arrow(shape.head)));
                    out.push_str(&sp("lineStartArrowWidth", shape.head_width.office_art()));
                    out.push_str(&sp("lineStartArrowLength", shape.head_length.office_art()));
                }
                if shape.tail != Arrowhead::None {
                    out.push_str(&sp("lineEndArrowhead", write_arrow(shape.tail)));
                    out.push_str(&sp("lineEndArrowWidth", shape.tail_width.office_art()));
                    out.push_str(&sp("lineEndArrowLength", shape.tail_length.office_art()));
                }
            }
        }
        None if shape.warp.is_some() => {}
        None => out.push_str(&sp("fLine", 0)),
    }
    if shape.flip {
        out.push_str(&sp("fFlipV", 1));
    }
    if shape.position.wrap == Wrap::Behind {
        out.push_str(&sp("fBehindDocument", 1));
    }
    if !shape.paragraphs.is_empty() {
        out.push_str("{\\shptxt ");
        for p in &shape.paragraphs {
            // RTF lists are numbered from the body's list table; a text box paragraph is written without one.
            if p.style.list.is_some() {
                let mut plain = p.clone();
                plain.style.list = None;
                paragraph(&mut out, &plain)?;
            } else {
                paragraph(&mut out, p)?;
            }
        }
        out.push('}');
    }
    out.push_str("}}");
    Ok(out)
}

#[cfg(test)]
mod tests {
    //! Gradient fills, no fill, dashed outlines, arrowheads and formatted text box text through DOCX, ODT and RTF.
    use super::super::extras::{Anchor, Arrowhead, Gradient, LineDash, Shape, ShapeKind, Wrap};
    use super::super::*;

    fn paragraph(id: u64, text: &str) -> Paragraph {
        Paragraph { id, style: ParagraphStyle::default(), runs: vec![Run { text: text.into(), style: TextStyle::default(), link: None }] }
    }

    fn shape(id: u64, anchor: u64, kind: ShapeKind) -> Shape {
        Shape {
            id,
            anchor,
            kind,
            position: Anchor { x_twips: 400, y_twips: 100, wrap: Wrap::InFront, ..Anchor::default() },
            width_twips: 1440,
            height_twips: 720,
            stroke: Some(0),
            stroke_twips: 20,
            ..Shape::default()
        }
    }

    /// A gradient rectangle, a dashed ellipse without fill, a line with an oval head and a triangle tail, and a
    /// mirrored line with a stealth head and an open tail.
    fn drawn() -> State {
        let mut s = State::default();
        s.blocks = (10..14).map(|id| Block::Paragraph(paragraph(id, &format!("Paragraph {id}")))).collect();
        s.next_id = 100;
        s.layout.shapes.push(Shape {
            fill: Some(0xFF0000),
            gradient: Some(Gradient { to: 0x0000FF, angle: 0 }),
            ..shape(50, 10, ShapeKind::Rectangle)
        });
        s.layout.shapes.push(Shape { fill: None, stroke: Some(0x008000), stroke_twips: 40, dash: LineDash::Dash, ..shape(51, 11, ShapeKind::Ellipse) });
        s.layout.shapes.push(Shape { stroke_twips: 30, head: Arrowhead::Oval, tail: Arrowhead::Triangle, ..shape(52, 12, ShapeKind::Line) });
        s.layout.shapes.push(Shape {
            flip: true,
            head: Arrowhead::Stealth,
            tail: Arrowhead::Open,
            dash: LineDash::LongDashDot,
            ..shape(53, 13, ShapeKind::Line)
        });
        s
    }

    type Look = (ShapeKind, Option<u32>, Option<u32>, Option<Gradient>, LineDash, Arrowhead, Arrowhead, bool);

    fn looks(s: &State) -> Vec<Look> {
        s.layout.shapes.iter().map(|x| (x.kind, x.fill, x.stroke, x.gradient, x.dash, x.head, x.tail, x.flip)).collect()
    }

    fn convert(s: &State, format: Format) -> State {
        let bytes = RichDocument::export_snapshot(s.clone(), format).unwrap_or_else(|e| panic!("{format:?}: {e:?}"));
        RichDocument::decode(&bytes, format).unwrap_or_else(|e| panic!("{format:?}: {e:?}")).state().clone()
    }

    #[test]
    fn gradients_dashes_and_arrowheads_survive_docx_odt_and_rtf() {
        let original = drawn();
        let expected = looks(&original);
        let docx = convert(&original, Format::Docx);
        assert_eq!(looks(&docx), expected, "DOCX");
        assert_eq!(looks(&convert(&docx, Format::Docx)), expected, "DOCX -> DOCX");
        let odt = convert(&docx, Format::Odt);
        assert_eq!(looks(&odt), expected, "DOCX -> ODT");
        assert_eq!(looks(&convert(&odt, Format::Odt)), expected, "ODT -> ODT");
        assert_eq!(looks(&convert(&odt, Format::Docx)), expected, "ODT -> DOCX");
        let rtf = convert(&docx, Format::Rtf);
        assert_eq!(looks(&rtf), expected, "DOCX -> RTF");
        assert_eq!(looks(&convert(&rtf, Format::Docx)), expected, "RTF -> DOCX");
        assert_eq!(looks(&convert(&rtf, Format::Rtf)), expected, "RTF -> RTF");
    }

    #[test]
    fn gradient_angles_and_every_dash_survive_each_format() {
        let dashes = [LineDash::Dot, LineDash::Dash, LineDash::DashDot, LineDash::LongDash, LineDash::LongDashDot, LineDash::LongDashDotDot];
        let heads = [Arrowhead::Triangle, Arrowhead::Stealth, Arrowhead::Open, Arrowhead::Diamond, Arrowhead::Oval, Arrowhead::None];
        let mut s = State::default();
        s.blocks = (10..16).map(|id| Block::Paragraph(paragraph(id, "Text"))).collect();
        s.next_id = 100;
        for (k, (dash, head)) in dashes.into_iter().zip(heads).enumerate() {
            let id = 10 + k as u64;
            s.layout.shapes.push(Shape {
                fill: Some(0x112233),
                gradient: Some(Gradient { to: 0xAABBCC, angle: [0, 45, 90, 135, 180, 270][k] }),
                dash,
                ..shape(50 + k as u64, id, ShapeKind::Rectangle)
            });
            s.layout.shapes.push(Shape { head, tail: heads[5 - k], dash, ..shape(60 + k as u64, id, ShapeKind::Line) });
        }
        let expected = looks(&s);
        for format in [Format::Docx, Format::Odt, Format::Rtf] {
            assert_eq!(looks(&convert(&s, format)), expected, "{format:?}");
        }
    }

    #[test]
    fn odt_reads_no_fill_and_libreoffice_definitions() {
        // An explicit draw:fill="none" is no fill (not LibreOffice's default blue); LibreOffice's own gradient,
        // dash and marker definitions are read by their meaning.
        let styles = r##"<office:document-styles xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:version="1.3"><office:styles><draw:gradient draw:name="Gradient_20_1" draw:style="linear" draw:start-color="#ff0000" draw:end-color="#0000ff" draw:angle="90deg" draw:border="0%"/><draw:stroke-dash draw:name="Long_20_Dash" draw:display-name="Long Dash" draw:style="rect" draw:dots1="1" draw:dots1-length="400%" draw:distance="300%"/><draw:stroke-dash draw:name="Dot" draw:style="rect" draw:dots1="1" draw:dots1-length="100%" draw:distance="100%"/><draw:marker draw:name="msArrowEnd_20_5" draw:display-name="msArrowEnd 5" svg:viewBox="0 0 300 300" svg:d="M150 0l150 300h-300z"/><draw:marker draw:name="msArrowOvalEnd_20_5" draw:display-name="msArrowOvalEnd 5" svg:viewBox="0 0 300 300" svg:d="M150 0l75 21 54 54 21 75-21 75-54 54-75 21z"/></office:styles></office:document-styles>"##;
        let content = r##"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:version="1.3"><office:automatic-styles><style:style style:name="gr1" style:family="graphic"><style:graphic-properties draw:stroke="dash" draw:stroke-dash="Long_20_Dash" svg:stroke-width="0.0138in" svg:stroke-color="#000000" draw:fill="gradient" draw:fill-gradient-name="Gradient_20_1" style:wrap="run-through" style:run-through="foreground"/></style:style><style:style style:name="gr2" style:family="graphic"><style:graphic-properties draw:stroke="solid" svg:stroke-color="#000000" draw:fill="none"/></style:style><style:style style:name="gr3" style:family="graphic"><style:graphic-properties draw:stroke="dash" draw:stroke-dash="Dot" svg:stroke-width="0.0138in" svg:stroke-color="#000000" draw:marker-start="msArrowOvalEnd_20_5" draw:marker-start-width="0.0827in" draw:marker-end="msArrowEnd_20_5" draw:marker-end-width="0.0827in" draw:fill="none"/></style:style></office:automatic-styles><office:body><office:text><text:p><draw:rect draw:style-name="gr1" text:anchor-type="paragraph" svg:x="0in" svg:y="0in" svg:width="1in" svg:height="0.5in"/><draw:ellipse draw:style-name="gr2" text:anchor-type="paragraph" svg:x="0in" svg:y="0in" svg:width="1in" svg:height="0.5in"/><draw:line draw:style-name="gr3" text:anchor-type="paragraph" svg:x1="1in" svg:y1="0in" svg:x2="0in" svg:y2="0.5in"/>Text</text:p></office:text></office:body></office:document-content>"##;
        let mut bytes = Vec::new();
        {
            use std::io::Write;
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
            let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            zip.start_file("mimetype", stored).unwrap();
            zip.write_all(b"application/vnd.oasis.opendocument.text").unwrap();
            for (name, data) in [("content.xml", content), ("styles.xml", styles)] {
                zip.start_file(name, stored).unwrap();
                zip.write_all(data.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        let s = RichDocument::decode(&bytes, Format::Odt).unwrap().state().clone();
        let got = looks(&s);
        assert_eq!(got[0], (ShapeKind::Rectangle, Some(0xFF0000), Some(0), Some(Gradient { to: 0x0000FF, angle: 0 }), LineDash::Dash, Arrowhead::None, Arrowhead::None, false));
        assert_eq!(got[1], (ShapeKind::Ellipse, None, Some(0), None, LineDash::Solid, Arrowhead::None, Arrowhead::None, false));
        // The line is drawn from right to left, so its start (the oval) is the DOC42 line's end.
        assert_eq!(got[2], (ShapeKind::Line, None, Some(0), None, LineDash::Dot, Arrowhead::Triangle, Arrowhead::Oval, true));
        // Saved again, the definitions are DOC42's own and still mean the same.
        let again = convert(&s, Format::Odt);
        assert_eq!(looks(&again), got);
    }

    fn box_text(s: &State) -> Vec<(String, bool, Option<u32>, String, u16)> {
        let text_box = s.layout.shapes.iter().find(|x| x.kind == ShapeKind::TextBox).expect("a text box");
        text_box
            .paragraphs
            .iter()
            .flat_map(|p| p.runs.iter())
            .filter(|r| !r.text.is_empty())
            .map(|r| (r.text.clone(), r.style.bold, r.style.color, r.style.font.clone(), r.style.size_half_points))
            .collect()
    }

    #[test]
    fn rtf_text_boxes_keep_their_formatting() {
        let mut s = State::default();
        s.blocks = vec![Block::Paragraph(paragraph(10, "Body"))];
        s.next_id = 100;
        let bold = TextStyle { bold: true, font: "Georgia".into(), size_half_points: 28, ..TextStyle::default() };
        let red = TextStyle { color: Some(0xC00000), ..TextStyle::default() };
        let mut second = paragraph(22, "Second line");
        second.style.alignment = Alignment::Center;
        s.layout.shapes.push(Shape {
            paragraphs: vec![
                Paragraph {
                    id: 21,
                    style: ParagraphStyle::default(),
                    runs: vec![Run { text: "Bold ".into(), style: bold, link: None }, Run { text: "red".into(), style: red, link: None }],
                },
                second,
            ],
            fill: Some(0xFFFFEE),
            ..shape(50, 10, ShapeKind::TextBox)
        });
        let expected = vec![
            ("Bold ".to_string(), true, None, "Georgia".to_string(), 28),
            ("red".to_string(), false, Some(0xC00000), "Arial".to_string(), 24),
            ("Second line".to_string(), false, None, "Arial".to_string(), 24),
        ];
        let rtf = convert(&s, Format::Rtf);
        assert_eq!(box_text(&rtf), expected, "RTF");
        let paragraphs = &rtf.layout.shapes[0].paragraphs;
        assert_eq!(paragraphs.len(), 2);
        assert_eq!(paragraphs[1].style.alignment, Alignment::Center);
        let again = convert(&rtf, Format::Rtf);
        assert_eq!(box_text(&again), expected, "RTF -> RTF");
        let docx = convert(&rtf, Format::Docx);
        assert_eq!(box_text(&docx), expected, "RTF -> DOCX");
        assert_eq!(docx.layout.shapes[0].paragraphs[1].style.alignment, Alignment::Center);
        // Ids stay unique: the text box paragraphs do not reuse the body's.
        let body: Vec<u64> = rtf.blocks.iter().filter_map(|b| if let Block::Paragraph(p) = b { Some(p.id) } else { None }).collect();
        assert!(paragraphs.iter().all(|p| !body.contains(&p.id)), "{body:?}");
    }

    #[test]
    fn rtf_text_box_text_the_reader_refuses_is_read_as_plain_text() {
        let rtf = br"{\rtf1\ansi\deff0{\fonttbl{\f0 Arial;}}{\shp{\*\shpinst\shpleft0\shptop0\shpright1440\shpbottom720\shpbxcolumn\shpbypara\shpwr3{\sp{\sn shapeType}{\sv 202}}{\shptxt \trowd\cellx1000\intbl Cell \cell\row Plain text\par}}}\pard Body\par}";
        let s = RichDocument::decode(rtf, Format::Rtf).unwrap().state().clone();
        let text: String = s.layout.shapes[0].paragraphs.iter().flat_map(|p| p.runs.iter()).map(|r| r.text.as_str()).collect();
        // A table in a text box is not kept: its text is.
        assert_eq!(text, "Cell Plain text");
    }
}
