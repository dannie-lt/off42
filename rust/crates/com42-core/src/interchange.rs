//! Chat export and import, scheduled-call invitations and chat file helpers (Mac `ComInterchange.swift`, iOS
//! `ComExchange.swift`): plain text, HTML and JSON exports of a conversation, JSON import, an iCalendar event with
//! the join link, reading the summary of a received invitation, and which OFF42 app opens a chat attachment.

use serde::{Deserialize, Serialize};

use crate::calllog::display_system_text;
use crate::links::invite_link;
use crate::model::{ChatMessage, Room, RoomKind};
use crate::util::{days_from_civil, html_escape, utc_parts};
use crate::ComError;

/// The `format` value of JSON exports.
pub const ARCHIVE_FORMAT: &str = "com42-chat";
pub const ARCHIVE_VERSION: i64 = 1;

/// Export settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportOptions {
    /// The relay base URL, for the room's invite link in the header.
    pub base_url: String,
    /// Language of call event texts (`en`, `ru`, …); they are translated from whatever language stored them.
    pub lang: String,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions { base_url: crate::links::DEFAULT_BASE_URL.into(), lang: "en".into() }
    }
}

fn header_link(room: &Room, opts: &ExportOptions) -> Option<String> {
    (room.kind != RoomKind::Saved).then(|| invite_link(&opts.base_url, &room.slug))
}

fn message_text(m: &ChatMessage, lang: &str) -> String {
    if m.is_system {
        return display_system_text(&m.body, lang);
    }
    if m.deleted {
        return "—".into();
    }
    let mut body = m.body.clone();
    if let Some(att) = m.attachment_name.as_deref().filter(|a| !a.is_empty()) {
        body = if body.is_empty() { format!("📎 {att}") } else { format!("{body}\n📎 {att}") };
    }
    if let Some(rp) = m.reply_preview.as_deref().filter(|r| !r.is_empty()) {
        body = format!("↩︎ {rp}\n{body}");
    }
    body
}

/// The chat as plain text (iOS format): the title, the invite link (not for Saved Messages), a blank line, then
/// `[time] Sender: text` lines; files, replies and call events are written out.
pub fn export_text(room: &Room, messages: &[ChatMessage], opts: &ExportOptions) -> String {
    let mut lines = vec![room.title.clone()];
    if let Some(l) = header_link(room, opts) {
        lines.push(l);
    }
    lines.push(String::new());
    for m in messages {
        let text = message_text(m, &opts.lang);
        if m.is_system {
            lines.push(format!("[{}] {}", m.timestamp_iso, text));
        } else {
            lines.push(format!("[{}] {}: {}", m.timestamp_iso, m.sender, text));
        }
    }
    lines.join("\n") + "\n"
}

/// The chat as a standalone HTML page (escaped; no scripts, no remote resources; `dir="auto"` per message so
/// right-to-left text shows correctly).
pub fn export_html(room: &Room, messages: &[ChatMessage], opts: &ExportOptions) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "<!doctype html>\n<html lang=\"{}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>{}</title><style>body{{font:15px/1.45 system-ui,-apple-system,'Segoe UI',Roboto,sans-serif;max-width:760px;margin:24px auto;padding:0 16px;color:#18212e}}\
h1{{font-size:22px;margin:0 0 4px}}.link{{color:#526071;font-size:13px;margin-bottom:20px}}.m{{margin:10px 0}}.t{{color:#7a8699;font-size:12px;margin-right:6px}}\
.s{{font-weight:600}}.sys{{color:#7a8699;font-style:italic}}.q{{border-left:3px solid #c9d2dd;padding-left:8px;color:#526071;font-size:13px}}\
.att{{color:#2f5fb3}}.b{{white-space:pre-wrap}}</style></head><body>\n",
        html_escape(&opts.lang),
        html_escape(&room.title)
    ));
    out.push_str(&format!("<h1 dir=\"auto\">{}</h1>\n", html_escape(&room.title)));
    if let Some(l) = header_link(room, opts) {
        out.push_str(&format!("<div class=\"link\">{}</div>\n", html_escape(&l)));
    }
    for m in messages {
        if m.is_system {
            out.push_str(&format!(
                "<div class=\"m sys\" dir=\"auto\"><span class=\"t\">{}</span>{}</div>\n",
                html_escape(&m.timestamp_iso),
                html_escape(&display_system_text(&m.body, &opts.lang))
            ));
            continue;
        }
        out.push_str(&format!(
            "<div class=\"m\" dir=\"auto\"><span class=\"t\">{}</span><span class=\"s\">{}</span>",
            html_escape(&m.timestamp_iso),
            html_escape(&m.sender)
        ));
        if let Some(rp) = m.reply_preview.as_deref().filter(|r| !r.is_empty()) {
            out.push_str(&format!("<div class=\"q\">{}</div>", html_escape(rp)));
        }
        if m.deleted {
            out.push_str("<div class=\"b sys\">—</div>");
        } else {
            if !m.body.is_empty() {
                out.push_str(&format!("<div class=\"b\">{}</div>", html_escape(&m.body)));
            }
            if let Some(att) = m.attachment_name.as_deref().filter(|a| !a.is_empty()) {
                out.push_str(&format!("<div class=\"att\">📎 {}</div>", html_escape(att)));
            }
            if !m.reactions.is_empty() {
                let r: Vec<String> =
                    m.reactions.iter().map(|r| format!("{} {}", html_escape(&r.emoji), r.actors.len())).collect();
                out.push_str(&format!("<div class=\"t\">{}</div>", r.join(" · ")));
            }
        }
        out.push_str("</div>\n");
    }
    out.push_str("</body></html>\n");
    out
}

/// A room and its messages as exchanged in JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatArchive {
    pub room: Room,
    pub messages: Vec<ChatMessage>,
}

#[derive(Serialize, Deserialize)]
struct ArchiveFile {
    format: String,
    version: i64,
    room: Room,
    messages: Vec<ChatMessage>,
}

/// The chat as JSON (`{"format":"com42-chat","version":1,"room":…,"messages":[…]}`, the comstore.json shapes).
/// The organiser token and local file paths are left out.
pub fn export_json(room: &Room, messages: &[ChatMessage]) -> String {
    let mut room = room.clone();
    room.host_token = None;
    room.unread_count = 0;
    let messages = messages
        .iter()
        .map(|m| {
            let mut m = m.clone();
            m.local_file_path = None;
            m
        })
        .collect();
    serde_json::to_string_pretty(&ArchiveFile {
        format: ARCHIVE_FORMAT.into(),
        version: ARCHIVE_VERSION,
        room,
        messages,
    })
    .expect("chat archive serializes")
}

/// Reads an `export_json` file; add it with `ComStore::import_archive`.
pub fn import_json(text: &str) -> Result<ChatArchive, ComError> {
    let f: ArchiveFile = serde_json::from_str(text).map_err(|e| ComError::Json(format!("chat archive: {e}")))?;
    if f.format != ARCHIVE_FORMAT {
        return Err(ComError::InvalidInput(format!("not a COM42 chat archive ({})", f.format)));
    }
    if f.version > ARCHIVE_VERSION {
        return Err(ComError::InvalidInput(format!("chat archive version {} is newer than this app", f.version)));
    }
    Ok(ChatArchive { room: f.room, messages: f.messages })
}

/// A file name made from a title: no path or reserved characters, at most 80 characters, `COM42` if empty.
pub fn safe_file_name(title: &str) -> String {
    let cleaned: String = title.chars().map(|c| if "/\\:?%*|\"<>\n\r\t".contains(c) { ' ' } else { c }).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "COM42".into()
    } else {
        trimmed.chars().take(80).collect::<String>().trim_end().to_string()
    }
}

// MARK: Scheduled calls

/// A calendar event for a call (Mac `ComCallEventDraft`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallEventDraft {
    pub title: String,
    /// Start, seconds since the epoch.
    pub start: i64,
    pub minutes: i64,
    /// The invite link (event URL and first line of the notes).
    pub link: String,
    /// Notes text; `{link}` is replaced with the link. Default English "Join the COM42 call: {link}".
    pub notes_template: String,
}

impl CallEventDraft {
    /// The Mac default: the next full hour, 30 minutes, title "Call: <room>".
    pub fn for_room(room: &Room, base_url: &str, now_secs: i64) -> CallEventDraft {
        let next_hour = (now_secs / 3600 + 1) * 3600;
        CallEventDraft {
            title: format!("Call: {}", room.title),
            start: next_hour,
            minutes: 30,
            link: invite_link(base_url, &room.slug),
            notes_template: "Join the COM42 call: {link}".into(),
        }
    }

    pub fn end(&self) -> i64 {
        self.start + self.minutes * 60
    }

    pub fn notes(&self) -> String {
        self.notes_template.replace("{link}", &self.link)
    }
}

fn ics_time(secs: i64) -> String {
    let (y, mo, d, h, mi, s) = utc_parts(secs);
    format!("{y:04}{mo:02}{d:02}T{h:02}{mi:02}{s:02}Z")
}

fn ics_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace("\r\n", "\\n").replace('\n', "\\n")
}

/// Folds a content line at 75 octets (RFC 5545 §3.1) without splitting UTF-8 sequences.
fn ics_fold(line: &str) -> String {
    let mut out = String::new();
    let mut len = 0;
    for c in line.chars() {
        let n = c.len_utf8();
        if len + n > 75 {
            out.push_str("\r\n ");
            len = 1;
        }
        out.push(c);
        len += n;
    }
    out
}

/// An iCalendar file with the call: the join link as URL and in the notes, location COM42, a 10-minute alert.
/// `uid` must be unique (e.g. a new message id); `stamp_secs` is the creation time.
pub fn call_event_ics(d: &CallEventDraft, uid: &str, stamp_secs: i64) -> String {
    let lines = [
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".into(),
        "PRODID:-//OFF42//COM42//EN".into(),
        "CALSCALE:GREGORIAN".into(),
        "METHOD:PUBLISH".into(),
        "BEGIN:VEVENT".into(),
        format!("UID:{}", ics_escape(uid)),
        format!("DTSTAMP:{}", ics_time(stamp_secs)),
        format!("DTSTART:{}", ics_time(d.start)),
        format!("DTEND:{}", ics_time(d.end())),
        format!("SUMMARY:{}", ics_escape(&d.title)),
        "LOCATION:COM42".into(),
        format!("URL:{}", d.link),
        format!("DESCRIPTION:{}", ics_escape(&d.notes())),
        "BEGIN:VALARM".into(),
        "ACTION:DISPLAY".into(),
        format!("DESCRIPTION:{}", ics_escape(&d.title)),
        "TRIGGER:-PT10M".into(),
        "END:VALARM".into(),
        "END:VEVENT".into(),
        "END:VCALENDAR".into(),
    ];
    lines.iter().map(|l| ics_fold(l)).collect::<Vec<_>>().join("\r\n") + "\r\n"
}

/// The fields of an invitation a chat card shows (iOS `ComICSSummary`), plus a COM42 join link found anywhere in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IcsSummary {
    pub title: Option<String>,
    /// Seconds since the epoch. Floating and TZID times are read as UTC.
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub url: Option<String>,
    pub join_link: Option<String>,
}

fn ics_date(v: &str) -> Option<i64> {
    let v = v.trim();
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    let date = v.get(0..8).filter(|s| digits(s))?;
    let (y, m, d) = (date[0..4].parse::<i64>().ok()?, date[4..6].parse::<u32>().ok()?, date[6..8].parse::<u32>().ok()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut secs = days_from_civil(y, m, d) * 86_400;
    if v.len() >= 15 && &v[8..9] == "T" {
        let t = v.get(9..15).filter(|s| digits(s))?;
        secs +=
            t[0..2].parse::<i64>().ok()? * 3600 + t[2..4].parse::<i64>().ok()? * 60 + t[4..6].parse::<i64>().ok()?;
    } else if v.len() != 8 {
        return None;
    }
    Some(secs)
}

/// Reads the first event's title, start, end and URL. `None` if there is neither a title nor a start.
pub fn parse_ics_summary(text: &str) -> Option<IcsSummary> {
    let unfolded = text.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    let mut out = IcsSummary::default();
    for raw in unfolded.lines() {
        let line = raw.trim();
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let key = name.split(';').next().unwrap_or("").to_ascii_uppercase();
        match key.as_str() {
            "SUMMARY" if out.title.is_none() => {
                out.title =
                    Some(value.replace("\\,", ",").replace("\\;", ";").replace("\\n", "\n").replace("\\\\", "\\"))
            }
            "DTSTART" if out.start.is_none() => out.start = ics_date(value),
            "DTEND" if out.end.is_none() => out.end = ics_date(value),
            "URL" if out.url.is_none() => out.url = Some(value.to_string()),
            _ => {}
        }
    }
    out.join_link = crate::links::join_link_in_text(text);
    (out.title.is_some() || out.start.is_some()).then_some(out)
}

/// Which OFF42 app opens an attachment with this extension (chat file cards): `DOC42`, `XLS42`, `PPT42`, `PDF42`,
/// `IMG42`, `CAL42` or `EML42`.
pub fn off42_app_for_extension(ext: &str) -> Option<String> {
    let app = match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
        "doc" | "docx" | "odt" | "rtf" | "md" | "txt" | "pages" => "DOC42",
        "xls" | "xlsx" | "ods" | "csv" | "tsv" | "numbers" => "XLS42",
        "ppt" | "pptx" | "odp" | "key" => "PPT42",
        "pdf" => "PDF42",
        "png" | "jpg" | "jpeg" | "heic" | "gif" | "tif" | "tiff" | "webp" | "bmp" => "IMG42",
        "ics" => "CAL42",
        "eml" => "EML42",
        _ => return None,
    };
    Some(app.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DeliveryStatus, Reaction};

    fn room(kind: RoomKind) -> Room {
        Room {
            id: "room-team-42".into(),
            slug: "team-42".into(),
            title: "Команда".into(),
            kind,
            participants: vec![],
            host_token: Some("secret".into()),
            peer_user_id: None,
            last_message_preview: None,
            last_message_time: None,
            unread_count: 3,
        }
    }

    fn msg(id: &str, sender: &str, body: &str, t: &str) -> ChatMessage {
        ChatMessage {
            id: id.into(),
            room_id: "room-team-42".into(),
            sender: sender.into(),
            sender_id: None,
            body: body.into(),
            timestamp_iso: t.into(),
            created_at_ms: None,
            is_system: false,
            reply_to_id: None,
            reply_preview: None,
            attachment_name: None,
            file_id: None,
            file_size: None,
            local_file_path: Some("/x/y".into()),
            delivery_status: Some(DeliveryStatus::Read),
            reactions: vec![],
            deleted: false,
            received_at_ms: 0,
        }
    }

    fn sample() -> Vec<ChatMessage> {
        let mut a = msg("1", "Irina", "Привет!\nВторая строка", "10:00");
        a.reactions = vec![Reaction { emoji: "👍".into(), actors: vec!["Max".into()] }];
        let mut b = msg("2", "Max", "", "10:01");
        b.attachment_name = Some("Contract.docx".into());
        b.reply_preview = Some("Irina: Привет!".into());
        let mut c = msg("3", "COM42", "Пропущенный голосовой звонок", "10:02");
        c.is_system = true;
        let d = msg("4", "Eve", "<script>alert(1)</script>", "10:03");
        vec![a, b, c, d]
    }

    #[test]
    fn text_export_matches_ios_layout() {
        let t = export_text(&room(RoomKind::Meeting), &sample(), &ExportOptions::default());
        assert!(
            t.starts_with("Команда\nhttps://com.off42.cc/join/team-42\n\n[10:00] Irina: Привет!\nВторая строка\n"),
            "{t}"
        );
        assert!(t.contains("[10:01] Max: ↩︎ Irina: Привет!\n📎 Contract.docx"));
        assert!(t.contains("[10:02] Missed voice call\n"), "call events in the export language");
        let saved =
            export_text(&room(RoomKind::Saved), &[], &ExportOptions { lang: "ru".into(), ..Default::default() });
        assert_eq!(saved, "Команда\n\n");
    }

    #[test]
    fn html_export_escapes_everything() {
        let h = export_html(
            &room(RoomKind::Channel),
            &sample(),
            &ExportOptions { lang: "de".into(), ..Default::default() },
        );
        assert!(h.contains("&lt;script&gt;alert(1)&lt;/script&gt;") && !h.contains("<script>"));
        assert!(h.contains("Verpasster Sprachanruf") && h.contains("📎 Contract.docx") && h.contains("👍 1"));
        assert!(h.starts_with("<!doctype html>") && h.contains("lang=\"de\""));
    }

    #[test]
    fn json_round_trip_drops_secrets_and_paths() {
        let j = export_json(&room(RoomKind::Meeting), &sample());
        assert!(!j.contains("secret") && !j.contains("/x/y"));
        let a = import_json(&j).unwrap();
        assert_eq!(a.messages.len(), 4);
        assert_eq!(a.room.slug, "team-42");
        assert_eq!(a.messages[0].reactions[0].emoji, "👍");
        assert!(import_json(r#"{"format":"other","version":1,"room":{},"messages":[]}"#).is_err());
        let newer = j.replace("\"version\": 1", "\"version\": 9");
        assert!(matches!(import_json(&newer), Err(ComError::InvalidInput(_))));
    }

    #[test]
    fn import_into_store_skips_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = crate::ComStore::open(dir.path()).unwrap();
        let a = import_json(&export_json(&room(RoomKind::Meeting), &sample())).unwrap();
        assert_eq!(s.import_archive(a.clone()).unwrap(), 4);
        assert_eq!(s.import_archive(a).unwrap(), 0);
        let r = s.room_by_slug("team-42").unwrap();
        assert!(r.host_token.is_none());
        assert_eq!(r.last_message_preview.as_deref(), Some("<script>alert(1)</script>"));
    }

    #[test]
    fn call_invitation_round_trip() {
        let r = room(RoomKind::Meeting);
        let d = CallEventDraft::for_room(&r, "https://com.off42.cc", 1_800_000_100);
        assert_eq!((d.start, d.minutes), (1_800_003_600, 30));
        let ics = call_event_ics(&d, "uid-1", 1_800_000_100);
        assert!(ics.contains("DTSTART:20270115T090000Z\r\n") && ics.contains("DTEND:20270115T093000Z\r\n"));
        assert!(ics.contains("URL:https://com.off42.cc/join/team-42") && ics.contains("TRIGGER:-PT10M"));
        assert!(ics.lines().all(|l| l.len() <= 75), "folded at 75 octets");
        let s = parse_ics_summary(&ics).unwrap();
        assert_eq!(s.title.as_deref(), Some("Call: Команда"));
        assert_eq!((s.start, s.end), (Some(d.start), Some(d.end())));
        assert_eq!(s.join_link.as_deref(), Some("https://com.off42.cc/join/team-42"));
        assert_eq!(
            parse_ics_summary("BEGIN:VEVENT\nDTSTART;VALUE=DATE:20261220\nEND:VEVENT").unwrap().start,
            Some(days_from_civil(2026, 12, 20) * 86_400)
        );
        assert!(parse_ics_summary("hello").is_none());
    }

    #[test]
    fn helpers() {
        assert_eq!(safe_file_name("a/b:c?"), "a b c");
        assert_eq!(safe_file_name("  "), "COM42");
        assert_eq!(off42_app_for_extension(".XLSX").as_deref(), Some("XLS42"));
        assert_eq!(off42_app_for_extension("zip"), None);
    }
}
