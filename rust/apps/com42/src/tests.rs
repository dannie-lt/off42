//! COM42 against the local fake relay and Dannie ID token endpoint of com42-core's tests: the terms gate, meetings
//! and join links, two devices chatting with files, blocking and reporting, sign-in in a simulated browser and
//! incoming calls (rung, auto-declined when blocked). Nothing leaves 127.0.0.1.
use super::*;
use pane42::testing::{button, click, rows, shows, type_text};

#[path = "../../../crates/com42-core/tests/fake_relay/mod.rs"]
mod fake_relay;
use fake_relay::*;

pub(crate) fn english() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if std::env::var_os("OFF42_LANGUAGE").is_none() {
            std::env::set_var("OFF42_LANGUAGE", "en");
        }
    });
}

fn device(dir: &Path, base: &str, name: &str, endpoints: Option<OidcEndpoints>) -> ComApp {
    english();
    let mut store = ComStore::open(dir.join("COM42")).unwrap();
    store.config.public_base_url = base.into();
    store.config.display_name = name.into();
    store.save().unwrap();
    drop(store);
    let net = NetConfig { endpoints: endpoints.unwrap_or_else(OidcEndpoints::production), auto_poll: false };
    ComApp::open(&dir.join("COM42"), &dir.join("Contacts"), net).unwrap()
}

/// Polls until the workers are idle.
fn settle(app: &mut ComApp) -> Vec<Effect> {
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut effects = Vec::new();
    loop {
        effects.extend(app.poll().1);
        if !app.busy() && app.sign_in.is_none() {
            // Late events (call rings) arrive right after a sync.
            std::thread::sleep(Duration::from_millis(30));
            effects.extend(app.poll().1);
            return effects;
        }
        assert!(Instant::now() < deadline, "workers never finished");
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn sync(app: &mut ComApp) -> Vec<Effect> {
    app.poll_now();
    settle(app)
}

fn agree(app: &mut ComApp) -> Vec<Effect> {
    assert_eq!(app.screen().dialog.as_ref().map(|d| d.id.as_str()), Some("terms"), "the terms are asked first");
    click(app, "terms:agree")
}

fn chat_texts(app: &mut ComApp) -> Vec<String> {
    app.screen()
        .detail
        .blocks
        .iter()
        .find_map(|b| match b {
            Block::Chat { bubbles, .. } => Some(bubbles.iter().map(|b| b.text.clone()).collect()),
            _ => None,
        })
        .unwrap_or_default()
}

#[test]
fn terms_gate_meeting_and_join() {
    let (base, relay) = fake_relay();
    let dir = tempfile::tempdir().unwrap();
    let mut app = device(dir.path(), &base, "Anna", None);
    assert!(app.terms().needs_acceptance());

    // Cancel: nothing is created.
    assert!(click(&mut app, "new-meeting").is_empty());
    click(&mut app, "terms:cancel");
    assert!(app.with_store(|s| s.rooms().is_empty()));
    assert!(app.terms().needs_acceptance());

    // The terms page in the app's language.
    assert_eq!(click(&mut app, "new-meeting"), vec![]);
    assert_eq!(click(&mut app, "terms:read"), vec![Effect::OpenUrl("https://off42.cc/en/terms/".into())]);
    let effects = agree(&mut app);
    let room = app.current_room().expect("a meeting");
    let invite = format!("{base}/join/{}", room.slug);
    assert!(matches!(&effects[..], [Effect::CopyText(link), Effect::Toast { .. }] if *link == invite), "{effects:?}");
    // The call page opens once the room is registered: the host key and a room token ride in the fragment.
    let opened = settle(&mut app);
    let url = opened.iter().find_map(|e| match e { Effect::OpenUrl(u) => Some(u.clone()), _ => None }).expect("the call page opens");
    let key = room.host_token.clone().unwrap();
    assert!(url.starts_with(&format!("{invite}?")) && url.contains("autojoin=1"), "{url}");
    let fragment = url.split_once('#').expect("credentials in the fragment").1;
    assert!(fragment.starts_with(&format!("hk={key}&rt=rt1.")), "{url}");
    assert!(!url.contains("hostToken"), "{url}");
    {
        let r = relay.lock().unwrap();
        let fake = &r.rooms[&room.slug];
        assert!(fake.creator.starts_with("g:"), "a guest organiser: {}", fake.creator);
        assert_eq!(fake.host_key_hash, com42_core::account::pkce_challenge(&key), "only the host key's hash is kept");
    }
    let saved = std::fs::read_to_string(dir.path().join("COM42/terms.json")).unwrap();
    assert!(saved.contains(TERMS_VERSION));

    // Accepted: no second question; Settings shows the version.
    assert!(matches!(&click(&mut app, "new-meeting")[..], [Effect::CopyText(_), Effect::Toast { .. }]));
    assert!(settle(&mut app).iter().any(|e| matches!(e, Effect::OpenUrl(_))));
    click(&mut app, "place:settings");
    assert!(shows(&app.screen(), &format!("Version of {TERMS_VERSION}, accepted on")));

    // A newer version asks again.
    std::fs::write(dir.path().join("COM42/terms.json"), r#"{"version":"2025-01-01","acceptedAtMs":1}"#).unwrap();
    let mut again = device(dir.path(), &base, "Anna", None);
    click(&mut again, "join");
    type_text(&mut again, "join:link", "???");
    click(&mut again, "join:go");
    assert!(shows(&again.screen(), "This is not a COM42 link."));
    type_text(&mut again, "join:link", &invite);
    click(&mut again, "join:go");
    assert!(shows(&again.screen(), "The COM42 terms of use have changed."));
    assert!(click(&mut again, "terms:agree").is_empty());
    let effects = settle(&mut again);
    assert!(matches!(&effects[..], [Effect::OpenUrl(u)] if u.contains(&room.slug) && u.contains("#hk=")), "{effects:?}");
}

#[test]
fn two_devices_chat_files_block_and_report() {
    let (base, relay) = fake_relay();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut anna = device(d1.path(), &base, "Anna", None);
    let mut boris = device(d2.path(), &base, "Boris", None);

    // Anna opens a room by link and writes; the first message asks for the terms.
    click(&mut anna, "join");
    type_text(&mut anna, "join:link", &format!("{base}/join/team-sync"));
    click(&mut anna, "join:go");
    agree(&mut anna);
    settle(&mut anna);
    type_text(&mut anna, "draft", "Hello from Anna");
    assert!(click(&mut anna, "send").is_empty());
    settle(&mut anna);
    let file = d1.path().join("plan.txt");
    std::fs::write(&file, "the plan").unwrap();
    anna.event(Event::Picked { request: "attach".into(), paths: vec![file] });
    settle(&mut anna);
    assert!(relay.lock().unwrap().messages.get("team-sync").is_some_and(|m| m.len() == 2));

    // Boris joins the same room and receives both, with the file downloaded.
    boris.event(Event::Dropped(vec![])); // nothing happens without a room
    click(&mut boris, "join");
    type_text(&mut boris, "join:link", "team-sync");
    click(&mut boris, "join:go");
    agree(&mut boris);
    let effects = sync(&mut boris);
    assert!(effects.iter().all(|e| !matches!(e, Effect::Toast { error: true, .. })), "{effects:?}");
    let texts = chat_texts(&mut boris);
    assert!(texts.contains(&"Hello from Anna".to_string()), "{texts:?}");
    let room = boris.current_room().unwrap();
    let file_msg = boris.with_store(|s| s.messages_for(&room.id).into_iter().find(|m| m.has_file()).unwrap());
    let local = file_msg.local_file_path.clone().expect("downloaded");
    assert_eq!(std::fs::read_to_string(local).unwrap(), "the plan");

    // Reply and react through the message dialog (clicking a bubble).
    let hello = boris.with_store(|s| s.messages_for(&room.id).into_iter().find(|m| m.body == "Hello from Anna").unwrap());
    boris.event(Event::Click(format!("msg:{}", hello.id)));
    assert_eq!(boris.screen().dialog.unwrap().id, "message");
    click(&mut boris, "msg:reply");
    type_text(&mut boris, "draft", "Hi Anna");
    click(&mut boris, "send");
    settle(&mut boris);
    sync(&mut anna);
    let reply = anna.with_store(|s| s.messages().iter().find(|m| m.body == "Hi Anna").cloned()).expect("Anna got the reply");
    assert!(reply.reply_preview.unwrap_or_default().contains("Hello from Anna"));

    // Anna reports Boris's message: a prefilled email, nothing sent by the app.
    let id = reply.id.clone();
    anna.event(Event::Click(format!("msg:{id}")));
    click(&mut anna, "msg:report");
    anna.event(Event::Segment { id: "r:reason".into(), index: 1 });
    type_text(&mut anna, "r:details", "Rude");
    anna.event(Event::Toggle { id: "r:block".into(), value: true });
    let effects = click(&mut anna, "r:send");
    let Effect::OpenUrl(mailto) = &effects[0] else { panic!("{effects:?}") };
    assert!(mailto.starts_with("mailto:info@dnn.cc?subject=COM42%20report&body="), "{mailto}");
    let body = percent_decode(mailto.split("body=").nth(1).unwrap());
    for line in ["Reason: harassment", "Details: Rude", "Reported person: Boris", "Room: team-sync", &format!("Message ID: {id}"), "Hi Anna", "Reporter: not signed in"] {
        assert!(body.contains(line), "{line} missing in\n{body}");
    }
    assert!(matches!(&effects[1], Effect::Toast { text, .. } if text == "Boris is blocked"));

    // Boris is blocked by name in this room: his messages are hidden, also new ones.
    assert!(!chat_texts(&mut anna).contains(&"Hi Anna".to_string()));
    type_text(&mut boris, "draft", "Are you there?");
    click(&mut boris, "send");
    settle(&mut boris);
    sync(&mut anna);
    assert!(!chat_texts(&mut anna).contains(&"Are you there?".to_string()));
    // The list is kept on disk in the Mac format, and shown in Settings with Unblock.
    assert!(d1.path().join("COM42/blocked-local.json").is_file());
    click(&mut anna, "place:settings");
    let blocked = rows(&anna.screen(), "blocked")[0].id.clone();
    let effects = anna.event(Event::Select { list: "blocked".into(), id: blocked.clone() });
    assert!(matches!(&effects[..], [Effect::Confirm { .. }]));
    anna.event(Event::Confirmed { request: format!("unblock:{}", blocked.trim_start_matches("blocked:")), ok: true });
    assert!(anna.blocked().is_empty());
    anna.event(Event::Select { list: "places".into(), id: "place:chats".into() });
    assert!(chat_texts(&mut anna).contains(&"Are you there?".to_string()));
}

#[test]
fn host_removes_bans_and_unbans_people_with_confirmation() {
    let (base, relay) = fake_relay();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut anna = device(d1.path(), &base, "Anna", None);
    let mut boris = device(d2.path(), &base, "Boris", None);
    agree_terms_silently(&mut anna);
    agree_terms_silently(&mut boris);

    // Anna organises a meeting; Boris joins by its link and writes.
    click(&mut anna, "new-meeting");
    settle(&mut anna);
    let room = anna.current_room().unwrap();
    click(&mut boris, "join");
    type_text(&mut boris, "join:link", &format!("{base}/join/{}", room.slug));
    click(&mut boris, "join:go");
    settle(&mut boris);
    type_text(&mut boris, "draft", "Hi host");
    click(&mut boris, "send");
    settle(&mut boris);
    let boris_id = relay.lock().unwrap().rooms[&room.slug].members.iter().find(|(_, m)| m.0 == "Boris").map(|(p, _)| p.clone()).unwrap();
    assert!(boris_id.starts_with("g:"));

    // Boris is no host: Details lists the people without host actions.
    click(&mut boris, "room-info");
    settle(&mut boris);
    let screen = boris.screen();
    assert!(shows(&screen, "Participants") && shows(&screen, "Anna") && shows(&screen, "Host"), "{:?}", pane42::testing::texts(&screen));
    assert!(button(&screen, &format!("member-ban:{boris_id}")).is_none());
    assert!(!pane42::testing::buttons(&screen).iter().any(|b| b.id.starts_with("member-")));

    // Anna, the host, sees Remove… and Ban… for Boris (not for herself); each asks first.
    click(&mut anna, "room-info");
    settle(&mut anna);
    let screen = anna.screen();
    assert!(shows(&screen, "You are the host: you can remove or ban people here."));
    assert!(shows(&screen, "Boris") && shows(&screen, "You"));
    assert_eq!(pane42::testing::buttons(&screen).iter().filter(|b| b.id.starts_with("member-")).count(), 2);
    let effects = click(&mut anna, &format!("member-ban:{boris_id}"));
    let [Effect::Confirm { request, title, danger: true, .. }] = &effects[..] else { panic!("{effects:?}") };
    assert_eq!((request.as_str(), title.as_str()), (format!("member-ban:{boris_id}").as_str(), "Ban Boris?"));
    // Cancel does nothing.
    anna.event(Event::Confirmed { request: request.clone(), ok: false });
    assert!(settle(&mut anna).is_empty() && relay.lock().unwrap().rooms[&room.slug].bans.is_empty());
    anna.event(Event::Confirmed { request: request.clone(), ok: true });
    let effects = settle(&mut anna);
    assert!(effects.iter().any(|e| matches!(e, Effect::Toast { text, error: false } if text == "Boris is banned from this room")), "{effects:?}");
    assert!(relay.lock().unwrap().rooms[&room.slug].bans.contains_key(&boris_id));
    // The list is fetched again: Boris is under Banned with Unban.
    let screen = anna.screen();
    assert!(shows(&screen, "Banned") && button(&screen, &format!("member-unban:{boris_id}")).is_some());
    // Boris is refused by the relay now.
    type_text(&mut boris, "draft", "Still here?");
    click(&mut boris, "send");
    let effects = settle(&mut boris);
    assert!(effects.iter().any(|e| matches!(e, Effect::Toast { text, error: true } if text.contains("banned"))), "{effects:?}");

    // Unban, then remove (Boris may come back by the link).
    let effects = click(&mut anna, &format!("member-unban:{boris_id}"));
    let [Effect::Confirm { request, title, danger: false, .. }] = &effects[..] else { panic!("{effects:?}") };
    assert_eq!(title, "Unban Boris?");
    anna.event(Event::Confirmed { request: request.clone(), ok: true });
    assert!(settle(&mut anna).iter().any(|e| matches!(e, Effect::Toast { text, .. } if text == "Boris can join again")));
    assert!(relay.lock().unwrap().rooms[&room.slug].bans.is_empty());
    sync(&mut boris); // back by the link
    click(&mut anna, "room:cancel");
    click(&mut anna, "room-info");
    settle(&mut anna);
    let effects = click(&mut anna, &format!("member-remove:{boris_id}"));
    let [Effect::Confirm { request, title, .. }] = &effects[..] else { panic!("{effects:?}") };
    assert_eq!(title, "Remove Boris from this room?");
    anna.event(Event::Confirmed { request: request.clone(), ok: true });
    assert!(settle(&mut anna).iter().any(|e| matches!(e, Effect::Toast { text, .. } if text == "Boris was removed from the room")));
    assert!(!relay.lock().unwrap().rooms[&room.slug].members.contains_key(&boris_id));
    assert!(!shows(&anna.screen(), "Boris"));
}

/// Signs in through the fake IdP: the app opens the authorize URL, the "browser" follows it.
fn sign_in(app: &mut ComApp, idp: &Arc<Mutex<Idp>>) {
    let effects = click(app, "sign-in");
    let Some(Effect::OpenUrl(url)) = effects.first().cloned() else { panic!("{effects:?}") };
    assert!(url.contains("code_challenge_method=S256") && url.contains("client_id=off42"));
    let idp = idp.clone();
    let browser = std::thread::spawn(move || simulate_browser(&url, &idp, false));
    let effects = settle(app);
    assert!(browser.join().unwrap().contains("Signed in"));
    assert!(effects.iter().any(|e| matches!(e, Effect::Toast { text, .. } if text == "Signed in as Anna Berg")), "{effects:?}");
}

#[test]
fn sign_in_account_page_and_calls() {
    let (base, relay) = fake_relay();
    let (endpoints, idp) = fake_idp();
    let dir = tempfile::tempdir().unwrap();
    let mut app = device(dir.path(), &base, "Guest", Some(endpoints));
    sign_in(&mut app, &idp);
    let screen = app.screen();
    assert!(shows(&screen, "DN-4820017359"));
    // Only the profile is kept: no email or phone on disk.
    let saved = std::fs::read_to_string(dir.path().join("COM42/account.json")).unwrap();
    assert!(!saved.contains("anna@example.com") && !saved.contains("+370"));
    // "Account & contacts" opens login.dannie.cc's page (kc_action) — never a form here.
    let effects = click(&mut app, "account-contacts");
    assert!(matches!(&effects[0], Effect::OpenUrl(u) if u.contains("kc_action=dncc-passport")));
    click(&mut app, "sign-in-cancel");
    settle(&mut app);
    agree_terms_silently(&mut app);

    // Signed-in requests carry the access token as a Bearer, renewed before it expires (the fake one lasts 2 s).
    sync(&mut app);
    settle(&mut app);
    assert_eq!(idp.lock().unwrap().refreshed, 1, "the access token is refreshed");
    let at2 = idp_access_token("AT-2");
    assert_eq!(app.account.access_token().as_deref(), Some(at2.as_str()));
    relay.lock().unwrap().auth_seen.clear();
    sync(&mut app);
    settle(&mut app);
    let seen = relay.lock().unwrap().auth_seen.clone();
    assert!(!seen.is_empty() && seen.iter().all(|a| *a == format!("Bearer {at2}")), "{seen:?}");
    {
        let r = relay.lock().unwrap();
        assert!(r.requests.iter().any(|q| q == "POST /api/users/sync-dnn"), "the directory entry is refreshed");
        assert_eq!(r.users["0b6f-sub"].dncc_id, "DN-4820017359");
    }

    // A ring from Max shows the incoming call; Accept opens the call page with a room token, never the access token.
    let mut rc = com42_core::relay::RelayClient::new(&base);
    rc.set_access_token(Some(access_token("u-max", "DN-5555555555", "Max")));
    rc.call_invite("0b6f-sub", "dm-max", false, "Max").unwrap();
    let effects = sync(&mut app);
    assert!(effects.iter().any(|e| matches!(e, Effect::Notify { title, .. } if title == "Max")), "{effects:?}");
    assert_eq!(app.screen().dialog.unwrap().id, "incoming");
    assert!(click(&mut app, "incoming:accept").is_empty());
    let effects = settle(&mut app);
    assert!(matches!(&effects[..], [Effect::OpenUrl(u)] if u.contains("/join/dm-max?") && u.contains("#rt=rt1.")), "{effects:?}");
    let Effect::OpenUrl(url) = &effects[0] else { unreachable!() };
    let claims_part = at2.split('.').nth(1).unwrap();
    assert!(!url.contains(&at2) && !url.contains(claims_part), "the account token never goes into a URL: {url}");
    let rt = url.split("#rt=").nth(1).unwrap();
    assert!(rt.starts_with("rt1."));

    // Max blocked: his next ring is declined without showing anything, and he gets a decline.
    app.event(Event::Click("block-peer".into()));
    click(&mut app, "block:go");
    assert!(app.blocked().is_blocked("u-max"));
    assert!(dir.path().join("COM42/blocked-0b6f-sub.json").is_file() || std::fs::read_dir(dir.path().join("COM42")).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("blocked-0b6f")));
    rc.call_invite("0b6f-sub", "dm-max", false, "Max").unwrap();
    let effects = sync(&mut app);
    settle(&mut app);
    assert!(app.screen().dialog.is_none(), "no ringing for a blocked caller");
    assert!(!effects.iter().any(|e| matches!(e, Effect::Notify { .. })));
    let declined = relay.lock().unwrap().events.get("u-max").is_some_and(|q| q.iter().any(|e| e["type"] == "call_decline"));
    assert!(declined, "the caller is told the call was declined");

    // Signing out keeps the account's block list for next time and removes the relay directory entry.
    click(&mut app, "sign-out");
    assert!(app.blocked().is_empty(), "the signed-out list is separate");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !relay.lock().unwrap().requests.iter().any(|q| q == "POST /api/users/unlink-dnn") {
        assert!(Instant::now() < deadline, "unlink-dnn was not sent");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!relay.lock().unwrap().users.contains_key("0b6f-sub"));
}

fn agree_terms_silently(app: &mut ComApp) {
    app.terms.accept(now_ms()).unwrap();
}

fn percent_decode(s: &str) -> String {
    com42_core::percent_decode(s, false)
}

#[test]
fn reactions_are_gated_and_saved_messages_are_not() {
    let (base, _relay) = fake_relay();
    let dir = tempfile::tempdir().unwrap();
    let mut app = device(dir.path(), &base, "Anna", None);
    // Notes to self need no terms.
    click(&mut app, "saved");
    type_text(&mut app, "draft", "buy milk");
    click(&mut app, "send");
    assert!(app.screen().dialog.is_none(), "Saved Messages are not gated");
    assert!(chat_texts(&mut app).contains(&"buy milk".to_string()));
    settle(&mut app);
    assert!(app.terms().needs_acceptance());

    // A reaction in a shared room asks first; Cancel adds nothing.
    let room = app.with_store(|s| s.ensure_room("team", None, RoomKind::Meeting, false).unwrap());
    let m = app.with_store(|s| s.add_message("team", MessageDraft { body: "hi".into(), ..Default::default() }).unwrap());
    app.event(Event::Select { list: "rooms".into(), id: format!("room:{}", room.id) });
    settle(&mut app);
    app.event(Event::Click(format!("msg:{}", m.id)));
    click(&mut app, "react:👍");
    assert_eq!(app.screen().dialog.map(|d| d.id), Some("terms".to_string()));
    click(&mut app, "terms:cancel");
    assert!(app.with_store(|s| s.message(&m.id).unwrap().reactions.is_empty()));
    app.event(Event::Click(format!("msg:{}", m.id)));
    click(&mut app, "react:👍");
    agree(&mut app);
    assert_eq!(app.with_store(|s| s.message(&m.id).unwrap().reactions[0].emoji.clone()), "👍");
    settle(&mut app);
}
