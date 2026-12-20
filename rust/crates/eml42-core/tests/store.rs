//! The on-disk store without a network: accounts and secrets, messages and flags, moves and deletion, drafts and
//! outbox, search and threads, mbox/eml interchange, the Mac mailstore.json import, persistence across reopen.

use eml42_core::*;

fn raw(subject: &str, mid: &str, refs: &str, from: &str, date: &str, body: &str) -> Vec<u8> {
    format!("From: {from}\r\nTo: me@example.com\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{mid}>\r\n{refs}\r\n{body}\r\n").into_bytes()
}

fn setup() -> (tempfile::TempDir, MailStore, String) {
    let dir = tempfile::tempdir().unwrap();
    let mut store = MailStore::open(dir.path()).unwrap();
    let a = store.add_account(Account::for_email("Me@Example.com", "Me")).unwrap();
    (dir, store, a.id)
}

#[test]
fn accounts_and_secrets() {
    let (dir, mut store, id) = setup();
    assert_eq!(id, "acc-me@example.com");
    let a = store.account(&id).unwrap();
    assert_eq!((a.imap_host.as_str(), a.imap_port), ("imap.example.com", 993));
    assert!(store.add_account(Account::for_email("me@example.com", "")).is_err(), "duplicate id");
    assert!(store.add_account(Account::default()).is_err(), "no email");
    let g = store.add_account(Account::for_email("x@gmail.com", "")).unwrap();
    assert_eq!(store.accounts().len(), 2);
    assert!(matches!(store.credentials(&id), Err(MailError::Auth(_))));
    store.set_secret(&id, "s3cret").unwrap();
    assert_eq!(store.credentials(&id).unwrap().secret, "s3cret");
    // The password is not in accounts.json, and its file is private.
    let json = std::fs::read_to_string(dir.path().join("accounts.json")).unwrap();
    assert!(!json.contains("s3cret"));
    assert!(json.contains("\"imapHost\""), "Mac field names");
    let secret_files: Vec<_> = std::fs::read_dir(dir.path().join("secrets")).unwrap().collect();
    assert_eq!(secret_files.len(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let p = secret_files[0].as_ref().unwrap().path();
        assert_eq!(std::fs::metadata(p).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let mut changed = store.account(&g.id).unwrap();
    changed.display_name = "Work".into();
    store.update_account(changed).unwrap();
    drop(store);
    let mut store = MailStore::open(dir.path()).unwrap();
    assert_eq!(store.account(&g.id).unwrap().display_name, "Work");
    assert_eq!(store.secret(&id).unwrap().as_deref(), Some("s3cret"));
    store.remove_account(&id).unwrap();
    assert_eq!(store.secret(&id).unwrap(), None);
    assert!(store.account(&id).is_err());
    assert!(store.messages(&id, "INBOX").is_err());

    // A host keychain replaces the file secrets.
    let dir2 = tempfile::tempdir().unwrap();
    let mut mem = MailStore::open_with_secrets(dir2.path(), Box::new(MemorySecretStore::default())).unwrap();
    let a = mem.add_account(Account::for_email("a@b.c", "")).unwrap();
    mem.set_secret(&a.id, "t").unwrap();
    assert!(!dir2.path().join("secrets").exists());
}

#[test]
fn messages_flags_move_delete_persist() {
    let (dir, mut store, id) = setup();
    let a = store
        .add_message(
            &id,
            "INBOX",
            &raw("Hello", "1@x", "", "Max <max@example.org>", "Tue, 1 Jul 2003 10:52:37 +0200", "Hi"),
            Flags::default(),
        )
        .unwrap();
    let b = store
        .add_message(
            &id,
            "INBOX",
            &raw("Later", "2@x", "", "Ann <ann@example.org>", "Wed, 2 Jul 2003 10:52:37 +0200", "Yo"),
            Flags::default(),
        )
        .unwrap();
    let list = store.messages(&id, "INBOX").unwrap();
    assert_eq!(list.iter().map(|m| m.subject.as_str()).collect::<Vec<_>>(), ["Later", "Hello"], "newest first");
    let inbox = store.mailboxes(&id).unwrap().into_iter().find(|m| m.path == "INBOX").unwrap();
    assert_eq!((inbox.total, inbox.unread), (2, 2));
    // Local messages added to a server mailbox are queued for upload.
    assert_eq!(store.pending_ops(&id).unwrap().len(), 2);

    store.set_seen(&id, &a.id, true).unwrap();
    store.set_flagged(&id, &b.id, true).unwrap();
    assert_eq!(store.flagged_messages(&id).unwrap().len(), 1);
    let full = store.message(&id, &a.id).unwrap();
    assert_eq!(full.text_body, "Hi\r\n");
    assert!(full.flags.seen);
    assert_eq!(
        store.raw_message(&id, &a.id).unwrap(),
        raw("Hello", "1@x", "", "Max <max@example.org>", "Tue, 1 Jul 2003 10:52:37 +0200", "Hi")
    );

    // Delete → Trash (created locally when the server has none) → delete again removes for good.
    store.delete_message(&id, &a.id).unwrap();
    let trash = store.mailbox_for_role(&id, MailboxRole::Trash).unwrap().unwrap();
    assert!(trash.local_only);
    assert_eq!(store.messages(&id, &trash.path).unwrap().len(), 1);
    store.delete_message(&id, &a.id).unwrap();
    assert!(store.message(&id, &a.id).is_err());
    assert!(matches!(store.summary(&id, "nope"), Err(MailError::NotFound(_))));

    let archive = store.create_local_mailbox(&id, "Projects/2026").unwrap();
    assert_eq!(archive.name, "2026");
    store.move_message(&id, &b.id, "Projects/2026").unwrap();
    assert_eq!(store.messages(&id, "Projects/2026").unwrap().len(), 1);
    assert!(store.move_message(&id, &b.id, "Missing").is_err());
    // The upload of the moved message was dropped with the move to a local folder.
    assert!(store.pending_ops(&id).unwrap().is_empty());

    drop(store);
    let store = MailStore::open(dir.path()).unwrap();
    let moved = store.messages(&id, "Projects/2026").unwrap();
    assert_eq!(moved.len(), 1);
    assert!(moved[0].flags.flagged);
    assert!(store.messages(&id, "INBOX").unwrap().is_empty());
}

#[test]
fn drafts_and_outbox() {
    let (_dir, mut store, id) = setup();
    let mut d = Draft {
        to: vec![Address::new("Ann", "ann@example.org")],
        bcc: vec![Address::new("", "secret@example.org")],
        subject: "Черновик".into(),
        text_body: "draft text".into(),
        ..Default::default()
    };
    let s1 = store.save_draft(&id, &d, None, &BuildOptions::now()).unwrap();
    assert!(s1.flags.draft && s1.flags.seen);
    assert_eq!(s1.mailbox, "@drafts");
    let loaded = store.load_draft(&id, &s1.id).unwrap();
    assert_eq!(loaded.bcc, d.bcc, "drafts keep Bcc");
    assert_eq!(loaded.from.email, "Me@Example.com");
    d.text_body = "second version".into();
    let s2 = store.save_draft(&id, &d, Some(&s1.id), &BuildOptions::now()).unwrap();
    let drafts = store.messages(&id, "@drafts").unwrap();
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].id, s2.id);
    assert!(store.load_draft(&id, &s2.id).unwrap().text_body.starts_with("second version"));

    assert!(
        store.queue_outbox(&id, &Draft { subject: "x".into(), ..Default::default() }, &BuildOptions::now()).is_err(),
        "no recipients"
    );
    let q = store.queue_outbox(&id, &d, &BuildOptions::at(1_700_000_000, 60)).unwrap();
    let out = store.outbox(&id).unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].id, q.id);
    let m = store.message(&id, &q.id).unwrap();
    assert_eq!(m.date, 1_700_000_000);
    assert_eq!(m.bcc, d.bcc, "the outbox keeps Bcc until sending");
    assert!(m.message_id.ends_with("@Example.com>") || m.message_id.ends_with("@example.com>"));
    // Deleting from the outbox removes it for good.
    store.delete_message(&id, &q.id).unwrap();
    assert!(store.outbox(&id).unwrap().is_empty());
}

#[test]
fn search_and_threads() {
    let (_dir, mut store, id) = setup();
    let d = "Tue, 1 Jul 2003 10:52:37 +0200";
    let a = store
        .add_message(
            &id,
            "INBOX",
            &raw("Budget", "a@x", "", "Max <max@example.org>", d, "numbers inside"),
            Flags::default(),
        )
        .unwrap();
    let b = store
        .add_message(
            &id,
            "INBOX",
            &raw(
                "Re: Budget",
                "b@x",
                "In-Reply-To: <a@x>\r\nReferences: <a@x>\r\n",
                "Ann <ann@example.org>",
                "Wed, 2 Jul 2003 10:52:37 +0200",
                "agreed",
            ),
            Flags { seen: true, ..Default::default() },
        )
        .unwrap();
    store
        .add_message(&id, "INBOX", &raw("Lunch", "c@x", "", "Bob <bob@example.org>", d, "pizza?"), Flags::default())
        .unwrap();
    let ids = |q: &str| store.search(&id, q, None).unwrap().into_iter().map(|s| s.id).collect::<Vec<_>>();
    assert_eq!(ids("numbers"), vec![a.id.clone()], "body search loads the body");
    assert_eq!(ids("from:ann"), vec![b.id.clone()]);
    assert_eq!(ids("budget is:unread"), vec![a.id.clone()]);
    assert_eq!(ids("budget").len(), 2);
    assert_eq!(ids("-budget").len(), 1);
    assert!(
        store.search(&id, "budget", Some("Trash")).is_err()
            || store.search(&id, "budget", Some("Trash")).unwrap().is_empty()
    );
    let threads = store.threads(&id, None).unwrap();
    assert_eq!(threads.len(), 2);
    let budget = threads.iter().find(|t| t.subject == "Budget").unwrap();
    assert_eq!(budget.message_ids, vec![a.id.clone(), b.id.clone()]);
    assert_eq!(budget.unread, 1);
}

#[test]
fn mbox_and_eml_interchange() {
    let (_dir, mut store, id) = setup();
    let box_data = join_mbox(&[
        MboxEntry::from_raw(raw("One", "1@x", "", "a@x.org", "Tue, 1 Jul 2003 10:52:37 +0200", "From the start")),
        MboxEntry::from_raw(raw("Two", "2@x", "", "b@x.org", "Wed, 2 Jul 2003 10:52:37 +0200", ">From quoted")),
    ]);
    let archive = store.create_local_mailbox(&id, "Imported").unwrap();
    let ids = store.import_mbox(&id, &archive.path, &box_data).unwrap();
    assert_eq!(ids.len(), 2);
    let msgs = store.messages(&id, "Imported").unwrap();
    assert!(msgs.iter().all(|m| m.flags.seen), "imported mail is read, as on the Mac");
    let one = store.message(&id, &ids[0]).unwrap();
    assert_eq!(one.text_body.trim_end(), "From the start");
    let two = store.message(&id, &ids[1]).unwrap();
    assert_eq!(two.text_body.trim_end(), ">From quoted");
    // Export and re-split give the same messages.
    let exported = store.export_mbox(&id, "Imported").unwrap();
    let again = split_mbox(&exported);
    assert_eq!(again.len(), 2);
    assert_eq!(Message::parse(&again[0]).subject, "One");
    assert_eq!(Message::parse(&again[1]).text_body.trim_end(), ">From quoted");
    // .eml in and out byte for byte.
    let eml = raw("Single", "s@x", "", "c@x.org", "Tue, 1 Jul 2003 10:52:37 +0200", "single");
    let s = store.import_eml(&id, "Imported", &eml).unwrap();
    assert_eq!(store.raw_message(&id, &s.id).unwrap(), eml);
}

#[test]
fn imports_mac_mailstore_json() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = MailStore::open(dir.path()).unwrap();
    let json = r#"{
      "accounts": [{"id": "mac-1", "displayName": "Work", "email": "me@example.com", "provider": "Gmail",
                    "imapHost": "imap.gmail.com", "imapPort": 993, "smtpHost": "smtp.gmail.com", "smtpPort": 465,
                    "username": "me@example.com"}],
      "messages": [
        {"id": "m1", "accountId": "mac-1", "mailbox": "inbox", "uid": 4, "messageId": "<m1@x>", "from": "Max <max@example.org>",
         "to": "me@example.com", "cc": "", "subject": "Привет", "dateISO": "Tue, 1 Jul 2003 10:52:37 +0200",
         "textBody": "Hello", "htmlBody": null, "attachments": [{"filename": "a.txt", "mimeType": "text/plain", "sizeBytes": 2, "dataBase64": "aGk="}],
         "isRead": false, "isStarred": true},
        {"id": "m2", "accountId": "mac-1", "mailbox": "sent", "messageId": "<m2@x>", "from": "me@example.com",
         "to": "max@example.org", "cc": "", "subject": "Re: Привет", "dateISO": "Wed, 2 Jul 2003 10:52:37 +0200",
         "textBody": "Hi back", "attachments": [], "isRead": true, "isStarred": false}
      ]}"#;
    assert_eq!(store.import_mac_mailstore(json.as_bytes()).unwrap(), 2);
    let a = store.account("mac-1").unwrap();
    assert_eq!((a.smtp_port, a.smtp_security.resolve(a.smtp_port)), (465, Security::Tls));
    let inbox = store.messages("mac-1", "INBOX").unwrap();
    assert_eq!(inbox.len(), 1);
    assert!(inbox[0].flags.flagged && !inbox[0].flags.seen);
    assert_eq!(inbox[0].message_id, "<m1@x>");
    assert_eq!(inbox[0].date, 1_057_049_557);
    let m = store.message("mac-1", &inbox[0].id).unwrap();
    assert_eq!(m.attachments[0].data, b"hi");
    let sent = store.mailbox_for_role("mac-1", MailboxRole::Sent).unwrap().unwrap();
    assert_eq!(store.messages("mac-1", &sent.path).unwrap()[0].subject, "Re: Привет");
    assert!(store.pending_ops("mac-1").unwrap().is_empty(), "imported mail is not uploaded");
    assert_eq!(store.threads("mac-1", None).unwrap().len(), 1);
}

#[test]
fn atomic_files_leave_no_temporaries() {
    let (dir, mut store, id) = setup();
    for i in 0..5 {
        store
            .add_message(
                &id,
                "INBOX",
                &raw(&format!("m{i}"), &format!("{i}@x"), "", "a@b.c", "Tue, 1 Jul 2003 10:52:37 +0200", "x"),
                Flags::default(),
            )
            .unwrap();
    }
    fn walk(p: &std::path::Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(p).unwrap() {
            let e = e.unwrap();
            if e.path().is_dir() {
                walk(&e.path(), out);
            } else {
                out.push(e.file_name().to_string_lossy().into_owned());
            }
        }
    }
    let mut files = Vec::new();
    walk(dir.path(), &mut files);
    assert!(!files.iter().any(|f| f.ends_with(".tmp")), "{files:?}");
    assert_eq!(files.iter().filter(|f| f.ends_with(".eml")).count(), 5);
    // A corrupt index is an error, not silent data loss.
    let idx =
        std::fs::read_dir(dir.path().join("accounts")).unwrap().next().unwrap().unwrap().path().join("index.json");
    std::fs::write(&idx, b"{broken").unwrap();
    assert!(matches!(MailStore::open(dir.path()), Err(MailError::Parse(_))));
}
