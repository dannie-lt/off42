//! End-to-end tests against local fakes: a relay implementing server/com42-relay's API of 2026-12-20 (same JSON and
//! credential rules: account access tokens, room tokens, host keys, recipient-only acks, author/host deletion,
//! host-only remove/ban/unban, exact Dannie ID lookup), and a token endpoint plus a simulated browser for the Dannie
//! ID sign-in. Nothing leaves 127.0.0.1.
#![cfg(feature = "net")]

use std::net::TcpListener;
use std::time::Duration;

use com42_core::account::{self, Account, CallbackPage, MemoryTokenStore, SignInSession, TokenClient, Tokens};
use com42_core::links;
use com42_core::relay::api::{self, OutgoingMessage, RelayRequest, RoomHostAction};
use com42_core::relay::RelayClient;
use com42_core::{CallEventType, CallResponse, ComError, ComStore, DeliveryStatus, MessageDraft, RoomKind};

mod fake_relay;
use fake_relay::*;

const ANNA: &str = "0b6f2c1e-1111-4a5b-8c9d-000000000001";
const BOB: &str = "0b6f2c1e-2222-4a5b-8c9d-000000000002";

fn device(dir: &std::path::Path, base: &str, name: &str, uid: &str) -> ComStore {
    let mut s = ComStore::open(dir).unwrap();
    s.config.public_base_url = base.to_string();
    s.config.display_name = name.into();
    s.config.my_user_id = uid.into();
    s.save().unwrap();
    s
}

fn signed_in(base: &str, sub: &str, dncc: &str, name: &str) -> RelayClient {
    let mut c = RelayClient::new(base);
    c.set_access_token(Some(access_token(sub, dncc, name)));
    c
}

fn guest(base: &str, name: &str) -> RelayClient {
    let c = RelayClient::new(base);
    c.set_display_name(name);
    c
}

fn http_code(r: Result<String, ComError>) -> (i64, String) {
    match r {
        Err(ComError::Http { status, message }) => (status, message),
        other => panic!("expected an HTTP error, got {other:?}"),
    }
}

fn get(path: &str) -> RelayRequest {
    RelayRequest { method: "GET".into(), path: path.into(), body: None }
}

fn post(path: &str, body: serde_json::Value) -> RelayRequest {
    RelayRequest { method: "POST".into(), path: path.into(), body: Some(body.to_string()) }
}

#[test]
fn two_devices_chat_with_files_receipts_reactions_and_deletion() {
    let (base, relay) = fake_relay();
    let (da, db) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut anna = device(da.path(), &base, "Anna", ANNA);
    // Bob has no account: he gets a guest room token from the invitation link.
    let mut bob = device(db.path(), &base, "Bob", "");
    let client_a = signed_in(&base, ANNA, "DN-1111111111", "Anna");
    let client_b = guest(&base, "Bob");

    // Anna organises a room with its host key; Bob joins by the invite link.
    let room_a = anna.create_quick_meeting(Some("Project")).unwrap();
    let created = client_a.create_room(&room_a.slug, room_a.host_token.as_deref().unwrap(), "Anna", true).unwrap();
    assert!(created.is_host && created.waiting_room && created.room_token.is_none());
    {
        let r = relay.lock().unwrap();
        let room = &r.rooms[&room_a.slug];
        assert_eq!(room.creator, format!("u:{ANNA}"));
        assert_eq!(room.host_key_hash, account::pkce_challenge(room_a.host_token.as_deref().unwrap()));
        assert!(!r.bodies.iter().any(|b| b.contains("hostToken")), "the host key is sent as hostKey");
    }
    let link = links::invite_link(&base, &room_a.slug);
    let slug = links::parse_invite_slug(&link).unwrap();
    let room_b = bob.ensure_room(&slug, Some("Project"), RoomKind::Meeting, false).unwrap();

    // A text message, then a file, sent before Bob ever opened the room: they wait for the first newcomer.
    let m1 = anna.add_message(&room_a.slug, MessageDraft { body: "Привет, Bob".into(), ..Default::default() }).unwrap();
    assert_eq!(m1.delivery_status, Some(DeliveryStatus::Pending));
    client_a.send_stored(&mut anna, &m1.id).unwrap();
    assert_eq!(anna.message(&m1.id).unwrap().delivery_status, Some(DeliveryStatus::Sent));

    let src = da.path().join("Contract.docx");
    std::fs::write(&src, b"PK\x03\x04 contract bytes").unwrap();
    let fid = links::new_file_id();
    let (local, size) = anna.save_local_file_copy(&src, &fid).unwrap();
    let m2 = anna
        .add_message(
            &room_a.slug,
            MessageDraft {
                attachment_name: Some("Contract.docx".into()),
                file_id: Some(fid.clone()),
                file_size: Some(size),
                local_file_path: Some(local),
                ..Default::default()
            },
        )
        .unwrap();
    client_a.send_stored_file(&mut anna, &m2.id).unwrap();

    // Bob syncs: both arrive, the file is downloaded into Files/, both are acknowledged (and purged from the relay).
    let out = client_b.sync_room(&mut bob, &room_b.id).unwrap();
    assert_eq!(out.new_message_ids, vec![m1.id.clone(), m2.id.clone()]);
    assert_eq!(out.acked_message_ids, vec![m1.id.clone(), m2.id.clone()]);
    assert_eq!(out.active_call_peers, 0);
    let (_, path) = &out.downloaded[0];
    assert!(std::path::Path::new(path).starts_with(bob.files_dir()));
    assert_eq!(std::fs::read(path).unwrap(), b"PK\x03\x04 contract bytes");
    assert_eq!(bob.room(&room_b.id).unwrap().unread_count, 2);
    assert_eq!(bob.message(&m2.id).unwrap().local_file_path.as_deref(), Some(path.as_str()));
    let bob_id = client_b.cached_room_token(&slug).expect("Bob's guest room token").principal;
    assert!(bob_id.starts_with("g:"), "{bob_id}");
    {
        let r = relay.lock().unwrap();
        assert!(r.messages[&room_a.slug].is_empty(), "delivered messages are purged");
        assert!(r.files.is_empty(), "delivered files are purged");
        let anna_bearer = format!("Bearer {}", access_token(ANNA, "DN-1111111111", "Anna"));
        assert!(r.auth_seen.iter().all(|a| *a == anna_bearer || a.starts_with("Bearer rt1.")), "{:?}", r.auth_seen);
        assert!(r.auth_seen.iter().any(|a| a.starts_with("Bearer rt1.")), "the guest uses a room token");
    }

    // Anna sees "read" receipts; a second Bob sync is a no-op.
    let out_a = client_a.sync_room(&mut anna, &room_a.id).unwrap();
    assert!(out_a.new_message_ids.is_empty() && out_a.acked_message_ids.is_empty());
    assert_eq!(anna.message(&m1.id).unwrap().delivery_status, Some(DeliveryStatus::Read));
    assert_eq!(anna.message(&m2.id).unwrap().delivery_status, Some(DeliveryStatus::Read));
    let again = client_b.sync_room(&mut bob, &room_b.id).unwrap();
    assert!(again.new_message_ids.is_empty() && again.downloaded.is_empty());

    // Reply and reaction: the relay names the reactor and the sender after their credentials.
    let reply = bob
        .add_message(
            &room_b.slug,
            MessageDraft { body: "Got it".into(), reply_to_id: Some(m1.id.clone()), ..Default::default() },
        )
        .unwrap();
    assert_eq!(reply.reply_preview.as_deref(), Some("Anna: Привет, Bob"));
    client_b.send_stored(&mut bob, &reply.id).unwrap();
    let reactions = client_a.react(&room_a.slug, &reply.id, "👍").unwrap();
    assert_eq!(reactions[0].actors, vec!["Anna".to_string()]);
    let out_b = client_b.sync_room(&mut bob, &room_b.id).unwrap();
    assert_eq!(out_b.updated_message_ids, vec![reply.id.clone()]);
    assert_eq!(bob.message(&reply.id).unwrap().reactions[0].emoji, "👍");
    {
        let r = relay.lock().unwrap();
        let stored = r.messages[&slug].iter().find(|m| m["id"] == reply.id.as_str()).unwrap();
        assert_eq!(stored["_p"], bob_id.as_str(), "the sender is the room token's guest");
    }
    // Bob deletes his own message before Anna gets it.
    client_b.delete_message(&room_b.slug, &reply.id).unwrap();
    bob.mark_deleted(&reply.id).unwrap();
    let out_a = client_a.sync_room(&mut anna, &room_a.id).unwrap();
    assert!(out_a.new_message_ids.is_empty(), "deleted before delivery: Anna never receives it");

    // Only the author or the host deletes: Bob may not delete Anna's message, Anna (the host) may delete Bob's.
    let m3 = anna.add_message(&room_a.slug, MessageDraft { body: "Agenda".into(), ..Default::default() }).unwrap();
    client_a.send_stored(&mut anna, &m3.id).unwrap();
    assert_eq!(http_code(client_b.delete_message(&slug, &m3.id).map(|_| String::new())), (403, "forbidden".into()));
    let m4 = bob.add_message(&slug, MessageDraft { body: "spam".into(), ..Default::default() }).unwrap();
    client_b.send_stored(&mut bob, &m4.id).unwrap();
    client_a.delete_message(&slug, &m4.id).unwrap();
    assert_eq!(http_code(client_a.delete_message(&slug, &m4.id).map(|_| String::new())), (404, "not_found".into()));

    // The JSON sent never carries contact data or caller ids.
    let bodies = relay.lock().unwrap().bodies.join("\n");
    for k in ["email", "phone", "userId\"", "actorId", "fromUserId", "hash"] {
        assert!(!bodies.contains(k), "{k} sent");
    }

    // Both stores survive a reopen.
    let reopened = ComStore::open(db.path()).unwrap();
    assert_eq!(reopened.messages_for(&room_b.id).len(), 4);
}

#[test]
fn credentials_are_checked_like_the_relay() {
    let (base, _relay) = fake_relay();
    let c = RelayClient::new(&base);
    let anna = access_token(ANNA, "DN-1111111111", "Anna");

    // Account endpoints refuse room tokens and missing tokens; the client does not even try without an account.
    let rt = guest(&base, "G").room_token("team").unwrap();
    assert!(rt.token.starts_with("rt1.") && rt.principal.starts_with("g:") && !rt.is_host);
    assert_eq!(http_code(c.execute_as(&api::heartbeat(), Some(&rt.token))), (401, "account_required".into()));
    assert_eq!(
        http_code(c.execute_as(&api::room_summaries(&["team".into()]), Some(&rt.token))),
        (401, "account_required".into())
    );
    assert_eq!(http_code(c.execute_as(&api::heartbeat(), None)), (401, "missing_token".into()));
    assert!(matches!(c.heartbeat(), Err(ComError::NotSignedIn)));
    assert!(matches!(c.presence(&["x".into()]), Err(ComError::NotSignedIn)));

    // Access tokens: expired, ID tokens (typ), other clients (azp), other issuers, forged signatures.
    let claims = |k: &str, v: serde_json::Value| {
        let mut j = serde_json::json!({"iss": account::ISSUER, "typ": "Bearer", "azp": "off42", "sub": ANNA, "exp": now() / 1000 + 600});
        j[k] = v;
        access_token_with(&j)
    };
    let cases = [
        (claims("exp", serde_json::json!(now() / 1000 - 3600)), "token_expired"),
        (claims("typ", serde_json::json!("ID")), "invalid_token"),
        (claims("azp", serde_json::json!("bomprice")), "wrong_audience"),
        (claims("iss", serde_json::json!("https://auth.nomoreda.com")), "invalid_token"),
        (anna.trim_end_matches("sig").to_string() + "forged", "invalid_token"),
    ];
    for (token, code) in cases {
        assert_eq!(http_code(c.execute_as(&api::heartbeat(), Some(&token))), (401, code.to_string()));
    }
    assert!(c.execute_as(&api::heartbeat(), Some(&anna)).is_ok());

    // Room tokens: only for their room; expired ones are renewed by the client once.
    assert_eq!(http_code(c.execute_as(&api::poll("other"), Some(&rt.token))), (403, "wrong_room".into()));
    let expired = room_token_for("team", &rt.principal, "G", now() - 1000);
    assert_eq!(http_code(c.execute_as(&api::poll("team"), Some(&expired))), (401, "token_expired".into()));
    assert_eq!(http_code(c.execute_as(&api::poll("team"), None)), (401, "missing_token".into()));
    assert!(c.execute_as(&api::poll("team"), Some(&rt.token)).is_ok());
    // An account token works in any room, as the account.
    let t = signed_in(&base, ANNA, "DN-1111111111", "Anna").room_token("team").unwrap();
    assert_eq!((t.principal.as_str(), t.is_host), (ANNA, false));
    // ICE servers: an account, or a room token with its room.
    assert!(c.execute_as(&api::ice(Some("team")), Some(&rt.token)).unwrap().contains("iceServers"));
    assert_eq!(http_code(c.execute_as(&api::ice(None), Some(&rt.token))), (401, "invalid_token".into()));
    assert!(c.execute_as(&api::ice(None), Some(&anna)).is_ok());
    assert_eq!(http_code(c.execute_as(&api::ice(None), None)), (401, "missing_token".into()));
    assert!(c.execute_as(&api::health(), None).unwrap().contains("true"));

    // The old relay's own sign-in, registration and contact matching are gone.
    for (m, p) in [
        ("POST", "/api/users/match-contacts"),
        ("POST", "/api/users/register"),
        ("POST", "/api/auth/otp/start"),
        ("GET", "/api/account/me"),
    ] {
        let r = RelayRequest { method: m.into(), path: p.into(), body: (m == "POST").then(|| "{}".into()) };
        assert_eq!(http_code(c.execute_as(&r, Some(&anna))).0, 404, "{p}");
    }
}

#[test]
fn host_keys_bans_removal_and_recipients() {
    let (base, relay) = fake_relay();
    let host_key = links::new_host_token();
    // A guest organiser: no account, the room token comes with `create`.
    let org = guest(&base, "Olga");
    let created = org.create_room("board", &host_key, "Olga", false).unwrap();
    let org_token = created.room_token.clone().expect("a room token for a guest organiser");
    assert!(created.is_host && !created.waiting_room && org_token.is_host);
    // The same host key on another device (the call page) is the organiser again.
    let page = guest(&base, "Olga");
    page.set_host_key("board", Some(&host_key));
    let again = page.room_token("board").unwrap();
    assert!(again.is_host);
    // Someone else's key is just a guest.
    let fake = guest(&base, "Mallory");
    fake.set_host_key("board", Some("not-the-key"));
    assert!(!fake.room_token("board").unwrap().is_host);

    let bob = guest(&base, "Bob");
    let carl = signed_in(&base, BOB, "DN-2222222222", "Carl");
    let bob_id = bob.room_token("board").unwrap().principal;
    carl.poll("board", "room-board").unwrap();

    let m = org.members("board").unwrap();
    let me = again.principal.clone();
    assert!(me.starts_with("g:"), "{me}");
    assert!(m.is_host && m.host_id.as_deref() == Some(me.as_str()));
    assert!(m.members.iter().any(|x| x.id == bob_id && x.kind == "guest"));
    assert!(m.members.iter().any(|x| x.id == BOB && x.kind == "user" && x.name == "Carl"));
    let seen_by_bob = bob.members("board").unwrap();
    assert!(!seen_by_bob.is_host && seen_by_bob.bans.is_empty());

    // Only the host acts; nobody targets themselves.
    let refused = bob.room_host_action("board", RoomHostAction::Remove, BOB).unwrap_err();
    assert_eq!(refused, ComError::Http { status: 403, message: "host_only".into() });
    assert_eq!(
        org.ban_member("board", &me).unwrap_err(),
        ComError::Http { status: 400, message: "cannot_target_self".into() }
    );
    assert_eq!(
        org.ban_member("board", "").unwrap_err(),
        ComError::Http { status: 400, message: "unknown_target".into() }
    );

    // Ack only by recipients: Carl acks Olga's message meant for Bob and Carl — it stays until Bob has it too.
    let sent = org
        .send_message(
            "board",
            &OutgoingMessage {
                id: "hello".into(),
                sender: "ignored".into(),
                body: "Hi all".into(),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(sent, "hello");
    let dave = guest(&base, "Dave"); // joins after it was sent: not a recipient
    assert_eq!(dave.ack("board", &["hello".into()], DeliveryStatus::Read).unwrap(), 0);
    assert_eq!(carl.ack("board", &["hello".into()], DeliveryStatus::Read).unwrap(), 0);
    assert_eq!(fake.ack("board", &["hello".into()], DeliveryStatus::Delivered).unwrap(), 0);
    assert_eq!(org.ack("board", &["hello".into()], DeliveryStatus::Read).unwrap(), 0, "the author is no recipient");
    assert!(relay.lock().unwrap().messages["board"].iter().any(|m| m["id"] == "hello"));

    // Ban Bob: he is dropped as a recipient (the message is purged once the others had it) and refused afterwards.
    let banned = org.ban_member("board", &bob_id).unwrap();
    assert_eq!(
        (banned.member_id.as_str(), banned.waiting_room),
        (bob_id.as_str(), Some(true)),
        "banning a guest turns the waiting room on"
    );
    assert!(relay.lock().unwrap().messages["board"].is_empty(), "nobody else waits for it");
    assert_eq!(bob.poll("board", "room-board").unwrap_err(), ComError::Http { status: 403, message: "banned".into() });
    assert_eq!(bob.renew_room_token("board").unwrap_err(), ComError::Http { status: 403, message: "banned".into() });
    let m = org.members("board").unwrap();
    assert_eq!(m.bans.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), vec![bob_id.as_str()]);
    assert!(m.bans[0].at > 0 && m.bans[0].name == "Bob");
    org.unban_member("board", &bob_id).unwrap();
    assert!(org.members("board").unwrap().bans.is_empty());
    bob.poll("board", "room-board").unwrap();

    // Remove Carl: no longer a recipient; he may come back by the link but does not get what was sent meanwhile.
    assert_eq!(org.remove_member("board", BOB).unwrap().member_id, BOB);
    org.send_message(
        "board",
        &OutgoingMessage { id: "later".into(), body: "Without Carl".into(), ..Default::default() },
    )
    .unwrap();
    let carl_poll = carl.poll("board", "room-board").unwrap();
    assert!(carl_poll.messages.iter().all(|m| m.id != "later"));
    let bob_poll = bob.poll("board", "room-board").unwrap();
    assert!(bob_poll.messages.iter().any(|m| m.id == "later" && m.sender == "Olga"), "sender from the credential");
    assert!(org.poll("board", "room-board").unwrap().is_host);

    // Files: only the uploader and the message's recipients may download.
    org.upload_file("board", "f1", "a.txt", b"abc").unwrap();
    org.send_message(
        "board",
        &OutgoingMessage { id: "file1".into(), file_id: Some("f1".into()), ..Default::default() },
    )
    .unwrap();
    assert_eq!(bob.download_file("board", "f1").unwrap().data, b"abc");
    let late = guest(&base, "Late"); // joined after the file was sent
    late.poll("board", "room-board").unwrap();
    assert_eq!(late.download_file("board", "f1").unwrap_err(), ComError::Relay("not_found".into()));
    // Another member may not attach someone else's upload.
    let theft = bob
        .send_message("board", &OutgoingMessage { id: "x".into(), file_id: Some("f1".into()), ..Default::default() });
    assert_eq!(theft.unwrap_err(), ComError::Http { status: 400, message: "unknown_file".into() });

    // Room summary for members, room summaries for accounts only.
    assert_eq!(bob.room_summary("board").unwrap().message_count, 2);
    assert_eq!(carl.room_summaries(&["board".into(), "nowhere".into()]).unwrap().len(), 1);
    assert!(matches!(bob.room_summaries(&["board".into()]), Err(ComError::NotSignedIn)));

    // Call moderation: the host's peer kicks; others may not act on the host.
    org.execute(&post("/api/room/board/join", serde_json::json!({"peerId": "p-org"}))).unwrap();
    bob.execute(&post("/api/room/board/join", serde_json::json!({"peerId": "p-bob"}))).unwrap();
    assert_eq!(
        bob.kick_participant("board", "p-bob", "p-org").unwrap_err(),
        ComError::Http { status: 403, message: "host_only".into() }
    );
    assert_eq!(
        bob.kick_participant("board", "p-org", "p-bob").unwrap_err(),
        ComError::Http { status: 403, message: "host_only".into() },
        "not Bob's peer"
    );
    assert_eq!(org.room_summary("board").unwrap().active_call_peers, 2);
    org.moderate("board", "p-org", "p-bob", api::ModerationAction::ForceMute).unwrap();
    org.kick_participant("board", "p-org", "p-bob").unwrap();
    assert_eq!(org.room_summary("board").unwrap().active_call_peers, 1);
    // Remove by call peer id.
    bob.execute(&post("/api/room/board/join", serde_json::json!({"peerId": "p-bob2"}))).unwrap();
    org.execute(&api::room_host_action_by_peer("board", RoomHostAction::Remove, "p-bob2")).unwrap();
    assert!(!org.members("board").unwrap().members.iter().any(|m| m.id == bob_id));
}

#[test]
fn private_rooms_admit_only_their_accounts() {
    let (base, _relay) = fake_relay();
    let dm = links::direct_slug(ANNA, BOB);
    let anna = signed_in(&base, ANNA, "DN-1111111111", "Anna");
    let bob = signed_in(&base, BOB, "DN-2222222222", "Bob");
    let eve = signed_in(&base, "0b6f2c1e-3333-4a5b-8c9d-000000000003", "DN-3333333333", "Eve");
    anna.send_message(&dm, &OutgoingMessage { id: "d1".into(), body: "private".into(), ..Default::default() }).unwrap();
    assert_eq!(eve.poll(&dm, "x").unwrap_err(), ComError::Http { status: 403, message: "not_a_member".into() });
    assert_eq!(
        guest(&base, "G").room_token(&dm).unwrap_err(),
        ComError::Http { status: 403, message: "not_a_member".into() }
    );
    assert_eq!(bob.poll(&dm, "x").unwrap().messages[0].body, "private");
    // Nobody organises a private room.
    assert!(!anna.create_room(&dm, "k", "Anna", true).unwrap().is_host);
}

#[test]
fn saved_messages_stay_on_the_device() {
    let (base, relay) = fake_relay();
    let dir = tempfile::tempdir().unwrap();
    let mut store = device(dir.path(), &base, "Anna", ANNA);
    let saved = store.ensure_saved_messages_room("Saved Messages").unwrap();
    let m = store.add_message(&saved.slug, MessageDraft { body: "buy milk".into(), ..Default::default() }).unwrap();
    signed_in(&base, ANNA, "DN-1111111111", "Anna").send_stored(&mut store, &m.id).unwrap();
    assert_eq!(store.message(&m.id).unwrap().delivery_status, Some(DeliveryStatus::Sent));
    assert!(relay.lock().unwrap().requests.is_empty(), "nothing is sent for Saved Messages");
}

#[test]
fn files_over_the_limit_and_missing_files_are_clear_errors() {
    let (base, _relay) = fake_relay();
    let c = guest(&base, "A");
    let big = vec![0u8; 8 * 1024 * 1024 + 1];
    assert!(
        matches!(c.upload_file("r", "f", "big.bin", &big), Err(ComError::FileTooLarge { limit, .. }) if limit == 8 * 1024 * 1024)
    );
    match c.download_file("r", "nope") {
        Err(ComError::Relay(m)) => assert_eq!(m, "not_found"),
        other => panic!("{other:?}"),
    }
    // Unknown endpoint → HTTP error with status and the relay's code.
    assert_eq!(http_code(c.execute(&get("/api/room/r/nothing"))), (404, "not_found".into()));
    // An empty message is refused by the relay.
    let empty = OutgoingMessage { id: "e".into(), sender: "A".into(), ..Default::default() };
    assert_eq!(
        c.send_message("r", &empty).unwrap_err(),
        ComError::Http { status: 400, message: "empty_message".into() }
    );
}

#[test]
fn directory_lookup_presence_and_call_signalling() {
    let (base, relay) = fake_relay();
    let anna = signed_in(&base, ANNA, "DN-1111111111", "Anna");
    let bob = signed_in(&base, BOB, "DN-2222222222", "Bob");
    assert!(!anna.heartbeat().unwrap(), "unknown until the identity is synced");
    let me = anna.sync_identity("ignored when the token has a name").unwrap();
    assert_eq!((me.user_id.as_str(), me.dncc_id.as_str(), me.display_name.as_str()), (ANNA, "DN-1111111111", "Anna"));
    bob.sync_identity("Bob").unwrap();
    assert!(anna.heartbeat().unwrap());

    // People are found only by their exact Dannie ID.
    let found = anna.lookup("dn 2222222222").unwrap().unwrap();
    assert_eq!((found.user_id.as_str(), found.display_name.as_str(), found.online), (BOB, "Bob", true));
    assert_eq!(anna.lookup("DN-9999999999").unwrap(), None);
    assert!(matches!(anna.lookup("bob@example.com"), Err(ComError::InvalidInput(_))));
    let raw = anna.execute(&get("/api/users/lookup?q=Bob")).unwrap();
    assert_eq!(api::parse_lookup(&raw).unwrap(), None, "no name search on the relay either");

    let invite = anna.call_invite(BOB, "call-abc234", false, "Anna").unwrap();
    assert!(invite.target_online && !invite.target_busy);
    let p = anna.presence(&[BOB.into(), ANNA.into(), "u-ghost".into()]).unwrap();
    assert_eq!(
        p.iter().map(|x| (x.user_id.as_str(), x.online, x.in_call)).collect::<Vec<_>>(),
        vec![(ANNA, true, true), (BOB, true, false), ("u-ghost", false, false)]
    );

    // Bob's device sees the ring (it stays queued until answered), declines with a quick reply.
    let evs = bob.events(None).unwrap();
    assert_eq!(evs.len(), 1);
    let ring = &evs[0];
    assert_eq!(
        (
            ring.event_type,
            ring.from_name.as_str(),
            ring.from_user_id.as_str(),
            ring.audio_only,
            ring.room_slug.as_str()
        ),
        (CallEventType::Ring, "Anna", ANNA, false, "call-abc234")
    );
    assert_eq!(bob.events(None).unwrap().len(), 1, "rings stay until answered");
    // Only the callee answers, only the caller cancels.
    assert_eq!(
        anna.call_respond(&ring.id, CallResponse::Accept, None).unwrap_err(),
        ComError::Http { status: 403, message: "forbidden".into() }
    );
    assert_eq!(
        bob.call_respond(&ring.id, CallResponse::Cancel, None).unwrap_err(),
        ComError::Http { status: 403, message: "forbidden".into() }
    );
    bob.call_respond(&ring.id, CallResponse::Decline, Some("Later")).unwrap();
    assert!(bob.events(None).unwrap().is_empty());
    let back = anna.events(Some("call-abc234")).unwrap();
    assert_eq!(
        (back[0].event_type, back[0].quick_text.as_str(), back[0].id.as_str()),
        (CallEventType::Decline, "Later", invite.call_id.as_str())
    );
    assert_eq!(
        bob.call_respond(&ring.id, CallResponse::Accept, None).unwrap_err(),
        ComError::Http { status: 404, message: "unknown_call".into() }
    );

    anna.set_in_call(None).unwrap();
    assert!(!anna.presence(&[ANNA.into()]).unwrap()[0].in_call);
    assert!(matches!(guest(&base, "x").call_invite(BOB, "r", true, "x"), Err(ComError::NotSignedIn)));
    assert_eq!(
        anna.call_invite(BOB, "", true, "Anna").unwrap_err(),
        ComError::Http { status: 400, message: "bad_request".into() }
    );
    assert_eq!(
        anna.call_invite(ANNA, "r", true, "Anna").unwrap_err(),
        ComError::Http { status: 400, message: "bad_request".into() }
    );

    // Sign-out removes the directory entry; lookups are rate limited.
    assert!(bob.unlink_identity().unwrap());
    assert!(!bob.unlink_identity().unwrap());
    assert_eq!(anna.lookup("DN-2222222222").unwrap(), None);
    let mut limited = None;
    for _ in 0..25 {
        if let Err(e) = anna.lookup("DN-2222222222") {
            limited = Some(e);
            break;
        }
    }
    assert_eq!(limited, Some(ComError::Http { status: 429, message: "rate_limited".into() }));
    // No request carried a userId of the caller.
    assert!(!relay.lock().unwrap().bodies.iter().any(|b| b.contains("fromUserId") || b.contains("\"userId\"")));
}

#[test]
fn unreachable_relay_and_timeouts() {
    // A port nobody listens on.
    let port = { TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port() };
    let mut c =
        RelayClient::with_timeouts(&format!("http://127.0.0.1:{port}"), Duration::from_secs(2), Duration::from_secs(2));
    c.set_access_token(Some(access_token(ANNA, "DN-1111111111", "Anna")));
    assert!(matches!(c.heartbeat(), Err(ComError::Network(_))));
    // A server that never answers.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _held: Vec<_> = l.incoming().take(1).collect();
        std::thread::sleep(Duration::from_secs(5));
    });
    let mut slow = RelayClient::with_timeouts(
        &format!("http://127.0.0.1:{port}"),
        Duration::from_millis(400),
        Duration::from_millis(400),
    );
    slow.set_access_token(Some(access_token(ANNA, "DN-1111111111", "Anna")));
    assert!(matches!(slow.heartbeat(), Err(ComError::Timeout)));
}

#[test]
fn full_sign_in_refresh_and_sign_out() {
    let (endpoints, idp) = fake_idp();
    let dir = tempfile::tempdir().unwrap();
    let mut acc = Account::open(dir.path(), Box::new(MemoryTokenStore::default())).unwrap();
    let tc = TokenClient::new(endpoints.clone(), account::CLIENT_ID);

    let session = SignInSession::start_with(endpoints.clone(), account::CLIENT_ID, None).unwrap();
    assert!(session.authorize_url.contains("scope=openid%20profile"));
    let url = session.authorize_url.clone();
    let idp2 = idp.clone();
    let browser = std::thread::spawn(move || simulate_browser(&url, &idp2, false));
    let page = CallbackPage {
        lang: "ru".into(),
        heading: "Вход выполнен".into(),
        message: "Можно закрыть вкладку.".into(),
        ..Default::default()
    };
    let profile = tc.complete(&session, &mut acc, Duration::from_secs(10), &page).unwrap();
    let html = browser.join().unwrap();
    assert!(html.starts_with("HTTP/1.1 200") && html.contains("Можно закрыть вкладку."));
    assert_eq!(
        (profile.user_id.as_str(), profile.dncc_id.as_str(), profile.display_name.as_str()),
        ("0b6f-sub", "DN-4820017359", "Anna Berg")
    );
    assert!(acc.is_signed_in());
    let stored = std::fs::read_to_string(dir.path().join(account::PROFILE_FILE)).unwrap();
    assert!(!stored.contains("anna@example.com") && !stored.contains("+37061234567"), "{stored}");

    // The store and relay pick up the identity.
    let mut store = ComStore::open(dir.path()).unwrap();
    store.apply_profile(&profile.user_id, &profile.display_name).unwrap();
    assert_eq!((store.config.my_user_id.as_str(), store.config.display_name.as_str()), ("0b6f-sub", "Anna Berg"));

    // The access token expires in 2 s: refresh keeps the refresh token and the profile.
    assert!(acc.needs_refresh(com42_core::now_ms()));
    assert!(tc.refresh_if_needed(&mut acc).unwrap());
    assert_eq!(acc.access_token().as_deref(), Some(idp_access_token("AT-2").as_str()));
    assert_eq!(acc.tokens().unwrap().refresh_token, "RT-1");
    assert_eq!(acc.profile().display_name, "Anna Berg");
    assert!(!tc.refresh_if_needed(&mut acc).unwrap());
    assert_eq!(idp.lock().unwrap().refreshed, 1);

    // A bad refresh token surfaces the IdP's description.
    let bad =
        Tokens { access_token: "x".into(), refresh_token: "nope".into(), id_token: String::new(), expires_at_ms: 1 };
    assert!(matches!(tc.refresh(&bad), Err(ComError::Auth(m)) if m == "Token is not active"));

    // Sign out ends the IdP session with the refresh token and forgets everything locally.
    let refresh = acc.sign_out().unwrap().unwrap();
    tc.logout(&refresh).unwrap();
    assert_eq!(idp.lock().unwrap().logged_out, vec!["RT-1".to_string()]);
    assert!(!acc.is_signed_in() && acc.access_token().is_none());
}

#[test]
fn sign_in_rejects_forged_state_and_reused_codes() {
    let (endpoints, idp) = fake_idp();
    let dir = tempfile::tempdir().unwrap();
    let mut acc = Account::open(dir.path(), Box::new(MemoryTokenStore::default())).unwrap();
    let tc = TokenClient::new(endpoints.clone(), account::CLIENT_ID);

    let session = SignInSession::start_with(endpoints.clone(), account::CLIENT_ID, None).unwrap();
    let url = session.authorize_url.clone();
    let idp2 = idp.clone();
    let browser = std::thread::spawn(move || simulate_browser(&url, &idp2, true));
    assert!(matches!(
        tc.complete(&session, &mut acc, Duration::from_secs(10), &CallbackPage::default()),
        Err(ComError::StateMismatch)
    ));
    assert!(browser.join().unwrap().starts_with("HTTP/1.1 400"));
    assert!(!acc.is_signed_in());

    // A code exchanged with the wrong verifier fails PKCE; the code is then spent.
    let session =
        SignInSession::start_with(endpoints.clone(), account::CLIENT_ID, Some(account::KC_ACTION_ACCOUNT_CONTACTS))
            .unwrap();
    assert!(session.authorize_url.contains("scope=openid&kc_action=dncc-passport&state="));
    let url = session.authorize_url.clone();
    let idp2 = idp.clone();
    let browser = std::thread::spawn(move || simulate_browser(&url, &idp2, false));
    let code = session.wait_for_code(Duration::from_secs(10), &CallbackPage::default()).unwrap();
    browser.join().unwrap();
    assert!(
        matches!(tc.exchange_code(&code, &session.redirect_uri(), "wrong-verifier"), Err(ComError::Auth(m)) if m.contains("PKCE"))
    );
    assert!(
        matches!(tc.exchange_code(&code, &session.redirect_uri(), &session.pkce.verifier), Err(ComError::Auth(m)) if m == "Code not valid")
    );
}

/// Live TLS check against the public relay (a read-only `GET /api/health`, no credential, no user data). Not run by
/// default and not part of any check: `cargo test -p com42-core -- --ignored live_relay_tls`.
#[test]
#[ignore]
fn live_relay_tls() {
    let c = RelayClient::new(links::DEFAULT_BASE_URL);
    let text = c.execute(&api::health()).unwrap();
    assert!(text.contains("true"), "{text}");
}
