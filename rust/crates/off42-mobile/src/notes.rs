//! NOT42 (notes) for Android over not42-core: `NotesEngine` keeps a folder of Markdown notes with the Apple apps'
//! `.not42-meta.json` (walls, card positions and sizes, groups, connections, tints, pins, file cards), a restorable
//! trash, links and backlinks, rendering blocks, imports (Markdown, folders as zip, Evernote `.enex`, NOT42
//! archives) and exports. Free functions render and edit Markdown text without a store.
//!
//! Notes are identified by file name ("Plan.md"), walls and groups by id. Every call blocks; Kotlin calls the engine
//! from a background dispatcher. Call `rescan` when the folder may have changed outside the app (a synced folder).

use std::sync::{Arc, Mutex};

use not42_core as core;

use crate::comm::{lock, CommResult};

// MARK: - Records

/// Card colour. `Plain` is the meta file's "none".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum NoteTint {
    #[default]
    Plain,
    Amber,
    Mint,
    Sky,
    Lavender,
    Rose,
}

impl From<core::Tint> for NoteTint {
    fn from(t: core::Tint) -> Self {
        match t {
            core::Tint::None => Self::Plain,
            core::Tint::Amber => Self::Amber,
            core::Tint::Mint => Self::Mint,
            core::Tint::Sky => Self::Sky,
            core::Tint::Lavender => Self::Lavender,
            core::Tint::Rose => Self::Rose,
        }
    }
}

impl From<NoteTint> for core::Tint {
    fn from(t: NoteTint) -> Self {
        match t {
            NoteTint::Plain => Self::None,
            NoteTint::Amber => Self::Amber,
            NoteTint::Mint => Self::Mint,
            NoteTint::Sky => Self::Sky,
            NoteTint::Lavender => Self::Lavender,
            NoteTint::Rose => Self::Rose,
        }
    }
}

/// What a card is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum NoteKind {
    #[default]
    Note,
    Checklist,
    Sticky,
    Link,
    File,
}

impl From<core::NoteKind> for NoteKind {
    fn from(k: core::NoteKind) -> Self {
        match k {
            core::NoteKind::Note => Self::Note,
            core::NoteKind::Checklist => Self::Checklist,
            core::NoteKind::Sticky => Self::Sticky,
            core::NoteKind::Link => Self::Link,
            core::NoteKind::File => Self::File,
        }
    }
}

impl From<NoteKind> for core::NoteKind {
    fn from(k: NoteKind) -> Self {
        match k {
            NoteKind::Note => Self::Note,
            NoteKind::Checklist => Self::Checklist,
            NoteKind::Sticky => Self::Sticky,
            NoteKind::Link => Self::Link,
            NoteKind::File => Self::File,
        }
    }
}

/// The file of a file card.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct NoteFileAttachment {
    pub stored_path: String,
    pub original_name: String,
    pub file_extension: String,
    pub byte_size: i64,
    pub is_image: bool,
}

impl From<core::FileAttachment> for NoteFileAttachment {
    fn from(a: core::FileAttachment) -> Self {
        Self {
            stored_path: a.stored_path,
            original_name: a.original_name,
            file_extension: a.file_extension,
            byte_size: a.byte_size,
            is_image: a.is_image,
        }
    }
}

/// A note as listed.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct NoteInfo {
    pub file_name: String,
    pub title: String,
    pub kind: NoteKind,
    pub tint: NoteTint,
    pub pinned: bool,
    pub tags: Vec<String>,
    /// `[[wiki link]]` targets.
    pub links: Vec<String>,
    pub link_url: String,
    pub attachment: Option<NoteFileAttachment>,
    pub open_tasks: i64,
    pub done_tasks: i64,
    pub modified_ms: i64,
    pub size: i64,
    pub excerpt: String,
    pub wall_id: String,
}

impl From<core::NoteInfo> for NoteInfo {
    fn from(n: core::NoteInfo) -> Self {
        Self {
            file_name: n.file_name,
            title: n.title,
            kind: n.kind.into(),
            tint: n.tint.into(),
            pinned: n.pinned,
            tags: n.tags,
            links: n.links,
            link_url: n.link_url,
            attachment: n.attachment.map(Into::into),
            open_tasks: n.open_tasks,
            done_tasks: n.done_tasks,
            modified_ms: n.modified_ms,
            size: n.size,
            excerpt: n.excerpt,
            wall_id: n.wall_id,
        }
    }
}

fn infos(list: Vec<core::NoteInfo>) -> Vec<NoteInfo> {
    list.into_iter().map(Into::into).collect()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum NoteSortOrder {
    #[default]
    ModifiedNewest,
    ModifiedOldest,
    TitleAscending,
    TitleDescending,
}

/// Which notes `list` returns. Empty strings and None mean "any".
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct NoteFilter {
    pub wall_id: String,
    pub tag: String,
    pub kind: Option<NoteKind>,
    pub search: String,
    pub sort: NoteSortOrder,
    pub pinned_first: bool,
}

/// A search result.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct NoteSearchHit {
    pub file_name: String,
    pub title: String,
    pub snippet: String,
    pub title_match: bool,
    pub modified_ms: i64,
}

/// A note in the trash.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct NoteTrashed {
    /// Pass to `restore_note` / `delete_from_trash`.
    pub trash_name: String,
    pub original_name: String,
    pub title: String,
    pub deleted_ms: i64,
}

/// What `rescan` found changed on disk.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct NoteChangeSet {
    pub added: Vec<String>,
    pub modified: Vec<String>,
    pub removed: Vec<String>,
    pub meta_reloaded: bool,
}

/// A `- [ ]` task.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct NoteTask {
    /// Pass to `toggle_task` / `set_task`.
    pub index: i64,
    pub line: i64,
    pub checked: bool,
    pub text: String,
    pub indent: i64,
}

impl From<core::TaskItem> for NoteTask {
    fn from(t: core::TaskItem) -> Self {
        Self { index: t.index, line: t.line, checked: t.checked, text: t.text, indent: t.indent }
    }
}

/// A heading of the outline.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct NoteHeading {
    pub level: i64,
    pub text: String,
    pub line: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NoteBlockKind {
    Heading,
    Paragraph,
    ListItem,
    Task,
    Quote,
    Code,
    Rule,
}

/// A run of text with one style. `link` is a URL or `[[target]]` (`wiki`); `image` spans have the image path in
/// `link`.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct NoteSpan {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: String,
    pub wiki: bool,
    pub tag: bool,
    pub image: bool,
}

/// A block to draw (Markdown rendered for the note view).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NoteBlock {
    pub kind: NoteBlockKind,
    /// Heading level, or list/quote nesting.
    pub level: i64,
    pub ordered: bool,
    pub number: i64,
    pub checked: bool,
    /// For tasks: the index `toggle_task` takes.
    pub task_index: i64,
    pub language: String,
    pub code: String,
    pub spans: Vec<NoteSpan>,
    pub line: i64,
}

impl From<core::Block> for NoteBlock {
    fn from(b: core::Block) -> Self {
        use core::BlockKind as K;
        Self {
            kind: match b.kind {
                K::Heading => NoteBlockKind::Heading,
                K::Paragraph => NoteBlockKind::Paragraph,
                K::ListItem => NoteBlockKind::ListItem,
                K::Task => NoteBlockKind::Task,
                K::Quote => NoteBlockKind::Quote,
                K::Code => NoteBlockKind::Code,
                K::Rule => NoteBlockKind::Rule,
            },
            level: b.level,
            ordered: b.ordered,
            number: b.number,
            checked: b.checked,
            task_index: b.task_index,
            language: b.language,
            code: b.code,
            spans: b
                .spans
                .into_iter()
                .map(|s| NoteSpan {
                    text: s.text,
                    bold: s.bold,
                    italic: s.italic,
                    strike: s.strike,
                    code: s.code,
                    link: s.link,
                    wiki: s.wiki,
                    tag: s.tag,
                    image: s.image,
                })
                .collect(),
            line: b.line,
        }
    }
}

/// A `[[link]]` of a note and the note it opens ("" when none matches).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct NoteLinkRef {
    pub target: String,
    pub file_name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct NoteWall {
    pub id: String,
    pub title: String,
}

impl From<core::Wall> for NoteWall {
    fn from(w: core::Wall) -> Self {
        Self { id: w.id, title: w.title }
    }
}

/// A point on a wall.
#[derive(Debug, Clone, Copy, Default, PartialEq, uniffi::Record)]
pub struct NotePoint {
    pub x: f64,
    pub y: f64,
}

/// A card's place and size on its wall.
#[derive(Debug, Clone, Copy, Default, PartialEq, uniffi::Record)]
pub struct NoteRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A group frame on a wall.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct NoteGroup {
    pub id: String,
    pub title: String,
    pub tint: NoteTint,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub wall_id: Option<String>,
}

impl From<core::WallGroup> for NoteGroup {
    fn from(g: core::WallGroup) -> Self {
        Self {
            id: g.id,
            title: g.title,
            tint: g.tint.into(),
            x: g.x,
            y: g.y,
            width: g.width,
            height: g.height,
            wall_id: g.wall_id,
        }
    }
}

/// A card on a wall.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct NoteCard {
    pub file_name: String,
    pub title: String,
    pub kind: NoteKind,
    pub tint: NoteTint,
    pub pinned: bool,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub excerpt: String,
    pub open_tasks: i64,
    pub done_tasks: i64,
}

/// A line between two cards.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct NoteConnection {
    pub from: String,
    pub to: String,
}

/// Everything on a wall.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct NoteBoard {
    pub wall: NoteWall,
    pub cards: Vec<NoteCard>,
    pub groups: Vec<NoteGroup>,
    pub connections: Vec<NoteConnection>,
}

impl From<core::WallBoard> for NoteBoard {
    fn from(b: core::WallBoard) -> Self {
        Self {
            wall: b.wall.into(),
            cards: b
                .cards
                .into_iter()
                .map(|c| NoteCard {
                    file_name: c.file_name,
                    title: c.title,
                    kind: c.kind.into(),
                    tint: c.tint.into(),
                    pinned: c.pinned,
                    x: c.x,
                    y: c.y,
                    width: c.width,
                    height: c.height,
                    excerpt: c.excerpt,
                    open_tasks: c.open_tasks,
                    done_tasks: c.done_tasks,
                })
                .collect(),
            groups: b.groups.into_iter().map(Into::into).collect(),
            connections: b.connections.into_iter().map(|c| NoteConnection { from: c.from, to: c.to }).collect(),
        }
    }
}

/// A new note.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct NoteNew {
    /// Title (also the file name). Empty: the "New Note" label.
    pub title: String,
    /// Markdown; None gives the starting text for the kind (a checklist gets two tasks).
    pub body: Option<String>,
    pub kind: NoteKind,
    pub tint: NoteTint,
    /// The bookmark of a link card ("" when none).
    pub link_url: String,
    /// "" = the first wall.
    pub wall_id: String,
    /// None: the next free grid place.
    pub position: Option<NotePoint>,
}

/// What an import added.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct NoteImportReport {
    pub notes: i64,
    pub files: i64,
    pub skipped: i64,
    /// File names of the new notes.
    pub created: Vec<String>,
}

impl From<core::ImportReport> for NoteImportReport {
    fn from(r: core::ImportReport) -> Self {
        Self { notes: r.notes, files: r.files, skipped: r.skipped, created: r.created }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NoteExportFormat {
    Markdown,
    Text,
    Html,
}

impl From<NoteExportFormat> for core::ExportFormat {
    fn from(f: NoteExportFormat) -> Self {
        match f {
            NoteExportFormat::Markdown => Self::Markdown,
            NoteExportFormat::Text => Self::Text,
            NoteExportFormat::Html => Self::Html,
        }
    }
}

/// Localized texts the store writes into notes and walls.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct NoteLabels {
    /// "My Wall".
    pub my_wall: String,
    /// "See" (before a link added by connecting cards).
    pub see: String,
    /// "New Note".
    pub new_note: String,
    /// "New Group".
    pub new_group: String,
    /// The two tasks of a new checklist.
    pub first_task: String,
    pub second_task: String,
}

/// Localized texts of the welcome wall (`seed_welcome`).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct NoteWelcomeTexts {
    pub group: String,
    pub try_title: String,
    pub try_body: String,
    pub ideas_title: String,
    pub ideas_body: String,
    pub link_body: String,
}

// MARK: - Engine

/// A notes folder. Thread-safe; every call blocks.
#[derive(uniffi::Object)]
pub struct NotesEngine {
    store: Mutex<core::NotesStore>,
}

impl NotesEngine {
    fn with<T>(&self, f: impl FnOnce(&mut core::NotesStore) -> core::NotResult<T>) -> CommResult<T> {
        f(&mut lock(&self.store)).map_err(Into::into)
    }

    fn view<T>(&self, f: impl FnOnce(&core::NotesStore) -> T) -> T {
        f(&lock(&self.store))
    }
}

#[uniffi::export]
impl NotesEngine {
    /// Opens a folder of `.md` files (created if missing): file-card files go to its `attachments/`, so a synced
    /// folder is self-contained. A folder named `Notes` with a sibling `Files` opens the Apple layout.
    #[uniffi::constructor]
    pub fn open(folder: String) -> CommResult<Arc<Self>> {
        std::fs::create_dir_all(&folder).map_err(|e| crate::CommError::Io { reason: format!("{folder}: {e}") })?;
        Ok(Arc::new(Self { store: Mutex::new(core::NotesStore::open(&folder)?) }))
    }

    /// Opens the Apple data layout: `<root>/Notes` and `<root>/Files` (Android: `filesDir/NOT42`).
    #[uniffi::constructor]
    pub fn open_root(root: String) -> CommResult<Arc<Self>> {
        std::fs::create_dir_all(&root).map_err(|e| crate::CommError::Io { reason: format!("{root}: {e}") })?;
        Ok(Arc::new(Self { store: Mutex::new(core::NotesStore::open_root(&root)?) }))
    }

    /// The folder of the `.md` files.
    pub fn notes_folder(&self) -> Option<String> {
        self.view(|s| s.notes_folder())
    }

    /// Texts used for new notes, groups and checklists, in the app's language.
    pub fn set_labels(&self, labels: NoteLabels) {
        lock(&self.store).set_labels(core::Labels {
            my_wall: labels.my_wall,
            see: labels.see,
            new_note: labels.new_note,
            new_group: labels.new_group,
            first_task: labels.first_task,
            second_task: labels.second_task,
        })
    }

    /// Fills an empty store with the welcome wall (as the Mac on first start).
    pub fn seed_welcome(&self, texts: NoteWelcomeTexts) -> CommResult<()> {
        let texts = core::WelcomeTexts {
            group: texts.group,
            try_title: texts.try_title,
            try_body: texts.try_body,
            ideas_title: texts.ideas_title,
            ideas_body: texts.ideas_body,
            link_body: texts.link_body,
        };
        self.with(|s| s.seed_welcome(&texts))
    }

    /// Re-reads the folder after outside changes (modification time and size).
    pub fn rescan(&self) -> CommResult<NoteChangeSet> {
        self.with(|s| s.rescan()).map(|c| NoteChangeSet {
            added: c.added,
            modified: c.modified,
            removed: c.removed,
            meta_reloaded: c.meta_reloaded,
        })
    }

    // Notes

    pub fn notes(&self) -> Vec<NoteInfo> {
        infos(self.view(|s| s.notes()))
    }

    pub fn list(&self, filter: NoteFilter) -> Vec<NoteInfo> {
        let filter = core::NoteFilter {
            wall_id: filter.wall_id,
            tag: filter.tag,
            kind: filter.kind.map(Into::into),
            search: filter.search,
            sort: match filter.sort {
                NoteSortOrder::ModifiedNewest => core::SortOrder::ModifiedNewest,
                NoteSortOrder::ModifiedOldest => core::SortOrder::ModifiedOldest,
                NoteSortOrder::TitleAscending => core::SortOrder::TitleAscending,
                NoteSortOrder::TitleDescending => core::SortOrder::TitleDescending,
            },
            pinned_first: filter.pinned_first,
        };
        infos(self.view(|s| s.list(&filter)))
    }

    pub fn note(&self, name: String) -> Option<NoteInfo> {
        self.view(|s| s.note(&name)).map(Into::into)
    }

    pub fn count(&self) -> u64 {
        self.view(|s| s.count()) as u64
    }

    /// Notes whose title or text contains the query, title matches first.
    pub fn search(&self, query: String) -> Vec<NoteSearchHit> {
        self.view(|s| s.search(&query))
            .into_iter()
            .map(|h| NoteSearchHit {
                file_name: h.file_name,
                title: h.title,
                snippet: h.snippet,
                title_match: h.title_match,
                modified_ms: h.modified_ms,
            })
            .collect()
    }

    /// Every #tag in use.
    pub fn tags(&self) -> Vec<String> {
        self.view(|s| s.tags())
    }

    /// The note's Markdown.
    pub fn read(&self, name: String) -> CommResult<String> {
        self.with(|s| s.read(&name))
    }

    /// Saves the note's Markdown (atomic write).
    pub fn write(&self, name: String, text: String) -> CommResult<NoteInfo> {
        self.with(|s| s.write(&name, &text)).map(Into::into)
    }

    /// A file name not yet taken for a title ("Plan" → "Plan 2.md").
    pub fn free_name(&self, stem: String) -> String {
        self.view(|s| s.free_name(&stem))
    }

    pub fn create_note(&self, note: NoteNew) -> CommResult<NoteInfo> {
        let new = core::NewNote {
            title: note.title,
            body: note.body,
            kind: note.kind.into(),
            tint: note.tint.into(),
            link_url: note.link_url,
            wall_id: note.wall_id,
            position: note.position.map(|p| core::WallPoint { x: p.x, y: p.y }),
        };
        self.with(|s| s.create_note(new)).map(Into::into)
    }

    /// Renames the file (links to it are updated); returns the new file name.
    pub fn rename_note(&self, name: String, new_stem: String) -> CommResult<String> {
        self.with(|s| s.rename_note(&name, &new_stem))
    }

    /// Changes the title in the text (front matter or first heading).
    pub fn set_title(&self, name: String, title: String) -> CommResult<NoteInfo> {
        self.with(|s| s.set_title(&name, &title)).map(Into::into)
    }

    // Trash

    /// Moves the note to the trash.
    pub fn delete_note(&self, name: String) -> CommResult<()> {
        self.with(|s| s.delete_note(&name))
    }

    pub fn trash(&self) -> Vec<NoteTrashed> {
        self.view(|s| s.trash())
            .into_iter()
            .map(|t| NoteTrashed {
                trash_name: t.trash_name,
                original_name: t.original_name,
                title: t.title,
                deleted_ms: t.deleted_ms,
            })
            .collect()
    }

    /// Puts a note back; returns its file name (another one if the name was taken meanwhile).
    pub fn restore_note(&self, trash_name: String) -> CommResult<String> {
        self.with(|s| s.restore_note(&trash_name))
    }

    pub fn delete_from_trash(&self, trash_name: String) -> CommResult<()> {
        self.with(|s| s.delete_from_trash(&trash_name))
    }

    /// Deletes everything in the trash for good; returns how many notes went.
    pub fn empty_trash(&self) -> CommResult<i64> {
        self.with(|s| s.empty_trash())
    }

    // Card properties

    pub fn set_pinned(&self, name: String, pinned: bool) -> CommResult<()> {
        self.with(|s| s.set_pinned(&name, pinned))
    }

    /// Returns the new state.
    pub fn toggle_pin(&self, name: String) -> CommResult<bool> {
        self.with(|s| s.toggle_pin(&name))
    }

    pub fn set_tint(&self, name: String, tint: NoteTint) -> CommResult<()> {
        self.with(|s| s.set_tint(&name, tint.into()))
    }

    pub fn set_kind(&self, name: String, kind: NoteKind) -> CommResult<()> {
        self.with(|s| s.set_kind(&name, kind.into()))
    }

    pub fn set_link_url(&self, name: String, url: String) -> CommResult<()> {
        self.with(|s| s.set_link_url(&name, &url))
    }

    // Text

    /// Ticks or unticks task `index` (only the box character changes).
    pub fn toggle_task(&self, name: String, index: i64) -> CommResult<NoteInfo> {
        self.with(|s| s.toggle_task(&name, index)).map(Into::into)
    }

    pub fn set_task(&self, name: String, index: i64, checked: bool) -> CommResult<NoteInfo> {
        self.with(|s| s.set_task(&name, index, checked)).map(Into::into)
    }

    pub fn append_task(&self, name: String, task: String) -> CommResult<NoteInfo> {
        self.with(|s| s.append_task(&name, &task)).map(Into::into)
    }

    pub fn tasks(&self, name: String) -> CommResult<Vec<NoteTask>> {
        self.with(|s| s.tasks(&name)).map(|v| v.into_iter().map(Into::into).collect())
    }

    /// The note rendered as blocks for the note view.
    pub fn blocks(&self, name: String) -> CommResult<Vec<NoteBlock>> {
        self.with(|s| s.blocks(&name)).map(|v| v.into_iter().map(Into::into).collect())
    }

    pub fn outline(&self, name: String) -> CommResult<Vec<NoteHeading>> {
        self.with(|s| s.outline(&name))
            .map(|v| v.into_iter().map(|h| NoteHeading { level: h.level, text: h.text, line: h.line }).collect())
    }

    // Links

    /// The file name a `[[target]]` opens (by file name or title).
    pub fn resolve_link(&self, target: String) -> Option<String> {
        self.view(|s| s.resolve_link(&target))
    }

    pub fn links_of(&self, name: String) -> CommResult<Vec<NoteLinkRef>> {
        self.with(|s| s.links_of(&name))
            .map(|v| v.into_iter().map(|l| NoteLinkRef { target: l.target, file_name: l.file_name }).collect())
    }

    /// Notes that link to this one.
    pub fn backlinks(&self, name: String) -> CommResult<Vec<NoteInfo>> {
        self.with(|s| s.backlinks(&name)).map(infos)
    }

    // Files

    /// A file card for a file (stored under its own name in the files folder).
    pub fn attach_file(
        &self,
        original_name: String,
        data: Vec<u8>,
        wall_id: String,
        position: Option<NotePoint>,
    ) -> CommResult<NoteInfo> {
        self.with(|s| s.attach_file(&original_name, &data, &wall_id, position.map(|p| core::WallPoint { x: p.x, y: p.y })))
            .map(Into::into)
    }

    /// The bytes of a file card's file.
    pub fn read_file_card(&self, name: String) -> CommResult<Vec<u8>> {
        self.with(|s| s.read_file_card(&name))
    }

    /// The path of a file card's file (to open it in another app), if it is there.
    pub fn file_card_path(&self, name: String) -> Option<String> {
        self.view(|s| s.file_card_path(&name))
    }

    /// Stores a file in `attachments/` for an `![x](attachments/<name>)` link; returns the name used.
    pub fn add_attachment(&self, name: String, data: Vec<u8>) -> CommResult<String> {
        self.with(|s| s.add_attachment(&name, &data))
    }

    pub fn read_attachment(&self, name: String) -> CommResult<Vec<u8>> {
        self.with(|s| s.read_attachment(&name))
    }

    // Walls

    pub fn walls(&self) -> Vec<NoteWall> {
        self.view(|s| s.walls()).into_iter().map(Into::into).collect()
    }

    pub fn default_wall_id(&self) -> String {
        self.view(|s| s.default_wall_id())
    }

    pub fn wall_of(&self, name: String) -> String {
        self.view(|s| s.wall_of(&name))
    }

    pub fn create_wall(&self, title: String) -> CommResult<NoteWall> {
        self.with(|s| s.create_wall(&title)).map(Into::into)
    }

    pub fn rename_wall(&self, id: String, title: String) -> CommResult<()> {
        self.with(|s| s.rename_wall(&id, &title))
    }

    /// Deletes a wall; its cards move to the first wall.
    pub fn delete_wall(&self, id: String) -> CommResult<()> {
        self.with(|s| s.delete_wall(&id))
    }

    pub fn move_to_wall(&self, name: String, wall_id: String) -> CommResult<()> {
        self.with(|s| s.move_to_wall(&name, &wall_id))
    }

    pub fn wall_board(&self, wall_id: String) -> CommResult<NoteBoard> {
        self.with(|s| s.wall_board(&wall_id)).map(Into::into)
    }

    pub fn card_rect(&self, name: String) -> NoteRect {
        let (p, size) = self.view(|s| s.card_rect(&name));
        NoteRect { x: p.x, y: p.y, width: size.width, height: size.height }
    }

    pub fn move_card(&self, name: String, x: f64, y: f64) -> CommResult<()> {
        self.with(|s| s.move_card(&name, x, y))
    }

    pub fn resize_card(&self, name: String, width: f64, height: f64) -> CommResult<()> {
        self.with(|s| s.resize_card(&name, width, height))
    }

    /// Lays the wall's cards out in a grid.
    pub fn arrange_wall(&self, wall_id: String) -> CommResult<()> {
        self.with(|s| s.arrange_wall(&wall_id))
    }

    // Connections

    pub fn is_connected(&self, a: String, b: String) -> bool {
        self.view(|s| s.is_connected(&a, &b))
    }

    /// Connects two cards (adds a "See [[b]]" link); false when they already were.
    pub fn connect(&self, a: String, b: String) -> CommResult<bool> {
        self.with(|s| s.connect(&a, &b))
    }

    pub fn disconnect(&self, a: String, b: String) -> CommResult<bool> {
        self.with(|s| s.disconnect(&a, &b))
    }

    /// Returns whether they are connected afterwards.
    pub fn toggle_connection(&self, a: String, b: String) -> CommResult<bool> {
        self.with(|s| s.toggle_connection(&a, &b))
    }

    // Groups

    #[allow(clippy::too_many_arguments)]
    pub fn create_group(
        &self,
        title: String,
        tint: NoteTint,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        wall_id: String,
    ) -> CommResult<NoteGroup> {
        self.with(|s| s.create_group(&title, tint.into(), x, y, width, height, &wall_id)).map(Into::into)
    }

    /// The cards inside the group's frame.
    pub fn group_members(&self, id: String) -> CommResult<Vec<String>> {
        self.with(|s| s.group_members(&id))
    }

    /// Moves the frame and its cards.
    pub fn move_group(&self, id: String, dx: f64, dy: f64) -> CommResult<()> {
        self.with(|s| s.move_group(&id, dx, dy))
    }

    pub fn resize_group(&self, id: String, width: f64, height: f64) -> CommResult<()> {
        self.with(|s| s.resize_group(&id, width, height))
    }

    pub fn rename_group(&self, id: String, title: String) -> CommResult<()> {
        self.with(|s| s.rename_group(&id, &title))
    }

    pub fn set_group_tint(&self, id: String, tint: NoteTint) -> CommResult<()> {
        self.with(|s| s.set_group_tint(&id, tint.into()))
    }

    /// Removes the frame (the cards stay).
    pub fn delete_group(&self, id: String) -> CommResult<()> {
        self.with(|s| s.delete_group(&id))
    }

    // Import and export

    /// Imports a file by name: Markdown/text, `.enex` (Evernote), `.zip` (a folder: one wall per folder, or a NOT42
    /// archive with its layout); anything else becomes a file card. `wall_id` "" = the first wall.
    pub fn import_file(
        &self,
        name: String,
        data: Vec<u8>,
        modified_ms: Option<i64>,
        wall_id: String,
    ) -> CommResult<NoteImportReport> {
        self.with(|s| s.import_file(&name, &data, modified_ms, &wall_id)).map(Into::into)
    }

    /// Imports a file or folder on disk (an Obsidian vault, a Bear export).
    pub fn import_path(&self, path: String, wall_id: String) -> CommResult<NoteImportReport> {
        self.with(|s| s.import_path(&path, &wall_id)).map(Into::into)
    }

    pub fn export_note(&self, name: String, format: NoteExportFormat) -> CommResult<Vec<u8>> {
        self.with(|s| s.export_note(&name, format.into()))
    }

    /// The file name to suggest for `export_note`.
    pub fn export_file_name(&self, name: String, format: NoteExportFormat) -> String {
        self.view(|s| s.export_file_name(&name, format.into()))
    }

    /// One wall (Some) or everything as a NOT42 zip archive (the iOS manifest; the Mac reads it as folders).
    pub fn export_archive(&self, wall_id: Option<String>, name: String) -> CommResult<Vec<u8>> {
        self.with(|s| s.export_archive(wall_id.as_deref(), &name))
    }

    /// Writes the archive's files into a folder; returns the number of files.
    pub fn export_to_folder(&self, dest: String, wall_id: Option<String>, name: String) -> CommResult<i64> {
        self.with(|s| s.export_to_folder(&dest, wall_id.as_deref(), &name))
    }
}

// MARK: - Without a store

/// Markdown rendered as blocks.
#[uniffi::export]
pub fn notes_markdown_blocks(text: String) -> Vec<NoteBlock> {
    core::parse_blocks(&text).into_iter().map(Into::into).collect()
}

/// Markdown as a standalone HTML page.
#[uniffi::export]
pub fn notes_markdown_html(text: String, title: String) -> String {
    core::note_to_html(&text, &title)
}

#[uniffi::export]
pub fn notes_markdown_tasks(text: String) -> Vec<NoteTask> {
    core::markdown::tasks(&text).into_iter().map(Into::into).collect()
}

/// The text with task `index` ticked or unticked; None when there is no such task.
#[uniffi::export]
pub fn notes_markdown_toggle_task(text: String, index: i64) -> Option<String> {
    core::markdown::toggle_task(&text, index)
}

/// The title a note shows: front-matter title, first "# " heading, else the file name stem.
#[uniffi::export]
pub fn notes_markdown_title(text: String, stem: String) -> String {
    core::markdown::title(&text, &stem)
}

/// Markdown without marks.
#[uniffi::export]
pub fn notes_markdown_plain_text(text: String) -> String {
    core::markdown::plain_text(&text)
}

#[cfg(test)]
#[path = "notes_tests.rs"]
mod tests;
