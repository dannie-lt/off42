//! Calendar (CAL42 on the web) over cal42-core: iCalendar import/export, recurrence and a calendar session over an
//! in-memory `CalendarStore` (handle like edit sessions). The browser keeps `cal_snapshot` JSON in IndexedDB and
//! opens it again with `cal_open`; it fetches subscribed feeds itself (`cal_subscription_request` →
//! `fetch` → `cal_apply_subscription_response`).
//!
//! Times follow cal42-core: wall clock seconds (`Event.start/end`, `Occurrence.start_local`) and UTC Unix seconds
//! (`*_utc`). The session's clock is set from JavaScript (`cal_open`, `cal_set_now`), used for DTSTAMP and
//! subscription due times. JSON is cal42-core's serde form (snake_case fields: `Calendar`, `Event`, `Occurrence`,
//! `ImportReport`, `RefreshReport`, `FetchRequest`, `FetchResponse`, `QuickAdd`, `Day`).

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use cal42_core::{
    all_day_banners, day_layout, export_ics, month_grid, normalize_subscription_url, parse_ics, parse_quick_add,
    rrule::occurrences_with_overrides, time, CalendarStore, Clock, Day, Event, FetchResponse, Occurrence,
    StoreOptions, WeekStart,
};

use crate::comm::{self, arg, non_empty, opt, out, Registry};
use crate::Result;

fn cal_err(e: cal42_core::Error) -> String {
    e.to_string()
}

/// A clock JavaScript sets (wasm has none).
struct HostClock(AtomicI64);

impl Clock for HostClock {
    fn now_utc(&self) -> i64 {
        self.0.load(Ordering::Relaxed)
    }
}

struct CalSession {
    store: CalendarStore,
    clock: Arc<HostClock>,
}

fn sessions() -> &'static Mutex<Registry<CalSession>> {
    static S: OnceLock<Mutex<Registry<CalSession>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Registry::new()))
}

fn with<T>(id: u32, f: impl FnOnce(&mut CalendarStore) -> std::result::Result<T, cal42_core::Error>) -> Result<T> {
    comm::with(sessions(), id, |s| f(&mut s.store).map_err(cal_err))
}

fn day(year: i32, month: u32, d: u32) -> Result<Day> {
    Day::new(year, month, d).ok_or_else(|| format!("No such date: {year}-{month}-{d}"))
}

fn week_start(name: &str) -> Result<WeekStart> {
    match name {
        "" | "monday" => Ok(WeekStart::Monday),
        "sunday" => Ok(WeekStart::Sunday),
        "saturday" => Ok(WeekStart::Saturday),
        other => Err(format!("Unknown week start: {other} (monday, sunday, saturday)")),
    }
}

// MARK: - Session

/// Opens a calendar session from `cal_snapshot` JSON (empty: the built-in calendars Work, Meetings, Personal,
/// Family). `local_tz` is the browser's IANA zone (`Intl.DateTimeFormat().resolvedOptions().timeZone`).
pub fn cal_open(snapshot: &str, local_tz: &str, now_utc: i64) -> Result<u32> {
    let clock = Arc::new(HostClock(AtomicI64::new(now_utc)));
    let options = StoreOptions { local_time_zone: local_tz.to_string() };
    let store = if snapshot.trim().is_empty() {
        CalendarStore::in_memory(options, clock.clone())
    } else {
        CalendarStore::from_snapshot(snapshot, options, clock.clone())
    }
    .map_err(cal_err)?;
    comm::keep(sessions(), CalSession { store, clock })
}

/// Ends a session; false when it was not open.
pub fn cal_close(id: u32) -> bool {
    comm::close(sessions(), id)
}

/// Sets the session's clock (UTC Unix seconds).
pub fn cal_set_now(id: u32, now_utc: i64) -> Result<()> {
    comm::with(sessions(), id, |s| {
        s.clock.0.store(now_utc, Ordering::Relaxed);
        Ok(())
    })
}

/// Everything in the session (`{calendars, events}` JSON) for the host to persist.
pub fn cal_snapshot(id: u32) -> Result<String> {
    with(id, |s| Ok(s.snapshot_json()))
}

pub fn cal_set_time_zone(id: u32, tz: &str) -> Result<()> {
    with(id, |s| s.set_local_time_zone(tz))
}

/// `{canUndo, canRedo}`.
pub fn cal_undo_state(id: u32) -> Result<String> {
    with(id, |s| Ok(serde_json::json!({"canUndo": s.can_undo(), "canRedo": s.can_redo()}).to_string()))
}

/// Undo (100 steps: calendar and event edits, imports); false when there was nothing to undo.
pub fn cal_undo(id: u32) -> Result<bool> {
    with(id, |s| s.undo())
}

pub fn cal_redo(id: u32) -> Result<bool> {
    with(id, |s| s.redo())
}

// MARK: - Calendars

pub fn cal_calendars(id: u32) -> Result<String> {
    with(id, |s| Ok(s.calendars())).and_then(|c| out(&c))
}

pub fn cal_default_calendar_id(id: u32) -> Result<String> {
    with(id, |s| Ok(s.default_calendar_id()))
}

/// Adds a local calendar (`color` "" = from the name); returns the `Calendar` JSON.
pub fn cal_add_calendar(id: u32, name: &str, color: &str) -> Result<String> {
    with(id, |s| s.add_calendar(name, color)).and_then(|c| out(&c))
}

pub fn cal_update_calendar(id: u32, calendar: &str) -> Result<String> {
    let c = arg(calendar, "calendar")?;
    with(id, |s| s.update_calendar(&c)).and_then(|c| out(&c))
}

pub fn cal_set_calendar_visible(id: u32, calendar_id: &str, visible: bool) -> Result<()> {
    with(id, |s| s.set_calendar_visible(calendar_id, visible))
}

/// Removes a calendar and its events; returns the number of removed events.
pub fn cal_remove_calendar(id: u32, calendar_id: &str) -> Result<u32> {
    with(id, |s| s.remove_calendar(calendar_id))
}

// MARK: - Events

/// Events (`Event[]`), of one calendar or all (`calendar_id` "").
pub fn cal_events(id: u32, calendar_id: &str) -> Result<String> {
    with(id, |s| Ok(if calendar_id.is_empty() { s.events() } else { s.events_in_calendar(calendar_id) }))
        .and_then(|e| out(&e))
}

/// One `Event`, or `null`.
pub fn cal_event(id: u32, event_id: &str) -> Result<String> {
    with(id, |s| Ok(s.event(event_id))).and_then(opt)
}

pub fn cal_add_event(id: u32, event: &str) -> Result<String> {
    let e: Event = arg(event, "event")?;
    with(id, |s| s.add_event(&e)).and_then(|e| out(&e))
}

pub fn cal_update_event(id: u32, event: &str) -> Result<String> {
    let e: Event = arg(event, "event")?;
    with(id, |s| s.update_event(&e)).and_then(|e| out(&e))
}

pub fn cal_delete_event(id: u32, event_id: &str) -> Result<()> {
    with(id, |s| s.delete_event(event_id))
}

pub fn cal_move_event(id: u32, event_id: &str, new_start: i64) -> Result<String> {
    with(id, |s| s.move_event(event_id, new_start)).and_then(|e| out(&e))
}

pub fn cal_resize_event(id: u32, event_id: &str, new_end: i64) -> Result<String> {
    with(id, |s| s.resize_event(event_id, new_end)).and_then(|e| out(&e))
}

pub fn cal_move_event_to_calendar(id: u32, event_id: &str, calendar_id: &str) -> Result<String> {
    with(id, |s| s.move_event_to_calendar(event_id, calendar_id)).and_then(|e| out(&e))
}

pub fn cal_search(id: u32, query: &str) -> Result<String> {
    with(id, |s| Ok(s.search(query))).and_then(|e| out(&e))
}

/// "This event only": removes one instance of a repeating event (EXDATE).
pub fn cal_delete_occurrence(id: u32, event_id: &str, recurrence_id: i64) -> Result<()> {
    with(id, |s| s.delete_occurrence(event_id, recurrence_id))
}

/// "This event only": a changed instance (RECURRENCE-ID).
pub fn cal_update_occurrence(id: u32, event_id: &str, recurrence_id: i64, event: &str) -> Result<String> {
    let e: Event = arg(event, "event")?;
    with(id, |s| s.update_occurrence(event_id, recurrence_id, &e)).and_then(|e| out(&e))
}

/// "This and following": ends the series before the instance; returns the new series.
pub fn cal_split_series(id: u32, event_id: &str, recurrence_id: i64) -> Result<String> {
    with(id, |s| s.split_series(event_id, recurrence_id)).and_then(|e| out(&e))
}

// MARK: - Occurrences

pub fn cal_occurrences_in_range(id: u32, start_utc: i64, end_utc: i64, display_tz: &str, only_visible: bool) -> Result<String> {
    with(id, |s| Ok(s.occurrences_in_range(start_utc, end_utc, display_tz, only_visible))).and_then(|o| out(&o))
}

pub fn cal_occurrences_on_day(id: u32, year: i32, month: u32, d: u32, display_tz: &str) -> Result<String> {
    let dd = day(year, month, d)?;
    with(id, |s| Ok(s.occurrences_on_day(dd, display_tz))).and_then(|o| out(&o))
}

pub fn cal_occurrences_in_week(id: u32, year: i32, month: u32, d: u32, start: &str, display_tz: &str) -> Result<String> {
    let (dd, ws) = (day(year, month, d)?, week_start(start)?);
    with(id, |s| Ok(s.occurrences_in_week(dd, ws, display_tz))).and_then(|o| out(&o))
}

/// The whole month grid (including the leading/trailing days of neighbouring months).
pub fn cal_occurrences_in_month(id: u32, year: i32, month: u32, start: &str, display_tz: &str) -> Result<String> {
    let ws = week_start(start)?;
    with(id, |s| Ok(s.occurrences_in_month(year, month, ws, display_tz))).and_then(|o| out(&o))
}

/// Occurrences overlapping a span, without those of `excluding_event_id`.
pub fn cal_conflicts(id: u32, start_utc: i64, end_utc: i64, display_tz: &str, excluding_event_id: &str) -> Result<String> {
    with(id, |s| Ok(s.conflicts(start_utc, end_utc, display_tz, excluding_event_id))).and_then(|o| out(&o))
}

// MARK: - Interchange and subscriptions

/// Imports an .ics file into a calendar (`calendar_id` "": by the file's calendar names / the default calendar).
pub fn cal_import_ics(id: u32, text: &str, calendar_id: &str) -> Result<String> {
    with(id, |s| s.import_ics(text, non_empty(calendar_id))).and_then(|r| out(&r))
}

pub fn cal_export_calendar_ics(id: u32, calendar_id: &str) -> Result<String> {
    with(id, |s| s.export_calendar_ics(calendar_id))
}

pub fn cal_export_all_ics(id: u32) -> Result<String> {
    with(id, |s| Ok(s.export_all_ics()))
}

pub fn cal_export_event_ics(id: u32, event_id: &str) -> Result<String> {
    with(id, |s| s.export_event_ics(event_id))
}

/// Subscribes to a webcal/https feed (read-only calendar); returns the `Calendar` JSON.
pub fn cal_add_subscription(id: u32, url: &str, name: &str, color: &str, refresh_minutes: i64) -> Result<String> {
    with(id, |s| s.add_subscription(url, name, color, refresh_minutes)).and_then(|c| out(&c))
}

/// The GET the browser performs (`FetchRequest` JSON: `url`, `if_none_match`, `if_modified_since`).
pub fn cal_subscription_request(id: u32, calendar_id: &str) -> Result<String> {
    with(id, |s| s.subscription_request(calendar_id)).and_then(|r| out(&r))
}

/// Applies the fetched feed (`FetchResponse` JSON: `status`, `body`, `etag`, `last_modified`).
pub fn cal_apply_subscription_response(id: u32, calendar_id: &str, response: &str) -> Result<String> {
    let resp: FetchResponse = arg(response, "fetch response")?;
    with(id, |s| s.apply_subscription_response(calendar_id, &resp)).and_then(|r| out(&r))
}

/// Ids of subscription calendars due for a refresh (by the session clock).
pub fn cal_subscriptions_due(id: u32) -> Result<String> {
    with(id, |s| Ok(s.subscriptions_due())).and_then(|r| out(&r))
}

// MARK: - Pure helpers

/// An .ics file as `IcsCalendar` JSON (`name`, `time_zone`, `events`, `warnings`).
pub fn cal_ics_parse(text: &str) -> Result<String> {
    out(&parse_ics(text))
}

/// `Event[]` JSON as an .ics file (DTSTAMP from `now_utc`).
pub fn cal_ics_export(events: &str, calendar_name: &str, now_utc: i64) -> Result<String> {
    let list: Vec<Event> = arg(events, "events")?;
    Ok(export_ics(&list, calendar_name, now_utc))
}

/// Occurrences of one event (with its changed instances, `Event[]` JSON or "") in a UTC span.
pub fn cal_event_occurrences(event: &str, overrides: &str, start_utc: i64, end_utc: i64, display_tz: &str) -> Result<String> {
    let e: Event = arg(event, "event")?;
    let ovs: Vec<Event> = if overrides.trim().is_empty() { Vec::new() } else { arg(overrides, "overrides")? };
    out(&occurrences_with_overrides(&e, &ovs, start_utc, end_utc, display_tz))
}

/// "Lunch with Ann tomorrow 13:00" → `QuickAdd` JSON (`title`, wall-clock `start`/`end`), or `null`.
/// `now_wall` is the current wall-clock time in the user's zone.
pub fn cal_quick_add(text: &str, now_wall: i64) -> Result<String> {
    opt(parse_quick_add(text, now_wall))
}

/// Weeks of `Day` (`{year, month, day}`) for a month view.
pub fn cal_month_grid(year: i32, month: u32, start: &str, six_rows: bool) -> Result<String> {
    out(&month_grid(year, month, week_start(start)?, six_rows))
}

/// The seven days of the week containing a date.
pub fn cal_week_days(year: i32, month: u32, d: u32, start: &str) -> Result<String> {
    out(&cal42_core::week_days(day(year, month, d)?, week_start(start)?))
}

/// Lanes of the timed occurrences (`Occurrence[]` JSON) on a day (`LayoutItem[]`).
pub fn cal_day_layout(occurrences: &str, year: i32, month: u32, d: u32, min_minutes: i64) -> Result<String> {
    let list: Vec<Occurrence> = arg(occurrences, "occurrences")?;
    out(&day_layout(&list, day(year, month, d)?, min_minutes))
}

/// All-day bars (`AllDayBanner[]`) over `days` columns from a first day.
pub fn cal_all_day_banners(occurrences: &str, year: i32, month: u32, d: u32, days: u32, include_multi_day_timed: bool) -> Result<String> {
    let list: Vec<Occurrence> = arg(occurrences, "occurrences")?;
    out(&all_day_banners(&list, day(year, month, d)?, days, include_multi_day_timed))
}

/// `webcal://…` → `https://…`; errors for anything but http(s) with a host.
pub fn cal_normalize_subscription_url(url: &str) -> Result<String> {
    normalize_subscription_url(url).map_err(cal_err)
}

/// IANA zone names (JSON array).
pub fn cal_time_zones() -> Result<String> {
    out(&time::all_time_zones())
}

pub fn cal_is_valid_time_zone(name: &str) -> bool {
    time::is_valid_time_zone(name)
}

/// Wall clock of a UTC instant in a zone.
pub fn cal_utc_to_local(utc: i64, tz: &str) -> i64 {
    time::utc_to_local(utc, tz)
}

/// UTC instant of a wall clock in a zone (`""` = floating, placed in `display_tz`).
pub fn cal_local_to_utc(wall: i64, tz: &str, display_tz: &str) -> i64 {
    time::local_to_utc(wall, tz, display_tz)
}

/// A new UID (UUID form).
pub fn cal_new_uid() -> String {
    cal42_core::new_uid()
}

#[cfg(target_arch = "wasm32")]
mod js {
    use wasm_bindgen::prelude::*;

    type JsResult<T> = std::result::Result<T, JsError>;

    fn js<T>(r: crate::Result<T>) -> JsResult<T> {
        r.map_err(|e| JsError::new(&e))
    }

    // Times cross the boundary as f64 (JavaScript numbers); Unix seconds fit exactly.
    #[wasm_bindgen(js_name = calOpen)]
    pub fn cal_open(snapshot: &str, local_tz: &str, now_utc: f64) -> JsResult<u32> {
        js(super::cal_open(snapshot, local_tz, now_utc as i64))
    }
    #[wasm_bindgen(js_name = calClose)]
    pub fn cal_close(id: u32) -> bool {
        super::cal_close(id)
    }
    #[wasm_bindgen(js_name = calSetNow)]
    pub fn cal_set_now(id: u32, now_utc: f64) -> JsResult<()> {
        js(super::cal_set_now(id, now_utc as i64))
    }
    #[wasm_bindgen(js_name = calSnapshot)]
    pub fn cal_snapshot(id: u32) -> JsResult<String> {
        js(super::cal_snapshot(id))
    }
    #[wasm_bindgen(js_name = calSetTimeZone)]
    pub fn cal_set_time_zone(id: u32, tz: &str) -> JsResult<()> {
        js(super::cal_set_time_zone(id, tz))
    }
    #[wasm_bindgen(js_name = calUndoState)]
    pub fn cal_undo_state(id: u32) -> JsResult<String> {
        js(super::cal_undo_state(id))
    }
    #[wasm_bindgen(js_name = calUndo)]
    pub fn cal_undo(id: u32) -> JsResult<bool> {
        js(super::cal_undo(id))
    }
    #[wasm_bindgen(js_name = calRedo)]
    pub fn cal_redo(id: u32) -> JsResult<bool> {
        js(super::cal_redo(id))
    }
    #[wasm_bindgen(js_name = calCalendars)]
    pub fn cal_calendars(id: u32) -> JsResult<String> {
        js(super::cal_calendars(id))
    }
    #[wasm_bindgen(js_name = calDefaultCalendarId)]
    pub fn cal_default_calendar_id(id: u32) -> JsResult<String> {
        js(super::cal_default_calendar_id(id))
    }
    #[wasm_bindgen(js_name = calAddCalendar)]
    pub fn cal_add_calendar(id: u32, name: &str, color: &str) -> JsResult<String> {
        js(super::cal_add_calendar(id, name, color))
    }
    #[wasm_bindgen(js_name = calUpdateCalendar)]
    pub fn cal_update_calendar(id: u32, calendar: &str) -> JsResult<String> {
        js(super::cal_update_calendar(id, calendar))
    }
    #[wasm_bindgen(js_name = calSetCalendarVisible)]
    pub fn cal_set_calendar_visible(id: u32, calendar_id: &str, visible: bool) -> JsResult<()> {
        js(super::cal_set_calendar_visible(id, calendar_id, visible))
    }
    #[wasm_bindgen(js_name = calRemoveCalendar)]
    pub fn cal_remove_calendar(id: u32, calendar_id: &str) -> JsResult<u32> {
        js(super::cal_remove_calendar(id, calendar_id))
    }
    #[wasm_bindgen(js_name = calEvents)]
    pub fn cal_events(id: u32, calendar_id: &str) -> JsResult<String> {
        js(super::cal_events(id, calendar_id))
    }
    #[wasm_bindgen(js_name = calEvent)]
    pub fn cal_event(id: u32, event_id: &str) -> JsResult<String> {
        js(super::cal_event(id, event_id))
    }
    #[wasm_bindgen(js_name = calAddEvent)]
    pub fn cal_add_event(id: u32, event: &str) -> JsResult<String> {
        js(super::cal_add_event(id, event))
    }
    #[wasm_bindgen(js_name = calUpdateEvent)]
    pub fn cal_update_event(id: u32, event: &str) -> JsResult<String> {
        js(super::cal_update_event(id, event))
    }
    #[wasm_bindgen(js_name = calDeleteEvent)]
    pub fn cal_delete_event(id: u32, event_id: &str) -> JsResult<()> {
        js(super::cal_delete_event(id, event_id))
    }
    #[wasm_bindgen(js_name = calMoveEvent)]
    pub fn cal_move_event(id: u32, event_id: &str, new_start: f64) -> JsResult<String> {
        js(super::cal_move_event(id, event_id, new_start as i64))
    }
    #[wasm_bindgen(js_name = calResizeEvent)]
    pub fn cal_resize_event(id: u32, event_id: &str, new_end: f64) -> JsResult<String> {
        js(super::cal_resize_event(id, event_id, new_end as i64))
    }
    #[wasm_bindgen(js_name = calMoveEventToCalendar)]
    pub fn cal_move_event_to_calendar(id: u32, event_id: &str, calendar_id: &str) -> JsResult<String> {
        js(super::cal_move_event_to_calendar(id, event_id, calendar_id))
    }
    #[wasm_bindgen(js_name = calSearch)]
    pub fn cal_search(id: u32, query: &str) -> JsResult<String> {
        js(super::cal_search(id, query))
    }
    #[wasm_bindgen(js_name = calDeleteOccurrence)]
    pub fn cal_delete_occurrence(id: u32, event_id: &str, recurrence_id: f64) -> JsResult<()> {
        js(super::cal_delete_occurrence(id, event_id, recurrence_id as i64))
    }
    #[wasm_bindgen(js_name = calUpdateOccurrence)]
    pub fn cal_update_occurrence(id: u32, event_id: &str, recurrence_id: f64, event: &str) -> JsResult<String> {
        js(super::cal_update_occurrence(id, event_id, recurrence_id as i64, event))
    }
    #[wasm_bindgen(js_name = calSplitSeries)]
    pub fn cal_split_series(id: u32, event_id: &str, recurrence_id: f64) -> JsResult<String> {
        js(super::cal_split_series(id, event_id, recurrence_id as i64))
    }
    #[wasm_bindgen(js_name = calOccurrencesInRange)]
    pub fn cal_occurrences_in_range(id: u32, start_utc: f64, end_utc: f64, display_tz: &str, only_visible: bool) -> JsResult<String> {
        js(super::cal_occurrences_in_range(id, start_utc as i64, end_utc as i64, display_tz, only_visible))
    }
    #[wasm_bindgen(js_name = calOccurrencesOnDay)]
    pub fn cal_occurrences_on_day(id: u32, year: i32, month: u32, day: u32, display_tz: &str) -> JsResult<String> {
        js(super::cal_occurrences_on_day(id, year, month, day, display_tz))
    }
    #[wasm_bindgen(js_name = calOccurrencesInWeek)]
    pub fn cal_occurrences_in_week(id: u32, year: i32, month: u32, day: u32, week_start: &str, display_tz: &str) -> JsResult<String> {
        js(super::cal_occurrences_in_week(id, year, month, day, week_start, display_tz))
    }
    #[wasm_bindgen(js_name = calOccurrencesInMonth)]
    pub fn cal_occurrences_in_month(id: u32, year: i32, month: u32, week_start: &str, display_tz: &str) -> JsResult<String> {
        js(super::cal_occurrences_in_month(id, year, month, week_start, display_tz))
    }
    #[wasm_bindgen(js_name = calConflicts)]
    pub fn cal_conflicts(id: u32, start_utc: f64, end_utc: f64, display_tz: &str, excluding_event_id: &str) -> JsResult<String> {
        js(super::cal_conflicts(id, start_utc as i64, end_utc as i64, display_tz, excluding_event_id))
    }
    #[wasm_bindgen(js_name = calImportIcs)]
    pub fn cal_import_ics(id: u32, text: &str, calendar_id: &str) -> JsResult<String> {
        js(super::cal_import_ics(id, text, calendar_id))
    }
    #[wasm_bindgen(js_name = calExportCalendarIcs)]
    pub fn cal_export_calendar_ics(id: u32, calendar_id: &str) -> JsResult<String> {
        js(super::cal_export_calendar_ics(id, calendar_id))
    }
    #[wasm_bindgen(js_name = calExportAllIcs)]
    pub fn cal_export_all_ics(id: u32) -> JsResult<String> {
        js(super::cal_export_all_ics(id))
    }
    #[wasm_bindgen(js_name = calExportEventIcs)]
    pub fn cal_export_event_ics(id: u32, event_id: &str) -> JsResult<String> {
        js(super::cal_export_event_ics(id, event_id))
    }
    #[wasm_bindgen(js_name = calAddSubscription)]
    pub fn cal_add_subscription(id: u32, url: &str, name: &str, color: &str, refresh_minutes: f64) -> JsResult<String> {
        js(super::cal_add_subscription(id, url, name, color, refresh_minutes as i64))
    }
    #[wasm_bindgen(js_name = calSubscriptionRequest)]
    pub fn cal_subscription_request(id: u32, calendar_id: &str) -> JsResult<String> {
        js(super::cal_subscription_request(id, calendar_id))
    }
    #[wasm_bindgen(js_name = calApplySubscriptionResponse)]
    pub fn cal_apply_subscription_response(id: u32, calendar_id: &str, response: &str) -> JsResult<String> {
        js(super::cal_apply_subscription_response(id, calendar_id, response))
    }
    #[wasm_bindgen(js_name = calSubscriptionsDue)]
    pub fn cal_subscriptions_due(id: u32) -> JsResult<String> {
        js(super::cal_subscriptions_due(id))
    }
    #[wasm_bindgen(js_name = calIcsParse)]
    pub fn cal_ics_parse(text: &str) -> JsResult<String> {
        js(super::cal_ics_parse(text))
    }
    #[wasm_bindgen(js_name = calIcsExport)]
    pub fn cal_ics_export(events: &str, calendar_name: &str, now_utc: f64) -> JsResult<String> {
        js(super::cal_ics_export(events, calendar_name, now_utc as i64))
    }
    #[wasm_bindgen(js_name = calEventOccurrences)]
    pub fn cal_event_occurrences(event: &str, overrides: &str, start_utc: f64, end_utc: f64, display_tz: &str) -> JsResult<String> {
        js(super::cal_event_occurrences(event, overrides, start_utc as i64, end_utc as i64, display_tz))
    }
    #[wasm_bindgen(js_name = calQuickAdd)]
    pub fn cal_quick_add(text: &str, now_wall: f64) -> JsResult<String> {
        js(super::cal_quick_add(text, now_wall as i64))
    }
    #[wasm_bindgen(js_name = calMonthGrid)]
    pub fn cal_month_grid(year: i32, month: u32, week_start: &str, six_rows: bool) -> JsResult<String> {
        js(super::cal_month_grid(year, month, week_start, six_rows))
    }
    #[wasm_bindgen(js_name = calWeekDays)]
    pub fn cal_week_days(year: i32, month: u32, day: u32, week_start: &str) -> JsResult<String> {
        js(super::cal_week_days(year, month, day, week_start))
    }
    #[wasm_bindgen(js_name = calDayLayout)]
    pub fn cal_day_layout(occurrences: &str, year: i32, month: u32, day: u32, min_minutes: f64) -> JsResult<String> {
        js(super::cal_day_layout(occurrences, year, month, day, min_minutes as i64))
    }
    #[wasm_bindgen(js_name = calAllDayBanners)]
    pub fn cal_all_day_banners(occurrences: &str, year: i32, month: u32, day: u32, days: u32, include_multi_day_timed: bool) -> JsResult<String> {
        js(super::cal_all_day_banners(occurrences, year, month, day, days, include_multi_day_timed))
    }
    #[wasm_bindgen(js_name = calNormalizeSubscriptionUrl)]
    pub fn cal_normalize_subscription_url(url: &str) -> JsResult<String> {
        js(super::cal_normalize_subscription_url(url))
    }
    #[wasm_bindgen(js_name = calTimeZones)]
    pub fn cal_time_zones() -> JsResult<String> {
        js(super::cal_time_zones())
    }
    #[wasm_bindgen(js_name = calIsValidTimeZone)]
    pub fn cal_is_valid_time_zone(name: &str) -> bool {
        super::cal_is_valid_time_zone(name)
    }
    #[wasm_bindgen(js_name = calUtcToLocal)]
    pub fn cal_utc_to_local(utc: f64, tz: &str) -> f64 {
        super::cal_utc_to_local(utc as i64, tz) as f64
    }
    #[wasm_bindgen(js_name = calLocalToUtc)]
    pub fn cal_local_to_utc(wall: f64, tz: &str, display_tz: &str) -> f64 {
        super::cal_local_to_utc(wall as i64, tz, display_tz) as f64
    }
    #[wasm_bindgen(js_name = calNewUid)]
    pub fn cal_new_uid() -> String {
        super::cal_new_uid()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const NOW: i64 = 1_767_225_600; // 2026-01-01T00:00:00Z

    fn v(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn session_edits_occurrences_undo_and_snapshot() {
        let id = cal_open("", "Europe/Vilnius", NOW).unwrap();
        let cals = v(&cal_calendars(id).unwrap());
        assert!(cals.as_array().unwrap().iter().any(|c| c["name"] == "Work"));
        let def = cal_default_calendar_id(id).unwrap();
        let home = v(&cal_add_calendar(id, "Home", "").unwrap());
        let mut cal = home.clone();
        cal["name"] = json!("House");
        assert_eq!(v(&cal_update_calendar(id, &cal.to_string()).unwrap())["name"], "House");
        let start = time::parse_wall("2026-01-05T09:00:00").unwrap();
        let ev = json!({"title": "Standup", "calendar_id": def, "start": start, "end": start + 1800,
            "time_zone": "Europe/Vilnius", "rrule": "FREQ=DAILY;COUNT=5"});
        let added = v(&cal_add_event(id, &ev.to_string()).unwrap());
        let eid = added["id"].as_str().unwrap().to_string();
        assert_eq!(v(&cal_event(id, &eid).unwrap())["title"], "Standup");
        assert_eq!(cal_event(id, "nope").unwrap(), "null");
        let week = v(&cal_occurrences_in_week(id, 2026, 1, 5, "monday", "Europe/Vilnius").unwrap());
        assert_eq!(week.as_array().unwrap().len(), 5);
        let day = v(&cal_occurrences_on_day(id, 2026, 1, 6, "Europe/Vilnius").unwrap());
        assert_eq!(day.as_array().unwrap().len(), 1);
        let month = v(&cal_occurrences_in_month(id, 2026, 1, "sunday", "Europe/Vilnius").unwrap());
        assert_eq!(month.as_array().unwrap().len(), 5);
        let rid = day[0]["recurrence_id"].as_i64().unwrap();
        cal_delete_occurrence(id, &eid, rid).unwrap();
        let range = v(&cal_occurrences_in_range(id, NOW, NOW + 30 * 86400, "UTC", true).unwrap());
        assert_eq!(range.as_array().unwrap().len(), 4);
        assert!(v(&cal_undo_state(id).unwrap())["canUndo"].as_bool().unwrap());
        assert!(cal_undo(id).unwrap());
        assert!(cal_redo(id).unwrap());
        let mut changed = added.clone();
        changed["title"] = json!("Changed");
        let first_rid = week[0]["recurrence_id"].as_i64().unwrap();
        cal_update_occurrence(id, &eid, first_rid, &changed.to_string()).unwrap();
        let tail = v(&cal_split_series(id, &eid, week[3]["recurrence_id"].as_i64().unwrap()).unwrap());
        assert_ne!(tail["id"], added["id"]);
        let conflicts = v(&cal_conflicts(id, NOW, NOW + 30 * 86400, "UTC", "").unwrap());
        assert!(!conflicts.as_array().unwrap().is_empty());
        let one = json!({"title": "Lunch", "calendar_id": home["id"], "start": start, "end": start + 3600});
        let lunch = v(&cal_add_event(id, &one.to_string()).unwrap());
        let lid = lunch["id"].as_str().unwrap();
        assert_eq!(v(&cal_move_event(id, lid, start + 7200).unwrap())["start"], start + 7200);
        assert_eq!(v(&cal_resize_event(id, lid, start + 14400).unwrap())["end"], start + 14400);
        assert_eq!(v(&cal_move_event_to_calendar(id, lid, &def).unwrap())["calendar_id"], json!(def));
        let mut upd = v(&cal_event(id, lid).unwrap());
        upd["location"] = json!("Café");
        cal_update_event(id, &upd.to_string()).unwrap();
        assert_eq!(v(&cal_search(id, "café").unwrap()).as_array().unwrap().len(), 1);
        cal_set_calendar_visible(id, &def, false).unwrap();
        assert!(v(&cal_occurrences_in_range(id, NOW, NOW + 30 * 86400, "UTC", true).unwrap()).as_array().unwrap().is_empty());
        cal_delete_event(id, lid).unwrap();
        assert_eq!(v(&cal_events(id, home["id"].as_str().unwrap()).unwrap()).as_array().unwrap().len(), 0);
        let ics = cal_export_event_ics(id, &eid).unwrap();
        assert!(ics.contains("BEGIN:VEVENT"));
        assert!(cal_export_calendar_ics(id, &def).unwrap().contains("Standup"));
        let all = cal_export_all_ics(id).unwrap();
        cal_set_now(id, NOW + 10).unwrap();
        cal_set_time_zone(id, "UTC").unwrap();
        let snap = cal_snapshot(id).unwrap();
        assert!(cal_close(id));
        assert!(!cal_close(id));
        assert!(cal_snapshot(id).is_err());

        let id2 = cal_open(&snap, "Europe/Vilnius", NOW).unwrap();
        assert_eq!(v(&cal_events(id2, "").unwrap()), v(&snap)["events"]);
        let removed = cal_remove_calendar(id2, &def).unwrap();
        assert!(removed >= 1);
        let report = v(&cal_import_ics(id2, &all, "").unwrap());
        assert!(report["added"].as_u64().unwrap() >= 1);
        assert!(cal_open("{bad", "UTC", 0).is_err());
        assert!(cal_open("", "Nowhere/City", 0).is_err());
        cal_close(id2);
    }

    #[test]
    fn subscriptions_are_fetched_by_the_host() {
        let id = cal_open("", "UTC", NOW).unwrap();
        let cal = v(&cal_add_subscription(id, "webcal://example.com/feed.ics", "Feed", "", 60).unwrap());
        let cid = cal["id"].as_str().unwrap();
        assert_eq!(v(&cal_subscriptions_due(id).unwrap()), json!([cid]));
        let req = v(&cal_subscription_request(id, cid).unwrap());
        assert_eq!(req["url"], "https://example.com/feed.ics");
        let body = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:a1\r\nDTSTART:20260110T100000Z\r\nDTEND:20260110T110000Z\r\nSUMMARY:Match\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let resp = json!({"status": 200, "body": body, "etag": "\"e1\"", "last_modified": ""});
        let r = v(&cal_apply_subscription_response(id, cid, &resp.to_string()).unwrap());
        assert_eq!(r["events"], 1);
        assert_eq!(v(&cal_subscriptions_due(id).unwrap()), json!([]));
        assert_eq!(v(&cal_subscription_request(id, cid).unwrap())["if_none_match"], "\"e1\"");
        cal_close(id);
    }

    #[test]
    fn pure_helpers() {
        let ics = "BEGIN:VCALENDAR\r\nX-WR-CALNAME:Team\r\nBEGIN:VEVENT\r\nUID:u1\r\nDTSTART;TZID=Europe/Berlin:20260105T090000\r\nDTEND;TZID=Europe/Berlin:20260105T100000\r\nRRULE:FREQ=WEEKLY;COUNT=3\r\nSUMMARY:Sync\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let parsed = v(&cal_ics_parse(ics).unwrap());
        assert_eq!(parsed["name"], "Team");
        let events = parsed["events"].to_string();
        let out = cal_ics_export(&events, "Team", NOW).unwrap();
        assert!(out.contains("RRULE:FREQ=WEEKLY;COUNT=3"));
        let ev = parsed["events"][0].to_string();
        let occ = cal_event_occurrences(&ev, "", NOW, NOW + 60 * 86400, "UTC").unwrap();
        let list = v(&occ);
        assert_eq!(list.as_array().unwrap().len(), 3);
        let layout = v(&cal_day_layout(&occ, 2026, 1, 5, 15).unwrap());
        assert_eq!(layout.as_array().unwrap().len(), 1);
        assert!(v(&cal_all_day_banners(&occ, 2026, 1, 5, 7, false).unwrap()).as_array().unwrap().is_empty());
        let qa = v(&cal_quick_add("Lunch tomorrow 13:00", time::parse_wall("2026-01-05T08:00:00").unwrap()).unwrap());
        assert_eq!(qa["start"], time::parse_wall("2026-01-06T13:00:00").unwrap());
        assert_eq!(cal_quick_add("", 0).unwrap(), "null");
        let grid = v(&cal_month_grid(2026, 2, "monday", true).unwrap());
        assert_eq!(grid.as_array().unwrap().len(), 6);
        assert!(cal_month_grid(2026, 2, "friday", true).is_err());
        let week = v(&cal_week_days(2026, 1, 7, "monday").unwrap());
        assert_eq!(week[0], json!({"year": 2026, "month": 1, "day": 5}));
        assert!(cal_week_days(2026, 2, 30, "monday").is_err());
        assert_eq!(cal_normalize_subscription_url("webcal://x.org/a.ics").unwrap(), "https://x.org/a.ics");
        assert!(cal_normalize_subscription_url("ftp://x").is_err());
        assert!(v(&cal_time_zones().unwrap()).as_array().unwrap().len() > 300);
        assert!(cal_is_valid_time_zone("Asia/Tokyo"));
        assert_eq!(cal_utc_to_local(NOW, "Europe/Vilnius"), NOW + 7200);
        assert_eq!(cal_local_to_utc(NOW + 7200, "Europe/Vilnius", "UTC"), NOW);
        assert_eq!(cal_new_uid().len(), 36);
    }
}
