//! Carrying provenance through saves, location stripping and metadata removal.
//!
//! A C2PA manifest cannot stay valid once the pixels change, so it is never copied into a re-encoded file. Instead
//! the saved file gets an XMP packet with the IPTC digital source type derived from the source's verdict (after an
//! edit, AI content becomes `compositeWithTrainedAlgorithmicMedia`; unchanged pixels keep their type), the original
//! generator as `xmp:CreatorTool`, an `xmpMM:History` naming the original generator and OFF42 IMG42, `dc:title`,
//! the credit line, AI system and prompt. PNG generator text (`parameters`, ComfyUI `prompt`/`workflow`, …) is copied
//! when PNG is saved as PNG. When neither the pixels nor the format change, the source bytes are written back as
//! they are, so signed credentials stay valid.
use super::{containers, provenance, SignatureStatus, Verdict, VerdictSource};
use crate::Error;

const IPTC_DST: &str = "http://cv.iptc.org/newscodes/digitalsourcetype/";
/// The name written into the XMP history for saves by the engine.
pub const EDITOR_AGENT: &str = "OFF42 IMG42";
/// Longest prompt copied into XMP, in escaped bytes (JPEG keeps XMP in one 64 KB segment).
const MAX_PROMPT: usize = 30_000;
/// Longest other text field, in escaped bytes; at most eight such fields are written.
const MAX_FIELD: usize = 3_000;

/// The metadata of an opened file that matters when saving it again.
pub(crate) struct Source {
    pub bytes: std::sync::Arc<[u8]>,
    pub fingerprint: [u8; 32],
}

/// Whether a file has metadata worth carrying (C2PA, XMP, IPTC or PNG text); EXIF is handled by the encoders.
pub(crate) fn worth_keeping(bytes: &[u8]) -> Option<&'static str> {
    let blocks = containers::scan(bytes);
    let has = blocks.c2pa.is_some() || !blocks.xmp.is_empty() || blocks.iptc.is_some() || !blocks.text.is_empty();
    (has && matches!(blocks.format, "jpeg" | "png" | "webp")).then_some(blocks.format)
}

/// SHA-256 over size, resolution and pixels.
pub(crate) fn fingerprint(width: u32, height: u32, dpi: Option<(u32, u32)>, pixels: &[u8], pixels16: Option<&[u16]>) -> [u8; 32] {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update(width.to_le_bytes());
    h.update(height.to_le_bytes());
    let (x, y) = dpi.unwrap_or((0, 0));
    h.update(x.to_le_bytes());
    h.update(y.to_le_bytes());
    h.update(pixels);
    if let Some(high) = pixels16 {
        for v in high {
            h.update(v.to_le_bytes());
        }
    }
    h.finalize().into()
}

/// XML-escapes `text`, cut at a character boundary so the result stays within `max` bytes.
fn escape_max(text: &str, max: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max));
    for c in text.chars() {
        let entity = match c {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '"' => "&quot;",
            // XML 1.0 does not allow most control characters.
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => continue,
            _ => "",
        };
        if out.len() + entity.len().max(c.len_utf8()) > max {
            break;
        }
        if entity.is_empty() { out.push(c) } else { out.push_str(entity) }
    }
    out
}

/// Short fields (generator, model, title, credit): together with the prompt the packet stays far below the 64 KB
/// of one JPEG APP1 segment.
fn escape(text: &str) -> String {
    escape_max(text, MAX_FIELD)
}

/// "2026-05-01 09:30:00" or an ISO date → an XMP date, or nothing.
fn xmp_date(when: &str) -> Option<String> {
    let w = when.trim();
    let b = w.as_bytes();
    (b.len() >= 10 && b[4] == b'-' && b[7] == b'-' && b[..4].iter().all(u8::is_ascii_digit)).then(|| w.replacen(' ', "T", 1))
}

/// The XMP packet describing `source`'s provenance after a save (`edited`: the pixels changed). `None` when the
/// source declares nothing worth writing.
pub fn provenance_xmp(source: &[u8], edited: bool) -> Option<String> {
    let p = provenance(source);
    let declared_by_metadata = matches!(p.source, VerdictSource::C2pa | VerdictSource::Iptc);
    let dst = match p.verdict {
        Verdict::AiGenerated if !edited => "trainedAlgorithmicMedia".to_string(),
        Verdict::AiGenerated | Verdict::AiEdited | Verdict::CompositeWithAi => "compositeWithTrainedAlgorithmicMedia".to_string(),
        // Non-AI declarations hold only while the pixels are those that were declared.
        _ if !edited && declared_by_metadata && !p.digital_source_type.is_empty() => p.digital_source_type.clone(),
        _ => String::new(),
    };
    if dst.is_empty() && p.generator.is_empty() && p.title.is_empty() && p.prompt.is_empty() {
        return None;
    }
    let mut attributes = String::new();
    let mut elements = String::new();
    let creator = if p.generator.is_empty() { EDITOR_AGENT.to_string() } else { p.generator.clone() };
    attributes.push_str(&format!(" xmp:CreatorTool=\"{}\"", escape(&creator)));
    if let Some(date) = xmp_date(&p.when) {
        attributes.push_str(&format!(" xmp:CreateDate=\"{}\"", escape(&date)));
    }
    if !p.organisation.is_empty() {
        attributes.push_str(&format!(" photoshop:Credit=\"{}\"", escape(&p.organisation)));
    }
    if !dst.is_empty() {
        let uri = if dst.contains(':') { dst.clone() } else { format!("{IPTC_DST}{dst}") };
        elements.push_str(&format!("<Iptc4xmpExt:DigitalSourceType rdf:resource=\"{}\"/>", escape(&uri)));
    }
    if !p.model.is_empty() {
        elements.push_str(&format!("<Iptc4xmpExt:AISystemUsed>{}</Iptc4xmpExt:AISystemUsed>", escape(&p.model)));
    }
    if !p.prompt.is_empty() {
        let prompt = escape_max(&p.prompt, MAX_PROMPT);
        elements.push_str(&format!("<Iptc4xmpExt:AIPromptInformation>{prompt}</Iptc4xmpExt:AIPromptInformation>"));
    }
    if !p.title.is_empty() {
        elements.push_str(&format!(
            "<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:title>",
            escape(&p.title)
        ));
    }
    let event = |action: &str, agent: &str| {
        format!(
            "<rdf:li rdf:parseType=\"Resource\"><stEvt:action>{action}</stEvt:action><stEvt:softwareAgent>{}</stEvt:softwareAgent></rdf:li>",
            escape(agent)
        )
    };
    let mut history = String::new();
    if !p.generator.is_empty() {
        history.push_str(&event("created", &p.generator));
    }
    history.push_str(&event(if edited { "saved" } else { "converted" }, EDITOR_AGENT));
    elements.push_str(&format!("<xmpMM:History><rdf:Seq>{history}</rdf:Seq></xmpMM:History>"));
    Some(format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"{EDITOR_AGENT}\">\
         <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
         <rdf:Description rdf:about=\"\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:photoshop=\"http://ns.adobe.com/photoshop/1.0/\" \
         xmlns:Iptc4xmpExt=\"http://iptc.org/std/Iptc4xmpExt/2008-02-29/\" xmlns:xmpMM=\"http://ns.adobe.com/xap/1.0/mm/\" \
         xmlns:stEvt=\"http://ns.adobe.com/xap/1.0/sType/ResourceEvent#\"{attributes}>{elements}</rdf:Description>\
         </rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>"
    ))
}

fn be32(b: &[u8], at: usize) -> Option<usize> {
    b.get(at..at + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]) as usize)
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 12);
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(kind);
    out.extend(data);
    let mut crc = crc32fast::Hasher::new();
    crc.update(kind);
    crc.update(data);
    out.extend(crc.finalize().to_be_bytes());
    out
}

/// A JPEG marker segment: (marker, start, end) with `end` past the segment.
type Segment = (u8, usize, usize);

/// The JPEG marker segments before the scan, and where the scan starts.
fn jpeg_segments(bytes: &[u8]) -> Option<(Vec<Segment>, usize)> {
    if !bytes.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut out = Vec::new();
    let mut at = 2;
    while at + 4 <= bytes.len() && bytes[at] == 0xff {
        let marker = bytes[at + 1];
        if marker == 0xda || marker == 0xd9 {
            break;
        }
        let len = u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]) as usize;
        let end = at + 2 + len;
        if len < 2 || end > bytes.len() {
            return None;
        }
        out.push((marker, at, end));
        at = end;
    }
    Some((out, at))
}

const XMP_SIGNATURE: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";

fn is_xmp_segment(bytes: &[u8], (marker, start, end): Segment) -> bool {
    marker == 0xe1 && bytes[start + 4..end].starts_with(XMP_SIGNATURE)
}

/// What a container change does: which blocks to drop and what to insert.
#[derive(Default)]
struct Change {
    xmp: Option<String>,
    /// Replace XMP already in the output (otherwise keep it and add none).
    replace_xmp: bool,
    drop_c2pa: bool,
    /// PNG text chunks (complete chunks) to add.
    png_text: Vec<Vec<u8>>,
}

fn apply(output: &[u8], change: &Change) -> Result<Vec<u8>, Error> {
    if output.starts_with(&[0xff, 0xd8]) {
        let (segments, _) = jpeg_segments(output).ok_or(Error::InvalidImage)?;
        let has_xmp = segments.iter().any(|s| is_xmp_segment(output, *s));
        let write_xmp = change.xmp.as_ref().filter(|_| change.replace_xmp || !has_xmp);
        let mut out = output[..2].to_vec();
        let mut inserted = write_xmp.is_none();
        let mut at = 2;
        for &(marker, start, end) in &segments {
            let leading = marker == 0xe0 || (marker == 0xe1 && output[start + 4..end].starts_with(b"Exif\0\0"));
            if !inserted && !leading {
                out.extend(xmp_segment(write_xmp.unwrap())?);
                inserted = true;
            }
            let drop = (write_xmp.is_some() && is_xmp_segment(output, (marker, start, end)))
                || (change.drop_c2pa && marker == 0xeb && output[start + 4..end].starts_with(b"JP"));
            if !drop {
                out.extend_from_slice(&output[start..end]);
            }
            at = end;
        }
        if !inserted {
            out.extend(xmp_segment(write_xmp.unwrap())?);
        }
        out.extend_from_slice(&output[at..]);
        return Ok(out);
    }
    if output.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut chunks = Vec::new();
        let mut at = 8;
        while let (Some(len), Some(kind)) = (be32(output, at), output.get(at + 4..at + 8)) {
            let end = (at + 12).checked_add(len).filter(|e| *e <= output.len()).ok_or(Error::InvalidImage)?;
            chunks.push((<[u8; 4]>::try_from(kind).unwrap_or_default(), at, end));
            at = end;
        }
        let is_xmp = |kind: &[u8; 4], start: usize| kind == b"iTXt" && output[start + 8..].starts_with(b"XML:com.adobe.xmp\0");
        let has_xmp = chunks.iter().any(|(k, s, _)| is_xmp(k, *s));
        let write_xmp = change.xmp.as_ref().filter(|_| change.replace_xmp || !has_xmp);
        let mut out = output[..8].to_vec();
        let mut inserted = false;
        for (kind, start, end) in &chunks {
            if !inserted && (kind == b"IDAT" || kind == b"IEND") {
                if let Some(xmp) = write_xmp {
                    let data = [b"XML:com.adobe.xmp\0\0\0\0\0".as_slice(), xmp.as_bytes()].concat();
                    out.extend(png_chunk(b"iTXt", &data));
                }
                for chunk in &change.png_text {
                    out.extend_from_slice(chunk);
                }
                inserted = true;
            }
            let drop = (write_xmp.is_some() && is_xmp(kind, *start)) || (change.drop_c2pa && kind == b"caBX");
            if !drop {
                out.extend_from_slice(&output[*start..*end]);
            }
        }
        out.extend_from_slice(&output[at.min(output.len())..]);
        return Ok(out);
    }
    if output.len() >= 16 && &output[0..4] == b"RIFF" && &output[8..12] == b"WEBP" {
        let mut chunks: Vec<([u8; 4], Vec<u8>)> = Vec::new();
        let mut at = 12;
        while at + 8 <= output.len() {
            let len = u32::from_le_bytes([output[at + 4], output[at + 5], output[at + 6], output[at + 7]]) as usize;
            let end = (at + 8).checked_add(len).filter(|e| *e <= output.len()).ok_or(Error::InvalidImage)?;
            chunks.push((output[at..at + 4].try_into().unwrap_or_default(), output[at + 8..end].to_vec()));
            at = end + (len & 1);
        }
        let has_xmp = chunks.iter().any(|(k, _)| k == b"XMP ");
        let write_xmp = change.xmp.as_ref().filter(|_| change.replace_xmp || !has_xmp);
        chunks.retain(|(k, _)| !((write_xmp.is_some() && k == b"XMP ") || (change.drop_c2pa && k == b"C2PA")));
        if let Some(xmp) = write_xmp {
            if chunks.first().map(|c| &c.0) != Some(b"VP8X") {
                let (width, height, alpha) = webp_canvas(&chunks).ok_or(Error::InvalidImage)?;
                let mut vp8x = vec![if alpha { 0x10 } else { 0 }, 0, 0, 0];
                vp8x.extend(&(width - 1).to_le_bytes()[..3]);
                vp8x.extend(&(height - 1).to_le_bytes()[..3]);
                chunks.insert(0, (*b"VP8X", vp8x));
            }
            if chunks[0].1.len() < 10 {
                return Err(Error::InvalidImage);
            }
            chunks[0].1[0] |= 0x04;
            chunks.push((*b"XMP ", xmp.as_bytes().to_vec()));
        }
        let mut out = b"RIFF\0\0\0\0WEBP".to_vec();
        for (kind, data) in &chunks {
            out.extend(kind);
            out.extend((data.len() as u32).to_le_bytes());
            out.extend(data);
            if data.len() % 2 == 1 {
                out.push(0);
            }
        }
        let size = (out.len() - 8) as u32;
        out[4..8].copy_from_slice(&size.to_le_bytes());
        return Ok(out);
    }
    // Other formats (TIFF, GIF, BMP) are written without provenance.
    Ok(output.to_vec())
}

fn xmp_segment(xmp: &str) -> Result<Vec<u8>, Error> {
    let len = XMP_SIGNATURE.len() + xmp.len() + 2;
    if len > 0xffff {
        return Err(Error::TooLarge);
    }
    let mut out = vec![0xff, 0xe1];
    out.extend((len as u16).to_be_bytes());
    out.extend(XMP_SIGNATURE);
    out.extend(xmp.as_bytes());
    Ok(out)
}

/// Canvas size and alpha of a simple (VP8L or VP8) WebP.
fn webp_canvas(chunks: &[([u8; 4], Vec<u8>)]) -> Option<(u32, u32, bool)> {
    let (kind, data) = chunks.first()?;
    match kind {
        b"VP8L" if data.len() >= 5 && data[0] == 0x2f => {
            let bits = u32::from_le_bytes([data[1], data[2], data[3], data[4]]);
            Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1, bits >> 28 & 1 == 1))
        }
        b"VP8 " if data.len() >= 10 && data[3..6] == [0x9d, 0x01, 0x2a] => {
            let w = u16::from_le_bytes([data[6], data[7]]) & 0x3fff;
            let h = u16::from_le_bytes([data[8], data[9]]) & 0x3fff;
            (w > 0 && h > 0).then_some((u32::from(w), u32::from(h), false))
        }
        _ => None,
    }
}

/// PNG text chunks of `source` worth copying into a PNG save (everything but XMP and raw profiles).
fn png_text_chunks(source: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    if !source.starts_with(b"\x89PNG\r\n\x1a\n") {
        return out;
    }
    let mut at = 8;
    while let (Some(len), Some(kind)) = (be32(source, at), source.get(at + 4..at + 8)) {
        let Some(chunk) = source.get(at..(at + 12).saturating_add(len)) else { break };
        if matches!(kind, b"tEXt" | b"zTXt" | b"iTXt") {
            let data = &chunk[8..8 + len];
            if !(data.starts_with(b"XML:com.adobe.xmp\0") || data.starts_with(b"Raw profile type ")) {
                out.push(chunk.to_vec());
            }
        }
        at += 12 + len;
    }
    out
}

fn container(bytes: &[u8]) -> &'static str {
    containers::scan(bytes).format
}

/// Writes `source`'s provenance into `output`, a new encoding of the same picture (any engine or host encoder):
/// - `edited == false` and the same container (JPEG, PNG or WebP): returns `source` unchanged, so its metadata —
///   including valid Content Credentials — survives;
/// - otherwise adds an XMP packet (see the module documentation; existing XMP in `output` is replaced) and, for
///   PNG → PNG, the source's PNG text chunks. C2PA is never copied.
///
/// TIFF, GIF and BMP outputs are returned unchanged (they lose the provenance; compare `provenance()` of the
/// result). Sources without provenance metadata give `output` unchanged.
pub fn carry_provenance(source: &[u8], output: &[u8], edited: bool) -> Result<Vec<u8>, Error> {
    let Some(format) = worth_keeping(source) else { return Ok(output.to_vec()) };
    if !edited && container(output) == format {
        return Ok(source.to_vec());
    }
    let change = Change {
        xmp: provenance_xmp(source, edited),
        replace_xmp: true,
        drop_c2pa: true,
        png_text: if container(output) == "png" { png_text_chunks(source) } else { Vec::new() },
    };
    if change.xmp.is_none() && change.png_text.is_empty() {
        return Ok(output.to_vec());
    }
    apply(output, &change)
}

/// Location stripping must not lose the provenance: when it changed the file and the source has C2PA (which the
/// change invalidates) or lost an XMP packet, the C2PA manifest is removed and the provenance is written as XMP
/// (pixels unchanged). Other files are returned as stripped.
pub(crate) fn after_location_strip(source: &[u8], stripped: Vec<u8>, removed: bool) -> Vec<u8> {
    if !removed {
        return stripped;
    }
    let before = containers::scan(source);
    let after = containers::scan(&stripped);
    if before.c2pa.is_none() && before.xmp.len() == after.xmp.len() {
        return stripped;
    }
    let change = Change { xmp: provenance_xmp(source, false), replace_xmp: false, drop_c2pa: true, png_text: Vec::new() };
    apply(&stripped, &change).unwrap_or(stripped)
}

/// The result of [`remove_metadata`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MetadataRemoval {
    pub bytes: Vec<u8>,
    /// Anything was removed.
    pub removed: bool,
    /// The file carried provenance (a verdict, Content Credentials, generator or prompt) and no longer does.
    pub provenance_removed: bool,
    /// The file declared AI generation or editing and no longer does: tell the user.
    pub ai_label_removed: bool,
}

/// Removes all metadata without re-encoding the picture (JPEG, PNG, WebP): EXIF (except the orientation, kept as a
/// minimal EXIF block so the picture does not turn), XMP, IPTC, C2PA Content Credentials, comments and PNG text. ICC
/// colour profiles, PNG colour/resolution chunks and the JFIF header stay. The result says whether provenance and an
/// AI label were removed, so the interface can tell the user.
pub fn remove_metadata(bytes: &[u8]) -> Result<MetadataRemoval, Error> {
    if bytes.len() as u64 > crate::MAX_FILE_BYTES {
        return Err(Error::TooLarge);
    }
    let orientation = exif::Reader::new()
        .read_from_container(&mut std::io::BufReader::new(std::io::Cursor::new(bytes)))
        .ok()
        .and_then(|e| e.get_field(exif::Tag::Orientation, exif::In::PRIMARY).and_then(|f| f.value.get_uint(0)))
        .filter(|v| (2..=8).contains(v));
    let mut minimal_exif = match orientation {
        Some(o) => {
            let mut writer = exif::experimental::Writer::new();
            let field = exif::Field { tag: exif::Tag::Orientation, ifd_num: exif::In::PRIMARY, value: exif::Value::Short(vec![o as u16]) };
            writer.push_field(&field);
            let mut tiff = std::io::Cursor::new(Vec::new());
            writer.write(&mut tiff, false).map_err(|_| Error::InvalidImage)?;
            Some(tiff.into_inner())
        }
        None => None,
    };
    let out = if let Some((segments, at)) = jpeg_segments(bytes) {
        let mut out = bytes[..2].to_vec();
        let mut orientation_segment = minimal_exif.map(|tiff| {
            let mut segment = vec![0xff, 0xe1];
            segment.extend(((tiff.len() + 8) as u16).to_be_bytes());
            segment.extend(b"Exif\0\0");
            segment.extend(tiff);
            segment
        });
        for (marker, start, end) in segments {
            let body = &bytes[start + 4..end];
            // The orientation goes right after the JFIF header (or first).
            if !(marker == 0xe0 && body.starts_with(b"JFIF\0")) {
                if let Some(segment) = orientation_segment.take() {
                    out.extend(segment);
                }
            }
            let keep = match marker {
                0xe0 => body.starts_with(b"JFIF\0"),
                0xe2 => body.starts_with(b"ICC_PROFILE\0"),
                0xee => body.starts_with(b"Adobe"),
                0xe1 | 0xe3..=0xed | 0xef | 0xfe => false,
                _ => true,
            };
            if keep {
                out.extend_from_slice(&bytes[start..end]);
            }
        }
        if let Some(segment) = orientation_segment {
            out.extend(segment);
        }
        out.extend_from_slice(&bytes[at..]);
        out
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut out = bytes[..8].to_vec();
        let mut at = 8;
        while let (Some(len), Some(kind)) = (be32(bytes, at), bytes.get(at + 4..at + 8)) {
            let end = (at + 12).checked_add(len).filter(|e| *e <= bytes.len()).ok_or(Error::InvalidImage)?;
            if kind == b"IDAT" {
                if let Some(tiff) = minimal_exif.take() {
                    out.extend(png_chunk(b"eXIf", &tiff));
                }
            }
            if !matches!(kind, b"tEXt" | b"zTXt" | b"iTXt" | b"eXIf" | b"caBX" | b"tIME") {
                out.extend_from_slice(&bytes[at..end]);
            }
            at = end;
        }
        out.extend_from_slice(&bytes[at.min(bytes.len())..]);
        out
    } else if bytes.len() >= 16 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        let mut out = b"RIFF\0\0\0\0WEBP".to_vec();
        let mut at = 12;
        let mut vp8x_at = None;
        while at + 8 <= bytes.len() {
            let len = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]]) as usize;
            let end = (at + 8).checked_add(len).filter(|e| *e <= bytes.len()).ok_or(Error::InvalidImage)?;
            let kind = &bytes[at..at + 4];
            if kind == b"VP8X" {
                if len < 10 {
                    return Err(Error::InvalidImage);
                }
                vp8x_at = Some(out.len());
            }
            if !matches!(kind, b"EXIF" | b"XMP " | b"C2PA") {
                out.extend_from_slice(&bytes[at..(end + (len & 1)).min(bytes.len())]);
            }
            at = end + (len & 1);
        }
        if let Some(v) = vp8x_at {
            out[v + 8] &= !(0x08 | 0x04);
            if let Some(tiff) = &minimal_exif {
                out[v + 8] |= 0x08;
                out.extend(b"EXIF");
                out.extend((tiff.len() as u32).to_le_bytes());
                out.extend(tiff);
                if tiff.len() % 2 == 1 {
                    out.push(0);
                }
            }
        }
        let size = (out.len() - 8) as u32;
        out[4..8].copy_from_slice(&size.to_le_bytes());
        out
    } else {
        return Err(Error::UnsupportedFormat);
    };
    let before = provenance(bytes);
    let after = provenance(&out);
    let had = |p: &super::Provenance| {
        p.verdict != Verdict::Unknown || p.signature != SignatureStatus::None || !p.generator.is_empty() || !p.prompt.is_empty()
    };
    Ok(MetadataRemoval {
        removed: out != bytes,
        provenance_removed: had(&before) && !had(&after),
        ai_label_removed: before.verdict.is_ai() && !after.verdict.is_ai(),
        bytes: out,
    })
}
