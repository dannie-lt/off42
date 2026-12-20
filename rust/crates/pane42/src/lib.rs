//! The pane contract of the OFF42 communication apps on Windows and Linux.
//!
//! EML42 (mail), COM42 (calls and chats), CAL42 (calendar) and NOT42 (notes) are not document editors, so they do not
//! use the `suite42_app::App` document contract. Each app model implements [`PaneApp`]: it describes its whole window
//! as plain data ([`Screen`]: a top bar, a menu bar and up to three columns of [`Block`]s, plus an optional dialog)
//! and reacts to [`Event`]s with [`Effect`]s that only a host can perform (system browser, file choosers, clipboard).
//! The egui host (`egui42::pane`, Linux and the macOS shots harness) and the Win32 host (`win42::pane`) draw the same
//! description with the cross-platform design system (DESIGN.md, "Web kit and app layout"), so one model serves both
//! and its behaviour is tested without a window (`testing`).
//!
//! Every string in a `Screen` is already translated by the app (`suite42_app::localization::text`); hosts translate
//! only their own items (Appearance, Language, About, Quit).
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub mod testing;

/// Accent, soft container and on-soft text of one app (cross-platform kit tokens, design/android/gen.py `APPS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accent {
    pub accent: [u8; 3],
    pub soft: [u8; 3],
    pub on_soft: [u8; 3],
}

/// The kit accents of the four communication apps.
pub fn accent(app: &str) -> Accent {
    let (accent, soft, on_soft) = match app {
        "COM42" => ([0x5b, 0x53, 0xf0], [0xde, 0xdc, 0xfc], [0x21, 0x1c, 0x6b]),
        "CAL42" => ([0xe1, 0x1d, 0x48], [0xf9, 0xd2, 0xdb], [0x5c, 0x0a, 0x1c]),
        "NOT42" => ([0xd9, 0x77, 0x06], [0xf8, 0xe2, 0xc2], [0x5a, 0x31, 0x02]),
        _ => ([0x25, 0x63, 0xeb], [0xd7, 0xe3, 0xfc], [0x0c, 0x2a, 0x66]),
    };
    Accent { accent, soft, on_soft }
}

/// The four apps that use this contract, in suite order.
pub const APPS: [&str; 4] = ["EML42", "CAL42", "NOT42", "COM42"];

/// An app model drawn by a pane host.
pub trait PaneApp {
    /// Product name: "EML42", "COM42", "CAL42" or "NOT42" (selects the accent and the window icon).
    fn app_id(&self) -> &'static str;
    /// The whole window as it should look now. Called after every event and poll that reports a change.
    fn screen(&mut self) -> Screen;
    /// React to an interaction. Effects run in order on the host.
    fn event(&mut self, event: Event) -> Vec<Effect>;
    /// Collect results of background work (network sync, sign-in). Returns whether the screen changed and effects to
    /// run (for example a toast or an incoming-call dialog). Hosts call it every `poll_interval_ms`.
    fn poll(&mut self) -> (bool, Vec<Effect>) {
        (false, Vec::new())
    }
    fn poll_interval_ms(&self) -> u32 {
        250
    }
    /// Files or links given on the command line (an .eml, .ics, .vcf, .md file or a join link).
    fn open_args(&mut self, _args: &[String]) -> Vec<Effect> {
        Vec::new()
    }
    /// Whether closing the window should first ask (unsent draft, unsaved note); the host shows `Effect::Confirm` text.
    fn close_request(&mut self) -> Option<Effect> {
        None
    }
}

/// The whole window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Screen {
    /// Window title ("Inbox — EML42").
    pub title: String,
    pub top: TopBar,
    /// Menu bar menus, left to right. Hosts append View ▸ Appearance/Language and Help ▸ About themselves.
    pub menus: Vec<Menu>,
    /// Optional tool strip under the top bar (groups of icon buttons), like the editors' strip.
    pub strip: Vec<Vec<Button>>,
    /// Left column (folders, calendars, chats); empty means none.
    pub sidebar: Column,
    /// Middle column (message list, notes list); empty means none.
    pub list: Column,
    /// The main area.
    pub detail: Column,
    /// Modal dialog over the window.
    pub dialog: Option<Dialog>,
    /// Status line at the bottom right ("12 messages · 2 unread").
    pub status: String,
    /// A busy indicator in the top bar (sync in progress) with its tooltip.
    pub busy: Option<String>,
}

/// The slim top bar: app mark, title, search, a segmented switch and actions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TopBar {
    pub title: String,
    pub subtitle: String,
    /// Buttons right after the title (calendar: previous, next, Today).
    pub nav: Vec<Button>,
    pub search: Option<TextInput>,
    pub segmented: Option<Segmented>,
    /// Buttons at the right end (settings, account avatar, call by link).
    pub actions: Vec<Button>,
}

/// One column: blocks stacked top to bottom. `width` 0 lets the host choose; the detail column takes the rest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Column {
    pub width: u32,
    pub blocks: Vec<Block>,
    /// Blocks pinned to the bottom of the column (composer, footer buttons); they do not scroll.
    pub footer: Vec<Block>,
}

impl Column {
    pub fn new(width: u32, blocks: Vec<Block>) -> Self {
        Self { width, blocks, footer: Vec::new() }
    }
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty() && self.footer.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Menu {
    pub title: String,
    pub items: Vec<MenuItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MenuItem {
    /// Sent back as `Event::Click(id)`.
    pub id: String,
    pub label: String,
    /// Shortcut in portable form: "Ctrl+N", "Ctrl+Shift+R", "Delete", "F5". Hosts show and handle it.
    pub shortcut: String,
    pub enabled: bool,
    pub checked: bool,
    /// Draw a separator before this item.
    pub separator: bool,
}

impl MenuItem {
    pub fn new(id: &str, label: impl Into<String>) -> Self {
        Self { id: id.into(), label: label.into(), enabled: true, ..Default::default() }
    }
    pub fn shortcut(mut self, shortcut: &str) -> Self {
        self.shortcut = shortcut.into();
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
    pub fn separated(mut self) -> Self {
        self.separator = true;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ButtonStyle {
    /// Capsule on the app's soft container (one per area).
    Primary,
    /// Outlined capsule.
    #[default]
    Secondary,
    /// Text-only button.
    Plain,
    /// Icon button; the label is its tooltip and accessible name.
    Icon,
    /// Destructive (hang up, delete): red.
    Danger,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Button {
    pub id: String,
    pub label: String,
    /// Suite icon name (design/icons/suite-icons.json), empty for none.
    pub icon: String,
    pub style: ButtonStyle,
    pub enabled: bool,
    /// Pressed/active state (a chosen tool).
    pub on: bool,
}

impl Button {
    pub fn new(id: &str, label: impl Into<String>) -> Self {
        Self { id: id.into(), label: label.into(), enabled: true, ..Default::default() }
    }
    pub fn primary(id: &str, label: impl Into<String>, icon: &str) -> Self {
        Self { style: ButtonStyle::Primary, icon: icon.into(), ..Self::new(id, label) }
    }
    pub fn icon(id: &str, label: impl Into<String>, icon: &str) -> Self {
        Self { style: ButtonStyle::Icon, icon: icon.into(), ..Self::new(id, label) }
    }
    pub fn with_icon(mut self, icon: &str) -> Self {
        self.icon = icon.into();
        self
    }
    pub fn style(mut self, style: ButtonStyle) -> Self {
        self.style = style;
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }
}

/// A single-line or multi-line text input.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TextInput {
    pub id: String,
    pub value: String,
    pub placeholder: String,
}

impl TextInput {
    pub fn new(id: &str, value: impl Into<String>, placeholder: impl Into<String>) -> Self {
        Self { id: id.into(), value: value.into(), placeholder: placeholder.into() }
    }
}

/// Segmented control (Day | Week | Month).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Segmented {
    pub id: String,
    pub items: Vec<String>,
    pub selected: usize,
}

/// Initials on a coloured circle, or an app mark.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Avatar {
    pub initials: String,
    pub color: [u8; 3],
    /// A small presence dot (online) at the bottom right.
    pub online: bool,
}

/// One row of a list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub id: String,
    pub icon: String,
    pub avatar: Option<Avatar>,
    /// A small colour square before the title (calendar colours).
    pub swatch: Option<[u8; 3]>,
    pub title: String,
    /// Second line (subject).
    pub subtitle: String,
    /// Third, secondary line (preview).
    pub detail: String,
    /// Right-aligned text on the title line (time, count).
    pub trailing: String,
    /// Unread/important: bold title.
    pub bold: bool,
    pub selected: bool,
    /// A checkbox before the title (visible calendars); toggling sends `Event::Toggle { id, value }`.
    pub checked: Option<bool>,
    /// Small marks after the title, as suite icon names (attachment, flag).
    pub marks: Vec<String>,
}

impl Row {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self { id: id.into(), title: title.into(), ..Default::default() }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextStyle {
    #[default]
    Body,
    Secondary,
    Caption,
    Title,
    Mono,
    Error,
    /// Accent-coloured (online status).
    Accent,
}

/// Inline text run of a rich paragraph.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    /// Clicking sends `Event::Link(link)`: a URL, or an app link such as "note:Plan.md" or "tag:work".
    pub link: Option<String>,
}

impl Span {
    pub fn plain(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Default::default() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum ParagraphKind {
    #[default]
    Paragraph,
    Heading(u8),
    Bullet,
    Numbered(u32),
    /// A task line; clicking its box sends `Event::Task { id, index, checked }` with the block's id.
    Task { index: u32, checked: bool },
    Quote,
    Code,
    Rule,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Paragraph {
    pub kind: ParagraphKind,
    /// Nesting level of list items (0 = top).
    pub indent: u8,
    pub spans: Vec<Span>,
}

/// A file card (attachment).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    pub icon: String,
    pub title: String,
    pub subtitle: String,
    /// Buttons on the card (Open, Save As…).
    pub actions: Vec<Button>,
}

/// A form field.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub id: String,
    pub label: String,
    pub kind: FieldKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FieldKind {
    /// `secret` masks the value (an IMAP app password; never used for Dannie ID, which signs in in the browser).
    Text { value: String, placeholder: String, multiline: bool, secret: bool },
    Choice { options: Vec<String>, selected: usize },
    Toggle { value: bool },
    /// "YYYY-MM-DD".
    Date { value: String },
    /// "HH:MM".
    Time { value: String },
    /// Read-only text (hint under a group of fields).
    Note { text: String },
}

impl Field {
    pub fn text(id: &str, label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: FieldKind::Text { value: value.into(), placeholder: String::new(), multiline: false, secret: false },
        }
    }
    pub fn multiline(id: &str, label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: FieldKind::Text { value: value.into(), placeholder: String::new(), multiline: true, secret: false },
        }
    }
    pub fn secret(id: &str, label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: FieldKind::Text { value: value.into(), placeholder: String::new(), multiline: false, secret: true },
        }
    }
    pub fn choice(id: &str, label: impl Into<String>, options: Vec<String>, selected: usize) -> Self {
        Self { id: id.into(), label: label.into(), kind: FieldKind::Choice { options, selected } }
    }
    pub fn toggle(id: &str, label: impl Into<String>, value: bool) -> Self {
        Self { id: id.into(), label: label.into(), kind: FieldKind::Toggle { value } }
    }
    pub fn date(id: &str, label: impl Into<String>, value: impl Into<String>) -> Self {
        Self { id: id.into(), label: label.into(), kind: FieldKind::Date { value: value.into() } }
    }
    pub fn time(id: &str, label: impl Into<String>, value: impl Into<String>) -> Self {
        Self { id: id.into(), label: label.into(), kind: FieldKind::Time { value: value.into() } }
    }
    pub fn note(id: &str, text: impl Into<String>) -> Self {
        Self { id: id.into(), label: String::new(), kind: FieldKind::Note { text: text.into() } }
    }
    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        if let FieldKind::Text { placeholder, .. } = &mut self.kind {
            *placeholder = text.into();
        }
        self
    }
}

/// A chat bubble. Clicking it sends `Event::Click(id)` (an empty id makes it inert).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Bubble {
    pub id: String,
    /// Sent by this user: right-aligned on the soft container.
    pub mine: bool,
    pub author: String,
    pub text: String,
    pub time: String,
    /// Delivery state after the time ("Sent", "Read").
    pub status: String,
    pub reply_preview: String,
    pub reactions: Vec<String>,
    pub attachment: Option<Card>,
    /// A centred system line (missed call, member joined) instead of a bubble.
    pub system: bool,
}

/// One column header of a day or week view.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CalColumn {
    /// "YYYY-MM-DD" (sent back in calendar events).
    pub date: String,
    /// "Mon 14".
    pub label: String,
    pub today: bool,
    pub weekend: bool,
}

/// An event drawn in a calendar view.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CalItem {
    /// Clicking sends `Event::Click(id)`.
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub color: [u8; 3],
    /// Day/week: column index; month: cell index.
    pub column: u32,
    /// All-day banners: number of columns covered; timed events: 1.
    pub span: u32,
    /// Timed events: minutes from midnight; all-day items and month chips: 0.
    pub start_minute: u32,
    pub end_minute: u32,
    /// Side-by-side placement of overlapping timed events (lane of lanes); all-day rows use `lane` as the row.
    pub lane: u32,
    pub lanes: u32,
    pub selected: bool,
}

/// A month cell.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MonthCell {
    pub date: String,
    pub label: String,
    pub in_month: bool,
    pub today: bool,
    pub selected: bool,
    /// Events not shown for lack of room ("+2").
    pub more: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CalMode {
    Day,
    #[default]
    Week,
    Month,
}

/// Day, week or month view. Clicking an empty slot sends `Event::CalSlot`; dragging a timed event sends
/// `Event::CalMove`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CalendarView {
    pub id: String,
    pub mode: CalMode,
    /// Day and week columns.
    pub columns: Vec<CalColumn>,
    pub all_day: Vec<CalItem>,
    pub timed: Vec<CalItem>,
    /// First and last hour drawn (scrolling shows the rest of 0..24).
    pub first_hour: u32,
    pub last_hour: u32,
    /// "Now" line: column and minute.
    pub now: Option<(u32, u32)>,
    /// Hour labels ("09:00" or "9 AM"), 24 entries.
    pub hour_labels: Vec<String>,
    /// Month: weekday names (7) and cells (rows of 7).
    pub weekdays: Vec<String>,
    pub cells: Vec<MonthCell>,
    /// Month chips (`column` = cell index).
    pub chips: Vec<CalItem>,
}

/// Small month navigator (CAL42 sidebar).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MiniMonth {
    pub id: String,
    pub title: String,
    pub weekdays: Vec<String>,
    /// 42 cells; clicking sends `Event::Click("<id>:<date>")`.
    pub cells: Vec<MonthCell>,
    pub prev: Button,
    pub next: Button,
}

/// A card on a NOT42 wall, in wall coordinates (points).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WallCard {
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub title: String,
    pub body: Vec<Paragraph>,
    pub color: [u8; 3],
    pub selected: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WallGroup {
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub title: String,
    pub color: [u8; 3],
}

/// NOT42's wall: cards, groups and connections on a dotted board. Click sends `Event::Click(card id)`, double click
/// `Event::Activate { list: id, id: card }`, dragging `Event::CardMove`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WallView {
    pub id: String,
    pub cards: Vec<WallCard>,
    pub groups: Vec<WallGroup>,
    pub connections: Vec<(String, String)>,
    pub zoom: f32,
}

/// One block of a column or dialog.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Block {
    Heading { text: String, level: u8 },
    Text { text: String, style: TextStyle },
    /// Section label in small caps style ("CALENDARS").
    Label { text: String },
    Rich { id: String, paragraphs: Vec<Paragraph> },
    /// Avatar, name and a line under it, with buttons at the right (message or chat header).
    Person { avatar: Avatar, title: String, subtitle: String, actions: Vec<Button> },
    Buttons { buttons: Vec<Button> },
    /// Filter chips; choosing sends `Event::Click(chip id)`.
    Chips { chips: Vec<Button> },
    /// Underline tabs; choosing sends `Event::Segment { id, index }`.
    Tabs(Segmented),
    List { id: String, rows: Vec<Row>, empty: String },
    Cards { cards: Vec<Card> },
    Form { id: String, fields: Vec<Field> },
    /// A large text editor (note body, message body). Changes send `Event::Text`.
    Editor { input: TextInput, rows: u32, mono: bool },
    /// A single-line input with a send-style action; Enter sends `Event::Submit(id)`.
    Input { input: TextInput, buttons: Vec<Button> },
    Chat { id: String, bubbles: Vec<Bubble> },
    Calendar(CalendarView),
    MiniMonth(MiniMonth),
    Wall(WallView),
    /// Empty state: icon, title, text and an optional action.
    Empty { icon: String, title: String, text: String, button: Option<Button> },
    Divider,
}

impl Block {
    pub fn text(text: impl Into<String>) -> Self {
        Block::Text { text: text.into(), style: TextStyle::Body }
    }
    pub fn secondary(text: impl Into<String>) -> Self {
        Block::Text { text: text.into(), style: TextStyle::Secondary }
    }
    pub fn heading(text: impl Into<String>, level: u8) -> Self {
        Block::Heading { text: text.into(), level }
    }
    pub fn label(text: impl Into<String>) -> Self {
        Block::Label { text: text.into() }
    }
    pub fn buttons(buttons: Vec<Button>) -> Self {
        Block::Buttons { buttons }
    }
}

/// A modal dialog: blocks and buttons. `Escape` or the close box sends `Event::Click("<id>:cancel")`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Dialog {
    pub id: String,
    pub title: String,
    pub blocks: Vec<Block>,
    pub buttons: Vec<Button>,
    /// Width in points (0: host default, about 480).
    pub width: u32,
}

/// What the person did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Event {
    /// A button, menu item, chip, card or calendar item.
    Click(String),
    /// A list row was chosen (single click / arrow keys).
    Select { list: String, id: String },
    /// A row or wall card was opened (double click / Enter).
    Activate { list: String, id: String },
    /// Text of an input, editor or form text field changed (the whole new value).
    Text { id: String, value: String },
    /// Enter in a single-line input or the search field.
    Submit(String),
    /// A toggle field or row checkbox.
    Toggle { id: String, value: bool },
    /// A choice field, segmented control or tabs.
    Segment { id: String, index: usize },
    /// A date or time field ("YYYY-MM-DD" / "HH:MM").
    Value { id: String, value: String },
    /// A task box in a rich block.
    Task { id: String, index: u32, checked: bool },
    /// A link span.
    Link(String),
    /// Empty calendar slot: date and minute (None for the all-day row or a month cell).
    CalSlot { id: String, date: String, minute: Option<u32> },
    /// A timed event dragged to another date/minute.
    CalMove { id: String, item: String, date: String, minute: u32 },
    /// A wall card dragged to x/y (wall points).
    CardMove { id: String, card: String, x: f32, y: f32 },
    /// Answer to `Effect::PickOpen`/`PickSave`/`PickFolder`: chosen paths, empty when cancelled.
    Picked { request: String, paths: Vec<PathBuf> },
    /// Answer to `Effect::Confirm`.
    Confirmed { request: String, ok: bool },
    /// A key not bound to a menu item: "Escape", "Delete", "Up", "Down".
    Key(String),
    /// Files dropped on the window.
    Dropped(Vec<PathBuf>),
}

/// A file type for a chooser: name and extensions without dots.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

impl FileFilter {
    pub fn new(name: impl Into<String>, extensions: &[&str]) -> Self {
        Self { name: name.into(), extensions: extensions.iter().map(|e| e.to_string()).collect() }
    }
}

/// What the host should do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Effect {
    /// Open in the system browser (sign-in, call page, links in mail).
    OpenUrl(String),
    /// Open a file with its default application (an attachment).
    OpenPath(PathBuf),
    PickOpen { request: String, title: String, filters: Vec<FileFilter>, multiple: bool },
    PickSave { request: String, title: String, name: String, filters: Vec<FileFilter> },
    PickFolder { request: String, title: String },
    /// Snackbar message.
    Toast { text: String, error: bool },
    CopyText(String),
    /// Ask before an action; the answer comes back as `Event::Confirmed`.
    Confirm { request: String, title: String, text: String, ok: String, cancel: String, danger: bool },
    /// Desktop notification (new mail, incoming call) when the window is not focused; hosts may show a toast instead.
    Notify { title: String, text: String },
    /// Close the window.
    Quit,
}

impl Effect {
    pub fn toast(text: impl Into<String>) -> Self {
        Effect::Toast { text: text.into(), error: false }
    }
    pub fn error(text: impl Into<String>) -> Self {
        Effect::Toast { text: text.into(), error: true }
    }
}

/// Initials of a name for an avatar ("Irina Sokolova" → "IS", "anna@x.org" → "A").
pub fn initials(name: &str) -> String {
    let name = name.trim();
    let base = name.split('@').next().unwrap_or(name);
    let words: Vec<&str> = base.split(|c: char| c.is_whitespace() || c == '.' || c == '_').filter(|w| !w.is_empty()).collect();
    let mut out = String::new();
    for word in words.iter().take(2) {
        if let Some(c) = word.chars().next() {
            out.extend(c.to_uppercase());
        }
    }
    if out.is_empty() {
        out.push('?');
    }
    out
}

/// A stable avatar colour for a name or address.
pub fn avatar_color(key: &str) -> [u8; 3] {
    const COLORS: [[u8; 3]; 8] = [
        [0xc2, 0x18, 0x5b],
        [0x18, 0x80, 0x38],
        [0x6a, 0x2b, 0xd9],
        [0x16, 0x59, 0xd6],
        [0xe5, 0x67, 0x1a],
        [0x0f, 0x7c, 0x86],
        [0x5b, 0x53, 0xf0],
        [0x8d, 0x6e, 0x63],
    ];
    let hash = key.to_lowercase().bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ u32::from(b));
    COLORS[(hash % COLORS.len() as u32) as usize]
}

/// Parse "#RRGGBB" into RGB (falls back to grey).
pub fn hex_color(hex: &str) -> [u8; 3] {
    let h = hex.trim().trim_start_matches('#');
    if h.len() == 6 {
        if let Ok(v) = u32::from_str_radix(h, 16) {
            return [(v >> 16) as u8, (v >> 8) as u8, v as u8];
        }
    }
    [0x8e, 0x8e, 0x93]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_and_colours_are_stable() {
        assert_eq!(initials("Irina Sokolova"), "IS");
        assert_eq!(initials("anna@example.org"), "A");
        assert_eq!(initials("  "), "?");
        assert_eq!(avatar_color("A@x"), avatar_color("a@x"));
        assert_eq!(hex_color("#E11D48"), [0xe1, 0x1d, 0x48]);
        assert_eq!(accent("NOT42").accent, [0xd9, 0x77, 0x06]);
    }

}
