//! The notes engine on a temporary folder: notes, trash, card properties, tasks, blocks, links, walls, groups,
//! connections, file cards, imports and exports, and error mapping.
use super::*;
use crate::CommError;

fn engine() -> (tempfile::TempDir, Arc<NotesEngine>) {
    let dir = tempfile::tempdir().unwrap();
    let engine = NotesEngine::open(dir.path().join("Notes42").to_string_lossy().into_owned()).unwrap();
    (dir, engine)
}

fn new(title: &str, body: &str) -> NoteNew {
    NoteNew { title: title.into(), body: Some(body.into()), ..Default::default() }
}

#[test]
fn notes_text_tasks_links_and_trash() {
    let (dir, engine) = engine();
    engine.set_labels(NoteLabels {
        my_wall: "Моя стена".into(),
        see: "См.".into(),
        new_note: "Новая заметка".into(),
        new_group: "Новая группа".into(),
        first_task: "Первое".into(),
        second_task: "Второе".into(),
    });
    let plan = engine.create_note(new("Plan", "# Plan\n\n- [ ] Buy milk\n- [x] Call Ann #home\n\nSee [[Ideas]].\n")).unwrap();
    assert_eq!(plan.file_name, "Plan.md");
    assert_eq!((plan.open_tasks, plan.done_tasks), (1, 1));
    assert_eq!(plan.tags, ["home"]);
    let ideas = engine.create_note(new("Ideas", "Rust everywhere")).unwrap();
    let checklist = engine.create_note(NoteNew { kind: NoteKind::Checklist, ..Default::default() }).unwrap();
    assert_eq!(checklist.title, "Новая заметка");
    assert_eq!(engine.tasks(checklist.file_name.clone()).unwrap().len(), 2);

    let toggled = engine.toggle_task(plan.file_name.clone(), 0).unwrap();
    assert_eq!((toggled.open_tasks, toggled.done_tasks), (0, 2));
    engine.append_task(plan.file_name.clone(), "Water plants".into()).unwrap();
    engine.set_task(plan.file_name.clone(), 2, true).unwrap();
    assert!(engine.read(plan.file_name.clone()).unwrap().contains("- [x] Water plants"));
    let blocks = engine.blocks(plan.file_name.clone()).unwrap();
    assert_eq!(blocks[0].kind, NoteBlockKind::Heading);
    assert!(blocks.iter().any(|b| b.kind == NoteBlockKind::Task && b.checked));
    assert!(blocks.iter().flat_map(|b| &b.spans).any(|s| s.wiki && s.text.contains("Ideas")));
    assert_eq!(engine.outline(plan.file_name.clone()).unwrap()[0].text, "Plan");

    assert_eq!(engine.resolve_link("Ideas".into()).as_deref(), Some("Ideas.md"));
    assert_eq!(engine.links_of(plan.file_name.clone()).unwrap()[0].file_name, "Ideas.md");
    assert_eq!(engine.backlinks(ideas.file_name.clone()).unwrap()[0].file_name, "Plan.md");
    assert_eq!(engine.search("milk".into())[0].file_name, "Plan.md");
    assert!(engine.tags().contains(&"home".to_string()));

    engine.set_pinned(ideas.file_name.clone(), true).unwrap();
    assert!(engine.toggle_pin(plan.file_name.clone()).unwrap());
    assert!(!engine.toggle_pin(plan.file_name.clone()).unwrap());
    engine.set_tint(ideas.file_name.clone(), NoteTint::Mint).unwrap();
    engine.set_kind(ideas.file_name.clone(), NoteKind::Sticky).unwrap();
    let listed = engine.list(NoteFilter { kind: Some(NoteKind::Sticky), ..Default::default() });
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].tint, listed[0].pinned), (NoteTint::Mint, true));
    let sorted = engine.list(NoteFilter { sort: NoteSortOrder::TitleAscending, ..Default::default() });
    assert_eq!(sorted.first().unwrap().title, "Ideas");

    let renamed = engine.rename_note(ideas.file_name.clone(), "Big ideas".into()).unwrap();
    assert_eq!(renamed, "Big ideas.md");
    engine.write(renamed.clone(), "# Big ideas\nRust everywhere".into()).unwrap();
    assert_eq!(engine.note(renamed.clone()).unwrap().title, "Big ideas");
    assert_eq!(engine.set_title(renamed.clone(), "Huge ideas".into()).unwrap().title, "Huge ideas");

    engine.delete_note(renamed.clone()).unwrap();
    assert!(engine.note(renamed.clone()).is_none());
    let trash = engine.trash();
    assert_eq!(trash.len(), 1);
    assert_eq!(engine.restore_note(trash[0].trash_name.clone()).unwrap(), renamed);
    engine.delete_note(renamed.clone()).unwrap();
    assert_eq!(engine.empty_trash().unwrap(), 1);
    assert!(matches!(engine.read("missing.md".into()), Err(CommError::NotFound { .. })));
    assert!(matches!(engine.create_wall(" ".into()), Err(CommError::InvalidInput { .. })));
    assert!(matches!(engine.connect(plan.file_name.clone(), plan.file_name.clone()), Err(CommError::InvalidInput { .. })));

    // Outside change, then a new engine on the same folder.
    let folder = engine.notes_folder().unwrap();
    std::fs::write(std::path::Path::new(&folder).join("Outside.md"), "# Outside\n").unwrap();
    assert_eq!(engine.rescan().unwrap().added, ["Outside.md"]);
    let count = engine.count();
    drop(engine);
    let engine = NotesEngine::open(dir.path().join("Notes42").to_string_lossy().into_owned()).unwrap();
    assert_eq!(engine.count(), count);
    assert_eq!(engine.free_name("Plan".into()), "Plan 2.md");
}

#[test]
fn walls_groups_connections_files_import_and_export() {
    let (dir, engine) = engine();
    let first = engine.default_wall_id();
    let trip = engine.create_wall("Trip".into()).unwrap();
    assert_eq!(engine.walls().len(), 2);
    engine.rename_wall(trip.id.clone(), "Trip 2027".into()).unwrap();

    let a = engine.create_note(NoteNew { wall_id: trip.id.clone(), position: Some(NotePoint { x: 40.0, y: 40.0 }), ..new("Flights", "VNO → LIS") }).unwrap();
    let b = engine
        .create_note(NoteNew { wall_id: trip.id.clone(), position: Some(NotePoint { x: 2000.0, y: 2000.0 }), ..new("Hotel", "Alfama") })
        .unwrap();
    assert_eq!(engine.wall_of(a.file_name.clone()), trip.id);
    engine.move_card(a.file_name.clone(), 100.0, 120.0).unwrap();
    engine.resize_card(a.file_name.clone(), 300.0, 200.0).unwrap();
    assert_eq!(engine.card_rect(a.file_name.clone()), NoteRect { x: 100.0, y: 120.0, width: 300.0, height: 200.0 });

    assert!(engine.connect(a.file_name.clone(), b.file_name.clone()).unwrap());
    assert!(engine.is_connected(b.file_name.clone(), a.file_name.clone()));
    let group = engine.create_group("Bookings".into(), NoteTint::Sky, 80.0, 100.0, 400.0, 300.0, trip.id.clone()).unwrap();
    assert_eq!(engine.group_members(group.id.clone()).unwrap(), std::slice::from_ref(&a.file_name));
    engine.move_group(group.id.clone(), 10.0, 0.0).unwrap();
    assert_eq!(engine.card_rect(a.file_name.clone()).x, 110.0);
    engine.resize_group(group.id.clone(), 500.0, 300.0).unwrap();
    engine.rename_group(group.id.clone(), "Booked".into()).unwrap();
    engine.set_group_tint(group.id.clone(), NoteTint::Rose).unwrap();
    let board = engine.wall_board(trip.id.clone()).unwrap();
    assert_eq!(board.wall.title, "Trip 2027");
    assert_eq!(board.cards.len(), 2);
    assert_eq!(board.connections.len(), 1);
    assert_eq!((board.groups[0].title.as_str(), board.groups[0].tint), ("Booked", NoteTint::Rose));
    assert!(!engine.toggle_connection(a.file_name.clone(), b.file_name.clone()).unwrap());
    assert!(!engine.disconnect(a.file_name.clone(), b.file_name.clone()).unwrap());
    engine.delete_group(group.id.clone()).unwrap();
    engine.arrange_wall(trip.id.clone()).unwrap();
    assert!(matches!(engine.wall_board("nope".into()), Err(CommError::NotFound { .. })));

    let card = engine.attach_file("ticket.pdf".into(), b"%PDF-1.4".to_vec(), trip.id.clone(), None).unwrap();
    assert_eq!(card.kind, NoteKind::File);
    assert_eq!(card.attachment.as_ref().unwrap().original_name, "ticket.pdf");
    assert_eq!(engine.read_file_card(card.file_name.clone()).unwrap(), b"%PDF-1.4");
    assert!(engine.file_card_path(card.file_name.clone()).is_some());
    let stored = engine.add_attachment("photo.png".into(), vec![1, 2, 3]).unwrap();
    assert_eq!(engine.read_attachment(stored).unwrap(), [1, 2, 3]);

    // Export one wall as an archive and import it into another store with its layout.
    let archive = engine.export_archive(Some(trip.id.clone()), "Trip".into()).unwrap();
    assert!(archive.starts_with(b"PK"));
    assert_eq!(engine.export_file_name(a.file_name.clone(), NoteExportFormat::Html), "Flights.html");
    let html = String::from_utf8(engine.export_note(a.file_name.clone(), NoteExportFormat::Html).unwrap()).unwrap();
    assert!(html.contains("VNO → LIS"));
    let out = dir.path().join("export");
    assert!(engine.export_to_folder(out.to_string_lossy().into_owned(), None, "All".into()).unwrap() >= 3);
    engine.move_to_wall(b.file_name.clone(), first.clone()).unwrap();
    engine.delete_wall(trip.id.clone()).unwrap();

    let other = NotesEngine::open(dir.path().join("Other").to_string_lossy().into_owned()).unwrap();
    let report = other.import_file("Trip.zip".into(), archive, None, "".into()).unwrap();
    assert!(report.notes >= 1, "{report:?}");
    // A one-wall archive is flat (as iOS writes it) and lands on the wall it is imported into.
    assert!(other.note("Flights.md".into()).is_some() && other.note("Hotel.md".into()).is_some());
    let enex = r#"<?xml version="1.0" encoding="UTF-8"?><en-export><note><title>From Evernote</title><content><![CDATA[<en-note><div>Hello <b>there</b></div></en-note>]]></content></note></en-export>"#;
    let report = other.import_file("old.enex".into(), enex.as_bytes().to_vec(), Some(0), "".into()).unwrap();
    assert_eq!(report.notes, 1);
    let md = other.import_file("readme.md".into(), b"# Readme\ntext".to_vec(), None, "".into()).unwrap();
    assert_eq!(md.created, ["readme.md"]);
    std::fs::create_dir_all(dir.path().join("vault/Sub")).unwrap();
    std::fs::write(dir.path().join("vault/Sub/Deep.md"), "deep").unwrap();
    let vault = other.import_path(dir.path().join("vault").to_string_lossy().into_owned(), "".into()).unwrap();
    assert_eq!(vault.notes, 1);
    assert!(matches!(other.import_file("bad.zip".into(), b"not a zip".to_vec(), None, "".into()), Err(CommError::Format { .. })));

    let welcome = NotesEngine::open(dir.path().join("Welcome").to_string_lossy().into_owned()).unwrap();
    welcome
        .seed_welcome(NoteWelcomeTexts {
            group: "Начало".into(),
            try_title: "Попробуйте".into(),
            try_body: "- [ ] Откройте стену".into(),
            ideas_title: "Идеи".into(),
            ideas_body: "Файлы".into(),
            link_body: "Звонки".into(),
        })
        .unwrap();
    assert!(welcome.count() >= 2);
}

#[test]
fn markdown_helpers_and_apple_layout() {
    let text = "---\ntitle: Front\n---\n- [ ] one\n- [ ] two\n**bold** [[Link]]";
    assert_eq!(notes_markdown_title(text.into(), "stem".into()), "Front");
    assert_eq!(notes_markdown_tasks(text.into()).len(), 2);
    let toggled = notes_markdown_toggle_task(text.into(), 1).unwrap();
    assert!(toggled.contains("- [x] two"));
    assert!(notes_markdown_toggle_task(text.into(), 5).is_none());
    assert!(notes_markdown_blocks(text.into()).iter().flat_map(|b| b.spans.clone()).any(|s| s.bold));
    assert!(notes_markdown_html("# T".into(), "T".into()).contains("<h1"));
    assert!(!notes_markdown_plain_text("**a** _b_".into()).contains('*'));

    let dir = tempfile::tempdir().unwrap();
    let engine = NotesEngine::open_root(dir.path().join("NOT42").to_string_lossy().into_owned()).unwrap();
    engine.create_note(new("Apple", "layout")).unwrap();
    assert!(dir.path().join("NOT42/Notes/Apple.md").exists());
    assert!(dir.path().join("NOT42/Notes/.not42-meta.json").exists());
}
