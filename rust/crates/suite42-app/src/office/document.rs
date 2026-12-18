use super::json_string;
use super::Result;
use doc42_core::rich::RichDocument;
use serde_json::json;

pub use edit42::document_format;

/// Document formats the engine opens (`document_convert`, `document_html`, `document_preview`, `document_pdf`,
/// edit sessions), as format names. "doc" (Word 97–2003) is read only; "epub" is read (EPUB 3, and EPUB 2 with
/// an NCX) and written.
pub const DOCUMENT_OPEN_FORMATS: &[&str] = &["docx", "doc", "odt", "rtf", "epub", "md", "html", "txt", "doc42"];
/// Document formats the engine writes (`document_convert` targets, edit-session saves), plus "pdf" through
/// `document_pdf`. A Word 97 document is saved as "docx".
pub const DOCUMENT_SAVE_FORMATS: &[&str] = &["docx", "odt", "rtf", "epub", "md", "html", "txt", "doc42"];

/// Whether the engine can write `format` (false for "doc", which is opened read only, and for unknown names).
pub fn document_writable(format: &str) -> bool {
    let name = format.trim().trim_start_matches('.').to_ascii_lowercase();
    let name = match name.as_str() {
        "markdown" => "md",
        "htm" => "html",
        "text" => "txt",
        other => other,
    };
    DOCUMENT_SAVE_FORMATS.contains(&name)
}

/// Converts a document between doc42 formats. The core refuses conversions that would lose content the target
/// cannot carry (bookmarks, tables of contents, plain text from formatted documents, and the opaque Word or
/// OpenDocument package parts it keeps for same-format saves). With `drop_package_parts` the caller accepts
/// losing only those opaque package parts (unknown styles, settings, embedded extras); every other check stays.
pub fn document_convert(
    bytes: &[u8],
    from: &str,
    to: &str,
    drop_package_parts: bool,
) -> Result<Vec<u8>> {
    let document =
        RichDocument::decode(bytes, document_format(from)?).map_err(|e| e.to_string())?;
    edit42::encode_document(&document, document_format(to)?, drop_package_parts)
}

/// A document (docx, odt, rtf, doc42, md, html, txt) as a paginated PDF laid out as DOC42 prints it: the
/// document's page setup, headers and footers, styled text with the font embedded, lists, tables and pictures
/// (doc42-core `rich::pdf`). `title` goes into the PDF's metadata (empty for none).
pub fn document_pdf(bytes: &[u8], from: &str, title: &str) -> Result<Vec<u8>> {
    let options = doc42_core::rich::PdfOptions::titled(title).with_now_local();
    doc42_core::rich::document_pdf(bytes, document_format(from)?, &options).map_err(|e| e.to_string())
}

fn read(bytes: &[u8], from: &str) -> Result<RichDocument> {
    RichDocument::decode(bytes, document_format(from)?).map_err(|e| e.to_string())
}

fn preview(document: &RichDocument) -> Result<String> {
    let html = document.html_preview().map_err(|e| e.to_string())?;
    String::from_utf8(html).map_err(|e| e.to_string())
}

/// A read-only HTML rendering. Strict export rules still apply to document_convert.
pub fn document_html(bytes: &[u8], from: &str) -> Result<String> {
    preview(&read(bytes, from)?)
}

/// Compute both values from the same decoded document for mobile viewers.
pub fn document_preview(bytes: &[u8], from: &str) -> Result<(String, String)> {
    let document = read(bytes, from)?;
    open_document_preview(&document)
}

/// Render an existing edit session without decoding a just-written package.
pub fn open_document_preview(document: &RichDocument) -> Result<(String, String)> {
    Ok((preview(document)?, statistics(document)))
}

pub fn document_info(bytes: &[u8], from: &str) -> Result<String> {
    Ok(statistics(&read(bytes, from)?))
}

fn statistics(document: &RichDocument) -> String {
    let s = document.statistics();
    json_string(&json!({
        "words": s.words,
        "characters": s.characters,
        "charactersWithoutSpaces": s.characters_without_spaces,
        "paragraphs": s.paragraphs,
    }))
}

// MARK: - Print fonts and pictures (doc42-core rich::pdf)

/// PDF options as JSON: `{"title": "", "author": "", "fileName": "", "date": "2026-12-08", "time": "14:30",
/// "utcOffset": 180}`, every key optional. `date` and `time` are what DATE and TIME fields print; `utcOffset` is the
/// local zone in minutes east of UTC (the browser passes its local date, time and `-getTimezoneOffset()`, which
/// WebAssembly cannot read). With none of the three, native hosts use the device's local date, time and zone.
pub fn pdf_options(json: &str) -> Result<doc42_core::rich::PdfOptions> {
    let value: serde_json::Value = if json.trim().is_empty() { json!({}) } else { serde_json::from_str(json).map_err(|e| e.to_string())? };
    let text = |key: &str| value.get(key).and_then(|v| v.as_str()).map(str::to_owned).filter(|s| !s.is_empty());
    let mut options = doc42_core::rich::PdfOptions::titled(text("title").unwrap_or_default());
    if let Some(author) = text("author") {
        options = options.with_author(author);
    }
    if let Some(name) = text("fileName") {
        options = options.with_file_name(name);
    }
    if let Some(date) = text("date") {
        let parts: Vec<&str> = date.split('-').collect();
        match parts.as_slice() {
            [y, m, d] => {
                let (y, m, d) = (y.parse().map_err(|_| "bad date")?, m.parse().map_err(|_| "bad date")?, d.parse().map_err(|_| "bad date")?);
                options = options.with_date(y, m, d);
            }
            _ => return Err("date must be YYYY-MM-DD".into()),
        }
    }
    if let Some(time) = text("time") {
        let (h, m) = time.split_once(':').ok_or("time must be HH:MM")?;
        options = options.with_time(h.parse().map_err(|_| "bad time")?, m.parse().map_err(|_| "bad time")?);
    }
    match value.get("utcOffset") {
        Some(offset) => {
            let minutes = offset.as_i64().filter(|m| m.abs() <= 18 * 60).ok_or("utcOffset must be minutes east of UTC")?;
            options = options.with_utc_offset(minutes as i32);
        }
        None if options.date.is_none() && options.time.is_none() => options = options.with_now_local(),
        None => {}
    }
    Ok(options)
}

/// A document as a paginated PDF with options (see [`pdf_options`]) and, for Markdown and HTML, the pictures it uses
/// by relative path (`resources`: path → bytes). Remote pictures print as links; nothing is fetched.
pub fn document_pdf_with(bytes: &[u8], from: &str, options_json: &str, resources: &std::collections::HashMap<String, Vec<u8>>) -> Result<Vec<u8>> {
    let options = pdf_options(options_json)?;
    doc42_core::rich::pdf::document_pdf_with_resources(bytes, document_format(from)?, &options, resources).map_err(|e| e.to_string())
}

/// The fonts a document needs to print as written, as JSON:
/// `{"families": [{"name", "substitute", "substituteName", "bold", "italic", "available"}],
///   "scripts": [{"id", "name", "web", "available"}]}`. `substitute` is the library font id (fonts/suite manifest),
/// `web` the file in the web app's `fonts/scripts/` folder. Register the missing fonts with [`register_font`].
pub fn document_font_needs(bytes: &[u8], from: &str) -> Result<String> {
    // Pictures do not change which fonts print: Markdown and HTML pictures stand in as a blank pixel, so a picture
    // the caller has not supplied does not make the question fail.
    let format = document_format(from)?;
    let document = if matches!(format, doc42_core::rich::Format::Markdown | doc42_core::rich::Format::Html) {
        let blank = |_: &str| -> std::result::Result<Vec<u8>, doc42_core::rich::Error> {
            let mut out = Vec::new();
            image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 255, 255, 0]))
                .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
                .map_err(|e| doc42_core::rich::Error::Invalid(e.to_string()))?;
            Ok(out)
        };
        RichDocument::decode_with_resources(bytes, format, &blank).map_err(|e| e.to_string())?
    } else {
        read(bytes, from)?
    };
    serde_json::to_string(&doc42_core::rich::pdf::font_needs(document.state())).map_err(|e| e.to_string())
}

/// Adds a font (TrueType/OpenType bytes, or a collection) that PDF export and printing may use; returns its family
/// names. Fonts stay registered for the life of the process.
pub fn register_font(bytes: Vec<u8>) -> Result<Vec<String>> {
    doc42_core::rich::pdf::fonts::register_font(bytes)
}

/// Families of the fonts registered with [`register_font`].
pub fn registered_fonts() -> Vec<String> {
    doc42_core::rich::pdf::fonts::registered_families()
}

#[cfg(test)]
mod pdf_option_tests {
    use super::pdf_options;

    #[test]
    fn print_dates_are_local_unless_given() {
        let local = pdf_options("").unwrap();
        assert!(local.date.is_some() && local.time.is_some() && local.utc_offset_minutes.is_some(), "native hosts use the device clock");
        let zone = pdf_options(r#"{"utcOffset": 180}"#).unwrap();
        assert_eq!((zone.date, zone.utc_offset_minutes), (None, Some(180)));
        let given = pdf_options(r#"{"date": "2026-12-08", "time": "09:05"}"#).unwrap();
        assert_eq!((given.date, given.time, given.utc_offset_minutes), (Some((2026, 12, 8)), Some((9, 5)), None));
        assert!(pdf_options(r#"{"utcOffset": 5000}"#).is_err());
        assert!(pdf_options(r#"{"utcOffset": "+3"}"#).is_err());
    }
}

#[cfg(test)]
mod font_need_tests {
    #[test]
    fn markdown_pictures_do_not_stop_font_needs() {
        let md = "# Отчёт\n\n![Chart](images/chart.png)\n\nText with a picture.\n";
        let html = "<p>Hello world</p><p><img src=\"pic.png\" alt=\"x\"></p>";
        let needs: serde_json::Value = serde_json::from_str(&super::document_font_needs(md.as_bytes(), "md").unwrap()).unwrap();
        assert!(needs["families"].is_array());
        super::document_font_needs(html.as_bytes(), "html").unwrap();
    }
}
