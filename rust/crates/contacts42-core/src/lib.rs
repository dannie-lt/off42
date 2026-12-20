//! # contacts42-core
//!
//! The shared OFF42 address book used by EML42 (mail), COM42 (calls and chats) and CAL42 on Windows, Linux,
//! Android and the web — the same data and rules as the Mac/iOS `SharedContacts` (`OFF42Contacts.swift`,
//! `ContactInterchange.swift`, `SystemContactsSync.swift`).
//!
//! * [`Contact`] — the model; `contacts.json` uses the Mac field names.
//! * [`ContactBook`] — the book in memory: upsert, delete, merge, search, lookups, autocomplete, duplicates
//!   (every target, wasm32 included).
//! * [`ContactsStore`] — the book on disk with atomic writes (feature `fs`, not on wasm32).
//! * [`parse_vcard`] / [`export_vcard`], [`parse_csv`] / [`export_csv`], [`read_contacts_file`] — interchange.
//! * [`SystemAddressBook`] / [`sync_from_system`] — system address-book sync implemented by the host.
//!
//! Privacy: nothing in this crate touches the network. Address books are never uploaded; [`phone_hash`] exists
//! only for matching on the device (COM42's relay receives only the Dannie ID and display name).

mod book;
mod csv;
mod file;
mod model;
#[cfg(all(feature = "fs", not(target_arch = "wasm32")))]
mod store;
mod sync;
mod text;
mod vcard;

pub use book::{complete_address_field, current_token, email_key, ContactBook};
pub use csv::{csv_rows, export_csv, parse_csv, CsvFlavor};
pub use file::{
    decode_contacts_text, detect_contacts_format, read_contacts_file, ContactFileFormat,
};
pub use model::{
    Contact, DuplicateGroup, MergeResult, PostalAddress, Suggestion, VCardExtra, SOURCE_IMPORT,
    SOURCE_LOCAL, SOURCE_MACOS, SOURCE_SYSTEM,
};
#[cfg(all(feature = "fs", not(target_arch = "wasm32")))]
pub use store::{write_atomic, ContactsStore, CONTACTS_FILE, SYNC_SETTINGS_FILE};
pub use sync::{
    add_to_system, save_user_edit, sync_from_system, SystemAddressBook, SystemContactCard,
};
pub use text::{fold_for_search, new_contact_id, normalize_phone, phone_digits, phone_hash};
pub use vcard::{export_vcard, normalize_birthday, parse_vcard, split_name, VCardVersion};

/// Errors of the store and of JSON reading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContactsError {
    /// A file could not be read or written.
    Io(String),
    /// `contacts.json` is not a valid address book.
    Format(String),
    /// The system address book refused or failed.
    System(String),
}

impl std::fmt::Display for ContactsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ContactsError::Io(m) => write!(f, "contacts file error: {m}"),
            ContactsError::Format(m) => write!(f, "contacts file is not valid: {m}"),
            ContactsError::System(m) => write!(f, "system address book: {m}"),
        }
    }
}

impl std::error::Error for ContactsError {}

impl From<std::io::Error> for ContactsError {
    fn from(e: std::io::Error) -> Self {
        ContactsError::Io(e.to_string())
    }
}
