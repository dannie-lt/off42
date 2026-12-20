//! The contact model, field for field compatible with the Mac `OFF42Contact` in `contacts.json`.

use serde::{Deserialize, Serialize};

use crate::text::{normalize_phone, phone_digits, phone_hash};

/// `source` of a contact typed or kept in OFF42.
pub const SOURCE_LOCAL: &str = "local";
/// `source` of a contact read from a vCard or CSV file.
pub const SOURCE_IMPORT: &str = "import";
/// `source` of a contact linked to a card in macOS / iOS Contacts (written by the Apple apps).
pub const SOURCE_MACOS: &str = "macos";
/// `source` of a contact linked to a card in another system address book (Windows, Linux, Android host).
pub const SOURCE_SYSTEM: &str = "system";

/// `null` (or a missing key) reads as an empty string: Swift writes optionals that way in other encoders.
fn de_str<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

/// `null` reads as an empty list.
fn de_vec<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(d)?.unwrap_or_default())
}

/// A postal address (vCard `ADR`). All fields are plain text; empty means absent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PostalAddress {
    /// Lower-case vCard type: `home`, `work`, `other` or any value the source used.
    pub kind: String,
    pub po_box: String,
    pub extended: String,
    pub street: String,
    pub locality: String,
    pub region: String,
    pub postal_code: String,
    pub country: String,
}

impl PostalAddress {
    /// True when every component is empty (the type alone does not count).
    pub fn is_empty(&self) -> bool {
        [
            &self.po_box,
            &self.extended,
            &self.street,
            &self.locality,
            &self.region,
            &self.postal_code,
            &self.country,
        ]
        .iter()
        .all(|s| s.trim().is_empty())
    }

    /// The address on one line, components separated by ", ".
    pub fn one_line(&self) -> String {
        [
            &self.po_box,
            &self.extended,
            &self.street,
            &self.postal_code,
            &self.locality,
            &self.region,
            &self.country,
        ]
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
    }
}

/// A vCard property OFF42 does not interpret (`X-…` and the like), kept so it is written back on export.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VCardExtra {
    /// Upper-case property name without a group, e.g. `X-SOCIALPROFILE`.
    pub name: String,
    /// The raw parameter text after the name (without the leading `;`), e.g. `TYPE=twitter`.
    pub params: String,
    /// The raw (still escaped) value.
    pub value: String,
}

/// One contact of the shared OFF42 address book (EML42, COM42, CAL42).
///
/// The first fields are exactly those of the Mac `OFF42Contact` (same JSON keys, `systemID` included), so a
/// `contacts.json` moves between the Mac and the other platforms. Fields the Mac does not know are optional in
/// the file and left out when empty; the Mac reads such a file and ignores them (but drops them if it saves).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    /// Stable id (a UUID for new contacts; vCard `UID` when imported).
    #[serde(default)]
    pub id: String,
    /// Display name as the user sees it (vCard `FN`).
    #[serde(default)]
    pub name: String,
    /// Primary email address; further ones in `extra_emails`.
    #[serde(default)]
    pub email: String,
    /// Primary phone number as typed; further ones in `extra_phones`.
    #[serde(default)]
    pub phone: String,
    /// Organisation (vCard `ORG`, first component).
    #[serde(default)]
    pub company: String,
    /// COM42 room slug for direct calls (vCard `X-OFF42-COM42`).
    #[serde(default)]
    pub com42_slug: String,
    #[serde(default)]
    pub favorite: bool,
    /// `local`, `import`, `macos` or `system` (see the `SOURCE_*` constants).
    #[serde(default)]
    pub source: String,
    /// COM42 user id once the contact is known to be registered (filled by COM42, never from the address book).
    #[serde(
        default,
        deserialize_with = "de_str",
        skip_serializing_if = "String::is_empty"
    )]
    pub registered_user_id: String,
    #[serde(
        default,
        deserialize_with = "de_str",
        skip_serializing_if = "String::is_empty"
    )]
    pub username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_online: Option<bool>,
    /// Further addresses beyond `email`, without duplicates.
    #[serde(
        default,
        deserialize_with = "de_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub extra_emails: Vec<String>,
    /// Further numbers beyond `phone`, without duplicates.
    #[serde(
        default,
        deserialize_with = "de_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub extra_phones: Vec<String>,
    #[serde(
        default,
        deserialize_with = "de_str",
        skip_serializing_if = "String::is_empty"
    )]
    pub note: String,
    /// Id of the system address-book card this contact is linked to (edits go back to that card).
    #[serde(
        rename = "systemID",
        default,
        deserialize_with = "de_str",
        skip_serializing_if = "String::is_empty"
    )]
    pub system_id: String,

    // ---- Fields beyond the Mac model (optional in the file) ----
    #[serde(
        default,
        deserialize_with = "de_str",
        skip_serializing_if = "String::is_empty"
    )]
    pub given_name: String,
    #[serde(
        default,
        deserialize_with = "de_str",
        skip_serializing_if = "String::is_empty"
    )]
    pub middle_name: String,
    #[serde(
        default,
        deserialize_with = "de_str",
        skip_serializing_if = "String::is_empty"
    )]
    pub family_name: String,
    /// Dannie ID (`DN-XXXXXXXXXX`, the `dncc_id` claim) when the person shared it.
    #[serde(
        default,
        deserialize_with = "de_str",
        skip_serializing_if = "String::is_empty"
    )]
    pub dncc_id: String,
    /// `YYYY-MM-DD`, or `--MM-DD` without a year.
    #[serde(
        default,
        deserialize_with = "de_str",
        skip_serializing_if = "String::is_empty"
    )]
    pub birthday: String,
    #[serde(
        default,
        deserialize_with = "de_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub addresses: Vec<PostalAddress>,
    /// MIME type of `photo_base64`, e.g. `image/jpeg`.
    #[serde(
        default,
        deserialize_with = "de_str",
        skip_serializing_if = "String::is_empty"
    )]
    pub photo_mime: String,
    /// The photo as standard base64 (no line breaks). Empty when there is none.
    #[serde(
        default,
        deserialize_with = "de_str",
        skip_serializing_if = "String::is_empty"
    )]
    pub photo_base64: String,
    /// vCard properties kept for export.
    #[serde(
        default,
        deserialize_with = "de_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub vcard_extras: Vec<VCardExtra>,
}

fn unique(values: impl IntoIterator<Item = String>, key: impl Fn(&str) -> String) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for raw in values {
        let v = raw.trim().to_string();
        let k = key(&v);
        if v.is_empty() || k.is_empty() || !seen.insert(k) {
            continue;
        }
        out.push(v);
    }
    out
}

impl Contact {
    /// A new local contact with a fresh random id.
    pub fn new(name: &str) -> Contact {
        Contact {
            id: crate::new_contact_id(),
            name: name.trim().to_string(),
            source: SOURCE_LOCAL.to_string(),
            ..Default::default()
        }
    }

    /// Every address, the primary first, without blanks or case-insensitive duplicates.
    pub fn all_emails(&self) -> Vec<String> {
        unique(
            std::iter::once(self.email.clone()).chain(self.extra_emails.iter().cloned()),
            |s| s.to_lowercase(),
        )
    }

    /// Replaces all addresses: the first becomes `email`, the rest `extra_emails` (blanks and duplicates dropped).
    pub fn set_all_emails(&mut self, values: Vec<String>) {
        let mut list = unique(values, |s| s.to_lowercase());
        self.email = if list.is_empty() {
            String::new()
        } else {
            list.remove(0)
        };
        self.extra_emails = list;
    }

    /// Every number, the primary first, without blanks or duplicates (compared by digits).
    pub fn all_phones(&self) -> Vec<String> {
        unique(
            std::iter::once(self.phone.clone()).chain(self.extra_phones.iter().cloned()),
            phone_digits,
        )
    }

    /// Replaces all numbers: the first becomes `phone`, the rest `extra_phones`.
    pub fn set_all_phones(&mut self, values: Vec<String>) {
        let mut list = unique(values, phone_digits);
        self.phone = if list.is_empty() {
            String::new()
        } else {
            list.remove(0)
        };
        self.extra_phones = list;
    }

    /// The name to show: `name`, else given/middle/family, else company, email or phone.
    pub fn display_name(&self) -> String {
        let n = self.name.trim();
        if !n.is_empty() {
            return n.to_string();
        }
        let parts = self.name_from_parts();
        if !parts.is_empty() {
            return parts;
        }
        for s in [&self.company, &self.email, &self.phone] {
            if !s.trim().is_empty() {
                return s.trim().to_string();
            }
        }
        String::new()
    }

    /// "Given Middle Family" from the structured parts (empty when there are none).
    pub fn name_from_parts(&self) -> String {
        [&self.given_name, &self.middle_name, &self.family_name]
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Two letters for an avatar, as on the Mac: first letters of the first two words, else the first two letters.
    pub fn initials(&self) -> String {
        let parts: Vec<&str> = self.name.split(' ').filter(|s| !s.is_empty()).collect();
        if parts.len() >= 2 {
            let mut s: String = parts[0].chars().take(1).collect();
            s.extend(parts[1].chars().take(1));
            return s.to_uppercase();
        }
        let src = if self.name.is_empty() {
            &self.email
        } else {
            &self.name
        };
        src.chars().take(2).collect::<String>().to_uppercase()
    }

    /// The primary number in the Mac normalised form (`+` and digits), empty when too short.
    pub fn normalized_phone(&self) -> String {
        normalize_phone(&self.phone)
    }

    /// SHA-256 hex of the normalised primary number (same as the Mac `hashedPhone`), empty when there is none.
    pub fn hashed_phone(&self) -> String {
        phone_hash(&self.phone)
    }

    /// True once COM42 has matched the contact to a registered user.
    pub fn is_registered_in_com42(&self) -> bool {
        !self.registered_user_id.is_empty()
    }

    /// COM42 direct-call room: `com42_slug`, else `dm-<email local part>`, else `call-<id prefix>` (as on the Mac).
    pub fn direct_call_slug(&self) -> String {
        if !self.com42_slug.is_empty() {
            return self.com42_slug.clone();
        }
        let base_src = if self.email.is_empty() {
            self.name.clone()
        } else {
            self.email.split('@').next().unwrap_or("").to_string()
        };
        let base: String = base_src
            .to_lowercase()
            .chars()
            .filter(|c| c.is_ascii() && (c.is_alphanumeric() || *c == '-'))
            .collect();
        if base.is_empty() {
            format!("call-{}", self.id.chars().take(6).collect::<String>())
        } else {
            format!("dm-{base}")
        }
    }

    /// True when the contact holds something worth keeping (a name, address or number).
    pub fn is_meaningful(&self) -> bool {
        !self.display_name().is_empty()
    }
}

/// Result of a merge: how many contacts were added and how many existing ones changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MergeResult {
    pub added: u32,
    pub updated: u32,
}

/// Contacts that look like the same person (shared system card, email address or phone number).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    /// Ids in address-book order; at least two.
    pub contact_ids: Vec<String>,
}

/// An autocomplete match for a mail address field or a contact picker.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub contact_id: String,
    pub name: String,
    /// The matched address; empty for a phone-only contact.
    pub email: String,
    /// The matched number; empty for a mail suggestion.
    pub phone: String,
    /// `Name <email>`, or the bare address / number when there is no name.
    pub formatted: String,
}
