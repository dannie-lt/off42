//! A forgiving XML/XHTML tokenizer for Evernote exports (ENEX and its ENML content). It never fails: malformed
//! input yields text. No external entities or DTDs are read.

/// One token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    /// `<name a="v">`; `self_closing` for `<name/>` (no `End` follows).
    Start { name: String, attrs: Vec<(String, String)>, self_closing: bool },
    End { name: String },
    /// Text with entities decoded.
    Text(String),
    /// `<![CDATA[ … ]]>` content as written.
    CData(String),
}

impl Token {
    /// An attribute of a start tag.
    pub fn attr(&self, key: &str) -> Option<&str> {
        match self {
            Token::Start { attrs, .. } => attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str()),
            _ => None,
        }
    }
}

/// Named entities: XML's five and the HTML ones Evernote writes (the Mac replaces the same list).
const NAMED: [(&str, &str); 17] = [
    ("amp", "&"),
    ("lt", "<"),
    ("gt", ">"),
    ("quot", "\""),
    ("apos", "'"),
    ("nbsp", "\u{00A0}"),
    ("mdash", "—"),
    ("ndash", "–"),
    ("laquo", "«"),
    ("raquo", "»"),
    ("hellip", "…"),
    ("copy", "©"),
    ("rsquo", "’"),
    ("lsquo", "‘"),
    ("rdquo", "”"),
    ("ldquo", "“"),
    ("euro", "€"),
];

/// Decodes `&name;`, `&#N;` and `&#xN;` (unknown entities stay as written).
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let end = after.find(';').filter(|&e| e <= 10);
        let decoded = end.and_then(|e| {
            let name = &after[..e];
            if let Some(num) = name.strip_prefix('#') {
                let v = if let Some(h) = num.strip_prefix(['x', 'X']) {
                    u32::from_str_radix(h, 16).ok()
                } else {
                    num.parse::<u32>().ok()
                };
                v.and_then(char::from_u32).map(|c| c.to_string())
            } else {
                NAMED.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string())
            }
        });
        match (decoded, end) {
            (Some(d), Some(e)) => {
                out.push_str(&d);
                rest = &after[e + 1..];
            }
            _ => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < c.len() {
        while i < c.len() && c[i].is_whitespace() {
            i += 1;
        }
        let start = i;
        while i < c.len() && !c[i].is_whitespace() && c[i] != '=' {
            i += 1;
        }
        let key: String = c[start..i].iter().collect();
        if key.is_empty() {
            i += 1;
            continue;
        }
        while i < c.len() && c[i].is_whitespace() {
            i += 1;
        }
        if i < c.len() && c[i] == '=' {
            i += 1;
            while i < c.len() && c[i].is_whitespace() {
                i += 1;
            }
            let val: String = if i < c.len() && (c[i] == '"' || c[i] == '\'') {
                let q = c[i];
                i += 1;
                let vs = i;
                while i < c.len() && c[i] != q {
                    i += 1;
                }
                let v = c[vs..i].iter().collect();
                i += 1;
                v
            } else {
                let vs = i;
                while i < c.len() && !c[i].is_whitespace() {
                    i += 1;
                }
                c[vs..i].iter().collect()
            };
            out.push((key, decode_entities(&val)));
        } else {
            out.push((key, String::new()));
        }
    }
    out
}

/// Splits markup into tokens; comments, processing instructions and `<!DOCTYPE …>` are skipped.
pub fn tokenize(s: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut rest = s;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            out.push(Token::Text(decode_entities(rest)));
            break;
        };
        if lt > 0 {
            out.push(Token::Text(decode_entities(&rest[..lt])));
        }
        rest = &rest[lt..];
        if let Some(r) = rest.strip_prefix("<![CDATA[") {
            let end = r.find("]]>").unwrap_or(r.len());
            out.push(Token::CData(r[..end].to_string()));
            rest = r.get(end + 3..).unwrap_or("");
            continue;
        }
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = r.find("-->").map(|e| &r[e + 3..]).unwrap_or("");
            continue;
        }
        if rest.starts_with("<?") {
            rest = rest.find("?>").map(|e| &rest[e + 2..]).unwrap_or("");
            continue;
        }
        if rest.starts_with("<!") {
            // DOCTYPE, possibly with an internal subset in brackets.
            let mut depth = 0;
            let mut end = rest.len();
            for (i, ch) in rest.char_indices() {
                match ch {
                    '[' => depth += 1,
                    ']' => depth -= 1,
                    '>' if depth <= 0 => {
                        end = i + 1;
                        break;
                    }
                    _ => {}
                }
            }
            rest = &rest[end..];
            continue;
        }
        // A tag: find the closing '>' outside quotes.
        let mut quote: Option<char> = None;
        let mut end = None;
        for (i, ch) in rest.char_indices().skip(1) {
            match (quote, ch) {
                (Some(q), c) if c == q => quote = None,
                (Some(_), _) => {}
                (None, '"') | (None, '\'') => quote = Some(ch),
                (None, '>') => {
                    end = Some(i);
                    break;
                }
                (None, '<') => break,
                _ => {}
            }
        }
        let Some(end) = end else {
            out.push(Token::Text("<".into()));
            rest = &rest[1..];
            continue;
        };
        let inner = &rest[1..end];
        rest = &rest[end + 1..];
        if let Some(name) = inner.strip_prefix('/') {
            out.push(Token::End { name: name.trim().to_ascii_lowercase() });
            continue;
        }
        let self_closing = inner.trim_end().ends_with('/');
        let inner = inner.trim_end().trim_end_matches('/');
        let (name, attrs) = match inner.find(char::is_whitespace) {
            Some(i) => (&inner[..i], parse_attrs(&inner[i..])),
            None => (inner, Vec::new()),
        };
        if name.is_empty() {
            out.push(Token::Text(format!("<{inner}>")));
            continue;
        }
        out.push(Token::Start { name: name.to_ascii_lowercase(), attrs, self_closing });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_and_entities() {
        let t = tokenize("<?xml version=\"1.0\"?><!DOCTYPE x SYSTEM \"y\"><a href='h?a=1&amp;b=2'>x &amp; &nbsp;&#x41;</a><br/><![CDATA[<b>raw</b>]]>");
        assert_eq!(t[0].attr("href"), Some("h?a=1&b=2"));
        assert_eq!(t[1], Token::Text("x & \u{a0}A".into()));
        assert_eq!(t[2], Token::End { name: "a".into() });
        assert!(matches!(&t[3], Token::Start { name, self_closing: true, .. } if name == "br"));
        assert_eq!(t[4], Token::CData("<b>raw</b>".into()));
        assert_eq!(decode_entities("a & b &unknown;"), "a & b &unknown;");
    }
}
