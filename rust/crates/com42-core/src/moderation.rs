//! Store rules for user-to-user communication: blocking people on this device and reporting them by email.
//!
//! The same rules as the Mac (`Sources/COM42/ComSafety.swift`) and iPhone/iPad (`ios/OFF42/Views/Suite/ComSafety.swift`)
//! apps:
//!
//! * **Block list**: kept on this device only, one list per signed-in account (`blocked-<account>.json`, `local` when
//!   signed out), never uploaded; the relay is not told. People are identified by what the relay gives: a Dannie ID
//!   (OIDC `sub`: chat `senderId`, call invites' `fromUserId`, presence ids, contacts' registered user id), or, for a
//!   guest who joined a room by link without an account, the participant id the call page uses in that room (also
//!   their chat `senderId`). Messages without a usable sender id (older ones, or sent while signed out with `senderId`
//!   `local`) are matched by the sender's name, and only in their room (ids `name:<sender>`). Blocked people's
//!   messages are hidden, their rings are declined without ringing, and their presence is not shown.
//! * **Reports**: an email to [`REPORT_EMAIL`] the user reviews and sends from their own mail app ([`report_mailto`]);
//!   nothing is sent automatically. The body's field names are a fixed English format for the support team.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::links::room_id_for_slug;
use crate::model::{CallEvent, CallEventType, ChatMessage, Presence, Room, RoomKind};
use crate::util::{percent_encode, utc_parts, write_atomic};
use crate::ComError;

// MARK: - Block list

/// Seconds between 1970-01-01 and 2001-01-01 (Foundation's reference date, used by the Swift apps' `blockedAt`).
const APPLE_EPOCH_SECS: f64 = 978_307_200.0;

/// Prefix of ids of senders known only by name (matched in their room only).
pub const NAME_ID_PREFIX: &str = "name:";

/// One blocked person.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockedPerson {
    /// A Dannie ID (OIDC `sub` or `dncc_id`), a guest participant id, or `name:<sender>` for a sender known only by
    /// name.
    pub id: String,
    /// The name shown in Settings ▸ Blocked.
    pub name: String,
    /// ms since the epoch.
    pub blocked_at_ms: i64,
    /// The room a guest (or a name-only sender) was blocked in; `None` for an account blocked everywhere.
    pub room_slug: Option<String>,
    /// A COM42/Dannie account (true) or a guest participant (false).
    pub is_account: bool,
}

impl BlockedPerson {
    /// A sender known only by name: matched in its room only.
    pub fn by_name(&self) -> bool {
        self.id.starts_with(NAME_ID_PREFIX)
    }

    /// `id|room` (the Swift `key`): one entry per person and room.
    pub fn key(&self) -> String {
        format!("{}|{}", self.id, self.room_slug.as_deref().unwrap_or(""))
    }
}

/// Who a message, a call participant, a contact or a caller is (the Swift `ComPersonRef`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PersonRef {
    pub id: String,
    pub name: String,
    pub room_slug: Option<String>,
    pub is_account: bool,
}

impl PersonRef {
    pub fn by_name(&self) -> bool {
        self.id.starts_with(NAME_ID_PREFIX)
    }

    /// A Dannie account (contacts, direct chats, call invites).
    pub fn account(id: &str, name: &str) -> PersonRef {
        PersonRef { id: id.into(), name: name.into(), room_slug: None, is_account: true }
    }

    /// A participant of a call page in one room.
    pub fn call_peer(id: &str, name: &str, room_slug: &str) -> PersonRef {
        PersonRef { id: id.into(), name: name.into(), room_slug: Some(room_slug.into()), is_account: false }
    }
}

/// The Swift apps' file record (`blockedAt` in seconds since 2001-01-01).
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BlockedWire {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    room_slug: Option<String>,
    #[serde(default)]
    is_account: bool,
    #[serde(default)]
    blocked_at: f64,
}

impl From<&BlockedPerson> for BlockedWire {
    fn from(p: &BlockedPerson) -> Self {
        BlockedWire {
            id: p.id.clone(),
            name: p.name.clone(),
            room_slug: p.room_slug.clone(),
            is_account: p.is_account,
            blocked_at: p.blocked_at_ms as f64 / 1000.0 - APPLE_EPOCH_SECS,
        }
    }
}

impl From<BlockedWire> for BlockedPerson {
    fn from(w: BlockedWire) -> Self {
        BlockedPerson {
            id: w.id,
            name: w.name,
            blocked_at_ms: ((w.blocked_at + APPLE_EPOCH_SECS) * 1000.0).round() as i64,
            room_slug: w.room_slug.filter(|s| !s.is_empty()),
            is_account: w.is_account,
        }
    }
}

/// The file name of an account's block list: `blocked-<letters, digits, - and _ of the key, up to 80>.json`,
/// `blocked-local.json` for guests (signed out), as on the Mac and iOS.
pub fn block_list_file_name(account_key: &str) -> String {
    let safe: String =
        account_key.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(80).collect();
    format!("blocked-{}.json", if safe.is_empty() { "local" } else { &safe })
}

/// The people this device's user blocked, for one account. Changes are saved at once (atomically) when the list
/// was opened from a folder; a failed write keeps the change in memory and is reported by [`BlockList::last_save_error`].
#[derive(Debug, Clone, Default)]
pub struct BlockList {
    path: Option<PathBuf>,
    people: Vec<BlockedPerson>,
    save_error: Option<ComError>,
}

impl BlockList {
    /// Opens `<dir>/blocked-<account_key>.json` (`account_key` "" = guest). A missing file is an empty list; a damaged
    /// one is reported and left as it is.
    pub fn open(dir: &Path, account_key: &str) -> Result<Self, ComError> {
        let path = dir.join(block_list_file_name(account_key));
        let people = match std::fs::read(&path) {
            Ok(data) => Self::parse(&data)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(ComError::io(&path, e)),
        };
        Ok(BlockList { path: Some(path), people, save_error: None })
    }

    /// A list that is not saved (web hosts keep [`BlockList::to_json`] in IndexedDB themselves).
    pub fn in_memory() -> Self {
        BlockList::default()
    }

    /// The file, for lists opened from a folder.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn parse(data: &[u8]) -> Result<Vec<BlockedPerson>, ComError> {
        let wire: Vec<BlockedWire> = serde_json::from_slice(data).map_err(|e| ComError::Json(e.to_string()))?;
        Ok(wire.into_iter().filter(|w| !w.id.is_empty()).map(Into::into).collect())
    }

    /// The list as JSON (the Mac/iOS file format: `[{id, name, roomSlug?, isAccount, blockedAt}]`).
    pub fn to_json(&self) -> String {
        let wire: Vec<BlockedWire> = self.people.iter().map(Into::into).collect();
        serde_json::to_string(&wire).unwrap_or_else(|_| "[]".into())
    }

    /// An in-memory list from [`BlockList::to_json`] text ("" = empty).
    pub fn from_json(text: &str) -> Result<Self, ComError> {
        if text.trim().is_empty() {
            return Ok(BlockList::in_memory());
        }
        Ok(BlockList { path: None, people: Self::parse(text.as_bytes())?, save_error: None })
    }

    /// Writes the list now (it is also written after every change).
    pub fn save(&mut self) -> Result<(), ComError> {
        let result = match &self.path {
            Some(path) => write_atomic(path, self.to_json().as_bytes()),
            None => Ok(()),
        };
        self.save_error = result.clone().err();
        result
    }

    /// The error of the last write, if it failed.
    pub fn last_save_error(&self) -> Option<&ComError> {
        self.save_error.as_ref()
    }

    /// Everyone blocked, oldest first.
    pub fn list(&self) -> Vec<BlockedPerson> {
        self.people.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.people.is_empty()
    }

    /// Whether an account or participant id is blocked (call invites, presence, contacts, call participants). Name-only
    /// entries never match an id.
    pub fn is_blocked(&self, id: &str) -> bool {
        let id = id.trim();
        !id.is_empty() && !id.starts_with(NAME_ID_PREFIX) && self.people.iter().any(|p| p.id == id && !p.by_name())
    }

    /// The entry that blocks `person`: the same id, and for a name-only sender the same room.
    pub fn entry(&self, person: &PersonRef) -> Option<&BlockedPerson> {
        self.people.iter().find(|p| p.id == person.id && (!person.by_name() || p.room_slug == person.room_slug))
    }

    pub fn is_blocked_ref(&self, person: &PersonRef) -> bool {
        self.entry(person).is_some()
    }

    /// Blocks an account (or participant id) everywhere. False when it was already blocked or `id` is empty.
    pub fn block(&mut self, id: &str, name: &str, now_ms: i64) -> bool {
        let id = id.trim();
        if id.is_empty() {
            return false;
        }
        let is_account = !id.starts_with(NAME_ID_PREFIX);
        self.block_ref(&PersonRef { id: id.into(), name: name.into(), room_slug: None, is_account }, now_ms)
    }

    /// Blocks the person of a message, call participant, contact or caller (see [`message_sender`]). False when
    /// already blocked.
    pub fn block_ref(&mut self, person: &PersonRef, now_ms: i64) -> bool {
        if person.id.trim().is_empty() || self.is_blocked_ref(person) {
            return false;
        }
        self.people.push(BlockedPerson {
            id: person.id.clone(),
            name: person.name.clone(),
            blocked_at_ms: now_ms,
            room_slug: person.room_slug.clone(),
            is_account: person.is_account,
        });
        let _ = self.save();
        true
    }

    /// Unblocks every entry with this id. False when none was blocked.
    pub fn unblock(&mut self, id: &str) -> bool {
        let before = self.people.len();
        self.people.retain(|p| p.id != id);
        self.changed(before)
    }

    /// Unblocks one entry (Settings ▸ Blocked lists entries by [`BlockedPerson::key`]).
    pub fn unblock_entry(&mut self, key: &str) -> bool {
        let before = self.people.len();
        self.people.retain(|p| p.key() != key);
        self.changed(before)
    }

    fn changed(&mut self, before: usize) -> bool {
        if self.people.len() == before {
            return false;
        }
        let _ = self.save();
        true
    }

    /// The ids of blocked call participants and accounts (for hiding tiles on the call page).
    pub fn blocked_ids(&self) -> Vec<String> {
        self.people.iter().filter(|p| !p.by_name()).map(|p| p.id.clone()).collect()
    }
}

/// The sender id of a message, when it is usable (not empty and not `local`).
fn usable_sender_id(m: &ChatMessage) -> Option<&str> {
    m.sender_id.as_deref().map(str::trim).filter(|s| !s.is_empty() && *s != "local")
}

/// Whether the user's own message: their name or their Dannie ID.
pub fn is_mine(m: &ChatMessage, my_user_id: &str, my_name: &str) -> bool {
    !m.is_system && (m.sender == my_name || (!my_user_id.is_empty() && m.sender_id.as_deref() == Some(my_user_id)))
}

/// Who wrote a message in `room` (None for system lines and the user's own messages): an account (a direct chat,
/// or a sender id listed in `known_accounts`, e.g. contacts' and direct chats' user ids), a guest participant of
/// the room, or a sender known only by name in the room.
pub fn message_sender(
    m: &ChatMessage,
    room: &Room,
    my_user_id: &str,
    my_name: &str,
    known_accounts: &[String],
) -> Option<PersonRef> {
    if m.is_system || is_mine(m, my_user_id, my_name) {
        return None;
    }
    if let Some(sid) = usable_sender_id(m) {
        let account = room.kind == RoomKind::Direct || known_accounts.iter().any(|a| a == sid);
        return Some(PersonRef {
            id: sid.into(),
            name: m.sender.clone(),
            room_slug: (!account).then(|| room.slug.clone()),
            is_account: account,
        });
    }
    if room.kind == RoomKind::Direct {
        if let Some(peer) = room.peer_user_id.as_deref().filter(|p| !p.is_empty()) {
            return Some(PersonRef::account(peer, &m.sender));
        }
    }
    Some(PersonRef {
        id: format!("{NAME_ID_PREFIX}{}", m.sender),
        name: m.sender.clone(),
        room_slug: Some(room.slug.clone()),
        is_account: false,
    })
}

/// Whether a message is from a blocked person. System lines are never hidden. A message with a sender id is hidden
/// when that id is blocked (in every room); one without is hidden when its sender's name is blocked in its room.
pub fn is_message_hidden(m: &ChatMessage, list: &BlockList) -> bool {
    if m.is_system {
        return false;
    }
    if let Some(sid) = usable_sender_id(m) {
        return list.is_blocked(sid);
    }
    let name_id = format!("{NAME_ID_PREFIX}{}", m.sender);
    list.people
        .iter()
        .any(|p| p.id == name_id && p.room_slug.as_deref().map(room_id_for_slug).as_deref() == Some(m.room_id.as_str()))
}

/// [`is_message_hidden`] that also hides a direct chat peer's messages without a sender id.
pub fn is_message_hidden_in(m: &ChatMessage, room: &Room, list: &BlockList) -> bool {
    if is_message_hidden(m, list) {
        return true;
    }
    !m.is_system
        && usable_sender_id(m).is_none()
        && room.kind == RoomKind::Direct
        && room.peer_user_id.as_deref().is_some_and(|p| list.is_blocked(p))
}

/// The messages to show: everything except blocked people's messages (system lines are kept).
pub fn visible_messages(messages: &[ChatMessage], list: &BlockList) -> Vec<ChatMessage> {
    messages.iter().filter(|m| !is_message_hidden(m, list)).cloned().collect()
}

/// [`visible_messages`] for one room (also hides a blocked direct chat peer's messages without a sender id).
pub fn visible_messages_in(messages: &[ChatMessage], room: &Room, list: &BlockList) -> Vec<ChatMessage> {
    messages.iter().filter(|m| m.room_id == room.id && !is_message_hidden_in(m, room, list)).cloned().collect()
}

/// The message a chat row previews: the last one of the room not from a blocked person.
pub fn preview_message<'a>(messages: &'a [ChatMessage], room: &Room, list: &BlockList) -> Option<&'a ChatMessage> {
    messages.iter().rev().find(|m| m.room_id == room.id && !is_message_hidden_in(m, room, list))
}

/// A ring from a blocked person: decline it at once (`CallResponse::Decline`, no quick text) without ringing, a
/// banner or a notification. Other events (cancel, accept …) are handled as usual.
pub fn should_auto_decline(event: &CallEvent, list: &BlockList) -> bool {
    event.event_type == CallEventType::Ring && list.is_blocked(&event.from_user_id)
}

/// Whether to show a person's presence (online, in a call).
pub fn presence_visible(user_id: &str, list: &BlockList) -> bool {
    !list.is_blocked(user_id)
}

/// Presence entries without blocked people.
pub fn visible_presence(presence: &[Presence], list: &BlockList) -> Vec<Presence> {
    presence.iter().filter(|p| presence_visible(&p.user_id, list)).cloned().collect()
}

// MARK: - Reports

/// Where reports go: the user's mail app opens a message to this address.
pub const REPORT_EMAIL: &str = "info@dnn.cc";
/// The report's subject (a fixed format for the support team, not interface text).
pub const REPORT_SUBJECT: &str = "COM42 report";

/// Why a person or message is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportReason {
    Spam,
    #[serde(rename = "harassment")]
    HarassmentOrHate,
    #[serde(rename = "sexual")]
    SexualContent,
    #[serde(rename = "violence")]
    ViolenceOrThreats,
    #[serde(rename = "illegal")]
    IllegalContent,
    Other,
}

impl ReportReason {
    /// In the order the report sheet lists them.
    pub const ALL: [ReportReason; 6] = [
        ReportReason::Spam,
        ReportReason::HarassmentOrHate,
        ReportReason::SexualContent,
        ReportReason::ViolenceOrThreats,
        ReportReason::IllegalContent,
        ReportReason::Other,
    ];

    /// The id written in the report ("Reason: …") and used by the Swift apps.
    pub fn id(self) -> &'static str {
        match self {
            ReportReason::Spam => "spam",
            ReportReason::HarassmentOrHate => "harassment",
            ReportReason::SexualContent => "sexual",
            ReportReason::ViolenceOrThreats => "violence",
            ReportReason::IllegalContent => "illegal",
            ReportReason::Other => "other",
        }
    }

    pub fn from_id(id: &str) -> Option<ReportReason> {
        ReportReason::ALL.into_iter().find(|r| r.id() == id)
    }

    /// The English source of the label (localize it in the host; the Mac app's strings).
    pub fn title(self) -> &'static str {
        match self {
            ReportReason::Spam => "Spam",
            ReportReason::HarassmentOrHate => "Harassment or hate",
            ReportReason::SexualContent => "Sexual content",
            ReportReason::ViolenceOrThreats => "Violence or threats",
            ReportReason::IllegalContent => "Illegal content",
            ReportReason::Other => "Something else",
        }
    }
}

/// What a report says. Empty strings are "not known"; the message fields are left empty when reporting a person
/// rather than a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportDraft {
    pub reason: ReportReason,
    /// The user's own words (trimmed; left out when empty).
    pub details: String,
    /// The reporter's Dannie ID (`DN-…`, `dncc_id`) when signed in, else empty.
    pub reporter_id: String,
    /// The reporter's account id (OIDC `sub`) when signed in, else empty.
    pub reporter_account: String,
    /// The reported person's id ([`PersonRef::id`]); empty or `name:…` when known only by name.
    pub reported_id: String,
    pub reported_name: String,
    /// A COM42 account (true) or a guest participant (false).
    pub reported_is_account: bool,
    pub room_slug: String,
    pub message_id: String,
    /// The message's time as stored (`HH:mm` from the relay, or ISO 8601).
    pub message_time: String,
    pub message_text: String,
    pub message_attachment: String,
    /// When the report was written, ISO 8601 UTC ([`iso8601_utc`]).
    pub reported_at: String,
    /// The app, its version and the OS ("COM42 1.2, Windows 11").
    pub platform: String,
}

impl Default for ReportDraft {
    fn default() -> Self {
        ReportDraft {
            reason: ReportReason::Spam,
            details: String::new(),
            reporter_id: String::new(),
            reporter_account: String::new(),
            reported_id: String::new(),
            reported_name: String::new(),
            reported_is_account: false,
            room_slug: String::new(),
            message_id: String::new(),
            message_time: String::new(),
            message_text: String::new(),
            message_attachment: String::new(),
            reported_at: String::new(),
            platform: String::new(),
        }
    }
}

impl ReportDraft {
    /// A report about `person` (and `message`, if any) in `room_slug`.
    pub fn new(
        reason: ReportReason,
        person: &PersonRef,
        room_slug: Option<&str>,
        message: Option<&ChatMessage>,
    ) -> Self {
        let mut d = ReportDraft {
            reason,
            reported_id: person.id.clone(),
            reported_name: person.name.clone(),
            reported_is_account: person.is_account,
            room_slug: room_slug.map(str::to_string).or_else(|| person.room_slug.clone()).unwrap_or_default(),
            ..Default::default()
        };
        if let Some(m) = message {
            d.message_id = m.id.clone();
            d.message_time = m.timestamp_iso.clone();
            d.message_text = m.body.clone();
            d.message_attachment = m.attachment_name.clone().unwrap_or_default();
        }
        d
    }
}

fn dash(s: &str) -> &str {
    if s.trim().is_empty() {
        "-"
    } else {
        s
    }
}

/// The report text, one field per line in the Mac/iOS order (`\n` line ends):
///
/// ```text
/// COM42 report
///
/// Reason: harassment
/// Details: …                        (only when given)
///
/// Reporter Dannie ID: DN-…          ("Reporter: not signed in" without an account)
/// Reporter account: <sub>
/// Reported person: <name>
/// Reported person ID: <id> (COM42 account | guest participant)   ("none (matched by name)")
/// Room: <slug>
/// Message ID: …                     (these five only for a message)
/// Message time: …
/// Attachment: …                     (only with a file)
/// Message text:
/// <text>
///
/// Reported at: <ISO 8601>
/// App: <platform>
/// ```
pub fn report_body(d: &ReportDraft) -> String {
    let mut lines = vec![REPORT_SUBJECT.to_string(), String::new(), format!("Reason: {}", d.reason.id())];
    let details = d.details.trim();
    if !details.is_empty() {
        lines.push(format!("Details: {details}"));
    }
    lines.push(String::new());
    if d.reporter_id.trim().is_empty() && d.reporter_account.trim().is_empty() {
        lines.push("Reporter: not signed in".into());
    } else {
        lines.push(format!("Reporter Dannie ID: {}", dash(&d.reporter_id)));
        lines.push(format!("Reporter account: {}", dash(&d.reporter_account)));
    }
    lines.push(format!("Reported person: {}", dash(&d.reported_name)));
    if d.reported_id.trim().is_empty() || d.reported_id.starts_with(NAME_ID_PREFIX) {
        lines.push("Reported person ID: none (matched by name)".into());
    } else {
        let kind = if d.reported_is_account { "COM42 account" } else { "guest participant" };
        lines.push(format!("Reported person ID: {} ({kind})", d.reported_id));
    }
    lines.push(format!("Room: {}", dash(&d.room_slug)));
    if !d.message_id.trim().is_empty() {
        lines.push(format!("Message ID: {}", d.message_id));
        lines.push(format!("Message time: {}", dash(&d.message_time)));
        if !d.message_attachment.trim().is_empty() {
            lines.push(format!("Attachment: {}", d.message_attachment));
        }
        lines.push("Message text:".into());
        lines.push(dash(&d.message_text).to_string());
    }
    lines.push(String::new());
    lines.push(format!("Reported at: {}", dash(&d.reported_at)));
    lines.push(format!("App: {}", dash(&d.platform)));
    lines.join("\n")
}

/// Percent-encodes a mailto header value (RFC 6068): every byte but `A–Z a–z 0–9 - . _ ~`, UTF-8 for non-ASCII,
/// and line ends as `%0D%0A`.
pub fn mailto_encode(s: &str) -> String {
    let crlf = s.replace("\r\n", "\n").replace('\r', "\n").replace('\n', "\r\n");
    percent_encode(&crlf)
}

/// `mailto:info@dnn.cc?subject=COM42%20report&body=…`: the host opens it with the user's mail app, which shows the
/// message for review. Nothing is sent automatically. When no mail app handles it, copy [`report_body`] instead.
pub fn report_mailto(d: &ReportDraft) -> String {
    format!("mailto:{REPORT_EMAIL}?subject={}&body={}", mailto_encode(REPORT_SUBJECT), mailto_encode(&report_body(d)))
}

/// `YYYY-MM-DDTHH:MM:SSZ` for ms since the epoch (the report's "Reported at").
pub fn iso8601_utc(ms: i64) -> String {
    let (y, mo, d, h, mi, s) = utc_parts(ms.div_euclid(1000));
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

// MARK: - Removing a participant from a call

/// Whether a host can remove a participant from a call through the relay's HTTP API
/// ([`crate::relay::api::kick_participant`]). It can, as the call page does it: the request names the host's
/// call-page participant id (`actorId`), which must be in the call at that moment. The removal is for the current
/// call only; the person can come back with the link (to the waiting room when it is on). See README.md.
pub fn can_kick_via_api() -> bool {
    true
}

#[cfg(test)]
#[path = "moderation_tests.rs"]
mod tests;
