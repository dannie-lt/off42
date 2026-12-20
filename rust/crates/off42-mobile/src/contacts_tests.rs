//! The address book on a temporary folder: edits, search and suggestions, vCard/CSV round trips, duplicates, and
//! sync with a phone address book implemented in "Kotlin" (here a Rust object behind the callback interface).
use super::*;
use crate::CommError;
use std::sync::Mutex;

fn engine() -> (tempfile::TempDir, Arc<ContactsEngine>) {
    let dir = tempfile::tempdir().unwrap();
    let engine = ContactsEngine::open(dir.path().to_string_lossy().into_owned()).unwrap();
    (dir, engine)
}

fn person(name: &str, email: &str, phone: &str) -> ContactEntry {
    ContactEntry { name: name.into(), email: email.into(), phone: phone.into(), ..Default::default() }
}

/// A phone address book as the Android app implements it.
struct PhoneBook {
    cards: Mutex<Vec<SystemContactCard>>,
    writable: bool,
}

impl SystemAddressBook for PhoneBook {
    fn source(&self) -> String {
        "system".into()
    }
    fn list_contacts(&self) -> CommResult<Vec<SystemContactCard>> {
        Ok(self.cards.lock().unwrap().clone())
    }
    fn can_write(&self) -> bool {
        self.writable
    }
    fn update_card(&self, card: SystemContactCard) -> CommResult<()> {
        let mut cards = self.cards.lock().unwrap();
        let slot = cards.iter_mut().find(|c| c.id == card.id).ok_or(CommError::System { reason: "gone".into() })?;
        *slot = card;
        Ok(())
    }
    fn add_card(&self, mut card: SystemContactCard) -> CommResult<String> {
        let mut cards = self.cards.lock().unwrap();
        card.id = format!("raw-{}", cards.len() + 1);
        cards.push(card.clone());
        Ok(card.id)
    }
}

struct BrokenBook;

impl SystemAddressBook for BrokenBook {
    fn source(&self) -> String {
        String::new()
    }
    fn list_contacts(&self) -> CommResult<Vec<SystemContactCard>> {
        Err(CommError::System { reason: "READ_CONTACTS denied".into() })
    }
    fn can_write(&self) -> bool {
        false
    }
    fn update_card(&self, _: SystemContactCard) -> CommResult<()> {
        unreachable!()
    }
    fn add_card(&self, _: SystemContactCard) -> CommResult<String> {
        unreachable!()
    }
}

#[test]
fn edits_search_suggestions_and_files() {
    let (dir, engine) = engine();
    let ann = engine.upsert(person("Ann Lee", "ann@example.com", "+370 612 34567")).unwrap();
    assert!(!ann.id.is_empty());
    assert_eq!(ann.source, "local");
    let bob = engine.upsert(person("Bob Šimkus", "bob@example.com", "")).unwrap();
    let mut fav = ann.clone();
    fav.favorite = true;
    fav.company = "Dannie".into();
    assert_eq!(engine.upsert(fav).unwrap().id, ann.id);
    assert_eq!(engine.contacts().len(), 2);
    assert_eq!(engine.contacts()[0].id, ann.id, "favourites first");

    assert_eq!(engine.search("simkus".into())[0].id, bob.id, "accent-insensitive");
    assert_eq!(engine.search("61234".into())[0].id, ann.id, "numbers by digits");
    assert_eq!(engine.find_by_email("ANN@example.com".into()).unwrap().id, ann.id);
    assert_eq!(engine.find_by_phone("+37061234567".into()).unwrap().id, ann.id);
    assert_eq!(engine.display_name_for_email("bob@example.com".into()).as_deref(), Some("Bob Šimkus"));
    assert!(engine.find_by_registered_user("sub-1".into()).is_none());
    let typed = "carol@x.org, Bo";
    let s = engine.address_field_suggestions(typed.into(), 5);
    assert_eq!(s[0].email, "bob@example.com");
    let completed = contacts_complete_address_field(typed.into(), s[0].clone());
    assert!(completed.starts_with("carol@x.org, ") && completed.contains("bob@example.com"));
    assert_eq!(engine.email_suggestions("an".into(), 3)[0].contact_id, ann.id);
    assert_eq!(engine.phone_suggestions("+370".into(), 3)[0].contact_id, ann.id);

    let vcard = engine.export_vcard(vec![], ContactVCardVersion::V4);
    assert!(vcard.contains("VERSION:4.0") && vcard.contains("FN:Ann Lee"));
    let csv = engine.export_csv(vec![bob.id.clone()], ContactCsvFlavor::Outlook);
    assert!(csv.contains("bob@example.com") && !csv.contains("ann@example.com"));
    let parsed = contacts_parse_file(vcard.clone().into_bytes());
    assert_eq!(parsed.len(), 2);
    assert!(contacts_export_vcard(parsed.clone(), ContactVCardVersion::V3).contains("VERSION:3.0"));
    assert!(contacts_export_csv(parsed, ContactCsvFlavor::Google).contains("E-mail 1 - Value"));

    // Importing a card for Ann with another number merges into her contact.
    let card = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Ann Lee\r\nEMAIL:ann@example.com\r\nTEL:+44 20 7946 0000\r\nEND:VCARD\r\n\
                BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Dan\r\nEMAIL:dan@example.com\r\nEND:VCARD\r\n";
    let r = engine.import_file(card.as_bytes().to_vec()).unwrap();
    assert_eq!((r.added, r.updated), (1, 1));
    assert!(engine.contact(ann.id.clone()).unwrap().extra_phones.iter().any(|p| p.contains("7946")));
    let r = engine.merge(vec![person("Eve", "eve@example.com", "")], false).unwrap();
    assert_eq!(r.added, 1);

    // Two contacts with the same number are duplicates; merging keeps one.
    engine.upsert(person("Ann (work)", "ann.lee@work.example", "+37061234567")).unwrap();
    let groups = engine.find_duplicates();
    assert_eq!(groups.len(), 1);
    let kept = engine.merge_duplicate_group(groups[0].clone()).unwrap().unwrap();
    let kept = engine.contact(kept).unwrap();
    assert!(kept.email == "ann.lee@work.example" || kept.extra_emails.contains(&"ann.lee@work.example".to_string()));
    assert!(engine.find_duplicates().is_empty());

    assert_eq!(engine.delete(bob.id.clone()).unwrap().unwrap().id, bob.id);
    assert!(engine.delete(bob.id).unwrap().is_none());

    // Another engine (another app) changed the file: reload sees it.
    let count = engine.contacts().len();
    let other = ContactsEngine::open(dir.path().to_string_lossy().into_owned()).unwrap();
    other.upsert(person("Fay", "fay@example.com", "")).unwrap();
    engine.reload().unwrap();
    assert_eq!(engine.contacts().len(), count + 1);

    assert_eq!(contacts_normalize_phone("8 (912) 345-67-89".into()), "+79123456789");
    assert_eq!(contacts_phone_hash("+79123456789".into()).len(), 64);

    std::fs::write(dir.path().join("contacts.json"), "{broken").unwrap();
    assert!(matches!(engine.reload(), Err(CommError::Format { .. })));
    assert!(matches!(ContactsEngine::open(dir.path().to_string_lossy().into_owned()), Err(CommError::Format { .. })));
}

#[test]
fn phone_address_book_sync() {
    let (_dir, engine) = engine();
    let phone = Arc::new(PhoneBook {
        cards: Mutex::new(vec![SystemContactCard {
            id: "raw-1".into(),
            given_name: "Gintarė".into(),
            family_name: "Kazlauskienė".into(),
            organization: "UAB".into(),
            emails: vec!["g@example.lt".into()],
            phones: vec!["+37060000001".into()],
        }]),
        writable: true,
    });
    // Off by default: nothing happens.
    assert_eq!(engine.sync_from_system(phone.clone()).unwrap(), ContactMergeResult::default());
    assert!(matches!(engine.add_to_system(phone.clone(), person("X", "", "")), Err(CommError::System { .. })));

    engine.set_sync_enabled(true).unwrap();
    assert!(engine.sync_enabled());
    assert_eq!(engine.sync_from_system(phone.clone()).unwrap().added, 1);
    let synced = engine.find_by_email("g@example.lt".into()).unwrap();
    assert_eq!((synced.system_id.as_str(), synced.source.as_str()), ("raw-1", "system"));

    // An edit in the app goes back to the card.
    let mut edited = synced.clone();
    edited.company = "UAB Dannie".into();
    assert!(engine.save_user_edit(phone.clone(), edited).unwrap());
    assert_eq!(phone.cards.lock().unwrap()[0].organization, "UAB Dannie");

    let new_id = engine.add_to_system(phone.clone(), person("Hugo", "hugo@example.com", "+37060000002")).unwrap();
    assert_eq!(new_id, "raw-2");
    assert_eq!(engine.find_by_email("hugo@example.com".into()).unwrap().system_id, "raw-2");

    // Deleting a synced contact keeps it out of later syncs.
    engine.delete(synced.id).unwrap();
    assert_eq!(engine.sync_from_system(phone.clone()).unwrap().added, 0);
    assert!(engine.find_by_email("g@example.lt".into()).is_none());

    let err = engine.sync_from_system(Arc::new(BrokenBook)).unwrap_err();
    assert_eq!(err, CommError::System { reason: "READ_CONTACTS denied".into() });
}
