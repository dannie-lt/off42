//! Portable core for COM42 (OFF42 unified Chat + Video Calls).
//! Manages rooms, channels, direct messages, invite link generation/parsing,
//! signaling envelopes (P2P + SFU/LiveKit 3+ participants), and local offline history.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoomKind {
    Channel,
    Direct,
    Meeting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    pub room_id: String,
    pub sender: String,
    pub body: String,
    pub timestamp_iso: String,
    #[serde(default)]
    pub attachment_name: Option<String>,
    #[serde(default)]
    pub is_system: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Room {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub kind: RoomKind,
    #[serde(default)]
    pub unread: usize,
    #[serde(default)]
    pub active_call_participants: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfig {
    /// Public relay / SFU base URL (e.g. "https://meet.off42.app" or your own server).
    pub public_base_url: String,
    /// Optional LiveKit / SFU WebSocket URL for 3+ participant calls (e.g. "wss://sfu.off42.app").
    pub sfu_ws_url: String,
    /// Local display name used when hosting or joining calls.
    pub display_name: String,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            public_base_url: "https://meet.off42.app".to_string(),
            sfu_ws_url: String::new(),
            display_name: "Sergey".to_string(),
        }
    }
}

/// Builds a clean, shareable guest browser invite link.
pub fn invite_url(base_url: &str, room_slug: &str) -> String {
    let base = base_url.trim_end_matches('/');
    let slug = sanitize_slug(room_slug);
    format!("{}/join/{}", base, slug)
}

/// Extracts a room slug from `com42://join/<slug>`, `https://.../join/<slug>`, or a bare slug.
pub fn parse_invite_slug(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if let Some(idx) = trimmed.rfind("/join/") {
        &trimmed[idx + 6..]
    } else if let Some(rest) = trimmed.strip_prefix("com42://") {
        rest.trim_start_matches("join/")
    } else if let Some(last) = trimmed.rsplit('/').next() {
        last
    } else {
        trimmed
    };
    let clean = candidate.split(&['?', '#'][..]).next().unwrap_or("");
    let slug = sanitize_slug(clean);
    if slug.is_empty() { None } else { Some(slug) }
}

pub fn sanitize_slug(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect::<String>()
        .to_lowercase()
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComStore {
    pub config: ServerConfig,
    pub rooms: Vec<Room>,
    pub messages: Vec<ChatMessage>,
}

impl ComStore {
    pub fn add_message(&mut self, msg: ChatMessage) {
        if !self.messages.iter().any(|m| m.id == msg.id) {
            self.messages.push(msg);
        }
    }

    pub fn messages_for(&self, room_id: &str, query: &str) -> Vec<&ChatMessage> {
        let q = query.trim().to_lowercase();
        self.messages
            .iter()
            .filter(|m| m.room_id == room_id)
            .filter(|m| {
                q.is_empty()
                    || m.body.to_lowercase().contains(&q)
                    || m.sender.to_lowercase().contains(&q)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_link_roundtrip_for_web_and_deep_link() {
        let url = invite_url("https://meet.off42.app/", "Team-Standup_42");
        assert_eq!(url, "https://meet.off42.app/join/team-standup_42");
        assert_eq!(parse_invite_slug(&url).as_deref(), Some("team-standup_42"));
        assert_eq!(
            parse_invite_slug("com42://join/daily-sync?guest=1").as_deref(),
            Some("daily-sync")
        );
    }

    #[test]
    fn store_filters_messages_by_room_and_query() {
        let mut s = ComStore::default();
        s.add_message(ChatMessage {
            id: "1".into(),
            room_id: "r1".into(),
            sender: "Alice".into(),
            body: "Созвон в 15:00 по релизу".into(),
            timestamp_iso: "12:00".into(),
            attachment_name: None,
            is_system: false,
        });
        assert_eq!(s.messages_for("r1", "релизу").len(), 1);
        assert_eq!(s.messages_for("r2", "").len(), 0);
    }
}
