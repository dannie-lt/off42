//! COM42 rules for people talking to people, for Android (and the iOS store engine): the block list kept on this
//! device per account, reports as a prefilled email to info@dnn.cc (the user sends it), and the terms-of-use
//! acceptance asked before the first message, file or call. Over `com42_core::{moderation, terms}`, with the same
//! files, reasons, report text and terms version as the Mac and iOS apps (`ComSafety.swift`, `ComTerms.swift`).
//!
//! Nothing here touches the network: blocking is local, reports leave only when the user sends the email, and
//! removing someone from a call is done by the host on the call page.

use std::sync::{Arc, Mutex};

use com42_core as core;
use com42_core::moderation::{self, BlockList, PersonRef, ReportDraft, ReportReason};
use com42_core::terms::{self, TermsState};

use crate::calls::{CallsCallEvent, CallsCallEventType, CallsDeliveryStatus, CallsMessage, CallsRoom};
use crate::comm::{lock, CommResult};

/// Someone on the block list.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsBlockedPerson {
    /// A Dannie ID (`sub`), a guest participant id, or `name:<sender>` for someone known only by name.
    pub id: String,
    pub name: String,
    pub blocked_at_ms: i64,
    /// Guests (no account) are blocked only in this room.
    pub room_slug: Option<String>,
    pub is_account: bool,
    /// The entry's key for `unblock_entry` (id, or room and name for people known by name).
    pub key: String,
}

impl From<moderation::BlockedPerson> for CallsBlockedPerson {
    fn from(b: moderation::BlockedPerson) -> Self {
        Self { key: b.key(), id: b.id, name: b.name, blocked_at_ms: b.blocked_at_ms, room_slug: b.room_slug, is_account: b.is_account }
    }
}

/// A person to block or report: an account, a guest of a room, or a sender known by name in a room.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsPersonRef {
    pub id: String,
    pub name: String,
    pub room_slug: Option<String>,
    pub is_account: bool,
}

impl From<PersonRef> for CallsPersonRef {
    fn from(p: PersonRef) -> Self {
        Self { id: p.id, name: p.name, room_slug: p.room_slug, is_account: p.is_account }
    }
}

impl From<CallsPersonRef> for PersonRef {
    fn from(p: CallsPersonRef) -> Self {
        Self { id: p.id, name: p.name, room_slug: p.room_slug, is_account: p.is_account }
    }
}

/// Why a message or person is reported (the Mac/iOS list, in this order).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallsReportReason {
    Spam,
    HarassmentOrHate,
    SexualContent,
    ViolenceOrThreats,
    IllegalContent,
    Other,
}

impl From<CallsReportReason> for ReportReason {
    fn from(r: CallsReportReason) -> Self {
        match r {
            CallsReportReason::Spam => Self::Spam,
            CallsReportReason::HarassmentOrHate => Self::HarassmentOrHate,
            CallsReportReason::SexualContent => Self::SexualContent,
            CallsReportReason::ViolenceOrThreats => Self::ViolenceOrThreats,
            CallsReportReason::IllegalContent => Self::IllegalContent,
            CallsReportReason::Other => Self::Other,
        }
    }
}

impl From<ReportReason> for CallsReportReason {
    fn from(r: ReportReason) -> Self {
        match r {
            ReportReason::Spam => Self::Spam,
            ReportReason::HarassmentOrHate => Self::HarassmentOrHate,
            ReportReason::SexualContent => Self::SexualContent,
            ReportReason::ViolenceOrThreats => Self::ViolenceOrThreats,
            ReportReason::IllegalContent => Self::IllegalContent,
            ReportReason::Other => Self::Other,
        }
    }
}

/// The fields of a report email. Fill `details`, `reporter_id` (DN-…), `reporter_account` (`sub`), `reported_at`
/// (`calls_iso8601_utc`) and `platform` ("COM42 for Android") before `calls_report_mailto`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CallsReportDraft {
    pub reason: CallsReportReason,
    pub details: String,
    pub reporter_id: String,
    pub reporter_account: String,
    pub reported_id: String,
    pub reported_name: String,
    pub reported_is_account: bool,
    pub room_slug: String,
    pub message_id: String,
    pub message_time: String,
    pub message_text: String,
    pub message_attachment: String,
    pub reported_at: String,
    pub platform: String,
}

impl From<ReportDraft> for CallsReportDraft {
    fn from(d: ReportDraft) -> Self {
        Self {
            reason: d.reason.into(),
            details: d.details,
            reporter_id: d.reporter_id,
            reporter_account: d.reporter_account,
            reported_id: d.reported_id,
            reported_name: d.reported_name,
            reported_is_account: d.reported_is_account,
            room_slug: d.room_slug,
            message_id: d.message_id,
            message_time: d.message_time,
            message_text: d.message_text,
            message_attachment: d.message_attachment,
            reported_at: d.reported_at,
            platform: d.platform,
        }
    }
}

impl From<CallsReportDraft> for ReportDraft {
    fn from(d: CallsReportDraft) -> Self {
        Self {
            reason: d.reason.into(),
            details: d.details,
            reporter_id: d.reporter_id,
            reporter_account: d.reporter_account,
            reported_id: d.reported_id,
            reported_name: d.reported_name,
            reported_is_account: d.reported_is_account,
            room_slug: d.room_slug,
            message_id: d.message_id,
            message_time: d.message_time,
            message_text: d.message_text,
            message_attachment: d.message_attachment,
            reported_at: d.reported_at,
            platform: d.platform,
        }
    }
}

/// The accepted terms-of-use version (`"2026-12-20"`, the date it took effect) and when.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CallsTermsAcceptance {
    pub version: String,
    pub accepted_at_ms: i64,
}

impl From<terms::TermsAcceptance> for CallsTermsAcceptance {
    fn from(a: terms::TermsAcceptance) -> Self {
        Self { version: a.version, accepted_at_ms: a.accepted_at_ms }
    }
}

// MARK: - Record conversions back to the core

fn core_message(m: CallsMessage) -> core::ChatMessage {
    core::ChatMessage {
        id: m.id,
        room_id: m.room_id,
        sender: m.sender,
        sender_id: m.sender_id,
        body: m.body,
        timestamp_iso: m.timestamp_iso,
        created_at_ms: None,
        is_system: m.is_system,
        reply_to_id: m.reply_to_id,
        reply_preview: m.reply_preview,
        attachment_name: m.attachment_name,
        file_id: m.file_id,
        file_size: m.file_size,
        local_file_path: m.local_file_path,
        delivery_status: m.delivery_status.map(|s| match s {
            CallsDeliveryStatus::Pending => core::DeliveryStatus::Pending,
            CallsDeliveryStatus::Sent => core::DeliveryStatus::Sent,
            CallsDeliveryStatus::Delivered => core::DeliveryStatus::Delivered,
            CallsDeliveryStatus::Read => core::DeliveryStatus::Read,
        }),
        reactions: m.reactions.into_iter().map(|r| core::Reaction { emoji: r.emoji, actors: r.actors }).collect(),
        deleted: m.deleted,
        received_at_ms: m.received_at_ms,
    }
}

fn core_room(r: CallsRoom) -> core::Room {
    core::Room {
        id: r.id,
        slug: r.slug,
        title: r.title,
        kind: r.kind.into(),
        participants: r.participants,
        host_token: None,
        peer_user_id: r.peer_user_id,
        last_message_preview: r.last_message_preview,
        last_message_time: r.last_message_time,
        unread_count: r.unread_count,
    }
}

fn core_event(e: CallsCallEvent) -> core::CallEvent {
    core::CallEvent {
        id: e.id,
        event_type: match e.event_type {
            CallsCallEventType::Ring => core::CallEventType::Ring,
            CallsCallEventType::Accept => core::CallEventType::Accept,
            CallsCallEventType::Decline => core::CallEventType::Decline,
            CallsCallEventType::Cancel => core::CallEventType::Cancel,
            CallsCallEventType::Other => core::CallEventType::Other,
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

// MARK: - The safety engine

struct SafetyState {
    dir: String,
    blocked: BlockList,
    terms: TermsState,
}

/// The block list (of the signed-in account) and the terms acceptance of one COM42 folder. Thread-safe.
#[derive(uniffi::Object)]
pub struct CallsSafety {
    state: Mutex<SafetyState>,
}

#[uniffi::export]
impl CallsSafety {
    /// Opens `<dir>/blocked-<account>.json` and `<dir>/terms.json` (`account_key`: the Dannie ID `sub`, "" when
    /// signed out). A damaged block list fails with `Format`; a damaged terms file counts as not accepted.
    #[uniffi::constructor]
    pub fn open(dir: String, account_key: String) -> CommResult<Arc<Self>> {
        let blocked = BlockList::open(std::path::Path::new(&dir), &account_key)?;
        let terms = TermsState::open(std::path::Path::new(&dir)).unwrap_or_default();
        Ok(Arc::new(Self { state: Mutex::new(SafetyState { dir, blocked, terms }) }))
    }

    /// Switches to another account's block list (after signing in or out).
    pub fn switch_account(&self, account_key: String) -> CommResult<()> {
        let mut s = lock(&self.state);
        s.blocked = BlockList::open(std::path::Path::new(&s.dir), &account_key)?;
        Ok(())
    }

    // Blocking

    pub fn blocked(&self) -> Vec<CallsBlockedPerson> {
        lock(&self.state).blocked.list().into_iter().map(Into::into).collect()
    }

    /// Whether a Dannie ID (or guest id) is blocked.
    pub fn is_blocked(&self, id: String) -> bool {
        lock(&self.state).blocked.is_blocked(&id)
    }

    pub fn is_blocked_person(&self, person: CallsPersonRef) -> bool {
        lock(&self.state).blocked.is_blocked_ref(&person.into())
    }

    /// Blocks and saves at once; false when already blocked. A failed write is an `Io` error (the block holds in
    /// memory).
    pub fn block(&self, person: CallsPersonRef, now_ms: i64) -> CommResult<bool> {
        let mut s = lock(&self.state);
        let added = s.blocked.block_ref(&person.into(), now_ms);
        match s.blocked.last_save_error() {
            Some(e) => Err(e.clone().into()),
            None => Ok(added),
        }
    }

    /// Unblocks an id; false when it was not blocked.
    pub fn unblock(&self, id: String) -> bool {
        lock(&self.state).blocked.unblock(&id)
    }

    /// Unblocks the entry with this `key` (from `blocked()`).
    pub fn unblock_entry(&self, key: String) -> bool {
        lock(&self.state).blocked.unblock_entry(&key)
    }

    /// Who wrote a message: `None` for system lines and the user's own messages. `known_accounts`: Dannie IDs the
    /// app knows (direct chats' peers, contacts with an account).
    pub fn message_sender(&self, message: CallsMessage, room: CallsRoom, my_user_id: String, my_name: String, known_accounts: Vec<String>) -> Option<CallsPersonRef> {
        moderation::message_sender(&core_message(message), &core_room(room), &my_user_id, &my_name, &known_accounts).map(Into::into)
    }

    /// A message from a blocked person (never a system line).
    pub fn is_message_hidden(&self, message: CallsMessage, room: CallsRoom) -> bool {
        moderation::is_message_hidden_in(&core_message(message), &core_room(room), &lock(&self.state).blocked)
    }

    /// The messages to show (blocked people's left out).
    pub fn visible_messages(&self, messages: Vec<CallsMessage>, room: CallsRoom) -> Vec<CallsMessage> {
        let room = core_room(room);
        let s = lock(&self.state);
        messages.into_iter().filter(|m| !moderation::is_message_hidden_in(&core_message(m.clone()), &room, &s.blocked)).collect()
    }

    /// A ring from a blocked person: answer `Decline` at once, without ringing or notifying.
    pub fn should_auto_decline(&self, event: CallsCallEvent) -> bool {
        moderation::should_auto_decline(&core_event(event), &lock(&self.state).blocked)
    }

    /// Whether to show someone's presence (hidden for blocked people).
    pub fn presence_visible(&self, user_id: String) -> bool {
        moderation::presence_visible(&user_id, &lock(&self.state).blocked)
    }

    // Terms of use

    pub fn terms_accepted(&self) -> Option<CallsTermsAcceptance> {
        lock(&self.state).terms.accepted().map(Into::into)
    }

    /// True until the current version (`calls_terms_version`) is accepted: ask before the first message, file or
    /// call (guests too); a newer version asks again.
    pub fn terms_needs_acceptance(&self) -> bool {
        lock(&self.state).terms.needs_acceptance()
    }

    /// An older version was accepted (the sheet says the terms changed).
    pub fn terms_accepted_older_version(&self) -> bool {
        lock(&self.state).terms.accepted_older_version()
    }

    /// "I agree": saves the current version and the time.
    pub fn accept_terms(&self, now_ms: i64) -> CommResult<CallsTermsAcceptance> {
        Ok(lock(&self.state).terms.accept(now_ms)?.into())
    }
}

// MARK: - Free functions

/// The current terms version, "2026-12-20".
#[uniffi::export]
pub fn calls_terms_version() -> String {
    terms::TERMS_VERSION.to_string()
}

/// `https://off42.cc/<lang>/terms/` for an app language (unknown languages: English).
#[uniffi::export]
pub fn calls_terms_url(lang: String) -> String {
    terms::terms_url(&lang)
}

/// "info@dnn.cc".
#[uniffi::export]
pub fn calls_report_email() -> String {
    moderation::REPORT_EMAIL.to_string()
}

/// "COM42 report".
#[uniffi::export]
pub fn calls_report_subject() -> String {
    moderation::REPORT_SUBJECT.to_string()
}

/// The reasons in display order.
#[uniffi::export]
pub fn calls_report_reasons() -> Vec<CallsReportReason> {
    ReportReason::ALL.iter().map(|r| (*r).into()).collect()
}

/// The reason's id in the report ("spam", "harassment", "sexual", "violence", "illegal", "other").
#[uniffi::export]
pub fn calls_report_reason_id(reason: CallsReportReason) -> String {
    ReportReason::from(reason).id().to_string()
}

/// The English title, the localization key ("Spam", "Harassment or hate", …, "Something else").
#[uniffi::export]
pub fn calls_report_reason_title(reason: CallsReportReason) -> String {
    ReportReason::from(reason).title().to_string()
}

/// A report about `person` (and `message`) in `room_slug`.
#[uniffi::export]
pub fn calls_new_report(reason: CallsReportReason, person: CallsPersonRef, room_slug: Option<String>, message: Option<CallsMessage>) -> CallsReportDraft {
    let m = message.map(core_message);
    ReportDraft::new(reason.into(), &person.into(), room_slug.as_deref(), m.as_ref()).into()
}

/// The report text (Mac/iOS line order).
#[uniffi::export]
pub fn calls_report_body(draft: CallsReportDraft) -> String {
    moderation::report_body(&draft.into())
}

/// `mailto:info@dnn.cc?subject=COM42%20report&body=…`: open it with the mail app; the user sends it.
#[uniffi::export]
pub fn calls_report_mailto(draft: CallsReportDraft) -> String {
    moderation::report_mailto(&draft.into())
}

/// Milliseconds since the epoch → "2027-01-15T08:00:00Z".
#[uniffi::export]
pub fn calls_iso8601_utc(ms: i64) -> String {
    moderation::iso8601_utc(ms)
}

#[cfg(test)]
#[path = "calls_safety_tests.rs"]
mod tests;
