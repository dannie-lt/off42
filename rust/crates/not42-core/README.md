# not42-core

The portable notes engine of NOT42 for Windows, Linux, Android and the web. It reads and writes the same notes
folder as the Mac (`Sources/NOT42/NotApp.swift`, `NotInterchange.swift`) and iOS
(`ios/OFF42/Views/Suite/NotModel.swift`, `NotExchange.swift`) apps: plain Markdown files, with walls, groups,
connections, colours, pins and file cards in `.not42-meta.json`, key for key.

No user interface: desktop (egui/Win32), UniFFI (`off42-mobile`) and wasm (`off42-wasm`) bindings sit on top.
Public model types are plain data (serde; `String`, `Vec`, `i64`, `f64`, `bool`, `Option`, field-less enums).

## Modules

| Module | Purpose |
| --- | --- |
| `markdown` | Front matter, title, #tags, `[[wiki links]]`, tasks (list, toggle by index), outline, excerpt, plain text, kind inference. Pure functions on `&str`. |
| `blocks` | Markdown → `Block`s (heading, paragraph, list item, task, quote, code, rule) with styled `Span`s; HTML export. |
| `import` | Markdown/text files and folders (Obsidian, Bear, iA Writer), Evernote `.enex`, zip read/write, the NOT42 archive manifest (`.not42/wall.json`). Bytes in, `ImportedNote`s out. |
| `store` | `NotesStore`: the notes folder on a `NoteFs` — listing, create/rename/trash/restore, atomic writes, rescan for outside changes, walls/cards/groups/connections, links and backlinks, file cards, import/export, two-way folder sync. |
| `sync` | Two-way sync plan (`plan`), state and report types. |
| `vfs` | `NoteFs` trait; `MemFs` (in memory); `DiskFs` (feature `fs`, not on wasm32). |
| `model` | `Meta` (the meta file), `Wall`, `WallGroup`, `WallPoint`, `WallSize`, `FileAttachment`, `Tint`, `NoteKind`, `NoteInfo`, `NoteFilter`, `SortOrder`, `SearchHit`, `ChangeSet`, `WallBoard`, `WallCard`, `Connection`, `TrashedNote`, `Labels`. |
| `env` | `Environment` (clock + identifiers); `ManualEnvironment` (injected, wasm); `SystemEnvironment` (not wasm32). |
| `util` | File-name rules, percent encoding, text decoding (UTF-8/UTF-16/Windows-1251), MD5, Base64, UTC dates. |
| `error` | `NotError { Io, NotFound, Invalid, Format }`, `NotResult<T>`. |

## Public API

Notes are identified by file name (`"Plan.md"`); walls and groups by id.

`NotesStore`

* Opening: `with_fs(Box<dyn NoteFs>, StoreLayout, Box<dyn Environment>)`, `in_memory(now_ms, seed)`,
  `open(folder)` and `open_root(root)` (feature `fs`, not wasm32), `set_environment`, `set_now(Option<i64>)`,
  `set_labels(Labels)`, `labels`, `layout`, `meta`, `notes_folder`.
* Folder: `rescan() -> ChangeSet`, `notes()`, `list(&NoteFilter)`, `note(name)`, `count()`, `search(query)`,
  `tags()`, `read(name)`, `write(name, text)`, `free_name(stem)`, `create_note(NewNote)`,
  `rename_note(name, new_stem)`, `set_title(name, title)`.
* Trash: `delete_note(name)`, `trash()`, `restore_note(trash_name)`, `delete_from_trash(trash_name)`,
  `empty_trash()`.
* Meta: `set_pinned`, `toggle_pin`, `set_tint`, `set_kind`, `set_link_url`.
* Text: `toggle_task(name, index)`, `set_task(name, index, checked)`, `append_task(name, task)`, `tasks(name)`,
  `blocks(name)`, `outline(name)`.
* Links: `resolve_link(target)`, `links_of(name) -> Vec<LinkRef>`, `backlinks(name)`.
* Files: `attach_file(original_name, data, wall_id, position)`, `read_file_card(name)`, `file_card_path(name)`,
  `resolve_attachment(&FileAttachment)`, `add_attachment(name, data)`, `read_attachment(name)`.
* Walls: `walls()`, `default_wall_id()`, `wall_of(name)`, `create_wall(title)`, `rename_wall(id, title)`,
  `delete_wall(id)`, `move_to_wall(name, wall_id)`, `wall_board(wall_id) -> WallBoard`, `card_rect(name)`,
  `move_card(name, x, y)`, `resize_card(name, w, h)`, `arrange_wall(wall_id)`.
* Connections: `is_connected(a, b)`, `connect(a, b)`, `disconnect(a, b)`, `toggle_connection(a, b)`.
* Groups: `create_group(title, tint, x, y, w, h, wall_id)`, `group_members(id)`, `move_group(id, dx, dy)`,
  `resize_group(id, w, h)`, `rename_group(id, title)`, `set_group_tint(id, tint)`, `delete_group(id)`.
* Import: `import_file(name, data, modified_ms, wall_id) -> ImportReport`,
  `import_folder_files(folder_title, Vec<ImportFile>, wall_id)`, `add_imported(Vec<ImportedNote>, wall_title,
  wall_id)`, `import_path(path, wall_id)` (fs).
* Export: `export_note(name, ExportFormat::{Markdown, Text, Html}) -> Vec<u8>`, `export_markdown(name)`,
  `export_file_name(name, format)`, `export_archive_files(wall_id: Option<&str>, name) -> Vec<ExportFile>`,
  `export_archive(wall_id, name) -> zip bytes`, `export_to_folder(dest, wall_id, name)` (fs).
* Folder sync: `sync_with_folder(&mut dyn NoteFs, remote_dir, &mut SyncState) -> SyncReport`,
  `sync_with_path(folder, &mut SyncState)` (fs).
* `seed_welcome(&WelcomeTexts)`: the Mac's welcome wall.

Free functions: `markdown::{split_front_matter, front_matter_tags, strip_code_spans, tags, wiki_link_target,
wiki_link_list, wiki_links, tasks, task_counts, toggle_task, set_task, toggle_task_line, append_task, outline,
title, set_title, first_url, infer_kind, plain_text, excerpt, summarize}`, `blocks::{parse_blocks, parse_inline,
spans_to_html, blocks_to_html, note_to_html}`, `import::{convert_markdown, import_folder, import_text_file,
parse_enex, enml_to_markdown, read_zip, write_zip, detect_format, attachment_link_path, free_attachment_name}`,
`sync::plan`, `store::{embed_line, linked_attachment_names}`.

## On-disk layout

```
NOT42/                      Apple data folder (open_root), or open(folder) on any folder of .md files
  Notes/
    *.md                    one note per file; title = front-matter title, else first "# " heading, else file name
    .not42-meta.json        tints, kinds, linkURLs, attachments, pinned, positions, links, groups, walls,
                            noteWalls, emptyWallHintShown (+ cardSizes, this crate's addition)
    attachments/            files notes link to: ![x](attachments/x.png)
    .trash/                 deleted notes + .not42-trash.json (this crate's addition; hidden)
  Files/                    file-card files "<8 hex>-<name>"; storedPath in the meta is absolute on disk
```

`open(folder)` uses the folder itself as `Notes` and keeps file-card files in its `attachments/`, so a folder
synced by a cloud drive is self-contained. When the folder is named `Notes` and has a sibling `Files`, it opens
the Apple layout instead. File-card files are found by their stored path, else by name in `Files/` or
`attachments/` (paths from another device).

The meta file is written with every key the Apple apps require; unknown keys are kept; unknown tint or kind names
read as `none`/`note`. A meta file that cannot be parsed is kept as `.not42-meta.unreadable.json` before the first
rewrite.

Archives (`export_archive`): `<Name>/[<Wall>/]<Title>.md`, `attachments/` beside the notes, and
`<Name>/.not42/wall.json` (the iOS `NotArchiveManifest`: walls, cards with position/kind/tint/link/file/pin, links,
frames). Exporting everything uses one folder per wall, as the Mac; one wall is flat, as iOS. The Mac imports
folders as walls, iOS restores the layout, and `import_file` does both.

## Features

* `fs` (default): `DiskFs`, `NotesStore::{open, open_root, import_path, export_to_folder, sync_with_path}`.
  Ignored on `wasm32`, where the store runs on `MemFs` (`in_memory` or `with_fs`).

Checks: `cargo test -p not42-core`, `cargo clippy -p not42-core --all-targets`,
`cargo check -p not42-core --target wasm32-unknown-unknown`, `cargo check -p not42-core --target x86_64-pc-windows-gnu`.

## Behaviour notes and limits

* Delete moves to `.trash/` (restorable); the Mac deletes outright and does not show this trash.
* Tags, links and tasks are not read inside fenced code or `code spans` (the Apple apps count them there).
  Tags follow the Mac: a word starting with one `#`, then letters, digits, `_`, `-`; front-matter `tags`, `tag`,
  `keywords` count too.
* Task toggling changes only the box character, so line endings and the rest of the file are preserved.
* `rescan` compares modification time and size; an outside edit that keeps both unchanged is not seen. The meta
  file is last-writer-wins between apps (re-read by `rescan` when it changed).
* Notes are a flat folder, as on the Mac; walls are the notebooks. Sub-folders are not listed (imports turn them
  into walls).
* Card sizes (`cardSizes`) are not known to the Apple apps, which drop the key when they rewrite the meta file.
* Folder-sync conflict copies are stamped in UTC (the Mac uses local time); sync digests are MD5, kept by the
  caller in `SyncState`.
* The `blocks` renderer is small: no tables, HTML, setext headings, reference links or footnotes.
* No PDF export (the Apple apps have one); HTML, Markdown, text and zip are provided.
* Imports hold the imported files in memory. `NotesStore` is `Send`, not `Sync`: bindings wrap it in a mutex.
