//! # not42-core
//!
//! The portable notes engine of NOT42 for Windows, Linux, Android and the web, matching the Mac and iOS apps:
//! plain Markdown files in a notes folder, with walls, groups, connections, colours, pins and file cards in
//! `.not42-meta.json` (the Apple apps' format, key for key).
//!
//! * [`markdown`] — title, #tags, `[[wiki links]]`, tasks (toggle by index), outline, excerpt, plain text.
//! * [`blocks`] — Markdown → blocks with styled spans for renderers, and the HTML export.
//! * [`import`] — Markdown/text files and folders (Obsidian, Bear, iA Writer), Evernote `.enex`, zip archives.
//! * [`store`] — [`NotesStore`]: the folder (list, create, rename, trash, write atomically, rescan for outside
//!   changes), walls and groups, import/export, two-way folder sync.
//! * [`vfs`] — [`MemFs`] (browser, tests) and [`DiskFs`] (feature `fs`, not on wasm32).
//!
//! Everything except [`DiskFs`] and the path-taking store helpers compiles for `wasm32-unknown-unknown`.

pub mod blocks;
pub mod env;
pub mod error;
pub mod import;
pub mod markdown;
pub mod model;
pub mod store;
pub mod sync;
pub mod util;
pub mod vfs;
mod xml;

pub use blocks::{note_to_html, parse_blocks, parse_inline, Block, BlockKind, Span};
pub use env::{Environment, ManualEnvironment};
#[cfg(not(target_arch = "wasm32"))]
pub use env::SystemEnvironment;
pub use error::{NotError, NotResult};
pub use import::{ArchiveManifest, ImportFile, ImportFormat, ImportedAttachment, ImportedNote};
pub use markdown::{FrontMatter, Heading, NoteSummary, TaskItem, WikiLink};
pub use model::*;
pub use store::{embed_line, ExportFile, ExportFormat, ImportReport, LinkRef, NewNote, NotesStore, StoreLayout, WelcomeTexts};
pub use sync::{SyncAction, SyncActionKind, SyncReport, SyncState};
#[cfg(all(feature = "fs", not(target_arch = "wasm32")))]
pub use vfs::DiskFs;
pub use vfs::{FsEntry, MemFs, NoteFs};
