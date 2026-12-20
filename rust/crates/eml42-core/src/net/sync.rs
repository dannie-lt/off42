//! Store ↔ server: incremental IMAP sync (UIDVALIDITY / UIDs), replay of offline changes, the outbox over SMTP.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::conn::NetOptions;
use super::imap::{uid_set, ImapClient, StoreMode};
use super::smtp::{remove_header, SmtpClient};
use crate::builder::{BuildOptions, Draft};
use crate::model::{Account, Credentials, Flags, Mailbox, MailboxRole, Message, MessageSummary};
use crate::store::{server_id, MailStore, PendingOp};
use crate::{MailError, Result};

/// What [`sync_account`] does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncOptions {
    /// At most this many new messages are downloaded per mailbox and run (the newest first).
    pub max_new_per_mailbox: u32,
    /// Mailbox paths to sync; empty = every selectable mailbox (Gmail "All Mail"/"Starred" left out).
    pub mailboxes: Vec<String>,
    pub net: NetOptions,
}

impl Default for SyncOptions {
    fn default() -> Self {
        SyncOptions { max_new_per_mailbox: 200, mailboxes: Vec::new(), net: NetOptions::default() }
    }
}

/// What a sync changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub mailboxes_synced: u32,
    pub new_messages: u32,
    pub flags_updated: u32,
    /// Messages removed locally because they disappeared from the server.
    pub removed: u32,
    /// Offline changes applied on the server.
    pub pushed: u32,
    /// Non-fatal problems (one mailbox failed, a queued change was refused); the sync went on.
    pub errors: Vec<String>,
}

/// A message the outbox could not send.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendFailure {
    pub id: String,
    pub error: String,
}

/// Result of [`send_outbox`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxReport {
    /// Store ids of the sent copies (in Sent; empty strings where the provider keeps the copy itself).
    pub sent: Vec<String>,
    pub failed: Vec<SendFailure>,
}

/// Connects to the account's IMAP server and signs in.
pub fn connect_imap(account: &Account, creds: &Credentials, net: &NetOptions) -> Result<ImapClient> {
    let mut c = ImapClient::connect(&account.imap_host, account.imap_port, account.imap_security, net)?;
    c.authenticate(creds)?;
    Ok(c)
}

/// Connects to the account's SMTP server and signs in.
pub fn connect_smtp(account: &Account, creds: &Credentials, net: &NetOptions) -> Result<SmtpClient> {
    let mut c = SmtpClient::connect(&account.smtp_host, account.smtp_port, account.smtp_security, net)?;
    c.authenticate(creds)?;
    Ok(c)
}

/// Checks the settings of an account (setup screens): IMAP and SMTP sign-in.
pub fn test_account(account: &Account, creds: &Credentials, net: &NetOptions) -> Result<()> {
    connect_imap(account, creds, net)?.logout()?;
    connect_smtp(account, creds, net)?.quit()
}

struct Selected {
    path: String,
    uid_validity: u32,
}

fn select(c: &mut ImapClient, sel: &mut Option<Selected>, path: &str) -> Result<u32> {
    if let Some(s) = sel {
        if s.path == path {
            return Ok(s.uid_validity);
        }
    }
    let info = c.select(path)?;
    *sel = Some(Selected { path: path.to_string(), uid_validity: info.uid_validity });
    Ok(info.uid_validity)
}

fn flags_diff(c: &mut ImapClient, uid: u32, flags: &Flags) -> Result<()> {
    let all = Flags { seen: true, flagged: true, answered: true, deleted: false, draft: true };
    let set = flags.to_imap();
    let unset: Vec<String> = all.to_imap().into_iter().filter(|f| !set.contains(f)).collect();
    let set: Vec<String> = set.into_iter().filter(|f| f != "\\Deleted").collect();
    if !set.is_empty() {
        c.uid_store(&uid.to_string(), StoreMode::Add, &set)?;
    }
    if !unset.is_empty() {
        c.uid_store(&uid.to_string(), StoreMode::Remove, &unset)?;
    }
    Ok(())
}

/// Applies queued offline changes. Returns the ops to keep (network failures) and counts pushes.
fn replay(store: &mut MailStore, account_id: &str, c: &mut ImapClient, report: &mut SyncReport) -> Result<()> {
    let ops = store.pending_ops(account_id)?;
    let mut keep: Vec<PendingOp> = Vec::new();
    let mut sel: Option<Selected> = None;
    let mut fatal: Option<MailError> = None;
    for op in ops {
        if fatal.is_some() {
            keep.push(op);
            continue;
        }
        let r: Result<()> = (|| match &op {
            PendingOp::SetFlags { mailbox, uid_validity, uid, flags } => {
                if select(c, &mut sel, mailbox)? != *uid_validity {
                    return Ok(());
                }
                flags_diff(c, *uid, flags)
            }
            PendingOp::Move { id, mailbox, uid_validity, uid, dest } => {
                if select(c, &mut sel, mailbox)? != *uid_validity {
                    return Ok(());
                }
                c.uid_move(&uid.to_string(), dest)?;
                // The next fetch of `dest` brings the server copy.
                store.remove_entry(account_id, id)
            }
            PendingOp::Expunge { mailbox, uid_validity, uid } => {
                if select(c, &mut sel, mailbox)? != *uid_validity {
                    return Ok(());
                }
                let set = uid.to_string();
                c.uid_store(&set, StoreMode::Add, &["\\Deleted".to_string()])?;
                if c.has_capability("UIDPLUS") {
                    c.uid_expunge(&set)
                } else {
                    c.expunge()
                }
            }
            PendingOp::Append { id, mailbox } => {
                let Ok(summary) = store.summary(account_id, id) else { return Ok(()) };
                let raw = store.raw_message(account_id, id)?;
                // Drafts keep their Bcc; sent copies and other mail never upload it.
                let raw = if summary.flags.draft { raw } else { remove_header(&raw, "Bcc") };
                c.append(mailbox, &summary.flags.to_imap(), &raw)?;
                store.remove_entry(account_id, id)
            }
        })();
        match r {
            Ok(()) => report.pushed += 1,
            Err(e @ (MailError::Network(_) | MailError::Timeout(_) | MailError::Tls(_))) => {
                keep.push(op);
                fatal = Some(e);
            }
            Err(e) => report.errors.push(format!("{e}")),
        }
    }
    store.set_pending(account_id, keep)?;
    store.save_account_data(account_id)?;
    match fatal {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

fn sync_mailbox(
    store: &mut MailStore,
    account_id: &str,
    c: &mut ImapClient,
    mbox: &Mailbox,
    opts: &SyncOptions,
    report: &mut SyncReport,
) -> Result<()> {
    let info = c.examine(&mbox.path)?;
    let stored = store.server_entries(account_id, &mbox.path)?;
    if mbox.uid_validity != 0 && mbox.uid_validity != info.uid_validity
        || stored.iter().any(|e| e.3 != info.uid_validity)
    {
        // UIDVALIDITY changed: every UID we know is meaningless.
        for (_, id, _, v) in &stored {
            if *v != info.uid_validity || mbox.uid_validity != info.uid_validity {
                store.remove_entry(account_id, id)?;
                report.removed += 1;
            }
        }
    }
    let stored = store.server_entries(account_id, &mbox.path)?;
    let server: Vec<u32> = if info.exists == 0 { Vec::new() } else { c.uid_search("ALL")? };
    let server_set: HashSet<u32> = server.iter().copied().collect();
    let mut known: HashSet<u32> = HashSet::new();
    for (uid, id, _, _) in &stored {
        if server_set.contains(uid) {
            known.insert(*uid);
        } else {
            store.remove_entry(account_id, id)?;
            report.removed += 1;
        }
    }
    // Flags of known messages (changed on other devices).
    if !known.is_empty() {
        let set = uid_set(&known.iter().copied().collect::<Vec<_>>());
        let pending: HashSet<u32> = store
            .pending_ops(account_id)?
            .iter()
            .filter_map(|p| match p {
                PendingOp::SetFlags { mailbox, uid, .. } if *mailbox == mbox.path => Some(*uid),
                _ => None,
            })
            .collect();
        for f in c.uid_fetch(&set, "(UID FLAGS)")? {
            if pending.contains(&f.uid) {
                continue;
            }
            let flags = Flags::from_imap(&f.flags);
            if let Some((_, id, old, _)) = stored.iter().find(|e| e.0 == f.uid) {
                if *old != flags {
                    store.set_server_flags(account_id, id, flags)?;
                    report.flags_updated += 1;
                }
            }
        }
    }
    // New messages, newest first.
    let mut new: Vec<u32> = server.iter().copied().filter(|u| !known.contains(u)).collect();
    new.sort_unstable_by(|a, b| b.cmp(a));
    new.truncate(opts.max_new_per_mailbox as usize);
    for chunk in new.chunks(25) {
        for f in c.uid_fetch(&uid_set(chunk), "(UID FLAGS RFC822.SIZE BODY.PEEK[])")? {
            let Some(body) = f.body else { continue };
            let id = server_id(&mbox.path, info.uid_validity, f.uid);
            store.insert_raw(
                account_id,
                id,
                &mbox.path,
                Some(f.uid),
                info.uid_validity,
                &body,
                Flags::from_imap(&f.flags),
            )?;
            report.new_messages += 1;
        }
    }
    store.set_mailbox_state(account_id, &mbox.path, info.uid_validity, info.uid_next)?;
    store.save_account_data(account_id)?;
    report.mailboxes_synced += 1;
    Ok(())
}

/// Synchronizes an account: mailbox list, queued offline changes, then per mailbox removed messages, changed
/// flags and new messages (by UID; everything is re-read when UIDVALIDITY changes). The store is saved after each
/// mailbox, so an interrupted sync keeps what it got.
pub fn sync_account(
    store: &mut MailStore,
    account_id: &str,
    creds: &Credentials,
    opts: &SyncOptions,
) -> Result<SyncReport> {
    let account = store.account(account_id)?;
    let mut c = connect_imap(&account, creds, &opts.net)?;
    let mut report = SyncReport::default();
    let folders = c.list()?;
    store.merge_server_mailboxes(account_id, folders.iter().map(|f| f.to_mailbox()).collect())?;
    store.save_account_data(account_id)?;
    replay(store, account_id, &mut c, &mut report)?;
    let boxes: Vec<Mailbox> = store
        .mailboxes(account_id)?
        .into_iter()
        .filter(|m| !m.local_only && m.selectable)
        .filter(|m| {
            if opts.mailboxes.is_empty() {
                !matches!(m.role, MailboxRole::All | MailboxRole::Flagged)
            } else {
                opts.mailboxes.contains(&m.path)
            }
        })
        .collect();
    for m in boxes {
        match sync_mailbox(store, account_id, &mut c, &m, opts, &mut report) {
            Ok(()) => {}
            Err(e @ (MailError::Network(_) | MailError::Timeout(_) | MailError::Tls(_))) => return Err(e),
            Err(e) => report.errors.push(format!("{}: {e}", m.path)),
        }
    }
    let _ = c.logout();
    Ok(report)
}

fn provider_keeps_sent(account: &Account) -> bool {
    account.provider.eq_ignore_ascii_case("gmail") || account.smtp_host.eq_ignore_ascii_case("smtp.gmail.com")
}

/// Sends every Outbox message over one SMTP session. A sent message leaves the Outbox and is stored in Sent
/// (without Bcc; uploaded to the server's Sent on the next sync unless the provider keeps sent copies itself,
/// as Gmail does); the message it answers gets `\Answered`. Messages that fail stay in the Outbox.
pub fn send_outbox(
    store: &mut MailStore,
    account_id: &str,
    creds: &Credentials,
    net: &NetOptions,
) -> Result<OutboxReport> {
    let account = store.account(account_id)?;
    let queued = store.outbox(account_id)?;
    let mut report = OutboxReport::default();
    if queued.is_empty() {
        return Ok(report);
    }
    let mut smtp = connect_smtp(&account, creds, net)?;
    for s in queued {
        match send_one(store, &account, &mut smtp, &s) {
            Ok(id) => report.sent.push(id),
            Err(e @ (MailError::Network(_) | MailError::Timeout(_) | MailError::Tls(_))) => {
                report.failed.push(SendFailure { id: s.id.clone(), error: e.to_string() });
                break;
            }
            Err(e) => report.failed.push(SendFailure { id: s.id.clone(), error: e.to_string() }),
        }
    }
    let _ = smtp.quit();
    Ok(report)
}

fn send_one(store: &mut MailStore, account: &Account, smtp: &mut SmtpClient, s: &MessageSummary) -> Result<String> {
    let raw = store.raw_message(&account.id, &s.id)?;
    let m = Message::parse(&raw);
    let from = m.from.first().map(|a| a.email.clone()).unwrap_or_else(|| account.email.clone());
    let mut rcpts: Vec<String> = Vec::new();
    for a in m.to.iter().chain(&m.cc).chain(&m.bcc) {
        if !rcpts.iter().any(|r| r.eq_ignore_ascii_case(&a.email)) {
            rcpts.push(a.email.clone());
        }
    }
    let wire = remove_header(&raw, "Bcc");
    smtp.send(&from, &rcpts, &wire)?;
    store.delete_permanently(&account.id, &s.id)?;
    if let Some(parent) = m.in_reply_to.as_deref() {
        if let Some(orig) = store.all_messages(&account.id)?.into_iter().find(|x| x.message_id == parent) {
            let mut f = orig.flags;
            f.answered = true;
            let _ = store.set_flags(&account.id, &orig.id, f);
        }
    }
    if provider_keeps_sent(account)
        && store.mailbox_for_role(&account.id, MailboxRole::Sent)?.is_some_and(|m| !m.local_only)
    {
        return Ok(String::new());
    }
    let sent = store.ensure_mailbox(&account.id, MailboxRole::Sent)?;
    Ok(store.add_message(&account.id, &sent.path, &wire, Flags { seen: true, ..Default::default() })?.id)
}

/// Queues `draft` and sends the Outbox right away; returns the outbox report. If sending fails the message stays
/// in the Outbox for a later [`send_outbox`].
pub fn send_draft(
    store: &mut MailStore,
    account_id: &str,
    draft: &Draft,
    opts: &BuildOptions,
    creds: &Credentials,
    net: &NetOptions,
) -> Result<OutboxReport> {
    store.queue_outbox(account_id, draft, opts)?;
    send_outbox(store, account_id, creds, net)
}
