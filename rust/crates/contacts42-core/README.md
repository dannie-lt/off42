# contacts42-core

The shared OFF42 address book used by EML42 (mail), COM42 (calls and chats) and CAL42 on Windows, Linux,
Android and the web. It keeps the data, file format and rules of the Mac/iOS `SharedContacts`
(`Sources/SharedContacts/OFF42Contacts.swift`, `ContactInterchange.swift`, `SystemContactsSync.swift`), so a
`contacts.json`, vCard or CSV moves between the platforms.

**Privacy.** Nothing in this crate touches the network. Address books are never uploaded; COM42's relay receives
only the Dannie ID and display name. `phone_hash` exists only for matching on the device and uses the Mac
algorithm, so values agree with the Apple apps.

## Public API

Model (`serde` structs of `String` / `Vec` / `bool` fields, no lifetimes):

- `Contact` — `id`, `name`, `email`, `phone`, `company`, `com42_slug`, `favorite`, `source`, `registered_user_id`,
  `username`, `is_online: Option<bool>`, `extra_emails`, `extra_phones`, `note`, `system_id` (the Mac fields), plus
  `given_name`, `middle_name`, `family_name`, `dncc_id`, `birthday` (`YYYY-MM-DD` or `--MM-DD`), `addresses`,
  `photo_mime`, `photo_base64`, `vcard_extras`.
  Methods: `new(name)`, `all_emails()`, `set_all_emails(Vec)`, `all_phones()`, `set_all_phones(Vec)`,
  `display_name()`, `name_from_parts()`, `initials()`, `normalized_phone()`, `hashed_phone()`,
  `is_registered_in_com42()`, `direct_call_slug()`, `is_meaningful()`.
- `PostalAddress` — `kind`, `po_box`, `extended`, `street`, `locality`, `region`, `postal_code`, `country`;
  `is_empty()`, `one_line()`.
- `VCardExtra` — `name`, `params`, `value` (vCard properties kept for export).
- `MergeResult { added: u32, updated: u32 }`, `DuplicateGroup { contact_ids }`,
  `Suggestion { contact_id, name, email, phone, formatted }`.
- `SOURCE_LOCAL` (`local`), `SOURCE_IMPORT` (`import`), `SOURCE_MACOS` (`macos`), `SOURCE_SYSTEM` (`system`).
- `ContactsError` — `Io(String)`, `Format(String)`, `System(String)`.

Book in memory (all targets, wasm32 included) — `ContactBook`:
`new`, `from_contacts`, `from_json`, `to_json`, `contacts`, `len`, `is_empty`, `get`, `sort`, `upsert`, `delete`,
`merge(incoming, overwrite_from_system) -> MergeResult`, `search`, `find_by_email`, `find_by_phone`,
`find_by_registered_user`, `display_name_for_email`, `email_suggestions(query, limit)`,
`phone_suggestions(query, limit)`, `address_field_suggestions(field, limit)`, `find_duplicates`,
`merge_duplicate_group`, `forgotten_system_ids`, `set_forgotten_system_ids`, `unforget_system_id`.
Helpers: `current_token(field)`, `complete_address_field(field, &Suggestion)`, `email_key(raw)`.

Store on disk (feature `fs`, not on wasm32) — `ContactsStore`:
`open(dir)`, `reload`, `dir`, `contacts_path`, `sync_settings_path`, `book`, `contacts`, `save`, `upsert`,
`delete`, `merge`, `import_file(bytes)`, `merge_duplicate_group`, `search`, `find_by_email`, `find_by_phone`,
`address_field_suggestions`, `find_duplicates`, `sync_enabled`, `set_sync_enabled`, `sync_from_system`,
`save_user_edit`, `add_to_system`. Also `write_atomic(path, bytes)`, `CONTACTS_FILE`, `SYNC_SETTINGS_FILE`.

Interchange (all targets):
`parse_vcard(&str)`, `export_vcard(&[Contact], VCardVersion::{V3, V4})`, `parse_csv(&str)`,
`export_csv(&[Contact], CsvFlavor::{Google, Outlook})`, `csv_rows`, `read_contacts_file(&[u8])`,
`decode_contacts_text`, `detect_contacts_format -> ContactFileFormat::{VCard, Csv}`, `normalize_birthday`,
`split_name`.

Text: `normalize_phone`, `phone_hash`, `phone_digits`, `fold_for_search`, `new_contact_id`.

System address book: trait `SystemAddressBook` (`source`, `list_contacts`, optional `can_write`, `update_card`,
`add_card`), `SystemContactCard` (`id`, `given_name`, `family_name`, `organization`, `emails`, `phones`;
`full_name`, `to_contact`, `applying`, `from_contact`), and `sync_from_system(&mut ContactBook, &dyn
SystemAddressBook)`, `save_user_edit`, `add_to_system`.

## Rules (same as the Mac)

- `normalize_phone`: `+` and the digits; 11 digits starting with `8` become `+7…`; fewer than 7 digits → empty.
  `phone_hash`: lower-case hex SHA-256 of the normalised number.
- `upsert`: replaces the contact with the same id or the same primary email.
- `merge`: matches by system card, then any shared email (case-insensitive), then any shared normalised number.
  A file import keeps existing values and appends new addresses and numbers; a system sync
  (`overwrite_from_system`) makes the card the truth for name, company, addresses, numbers, link and source while
  OFF42-only fields stay. `find_duplicates` groups contacts by the same keys.
- Deleting a contact never deletes its system card; the card id is remembered (`forgotten`) so a sync does not
  bring it back. System sync is off by default.
- Order: favourites first, then by name. Search and suggestions are case- and diacritic-insensitive; numbers
  also match by digits. Suggestions rank prefix of name/address, then a later word, then anywhere.

## Files

`<dir>/contacts.json` — JSON array of contacts with the Mac keys (`id`, `name`, `email`, `phone`, `company`,
`com42Slug`, `favorite`, `source`, `registeredUserId`, `username`, `isOnline`, `extraEmails`, `extraPhones`,
`note`, `systemID`) and the optional `givenName`, `middleName`, `familyName`, `dnccId`, `birthday`, `addresses`,
`photoMime`, `photoBase64`, `vcardExtras`. The required Mac keys are always written; empty optionals are left out;
`null` reads as empty. `<dir>/contacts-sync.json` — `{"enabled": bool, "forgotten": [card ids]}`. Both are
written through a temporary file and a rename. A file that cannot be parsed makes `open` fail; it is never
overwritten with an empty book.

vCard: reads 2.1 (quoted-printable in any charset, bare types), 3.0 and 4.0 — folded lines, escapes, groups,
`TYPE`/`PREF`, `N`, `FN`, `ORG`, `EMAIL`, `TEL` (`tel:` URIs), `ADR`, `BDAY` (incl. Apple's omitted year), `NOTE`,
`UID`, `PHOTO` (base64 or `data:` URI), `X-OFF42-COM42`, `X-DNCC-ID`; other properties (`X-…`, `URL`, `TITLE`, …)
are kept and written back. Writes 3.0 or 4.0 with CRLF, 75-octet folding on UTF-8 boundaries and escaping; `UID`
is the contact id (random when empty). Files: UTF-8 (BOM optional), UTF-16 with BOM, a vCard 2.1 `CHARSET`, else
Windows-1251. CSV: Google and Outlook layouts both ways (Mac columns plus birthday and first address).

## Features

- `fs` (default): `ContactsStore` and `write_atomic`. Not compiled on wasm32 even when enabled; the web keeps
  `ContactBook::to_json()` itself. `getrandom` uses Web Crypto on wasm32.

## Limits

- No platform system-book backend is included. Android implements `SystemAddressBook` over `ContactsContract` in
  the app. Windows has no simple public API for the People app (WinRT `ContactStore` needs package identity and a
  consent prompt) and Linux would need Evolution Data Server over D-Bus; both are out of scope, and vCard / CSV
  import and export is the fallback there.
- Phone and email types (home/work/cell) are not stored, as on the Mac; export writes the Mac defaults.
- Remote `PHOTO` URIs are kept as a vCard extra and never fetched.
- When the Mac app saves a `contacts.json`, it drops the fields it does not know (names parts, birthday,
  addresses, photo, Dannie ID, vCard extras).
- Outlook CSV birthdays in locale formats (`1/15/1990`) are not read; ISO and `YYYYMMDD` are.
- The store is not locked across processes: two apps saving at the same moment keep the last write (each write
  is atomic). Call `reload` when another OFF42 app may have changed the file.
