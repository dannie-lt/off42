//! CAL42 calendar engine for Windows, Linux, Android and the web.
//!
//! The Mac and iOS apps keep their own Swift model (`Sources/CAL42`, `ios/OFF42/Views/Suite`); this crate is the
//! portable equivalent and reads and writes the same `calendar.json` / `subscriptions.json` files.
//!
//! Times in the model are plain `i64` numbers:
//! * **wall clock** (`Event::start`, `Event::end`, `Occurrence::start_local`, …): seconds since
//!   1970-01-01T00:00:00 of a clock on the wall, without a zone. The zone is a separate string
//!   (`Event::time_zone`): an IANA name, `"UTC"`, a fixed offset `"+05:30"`, or `""` for floating times that are
//!   shown in whatever zone the viewer is in. All-day events start and end at wall-clock midnight (end exclusive).
//! * **UTC** (`*_utc`): Unix seconds, a real instant.
//!
//! Modules: [`time`] (zones, days, conversions), [`model`] (plain data types), [`ics`] (RFC 5545 import/export),
//! [`rrule`] (repeat rules and expansion), [`store`] (on-disk store), [`subscription`] (webcal/https feeds),
//! [`layout`] (month/week grids, overlap lanes, all-day banners), [`quickadd`] (phrases such as "Lunch tomorrow at 1pm"),
//! [`call`] (COM42 call links in events).

pub mod call;
pub mod clock;
pub mod ics;
pub mod layout;
pub mod model;
pub mod quickadd;
pub mod rrule;
pub mod store;
pub mod subscription;
pub mod time;

mod compat;
mod fsutil;

pub use clock::{Clock, FixedClock, SystemClock};
pub use ics::{export_ics, parse_ics, IcsCalendar};
pub use layout::{all_day_banners, day_layout, month_grid, week_days, AllDayBanner, LayoutItem};
pub use model::{
    Attendee, Calendar, CalendarKind, Event, ImportReport, Occurrence, RefreshReport,
    SubscriptionInfo,
};
pub use quickadd::{parse_quick_add, QuickAdd};
pub use rrule::{
    occurrences, occurrences_with_overrides, ByDay, Frequency, RRule, MAX_OCCURRENCES,
};
pub use store::{CalendarStore, StoreOptions, StoreSnapshot};
pub use subscription::{normalize_subscription_url, FetchRequest, FetchResponse};
pub use time::{Day, TimeRange, WeekStart, Weekday};

#[cfg(feature = "net")]
pub use subscription::fetch;

/// Errors of the store, the parser and subscriptions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// File system error (message of the underlying error).
    Io(String),
    /// A stored file could not be read as JSON.
    Json(String),
    /// Unknown calendar or event id.
    NotFound(String),
    /// An argument was rejected (bad URL, end before start, unknown zone, …).
    Invalid(String),
    /// Network or HTTP error while fetching a subscription.
    Network(String),
    /// The operation is not allowed (for example editing an event of a subscribed calendar).
    ReadOnly(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(m) => write!(f, "file error: {m}"),
            Error::Json(m) => write!(f, "invalid stored data: {m}"),
            Error::NotFound(m) => write!(f, "not found: {m}"),
            Error::Invalid(m) => write!(f, "invalid: {m}"),
            Error::Network(m) => write!(f, "network: {m}"),
            Error::ReadOnly(m) => write!(f, "read-only: {m}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// A random identifier in the form of a UUID (`8-4-4-4-12` upper-case hex), as the Mac app writes UIDs.
pub fn new_uid() -> String {
    let mut b = [0u8; 16];
    if getrandom::fill(&mut b).is_err() {
        // No entropy source: fall back to the clock and a counter (unique within the process).
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let t = SystemClock.now_nanos();
        b[..8].copy_from_slice(&t.to_le_bytes());
        b[8..].copy_from_slice(&n.to_le_bytes());
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02X}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

pub(crate) fn random_u32() -> u32 {
    let mut b = [0u8; 4];
    let _ = getrandom::fill(&mut b);
    u32::from_le_bytes(b)
}
