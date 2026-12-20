//! `.eml` (one RFC 5322 message) and `.mbox` (mboxrd, as Apple Mail, Thunderbird and Google Takeout write it)
//! import and export — the same rules as the Mac app's `MboxCodec`.

use serde::{Deserialize, Serialize};

use crate::builder::{build_message, BuildOptions, Draft};
use crate::date::format_asctime;
use crate::model::Message;
use crate::Result;

/// One message of an mbox to write.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MboxEntry {
    /// The raw message.
    pub raw: Vec<u8>,
    /// Envelope sender for the `From_` line (`MAILER-DAEMON` when empty).
    pub sender: String,
    /// Unix seconds for the `From_` line.
    pub date: i64,
}

impl MboxEntry {
    /// Entry for raw bytes, taking the sender and date from the headers.
    pub fn from_raw(raw: Vec<u8>) -> MboxEntry {
        let m = Message::parse(&raw);
        MboxEntry { sender: m.from.first().map(|a| a.email.clone()).unwrap_or_default(), date: m.date, raw }
    }
}

/// Splits an mbox into raw messages (LF line ends). A message starts at a `From ` line after a blank line (or at
/// the start); `>From ` lines with any number of `>` lose one `>` (mboxrd). CRLF files are accepted.
pub fn split_mbox(data: &[u8]) -> Vec<Vec<u8>> {
    let mut messages = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    let mut started = false;
    let mut prev_blank = true;
    let mut lines: Vec<&[u8]> = data.split(|&c| c == b'\n').collect();
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let trim = |mut d: Vec<u8>| {
        if d.ends_with(b"\n\n") {
            d.pop();
        }
        d
    };
    for line in lines {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let is_from = line.starts_with(b"From ");
        if is_from && (prev_blank || !started) {
            if started {
                messages.push(trim(std::mem::take(&mut cur)));
            }
            started = true;
            prev_blank = false;
            continue;
        }
        if !started {
            continue;
        }
        let quotes = line.iter().take_while(|&&c| c == b'>').count();
        if quotes > 0 && line[quotes..].starts_with(b"From ") {
            cur.extend_from_slice(&line[1..]);
        } else {
            cur.extend_from_slice(line);
        }
        cur.push(b'\n');
        prev_blank = line.is_empty();
    }
    if started {
        messages.push(trim(cur));
    }
    messages.retain(|m| !m.is_empty());
    messages
}

/// Joins messages into an mboxrd file (LF line ends, `From sender asctime` separators, `From ` lines quoted with
/// one more `>`).
pub fn join_mbox(entries: &[MboxEntry]) -> Vec<u8> {
    let mut out = Vec::new();
    for e in entries {
        let sender: String = e.sender.chars().filter(|c| !c.is_whitespace()).collect();
        let sender = if sender.is_empty() { "MAILER-DAEMON".to_string() } else { sender };
        out.extend_from_slice(format!("From {sender} {}\n", format_asctime(e.date)).as_bytes());
        let mut lines: Vec<&[u8]> = e.raw.split(|&c| c == b'\n').collect();
        if lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        for line in lines {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            let quotes = line.iter().take_while(|&&c| c == b'>').count();
            if line[quotes..].starts_with(b"From ") {
                out.push(b'>');
            }
            out.extend_from_slice(line);
            out.push(b'\n');
        }
        if !out.ends_with(b"\n") {
            out.push(b'\n');
        }
        out.push(b'\n');
    }
    out
}

/// RFC 5322 bytes for a message that has no raw form (built from its fields, keeping its Message-ID and date;
/// the Bcc header is kept). Messages from a store export their original bytes instead
/// ([`crate::MailStore::raw_message`]).
pub fn message_to_eml(m: &Message) -> Result<Vec<u8>> {
    let draft = Draft {
        from: m.from.first().cloned().unwrap_or_default(),
        to: m.to.clone(),
        cc: m.cc.clone(),
        bcc: m.bcc.clone(),
        reply_to: m.reply_to.clone(),
        subject: m.subject.clone(),
        text_body: m.text_body.clone(),
        html_body: m.html_body.clone(),
        attachments: m.attachments.clone(),
        in_reply_to: m.in_reply_to.clone(),
        references: m.references.clone(),
        extra_headers: Vec::new(),
    };
    let opts = BuildOptions {
        now_unix: m.date,
        tz_offset_minutes: 0,
        message_id: if m.message_id.is_empty() { None } else { Some(m.message_id.clone()) },
        keep_bcc_header: true,
    };
    Ok(build_message(&draft, &opts)?.raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The Mac app's MailInterchangeSelfTest fixtures.
    const A: &str = "From: Irina <irina@example.com>\r\nSubject: Test\r\n\r\nFrom the start of a line.\r\n>From quoted already\r\n>>From twice\r\nFromage is not a separator\r\n";
    const B: &str = "From: Max <max@example.com>\nSubject: =?UTF-8?B?0J/RgNC40LLQtdGC?=\n\nПривет!\n\nFrom here too\n";

    fn mbox() -> Vec<u8> {
        join_mbox(&[
            MboxEntry { raw: A.as_bytes().to_vec(), sender: "irina@example.com".into(), date: 1_800_000_000 },
            MboxEntry { raw: B.as_bytes().to_vec(), sender: "max@example.com".into(), date: 1_800_000_100 },
        ])
    }

    #[test]
    fn mboxrd_escaping() {
        let text = String::from_utf8(mbox()).unwrap();
        assert!(text.starts_with("From irina@example.com Fri Jan 15 08:00:00 2027\n"));
        assert!(text.contains("\n>From the start"));
        assert!(text.contains("\n>>From quoted"));
        assert!(text.contains("\n>>>From twice"));
        assert!(text.contains("\nFromage is"));
        assert!(text.contains("\n>From here too"));
    }

    #[test]
    fn split_restores_messages() {
        let parts = split_mbox(&mbox());
        assert_eq!(parts.len(), 2);
        assert_eq!(String::from_utf8(parts[0].clone()).unwrap(), A.replace("\r\n", "\n"));
        assert_eq!(String::from_utf8(parts[1].clone()).unwrap(), B);
        let parsed: Vec<Message> = parts.iter().map(|p| Message::parse(p)).collect();
        assert_eq!(parsed[1].subject, "Привет");
        assert!(parsed[1].text_body.contains("From here too"));
        let crlf = String::from_utf8(mbox()).unwrap().replace('\n', "\r\n");
        assert_eq!(split_mbox(crlf.as_bytes()).len(), 2);
        assert!(split_mbox(b"").is_empty());
        assert!(split_mbox(b"no from line\n").is_empty());
    }

    #[test]
    fn eml_from_fields() {
        let m = Message::parse(A.as_bytes());
        let raw = message_to_eml(&m).unwrap();
        let back = Message::parse(&raw);
        assert_eq!(back.subject, "Test");
        assert_eq!(back.from, m.from);
        assert_eq!(back.text_body.replace("\r\n", "\n"), m.text_body.replace("\r\n", "\n"));
        let e = MboxEntry::from_raw(raw);
        assert_eq!(e.sender, "irina@example.com");
    }
}
