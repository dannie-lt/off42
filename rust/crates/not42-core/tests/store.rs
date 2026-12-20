//! Store scenarios on memory and disk: notes, trash, walls, groups, links, import/export, outside changes and
//! folder sync. The clock is injected (`ManualEnvironment`) except where the disk sets times itself.

use not42_core::*;

const T0: i64 = 1_800_000_000_000;

fn mem_store(fs: MemFs) -> NotesStore {
    NotesStore::with_fs(Box::new(fs), StoreLayout::apple(), Box::new(ManualEnvironment::new(T0, 42))).unwrap()
}

fn note(store: &mut NotesStore, title: &str, body: &str) -> String {
    store
        .create_note(NewNote { title: title.into(), body: Some(body.into()), ..NewNote::default() })
        .unwrap()
        .file_name
}

#[test]
fn notes_metadata_tasks_and_text() {
    let mut s = NotesStore::in_memory(T0, 1);
    assert_eq!(s.count(), 0);
    let a = note(&mut s, "Plan", "# Plan\n\nShip it #work #Q1\n\n- [ ] one\n- [x] two\n\n[[Ideas]]\n");
    assert_eq!(a, "Plan.md");
    let info = s.note(&a).unwrap();
    assert_eq!(info.title, "Plan");
    assert_eq!(info.tags, vec!["q1", "work"]);
    assert_eq!((info.open_tasks, info.done_tasks), (1, 1));
    assert_eq!(info.links, vec!["Ideas"]);
    assert_eq!(info.modified_ms, T0);
    assert_eq!(info.wall_id, "main");
    assert_eq!(info.excerpt, "Ship it #work #Q1 ☐ one ☑ two Ideas");

    let toggled = s.toggle_task(&a, 0).unwrap();
    assert_eq!((toggled.open_tasks, toggled.done_tasks), (0, 2));
    assert!(s.read(&a).unwrap().contains("- [x] one"));
    assert!(s.toggle_task(&a, 9).is_err());
    let appended = s.append_task(&a, "three").unwrap();
    assert_eq!(appended.open_tasks, 1);

    // Same title → a free name.
    let b = note(&mut s, "plan", "# plan\n");
    assert_eq!(b, "plan 2.md");
    // Default bodies per kind.
    let c = s.create_note(NewNote { title: "Todo".into(), kind: NoteKind::Checklist, ..NewNote::default() }).unwrap();
    assert_eq!(s.read(&c.file_name).unwrap(), "# Todo\n\n- [ ] First task\n- [ ] Second task\n");
    assert_eq!(c.kind, NoteKind::Checklist);
    let l = s
        .create_note(NewNote { title: "Site".into(), kind: NoteKind::Link, link_url: "https://a.example".into(), ..NewNote::default() })
        .unwrap();
    assert_eq!((l.kind, l.link_url.as_str()), (NoteKind::Link, "https://a.example"));
    assert!(s.write("../x.md", "x").is_err());
    assert!(s.write("x.txt", "x").is_err());
}

#[test]
fn listing_filters_sorting_search_and_pins() {
    let mut s = NotesStore::in_memory(T0, 2);
    s.set_now(Some(T0));
    let a = note(&mut s, "Alpha", "# Alpha\n#red text\n");
    s.set_now(Some(T0 + 10));
    let b = note(&mut s, "Beta", "# Beta\nfind me here\n");
    s.set_now(Some(T0 + 20));
    let c = note(&mut s, "Gamma", "# Gamma\n#red\n");
    let names = |v: Vec<NoteInfo>| v.into_iter().map(|n| n.file_name).collect::<Vec<_>>();
    assert_eq!(names(s.notes()), vec![c.clone(), b.clone(), a.clone()]);
    s.set_pinned(&a, true).unwrap();
    assert_eq!(names(s.notes()), vec![a.clone(), c.clone(), b.clone()]);
    assert!(!s.toggle_pin(&a).unwrap());
    let f = NoteFilter { tag: "#RED".into(), sort: SortOrder::TitleAscending, ..NoteFilter::default() };
    assert_eq!(names(s.list(&f)), vec![a.clone(), c.clone()]);
    let f = NoteFilter { search: "FIND".into(), ..NoteFilter::default() };
    assert_eq!(names(s.list(&f)), vec![b.clone()]);
    let f = NoteFilter { sort: SortOrder::ModifiedOldest, ..NoteFilter::default() };
    assert_eq!(names(s.list(&f)), vec![a.clone(), b.clone(), c.clone()]);
    s.set_tint(&b, Tint::Rose).unwrap();
    s.set_kind(&b, NoteKind::Sticky).unwrap();
    let f = NoteFilter { kind: Some(NoteKind::Sticky), ..NoteFilter::default() };
    assert_eq!(names(s.list(&f)), vec![b.clone()]);
    assert_eq!(s.note(&b).unwrap().tint, Tint::Rose);
    let hits = s.search("gamma");
    assert_eq!(hits.len(), 1);
    assert!(hits[0].title_match);
    let hits = s.search("me here");
    assert_eq!(hits[0].snippet, "find me here");
    assert_eq!(s.tags(), vec!["red"]);
}

#[test]
fn rename_keeps_meta_and_links_backlinks_resolve() {
    let mut s = NotesStore::in_memory(T0, 3);
    let a = note(&mut s, "Ideas", "# Ideas\n");
    let b = note(&mut s, "Plan", "# Plan\nsee [[Ideas]] and [[Missing]]\n");
    let c = note(&mut s, "Other", "# Other\n[[ideas|alias]]\n");
    s.set_tint(&a, Tint::Mint).unwrap();
    s.set_pinned(&a, true).unwrap();
    assert!(s.connect(&b, &a).unwrap());
    let back: Vec<String> = s.backlinks(&a).unwrap().into_iter().map(|n| n.file_name).collect();
    assert_eq!(back.len(), 2);
    assert!(back.contains(&b) && back.contains(&c));
    let links = s.links_of(&b).unwrap();
    assert_eq!(links.iter().find(|l| l.target == "Ideas").unwrap().file_name, a);
    assert_eq!(links.iter().find(|l| l.target == "Missing").unwrap().file_name, "");

    let renamed = s.rename_note(&a, "Ideas list").unwrap();
    assert_eq!(renamed, "Ideas list.md");
    let info = s.note(&renamed).unwrap();
    assert!(info.pinned);
    assert_eq!(info.tint, Tint::Mint);
    assert!(s.is_connected(&b, &renamed));
    // The title (heading) still resolves the links.
    assert_eq!(s.resolve_link("Ideas").as_deref(), Some("Ideas list.md"));
    assert!(s.note(&a).is_none());
    let t = s.set_title(&renamed, "Better ideas").unwrap();
    assert_eq!(t.title, "Better ideas");
    assert!(s.read(&renamed).unwrap().starts_with("# Better ideas\n"));
}

#[test]
fn trash_restore_and_empty() {
    let mut s = NotesStore::in_memory(T0, 4);
    let a = note(&mut s, "Gone", "# Gone\n");
    let w = s.create_wall("Second").unwrap();
    s.move_to_wall(&a, &w.id).unwrap();
    s.set_tint(&a, Tint::Sky).unwrap();
    s.move_card(&a, 500.0, 600.0).unwrap();
    s.delete_note(&a).unwrap();
    assert!(s.note(&a).is_none());
    assert!(!s.meta().positions.contains_key(&a));
    let trash = s.trash();
    assert_eq!(trash.len(), 1);
    assert_eq!((trash[0].title.as_str(), trash[0].original_name.as_str(), trash[0].deleted_ms), ("Gone", "Gone.md", T0));
    let back = s.restore_note(&trash[0].trash_name).unwrap();
    assert_eq!(back, "Gone.md");
    let info = s.note(&back).unwrap();
    assert_eq!((info.tint, info.wall_id.clone()), (Tint::Sky, w.id.clone()));
    assert_eq!(s.card_rect(&back).0, WallPoint { x: 500.0, y: 600.0 });
    assert!(s.trash().is_empty());

    // A trashed file card's file goes when the trash is emptied.
    let f = s.attach_file("report.pdf", b"%PDF-1.4", "", None).unwrap();
    let stored = f.attachment.clone().unwrap().stored_path;
    assert!(stored.starts_with("Files/") && stored.ends_with("-report.pdf"));
    assert_eq!(s.read_file_card(&f.file_name).unwrap(), b"%PDF-1.4");
    s.delete_note(&f.file_name).unwrap();
    s.delete_note(&back).unwrap();
    assert_eq!(s.trash().len(), 2);
    assert_eq!(s.empty_trash().unwrap(), 2);
    assert!(s.trash().is_empty());
    assert_eq!(s.count(), 0);
}

#[test]
fn walls_cards_connections_and_groups() {
    let mut s = NotesStore::in_memory(T0, 5);
    let main = s.default_wall_id();
    let a = note(&mut s, "A", "# A\n");
    let b = note(&mut s, "B", "# B\n");
    let c = note(&mut s, "C", "# C\n");
    assert_eq!(s.card_rect(&a).0, WallPoint { x: 64.0, y: 84.0 });
    assert_eq!(s.card_rect(&b).0, WallPoint { x: 354.0, y: 84.0 });

    // Connecting adds a See link once; toggling removes the line, not the text.
    assert!(s.connect(&a, &b).unwrap());
    assert!(!s.connect(&b, &a).unwrap());
    assert_eq!(s.read(&a).unwrap(), "# A\n\nSee [[B]]\n");
    assert!(!s.toggle_connection(&a, &b).unwrap());
    assert!(s.toggle_connection(&a, &b).unwrap());
    assert_eq!(s.read(&a).unwrap(), "# A\n\nSee [[B]]\n");
    assert!(s.connect(&a, &a).is_err());

    s.move_card(&c, 1000.0, 1000.0).unwrap();
    s.resize_card(&c, 10.0, 500.0).unwrap();
    assert_eq!(s.card_rect(&c).1, WallSize { width: 120.0, height: 500.0 });

    let g = s.create_group("", Tint::Sky, 40.0, 40.0, 700.0, 300.0, "").unwrap();
    assert_eq!(g.title, "New Group");
    assert_eq!(g.wall_id.as_deref(), Some(main.as_str()));
    let mut members = s.group_members(&g.id).unwrap();
    members.sort();
    assert_eq!(members, vec![a.clone(), b.clone()]);
    s.move_group(&g.id, 10.0, 20.0).unwrap();
    assert_eq!(s.card_rect(&a).0, WallPoint { x: 74.0, y: 104.0 });
    assert_eq!(s.card_rect(&c).0, WallPoint { x: 1000.0, y: 1000.0 });
    s.resize_group(&g.id, 1.0, 1.0).unwrap();
    s.rename_group(&g.id, "  Plans ").unwrap();
    s.set_group_tint(&g.id, Tint::Rose).unwrap();
    let board = s.wall_board(&main).unwrap();
    assert_eq!(board.cards.len(), 3);
    assert_eq!(board.connections, vec![Connection { from: a.clone(), to: b.clone() }]);
    let bg = &board.groups[0];
    assert_eq!((bg.title.as_str(), bg.tint, bg.width, bg.height), ("Plans", Tint::Rose, 280.0, 200.0));

    // A second wall; deleting it moves its notes back and drops its frames.
    let w = s.create_wall("Projects").unwrap();
    s.move_to_wall(&c, &w.id).unwrap();
    s.create_group("On projects", Tint::None, 0.0, 0.0, 300.0, 300.0, &w.id).unwrap();
    assert_eq!(s.wall_board(&main).unwrap().connections.len(), 1);
    assert_eq!(s.wall_board(&w.id).unwrap().cards.len(), 1);
    assert!(s.move_to_wall(&c, "nope").is_err());
    s.rename_wall(&w.id, "Work").unwrap();
    assert_eq!(s.walls()[1].title, "Work");
    s.delete_wall(&w.id).unwrap();
    assert_eq!(s.note(&c).unwrap().wall_id, main);
    assert_eq!(s.meta().groups.len(), 1);
    assert!(s.delete_wall(&main).is_err(), "the last wall stays");
    s.arrange_wall(&main).unwrap();
    s.delete_group(&g.id).unwrap();
    assert!(s.meta().groups.is_empty());
    s.disconnect(&a, &b).unwrap();
    assert!(s.wall_board(&main).unwrap().connections.is_empty());
}

#[test]
fn opens_a_mac_folder_and_keeps_its_meta() {
    let mut fs = MemFs::new();
    let meta = r#"{"tints":{"a.md":"amber"},"kinds":{"b.md":"sticky"},"linkURLs":{"c.md":"https:\/\/x.example"},
        "attachments":{},"pinned":["b.md"],"positions":{"a.md":{"x":10,"y":20}},"links":[["a.md","b.md"]],
        "groups":[{"id":"G1","title":"Old","tint":"mint","x":0,"y":0,"width":620,"height":360}],
        "walls":[{"id":"W1","title":"Mine"},{"id":"W2","title":"Other"}],"noteWalls":{"c.md":"W2"},"emptyWallHintShown":true,"macOnly":[1,2]}"#;
    fs.insert("Notes/.not42-meta.json", meta.as_bytes().to_vec(), 1);
    fs.insert("Notes/a.md", b"# Alpha\n".to_vec(), 3);
    fs.insert("Notes/b.md", b"sticky text".to_vec(), 2);
    fs.insert("Notes/c.md", b"# Site\n".to_vec(), 1);
    fs.insert("Notes/.hidden.md", b"# no".to_vec(), 1);
    fs.insert("Notes/readme.txt", b"no".to_vec(), 1);
    let mut s = mem_store(fs);
    let notes = s.notes();
    assert_eq!(notes.iter().map(|n| n.file_name.as_str()).collect::<Vec<_>>(), vec!["b.md", "a.md", "c.md"]);
    let b = s.note("b.md").unwrap();
    assert_eq!((b.title.as_str(), b.kind, b.pinned, b.wall_id.as_str()), ("b", NoteKind::Sticky, true, "W1"));
    let c = s.note("c.md").unwrap();
    assert_eq!((c.kind, c.link_url.as_str(), c.wall_id.as_str()), (NoteKind::Link, "https://x.example", "W2"));
    assert_eq!(s.card_rect("a.md").0, WallPoint { x: 10.0, y: 20.0 });
    assert_eq!(s.wall_board("W1").unwrap().groups.len(), 1, "a frame without wallId is on the first wall");
    // Positions were given to the notes that had none, and the meta was written back with the Mac's keys.
    assert!(s.meta().positions.contains_key("b.md"));
    s.set_tint("c.md", Tint::Lavender).unwrap();
    let files = s.export_archive_files(None, "x").unwrap();
    assert!(!files.is_empty());
    let json: serde_json::Value = serde_json::from_slice(&s.meta().to_json()).unwrap();
    assert_eq!(json["macOnly"], serde_json::json!([1, 2]));
    assert_eq!(json["emptyWallHintShown"], true);
    assert_eq!(json["tints"]["c.md"], "lavender");
    assert_eq!(json["noteWalls"]["c.md"], "W2");
}

#[test]
fn unreadable_meta_is_kept_as_a_copy() {
    let mut fs = MemFs::new();
    fs.insert("Notes/.not42-meta.json", b"{broken".to_vec(), 1);
    fs.insert("Notes/a.md", b"# A".to_vec(), 1);
    let s = mem_store(fs);
    // Positions were assigned, so the meta was rewritten after keeping the broken one.
    assert_eq!(s.walls().len(), 1);
    assert!(s.meta().positions.contains_key("a.md"));
    let exported = s.export_archive_files(None, "n").unwrap();
    assert!(exported.iter().any(|f| f.path == "n/My Wall/A.md"));
}

#[test]
fn import_vault_enex_and_zip_round_trip() {
    let mut s = NotesStore::in_memory(T0, 6);
    let files = vec![
        ImportFile { path: "Assets/diagram.png".into(), data: vec![0x89, 0x50, 0x4E, 0x47], modified_ms: None },
        ImportFile { path: ".obsidian/app.json".into(), data: b"{}".to_vec(), modified_ms: None },
        ImportFile { path: "Projects/Plan.md".into(), data: "---\ntitle: План\ntags: [launch]\n---\n![[diagram.png]]\n- [ ] go\n".as_bytes().to_vec(), modified_ms: Some(T0 - 5000) },
        ImportFile { path: "Notes.txt".into(), data: b"Just text".to_vec(), modified_ms: None },
    ];
    let r = s.import_folder_files("Vault", files, "").unwrap();
    assert_eq!(r.notes, 2);
    let walls: Vec<String> = s.walls().into_iter().map(|w| w.title).collect();
    assert!(walls.contains(&"Vault".to_string()) && walls.contains(&"Projects".to_string()));
    let plan = s.note("Plan.md").unwrap();
    assert_eq!(plan.title, "План");
    assert_eq!(plan.tags, vec!["launch"]);
    assert_eq!(plan.modified_ms, T0 - 5000);
    assert_eq!(s.read_attachment("diagram.png").unwrap(), vec![0x89, 0x50, 0x4E, 0x47]);

    // A different file with the same attachment name: renamed, the link follows.
    let other = "![[diagram.png]]\n";
    let r = s
        .import_folder_files(
            "Vault",
            vec![
                ImportFile { path: "diagram.png".into(), data: vec![1, 2, 3], modified_ms: None },
                ImportFile { path: "Second.md".into(), data: other.as_bytes().to_vec(), modified_ms: None },
            ],
            "",
        )
        .unwrap();
    assert_eq!(r.notes, 1);
    assert!(s.read("Second.md").unwrap().contains("(attachments/diagram%202.png)"));
    assert_eq!(s.read_attachment("diagram 2.png").unwrap(), vec![1, 2, 3]);

    // Evernote.
    let enex = "<en-export><note><title>Meeting</title><content><![CDATA[<en-note><div>Hi <b>all</b></div></en-note>]]></content><tag>work</tag></note></en-export>";
    let r = s.import_file("export.enex", enex.as_bytes(), None, "").unwrap();
    assert_eq!(r.notes, 1);
    let m = s.note(&r.created[0]).unwrap();
    assert_eq!(m.title, "Meeting");
    assert_eq!(m.tags, vec!["work"]);
    assert!(s.import_file("bad.enex", b"nothing", None, "").is_err());

    // A file card, then the whole store out as a zip and back into a fresh store.
    let card = s.attach_file("photo.png", &[9, 9, 9], "", Some(WallPoint { x: 900.0, y: 50.0 })).unwrap();
    assert_eq!(card.kind, NoteKind::File);
    assert!(card.attachment.as_ref().unwrap().is_image);
    s.set_tint(&plan.file_name, Tint::Amber).unwrap();
    s.connect(&plan.file_name, &card.file_name).unwrap();
    let projects = s.walls().into_iter().find(|w| w.title == "Projects").unwrap();
    s.create_group("Frame", Tint::Mint, 30.0, 30.0, 400.0, 300.0, &projects.id).unwrap();
    let zip = s.export_archive(None, "Backup").unwrap();

    let mut t = NotesStore::in_memory(T0, 7);
    let r = t.import_file("Backup.zip", &zip, None, "").unwrap();
    assert_eq!(r.notes + r.files, s.count() as i64);
    assert_eq!(r.files, 1);
    assert_eq!(t.count(), s.count());
    let plan2 = t.list(&NoteFilter { search: "План".into(), ..NoteFilter::default() });
    assert_eq!(plan2.len(), 1);
    assert_eq!(plan2[0].tint, Tint::Amber);
    let pw = t.walls().into_iter().find(|w| w.title == "Projects").unwrap();
    assert_eq!(plan2[0].wall_id, pw.id);
    assert_eq!(t.read(&plan2[0].file_name).unwrap(), s.read(&plan.file_name).unwrap(), "Markdown identical after the round trip");
    assert!(t.read(&plan2[0].file_name).unwrap().contains("![diagram.png](attachments/diagram.png)"));
    assert_eq!(t.read_attachment("diagram.png").unwrap(), vec![0x89, 0x50, 0x4E, 0x47]);
    let card2 = t.list(&NoteFilter { kind: Some(NoteKind::File), ..NoteFilter::default() });
    assert_eq!(card2.len(), 1);
    assert_eq!(t.read_file_card(&card2[0].file_name).unwrap(), vec![9, 9, 9]);
    assert!(!t.read(&card2[0].file_name).unwrap().contains("attachments/photo.png"), "the embed line is removed again");
    assert!(t.is_connected(&plan2[0].file_name, &card2[0].file_name));
    assert_eq!(t.wall_board(&pw.id).unwrap().groups.len(), 1);
}

#[test]
fn note_exports() {
    let mut s = NotesStore::in_memory(T0, 8);
    let a = note(&mut s, "Report <1>", "# Report <1>\n\n- [x] done **well**\n[Site](https://a.example)\n");
    let html = String::from_utf8(s.export_note(&a, ExportFormat::Html).unwrap()).unwrap();
    assert!(html.contains("<title>Report &lt;1&gt;</title>") && html.contains("<strong>well</strong>"));
    assert!(html.contains("<a href=\"https://a.example\">Site</a>"));
    let txt = String::from_utf8(s.export_note(&a, ExportFormat::Text).unwrap()).unwrap();
    assert_eq!(txt, "Report <1>\n\n☑ done well\nSite (https://a.example)\n");
    assert_eq!(s.export_file_name(&a, ExportFormat::Html), "Report  1.html");
    let f = s.attach_file("scan.pdf", b"pdf", "", None).unwrap();
    let md = String::from_utf8(s.export_note(&f.file_name, ExportFormat::Markdown).unwrap()).unwrap();
    assert!(md.ends_with("\n[scan.pdf](attachments/scan.pdf)\n"), "{md}");
    // A wall-only archive is flat (the iOS layout).
    let files = s.export_archive_files(Some("main"), "Wall").unwrap();
    assert!(files.iter().any(|f| f.path == "Wall/scan.pdf.md"), "{:?}", files.iter().map(|f| &f.path).collect::<Vec<_>>());
    assert!(files.iter().any(|f| f.path == "Wall/attachments/scan.pdf"));
    assert!(files.iter().any(|f| f.path == "Wall/.not42/wall.json"));
}

#[test]
fn two_way_sync_with_another_folder() {
    let mut s = NotesStore::in_memory(T0, 9);
    let a = note(&mut s, "One", "# One\n");
    s.add_attachment("pic.png", &[1]).unwrap();
    let mut remote = MemFs::new();
    let mut state = SyncState::default();
    let r = s.sync_with_folder(&mut remote, "Synced", &mut state).unwrap();
    assert_eq!(r.changed, 1);
    assert_eq!(remote.read("Synced/One.md").unwrap(), b"# One\n");
    assert!(remote.exists("Synced/attachments/pic.png"));

    remote.insert("Synced/One.md", b"# Edited outside\n".to_vec(), T0 + 1);
    remote.insert("Synced/New.md", b"# New\n".to_vec(), T0 + 1);
    s.sync_with_folder(&mut remote, "Synced", &mut state).unwrap();
    assert_eq!(s.read(&a).unwrap(), "# Edited outside\n");
    assert_eq!(s.note("New.md").unwrap().title, "New");

    s.write(&a, "# Mine\n").unwrap();
    remote.insert("Synced/One.md", b"# Theirs\n".to_vec(), T0 + 2);
    let r = s.sync_with_folder(&mut remote, "Synced", &mut state).unwrap();
    assert_eq!(r.conflicts, 1);
    let copy = "One (conflict 2027-01-15 0800).md";
    assert_eq!(s.read(copy).unwrap(), "# Theirs\n");
    assert_eq!(remote.read("Synced/One.md").unwrap(), b"# Mine\n");
    assert!(remote.exists(&format!("Synced/{copy}")));

    let quiet = s.sync_with_folder(&mut remote, "Synced", &mut state).unwrap();
    assert!(quiet.actions.iter().all(|a| a.kind == SyncActionKind::Same));

    remote.remove_file("Synced/New.md").unwrap();
    s.sync_with_folder(&mut remote, "Synced", &mut state).unwrap();
    assert!(s.note("New.md").is_none());
    assert_eq!(s.trash().iter().filter(|t| t.original_name == "New.md").count(), 1, "goes to the trash, not deleted");
}

#[cfg(all(feature = "fs", not(target_arch = "wasm32")))]
mod disk {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn set_mtime(p: &std::path::Path, ms: u64) {
        let f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
        f.set_modified(UNIX_EPOCH + Duration::from_millis(ms)).unwrap();
    }

    #[test]
    fn folder_store_detects_outside_changes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Existing.md"), "# Existing\n#tag\n").unwrap();
        let mut s = NotesStore::open(dir.path()).unwrap();
        s.set_environment(Box::new(ManualEnvironment::new(T0, 1)));
        assert_eq!(s.note("Existing.md").unwrap().tags, vec!["tag"]);
        assert!(dir.path().join(".not42-meta.json").exists(), "positions were written");
        assert!(s.rescan().unwrap().is_empty());

        let a = note(&mut s, "Mine", "# Mine\n");
        let p = dir.path().join(&a);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "# Mine\n");
        let leftovers: Vec<_> = std::fs::read_dir(dir.path()).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().contains("tmp")).collect();
        assert!(leftovers.is_empty());

        // Another app edits, adds and removes files.
        std::fs::write(&p, "# Mine, edited elsewhere\n").unwrap();
        set_mtime(&p, 1_900_000_000_000);
        std::fs::write(dir.path().join("Cloud.md"), "# From the cloud\n").unwrap();
        std::fs::remove_file(dir.path().join("Existing.md")).unwrap();
        let cs = s.rescan().unwrap();
        assert_eq!(cs.added, vec!["Cloud.md"]);
        assert_eq!(cs.modified, vec![a.clone()]);
        assert_eq!(cs.removed, vec!["Existing.md"]);
        assert_eq!(s.note(&a).unwrap().title, "Mine, edited elsewhere");
        assert_eq!(s.note(&a).unwrap().modified_ms, 1_900_000_000_000);

        // Another app rewrites the meta file.
        let mut meta = s.meta().clone();
        meta.tints.insert("Cloud.md".into(), Tint::Rose);
        std::fs::write(dir.path().join(".not42-meta.json"), meta.to_json()).unwrap();
        set_mtime(&dir.path().join(".not42-meta.json"), 1_900_000_000_001);
        let cs = s.rescan().unwrap();
        assert!(cs.meta_reloaded);
        assert_eq!(s.note("Cloud.md").unwrap().tint, Tint::Rose);

        // File cards stay inside the folder (attachments/), with an absolute stored path as on the Mac.
        let f = s.attach_file("/somewhere/Doc.pdf", b"pdf", "", None).unwrap();
        let stored = f.attachment.unwrap().stored_path;
        assert!(std::path::Path::new(&stored).is_absolute() && std::path::Path::new(&stored).exists());
        assert!(stored.contains("attachments"));

        // Trash is hidden and restorable on disk too.
        s.delete_note("Cloud.md").unwrap();
        assert!(dir.path().join(".trash/Cloud.md").exists());
        let back = s.restore_note("Cloud.md").unwrap();
        assert!(dir.path().join(&back).exists());
    }

    #[test]
    fn apple_data_layout_and_import_export_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Notes")).unwrap();
        std::fs::create_dir_all(dir.path().join("Files")).unwrap();
        let mut s = NotesStore::open(dir.path().join("Notes")).unwrap();
        assert_eq!(s.layout(), &StoreLayout::apple());
        let f = s.attach_file("clip.mov", b"mov", "", None).unwrap();
        let stored = f.attachment.unwrap().stored_path;
        assert!(stored.contains("Files"), "{stored}");

        let vault = dir.path().join("Vault");
        std::fs::create_dir_all(vault.join("Sub")).unwrap();
        std::fs::write(vault.join("Top.md"), "# Top\n[[Inner]]\n").unwrap();
        std::fs::write(vault.join("Sub/Inner.md"), "# Inner\n").unwrap();
        let r = s.import_path(&vault, "").unwrap();
        assert_eq!(r.notes, 2);
        assert_eq!(s.backlinks("Inner.md").unwrap()[0].file_name, "Top.md");

        let out = dir.path().join("out");
        let n = s.export_to_folder(&out, None, "All").unwrap();
        assert!(n >= 4);
        assert!(out.join("All/.not42/wall.json").exists());
        let mut t = NotesStore::open(dir.path().join("Second")).unwrap();
        let r = t.import_path(out.join("All"), "").unwrap();
        assert_eq!(r.notes + r.files, 3);

        let mut state = SyncState::default();
        let synced = dir.path().join("Synced");
        std::fs::create_dir_all(&synced).unwrap();
        let rep = t.sync_with_path(&synced, &mut state).unwrap();
        assert_eq!(rep.changed, 3);
        assert!(synced.join("Top.md").exists());
    }
}
