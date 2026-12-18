//! UniFFI mobile exports for EML42, COM42, CAL42 and NOT42 (iOS Swift + Android Kotlin).
use cal42_core::{export_ics, parse_ics, CalendarEvent};
use com42_core::{invite_url, parse_invite_slug};
use eml42_core::{compose_eml, parse_eml, EmailMessage, MailboxKind};
use not42_core::analyze_markdown;

#[uniffi::export]
pub fn eml_parse_json(bytes: Vec<u8>) -> Result<String, crate::Off42Error> {
    let msg = parse_eml(&bytes).map_err(|e| crate::Off42Error::Failed { message: e })?;
    serde_json::to_string(&msg).map_err(|e| crate::Off42Error::Failed { message: e.to_string() })
}

#[uniffi::export]
pub fn eml_compose_bytes(from: String, to: String, subject: String, body: String) -> Vec<u8> {
    let msg = EmailMessage {
        id: "eml-mobile".into(),
        account_id: "mobile".into(),
        mailbox: MailboxKind::Drafts,
        uid: None,
        message_id: "<mobile@off42.cc>".into(),
        in_reply_to: None,
        from,
        to,
        cc: String::new(),
        subject,
        date_iso: "2026-12-18T12:00:00Z".into(),
        text_body: body,
        html_body: None,
        attachments: Vec::new(),
        is_read: true,
        is_starred: false,
    };
    compose_eml(&msg)
}

#[uniffi::export]
pub fn com_make_invite_url(slug: String, audio_only: bool) -> String {
    let mut u = invite_url("https://com.off42.cc", &slug);
    if audio_only {
        u.push_str("?audioOnly=1");
    }
    u
}

#[uniffi::export]
pub fn com_extract_slug(input: String) -> Option<String> {
    parse_invite_slug(&input)
}

#[uniffi::export]
pub fn cal_parse_ics_json(ics: String) -> Result<String, crate::Off42Error> {
    let events = parse_ics(&ics);
    serde_json::to_string(&events).map_err(|e| crate::Off42Error::Failed { message: e.to_string() })
}

#[uniffi::export]
pub fn cal_export_ics_json(events_json: String) -> Result<String, crate::Off42Error> {
    let events: Vec<CalendarEvent> = serde_json::from_str(&events_json)
        .map_err(|e| crate::Off42Error::Failed { message: e.to_string() })?;
    Ok(export_ics(&events))
}

#[uniffi::export]
pub fn not_analyze_markdown_json(id: String, markdown: String) -> Result<String, crate::Off42Error> {
    let meta = analyze_markdown(&id, &markdown);
    serde_json::to_string(&meta).map_err(|e| crate::Off42Error::Failed { message: e.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_suite_exports_roundtrip() {
        let eml = eml_compose_bytes("a@off42.cc".into(), "b@off42.cc".into(), "Hi".into(), "Body".into());
        assert!(eml_parse_json(eml).unwrap().contains("\"subject\":\"Hi\""));

        let url = com_make_invite_url("room-42".into(), true);
        assert_eq!(url, "https://com.off42.cc/join/room-42?audioOnly=1");
        assert_eq!(com_extract_slug(url).as_deref(), Some("room-42"));

        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:1\r\nSUMMARY:Call\r\nDTSTART:20261220T100000\r\nDTEND:20261220T110000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let evs = cal_parse_ics_json(ics.into()).unwrap();
        assert!(evs.contains("Call"));
        assert!(cal_export_ics_json(evs).unwrap().contains("BEGIN:VEVENT"));

        let meta = not_analyze_markdown_json("n1".into(), "# Plan\n#work [[COM42]]\n- [ ] Test\n".into()).unwrap();
        assert!(meta.contains("COM42"));
    }
}
