//! The calls engine on a temporary folder: rooms and messages, files, reactions, exports and imports, links and the
//! call page, the loopback sign-in listener (state check, provider errors, cancel), and error mapping of relay calls
//! without a relay, and the relay calls of the engine against com42-core's local fake relay (credentials, host keys,
//! members and host actions, directory lookup and ringing). Nothing leaves 127.0.0.1.
use super::*;
use crate::CommError;
use std::io::{Read, Write};

fn engine() -> (tempfile::TempDir, Arc<CallsEngine>) {
    let dir = tempfile::tempdir().unwrap();
    let engine = CallsEngine::open(dir.path().to_string_lossy().into_owned()).unwrap();
    (dir, engine)
}

#[test]
fn rooms_messages_files_and_exports() {
    let (dir, engine) = engine();
    assert_eq!(engine.config().public_base_url, calls_default_base_url());
    engine.set_display_name("Ann".into()).unwrap();
    assert!(!engine.is_signed_in());
    assert_eq!(engine.profile(), CallsProfile { calls_allowed: true, ..Default::default() });

    let meeting = engine.create_quick_meeting(Some("Planning".into())).unwrap();
    assert_eq!((meeting.kind, meeting.is_host), (CallsRoomKind::Meeting, true));
    let link = engine.invite_link(meeting.id.clone()).unwrap();
    assert_eq!(link, calls_invite_link(calls_default_base_url(), meeting.slug.clone()));
    assert_eq!(calls_parse_invite_slug(link.clone()).as_deref(), Some(meeting.slug.as_str()));
    assert_eq!(calls_join_link_in_text(format!("Join: {link} today")).as_deref(), Some(link.as_str()));
    assert!(calls_deep_link(meeting.slug.clone()).starts_with("com42://"));
    let page = engine.call_page_url(meeting.id.clone(), true, Some("Bob".into())).unwrap();
    let key = engine.with(|s| Ok(room_of(&s.store, &meeting.id)?.host_token.unwrap())).unwrap();
    assert!(page.contains("autojoin=1") && page.contains("audioOnly=1") && page.ends_with(&format!("#hk={key}")), "{page}");
    assert!(!page.contains("hostToken"), "the host key is in the fragment only: {page}");
    assert!(!link.contains("hostToken"));

    // Joining someone else's room by its link: not the organiser.
    let joined = engine
        .ensure_room("https://com.off42.cc/join/team-standup".into(), Some("Stand-up".into()), CallsRoomKind::Channel, false)
        .unwrap();
    assert_eq!((joined.slug.as_str(), joined.is_host), ("team-standup", false));
    let page = engine.call_page_url(joined.id.clone(), false, None).unwrap();
    assert!(!page.contains("hostToken") && !page.contains('#'), "{page}");
    assert!(matches!(engine.ensure_room(" ".into(), None, CallsRoomKind::Channel, false), Err(CommError::InvalidInput { .. })));
    let saved = engine.ensure_saved_messages_room("Saved".into()).unwrap();
    assert_eq!(saved.kind, CallsRoomKind::Saved);
    let direct = engine.open_direct_chat(Some("sub-bob".into()), "Bob".into(), "".into()).unwrap();
    assert_eq!(direct.peer_user_id.as_deref(), Some("sub-bob"));

    let hello = engine.add_message(meeting.slug.clone(), CallsMessageDraft { body: "Hello".into(), ..Default::default() }).unwrap();
    assert_eq!((hello.sender.as_str(), hello.delivery_status), ("Ann", Some(CallsDeliveryStatus::Pending)));
    let reply = engine
        .add_message(meeting.slug.clone(), CallsMessageDraft { body: "Hi!".into(), reply_to_id: Some(hello.id.clone()), ..Default::default() })
        .unwrap();
    assert!(reply.reply_preview.unwrap().contains("Hello"));
    let src = dir.path().join("agenda.txt");
    std::fs::write(&src, b"1. Budget").unwrap();
    let file = engine.add_file_message(meeting.slug.clone(), src.to_string_lossy().into_owned(), "".into()).unwrap();
    assert_eq!(file.attachment_name.as_deref(), Some("agenda.txt"));
    assert_eq!(file.file_size, Some(9));
    let stored = file.local_file_path.clone().unwrap();
    assert!(stored.starts_with(&engine.files_dir()));
    assert_eq!(std::fs::read(&stored).unwrap(), b"1. Budget");
    assert!(matches!(
        engine.add_file_message(meeting.slug.clone(), dir.path().join("missing").to_string_lossy().into_owned(), "".into()),
        Err(CommError::Io { .. })
    ));

    let r = engine.toggle_reaction(hello.id.clone(), "👍".into()).unwrap();
    assert_eq!(r, vec![CallsReaction { emoji: "👍".into(), actors: vec!["Ann".into()] }]);
    assert!(engine.toggle_reaction(hello.id.clone(), "👍".into()).unwrap().is_empty());
    engine.mark_deleted(reply.id.clone()).unwrap();
    assert!(engine.message(reply.id.clone()).unwrap().deleted);
    assert_eq!(engine.messages(meeting.id.clone()).len(), 3);

    let text = engine.export_chat(meeting.id.clone(), CallsChatFormat::Text, "en".into()).unwrap();
    assert!(text.contains("Hello") && text.contains(&link));
    assert!(engine.export_chat(meeting.id.clone(), CallsChatFormat::Html, "ru".into()).unwrap().contains("<html"));
    let json = engine.export_chat(meeting.id.clone(), CallsChatFormat::Json, "".into()).unwrap();
    assert!(!json.contains("hostToken"));
    assert_eq!(engine.export_file_name(meeting.id.clone()).unwrap(), "Planning");
    let ics = engine.call_invitation_ics(meeting.id.clone(), "".into(), 1_800_000_000, 45, "".into()).unwrap();
    let invitation = calls_parse_invitation(ics).unwrap();
    assert_eq!(invitation.title.as_deref(), Some("Call: Planning"));
    assert_eq!((invitation.start, invitation.end), (Some(1_800_000_000), Some(1_800_000_000 + 45 * 60)));
    assert_eq!(invitation.join_link.as_deref(), Some(link.as_str()));
    assert_eq!(calls_app_for_extension("xlsx".into()).as_deref(), Some("XLS42"));

    // Import the archive on another device.
    let (_other_dir, other) = engine_pair();
    assert_eq!(other.import_chat(json.clone()).unwrap(), 3);
    assert_eq!(other.import_chat(json).unwrap(), 0, "already there");
    assert!(!other.room_by_slug(meeting.slug.clone()).unwrap().is_host);
    assert!(matches!(other.import_chat("{".into()), Err(CommError::Format { .. })));

    engine.rename_room(joined.id.clone(), "Daily".into()).unwrap();
    assert_eq!(engine.room(joined.id.clone()).unwrap().title, "Daily");
    engine.mark_read(meeting.id.clone()).unwrap();
    assert_eq!(engine.total_unread(), 0);
    engine.remove_message(file.id.clone()).unwrap();
    assert!(engine.message(file.id).is_none());
    engine.delete_room(joined.id.clone()).unwrap();
    assert!(engine.room(joined.id.clone()).is_none());
    assert!(matches!(engine.invite_link(joined.id), Err(CommError::NotFound { .. })));
    assert!(engine.call_log().is_empty());

    // Persisted.
    let rooms = engine.rooms().len();
    drop(engine);
    let engine = CallsEngine::open(dir.path().to_string_lossy().into_owned()).unwrap();
    assert_eq!(engine.rooms().len(), rooms);
    assert_eq!(engine.config().display_name, "Ann");
    std::fs::write(dir.path().join("comstore.json"), "{").unwrap();
    assert!(matches!(CallsEngine::open(dir.path().to_string_lossy().into_owned()), Err(CommError::Format { .. })));
}

fn engine_pair() -> (tempfile::TempDir, Arc<CallsEngine>) {
    engine()
}

#[test]
fn authorize_urls_and_sign_out() {
    let pkce = calls_new_pkce();
    assert_eq!(pkce.verifier.len(), 43);
    let url = calls_authorize_url("cc.off42.app:/callback".into(), pkce.state.clone(), pkce.challenge.clone(), CallsSignInAction::SignIn);
    assert!(url.starts_with("https://login.dannie.cc/realms/projects/protocol/openid-connect/auth?client_id=off42&"));
    assert!(url.contains("code_challenge_method=S256") && !url.contains("kc_action"));
    let contacts = calls_authorize_url("x".into(), "s".into(), "c".into(), CallsSignInAction::AccountContacts);
    assert!(contacts.contains("kc_action=dncc-passport") && contacts.contains("scope=openid&"));
    let delete = calls_authorize_url("x".into(), "s".into(), "c".into(), CallsSignInAction::DeleteAccount);
    assert!(delete.contains("kc_action=zp-delete-account"));

    // Signing out while signed out is fine and clears the relay identity.
    let (_dir, engine) = engine();
    let mut c = engine.config();
    c.my_user_id = "sub-1".into();
    engine.set_config(c).unwrap();
    engine.sign_out().unwrap();
    assert!(engine.config().my_user_id.is_empty());
}

/// Sends the browser's redirect to the loopback listener and returns the HTTP answer.
#[cfg(not(target_os = "ios"))]
fn redirect(redirect_uri: &str, query: &str) -> String {
    let port: u16 = redirect_uri.trim_start_matches("http://localhost:").trim_end_matches("/callback").parse().unwrap();
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(s, "GET /callback?{query} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
    let mut answer = String::new();
    s.read_to_string(&mut answer).unwrap();
    answer
}

#[cfg(not(target_os = "ios"))]
#[test]
fn loopback_sign_in_checks_state_errors_and_cancel() {
    let (_dir, engine) = engine();
    assert!(matches!(engine.wait_for_sign_in(1, CallsCallbackPage::default()), Err(CommError::InvalidInput { .. })));

    let start = engine.start_sign_in(CallsSignInAction::SignIn).unwrap();
    assert!(start.redirect_uri.starts_with("http://localhost:") && start.authorize_url.contains("client_id=off42"));
    assert!(start.authorize_url.contains(&format!("redirect_uri={}", core::percent_encode(&start.redirect_uri))));
    let uri = start.redirect_uri.clone();
    let browser = std::thread::spawn(move || redirect(&uri, "code=abc&state=forged"));
    let page = CallsCallbackPage { lang: "ru".into(), failure_heading: "Вход не завершён".into(), ..Default::default() };
    assert_eq!(engine.wait_for_sign_in(10, page).unwrap_err(), CommError::StateMismatch);
    let answer = browser.join().unwrap();
    assert!(answer.starts_with("HTTP/1.1 400") && answer.contains("Вход не завершён") && answer.contains("lang=\"ru\""));

    let start = engine.start_sign_in(CallsSignInAction::AccountContacts).unwrap();
    assert!(start.authorize_url.contains("kc_action=dncc-passport"));
    let uri = start.redirect_uri.clone();
    let browser = std::thread::spawn(move || redirect(&uri, "error=access_denied&error_description=Not%20now"));
    assert_eq!(engine.wait_for_sign_in(10, CallsCallbackPage::default()).unwrap_err(), CommError::Auth { reason: "Not now".into() });
    browser.join().unwrap();

    engine.start_sign_in(CallsSignInAction::DeleteAccount).unwrap();
    let waiting = engine.clone();
    let wait = std::thread::spawn(move || waiting.wait_for_sign_in(30, CallsCallbackPage::default()));
    std::thread::sleep(std::time::Duration::from_millis(200));
    engine.cancel_sign_in();
    assert_eq!(wait.join().unwrap().unwrap_err(), CommError::Cancelled);

    engine.start_sign_in(CallsSignInAction::SignIn).unwrap();
    assert!(matches!(engine.wait_for_sign_in(1, CallsCallbackPage::default()), Err(CommError::Timeout { .. })));
}

#[cfg(not(target_os = "ios"))]
#[test]
fn relay_calls_map_errors_without_a_relay() {
    let (_dir, engine) = engine();
    let mut c = engine.config();
    c.public_base_url = "http://127.0.0.1:1".into();
    engine.set_config(c).unwrap();
    let room = engine.create_quick_meeting(None).unwrap();
    let m = engine.add_message(room.slug.clone(), CallsMessageDraft { body: "x".into(), ..Default::default() }).unwrap();
    assert!(matches!(engine.send_message(m.id.clone()), Err(CommError::Network { .. })), "{:?}", engine.send_message(m.id.clone()));
    assert!(matches!(engine.register_room(room.id.clone(), true), Err(CommError::Network { .. })));
    assert!(matches!(engine.send_file(m.id.clone()), Err(CommError::InvalidInput { .. })));
    assert!(matches!(engine.download_file(m.id.clone()), Err(CommError::InvalidInput { .. })));
    assert!(matches!(engine.send_message("missing".into()), Err(CommError::NotFound { .. })));
    // Signed out: no Dannie ID to ring with or to poll for.
    assert_eq!(engine.events(None).unwrap_err(), CommError::NotSignedIn);
    assert_eq!(engine.call_invite("sub-2".into(), room.slug.clone(), false).unwrap_err(), CommError::NotSignedIn);
    assert_eq!(engine.sync_identity().unwrap_err(), CommError::NotSignedIn);
    assert!(engine.presence(vec![]).unwrap().is_empty());
    let guest = engine.ensure_room("someone-elses".into(), None, CallsRoomKind::Channel, false).unwrap();
    assert!(matches!(engine.register_room(guest.id, true), Err(CommError::InvalidInput { .. })));
    assert!(!engine.refresh_if_needed().unwrap());
}

#[cfg(not(target_os = "ios"))]
#[path = "../../com42-core/tests/fake_relay/mod.rs"]
#[allow(dead_code)]
mod fake_relay;

#[cfg(not(target_os = "ios"))]
fn on_relay(base: &str, name: &str) -> (tempfile::TempDir, Arc<CallsEngine>) {
    let (dir, engine) = engine();
    let mut c = engine.config();
    c.public_base_url = base.to_string();
    engine.set_config(c).unwrap();
    engine.set_display_name(name.into()).unwrap();
    (dir, engine)
}

#[cfg(not(target_os = "ios"))]
#[test]
fn relay_calls_with_room_tokens_host_actions_lookup_and_ringing() {
    use fake_relay::*;
    let (base, relay) = fake_relay();
    let (_a, anna) = on_relay(&base, "Anna");
    let (_b, bob) = on_relay(&base, "Bob");
    // Anna signs in (no refresh token: sign-out then needs no login.dannie.cc).
    let token = access_token("sub-anna", "DN-4820017359", "Anna");
    let profile = anna
        .apply_tokens(account::Tokens { access_token: token.clone(), refresh_token: String::new(), id_token: String::new(), expires_at_ms: 0 })
        .unwrap();
    assert_eq!((profile.user_id.as_str(), profile.dncc_id.as_str()), ("sub-anna", "DN-4820017359"));
    assert!(anna.sync_identity().unwrap());
    assert!(anna.heartbeat().unwrap());
    assert_eq!(relay.lock().unwrap().users["sub-anna"].dncc_id, "DN-4820017359");

    // Anna organises a meeting; the page gets the host key and her account's room token, never the access token.
    let meeting = anna.create_quick_meeting(Some("Plan".into())).unwrap();
    anna.register_room(meeting.id.clone(), true).unwrap();
    assert_eq!(relay.lock().unwrap().rooms[&meeting.slug].creator, "u:sub-anna");
    let page = anna.call_page_url_with_credentials(meeting.id.clone(), false, None).unwrap();
    let fragment = page.split_once('#').unwrap().1;
    assert!(fragment.starts_with("hk=") && fragment.contains("&rt=rt1."), "{page}");
    assert!(!page.contains(&token) && !page.contains(token.split('.').nth(1).unwrap()), "{page}");
    let rt = anna.room_token(meeting.id.clone()).unwrap();
    assert!(rt.token.starts_with("rt1.") && rt.is_host && rt.principal == "sub-anna", "{rt:?}");

    // Bob joins by the link as a guest and writes; Anna receives it.
    let joined = bob.ensure_room(anna.invite_link(meeting.id.clone()).unwrap(), None, CallsRoomKind::Channel, false).unwrap();
    let m = bob.add_message(joined.slug.clone(), CallsMessageDraft { body: "Hi".into(), ..Default::default() }).unwrap();
    bob.send_message(m.id.clone()).unwrap();
    let out = anna.sync_room(meeting.id.clone()).unwrap();
    assert_eq!(out.new_message_ids, vec![m.id.clone()]);
    let bob_page = bob.call_page_url_with_credentials(joined.id.clone(), true, None).unwrap();
    assert!(bob_page.contains("#rt=rt1.") && !bob_page.contains("hk="), "{bob_page}");

    // Members: Anna is the host and sees Bob; Bob is not and gets no banned list.
    let members = anna.room_members(meeting.id.clone()).unwrap();
    assert!(members.is_host && members.my_member_id == "sub-anna", "{members:?}");
    let bob_id = members.members.iter().find(|x| x.name == "Bob").map(|x| x.id.clone()).expect("Bob is a member");
    assert!(bob_id.starts_with("g:"));
    let bob_view = bob.room_members(joined.id.clone()).unwrap();
    assert!(!bob_view.is_host && bob_view.my_member_id == bob_id, "{bob_view:?}");
    assert!(bob.ban_member(joined.id.clone(), "sub-anna".into()).is_err(), "only the host bans");

    // Ban, unban, remove.
    let banned = anna.ban_member(meeting.id.clone(), bob_id.clone()).unwrap();
    assert_eq!((banned.member_id.as_str(), banned.waiting_room), (bob_id.as_str(), Some(true)));
    assert_eq!(anna.room_members(meeting.id.clone()).unwrap().bans.iter().map(|b| b.id.clone()).collect::<Vec<_>>(), vec![bob_id.clone()]);
    let m2 = bob.add_message(joined.slug.clone(), CallsMessageDraft { body: "Still?".into(), ..Default::default() }).unwrap();
    assert!(bob.send_message(m2.id.clone()).is_err(), "a banned guest is refused");
    anna.unban_member(meeting.id.clone(), bob_id.clone()).unwrap();
    assert!(relay.lock().unwrap().rooms[&meeting.slug].bans.is_empty());
    bob.sync_room(joined.id.clone()).unwrap();
    assert_eq!(anna.remove_member(meeting.id.clone(), bob_id.clone()).unwrap().member_id, bob_id);
    assert!(!relay.lock().unwrap().rooms[&meeting.slug].members.contains_key(&bob_id));

    // Lookup by exact Dannie ID only; guests have no account to look up with.
    let max = {
        let mut c = com42_core::relay::RelayClient::new(&base);
        c.set_access_token(Some(access_token("sub-max", "DN-5555555555", "Max")));
        c.sync_identity("Max").unwrap();
        c
    };
    let found = anna.lookup("dn-555 555 5555".into()).unwrap().expect("Max");
    assert_eq!((found.user_id.as_str(), found.display_name.as_str()), ("sub-max", "Max"));
    assert!(matches!(anna.lookup("Max".into()), Err(CommError::InvalidInput { .. })));
    assert_eq!(anna.lookup("DN-0000000000".into()).unwrap(), None);
    assert_eq!(bob.lookup("DN-5555555555".into()).unwrap_err(), CommError::NotSignedIn);

    // Ringing: Max gets the ring from Anna's account; Max declines; Anna sees it.
    let invite = anna.call_invite("sub-max".into(), meeting.slug.clone(), true).unwrap();
    assert!(!invite.call_id.is_empty());
    let ring = max.events(None).unwrap();
    assert!(ring.iter().any(|e| e.from_user_id == "sub-anna" && e.from_name == "Anna"), "{ring:?}");
    max.call_respond(&invite.call_id, com42_core::CallResponse::Decline, Some("Later")).unwrap();
    let back = anna.events(None).unwrap();
    assert!(back.iter().any(|e| e.event_type == CallsCallEventType::Decline && e.quick_text == "Later"), "{back:?}");
    anna.set_in_call(Some(meeting.slug.clone())).unwrap();
    let p = anna.presence(vec!["sub-max".into()]).unwrap();
    assert!(p.iter().any(|x| x.user_id == "sub-max" && x.online), "{p:?}");

    // Signing out removes the directory entry and the account's room tokens.
    anna.sign_out().unwrap();
    assert!(relay.lock().unwrap().requests.iter().any(|q| q == "POST /api/users/unlink-dnn"));
    assert!(!relay.lock().unwrap().users.contains_key("sub-anna"));
    assert_eq!(anna.heartbeat().unwrap_err(), CommError::NotSignedIn);
}
