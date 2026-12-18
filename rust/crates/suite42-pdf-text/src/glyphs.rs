//! Glyph-level fonts for shaped text: a subset of any outline font (TrueType, CFF or CFF2 outlines, a face of a
//! collection) rebuilt as a small TrueType program, embedded as a Type0/CIDFontType2 font with a subset-prefixed
//! name, per-glyph widths and a ToUnicode map from each glyph to the text it stands for (several characters for a
//! ligature, one for each contextual form).
//!
//! The program is made from the glyph outlines (cubic curves become quadratic splines; hinting is not kept), so a
//! font of any outline format embeds the same way. A font whose licence does not allow embedding its outlines is
//! embedded with empty glyphs (its text stays searchable and copyable) and the caller draws the outlines as paths
//! ([`outline_path`]).
use lopdf::{dictionary, Document, Object, ObjectId, Stream};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Glyphs of one face used in a document, each with the text it stands for. The same glyph standing for different
/// text (a mark drawn alone and inside a cluster) gets a code per text, so copied text is right in both places.
#[derive(Clone, Debug, Default)]
pub struct GlyphSet {
    codes: BTreeMap<(u16, String), u16>,
    order: Vec<(u16, String)>,
}

impl GlyphSet {
    pub fn new() -> Self {
        Self::default()
    }
    /// The character code (CID) that draws `glyph` and copies as `text`. Codes start at 1.
    pub fn add(&mut self, glyph: u16, text: &str) -> u16 {
        if let Some(code) = self.codes.get(&(glyph, text.to_owned())) {
            return *code;
        }
        let code = u16::try_from(self.order.len() + 1).unwrap_or(u16::MAX);
        if code == u16::MAX {
            return code;
        }
        self.codes.insert((glyph, text.to_owned()), code);
        self.order.push((glyph, text.to_owned()));
        code
    }
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
    pub fn len(&self) -> usize {
        self.order.len()
    }
}

/// Whether the face's licence (OS/2 fsType) allows embedding its outlines in a document.
pub fn outlines_embeddable(face: &ttf_parser::Face<'_>) -> bool {
    !matches!(face.permissions(), Some(ttf_parser::Permissions::Restricted)) && face.is_outline_embedding_allowed()
}

/// Embeds the glyphs of `set` as a Type0 font and returns the font dictionary's id. `base_name` is the font's
/// PostScript name (sanitised); `outlines` false embeds empty glyphs (see the module notes).
pub fn embed_glyphs(doc: &mut Document, face: &ttf_parser::Face<'_>, set: &GlyphSet, base_name: &str, outlines: bool) -> Result<ObjectId, String> {
    if set.is_empty() {
        return Err("No glyphs to embed".into());
    }
    // Glyphs of the program: .notdef, then every used glyph once.
    let mut glyphs: Vec<u16> = vec![0];
    let mut new_id: BTreeMap<u16, u16> = BTreeMap::new();
    new_id.insert(0, 0);
    for (glyph, _) in &set.order {
        if !new_id.contains_key(glyph) {
            new_id.insert(*glyph, glyphs.len() as u16);
            glyphs.push(*glyph);
        }
    }
    let name = subset_name(base_name, &glyphs);
    let upem = f64::from(face.units_per_em().max(16));
    let program = truetype_program(face, &glyphs, &name, outlines)?;
    let font_file = {
        let mut stream = Stream::new(dictionary! {"Length1" => program.len() as i64}, program);
        let _ = stream.compress();
        doc.add_object(stream)
    };
    let metric = |v: i16| (f64::from(v) * 1000.0 / upem).round() as i64;
    let bounds = face.global_bounding_box();
    let flags = 4 + i64::from(face.is_monospaced()) + if face.is_italic() { 64 } else { 0 };
    let descriptor = doc.add_object(dictionary! {
        "Type" => "FontDescriptor", "FontName" => Object::Name(name.clone().into_bytes()), "Flags" => flags,
        "FontBBox" => vec![metric(bounds.x_min).into(), metric(bounds.y_min).into(), metric(bounds.x_max).into(), metric(bounds.y_max).into()],
        "ItalicAngle" => f64::from(face.italic_angle().unwrap_or(0.0)) as f32, "Ascent" => metric(face.ascender()),
        "Descent" => metric(face.descender()), "CapHeight" => metric(face.capital_height().unwrap_or(face.ascender())),
        "StemV" => if face.is_bold() { 120 } else { 80 }, "FontFile2" => font_file,
    });
    let count = set.order.len() + 1;
    let mut cid_to_gid = vec![0u8; count * 2];
    let mut widths = vec![Object::Integer(0); count];
    let mut cmap = String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Off42Glyphs def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
    let entries: Vec<(usize, &(u16, String))> = set.order.iter().enumerate().filter(|(_, (_, text))| !text.is_empty()).collect();
    for (k, (glyph, _)) in set.order.iter().enumerate() {
        let cid = k + 1;
        let gid = new_id[glyph];
        cid_to_gid[cid * 2..cid * 2 + 2].copy_from_slice(&gid.to_be_bytes());
        let advance = face.glyph_hor_advance(ttf_parser::GlyphId(*glyph)).unwrap_or(0);
        widths[cid] = Object::Integer((f64::from(advance) * 1000.0 / upem).round() as i64);
    }
    for chunk in entries.chunks(100) {
        let _ = writeln!(cmap, "{} beginbfchar", chunk.len());
        for (k, (_, text)) in chunk {
            let utf16: String = text.encode_utf16().take(256).map(|u| format!("{u:04X}")).collect();
            let _ = writeln!(cmap, "<{:04X}> <{utf16}>", k + 1);
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    let compressed = |data: Vec<u8>| {
        let mut stream = Stream::new(dictionary! {}, data);
        let _ = stream.compress();
        stream
    };
    let map = doc.add_object(compressed(cid_to_gid));
    let unicode = doc.add_object(compressed(cmap.into_bytes()));
    let cidfont = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => Object::Name(name.clone().into_bytes()),
        "CIDSystemInfo" => dictionary! {"Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal("Identity"), "Supplement" => 0},
        "FontDescriptor" => descriptor, "CIDToGIDMap" => map, "DW" => 0, "W" => vec![Object::Integer(0), Object::Array(widths)],
    });
    Ok(doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type0", "BaseFont" => Object::Name(name.into_bytes()), "Encoding" => "Identity-H",
        "DescendantFonts" => vec![Object::Reference(cidfont)], "ToUnicode" => unicode,
    }))
}

/// "ABCDEF+Name": six capital letters that depend on the name and the glyphs, then the sanitised name.
fn subset_name(base: &str, glyphs: &[u16]) -> String {
    let mut clean: String = base.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).take(48).collect();
    if clean.is_empty() {
        clean = "Off42Font".into();
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in clean.bytes().chain(glyphs.iter().flat_map(|g| g.to_be_bytes())) {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let tag: String = (0..6).map(|k| char::from(b'A' + ((hash >> (k * 5)) % 26) as u8)).collect();
    format!("{tag}+{clean}")
}

/// PDF path operators (`m`, `l`, `c`, `h`) of a glyph's outline in font units, or None for a glyph without one.
pub fn outline_path(face: &ttf_parser::Face<'_>, glyph: u16) -> Option<String> {
    struct Path(String, (f32, f32));
    impl ttf_parser::OutlineBuilder for Path {
        fn move_to(&mut self, x: f32, y: f32) {
            let _ = write!(self.0, "{x:.1} {y:.1} m ");
            self.1 = (x, y);
        }
        fn line_to(&mut self, x: f32, y: f32) {
            let _ = write!(self.0, "{x:.1} {y:.1} l ");
            self.1 = (x, y);
        }
        fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
            let (a, b) = self.1;
            let c1 = (a + (x1 - a) * 2.0 / 3.0, b + (y1 - b) * 2.0 / 3.0);
            let c2 = (x + (x1 - x) * 2.0 / 3.0, y + (y1 - y) * 2.0 / 3.0);
            let _ = write!(self.0, "{:.1} {:.1} {:.1} {:.1} {x:.1} {y:.1} c ", c1.0, c1.1, c2.0, c2.1);
            self.1 = (x, y);
        }
        fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
            let _ = write!(self.0, "{x1:.1} {y1:.1} {x2:.1} {y2:.1} {x:.1} {y:.1} c ");
            self.1 = (x, y);
        }
        fn close(&mut self) {
            self.0.push_str("h ");
        }
    }
    let mut path = Path(String::new(), (0.0, 0.0));
    face.outline_glyph(ttf_parser::GlyphId(glyph), &mut path)?;
    Some(path.0)
}

// MARK: - TrueType program

/// Quadratic contours of a glyph: points with an on-curve flag.
#[derive(Default)]
struct Contours {
    contours: Vec<Vec<(f32, f32, bool)>>,
    current: (f32, f32),
}

impl ttf_parser::OutlineBuilder for Contours {
    fn move_to(&mut self, x: f32, y: f32) {
        self.contours.push(vec![(x, y, true)]);
        self.current = (x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        if let Some(c) = self.contours.last_mut() {
            c.push((x, y, true));
        }
        self.current = (x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        if let Some(c) = self.contours.last_mut() {
            c.push((x1, y1, false));
            c.push((x, y, true));
        }
        self.current = (x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        // Split the cubic into pieces each close to one quadratic curve.
        let p0 = self.current;
        let length = (x1 - p0.0).hypot(y1 - p0.1) + (x2 - x1).hypot(y2 - y1) + (x - x2).hypot(y - y2);
        let pieces = ((length / 300.0).ceil() as usize).clamp(2, 8);
        let point = |t: f32| {
            let u = 1.0 - t;
            let a = u * u * u;
            let b = 3.0 * u * u * t;
            let c = 3.0 * u * t * t;
            let d = t * t * t;
            (a * p0.0 + b * x1 + c * x2 + d * x, a * p0.1 + b * y1 + c * y2 + d * y)
        };
        let derivative = |t: f32| {
            let u = 1.0 - t;
            (
                3.0 * u * u * (x1 - p0.0) + 6.0 * u * t * (x2 - x1) + 3.0 * t * t * (x - x2),
                3.0 * u * u * (y1 - p0.1) + 6.0 * u * t * (y2 - y1) + 3.0 * t * t * (y - y2),
            )
        };
        let mut contour = self.contours.pop().unwrap_or_else(|| vec![(p0.0, p0.1, true)]);
        for k in 0..pieces {
            let (t0, t1) = (k as f32 / pieces as f32, (k + 1) as f32 / pieces as f32);
            let (a, b) = (point(t0), point(t1));
            let (da, db) = (derivative(t0), derivative(t1));
            let h = (t1 - t0) / 2.0;
            // The control point where the end tangents meet; their midpoint estimate when they are parallel.
            let mid = ((a.0 + da.0 * h + b.0 - db.0 * h) / 2.0, (a.1 + da.1 * h + b.1 - db.1 * h) / 2.0);
            contour.push((mid.0, mid.1, false));
            contour.push((b.0, b.1, true));
        }
        self.contours.push(contour);
        self.current = (x, y);
    }
    fn close(&mut self) {
        if let Some(c) = self.contours.last_mut() {
            if c.len() > 1 {
                let (first, last) = (c[0], c[c.len() - 1]);
                if last.2 && (first.0 - last.0).abs() < 0.01 && (first.1 - last.1).abs() < 0.01 {
                    c.pop();
                }
            }
        }
    }
}

struct Glyf {
    data: Vec<u8>,
    bounds: (i16, i16, i16, i16),
    points: usize,
    contours: usize,
}

fn glyph_data(face: &ttf_parser::Face<'_>, glyph: u16, outlines: bool) -> Glyf {
    let empty = Glyf { data: Vec::new(), bounds: (0, 0, 0, 0), points: 0, contours: 0 };
    if !outlines {
        return empty;
    }
    let mut builder = Contours::default();
    if face.outline_glyph(ttf_parser::GlyphId(glyph), &mut builder).is_none() {
        return empty;
    }
    let contours: Vec<Vec<(i16, i16, bool)>> = builder
        .contours
        .into_iter()
        .filter(|c| c.len() >= 2)
        .map(|c| c.into_iter().map(|(x, y, on)| (x.round().clamp(-32768.0, 32767.0) as i16, y.round().clamp(-32768.0, 32767.0) as i16, on)).collect())
        .collect();
    let points: Vec<(i16, i16, bool)> = contours.iter().flatten().copied().collect();
    if points.is_empty() || contours.len() > i16::MAX as usize || points.len() > u16::MAX as usize {
        return empty;
    }
    let bounds = (
        points.iter().map(|p| p.0).min().unwrap_or(0),
        points.iter().map(|p| p.1).min().unwrap_or(0),
        points.iter().map(|p| p.0).max().unwrap_or(0),
        points.iter().map(|p| p.1).max().unwrap_or(0),
    );
    let mut data = Vec::with_capacity(12 + points.len() * 5);
    data.extend((contours.len() as i16).to_be_bytes());
    for v in [bounds.0, bounds.1, bounds.2, bounds.3] {
        data.extend(v.to_be_bytes());
    }
    let mut end = 0usize;
    for c in &contours {
        end += c.len();
        data.extend(((end - 1) as u16).to_be_bytes());
    }
    data.extend(0u16.to_be_bytes());
    // Flags: on-curve bit only; coordinates as 16-bit deltas.
    data.extend(points.iter().map(|p| u8::from(p.2)));
    let (mut px, mut py) = (0i32, 0i32);
    for p in &points {
        data.extend((((i32::from(p.0) - px).clamp(-32768, 32767)) as i16).to_be_bytes());
        px = i32::from(p.0);
    }
    for p in &points {
        data.extend((((i32::from(p.1) - py).clamp(-32768, 32767)) as i16).to_be_bytes());
        py = i32::from(p.1);
    }
    data.resize(data.len().next_multiple_of(4), 0);
    Glyf { data, bounds, points: points.len(), contours: contours.len() }
}

fn truetype_program(face: &ttf_parser::Face<'_>, glyphs: &[u16], name: &str, outlines: bool) -> Result<Vec<u8>, String> {
    let upem = face.units_per_em().max(16);
    let built: Vec<Glyf> = glyphs.iter().map(|g| glyph_data(face, *g, outlines)).collect();
    let mut glyf = Vec::new();
    let mut loca = Vec::with_capacity((glyphs.len() + 1) * 4);
    for g in &built {
        loca.extend((glyf.len() as u32).to_be_bytes());
        glyf.extend_from_slice(&g.data);
    }
    loca.extend((glyf.len() as u32).to_be_bytes());
    let drawn: Vec<&Glyf> = built.iter().filter(|g| g.points > 0).collect();
    let bounds = (
        drawn.iter().map(|g| g.bounds.0).min().unwrap_or(0),
        drawn.iter().map(|g| g.bounds.1).min().unwrap_or(0),
        drawn.iter().map(|g| g.bounds.2).max().unwrap_or(0),
        drawn.iter().map(|g| g.bounds.3).max().unwrap_or(0),
    );
    let advances: Vec<u16> = glyphs.iter().map(|g| face.glyph_hor_advance(ttf_parser::GlyphId(*g)).unwrap_or(0)).collect();
    let mut hmtx = Vec::with_capacity(glyphs.len() * 4);
    for (g, advance) in built.iter().zip(&advances) {
        hmtx.extend(advance.to_be_bytes());
        hmtx.extend(g.bounds.0.to_be_bytes());
    }
    let be16 = |v: &mut Vec<u8>, x: u16| v.extend(x.to_be_bytes());
    let mut head = Vec::with_capacity(54);
    head.extend(0x0001_0000u32.to_be_bytes());
    head.extend(0x0001_0000u32.to_be_bytes());
    head.extend(0u32.to_be_bytes()); // checksum adjustment, set below
    head.extend(0x5F0F_3CF5u32.to_be_bytes());
    be16(&mut head, 0x000B);
    be16(&mut head, upem);
    head.extend([0u8; 16]); // created, modified
    for v in [bounds.0, bounds.1, bounds.2, bounds.3] {
        head.extend(v.to_be_bytes());
    }
    be16(&mut head, u16::from(face.is_bold()) | (u16::from(face.is_italic()) << 1));
    be16(&mut head, 8);
    head.extend(2i16.to_be_bytes());
    be16(&mut head, 1); // long loca
    be16(&mut head, 0);
    let mut hhea = Vec::with_capacity(36);
    hhea.extend(0x0001_0000u32.to_be_bytes());
    for v in [face.ascender(), face.descender(), face.line_gap()] {
        hhea.extend(v.to_be_bytes());
    }
    be16(&mut hhea, advances.iter().copied().max().unwrap_or(0));
    for v in [bounds.0, 0, bounds.2, 1, 0, 0, 0, 0, 0, 0, 0] {
        hhea.extend((v as i16).to_be_bytes());
    }
    be16(&mut hhea, glyphs.len() as u16);
    let mut maxp = Vec::with_capacity(32);
    maxp.extend(0x0001_0000u32.to_be_bytes());
    be16(&mut maxp, glyphs.len() as u16);
    be16(&mut maxp, built.iter().map(|g| g.points).max().unwrap_or(0) as u16);
    be16(&mut maxp, built.iter().map(|g| g.contours).max().unwrap_or(0) as u16);
    for v in [0u16, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0] {
        be16(&mut maxp, v);
    }
    let mut post = Vec::with_capacity(32);
    post.extend(0x0003_0000u32.to_be_bytes());
    post.extend(((face.italic_angle().unwrap_or(0.0) * 65536.0) as i32).to_be_bytes());
    post.extend((-(i32::from(upem) / 10) as i16).to_be_bytes());
    post.extend(((upem / 20) as i16).to_be_bytes());
    post.extend(u32::from(face.is_monospaced()).to_be_bytes());
    post.extend([0u8; 16]);
    // A cmap with no mappings: the PDF selects glyphs through CIDToGIDMap.
    let mut cmap = Vec::new();
    for v in [0u16, 1, 3, 1] {
        be16(&mut cmap, v);
    }
    cmap.extend(12u32.to_be_bytes());
    for v in [4u16, 24, 0, 2, 2, 0, 0, 0xFFFF, 0, 0xFFFF, 1, 0] {
        be16(&mut cmap, v);
    }
    let mut name_table = Vec::new();
    let family: Vec<u8> = name.split('+').next_back().unwrap_or(name).encode_utf16().flat_map(u16::to_be_bytes).collect();
    let postscript: Vec<u8> = name.encode_utf16().flat_map(u16::to_be_bytes).collect();
    for v in [0u16, 2, 6 + 24] {
        be16(&mut name_table, v);
    }
    for (id, len, offset) in [(1u16, family.len(), 0usize), (6, postscript.len(), family.len())] {
        for v in [3u16, 1, 0x409, id, len as u16, offset as u16] {
            be16(&mut name_table, v);
        }
    }
    name_table.extend(&family);
    name_table.extend(&postscript);
    let mut os2 = Vec::with_capacity(96);
    be16(&mut os2, 3);
    let average = if advances.is_empty() { 0 } else { (advances.iter().map(|a| u32::from(*a)).sum::<u32>() / advances.len() as u32) as u16 };
    be16(&mut os2, average);
    be16(&mut os2, face.weight().to_number());
    be16(&mut os2, 5);
    be16(&mut os2, 0); // fsType: installable
    for v in [upem / 2, upem / 2, 0, upem / 10, upem / 2, upem / 2, 0, upem / 3, upem / 20, upem / 4] {
        be16(&mut os2, v);
    }
    be16(&mut os2, 0);
    os2.extend([0u8; 10]);
    os2.extend([0u8; 16]);
    os2.extend(*b"OF42");
    let selection = (if face.is_italic() { 1 } else { 0 }) | (if face.is_bold() { 0x20 } else { 0 }) | (if !face.is_italic() && !face.is_bold() { 0x40 } else { 0 });
    be16(&mut os2, selection);
    be16(&mut os2, 0x20);
    be16(&mut os2, 0xFFFF);
    for v in [face.ascender(), face.descender(), face.line_gap()] {
        os2.extend(v.to_be_bytes());
    }
    be16(&mut os2, face.ascender().max(0) as u16);
    be16(&mut os2, face.descender().unsigned_abs());
    os2.extend([0u8; 8]);
    os2.extend(face.x_height().unwrap_or(0).to_be_bytes());
    os2.extend(face.capital_height().unwrap_or(0).to_be_bytes());
    for v in [0u16, 0x20, 2] {
        be16(&mut os2, v);
    }
    let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    tables.insert(*b"OS/2", os2);
    tables.insert(*b"cmap", cmap);
    tables.insert(*b"glyf", glyf);
    tables.insert(*b"head", head);
    tables.insert(*b"hhea", hhea);
    tables.insert(*b"hmtx", hmtx);
    tables.insert(*b"loca", loca);
    tables.insert(*b"maxp", maxp);
    tables.insert(*b"name", name_table);
    tables.insert(*b"post", post);
    Ok(sfnt(&tables))
}

/// An sfnt file of `tables`, with table checksums and the head checksum adjustment.
pub fn sfnt(tables: &BTreeMap<[u8; 4], Vec<u8>>) -> Vec<u8> {
    let checksum = |d: &[u8]| {
        d.chunks(4).fold(0u32, |sum, c| {
            let mut word = [0u8; 4];
            word[..c.len()].copy_from_slice(c);
            sum.wrapping_add(u32::from_be_bytes(word))
        })
    };
    let count = tables.len() as u16;
    let (entry_selector, search_range, range_shift) = if count == 0 {
        (0, 0, 0)
    } else {
        let es = 15 - count.leading_zeros() as u16;
        let sr = (1u16 << es) * 16;
        (es, sr, count * 16 - sr)
    };
    let mut out = Vec::new();
    out.extend(0x0001_0000u32.to_be_bytes());
    for v in [count, search_range, entry_selector, range_shift] {
        out.extend(v.to_be_bytes());
    }
    let mut offset = 12 + 16 * tables.len();
    let mut head_offset = None;
    for (tag, data) in tables {
        if tag == b"head" {
            head_offset = Some(offset);
        }
        out.extend(tag);
        out.extend(checksum(data).to_be_bytes());
        out.extend((offset as u32).to_be_bytes());
        out.extend((data.len() as u32).to_be_bytes());
        offset += data.len().next_multiple_of(4);
    }
    for data in tables.values() {
        out.extend(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    if let Some(at) = head_offset.filter(|at| out.len() >= at + 12) {
        out[at + 8..at + 12].fill(0);
        let adjustment = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
        out[at + 8..at + 12].copy_from_slice(&adjustment.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebuilt_subset_keeps_outlines_widths_and_text() {
        let face = ttf_parser::Face::parse(crate::noto_sans(), 0).unwrap();
        let mut set = GlyphSet::new();
        let a = face.glyph_index('Ж').unwrap().0;
        let fi = face.glyph_index('f').unwrap().0;
        assert_eq!(set.add(a, "Ж"), 1);
        assert_eq!(set.add(fi, "fi"), 2);
        assert_eq!(set.add(a, "Ж"), 1, "one code per glyph and text");
        let glyphs = vec![0, a, fi];
        let program = truetype_program(&face, &glyphs, "ABCDEF+NotoSans", true).unwrap();
        let sub = ttf_parser::Face::parse(&program, 0).unwrap();
        assert_eq!(sub.number_of_glyphs(), 3);
        assert_eq!(sub.glyph_hor_advance(ttf_parser::GlyphId(1)), face.glyph_hor_advance(ttf_parser::GlyphId(a)));
        let original = face.glyph_bounding_box(ttf_parser::GlyphId(a)).unwrap();
        let rebuilt = sub.glyph_bounding_box(ttf_parser::GlyphId(1)).unwrap();
        assert!((original.x_min - rebuilt.x_min).abs() <= 1 && (original.y_max - rebuilt.y_max).abs() <= 1, "{original:?} {rebuilt:?}");
        let mut doc = Document::with_version("1.7");
        let id = embed_glyphs(&mut doc, &face, &set, "Noto Sans", true).unwrap();
        let font = doc.get_dictionary(id).unwrap();
        let name = font.get(b"BaseFont").unwrap().as_name().unwrap();
        assert_eq!(name.len(), 7 + "NotoSans".len());
        assert_eq!(name[6], b'+');
        assert!(name[..6].iter().all(u8::is_ascii_uppercase));
    }

    #[test]
    fn empty_sfnt_table_map_does_not_underflow() {
        let out = sfnt(&BTreeMap::new());
        assert_eq!(out.len(), 12);
    }
}
