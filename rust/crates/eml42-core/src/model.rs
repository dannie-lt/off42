//! Plain-data model shared by the parser, the store and the network code. Field names serialize in camelCase,
//! as the Mac app's `mailstore.json` does.

use serde::{Deserialize, Serialize};

use crate::address::Address;

/// One header field: the name as written and the unfolded raw value (RFC 2047 words not decoded).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Header {
    pub name: String,
    pub value: String,
}

/// IMAP system flags of a message.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Flags {
    /// `\Seen` — read.
    pub seen: bool,
    /// `\Flagged` — starred / important (the Mac's `isStarred`).
    pub flagged: bool,
    /// `\Answered`.
    pub answered: bool,
    /// `\Deleted` — marked for expunge.
    pub deleted: bool,
    /// `\Draft`.
    pub draft: bool,
}

impl Flags {
    /// IMAP flag atoms that are set (`\Seen`, `\Flagged`, …).
    pub fn to_imap(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.seen {
            v.push("\\Seen".to_string());
        }
        if self.flagged {
            v.push("\\Flagged".to_string());
        }
        if self.answered {
            v.push("\\Answered".to_string());
        }
        if self.deleted {
            v.push("\\Deleted".to_string());
        }
        if self.draft {
            v.push("\\Draft".to_string());
        }
        v
    }

    /// Flags from IMAP flag atoms (case-insensitive; keywords are ignored).
    pub fn from_imap<S: AsRef<str>>(flags: &[S]) -> Flags {
        let mut f = Flags::default();
        for s in flags {
            match s.as_ref().to_ascii_lowercase().as_str() {
                "\\seen" => f.seen = true,
                "\\flagged" => f.flagged = true,
                "\\answered" => f.answered = true,
                "\\deleted" => f.deleted = true,
                "\\draft" => f.draft = true,
                _ => {}
            }
        }
        f
    }
}

/// An attachment or inline part.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    /// File name (decoded); a generated one (`attachment-1.bin`) when the part has none.
    pub filename: String,
    /// Lower-case MIME type, `application/pdf`.
    pub mime_type: String,
    /// Decoded size in bytes.
    pub size: u64,
    /// `Content-ID` without angle brackets (referenced by `cid:` URLs in HTML), empty when absent.
    pub content_id: String,
    /// True for `Content-Disposition: inline` parts (pictures shown inside the HTML body).
    pub inline: bool,
    /// The decoded bytes. Empty in summaries and when bodies were not loaded.
    #[serde(default)]
    pub data: Vec<u8>,
}

/// A parsed message. Addresses are decoded; `date` is unix seconds (0 when the Date header is missing or broken).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    /// Store id (empty for messages that are not in a store).
    pub id: String,
    pub account_id: String,
    /// Mailbox path in the store (`INBOX`, `Sent`, …).
    pub mailbox: String,
    /// IMAP UID in that mailbox, if the message came from the server.
    pub uid: Option<u32>,
    /// `Message-ID` with angle brackets (`<abc@host>`), empty when absent.
    pub message_id: String,
    /// First id of `In-Reply-To`, with angle brackets.
    pub in_reply_to: Option<String>,
    /// Ids of `References`, oldest first, with angle brackets.
    pub references: Vec<String>,
    pub from: Vec<Address>,
    pub sender: Vec<Address>,
    pub reply_to: Vec<Address>,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    /// Only present in drafts and sent copies that kept it.
    pub bcc: Vec<Address>,
    /// Decoded subject (empty when absent).
    pub subject: String,
    /// Unix seconds.
    pub date: i64,
    /// The Date header as written.
    pub date_header: String,
    /// text/plain body (empty when the message only has HTML: see [`Message::display_text`]).
    pub text_body: String,
    /// text/html body.
    pub html_body: Option<String>,
    pub attachments: Vec<Attachment>,
    pub flags: Flags,
    /// Size of the raw message in bytes.
    pub size: u64,
    /// All header fields in order.
    pub headers: Vec<Header>,
}

impl Message {
    /// Parses raw RFC 5322 bytes. Never fails: broken input gives empty fields.
    pub fn parse(raw: &[u8]) -> Message {
        crate::mime::parse_message(raw)
    }

    /// The text to show or quote: the plain body, or the HTML converted to text when there is no plain body.
    pub fn display_text(&self) -> String {
        if self.text_body.trim().is_empty() {
            if let Some(h) = &self.html_body {
                return crate::html::html_to_text(h);
            }
        }
        self.text_body.clone()
    }

    /// The first 120 characters of the text, whitespace collapsed (the Mac's `snippet`).
    pub fn snippet(&self) -> String {
        let t = self.display_text();
        let collapsed = t.split_whitespace().collect::<Vec<_>>().join(" ");
        collapsed.chars().take(120).collect()
    }

    /// Value of the first header named `name` (case-insensitive), raw.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| h.value.as_str())
    }

    /// The summary kept in the store index.
    pub fn summary(&self) -> MessageSummary {
        MessageSummary {
            id: self.id.clone(),
            account_id: self.account_id.clone(),
            mailbox: self.mailbox.clone(),
            uid: self.uid,
            message_id: self.message_id.clone(),
            in_reply_to: self.in_reply_to.clone(),
            references: self.references.clone(),
            from: self.from.clone(),
            to: self.to.clone(),
            cc: self.cc.clone(),
            bcc: self.bcc.clone(),
            subject: self.subject.clone(),
            date: self.date,
            snippet: self.snippet(),
            flags: self.flags,
            size: self.size,
            attachment_names: self
                .attachments
                .iter()
                .filter(|a| !a.inline || a.content_id.is_empty())
                .map(|a| a.filename.clone())
                .collect(),
        }
    }
}

/// What the message list shows; kept in the store index without bodies.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageSummary {
    pub id: String,
    pub account_id: String,
    pub mailbox: String,
    pub uid: Option<u32>,
    pub message_id: String,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub from: Vec<Address>,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    #[serde(default)]
    pub bcc: Vec<Address>,
    pub subject: String,
    pub date: i64,
    pub snippet: String,
    pub flags: Flags,
    pub size: u64,
    /// File names of real attachments (inline pictures referenced by the HTML are left out).
    pub attachment_names: Vec<String>,
}

impl MessageSummary {
    pub fn has_attachments(&self) -> bool {
        !self.attachment_names.is_empty()
    }
}

/// How a connection is secured.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Security {
    /// By port: 993/465 implicit TLS, 143/587/25 STARTTLS, anything else implicit TLS.
    #[default]
    Auto,
    /// TLS from the first byte (IMAPS 993, SMTPS 465).
    Tls,
    /// Plain connection upgraded with STARTTLS; fails if the server does not offer it.
    StartTls,
    /// No encryption. Only for local test servers; never chosen automatically.
    Plain,
}

impl Security {
    /// `Auto` resolved for `port`.
    pub fn resolve(self, port: u16) -> Security {
        match self {
            Security::Auto => match port {
                143 | 587 | 25 => Security::StartTls,
                _ => Security::Tls,
            },
            other => other,
        }
    }
}

/// How the account signs in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AuthKind {
    /// Password or app password (IMAP LOGIN / AUTHENTICATE PLAIN, SMTP AUTH PLAIN / LOGIN).
    #[default]
    Password,
    /// OAuth 2.0 access token obtained by the host (SASL XOAUTH2).
    OAuth2,
}

/// The secret used for one connection.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credentials {
    pub username: String,
    /// Password, or the OAuth access token for [`AuthKind::OAuth2`].
    pub secret: String,
    pub kind: AuthKind,
}

impl Credentials {
    pub fn password(username: impl Into<String>, password: impl Into<String>) -> Self {
        Credentials { username: username.into(), secret: password.into(), kind: AuthKind::Password }
    }

    pub fn oauth2(username: impl Into<String>, access_token: impl Into<String>) -> Self {
        Credentials { username: username.into(), secret: access_token.into(), kind: AuthKind::OAuth2 }
    }
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &self.username)
            .field("secret", &"<redacted>")
            .field("kind", &self.kind)
            .finish()
    }
}

/// A mail account. The password is not part of it (see [`crate::SecretStore`]). The first nine fields have the
/// Mac `MailAccount` names.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Account {
    /// Stable id; [`crate::MailStore::add_account`] fills `acc-<email>` (the iOS form) when empty.
    pub id: String,
    pub display_name: String,
    pub email: String,
    /// Provider label (`Gmail`, `Outlook`, …) or the domain for own servers.
    pub provider: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub username: String,
    pub imap_security: Security,
    pub smtp_security: Security,
    pub auth: AuthKind,
    /// Signature appended by hosts when composing (plain text).
    pub signature: String,
    /// Additional addresses of this user (aliases), excluded from Reply All.
    pub aliases: Vec<String>,
}

impl Account {
    /// An account with the provider's servers for `email` ([`crate::detect_provider`]).
    pub fn for_email(email: &str, display_name: &str) -> Account {
        let p = crate::providers::detect_provider(email);
        Account {
            id: String::new(),
            display_name: if display_name.trim().is_empty() { email.to_string() } else { display_name.to_string() },
            email: email.trim().to_string(),
            provider: p.provider,
            imap_host: p.imap_host,
            imap_port: p.imap_port,
            smtp_host: p.smtp_host,
            smtp_port: p.smtp_port,
            username: email.trim().to_string(),
            imap_security: p.imap_security,
            smtp_security: p.smtp_security,
            auth: AuthKind::Password,
            signature: String::new(),
            aliases: Vec::new(),
        }
    }

    /// The sender address of this account.
    pub fn address(&self) -> Address {
        Address::new(if self.display_name == self.email { "" } else { &self.display_name }, &self.email)
    }

    /// The account's own addresses (email and aliases), lower-case.
    pub fn own_addresses(&self) -> Vec<String> {
        let mut v = vec![self.email.to_ascii_lowercase()];
        v.extend(self.aliases.iter().map(|a| a.to_ascii_lowercase()));
        v
    }
}

/// The role of a mailbox (IMAP special-use, RFC 6154, or the Mac's mailbox kinds).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MailboxRole {
    Inbox,
    Sent,
    Drafts,
    Trash,
    Archive,
    Junk,
    /// Local queue of messages waiting to be sent.
    Outbox,
    /// Gmail "All Mail" (`\All`) — skipped by sync by default (duplicates every folder).
    All,
    /// `\Flagged` virtual folder (Gmail "Starred") — skipped by sync by default.
    Flagged,
    #[default]
    Other,
}

/// A mailbox (folder) of an account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Mailbox {
    /// Full decoded path (`INBOX`, `[Gmail]/Sent Mail`, `Архив/2024`); the key in the store.
    pub path: String,
    /// Last path component, for display.
    pub name: String,
    /// Hierarchy delimiter (`/` or `.`), empty when flat.
    pub delimiter: String,
    pub role: MailboxRole,
    /// IMAP attributes as listed (`\HasChildren`, `\Noselect`, …).
    pub attributes: Vec<String>,
    /// False for `\Noselect` containers.
    pub selectable: bool,
    /// True for mailboxes that exist only in this store (Outbox, or Drafts/Sent/Trash when the server has none).
    pub local_only: bool,
    /// UIDVALIDITY seen at the last sync (0 = never synced).
    pub uid_validity: u32,
    /// UIDNEXT seen at the last sync.
    pub uid_next: u32,
    /// Number of messages in the store.
    pub total: u32,
    /// Number of unread messages in the store.
    pub unread: u32,
}

impl Mailbox {
    /// A local mailbox. Local paths start with `@` (`@outbox`, `@drafts`) so they never clash with server names.
    pub fn local(path: &str, name: &str, role: MailboxRole) -> Mailbox {
        Mailbox {
            path: path.to_string(),
            name: name.to_string(),
            delimiter: "/".into(),
            role,
            attributes: Vec::new(),
            selectable: true,
            local_only: true,
            ..Default::default()
        }
    }

    /// Role guessed from IMAP special-use attributes, then from well-known names (English, Russian, German …).
    pub fn role_for(path: &str, attributes: &[String]) -> MailboxRole {
        for a in attributes {
            match a.to_ascii_lowercase().as_str() {
                "\\sent" => return MailboxRole::Sent,
                "\\drafts" => return MailboxRole::Drafts,
                "\\trash" => return MailboxRole::Trash,
                "\\archive" => return MailboxRole::Archive,
                "\\junk" => return MailboxRole::Junk,
                "\\all" => return MailboxRole::All,
                "\\flagged" => return MailboxRole::Flagged,
                _ => {}
            }
        }
        if path.eq_ignore_ascii_case("INBOX") {
            return MailboxRole::Inbox;
        }
        let last = path.rsplit(['/', '.']).next().unwrap_or(path).to_lowercase();
        match last.as_str() {
            "sent"
            | "sent items"
            | "sent messages"
            | "sent mail"
            | "отправленные"
            | "gesendet"
            | "gesendete elemente"
            | "envoyés"
            | "enviados" => MailboxRole::Sent,
            "drafts" | "draft" | "черновики" | "entwürfe" | "brouillons" | "borradores" => {
                MailboxRole::Drafts
            }
            "trash" | "deleted" | "deleted items" | "deleted messages" | "bin" | "корзина" | "удаленные"
            | "удалённые" | "papierkorb" | "corbeille" | "papelera" => MailboxRole::Trash,
            "spam" | "junk" | "junk e-mail" | "junk email" | "bulk mail" | "спам" => MailboxRole::Junk,
            "archive" | "archives" | "архив" | "archiv" => MailboxRole::Archive,
            _ => MailboxRole::Other,
        }
    }
}
