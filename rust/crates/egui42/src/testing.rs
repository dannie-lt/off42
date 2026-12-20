//! Headless harness for the egui host: structure assertions on every platform and, with the
//! `shots` feature and `OFF42_SHOTS_DIR` set, PNG renders of each window state for CI review.
use crate::Host;
pub use eframe::egui;
pub use egui_kittest;
use egui_kittest::kittest::{NodeT as _, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use suite42_app::start::{self, StartLayout};
use suite42_app::App;

pub const SIZE: [f32; 2] = [1280.0, 800.0];

/// The harness type apps use in their own window tests.
pub type AppHarness = Harness<'static, Host>;

/// An interface word in the current language, as the host shows it.
pub fn tr(source: &str) -> String {
    crate::ui::tr_pub(source)
}

/// A host window in a headless harness. Rendering is enabled only when screenshots are requested.
pub fn harness(app: Box<dyn App>, file: Option<&Path>, dark: bool) -> Harness<'static, Host> {
    harness_with_recent(app, file, dark, Vec::new())
}

/// A host window whose (in-memory) recent list starts as `recent`.
pub fn harness_with_recent(app: Box<dyn App>, file: Option<&Path>, dark: bool, recent: Vec<PathBuf>) -> Harness<'static, Host> {
    let host = Host::with_recent(app, file.map(Path::to_path_buf), false, recent);
    let theme = if dark { eframe::egui::Theme::Dark } else { eframe::egui::Theme::Light };
    #[allow(unused_mut)]
    let mut builder = Harness::builder()
        .with_size(SIZE)
        .with_theme(theme)
        .allow_missing_glyphs()
        .with_max_steps(8)
        .with_context_setup(crate::theme::install);
    #[cfg(feature = "shots")]
    if shots_dir().is_some() {
        builder = builder.wgpu();
    }
    let mut harness = builder.build_eframe(move |_| host);
    harness.run_steps(4);
    harness
}

pub fn shots_dir() -> Option<PathBuf> {
    std::env::var_os("OFF42_SHOTS_DIR").map(PathBuf::from).filter(|p| !p.as_os_str().is_empty())
}

/// Save the current frame as `<OFF42_SHOTS_DIR>/<name>.png` when screenshots are requested.
pub fn shot(harness: &mut Harness<'static, Host>, name: &str) {
    harness.run_steps(3);
    #[cfg(feature = "shots")]
    if let Some(dir) = shots_dir() {
        std::fs::create_dir_all(&dir).unwrap();
        harness.set_render_cursor(false);
        let image = harness.render().expect("render the host window");
        image.save(dir.join(format!("{name}.png"))).expect("write the screenshot");
    }
    #[cfg(not(feature = "shots"))]
    let _ = name;
}

#[track_caller]
fn expect(h: &Harness<'static, Host>, label: &str, state: &str) {
    assert!(h.query_all_by_label(label).next().is_some(), "{state}: no element labelled {label:?}");
}

/// Label and value texts of every node whose rect lies inside `area`.
fn texts_in(h: &Harness<'static, Host>, area: eframe::egui::Rect) -> Vec<String> {
    h.root()
        .children_recursive()
        .filter(|n| n.accesskit_node().bounding_box().is_some() && area.expand(1.0).contains_rect(n.rect()))
        .flat_map(|n| [n.accesskit_node().label(), n.accesskit_node().value()])
        .flatten()
        .filter(|t| !t.trim().is_empty())
        .collect()
}

/// The header bar shows the file name (and "Modified" when there are unsaved changes) and nothing of the app's
/// status line; the status bar owns the file state.
#[track_caller]
fn check_title_row(h: &Harness<'static, Host>, state: &str) {
    let title = h.get_by_label("Title bar").rect();
    let texts = texts_in(h, title);
    let name = h.state().file_title();
    assert!(texts.iter().any(|t| t == &name), "{state}: the header bar names the file {name:?}: {texts:?}");
    let modified = tr("Modified");
    assert_eq!(texts.iter().any(|t| t == &modified), h.state().modified(), "{state}: \"Modified\" in the header bar only with changes: {texts:?}");
    let status = h.state().app.status();
    for t in &texts {
        assert!(!t.contains('|') && !t.contains("[]"), "{state}: header bar shows debug text {t:?}");
        assert!(status.trim().is_empty() || !t.contains(status.trim()), "{state}: header bar shows App::status {t:?}");
    }
    for label in ["Main menu", "Undo", "Redo"] {
        assert!(h.query_all_by_label(label).any(|n| title.expand(1.0).contains_rect(n.rect())), "{state}: {label:?} is in the header bar");
    }
    // The status bar owns the file state; readable status fields only, never "|" separators or "[]".
    if h.state().show_status {
        expect(h, "Status bar", state);
        let bar = texts_in(h, h.get_by_label("Status bar").rect()).join(" ");
        for field in h.state().status_fields() {
            assert!(bar.contains(&field), "{state}: status bar shows {field:?}: {bar:?}");
            assert!(!field.contains('|') && !field.contains("[]"), "{state}: status bar shows debug text {field:?}");
        }
        if h.state().modified() {
            assert!(bar.contains(&modified), "{state}: the status bar says {modified:?}: {bar:?}");
        }
    }
}

/// The tool strip (36) holds the app's tools as icon buttons with their labels as accessible names and tooltips;
/// commands that do not fit are in the More… overflow. The one text action (LBL42's Print, PPT42's slide show) is
/// in the header bar.
#[track_caller]
fn check_toolbar(h: &mut Harness<'static, Host>, state: &str) {
    use eframe::egui::accesskit::Role;
    if let Some(title) = h.state().toolbar_primary_title() {
        let header = h.get_by_label("Title bar").rect();
        let node = h.query_all_by_label(&title).find(|n| header.expand(1.0).contains_rect(n.rect()));
        let node = node.unwrap_or_else(|| panic!("{state}: the primary {title:?} is in the header bar"));
        assert_eq!(node.accesskit_node().role(), Role::Button, "{state}: primary {title:?} is a button");
    }
    let commands = h.state().strip_commands();
    if commands.is_empty() {
        return;
    }
    let bar = h.get_by_label("Toolbar").rect();
    assert!((bar.height() - crate::ui::STRIP_HEIGHT_PUB).abs() <= 1.0, "{state}: the tool strip is 36 high ({bar:?})");
    if let Some(caption) = h.state().app.toolbar_caption().filter(|c| !c.trim().is_empty()) {
        assert!(h.query_all_by_label(&caption).any(|n| bar.expand(1.0).contains_rect(n.rect())), "{state}: the strip names {caption:?}");
    }
    let mut shown = Vec::new();
    for (_, title, _, _) in &commands {
        let node = h.query_all_by_label(title).find(|n| bar.expand(1.0).contains_rect(n.rect()));
        match node {
            Some(node) => {
                assert_eq!(node.accesskit_node().role(), Role::Button, "{state}: strip {title:?} is a button");
                let r = node.rect();
                assert!(r.width() <= 32.0 && r.height() <= 32.0, "{state}: strip {title:?} is an icon button, not text ({r:?})");
                shown.push(title.clone());
            }
            None => assert!(h.query_all_by_label("More tools").next().is_some(), "{state}: strip command {title:?} is neither shown nor in More…"),
        }
    }
    for node in h.root().children_recursive() {
        let ak = node.accesskit_node();
        if ak.bounding_box().is_none() || !bar.expand(1.0).contains_rect(node.rect()) {
            continue;
        }
        if let Some(label) = ak.label() {
            assert!(!(ak.role() == Role::Label && commands.iter().any(|c| c.1 == label)), "{state}: strip shows the command {label:?} as text");
        }
        if ak.role() == Role::Button {
            assert!(node.rect().width() <= 40.0, "{state}: strip button {:?} is wider than an icon ({:?})", ak.label(), node.rect());
        }
    }
    // The label is the tooltip of the first command.
    if let Some(title) = shown.first() {
        let center = h.query_all_by_label(title).find(|n| bar.contains_rect(n.rect())).unwrap().rect().center();
        h.hover_at(center);
        h.run_steps(6);
        let tips = h.query_all_by_label(title).filter(|n| !bar.expand(1.0).contains_rect(n.rect())).count();
        assert!(tips > 0, "{state}: hovering the strip's {title:?} shows a tooltip with its label");
        h.hover_at(eframe::egui::pos2(SIZE[0] / 2.0, SIZE[1] / 2.0));
        h.run_steps(3);
    }
}

/// Open the header bar's main menu ☰.
pub fn open_main_menu(h: &mut Harness<'static, Host>) {
    h.get_by_label("Main menu").click();
    h.run_steps(3);
}

/// Main menu › Save As…, then choose the format whose title contains `format` (a former export too).
pub fn save_as(h: &mut Harness<'static, Host>, format: &str) {
    open_main_menu(h);
    // Menu items carry their shortcut in the accessible name ("Save As… Ctrl+Shift+S").
    h.get_by_label_contains(&tr("Save As…")).click();
    h.run_steps(3);
    let label = tr("Format");
    h.get_by_role_and_label(eframe::egui::accesskit::Role::ComboBox, &label).click();
    h.run_steps(3);
    // An exact title first ("PDF" rather than "One PDF per page"), then a title containing `format`.
    match h.query_all_by_label(format).last() {
        Some(node) => node.click(),
        None => h.get_all_by_label_contains(format).last().unwrap_or_else(|| panic!("Save As offers {format:?}")).click(),
    }
    h.run_steps(3);
}

/// Run the inspector form's command (its button carries the command's name).
pub fn apply_inspector_form(h: &mut Harness<'static, Host>) {
    let title = h.state().inspector_tabs().into_iter().find(|t| t.0 == crate::ui::InspectorTab::Form).map(|t| t.1).expect("an inspector form");
    let pane = h.get_by_label("Inspector").rect();
    let button = h
        .query_all_by_label(&title)
        .filter(|n| n.accesskit_node().role() == eframe::egui::accesskit::Role::Button && pane.contains(n.rect().left_center()))
        .last()
        .expect("the form's command button");
    button.click();
    h.run_steps(3);
}

#[track_caller]
fn expect_text(h: &Harness<'static, Host>, text: &str, state: &str) {
    let found = h.query_all(egui_kittest::kittest::By::new().label_contains(text).include_labels()).next().is_some();
    assert!(found, "{state}: no text containing {text:?}");
}

/// Render and check the standard window states of one app. `make` builds a fresh document
/// model, `sample` is a document to open, and `parts` are labels that the opened document
/// window must show in addition to the shared chrome (for example "Sheets" or "Slides").
pub fn capture_states(prefix: &str, make: impl Fn() -> Box<dyn App>, sample: Option<&Path>, parts: &[&str]) {
    // Start window: the left column (icon, code, caption, buttons, version) and one flat recent list.
    let mut h = harness(make(), None, false);
    let layout = h.state().app.start_layout();
    if layout == StartLayout::Hidden {
        assert!(!h.state().home, "an app without a start window opens its document window");
    } else {
        assert!(h.state().home, "the start window is shown when no file was given");
        check_start_window(&mut h, sample, "start");
        shot(&mut h, &format!("{prefix}-01-home"));
        if h.state().has_templates {
            h.key_press_modifiers(eframe::egui::Modifiers::COMMAND | eframe::egui::Modifiers::SHIFT, eframe::egui::Key::N);
            h.run_steps(4);
            expect(&h, "Templates", "templates window");
            shot(&mut h, &format!("{prefix}-02-templates"));
            h.get_by_label("Cancel").click();
            h.run_steps(3);
        }
    }

    // Document window.
    let mut h = harness(make(), sample, false);
    assert!(!h.state().home, "a document opened from the command line shows the document window");
    for label in ["Title bar", "Main menu", "Undo", "Redo", "Status bar"] {
        expect(&h, label, "document");
    }
    for label in parts {
        expect(&h, label, "document");
    }
    for label in ["Document text", "Slide text"] {
        if let Some(node) = h.query_all_by_label(label).next() {
            let value = node.value().unwrap_or_default();
            assert!(!value.trim().is_empty(), "{label} shows the document's text");
        }
    }
    if let Some(name) = h.state().path.as_deref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()) {
        expect_text(&h, &name, "file name in the header bar");
    }
    if h.state().app.name() == "PDF42" && std::env::var_os("OFF42_REQUIRE_PDFIUM").is_some() {
        let start = std::time::Instant::now();
        while !h.state().pdf_page.as_ref().is_some_and(|page| page.ready().expect("PDF page failed to render"))
            || !h.state().pdf_thumbnails.values().all(|p| p.ready().expect("PDF thumbnail failed to render")) {
            assert!(start.elapsed().as_secs() < 15, "PDF page did not render");
            std::thread::sleep(std::time::Duration::from_millis(10));
            h.run_steps(1);
        }
    }
    check_title_row(&h, "document");
    check_toolbar(&mut h, "document");
    shot(&mut h, &format!("{prefix}-04-document"));
    // The inspector (Ctrl+Alt+I) docks at the right, 272 wide.
    if !h.state().inspector {
        h.key_press_modifiers(eframe::egui::Modifiers::COMMAND | eframe::egui::Modifiers::ALT, eframe::egui::Key::I);
        h.run_steps(3);
    }
    let pane = h.get_by_label("Inspector").rect();
    assert!((pane.width() - 272.0).abs() <= 2.0, "the inspector is 272 wide ({pane:?})");
    shot(&mut h, &format!("{prefix}-08-inspector"));

    // Functional checks on a separate window so the screenshots above stay deterministic.
    let mut b = harness(make(), None, false);
    if b.state().home && b.state().app.supports_new() {
        b.key_press_modifiers(eframe::egui::Modifiers::COMMAND, eframe::egui::Key::N);
        b.run_steps(3);
        assert!(!b.state().home, "Ctrl+N on the start window opens a new document");
        check_title_row(&b, "blank document");
        check_toolbar(&mut b, "blank document");
        if b.query_all_by_label("Document text").next().is_some() {
            // Typed text on a blank page reaches the model as one undoable edit.
            b.get_by_label("Document text").focus();
            b.run_steps(2);
            b.get_by_label("Document text").type_text("typed on Linux");
            b.run_steps(2);
            assert!(b.state().text_edited, "typing marks the page as edited");
            assert!(b.state_mut().commit_text());
            assert!(b.state().app.text().contains("typed on Linux"), "typed text is committed: {:?}", b.state().snack_text());
            assert!(b.state().app.can_undo(), "a committed edit can be undone");
            b.run_steps(2);
            check_title_row(&b, "edited document");
            b.get_by_label("Undo").click();
            b.run_steps(3);
            assert!(!b.state().app.text().contains("typed on Linux"), "the header bar's Undo reverts the edit");
            assert!(!b.state().text.contains("typed on Linux"), "the page shows the undone text");
        }
    }
    let mut f = harness(make(), sample, false);
    if f.query_all_by_label("Document text").next().is_some() {
        // Rich documents refuse plain-text edits; the page then reverts to the document's text.
        f.get_by_label("Document text").focus();
        f.run_steps(2);
        f.get_by_label("Document text").type_text(" typed");
        f.run_steps(2);
        assert!(f.state_mut().commit_text());
        let shown = f.state().text.clone();
        let model = suite42_app::from_native_text(&f.state().app.text());
        assert_eq!(shown, model, "after a commit the page shows exactly the document's text");
    }
    if f.query_all_by_label("Slide 2").next().is_some() {
        f.get_by_label("Slide 2").click();
        f.run_steps(3);
        assert_eq!(f.state().app.selected(), 1, "clicking a slide thumbnail selects it");
    }
    if f.query_all_by_label("Page 2").next().is_some() {
        f.get_all_by_label("Page 2").next().unwrap().click();
        f.run_steps(3);
        assert_eq!(f.state().app.selected(), 1, "clicking a page in the strip selects it");
    }
    if let Some((names, _)) = f.state().app.grid_sheets() {
        assert!(f.query_all_by_label(&names[0]).next().is_some(), "sheet tab {:?} is shown", names[0]);
        let before = names.len();
        if f.query_all_by_label("Add sheet").next().is_some() {
            f.get_by_label("Add sheet").click();
            f.run_steps(3);
            // A naming form may ask first, in the inspector: type a name into its labelled field and run it.
            let has_form = f.state().inspector_tabs().iter().any(|t| t.0 == crate::ui::InspectorTab::Form);
            if has_form {
                if f.query_all_by_label("Name").next().is_some() {
                    f.get_all_by_label("Name").last().unwrap().focus();
                    f.run_steps(2);
                    f.get_all_by_label("Name").last().unwrap().type_text("Totals");
                    f.run_steps(2);
                }
                apply_inspector_form(&mut f);
            }
            let after = f.state().app.grid_sheets().map_or(0, |(n, _)| n.len());
            assert_eq!(after, before + 1, "the + tab button adds a sheet ({:?}, form {has_form})", f.state().snack_text());
            f.run_steps(2);
            if has_form {
                assert!(f.query_all_by_label("Totals").next().is_some(), "the new sheet appears as a tab");
            }
        }
    }
    open_main_menu(&mut h);
    for item in ["Open…", "Save As…", "Close Window", "Quit", "Keyboard Shortcuts", "Settings…"] {
        let item = tr(item);
        assert!(h.query_all_by_label_contains(&item).next().is_some(), "main menu: no {item:?} item");
    }
    shot(&mut h, &format!("{prefix}-05-main-menu"));
    h.key_press(eframe::egui::Key::Escape);
    h.run_steps(2);
    if h.state().target_enabled(&suite42_app::menus::Target::Standard(suite42_app::menus::Standard::SaveAs)) {
        h.key_press_modifiers(eframe::egui::Modifiers::COMMAND | eframe::egui::Modifiers::SHIFT, eframe::egui::Key::S);
        h.run_steps(3);
        expect(&h, &tr("Format"), "Save As chooses the format");
        shot(&mut h, &format!("{prefix}-09-save-as"));
        h.get_by_label("Cancel").click();
        h.run_steps(2);
    }

    // Snackbar after an action, and the dark theme.
    let mut h = harness(make(), sample, true);
    if sample.is_some() {
        expect(&h, "Notification", "snackbar after opening");
        if let Some(tabs) = h.query_all_by_label("Sheets").next().map(|n| n.rect()) {
            let snack = h.get_by_label("Notification").rect();
            assert!(!snack.intersects(tabs), "the snackbar {snack:?} overlaps the sheet tabs {tabs:?}");
        }
    }
    shot(&mut h, &format!("{prefix}-06-dark"));
    let mut h = harness(make(), None, true);
    shot(&mut h, &format!("{prefix}-07-home-dark"));
}

/// The start window's structure (approved 2026-12-08): the left column with the app's icon, code and caption, the
/// buttons in the approved order (the first one primary) and the version; on the right one flat recent list with
/// search, pinned files first, no tabs and no headings.
#[track_caller]
pub fn check_start_window(h: &mut Harness<'static, Host>, sample: Option<&Path>, state: &str) {
    use eframe::egui::accesskit::Role;
    let name = h.state().app.name();
    let layout = h.state().app.start_layout();
    expect(h, "Start panel", state);
    let panel = h.get_by_label("Start panel").rect();
    assert!((panel.width() - 280.0).abs() <= 2.0, "{state}: the left column is 280 px wide ({panel:?})");
    let side = texts_in(h, panel);
    let caption = tr(crate::theme::app_info(name).title);
    for text in [start::app_title(name).to_string(), caption] {
        assert!(side.iter().any(|t| t == &text), "{state}: the left column shows {text:?}: {side:?}");
    }
    let version = start::version_line(crate::ui::tr_pub);
    assert!(side.iter().any(|t| t == &version), "{state}: the left column ends with {version:?}: {side:?}");
    let actions = start::start_actions(name, layout, h.state().has_templates, h.state().app.start_open_folder());
    let buttons: Vec<(String, f32)> = h
        .root()
        .children_recursive()
        .filter(|n| n.accesskit_node().role() == Role::Button && panel.contains_rect(n.rect()))
        .filter_map(|n| Some((n.accesskit_node().label()?, n.rect().top())))
        .collect();
    let mut sorted = buttons.clone();
    sorted.sort_by(|a, b| a.1.total_cmp(&b.1));
    let titles: Vec<String> = sorted.into_iter().map(|b| b.0).collect();
    let wanted: Vec<String> = actions.iter().map(|a| tr(start::action_title(name, *a))).collect();
    assert_eq!(titles, wanted, "{state}: the left column's buttons in the approved order");
    for gone in ["Start tabs", "Language"] {
        assert!(h.query_all_by_label(gone).next().is_none(), "{state}: the start window has no {gone:?}");
    }
    assert!(!h.root().children_recursive().any(|n| n.accesskit_node().role() == Role::Tab), "{state}: no tab switcher");
    if let Some(sample) = sample {
        if !h.state().recent.iter().any(|p| p == sample) {
            h.state_mut().recent = vec![sample.to_path_buf()];
        }
        h.run_steps(2);
    }
    expect(h, "Recent files", state);
    expect(h, &tr(start::words::SEARCH), state);
    if let Some(sample) = sample {
        let file = sample.file_name().unwrap().to_string_lossy().into_owned();
        expect_text(h, &file, "recent row");
    } else if h.state().recent.is_empty() {
        expect_text(h, &tr(start::words::EMPTY_TITLE), "empty recent list");
    }
}

/// The harness type of pane apps (EML42, COM42, CAL42, NOT42).
pub type PaneHarness = Harness<'static, crate::pane::PaneHost>;

/// A pane app's window (1280 × 800) in a headless harness. Nothing is opened or started outside the window: links
/// and files the model opens are recorded (`PaneHost::opened`) and file choosers are the in-window dialog, answered
/// with `PaneHost::answer_pick`. Rendering is enabled only when screenshots are requested.
pub fn pane_harness(app: Box<dyn pane42::PaneApp>, dark: bool) -> PaneHarness {
    let host = crate::pane::PaneHost::new(app, false);
    let theme = if dark { eframe::egui::Theme::Dark } else { eframe::egui::Theme::Light };
    #[allow(unused_mut)]
    let mut builder = Harness::builder()
        .with_size(SIZE)
        // Steps of a 60 Hz frame, so two clicks in a row are a double click.
        .with_step_dt(1.0 / 60.0)
        .with_theme(theme)
        .allow_missing_glyphs()
        .with_max_steps(8)
        .with_context_setup(crate::theme::install);
    #[cfg(feature = "shots")]
    if shots_dir().is_some() {
        builder = builder.wgpu();
    }
    let mut harness = builder.build_eframe(move |_| host);
    harness.run_steps(4);
    harness
}

/// Save a pane window as `<OFF42_SHOTS_DIR>/<name>.png` when screenshots are requested (feature `shots`).
pub fn pane_shot(harness: &mut PaneHarness, name: &str) {
    harness.run_steps(3);
    #[cfg(feature = "shots")]
    if let Some(dir) = shots_dir() {
        std::fs::create_dir_all(&dir).unwrap();
        harness.set_render_cursor(false);
        let image = harness.render().expect("render the pane window");
        image.save(dir.join(format!("{name}.png"))).expect("write the screenshot");
    }
    #[cfg(not(feature = "shots"))]
    let _ = name;
}
