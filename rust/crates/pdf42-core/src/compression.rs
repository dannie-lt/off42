//! Smaller PDFs the way PDF42 on macOS does it ("Reduce File Size" with three levels): pictures drawn at more
//! than the target resolution are downsampled and re-encoded as JPEG; text and vector graphics stay as they
//! are. Uncompressed streams are Flate-compressed and objects are packed into object streams. Never returns a
//! file bigger than the original.
//!
//! Pictures that are re-encoded: 8-bit DeviceGray, DeviceRGB or ICCBased (1 or 3 components) images with no
//! filter, FlateDecode or DCTDecode, without a Decode array or colour-key mask (soft masks stay as they are).
//! Other pictures (CMYK, indexed, 1-bit, JPEG 2000, JBIG2) are kept.
use super::*;
use lopdf::{content::Content, Dictionary, Stream};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompressionLevel {
    /// 100 dpi, JPEG quality 50.
    Smallest,
    /// 150 dpi, JPEG quality 62.
    Balanced,
    /// 220 dpi, JPEG quality 78.
    High,
}

impl CompressionLevel {
    /// "smallest", "balanced" or "high" (case-insensitive).
    pub fn named(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "smallest" => Some(Self::Smallest),
            "balanced" => Some(Self::Balanced),
            "high" => Some(Self::High),
            _ => None,
        }
    }
    pub fn dpi(self) -> f64 {
        [100., 150., 220.][self as usize]
    }
    pub fn jpeg_quality(self) -> u8 {
        [50, 62, 78][self as usize]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompressionResult {
    /// The smaller file, or the original bytes when nothing could be saved.
    pub bytes: Vec<u8>,
    pub images_resampled: usize,
    pub reduced: bool,
}

type Matrix = [f64; 6];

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

fn resource<'a>(doc: &'a Document, resources: Option<&'a Dictionary>, kind: &[u8]) -> Option<&'a Dictionary> {
    let value = resources?.get(kind).ok()?;
    doc.dereference(value).ok()?.1.as_dict().ok()
}

/// The largest size (points) each image XObject is drawn at, through nested forms.
fn drawn_sizes(
    doc: &Document,
    data: &[u8],
    resources: Option<&Dictionary>,
    ctm: Matrix,
    depth: usize,
    sizes: &mut HashMap<ObjectId, (f64, f64)>,
) {
    let Ok(content) = Content::decode(data) else { return };
    let mut ctm = ctm;
    let mut stack = Vec::new();
    for op in &content.operations {
        match op.operator.as_str() {
            "q" => stack.push(ctm),
            "Q" => ctm = stack.pop().unwrap_or(ctm),
            "cm" => {
                let v: Vec<f64> = op.operands.iter().filter_map(|o| o.as_float().ok().map(f64::from)).collect();
                if v.len() == 6 {
                    ctm = mul(&[v[0], v[1], v[2], v[3], v[4], v[5]], &ctm);
                }
            }
            "Do" => {
                let Some(id) = op
                    .operands
                    .first()
                    .and_then(|o| o.as_name().ok())
                    .and_then(|name| resource(doc, resources, b"XObject")?.get(name).ok())
                    .and_then(|o| o.as_reference().ok())
                else {
                    continue;
                };
                let Ok(stream) = doc.get_object(id).and_then(Object::as_stream) else { continue };
                match stream.dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()) {
                    Some(b"Image") => {
                        let size = (ctm[0].hypot(ctm[1]), ctm[2].hypot(ctm[3]));
                        let entry = sizes.entry(id).or_insert((0., 0.));
                        entry.0 = entry.0.max(size.0);
                        entry.1 = entry.1.max(size.1);
                    }
                    Some(b"Form") if depth < 8 => {
                        let matrix: Vec<f64> = stream
                            .dict
                            .get(b"Matrix")
                            .and_then(Object::as_array)
                            .map(|a| a.iter().filter_map(|o| o.as_float().ok().map(f64::from)).collect())
                            .unwrap_or_default();
                        let matrix = if matrix.len() == 6 {
                            [matrix[0], matrix[1], matrix[2], matrix[3], matrix[4], matrix[5]]
                        } else {
                            [1., 0., 0., 1., 0., 0.]
                        };
                        let inner = stream
                            .dict
                            .get(b"Resources")
                            .ok()
                            .and_then(|o| doc.dereference(o).ok())
                            .and_then(|(_, o)| o.as_dict().ok())
                            .or(resources);
                        let data = stream
                            .decompressed_content_with_limit(32 * 1024 * 1024)
                            .unwrap_or_else(|_| stream.content.clone());
                        drawn_sizes(doc, &data, inner, mul(&matrix, &ctm), depth + 1, sizes);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

fn components(doc: &Document, dict: &Dictionary) -> Option<u8> {
    let space = doc.dereference(dict.get(b"ColorSpace").ok()?).ok()?.1;
    match space {
        Object::Name(n) if n == b"DeviceRGB" => Some(3),
        Object::Name(n) if n == b"DeviceGray" => Some(1),
        Object::Array(a) if a.first().and_then(|o| o.as_name().ok()) == Some(b"ICCBased") => {
            let profile = doc.dereference(a.get(1)?).ok()?.1.as_stream().ok()?;
            match profile.dict.get(b"N").ok()?.as_i64().ok()? {
                1 => Some(1),
                3 => Some(3),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The decoded samples of an eligible picture, and whether it was a JPEG already.
fn samples(doc: &Document, stream: &Stream) -> Option<(u32, u32, u8, Vec<u8>, bool)> {
    let d = &stream.dict;
    if d.get(b"ImageMask").ok().and_then(|o| o.as_bool().ok()) == Some(true)
        || d.get(b"Decode").is_ok()
        || d.get(b"Mask").is_ok()
        || d.get(b"BitsPerComponent").ok()?.as_i64().ok()? != 8
    {
        return None;
    }
    let width = u32::try_from(d.get(b"Width").ok()?.as_i64().ok()?).ok()?;
    let height = u32::try_from(d.get(b"Height").ok()?.as_i64().ok()?).ok()?;
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 40_000_000 {
        return None;
    }
    let n = components(doc, d)?;
    let filters: Vec<&[u8]> = match d.get(b"Filter").ok().and_then(|o| doc.dereference(o).ok()).map(|(_, o)| o) {
        None => Vec::new(),
        Some(Object::Name(f)) => vec![f.as_slice()],
        Some(Object::Array(a)) => {
            let mut list = Vec::with_capacity(a.len());
            for item in a {
                let name = doc.dereference(item).ok()?.1.as_name().ok()?;
                list.push(name);
            }
            list
        }
        Some(_) => return None,
    };
    let expected = (width as usize).checked_mul(height as usize)?.checked_mul(n as usize)?;
    match filters.as_slice() {
        [b"DCTDecode"] => {
            let image = image::load_from_memory_with_format(&stream.content, image::ImageFormat::Jpeg).ok()?;
            if (image.width(), image.height()) != (width, height) {
                return None;
            }
            let data = if n == 1 { image.into_luma8().into_raw() } else { image.into_rgb8().into_raw() };
            Some((width, height, n, data, true))
        }
        [] | [b"FlateDecode"] => {
            let data = if filters.is_empty() {
                stream.content.clone()
            } else {
                stream.decompressed_content_with_limit(expected.saturating_add(1)).ok()?
            };
            (data.len() == expected).then_some((width, height, n, data, false))
        }
        _ => None,
    }
}

fn jpeg(width: u32, height: u32, n: u8, data: &[u8], quality: u8) -> Option<Vec<u8>> {
    use image::ImageEncoder;
    let mut out = Vec::new();
    let colour = if n == 1 { image::ExtendedColorType::L8 } else { image::ExtendedColorType::Rgb8 };
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality).write_image(data, width, height, colour).ok()?;
    Some(out)
}

fn resample(width: u32, height: u32, n: u8, data: Vec<u8>, to: (u32, u32)) -> Option<Vec<u8>> {
    use image::imageops::{resize, FilterType};
    Some(if n == 1 {
        resize(&image::GrayImage::from_raw(width, height, data)?, to.0, to.1, FilterType::Triangle).into_raw()
    } else {
        resize(&image::RgbImage::from_raw(width, height, data)?, to.0, to.1, FilterType::Triangle).into_raw()
    })
}

/// Compresses PDF bytes. Password-protected and signed PDFs are refused (rewriting would break them).
pub fn compress_pdf(data: &[u8], level: CompressionLevel) -> Result<CompressionResult, String> {
    let mut source = match PdfDocument::probe_open_bytes(data)? {
        PdfOpenProbe::Ready(doc) => doc,
        PdfOpenProbe::PasswordRequired => return Err("Password-protected PDF: remove the password first".into()),
    };
    if !source.allows_changes() {
        return Err("This PDF is read-only".into());
    }
    source.compress_streams();
    let (bytes, _) = source.save_snapshot()?;
    let mut doc = Document::load_mem_with_options(
        &bytes,
        LoadOptions { max_decompressed_size: Some(32 * 1024 * 1024), ..Default::default() },
    )
    .map_err(|e| e.to_string())?;
    let mut sizes = HashMap::new();
    for page in doc.get_pages().into_values() {
        let (own, inherited) = doc.get_page_resources(page).map_err(|e| e.to_string())?;
        let mut merged = Dictionary::new();
        for id in inherited.iter().rev() {
            if let Ok(d) = doc.get_dictionary(*id) {
                for (k, v) in d.iter() {
                    merged.set(k.clone(), v.clone());
                }
            }
        }
        if let Some(d) = own {
            for (k, v) in d.iter() {
                merged.set(k.clone(), v.clone());
            }
        }
        let content = doc.get_page_content(page);
        drawn_sizes(&doc, &content, Some(&merged), [1., 0., 0., 1., 0., 0.], 0, &mut sizes);
    }
    let mut resampled = 0;
    for (id, (shown_w, shown_h)) in sizes {
        let Ok(stream) = doc.get_object(id).and_then(Object::as_stream) else { continue };
        let Some((width, height, n, samples, was_jpeg)) = samples(&doc, stream) else { continue };
        if shown_w <= 0. || shown_h <= 0. {
            continue;
        }
        let dpi = (width as f64 / (shown_w / 72.)).max(height as f64 / (shown_h / 72.));
        let scale = level.dpi() / dpi;
        let (target, pixels) = if scale < 0.8 {
            let to = (((width as f64 * scale).ceil() as u32).max(1), ((height as f64 * scale).ceil() as u32).max(1));
            let Some(pixels) = resample(width, height, n, samples, to) else { continue };
            (to, pixels)
        } else if was_jpeg {
            continue;
        } else {
            ((width, height), samples)
        };
        let Some(encoded) = jpeg(target.0, target.1, n, &pixels, level.jpeg_quality()) else { continue };
        // A lossless picture at its resolution is only turned into a JPEG when that halves it (photographs);
        // line art and screenshots stay lossless.
        let worth = if target == (width, height) { encoded.len() * 2 < stream.content.len() } else { encoded.len() < stream.content.len() };
        if !worth {
            continue;
        }
        let Ok(Object::Stream(stream)) = doc.get_object_mut(id) else { continue };
        stream.dict.set("Width", target.0 as i64);
        stream.dict.set("Height", target.1 as i64);
        stream.dict.set("BitsPerComponent", 8);
        stream.dict.set("Filter", "DCTDecode");
        stream.dict.remove(b"DecodeParms");
        stream.set_content(encoded);
        stream.allows_compression = false;
        resampled += 1;
    }
    doc.prune_objects();
    if doc.version.as_str() < "1.5" {
        doc.version = "1.5".into();
    }
    let mut out = Vec::new();
    doc.save_with_options(&mut out, lopdf::SaveOptions::builder().use_object_streams(true).use_xref_streams(true).build())
        .map_err(|e| e.to_string())?;
    if out.len() >= data.len() {
        return Ok(CompressionResult { bytes: data.to_vec(), images_resampled: 0, reduced: false });
    }
    Ok(CompressionResult { bytes: out, images_resampled: resampled, reduced: true })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::dictionary;

    /// One page drawing a 1200×900 photo-like RGB picture (Flate) on 4×3 inches (300 dpi), with a text line.
    fn photo_pdf() -> Vec<u8> {
        let (w, h) = (1200u32, 900u32);
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        let mut seed = 7u32;
        for y in 0..h {
            for x in 0..w {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let noise = (seed >> 24) as u8 / 8;
                rgb.extend_from_slice(&[(x / 5) as u8 ^ noise, (y / 4) as u8, ((x + y) / 9) as u8 ^ noise]);
            }
        }
        let mut doc = Document::with_version("1.4");
        let pages = doc.new_object_id();
        let mut image = Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64,
                "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8 },
            rgb,
        );
        image.compress().unwrap();
        let image = doc.add_object(image);
        let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
        let content = doc.add_object(Stream::new(dictionary! {}, b"q 288 0 0 216 72 400 cm /Im1 Do Q BT /F1 12 Tf 72 300 Td (Caption stays) Tj ET".to_vec()));
        let page = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages, "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Contents" => content, "Resources" => dictionary! { "XObject" => dictionary! { "Im1" => image }, "Font" => dictionary! { "F1" => font } } });
        doc.objects.insert(pages, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }));
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn downsamples_pictures_to_the_level_and_keeps_text() {
        let input = photo_pdf();
        for (level, expected_width) in [(CompressionLevel::Smallest, 400), (CompressionLevel::Balanced, 600), (CompressionLevel::High, 880)] {
            let result = compress_pdf(&input, level).unwrap();
            assert!(result.reduced && result.bytes.len() < input.len() / 3, "{level:?}: {} → {}", input.len(), result.bytes.len());
            assert_eq!(result.images_resampled, 1);
            let doc = Document::load_mem(&result.bytes).unwrap();
            assert_eq!(doc.get_pages().len(), 1);
            assert!(doc.extract_text(&[1]).unwrap().contains("Caption stays"));
            let image = doc
                .objects
                .values()
                .filter_map(|o| o.as_stream().ok())
                .find(|s| s.dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()) == Some(b"Image"))
                .unwrap();
            assert_eq!(image.dict.get(b"Filter").unwrap().as_name().unwrap(), b"DCTDecode");
            assert_eq!(image.dict.get(b"Width").unwrap().as_i64().unwrap(), expected_width);
            let decoded = image::load_from_memory_with_format(&image.content, image::ImageFormat::Jpeg).unwrap();
            assert_eq!(decoded.width() as i64, expected_width);
            assert_eq!(decoded.height() as i64, image.dict.get(b"Height").unwrap().as_i64().unwrap());
        }
        // A second pass has nothing left to gain and returns the input unchanged.
        let once = compress_pdf(&input, CompressionLevel::Balanced).unwrap().bytes;
        let twice = compress_pdf(&once, CompressionLevel::Balanced).unwrap();
        assert!(!twice.reduced && twice.bytes == once);
        assert_eq!(CompressionLevel::named("HIGH"), Some(CompressionLevel::High));
        assert_eq!(CompressionLevel::named("max"), None);
        assert!(compress_pdf(b"%PDF-1.4 broken", CompressionLevel::Balanced).is_err());
    }
}
