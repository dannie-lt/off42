//! MIME parser: header unfolding, multipart trees, transfer decoding, and the [`Message`] built from them.

use serde::{Deserialize, Serialize};

use crate::address::parse_address_list;
use crate::date::parse_rfc5322_date;
use crate::encoding::{
    base64_decode, decode_charset, decode_rfc2047, decode_utf8_or_latin, param, parse_header_params, qp_decode,
};
use crate::model::{Attachment, Header, Message};

const MAX_DEPTH: usize = 32;

/// One MIME entity. `body` is transfer-decoded (base64 / quoted-printable undone) for leaf parts and empty for
/// multiparts, whose children are in `parts`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MimePart {
    pub headers: Vec<Header>,
    /// Lower-case `type/subtype`; `text/plain` when absent.
    pub content_type: String,
    /// Content-Type parameters (lower-case names, RFC 2231 applied).
    pub params: Vec<(String, String)>,
    /// `inline`, `attachment` or empty.
    pub disposition: String,
    /// Content-Disposition parameters.
    pub disposition_params: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub parts: Vec<MimePart>,
}

impl MimePart {
    /// Raw value of the first header named `name` (case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| h.value.as_str())
    }

    /// The decoded file name (`filename` of Content-Disposition, else `name` of Content-Type).
    pub fn filename(&self) -> Option<String> {
        param(&self.disposition_params, "filename")
            .or_else(|| param(&self.params, "name"))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    /// The body as text in its declared charset.
    pub fn text(&self) -> String {
        match param(&self.params, "charset") {
            Some(cs) => decode_charset(&self.body, cs),
            None => decode_utf8_or_latin(&self.body),
        }
    }
}

/// Splits raw bytes into the header block and the body (after the first empty line).
fn split_head_body(raw: &[u8]) -> (&[u8], &[u8]) {
    let mut i = 0;
    // A message may start with the blank line (no headers).
    if raw.starts_with(b"\r\n") {
        return (&raw[..0], &raw[2..]);
    }
    if raw.starts_with(b"\n") {
        return (&raw[..0], &raw[1..]);
    }
    while i < raw.len() {
        if raw[i] == b'\n' {
            if raw.get(i + 1) == Some(&b'\n') {
                return (&raw[..i + 1], &raw[i + 2..]);
            }
            if raw.get(i + 1) == Some(&b'\r') && raw.get(i + 2) == Some(&b'\n') {
                return (&raw[..i + 1], &raw[i + 3..]);
            }
        }
        i += 1;
    }
    (raw, &raw[raw.len()..])
}

/// Parses a header block: folded lines are unfolded, lines without a colon are skipped.
pub fn parse_headers(block: &[u8]) -> Vec<Header> {
    let text = decode_utf8_or_latin(block);
    let mut headers: Vec<Header> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        if line.starts_with([' ', '\t']) {
            if let Some(last) = headers.last_mut() {
                last.value.push_str(line);
            }
            continue;
        }
        if let Some(colon) = line.find(':') {
            let name = line[..colon].trim_end();
            if name.is_empty() || name.contains(' ') {
                continue;
            }
            headers.push(Header { name: name.to_string(), value: line[colon + 1..].trim_start().to_string() });
        }
    }
    for h in headers.iter_mut() {
        h.value = h.value.trim_end().to_string();
    }
    headers
}

fn header<'a>(headers: &'a [Header], name: &str) -> Option<&'a str> {
    headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| h.value.as_str())
}

/// Parses raw bytes into a MIME tree.
pub fn parse_mime(raw: &[u8]) -> MimePart {
    parse_part(raw, 0, "text/plain")
}

fn parse_part(raw: &[u8], depth: usize, default_type: &str) -> MimePart {
    let (head, body) = split_head_body(raw);
    let headers = parse_headers(head);
    let (mut ctype, params) = match header(&headers, "content-type") {
        Some(v) => parse_header_params(v),
        None => (default_type.to_string(), Vec::new()),
    };
    if !ctype.contains('/') {
        ctype = "text/plain".into();
    }
    let (disposition, disposition_params) =
        header(&headers, "content-disposition").map(parse_header_params).unwrap_or_default();
    let mut part =
        MimePart { headers, content_type: ctype, params, disposition, disposition_params, ..Default::default() };
    if part.content_type.starts_with("multipart/") && depth < MAX_DEPTH {
        if let Some(boundary) = param(&part.params, "boundary").map(str::to_string) {
            let child_default = if part.content_type == "multipart/digest" { "message/rfc822" } else { "text/plain" };
            for chunk in split_multipart(body, &boundary) {
                part.parts.push(parse_part(chunk, depth + 1, child_default));
            }
            return part;
        }
    }
    let cte = header(&part.headers, "content-transfer-encoding").unwrap_or("").trim().to_ascii_lowercase();
    part.body = match cte.as_str() {
        "base64" => base64_decode(body),
        "quoted-printable" => qp_decode(body),
        _ => body.to_vec(),
    };
    part
}

/// The bodies between `--boundary` lines (the line break before each delimiter belongs to it).
fn split_multipart<'a>(body: &'a [u8], boundary: &str) -> Vec<&'a [u8]> {
    let delim = format!("--{boundary}");
    let d = delim.as_bytes();
    let mut parts = Vec::new();
    let mut start: Option<usize> = None;
    let mut line_start = 0;
    while line_start <= body.len() {
        let line_end =
            body[line_start..].iter().position(|&c| c == b'\n').map(|p| line_start + p).unwrap_or(body.len());
        let mut line = &body[line_start..line_end];
        if line.ends_with(b"\r") {
            line = &line[..line.len() - 1];
        }
        if line.starts_with(d) {
            let rest = &line[d.len()..];
            let is_end = rest.starts_with(b"--");
            let tail = if is_end { &rest[2..] } else { rest };
            if tail.iter().all(|c| *c == b' ' || *c == b'\t') {
                if let Some(s) = start {
                    // Drop the CRLF before the delimiter.
                    let mut e = line_start;
                    if e > s && body[e - 1] == b'\n' {
                        e -= 1;
                        if e > s && body[e - 1] == b'\r' {
                            e -= 1;
                        }
                    }
                    parts.push(&body[s..e.max(s)]);
                }
                if is_end {
                    return parts;
                }
                start = Some((line_end + 1).min(body.len()));
            }
        }
        if line_end >= body.len() {
            break;
        }
        line_start = line_end + 1;
    }
    // Missing close delimiter: keep the last part.
    if let Some(s) = start {
        if s < body.len() {
            parts.push(&body[s..]);
        }
    }
    parts
}

#[derive(Default)]
struct Bodies {
    text: Vec<String>,
    html: Vec<String>,
    attachments: Vec<Attachment>,
}

fn walk(part: &MimePart, out: &mut Bodies) {
    if part.content_type.starts_with("multipart/") && !part.parts.is_empty() {
        let alt = part.content_type == "multipart/alternative";
        if alt {
            // Take the best text and the best HTML among the alternatives (the last of each kind wins, as
            // alternatives are ordered from plainest to richest); other alternatives are not attachments.
            let mut sub_best: Option<Bodies> = None;
            let mut text: Option<String> = None;
            let mut html: Option<String> = None;
            for child in &part.parts {
                let mut b = Bodies::default();
                walk(child, &mut b);
                if !b.text.is_empty() {
                    text = Some(b.text.join("\n"));
                }
                if !b.html.is_empty() {
                    html = Some(b.html.join("\n"));
                }
                if !b.attachments.is_empty() {
                    sub_best = Some(b);
                }
            }
            if let Some(t) = text {
                out.text.push(t);
            }
            if let Some(h) = html {
                out.html.push(h);
            }
            if let Some(b) = sub_best {
                out.attachments.extend(b.attachments);
            }
            return;
        }
        for child in &part.parts {
            walk(child, out);
        }
        return;
    }
    let filename = part.filename();
    let is_attachment_disp = part.disposition == "attachment";
    let ct = part.content_type.as_str();
    let is_text = ct == "text/plain" || ct == "text/html";
    if is_text && !is_attachment_disp && filename.is_none() {
        if ct == "text/plain" {
            out.text.push(part.text());
        } else {
            out.html.push(part.text());
        }
        return;
    }
    if part.content_type.starts_with("multipart/") && part.body.is_empty() {
        return;
    }
    let n = out.attachments.len() + 1;
    let filename = filename.unwrap_or_else(|| {
        let ext = match ct {
            "message/rfc822" => "eml",
            "text/plain" => "txt",
            "text/html" => "html",
            "text/calendar" => "ics",
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/gif" => "gif",
            "application/pdf" => "pdf",
            _ => "bin",
        };
        format!("attachment-{n}.{ext}")
    });
    let content_id = part
        .header("content-id")
        .map(|v| v.trim().trim_start_matches('<').trim_end_matches('>').to_string())
        .unwrap_or_default();
    let inline = part.disposition == "inline" || (part.disposition.is_empty() && !content_id.is_empty());
    out.attachments.push(Attachment {
        filename,
        mime_type: part.content_type.clone(),
        size: part.body.len() as u64,
        content_id,
        inline,
        data: part.body.clone(),
    });
}

/// All `<…>` message ids in a header value.
pub fn parse_msg_ids(value: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut rest = value;
    while let Some(lt) = rest.find('<') {
        let Some(gt) = rest[lt..].find('>') else { break };
        let id = &rest[lt..lt + gt + 1];
        if id.len() > 2 && !id[1..id.len() - 1].contains(['<', ' ']) {
            ids.push(id.to_string());
        }
        rest = &rest[lt + gt + 1..];
    }
    if ids.is_empty() {
        // Some mailers omit the brackets.
        let t = value.trim();
        if !t.is_empty() && t.contains('@') && !t.contains(char::is_whitespace) {
            ids.push(format!("<{t}>"));
        }
    }
    ids
}

/// Parses raw RFC 5322 bytes into a [`Message`] (see [`Message::parse`]).
pub fn parse_message(raw: &[u8]) -> Message {
    // Tolerate an mbox "From " line in front of the headers.
    let raw = if raw.starts_with(b"From ") {
        match raw.iter().position(|&c| c == b'\n') {
            Some(p) => &raw[p + 1..],
            None => raw,
        }
    } else {
        raw
    };
    let root = parse_mime(raw);
    let h = |n: &str| header(&root.headers, n).unwrap_or("");
    let mut bodies = Bodies::default();
    walk(&root, &mut bodies);
    let date_header = h("date").to_string();
    Message {
        message_id: parse_msg_ids(h("message-id")).into_iter().next().unwrap_or_default(),
        in_reply_to: parse_msg_ids(h("in-reply-to")).into_iter().next(),
        references: parse_msg_ids(h("references")),
        from: parse_address_list(h("from")),
        sender: parse_address_list(h("sender")),
        reply_to: parse_address_list(h("reply-to")),
        to: parse_address_list(h("to")),
        cc: parse_address_list(h("cc")),
        bcc: parse_address_list(h("bcc")),
        subject: decode_rfc2047(h("subject")).split_whitespace().collect::<Vec<_>>().join(" "),
        date: parse_rfc5322_date(&date_header).unwrap_or(0),
        date_header,
        text_body: bodies.text.join("\n"),
        html_body: if bodies.html.is_empty() { None } else { Some(bodies.html.join("\n")) },
        attachments: bodies.attachments,
        size: raw.len() as u64,
        headers: root.headers.clone(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NESTED: &[u8] = b"From: =?UTF-8?B?0JjRgNC40L3QsA==?= <irina@example.com>\r\n\
To: \"Doe, John\" <john@example.com>, max@example.org\r\n\
Cc: Team: a@x.org, b@x.org;\r\n\
Subject: =?UTF-8?Q?=D0=9E=D1=82=D1=87=D1=91=D1=82?=\r\n\x20for Q3\r\n\
Date: Tue, 1 Jul 2003 10:52:37 +0200\r\n\
Message-ID: <abc.123@example.com>\r\n\
In-Reply-To: <root@example.com>\r\n\
References: <root@example.com>\r\n\t<mid@example.com>\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"outer\"\r\n\
\r\n\
This is a multi-part message.\r\n\
--outer\r\n\
Content-Type: multipart/alternative; boundary=alt\r\n\
\r\n\
--alt\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
Content-Transfer-Encoding: quoted-printable\r\n\
\r\n\
Hello =D0=BC=D0=B8=D1=80, soft=\r\n\
break.\r\n\
--alt\r\n\
Content-Type: multipart/related; boundary=rel\r\n\
\r\n\
--rel\r\n\
Content-Type: text/html; charset=windows-1251\r\n\
\r\n\
<p>\xcf\xf0\xe8\xe2\xe5\xf2 <img src=\"cid:logo@x\"></p>\r\n\
--rel\r\n\
Content-Type: image/png\r\n\
Content-ID: <logo@x>\r\n\
Content-Transfer-Encoding: base64\r\n\
\r\n\
iVBORw0KGgo=\r\n\
--rel--\r\n\
--alt--\r\n\
--outer\r\n\
Content-Type: application/pdf; name=\"report.pdf\"\r\n\
Content-Disposition: attachment; filename*=utf-8''%D0%BE%D1%82%D1%87%D1%91%D1%82.pdf\r\n\
Content-Transfer-Encoding: base64\r\n\
\r\n\
JVBERi0xLjQK\r\n\
--outer--\r\n\
epilogue\r\n";

    #[test]
    fn parses_nested_multipart() {
        let m = parse_message(NESTED);
        assert_eq!(m.from[0].name, "Ирина");
        assert_eq!(m.to.len(), 2);
        assert_eq!(m.to[0].name, "Doe, John");
        assert_eq!(m.cc.len(), 2);
        assert_eq!(m.subject, "Отчёт for Q3");
        assert_eq!(m.date, 1_057_049_557);
        assert_eq!(m.message_id, "<abc.123@example.com>");
        assert_eq!(m.in_reply_to.as_deref(), Some("<root@example.com>"));
        assert_eq!(m.references, vec!["<root@example.com>", "<mid@example.com>"]);
        assert_eq!(m.text_body, "Hello мир, softbreak.");
        assert_eq!(m.html_body.as_deref(), Some("<p>Привет <img src=\"cid:logo@x\"></p>"));
        assert_eq!(m.attachments.len(), 2);
        let logo = &m.attachments[0];
        assert_eq!((logo.mime_type.as_str(), logo.content_id.as_str(), logo.inline), ("image/png", "logo@x", true));
        assert_eq!(logo.data, b"\x89PNG\r\n\x1a\n");
        let pdf = &m.attachments[1];
        assert_eq!(pdf.filename, "отчёт.pdf");
        assert!(!pdf.inline);
        assert_eq!(pdf.data, b"%PDF-1.4\n");
        assert_eq!(pdf.size, 9);
        let s = m.summary();
        assert_eq!(s.attachment_names, vec!["отчёт.pdf"]);
    }

    #[test]
    fn single_part_and_html_only() {
        let raw = b"Subject: plain\nContent-Type: text/plain; charset=koi8-r\nContent-Transfer-Encoding: 8bit\n\n\xf0\xd2\xc9\xd7\xc5\xd4\n";
        let m = parse_message(raw);
        assert_eq!(m.subject, "plain");
        assert_eq!(m.text_body, "Привет\n");
        let html = b"Content-Type: text/html\r\n\r\n<div>Only <b>HTML</b></div>";
        let m = parse_message(html);
        assert!(m.text_body.is_empty());
        assert_eq!(m.display_text(), "Only HTML");
        assert_eq!(m.snippet(), "Only HTML");
        assert_eq!(m.date, 0);
    }

    #[test]
    fn broken_input_does_not_panic() {
        for raw in [
            &b""[..],
            b"\r\n\r\n",
            b"no headers at all",
            b"Content-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nunterminated",
            b"Content-Type: multipart/mixed\r\n\r\nno boundary",
            b"Content-Transfer-Encoding: base64\r\n\r\n!!!!",
            b"Subject: =?utf-8?B?\r\n\r\n",
        ] {
            let _ = parse_message(raw);
        }
        let m = parse_message(
            b"Content-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nunterminated",
        );
        assert_eq!(m.text_body, "unterminated");
    }

    #[test]
    fn deep_nesting_is_bounded() {
        let mut raw = String::new();
        for i in 0..100 {
            raw.push_str(&format!("Content-Type: multipart/mixed; boundary=b{i}\r\n\r\n--b{i}\r\n"));
        }
        raw.push_str("Content-Type: text/plain\r\n\r\ndeep\r\n");
        let _ = parse_message(raw.as_bytes());
    }

    #[test]
    fn attached_message_and_unnamed_parts() {
        let raw = "Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\n\r\nbody text\r\n--b\r\n\
Content-Type: message/rfc822\r\n\r\nSubject: inner\r\n\r\nhi\r\n--b\r\nContent-Type: application/octet-stream\r\n\r\nxyz\r\n--b--\r\n";
        let m = parse_message(raw.as_bytes());
        assert_eq!(m.text_body, "body text");
        assert_eq!(m.attachments.len(), 2);
        assert_eq!(m.attachments[0].filename, "attachment-1.eml");
        assert_eq!(parse_message(&m.attachments[0].data).subject, "inner");
        assert_eq!(m.attachments[1].filename, "attachment-2.bin");
    }
}
