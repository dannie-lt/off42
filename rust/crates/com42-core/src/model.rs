//! The COM42 data model: rooms (chats and calls), messages, the relay settings, presence, call signalling events and
//! the calls history. Field names on disk are those of the Mac and iOS `comstore.json` (`ComModels.swift`,
//! `ComModel.swift`); fields only this crate adds are optional on read and ignored by the Swift apps.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// What a room is. Same raw values as Swift's `ComRoomKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoomKind {
    Channel,
    Direct,
    Meeting,
    Saved,
}

/// Delivery state of a message: pending (local only) → sent (on the relay) → delivered → read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeliveryStatus {
    Pending,
    Sent,
    Delivered,
    Read,
}

impl DeliveryStatus {
    /// The relay's raw value (`"sent"`, `"delivered"`, `"read"`; `"pending"` never reaches it).
    pub fn as_str(self) -> &'static str {
        match self {
            DeliveryStatus::Pending => "pending",
            DeliveryStatus::Sent => "sent",
            DeliveryStatus::Delivered => "delivered",
            DeliveryStatus::Read => "read",
        }
    }

    pub fn parse(raw: &str) -> Option<DeliveryStatus> {
        match raw {
            "pending" => Some(DeliveryStatus::Pending),
            "sent" => Some(DeliveryStatus::Sent),
            "delivered" => Some(DeliveryStatus::Delivered),
            "read" => Some(DeliveryStatus::Read),
            _ => None,
        }
    }
}

/// One emoji and the names of the people who reacted with it (the relay keys reactions by display name).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reaction {
    pub emoji: String,
    pub actors: Vec<String>,
}

/// A chat message. On disk and on the relay `reactions` is an object `{emoji: [names]}`; here it is a list sorted by
/// emoji so bindings get plain records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    pub room_id: String,
    /// Author display name.
    pub sender: String,
    /// Author id (Dannie ID `sub`, a call peer id, or absent for old messages).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender_id: Option<String>,
    pub body: String,
    /// The time label: `HH:mm` (UTC as stamped by the relay, local for messages written on Apple devices).
    #[serde(rename = "timestampISO")]
    pub timestamp_iso: String,
    /// When the relay stored the message (ms since the epoch), for dating it; absent for local and older messages.
    #[serde(rename = "createdAt", default, skip_serializing_if = "Option::is_none")]
    pub created_at_ms: Option<i64>,
    pub is_system: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_preview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_size: Option<i64>,
    /// Where the attachment is on this device (in the store's `Files` folder).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_file_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_status: Option<DeliveryStatus>,
    #[serde(default, serialize_with = "ser_reactions", deserialize_with = "de_reactions")]
    pub reactions: Vec<Reaction>,
    /// Deleted for everyone: the text and attachment are gone and the UI shows a placeholder (com42-core only).
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
    /// When this device wrote or first received the message, ms since the epoch; 0 if unknown (com42-core only).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub received_at_ms: i64,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(v: &i64) -> bool {
    *v == 0
}

fn ser_reactions<S: Serializer>(list: &[Reaction], s: S) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeMap;
    let mut map = s.serialize_map(Some(list.len()))?;
    for r in list {
        map.serialize_entry(&r.emoji, &r.actors)?;
    }
    map.end()
}

fn de_reactions<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Reaction>, D::Error> {
    let raw: Option<std::collections::BTreeMap<String, Vec<String>>> = Option::deserialize(d)?;
    Ok(reactions_from_map(raw.unwrap_or_default()))
}

pub(crate) fn reactions_from_map(map: std::collections::BTreeMap<String, Vec<String>>) -> Vec<Reaction> {
    map.into_iter().filter(|(_, a)| !a.is_empty()).map(|(emoji, actors)| Reaction { emoji, actors }).collect()
}

impl ChatMessage {
    /// The one-line preview a chat list shows: the text, else the attachment name.
    pub fn preview(&self) -> String {
        if self.deleted {
            return String::new();
        }
        if self.body.is_empty() {
            self.attachment_name.clone().unwrap_or_default()
        } else {
            self.body.clone()
        }
    }

    pub fn has_file(&self) -> bool {
        self.file_id.as_deref().is_some_and(|f| !f.is_empty())
    }
}

/// A room: a chat, a direct conversation, a meeting/call room or Saved Messages. `participants` are display names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Room {
    /// `room-<slug>` (or `room-saved`).
    pub id: String,
    /// The relay room name; also the last part of the join link.
    pub slug: String,
    pub title: String,
    pub kind: RoomKind,
    pub participants: Vec<String>,
    /// The organiser's secret for rooms this device created (never part of the guest invite link).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_token: Option<String>,
    /// For direct chats: the other person's Dannie ID (`sub`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_user_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_message_preview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_message_time: Option<String>,
    /// Messages from others received since the room was last marked read (com42-core only).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unread_count: i64,
}

/// Relay settings and this device's identity, the `config` object of `comstore.json` (Swift `ComServerConfig`).
/// The phone fields only round-trip what older Mac versions wrote: this crate never fills them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerConfig {
    #[serde(rename = "publicBaseURL")]
    pub public_base_url: String,
    #[serde(rename = "sfuWSURL")]
    pub sfu_ws_url: String,
    #[serde(rename = "displayName")]
    pub display_name: String,
    #[serde(rename = "myPhone", default)]
    pub my_phone: String,
    #[serde(rename = "myUsername", default)]
    pub my_username: String,
    /// The signed-in Dannie ID (`sub`); empty when signed out.
    #[serde(rename = "myUserId", default)]
    pub my_user_id: String,
    #[serde(rename = "myPhoneHash", default)]
    pub my_phone_hash: String,
    #[serde(rename = "alwaysRelayWhenOffline", default)]
    pub always_relay_when_offline: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            public_base_url: crate::links::DEFAULT_BASE_URL.to_string(),
            sfu_ws_url: "wss://com.off42.cc".to_string(),
            display_name: String::new(),
            my_phone: String::new(),
            my_username: String::new(),
            my_user_id: String::new(),
            my_phone_hash: String::new(),
            always_relay_when_offline: false,
        }
    }
}

impl ServerConfig {
    /// The base URL without a trailing slash.
    pub fn base_url(&self) -> String {
        self.public_base_url.trim_end_matches('/').to_string()
    }

    /// The id sent to the relay as `userId`/`actorId`: the Dannie ID, or `local` when signed out (as Mac and iOS).
    pub fn relay_user_id(&self) -> String {
        if self.my_user_id.is_empty() {
            "local".to_string()
        } else {
            self.my_user_id.clone()
        }
    }
}

/// A delivery receipt from the relay's poll (`receipts: {messageId: status}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub message_id: String,
    pub status: DeliveryStatus,
}

/// Whether a Dannie ID user is online (heartbeat within 45 s) and in a call, from `/api/users/presence`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Presence {
    pub user_id: String,
    pub online: bool,
    /// ms since the epoch, 0 if never seen.
    pub last_seen: i64,
    pub in_call: bool,
}

/// What a call signalling event is (the relay's `type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CallEventType {
    /// `call_ring`: someone is calling this user.
    Ring,
    /// `call_accept`: the callee accepted this user's call.
    Accept,
    /// `call_decline`: the callee declined (maybe with a quick text reply).
    Decline,
    /// `call_cancel`: the caller hung up before an answer.
    Cancel,
    /// Any other `call_<action>` (e.g. `call_busy`).
    Other,
}

impl CallEventType {
    pub fn from_relay(raw: &str) -> CallEventType {
        match raw {
            "call_ring" => CallEventType::Ring,
            "call_accept" => CallEventType::Accept,
            "call_decline" | "call_quick_reply" => CallEventType::Decline,
            "call_cancel" => CallEventType::Cancel,
            _ => CallEventType::Other,
        }
    }
}

/// A call signalling event from `/api/users/events`. Rings stay queued on the relay for 45 s until answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallEvent {
    /// The call id (`callId` of the invite).
    pub id: String,
    pub event_type: CallEventType,
    /// The relay's raw `type`, e.g. `call_ring`.
    pub raw_type: String,
    pub from_user_id: String,
    /// Caller name (rings only).
    pub from_name: String,
    pub to_user_id: String,
    pub room_slug: String,
    /// Rings: voice only (`true`) or video.
    pub audio_only: bool,
    /// Declines: the quick reply text, if any.
    pub quick_text: String,
    /// ms since the epoch (relay clock).
    pub created_at: i64,
}

/// The answer to a call invite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallInviteResult {
    pub call_id: String,
    pub target_online: bool,
    pub target_busy: bool,
}

/// How a callee answers (`/api/users/call-respond` `action`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CallResponse {
    Accept,
    Decline,
    /// The caller cancels its own ring.
    Cancel,
    Busy,
}

impl CallResponse {
    pub fn as_str(self) -> &'static str {
        match self {
            CallResponse::Accept => "accept",
            CallResponse::Decline => "decline",
            CallResponse::Cancel => "cancel",
            CallResponse::Busy => "busy",
        }
    }
}

/// A line of the calls history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CallLogKind {
    MissedVoice,
    MissedVideo,
    Ended,
    Joined,
    Left,
}

/// One call event recorded in a conversation (the Swift `ComCallLogEntry`), newest first in `ComStore::call_log`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallLogEntry {
    /// The system message's id.
    pub id: String,
    pub room_id: String,
    pub room_slug: String,
    pub room_title: String,
    pub kind: CallLogKind,
    /// The person the text names (joined/left/ended by), if any.
    pub person: Option<String>,
    /// The stored text as written (any language).
    pub text: String,
    pub time: String,
}

impl CallLogEntry {
    pub fn is_missed(&self) -> bool {
        matches!(self.kind, CallLogKind::MissedVoice | CallLogKind::MissedVideo)
    }
}

/// A relay room summary (`/api/rooms/summaries`, `/api/room/<slug>/summary`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSummary {
    pub slug: String,
    pub active_call_peers: i64,
    pub message_count: i64,
    pub last_sender: Option<String>,
    pub last_body: Option<String>,
    pub last_time: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_reads_swift_json_and_writes_reaction_map() {
        let swift = r#"{"id":"A","roomId":"room-x","sender":"Irina","body":"hi","timestampISO":"10:00","isSystem":false,
            "fileSize":12,"deliveryStatus":"delivered","reactions":{"👍":["Max","Irina"],"😀":[]}}"#;
        let m: ChatMessage = serde_json::from_str(swift).unwrap();
        assert_eq!(m.delivery_status, Some(DeliveryStatus::Delivered));
        assert_eq!(m.reactions, vec![Reaction { emoji: "👍".into(), actors: vec!["Max".into(), "Irina".into()] }]);
        assert_eq!(m.file_size, Some(12));
        let v: serde_json::Value = serde_json::to_value(&m).unwrap();
        assert_eq!(v["timestampISO"], "10:00");
        assert_eq!(v["reactions"]["👍"][0], "Max");
        assert!(v.get("deleted").is_none() && v.get("senderId").is_none());
        let null_reactions: ChatMessage = serde_json::from_str(
            r#"{"id":"B","roomId":"r","sender":"s","body":"","timestampISO":"","isSystem":true,"reactions":null}"#,
        )
        .unwrap();
        assert!(null_reactions.reactions.is_empty());
    }

    #[test]
    fn config_uses_swift_key_names() {
        let v = serde_json::to_value(ServerConfig::default()).unwrap();
        for key in [
            "publicBaseURL",
            "sfuWSURL",
            "displayName",
            "myPhone",
            "myUsername",
            "myUserId",
            "myPhoneHash",
            "alwaysRelayWhenOffline",
        ] {
            assert!(v.get(key).is_some(), "{key} must be written: Swift decoding requires it");
        }
        assert_eq!(ServerConfig::default().relay_user_id(), "local");
    }
}
