//! NOT42, the OFF42 notes on Windows and Linux: a `pane42::PaneApp` over `not42-core`.
//!
//! Markdown notes on walls (cards, groups, connections), a list view, an editor with a live preview (tasks, wiki
//! links, tags), pins, tints and kinds, a restorable trash, import (Markdown, text, Evernote, zip, folders), export
//! (Markdown, text, HTML, wall archive) and a two-way sync with any folder. The notes folder is the Apple layout in
//! `<local data>/NOT42` (`Notes/*.md`, `Notes/.not42-meta.json`, `Files/`), or `$OFF42_DATA_DIR/NOT42`.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use not42_core::blocks::{Block as NoteBlock, BlockKind};
use not42_core::model::{NoteFilter, NoteInfo, NoteKind, SortOrder, Tint};
use not42_core::store::{ExportFormat, NewNote, NotesStore, WelcomeTexts};
use not42_core::sync::SyncState;
use not42_core::model::Labels;
use pane42::{
    Block, Button, ButtonStyle, Column, Dialog, Effect, Event, Field, FileFilter, Menu, MenuItem, PaneApp, Paragraph,
    ParagraphKind, Row, Screen, Segmented, Span, TextInput, TopBar, WallCard, WallGroup, WallView,
};
use serde::{Deserialize, Serialize};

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

/// `$OFF42_DATA_DIR/NOT42`, else `<local data>/NOT42`.
pub fn data_dir() -> Option<PathBuf> {
    let base = std::env::var_os("OFF42_DATA_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(suite42_app::storage::local_data)?;
    Some(base.join("NOT42"))
}

/// Card fill of a tint (the Mac's card and sticky fills over white).
pub fn tint_color(tint: Tint, kind: NoteKind) -> [u8; 3] {
    match (tint, kind) {
        (Tint::None, NoteKind::Sticky) => [0xFF, 0xF2, 0xAD],
        (Tint::None, _) => [0xFF, 0xFF, 0xFF],
        (Tint::Amber, _) => [0xFF, 0xE8, 0x85],
        (Tint::Mint, _) => [0xA8, 0xF0, 0xCC],
        (Tint::Sky, _) => [0xB3, 0xDE, 0xFF],
        (Tint::Lavender, _) => [0xD6, 0xC2, 0xFF],
        (Tint::Rose, _) => [0xFF, 0xC2, 0xD1],
    }
}

fn tint_name(tint: Tint) -> String {
    t(match tint {
        Tint::None => "No Colour",
        Tint::Amber => "Amber",
        Tint::Mint => "Mint",
        Tint::Sky => "Sky",
        Tint::Lavender => "Lavender",
        Tint::Rose => "Rose",
    })
}

fn kind_name(kind: NoteKind) -> String {
    t(match kind {
        NoteKind::Note => "Note",
        NoteKind::Checklist => "Checklist",
        NoteKind::Sticky => "Sticky",
        NoteKind::Link => "Link",
        NoteKind::File => "File",
    })
}

/// Markdown blocks → pane paragraphs. Wiki links become `note:<target>`, tags `tag:<name>`.
pub fn paragraphs(blocks: &[NoteBlock]) -> Vec<Paragraph> {
    blocks
        .iter()
        .map(|b| {
            let kind = match b.kind {
                BlockKind::Heading => ParagraphKind::Heading(b.level.clamp(1, 6) as u8),
                BlockKind::Paragraph => ParagraphKind::Paragraph,
                BlockKind::ListItem if b.ordered => ParagraphKind::Numbered(b.number.max(0) as u32),
                BlockKind::ListItem => ParagraphKind::Bullet,
                BlockKind::Task => ParagraphKind::Task { index: b.task_index.max(0) as u32, checked: b.checked },
                BlockKind::Quote => ParagraphKind::Quote,
                BlockKind::Code => ParagraphKind::Code,
                BlockKind::Rule => ParagraphKind::Rule,
            };
            let indent = if matches!(b.kind, BlockKind::ListItem | BlockKind::Task) { b.level.clamp(0, 8) as u8 } else { 0 };
            let spans = if b.kind == BlockKind::Code {
                vec![Span::plain(b.code.clone())]
            } else {
                b.spans
                    .iter()
                    .map(|s| Span {
                        text: s.text.clone(),
                        bold: s.bold,
                        italic: s.italic,
                        strike: s.strike,
                        code: s.code,
                        link: if s.wiki {
                            Some(format!("note:{}", s.link))
                        } else if s.tag {
                            Some(format!("tag:{}", s.text.trim_start_matches('#')))
                        } else if s.link.is_empty() {
                            None
                        } else {
                            Some(s.link.clone())
                        },
                    })
                    .collect()
            };
            Paragraph { kind, indent, spans }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum View {
    #[default]
    Wall,
    List,
    Trash,
}

/// Window settings kept beside the notes (`not42-desktop.json`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Settings {
    view: View,
    wall: String,
    sync_folder: Option<PathBuf>,
    sync_state: SyncState,
}

#[derive(Clone, Debug, PartialEq)]
enum Modal {
    /// Rename a wall (`Some(id)`) or create one (`None`).
    Wall { id: Option<String>, title: String },
    Group { id: String, title: String },
    Rename { name: String, title: String },
    Link { name: String, url: String },
}

/// The NOT42 window model.
pub struct NotApp {
    store: NotesStore,
    root: Option<PathBuf>,
    settings: Settings,
    query: String,
    tag: String,
    selected: Option<String>,
    /// The note open in the editor and its unsaved text.
    open: Option<String>,
    text: String,
    dirty_since: Option<Instant>,
    preview: bool,
    connect_from: Option<String>,
    selected_group: Option<String>,
    modal: Option<Modal>,
    last_rescan: Instant,
}

const SAVE_DELAY: Duration = Duration::from_millis(600);

impl NotApp {
    /// Opens the user's notes (see [`data_dir`]); an empty folder gets the welcome wall, as on the Mac.
    pub fn open_default() -> Result<NotApp, String> {
        let dir = data_dir().ok_or("No data folder")?;
        Self::open(&dir)
    }

    /// Opens the notes in the Apple layout under `root`.
    pub fn open(root: &Path) -> Result<NotApp, String> {
        suite42_app::localization::prefer_app_catalogs(&["not42"]);
        std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let store = NotesStore::open_root(root).map_err(|e| e.to_string())?;
        let settings = std::fs::read(root.join("not42-desktop.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Ok(Self::with_store(store, Some(root.to_path_buf()), settings))
    }

    /// A store already opened (tests use `NotesStore::in_memory`).
    pub fn from_store(store: NotesStore) -> NotApp {
        Self::with_store(store, None, Settings::default())
    }

    fn with_store(mut store: NotesStore, root: Option<PathBuf>, mut settings: Settings) -> NotApp {
        store.set_labels(Labels {
            my_wall: t("My Wall"),
            see: t("See"),
            new_note: t("New Note"),
            new_group: t("New Group"),
            first_task: t("First task"),
            second_task: t("Second task"),
        });
        if store.count() == 0 && store.trash().is_empty() {
            let texts = WelcomeTexts {
                group: t("Getting Started"),
                try_title: t("Try NOT42"),
                try_body: format!(
                    "- [x] {}\n- [ ] {}\n- [ ] {}\n- [ ] {} #off42",
                    t("Open the wall"),
                    t("Double-click a card to edit it"),
                    t("Select a card, press Connect, then click another card"),
                    t("Press Ctrl+G to group the selected card")
                ),
                ideas_title: t("Ideas"),
                ideas_body: format!("{} #ideas", t("Drop any file onto the wall: PDFs, photos, videos, archives.")),
                link_body: format!("{} #off42", t("Calls without installing anything, right in the browser.")),
            };
            let _ = store.seed_welcome(&texts);
        }
        if !store.walls().iter().any(|w| w.id == settings.wall) {
            settings.wall = store.default_wall_id();
        }
        NotApp {
            store,
            root,
            settings,
            query: String::new(),
            tag: String::new(),
            selected: None,
            open: None,
            text: String::new(),
            dirty_since: None,
            preview: false,
            connect_from: None,
            selected_group: None,
            modal: None,
            last_rescan: Instant::now(),
        }
    }

    pub fn store(&self) -> &NotesStore {
        &self.store
    }

    pub fn view(&self) -> View {
        self.settings.view
    }

    pub fn open_note(&self) -> Option<&str> {
        self.open.as_deref()
    }

    fn save_settings(&self) {
        if let (Some(root), Ok(json)) = (&self.root, serde_json::to_vec_pretty(&self.settings)) {
            let _ = std::fs::write(root.join("not42-desktop.json"), json);
        }
    }

    /// Writes the editor's text when it changed.
    pub fn flush(&mut self) -> Vec<Effect> {
        let (Some(name), Some(_)) = (self.open.clone(), self.dirty_since.take()) else { return Vec::new() };
        match self.store.write(&name, &self.text) {
            Ok(_) => Vec::new(),
            Err(e) => vec![Effect::error(e.to_string())],
        }
    }

    fn open_editor(&mut self, name: &str) -> Vec<Effect> {
        let mut effects = self.flush();
        match self.store.read(name) {
            Ok(text) => {
                self.text = text;
                self.open = Some(name.into());
                self.selected = Some(name.into());
                self.preview = false;
            }
            Err(e) => effects.push(Effect::error(e.to_string())),
        }
        effects
    }

    fn close_editor(&mut self) -> Vec<Effect> {
        let effects = self.flush();
        self.open = None;
        effects
    }

    fn wall_title(&self, id: &str) -> String {
        self.store.walls().into_iter().find(|w| w.id == id).map(|w| w.title).unwrap_or_default()
    }

    fn filter(&self) -> NoteFilter {
        NoteFilter {
            wall_id: if self.tag.is_empty() && self.query.is_empty() { self.settings.wall.clone() } else { String::new() },
            tag: self.tag.clone(),
            kind: None,
            search: self.query.trim().to_string(),
            sort: SortOrder::ModifiedNewest,
            pinned_first: true,
        }
    }

    fn note_row(&self, n: &NoteInfo) -> Row {
        let mut r = Row::new(format!("note:{}", n.file_name), if n.title.is_empty() { t("Untitled") } else { n.title.clone() });
        r.subtitle = n.excerpt.clone();
        r.trailing = modified_label(n.modified_ms);
        r.swatch = (n.tint != Tint::None).then(|| tint_color(n.tint, n.kind));
        r.selected = self.selected.as_deref() == Some(n.file_name.as_str());
        if n.pinned {
            r.marks.push("pin".into());
        }
        if n.open_tasks + n.done_tasks > 0 {
            r.detail = format!("{}/{}", n.done_tasks, n.open_tasks + n.done_tasks);
        }
        r
    }

    fn sidebar(&self) -> Column {
        let mut walls: Vec<Row> = self
            .store
            .walls()
            .into_iter()
            .map(|w| {
                let mut r = Row::new(format!("wall:{}", w.id), w.title.clone());
                r.icon = "grid".into();
                r.selected = self.settings.view != View::Trash && self.tag.is_empty() && w.id == self.settings.wall;
                r.trailing = self.store.list(&NoteFilter { wall_id: w.id.clone(), ..Default::default() }).len().to_string();
                r
            })
            .collect();
        let mut trash = Row::new("trash", t("Trash"));
        trash.icon = "trash".into();
        trash.selected = self.settings.view == View::Trash;
        trash.trailing = match self.store.trash().len() {
            0 => String::new(),
            n => n.to_string(),
        };
        walls.push(trash);
        let mut blocks = vec![
            Block::buttons(vec![Button::primary("new-note", t("New Note"), "plus")]),
            Block::label(t("Walls")),
            Block::List { id: "walls".into(), rows: walls, empty: String::new() },
        ];
        let tags = self.store.tags();
        if !tags.is_empty() {
            blocks.push(Block::label(t("Tags")));
            blocks.push(Block::Chips {
                chips: tags
                    .into_iter()
                    .take(30)
                    .map(|tag| Button::new(&format!("tag:{tag}"), format!("#{tag}")).on(tag == self.tag))
                    .collect(),
            });
        }
        Column {
            width: 232,
            blocks,
            footer: vec![Block::buttons(vec![Button::new("new-wall", t("New Wall…")).with_icon("plus")])],
        }
    }

    fn wall_view(&self) -> Block {
        let Ok(board) = self.store.wall_board(&self.settings.wall) else {
            return Block::Empty { icon: "grid".into(), title: t("No wall"), text: String::new(), button: None };
        };
        let cards = board
            .cards
            .iter()
            .map(|c| {
                let body = self
                    .store
                    .blocks(&c.file_name)
                    .map(|b| {
                        let mut p = paragraphs(&b);
                        // The title is drawn by the card.
                        if matches!(p.first(), Some(Paragraph { kind: ParagraphKind::Heading(_), .. })) {
                            p.remove(0);
                        }
                        p.truncate(8);
                        p
                    })
                    .unwrap_or_default();
                WallCard {
                    id: c.file_name.clone(),
                    x: c.x as f32,
                    y: c.y as f32,
                    w: c.width as f32,
                    h: c.height as f32,
                    title: c.title.clone(),
                    body,
                    color: tint_color(c.tint, c.kind),
                    selected: self.selected.as_deref() == Some(c.file_name.as_str())
                        || self.connect_from.as_deref() == Some(c.file_name.as_str()),
                }
            })
            .collect();
        let groups = board
            .groups
            .iter()
            .map(|g| WallGroup {
                id: format!("group:{}", g.id),
                x: g.x as f32,
                y: g.y as f32,
                w: g.width as f32,
                h: g.height as f32,
                title: g.title.clone(),
                color: if g.tint == Tint::None { [0xE5, 0xE7, 0xEB] } else { tint_color(g.tint, NoteKind::Note) },
            })
            .collect();
        Block::Wall(WallView {
            id: "wall".into(),
            cards,
            groups,
            connections: board.connections.iter().map(|c| (c.from.clone(), c.to.clone())).collect(),
            zoom: 1.0,
        })
    }

    fn editor(&self, name: &str) -> Vec<Block> {
        let info = self.store.note(name);
        let mut blocks = vec![Block::Tabs(Segmented {
            id: "editor-mode".into(),
            items: vec![t("Edit"), t("Preview")],
            selected: usize::from(self.preview),
        })];
        if self.preview {
            let parsed = not42_core::blocks::parse_blocks(&self.text);
            blocks.push(Block::Rich { id: "preview".into(), paragraphs: paragraphs(&parsed) });
        } else {
            blocks.push(Block::Editor { input: TextInput::new("text", &self.text, t("Write in Markdown…")), rows: 22, mono: false });
        }
        if let Some(info) = &info {
            if !info.link_url.is_empty() {
                blocks.push(Block::buttons(vec![Button::new("open-link", t("Open Link")).with_icon("link")]));
            }
            if info.attachment.is_some() {
                blocks.push(Block::buttons(vec![Button::new("open-file", t("Open File")).with_icon("file")]));
            }
        }
        let backlinks = self.store.backlinks(name).unwrap_or_default();
        if !backlinks.is_empty() {
            blocks.push(Block::label(t("Linked from")));
            blocks.push(Block::List {
                id: "backlinks".into(),
                rows: backlinks.iter().map(|n| Row::new(format!("note:{}", n.file_name), n.title.clone())).collect(),
                empty: String::new(),
            });
        }
        blocks
    }

    fn trash_blocks(&self) -> Vec<Block> {
        let rows = self
            .store
            .trash()
            .into_iter()
            .map(|n| {
                let mut r = Row::new(format!("trashed:{}", n.trash_name), if n.title.is_empty() { n.original_name.clone() } else { n.title.clone() });
                r.subtitle = n.original_name.clone();
                r.trailing = modified_label(n.deleted_ms);
                r.selected = self.selected.as_deref() == Some(n.trash_name.as_str());
                r
            })
            .collect();
        let sel = self.selected.as_ref().is_some_and(|s| self.store.trash().iter().any(|n| &n.trash_name == s));
        vec![
            Block::heading(t("Trash"), 2),
            Block::buttons(vec![
                Button::new("restore", t("Restore")).enabled(sel),
                Button::new("delete-forever", t("Delete Permanently")).enabled(sel).style(ButtonStyle::Danger),
                Button::new("empty-trash", t("Empty Trash")).style(ButtonStyle::Danger),
            ]),
            Block::List { id: "trash".into(), rows, empty: t("Trash is empty") },
        ]
    }

    fn menus(&self) -> Vec<Menu> {
        let note = self.selected.clone().filter(|s| self.store.note(s).is_some());
        let has = note.is_some();
        let info = note.as_deref().and_then(|n| self.store.note(n));
        let mut file = vec![
            MenuItem::new("new-note", t("New Note")).shortcut("Ctrl+N"),
            MenuItem::new("new-sticky", t("New Sticky")),
            MenuItem::new("new-checklist", t("New Checklist")),
            MenuItem::new("new-link", t("New Link…")),
            MenuItem::new("new-wall", t("New Wall…")).separated(),
            MenuItem::new("import", t("Import…")).shortcut("Ctrl+O").separated(),
            MenuItem::new("import-folder", t("Import Folder…")),
            MenuItem::new("attach", t("Add File to Wall…")),
            MenuItem::new("export-md", t("Export as Markdown…")).enabled(has).separated(),
            MenuItem::new("export-txt", t("Export as Text…")).enabled(has),
            MenuItem::new("export-html", t("Export as HTML…")).enabled(has),
            MenuItem::new("export-wall", t("Export Wall…")),
            MenuItem::new("export-all", t("Export All Notes…")),
            MenuItem::new("sync", t("Sync with Folder…")).separated(),
        ];
        if self.settings.sync_folder.is_some() {
            file.push(MenuItem::new("sync-now", t("Sync Now")).shortcut("F5"));
            file.push(MenuItem::new("sync-stop", t("Stop Syncing")));
        }
        file.push(MenuItem::new("close-note", t("Close Note")).shortcut("Ctrl+W").enabled(self.open.is_some()).separated());
        file.push(MenuItem::new("quit", t("Quit")).shortcut("Ctrl+Q"));
        let mut note_menu = vec![
            MenuItem::new("open-note", t("Open")).enabled(has),
            MenuItem::new("rename", t("Rename…")).enabled(has),
            MenuItem::new("pin", t("Pin")).checked(info.as_ref().is_some_and(|i| i.pinned)).enabled(has),
            MenuItem::new("connect", t("Connect To…")).enabled(has && self.settings.view == View::Wall),
            MenuItem::new("group", t("Group")).shortcut("Ctrl+G").enabled(self.settings.view == View::Wall),
            MenuItem::new("delete", t("Move to Trash")).shortcut("Delete").enabled(has).separated(),
        ];
        for tint in Tint::ALL {
            note_menu.push(
                MenuItem::new(&format!("tint:{}", tint.as_str()), tint_name(tint))
                    .checked(info.as_ref().is_some_and(|i| i.tint == tint))
                    .enabled(has),
            );
        }
        if let Some(first) = note_menu.iter_mut().find(|m| m.id == "tint:none") {
            first.separator = true;
        }
        for kind in [NoteKind::Note, NoteKind::Checklist, NoteKind::Sticky] {
            note_menu.push(
                MenuItem::new(&format!("kind:{}", kind.as_str()), kind_name(kind))
                    .checked(info.as_ref().is_some_and(|i| i.kind == kind))
                    .enabled(has),
            );
        }
        if let Some(first) = note_menu.iter_mut().find(|m| m.id == "kind:note") {
            first.separator = true;
        }
        let walls = self.store.walls();
        for (i, w) in walls.iter().enumerate() {
            let mut item = MenuItem::new(&format!("move:{}", w.id), tf("Move to “{wall}”", &[("wall", w.title.clone())]))
                .enabled(has && note.as_deref().is_some_and(|n| self.store.wall_of(n) != w.id));
            item.separator = i == 0;
            note_menu.push(item);
        }
        let wall_menu = vec![
            MenuItem::new("rename-wall", t("Rename Wall…")),
            MenuItem::new("arrange", t("Arrange Cards")),
            MenuItem::new("delete-wall", t("Delete Wall")).enabled(walls.len() > 1),
            MenuItem::new("rename-group", t("Rename Group…")).enabled(self.selected_group.is_some()).separated(),
            MenuItem::new("delete-group", t("Ungroup")).enabled(self.selected_group.is_some()),
        ];
        let view = vec![
            MenuItem::new("view:wall", t("Wall")).shortcut("Ctrl+1").checked(self.settings.view == View::Wall),
            MenuItem::new("view:list", t("List")).shortcut("Ctrl+2").checked(self.settings.view == View::List),
            MenuItem::new("trash", t("Trash")).checked(self.settings.view == View::Trash),
            MenuItem::new("empty-trash", t("Empty Trash…")).enabled(!self.store.trash().is_empty()),
            MenuItem::new("toggle-preview", t("Preview")).shortcut("Ctrl+E").checked(self.preview).enabled(self.open.is_some()).separated(),
        ];
        vec![
            Menu { title: t("File"), items: file },
            Menu { title: t("Note"), items: note_menu },
            Menu { title: t("Wall"), items: wall_menu },
            Menu { title: t("View"), items: view },
        ]
    }

    fn dialog(&self) -> Option<Dialog> {
        let (id, title, field, ok) = match self.modal.as_ref()? {
            Modal::Wall { id, title } => (
                "wall-dialog",
                if id.is_some() { t("Rename Wall") } else { t("New Wall") },
                Field::text("dlg:text", t("Name"), title),
                t("Save"),
            ),
            Modal::Group { title, .. } => ("group-dialog", t("Rename Group"), Field::text("dlg:text", t("Name"), title), t("Save")),
            Modal::Rename { title, .. } => ("rename-dialog", t("Rename Note"), Field::text("dlg:text", t("Title"), title), t("Rename")),
            Modal::Link { url, .. } => ("link-dialog", t("New Link"), Field::text("dlg:text", t("Address"), url).placeholder("https://"), t("Add")),
        };
        Some(Dialog {
            id: id.into(),
            title,
            blocks: vec![Block::Form { id: "dlg".into(), fields: vec![field] }],
            buttons: vec![Button::new(&format!("{id}:cancel"), t("Cancel")), Button::primary("dlg:ok", ok, "")],
            width: 420,
        })
    }

    fn dialog_ok(&mut self) -> Vec<Effect> {
        let Some(modal) = self.modal.take() else { return Vec::new() };
        let result = match modal {
            Modal::Wall { id: Some(id), title } => self.store.rename_wall(&id, title.trim()).map(|_| ()),
            Modal::Wall { id: None, title } => self.store.create_wall(title.trim()).map(|w| {
                self.settings.wall = w.id;
                self.settings.view = View::Wall;
            }),
            Modal::Group { id, title } => self.store.rename_group(&id, title.trim()).map(|_| ()),
            Modal::Rename { name, title } => self.store.set_title(&name, title.trim()).map(|n| {
                if self.open.as_deref() == Some(name.as_str()) {
                    self.text = self.store.read(&name).unwrap_or_default();
                }
                let _ = n;
            }),
            Modal::Link { url, .. } => {
                let url = url.trim().to_string();
                let title = url.split('/').nth(2).unwrap_or(&url).to_string();
                self.store
                    .create_note(NewNote {
                        title,
                        body: Some(url.clone()),
                        kind: NoteKind::Link,
                        link_url: url,
                        wall_id: self.settings.wall.clone(),
                        ..Default::default()
                    })
                    .map(|n| self.selected = Some(n.file_name))
            }
        };
        self.save_settings();
        match result {
            Ok(()) => Vec::new(),
            Err(e) => vec![Effect::error(e.to_string())],
        }
    }

    fn new_note(&mut self, kind: NoteKind) -> Vec<Effect> {
        let mut effects = self.flush();
        let (title, body) = match kind {
            NoteKind::Checklist => (t("Checklist"), Some(format!("# {}\n\n- [ ] \n", t("Checklist")))),
            NoteKind::Sticky => (t("Sticky"), Some(String::new())),
            _ => (t("New Note"), None),
        };
        let wall = if self.settings.view == View::Trash { self.store.default_wall_id() } else { self.settings.wall.clone() };
        if self.settings.view == View::Trash {
            self.settings.view = View::Wall;
            self.settings.wall = wall.clone();
        }
        match self.store.create_note(NewNote { title, body, kind, wall_id: wall, ..Default::default() }) {
            Ok(n) => effects.extend(self.open_editor(&n.file_name)),
            Err(e) => effects.push(Effect::error(e.to_string())),
        }
        effects
    }

    fn import(&mut self, paths: &[PathBuf]) -> Vec<Effect> {
        let mut effects = self.flush();
        let (mut notes, mut files) = (0, 0);
        let wall = self.settings.wall.clone();
        for p in paths {
            let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let as_note = p.is_dir() || matches!(ext.as_str(), "md" | "markdown" | "txt" | "text" | "enex" | "zip");
            let result = if as_note {
                self.store.import_path(p, &wall).map(|r| (r.notes, r.files))
            } else {
                // Any other file becomes a file card on the wall.
                std::fs::read(p).map_err(|e| e.to_string()).and_then(|data| {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.store.attach_file(&name, &data, &wall, None).map(|_| (0, 1)).map_err(|e| e.to_string())
                }).map_err(not42_core::error::NotError::Invalid)
            };
            match result {
                Ok((n, f)) => {
                    notes += n;
                    files += f;
                }
                Err(e) => effects.push(Effect::error(format!("{}: {e}", p.display()))),
            }
        }
        if notes + files > 0 {
            effects.push(Effect::toast(tf(
                "Imported: {notes} notes, {files} files",
                &[("notes", notes.to_string()), ("files", files.to_string())],
            )));
        }
        effects
    }

    fn export(&self, request: &str, path: &Path) -> Vec<Effect> {
        let write = |path: &Path, data: &[u8]| match std::fs::write(path, data) {
            Ok(()) => vec![Effect::toast(tf("Saved {file}", &[("file", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())]))],
            Err(e) => vec![Effect::error(e.to_string())],
        };
        let with_ext = |ext: &str| {
            let mut p = path.to_path_buf();
            if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
                let mut n = p.file_name().map(|n| n.to_os_string()).unwrap_or_default();
                n.push(format!(".{ext}"));
                p.set_file_name(n);
            }
            p
        };
        let (format, ext) = match request {
            "export-md" => (ExportFormat::Markdown, "md"),
            "export-txt" => (ExportFormat::Text, "txt"),
            "export-html" => (ExportFormat::Html, "html"),
            "export-wall" | "export-all" => {
                let wall = (request == "export-wall").then_some(self.settings.wall.as_str());
                let name = if request == "export-wall" { self.wall_title(&self.settings.wall) } else { "NOT42".into() };
                return match self.store.export_archive(wall, &name) {
                    Ok(zip) => write(&with_ext("zip"), &zip),
                    Err(e) => vec![Effect::error(e.to_string())],
                };
            }
            _ => return Vec::new(),
        };
        let Some(name) = self.selected.as_deref() else { return Vec::new() };
        match self.store.export_note(name, format) {
            Ok(data) => write(&with_ext(ext), &data),
            Err(e) => vec![Effect::error(e.to_string())],
        }
    }

    fn sync(&mut self) -> Vec<Effect> {
        let Some(folder) = self.settings.sync_folder.clone() else { return Vec::new() };
        let mut effects = self.flush();
        match self.store.sync_with_path(&folder, &mut self.settings.sync_state) {
            Ok(r) => {
                effects.push(Effect::toast(if r.conflicts > 0 {
                    tf("Synced: {changed} changes, {conflicts} conflicts kept as copies", &[("changed", r.changed.to_string()), ("conflicts", r.conflicts.to_string())])
                } else {
                    tc("Synced: %d change|Synced: %d changes", r.changed.max(0) as usize)
                }));
                if let Some(name) = self.open.clone() {
                    if let Ok(text) = self.store.read(&name) {
                        self.text = text;
                    }
                }
            }
            Err(e) => effects.push(Effect::error(e.to_string())),
        }
        self.save_settings();
        effects
    }

    fn pick(&self, request: &str) -> Effect {
        let name = |ext: &str| {
            let base = self
                .selected
                .as_deref()
                .and_then(|n| self.store.note(n))
                .map(|n| n.title)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| t("Note"));
            format!("{base}.{ext}")
        };
        match request {
            "import" => Effect::PickOpen {
                request: "import".into(),
                title: t("Import"),
                filters: vec![FileFilter::new(t("Notes"), &["md", "markdown", "txt", "enex", "zip"])],
                multiple: true,
            },
            "attach" => Effect::PickOpen { request: "attach".into(), title: t("Add File to Wall…"), filters: vec![], multiple: true },
            "import-folder" => Effect::PickFolder { request: "import-folder".into(), title: t("Import Folder…") },
            "sync" => Effect::PickFolder { request: "sync".into(), title: t("Sync with Folder…") },
            "export-md" => Effect::PickSave { request: request.into(), title: t("Export"), name: name("md"), filters: vec![FileFilter::new("Markdown", &["md"])] },
            "export-txt" => Effect::PickSave { request: request.into(), title: t("Export"), name: name("txt"), filters: vec![FileFilter::new(t("Text"), &["txt"])] },
            "export-html" => Effect::PickSave { request: request.into(), title: t("Export"), name: name("html"), filters: vec![FileFilter::new("HTML", &["html"])] },
            _ => Effect::PickSave {
                request: request.into(),
                title: t("Export"),
                name: if request == "export-wall" { format!("{}.zip", self.wall_title(&self.settings.wall)) } else { "NOT42.zip".into() },
                filters: vec![FileFilter::new("ZIP", &["zip"])],
            },
        }
    }

    fn group_selected(&mut self) -> Vec<Effect> {
        let wall = self.settings.wall.clone();
        let (x, y, w, h) = match self.selected.as_deref().filter(|n| self.store.note(n).is_some()) {
            Some(n) => {
                let (p, s) = self.store.card_rect(n);
                (p.x - 24.0, p.y - 44.0, s.width + 48.0, s.height + 68.0)
            }
            None => (40.0, 40.0, 420.0, 300.0),
        };
        match self.store.create_group(&t("New Group"), Tint::None, x, y, w, h, &wall) {
            Ok(g) => {
                self.selected_group = Some(g.id.clone());
                self.modal = Some(Modal::Group { id: g.id, title: g.title });
                Vec::new()
            }
            Err(e) => vec![Effect::error(e.to_string())],
        }
    }

    fn click_card(&mut self, name: &str) -> Vec<Effect> {
        if let Some(from) = self.connect_from.take() {
            if from != name {
                return match self.store.toggle_connection(&from, name) {
                    Ok(true) => vec![Effect::toast(t("Cards connected"))],
                    Ok(false) => vec![Effect::toast(t("Connection removed"))],
                    Err(e) => vec![Effect::error(e.to_string())],
                };
            }
        }
        self.selected = Some(name.into());
        self.selected_group = None;
        Vec::new()
    }

    fn click(&mut self, id: &str) -> Vec<Effect> {
        match id {
            "new-note" => return self.new_note(NoteKind::Note),
            "new-sticky" => return self.new_note(NoteKind::Sticky),
            "new-checklist" => return self.new_note(NoteKind::Checklist),
            "new-link" => self.modal = Some(Modal::Link { name: String::new(), url: String::new() }),
            "new-wall" => self.modal = Some(Modal::Wall { id: None, title: t("New Wall") }),
            "rename-wall" => {
                self.modal = Some(Modal::Wall { id: Some(self.settings.wall.clone()), title: self.wall_title(&self.settings.wall) })
            }
            "rename-group" => {
                if let Some(g) = self.selected_group.clone() {
                    let title = self.store.wall_board(&self.settings.wall).ok().and_then(|b| b.groups.into_iter().find(|x| x.id == g)).map(|x| x.title).unwrap_or_default();
                    self.modal = Some(Modal::Group { id: g, title });
                }
            }
            "delete-group" => {
                if let Some(g) = self.selected_group.take() {
                    if let Err(e) = self.store.delete_group(&g) {
                        return vec![Effect::error(e.to_string())];
                    }
                }
            }
            "delete-wall" => {
                return vec![Effect::Confirm {
                    request: "delete-wall".into(),
                    title: tf("Delete “{wall}”?", &[("wall", self.wall_title(&self.settings.wall))]),
                    text: t("Its notes move to another wall."),
                    ok: t("Delete"),
                    cancel: t("Cancel"),
                    danger: true,
                }]
            }
            "arrange" => {
                if let Err(e) = self.store.arrange_wall(&self.settings.wall) {
                    return vec![Effect::error(e.to_string())];
                }
            }
            "dlg:ok" => return self.dialog_ok(),
            "wall-dialog:cancel" | "group-dialog:cancel" | "rename-dialog:cancel" | "link-dialog:cancel" => self.modal = None,
            "import" | "import-folder" | "attach" | "sync" | "export-md" | "export-txt" | "export-html" | "export-wall" | "export-all" => {
                if id.starts_with("export-") && !id.ends_with("wall") && !id.ends_with("all") && self.selected.is_none() {
                    return Vec::new();
                }
                let mut effects = self.flush();
                effects.push(self.pick(id));
                return effects;
            }
            "sync-now" => return self.sync(),
            "sync-stop" => {
                self.settings.sync_folder = None;
                self.settings.sync_state = SyncState::default();
                self.save_settings();
            }
            "close-note" | "back" => return self.close_editor(),
            "quit" => {
                let mut e = self.flush();
                e.push(Effect::Quit);
                return e;
            }
            "open-note" => {
                if let Some(n) = self.selected.clone() {
                    return self.open_editor(&n);
                }
            }
            "rename" => {
                if let Some(n) = self.selected.clone() {
                    let title = self.store.note(&n).map(|i| i.title).unwrap_or_default();
                    self.modal = Some(Modal::Rename { name: n, title });
                }
            }
            "pin" => {
                if let Some(n) = self.selected.clone() {
                    let _ = self.store.toggle_pin(&n);
                }
            }
            "connect" => {
                self.connect_from = self.selected.clone();
                return vec![Effect::toast(t("Click the card to connect to"))];
            }
            "group" => return self.group_selected(),
            "delete" => {
                if let Some(n) = self.selected.clone().filter(|n| self.store.note(n).is_some()) {
                    if self.open.as_deref() == Some(n.as_str()) {
                        self.flush();
                        self.open = None;
                    }
                    self.selected = None;
                    return match self.store.delete_note(&n) {
                        Ok(()) => vec![Effect::toast(t("Moved to Trash"))],
                        Err(e) => vec![Effect::error(e.to_string())],
                    };
                }
            }
            "restore" => {
                if let Some(n) = self.selected.take() {
                    return match self.store.restore_note(&n) {
                        Ok(_) => vec![Effect::toast(t("Note restored"))],
                        Err(e) => vec![Effect::error(e.to_string())],
                    };
                }
            }
            "delete-forever" => {
                if let Some(n) = self.selected.clone() {
                    return vec![Effect::Confirm {
                        request: format!("delete-forever:{n}"),
                        title: t("Delete permanently?"),
                        text: t("This can't be undone."),
                        ok: t("Delete"),
                        cancel: t("Cancel"),
                        danger: true,
                    }];
                }
            }
            "empty-trash" => {
                return vec![Effect::Confirm {
                    request: "empty-trash".into(),
                    title: t("Empty Trash?"),
                    text: tc("%d note will be deleted permanently.|%d notes will be deleted permanently.", self.store.trash().len()),
                    ok: t("Empty Trash"),
                    cancel: t("Cancel"),
                    danger: true,
                }]
            }
            "view:wall" | "view:list" | "trash" => {
                let mut e = self.flush();
                self.settings.view = match id {
                    "view:wall" => View::Wall,
                    "view:list" => View::List,
                    _ => View::Trash,
                };
                if self.settings.view == View::Trash {
                    self.open = None;
                }
                self.selected = None;
                self.save_settings();
                e.extend(Vec::new());
                return e;
            }
            "toggle-preview" => {
                let mut e = self.flush();
                self.preview = !self.preview;
                e.extend(Vec::new());
                return e;
            }
            "open-link" => {
                if let Some(info) = self.open.as_deref().and_then(|n| self.store.note(n)) {
                    return vec![Effect::OpenUrl(info.link_url)];
                }
            }
            "open-file" => {
                if let Some(p) = self.open.as_deref().and_then(|n| self.store.file_card_path(n)) {
                    return vec![Effect::OpenPath(PathBuf::from(p))];
                }
            }
            _ => {
                if let Some(w) = id.strip_prefix("wall:") {
                    let mut e = self.flush();
                    self.settings.wall = w.into();
                    if self.settings.view == View::Trash {
                        self.settings.view = View::Wall;
                    }
                    self.tag.clear();
                    self.open = None;
                    self.save_settings();
                    e.extend(Vec::new());
                    return e;
                }
                if let Some(tag) = id.strip_prefix("tag:") {
                    self.tag = if self.tag == tag { String::new() } else { tag.into() };
                    if !self.tag.is_empty() {
                        self.settings.view = View::List;
                    }
                    return Vec::new();
                }
                if let Some(tint) = id.strip_prefix("tint:") {
                    if let (Some(n), Some(tint)) = (self.selected.clone(), Tint::ALL.into_iter().find(|x| x.as_str() == tint)) {
                        let _ = self.store.set_tint(&n, tint);
                    }
                    return Vec::new();
                }
                if let Some(kind) = id.strip_prefix("kind:") {
                    if let (Some(n), Some(kind)) = (self.selected.clone(), NoteKind::ALL.into_iter().find(|x| x.as_str() == kind)) {
                        let _ = self.store.set_kind(&n, kind);
                    }
                    return Vec::new();
                }
                if let Some(w) = id.strip_prefix("move:") {
                    if let Some(n) = self.selected.clone() {
                        return match self.store.move_to_wall(&n, w) {
                            Ok(()) => vec![Effect::toast(tf("Moved to “{wall}”", &[("wall", self.wall_title(w))]))],
                            Err(e) => vec![Effect::error(e.to_string())],
                        };
                    }
                    return Vec::new();
                }
                if let Some(g) = id.strip_prefix("group:") {
                    self.selected_group = Some(g.into());
                    self.selected = None;
                    return Vec::new();
                }
                if self.store.note(id).is_some() {
                    return self.click_card(id);
                }
            }
        }
        Vec::new()
    }

    fn link(&mut self, link: &str) -> Vec<Effect> {
        if let Some(target) = link.strip_prefix("note:") {
            return match self.store.resolve_link(target) {
                Some(name) => self.open_editor(&name),
                None => {
                    // Create the missing note, as wiki links do on the Mac.
                    let mut e = self.flush();
                    match self.store.create_note(NewNote { title: target.into(), wall_id: self.settings.wall.clone(), ..Default::default() }) {
                        Ok(n) => e.extend(self.open_editor(&n.file_name)),
                        Err(err) => e.push(Effect::error(err.to_string())),
                    }
                    e
                }
            };
        }
        if let Some(tag) = link.strip_prefix("tag:") {
            return self.click(&format!("tag:{tag}"));
        }
        if link.starts_with("http://") || link.starts_with("https://") || link.starts_with("mailto:") {
            return vec![Effect::OpenUrl(link.into())];
        }
        if let Some(path) = link.strip_prefix("attachments/") {
            if let Some(root) = &self.root {
                return vec![Effect::OpenPath(root.join("Notes").join("attachments").join(path))];
            }
        }
        Vec::new()
    }
}

/// "14 Jan 2030" in UTC; tests and listings only need a stable short date.
fn modified_label(ms: i64) -> String {
    use chrono::{TimeZone, Utc};
    match Utc.timestamp_millis_opt(ms).single() {
        Some(d) => d.format("%Y-%m-%d").to_string(),
        None => String::new(),
    }
}

impl PaneApp for NotApp {
    fn app_id(&self) -> &'static str {
        "NOT42"
    }

    fn screen(&mut self) -> Screen {
        let wall_title = self.wall_title(&self.settings.wall);
        let (title, subtitle) = match (&self.open, self.settings.view) {
            (Some(n), _) => (
                self.store.note(n).map(|i| i.title).filter(|s| !s.is_empty()).unwrap_or_else(|| t("Untitled")),
                wall_title.clone(),
            ),
            (None, View::Trash) => (t("Trash"), String::new()),
            (None, _) if !self.tag.is_empty() => (format!("#{}", self.tag), String::new()),
            (None, _) if !self.query.trim().is_empty() => (t("Search Results"), String::new()),
            (None, _) => (wall_title.clone(), String::new()),
        };
        let mut nav = Vec::new();
        if self.open.is_some() && self.settings.view == View::Wall {
            nav.push(Button::icon("back", t("Back to Wall"), "back"));
        }
        let mut actions = vec![Button::icon("new-note", t("New Note"), "plus")];
        if self.settings.view == View::Wall && self.open.is_none() {
            actions.push(Button::icon("connect", t("Connect To…"), "link").enabled(self.selected.is_some()).on(self.connect_from.is_some()));
            actions.push(Button::icon("group", t("Group"), "grid"));
        }
        let mut list = Column::default();
        let detail;
        match self.settings.view {
            View::Trash => detail = Column::new(0, self.trash_blocks()),
            View::List => {
                let rows: Vec<Row> = self.store.list(&self.filter()).iter().map(|n| self.note_row(n)).collect();
                list = Column::new(320, vec![Block::List { id: "notes".into(), rows, empty: t("No notes") }]);
                detail = match self.open.clone() {
                    Some(n) => Column::new(0, self.editor(&n)),
                    None => Column::new(0, vec![Block::Empty { icon: "notes".into(), title: t("No note selected"), text: String::new(), button: Some(Button::primary("new-note", t("New Note"), "plus")) }]),
                };
            }
            View::Wall => {
                detail = match self.open.clone() {
                    Some(n) => Column::new(0, self.editor(&n)),
                    None if !self.tag.is_empty() || !self.query.trim().is_empty() => {
                        let rows: Vec<Row> = self.store.list(&self.filter()).iter().map(|n| self.note_row(n)).collect();
                        Column::new(0, vec![Block::List { id: "notes".into(), rows, empty: t("No notes") }])
                    }
                    None => Column::new(0, vec![self.wall_view()]),
                };
            }
        }
        let count = self.store.count();
        Screen {
            title: format!("{title} — NOT42"),
            top: TopBar {
                title,
                subtitle,
                nav,
                search: Some(TextInput::new("search", &self.query, t("Search"))),
                segmented: Some(Segmented {
                    id: "view".into(),
                    items: vec![t("Wall"), t("List")],
                    selected: usize::from(self.settings.view == View::List),
                }),
                actions,
            },
            menus: self.menus(),
            strip: Vec::new(),
            sidebar: self.sidebar(),
            list,
            detail,
            dialog: self.dialog(),
            status: match &self.settings.sync_folder {
                Some(f) => format!("{} · {}", tc("%d note|%d notes", count), tf("Syncing with {folder}", &[("folder", f.display().to_string())])),
                None => tc("%d note|%d notes", count),
            },
            busy: None,
        }
    }

    fn event(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Click(id) => self.click(&id),
            Event::Select { list, id } => {
                if let Some(n) = id.strip_prefix("note:") {
                    if list == "notes" && self.settings.view == View::List {
                        return self.open_editor(n);
                    }
                    self.selected = Some(n.into());
                } else if let Some(n) = id.strip_prefix("trashed:") {
                    self.selected = Some(n.into());
                } else if id.starts_with("wall:") || id == "trash" {
                    return self.click(&id);
                }
                Vec::new()
            }
            Event::Activate { list, id } => {
                if list == "wall" {
                    return self.open_editor(&id);
                }
                if let Some(n) = id.strip_prefix("note:") {
                    return self.open_editor(n);
                }
                if id.starts_with("wall:") {
                    return self.click("rename-wall");
                }
                Vec::new()
            }
            Event::Text { id, value } => {
                match id.as_str() {
                    "text" if self.open.is_some() => {
                        if value != self.text {
                            self.text = value;
                            self.dirty_since.get_or_insert_with(Instant::now);
                        }
                    }
                    "search" => self.query = value,
                    "dlg:text" => match self.modal.as_mut() {
                        Some(Modal::Wall { title, .. } | Modal::Group { title, .. } | Modal::Rename { title, .. }) => *title = value,
                        Some(Modal::Link { url, .. }) => *url = value,
                        None => {}
                    },
                    _ => {}
                }
                Vec::new()
            }
            Event::Submit(id) => {
                if id == "dlg:text" {
                    return self.dialog_ok();
                }
                Vec::new()
            }
            Event::Segment { id, index } => match id.as_str() {
                "view" => self.click(if index == 1 { "view:list" } else { "view:wall" }),
                "editor-mode" => {
                    let mut e = self.flush();
                    self.preview = index == 1;
                    e.extend(Vec::new());
                    e
                }
                _ => Vec::new(),
            },
            Event::Task { index, checked, .. } => {
                let Some(n) = self.open.clone() else { return Vec::new() };
                let mut e = self.flush();
                match self.store.set_task(&n, i64::from(index), checked) {
                    Ok(_) => self.text = self.store.read(&n).unwrap_or_default(),
                    Err(err) => e.push(Effect::error(err.to_string())),
                }
                e
            }
            Event::Link(link) => self.link(&link),
            Event::CardMove { card, x, y, .. } => {
                let r = if let Some(g) = card.strip_prefix("group:") {
                    let board = self.store.wall_board(&self.settings.wall).ok();
                    let cur = board.and_then(|b| b.groups.into_iter().find(|x| x.id == g));
                    match cur {
                        Some(cur) => self.store.move_group(g, f64::from(x) - cur.x, f64::from(y) - cur.y),
                        None => Ok(()),
                    }
                } else {
                    self.store.move_card(&card, f64::from(x.max(0.0)), f64::from(y.max(0.0)))
                };
                match r {
                    Ok(()) => Vec::new(),
                    Err(e) => vec![Effect::error(e.to_string())],
                }
            }
            Event::Picked { request, paths } => {
                if paths.is_empty() {
                    return Vec::new();
                }
                match request.as_str() {
                    "import" | "import-folder" | "attach" => self.import(&paths),
                    "sync" => {
                        self.settings.sync_folder = Some(paths[0].clone());
                        self.settings.sync_state = SyncState::default();
                        self.sync()
                    }
                    other => self.export(other, &paths[0]),
                }
            }
            Event::Confirmed { request, ok } => {
                if !ok {
                    return Vec::new();
                }
                let r = if request == "empty-trash" {
                    self.store.empty_trash().map(|_| ())
                } else if request == "delete-wall" {
                    let id = self.settings.wall.clone();
                    let r = self.store.delete_wall(&id);
                    self.settings.wall = self.store.default_wall_id();
                    self.save_settings();
                    r
                } else if let Some(n) = request.strip_prefix("delete-forever:") {
                    self.selected = None;
                    self.store.delete_from_trash(n)
                } else {
                    Ok(())
                };
                match r {
                    Ok(()) => Vec::new(),
                    Err(e) => vec![Effect::error(e.to_string())],
                }
            }
            Event::Key(k) => match k.as_str() {
                "Escape" => {
                    if self.modal.take().is_some() || self.connect_from.take().is_some() {
                        return Vec::new();
                    }
                    self.close_editor()
                }
                "Delete" if self.open.is_none() => self.click("delete"),
                _ => Vec::new(),
            },
            Event::Dropped(paths) => self.import(&paths),
            Event::Toggle { .. } | Event::Value { .. } | Event::CalSlot { .. } | Event::CalMove { .. } => Vec::new(),
        }
    }

    fn poll(&mut self) -> (bool, Vec<Effect>) {
        let mut effects = Vec::new();
        let mut changed = false;
        if self.dirty_since.is_some_and(|t| t.elapsed() >= SAVE_DELAY) {
            effects = self.flush();
            changed = true;
        }
        if self.last_rescan.elapsed() >= Duration::from_secs(2) && self.dirty_since.is_none() {
            self.last_rescan = Instant::now();
            if let Ok(set) = self.store.rescan() {
                if !set.is_empty() {
                    changed = true;
                    if let Some(n) = self.open.clone() {
                        if set.removed.contains(&n) {
                            self.open = None;
                        } else if set.modified.contains(&n) {
                            self.text = self.store.read(&n).unwrap_or_default();
                        }
                    }
                }
            }
        }
        (changed, effects)
    }

    fn poll_interval_ms(&self) -> u32 {
        300
    }

    fn open_args(&mut self, args: &[String]) -> Vec<Effect> {
        let paths: Vec<PathBuf> = args.iter().filter(|a| !a.starts_with("--")).map(PathBuf::from).collect();
        if paths.is_empty() {
            Vec::new()
        } else {
            self.import(&paths)
        }
    }

    fn close_request(&mut self) -> Option<Effect> {
        // Saved before closing; nothing to ask.
        self.flush().into_iter().next()
    }
}

#[cfg(test)]
mod tests;
#[cfg(all(test, not(windows)))]
mod ui_tests;
