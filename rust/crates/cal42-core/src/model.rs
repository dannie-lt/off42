//! Plain data types shared with the bindings (UniFFI records, wasm JSON). All fields are owned values.

use serde::{Deserialize, Serialize};

/// Local calendar or a subscribed feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CalendarKind {
    #[default]
    Local,
    /// Read-only copy of a webcal/https feed; refreshed by replacing all its events.
    Subscription,
}

/// State of a subscribed feed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SubscriptionInfo {
    /// Normalized `https://` (or `http://`) address; `webcal://` is stored as `https://`.
    pub url: String,
    /// Minutes between automatic refreshes (0 = only on demand).
    pub refresh_minutes: i64,
    /// `ETag` of the last 200 response (sent as `If-None-Match`).
    pub etag: String,
    /// `Last-Modified` of the last 200 response (sent as `If-Modified-Since`).
    pub last_modified: String,
    /// When the feed was last fetched successfully (UTC; 0 = never).
    pub last_fetched_utc: i64,
    /// Message of the last failure ("" after a success).
    pub last_error: String,
}

/// A calendar: a named, coloured collection of events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calendar {
    /// Stable id. The built-in calendars use their stored names (`"Work"`, `"Meetings"`, `"Personal"`, `"Family"`)
    /// as the Mac does; the UI translates those names.
    pub id: String,
    pub name: String,
    /// `"#RRGGBB"`.
    pub color: String,
    pub kind: CalendarKind,
    /// Shown in views (hidden calendars are skipped by `only_visible` queries).
    pub visible: bool,
    /// Set for `CalendarKind::Subscription`.
    pub subscription: Option<SubscriptionInfo>,
}

impl Calendar {
    pub fn is_read_only(&self) -> bool {
        self.kind == CalendarKind::Subscription
    }
}

/// A person on an event (`ORGANIZER`/`ATTENDEE`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Attendee {
    /// `CN` (may be empty).
    pub name: String,
    /// Address without `mailto:` (may be empty for a name-only participant).
    pub email: String,
    /// `ROLE` (`REQ-PARTICIPANT`, `OPT-PARTICIPANT`, `CHAIR`, …; "" when absent).
    pub role: String,
    /// `PARTSTAT` (`ACCEPTED`, `DECLINED`, `TENTATIVE`, `NEEDS-ACTION`; "" when absent).
    pub status: String,
    pub rsvp: bool,
}

impl Attendee {
    /// `"Name <email>"`, the email alone, or the name alone (the Mac's attendee strings).
    pub fn display(&self) -> String {
        match (self.name.is_empty(), self.email.is_empty()) {
            (false, false) if self.name != self.email => format!("{} <{}>", self.name, self.email),
            (_, false) => self.email.clone(),
            _ => self.name.clone(),
        }
    }

    /// Reads `"Name <email>"`, `"email"` or a bare name.
    pub fn parse(s: &str) -> Attendee {
        let s = s.trim();
        if let (Some(a), Some(b)) = (s.rfind('<'), s.rfind('>')) {
            if a < b {
                return Attendee {
                    name: s[..a].trim().trim_matches('"').to_string(),
                    email: s[a + 1..b].trim().to_string(),
                    ..Default::default()
                };
            }
        }
        if s.contains('@') && !s.contains(' ') {
            Attendee {
                email: s.trim_start_matches("mailto:").to_string(),
                ..Default::default()
            }
        } else {
            Attendee {
                name: s.to_string(),
                ..Default::default()
            }
        }
    }
}

/// An event, or one changed instance of a repeating event (`recurrence_id` set).
///
/// `start`/`end`/`exdates`/`rdates`/`recurrence_id` are wall-clock numbers in `time_zone` (see the crate docs);
/// `end` is exclusive. All-day events run from midnight of the first day to midnight after the last day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Event {
    /// Unique key in the store. Equals `uid` for ordinary events (as on the Mac).
    pub id: String,
    /// iCalendar `UID`, shared by a repeating event and its changed instances.
    pub uid: String,
    pub calendar_id: String,
    pub title: String,
    pub location: String,
    pub notes: String,
    /// `URL`; the COM42 call link when the event has a call (see [`crate::call`]).
    pub url: String,
    pub all_day: bool,
    pub start: i64,
    pub end: i64,
    /// IANA name, `"UTC"`, fixed offset `"+05:30"`, or `""` (floating; always `""` for all-day events).
    pub time_zone: String,
    /// RFC 5545 `RRULE` value without the `RRULE:` prefix ("" = does not repeat). See [`crate::rrule::RRule`].
    pub rrule: String,
    /// Starts of cancelled instances (`EXDATE`).
    pub exdates: Vec<i64>,
    /// Extra instance starts (`RDATE`).
    pub rdates: Vec<i64>,
    /// For a changed instance: the original start of the instance it replaces (`RECURRENCE-ID`).
    pub recurrence_id: Option<i64>,
    /// Alerts, minutes before the start (negative = after the start).
    pub alarms: Vec<i64>,
    /// `STATUS`: `"CONFIRMED"`, `"TENTATIVE"`, `"CANCELLED"` or "".
    pub status: String,
    pub categories: Vec<String>,
    pub organizer: Option<Attendee>,
    pub attendees: Vec<Attendee>,
    pub sequence: i64,
    /// UTC; 0 = unknown.
    pub created_utc: i64,
    /// UTC; 0 = unknown.
    pub last_modified_utc: i64,
    /// Where the event came from: `"local"`, `"ics-url"` (subscription) or `"eventkit"` (Mac/iOS sync copy).
    pub source: String,
}

impl Default for Event {
    fn default() -> Self {
        Event {
            id: String::new(),
            uid: String::new(),
            calendar_id: String::new(),
            title: String::new(),
            location: String::new(),
            notes: String::new(),
            url: String::new(),
            all_day: false,
            start: 0,
            end: 0,
            time_zone: String::new(),
            rrule: String::new(),
            exdates: Vec::new(),
            rdates: Vec::new(),
            recurrence_id: None,
            alarms: Vec::new(),
            status: String::new(),
            categories: Vec::new(),
            organizer: None,
            attendees: Vec::new(),
            sequence: 0,
            created_utc: 0,
            last_modified_utc: 0,
            source: "local".into(),
        }
    }
}

impl Event {
    /// A timed event; `start`/`end` are wall clock in `time_zone`.
    pub fn new(title: &str, start: i64, end: i64, time_zone: &str) -> Event {
        Event {
            title: title.into(),
            start,
            end,
            time_zone: time_zone.into(),
            ..Default::default()
        }
    }

    /// An all-day event from `first` to `last` inclusive.
    pub fn new_all_day(title: &str, first: crate::Day, last: crate::Day) -> Event {
        Event {
            title: title.into(),
            all_day: true,
            start: first.midnight(),
            end: last.add_days(1).midnight(),
            ..Default::default()
        }
    }

    pub fn is_recurring(&self) -> bool {
        !self.rrule.trim().is_empty() || !self.rdates.is_empty()
    }

    /// Wall-clock length in seconds (never negative).
    pub fn duration(&self) -> i64 {
        (self.end - self.start).max(0)
    }
}

/// One concrete instance of an event in a view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Occurrence {
    /// The event (or changed instance) this comes from.
    pub event_id: String,
    /// `"<event id>@<recurrence id>"`, unique per instance (selection, drag and drop).
    pub instance_id: String,
    pub calendar_id: String,
    pub title: String,
    /// Calendar colour (filled by the store; "" from the free functions).
    pub color: String,
    pub start_utc: i64,
    pub end_utc: i64,
    /// Wall clock in the viewer's zone (all-day: midnights).
    pub start_local: i64,
    pub end_local: i64,
    pub all_day: bool,
    /// Original start of this instance in the master's zone; the key for editing "this occurrence only".
    pub recurrence_id: i64,
    /// Part of a repeating series.
    pub recurring: bool,
    /// A changed instance (`RECURRENCE-ID`) of a series.
    pub is_override: bool,
    pub status: String,
}

/// Result of an `.ics` import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ImportReport {
    /// New events (including changed instances).
    pub added: u32,
    /// Existing events (same UID and instance) replaced by a newer or equal `SEQUENCE`.
    pub updated: u32,
    /// Events not imported because the stored copy is newer.
    pub skipped: u32,
    /// Problems in the file (lines without a start, unknown time zones, …).
    pub warnings: Vec<String>,
    /// Ids of the added and updated events.
    pub event_ids: Vec<String>,
}

/// Result of refreshing a subscription.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RefreshReport {
    pub calendar_id: String,
    /// `"updated"`, `"not-modified"` or `"failed"`.
    pub status: String,
    /// Events now in the calendar (after an update).
    pub events: u32,
    /// HTTP status (0 when the request did not complete).
    pub http_status: u32,
    pub error: String,
}
