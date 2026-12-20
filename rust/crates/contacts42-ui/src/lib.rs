//! The shared OFF42 contacts pane of EML42 and COM42 on Windows and Linux.
//!
//! [`ContactsPane`] is not a whole app: the host app (EML42 ▸ View ▸ Contacts, COM42 ▸ Contacts tab) places its
//! list block, card blocks, dialog and menu items in its own `pane42::Screen` and forwards the events that
//! [`ContactsPane::handles`] claims. Every id the pane produces starts with `contacts:`.
//!
//! It keeps the behaviour of the Mac `SharedContacts` (list with search, card, New/Edit Contact, Import Contacts…,
//! vCard and CSV export, duplicate merge) on the shared `contacts.json` of `contacts42-core`. Nothing here touches
//! the network: address books are never uploaded. Windows and Linux have no system address book this crate can
//! use, so vCard and CSV files are how contacts move in and out.
use std::path::{Path, PathBuf};

use contacts42_core::{
    export_csv, export_vcard, normalize_birthday, phone_digits, read_contacts_file, split_name, write_atomic,
    Contact, ContactBook, ContactsStore, CsvFlavor, VCardVersion,
};
use pane42::{
    avatar_color, Avatar, Block, Button, ButtonStyle, Dialog, Effect, Event, Field, FileFilter, MenuItem, Row,
    TextInput, TextStyle,
};

#[cfg(test)]
mod tests;

/// Prefix of every id the pane uses.
pub const PREFIX: &str = "contacts:";
/// Row ids: `contacts:contact:<contact id>`.
pub const ROW_PREFIX: &str = "contacts:contact:";
/// The search field (`Event::Text`/`Event::Submit` with this id).
pub const SEARCH_ID: &str = "contacts:search";
/// Menu and button ids.
pub const NEW: &str = "contacts:new";
pub const IMPORT: &str = "contacts:import";
pub const EXPORT_VCARD: &str = "contacts:export-vcard";
pub const EXPORT_VCARD4: &str = "contacts:export-vcard4";
pub const EXPORT_CSV: &str = "contacts:export-csv";
pub const EXPORT_CSV_OUTLOOK: &str = "contacts:export-csv-outlook";
pub const MERGE_DUPLICATES: &str = "contacts:merge-duplicates";
pub const EDIT: &str = "contacts:edit";
pub const DELETE: &str = "contacts:delete";
pub const FAVORITE: &str = "contacts:favorite";
pub const COPY_ID: &str = "contacts:copy-id";
/// `contacts:mailto:<index>` / `contacts:tel:<index>`: write to / call the n-th address or number of the card.
pub const MAILTO_PREFIX: &str = "contacts:mailto:";
pub const TEL_PREFIX: &str = "contacts:tel:";
/// The New/Edit Contact dialog, its form, fields and buttons.
pub const EDITOR: &str = "contacts:editor";
pub const EDITOR_FORM: &str = "contacts:editor:form";
pub const EDITOR_SAVE: &str = "contacts:editor:save";
pub const EDITOR_CANCEL: &str = "contacts:editor:cancel";
pub const F_NAME: &str = "contacts:f:name";
pub const F_GIVEN: &str = "contacts:f:given";
pub const F_FAMILY: &str = "contacts:f:family";
pub const F_COMPANY: &str = "contacts:f:company";
pub const F_EMAILS: &str = "contacts:f:emails";
pub const F_PHONES: &str = "contacts:f:phones";
pub const F_BIRTHDAY: &str = "contacts:f:birthday";
pub const F_NOTE: &str = "contacts:f:note";
pub const F_FAVORITE: &str = "contacts:f:favorite";
/// `Event::Confirmed` requests.
const CONFIRM_DELETE: &str = "contacts:confirm-delete:";
const CONFIRM_MERGE: &str = "contacts:confirm-merge";

pub(crate) fn t(s: &str) -> String {
    suite42_app::localization::text(s)
}

/// Translates `s`, then fills its `%@` / `%d` placeholders with `args` in order.
pub(crate) fn tf(s: &str, args: &[String]) -> String {
    fill(&t(s), args)
}

/// A counted message (`one|other` English forms, see `localization::count_text`).
pub(crate) fn tc(s: &str, count: usize) -> String {
    suite42_app::localization::count_text(s, count)
}

fn fill(template: &str, args: &[String]) -> String {
    let mut out = String::new();
    let mut rest = template;
    let mut next = args.iter();
    while let Some(i) = rest.find('%') {
        let tail = &rest[i..];
        let width = if tail.starts_with("%@") || tail.starts_with("%d") {
            2
        } else if tail.starts_with("%1$@") || tail.starts_with("%2$@") || tail.starts_with("%1$d") || tail.starts_with("%2$d") {
            4
        } else {
            out.push_str(&rest[..=i]);
            rest = &rest[i + 1..];
            continue;
        };
        out.push_str(&rest[..i]);
        let arg = if width == 4 {
            let n = tail.as_bytes()[1] - b'1';
            args.get(n as usize)
        } else {
            next.next()
        };
        out.push_str(arg.map(String::as_str).unwrap_or(""));
        rest = &rest[i + width..];
    }
    out.push_str(rest);
    out
}

/// What the New/Edit Contact dialog holds while it is open.
#[derive(Clone, Debug, Default, PartialEq)]
struct Draft {
    /// The contact being edited; `None` for a new one.
    id: Option<String>,
    name: String,
    given: String,
    family: String,
    company: String,
    emails: String,
    phones: String,
    birthday: String,
    note: String,
    favorite: bool,
    error: String,
}

impl Draft {
    fn from_contact(c: &Contact) -> Draft {
        Draft {
            id: Some(c.id.clone()),
            name: c.name.clone(),
            given: c.given_name.clone(),
            family: c.family_name.clone(),
            company: c.company.clone(),
            emails: c.all_emails().join("\n"),
            phones: c.all_phones().join("\n"),
            birthday: c.birthday.clone(),
            note: c.note.clone(),
            favorite: c.favorite,
            error: String::new(),
        }
    }
}

/// Splits a field of addresses or numbers: one per line or separated by commas or semicolons.
fn split_values(text: &str) -> Vec<String> {
    text.split(['\n', ',', ';']).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

fn valid_email(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else { return false };
    !local.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !s.chars().any(|c| c.is_whitespace() || c == '<' || c == '>')
}

fn valid_phone(s: &str) -> bool {
    let digits = phone_digits(s).chars().count();
    digits >= 3 && s.chars().all(|c| c.is_ascii_digit() || " +-().".contains(c) || c == '/')
}

/// The shared contacts pane: one address book on disk plus the list, card and editor state.
pub struct ContactsPane {
    store: ContactsStore,
    query: String,
    selected: Option<String>,
    draft: Option<Draft>,
}

impl ContactsPane {
    /// Opens the shared address book in `dir` (`<OFF42 data>/Contacts`). A missing file is an empty book; a file that
    /// cannot be read is an error and is never overwritten.
    pub fn open(dir: &Path) -> Result<Self, String> {
        let store = ContactsStore::open(dir).map_err(|e| e.to_string())?;
        Ok(ContactsPane { store, query: String::new(), selected: None, draft: None })
    }

    /// The address book in memory.
    pub fn book(&self) -> &ContactBook {
        self.store.book()
    }

    /// The folder of `contacts.json`.
    pub fn dir(&self) -> &Path {
        self.store.dir()
    }

    /// Reads `contacts.json` again (another OFF42 app may have changed it). On a read error the book in memory stays.
    pub fn reload(&mut self) {
        if self.store.reload().is_ok() {
            if let Some(id) = &self.selected {
                if self.store.book().get(id).is_none() {
                    self.selected = None;
                }
            }
        }
    }

    /// The search text.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Filters the list (name, company, addresses, numbers, Dannie ID; case- and accent-insensitive).
    pub fn search(&mut self, query: &str) {
        self.query = query.to_string();
    }

    /// The search field for the host's top bar (`contacts:search`).
    pub fn search_input(&self) -> TextInput {
        TextInput::new(SEARCH_ID, self.query.clone(), t("Search contacts"))
    }

    /// The contacts shown in the list (all, or those matching the search).
    pub fn visible(&self) -> Vec<Contact> {
        self.store.book().search(&self.query)
    }

    /// The contact shown on the card.
    pub fn selected(&self) -> Option<&Contact> {
        self.selected.as_deref().and_then(|id| self.store.book().get(id))
    }

    /// Shows a contact on the card (`None` clears the card).
    pub fn select(&mut self, id: Option<&str>) {
        self.selected = id.filter(|id| self.store.book().get(id).is_some()).map(str::to_string);
    }

    /// The contact list. Rows: avatar initials, name, primary address or number, a star for favourites.
    /// Choosing a row sends `Event::Select { list: list_id, id: "contacts:contact:<id>" }`.
    pub fn list_block(&self, list_id: &str) -> Block {
        let selected = self.selected.as_deref();
        let rows = self
            .visible()
            .iter()
            .map(|c| {
                let name = c.display_name();
                let mut initials = c.initials();
                if initials.trim().is_empty() {
                    initials = pane42::initials(&name);
                }
                let mut row = Row::new(format!("{ROW_PREFIX}{}", c.id), name.clone());
                row.avatar = Some(Avatar { initials, color: avatar_color(&name), online: c.is_online == Some(true) });
                row.subtitle = if c.email.is_empty() { c.phone.clone() } else { c.email.clone() };
                if row.subtitle == name {
                    row.subtitle = if c.company == name { String::new() } else { c.company.clone() };
                }
                if c.is_registered_in_com42() {
                    row.trailing = "COM42".into();
                }
                if c.favorite {
                    row.marks.push("star".into());
                }
                row.selected = selected == Some(c.id.as_str());
                row
            })
            .collect();
        let empty = if self.store.book().is_empty() {
            t("No contacts yet")
        } else {
            t("No contacts match the search")
        };
        Block::List { id: list_id.to_string(), rows, empty }
    }

    /// The card of the chosen contact, or an empty state with New Contact….
    pub fn detail_blocks(&self) -> Vec<Block> {
        let Some(c) = self.selected() else {
            let (title, text) = if self.store.book().is_empty() {
                (t("No contacts yet"), t("Contacts are shared with EML42, COM42 and CAL42."))
            } else {
                (t("Contacts"), t("One address book for EML42, COM42 and CAL42."))
            };
            return vec![Block::Empty {
                icon: "person".into(),
                title,
                text,
                button: Some(Button::primary(NEW, t("New Contact…"), "plus")),
            }];
        };
        let name = c.display_name();
        let emails = c.all_emails();
        let phones = c.all_phones();
        let mut actions = Vec::new();
        if !emails.is_empty() {
            actions.push(Button::primary(&format!("{MAILTO_PREFIX}0"), t("Write"), "envelope"));
        }
        if !phones.is_empty() {
            actions.push(Button::new(&format!("{TEL_PREFIX}0"), t("Call")).with_icon("phone"));
        }
        let star = if c.favorite { t("Remove from Favourites") } else { t("Add to Favourites") };
        actions.push(Button::icon(FAVORITE, star, "star").on(c.favorite));
        actions.push(Button::icon(EDIT, t("Edit Contact…"), "pen"));
        let mut subtitle = c.company.clone();
        let parts = c.name_from_parts();
        if subtitle.is_empty() && !parts.is_empty() && parts != name {
            subtitle = parts;
        }
        let mut initials = c.initials();
        if initials.trim().is_empty() {
            initials = pane42::initials(&name);
        }
        let mut blocks = vec![
            Block::Person {
                avatar: Avatar { initials, color: avatar_color(&name), online: c.is_online == Some(true) },
                title: name,
                subtitle,
                actions,
            },
            Block::Divider,
        ];
        if !emails.is_empty() {
            blocks.push(Block::label(t("Email")));
            let buttons = emails
                .iter()
                .enumerate()
                .map(|(i, e)| Button::new(&format!("{MAILTO_PREFIX}{i}"), e.clone()).with_icon("envelope").style(ButtonStyle::Plain))
                .collect();
            blocks.push(Block::buttons(buttons));
        }
        if !phones.is_empty() {
            blocks.push(Block::label(t("Phone")));
            let buttons = phones
                .iter()
                .enumerate()
                .map(|(i, p)| Button::new(&format!("{TEL_PREFIX}{i}"), p.clone()).with_icon("phone").style(ButtonStyle::Plain))
                .collect();
            blocks.push(Block::buttons(buttons));
        }
        if !c.birthday.is_empty() {
            blocks.push(Block::label(t("Birthday")));
            blocks.push(Block::text(c.birthday.clone()));
        }
        let addresses: Vec<String> = c.addresses.iter().filter(|a| !a.is_empty()).map(|a| a.one_line()).collect();
        if !addresses.is_empty() {
            blocks.push(Block::label(t("Address")));
            blocks.extend(addresses.into_iter().map(Block::text));
        }
        if !c.note.trim().is_empty() {
            blocks.push(Block::label(t("Note")));
            blocks.push(Block::text(c.note.clone()));
        }
        if !c.dncc_id.is_empty() {
            blocks.push(Block::label(t("Dannie ID")));
            blocks.push(Block::Text { text: c.dncc_id.clone(), style: TextStyle::Mono });
            blocks.push(Block::buttons(vec![Button::new(COPY_ID, t("Copy ID")).with_icon("copy").style(ButtonStyle::Plain)]));
        }
        blocks.push(Block::Divider);
        blocks.push(Block::buttons(vec![
            Button::new(EDIT, t("Edit Contact…")).with_icon("pen"),
            Button::new(DELETE, t("Delete Contact…")).with_icon("trash").style(ButtonStyle::Danger),
        ]));
        blocks
    }

    /// The New/Edit Contact dialog while it is open.
    pub fn dialog(&self) -> Option<Dialog> {
        let d = self.draft.as_ref()?;
        let title = if d.id.is_some() { t("Edit Contact") } else { t("New Contact") };
        let mut blocks = vec![
            Block::secondary(t("The contact appears in EML42, COM42 and CAL42.")),
            Block::Form {
                id: EDITOR_FORM.into(),
                fields: vec![
                    Field::text(F_NAME, t("Name"), d.name.clone()),
                    Field::text(F_GIVEN, t("First name"), d.given.clone()),
                    Field::text(F_FAMILY, t("Last name"), d.family.clone()),
                    Field::text(F_COMPANY, t("Company"), d.company.clone()),
                    Field::multiline(F_EMAILS, t("Email"), d.emails.clone())
                        .placeholder(t("One per line or separated by commas")),
                    Field::multiline(F_PHONES, t("Phone"), d.phones.clone())
                        .placeholder(t("One per line or separated by commas")),
                    Field::text(F_BIRTHDAY, t("Birthday"), d.birthday.clone()).placeholder("YYYY-MM-DD"),
                    Field::multiline(F_NOTE, t("Note"), d.note.clone()),
                    Field::toggle(F_FAVORITE, t("Favourite"), d.favorite),
                ],
            },
        ];
        if !d.error.is_empty() {
            blocks.push(Block::Text { text: d.error.clone(), style: TextStyle::Error });
        }
        Some(Dialog {
            id: EDITOR.into(),
            title,
            blocks,
            buttons: vec![
                Button::new(EDITOR_CANCEL, t("Cancel")),
                Button::primary(EDITOR_SAVE, t("Save"), "check"),
            ],
            width: 460,
        })
    }

    /// Items for the host's menu (File or Contacts): New Contact…, Import Contacts…, the exports, Merge Duplicates.
    pub fn menu_items(&self) -> Vec<MenuItem> {
        let any = !self.store.book().is_empty();
        vec![
            MenuItem::new(NEW, t("New Contact…")),
            MenuItem::new(IMPORT, t("Import Contacts…")).separated(),
            MenuItem::new(EXPORT_VCARD, t("Export vCard…")).enabled(any),
            MenuItem::new(EXPORT_VCARD4, t("Export vCard 4.0…")).enabled(any),
            MenuItem::new(EXPORT_CSV, t("Export CSV…")).enabled(any),
            MenuItem::new(EXPORT_CSV_OUTLOOK, t("Export CSV for Outlook…")).enabled(any),
            MenuItem::new(MERGE_DUPLICATES, t("Merge Duplicates")).enabled(self.store.book().len() > 1).separated(),
        ]
    }

    /// Whether `event` belongs to the pane (ids, requests and rows starting with `contacts:`).
    pub fn handles(&self, event: &Event) -> bool {
        let ours = |s: &str| s.starts_with(PREFIX);
        match event {
            Event::Click(id) | Event::Submit(id) => ours(id),
            Event::Select { id, .. } | Event::Activate { id, .. } => id.starts_with(ROW_PREFIX),
            Event::Text { id, .. } | Event::Toggle { id, .. } | Event::Segment { id, .. } | Event::Value { id, .. } => {
                ours(id)
            }
            Event::Picked { request, .. } | Event::Confirmed { request, .. } => ours(request),
            _ => false,
        }
    }

    /// Reacts to an event the pane [`handles`](Self::handles); others are ignored.
    pub fn event(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Click(id) => self.click(&id),
            Event::Select { id, .. } | Event::Activate { id, .. } => {
                if let Some(cid) = id.strip_prefix(ROW_PREFIX) {
                    self.select(Some(cid));
                }
                Vec::new()
            }
            Event::Text { id, value } => {
                if id == SEARCH_ID {
                    self.search(&value);
                } else if let Some(d) = self.draft.as_mut() {
                    let slot = match id.as_str() {
                        F_NAME => &mut d.name,
                        F_GIVEN => &mut d.given,
                        F_FAMILY => &mut d.family,
                        F_COMPANY => &mut d.company,
                        F_EMAILS => &mut d.emails,
                        F_PHONES => &mut d.phones,
                        F_BIRTHDAY => &mut d.birthday,
                        F_NOTE => &mut d.note,
                        _ => return Vec::new(),
                    };
                    *slot = value;
                }
                Vec::new()
            }
            Event::Value { id, value } if id == F_BIRTHDAY => {
                if let Some(d) = self.draft.as_mut() {
                    d.birthday = value;
                }
                Vec::new()
            }
            Event::Toggle { id, value } if id == F_FAVORITE => {
                if let Some(d) = self.draft.as_mut() {
                    d.favorite = value;
                }
                Vec::new()
            }
            Event::Submit(id) if id == SEARCH_ID => {
                // Enter in the search shows the first match.
                let first = self.visible().first().map(|c| c.id.clone());
                if first.is_some() {
                    self.selected = first;
                }
                Vec::new()
            }
            Event::Picked { request, paths } => self.picked(&request, paths),
            Event::Confirmed { request, ok } => self.confirmed(&request, ok),
            _ => Vec::new(),
        }
    }

    /// Address suggestions for a To/Cc field ("Name <email>"), best first.
    pub fn email_suggestions(&self, text: &str, limit: usize) -> Vec<String> {
        self.store.book().email_suggestions(text, limit).into_iter().map(|s| s.formatted).collect()
    }

    /// The name of the contact with this address, if any.
    pub fn display_name_for_email(&self, email: &str) -> Option<String> {
        self.store.book().display_name_for_email(email)
    }

    /// Opens the New Contact dialog, optionally filled (EML42 ▸ Add Sender to Contacts).
    pub fn new_contact(&mut self, name: &str, email: &str) {
        self.draft = Some(Draft { name: name.trim().into(), emails: email.trim().into(), ..Default::default() });
    }

    /// Imports `.vcf` / `.csv` files (dropped on the window or given on the command line).
    pub fn import_paths(&mut self, paths: &[PathBuf]) -> Vec<Effect> {
        let mut found = Vec::new();
        let mut unreadable = Vec::new();
        for p in paths {
            match std::fs::read(p) {
                Ok(bytes) => found.extend(read_contacts_file(&bytes)),
                Err(_) => unreadable.push(p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            }
        }
        let mut effects: Vec<Effect> =
            unreadable.iter().map(|n| Effect::error(tf("Couldn't read %@", std::slice::from_ref(n)))).collect();
        if found.is_empty() {
            if unreadable.len() < paths.len() {
                effects.push(Effect::error(t("No contacts found in the file")));
            }
            return effects;
        }
        match self.store.merge(found, false) {
            Ok(r) => {
                if self.selected.is_none() {
                    self.selected = self.store.book().contacts().first().map(|c| c.id.clone());
                }
                effects.push(Effect::toast(tf(
                    "Contacts imported: %d new, %d updated",
                    &[r.added.to_string(), r.updated.to_string()],
                )));
            }
            Err(e) => effects.push(Effect::error(tf("Couldn't save contacts: %@", &[e.to_string()]))),
        }
        effects
    }

    fn click(&mut self, id: &str) -> Vec<Effect> {
        match id {
            NEW => {
                self.draft = Some(Draft::default());
                Vec::new()
            }
            EDIT => {
                self.draft = self.selected().map(Draft::from_contact);
                Vec::new()
            }
            EDITOR_CANCEL => {
                self.draft = None;
                Vec::new()
            }
            EDITOR_SAVE => self.save_draft(),
            DELETE => match self.selected() {
                Some(c) => vec![Effect::Confirm {
                    request: format!("{CONFIRM_DELETE}{}", c.id),
                    title: tf("Delete %@?", &[c.display_name()]),
                    text: t("The contact is removed from EML42, COM42 and CAL42."),
                    ok: t("Delete"),
                    cancel: t("Cancel"),
                    danger: true,
                }],
                None => Vec::new(),
            },
            FAVORITE => {
                let Some(mut c) = self.selected().cloned() else { return Vec::new() };
                c.favorite = !c.favorite;
                self.save_contact(c)
            }
            COPY_ID => match self.selected() {
                Some(c) if !c.dncc_id.is_empty() => vec![
                    Effect::CopyText(c.dncc_id.clone()),
                    Effect::toast(tf("ID copied: %@", std::slice::from_ref(&c.dncc_id))),
                ],
                _ => Vec::new(),
            },
            IMPORT => vec![Effect::PickOpen {
                request: IMPORT.into(),
                title: t("Import Contacts"),
                filters: vec![
                    FileFilter::new(t("Contacts (vCard, CSV)"), &["vcf", "vcard", "csv"]),
                    FileFilter::new("vCard", &["vcf", "vcard"]),
                    FileFilter::new("CSV", &["csv"]),
                ],
                multiple: true,
            }],
            EXPORT_VCARD | EXPORT_VCARD4 | EXPORT_CSV | EXPORT_CSV_OUTLOOK => {
                if self.store.book().is_empty() {
                    return vec![Effect::error(t("No contacts to export"))];
                }
                let csv = id == EXPORT_CSV || id == EXPORT_CSV_OUTLOOK;
                let (name, filter) = if csv {
                    (format!("{}.csv", t("Contacts")), FileFilter::new("CSV", &["csv"]))
                } else {
                    (format!("{}.vcf", t("Contacts")), FileFilter::new("vCard", &["vcf"]))
                };
                vec![Effect::PickSave { request: id.into(), title: t("Export Contacts"), name, filters: vec![filter] }]
            }
            MERGE_DUPLICATES => {
                let groups = self.store.find_duplicates();
                if groups.is_empty() {
                    return vec![Effect::toast(t("No duplicate contacts found"))];
                }
                let contacts: usize = groups.iter().map(|g| g.contact_ids.len()).sum();
                vec![Effect::Confirm {
                    request: CONFIRM_MERGE.into(),
                    title: t("Merge Duplicates?"),
                    text: tc(
                        "%d contact shares an email address or phone number with another; each group becomes one contact.|%d contacts share an email address or phone number; each group becomes one contact.",
                        contacts,
                    ),
                    ok: t("Merge"),
                    cancel: t("Cancel"),
                    danger: false,
                }]
            }
            _ => {
                if let Some(i) = id.strip_prefix(MAILTO_PREFIX).and_then(|i| i.parse::<usize>().ok()) {
                    if let Some(e) = self.selected().and_then(|c| c.all_emails().get(i).cloned()) {
                        return vec![Effect::OpenUrl(format!("mailto:{e}"))];
                    }
                } else if let Some(i) = id.strip_prefix(TEL_PREFIX).and_then(|i| i.parse::<usize>().ok()) {
                    if let Some(p) = self.selected().and_then(|c| c.all_phones().get(i).cloned()) {
                        let dial: String = p.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect();
                        return vec![Effect::OpenUrl(format!("tel:{dial}"))];
                    }
                }
                Vec::new()
            }
        }
    }

    fn save_contact(&mut self, contact: Contact) -> Vec<Effect> {
        match self.store.upsert(contact) {
            Ok(()) => Vec::new(),
            Err(e) => vec![Effect::error(tf("Couldn't save contacts: %@", &[e.to_string()]))],
        }
    }

    /// Checks the dialog and saves it; an error stays in the dialog.
    fn save_draft(&mut self) -> Vec<Effect> {
        let Some(d) = self.draft.clone() else { return Vec::new() };
        let error = |pane: &mut Self, text: String| {
            if let Some(d) = pane.draft.as_mut() {
                d.error = text;
            }
            Vec::new()
        };
        let emails = split_values(&d.emails);
        let phones = split_values(&d.phones);
        let (name, given, family, company) = (d.name.trim(), d.given.trim(), d.family.trim(), d.company.trim());
        if name.is_empty() && given.is_empty() && family.is_empty() && company.is_empty() && emails.is_empty() && phones.is_empty() {
            return error(self, t("Enter a name, an email address or a phone number."));
        }
        if let Some(bad) = emails.iter().find(|e| !valid_email(e)) {
            return error(self, tf("“%@” is not a valid email address.", std::slice::from_ref(bad)));
        }
        if let Some(bad) = phones.iter().find(|p| !valid_phone(p)) {
            return error(self, tf("“%@” is not a valid phone number.", std::slice::from_ref(bad)));
        }
        let birthday = if d.birthday.trim().is_empty() { String::new() } else { normalize_birthday(&d.birthday) };
        if !d.birthday.trim().is_empty() && birthday.is_empty() {
            return error(self, t("Enter the birthday as YYYY-MM-DD, or --MM-DD without a year."));
        }
        if let Some(first) = emails.first() {
            let lower = first.to_lowercase();
            if let Some(other) =
                self.store.contacts().iter().find(|o| Some(&o.id) != d.id.as_ref() && o.email.to_lowercase() == lower)
            {
                return error(self, tf("%@ already belongs to %@.", &[first.clone(), other.display_name()]));
            }
        }
        let existing = d.id.as_deref().and_then(|id| self.store.book().get(id)).cloned();
        let mut c = existing.clone().unwrap_or_else(|| Contact::new(""));
        c.name = name.to_string();
        c.given_name = given.to_string();
        c.family_name = family.to_string();
        if let Some(old) = &existing {
            // A renamed contact whose name parts were left alone gets parts that match the new name.
            let parts_untouched = old.given_name == c.given_name && old.family_name == c.family_name;
            let had_parts = !old.given_name.is_empty() || !old.family_name.is_empty();
            if parts_untouched && had_parts && old.name.trim() != c.name && !c.name.is_empty() {
                let (g, f) = split_name(&c.name);
                c.given_name = g;
                c.family_name = f;
                c.middle_name.clear();
            }
        }
        if c.name.is_empty() {
            c.name = c.name_from_parts();
        }
        c.company = company.to_string();
        c.set_all_emails(emails);
        c.set_all_phones(phones);
        c.birthday = birthday;
        c.note = d.note.trim().to_string();
        c.favorite = d.favorite;
        let id = c.id.clone();
        match self.store.upsert(c) {
            Ok(()) => {
                self.draft = None;
                self.selected = Some(id);
                // A new contact hidden by the search would vanish from the list: clear the search.
                if !self.visible().iter().any(|v| Some(&v.id) == self.selected.as_ref()) {
                    self.query.clear();
                }
                Vec::new()
            }
            Err(e) => error(self, tf("Couldn't save contacts: %@", &[e.to_string()])),
        }
    }

    fn picked(&mut self, request: &str, paths: Vec<PathBuf>) -> Vec<Effect> {
        if paths.is_empty() {
            return Vec::new();
        }
        if request == IMPORT {
            return self.import_paths(&paths);
        }
        let (ext, text) = match request {
            EXPORT_VCARD => ("vcf", export_vcard(self.store.contacts(), VCardVersion::V3)),
            EXPORT_VCARD4 => ("vcf", export_vcard(self.store.contacts(), VCardVersion::V4)),
            EXPORT_CSV => ("csv", export_csv(self.store.contacts(), CsvFlavor::Google)),
            EXPORT_CSV_OUTLOOK => ("csv", export_csv(self.store.contacts(), CsvFlavor::Outlook)),
            _ => return Vec::new(),
        };
        let mut path = paths[0].clone();
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
            let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
            name.push(format!(".{ext}"));
            path.set_file_name(name);
        }
        let shown = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match write_atomic(&path, text.as_bytes()) {
            Ok(()) => vec![Effect::toast(tc(
                "%d contact exported to %@|%d contacts exported to %@",
                self.store.contacts().len(),
            )
            .replace("%@", &shown))],
            Err(e) => vec![Effect::error(tf("Couldn't save %@: %@", &[shown, e.to_string()]))],
        }
    }

    fn confirmed(&mut self, request: &str, ok: bool) -> Vec<Effect> {
        if !ok {
            return Vec::new();
        }
        if let Some(id) = request.strip_prefix(CONFIRM_DELETE) {
            let next = {
                let visible = self.visible();
                let i = visible.iter().position(|c| c.id == id);
                i.and_then(|i| visible.get(i + 1).or_else(|| i.checked_sub(1).and_then(|j| visible.get(j))))
                    .map(|c| c.id.clone())
            };
            return match self.store.delete(id) {
                Ok(_) => {
                    if self.selected.as_deref() == Some(id) {
                        self.selected = next;
                    }
                    Vec::new()
                }
                Err(e) => vec![Effect::error(tf("Couldn't save contacts: %@", &[e.to_string()]))],
            };
        }
        if request == CONFIRM_MERGE {
            let groups = self.store.find_duplicates();
            let mut merged = 0;
            for g in &groups {
                match self.store.merge_duplicate_group(g) {
                    Ok(Some(kept)) => {
                        merged += 1;
                        if self.selected.as_ref().is_some_and(|s| g.contact_ids.contains(s)) {
                            self.selected = Some(kept);
                        }
                    }
                    Ok(None) => {}
                    Err(e) => return vec![Effect::error(tf("Couldn't save contacts: %@", &[e.to_string()]))],
                }
            }
            return vec![Effect::toast(tc("Merged %d group of duplicates|Merged %d groups of duplicates", merged))];
        }
        Vec::new()
    }
}
