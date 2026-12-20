//! EML42 against the local fake IMAP and SMTP servers of eml42-core (TLS with a CA made by the test): connecting a
//! mailbox through the form, background sync, reading, replying and sending, flags, moves, drafts, attachments,
//! `.eml`/`.mbox` and the shared contacts.
use super::*;
use pane42::testing::{button, click, rows, shows, type_text};
use std::sync::{Arc, Mutex};

#[path = "../../../crates/eml42-core/tests/common/mod.rs"]
#[allow(unused_imports)]
mod common;
use common::*;

pub(crate) fn english() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if std::env::var_os("OFF42_LANGUAGE").is_none() {
            std::env::set_var("OFF42_LANGUAGE", "en");
        }
    });
}

fn msg(subject: &str, mid: &str, from: &str, extra: &str) -> Vec<u8> {
    format!(
        "From: {from}\r\nTo: me@example.com\r\nSubject: {subject}\r\nDate: Tue, 1 Jul 2003 10:52:37 +0200\r\n\
Message-ID: <{mid}>\r\n{extra}\r\nBody of {subject}.\r\nSee https://off42.cc/en/ for details.\r\n> quoted\r\n"
    )
    .into_bytes()
}

struct Servers {
    imap: Arc<Mutex<ImapState>>,
    smtp: Arc<Mutex<SmtpState>>,
    imap_port: u16,
    smtp_port: u16,
    ca: Vec<u8>,
}

fn servers() -> Servers {
    let ca = test_ca();
    let mut st = ImapState::default();
    st.boxes[0].add(&msg("Contract", "1@x", "Anna Petrova <anna@example.org>", ""), &["\\Seen"]);
    let attach = "MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nPlan attached.\r\n--b\r\nContent-Type: application/pdf; name=plan.pdf\r\nContent-Disposition: attachment; filename=plan.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQK\r\n--b--\r\n";
    let raw = format!(
        "From: Max <max@example.org>\r\nTo: me@example.com\r\nSubject: Plan\r\nDate: Wed, 2 Jul 2003 10:52:37 +0200\r\nMessage-ID: <2@x>\r\n{attach}"
    );
    st.boxes[0].add(raw.as_bytes(), &[]);
    st.boxes.push(FakeBox::new("Sent", &["\\Sent"]));
    st.boxes.push(FakeBox::new("Drafts", &["\\Drafts"]));
    st.boxes.push(FakeBox::new("Trash", &["\\Trash"]));
    st.boxes.push(FakeBox::new("Archive", &["\\Archive"]));
    let imap = Arc::new(Mutex::new(st));
    let smtp = Arc::new(Mutex::new(SmtpState::default()));
    let imap_port = start_imap(imap.clone(), Tls::Implicit(ca.server.clone()));
    let smtp_port = start_smtp(smtp.clone(), Tls::StartTls(ca.server.clone()));
    Servers { imap, smtp, imap_port, smtp_port, ca: ca.ca_der }
}

fn app(dir: &Path, s: &Servers) -> EmlApp {
    english();
    let net = NetOptions { timeout_secs: 10, extra_roots_der: vec![s.ca.clone()], use_native_roots: false };
    EmlApp::open(&dir.join("EML42"), &dir.join("Contacts"), net).unwrap()
}

/// Polls until the worker finishes (or fails the test after 15 s).
fn wait(app: &mut EmlApp) -> Vec<Effect> {
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut effects = Vec::new();
    loop {
        effects.extend(app.poll().1);
        let testing = app.account_form.as_ref().is_some_and(|f| f.testing);
        if !app.is_syncing() && !testing {
            return effects;
        }
        assert!(Instant::now() < deadline, "the worker never finished");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn connect(app: &mut EmlApp, s: &Servers, password: &str) -> Vec<Effect> {
    click(app, "add-account");
    type_text(app, "a:email", "me@example.com");
    assert_eq!(app.account_form.as_ref().unwrap().imap_host, "imap.example.com", "server guessed from the address");
    type_text(app, "a:name", "Me");
    type_text(app, "a:password", password);
    type_text(app, "a:imap-host", "localhost");
    type_text(app, "a:imap-port", &s.imap_port.to_string());
    type_text(app, "a:smtp-host", "localhost");
    type_text(app, "a:smtp-port", &s.smtp_port.to_string());
    app.event(Event::Segment { id: "a:smtp-tls".into(), index: 1 });
    click(app, "a:save");
    let mut effects = wait(app);
    effects.extend(wait(app));
    effects
}

fn message_id(app: &mut EmlApp, subject: &str) -> String {
    rows(&app.screen(), "messages").iter().find(|r| r.subtitle == subject).unwrap_or_else(|| panic!("no {subject}")).id.clone()
}

#[test]
fn connect_sync_read_reply_and_send() {
    let s = servers();
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), &s);
    assert!(shows(&app.screen(), "Connect your mail"));

    // A wrong password stays in the form with the server's answer.
    let effects = connect(&mut app, &s, "wrong");
    assert!(effects.is_empty(), "{effects:?}");
    assert!(!app.account_form.as_ref().unwrap().error.is_empty());
    assert!(app.store().accounts().is_empty());
    click(&mut app, "account:cancel");

    let effects = connect(&mut app, &s, &ImapState::default().pass);
    assert!(app.account_form.is_none(), "{effects:?}");
    assert!(effects.iter().any(|e| matches!(e, Effect::Notify { text, .. } if text == "2 new messages")), "{effects:?}");
    // No password in the account file.
    let accounts = std::fs::read_to_string(dir.path().join("EML42/accounts.json")).unwrap();
    assert!(!accounts.contains(&ImapState::default().pass));
    let account = app.store().accounts()[0].clone();
    assert_eq!(account.imap_security, Security::Tls);
    assert_eq!(account.smtp_security, Security::StartTls);

    // The list: newest first, unread bold, attachment mark.
    let list = rows(&app.screen(), "messages").into_iter().cloned().collect::<Vec<_>>();
    assert_eq!(list.iter().map(|r| r.subtitle.as_str()).collect::<Vec<_>>(), ["Plan", "Contract"]);
    assert!(list[0].bold && list[0].marks.contains(&"attach".to_string()));
    assert_eq!(list[1].title, "Anna Petrova");

    // Reading marks it read; the attachment opens and saves.
    let plan = list[0].id.clone();
    app.event(Event::Select { list: "messages".into(), id: plan.clone() });
    assert!(!rows(&app.screen(), "messages")[0].bold);
    assert!(shows(&app.screen(), "plan.pdf"));
    let saved = dir.path().join("plan-copy.pdf");
    assert!(matches!(&click(&mut app, "att-save:0")[..], [Effect::PickSave { .. }]));
    app.event(Event::Picked { request: "att-save:0".into(), paths: vec![saved.clone()] });
    assert_eq!(std::fs::read(&saved).unwrap(), b"%PDF-1.4\n");

    // Reply to Anna: subject, recipient, quote.
    let contract = message_id(&mut app, "Contract");
    app.event(Event::Select { list: "messages".into(), id: contract });
    click(&mut app, "reply");
    let c = app.compose.clone().unwrap();
    assert_eq!(c.subject, "Re: Contract");
    assert!(c.to.contains("anna@example.org"));
    assert!(c.body.contains("> Body of Contract."));
    assert_eq!(c.in_reply_to.as_deref(), Some("<1@x>"));
    type_text(&mut app, "c:body", &format!("Agreed.\n{}", c.body));
    let effects = click(&mut app, "send");
    assert!(matches!(&effects[..], [Effect::Toast { error: false, .. }]), "{effects:?}");
    let effects = wait(&mut app);
    assert!(effects.iter().any(|e| matches!(e, Effect::Toast { text, .. } if text == "1 message sent")), "{effects:?}");
    let smtp = s.smtp.lock().unwrap();
    assert_eq!(smtp.delivered.len(), 1);
    assert!(smtp.delivered[0].tls, "STARTTLS was used");
    assert_eq!(smtp.delivered[0].rcpts, ["anna@example.org"]);
    let text = String::from_utf8_lossy(&smtp.delivered[0].data);
    assert!(text.contains("In-Reply-To: <1@x>") && text.contains("Agreed."));
    drop(smtp);
    // A copy in Sent on the server.
    assert!(s.imap.lock().unwrap().boxes.iter().any(|b| b.name == "Sent" && !b.msgs.is_empty()));
}

#[test]
fn flags_moves_drafts_and_changes_during_sync() {
    let s = servers();
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), &s);
    connect(&mut app, &s, &ImapState::default().pass);
    let plan = message_id(&mut app, "Plan");
    app.event(Event::Select { list: "messages".into(), id: plan });
    click(&mut app, "flag");
    app.event(Event::Select { list: "places".into(), id: "place:important".into() });
    assert_eq!(rows(&app.screen(), "messages").len(), 1);
    assert_eq!(app.screen().top.title, "Important");

    // A change made while a sync runs survives the reload.
    let account = app.store().accounts()[0].id.clone();
    let inbox = app.store().mailboxes(&account).unwrap().into_iter().find(|b| b.role == MailboxRole::Inbox).unwrap();
    app.event(Event::Select { list: format!("boxes:{account}"), id: format!("box:{account}\n{}", inbox.path) });
    let contract = message_id(&mut app, "Contract");
    app.event(Event::Select { list: "messages".into(), id: contract.clone() });
    click(&mut app, "get-mail");
    assert!(app.is_syncing());
    click(&mut app, "mark-unread");
    wait(&mut app);
    let contract_id = contract.split_once('\n').unwrap().1;
    assert!(!app.store().summary(&account, contract_id).unwrap().flags.seen, "replayed after the reload");
    click(&mut app, "get-mail");
    wait(&mut app);
    let st = s.imap.lock().unwrap();
    let on_server = st.boxes[0].msgs.iter().find(|m| m.uid == 1).unwrap();
    assert!(!on_server.flags.iter().any(|f| f == "\\Seen"), "pushed to the server: {:?}", on_server.flags);
    drop(st);

    // Archive moves it; Delete moves to Trash.
    click(&mut app, "archive");
    assert!(rows(&app.screen(), "messages").iter().all(|r| r.subtitle != "Contract"));
    click(&mut app, "get-mail");
    wait(&mut app);
    assert!(s.imap.lock().unwrap().boxes.iter().any(|b| b.name == "Archive" && !b.msgs.is_empty()));

    // A draft with an attachment, reopened from Drafts.
    click(&mut app, "compose");
    type_text(&mut app, "c:to", "max@example.org");
    type_text(&mut app, "c:subject", "Draft one");
    let file = dir.path().join("notes.txt");
    std::fs::write(&file, "hello").unwrap();
    app.event(Event::Picked { request: "attach".into(), paths: vec![file] });
    assert!(button(&app.screen(), "unattach:0").is_some());
    assert_eq!(click(&mut app, "save-draft"), vec![Effect::toast("Moved to Drafts")]);
    let drafts = app.store().mailbox_for_role(&account, MailboxRole::Drafts).unwrap().unwrap();
    app.event(Event::Select { list: format!("boxes:{account}"), id: format!("box:{account}\n{}", drafts.path) });
    let d = message_id(&mut app, "Draft one");
    app.event(Event::Select { list: "messages".into(), id: d });
    let c = app.compose.clone().expect("a draft opens in the editor");
    assert_eq!((c.subject.as_str(), c.attachments.len()), ("Draft one", 1));
    assert!(app.close_request().is_some(), "closing asks while a message is being written");
}

#[test]
fn files_contacts_and_validation_without_network() {
    english();
    let dir = tempfile::tempdir().unwrap();
    let net = NetOptions { timeout_secs: 1, extra_roots_der: vec![], use_native_roots: false };
    let mut app = EmlApp::open(&dir.path().join("EML42"), &dir.path().join("Contacts"), net).unwrap();
    // An account that is never reached: everything here is local.
    let mut store = MailStore::open(&dir.path().join("EML42")).unwrap();
    let a = store.add_account(Account::for_email("me@example.com", "Me")).unwrap();
    store.ensure_mailbox(&a.id, MailboxRole::Inbox).unwrap();
    drop(store);
    let mut app2 = EmlApp::open(&dir.path().join("EML42"), &dir.path().join("Contacts"), NetOptions::default()).unwrap();
    std::mem::swap(&mut app, &mut app2);

    // .eml and .mbox in, .mbox out.
    let eml = dir.path().join("one.eml");
    std::fs::write(&eml, msg("Imported", "9@x", "Olga <olga@example.org>", "")).unwrap();
    let effects = app.event(Event::Dropped(vec![eml]));
    assert_eq!(effects, vec![Effect::toast("Imported 1 message")]);
    assert!(shows(&app.screen(), "Imported"));
    app.event(Event::Picked { request: "export-mbox".into(), paths: vec![dir.path().join("box")] });
    let mbox = std::fs::read(dir.path().join("box.mbox")).unwrap();
    assert!(mbox.starts_with(b"From "));
    // The body: link span and quote.
    let body = app.screen().detail.blocks.iter().find_map(|b| match b { Block::Rich { paragraphs, .. } => Some(paragraphs.clone()), _ => None }).unwrap();
    assert!(body.iter().any(|p| p.spans.iter().any(|s| s.link.as_deref() == Some("https://off42.cc/en/"))));
    assert!(body.iter().any(|p| p.kind == ParagraphKind::Quote));

    // Add the sender to contacts; the To field then suggests her.
    click(&mut app, "add-sender");
    assert_eq!(app.screen().dialog.unwrap().id, contacts42_ui::EDITOR);
    click(&mut app, contacts42_ui::EDITOR_SAVE);
    assert!(app.screen().dialog.is_none());
    click(&mut app, "compose");
    type_text(&mut app, "c:to", "olg");
    click(&mut app, "sugg:0");
    assert_eq!(app.compose.as_ref().unwrap().to, "Olga <olga@example.org>, ");
    // Validation.
    type_text(&mut app, "c:to", "olga");
    click(&mut app, "send");
    assert!(shows(&app.screen(), "Not an email address: olga"));
    click(&mut app, "compose:cancel");

    // Contacts view; "Write" opens a message here.
    click(&mut app, "place:contacts");
    let row = rows(&app.screen(), "contacts")[0].id.clone();
    app.event(Event::Select { list: "contacts".into(), id: row });
    let effects = click(&mut app, &format!("{}0", contacts42_ui::MAILTO_PREFIX));
    assert!(effects.is_empty(), "{effects:?}");
    assert_eq!(app.compose.as_ref().unwrap().to, "olga@example.org");
}
