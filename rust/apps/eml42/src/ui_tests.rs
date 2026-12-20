//! EML42 in the egui host: the window draws and reacts; with `--features shots` and `OFF42_SHOTS_DIR` the states are
//! saved as `eml42-<view>-<language>-<light|dark>.png`. Run once per language with `OFF42_LANGUAGE`.
use super::*;
use egui42::testing::{pane_harness, pane_shot};
use egui_kittest::kittest::Queryable;

fn lang() -> String {
    std::env::var("OFF42_LANGUAGE").unwrap_or_else(|_| "en".into())
}

/// A mailbox with a few local messages (no network).
fn sample(dir: &Path) -> EmlApp {
    let mut store = MailStore::open(&dir.join("EML42")).unwrap();
    let a = store.add_account(Account::for_email("me@example.com", &t("Me"))).unwrap();
    store.ensure_mailbox(&a.id, MailboxRole::Inbox).unwrap();
    store.ensure_mailbox(&a.id, MailboxRole::Sent).unwrap();
    store.ensure_mailbox(&a.id, MailboxRole::Drafts).unwrap();
    let now = chrono::Utc::now().timestamp();
    for (i, (from, subject, body)) in [
        ("Anna Petrova <anna@example.org>", t("Contract No. 17"), t("I looked at the contract. Section 3.1 moves the delivery.")),
        ("Max <max@example.org>", t("Project call"), t("Join the call at 15:00: https://com.off42.cc/join/project")),
        ("Olga <olga@example.org>", t("Lunch with partners"), t("Thursday at 13:00 works for me.")),
    ]
    .iter()
    .enumerate()
    {
        let raw = format!(
            "From: {from}\r\nTo: me@example.com\r\nSubject: {subject}\r\nDate: {}\r\nMessage-ID: <{i}@sample>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n",
            eml42_core::format_rfc5322_date(now - i as i64 * 5400, 0)
        );
        let flags = eml42_core::Flags { seen: i > 0, ..Default::default() };
        store.add_message(&a.id, "INBOX", raw.as_bytes(), flags).unwrap();
    }
    drop(store);
    EmlApp::open(&dir.join("EML42"), &dir.join("Contacts"), NetOptions { timeout_secs: 0, ..Default::default() }).unwrap()
}

#[test]
fn window_draws_list_reading_and_compose() {
    crate::tests::english();
    for dark in [false, true] {
        let theme = if dark { "dark" } else { "light" };
        let dir = tempfile::tempdir().unwrap();
        let mut h = pane_harness(Box::new(sample(dir.path())), dark);
        h.run();
        let first = h.state().screen().list.blocks.iter().find_map(|b| match b {
            Block::List { rows, .. } => rows.first().map(|r| r.id.clone()),
            _ => None,
        });
        h.state_mut().send(Event::Select { list: "messages".into(), id: first.expect("messages listed") });
        h.run();
        assert!(h.query_all_by_label(&t("Reply")).next().is_some(), "the reading pane offers Reply");
        pane_shot(&mut h, &format!("eml42-reading-{}-{theme}", lang()));
        h.state_mut().send(Event::Click("reply".into()));
        h.run();
        pane_shot(&mut h, &format!("eml42-compose-{}-{theme}", lang()));
        h.state_mut().send(Event::Click("compose:cancel".into()));
        h.state_mut().send(Event::Click("add-account".into()));
        h.run();
        pane_shot(&mut h, &format!("eml42-account-{}-{theme}", lang()));
    }
}
