//! Presentation editing commands, as JSON: `{"command": "...", ...}`. Slides are addressed by index (`slide`),
//! objects by their slide-local id. The toolbar, inspector, canvas gestures and the assistant send the same commands.
//!
//! Slides: `add_slide {after?, layout?, title?, body?, notes?}` (layouts: title, title-content, section, two-content,
//! title-only, blank), `duplicate_slide`, `delete_slide`, `move_slide {from, to}`, `set_hidden {hidden}`,
//! `set_notes {notes}`, `edit_slide {title?, body?, notes?}` (outline fields), `set_theme {name|null}`.
//! Objects: `insert {kind: text|rectangle|ellipse|line|shape|table|picture, preset?, rows?, columns?, text?, x?, y?,
//! width?, height?}` (picture bytes travel beside the request), `update {objects: [{id, x?, y?, width?, height?,
//! rotation?, fill?, stroke?, fillVisible?, strokeVisible?}]}`, `set_text {object, text? | paragraphs?}`,
//! `format {objects, bold?, italic?, underline?, points?, family?, color?, align?, bullet?}`,
//! `set_cells {object, cells}`, `table {object, action: addRow|addColumn|deleteRow|deleteColumn, index}`,
//! `arrange {objects, to: front|back|forward|backward}`, `align {objects, mode}`, `delete_objects {objects}`,
//! `duplicate_objects {objects}`.
//! Also: `set_layout {layout}` (replaces the slide's title and body boxes by the layout's, keeping their text),
//! The old layout's other empty text boxes go as well.
//! `insert {kind: chart, chartType?, grid?, title?}` (a chart with sample data unless `grid` gives tab-separated data:
//! a header row of series names, then a category and its values per row), `set_chart {object, chartType?, grid?,
//! title?, legend?}` and `format_runs {object, paragraph, from, to, bold?, italic?, underline?, points?, family?,
//! color?}` (character formatting of characters `from..to` of one paragraph of a text box).
use super::Deck;
use crate::Result;
use ppt42_core::{chart::Chart, geometry::Preset, theme::Theme, ObjectAlignment, ObjectKind, RichParagraph, RichRun, SlideObject, TextAlign, TextStyle};
use serde::Deserialize;
use serde_json::{json, Value};

const MAX_TEXT: usize = 32_768;

fn field<T: for<'de> Deserialize<'de>>(command: &Value, name: &str) -> Result<T> {
    serde_json::from_value(command.get(name).cloned().unwrap_or(Value::Null))
        .map_err(|e| format!("Invalid {name}: {e}"))
}

fn optional<T: for<'de> Deserialize<'de>>(command: &Value, name: &str) -> Result<Option<T>> {
    match command.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|e| format!("Invalid {name}: {e}")),
    }
}

fn color(value: &str) -> Result<[u8; 3]> {
    let hex = value.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    let hex = hex.ok_or("Expected a color in #RRGGBB format")?;
    let v = u32::from_str_radix(hex, 16).map_err(|e| e.to_string())?;
    Ok([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

fn align(value: &str) -> Result<TextAlign> {
    match value {
        "left" | "Left" => Ok(TextAlign::Left),
        "center" | "Center" => Ok(TextAlign::Center),
        "right" | "Right" => Ok(TextAlign::Right),
        other => Err(format!("Unknown alignment: {other}")),
    }
}

fn finite(v: f64, name: &str) -> Result<f64> {
    if v.is_finite() && v.abs() <= 100_000.0 { Ok(v) } else { Err(format!("Invalid {name}")) }
}

pub(super) fn run(d: &mut Deck, command: Value, media: &[u8]) -> Result<Value> {
    let name = command.get("command").and_then(Value::as_str).ok_or("A command needs a \"command\" name")?.to_owned();
    if name != "add_slide" && name != "set_theme" && name != "move_slide" {
        let slide: usize = field(&command, "slide")?;
        d.deck.select(slide).map_err(|_| format!("There is no slide {}", slide.saturating_add(1)))?;
    }
    match name.as_str() {
        "add_slide" => add_slide(d, &command),
        "duplicate_slide" => {
            let id = current_identity(d);
            if !d.can_duplicate(id) {
                return Err("This slide cannot be duplicated without losing its notes".into());
            }
            d.deck.duplicate()?;
            Ok(json!({ "slide": d.deck.current() }))
        }
        "delete_slide" => {
            let id = current_identity(d);
            if !d.can_delete(id) {
                return Err("This slide cannot be deleted".into());
            }
            d.deck.delete()?;
            Ok(json!({ "slide": d.deck.current() }))
        }
        "move_slide" => {
            let from: usize = field(&command, "from")?;
            let to: usize = field(&command, "to")?;
            d.deck.move_slide(from, to)?;
            Ok(json!({ "slide": d.deck.current() }))
        }
        "set_hidden" => {
            if !d.can_hide(current_identity(d)) {
                return Err("This slide's visibility cannot be changed in this file".into());
            }
            d.deck.set_hidden(field(&command, "hidden")?)?;
            Ok(Value::Null)
        }
        "set_notes" => {
            let notes: String = field(&command, "notes")?;
            set_notes(d, &notes)?;
            Ok(Value::Null)
        }
        "edit_slide" => edit_slide(d, &command),
        "set_theme" => {
            let name: Option<String> = optional(&command, "name")?;
            let theme = match name {
                Some(n) => Some(Theme::built_in(&n).ok_or_else(|| format!("Unknown theme: {n}"))?),
                None => None,
            };
            let before = theme_text(d.deck.theme());
            d.deck.set_theme(theme)?;
            retheme_text(d, &before, &theme_text(d.deck.theme()))?;
            Ok(Value::Null)
        }
        "set_layout" => set_layout(d, &command),
        "set_chart" => set_chart(d, &command),
        "format_runs" => format_runs(d, &command),
        "insert" => insert(d, &command, media),
        "update" => update(d, &command),
        "set_text" => set_text(d, &command),
        "format" => format(d, &command),
        "set_cells" => set_cells(d, &command),
        "table" => table(d, &command),
        "arrange" => {
            let ids: Vec<u64> = field(&command, "objects")?;
            let to: String = field(&command, "to")?;
            let ordered = ordered(d, &ids)?;
            match to.as_str() {
                "front" => ordered.iter().try_for_each(|id| d.deck.arrange_object(*id, true))?,
                "back" => ordered.iter().rev().try_for_each(|id| d.deck.arrange_object(*id, false))?,
                "forward" => ordered.iter().rev().try_for_each(|id| d.deck.step_object(*id, true))?,
                "backward" => ordered.iter().try_for_each(|id| d.deck.step_object(*id, false))?,
                other => return Err(format!("Unknown arrangement: {other}")),
            }
            Ok(Value::Null)
        }
        "align" => {
            let ids: Vec<u64> = field(&command, "objects")?;
            let mode: String = field(&command, "mode")?;
            let mode = match mode.as_str() {
                "left" => ObjectAlignment::Left,
                "center" => ObjectAlignment::Center,
                "right" => ObjectAlignment::Right,
                "top" => ObjectAlignment::Top,
                "middle" => ObjectAlignment::Middle,
                "bottom" => ObjectAlignment::Bottom,
                "distributeHorizontal" => ObjectAlignment::DistributeHorizontal,
                "distributeVertical" => ObjectAlignment::DistributeVertical,
                other => return Err(format!("Unknown alignment: {other}")),
            };
            d.deck.align_objects(&ids, mode)?;
            Ok(Value::Null)
        }
        "delete_objects" => {
            let ids: Vec<u64> = field(&command, "objects")?;
            d.deck.delete_objects(&ids)?;
            Ok(Value::Null)
        }
        "duplicate_objects" => {
            let ids: Vec<u64> = field(&command, "objects")?;
            let created = d.deck.duplicate_objects(&ids)?;
            Ok(json!({ "objects": created }))
        }
        other => Err(format!("Unknown presentation command: {other}")),
    }
}

fn current_identity(d: &Deck) -> u64 {
    d.deck.slides()[d.deck.current()].source_identity()
}

fn objects(d: &Deck) -> &[SlideObject] {
    &d.deck.slides()[d.deck.current()].objects
}

fn object(d: &Deck, id: u64) -> Result<SlideObject> {
    objects(d).iter().find(|o| o.id == id).cloned().ok_or_else(|| format!("There is no object {id} on this slide"))
}

/// The given ids in stacking order (bottom first).
fn ordered(d: &Deck, ids: &[u64]) -> Result<Vec<u64>> {
    if ids.is_empty() || ids.iter().any(|id| !objects(d).iter().any(|o| o.id == *id)) {
        return Err("Select objects on this slide".into());
    }
    Ok(objects(d).iter().map(|o| o.id).filter(|id| ids.contains(id)).collect())
}

fn set_notes(d: &mut Deck, notes: &str) -> Result<()> {
    if d.deck.slides()[d.deck.current()].notes == notes.replace("\r\n", "\n") {
        return Ok(());
    }
    if !d.can_edit_notes(current_identity(d)) {
        return Err("These speaker notes contain formatting this file cannot keep".into());
    }
    d.deck.set_notes(notes)
}

// MARK: - Slides and layouts

struct Placeholder {
    frame: [f64; 4],
    points: f64,
    bold: bool,
    title: bool,
    center: bool,
    bullets: bool,
}

/// Placeholder frames of the built-in layouts, as fractions of the slide (the macOS PPT42 layout picker).
fn layout(name: &str) -> Result<Vec<Placeholder>> {
    let p = |frame: [f64; 4], points: f64, title: bool, center: bool, bullets: bool| Placeholder {
        frame, points, bold: title, title, center, bullets,
    };
    let title = p([0.06, 0.05, 0.88, 0.17], 32.0, true, false, false);
    Ok(match name {
        "title" => vec![p([0.08, 0.28, 0.84, 0.24], 40.0, true, true, false), p([0.15, 0.56, 0.70, 0.14], 22.0, false, true, false)],
        "title-content" => vec![title, p([0.06, 0.26, 0.88, 0.66], 20.0, false, false, true)],
        "section" => vec![p([0.08, 0.36, 0.84, 0.2], 36.0, true, false, false), p([0.08, 0.58, 0.84, 0.12], 18.0, false, false, false)],
        "two-content" => vec![
            title,
            p([0.06, 0.26, 0.43, 0.66], 18.0, false, false, true),
            p([0.51, 0.26, 0.43, 0.66], 18.0, false, false, true),
        ],
        "title-only" => vec![title],
        "blank" => vec![],
        other => return Err(format!("Unknown layout: {other}")),
    })
}

fn add_slide(d: &mut Deck, command: &Value) -> Result<Value> {
    if !d.can_add() {
        return Err("Slides cannot be added to this file".into());
    }
    let after: Option<usize> = optional(command, "after")?;
    if let Some(after) = after {
        d.deck.select(after).map_err(|_| format!("There is no slide {}", after.saturating_add(1)))?;
    } else {
        let last = d.deck.slides().len() - 1;
        d.deck.select(last)?;
    }
    d.deck.add()?;
    let name: Option<String> = optional(command, "layout")?;
    let texts = [optional::<String>(command, "title")?, optional::<String>(command, "body")?];
    place_layout(d, &name.unwrap_or_else(|| "title-content".into()), &texts)?;
    let notes: Option<String> = optional(command, "notes")?;
    if let Some(notes) = notes.filter(|n| !n.is_empty()) {
        set_notes(d, &notes)?;
    }
    Ok(json!({ "slide": d.deck.current() }))
}

/// Heading font, body font and text colour that new text takes from a theme (or from no theme).
fn theme_text(theme: Option<&Theme>) -> (String, String, [u8; 3]) {
    theme.map_or(("Arial".to_owned(), "Arial".to_owned(), [0, 0, 0]), |t| (t.major_font.clone(), t.minor_font.clone(), t.text()))
}

/// Text that still has the previous theme's colour and fonts follows the new theme, the way theme colour and font
/// references do in PowerPoint and PPT42; text with colours or fonts of its own keeps them. Imported text whose
/// formatting the file cannot rewrite is left as it is.
fn retheme_text(d: &mut Deck, from: &(String, String, [u8; 3]), to: &(String, String, [u8; 3])) -> Result<()> {
    if from == to {
        return Ok(());
    }
    let current = d.deck.current();
    // When both theme fonts are the same, the slide's title text takes the heading font and the rest the body font.
    let restyle = |style: &mut TextStyle, title: bool| {
        let mut changed = false;
        if style.color == from.2 {
            style.color = to.2;
            changed = true;
        }
        let family = match (style.family == from.0, style.family == from.1) {
            (true, true) => Some(if title { &to.0 } else { &to.1 }),
            (true, false) => Some(&to.0),
            (false, true) => Some(&to.1),
            (false, false) => None,
        };
        if let Some(family) = family.filter(|f| **f != style.family) {
            style.family = family.clone();
            changed = true;
        }
        changed
    };
    for index in 0..d.deck.slides().len() {
        let identity = d.deck.slides()[index].source_identity();
        let title = d.text_slots(&d.deck.slides()[index])[0];
        let changed: Vec<SlideObject> = d.deck.slides()[index]
            .objects
            .iter()
            .filter(|o| !d.is_original(identity, o.id) || d.can_edit_rich(identity, o.id))
            .filter_map(|o| {
                let mut o = o.clone();
                let heading = title == Some(o.id);
                let mut changed = restyle(&mut o.text_style, heading);
                for run in o.paragraphs.iter_mut().flat_map(|p| p.runs.iter_mut()) {
                    changed |= restyle(&mut run.style, heading);
                }
                changed.then_some(o)
            })
            .collect();
        if changed.is_empty() {
            continue;
        }
        d.deck.select(index)?;
        for o in changed {
            d.deck.update_object(o)?;
        }
    }
    d.deck.select(current)?;
    Ok(())
}

/// Text boxes of a layout on the current slide, with optional title and body text.
pub(super) fn place_layout(d: &mut Deck, name: &str, texts: &[Option<String>; 2]) -> Result<()> {
    let (w, h) = d.space();
    let scale = d.text_scale();
    let (major, minor, ink) = theme_text(d.deck.theme());
    for (i, place) in layout(name)?.into_iter().enumerate() {
        let text = texts.get(i.min(1)).cloned().flatten().filter(|_| i < 2).unwrap_or_default();
        if text.len() > MAX_TEXT {
            return Err("The slide text is too long".into());
        }
        let id = d.deck.insert_object(ObjectKind::Text, String::new())?;
        let mut o = object(d, id)?;
        let [x, y, fw, fh] = place.frame;
        (o.x, o.y, o.width, o.height) = (x * w, y * h, fw * w, fh * h);
        o.fill_visible = false;
        o.stroke_visible = false;
        o.text_style = TextStyle {
            family: if place.title { major.clone() } else { minor.clone() },
            points: (place.points * scale).clamp(1.0, 512.0),
            bold: place.bold,
            color: ink,
            align: if place.center { TextAlign::Center } else { TextAlign::Left },
            ..TextStyle::default()
        };
        fill_text(&mut o, &text, place.bullets);
        d.deck.update_object(o)?;
    }
    Ok(())
}

/// Sets plain text in an object's own style; bulleted text becomes one bulleted paragraph per line.
fn fill_text(o: &mut SlideObject, text: &str, bullets: bool) {
    o.text = text.replace("\r\n", "\n");
    o.paragraphs.clear();
    if bullets && !o.text.is_empty() {
        o.paragraphs = o
            .text
            .split('\n')
            .map(|line| RichParagraph {
                runs: vec![RichRun { text: line.into(), style: o.text_style.clone() }],
                align: o.text_style.align,
                bullet: !line.is_empty(),
            })
            .collect();
    }
}

/// Outline fields (the assistant's slide text): the title and first body text box, or the slide's own text.
fn edit_slide(d: &mut Deck, command: &Value) -> Result<Value> {
    let index = d.deck.current();
    let [old_title, old_body] = d.outline(&d.deck.slides()[index]);
    let title: Option<String> = optional(command, "title")?;
    let body: Option<String> = optional(command, "body")?;
    let notes: Option<String> = optional(command, "notes")?;
    let slide_id = current_identity(d);
    let slots = d.text_slots(&d.deck.slides()[index]);
    let texts: Vec<u64> = objects(d).iter().filter(|o| o.kind == ObjectKind::Text).map(|o| o.id).collect();
    let native = d.deck.slides()[index].title.is_empty() && d.deck.slides()[index].body.is_empty();
    for (slot, before, after, is_title) in [(slots[0], &old_title, title, true), (slots[1], &old_body, body, false)] {
        let Some(after) = after else { continue };
        if &after == before {
            continue;
        }
        if after.len() > MAX_TEXT {
            return Err("The slide text is too long".into());
        }
        match slot {
            Some(id) if native => {
                if !d.can_edit_text(slide_id, id) {
                    return Err("This text box contains formatting this file cannot keep".into());
                }
                let mut o = object(d, id)?;
                let bullets = o.paragraphs.iter().any(|p| p.bullet);
                if let Some(first) = o.paragraphs.first().and_then(|p| p.runs.first()) {
                    o.text_style = first.style.clone();
                }
                fill_text(&mut o, &after, bullets);
                d.deck.update_object(o)?;
            }
            None if native => {
                let (w, h) = d.space();
                let id = d.deck.insert_object(ObjectKind::Text, String::new())?;
                let mut o = object(d, id)?;
                (o.x, o.y, o.width, o.height) = if is_title {
                    (0.06 * w, 0.05 * h, 0.88 * w, 0.17 * h)
                } else {
                    (0.06 * w, 0.26 * h, 0.88 * w, 0.66 * h)
                };
                o.fill_visible = false;
                o.stroke_visible = false;
                o.text_style.points = (if is_title { 32.0 } else { 20.0 } * d.text_scale()).clamp(1.0, 512.0);
                o.text_style.bold = is_title;
                fill_text(&mut o, &after, !is_title);
                d.deck.update_object(o)?;
                if is_title {
                    // The title is the first text box of a slide without placeholders.
                    while let Some(first) = objects(d).iter().position(|o| texts.contains(&o.id)) {
                        let at = objects(d).iter().position(|o| o.id == id).unwrap_or(0);
                        if at < first {
                            break;
                        }
                        d.deck.step_object(id, false)?;
                    }
                }
            }
            _ => {
                let slide = &d.deck.slides()[index];
                let (t, b) = if is_title { (after, slide.body.clone()) } else { (slide.title.clone(), after) };
                d.deck.edit(t, b)?;
            }
        }
    }
    if let Some(notes) = notes {
        set_notes(d, &notes)?;
    }
    Ok(Value::Null)
}

// MARK: - Objects

fn insert(d: &mut Deck, command: &Value, media: &[u8]) -> Result<Value> {
    let kind: String = field(command, "kind")?;
    let text: String = optional(command, "text")?.unwrap_or_default();
    if text.len() > MAX_TEXT {
        return Err("The text is too long".into());
    }
    let (w, h) = d.space();
    let id = match kind.as_str() {
        "text" => d.deck.insert_object(ObjectKind::Text, String::new())?,
        "rectangle" => d.deck.insert_object(ObjectKind::Rectangle, String::new())?,
        "ellipse" => d.deck.insert_object(ObjectKind::Ellipse, String::new())?,
        "line" => d.deck.insert_object(ObjectKind::Line, String::new())?,
        "shape" => {
            let preset: String = field(command, "preset")?;
            d.deck.insert_preset(Preset::new(&preset)?)?
        }
        "table" => {
            let rows: usize = field(command, "rows")?;
            let columns: usize = field(command, "columns")?;
            d.deck.insert_table(rows, columns)?
        }
        "picture" => {
            let width: f64 = field(command, "width")?;
            let height: f64 = field(command, "height")?;
            if media.is_empty() {
                return Err("No picture to insert".into());
            }
            suite42_app::slides::scene::decode_image(media).map_err(|e| format!("This picture cannot be read: {e}"))?;
            d.deck.insert_picture_sized(media.to_vec(), finite(width, "width")?, finite(height, "height")?)?
        }
        "chart" => {
            if !text.is_empty() {
                return Err("A chart has no text; give its data as grid".into());
            }
            let mut chart = Chart::sample();
            chart_options(&mut chart, command)?;
            d.deck.insert_chart(chart)?
        }
        other => return Err(format!("Unknown object kind: {other}")),
    };
    let mut o = object(d, id)?;
    let theme = d.deck.theme().cloned();
    match kind.as_str() {
        "text" => {
            o.fill_visible = false;
            o.stroke_visible = false;
            o.width = (w * 0.4).min(o.width.max(w * 0.4));
            o.height = h * 0.12;
            o.text_style.points = (18.0 * d.text_scale()).clamp(1.0, 512.0);
        }
        "table" => {
            o.width = w * 0.6;
            o.height = (o.cells.len() as f64 * h * 0.07).min(h * 0.8);
            o.fill = [255, 255, 255];
            o.stroke = [90, 90, 90];
        }
        "line" => {
            o.height = 1.0;
        }
        _ => {}
    }
    if let Some(t) = &theme {
        if matches!(kind.as_str(), "rectangle" | "ellipse" | "shape") {
            o.fill = t.accent(0);
            o.stroke = t.accent(0).map(|v| (f64::from(v) * 0.7) as u8);
            o.text_style.color = t.background();
        }
        if kind == "line" {
            o.stroke = t.text();
        }
    }
    if !text.is_empty() {
        fill_text(&mut o, &text, false);
    }
    if let Some(v) = optional::<f64>(command, "x")? {
        o.x = finite(v, "x")?;
    } else {
        o.x = (w - o.width) / 2.0;
    }
    if let Some(v) = optional::<f64>(command, "y")? {
        o.y = finite(v, "y")?;
    } else {
        o.y = (h - o.height) / 2.0;
    }
    if kind != "picture" {
        if let Some(v) = optional::<f64>(command, "width")? {
            o.width = finite(v, "width")?.max(1.0);
        }
        if let Some(v) = optional::<f64>(command, "height")? {
            o.height = finite(v, "height")?.max(1.0);
        }
    }
    d.deck.update_object(o)?;
    Ok(json!({ "object": id }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Change {
    id: u64,
    x: Option<f64>,
    y: Option<f64>,
    width: Option<f64>,
    height: Option<f64>,
    rotation: Option<f64>,
    fill: Option<String>,
    stroke: Option<String>,
    fill_visible: Option<bool>,
    stroke_visible: Option<bool>,
}

fn update(d: &mut Deck, command: &Value) -> Result<Value> {
    let changes: Vec<Change> = field(command, "objects")?;
    let slide = current_identity(d);
    let mut list = Vec::new();
    for c in changes {
        let mut o = object(d, c.id)?;
        if let Some(v) = c.x { o.x = finite(v, "x")?; }
        if let Some(v) = c.y { o.y = finite(v, "y")?; }
        if let Some(v) = c.width { o.width = finite(v, "width")?.max(0.1); }
        if let Some(v) = c.height { o.height = finite(v, "height")?.max(0.1); }
        if let Some(v) = c.rotation {
            let v = finite(v, "rotation")?.rem_euclid(360.0);
            if (v - o.rotation_degrees.rem_euclid(360.0)).abs() > 1e-9 {
                if !d.can_rotate(slide, o.id) {
                    return Err("This object is flipped in a way that cannot be rotated here".into());
                }
                o.rotation_degrees = if v > 180.0 { v - 360.0 } else { v };
            }
        }
        if let Some(v) = &c.fill { o.fill = color(v)?; }
        if let Some(v) = &c.stroke { o.stroke = color(v)?; }
        if let Some(v) = c.fill_visible { o.fill_visible = v; }
        if let Some(v) = c.stroke_visible { o.stroke_visible = v; }
        list.push(o);
    }
    if !list.is_empty() {
        d.deck.update_objects(list)?;
    }
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunIn {
    text: String,
    #[serde(default)]
    family: Option<String>,
    #[serde(default)]
    points: Option<f64>,
    #[serde(default)]
    bold: Option<bool>,
    #[serde(default)]
    italic: Option<bool>,
    #[serde(default)]
    underline: Option<bool>,
    #[serde(default)]
    color: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ParagraphIn {
    runs: Vec<RunIn>,
    #[serde(default)]
    align: Option<String>,
    #[serde(default)]
    bullet: bool,
}

fn editable_text(d: &Deck, o: &SlideObject) -> Result<()> {
    if !matches!(o.kind, ObjectKind::Text | ObjectKind::Rectangle | ObjectKind::Ellipse) {
        return Err("This object has no text".into());
    }
    if !d.can_edit_text(current_identity(d), o.id) {
        return Err("This text box contains formatting this file cannot keep".into());
    }
    Ok(())
}

fn set_text(d: &mut Deck, command: &Value) -> Result<Value> {
    let id: u64 = field(command, "object")?;
    let mut o = object(d, id)?;
    editable_text(d, &o)?;
    let paragraphs: Option<Vec<ParagraphIn>> = optional(command, "paragraphs")?;
    if let Some(paragraphs) = paragraphs {
        if paragraphs.len() > 2048 {
            return Err("Too many paragraphs".into());
        }
        let base = o.paragraphs.first().and_then(|p| p.runs.first()).map_or(o.text_style.clone(), |r| r.style.clone());
        let mut out = Vec::new();
        for p in paragraphs {
            let mut runs = Vec::new();
            for r in p.runs {
                let mut style = base.clone();
                if let Some(v) = r.family.filter(|f| !f.trim().is_empty() && f.len() <= 256) { style.family = v; }
                if let Some(v) = r.points { style.points = finite(v, "size")?.clamp(1.0, 512.0); }
                if let Some(v) = r.bold { style.bold = v; }
                if let Some(v) = r.italic { style.italic = v; }
                if let Some(v) = r.underline { style.underline = v; }
                if let Some(v) = &r.color { style.color = color(v)?; }
                if r.text.contains(['\n', '\r']) {
                    return Err("A run cannot contain a line break".into());
                }
                // Neighbouring runs in one style are one run.
                match runs.last_mut() {
                    Some(RichRun { text, style: last }) if *last == style => text.push_str(&r.text),
                    _ => runs.push(RichRun { text: r.text, style }),
                }
            }
            let align = match p.align { Some(a) => align(&a)?, None => base.align };
            if runs.is_empty() {
                runs.push(RichRun { text: String::new(), style: base.clone() });
            }
            out.push(RichParagraph { runs, align, bullet: p.bullet });
        }
        let text = out.iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n");
        if text.len() > MAX_TEXT {
            return Err("The text is too long".into());
        }
        // A single plain paragraph in one style is stored as plain text in that style.
        let plain = out.len() == 1 && out[0].runs.len() == 1 && !out[0].bullet;
        if let Some(first) = out.first().and_then(|p| p.runs.first()) {
            o.text_style = TextStyle { align: out[0].align, ..first.style.clone() };
        }
        if !plain && d.is_original(current_identity(d), o.id) && !d.can_edit_rich(current_identity(d), o.id) {
            return Err("This text box cannot take mixed formatting in this file".into());
        }
        o.text = text;
        o.paragraphs = if plain { Vec::new() } else { out };
    } else {
        let text: String = field(command, "text")?;
        if text.len() > MAX_TEXT {
            return Err("The text is too long".into());
        }
        let bullets = o.paragraphs.iter().any(|p| p.bullet);
        if let Some(first) = o.paragraphs.first().and_then(|p| p.runs.first()) {
            o.text_style = TextStyle { align: o.paragraphs[0].align, ..first.style.clone() };
        }
        fill_text(&mut o, &text, bullets);
    }
    d.deck.update_object(o)?;
    Ok(Value::Null)
}

/// Character and paragraph formatting of whole objects (every run of their text).
fn format(d: &mut Deck, command: &Value) -> Result<Value> {
    let ids: Vec<u64> = field(command, "objects")?;
    let bold: Option<bool> = optional(command, "bold")?;
    let italic: Option<bool> = optional(command, "italic")?;
    let underline: Option<bool> = optional(command, "underline")?;
    let points: Option<f64> = optional(command, "points")?;
    let family: Option<String> = optional(command, "family")?;
    let ink: Option<String> = optional(command, "color")?;
    let alignment: Option<String> = optional(command, "align")?;
    let bullet: Option<bool> = optional(command, "bullet")?;
    let ink = ink.map(|c| color(&c)).transpose()?;
    let alignment = alignment.map(|a| align(&a)).transpose()?;
    let points = points.map(|p| finite(p, "size").map(|p| p.clamp(1.0, 512.0))).transpose()?;
    if family.as_ref().is_some_and(|f| f.trim().is_empty() || f.len() > 256) {
        return Err("Invalid font".into());
    }
    let slide = current_identity(d);
    let mut list = Vec::new();
    for id in ordered(d, &ids)? {
        let mut o = object(d, id)?;
        if !matches!(o.kind, ObjectKind::Text | ObjectKind::Rectangle | ObjectKind::Ellipse) {
            continue;
        }
        if !o.text.is_empty() && !d.can_edit_text(slide, id) {
            return Err("This text box contains formatting this file cannot keep".into());
        }
        let apply = |s: &mut TextStyle| {
            if let Some(v) = bold { s.bold = v; }
            if let Some(v) = italic { s.italic = v; }
            if let Some(v) = underline { s.underline = v; }
            if let Some(v) = points { s.points = v; }
            if let Some(v) = &family { s.family = v.clone(); }
            if let Some(v) = ink { s.color = v; }
            if let Some(v) = alignment { s.align = v; }
        };
        apply(&mut o.text_style);
        if bullet.is_some() && o.paragraphs.is_empty() && !o.text.is_empty() {
            let style = o.text_style.clone();
            o.paragraphs = o.text.split('\n').map(|line| RichParagraph {
                runs: vec![RichRun { text: line.into(), style: style.clone() }], align: style.align, bullet: false,
            }).collect();
        }
        for p in &mut o.paragraphs {
            if let Some(v) = alignment { p.align = v; }
            if let Some(v) = bullet { p.bullet = v && p.runs.iter().any(|r| !r.text.is_empty()); }
            for r in &mut p.runs {
                apply(&mut r.style);
            }
        }
        list.push(o);
    }
    if !list.is_empty() {
        d.deck.update_objects(list)?;
    }
    Ok(Value::Null)
}

fn table_object(d: &Deck, command: &Value) -> Result<SlideObject> {
    let id: u64 = field(command, "object")?;
    let o = object(d, id)?;
    if o.kind != ObjectKind::Table {
        return Err("Select a table".into());
    }
    Ok(o)
}

fn set_cells(d: &mut Deck, command: &Value) -> Result<Value> {
    let mut o = table_object(d, command)?;
    let cells: Vec<Vec<String>> = field(command, "cells")?;
    if cells.len() != o.cells.len() || cells.iter().zip(&o.cells).any(|(a, b)| a.len() != b.len()) {
        return Err("The table size changed; use the table command to add or remove rows and columns".into());
    }
    let slide = current_identity(d);
    for (r, row) in cells.iter().enumerate() {
        for (c, value) in row.iter().enumerate() {
            if value.len() > MAX_TEXT {
                return Err("The cell text is too long".into());
            }
            if value != &o.cells[r][c] && !d.can_edit_cell(slide, o.id, r, c) {
                return Err(format!("Cell {}:{} cannot be changed in this file", r + 1, c + 1));
            }
        }
    }
    o.cells = cells;
    d.deck.update_object(o)?;
    Ok(Value::Null)
}

fn table(d: &mut Deck, command: &Value) -> Result<Value> {
    let mut o = table_object(d, command)?;
    if d.is_original(current_identity(d), o.id) {
        return Err("Rows and columns of this table cannot be changed in this file".into());
    }
    let action: String = field(command, "action")?;
    let index: usize = field(command, "index")?;
    let rows = o.cells.len();
    let columns = o.cells.first().map_or(0, Vec::len);
    match action.as_str() {
        "addRow" if rows < 100 => {
            let at = index.min(rows);
            o.cells.insert(at, vec![String::new(); columns]);
            o.height += o.height / rows as f64;
        }
        "addColumn" if columns < 100 => {
            let at = index.min(columns);
            o.cells.iter_mut().for_each(|r| r.insert(at, String::new()));
        }
        "deleteRow" if rows > 1 && index < rows => {
            o.cells.remove(index);
            o.height -= o.height / rows as f64;
        }
        "deleteColumn" if columns > 1 && index < columns => {
            o.cells.iter_mut().for_each(|r| { r.remove(index); });
        }
        "addRow" | "addColumn" => return Err("A table has at most 100 rows and 100 columns".into()),
        "deleteRow" | "deleteColumn" => return Err("A table keeps at least one row and one column".into()),
        other => return Err(format!("Unknown table action: {other}")),
    }
    d.deck.update_object(o)?;
    Ok(Value::Null)
}

// MARK: - Layouts, charts and runs

/// Applies a built-in layout to the current slide: its title and body boxes (and other empty text boxes) are
/// replaced by the layout's, which take their text. Other objects stay where they are.
fn set_layout(d: &mut Deck, command: &Value) -> Result<Value> {
    let name: String = field(command, "layout")?;
    layout(&name)?;
    let slide = d.deck.slides()[d.deck.current()].clone();
    if !slide.title.is_empty() || !slide.body.is_empty() {
        return Err("This slide keeps its outline text outside text boxes; edit it in the outline".into());
    }
    let [title, body] = d.outline(&slide);
    // The title and body boxes go, and so do the old layout's other empty text boxes (placeholders nobody typed in).
    let mut slots: Vec<u64> = d.text_slots(&slide).into_iter().flatten().collect();
    let empty: Vec<u64> = slide.objects.iter().filter(|o| o.kind == ObjectKind::Text && o.text.is_empty() && !slots.contains(&o.id)).map(|o| o.id).collect();
    slots.extend(empty);
    if !slots.is_empty() {
        d.deck.delete_objects(&slots)?;
    }
    let texts = [Some(title).filter(|t| !t.is_empty()), Some(body).filter(|t| !t.is_empty())];
    let kept = layout(&name)?.len();
    place_layout(d, &name, &texts)?;
    // Any non-empty text beyond the layout's placeholder count goes into a plain text box so nothing is dropped.
    let rest: Vec<String> = texts.iter().skip(kept).flatten().cloned().collect();
    if !rest.is_empty() {
        insert(d, &json!({ "kind": "text", "text": rest.join("\n") }), &[])?;
    }
    Ok(json!({ "slide": d.deck.current() }))
}

/// `chartType` (a label of `ppt42_core::chart::TYPES`, such as "Column" or "Pie"), `grid`, `title` and `legend`.
fn chart_options(chart: &mut Chart, command: &Value) -> Result<()> {
    if let Some(kind) = optional::<String>(command, "chartType")? {
        chart.set_type_label(&kind)?;
    }
    if let Some(grid) = optional::<String>(command, "grid")? {
        chart.set_grid(&grid)?;
    }
    if let Some(title) = optional::<String>(command, "title")? {
        chart.title = title.replace(['\r', '\n'], " ");
    }
    if let Some(legend) = optional::<bool>(command, "legend")? {
        chart.legend = legend;
    }
    if !chart.valid() {
        return Err("Invalid chart data".into());
    }
    Ok(())
}

fn set_chart(d: &mut Deck, command: &Value) -> Result<Value> {
    let id: u64 = field(command, "object")?;
    let mut chart = object(d, id)?.chart.ok_or("Select a chart")?;
    chart_options(&mut chart, command)?;
    d.deck.set_chart(id, chart)?;
    Ok(Value::Null)
}

/// Character formatting of characters `from..to` (Unicode scalar values) of one paragraph of a text box.
fn format_runs(d: &mut Deck, command: &Value) -> Result<Value> {
    let id: u64 = field(command, "object")?;
    let paragraph: usize = field(command, "paragraph")?;
    let from: usize = field(command, "from")?;
    let to: usize = field(command, "to")?;
    let bold: Option<bool> = optional(command, "bold")?;
    let italic: Option<bool> = optional(command, "italic")?;
    let underline: Option<bool> = optional(command, "underline")?;
    let points: Option<f64> = optional(command, "points")?;
    let family: Option<String> = optional(command, "family")?;
    let ink: Option<String> = optional(command, "color")?;
    let ink = ink.map(|c| color(&c)).transpose()?;
    let points = points.map(|p| finite(p, "size").map(|p| p.clamp(1.0, 512.0))).transpose()?;
    if family.as_ref().is_some_and(|f| f.trim().is_empty() || f.len() > 256) {
        return Err("Invalid font".into());
    }
    if bold.is_none() && italic.is_none() && underline.is_none() && points.is_none() && family.is_none() && ink.is_none() {
        return Err("Choose bold, italic, underline, a size, a font or a colour".into());
    }
    if from >= to {
        return Err("Select some text".into());
    }
    let mut o = object(d, id)?;
    editable_text(d, &o)?;
    let slide = current_identity(d);
    if d.is_original(slide, o.id) && !d.can_edit_rich(slide, o.id) {
        return Err("This text box cannot take mixed formatting in this file".into());
    }
    if o.paragraphs.is_empty() {
        let style = o.text_style.clone();
        o.paragraphs = o
            .text
            .split('\n')
            .map(|line| RichParagraph { runs: vec![RichRun { text: line.into(), style: style.clone() }], align: style.align, bullet: false })
            .collect();
    }
    let count = o.paragraphs.len();
    let p = o.paragraphs.get_mut(paragraph).ok_or_else(|| format!("The text box has {count} paragraphs"))?;
    let length: usize = p.runs.iter().map(|r| r.text.chars().count()).sum();
    if to > length {
        return Err(format!("The paragraph has {length} characters"));
    }
    let apply = |s: &mut TextStyle| {
        if let Some(v) = bold { s.bold = v; }
        if let Some(v) = italic { s.italic = v; }
        if let Some(v) = underline { s.underline = v; }
        if let Some(v) = points { s.points = v; }
        if let Some(v) = &family { s.family = v.clone(); }
        if let Some(v) = ink { s.color = v; }
    };
    let mut runs: Vec<RichRun> = Vec::new();
    let mut at = 0;
    for run in std::mem::take(&mut p.runs) {
        let n = run.text.chars().count();
        let (a, b) = (from.clamp(at, at + n) - at, to.clamp(at, at + n) - at);
        let chars: Vec<char> = run.text.chars().collect();
        for (range, styled) in [(0..a, false), (a..b, true), (b..n, false)] {
            if range.is_empty() && !(n == 0 && !styled && range.start == 0 && runs.is_empty()) {
                continue;
            }
            let mut style = run.style.clone();
            if styled {
                apply(&mut style);
            }
            let text: String = chars[range].iter().collect();
            match runs.last_mut() {
                Some(last) if last.style == style => last.text.push_str(&text),
                _ => runs.push(RichRun { text, style }),
            }
        }
        at += n;
    }
    p.runs = runs;
    d.deck.update_object(o)?;
    Ok(Value::Null)
}
