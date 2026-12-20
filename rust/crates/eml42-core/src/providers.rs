//! Server settings of well-known providers, the same table as the Mac and iOS apps (`MailAccount.autoDetect`).

use serde::{Deserialize, Serialize};

use crate::model::Security;

/// Detected servers for an address.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSettings {
    /// `Gmail`, `iCloud`, `Outlook`, `Yandex`, `Mail.ru`, `Rambler`, `Fastmail`, `Yahoo`, `Zoho`, or the domain.
    pub provider: String,
    /// False when the servers are only guessed (`imap.<domain>` / `smtp.<domain>`).
    pub known: bool,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_security: Security,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_security: Security,
    /// Where the user creates an app password, if the provider needs one.
    pub help_url: String,
    /// The provider stores sent mail itself (Gmail): do not APPEND a copy to Sent.
    pub saves_sent_copy: bool,
}

fn known(provider: &str, imap: &str, smtp: &str, smtp_port: u16, help: &str) -> ProviderSettings {
    ProviderSettings {
        provider: provider.into(),
        known: true,
        imap_host: imap.into(),
        imap_port: 993,
        imap_security: Security::Tls,
        smtp_host: smtp.into(),
        smtp_port,
        smtp_security: if smtp_port == 587 { Security::StartTls } else { Security::Tls },
        help_url: help.into(),
        saves_sent_copy: provider == "Gmail",
    }
}

/// The servers for `email` by its domain; other domains get `imap.<domain>:993` and `smtp.<domain>:465`.
pub fn detect_provider(email: &str) -> ProviderSettings {
    let domain = email.trim().to_lowercase().rsplit('@').next().unwrap_or("").to_string();
    match domain.as_str() {
        "gmail.com" | "googlemail.com" => {
            known("Gmail", "imap.gmail.com", "smtp.gmail.com", 465, "https://myaccount.google.com/apppasswords")
        }
        "icloud.com" | "me.com" | "mac.com" => {
            known("iCloud", "imap.mail.me.com", "smtp.mail.me.com", 587, "https://appleid.apple.com/account/manage")
        }
        "outlook.com" | "hotmail.com" | "live.com" | "msn.com" => known(
            "Outlook",
            "outlook.office365.com",
            "smtp.office365.com",
            587,
            "https://account.live.com/proofs/manage/additional",
        ),
        "yandex.ru" | "yandex.com" | "ya.ru" => {
            known("Yandex", "imap.yandex.ru", "smtp.yandex.ru", 465, "https://id.yandex.ru/security/app-passwords")
        }
        "mail.ru" | "inbox.ru" | "list.ru" | "bk.ru" => {
            known("Mail.ru", "imap.mail.ru", "smtp.mail.ru", 465, "https://account.mail.ru/user/2-step-auth/passwords/")
        }
        "rambler.ru" => known("Rambler", "imap.rambler.ru", "smtp.rambler.ru", 465, ""),
        "fastmail.com" | "fastmail.fm" => known(
            "Fastmail",
            "imap.fastmail.com",
            "smtp.fastmail.com",
            465,
            "https://app.fastmail.com/settings/security/tokens",
        ),
        "yahoo.com" => known("Yahoo", "imap.mail.yahoo.com", "smtp.mail.yahoo.com", 465, ""),
        "zoho.com" => known("Zoho", "imap.zoho.com", "smtp.zoho.com", 465, ""),
        _ => {
            let host = if domain.is_empty() { "example.com".to_string() } else { domain.clone() };
            ProviderSettings {
                provider: host.clone(),
                known: false,
                imap_host: format!("imap.{host}"),
                imap_port: 993,
                imap_security: Security::Tls,
                smtp_host: format!("smtp.{host}"),
                smtp_port: 465,
                smtp_security: Security::Tls,
                help_url: String::new(),
                saves_sent_copy: false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_matches_apple_apps() {
        let g = detect_provider("Someone@GMail.com ");
        assert_eq!((g.imap_host.as_str(), g.smtp_port, g.smtp_security), ("imap.gmail.com", 465, Security::Tls));
        assert!(g.saves_sent_copy);
        let o = detect_provider("x@hotmail.com");
        assert_eq!(
            (o.smtp_host.as_str(), o.smtp_port, o.smtp_security),
            ("smtp.office365.com", 587, Security::StartTls)
        );
        assert_eq!(detect_provider("a@ya.ru").provider, "Yandex");
        assert_eq!(detect_provider("a@bk.ru").imap_host, "imap.mail.ru");
        assert_eq!(detect_provider("a@me.com").smtp_port, 587);
        let own = detect_provider("boss@dannie.cc");
        assert!(!own.known);
        assert_eq!((own.imap_host.as_str(), own.smtp_host.as_str()), ("imap.dannie.cc", "smtp.dannie.cc"));
    }
}
