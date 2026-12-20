use super::*;

fn msg(id: &str, room: &Room, sender: &str, sender_id: Option<&str>, body: &str) -> ChatMessage {
    ChatMessage {
        id: id.into(),
        room_id: room.id.clone(),
        sender: sender.into(),
        sender_id: sender_id.map(str::to_string),
        body: body.into(),
        timestamp_iso: "10:15".into(),
        created_at_ms: None,
        is_system: false,
        reply_to_id: None,
        reply_preview: None,
        attachment_name: None,
        file_id: None,
        file_size: None,
        local_file_path: None,
        delivery_status: None,
        reactions: Vec::new(),
        deleted: false,
        received_at_ms: 0,
    }
}

fn room(slug: &str, kind: RoomKind, peer: Option<&str>) -> Room {
    Room {
        id: room_id_for_slug(slug),
        slug: slug.into(),
        title: slug.into(),
        kind,
        participants: Vec::new(),
        host_token: None,
        peer_user_id: peer.map(str::to_string),
        last_message_preview: None,
        last_message_time: None,
        unread_count: 0,
    }
}

fn ring(from: &str) -> CallEvent {
    CallEvent {
        id: "c1".into(),
        event_type: CallEventType::Ring,
        raw_type: "call_ring".into(),
        from_user_id: from.into(),
        from_name: "Caller".into(),
        to_user_id: "u-me".into(),
        room_slug: "call-abc123".into(),
        audio_only: true,
        quick_text: String::new(),
        created_at: 1,
    }
}

#[test]
fn block_lists_are_per_account_and_persist_in_the_swift_format() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(block_list_file_name(""), "blocked-local.json");
    assert_eq!(block_list_file_name("u/../me 1"), "blocked-ume1.json");
    let mut me = BlockList::open(dir.path(), "u-me").unwrap();
    assert!(me.block("u-spam", "Spammer", 1_800_000_000_000));
    assert!(!me.block("u-spam", "Spammer", 1_800_000_000_001), "already blocked");
    assert!(!me.block("  ", "Nobody", 1));
    assert!(me.block_ref(&PersonRef::call_peer("peer-7", "Guest", "team"), 1_800_000_000_500));

    let again = BlockList::open(dir.path(), "u-me").unwrap();
    assert_eq!(again.list(), me.list(), "saved at once");
    assert_eq!(again.list()[0].blocked_at_ms, 1_800_000_000_000, "Foundation reference date round trip");
    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("blocked-u-me.json")).unwrap()).unwrap();
    assert_eq!(raw[0]["id"], "u-spam");
    assert_eq!(raw[0]["isAccount"], true);
    assert!(raw[0]["blockedAt"].as_f64().unwrap() > 0.0);
    assert_eq!(raw[1]["roomSlug"], "team");

    let guest = BlockList::open(dir.path(), "").unwrap();
    assert!(guest.is_empty(), "the guest list is separate");

    let mut me = again;
    assert!(me.unblock("u-spam"));
    assert!(!me.unblock("u-spam"));
    let key = me.list()[0].key();
    assert!(me.unblock_entry(&key));
    assert!(BlockList::open(dir.path(), "u-me").unwrap().is_empty());

    std::fs::write(dir.path().join("blocked-broken.json"), "{oops").unwrap();
    assert!(matches!(BlockList::open(dir.path(), "broken"), Err(ComError::Json(_))));
    assert_eq!(std::fs::read_to_string(dir.path().join("blocked-broken.json")).unwrap(), "{oops");
}

#[test]
fn blocked_people_are_hidden_declined_and_offline() {
    let team = room("team", RoomKind::Meeting, None);
    let dm = room("dm-a-b", RoomKind::Direct, Some("u-irina"));
    let mut list = BlockList::in_memory();
    list.block("u-spam", "Spammer", 5);
    let mut system = msg("s", &team, "", None, "Irina joined");
    system.is_system = true;
    let all = vec![
        msg("a", &team, "Alex", Some("u-alex"), "hi"),
        msg("b", &team, "Spammer", Some("u-spam"), "buy"),
        system,
        msg("c", &team, "Old", None, "no id"),
        msg("d", &dm, "Irina", None, "dm without sender id"),
    ];
    let ids = |v: Vec<ChatMessage>| v.into_iter().map(|m| m.id).collect::<Vec<_>>();
    assert_eq!(ids(visible_messages(&all, &list)), ["a", "s", "c", "d"]);

    // A sender known only by name is blocked in its room only.
    let other = room("other", RoomKind::Meeting, None);
    let old = message_sender(&all[3], &team, "u-me", "Me", &[]).unwrap();
    assert!(old.by_name() && old.room_slug.as_deref() == Some("team"));
    list.block_ref(&old, 6);
    assert_eq!(ids(visible_messages_in(&all, &team, &list)), ["a", "s"]);
    assert!(!is_message_hidden(&msg("x", &other, "Old", None, "elsewhere"), &list));
    assert!(!list.is_blocked(&old.id), "name entries never match an id");

    // A direct chat's peer without sender ids.
    list.block("u-irina", "Irina", 7);
    assert!(visible_messages_in(&all, &dm, &list).is_empty());
    assert!(preview_message(&all, &team, &list).is_some_and(|m| m.id == "s"));

    // Own messages and system lines have no sender to block.
    assert!(message_sender(&msg("m", &team, "Me", Some("u-me"), "mine"), &team, "u-me", "Me", &[]).is_none());
    let alex = message_sender(&all[0], &team, "u-me", "Me", &["u-alex".into()]).unwrap();
    assert!(alex.is_account && alex.room_slug.is_none());
    let guest = message_sender(&all[0], &team, "u-me", "Me", &[]).unwrap();
    assert!(!guest.is_account && guest.room_slug.as_deref() == Some("team"));

    assert!(should_auto_decline(&ring("u-spam"), &list));
    assert!(!should_auto_decline(&ring("u-alex"), &list));
    let mut cancel = ring("u-spam");
    cancel.event_type = CallEventType::Cancel;
    assert!(!should_auto_decline(&cancel, &list), "only rings are declined");
    assert!(!presence_visible("u-spam", &list) && presence_visible("u-alex", &list));
    let p = |id: &str| Presence { user_id: id.into(), online: true, last_seen: 0, in_call: false };
    assert_eq!(visible_presence(&[p("u-spam"), p("u-alex")], &list).len(), 1);

    let back = BlockList::from_json(&list.to_json()).unwrap();
    assert_eq!(back.list(), list.list());
    assert!(BlockList::from_json("").unwrap().is_empty());
    assert!(BlockList::from_json("[").is_err());
}

#[test]
fn reports_use_the_mac_format_and_open_as_mailto() {
    let team = room("team", RoomKind::Meeting, None);
    let m = msg("m1", &team, "Spammer", Some("peer-77"), "Buy now: 50% off & free + more\nсейчас");
    let person = message_sender(&m, &team, "u-me", "Me", &[]).unwrap();
    let mut d = ReportDraft::new(ReportReason::HarassmentOrHate, &person, None, Some(&m));
    d.details = "  Keeps writing  ".into();
    d.reporter_id = "DN-1234567890".into();
    d.reporter_account = "u-me".into();
    d.reported_at = iso8601_utc(1_800_000_000_000);
    d.platform = "COM42 0.1, Linux".into();
    let body = report_body(&d);
    for line in [
        "COM42 report",
        "Reason: harassment",
        "Details: Keeps writing",
        "Reporter Dannie ID: DN-1234567890",
        "Reporter account: u-me",
        "Reported person: Spammer",
        "Reported person ID: peer-77 (guest participant)",
        "Room: team",
        "Message ID: m1",
        "Message time: 10:15",
        "Message text:\nBuy now: 50% off & free + more\nсейчас",
        "Reported at: 2027-01-15T08:00:00Z",
        "App: COM42 0.1, Linux",
    ] {
        assert!(body.contains(line), "missing {line:?} in\n{body}");
    }
    let url = report_mailto(&d);
    assert!(url.starts_with(
        "mailto:info@dnn.cc?subject=COM42%20report&body=COM42%20report%0D%0A%0D%0AReason%3A%20harassment"
    ));
    assert!(url.contains("50%25%20off%20%26%20free%20%2B%20more%0D%0A%D1%81"), "{url}");
    assert!(!url.contains(' ') && !url.contains('\n'));

    let anon = ReportDraft::new(ReportReason::Other, &PersonRef::account("u-x", "X"), Some("dm-x"), None);
    let body = report_body(&anon);
    assert!(body.contains("Reporter: not signed in") && !body.contains("Message ID") && !body.contains("Details"));
    assert!(body.contains("Reported person ID: u-x (COM42 account)") && body.contains("Room: dm-x"));
    let by_name =
        PersonRef { id: "name:Old".into(), name: "Old".into(), room_slug: Some("team".into()), is_account: false };
    assert!(report_body(&ReportDraft::new(ReportReason::Spam, &by_name, None, None))
        .contains("Reported person ID: none (matched by name)"));

    let ids: Vec<&str> = ReportReason::ALL.iter().map(|r| r.id()).collect();
    assert_eq!(ids, ["spam", "harassment", "sexual", "violence", "illegal", "other"]);
    assert_eq!(ReportReason::Other.title(), "Something else");
    for r in ReportReason::ALL {
        assert_eq!(ReportReason::from_id(r.id()), Some(r));
    }
    assert_eq!(mailto_encode("a\r\nb\nc"), "a%0D%0Ab%0D%0Ac");
}
