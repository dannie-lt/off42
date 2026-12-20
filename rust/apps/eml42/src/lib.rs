//! EML42, the OFF42 mail app on Windows and Linux: a `pane42::PaneApp` over `eml42-core`.
//!
//! IMAP/SMTP accounts (provider presets, app passwords), mailboxes with unread counts, an Important (flagged)
//! view, conversations sorted by date, the reading pane (plain text; HTML is shown as text, remote content is never
//! loaded), compose/reply/reply all/forward with attachments, drafts and an outbox, search with operators, `.eml`
//! and `.mbox` import/export, and the shared OFF42 contacts. Network work runs on a worker thread with its own store
//! instance; changes made in the window meanwhile are replayed after the store is reloaded.
//!
//! Data: `<local data>/EML42` (or `$OFF42_DATA_DIR/EML42`); contacts in `<…>/Contacts`.
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use contacts42_ui::ContactsPane;
use eml42_core::net::{send_outbox, sync_account, test_account, NetOptions, SyncOptions};
use eml42_core::{
    detect_provider, format_address_list, make_reply, parse_address_list, Account, Address, Attachment,
    BuildOptions, Credentials, Draft, MailStore, Mailbox, MailboxRole, Message, MessageSummary, ReplyContext,
    ReplyKind, Security, DEFAULT_ATTRIBUTION, DEFAULT_FORWARD_HEADER,
};
use pane42::{
    Avatar, Block, Button, ButtonStyle, Card, Column, Dialog, Effect, Event, Field, FileFilter, Menu, MenuItem,
    PaneApp, Paragraph, ParagraphKind, Row, Screen, Span, TextInput, TextStyle, TopBar,
};

pub(crate) fn t(s: &str) -> String {
    suite42_app::localization::text(s)
}

/// Translates `s`, then fills `{name}` placeholders.
pub(crate) fn tf(s: &str, args: &[(&str, String)]) -> String {
    let mut out = t(s);
    for (k, v) in args {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

pub(crate) fn tc(s: &str, count: usize) -> String {
    suite42_app::localization::count_text(s, count)
}

fn data_base() -> Option<PathBuf> {
    std::env::var_os("OFF42_DATA_DIR").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(suite42_app::storage::local_data)
}

/// Where a view of the window is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Mailbox { account: String, path: String },
    Important,
    Contacts,
}

/// A change made while a sync ran; replayed on the reloaded store.
#[derive(Clone, Debug)]
enum Op {
    Seen(String, String, bool),
    Flagged(String, String, bool),
    Move(String, String, String),
    Delete(String, String),
    Outbox(String, Draft),
    SaveDraft(String, Draft, Option<String>),
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Compose {
    account: usize,
    to: String,
    cc: String,
    bcc: String,
    subject: String,
    body: String,
    attachments: Vec<Attachment>,
    in_reply_to: Option<String>,
    references: Vec<String>,
    /// The draft this replaces when saved again.
    draft_id: Option<String>,
    error: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct AccountForm {
    /// Editing an existing account.
    id: Option<String>,
    name: String,
    email: String,
    password: String,
    imap_host: String,
    imap_port: String,
    imap_tls: usize,
    smtp_host: String,
    smtp_port: String,
    smtp_tls: usize,
    username: String,
    signature: String,
    error: String,
    testing: bool,
}

const SECURITY: [Security; 2] = [Security::Tls, Security::StartTls];

fn security_index(s: Security) -> usize {
    usize::from(s == Security::StartTls)
}

enum Done {
    Sync { account: String, result: Result<(u32, u32, Vec<String>), String> },
    Test { form: Box<AccountForm>, result: Result<(), String> },
}

/// The EML42 window model.
pub struct EmlApp {
    store: MailStore,
    dir: PathBuf,
    net: NetOptions,
    contacts: ContactsPane,
    place: Place,
    selected: Option<String>,
    query: String,
    compose: Option<Compose>,
    account_form: Option<AccountForm>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    syncing: Vec<String>,
    pending: Vec<Op>,
    last_sync: Option<Instant>,
    status: String,
}

impl EmlApp {
    /// Opens the user's mail (`<local data>/EML42`) and contacts.
    pub fn open_default() -> Result<EmlApp, String> {
        let base = data_base().ok_or("No data folder")?;
        Self::open(&base.join("EML42"), &base.join("Contacts"), NetOptions::default())
    }

    /// Opens mail in `dir` and contacts in `contacts_dir` with these network options (tests add their CA or plain
    /// servers).
    pub fn open(dir: &Path, contacts_dir: &Path, net: NetOptions) -> Result<EmlApp, String> {
        suite42_app::localization::prefer_app_catalogs(&["eml42", "contacts"]);
        let store = MailStore::open(dir).map_err(|e| e.to_string())?;
        let contacts = ContactsPane::open(contacts_dir)?;
        let (tx, rx) = channel();
        let place = match store.accounts().first() {
            Some(a) => Place::Mailbox { account: a.id.clone(), path: "INBOX".into() },
            None => Place::Important,
        };
        let mut app = EmlApp {
            store,
            dir: dir.to_path_buf(),
            net,
            contacts,
            place,
            selected: None,
            query: String::new(),
            compose: None,
            account_form: None,
            tx,
            rx,
            syncing: Vec::new(),
            pending: Vec::new(),
            last_sync: None,
            status: String::new(),
        };
        app.fix_place();
        Ok(app)
    }

    pub fn store(&self) -> &MailStore {
        &self.store
    }

    pub fn place(&self) -> &Place {
        &self.place
    }

    pub fn is_syncing(&self) -> bool {
        !self.syncing.is_empty()
    }

    /// Points the place at an existing inbox of the account (paths differ between servers).
    fn fix_place(&mut self) {
        if let Place::Mailbox { account, path } = &self.place {
            let boxes = self.store.mailboxes(account).unwrap_or_default();
            if !boxes.iter().any(|b| &b.path == path) {
                let inbox = boxes.iter().find(|b| b.role == MailboxRole::Inbox).or(boxes.first()).map(|b| b.path.clone());
                if let Some(p) = inbox {
                    self.place = Place::Mailbox { account: account.clone(), path: p };
                }
            }
        }
        if self.store.accounts().is_empty() && self.place != Place::Contacts {
            self.place = Place::Important;
        }
    }

    fn role_name(b: &Mailbox) -> String {
        match b.role {
            MailboxRole::Inbox => t("Inbox"),
            MailboxRole::Sent => t("Sent"),
            MailboxRole::Drafts => t("Drafts"),
            MailboxRole::Trash => t("Trash"),
            MailboxRole::Archive => t("Archive"),
            MailboxRole::Junk => t("Junk"),
            MailboxRole::Outbox => t("Outbox"),
            MailboxRole::All => t("All Mail"),
            MailboxRole::Flagged => t("Important"),
            MailboxRole::Other => b.name.clone(),
        }
    }

    fn role_icon(r: MailboxRole) -> &'static str {
        match r {
            MailboxRole::Inbox => "envelope",
            MailboxRole::Sent => "arrow",
            MailboxRole::Drafts => "pen",
            MailboxRole::Trash => "trash",
            MailboxRole::Archive => "archive",
            MailboxRole::Junk => "warn",
            MailboxRole::Outbox => "upload",
            MailboxRole::Flagged => "star",
            _ => "folder",
        }
    }

    fn role_order(r: MailboxRole) -> u8 {
        match r {
            MailboxRole::Inbox => 0,
            MailboxRole::Drafts => 1,
            MailboxRole::Sent => 2,
            MailboxRole::Outbox => 3,
            MailboxRole::Archive => 4,
            MailboxRole::Junk => 5,
            MailboxRole::Trash => 6,
            _ => 7,
        }
    }

    fn sidebar(&self) -> Column {
        let mut blocks = vec![Block::buttons(vec![Button::primary("compose", t("New Message"), "pen")
            .enabled(!self.store.accounts().is_empty())])];
        let important: usize = self
            .store
            .accounts()
            .iter()
            .map(|a| self.store.flagged_messages(&a.id).map(|m| m.len()).unwrap_or(0))
            .sum();
        let mut fav = Row::new("place:important", t("Important"));
        fav.icon = "star".into();
        fav.selected = self.place == Place::Important;
        fav.trailing = if important > 0 { important.to_string() } else { String::new() };
        let mut contacts = Row::new("place:contacts", t("Contacts"));
        contacts.icon = "person".into();
        contacts.selected = self.place == Place::Contacts;
        blocks.push(Block::List { id: "places".into(), rows: vec![fav, contacts], empty: String::new() });
        for a in self.store.accounts() {
            let mut boxes = self.store.mailboxes(&a.id).unwrap_or_default();
            boxes.retain(|b| b.selectable && b.role != MailboxRole::All && b.role != MailboxRole::Flagged);
            boxes.sort_by_key(|b| (Self::role_order(b.role), b.name.to_lowercase()));
            let rows = boxes
                .iter()
                .map(|b| {
                    let mut r = Row::new(format!("box:{}\n{}", a.id, b.path), Self::role_name(b));
                    r.icon = Self::role_icon(b.role).into();
                    r.selected = self.place == Place::Mailbox { account: a.id.clone(), path: b.path.clone() };
                    let n = if b.role == MailboxRole::Outbox || b.role == MailboxRole::Drafts { b.total } else { b.unread };
                    r.trailing = if n > 0 { n.to_string() } else { String::new() };
                    r.bold = b.unread > 0 && b.role == MailboxRole::Inbox;
                    r
                })
                .collect();
            blocks.push(Block::label(if a.display_name.is_empty() || a.display_name == a.email {
                a.email.clone()
            } else {
                format!("{} · {}", a.display_name, a.email)
            }));
            blocks.push(Block::List { id: format!("boxes:{}", a.id), rows, empty: String::new() });
        }
        Column {
            width: 236,
            blocks,
            footer: vec![Block::buttons(vec![Button::new("add-account", t("Add Mailbox…")).with_icon("plus")])],
        }
    }

    /// Messages of the current place (search applied), newest first.
    fn messages(&self) -> Vec<MessageSummary> {
        let q = self.query.trim();
        let mut list = match &self.place {
            Place::Mailbox { account, path } => {
                if q.is_empty() {
                    self.store.messages(account, path).unwrap_or_default()
                } else {
                    self.store.search(account, q, Some(path)).unwrap_or_default()
                }
            }
            Place::Important => self
                .store
                .accounts()
                .iter()
                .flat_map(|a| {
                    let all = self.store.flagged_messages(&a.id).unwrap_or_default();
                    if q.is_empty() {
                        all
                    } else {
                        let found: std::collections::HashSet<String> =
                            self.store.search(&a.id, q, None).unwrap_or_default().into_iter().map(|m| m.id).collect();
                        all.into_iter().filter(|m| found.contains(&m.id)).collect()
                    }
                })
                .collect(),
            Place::Contacts => Vec::new(),
        };
        list.sort_by_key(|m| std::cmp::Reverse(m.date));
        list
    }

    fn current_box(&self) -> Option<Mailbox> {
        let Place::Mailbox { account, path } = &self.place else { return None };
        self.store.mailboxes(account).ok()?.into_iter().find(|b| &b.path == path)
    }

    fn message_rows(&self) -> Vec<Row> {
        let sent_like = self.current_box().is_some_and(|b| matches!(b.role, MailboxRole::Sent | MailboxRole::Drafts | MailboxRole::Outbox));
        let now = chrono::Local::now();
        self.messages()
            .into_iter()
            .map(|m| {
                let who = if sent_like { &m.to } else { &m.from };
                let name = who
                    .first()
                    .map(|a| self.contacts.display_name_for_email(&a.email).unwrap_or_else(|| a.display_name().to_string()))
                    .unwrap_or_else(|| t("No sender"));
                let mut r = Row::new(format!("msg:{}\n{}", m.account_id, m.id), name.clone());
                r.avatar = Some(Avatar { initials: pane42::initials(&name), color: pane42::avatar_color(&name), online: false });
                r.subtitle = if m.subject.trim().is_empty() { t("(no subject)") } else { m.subject.clone() };
                r.detail = m.snippet.clone();
                r.trailing = list_date(m.date, &now);
                r.bold = !m.flags.seen;
                r.selected = self.selected.as_deref() == Some(m.id.as_str());
                if m.flags.flagged {
                    r.marks.push("star".into());
                }
                if m.has_attachments() {
                    r.marks.push("attach".into());
                }
                if m.flags.answered {
                    r.marks.push("reply".into());
                }
                r
            })
            .collect()
    }

    fn selected_message(&self) -> Option<(String, Message)> {
        let id = self.selected.as_deref()?;
        let account = self.messages().into_iter().find(|m| m.id == id).map(|m| m.account_id)?;
        self.store.message(&account, id).ok().map(|m| (account, m))
    }

    fn reading_pane(&self) -> Vec<Block> {
        let Some((account, m)) = self.selected_message() else {
            let empty = self.store.accounts().is_empty();
            return vec![Block::Empty {
                icon: "envelope".into(),
                title: if empty { t("Connect your mail") } else { t("No message selected") },
                text: if empty { t("Gmail, Outlook, iCloud, Yandex or your own server over IMAP and SMTP.") } else { String::new() },
                button: empty.then(|| Button::primary("add-account", t("Connect Mailbox"), "plus")),
            }];
        };
        let sender = m.from.first().cloned().unwrap_or_default();
        let sender_name = self.contacts.display_name_for_email(&sender.email).unwrap_or_else(|| sender.display_name().to_string());
        let mut lines = vec![tf("To: {to}", &[("to", format_address_list(&m.to))])];
        if !m.cc.is_empty() {
            lines.push(tf("Cc: {cc}", &[("cc", format_address_list(&m.cc))]));
        }
        lines.push(long_date(m.date));
        let draft = self.store.summary(&account, &m.id).is_ok_and(|s| s.flags.draft);
        let mut actions = if draft {
            vec![Button::primary("edit-draft", t("Continue Editing"), "pen")]
        } else {
            vec![
                Button::icon("reply", t("Reply"), "undo"),
                Button::icon("reply-all", t("Reply All"), "back"),
                Button::icon("forward", t("Forward"), "redo"),
            ]
        };
        actions.push(Button::icon("flag", if m.flags.flagged { t("Remove from Important") } else { t("Mark as Important") }, "star").on(m.flags.flagged));
        actions.push(Button::icon("archive", t("Move to Archive"), "archive"));
        actions.push(Button::icon("delete", t("Delete"), "trash"));
        let mut blocks = vec![
            Block::heading(if m.subject.trim().is_empty() { t("(no subject)") } else { m.subject.clone() }, 2),
            Block::Person {
                avatar: Avatar { initials: pane42::initials(&sender_name), color: pane42::avatar_color(&sender_name), online: false },
                title: if sender.email.is_empty() { t("No sender") } else { format!("{sender_name} <{}>", sender.email) },
                subtitle: lines.join("\n"),
                actions,
            },
        ];
        if m.html_body.is_some() {
            blocks.push(Block::Text { text: t("Remote content is hidden to protect your privacy."), style: TextStyle::Secondary });
        }
        blocks.push(Block::Rich { id: "body".into(), paragraphs: body_paragraphs(&m.display_text()) });
        let files: Vec<&Attachment> = m.attachments.iter().filter(|a| !a.inline || a.content_id.is_empty()).collect();
        if !files.is_empty() {
            blocks.push(Block::label(tc("%d attachment|%d attachments", files.len())));
            blocks.push(Block::Cards {
                cards: files
                    .iter()
                    .enumerate()
                    .map(|(i, a)| Card {
                        id: format!("att:{i}"),
                        icon: "file".into(),
                        title: a.filename.clone(),
                        subtitle: human_size(a.size),
                        actions: vec![
                            Button::new(&format!("att-open:{i}"), t("Open")),
                            Button::new(&format!("att-save:{i}"), t("Save Attachment…")),
                        ],
                    })
                    .collect(),
            });
        }
        if !sender.email.is_empty() && self.contacts.display_name_for_email(&sender.email).is_none() {
            blocks.push(Block::buttons(vec![Button::new("add-sender", t("Add Sender to Contacts")).with_icon("person").style(ButtonStyle::Plain)]));
        }
        blocks
    }

    fn compose_dialog(&self, c: &Compose) -> Dialog {
        let accounts = self.store.accounts();
        let mut blocks = vec![Block::Form {
            id: "compose".into(),
            fields: vec![
                Field::choice("c:from", t("From"), accounts.iter().map(|a| a.address().to_header()).collect(), c.account),
                Field::text("c:to", t("To"), &c.to),
                Field::text("c:cc", t("Cc"), &c.cc),
                Field::text("c:bcc", t("Bcc"), &c.bcc),
                Field::text("c:subject", t("Subject"), &c.subject),
                Field::multiline("c:body", t("Message"), &c.body),
            ],
        }];
        let last = c.to.rsplit(',').next().unwrap_or("").trim();
        if last.len() >= 2 && !last.contains('@') {
            let s = self.contacts.email_suggestions(last, 5);
            if !s.is_empty() {
                blocks.insert(1, Block::Chips { chips: s.iter().enumerate().map(|(i, x)| Button::new(&format!("sugg:{i}"), x.clone())).collect() });
            }
        }
        if !c.attachments.is_empty() {
            blocks.push(Block::Chips {
                chips: c
                    .attachments
                    .iter()
                    .enumerate()
                    .map(|(i, a)| Button::new(&format!("unattach:{i}"), format!("{} · {} ✕", a.filename, human_size(a.size))).with_icon("attach"))
                    .collect(),
            });
        }
        if !c.error.is_empty() {
            blocks.push(Block::Text { text: c.error.clone(), style: TextStyle::Error });
        }
        Dialog {
            id: "compose".into(),
            title: if c.subject.trim().is_empty() { t("New Message") } else { c.subject.clone() },
            blocks,
            buttons: vec![
                Button::new("attach", t("Attach Files")).with_icon("attach"),
                Button::new("compose:cancel", t("Cancel")),
                Button::new("save-draft", t("Save Draft")),
                Button::primary("send", t("Send"), "arrow"),
            ],
            width: 720,
        }
    }

    fn account_dialog(&self, f: &AccountForm) -> Dialog {
        let mut fields = vec![
            Field::text("a:name", t("Name"), &f.name),
            Field::text("a:email", t("Email"), &f.email).placeholder("name@example.com"),
            Field::secret("a:password", t("Password or app password"), &f.password),
            Field::note("a:servers", t("Servers")),
            Field::text("a:imap-host", t("IMAP server"), &f.imap_host),
            Field::text("a:imap-port", t("Port"), &f.imap_port),
            Field::choice("a:imap-tls", t("Security"), vec!["SSL/TLS".into(), "STARTTLS".into()], f.imap_tls),
            Field::text("a:smtp-host", t("SMTP server"), &f.smtp_host),
            Field::text("a:smtp-port", t("Port"), &f.smtp_port),
            Field::choice("a:smtp-tls", t("Security"), vec!["SSL/TLS".into(), "STARTTLS".into()], f.smtp_tls),
            Field::text("a:username", t("User name"), &f.username),
            Field::multiline("a:signature", t("Signature"), &f.signature),
        ];
        if f.id.is_some() {
            fields.retain(|x| x.id != "a:email");
        }
        let mut blocks = vec![
            Block::Text { text: t("Gmail, iCloud, Outlook and Yandex need an app password made in the account's security settings."), style: TextStyle::Secondary },
            Block::Form { id: "account".into(), fields },
            Block::Text { text: t("The password is kept in a file only your user account can read."), style: TextStyle::Secondary },
        ];
        if f.testing {
            blocks.push(Block::Text { text: t("Connecting…"), style: TextStyle::Secondary });
        }
        if !f.error.is_empty() {
            blocks.push(Block::Text { text: f.error.clone(), style: TextStyle::Error });
        }
        let mut buttons = Vec::new();
        if f.id.is_some() {
            buttons.push(Button::new("a:remove", t("Remove…")).style(ButtonStyle::Danger));
        }
        buttons.push(Button::new("account:cancel", t("Cancel")));
        buttons.push(Button::primary("a:save", if f.id.is_some() { t("Save") } else { t("Connect") }, "").enabled(!f.testing));
        Dialog {
            id: "account".into(),
            title: if f.id.is_some() { t("Mailbox Settings…").trim_end_matches('…').to_string() } else { t("Connect Mailbox") },
            blocks,
            buttons,
            width: 520,
        }
    }

    fn menus(&self) -> Vec<Menu> {
        let has_msg = self.selected.is_some();
        let has_acc = !self.store.accounts().is_empty();
        let in_box = matches!(self.place, Place::Mailbox { .. });
        let mut file = vec![
            MenuItem::new("compose", t("New Message")).shortcut("Ctrl+N").enabled(has_acc),
            MenuItem::new("open-eml", t("Open .eml…")).shortcut("Ctrl+O").enabled(has_acc),
            MenuItem::new("save-eml", t("Save as .eml…")).shortcut("Ctrl+S").enabled(has_msg),
            MenuItem::new("import-mbox", t("Import Mailbox (.mbox)…")).enabled(in_box).separated(),
            MenuItem::new("export-mbox", t("Export Mailbox as .mbox…")).enabled(in_box),
            MenuItem::new("add-account", t("Add Mailbox…")).separated(),
        ];
        for a in self.store.accounts() {
            file.push(MenuItem::new(&format!("edit-account:{}", a.id), tf("Settings of {email}…", &[("email", a.email.clone())])));
        }
        file.push(MenuItem::new("quit", t("Quit EML42")).shortcut("Ctrl+Q").separated());
        let message = vec![
            MenuItem::new("get-mail", t("Get New Mail")).shortcut("F5").enabled(has_acc && self.syncing.is_empty()),
            MenuItem::new("reply", t("Reply")).shortcut("Ctrl+R").enabled(has_msg).separated(),
            MenuItem::new("reply-all", t("Reply All")).shortcut("Ctrl+Shift+R").enabled(has_msg),
            MenuItem::new("forward", t("Forward")).shortcut("Ctrl+L").enabled(has_msg),
            MenuItem::new("mark-unread", t("Mark as Unread")).shortcut("Ctrl+U").enabled(has_msg).separated(),
            MenuItem::new("mark-read", t("Mark as Read")).enabled(has_msg),
            MenuItem::new("flag", t("Mark as Important")).shortcut("Ctrl+Shift+L").enabled(has_msg),
            MenuItem::new("archive", t("Move to Archive")).shortcut("Ctrl+Shift+A").enabled(has_msg).separated(),
            MenuItem::new("junk", t("Move to Junk")).enabled(has_msg),
            MenuItem::new("delete", t("Delete")).shortcut("Delete").enabled(has_msg),
        ];
        let mut contacts = self.contacts.menu_items();
        contacts.insert(0, MenuItem::new("place:contacts", t("Show Contacts")).shortcut("Ctrl+Shift+C"));
        vec![
            Menu { title: t("File"), items: file },
            Menu { title: t("Message"), items: message },
            Menu { title: t("Contacts"), items: contacts },
        ]
    }

    // MARK: changes (recorded while a sync runs)

    fn apply(&mut self, op: Op) -> Result<(), String> {
        let r = match &op {
            Op::Seen(a, id, v) => self.store.set_seen(a, id, *v),
            Op::Flagged(a, id, v) => self.store.set_flagged(a, id, *v),
            Op::Move(a, id, dest) => self.store.move_message(a, id, dest).map(|_| ()),
            Op::Delete(a, id) => self.store.delete_message(a, id),
            Op::Outbox(a, d) => self.store.queue_outbox(a, d, &BuildOptions::now()).map(|_| ()),
            Op::SaveDraft(a, d, replace) => self.store.save_draft(a, d, replace.as_deref(), &BuildOptions::now()).map(|_| ()),
        };
        if !self.syncing.is_empty() {
            self.pending.push(op);
        }
        r.map_err(|e| e.to_string())
    }

    fn selected_summary(&self) -> Option<MessageSummary> {
        let id = self.selected.as_deref()?;
        self.messages().into_iter().find(|m| m.id == id)
    }

    fn move_selected(&mut self, role: MailboxRole) -> Vec<Effect> {
        let Some(m) = self.selected_summary() else { return Vec::new() };
        let dest = match self.store.ensure_mailbox(&m.account_id, role) {
            Ok(b) => b.path,
            Err(e) => return vec![Effect::error(e.to_string())],
        };
        if dest == m.mailbox {
            return Vec::new();
        }
        self.select_next(&m.id);
        match self.apply(Op::Move(m.account_id.clone(), m.id.clone(), dest)) {
            Ok(()) => Vec::new(),
            Err(e) => vec![Effect::error(e)],
        }
    }

    fn select_next(&mut self, id: &str) {
        let list = self.messages();
        let i = list.iter().position(|m| m.id == id);
        self.selected = i.and_then(|i| list.get(i + 1).or_else(|| i.checked_sub(1).and_then(|j| list.get(j)))).map(|m| m.id.clone());
    }

    fn select_message(&mut self, id: &str) {
        self.selected = Some(id.into());
        if let Some(m) = self.selected_summary() {
            if !m.flags.seen {
                let _ = self.apply(Op::Seen(m.account_id.clone(), m.id.clone(), true));
            }
        }
    }

    // MARK: compose

    fn account_index(&self, id: &str) -> usize {
        self.store.accounts().iter().position(|a| a.id == id).unwrap_or(0)
    }

    fn new_compose(&self, to: &str) -> Compose {
        let account = match &self.place {
            Place::Mailbox { account, .. } => self.account_index(account),
            _ => 0,
        };
        let sig = self.store.accounts().get(account).map(|a| a.signature.clone()).unwrap_or_default();
        Compose { account, to: to.into(), body: if sig.is_empty() { String::new() } else { format!("\n\n-- \n{sig}") }, ..Default::default() }
    }

    fn reply(&mut self, kind: ReplyKind) -> Vec<Effect> {
        let Some((account, m)) = self.selected_message() else { return Vec::new() };
        let Ok(acc) = self.store.account(&account) else { return Vec::new() };
        let ctx = ReplyContext {
            from: acc.address(),
            self_addresses: acc.own_addresses(),
            attribution: t(DEFAULT_ATTRIBUTION),
            forward_header: t(DEFAULT_FORWARD_HEADER),
            date_text: long_date(m.date),
        };
        let d = make_reply(&m, kind, &ctx);
        self.compose = Some(Compose {
            account: self.account_index(&account),
            to: format_address_list(&d.to),
            cc: format_address_list(&d.cc),
            bcc: String::new(),
            subject: d.subject,
            body: d.text_body,
            attachments: d.attachments,
            in_reply_to: d.in_reply_to,
            references: d.references,
            draft_id: None,
            error: String::new(),
        });
        Vec::new()
    }

    fn draft_of(&self, c: &Compose) -> Result<(String, Draft), String> {
        let accounts = self.store.accounts();
        let acc = accounts.get(c.account).ok_or_else(|| t("Connect a mailbox first."))?;
        let d = Draft {
            from: acc.address(),
            to: parse_address_list(&c.to),
            cc: parse_address_list(&c.cc),
            bcc: parse_address_list(&c.bcc),
            subject: c.subject.trim().to_string(),
            text_body: c.body.clone(),
            attachments: c.attachments.clone(),
            in_reply_to: c.in_reply_to.clone(),
            references: c.references.clone(),
            ..Default::default()
        };
        Ok((acc.id.clone(), d))
    }

    fn send(&mut self) -> Vec<Effect> {
        let Some(c) = self.compose.clone() else { return Vec::new() };
        let (account, d) = match self.draft_of(&c) {
            Ok(x) => x,
            Err(e) => {
                self.compose.as_mut().unwrap().error = e;
                return Vec::new();
            }
        };
        let bad: Vec<String> = [&c.to, &c.cc, &c.bcc]
            .iter()
            .flat_map(|s| s.split(','))
            .map(str::trim)
            .filter(|s| !s.is_empty() && parse_address_list(s).iter().all(|a| !a.email.contains('@')))
            .map(String::from)
            .collect();
        if !bad.is_empty() {
            self.compose.as_mut().unwrap().error = tf("Not an email address: {address}", &[("address", bad.join(", "))]);
            return Vec::new();
        }
        if d.to.is_empty() && d.cc.is_empty() && d.bcc.is_empty() {
            self.compose.as_mut().unwrap().error = t("Add at least one recipient.");
            return Vec::new();
        }
        if let Err(e) = self.apply(Op::Outbox(account.clone(), d)) {
            self.compose.as_mut().unwrap().error = e;
            return Vec::new();
        }
        if let Some(old) = c.draft_id {
            let _ = self.store.delete_permanently(&account, &old);
        }
        self.compose = None;
        self.start_sync(&account);
        vec![Effect::toast(t("Sending…"))]
    }

    fn save_draft(&mut self) -> Vec<Effect> {
        let Some(c) = self.compose.clone() else { return Vec::new() };
        let Ok((account, d)) = self.draft_of(&c) else { return Vec::new() };
        match self.apply(Op::SaveDraft(account, d, c.draft_id.clone())) {
            Ok(()) => {
                self.compose = None;
                vec![Effect::toast(t("Moved to Drafts"))]
            }
            Err(e) => vec![Effect::error(e)],
        }
    }

    // MARK: accounts and network

    fn form_for(&self, id: Option<&str>) -> AccountForm {
        match id.and_then(|id| self.store.account(id).ok()) {
            Some(a) => AccountForm {
                id: Some(a.id.clone()),
                name: a.display_name.clone(),
                email: a.email.clone(),
                password: String::new(),
                imap_host: a.imap_host.clone(),
                imap_port: a.imap_port.to_string(),
                imap_tls: security_index(a.imap_security),
                smtp_host: a.smtp_host.clone(),
                smtp_port: a.smtp_port.to_string(),
                smtp_tls: security_index(a.smtp_security),
                username: a.username.clone(),
                signature: a.signature.clone(),
                ..Default::default()
            },
            None => AccountForm { imap_port: "993".into(), smtp_port: "465".into(), ..Default::default() },
        }
    }

    /// Fills the server fields from the provider table when the address changes.
    fn email_changed(f: &mut AccountForm) {
        if !f.email.contains('@') {
            return;
        }
        let p = detect_provider(f.email.trim());
        f.imap_host = p.imap_host;
        f.imap_port = p.imap_port.to_string();
        f.imap_tls = security_index(p.imap_security);
        f.smtp_host = p.smtp_host;
        f.smtp_port = p.smtp_port.to_string();
        f.smtp_tls = security_index(p.smtp_security);
        f.username = f.email.trim().to_string();
    }

    fn account_from_form(&self, f: &AccountForm) -> Result<Account, String> {
        let mut a = match &f.id {
            Some(id) => self.store.account(id).map_err(|e| e.to_string())?,
            None => {
                let email = f.email.trim();
                if Address::parse(email).is_none_or(|a| !a.email.contains('@')) {
                    return Err(t("Enter your email address."));
                }
                Account::for_email(email, f.name.trim())
            }
        };
        if !f.name.trim().is_empty() {
            a.display_name = f.name.trim().into();
        }
        a.imap_host = f.imap_host.trim().into();
        a.smtp_host = f.smtp_host.trim().into();
        a.imap_port = f.imap_port.trim().parse().map_err(|_| t("Enter a port number."))?;
        a.smtp_port = f.smtp_port.trim().parse().map_err(|_| t("Enter a port number."))?;
        // A server preset to plain text (tests) is kept as it is; the form offers only encrypted connections.
        if a.imap_security != Security::Plain {
            a.imap_security = SECURITY[f.imap_tls.min(1)];
        }
        if a.smtp_security != Security::Plain {
            a.smtp_security = SECURITY[f.smtp_tls.min(1)];
        }
        if !f.username.trim().is_empty() {
            a.username = f.username.trim().into();
        }
        a.signature = f.signature.clone();
        if a.imap_host.is_empty() || a.smtp_host.is_empty() {
            return Err(t("Enter the IMAP and SMTP servers."));
        }
        Ok(a)
    }

    fn save_account(&mut self) -> Vec<Effect> {
        let Some(f) = self.account_form.clone() else { return Vec::new() };
        let account = match self.account_from_form(&f) {
            Ok(a) => a,
            Err(e) => {
                self.account_form.as_mut().unwrap().error = e;
                return Vec::new();
            }
        };
        if f.id.is_some() && f.password.is_empty() {
            // Settings only: no new password to check.
            return match self.store.update_account(account) {
                Ok(()) => {
                    self.account_form = None;
                    Vec::new()
                }
                Err(e) => vec![Effect::error(e.to_string())],
            };
        }
        if f.password.is_empty() {
            self.account_form.as_mut().unwrap().error = t("Enter the password or app password.");
            return Vec::new();
        }
        let creds = Credentials::password(&account.username, &f.password);
        let net = self.net.clone();
        let tx = self.tx.clone();
        let form = Box::new(f);
        self.account_form.as_mut().unwrap().testing = true;
        self.account_form.as_mut().unwrap().error.clear();
        std::thread::spawn(move || {
            let result = test_account(&account, &creds, &net).map_err(|e| e.message().to_string());
            let _ = tx.send(Done::Test { form, result });
        });
        Vec::new()
    }

    fn finish_test(&mut self, form: AccountForm, result: Result<(), String>) -> Vec<Effect> {
        if let Some(f) = self.account_form.as_mut() {
            f.testing = false;
        }
        if let Err(e) = result {
            if let Some(f) = self.account_form.as_mut() {
                f.error = e;
            }
            return Vec::new();
        }
        let account = match self.account_from_form(&form) {
            Ok(a) => a,
            Err(e) => return vec![Effect::error(e)],
        };
        let saved = if form.id.is_some() {
            self.store.update_account(account.clone()).map(|_| account)
        } else {
            self.store.add_account(account)
        };
        match saved.and_then(|a| self.store.set_secret(&a.id, &form.password).map(|_| a)) {
            Ok(a) => {
                self.account_form = None;
                let _ = self.store.ensure_mailbox(&a.id, MailboxRole::Inbox);
                self.place = Place::Mailbox { account: a.id.clone(), path: "INBOX".into() };
                self.fix_place();
                self.start_sync(&a.id);
                vec![Effect::toast(t("Connected. Checking for mail…"))]
            }
            Err(e) => vec![Effect::error(e.to_string())],
        }
    }

    /// Sends the outbox and syncs one account on a worker thread with its own store.
    pub fn start_sync(&mut self, account: &str) {
        if self.syncing.iter().any(|a| a == account) {
            return;
        }
        self.syncing.push(account.into());
        self.last_sync = Some(Instant::now());
        let (dir, net, tx, account) = (self.dir.clone(), self.net.clone(), self.tx.clone(), account.to_string());
        std::thread::spawn(move || {
            let result = (|| -> Result<(u32, u32, Vec<String>), String> {
                let mut store = MailStore::open(&dir).map_err(|e| e.to_string())?;
                let creds = store.credentials(&account).map_err(|e| e.message().to_string())?;
                let out = send_outbox(&mut store, &account, &creds, &net).map_err(|e| e.message().to_string())?;
                let mut errors: Vec<String> = out.failed.iter().map(|f| f.error.clone()).collect();
                let opts = SyncOptions { net: net.clone(), ..Default::default() };
                let r = sync_account(&mut store, &account, &creds, &opts).map_err(|e| e.message().to_string())?;
                errors.extend(r.errors);
                Ok((r.new_messages, out.sent.len() as u32, errors))
            })();
            let _ = tx.send(Done::Sync { account, result });
        });
    }

    fn finish_sync(&mut self, account: String, result: Result<(u32, u32, Vec<String>), String>) -> Vec<Effect> {
        self.syncing.retain(|a| a != &account);
        let mut effects = Vec::new();
        // Reload what the worker wrote, then replay the changes made meanwhile.
        match MailStore::open(&self.dir) {
            Ok(store) => self.store = store,
            Err(e) => effects.push(Effect::error(e.to_string())),
        }
        if self.syncing.is_empty() {
            for op in std::mem::take(&mut self.pending) {
                let _ = self.apply(op);
            }
        }
        self.fix_place();
        let email = self.store.account(&account).map(|a| a.email).unwrap_or_default();
        match result {
            Ok((new, sent, errors)) => {
                self.status = tf("Updated {time}", &[("time", chrono::Local::now().format("%H:%M").to_string())]);
                if sent > 0 {
                    effects.push(Effect::toast(tc("%d message sent|%d messages sent", sent as usize)));
                }
                if new > 0 {
                    effects.push(Effect::Notify { title: email.clone(), text: tc("%d new message|%d new messages", new as usize) });
                }
                if let Some(e) = errors.first() {
                    effects.push(Effect::error(format!("{email}: {e}")));
                }
            }
            Err(e) => {
                self.status = tf("{email}: {error}", &[("email", email.clone()), ("error", e.clone())]);
                effects.push(Effect::error(format!("{email}: {e}")));
            }
        }
        effects
    }

    // MARK: files

    fn import_files(&mut self, paths: &[PathBuf]) -> Vec<Effect> {
        let (account, path) = match &self.place {
            Place::Mailbox { account, path } => (account.clone(), path.clone()),
            _ => match self.store.accounts().first() {
                Some(a) => (a.id.clone(), "INBOX".into()),
                None => return vec![Effect::error(t("Connect a mailbox first."))],
            },
        };
        let (mut n, mut effects) = (0usize, Vec::new());
        let mut contacts = Vec::new();
        for p in paths {
            let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if ext == "vcf" || ext == "csv" {
                contacts.push(p.clone());
                continue;
            }
            let data = match std::fs::read(p) {
                Ok(d) => d,
                Err(e) => {
                    effects.push(Effect::error(format!("{}: {e}", p.display())));
                    continue;
                }
            };
            let r = if ext == "mbox" || data.starts_with(b"From ") {
                self.store.import_mbox(&account, &path, &data).map(|ids| ids.len())
            } else {
                self.store.import_eml(&account, &path, &data).map(|s| {
                    self.selected = Some(s.id);
                    1
                })
            };
            match r {
                Ok(k) => n += k,
                Err(e) => effects.push(Effect::error(format!("{}: {}", p.display(), e.message()))),
            }
        }
        if !contacts.is_empty() {
            effects.extend(self.contacts.import_paths(&contacts));
        }
        if n > 0 {
            effects.push(Effect::toast(tc("Imported %d message|Imported %d messages", n)));
        }
        effects
    }

    fn attachment(&self, i: usize) -> Option<Attachment> {
        let (_, m) = self.selected_message()?;
        m.attachments.into_iter().filter(|a| !a.inline || a.content_id.is_empty()).nth(i)
    }

    fn picked(&mut self, request: &str, paths: Vec<PathBuf>) -> Vec<Effect> {
        let Some(path) = paths.first().cloned() else { return Vec::new() };
        let write = |p: &Path, data: &[u8]| match std::fs::write(p, data) {
            Ok(()) => vec![Effect::toast(tf("Saved {file}", &[("file", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())]))],
            Err(e) => vec![Effect::error(e.to_string())],
        };
        match request {
            "open-eml" | "import-mbox" => self.import_files(&paths),
            "attach" => {
                let Some(c) = self.compose.as_mut() else { return Vec::new() };
                let mut effects = Vec::new();
                for p in paths {
                    match std::fs::read(&p) {
                        Ok(data) => {
                            let filename = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            c.attachments.push(Attachment {
                                mime_type: mime_for(&filename).into(),
                                size: data.len() as u64,
                                filename,
                                data,
                                ..Default::default()
                            });
                        }
                        Err(e) => effects.push(Effect::error(format!("{}: {e}", p.display()))),
                    }
                }
                effects
            }
            "save-eml" => match self.selected_summary() {
                Some(m) => match self.store.raw_message(&m.account_id, &m.id) {
                    Ok(raw) => write(&with_ext(&path, "eml"), &raw),
                    Err(e) => vec![Effect::error(e.to_string())],
                },
                None => Vec::new(),
            },
            "export-mbox" => match &self.place {
                Place::Mailbox { account, path: mbox } => match self.store.export_mbox(account, mbox) {
                    Ok(data) => write(&with_ext(&path, "mbox"), &data),
                    Err(e) => vec![Effect::error(e.to_string())],
                },
                _ => Vec::new(),
            },
            other => {
                if let Some(i) = other.strip_prefix("att-save:").and_then(|i| i.parse().ok()) {
                    if let Some(a) = self.attachment(i) {
                        return write(&path, &a.data);
                    }
                }
                Vec::new()
            }
        }
    }

    fn open_attachment(&self, i: usize) -> Vec<Effect> {
        let Some(a) = self.attachment(i) else { return Vec::new() };
        let dir = std::env::temp_dir().join("EML42").join(self.selected.clone().unwrap_or_default().replace(['/', '\\', ':'], "_"));
        let name = Path::new(&a.filename).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "attachment".into());
        let path = dir.join(name);
        match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, &a.data)) {
            Ok(()) => vec![Effect::OpenPath(path)],
            Err(e) => vec![Effect::error(e.to_string())],
        }
    }

    fn click(&mut self, id: &str) -> Vec<Effect> {
        match id {
            "compose" => {
                if !self.store.accounts().is_empty() {
                    self.compose = Some(self.new_compose(""));
                }
            }
            "compose:cancel" => self.compose = None,
            "account:cancel" => self.account_form = None,
            "send" => return self.send(),
            "save-draft" => return self.save_draft(),
            "attach" => {
                return vec![Effect::PickOpen { request: "attach".into(), title: t("Attach Files"), filters: vec![], multiple: true }]
            }
            "add-account" => self.account_form = Some(self.form_for(None)),
            "a:save" => return self.save_account(),
            "a:remove" => {
                if let Some(id) = self.account_form.as_ref().and_then(|f| f.id.clone()) {
                    let email = self.store.account(&id).map(|a| a.email).unwrap_or_default();
                    return vec![Effect::Confirm {
                        request: format!("remove-account:{id}"),
                        title: tf("Remove {email}?", &[("email", email)]),
                        text: t("Messages downloaded to this computer are deleted. Mail on the server stays."),
                        ok: t("Remove"),
                        cancel: t("Cancel"),
                        danger: true,
                    }];
                }
            }
            "get-mail" => {
                for a in self.store.accounts() {
                    self.start_sync(&a.id);
                }
            }
            "reply" => return self.reply(ReplyKind::Reply),
            "reply-all" => return self.reply(ReplyKind::ReplyAll),
            "forward" => return self.reply(ReplyKind::Forward),
            "edit-draft" => {
                if let Some(m) = self.selected_summary() {
                    if let Ok(d) = self.store.load_draft(&m.account_id, &m.id) {
                        self.compose = Some(Compose {
                            account: self.account_index(&m.account_id),
                            to: format_address_list(&d.to),
                            cc: format_address_list(&d.cc),
                            bcc: format_address_list(&d.bcc),
                            subject: d.subject,
                            body: d.text_body,
                            attachments: d.attachments,
                            in_reply_to: d.in_reply_to,
                            references: d.references,
                            draft_id: Some(m.id),
                            error: String::new(),
                        });
                    }
                }
            }
            "mark-read" | "mark-unread" => {
                if let Some(m) = self.selected_summary() {
                    let _ = self.apply(Op::Seen(m.account_id, m.id, id == "mark-read"));
                }
            }
            "flag" => {
                if let Some(m) = self.selected_summary() {
                    let _ = self.apply(Op::Flagged(m.account_id, m.id, !m.flags.flagged));
                }
            }
            "archive" => return self.move_selected(MailboxRole::Archive),
            "junk" => return self.move_selected(MailboxRole::Junk),
            "delete" => {
                if let Some(m) = self.selected_summary() {
                    self.select_next(&m.id);
                    if let Err(e) = self.apply(Op::Delete(m.account_id, m.id)) {
                        return vec![Effect::error(e)];
                    }
                }
            }
            "add-sender" => {
                if let Some((_, m)) = self.selected_message() {
                    if let Some(a) = m.from.first() {
                        self.contacts.new_contact(a.display_name(), &a.email);
                    }
                }
            }
            "open-eml" => {
                return vec![Effect::PickOpen {
                    request: "open-eml".into(),
                    title: t("Open .eml…"),
                    filters: vec![FileFilter::new(t("Email message"), &["eml"])],
                    multiple: true,
                }]
            }
            "import-mbox" => {
                return vec![Effect::PickOpen {
                    request: "import-mbox".into(),
                    title: t("Import Mailbox"),
                    filters: vec![FileFilter::new("mbox", &["mbox", "mbx"])],
                    multiple: true,
                }]
            }
            "save-eml" => {
                if let Some(m) = self.selected_summary() {
                    let name = if m.subject.trim().is_empty() { "message".to_string() } else { sanitize(&m.subject) };
                    return vec![Effect::PickSave {
                        request: "save-eml".into(),
                        title: t("Save as .eml…"),
                        name: format!("{name}.eml"),
                        filters: vec![FileFilter::new(t("Email message"), &["eml"])],
                    }];
                }
            }
            "export-mbox" => {
                if let Some(b) = self.current_box() {
                    return vec![Effect::PickSave {
                        request: "export-mbox".into(),
                        title: t("Export Mailbox as .mbox…"),
                        name: format!("{}.mbox", sanitize(&Self::role_name(&b))),
                        filters: vec![FileFilter::new("mbox", &["mbox"])],
                    }];
                }
            }
            "quit" => return vec![Effect::Quit],
            "place:important" => {
                self.place = Place::Important;
                self.selected = None;
            }
            "place:contacts" => {
                self.place = Place::Contacts;
                self.selected = None;
            }
            _ => {
                if let Some(acc) = id.strip_prefix("edit-account:") {
                    self.account_form = Some(self.form_for(Some(acc)));
                } else if let Some(i) = id.strip_prefix("att-open:").and_then(|i| i.parse().ok()) {
                    return self.open_attachment(i);
                } else if let Some(i) = id.strip_prefix("att-save:").and_then(|i| i.parse::<usize>().ok()) {
                    if let Some(a) = self.attachment(i) {
                        return vec![Effect::PickSave { request: id.into(), title: t("Save Attachment…"), name: a.filename, filters: vec![] }];
                    }
                } else if let Some(i) = id.strip_prefix("unattach:").and_then(|i| i.parse::<usize>().ok()) {
                    if let Some(c) = self.compose.as_mut() {
                        if i < c.attachments.len() {
                            c.attachments.remove(i);
                        }
                    }
                } else if let Some(i) = id.strip_prefix("sugg:").and_then(|i| i.parse::<usize>().ok()) {
                    if let Some(c) = self.compose.as_mut() {
                        let last = c.to.rsplit(',').next().unwrap_or("").trim().to_string();
                        if let Some(s) = self.contacts.email_suggestions(&last, 5).get(i) {
                            let head = c.to.rsplit_once(',').map(|(h, _)| format!("{h}, ")).unwrap_or_default();
                            c.to = format!("{head}{s}, ");
                        }
                    }
                }
            }
        }
        Vec::new()
    }

    fn text(&mut self, id: &str, value: String) {
        if id == "search" {
            self.query = value;
            return;
        }
        if let Some(c) = self.compose.as_mut() {
            match id {
                "c:to" => c.to = value,
                "c:cc" => c.cc = value,
                "c:bcc" => c.bcc = value,
                "c:subject" => c.subject = value,
                "c:body" => c.body = value,
                _ => {}
            }
            return;
        }
        if let Some(f) = self.account_form.as_mut() {
            match id {
                "a:name" => f.name = value,
                "a:email" => {
                    f.email = value;
                    Self::email_changed(f);
                }
                "a:password" => f.password = value,
                "a:imap-host" => f.imap_host = value,
                "a:imap-port" => f.imap_port = value,
                "a:smtp-host" => f.smtp_host = value,
                "a:smtp-port" => f.smtp_port = value,
                "a:username" => f.username = value,
                "a:signature" => f.signature = value,
                _ => {}
            }
        }
    }

    /// Effects of the contacts pane, with "write to" turned into a new message here.
    fn contacts_effects(&mut self, effects: Vec<Effect>) -> Vec<Effect> {
        effects
            .into_iter()
            .filter_map(|e| match e {
                Effect::OpenUrl(url) if url.starts_with("mailto:") && !self.store.accounts().is_empty() => {
                    self.compose = Some(self.new_compose(&url["mailto:".len()..]));
                    None
                }
                other => Some(other),
            })
            .collect()
    }
}

fn with_ext(path: &Path, ext: &str) -> PathBuf {
    let mut p = path.to_path_buf();
    if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
        let mut n = p.file_name().map(|n| n.to_os_string()).unwrap_or_default();
        n.push(format!(".{ext}"));
        p.set_file_name(n);
    }
    p
}

fn sanitize(s: &str) -> String {
    let out: String = s.chars().map(|c| if r#"/\:*?"<>|"#.contains(c) || c.is_control() { '_' } else { c }).collect();
    out.trim().chars().take(80).collect()
}

fn mime_for(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "txt" => "text/plain",
        "html" | "htm" => "text/html",
        "zip" => "application/zip",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "ics" => "text/calendar",
        "vcf" => "text/vcard",
        _ => "application/octet-stream",
    }
}

pub fn human_size(bytes: u64) -> String {
    match bytes {
        b if b < 1024 => format!("{b} B"),
        b if b < 1024 * 1024 => format!("{:.0} KB", b as f64 / 1024.0),
        b => format!("{:.1} MB", b as f64 / 1024.0 / 1024.0),
    }
}

fn local(unix: i64) -> Option<chrono::DateTime<chrono::Local>> {
    use chrono::TimeZone;
    chrono::Local.timestamp_opt(unix, 0).single()
}

/// Today: "14:05"; otherwise the date.
fn list_date(unix: i64, now: &chrono::DateTime<chrono::Local>) -> String {
    match local(unix) {
        Some(d) if d.date_naive() == now.date_naive() => d.format("%H:%M").to_string(),
        Some(d) => d.format("%Y-%m-%d").to_string(),
        None => String::new(),
    }
}

fn long_date(unix: i64) -> String {
    local(unix).map(|d| d.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}

/// Plain text → paragraphs: quoted lines (`>`) as quotes, links as link spans.
pub fn body_paragraphs(text: &str) -> Vec<Paragraph> {
    text.split('\n')
        .map(|line| {
            let line = line.trim_end_matches('\r');
            let (kind, body) = match line.strip_prefix('>') {
                Some(rest) => (ParagraphKind::Quote, rest.trim_start_matches(['>', ' '])),
                None => (ParagraphKind::Paragraph, line),
            };
            let mut spans = Vec::new();
            for (i, word) in body.split(' ').enumerate() {
                let sep = if i == 0 { "" } else { " " };
                if word.starts_with("https://") || word.starts_with("http://") {
                    if !sep.is_empty() {
                        spans.push(Span::plain(sep));
                    }
                    let url = word.trim_end_matches(['.', ',', ')', '>']);
                    spans.push(Span { text: url.into(), link: Some(url.into()), ..Default::default() });
                    if url.len() < word.len() {
                        spans.push(Span::plain(&word[url.len()..]));
                    }
                } else {
                    match spans.last_mut() {
                        Some(Span { link: None, text, .. }) => {
                            text.push_str(sep);
                            text.push_str(word);
                        }
                        _ => spans.push(Span::plain(format!("{sep}{word}"))),
                    }
                }
            }
            Paragraph { kind, indent: 0, spans }
        })
        .collect()
}

fn split_id(id: &str) -> Option<(&str, &str)> {
    id.split_once('\n')
}

impl PaneApp for EmlApp {
    fn app_id(&self) -> &'static str {
        "EML42"
    }

    fn screen(&mut self) -> Screen {
        let (title, list, detail, search) = if self.place == Place::Contacts {
            (
                t("Contacts"),
                Column::new(300, vec![self.contacts.list_block("contacts")]),
                Column::new(0, self.contacts.detail_blocks()),
                self.contacts.search_input(),
            )
        } else {
            let title = match &self.place {
                Place::Important => t("Important"),
                _ => self.current_box().map(|b| Self::role_name(&b)).unwrap_or_else(|| t("Inbox")),
            };
            let rows = self.message_rows();
            let empty = if self.query.trim().is_empty() { t("No messages") } else { t("Nothing found") };
            (
                title,
                Column::new(340, vec![Block::List { id: "messages".into(), rows, empty }]),
                Column::new(0, self.reading_pane()),
                TextInput::new("search", &self.query, t("Search mail")),
            )
        };
        let dialog = if let Some(c) = &self.compose {
            Some(self.compose_dialog(c))
        } else if let Some(f) = &self.account_form {
            Some(self.account_dialog(f))
        } else {
            self.contacts.dialog()
        };
        let busy = (!self.syncing.is_empty()).then(|| t("Checking for mail…"));
        let unread = self.current_box().map(|b| b.unread).unwrap_or(0);
        Screen {
            title: format!("{title} — EML42"),
            top: TopBar {
                title,
                subtitle: if unread > 0 { tc("%d unread|%d unread", unread as usize) } else { String::new() },
                nav: Vec::new(),
                search: Some(search),
                segmented: None,
                actions: vec![
                    Button::icon("get-mail", t("Get New Mail"), "refresh").enabled(!self.store.accounts().is_empty() && self.syncing.is_empty()),
                    Button::icon("compose", t("New Message"), "pen").enabled(!self.store.accounts().is_empty()),
                ],
            },
            menus: self.menus(),
            strip: Vec::new(),
            sidebar: self.sidebar(),
            list,
            detail,
            dialog,
            status: if self.store.accounts().is_empty() { t("Offline · connect a mailbox") } else { self.status.clone() },
            busy,
        }
    }

    fn event(&mut self, event: Event) -> Vec<Effect> {
        // Contacts ids, rows and file answers go to the shared pane; its search shares the top bar field.
        if self.contacts.handles(&event) {
            let effects = self.contacts.event(event);
            return self.contacts_effects(effects);
        }
        match event {
            Event::Click(id) => self.click(&id),
            Event::Select { list, id } | Event::Activate { list, id } => {
                if list == "places" {
                    return self.click(&id);
                }
                if let Some((a, p)) = id.strip_prefix("box:").and_then(split_id) {
                    self.place = Place::Mailbox { account: a.into(), path: p.into() };
                    self.selected = None;
                } else if let Some((_, m)) = id.strip_prefix("msg:").and_then(split_id) {
                    let m = m.to_string();
                    self.select_message(&m);
                    let draft = self.selected_summary().is_some_and(|s| s.flags.draft);
                    if draft && list == "messages" {
                        return self.click("edit-draft");
                    }
                }
                Vec::new()
            }
            Event::Text { id, value } => {
                self.text(&id, value);
                Vec::new()
            }
            Event::Submit(id) => {
                if id == "search" {
                    if let Some(m) = self.messages().first() {
                        let m = m.id.clone();
                        self.select_message(&m);
                    }
                }
                Vec::new()
            }
            Event::Segment { id, index } => {
                if let Some(c) = self.compose.as_mut() {
                    if id == "c:from" {
                        c.account = index;
                    }
                } else if let Some(f) = self.account_form.as_mut() {
                    match id.as_str() {
                        "a:imap-tls" => f.imap_tls = index,
                        "a:smtp-tls" => f.smtp_tls = index,
                        _ => {}
                    }
                }
                Vec::new()
            }
            Event::Link(url) => vec![Effect::OpenUrl(url)],
            Event::Picked { request, paths } => self.picked(&request, paths),
            Event::Confirmed { request, ok } => {
                if let (true, Some(id)) = (ok, request.strip_prefix("remove-account:")) {
                    self.account_form = None;
                    if let Err(e) = self.store.remove_account(id) {
                        return vec![Effect::error(e.to_string())];
                    }
                    let first = self.store.accounts().first().map(|a| a.id.clone());
                    self.place = match first {
                        Some(a) => Place::Mailbox { account: a, path: "INBOX".into() },
                        None => Place::Important,
                    };
                    self.selected = None;
                    self.fix_place();
                }
                Vec::new()
            }
            Event::Key(k) => match k.as_str() {
                "Escape" => {
                    if self.compose.is_none() && self.account_form.is_none() {
                        self.selected = None;
                    }
                    Vec::new()
                }
                "Delete" => self.click("delete"),
                "Down" | "Up" => {
                    let list = self.messages();
                    let i = self.selected.as_deref().and_then(|s| list.iter().position(|m| m.id == s));
                    let next = match (k.as_str(), i) {
                        ("Down", Some(i)) => list.get(i + 1),
                        ("Up", Some(i)) => i.checked_sub(1).and_then(|j| list.get(j)),
                        _ => list.first(),
                    };
                    if let Some(m) = next.map(|m| m.id.clone()) {
                        self.select_message(&m);
                    }
                    Vec::new()
                }
                _ => Vec::new(),
            },
            Event::Dropped(paths) => {
                if self.compose.is_some() {
                    return self.picked("attach", paths);
                }
                self.import_files(&paths)
            }
            _ => Vec::new(),
        }
    }

    fn poll(&mut self) -> (bool, Vec<Effect>) {
        let mut effects = Vec::new();
        let mut changed = false;
        while let Ok(done) = self.rx.try_recv() {
            changed = true;
            effects.extend(match done {
                Done::Sync { account, result } => self.finish_sync(account, result),
                Done::Test { form, result } => self.finish_test(*form, result),
            });
        }
        // Check for mail every five minutes.
        if self.syncing.is_empty()
            && !self.store.accounts().is_empty()
            && self.last_sync.is_none_or(|t| t.elapsed() >= Duration::from_secs(300))
            && self.net.timeout_secs > 0
            && !cfg!(test)
        {
            for a in self.store.accounts() {
                self.start_sync(&a.id);
            }
            changed = true;
        }
        (changed, effects)
    }

    fn poll_interval_ms(&self) -> u32 {
        if self.syncing.is_empty() && self.account_form.as_ref().is_none_or(|f| !f.testing) {
            1000
        } else {
            150
        }
    }

    fn open_args(&mut self, args: &[String]) -> Vec<Effect> {
        let mut effects = Vec::new();
        let mut files = Vec::new();
        for a in args.iter().filter(|a| !a.starts_with("--")) {
            if let Some(to) = a.strip_prefix("mailto:") {
                if !self.store.accounts().is_empty() {
                    self.compose = Some(self.new_compose(to.split('?').next().unwrap_or("")));
                }
            } else {
                files.push(PathBuf::from(a));
            }
        }
        if !files.is_empty() {
            effects.extend(self.import_files(&files));
        }
        effects
    }

    fn close_request(&mut self) -> Option<Effect> {
        let c = self.compose.as_ref()?;
        if c.to.trim().is_empty() && c.subject.trim().is_empty() && c.body.trim().is_empty() {
            return None;
        }
        Some(Effect::Confirm {
            request: "close".into(),
            title: t("Close without sending?"),
            text: t("The message you are writing will be lost. Save it as a draft to keep it."),
            ok: t("Close"),
            cancel: t("Continue Editing"),
            danger: true,
        })
    }
}

#[cfg(test)]
mod tests;
#[cfg(all(test, not(windows)))]
mod ui_tests;

