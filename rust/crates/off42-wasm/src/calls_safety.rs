//! COM42 rules for people talking to people, for the web: the block list (kept by the page, per account, as the
//! Mac/iOS `blocked-<account>.json` text, e.g. in `localStorage`), reports as a prefilled `mailto:` to info@dnn.cc
//! (the user sends it) and the terms-of-use acceptance asked before the first message, file or call (`terms.json`
//! text `{"version","acceptedAtMs"}` or `null`). Over `com42_core::{moderation, terms}`; nothing here does network.
//!
//! JSON shapes: a person `{id, name, roomSlug?, isAccount}`; a blocked entry adds `blockedAtMs` and `key`; messages,
//! rooms, call events and presence are com42-core's (as in `calls.rs`); a report draft is
//! `{reason, details, reporterId, reporterAccount, reportedId, reportedName, reportedIsAccount, roomSlug, messageId,
//! messageTime, messageText, messageAttachment, reportedAt, platform}` with `reason` one of `spam`, `harassment`,
//! `sexual`, `violence`, `illegal`, `other`.

use com42_core::moderation::{self, BlockList, PersonRef, ReportDraft, ReportReason};
use com42_core::terms::{self, TermsState};
use com42_core::{CallEvent, ChatMessage, Presence, Room};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::comm::{arg, non_empty, out};
use crate::Result;

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct PersonWire {
    id: String,
    name: String,
    room_slug: Option<String>,
    is_account: bool,
}

impl From<PersonWire> for PersonRef {
    fn from(p: PersonWire) -> Self {
        PersonRef { id: p.id, name: p.name, room_slug: p.room_slug.filter(|s| !s.is_empty()), is_account: p.is_account }
    }
}

impl From<PersonRef> for PersonWire {
    fn from(p: PersonRef) -> Self {
        PersonWire { id: p.id, name: p.name, room_slug: p.room_slug, is_account: p.is_account }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ReportWire {
    reason: ReportReason,
    details: String,
    reporter_id: String,
    reporter_account: String,
    reported_id: String,
    reported_name: String,
    reported_is_account: bool,
    room_slug: String,
    message_id: String,
    message_time: String,
    message_text: String,
    message_attachment: String,
    reported_at: String,
    platform: String,
}

impl Default for ReportWire {
    fn default() -> Self {
        ReportDraft::new(ReportReason::Other, &PersonRef::default(), None, None).into()
    }
}

impl From<ReportDraft> for ReportWire {
    fn from(d: ReportDraft) -> Self {
        ReportWire {
            reason: d.reason,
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

impl From<ReportWire> for ReportDraft {
    fn from(d: ReportWire) -> Self {
        ReportDraft {
            reason: d.reason,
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

fn list(text: &str) -> Result<BlockList> {
    BlockList::from_json(text).map_err(|e| e.to_string())
}

fn person(text: &str) -> Result<PersonRef> {
    Ok(arg::<PersonWire>(text, "person")?.into())
}

// MARK: - Block list

/// The entries of a block list text (`""` = empty): `[{id, name, roomSlug?, isAccount, blockedAtMs, key}]`.
pub fn calls_block_list_people(list_json: &str) -> Result<String> {
    let people: Vec<_> = list(list_json)?
        .list()
        .into_iter()
        .map(|b| json!({ "key": b.key(), "id": b.id, "name": b.name, "roomSlug": b.room_slug, "isAccount": b.is_account, "blockedAtMs": b.blocked_at_ms }))
        .collect();
    out(&people)
}

/// The list with `person` added (unchanged when already blocked). Store the result.
pub fn calls_block_list_block(list_json: &str, person_json: &str, now_ms: i64) -> Result<String> {
    let mut l = list(list_json)?;
    l.block_ref(&person(person_json)?, now_ms);
    Ok(l.to_json())
}

/// The list without an id (every room).
pub fn calls_block_list_unblock(list_json: &str, id: &str) -> Result<String> {
    let mut l = list(list_json)?;
    l.unblock(id);
    Ok(l.to_json())
}

/// The list without the entry `key` (from `calls_block_list_people`).
pub fn calls_block_list_unblock_entry(list_json: &str, key: &str) -> Result<String> {
    let mut l = list(list_json)?;
    l.unblock_entry(key);
    Ok(l.to_json())
}

/// Whether a Dannie ID (or guest id) is blocked.
pub fn calls_block_list_is_blocked(list_json: &str, id: &str) -> Result<bool> {
    Ok(list(list_json)?.is_blocked(id))
}

/// Whether a person (`{id, name, roomSlug?, isAccount}`) is blocked.
pub fn calls_block_list_is_blocked_person(list_json: &str, person_json: &str) -> Result<bool> {
    Ok(list(list_json)?.is_blocked_ref(&person(person_json)?))
}

/// Who wrote a message (person JSON), or "" for system lines and the user's own messages. `known_accounts`: JSON
/// array of Dannie IDs the page knows (direct chats' peers, contacts with an account) or "".
pub fn calls_message_sender(message: &str, room: &str, my_user_id: &str, my_name: &str, known_accounts: &str) -> Result<String> {
    let m: ChatMessage = arg(message, "message")?;
    let r: Room = arg(room, "room")?;
    let known: Vec<String> = if known_accounts.trim().is_empty() { Vec::new() } else { arg(known_accounts, "known accounts")? };
    match moderation::message_sender(&m, &r, my_user_id, my_name, &known) {
        Some(p) => out(&PersonWire::from(p)),
        None => Ok(String::new()),
    }
}

/// A message from a blocked person.
pub fn calls_is_message_hidden(message: &str, room: &str, list_json: &str) -> Result<bool> {
    let m: ChatMessage = arg(message, "message")?;
    let r: Room = arg(room, "room")?;
    Ok(moderation::is_message_hidden_in(&m, &r, &list(list_json)?))
}

/// The messages to show (blocked people's left out).
pub fn calls_visible_messages(messages: &str, room: &str, list_json: &str) -> Result<String> {
    let m: Vec<ChatMessage> = arg(messages, "messages")?;
    let r: Room = arg(room, "room")?;
    out(&moderation::visible_messages_in(&m, &r, &list(list_json)?))
}

/// A ring from a blocked person: answer `decline` at once, without ringing or notifying.
pub fn calls_should_auto_decline(event: &str, list_json: &str) -> Result<bool> {
    let e: CallEvent = arg(event, "call event")?;
    Ok(moderation::should_auto_decline(&e, &list(list_json)?))
}

/// Presence entries without blocked people.
pub fn calls_visible_presence(presence: &str, list_json: &str) -> Result<String> {
    let p: Vec<Presence> = arg(presence, "presence")?;
    out(&moderation::visible_presence(&p, &list(list_json)?))
}

// MARK: - Reports

/// `[{id, title}]` in display order (`title` is the English text and localization key).
pub fn calls_report_reasons() -> Result<String> {
    out(&ReportReason::ALL.iter().map(|r| json!({ "id": r.id(), "title": r.title() })).collect::<Vec<_>>())
}

/// A report draft JSON about `person` (and `message`, or "") in `room_slug` (or ""). Fill `details`, `reporterId`,
/// `reporterAccount`, `reportedAt` (`calls_iso8601_utc`) and `platform` ("COM42 for Web").
pub fn calls_new_report(reason: &str, person_json: &str, room_slug: &str, message: &str) -> Result<String> {
    let reason = ReportReason::from_id(reason).ok_or_else(|| format!("unknown report reason {reason:?}"))?;
    let m: Option<ChatMessage> = if message.trim().is_empty() { None } else { Some(arg(message, "message")?) };
    out(&ReportWire::from(ReportDraft::new(reason, &person(person_json)?, non_empty(room_slug), m.as_ref())))
}

/// The report text (Mac/iOS line order).
pub fn calls_report_body(draft: &str) -> Result<String> {
    Ok(moderation::report_body(&arg::<ReportWire>(draft, "report")?.into()))
}

/// `mailto:info@dnn.cc?subject=COM42%20report&body=…`: open it; the user sends the email.
pub fn calls_report_mailto(draft: &str) -> Result<String> {
    Ok(moderation::report_mailto(&arg::<ReportWire>(draft, "report")?.into()))
}

pub fn calls_report_email() -> String {
    moderation::REPORT_EMAIL.to_string()
}

pub fn calls_iso8601_utc(ms: i64) -> String {
    moderation::iso8601_utc(ms)
}

// MARK: - Terms of use

/// The current version, "2026-12-20".
pub fn calls_terms_version() -> String {
    terms::TERMS_VERSION.to_string()
}

/// `https://off42.cc/<lang>/terms/`.
pub fn calls_terms_url(lang: &str) -> String {
    terms::terms_url(lang)
}

/// True until the current version is accepted (`accepted`: the stored `terms.json` text, "" or `null`).
pub fn calls_terms_needs_acceptance(accepted: &str) -> Result<bool> {
    Ok(TermsState::from_json(accepted).map_err(|e| e.to_string())?.needs_acceptance())
}

/// An older version was accepted (the sheet says the terms changed).
pub fn calls_terms_accepted_older_version(accepted: &str) -> Result<bool> {
    Ok(TermsState::from_json(accepted).map_err(|e| e.to_string())?.accepted_older_version())
}

/// "I Agree": the text to store, `{"version":"2026-12-20","acceptedAtMs":…}`.
pub fn calls_terms_accept(now_ms: i64) -> Result<String> {
    let mut s = TermsState::in_memory();
    s.accept(now_ms).map_err(|e| e.to_string())?;
    Ok(s.to_json())
}

#[cfg(target_arch = "wasm32")]
mod js {
    use wasm_bindgen::prelude::*;

    type JsResult<T> = std::result::Result<T, JsError>;

    fn js<T>(r: crate::Result<T>) -> JsResult<T> {
        r.map_err(|e| JsError::new(&e))
    }

    #[wasm_bindgen(js_name = callsBlockListPeople)]
    pub fn block_list_people(list: &str) -> JsResult<String> {
        js(super::calls_block_list_people(list))
    }
    #[wasm_bindgen(js_name = callsBlockListBlock)]
    pub fn block_list_block(list: &str, person: &str, now_ms: f64) -> JsResult<String> {
        js(super::calls_block_list_block(list, person, now_ms as i64))
    }
    #[wasm_bindgen(js_name = callsBlockListUnblock)]
    pub fn block_list_unblock(list: &str, id: &str) -> JsResult<String> {
        js(super::calls_block_list_unblock(list, id))
    }
    #[wasm_bindgen(js_name = callsBlockListUnblockEntry)]
    pub fn block_list_unblock_entry(list: &str, key: &str) -> JsResult<String> {
        js(super::calls_block_list_unblock_entry(list, key))
    }
    #[wasm_bindgen(js_name = callsBlockListIsBlocked)]
    pub fn block_list_is_blocked(list: &str, id: &str) -> JsResult<bool> {
        js(super::calls_block_list_is_blocked(list, id))
    }
    #[wasm_bindgen(js_name = callsBlockListIsBlockedPerson)]
    pub fn block_list_is_blocked_person(list: &str, person: &str) -> JsResult<bool> {
        js(super::calls_block_list_is_blocked_person(list, person))
    }
    #[wasm_bindgen(js_name = callsMessageSender)]
    pub fn message_sender(message: &str, room: &str, my_user_id: &str, my_name: &str, known_accounts: &str) -> JsResult<String> {
        js(super::calls_message_sender(message, room, my_user_id, my_name, known_accounts))
    }
    #[wasm_bindgen(js_name = callsIsMessageHidden)]
    pub fn is_message_hidden(message: &str, room: &str, list: &str) -> JsResult<bool> {
        js(super::calls_is_message_hidden(message, room, list))
    }
    #[wasm_bindgen(js_name = callsVisibleMessages)]
    pub fn visible_messages(messages: &str, room: &str, list: &str) -> JsResult<String> {
        js(super::calls_visible_messages(messages, room, list))
    }
    #[wasm_bindgen(js_name = callsShouldAutoDecline)]
    pub fn should_auto_decline(event: &str, list: &str) -> JsResult<bool> {
        js(super::calls_should_auto_decline(event, list))
    }
    #[wasm_bindgen(js_name = callsVisiblePresence)]
    pub fn visible_presence(presence: &str, list: &str) -> JsResult<String> {
        js(super::calls_visible_presence(presence, list))
    }
    #[wasm_bindgen(js_name = callsReportReasons)]
    pub fn report_reasons() -> JsResult<String> {
        js(super::calls_report_reasons())
    }
    #[wasm_bindgen(js_name = callsNewReport)]
    pub fn new_report(reason: &str, person: &str, room_slug: &str, message: &str) -> JsResult<String> {
        js(super::calls_new_report(reason, person, room_slug, message))
    }
    #[wasm_bindgen(js_name = callsReportBody)]
    pub fn report_body(draft: &str) -> JsResult<String> {
        js(super::calls_report_body(draft))
    }
    #[wasm_bindgen(js_name = callsReportMailto)]
    pub fn report_mailto(draft: &str) -> JsResult<String> {
        js(super::calls_report_mailto(draft))
    }
    #[wasm_bindgen(js_name = callsReportEmail)]
    pub fn report_email() -> String {
        super::calls_report_email()
    }
    #[wasm_bindgen(js_name = callsIso8601Utc)]
    pub fn iso8601_utc(ms: f64) -> String {
        super::calls_iso8601_utc(ms as i64)
    }
    #[wasm_bindgen(js_name = callsTermsVersion)]
    pub fn terms_version() -> String {
        super::calls_terms_version()
    }
    #[wasm_bindgen(js_name = callsTermsUrl)]
    pub fn terms_url(lang: &str) -> String {
        super::calls_terms_url(lang)
    }
    #[wasm_bindgen(js_name = callsTermsNeedsAcceptance)]
    pub fn terms_needs_acceptance(accepted: &str) -> JsResult<bool> {
        js(super::calls_terms_needs_acceptance(accepted))
    }
    #[wasm_bindgen(js_name = callsTermsAcceptedOlderVersion)]
    pub fn terms_accepted_older_version(accepted: &str) -> JsResult<bool> {
        js(super::calls_terms_accepted_older_version(accepted))
    }
    #[wasm_bindgen(js_name = callsTermsAccept)]
    pub fn terms_accept(now_ms: f64) -> JsResult<String> {
        js(super::calls_terms_accept(now_ms as i64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: &str = r#"{"id":"r1","slug":"team","title":"Team","kind":"meeting","participants":[],"unreadCount":0}"#;

    fn message(id: &str, sender: &str, sender_id: &str, body: &str) -> String {
        json!({"id": id, "roomId": "r1", "sender": sender, "senderId": sender_id, "body": body, "timestampISO": "09:00", "isSystem": false}).to_string()
    }

    #[test]
    fn block_hide_report_and_terms() {
        let m = message("m1", "Max", "u-max", "buy now");
        let p = calls_message_sender(&m, ROOM, "u-me", "Me", r#"["u-max"]"#).unwrap();
        let person: serde_json::Value = serde_json::from_str(&p).unwrap();
        assert_eq!((person["id"].as_str(), person["isAccount"].as_bool()), (Some("u-max"), Some(true)));
        assert_eq!(calls_message_sender(&message("m2", "Me", "u-me", "x"), ROOM, "u-me", "Me", "").unwrap(), "");

        let list = calls_block_list_block("", &p, 1_000).unwrap();
        assert!(calls_block_list_is_blocked(&list, "u-max").unwrap());
        assert!(calls_block_list_is_blocked_person(&list, &p).unwrap());
        assert!(calls_is_message_hidden(&m, ROOM, &list).unwrap());
        assert_eq!(calls_visible_messages(&format!("[{m}]"), ROOM, &list).unwrap(), "[]");
        let ring = r#"{"id":"c1","eventType":"ring","rawType":"call_ring","fromUserId":"u-max","fromName":"Max","toUserId":"u-me","roomSlug":"dm","audioOnly":false,"quickText":"","createdAt":0}"#;
        assert!(calls_should_auto_decline(ring, &list).unwrap());
        assert_eq!(calls_visible_presence(r#"[{"userId":"u-max","online":true,"inCall":false,"lastSeen":0}]"#, &list).unwrap(), "[]");
        let people: serde_json::Value = serde_json::from_str(&calls_block_list_people(&list).unwrap()).unwrap();
        assert_eq!((people[0]["name"].as_str(), people[0]["blockedAtMs"].as_i64()), (Some("Max"), Some(1_000)));
        let key = people[0]["key"].as_str().unwrap();
        assert!(!calls_block_list_is_blocked(&calls_block_list_unblock_entry(&list, key).unwrap(), "u-max").unwrap());
        assert!(!calls_block_list_is_blocked(&calls_block_list_unblock(&list, "u-max").unwrap(), "u-max").unwrap());

        let reasons: serde_json::Value = serde_json::from_str(&calls_report_reasons().unwrap()).unwrap();
        assert_eq!(reasons.as_array().unwrap().len(), 6);
        let draft = calls_new_report("spam", &p, "team", &m).unwrap();
        let mut d: serde_json::Value = serde_json::from_str(&draft).unwrap();
        d["details"] = "Ads".into();
        d["platform"] = "COM42 for Web".into();
        d["reportedAt"] = calls_iso8601_utc(1_894_608_000_000).into();
        let body = calls_report_body(&d.to_string()).unwrap();
        for line in ["spam", "Ads", "Max", "u-max", "team", "m1", "buy now", "COM42 for Web", "2030-01-14T08:00:00Z"] {
            assert!(body.contains(line), "{line} missing in\n{body}");
        }
        assert!(calls_report_mailto(&d.to_string()).unwrap().starts_with("mailto:info@dnn.cc?subject=COM42%20report&body="));
        assert!(calls_new_report("rude", &p, "", "").is_err());

        assert_eq!(calls_terms_version(), "2026-12-20");
        assert!(calls_terms_needs_acceptance("").unwrap() && calls_terms_needs_acceptance("null").unwrap());
        let accepted = calls_terms_accept(42).unwrap();
        assert!(!calls_terms_needs_acceptance(&accepted).unwrap());
        let old = r#"{"version":"2025-01-01","acceptedAtMs":1}"#;
        assert!(calls_terms_needs_acceptance(old).unwrap() && calls_terms_accepted_older_version(old).unwrap());
        assert_eq!(calls_terms_url("de"), "https://off42.cc/de/terms/");
    }
}
