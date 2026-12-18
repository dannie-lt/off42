//! Shared offline-first Contacts engine for the OFF42 suite (EML42, COM42, CAL42).
//! Single local source of truth with vCard 3.0/4.0 `.vcf` import/export and instant search.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub id: String,
    pub name: String,
    pub email: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub company: String,
    #[serde(default)]
    pub com42_slug: String,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub source: String, // "local" | "macos" | "vcard"
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactBook {
    pub contacts: Vec<Contact>,
}

impl ContactBook {
    pub fn upsert(&mut self, contact: Contact) {
        let email_l = contact.email.trim().to_lowercase();
        if let Some(pos) = self.contacts.iter().position(|c| {
            c.id == contact.id || (!email_l.is_empty() && c.email.trim().to_lowercase() == email_l)
        }) {
            self.contacts[pos] = contact;
        } else {
            self.contacts.push(contact);
        }
        self.contacts.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    }

    pub fn search(&self, query: &str) -> Vec<&Contact> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return self.contacts.iter().collect();
        }
        self.contacts
            .iter()
            .filter(|c| {
                c.name.to_lowercase().contains(&q)
                    || c.email.to_lowercase().contains(&q)
                    || c.company.to_lowercase().contains(&q)
                    || c.phone.to_lowercase().contains(&q)
            })
            .collect()
    }
}

pub fn parse_vcard(input: &str) -> Vec<Contact> {
    let norm = input.replace("\r\n", "\n");
    let mut out = Vec::new();
    let mut cur: Option<Contact> = None;
    for raw in norm.lines() {
        let line = raw.trim();
        if line.eq_ignore_ascii_case("BEGIN:VCARD") {
            cur = Some(Contact {
                id: format!("vc-{}", out.len() + 1),
                name: String::new(),
                email: String::new(),
                phone: String::new(),
                company: String::new(),
                com42_slug: String::new(),
                favorite: false,
                source: "vcard".to_string(),
            });
        } else if line.eq_ignore_ascii_case("END:VCARD") {
            if let Some(mut c) = cur.take() {
                if c.name.is_empty() {
                    c.name = c.email.clone();
                }
                if !c.name.is_empty() || !c.email.is_empty() {
                    out.push(c);
                }
            }
        } else if let Some(ref mut c) = cur {
            if let Some((raw_k, v)) = line.split_once(':') {
                let k = raw_k.split(';').next().unwrap_or(raw_k).to_uppercase();
                let val = v.trim().to_string();
                match k.as_str() {
                    "FN" => c.name = val,
                    "EMAIL" if c.email.is_empty() => c.email = val,
                    "TEL" if c.phone.is_empty() => c.phone = val,
                    "ORG" => c.company = val.trim_end_matches(';').to_string(),
                    "UID" => c.id = val,
                    _ => {}
                }
            }
        }
    }
    out
}

pub fn export_vcard(contacts: &[Contact]) -> String {
    let mut out = String::new();
    for c in contacts {
        out.push_str("BEGIN:VCARD\r\nVERSION:3.0\r\n");
        out.push_str(&format!("UID:{}\r\n", c.id));
        out.push_str(&format!("FN:{}\r\n", c.name));
        if !c.email.is_empty() {
            out.push_str(&format!("EMAIL;TYPE=INTERNET:{}\r\n", c.email));
        }
        if !c.phone.is_empty() {
            out.push_str(&format!("TEL:{}\r\n", c.phone));
        }
        if !c.company.is_empty() {
            out.push_str(&format!("ORG:{}\r\n", c.company));
        }
        out.push_str("END:VCARD\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vcard_roundtrip_and_dedup_search() {
        let mut book = ContactBook::default();
        book.upsert(Contact {
            id: "1".into(),
            name: "Анна Смирнова".into(),
            email: "anna@off42.app".into(),
            phone: "+37060000001".into(),
            company: "Dannie LT".into(),
            com42_slug: "anna".into(),
            favorite: true,
            source: "local".into(),
        });
        let vcf = export_vcard(&book.contacts);
        let parsed = parse_vcard(&vcf);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "Анна Смирнова");
        assert_eq!(parsed[0].email, "anna@off42.app");
        assert_eq!(book.search("смирнова").len(), 1);
    }
}
