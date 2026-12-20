//! CAL42 in the egui host: the window draws and reacts, and with `--features shots` and `OFF42_SHOTS_DIR` the views
//! are saved as PNGs (`cal42-<view>-<language>-<light|dark>.png`). Run once per language with `OFF42_LANGUAGE`.
use super::*;
use egui42::testing::{pane_harness, pane_shot};
use egui_kittest::kittest::Queryable;

/// A calendar in a temporary folder with a working week of sample events around today (screenshots only).
fn sample() -> (tempfile::TempDir, CalApp) {
    let dir = tempfile::tempdir().unwrap();
    let tz = "Europe/Vilnius";
    let mut app = CalApp::open(dir.path(), tz, Arc::new(SystemClock)).unwrap();
    let monday = week_days(app.anchor(), WeekStart::Monday)[0];
    let ids: Vec<String> = app.store().calendars().iter().map(|c| c.id.clone()).collect();
    let add = |app: &mut CalApp, day: i64, h: u32, m: u32, len: i64, title: &str, cal: usize, url: &str| {
        let d = monday.add_days(day);
        let mut ev = CalEvent::new(title, d.at(h, m), d.at(h, m) + len * 60, tz);
        ev.calendar_id = ids[cal % ids.len()].clone();
        ev.url = url.into();
        app.store.add_event(&ev).unwrap();
    };
    add(&mut app, 0, 9, 0, 60, &t("Planning"), 0, "");
    add(&mut app, 1, 11, 0, 90, &t("Budget review"), 1, "");
    add(&mut app, 2, 13, 0, 60, &t("Lunch with partners"), 2, "");
    add(&mut app, 2, 13, 30, 60, &t("Design review"), 1, "");
    add(&mut app, 3, 15, 0, 60, &t("Project call"), 1, "https://com.off42.cc/join/project");
    add(&mut app, 4, 10, 0, 60, &t("Sign the act"), 0, "");
    add(&mut app, 6, 17, 0, 60, &t("Training"), 2, "");
    let mut trip = CalEvent::new_all_day(&t("Trip"), monday.add_days(3), monday.add_days(4));
    trip.calendar_id = ids[3 % ids.len()].clone();
    app.store.add_event(&trip).unwrap();
    (dir, app)
}

fn lang() -> String {
    std::env::var("OFF42_LANGUAGE").unwrap_or_else(|_| "en".into())
}

#[test]
fn window_draws_views_and_editor() {
    crate::tests::english();
    for dark in [false, true] {
        let theme = if dark { "dark" } else { "light" };
        let (_dir, app) = sample();
        let mut h = pane_harness(Box::new(app), dark);
        h.run();
        pane_shot(&mut h, &format!("cal42-week-{}-{theme}", lang()));
        h.get_by_label(&t("Month")).click();
        h.run();
        assert_eq!(h.state().screen().top.segmented.as_ref().unwrap().selected, 2, "Month chosen in the window");
        pane_shot(&mut h, &format!("cal42-month-{}-{theme}", lang()));
        h.get_by_label(&t("Day")).click();
        h.run();
        pane_shot(&mut h, &format!("cal42-day-{}-{theme}", lang()));
        h.state_mut().send(Event::Click("new-event".into()));
        h.run();
        assert!(h.query_by_label(&t("Title")).is_some(), "the editor is open");
        pane_shot(&mut h, &format!("cal42-editor-{}-{theme}", lang()));
    }
}
