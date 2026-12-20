//! Contacts (the shared OFF42 address book on the web) over contacts42-core's `ContactBook`. The browser keeps the
//! book as `contacts.json` text (a JSON array of `Contact` with the Mac keys: `id`, `name`, `email`, `phone`,
//! `company`, `com42Slug`, `favorite`, `source`, …) and passes it to each call; calls that change the book return
//! the new book JSON (sorted: favourites first, then by name). There is no system address book on the web.

use contacts42_core::{
    complete_address_field, export_csv, export_vcard, new_contact_id, normalize_phone, phone_hash, read_contacts_file,
    Contact, ContactBook, CsvFlavor, DuplicateGroup, Suggestion, VCardVersion,
};
use serde_json::json;

use crate::comm::{arg, opt, out};
use crate::Result;

fn book(json: &str) -> Result<ContactBook> {
    ContactBook::from_json(json).map_err(|e| e.to_string())
}

fn contacts(json: &str) -> Result<Vec<Contact>> {
    if json.trim().is_empty() {
        return Ok(Vec::new());
    }
    arg(json, "contacts")
}

/// Contacts of a vCard (2.1/3.0/4.0) or CSV (Google/Outlook) file, any common encoding (`Contact[]` JSON).
pub fn contacts_parse(bytes: &[u8]) -> Result<String> {
    out(&read_contacts_file(bytes))
}

/// `Contact[]` JSON as a vCard file (`version` "3.0" or "4.0").
pub fn contacts_export_vcard(list: &str, version: &str) -> Result<String> {
    let v = match version {
        "" | "3.0" | "3" => VCardVersion::V3,
        "4.0" | "4" => VCardVersion::V4,
        other => return Err(format!("Unknown vCard version: {other} (3.0, 4.0)")),
    };
    Ok(export_vcard(&contacts(list)?, v))
}

/// `Contact[]` JSON as CSV (`flavor` "google" or "outlook").
pub fn contacts_export_csv(list: &str, flavor: &str) -> Result<String> {
    let f = match flavor {
        "" | "google" => CsvFlavor::Google,
        "outlook" => CsvFlavor::Outlook,
        other => return Err(format!("Unknown CSV layout: {other} (google, outlook)")),
    };
    Ok(export_csv(&contacts(list)?, f))
}

/// The book read and written back (validated, sorted, Mac keys).
pub fn contacts_normalize(book_json: &str) -> Result<String> {
    Ok(book(book_json)?.to_json())
}

/// Merges incoming contacts (an import: `overwrite_from_system` false) into the book; returns
/// `{book: Contact[], result: {added, updated}}`.
pub fn contacts_merge(book_json: &str, incoming: &str, overwrite_from_system: bool) -> Result<String> {
    let mut b = book(book_json)?;
    let r = b.merge(contacts(incoming)?, overwrite_from_system);
    let list: serde_json::Value = serde_json::from_str(&b.to_json()).map_err(|e| e.to_string())?;
    out(&json!({ "book": list, "result": r }))
}

/// Adds or replaces a contact (same id or same primary email); a contact without id gets one. Returns the book.
pub fn contacts_upsert(book_json: &str, contact: &str) -> Result<String> {
    let mut b = book(book_json)?;
    let mut c: Contact = arg(contact, "contact")?;
    if c.id.is_empty() {
        c.id = new_contact_id();
    }
    b.upsert(c);
    Ok(b.to_json())
}

/// Removes a contact; returns the book.
pub fn contacts_delete(book_json: &str, id: &str) -> Result<String> {
    let mut b = book(book_json)?;
    b.delete(id).ok_or_else(|| format!("No contact {id}"))?;
    Ok(b.to_json())
}

/// Contacts matching a query (case- and diacritic-insensitive; numbers by digits).
pub fn contacts_search(book_json: &str, query: &str) -> Result<String> {
    out(&book(book_json)?.search(query))
}

/// The contact with this email, or `null`.
pub fn contacts_find_by_email(book_json: &str, email: &str) -> Result<String> {
    opt(book(book_json)?.find_by_email(email))
}

/// The contact with this phone number (normalised), or `null`.
pub fn contacts_find_by_phone(book_json: &str, phone: &str) -> Result<String> {
    opt(book(book_json)?.find_by_phone(phone))
}

/// The contact of a COM42 user id, or `null`.
pub fn contacts_find_by_user(book_json: &str, user_id: &str) -> Result<String> {
    opt(book(book_json)?.find_by_registered_user(user_id))
}

/// The name to show for an email address ("" when unknown).
pub fn contacts_display_name_for_email(book_json: &str, email: &str) -> Result<String> {
    Ok(book(book_json)?.display_name_for_email(email).unwrap_or_default())
}

/// `Suggestion[]` for an email field (`kind` "email"), a phone field ("phone"), or the last token of a
/// comma-separated address field ("address", as the To field completes).
pub fn contacts_suggestions(book_json: &str, kind: &str, query: &str, limit: u32) -> Result<String> {
    let b = book(book_json)?;
    let n = limit as usize;
    out(&match kind {
        "email" => b.email_suggestions(query, n),
        "phone" => b.phone_suggestions(query, n),
        "address" => b.address_field_suggestions(query, n),
        other => return Err(format!("Unknown suggestion kind: {other} (email, phone, address)")),
    })
}

/// The address field with its last token replaced by the chosen suggestion.
pub fn contacts_complete_address_field(field: &str, suggestion: &str) -> Result<String> {
    let s: Suggestion = arg(suggestion, "suggestion")?;
    Ok(complete_address_field(field, &s))
}

/// Groups of contacts that look like the same person (`DuplicateGroup[]`: `{contactIds}`).
pub fn contacts_duplicates(book_json: &str) -> Result<String> {
    out(&book(book_json)?.find_duplicates())
}

/// Merges one duplicate group into one contact; returns `{book, kept}` (`kept`: the remaining id or `null`).
pub fn contacts_merge_duplicate_group(book_json: &str, group: &str) -> Result<String> {
    let mut b = book(book_json)?;
    let g: DuplicateGroup = arg(group, "duplicate group")?;
    let kept = b.merge_duplicate_group(&g);
    let list: serde_json::Value = serde_json::from_str(&b.to_json()).map_err(|e| e.to_string())?;
    out(&json!({ "book": list, "kept": kept }))
}

/// `+` and digits; "" for fewer than 7 digits (`8…` with 11 digits becomes `+7…`, as on the Mac).
pub fn contacts_normalize_phone(raw: &str) -> String {
    normalize_phone(raw)
}

/// SHA-256 hex of the normalised number (matching on the device only).
pub fn contacts_phone_hash(raw: &str) -> String {
    phone_hash(raw)
}

pub fn contacts_new_id() -> String {
    new_contact_id()
}

#[cfg(target_arch = "wasm32")]
mod js {
    use wasm_bindgen::prelude::*;

    type JsResult<T> = std::result::Result<T, JsError>;

    fn js<T>(r: crate::Result<T>) -> JsResult<T> {
        r.map_err(|e| JsError::new(&e))
    }

    macro_rules! export {
        ($($js_name:ident => fn $name:ident($($a:ident: $t:ty),*) -> $r:ty;)*) => {$(
            #[wasm_bindgen(js_name = $js_name)]
            pub fn $name($($a: $t),*) -> JsResult<$r> {
                js(super::$name($($a),*))
            }
        )*};
    }

    export! {
        contactsParse => fn contacts_parse(bytes: &[u8]) -> String;
        contactsExportVcard => fn contacts_export_vcard(list: &str, version: &str) -> String;
        contactsExportCsv => fn contacts_export_csv(list: &str, flavor: &str) -> String;
        contactsNormalize => fn contacts_normalize(book_json: &str) -> String;
        contactsMerge => fn contacts_merge(book_json: &str, incoming: &str, overwrite_from_system: bool) -> String;
        contactsUpsert => fn contacts_upsert(book_json: &str, contact: &str) -> String;
        contactsDelete => fn contacts_delete(book_json: &str, id: &str) -> String;
        contactsSearch => fn contacts_search(book_json: &str, query: &str) -> String;
        contactsFindByEmail => fn contacts_find_by_email(book_json: &str, email: &str) -> String;
        contactsFindByPhone => fn contacts_find_by_phone(book_json: &str, phone: &str) -> String;
        contactsFindByUser => fn contacts_find_by_user(book_json: &str, user_id: &str) -> String;
        contactsDisplayNameForEmail => fn contacts_display_name_for_email(book_json: &str, email: &str) -> String;
        contactsSuggestions => fn contacts_suggestions(book_json: &str, kind: &str, query: &str, limit: u32) -> String;
        contactsCompleteAddressField => fn contacts_complete_address_field(field: &str, suggestion: &str) -> String;
        contactsDuplicates => fn contacts_duplicates(book_json: &str) -> String;
        contactsMergeDuplicateGroup => fn contacts_merge_duplicate_group(book_json: &str, group: &str) -> String;
    }

    #[wasm_bindgen(js_name = contactsNormalizePhone)]
    pub fn contacts_normalize_phone(raw: &str) -> String {
        super::contacts_normalize_phone(raw)
    }
    #[wasm_bindgen(js_name = contactsPhoneHash)]
    pub fn contacts_phone_hash(raw: &str) -> String {
        super::contacts_phone_hash(raw)
    }
    #[wasm_bindgen(js_name = contactsNewId)]
    pub fn contacts_new_id() -> String {
        super::contacts_new_id()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn v(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    const VCF: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Anna Šimkutė\r\nN:Šimkutė;Anna;;;\r\nEMAIL:anna@example.lt\r\nTEL:+370 612 34567\r\nORG:Dannie\r\nEND:VCARD\r\nBEGIN:VCARD\r\nVERSION:3.0\r\nFN:Bob\r\nEMAIL:bob@example.org\r\nEND:VCARD\r\n";

    #[test]
    fn import_merge_search_and_export() {
        let parsed = contacts_parse(VCF.as_bytes()).unwrap();
        assert_eq!(v(&parsed).as_array().unwrap().len(), 2);
        let merged = v(&contacts_merge("", &parsed, false).unwrap());
        assert_eq!(merged["result"]["added"], 2);
        let book_json = merged["book"].to_string();
        let again = v(&contacts_merge(&book_json, &parsed, false).unwrap());
        assert_eq!(again["result"]["added"], 0);
        assert_eq!(v(&contacts_search(&book_json, "simkute").unwrap()).as_array().unwrap().len(), 1);
        assert_eq!(v(&contacts_find_by_email(&book_json, "ANNA@example.lt").unwrap())["name"], "Anna Šimkutė");
        assert_eq!(v(&contacts_find_by_phone(&book_json, "+37061234567").unwrap())["company"], "Dannie");
        assert_eq!(contacts_find_by_email(&book_json, "x@y.z").unwrap(), "null");
        assert_eq!(contacts_find_by_user(&book_json, "u1").unwrap(), "null");
        assert_eq!(contacts_display_name_for_email(&book_json, "bob@example.org").unwrap(), "Bob");
        let sugg = v(&contacts_suggestions(&book_json, "email", "an", 5).unwrap());
        assert_eq!(sugg[0]["email"], "anna@example.lt");
        assert!(!v(&contacts_suggestions(&book_json, "phone", "3706", 5).unwrap()).as_array().unwrap().is_empty());
        let addr = v(&contacts_suggestions(&book_json, "address", "bob@example.org, an", 5).unwrap());
        let done = contacts_complete_address_field("bob@example.org, an", &addr[0].to_string()).unwrap();
        assert!(done.contains("anna@example.lt"), "{done}");
        assert!(contacts_suggestions(&book_json, "fax", "", 1).is_err());
        let vcf4 = contacts_export_vcard(&book_json, "4.0").unwrap();
        assert!(vcf4.contains("VERSION:4.0") && vcf4.contains("anna@example.lt"));
        assert!(contacts_export_vcard(&book_json, "2.1").is_err());
        let csv = contacts_export_csv(&book_json, "outlook").unwrap();
        assert!(csv.contains("bob@example.org"));
        assert_eq!(v(&contacts_parse(csv.as_bytes()).unwrap()).as_array().unwrap().len(), 2);
        assert!(contacts_export_csv(&book_json, "x").is_err());
        assert_eq!(v(&contacts_normalize(&book_json).unwrap()), v(&book_json));
        assert!(contacts_normalize("{").is_err());
    }

    #[test]
    fn edits_and_duplicates() {
        let b = contacts_upsert("[]", r#"{"name":"Carl","email":"carl@example.net","phone":"","company":"","com42Slug":"","favorite":false,"source":"local","registeredUserId":"","username":""}"#).unwrap();
        let list = v(&b);
        let id = list[0]["id"].as_str().unwrap().to_string();
        assert!(!id.is_empty());
        let b = contacts_upsert(&b, r#"{"name":"Carl S","email":"carl@example.net","phone":"89161234567","company":"","com42Slug":"","favorite":true,"source":"local","registeredUserId":"","username":""}"#).unwrap();
        assert_eq!(v(&b).as_array().unwrap().len(), 1, "same email replaces");
        let mut list = v(&b);
        let mut dup = list[0].clone();
        dup["id"] = Value::from("other");
        dup["email"] = Value::from("carl2@example.net");
        list.as_array_mut().unwrap().push(dup);
        let b = list.to_string();
        let groups = v(&contacts_duplicates(&b).unwrap());
        assert_eq!(groups[0]["contactIds"].as_array().unwrap().len(), 2);
        let merged = v(&contacts_merge_duplicate_group(&b, &groups[0].to_string()).unwrap());
        assert_eq!(merged["book"].as_array().unwrap().len(), 1);
        let kept = merged["kept"].as_str().unwrap();
        let b = contacts_delete(&merged["book"].to_string(), kept).unwrap();
        assert_eq!(v(&b), Value::Array(vec![]));
        assert!(contacts_delete(&b, "none").is_err());
        assert_eq!(contacts_normalize_phone("8 916 123-45-67"), "+79161234567");
        assert_eq!(contacts_phone_hash("+79161234567").len(), 64);
        assert!(!contacts_new_id().is_empty());
    }
}
