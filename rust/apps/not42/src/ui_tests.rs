//! NOT42 in the egui host: the wall and the editor draw and react; with `--features shots` and `OFF42_SHOTS_DIR` the
//! states are saved as `not42-<view>-<language>-<light|dark>.png`. Run once per language with `OFF42_LANGUAGE`.
use super::*;
use egui42::testing::{pane_harness, pane_shot};
use egui_kittest::kittest::Queryable;

fn lang() -> String {
    std::env::var("OFF42_LANGUAGE").unwrap_or_else(|_| "en".into())
}

#[test]
fn window_draws_wall_list_and_editor() {
    crate::tests::english();
    for dark in [false, true] {
        let theme = if dark { "dark" } else { "light" };
        let dir = tempfile::tempdir().unwrap();
        let app = NotApp::open(&dir.path().join("NOT42")).unwrap();
        let mut h = pane_harness(Box::new(app), dark);
        h.run();
        assert!(h.query_all_by_label(&t("Try NOT42")).next().is_some(), "the welcome card is drawn");
        pane_shot(&mut h, &format!("not42-wall-{}-{theme}", lang()));
        h.get_by_label(&t("List")).click();
        h.run();
        assert_eq!(h.state().screen().top.segmented.as_ref().unwrap().selected, 1);
        pane_shot(&mut h, &format!("not42-list-{}-{theme}", lang()));
        h.state_mut().send(Event::Click("new-checklist".into()));
        h.run();
        pane_shot(&mut h, &format!("not42-editor-{}-{theme}", lang()));
    }
}
