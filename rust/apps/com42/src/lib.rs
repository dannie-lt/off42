//! COM42, the OFF42 calls and chats on Windows and Linux: a `pane42::PaneApp` over `com42-core`.
//!
//! Chats with people and rooms on the com.off42.cc relay (text, files, reactions, replies, deletion, receipts),
//! calls by link and to people with a Dannie ID (the call itself runs on the relay's call page in the default
//! browser), incoming call rings, the calls history, the shared OFF42 contacts, Dannie ID sign-in in the browser
//! (OIDC PKCE on login.dannie.cc, "Account & contacts" and account deletion there), blocking and reporting people,
//! and the terms-of-use acceptance asked before the first message, file or call.
//!
//! The relay is used from worker threads; the store is shared behind a mutex that is held only while reading or
//! merging, never during a request. Data: `<local data>/COM42` (or `$OFF42_DATA_DIR/COM42`), contacts in `Contacts`.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use com42_core::account::{
    self as dannie, Account as DannieAccount, CallbackPage, OidcEndpoints, SignInSession, TokenClient, Tokens,
};
use com42_core::interchange::{export_html, export_json, export_text, import_json, ExportOptions};
use com42_core::links::{self, CallPageOptions};
use com42_core::moderation::{
    self, report_mailto, BlockList, PersonRef, ReportDraft, ReportReason, REPORT_EMAIL,
};
use com42_core::relay::api::{RoomHostAction, RoomMembers};
use com42_core::relay::RelayClient;
use com42_core::terms::{self, TermsState, TERMS_VERSION};
use com42_core::{
    now_ms, CallEvent, CallEventType, CallLogKind, CallResponse, ChatMessage, ComError, ComStore, DeliveryStatus,
    MessageDraft, Room, RoomKind,
};
use contacts42_ui::ContactsPane;
use pane42::{
    Avatar, Block, Bubble, Button, ButtonStyle, Card, Column, Dialog, Effect, Event, Field, FileFilter, Menu,
    MenuItem, PaneApp, Row, Screen, Segmented, TextInput, TextStyle, TopBar,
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

fn lang() -> String {
    suite42_app::localization::current().code.to_string()
}

fn data_base() -> Option<PathBuf> {
    std::env::var_os("OFF42_DATA_DIR").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(suite42_app::storage::local_data)
}

/// The places of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Chats,
    Calls,
    Contacts,
    Settings,
}

/// What waits for the terms of use to be accepted.
#[derive(Clone, Debug, PartialEq)]
enum Gated {
    Send,
    File(Vec<PathBuf>),
    NewMeeting,
    Join(String),
    CallRoom { audio: bool },
    CallContact { audio: bool },
    React { message: String, emoji: String },
}

#[derive(Clone, Debug, PartialEq)]
enum Modal {
    Terms { changed: bool, then: Gated },
    Join { link: String, error: String },
    Message(String),
    Report { person: PersonRef, message: Option<String>, reason: usize, details: String, also_block: bool },
    Block(PersonRef),
    Rename(String),
    Incoming(CallEvent),
    Room,
}

/// The participants of the room shown in Details (fetched from the relay when it opens).
#[derive(Clone, Debug, PartialEq)]
enum MembersView {
    Loading,
    Loaded(RoomMembers),
    Failed(String),
}

enum Done {
    Synced { room: Option<String>, error: Option<String>, new_from_others: usize },
    Events(Vec<CallEvent>),
    Sent { id: String, error: Option<String> },
    Created { error: Option<String> },
    /// The call page URL with its fragment credentials, ready to open (`error`: they could not be fetched).
    CallPage { url: String, error: Option<String> },
    Members { slug: String, result: Result<RoomMembers, String> },
    HostAction { slug: String, text: Result<String, String> },
    SignedIn(Result<Tokens, String>),
    Refreshed(Result<Tokens, String>),
    Presence(Vec<com42_core::Presence>),
}

/// Network settings (tests point them at local fakes).
#[derive(Clone, Debug)]
pub struct NetConfig {
    pub endpoints: OidcEndpoints,
    /// Background polling (rooms every 3 s, calls every 2.5 s); tests drive `poll_now` instead.
    pub auto_poll: bool,
}

impl Default for NetConfig {
    fn default() -> Self {
        NetConfig { endpoints: OidcEndpoints::production(), auto_poll: true }
    }
}

/// The COM42 window model.
pub struct ComApp {
    store: Arc<Mutex<ComStore>>,
    account: DannieAccount,
    /// One relay client for the window: its clones share the host keys and room tokens.
    relay_client: RelayClient,
    /// The relay directory entry was refreshed for the signed-in account (`sync-dnn`, once per run).
    identity_synced: bool,
    members: Option<(String, MembersView)>,
    terms: TermsState,
    blocked: BlockList,
    contacts: ContactsPane,
    dir: PathBuf,
    net: NetConfig,
    place: Place,
    room: Option<String>,
    draft: String,
    reply_to: Option<String>,
    query: String,
    modal: Option<Modal>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    in_flight: usize,
    syncing: bool,
    last_poll: Option<Instant>,
    last_presence: Option<Instant>,
    online: Vec<String>,
    sign_in: Option<Arc<AtomicBool>>,
    /// A token refresh in flight, and when the last one started (failed refreshes retry after 30 s).
    refreshing: bool,
    last_refresh: Option<Instant>,
    name_field: String,
    status: String,
    rung: Vec<String>,
}

impl ComApp {
    /// Opens `<local data>/COM42` and the shared contacts.
    pub fn open_default() -> Result<ComApp, String> {
        let base = data_base().ok_or("No data folder")?;
        Self::open(&base.join("COM42"), &base.join("Contacts"), NetConfig::default())
    }

    pub fn open(dir: &Path, contacts_dir: &Path, net: NetConfig) -> Result<ComApp, String> {
        suite42_app::localization::prefer_app_catalogs(&["com42", "contacts"]);
        let mut store = ComStore::open(dir).map_err(|e| e.to_string())?;
        let account = DannieAccount::open_with_file_tokens(dir).map_err(|e| e.to_string())?;
        // The signed-in profile is the identity on the relay (as on Mac and iOS).
        let p = account.profile().clone();
        if account.is_signed_in() && (store.config.my_user_id != p.user_id || store.config.display_name != p.display_name) {
            store.apply_profile(&p.user_id, &p.display_name).map_err(|e| e.to_string())?;
        }
        if store.config.display_name.trim().is_empty() {
            store.config.display_name = t("Guest");
        }
        let blocked = BlockList::open(dir, &p.user_id).map_err(|e| e.to_string())?;
        let terms = TermsState::open(dir).unwrap_or_default();
        let contacts = ContactsPane::open(contacts_dir)?;
        let (tx, rx) = channel();
        let name_field = store.config.display_name.clone();
        let relay_client = RelayClient::new(&store.config.base_url());
        Ok(ComApp {
            relay_client,
            identity_synced: false,
            members: None,
            store: Arc::new(Mutex::new(store)),
            account,
            terms,
            blocked,
            contacts,
            dir: dir.to_path_buf(),
            net,
            place: Place::Chats,
            room: None,
            draft: String::new(),
            reply_to: None,
            query: String::new(),
            modal: None,
            tx,
            rx,
            in_flight: 0,
            syncing: false,
            last_poll: None,
            last_presence: None,
            online: Vec::new(),
            sign_in: None,
            refreshing: false,
            last_refresh: None,
            name_field,
            status: String::new(),
            rung: Vec::new(),
        })
    }

    fn st(&self) -> MutexGuard<'_, ComStore> {
        self.store.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn with_store<R>(&self, f: impl FnOnce(&mut ComStore) -> R) -> R {
        f(&mut self.st())
    }

    pub fn place(&self) -> Place {
        self.place
    }

    pub fn current_room(&self) -> Option<Room> {
        let id = self.room.as_deref()?;
        self.st().room(id).cloned()
    }

    pub fn blocked(&self) -> &BlockList {
        &self.blocked
    }

    pub fn terms(&self) -> &TermsState {
        &self.terms
    }

    pub fn busy(&self) -> bool {
        self.in_flight > 0 || self.syncing || self.refreshing
    }

    /// The relay as this device: the signed-in account's access token, else room tokens (guest or, with a room's
    /// host key, its organiser). Clones share host keys and room tokens.
    fn relay(&self) -> RelayClient {
        let (base, name) = {
            let st = self.st();
            (st.config.base_url(), st.config.display_name.clone())
        };
        let mut r = if self.relay_client.base_url() == base { self.relay_client.clone() } else { RelayClient::new(&base) };
        r.set_access_token(self.account.access_token());
        r.set_display_name(&name);
        r
    }

    /// This device's member id in a room (the account `sub`, or the guest id of its room token).
    fn my_member_id(&self, slug: &str) -> String {
        let uid = self.st().config.my_user_id.clone();
        self.relay().my_member_id(slug, &uid)
    }

    fn my_ids(&self) -> (String, String) {
        let st = self.st();
        (st.config.my_user_id.clone(), st.config.display_name.clone())
    }

    /// Dannie IDs this device knows as accounts: direct chats' peers and contacts with an account.
    fn known_accounts(&self) -> Vec<String> {
        let mut out: Vec<String> = self.st().rooms().iter().filter_map(|r| r.peer_user_id.clone()).collect();
        out.extend(self.contacts.book().contacts().iter().map(|c| c.registered_user_id.clone()).filter(|s| !s.is_empty()));
        out
    }

    fn sender_of(&self, m: &ChatMessage, room: &Room) -> Option<PersonRef> {
        let (uid, name) = self.my_ids();
        moderation::message_sender(m, room, &uid, &name, &self.known_accounts())
    }

    /// The other person of a direct chat.
    fn peer_of(room: &Room) -> Option<PersonRef> {
        let peer = room.peer_user_id.as_deref().filter(|p| !p.is_empty())?;
        Some(PersonRef::account(peer, &room.title))
    }

    // MARK: the terms gate

    /// Runs `action` now when the terms are accepted, otherwise asks first.
    fn gate(&mut self, action: Gated) -> Vec<Effect> {
        // Notes to self in Saved Messages reach no one (as on the Mac and iOS).
        let saved = self.current_room().is_some_and(|r| r.kind == RoomKind::Saved);
        let to_room = matches!(action, Gated::Send | Gated::File(_) | Gated::React { .. });
        if self.terms.needs_acceptance() && !(saved && to_room) {
            self.modal = Some(Modal::Terms { changed: self.terms.accepted_older_version(), then: action });
            return Vec::new();
        }
        self.run_gated(action)
    }

    fn run_gated(&mut self, action: Gated) -> Vec<Effect> {
        match action {
            Gated::Send => self.send_text(),
            Gated::File(paths) => self.send_files(paths),
            Gated::NewMeeting => self.new_meeting(),
            Gated::Join(link) => self.join(&link),
            Gated::CallRoom { audio } => self.call_room(audio),
            Gated::CallContact { audio } => self.call_contact(audio),
            Gated::React { message, emoji } => self.react(message, &emoji),
        }
    }

    fn terms_dialog(changed: bool) -> Dialog {
        let points = [
            t("COM42 is for people aged 13 and over."),
            t("Don’t send illegal content, harassment, hate, sexual content involving minors, spam, scams, malware or content you have no right to share, and don’t pretend to be someone else."),
            t("You are responsible for what you send and share in chats and calls."),
            tf("Report people and messages with Report… or by email to {email}. Reports are reviewed, usually within 24 hours on working days, and people who break the rules can lose access.", &[("email", REPORT_EMAIL.to_string())]),
            t("You can block anyone on this device. Hosts can remove people from their calls."),
        ];
        let mut blocks = vec![Block::text(if changed {
            t("The COM42 terms of use have changed. Please review them and agree to continue.")
        } else {
            t("Before you send messages or files or make calls, please agree to the COM42 terms of use.")
        })];
        blocks.extend(points.into_iter().map(|p| Block::Text { text: format!("• {p}"), style: TextStyle::Body }));
        blocks.push(Block::buttons(vec![Button::new("terms:read", t("Read the Terms of Use")).with_icon("link").style(ButtonStyle::Plain)]));
        Dialog {
            id: "terms".into(),
            title: t("COM42 Terms of Use"),
            blocks,
            buttons: vec![Button::new("terms:cancel", t("Cancel")), Button::primary("terms:agree", t("I Agree"), "")],
            width: 520,
        }
    }

    // MARK: chats

    fn rooms_sorted(&self) -> Vec<Room> {
        let st = self.st();
        let q = self.query.trim().to_lowercase();
        st.rooms()
            .iter()
            .filter(|r| q.is_empty() || r.title.to_lowercase().contains(&q) || r.slug.contains(&q))
            .cloned()
            .collect()
    }

    fn room_rows(&self) -> Vec<Row> {
        let rooms = self.rooms_sorted();
        let st = self.st();
        rooms
            .into_iter()
            .map(|r| {
                let msgs = st.messages_for(&r.id);
                let preview = moderation::preview_message(&msgs, &r, &self.blocked);
                let mut row = Row::new(format!("room:{}", r.id), r.title.clone());
                let peer_online = r.peer_user_id.as_ref().is_some_and(|p| self.online.contains(p));
                row.avatar = Some(Avatar { initials: pane42::initials(&r.title), color: pane42::avatar_color(&r.title), online: peer_online });
                row.subtitle = match preview {
                    Some(m) if m.is_system => com42_core::calllog::display_system_text(&m.body, &lang()),
                    Some(m) => {
                        let text = if m.deleted { t("Message deleted") } else { m.preview() };
                        if moderation::is_mine(m, &st.config.my_user_id, &st.config.display_name) {
                            tf("You: {text}", &[("text", text)])
                        } else {
                            text
                        }
                    }
                    None => match r.kind {
                        RoomKind::Meeting => t("Meeting"),
                        RoomKind::Saved => t("Saved Messages"),
                        _ => String::new(),
                    },
                };
                row.trailing = preview.map(|m| m.timestamp_iso.clone()).unwrap_or_default();
                row.detail = if r.unread_count > 0 { r.unread_count.to_string() } else { String::new() };
                row.bold = r.unread_count > 0;
                row.selected = self.room.as_deref() == Some(r.id.as_str());
                if Self::peer_of(&r).is_some_and(|p| self.blocked.is_blocked_ref(&p)) {
                    row.marks.push("blocked".into());
                    row.subtitle = t("Blocked");
                }
                row
            })
            .collect()
    }

    fn bubbles(&self, room: &Room) -> Vec<Bubble> {
        let st = self.st();
        let all = st.messages_for(&room.id);
        let (uid, name) = (st.config.my_user_id.clone(), st.config.display_name.clone());
        moderation::visible_messages_in(&all, room, &self.blocked)
            .into_iter()
            .map(|m| {
                if m.is_system {
                    return Bubble { id: String::new(), text: com42_core::calllog::display_system_text(&m.body, &lang()), system: true, ..Default::default() };
                }
                let mine = moderation::is_mine(&m, &uid, &name);
                let attachment = m.attachment_name.clone().map(|file| Card {
                    id: format!("file:{}", m.id),
                    icon: "file".into(),
                    title: file,
                    subtitle: m.file_size.map(|s| human_size(s.max(0) as u64)).unwrap_or_default(),
                    actions: if m.local_file_path.is_some() {
                        vec![Button::new(&format!("file-open:{}", m.id), t("Open")), Button::new(&format!("file-save:{}", m.id), t("Save…"))]
                    } else if mine {
                        Vec::new()
                    } else {
                        vec![]
                    },
                });
                Bubble {
                    id: format!("msg:{}", m.id),
                    mine,
                    author: if mine || room.kind == RoomKind::Direct { String::new() } else { m.sender.clone() },
                    text: if m.deleted { t("Message deleted") } else { m.body.clone() },
                    time: m.timestamp_iso.clone(),
                    status: if mine {
                        match m.delivery_status {
                            Some(DeliveryStatus::Pending) => t("Sending…"),
                            Some(DeliveryStatus::Sent) => t("Sent"),
                            Some(DeliveryStatus::Delivered) => t("Delivered"),
                            Some(DeliveryStatus::Read) => t("Read"),
                            None => String::new(),
                        }
                    } else {
                        String::new()
                    },
                    reply_preview: m.reply_preview.clone().unwrap_or_default(),
                    reactions: m.reactions.iter().map(|r| format!("{} {}", r.emoji, r.actors.len())).collect(),
                    attachment: if m.deleted { None } else { attachment },
                    system: false,
                }
            })
            .collect()
    }

    fn chat_blocks(&self, room: &Room) -> Vec<Block> {
        let peer = Self::peer_of(room);
        let peer_blocked = peer.as_ref().is_some_and(|p| self.blocked.is_blocked_ref(p));
        let mut actions = vec![
            Button::icon("call-video", t("Video Call"), "camera").enabled(!peer_blocked),
            Button::icon("call-audio", t("Voice Call"), "phone").enabled(!peer_blocked),
            Button::icon("copy-invite", t("Copy Invite Link"), "link"),
            Button::icon("room-info", t("Details"), "info"),
        ];
        if let Some(p) = &peer {
            if self.blocked.is_blocked_ref(p) {
                actions.push(Button::new("unblock-peer", t("Unblock")));
            } else {
                actions.push(Button::icon("block-peer", t("Block…"), "stop"));
                actions.push(Button::icon("report-peer", t("Report…"), "warn"));
            }
        }
        let presence = match &room.peer_user_id {
            Some(p) if !peer_blocked && self.online.contains(p) => t("Online"),
            Some(_) => String::new(),
            None => tc("%d participant|%d participants", room.participants.len().max(1)),
        };
        let mut blocks = vec![Block::Person {
            avatar: Avatar { initials: pane42::initials(&room.title), color: pane42::avatar_color(&room.title), online: presence == t("Online") },
            title: room.title.clone(),
            subtitle: presence,
            actions,
        }];
        if peer_blocked {
            blocks.push(Block::Text { text: tf("You blocked {name}. Unblock them in Settings to write or call.", &[("name", room.title.clone())]), style: TextStyle::Secondary });
        }
        blocks.push(Block::Chat { id: "chat".into(), bubbles: self.bubbles(room) });
        if let Some(r) = self.reply_to.as_deref().and_then(|id| self.st().message(id).cloned()) {
            blocks.push(Block::Chips {
                chips: vec![Button::new("reply-cancel", tf("Reply to {name}: {text} ✕", &[("name", r.sender.clone()), ("text", r.preview().chars().take(40).collect())])).with_icon("undo")],
            });
        }
        if !peer_blocked {
            blocks.push(Block::Input {
                input: TextInput::new("draft", &self.draft, t("Message")),
                buttons: vec![Button::icon("attach", t("Send File…"), "attach"), Button::primary("send", t("Send"), "arrow")],
            });
        }
        blocks
    }

    fn message_dialog(&self, id: &str) -> Option<Dialog> {
        let m = self.st().message(id).cloned()?;
        let room = self.st().room(&m.room_id).cloned()?;
        let (uid, name) = self.my_ids();
        let mine = moderation::is_mine(&m, &uid, &name);
        let mut buttons = vec![
            Button::new("msg:reply", t("Reply")).with_icon("undo"),
            Button::new("msg:copy", t("Copy")).with_icon("copy"),
        ];
        for e in ["👍", "❤️", "😂", "😮", "🙏"] {
            buttons.push(Button::new(&format!("react:{e}"), e));
        }
        let mut more = Vec::new();
        if mine {
            more.push(Button::new("msg:delete", t("Delete")).style(ButtonStyle::Danger));
        } else if let Some(p) = self.sender_of(&m, &room) {
            more.push(Button::new("msg:report", t("Report…")).with_icon("warn"));
            if self.blocked.is_blocked_ref(&p) {
                more.push(Button::new("msg:unblock", t("Unblock")));
            } else {
                more.push(Button::new("msg:block", tf("Block {name}…", &[("name", p.name.clone())])).style(ButtonStyle::Danger));
            }
        }
        Some(Dialog {
            id: "message".into(),
            title: if mine { t("Your message") } else { m.sender.clone() },
            blocks: vec![
                Block::Text { text: if m.body.is_empty() { m.attachment_name.clone().unwrap_or_default() } else { m.body.clone() }, style: TextStyle::Body },
                Block::secondary(m.timestamp_iso.clone()),
                Block::buttons(buttons),
                Block::buttons(more),
            ],
            buttons: vec![Button::new("message:cancel", t("Close"))],
            width: 460,
        })
    }

    fn report_dialog(&self, person: &PersonRef, message: &Option<String>, reason: usize, details: &str, also_block: bool) -> Dialog {
        let title = if message.is_some() { t("Report Message") } else { tf("Report {name}", &[("name", person.name.clone())]) };
        Dialog {
            id: "report".into(),
            title,
            blocks: vec![
                Block::Form {
                    id: "report-form".into(),
                    fields: vec![
                        Field::choice("r:reason", t("What’s wrong?"), ReportReason::ALL.iter().map(|r| t(r.title())).collect(), reason),
                        Field::multiline("r:details", t("Details (optional)"), details),
                        Field::toggle("r:block", t("Also block this person"), also_block),
                        Field::note("r:note", tf("The report opens as an email to {email} for you to review and send. It contains the reason, your Dannie ID, the person’s name and ID, the room and the message with its time.", &[("email", REPORT_EMAIL.to_string())])),
                    ],
                },
            ],
            buttons: vec![Button::new("report:cancel", t("Cancel")), Button::primary("r:send", t("Continue in Mail"), "envelope")],
            width: 500,
        }
    }

    fn room_dialog(&self, room: &Room) -> Dialog {
        let base = self.st().config.base_url();
        let mut blocks = vec![
            Block::label(t("Invite link")),
            Block::text(links::invite_link(&base, &room.slug)),
            Block::buttons(vec![
                Button::new("copy-invite", t("Copy Invite Link")).with_icon("link"),
                Button::new("rename", t("Rename…")),
            ]),
            Block::label(t("Export")),
            Block::buttons(vec![
                Button::new("export:txt", t("Text")),
                Button::new("export:html", "HTML"),
                Button::new("export:json", "JSON"),
            ]),
        ];
        if room.kind != RoomKind::Saved {
            blocks.extend(self.participant_blocks(room));
        }
        Dialog {
            id: "room".into(),
            title: room.title.clone(),
            blocks,
            buttons: vec![Button::new("delete-room", t("Delete Chat")).style(ButtonStyle::Danger), Button::new("room:cancel", t("Close"))],
            width: 480,
        }
    }

    /// Participants of the room from the relay; the host gets Remove…, Ban… and the banned list with Unban.
    fn participant_blocks(&self, room: &Room) -> Vec<Block> {
        let mut blocks = vec![Block::label(t("Participants"))];
        let view = self.members.as_ref().filter(|(slug, _)| *slug == room.slug).map(|(_, v)| v.clone());
        let members = match view {
            None | Some(MembersView::Loading) => {
                blocks.push(Block::secondary(t("Loading participants…")));
                return blocks;
            }
            Some(MembersView::Failed(e)) => {
                blocks.push(Block::Text { text: tf("Can't load participants: {error}", &[("error", e)]), style: TextStyle::Error });
                return blocks;
            }
            Some(MembersView::Loaded(m)) => m,
        };
        let me = self.my_member_id(&room.slug);
        if members.is_host {
            blocks.push(Block::secondary(t("You are the host: you can remove or ban people here. On the call page you can also remove someone from the current call.")));
        }
        for m in &members.members {
            let name = if m.name.trim().is_empty() { t("Guest") } else { m.name.clone() };
            let mine = !me.is_empty() && m.id == me;
            let subtitle = if mine {
                t("You")
            } else if m.is_host {
                t("Host")
            } else if m.kind == "guest" {
                t("Guest")
            } else {
                t("Account")
            };
            let mut actions = Vec::new();
            if members.is_host && !mine && !m.is_host {
                actions.push(Button::new(&format!("member-remove:{}", m.id), t("Remove…")));
                actions.push(Button::new(&format!("member-ban:{}", m.id), t("Ban…")).style(ButtonStyle::Danger));
            }
            blocks.push(Block::Person {
                avatar: Avatar { initials: pane42::initials(&name), color: pane42::avatar_color(&name), online: false },
                title: name,
                subtitle,
                actions,
            });
        }
        if members.is_host && !members.bans.is_empty() {
            blocks.push(Block::label(t("Banned")));
            for b in &members.bans {
                let name = if b.name.trim().is_empty() { t("Guest") } else { b.name.clone() };
                blocks.push(Block::Person {
                    avatar: Avatar { initials: pane42::initials(&name), color: pane42::avatar_color(&name), online: false },
                    title: name,
                    subtitle: moderation::iso8601_utc(b.at)[..10].to_string(),
                    actions: vec![Button::new(&format!("member-unban:{}", b.id), t("Unban"))],
                });
            }
        }
        blocks
    }

    /// The name of a member or banned person of the room in Details.
    fn member_name(&self, id: &str) -> String {
        let Some((_, MembersView::Loaded(m))) = &self.members else { return t("Guest") };
        m.members
            .iter()
            .map(|x| (&x.id, &x.name))
            .chain(m.bans.iter().map(|b| (&b.id, &b.name)))
            .find(|(x, n)| *x == id && !n.trim().is_empty())
            .map(|(_, n)| n.clone())
            .unwrap_or_else(|| t("Guest"))
    }

    fn spawn_members(&mut self) {
        let Some(room) = self.current_room().filter(|r| r.kind != RoomKind::Saved) else { return };
        self.members = Some((room.slug.clone(), MembersView::Loading));
        let (relay, tx, name) = (self.relay(), self.tx.clone(), self.st().config.display_name.clone());
        self.in_flight += 1;
        std::thread::spawn(move || {
            relay.remember_room(&room, &name);
            let result = relay.members(&room.slug).map_err(|e| e.to_string());
            let _ = tx.send(Done::Members { slug: room.slug, result });
        });
    }

    fn confirm_host_action(&self, action: RoomHostAction, id: &str) -> Vec<Effect> {
        let name = self.member_name(id);
        let (title, text, ok) = match action {
            RoomHostAction::Remove => (
                tf("Remove {name} from this room?", &[("name", name)]),
                t("They leave the chat and the call. They can come back with the invite link."),
                t("Remove"),
            ),
            RoomHostAction::Ban => (
                tf("Ban {name}?", &[("name", name)]),
                t("They are removed and can’t return to this room with the link. Banning a guest also turns on the waiting room."),
                t("Ban"),
            ),
            RoomHostAction::Unban => (
                tf("Unban {name}?", &[("name", name)]),
                t("They can join this room again with the invite link."),
                t("Unban"),
            ),
        };
        vec![Effect::Confirm {
            request: format!("member-{}:{id}", action.as_str()),
            title,
            text,
            ok,
            cancel: t("Cancel"),
            danger: action != RoomHostAction::Unban,
        }]
    }

    fn host_action(&mut self, action: RoomHostAction, id: &str) {
        let Some(room) = self.current_room() else { return };
        let name = self.member_name(id);
        let (relay, tx, id, me) = (self.relay(), self.tx.clone(), id.to_string(), self.st().config.display_name.clone());
        self.in_flight += 1;
        std::thread::spawn(move || {
            relay.remember_room(&room, &me);
            let text = relay
                .room_host_action(&room.slug, action, &id)
                .map(|_| match action {
                    RoomHostAction::Remove => tf("{name} was removed from the room", &[("name", name)]),
                    RoomHostAction::Ban => tf("{name} is banned from this room", &[("name", name)]),
                    RoomHostAction::Unban => tf("{name} can join again", &[("name", name)]),
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(Done::HostAction { slug: room.slug, text });
        });
    }

    fn dialog(&self) -> Option<Dialog> {
        let modal = self.modal.as_ref()?;
        Some(match modal {
            Modal::Terms { changed, .. } => Self::terms_dialog(*changed),
            Modal::Join { link, error } => {
                let mut blocks = vec![Block::Form { id: "join-form".into(), fields: vec![Field::text("join:link", t("Link or room name"), link).placeholder("https://com.off42.cc/join/…")] }];
                if !error.is_empty() {
                    blocks.push(Block::Text { text: error.clone(), style: TextStyle::Error });
                }
                Dialog { id: "join".into(), title: t("Join a Call"), blocks, buttons: vec![Button::new("join:cancel", t("Cancel")), Button::primary("join:go", t("Join"), "camera")], width: 460 }
            }
            Modal::Message(id) => return self.message_dialog(id),
            Modal::Report { person, message, reason, details, also_block } => self.report_dialog(person, message, *reason, details, *also_block),
            Modal::Block(p) => Dialog {
                id: "block".into(),
                title: tf("Block {name}?", &[("name", p.name.clone())]),
                blocks: vec![Block::text(if p.is_account {
                    t("Their messages are hidden, their calls are declined without ringing and they don’t see when you are online. Only this device keeps the list.")
                } else {
                    tf("This guest joined without an account, so they are blocked only in “{room}”.", &[("room", p.room_slug.clone().unwrap_or_default())])
                })],
                buttons: vec![Button::new("block:cancel", t("Cancel")), Button::new("block:go", t("Block")).style(ButtonStyle::Danger)],
                width: 460,
            },
            Modal::Rename(title) => Dialog {
                id: "rename".into(),
                title: t("Rename Chat"),
                blocks: vec![Block::Form { id: "rename-form".into(), fields: vec![Field::text("rename:title", t("Name"), title)] }],
                buttons: vec![Button::new("rename:cancel", t("Cancel")), Button::primary("rename:go", t("Rename"), "")],
                width: 420,
            },
            Modal::Incoming(ev) => Dialog {
                id: "incoming".into(),
                title: if ev.audio_only { t("Incoming voice call") } else { t("Incoming video call") },
                blocks: vec![Block::Person {
                    avatar: Avatar { initials: pane42::initials(&ev.from_name), color: pane42::avatar_color(&ev.from_name), online: true },
                    title: ev.from_name.clone(),
                    subtitle: t("The call opens in your browser."),
                    actions: vec![],
                }],
                buttons: vec![
                    Button::new("incoming:block", t("Block…")),
                    Button::new("incoming:decline", t("Decline")).style(ButtonStyle::Danger),
                    Button::primary("incoming:accept", t("Accept"), "camera"),
                ],
                width: 420,
            },
            Modal::Room => return self.current_room().map(|r| self.room_dialog(&r)),
        })
    }

    fn settings_blocks(&self) -> Vec<Block> {
        let p = self.account.profile().clone();
        let mut blocks = vec![Block::heading(t("Settings"), 2), Block::label(t("Dannie ID"))];
        if self.account.is_signed_in() {
            blocks.push(Block::Person {
                avatar: Avatar { initials: pane42::initials(&p.display_name), color: pane42::avatar_color(&p.display_name), online: false },
                title: p.display_name.clone(),
                subtitle: p.dncc_id.clone(),
                actions: vec![
                    Button::new("account-contacts", t("Account & contacts")).with_icon("person"),
                    Button::new("sign-out", t("Sign Out")),
                ],
            });
            blocks.push(Block::buttons(vec![Button::new("delete-account", t("Delete Account…")).style(ButtonStyle::Plain)]));
        } else {
            blocks.push(Block::secondary(t("Sign in with your Dannie ID to call people by name and receive calls. Sign-in opens login.dannie.cc in your browser.")));
            blocks.push(Block::buttons(vec![Button::primary("sign-in", t("Sign In"), "person").enabled(self.sign_in.is_none())]));
            if self.sign_in.is_some() {
                blocks.push(Block::buttons(vec![Button::new("sign-in-cancel", t("Cancel Sign-In"))]));
            }
            blocks.push(Block::Form {
                id: "name-form".into(),
                fields: vec![Field::text("name", t("Your name in calls and chats"), &self.name_field)],
            });
            blocks.push(Block::buttons(vec![Button::new("save-name", t("Save Name"))]));
        }
        blocks.push(Block::label(t("Blocked People")));
        let rows: Vec<Row> = self
            .blocked
            .list()
            .into_iter()
            .map(|b| {
                let mut r = Row::new(format!("blocked:{}", b.key()), b.name.clone());
                r.subtitle = if b.is_account { b.id.clone() } else { tf("Guest in {room}", &[("room", b.room_slug.clone().unwrap_or_default())]) };
                r
            })
            .collect();
        let any = !rows.is_empty();
        blocks.push(Block::List { id: "blocked".into(), rows, empty: t("No one is blocked.") });
        if any {
            blocks.push(Block::buttons(vec![Button::new("unblock-selected", t("Unblock"))]));
        }
        blocks.push(Block::label(t("Terms of Use")));
        blocks.push(Block::secondary(match self.terms.accepted() {
            Some(a) if a.version == TERMS_VERSION => tf("Version of {version}, accepted on {date}", &[("version", a.version.clone()), ("date", moderation::iso8601_utc(a.accepted_at_ms)[..10].to_string())]),
            Some(a) => tf("You accepted the version of {version}. COM42 asks again for the new version.", &[("version", a.version)]),
            None => t("Not accepted yet. COM42 asks before your first message, file or call."),
        }));
        blocks.push(Block::buttons(vec![Button::new("terms:read", t("Read the Terms of Use")).with_icon("link").style(ButtonStyle::Plain)]));
        blocks.push(Block::label(t("Reports")));
        blocks.push(Block::secondary(tf("Report people with Report… in a chat or by email to {email}.", &[("email", REPORT_EMAIL.to_string())])));
        blocks
    }

    fn call_rows(&self) -> Vec<Row> {
        self.st()
            .call_log()
            .into_iter()
            .map(|e| {
                let mut r = Row::new(format!("call:{}", e.room_id), e.person.clone().unwrap_or_else(|| e.room_title.clone()));
                r.icon = match e.kind {
                    CallLogKind::MissedVoice | CallLogKind::MissedVideo => "warn",
                    _ => "phone",
                }
                .into();
                r.subtitle = com42_core::calllog::display_system_text(&e.text, &lang());
                r.trailing = e.time.clone();
                r.bold = e.is_missed();
                r
            })
            .collect()
    }

    fn menus(&self) -> Vec<Menu> {
        let has_room = self.room.is_some();
        let signed = self.account.is_signed_in();
        let file = vec![
            MenuItem::new("new-meeting", t("New Meeting")).shortcut("Ctrl+N"),
            MenuItem::new("join", t("Join a Call…")).shortcut("Ctrl+J"),
            MenuItem::new("saved", t("Saved Messages")).separated(),
            MenuItem::new("import-chat", t("Import Chat…")),
            MenuItem::new("export:txt", t("Export Chat as Text…")).enabled(has_room),
            MenuItem::new("export:html", t("Export Chat as HTML…")).enabled(has_room),
            MenuItem::new("export:json", t("Export Chat as JSON…")).enabled(has_room),
            MenuItem::new("quit", t("Quit COM42")).shortcut("Ctrl+Q").separated(),
        ];
        let chat = vec![
            MenuItem::new("call-video", t("Video Call")).enabled(has_room),
            MenuItem::new("call-audio", t("Voice Call")).enabled(has_room),
            MenuItem::new("copy-invite", t("Copy Invite Link")).enabled(has_room),
            MenuItem::new("attach", t("Send File…")).enabled(has_room).separated(),
            MenuItem::new("rename", t("Rename…")).enabled(has_room),
            MenuItem::new("delete-room", t("Delete Chat")).enabled(has_room),
            MenuItem::new("refresh", t("Refresh")).shortcut("F5").separated(),
        ];
        let account = vec![
            MenuItem::new(if signed { "sign-out" } else { "sign-in" }, if signed { t("Sign Out") } else { t("Sign In") }),
            MenuItem::new("account-contacts", t("Account & contacts")).enabled(signed),
            MenuItem::new("sign-in-cancel", t("Cancel Sign-In")).enabled(self.sign_in.is_some()),
            MenuItem::new("place:settings", t("Settings…")).shortcut("Ctrl+,"),
        ];
        let mut contacts = self.contacts.menu_items();
        contacts.insert(0, MenuItem::new("place:contacts", t("Show Contacts")));
        vec![
            Menu { title: t("File"), items: file },
            Menu { title: t("Chat"), items: chat },
            Menu { title: t("Contacts"), items: contacts },
            Menu { title: t("Account"), items: account },
        ]
    }

    // MARK: actions

    fn open_room(&mut self, id: &str) {
        self.room = Some(id.into());
        self.place = Place::Chats;
        self.reply_to = None;
        let _ = self.st().mark_read(id);
        self.spawn_sync(Some(id.to_string()));
    }

    fn send_text(&mut self) -> Vec<Effect> {
        let Some(room) = self.current_room() else { return Vec::new() };
        let body = self.draft.trim().to_string();
        if body.is_empty() {
            return Vec::new();
        }
        let reply_to_id = self.reply_to.take();
        let m = match self.st().add_message(&room.slug, MessageDraft { body, reply_to_id, ..Default::default() }) {
            Ok(m) => m,
            Err(e) => return vec![Effect::error(e.to_string())],
        };
        self.draft.clear();
        self.spawn_send(m.id, false);
        Vec::new()
    }

    fn send_files(&mut self, paths: Vec<PathBuf>) -> Vec<Effect> {
        let Some(room) = self.current_room() else { return Vec::new() };
        let mut effects = Vec::new();
        for p in paths {
            let fid = links::new_file_id();
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
            let saved = self.st().save_local_file_copy(&p, &fid);
            match saved {
                Ok((path, size)) if size <= com42_core::relay::api::RELAY_FILE_LIMIT as i64 => {
                    let draft = MessageDraft {
                        attachment_name: Some(name),
                        file_id: Some(fid),
                        file_size: Some(size),
                        local_file_path: Some(path),
                        ..Default::default()
                    };
                    let added = self.st().add_message(&room.slug, draft);
                    match added {
                        Ok(m) => self.spawn_send(m.id, true),
                        Err(e) => effects.push(Effect::error(e.to_string())),
                    }
                }
                Ok(_) => effects.push(Effect::error(tf("{file} is larger than 8 MB.", &[("file", name)]))),
                Err(e) => effects.push(Effect::error(e.to_string())),
            }
        }
        effects
    }

    fn react(&mut self, mid: String, emoji: &str) -> Vec<Effect> {
        let actor = self.st().config.display_name.clone();
        let _ = self.st().toggle_reaction(&mid, emoji, &actor);
        if let Some(room) = self.current_room().filter(|r| r.kind != RoomKind::Saved) {
            let (relay, e) = (self.relay(), emoji.to_string());
            std::thread::spawn(move || {
                relay.remember_room(&room, &actor);
                let _ = relay.react(&room.slug, &mid, &e);
            });
        }
        Vec::new()
    }

    fn call_options(&self, audio: bool, calling: Option<String>) -> CallPageOptions {
        CallPageOptions { display_name: self.st().config.display_name.clone(), audio_only: audio, calling_name: calling, autojoin: true, room_token: None }
    }

    fn new_meeting(&mut self) -> Vec<Effect> {
        let title = tf("Call {time}", &[("time", chrono_free_hhmm())]);
        let room = match self.st().create_quick_meeting(Some(&title)) {
            Ok(r) => r,
            Err(e) => return vec![Effect::error(e.to_string())],
        };
        self.room = Some(room.id.clone());
        self.place = Place::Chats;
        let base = self.st().config.base_url();
        self.open_call_page(&room, self.call_options(false, None), true);
        vec![
            Effect::CopyText(links::invite_link(&base, &room.slug)),
            Effect::toast(t("Invite link copied. The call opens in your browser.")),
        ]
    }

    /// Opens the relay's call page in the browser once its credentials are ready: a room this device organises is
    /// registered first (`register`), then the page gets the host key and a room token in the URL fragment
    /// (`#hk=…&rt=…`, kept by the page in its tab and never sent to a server). The account access token never goes
    /// into the URL: signed in, the room token is the account's. Without the relay the page opens with the host key
    /// only and gets a guest token itself.
    fn open_call_page(&mut self, room: &Room, mut opts: CallPageOptions, register: bool) {
        let base = self.st().config.base_url();
        let (relay, tx, room, name) = (self.relay(), self.tx.clone(), room.clone(), self.st().config.display_name.clone());
        self.in_flight += 1;
        std::thread::spawn(move || {
            relay.remember_room(&room, &name);
            let mut error = None;
            if register {
                if let Some(key) = room.host_token.as_deref().filter(|k| !k.is_empty()) {
                    error = relay.create_room(&room.slug, key, &name, true).err().map(|e| e.to_string());
                }
            }
            match relay.call_page_credentials(&room.slug) {
                Ok(c) => opts.room_token = c.room_token,
                Err(e) => error = error.or(Some(e.to_string())),
            }
            let url = links::call_page_url(&base, &room, &opts);
            let _ = tx.send(Done::CallPage { url, error });
        });
    }

    fn join(&mut self, link: &str) -> Vec<Effect> {
        let Some(slug) = links::parse_invite_slug(link) else {
            if let Some(Modal::Join { error, .. }) = self.modal.as_mut() {
                *error = t("This is not a COM42 link.");
            }
            return Vec::new();
        };
        let room = match self.st().ensure_room(&slug, None, RoomKind::Meeting, false) {
            Ok(r) => r,
            Err(e) => return vec![Effect::error(e.to_string())],
        };
        self.modal = None;
        self.open_room(&room.id);
        self.open_call_page(&room, self.call_options(false, None), false);
        Vec::new()
    }

    fn call_room(&mut self, audio: bool) -> Vec<Effect> {
        let Some(room) = self.current_room() else { return Vec::new() };
        let peer = room.peer_user_id.clone().filter(|p| !p.is_empty());
        if let Some(peer) = peer {
            if self.blocked.is_blocked(&peer) {
                return vec![Effect::error(tf("You blocked {name}. Unblock them in Settings to write or call.", &[("name", room.title.clone())]))];
            }
            let (uid, name) = self.my_ids();
            if uid.is_empty() || !self.account.is_signed_in() {
                return vec![Effect::error(t("Sign in with your Dannie ID to call people."))];
            }
            let (relay, tx, slug) = (self.relay(), self.tx.clone(), room.slug.clone());
            self.in_flight += 1;
            std::thread::spawn(move || {
                let error = relay.call_invite(&peer, &slug, audio, &name).err().map(|e| e.to_string());
                let _ = tx.send(Done::Created { error });
            });
            self.open_call_page(&room, self.call_options(audio, Some(room.title.clone())), false);
            return Vec::new();
        }
        self.open_call_page(&room, self.call_options(audio, None), false);
        Vec::new()
    }

    /// A call or chat with the contact shown in the Contacts tab.
    fn contact_room(&mut self) -> Option<Room> {
        let c = self.contacts.selected()?.clone();
        let peer = (!c.registered_user_id.is_empty()).then_some(c.registered_user_id.as_str());
        let fallback = if c.com42_slug.is_empty() { links::new_call_slug() } else { c.com42_slug.clone() };
        let r = self.st().open_direct_chat(peer, &c.name, &fallback).ok()?;
        Some(r)
    }

    fn call_contact(&mut self, audio: bool) -> Vec<Effect> {
        let Some(room) = self.contact_room() else { return Vec::new() };
        self.room = Some(room.id);
        self.call_room(audio)
    }

    fn answer_call(&mut self, ev: &CallEvent, action: CallResponse) {
        let (relay, tx) = (self.relay(), self.tx.clone());
        let ev = ev.clone();
        self.in_flight += 1;
        std::thread::spawn(move || {
            let error = relay.call_respond(&ev.id, action, None).err().map(|e| e.to_string());
            let _ = tx.send(Done::Created { error });
        });
    }

    fn accept_call(&mut self, ev: CallEvent) -> Vec<Effect> {
        self.answer_call(&ev, CallResponse::Accept);
        let room = {
            let mut st = self.st();
            st.open_direct_chat(Some(&ev.from_user_id), &ev.from_name, &ev.room_slug)
                .or_else(|_| st.ensure_room(&ev.room_slug, Some(&ev.from_name), RoomKind::Direct, false))
        };
        let Ok(room) = room else { return Vec::new() };
        // The ring's room is where the caller waits.
        let room = Room { slug: links::sanitize_slug(&ev.room_slug), ..room };
        self.room = Some(room.id.clone());
        self.open_call_page(&room, self.call_options(ev.audio_only, None), false);
        Vec::new()
    }

    fn block(&mut self, p: &PersonRef) -> Vec<Effect> {
        self.blocked.block_ref(p, now_ms());
        if let Some(e) = self.blocked.last_save_error() {
            return vec![Effect::error(e.to_string())];
        }
        vec![Effect::toast(tf("{name} is blocked", &[("name", p.name.clone())]))]
    }

    fn unblock(&mut self, key: &str, name: &str) -> Vec<Effect> {
        if self.blocked.unblock_entry(key) || self.blocked.unblock(key) {
            vec![Effect::toast(tf("{name} is unblocked", &[("name", name.to_string())]))]
        } else {
            Vec::new()
        }
    }

    fn report(&mut self) -> Vec<Effect> {
        let Some(Modal::Report { person, message, reason, details, also_block }) = self.modal.take() else { return Vec::new() };
        let msg = message.as_deref().and_then(|id| self.st().message(id).cloned());
        let room_slug = msg.as_ref().and_then(|m| self.st().room(&m.room_id).map(|r| r.slug.clone())).or_else(|| person.room_slug.clone());
        let mut d = ReportDraft::new(ReportReason::ALL[reason.min(ReportReason::ALL.len() - 1)], &person, room_slug.as_deref(), msg.as_ref());
        d.details = details.trim().to_string();
        let p = self.account.profile();
        d.reporter_id = p.dncc_id.clone();
        d.reporter_account = p.user_id.clone();
        d.reported_at = moderation::iso8601_utc(now_ms());
        d.platform = format!("COM42 for {}", if cfg!(windows) { "Windows" } else { "Linux" });
        let mut effects = vec![Effect::OpenUrl(report_mailto(&d))];
        if also_block {
            effects.extend(self.block(&person));
        }
        effects
    }

    fn start_sign_in(&mut self, kc_action: Option<&str>) -> Vec<Effect> {
        let session = match SignInSession::start_with(self.net.endpoints.clone(), dannie::CLIENT_ID, kc_action) {
            Ok(s) => s,
            Err(e) => return vec![Effect::error(e.to_string())],
        };
        let url = session.authorize_url.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        self.sign_in = Some(cancel.clone());
        let (tx, endpoints) = (self.tx.clone(), self.net.endpoints.clone());
        let page = CallbackPage {
            lang: lang(),
            title: t("Signed in · OFF42"),
            heading: t("Signed in"),
            message: t("You're signed in to OFF42. You can close this tab and return to the app."),
            failure_heading: t("Sign-in didn't finish"),
            failure_message: t("Return to the app and try again. You can close this tab."),
        };
        std::thread::spawn(move || {
            let result = (|| -> Result<Tokens, ComError> {
                let code = session.listener.wait_for_code_cancellable(&session.state, dannie::DEFAULT_SIGN_IN_TIMEOUT, &page, &|| cancel.load(Ordering::Relaxed))?;
                TokenClient::new(endpoints, &session.client_id).exchange_code(&code, &session.redirect_uri(), &session.pkce.verifier)
            })();
            let _ = tx.send(Done::SignedIn(result.map_err(|e| e.to_string())));
        });
        vec![Effect::OpenUrl(url), Effect::toast(t("Continue in your browser."))]
    }

    fn signed_in(&mut self, result: Result<Tokens, String>) -> Vec<Effect> {
        self.sign_in = None;
        let tokens = match result {
            Ok(t) => t,
            Err(e) => return vec![Effect::error(tf("Sign-in didn't finish: {error}", &[("error", e)]))],
        };
        let profile = match self.account.apply_tokens(tokens) {
            Ok(p) => p,
            Err(e) => return vec![Effect::error(e.to_string())],
        };
        if let Err(e) = self.st().apply_profile(&profile.user_id, &profile.display_name) {
            return vec![Effect::error(e.to_string())];
        }
        self.name_field = profile.display_name.clone();
        // The block list is kept per account.
        if let Ok(list) = BlockList::open(&self.dir, &profile.user_id) {
            self.blocked = list;
        }
        // Room tokens of a previous identity are not this account's.
        self.relay_client.forget_room_tokens();
        self.identity_synced = false;
        self.spawn_sync_identity();
        vec![Effect::toast(tf("Signed in as {name}", &[("name", profile.display_name)]))]
    }

    /// Creates/refreshes this account's relay directory entry (`sync-dnn`, from the access token: `sub`, Dannie ID,
    /// name), after sign-in and once per run.
    fn spawn_sync_identity(&mut self) {
        if self.identity_synced || !self.account.is_signed_in() {
            return;
        }
        self.identity_synced = true;
        let (relay, tx, name) = (self.relay(), self.tx.clone(), self.account.profile().display_name.clone());
        self.in_flight += 1;
        std::thread::spawn(move || {
            let error = relay.sync_identity(&name).err().map(|e| e.to_string());
            let _ = tx.send(Done::Created { error });
        });
    }

    fn sign_out(&mut self) -> Vec<Effect> {
        // The relay directory entry goes with the sign-out (sent with the still valid access token).
        if self.account.is_signed_in() {
            let relay = self.relay();
            std::thread::spawn(move || {
                let _ = relay.unlink_identity();
            });
        }
        self.relay_client.forget_room_tokens();
        self.identity_synced = false;
        let refresh = self.account.sign_out().ok().flatten();
        if let Some(rt) = refresh {
            let client = TokenClient::new(self.net.endpoints.clone(), dannie::CLIENT_ID);
            std::thread::spawn(move || {
                let _ = client.logout(&rt);
            });
        }
        let name = self.name_field.clone();
        let _ = self.st().apply_profile("", &name);
        if let Ok(list) = BlockList::open(&self.dir, "") {
            self.blocked = list;
        }
        vec![Effect::toast(t("Signed out"))]
    }

    fn export(&self, kind: &str, path: &Path) -> Vec<Effect> {
        let Some(room) = self.current_room() else { return Vec::new() };
        let st = self.st();
        let msgs = moderation::visible_messages_in(&st.messages_for(&room.id), &room, &self.blocked);
        let opts = ExportOptions { base_url: st.config.base_url(), lang: lang() };
        let (text, ext) = match kind {
            "html" => (export_html(&room, &msgs, &opts), "html"),
            "json" => (export_json(&room, &msgs), "json"),
            _ => (export_text(&room, &msgs, &opts), "txt"),
        };
        let mut p = path.to_path_buf();
        if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
            let mut n = p.file_name().map(|n| n.to_os_string()).unwrap_or_default();
            n.push(format!(".{ext}"));
            p.set_file_name(n);
        }
        match std::fs::write(&p, text) {
            Ok(()) => vec![Effect::toast(tf("Saved {file}", &[("file", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())]))],
            Err(e) => vec![Effect::error(e.to_string())],
        }
    }

    // MARK: network work

    fn spawn_send(&mut self, id: String, file: bool) {
        let (relay, store, tx) = (self.relay(), self.store.clone(), self.tx.clone());
        self.in_flight += 1;
        std::thread::spawn(move || {
            let error = send_message(&relay, &store, &id, file).err().map(|e| e.to_string());
            let _ = tx.send(Done::Sent { id, error });
        });
    }

    /// Syncs one room (or every room when `None`) and, when signed in, reads call events.
    /// Renews the login.dannie.cc access token a minute before it expires: the relay gets it as
    /// `Authorization: Bearer` on every signed-in request (`relay()`), so it must stay valid.
    fn refresh_token_if_needed(&mut self) {
        let retry_due = self.last_refresh.is_none_or(|t| t.elapsed() >= Duration::from_secs(30));
        if self.refreshing || !retry_due || !self.account.needs_refresh(now_ms()) {
            return;
        }
        let Some(previous) = self.account.tokens().cloned() else { return };
        self.refreshing = true;
        self.last_refresh = Some(Instant::now());
        let (tx, endpoints) = (self.tx.clone(), self.net.endpoints.clone());
        std::thread::spawn(move || {
            let r = TokenClient::new(endpoints, dannie::CLIENT_ID).refresh(&previous).map_err(|e| e.to_string());
            let _ = tx.send(Done::Refreshed(r));
        });
    }

    fn spawn_sync(&mut self, room: Option<String>) {
        self.refresh_token_if_needed();
        if self.syncing {
            return;
        }
        self.spawn_sync_identity();
        self.syncing = true;
        self.last_poll = Some(Instant::now());
        let (relay, store, tx) = (self.relay(), self.store.clone(), self.tx.clone());
        let rooms: Vec<String> = match &room {
            Some(r) => vec![r.clone()],
            None => store.lock().map(|s| s.rooms().iter().filter(|r| r.kind != RoomKind::Saved).map(|r| r.id.clone()).collect()).unwrap_or_default(),
        };
        // A copy that is never saved.
        let blocked = BlockList::from_json(&self.blocked.to_json()).unwrap_or_default();
        let signed_in = self.account.is_signed_in();
        std::thread::spawn(move || {
            let mut error = None;
            let mut new_from_others = 0;
            for r in &rooms {
                match sync_room(&relay, &store, r, &blocked) {
                    Ok(n) => new_from_others += n,
                    Err(e) => error = Some(e.to_string()),
                }
            }
            let _ = tx.send(Done::Synced { room, error, new_from_others });
            if signed_in {
                if let Ok(events) = relay.events(None) {
                    let _ = tx.send(Done::Events(events));
                }
            }
        });
    }

    fn spawn_presence(&mut self) {
        let ids: Vec<String> = self.known_accounts().into_iter().filter(|id| moderation::presence_visible(id, &self.blocked)).collect();
        if ids.is_empty() || !self.account.is_signed_in() {
            return;
        }
        self.last_presence = Some(Instant::now());
        let (relay, tx) = (self.relay(), self.tx.clone());
        self.in_flight += 1;
        std::thread::spawn(move || {
            let p = relay.presence(&ids).unwrap_or_default();
            let _ = tx.send(Done::Presence(p));
        });
    }

    /// Runs one poll cycle now (rooms, calls, presence). The window does this every few seconds.
    pub fn poll_now(&mut self) {
        let room = if self.place == Place::Chats { self.room.clone() } else { None };
        self.spawn_sync(room);
        self.spawn_presence();
    }

    fn handle_events(&mut self, events: Vec<CallEvent>) -> Vec<Effect> {
        let mut effects = Vec::new();
        for ev in events {
            if ev.event_type != CallEventType::Ring || self.rung.contains(&ev.id) {
                if ev.event_type == CallEventType::Decline && !self.rung.contains(&ev.id) {
                    self.rung.push(ev.id.clone());
                    effects.push(Effect::toast(tf("{name} declined the call", &[("name", ev.from_name.clone())])));
                }
                continue;
            }
            self.rung.push(ev.id.clone());
            if moderation::should_auto_decline(&ev, &self.blocked) {
                // Declined without ringing; the caller sees a decline.
                self.answer_call(&ev, CallResponse::Decline);
                continue;
            }
            effects.push(Effect::Notify {
                title: ev.from_name.clone(),
                text: if ev.audio_only { t("Incoming voice call") } else { t("Incoming video call") },
            });
            self.modal = Some(Modal::Incoming(ev));
        }
        effects
    }

    fn click(&mut self, id: &str) -> Vec<Effect> {
        match id {
            "new-meeting" => return self.gate(Gated::NewMeeting),
            "join" => self.modal = Some(Modal::Join { link: String::new(), error: String::new() }),
            "join:go" => {
                if let Some(Modal::Join { link, .. }) = self.modal.clone() {
                    if links::parse_invite_slug(&link).is_none() {
                        return self.join(&link);
                    }
                    self.modal = None;
                    return self.gate(Gated::Join(link));
                }
            }
            "send" => {
                if !self.draft.trim().is_empty() {
                    return self.gate(Gated::Send);
                }
            }
            "attach" => {
                if self.room.is_some() {
                    return vec![Effect::PickOpen { request: "attach".into(), title: t("Send File…"), filters: vec![], multiple: true }];
                }
            }
            "call-video" | "call-audio" => return self.gate(Gated::CallRoom { audio: id == "call-audio" }),
            "contact-call" => return self.gate(Gated::CallContact { audio: false }),
            "contact-chat" => {
                if let Some(r) = self.contact_room() {
                    self.open_room(&r.id);
                }
            }
            "copy-invite" => {
                if let Some(r) = self.current_room() {
                    let link = links::invite_link(&self.st().config.base_url(), &r.slug);
                    return vec![Effect::CopyText(link), Effect::toast(t("Invite link copied"))];
                }
            }
            "room-info" => {
                self.modal = Some(Modal::Room);
                self.spawn_members();
            }
            "rename" => {
                if let Some(r) = self.current_room() {
                    self.modal = Some(Modal::Rename(r.title));
                }
            }
            "rename:go" => {
                if let (Some(Modal::Rename(title)), Some(r)) = (self.modal.clone(), self.room.clone()) {
                    self.modal = None;
                    if let Err(e) = self.st().rename_room(&r, title.trim()) {
                        return vec![Effect::error(e.to_string())];
                    }
                }
            }
            "delete-room" => {
                if let Some(r) = self.current_room() {
                    return vec![Effect::Confirm {
                        request: format!("delete-room:{}", r.id),
                        title: tf("Delete “{name}”?", &[("name", r.title)]),
                        text: t("The chat and its files are removed from this device."),
                        ok: t("Delete"),
                        cancel: t("Cancel"),
                        danger: true,
                    }];
                }
            }
            "saved" => {
                let r = self.st().ensure_saved_messages_room(&t("Saved Messages"));
                if let Ok(r) = r {
                    self.open_room(&r.id);
                }
            }
            "refresh" => self.poll_now(),
            "import-chat" => {
                return vec![Effect::PickOpen { request: "import-chat".into(), title: t("Import Chat…"), filters: vec![FileFilter::new("JSON", &["json"])], multiple: false }]
            }
            "quit" => return vec![Effect::Quit],
            "sign-in" => return self.start_sign_in(None),
            "sign-in-cancel" => {
                if let Some(c) = self.sign_in.take() {
                    c.store(true, Ordering::Relaxed);
                }
            }
            "sign-out" => return self.sign_out(),
            "account-contacts" => return self.start_sign_in(Some(dannie::KC_ACTION_ACCOUNT_CONTACTS)),
            "delete-account" => {
                return vec![Effect::Confirm {
                    request: "delete-account".into(),
                    title: t("Delete your Dannie ID?"),
                    text: t("Deletion continues on login.dannie.cc in your browser."),
                    ok: t("Continue"),
                    cancel: t("Cancel"),
                    danger: true,
                }]
            }
            "save-name" => {
                let name = self.name_field.trim().to_string();
                if !name.is_empty() {
                    let mut st = self.st();
                    st.config.display_name = name;
                    if let Err(e) = st.save() {
                        return vec![Effect::error(e.to_string())];
                    }
                }
                return vec![Effect::toast(t("Saved"))];
            }
            "terms:read" => return vec![Effect::OpenUrl(terms::terms_url(&lang()))],
            "terms:cancel" => self.modal = None,
            "terms:agree" => {
                if let Some(Modal::Terms { then, .. }) = self.modal.take() {
                    if let Err(e) = self.terms.accept(now_ms()) {
                        return vec![Effect::error(e.to_string())];
                    }
                    return self.run_gated(then);
                }
            }
            "join:cancel" | "message:cancel" | "report:cancel" | "block:cancel" | "rename:cancel" | "room:cancel" => self.modal = None,
            "reply-cancel" => self.reply_to = None,
            "msg:reply" => {
                if let Some(Modal::Message(id)) = self.modal.take() {
                    self.reply_to = Some(id);
                }
            }
            "msg:copy" => {
                if let Some(Modal::Message(id)) = self.modal.take() {
                    let body = self.st().message(&id).map(|m| m.body.clone()).unwrap_or_default();
                    return vec![Effect::CopyText(body), Effect::toast(t("Copied"))];
                }
            }
            "msg:delete" => {
                if let Some(Modal::Message(id)) = self.modal.take() {
                    let _ = self.st().mark_deleted(&id);
                    let room = self.current_room();
                    if let Some(room) = room {
                        let relay = self.relay();
                        std::thread::spawn(move || {
                            let _ = relay.delete_message(&room.slug, &id);
                        });
                    }
                }
            }
            "msg:report" | "msg:block" | "msg:unblock" => {
                if let Some(Modal::Message(mid)) = self.modal.clone() {
                    let m = self.st().message(&mid).cloned();
                    let room = m.as_ref().and_then(|m| self.st().room(&m.room_id).cloned());
                    if let (Some(m), Some(room)) = (m, room) {
                        if let Some(p) = self.sender_of(&m, &room) {
                            self.modal = None;
                            match id {
                                "msg:report" => self.modal = Some(Modal::Report { person: p, message: Some(mid), reason: 0, details: String::new(), also_block: false }),
                                "msg:block" => self.modal = Some(Modal::Block(p)),
                                _ => {
                                    let key = self.blocked.entry(&p).map(|e| e.key()).unwrap_or(p.id.clone());
                                    return self.unblock(&key, &p.name);
                                }
                            }
                        }
                    }
                }
            }
            "block-peer" | "report-peer" | "unblock-peer" => {
                if let Some(p) = self.current_room().as_ref().and_then(Self::peer_of) {
                    match id {
                        "block-peer" => self.modal = Some(Modal::Block(p)),
                        "report-peer" => self.modal = Some(Modal::Report { person: p, message: None, reason: 0, details: String::new(), also_block: false }),
                        _ => return self.unblock(&p.id.clone(), &p.name),
                    }
                }
            }
            "block:go" => {
                if let Some(Modal::Block(p)) = self.modal.take() {
                    return self.block(&p);
                }
            }
            "r:send" => return self.report(),
            "incoming:accept" => {
                if let Some(Modal::Incoming(ev)) = self.modal.take() {
                    if self.terms.needs_acceptance() {
                        self.modal = Some(Modal::Terms { changed: self.terms.accepted_older_version(), then: Gated::Join(ev.room_slug.clone()) });
                        self.answer_call(&ev, CallResponse::Accept);
                        return Vec::new();
                    }
                    return self.accept_call(ev);
                }
            }
            "incoming:decline" => {
                if let Some(Modal::Incoming(ev)) = self.modal.take() {
                    self.answer_call(&ev, CallResponse::Decline);
                }
            }
            "incoming:block" => {
                if let Some(Modal::Incoming(ev)) = self.modal.take() {
                    self.answer_call(&ev, CallResponse::Decline);
                    self.modal = Some(Modal::Block(PersonRef::account(&ev.from_user_id, &ev.from_name)));
                }
            }
            "unblock-selected" => {}
            "place:chats" | "place:calls" | "place:contacts" | "place:settings" => {
                self.place = match id {
                    "place:calls" => Place::Calls,
                    "place:contacts" => Place::Contacts,
                    "place:settings" => Place::Settings,
                    _ => Place::Chats,
                };
            }
            _ => {
                if let Some(m) = id.strip_prefix("msg:") {
                    if self.st().message(m).is_some_and(|x| !x.is_system) {
                        self.modal = Some(Modal::Message(m.into()));
                    }
                } else if let Some(e) = id.strip_prefix("react:") {
                    if let Some(Modal::Message(mid)) = self.modal.take() {
                        return self.gate(Gated::React { message: mid, emoji: e.to_string() });
                    }
                } else if let Some((action, member)) = id.strip_prefix("member-").and_then(|r| r.split_once(':')) {
                    if let Some(a) = RoomHostAction::parse(action) {
                        return self.confirm_host_action(a, member);
                    }
                } else if let Some(mid) = id.strip_prefix("file-open:") {
                    if let Some(p) = self.st().message(mid).and_then(|m| m.local_file_path.clone()) {
                        return vec![Effect::OpenPath(PathBuf::from(p))];
                    }
                } else if let Some(mid) = id.strip_prefix("file-save:") {
                    let name = self.st().message(mid).and_then(|m| m.attachment_name.clone()).unwrap_or_default();
                    return vec![Effect::PickSave { request: id.into(), title: t("Save…"), name, filters: vec![] }];
                } else if let Some(kind) = id.strip_prefix("export:") {
                    if let Some(r) = self.current_room() {
                        let ext = if kind == "txt" { "txt" } else { kind };
                        return vec![Effect::PickSave { request: id.into(), title: t("Export"), name: format!("{}.{ext}", sanitize(&r.title)), filters: vec![] }];
                    }
                }
            }
        }
        Vec::new()
    }
}

fn sanitize(s: &str) -> String {
    s.chars().map(|c| if r#"/\:*?"<>|"#.contains(c) || c.is_control() { '_' } else { c }).collect::<String>().trim().to_string()
}

/// The local "HH:MM" of now without a date library (UTC offset from the OS is not needed for a room title).
fn chrono_free_hhmm() -> String {
    com42_core::utc_hhmm(now_ms())
}

pub fn human_size(bytes: u64) -> String {
    match bytes {
        b if b < 1024 => format!("{b} B"),
        b if b < 1024 * 1024 => format!("{:.0} KB", b as f64 / 1024.0),
        b => format!("{:.1} MB", b as f64 / 1024.0 / 1024.0),
    }
}

/// Sends a stored message (uploading its file first); the store is locked only to read and to mark it sent.
fn send_message(relay: &RelayClient, store: &Arc<Mutex<ComStore>>, id: &str, file: bool) -> Result<(), ComError> {
    let (m, room, name) = {
        let st = store.lock().map_err(|_| ComError::Cancelled)?;
        let m = st.message(id).cloned().ok_or_else(|| ComError::NotFound(id.into()))?;
        let room = st.room(&m.room_id).cloned().ok_or_else(|| ComError::NotFound(m.room_id.clone()))?;
        (m, room, st.config.display_name.clone())
    };
    relay.remember_room(&room, &name);
    // Saved Messages stay on this device.
    if file && room.kind != RoomKind::Saved {
        let (Some(fid), Some(path)) = (m.file_id.as_deref(), m.local_file_path.as_deref()) else {
            return Err(ComError::InvalidInput("no attachment".into()));
        };
        let data = std::fs::read(path).map_err(|e| ComError::Io(format!("{path}: {e}")))?;
        relay.upload_file(&room.slug, fid, m.attachment_name.as_deref().unwrap_or("file"), &data)?;
    }
    if room.kind != RoomKind::Saved {
        relay.send_message(&room.slug, &com42_core::relay::api::OutgoingMessage::from_message(&m))?;
    }
    let mut st = store.lock().map_err(|_| ComError::Cancelled)?;
    if st.message(id).is_some_and(|m| m.delivery_status.is_none_or(|s| s < DeliveryStatus::Sent)) {
        st.set_delivery_status(id, DeliveryStatus::Sent)?;
    }
    Ok(())
}

/// The Mac/iOS room sync with short store locks. Messages of blocked people are acknowledged as delivered (so the
/// relay purges them) but never as read, and their files are not downloaded. Returns the number of new messages
/// from others that are visible.
fn sync_room(relay: &RelayClient, store: &Arc<Mutex<ComStore>>, room_id: &str, blocked: &BlockList) -> Result<usize, ComError> {
    let (room, uid, name) = {
        let st = store.lock().map_err(|_| ComError::Cancelled)?;
        let room = st.room(room_id).cloned().ok_or_else(|| ComError::NotFound(room_id.into()))?;
        (room, st.config.my_user_id.clone(), st.config.display_name.clone())
    };
    relay.remember_room(&room, &name);
    let poll = relay.poll(&room.slug, &room.id)?;
    let uid = relay.my_member_id(&room.slug, &uid);
    let from_peer: Vec<ChatMessage> = poll.messages.iter().filter(|m| com42_core::store::is_from_other(m, &uid, &name)).cloned().collect();
    let is_blocked = |m: &ChatMessage| moderation::is_message_hidden_in(m, &room, blocked);
    let new_ids = {
        let mut st = store.lock().map_err(|_| ComError::Cancelled)?;
        st.merge_remote(&room.id, poll.messages, &poll.receipts)?.new_message_ids
    };
    let new_visible = from_peer.iter().filter(|m| new_ids.contains(&m.id) && !is_blocked(m)).count();
    let (hidden, shown): (Vec<&ChatMessage>, Vec<&ChatMessage>) = from_peer.iter().partition(|m| is_blocked(m));
    let hidden_ids: Vec<String> = hidden.iter().map(|m| m.id.clone()).collect();
    relay.ack(&room.slug, &hidden_ids, DeliveryStatus::Delivered)?;
    let text_ids: Vec<String> = shown.iter().filter(|m| !m.has_file()).map(|m| m.id.clone()).collect();
    relay.ack(&room.slug, &text_ids, DeliveryStatus::Read)?;
    for fm in shown.iter().filter(|m| m.has_file()) {
        let fid = fm.file_id.clone().unwrap_or_default();
        let have = store
            .lock()
            .map_err(|_| ComError::Cancelled)?
            .message(&fm.id)
            .and_then(|m| m.local_file_path.clone())
            .is_some_and(|p| Path::new(&p).exists());
        if !have {
            let Ok(file) = relay.download_file(&room.slug, &fid) else { continue };
            let mut st = store.lock().map_err(|_| ComError::Cancelled)?;
            let path = st.save_downloaded_file(&file.data, &fid, fm.attachment_name.as_deref().unwrap_or("file"))?;
            st.set_local_file_path(&fm.id, &path)?;
        }
        relay.ack(&room.slug, std::slice::from_ref(&fm.id), DeliveryStatus::Read)?;
    }
    Ok(new_visible)
}

impl PaneApp for ComApp {
    fn app_id(&self) -> &'static str {
        "COM42"
    }

    fn screen(&mut self) -> Screen {
        let unread = self.st().total_unread();
        let missed = self.st().call_log().iter().filter(|e| e.is_missed()).count();
        let places: Vec<Row> = [
            (Place::Chats, "place:chats", t("Chats"), "chat", if unread > 0 { unread.to_string() } else { String::new() }),
            (Place::Calls, "place:calls", t("Calls"), "phone", if missed > 0 { missed.to_string() } else { String::new() }),
            (Place::Contacts, "place:contacts", t("Contacts"), "person", String::new()),
            (Place::Settings, "place:settings", t("Settings"), "settings", String::new()),
        ]
        .into_iter()
        .map(|(p, id, title, icon, trailing)| {
            let mut r = Row::new(id, title);
            r.icon = icon.into();
            r.selected = self.place == p;
            r.trailing = trailing;
            r
        })
        .collect();
        let profile = self.account.profile().clone();
        let me = if self.account.is_signed_in() {
            Block::Person {
                avatar: Avatar { initials: pane42::initials(&profile.display_name), color: pane42::avatar_color(&profile.display_name), online: true },
                title: profile.display_name.clone(),
                subtitle: profile.dncc_id.clone(),
                actions: vec![],
            }
        } else {
            Block::buttons(vec![Button::new("sign-in", t("Sign In")).with_icon("person").enabled(self.sign_in.is_none())])
        };
        let sidebar = Column {
            width: 220,
            blocks: vec![
                Block::buttons(vec![Button::primary("new-meeting", t("New Meeting"), "camera"), Button::new("join", t("Join…"))]),
                Block::List { id: "places".into(), rows: places, empty: String::new() },
            ],
            footer: vec![me],
        };
        let (title, list, detail, search) = match self.place {
            Place::Chats => {
                let room = self.current_room();
                (
                    room.as_ref().map(|r| r.title.clone()).unwrap_or_else(|| t("Chats")),
                    Column::new(300, vec![Block::List { id: "rooms".into(), rows: self.room_rows(), empty: t("No chats yet. Start a meeting or join one by link.") }]),
                    match &room {
                        Some(r) => Column::new(0, self.chat_blocks(r)),
                        None => Column::new(0, vec![Block::Empty {
                            icon: "chat".into(),
                            title: t("Calls and chats without installing anything"),
                            text: t("Start a meeting and share the link, or join one. Calls open in your browser."),
                            button: Some(Button::primary("new-meeting", t("New Meeting"), "camera")),
                        }]),
                    },
                    Some(TextInput::new("search", &self.query, t("Search chats"))),
                )
            }
            Place::Calls => (
                t("Calls"),
                Column::new(320, vec![Block::List { id: "calls".into(), rows: self.call_rows(), empty: t("No calls yet") }]),
                Column::new(0, vec![Block::Empty { icon: "phone".into(), title: t("Calls"), text: t("Choose a call to open its chat."), button: None }]),
                None,
            ),
            Place::Contacts => {
                let mut detail = Vec::new();
                if let Some(c) = self.contacts.selected() {
                    if !c.registered_user_id.is_empty() || !c.com42_slug.is_empty() {
                        detail.push(Block::buttons(vec![
                            Button::primary("contact-call", t("Call in COM42"), "camera"),
                            Button::new("contact-chat", t("Message")).with_icon("chat"),
                        ]));
                    }
                }
                detail.extend(self.contacts.detail_blocks());
                (t("Contacts"), Column::new(300, vec![self.contacts.list_block("contacts")]), Column::new(0, detail), Some(self.contacts.search_input()))
            }
            Place::Settings => (t("Settings"), Column::default(), Column::new(0, self.settings_blocks()), None),
        };
        let dialog = self.dialog().or_else(|| self.contacts.dialog());
        Screen {
            title: format!("{title} — COM42"),
            top: TopBar {
                title,
                subtitle: String::new(),
                nav: Vec::new(),
                search,
                segmented: None::<Segmented>,
                actions: vec![Button::icon("new-meeting", t("New Meeting"), "camera"), Button::icon("refresh", t("Refresh"), "refresh")],
            },
            menus: self.menus(),
            strip: Vec::new(),
            sidebar,
            list,
            detail,
            dialog,
            status: self.status.clone(),
            busy: self.sign_in.as_ref().map(|_| t("Waiting for sign-in in your browser…")),
        }
    }

    fn event(&mut self, event: Event) -> Vec<Effect> {
        if self.contacts.handles(&event) {
            let effects = self.contacts.event(event);
            // "Call" on a number has no phone line here; mail links go to the mail app.
            return effects.into_iter().filter(|e| !matches!(e, Effect::OpenUrl(u) if u.starts_with("tel:"))).collect();
        }
        match event {
            Event::Click(id) => self.click(&id),
            Event::Select { list, id } | Event::Activate { list, id } => {
                if list == "places" {
                    return self.click(&id);
                }
                if let Some(r) = id.strip_prefix("room:") {
                    let r = r.to_string();
                    self.open_room(&r);
                } else if let Some(r) = id.strip_prefix("call:") {
                    let r = r.to_string();
                    self.open_room(&r);
                } else if let Some(key) = id.strip_prefix("blocked:") {
                    let name = self.blocked.list().into_iter().find(|b| b.key() == key).map(|b| b.name).unwrap_or_default();
                    return vec![Effect::Confirm {
                        request: format!("unblock:{key}"),
                        title: tf("Unblock {name}?", &[("name", name)]),
                        text: t("They can write and call you again."),
                        ok: t("Unblock"),
                        cancel: t("Cancel"),
                        danger: false,
                    }];
                }
                Vec::new()
            }
            Event::Text { id, value } => {
                match id.as_str() {
                    "draft" => self.draft = value,
                    "search" => self.query = value,
                    "name" => self.name_field = value,
                    "join:link" => {
                        if let Some(Modal::Join { link, .. }) = self.modal.as_mut() {
                            *link = value;
                        }
                    }
                    "rename:title" => {
                        if let Some(Modal::Rename(t)) = self.modal.as_mut() {
                            *t = value;
                        }
                    }
                    "r:details" => {
                        if let Some(Modal::Report { details, .. }) = self.modal.as_mut() {
                            *details = value;
                        }
                    }
                    _ => {}
                }
                Vec::new()
            }
            Event::Submit(id) => match id.as_str() {
                "draft" => self.click("send"),
                "join:link" => self.click("join:go"),
                _ => Vec::new(),
            },
            Event::Segment { id, index } => {
                if let (Some(Modal::Report { reason, .. }), "r:reason") = (self.modal.as_mut(), id.as_str()) {
                    *reason = index;
                }
                Vec::new()
            }
            Event::Toggle { id, value } => {
                if let (Some(Modal::Report { also_block, .. }), "r:block") = (self.modal.as_mut(), id.as_str()) {
                    *also_block = value;
                }
                Vec::new()
            }
            Event::Link(url) => vec![Effect::OpenUrl(url)],
            Event::Picked { request, paths } => {
                if paths.is_empty() {
                    return Vec::new();
                }
                if request == "attach" {
                    return self.gate(Gated::File(paths));
                }
                if request == "import-chat" {
                    let r = std::fs::read_to_string(&paths[0]).map_err(|e| e.to_string()).and_then(|s| import_json(&s).map_err(|e| e.to_string()));
                    return match r.and_then(|a| self.st().import_archive(a).map_err(|e| e.to_string())) {
                        Ok(n) => vec![Effect::toast(tc("Imported %d message|Imported %d messages", n.max(0) as usize))],
                        Err(e) => vec![Effect::error(e)],
                    };
                }
                if let Some(kind) = request.strip_prefix("export:") {
                    return self.export(kind, &paths[0]);
                }
                if let Some(mid) = request.strip_prefix("file-save:") {
                    let src = self.st().message(mid).and_then(|m| m.local_file_path.clone());
                    if let Some(src) = src {
                        return match std::fs::copy(&src, &paths[0]) {
                            Ok(_) => vec![Effect::toast(t("Saved"))],
                            Err(e) => vec![Effect::error(e.to_string())],
                        };
                    }
                }
                Vec::new()
            }
            Event::Confirmed { request, ok } => {
                if !ok {
                    return Vec::new();
                }
                if let Some(r) = request.strip_prefix("delete-room:") {
                    let _ = self.st().delete_room(r);
                    self.room = None;
                    self.modal = None;
                } else if let Some(key) = request.strip_prefix("unblock:") {
                    let name = self.blocked.list().into_iter().find(|b| b.key() == key).map(|b| b.name).unwrap_or_default();
                    return self.unblock(key, &name);
                } else if let Some((action, member)) = request.strip_prefix("member-").and_then(|r| r.split_once(':')) {
                    if let Some(a) = RoomHostAction::parse(action) {
                        let member = member.to_string();
                        self.host_action(a, &member);
                    }
                } else if request == "delete-account" {
                    return self.start_sign_in(Some(dannie::KC_ACTION_DELETE_ACCOUNT));
                }
                Vec::new()
            }
            Event::Key(k) if k == "Escape" => {
                if self.modal.take().is_none() {
                    self.reply_to = None;
                }
                Vec::new()
            }
            Event::Dropped(paths) => {
                if self.room.is_some() && self.place == Place::Chats {
                    return self.gate(Gated::File(paths));
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn poll(&mut self) -> (bool, Vec<Effect>) {
        let mut effects = Vec::new();
        let mut changed = false;
        while let Ok(done) = self.rx.try_recv() {
            changed = true;
            match done {
                Done::Synced { room, error, new_from_others } => {
                    self.syncing = false;
                    self.status = match error {
                        Some(e) => tf("Can't reach the server: {error}", &[("error", e)]),
                        None => String::new(),
                    };
                    if let Some(r) = room.filter(|r| self.room.as_deref() == Some(r.as_str()) && self.place == Place::Chats) {
                        let _ = self.st().mark_read(&r);
                    } else if new_from_others > 0 {
                        effects.push(Effect::Notify { title: "COM42".into(), text: tc("%d new message|%d new messages", new_from_others) });
                    }
                }
                Done::Events(ev) => effects.extend(self.handle_events(ev)),
                Done::Sent { id, error } => {
                    self.in_flight = self.in_flight.saturating_sub(1);
                    if let Some(e) = error {
                        effects.push(Effect::error(tf("Not sent: {error}", &[("error", e)])));
                        let _ = id;
                    }
                }
                Done::Created { error } => {
                    self.in_flight = self.in_flight.saturating_sub(1);
                    if let Some(e) = error {
                        effects.push(Effect::error(e));
                    }
                }
                Done::CallPage { url, error } => {
                    self.in_flight = self.in_flight.saturating_sub(1);
                    if let Some(e) = error {
                        self.status = tf("Can't reach the server: {error}", &[("error", e)]);
                    }
                    effects.push(Effect::OpenUrl(url));
                }
                Done::Members { slug, result } => {
                    self.in_flight = self.in_flight.saturating_sub(1);
                    if self.members.as_ref().is_some_and(|(s, _)| *s == slug) {
                        self.members = Some((slug, match result {
                            Ok(m) => MembersView::Loaded(m),
                            Err(e) => MembersView::Failed(e),
                        }));
                    }
                }
                Done::HostAction { slug, text } => {
                    self.in_flight = self.in_flight.saturating_sub(1);
                    match text {
                        Ok(text) => effects.push(Effect::toast(text)),
                        Err(e) => effects.push(Effect::error(e)),
                    }
                    if self.current_room().is_some_and(|r| r.slug == slug) {
                        self.spawn_members();
                    }
                }
                Done::SignedIn(r) => effects.extend(self.signed_in(r)),
                Done::Refreshed(r) => {
                    self.refreshing = false;
                    // Tokens of an account signed out meanwhile are dropped.
                    match r {
                        Ok(tokens) if self.account.is_signed_in() => {
                            if let Err(e) = self.account.apply_tokens(tokens) {
                                self.status = e.to_string();
                            }
                        }
                        Ok(_) => {}
                        Err(e) => self.status = tf("Can't reach the server: {error}", &[("error", e)]),
                    }
                }
                Done::Presence(p) => {
                    self.in_flight = self.in_flight.saturating_sub(1);
                    self.online = moderation::visible_presence(&p, &self.blocked).into_iter().filter(|p| p.online).map(|p| p.user_id).collect();
                }
            }
        }
        if self.net.auto_poll {
            let due = |t: Option<Instant>, s: u64| t.is_none_or(|t| t.elapsed() >= Duration::from_secs(s));
            if due(self.last_poll, 3) && !self.syncing {
                // The open room every 3 s; every room every 15 s.
                let all = due(self.last_presence, 15);
                let room = if all { None } else { self.room.clone() };
                if room.is_some() || all {
                    self.spawn_sync(room);
                }
                if all {
                    self.spawn_presence();
                    self.last_presence = Some(Instant::now());
                }
            }
        }
        (changed, effects)
    }

    fn poll_interval_ms(&self) -> u32 {
        if self.busy() || self.sign_in.is_some() {
            200
        } else {
            1000
        }
    }

    fn open_args(&mut self, args: &[String]) -> Vec<Effect> {
        match args.iter().find(|a| links::parse_invite_slug(a).is_some() && (a.contains("://") || a.contains('/'))) {
            Some(link) => self.gate(Gated::Join(link.clone())),
            None => Vec::new(),
        }
    }

    fn close_request(&mut self) -> Option<Effect> {
        if let Some(c) = self.sign_in.take() {
            c.store(true, Ordering::Relaxed);
        }
        None
    }
}

#[cfg(test)]
mod tests;
#[cfg(all(test, not(windows)))]
mod ui_tests;
