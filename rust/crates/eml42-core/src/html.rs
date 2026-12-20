//! HTML → plain text for messages without a text part (quoting, snippets, search, plain-text display).

/// Converts HTML to readable plain text: drops `<head>`, `<style>`, `<script>` and comments, turns block
/// elements and `<br>` into line breaks, list items into `• ` lines, decodes entities and collapses whitespace.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let lower = html.to_ascii_lowercase();
    let bytes = html.as_bytes();
    let mut i = 0;
    let mut pre = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if lower[i..].starts_with("<!--") {
                i = lower[i..].find("-->").map(|e| i + e + 3).unwrap_or(bytes.len());
                continue;
            }
            let starts_tag = bytes.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'/' || *c == b'!');
            let end = match find_tag_end(bytes, i).filter(|_| starts_tag) {
                Some(e) => e,
                None => {
                    out.push('<');
                    i += 1;
                    continue;
                }
            };
            let tag = &lower[i + 1..end];
            let closing = tag.starts_with('/');
            let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            i = end + 1;
            if !closing && matches!(name.as_str(), "style" | "script" | "head" | "title") {
                let close = format!("</{name}");
                i = lower[i..].find(&close).map(|e| i + e).unwrap_or(bytes.len());
                if let Some(gt) = lower[i..].find('>') {
                    i += gt + 1;
                }
                continue;
            }
            match name.as_str() {
                "br" => out.push('\n'),
                "p" | "div" | "tr" | "table" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "ul" | "ol"
                | "section" | "article" | "header" | "footer" | "hr" => {
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                    if !closing && name == "hr" {
                        out.push_str("———\n");
                    }
                }
                "li" if !closing => {
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str("• ");
                }
                "td" | "th" if closing => out.push('\t'),
                "pre" => {
                    if closing {
                        pre = pre.saturating_sub(1);
                    } else {
                        pre += 1;
                    }
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                }
                _ => {}
            }
            continue;
        }
        // Text run up to the next tag.
        let next = html[i..].find('<').map(|p| i + p).unwrap_or(bytes.len());
        let text = decode_entities(&html[i..next]);
        if pre > 0 {
            out.push_str(&text);
        } else {
            for ch in text.chars() {
                if ch.is_whitespace() && ch != '\u{a0}' {
                    if !out.ends_with([' ', '\n', '\t']) && !out.is_empty() {
                        out.push(' ');
                    }
                } else if ch == '\u{a0}' {
                    out.push(' ');
                } else {
                    out.push(ch);
                }
            }
        }
        i = next;
    }
    // Trim spaces at line ends and collapse runs of blank lines.
    let mut result = String::with_capacity(out.len());
    let mut blank = 0;
    for line in out.lines() {
        let l = line.trim_end();
        if l.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        result.push_str(l);
        result.push('\n');
    }
    result.trim().to_string()
}

fn find_tag_end(b: &[u8], start: usize) -> Option<usize> {
    let mut q: Option<u8> = None;
    for (k, &c) in b.iter().enumerate().skip(start + 1) {
        match q {
            Some(qc) if c == qc => q = None,
            Some(_) => {}
            None if c == b'"' || c == b'\'' => q = Some(c),
            None if c == b'>' => return Some(k),
            None if c == b'<' && k == start + 1 => return None,
            None => {}
        }
    }
    None
}

/// Decodes HTML character references (named common ones, decimal and hex).
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let semi = after.find(';').filter(|&p| p <= 10);
        if let Some(semi) = semi {
            let ent = &after[..semi];
            let ch = if let Some(num) = ent.strip_prefix('#') {
                let v = if let Some(h) = num.strip_prefix(['x', 'X']) {
                    u32::from_str_radix(h, 16).ok()
                } else {
                    num.parse::<u32>().ok()
                };
                v.and_then(char::from_u32).map(|c| c.to_string())
            } else {
                named_entity(ent).map(str::to_string)
            };
            if let Some(c) = ch {
                out.push_str(&c);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn named_entity(e: &str) -> Option<&'static str> {
    Some(match e {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{a0}",
        "laquo" => "«",
        "raquo" => "»",
        "mdash" => "—",
        "ndash" => "–",
        "hellip" => "…",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        "euro" => "€",
        "rsquo" => "’",
        "lsquo" => "‘",
        "rdquo" => "”",
        "ldquo" => "“",
        "bull" => "•",
        "middot" => "·",
        "shy" => "",
        "zwnj" => "",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_structure() {
        let html = "<html><head><title>T</title><style>p{color:red}</style></head><body>\
            <p>Hello&nbsp;<b>world</b> &amp; friends</p><!-- hidden --><div>Line<br>two</div>\
            <ul><li>One</li><li>Two</li></ul><script>alert(1)</script><p>&#1055;&#x440;&laquo;x&raquo;</p></body></html>";
        let t = html_to_text(html);
        assert_eq!(t, "Hello world & friends\nLine\ntwo\n• One\n• Two\nПр«x»");
    }

    #[test]
    fn keeps_pre_and_odd_input() {
        assert_eq!(html_to_text("<pre>a  b\n c</pre>"), "a  b\n c");
        assert_eq!(html_to_text("a < b and c > d"), "a < b and c > d");
        assert_eq!(html_to_text("<a href=\"x>y\">link</a>"), "link");
        assert_eq!(decode_entities("&unknown; &amp"), "&unknown; &amp");
    }
}
