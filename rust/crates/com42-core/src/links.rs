//! Room names and links: new call slugs, host keys, invite links (`https://com.off42.cc/join/<slug>`), the
//! `com42://join/<slug>` deep link, parsing any of those back to a slug, and the relay's call page URL.

use crate::model::Room;
use crate::util::{percent_encode, random_below, random_hex};

/// The public relay and call page (server/com42-relay).
pub const DEFAULT_BASE_URL: &str = "https://com.off42.cc";
/// The custom URL scheme the Apple apps register (`com42://join/<slug>`).
pub const DEEP_LINK_SCHEME: &str = "com42";

/// Characters of a quick-call code: no `i l o 0 1`, as on Mac and iOS (`createQuickMeeting`).
const CALL_CODE_ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";

/// A new random call room slug `call-xxxxxx` (6 characters from a 31-letter alphabet, ~887 million names).
pub fn new_call_slug() -> String {
    let code: String =
        (0..6).map(|_| CALL_CODE_ALPHABET[random_below(CALL_CODE_ALPHABET.len() as u32) as usize] as char).collect();
    format!("call-{code}")
}

/// A new organiser host key (stored as `Room::host_token`; the relay keeps only its SHA-256): 32 lowercase hex characters (Swift: UUID without dashes, lowercased).
pub fn new_host_token() -> String {
    random_hex(16)
}

/// A new relay file id: 32 lowercase hex characters, as Mac and iOS.
pub fn new_file_id() -> String {
    random_hex(16)
}

/// A new message id (an uppercase UUID, as Swift's `UUID().uuidString`).
pub fn new_message_id() -> String {
    crate::util::new_uuid()
}

/// The store id of the room with this slug.
pub fn room_id_for_slug(slug: &str) -> String {
    format!("room-{slug}")
}

fn slug_chars(raw: &str) -> String {
    raw.chars().flat_map(|c| c.to_lowercase()).filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect()
}

/// Lowercases and keeps letters, digits, `-` and `_` (Swift `sanitizeSlug`). An empty result becomes a random
/// `room-NNNN`.
pub fn sanitize_slug(raw: &str) -> String {
    let clean = slug_chars(raw);
    if clean.is_empty() {
        format!("room-{}", 1000 + random_below(9000))
    } else {
        clean
    }
}

/// The name the relay itself uses for a slug: ASCII `a-z 0-9 _ -` only (server/com42-relay `/api/room/<slug>/…`).
pub fn relay_slug(raw: &str) -> String {
    raw.to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-' || *c == '_')
        .collect()
}

/// The slug of a direct chat between two Dannie IDs: `dm-<a>-<b>` with the ids sorted, the same on both sides.
pub fn direct_slug(my_user_id: &str, peer_user_id: &str) -> String {
    let (a, b) = if my_user_id <= peer_user_id { (my_user_id, peer_user_id) } else { (peer_user_id, my_user_id) };
    format!("dm-{a}-{b}")
}

/// The Saved Messages slug: `saved-<userId>`, or `saved-local` when signed out.
pub fn saved_slug(my_user_id: &str) -> String {
    if my_user_id.is_empty() {
        "saved-local".to_string()
    } else {
        format!("saved-{my_user_id}")
    }
}

/// `<base>/join/<slug>`, the invite link people share (opens the call page in any browser).
pub fn invite_link(base_url: &str, slug: &str) -> String {
    format!("{}/join/{}", base_url.trim_end_matches('/'), slug)
}

/// `com42://join/<slug>`, the deep link the Apple apps open directly.
pub fn deep_link(slug: &str) -> String {
    format!("{DEEP_LINK_SCHEME}://join/{slug}")
}

/// The room slug of an invitation: `https://<any host>/join/<slug>[?…][#…]`, `com42://join/<slug>`, `com42://<slug>`
/// or a bare slug (Swift `parseInviteSlug`). Returns `None` when nothing usable remains.
pub fn parse_invite_slug(input: &str) -> Option<String> {
    let t = input.trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_lowercase();
    let candidate: &str = if let Some(pos) = t.rfind("/join/") {
        &t[pos + "/join/".len()..]
    } else if lower.starts_with("com42://") {
        let rest = &t["com42://".len()..];
        rest.strip_prefix("join/").unwrap_or(rest)
    } else {
        t
    };
    let no_query = candidate.split(['?', '#']).next().unwrap_or(candidate);
    let no_query = no_query.trim_end_matches('/');
    let slug = slug_chars(no_query);
    if slug.is_empty() {
        None
    } else {
        Some(slug)
    }
}

/// The first meeting link in a message body (`https://…/join/…` or `com42://…/join/…`); chats show it as a card.
pub fn meeting_link_in(body: &str) -> Option<String> {
    body.split([' ', '\n'])
        .find(|w| (w.starts_with("https://") || w.starts_with("com42://")) && w.contains("/join/"))
        .map(str::to_string)
}

/// The first COM42 call link anywhere in free text such as an iCalendar invitation (URL, LOCATION, DESCRIPTION),
/// with iCalendar line folding and escapes undone.
pub fn join_link_in_text(text: &str) -> Option<String> {
    let unfolded = text.replace("\r\n", "\n").replace("\n ", "").replace("\\n", " ").replace("\\,", ",");
    for word in unfolded.split(|c: char| c.is_whitespace() || "\"<>;,".contains(c)) {
        let start = word.find("https://").or_else(|| word.find("com42://"));
        let Some(start) = start else { continue };
        let w = &word[start..];
        if (w.contains("/join/") || w.starts_with("com42://")) && parse_invite_slug(w).is_some() {
            return Some(w.to_string());
        }
    }
    None
}

/// Options of the relay's call page (web/com42-guest), as Mac `CallWebView` and iOS `ComCallWeb` load it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallPageOptions {
    /// The name other people see (`name`).
    pub display_name: String,
    /// Voice only (`audioOnly=1`).
    pub audio_only: bool,
    /// Whom this device is calling, shown while it rings (`callingName`).
    pub calling_name: Option<String>,
    /// Join at once without the lobby (`autojoin=1`). Mac and iOS always set it.
    pub autojoin: bool,
    /// A room token for this room (`#rt=`, from `RelayClient::call_page_credentials` or `POST …/token`), so the page
    /// is the same member as the app: the account's room token when signed in. Never the account access token.
    pub room_token: Option<String>,
}

/// The call page URL for a room: `<base>/join/<slug>?autojoin=1&name=…[&audioOnly=1][&callingName=…][#hk=…&rt=…]`.
///
/// The fragment (never sent to a server; the page moves it into its tab's `sessionStorage` and removes it from the
/// address) carries the room's host key (`hk`, rooms this device organises) and a room token (`rt`). The URL therefore
/// must not be shared: share `invite_link` instead. Desktop hosts open it in the default browser (WebRTC runs in the
/// page); see README.
pub fn call_page_url(base_url: &str, room: &Room, opts: &CallPageOptions) -> String {
    let mut q: Vec<(String, String)> = Vec::new();
    if opts.autojoin {
        q.push(("autojoin".into(), "1".into()));
    }
    q.push(("name".into(), opts.display_name.clone()));
    if opts.audio_only {
        q.push(("audioOnly".into(), "1".into()));
    }
    if let Some(cn) = opts.calling_name.as_deref().filter(|s| !s.is_empty()) {
        q.push(("callingName".into(), cn.to_string()));
    }
    let mut fragment: Vec<(&str, &str)> = Vec::new();
    if let Some(hk) = room.host_token.as_deref().filter(|s| !s.is_empty()) {
        fragment.push(("hk", hk));
    }
    if let Some(rt) = opts.room_token.as_deref().filter(|s| s.starts_with("rt1.")) {
        fragment.push(("rt", rt));
    }
    let enc = |pairs: &[(&str, &str)]| {
        pairs.iter().map(|(k, v)| format!("{}={}", k, percent_encode(v))).collect::<Vec<_>>().join("&")
    };
    let pairs: Vec<(&str, &str)> = q.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let mut url = format!("{}?{}", invite_link(base_url, &room.slug), enc(&pairs));
    if !fragment.is_empty() {
        url.push('#');
        url.push_str(&enc(&fragment));
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::RoomKind;

    #[test]
    fn call_slugs_are_random_and_well_formed() {
        let a = new_call_slug();
        assert!(a.starts_with("call-") && a.len() == 11);
        assert!(a[5..].bytes().all(|b| CALL_CODE_ALPHABET.contains(&b)));
        let many: std::collections::HashSet<_> = (0..200).map(|_| new_call_slug()).collect();
        assert!(many.len() > 195, "slugs must not repeat");
        assert_eq!(new_host_token().len(), 32);
        assert_ne!(new_host_token(), new_host_token());
    }

    #[test]
    fn invite_links_round_trip_in_every_form() {
        let link = invite_link("https://com.off42.cc/", "team-42");
        assert_eq!(link, "https://com.off42.cc/join/team-42");
        assert_eq!(parse_invite_slug(&link).as_deref(), Some("team-42"));
        assert_eq!(parse_invite_slug(&deep_link("team-42")).as_deref(), Some("team-42"));
        assert_eq!(parse_invite_slug("com42://Team-42").as_deref(), Some("team-42"));
        assert_eq!(
            parse_invite_slug("  https://example.test:8787/join/Call-AB12?autojoin=1#x ").as_deref(),
            Some("call-ab12")
        );
        assert_eq!(parse_invite_slug("https://com.off42.cc/join/x/").as_deref(), Some("x"));
        assert_eq!(parse_invite_slug("my room!").as_deref(), Some("myroom"));
        assert_eq!(parse_invite_slug("   "), None);
        assert_eq!(parse_invite_slug("https://com.off42.cc/join/?a=1"), None);
    }

    #[test]
    fn slugs_and_direct_rooms() {
        assert_eq!(sanitize_slug("Команда 42"), "команда42");
        assert!(sanitize_slug("!!!").starts_with("room-"));
        assert_eq!(relay_slug("Команда-42_X"), "-42_x");
        assert_eq!(direct_slug("u-b", "u-a"), direct_slug("u-a", "u-b"));
        assert_eq!(direct_slug("u-b", "u-a"), "dm-u-a-u-b");
        assert_eq!(saved_slug(""), "saved-local");
    }

    #[test]
    fn links_found_in_text_and_invitations() {
        assert_eq!(
            meeting_link_in("join here https://com.off42.cc/join/abc now").as_deref(),
            Some("https://com.off42.cc/join/abc")
        );
        assert_eq!(meeting_link_in("no link"), None);
        let ics = "BEGIN:VEVENT\r\nDESCRIPTION:Join the COM42 call: https://com.off42.cc/jo\r\n in/team-42\\nBye\r\nEND:VEVENT";
        assert_eq!(join_link_in_text(ics).as_deref(), Some("https://com.off42.cc/join/team-42"));
        assert_eq!(join_link_in_text("LOCATION:\"com42://join/abc\""), Some("com42://join/abc".into()));
        assert_eq!(join_link_in_text("URL:https://example.com/page"), None);
    }

    #[test]
    fn call_page_url_matches_apple_clients() {
        let mut room = Room {
            id: "room-call-abc".into(),
            slug: "call-abc".into(),
            title: "T".into(),
            kind: RoomKind::Meeting,
            participants: vec![],
            host_token: None,
            peer_user_id: None,
            last_message_preview: None,
            last_message_time: None,
            unread_count: 0,
        };
        let opts = CallPageOptions {
            display_name: "Анна Б".into(),
            audio_only: true,
            calling_name: Some("Max".into()),
            autojoin: true,
            room_token: None,
        };
        assert_eq!(
            call_page_url("https://com.off42.cc", &room, &opts),
            "https://com.off42.cc/join/call-abc?autojoin=1&name=%D0%90%D0%BD%D0%BD%D0%B0%20%D0%91&audioOnly=1&callingName=Max"
        );
        room.host_token = Some("feed".into());
        let plain = CallPageOptions { display_name: "A".into(), autojoin: true, ..Default::default() };
        assert_eq!(
            call_page_url("https://x.test/", &room, &plain),
            "https://x.test/join/call-abc?autojoin=1&name=A#hk=feed"
        );
        let with_token = CallPageOptions { room_token: Some("rt1.p.s".into()), ..plain.clone() };
        assert_eq!(
            call_page_url("https://x.test/", &room, &with_token),
            "https://x.test/join/call-abc?autojoin=1&name=A#hk=feed&rt=rt1.p.s"
        );
        // Only relay room tokens go into the fragment, never another bearer.
        let not_room = CallPageOptions { room_token: Some("eyJhbGciOi.x.y".into()), ..plain };
        assert!(!call_page_url("https://x.test/", &room, &not_room).contains("eyJ"));
    }
}
