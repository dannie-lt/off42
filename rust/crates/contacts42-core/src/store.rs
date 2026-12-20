//! The address book on disk: `contacts.json` (Mac format) and `contacts-sync.json` (sync on/off and the
//! system cards deleted in OFF42), both written atomically. Not available on wasm32 (the browser keeps the JSON
//! from `ContactBook::to_json` itself).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::book::ContactBook;
use crate::model::{Contact, DuplicateGroup, MergeResult, Suggestion};
use crate::sync::SystemAddressBook;
use crate::ContactsError;

/// File name of the address book in the OFF42 support folder.
pub const CONTACTS_FILE: &str = "contacts.json";
/// File name of the sync settings (Mac `OFF42SystemContactsSync` settings).
pub const SYNC_SETTINGS_FILE: &str = "contacts-sync.json";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SyncSettings {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    forgotten: Vec<String>,
}

/// Writes `data` to `path` through a temporary file in the same folder and a rename, so a crash never leaves a
/// half-written file.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<(), ContactsError> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("contacts");
    let tmp = dir.join(format!(".{name}.{}.tmp", crate::new_contact_id()));
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(result?)
}

/// The shared address book in a folder (the OFF42 support folder of the platform, chosen by the host).
/// Every change is saved at once.
#[derive(Debug)]
pub struct ContactsStore {
    dir: PathBuf,
    book: ContactBook,
    sync_enabled: bool,
}

impl ContactsStore {
    /// Opens (or starts) the address book in `dir`. A missing file is an empty book; a file that cannot be read
    /// is an error, and nothing is overwritten.
    pub fn open(dir: impl AsRef<Path>) -> Result<ContactsStore, ContactsError> {
        let dir = dir.as_ref().to_path_buf();
        let mut store = ContactsStore {
            dir,
            book: ContactBook::new(),
            sync_enabled: false,
        };
        store.reload()?;
        Ok(store)
    }

    /// Reads both files again (after another OFF42 app changed them).
    pub fn reload(&mut self) -> Result<(), ContactsError> {
        let mut book = match fs::read(self.contacts_path()) {
            Ok(bytes) => ContactBook::from_json(&String::from_utf8_lossy(&bytes))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => ContactBook::new(),
            Err(e) => return Err(e.into()),
        };
        let settings: SyncSettings = match fs::read(self.sync_settings_path()) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Err(_) => SyncSettings::default(),
        };
        book.set_forgotten_system_ids(settings.forgotten);
        self.sync_enabled = settings.enabled;
        self.book = book;
        Ok(())
    }

    /// The folder holding the files.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `<dir>/contacts.json`.
    pub fn contacts_path(&self) -> PathBuf {
        self.dir.join(CONTACTS_FILE)
    }

    /// `<dir>/contacts-sync.json`.
    pub fn sync_settings_path(&self) -> PathBuf {
        self.dir.join(SYNC_SETTINGS_FILE)
    }

    /// The book in memory (read-only; change it through the store so it is saved).
    pub fn book(&self) -> &ContactBook {
        &self.book
    }

    /// All contacts, sorted (favourites first, then by name).
    pub fn contacts(&self) -> &[Contact] {
        self.book.contacts()
    }

    /// Writes both files.
    pub fn save(&self) -> Result<(), ContactsError> {
        write_atomic(&self.contacts_path(), self.book.to_json().as_bytes())?;
        self.save_settings()
    }

    fn save_settings(&self) -> Result<(), ContactsError> {
        let s = SyncSettings {
            enabled: self.sync_enabled,
            forgotten: self.book.forgotten_system_ids().to_vec(),
        };
        let json =
            serde_json::to_vec_pretty(&s).map_err(|e| ContactsError::Format(e.to_string()))?;
        write_atomic(&self.sync_settings_path(), &json)
    }

    /// Adds or replaces a contact (`ContactBook::upsert`) and saves.
    pub fn upsert(&mut self, contact: Contact) -> Result<(), ContactsError> {
        self.book.upsert(contact);
        self.save()
    }

    /// Deletes a contact and saves; its system card is not deleted and not imported again.
    pub fn delete(&mut self, id: &str) -> Result<Option<Contact>, ContactsError> {
        let removed = self.book.delete(id);
        if removed.is_some() {
            self.save()?;
        }
        Ok(removed)
    }

    /// `ContactBook::merge`, saved when something changed.
    pub fn merge(
        &mut self,
        incoming: Vec<Contact>,
        overwrite_from_system: bool,
    ) -> Result<MergeResult, ContactsError> {
        let r = self.book.merge(incoming, overwrite_from_system);
        if r.added + r.updated > 0 {
            self.save()?;
        }
        Ok(r)
    }

    /// Imports a `.vcf` or `.csv` file's bytes (merged like a file import).
    pub fn import_file(&mut self, bytes: &[u8]) -> Result<MergeResult, ContactsError> {
        self.merge(crate::read_contacts_file(bytes), false)
    }

    /// Folds a duplicate group into its first contact and saves.
    pub fn merge_duplicate_group(
        &mut self,
        group: &DuplicateGroup,
    ) -> Result<Option<String>, ContactsError> {
        let kept = self.book.merge_duplicate_group(group);
        if kept.is_some() {
            self.save()?;
        }
        Ok(kept)
    }

    /// `ContactBook::search`.
    pub fn search(&self, query: &str) -> Vec<Contact> {
        self.book.search(query)
    }

    /// `ContactBook::find_by_email`.
    pub fn find_by_email(&self, email: &str) -> Option<&Contact> {
        self.book.find_by_email(email)
    }

    /// `ContactBook::find_by_phone`.
    pub fn find_by_phone(&self, phone: &str) -> Option<&Contact> {
        self.book.find_by_phone(phone)
    }

    /// `ContactBook::address_field_suggestions`.
    pub fn address_field_suggestions(&self, field: &str, limit: usize) -> Vec<Suggestion> {
        self.book.address_field_suggestions(field, limit)
    }

    /// `ContactBook::find_duplicates`.
    pub fn find_duplicates(&self) -> Vec<DuplicateGroup> {
        self.book.find_duplicates()
    }

    /// Whether system sync is on (off by default; stored in `contacts-sync.json`).
    pub fn sync_enabled(&self) -> bool {
        self.sync_enabled
    }

    /// Turns system sync on or off. Turning it on does not read anything; call `sync_from_system`.
    pub fn set_sync_enabled(&mut self, on: bool) -> Result<(), ContactsError> {
        self.sync_enabled = on;
        self.save_settings()
    }

    /// `crate::sync_from_system` and save. Does nothing (returns zero counts) while sync is off.
    pub fn sync_from_system(
        &mut self,
        system: &dyn SystemAddressBook,
    ) -> Result<MergeResult, ContactsError> {
        if !self.sync_enabled {
            return Ok(MergeResult::default());
        }
        let r = crate::sync_from_system(&mut self.book, system).map_err(ContactsError::System)?;
        if r.added + r.updated > 0 {
            self.save()?;
        }
        Ok(r)
    }

    /// Saves a user edit; with sync on, a linked card is updated too. Returns whether the card was written.
    pub fn save_user_edit(
        &mut self,
        system: &mut dyn SystemAddressBook,
        contact: Contact,
    ) -> Result<bool, ContactsError> {
        if !self.sync_enabled {
            self.upsert(contact)?;
            return Ok(false);
        }
        let written =
            crate::save_user_edit(&mut self.book, system, contact).map_err(ContactsError::System);
        self.save()?;
        written
    }

    /// Adds the contact to the system book (sync must be on and the book writable), links and saves it.
    pub fn add_to_system(
        &mut self,
        system: &mut dyn SystemAddressBook,
        contact: Contact,
    ) -> Result<String, ContactsError> {
        if !self.sync_enabled {
            return Err(ContactsError::System("system sync is off".into()));
        }
        let id =
            crate::add_to_system(&mut self.book, system, contact).map_err(ContactsError::System)?;
        self.save()?;
        Ok(id)
    }
}
