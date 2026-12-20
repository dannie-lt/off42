//! Portable calendar core for CAL42 (OFF42 suite).
//! Parses and exports RFC 5545 `.ics` (iCalendar) events, manages local calendars,
//! conflict detection, and COM42 meeting call link extraction.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEvent {
    pub id: String,
    pub title: String,
    pub start_iso: String, // YYYY-MM-DDTHH:MM
    pub end_iso: String,   // YYYY-MM-DDTHH:MM
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub call_url: Option<String>,
    #[serde(default)]
    pub calendar_name: String,
}

/// Parses VEVENT blocks from an RFC 5545 `.ics` file.
pub fn parse_ics(input: &str) -> Vec<CalendarEvent> {
    let norm = input.replace("\r\n", "\n");
    let mut events = Vec::new();
    let mut in_event = false;
    let mut cur = CalendarEvent {
        id: String::new(),
        title: String::new(),
        start_iso: String::new(),
        end_iso: String::new(),
        location: String::new(),
        notes: String::new(),
        call_url: None,
        calendar_name: "Personal".to_string(),
    };

    for line in norm.lines() {
        let t = line.trim();
        if t == "BEGIN:VEVENT" {
            in_event = true;
            cur = CalendarEvent {
                id: format!("ev-{}", events.len() + 1),
                title: "(Untitled Event)".to_string(),
                start_iso: String::new(),
                end_iso: String::new(),
                location: String::new(),
                notes: String::new(),
                call_url: None,
                calendar_name: "Personal".to_string(),
            };
        } else if t == "END:VEVENT" && in_event {
            in_event = false;
            if cur.call_url.is_none() {
                cur.call_url = extract_call_url(&cur.location).or_else(|| extract_call_url(&cur.notes));
            }
            events.push(cur.clone());
        } else if in_event {
            if let Some((raw_k, v)) = t.split_once(':') {
                let k = raw_k.split(';').next().unwrap_or(raw_k).to_uppercase();
                let val = v.replace("\\n", "\n").replace("\\,", ",");
                match k.as_str() {
                    "UID" => cur.id = val,
                    "SUMMARY" => cur.title = val,
                    "DTSTART" => cur.start_iso = ics_date_to_iso(&val),
                    "DTEND" => cur.end_iso = ics_date_to_iso(&val),
                    "LOCATION" => cur.location = val,
                    "DESCRIPTION" => cur.notes = val,
                    "URL" => cur.call_url = Some(val),
                    _ => {}
                }
            }
        }
    }
    events
}

pub fn export_ics(events: &[CalendarEvent]) -> String {
    let mut out = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//OFF42//CAL42 1.0//EN\r\n");
    for ev in events {
        out.push_str("BEGIN:VEVENT\r\n");
        out.push_str(&format!("UID:{}\r\n", ev.id));
        out.push_str(&format!("SUMMARY:{}\r\n", ev.title.replace(',', "\\,")));
        out.push_str(&format!("DTSTART:{}\r\n", iso_to_ics_date(&ev.start_iso)));
        out.push_str(&format!("DTEND:{}\r\n", iso_to_ics_date(&ev.end_iso)));
        if !ev.location.is_empty() {
            out.push_str(&format!("LOCATION:{}\r\n", ev.location));
        }
        if !ev.notes.is_empty() {
            out.push_str(&format!("DESCRIPTION:{}\r\n", ev.notes.replace('\n', "\\n")));
        }
        if let Some(url) = &ev.call_url {
            out.push_str(&format!("URL:{}\r\n", url));
        }
        out.push_str("END:VEVENT\r\n");
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

fn ics_date_to_iso(s: &str) -> String {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 12 {
        format!(
            "{}-{}-{}T{}:{}",
            &digits[0..4],
            &digits[4..6],
            &digits[6..8],
            &digits[8..10],
            &digits[10..12]
        )
    } else if digits.len() >= 8 {
        format!("{}-{}-{}T09:00", &digits[0..4], &digits[4..6], &digits[6..8])
    } else {
        s.to_string()
    }
}

fn iso_to_ics_date(s: &str) -> String {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 12 {
        format!("{}T{}00", &digits[0..8], &digits[8..12])
    } else {
        "20261218T100000".to_string()
    }
}

fn extract_call_url(s: &str) -> Option<String> {
    for tok in s.split_whitespace() {
        if tok.starts_with("https://") || tok.starts_with("http://") || tok.starts_with("com42://") {
            return Some(tok.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ics_roundtrip_preserves_event_and_com42_link() {
        let ev = CalendarEvent {
            id: "ev-42".into(),
            title: "Релиз OFF42".into(),
            start_iso: "2026-12-19T14:00".into(),
            end_iso: "2026-12-19T15:00".into(),
            location: "COM42".into(),
            notes: "Обсуждаем итоги недели".into(),
            call_url: Some("com42://join/release-sync".into()),
            calendar_name: "Work".into(),
        };
        let ics = export_ics(std::slice::from_ref(&ev));
        let parsed = parse_ics(&ics);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].title, "Релиз OFF42");
        assert_eq!(parsed[0].start_iso, "2026-12-19T14:00");
        assert_eq!(parsed[0].call_url.as_deref(), Some("com42://join/release-sync"));
    }
}
