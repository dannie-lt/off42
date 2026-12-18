//! Positioned text search over the PDF's own content streams (no PDFium), for hosts that need hit rectangles
//! to highlight matches on the page (the mobile apps).
//!
//! Glyph boxes come from the text state (Tm, CTM, Tf, Tc, Tw, Tz, Ts, TJ offsets), font widths (/Widths,
//! /W, /DW, /MissingWidth) and font-descriptor ascent and descent. Text inside form XObjects (OCR layers,
//! stamps) is included, invisible text too (render mode 3), so scanned pages with a text layer are searchable.
//!
//! Limits: standard-14 fonts without /Widths get an average width (500/1000 em, Courier 600), so their boxes
//! are approximate; Type 3 font matrices and vertical writing are not modelled; composite fonts are read as
//! two-byte codes (Identity-H and the UCS-2 CMaps), other CMaps are not.
use lopdf::{content::Content, Dictionary, Document, Encoding, LoadOptions, Object, ObjectId};
use std::collections::{BTreeMap, HashMap, HashSet};

/// One match: the page (zero-based), one rectangle per line the match covers, in PDF points of the page's
/// default user space (origin bottom left, unrotated), and the surrounding text.
#[derive(Clone, Debug, PartialEq)]
pub struct TextHit {
    pub page: usize,
    pub rects: Vec<[f64; 4]>,
    pub snippet: String,
}

/// At most this many hits are returned; the search stops there.
pub const MAX_TEXT_HITS: usize = 1000;
const MAX_FORM_DEPTH: usize = 8;
const SNIPPET_CONTEXT: usize = 40;

type Matrix = [f64; 6];
const IDENTITY: Matrix = [1., 0., 0., 1., 0., 0.];

fn mul(m: &Matrix, n: &Matrix) -> Matrix {
    [
        m[0] * n[0] + m[1] * n[2],
        m[0] * n[1] + m[1] * n[3],
        m[2] * n[0] + m[3] * n[2],
        m[2] * n[1] + m[3] * n[3],
        m[4] * n[0] + m[5] * n[2] + n[4],
        m[4] * n[1] + m[5] * n[3] + n[5],
    ]
}

fn apply(m: &Matrix, x: f64, y: f64) -> (f64, f64) {
    (x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5])
}

fn number(o: &Object) -> Option<f64> {
    match o {
        Object::Integer(i) => Some(*i as f64),
        Object::Real(r) => Some(*r as f64),
        _ => None,
    }
}

fn numbers(operands: &[Object]) -> Option<Vec<f64>> {
    operands.iter().map(number).collect()
}

struct Font<'a> {
    encoding: Option<Encoding<'a>>,
    two_byte: bool,
    widths: HashMap<u32, f64>,
    default_width: f64,
    ascent: f64,
    descent: f64,
}

fn deref<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Object> {
    doc.dereference(o).ok().map(|(_, o)| o)
}

fn dict_of<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Dictionary> {
    d.get(key).ok().and_then(|o| deref(doc, o)).and_then(|o| o.as_dict().ok())
}

fn array_of<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Vec<Object>> {
    d.get(key).ok().and_then(|o| deref(doc, o)).and_then(|o| o.as_array().ok())
}

fn num_of(doc: &Document, d: &Dictionary, key: &[u8]) -> Option<f64> {
    d.get(key).ok().and_then(|o| deref(doc, o)).and_then(number)
}

impl<'a> Font<'a> {
    fn load(doc: &'a Document, font: &'a Dictionary) -> Self {
        let two_byte = font.get(b"Subtype").ok().and_then(|o| o.as_name().ok()) == Some(b"Type0");
        let encoding = font.get_font_encoding(doc).ok();
        let mut widths = HashMap::new();
        let (mut default_width, descriptor) = if two_byte {
            let descendant = array_of(doc, font, b"DescendantFonts")
                .and_then(|a| a.first())
                .and_then(|o| deref(doc, o))
                .and_then(|o| o.as_dict().ok());
            let mut dw = 1000.;
            if let Some(cid) = descendant {
                dw = num_of(doc, cid, b"DW").unwrap_or(1000.);
                if let Some(w) = array_of(doc, cid, b"W") {
                    let mut i = 0;
                    while i < w.len() {
                        let Some(first) = number(&w[i]) else { break };
                        match w.get(i + 1).and_then(|o| deref(doc, o)) {
                            Some(Object::Array(list)) => {
                                if first.is_finite() && first >= 0.0 && first <= u32::MAX as f64 {
                                    let base = first as u32;
                                    for (k, v) in list.iter().enumerate() {
                                        if let (Some(v), Some(code)) = (number(v), u32::try_from(k).ok().and_then(|k| base.checked_add(k))) {
                                            widths.insert(code, v);
                                        }
                                    }
                                }
                                i += 2;
                            }
                            Some(last) => {
                                let (Some(last), Some(v)) = (number(last), w.get(i + 2).and_then(number)) else { break };
                                let (first, last) = (first as u32, last as u32);
                                if last >= first && last - first <= 65_535 {
                                    for c in first..=last {
                                        widths.insert(c, v);
                                    }
                                }
                                i += 3;
                            }
                            None => break,
                        }
                    }
                }
            }
            (dw, descendant.and_then(|d| dict_of(doc, d, b"FontDescriptor")))
        } else {
            let first_raw = num_of(doc, font, b"FirstChar").unwrap_or(0.);
            if first_raw.is_finite() && first_raw >= 0.0 && first_raw <= u32::MAX as f64 {
                let first = first_raw as u32;
                if let Some(w) = array_of(doc, font, b"Widths") {
                    for (k, v) in w.iter().enumerate() {
                        if let (Some(v), Some(code)) = (deref(doc, v).and_then(number), u32::try_from(k).ok().and_then(|k| first.checked_add(k))) {
                            widths.insert(code, v);
                        }
                    }
                }
            }
            let base = font.get(b"BaseFont").ok().and_then(|o| o.as_name().ok()).unwrap_or(b"");
            let fallback = if base.starts_with(b"Courier") { 600. } else { 500. };
            (fallback, dict_of(doc, font, b"FontDescriptor"))
        };
        if let Some(missing) = descriptor.and_then(|d| num_of(doc, d, b"MissingWidth")).filter(|w| *w > 0.) {
            if !two_byte {
                default_width = missing;
            }
        }
        let ascent = descriptor.and_then(|d| num_of(doc, d, b"Ascent")).filter(|v| *v > 0. && *v < 2000.).unwrap_or(800.);
        let descent = descriptor.and_then(|d| num_of(doc, d, b"Descent")).filter(|v| *v < 0. && *v > -1000.).unwrap_or(-200.);
        Self { encoding, two_byte, widths, default_width, ascent, descent }
    }

    fn decode(&self, code: &[u8]) -> String {
        if let Some(text) = self.encoding.as_ref().and_then(|e| e.bytes_to_string(code).ok()) {
            if !text.is_empty() {
                return text;
            }
        }
        if self.two_byte {
            '\u{FFFD}'.to_string()
        } else {
            (code[0] as char).to_string()
        }
    }
}

fn fonts_of<'a>(doc: &'a Document, resources: Option<&'a Dictionary>) -> BTreeMap<Vec<u8>, &'a Dictionary> {
    let mut out = BTreeMap::new();
    if let Some(fonts) = resources.and_then(|r| dict_of(doc, r, b"Font")) {
        for (name, value) in fonts.iter() {
            if let Some(d) = deref(doc, value).and_then(|o| o.as_dict().ok()) {
                out.insert(name.clone(), d);
            }
        }
    }
    out
}

/// A run of glyphs drawn on the page: decoded text, its box, baseline start and end, and the em size.
struct Glyph {
    text: String,
    rect: [f64; 4],
    start: (f64, f64),
    end: (f64, f64),
    size: f64,
}

#[derive(Clone)]
struct TextState {
    tm: Matrix,
    tlm: Matrix,
    tc: f64,
    tw: f64,
    th: f64,
    tl: f64,
    rise: f64,
    size: f64,
    font: Option<Vec<u8>>,
}

impl Default for TextState {
    fn default() -> Self {
        Self { tm: IDENTITY, tlm: IDENTITY, tc: 0., tw: 0., th: 1., tl: 0., rise: 0., size: 0., font: None }
    }
}

struct Walker<'a> {
    doc: &'a Document,
    fonts: HashMap<usize, Font<'a>>,
    glyphs: Vec<Glyph>,
}

impl<'a> Walker<'a> {
    fn show(&mut self, ts: &mut TextState, ctm: &Matrix, fonts: &BTreeMap<Vec<u8>, &'a Dictionary>, bytes: &[u8]) {
        let Some(dict) = ts.font.as_ref().and_then(|name| fonts.get(name)).copied() else { return };
        // Fonts are cached per dictionary (by address: every dictionary outlives the walk).
        let key = dict as *const Dictionary as usize;
        if !self.fonts.contains_key(&key) {
            self.fonts.insert(key, Font::load(self.doc, dict));
        }
        let font = &self.fonts[&key];
        let step = if font.two_byte { 2 } else { 1 };
        for code in bytes.chunks(step) {
            let value = code.iter().fold(0u32, |v, b| v << 8 | *b as u32);
            let w0 = font.widths.get(&value).copied().unwrap_or(font.default_width) / 1000.;
            let trm = mul(&[ts.size * ts.th, 0., 0., ts.size, 0., ts.rise], &mul(&ts.tm, ctm));
            let corners = [
                apply(&trm, 0., font.descent / 1000.),
                apply(&trm, w0, font.descent / 1000.),
                apply(&trm, 0., font.ascent / 1000.),
                apply(&trm, w0, font.ascent / 1000.),
            ];
            let xs = corners.iter().map(|c| c.0);
            let ys = corners.iter().map(|c| c.1);
            let rect = [
                xs.clone().fold(f64::INFINITY, f64::min),
                ys.clone().fold(f64::INFINITY, f64::min),
                xs.fold(f64::NEG_INFINITY, f64::max),
                ys.fold(f64::NEG_INFINITY, f64::max),
            ];
            let size = (trm[2].hypot(trm[3])).abs();
            let text = font.decode(code);
            if rect.iter().all(|v| v.is_finite()) && size > 0. {
                self.glyphs.push(Glyph { text, rect, start: apply(&trm, 0., 0.), end: apply(&trm, w0, 0.), size });
            }
            let space = if step == 1 && value == 32 { ts.tw } else { 0. };
            let tx = (w0 * ts.size + ts.tc + space) * ts.th;
            ts.tm = mul(&[1., 0., 0., 1., tx, 0.], &ts.tm);
        }
    }

    fn walk(
        &mut self,
        data: &[u8],
        resources: Option<&'a Dictionary>,
        ctm: Matrix,
        depth: usize,
        stack: &mut HashSet<ObjectId>,
    ) -> Result<(), String> {
        let content = Content::decode(data).map_err(|e| format!("Could not read the page content: {e}"))?;
        let fonts = fonts_of(self.doc, resources);
        let mut ctm = ctm;
        let mut saved: Vec<(Matrix, TextState)> = Vec::new();
        let mut ts = TextState::default();
        for op in &content.operations {
            let args = &op.operands;
            match op.operator.as_str() {
                "q" => saved.push((ctm, ts.clone())),
                "Q" => {
                    if let Some((m, t)) = saved.pop() {
                        ctm = m;
                        ts = t;
                    }
                }
                "cm" => {
                    if let Some(v) = numbers(args).filter(|v| v.len() == 6) {
                        ctm = mul(&[v[0], v[1], v[2], v[3], v[4], v[5]], &ctm);
                    }
                }
                "BT" => {
                    ts.tm = IDENTITY;
                    ts.tlm = IDENTITY;
                }
                "Tf" => {
                    ts.font = args.first().and_then(|o| o.as_name().ok()).map(<[u8]>::to_vec);
                    ts.size = args.get(1).and_then(number).unwrap_or(0.);
                }
                "Tc" => ts.tc = args.first().and_then(number).unwrap_or(0.),
                "Tw" => ts.tw = args.first().and_then(number).unwrap_or(0.),
                "Tz" => ts.th = args.first().and_then(number).unwrap_or(100.) / 100.,
                "TL" => ts.tl = args.first().and_then(number).unwrap_or(0.),
                "Ts" => ts.rise = args.first().and_then(number).unwrap_or(0.),
                "Td" | "TD" => {
                    if let Some(v) = numbers(args).filter(|v| v.len() == 2) {
                        if op.operator == "TD" {
                            ts.tl = -v[1];
                        }
                        ts.tlm = mul(&[1., 0., 0., 1., v[0], v[1]], &ts.tlm);
                        ts.tm = ts.tlm;
                    }
                }
                "Tm" => {
                    if let Some(v) = numbers(args).filter(|v| v.len() == 6) {
                        ts.tlm = [v[0], v[1], v[2], v[3], v[4], v[5]];
                        ts.tm = ts.tlm;
                    }
                }
                "T*" => {
                    ts.tlm = mul(&[1., 0., 0., 1., 0., -ts.tl], &ts.tlm);
                    ts.tm = ts.tlm;
                }
                "Tj" | "'" | "\"" => {
                    if op.operator != "Tj" {
                        if op.operator == "\"" {
                            ts.tw = args.first().and_then(number).unwrap_or(ts.tw);
                            ts.tc = args.get(1).and_then(number).unwrap_or(ts.tc);
                        }
                        ts.tlm = mul(&[1., 0., 0., 1., 0., -ts.tl], &ts.tlm);
                        ts.tm = ts.tlm;
                    }
                    if let Some(Object::String(bytes, _)) = args.last() {
                        self.show(&mut ts, &ctm, &fonts, bytes);
                    }
                }
                "TJ" => {
                    if let Some(Object::Array(items)) = args.first() {
                        for item in items {
                            match item {
                                Object::String(bytes, _) => self.show(&mut ts, &ctm, &fonts, bytes),
                                other => {
                                    if let Some(n) = number(other) {
                                        let tx = -n / 1000. * ts.size * ts.th;
                                        ts.tm = mul(&[1., 0., 0., 1., tx, 0.], &ts.tm);
                                    }
                                }
                            }
                        }
                    }
                }
                "Do" if depth < MAX_FORM_DEPTH => {
                    let Some(name) = args.first().and_then(|o| o.as_name().ok()) else { continue };
                    let Some(Object::Reference(id)) =
                        resources.and_then(|r| dict_of(self.doc, r, b"XObject")).and_then(|x| x.get(name).ok())
                    else {
                        continue;
                    };
                    let Ok(stream) = self.doc.get_object(*id).and_then(Object::as_stream) else { continue };
                    if stream.dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()) != Some(b"Form")
                        || !stack.insert(*id)
                    {
                        continue;
                    }
                    let matrix = array_of(self.doc, &stream.dict, b"Matrix")
                        .and_then(|a| numbers(a))
                        .filter(|v| v.len() == 6)
                        .map(|v| [v[0], v[1], v[2], v[3], v[4], v[5]])
                        .unwrap_or(IDENTITY);
                    let data = stream
                        .decompressed_content_with_limit(32 * 1024 * 1024)
                        .unwrap_or_else(|_| stream.content.clone());
                    let inner = dict_of(self.doc, &stream.dict, b"Resources").or(resources);
                    let result = self.walk(&data, inner, mul(&matrix, &ctm), depth + 1, stack);
                    stack.remove(id);
                    result?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// The page's text as characters, each with its glyph box (`None` for inferred spaces and line breaks).
fn page_chars(doc: &Document, page: ObjectId) -> Result<Vec<(char, Option<[f64; 4]>)>, String> {
    let (resources, inherited) = doc.get_page_resources(page).map_err(|e| e.to_string())?;
    // Merge the page's own resources with inherited ones (inner names win).
    let mut merged = Dictionary::new();
    for id in inherited.iter().rev() {
        if let Ok(d) = doc.get_dictionary(*id) {
            for (k, v) in d.iter() {
                merged.set(k.clone(), v.clone());
            }
        }
    }
    if let Some(d) = resources {
        for (k, v) in d.iter() {
            merged.set(k.clone(), v.clone());
        }
    }
    let data = doc.get_page_content(page);
    let mut walker = Walker { doc, fonts: HashMap::new(), glyphs: Vec::new() };
    walker.walk(&data, Some(&merged), IDENTITY, 0, &mut HashSet::new())?;
    let mut out: Vec<(char, Option<[f64; 4]>)> = Vec::new();
    let mut previous: Option<&Glyph> = None;
    for g in &walker.glyphs {
        if let Some(p) = previous {
            let size = p.size.max(g.size).max(0.1);
            let dy = (g.start.1 - p.end.1).abs();
            let dx = g.start.0 - p.end.0;
            let last_space = out.last().is_some_and(|(c, _)| c.is_whitespace());
            if dy > size * 0.5 || dx < -size * 1.5 {
                if !last_space {
                    out.push(('\n', None));
                }
            } else if dx > size * 0.15 && !last_space && !g.text.starts_with(char::is_whitespace) {
                out.push((' ', None));
            }
        }
        let chars: Vec<char> = g.text.chars().collect();
        let n = chars.len().max(1) as f64;
        for (i, c) in chars.iter().enumerate() {
            // Ligatures and multi-character codes share the glyph box evenly.
            let w = (g.rect[2] - g.rect[0]) / n;
            let rect = [g.rect[0] + w * i as f64, g.rect[1], g.rect[0] + w * (i as f64 + 1.), g.rect[3]];
            out.push((*c, (!c.is_whitespace()).then_some(rect)));
        }
        previous = Some(g);
    }
    Ok(out)
}

fn fold(c: char, match_case: bool) -> char {
    let c = if c.is_whitespace() { ' ' } else { c };
    if match_case {
        c
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

/// Merge glyph boxes into one rectangle per line.
fn line_rects(boxes: &[[f64; 4]]) -> Vec<[f64; 4]> {
    let mut out: Vec<[f64; 4]> = Vec::new();
    for b in boxes {
        if let Some(last) = out.last_mut() {
            let overlap = (last[3].min(b[3]) - last[1].max(b[1])).max(0.);
            let height = (b[3] - b[1]).min(last[3] - last[1]).max(0.01);
            if overlap / height > 0.5 && b[0] <= last[2] + height * 2. && b[2] >= last[0] - height * 2. {
                *last = [last[0].min(b[0]), last[1].min(b[1]), last[2].max(b[2]), last[3].max(b[3])];
                continue;
            }
        }
        out.push(*b);
    }
    out
}

/// Finds `query` in every page's text. Runs of white space in the query and on the page match each other;
/// `match_case = false` compares lower-cased characters.
pub fn search_text(data: &[u8], query: &str, match_case: bool) -> Result<Vec<TextHit>, String> {
    let needle: Vec<char> = {
        let mut v: Vec<char> = Vec::new();
        for c in query.trim().chars().map(|c| fold(c, match_case)) {
            if !(c == ' ' && v.last() == Some(&' ')) {
                v.push(c);
            }
        }
        v
    };
    if needle.is_empty() {
        return Err("Enter search text".into());
    }
    if needle.len() > 1000 {
        return Err("Search text is too long".into());
    }
    let doc = Document::load_mem_with_options(
        data,
        LoadOptions { max_decompressed_size: Some(32 * 1024 * 1024), ..Default::default() },
    )
    .map_err(|e| format!("Could not read the PDF: {e}"))?;
    if doc.is_encrypted() {
        return Err("Password-protected PDF: open it with its password first".into());
    }
    let mut hits = Vec::new();
    for (index, (_, page)) in doc.get_pages().into_iter().enumerate() {
        // Collapse white space so it matches the query's single spaces.
        let mut chars: Vec<(char, Option<[f64; 4]>)> = Vec::new();
        for (c, rect) in page_chars(&doc, page)? {
            if c.is_whitespace() && chars.last().is_some_and(|(p, _)| p.is_whitespace()) {
                continue;
            }
            chars.push((c, rect));
        }
        let folded: Vec<char> = chars.iter().map(|(c, _)| fold(*c, match_case)).collect();
        let mut start = 0;
        while start + needle.len() <= folded.len() {
            if folded[start..start + needle.len()] != needle[..] {
                start += 1;
                continue;
            }
            let end = start + needle.len();
            let boxes: Vec<[f64; 4]> = chars[start..end].iter().filter_map(|(_, r)| *r).collect();
            let from = start.saturating_sub(SNIPPET_CONTEXT);
            let to = (end + SNIPPET_CONTEXT).min(chars.len());
            let mut snippet: String = chars[from..to].iter().map(|(c, _)| if c.is_whitespace() { ' ' } else { *c }).collect();
            snippet = snippet.trim().to_string();
            if from > 0 {
                snippet.insert(0, '…');
            }
            if to < chars.len() {
                snippet.push('…');
            }
            hits.push(TextHit { page: index, rects: line_rects(&boxes), snippet });
            if hits.len() >= MAX_TEXT_HITS {
                return Ok(hits);
            }
            start = end;
        }
    }
    Ok(hits)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use lopdf::{dictionary, Stream};

    /// Two pages; Helvetica with explicit /Widths (every glyph 500/1000 em) so boxes are exact.
    pub(crate) fn text_pdf(pages: &[&str]) -> Vec<u8> {
        let mut doc = Document::with_version("1.7");
        let pages_id = doc.new_object_id();
        let font = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
            "Encoding" => "WinAnsiEncoding", "FirstChar" => 32, "LastChar" => 255,
            "Widths" => (32..=255).map(|_| Object::Integer(500)).collect::<Vec<_>>(),
        });
        let mut kids = Vec::new();
        for content in pages {
            let stream = doc.add_object(Stream::new(dictionary! {}, content.as_bytes().to_vec()));
            kids.push(Object::Reference(doc.add_object(dictionary! {
                "Type" => "Page", "Parent" => pages_id, "MediaBox" => vec![0.into(), 0.into(), 600.into(), 800.into()],
                "Contents" => stream, "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
            })));
        }
        let count = kids.len() as i64;
        doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }));
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn finds_words_with_page_rects_and_snippets() {
        let pdf = text_pdf(&[
            "BT /F1 10 Tf 100 700 Td (Hello brave world) Tj 0 -20 Td (second line here) Tj ET",
            "BT /F1 20 Tf 1 0 0 1 50 400 Tm [(Bra) -100 (ve)] TJ ET q 2 0 0 2 0 0 cm BT /F1 10 Tf 10 10 Td (brave) Tj ET Q",
        ]);
        let hits = search_text(&pdf, "BRAVE", false).unwrap();
        assert_eq!(hits.len(), 3, "{hits:?}");
        // Page 1: "Hello " is 6 glyphs × 5 pt, so "brave" starts at x = 130 and spans 25 pt.
        assert_eq!(hits[0].page, 0);
        assert_eq!(hits[0].rects.len(), 1);
        let r = hits[0].rects[0];
        assert!((r[0] - 130.).abs() < 1e-6 && (r[2] - 155.).abs() < 1e-6, "{r:?}");
        assert!((r[1] - 698.).abs() < 1e-6 && (r[3] - 708.).abs() < 1e-6, "{r:?}");
        assert!(hits[0].snippet.contains("Hello brave world") && hits[0].snippet.contains("second line"));
        // Page 2: the TJ kerning offset (-100/1000 em at 20 pt = 2 pt) widens the match; no space is inferred.
        assert_eq!(hits[1].page, 1);
        let r = hits[1].rects[0];
        assert!((r[0] - 50.).abs() < 1e-6 && (r[2] - 102.).abs() < 1e-6, "{r:?}");
        // The scaled CTM doubles the third match's box: x 20..70.
        let r = hits[2].rects[0];
        assert!((r[0] - 20.).abs() < 1e-6 && (r[2] - 70.).abs() < 1e-6, "{r:?}");
        // Case-sensitive search skips "Brave"; a phrase across a line break matches as a space.
        assert_eq!(search_text(&pdf, "brave", true).unwrap().len(), 2);
        let across = search_text(&pdf, "world second", false).unwrap();
        assert_eq!(across.len(), 1);
        assert_eq!(across[0].rects.len(), 2, "one rectangle per line");
        assert!(search_text(&pdf, "absent", false).unwrap().is_empty());
        assert!(search_text(&pdf, "  ", false).is_err());
        assert!(search_text(b"not a pdf", "x", false).is_err());
    }
}
