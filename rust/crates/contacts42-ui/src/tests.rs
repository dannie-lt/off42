use super::*;
use pane42::testing::{blocks, texts};

fn pane() -> (tempfile::TempDir, ContactsPane) {
    let dir = tempfile::tempdir().unwrap();
    let pane = ContactsPane::open(dir.path()).unwrap();
    (dir, pane)
}

fn screen_of(p: &ContactsPane) -> pane42::Screen {
    pane42::Screen {
        list: pane42::Column::new(300, vec![p.list_block("contacts")]),
        detail: pane42::Column::new(0, p.detail_blocks()),
        dialog: p.dialog(),
        ..Default::default()
    }
}

fn type_in(p: &mut ContactsPane, id: &str, value: &str) {
    assert!(p.handles(&Event::Text { id: id.into(), value: value.into() }));
    p.event(Event::Text { id: id.into(), value: value.into() });
}

fn add(p: &mut ContactsPane, name: &str, emails: &str, phones: &str) {
    p.event(Event::Click(NEW.into()));
    assert!(p.dialog().is_some(), "New Contact opens the editor");
    type_in(p, F_NAME, name);
    type_in(p, F_EMAILS, emails);
    type_in(p, F_PHONES, phones);
    let effects = p.event(Event::Click(EDITOR_SAVE.into()));
    assert!(effects.is_empty(), "{effects:?}");
    assert!(p.dialog().is_none(), "saving closes the editor");
}

#[test]
fn create_edit_search_and_delete() {
    let (dir, mut p) = pane();
    add(&mut p, "Irina Sokolova", "irina@example.org", "+370 612 34567");
    add(&mut p, "Alex Kim", "alex@example.org\nalex@work.example", "");
    assert_eq!(p.book().len(), 2);
    let s = screen_of(&p);
    assert!(texts(&s).iter().any(|t| t == "Alex Kim"));
    assert_eq!(p.selected().unwrap().name, "Alex Kim", "the new contact is selected");
    assert_eq!(p.selected().unwrap().all_emails().len(), 2);

    // Saved on disk for EML42, COM42 and CAL42.
    let reopened = ContactsPane::open(dir.path()).unwrap();
    assert_eq!(reopened.book().len(), 2);

    // Edit keeps the id.
    let id = p.selected().unwrap().id.clone();
    p.event(Event::Click(EDIT.into()));
    type_in(&mut p, F_COMPANY, "Dannie LT");
    p.event(Event::Click(EDITOR_SAVE.into()));
    assert_eq!(p.book().get(&id).unwrap().company, "Dannie LT");

    // Search narrows the list.
    type_in(&mut p, SEARCH_ID, "irina");
    assert_eq!(p.visible().len(), 1);
    p.event(Event::Submit(SEARCH_ID.into()));
    assert_eq!(p.selected().unwrap().name, "Irina Sokolova");

    // Mail and phone actions open the system handlers.
    let mail = p.event(Event::Click(format!("{MAILTO_PREFIX}0")));
    assert_eq!(mail, vec![Effect::OpenUrl("mailto:irina@example.org".into())]);
    let call = p.event(Event::Click(format!("{TEL_PREFIX}0")));
    assert_eq!(call, vec![Effect::OpenUrl("tel:+37061234567".into())]);

    // Delete asks first.
    let effects = p.event(Event::Click(DELETE.into()));
    let Some(Effect::Confirm { request, danger: true, .. }) = effects.first().cloned() else { panic!("{effects:?}") };
    p.event(Event::Confirmed { request: request.clone(), ok: false });
    assert_eq!(p.book().len(), 2, "cancel keeps it");
    p.event(Event::Confirmed { request, ok: true });
    assert_eq!(p.book().len(), 1);
    assert!(p.book().find_by_email("irina@example.org").is_none());
}

#[test]
fn validation_errors_stay_in_the_dialog() {
    let (_dir, mut p) = pane();
    p.event(Event::Click(NEW.into()));
    p.event(Event::Click(EDITOR_SAVE.into()));
    assert!(p.dialog().is_some(), "an empty contact is refused");
    type_in(&mut p, F_EMAILS, "not an address");
    p.event(Event::Click(EDITOR_SAVE.into()));
    let d = p.dialog().unwrap();
    assert!(blocks(&pane42::Screen { dialog: Some(d), ..Default::default() })
        .iter()
        .any(|b| matches!(b, Block::Text { style: TextStyle::Error, .. })));
    type_in(&mut p, F_EMAILS, "ok@example.org");
    type_in(&mut p, F_BIRTHDAY, "31/02");
    p.event(Event::Click(EDITOR_SAVE.into()));
    assert!(p.dialog().is_some(), "a bad birthday is refused");
    type_in(&mut p, F_BIRTHDAY, "1990-05-17");
    p.event(Event::Click(EDITOR_SAVE.into()));
    assert!(p.dialog().is_none());
    assert_eq!(p.selected().unwrap().birthday, "1990-05-17");
    // The same address cannot belong to two contacts.
    add_err(&mut p);
}

fn add_err(p: &mut ContactsPane) {
    p.event(Event::Click(NEW.into()));
    type_in(p, F_NAME, "Twin");
    type_in(p, F_EMAILS, "OK@example.org");
    p.event(Event::Click(EDITOR_SAVE.into()));
    assert!(p.dialog().is_some());
    p.event(Event::Click(EDITOR_CANCEL.into()));
    assert!(p.dialog().is_none());
    assert_eq!(p.book().len(), 1);
}

#[test]
fn import_export_round_trip_and_duplicates() {
    let (dir, mut p) = pane();
    let vcf = dir.path().join("in.vcf");
    std::fs::write(
        &vcf,
        "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Ольга Титова\r\nEMAIL:olga@example.org\r\nTEL:+37060000001\r\nEND:VCARD\r\n\
         BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Bob\r\nEMAIL:bob@example.org\r\nEND:VCARD\r\n",
    )
    .unwrap();
    let csv = dir.path().join("in.csv");
    std::fs::write(&csv, "Name,E-mail 1 - Value,Phone 1 - Value\nCarol,carol@example.org,+37060000002\n").unwrap();
    let effects = p.event(Event::Click(IMPORT.into()));
    assert!(matches!(&effects[0], Effect::PickOpen { multiple: true, .. }));
    let effects = p.event(Event::Picked { request: IMPORT.into(), paths: vec![vcf, csv] });
    assert!(matches!(&effects[..], [Effect::Toast { error: false, .. }]), "{effects:?}");
    assert_eq!(p.book().len(), 3);
    assert!(p.book().find_by_email("carol@example.org").is_some());

    // Export vCard, then import it into an empty book.
    let out = dir.path().join("export");
    let effects = p.event(Event::Click(EXPORT_VCARD.into()));
    assert!(matches!(&effects[0], Effect::PickSave { .. }));
    p.event(Event::Picked { request: EXPORT_VCARD.into(), paths: vec![out.clone()] });
    let written = dir.path().join("export.vcf");
    assert!(std::fs::read_to_string(&written).unwrap().contains("Ольга Титова"), "extension added");
    let other = tempfile::tempdir().unwrap();
    let mut q = ContactsPane::open(other.path()).unwrap();
    q.event(Event::Picked { request: IMPORT.into(), paths: vec![written] });
    assert_eq!(q.book().len(), 3);
    p.event(Event::Picked { request: EXPORT_CSV.into(), paths: vec![dir.path().join("all.csv")] });
    assert!(std::fs::read_to_string(dir.path().join("all.csv")).unwrap().contains("carol@example.org"));

    // A second card with Bob's address is a duplicate.
    add(&mut p, "Robert", "bob@work.example", "");
    p.event(Event::Click(EDIT.into()));
    type_in(&mut p, F_PHONES, "+37060000001");
    p.event(Event::Click(EDITOR_SAVE.into()));
    let effects = p.event(Event::Click(MERGE_DUPLICATES.into()));
    let Some(Effect::Confirm { request, .. }) = effects.first().cloned() else { panic!("{effects:?}") };
    let effects = p.event(Event::Confirmed { request, ok: true });
    assert!(matches!(&effects[..], [Effect::Toast { .. }]));
    assert_eq!(p.book().len(), 3, "Robert merged into Ольга by the shared phone");
    assert!(p.event(Event::Click(MERGE_DUPLICATES.into())).iter().all(|e| matches!(e, Effect::Toast { .. })));
}

#[test]
fn suggestions_names_and_ownership_of_events() {
    let (_dir, mut p) = pane();
    add(&mut p, "Irina Sokolova", "irina@example.org", "");
    assert_eq!(p.email_suggestions("iri", 5), vec!["Irina Sokolova <irina@example.org>".to_string()]);
    assert_eq!(p.display_name_for_email("IRINA@example.org").as_deref(), Some("Irina Sokolova"));
    assert!(!p.handles(&Event::Click("compose".into())));
    assert!(!p.handles(&Event::Select { list: "messages".into(), id: "m1".into() }));
    assert!(p.handles(&Event::Picked { request: IMPORT.into(), paths: vec![] }));
    assert!(p.menu_items().iter().all(|m| m.id.starts_with(PREFIX)));
    p.new_contact("Sender", "sender@example.org");
    assert!(p.dialog().is_some());
}
