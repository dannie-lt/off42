//! EML42 (mail) for Android over eml42-core: `MailEngine` keeps the local store (accounts, mailboxes, messages,
//! drafts, outbox) in a folder of the app; IMAP sync and SMTP sending run through the same object (not in the iOS
//! store engine, which has no networking). Free functions parse, build and split messages without a store.
//!
//! Every call is blocking. Kotlin calls the engine from a background dispatcher (`Dispatchers.IO`); `sync_account`,
//! `send_outbox`, `send` and `test_account` hold the engine for the length of the network exchange, so other calls
//! wait until they finish.

use std::sync::{Arc, Mutex};

use eml42_core as core;

use crate::comm::{invalid, lock, CommResult};

// MARK: - Records

/// A mail address; `name` may be empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MailAddress {
    pub name: String,
    pub email: String,
}

impl From<core::Address> for MailAddress {
    fn from(a: core::Address) -> Self {
        Self { name: a.name, email: a.email }
    }
}

impl From<MailAddress> for core::Address {
    fn from(a: MailAddress) -> Self {
        core::Address { name: a.name, email: a.email }
    }
}

fn addrs(list: Vec<core::Address>) -> Vec<MailAddress> {
    list.into_iter().map(Into::into).collect()
}

fn core_addrs(list: Vec<MailAddress>) -> Vec<core::Address> {
    list.into_iter().map(Into::into).collect()
}

/// IMAP system flags.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Record)]
pub struct MailFlags {
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub deleted: bool,
    pub draft: bool,
}

impl From<core::Flags> for MailFlags {
    fn from(f: core::Flags) -> Self {
        Self { seen: f.seen, flagged: f.flagged, answered: f.answered, deleted: f.deleted, draft: f.draft }
    }
}

impl From<MailFlags> for core::Flags {
    fn from(f: MailFlags) -> Self {
        core::Flags { seen: f.seen, flagged: f.flagged, answered: f.answered, deleted: f.deleted, draft: f.draft }
    }
}

/// Connection security; `Auto` picks STARTTLS on ports 143, 587 and 25 and TLS otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum MailSecurity {
    #[default]
    Auto,
    Tls,
    StartTls,
    Plain,
}

impl From<core::Security> for MailSecurity {
    fn from(s: core::Security) -> Self {
        match s {
            core::Security::Auto => Self::Auto,
            core::Security::Tls => Self::Tls,
            core::Security::StartTls => Self::StartTls,
            core::Security::Plain => Self::Plain,
        }
    }
}

impl From<MailSecurity> for core::Security {
    fn from(s: MailSecurity) -> Self {
        match s {
            MailSecurity::Auto => Self::Auto,
            MailSecurity::Tls => Self::Tls,
            MailSecurity::StartTls => Self::StartTls,
            MailSecurity::Plain => Self::Plain,
        }
    }
}

/// How the account signs in: an (app) password, or an OAuth 2 access token (XOAUTH2) the app obtained itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum MailAuthKind {
    #[default]
    Password,
    OAuth2,
}

impl From<core::AuthKind> for MailAuthKind {
    fn from(a: core::AuthKind) -> Self {
        match a {
            core::AuthKind::Password => Self::Password,
            core::AuthKind::OAuth2 => Self::OAuth2,
        }
    }
}

impl From<MailAuthKind> for core::AuthKind {
    fn from(a: MailAuthKind) -> Self {
        match a {
            MailAuthKind::Password => Self::Password,
            MailAuthKind::OAuth2 => Self::OAuth2,
        }
    }
}

/// A mail account (no password: see `MailEngine::set_password`).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MailAccount {
    /// Empty for a new account: `add_account` assigns one.
    pub id: String,
    pub display_name: String,
    pub email: String,
    /// "Gmail", "iCloud", ... or the domain.
    pub provider: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub username: String,
    pub imap_security: MailSecurity,
    pub smtp_security: MailSecurity,
    pub auth: MailAuthKind,
    pub signature: String,
    pub aliases: Vec<String>,
}

impl From<core::Account> for MailAccount {
    fn from(a: core::Account) -> Self {
        Self {
            id: a.id,
            display_name: a.display_name,
            email: a.email,
            provider: a.provider,
            imap_host: a.imap_host,
            imap_port: a.imap_port,
            smtp_host: a.smtp_host,
            smtp_port: a.smtp_port,
            username: a.username,
            imap_security: a.imap_security.into(),
            smtp_security: a.smtp_security.into(),
            auth: a.auth.into(),
            signature: a.signature,
            aliases: a.aliases,
        }
    }
}

impl From<MailAccount> for core::Account {
    fn from(a: MailAccount) -> Self {
        core::Account {
            id: a.id,
            display_name: a.display_name,
            email: a.email,
            provider: a.provider,
            imap_host: a.imap_host,
            imap_port: a.imap_port,
            smtp_host: a.smtp_host,
            smtp_port: a.smtp_port,
            username: a.username,
            imap_security: a.imap_security.into(),
            smtp_security: a.smtp_security.into(),
            auth: a.auth.into(),
            signature: a.signature,
            aliases: a.aliases,
        }
    }
}

/// What a mailbox is for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum MailboxRole {
    Inbox,
    Sent,
    Drafts,
    Trash,
    Archive,
    Junk,
    Outbox,
    All,
    Flagged,
    #[default]
    Other,
}

impl From<core::MailboxRole> for MailboxRole {
    fn from(r: core::MailboxRole) -> Self {
        use core::MailboxRole as R;
        match r {
            R::Inbox => Self::Inbox,
            R::Sent => Self::Sent,
            R::Drafts => Self::Drafts,
            R::Trash => Self::Trash,
            R::Archive => Self::Archive,
            R::Junk => Self::Junk,
            R::Outbox => Self::Outbox,
            R::All => Self::All,
            R::Flagged => Self::Flagged,
            R::Other => Self::Other,
        }
    }
}

impl From<MailboxRole> for core::MailboxRole {
    fn from(r: MailboxRole) -> Self {
        use core::MailboxRole as R;
        match r {
            MailboxRole::Inbox => R::Inbox,
            MailboxRole::Sent => R::Sent,
            MailboxRole::Drafts => R::Drafts,
            MailboxRole::Trash => R::Trash,
            MailboxRole::Archive => R::Archive,
            MailboxRole::Junk => R::Junk,
            MailboxRole::Outbox => R::Outbox,
            MailboxRole::All => R::All,
            MailboxRole::Flagged => R::Flagged,
            MailboxRole::Other => R::Other,
        }
    }
}

/// A mailbox with its counts. Local mailboxes (`local_only`) have paths starting with `@` (`@outbox`, ...).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct Mailbox {
    pub path: String,
    pub name: String,
    pub delimiter: String,
    pub role: MailboxRole,
    pub attributes: Vec<String>,
    pub selectable: bool,
    pub local_only: bool,
    pub total: u32,
    pub unread: u32,
}

impl From<core::Mailbox> for Mailbox {
    fn from(m: core::Mailbox) -> Self {
        Self {
            path: m.path,
            name: m.name,
            delimiter: m.delimiter,
            role: m.role.into(),
            attributes: m.attributes,
            selectable: m.selectable,
            local_only: m.local_only,
            total: m.total,
            unread: m.unread,
        }
    }
}

/// A message in a list (no bodies).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MailSummary {
    /// Store id: pass it to `message`, `set_flags`, `move_message`, ...
    pub id: String,
    pub account_id: String,
    pub mailbox: String,
    pub message_id: String,
    pub in_reply_to: Option<String>,
    pub from: Vec<MailAddress>,
    pub to: Vec<MailAddress>,
    pub cc: Vec<MailAddress>,
    pub bcc: Vec<MailAddress>,
    pub subject: String,
    /// Unix seconds.
    pub date: i64,
    pub snippet: String,
    pub flags: MailFlags,
    pub size: u64,
    pub attachment_names: Vec<String>,
}

impl From<core::MessageSummary> for MailSummary {
    fn from(m: core::MessageSummary) -> Self {
        Self {
            id: m.id,
            account_id: m.account_id,
            mailbox: m.mailbox,
            message_id: m.message_id,
            in_reply_to: m.in_reply_to,
            from: addrs(m.from),
            to: addrs(m.to),
            cc: addrs(m.cc),
            bcc: addrs(m.bcc),
            subject: m.subject,
            date: m.date,
            snippet: m.snippet,
            flags: m.flags.into(),
            size: m.size,
            attachment_names: m.attachment_names,
        }
    }
}

/// An attachment of a message without its bytes (`MailEngine::attachment` or `mail_attachment` read them by index).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MailAttachmentInfo {
    pub index: u32,
    pub filename: String,
    pub mime_type: String,
    pub size: u64,
    /// For inline parts referenced from the HTML as `cid:` (without angle brackets); empty otherwise.
    pub content_id: String,
    pub inline: bool,
}

/// A header field as written.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MailHeader {
    pub name: String,
    pub value: String,
}

/// A whole message: bodies, attachment metadata and every header.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MailMessage {
    pub id: String,
    pub account_id: String,
    pub mailbox: String,
    pub message_id: String,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub from: Vec<MailAddress>,
    pub sender: Vec<MailAddress>,
    pub reply_to: Vec<MailAddress>,
    pub to: Vec<MailAddress>,
    pub cc: Vec<MailAddress>,
    pub bcc: Vec<MailAddress>,
    pub subject: String,
    pub date: i64,
    pub date_header: String,
    pub text_body: String,
    pub html_body: Option<String>,
    /// The text to show: the plain body, or the HTML converted to text when there is none.
    pub display_text: String,
    pub attachments: Vec<MailAttachmentInfo>,
    pub flags: MailFlags,
    pub size: u64,
    pub headers: Vec<MailHeader>,
}

impl From<core::Message> for MailMessage {
    fn from(m: core::Message) -> Self {
        let display_text = m.display_text();
        Self {
            attachments: m
                .attachments
                .iter()
                .enumerate()
                .map(|(i, a)| MailAttachmentInfo {
                    index: i as u32,
                    filename: a.filename.clone(),
                    mime_type: a.mime_type.clone(),
                    size: a.size,
                    content_id: a.content_id.clone(),
                    inline: a.inline,
                })
                .collect(),
            headers: m.headers.into_iter().map(|h| MailHeader { name: h.name, value: h.value }).collect(),
            id: m.id,
            account_id: m.account_id,
            mailbox: m.mailbox,
            message_id: m.message_id,
            in_reply_to: m.in_reply_to,
            references: m.references,
            from: addrs(m.from),
            sender: addrs(m.sender),
            reply_to: addrs(m.reply_to),
            to: addrs(m.to),
            cc: addrs(m.cc),
            bcc: addrs(m.bcc),
            subject: m.subject,
            date: m.date,
            date_header: m.date_header,
            text_body: m.text_body,
            html_body: m.html_body,
            display_text,
            flags: m.flags.into(),
            size: m.size,
        }
    }
}

/// A conversation.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MailThread {
    /// The store id of the oldest message.
    pub id: String,
    pub subject: String,
    /// Store ids, oldest first.
    pub message_ids: Vec<String>,
    pub last_date: i64,
    pub unread: u32,
    pub flagged: bool,
    pub has_attachments: bool,
    /// Sender display names in order of first appearance.
    pub participants: Vec<String>,
}

impl From<core::Thread> for MailThread {
    fn from(t: core::Thread) -> Self {
        Self {
            id: t.id,
            subject: t.subject,
            message_ids: t.message_ids,
            last_date: t.last_date,
            unread: t.unread,
            flagged: t.flagged,
            has_attachments: t.has_attachments,
            participants: t.participants,
        }
    }
}

/// An attachment of a message being written.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MailDraftAttachment {
    pub filename: String,
    /// Empty: guessed from the file name.
    pub mime_type: String,
    pub data: Vec<u8>,
    /// With `inline`, referenced from the HTML body as `cid:<content_id>`.
    pub content_id: String,
    pub inline: bool,
}

/// A message being written. Bcc recipients are never written to the sent message's headers.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MailDraft {
    /// Empty email: the account's address.
    pub from: MailAddress,
    pub to: Vec<MailAddress>,
    pub cc: Vec<MailAddress>,
    pub bcc: Vec<MailAddress>,
    pub reply_to: Vec<MailAddress>,
    pub subject: String,
    pub text_body: String,
    pub html_body: Option<String>,
    pub attachments: Vec<MailDraftAttachment>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    /// Extra header fields (ASCII values), e.g. `X-Priority`.
    pub extra_headers: Vec<MailHeader>,
}

impl From<core::Draft> for MailDraft {
    fn from(d: core::Draft) -> Self {
        Self {
            from: d.from.into(),
            to: addrs(d.to),
            cc: addrs(d.cc),
            bcc: addrs(d.bcc),
            reply_to: addrs(d.reply_to),
            subject: d.subject,
            text_body: d.text_body,
            html_body: d.html_body,
            attachments: d
                .attachments
                .into_iter()
                .map(|a| MailDraftAttachment {
                    filename: a.filename,
                    mime_type: a.mime_type,
                    data: a.data,
                    content_id: a.content_id,
                    inline: a.inline,
                })
                .collect(),
            in_reply_to: d.in_reply_to,
            references: d.references,
            extra_headers: d.extra_headers.into_iter().map(|h| MailHeader { name: h.name, value: h.value }).collect(),
        }
    }
}

impl From<MailDraft> for core::Draft {
    fn from(d: MailDraft) -> Self {
        core::Draft {
            from: d.from.into(),
            to: core_addrs(d.to),
            cc: core_addrs(d.cc),
            bcc: core_addrs(d.bcc),
            reply_to: core_addrs(d.reply_to),
            subject: d.subject,
            text_body: d.text_body,
            html_body: d.html_body,
            attachments: d
                .attachments
                .into_iter()
                .map(|a| core::Attachment {
                    size: a.data.len() as u64,
                    filename: a.filename,
                    mime_type: a.mime_type,
                    content_id: a.content_id,
                    inline: a.inline,
                    data: a.data,
                })
                .collect(),
            in_reply_to: d.in_reply_to,
            references: d.references,
            extra_headers: d.extra_headers.into_iter().map(|h| core::Header { name: h.name, value: h.value }).collect(),
        }
    }
}

/// A composed message.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MailBuilt {
    /// RFC 5322 bytes with CRLF line ends (an `.eml` file).
    pub raw: Vec<u8>,
    pub message_id: String,
    pub envelope_from: String,
    pub recipients: Vec<String>,
}

/// Which answer to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MailReplyKind {
    Reply,
    ReplyAll,
    Forward,
}

impl From<MailReplyKind> for core::ReplyKind {
    fn from(k: MailReplyKind) -> Self {
        match k {
            MailReplyKind::Reply => Self::Reply,
            MailReplyKind::ReplyAll => Self::ReplyAll,
            MailReplyKind::Forward => Self::Forward,
        }
    }
}

/// Localized texts of a reply or forward. Empty strings use the English defaults.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MailReplyTexts {
    /// Attribution line, placeholders `{date}`, `{name}`, `{email}`, `{subject}` ("On {date}, {name} wrote:").
    pub attribution: String,
    /// Forward header, also `{from}`, `{to}` (lines separated by "\n").
    pub forward_header: String,
    /// The original's date as the app shows it; empty uses the Date header.
    pub date_text: String,
}

/// Server settings of a provider (Gmail, iCloud, Outlook, Yandex, Mail.ru, ...), or guessed ones.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MailProvider {
    pub provider: String,
    /// False when the servers are only guessed (`imap.<domain>` / `smtp.<domain>`).
    pub known: bool,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_security: MailSecurity,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_security: MailSecurity,
    /// Where the user creates an app password, if the provider needs one.
    pub help_url: String,
    /// The provider keeps sent mail itself (Gmail).
    pub saves_sent_copy: bool,
}

/// What a sync changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MailSyncReport {
    pub mailboxes_synced: u32,
    pub new_messages: u32,
    pub flags_updated: u32,
    pub removed: u32,
    /// Offline changes applied on the server.
    pub pushed: u32,
    /// Non-fatal problems; the sync went on.
    pub errors: Vec<String>,
}

/// A message the outbox could not send (it stays in the Outbox).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MailSendFailure {
    pub id: String,
    pub error: String,
}

/// What sending the outbox did.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MailOutboxReport {
    /// Store ids of the sent copies in Sent (empty strings where the provider keeps the copy itself).
    pub sent: Vec<String>,
    pub failed: Vec<MailSendFailure>,
}

fn summaries(list: Vec<core::MessageSummary>) -> Vec<MailSummary> {
    list.into_iter().map(Into::into).collect()
}

fn build_options(now_unix: i64, tz_offset_minutes: i32) -> core::BuildOptions {
    core::BuildOptions::at(now_unix, tz_offset_minutes)
}

// MARK: - Engine

/// The mail store of all accounts in one folder (`accounts.json`, `accounts/<key>/...`, passwords in `secrets/`,
/// readable only by the app). Thread-safe; every call blocks.
/// Account passwords and tokens kept by the app (Android: encrypted with an Android Keystore key). Called on the
/// thread that called the engine; throw `CommException.Io` for a failure.
#[uniffi::export(with_foreign)]
pub trait MailSecrets: Send + Sync {
    fn get(&self, account_id: String) -> CommResult<Option<String>>;
    fn set(&self, account_id: String, secret: String) -> CommResult<()>;
    fn delete(&self, account_id: String) -> CommResult<()>;
}

struct ForeignSecrets(Arc<dyn MailSecrets>);

fn secret_error(e: crate::comm::CommError) -> core::MailError {
    core::MailError::Io(e.to_string())
}

impl core::SecretStore for ForeignSecrets {
    fn get(&self, account_id: &str) -> core::Result<Option<String>> {
        self.0.get(account_id.to_string()).map_err(secret_error)
    }
    fn set(&self, account_id: &str, secret: &str) -> core::Result<()> {
        self.0.set(account_id.to_string(), secret.to_string()).map_err(secret_error)
    }
    fn delete(&self, account_id: &str) -> core::Result<()> {
        self.0.delete(account_id.to_string()).map_err(secret_error)
    }
}

#[derive(uniffi::Object)]
pub struct MailEngine {
    store: Mutex<core::MailStore>,
}

impl MailEngine {
    fn with<T>(&self, f: impl FnOnce(&mut core::MailStore) -> core::Result<T>) -> CommResult<T> {
        f(&mut lock(&self.store)).map_err(Into::into)
    }
}

#[uniffi::export]
impl MailEngine {
    /// Opens (or creates) the store in `dir` (Android: `filesDir/EML42`). A damaged index fails with `Format`
    /// instead of starting empty.
    #[uniffi::constructor]
    pub fn open(dir: String) -> CommResult<Arc<Self>> {
        let store = core::MailStore::open(std::path::Path::new(&dir))?;
        Ok(Arc::new(Self { store: Mutex::new(store) }))
    }

    /// Opens the store like `open`, with account passwords and tokens kept by the app (`MailSecrets`, Android:
    /// encrypted with a key in the Android Keystore) instead of the unencrypted files in `secrets/`.
    #[uniffi::constructor]
    pub fn open_with_secrets(dir: String, secrets: Arc<dyn MailSecrets>) -> CommResult<Arc<Self>> {
        let store =
            core::MailStore::open_with_secrets(std::path::Path::new(&dir), Box::new(ForeignSecrets(secrets)))?;
        Ok(Arc::new(Self { store: Mutex::new(store) }))
    }

    pub fn dir(&self) -> String {
        lock(&self.store).dir().to_string_lossy().into_owned()
    }

    // Accounts

    pub fn accounts(&self) -> Vec<MailAccount> {
        lock(&self.store).accounts().into_iter().map(Into::into).collect()
    }

    pub fn account(&self, id: String) -> CommResult<MailAccount> {
        self.with(|s| s.account(&id)).map(Into::into)
    }

    /// Adds an account; an empty `id` gets a new one. Returns the stored account.
    pub fn add_account(&self, account: MailAccount) -> CommResult<MailAccount> {
        self.with(|s| s.add_account(account.into())).map(Into::into)
    }

    /// Adds an account for an address with the provider's servers filled in (`mail_detect_provider`).
    pub fn add_account_for_email(&self, email: String, display_name: String) -> CommResult<MailAccount> {
        if email.trim().is_empty() || !email.contains('@') {
            return Err(invalid(format!("Not a mail address: {email}")));
        }
        self.with(|s| s.add_account(core::Account::for_email(&email, &display_name))).map(Into::into)
    }

    pub fn update_account(&self, account: MailAccount) -> CommResult<()> {
        self.with(|s| s.update_account(account.into()))
    }

    /// Removes the account, its messages and its password.
    pub fn remove_account(&self, id: String) -> CommResult<()> {
        self.with(|s| s.remove_account(&id))
    }

    /// Stores the account's password or app password (or OAuth access token) in `secrets/`, unencrypted, readable
    /// only by the app.
    pub fn set_password(&self, account_id: String, secret: String) -> CommResult<()> {
        self.with(|s| {
            s.account(&account_id)?;
            s.set_secret(&account_id, &secret)
        })
    }

    pub fn has_password(&self, account_id: String) -> CommResult<bool> {
        self.with(|s| Ok(s.secret(&account_id)?.is_some_and(|p| !p.is_empty())))
    }

    // Mailboxes

    pub fn mailboxes(&self, account_id: String) -> CommResult<Vec<Mailbox>> {
        self.with(|s| s.mailboxes(&account_id)).map(|v| v.into_iter().map(Into::into).collect())
    }

    /// The mailbox with a role, created locally when the server has none.
    pub fn ensure_mailbox(&self, account_id: String, role: MailboxRole) -> CommResult<Mailbox> {
        self.with(|s| s.ensure_mailbox(&account_id, role.into())).map(Into::into)
    }

    pub fn create_local_mailbox(&self, account_id: String, path: String) -> CommResult<Mailbox> {
        self.with(|s| s.create_local_mailbox(&account_id, &path)).map(Into::into)
    }

    // Messages

    /// The messages of a mailbox, newest first.
    pub fn messages(&self, account_id: String, mailbox: String) -> CommResult<Vec<MailSummary>> {
        self.with(|s| s.messages(&account_id, &mailbox)).map(summaries)
    }

    pub fn all_messages(&self, account_id: String) -> CommResult<Vec<MailSummary>> {
        self.with(|s| s.all_messages(&account_id)).map(summaries)
    }

    pub fn flagged_messages(&self, account_id: String) -> CommResult<Vec<MailSummary>> {
        self.with(|s| s.flagged_messages(&account_id)).map(summaries)
    }

    pub fn outbox(&self, account_id: String) -> CommResult<Vec<MailSummary>> {
        self.with(|s| s.outbox(&account_id)).map(summaries)
    }

    pub fn summary(&self, account_id: String, id: String) -> CommResult<MailSummary> {
        self.with(|s| s.summary(&account_id, &id)).map(Into::into)
    }

    /// The whole message with bodies and attachment metadata.
    pub fn message(&self, account_id: String, id: String) -> CommResult<MailMessage> {
        self.with(|s| s.message(&account_id, &id)).map(Into::into)
    }

    /// The message's bytes (save as `.eml`).
    pub fn raw_message(&self, account_id: String, id: String) -> CommResult<Vec<u8>> {
        self.with(|s| s.raw_message(&account_id, &id))
    }

    /// The bytes of attachment `index` (`MailAttachmentInfo::index`).
    pub fn attachment(&self, account_id: String, id: String, index: u32) -> CommResult<Vec<u8>> {
        let message = self.with(|s| s.message(&account_id, &id))?;
        message
            .attachments
            .into_iter()
            .nth(index as usize)
            .map(|a| a.data)
            .ok_or_else(|| crate::comm::not_found(format!("Attachment {index} of message {id}")))
    }

    /// Searches the account (optionally one mailbox): words match sender, recipients, subject, body and attachment
    /// names; operators `from:`, `to:`, `cc:`, `subject:`, `body:`, `filename:`, `in:`, `has:attachment`,
    /// `is:unread|read|flagged|answered|draft`, `-` negation and "phrases".
    pub fn search(&self, account_id: String, query: String, mailbox: Option<String>) -> CommResult<Vec<MailSummary>> {
        self.with(|s| s.search(&account_id, &query, mailbox.as_deref())).map(summaries)
    }

    /// Conversations of the account or one mailbox, newest first.
    pub fn threads(&self, account_id: String, mailbox: Option<String>) -> CommResult<Vec<MailThread>> {
        self.with(|s| s.threads(&account_id, mailbox.as_deref())).map(|v| v.into_iter().map(Into::into).collect())
    }

    /// Sets the flags; server messages are updated on the next sync.
    pub fn set_flags(&self, account_id: String, id: String, flags: MailFlags) -> CommResult<()> {
        self.with(|s| s.set_flags(&account_id, &id, flags.into()))
    }

    pub fn set_seen(&self, account_id: String, id: String, seen: bool) -> CommResult<()> {
        self.with(|s| s.set_seen(&account_id, &id, seen))
    }

    pub fn set_flagged(&self, account_id: String, id: String, flagged: bool) -> CommResult<()> {
        self.with(|s| s.set_flagged(&account_id, &id, flagged))
    }

    /// Moves a message to another mailbox; returns its new store id.
    pub fn move_message(&self, account_id: String, id: String, mailbox: String) -> CommResult<String> {
        self.with(|s| s.move_message(&account_id, &id, &mailbox))
    }

    /// Moves to Trash; deletes for good from Trash, Drafts and Outbox.
    pub fn delete_message(&self, account_id: String, id: String) -> CommResult<()> {
        self.with(|s| s.delete_message(&account_id, &id))
    }

    pub fn delete_permanently(&self, account_id: String, id: String) -> CommResult<()> {
        self.with(|s| s.delete_permanently(&account_id, &id))
    }

    // Writing

    /// Saves a draft to Drafts (replacing the draft `replace_id`). `now_unix` and `tz_offset_minutes` (east of UTC)
    /// date it.
    pub fn save_draft(
        &self,
        account_id: String,
        draft: MailDraft,
        replace_id: Option<String>,
        now_unix: i64,
        tz_offset_minutes: i32,
    ) -> CommResult<MailSummary> {
        let draft: core::Draft = draft.into();
        self.with(|s| {
            s.save_draft(&account_id, &draft, replace_id.as_deref(), &build_options(now_unix, tz_offset_minutes))
        })
        .map(Into::into)
    }

    /// A stored message (a draft, or an outbox message) as an editable draft.
    pub fn load_draft(&self, account_id: String, id: String) -> CommResult<MailDraft> {
        self.with(|s| s.load_draft(&account_id, &id)).map(Into::into)
    }

    /// Builds the message and puts it in the Outbox; `send_outbox` sends it.
    pub fn queue_outbox(
        &self,
        account_id: String,
        draft: MailDraft,
        now_unix: i64,
        tz_offset_minutes: i32,
    ) -> CommResult<MailSummary> {
        let draft: core::Draft = draft.into();
        self.with(|s| s.queue_outbox(&account_id, &draft, &build_options(now_unix, tz_offset_minutes)))
            .map(Into::into)
    }

    /// Reply, Reply All or Forward to a stored message, from the account's address. The user's own addresses are
    /// never added as recipients; Forward keeps the attachments.
    pub fn reply_draft(
        &self,
        account_id: String,
        id: String,
        kind: MailReplyKind,
        texts: MailReplyTexts,
    ) -> CommResult<MailDraft> {
        self.with(|s| {
            let account = s.account(&account_id)?;
            let original = s.message(&account_id, &id)?;
            Ok(core::make_reply(&original, kind.into(), &reply_context(&account, texts)))
        })
        .map(Into::into)
    }

    // Files

    /// Adds an `.eml` file to a mailbox.
    pub fn import_eml(&self, account_id: String, mailbox: String, raw: Vec<u8>) -> CommResult<MailSummary> {
        self.with(|s| s.import_eml(&account_id, &mailbox, &raw)).map(Into::into)
    }

    /// Adds every message of an `.mbox` file; returns the new store ids.
    pub fn import_mbox(&self, account_id: String, mailbox: String, data: Vec<u8>) -> CommResult<Vec<String>> {
        self.with(|s| s.import_mbox(&account_id, &mailbox, &data))
    }

    /// A mailbox as an `.mbox` file (mboxrd).
    pub fn export_mbox(&self, account_id: String, mailbox: String) -> CommResult<Vec<u8>> {
        self.with(|s| s.export_mbox(&account_id, &mailbox))
    }

    /// Imports the Mac app's `mailstore.json` once; returns the number of messages added.
    pub fn import_mac_mailstore(&self, json: Vec<u8>) -> CommResult<u64> {
        self.with(|s| s.import_mac_mailstore(&json)).map(|n| n as u64)
    }

    /// Number of local changes waiting for the next sync.
    pub fn pending_changes(&self, account_id: String) -> CommResult<u32> {
        self.with(|s| s.pending_ops(&account_id)).map(|ops| ops.len() as u32)
    }
}

fn reply_context(account: &core::Account, texts: MailReplyTexts) -> core::ReplyContext {
    core::ReplyContext {
        from: account.address(),
        self_addresses: account.own_addresses(),
        attribution: texts.attribution,
        forward_header: texts.forward_header,
        date_text: texts.date_text,
    }
}

/// Network calls (IMAP and SMTP over TLS). Not in the iOS store engine.
#[cfg(not(target_os = "ios"))]
#[uniffi::export]
impl MailEngine {
    /// Downloads new mail (up to `max_new_per_mailbox` newest per mailbox; 0 = 200), updates flags and pushes local
    /// changes. `mailboxes` empty = every mailbox. Blocks for the whole exchange.
    pub fn sync_account(
        &self,
        account_id: String,
        max_new_per_mailbox: u32,
        mailboxes: Vec<String>,
    ) -> CommResult<MailSyncReport> {
        self.with(|s| {
            let creds = s.credentials(&account_id)?;
            let options = core::net::SyncOptions {
                max_new_per_mailbox: if max_new_per_mailbox == 0 { 200 } else { max_new_per_mailbox },
                mailboxes,
                ..Default::default()
            };
            core::net::sync_account(s, &account_id, &creds, &options)
        })
        .map(|r| MailSyncReport {
            mailboxes_synced: r.mailboxes_synced,
            new_messages: r.new_messages,
            flags_updated: r.flags_updated,
            removed: r.removed,
            pushed: r.pushed,
            errors: r.errors,
        })
    }

    /// Sends everything in the Outbox (messages that failed earlier included).
    pub fn send_outbox(&self, account_id: String) -> CommResult<MailOutboxReport> {
        self.with(|s| {
            let creds = s.credentials(&account_id)?;
            core::net::send_outbox(s, &account_id, &creds, &core::net::NetOptions::default())
        })
        .map(outbox_report)
    }

    /// Queues the draft and sends the Outbox at once. If sending fails, the message stays in the Outbox and the
    /// report lists it under `failed`.
    pub fn send(
        &self,
        account_id: String,
        draft: MailDraft,
        now_unix: i64,
        tz_offset_minutes: i32,
    ) -> CommResult<MailOutboxReport> {
        let draft: core::Draft = draft.into();
        self.with(|s| {
            let creds = s.credentials(&account_id)?;
            core::net::send_draft(
                s,
                &account_id,
                &draft,
                &build_options(now_unix, tz_offset_minutes),
                &creds,
                &core::net::NetOptions::default(),
            )
        })
        .map(outbox_report)
    }

    /// Signs in to the IMAP and SMTP servers of an account (stored or not) with a password, without changing
    /// anything: the check of the "Add account" screen.
    pub fn test_account(&self, account: MailAccount, password: String) -> CommResult<()> {
        let account: core::Account = account.into();
        let creds = match account.auth {
            core::AuthKind::OAuth2 => core::Credentials::oauth2(&account.username, password),
            core::AuthKind::Password => core::Credentials::password(&account.username, password),
        };
        core::net::test_account(&account, &creds, &core::net::NetOptions::default()).map_err(Into::into)
    }
}

#[cfg(not(target_os = "ios"))]
fn outbox_report(r: core::net::OutboxReport) -> MailOutboxReport {
    MailOutboxReport {
        sent: r.sent,
        failed: r.failed.into_iter().map(|f| MailSendFailure { id: f.id, error: f.error }).collect(),
    }
}

// MARK: - Without a store

/// Server settings for an address (the provider table of the Apple apps; others get `imap.<domain>:993` /
/// `smtp.<domain>:465`).
#[uniffi::export]
pub fn mail_detect_provider(email: String) -> MailProvider {
    let p = core::detect_provider(&email);
    MailProvider {
        provider: p.provider,
        known: p.known,
        imap_host: p.imap_host,
        imap_port: p.imap_port,
        imap_security: p.imap_security.into(),
        smtp_host: p.smtp_host,
        smtp_port: p.smtp_port,
        smtp_security: p.smtp_security.into(),
        help_url: p.help_url,
        saves_sent_copy: p.saves_sent_copy,
    }
}

/// Reads an `.eml` file (or any RFC 5322 bytes).
#[uniffi::export]
pub fn mail_parse(raw: Vec<u8>) -> MailMessage {
    core::Message::parse(&raw).into()
}

/// The bytes of attachment `index` of an `.eml` file.
#[uniffi::export]
pub fn mail_attachment(raw: Vec<u8>, index: u32) -> CommResult<Vec<u8>> {
    core::Message::parse(&raw)
        .attachments
        .into_iter()
        .nth(index as usize)
        .map(|a| a.data)
        .ok_or_else(|| crate::comm::not_found(format!("Attachment {index}")))
}

/// Composes a message (MIME, encoded words, attachments) dated `now_unix` at `tz_offset_minutes` east of UTC.
#[uniffi::export]
pub fn mail_build(draft: MailDraft, now_unix: i64, tz_offset_minutes: i32) -> CommResult<MailBuilt> {
    let built = core::build_message(&draft.into(), &build_options(now_unix, tz_offset_minutes))?;
    Ok(MailBuilt {
        raw: built.raw,
        message_id: built.message_id,
        envelope_from: built.envelope_from,
        recipients: built.recipients,
    })
}

/// Reply, Reply All or Forward to an `.eml` file from `from` (`self_addresses`: the user's addresses, never added as
/// recipients).
#[uniffi::export]
pub fn mail_reply(
    raw: Vec<u8>,
    kind: MailReplyKind,
    from: MailAddress,
    self_addresses: Vec<String>,
    texts: MailReplyTexts,
) -> MailDraft {
    let ctx = core::ReplyContext {
        from: from.into(),
        self_addresses,
        attribution: texts.attribution,
        forward_header: texts.forward_header,
        date_text: texts.date_text,
    };
    core::make_reply(&core::Message::parse(&raw), kind.into(), &ctx).into()
}

/// The messages of an `.mbox` file (mboxrd, mboxo).
#[uniffi::export]
pub fn mail_split_mbox(data: Vec<u8>) -> Vec<Vec<u8>> {
    core::split_mbox(&data)
}

/// Messages as one `.mbox` file (mboxrd); sender and date of the `From ` lines come from the headers.
#[uniffi::export]
pub fn mail_join_mbox(messages: Vec<Vec<u8>>) -> Vec<u8> {
    core::join_mbox(&messages.into_iter().map(core::MboxEntry::from_raw).collect::<Vec<_>>())
}

/// Conversations of a list of messages.
#[uniffi::export]
pub fn mail_threads(messages: Vec<MailSummary>) -> Vec<MailThread> {
    let list: Vec<core::MessageSummary> = messages
        .into_iter()
        .map(|m| core::MessageSummary {
            id: m.id,
            account_id: m.account_id,
            mailbox: m.mailbox,
            message_id: m.message_id,
            in_reply_to: m.in_reply_to,
            from: core_addrs(m.from),
            to: core_addrs(m.to),
            cc: core_addrs(m.cc),
            bcc: core_addrs(m.bcc),
            subject: m.subject,
            date: m.date,
            snippet: m.snippet,
            flags: m.flags.into(),
            size: m.size,
            attachment_names: m.attachment_names,
            ..Default::default()
        })
        .collect();
    core::build_threads(&list).into_iter().map(Into::into).collect()
}

/// Reads an address list ("Ann <ann@x.org>, bob@y.org").
#[uniffi::export]
pub fn mail_parse_addresses(text: String) -> Vec<MailAddress> {
    addrs(core::parse_address_list(&text))
}

/// Writes an address list for display or editing.
#[uniffi::export]
pub fn mail_format_addresses(addresses: Vec<MailAddress>) -> String {
    core::format_address_list(&core_addrs(addresses))
}

/// HTML as plain text.
#[uniffi::export]
pub fn mail_html_to_text(html: String) -> String {
    core::html_to_text(&html)
}

#[cfg(test)]
#[path = "mail_tests.rs"]
mod tests;
