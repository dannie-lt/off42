//! System address-book sync: the host implements `SystemAddressBook` where the OS offers one; the merge rules
//! are those of the Mac `OFF42SystemContactsSync` (system cards are the truth for the fields they carry).
//!
//! Nothing is sent anywhere: the sync is between two stores on the same device.
//!
//! Hosts: Android implements it over `ContactsContract` in the app. Windows has no simple public API for the
//! People app's contacts (the WinRT `ContactStore` needs package identity and a user prompt) and Linux would need
//! Evolution Data Server over D-Bus; neither is implemented here. On those systems the fallback is vCard / CSV
//! import and export (`read_contacts_file`, `export_vcard`, `export_csv`).

use crate::book::ContactBook;
use crate::model::{Contact, MergeResult, SOURCE_SYSTEM};
use crate::vcard::split_name;

/// The fields OFF42 reads from and writes to a system card (Mac `SystemContactCard`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct SystemContactCard {
    /// The card's id in the system book (empty for a card not yet added).
    pub id: String,
    pub given_name: String,
    pub family_name: String,
    pub organization: String,
    pub emails: Vec<String>,
    pub phones: Vec<String>,
}

impl SystemContactCard {
    /// "Given Family".
    pub fn full_name(&self) -> String {
        [&self.given_name, &self.family_name]
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The card as an OFF42 contact linked to it (`id` = `<source>-<card id>`, `system_id` = card id).
    pub fn to_contact(&self, source: &str) -> Contact {
        let full = self.full_name();
        let name = if !full.is_empty() {
            full
        } else {
            self.emails
                .first()
                .cloned()
                .unwrap_or_else(|| self.organization.clone())
        };
        let mut c = Contact {
            id: format!("{source}-{}", self.id),
            name,
            company: self.organization.clone(),
            source: source.to_string(),
            system_id: self.id.clone(),
            given_name: self.given_name.clone(),
            family_name: self.family_name.clone(),
            ..Default::default()
        };
        c.set_all_emails(self.emails.clone());
        c.set_all_phones(self.phones.clone());
        c
    }

    /// The card after an edit made in OFF42. The name is split only when it changed, so the card's own
    /// given/family split is left alone.
    pub fn applying(&self, c: &Contact) -> SystemContactCard {
        let mut card = self.clone();
        if c.name != self.full_name() {
            if !c.given_name.is_empty() || !c.family_name.is_empty() {
                card.given_name = c.given_name.clone();
                card.family_name = c.family_name.clone();
            } else {
                let (g, f) = split_name(&c.name);
                card.given_name = g;
                card.family_name = f;
            }
        }
        card.organization = c.company.clone();
        card.emails = c.all_emails();
        card.phones = c.all_phones();
        card
    }

    /// A new card for a contact ("Add to Contacts").
    pub fn from_contact(c: &Contact) -> SystemContactCard {
        let (g, f) = if !c.given_name.is_empty() || !c.family_name.is_empty() {
            (c.given_name.clone(), c.family_name.clone())
        } else {
            split_name(&c.name)
        };
        SystemContactCard {
            id: String::new(),
            given_name: g,
            family_name: f,
            organization: c.company.clone(),
            emails: c.all_emails(),
            phones: c.all_phones(),
        }
    }
}

/// A system address book the host provides (Android `ContactsContract`, a future Windows/Linux backend, or a
/// test double). Reading is required; writing is optional.
pub trait SystemAddressBook {
    /// The value written to `Contact::source` for linked contacts (default `system`; the Apple apps use `macos`).
    fn source(&self) -> &str {
        SOURCE_SYSTEM
    }
    /// Every card (the host asks for permission before calling the sync).
    fn list_contacts(&self) -> Result<Vec<SystemContactCard>, String>;
    /// True when `update_card` and `add_card` work.
    fn can_write(&self) -> bool {
        false
    }
    /// Replaces a card's fields.
    fn update_card(&mut self, _card: &SystemContactCard) -> Result<(), String> {
        Err("this address book is read-only".into())
    }
    /// Adds a card and returns its new id.
    fn add_card(&mut self, _card: &SystemContactCard) -> Result<String, String> {
        Err("this address book is read-only".into())
    }
}

/// System cards → OFF42 (Mac `pull`): cards deleted in OFF42 (`forgotten_system_ids`) and empty cards are
/// skipped; the rest are merged with `overwrite_from_system`.
pub fn sync_from_system(
    book: &mut ContactBook,
    system: &dyn SystemAddressBook,
) -> Result<MergeResult, String> {
    let cards = system.list_contacts()?;
    let source = system.source().to_string();
    let incoming: Vec<Contact> = cards
        .iter()
        .filter(|c| !book.forgotten_system_ids().contains(&c.id))
        .filter(|c| !c.full_name().is_empty() || !c.emails.is_empty() || !c.phones.is_empty())
        .map(|c| c.to_contact(&source))
        .collect();
    Ok(book.merge(incoming, true))
}

/// Saves a contact the user edited (Mac `saveUserEdit`): upserts it and, when it is linked to a card and the book
/// can write, sends the change to that card. Returns whether the card was written.
pub fn save_user_edit(
    book: &mut ContactBook,
    system: &mut dyn SystemAddressBook,
    contact: Contact,
) -> Result<bool, String> {
    let sid = contact.system_id.clone();
    book.upsert(contact.clone());
    if sid.is_empty() || !system.can_write() {
        return Ok(false);
    }
    let Some(card) = system.list_contacts()?.into_iter().find(|c| c.id == sid) else {
        return Ok(false);
    };
    let updated = card.applying(&contact);
    if updated == card {
        return Ok(false);
    }
    system.update_card(&updated)?;
    Ok(true)
}

/// Adds the contact to the system book and links it (Mac `addToSystem` with sync on). Returns the card id.
pub fn add_to_system(
    book: &mut ContactBook,
    system: &mut dyn SystemAddressBook,
    contact: Contact,
) -> Result<String, String> {
    if !system.can_write() {
        return Err("this address book is read-only".into());
    }
    let id = system.add_card(&SystemContactCard::from_contact(&contact))?;
    let mut linked = contact;
    linked.system_id = id.clone();
    linked.source = system.source().to_string();
    book.unforget_system_id(&id);
    book.upsert(linked);
    Ok(id)
}
