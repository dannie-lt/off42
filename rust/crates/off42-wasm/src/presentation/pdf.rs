//! A PDF of slide pictures: one page per JPEG, at the slide's size in points. The page renders each slide (the same
//! SVG it shows) to a canvas, so the PDF looks like the slides on screen; its text is not selectable.
use crate::Result;
use serde::Deserialize;
use std::fmt::Write;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    length: usize,
    width: u32,
    height: u32,
}

pub fn images_pdf(width: f64, height: f64, data: &[u8], pages: &str) -> Result<Vec<u8>> {
    let pages: Vec<Page> = serde_json::from_str(pages).map_err(|e| format!("Invalid pages: {e}"))?;
    if pages.is_empty() {
        return Err("The presentation has no visible slides".into());
    }
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0 && width <= 14_400.0 && height <= 14_400.0) {
        return Err("Unsupported PDF slide dimensions".into());
    }
    let total = pages.iter().try_fold(0usize, |acc, p| acc.checked_add(p.length));
    if total != Some(data.len()) {
        return Err("The page pictures do not match their lengths".into());
    }
    let mut out: Vec<u8> = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::new();
    let mut object = |out: &mut Vec<u8>, body: &[u8]| {
        offsets.push(out.len());
        let _ = writeln!(Text(out), "{} 0 obj", offsets.len());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    let count = pages.len();
    // 1 catalog, 2 page tree, then page, contents and image for each slide.
    object(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
    let kids: String = (0..count).map(|i| format!("{} 0 R ", 3 + i * 3)).collect();
    object(&mut out, format!("<< /Type /Pages /Count {count} /Kids [{kids}] >>").as_bytes());
    let mut start = 0;
    for (i, page) in pages.iter().enumerate() {
        let bytes = &data[start..start + page.length];
        start += page.length;
        if !bytes.starts_with(&[0xFF, 0xD8]) || page.width == 0 || page.height == 0 {
            return Err(format!("Slide picture {} is not a JPEG", i + 1));
        }
        let base = 3 + i * 3;
        object(
            &mut out,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width:.3} {height:.3}] /Contents {} 0 R /Resources << /XObject << /S {} 0 R >> >> >>",
                base + 1,
                base + 2
            )
            .as_bytes(),
        );
        let content = format!("q {width:.3} 0 0 {height:.3} 0 0 cm /S Do Q");
        object(&mut out, format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).as_bytes());
        let mut image = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            page.width, page.height, bytes.len()
        )
        .into_bytes();
        image.extend_from_slice(bytes);
        image.extend_from_slice(b"\nendstream");
        object(&mut out, &image);
    }
    let xref = out.len();
    let mut tail = format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1);
    for offset in &offsets {
        let _ = writeln!(tail, "{offset:010} 00000 n ");
    }
    let _ = write!(tail, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1);
    out.extend_from_slice(tail.as_bytes());
    Ok(out)
}

struct Text<'a>(&'a mut Vec<u8>);
impl std::fmt::Write for Text<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}
