# cal42-core

Portable calendar engine for CAL42 on Windows, Linux, Android and the web. The Mac and iOS apps keep their Swift
model (`Sources/CAL42/CalModel.swift`, `CalInterchange.swift`, `CalSync.swift`; `ios/OFF42/Views/Suite/CalModel.swift`,
`CalQuickAdd.swift`); this crate implements the same behaviour in Rust and reads and writes the same
`calendar.json` and `subscriptions.json`. The UI (egui/Win32, Android through UniFFI, web through wasm) is built on top
of it; this crate has no UI and no localized strings.

## Time model

All times are `i64`:

* **wall clock** — seconds since `1970-01-01T00:00:00` of a clock on the wall, without a zone (`Event::start`,
  `Event::end`, `exdates`, `rdates`, `recurrence_id`, `Occurrence::start_local`/`end_local`). The zone is
  `Event::time_zone`: an IANA name, `"UTC"`, a fixed offset `"+05:30"`, or `""` for floating times (shown in the
  viewer's zone). All-day events run from midnight of the first day to midnight after the last (end exclusive) and
  have `time_zone == ""`.
* **UTC** — Unix seconds (`*_utc`).

Helpers in `time`: `wall_clock`, `format_wall`, `parse_wall`, `local_to_utc`, `utc_to_local`, `day_range`,
`days_range`, `canonical_time_zone`, `is_valid_time_zone`, `windows_zone_to_iana`, `system_time_zone`,
`all_time_zones`, `Day`, `Weekday`, `WeekStart`, `TimeRange`.

## Modules

| Module | Contents |
|---|---|
| `model` | Plain data: `Calendar`, `CalendarKind`, `SubscriptionInfo`, `Event`, `Attendee`, `Occurrence`, `ImportReport`, `RefreshReport` |
| `time` | Days, weekdays, wall clock, zones (chrono-tz IANA data, Windows zone names, vendor-prefixed TZIDs, fixed offsets) |
| `ics` | RFC 5545 import (`parse_ics` → `IcsCalendar`) and export (`export_ics`) |
| `rrule` | `RRule`, `Frequency`, `ByDay`; expansion `occurrences`, `occurrences_with_overrides`, `first_starts`; `MAX_OCCURRENCES` |
| `store` | `CalendarStore`, `StoreOptions`, `StoreSnapshot`, `BUILT_IN_CALENDARS`, `color_for_name`, `month_range`, `week_range` |
| `subscription` | `normalize_subscription_url`, `FetchRequest`, `FetchResponse`, `decode_body`, `MAX_FEED_BYTES`, `fetch` (feature `net`) |
| `layout` | `month_grid`, `week_days`, `day_layout` → `LayoutItem`, `all_day_banners` → `AllDayBanner` |
| `quickadd` | `parse_quick_add` → `QuickAdd` (English and Russian phrases, port of the Mac/iOS parser) |
| `call` | COM42 call links: `call_link_in`, `com42_room`, `call_targets`, `new_call_link`, `compose_notes`, `split_notes` → `SplitNotes` |
| `clock` | `Clock` trait, `SystemClock`, `FixedClock` (inject the time for DTSTAMP, refresh due times and tests) |

Crate root: `Error` (`Io`, `Json`, `NotFound`, `Invalid`, `Network`, `ReadOnly`), `Result`, `new_uid()` (random
UUID-form UID from `getrandom`; Web Crypto on wasm).

## Public API for bindings

### `CalendarStore`

Opening: `open(dir)`, `open_with(dir, StoreOptions { local_time_zone }, Arc<dyn Clock>)`,
`in_memory(options, clock)`, `from_snapshot(json, options, clock)`; `snapshot() -> StoreSnapshot`,
`snapshot_json() -> String`, `dir()`, `local_time_zone()`, `set_local_time_zone(tz)`, `now_utc()`.

Calendars: `calendars()`, `calendar(id)`, `default_calendar_id()`, `add_calendar(name, color)`,
`update_calendar(&Calendar)`, `set_calendar_visible(id, bool)`, `remove_calendar(id) -> u32` (removed events).

Events: `events()`, `events_in_calendar(id)`, `event(id)`, `add_event(&Event)`, `update_event(&Event)`,
`delete_event(id)`, `move_event(id, new_start)`, `resize_event(id, new_end)`, `move_event_to_calendar(id, cal)`,
`search(query)`.

Repeating events: `delete_occurrence(event_id, recurrence_id)` ("this event only": EXDATE),
`update_occurrence(event_id, recurrence_id, &Event)` (changed instance with RECURRENCE-ID),
`split_series(event_id, recurrence_id) -> Event` ("this and following": ends the series with UNTIL or a reduced
COUNT and returns the new series).

Queries: `occurrences_in_range(start_utc, end_utc, display_tz, only_visible)`, `occurrences_on_day(day, tz)`,
`occurrences_in_week(day, week_start, tz)`, `occurrences_in_month(year, month, week_start, tz)` (whole grid),
`conflicts(start_utc, end_utc, tz, excluding_event_id)`. Occurrences carry the calendar colour.

Interchange: `import_ics(text, Option<calendar_id>) -> ImportReport`, `export_calendar_ics(id)`, `export_all_ics()`,
`export_event_ics(id)` (a series with its changed instances).

Subscriptions: `add_subscription(url, name, color, refresh_minutes)`, `subscription_request(id) -> FetchRequest`,
`apply_subscription_response(id, &FetchResponse) -> RefreshReport`, `subscriptions_due() -> Vec<String>`; with `net`:
`refresh_subscription(id)`, `refresh_due_subscriptions()`.

Undo: `undo()`, `redo()`, `can_undo()`, `can_redo()` (100 steps; covers calendar and event edits and imports, not
subscription refreshes).

### Free functions

`parse_ics(&str) -> IcsCalendar`, `export_ics(&[Event], calendar_name, now_utc) -> String`,
`RRule::parse`, `RRule::to_rrule_string`, `RRule::is_fully_supported`,
`occurrences(&Event, start_utc, end_utc, display_tz)`, `occurrences_with_overrides(&Event, &[Event], …)`,
`month_grid(year, month, WeekStart, six_rows) -> Vec<Vec<Day>>`, `week_days(Day, WeekStart)`,
`day_layout(&[Occurrence], Day, min_minutes) -> Vec<LayoutItem>`,
`all_day_banners(&[Occurrence], first_day, days, include_multi_day_timed) -> Vec<AllDayBanner>`,
`parse_quick_add(text, now_wall) -> Option<QuickAdd>`, `normalize_subscription_url(url)`, `fetch(&FetchRequest)`.

All model types derive `serde` (`Serialize`/`Deserialize`), `Clone`, `PartialEq`; fields are `String`, `Vec`, `i64`,
`u32`, `bool`, `Option` and the plain enums `CalendarKind`, `Weekday`, `WeekStart`, `Frequency`.

## Stored files

In the store folder (the Mac uses `~/Library/Application Support/CAL42`; pick the platform's app-data folder):

* `calendar.json` — array of events in the Swift form (`id`, `title`, `startDate`/`endDate` as seconds since
  2001-01-01 UTC, `location`, `notes`, `callURL`, `calendarName`, `repeatRule`/`reminder` with the Swift raw values,
  `attendees` as `"Name <email>"`, `externalSource`, `allDay`, `rrule`, `exceptionDates`, `timeZone`, `extraAlarms`)
  plus an `x42` object with the full model (UID, wall-clock times, RDATE, RECURRENCE-ID, status, categories,
  organizer, attendee roles, sequence, timestamps). The Swift apps ignore `x42`; this crate prefers it and otherwise
  derives the model from the Swift keys. Unknown keys (`ekIdentifier`, `systemCalendarID`) are kept. Floating and
  all-day times are converted with `StoreOptions::local_time_zone` because the Swift dates are instants.
* `calendars.json` — calendars (`id`, `name`, `color`, `kind`, `visible`, `subscription` with `url`,
  `refresh_minutes`, `etag`, `last_modified`, `last_fetched_utc`, `last_error`). New in this crate; a folder without
  it starts with the built-in calendars Work, Meetings, Personal, Family (ids = names, Mac colours) plus any calendar
  name found in `calendar.json`.
* `subscriptions.json` — the subscribed addresses as a JSON array of strings (the Swift form).

Every write goes to a temporary file in the same folder, is flushed, then renamed over the target.

## Feature flags

* `net` (default) — `subscription::fetch`, `CalendarStore::refresh_subscription`, `refresh_due_subscriptions`, using
  ureq 3 with rustls on the *ring* provider and the webpki root store (no aws-lc-rs, so no cmake/C toolchain beyond
  what ring needs). 30 s timeout, redirects followed, feeds up to 32 MiB, `If-None-Match`/`If-Modified-Since`.
* Without `net` (`--no-default-features`), the crate builds for `wasm32-unknown-unknown`; the platform fetches the
  `FetchRequest` itself and passes the response to `apply_subscription_response`. On wasm there is no file system:
  use `in_memory`/`from_snapshot`/`snapshot_json`.

## iCalendar coverage

Import: folded lines (CRLF or LF), TEXT escaping, quoted parameters, `VEVENT` with `VALARM` (relative, `RELATED=END`
and absolute triggers → minutes before start), `VTIMEZONE`, `DTSTART`/`DTEND`/`DURATION`, `DATE` and `DATE-TIME`,
UTC `Z`, `TZID` (IANA, Windows names, `/mozilla.org/…/Europe/Berlin`-style prefixes, `X-LIC-LOCATION`, otherwise the
`VTIMEZONE`'s standard offset as a fixed zone), floating times (placed in `X-WR-TIMEZONE` when the file has one),
`RRULE`, `EXDATE`, `RDATE` (`PERIOD` values use their start), `RECURRENCE-ID`, `STATUS`, `CATEGORIES`, `ORGANIZER`,
`ATTENDEE` (CN, ROLE, PARTSTAT, RSVP), `UID` (a stable one is derived when missing), `SEQUENCE`, `CREATED`,
`LAST-MODIFIED`, `URL`, `X-WR-CALNAME`, `X-OFF42-CALENDAR`, `X-OFF42-ATTENDEE`. A COM42 link in the description
becomes the URL when the event has none.

Export: `VERSION:2.0`, `PRODID:-//OFF42//CAL42 1.0//EN`, `METHOD:PUBLISH`, a `VTIMEZONE` (STANDARD/DAYLIGHT with
yearly rules computed from the IANA data for the first year used) per IANA zone, `DTSTAMP` from the caller's clock,
`UNTIL` rewritten in UTC for zoned events and as a date for all-day ones, fixed-offset events in UTC, lines folded at
75 octets on UTF-8 boundaries, CRLF.

Recurrence: `FREQ` DAILY/WEEKLY/MONTHLY/YEARLY with `INTERVAL`, `COUNT`, `UNTIL` (date, local or UTC), `BYDAY`
(ordinals relative to the month, or to the year for YEARLY without BYMONTH), `BYMONTHDAY` (negative too),
`BYMONTH`, `BYSETPOS`, `WKST`; DTSTART is always the first instance. Instances keep the wall-clock time in the event's
zone across DST (a time skipped by a DST change moves forward; a repeated time takes the first instant). Changed
instances with `STATUS:CANCELLED` remove the instance. Views far from a series' start skip ahead instead of walking
from the start.

## Limits

* No CalDAV, Google or Exchange accounts. The Mac and iOS apps reach those through EventKit (`CalSync.swift`:
  two-way sync with the system calendars); Windows, Linux, Android and the web have no equivalent here — only local
  calendars, `.ics` import/export and read-only webcal/https subscriptions. Android's `CalendarContract` provider is
  not used.
* No notifications: alarms are stored (minutes before start) and exported; scheduling them is the app's job.
* Not expanded (kept, written back on export): `BYYEARDAY`, `BYWEEKNO`, `BYHOUR`, `BYMINUTE`, `BYSECOND`, and the
  HOURLY/MINUTELY/SECONDLY frequencies (such events show once). `RANGE=THISANDFUTURE` on RECURRENCE-ID is treated as
  a single instance. `VTODO`, `VJOURNAL`, `VFREEBUSY` are skipped (counted in import warnings). `ATTACH`, `GEO`,
  `TRANSP`, `CLASS`, `PRIORITY`, `RESOURCES` and `X-` properties other than OFF42's are not kept.
* A zone known only from a file's `VTIMEZONE` (not IANA/Windows) becomes its fixed standard offset; its DST rules are
  not applied. Fixed-offset events are exported in UTC.
* One expansion returns at most `MAX_OCCURRENCES` (10 000) instances and examines at most 200 000 repeat periods.
* `system_time_zone()` reads `TZ` and `/etc/localtime`; Windows and browsers must pass their zone
  (`windows_zone_to_iana` maps the common Windows names).
* Events imported into the Mac's `calendar.json` from a subscription by older Mac builds (`externalSource:
  "ics-url"` in a local calendar) stay in that local calendar; the subscription itself becomes a subscription calendar
  whose events are refreshed separately.
* Subscription calendars are read-only; editing their events returns `Error::ReadOnly`.

## Tests

`cargo test -p cal42-core` — unit tests per module (zones and DST, RRULE parsing and RFC 5545 examples, EXDATE/RDATE/
overrides, all-day and floating events, safety limits, an Outlook-style file with Windows zones, folding and round
trip, Mac `calendar.json` compatibility, quick add in English and Russian, lanes and banners, COM42 links) and
integration tests (`tests/store.rs`: persistence, Mac files, edits, occurrence edits, series split, import merge,
export, visibility, undo; `tests/subscription_http.rs`: a local HTTP server serving 200/304/500 with ETags). Tests
use `FixedClock` and fixed dates; none depend on today's date.
