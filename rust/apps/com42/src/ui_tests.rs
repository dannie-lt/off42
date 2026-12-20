//! COM42 in the egui host: chats, a clicked bubble's actions, the terms sheet and settings draw; with
//! `--features shots` and `OFF42_SHOTS_DIR` the states are saved as `com42-<view>-<language>-<light|dark>.png`.
use super::*;
use egui42::testing::{pane_harness, pane_shot};
use egui_kittest::kittest::{NodeT as _, Queryable};

fn lang() -> String {
    std::env::var("OFF42_LANGUAGE").unwrap_or_else(|_| "en".into())
}

/// A device with a few rooms and messages, offline.
fn sample(dir: &Path) -> ComApp {
    let mut store = ComStore::open(dir.join("COM42")).unwrap();
    store.config.display_name = t("Me");
    store.config.public_base_url = "http://127.0.0.1:9".into();
    store.save().unwrap();
    let team = store.ensure_room("team-sync", Some(&t("Project call")), RoomKind::Meeting, true).unwrap();
    for (who, text, time) in [
        ("Anna Petrova", t("I looked at the contract."), "09:12"),
        ("Max", t("Join the call at 15:00."), "09:20"),
    ] {
        let msg: ChatMessage = serde_json::from_value(serde_json::json!({
            "id": format!("m-{time}"), "roomId": team.id, "sender": who, "body": text,
            "timestampISO": time, "isSystem": false, "deliveryStatus": "read",
        }))
        .unwrap();
        store.merge_remote(&team.id, vec![msg], &[]).unwrap();
    }
    store.add_message("team-sync", MessageDraft { body: t("Thursday at 13:00 works for me."), time: Some("09:31".into()), ..Default::default() }).unwrap();
    store.open_direct_chat(None, "Olga", "dm-olga").unwrap();
    drop(store);
    ComApp::open(&dir.join("COM42"), &dir.join("Contacts"), NetConfig { endpoints: OidcEndpoints::production(), auto_poll: false }).unwrap()
}

#[test]
fn window_draws_chat_message_actions_terms_and_settings() {
    crate::tests::english();
    for dark in [false, true] {
        let theme = if dark { "dark" } else { "light" };
        let dir = tempfile::tempdir().unwrap();
        let mut app = sample(dir.path());
        let room = app.with_store(|s| s.room_by_slug("team-sync").unwrap().id.clone());
        app.room = Some(room);
        let mut h = pane_harness(Box::new(app), dark);
        h.run();
        pane_shot(&mut h, &format!("com42-chat-{}-{theme}", lang()));
        // Clicking a bubble opens the message's actions (Report…, Block…).
        h.query_all_by_label(&t("I looked at the contract."))
            .find(|n| format!("{:?}", n.accesskit_node().role()) == "Button")
            .expect("the bubble is a button")
            .click();
        h.run();
        assert_eq!(h.state().screen().dialog.as_ref().map(|d| d.id.as_str()), Some("message"), "the bubble click reached the app");
        pane_shot(&mut h, &format!("com42-message-{}-{theme}", lang()));
        h.state_mut().send(Event::Click("message:cancel".into()));
        h.state_mut().send(Event::Click("send".into()));
        h.state_mut().send(Event::Text { id: "draft".into(), value: t("Hello") });
        h.state_mut().send(Event::Click("send".into()));
        h.run();
        assert!(h.query_all_by_label(&t("I Agree")).next().is_some(), "the terms sheet is shown before sending");
        pane_shot(&mut h, &format!("com42-terms-{}-{theme}", lang()));
        h.state_mut().send(Event::Click("terms:cancel".into()));
        h.state_mut().send(Event::Click("place:settings".into()));
        h.run();
        pane_shot(&mut h, &format!("com42-settings-{}-{theme}", lang()));
    }
}
