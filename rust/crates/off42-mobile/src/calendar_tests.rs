//! The calendar engine on a temporary folder: calendars, events, repeating events and their instances, views,
//! `.ics` round trips, subscriptions fed by the app, quick add, undo/redo and error mapping.
use super::*;
use crate::CommError;

const TZ: &str = "Europe/Vilnius";

fn wall(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
    core::Day::new(y, m, d).unwrap().at(h, min)
}

fn engine() -> (tempfile::TempDir, Arc<CalendarEngine>) {
    let dir = tempfile::tempdir().unwrap();
    let engine = CalendarEngine::open(dir.path().to_string_lossy().into_owned(), TZ.into()).unwrap();
    (dir, engine)
}

fn event(title: &str, start: i64, end: i64) -> CalendarEvent {
    CalendarEvent { title: title.into(), start, end, time_zone: TZ.into(), ..Default::default() }
}

#[test]
fn calendars_events_views_and_persistence() {
    let (dir, engine) = engine();
    assert_eq!(engine.local_time_zone(), TZ);
    let built_in: Vec<String> = engine.calendars().into_iter().map(|c| c.name).collect();
    assert!(built_in.contains(&"Work".to_string()), "{built_in:?}");
    let team = engine.add_calendar("Team".into(), "".into()).unwrap();
    assert!(team.color.starts_with('#'));
    assert!(matches!(engine.add_calendar(" ".into(), "".into()), Err(CommError::InvalidInput { .. })));

    let mut standup = event("Stand-up", wall(2026, 3, 2, 9, 0), wall(2026, 3, 2, 9, 15));
    standup.calendar_id = team.id.clone();
    standup.rrule = "FREQ=WEEKLY;BYDAY=MO,WE;COUNT=6".into();
    standup.alarms = vec![10];
    let standup = engine.add_event(standup).unwrap();
    assert!(!standup.id.is_empty() && !standup.uid.is_empty());
    let lunch = engine.add_event(event("Lunch with Ann", wall(2026, 3, 4, 13, 0), wall(2026, 3, 4, 14, 0))).unwrap();
    assert_eq!(lunch.calendar_id, engine.default_calendar_id());

    let week = engine.occurrences_in_week(2026, 3, 4, CalWeekStart::Monday, "".into()).unwrap();
    assert_eq!(week.iter().filter(|o| o.event_id == standup.id).count(), 2);
    assert!(week.iter().all(|o| o.calendar_id != team.id || o.color == team.color));
    let day = engine.occurrences_on_day(2026, 3, 4, TZ.into()).unwrap();
    assert_eq!(day.len(), 2);
    let month = engine.occurrences_in_month(2026, 3, CalWeekStart::Monday, "".into()).unwrap();
    assert_eq!(month.iter().filter(|o| o.event_id == standup.id).count(), 6);
    assert!(matches!(engine.occurrences_on_day(2026, 2, 30, "".into()), Err(CommError::InvalidInput { .. })));

    let conflicts = engine.conflicts(day[0].start_utc, day[0].end_utc, "".into(), "".into());
    assert!(!conflicts.is_empty());
    let layout = cal_day_layout(day.clone(), 2026, 3, 4, 15).unwrap();
    assert_eq!(layout.len(), 2);
    assert_eq!(cal_month_grid(2026, 3, CalWeekStart::Monday, true).unwrap().len(), 6);
    assert_eq!(cal_week_days(2026, 3, 4, CalWeekStart::Sunday).unwrap()[0], CalDay { year: 2026, month: 3, day: 1 });

    // "This event only", "this and following".
    let third = month.iter().filter(|o| o.event_id == standup.id).nth(2).unwrap().clone();
    engine.delete_occurrence(standup.id.clone(), third.recurrence_id).unwrap();
    let fourth = month.iter().filter(|o| o.event_id == standup.id).nth(3).unwrap().clone();
    let moved = engine
        .update_occurrence(standup.id.clone(), fourth.recurrence_id, CalendarEvent { title: "Stand-up (late)".into(), ..standup.clone() })
        .unwrap();
    assert_eq!(moved.recurrence_id, Some(fourth.recurrence_id));
    let range = (month.first().unwrap().start_utc - 86_400, month.last().unwrap().end_utc + 86_400 * 30);
    let after = engine.occurrences_in_range(range.0, range.1, "".into(), true);
    // Six instances, one deleted; the changed one is an override (its own event id).
    assert_eq!(after.iter().filter(|o| o.event_id == standup.id || o.is_override).count(), 5);
    assert!(after.iter().any(|o| o.title == "Stand-up (late)" && o.is_override));
    let fifth = month.iter().filter(|o| o.event_id == standup.id).nth(4).unwrap().clone();
    let tail = engine.split_series(standup.id.clone(), fifth.recurrence_id).unwrap();
    assert_ne!(tail.id, standup.id);

    let moved = engine.move_event(lunch.id.clone(), wall(2026, 3, 4, 12, 0)).unwrap();
    assert_eq!(moved.end - moved.start, 3600);
    engine.resize_event(lunch.id.clone(), wall(2026, 3, 4, 14, 30)).unwrap();
    engine.move_event_to_calendar(lunch.id.clone(), team.id.clone()).unwrap();
    // The series, its changed instance, the split-off tail and the lunch.
    assert_eq!(engine.events_in_calendar(team.id.clone()).len(), 4);
    assert_eq!(engine.search("ann".into()).len(), 1);
    assert!(matches!(engine.move_event("missing".into(), 0), Err(CommError::NotFound { .. })));

    // Persisted: a new engine reads the same events.
    let count = engine.events().len();
    drop(engine);
    let engine = CalendarEngine::open(dir.path().to_string_lossy().into_owned(), TZ.into()).unwrap();
    assert_eq!(engine.events().len(), count);
    assert_eq!(engine.event(lunch.id.clone()).unwrap().end, wall(2026, 3, 4, 14, 30));

    engine.set_calendar_visible(team.id.clone(), false).unwrap();
    assert!(engine.occurrences_on_day(2026, 3, 4, "".into()).unwrap().is_empty());
    let mut renamed = engine.calendar(team.id.clone()).unwrap();
    renamed.name = "Team A".into();
    renamed.visible = true;
    assert_eq!(engine.update_calendar(renamed).unwrap().name, "Team A");
    assert_eq!(engine.remove_calendar(team.id.clone()).unwrap(), 4);
    assert!(engine.calendar(team.id).is_none());
}

#[test]
fn ics_undo_quick_add_and_subscriptions() {
    let (_dir, engine) = engine();
    let review = engine.add_event(event("Review", wall(2026, 5, 11, 15, 0), wall(2026, 5, 11, 16, 0))).unwrap();
    let ics = engine.export_event_ics(review.id.clone()).unwrap();
    assert!(ics.contains("SUMMARY:Review") && ics.contains("TZID=Europe/Vilnius"));
    assert!(engine.export_all_ics().contains("BEGIN:VCALENDAR"));
    let file = cal_parse_ics(ics.clone());
    assert_eq!(file.events.len(), 1);
    assert_eq!(file.events[0].start, review.start);
    assert!(cal_export_ics(file.events.clone(), "Mine".into(), 0).contains("X-WR-CALNAME:Mine"));

    let holidays = engine.add_calendar("Holidays".into(), "#ff0000".into()).unwrap();
    let text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:h1\r\nDTSTART;VALUE=DATE:20260706\r\n\
                DTEND;VALUE=DATE:20260707\r\nSUMMARY:Statehood Day\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let report = engine.import_ics(text.into(), Some(holidays.id.clone())).unwrap();
    assert_eq!(report.added, 1);
    assert!(engine.export_calendar_ics(holidays.id.clone()).unwrap().contains("Statehood Day"));
    let banners = cal_all_day_banners(engine.occurrences_on_day(2026, 7, 6, "".into()).unwrap(), 2026, 7, 6, 7, false).unwrap();
    assert_eq!(banners.len(), 1);

    // Undo the import, then redo it.
    assert!(engine.can_undo());
    assert!(engine.undo().unwrap());
    assert!(engine.events_in_calendar(holidays.id.clone()).is_empty());
    assert!(engine.can_redo());
    assert!(engine.redo().unwrap());
    assert_eq!(engine.events_in_calendar(holidays.id.clone()).len(), 1);

    let added = engine.quick_add("Dentist tomorrow 10:00".into(), None, "New event".into()).unwrap().unwrap();
    assert_eq!(added.title, "Dentist");
    assert_eq!(added.time_zone, TZ);
    assert!(engine.quick_add("  ".into(), None, "New event".into()).unwrap().is_none());
    let q = cal_parse_quick_add("Lunch 13:30".into(), wall(2026, 1, 5, 9, 0)).unwrap();
    assert_eq!((q.title.as_str(), q.start), ("Lunch", wall(2026, 1, 5, 13, 30)));

    // A subscription fed by the app's own HTTP stack; its events are read-only.
    let sub = engine.add_subscription("webcal://example.com/feed.ics".into(), "Feed".into(), "".into(), 60).unwrap();
    assert_eq!(sub.kind, CalCalendarKind::Subscription);
    assert_eq!(sub.subscription.as_ref().unwrap().url, "https://example.com/feed.ics");
    assert_eq!(engine.subscriptions_due(), vec![sub.id.clone()]);
    let request = engine.subscription_request(sub.id.clone()).unwrap();
    assert_eq!(request.url, "https://example.com/feed.ics");
    let feed = text.replace("h1", "f1").replace("Statehood Day", "Feed event");
    let refreshed = engine
        .apply_subscription_response(sub.id.clone(), CalFetchResponse { status: 200, body: feed, etag: "\"1\"".into(), last_modified: "".into() })
        .unwrap();
    assert_eq!(refreshed.events, 1);
    assert!(engine.subscriptions_due().is_empty());
    let feed_event = engine.events_in_calendar(sub.id.clone()).pop().unwrap();
    assert!(matches!(engine.delete_event(feed_event.id), Err(CommError::ReadOnly { .. })));
    assert!(matches!(engine.add_subscription("ftp://x".into(), "".into(), "".into(), 0), Err(CommError::InvalidInput { .. })));
    assert!(cal_normalize_subscription_url("webcals://a.org/x".into()).unwrap().starts_with("https://"));

    assert!(cal_is_valid_time_zone(TZ.into()) && !cal_is_valid_time_zone("Mars/Base".into()));
    assert!(cal_time_zones().iter().any(|z| z == TZ));
    let utc = cal_local_to_utc(wall(2026, 7, 1, 12, 0), TZ.into(), "".into());
    assert_eq!(cal_utc_to_local(utc, TZ.into()), wall(2026, 7, 1, 12, 0));
    assert_eq!(utc, wall(2026, 7, 1, 9, 0), "Vilnius is UTC+3 in summer");
    let occurrences = cal_event_occurrences(
        CalendarEvent { rrule: "FREQ=DAILY;COUNT=3".into(), ..event("x", wall(2026, 1, 1, 8, 0), wall(2026, 1, 1, 9, 0)) },
        vec![],
        wall(2025, 12, 1, 0, 0),
        wall(2026, 2, 1, 0, 0),
        TZ.into(),
    );
    assert_eq!(occurrences.len(), 3);
}

#[test]
fn opening_rejects_unknown_zones_and_damaged_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_string_lossy().into_owned();
    assert!(matches!(CalendarEngine::open(path.clone(), "Mars/Base".into()), Err(CommError::InvalidInput { .. })));
    std::fs::write(dir.path().join("calendars.json"), "{not json").unwrap();
    assert!(matches!(CalendarEngine::open(path, TZ.into()), Err(CommError::Format { .. })));
}
