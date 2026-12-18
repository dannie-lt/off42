//! Slides as SVG, drawn from the portable PPT42 scene (`suite42_app::slides::scene`): the same background, master
//! decorations, preset geometry, tables, charts and rich text the PDF export and the Windows/Linux editor draw.
//! Text boxes become `foreignObject` blocks, so the browser wraps and shapes them (bidirectional text included) in
//! the slide's fonts; pictures refer to their bytes by key (`off42-media:KEY`) and the page loads each once.
use super::{hex, Deck};
use crate::Result;
use ppt42_core::{ObjectKind, SlideObject};
use serde_json::{json, Value};
use std::fmt::Write;
use suite42_app::{slides::scene, PathSegment, SceneFont, SceneItem, SceneParagraph, TextAlign};

struct Svg {
    out: String,
    media: Vec<String>,
    text_scale: f64,
    clip: usize,
    /// Marks the next text block as the slide's heading (for screen readers and find-by-role).
    heading: bool,
    /// Vertical over horizontal stretch of slide units to the page (4:3 PPTX geometry is normalized to 16:9): text is
    /// drawn counter-scaled so its letters keep their shape.
    aspect: f64,
}

fn esc(text: &str) -> String {
    let mut s = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => s.push_str("&amp;"),
            '<' => s.push_str("&lt;"),
            '>' => s.push_str("&gt;"),
            '"' => s.push_str("&quot;"),
            '\'' => s.push_str("&#39;"),
            // Characters XML 1.0 does not allow.
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n') => {}
            '\u{fffe}' | '\u{ffff}' => {}
            c => s.push(c),
        }
    }
    s
}

/// A font family name safe inside a CSS declaration inside an attribute.
fn family(name: &str) -> String {
    let clean: String = name.chars().filter(|c| !matches!(c, '"' | '\'' | '\\' | ';' | '<' | '>' | '&' | '{' | '}')).take(128).collect();
    if clean.trim().is_empty() { "Arial".into() } else { clean.trim().into() }
}

fn n(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".into() } else { s.into() }
}

impl Svg {
    fn font_css(&self, font: &SceneFont) -> String {
        let f = family(&font.family);
        format!(
            "font-family:'{f}','Noto Sans',Arial,sans-serif;font-size:{}px;font-weight:{};font-style:{};text-decoration:{}",
            n(font.points / self.text_scale),
            if font.bold { 700 } else { 400 },
            if font.italic { "italic" } else { "normal" },
            if font.underline { "underline" } else { "none" },
        )
    }

    fn text_block(&mut self, x: f64, y: f64, w: f64, h: f64, paragraphs: &[SceneParagraph]) {
        let heading = if std::mem::take(&mut self.heading) { " role=\"heading\" aria-level=\"2\"" } else { "" };
        if (self.aspect - 1.0).abs() > 1e-3 {
            let h = h * self.aspect;
            let _ = write!(
                self.out,
                "<foreignObject x=\"0\" y=\"0\" width=\"{}\" height=\"{}\" transform=\"translate({} {}) scale(1 {})\" overflow=\"visible\"><div xmlns=\"http://www.w3.org/1999/xhtml\" class=\"st\"{heading} style=\"width:{}px;min-height:{}px\">",
                n(w), n(h), n(x), n(y), 1.0 / self.aspect, n(w), n(h)
            );
        } else {
            let _ = write!(
                self.out,
                "<foreignObject x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" overflow=\"visible\"><div xmlns=\"http://www.w3.org/1999/xhtml\" class=\"st\"{heading} style=\"width:{}px;min-height:{}px\">",
                n(x), n(y), n(w), n(h), n(w), n(h)
            );
        }
        for p in paragraphs {
            let align = match p.align {
                TextAlign::Left => "start",
                TextAlign::Center => "center",
                TextAlign::Right => "end",
            };
            let size = p.runs.first().map_or(12.0, |r| r.font.points) / self.text_scale;
            let _ = write!(self.out, "<p dir=\"auto\" style=\"text-align:{align};font-size:{}px\">", n(size));
            if p.bullet {
                self.out.push_str("<span class=\"sb\">•</span>");
            }
            let empty = p.runs.iter().all(|r| r.text.is_empty());
            for r in &p.runs {
                if r.text.is_empty() {
                    continue;
                }
                let _ = write!(
                    self.out,
                    "<span data-font=\"{}\" style=\"{};color:{}\">{}</span>",
                    esc(&family(&r.font.family)),
                    self.font_css(&r.font),
                    hex(r.color),
                    esc(&r.text)
                );
            }
            if empty {
                self.out.push_str("<br/>");
            }
            self.out.push_str("</p>");
        }
        self.out.push_str("</div></foreignObject>");
    }

    fn item(&mut self, item: &SceneItem) {
        match item {
            SceneItem::Rect { x, y, width, height, fill, stroke } => {
                let _ = write!(
                    self.out,
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\" stroke=\"{}\"/>",
                    n(*x), n(*y), n(*width), n(*height), hex(*fill), hex(*stroke)
                );
            }
            SceneItem::Ellipse { x, y, width, height, fill, stroke } => {
                let _ = write!(
                    self.out,
                    "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\" fill=\"{}\" stroke=\"{}\"/>",
                    n(x + width / 2.0), n(y + height / 2.0), n(width / 2.0), n(height / 2.0),
                    fill.map_or("none".into(), hex), stroke.map_or("none".into(), hex)
                );
            }
            SceneItem::VectorPath { segments, fill, stroke } => {
                let mut d = String::new();
                for s in segments {
                    match s {
                        PathSegment::Move(p) => { let _ = write!(d, "M{} {}", n(p.x), n(p.y)); }
                        PathSegment::Line(p) => { let _ = write!(d, "L{} {}", n(p.x), n(p.y)); }
                        PathSegment::Cubic(a, b, c) => {
                            let _ = write!(d, "C{} {} {} {} {} {}", n(a.x), n(a.y), n(b.x), n(b.y), n(c.x), n(c.y));
                        }
                        PathSegment::Close => d.push('Z'),
                    }
                }
                let _ = write!(
                    self.out,
                    "<path d=\"{d}\" fill-rule=\"evenodd\" fill=\"{}\" stroke=\"{}\"/>",
                    fill.map_or("none".into(), hex), stroke.map_or("none".into(), hex)
                );
            }
            SceneItem::Path { points, color, closed } => {
                let pts = points.iter().map(|p| format!("{},{}", n(p.x), n(p.y))).collect::<Vec<_>>().join(" ");
                let _ = write!(
                    self.out,
                    "<{} points=\"{pts}\" fill=\"none\" stroke=\"{}\"/>",
                    if *closed { "polygon" } else { "polyline" }, hex(*color)
                );
            }
            SceneItem::Text { x, y, text, color } => {
                let _ = write!(
                    self.out,
                    "<text x=\"{}\" y=\"{}\" fill=\"{}\" font-size=\"{}\" font-family=\"Arial, sans-serif\">{}</text>",
                    n(*x), n(*y), hex(*color), n(12.0 / self.text_scale), esc(text)
                );
            }
            SceneItem::TextBox { x, y, width, height, text, color, font, align, .. } => {
                if text.is_empty() {
                    return;
                }
                let paragraphs: Vec<SceneParagraph> = text
                    .split('\n')
                    .map(|line| SceneParagraph {
                        runs: vec![suite42_app::SceneRun { text: line.into(), font: font.clone(), color: *color }],
                        align: *align,
                        bullet: false,
                    })
                    .collect();
                self.text_block(*x, *y, *width, *height, &paragraphs);
            }
            SceneItem::RichText { x, y, width, height, paragraphs } => self.text_block(*x, *y, *width, *height, paragraphs),
            SceneItem::Transform { center, degrees, items } => {
                let _ = write!(self.out, "<g transform=\"rotate({} {} {})\">", n(*degrees), n(center.x), n(center.y));
                items.iter().for_each(|i| self.item(i));
                self.out.push_str("</g>");
            }
            SceneItem::ClippedOffset { clip, offset, items } => {
                self.clip += 1;
                let _ = write!(
                    self.out,
                    "<svg x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" viewBox=\"{} {} {} {}\" overflow=\"hidden\"><g transform=\"translate({} {})\">",
                    n(clip.x), n(clip.y), n(clip.width), n(clip.height), n(clip.x), n(clip.y), n(clip.width), n(clip.height),
                    n(offset.x), n(offset.y)
                );
                items.iter().for_each(|i| self.item(i));
                self.out.push_str("</g></svg>");
            }
            SceneItem::OpacityLayer { opacity, items, .. } => {
                let _ = write!(self.out, "<g opacity=\"{}\">", n(f64::from(*opacity) / 255.0));
                items.iter().for_each(|i| self.item(i));
                self.out.push_str("</g>");
            }
            SceneItem::Image { x, y, width, height, .. } => {
                let _ = write!(self.out, "<rect x=\"{}\" y=\"{}\" width=\"{width}\" height=\"{height}\" fill=\"#e5e5e5\"/>", n(*x), n(*y));
            }
            SceneItem::ImageScaled { x, y, width, height, .. } => {
                let _ = write!(self.out, "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#e5e5e5\"/>", n(*x), n(*y), n(*width), n(*height));
            }
        }
    }

    fn picture(&mut self, prefix: &str, o: &SlideObject) {
        let key = media_key(prefix, o);
        let transform = if o.rotation_degrees.rem_euclid(360.0) != 0.0 {
            format!(" transform=\"rotate({} {} {})\"", n(o.rotation_degrees), n(o.x + o.width / 2.0), n(o.y + o.height / 2.0))
        } else {
            String::new()
        };
        let _ = write!(
            self.out,
            "<image x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\" href=\"off42-media:{key}\"{transform}/>",
            n(o.x), n(o.y), n(o.width), n(o.height)
        );
        if !self.media.contains(&key) {
            self.media.push(key);
        }
    }
}

/// A stable key for picture bytes: who holds them and a hash of their content, so a changed picture gets a new key.
fn media_key(prefix: &str, o: &SlideObject) -> String {
    let bytes = &o.media;
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |b: u8| {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    };
    bytes.len().to_le_bytes().into_iter().for_each(&mut feed);
    let edge = 64 * 1024;
    if bytes.len() <= 2 * edge {
        bytes.iter().copied().for_each(&mut feed);
    } else {
        bytes[..edge].iter().chain(&bytes[bytes.len() - edge..]).copied().for_each(&mut feed);
        bytes.iter().step_by(4099).copied().for_each(&mut feed);
    }
    format!("{prefix}{}-{hash:016x}", o.id)
}

/// The image type browsers show, from the leading bytes.
fn mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF8") {
        Some("image/gif")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"BM") {
        Some("image/bmp")
    } else {
        None
    }
}

fn object_json(d: &Deck, slide: u64, o: &SlideObject) -> Value {
    json!({
        "id": o.id,
        "kind": format!("{:?}", o.kind),
        "x": o.x, "y": o.y, "width": o.width, "height": o.height, "rotation": o.rotation_degrees,
        "group": o.group_id,
        "preset": o.preset.as_ref().map(|p| p.name.clone()),
        "fill": hex(o.fill), "stroke": hex(o.stroke), "fillVisible": o.fill_visible, "strokeVisible": o.stroke_visible,
        "text": o.text,
        "style": {
            "family": o.text_style.family, "points": o.text_style.points, "bold": o.text_style.bold,
            "italic": o.text_style.italic, "underline": o.text_style.underline, "color": hex(o.text_style.color),
            "align": format!("{:?}", o.text_style.align).to_lowercase(),
        },
        "paragraphs": o.paragraphs.iter().map(|p| json!({
            "align": format!("{:?}", p.align).to_lowercase(),
            "bullet": p.bullet,
            "runs": p.runs.iter().map(|r| json!({
                "text": r.text, "family": r.style.family, "points": r.style.points, "bold": r.style.bold,
                "italic": r.style.italic, "underline": r.style.underline, "color": hex(r.style.color),
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "cells": o.cells,
        "chart": o.chart.is_some(),
        "canEditText": d.can_edit_text(slide, o.id),
        "canRotate": d.can_rotate(slide, o.id),
        "original": d.is_original(slide, o.id),
    })
}

pub(super) fn slide(d: &Deck, index: usize, options: &str) -> Result<Value> {
    let options: Value = if options.trim().is_empty() { json!({}) } else { serde_json::from_str(options).map_err(|e| e.to_string())? };
    let slide = d.deck.slides().get(index).ok_or_else(|| format!("There is no slide {}", index.saturating_add(1)))?;
    let (w, h) = d.space();
    let mut svg = Svg { out: String::new(), media: Vec::new(), text_scale: d.text_scale(), clip: 0, heading: false, aspect: 1.0 };
    let ((pw, ph), (sw, sh)) = (d.size(), d.space());
    let aspect = (ph / sh) / (pw / sw);
    if aspect.is_finite() && aspect > 0.0 {
        svg.aspect = aspect;
    }
    let _ = write!(
        svg.out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\" preserveAspectRatio=\"none\" class=\"slide-svg\">",
        n(w), n(h)
    );
    let mut items = scene::background_and_text(slide, d.deck.theme(), d.source());
    if let Some(SceneItem::Rect { fill, .. }) = items.first() {
        let _ = write!(svg.out, "<rect class=\"slide-bg\" width=\"{}\" height=\"{}\" fill=\"{}\"/>", n(w), n(h), hex(*fill));
    }
    for item in items.drain(1..) {
        svg.item(&item);
    }
    let prompts = options.get("prompts");
    for o in scene::decorations(d.source(), slide) {
        if o.kind == ObjectKind::Picture {
            svg.picture("d", o);
        } else {
            let mut items = Vec::new();
            if scene::draw_object(&mut items, o, false, false).is_ok() {
                items.iter().for_each(|i| svg.item(i));
            }
        }
    }
    let title = d.text_slots(slide)[0];
    for o in &slide.objects {
        let _ = write!(svg.out, "<g data-object=\"{}\">", o.id);
        svg.heading = title == Some(o.id) && !o.text.is_empty();
        if o.kind == ObjectKind::Picture {
            svg.picture("o", o);
        } else {
            let mut items = Vec::new();
            match scene::draw_object(&mut items, o, false, false) {
                Ok(()) => items.iter().for_each(|i| svg.item(i)),
                Err(_) => {
                    let _ = write!(svg.out, "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#eeeeee\"/>", n(o.x), n(o.y), n(o.width), n(o.height));
                }
            }
            // Empty text boxes show a prompt while editing (never on thumbnails, in the show or in files).
            if let Some(p) = prompts.filter(|_| o.kind == ObjectKind::Text && o.text.is_empty()) {
                let title = o.text_style.bold || o.text_style.points >= 28.0;
                let label = p.get(if title { "title" } else { "text" }).and_then(Value::as_str).unwrap_or("");
                let _ = write!(
                    svg.out,
                    "<rect class=\"slide-prompt\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"none\"/>",
                    n(o.x), n(o.y), n(o.width), n(o.height)
                );
                let font = SceneFont { family: o.text_style.family.clone(), points: o.text_style.points, bold: false, italic: false, underline: false };
                let paragraphs = [SceneParagraph {
                    runs: vec![suite42_app::SceneRun { text: label.into(), font, color: [150, 150, 150] }],
                    align: match o.text_style.align {
                        ppt42_core::TextAlign::Left => TextAlign::Left,
                        ppt42_core::TextAlign::Center => TextAlign::Center,
                        ppt42_core::TextAlign::Right => TextAlign::Right,
                    },
                    bullet: false,
                }];
                svg.out.push_str("<g class=\"slide-prompt-text\">");
                svg.text_block(o.x + 5.0, o.y + 5.0, (o.width - 10.0).max(1.0), (o.height - 10.0).max(1.0), &paragraphs);
                svg.out.push_str("</g>");
            }
        }
        svg.heading = false;
        svg.out.push_str("</g>");
    }
    svg.out.push_str("</svg>");
    let identity = slide.source_identity();
    let mut value = json!({
        "svg": svg.out,
        "media": svg.media,
        "notes": slide.notes,
        "hidden": slide.hidden,
    });
    if options.get("objects").and_then(Value::as_bool) == Some(true) {
        value["objects"] = slide.objects.iter().map(|o| object_json(d, identity, o)).collect();
    }
    Ok(value)
}

/// Picture bytes by key; formats browsers cannot show (TIFF, EMF…) are converted to PNG where the core reads them.
pub(super) fn media(d: &Deck, key: &str) -> Result<Vec<u8>> {
    for slide in d.deck.slides() {
        let lists = [("o", slide.objects.as_slice()), ("d", scene::decorations(d.source(), slide))];
        for (prefix, objects) in lists {
            for o in objects.iter().filter(|o| o.kind == ObjectKind::Picture) {
                if key.starts_with(prefix) && media_key(prefix, o) == key {
                    if mime(&o.media).is_some() {
                        return Ok(o.media.to_vec());
                    }
                    let image = scene::decode_image(&o.media)?;
                    let mut out = std::io::Cursor::new(Vec::new());
                    image.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
                    return Ok(out.into_inner());
                }
            }
        }
    }
    Err("This picture is no longer in the presentation".into())
}

#[cfg(test)]
#[test]
fn text_on_stretched_slides_is_counter_scaled() {
    use suite42_app::SceneRun;
    let paragraphs = [SceneParagraph {
        runs: vec![SceneRun { text: "A".into(), font: SceneFont { family: "Arial".into(), points: 20.0, bold: false, italic: false, underline: false }, color: [0, 0, 0] }],
        align: TextAlign::Left,
        bullet: false,
    }];
    let mut svg = Svg { out: String::new(), media: Vec::new(), text_scale: 1.0, clip: 0, heading: false, aspect: 4.0 / 3.0 };
    svg.text_block(10.0, 20.0, 100.0, 30.0, &paragraphs);
    assert!(svg.out.contains("transform=\"translate(10 20) scale(1 0.75)\"") && svg.out.contains("height=\"40\""), "{}", svg.out);
    svg.out.clear();
    svg.aspect = 1.0;
    svg.text_block(10.0, 20.0, 100.0, 30.0, &paragraphs);
    assert!(svg.out.starts_with("<foreignObject x=\"10\" y=\"20\""), "{}", svg.out);
}
