//! Window-free checks of CAL42: views, editing, repetition, interchange and subscriptions on a fixed clock.
use super::*;
use cal42_core::FixedClock;
use pane42::testing::{button, click, rows, shows, type_text};
use std::io::{Read, Write};
use std::net::TcpListener;

/// Monday 14 January 2030, 10:00 in Vilnius (08:00 UTC).
const NOW: i64 = 1_894_608_000;
const TZ: &str = "Europe/Vilnius";

/// English unless a run asks for another language (`OFF42_LANGUAGE`); set before the first translation.
pub(crate) fn english() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if std::env::var_os("OFF42_LANGUAGE").is_none() {
            std::env::set_var("OFF42_LANGUAGE", "en");
        }
    });
}

fn app() -> (tempfile::TempDir, CalApp) {
    english();
    let dir = tempfile::tempdir().unwrap();
    let app = CalApp::open(dir.path(), TZ, Arc::new(FixedClock(NOW))).unwrap();
    (dir, app)
}

fn calendar(screen: &Screen) -> CalendarView {
    screen
        .detail
        .blocks
        .iter()
        .find_map(|b| match b {
            Block::Calendar(v) => Some(v.clone()),
            _ => None,
        })
        .expect("a calendar view")
}

fn add_via_slot(app: &mut CalApp, date: &str, minute: u32, title: &str) {
    app.event(Event::CalSlot { id: "calendar".into(), date: date.into(), minute: Some(minute) });
    let s = app.screen();
    assert_eq!(field_value(&s, "ed:start-date").as_deref(), Some(date));
    assert_eq!(field_value(&s, "ed:start-time").unwrap(), hm(minute));
    assert_eq!(field_value(&s, "ed:end-time").unwrap(), hm(minute + 60), "an hour by default");
    type_text(app, "ed:title", title);
    let effects = click(app, "ed:save");
    assert!(effects.is_empty(), "{effects:?}");
    assert!(app.screen().dialog.is_none(), "saved and closed");
}

#[test]
fn week_view_shows_today_now_and_new_events() {
    let (_dir, mut app) = app();
    let s = app.screen();
    let v = calendar(&s);
    assert_eq!(v.mode, CalMode::Week);
    assert_eq!(v.columns.len(), 7);
    assert_eq!(v.columns[0].date, "2030-01-14", "weeks start on Monday in English");
    assert!(v.columns[0].today);
    assert_eq!(v.now, Some((0, 10 * 60)), "now line at 10:00 local");
    assert!(shows(&s, "14–20 January 2030"));

    add_via_slot(&mut app, "2030-01-16", 13 * 60, "Lunch");
    add_via_slot(&mut app, "2030-01-16", 13 * 60 + 30, "Overlap");
    let v = calendar(&app.screen());
    let lunch = v.timed.iter().find(|i| i.title == "Lunch").unwrap();
    let overlap = v.timed.iter().find(|i| i.title == "Overlap").unwrap();
    assert_eq!((lunch.column, lunch.start_minute, lunch.end_minute), (2, 780, 840));
    assert_eq!((lunch.lanes, overlap.lanes), (2, 2), "overlapping events share the column");
    assert_ne!(lunch.lane, overlap.lane);

    // Saved on disk.
    let dir = app.store().dir().unwrap();
    let again = CalApp::open(Path::new(&dir), TZ, Arc::new(FixedClock(NOW))).unwrap();
    assert_eq!(again.store().events().len(), 2);
}

#[test]
fn editor_validates_and_edits_and_deletes() {
    let (_dir, mut app) = app();
    click(&mut app, "new-event");
    type_text(&mut app, "ed:end-time", "08:00");
    click(&mut app, "ed:save");
    assert!(shows(&app.screen(), "The event ends before it starts."));
    type_text(&mut app, "ed:end-time", "nine");
    click(&mut app, "ed:save");
    assert!(shows(&app.screen(), "Enter times as HH:MM."));
    type_text(&mut app, "ed:end-time", "10:30");
    type_text(&mut app, "ed:title", "Planning");
    app.event(Event::Segment { id: "ed:alert".into(), index: 3 });
    click(&mut app, "ed:add-call");
    assert!(field_value(&app.screen(), "ed:url").unwrap().starts_with("https://com.off42.cc/join/planning"));
    click(&mut app, "ed:save");
    let ev = app.store().events().into_iter().find(|e| e.title == "Planning").unwrap();
    assert_eq!((ev.alarms.clone(), ev.time_zone.as_str()), (vec![15], TZ));

    // Click → details → Edit.
    let item = calendar(&app.screen()).timed[0].id.clone();
    app.event(Event::Click(item.clone()));
    assert!(button(&app.screen(), "join").is_some(), "the call link offers Join Call");
    assert_eq!(app.event(Event::Click("join".into())), vec![Effect::OpenUrl(ev.url.clone())]);
    click(&mut app, "open-event");
    type_text(&mut app, "ed:title", "Planning 2");
    click(&mut app, "ed:save");
    assert_eq!(app.store().event(&ev.id).unwrap().title, "Planning 2");

    // Undo and Redo.
    click(&mut app, "undo");
    assert_eq!(app.store().event(&ev.id).unwrap().title, "Planning");
    click(&mut app, "redo");
    assert_eq!(app.store().event(&ev.id).unwrap().title, "Planning 2");

    app.event(Event::Click(item));
    let effects = click(&mut app, "delete");
    assert!(matches!(&effects[..], [Effect::Toast { error: false, .. }]));
    assert!(app.store().events().is_empty());
}

#[test]
fn repeating_events_drag_and_scope() {
    let (_dir, mut app) = app();
    click(&mut app, "new-event");
    type_text(&mut app, "ed:title", "Stand-up");
    app.event(Event::Segment { id: "ed:repeat".into(), index: 2 });
    click(&mut app, "ed:save");
    let v = calendar(&app.screen());
    let standups: Vec<_> = v.timed.iter().filter(|i| i.title == "Stand-up").collect();
    assert_eq!(standups.len(), 5, "every weekday");
    let wednesday = standups.iter().find(|i| i.column == 2).unwrap().id.clone();

    // Drag Wednesday's to 11:00: ask, then change this one only.
    app.event(Event::CalMove { id: "calendar".into(), item: wednesday.clone(), date: "2030-01-16".into(), minute: 660 });
    assert_eq!(app.screen().dialog.unwrap().id, "scope");
    click(&mut app, "scope:this");
    let v = calendar(&app.screen());
    let moved: Vec<_> = v.timed.iter().filter(|i| i.title == "Stand-up" && i.column == 2).collect();
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0].start_minute, 660);
    assert!(v.timed.iter().filter(|i| i.column != 2).all(|i| i.start_minute == 540), "others stay at 09:00");

    // Delete Friday's only.
    let friday = v.timed.iter().find(|i| i.column == 4).unwrap().id.clone();
    app.event(Event::Click(friday));
    click(&mut app, "delete");
    click(&mut app, "scope:this");
    assert_eq!(calendar(&app.screen()).timed.len(), 4);

    // Next week the series goes on; month view shows chips.
    click(&mut app, "next");
    assert_eq!(calendar(&app.screen()).timed.len(), 5);
    click(&mut app, "mode:month");
    let v = calendar(&app.screen());
    assert_eq!(v.cells.len(), 42);
    assert!(v.chips.len() >= 15);
    assert!(shows(&app.screen(), "January 2030"));
}

#[test]
fn import_export_visibility_and_quick_add() {
    let (dir, mut app) = app();
    let ics = dir.path().join("in.ics");
    std::fs::write(
        &ics,
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:a@test\r\nDTSTART;TZID=Europe/Vilnius:20300115T120000\r\n\
         DTEND;TZID=Europe/Vilnius:20300115T130000\r\nSUMMARY:Imported\r\nEND:VEVENT\r\n\
         BEGIN:VEVENT\r\nUID:b@test\r\nDTSTART;VALUE=DATE:20300117\r\nDTEND;VALUE=DATE:20300119\r\nSUMMARY:Trip\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    )
    .unwrap();
    let effects = app.event(Event::Picked { request: "import".into(), paths: vec![ics] });
    assert!(matches!(&effects[..], [Effect::Toast { error: false, .. }]), "{effects:?}");
    let v = calendar(&app.screen());
    assert!(v.timed.iter().any(|i| i.title == "Imported" && i.column == 1 && i.start_minute == 720));
    let trip = v.all_day.iter().find(|i| i.title == "Trip").unwrap();
    assert_eq!((trip.column, trip.span), (3, 2));

    // Export and import into a new calendar folder.
    let out = dir.path().join("all");
    app.event(Event::Picked { request: "export-all".into(), paths: vec![out] });
    let text = std::fs::read_to_string(dir.path().join("all.ics")).unwrap();
    assert!(text.contains("SUMMARY:Imported") && text.contains("BEGIN:VCALENDAR"));
    let other = tempfile::tempdir().unwrap();
    let mut b = CalApp::open(other.path(), TZ, Arc::new(FixedClock(NOW))).unwrap();
    b.event(Event::Picked { request: "import".into(), paths: vec![dir.path().join("all.ics")] });
    assert_eq!(b.store().events().len(), 2);

    // Hiding the calendar hides its events.
    let cal = app.store().events()[0].calendar_id.clone();
    app.event(Event::Toggle { id: format!("cal:{cal}"), value: false });
    assert!(calendar(&app.screen()).timed.iter().all(|i| i.title != "Imported"));
    assert_eq!(rows(&app.screen(), "calendars").iter().find(|r| r.id == format!("cal:{cal}")).unwrap().checked, Some(false));
    app.event(Event::Toggle { id: format!("cal:{cal}"), value: true });

    // Quick add.
    click(&mut app, "quick-add");
    type_text(&mut app, "quick:text", "Dentist tomorrow at 15:00");
    let effects = click(&mut app, "quick:add");
    assert!(matches!(&effects[..], [Effect::Toast { .. }]), "{effects:?}");
    let e = app.store().events().into_iter().find(|e| e.title == "Dentist").unwrap();
    assert_eq!(Day::from_wall(e.start).iso(), "2030-01-15");
    assert_eq!(dates::minute_of(e.start), 15 * 60);

    // Search jumps to the event.
    click(&mut app, "next");
    type_text(&mut app, "search", "trip");
    assert!(rows(&app.screen(), "found").iter().any(|r| r.title == "Trip"));
    app.event(Event::Submit("search".into()));
    assert_eq!(app.anchor().iso(), "2030-01-17");
}

/// Serves `body` with an ETag; answers 304 to a matching `If-None-Match`.
fn serve(body: &'static str, hits: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(hits) {
            let mut s = stream.unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_lowercase();
            let reply = if req.contains("if-none-match: \"v1\"") {
                "HTTP/1.1 304 Not Modified\r\nETag: \"v1\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/calendar\r\nETag: \"v1\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            };
            let _ = s.write_all(reply.as_bytes());
        }
    });
    format!("http://127.0.0.1:{port}/feed.ics")
}

#[test]
fn subscription_is_fetched_in_the_background_and_read_only() {
    let (_dir, mut app) = app();
    let url = serve(
        "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:h@feed\r\nDTSTART;VALUE=DATE:20300116\r\nDTEND;VALUE=DATE:20300117\r\nSUMMARY:Holiday\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        4,
    );
    click(&mut app, "subscribe");
    type_text(&mut app, "sub:url", &url);
    type_text(&mut app, "sub:name", "Holidays");
    click(&mut app, "sub:save");
    assert!(app.screen().busy.is_some(), "fetching");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !calendar(&app.screen()).all_day.iter().any(|i| i.title == "Holiday") {
        assert!(std::time::Instant::now() < deadline, "the feed never arrived");
        app.poll();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(app.screen().busy.is_none());
    let item = calendar(&app.screen()).all_day[0].id.clone();
    app.event(Event::Click(item.clone()));
    assert!(!button(&app.screen(), "delete").unwrap().enabled, "no Delete for subscribed events");
    assert!(!app.screen().dialog.unwrap().blocks.iter().any(|b| matches!(b, Block::Buttons { buttons } if buttons.iter().any(|x| x.id == "delete"))));
    let effects = app.event(Event::CalMove { id: "calendar".into(), item, date: "2030-01-17".into(), minute: 600 });
    assert!(matches!(&effects[..], [Effect::Toast { error: true, .. }]));
}

#[test]
fn alerts_notify_once() {
    english();
    let dir = tempfile::tempdir().unwrap();
    let mut app = CalApp::open(dir.path(), TZ, Arc::new(FixedClock(NOW))).unwrap();
    // 10:15 local with a 15-minute alert: due now.
    let mut ev = CalEvent::new("Call", Day::new(2030, 1, 14).unwrap().at(10, 15), Day::new(2030, 1, 14).unwrap().at(10, 45), TZ);
    ev.alarms = vec![15];
    ev.calendar_id = app.store().default_calendar_id();
    app.store.add_event(&ev).unwrap();
    let (_, effects) = app.poll();
    assert!(effects.iter().any(|e| matches!(e, Effect::Notify { title, .. } if title == "Call")), "{effects:?}");
    let (_, again) = app.poll();
    assert!(!again.iter().any(|e| matches!(e, Effect::Notify { .. })), "only once");
}
