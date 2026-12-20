//! Blocking, reports and the terms gate through the binding records, on a temporary folder (no network).
use super::*;
use crate::calls::CallsEngine;
use crate::calls::{CallsMessageDraft, CallsRoomKind};

fn msg(engine: &CallsEngine, room: &CallsRoom, sender: &str, sender_id: Option<&str>, body: &str) -> CallsMessage {
    let mut m = engine.add_message(room.slug.clone(), CallsMessageDraft { body: body.into(), ..Default::default() }).unwrap();
    m.sender = sender.into();
    m.sender_id = sender_id.map(Into::into);
    m
}

#[test]
fn block_hide_decline_and_unblock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_string_lossy().into_owned();
    let engine = CallsEngine::open(path.clone()).unwrap();
    let room = engine.open_direct_chat(Some("u-max".into()), "Max".into(), "dm-max".into()).unwrap();
    let safety = CallsSafety::open(path.clone(), "u-me".into()).unwrap();
    let from_max = msg(&engine, &room, "Max", Some("u-max"), "hi");
    let max = safety.message_sender(from_max.clone(), room.clone(), "u-me".into(), "Me".into(), vec![]).expect("a person");
    assert_eq!((max.id.as_str(), max.is_account), ("u-max", true));
    assert!(safety.message_sender(msg(&engine, &room, "Me", Some("u-me"), "mine"), room.clone(), "u-me".into(), "Me".into(), vec![]).is_none());

    assert!(safety.block(max.clone(), 1_000).unwrap());
    assert!(!safety.block(max.clone(), 2_000).unwrap(), "already blocked");
    assert!(safety.is_blocked("u-max".into()) && safety.is_blocked_person(max.clone()));
    assert!(safety.is_message_hidden(from_max.clone(), room.clone()));
    assert!(safety.visible_messages(vec![from_max.clone()], room.clone()).is_empty());
    assert!(!safety.presence_visible("u-max".into()));
    let ring = CallsCallEvent {
        id: "c1".into(),
        event_type: CallsCallEventType::Ring,
        raw_type: "call_ring".into(),
        from_user_id: "u-max".into(),
        from_name: "Max".into(),
        to_user_id: "u-me".into(),
        room_slug: "dm-max".into(),
        audio_only: false,
        quick_text: String::new(),
        created_at: 0,
    };
    assert!(safety.should_auto_decline(ring.clone()));
    assert!(!safety.should_auto_decline(CallsCallEvent { event_type: CallsCallEventType::Cancel, ..ring }));

    // Kept per account, in the Mac/iOS file.
    assert!(dir.path().join("blocked-u-me.json").is_file());
    let again = CallsSafety::open(path.clone(), "u-me".into()).unwrap();
    let list = again.blocked();
    assert_eq!((list.len(), list[0].name.as_str(), list[0].blocked_at_ms), (1, "Max", 1_000));
    again.switch_account(String::new()).unwrap();
    assert!(again.blocked().is_empty(), "the signed-out list is separate");
    assert!(safety.unblock_entry(list[0].key.clone()));
    assert!(safety.blocked().is_empty() && !safety.is_message_hidden(from_max, room));
}

#[test]
fn guests_are_blocked_only_in_their_room() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_string_lossy().into_owned();
    let engine = CallsEngine::open(path.clone()).unwrap();
    let a = engine.ensure_room("room-a".into(), None, CallsRoomKind::Meeting, false).unwrap();
    let b = engine.ensure_room("room-b".into(), None, CallsRoomKind::Meeting, false).unwrap();
    let safety = CallsSafety::open(path, String::new()).unwrap();
    let in_a = msg(&engine, &a, "Guest Bob", None, "spam");
    let bob = safety.message_sender(in_a.clone(), a.clone(), String::new(), "Me".into(), vec![]).unwrap();
    assert!(!bob.is_account && bob.room_slug.as_deref() == Some("room-a"));
    safety.block(bob, 5).unwrap();
    assert!(safety.is_message_hidden(in_a, a));
    assert!(!safety.is_message_hidden(msg(&engine, &b, "Guest Bob", None, "hello"), b), "another room is not affected");
}

#[test]
fn report_mailto_and_terms() {
    assert_eq!(calls_report_email(), "info@dnn.cc");
    assert_eq!(calls_report_subject(), "COM42 report");
    let reasons = calls_report_reasons();
    assert_eq!(reasons.len(), 6);
    assert_eq!(reasons.iter().map(|r| calls_report_reason_id(*r)).collect::<Vec<_>>(), ["spam", "harassment", "sexual", "violence", "illegal", "other"]);
    assert_eq!(calls_report_reason_title(CallsReportReason::Spam), "Spam");

    let dir = tempfile::tempdir().unwrap();
    let engine = CallsEngine::open(dir.path().to_string_lossy().into_owned()).unwrap();
    let room = engine.ensure_room("team".into(), None, CallsRoomKind::Meeting, false).unwrap();
    let m = msg(&engine, &room, "Max", Some("u-max"), "buy now");
    let person = CallsPersonRef { id: "u-max".into(), name: "Max".into(), room_slug: None, is_account: true };
    let mut d = calls_new_report(CallsReportReason::Spam, person, Some("team".into()), Some(m.clone()));
    d.details = "Ads".into();
    d.reporter_id = "DN-1234567890".into();
    d.reported_at = calls_iso8601_utc(1_894_608_000_000);
    d.platform = "COM42 for Android".into();
    assert_eq!(d.reported_at, "2030-01-14T08:00:00Z");
    let body = calls_report_body(d.clone());
    for line in ["spam", "Ads", "DN-1234567890", "Max", "u-max", "team", &m.id, "buy now", "COM42 for Android"] {
        assert!(body.contains(line), "{line} missing in\n{body}");
    }
    let mailto = calls_report_mailto(d);
    assert!(mailto.starts_with("mailto:info@dnn.cc?subject=COM42%20report&body="), "{mailto}");

    // Terms: asked until accepted; a newer version asks again.
    let path = dir.path().to_string_lossy().into_owned();
    let safety = CallsSafety::open(path.clone(), String::new()).unwrap();
    assert_eq!(calls_terms_version(), "2026-12-20");
    assert_eq!(calls_terms_url("ru".into()), "https://off42.cc/ru/terms/");
    assert!(safety.terms_needs_acceptance() && !safety.terms_accepted_older_version() && safety.terms_accepted().is_none());
    let a = safety.accept_terms(42).unwrap();
    assert_eq!(a, CallsTermsAcceptance { version: calls_terms_version(), accepted_at_ms: 42 });
    assert!(!CallsSafety::open(path.clone(), String::new()).unwrap().terms_needs_acceptance());
    std::fs::write(dir.path().join("terms.json"), r#"{"version":"2025-01-01","acceptedAtMs":1}"#).unwrap();
    let old = CallsSafety::open(path, String::new()).unwrap();
    assert!(old.terms_needs_acceptance() && old.terms_accepted_older_version());
}
