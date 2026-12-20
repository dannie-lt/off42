//! Phone normalisation and hashing (same algorithm as the Mac), search folding and random ids.

use sha2::{Digest, Sha256};
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// The digits of a number (Unicode digits, as Swift `Character.isNumber`), used to compare numbers.
pub fn phone_digits(raw: &str) -> String {
    raw.chars().filter(|c| c.is_numeric()).collect()
}

/// Mac `OFF42Contact.normalizePhone`: `+` and the digits; 11 digits starting with 8 become `+7…`;
/// fewer than 7 digits give an empty string.
pub fn normalize_phone(raw: &str) -> String {
    let digits = phone_digits(raw);
    let n = digits.chars().count();
    if n < 7 {
        return String::new();
    }
    if n == 11 && digits.starts_with('8') {
        return format!("+7{}", &digits[1..]);
    }
    format!("+{digits}")
}

/// Mac `OFF42Contact.phoneHash`: lower-case hex SHA-256 of the UTF-8 normalised number; empty when the number
/// normalises to nothing. Used only for matching on the device; the address book is never uploaded.
pub fn phone_hash(raw: &str) -> String {
    let norm = normalize_phone(raw);
    if norm.is_empty() {
        return String::new();
    }
    Sha256::digest(norm.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Text folded for search: decomposed, combining marks removed, lower-case, and a few letters without a
/// decomposition mapped to their base (ø, ł, đ, ß, æ, œ, ı, þ). "Şükrü" and "sukru" fold the same.
pub fn fold_for_search(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.nfd() {
        if is_combining_mark(c) {
            continue;
        }
        for l in c.to_lowercase() {
            match l {
                'ø' => out.push('o'),
                'ł' => out.push('l'),
                'đ' | 'ð' => out.push('d'),
                'ß' => out.push_str("ss"),
                'æ' => out.push_str("ae"),
                'œ' => out.push_str("oe"),
                'ı' => out.push('i'),
                'þ' => out.push_str("th"),
                other => out.push(other),
            }
        }
    }
    out
}

/// A new random contact id: a version-4 UUID in upper case, like Swift `UUID().uuidString`.
pub fn new_contact_id() -> String {
    let mut b = [0u8; 16];
    if getrandom::fill(&mut b).is_err() {
        // No system randomness (should not happen): fall back to time-based bytes, still unique per call.
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let c = COUNTER.fetch_add(1, Ordering::Relaxed);
        let h = Sha256::digest(format!("{c}-{:p}", &b).as_bytes());
        b.copy_from_slice(&h[..16]);
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02X}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}
