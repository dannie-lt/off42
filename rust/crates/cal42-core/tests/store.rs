use cal42_core::time::{day_range, format_wall, parse_wall};
use cal42_core::{
    CalendarKind, CalendarStore, Day, Error, Event, FetchResponse, FixedClock, StoreOptions,
    WeekStart,
};
use std::sync::Arc;

const NOW: i64 = 1_900_000_000; // 2030-03-17, far from today's date on purpose
const TZ: &str = "Europe/Vilnius";

fn open(dir: &std::path::Path) -> CalendarStore {
    CalendarStore::open_with(
        dir,
        StoreOptions {
            local_time_zone: TZ.into(),
        },
        Arc::new(FixedClock(NOW)),
    )
    .unwrap()
}

fn w(s: &str) -> i64 {
    parse_wall(s).unwrap()
}

#[test]
fn persists_in_mac_compatible_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = open(dir.path());
    let ids: Vec<String> = s.calendars().into_iter().map(|c| c.id).collect();
    assert_eq!(ids, ["Work", "Meetings", "Personal", "Family"]);
    let mut ev = Event::new(
        "Planning",
        w("2030-03-18T10:00"),
        w("2030-03-18T11:00"),
        "W. Europe Standard Time",
    );
    ev.calendar_id = "Meetings".into();
    ev.alarms = vec![15, 60];
    ev.rrule = "FREQ=WEEKLY;BYDAY=MO".into();
    let ev = s.add_event(&ev).unwrap();
    assert_eq!(ev.time_zone, "Europe/Berlin");
    assert_eq!(ev.uid, ev.id);
    assert_eq!(ev.created_utc, NOW);
    assert!(dir.path().join("calendar.json").exists());
    assert!(dir.path().join("calendars.json").exists());
    assert!(dir.path().join("subscriptions.json").exists());
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty());

    // The Swift keys the Mac/iOS decoders require.
    let raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("calendar.json")).unwrap()).unwrap();
    let e = &raw[0];
    for k in [
        "id",
        "title",
        "startDate",
        "endDate",
        "location",
        "notes",
        "callURL",
        "calendarName",
        "repeatRule",
        "reminder",
        "attendees",
        "externalSource",
    ] {
        assert!(e.get(k).is_some(), "missing {k}");
    }
    assert_eq!(e["calendarName"], "Meetings");
    assert_eq!(e["reminder"], "За 15 минут");
    assert_eq!(e["rrule"], "FREQ=WEEKLY;BYDAY=MO");
    assert_eq!(e["timeZone"], "Europe/Berlin");
    // 10:00 Berlin (CET) = 09:00Z; Foundation reference date 2001-01-01.
    assert_eq!(
        e["startDate"].as_f64().unwrap() as i64,
        w("2030-03-18T09:00") - 978_307_200
    );

    let again = open(dir.path());
    assert_eq!(again.events(), s.events());
    assert_eq!(again.calendars(), s.calendars());
}

#[test]
fn reads_files_of_the_mac_app() {
    let dir = tempfile::tempdir().unwrap();
    let start = w("2030-01-07T08:00") - 978_307_200; // 10:00 in Vilnius (EET)
    std::fs::write(
        dir.path().join("calendar.json"),
        format!(r#"[{{"id":"m1","title":"Gym","startDate":{start},"endDate":{},"location":"","notes":"","callURL":"","calendarName":"Личное","repeatRule":"Каждую неделю","reminder":"За 1 час","attendees":[],"externalSource":"local"}},
                   {{"id":"m2","title":"Trip","startDate":{start},"endDate":{start},"calendarName":"Travel","allDay":true}}]"#, start + 3600),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("subscriptions.json"),
        r#"["webcal://example.org/holidays.ics"]"#,
    )
    .unwrap();
    let s = open(dir.path());
    let gym = s.event("m1").unwrap();
    assert_eq!(gym.calendar_id, "Personal");
    assert_eq!(format_wall(gym.start), "2030-01-07T10:00:00");
    assert_eq!(gym.rrule, "FREQ=WEEKLY");
    assert_eq!(gym.alarms, vec![60]);
    let trip = s.event("m2").unwrap();
    assert!(trip.all_day);
    assert_eq!(trip.end - trip.start, 86_400);
    let travel = s.calendar("Travel").unwrap();
    assert_eq!(travel.kind, CalendarKind::Local);
    let sub = s
        .calendars()
        .into_iter()
        .find(|c| c.kind == CalendarKind::Subscription)
        .unwrap();
    assert_eq!(
        sub.subscription.unwrap().url,
        "https://example.org/holidays.ics"
    );
    assert_eq!(sub.name, "example.org");
    let occ = s.occurrences_in_week(Day::new(2030, 1, 14).unwrap(), WeekStart::Monday, TZ);
    assert_eq!(occ.len(), 1);
    assert_eq!(occ[0].color, "#A16207");
}

#[test]
fn edits_moves_and_read_only_calendars() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = open(dir.path());
    let ev = s
        .add_event(&Event::new(
            "Call",
            w("2030-03-20T09:00"),
            w("2030-03-20T09:30"),
            TZ,
        ))
        .unwrap();
    assert_eq!(ev.calendar_id, "Work");
    let moved = s.move_event(&ev.id, w("2030-03-21T14:00")).unwrap();
    assert_eq!(
        (format_wall(moved.start), format_wall(moved.end)),
        ("2030-03-21T14:00:00".into(), "2030-03-21T14:30:00".into())
    );
    assert_eq!(moved.sequence, 1);
    let resized = s.resize_event(&ev.id, w("2030-03-21T16:00")).unwrap();
    assert_eq!(resized.end - resized.start, 7200);
    assert!(matches!(
        s.resize_event(&ev.id, w("2030-03-21T13:00")),
        Err(Error::Invalid(_))
    ));
    let fam = s.move_event_to_calendar(&ev.id, "Family").unwrap();
    assert_eq!(fam.calendar_id, "Family");
    let mut bad = fam.clone();
    bad.time_zone = "Mars/Olympus".into();
    assert!(matches!(s.update_event(&bad), Err(Error::Invalid(_))));

    let sub = s
        .add_subscription("webcal://example.org/f.ics", "", "", 60)
        .unwrap();
    let resp = FetchResponse {
        status: 200,
        body: "BEGIN:VCALENDAR\r\nX-WR-CALNAME:Feed\r\nBEGIN:VEVENT\r\nUID:f1\r\nDTSTART:20300321T100000Z\r\nSUMMARY:Feed item\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n".into(),
        ..Default::default()
    };
    s.apply_subscription_response(&sub.id, &resp).unwrap();
    let feed = s.events_in_calendar(&sub.id);
    assert_eq!(feed.len(), 1);
    assert!(matches!(
        s.delete_event(&feed[0].id),
        Err(Error::ReadOnly(_))
    ));
    assert!(matches!(
        s.move_event_to_calendar(&fam.id, &sub.id),
        Err(Error::ReadOnly(_))
    ));
    let mut into_sub = Event::new("x", 0, 0, "UTC");
    into_sub.calendar_id = sub.id.clone();
    assert!(matches!(s.add_event(&into_sub), Err(Error::ReadOnly(_))));
    assert_eq!(s.calendar(&sub.id).unwrap().name, "Feed");

    // Search over title, notes, participants.
    let mut e2 = Event::new("Lunch", w("2030-03-22T12:00"), w("2030-03-22T13:00"), TZ);
    e2.attendees
        .push(cal42_core::Attendee::parse("Ira Petrova <ira@example.com>"));
    s.add_event(&e2).unwrap();
    assert_eq!(s.search("PETROVA").len(), 1);
    assert_eq!(s.search("item").len(), 1);
    assert!(s.search("  ").is_empty());

    // Remove a calendar with its events.
    assert_eq!(s.remove_calendar("Family").unwrap(), 1);
    assert!(s.event(&ev.id).is_none());
}

#[test]
fn occurrence_edits_and_series_split() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = open(dir.path());
    let mut ev = Event::new("Standup", w("2030-04-01T09:00"), w("2030-04-01T09:15"), TZ);
    ev.rrule = "FREQ=DAILY;COUNT=10".into();
    let ev = s.add_event(&ev).unwrap();
    let week = |s: &CalendarStore| -> Vec<String> {
        s.occurrences_in_week(Day::new(2030, 4, 1).unwrap(), WeekStart::Monday, TZ)
            .iter()
            .map(|o| format_wall(o.start_local))
            .collect()
    };
    assert_eq!(week(&s).len(), 7);

    s.delete_occurrence(&ev.id, w("2030-04-02T09:00")).unwrap();
    let mut changed = ev.clone();
    changed.title = "Standup (late)".into();
    changed.start = w("2030-04-03T11:00");
    changed.end = w("2030-04-03T11:30");
    let ov = s
        .update_occurrence(&ev.id, w("2030-04-03T09:00"), &changed)
        .unwrap();
    assert_eq!(ov.recurrence_id, Some(w("2030-04-03T09:00")));
    let got = week(&s);
    assert_eq!(got.len(), 6);
    assert!(got.contains(&"2030-04-03T11:00:00".to_string()));
    assert!(!got.contains(&"2030-04-02T09:00:00".to_string()));
    // Editing the same instance again updates the changed copy.
    changed.title = "Standup (later)".into();
    let ov2 = s
        .update_occurrence(&ov.id, w("2030-04-03T09:00"), &changed)
        .unwrap();
    assert_eq!(ov2.id, ov.id);
    assert_eq!(s.events().len(), 2);

    // This and following from the 5th: the old part keeps 4 instances (1st, 2nd deleted, 3rd changed, 4th).
    let tail = s.split_series(&ev.id, w("2030-04-05T09:00")).unwrap();
    assert_eq!(tail.rrule, "FREQ=DAILY;COUNT=6");
    assert_eq!(s.event(&ev.id).unwrap().rrule, "FREQ=DAILY;COUNT=4");
    let all = s.occurrences_in_range(
        day_range(Day::new(2030, 4, 1).unwrap(), TZ).start_utc,
        day_range(Day::new(2030, 4, 30).unwrap(), TZ).end_utc,
        TZ,
        true,
    );
    assert_eq!(all.len(), 9);
    // Deleting the series drops its changed instance.
    s.delete_event(&ev.id).unwrap();
    assert_eq!(s.events().len(), 1);

    // Undo brings it back; redo deletes again.
    assert!(s.undo().unwrap());
    assert_eq!(s.events().len(), 3);
    assert!(s.redo().unwrap());
    assert_eq!(s.events().len(), 1);
    assert_eq!(open(dir.path()).events().len(), 1);
}

#[test]
fn split_without_count_sets_until() {
    let mut s = CalendarStore::in_memory(
        StoreOptions {
            local_time_zone: TZ.into(),
        },
        Arc::new(FixedClock(NOW)),
    )
    .unwrap();
    let mut ev = Event::new("Weekly", w("2030-04-01T09:00"), w("2030-04-01T10:00"), TZ);
    ev.rrule = "FREQ=WEEKLY".into();
    let ev = s.add_event(&ev).unwrap();
    s.split_series(&ev.id, w("2030-04-15T09:00")).unwrap();
    // 09:00 EEST = 06:00Z; UNTIL is one second before.
    assert_eq!(
        s.event(&ev.id).unwrap().rrule,
        "FREQ=WEEKLY;UNTIL=20300415T055959Z"
    );
    let r = cal42_core::time::days_range(Day::new(2030, 4, 1).unwrap(), 35, TZ);
    assert_eq!(
        s.occurrences_in_range(r.start_utc, r.end_utc, TZ, true)
            .len(),
        5
    );
}

#[test]
fn import_merges_by_uid_and_exports() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = open(dir.path());
    let ics = |seq: u32, title: &str| {
        format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:imp-1\r\nSEQUENCE:{seq}\r\nDTSTART;TZID=Europe/Vilnius:20300501T100000\r\n\
             DTEND;TZID=Europe/Vilnius:20300501T110000\r\nSUMMARY:{title}\r\nX-OFF42-CALENDAR:Personal\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:imp-2\r\nDTSTART;VALUE=DATE:20300502\r\nSUMMARY:Day off\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        )
    };
    let r = s.import_ics(&ics(1, "First"), None).unwrap();
    assert_eq!((r.added, r.updated, r.skipped), (2, 0, 0));
    assert_eq!(s.event("imp-1").unwrap().calendar_id, "Personal");
    assert_eq!(s.event("imp-2").unwrap().calendar_id, "Work");
    let r = s.import_ics(&ics(2, "Second"), None).unwrap();
    assert_eq!((r.added, r.updated, r.skipped), (0, 2, 0));
    assert_eq!(s.event("imp-1").unwrap().title, "Second");
    let r = s.import_ics(&ics(1, "Old"), None).unwrap();
    assert_eq!((r.added, r.updated, r.skipped), (0, 1, 1));
    assert_eq!(s.event("imp-1").unwrap().title, "Second");
    // Into a chosen calendar: a separate copy.
    let r = s.import_ics(&ics(1, "Copy"), Some("Family")).unwrap();
    assert_eq!(r.added, 2);
    assert_eq!(s.events_in_calendar("Family").len(), 2);
    assert!(s
        .events_in_calendar("Family")
        .iter()
        .all(|e| e.id != "imp-1"));
    let r = s.import_ics("not a calendar", None).unwrap();
    assert_eq!(r.added, 0);

    let personal = s.export_calendar_ics("Personal").unwrap();
    assert!(personal.contains("X-WR-CALNAME:Personal\r\n"));
    assert!(personal.contains("UID:imp-1\r\n"));
    assert!(!personal.contains("UID:imp-2"));
    assert!(personal.contains("DTSTAMP:20300317T"));
    let all = s.export_all_ics();
    assert_eq!(all.matches("BEGIN:VEVENT").count(), 4);
    let one = s.export_event_ics("imp-2").unwrap();
    assert_eq!(one.matches("BEGIN:VEVENT").count(), 1);
    assert!(one.contains("DTSTART;VALUE=DATE:20300502\r\n"));
    // Undo reverts a whole import.
    s.undo().unwrap();
    assert_eq!(s.events_in_calendar("Family").len(), 0);
}

#[test]
fn views_follow_visibility_and_week_start() {
    let mut s = CalendarStore::in_memory(
        StoreOptions {
            local_time_zone: TZ.into(),
        },
        Arc::new(FixedClock(NOW)),
    )
    .unwrap();
    let mut a = Event::new(
        "Sunday brunch",
        w("2030-03-24T11:00"),
        w("2030-03-24T12:00"),
        TZ,
    );
    a.calendar_id = "Family".into();
    s.add_event(&a).unwrap();
    s.add_event(&Event::new_all_day(
        "Holiday",
        Day::new(2030, 3, 25).unwrap(),
        Day::new(2030, 3, 25).unwrap(),
    ))
    .unwrap();
    let sunday = Day::new(2030, 3, 24).unwrap();
    assert_eq!(
        s.occurrences_in_week(sunday, WeekStart::Monday, TZ).len(),
        1
    );
    assert_eq!(
        s.occurrences_in_week(sunday, WeekStart::Sunday, TZ).len(),
        2
    );
    assert_eq!(s.occurrences_on_day(sunday, TZ).len(), 1);
    assert_eq!(
        s.occurrences_in_month(2030, 3, WeekStart::Monday, TZ).len(),
        2
    );
    s.set_calendar_visible("Family", false).unwrap();
    assert_eq!(s.occurrences_on_day(sunday, TZ).len(), 0);
    let r = day_range(sunday, TZ);
    assert_eq!(
        s.occurrences_in_range(r.start_utc, r.end_utc, TZ, false)
            .len(),
        1
    );
    s.set_calendar_visible("Family", true).unwrap();
    // Conflicts with a proposed time.
    let c = s.conflicts(
        cal42_core::time::local_to_utc(w("2030-03-24T11:30"), TZ, TZ),
        cal42_core::time::local_to_utc(w("2030-03-24T12:30"), TZ, TZ),
        TZ,
        "",
    );
    assert_eq!(c.len(), 1);
    let cal = s.add_calendar("Clients", "#00aa00").unwrap();
    assert_eq!(cal.color, "#00AA00");
    assert_eq!(s.add_calendar("Other", "red").unwrap().color.len(), 7);
    assert!(s.add_calendar("  ", "").is_err());

    // Snapshot round trip (wasm persistence).
    let json = s.snapshot_json();
    let t = CalendarStore::from_snapshot(
        &json,
        StoreOptions {
            local_time_zone: TZ.into(),
        },
        Arc::new(FixedClock(NOW)),
    )
    .unwrap();
    assert_eq!(t.snapshot(), s.snapshot());
}
