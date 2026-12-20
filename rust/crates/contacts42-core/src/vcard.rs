//! vCard 3.0 (RFC 2426) and 4.0 (RFC 6350) reading and writing; reading also takes vCard 2.1
//! (quoted-printable values in any charset, bare parameter types), folded lines, grouped properties
//! (`item1.EMAIL`), `tel:` / `mailto:` URIs and several cards per file. Nothing here touches the network.

use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, STANDARD};
use base64::engine::DecodePaddingMode;
use base64::Engine;

use crate::model::{Contact, PostalAddress, VCardExtra, SOURCE_IMPORT};

/// The vCard version to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VCardVersion {
    /// vCard 3.0 (RFC 2426): read by Apple Contacts, Outlook, Google, Android.
    V3,
    /// vCard 4.0 (RFC 6350).
    V4,
}

impl VCardVersion {
    /// `"3.0"` or `"4.0"`.
    pub fn as_str(self) -> &'static str {
        match self {
            VCardVersion::V3 => "3.0",
            VCardVersion::V4 => "4.0",
        }
    }
}

const LENIENT_B64: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// Properties read into the model or meaningless outside their source: not kept as extras.
const DROPPED: &[&str] = &[
    "VERSION",
    "PRODID",
    "REV",
    "KIND",
    "X-ABLABEL",
    "X-ABUID",
    "CLIENTPIDMAP",
    "LABEL",
    "X-ABSHOWAS",
    "X-ABADR",
    "X-APPLE-SUBADMINISTRATIVEAREA",
    "X-APPLE-SUBLOCALITY",
];

// MARK: - Lines

/// Joins folded lines (a line break followed by a space or tab) and vCard 2.1 quoted-printable soft breaks.
pub(crate) fn unfold(input: &str) -> Vec<String> {
    let text = input.strip_prefix('\u{feff}').unwrap_or(input);
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<String> = Vec::new();
    for l in normalized.split('\n') {
        if (l.starts_with(' ') || l.starts_with('\t')) && !lines.is_empty() {
            let last = lines.last_mut().unwrap();
            last.push_str(&l[1..]);
        } else if let Some(last) = lines
            .last_mut()
            .filter(|last| last.to_uppercase().contains("QUOTED-PRINTABLE") && last.ends_with('='))
        {
            last.pop();
            last.push_str(l);
        } else {
            lines.push(l.to_string());
        }
    }
    lines.retain(|l| !l.is_empty());
    lines
}

/// Folds at 75 octets without splitting a UTF-8 sequence (RFC 6350 §3.2): continuation lines start with a space.
pub(crate) fn fold(line: &str) -> String {
    if line.len() <= 75 {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len() + line.len() / 70 * 3);
    let mut count = 0;
    let mut limit = 75;
    for ch in line.chars() {
        let n = ch.len_utf8();
        if count + n > limit {
            out.push_str("\r\n ");
            count = 0;
            limit = 74;
        }
        out.push(ch);
        count += n;
    }
    out
}

/// Escapes a text value: backslash, line breaks, comma and semicolon.
pub(crate) fn escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\\n")
        .replace(',', "\\,")
        .replace(';', "\\;")
}

/// Undoes `escape` (`\n`/`\N` → line break, `\x` → `x`).
pub(crate) fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(ch) = it.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match it.next() {
            Some('n') | Some('N') => out.push('\n'),
            Some(n) => out.push(n),
            None => out.push('\\'),
        }
    }
    out
}

/// Splits a structured value on unescaped `;`, then unescapes and trims each part.
pub(crate) fn split_structured(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut escaped = false;
    for ch in s.chars() {
        if escaped {
            cur.push('\\');
            cur.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            ';' => parts.push(unescape(&std::mem::take(&mut cur))),
            _ => cur.push(ch),
        }
    }
    if escaped {
        cur.push('\\');
    }
    parts.push(unescape(&cur));
    parts.into_iter().map(|p| p.trim().to_string()).collect()
}

/// Mac `splitName`: "Irina Sokolova" → ("Irina", "Sokolova"); one word is a given name.
pub fn split_name(name: &str) -> (String, String) {
    let words: Vec<&str> = name.split(' ').filter(|w| !w.is_empty()).collect();
    if words.len() <= 1 {
        return (name.trim().to_string(), String::new());
    }
    (
        words[..words.len() - 1].join(" "),
        words[words.len() - 1].to_string(),
    )
}

/// `YYYY-MM-DD` or `--MM-DD` from the date forms vCard and CSV exports use; empty when not a date.
pub fn normalize_birthday(raw: &str) -> String {
    let t = raw.trim();
    let date = t.split('T').next().unwrap_or("");
    let digits_only = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let valid = |m: &str, d: &str| -> bool {
        let (m, d) = (m.parse::<u32>().unwrap_or(0), d.parse::<u32>().unwrap_or(0));
        (1..=12).contains(&m) && (1..=31).contains(&d)
    };
    if let Some(rest) = date.strip_prefix("--") {
        let md: String = rest.chars().filter(|c| *c != '-').collect();
        if md.len() == 4 && digits_only(&md) && valid(&md[..2], &md[2..]) {
            return format!("--{}-{}", &md[..2], &md[2..]);
        }
        return String::new();
    }
    let compact: String = date.chars().filter(|c| *c != '-').collect();
    if compact.len() == 8 && digits_only(&compact) && valid(&compact[4..6], &compact[6..]) {
        return format!("{}-{}-{}", &compact[..4], &compact[4..6], &compact[6..]);
    }
    String::new()
}

/// One content line: `group.NAME;PARAM=a,b;BARE:value`.
struct ContentLine {
    name: String,
    /// Upper-case keys; values without quotes, repeated keys joined with `,`.
    params: Vec<(String, String)>,
    raw_params: String,
    value: String,
}

impl ContentLine {
    fn parse(line: &str) -> Option<ContentLine> {
        let mut in_quotes = false;
        let mut colon = None;
        for (i, ch) in line.char_indices() {
            if ch == '"' {
                in_quotes = !in_quotes;
            }
            if ch == ':' && !in_quotes {
                colon = Some(i);
                break;
            }
        }
        let colon = colon?;
        let head = &line[..colon];
        let value = line[colon + 1..].to_string();
        let mut parts = Vec::new();
        let mut cur = String::new();
        let mut q = false;
        for ch in head.chars() {
            if ch == '"' {
                q = !q;
            }
            if ch == ';' && !q {
                parts.push(std::mem::take(&mut cur));
            } else {
                cur.push(ch);
            }
        }
        parts.push(cur);
        let mut name = parts.first()?.trim().to_uppercase();
        if let Some(dot) = name.rfind('.') {
            name = name[dot + 1..].to_string();
        }
        if name.is_empty() {
            return None;
        }
        let raw_params = parts[1..]
            .iter()
            .filter(|p| !p.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(";");
        let mut params: Vec<(String, String)> = Vec::new();
        let mut add = |k: String, v: String| {
            if let Some(e) = params.iter_mut().find(|(pk, _)| *pk == k) {
                e.1.push(',');
                e.1.push_str(&v);
            } else {
                params.push((k, v));
            }
        };
        for p in parts[1..].iter().filter(|p| !p.is_empty()) {
            if let Some(eq) = p.find('=') {
                let k = p[..eq].trim().to_uppercase();
                let v = p[eq + 1..].trim().trim_matches('"').to_string();
                add(k, v);
            } else {
                let up = p.trim().to_uppercase();
                if up == "QUOTED-PRINTABLE" || up == "BASE64" || up == "B" {
                    add("ENCODING".into(), up);
                } else {
                    add("TYPE".into(), up);
                }
            }
        }
        Some(ContentLine {
            name,
            params,
            raw_params,
            value,
        })
    }

    fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    fn types(&self) -> Vec<String> {
        self.param("TYPE")
            .map(|t| {
                t.split(',')
                    .map(|s| s.trim().to_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn is_preferred(&self) -> bool {
        self.param("PREF").is_some() || self.types().iter().any(|t| t == "pref")
    }

    fn encoding(&self) -> String {
        self.param("ENCODING").unwrap_or("").to_uppercase()
    }

    /// The value with vCard 2.1 quoted-printable decoded in its charset (UTF-8 when none is given).
    fn decoded_value(&self) -> String {
        if self.encoding() != "QUOTED-PRINTABLE" {
            return self.value.clone();
        }
        let u = self.value.as_bytes();
        let mut bytes = Vec::with_capacity(u.len());
        let mut i = 0;
        while i < u.len() {
            if u[i] == b'=' && i + 2 < u.len() {
                if let Ok(b) =
                    u8::from_str_radix(std::str::from_utf8(&u[i + 1..i + 3]).unwrap_or("zz"), 16)
                {
                    bytes.push(b);
                    i += 3;
                    continue;
                }
            }
            bytes.push(u[i]);
            i += 1;
        }
        let charset = self.param("CHARSET").unwrap_or("UTF-8");
        let enc = encoding_rs::Encoding::for_label(charset.trim().as_bytes())
            .unwrap_or(encoding_rs::UTF_8);
        let (text, _, had_errors) = enc.decode(&bytes);
        if had_errors && enc != encoding_rs::UTF_8 {
            return String::from_utf8_lossy(&bytes).into_owned();
        }
        text.into_owned()
    }
}

fn mime_for(type_param: &str, bytes: &[u8]) -> String {
    let t = type_param.trim().to_lowercase();
    if t.contains('/') {
        return t;
    }
    match t.as_str() {
        "jpeg" | "jpg" => return "image/jpeg".into(),
        "png" => return "image/png".into(),
        "gif" => return "image/gif".into(),
        "heic" => return "image/heic".into(),
        "webp" => return "image/webp".into(),
        _ => {}
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg".into()
    } else if bytes.starts_with(b"\x89PNG") {
        "image/png".into()
    } else if bytes.starts_with(b"GIF8") {
        "image/gif".into()
    } else if bytes.len() > 12 && &bytes[8..12] == b"WEBP" {
        "image/webp".into()
    } else {
        "application/octet-stream".into()
    }
}

/// (mime, base64) of a PHOTO line, or `None` for a remote URI or bad data.
fn read_photo(p: &ContentLine) -> Option<(String, String)> {
    let v = p.value.trim();
    let (type_hint, data) = if v.len() > 5 && v[..5].eq_ignore_ascii_case("data:") {
        let comma = v.find(',')?;
        let meta = &v[5..comma];
        if !meta.to_lowercase().ends_with(";base64") {
            return None;
        }
        (meta[..meta.len() - 7].to_string(), &v[comma + 1..])
    } else {
        let enc = p.encoding();
        if enc != "B" && enc != "BASE64" {
            return None;
        }
        let t = p
            .param("TYPE")
            .or(p.param("MEDIATYPE"))
            .unwrap_or("")
            .split(',')
            .next()
            .unwrap_or("")
            .to_string();
        (t, v)
    };
    let clean: String = data.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = LENIENT_B64.decode(clean.as_bytes()).ok()?;
    if bytes.is_empty() {
        return None;
    }
    Some((mime_for(&type_hint, &bytes), STANDARD.encode(&bytes)))
}

// MARK: - Reading

/// Contacts in a vCard document (2.1, 3.0 or 4.0; one or many cards). Cards with no name, address or number
/// are skipped. A card without `UID` gets a new random id; `source` is `import`.
pub fn parse_vcard(input: &str) -> Vec<Contact> {
    let mut out = Vec::new();
    let mut cur: Option<Contact> = None;
    for line in unfold(input) {
        let Some(prop) = ContentLine::parse(&line) else {
            continue;
        };
        match prop.name.as_str() {
            "BEGIN" if prop.value.trim().eq_ignore_ascii_case("VCARD") => {
                cur = Some(Contact {
                    id: crate::new_contact_id(),
                    source: SOURCE_IMPORT.into(),
                    ..Default::default()
                });
            }
            "END" if prop.value.trim().eq_ignore_ascii_case("VCARD") => {
                if let Some(mut c) = cur.take() {
                    if c.name.is_empty() {
                        c.name = c.name_from_parts();
                    }
                    if c.name.is_empty() {
                        c.name = if c.company.is_empty() {
                            c.email.clone()
                        } else {
                            c.company.clone()
                        };
                    }
                    if !c.name.is_empty() || !c.email.is_empty() || !c.phone.is_empty() {
                        out.push(c);
                    }
                }
            }
            _ => {
                let Some(c) = cur.as_mut() else { continue };
                apply_property(c, &prop);
            }
        }
    }
    out
}

fn strip_scheme<'a>(v: &'a str, scheme: &str) -> &'a str {
    if v.len() >= scheme.len() && v[..scheme.len()].eq_ignore_ascii_case(scheme) {
        &v[scheme.len()..]
    } else {
        v
    }
}

fn apply_property(c: &mut Contact, prop: &ContentLine) {
    let value = prop.decoded_value();
    match prop.name.as_str() {
        "FN" => c.name = unescape(&value).trim().to_string(),
        "N" => {
            let parts = split_structured(&value);
            let at = |i: usize| parts.get(i).cloned().unwrap_or_default();
            c.family_name = at(0);
            c.given_name = at(1);
            c.middle_name = at(2);
        }
        "ORG" => {
            c.company = split_structured(&value)
                .into_iter()
                .next()
                .unwrap_or_default()
        }
        "EMAIL" => {
            let v = strip_scheme(unescape(&value).trim(), "mailto:")
                .trim()
                .to_string();
            let mut all = c.all_emails();
            if prop.is_preferred() {
                all.insert(0, v);
            } else {
                all.push(v);
            }
            c.set_all_emails(all);
        }
        "TEL" => {
            let v = strip_scheme(unescape(&value).trim(), "tel:")
                .trim()
                .to_string();
            let mut all = c.all_phones();
            if prop.is_preferred() {
                all.insert(0, v);
            } else {
                all.push(v);
            }
            c.set_all_phones(all);
        }
        "ADR" => {
            let p = split_structured(&value);
            let at = |i: usize| p.get(i).cloned().unwrap_or_default();
            let kind = prop
                .types()
                .into_iter()
                .find(|t| t != "pref" && t != "internet")
                .unwrap_or_default();
            let a = PostalAddress {
                kind,
                po_box: at(0),
                extended: at(1),
                street: at(2),
                locality: at(3),
                region: at(4),
                postal_code: at(5),
                country: at(6),
            };
            if !a.is_empty() {
                c.addresses.push(a);
            }
        }
        "BDAY" => {
            let v = unescape(&value);
            let mut b = normalize_birthday(&v);
            // Apple writes year-less birthdays with a placeholder year.
            if prop.param("X-APPLE-OMIT-YEAR").is_some() && b.len() == 10 {
                b = format!("--{}", &b[5..]);
            }
            if !b.is_empty() {
                c.birthday = b;
            }
        }
        "NOTE" => c.note = unescape(&value),
        "UID" => {
            let v = unescape(&value).trim().to_string();
            if !v.is_empty() {
                c.id = v;
            }
        }
        "PHOTO" => match read_photo(prop) {
            Some((mime, b64)) => {
                c.photo_mime = mime;
                c.photo_base64 = b64;
            }
            None => keep_extra(c, prop, &value),
        },
        "X-OFF42-COM42" => c.com42_slug = unescape(&value).trim().to_string(),
        "X-DNCC-ID" | "X-OFF42-DNCC-ID" => c.dncc_id = unescape(&value).trim().to_string(),
        name if DROPPED.contains(&name) => {}
        _ => keep_extra(c, prop, &value),
    }
}

fn keep_extra(c: &mut Contact, prop: &ContentLine, value: &str) {
    let qp = prop.encoding() == "QUOTED-PRINTABLE";
    let params = if qp {
        prop.raw_params
            .split(';')
            .filter(|p| {
                let u = p.to_uppercase();
                !u.starts_with("ENCODING") && !u.starts_with("CHARSET") && u != "QUOTED-PRINTABLE"
            })
            .collect::<Vec<_>>()
            .join(";")
    } else {
        prop.raw_params.clone()
    };
    let x = VCardExtra {
        name: prop.name.clone(),
        params,
        value: value.to_string(),
    };
    if !c.vcard_extras.contains(&x) {
        c.vcard_extras.push(x);
    }
}

// MARK: - Writing

/// A vCard document with one card per contact, lines folded at 75 octets and ended with CRLF.
/// `UID` is the contact id (a new random one when the id is empty).
pub fn export_vcard(contacts: &[Contact], version: VCardVersion) -> String {
    let mut out = String::new();
    for c in contacts {
        let mut lines: Vec<String> = vec![
            "BEGIN:VCARD".into(),
            format!("VERSION:{}", version.as_str()),
        ];
        if version == VCardVersion::V4 {
            lines.push("KIND:individual".into());
        }
        let (given, middle, family) = if !c.given_name.is_empty() || !c.family_name.is_empty() {
            (
                c.given_name.clone(),
                c.middle_name.clone(),
                c.family_name.clone(),
            )
        } else {
            let (g, f) = split_name(&c.name);
            (g, String::new(), f)
        };
        lines.push(format!(
            "N:{};{};{};;",
            escape(&family),
            escape(&given),
            escape(&middle)
        ));
        let fname = if !c.name.is_empty() {
            c.name.clone()
        } else if !c.email.is_empty() {
            c.email.clone()
        } else {
            c.display_name()
        };
        lines.push(format!("FN:{}", escape(&fname)));
        if !c.company.is_empty() {
            lines.push(format!("ORG:{}", escape(&c.company)));
        }
        for (i, e) in c.all_emails().iter().enumerate() {
            lines.push(match (version, i) {
                (VCardVersion::V3, 0) => format!("EMAIL;TYPE=INTERNET,PREF:{}", escape(e)),
                (VCardVersion::V3, _) => format!("EMAIL;TYPE=INTERNET:{}", escape(e)),
                (VCardVersion::V4, 0) => format!("EMAIL;PREF=1:{}", escape(e)),
                (VCardVersion::V4, _) => format!("EMAIL:{}", escape(e)),
            });
        }
        for (i, p) in c.all_phones().iter().enumerate() {
            lines.push(match (version, i) {
                (VCardVersion::V3, 0) => format!("TEL;TYPE=CELL,PREF:{}", escape(p)),
                (VCardVersion::V3, _) => format!("TEL;TYPE=VOICE:{}", escape(p)),
                (VCardVersion::V4, 0) => format!("TEL;VALUE=text;TYPE=cell;PREF=1:{}", escape(p)),
                (VCardVersion::V4, _) => format!("TEL;VALUE=text;TYPE=voice:{}", escape(p)),
            });
        }
        for a in c.addresses.iter().filter(|a| !a.is_empty()) {
            let kind = if a.kind.is_empty() {
                String::new()
            } else {
                match version {
                    VCardVersion::V3 => format!(";TYPE={}", a.kind.to_uppercase()),
                    VCardVersion::V4 => format!(";TYPE={}", a.kind.to_lowercase()),
                }
            };
            let parts = [
                &a.po_box,
                &a.extended,
                &a.street,
                &a.locality,
                &a.region,
                &a.postal_code,
                &a.country,
            ]
            .iter()
            .map(|s| escape(s))
            .collect::<Vec<_>>()
            .join(";");
            lines.push(format!("ADR{kind}:{parts}"));
        }
        let bday = normalize_birthday(&c.birthday);
        if !bday.is_empty() {
            lines.push(match version {
                VCardVersion::V3 => format!("BDAY:{bday}"),
                VCardVersion::V4 => format!(
                    "BDAY:{}",
                    match bday.strip_prefix("--") {
                        Some(md) => format!("--{}", md.replace('-', "")),
                        None => bday.replace('-', ""),
                    }
                ),
            });
        }
        if !c.note.is_empty() {
            lines.push(format!("NOTE:{}", escape(&c.note)));
        }
        if !c.photo_base64.is_empty() {
            let mime = if c.photo_mime.is_empty() {
                "image/jpeg"
            } else {
                c.photo_mime.as_str()
            };
            lines.push(match version {
                VCardVersion::V3 => {
                    let t = mime.rsplit('/').next().unwrap_or("jpeg").to_uppercase();
                    format!("PHOTO;ENCODING=b;TYPE={t}:{}", c.photo_base64)
                }
                VCardVersion::V4 => format!("PHOTO:data:{mime};base64,{}", c.photo_base64),
            });
        }
        if !c.com42_slug.is_empty() {
            lines.push(format!("X-OFF42-COM42:{}", escape(&c.com42_slug)));
        }
        if !c.dncc_id.is_empty() {
            lines.push(format!("X-DNCC-ID:{}", escape(&c.dncc_id)));
        }
        for x in &c.vcard_extras {
            if x.name.is_empty() {
                continue;
            }
            let params = if x.params.is_empty() {
                String::new()
            } else {
                format!(";{}", x.params)
            };
            lines.push(format!(
                "{}{params}:{}",
                x.name,
                x.value.replace("\r\n", "\\n").replace('\n', "\\n")
            ));
        }
        let uid = if c.id.trim().is_empty() {
            crate::new_contact_id()
        } else {
            c.id.clone()
        };
        lines.push(format!("UID:{}", escape(&uid)));
        lines.push("END:VCARD".into());
        for l in lines {
            out.push_str(&fold(&l));
            out.push_str("\r\n");
        }
    }
    out
}
