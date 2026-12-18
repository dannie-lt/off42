//! Portable offline-first email engine for EML42 (OFF42 suite).
//! Handles RFC 5322 / MIME `.eml` parsing & composition, RFC 2047 header decoding,
//! thread grouping, full-text search, provider presets, and offline mailbox state.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const MAX_EML_BYTES: usize = 50 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MailboxKind {
    Inbox,
    Starred,
    Sent,
    Drafts,
    Outbox,
    Archive,
    Trash,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_base64: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailMessage {
    pub id: String,
    pub account_id: String,
    pub mailbox: MailboxKind,
    #[serde(default)]
    pub uid: Option<u32>,
    pub message_id: String,
    #[serde(default)]
    pub in_reply_to: Option<String>,
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub cc: String,
    pub subject: String,
    pub date_iso: String,
    pub text_body: String,
    #[serde(default)]
    pub html_body: Option<String>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    pub is_read: bool,
    #[serde(default)]
    pub is_starred: bool,
}

impl EmailMessage {
    pub fn snippet(&self) -> String {
        let src = if !self.text_body.trim().is_empty() {
            self.text_body.as_str()
        } else if let Some(html) = &self.html_body {
            html.as_str()
        } else {
            ""
        };
        let mut clean = String::new();
        let mut in_tag = false;
        let mut last_space = true;
        for ch in src.chars() {
            if ch == '<' {
                in_tag = true;
                continue;
            }
            if ch == '>' && in_tag {
                in_tag = false;
                continue;
            }
            if in_tag {
                continue;
            }
            if ch.is_whitespace() {
                if !last_space {
                    clean.push(' ');
                    last_space = true;
                }
            } else {
                clean.push(ch);
                last_space = false;
            }
            if clean.chars().count() >= 140 {
                break;
            }
        }
        clean.trim().to_string()
    }

    pub fn normalized_subject(&self) -> String {
        let mut s = self.subject.trim().to_string();
        loop {
            let lower = s.to_lowercase();
            if let Some(rest) = lower
                .strip_prefix("re:")
                .or_else(|| lower.strip_prefix("fwd:"))
                .or_else(|| lower.strip_prefix("fw:"))
            {
                let cut = s.len() - rest.len();
                s = s[cut..].trim().to_string();
            } else {
                break;
            }
        }
        s.to_lowercase()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountConfig {
    pub id: String,
    pub display_name: String,
    pub email: String,
    pub provider: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub username: String,
}

impl AccountConfig {
    pub fn preset(provider: &str, email: &str, display_name: &str) -> Self {
        let (imap_host, imap_port, smtp_host, smtp_port) = match provider.to_lowercase().as_str() {
            "gmail" => ("imap.gmail.com", 993, "smtp.gmail.com", 465),
            "icloud" => ("imap.mail.me.com", 993, "smtp.mail.me.com", 587),
            "outlook" | "office365" => ("outlook.office365.com", 993, "smtp.office365.com", 587),
            "yandex" => ("imap.yandex.com", 993, "smtp.yandex.com", 465),
            "fastmail" => ("imap.fastmail.com", 993, "smtp.fastmail.com", 465),
            _ => ("imap.example.com", 993, "smtp.example.com", 465),
        };
        Self {
            id: format!("acc-{}", email.to_lowercase()),
            display_name: display_name.to_string(),
            email: email.to_string(),
            provider: provider.to_string(),
            imap_host: imap_host.to_string(),
            imap_port,
            smtp_host: smtp_host.to_string(),
            smtp_port,
            username: email.to_string(),
        }
    }
}

// MARK: - RFC 5322 / MIME `.eml` Parser & Composer

pub fn parse_eml(bytes: &[u8]) -> Result<EmailMessage, String> {
    if bytes.is_empty() || bytes.len() > MAX_EML_BYTES {
        return Err("Invalid .eml size".to_string());
    }
    let raw = String::from_utf8_lossy(bytes).replace("\r\n", "\n");
    let (header_block, body_block) = raw.split_once("\n\n").unwrap_or((raw.as_str(), ""));
    let headers = parse_headers(header_block);

    let from = decode_rfc2047(headers.get("from").map(String::as_str).unwrap_or(""));
    let to = decode_rfc2047(headers.get("to").map(String::as_str).unwrap_or(""));
    let cc = decode_rfc2047(headers.get("cc").map(String::as_str).unwrap_or(""));
    let subject = decode_rfc2047(headers.get("subject").map(String::as_str).unwrap_or("(No Subject)"));
    let date_iso = headers.get("date").cloned().unwrap_or_default();
    let message_id = headers
        .get("message-id")
        .cloned()
        .unwrap_or_else(|| format!("<local-{}@eml42>", simple_hash(bytes)));
    let in_reply_to = headers.get("in-reply-to").cloned();

    let content_type = headers
        .get("content-type")
        .map(String::as_str)
        .unwrap_or("text/plain; charset=utf-8");
    let transfer_enc = headers
        .get("content-transfer-encoding")
        .map(String::as_str)
        .unwrap_or("7bit");

    let mut text_body = String::new();
    let mut html_body: Option<String> = None;
    let mut attachments: Vec<Attachment> = Vec::new();

    if let Some(boundary) = extract_param(content_type, "boundary") {
        parse_multipart(body_block, &boundary, &mut text_body, &mut html_body, &mut attachments);
    } else {
        let decoded = decode_body(body_block, transfer_enc);
        if content_type.to_lowercase().contains("text/html") {
            html_body = Some(String::from_utf8_lossy(&decoded).into_owned());
        } else {
            text_body = String::from_utf8_lossy(&decoded).into_owned();
        }
    }

    Ok(EmailMessage {
        id: format!("msg-{}", simple_hash(bytes)),
        account_id: "local".to_string(),
        mailbox: MailboxKind::Inbox,
        uid: None,
        message_id,
        in_reply_to,
        from,
        to,
        cc,
        subject,
        date_iso,
        text_body,
        html_body,
        attachments,
        is_read: false,
        is_starred: false,
    })
}

pub fn compose_eml(msg: &EmailMessage) -> Vec<u8> {
    let mut out = String::new();
    out.push_str(&format!("From: {}\r\n", msg.from));
    out.push_str(&format!("To: {}\r\n", msg.to));
    if !msg.cc.trim().is_empty() {
        out.push_str(&format!("Cc: {}\r\n", msg.cc));
    }
    let subj_b64 = base64::engine::general_purpose::STANDARD.encode(msg.subject.as_bytes());
    out.push_str(&format!("Subject: =?UTF-8?B?{}?=\r\n", subj_b64));
    out.push_str(&format!("Message-ID: {}\r\n", msg.message_id));
    if let Some(reply) = &msg.in_reply_to {
        out.push_str(&format!("In-Reply-To: {}\r\n", reply));
    }
    if !msg.date_iso.is_empty() {
        out.push_str(&format!("Date: {}\r\n", msg.date_iso));
    }
    out.push_str("MIME-Version: 1.0\r\n");

    if msg.attachments.is_empty() {
        out.push_str("Content-Type: text/plain; charset=UTF-8\r\n");
        out.push_str("Content-Transfer-Encoding: base64\r\n\r\n");
        out.push_str(&base64::engine::general_purpose::STANDARD.encode(msg.text_body.as_bytes()));
        out.push_str("\r\n");
    } else {
        let boundary = "----=_EML42_PART_983464BF";
        out.push_str(&format!("Content-Type: multipart/mixed; boundary=\"{}\"\r\n\r\n", boundary));
        out.push_str(&format!("--{}\r\n", boundary));
        out.push_str("Content-Type: text/plain; charset=UTF-8\r\n");
        out.push_str("Content-Transfer-Encoding: base64\r\n\r\n");
        out.push_str(&base64::engine::general_purpose::STANDARD.encode(msg.text_body.as_bytes()));
        out.push_str("\r\n");
        for att in &msg.attachments {
            out.push_str(&format!("--{}\r\n", boundary));
            out.push_str(&format!(
                "Content-Type: {}; name=\"{}\"\r\n",
                att.mime_type, att.filename
            ));
            out.push_str(&format!(
                "Content-Disposition: attachment; filename=\"{}\"\r\n",
                att.filename
            ));
            out.push_str("Content-Transfer-Encoding: base64\r\n\r\n");
            if let Some(b64) = &att.data_base64 {
                out.push_str(b64);
                out.push_str("\r\n");
            }
        }
        out.push_str(&format!("--{}--\r\n", boundary));
    }
    out.into_bytes()
}

fn parse_headers(block: &str) -> HashMap<String, String> {
    let mut map: HashMap<String, String> = HashMap::new();
    let mut current_key: Option<String> = None;
    for line in block.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some(ref k) = current_key {
                if let Some(v) = map.get_mut(k) {
                    v.push(' ');
                    v.push_str(line.trim());
                }
            }
        } else if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_lowercase();
            map.insert(key.clone(), v.trim().to_string());
            current_key = Some(key);
        }
    }
    map
}

fn extract_param(header: &str, name: &str) -> Option<String> {
    let lower = header.to_lowercase();
    let needle = format!("{}=", name.to_lowercase());
    let idx = lower.find(&needle)?;
    let rest = header[idx + needle.len()..].trim();
    if let Some(stripped) = rest.strip_prefix('"') {
        stripped.split('"').next().map(str::to_string)
    } else {
        rest.split(';').next().map(|s| s.trim().to_string())
    }
}

fn parse_multipart(
    body: &str,
    boundary: &str,
    text_body: &mut String,
    html_body: &mut Option<String>,
    attachments: &mut Vec<Attachment>,
) {
    let delim = format!("--{}", boundary);
    for part in body.split(&delim).skip(1) {
        if part.starts_with("--") {
            break;
        }
        let trimmed = part.trim_start_matches('\n');
        let (h_block, b_block) = match trimmed.split_once("\n\n") {
            Some(pair) => pair,
            None => continue,
        };
        let headers = parse_headers(h_block);
        let ct = headers
            .get("content-type")
            .map(String::as_str)
            .unwrap_or("text/plain");
        let cd = headers
            .get("content-disposition")
            .map(String::as_str)
            .unwrap_or("");
        let enc = headers
            .get("content-transfer-encoding")
            .map(String::as_str)
            .unwrap_or("7bit");

        if let Some(nested) = extract_param(ct, "boundary") {
            parse_multipart(b_block, &nested, text_body, html_body, attachments);
            continue;
        }
        let decoded = decode_body(b_block.trim_end_matches('\n'), enc);
        let filename = extract_param(cd, "filename").or_else(|| extract_param(ct, "name"));
        if cd.to_lowercase().contains("attachment") || filename.is_some() {
            let fname = decode_rfc2047(filename.as_deref().unwrap_or("attachment.bin"));
            let mime = ct.split(';').next().unwrap_or("application/octet-stream").trim().to_string();
            attachments.push(Attachment {
                filename: fname,
                mime_type: mime,
                size_bytes: decoded.len(),
                data_base64: Some(base64::engine::general_purpose::STANDARD.encode(&decoded)),
            });
        } else if ct.to_lowercase().contains("text/html") {
            *html_body = Some(String::from_utf8_lossy(&decoded).into_owned());
        } else if ct.to_lowercase().contains("text/plain") && text_body.is_empty() {
            *text_body = String::from_utf8_lossy(&decoded).into_owned();
        }
    }
}

fn decode_body(body: &str, encoding: &str) -> Vec<u8> {
    match encoding.trim().to_lowercase().as_str() {
        "base64" => {
            let clean: String = body.chars().filter(|c| !c.is_whitespace()).collect();
            base64::engine::general_purpose::STANDARD
                .decode(clean.as_bytes())
                .unwrap_or_else(|_| body.as_bytes().to_vec())
        }
        "quoted-printable" => decode_quoted_printable(body, false),
        _ => body.as_bytes().to_vec(),
    }
}

pub fn decode_rfc2047(input: &str) -> String {
    let mut out = String::new();
    let mut rest = input;
    while let Some(start) = rest.find("=?") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("?=") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let token = &after[..end];
        let parts: Vec<&str> = token.splitn(3, '?').collect();
        if parts.len() == 3 {
            let enc = parts[1].to_ascii_uppercase();
            let payload = parts[2];
            let decoded = match enc.as_str() {
                "B" => base64::engine::general_purpose::STANDARD
                    .decode(payload.as_bytes())
                    .unwrap_or_else(|_| payload.as_bytes().to_vec()),
                "Q" => decode_quoted_printable(payload, true),
                _ => payload.as_bytes().to_vec(),
            };
            out.push_str(&String::from_utf8_lossy(&decoded));
        } else {
            out.push_str(&rest[start..start + 2 + end + 2]);
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

fn decode_quoted_printable(input: &str, underscore_is_space: bool) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
                continue;
            }
            if i + 2 < bytes.len() {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                    continue;
                }
            }
        }
        if underscore_is_space && bytes[i] == b'_' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn simple_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 14695981039346656037;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

// MARK: - Offline Mail Store

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailStore {
    pub accounts: Vec<AccountConfig>,
    pub messages: Vec<EmailMessage>,
}

impl MailStore {
    pub fn add_message(&mut self, msg: EmailMessage) {
        if !self.messages.iter().any(|m| m.message_id == msg.message_id && m.account_id == msg.account_id) {
            self.messages.insert(0, msg);
        }
    }

    pub fn unread_count(&self, mailbox: MailboxKind) -> usize {
        self.messages
            .iter()
            .filter(|m| !m.is_read && Self::matches_mailbox(m, mailbox))
            .count()
    }

    pub fn search(&self, mailbox: MailboxKind, query: &str) -> Vec<&EmailMessage> {
        let q = query.trim().to_lowercase();
        self.messages
            .iter()
            .filter(|m| Self::matches_mailbox(m, mailbox))
            .filter(|m| {
                q.is_empty()
                    || m.subject.to_lowercase().contains(&q)
                    || m.from.to_lowercase().contains(&q)
                    || m.to.to_lowercase().contains(&q)
                    || m.text_body.to_lowercase().contains(&q)
            })
            .collect()
    }

    fn matches_mailbox(m: &EmailMessage, mailbox: MailboxKind) -> bool {
        match mailbox {
            MailboxKind::Starred => m.is_starred && m.mailbox != MailboxKind::Trash,
            other => m.mailbox == other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cyrillic_rfc2047_and_multipart_attachment() {
        let raw = concat!(
            "From: =?UTF-8?B?0KHQtdGA0LPQtdC5?= <sergey@off42.app>\r\n",
            "To: team@off42.app\r\n",
            "Subject: =?UTF-8?B?0J7RgtGH0ZHRgiDQv9C+INC/0YDQvtC10LrRgtGD?=\r\n",
            "Message-ID: <m1@off42.app>\r\n",
            "Content-Type: multipart/mixed; boundary=\"bnd123\"\r\n\r\n",
            "--bnd123\r\n",
            "Content-Type: text/plain; charset=UTF-8\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n",
            "0J/RgNC40LLQtdGCLCDQutC+0LzQsNC90LTQsCE=\r\n",
            "--bnd123\r\n",
            "Content-Type: application/pdf; name=\"report.pdf\"\r\n",
            "Content-Disposition: attachment; filename=\"report.pdf\"\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n",
            "JVBERi0xLjQ=\r\n",
            "--bnd123--\r\n"
        );
        let msg = parse_eml(raw.as_bytes()).expect("parse");
        assert!(msg.from.contains("Сергей"));
        assert_eq!(msg.subject, "Отчёт по проекту");
        assert_eq!(msg.text_body, "Привет, команда!");
        assert_eq!(msg.attachments.len(), 1);
        assert_eq!(msg.attachments[0].filename, "report.pdf");
        assert_eq!(msg.attachments[0].size_bytes, 8);
    }

    #[test]
    fn compose_and_roundtrip_eml() {
        let msg = EmailMessage {
            id: "1".into(),
            account_id: "a1".into(),
            mailbox: MailboxKind::Outbox,
            uid: None,
            message_id: "<rt@off42.app>".into(),
            in_reply_to: None,
            from: "me@off42.app".into(),
            to: "you@off42.app".into(),
            cc: String::new(),
            subject: "Встреча завтра".into(),
            date_iso: "Fri, 18 Dec 2026 12:00:00 +0300".into(),
            text_body: "Подключайтесь по ссылке.".into(),
            html_body: None,
            attachments: vec![],
            is_read: true,
            is_starred: false,
        };
        let bytes = compose_eml(&msg);
        let parsed = parse_eml(&bytes).expect("roundtrip");
        assert_eq!(parsed.subject, "Встреча завтра");
        assert_eq!(parsed.text_body, "Подключайтесь по ссылке.");
    }

    #[test]
    fn store_search_and_unread_counts() {
        let mut store = MailStore::default();
        let mut m = parse_eml(b"From: alice@test.com\r\nSubject: Re: Budget Q4\r\nMessage-ID: <1@t>\r\n\r\nApproved").unwrap();
        m.is_starred = true;
        store.add_message(m);
        assert_eq!(store.unread_count(MailboxKind::Inbox), 1);
        assert_eq!(store.unread_count(MailboxKind::Starred), 1);
        assert_eq!(store.search(MailboxKind::Inbox, "budget").len(), 1);
        assert_eq!(store.messages[0].normalized_subject(), "budget q4");
    }
}
