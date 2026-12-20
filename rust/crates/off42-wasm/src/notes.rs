//! Notes (NOT42 on the web) over not42-core: a notes session over an in-memory folder (the Apple layout, `Notes/`
//! and `Files/`), addressed by a handle like edit sessions, plus pure Markdown helpers. The browser persists the
//! folder itself: `notes_files` returns every file (`[{path, modifiedMs, dataBase64}]`), `notes_open` takes the same
//! list back. JSON is not42-core's serde form (`NoteInfo`, `NoteFilter`, `NewNote`, `WallBoard`, `Block`, …; tints
//! `none|amber|mint|sky|lavender|rose`, kinds `note|checklist|sticky|link|file`).
//!
//! wasm has no clock: the session's time comes from JavaScript (`notes_open`, `notes_set_now`).

use std::sync::{Arc, Mutex, OnceLock};

use not42_core::{
    blocks, markdown, ExportFormat, FsEntry, ManualEnvironment, MemFs, NewNote, NoteFilter, NoteFs, NoteKind,
    NotesStore, NotResult, StoreLayout, Tint, WallPoint, WelcomeTexts,
};
use serde::{Deserialize, Serialize};

use crate::comm::{self, arg, arg_or_default, b64, non_empty, opt, out, unb64, Registry};
use crate::Result;

fn not_err(e: not42_core::NotError) -> String {
    e.to_string()
}

/// The in-memory folder, shared so the session can hand its files back to the host.
#[derive(Clone)]
struct SharedFs(Arc<Mutex<MemFs>>);

impl SharedFs {
    fn fs(&self) -> std::sync::MutexGuard<'_, MemFs> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl NoteFs for SharedFs {
    fn list(&self, dir: &str) -> NotResult<Vec<FsEntry>> {
        self.fs().list(dir)
    }
    fn stat(&self, path: &str) -> Option<FsEntry> {
        self.fs().stat(path)
    }
    fn read(&self, path: &str) -> NotResult<Vec<u8>> {
        self.fs().read(path)
    }
    fn write_atomic(&mut self, path: &str, data: &[u8], now_ms: i64) -> NotResult<()> {
        self.fs().write_atomic(path, data, now_ms)
    }
    fn remove_file(&mut self, path: &str) -> NotResult<()> {
        self.fs().remove_file(path)
    }
    fn rename(&mut self, from: &str, to: &str) -> NotResult<()> {
        self.fs().rename(from, to)
    }
    fn create_dir_all(&mut self, path: &str) -> NotResult<()> {
        self.fs().create_dir_all(path)
    }
    fn set_modified(&mut self, path: &str, ms: i64) -> NotResult<()> {
        self.fs().set_modified(path, ms)
    }
    fn absolute(&self, path: &str) -> Option<String> {
        self.fs().absolute(path)
    }
}

struct NotesSession {
    store: NotesStore,
    fs: SharedFs,
}

fn sessions() -> &'static Mutex<Registry<NotesSession>> {
    static S: OnceLock<Mutex<Registry<NotesSession>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Registry::new()))
}

fn with<T>(id: u32, f: impl FnOnce(&mut NotesStore) -> NotResult<T>) -> Result<T> {
    comm::with(sessions(), id, |s| f(&mut s.store).map_err(not_err))
}

fn with_out<T: Serialize>(id: u32, f: impl FnOnce(&mut NotesStore) -> NotResult<T>) -> Result<String> {
    with(id, f).and_then(|v| out(&v))
}

/// One file of the folder as the host stores it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotesFile {
    pub path: String,
    #[serde(default)]
    pub modified_ms: i64,
    pub data_base64: String,
}

fn export_format(name: &str) -> Result<ExportFormat> {
    match name {
        "md" | "markdown" => Ok(ExportFormat::Markdown),
        "txt" | "text" => Ok(ExportFormat::Text),
        "html" => Ok(ExportFormat::Html),
        other => Err(format!("Unknown export format: {other} (markdown, text, html)")),
    }
}

// MARK: - Session

/// Opens a notes session over the files of `notes_files` (`""` or `[]`: an empty folder). `now_ms` is the clock
/// (ms since 1970 UTC); `seed` makes the identifiers of new walls and groups (pass a random number).
pub fn notes_open(files: &str, now_ms: i64, seed: u64) -> Result<u32> {
    let mut mem = MemFs::new();
    if !files.trim().is_empty() {
        let list: Vec<NotesFile> = arg(files, "files")?;
        for f in list {
            mem.insert(&f.path, unb64(&f.data_base64), f.modified_ms);
        }
    }
    let fs = SharedFs(Arc::new(Mutex::new(mem)));
    let store = NotesStore::with_fs(Box::new(fs.clone()), StoreLayout::apple(), Box::new(ManualEnvironment::new(now_ms, seed)))
        .map_err(not_err)?;
    comm::keep(sessions(), NotesSession { store, fs })
}

pub fn notes_close(id: u32) -> bool {
    comm::close(sessions(), id)
}

/// Every file of the session's folder (`NotesFile[]` JSON) for the host to persist.
pub fn notes_files(id: u32) -> Result<String> {
    comm::with(sessions(), id, |s| {
        let fs = s.fs.fs();
        let mut list = Vec::new();
        for path in fs.paths() {
            let modified_ms = fs.stat(&path).map_or(0, |e| e.modified_ms);
            let data = fs.read(&path).map_err(not_err)?;
            list.push(NotesFile { path, modified_ms, data_base64: b64(&data) });
        }
        out(&list)
    })
}

/// Sets the session clock (ms since 1970 UTC).
pub fn notes_set_now(id: u32, now_ms: i64) -> Result<()> {
    with(id, |s| {
        s.set_now(Some(now_ms));
        Ok(())
    })
}

/// Interface words written into files (`Labels` JSON: `my_wall`, `see`, `new_note`, `new_group`, `first_task`,
/// `second_task`, …; missing fields keep English).
pub fn notes_set_labels(id: u32, labels: &str) -> Result<()> {
    let l = arg_or_default(labels, "labels")?;
    with(id, |s| {
        s.set_labels(l);
        Ok(())
    })
}

/// The Mac's welcome wall (`WelcomeTexts` JSON, localized; missing fields keep English).
pub fn notes_seed_welcome(id: u32, texts: &str) -> Result<()> {
    let t: WelcomeTexts = arg_or_default(texts, "welcome texts")?;
    with(id, |s| s.seed_welcome(&t))
}

// MARK: - Notes

/// Notes matching a filter (`NoteFilter` JSON: `wall_id`, `tag`, `kind`, `search`, `sort`
/// (`ModifiedNewest|ModifiedOldest|TitleAscending|TitleDescending`), `pinned_first`; fields may be left out).
pub fn notes_list(id: u32, filter: &str) -> Result<String> {
    let f: NoteFilter = arg_or_default(filter, "filter")?;
    with_out(id, |s| Ok(s.list(&f)))
}

/// One `NoteInfo`, or `null`.
pub fn notes_note(id: u32, name: &str) -> Result<String> {
    with(id, |s| Ok(s.note(name))).and_then(opt)
}

/// Full-text search (`SearchHit[]`).
pub fn notes_search(id: u32, query: &str) -> Result<String> {
    with_out(id, |s| Ok(s.search(query)))
}

pub fn notes_tags(id: u32) -> Result<String> {
    with_out(id, |s| Ok(s.tags()))
}

pub fn notes_read(id: u32, name: &str) -> Result<String> {
    with(id, |s| s.read(name))
}

/// Saves a note's Markdown; returns its `NoteInfo`.
pub fn notes_write(id: u32, name: &str, text: &str) -> Result<String> {
    with_out(id, |s| s.write(name, text))
}

/// Creates a note (`NewNote` JSON: `title`, `body`, `kind`, `tint`, `link_url`, `wall_id`, `position`).
pub fn notes_create(id: u32, new_note: &str) -> Result<String> {
    let n: NewNote = arg_or_default(new_note, "new note")?;
    with_out(id, |s| s.create_note(n))
}

/// Renames the file; returns the new file name.
pub fn notes_rename(id: u32, name: &str, new_stem: &str) -> Result<String> {
    with(id, |s| s.rename_note(name, new_stem))
}

pub fn notes_set_title(id: u32, name: &str, title: &str) -> Result<String> {
    with_out(id, |s| s.set_title(name, title))
}

/// Moves a note to the trash (restorable).
pub fn notes_delete(id: u32, name: &str) -> Result<()> {
    with(id, |s| s.delete_note(name))
}

/// The trash (`TrashedNote[]`).
pub fn notes_trash(id: u32) -> Result<String> {
    with_out(id, |s| Ok(s.trash()))
}

/// Restores a trashed note; returns its file name.
pub fn notes_restore(id: u32, trash_name: &str) -> Result<String> {
    with(id, |s| s.restore_note(trash_name))
}

pub fn notes_delete_from_trash(id: u32, trash_name: &str) -> Result<()> {
    with(id, |s| s.delete_from_trash(trash_name))
}

/// Empties the trash; returns the number of notes removed.
pub fn notes_empty_trash(id: u32) -> Result<u32> {
    with(id, |s| s.empty_trash()).map(|n| n as u32)
}

pub fn notes_set_pinned(id: u32, name: &str, pinned: bool) -> Result<()> {
    with(id, |s| s.set_pinned(name, pinned))
}

pub fn notes_toggle_pin(id: u32, name: &str) -> Result<bool> {
    with(id, |s| s.toggle_pin(name))
}

pub fn notes_set_tint(id: u32, name: &str, tint: &str) -> Result<()> {
    with(id, |s| s.set_tint(name, Tint::from_name(tint)))
}

pub fn notes_set_kind(id: u32, name: &str, kind: &str) -> Result<()> {
    with(id, |s| s.set_kind(name, NoteKind::from_name(kind)))
}

pub fn notes_set_link_url(id: u32, name: &str, url: &str) -> Result<()> {
    with(id, |s| s.set_link_url(name, url))
}

/// Ticks or unticks task `index` (0-based among the note's tasks); returns the `NoteInfo`.
pub fn notes_toggle_task(id: u32, name: &str, index: u32) -> Result<String> {
    with_out(id, |s| s.toggle_task(name, index as i64))
}

pub fn notes_set_task(id: u32, name: &str, index: u32, checked: bool) -> Result<String> {
    with_out(id, |s| s.set_task(name, index as i64, checked))
}

pub fn notes_append_task(id: u32, name: &str, task: &str) -> Result<String> {
    with_out(id, |s| s.append_task(name, task))
}

/// `TaskItem[]` of a note.
pub fn notes_tasks(id: u32, name: &str) -> Result<String> {
    with_out(id, |s| s.tasks(name))
}

/// `Block[]` of a note for rendering.
pub fn notes_blocks(id: u32, name: &str) -> Result<String> {
    with_out(id, |s| s.blocks(name))
}

/// `Heading[]` of a note.
pub fn notes_outline(id: u32, name: &str) -> Result<String> {
    with_out(id, |s| s.outline(name))
}

/// The file name a `[[link]]` opens, or "".
pub fn notes_resolve_link(id: u32, target: &str) -> Result<String> {
    with(id, |s| Ok(s.resolve_link(target).unwrap_or_default()))
}

/// `LinkRef[]` (`target`, `file_name`) of a note's `[[links]]`.
pub fn notes_links(id: u32, name: &str) -> Result<String> {
    with_out(id, |s| s.links_of(name))
}

/// Notes linking to this one (`NoteInfo[]`).
pub fn notes_backlinks(id: u32, name: &str) -> Result<String> {
    with_out(id, |s| s.backlinks(name))
}

// MARK: - Files

/// Puts any file on a wall as a file card (`position` `{x, y}` JSON or "" for the next place); returns `NoteInfo`.
pub fn notes_attach_file(id: u32, original_name: &str, data: &[u8], wall_id: &str, position: &str) -> Result<String> {
    let p: Option<WallPoint> = if position.trim().is_empty() { None } else { Some(arg(position, "position")?) };
    with_out(id, |s| s.attach_file(original_name, data, wall_id, p))
}

/// The bytes of a file card's file.
pub fn notes_read_file_card(id: u32, name: &str) -> Result<Vec<u8>> {
    with(id, |s| s.read_file_card(name))
}

/// Stores a picture or file in `attachments/`; returns the link path to put in the Markdown.
pub fn notes_add_attachment(id: u32, name: &str, data: &[u8]) -> Result<String> {
    with(id, |s| s.add_attachment(name, data))
}

/// The bytes of `attachments/<name>`.
pub fn notes_read_attachment(id: u32, name: &str) -> Result<Vec<u8>> {
    with(id, |s| s.read_attachment(name))
}

// MARK: - Walls, cards, groups, connections

/// `Wall[]` (`id`, `title`).
pub fn notes_walls(id: u32) -> Result<String> {
    with_out(id, |s| Ok(s.walls()))
}

pub fn notes_default_wall_id(id: u32) -> Result<String> {
    with(id, |s| Ok(s.default_wall_id()))
}

pub fn notes_wall_of(id: u32, name: &str) -> Result<String> {
    with(id, |s| Ok(s.wall_of(name)))
}

pub fn notes_create_wall(id: u32, title: &str) -> Result<String> {
    with_out(id, |s| s.create_wall(title))
}

pub fn notes_rename_wall(id: u32, wall_id: &str, title: &str) -> Result<()> {
    with(id, |s| s.rename_wall(wall_id, title))
}

pub fn notes_delete_wall(id: u32, wall_id: &str) -> Result<()> {
    with(id, |s| s.delete_wall(wall_id))
}

pub fn notes_move_to_wall(id: u32, name: &str, wall_id: &str) -> Result<()> {
    with(id, |s| s.move_to_wall(name, wall_id))
}

/// What a wall shows (`WallBoard`: `wall`, `cards`, `groups`, `connections`).
pub fn notes_wall_board(id: u32, wall_id: &str) -> Result<String> {
    with_out(id, |s| s.wall_board(wall_id))
}

pub fn notes_move_card(id: u32, name: &str, x: f64, y: f64) -> Result<()> {
    with(id, |s| s.move_card(name, x, y))
}

pub fn notes_resize_card(id: u32, name: &str, width: f64, height: f64) -> Result<()> {
    with(id, |s| s.resize_card(name, width, height))
}

/// Lays the wall's cards out on the grid.
pub fn notes_arrange_wall(id: u32, wall_id: &str) -> Result<()> {
    with(id, |s| s.arrange_wall(wall_id))
}

pub fn notes_is_connected(id: u32, a: &str, b: &str) -> Result<bool> {
    with(id, |s| Ok(s.is_connected(a, b)))
}

pub fn notes_connect(id: u32, a: &str, b: &str) -> Result<bool> {
    with(id, |s| s.connect(a, b))
}

pub fn notes_disconnect(id: u32, a: &str, b: &str) -> Result<bool> {
    with(id, |s| s.disconnect(a, b))
}

/// Connects or disconnects two cards; returns whether they are connected now.
pub fn notes_toggle_connection(id: u32, a: &str, b: &str) -> Result<bool> {
    with(id, |s| s.toggle_connection(a, b))
}

/// A group frame (`WallGroup` JSON) on a wall.
#[allow(clippy::too_many_arguments)]
pub fn notes_create_group(id: u32, title: &str, tint: &str, x: f64, y: f64, width: f64, height: f64, wall_id: &str) -> Result<String> {
    with_out(id, |s| s.create_group(title, Tint::from_name(tint), x, y, width, height, wall_id))
}

/// File names of the cards inside a group.
pub fn notes_group_members(id: u32, group_id: &str) -> Result<String> {
    with_out(id, |s| s.group_members(group_id))
}

/// Moves a group and its cards.
pub fn notes_move_group(id: u32, group_id: &str, dx: f64, dy: f64) -> Result<()> {
    with(id, |s| s.move_group(group_id, dx, dy))
}

pub fn notes_resize_group(id: u32, group_id: &str, width: f64, height: f64) -> Result<()> {
    with(id, |s| s.resize_group(group_id, width, height))
}

pub fn notes_rename_group(id: u32, group_id: &str, title: &str) -> Result<()> {
    with(id, |s| s.rename_group(group_id, title))
}

pub fn notes_set_group_tint(id: u32, group_id: &str, tint: &str) -> Result<()> {
    with(id, |s| s.set_group_tint(group_id, Tint::from_name(tint)))
}

pub fn notes_delete_group(id: u32, group_id: &str) -> Result<()> {
    with(id, |s| s.delete_group(group_id))
}

// MARK: - Import and export

/// Imports a file by name: `.md`/`.txt`, `.enex` (Evernote), `.zip` (NOT42 or Markdown archive; folders become
/// walls); anything else becomes a file card. `modified_ms` < 0: unknown. Returns `ImportReport` JSON.
pub fn notes_import_file(id: u32, name: &str, data: &[u8], modified_ms: i64, wall_id: &str) -> Result<String> {
    let m = (modified_ms >= 0).then_some(modified_ms);
    with_out(id, |s| s.import_file(name, data, m, wall_id))
}

/// One note as `markdown`, `text` or `html` bytes.
pub fn notes_export_note(id: u32, name: &str, format: &str) -> Result<Vec<u8>> {
    let f = export_format(format)?;
    with(id, |s| s.export_note(name, f))
}

/// The download file name of a note export.
pub fn notes_export_file_name(id: u32, name: &str, format: &str) -> Result<String> {
    let f = export_format(format)?;
    with(id, |s| Ok(s.export_file_name(name, f)))
}

/// A zip of one wall (`wall_id`) or everything (""), as the Mac and iOS archive notes.
pub fn notes_export_archive(id: u32, wall_id: &str, name: &str) -> Result<Vec<u8>> {
    with(id, |s| s.export_archive(non_empty(wall_id), name))
}

// MARK: - Pure Markdown helpers

/// `Block[]` of Markdown text.
pub fn notes_markdown_blocks(text: &str) -> Result<String> {
    out(&blocks::parse_blocks(text))
}

/// A standalone HTML page of Markdown text.
pub fn notes_markdown_html(text: &str, title: &str) -> String {
    blocks::note_to_html(text, title)
}

/// `TaskItem[]` of Markdown text.
pub fn notes_markdown_tasks(text: &str) -> Result<String> {
    out(&markdown::tasks(text))
}

/// The text with task `index` ticked or unticked (only the box character changes).
pub fn notes_markdown_toggle_task(text: &str, index: u32) -> Result<String> {
    markdown::toggle_task(text, index as i64).ok_or_else(|| format!("No task {index}"))
}

/// The title of a note's text (front matter, first heading, else `stem`).
pub fn notes_markdown_title(text: &str, stem: &str) -> String {
    markdown::title(text, stem)
}

/// Tags of Markdown text (lower case, without `#`).
pub fn notes_markdown_tags(text: &str) -> Result<String> {
    out(&markdown::tags(text))
}

/// `[[wiki link]]` targets of Markdown text.
pub fn notes_markdown_links(text: &str) -> Result<String> {
    out(&markdown::wiki_links(text))
}

/// Markdown without marks.
pub fn notes_markdown_plain_text(text: &str) -> String {
    markdown::plain_text(text)
}

#[cfg(target_arch = "wasm32")]
mod js {
    use wasm_bindgen::prelude::*;

    type JsResult<T> = std::result::Result<T, JsError>;

    fn js<T>(r: crate::Result<T>) -> JsResult<T> {
        r.map_err(|e| JsError::new(&e))
    }

    macro_rules! export {
        ($($js_name:ident => fn $name:ident($($a:ident: $t:ty),*) -> $r:ty;)*) => {$(
            #[wasm_bindgen(js_name = $js_name)]
            #[allow(clippy::too_many_arguments)]
            pub fn $name($($a: $t),*) -> JsResult<$r> {
                js(super::$name($($a),*))
            }
        )*};
    }

    // Times and seeds cross the boundary as f64 (JavaScript numbers).
    #[wasm_bindgen(js_name = notesOpen)]
    pub fn notes_open(files: &str, now_ms: f64, seed: f64) -> JsResult<u32> {
        js(super::notes_open(files, now_ms as i64, seed as u64))
    }
    #[wasm_bindgen(js_name = notesClose)]
    pub fn notes_close(id: u32) -> bool {
        super::notes_close(id)
    }
    #[wasm_bindgen(js_name = notesSetNow)]
    pub fn notes_set_now(id: u32, now_ms: f64) -> JsResult<()> {
        js(super::notes_set_now(id, now_ms as i64))
    }
    #[wasm_bindgen(js_name = notesImportFile)]
    pub fn notes_import_file(id: u32, name: &str, data: &[u8], modified_ms: f64, wall_id: &str) -> JsResult<String> {
        js(super::notes_import_file(id, name, data, modified_ms as i64, wall_id))
    }
    #[wasm_bindgen(js_name = notesMarkdownHtml)]
    pub fn notes_markdown_html(text: &str, title: &str) -> String {
        super::notes_markdown_html(text, title)
    }
    #[wasm_bindgen(js_name = notesMarkdownTitle)]
    pub fn notes_markdown_title(text: &str, stem: &str) -> String {
        super::notes_markdown_title(text, stem)
    }
    #[wasm_bindgen(js_name = notesMarkdownPlainText)]
    pub fn notes_markdown_plain_text(text: &str) -> String {
        super::notes_markdown_plain_text(text)
    }

    export! {
        notesFiles => fn notes_files(id: u32) -> String;
        notesSetLabels => fn notes_set_labels(id: u32, labels: &str) -> ();
        notesSeedWelcome => fn notes_seed_welcome(id: u32, texts: &str) -> ();
        notesList => fn notes_list(id: u32, filter: &str) -> String;
        notesNote => fn notes_note(id: u32, name: &str) -> String;
        notesSearch => fn notes_search(id: u32, query: &str) -> String;
        notesTags => fn notes_tags(id: u32) -> String;
        notesRead => fn notes_read(id: u32, name: &str) -> String;
        notesWrite => fn notes_write(id: u32, name: &str, text: &str) -> String;
        notesCreate => fn notes_create(id: u32, new_note: &str) -> String;
        notesRename => fn notes_rename(id: u32, name: &str, new_stem: &str) -> String;
        notesSetTitle => fn notes_set_title(id: u32, name: &str, title: &str) -> String;
        notesDelete => fn notes_delete(id: u32, name: &str) -> ();
        notesTrash => fn notes_trash(id: u32) -> String;
        notesRestore => fn notes_restore(id: u32, trash_name: &str) -> String;
        notesDeleteFromTrash => fn notes_delete_from_trash(id: u32, trash_name: &str) -> ();
        notesEmptyTrash => fn notes_empty_trash(id: u32) -> u32;
        notesSetPinned => fn notes_set_pinned(id: u32, name: &str, pinned: bool) -> ();
        notesTogglePin => fn notes_toggle_pin(id: u32, name: &str) -> bool;
        notesSetTint => fn notes_set_tint(id: u32, name: &str, tint: &str) -> ();
        notesSetKind => fn notes_set_kind(id: u32, name: &str, kind: &str) -> ();
        notesSetLinkUrl => fn notes_set_link_url(id: u32, name: &str, url: &str) -> ();
        notesToggleTask => fn notes_toggle_task(id: u32, name: &str, index: u32) -> String;
        notesSetTask => fn notes_set_task(id: u32, name: &str, index: u32, checked: bool) -> String;
        notesAppendTask => fn notes_append_task(id: u32, name: &str, task: &str) -> String;
        notesTasks => fn notes_tasks(id: u32, name: &str) -> String;
        notesBlocks => fn notes_blocks(id: u32, name: &str) -> String;
        notesOutline => fn notes_outline(id: u32, name: &str) -> String;
        notesResolveLink => fn notes_resolve_link(id: u32, target: &str) -> String;
        notesLinks => fn notes_links(id: u32, name: &str) -> String;
        notesBacklinks => fn notes_backlinks(id: u32, name: &str) -> String;
        notesAttachFile => fn notes_attach_file(id: u32, original_name: &str, data: &[u8], wall_id: &str, position: &str) -> String;
        notesReadFileCard => fn notes_read_file_card(id: u32, name: &str) -> Vec<u8>;
        notesAddAttachment => fn notes_add_attachment(id: u32, name: &str, data: &[u8]) -> String;
        notesReadAttachment => fn notes_read_attachment(id: u32, name: &str) -> Vec<u8>;
        notesWalls => fn notes_walls(id: u32) -> String;
        notesDefaultWallId => fn notes_default_wall_id(id: u32) -> String;
        notesWallOf => fn notes_wall_of(id: u32, name: &str) -> String;
        notesCreateWall => fn notes_create_wall(id: u32, title: &str) -> String;
        notesRenameWall => fn notes_rename_wall(id: u32, wall_id: &str, title: &str) -> ();
        notesDeleteWall => fn notes_delete_wall(id: u32, wall_id: &str) -> ();
        notesMoveToWall => fn notes_move_to_wall(id: u32, name: &str, wall_id: &str) -> ();
        notesWallBoard => fn notes_wall_board(id: u32, wall_id: &str) -> String;
        notesMoveCard => fn notes_move_card(id: u32, name: &str, x: f64, y: f64) -> ();
        notesResizeCard => fn notes_resize_card(id: u32, name: &str, width: f64, height: f64) -> ();
        notesArrangeWall => fn notes_arrange_wall(id: u32, wall_id: &str) -> ();
        notesIsConnected => fn notes_is_connected(id: u32, a: &str, b: &str) -> bool;
        notesConnect => fn notes_connect(id: u32, a: &str, b: &str) -> bool;
        notesDisconnect => fn notes_disconnect(id: u32, a: &str, b: &str) -> bool;
        notesToggleConnection => fn notes_toggle_connection(id: u32, a: &str, b: &str) -> bool;
        notesCreateGroup => fn notes_create_group(id: u32, title: &str, tint: &str, x: f64, y: f64, width: f64, height: f64, wall_id: &str) -> String;
        notesGroupMembers => fn notes_group_members(id: u32, group_id: &str) -> String;
        notesMoveGroup => fn notes_move_group(id: u32, group_id: &str, dx: f64, dy: f64) -> ();
        notesResizeGroup => fn notes_resize_group(id: u32, group_id: &str, width: f64, height: f64) -> ();
        notesRenameGroup => fn notes_rename_group(id: u32, group_id: &str, title: &str) -> ();
        notesSetGroupTint => fn notes_set_group_tint(id: u32, group_id: &str, tint: &str) -> ();
        notesDeleteGroup => fn notes_delete_group(id: u32, group_id: &str) -> ();
        notesExportNote => fn notes_export_note(id: u32, name: &str, format: &str) -> Vec<u8>;
        notesExportFileName => fn notes_export_file_name(id: u32, name: &str, format: &str) -> String;
        notesExportArchive => fn notes_export_archive(id: u32, wall_id: &str, name: &str) -> Vec<u8>;
        notesMarkdownBlocks => fn notes_markdown_blocks(text: &str) -> String;
        notesMarkdownTasks => fn notes_markdown_tasks(text: &str) -> String;
        notesMarkdownToggleTask => fn notes_markdown_toggle_task(text: &str, index: u32) -> String;
        notesMarkdownTags => fn notes_markdown_tags(text: &str) -> String;
        notesMarkdownLinks => fn notes_markdown_links(text: &str) -> String;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const NOW: i64 = 1_767_225_600_000;

    fn v(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn session_round_trip_through_host_files() {
        let id = notes_open("", NOW, 7).unwrap();
        notes_set_labels(id, r#"{"my_wall":"Моя стена"}"#).unwrap();
        let welcome_id = notes_open("", NOW, 1).unwrap();
        notes_seed_welcome(welcome_id, "").unwrap();
        assert!(!v(&notes_list(welcome_id, "").unwrap()).as_array().unwrap().is_empty());
        notes_close(welcome_id);
        let wall = notes_default_wall_id(id).unwrap();
        let plan = v(&notes_create(id, &json!({"title": "Plan", "body": "# Plan\n- [ ] one\n- [x] two\nSee [[Ideas]] #work"}).to_string()).unwrap());
        let plan_name = plan["file_name"].as_str().unwrap().to_string();
        assert_eq!(plan_name, "Plan.md");
        assert_eq!(plan["open_tasks"], 1);
        assert_eq!(notes_wall_of(id, &plan_name).unwrap(), wall);
        let ideas = v(&notes_create(id, r##"{"title":"Ideas","body":"# Ideas\nback to [[Plan]]","tint":"mint","kind":"sticky"}"##).unwrap());
        let ideas_name = ideas["file_name"].as_str().unwrap().to_string();
        assert_eq!(ideas["tint"], "mint");
        assert_eq!(v(&notes_links(id, &plan_name).unwrap())[0]["file_name"], json!(ideas_name));
        assert_eq!(v(&notes_backlinks(id, &plan_name).unwrap())[0]["file_name"], json!(ideas_name));
        assert_eq!(notes_resolve_link(id, "Ideas").unwrap(), ideas_name);
        assert!(v(&notes_tags(id).unwrap()).as_array().unwrap().contains(&json!("work")));
        assert_eq!(v(&notes_list(id, r#"{"tag":"work"}"#).unwrap()).as_array().unwrap().len(), 1);
        assert_eq!(v(&notes_search(id, "back to").unwrap())[0]["file_name"], json!(ideas_name));
        assert_eq!(v(&notes_toggle_task(id, &plan_name, 0).unwrap())["open_tasks"], 0);
        assert_eq!(v(&notes_set_task(id, &plan_name, 1, false).unwrap())["open_tasks"], 1);
        v(&notes_append_task(id, &plan_name, "three").unwrap());
        assert_eq!(v(&notes_tasks(id, &plan_name).unwrap()).as_array().unwrap().len(), 3);
        assert!(!v(&notes_blocks(id, &plan_name).unwrap()).as_array().unwrap().is_empty());
        assert_eq!(v(&notes_outline(id, &plan_name).unwrap())[0]["text"], "Plan");
        assert!(notes_read(id, &plan_name).unwrap().contains("- [x] one"));
        notes_write(id, &plan_name, "# Plan\ntext").unwrap();
        assert_eq!(v(&notes_note(id, &plan_name).unwrap())["excerpt"], "text");
        assert_eq!(notes_note(id, "nope.md").unwrap(), "null");
        assert_eq!(v(&notes_set_title(id, &plan_name, "Big plan").unwrap())["title"], "Big plan");
        let renamed = notes_rename(id, &plan_name, "Big plan").unwrap();
        assert!(notes_toggle_pin(id, &renamed).unwrap());
        notes_set_pinned(id, &renamed, false).unwrap();
        notes_set_tint(id, &renamed, "rose").unwrap();
        notes_set_kind(id, &renamed, "link").unwrap();
        notes_set_link_url(id, &renamed, "https://off42.cc").unwrap();
        let info = v(&notes_note(id, &renamed).unwrap());
        assert_eq!((info["tint"].clone(), info["kind"].clone(), info["link_url"].clone()), (json!("rose"), json!("link"), json!("https://off42.cc")));

        // Walls, cards, groups, connections.
        let w2 = v(&notes_create_wall(id, "Second").unwrap());
        let w2id = w2["id"].as_str().unwrap().to_string();
        notes_rename_wall(id, &w2id, "Two").unwrap();
        notes_move_to_wall(id, &ideas_name, &w2id).unwrap();
        notes_move_card(id, &ideas_name, 40.0, 50.0).unwrap();
        notes_resize_card(id, &ideas_name, 300.0, 200.0).unwrap();
        let g = v(&notes_create_group(id, "Frame", "sky", 0.0, 0.0, 800.0, 600.0, &w2id).unwrap());
        let gid = g["id"].as_str().unwrap().to_string();
        assert_eq!(v(&notes_group_members(id, &gid).unwrap()), json!([ideas_name]));
        notes_move_group(id, &gid, 10.0, 10.0).unwrap();
        notes_resize_group(id, &gid, 900.0, 700.0).unwrap();
        notes_rename_group(id, &gid, "Box").unwrap();
        notes_set_group_tint(id, &gid, "amber").unwrap();
        let board = v(&notes_wall_board(id, &w2id).unwrap());
        assert_eq!(board["cards"][0]["x"], 50.0);
        assert_eq!(board["groups"][0]["title"], "Box");
        notes_move_to_wall(id, &ideas_name, &wall).unwrap();
        assert!(notes_connect(id, &renamed, &ideas_name).unwrap());
        assert!(notes_is_connected(id, &ideas_name, &renamed).unwrap());
        assert!(!notes_toggle_connection(id, &renamed, &ideas_name).unwrap());
        assert!(!notes_disconnect(id, &renamed, &ideas_name).unwrap());
        notes_arrange_wall(id, &wall).unwrap();
        notes_delete_group(id, &gid).unwrap();
        notes_delete_wall(id, &w2id).unwrap();
        assert!(v(&notes_walls(id).unwrap()).as_array().unwrap().iter().all(|w| w["id"] != json!(w2id)));

        // Files.
        let card = v(&notes_attach_file(id, "scan.pdf", b"%PDF-1.4", &wall, r#"{"x":5,"y":6}"#).unwrap());
        let card_name = card["file_name"].as_str().unwrap();
        assert_eq!(notes_read_file_card(id, card_name).unwrap(), b"%PDF-1.4");
        let link = notes_add_attachment(id, "pic.png", b"png").unwrap();
        assert!(link.contains("pic"));
        assert_eq!(notes_read_attachment(id, "pic.png").unwrap(), b"png");

        // Trash.
        notes_delete(id, &ideas_name).unwrap();
        let trash = v(&notes_trash(id).unwrap());
        let tname = trash[0]["trash_name"].as_str().unwrap().to_string();
        assert_eq!(notes_restore(id, &tname).unwrap(), ideas_name);
        notes_delete(id, &ideas_name).unwrap();
        assert_eq!(notes_empty_trash(id).unwrap(), 1);
        assert!(notes_delete_from_trash(id, "nope").is_err());

        // Export, then the host's files reopen the same notes.
        assert!(String::from_utf8(notes_export_note(id, &renamed, "html").unwrap()).unwrap().contains("<html"));
        assert!(notes_export_file_name(id, &renamed, "markdown").unwrap().ends_with(".md"));
        assert!(notes_export_note(id, &renamed, "pdf").is_err());
        let zip = notes_export_archive(id, "", "Export").unwrap();
        assert_eq!(&zip[..2], b"PK");
        notes_set_now(id, NOW + 1000).unwrap();
        let files = notes_files(id).unwrap();
        let before = v(&notes_list(id, r#"{"sort":"TitleAscending"}"#).unwrap());
        assert!(notes_close(id));
        assert!(notes_files(id).is_err());
        let id2 = notes_open(&files, NOW, 8).unwrap();
        let after = v(&notes_list(id2, r#"{"sort":"TitleAscending"}"#).unwrap());
        assert_eq!(before.as_array().unwrap().len(), after.as_array().unwrap().len());
        assert!(after.as_array().unwrap().iter().any(|n| n["file_name"] == json!(renamed) && n["tint"] == "rose"));

        // Import the archive into an empty session.
        let id3 = notes_open("[]", NOW, 9).unwrap();
        let report = v(&notes_import_file(id3, "Export.zip", &zip, -1, "").unwrap());
        assert_eq!((report["notes"].as_i64(), report["files"].as_i64()), (Some(1), Some(1)), "{report}");
        let md = v(&notes_import_file(id3, "loose.md", b"# Loose\nhi", NOW, "").unwrap());
        assert_eq!(md["notes"], 1);
        notes_close(id2);
        notes_close(id3);
        assert!(notes_open("{", 0, 0).is_err());
    }

    #[test]
    fn markdown_helpers() {
        let text = "---\ntitle: Front\n---\n# Head\n- [ ] a #Tag\nsee [[Other|alias]] **bold**";
        assert_eq!(notes_markdown_title(text, "x"), "Front");
        assert_eq!(v(&notes_markdown_tasks(text).unwrap())[0]["text"], "a #Tag");
        assert!(notes_markdown_toggle_task(text, 0).unwrap().contains("- [x] a"));
        assert!(notes_markdown_toggle_task(text, 5).is_err());
        assert_eq!(v(&notes_markdown_tags(text).unwrap()), json!(["tag"]));
        assert_eq!(v(&notes_markdown_links(text).unwrap()), json!(["Other"]));
        assert!(v(&notes_markdown_blocks(text).unwrap()).as_array().unwrap().len() >= 3);
        assert!(notes_markdown_html(text, "T").contains("<strong>bold</strong>"));
        assert!(!notes_markdown_plain_text("**b**").contains('*'));
    }
}
