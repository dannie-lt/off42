//! The on-disk mail store.
//!
//! ```text
//! <dir>/accounts.json                      {"version":1,"accounts":[Account…]}   (no passwords)
//! <dir>/secrets/<key>.secret               password or token, mode 0600 (FileSecretStore)
//! <dir>/accounts/<key>/mailboxes.json      [Mailbox…]
//! <dir>/accounts/<key>/index.json          [MessageSummary + uidValidity…]
//! <dir>/accounts/<key>/pending.json        [PendingOp…]   changes waiting for the next sync
//! <dir>/accounts/<key>/messages/<id>.eml   raw RFC 5322 bytes
//! ```
//!
//! `<key>` is a file-name-safe form of the account id. Every file is replaced atomically (temporary file, fsync,
//! rename). Changes made offline to server messages (flags, moves, deletions, drafts) are queued as
//! [`PendingOp`]s and replayed by the next sync (`net::sync_account`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::address::Address;
use crate::builder::{build_message, BuildOptions, Draft};
use crate::interchange::{join_mbox, split_mbox, MboxEntry};
use crate::model::{Account, Credentials, Flags, Mailbox, MailboxRole, Message, MessageSummary};
use crate::search::SearchQuery;
use crate::thread::{build_threads, Thread};
use crate::{fnv64, hex, random_bytes, MailError, Result};

/// Where account secrets (passwords, tokens) live. Hosts implement it over the OS keychain (Windows Credential
/// Manager, libsecret, Android Keystore); [`FileSecretStore`] is the default.
pub trait SecretStore: Send + Sync {
    fn get(&self, account_id: &str) -> Result<Option<String>>;
    fn set(&self, account_id: &str, secret: &str) -> Result<()>;
    fn delete(&self, account_id: &str) -> Result<()>;
}

/// Secrets as files `<dir>/<key>.secret` readable only by the user (mode 0600 on Unix; on Windows the
/// file inherits the ACL of the user's profile directory). Not encrypted.
pub struct FileSecretStore {
    dir: PathBuf,
}

impl FileSecretStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        FileSecretStore { dir: dir.into() }
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{}.secret", file_key(id)))
    }
}

impl SecretStore for FileSecretStore {
    fn get(&self, account_id: &str) -> Result<Option<String>> {
        match fs::read(self.path(account_id)) {
            Ok(b) => Ok(Some(String::from_utf8_lossy(&b).into_owned())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn set(&self, account_id: &str, secret: &str) -> Result<()> {
        create_private_dir(&self.dir)?;
        write_atomic(&self.path(account_id), secret.as_bytes(), true)
    }

    fn delete(&self, account_id: &str) -> Result<()> {
        match fs::remove_file(self.path(account_id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

/// Secrets kept in memory only (tests, or hosts that ask every session).
#[derive(Default)]
pub struct MemorySecretStore {
    map: Mutex<HashMap<String, String>>,
}

impl SecretStore for MemorySecretStore {
    fn get(&self, account_id: &str) -> Result<Option<String>> {
        Ok(self.map.lock().map_err(|_| MailError::Io("lock".into()))?.get(account_id).cloned())
    }
    fn set(&self, account_id: &str, secret: &str) -> Result<()> {
        self.map.lock().map_err(|_| MailError::Io("lock".into()))?.insert(account_id.into(), secret.into());
        Ok(())
    }
    fn delete(&self, account_id: &str) -> Result<()> {
        self.map.lock().map_err(|_| MailError::Io("lock".into()))?.remove(account_id);
        Ok(())
    }
}

/// A change to a server message made locally, applied on the next sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "op")]
pub enum PendingOp {
    /// Replace the system flags of a server message.
    #[serde(rename_all = "camelCase")]
    SetFlags { mailbox: String, uid_validity: u32, uid: u32, flags: Flags },
    /// Move a server message to `dest`; the local entry `id` is dropped afterwards (sync fetches it from `dest`).
    #[serde(rename_all = "camelCase")]
    Move { id: String, mailbox: String, uid_validity: u32, uid: u32, dest: String },
    /// Delete a server message permanently.
    #[serde(rename_all = "camelCase")]
    Expunge { mailbox: String, uid_validity: u32, uid: u32 },
    /// Upload the local message `id` to the server mailbox `mailbox` (drafts, sent copies, moves of local mail).
    #[serde(rename_all = "camelCase")]
    Append { id: String, mailbox: String },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Entry {
    #[serde(flatten)]
    pub s: MessageSummary,
    #[serde(default)]
    pub uid_validity: u32,
}

#[derive(Default)]
pub(crate) struct AccountData {
    pub mailboxes: Vec<Mailbox>,
    pub index: Vec<Entry>,
    pub pending: Vec<PendingOp>,
}

#[derive(Serialize, Deserialize)]
struct AccountsFile {
    version: u32,
    accounts: Vec<Account>,
}

/// The local mail store of all accounts. Not internally synchronized: hosts share it behind a `Mutex`.
pub struct MailStore {
    dir: PathBuf,
    secrets: Box<dyn SecretStore>,
    accounts: Vec<Account>,
    data: HashMap<String, AccountData>,
}

/// File-name-safe, collision-resistant key for an id.
pub(crate) fn file_key(id: &str) -> String {
    let prefix: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' })
        .take(40)
        .collect();
    format!("{prefix}-{:016x}", fnv64(id.as_bytes()))
}

fn create_private_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Writes `bytes` to `path` atomically: a temporary file in the same directory, fsync, rename.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8], private: bool) -> Result<()> {
    let dir = path.parent().ok_or_else(|| MailError::Io("no parent directory".into()))?;
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("f"),
        hex(&random_bytes(6))
    ));
    {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(if private { 0o600 } else { 0o644 });
        }
        #[cfg(not(unix))]
        let _ = private;
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

fn read_json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> Result<T> {
    match fs::read(path) {
        Ok(b) => Ok(serde_json::from_slice(&b)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e.into()),
    }
}

/// Store id of a server message.
#[cfg_attr(not(feature = "net"), allow(dead_code))]
pub(crate) fn server_id(mailbox: &str, uid_validity: u32, uid: u32) -> String {
    format!("s{:08x}-{uid_validity}-{uid}", fnv64(mailbox.as_bytes()) as u32)
}

fn local_id() -> String {
    format!("l{}", hex(&random_bytes(12)))
}

fn local_path_for(role: MailboxRole) -> (&'static str, &'static str) {
    match role {
        MailboxRole::Outbox => ("@outbox", "Outbox"),
        MailboxRole::Drafts => ("@drafts", "Drafts"),
        MailboxRole::Sent => ("@sent", "Sent"),
        MailboxRole::Trash => ("@trash", "Trash"),
        MailboxRole::Archive => ("@archive", "Archive"),
        MailboxRole::Junk => ("@junk", "Junk"),
        _ => ("INBOX", "Inbox"),
    }
}

impl MailStore {
    /// Opens (creating if needed) the store in `dir`, with secrets in `<dir>/secrets`.
    pub fn open(dir: &Path) -> Result<MailStore> {
        let secrets = FileSecretStore::new(dir.join("secrets"));
        Self::open_with_secrets(dir, Box::new(secrets))
    }

    /// Opens the store with a host-provided secret store (OS keychain).
    pub fn open_with_secrets(dir: &Path, secrets: Box<dyn SecretStore>) -> Result<MailStore> {
        fs::create_dir_all(dir)?;
        let file: Option<AccountsFile> = match fs::read(dir.join("accounts.json")) {
            Ok(b) => Some(serde_json::from_slice(&b)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let accounts = file.map(|f| f.accounts).unwrap_or_default();
        let mut store = MailStore { dir: dir.to_path_buf(), secrets, accounts, data: HashMap::new() };
        for a in store.accounts.clone() {
            let d = store.account_dir(&a.id);
            let data = AccountData {
                mailboxes: read_json(&d.join("mailboxes.json"))?,
                index: read_json(&d.join("index.json"))?,
                pending: read_json(&d.join("pending.json"))?,
            };
            store.data.insert(a.id.clone(), data);
        }
        Ok(store)
    }

    /// The store directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn account_dir(&self, id: &str) -> PathBuf {
        self.dir.join("accounts").join(file_key(id))
    }

    fn raw_path(&self, account_id: &str, id: &str) -> PathBuf {
        self.account_dir(account_id).join("messages").join(format!("{}.eml", file_key(id)))
    }

    fn save_accounts(&self) -> Result<()> {
        let f = AccountsFile { version: 1, accounts: self.accounts.clone() };
        write_atomic(&self.dir.join("accounts.json"), &serde_json::to_vec_pretty(&f)?, false)
    }

    pub(crate) fn save_account_data(&self, account_id: &str) -> Result<()> {
        let d = self.account_dir(account_id);
        let data = self.data(account_id)?;
        write_atomic(&d.join("mailboxes.json"), &serde_json::to_vec_pretty(&data.mailboxes)?, false)?;
        write_atomic(&d.join("index.json"), &serde_json::to_vec(&data.index)?, false)?;
        write_atomic(&d.join("pending.json"), &serde_json::to_vec_pretty(&data.pending)?, false)
    }

    pub(crate) fn data(&self, account_id: &str) -> Result<&AccountData> {
        self.data.get(account_id).ok_or_else(|| MailError::NotFound(format!("account {account_id}")))
    }

    pub(crate) fn data_mut(&mut self, account_id: &str) -> Result<&mut AccountData> {
        self.data.get_mut(account_id).ok_or_else(|| MailError::NotFound(format!("account {account_id}")))
    }

    // MARK: accounts

    pub fn accounts(&self) -> Vec<Account> {
        self.accounts.clone()
    }

    pub fn account(&self, id: &str) -> Result<Account> {
        self.accounts.iter().find(|a| a.id == id).cloned().ok_or_else(|| MailError::NotFound(format!("account {id}")))
    }

    /// Adds an account (id `acc-<email>` when empty) with its INBOX and local Outbox; returns it as stored.
    pub fn add_account(&mut self, mut account: Account) -> Result<Account> {
        if account.email.trim().is_empty() {
            return Err(MailError::InvalidInput("the account has no email address".into()));
        }
        if account.id.trim().is_empty() {
            account.id = format!("acc-{}", account.email.trim().to_lowercase());
        }
        if account.username.is_empty() {
            account.username = account.email.clone();
        }
        if self.accounts.iter().any(|a| a.id == account.id) {
            return Err(MailError::InvalidInput(format!("account {} already exists", account.id)));
        }
        let mut inbox = Mailbox::local("INBOX", "Inbox", MailboxRole::Inbox);
        inbox.local_only = false;
        let data = AccountData {
            mailboxes: vec![inbox, Mailbox::local("@outbox", "Outbox", MailboxRole::Outbox)],
            ..Default::default()
        };
        self.accounts.push(account.clone());
        self.data.insert(account.id.clone(), data);
        fs::create_dir_all(self.account_dir(&account.id).join("messages"))?;
        self.save_account_data(&account.id)?;
        self.save_accounts()?;
        Ok(account)
    }

    /// Replaces the settings of an existing account (matched by id).
    pub fn update_account(&mut self, account: Account) -> Result<()> {
        let slot = self
            .accounts
            .iter_mut()
            .find(|a| a.id == account.id)
            .ok_or_else(|| MailError::NotFound(format!("account {}", account.id)))?;
        *slot = account;
        self.save_accounts()
    }

    /// Removes an account, its messages and its secret.
    pub fn remove_account(&mut self, id: &str) -> Result<()> {
        let before = self.accounts.len();
        self.accounts.retain(|a| a.id != id);
        if self.accounts.len() == before {
            return Err(MailError::NotFound(format!("account {id}")));
        }
        self.data.remove(id);
        self.save_accounts()?;
        let d = self.account_dir(id);
        if d.exists() {
            fs::remove_dir_all(d)?;
        }
        self.secrets.delete(id)
    }

    /// Stores the password or OAuth token of an account.
    pub fn set_secret(&self, account_id: &str, secret: &str) -> Result<()> {
        self.secrets.set(account_id, secret)
    }

    pub fn secret(&self, account_id: &str) -> Result<Option<String>> {
        self.secrets.get(account_id)
    }

    /// Username, stored secret and auth kind of an account.
    pub fn credentials(&self, account_id: &str) -> Result<Credentials> {
        let a = self.account(account_id)?;
        let secret =
            self.secret(account_id)?.ok_or_else(|| MailError::Auth(format!("no password stored for {}", a.email)))?;
        Ok(Credentials { username: if a.username.is_empty() { a.email } else { a.username }, secret, kind: a.auth })
    }

    // MARK: mailboxes

    /// Mailboxes with `total` and `unread` counted from the store.
    pub fn mailboxes(&self, account_id: &str) -> Result<Vec<Mailbox>> {
        let data = self.data(account_id)?;
        let mut counts: HashMap<&str, (u32, u32)> = HashMap::new();
        for e in &data.index {
            let c = counts.entry(e.s.mailbox.as_str()).or_default();
            c.0 += 1;
            if !e.s.flags.seen {
                c.1 += 1;
            }
        }
        Ok(data
            .mailboxes
            .iter()
            .map(|m| {
                let (t, u) = counts.get(m.path.as_str()).copied().unwrap_or_default();
                Mailbox { total: t, unread: u, ..m.clone() }
            })
            .collect())
    }

    /// The first mailbox with `role` (server mailboxes before local ones).
    pub fn mailbox_for_role(&self, account_id: &str, role: MailboxRole) -> Result<Option<Mailbox>> {
        let data = self.data(account_id)?;
        let mut found: Vec<&Mailbox> = data.mailboxes.iter().filter(|m| m.role == role && m.selectable).collect();
        found.sort_by_key(|m| m.local_only);
        Ok(found.first().map(|m| (*m).clone()))
    }

    /// The mailbox for `role`, creating a local one (`@drafts`, `@sent`, `@trash`, `@outbox` …) when there is none.
    pub fn ensure_mailbox(&mut self, account_id: &str, role: MailboxRole) -> Result<Mailbox> {
        if let Some(m) = self.mailbox_for_role(account_id, role)? {
            return Ok(m);
        }
        let (path, name) = local_path_for(role);
        let m = Mailbox::local(path, name, role);
        self.data_mut(account_id)?.mailboxes.push(m.clone());
        self.save_account_data(account_id)?;
        Ok(m)
    }

    fn mailbox(&self, account_id: &str, path: &str) -> Result<Mailbox> {
        self.data(account_id)?
            .mailboxes
            .iter()
            .find(|m| m.path == path)
            .cloned()
            .ok_or_else(|| MailError::NotFound(format!("mailbox {path}")))
    }

    /// Adds a local mailbox (a folder that exists only in this store).
    pub fn create_local_mailbox(&mut self, account_id: &str, path: &str) -> Result<Mailbox> {
        let path = path.trim();
        if path.is_empty() || self.mailbox(account_id, path).is_ok() {
            return Err(MailError::InvalidInput(format!("mailbox {path} exists or is empty")));
        }
        let m = Mailbox::local(path, path.rsplit('/').next().unwrap_or(path), MailboxRole::Other);
        self.data_mut(account_id)?.mailboxes.push(m.clone());
        self.save_account_data(account_id)?;
        Ok(m)
    }

    /// Merges the server's mailbox list: keeps sync state of known ones, adds new ones, removes vanished server
    /// mailboxes with their messages. Local-only mailboxes stay.
    #[cfg_attr(not(feature = "net"), allow(dead_code))]
    pub(crate) fn merge_server_mailboxes(&mut self, account_id: &str, server: Vec<Mailbox>) -> Result<()> {
        let dir = self.account_dir(account_id);
        let data = self.data_mut(account_id)?;
        let mut merged: Vec<Mailbox> = Vec::new();
        for mut m in server {
            if let Some(old) = data.mailboxes.iter().find(|o| o.path == m.path && !o.local_only) {
                m.uid_validity = old.uid_validity;
                m.uid_next = old.uid_next;
            }
            merged.push(m);
        }
        let keep: HashSet<String> = merged.iter().map(|m| m.path.clone()).collect();
        let vanished: Vec<String> = data
            .mailboxes
            .iter()
            .filter(|o| !o.local_only && !keep.contains(&o.path))
            .map(|o| o.path.clone())
            .collect();
        for o in data.mailboxes.iter().filter(|o| o.local_only) {
            merged.push(o.clone());
        }
        data.mailboxes = merged;
        let removed: Vec<String> =
            data.index.iter().filter(|e| vanished.contains(&e.s.mailbox)).map(|e| e.s.id.clone()).collect();
        data.index.retain(|e| !vanished.contains(&e.s.mailbox));
        for id in removed {
            let _ = fs::remove_file(dir.join("messages").join(format!("{}.eml", file_key(&id))));
        }
        Ok(())
    }

    #[cfg_attr(not(feature = "net"), allow(dead_code))]
    pub(crate) fn set_mailbox_state(
        &mut self,
        account_id: &str,
        path: &str,
        uid_validity: u32,
        uid_next: u32,
    ) -> Result<()> {
        if let Some(m) = self.data_mut(account_id)?.mailboxes.iter_mut().find(|m| m.path == path) {
            m.uid_validity = uid_validity;
            m.uid_next = uid_next;
        }
        Ok(())
    }

    // MARK: messages

    /// Summaries in a mailbox, newest first.
    pub fn messages(&self, account_id: &str, mailbox: &str) -> Result<Vec<MessageSummary>> {
        let mut v: Vec<MessageSummary> =
            self.data(account_id)?.index.iter().filter(|e| e.s.mailbox == mailbox).map(|e| e.s.clone()).collect();
        v.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| b.id.cmp(&a.id)));
        Ok(v)
    }

    /// Summaries of all mailboxes, newest first.
    pub fn all_messages(&self, account_id: &str) -> Result<Vec<MessageSummary>> {
        let mut v: Vec<MessageSummary> = self.data(account_id)?.index.iter().map(|e| e.s.clone()).collect();
        v.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| b.id.cmp(&a.id)));
        Ok(v)
    }

    /// Flagged messages of every mailbox (the Mac's "Important" list).
    pub fn flagged_messages(&self, account_id: &str) -> Result<Vec<MessageSummary>> {
        Ok(self.all_messages(account_id)?.into_iter().filter(|m| m.flags.flagged).collect())
    }

    fn entry(&self, account_id: &str, id: &str) -> Result<&Entry> {
        self.data(account_id)?
            .index
            .iter()
            .find(|e| e.s.id == id)
            .ok_or_else(|| MailError::NotFound(format!("message {id}")))
    }

    pub fn summary(&self, account_id: &str, id: &str) -> Result<MessageSummary> {
        Ok(self.entry(account_id, id)?.s.clone())
    }

    /// The raw RFC 5322 bytes (the `.eml` export).
    pub fn raw_message(&self, account_id: &str, id: &str) -> Result<Vec<u8>> {
        self.entry(account_id, id)?;
        fs::read(self.raw_path(account_id, id)).map_err(|e| MailError::Io(format!("message {id}: {e}")))
    }

    /// The full message with bodies and attachments.
    pub fn message(&self, account_id: &str, id: &str) -> Result<Message> {
        let e = self.entry(account_id, id)?.clone();
        let raw = self.raw_message(account_id, id)?;
        let mut m = Message::parse(&raw);
        m.id = e.s.id;
        m.account_id = account_id.to_string();
        m.mailbox = e.s.mailbox;
        m.uid = e.s.uid;
        m.flags = e.s.flags;
        Ok(m)
    }

    /// Inserts raw bytes as an entry without saving the index (sync and import batch their saves).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn insert_raw(
        &mut self,
        account_id: &str,
        id: String,
        mailbox: &str,
        uid: Option<u32>,
        uid_validity: u32,
        raw: &[u8],
        flags: Flags,
    ) -> Result<MessageSummary> {
        let mut m = Message::parse(raw);
        m.id = id.clone();
        m.account_id = account_id.to_string();
        m.mailbox = mailbox.to_string();
        m.uid = uid;
        m.flags = flags;
        let s = m.summary();
        write_atomic(&self.raw_path(account_id, &id), raw, false)?;
        let data = self.data_mut(account_id)?;
        data.index.retain(|e| e.s.id != id);
        data.index.push(Entry { s: s.clone(), uid_validity });
        Ok(s)
    }

    /// Adds a local message (import, or a copy) to `mailbox`.
    pub fn add_message(&mut self, account_id: &str, mailbox: &str, raw: &[u8], flags: Flags) -> Result<MessageSummary> {
        self.mailbox(account_id, mailbox)?;
        let s = self.insert_raw(account_id, local_id(), mailbox, None, 0, raw, flags)?;
        if !self.mailbox(account_id, mailbox)?.local_only {
            self.data_mut(account_id)?.pending.push(PendingOp::Append { id: s.id.clone(), mailbox: mailbox.into() });
        }
        self.save_account_data(account_id)?;
        Ok(s)
    }

    pub(crate) fn remove_entry(&mut self, account_id: &str, id: &str) -> Result<()> {
        let path = self.raw_path(account_id, id);
        self.data_mut(account_id)?.index.retain(|e| e.s.id != id);
        match fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Sets the flags of a message (queued for the server when it came from there).
    pub fn set_flags(&mut self, account_id: &str, id: &str, flags: Flags) -> Result<()> {
        let e = self.entry(account_id, id)?.clone();
        let data = self.data_mut(account_id)?;
        if let Some(x) = data.index.iter_mut().find(|x| x.s.id == id) {
            x.s.flags = flags;
        }
        if let Some(uid) = e.s.uid {
            data.pending.retain(
                |p| !matches!(p, PendingOp::SetFlags { mailbox, uid: u, .. } if *mailbox == e.s.mailbox && *u == uid),
            );
            data.pending.push(PendingOp::SetFlags {
                mailbox: e.s.mailbox.clone(),
                uid_validity: e.uid_validity,
                uid,
                flags,
            });
        }
        self.save_account_data(account_id)
    }

    /// Marks read or unread.
    pub fn set_seen(&mut self, account_id: &str, id: &str, seen: bool) -> Result<()> {
        let mut f = self.entry(account_id, id)?.s.flags;
        f.seen = seen;
        self.set_flags(account_id, id, f)
    }

    /// Stars or unstars (`\Flagged`).
    pub fn set_flagged(&mut self, account_id: &str, id: &str, flagged: bool) -> Result<()> {
        let mut f = self.entry(account_id, id)?.s.flags;
        f.flagged = flagged;
        self.set_flags(account_id, id, f)
    }

    /// Moves a message to another mailbox; returns its (unchanged) id. Server-side moves are queued.
    pub fn move_message(&mut self, account_id: &str, id: &str, dest: &str) -> Result<String> {
        let e = self.entry(account_id, id)?.clone();
        let dest_box = self.mailbox(account_id, dest)?;
        if e.s.mailbox == dest {
            return Ok(id.to_string());
        }
        let data = self.data_mut(account_id)?;
        // A pending upload of this local message goes to the new mailbox instead.
        data.pending.retain(|p| !matches!(p, PendingOp::Append { id: pid, .. } if pid == id));
        match e.s.uid {
            Some(uid) if !dest_box.local_only => data.pending.push(PendingOp::Move {
                id: id.into(),
                mailbox: e.s.mailbox.clone(),
                uid_validity: e.uid_validity,
                uid,
                dest: dest.into(),
            }),
            Some(uid) => data.pending.push(PendingOp::Expunge {
                mailbox: e.s.mailbox.clone(),
                uid_validity: e.uid_validity,
                uid,
            }),
            None if !dest_box.local_only => {
                data.pending.push(PendingOp::Append { id: id.into(), mailbox: dest.into() })
            }
            None => {}
        }
        if let Some(x) = data.index.iter_mut().find(|x| x.s.id == id) {
            x.s.mailbox = dest.to_string();
            x.s.uid = None;
            x.uid_validity = 0;
        }
        self.save_account_data(account_id)?;
        Ok(id.to_string())
    }

    /// Deletes: moves to Trash, or removes for good when already in Trash, Drafts or Outbox (the server copy is
    /// expunged on the next sync).
    pub fn delete_message(&mut self, account_id: &str, id: &str) -> Result<()> {
        let e = self.entry(account_id, id)?.clone();
        let mbox = self.mailbox(account_id, &e.s.mailbox)?;
        if matches!(mbox.role, MailboxRole::Trash | MailboxRole::Drafts | MailboxRole::Outbox) {
            return self.delete_permanently(account_id, id);
        }
        let trash = self.ensure_mailbox(account_id, MailboxRole::Trash)?;
        self.move_message(account_id, id, &trash.path).map(|_| ())
    }

    /// Removes a message for good (and from the server on the next sync).
    pub fn delete_permanently(&mut self, account_id: &str, id: &str) -> Result<()> {
        let e = self.entry(account_id, id)?.clone();
        let data = self.data_mut(account_id)?;
        data.pending.retain(|p| !matches!(p, PendingOp::Append { id: pid, .. } if pid == id));
        if let Some(uid) = e.s.uid {
            data.pending.push(PendingOp::Expunge { mailbox: e.s.mailbox.clone(), uid_validity: e.uid_validity, uid });
        }
        self.remove_entry(account_id, id)?;
        self.save_account_data(account_id)
    }

    // MARK: drafts and outbox

    /// Saves a draft (Bcc kept, flags `\Draft \Seen`) to the Drafts mailbox, replacing the draft `replace`.
    pub fn save_draft(
        &mut self,
        account_id: &str,
        draft: &Draft,
        replace: Option<&str>,
        opts: &BuildOptions,
    ) -> Result<MessageSummary> {
        let mut d = draft.clone();
        if d.from.email.is_empty() {
            d.from = self.account(account_id)?.address();
        }
        // An incomplete draft may have no recipients; addresses are still checked.
        let built = build_message(&d, &BuildOptions { keep_bcc_header: true, ..opts.clone() })?;
        let drafts = self.ensure_mailbox(account_id, MailboxRole::Drafts)?;
        if let Some(old) = replace {
            if self.entry(account_id, old).is_ok() {
                self.delete_permanently(account_id, old)?;
            }
        }
        self.add_message(account_id, &drafts.path, &built.raw, Flags { seen: true, draft: true, ..Default::default() })
    }

    /// A stored message as an editable draft.
    pub fn load_draft(&self, account_id: &str, id: &str) -> Result<Draft> {
        Ok(Draft::from_message(&self.message(account_id, id)?))
    }

    /// Builds the message and queues it in the Outbox (sent by `net::send_outbox`).
    pub fn queue_outbox(&mut self, account_id: &str, draft: &Draft, opts: &BuildOptions) -> Result<MessageSummary> {
        let mut d = draft.clone();
        if d.from.email.is_empty() {
            d.from = self.account(account_id)?.address();
        }
        if d.recipients().is_empty() {
            return Err(MailError::InvalidInput("the message has no recipients".into()));
        }
        let built = build_message(&d, &BuildOptions { keep_bcc_header: true, ..opts.clone() })?;
        let outbox = self.ensure_mailbox(account_id, MailboxRole::Outbox)?;
        self.add_message(account_id, &outbox.path, &built.raw, Flags { seen: true, ..Default::default() })
    }

    /// Messages waiting in the Outbox, oldest first.
    pub fn outbox(&self, account_id: &str) -> Result<Vec<MessageSummary>> {
        let Some(o) = self.mailbox_for_role(account_id, MailboxRole::Outbox)? else { return Ok(Vec::new()) };
        let mut v = self.messages(account_id, &o.path)?;
        v.reverse();
        Ok(v)
    }

    // MARK: search, threads, interchange

    /// Messages matching `query` (see [`crate::search`]), in one mailbox or all, newest first.
    pub fn search(&self, account_id: &str, query: &str, mailbox: Option<&str>) -> Result<Vec<MessageSummary>> {
        let q = SearchQuery::parse(query);
        let candidates = match mailbox {
            Some(m) => self.messages(account_id, m)?,
            None => self.all_messages(account_id)?,
        };
        let mut out = Vec::new();
        for s in candidates {
            // Decide on the summary when possible, load the body only if needed.
            if q.matches_summary(&s, None) {
                out.push(s);
                continue;
            }
            if q.needs_body() {
                if let Ok(m) = self.message(account_id, &s.id) {
                    if q.matches(&m) {
                        out.push(s);
                    }
                }
            }
        }
        Ok(out)
    }

    /// Conversations of one mailbox, or of the whole account (Trash and Junk left out), newest first.
    pub fn threads(&self, account_id: &str, mailbox: Option<&str>) -> Result<Vec<Thread>> {
        let list = match mailbox {
            Some(m) => self.messages(account_id, m)?,
            None => {
                let skip: HashSet<String> = self
                    .data(account_id)?
                    .mailboxes
                    .iter()
                    .filter(|m| matches!(m.role, MailboxRole::Trash | MailboxRole::Junk | MailboxRole::All))
                    .map(|m| m.path.clone())
                    .collect();
                self.all_messages(account_id)?.into_iter().filter(|m| !skip.contains(&m.mailbox)).collect()
            }
        };
        Ok(build_threads(&list))
    }

    /// Imports a `.eml` file into `mailbox`.
    pub fn import_eml(&mut self, account_id: &str, mailbox: &str, raw: &[u8]) -> Result<MessageSummary> {
        self.add_message(account_id, mailbox, raw, Flags { seen: true, ..Default::default() })
    }

    /// Imports every message of an mbox into `mailbox` (marked read, as the Mac app does); returns the new ids.
    pub fn import_mbox(&mut self, account_id: &str, mailbox: &str, data: &[u8]) -> Result<Vec<String>> {
        let target = self.mailbox(account_id, mailbox)?;
        let mut ids = Vec::new();
        for raw in split_mbox(data) {
            let s = self.insert_raw(
                account_id,
                local_id(),
                mailbox,
                None,
                0,
                &raw,
                Flags { seen: true, ..Default::default() },
            )?;
            if !target.local_only {
                self.data_mut(account_id)?
                    .pending
                    .push(PendingOp::Append { id: s.id.clone(), mailbox: mailbox.into() });
            }
            ids.push(s.id);
        }
        self.save_account_data(account_id)?;
        Ok(ids)
    }

    /// The messages of `mailbox` as an mbox (oldest first).
    pub fn export_mbox(&self, account_id: &str, mailbox: &str) -> Result<Vec<u8>> {
        let mut list = self.messages(account_id, mailbox)?;
        list.reverse();
        let mut entries = Vec::new();
        for s in list {
            entries.push(MboxEntry {
                raw: self.raw_message(account_id, &s.id)?,
                sender: s.from.first().map(|a| a.email.clone()).unwrap_or_default(),
                date: s.date,
            });
        }
        Ok(join_mbox(&entries))
    }

    /// Imports the Mac app's `mailstore.json` (`{accounts, messages}`): accounts that are not in the store yet and
    /// their messages (inbox → INBOX, starred → INBOX flagged, sent/drafts/outbox/archive/trash → local
    /// mailboxes of that role). Returns the number of imported messages.
    pub fn import_mac_mailstore(&mut self, json: &[u8]) -> Result<usize> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct MacAttachment {
            filename: String,
            mime_type: String,
            data_base64: Option<String>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct MacMessage {
            account_id: String,
            mailbox: String,
            message_id: String,
            in_reply_to: Option<String>,
            from: String,
            to: String,
            cc: String,
            subject: String,
            #[serde(rename = "dateISO")]
            date_iso: String,
            text_body: String,
            html_body: Option<String>,
            #[serde(default)]
            attachments: Vec<MacAttachment>,
            is_read: bool,
            is_starred: bool,
        }
        #[derive(Deserialize)]
        struct MacFile {
            #[serde(default)]
            accounts: Vec<Account>,
            #[serde(default)]
            messages: Vec<MacMessage>,
        }
        let file: MacFile = serde_json::from_slice(json)?;
        for a in file.accounts {
            if self.account(&a.id).is_err() {
                self.add_account(a)?;
            }
        }
        let mut count = 0;
        let mut touched: HashSet<String> = HashSet::new();
        for m in file.messages {
            let account_id = if self.account(&m.account_id).is_ok() {
                m.account_id.clone()
            } else if let Some(first) = self.accounts.first() {
                first.id.clone()
            } else {
                continue;
            };
            let role = match m.mailbox.as_str() {
                "sent" => MailboxRole::Sent,
                "drafts" => MailboxRole::Drafts,
                "outbox" => MailboxRole::Outbox,
                "archive" => MailboxRole::Archive,
                "trash" => MailboxRole::Trash,
                _ => MailboxRole::Inbox,
            };
            let mailbox = self.ensure_mailbox(&account_id, role)?;
            let date = crate::date::parse_rfc5322_date(&m.date_iso).unwrap_or(0);
            let draft = Draft {
                from: Address::parse(&m.from).unwrap_or_else(|| Address::new("", "unknown@invalid")),
                to: crate::address::parse_address_list(&m.to),
                cc: crate::address::parse_address_list(&m.cc),
                subject: m.subject,
                text_body: m.text_body,
                html_body: m.html_body,
                attachments: m
                    .attachments
                    .into_iter()
                    .map(|a| {
                        let data =
                            a.data_base64.map(|b| crate::encoding::base64_decode(b.as_bytes())).unwrap_or_default();
                        crate::model::Attachment {
                            filename: a.filename,
                            mime_type: a.mime_type,
                            size: data.len() as u64,
                            data,
                            ..Default::default()
                        }
                    })
                    .collect(),
                in_reply_to: m.in_reply_to,
                ..Default::default()
            };
            let opts = BuildOptions {
                now_unix: date,
                message_id: if m.message_id.is_empty() { None } else { Some(m.message_id) },
                keep_bcc_header: true,
                ..Default::default()
            };
            let Ok(built) = build_message(&draft, &opts) else { continue };
            let flags =
                Flags { seen: m.is_read, flagged: m.is_starred || m.mailbox == "starred", ..Default::default() };
            // Imported mail stays local: it is not uploaded to the server.
            self.insert_raw(&account_id, local_id(), &mailbox.path, None, 0, &built.raw, flags)?;
            touched.insert(account_id);
            count += 1;
        }
        for a in touched {
            self.save_account_data(&a)?;
        }
        Ok(count)
    }

    // MARK: sync support

    pub(crate) fn pending(&self, account_id: &str) -> Result<Vec<PendingOp>> {
        Ok(self.data(account_id)?.pending.clone())
    }

    /// Changes waiting for the next sync.
    pub fn pending_ops(&self, account_id: &str) -> Result<Vec<PendingOp>> {
        self.pending(account_id)
    }

    #[cfg_attr(not(feature = "net"), allow(dead_code))]
    pub(crate) fn set_pending(&mut self, account_id: &str, ops: Vec<PendingOp>) -> Result<()> {
        self.data_mut(account_id)?.pending = ops;
        Ok(())
    }

    /// (uid, id, flags) of the server messages stored for `mailbox` with `uid_validity`.
    #[cfg_attr(not(feature = "net"), allow(dead_code))]
    pub(crate) fn server_entries(&self, account_id: &str, mailbox: &str) -> Result<Vec<(u32, String, Flags, u32)>> {
        Ok(self
            .data(account_id)?
            .index
            .iter()
            .filter(|e| e.s.mailbox == mailbox)
            .filter_map(|e| e.s.uid.map(|u| (u, e.s.id.clone(), e.s.flags, e.uid_validity)))
            .collect())
    }

    #[cfg_attr(not(feature = "net"), allow(dead_code))]
    pub(crate) fn set_server_flags(&mut self, account_id: &str, id: &str, flags: Flags) -> Result<()> {
        if let Some(e) = self.data_mut(account_id)?.index.iter_mut().find(|e| e.s.id == id) {
            e.s.flags = flags;
        }
        Ok(())
    }
}

impl Draft {
    /// An editable draft from a stored message (drafts and outbox messages keep their Bcc).
    pub fn from_message(m: &Message) -> Draft {
        Draft {
            from: m.from.first().cloned().unwrap_or_default(),
            to: m.to.clone(),
            cc: m.cc.clone(),
            bcc: m.bcc.clone(),
            reply_to: m.reply_to.clone(),
            subject: m.subject.clone(),
            text_body: m.text_body.replace("\r\n", "\n"),
            html_body: m.html_body.clone(),
            attachments: m.attachments.clone(),
            in_reply_to: m.in_reply_to.clone(),
            references: m.references.clone(),
            extra_headers: Vec::new(),
        }
    }
}
