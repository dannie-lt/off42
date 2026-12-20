//! COM42 call links in events, as the Mac and iOS apps write them.
//!
//! An event's call is its `URL` (`Event::url`): `https://com.off42.cc/join/<room>` or `com42://join/<room>`. Other
//! calendars get the link in the notes as a `COM42: <link>` line (and, where they cannot hold participants, a
//! `Participants: a; b` line); [`split_notes`] reads those lines back.

/// The first COM42 link in a text (`com42://…`, or an http(s) address on a com42/off42 host with `/join/`).
pub fn call_link_in(text: &str) -> Option<String> {
    text.split(|c: char| c.is_whitespace() || c == '<' || c == '>' || c == '"')
        .map(|t| t.trim_end_matches(['.', ',', ';', ')', '>', '"', '\'']))
        .find(|t| {
            let l = t.to_ascii_lowercase();
            (l.starts_with("com42://") && l.len() > 8)
                || ((l.starts_with("https://") || l.starts_with("http://"))
                    && (l.contains("com42") || l.contains("off42"))
                    && l.contains("/join/"))
        })
        .map(str::to_string)
}

/// The room code of a COM42 link (web or app form); `None` for other addresses.
pub fn com42_room(link: &str) -> Option<String> {
    let l = link.trim();
    let rest = if let Some(r) = l.strip_prefix("com42://") {
        r
    } else {
        let r = l
            .strip_prefix("https://com.off42.cc/")
            .or_else(|| l.strip_prefix("http://com.off42.cc/"))?;
        if !r.starts_with("join/") {
            return None;
        }
        r
    };
    let path: Vec<&str> = rest
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .split('/')
        .filter(|p| !p.is_empty())
        .collect();
    match path.as_slice() {
        ["join", room, ..] => Some((*room).to_string()),
        [.., last] => Some((*last).to_string()),
        [] => None,
    }
}

/// Addresses to open for a call: the app link first, then the web link; other addresses as they are.
pub fn call_targets(link: &str) -> Vec<String> {
    match com42_room(link) {
        Some(room) => vec![
            format!("com42://join/{room}"),
            format!("https://com.off42.cc/join/{room}"),
        ],
        None if link.trim().is_empty() => vec![],
        None => vec![link.trim().to_string()],
    }
}

/// A new call link named after the event title ("Add COM42 call"), as on the Mac and iOS.
pub fn new_call_link(title: &str) -> String {
    let slug: String = title
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(24)
        .collect();
    let code = if slug.is_empty() {
        format!("meet-{}", 1000 + crate::random_u32() % 9000)
    } else {
        slug
    };
    format!("https://com.off42.cc/join/{code}")
}

/// Notes for calendars that keep only text: the user's notes, then `COM42: <link>` and `Participants: …`.
pub fn compose_notes(notes: &str, call: &str, attendees: &[String]) -> String {
    let mut lines = Vec::new();
    let link = call.trim();
    if !link.is_empty() {
        lines.push(format!("COM42: {link}"));
    }
    if !attendees.is_empty() {
        lines.push(format!("Participants: {}", attendees.join("; ")));
    }
    let body = notes.trim();
    if lines.is_empty() {
        return body.to_string();
    }
    if body.is_empty() {
        lines.join("\n")
    } else {
        format!("{body}\n\n{}", lines.join("\n"))
    }
}

/// Notes without the trailer lines, and what they held.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SplitNotes {
    pub notes: String,
    /// "" when the notes have no call.
    pub call: String,
    pub attendees: Vec<String>,
}

/// Reverse of [`compose_notes`]; a COM42 link anywhere in the notes counts as the call.
pub fn split_notes(text: &str) -> SplitNotes {
    let mut call = String::new();
    let mut attendees = Vec::new();
    let mut kept = Vec::new();
    for line in text.split('\n') {
        let t = line.trim();
        if let Some(c) = t.strip_prefix("COM42: ") {
            call = c.trim().to_string();
        } else if let Some(p) = t.strip_prefix("Participants: ") {
            attendees = p
                .split(';')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        } else {
            kept.push(line);
        }
    }
    if call.is_empty() {
        call = call_link_in(text)
            .filter(|l| com42_room(l).is_some())
            .unwrap_or_default();
    }
    SplitNotes {
        notes: kept.join("\n").trim().to_string(),
        call,
        attendees,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        assert_eq!(
            call_link_in("Join: <https://com.off42.cc/join/abc>.").as_deref(),
            Some("https://com.off42.cc/join/abc")
        );
        assert_eq!(
            call_link_in("see com42://join/x, ok").as_deref(),
            Some("com42://join/x")
        );
        assert_eq!(call_link_in("https://example.com/join/x"), None);
        assert_eq!(com42_room("com42://join/daily").as_deref(), Some("daily"));
        assert_eq!(
            com42_room("https://com.off42.cc/join/r1?x=1").as_deref(),
            Some("r1")
        );
        assert_eq!(com42_room("https://zoom.us/j/1"), None);
        assert_eq!(
            call_targets("https://com.off42.cc/join/r1"),
            vec!["com42://join/r1", "https://com.off42.cc/join/r1"]
        );
        assert_eq!(
            new_call_link("Team Sync!"),
            "https://com.off42.cc/join/teamsync"
        );
        assert!(new_call_link("Встреча").starts_with("https://com.off42.cc/join/meet-"));
    }

    #[test]
    fn notes_round_trip() {
        let n = compose_notes(
            "Agenda",
            "com42://join/r",
            &["Ann <a@x.org>".into(), "Bob".into()],
        );
        assert_eq!(
            n,
            "Agenda\n\nCOM42: com42://join/r\nParticipants: Ann <a@x.org>; Bob"
        );
        let s = split_notes(&n);
        assert_eq!(s.notes, "Agenda");
        assert_eq!(s.call, "com42://join/r");
        assert_eq!(s.attendees, vec!["Ann <a@x.org>", "Bob"]);
    }
}
