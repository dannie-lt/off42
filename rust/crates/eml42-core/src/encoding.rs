//! Transfer and header encodings: base64, quoted-printable, RFC 2047 encoded words, RFC 2231 parameters,
//! charsets (via `encoding_rs`) and IMAP modified UTF-7 mailbox names.

use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, STANDARD};
use base64::engine::DecodePaddingMode;
use base64::Engine;

const LENIENT: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

/// Base64 without line breaks.
pub fn base64_encode(data: &[u8]) -> String {
    STANDARD.encode(data)
}

/// Base64 in lines of 76 characters separated by CRLF (MIME bodies), without a final line break.
pub fn base64_encode_lines(data: &[u8]) -> String {
    let s = STANDARD.encode(data);
    let mut out = String::with_capacity(s.len() + s.len() / 38 + 2);
    for (i, chunk) in s.as_bytes().chunks(76).enumerate() {
        if i > 0 {
            out.push_str("\r\n");
        }
        out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
    }
    out
}

/// Lenient base64: whitespace and stray characters are skipped, padding is optional, a dangling last
/// character is dropped.
pub fn base64_decode(data: &[u8]) -> Vec<u8> {
    let mut clean: Vec<u8> =
        data.iter().copied().filter(|c| c.is_ascii_alphanumeric() || *c == b'+' || *c == b'/').collect();
    // Stop at the first '=' run: anything after padding is garbage.
    if let Some(eq) = data.iter().position(|&c| c == b'=') {
        let before = data[..eq].iter().filter(|c| c.is_ascii_alphanumeric() || **c == b'+' || **c == b'/').count();
        clean.truncate(before);
    }
    if clean.len() % 4 == 1 {
        clean.pop();
    }
    LENIENT.decode(&clean).unwrap_or_default()
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Quoted-printable body decoding (RFC 2045 6.7): `=XX` escapes, soft line breaks, trailing spaces kept.
pub fn qp_decode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        let c = data[i];
        if c == b'=' {
            // Soft break: "=" followed by optional whitespace and a line end.
            let mut j = i + 1;
            while j < data.len() && (data[j] == b' ' || data[j] == b'\t') {
                j += 1;
            }
            if j < data.len() && data[j] == b'\n' {
                i = j + 1;
                continue;
            }
            if j + 1 < data.len() && data[j] == b'\r' && data[j + 1] == b'\n' {
                i = j + 2;
                continue;
            }
            if j == data.len() {
                break;
            }
            if i + 2 < data.len() {
                if let (Some(h), Some(l)) = (hex_val(data[i + 1]), hex_val(data[i + 2])) {
                    out.push(h << 4 | l);
                    i += 3;
                    continue;
                }
            }
            out.push(b'=');
            i += 1;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// Quoted-printable body encoding of `text` with CRLF line ends and encoded lines of at most 76 characters.
pub fn qp_encode(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n");
    let mut out = String::with_capacity(normalized.len() + normalized.len() / 8);
    let lines: Vec<&str> = normalized.split('\n').collect();
    for (li, line) in lines.iter().enumerate() {
        let bytes = line.as_bytes();
        let mut col = 0usize;
        for (bi, &b) in bytes.iter().enumerate() {
            let last = bi + 1 == bytes.len();
            let literal = ((b == b' ' || b == b'\t') && !last)
                || ((33..=126).contains(&b) && b != b'=' && !(col == 0 && b == b'.'));
            let token = if literal { (b as char).to_string() } else { format!("={b:02X}") };
            // Leave room for the soft break "=".
            if col + token.len() > 75 {
                out.push_str("=\r\n");
                col = 0;
            }
            out.push_str(&token);
            col += token.len();
        }
        if li + 1 < lines.len() {
            out.push_str("\r\n");
        }
    }
    out
}

/// Text of `bytes` in `charset` (any WHATWG label: utf-8, koi8-r, windows-1251, iso-8859-x, gb2312, shift_jis …).
/// Unknown charsets and US-ASCII fall back to UTF-8, then to Windows-1252 if the bytes are not UTF-8.
pub fn decode_charset(bytes: &[u8], charset: &str) -> String {
    let label = charset.trim().trim_matches('"').trim();
    let label = label.split('*').next().unwrap_or("");
    let lower = label.to_ascii_lowercase();
    if lower.is_empty() || lower == "utf-8" || lower == "utf8" || lower == "us-ascii" || lower == "ascii" {
        return decode_utf8_or_latin(bytes);
    }
    match encoding_rs::Encoding::for_label(label.as_bytes()) {
        Some(enc) => enc.decode_without_bom_handling(bytes).0.into_owned(),
        None => decode_utf8_or_latin(bytes),
    }
}

/// UTF-8 if the bytes are valid UTF-8, otherwise Windows-1252 (the de-facto "Latin-1" of mail).
pub fn decode_utf8_or_latin(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes).0.into_owned(),
    }
}

enum Segment {
    Text(String),
    Encoded { charset: String, bytes: Vec<u8> },
}

/// Decodes RFC 2047 encoded words (`=?charset?B|Q?text?=`) in a header value. Whitespace between adjacent
/// encoded words is dropped and adjacent words in one charset are joined before decoding, so multi-byte
/// characters split across words survive.
pub fn decode_rfc2047(value: &str) -> String {
    if !value.contains("=?") {
        return value.to_string();
    }
    let mut segs: Vec<Segment> = Vec::new();
    let mut rest = value;
    while let Some(start) = rest.find("=?") {
        if let Some((charset, bytes, len)) = parse_encoded_word(&rest[start..]) {
            if start > 0 {
                segs.push(Segment::Text(rest[..start].to_string()));
            }
            segs.push(Segment::Encoded { charset, bytes });
            rest = &rest[start + len..];
        } else {
            segs.push(Segment::Text(rest[..start + 2].to_string()));
            rest = &rest[start + 2..];
        }
    }
    if !rest.is_empty() {
        segs.push(Segment::Text(rest.to_string()));
    }
    // Drop whitespace-only text between two encoded words, then join adjacent words of one charset.
    let mut merged: Vec<Segment> = Vec::new();
    for i in 0..segs.len() {
        match &segs[i] {
            Segment::Text(t) => {
                let gap = t.chars().all(char::is_whitespace)
                    && i > 0
                    && matches!(segs[i - 1], Segment::Encoded { .. })
                    && matches!(segs.get(i + 1), Some(Segment::Encoded { .. }));
                if !gap {
                    merged.push(Segment::Text(t.clone()));
                }
            }
            Segment::Encoded { charset, bytes } => {
                if let Some(Segment::Encoded { charset: c, bytes: b }) = merged.last_mut() {
                    if c.eq_ignore_ascii_case(charset) {
                        b.extend_from_slice(bytes);
                        continue;
                    }
                }
                merged.push(Segment::Encoded { charset: charset.clone(), bytes: bytes.clone() });
            }
        }
    }
    let mut out = String::new();
    for s in merged {
        match s {
            Segment::Text(t) => out.push_str(&t),
            Segment::Encoded { charset, bytes } => out.push_str(&decode_charset(&bytes, &charset)),
        }
    }
    out
}

/// Parses one encoded word at the start of `s`: (charset, decoded bytes, consumed length).
fn parse_encoded_word(s: &str) -> Option<(String, Vec<u8>, usize)> {
    let body = s.strip_prefix("=?")?;
    let q1 = body.find('?')?;
    let charset = &body[..q1];
    if charset.is_empty() || charset.contains(|c: char| c.is_whitespace()) {
        return None;
    }
    let after = &body[q1 + 1..];
    let mut chars = after.chars();
    let enc = chars.next()?.to_ascii_uppercase();
    if chars.next()? != '?' {
        return None;
    }
    let text_start = &after[2..];
    let end = text_start.find("?=")?;
    let text = &text_start[..end];
    if text.contains(['\r', '\n']) {
        return None;
    }
    let bytes = match enc {
        'B' => base64_decode(text.as_bytes()),
        'Q' => {
            let replaced: Vec<u8> = text.bytes().map(|b| if b == b'_' { b' ' } else { b }).collect();
            qp_decode(&replaced)
        }
        _ => return None,
    };
    let consumed = 2 + q1 + 1 + 2 + end + 2;
    Some((charset.split('*').next().unwrap_or(charset).to_string(), bytes, consumed))
}

/// True when `s` can stand in a header as is (printable ASCII, no encoded-word lookalike).
pub fn is_plain_header_text(s: &str) -> bool {
    s.bytes().all(|b| (32..127).contains(&b) || b == b'\t') && !s.contains("=?")
}

/// RFC 2047 B-encoding of `text` as UTF-8 encoded words of at most 75 characters, separated by single spaces
/// (header folding may break between them). Plain ASCII text is returned unchanged.
pub fn encode_rfc2047(text: &str) -> String {
    if is_plain_header_text(text) {
        return text.to_string();
    }
    encode_rfc2047_words(text).join(" ")
}

/// The encoded words of `text` (always encoded).
pub fn encode_rfc2047_words(text: &str) -> Vec<String> {
    // "=?UTF-8?B?" + "?=" = 12 characters; 39 bytes become 52 base64 characters (64 in all), so a word fits on
    // a folded line after the longest usual header name.
    let mut words = Vec::new();
    let mut chunk = String::new();
    for ch in text.chars() {
        if chunk.len() + ch.len_utf8() > 39 {
            words.push(format!("=?UTF-8?B?{}?=", base64_encode(chunk.as_bytes())));
            chunk.clear();
        }
        chunk.push(ch);
    }
    if !chunk.is_empty() || words.is_empty() {
        words.push(format!("=?UTF-8?B?{}?=", base64_encode(chunk.as_bytes())));
    }
    words
}

/// Parses `type/subtype; a=b; c="d"` into the lower-cased value and its parameters, applying RFC 2231
/// (`name*=charset'lang'%XX`, continuations `name*0*=…; name*1=…`) and decoding RFC 2047 words some mailers
/// put in quoted parameter values. Parameter names are lower-cased.
pub fn parse_header_params(value: &str) -> (String, Vec<(String, String)>) {
    let mut parts = split_params(value).into_iter();
    let main = parts.next().unwrap_or_default().trim().to_ascii_lowercase();
    let mut raw: Vec<(String, String, bool)> = Vec::new(); // name, value, was quoted
    for p in parts {
        let Some(eq) = p.find('=') else { continue };
        let name = p[..eq].trim().to_ascii_lowercase();
        let v = p[eq + 1..].trim();
        if name.is_empty() {
            continue;
        }
        let (val, quoted) = if v.starts_with('"') { (unquote(v), true) } else { (v.to_string(), false) };
        raw.push((name, val, quoted));
    }
    // RFC 2231 grouping.
    struct Ext {
        name: String,
        segs: Vec<(u32, String, bool)>,
    }
    let mut plain: Vec<(String, String)> = Vec::new();
    let mut exts: Vec<Ext> = Vec::new();
    for (name, val, quoted) in raw {
        if let Some(star) = name.find('*') {
            let base = name[..star].to_string();
            let tail = &name[star + 1..];
            let (idx, encoded) = if tail.is_empty() {
                (0, true)
            } else {
                let encoded = tail.ends_with('*');
                let num = tail.trim_end_matches('*');
                match num.parse::<u32>() {
                    Ok(n) => (n, encoded),
                    Err(_) => (0, encoded),
                }
            };
            match exts.iter_mut().find(|e| e.name == base) {
                Some(e) => e.segs.push((idx, val, encoded)),
                None => exts.push(Ext { name: base, segs: vec![(idx, val, encoded)] }),
            }
        } else {
            let decoded = if quoted || val.contains("=?") { decode_rfc2047(&val) } else { val };
            plain.push((name, decoded));
        }
    }
    for mut e in exts {
        e.segs.sort_by_key(|s| s.0);
        let mut charset = String::new();
        let mut bytes: Vec<u8> = Vec::new();
        for (i, (_, val, encoded)) in e.segs.iter().enumerate() {
            if *encoded {
                let mut v = val.as_str();
                if i == 0 {
                    // charset'language'value
                    let mut it = v.splitn(3, '\'');
                    if let (Some(cs), Some(_lang), Some(rest)) = (it.next(), it.next(), it.next()) {
                        charset = cs.to_string();
                        v = rest;
                    }
                }
                bytes.extend(percent_decode(v));
            } else {
                bytes.extend_from_slice(val.as_bytes());
            }
        }
        let value = decode_charset(&bytes, if charset.is_empty() { "utf-8" } else { &charset });
        // The extended form wins over a plain parameter of the same name.
        plain.retain(|(n, _)| n != &e.name);
        plain.push((e.name, value));
    }
    (main, plain)
}

/// The value of parameter `name` (lower-case) in a parsed parameter list.
pub fn param<'a>(params: &'a [(String, String)], name: &str) -> Option<&'a str> {
    params.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

fn split_params(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    let mut esc = false;
    for ch in value.chars() {
        if esc {
            cur.push(ch);
            esc = false;
            continue;
        }
        match ch {
            '\\' if in_q => {
                cur.push(ch);
                esc = true;
            }
            '"' => {
                in_q = !in_q;
                cur.push(ch);
            }
            ';' if !in_q => out.push(std::mem::take(&mut cur)),
            _ => cur.push(ch),
        }
    }
    out.push(cur);
    out
}

/// Removes surrounding quotes and backslash escapes.
pub fn unquote(s: &str) -> String {
    let s = s.trim();
    let inner = if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        &s[1..s.len() - 1]
    } else if let Some(stripped) = s.strip_prefix('"') {
        stripped
    } else {
        return s.to_string();
    };
    let mut out = String::with_capacity(inner.len());
    let mut esc = false;
    for ch in inner.chars() {
        if esc {
            out.push(ch);
            esc = false;
        } else if ch == '\\' {
            esc = true;
        } else {
            out.push(ch);
        }
    }
    out
}

fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex_val(b[i + 1]), hex_val(b[i + 2])) {
                out.push(h << 4 | l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// A MIME parameter `name="value"`, or RFC 2231 `name*=utf-8''…` (split into `name*0*=` continuations when long)
/// for non-ASCII values. Each returned piece is one `; `-separated parameter, ready for folding.
pub fn encode_param(name: &str, value: &str) -> Vec<String> {
    if value.bytes().all(|b| (32..127).contains(&b)) {
        let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
        return vec![format!("{name}=\"{escaped}\"")];
    }
    let mut pct = String::new();
    let mut pieces: Vec<String> = Vec::new();
    for ch in value.chars() {
        let mut buf = [0u8; 4];
        let mut enc = String::new();
        for &b in ch.encode_utf8(&mut buf).as_bytes() {
            if b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&b) {
                enc.push(b as char);
            } else {
                enc.push_str(&format!("%{b:02X}"));
            }
        }
        if pct.len() + enc.len() > 54 {
            pieces.push(std::mem::take(&mut pct));
        }
        pct.push_str(&enc);
    }
    if !pct.is_empty() {
        pieces.push(pct);
    }
    if pieces.len() == 1 {
        return vec![format!("{name}*=utf-8''{}", pieces[0])];
    }
    pieces
        .iter()
        .enumerate()
        .map(|(i, p)| if i == 0 { format!("{name}*0*=utf-8''{p}") } else { format!("{name}*{i}*={p}") })
        .collect()
}

const MB64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+,";

/// IMAP modified UTF-7 (RFC 3501 5.1.3) of a mailbox name.
pub fn utf7_imap_encode(name: &str) -> String {
    let mut out = String::new();
    let mut pending: Vec<u16> = Vec::new();
    let flush = |pending: &mut Vec<u16>, out: &mut String| {
        if pending.is_empty() {
            return;
        }
        let mut bytes = Vec::with_capacity(pending.len() * 2);
        for u in pending.iter() {
            bytes.extend_from_slice(&u.to_be_bytes());
        }
        out.push('&');
        let mut bits: u32 = 0;
        let mut nbits = 0;
        for b in bytes {
            bits = (bits << 8) | b as u32;
            nbits += 8;
            while nbits >= 6 {
                nbits -= 6;
                out.push(MB64[((bits >> nbits) & 0x3f) as usize] as char);
            }
        }
        if nbits > 0 {
            out.push(MB64[((bits << (6 - nbits)) & 0x3f) as usize] as char);
        }
        out.push('-');
        pending.clear();
    };
    for ch in name.chars() {
        if (' '..='~').contains(&ch) {
            flush(&mut pending, &mut out);
            if ch == '&' {
                out.push_str("&-");
            } else {
                out.push(ch);
            }
        } else {
            let mut buf = [0u16; 2];
            pending.extend_from_slice(ch.encode_utf16(&mut buf));
        }
    }
    flush(&mut pending, &mut out);
    out
}

/// Decodes an IMAP modified UTF-7 mailbox name; malformed input is returned unchanged.
pub fn utf7_imap_decode(name: &str) -> String {
    let mut out = String::new();
    let mut rest = name;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let Some(dash) = after.find('-') else {
            return name.to_string();
        };
        let enc = &after[..dash];
        if enc.is_empty() {
            out.push('&');
        } else {
            let mut bits: u32 = 0;
            let mut nbits = 0;
            let mut bytes = Vec::new();
            for c in enc.bytes() {
                let Some(v) = MB64.iter().position(|&m| m == c) else {
                    return name.to_string();
                };
                bits = (bits << 6) | v as u32;
                nbits += 6;
                if nbits >= 8 {
                    nbits -= 8;
                    bytes.push((bits >> nbits) as u8);
                }
            }
            let units: Vec<u16> =
                bytes.chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            out.push_str(&String::from_utf16_lossy(&units));
        }
        rest = &after[dash + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_lenient() {
        assert_eq!(base64_decode(b"SGVs\r\nbG8="), b"Hello");
        assert_eq!(base64_decode(b"SGVsbG8"), b"Hello");
        assert_eq!(base64_decode(b"SGVsbG8=\r\ngarbage"), b"Hello");
        let long = vec![7u8; 200];
        let lines = base64_encode_lines(&long);
        assert!(lines.split("\r\n").all(|l| l.len() <= 76));
        assert_eq!(base64_decode(lines.as_bytes()), long);
    }

    #[test]
    fn quoted_printable() {
        assert_eq!(qp_decode(b"caf=C3=A9 =\r\nau lait=3D"), "café au lait=".as_bytes());
        assert_eq!(qp_decode(b"a=\nb"), b"ab");
        assert_eq!(qp_decode(b"50% =ZZ off"), b"50% =ZZ off");
        let text = "Привет, мир! ".repeat(20) + "\nline two = equals\n.dot";
        let enc = qp_encode(&text);
        assert!(enc.split("\r\n").all(|l| l.len() <= 76), "{enc}");
        assert!(enc.is_ascii());
        assert_eq!(String::from_utf8(qp_decode(enc.as_bytes())).unwrap(), text.replace('\n', "\r\n"));
        // Trailing whitespace is encoded so transports cannot strip it.
        assert!(qp_encode("end ").ends_with("=20"));
    }

    #[test]
    fn rfc2047_decode_variants() {
        assert_eq!(decode_rfc2047("=?UTF-8?B?0J/RgNC40LLQtdGC?="), "Привет");
        assert_eq!(decode_rfc2047("=?iso-8859-1?Q?caf=E9_cr=E8me?="), "café crème");
        assert_eq!(decode_rfc2047("=?koi8-r?B?8NLJ18XU?="), "Привет");
        assert_eq!(decode_rfc2047("=?windows-1251?Q?=CF=F0=E8=E2=E5=F2?= world"), "Привет world");
        // Adjacent words: the space between them goes, the bytes join (a split UTF-8 character).
        assert_eq!(decode_rfc2047("=?UTF-8?B?0J/R?= =?UTF-8?B?gNC4?="), "При");
        assert_eq!(decode_rfc2047("Re: =?UTF-8?Q?=C3=A9t=C3=A9?= report"), "Re: été report");
        assert_eq!(decode_rfc2047("=?UTF-8*en?Q?Hi?="), "Hi");
        assert_eq!(decode_rfc2047("not =? encoded"), "not =? encoded");
    }

    #[test]
    fn rfc2047_encode_roundtrip() {
        let s = "Отчёт за квартал — очень длинная тема письма, которая не помещается в одно слово";
        let enc = encode_rfc2047(s);
        assert!(enc.is_ascii());
        assert!(enc.split(' ').all(|w| w.len() <= 75));
        assert_eq!(decode_rfc2047(&enc), s);
        assert_eq!(encode_rfc2047("Plain subject"), "Plain subject");
    }

    #[test]
    fn params_rfc2231() {
        let (v, p) = parse_header_params("attachment; filename*=utf-8''%D0%BE%D1%82%D1%87%D1%91%D1%82.pdf");
        assert_eq!(v, "attachment");
        assert_eq!(param(&p, "filename"), Some("отчёт.pdf"));
        let (_, p) = parse_header_params(
            "attachment; filename*0*=utf-8''%D0%B4%D0%BB%D0%B8; filename*1=nny; filename*2*=%2Etxt",
        );
        assert_eq!(param(&p, "filename"), Some("длиnny.txt"));
        let (v, p) = parse_header_params("Multipart/Mixed; boundary=\"a; b\\\"c\"; charset=UTF-8");
        assert_eq!(v, "multipart/mixed");
        assert_eq!(param(&p, "boundary"), Some("a; b\"c"));
        assert_eq!(param(&p, "charset"), Some("UTF-8"));
        let (_, p) = parse_header_params("image/png; name=\"=?UTF-8?B?0YTQvtGC0L4ucG5n?=\"");
        assert_eq!(param(&p, "name"), Some("фото.png"));
        let (_, p) = parse_header_params("attachment; filename*=windows-1251'ru'%EF%F0%E8%EC%E5%F0.doc");
        assert_eq!(param(&p, "filename"), Some("пример.doc"));
    }

    #[test]
    fn param_encode_roundtrip() {
        let long = "очень длинное имя вложения для проверки продолжений RFC 2231.docx";
        let pieces = encode_param("filename", long);
        assert!(pieces.len() > 1);
        assert!(pieces.iter().all(|p| p.len() < 78));
        let header = format!("attachment; {}", pieces.join("; "));
        let (_, p) = parse_header_params(&header);
        assert_eq!(param(&p, "filename"), Some(long));
        assert_eq!(encode_param("filename", "a \"b\".txt"), vec!["filename=\"a \\\"b\\\".txt\"".to_string()]);
    }

    #[test]
    fn modified_utf7() {
        assert_eq!(utf7_imap_encode("Отправленные"), "&BB4EQgQ,BEAEMAQyBDsENQQ9BD0ESwQ1-");
        assert_eq!(utf7_imap_decode("&BB4EQgQ,BEAEMAQyBDsENQQ9BD0ESwQ1-"), "Отправленные");
        assert_eq!(utf7_imap_encode("Tom & Jerry"), "Tom &- Jerry");
        assert_eq!(utf7_imap_decode("Tom &- Jerry"), "Tom & Jerry");
        assert_eq!(utf7_imap_decode("~peter/mail/&U,BTFw-/&ZeVnLIqe-"), "~peter/mail/台北/日本語");
        assert_eq!(utf7_imap_encode("~peter/mail/台北/日本語"), "~peter/mail/&U,BTFw-/&ZeVnLIqe-");
        assert_eq!(utf7_imap_decode("[Gmail]/Sent Mail"), "[Gmail]/Sent Mail");
        let emoji = "Почта 📬";
        assert_eq!(utf7_imap_decode(&utf7_imap_encode(emoji)), emoji);
    }

    #[test]
    fn charsets() {
        assert_eq!(decode_charset(&[0xcf, 0xf0, 0xe8, 0xe2, 0xe5, 0xf2], "windows-1251"), "Привет");
        assert_eq!(decode_charset(&[0x63, 0x61, 0x66, 0xe9], "us-ascii"), "café");
        assert_eq!(decode_charset("ok".as_bytes(), "x-unknown"), "ok");
        assert_eq!(decode_charset(&[0x82, 0xa0], "shift_jis"), "あ");
    }
}
