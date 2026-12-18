//! Photo tools for hosts that edit through whole-image operations (the mobile apps): replacing the pixels with
//! a processed copy (perspective correction, filters from the scanner core), blurring a region, reading the
//! photo's capture metadata and removing its location without re-encoding the picture.
use super::*;

/// What a photo says about itself (EXIF). Absent values are empty strings or `None`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhotoMetadata {
    /// Pixel size as stored (before EXIF orientation).
    pub width: u32,
    pub height: u32,
    /// EXIF orientation 1–8 (1 when absent).
    pub orientation: u16,
    /// DateTimeOriginal, else DateTime, as "YYYY-MM-DD HH:MM:SS".
    pub date_taken: String,
    pub camera_make: String,
    pub camera_model: String,
    pub lens: String,
    pub software: String,
    /// Decimal degrees, north and east positive.
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    /// Metres above sea level.
    pub altitude: Option<f64>,
}

impl PhotoMetadata {
    pub fn has_location(&self) -> bool {
        self.latitude.is_some() || self.longitude.is_some() || self.altitude.is_some()
    }
}

fn text(exif: &exif::Exif, tag: exif::Tag) -> String {
    match exif.get_field(tag, exif::In::PRIMARY).map(|f| &f.value) {
        Some(exif::Value::Ascii(parts)) => parts
            .iter()
            .map(|p| String::from_utf8_lossy(p).trim_end_matches('\0').trim().to_string())
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    }
}

fn degrees(exif: &exif::Exif, value: exif::Tag, reference: exif::Tag, negative: u8) -> Option<f64> {
    let exif::Value::Rational(parts) = &exif.get_field(value, exif::In::PRIMARY)?.value else { return None };
    let mut total = 0.0;
    for (part, scale) in parts.iter().zip([1.0, 60.0, 3600.0]) {
        if part.denom == 0 {
            return None;
        }
        total += part.to_f64() / scale;
    }
    let sign = match exif.get_field(reference, exif::In::PRIMARY).map(|f| &f.value) {
        Some(exif::Value::Ascii(r)) if r.first().and_then(|r| r.first()) == Some(&negative) => -1.0,
        _ => 1.0,
    };
    total.is_finite().then_some(total * sign)
}

/// Reads capture date, camera, lens and location. Files without EXIF return just the size.
pub fn photo_metadata(bytes: &[u8]) -> Result<PhotoMetadata, Error> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(Error::TooLarge);
    }
    let (width, height) = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?.into_dimensions()?;
    let mut out = PhotoMetadata { width, height, orientation: 1, ..Default::default() };
    let Ok(exif) = exif::Reader::new().read_from_container(&mut BufReader::new(Cursor::new(bytes))) else {
        return Ok(out);
    };
    out.orientation = exif
        .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .filter(|v| (1..=8).contains(v))
        .unwrap_or(1) as u16;
    let mut date = text(&exif, exif::Tag::DateTimeOriginal);
    if date.is_empty() {
        date = text(&exif, exif::Tag::DateTime);
    }
    // EXIF writes "YYYY:MM:DD HH:MM:SS".
    if date.len() >= 10 && date.as_bytes()[4] == b':' && date.as_bytes()[7] == b':' {
        date.replace_range(4..5, "-");
        date.replace_range(7..8, "-");
    }
    out.date_taken = date;
    out.camera_make = text(&exif, exif::Tag::Make);
    out.camera_model = text(&exif, exif::Tag::Model);
    out.lens = text(&exif, exif::Tag::LensModel);
    out.software = text(&exif, exif::Tag::Software);
    out.latitude = degrees(&exif, exif::Tag::GPSLatitude, exif::Tag::GPSLatitudeRef, b'S');
    out.longitude = degrees(&exif, exif::Tag::GPSLongitude, exif::Tag::GPSLongitudeRef, b'W');
    out.altitude = match exif.get_field(exif::Tag::GPSAltitude, exif::In::PRIMARY).map(|f| &f.value) {
        Some(exif::Value::Rational(v)) if v.first().is_some_and(|r| r.denom != 0) => {
            let below = exif
                .get_field(exif::Tag::GPSAltitudeRef, exif::In::PRIMARY)
                .and_then(|f| f.value.get_uint(0))
                == Some(1);
            Some(v[0].to_f64() * if below { -1.0 } else { 1.0 })
        }
        _ => None,
    };
    Ok(out)
}

/// Empties the GPS IFD of a TIFF structure in place (entry count 0, entries and their values zeroed), keeping
/// every other byte where it was, so no offset elsewhere changes. Returns whether a GPS IFD had entries.
fn scrub_gps(tiff: &mut [u8]) -> bool {
    let big = match tiff.get(..2) {
        Some(b"II") => false,
        Some(b"MM") => true,
        _ => return false,
    };
    let u16_at = |t: &[u8], o: usize| t.get(o..o + 2).map(|b| if big { u16::from_be_bytes([b[0], b[1]]) } else { u16::from_le_bytes([b[0], b[1]]) });
    let u32_at = |t: &[u8], o: usize| {
        t.get(o..o + 4).map(|b| {
            let b = [b[0], b[1], b[2], b[3]];
            if big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) }
        })
    };
    let Some(ifd0) = u32_at(tiff, 4).map(|v| v as usize) else { return false };
    let Some(count) = u16_at(tiff, ifd0) else { return false };
    let mut gps = None;
    for i in 0..count as usize {
        let entry = ifd0 + 2 + 12 * i;
        if u16_at(tiff, entry) == Some(0x8825) {
            gps = u32_at(tiff, entry + 8).map(|v| v as usize);
        }
    }
    let Some(gps) = gps else { return false };
    let Some(entries) = u16_at(tiff, gps) else { return false };
    if entries == 0 || gps + 2 + 12 * entries as usize + 4 > tiff.len() {
        return false;
    }
    for i in 0..entries as usize {
        let entry = gps + 2 + 12 * i;
        let size = match u16_at(tiff, entry + 2) {
            Some(1 | 2 | 6 | 7) => 1,
            Some(3 | 8) => 2,
            Some(4 | 9 | 11) => 4,
            Some(5 | 10 | 12) => 8,
            _ => 0,
        } as u64
            * u64::from(u32_at(tiff, entry + 4).unwrap_or(0));
        if size > 4 {
            if let Some(offset) = u32_at(tiff, entry + 8).map(|v| v as usize) {
                if let Some(end) = offset.checked_add(size as usize).filter(|end| *end <= tiff.len()) {
                    tiff[offset..end].fill(0);
                }
            }
        }
    }
    tiff[gps..gps + 2 + 12 * entries as usize + 4].fill(0);
    true
}

fn xmp_has_location(packet: &[u8]) -> bool {
    packet.windows(3).any(|w| w == b"GPS")
}

/// Removes the location (EXIF GPS and any XMP packet that carries GPS values) without re-encoding the
/// picture: JPEG, PNG, WebP and TIFF. Returns the new bytes and whether anything was removed; other formats
/// return `UnsupportedFormat` only when they actually carry a location.
///
/// The provenance stays: when a removal invalidates Content Credentials (C2PA) or drops an XMP packet, the
/// manifest is removed and the AI/source declaration, generator and prompt are written again as XMP without location.
pub fn strip_location(bytes: &[u8]) -> Result<(Vec<u8>, bool), Error> {
    let (out, removed) = strip_location_only(bytes)?;
    Ok((crate::provenance::carry::after_location_strip(bytes, out, removed), removed))
}

fn strip_location_only(bytes: &[u8]) -> Result<(Vec<u8>, bool), Error> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(Error::TooLarge);
    }
    let mut out = bytes.to_vec();
    let mut removed = false;
    match image::guess_format(bytes).map_err(|_| Error::UnsupportedFormat)? {
        ImageFormat::Jpeg => {
            let mut result = out[..2].to_vec();
            let mut at = 2;
            while at + 4 <= out.len() && out[at] == 0xFF {
                let marker = out[at + 1];
                if marker == 0xDA || marker == 0xD9 {
                    break;
                }
                let len = u16::from_be_bytes([out[at + 2], out[at + 3]]) as usize;
                let end = at + 2 + len;
                if len < 2 || end > out.len() {
                    return Err(Error::InvalidImage);
                }
                let body = &mut out[at + 4..end];
                let mut keep = true;
                if marker == 0xE1 && body.starts_with(b"Exif\0\0") {
                    removed |= scrub_gps(&mut body[6..]);
                } else if marker == 0xE1 && body.starts_with(b"http://ns.adobe.com/xap/1.0/\0") && xmp_has_location(body) {
                    keep = false;
                    removed = true;
                }
                if keep {
                    result.extend_from_slice(&out[at..end]);
                }
                at = end;
            }
            result.extend_from_slice(&out[at..]);
            out = result;
        }
        ImageFormat::Png => {
            let mut result = out[..8].to_vec();
            let mut at = 8;
            while at + 12 <= out.len() {
                let len = u32::from_be_bytes([out[at], out[at + 1], out[at + 2], out[at + 3]]) as usize;
                let end = at.checked_add(12 + len).filter(|e| *e <= out.len()).ok_or(Error::InvalidImage)?;
                let kind = [out[at + 4], out[at + 5], out[at + 6], out[at + 7]];
                let mut keep = true;
                if &kind == b"eXIf" && scrub_gps(&mut out[at + 8..at + 8 + len]) {
                    removed = true;
                    let crc = crc32fast::hash(&out[at + 4..at + 8 + len]);
                    out[at + 8 + len..end].copy_from_slice(&crc.to_be_bytes());
                } else if &kind == b"iTXt" && out[at + 8..].starts_with(b"XML:com.adobe.xmp\0") && xmp_has_location(&out[at + 8..at + 8 + len]) {
                    keep = false;
                    removed = true;
                }
                if keep {
                    result.extend_from_slice(&out[at..end]);
                }
                at = end;
            }
            result.extend_from_slice(&out[at..]);
            out = result;
        }
        ImageFormat::WebP => {
            if out.len() < 12 {
                return Err(Error::InvalidImage);
            }
            let mut result = out[..12].to_vec();
            let mut at = 12;
            let mut dropped_xmp = false;
            while at + 8 <= out.len() {
                let len = u32::from_le_bytes([out[at + 4], out[at + 5], out[at + 6], out[at + 7]]) as usize;
                let end = at.checked_add(8 + len + (len & 1)).filter(|e| *e <= out.len()).ok_or(Error::InvalidImage)?;
                let kind = [out[at], out[at + 1], out[at + 2], out[at + 3]];
                let mut keep = true;
                if &kind == b"EXIF" {
                    let body = &mut out[at + 8..at + 8 + len];
                    let skip = if body.starts_with(b"Exif\0\0") { 6 } else { 0 };
                    removed |= scrub_gps(&mut body[skip..]);
                } else if &kind == b"XMP " && xmp_has_location(&out[at + 8..at + 8 + len]) {
                    keep = false;
                    removed = true;
                    dropped_xmp = true;
                }
                if keep {
                    result.extend_from_slice(&out[at..end]);
                }
                at = end;
            }
            let size = (result.len() - 8) as u32;
            result[4..8].copy_from_slice(&size.to_le_bytes());
            if dropped_xmp && result.get(12..16) == Some(b"VP8X") {
                if let Some(flags) = result.get_mut(20) {
                    *flags &= !0x04;
                }
            }
            out = result;
        }
        ImageFormat::Tiff => removed = scrub_gps(&mut out),
        _ => {
            if photo_metadata(bytes).is_ok_and(|m| m.has_location()) {
                return Err(Error::UnsupportedFormat);
            }
        }
    }
    Ok((out, removed))
}

impl ImageDocument {
    /// Replaces the picture with processed RGBA pixels of any size as one Undo step, keeping the document's
    /// metadata (EXIF, ICC profile, resolution).
    pub fn replace_rgba(&mut self, width: u32, height: u32, pixels: Vec<u8>) -> Result<(), Error> {
        if width > MAX_DIMENSION || height > MAX_DIMENSION || u64::from(width) * u64::from(height) > MAX_PIXELS {
            return Err(Error::TooLarge);
        }
        let next = Raster::new(width, height, pixels)?;
        self.apply_raster(next);
        Ok(())
    }

    /// Blurs a rectangle (image pixels, clipped to the image) with a Gaussian of `radius` pixels (1–100),
    /// for hiding faces, numbers or addresses. One Undo step.
    pub fn blur_region(&mut self, x: u32, y: u32, width: u32, height: u32, radius: f32) -> Result<(), Error> {
        if !radius.is_finite() || !(1.0..=100.0).contains(&radius) || x >= self.width() || y >= self.height() {
            return Err(Error::InvalidImage);
        }
        let width = width.min(self.width() - x);
        let height = height.min(self.height() - y);
        if width == 0 || height == 0 {
            return Err(Error::InvalidImage);
        }
        let mut canvas = image::RgbaImage::from_raw(self.width(), self.height(), self.pixels().to_vec()).ok_or(Error::InvalidImage)?;
        let region = image::imageops::crop_imm(&canvas, x, y, width, height).to_image();
        // A blur of a small region keeps a visible average; blur twice for strong radii on small areas.
        let mut blurred = image::imageops::blur(&region, radius);
        if radius >= 8.0 {
            blurred = image::imageops::blur(&blurred, radius);
        }
        image::imageops::replace(&mut canvas, &blurred, i64::from(x), i64::from(y));
        self.apply_raster(Raster::new(self.width(), self.height(), canvas.into_raw())?);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder;

    /// A TIFF/EXIF block (little-endian) with Make, Model, DateTimeOriginal and a GPS IFD.
    fn exif_block(big_endian: bool) -> Vec<u8> {
        use exif::{experimental::Writer, Field, In, Rational, Tag, Value};
        let fields = [
            Field { tag: Tag::Make, ifd_num: In::PRIMARY, value: Value::Ascii(vec![b"Acme".to_vec()]) },
            Field { tag: Tag::Model, ifd_num: In::PRIMARY, value: Value::Ascii(vec![b"Snap 9".to_vec()]) },
            Field { tag: Tag::DateTimeOriginal, ifd_num: In::PRIMARY, value: Value::Ascii(vec![b"2024:05:17 10:20:30".to_vec()]) },
            Field { tag: Tag::GPSLatitudeRef, ifd_num: In::PRIMARY, value: Value::Ascii(vec![b"N".to_vec()]) },
            Field {
                tag: Tag::GPSLatitude,
                ifd_num: In::PRIMARY,
                value: Value::Rational(vec![Rational { num: 55, denom: 1 }, Rational { num: 45, denom: 1 }, Rational { num: 36, denom: 1 }]),
            },
            Field { tag: Tag::GPSLongitudeRef, ifd_num: In::PRIMARY, value: Value::Ascii(vec![b"W".to_vec()]) },
            Field {
                tag: Tag::GPSLongitude,
                ifd_num: In::PRIMARY,
                value: Value::Rational(vec![Rational { num: 37, denom: 1 }, Rational { num: 30, denom: 1 }, Rational { num: 0, denom: 1 }]),
            },
            Field { tag: Tag::GPSAltitude, ifd_num: In::PRIMARY, value: Value::Rational(vec![Rational { num: 1505, denom: 10 }]) },
        ];
        let mut writer = Writer::new();
        for f in &fields {
            writer.push_field(f);
        }
        let mut out = Cursor::new(Vec::new());
        writer.write(&mut out, !big_endian).unwrap();
        out.into_inner()
    }

    fn jpeg_with_exif(exif: &[u8]) -> Vec<u8> {
        let mut plain = Vec::new();
        let pixels: Vec<u8> = (0..64 * 48 * 3).map(|i| (i * 7 % 251) as u8).collect();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut plain, 85)
            .encode(&pixels, 64, 48, image::ExtendedColorType::Rgb8)
            .unwrap();
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(exif);
        let mut out = plain[..2].to_vec();
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(&app1);
        // XMP with a location is dropped too.
        let xmp = b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta><exif:GPSLatitude>55,45N</exif:GPSLatitude></x:xmpmeta>";
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&((xmp.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(xmp);
        out.extend_from_slice(&plain[2..]);
        out
    }

    #[test]
    fn reads_capture_metadata_and_strips_only_the_location() {
        for big in [false, true] {
            let jpeg = jpeg_with_exif(&exif_block(big));
            let meta = photo_metadata(&jpeg).unwrap();
            assert_eq!((meta.width, meta.height, meta.orientation), (64, 48, 1));
            assert_eq!(meta.date_taken, "2024-05-17 10:20:30");
            assert_eq!((meta.camera_make.as_str(), meta.camera_model.as_str()), ("Acme", "Snap 9"));
            assert!((meta.latitude.unwrap() - 55.76).abs() < 1e-9);
            assert!((meta.longitude.unwrap() + 37.5).abs() < 1e-9);
            assert!((meta.altitude.unwrap() - 150.5).abs() < 1e-9);

            let (clean, removed) = strip_location(&jpeg).unwrap();
            assert!(removed);
            let after = photo_metadata(&clean).unwrap();
            assert!(!after.has_location(), "{after:?}");
            assert_eq!(after.date_taken, meta.date_taken);
            assert_eq!(after.camera_model, "Snap 9");
            assert!(!clean.windows(3).any(|w| w == b"GPS"), "XMP location packet removed");
            // The compressed picture is byte-for-byte the same (no re-encoding).
            let scan = |b: &[u8]| b.windows(2).position(|w| w == [0xFF, 0xDA]).map(|p| b[p..].to_vec()).unwrap();
            assert_eq!(scan(&clean), scan(&jpeg));
            let (again, removed_again) = strip_location(&clean).unwrap();
            assert!(!removed_again && again == clean);
        }

        // PNG with an eXIf chunk: the CRC is rewritten and the file still decodes.
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[200u8; 4 * 4 * 3], 4, 4, image::ExtendedColorType::Rgb8)
            .unwrap();
        let exif = exif_block(false);
        let mut chunk = (exif.len() as u32).to_be_bytes().to_vec();
        chunk.extend_from_slice(b"eXIf");
        chunk.extend_from_slice(&exif);
        chunk.extend_from_slice(&crc32fast::hash(&chunk[4..]).to_be_bytes());
        let ihdr_end = 8 + 12 + 13;
        let png = [&png[..ihdr_end], &chunk[..], &png[ihdr_end..]].concat();
        assert!(photo_metadata(&png).unwrap().has_location());
        let (clean, removed) = strip_location(&png).unwrap();
        assert!(removed && !photo_metadata(&clean).unwrap().has_location());
        assert_eq!(photo_metadata(&clean).unwrap().camera_make, "Acme");
        image::load_from_memory(&clean).unwrap();

        // No EXIF: size only, nothing removed; garbage is an error.
        let mut tiny = Vec::new();
        image::codecs::png::PngEncoder::new(&mut tiny).write_image(&[0u8; 3], 1, 1, image::ExtendedColorType::Rgb8).unwrap();
        assert_eq!(photo_metadata(&tiny).unwrap(), PhotoMetadata { width: 1, height: 1, orientation: 1, ..Default::default() });
        assert_eq!(strip_location(&tiny).unwrap(), (tiny.clone(), false));
        assert!(photo_metadata(b"nothing").is_err());
        assert!(strip_location(b"nothing").is_err());
    }

    #[test]
    fn blur_region_and_replace_pixels_are_single_undo_steps() {
        let (w, h) = (40u32, 20u32);
        let pixels: Vec<u8> = (0..w * h).flat_map(|i| if (i % w + i / w) % 2 == 0 { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
        let mut doc = ImageDocument::from_rgba(w, h, pixels.clone(), None).unwrap();
        doc.blur_region(0, 0, 20, 20, 2.0).unwrap();
        let px = |d: &ImageDocument, x: u32, y: u32| d.pixels()[((y * w + x) * 4) as usize];
        // Inside: the checkerboard averages to mid grey; outside: untouched.
        assert!((90..=165).contains(&px(&doc, 10, 10)), "{}", px(&doc, 10, 10));
        assert_eq!(&doc.pixels()[((10 * w + 30) * 4) as usize..][..4], &pixels[((10 * w + 30) * 4) as usize..][..4]);
        assert!(doc.undo());
        assert_eq!(doc.pixels(), &pixels[..]);
        assert!(doc.blur_region(50, 0, 5, 5, 2.0).is_err());
        assert!(doc.blur_region(0, 0, 5, 5, 0.0).is_err());

        doc.replace_rgba(2, 1, vec![1, 2, 3, 255, 4, 5, 6, 255]).unwrap();
        assert_eq!((doc.width(), doc.height()), (2, 1));
        assert!(doc.undo());
        assert_eq!((doc.width(), doc.height()), (w, h));
        assert!(doc.replace_rgba(2, 2, vec![0; 4]).is_err());
    }

    #[test]
    fn malformed_webp_chunks_do_not_panic_in_location_or_metadata_removal() {
        let mut xmp_only = b"RIFF\x10\x00\x00\x00WEBPXMP \x04\x00\x00\x00GPS ".to_vec();
        let _ = strip_location(&xmp_only);
        let _ = crate::remove_metadata(&xmp_only);
        xmp_only = b"RIFF\x0c\x00\x00\x00WEBPVP8X\x00\x00\x00\x00".to_vec();
        let _ = strip_location(&xmp_only);
        assert!(crate::remove_metadata(&xmp_only).is_err());
    }
}
