//! The shared OFF42 address book (used by EML42, COM42 and CAL42) for Android over contacts42-core:
//! `ContactsEngine` keeps `contacts.json` and `contacts-sync.json` (the Mac/iOS files) in a folder, searches and
//! suggests addresses, merges and finds duplicates, reads and writes vCard and CSV, and syncs with the phone's
//! address book through `SystemAddressBook`, which Android implements over `ContactsContract`.
//!
//! Nothing here touches the network. Every call blocks; Kotlin calls the engine from a background dispatcher. The
//! file is not locked across apps: call `reload` when another OFF42 app may have changed it.

use std::sync::{Arc, Mutex};

use contacts42_core as core;

use crate::comm::{lock, CommResult};

// MARK: - Records

/// A postal address (vCard ADR).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct ContactAddress {
    /// "home", "work", ... ("" when unknown).
    pub kind: String,
    pub po_box: String,
    pub extended: String,
    pub street: String,
    pub locality: String,
    pub region: String,
    pub postal_code: String,
    pub country: String,
}

/// A vCard property OFF42 does not interpret, kept for export.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct ContactVCardExtra {
    pub name: String,
    pub params: String,
    pub value: String,
}

/// A contact. `email`/`phone` are the primary values, `extra_*` the others.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct ContactEntry {
    /// Empty for a new contact: `upsert` assigns one.
    pub id: String,
    pub name: String,
    pub email: String,
    pub phone: String,
    pub company: String,
    /// A COM42 room slug for direct calls.
    pub com42_slug: String,
    pub favorite: bool,
    /// "local", "import", "macos", "system".
    pub source: String,
    /// The person's Dannie ID (`sub`) when they use COM42.
    pub registered_user_id: String,
    pub username: String,
    pub is_online: Option<bool>,
    pub extra_emails: Vec<String>,
    pub extra_phones: Vec<String>,
    pub note: String,
    /// The phone address-book card this contact is linked to.
    pub system_id: String,
    pub given_name: String,
    pub middle_name: String,
    pub family_name: String,
    /// `DN-XXXXXXXXXX`.
    pub dncc_id: String,
    /// `YYYY-MM-DD` or `--MM-DD`.
    pub birthday: String,
    pub addresses: Vec<ContactAddress>,
    pub photo_mime: String,
    pub photo_base64: String,
    pub vcard_extras: Vec<ContactVCardExtra>,
}

impl From<core::Contact> for ContactEntry {
    fn from(c: core::Contact) -> Self {
        Self {
            id: c.id,
            name: c.name,
            email: c.email,
            phone: c.phone,
            company: c.company,
            com42_slug: c.com42_slug,
            favorite: c.favorite,
            source: c.source,
            registered_user_id: c.registered_user_id,
            username: c.username,
            is_online: c.is_online,
            extra_emails: c.extra_emails,
            extra_phones: c.extra_phones,
            note: c.note,
            system_id: c.system_id,
            given_name: c.given_name,
            middle_name: c.middle_name,
            family_name: c.family_name,
            dncc_id: c.dncc_id,
            birthday: c.birthday,
            addresses: c
                .addresses
                .into_iter()
                .map(|a| ContactAddress {
                    kind: a.kind,
                    po_box: a.po_box,
                    extended: a.extended,
                    street: a.street,
                    locality: a.locality,
                    region: a.region,
                    postal_code: a.postal_code,
                    country: a.country,
                })
                .collect(),
            photo_mime: c.photo_mime,
            photo_base64: c.photo_base64,
            vcard_extras: c
                .vcard_extras
                .into_iter()
                .map(|x| ContactVCardExtra { name: x.name, params: x.params, value: x.value })
                .collect(),
        }
    }
}

impl From<ContactEntry> for core::Contact {
    fn from(c: ContactEntry) -> Self {
        core::Contact {
            id: c.id,
            name: c.name,
            email: c.email,
            phone: c.phone,
            company: c.company,
            com42_slug: c.com42_slug,
            favorite: c.favorite,
            source: if c.source.is_empty() { core::SOURCE_LOCAL.into() } else { c.source },
            registered_user_id: c.registered_user_id,
            username: c.username,
            is_online: c.is_online,
            extra_emails: c.extra_emails,
            extra_phones: c.extra_phones,
            note: c.note,
            system_id: c.system_id,
            given_name: c.given_name,
            middle_name: c.middle_name,
            family_name: c.family_name,
            dncc_id: c.dncc_id,
            birthday: c.birthday,
            addresses: c
                .addresses
                .into_iter()
                .map(|a| core::PostalAddress {
                    kind: a.kind,
                    po_box: a.po_box,
                    extended: a.extended,
                    street: a.street,
                    locality: a.locality,
                    region: a.region,
                    postal_code: a.postal_code,
                    country: a.country,
                })
                .collect(),
            photo_mime: c.photo_mime,
            photo_base64: c.photo_base64,
            vcard_extras: c
                .vcard_extras
                .into_iter()
                .map(|x| core::VCardExtra { name: x.name, params: x.params, value: x.value })
                .collect(),
        }
    }
}

fn contacts(list: Vec<core::Contact>) -> Vec<ContactEntry> {
    list.into_iter().map(Into::into).collect()
}

fn core_contacts(list: Vec<ContactEntry>) -> Vec<core::Contact> {
    list.into_iter().map(Into::into).collect()
}

/// What a merge or import did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Record)]
pub struct ContactMergeResult {
    pub added: u32,
    pub updated: u32,
}

impl From<core::MergeResult> for ContactMergeResult {
    fn from(r: core::MergeResult) -> Self {
        Self { added: r.added, updated: r.updated }
    }
}

/// Contacts that look like the same person (shared email or number, or the same system card).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct ContactDuplicateGroup {
    pub contact_ids: Vec<String>,
}

/// An autocomplete entry; `formatted` is what goes into the field ("Ann Lee <ann@x.org>").
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct ContactSuggestion {
    pub contact_id: String,
    pub name: String,
    pub email: String,
    pub phone: String,
    pub formatted: String,
}

impl From<core::Suggestion> for ContactSuggestion {
    fn from(s: core::Suggestion) -> Self {
        Self { contact_id: s.contact_id, name: s.name, email: s.email, phone: s.phone, formatted: s.formatted }
    }
}

impl From<ContactSuggestion> for core::Suggestion {
    fn from(s: ContactSuggestion) -> Self {
        core::Suggestion { contact_id: s.contact_id, name: s.name, email: s.email, phone: s.phone, formatted: s.formatted }
    }
}

fn suggestions(list: Vec<core::Suggestion>) -> Vec<ContactSuggestion> {
    list.into_iter().map(Into::into).collect()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum ContactVCardVersion {
    #[default]
    V3,
    V4,
}

impl From<ContactVCardVersion> for core::VCardVersion {
    fn from(v: ContactVCardVersion) -> Self {
        match v {
            ContactVCardVersion::V3 => Self::V3,
            ContactVCardVersion::V4 => Self::V4,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum ContactCsvFlavor {
    #[default]
    Google,
    Outlook,
}

impl From<ContactCsvFlavor> for core::CsvFlavor {
    fn from(f: ContactCsvFlavor) -> Self {
        match f {
            ContactCsvFlavor::Google => Self::Google,
            ContactCsvFlavor::Outlook => Self::Outlook,
        }
    }
}

/// A card of the phone's address book.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct SystemContactCard {
    /// The platform id (Android: the raw contact id); empty for a card to add.
    pub id: String,
    pub given_name: String,
    pub family_name: String,
    pub organization: String,
    pub emails: Vec<String>,
    pub phones: Vec<String>,
}

impl From<core::SystemContactCard> for SystemContactCard {
    fn from(c: core::SystemContactCard) -> Self {
        Self {
            id: c.id,
            given_name: c.given_name,
            family_name: c.family_name,
            organization: c.organization,
            emails: c.emails,
            phones: c.phones,
        }
    }
}

impl From<SystemContactCard> for core::SystemContactCard {
    fn from(c: SystemContactCard) -> Self {
        core::SystemContactCard {
            id: c.id,
            given_name: c.given_name,
            family_name: c.family_name,
            organization: c.organization,
            emails: c.emails,
            phones: c.phones,
        }
    }
}

/// The phone's address book, implemented by the app (Android: `ContactsContract`, after the READ_CONTACTS /
/// WRITE_CONTACTS permissions were granted). Called on the thread that called the engine. Throw
/// `CommException.System` for a failure.
#[uniffi::export(with_foreign)]
pub trait SystemAddressBook: Send + Sync {
    /// The source name stored on synced contacts ("system").
    fn source(&self) -> String;
    /// Every card.
    fn list_contacts(&self) -> CommResult<Vec<SystemContactCard>>;
    /// Whether `update_card` and `add_card` work (WRITE_CONTACTS granted).
    fn can_write(&self) -> bool;
    /// Writes changed names, organization, emails and numbers back to a card.
    fn update_card(&self, card: SystemContactCard) -> CommResult<()>;
    /// Adds a card; returns its id.
    fn add_card(&self, card: SystemContactCard) -> CommResult<String>;
}

/// The foreign address book as contacts42-core sees it.
struct ForeignBook {
    book: Arc<dyn SystemAddressBook>,
    source: String,
}

impl ForeignBook {
    fn new(book: Arc<dyn SystemAddressBook>) -> Self {
        let source = book.source();
        let source = if source.trim().is_empty() { core::SOURCE_SYSTEM.to_string() } else { source };
        Self { book, source }
    }
}

impl core::SystemAddressBook for ForeignBook {
    fn source(&self) -> &str {
        &self.source
    }
    fn list_contacts(&self) -> Result<Vec<core::SystemContactCard>, String> {
        self.book.list_contacts().map(|v| v.into_iter().map(Into::into).collect()).map_err(|e| e.to_string())
    }
    fn can_write(&self) -> bool {
        self.book.can_write()
    }
    fn update_card(&mut self, card: &core::SystemContactCard) -> Result<(), String> {
        self.book.update_card(card.clone().into()).map_err(|e| e.to_string())
    }
    fn add_card(&mut self, card: &core::SystemContactCard) -> Result<String, String> {
        self.book.add_card(card.clone().into()).map_err(|e| e.to_string())
    }
}

// MARK: - Engine

/// The address book in one folder. Thread-safe; every call blocks.
#[derive(uniffi::Object)]
pub struct ContactsEngine {
    store: Mutex<core::ContactsStore>,
}

impl ContactsEngine {
    fn with<T>(&self, f: impl FnOnce(&mut core::ContactsStore) -> Result<T, core::ContactsError>) -> CommResult<T> {
        f(&mut lock(&self.store)).map_err(Into::into)
    }

    fn view<T>(&self, f: impl FnOnce(&core::ContactsStore) -> T) -> T {
        f(&lock(&self.store))
    }
}

#[uniffi::export]
impl ContactsEngine {
    /// Opens (or creates) the address book in `dir` (Android: `filesDir/Contacts`, shared by the OFF42 apps). A
    /// damaged `contacts.json` fails with `Format` and is never overwritten.
    #[uniffi::constructor]
    pub fn open(dir: String) -> CommResult<Arc<Self>> {
        Ok(Arc::new(Self { store: Mutex::new(core::ContactsStore::open(&dir)?) }))
    }

    /// Re-reads the files (another app may have changed them).
    pub fn reload(&self) -> CommResult<()> {
        self.with(|s| s.reload())
    }

    /// Every contact: favourites first, then by name.
    pub fn contacts(&self) -> Vec<ContactEntry> {
        contacts(self.view(|s| s.contacts().to_vec()))
    }

    pub fn contact(&self, id: String) -> Option<ContactEntry> {
        self.view(|s| s.book().get(&id).cloned()).map(Into::into)
    }

    /// Adds or replaces a contact (same id, or the same primary email); returns it as stored.
    pub fn upsert(&self, contact: ContactEntry) -> CommResult<ContactEntry> {
        let mut c: core::Contact = contact.into();
        if c.id.trim().is_empty() {
            c.id = core::new_contact_id();
        }
        let email = c.email.trim().to_lowercase();
        let id = c.id.clone();
        self.with(|s| {
            s.upsert(c)?;
            Ok(s.book()
                .get(&id)
                .or_else(|| s.contacts().iter().find(|o| !email.is_empty() && o.email.to_lowercase() == email))
                .cloned())
        })?
        .map(Into::into)
        .ok_or_else(|| crate::comm::not_found(id))
    }

    /// Deletes a contact (never its phone card, which a later sync then leaves out); returns it.
    pub fn delete(&self, id: String) -> CommResult<Option<ContactEntry>> {
        self.with(|s| s.delete(&id)).map(|c| c.map(Into::into))
    }

    /// Merges contacts in: matching ones (system card, then a shared email or number) take new addresses and
    /// numbers; `overwrite_from_system` makes the incoming cards the truth for names and numbers.
    pub fn merge(&self, incoming: Vec<ContactEntry>, overwrite_from_system: bool) -> CommResult<ContactMergeResult> {
        self.with(|s| s.merge(core_contacts(incoming), overwrite_from_system)).map(Into::into)
    }

    /// Imports a vCard (2.1/3.0/4.0) or CSV (Google, Outlook) file, any common encoding.
    pub fn import_file(&self, bytes: Vec<u8>) -> CommResult<ContactMergeResult> {
        self.with(|s| s.import_file(&bytes)).map(Into::into)
    }

    /// Case- and accent-insensitive search in names, addresses, numbers (also by digits), company and notes.
    pub fn search(&self, query: String) -> Vec<ContactEntry> {
        contacts(self.view(|s| s.search(&query)))
    }

    pub fn find_by_email(&self, email: String) -> Option<ContactEntry> {
        self.view(|s| s.find_by_email(&email).cloned()).map(Into::into)
    }

    pub fn find_by_phone(&self, phone: String) -> Option<ContactEntry> {
        self.view(|s| s.find_by_phone(&phone).cloned()).map(Into::into)
    }

    /// The contact of a COM42 user (Dannie ID `sub`).
    pub fn find_by_registered_user(&self, user_id: String) -> Option<ContactEntry> {
        self.view(|s| s.book().find_by_registered_user(&user_id).cloned()).map(Into::into)
    }

    /// The name to show for a mail address, if a contact has it.
    pub fn display_name_for_email(&self, email: String) -> Option<String> {
        self.view(|s| s.book().display_name_for_email(&email))
    }

    pub fn email_suggestions(&self, query: String, limit: u32) -> Vec<ContactSuggestion> {
        suggestions(self.view(|s| s.book().email_suggestions(&query, limit as usize)))
    }

    pub fn phone_suggestions(&self, query: String, limit: u32) -> Vec<ContactSuggestion> {
        suggestions(self.view(|s| s.book().phone_suggestions(&query, limit as usize)))
    }

    /// Suggestions for the address being typed at the end of a To/Cc field ("ann@x.org, Bo" → people matching
    /// "Bo"); complete with `contacts_complete_address_field`.
    pub fn address_field_suggestions(&self, field: String, limit: u32) -> Vec<ContactSuggestion> {
        suggestions(self.view(|s| s.address_field_suggestions(&field, limit as usize)))
    }

    pub fn find_duplicates(&self) -> Vec<ContactDuplicateGroup> {
        self.view(|s| s.find_duplicates())
            .into_iter()
            .map(|g| ContactDuplicateGroup { contact_ids: g.contact_ids })
            .collect()
    }

    /// Merges a duplicate group into its first contact; returns the id kept (None when nothing was merged).
    pub fn merge_duplicate_group(&self, group: ContactDuplicateGroup) -> CommResult<Option<String>> {
        self.with(|s| s.merge_duplicate_group(&core::DuplicateGroup { contact_ids: group.contact_ids }))
    }

    /// All contacts (or those with the given ids) as a vCard file.
    pub fn export_vcard(&self, ids: Vec<String>, version: ContactVCardVersion) -> String {
        let list = self.selection(ids);
        core::export_vcard(&list, version.into())
    }

    /// All contacts (or those with the given ids) as CSV.
    pub fn export_csv(&self, ids: Vec<String>, flavor: ContactCsvFlavor) -> String {
        let list = self.selection(ids);
        core::export_csv(&list, flavor.into())
    }

    // Phone address book

    /// Whether sync with the phone's address book is on (off by default).
    pub fn sync_enabled(&self) -> bool {
        self.view(|s| s.sync_enabled())
    }

    pub fn set_sync_enabled(&self, enabled: bool) -> CommResult<()> {
        self.with(|s| s.set_sync_enabled(enabled))
    }

    /// Reads the phone's cards into the book (does nothing while sync is off).
    pub fn sync_from_system(&self, book: Arc<dyn SystemAddressBook>) -> CommResult<ContactMergeResult> {
        let foreign = ForeignBook::new(book);
        self.with(|s| s.sync_from_system(&foreign)).map(Into::into)
    }

    /// Saves an edit and writes it back to the linked phone card when sync is on and writing is allowed; returns
    /// whether the card was changed.
    pub fn save_user_edit(&self, book: Arc<dyn SystemAddressBook>, contact: ContactEntry) -> CommResult<bool> {
        let mut foreign = ForeignBook::new(book);
        self.with(|s| s.save_user_edit(&mut foreign, contact.into()))
    }

    /// Adds the contact to the phone's address book and links it; returns the new card id. Fails with `System`
    /// while sync is off or the book is read-only.
    pub fn add_to_system(&self, book: Arc<dyn SystemAddressBook>, contact: ContactEntry) -> CommResult<String> {
        let mut foreign = ForeignBook::new(book);
        self.with(|s| s.add_to_system(&mut foreign, contact.into()))
    }
}

impl ContactsEngine {
    fn selection(&self, ids: Vec<String>) -> Vec<core::Contact> {
        self.view(|s| {
            s.contacts().iter().filter(|c| ids.is_empty() || ids.contains(&c.id)).cloned().collect()
        })
    }
}

// MARK: - Without a store

/// Reads a vCard or CSV file (format and encoding detected).
#[uniffi::export]
pub fn contacts_parse_file(bytes: Vec<u8>) -> Vec<ContactEntry> {
    contacts(core::read_contacts_file(&bytes))
}

#[uniffi::export]
pub fn contacts_export_vcard(list: Vec<ContactEntry>, version: ContactVCardVersion) -> String {
    core::export_vcard(&core_contacts(list), version.into())
}

#[uniffi::export]
pub fn contacts_export_csv(list: Vec<ContactEntry>, flavor: ContactCsvFlavor) -> String {
    core::export_csv(&core_contacts(list), flavor.into())
}

/// `+` and digits; 11 digits starting with 8 become +7…; fewer than 7 digits give "".
#[uniffi::export]
pub fn contacts_normalize_phone(raw: String) -> String {
    core::normalize_phone(&raw)
}

/// Lower-case hex SHA-256 of the normalized number (the Mac's matching key).
#[uniffi::export]
pub fn contacts_phone_hash(raw: String) -> String {
    core::phone_hash(&raw)
}

/// The field with the address being typed replaced by the suggestion ("ann@x.org, Bo" → "ann@x.org, Bob <b@y>, ").
#[uniffi::export]
pub fn contacts_complete_address_field(field: String, suggestion: ContactSuggestion) -> String {
    core::complete_address_field(&field, &suggestion.into())
}

#[cfg(test)]
#[path = "contacts_tests.rs"]
mod tests;
