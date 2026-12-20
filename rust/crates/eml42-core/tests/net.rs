//! IMAP and SMTP against local fake servers: plain TCP, STARTTLS and implicit TLS (test CA), sign-in methods,
//! list/fetch/flags/move/append/idle, sending, and the full store sync.
#![cfg(feature = "net")]

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use eml42_core::net::*;
use eml42_core::*;

const SENT_RU: &str = "&BB4EQgQ,BEAEMAQyBDsENQQ9BD0ESwQ1-"; // "Отправленные"

fn msg(subject: &str, mid: &str, extra: &str) -> Vec<u8> {
    format!(
        "From: Max <max@example.org>\r\nTo: me@example.com\r\nSubject: {subject}\r\nDate: Tue, 1 Jul 2003 10:52:37 +0200\r\n\
Message-ID: <{mid}>\r\n{extra}\r\nBody of {subject}.\r\n.leading dot\r\n"
    )
    .into_bytes()
}

fn plain_net() -> NetOptions {
    NetOptions { timeout_secs: 10, extra_roots_der: Vec::new(), use_native_roots: false }
}

fn tls_net(ca: &TestCa) -> NetOptions {
    NetOptions { timeout_secs: 10, extra_roots_der: vec![ca.ca_der.clone()], use_native_roots: false }
}

fn imap_state() -> Arc<Mutex<ImapState>> {
    let mut st = ImapState::default();
    st.boxes[0].add(&msg("First", "1@x", ""), &["\\Seen"]);
    st.boxes[0].add(&msg("Second", "2@x", "In-Reply-To: <1@x>\r\nReferences: <1@x>\r\n"), &[]);
    st.boxes.push(FakeBox::new(SENT_RU, &["\\HasNoChildren", "\\Sent"]));
    st.boxes.push(FakeBox::new("Drafts", &["\\Drafts"]));
    st.boxes.push(FakeBox::new("Trash", &["\\Trash"]));
    st.boxes.push(FakeBox::new("[Gmail]", &["\\Noselect", "\\HasChildren"]));
    st.boxes.push(FakeBox::new("[Gmail]/All Mail", &["\\All"]));
    Arc::new(Mutex::new(st))
}

fn password() -> String {
    ImapState::default().pass
}

#[test]
fn imap_plain_login_list_fetch_flags_append_move() {
    let st = imap_state();
    let port = start_imap(st.clone(), Tls::None);
    let mut c = ImapClient::connect("127.0.0.1", port, Security::Plain, &plain_net()).unwrap();
    assert!(!c.is_tls());
    assert!(c.has_capability("IDLE"));
    // Wrong password → Auth error with the server's text.
    match c.login("me@example.com", "wrong") {
        Err(MailError::Auth(m)) => assert!(m.contains("Invalid credentials"), "{m}"),
        other => panic!("{other:?}"),
    }
    // A non-ASCII, quoted password travels as a literal.
    c.login("me@example.com", &password()).unwrap();
    let folders = c.list().unwrap();
    let sent = folders.iter().find(|f| f.role == MailboxRole::Sent).unwrap();
    assert_eq!(sent.name, "Отправленные");
    assert_eq!(sent.raw_name, SENT_RU);
    assert!(!folders.iter().find(|f| f.name == "[Gmail]").unwrap().selectable);
    assert_eq!(folders.iter().find(|f| f.name == "INBOX").unwrap().role, MailboxRole::Inbox);

    let info = c.select("INBOX").unwrap();
    assert_eq!((info.exists, info.uid_validity, info.uid_next, info.read_only), (2, 7, 3, false));
    assert_eq!(c.uid_search("ALL").unwrap(), vec![1, 2]);
    let fetched = c.uid_fetch("1:*", "(UID FLAGS RFC822.SIZE BODY.PEEK[])").unwrap();
    assert_eq!(fetched.len(), 2);
    let m = Message::parse(fetched[1].body.as_ref().unwrap());
    assert_eq!(m.subject, "Second");
    assert!(m.text_body.contains("\r\n.leading dot"));
    assert_eq!(fetched[0].flags, vec!["\\Seen"]);

    c.uid_store("2", StoreMode::Add, &["\\Flagged".into(), "\\Seen".into()]).unwrap();
    c.uid_store("1", StoreMode::Remove, &["\\Seen".into()]).unwrap();
    let flags = c.uid_fetch("1:2", "(UID FLAGS)").unwrap();
    assert!(flags[0].flags.is_empty());
    assert_eq!(Flags::from_imap(&flags[1].flags), Flags { seen: true, flagged: true, ..Default::default() });

    // APPEND to a folder with a non-ASCII name, UID from APPENDUID.
    let uid = c.append("Отправленные", &["\\Seen".into()], &msg("Sent one", "s@x", "")).unwrap();
    assert_eq!(uid, Some(1));
    assert_eq!(st.lock().unwrap().mailbox(SENT_RU).msgs.len(), 1);

    c.uid_move("1", "Trash").unwrap();
    assert_eq!(st.lock().unwrap().mailbox("INBOX").msgs.len(), 1);
    assert_eq!(st.lock().unwrap().mailbox("Trash").msgs.len(), 1);
    assert!(matches!(c.select("Nope"), Err(MailError::Protocol(_))));
    c.noop().unwrap();
    c.logout().unwrap();
}

#[test]
fn imap_move_without_move_extension_copies_and_expunges() {
    let st = imap_state();
    st.lock().unwrap().has_move = false;
    let port = start_imap(st.clone(), Tls::None);
    let mut c = ImapClient::connect("127.0.0.1", port, Security::Plain, &plain_net()).unwrap();
    c.login("me@example.com", &password()).unwrap();
    c.select("INBOX").unwrap();
    c.uid_move("2", "Trash").unwrap();
    let s = st.lock().unwrap();
    assert!(s.log.iter().any(|l| l.starts_with("UID COPY")));
    assert!(s.log.iter().any(|l| l.starts_with("UID EXPUNGE")));
    assert!(!s.log.iter().any(|l| l.starts_with("UID MOVE")));
    assert_eq!(s.boxes[0].msgs.iter().map(|m| m.uid).collect::<Vec<_>>(), vec![1]);
    assert_eq!(s.boxes.iter().find(|b| b.name == "Trash").unwrap().msgs.len(), 1);
}

#[test]
fn imap_starttls_with_authenticate_plain() {
    let ca = test_ca();
    let st = imap_state();
    let port = start_imap(st.clone(), Tls::StartTls(ca.server.clone()));
    let mut c = ImapClient::connect("localhost", port, Security::StartTls, &tls_net(&ca)).unwrap();
    assert!(c.is_tls());
    assert!(!c.has_capability("STARTTLS"), "capabilities are re-read after the upgrade");
    c.authenticate_plain("me@example.com", &password()).unwrap();
    assert!(c.examine("INBOX").unwrap().read_only);
    let log = st.lock().unwrap().log.clone();
    assert_eq!(log[0], "CAPABILITY");
    assert_eq!(log[1], "STARTTLS");
}

#[test]
fn imap_implicit_tls_with_xoauth2() {
    let ca = test_ca();
    let st = imap_state();
    let port = start_imap(st.clone(), Tls::Implicit(ca.server.clone()));
    let mut c = ImapClient::connect("localhost", port, Security::Tls, &tls_net(&ca)).unwrap();
    assert!(c.is_tls());
    match c.authenticate(&Credentials::oauth2("me@example.com", "expired")) {
        Err(MailError::Auth(m)) => assert!(m.contains("invalid token"), "{m}"),
        other => panic!("{other:?}"),
    }
    c.authenticate(&Credentials::oauth2("me@example.com", "ya29.token")).unwrap();
    assert!(c.has_capability("UIDPLUS"));
    c.select("INBOX").unwrap();
    assert_eq!(c.uid_search("ALL").unwrap(), vec![1, 2]);
}

#[test]
fn tls_is_verified() {
    let ca = test_ca();
    let st = imap_state();
    let port = start_imap(st.clone(), Tls::Implicit(ca.server.clone()));
    // Without the test CA the self-made certificate is refused.
    match ImapClient::connect("localhost", port, Security::Tls, &plain_net()) {
        Err(MailError::Tls(m)) => assert!(m.to_lowercase().contains("certificate"), "{m}"),
        other => panic!("{:?}", other.err()),
    }
    // A certificate for another name is refused too.
    match ImapClient::connect("127.0.0.1", port, Security::Tls, &tls_net(&ca)) {
        Err(MailError::Tls(_)) => {}
        other => panic!("{:?}", other.err()),
    }
}

#[test]
fn starttls_is_never_skipped() {
    let st = imap_state();
    let port = start_imap(st, Tls::None);
    match ImapClient::connect("127.0.0.1", port, Security::StartTls, &plain_net()) {
        Err(MailError::Unsupported(m)) => assert!(m.contains("STARTTLS")),
        other => panic!("{:?}", other.err()),
    }
    let smtp = Arc::new(Mutex::new(SmtpState::default()));
    let port = start_smtp(smtp, Tls::None);
    assert!(matches!(
        SmtpClient::connect("127.0.0.1", port, Security::StartTls, &plain_net()),
        Err(MailError::Unsupported(_))
    ));
}

#[test]
fn imap_idle_reports_new_mail() {
    let st = imap_state();
    st.lock().unwrap().idle_push = true;
    let port = start_imap(st.clone(), Tls::None);
    let mut c = ImapClient::connect("127.0.0.1", port, Security::Plain, &plain_net()).unwrap();
    c.login("me@example.com", &password()).unwrap();
    c.select("INBOX").unwrap();
    assert!(c.idle(Duration::from_secs(5)).unwrap());
    st.lock().unwrap().idle_push = false;
    let t = std::time::Instant::now();
    assert!(!c.idle(Duration::from_millis(300)).unwrap());
    assert!(t.elapsed() < Duration::from_secs(5));
    // The session is still usable after IDLE.
    assert_eq!(c.uid_search("ALL").unwrap().len(), 2);
}

#[test]
fn connection_timeout_and_refusal() {
    // A server that accepts and never speaks.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _keep: Vec<_> = l.incoming().take(1).collect();
        std::thread::sleep(Duration::from_secs(5));
    });
    let opts = NetOptions { timeout_secs: 1, ..plain_net() };
    assert!(matches!(ImapClient::connect("127.0.0.1", port, Security::Plain, &opts), Err(MailError::Timeout(_))));
    // Nothing listens on a closed port.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    assert!(matches!(SmtpClient::connect("127.0.0.1", closed, Security::Plain, &opts), Err(MailError::Network(_))));
}

fn draft() -> Draft {
    Draft {
        from: Address::new("Me", "me@example.com"),
        to: vec![Address::new("Ann", "ann@example.org")],
        cc: vec![Address::new("", "cc@example.org")],
        bcc: vec![Address::new("Secret", "bcc@example.org")],
        subject: "Привет".into(),
        text_body: "Line\n.starts with a dot\n..two dots".into(),
        ..Default::default()
    }
}

#[test]
fn smtp_plain_send_dot_stuffing_and_bcc() {
    let st = Arc::new(Mutex::new(SmtpState::default()));
    let port = start_smtp(st.clone(), Tls::None);
    let mut c = SmtpClient::connect("127.0.0.1", port, Security::Plain, &plain_net()).unwrap();
    assert!(c.has_extension("SIZE"));
    assert_eq!(c.auth_mechanisms(), vec!["PLAIN", "LOGIN"]);
    assert!(matches!(c.authenticate(&Credentials::password("me@example.com", "nope")), Err(MailError::Auth(_))));
    c.authenticate(&Credentials::password("me@example.com", password())).unwrap();
    let built = build_message(&draft(), &BuildOptions::now()).unwrap();
    c.send(&built.envelope_from, &built.recipients, &built.raw).unwrap();
    // A rejected recipient names the address, and the session goes on.
    match c.send("me@example.com", &["reject@example.org".into()], &built.raw) {
        Err(MailError::Protocol(m)) => assert!(m.contains("reject@example.org"), "{m}"),
        other => panic!("{other:?}"),
    }
    c.quit().unwrap();
    let s = st.lock().unwrap();
    assert_eq!(s.delivered.len(), 1);
    let d = &s.delivered[0];
    assert_eq!(d.from, "me@example.com");
    assert_eq!(d.rcpts, vec!["ann@example.org", "cc@example.org", "bcc@example.org"]);
    assert_eq!(d.data, built.raw, "dot-stuffing round trip");
    let m = Message::parse(&d.data);
    assert!(m.bcc.is_empty());
    // A single-part body ends with the line break that closes it.
    assert_eq!(m.text_body.replace("\r\n", "\n"), draft().text_body + "\n");
    assert!(s.log.iter().any(|l| l.starts_with("MAIL FROM:<me@example.com> SIZE=")));
    assert!(s.log.iter().any(|l| l == "RSET"));
}

#[test]
fn smtp_starttls_auth_login() {
    let ca = test_ca();
    let st = Arc::new(Mutex::new(SmtpState { mechs: "LOGIN".into(), ..Default::default() }));
    let port = start_smtp(st.clone(), Tls::StartTls(ca.server.clone()));
    let mut c = SmtpClient::connect("localhost", port, Security::StartTls, &tls_net(&ca)).unwrap();
    assert!(c.is_tls());
    c.authenticate(&Credentials::password("me@example.com", password())).unwrap();
    let built = build_message(&draft(), &BuildOptions::now()).unwrap();
    c.send(&built.envelope_from, &built.recipients, &built.raw).unwrap();
    c.quit().unwrap();
    let s = st.lock().unwrap();
    assert!(s.delivered[0].tls);
    assert_eq!(s.log.iter().filter(|l| l.starts_with("EHLO")).count(), 2, "EHLO again after STARTTLS");
}

#[test]
fn smtp_implicit_tls() {
    let ca = test_ca();
    let st = Arc::new(Mutex::new(SmtpState::default()));
    let port = start_smtp(st.clone(), Tls::Implicit(ca.server.clone()));
    let mut c = SmtpClient::connect("localhost", port, Security::Tls, &tls_net(&ca)).unwrap();
    c.authenticate(&Credentials::password("me@example.com", password())).unwrap();
    c.send("me@example.com", &["ann@example.org".into()], b"Subject: x\r\n\r\nhi\r\n").unwrap();
    assert!(st.lock().unwrap().delivered[0].tls);
}

fn store_account(dir: &std::path::Path, imap_port: u16, smtp_port: u16) -> (MailStore, String) {
    let mut store = MailStore::open(dir).unwrap();
    let mut a = Account::for_email("me@example.com", "Me");
    a.imap_host = "127.0.0.1".into();
    a.imap_port = imap_port;
    a.imap_security = Security::Plain;
    a.smtp_host = "127.0.0.1".into();
    a.smtp_port = smtp_port;
    a.smtp_security = Security::Plain;
    let a = store.add_account(a).unwrap();
    store.set_secret(&a.id, &password()).unwrap();
    (store, a.id)
}

#[test]
fn sync_account_end_to_end() {
    let st = imap_state();
    let port = start_imap(st.clone(), Tls::None);
    let smtp = Arc::new(Mutex::new(SmtpState::default()));
    let smtp_port = start_smtp(smtp.clone(), Tls::None);
    let dir = tempfile::tempdir().unwrap();
    let (mut store, id) = store_account(dir.path(), port, smtp_port);
    let creds = store.credentials(&id).unwrap();
    let opts = SyncOptions { net: plain_net(), ..Default::default() };

    // First sync: folders and both INBOX messages.
    let r = sync_account(&mut store, &id, &creds, &opts).unwrap();
    assert_eq!(r.new_messages, 2, "{r:?}");
    assert!(r.errors.is_empty(), "{r:?}");
    let boxes = store.mailboxes(&id).unwrap();
    assert!(boxes.iter().any(|m| m.path == "Отправленные" && m.role == MailboxRole::Sent));
    assert!(boxes.iter().any(|m| m.path == "@outbox" && m.local_only));
    let inbox = store.messages(&id, "INBOX").unwrap();
    assert_eq!(inbox.len(), 2);
    assert_eq!(store.threads(&id, Some("INBOX")).unwrap().len(), 1, "Second answers First");
    let second = inbox.iter().find(|m| m.subject == "Second").unwrap().clone();
    assert!(!second.flags.seen);
    // "All Mail" is not synced.
    assert!(!st.lock().unwrap().log.iter().any(|l| l.contains("All Mail")));

    // Nothing new: nothing fetched again.
    let r = sync_account(&mut store, &id, &creds, &opts).unwrap();
    assert_eq!((r.new_messages, r.removed, r.flags_updated), (0, 0, 0));

    // Offline changes are pushed: read flag, deletion to Trash.
    store.set_seen(&id, &second.id, true).unwrap();
    let first = inbox.iter().find(|m| m.subject == "First").unwrap().clone();
    store.delete_message(&id, &first.id).unwrap();
    assert_eq!(store.messages(&id, "Trash").unwrap().len(), 1);
    assert_eq!(store.pending_ops(&id).unwrap().len(), 2);
    let r = sync_account(&mut store, &id, &creds, &opts).unwrap();
    assert_eq!(r.pushed, 2, "{r:?}");
    assert!(store.pending_ops(&id).unwrap().is_empty());
    {
        let s = st.lock().unwrap();
        let inbox = &s.boxes[0];
        assert_eq!(inbox.msgs.len(), 1);
        assert!(inbox.msgs[0].flags.contains(&"\\Seen".to_string()));
        assert_eq!(s.boxes.iter().find(|b| b.name == "Trash").unwrap().msgs.len(), 1);
    }
    // The moved message came back from the server's Trash (one copy, with a UID).
    let trash = store.messages(&id, "Trash").unwrap();
    assert_eq!(trash.len(), 1);
    assert!(trash[0].uid.is_some());

    // Changes on the server: a new message, a flag change elsewhere, a deletion elsewhere.
    {
        let mut s = st.lock().unwrap();
        s.boxes[0].add(&msg("Third", "3@x", ""), &["\\Flagged"]);
        s.boxes[0].msgs[0].flags.push("\\Answered".into());
        s.mailbox("Trash").msgs.clear();
    }
    let r = sync_account(&mut store, &id, &creds, &opts).unwrap();
    assert_eq!((r.new_messages, r.flags_updated, r.removed), (1, 1, 1), "{r:?}");
    assert!(store.messages(&id, "INBOX").unwrap().iter().any(|m| m.subject == "Third" && m.flags.flagged));
    assert!(store.summary(&id, &second.id).unwrap().flags.answered);

    // UIDVALIDITY change: everything in the mailbox is fetched again.
    {
        let mut s = st.lock().unwrap();
        let b = &mut s.boxes[0];
        b.uid_validity = 99;
        for (i, m) in b.msgs.iter_mut().enumerate() {
            m.uid = 100 + i as u32;
        }
        b.uid_next = 200;
    }
    let r = sync_account(&mut store, &id, &creds, &opts).unwrap();
    assert_eq!((r.new_messages, r.removed), (2, 2), "{r:?}");
    assert_eq!(store.messages(&id, "INBOX").unwrap().len(), 2);
    assert_eq!(store.mailboxes(&id).unwrap().iter().find(|m| m.path == "INBOX").unwrap().uid_validity, 99);

    // A draft goes to the server's Drafts.
    let d = draft();
    let saved = store.save_draft(&id, &d, None, &BuildOptions::now()).unwrap();
    assert_eq!(saved.mailbox, "Drafts");
    sync_account(&mut store, &id, &creds, &opts).unwrap();
    {
        let s = st.lock().unwrap();
        let drafts = s.boxes.iter().find(|b| b.name == "Drafts").unwrap();
        assert_eq!(drafts.msgs.len(), 1);
        assert!(drafts.msgs[0].flags.contains(&"\\Draft".to_string()));
        assert_eq!(Message::parse(&drafts.msgs[0].raw).bcc, d.bcc, "drafts keep Bcc");
    }
    let drafts = store.messages(&id, "Drafts").unwrap();
    assert_eq!(drafts.len(), 1);
    assert!(drafts[0].uid.is_some());

    // Send a reply through the outbox: SMTP delivery without Bcc, a Sent copy uploaded on the next sync, and the
    // original marked answered.
    let third = store.messages(&id, "INBOX").unwrap().into_iter().find(|m| m.subject == "Third").unwrap();
    let original = store.message(&id, &third.id).unwrap();
    let account = store.account(&id).unwrap();
    let mut reply = make_reply(
        &original,
        ReplyKind::Reply,
        &ReplyContext { from: account.address(), self_addresses: account.own_addresses(), ..Default::default() },
    );
    reply.bcc = vec![Address::new("", "hidden@example.org")];
    let report = send_draft(&mut store, &id, &reply, &BuildOptions::now(), &creds, &plain_net()).unwrap();
    assert_eq!(report.sent.len(), 1, "{report:?}");
    assert!(report.failed.is_empty());
    assert!(store.outbox(&id).unwrap().is_empty());
    {
        let s = smtp.lock().unwrap();
        assert_eq!(s.delivered.len(), 1);
        assert_eq!(s.delivered[0].rcpts, vec!["max@example.org", "hidden@example.org"]);
        let sent = Message::parse(&s.delivered[0].data);
        assert_eq!(sent.subject, "Re: Third");
        assert_eq!(sent.in_reply_to.as_deref(), Some("<3@x>"));
        assert!(sent.bcc.is_empty());
        assert!(!String::from_utf8_lossy(&s.delivered[0].data).contains("hidden@example.org"));
    }
    assert!(store.summary(&id, &third.id).unwrap().flags.answered);
    let r = sync_account(&mut store, &id, &creds, &opts).unwrap();
    assert!(r.errors.is_empty(), "{r:?}");
    {
        let s = st.lock().unwrap();
        let sent = s.boxes.iter().find(|b| b.name == SENT_RU).unwrap();
        assert_eq!(sent.msgs.len(), 1);
        assert_eq!(Message::parse(&sent.msgs[0].raw).subject, "Re: Third");
        assert!(s.boxes[0].msgs.iter().any(|m| m.flags.contains(&"\\Answered".to_string())));
    }
    assert_eq!(store.messages(&id, "Отправленные").unwrap().len(), 1);

    // Everything survives a reopen.
    drop(store);
    let store = MailStore::open(dir.path()).unwrap();
    assert_eq!(store.messages(&id, "INBOX").unwrap().len(), 2);
    assert_eq!(store.credentials(&id).unwrap().secret, password());
}

#[test]
fn outbox_keeps_failed_messages() {
    let smtp = Arc::new(Mutex::new(SmtpState::default()));
    let smtp_port = start_smtp(smtp.clone(), Tls::None);
    let dir = tempfile::tempdir().unwrap();
    let (mut store, id) = store_account(dir.path(), 1, smtp_port);
    let mut bad = draft();
    bad.to = vec![Address::new("", "reject@example.org")];
    bad.cc.clear();
    bad.bcc.clear();
    store.queue_outbox(&id, &bad, &BuildOptions::now()).unwrap();
    store.queue_outbox(&id, &draft(), &BuildOptions::now()).unwrap();
    let creds = store.credentials(&id).unwrap();
    let r = send_outbox(&mut store, &id, &creds, &plain_net()).unwrap();
    assert_eq!(r.sent.len(), 1);
    assert_eq!(r.failed.len(), 1);
    assert!(r.failed[0].error.contains("reject@example.org"));
    assert_eq!(store.outbox(&id).unwrap().len(), 1);
    // No server Sent mailbox known: the copy stays local.
    assert_eq!(store.messages(&id, "@sent").unwrap().len(), 1);
    // Wrong password: an Auth error, nothing lost.
    let wrong = Credentials::password("me@example.com", "nope");
    assert!(matches!(send_outbox(&mut store, &id, &wrong, &plain_net()), Err(MailError::Auth(_))));
    assert_eq!(store.outbox(&id).unwrap().len(), 1);
}
