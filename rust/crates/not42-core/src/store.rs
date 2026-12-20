//! The notes folder: `.md` files plus `.not42-meta.json`, on a [`NoteFs`] (disk or memory).
//!
//! Layout (the Mac's and iOS's): `Notes/*.md`, `Notes/.not42-meta.json`, `Notes/attachments/` (files that notes
//! link to), `Files/` (files of file cards). This crate adds `Notes/.trash/` (deleted notes, with
//! `.not42-trash.json` keeping their colours, walls and positions for restoring); hidden, so the Apple apps and
//! Obsidian skip it.

use crate::blocks;
use crate::env::Environment;
use crate::error::{NotError, NotResult};
use crate::import::{self, ArchiveManifest, ImportFile, ImportFormat, ImportedNote, ManifestCard, ManifestFrame};
use crate::markdown::{self, NoteSummary};
use crate::model::*;
use crate::sync::{self, SyncAction, SyncActionKind, SyncReport, SyncState};
use crate::util::{self, clean_stem, join, percent_decode, percent_encode_path, safe_name, split_ext};
use crate::vfs::NoteFs;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

/// Name of the meta file inside the notes folder.
pub const META_FILE: &str = ".not42-meta.json";
/// The trash folder inside the notes folder.
pub const TRASH_DIR: &str = ".trash";
/// The trash index inside the trash folder.
pub const TRASH_INDEX: &str = ".not42-trash.json";
/// Linked files of notes (`attachments/<name>` in Markdown links).
pub const ATTACHMENTS_DIR: &str = "attachments";

/// Where the parts of a store are, relative to its file-system root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreLayout {
    /// The folder of `.md` files and `.not42-meta.json` ("" = the root).
    pub notes_dir: String,
    /// The folder of file-card files.
    pub files_dir: String,
}

impl StoreLayout {
    /// The Apple apps' data folder: `Notes/` and `Files/` side by side.
    pub fn apple() -> Self {
        StoreLayout { notes_dir: "Notes".into(), files_dir: "Files".into() }
    }

    /// One self-contained folder (for a cloud-synced folder): notes at the top, file-card files in `attachments/`.
    pub fn single_folder() -> Self {
        StoreLayout { notes_dir: String::new(), files_dir: ATTACHMENTS_DIR.into() }
    }
}

/// A new note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct NewNote {
    /// Title (also the file name). Empty: [`Labels::new_note`].
    pub title: String,
    /// Markdown text; `None` gives the Mac's starting text for the kind.
    pub body: Option<String>,
    pub kind: NoteKind,
    pub tint: Tint,
    /// The bookmark of a link card ("" when none).
    pub link_url: String,
    /// The wall ("" = the first wall).
    pub wall_id: String,
    /// The card position (`None`: the next grid place).
    pub position: Option<WallPoint>,
}

/// What an import added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ImportReport {
    /// Notes written.
    pub notes: i64,
    /// File cards made.
    pub files: i64,
    /// Entries that could not be read.
    pub skipped: i64,
    /// File names of the new notes.
    pub created: Vec<String>,
}

/// Export formats of one note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportFormat {
    /// The note's Markdown (a file card also links its file, as on the Mac).
    Markdown,
    /// Plain text without Markdown marks.
    Text,
    /// A standalone HTML page.
    Html,
}

/// A file of an export (path inside the archive or folder).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportFile {
    pub path: String,
    pub data: Vec<u8>,
}

/// A `[[link]]` of a note and the note it opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkRef {
    pub target: String,
    /// The linked note's file name ("" when no note has that name or title).
    pub file_name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct TrashRecord {
    trash_name: String,
    original_name: String,
    deleted_ms: i64,
    #[serde(default)]
    tint: Option<Tint>,
    #[serde(default)]
    kind: Option<NoteKind>,
    #[serde(default)]
    link_url: Option<String>,
    #[serde(default)]
    attachment: Option<FileAttachment>,
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    wall_id: Option<String>,
    #[serde(default)]
    position: Option<WallPoint>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct TrashIndex {
    #[serde(default)]
    items: Vec<TrashRecord>,
}

struct Cached {
    text: String,
    modified_ms: i64,
    size: u64,
    summary: NoteSummary,
}

/// The notes engine over one folder. Notes are identified by file name ("Name.md").
pub struct NotesStore {
    fs: Box<dyn NoteFs>,
    layout: StoreLayout,
    env: Box<dyn Environment>,
    now_override: Option<i64>,
    labels: Labels,
    meta: Meta,
    /// (modified, size) of the meta file as last read or written.
    meta_stamp: Option<(i64, u64)>,
    /// The meta file's bytes when it could not be read (kept as a copy before it is first rewritten).
    meta_unreadable: Option<Vec<u8>>,
    walls_defaulted: bool,
    notes: BTreeMap<String, Cached>,
}

fn grid_point(idx: usize, columns: usize) -> WallPoint {
    WallPoint { x: 64.0 + (idx % columns) as f64 * 290.0, y: 84.0 + (idx / columns) as f64 * 230.0 }
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("valid regex"))
}

/// Names in `](attachments/NAME)` links of a text (percent-decoded, in order, distinct).
pub fn linked_attachment_names(text: &str) -> Vec<String> {
    static LINK: OnceLock<Regex> = OnceLock::new();
    let mut out: Vec<String> = Vec::new();
    for c in re(&LINK, r"\]\(attachments/([^)\s]+)\)").captures_iter(text) {
        let name = percent_decode(&c[1]);
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

fn check_note_name(name: &str) -> NotResult<()> {
    let ok = !name.is_empty()
        && !name.contains(['/', '\\'])
        && !name.starts_with('.')
        && split_ext(name).1.eq_ignore_ascii_case("md");
    if ok {
        Ok(())
    } else {
        Err(NotError::Invalid(format!("not a note file name: {name}")))
    }
}

impl NotesStore {
    // MARK: Opening

    /// A store on any file system and layout.
    pub fn with_fs(fs: Box<dyn NoteFs>, layout: StoreLayout, env: Box<dyn Environment>) -> NotResult<NotesStore> {
        let mut s = NotesStore {
            fs,
            layout,
            env,
            now_override: None,
            labels: Labels::default(),
            meta: Meta::default(),
            meta_stamp: None,
            meta_unreadable: None,
            walls_defaulted: false,
            notes: BTreeMap::new(),
        };
        s.fs.create_dir_all(&s.layout.notes_dir.clone())?;
        s.load_meta();
        s.rescan()?;
        Ok(s)
    }

    /// An empty store in memory (the browser; tests). The clock starts at `now_ms`; identifiers follow `seed`.
    pub fn in_memory(now_ms: i64, seed: u64) -> NotesStore {
        Self::with_fs(
            Box::new(crate::vfs::MemFs::new()),
            StoreLayout::apple(),
            Box::new(crate::env::ManualEnvironment::new(now_ms, seed)),
        )
        .expect("memory store opens")
    }

    /// A folder of `.md` files (a synced folder, an Obsidian vault, or the Apple apps' `Notes` folder). File-card
    /// files go to `attachments/` inside it, unless the folder is named `Notes` and has a sibling `Files` folder
    /// (the Apple data layout), whose `Files` is then used.
    #[cfg(all(feature = "fs", not(target_arch = "wasm32")))]
    pub fn open(folder: impl AsRef<std::path::Path>) -> NotResult<NotesStore> {
        let folder = folder.as_ref();
        let apple = folder.file_name().is_some_and(|n| n == "Notes")
            && folder.parent().is_some_and(|p| p.join("Files").is_dir());
        if apple {
            let root = folder.parent().expect("has parent");
            return Self::open_root(root);
        }
        Self::with_fs(
            Box::new(crate::vfs::DiskFs::new(folder)),
            StoreLayout::single_folder(),
            Box::new(crate::env::SystemEnvironment::default()),
        )
    }

    /// The Apple apps' data folder (`NOT42/` with `Notes/` and `Files/`).
    #[cfg(all(feature = "fs", not(target_arch = "wasm32")))]
    pub fn open_root(root: impl AsRef<std::path::Path>) -> NotResult<NotesStore> {
        let mut s = Self::with_fs(
            Box::new(crate::vfs::DiskFs::new(root.as_ref())),
            StoreLayout::apple(),
            Box::new(crate::env::SystemEnvironment::default()),
        )?;
        s.fs.create_dir_all("Files")?;
        Ok(s)
    }

    /// Replaces the clock and identifier source.
    pub fn set_environment(&mut self, env: Box<dyn Environment>) {
        self.env = env;
    }

    /// Fixes the clock at `ms` (`None` returns to the environment's clock). For hosts that pass the time in.
    pub fn set_now(&mut self, ms: Option<i64>) {
        self.now_override = ms;
    }

    /// Sets the interface words written into files. Renames the default wall when the folder had none.
    pub fn set_labels(&mut self, labels: Labels) {
        if self.walls_defaulted {
            if let Some(w) = self.meta.walls.as_mut().and_then(|w| w.first_mut()) {
                w.title = labels.my_wall.clone();
            }
        }
        self.labels = labels;
    }

    pub fn labels(&self) -> &Labels {
        &self.labels
    }

    pub fn layout(&self) -> &StoreLayout {
        &self.layout
    }

    /// The meta as held in memory.
    pub fn meta(&self) -> &Meta {
        &self.meta
    }

    /// The absolute folder of the notes on disk (`None` in memory).
    pub fn notes_folder(&self) -> Option<String> {
        self.fs.absolute(&self.layout.notes_dir)
    }

    fn now(&mut self) -> i64 {
        match self.now_override {
            Some(t) => t,
            None => self.env.now_ms(),
        }
    }

    // MARK: Paths

    fn note_path(&self, name: &str) -> String {
        join(&self.layout.notes_dir, name)
    }
    fn meta_path(&self) -> String {
        join(&self.layout.notes_dir, META_FILE)
    }
    fn attachments_dir(&self) -> String {
        join(&self.layout.notes_dir, ATTACHMENTS_DIR)
    }
    fn trash_dir(&self) -> String {
        join(&self.layout.notes_dir, TRASH_DIR)
    }

    // MARK: Meta

    fn load_meta(&mut self) {
        let path = self.meta_path();
        self.meta = Meta::default();
        self.meta_stamp = None;
        if let Some(st) = self.fs.stat(&path) {
            self.meta_stamp = Some((st.modified_ms, st.size));
            if let Ok(bytes) = self.fs.read(&path) {
                match Meta::from_json(&bytes) {
                    Ok(m) => self.meta = m,
                    Err(_) => self.meta_unreadable = Some(bytes),
                }
            }
        }
        self.walls_defaulted = false;
        if self.meta.walls.as_ref().is_none_or(|w| w.is_empty()) {
            self.meta.walls = Some(vec![Wall { id: "main".into(), title: self.labels.my_wall.clone() }]);
            self.walls_defaulted = true;
        }
    }

    fn save_meta(&mut self) -> NotResult<()> {
        let now = self.now();
        if let Some(bad) = self.meta_unreadable.take() {
            let copy = join(&self.layout.notes_dir, ".not42-meta.unreadable.json");
            if !self.fs.exists(&copy) {
                self.fs.write_atomic(&copy, &bad, now)?;
            }
        }
        let set: BTreeSet<String> = self.meta.pinned.drain(..).collect();
        self.meta.pinned = set.into_iter().collect();
        let path = self.meta_path();
        self.fs.write_atomic(&path, &self.meta.to_json(), now)?;
        self.meta_stamp = self.fs.stat(&path).map(|s| (s.modified_ms, s.size));
        self.walls_defaulted = false;
        Ok(())
    }

    // MARK: Scanning ("sync" with whatever changes the folder: cloud drives, other apps)

    /// Reads what changed on disk since the last scan (by modification time and size) and the meta file when
    /// another app rewrote it. Notes without a wall position get one (the Mac does the same on load).
    pub fn rescan(&mut self) -> NotResult<ChangeSet> {
        let mut cs = ChangeSet::default();
        let meta_now = self.fs.stat(&self.meta_path()).map(|s| (s.modified_ms, s.size));
        if meta_now != self.meta_stamp {
            self.load_meta();
            cs.meta_reloaded = true;
        }
        let entries = self.fs.list(&self.layout.notes_dir.clone())?;
        let mut seen = BTreeSet::new();
        for e in entries {
            if e.is_dir || e.name.starts_with('.') || !split_ext(&e.name).1.eq_ignore_ascii_case("md") {
                continue;
            }
            seen.insert(e.name.clone());
            let same = self.notes.get(&e.name).is_some_and(|c| c.modified_ms == e.modified_ms && c.size == e.size);
            if same {
                continue;
            }
            let Ok(bytes) = self.fs.read(&self.note_path(&e.name)) else { continue };
            let text = util::decode_text(&bytes);
            let stem = split_ext(&e.name).0.to_string();
            let summary = markdown::summarize(&text, &stem);
            let existed = self.notes.insert(e.name.clone(), Cached { text, modified_ms: e.modified_ms, size: e.size, summary });
            if existed.is_some() {
                cs.modified.push(e.name);
            } else {
                cs.added.push(e.name);
            }
        }
        let gone: Vec<String> = self.notes.keys().filter(|k| !seen.contains(*k)).cloned().collect();
        for g in gone {
            self.notes.remove(&g);
            cs.removed.push(g);
        }
        // Positions for new cards.
        let order: Vec<String> = self.sorted_names(SortOrder::ModifiedNewest, true);
        let mut changed = false;
        for (idx, n) in order.iter().enumerate() {
            if !self.meta.positions.contains_key(n) {
                self.meta.positions.insert(n.clone(), grid_point(idx, 3));
                changed = true;
            }
        }
        if changed {
            self.save_meta()?;
        }
        Ok(cs)
    }

    fn refresh(&mut self, name: &str) -> NotResult<()> {
        let path = self.note_path(name);
        let st = self.fs.stat(&path).ok_or_else(|| NotError::NotFound(name.to_string()))?;
        let text = util::decode_text(&self.fs.read(&path)?);
        let summary = markdown::summarize(&text, split_ext(name).0);
        self.notes.insert(name.to_string(), Cached { text, modified_ms: st.modified_ms, size: st.size, summary });
        Ok(())
    }

    // MARK: Listing

    fn info(&self, name: &str, c: &Cached) -> NoteInfo {
        let attachment = self.meta.attachments.get(name).cloned();
        let meta_url = self.meta.link_urls.get(name).cloned().unwrap_or_default();
        let kind = self
            .meta
            .kinds
            .get(name)
            .copied()
            .unwrap_or_else(|| markdown::infer_kind(&c.text, attachment.is_some(), &meta_url));
        NoteInfo {
            file_name: name.to_string(),
            title: c.summary.title.clone(),
            kind,
            tint: self.meta.tints.get(name).copied().unwrap_or_default(),
            pinned: self.meta.pinned.iter().any(|p| p == name),
            tags: c.summary.tags.clone(),
            links: c.summary.links.clone(),
            link_url: if meta_url.is_empty() { c.summary.first_url.clone() } else { meta_url },
            attachment,
            open_tasks: c.summary.open_tasks,
            done_tasks: c.summary.done_tasks,
            modified_ms: c.modified_ms,
            size: c.size as i64,
            excerpt: c.summary.excerpt.clone(),
            wall_id: self.wall_of(name),
        }
    }

    fn sorted_names(&self, order: SortOrder, pinned_first: bool) -> Vec<String> {
        let mut v: Vec<(&String, &Cached)> = self.notes.iter().collect();
        let pinned = |n: &str| self.meta.pinned.iter().any(|p| p == n);
        v.sort_by(|a, b| {
            if pinned_first {
                let (pa, pb) = (pinned(a.0), pinned(b.0));
                if pa != pb {
                    return pb.cmp(&pa);
                }
            }
            let ord = match order {
                SortOrder::ModifiedNewest => b.1.modified_ms.cmp(&a.1.modified_ms),
                SortOrder::ModifiedOldest => a.1.modified_ms.cmp(&b.1.modified_ms),
                SortOrder::TitleAscending => a.1.summary.title.to_lowercase().cmp(&b.1.summary.title.to_lowercase()),
                SortOrder::TitleDescending => b.1.summary.title.to_lowercase().cmp(&a.1.summary.title.to_lowercase()),
            };
            ord.then_with(|| a.0.cmp(b.0))
        });
        v.into_iter().map(|(n, _)| n.clone()).collect()
    }

    /// Every note, pinned first, newest change first (the Mac's order).
    pub fn notes(&self) -> Vec<NoteInfo> {
        self.list(&NoteFilter { pinned_first: true, ..NoteFilter::default() })
    }

    /// Notes matching a filter, in its order.
    pub fn list(&self, filter: &NoteFilter) -> Vec<NoteInfo> {
        let tag = filter.tag.trim_start_matches('#').to_lowercase();
        let q = filter.search.trim().to_lowercase();
        self.sorted_names(filter.sort, filter.pinned_first)
            .into_iter()
            .filter_map(|n| {
                let c = self.notes.get(&n)?;
                let info = self.info(&n, c);
                if !filter.wall_id.is_empty() && info.wall_id != filter.wall_id {
                    return None;
                }
                if !tag.is_empty() && !info.tags.contains(&tag) {
                    return None;
                }
                if filter.kind.is_some_and(|k| k != info.kind) {
                    return None;
                }
                if !q.is_empty() && !self.matches(&info, &c.text, &q) {
                    return None;
                }
                Some(info)
            })
            .collect()
    }

    fn matches(&self, info: &NoteInfo, text: &str, q: &str) -> bool {
        info.title.to_lowercase().contains(q)
            || text.to_lowercase().contains(q)
            || info.attachment.as_ref().is_some_and(|a| a.original_name.to_lowercase().contains(q))
    }

    /// One note.
    pub fn note(&self, name: &str) -> Option<NoteInfo> {
        self.notes.get(name).map(|c| self.info(name, c))
    }

    /// Number of notes.
    pub fn count(&self) -> usize {
        self.notes.len()
    }

    /// Case-insensitive search in titles, text and attachment names: title matches first, then newest.
    pub fn search(&self, query: &str) -> Vec<SearchHit> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<SearchHit> = self
            .notes
            .iter()
            .filter_map(|(n, c)| {
                let info = self.info(n, c);
                if !self.matches(&info, &c.text, &q) {
                    return None;
                }
                let title_match = info.title.to_lowercase().contains(&q);
                let snippet = if title_match {
                    info.excerpt.clone()
                } else {
                    c.text.lines().find(|l| l.to_lowercase().contains(&q)).map(|l| l.trim().chars().take(200).collect()).unwrap_or_else(|| info.excerpt.clone())
                };
                Some(SearchHit { file_name: n.clone(), title: info.title, snippet, title_match, modified_ms: c.modified_ms })
            })
            .collect();
        hits.sort_by(|a, b| b.title_match.cmp(&a.title_match).then(b.modified_ms.cmp(&a.modified_ms)).then(a.file_name.cmp(&b.file_name)));
        hits
    }

    /// Every tag in use, sorted.
    pub fn tags(&self) -> Vec<String> {
        let set: BTreeSet<String> = self.notes.values().flat_map(|c| c.summary.tags.iter().cloned()).collect();
        set.into_iter().collect()
    }

    // MARK: Text

    /// The note's Markdown as last read (call [`NotesStore::rescan`] to pick up outside changes).
    pub fn read(&self, name: &str) -> NotResult<String> {
        self.notes.get(name).map(|c| c.text.clone()).ok_or_else(|| NotError::NotFound(name.to_string()))
    }

    /// Replaces a note's Markdown (atomic write). Creates the file when it does not exist.
    pub fn write(&mut self, name: &str, text: &str) -> NotResult<NoteInfo> {
        check_note_name(name)?;
        let now = self.now();
        let path = self.note_path(name);
        self.fs.write_atomic(&path, text.as_bytes(), now)?;
        self.refresh(name)?;
        if !self.meta.positions.contains_key(name) {
            let idx = self.notes.len().saturating_sub(1);
            self.meta.positions.insert(name.to_string(), grid_point(idx, 3));
            self.save_meta()?;
        }
        self.note(name).ok_or_else(|| NotError::NotFound(name.to_string()))
    }

    /// A free file name for a title: "Stem.md", "Stem 2.md", … (case-insensitive, as on macOS and Windows).
    pub fn free_name(&self, stem: &str) -> String {
        self.free_name_in(&self.layout.notes_dir.clone(), &clean_stem(stem), "md")
    }

    fn free_name_in(&self, dir: &str, stem: &str, ext: &str) -> String {
        // The notes folder is known from the last scan (no listing per name: imports stay linear); other folders
        // are listed. `exists` also catches case variants on case-insensitive file systems.
        let taken: BTreeSet<String> = if dir == self.layout.notes_dir {
            self.notes.keys().map(|k| k.to_lowercase()).collect()
        } else {
            self.fs.list(dir).unwrap_or_default().into_iter().map(|e| e.name.to_lowercase()).collect()
        };
        let dot = if ext.is_empty() { String::new() } else { format!(".{ext}") };
        let mut name = format!("{stem}{dot}");
        let mut n = 2;
        while taken.contains(&name.to_lowercase()) || self.fs.exists(&join(dir, &name)) {
            name = format!("{stem} {n}{dot}");
            n += 1;
        }
        name
    }

    fn default_body(&self, kind: NoteKind, title: &str, link_url: &str, attachment: Option<&FileAttachment>) -> String {
        match kind {
            NoteKind::Note | NoteKind::Sticky => format!("# {title}\n\n"),
            NoteKind::Checklist => {
                format!("# {title}\n\n- [ ] {}\n- [ ] {}\n", self.labels.first_task, self.labels.second_task)
            }
            NoteKind::Link => format!("# {title}\n\n{}\n\n", if link_url.is_empty() { "https://" } else { link_url }),
            NoteKind::File => format!("# {title}\n\n{}\n", attachment.map(|a| a.original_name.as_str()).unwrap_or(title)),
        }
    }

    /// Creates a note (Mac `createNote`).
    pub fn create_note(&mut self, new: NewNote) -> NotResult<NoteInfo> {
        self.create_note_with(new, None)
    }

    fn create_note_with(&mut self, new: NewNote, attachment: Option<FileAttachment>) -> NotResult<NoteInfo> {
        let title = if new.title.trim().is_empty() { self.labels.new_note.clone() } else { new.title.trim().to_string() };
        let name = self.free_name(&title);
        let body = new.body.clone().unwrap_or_else(|| self.default_body(new.kind, &title, &new.link_url, attachment.as_ref()));
        let wall = self.valid_wall(&new.wall_id);
        let idx = self.notes.len();
        self.meta.tints.insert(name.clone(), new.tint);
        self.meta.kinds.insert(name.clone(), new.kind);
        self.meta.note_walls.get_or_insert_with(BTreeMap::new).insert(name.clone(), wall);
        if !new.link_url.is_empty() {
            self.meta.link_urls.insert(name.clone(), new.link_url.clone());
        }
        if let Some(a) = attachment {
            self.meta.attachments.insert(name.clone(), a);
        }
        self.meta.positions.insert(name.clone(), new.position.unwrap_or_else(|| grid_point(idx, 3)));
        self.save_meta()?;
        self.write(&name, &body)
    }

    /// Renames a note's file (its meta, wall place and connections follow). Returns the new file name.
    pub fn rename_note(&mut self, name: &str, new_stem: &str) -> NotResult<String> {
        self.require(name)?;
        let stem = clean_stem(new_stem);
        if split_ext(name).0 == stem {
            return Ok(name.to_string());
        }
        let new_name = self.free_name(&stem);
        self.fs.rename(&self.note_path(name), &self.note_path(&new_name))?;
        self.meta.rekey(name, &new_name);
        if let Some(c) = self.notes.remove(name) {
            self.notes.insert(new_name.clone(), c);
        }
        self.refresh(&new_name)?;
        self.save_meta()?;
        Ok(new_name)
    }

    /// Changes the title inside the Markdown (front-matter title, first heading, or a new heading).
    pub fn set_title(&mut self, name: &str, title: &str) -> NotResult<NoteInfo> {
        let text = markdown::set_title(&self.read(name)?, title);
        self.write(name, &text)
    }

    fn require(&self, name: &str) -> NotResult<()> {
        if self.notes.contains_key(name) {
            Ok(())
        } else {
            Err(NotError::NotFound(name.to_string()))
        }
    }

    // MARK: Trash

    fn load_trash(&self) -> TrashIndex {
        self.fs
            .read(&join(&self.trash_dir(), TRASH_INDEX))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save_trash(&mut self, t: &TrashIndex) -> NotResult<()> {
        let now = self.now();
        let path = join(&self.trash_dir(), TRASH_INDEX);
        self.fs.write_atomic(&path, &serde_json::to_vec_pretty(t).unwrap_or_default(), now)
    }

    /// Moves a note to `.trash/` (its colour, wall and position are kept for [`NotesStore::restore_note`]).
    /// The Mac deletes outright; its folder scan does not see the hidden trash.
    pub fn delete_note(&mut self, name: &str) -> NotResult<()> {
        self.require(name)?;
        let now = self.now();
        let trash = self.trash_dir();
        self.fs.create_dir_all(&trash)?;
        let (stem, _) = split_ext(name);
        let trash_name = self.free_name_in(&trash, stem, "md");
        self.fs.rename(&self.note_path(name), &join(&trash, &trash_name))?;
        let rec = TrashRecord {
            trash_name: trash_name.clone(),
            original_name: name.to_string(),
            deleted_ms: now,
            tint: self.meta.tints.get(name).copied(),
            kind: self.meta.kinds.get(name).copied(),
            link_url: self.meta.link_urls.get(name).cloned(),
            attachment: self.meta.attachments.get(name).cloned(),
            pinned: self.meta.pinned.iter().any(|p| p == name),
            wall_id: self.meta.note_walls.as_ref().and_then(|m| m.get(name).cloned()),
            position: self.meta.positions.get(name).copied(),
        };
        let mut idx = self.load_trash();
        idx.items.retain(|r| r.trash_name != trash_name);
        idx.items.push(rec);
        self.save_trash(&idx)?;
        self.meta.forget(name);
        self.notes.remove(name);
        self.save_meta()
    }

    /// Notes in the trash, newest deletion first.
    pub fn trash(&self) -> Vec<TrashedNote> {
        let idx = self.load_trash();
        let mut out: Vec<TrashedNote> = self
            .fs
            .list(&self.trash_dir())
            .unwrap_or_default()
            .into_iter()
            .filter(|e| !e.is_dir && !e.name.starts_with('.') && split_ext(&e.name).1.eq_ignore_ascii_case("md"))
            .map(|e| {
                let rec = idx.items.iter().find(|r| r.trash_name == e.name);
                let text = self.fs.read(&join(&self.trash_dir(), &e.name)).map(|b| util::decode_text(&b)).unwrap_or_default();
                let original = rec.map(|r| r.original_name.clone()).unwrap_or_else(|| e.name.clone());
                TrashedNote {
                    title: markdown::title(&text, split_ext(&original).0),
                    trash_name: e.name.clone(),
                    original_name: original,
                    deleted_ms: rec.map(|r| r.deleted_ms).unwrap_or(e.modified_ms),
                }
            })
            .collect();
        out.sort_by(|a, b| b.deleted_ms.cmp(&a.deleted_ms).then(a.trash_name.cmp(&b.trash_name)));
        out
    }

    /// Puts a trashed note back (under its old name when free). Returns its file name.
    pub fn restore_note(&mut self, trash_name: &str) -> NotResult<String> {
        let from = join(&self.trash_dir(), trash_name);
        if !self.fs.exists(&from) {
            return Err(NotError::NotFound(trash_name.to_string()));
        }
        let mut idx = self.load_trash();
        let rec = idx.items.iter().position(|r| r.trash_name == trash_name).map(|i| idx.items.remove(i));
        let original = rec.as_ref().map(|r| r.original_name.clone()).unwrap_or_else(|| trash_name.to_string());
        let name = self.free_name(split_ext(&original).0);
        self.fs.rename(&from, &self.note_path(&name))?;
        if let Some(r) = rec {
            if let Some(t) = r.tint {
                self.meta.tints.insert(name.clone(), t);
            }
            if let Some(k) = r.kind {
                self.meta.kinds.insert(name.clone(), k);
            }
            if let Some(u) = r.link_url {
                self.meta.link_urls.insert(name.clone(), u);
            }
            if let Some(a) = r.attachment {
                self.meta.attachments.insert(name.clone(), a);
            }
            if r.pinned {
                self.meta.pinned.push(name.clone());
            }
            if let Some(w) = r.wall_id {
                let w = self.valid_wall(&w);
                self.meta.note_walls.get_or_insert_with(BTreeMap::new).insert(name.clone(), w);
            }
            if let Some(p) = r.position {
                self.meta.positions.insert(name.clone(), p);
            }
        }
        self.save_trash(&idx)?;
        self.refresh(&name)?;
        self.save_meta()?;
        Ok(name)
    }

    /// Deletes the trash for good (also the files of trashed file cards stored in the files folder).
    pub fn empty_trash(&mut self) -> NotResult<i64> {
        let mut n = 0;
        for t in self.trash() {
            self.purge(&t.trash_name)?;
            n += 1;
        }
        let idx = TrashIndex::default();
        self.save_trash(&idx)?;
        Ok(n)
    }

    /// Deletes one trashed note for good.
    pub fn delete_from_trash(&mut self, trash_name: &str) -> NotResult<()> {
        self.purge(trash_name)?;
        let mut idx = self.load_trash();
        idx.items.retain(|r| r.trash_name != trash_name);
        self.save_trash(&idx)
    }

    fn purge(&mut self, trash_name: &str) -> NotResult<()> {
        let idx = self.load_trash();
        if let Some(a) = idx.items.iter().find(|r| r.trash_name == trash_name).and_then(|r| r.attachment.clone()) {
            if let Some(p) = self.resolve_attachment(&a) {
                let in_files = p.starts_with(&format!("{}/", self.layout.files_dir))
                    || self.fs.absolute(&self.layout.files_dir).is_some_and(|abs| p.starts_with(&abs));
                let shared = self.meta.attachments.values().any(|o| o.stored_path == a.stored_path);
                if in_files && !shared {
                    let _ = self.fs.remove_file(&p);
                }
            }
        }
        self.fs.remove_file(&join(&self.trash_dir(), trash_name))
    }

    // MARK: Meta of notes

    pub fn set_pinned(&mut self, name: &str, pinned: bool) -> NotResult<()> {
        self.require(name)?;
        self.meta.pinned.retain(|p| p != name);
        if pinned {
            self.meta.pinned.push(name.to_string());
        }
        self.save_meta()
    }

    /// Pins or unpins; returns the new state.
    pub fn toggle_pin(&mut self, name: &str) -> NotResult<bool> {
        let now = !self.meta.pinned.iter().any(|p| p == name);
        self.set_pinned(name, now)?;
        Ok(now)
    }

    pub fn set_tint(&mut self, name: &str, tint: Tint) -> NotResult<()> {
        self.require(name)?;
        self.meta.tints.insert(name.to_string(), tint);
        self.save_meta()
    }

    pub fn set_kind(&mut self, name: &str, kind: NoteKind) -> NotResult<()> {
        self.require(name)?;
        self.meta.kinds.insert(name.to_string(), kind);
        self.save_meta()
    }

    /// Sets a link card's address ("" removes it).
    pub fn set_link_url(&mut self, name: &str, url: &str) -> NotResult<()> {
        self.require(name)?;
        if url.is_empty() {
            self.meta.link_urls.remove(name);
        } else {
            self.meta.link_urls.insert(name.to_string(), url.to_string());
        }
        self.save_meta()
    }

    // MARK: Tasks

    /// Checks or unchecks task number `index` of a note (in its Markdown) and saves.
    pub fn toggle_task(&mut self, name: &str, index: i64) -> NotResult<NoteInfo> {
        let text = markdown::toggle_task(&self.read(name)?, index)
            .ok_or_else(|| NotError::NotFound(format!("task {index} in {name}")))?;
        self.write(name, &text)
    }

    /// Sets task number `index` of a note.
    pub fn set_task(&mut self, name: &str, index: i64, checked: bool) -> NotResult<NoteInfo> {
        let text = markdown::set_task(&self.read(name)?, index, checked)
            .ok_or_else(|| NotError::NotFound(format!("task {index} in {name}")))?;
        self.write(name, &text)
    }

    /// Adds "- [ ] task" at the end of a note.
    pub fn append_task(&mut self, name: &str, task: &str) -> NotResult<NoteInfo> {
        let text = markdown::append_task(&self.read(name)?, task);
        self.write(name, &text)
    }

    /// The note's tasks.
    pub fn tasks(&self, name: &str) -> NotResult<Vec<markdown::TaskItem>> {
        Ok(markdown::tasks(&self.read(name)?))
    }

    /// The note's blocks for a renderer.
    pub fn blocks(&self, name: &str) -> NotResult<Vec<blocks::Block>> {
        Ok(blocks::parse_blocks(&self.read(name)?))
    }

    /// The note's heading outline.
    pub fn outline(&self, name: &str) -> NotResult<Vec<markdown::Heading>> {
        Ok(markdown::outline(&self.read(name)?))
    }

    // MARK: Links

    /// The note a `[[target]]` opens: same file name (without `.md`), else same title; case-insensitive.
    pub fn resolve_link(&self, target: &str) -> Option<String> {
        let t = markdown::wiki_link_target(target).to_lowercase();
        if t.is_empty() {
            return None;
        }
        let t_stem = t.strip_suffix(".md").unwrap_or(&t).to_string();
        self.notes
            .keys()
            .find(|n| split_ext(n).0.to_lowercase() == t_stem)
            .or_else(|| self.notes.iter().find(|(_, c)| c.summary.title.to_lowercase() == t).map(|(n, _)| n))
            .cloned()
    }

    /// The `[[links]]` of a note with the notes they open.
    pub fn links_of(&self, name: &str) -> NotResult<Vec<LinkRef>> {
        let c = self.notes.get(name).ok_or_else(|| NotError::NotFound(name.to_string()))?;
        Ok(c.summary.links.iter().map(|t| LinkRef { target: t.clone(), file_name: self.resolve_link(t).unwrap_or_default() }).collect())
    }

    /// Notes that link to this one (by its title or file name), newest first.
    pub fn backlinks(&self, name: &str) -> NotResult<Vec<NoteInfo>> {
        self.require(name)?;
        let mut out: Vec<NoteInfo> = self
            .notes
            .iter()
            .filter(|(n, c)| *n != name && c.summary.links.iter().any(|t| self.resolve_link(t).as_deref() == Some(name)))
            .map(|(n, c)| self.info(n, c))
            .collect();
        out.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms).then(a.file_name.cmp(&b.file_name)));
        Ok(out)
    }

    // MARK: Files

    /// Where a file card's file is: its stored path, else by name in the files folder, else in `attachments/`.
    pub fn resolve_attachment(&self, a: &FileAttachment) -> Option<String> {
        if !a.stored_path.is_empty() && self.fs.exists(&a.stored_path) {
            return Some(a.stored_path.clone());
        }
        let base = util::file_name(&a.stored_path);
        [join(&self.layout.files_dir, base), join(&self.attachments_dir(), base), join(&self.attachments_dir(), &a.original_name)]
            .into_iter()
            .find(|p| !base.is_empty() && self.fs.exists(p))
    }

    /// The bytes of a file card's file.
    pub fn read_file_card(&self, name: &str) -> NotResult<Vec<u8>> {
        let a = self.meta.attachments.get(name).ok_or_else(|| NotError::NotFound(format!("file of {name}")))?;
        let p = self.resolve_attachment(a).ok_or_else(|| NotError::NotFound(a.stored_path.clone()))?;
        self.fs.read(&p)
    }

    /// The absolute path of a file card's file on disk (`None` in memory or when missing).
    pub fn file_card_path(&self, name: &str) -> Option<String> {
        let a = self.meta.attachments.get(name)?;
        self.resolve_attachment(a).and_then(|p| self.fs.absolute(&p))
    }

    /// Copies any file into the files folder and puts a file card for it on a wall (Mac `attachAnyFile`).
    pub fn attach_file(&mut self, original_name: &str, data: &[u8], wall_id: &str, position: Option<WallPoint>) -> NotResult<NoteInfo> {
        let original = util::file_name(original_name).to_string();
        if original.is_empty() {
            return Err(NotError::Invalid("empty file name".into()));
        }
        let id = self.env.new_id();
        let stored = join(&self.layout.files_dir, &format!("{}-{}", &id[..8.min(id.len())], original));
        let now = self.now();
        self.fs.write_atomic(&stored, data, now)?;
        let (stem, ext) = split_ext(&original);
        let att = FileAttachment {
            stored_path: self.fs.absolute(&stored).unwrap_or_else(|| stored.clone()),
            original_name: original.clone(),
            file_extension: if ext.is_empty() { "FILE".into() } else { ext.to_uppercase() },
            byte_size: data.len() as i64,
            is_image: util::is_image_name(&original),
        };
        let size = util::byte_count(data.len() as i64);
        let new = NewNote {
            title: if stem.is_empty() { original.clone() } else { stem.to_string() },
            body: Some(format!("# {original}\n\n`{original}` ({size})\n")),
            kind: NoteKind::File,
            wall_id: wall_id.to_string(),
            position,
            ..NewNote::default()
        };
        self.create_note_with(new, Some(att))
    }

    /// Stores a file in `attachments/` for a note to link to; the same bytes under the same name are shared, a
    /// different file gets a free name. Returns the stored name (link it as [`import::attachment_link_path`]).
    pub fn add_attachment(&mut self, name: &str, data: &[u8]) -> NotResult<String> {
        let name = util::file_name(name);
        if name.is_empty() || name.starts_with('.') {
            return Err(NotError::Invalid(format!("attachment name {name}")));
        }
        let dir = self.attachments_dir();
        let existing = join(&dir, name);
        if self.fs.exists(&existing) {
            if self.fs.read(&existing).ok().as_deref() == Some(data) {
                return Ok(name.to_string());
            }
            let (stem, ext) = split_ext(name);
            let mut n = 2;
            loop {
                let candidate = if ext.is_empty() { format!("{stem} {n}") } else { format!("{stem} {n}.{ext}") };
                let p = join(&dir, &candidate);
                if !self.fs.exists(&p) {
                    let now = self.now();
                    self.fs.write_atomic(&p, data, now)?;
                    return Ok(candidate);
                }
                if self.fs.read(&p).ok().as_deref() == Some(data) {
                    return Ok(candidate);
                }
                n += 1;
            }
        }
        let now = self.now();
        self.fs.write_atomic(&existing, data, now)?;
        Ok(name.to_string())
    }

    /// A file of `attachments/`.
    pub fn read_attachment(&self, name: &str) -> NotResult<Vec<u8>> {
        self.fs.read(&join(&self.attachments_dir(), util::file_name(name)))
    }

    // MARK: Walls

    /// The walls (a folder without any has one, "main").
    pub fn walls(&self) -> Vec<Wall> {
        self.meta.walls.clone().unwrap_or_default()
    }

    /// The first wall's id.
    pub fn default_wall_id(&self) -> String {
        self.meta.walls.as_ref().and_then(|w| w.first()).map(|w| w.id.clone()).unwrap_or_else(|| "main".into())
    }

    fn valid_wall(&self, id: &str) -> String {
        if !id.is_empty() && self.meta.walls.as_ref().is_some_and(|w| w.iter().any(|x| x.id == id)) {
            id.to_string()
        } else {
            self.default_wall_id()
        }
    }

    /// The wall a note is on.
    pub fn wall_of(&self, name: &str) -> String {
        let id = self.meta.note_walls.as_ref().and_then(|m| m.get(name)).cloned().unwrap_or_default();
        self.valid_wall(&id)
    }

    fn group_wall(&self, g: &WallGroup) -> String {
        self.valid_wall(g.wall_id.as_deref().unwrap_or(""))
    }

    pub fn create_wall(&mut self, title: &str) -> NotResult<Wall> {
        let title = title.trim();
        if title.is_empty() {
            return Err(NotError::Invalid("empty wall title".into()));
        }
        let w = Wall { id: self.env.new_id(), title: title.to_string() };
        self.meta.walls.get_or_insert_with(Vec::new).push(w.clone());
        self.save_meta()?;
        Ok(w)
    }

    pub fn rename_wall(&mut self, id: &str, title: &str) -> NotResult<()> {
        let clean = title.trim();
        if clean.is_empty() {
            return Err(NotError::Invalid("empty wall title".into()));
        }
        let w = self.meta.walls.as_mut().and_then(|w| w.iter_mut().find(|w| w.id == id)).ok_or_else(|| NotError::NotFound(id.to_string()))?;
        w.title = clean.to_string();
        self.save_meta()
    }

    /// Removes a wall: its notes move to the first remaining wall, its group frames go (Mac `deleteWall`). The
    /// last wall cannot be removed.
    pub fn delete_wall(&mut self, id: &str) -> NotResult<()> {
        let walls = self.walls();
        if walls.len() <= 1 {
            return Err(NotError::Invalid("the last wall cannot be deleted".into()));
        }
        if !walls.iter().any(|w| w.id == id) {
            return Err(NotError::NotFound(id.to_string()));
        }
        let moved: Vec<String> = self.notes.keys().filter(|n| self.wall_of(n) == id).cloned().collect();
        self.meta.walls.get_or_insert_with(Vec::new).retain(|w| w.id != id);
        self.meta.groups.retain(|g| g.wall_id.as_deref().unwrap_or("") != id);
        let first = self.default_wall_id();
        let map = self.meta.note_walls.get_or_insert_with(BTreeMap::new);
        for n in moved {
            map.insert(n, first.clone());
        }
        self.save_meta()
    }

    /// Moves a note to another wall.
    pub fn move_to_wall(&mut self, name: &str, wall_id: &str) -> NotResult<()> {
        self.require(name)?;
        if !self.walls().iter().any(|w| w.id == wall_id) {
            return Err(NotError::NotFound(wall_id.to_string()));
        }
        self.meta.note_walls.get_or_insert_with(BTreeMap::new).insert(name.to_string(), wall_id.to_string());
        self.save_meta()
    }

    /// A card's position and size.
    pub fn card_rect(&self, name: &str) -> (WallPoint, WallSize) {
        let p = self.meta.positions.get(name).copied().unwrap_or_default();
        let s = self
            .meta
            .card_sizes
            .as_ref()
            .and_then(|m| m.get(name))
            .copied()
            .unwrap_or(WallSize { width: CARD_WIDTH, height: CARD_HEIGHT });
        (p, s)
    }

    /// Everything on a wall: cards, group frames and connections between its cards.
    pub fn wall_board(&self, wall_id: &str) -> NotResult<WallBoard> {
        let wall = self.walls().into_iter().find(|w| w.id == wall_id).ok_or_else(|| NotError::NotFound(wall_id.to_string()))?;
        let names: Vec<String> =
            self.sorted_names(SortOrder::ModifiedOldest, false).into_iter().filter(|n| self.wall_of(n) == wall_id).collect();
        let cards: Vec<WallCard> = names
            .iter()
            .filter_map(|n| {
                let c = self.notes.get(n)?;
                let info = self.info(n, c);
                let (p, s) = self.card_rect(n);
                Some(WallCard {
                    file_name: n.clone(),
                    title: info.title,
                    kind: info.kind,
                    tint: info.tint,
                    pinned: info.pinned,
                    x: p.x,
                    y: p.y,
                    width: s.width,
                    height: s.height,
                    excerpt: info.excerpt,
                    open_tasks: info.open_tasks,
                    done_tasks: info.done_tasks,
                })
            })
            .collect();
        let on: BTreeSet<&String> = names.iter().collect();
        let connections = self
            .meta
            .links
            .iter()
            .filter(|p| p.len() == 2 && on.contains(&p[0]) && on.contains(&p[1]))
            .map(|p| Connection { from: p[0].clone(), to: p[1].clone() })
            .collect();
        let groups = self.meta.groups.iter().filter(|g| self.group_wall(g) == wall_id).cloned().collect();
        Ok(WallBoard { wall, cards, groups, connections })
    }

    /// Moves a card.
    pub fn move_card(&mut self, name: &str, x: f64, y: f64) -> NotResult<()> {
        self.require(name)?;
        self.meta.positions.insert(name.to_string(), WallPoint { x, y });
        self.save_meta()
    }

    /// Resizes a card (at least 120 × 80). The size is this crate's addition to the meta file.
    pub fn resize_card(&mut self, name: &str, width: f64, height: f64) -> NotResult<()> {
        self.require(name)?;
        let size = WallSize { width: width.max(120.0), height: height.max(80.0) };
        self.meta.card_sizes.get_or_insert_with(BTreeMap::new).insert(name.to_string(), size);
        self.save_meta()
    }

    /// Lays the wall's cards out in a grid of three columns (Mac `arrangeWall`, per wall).
    pub fn arrange_wall(&mut self, wall_id: &str) -> NotResult<()> {
        let names: Vec<String> = self.sorted_names(SortOrder::ModifiedNewest, true).into_iter().filter(|n| self.wall_of(n) == wall_id).collect();
        for (i, n) in names.into_iter().enumerate() {
            self.meta.positions.insert(n, grid_point(i, 3));
        }
        self.save_meta()
    }

    fn pair(a: &str, b: &str) -> Vec<String> {
        let mut p = vec![a.to_string(), b.to_string()];
        p.sort();
        p
    }

    /// Whether two cards are connected.
    pub fn is_connected(&self, a: &str, b: &str) -> bool {
        let p = Self::pair(a, b);
        self.meta.links.contains(&p)
    }

    /// Connects two cards; a new connection also adds "See [[B]]" to A when A does not link B yet (as on the
    /// Mac). Returns false when they were connected already.
    pub fn connect(&mut self, a: &str, b: &str) -> NotResult<bool> {
        self.require(a)?;
        self.require(b)?;
        if a == b {
            return Err(NotError::Invalid("a card cannot connect to itself".into()));
        }
        if self.is_connected(a, b) {
            return Ok(false);
        }
        self.meta.links.push(Self::pair(a, b));
        self.save_meta()?;
        let b_title = self.note(b).map(|n| n.title).unwrap_or_default();
        let text = self.read(a)?;
        if !text.contains(&format!("[[{b_title}]]")) {
            let new = format!("{}\n\n{} [[{}]]\n", text.trim_end(), self.labels.see, b_title);
            self.write(a, &new)?;
        }
        Ok(true)
    }

    /// Removes a connection. Returns false when there was none.
    pub fn disconnect(&mut self, a: &str, b: &str) -> NotResult<bool> {
        let p = Self::pair(a, b);
        let before = self.meta.links.len();
        self.meta.links.retain(|x| *x != p);
        if self.meta.links.len() == before {
            return Ok(false);
        }
        self.save_meta()?;
        Ok(true)
    }

    /// The Mac's connect gesture: connects, or removes an existing connection. Returns whether they are connected.
    pub fn toggle_connection(&mut self, a: &str, b: &str) -> NotResult<bool> {
        if self.is_connected(a, b) {
            self.disconnect(a, b)?;
            Ok(false)
        } else {
            self.connect(a, b)
        }
    }

    // MARK: Groups

    /// Adds a group frame (`title` empty: [`Labels::new_group`]).
    #[allow(clippy::too_many_arguments)]
    pub fn create_group(&mut self, title: &str, tint: Tint, x: f64, y: f64, width: f64, height: f64, wall_id: &str) -> NotResult<WallGroup> {
        let g = WallGroup {
            id: self.env.new_id(),
            title: if title.trim().is_empty() { self.labels.new_group.clone() } else { title.trim().to_string() },
            tint,
            x,
            y,
            width: width.max(GROUP_MIN_WIDTH),
            height: height.max(GROUP_MIN_HEIGHT),
            wall_id: Some(self.valid_wall(wall_id)),
        };
        self.meta.groups.push(g.clone());
        self.save_meta()?;
        Ok(g)
    }

    fn group_index(&self, id: &str) -> NotResult<usize> {
        self.meta.groups.iter().position(|g| g.id == id).ok_or_else(|| NotError::NotFound(id.to_string()))
    }

    /// File names of the cards inside a group (card anchor 125, 70 inside the frame, as on the Mac).
    pub fn group_members(&self, id: &str) -> NotResult<Vec<String>> {
        let g = &self.meta.groups[self.group_index(id)?];
        let wall = self.group_wall(g);
        Ok(self
            .notes
            .keys()
            .filter(|n| self.wall_of(n) == wall)
            .filter(|n| self.meta.positions.get(*n).is_some_and(|p| g.contains(p.x + 125.0, p.y + 70.0)))
            .cloned()
            .collect())
    }

    /// Moves a group by (dx, dy) with the cards inside it.
    pub fn move_group(&mut self, id: &str, dx: f64, dy: f64) -> NotResult<()> {
        let members = self.group_members(id)?;
        let i = self.group_index(id)?;
        self.meta.groups[i].x += dx;
        self.meta.groups[i].y += dy;
        for n in members {
            if let Some(p) = self.meta.positions.get_mut(&n) {
                p.x += dx;
                p.y += dy;
            }
        }
        self.save_meta()
    }

    /// Resizes a group (at least 280 × 200).
    pub fn resize_group(&mut self, id: &str, width: f64, height: f64) -> NotResult<()> {
        let i = self.group_index(id)?;
        self.meta.groups[i].width = width.max(GROUP_MIN_WIDTH);
        self.meta.groups[i].height = height.max(GROUP_MIN_HEIGHT);
        self.save_meta()
    }

    pub fn rename_group(&mut self, id: &str, title: &str) -> NotResult<()> {
        let i = self.group_index(id)?;
        let clean = title.trim();
        if !clean.is_empty() {
            self.meta.groups[i].title = clean.to_string();
        }
        self.save_meta()
    }

    pub fn set_group_tint(&mut self, id: &str, tint: Tint) -> NotResult<()> {
        let i = self.group_index(id)?;
        self.meta.groups[i].tint = tint;
        self.save_meta()
    }

    /// Removes a group frame (its cards stay).
    pub fn delete_group(&mut self, id: &str) -> NotResult<()> {
        let i = self.group_index(id)?;
        self.meta.groups.remove(i);
        self.save_meta()
    }

    // MARK: Import

    fn wall_by_title(&mut self, title: &str) -> NotResult<String> {
        if let Some(w) = self.walls().into_iter().find(|w| w.title == title) {
            return Ok(w.id);
        }
        Ok(self.create_wall(title)?.id)
    }

    /// Writes imported notes and their attachments (Mac `NotImport.add`). With `wall_title`, each source folder
    /// becomes a wall (the top folder gets `wall_title`, sub-folders their own names); otherwise everything goes
    /// to `wall_id` ("" = first wall). Same-named attachments with the same bytes are shared; different ones are
    /// renamed and the note's links follow.
    pub fn add_imported(&mut self, notes: Vec<ImportedNote>, wall_title: Option<&str>, wall_id: &str) -> NotResult<ImportReport> {
        let mut report = ImportReport::default();
        let mut groups: BTreeMap<String, Vec<ImportedNote>> = BTreeMap::new();
        for n in notes {
            groups.entry(n.group.clone()).or_default().push(n);
        }
        for (key, items) in groups {
            let wall = match wall_title {
                Some(t) => {
                    let title = if key.is_empty() { t.to_string() } else { util::file_name(&key).to_string() };
                    self.wall_by_title(&title)?
                }
                None => self.valid_wall(wall_id),
            };
            let start = self.notes.keys().filter(|n| self.wall_of(n) == wall).count();
            for (i, mut n) in items.into_iter().enumerate() {
                for a in &n.attachments {
                    let stored = self.add_attachment(&a.name, &a.data)?;
                    if stored != a.name {
                        n.body = n.body.replace(
                            &format!("(attachments/{})", percent_encode_path(&a.name)),
                            &format!("(attachments/{})", percent_encode_path(&stored)),
                        );
                    }
                }
                let name = self.free_name(&n.stem);
                let now = self.now();
                self.fs.write_atomic(&self.note_path(&name), n.body.as_bytes(), now)?;
                if let Some(m) = n.modified_ms {
                    let _ = self.fs.set_modified(&self.note_path(&name), m);
                }
                self.meta.note_walls.get_or_insert_with(BTreeMap::new).insert(name.clone(), wall.clone());
                self.meta.positions.insert(name.clone(), grid_point(start + i, 4));
                self.refresh(&name)?;
                report.notes += 1;
                report.created.push(name);
            }
        }
        self.save_meta()?;
        Ok(report)
    }

    /// Imports one file by its name: `.md`/`.txt` (one note), `.enex` (Evernote), `.zip` (a NOT42 or Markdown
    /// archive: its folders become walls, a `.not42/wall.json` layout is restored); any other file becomes a file
    /// card.
    pub fn import_file(&mut self, name: &str, data: &[u8], modified_ms: Option<i64>, wall_id: &str) -> NotResult<ImportReport> {
        match import::detect_format(name) {
            ImportFormat::Markdown => {
                let mut taken: BTreeSet<String> =
                    self.fs.list(&self.attachments_dir()).unwrap_or_default().into_iter().map(|e| e.name.to_lowercase()).collect();
                let f = ImportFile { path: util::file_name(name).to_string(), data: data.to_vec(), modified_ms };
                let n = import::import_text_file(&f, &mut taken);
                self.add_imported(vec![n], None, wall_id)
            }
            ImportFormat::Enex => {
                let notes = import::parse_enex(data);
                if notes.is_empty() {
                    return Err(NotError::Format(format!("{name}: no Evernote notes")));
                }
                self.add_imported(notes, None, wall_id)
            }
            ImportFormat::Zip => {
                let (files, _) = import::read_zip(data)?;
                let title = split_ext(util::file_name(name)).0.to_string();
                self.import_folder_files(&title, files, wall_id)
            }
            ImportFormat::Other => {
                let info = self.attach_file(name, data, wall_id, None)?;
                Ok(ImportReport { files: 1, created: vec![info.file_name], ..ImportReport::default() })
            }
        }
    }

    /// Imports a folder given as its files (paths relative to it): with `.not42/wall.json` as a NOT42 archive,
    /// otherwise as Markdown (sub-folders become walls; the top folder becomes a wall named `folder_title`).
    pub fn import_folder_files(&mut self, folder_title: &str, files: Vec<ImportFile>, wall_id: &str) -> NotResult<ImportReport> {
        if let Some(m) = files.iter().find(|f| f.path == import::MANIFEST_PATH) {
            if let Ok(manifest) = serde_json::from_slice::<ArchiveManifest>(&m.data) {
                return self.import_manifest(&manifest, &files, wall_id);
            }
        }
        let notes = import::import_folder(&files);
        let title = if folder_title.trim().is_empty() { "NOT42" } else { folder_title };
        self.add_imported(notes, Some(title), wall_id)
    }

    /// Imports a NOT42 archive with its layout (iOS `importArchive`): walls by title (a single-wall archive goes
    /// to `wall_id`), cards placed relative to (64, 84), kinds, colours, links, frames and files restored.
    fn import_manifest(&mut self, m: &ArchiveManifest, files: &[ImportFile], wall_id: &str) -> NotResult<ImportReport> {
        let by_path: BTreeMap<&str, &ImportFile> = files.iter().map(|f| (f.path.as_str(), f)).collect();
        let mut report = ImportReport::default();
        let target = self.valid_wall(wall_id);
        let mut wall_ids: BTreeMap<String, String> = BTreeMap::new();
        let single = m.walls.len() <= 1;
        for t in &m.walls {
            let id = if single { target.clone() } else { self.wall_by_title(t)? };
            wall_ids.insert(t.clone(), id);
        }
        let xs = m.cards.values().map(|c| c.x).chain(m.frames.iter().map(|f| f.x));
        let ys = m.cards.values().map(|c| c.y).chain(m.frames.iter().map(|f| f.y));
        let min_x = xs.fold(f64::INFINITY, f64::min);
        let min_y = ys.fold(f64::INFINITY, f64::min);
        let (min_x, min_y) = (if min_x.is_finite() { min_x } else { 0.0 }, if min_y.is_finite() { min_y } else { 0.0 });
        let place = |x: f64, y: f64| WallPoint { x: 64.0 + x - min_x, y: 84.0 + y - min_y };
        let mut names: BTreeMap<String, String> = BTreeMap::new();
        for (fname, c) in &m.cards {
            let Some(f) = by_path.get(fname.as_str()) else {
                report.skipped += 1;
                continue;
            };
            let mut text = util::decode_text(&f.data);
            let dir = util::parent_dir(fname);
            // Files the note links to.
            for a in linked_attachment_names(&text) {
                let src = join(&join(dir, ATTACHMENTS_DIR), &a);
                if let Some(af) = by_path.get(src.as_str()) {
                    let stored = self.add_attachment(&a, &af.data)?;
                    if stored != a {
                        text = text.replace(&format!("(attachments/{})", percent_encode_path(&a)), &format!("(attachments/{})", percent_encode_path(&stored)));
                    }
                }
            }
            let mut attachment = None;
            if let Some(ap) = &c.attachment {
                if let Some(af) = by_path.get(ap.as_str()) {
                    static NUM: OnceLock<Regex> = OnceLock::new();
                    let rel_link = ap.strip_prefix(&format!("{dir}/")).unwrap_or(ap);
                    let original = re(&NUM, r"^[0-9]+-").replace(util::file_name(ap), "").into_owned();
                    let line = embed_line(rel_link, util::is_image_name(&original));
                    text = text.replace(&format!("\n\n{line}\n"), "\n").replace(&line, "");
                    let id = self.env.new_id();
                    let stored = join(&self.layout.files_dir, &format!("{}-{}", &id[..8.min(id.len())], original));
                    let now = self.now();
                    self.fs.write_atomic(&stored, &af.data, now)?;
                    let ext = split_ext(&original).1;
                    attachment = Some(FileAttachment {
                        stored_path: self.fs.absolute(&stored).unwrap_or(stored),
                        original_name: original.clone(),
                        file_extension: if ext.is_empty() { "FILE".into() } else { ext.to_uppercase() },
                        byte_size: af.data.len() as i64,
                        is_image: util::is_image_name(&original),
                    });
                }
            }
            let name = self.free_name(split_ext(util::file_name(fname)).0);
            let now = self.now();
            self.fs.write_atomic(&self.note_path(&name), text.as_bytes(), now)?;
            if let Some(ms) = f.modified_ms {
                let _ = self.fs.set_modified(&self.note_path(&name), ms);
            }
            let wall = wall_ids.get(&c.wall).cloned().unwrap_or_else(|| target.clone());
            self.meta.note_walls.get_or_insert_with(BTreeMap::new).insert(name.clone(), wall);
            self.meta.positions.insert(name.clone(), place(c.x, c.y));
            if let Some(k) = c.kind {
                self.meta.kinds.insert(name.clone(), k);
            }
            self.meta.tints.insert(name.clone(), c.tint.unwrap_or_default());
            if let Some(u) = c.link_url.as_ref().filter(|u| !u.is_empty()) {
                self.meta.link_urls.insert(name.clone(), u.clone());
            }
            if c.pinned == Some(true) {
                self.meta.pinned.push(name.clone());
            }
            if let Some(a) = attachment {
                self.meta.attachments.insert(name.clone(), a);
                report.files += 1;
            } else {
                report.notes += 1;
            }
            self.refresh(&name)?;
            names.insert(fname.clone(), name.clone());
            report.created.push(name);
        }
        for l in &m.links {
            if let [a, b] = l.as_slice() {
                if let (Some(a), Some(b)) = (names.get(a), names.get(b)) {
                    let p = Self::pair(a, b);
                    if !self.meta.links.contains(&p) {
                        self.meta.links.push(p);
                    }
                }
            }
        }
        for f in &m.frames {
            let p = place(f.x, f.y);
            let wall = wall_ids.get(&f.wall).cloned().unwrap_or_else(|| target.clone());
            let id = self.env.new_id();
            self.meta.groups.push(WallGroup { id, title: f.title.clone(), tint: f.tint, x: p.x, y: p.y, width: f.width, height: f.height, wall_id: Some(wall) });
        }
        self.save_meta()?;
        Ok(report)
    }

    /// Imports a file or a folder from disk (folders: every file under them, hidden ones skipped by the importer).
    #[cfg(all(feature = "fs", not(target_arch = "wasm32")))]
    pub fn import_path(&mut self, path: impl AsRef<std::path::Path>, wall_id: &str) -> NotResult<ImportReport> {
        let path = path.as_ref();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if path.is_dir() {
            let fs = crate::vfs::DiskFs::new(path);
            let mut files = Vec::new();
            for rel in fs.walk("")? {
                let st = fs.stat(&rel);
                files.push(ImportFile { data: fs.read(&rel)?, modified_ms: st.map(|s| s.modified_ms), path: rel });
            }
            return self.import_folder_files(&name, files, wall_id);
        }
        let data = std::fs::read(path)?;
        let modified = std::fs::metadata(path).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64);
        self.import_file(&name, &data, modified, wall_id)
    }

    // MARK: Export

    /// The note's Markdown for export; a file card also links its file (Mac `NotExport.markdown`).
    pub fn export_markdown(&self, name: &str) -> NotResult<String> {
        let text = self.read(name)?;
        let Some(a) = self.meta.attachments.get(name) else { return Ok(text) };
        if text.contains("attachments/") {
            return Ok(text);
        }
        let line = embed_line(&format!("attachments/{}", a.original_name), a.is_image);
        Ok(format!("{}{}\n{}\n", text, if text.ends_with('\n') { "" } else { "\n" }, line))
    }

    /// One note as Markdown, plain text or HTML.
    pub fn export_note(&self, name: &str, format: ExportFormat) -> NotResult<Vec<u8>> {
        let md = self.export_markdown(name)?;
        let out = match format {
            ExportFormat::Markdown => md,
            ExportFormat::Text => markdown::plain_text(&md),
            ExportFormat::Html => {
                let title = self.note(name).map(|n| n.title).unwrap_or_default();
                blocks::note_to_html(&md, &title)
            }
        };
        Ok(out.into_bytes())
    }

    /// A suggested export file name for a note (its title, safe for every file system).
    pub fn export_file_name(&self, name: &str, format: ExportFormat) -> String {
        let title = self.note(name).map(|n| n.title).unwrap_or_else(|| split_ext(name).0.to_string());
        let ext = match format {
            ExportFormat::Markdown => "md",
            ExportFormat::Text => "txt",
            ExportFormat::Html => "html",
        };
        format!("{}.{}", safe_name(&title), ext)
    }

    /// The files of an export of one wall (`Some`) or every note (`None`, one sub-folder per wall, as the Mac's
    /// "Export All"): `<name>/[<Wall>/]<Title>.md`, `attachments/` beside them and `<name>/.not42/wall.json` with
    /// the layout. Obsidian and the Apple apps import it; [`NotesStore::import_file`] restores the layout.
    pub fn export_archive_files(&self, wall_id: Option<&str>, name: &str) -> NotResult<Vec<ExportFile>> {
        let root = safe_name(name);
        let wall_title: BTreeMap<String, String> = self.walls().into_iter().map(|w| (w.id, w.title)).collect();
        let chosen: Vec<NoteInfo> = self.notes().into_iter().filter(|n| wall_id.is_none_or(|w| n.wall_id == w)).collect();
        let mut out: Vec<ExportFile> = Vec::new();
        let mut used: BTreeSet<String> = BTreeSet::new();
        let mut exported: BTreeMap<String, String> = BTreeMap::new();
        let mut manifest = ArchiveManifest::default();
        let mut wall_set: Vec<String> = Vec::new();
        for w in self.walls() {
            if chosen.iter().any(|n| n.wall_id == w.id) || wall_id == Some(w.id.as_str()) {
                wall_set.push(w.title);
            }
        }
        manifest.walls = wall_set;
        for n in &chosen {
            let wt = wall_title.get(&n.wall_id).cloned().unwrap_or_default();
            let folder = if wall_id.is_none() { safe_name(&wt) } else { String::new() };
            let base = safe_name(&n.title);
            let mut stem = base.clone();
            let mut i = 2;
            while used.contains(&join(&folder, &stem).to_lowercase()) {
                stem = format!("{base} {i}");
                i += 1;
            }
            used.insert(join(&folder, &stem).to_lowercase());
            let rel = join(&folder, &format!("{stem}.md"));
            let mut text = self.read(&n.file_name)?;
            let att_dir = join(&folder, ATTACHMENTS_DIR);
            for a in linked_attachment_names(&text) {
                let p = join(&att_dir, &a);
                if out.iter().any(|f| f.path == join(&root, &p)) {
                    continue;
                }
                if let Ok(d) = self.read_attachment(&a) {
                    out.push(ExportFile { path: join(&root, &p), data: d });
                }
            }
            let mut att_path = None;
            if let Some(a) = &n.attachment {
                if let Some(src) = self.resolve_attachment(a) {
                    let mut aname = a.original_name.clone();
                    let mut j = 2;
                    while out.iter().any(|f| f.path == join(&root, &join(&att_dir, &aname))) {
                        aname = format!("{j}-{}", a.original_name);
                        j += 1;
                    }
                    if let Ok(d) = self.fs.read(&src) {
                        out.push(ExportFile { path: join(&root, &join(&att_dir, &aname)), data: d });
                        let link = format!("{ATTACHMENTS_DIR}/{aname}");
                        let line = embed_line(&link, a.is_image);
                        if !text.contains(&line) {
                            text = format!("{}\n\n{}\n", text.trim_end_matches('\n'), line);
                        }
                        att_path = Some(join(&att_dir, &aname));
                    }
                }
            }
            out.push(ExportFile { path: join(&root, &rel), data: text.into_bytes() });
            exported.insert(n.file_name.clone(), rel.clone());
            let (p, _) = self.card_rect(&n.file_name);
            manifest.cards.insert(
                rel,
                ManifestCard {
                    wall: wt,
                    x: p.x,
                    y: p.y,
                    kind: Some(n.kind),
                    tint: (n.tint != Tint::None).then_some(n.tint),
                    link_url: (n.kind == NoteKind::Link && !n.link_url.is_empty()).then(|| n.link_url.clone()),
                    attachment: att_path,
                    pinned: n.pinned.then_some(true),
                },
            );
        }
        manifest.links = self
            .meta
            .links
            .iter()
            .filter_map(|p| match p.as_slice() {
                [a, b] => Some(vec![exported.get(a)?.clone(), exported.get(b)?.clone()]),
                _ => None,
            })
            .collect();
        manifest.frames = self
            .meta
            .groups
            .iter()
            .filter(|g| wall_id.is_none_or(|w| self.group_wall(g) == w))
            .map(|g| ManifestFrame {
                wall: wall_title.get(&self.group_wall(g)).cloned().unwrap_or_default(),
                title: g.title.clone(),
                tint: g.tint,
                x: g.x,
                y: g.y,
                width: g.width,
                height: g.height,
            })
            .collect();
        out.push(ExportFile {
            path: join(&root, import::MANIFEST_PATH),
            data: serde_json::to_vec_pretty(&manifest).unwrap_or_default(),
        });
        Ok(out)
    }

    /// [`NotesStore::export_archive_files`] as a zip.
    pub fn export_archive(&self, wall_id: Option<&str>, name: &str) -> NotResult<Vec<u8>> {
        let files = self.export_archive_files(wall_id, name)?;
        import::write_zip(&files.into_iter().map(|f| (f.path, f.data)).collect::<Vec<_>>())
    }

    /// Writes [`NotesStore::export_archive_files`] into a folder on disk. Returns the number of files written.
    #[cfg(all(feature = "fs", not(target_arch = "wasm32")))]
    pub fn export_to_folder(&self, dest: impl AsRef<std::path::Path>, wall_id: Option<&str>, name: &str) -> NotResult<i64> {
        let mut fs = crate::vfs::DiskFs::new(dest.as_ref());
        let files = self.export_archive_files(wall_id, name)?;
        for f in &files {
            fs.write_atomic(&f.path, &f.data, 0)?;
        }
        Ok(files.len() as i64)
    }

    // MARK: Two-way folder sync (Mac `NotFolderSync`)

    fn digests(fs: &dyn NoteFs, dir: &str) -> BTreeMap<String, String> {
        fs.list(dir)
            .unwrap_or_default()
            .into_iter()
            .filter(|e| !e.is_dir && !e.name.starts_with('.') && split_ext(&e.name).1.eq_ignore_ascii_case("md"))
            .filter_map(|e| fs.read(&join(dir, &e.name)).ok().map(|d| (e.name, util::md5_hex(&d))))
            .collect()
    }

    /// One pass of two-way sync with another Markdown folder (`remote_dir` on `remote`): the side that changed
    /// wins; both changed keeps both (the other folder's version as "Name (conflict yyyy-MM-dd HHmm).md" on both
    /// sides); deletions move files to the `.trash/` of that side, only when unchanged; attachments missing on
    /// one side are copied, existing ones never replaced. `state` carries the digests between passes.
    pub fn sync_with_folder(&mut self, remote: &mut dyn NoteFs, remote_dir: &str, state: &mut SyncState) -> NotResult<SyncReport> {
        let local_dir = self.layout.notes_dir.clone();
        let local = Self::digests(self.fs.as_ref(), &local_dir);
        let theirs = Self::digests(remote, remote_dir);
        let actions = sync::plan(&local, &theirs, &state.base);
        let mut base: BTreeMap<String, String> = BTreeMap::new();
        let mut report = SyncReport::default();
        let now = self.now();
        let stamp = util::stamp(now);
        for a in &actions {
            let n = &a.name;
            let lp = self.note_path(n);
            let rp = join(remote_dir, n);
            match a.kind {
                SyncActionKind::Same => {
                    base.insert(n.clone(), local[n].clone());
                }
                SyncActionKind::ToRemote => {
                    let d = self.fs.read(&lp)?;
                    remote.write_atomic(&rp, &d, now)?;
                    base.insert(n.clone(), local[n].clone());
                    report.changed += 1;
                }
                SyncActionKind::ToLocal => {
                    let d = remote.read(&rp)?;
                    self.fs.write_atomic(&lp, &d, now)?;
                    base.insert(n.clone(), theirs[n].clone());
                    report.changed += 1;
                }
                SyncActionKind::TrashLocal => {
                    if self.notes.contains_key(n) {
                        self.delete_note(n)?;
                    } else {
                        let t = self.trash_dir();
                        let tn = self.free_name_in(&t, split_ext(n).0, "md");
                        self.fs.rename(&lp, &join(&t, &tn))?;
                    }
                    report.changed += 1;
                }
                SyncActionKind::TrashRemote => {
                    let t = join(remote_dir, TRASH_DIR);
                    let taken: BTreeSet<String> = remote.list(&t).unwrap_or_default().into_iter().map(|e| e.name.to_lowercase()).collect();
                    let (stem, _) = split_ext(n);
                    let mut tn = n.clone();
                    let mut i = 2;
                    while taken.contains(&tn.to_lowercase()) {
                        tn = format!("{stem} {i}.md");
                        i += 1;
                    }
                    remote.rename(&rp, &join(&t, &tn))?;
                    report.changed += 1;
                }
                SyncActionKind::Conflict => {
                    let (stem, _) = split_ext(n);
                    let mut copy = format!("{stem} (conflict {stamp}).md");
                    let mut i = 2;
                    while self.fs.exists(&self.note_path(&copy)) || remote.exists(&join(remote_dir, &copy)) {
                        copy = format!("{stem} (conflict {stamp} {i}).md");
                        i += 1;
                    }
                    let theirs_data = remote.read(&rp)?;
                    self.fs.write_atomic(&self.note_path(&copy), &theirs_data, now)?;
                    remote.write_atomic(&join(remote_dir, &copy), &theirs_data, now)?;
                    let mine = self.fs.read(&lp)?;
                    remote.write_atomic(&rp, &mine, now)?;
                    base.insert(n.clone(), local[n].clone());
                    base.insert(copy, theirs[n].clone());
                    report.conflicts += 1;
                }
            }
        }
        // Attachments: copy what is missing on either side.
        let la = self.attachments_dir();
        let ra = join(remote_dir, ATTACHMENTS_DIR);
        for e in self.fs.list(&la).unwrap_or_default() {
            if !e.is_dir && !e.name.starts_with('.') && !remote.exists(&join(&ra, &e.name)) {
                let d = self.fs.read(&join(&la, &e.name))?;
                remote.write_atomic(&join(&ra, &e.name), &d, now)?;
                report.attachments_copied += 1;
            }
        }
        for e in remote.list(&ra).unwrap_or_default() {
            if !e.is_dir && !e.name.starts_with('.') && !self.fs.exists(&join(&la, &e.name)) {
                let d = remote.read(&join(&ra, &e.name))?;
                self.fs.write_atomic(&join(&la, &e.name), &d, now)?;
                report.attachments_copied += 1;
            }
        }
        state.base = base;
        report.actions = actions;
        self.rescan()?;
        Ok(report)
    }

    /// [`NotesStore::sync_with_folder`] with a folder on disk.
    #[cfg(all(feature = "fs", not(target_arch = "wasm32")))]
    pub fn sync_with_path(&mut self, folder: impl AsRef<std::path::Path>, state: &mut SyncState) -> NotResult<SyncReport> {
        let mut remote = crate::vfs::DiskFs::new(folder.as_ref());
        self.sync_with_folder(&mut remote, "", state)
    }

    // MARK: Welcome

    /// The Mac's welcome wall for an empty folder: a group, a checklist, a sticky and a link, connected.
    /// The caller passes the texts in the interface language.
    pub fn seed_welcome(&mut self, texts: &WelcomeTexts) -> NotResult<()> {
        let wall = self.default_wall_id();
        self.create_group(&texts.group, Tint::Amber, 40.0, 36.0, 620.0, 340.0, &wall)?;
        let n1 = self.create_note(NewNote {
            title: texts.try_title.clone(),
            body: Some(format!("# {}\n\n{}", texts.try_title, texts.try_body)),
            kind: NoteKind::Checklist,
            tint: Tint::Amber,
            position: Some(WallPoint { x: 68.0, y: 92.0 }),
            ..NewNote::default()
        })?;
        let n2 = self.create_note(NewNote {
            title: texts.ideas_title.clone(),
            body: Some(format!("# {}\n\n{}", texts.ideas_title, texts.ideas_body)),
            kind: NoteKind::Sticky,
            tint: Tint::Sky,
            position: Some(WallPoint { x: 372.0, y: 96.0 }),
            ..NewNote::default()
        })?;
        let n3 = self.create_note(NewNote {
            title: "OFF42".into(),
            body: Some(format!("# OFF42\n\nhttps://com.off42.cc\n\n{}", texts.link_body)),
            kind: NoteKind::Link,
            tint: Tint::Mint,
            link_url: "https://com.off42.cc".into(),
            position: Some(WallPoint { x: 710.0, y: 92.0 }),
            ..NewNote::default()
        })?;
        self.connect(&n1.file_name, &n2.file_name)?;
        self.connect(&n2.file_name, &n3.file_name)?;
        Ok(())
    }
}

/// Texts of the welcome wall (the caller localizes them).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WelcomeTexts {
    pub group: String,
    pub try_title: String,
    /// Markdown after the heading (the Mac's checklist).
    pub try_body: String,
    pub ideas_title: String,
    pub ideas_body: String,
    pub link_body: String,
}

impl Default for WelcomeTexts {
    fn default() -> Self {
        WelcomeTexts {
            group: "Getting Started".into(),
            try_title: "Try NOT42".into(),
            try_body: "- [x] Open the wall\n- [ ] Double-click a card to edit it\n- [ ] Drag from a card's edge to link it\n- [ ] Press Ctrl+Alt+G to group cards #off42".into(),
            ideas_title: "Ideas".into(),
            ideas_body: "Drop any file onto the wall: PDFs, photos, videos, archives. #ideas".into(),
            link_body: "Calls without installing anything, right in the browser. #off42".into(),
        }
    }
}

/// The Markdown line that embeds or links a file (iOS `embedLine`).
pub fn embed_line(path: &str, is_image: bool) -> String {
    let enc = percent_encode_path(path);
    let name = util::file_name(path);
    if is_image {
        format!("![{name}]({enc})")
    } else {
        format!("[{name}]({enc})")
    }
}

#[allow(dead_code)]
fn _assert_send() {
    fn is_send<T: Send>() {}
    is_send::<NotesStore>();
    let _ = SyncAction { kind: SyncActionKind::Same, name: String::new() };
}
