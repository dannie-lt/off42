//! Composing messages: [`Draft`] → RFC 5322 bytes, and Reply / Reply All / Forward drafts.

use serde::{Deserialize, Serialize};

use crate::address::{header_address_list, Address};
use crate::date::format_rfc5322_date;
use crate::encoding::{base64_encode_lines, encode_param, encode_rfc2047, qp_encode};
use crate::model::{Attachment, Header, Message};
use crate::{fnv64, hex, random_bytes, MailError, Result};

/// A message being written. Addresses and text are plain; encoding happens in [`build_message`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Draft {
    pub from: Address,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    /// Envelope-only recipients: never written to the headers of the sent message.
    pub bcc: Vec<Address>,
    pub reply_to: Vec<Address>,
    pub subject: String,
    /// The plain-text body (always sent).
    pub text_body: String,
    /// Optional HTML alternative.
    pub html_body: Option<String>,
    /// Attachments; parts with `inline` and a `content_id` go next to the HTML (multipart/related).
    pub attachments: Vec<Attachment>,
    /// `In-Reply-To` id with angle brackets.
    pub in_reply_to: Option<String>,
    /// `References` ids with angle brackets.
    pub references: Vec<String>,
    /// Extra header fields written as given (ASCII values only, e.g. `X-Priority`).
    pub extra_headers: Vec<Header>,
}

impl Draft {
    /// All envelope recipients (to, cc, bcc), de-duplicated case-insensitively, in order.
    pub fn recipients(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for a in self.to.iter().chain(&self.cc).chain(&self.bcc) {
            let e = a.email.trim();
            if !e.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(e)) {
                out.push(e.to_string());
            }
        }
        out
    }
}

/// Clock, ids and options for [`build_message`]. [`BuildOptions::now`] reads the system clock and makes a random
/// Message-ID; tests and hosts without a clock (browsers) use [`BuildOptions::at`] and may fix `message_id`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BuildOptions {
    /// Date of the message, unix seconds.
    pub now_unix: i64,
    /// Local offset east of UTC written in the Date header (`+0300` = 180).
    pub tz_offset_minutes: i32,
    /// Message-ID to use (with angle brackets); `None` generates a random one for the sender's domain.
    pub message_id: Option<String>,
    /// Keep a `Bcc:` header (drafts and the outbox keep it so it survives a restart; sending strips it).
    pub keep_bcc_header: bool,
}

impl BuildOptions {
    /// The system clock, UTC offset 0, a random Message-ID.
    pub fn now() -> Self {
        BuildOptions { now_unix: crate::now_unix(), ..Default::default() }
    }

    /// A given time and local offset, a random Message-ID.
    pub fn at(now_unix: i64, tz_offset_minutes: i32) -> Self {
        BuildOptions { now_unix, tz_offset_minutes, ..Default::default() }
    }
}

/// The result of [`build_message`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltMessage {
    /// RFC 5322 bytes with CRLF line ends.
    pub raw: Vec<u8>,
    /// The Message-ID written, with angle brackets.
    pub message_id: String,
    /// SMTP `MAIL FROM` address.
    pub envelope_from: String,
    /// SMTP `RCPT TO` addresses (to, cc and bcc).
    pub recipients: Vec<String>,
}

/// A new Message-ID `<32 hex random characters@domain>` (`eml42.invalid` when the domain is empty).
pub fn generate_message_id(domain: &str) -> String {
    let d = domain.trim().trim_matches(['<', '>', '@']);
    let d = if d.is_empty() || !d.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
        "eml42.invalid"
    } else {
        d
    };
    format!("<{}@{}>", hex(&random_bytes(16)), d)
}

/// Folds `Name: value` at spaces so lines stay within 78 characters where the value allows it.
fn fold(name: &str, value: &str) -> String {
    let mut out = String::new();
    let mut line = format!("{name}:");
    for word in value.split(' ').filter(|w| !w.is_empty()) {
        if line.len() + 1 + word.len() > 78 && line.len() > name.len() + 1 {
            out.push_str(&line);
            out.push_str("\r\n");
            line = String::new();
        }
        line.push(' ');
        line.push_str(word);
    }
    out.push_str(&line);
    out.push_str("\r\n");
    out
}

fn fold_params(first: &str, params: &[String]) -> String {
    let mut s = first.to_string();
    for p in params {
        s.push_str("; ");
        s.push_str(p);
    }
    s
}

fn text_part(mime: &str, text: &str) -> String {
    let non_ascii = text.bytes().filter(|b| !b.is_ascii()).count();
    let mut out = format!("Content-Type: {mime}; charset=utf-8\r\n");
    let body = if non_ascii * 3 > text.len() {
        out.push_str("Content-Transfer-Encoding: base64\r\n\r\n");
        base64_encode_lines(text.replace("\r\n", "\n").replace('\n', "\r\n").as_bytes())
    } else {
        out.push_str("Content-Transfer-Encoding: quoted-printable\r\n\r\n");
        qp_encode(text)
    };
    // A text that ends with a line break already ends the part.
    let ends = body.ends_with("\r\n");
    out.push_str(&body);
    if !ends {
        out.push_str("\r\n");
    }
    out
}

fn attachment_part(a: &Attachment) -> String {
    let mime = if a.mime_type.contains('/') { a.mime_type.as_str() } else { "application/octet-stream" };
    let name = if a.filename.is_empty() { "attachment" } else { a.filename.as_str() };
    let mut out = String::new();
    // `name` on Content-Type for old clients, `filename` on Content-Disposition; both RFC 2231 when not ASCII.
    out.push_str(&fold("Content-Type", &fold_params(mime, &encode_param("name", name))));
    let disp = if a.inline { "inline" } else { "attachment" };
    out.push_str(&fold("Content-Disposition", &fold_params(disp, &encode_param("filename", name))));
    if !a.content_id.is_empty() {
        out.push_str(&format!("Content-ID: <{}>\r\n", a.content_id.trim_matches(['<', '>'])));
    }
    out.push_str("Content-Transfer-Encoding: base64\r\n\r\n");
    out.push_str(&base64_encode_lines(&a.data));
    out.push_str("\r\n");
    out
}

fn multipart(kind: &str, boundary: &str, parts: &[String]) -> String {
    let mut out = format!("Content-Type: multipart/{kind};\r\n boundary=\"{boundary}\"\r\n\r\n");
    for p in parts {
        out.push_str(&format!("--{boundary}\r\n"));
        out.push_str(p);
    }
    out.push_str(&format!("--{boundary}--\r\n"));
    out
}

/// Builds RFC 5322 bytes: RFC 2047 headers, quoted-printable or base64 text, base64 attachments with RFC 2231
/// names, CRLF line ends, lines ≤ 78 characters (≤ 998 for unbreakable header tokens). Structure:
/// text → `multipart/alternative` (with HTML) → `multipart/related` (HTML + inline pictures) →
/// `multipart/mixed` (attachments). `Bcc` is left out unless [`BuildOptions::keep_bcc_header`].
pub fn build_message(draft: &Draft, opts: &BuildOptions) -> Result<BuiltMessage> {
    if draft.from.email.trim().is_empty() {
        return Err(MailError::InvalidInput("the message has no sender".into()));
    }
    for a in draft.to.iter().chain(&draft.cc).chain(&draft.bcc).chain(std::iter::once(&draft.from)) {
        if a.email.contains(['\r', '\n', '<', '>', ' ', ',']) || !a.email.contains('@') {
            return Err(MailError::InvalidInput(format!("invalid address: {}", a.email)));
        }
    }
    let clean = |s: &str| s.replace(['\r', '\n'], "");
    let message_id = match &opts.message_id {
        Some(id) => {
            let id = clean(id);
            let t = id.trim();
            if t.starts_with('<') {
                t.to_string()
            } else {
                format!("<{t}>")
            }
        }
        None => generate_message_id(&draft.from.domain()),
    };
    let seed = fnv64(message_id.as_bytes());
    let boundary = |n: u64| format!("=_eml42_{:016x}_{n}", seed.rotate_left(n as u32 * 13) ^ n);

    let mut head = String::new();
    head.push_str(&format!("Date: {}\r\n", format_rfc5322_date(opts.now_unix, opts.tz_offset_minutes)));
    head.push_str(&fold("From", &draft.from.to_header()));
    if !draft.to.is_empty() {
        head.push_str(&fold("To", &header_address_list(&draft.to)));
    }
    if !draft.cc.is_empty() {
        head.push_str(&fold("Cc", &header_address_list(&draft.cc)));
    }
    if opts.keep_bcc_header && !draft.bcc.is_empty() {
        head.push_str(&fold("Bcc", &header_address_list(&draft.bcc)));
    }
    if !draft.reply_to.is_empty() {
        head.push_str(&fold("Reply-To", &header_address_list(&draft.reply_to)));
    }
    let subject = draft.subject.replace(['\r', '\n'], " ");
    head.push_str(&fold("Subject", &encode_rfc2047(&subject)));
    head.push_str(&format!("Message-ID: {message_id}\r\n"));
    if let Some(r) = draft.in_reply_to.as_deref().filter(|r| !r.trim().is_empty()) {
        head.push_str(&format!("In-Reply-To: {}\r\n", clean(r).trim()));
    }
    if !draft.references.is_empty() {
        let refs: Vec<String> = draft.references.iter().map(|r| clean(r)).collect();
        head.push_str(&fold("References", &refs.join(" ")));
    }
    for h in &draft.extra_headers {
        let name: String = h.name.chars().filter(|c| c.is_ascii_graphic() && *c != ':').collect();
        if name.is_empty() {
            continue;
        }
        head.push_str(&fold(&name, &encode_rfc2047(&h.value.replace(['\r', '\n'], " "))));
    }
    head.push_str("MIME-Version: 1.0\r\n");

    let text = text_part("text/plain", &draft.text_body);
    let (inline, files): (Vec<&Attachment>, Vec<&Attachment>) =
        draft.attachments.iter().partition(|a| a.inline && !a.content_id.is_empty() && draft.html_body.is_some());
    let body = match &draft.html_body {
        Some(html) => {
            let html_part = text_part("text/html", html);
            let rich = if inline.is_empty() {
                html_part
            } else {
                let mut parts = vec![html_part];
                parts.extend(inline.iter().map(|a| attachment_part(a)));
                multipart("related", &boundary(3), &parts)
            };
            multipart("alternative", &boundary(2), &[text, rich])
        }
        None => text,
    };
    let body = if files.is_empty() {
        body
    } else {
        let mut parts = vec![body];
        parts.extend(files.iter().map(|a| attachment_part(a)));
        multipart("mixed", &boundary(1), &parts)
    };
    let mut raw = head.into_bytes();
    raw.extend_from_slice(body.as_bytes());
    Ok(BuiltMessage {
        raw,
        message_id,
        envelope_from: draft.from.email.trim().to_string(),
        recipients: draft.recipients(),
    })
}

/// Which reply to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReplyKind {
    Reply,
    ReplyAll,
    Forward,
}

/// Default English attribution; placeholders `{date}`, `{name}`, `{email}`, `{subject}`.
pub const DEFAULT_ATTRIBUTION: &str = "On {date}, {name} wrote:";
/// Default English forward header; placeholders `{date}`, `{name}`, `{email}`, `{from}`, `{to}`, `{subject}`.
pub const DEFAULT_FORWARD_HEADER: &str =
    "---------- Forwarded message ----------\nFrom: {from}\nDate: {date}\nSubject: {subject}\nTo: {to}";

/// The user's side of a reply: sender, own addresses and localized templates.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReplyContext {
    /// The sender of the reply.
    pub from: Address,
    /// The user's addresses (account email and aliases); never added as recipients.
    pub self_addresses: Vec<String>,
    /// Attribution line template (see [`DEFAULT_ATTRIBUTION`]); empty uses the default.
    pub attribution: String,
    /// Forward header template (see [`DEFAULT_FORWARD_HEADER`]); empty uses the default.
    pub forward_header: String,
    /// The original's date as the host shows it (localized); empty uses the Date header.
    pub date_text: String,
}

fn has_prefix(s: &str, prefixes: &[&str]) -> bool {
    let l = s.trim_start().to_lowercase();
    prefixes.iter().any(|p| l.starts_with(p))
}

/// `Re: subject`, unless it already starts with `Re:` (any case) — as the Mac and iOS apps do.
pub fn reply_subject(s: &str) -> String {
    if has_prefix(s, &["re:", "re[", "aw:", "sv:", "ответ:"]) {
        s.trim().to_string()
    } else {
        format!("Re: {}", s.trim())
    }
}

/// `Fwd: subject`, unless it already starts with `Fwd:` or `Fw:`.
pub fn forward_subject(s: &str) -> String {
    if has_prefix(s, &["fwd:", "fw:", "wg:", "tr:"]) {
        s.trim().to_string()
    } else {
        format!("Fwd: {}", s.trim())
    }
}

fn fill(template: &str, original: &Message, date_text: &str) -> String {
    let from = original.from.first().cloned().unwrap_or_default();
    template
        .replace("{date}", date_text)
        .replace("{name}", from.display_name())
        .replace("{email}", &from.email)
        .replace("{from}", &from.to_string())
        .replace("{to}", &crate::address::format_address_list(&original.to))
        .replace("{subject}", &original.subject)
}

/// A reply or forward draft for `original`: subject prefix without stacking, `In-Reply-To`/`References`,
/// the quoted text under the attribution line (forward: the forward header and the original attachments), and the
/// recipients — Reply: Reply-To or From; Reply All: also To and Cc — without the user's own addresses. Replying to
/// one's own sent message goes to its recipients.
pub fn make_reply(original: &Message, kind: ReplyKind, ctx: &ReplyContext) -> Draft {
    let own: Vec<String> = ctx
        .self_addresses
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .chain(std::iter::once(ctx.from.email.trim().to_ascii_lowercase()))
        .filter(|s| !s.is_empty())
        .collect();
    let is_own = |a: &Address| own.contains(&a.email.trim().to_ascii_lowercase());
    let date_text = if ctx.date_text.is_empty() { original.date_header.clone() } else { ctx.date_text.clone() };
    let body = original.display_text();
    let mut draft = Draft { from: ctx.from.clone(), ..Default::default() };
    match kind {
        ReplyKind::Forward => {
            draft.subject = forward_subject(&original.subject);
            let header = fill(
                if ctx.forward_header.is_empty() { DEFAULT_FORWARD_HEADER } else { &ctx.forward_header },
                original,
                &date_text,
            );
            draft.text_body = format!("\n\n{header}\n\n{body}");
            draft.attachments =
                original.attachments.iter().filter(|a| !a.inline || a.content_id.is_empty()).cloned().collect();
        }
        ReplyKind::Reply | ReplyKind::ReplyAll => {
            draft.subject = reply_subject(&original.subject);
            let attribution = fill(
                if ctx.attribution.is_empty() { DEFAULT_ATTRIBUTION } else { &ctx.attribution },
                original,
                &date_text,
            );
            let quoted: Vec<String> = body
                .trim_end()
                .lines()
                .map(|l| {
                    if l.starts_with('>') {
                        format!(">{l}")
                    } else if l.is_empty() {
                        ">".into()
                    } else {
                        format!("> {l}")
                    }
                })
                .collect();
            draft.text_body = format!("\n\n{attribution}\n{}\n", quoted.join("\n"));
            let sent_by_me = original.from.iter().any(is_own);
            let primary: Vec<Address> = if sent_by_me {
                original.to.clone()
            } else if !original.reply_to.is_empty() {
                original.reply_to.clone()
            } else {
                original.from.clone()
            };
            let mut seen: Vec<String> = Vec::new();
            let mut push = |list: &mut Vec<Address>, a: &Address| {
                let key = a.email.trim().to_ascii_lowercase();
                if key.is_empty() || seen.contains(&key) || (is_own(a) && !sent_by_me) {
                    return;
                }
                if is_own(a) && sent_by_me && kind == ReplyKind::ReplyAll {
                    return;
                }
                seen.push(key);
                list.push(a.clone());
            };
            let mut to = Vec::new();
            for a in &primary {
                push(&mut to, a);
            }
            let mut cc = Vec::new();
            if kind == ReplyKind::ReplyAll {
                for a in original.to.iter().chain(&original.cc) {
                    if is_own(a) {
                        continue;
                    }
                    push(&mut cc, a);
                }
            }
            if to.is_empty() && !cc.is_empty() {
                to.push(cc.remove(0));
            }
            draft.to = to;
            draft.cc = cc;
            if !original.message_id.is_empty() {
                draft.in_reply_to = Some(original.message_id.clone());
            }
            let mut refs = original.references.clone();
            if refs.is_empty() {
                if let Some(r) = &original.in_reply_to {
                    refs.push(r.clone());
                }
            }
            if !original.message_id.is_empty() && !refs.contains(&original.message_id) {
                refs.push(original.message_id.clone());
            }
            draft.references = refs;
        }
    }
    draft
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mime::parse_message;

    fn sample() -> Draft {
        Draft {
            from: Address::new("Ирина Петрова", "irina@example.com"),
            to: vec![Address::new("Doe, John", "john@example.org")],
            cc: vec![Address::new("", "cc@example.org")],
            bcc: vec![Address::new("Hidden", "hidden@example.net")],
            subject: "Отчёт за квартал — длинная тема, которая не поместится в одну строку заголовка".into(),
            text_body: "Привет!\n\nСм. вложение.\n.Строка с точкой\nFrom here".into(),
            html_body: Some("<p>Привет! <img src=\"cid:logo1\"></p>".into()),
            attachments: vec![
                Attachment {
                    filename: "отчёт за третий квартал две тысячи двадцать шестого года.pdf".into(),
                    mime_type: "application/pdf".into(),
                    size: 300,
                    data: vec![0x25; 300],
                    ..Default::default()
                },
                Attachment {
                    filename: "logo.png".into(),
                    mime_type: "image/png".into(),
                    content_id: "logo1".into(),
                    inline: true,
                    data: vec![1, 2, 3],
                    size: 3,
                },
            ],
            in_reply_to: Some("<root@example.org>".into()),
            references: vec!["<root@example.org>".into()],
            ..Default::default()
        }
    }

    #[test]
    fn builds_and_reparses() {
        let b = build_message(&sample(), &BuildOptions::at(1_700_000_000, 180)).unwrap();
        let text = String::from_utf8(b.raw.clone()).unwrap();
        assert!(text.is_ascii());
        for line in text.split("\r\n") {
            assert!(line.len() <= 78, "long line: {line}");
        }
        assert!(!text.replace("\r\n", "").contains('\n'), "bare LF");
        assert!(!text.contains("hidden@example.net"), "Bcc leaked into headers");
        assert!(text.contains("Date: Wed, 15 Nov 2023 01:13:20 +0300\r\n"));
        assert_eq!(b.recipients, vec!["john@example.org", "cc@example.org", "hidden@example.net"]);
        assert_eq!(b.envelope_from, "irina@example.com");
        let m = parse_message(&b.raw);
        assert_eq!(m.subject, sample().subject);
        assert_eq!(m.from, vec![sample().from]);
        assert_eq!(m.to, sample().to);
        assert_eq!(m.text_body.replace("\r\n", "\n"), sample().text_body);
        assert_eq!(m.html_body.as_deref(), sample().html_body.as_deref());
        assert_eq!(m.message_id, b.message_id);
        assert_eq!(m.date, 1_700_000_000);
        assert_eq!(m.in_reply_to.as_deref(), Some("<root@example.org>"));
        assert_eq!(m.attachments.len(), 2);
        let pdf = m.attachments.iter().find(|a| a.mime_type == "application/pdf").unwrap();
        assert_eq!(pdf.filename, sample().attachments[0].filename);
        assert_eq!(pdf.data, vec![0x25; 300]);
        let logo = m.attachments.iter().find(|a| a.content_id == "logo1").unwrap();
        assert!(logo.inline);
        assert!(text.contains("multipart/related"));
        // Kept for drafts.
        let kept = build_message(&sample(), &BuildOptions { keep_bcc_header: true, ..BuildOptions::at(0, 0) }).unwrap();
        assert_eq!(parse_message(&kept.raw).bcc, sample().bcc);
    }

    #[test]
    fn message_ids_are_unique_and_well_formed() {
        let d = Draft { from: Address::new("", "me@mail.example.com"), text_body: "x".into(), ..Default::default() };
        let a = build_message(&d, &BuildOptions::now()).unwrap();
        let b = build_message(&d, &BuildOptions::now()).unwrap();
        assert_ne!(a.message_id, b.message_id);
        for id in [&a.message_id, &b.message_id] {
            let inner = id.strip_prefix('<').and_then(|s| s.strip_suffix('>')).unwrap();
            let (local, domain) = inner.split_once('@').unwrap();
            assert_eq!(domain, "mail.example.com");
            assert_eq!(local.len(), 32);
            assert!(local.chars().all(|c| c.is_ascii_hexdigit()));
        }
        // The Date comes from the clock: within a minute of now.
        let m = parse_message(&a.raw);
        assert!((m.date - crate::now_unix()).abs() < 60);
        assert_eq!(generate_message_id("").split('@').nth(1), Some("eml42.invalid>"));
        // Injected id and time give identical output.
        let fixed = BuildOptions { message_id: Some("fixed@test".into()), ..BuildOptions::at(42, 0) };
        let x = build_message(&sample(), &fixed).unwrap();
        let y = build_message(&sample(), &fixed).unwrap();
        assert_eq!(x.raw, y.raw);
        assert_eq!(x.message_id, "<fixed@test>");
    }

    #[test]
    fn plain_message_is_single_part() {
        let d = Draft {
            from: Address::new("", "a@b.c"),
            to: vec![Address::new("", "d@e.f")],
            subject: "Hi".into(),
            text_body: "Hello".into(),
            ..Default::default()
        };
        let raw = String::from_utf8(build_message(&d, &BuildOptions::at(0, 0)).unwrap().raw).unwrap();
        assert!(raw.contains(
            "Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nHello\r\n"
        ));
        assert!(!raw.contains("multipart"));
        let bad = Draft { to: vec![Address::new("", "x@y\r\nBcc: z@w")], ..d.clone() };
        assert!(build_message(&bad, &BuildOptions::at(0, 0)).is_err());
        // Header injection through names, subject and ids is neutralized.
        let sneaky = Draft {
            from: Address::new("Evil\r\nBcc: x@y", "a@b.c"),
            subject: "Hi\r\nBcc: x@y".into(),
            in_reply_to: Some("<a@b>\r\nBcc: x@y".into()),
            references: vec!["<r@b>\r\nX-Evil: 1".into()],
            ..d.clone()
        };
        let raw = String::from_utf8(build_message(&sneaky, &BuildOptions::at(0, 0)).unwrap().raw).unwrap();
        assert!(!raw.contains("\r\nBcc:") && !raw.contains("\r\nX-Evil:"), "{raw}");
        assert!(build_message(&Draft::default(), &BuildOptions::at(0, 0)).is_err());
    }

    #[test]
    fn subjects_do_not_stack() {
        assert_eq!(reply_subject("Hello"), "Re: Hello");
        assert_eq!(reply_subject("RE: Hello"), "RE: Hello");
        assert_eq!(reply_subject("re: Hello"), "re: Hello");
        assert_eq!(forward_subject("Hello"), "Fwd: Hello");
        assert_eq!(forward_subject("Fw: Hello"), "Fw: Hello");
        assert_eq!(forward_subject("Re: Hello"), "Fwd: Re: Hello");
        assert_eq!(reply_subject("Fwd: Hello"), "Re: Fwd: Hello");
    }

    fn original() -> Message {
        parse_message(
            b"From: Max <max@example.org>\r\nTo: me@example.com, Ann <ann@example.org>\r\nCc: Bob <bob@example.org>, ME@example.com, alias@example.com\r\n\
Subject: Plan\r\nDate: Tue, 1 Jul 2003 10:52:37 +0200\r\nMessage-ID: <m2@example.org>\r\nReferences: <m1@example.org>\r\n\r\nLine one\r\n> earlier\r\n",
        )
    }

    fn ctx() -> ReplyContext {
        ReplyContext {
            from: Address::new("Me", "me@example.com"),
            self_addresses: vec!["alias@example.com".into()],
            attribution: "{date} {name} написал(а):".into(),
            date_text: "1 июля".into(),
            ..Default::default()
        }
    }

    #[test]
    fn reply_and_reply_all() {
        let r = make_reply(&original(), ReplyKind::Reply, &ctx());
        assert_eq!(r.to, vec![Address::new("Max", "max@example.org")]);
        assert!(r.cc.is_empty());
        assert_eq!(r.subject, "Re: Plan");
        assert_eq!(r.in_reply_to.as_deref(), Some("<m2@example.org>"));
        assert_eq!(r.references, vec!["<m1@example.org>", "<m2@example.org>"]);
        assert_eq!(r.text_body, "\n\n1 июля Max написал(а):\n> Line one\n>> earlier\n");
        let all = make_reply(&original(), ReplyKind::ReplyAll, &ctx());
        assert_eq!(all.to.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), ["max@example.org"]);
        assert_eq!(all.cc.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), ["ann@example.org", "bob@example.org"]);
        // Reply-To wins over From.
        let mut o = original();
        o.reply_to = vec![Address::new("List", "list@example.org")];
        assert_eq!(make_reply(&o, ReplyKind::Reply, &ctx()).to[0].email, "list@example.org");
        // Replying to one's own sent message goes to its recipients.
        let mut sent = original();
        sent.from = vec![Address::new("Me", "me@example.com")];
        sent.to = vec![Address::new("Ann", "ann@example.org")];
        sent.cc = vec![];
        assert_eq!(make_reply(&sent, ReplyKind::Reply, &ctx()).to[0].email, "ann@example.org");
    }

    #[test]
    fn forward_keeps_attachments() {
        let mut o = original();
        o.attachments.push(Attachment { filename: "a.txt".into(), data: b"x".to_vec(), size: 1, ..Default::default() });
        let f = make_reply(
            &o,
            ReplyKind::Forward,
            &ReplyContext { from: Address::new("", "me@example.com"), ..Default::default() },
        );
        assert_eq!(f.subject, "Fwd: Plan");
        assert!(f.to.is_empty());
        assert!(f.text_body.contains("---------- Forwarded message ----------\nFrom: Max <max@example.org>"));
        assert!(f.text_body.contains("Line one"));
        assert_eq!(f.attachments.len(), 1);
        assert!(f.in_reply_to.is_none());
    }
}
