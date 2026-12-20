//! CSV contacts in the Google Contacts and Outlook layouts (both directions), as on the Mac.

use crate::model::{Contact, PostalAddress, SOURCE_IMPORT};
use crate::vcard::{normalize_birthday, split_name};

/// The CSV layout to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CsvFlavor {
    /// Google Contacts (`Name`, `E-mail 1 - Value`, …; several values in a cell joined with ` ::: `).
    Google,
    /// Outlook (`First Name`, `E-mail Address`, `Mobile Phone`, …), UTF-8 with a BOM.
    Outlook,
}

/// RFC 4180 rows: quoted fields may hold separators, quotes and line breaks. A leading BOM is dropped; `;` is
/// the separator when the header has more of them than commas (Outlook in some locales).
pub fn csv_rows(input: &str) -> Vec<Vec<String>> {
    let text = input.strip_prefix('\u{feff}').unwrap_or(input);
    let first_line = text.split(['\n', '\r']).next().unwrap_or("");
    let sep = if first_line.matches(';').count() > first_line.matches(',').count() {
        ';'
    } else {
        ','
    };
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars: Vec<char> = text.chars().collect();
    chars.push('\n');
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if quoted {
            if ch == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    field.push('"');
                    i += 1;
                } else {
                    quoted = false;
                }
            } else {
                field.push(ch);
            }
        } else if ch == '"' && field.is_empty() {
            quoted = true;
        } else if ch == sep {
            row.push(std::mem::take(&mut field));
        } else if ch == '\n' || ch == '\r' {
            if ch == '\r' && i + 1 < chars.len() && chars[i + 1] == '\n' {
                i += 1;
            }
            row.push(std::mem::take(&mut field));
            if !(row.len() == 1 && row[0].is_empty()) {
                rows.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
        } else {
            field.push(ch);
        }
        i += 1;
    }
    rows
}

/// Contacts from a Google or Outlook CSV export (columns found by header name, case-insensitive).
/// Rows with no name, address or number are skipped; `source` is `import`.
pub fn parse_csv(input: &str) -> Vec<Contact> {
    let all = csv_rows(input);
    let Some(header) = all.first() else {
        return Vec::new();
    };
    let h: Vec<String> = header.iter().map(|s| s.trim().to_lowercase()).collect();
    let col = |names: &[&str]| names.iter().find_map(|n| h.iter().position(|x| x == n));
    let name_col = col(&["name", "display name", "full name"]);
    let given_col = col(&["given name", "first name"]);
    let middle_col = col(&["additional name", "middle name"]);
    let family_col = col(&["family name", "last name"]);
    let company_col = col(&["organization 1 - name", "organization name", "company"]);
    let note_col = col(&["notes", "note"]);
    let bday_col = col(&["birthday"]);
    let email_cols: Vec<usize> = (0..h.len())
        .filter(|&i| {
            let k = &h[i];
            if !(k.contains("e-mail") || k.contains("email")) {
                return false;
            }
            if k.contains("type") || k.contains("display") || k.contains("label") {
                return false;
            }
            k.contains("value") || k.contains("address") || k == "e-mail" || k == "email"
        })
        .collect();
    let phone_cols: Vec<usize> = (0..h.len())
        .filter(|&i| {
            let k = &h[i];
            k.contains("phone") && !k.contains("type") && !k.contains("label") && !k.contains("fax")
        })
        .collect();
    // Addresses: Google "Address N - Street" … and Outlook "Home Street" / "Business Street" ….
    let mut addr_sets: Vec<(String, [Option<usize>; 7])> = Vec::new();
    for n in 1..=5 {
        let p = format!("address {n} - ");
        let f = |s: &str| h.iter().position(|x| *x == format!("{p}{s}"));
        let set = [
            f("po box"),
            f("extended address"),
            f("street"),
            f("city"),
            f("region"),
            f("postal code"),
            f("country"),
        ];
        if set.iter().any(Option::is_some) {
            let kind_col = f("type");
            addr_sets.push((kind_col.map(|k| format!("#{k}")).unwrap_or_default(), set));
        }
    }
    for kind in ["home", "business", "other"] {
        let f = |s: &str| h.iter().position(|x| *x == format!("{kind} {s}"));
        let set = [
            f("po box"),
            None,
            f("street"),
            f("city"),
            f("state"),
            f("postal code"),
            f("country/region").or(f("country")),
        ];
        if set.iter().any(Option::is_some) {
            addr_sets.push((
                if kind == "business" {
                    "work".into()
                } else {
                    kind.into()
                },
                set,
            ));
        }
    }

    let mut out = Vec::new();
    for r in all.iter().skip(1) {
        let v = |i: Option<usize>| {
            i.and_then(|i| r.get(i))
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        };
        // Google puts several values in one cell separated by " ::: ".
        let multi = |cols: &[usize]| -> Vec<String> {
            cols.iter()
                .flat_map(|&i| {
                    v(Some(i))
                        .split(":::")
                        .map(|s| s.trim().to_string())
                        .collect::<Vec<_>>()
                })
                .collect()
        };
        let mut c = Contact {
            id: crate::new_contact_id(),
            name: v(name_col),
            company: v(company_col),
            source: SOURCE_IMPORT.into(),
            given_name: v(given_col),
            middle_name: v(middle_col),
            family_name: v(family_col),
            note: v(note_col),
            birthday: normalize_birthday(&v(bday_col)),
            ..Default::default()
        };
        if c.name.is_empty() {
            c.name = c.name_from_parts();
        }
        c.set_all_emails(multi(&email_cols));
        c.set_all_phones(multi(&phone_cols));
        for (kind, set) in &addr_sets {
            let a = |i: usize| v(set[i]);
            let kind = match kind.strip_prefix('#') {
                Some(col) => v(col.parse().ok()).trim_start_matches("* ").to_lowercase(),
                None => kind.clone(),
            };
            let addr = PostalAddress {
                kind,
                po_box: a(0),
                extended: a(1),
                street: a(2),
                locality: a(3),
                region: a(4),
                postal_code: a(5),
                country: a(6),
            };
            if !addr.is_empty() {
                c.addresses.push(addr);
            }
        }
        if c.name.is_empty() {
            c.name = if c.company.is_empty() {
                c.email.clone()
            } else {
                c.company.clone()
            };
        }
        if !c.name.is_empty() || !c.email.is_empty() || !c.phone.is_empty() {
            out.push(c);
        }
    }
    out
}

fn quote(s: &str) -> String {
    if !s.contains([',', '"', '\n', '\r', ';']) {
        return s.to_string();
    }
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn name_parts(c: &Contact) -> (String, String, String) {
    if !c.given_name.is_empty() || !c.family_name.is_empty() {
        (
            c.given_name.clone(),
            c.middle_name.clone(),
            c.family_name.clone(),
        )
    } else {
        let (g, f) = split_name(&c.name);
        (g, String::new(), f)
    }
}

/// A CSV export in the given layout (CRLF line ends; Outlook gets a UTF-8 BOM so Excel reads non-Latin text).
/// Columns match the Mac export, plus birthday and the first postal address.
pub fn export_csv(contacts: &[Contact], flavor: CsvFlavor) -> String {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let first_addr = |c: &Contact| {
        c.addresses
            .iter()
            .find(|a| !a.is_empty())
            .cloned()
            .unwrap_or_default()
    };
    match flavor {
        CsvFlavor::Google => {
            let ne = contacts
                .iter()
                .map(|c| c.all_emails().len())
                .max()
                .unwrap_or(1)
                .max(1);
            let np = contacts
                .iter()
                .map(|c| c.all_phones().len())
                .max()
                .unwrap_or(1)
                .max(1);
            let mut header: Vec<String> = [
                "Name",
                "Given Name",
                "Additional Name",
                "Family Name",
                "Organization 1 - Name",
                "Notes",
                "Birthday",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect();
            for i in 1..=ne {
                header.push(format!("E-mail {i} - Type"));
                header.push(format!("E-mail {i} - Value"));
            }
            for i in 1..=np {
                header.push(format!("Phone {i} - Type"));
                header.push(format!("Phone {i} - Value"));
            }
            for s in [
                "Type",
                "PO Box",
                "Extended Address",
                "Street",
                "City",
                "Region",
                "Postal Code",
                "Country",
            ] {
                header.push(format!("Address 1 - {s}"));
            }
            rows.push(header);
            for c in contacts {
                let (given, middle, family) = name_parts(c);
                let mut r = vec![
                    c.name.clone(),
                    given,
                    middle,
                    family,
                    c.company.clone(),
                    c.note.clone(),
                    c.birthday.clone(),
                ];
                let (emails, phones) = (c.all_emails(), c.all_phones());
                for i in 0..ne {
                    match emails.get(i) {
                        Some(e) => r.extend([
                            if i == 0 { "* Other" } else { "Other" }.to_string(),
                            e.clone(),
                        ]),
                        None => r.extend([String::new(), String::new()]),
                    }
                }
                for i in 0..np {
                    match phones.get(i) {
                        Some(p) => r.extend([
                            if i == 0 { "Mobile" } else { "Other" }.to_string(),
                            p.clone(),
                        ]),
                        None => r.extend([String::new(), String::new()]),
                    }
                }
                let a = first_addr(c);
                let kind = if a.is_empty() {
                    String::new()
                } else {
                    capitalize(&a.kind)
                };
                r.extend([
                    kind,
                    a.po_box,
                    a.extended,
                    a.street,
                    a.locality,
                    a.region,
                    a.postal_code,
                    a.country,
                ]);
                rows.push(r);
            }
        }
        CsvFlavor::Outlook => {
            rows.push(
                [
                    "First Name",
                    "Middle Name",
                    "Last Name",
                    "Company",
                    "E-mail Address",
                    "E-mail 2 Address",
                    "E-mail 3 Address",
                    "Mobile Phone",
                    "Business Phone",
                    "Home Phone",
                    "Other Phone",
                    "Notes",
                    "Birthday",
                    "Home Street",
                    "Home City",
                    "Home State",
                    "Home Postal Code",
                    "Home Country/Region",
                ]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            );
            for c in contacts {
                let (given, middle, family) = name_parts(c);
                let (e, p) = (c.all_emails(), c.all_phones());
                let at = |a: &[String], i: usize| a.get(i).cloned().unwrap_or_default();
                // Outlook has three address columns and four number columns; further values go to Notes.
                let mut notes = c.note.clone();
                let rest: Vec<String> = e.iter().skip(3).chain(p.iter().skip(4)).cloned().collect();
                if !rest.is_empty() {
                    if !notes.is_empty() {
                        notes.push('\n');
                    }
                    notes.push_str(&rest.join("\n"));
                }
                let a = first_addr(c);
                let street = [a.po_box.as_str(), a.extended.as_str(), a.street.as_str()]
                    .iter()
                    .filter(|s| !s.is_empty())
                    .copied()
                    .collect::<Vec<_>>()
                    .join("\n");
                rows.push(vec![
                    given,
                    middle,
                    family,
                    c.company.clone(),
                    at(&e, 0),
                    at(&e, 1),
                    at(&e, 2),
                    at(&p, 0),
                    at(&p, 1),
                    at(&p, 2),
                    at(&p, 3),
                    notes,
                    c.birthday.clone(),
                    street,
                    a.locality,
                    a.region,
                    a.postal_code,
                    a.country,
                ]);
            }
        }
    }
    let body = rows
        .iter()
        .map(|r| r.iter().map(|s| quote(s)).collect::<Vec<_>>().join(","))
        .collect::<Vec<_>>()
        .join("\r\n")
        + "\r\n";
    match flavor {
        CsvFlavor::Outlook => format!("\u{feff}{body}"),
        CsvFlavor::Google => body,
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}
