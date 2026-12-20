//! COM42 (calls and chats) for Android over com42-core: `CallsEngine` keeps the rooms and messages of this device
//! (`comstore.json` and `Files/`, the Mac/iOS format), the Dannie ID profile (`account.json`) and tokens
//! (`tokens.json`, readable only by the app) in one folder; talks to the relay on com.off42.cc (send, sync, files,
//! presence, call invitations) and signs in at login.dannie.cc through the system browser with PKCE and a
//! loopback redirect (RFC 8252). Calls themselves run in the relay's call page (`call_page_url`), which Android
//! shows in a WebView. Free functions build and read join links.
//!
//! Every call blocks. Kotlin calls the engine from a background dispatcher; network calls hold the store while
//! they run, except `wait_for_sign_in`, which can be stopped with `cancel_sign_in` from another thread. Relay and
//! sign-in calls are not in the iOS store engine (it has its own Swift networking).
//!
//! Privacy: the relay receives only the Dannie ID, the display name, room slugs and what is sent to a room; address
//! books, email addresses and phone numbers never leave the device. Saved Messages are not sent at all.
//!
//! Credentials (relay of 2026-12-20): signed in, every request carries the login.dannie.cc access token; room
//! requests without an account use a room token (`rt1.…`, 12 h) the engine fetches, keeps in memory and renews.
//! Rooms this device organises keep their host key (`hostToken` in `comstore.json`); the relay stores only its hash.

use std::sync::atomic::AtomicBool;
#[cfg(not(target_os = "ios"))]
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use com42_core as core;
use com42_core::account::{self, Account};
use com42_core::{links, ComStore};

use crate::comm::{invalid, lock, CommResult};

// MARK: - Records

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum CallsRoomKind {
    /// A group chat.
    #[default]
    Channel,
    /// A conversation with one person.
    Direct,
    /// A call room (quick meeting).
    Meeting,
    /// Saved Messages (notes to self).
    Saved,
}

impl From<core::RoomKind> for CallsRoomKind {
    fn from(k: core::RoomKind) -> Self {
        match k {
            core::RoomKind::Channel => Self::Channel,
            core::RoomKind::Direct => Self::Direct,
            core::RoomKind::Meeting => Self::Meeting,
            core::RoomKind::Saved => Self::Saved,
        }
    }
}

impl From<CallsRoomKind> for core::RoomKind {
    fn from(k: CallsRoomKind) -> Self {
        match k {
            CallsRoomKind::Channel => Self::Channel,
            CallsRoomKind::Direct => Self::Direct,
            CallsRoomKind::Meeting => Self::Meeting,
            CallsRoomKind::Saved => Self::Saved,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallsDeliveryStatus {
    /// Not on the relay yet.
    Pending,
    Sent,
    Delivered,
    Read,
}

impl From<core::DeliveryStatus> for CallsDeliveryStatus {
    fn from(s: core::DeliveryStatus) -> Self {
        match s {
            core::DeliveryStatus::Pending => Self::Pending,
            core::DeliveryStatus::Sent => Self::Sent,
            core::DeliveryStatus::Delivered => Self::Delivered,
            core::DeliveryStatus::Read => Self::Read,
        }
    }
}

/// An emoji and who reacted with it (display names).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsReaction {
    pub emoji: String,
    pub actors: Vec<String>,
}

fn reactions(list: Vec<core::Reaction>) -> Vec<CallsReaction> {
    list.into_iter().map(|r| CallsReaction { emoji: r.emoji, actors: r.actors }).collect()
}

/// A chat message (also call events, as system messages).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsMessage {
    pub id: String,
    pub room_id: String,
    pub sender: String,
    pub sender_id: Option<String>,
    pub body: String,
    /// "HH:mm" (UTC from the relay), as on the Mac and iOS.
    pub timestamp_iso: String,
    pub is_system: bool,
    pub reply_to_id: Option<String>,
    pub reply_preview: Option<String>,
    pub attachment_name: Option<String>,
    pub file_id: Option<String>,
    pub file_size: Option<i64>,
    /// The file in `Files/` once sent or downloaded.
    pub local_file_path: Option<String>,
    pub delivery_status: Option<CallsDeliveryStatus>,
    pub reactions: Vec<CallsReaction>,
    pub deleted: bool,
    pub received_at_ms: i64,
}

impl From<core::ChatMessage> for CallsMessage {
    fn from(m: core::ChatMessage) -> Self {
        Self {
            id: m.id,
            room_id: m.room_id,
            sender: m.sender,
            sender_id: m.sender_id,
            body: m.body,
            timestamp_iso: m.timestamp_iso,
            is_system: m.is_system,
            reply_to_id: m.reply_to_id,
            reply_preview: m.reply_preview,
            attachment_name: m.attachment_name,
            file_id: m.file_id,
            file_size: m.file_size,
            local_file_path: m.local_file_path,
            delivery_status: m.delivery_status.map(Into::into),
            reactions: reactions(m.reactions),
            deleted: m.deleted,
            received_at_ms: m.received_at_ms,
        }
    }
}

fn messages(list: Vec<core::ChatMessage>) -> Vec<CallsMessage> {
    list.into_iter().map(Into::into).collect()
}

/// A room: a chat, a direct conversation, a call room or Saved Messages.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsRoom {
    pub id: String,
    /// The relay room name, also the last part of the join link.
    pub slug: String,
    pub title: String,
    pub kind: CallsRoomKind,
    pub participants: Vec<String>,
    /// Whether this device organises the room (it has the host token, which is never exposed).
    pub is_host: bool,
    pub peer_user_id: Option<String>,
    pub last_message_preview: Option<String>,
    pub last_message_time: Option<String>,
    pub unread_count: i64,
}

impl From<core::Room> for CallsRoom {
    fn from(r: core::Room) -> Self {
        Self {
            id: r.id,
            slug: r.slug,
            title: r.title,
            kind: r.kind.into(),
            participants: r.participants,
            is_host: r.host_token.as_deref().is_some_and(|t| !t.is_empty()),
            peer_user_id: r.peer_user_id,
            last_message_preview: r.last_message_preview,
            last_message_time: r.last_message_time,
            unread_count: r.unread_count,
        }
    }
}

fn rooms(list: Vec<core::Room>) -> Vec<CallsRoom> {
    list.into_iter().map(Into::into).collect()
}

/// The device's relay settings and identity.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsServerConfig {
    /// "https://com.off42.cc".
    pub public_base_url: String,
    pub sfu_ws_url: String,
    pub display_name: String,
    pub my_phone: String,
    pub my_username: String,
    /// The Dannie ID (`sub`); empty when signed out.
    pub my_user_id: String,
    pub my_phone_hash: String,
    pub always_relay_when_offline: bool,
}

impl From<core::ServerConfig> for CallsServerConfig {
    fn from(c: core::ServerConfig) -> Self {
        Self {
            public_base_url: c.public_base_url,
            sfu_ws_url: c.sfu_ws_url,
            display_name: c.display_name,
            my_phone: c.my_phone,
            my_username: c.my_username,
            my_user_id: c.my_user_id,
            my_phone_hash: c.my_phone_hash,
            always_relay_when_offline: c.always_relay_when_offline,
        }
    }
}

impl From<CallsServerConfig> for core::ServerConfig {
    fn from(c: CallsServerConfig) -> Self {
        core::ServerConfig {
            public_base_url: c.public_base_url,
            sfu_ws_url: c.sfu_ws_url,
            display_name: c.display_name,
            my_phone: c.my_phone,
            my_username: c.my_username,
            my_user_id: c.my_user_id,
            my_phone_hash: c.my_phone_hash,
            always_relay_when_offline: c.always_relay_when_offline,
        }
    }
}

/// The optional parts of a new message.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsMessageDraft {
    pub body: String,
    /// The message answered (its preview is filled in).
    pub reply_to_id: Option<String>,
    pub is_system: bool,
}

/// Presence of a person.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsPresence {
    pub user_id: String,
    pub online: bool,
    pub last_seen: i64,
    pub in_call: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallsCallEventType {
    Ring,
    Accept,
    Decline,
    Cancel,
    Other,
}

/// An incoming call event (polled with `events`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CallsCallEvent {
    pub id: String,
    pub event_type: CallsCallEventType,
    pub raw_type: String,
    pub from_user_id: String,
    pub from_name: String,
    pub to_user_id: String,
    pub room_slug: String,
    pub audio_only: bool,
    /// A quick reply sent with a decline ("Can't talk now").
    pub quick_text: String,
    pub created_at: i64,
}

impl From<core::CallEvent> for CallsCallEvent {
    fn from(e: core::CallEvent) -> Self {
        Self {
            id: e.id,
            event_type: match e.event_type {
                core::CallEventType::Ring => CallsCallEventType::Ring,
                core::CallEventType::Accept => CallsCallEventType::Accept,
                core::CallEventType::Decline => CallsCallEventType::Decline,
                core::CallEventType::Cancel => CallsCallEventType::Cancel,
                core::CallEventType::Other => CallsCallEventType::Other,
            },
            raw_type: e.raw_type,
            from_user_id: e.from_user_id,
            from_name: e.from_name,
            to_user_id: e.to_user_id,
            room_slug: e.room_slug,
            audio_only: e.audio_only,
            quick_text: e.quick_text,
            created_at: e.created_at,
        }
    }
}

/// The answer to ringing someone.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsCallInviteResult {
    pub call_id: String,
    pub target_online: bool,
    pub target_busy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallsCallResponse {
    Accept,
    Decline,
    Cancel,
    Busy,
}

impl From<CallsCallResponse> for core::CallResponse {
    fn from(r: CallsCallResponse) -> Self {
        match r {
            CallsCallResponse::Accept => Self::Accept,
            CallsCallResponse::Decline => Self::Decline,
            CallsCallResponse::Cancel => Self::Cancel,
            CallsCallResponse::Busy => Self::Busy,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallsCallLogKind {
    MissedVoice,
    MissedVideo,
    Ended,
    Joined,
    Left,
}

/// An entry of the calls history.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CallsCallLogEntry {
    pub id: String,
    pub room_id: String,
    pub room_slug: String,
    pub room_title: String,
    pub kind: CallsCallLogKind,
    pub person: Option<String>,
    /// The event text in the language it was stored in.
    pub text: String,
    pub time: String,
}

/// A room as the relay sees it (for the rooms list).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsRoomSummary {
    pub slug: String,
    pub active_call_peers: i64,
    pub message_count: i64,
    pub last_sender: Option<String>,
    pub last_body: Option<String>,
    pub last_time: Option<String>,
}

/// An account found by its exact Dannie ID (`lookup`).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsDirectoryMatch {
    /// The account `sub`: what `call_invite` and `presence` take.
    pub user_id: String,
    /// `DN-XXXXXXXXXX`.
    pub dncc_id: String,
    pub display_name: String,
    pub online: bool,
}

/// A person in a room (`room_members`).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsRoomMember {
    /// The account `sub`, or `g:<id>` for a guest: what `remove_member`/`ban_member` take.
    pub id: String,
    /// `user` (an account) or `guest`.
    pub kind: String,
    pub name: String,
    pub is_host: bool,
}

/// Someone the host banned from a room.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsRoomBan {
    /// What `unban_member` takes.
    pub id: String,
    pub name: String,
    /// ms since the epoch.
    pub at: i64,
}

/// The people of a room as the relay sees them.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsRoomMembers {
    /// This device is the room's host (it may remove, ban and unban).
    pub is_host: bool,
    pub host_id: Option<String>,
    pub members: Vec<CallsRoomMember>,
    /// Only the host gets this list.
    pub bans: Vec<CallsRoomBan>,
    /// This device's own member id in the room (no host actions on it).
    pub my_member_id: String,
}

/// The answer to `remove_member` / `ban_member` / `unban_member`.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsRoomHostResult {
    /// The member removed or banned (empty for unban).
    pub member_id: String,
    /// After a ban: whether the waiting room is on now.
    pub waiting_room: Option<bool>,
}

/// A room token (`rt1.…`) for one room: send as `Authorization: Bearer` to that room's endpoints only.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsRoomToken {
    pub token: String,
    /// ms since the epoch.
    pub expires_at: i64,
    /// The member id it stands for (account `sub` or `g:<id>`).
    pub principal: String,
    pub is_host: bool,
}

/// A file a sync downloaded, or could not download.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsFileResult {
    pub message_id: String,
    /// The local path, or the error.
    pub detail: String,
}

/// What one `sync_room` did.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsSyncOutcome {
    /// People in the room's call right now.
    pub active_call_peers: i64,
    /// The room's call ended.
    pub closed: bool,
    pub new_message_ids: Vec<String>,
    pub updated_message_ids: Vec<String>,
    pub acked_message_ids: Vec<String>,
    pub downloaded: Vec<CallsFileResult>,
    /// Retried on the next sync.
    pub download_errors: Vec<CallsFileResult>,
}

/// The signed-in person (no email or phone: those stay on login.dannie.cc).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsProfile {
    /// Dannie ID (`sub`); empty when signed out.
    pub user_id: String,
    /// `DN-XXXXXXXXXX`.
    pub dncc_id: String,
    pub display_name: String,
    pub calls_allowed: bool,
}

impl From<account::Profile> for CallsProfile {
    fn from(p: account::Profile) -> Self {
        Self { user_id: p.user_id, dncc_id: p.dncc_id, display_name: p.display_name, calls_allowed: p.calls_allowed }
    }
}

/// What the browser sign-in opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallsSignInAction {
    /// Sign in (or create a Dannie ID).
    SignIn,
    /// The "Account & contacts" page: email, phone and Dannie ID (`kc_action=dncc-passport`).
    AccountContacts,
    /// Account deletion (`kc_action=zp-delete-account`); sign out afterwards.
    DeleteAccount,
}

#[cfg(not(target_os = "ios"))]
fn kc_action(action: CallsSignInAction) -> Option<&'static str> {
    match action {
        CallsSignInAction::SignIn => None,
        CallsSignInAction::AccountContacts => Some(account::KC_ACTION_ACCOUNT_CONTACTS),
        CallsSignInAction::DeleteAccount => Some(account::KC_ACTION_DELETE_ACCOUNT),
    }
}

/// A browser sign-in in progress: open `authorize_url` in the system browser (Custom Tabs), then call
/// `wait_for_sign_in`. The browser comes back to `redirect_uri` (http://localhost:<port>/callback on this device).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsSignIn {
    pub authorize_url: String,
    pub redirect_uri: String,
}

/// Texts of the page the browser shows after the redirect, in the app's language (empty = English).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsCallbackPage {
    /// BCP 47 language.
    pub lang: String,
    pub title: String,
    pub heading: String,
    pub message: String,
    pub failure_heading: String,
    pub failure_message: String,
}

impl From<CallsCallbackPage> for account::CallbackPage {
    fn from(p: CallsCallbackPage) -> Self {
        let d = account::CallbackPage::default();
        let or = |v: String, default: String| if v.trim().is_empty() { default } else { v };
        account::CallbackPage {
            lang: or(p.lang, d.lang),
            title: or(p.title, d.title),
            heading: or(p.heading, d.heading),
            message: or(p.message, d.message),
            failure_heading: or(p.failure_heading, d.failure_heading),
            failure_message: or(p.failure_message, d.failure_message),
        }
    }
}

/// A PKCE pair and state for apps that run the OIDC flow with their own redirect (`calls_authorize_url`).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsPkce {
    pub verifier: String,
    pub challenge: String,
    pub state: String,
}

/// The fields of a calendar invitation a chat card shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsInvitation {
    pub title: Option<String>,
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub url: Option<String>,
    pub join_link: Option<String>,
}

/// Chat export formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallsChatFormat {
    Text,
    Html,
    /// The `com42-chat` JSON archive (`import_chat` reads it back).
    Json,
}

// MARK: - Engine

struct CallsState {
    store: ComStore,
    account: Account,
    /// Host keys and room tokens of this device (shared by the clones `relay` hands out).
    #[cfg(not(target_os = "ios"))]
    relay: core::relay::RelayClient,
}

/// The COM42 data of this device. Thread-safe; every call blocks.
#[derive(uniffi::Object)]
pub struct CallsEngine {
    state: Mutex<CallsState>,
    /// The browser sign-in waiting for its redirect.
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    sign_in: Mutex<Option<account::SignInSession>>,
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    cancel: AtomicBool,
}

impl CallsEngine {
    fn with<T>(&self, f: impl FnOnce(&mut CallsState) -> Result<T, core::ComError>) -> CommResult<T> {
        f(&mut lock(&self.state)).map_err(Into::into)
    }

    fn view<T>(&self, f: impl FnOnce(&CallsState) -> T) -> T {
        f(&lock(&self.state))
    }
}

fn room_of(store: &ComStore, room_id: &str) -> Result<core::Room, core::ComError> {
    store.room(room_id).cloned().ok_or_else(|| core::ComError::NotFound(room_id.to_string()))
}

fn page_options(
    s: &CallsState,
    audio_only: bool,
    calling_name: Option<String>,
    room_token: Option<String>,
) -> links::CallPageOptions {
    links::CallPageOptions {
        display_name: s.store.config.display_name.clone(),
        audio_only,
        calling_name: calling_name.filter(|n| !n.is_empty()),
        autojoin: true,
        room_token,
    }
}

#[uniffi::export]
impl CallsEngine {
    /// Opens (or creates) the COM42 folder (Android: `filesDir/COM42`). A damaged `comstore.json` fails with
    /// `Format` and is left untouched.
    #[uniffi::constructor]
    pub fn open(dir: String) -> CommResult<Arc<Self>> {
        let store = ComStore::open(&dir)?;
        let account = Account::open_with_file_tokens(&dir)?;
        #[cfg(not(target_os = "ios"))]
        let relay = core::relay::RelayClient::new(&store.config.base_url());
        Ok(Arc::new(Self {
            state: Mutex::new(CallsState {
                store,
                account,
                #[cfg(not(target_os = "ios"))]
                relay,
            }),
            sign_in: Mutex::new(None),
            cancel: AtomicBool::new(false),
        }))
    }

    /// The folder of received and sent files.
    pub fn files_dir(&self) -> String {
        self.view(|s| s.store.files_dir().to_string_lossy().into_owned())
    }

    pub fn config(&self) -> CallsServerConfig {
        self.view(|s| s.store.config.clone()).into()
    }

    pub fn set_config(&self, config: CallsServerConfig) -> CommResult<()> {
        self.with(|s| {
            s.store.set_config(config.into())?;
            // Another relay: its own room tokens.
            #[cfg(not(target_os = "ios"))]
            if s.relay.base_url() != s.store.config.base_url() {
                s.relay = core::relay::RelayClient::new(&s.store.config.base_url());
            }
            Ok(())
        })
    }

    /// Sets the name others see (stored in the config).
    pub fn set_display_name(&self, name: String) -> CommResult<()> {
        self.with(|s| {
            let mut c = s.store.config.clone();
            c.display_name = name.trim().to_string();
            s.store.set_config(c)
        })
    }

    // Rooms

    /// Rooms, most recent first as stored.
    pub fn rooms(&self) -> Vec<CallsRoom> {
        rooms(self.view(|s| s.store.rooms().to_vec()))
    }

    pub fn room(&self, room_id: String) -> Option<CallsRoom> {
        self.view(|s| s.store.room(&room_id).cloned()).map(Into::into)
    }

    pub fn room_by_slug(&self, slug: String) -> Option<CallsRoom> {
        self.view(|s| s.store.room_by_slug(&slug).cloned()).map(Into::into)
    }

    /// The room for a slug or join link, created if missing (joining a link: `as_host` false).
    pub fn ensure_room(&self, slug_or_link: String, title: Option<String>, kind: CallsRoomKind, as_host: bool) -> CommResult<CallsRoom> {
        let slug = links::parse_invite_slug(&slug_or_link).unwrap_or(slug_or_link);
        if slug.trim().is_empty() {
            return Err(invalid("Enter a room name or a join link"));
        }
        self.with(|s| s.store.ensure_room(&slug, title.as_deref(), kind.into(), as_host)).map(Into::into)
    }

    /// A new call room organised by this device (register it with `register_room` before sharing the link).
    pub fn create_quick_meeting(&self, title: Option<String>) -> CommResult<CallsRoom> {
        self.with(|s| s.store.create_quick_meeting(title.as_deref())).map(Into::into)
    }

    pub fn ensure_saved_messages_room(&self, title: String) -> CommResult<CallsRoom> {
        self.with(|s| s.store.ensure_saved_messages_room(&title)).map(Into::into)
    }

    /// The conversation with a person (by Dannie ID; `fallback_slug` for people without one).
    pub fn open_direct_chat(&self, peer_user_id: Option<String>, peer_name: String, fallback_slug: String) -> CommResult<CallsRoom> {
        self.with(|s| s.store.open_direct_chat(peer_user_id.as_deref(), &peer_name, &fallback_slug)).map(Into::into)
    }

    pub fn rename_room(&self, room_id: String, title: String) -> CommResult<()> {
        self.with(|s| s.store.rename_room(&room_id, &title))
    }

    /// Removes the room and its messages from this device.
    pub fn delete_room(&self, room_id: String) -> CommResult<()> {
        self.with(|s| s.store.delete_room(&room_id))
    }

    pub fn mark_read(&self, room_id: String) -> CommResult<()> {
        self.with(|s| s.store.mark_read(&room_id))
    }

    pub fn total_unread(&self) -> i64 {
        self.view(|s| s.store.total_unread())
    }

    // Messages

    pub fn messages(&self, room_id: String) -> Vec<CallsMessage> {
        messages(self.view(|s| s.store.messages_for(&room_id)))
    }

    pub fn message(&self, id: String) -> Option<CallsMessage> {
        self.view(|s| s.store.message(&id).cloned()).map(Into::into)
    }

    /// Writes a message locally (pending); `send_message` delivers it.
    pub fn add_message(&self, room_slug: String, draft: CallsMessageDraft) -> CommResult<CallsMessage> {
        let d = core::MessageDraft {
            body: draft.body,
            reply_to_id: draft.reply_to_id,
            is_system: draft.is_system,
            ..Default::default()
        };
        self.with(|s| s.store.add_message(&room_slug, d)).map(Into::into)
    }

    /// Copies a file into `Files/` and writes a message carrying it (pending); `send_file` uploads and sends it.
    pub fn add_file_message(&self, room_slug: String, source_path: String, body: String) -> CommResult<CallsMessage> {
        let path = std::path::Path::new(&source_path);
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
        self.with(|s| {
            let file_id = links::new_file_id();
            let (local, size) = s.store.save_local_file_copy(path, &file_id)?;
            s.store.add_message(
                &room_slug,
                core::MessageDraft {
                    body,
                    attachment_name: Some(name),
                    file_id: Some(file_id),
                    file_size: Some(size),
                    local_file_path: Some(local),
                    ..Default::default()
                },
            )
        })
        .map(Into::into)
    }

    /// Toggles my reaction locally (`react` also tells the relay).
    pub fn toggle_reaction(&self, message_id: String, emoji: String) -> CommResult<Vec<CallsReaction>> {
        self.with(|s| {
            let actor = s.store.config.display_name.clone();
            s.store.toggle_reaction(&message_id, &emoji, &actor)
        })
        .map(reactions)
    }

    /// Marks a message deleted on this device ("This message was deleted").
    pub fn mark_deleted(&self, message_id: String) -> CommResult<()> {
        self.with(|s| s.store.mark_deleted(&message_id))
    }

    /// Removes a message from this device without a trace.
    pub fn remove_message(&self, message_id: String) -> CommResult<()> {
        self.with(|s| s.store.remove_message(&message_id))
    }

    /// The calls history, newest first.
    pub fn call_log(&self) -> Vec<CallsCallLogEntry> {
        self.view(|s| s.store.call_log())
            .into_iter()
            .map(|e| CallsCallLogEntry {
                id: e.id,
                room_id: e.room_id,
                room_slug: e.room_slug,
                room_title: e.room_title,
                kind: match e.kind {
                    core::CallLogKind::MissedVoice => CallsCallLogKind::MissedVoice,
                    core::CallLogKind::MissedVideo => CallsCallLogKind::MissedVideo,
                    core::CallLogKind::Ended => CallsCallLogKind::Ended,
                    core::CallLogKind::Joined => CallsCallLogKind::Joined,
                    core::CallLogKind::Left => CallsCallLogKind::Left,
                },
                person: e.person,
                text: e.text,
                time: e.time,
            })
            .collect()
    }

    /// The chat as text, HTML or the JSON archive; call event texts in `lang` ("en", "ru", ...).
    pub fn export_chat(&self, room_id: String, format: CallsChatFormat, lang: String) -> CommResult<String> {
        self.with(|s| {
            let room = room_of(&s.store, &room_id)?;
            let list = s.store.messages_for(&room_id);
            let opts = core::interchange::ExportOptions {
                base_url: s.store.config.base_url(),
                lang: if lang.is_empty() { "en".into() } else { lang },
            };
            Ok(match format {
                CallsChatFormat::Text => core::interchange::export_text(&room, &list, &opts),
                CallsChatFormat::Html => core::interchange::export_html(&room, &list, &opts),
                CallsChatFormat::Json => core::interchange::export_json(&room, &list),
            })
        })
    }

    /// Imports a `com42-chat` JSON archive; returns the number of messages added.
    pub fn import_chat(&self, json: String) -> CommResult<i64> {
        let archive = core::interchange::import_json(&json)?;
        self.with(|s| s.store.import_archive(archive))
    }

    /// The file name to suggest for an export of the room.
    pub fn export_file_name(&self, room_id: String) -> CommResult<String> {
        self.with(|s| Ok(core::interchange::safe_file_name(&room_of(&s.store, &room_id)?.title)))
    }

    /// A calendar invitation (.ics) for a call in this room: next full hour, 30 minutes, `title` "" = "Call: <room>".
    pub fn call_invitation_ics(&self, room_id: String, title: String, start: i64, minutes: i64, notes_template: String) -> CommResult<String> {
        self.with(|s| {
            let room = room_of(&s.store, &room_id)?;
            let now = core::now_ms() / 1000;
            let mut d = core::interchange::CallEventDraft::for_room(&room, &s.store.config.base_url(), now);
            if !title.trim().is_empty() {
                d.title = title;
            }
            if start > 0 {
                d.start = start;
            }
            if minutes > 0 {
                d.minutes = minutes;
            }
            if !notes_template.trim().is_empty() {
                d.notes_template = notes_template;
            }
            Ok(core::interchange::call_event_ics(&d, &format!("{}@off42.cc", links::new_message_id()), now))
        })
    }

    // Links

    /// The link to share for a room (`https://com.off42.cc/join/<slug>`).
    pub fn invite_link(&self, room_id: String) -> CommResult<String> {
        self.with(|s| Ok(links::invite_link(&s.store.config.base_url(), &room_of(&s.store, &room_id)?.slug)))
    }

    /// The relay's call page for a room, to load in a WebView (camera/microphone permissions granted), without
    /// network: for rooms this device organises it carries the host key in the fragment (`#hk=…`), so never share
    /// it; share `invite_link`. The page then needs a credential: set `window.COM42_BEARER` to the access token in
    /// the WebView when signed in, or use `call_page_url_with_credentials` (adds a room token `#rt=…`).
    pub fn call_page_url(&self, room_id: String, audio_only: bool, calling_name: Option<String>) -> CommResult<String> {
        self.with(|s| {
            let room = room_of(&s.store, &room_id)?;
            Ok(links::call_page_url(&s.store.config.base_url(), &room, &page_options(s, audio_only, calling_name, None)))
        })
    }

    // Dannie ID (local part)

    pub fn is_signed_in(&self) -> bool {
        self.view(|s| s.account.is_signed_in())
    }

    pub fn profile(&self) -> CallsProfile {
        self.view(|s| s.account.profile().clone()).into()
    }

    /// Forgets the Dannie ID on this device (profile, tokens, the relay identity) and, where networking is built
    /// in, ends the login.dannie.cc session (best effort: offline sign-out still succeeds).
    pub fn sign_out(&self) -> CommResult<()> {
        // The relay directory entry goes too (best effort, with the still valid access token), and room tokens of
        // this account are dropped.
        #[cfg(not(target_os = "ios"))]
        {
            let client = self.view(|s| (s.account.is_signed_in().then(|| relay(s)), s.relay.clone()));
            if let Some(r) = client.0 {
                let _ = r.unlink_identity();
            }
            client.1.forget_room_tokens();
        }
        let refresh = self.with(|s| {
            let refresh = s.account.sign_out()?;
            let mut c = s.store.config.clone();
            c.my_user_id.clear();
            s.store.set_config(c)?;
            Ok(refresh)
        })?;
        #[cfg(not(target_os = "ios"))]
        if let Some(token) = refresh {
            let _ = account::TokenClient::production().logout(&token);
        }
        #[cfg(target_os = "ios")]
        let _ = refresh;
        Ok(())
    }
}

/// The relay (com.off42.cc) and login.dannie.cc. Not in the iOS store engine.
#[cfg(not(target_os = "ios"))]
#[uniffi::export]
impl CallsEngine {
    /// Marks this user online for 45 s (call every ~30 s while the app is open). False when the relay refused.
    /// Needs the account (`NotSignedIn` otherwise).
    pub fn heartbeat(&self) -> CommResult<bool> {
        self.with(|s| relay(s).heartbeat())
    }

    /// Creates/refreshes this account's directory entry on the relay (`sync-dnn`): the relay takes the Dannie ID and
    /// `sub` from the access token; only the display name is sent. True when the relay stored it.
    pub fn sync_identity(&self) -> CommResult<bool> {
        self.with(|s| {
            let (user, _dncc, name) = s.account.relay_identity();
            if user.is_empty() || !s.account.is_signed_in() {
                return Err(core::ComError::NotSignedIn);
            }
            let name = if s.store.config.display_name.is_empty() { name } else { s.store.config.display_name.clone() };
            relay(s).sync_identity(&name).map(|u| !u.user_id.is_empty())
        })
    }

    /// Removes this account's directory entry from the relay (`unlink-dnn`; `sign_out` does it too). True when
    /// there was one.
    pub fn unlink_identity(&self) -> CommResult<bool> {
        self.with(|s| relay(s).unlink_identity())
    }

    /// Finds an account by its exact Dannie ID (`DN-XXXXXXXXXX`, spaces/dashes/case tolerated; anything else is
    /// `InvalidInput`). Needs the account; the relay allows 20 lookups per 10 minutes (`Relay { rate_limited }`).
    pub fn lookup(&self, dncc_id: String) -> CommResult<Option<CallsDirectoryMatch>> {
        self.with(|s| relay(s).lookup(&dncc_id)).map(|m| {
            m.map(|m| CallsDirectoryMatch {
                user_id: m.user_id,
                dncc_id: m.dncc_id,
                display_name: m.display_name,
                online: m.online,
            })
        })
    }

    /// A room token for a room (fetched or renewed when needed; the account's when signed in, else this device's
    /// guest identity, or the host with the room's host key). For WebView glue that talks to the room itself.
    pub fn room_token(&self, room_id: String) -> CommResult<CallsRoomToken> {
        self.with(|s| {
            let room = room_of(&s.store, &room_id)?;
            let r = relay(s);
            r.remember_room(&room, &s.store.config.display_name);
            r.room_token(&room.slug)
        })
        .map(|t| CallsRoomToken { token: t.token, expires_at: t.expires_at, principal: t.principal, is_host: t.is_host })
    }

    /// `call_page_url` plus a room token in the fragment (`#hk=…&rt=…`): the page is then this device (the host for
    /// rooms it organises) without `window.COM42_BEARER`. The account access token is never put into the URL.
    pub fn call_page_url_with_credentials(
        &self,
        room_id: String,
        audio_only: bool,
        calling_name: Option<String>,
    ) -> CommResult<String> {
        self.with(|s| {
            let room = room_of(&s.store, &room_id)?;
            let r = relay(s);
            r.remember_room(&room, &s.store.config.display_name);
            let creds = r.call_page_credentials(&room.slug)?;
            let opts = page_options(s, audio_only, calling_name, creds.room_token);
            Ok(links::call_page_url(&s.store.config.base_url(), &room, &opts))
        })
    }

    /// The people of a room; the host also gets the banned list.
    pub fn room_members(&self, room_id: String) -> CommResult<CallsRoomMembers> {
        self.with(|s| {
            let room = room_of(&s.store, &room_id)?;
            let r = relay(s);
            r.remember_room(&room, &s.store.config.display_name);
            let m = r.members(&room.slug)?;
            Ok(CallsRoomMembers {
                is_host: m.is_host,
                host_id: m.host_id,
                members: m
                    .members
                    .into_iter()
                    .map(|m| CallsRoomMember { id: m.id, kind: m.kind, name: m.name, is_host: m.is_host })
                    .collect(),
                bans: m.bans.into_iter().map(|b| CallsRoomBan { id: b.id, name: b.name, at: b.at }).collect(),
                my_member_id: r.my_member_id(&room.slug, &s.store.config.my_user_id),
            })
        })
    }

    /// Host only: removes a member (`id` from `room_members`) from the room; they may come back with the link.
    pub fn remove_member(&self, room_id: String, member_id: String) -> CommResult<CallsRoomHostResult> {
        self.host_action(room_id, core::relay::api::RoomHostAction::Remove, member_id)
    }

    /// Host only: removes a member and keeps them out of the room (a banned guest also turns the waiting room on).
    pub fn ban_member(&self, room_id: String, member_id: String) -> CommResult<CallsRoomHostResult> {
        self.host_action(room_id, core::relay::api::RoomHostAction::Ban, member_id)
    }

    /// Host only: lifts a ban (`id` from `CallsRoomMembers::bans`).
    pub fn unban_member(&self, room_id: String, member_id: String) -> CommResult<CallsRoomHostResult> {
        self.host_action(room_id, core::relay::api::RoomHostAction::Unban, member_id)
    }

    /// Registers a room this device organises on the relay (with a waiting room), before its link is shared.
    pub fn register_room(&self, room_id: String, waiting_room: bool) -> CommResult<()> {
        self.with(|s| {
            let room = room_of(&s.store, &room_id)?;
            let token = room
                .host_token
                .clone()
                .filter(|t| !t.is_empty())
                .ok_or_else(|| core::ComError::InvalidInput("this device does not organise the room".into()))?;
            relay(s).create_room(&room.slug, &token, &s.store.config.display_name, waiting_room).map(|_| ())
        })
    }

    /// Sends a stored message (`add_message`) and marks it sent.
    pub fn send_message(&self, message_id: String) -> CommResult<()> {
        self.with(|s| relay(s).send_stored(&mut s.store, &message_id))
    }

    /// Uploads a message's file (up to 8 MiB) and sends the message.
    pub fn send_file(&self, message_id: String) -> CommResult<()> {
        self.with(|s| relay(s).send_stored_file(&mut s.store, &message_id))
    }

    /// Polls the room (every few seconds while it is open): new messages and receipts, read acknowledgements (the
    /// relay then purges them) and file downloads into `Files/`.
    pub fn sync_room(&self, room_id: String) -> CommResult<CallsSyncOutcome> {
        self.with(|s| relay(s).sync_room(&mut s.store, &room_id)).map(|o| CallsSyncOutcome {
            active_call_peers: o.active_call_peers,
            closed: o.closed,
            new_message_ids: o.new_message_ids,
            updated_message_ids: o.updated_message_ids,
            acked_message_ids: o.acked_message_ids,
            downloaded: o.downloaded.into_iter().map(|(message_id, detail)| CallsFileResult { message_id, detail }).collect(),
            download_errors: o
                .download_errors
                .into_iter()
                .map(|(message_id, detail)| CallsFileResult { message_id, detail })
                .collect(),
        })
    }

    /// Downloads a message's file into `Files/` now; returns its path.
    pub fn download_file(&self, message_id: String) -> CommResult<String> {
        self.with(|s| {
            let m = s.store.message(&message_id).cloned().ok_or_else(|| core::ComError::NotFound(message_id.clone()))?;
            let room = room_of(&s.store, &m.room_id)?;
            let file_id = m.file_id.clone().filter(|f| !f.is_empty()).ok_or_else(|| {
                core::ComError::InvalidInput("the message has no attachment".into())
            })?;
            let r = relay(s);
            r.remember_room(&room, &s.store.config.display_name);
            let file = r.download_file(&room.slug, &file_id)?;
            let name = m.attachment_name.clone().unwrap_or(file.file_name);
            let path = s.store.save_downloaded_file(&file.data, &file_id, &name)?;
            s.store.set_local_file_path(&message_id, &path)?;
            Ok(path)
        })
    }

    /// Toggles my reaction on the relay and stores the answer.
    pub fn react(&self, message_id: String, emoji: String) -> CommResult<Vec<CallsReaction>> {
        self.with(|s| {
            let m = s.store.message(&message_id).cloned().ok_or_else(|| core::ComError::NotFound(message_id.clone()))?;
            let room = room_of(&s.store, &m.room_id)?;
            let list = if room.kind == core::RoomKind::Saved {
                // Saved Messages stay on this device.
                let actor = s.store.config.display_name.clone();
                s.store.toggle_reaction(&message_id, &emoji, &actor)?
            } else {
                let r = relay(s);
                r.remember_room(&room, &s.store.config.display_name);
                r.react(&room.slug, &message_id, &emoji)?
            };
            s.store.set_reactions(&message_id, list.clone())?;
            Ok(list)
        })
        .map(reactions)
    }

    /// Deletes a message for everyone (relay) and marks it deleted here.
    pub fn delete_message_everywhere(&self, message_id: String) -> CommResult<()> {
        self.with(|s| {
            let m = s.store.message(&message_id).cloned().ok_or_else(|| core::ComError::NotFound(message_id.clone()))?;
            let room = room_of(&s.store, &m.room_id)?;
            if room.kind != core::RoomKind::Saved {
                let r = relay(s);
                r.remember_room(&room, &s.store.config.display_name);
                r.delete_message(&room.slug, &message_id)?;
            }
            s.store.mark_deleted(&message_id)
        })
    }

    /// The relay's view of rooms (call participants, last message).
    pub fn room_summaries(&self, slugs: Vec<String>) -> CommResult<Vec<CallsRoomSummary>> {
        self.with(|s| relay(s).room_summaries(&slugs)).map(|v| {
            v.into_iter()
                .map(|r| CallsRoomSummary {
                    slug: r.slug,
                    active_call_peers: r.active_call_peers,
                    message_count: r.message_count,
                    last_sender: r.last_sender,
                    last_body: r.last_body,
                    last_time: r.last_time,
                })
                .collect()
        })
    }

    /// Who of these accounts (`sub`) is online or in a call. Needs the account (an empty list needs nothing).
    pub fn presence(&self, user_ids: Vec<String>) -> CommResult<Vec<CallsPresence>> {
        self.with(|s| relay(s).presence(&user_ids)).map(|v| {
            v.into_iter()
                .map(|p| CallsPresence { user_id: p.user_id, online: p.online, last_seen: p.last_seen, in_call: p.in_call })
                .collect()
        })
    }

    /// Tells the relay this user is in a call (`room_slug`) or no longer (None).
    pub fn set_in_call(&self, room_slug: Option<String>) -> CommResult<()> {
        self.with(|s| relay(s).set_in_call(room_slug.as_deref()))
    }

    /// Rings an account (`sub`, e.g. from `lookup`) to join a room. Needs the account: the relay takes the caller
    /// from the access token.
    pub fn call_invite(&self, to_user_id: String, room_slug: String, audio_only: bool) -> CommResult<CallsCallInviteResult> {
        self.with(|s| relay(s).call_invite(&to_user_id, &room_slug, audio_only, &s.store.config.display_name))
        .map(|r| CallsCallInviteResult { call_id: r.call_id, target_online: r.target_online, target_busy: r.target_busy })
    }

    /// Answers (callee: accept/decline/busy, a decline may carry `quick_text`) or cancels (caller) a ring. The relay
    /// knows the call by `call_id`; `to_user_id` and `room_slug` are no longer sent (kept for API stability).
    pub fn call_respond(
        &self,
        call_id: String,
        to_user_id: String,
        room_slug: String,
        action: CallsCallResponse,
        quick_text: Option<String>,
    ) -> CommResult<()> {
        let _ = (to_user_id, room_slug);
        self.with(|s| relay(s).call_respond(&call_id, action.into(), quick_text.as_deref()))
    }

    /// Pending call events for this user (poll every 2–3 s while signed in; there is no push).
    pub fn events(&self, in_call_room: Option<String>) -> CommResult<Vec<CallsCallEvent>> {
        self.with(|s| relay(s).events(in_call_room.as_deref()))
            .map(|v| v.into_iter().map(Into::into).collect())
    }

    // Dannie ID sign-in

    /// Starts a browser sign-in (or the Account & contacts / account deletion page) at login.dannie.cc: a loopback
    /// listener on 127.0.0.1 waits for the redirect. Open `authorize_url` in the system browser, then call
    /// `wait_for_sign_in`. A new start replaces an unfinished one.
    pub fn start_sign_in(&self, action: CallsSignInAction) -> CommResult<CallsSignIn> {
        let session = account::SignInSession::start(kc_action(action))?;
        let out = CallsSignIn { authorize_url: session.authorize_url.clone(), redirect_uri: session.redirect_uri() };
        self.cancel.store(false, Ordering::SeqCst);
        *lock(&self.sign_in) = Some(session);
        Ok(out)
    }

    /// Waits up to `timeout_secs` (0 = 180) for the browser, answers it with `page`, exchanges the code and stores
    /// the tokens and profile (also as the relay identity). Throws `Cancelled`, `Timeout`, `Auth`, `StateMismatch`.
    pub fn wait_for_sign_in(&self, timeout_secs: u64, page: CallsCallbackPage) -> CommResult<CallsProfile> {
        let session = lock(&self.sign_in).take().ok_or_else(|| invalid("Start the sign-in first"))?;
        let timeout = if timeout_secs == 0 { account::DEFAULT_SIGN_IN_TIMEOUT } else { std::time::Duration::from_secs(timeout_secs) };
        let cancel = &self.cancel;
        let code = session.listener.wait_for_code_cancellable(&session.state, timeout, &page.into(), &|| {
            cancel.load(Ordering::SeqCst)
        })?;
        let tokens = account::TokenClient::new(session.endpoints.clone(), &session.client_id).exchange_code(
            &code,
            &session.redirect_uri(),
            &session.pkce.verifier,
        )?;
        self.apply_tokens(tokens)
    }

    /// Stops `wait_for_sign_in` (the user closed the sign-in screen).
    pub fn cancel_sign_in(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        lock(&self.sign_in).take();
    }

    /// For apps that run the flow with their own registered redirect: exchanges the code and signs in.
    pub fn complete_sign_in(&self, code: String, redirect_uri: String, verifier: String) -> CommResult<CallsProfile> {
        let tokens = account::TokenClient::production().exchange_code(&code, &redirect_uri, &verifier)?;
        self.apply_tokens(tokens)
    }

    /// Refreshes the access token if it expires within a minute; true when it was refreshed.
    pub fn refresh_if_needed(&self) -> CommResult<bool> {
        self.with(|s| account::TokenClient::production().refresh_if_needed(&mut s.account))
    }
}

#[cfg(not(target_os = "ios"))]
impl CallsEngine {
    fn host_action(
        &self,
        room_id: String,
        action: core::relay::api::RoomHostAction,
        member_id: String,
    ) -> CommResult<CallsRoomHostResult> {
        self.with(|s| {
            let room = room_of(&s.store, &room_id)?;
            let r = relay(s);
            r.remember_room(&room, &s.store.config.display_name);
            r.room_host_action(&room.slug, action, &member_id)
        })
        .map(|r| CallsRoomHostResult { member_id: r.member_id, waiting_room: r.waiting_room })
    }

    fn apply_tokens(&self, tokens: account::Tokens) -> CommResult<CallsProfile> {
        self.with(|s| {
            // Room tokens of a previous identity are not this account's.
            s.relay.forget_room_tokens();
            let profile = s.account.apply_tokens(tokens)?;
            s.store.apply_profile(&profile.user_id, &profile.display_name)?;
            Ok(profile)
        })
        .map(Into::into)
    }
}

#[cfg(not(target_os = "ios"))]
fn relay(s: &CallsState) -> core::relay::RelayClient {
    let base = s.store.config.base_url();
    let mut client =
        if s.relay.base_url() == base { s.relay.clone() } else { core::relay::RelayClient::new(&base) };
    client.set_access_token(s.account.access_token());
    client.set_display_name(&s.store.config.display_name);
    client
}

// MARK: - Without a store

/// The default relay, "https://com.off42.cc".
#[uniffi::export]
pub fn calls_default_base_url() -> String {
    links::DEFAULT_BASE_URL.into()
}

/// `<base>/join/<slug>`.
#[uniffi::export]
pub fn calls_invite_link(base_url: String, slug: String) -> String {
    links::invite_link(&base_url, &slug)
}

/// `com42://join/<slug>`.
#[uniffi::export]
pub fn calls_deep_link(slug: String) -> String {
    links::deep_link(&slug)
}

/// The room slug of a join link, deep link or bare slug; None when it is none of them.
#[uniffi::export]
pub fn calls_parse_invite_slug(input: String) -> Option<String> {
    links::parse_invite_slug(&input)
}

/// The first COM42 join link in a text (a calendar note, a mail).
#[uniffi::export]
pub fn calls_join_link_in_text(text: String) -> Option<String> {
    links::join_link_in_text(&text)
}

/// The fields of a calendar invitation (.ics) for a chat card.
#[uniffi::export]
pub fn calls_parse_invitation(ics: String) -> Option<CallsInvitation> {
    core::interchange::parse_ics_summary(&ics).map(|s| CallsInvitation {
        title: s.title,
        start: s.start,
        end: s.end,
        url: s.url,
        join_link: s.join_link,
    })
}

/// Which OFF42 app opens an attachment by extension ("docx" → "DOC42"), if any.
#[uniffi::export]
pub fn calls_app_for_extension(ext: String) -> Option<String> {
    core::interchange::off42_app_for_extension(&ext)
}

/// A PKCE verifier/challenge (S256) and a random state.
#[uniffi::export]
pub fn calls_new_pkce() -> CallsPkce {
    let p = account::Pkce::generate();
    CallsPkce { verifier: p.verifier, challenge: p.challenge, state: account::random_state() }
}

/// The login.dannie.cc authorization URL (client `off42`) for a registered redirect: sign-in, or with `action`
/// the Account & contacts (`kc_action=dncc-passport`) or account deletion (`kc_action=zp-delete-account`) page.
#[uniffi::export]
pub fn calls_authorize_url(redirect_uri: String, state: String, code_challenge: String, action: CallsSignInAction) -> String {
    let endpoints = account::OidcEndpoints::production();
    match action {
        CallsSignInAction::SignIn => account::authorize_url(
            &endpoints,
            account::CLIENT_ID,
            &redirect_uri,
            account::SCOPE,
            &state,
            &code_challenge,
            None,
        ),
        CallsSignInAction::AccountContacts => {
            account::account_contacts_url(&endpoints, account::CLIENT_ID, &redirect_uri, &state, &code_challenge)
        }
        CallsSignInAction::DeleteAccount => {
            account::delete_account_url(&endpoints, account::CLIENT_ID, &redirect_uri, &state, &code_challenge)
        }
    }
}

#[cfg(test)]
#[path = "calls_tests.rs"]
mod tests;
