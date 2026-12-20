//! The mail engine on a temporary folder: accounts and passwords, import, reading, flags, search, threads, drafts,
//! replies, the outbox and error mapping. Network sync and sending are covered by eml42-core's fake servers.
use super::*;
use crate::CommError;

const NOW: i64 = 1_766_000_000;

fn eml(subject: &str, from: &str, message_id: &str, in_reply_to: Option<&str>, body: &str) -> Vec<u8> {
    let reply = in_reply_to.map(|r| format!("In-Reply-To: {r}\r\nReferences: {r}\r\n")).unwrap_or_default();
    format!(
        "From: {from}\r\nTo: Me <me@example.org>\r\nSubject: {subject}\r\nDate: Mon, 15 Dec 2025 10:00:00 +0000\r\n\
         Message-ID: {message_id}\r\n{reply}MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n\
         --b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n--b\r\nContent-Type: text/plain; name=\"notes.txt\"\r\n\
         Content-Disposition: attachment; filename=\"notes.txt\"\r\nContent-Transfer-Encoding: base64\r\n\r\naGVsbG8=\r\n--b--\r\n"
    )
    .into_bytes()
}

fn engine() -> (tempfile::TempDir, Arc<MailEngine>, MailAccount) {
    let dir = tempfile::tempdir().unwrap();
    let engine = MailEngine::open(dir.path().to_string_lossy().into_owned()).unwrap();
    let account = engine.add_account_for_email("me@example.org".into(), "Me".into()).unwrap();
    (dir, engine, account)
}

#[test]
fn accounts_passwords_and_providers() {
    let (dir, engine, account) = engine();
    assert_eq!(account.imap_host, "imap.example.org");
    assert_eq!(account.imap_security, MailSecurity::Tls);
    assert!(!engine.has_password(account.id.clone()).unwrap());
    engine.set_password(account.id.clone(), "app-password".into()).unwrap();
    assert!(engine.has_password(account.id.clone()).unwrap());
    assert!(matches!(engine.set_password("nobody".into(), "x".into()), Err(CommError::NotFound { .. })));
    assert!(matches!(
        engine.add_account_for_email("not an address".into(), "".into()),
        Err(CommError::InvalidInput { .. })
    ));
    assert!(matches!(engine.add_account(account.clone()), Err(CommError::InvalidInput { .. })));

    let mut changed = account.clone();
    changed.signature = "-- \nMe".into();
    engine.update_account(changed).unwrap();
    // A new engine on the same folder reads what was stored, the password included.
    drop(engine);
    let engine = MailEngine::open(dir.path().to_string_lossy().into_owned()).unwrap();
    assert_eq!(engine.accounts().len(), 1);
    assert_eq!(engine.account(account.id.clone()).unwrap().signature, "-- \nMe");
    assert!(engine.has_password(account.id.clone()).unwrap());
    let roles: Vec<MailboxRole> = engine.mailboxes(account.id.clone()).unwrap().iter().map(|m| m.role).collect();
    assert!(roles.contains(&MailboxRole::Inbox) && roles.contains(&MailboxRole::Outbox));
    engine.remove_account(account.id.clone()).unwrap();
    assert!(engine.accounts().is_empty());

    let gmail = mail_detect_provider("someone@gmail.com".into());
    assert!(gmail.known && gmail.saves_sent_copy);
    assert_eq!(gmail.imap_host, "imap.gmail.com");
}

#[test]
fn import_read_flag_search_thread_and_export() {
    let (_dir, engine, account) = engine();
    let id = account.id.clone();
    let first = engine
        .import_eml(id.clone(), "INBOX".into(), eml("Plan", "Ann <ann@example.com>", "<a@x>", None, "Lunch on Friday?"))
        .unwrap();
    let mbox = mail_join_mbox(vec![
        eml("Re: Plan", "Bob <bob@example.com>", "<b@x>", Some("<a@x>"), "Friday works"),
        eml("Invoice", "Shop <shop@example.com>", "<c@x>", None, "Total 42"),
    ]);
    assert_eq!(mail_split_mbox(mbox.clone()).len(), 2);
    assert_eq!(engine.import_mbox(id.clone(), "INBOX".into(), mbox).unwrap().len(), 2);

    let list = engine.messages(id.clone(), "INBOX".into()).unwrap();
    assert_eq!(list.len(), 3);
    // Imports are marked read, as on the Mac.
    assert!(list.iter().all(|m| m.flags.seen && m.attachment_names == ["notes.txt"]));
    for m in &list {
        engine.set_seen(id.clone(), m.id.clone(), false).unwrap();
    }
    let inbox = engine.mailboxes(id.clone()).unwrap().into_iter().find(|m| m.role == MailboxRole::Inbox).unwrap();
    assert_eq!((inbox.total, inbox.unread), (3, 3));
    // INBOX is a server mailbox: the imports and flag changes wait for the next sync.
    assert!(engine.pending_changes(id.clone()).unwrap() >= 3);

    let message = engine.message(id.clone(), first.id.clone()).unwrap();
    assert_eq!(message.subject, "Plan");
    assert_eq!(message.from[0].email, "ann@example.com");
    assert!(message.display_text.contains("Lunch on Friday?"));
    assert_eq!(message.attachments.len(), 1);
    assert_eq!(message.attachments[0].filename, "notes.txt");
    assert_eq!(engine.attachment(id.clone(), first.id.clone(), 0).unwrap(), b"hello");
    assert!(matches!(engine.attachment(id.clone(), first.id.clone(), 5), Err(CommError::NotFound { .. })));
    assert!(matches!(engine.message(id.clone(), "missing".into()), Err(CommError::NotFound { .. })));
    let raw = engine.raw_message(id.clone(), first.id.clone()).unwrap();
    assert_eq!(mail_parse(raw.clone()).subject, "Plan");
    assert_eq!(mail_attachment(raw, 0).unwrap(), b"hello");

    engine.set_seen(id.clone(), first.id.clone(), true).unwrap();
    engine.set_flagged(id.clone(), first.id.clone(), true).unwrap();
    assert!(engine.summary(id.clone(), first.id.clone()).unwrap().flags.seen);
    assert_eq!(engine.flagged_messages(id.clone()).unwrap().len(), 1);

    let found = engine.search(id.clone(), "from:shop total".into(), None).unwrap();
    assert_eq!(found.iter().map(|m| m.subject.as_str()).collect::<Vec<_>>(), ["Invoice"]);
    assert_eq!(engine.search(id.clone(), "is:unread".into(), Some("INBOX".into())).unwrap().len(), 2);

    let threads = engine.threads(id.clone(), Some("INBOX".into())).unwrap();
    let plan = threads.iter().find(|t| t.subject == "Plan").unwrap();
    assert_eq!(plan.message_ids.len(), 2);
    assert_eq!(mail_threads(list.clone()).len(), 2);

    let archive = engine.create_local_mailbox(id.clone(), "@archive".into()).unwrap();
    let moved = engine.move_message(id.clone(), first.id.clone(), archive.path.clone()).unwrap();
    assert_eq!(engine.messages(id.clone(), archive.path.clone()).unwrap()[0].id, moved);
    assert_eq!(mail_split_mbox(engine.export_mbox(id.clone(), "INBOX".into()).unwrap()).len(), 2);

    let invoice = found[0].id.clone();
    engine.delete_message(id.clone(), invoice.clone()).unwrap();
    let trash = engine.ensure_mailbox(id.clone(), MailboxRole::Trash).unwrap();
    let trashed = engine.messages(id.clone(), trash.path.clone()).unwrap();
    assert_eq!(trashed.len(), 1);
    engine.delete_message(id.clone(), trashed[0].id.clone()).unwrap();
    assert!(engine.messages(id.clone(), trash.path).unwrap().is_empty());
}

#[test]
fn drafts_replies_outbox_and_building() {
    let (_dir, engine, account) = engine();
    let id = account.id.clone();
    let original = engine
        .import_eml(id.clone(), "INBOX".into(), eml("Plan", "Ann <ann@example.com>", "<a@x>", None, "Lunch?"))
        .unwrap();

    let reply = engine
        .reply_draft(id.clone(), original.id.clone(), MailReplyKind::Reply, MailReplyTexts::default())
        .unwrap();
    assert_eq!(reply.subject, "Re: Plan");
    assert_eq!(reply.to[0].email, "ann@example.com");
    assert_eq!(reply.in_reply_to.as_deref(), Some("<a@x>"));
    assert!(reply.text_body.contains("> Lunch?"));
    let forward = engine
        .reply_draft(
            id.clone(),
            original.id.clone(),
            MailReplyKind::Forward,
            MailReplyTexts { forward_header: "Переслано от {from}".into(), ..Default::default() },
        )
        .unwrap();
    assert!(forward.subject.starts_with("Fwd:"));
    assert!(forward.text_body.contains("Переслано от"));
    assert_eq!(forward.attachments[0].data, b"hello");

    let mut draft = reply.clone();
    draft.bcc = vec![MailAddress { name: String::new(), email: "boss@example.com".into() }];
    let saved = engine.save_draft(id.clone(), draft.clone(), None, NOW, 120, ).unwrap();
    assert!(saved.flags.draft);
    let loaded = engine.load_draft(id.clone(), saved.id.clone()).unwrap();
    assert_eq!(loaded.bcc[0].email, "boss@example.com");
    assert_eq!(loaded.from.email, "me@example.org");
    let resaved = engine.save_draft(id.clone(), loaded, Some(saved.id.clone()), NOW, 120).unwrap();
    let drafts = engine.ensure_mailbox(id.clone(), MailboxRole::Drafts).unwrap();
    assert_eq!(engine.messages(id.clone(), drafts.path).unwrap().iter().map(|m| m.id.clone()).collect::<Vec<_>>(), [resaved.id]);

    let queued = engine.queue_outbox(id.clone(), draft.clone(), NOW, 0).unwrap();
    assert_eq!(engine.outbox(id.clone()).unwrap()[0].id, queued.id);

    let built = mail_build(draft.clone(), NOW, 180).unwrap();
    let text = String::from_utf8_lossy(&built.raw);
    assert!(text.contains("Subject: Re: Plan") && text.contains("+0300"));
    assert!(!text.contains("boss@example.com"), "Bcc stays out of the headers");
    assert!(built.recipients.contains(&"boss@example.com".to_string()));
    let mut no_sender = draft;
    no_sender.from = MailAddress::default();
    assert!(matches!(mail_build(no_sender, NOW, 0), Err(CommError::InvalidInput { .. })));

    let replied = mail_reply(
        built.raw,
        MailReplyKind::ReplyAll,
        MailAddress { name: "Ann".into(), email: "ann@example.com".into() },
        vec!["ann@example.com".into()],
        MailReplyTexts::default(),
    );
    assert!(replied.to.iter().all(|a| a.email != "ann@example.com"));
    let parsed = mail_parse_addresses("Ann <ann@example.com>, bob@example.com".into());
    assert_eq!(parsed.len(), 2);
    assert!(mail_format_addresses(parsed).contains("bob@example.com"));
    assert_eq!(mail_html_to_text("<p>Hi <b>there</b></p>".into()).trim(), "Hi there");
}

#[cfg(not(target_os = "ios"))]
#[test]
fn network_calls_report_errors_as_exceptions() {
    let (_dir, engine, account) = engine();
    // No password stored: the engine refuses before connecting.
    let err = engine.sync_account(account.id.clone(), 0, vec![]).unwrap_err();
    assert!(matches!(err, CommError::Auth { .. } | CommError::InvalidInput { .. } | CommError::NotFound { .. }), "{err:?}");
    let mut local = account;
    local.imap_host = "127.0.0.1".into();
    local.imap_port = 1;
    local.imap_security = MailSecurity::Plain;
    let err = engine.test_account(local, "x".into()).unwrap_err();
    assert!(matches!(err, CommError::Network { .. } | CommError::Timeout { .. }), "{err:?}");
}

/// The app's own secret store (Android Keystore): passwords go there and never into `secrets/`.
#[test]
fn passwords_in_the_apps_secret_store() {
    #[derive(Default)]
    struct Kept(Mutex<std::collections::HashMap<String, String>>);
    impl MailSecrets for Kept {
        fn get(&self, account_id: String) -> CommResult<Option<String>> {
            Ok(self.0.lock().unwrap().get(&account_id).cloned())
        }
        fn set(&self, account_id: String, secret: String) -> CommResult<()> {
            self.0.lock().unwrap().insert(account_id, secret);
            Ok(())
        }
        fn delete(&self, account_id: String) -> CommResult<()> {
            self.0.lock().unwrap().remove(&account_id);
            Ok(())
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let kept = Arc::new(Kept::default());
    let engine = MailEngine::open_with_secrets(dir.path().to_string_lossy().into_owned(), kept.clone()).unwrap();
    let account = engine.add_account_for_email("me@example.org".into(), "Me".into()).unwrap();
    engine.set_password(account.id.clone(), "app-password".into()).unwrap();
    assert!(engine.has_password(account.id.clone()).unwrap());
    assert_eq!(kept.0.lock().unwrap().get(&account.id).map(String::as_str), Some("app-password"));
    assert!(!dir.path().join("secrets").exists());
    engine.remove_account(account.id.clone()).unwrap();
    assert!(kept.0.lock().unwrap().is_empty());
}
