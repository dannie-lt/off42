//! COM42 terms of use (`https://off42.cc/<language>/terms/`).
//!
//! App stores require that users of calls and chats accept terms with the rules and the way to report before they
//! create or share content. COM42 asks once per version of the terms, for guests too, before the first message,
//! file, reaction, room or call (starting, joining by link or answering): hosts check
//! [`TermsState::needs_acceptance`] and run the action only after [`TermsState::accept`]. The acceptance is kept in
//! `terms.json` in the app's data folder, shared by the signed-in user and guests on this device. A different
//! [`TERMS_VERSION`] asks again. The version is the effective date of the published terms, exactly as the Mac and iOS
//! apps name it (`ComTerms.version` in Sources/COM42/ComTerms.swift).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::util::write_atomic;
use crate::ComError;

/// The version of the published terms: the date it took effect (off42-site `terms.updated`), the same string as the
/// Swift apps' `ComTerms.version`. Change it with every new version; any other accepted version asks again.
pub const TERMS_VERSION: &str = "2026-12-20";
/// The file in the app's data folder.
pub const TERMS_FILE: &str = "terms.json";
/// The site's language paths: the twenty OFF42 languages, written as the site writes them.
pub const TERMS_LANGUAGES: [&str; 20] = [
    "en", "zh-Hans", "zh-Hant", "es", "ar", "fr", "pt", "id", "ru", "de", "ja", "vi", "tr", "fil", "ko", "th", "it",
    "pl", "ms", "hu",
];

/// The site language for a language code or locale (`ru`, `pt-BR`, `zh_TW`, `zh-Hans-CN`, Android's `in` and `tl`,
/// any case); `en` for languages the site does not have.
pub fn terms_language(code: &str) -> &'static str {
    let lower = code.trim().replace('_', "-").to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('-').filter(|p| !p.is_empty()).collect();
    let Some(base) = parts.first().copied() else {
        return "en";
    };
    if base == "zh" {
        if parts.contains(&"hant") {
            return "zh-Hant";
        }
        if parts.contains(&"hans") {
            return "zh-Hans";
        }
        return if parts.iter().any(|p| matches!(*p, "tw" | "hk" | "mo")) { "zh-Hant" } else { "zh-Hans" };
    }
    let base = match base {
        "in" => "id",
        "tl" => "fil",
        other => other,
    };
    TERMS_LANGUAGES.iter().copied().find(|l| *l == base).unwrap_or("en")
}

/// `https://off42.cc/<language>/terms/` in the site language matching `lang` (English when the site lacks it).
pub fn terms_url(lang: &str) -> String {
    format!("https://off42.cc/{}/terms/", terms_language(lang))
}

/// The accepted version and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TermsAcceptance {
    pub version: String,
    pub accepted_at_ms: i64,
}

/// Whether this device accepted the terms (`terms.json`).
#[derive(Debug, Clone, Default)]
pub struct TermsState {
    path: Option<PathBuf>,
    accepted: Option<TermsAcceptance>,
}

impl TermsState {
    /// Reads `<dir>/terms.json`. A missing file means not accepted; a damaged one is reported.
    pub fn open(dir: &Path) -> Result<Self, ComError> {
        let path = dir.join(TERMS_FILE);
        let accepted = match std::fs::read(&path) {
            Ok(data) => Some(serde_json::from_slice(&data).map_err(|e| ComError::Json(e.to_string()))?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(ComError::io(&path, e)),
        };
        Ok(TermsState { path: Some(path), accepted })
    }

    /// Not saved (web hosts keep [`TermsState::to_json`] themselves).
    pub fn in_memory() -> Self {
        TermsState::default()
    }

    /// `{"version":"2026-12-20","acceptedAtMs":…}` or `null`.
    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.accepted).unwrap_or_else(|_| "null".into())
    }

    /// An in-memory state from [`TermsState::to_json`] text ("" or `null` = not accepted).
    pub fn from_json(text: &str) -> Result<Self, ComError> {
        if text.trim().is_empty() {
            return Ok(TermsState::in_memory());
        }
        let accepted = serde_json::from_str(text).map_err(|e| ComError::Json(e.to_string()))?;
        Ok(TermsState { path: None, accepted })
    }

    pub fn accepted(&self) -> Option<TermsAcceptance> {
        self.accepted.clone()
    }

    /// True until the current [`TERMS_VERSION`] is accepted (nothing accepted, or another version).
    pub fn needs_acceptance(&self) -> bool {
        self.needs_acceptance_for(TERMS_VERSION)
    }

    /// [`TermsState::needs_acceptance`] for a given current version.
    pub fn needs_acceptance_for(&self, version: &str) -> bool {
        self.accepted.as_ref().is_none_or(|a| a.version != version)
    }

    /// An older version was accepted: the sheet says that the terms changed.
    pub fn accepted_older_version(&self) -> bool {
        self.accepted.as_ref().is_some_and(|a| a.version != TERMS_VERSION)
    }

    /// "I Agree": records the current version and saves it (atomically) when opened from a folder.
    pub fn accept(&mut self, now_ms: i64) -> Result<TermsAcceptance, ComError> {
        let a = TermsAcceptance { version: TERMS_VERSION.to_string(), accepted_at_ms: now_ms };
        if let Some(path) = &self.path {
            let text = serde_json::to_string(&a).map_err(|e| ComError::Json(e.to_string()))?;
            write_atomic(path, text.as_bytes())?;
        }
        self.accepted = Some(a.clone());
        Ok(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_language_paths() {
        assert_eq!(terms_url("en"), "https://off42.cc/en/terms/");
        assert_eq!(terms_url("ru"), "https://off42.cc/ru/terms/");
        assert_eq!(terms_url("zh-Hans"), "https://off42.cc/zh-Hans/terms/");
        assert_eq!(terms_url("zh_TW"), "https://off42.cc/zh-Hant/terms/");
        assert_eq!(terms_url("ZH-HANT"), "https://off42.cc/zh-Hant/terms/");
        assert_eq!(terms_url("zh"), "https://off42.cc/zh-Hans/terms/");
        assert_eq!(terms_url("pt-BR"), "https://off42.cc/pt/terms/");
        assert_eq!(terms_url("in"), "https://off42.cc/id/terms/");
        assert_eq!(terms_url("tl-PH"), "https://off42.cc/fil/terms/");
        assert_eq!(terms_url("nl"), "https://off42.cc/en/terms/");
        assert_eq!(terms_url(""), "https://off42.cc/en/terms/");
        for l in TERMS_LANGUAGES {
            assert_eq!(terms_language(l), l, "every site language maps to itself");
        }
    }

    #[test]
    fn acceptance_is_saved_and_a_newer_version_asks_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = TermsState::open(dir.path()).unwrap();
        assert!(t.needs_acceptance() && t.accepted().is_none() && !t.accepted_older_version());
        let a = t.accept(1_800_000_000_000).unwrap();
        assert_eq!(a, TermsAcceptance { version: TERMS_VERSION.into(), accepted_at_ms: 1_800_000_000_000 });
        assert!(!t.needs_acceptance());
        let again = TermsState::open(dir.path()).unwrap();
        assert_eq!(again.accepted(), Some(a), "saved in terms.json");
        assert!(!again.needs_acceptance());
        assert!(again.needs_acceptance_for("2099-01-01"), "a newer version asks again");
        // A file from an older version.
        std::fs::write(dir.path().join(TERMS_FILE), r#"{"version":"2026-01-01","acceptedAtMs":5}"#).unwrap();
        let old = TermsState::open(dir.path()).unwrap();
        assert!(old.needs_acceptance() && old.accepted_older_version());
        std::fs::write(dir.path().join(TERMS_FILE), "{broken").unwrap();
        assert!(matches!(TermsState::open(dir.path()), Err(ComError::Json(_))));
        assert_eq!(std::fs::read_to_string(dir.path().join(TERMS_FILE)).unwrap(), "{broken", "not overwritten");
    }

    #[test]
    fn json_round_trip_for_web_hosts() {
        let mut t = TermsState::in_memory();
        assert_eq!(t.to_json(), "null");
        assert!(TermsState::from_json("null").unwrap().needs_acceptance());
        assert!(TermsState::from_json("").unwrap().needs_acceptance());
        t.accept(42).unwrap();
        let back = TermsState::from_json(&t.to_json()).unwrap();
        assert_eq!(back.accepted(), Some(TermsAcceptance { version: TERMS_VERSION.into(), accepted_at_ms: 42 }));
        assert!(TermsState::from_json("[").is_err());
    }
}
