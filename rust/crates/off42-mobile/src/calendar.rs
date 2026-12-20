//! CAL42 (calendar) for Android over cal42-core: `CalendarEngine` keeps calendars and events in a folder of the app
//! (`calendar.json`, `calendars.json`, `subscriptions.json`, the Mac/iOS files), expands repeating events for the
//! day, week and month views, imports and exports `.ics`, refreshes subscribed calendars (not in the iOS store
//! engine) and undoes edits. Free functions read `.ics` text and lay out views without a store.
//!
//! Times: `start`/`end` of events and `*_local` of occurrences are wall-clock seconds (seconds since
//! 1970-01-01T00:00 of a clock on the wall, no zone) in the event's `time_zone` (IANA name, "UTC", "+05:30", or ""
//! for floating and all-day events); `*_utc` are Unix seconds. Every call blocks; Kotlin calls the engine from a
//! background dispatcher. Android has no `TZ`/`/etc/localtime`: pass `TimeZone.getDefault().id` when opening.

use std::sync::{Arc, Mutex};

use cal42_core as core;

use crate::comm::{invalid, lock, CommResult};

// MARK: - Records

/// Local calendars are editable; subscriptions are read-only copies of a webcal/https feed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum CalCalendarKind {
    #[default]
    Local,
    Subscription,
}

/// The feed of a subscribed calendar.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CalSubscription {
    pub url: String,
    /// 0 = only on request.
    pub refresh_minutes: i64,
    pub etag: String,
    pub last_modified: String,
    pub last_fetched_utc: i64,
    /// Empty after a successful refresh.
    pub last_error: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CalCalendar {
    pub id: String,
    pub name: String,
    /// "#RRGGBB".
    pub color: String,
    pub kind: CalCalendarKind,
    pub visible: bool,
    pub subscription: Option<CalSubscription>,
}

impl From<core::Calendar> for CalCalendar {
    fn from(c: core::Calendar) -> Self {
        Self {
            id: c.id,
            name: c.name,
            color: c.color,
            kind: match c.kind {
                core::CalendarKind::Local => CalCalendarKind::Local,
                core::CalendarKind::Subscription => CalCalendarKind::Subscription,
            },
            visible: c.visible,
            subscription: c.subscription.map(|s| CalSubscription {
                url: s.url,
                refresh_minutes: s.refresh_minutes,
                etag: s.etag,
                last_modified: s.last_modified,
                last_fetched_utc: s.last_fetched_utc,
                last_error: s.last_error,
            }),
        }
    }
}

impl From<CalCalendar> for core::Calendar {
    fn from(c: CalCalendar) -> Self {
        core::Calendar {
            id: c.id,
            name: c.name,
            color: c.color,
            kind: match c.kind {
                CalCalendarKind::Local => core::CalendarKind::Local,
                CalCalendarKind::Subscription => core::CalendarKind::Subscription,
            },
            visible: c.visible,
            subscription: c.subscription.map(|s| core::SubscriptionInfo {
                url: s.url,
                refresh_minutes: s.refresh_minutes,
                etag: s.etag,
                last_modified: s.last_modified,
                last_fetched_utc: s.last_fetched_utc,
                last_error: s.last_error,
            }),
        }
    }
}

/// An attendee or the organizer. `role` and `status` are the iCalendar values (`REQ-PARTICIPANT`, `ACCEPTED`, ...).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CalAttendee {
    pub name: String,
    pub email: String,
    pub role: String,
    pub status: String,
    pub rsvp: bool,
}

impl From<core::Attendee> for CalAttendee {
    fn from(a: core::Attendee) -> Self {
        Self { name: a.name, email: a.email, role: a.role, status: a.status, rsvp: a.rsvp }
    }
}

impl From<CalAttendee> for core::Attendee {
    fn from(a: CalAttendee) -> Self {
        core::Attendee { name: a.name, email: a.email, role: a.role, status: a.status, rsvp: a.rsvp }
    }
}

/// An event, a repeating series or a changed instance of one (`recurrence_id` set).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CalendarEvent {
    /// Empty for a new event: `add_event` assigns one.
    pub id: String,
    pub uid: String,
    /// Empty: the default calendar.
    pub calendar_id: String,
    pub title: String,
    pub location: String,
    pub notes: String,
    /// A COM42 call link or any URL.
    pub url: String,
    /// All-day events run from midnight of the first day to midnight after the last, `time_zone` "".
    pub all_day: bool,
    /// Wall clock in `time_zone`.
    pub start: i64,
    pub end: i64,
    pub time_zone: String,
    /// RFC 5545 RRULE value without "RRULE:" ("FREQ=WEEKLY;BYDAY=MO,WE"); empty = once.
    pub rrule: String,
    pub exdates: Vec<i64>,
    pub rdates: Vec<i64>,
    pub recurrence_id: Option<i64>,
    /// Reminders, minutes before the start.
    pub alarms: Vec<i64>,
    /// "", "CONFIRMED", "TENTATIVE", "CANCELLED".
    pub status: String,
    pub categories: Vec<String>,
    pub organizer: Option<CalAttendee>,
    pub attendees: Vec<CalAttendee>,
    pub sequence: i64,
    pub created_utc: i64,
    pub last_modified_utc: i64,
    /// "local", "ics", "subscription", ...
    pub source: String,
}

impl From<core::Event> for CalendarEvent {
    fn from(e: core::Event) -> Self {
        Self {
            id: e.id,
            uid: e.uid,
            calendar_id: e.calendar_id,
            title: e.title,
            location: e.location,
            notes: e.notes,
            url: e.url,
            all_day: e.all_day,
            start: e.start,
            end: e.end,
            time_zone: e.time_zone,
            rrule: e.rrule,
            exdates: e.exdates,
            rdates: e.rdates,
            recurrence_id: e.recurrence_id,
            alarms: e.alarms,
            status: e.status,
            categories: e.categories,
            organizer: e.organizer.map(Into::into),
            attendees: e.attendees.into_iter().map(Into::into).collect(),
            sequence: e.sequence,
            created_utc: e.created_utc,
            last_modified_utc: e.last_modified_utc,
            source: e.source,
        }
    }
}

impl From<CalendarEvent> for core::Event {
    fn from(e: CalendarEvent) -> Self {
        core::Event {
            id: e.id,
            uid: e.uid,
            calendar_id: e.calendar_id,
            title: e.title,
            location: e.location,
            notes: e.notes,
            url: e.url,
            all_day: e.all_day,
            start: e.start,
            end: e.end,
            time_zone: e.time_zone,
            rrule: e.rrule,
            exdates: e.exdates,
            rdates: e.rdates,
            recurrence_id: e.recurrence_id,
            alarms: e.alarms,
            status: e.status,
            categories: e.categories,
            organizer: e.organizer.map(Into::into),
            attendees: e.attendees.into_iter().map(Into::into).collect(),
            sequence: e.sequence,
            created_utc: e.created_utc,
            last_modified_utc: e.last_modified_utc,
            source: if e.source.is_empty() { "local".into() } else { e.source },
        }
    }
}

/// One instance of an event in a view, with its calendar's colour.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CalOccurrence {
    pub event_id: String,
    /// Unique per instance (event id + recurrence id).
    pub instance_id: String,
    pub calendar_id: String,
    pub title: String,
    pub color: String,
    pub start_utc: i64,
    pub end_utc: i64,
    /// Wall clock in the view's zone.
    pub start_local: i64,
    pub end_local: i64,
    pub all_day: bool,
    /// The instance's original start (wall clock in the event's zone): pass it to `delete_occurrence`,
    /// `update_occurrence` and `split_series`.
    pub recurrence_id: i64,
    pub recurring: bool,
    pub is_override: bool,
    pub status: String,
}

impl From<core::Occurrence> for CalOccurrence {
    fn from(o: core::Occurrence) -> Self {
        Self {
            event_id: o.event_id,
            instance_id: o.instance_id,
            calendar_id: o.calendar_id,
            title: o.title,
            color: o.color,
            start_utc: o.start_utc,
            end_utc: o.end_utc,
            start_local: o.start_local,
            end_local: o.end_local,
            all_day: o.all_day,
            recurrence_id: o.recurrence_id,
            recurring: o.recurring,
            is_override: o.is_override,
            status: o.status,
        }
    }
}

fn occurrences(list: Vec<core::Occurrence>) -> Vec<CalOccurrence> {
    list.into_iter().map(Into::into).collect()
}

fn events(list: Vec<core::Event>) -> Vec<CalendarEvent> {
    list.into_iter().map(Into::into).collect()
}

/// What an `.ics` import did.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CalImportReport {
    pub added: u32,
    pub updated: u32,
    pub skipped: u32,
    /// Things not imported (VTODO, unknown zones, ...), English.
    pub warnings: Vec<String>,
    pub event_ids: Vec<String>,
}

impl From<core::ImportReport> for CalImportReport {
    fn from(r: core::ImportReport) -> Self {
        Self { added: r.added, updated: r.updated, skipped: r.skipped, warnings: r.warnings, event_ids: r.event_ids }
    }
}

/// What refreshing a subscription did.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CalRefreshReport {
    pub calendar_id: String,
    /// "updated", "not-modified" or "error".
    pub status: String,
    pub events: u32,
    pub http_status: u32,
    pub error: String,
}

impl From<core::RefreshReport> for CalRefreshReport {
    fn from(r: core::RefreshReport) -> Self {
        Self { calendar_id: r.calendar_id, status: r.status, events: r.events, http_status: r.http_status, error: r.error }
    }
}

/// A GET the app performs itself for a subscription (when it fetches through its own HTTP stack).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CalFetchRequest {
    pub url: String,
    /// `If-None-Match` value ("" = omit).
    pub if_none_match: String,
    /// `If-Modified-Since` value ("" = omit).
    pub if_modified_since: String,
}

/// The answer to a `CalFetchRequest`.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CalFetchResponse {
    pub status: u32,
    pub body: String,
    pub etag: String,
    pub last_modified: String,
}

/// A date.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Record)]
pub struct CalDay {
    pub year: i32,
    /// 1–12.
    pub month: u32,
    /// 1–31.
    pub day: u32,
}

impl From<core::Day> for CalDay {
    fn from(d: core::Day) -> Self {
        Self { year: d.year, month: d.month, day: d.day }
    }
}

fn day(year: i32, month: u32, d: u32) -> CommResult<core::Day> {
    core::Day::new(year, month, d).ok_or_else(|| invalid(format!("No such date: {year}-{month:02}-{d:02}")))
}

/// First day of the week in week and month views.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum CalWeekStart {
    #[default]
    Monday,
    Sunday,
    Saturday,
}

impl From<CalWeekStart> for core::WeekStart {
    fn from(w: CalWeekStart) -> Self {
        match w {
            CalWeekStart::Monday => Self::Monday,
            CalWeekStart::Sunday => Self::Sunday,
            CalWeekStart::Saturday => Self::Saturday,
        }
    }
}

/// A parsed quick-add phrase ("Lunch with Ann tomorrow 13:00", "встреча в пятницу в 10"): wall-clock times in the
/// zone the current time was given in. `title` is "" when only a date/time was typed.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CalQuickAdd {
    pub title: String,
    pub start: i64,
    pub end: i64,
}

/// Lane of a timed occurrence in a day column.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CalLayoutItem {
    /// Index into the occurrences passed in.
    pub index: u32,
    pub instance_id: String,
    pub lane: u32,
    pub lanes: u32,
    /// Minutes from midnight, clipped to 0…1440.
    pub start_minute: i64,
    pub end_minute: i64,
}

/// A bar of an all-day (or multi-day) occurrence across day columns.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CalAllDayBanner {
    pub index: u32,
    pub instance_id: String,
    pub column: u32,
    pub span: u32,
    pub row: u32,
    pub continues_before: bool,
    pub continues_after: bool,
}

/// An `.ics` file as read: its name, zone, events (with changed instances) and warnings.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CalIcsFile {
    pub name: String,
    pub time_zone: String,
    pub events: Vec<CalendarEvent>,
    pub warnings: Vec<String>,
}

fn core_occurrences(list: Vec<CalOccurrence>) -> Vec<core::Occurrence> {
    list.into_iter()
        .map(|o| core::Occurrence {
            event_id: o.event_id,
            instance_id: o.instance_id,
            calendar_id: o.calendar_id,
            title: o.title,
            color: o.color,
            start_utc: o.start_utc,
            end_utc: o.end_utc,
            start_local: o.start_local,
            end_local: o.end_local,
            all_day: o.all_day,
            recurrence_id: o.recurrence_id,
            recurring: o.recurring,
            is_override: o.is_override,
            status: o.status,
        })
        .collect()
}

// MARK: - Engine

/// The calendars and events in one folder. Thread-safe; every call blocks. Up to 100 edits (calendars, events,
/// imports; not subscription refreshes) can be undone.
#[derive(uniffi::Object)]
pub struct CalendarEngine {
    store: Mutex<core::CalendarStore>,
}

impl CalendarEngine {
    fn with<T>(&self, f: impl FnOnce(&mut core::CalendarStore) -> core::Result<T>) -> CommResult<T> {
        f(&mut lock(&self.store)).map_err(Into::into)
    }

    fn read<T>(&self, f: impl FnOnce(&core::CalendarStore) -> T) -> T {
        f(&lock(&self.store))
    }
}

#[uniffi::export]
impl CalendarEngine {
    /// Opens (or creates) the store in `dir` (Android: `filesDir/CAL42`). `local_time_zone` is the user's IANA zone
    /// (`TimeZone.getDefault().id`); it places floating and all-day times of the Mac files. "" uses `TZ`.
    #[uniffi::constructor]
    pub fn open(dir: String, local_time_zone: String) -> CommResult<Arc<Self>> {
        let options = if local_time_zone.trim().is_empty() {
            core::StoreOptions::default()
        } else {
            core::StoreOptions { local_time_zone }
        };
        let store = core::CalendarStore::open_with(&dir, options, Arc::new(core::SystemClock))?;
        Ok(Arc::new(Self { store: Mutex::new(store) }))
    }

    pub fn local_time_zone(&self) -> String {
        self.read(|s| s.local_time_zone())
    }

    /// After the phone's zone changed.
    pub fn set_local_time_zone(&self, time_zone: String) -> CommResult<()> {
        self.with(|s| s.set_local_time_zone(&time_zone))
    }

    /// The store's clock (Unix seconds).
    pub fn now_utc(&self) -> i64 {
        self.read(|s| s.now_utc())
    }

    // Calendars

    pub fn calendars(&self) -> Vec<CalCalendar> {
        self.read(|s| s.calendars()).into_iter().map(Into::into).collect()
    }

    pub fn calendar(&self, id: String) -> Option<CalCalendar> {
        self.read(|s| s.calendar(&id)).map(Into::into)
    }

    pub fn default_calendar_id(&self) -> String {
        self.read(|s| s.default_calendar_id())
    }

    /// A new local calendar; `color` "" picks one from the name.
    pub fn add_calendar(&self, name: String, color: String) -> CommResult<CalCalendar> {
        self.with(|s| s.add_calendar(&name, &color)).map(Into::into)
    }

    /// Renames, recolours or hides a calendar (or changes a subscription's refresh interval).
    pub fn update_calendar(&self, calendar: CalCalendar) -> CommResult<CalCalendar> {
        self.with(|s| s.update_calendar(&calendar.into())).map(Into::into)
    }

    pub fn set_calendar_visible(&self, id: String, visible: bool) -> CommResult<()> {
        self.with(|s| s.set_calendar_visible(&id, visible))
    }

    /// Removes a calendar with its events; returns how many events went.
    pub fn remove_calendar(&self, id: String) -> CommResult<u32> {
        self.with(|s| s.remove_calendar(&id))
    }

    // Events

    pub fn events(&self) -> Vec<CalendarEvent> {
        events(self.read(|s| s.events()))
    }

    pub fn events_in_calendar(&self, calendar_id: String) -> Vec<CalendarEvent> {
        events(self.read(|s| s.events_in_calendar(&calendar_id)))
    }

    pub fn event(&self, id: String) -> Option<CalendarEvent> {
        self.read(|s| s.event(&id)).map(Into::into)
    }

    /// Adds an event (new id and UID when empty); returns it as stored.
    pub fn add_event(&self, event: CalendarEvent) -> CommResult<CalendarEvent> {
        self.with(|s| s.add_event(&event.into())).map(Into::into)
    }

    /// Replaces an event (a whole series when it repeats).
    pub fn update_event(&self, event: CalendarEvent) -> CommResult<CalendarEvent> {
        self.with(|s| s.update_event(&event.into())).map(Into::into)
    }

    /// Deletes an event (a whole series with its changed instances).
    pub fn delete_event(&self, id: String) -> CommResult<()> {
        self.with(|s| s.delete_event(&id))
    }

    /// Drag in a view: moves the start (wall clock), keeping the duration.
    pub fn move_event(&self, id: String, new_start: i64) -> CommResult<CalendarEvent> {
        self.with(|s| s.move_event(&id, new_start)).map(Into::into)
    }

    /// Drag of the bottom edge: a new end (wall clock).
    pub fn resize_event(&self, id: String, new_end: i64) -> CommResult<CalendarEvent> {
        self.with(|s| s.resize_event(&id, new_end)).map(Into::into)
    }

    pub fn move_event_to_calendar(&self, id: String, calendar_id: String) -> CommResult<CalendarEvent> {
        self.with(|s| s.move_event_to_calendar(&id, &calendar_id)).map(Into::into)
    }

    /// Events whose title, location, notes or attendees contain the text.
    pub fn search(&self, query: String) -> Vec<CalendarEvent> {
        events(self.read(|s| s.search(&query)))
    }

    /// "Delete this event only" of a repeating event (adds an EXDATE).
    pub fn delete_occurrence(&self, event_id: String, recurrence_id: i64) -> CommResult<()> {
        self.with(|s| s.delete_occurrence(&event_id, recurrence_id))
    }

    /// "Change this event only": stores a changed instance (RECURRENCE-ID) with the fields of `changes`.
    pub fn update_occurrence(&self, event_id: String, recurrence_id: i64, changes: CalendarEvent) -> CommResult<CalendarEvent> {
        self.with(|s| s.update_occurrence(&event_id, recurrence_id, &changes.into())).map(Into::into)
    }

    /// "This and following events": ends the series before the instance and returns the new series starting there.
    pub fn split_series(&self, event_id: String, recurrence_id: i64) -> CommResult<CalendarEvent> {
        self.with(|s| s.split_series(&event_id, recurrence_id)).map(Into::into)
    }

    // Views

    /// Instances between two instants, in `display_tz` ("" = the local zone).
    pub fn occurrences_in_range(
        &self,
        start_utc: i64,
        end_utc: i64,
        display_tz: String,
        only_visible: bool,
    ) -> Vec<CalOccurrence> {
        occurrences(self.read(|s| s.occurrences_in_range(start_utc, end_utc, &zone(s, &display_tz), only_visible)))
    }

    pub fn occurrences_on_day(&self, year: i32, month: u32, d: u32, display_tz: String) -> CommResult<Vec<CalOccurrence>> {
        let date = day(year, month, d)?;
        Ok(occurrences(self.read(|s| s.occurrences_on_day(date, &zone(s, &display_tz)))))
    }

    /// The week containing the date.
    pub fn occurrences_in_week(
        &self,
        year: i32,
        month: u32,
        d: u32,
        week_start: CalWeekStart,
        display_tz: String,
    ) -> CommResult<Vec<CalOccurrence>> {
        let date = day(year, month, d)?;
        Ok(occurrences(self.read(|s| s.occurrences_in_week(date, week_start.into(), &zone(s, &display_tz)))))
    }

    /// The whole month grid (with the days of the neighbouring months it shows).
    pub fn occurrences_in_month(
        &self,
        year: i32,
        month: u32,
        week_start: CalWeekStart,
        display_tz: String,
    ) -> CommResult<Vec<CalOccurrence>> {
        day(year, month, 1)?;
        Ok(occurrences(self.read(|s| s.occurrences_in_month(year, month, week_start.into(), &zone(s, &display_tz)))))
    }

    /// Visible instances overlapping a time, except those of `excluding_event_id` ("" = none).
    pub fn conflicts(
        &self,
        start_utc: i64,
        end_utc: i64,
        display_tz: String,
        excluding_event_id: String,
    ) -> Vec<CalOccurrence> {
        occurrences(self.read(|s| s.conflicts(start_utc, end_utc, &zone(s, &display_tz), &excluding_event_id)))
    }

    /// Parses a quick-add phrase at the current time and adds the event to `calendar_id` (None = the default) in
    /// the local zone; `untitled` is the title when the phrase has none. A phrase without a date or time is placed at
    /// the next full hour (as on the Mac); None for an empty phrase.
    pub fn quick_add(&self, text: String, calendar_id: Option<String>, untitled: String) -> CommResult<Option<CalendarEvent>> {
        self.with(|s| {
            let tz = s.local_time_zone();
            let now = core::time::utc_to_local(s.now_utc(), &tz);
            let Some(q) = core::parse_quick_add(&text, now) else { return Ok(None) };
            let title = if q.title.is_empty() { untitled } else { q.title };
            let mut event = core::Event::new(&title, q.start, q.end, &tz);
            event.calendar_id = calendar_id.unwrap_or_default();
            s.add_event(&event).map(Some)
        })
        .map(|e| e.map(Into::into))
    }

    // Files

    /// Imports `.ics` text into a calendar (None: by the file's `X-OFF42-CALENDAR`, else the default). Events with
    /// a known UID are updated.
    pub fn import_ics(&self, text: String, calendar_id: Option<String>) -> CommResult<CalImportReport> {
        self.with(|s| s.import_ics(&text, calendar_id.as_deref())).map(Into::into)
    }

    pub fn export_calendar_ics(&self, calendar_id: String) -> CommResult<String> {
        self.with(|s| s.export_calendar_ics(&calendar_id))
    }

    pub fn export_all_ics(&self) -> String {
        self.read(|s| s.export_all_ics())
    }

    /// One event (a series with its changed instances) as `.ics`, for sharing.
    pub fn export_event_ics(&self, event_id: String) -> CommResult<String> {
        self.with(|s| s.export_event_ics(&event_id))
    }

    // Subscriptions

    /// Subscribes to a webcal:// or https:// feed (read-only calendar). Refresh it with `refresh_subscription`.
    pub fn add_subscription(
        &self,
        url: String,
        name: String,
        color: String,
        refresh_minutes: i64,
    ) -> CommResult<CalCalendar> {
        self.with(|s| s.add_subscription(&url, &name, &color, refresh_minutes)).map(Into::into)
    }

    /// Subscriptions whose refresh interval has passed.
    pub fn subscriptions_due(&self) -> Vec<String> {
        self.read(|s| s.subscriptions_due())
    }

    /// The GET for a subscription, for apps that fetch through their own HTTP stack.
    pub fn subscription_request(&self, calendar_id: String) -> CommResult<CalFetchRequest> {
        self.with(|s| s.subscription_request(&calendar_id)).map(|r| CalFetchRequest {
            url: r.url,
            if_none_match: r.if_none_match,
            if_modified_since: r.if_modified_since,
        })
    }

    /// Stores the answer to `subscription_request`.
    pub fn apply_subscription_response(
        &self,
        calendar_id: String,
        response: CalFetchResponse,
    ) -> CommResult<CalRefreshReport> {
        let resp = core::FetchResponse {
            status: response.status,
            body: response.body,
            etag: response.etag,
            last_modified: response.last_modified,
        };
        self.with(|s| s.apply_subscription_response(&calendar_id, &resp)).map(Into::into)
    }

    // Undo

    pub fn can_undo(&self) -> bool {
        self.read(|s| s.can_undo())
    }

    pub fn can_redo(&self) -> bool {
        self.read(|s| s.can_redo())
    }

    /// False when there was nothing to undo.
    pub fn undo(&self) -> CommResult<bool> {
        self.with(|s| s.undo())
    }

    pub fn redo(&self) -> CommResult<bool> {
        self.with(|s| s.redo())
    }
}

/// Subscription fetching over HTTPS. Not in the iOS store engine.
#[cfg(not(target_os = "ios"))]
#[uniffi::export]
impl CalendarEngine {
    /// Downloads a subscribed feed now (conditional GET, 30 s timeout) and replaces its events. Blocks for the
    /// download; a failed download is reported in the result (`status` "error"), not thrown.
    pub fn refresh_subscription(&self, calendar_id: String) -> CommResult<CalRefreshReport> {
        self.with(|s| s.refresh_subscription(&calendar_id)).map(Into::into)
    }

    /// Refreshes every subscription that is due.
    pub fn refresh_due_subscriptions(&self) -> Vec<CalRefreshReport> {
        lock(&self.store).refresh_due_subscriptions().into_iter().map(Into::into).collect()
    }
}

fn zone(s: &core::CalendarStore, display_tz: &str) -> String {
    if display_tz.trim().is_empty() {
        s.local_time_zone()
    } else {
        display_tz.to_string()
    }
}

// MARK: - Without a store

/// Reads `.ics` text.
#[uniffi::export]
pub fn cal_parse_ics(text: String) -> CalIcsFile {
    let file = core::parse_ics(&text);
    CalIcsFile { name: file.name, time_zone: file.time_zone, events: events(file.events), warnings: file.warnings }
}

/// Events as `.ics` text (`now_utc` is the DTSTAMP).
#[uniffi::export]
pub fn cal_export_ics(events: Vec<CalendarEvent>, calendar_name: String, now_utc: i64) -> String {
    let list: Vec<core::Event> = events.into_iter().map(Into::into).collect();
    core::export_ics(&list, &calendar_name, now_utc)
}

/// Instances of one event (with its changed instances) between two instants, in `display_tz`.
#[uniffi::export]
pub fn cal_event_occurrences(
    event: CalendarEvent,
    overrides: Vec<CalendarEvent>,
    start_utc: i64,
    end_utc: i64,
    display_tz: String,
) -> Vec<CalOccurrence> {
    let overrides: Vec<core::Event> = overrides.into_iter().map(Into::into).collect();
    occurrences(core::rrule::occurrences_with_overrides(&event.into(), &overrides, start_utc, end_utc, &display_tz))
}

/// Parses a quick-add phrase at `now_wall` (wall clock of the zone the result is meant for).
#[uniffi::export]
pub fn cal_parse_quick_add(text: String, now_wall: i64) -> Option<CalQuickAdd> {
    core::parse_quick_add(&text, now_wall).map(|q| CalQuickAdd { title: q.title, start: q.start, end: q.end })
}

/// The days of a month view, a row per week (`six_rows`: always six rows).
#[uniffi::export]
pub fn cal_month_grid(year: i32, month: u32, week_start: CalWeekStart, six_rows: bool) -> CommResult<Vec<Vec<CalDay>>> {
    day(year, month, 1)?;
    Ok(core::month_grid(year, month, week_start.into(), six_rows)
        .into_iter()
        .map(|row| row.into_iter().map(Into::into).collect())
        .collect())
}

/// The seven days of the week containing a date.
#[uniffi::export]
pub fn cal_week_days(year: i32, month: u32, d: u32, week_start: CalWeekStart) -> CommResult<Vec<CalDay>> {
    Ok(core::week_days(day(year, month, d)?, week_start.into()).into_iter().map(Into::into).collect())
}

/// Lanes of the timed occurrences of a day column (shorter events count as `min_minutes` for overlaps).
#[uniffi::export]
pub fn cal_day_layout(
    occurrences: Vec<CalOccurrence>,
    year: i32,
    month: u32,
    d: u32,
    min_minutes: i64,
) -> CommResult<Vec<CalLayoutItem>> {
    let date = day(year, month, d)?;
    Ok(core::day_layout(&core_occurrences(occurrences), date, min_minutes)
        .into_iter()
        .map(|l| CalLayoutItem {
            index: l.index,
            instance_id: l.instance_id,
            lane: l.lane,
            lanes: l.lanes,
            start_minute: l.start_minute,
            end_minute: l.end_minute,
        })
        .collect())
}

/// Bars of all-day occurrences over `days` columns starting at a date (`include_multi_day_timed`: also timed
/// events that cross midnight).
#[uniffi::export]
pub fn cal_all_day_banners(
    occurrences: Vec<CalOccurrence>,
    year: i32,
    month: u32,
    d: u32,
    days: u32,
    include_multi_day_timed: bool,
) -> CommResult<Vec<CalAllDayBanner>> {
    let first = day(year, month, d)?;
    Ok(core::all_day_banners(&core_occurrences(occurrences), first, days, include_multi_day_timed)
        .into_iter()
        .map(|b| CalAllDayBanner {
            index: b.index,
            instance_id: b.instance_id,
            column: b.column,
            span: b.span,
            row: b.row,
            continues_before: b.continues_before,
            continues_after: b.continues_after,
        })
        .collect())
}

/// Every IANA zone name the engine knows.
#[uniffi::export]
pub fn cal_time_zones() -> Vec<String> {
    core::time::all_time_zones()
}

#[uniffi::export]
pub fn cal_is_valid_time_zone(name: String) -> bool {
    core::time::is_valid_time_zone(&name)
}

/// Unix seconds → wall clock in a zone.
#[uniffi::export]
pub fn cal_utc_to_local(utc: i64, time_zone: String) -> i64 {
    core::time::utc_to_local(utc, &time_zone)
}

/// Wall clock in `time_zone` → Unix seconds (`display_tz` places floating times).
#[uniffi::export]
pub fn cal_local_to_utc(wall: i64, time_zone: String, display_tz: String) -> i64 {
    core::time::local_to_utc(wall, &time_zone, &display_tz)
}

/// Checks a subscription address (`webcal://` becomes `https://`).
#[uniffi::export]
pub fn cal_normalize_subscription_url(url: String) -> CommResult<String> {
    core::normalize_subscription_url(&url).map_err(Into::into)
}

#[cfg(test)]
#[path = "calendar_tests.rs"]
mod tests;
