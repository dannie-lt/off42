//! Reading any contacts file: encoding and format detected from the content, so a misnamed file still reads.

use crate::model::Contact;

/// The format of a contacts file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContactFileFormat {
    VCard,
    Csv,
}

/// Text of a file: UTF-8 (with or without BOM), UTF-16 with a BOM, the `CHARSET=` of a vCard 2.1 file, else
/// Windows-1251 (the Mac fallback for old Cyrillic exports).
pub fn decode_contacts_text(bytes: &[u8]) -> String {
    if let Some((enc, bom)) = encoding_rs::Encoding::for_bom(bytes) {
        let (t, _) = enc.decode_without_bom_handling(&bytes[bom..]);
        return t.into_owned();
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    // A vCard 2.1 file in a legacy charset names it on its lines.
    let ascii = String::from_utf8_lossy(bytes).to_uppercase();
    if let Some(pos) = ascii.find("CHARSET=") {
        let label: String = ascii[pos + 8..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if let Some(enc) = encoding_rs::Encoding::for_label(label.as_bytes()) {
            return enc.decode_without_bom_handling(bytes).0.into_owned();
        }
    }
    encoding_rs::WINDOWS_1251
        .decode_without_bom_handling(bytes)
        .0
        .into_owned()
}

/// `VCard` when `BEGIN:VCARD` appears near the start, else `Csv`.
pub fn detect_contacts_format(text: &str) -> ContactFileFormat {
    let head: String = text.chars().take(400).collect::<String>().to_uppercase();
    if head.contains("BEGIN:VCARD") {
        ContactFileFormat::VCard
    } else {
        ContactFileFormat::Csv
    }
}

/// Contacts from a `.vcf` or `.csv` file's bytes (Mac `OFF42ContactFile.read`).
pub fn read_contacts_file(bytes: &[u8]) -> Vec<Contact> {
    let text = decode_contacts_text(bytes);
    match detect_contacts_format(&text) {
        ContactFileFormat::VCard => crate::parse_vcard(&text),
        ContactFileFormat::Csv => crate::parse_csv(&text),
    }
}
