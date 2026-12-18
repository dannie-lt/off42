//! Pictures of Markdown and HTML documents printed to PDF: `data:` pictures and pictures the host supplies by
//! relative path are drawn; remote pictures (and any the host does not supply) become links with their alternative
//! text. Nothing is fetched from the network.
use super::{state_pdf, PdfOptions};
use crate::rich::{Error, Format, RichDocument};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use std::collections::HashMap;

/// A Markdown or HTML document as a paginated PDF with its pictures: `resources` maps the relative paths the document
/// uses (`images/a.png`, `./a.gif`) to the files' bytes. PNG, JPEG and GIF pictures are drawn; remote URLs and
/// missing files are printed as links. Other formats print as [`super::document_pdf`] does.
pub fn document_pdf_with_resources(bytes: &[u8], format: Format, options: &PdfOptions, resources: &HashMap<String, Vec<u8>>) -> Result<Vec<u8>, Error> {
    let html = match format {
        Format::Markdown => markdown_html(bytes)?,
        Format::Html => std::str::from_utf8(bytes).map_err(|e| Error::Invalid(e.to_string()))?.to_owned(),
        _ => return super::document_pdf(bytes, format, options),
    };
    let html = rewrite_pictures(&html, resources, format == Format::Markdown);
    let resolve = |src: &str| -> Result<Vec<u8>, Error> { lookup(resources, src).map(png_or_jpeg).ok_or_else(|| Error::Invalid(format!("missing picture {src}"))) };
    let document = RichDocument::decode_with_resources(html.as_bytes(), Format::Html, &resolve)?;
    state_pdf(document.state(), options)
}

fn markdown_html(bytes: &[u8]) -> Result<String, Error> {
    use pulldown_cmark::{html, Options, Parser};
    let input = std::str::from_utf8(bytes).map_err(|e| Error::Invalid(e.to_string()))?;
    let parser = Parser::new_ext(input, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH);
    let mut body = String::new();
    html::push_html(&mut body, parser);
    Ok(format!("<!doctype html><html><body>{body}</body></html>"))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn decode_entities(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The bytes of a relative path among the resources (with or without "./", percent-encoding, query or fragment).
fn lookup<'a>(resources: &'a HashMap<String, Vec<u8>>, src: &str) -> Option<&'a Vec<u8>> {
    let plain = src.split(['?', '#']).next().unwrap_or(src);
    let mut candidates = vec![src.to_owned(), plain.to_owned(), percent_decode(plain)];
    for c in candidates.clone() {
        candidates.push(c.trim_start_matches("./").to_owned());
        candidates.push(c.trim_start_matches('/').to_owned());
    }
    candidates.iter().find_map(|c| resources.get(c))
}

fn remote(src: &str) -> bool {
    let lower = src.to_ascii_lowercase();
    lower.starts_with("//") || lower.split_once(':').is_some_and(|(scheme, _)| !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) && scheme != "data" && scheme.len() > 1)
}

fn is_png_or_jpeg(data: &[u8]) -> bool {
    data.starts_with(b"\x89PNG\r\n\x1a\n") || data.starts_with(&[0xff, 0xd8, 0xff])
}

/// PNG and JPEG unchanged; GIF (its first frame) and other decodable pictures as PNG.
fn png_or_jpeg(data: &Vec<u8>) -> Vec<u8> {
    if is_png_or_jpeg(data) {
        return data.clone();
    }
    to_png(data).unwrap_or_else(|| data.clone())
}

fn to_png(data: &[u8]) -> Option<Vec<u8>> {
    let decoded = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok()?.decode().ok()?;
    let mut out = Vec::new();
    decoded.to_rgba8().write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).ok()?;
    Some(out)
}

/// The attributes of a tag's text (`<img src="a" alt=b>`), names lower-cased and values unescaped.
fn attributes(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let chars: Vec<char> = tag.chars().collect();
    let mut i = tag.find(|c: char| c.is_whitespace()).map_or(chars.len(), |b| tag[..b].chars().count());
    while i < chars.len() {
        while i < chars.len() && (chars[i].is_whitespace() || chars[i] == '/') {
            i += 1;
        }
        let start = i;
        while i < chars.len() && !chars[i].is_whitespace() && !matches!(chars[i], '=' | '>' | '/') {
            i += 1;
        }
        if start == i {
            i += 1;
            continue;
        }
        let name: String = chars[start..i].iter().collect::<String>().to_ascii_lowercase();
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < chars.len() && chars[i] == '=' {
            i += 1;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
                let q = chars[i];
                i += 1;
                while i < chars.len() && chars[i] != q {
                    value.push(chars[i]);
                    i += 1;
                }
                i += 1;
            } else {
                while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '>' {
                    value.push(chars[i]);
                    i += 1;
                }
            }
        }
        out.push((name, decode_entities(&value)));
    }
    out
}

/// End of the tag that starts at `start` (after its '>'), quotes respected.
fn tag_end(html: &str, start: usize) -> usize {
    let mut quote = None;
    for (k, c) in html[start..].char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return start + k + 1,
            _ => {}
        }
    }
    html.len()
}

/// The `<img>` tags of an HTML text with the pictures they can show: data and supplied pictures as PNG or JPEG,
/// others as links. Pictures inside a paragraph with text are moved between paragraphs of their own (`split`).
fn rewrite_pictures(html: &str, resources: &HashMap<String, Vec<u8>>, split: bool) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    let mut in_paragraph = false;
    while let Some(found) = lower[at..].find('<') {
        let start = at + found;
        out.push_str(&html[at..start]);
        let end = tag_end(html, start);
        let tag = &html[start..end];
        let name: String = lower[start + 1..end].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '/').collect();
        match name.as_str() {
            "p" => in_paragraph = true,
            "/p" => in_paragraph = false,
            _ => {}
        }
        if name != "img" {
            out.push_str(tag);
            at = end;
            continue;
        }
        at = end;
        let attrs = attributes(tag);
        let get = |n: &str| attrs.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
        let src = get("src").unwrap_or_default();
        let alt = get("alt").unwrap_or_default();
        let shown: Option<String> = if let Some(rest) = src.strip_prefix("data:") {
            match rest.split_once(',') {
                Some((head, payload)) if head.ends_with(";base64") => STANDARD
                    .decode(payload.trim())
                    .ok()
                    .and_then(|data| if is_png_or_jpeg(&data) { Some(data) } else { to_png(&data) })
                    .map(|data| {
                        let mime = if data.starts_with(b"\x89PNG") { "image/png" } else { "image/jpeg" };
                        format!("data:{mime};base64,{}", STANDARD.encode(data))
                    }),
                _ => None,
            }
        } else if remote(&src) || src.contains(',') {
            None
        } else {
            lookup(resources, &src).filter(|d| is_png_or_jpeg(d) || to_png(d).is_some()).map(|_| src.clone())
        };
        let replacement = match shown {
            Some(src) => {
                let mut tag = format!("<img src=\"{}\" alt=\"{}\"", escape(&src), escape(&alt));
                for name in ["width", "height", "style"] {
                    if let Some(v) = get(name) {
                        tag.push_str(&format!(" {name}=\"{}\"", escape(&v)));
                    }
                }
                tag.push('>');
                if split && in_paragraph {
                    format!("</p>{tag}<p>")
                } else {
                    tag
                }
            }
            None if src.starts_with("data:") || src.is_empty() => escape(&alt),
            None => {
                let text = if alt.trim().is_empty() { src.clone() } else { alt.clone() };
                let link = format!("<a href=\"{}\">{}</a>", escape(&src), escape(&text));
                if in_paragraph {
                    link
                } else {
                    format!("<p>{link}</p>")
                }
            }
        };
        out.push_str(&replacement);
    }
    out.push_str(&html[at..]);
    if split {
        // Paragraphs emptied by moving their pictures out.
        let mut cleaned = out.replace("<p></p>", "");
        while let Some(i) = cleaned.find("<p>") {
            let rest = &cleaned[i + 3..];
            let blank = rest.len() - rest.trim_start().len();
            if rest[blank..].starts_with("</p>") {
                cleaned.replace_range(i..i + 3 + blank + 4, "");
            } else {
                break;
            }
        }
        cleaned = cleaned.replace("<p>\n</p>", "").replace("<p> </p>", "");
        return cleaned;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_become_links_unless_they_can_be_drawn() {
        let resources = HashMap::from([("img/a.png".to_owned(), b"\x89PNG\r\n\x1a\nrest".to_vec())]);
        let html = "<p>See <img src=\"./img/a.png\" alt=\"A\" title=\"t\"> and <img src=\"https://example.com/b.png\" alt=\"B\"></p>";
        let out = rewrite_pictures(html, &resources, true);
        assert!(out.contains("</p><img src=\"./img/a.png\" alt=\"A\"><p>"), "{out}");
        assert!(out.contains("<a href=\"https://example.com/b.png\">B</a>"), "{out}");
        assert!(!out.contains("title"));
        assert!(remote("http://x/y.png") && remote("//cdn/x.png") && !remote("a/b.png"));
        assert_eq!(percent_decode("a%20b.png"), "a b.png");
    }
}
