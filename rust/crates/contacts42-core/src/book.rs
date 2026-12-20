//! The address book in memory: upsert, delete, merge, search, lookups, autocomplete and duplicates.
//! Available on every target (the browser keeps the JSON itself; desktop and mobile use `ContactsStore`).

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::model::{Contact, DuplicateGroup, MergeResult, Suggestion};
use crate::text::{fold_for_search, normalize_phone, phone_digits};

/// An address book held in memory, in the Mac order (favourites first, then by name).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContactBook {
    contacts: Vec<Contact>,
    /// System cards whose OFF42 copy was deleted: a system sync does not bring them back.
    forgotten_system_ids: Vec<String>,
}

/// The address part of `Name <addr>` or a bare address, trimmed and lower-cased.
pub fn email_key(raw: &str) -> String {
    let t = raw.trim();
    let addr = match (t.rfind('<'), t.rfind('>')) {
        (Some(a), Some(b)) if a < b => &t[a + 1..b],
        _ => t,
    };
    let addr = addr.trim();
    let addr = if addr.len() >= 7 && addr[..7].eq_ignore_ascii_case("mailto:") {
        &addr[7..]
    } else {
        addr
    };
    addr.trim().to_lowercase()
}

fn order(a: &Contact, b: &Contact) -> Ordering {
    if a.favorite != b.favorite {
        return if a.favorite {
            Ordering::Less
        } else {
            Ordering::Greater
        };
    }
    fold_for_search(&a.name)
        .cmp(&fold_for_search(&b.name))
        .then_with(|| a.name.cmp(&b.name))
}

/// File-import merge of `c` into `e` (Mac non-overwrite branch plus the fields beyond the Mac model).
fn absorb(e: &mut Contact, c: &Contact) {
    if e.name.is_empty() || e.name == e.email {
        e.name = c.name.clone();
    }
    if e.company.is_empty() {
        e.company = c.company.clone();
    }
    let mut emails = e.all_emails();
    emails.extend(c.all_emails());
    e.set_all_emails(emails);
    let mut phones = e.all_phones();
    phones.extend(c.all_phones());
    e.set_all_phones(phones);
    if e.note.is_empty() && !c.note.is_empty() {
        e.note = c.note.clone();
    }
    if e.system_id.is_empty() && !c.system_id.is_empty() {
        e.system_id = c.system_id.clone();
        e.source = c.source.clone();
    }
    if e.com42_slug.is_empty() {
        e.com42_slug = c.com42_slug.clone();
    }
    // Fields beyond the Mac model: fill what is empty, add new addresses.
    if e.given_name.is_empty() && e.middle_name.is_empty() && e.family_name.is_empty() {
        e.given_name = c.given_name.clone();
        e.middle_name = c.middle_name.clone();
        e.family_name = c.family_name.clone();
    }
    if e.dncc_id.is_empty() {
        e.dncc_id = c.dncc_id.clone();
    }
    if e.birthday.is_empty() {
        e.birthday = c.birthday.clone();
    }
    if e.photo_base64.is_empty() && !c.photo_base64.is_empty() {
        e.photo_base64 = c.photo_base64.clone();
        e.photo_mime = c.photo_mime.clone();
    }
    for a in &c.addresses {
        if !a.is_empty() && !e.addresses.iter().any(|x| x.one_line() == a.one_line()) {
            e.addresses.push(a.clone());
        }
    }
    for x in &c.vcard_extras {
        if !e.vcard_extras.contains(x) {
            e.vcard_extras.push(x.clone());
        }
    }
}

impl ContactBook {
    /// An empty book.
    pub fn new() -> ContactBook {
        ContactBook::default()
    }

    /// A book of these contacts, sorted.
    pub fn from_contacts(contacts: Vec<Contact>) -> ContactBook {
        let mut b = ContactBook {
            contacts,
            forgotten_system_ids: Vec::new(),
        };
        b.sort();
        b
    }

    /// Reads a `contacts.json` document (a JSON array of contacts, Mac format).
    pub fn from_json(json: &str) -> Result<ContactBook, crate::ContactsError> {
        let t = json.trim_start_matches('\u{feff}');
        if t.trim().is_empty() {
            return Ok(ContactBook::new());
        }
        let list: Vec<Contact> =
            serde_json::from_str(t).map_err(|e| crate::ContactsError::Format(e.to_string()))?;
        Ok(ContactBook::from_contacts(list))
    }

    /// The `contacts.json` document (pretty-printed JSON array; every key the Mac requires is present).
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(&self.contacts).unwrap_or_else(|_| "[]".to_string())
    }

    /// All contacts, sorted.
    pub fn contacts(&self) -> &[Contact] {
        &self.contacts
    }

    /// Number of contacts.
    pub fn len(&self) -> usize {
        self.contacts.len()
    }

    /// True when there are no contacts.
    pub fn is_empty(&self) -> bool {
        self.contacts.is_empty()
    }

    /// The contact with this id.
    pub fn get(&self, id: &str) -> Option<&Contact> {
        self.contacts.iter().find(|c| c.id == id)
    }

    /// System card ids that a sync must not import again.
    pub fn forgotten_system_ids(&self) -> &[String] {
        &self.forgotten_system_ids
    }

    /// Replaces the forgotten system card ids (read from `contacts-sync.json`).
    pub fn set_forgotten_system_ids(&mut self, ids: Vec<String>) {
        self.forgotten_system_ids = ids;
    }

    /// Lets a deleted system card be imported again.
    pub fn unforget_system_id(&mut self, system_id: &str) {
        self.forgotten_system_ids.retain(|s| s != system_id);
    }

    /// Re-sorts: favourites first, then by name (case- and accent-insensitive).
    pub fn sort(&mut self) {
        self.contacts.sort_by(order);
    }

    /// Mac `upsert`: replaces the contact with the same id or the same primary email, else adds it.
    /// An empty id is replaced by a new random one.
    pub fn upsert(&mut self, contact: Contact) {
        let mut c = contact;
        if c.id.trim().is_empty() {
            c.id = crate::new_contact_id();
        }
        let em = c.email.trim().to_lowercase();
        let idx = self
            .contacts
            .iter()
            .position(|o| o.id == c.id || (!em.is_empty() && o.email.to_lowercase() == em));
        match idx {
            Some(i) => self.contacts[i] = c,
            None => self.contacts.push(c),
        }
        self.sort();
    }

    /// Removes a contact. Its system card (if any) is remembered so a later system sync does not re-import it;
    /// the system card itself is never deleted. Returns the removed contact.
    pub fn delete(&mut self, id: &str) -> Option<Contact> {
        let i = self.contacts.iter().position(|c| c.id == id)?;
        let removed = self.contacts.remove(i);
        if !removed.system_id.is_empty() && !self.forgotten_system_ids.contains(&removed.system_id)
        {
            self.forgotten_system_ids.push(removed.system_id.clone());
        }
        Some(removed)
    }

    fn match_index(&self, c: &Contact) -> Option<usize> {
        if !c.system_id.is_empty() {
            if let Some(i) = self
                .contacts
                .iter()
                .position(|o| o.system_id == c.system_id)
            {
                return Some(i);
            }
        }
        let emails: HashSet<String> = c.all_emails().iter().map(|e| e.to_lowercase()).collect();
        if let Some(i) = self.contacts.iter().position(|o| {
            o.all_emails()
                .iter()
                .any(|e| emails.contains(&e.to_lowercase()))
        }) {
            return Some(i);
        }
        let phones: HashSet<String> = c
            .all_phones()
            .iter()
            .map(|p| normalize_phone(p))
            .filter(|p| !p.is_empty())
            .collect();
        self.contacts.iter().position(|o| {
            o.all_phones()
                .iter()
                .any(|p| phones.contains(&normalize_phone(p)))
        })
    }

    /// Mac `merge(_:overwriteFromSystem:)`. Each incoming contact is matched to an existing one by system card,
    /// then any shared email (case-insensitive), then any shared normalised number.
    ///
    /// * No match: added (a clashing id is replaced by a new one).
    /// * `overwrite_from_system == false` (file import): existing values are kept, empty ones filled, new
    ///   addresses and numbers appended.
    /// * `overwrite_from_system == true` (system sync): the card is the truth for name, company, addresses,
    ///   numbers, link and source; OFF42-only fields (favourite, COM42 link, note…) stay.
    pub fn merge(&mut self, incoming: Vec<Contact>, overwrite_from_system: bool) -> MergeResult {
        let mut r = MergeResult::default();
        for c in incoming {
            let Some(i) = self.match_index(&c) else {
                let mut n = c;
                if n.id.trim().is_empty() || self.contacts.iter().any(|o| o.id == n.id) {
                    n.id = crate::new_contact_id();
                }
                self.contacts.push(n);
                r.added += 1;
                continue;
            };
            let before = self.contacts[i].clone();
            let mut e = before.clone();
            if overwrite_from_system {
                if !c.name.is_empty() {
                    e.name = c.name.clone();
                }
                e.company = c.company.clone();
                e.set_all_emails(c.all_emails());
                e.set_all_phones(c.all_phones());
                e.system_id = c.system_id.clone();
                e.source = c.source.clone();
                if !c.given_name.is_empty() || !c.family_name.is_empty() {
                    e.given_name = c.given_name.clone();
                    e.middle_name = c.middle_name.clone();
                    e.family_name = c.family_name.clone();
                }
            } else {
                absorb(&mut e, &c);
            }
            if e != before {
                self.contacts[i] = e;
                r.updated += 1;
            }
        }
        if r.added + r.updated > 0 {
            self.sort();
        }
        r
    }

    /// Contacts whose name, any email, any number, organisation or Dannie ID contains the query
    /// (case- and diacritic-insensitive; numbers also match by digits). An empty query returns everything.
    pub fn search(&self, query: &str) -> Vec<Contact> {
        let q = fold_for_search(query.trim());
        if q.is_empty() {
            return self.contacts.clone();
        }
        let qd = phone_digits(query);
        let phone_like = qd.chars().count() >= 3
            && query
                .chars()
                .all(|c| c.is_numeric() || " +-().".contains(c));
        self.contacts
            .iter()
            .filter(|c| {
                let text = [
                    &c.name,
                    &c.company,
                    &c.dncc_id,
                    &c.given_name,
                    &c.family_name,
                ]
                .iter()
                .any(|s| fold_for_search(s).contains(&q));
                text || c
                    .all_emails()
                    .iter()
                    .any(|e| fold_for_search(e).contains(&q))
                    || c.all_phones().iter().any(|p| {
                        p.to_lowercase().contains(&q)
                            || (phone_like && phone_digits(p).contains(&qd))
                    })
            })
            .cloned()
            .collect()
    }

    /// The contact with this address among all its emails (`Name <addr>` and `mailto:` are accepted).
    pub fn find_by_email(&self, email: &str) -> Option<&Contact> {
        let k = email_key(email);
        if k.is_empty() {
            return None;
        }
        self.contacts
            .iter()
            .find(|c| c.all_emails().iter().any(|e| e.to_lowercase() == k))
    }

    /// The contact with this number among all its numbers, compared in the Mac normalised form.
    pub fn find_by_phone(&self, phone: &str) -> Option<&Contact> {
        let k = normalize_phone(phone);
        if k.is_empty() {
            return None;
        }
        self.contacts
            .iter()
            .find(|c| c.all_phones().iter().any(|p| normalize_phone(p) == k))
    }

    /// The contact matched to a COM42 user id (filled by COM42's on-device matching).
    pub fn find_by_registered_user(&self, user_id: &str) -> Option<&Contact> {
        if user_id.is_empty() {
            return None;
        }
        self.contacts
            .iter()
            .find(|c| c.registered_user_id == user_id)
    }

    /// The name to show for a mail sender or recipient, when the address is in the book.
    pub fn display_name_for_email(&self, email: &str) -> Option<String> {
        self.find_by_email(email)
            .map(|c| c.display_name())
            .filter(|n| !n.is_empty())
    }

    /// Address suggestions for what is typed, best first, up to `limit`.
    ///
    /// Rank: name or address starting with the query, then a later word of the name starting with it, then the
    /// query anywhere; favourites first within a rank, then book order. One suggestion per address.
    pub fn email_suggestions(&self, query: &str, limit: usize) -> Vec<Suggestion> {
        self.ranked(query, limit, &HashSet::new(), false)
    }

    /// Number suggestions (for a dialer or chat picker), ranked like `email_suggestions`; digits match numbers.
    pub fn phone_suggestions(&self, query: &str, limit: usize) -> Vec<Suggestion> {
        self.ranked(query, limit, &HashSet::new(), true)
    }

    /// Suggestions for a To/Cc field: the query is the text after the last comma; addresses already in the
    /// field are left out.
    pub fn address_field_suggestions(&self, field: &str, limit: usize) -> Vec<Suggestion> {
        let present: HashSet<String> = field
            .to_lowercase()
            .split(|c: char| ",<> ;".contains(c))
            .filter(|s| s.contains('@'))
            .map(str::to_string)
            .collect();
        self.ranked(&current_token(field), limit, &present, false)
    }

    fn ranked(
        &self,
        query: &str,
        limit: usize,
        exclude: &HashSet<String>,
        phones: bool,
    ) -> Vec<Suggestion> {
        let q = fold_for_search(query.trim());
        if q.is_empty() || limit == 0 {
            return Vec::new();
        }
        let qd = phone_digits(query);
        let rank_text = |s: &str| -> Option<u8> {
            let f = fold_for_search(s);
            if f.starts_with(&q) {
                Some(0)
            } else if f
                .split(|c: char| !c.is_alphanumeric())
                .skip(1)
                .any(|w| w.starts_with(&q))
            {
                Some(1)
            } else if f.contains(&q) {
                Some(2)
            } else {
                None
            }
        };
        let mut found: Vec<(u8, bool, usize, Suggestion)> = Vec::new();
        let mut seen = HashSet::new();
        for (pos, c) in self.contacts.iter().enumerate() {
            let name = c.display_name();
            let name_rank = rank_text(&name);
            let values = if phones {
                c.all_phones()
            } else {
                c.all_emails()
            };
            for v in values {
                let key = if phones {
                    normalize_phone(&v)
                } else {
                    v.to_lowercase()
                };
                let key = if key.is_empty() {
                    v.to_lowercase()
                } else {
                    key
                };
                if exclude.contains(&key) || seen.contains(&key) {
                    continue;
                }
                let value_rank = if phones {
                    let d = phone_digits(&v);
                    if !qd.is_empty() && d.starts_with(&qd) {
                        Some(0)
                    } else if !qd.is_empty() && qd.chars().count() >= 3 && d.contains(&qd) {
                        Some(2)
                    } else {
                        None
                    }
                } else {
                    rank_text(&v)
                };
                let rank = match (name_rank, value_rank) {
                    (Some(a), Some(b)) => a.min(b),
                    (Some(a), None) | (None, Some(a)) => a,
                    (None, None) => continue,
                };
                seen.insert(key);
                let formatted = if name.is_empty() || name == v {
                    v.clone()
                } else {
                    format!("{name} <{v}>")
                };
                let (email, phone) = if phones {
                    (String::new(), v)
                } else {
                    (v, String::new())
                };
                found.push((
                    rank,
                    !c.favorite,
                    pos,
                    Suggestion {
                        contact_id: c.id.clone(),
                        name: name.clone(),
                        email,
                        phone,
                        formatted,
                    },
                ));
            }
        }
        found.sort_by_key(|f| (f.0, f.1, f.2));
        found.into_iter().take(limit).map(|f| f.3).collect()
    }

    /// Groups of contacts that look like the same person: same system card, a shared email address or a
    /// shared normalised number (the matching `merge` uses). Each group lists ids in book order.
    pub fn find_duplicates(&self) -> Vec<DuplicateGroup> {
        let n = self.contacts.len();
        let mut parent: Vec<usize> = (0..n).collect();
        fn root(p: &mut [usize], mut i: usize) -> usize {
            while p[i] != i {
                p[i] = p[p[i]];
                i = p[i];
            }
            i
        }
        let mut first: HashMap<String, usize> = HashMap::new();
        for (i, c) in self.contacts.iter().enumerate() {
            let mut keys = Vec::new();
            if !c.system_id.is_empty() {
                keys.push(format!("s:{}", c.system_id));
            }
            keys.extend(
                c.all_emails()
                    .iter()
                    .map(|e| format!("e:{}", e.to_lowercase())),
            );
            keys.extend(
                c.all_phones()
                    .iter()
                    .map(|p| normalize_phone(p))
                    .filter(|p| !p.is_empty())
                    .map(|p| format!("p:{p}")),
            );
            for k in keys {
                match first.get(&k) {
                    Some(&j) => {
                        let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                        if a != b {
                            parent[a.max(b)] = a.min(b);
                        }
                    }
                    None => {
                        first.insert(k, i);
                    }
                }
            }
        }
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut index: HashMap<usize, usize> = HashMap::new();
        for i in 0..n {
            let r = root(&mut parent, i);
            let g = *index.entry(r).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[g].push(i);
        }
        groups
            .into_iter()
            .filter(|g| g.len() > 1)
            .map(|g| DuplicateGroup {
                contact_ids: g.into_iter().map(|i| self.contacts[i].id.clone()).collect(),
            })
            .collect()
    }

    /// Folds a duplicate group into its first contact (the others are merged into it as a file import would,
    /// then deleted). Returns the id kept, or `None` when fewer than two of the ids exist.
    pub fn merge_duplicate_group(&mut self, group: &DuplicateGroup) -> Option<String> {
        let ids: Vec<&String> = group
            .contact_ids
            .iter()
            .filter(|id| self.get(id).is_some())
            .collect();
        if ids.len() < 2 {
            return None;
        }
        let keep = ids[0].clone();
        let others: Vec<Contact> = ids[1..]
            .iter()
            .filter_map(|id| self.get(id).cloned())
            .collect();
        let ki = self.contacts.iter().position(|c| c.id == keep)?;
        let mut kept = self.contacts[ki].clone();
        for o in &others {
            absorb(&mut kept, o);
            kept.favorite |= o.favorite;
            if !o.system_id.is_empty()
                && o.system_id != kept.system_id
                && !self.forgotten_system_ids.contains(&o.system_id)
            {
                // The other card stays in the system book; do not import it again as a separate contact.
                self.forgotten_system_ids.push(o.system_id.clone());
            }
        }
        self.contacts[ki] = kept;
        self.contacts
            .retain(|c| !others.iter().any(|o| o.id == c.id));
        self.sort();
        Some(keep)
    }
}

/// The text after the last comma of a To/Cc field: what is being typed.
pub fn current_token(field: &str) -> String {
    field.rsplit(',').next().unwrap_or("").trim().to_string()
}

/// Replaces the token being typed with the chosen suggestion and starts the next one (`a, b, `).
pub fn complete_address_field(field: &str, suggestion: &Suggestion) -> String {
    let mut parts: Vec<String> = field.split(',').map(|s| s.trim().to_string()).collect();
    if parts.is_empty() {
        parts.push(String::new());
    }
    let last = parts.len() - 1;
    parts[last] = suggestion.formatted.clone();
    let kept: Vec<String> = parts.into_iter().filter(|p| !p.is_empty()).collect();
    format!("{}, ", kept.join(", "))
}
