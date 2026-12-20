//! Window-free checks of NOT42: the welcome wall, editing with a delayed save, preview tasks and links, walls,
//! groups, connections, trash, import/export and folder sync — on a temporary notes folder.
use super::*;
use pane42::testing::{button, click, rows, shows, type_text};

pub(crate) fn english() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if std::env::var_os("OFF42_LANGUAGE").is_none() {
            std::env::set_var("OFF42_LANGUAGE", "en");
        }
    });
}

fn app() -> (tempfile::TempDir, NotApp) {
    english();
    let dir = tempfile::tempdir().unwrap();
    let app = NotApp::open(&dir.path().join("NOT42")).unwrap();
    (dir, app)
}

fn wall(screen: &Screen) -> WallView {
    screen
        .detail
        .blocks
        .iter()
        .find_map(|b| match b {
            Block::Wall(w) => Some(w.clone()),
            _ => None,
        })
        .expect("a wall")
}

fn card<'a>(w: &'a WallView, title: &str) -> &'a WallCard {
    w.cards.iter().find(|c| c.title == title).unwrap_or_else(|| panic!("no card {title}"))
}

#[test]
fn welcome_wall_on_first_start_with_cards_group_and_links() {
    let (dir, mut app) = app();
    let w = wall(&app.screen());
    assert_eq!(w.cards.len(), 3, "a checklist, a sticky and a link");
    assert_eq!(w.groups.len(), 1);
    assert!(!w.connections.is_empty());
    assert!(shows(&app.screen(), "Try NOT42"));
    // The Apple layout on disk.
    assert!(dir.path().join("NOT42/Notes/.not42-meta.json").is_file());
    assert!(std::fs::read_dir(dir.path().join("NOT42/Notes")).unwrap().flatten().any(|e| e.path().extension().is_some_and(|x| x == "md")));
    // Reopening does not seed again.
    drop(app);
    let again = NotApp::open(&dir.path().join("NOT42")).unwrap();
    assert_eq!(again.store().count(), 3);
}

#[test]
fn editing_saves_after_a_pause_and_on_close() {
    let (dir, mut app) = app();
    click(&mut app, "new-note");
    let name = app.open_note().unwrap().to_string();
    type_text(&mut app, "text", "# Plan\n\n- [ ] Call [[Anna]] #work\n- [x] Draft\n");
    // Not written yet: the save waits for a pause.
    assert!(!std::fs::read_to_string(dir.path().join("NOT42/Notes").join(&name)).unwrap().contains("Anna"));
    std::thread::sleep(SAVE_DELAY + Duration::from_millis(50));
    let (changed, effects) = app.poll();
    assert!(changed && effects.is_empty());
    let on_disk = std::fs::read_to_string(dir.path().join("NOT42/Notes").join(&name)).unwrap();
    assert!(on_disk.contains("[[Anna]]"));
    assert_eq!(app.store().note(&name).unwrap().title, "Plan");

    // Preview: the task box writes the file, the tag filters, the wiki link creates and opens "Anna".
    app.event(Event::Segment { id: "editor-mode".into(), index: 1 });
    assert!(shows(&app.screen(), "Call "));
    app.event(Event::Task { id: "preview".into(), index: 0, checked: true });
    assert!(app.store().read(&name).unwrap().contains("- [x] Call"));
    app.event(Event::Link("note:Anna".into()));
    let anna = app.open_note().unwrap().to_string();
    assert_ne!(anna, name);
    assert!(rows(&app.screen(), "backlinks").iter().any(|r| r.title == "Plan"), "Anna is linked from Plan");
    app.event(Event::Link("tag:work".into()));
    assert_eq!(app.view(), View::List);
    assert!(rows(&app.screen(), "notes").iter().any(|r| r.title == "Plan"));
    assert_eq!(app.event(Event::Link("https://off42.cc".into())), vec![Effect::OpenUrl("https://off42.cc".into())]);

    // Typing then closing the window saves at once.
    app.event(Event::Select { list: "notes".into(), id: format!("note:{name}") });
    type_text(&mut app, "text", "# Plan\n\nchanged");
    assert!(app.close_request().is_none());
    assert!(std::fs::read_to_string(dir.path().join("NOT42/Notes").join(&name)).unwrap().contains("changed"));
}

#[test]
fn wall_cards_move_connect_group_tint_and_walls() {
    let (_dir, mut app) = app();
    click(&mut app, "new-sticky");
    let sticky = app.open_note().unwrap().to_string();
    click(&mut app, "back");
    let w = wall(&app.screen());
    assert_eq!(w.cards.len(), 4);
    app.event(Event::CardMove { id: "wall".into(), card: sticky.clone(), x: 900.0, y: 500.0 });
    let c = wall(&app.screen()).cards.into_iter().find(|c| c.id == sticky).unwrap();
    assert_eq!((c.x, c.y), (900.0, 500.0));
    assert_eq!(c.color, tint_color(Tint::None, NoteKind::Sticky));

    // Connect the sticky to "Ideas" and back off again.
    let ideas = card(&wall(&app.screen()), "Ideas").id.clone();
    app.event(Event::Click(sticky.clone()));
    click(&mut app, "connect");
    let effects = app.event(Event::Click(ideas.clone()));
    assert_eq!(effects, vec![Effect::toast("Cards connected")]);
    assert!(app.store().is_connected(&sticky, &ideas));

    // Tint, pin, group around the selection.
    app.event(Event::Click(sticky.clone()));
    click(&mut app, "tint:mint");
    assert_eq!(app.store().note(&sticky).unwrap().tint, Tint::Mint);
    click(&mut app, "pin");
    assert!(app.store().note(&sticky).unwrap().pinned);
    click(&mut app, "group");
    type_text(&mut app, "dlg:text", "Today");
    click(&mut app, "dlg:ok");
    let w = wall(&app.screen());
    let g = w.groups.iter().find(|g| g.title == "Today").unwrap();
    assert!(g.x <= 900.0 && g.y <= 500.0 && g.x + g.w >= 900.0 + c.w);

    // A new wall; move the sticky there.
    click(&mut app, "new-wall");
    type_text(&mut app, "dlg:text", "Project");
    click(&mut app, "dlg:ok");
    assert!(shows(&app.screen(), "Project"));
    assert!(wall(&app.screen()).cards.is_empty());
    let project = app.store().walls().into_iter().find(|w| w.title == "Project").unwrap().id;
    let first = app.store().walls()[0].id.clone();
    app.event(Event::Select { list: "walls".into(), id: format!("wall:{first}") });
    app.event(Event::Click(sticky.clone()));
    click(&mut app, &format!("move:{project}"));
    assert_eq!(app.store().wall_of(&sticky), project);
}

#[test]
fn trash_restore_and_empty() {
    let (_dir, mut app) = app();
    let ideas = card(&wall(&app.screen()), "Ideas").id.clone();
    app.event(Event::Click(ideas.clone()));
    assert_eq!(click(&mut app, "delete"), vec![Effect::toast("Moved to Trash")]);
    assert_eq!(app.store().count(), 2);
    click(&mut app, "trash");
    let trashed = rows(&app.screen(), "trash")[0].id.clone();
    app.event(Event::Select { list: "trash".into(), id: trashed });
    assert!(button(&app.screen(), "restore").unwrap().enabled);
    click(&mut app, "restore");
    assert_eq!(app.store().count(), 3);
    app.event(Event::Click(app.store().resolve_link("Ideas").unwrap()));
    click(&mut app, "view:wall");
    app.event(Event::Click(ideas));
    click(&mut app, "delete");
    let effects = click(&mut app, "empty-trash");
    assert!(matches!(&effects[..], [Effect::Confirm { danger: true, .. }]));
    app.event(Event::Confirmed { request: "empty-trash".into(), ok: true });
    assert!(app.store().trash().is_empty());
}

#[test]
fn import_export_and_folder_sync() {
    let (dir, mut app) = app();
    let src = dir.path().join("in");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("Groceries.md"), "# Groceries\n\n- [ ] Milk\n").unwrap();
    std::fs::write(src.join("photo.bin"), [1u8, 2, 3]).unwrap();
    let effects = app.event(Event::Dropped(vec![src.join("Groceries.md"), src.join("photo.bin")]));
    assert!(effects.iter().any(|e| matches!(e, Effect::Toast { error: false, text } if text.contains("1 notes, 1 files"))), "{effects:?}");
    let groceries = app.store().resolve_link("Groceries").unwrap();
    assert!(wall(&app.screen()).cards.iter().any(|c| c.title == "photo.bin"), "a file card");

    // Export the note as HTML and the wall as a zip.
    app.event(Event::Click(groceries.clone()));
    let effects = click(&mut app, "export-html");
    assert!(matches!(&effects[..], [Effect::PickSave { .. }]));
    app.event(Event::Picked { request: "export-html".into(), paths: vec![dir.path().join("out")] });
    assert!(std::fs::read_to_string(dir.path().join("out.html")).unwrap().contains("Milk"));
    app.event(Event::Picked { request: "export-wall".into(), paths: vec![dir.path().join("wall.zip")] });
    assert_eq!(&std::fs::read(dir.path().join("wall.zip")).unwrap()[..2], b"PK");

    // Two-way sync: our notes go out, an outside note comes in.
    let shared = dir.path().join("shared");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(shared.join("From phone.md"), "# From phone\n").unwrap();
    let effects = app.event(Event::Picked { request: "sync".into(), paths: vec![shared.clone()] });
    assert!(matches!(&effects[..], [Effect::Toast { error: false, .. }]), "{effects:?}");
    assert!(shared.join(&groceries).is_file());
    assert!(app.store().resolve_link("From phone").is_some());
    assert!(button(&app.screen(), "sync-now").is_some());
    // The folder is remembered.
    drop(app);
    let again = NotApp::open(&dir.path().join("NOT42")).unwrap();
    assert_eq!(again.settings.sync_folder.as_deref(), Some(shared.as_path()));
}
