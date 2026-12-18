//! Byte-in/byte-out page content for hosts that do not keep a `PdfDocument` open (the mobile apps, the browser):
//! new blank PDFs and pictures drawn into a page's own content stream (a signature that is part of the page, not an
//! annotation a viewer may hide or a form may flatten away).
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use std::io::Write;

/// Page sizes in PDF points (portrait).
const PAPER: [(&str, f64, f64); 8] = [
    ("a3", 841.89, 1190.55),
    ("a4", 595.28, 841.89),
    ("a5", 419.53, 595.28),
    ("b5", 498.9, 708.66),
    ("letter", 612.0, 792.0),
    ("legal", 612.0, 1008.0),
    ("tabloid", 792.0, 1224.0),
    ("executive", 522.0, 756.0),
];

/// A page size by name ("A4", "Letter", "A5 landscape") or as "WIDTHxHEIGHT" in points ("595x842"), in points.
pub fn paper_size(name: &str) -> Option<(f64, f64)> {
    let lower = name.trim().to_ascii_lowercase();
    let (base, landscape) = match lower.strip_suffix("landscape") {
        Some(base) => (base.trim().trim_end_matches(['-', '_']).trim(), true),
        None => (lower.strip_suffix("portrait").map_or(lower.as_str(), |b| b.trim().trim_end_matches(['-', '_']).trim()), false),
    };
    let (w, h) = if let Some(&(_, w, h)) = PAPER.iter().find(|(n, _, _)| *n == base) {
        (w, h)
    } else {
        let (w, h) = base.split_once(['x', '×'])?;
        (w.trim().parse::<f64>().ok()?, h.trim().parse::<f64>().ok()?)
    };
    if !(w.is_finite() && h.is_finite()) || !(3.0..=14400.0).contains(&w) || !(3.0..=14400.0).contains(&h) {
        return None;
    }
    Some(if landscape { (w.max(h), w.min(h)) } else { (w, h) })
}

/// A new PDF of `pages` empty white pages of `width` × `height` points.
pub fn blank_pdf(pages: usize, width: f64, height: f64) -> Result<Vec<u8>, String> {
    if pages == 0 || pages > super::MAX_PAGES {
        return Err(format!("A new PDF has 1 to {} pages", super::MAX_PAGES));
    }
    if !(3.0..=14400.0).contains(&width) || !(3.0..=14400.0).contains(&height) {
        return Err("Page sizes are 3 to 14,400 points".into());
    }
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let content = doc.add_object(Stream::new(dictionary! {}, Vec::new()));
    let media = vec![0.into(), 0.into(), Object::Real(width as f32), Object::Real(height as f32)];
    let kids: Vec<Object> = (0..pages)
        .map(|_| {
            Object::Reference(doc.add_object(dictionary! {
                "Type" => "Page", "Parent" => pages_id, "MediaBox" => media.clone(),
                "Resources" => dictionary! {}, "Contents" => content,
            }))
        })
        .collect();
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! { "Type" => "Pages", "Count" => pages as i64, "Kids" => kids }),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn compressed(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).map_err(|e| e.to_string())?;
    encoder.finish().map_err(|e| e.to_string())
}

fn inherited(doc: &Document, page: ObjectId, key: &[u8]) -> Option<Object> {
    let mut id = page;
    for _ in 0..64 {
        let node = doc.get_dictionary(id).ok()?;
        if let Ok(value) = node.get(key) {
            return doc.dereference(value).ok().map(|(_, v)| v.clone());
        }
        id = node.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

fn signed(doc: &Document) -> bool {
    let form = doc
        .catalog()
        .ok()
        .and_then(|c| c.get(b"AcroForm").ok())
        .and_then(|f| doc.dereference(f).ok())
        .and_then(|(_, f)| f.as_dict().ok().cloned());
    form.and_then(|f| f.get(b"SigFlags").ok().and_then(|v| v.as_i64().ok())).is_some_and(|flags| flags & 1 != 0)
}

/// Draws an RGBA picture (`width` × `height` pixels, alpha kept as a soft mask) into the content of page `index`
/// (0-based), filling `rect` = [x0, y0, x1, y1] in the page's unrotated PDF user space (points, origin at the bottom
/// left of the media box, as annotations use). On a rotated page the picture is turned so it reads upright as the
/// page is shown. The page's existing content is wrapped in q/Q so its graphics state cannot shift the picture.
pub fn place_image(data: &[u8], index: usize, rect: [f64; 4], width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || width > 8192 || height > 8192 || rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 {
        return Err("The picture must be RGBA pixels of the given size (up to 8192 px)".into());
    }
    if rect.iter().any(|v| !v.is_finite()) || (rect[2] - rect[0]).abs() < 1.0 || (rect[3] - rect[1]).abs() < 1.0 {
        return Err("Invalid picture rectangle".into());
    }
    let mut doc = Document::load_mem(data).map_err(|e| format!("Invalid PDF: {e}"))?;
    if doc.is_encrypted() {
        return Err("Password-protected PDFs cannot be changed here".into());
    }
    if signed(&doc) {
        return Err("This PDF is digitally signed; changing its pages would invalidate the signature".into());
    }
    let page_num = u32::try_from(index)
        .ok()
        .and_then(|i| i.checked_add(1))
        .ok_or("No such PDF page")?;
    let page = *doc.get_pages().get(&page_num).ok_or("No such PDF page")?;
    let (x0, x1) = (rect[0].min(rect[2]), rect[0].max(rect[2]));
    let (y0, y1) = (rect[1].min(rect[3]), rect[1].max(rect[3]));
    let (w, h) = (x1 - x0, y1 - y0);
    let rotation = inherited(&doc, page, b"Rotate").and_then(|r| r.as_i64().ok()).unwrap_or(0).rem_euclid(360);
    // Maps the unit square of the picture so its top stays up on the rotated page.
    let matrix = match rotation {
        90 => [0.0, h, -w, 0.0, x1, y0],
        180 => [-w, 0.0, 0.0, -h, x1, y1],
        270 => [0.0, -h, w, 0.0, x0, y1],
        _ => [w, 0.0, 0.0, h, x0, y0],
    };

    let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
    let mut alpha = Vec::with_capacity(rgba.len() / 4);
    for pixel in rgba.chunks_exact(4) {
        rgb.extend_from_slice(&pixel[..3]);
        alpha.push(pixel[3]);
    }
    let mut image = dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => i64::from(width), "Height" => i64::from(height),
        "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8, "Filter" => "FlateDecode",
    };
    if alpha.iter().any(|a| *a != 255) {
        let mask = doc.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => i64::from(width), "Height" => i64::from(height),
                "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8, "Filter" => "FlateDecode",
            },
            compressed(&alpha)?,
        ));
        image.set("SMask", mask);
    }
    let image = doc.add_object(Stream::new(image, compressed(&rgb)?));
    let name = format!("Off42Im{}", image.0);
    doc.add_xobject(page, name.as_bytes(), image).map_err(|e| e.to_string())?;

    let existing = doc.get_page_contents(page);
    let open = doc.add_object(Stream::new(dictionary! {}, b"q\n".to_vec()));
    let [a, b, c, d, e, f] = matrix;
    let draw = format!("\nQ\nq {a:.4} {b:.4} {c:.4} {d:.4} {e:.4} {f:.4} cm /{name} Do Q\n");
    let close = doc.add_object(Stream::new(dictionary! {}, draw.into_bytes()));
    let mut contents = vec![Object::Reference(open)];
    contents.extend(existing.into_iter().map(Object::Reference));
    contents.push(Object::Reference(close));
    doc.get_object_mut(page)
        .and_then(Object::as_dict_mut)
        .map(|p: &mut Dictionary| p.set("Contents", contents))
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PdfDocument;

    #[test]
    fn paper_sizes_by_name_and_points() {
        assert_eq!(paper_size("A4"), Some((595.28, 841.89)));
        assert_eq!(paper_size("letter landscape"), Some((792.0, 612.0)));
        assert_eq!(paper_size("a5-portrait"), Some((419.53, 595.28)));
        assert_eq!(paper_size("300x200"), Some((300.0, 200.0)));
        assert_eq!(paper_size("huge"), None);
        assert_eq!(paper_size("0x10"), None);
    }

    #[test]
    fn blank_pdfs_open_with_their_page_count_and_size() {
        let bytes = blank_pdf(3, 612.0, 792.0).unwrap();
        let doc = PdfDocument::open_bytes(&bytes).unwrap();
        assert_eq!(doc.page_count(), 3);
        let b = doc.page_box(2).unwrap();
        assert_eq!((b[2] - b[0]).round(), 612.0);
        assert_eq!((b[3] - b[1]).round(), 792.0);
        assert!(blank_pdf(0, 612.0, 792.0).is_err());
        assert!(blank_pdf(1, 1.0, 792.0).is_err());
    }

    #[test]
    fn placed_pictures_are_part_of_the_page_content() {
        let pdf = blank_pdf(2, 595.0, 842.0).unwrap();
        let rgba: Vec<u8> = (0..4 * 2).flat_map(|i| [10, 20, 30, if i % 2 == 0 { 255 } else { 0 }]).collect();
        let out = place_image(&pdf, 1, [100.0, 200.0, 300.0, 250.0], 4, 2, &rgba).unwrap();
        let doc = Document::load_mem(&out).unwrap();
        let pages = doc.get_pages();
        let page = pages[&2];
        let content = String::from_utf8(doc.get_page_content(page)).unwrap();
        assert!(content.starts_with("q\n"), "{content}");
        assert!(content.contains("200.0000 0.0000 0.0000 50.0000 100.0000 200.0000 cm /Off42Im"), "{content}");
        let (resources, _) = doc.get_page_resources(page).unwrap();
        let xobjects = resources.unwrap().get(b"XObject").unwrap().as_dict().unwrap();
        let (_, image) = xobjects.iter().next().unwrap();
        let image = doc.get_object(image.as_reference().unwrap()).unwrap().as_stream().unwrap();
        assert_eq!(image.dict.get(b"Width").unwrap().as_i64().unwrap(), 4);
        assert_eq!(image.decompressed_content().unwrap(), [10, 20, 30].repeat(8));
        let mask = doc.get_object(image.dict.get(b"SMask").unwrap().as_reference().unwrap()).unwrap().as_stream().unwrap();
        assert_eq!(mask.decompressed_content().unwrap(), [255, 0].repeat(4));
        // The first page is unchanged; the file still opens in the editor without annotations.
        assert!(doc.get_page_content(pages[&1]).iter().all(u8::is_ascii_whitespace));
        let editor = PdfDocument::open_bytes(&out).unwrap();
        assert!(editor.annotation_list(1).unwrap().is_empty());
        assert!(place_image(&pdf, 2, [0.0, 0.0, 10.0, 10.0], 4, 2, &rgba).is_err());
        assert!(place_image(&pdf, 0, [0.0, 0.0, 10.0, 10.0], 4, 3, &rgba).is_err());
    }

    #[test]
    fn pictures_on_rotated_pages_read_upright() {
        let pdf = blank_pdf(1, 595.0, 842.0).unwrap();
        let mut doc = Document::load_mem(&pdf).unwrap();
        let page = doc.get_pages()[&1];
        doc.get_object_mut(page).unwrap().as_dict_mut().unwrap().set("Rotate", 90);
        let mut rotated = Vec::new();
        doc.save_to(&mut rotated).unwrap();
        let out = place_image(&rotated, 0, [100.0, 200.0, 150.0, 400.0], 1, 1, &[0, 0, 0, 255]).unwrap();
        let doc = Document::load_mem(&out).unwrap();
        let content = String::from_utf8(doc.get_page_content(doc.get_pages()[&1])).unwrap();
        assert!(content.contains("0.0000 200.0000 -50.0000 0.0000 150.0000 200.0000 cm"), "{content}");
        assert!(!content.contains("SMask"));
    }
}
