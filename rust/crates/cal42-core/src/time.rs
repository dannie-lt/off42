//! Days, weekdays, wall-clock numbers and time zones (IANA via chrono-tz, Windows zone names, fixed offsets).

use chrono::{
    Datelike, Duration, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, Offset, TimeZone,
};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

pub(crate) const DAY_SECS: i64 = 86_400;

/// A day of the week. Serialized as the RFC 5545 code (`"MO"`, …).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Weekday {
    #[serde(rename = "MO")]
    Monday,
    #[serde(rename = "TU")]
    Tuesday,
    #[serde(rename = "WE")]
    Wednesday,
    #[serde(rename = "TH")]
    Thursday,
    #[serde(rename = "FR")]
    Friday,
    #[serde(rename = "SA")]
    Saturday,
    #[serde(rename = "SU")]
    Sunday,
}

impl Weekday {
    pub const ALL: [Weekday; 7] = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ];

    /// Monday = 0 … Sunday = 6.
    pub fn index_from_monday(self) -> u32 {
        self as u32
    }

    pub fn from_index_from_monday(i: u32) -> Weekday {
        Self::ALL[(i % 7) as usize]
    }

    /// `"MO"`, `"TU"`, … as in RRULE.
    pub fn code(self) -> &'static str {
        ["MO", "TU", "WE", "TH", "FR", "SA", "SU"][self as usize]
    }

    pub fn from_code(s: &str) -> Option<Weekday> {
        let u = s.trim().to_ascii_uppercase();
        Self::ALL.iter().copied().find(|w| w.code() == u)
    }

    pub(crate) fn from_chrono(w: chrono::Weekday) -> Weekday {
        Self::from_index_from_monday(w.num_days_from_monday())
    }
}

/// First day of the week in week and month views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum WeekStart {
    #[default]
    Monday,
    Sunday,
    Saturday,
}

impl WeekStart {
    pub fn weekday(self) -> Weekday {
        match self {
            WeekStart::Monday => Weekday::Monday,
            WeekStart::Sunday => Weekday::Sunday,
            WeekStart::Saturday => Weekday::Saturday,
        }
    }
}

/// A calendar date (proleptic Gregorian). The UI localizes names; the engine only returns dates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Day {
    pub year: i32,
    /// 1–12.
    pub month: u32,
    /// 1–31.
    pub day: u32,
}

impl Day {
    /// `None` for an impossible date.
    pub fn new(year: i32, month: u32, day: u32) -> Option<Day> {
        NaiveDate::from_ymd_opt(year, month, day).map(Day::from_naive)
    }

    pub(crate) fn from_naive(d: NaiveDate) -> Day {
        Day {
            year: d.year(),
            month: d.month(),
            day: d.day(),
        }
    }

    pub(crate) fn naive(self) -> NaiveDate {
        NaiveDate::from_ymd_opt(self.year, self.month, self.day)
            .or_else(|| NaiveDate::from_ymd_opt(self.year, self.month, 1))
            .unwrap_or(NaiveDate::MIN)
    }

    /// The day a wall-clock number falls on.
    pub fn from_wall(wall: i64) -> Day {
        Day::from_naive(naive_from_wall(wall).date())
    }

    /// Wall-clock midnight at the start of the day.
    pub fn midnight(self) -> i64 {
        wall_from_naive(self.naive().and_time(NaiveTime::MIN))
    }

    /// Wall clock at `hour:minute` of this day.
    pub fn at(self, hour: u32, minute: u32) -> i64 {
        self.midnight() + i64::from(hour) * 3600 + i64::from(minute) * 60
    }

    pub fn add_days(self, n: i64) -> Day {
        Day::from_naive(self.naive() + Duration::days(n))
    }

    /// Days from `self` to `other` (negative when `other` is earlier).
    pub fn days_until(self, other: Day) -> i64 {
        (other.naive() - self.naive()).num_days()
    }

    pub fn weekday(self) -> Weekday {
        Weekday::from_chrono(self.naive().weekday())
    }

    /// ISO 8601 week number (1–53).
    pub fn iso_week(self) -> u32 {
        self.naive().iso_week().week()
    }

    pub fn days_in_month(year: i32, month: u32) -> u32 {
        days_in_month(year, month)
    }

    /// The first day of the week containing this day.
    pub fn start_of_week(self, week_start: WeekStart) -> Day {
        let back =
            (7 + self.weekday().index_from_monday() - week_start.weekday().index_from_monday()) % 7;
        self.add_days(-(back as i64))
    }

    /// `"2026-12-20"`.
    pub fn iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// Parses `"2026-12-20"` or `"20261220"`.
    pub fn parse(s: &str) -> Option<Day> {
        let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.len() != 8 {
            return None;
        }
        Day::new(
            digits[0..4].parse().ok()?,
            digits[4..6].parse().ok()?,
            digits[6..8].parse().ok()?,
        )
    }
}

/// A span of real time: `[start_utc, end_utc)` in Unix seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeRange {
    pub start_utc: i64,
    pub end_utc: i64,
}

pub(crate) fn days_in_month(year: i32, month: u32) -> u32 {
    let (ny, nm) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    match (
        NaiveDate::from_ymd_opt(ny, nm, 1),
        NaiveDate::from_ymd_opt(year, month, 1),
    ) {
        (Some(a), Some(b)) => (a - b).num_days() as u32,
        _ => 30,
    }
}

// MARK: wall clock

pub(crate) fn naive_from_wall(wall: i64) -> NaiveDateTime {
    chrono::DateTime::from_timestamp(wall, 0)
        .map(|d| d.naive_utc())
        .unwrap_or_default()
}

pub(crate) fn wall_from_naive(n: NaiveDateTime) -> i64 {
    n.and_utc().timestamp()
}

/// Wall-clock number for a date and time (`None` for an impossible date or time).
pub fn wall_clock(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> Option<i64> {
    let d = NaiveDate::from_ymd_opt(year, month, day)?;
    let t = NaiveTime::from_hms_opt(hour, minute, second)?;
    Some(wall_from_naive(d.and_time(t)))
}

/// `"2026-12-20T13:30:00"`.
pub fn format_wall(wall: i64) -> String {
    naive_from_wall(wall)
        .format("%Y-%m-%dT%H:%M:%S")
        .to_string()
}

/// Parses `"2026-12-20T13:30:00"`, `"2026-12-20T13:30"`, `"2026-12-20 13:30"` or a date (midnight).
pub fn parse_wall(s: &str) -> Option<i64> {
    let s = s.trim();
    for f in [
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(n) = NaiveDateTime::parse_from_str(s, f) {
            return Some(wall_from_naive(n));
        }
    }
    Day::parse(s).filter(|_| s.len() <= 10).map(Day::midnight)
}

/// Seconds after midnight of a wall-clock number.
pub(crate) fn seconds_of_day(wall: i64) -> i64 {
    wall.rem_euclid(DAY_SECS)
}

// MARK: zones

/// A resolved time zone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Zone {
    /// No zone: the viewer's zone.
    Floating,
    Utc,
    Named(Tz),
    Fixed(i32),
}

impl Zone {
    /// The name stored in `Event::time_zone`.
    pub(crate) fn name(self) -> String {
        match self {
            Zone::Floating => String::new(),
            Zone::Utc => "UTC".into(),
            Zone::Named(tz) => tz.name().to_string(),
            Zone::Fixed(secs) => offset_string(secs, true),
        }
    }

    /// Replaces a floating zone with the viewer's.
    pub(crate) fn or(self, display: Zone) -> Zone {
        if self == Zone::Floating {
            if display == Zone::Floating {
                Zone::Utc
            } else {
                display
            }
        } else {
            self
        }
    }

    /// Wall clock → instant. A time skipped by a DST change moves forward by the gap; a repeated time takes the
    /// first of the two instants (RFC 5545 §3.3.5).
    pub(crate) fn to_utc(self, wall: i64, display: Zone) -> i64 {
        match self.or(display) {
            Zone::Floating | Zone::Utc => wall,
            Zone::Fixed(off) => wall - i64::from(off),
            Zone::Named(tz) => {
                let n = naive_from_wall(wall);
                match tz.from_local_datetime(&n) {
                    LocalResult::Single(d) => d.timestamp(),
                    LocalResult::Ambiguous(a, b) => a.timestamp().min(b.timestamp()),
                    LocalResult::None => {
                        // In a gap: interpret with the offset in force before the gap.
                        let before = tz
                            .offset_from_utc_datetime(&(n - Duration::hours(3)))
                            .fix()
                            .local_minus_utc();
                        wall - i64::from(before)
                    }
                }
            }
        }
    }

    /// Instant → wall clock.
    pub(crate) fn wall_at(self, utc: i64, display: Zone) -> i64 {
        match self.or(display) {
            Zone::Floating | Zone::Utc => utc,
            Zone::Fixed(off) => utc + i64::from(off),
            Zone::Named(tz) => {
                let d = chrono::DateTime::from_timestamp(utc, 0).unwrap_or_default();
                utc + i64::from(
                    tz.offset_from_utc_datetime(&d.naive_utc())
                        .fix()
                        .local_minus_utc(),
                )
            }
        }
    }

    /// UTC offset in seconds at an instant.
    pub(crate) fn offset_at(self, utc: i64) -> i32 {
        (self.wall_at(utc, Zone::Utc) - utc) as i32
    }
}

pub(crate) fn offset_string(secs: i32, colon: bool) -> String {
    let sign = if secs < 0 { '-' } else { '+' };
    let a = secs.unsigned_abs();
    let (h, m, s) = (a / 3600, (a % 3600) / 60, a % 60);
    match (colon, s) {
        (true, 0) => format!("{sign}{h:02}:{m:02}"),
        (true, _) => format!("{sign}{h:02}:{m:02}:{s:02}"),
        (false, 0) => format!("{sign}{h:02}{m:02}"),
        (false, _) => format!("{sign}{h:02}{m:02}{s:02}"),
    }
}

/// `"+0530"`, `"-08:00"`, `"+01"`, `"UTC+3"` → seconds east of UTC.
pub(crate) fn parse_offset(s: &str) -> Option<i32> {
    let mut t = s.trim();
    for p in ["UTC", "GMT"] {
        if t.len() > 3 && t[..3].eq_ignore_ascii_case(p) {
            t = &t[3..];
        }
    }
    let (sign, rest) = match t.as_bytes().first()? {
        b'+' => (1, &t[1..]),
        b'-' => (-1, &t[1..]),
        _ => return None,
    };
    let digits: String = rest.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() != rest.chars().filter(|c| *c != ':').count() {
        return None;
    }
    let (h, m, sec) = match (digits.len(), rest.contains(':')) {
        (1 | 2, _) => (digits.parse::<i32>().ok()?, 0, 0),
        (3, false) => (digits[..1].parse().ok()?, digits[1..].parse().ok()?, 0),
        (4, _) => (digits[..2].parse().ok()?, digits[2..].parse().ok()?, 0),
        (6, _) => (
            digits[..2].parse().ok()?,
            digits[2..4].parse().ok()?,
            digits[4..].parse().ok()?,
        ),
        _ => return None,
    };
    if h > 18 || m > 59 || sec > 59 {
        return None;
    }
    Some(sign * (h * 3600 + m * 60 + sec))
}

/// Resolves a zone name: `""` (floating), `"UTC"`/`"Z"`/`"GMT"`, an IANA name (also inside vendor prefixes such as
/// `/mozilla.org/20050126_1/Europe/Berlin`), a Windows zone name (`"W. Europe Standard Time"`) or a fixed offset
/// (`"+05:30"`, `"UTC+3"`).
pub(crate) fn resolve_zone(name: &str) -> Option<Zone> {
    let n = name.trim().trim_matches('"').trim();
    if n.is_empty() {
        return Some(Zone::Floating);
    }
    let up = n.to_ascii_uppercase();
    if matches!(
        up.as_str(),
        "UTC"
            | "Z"
            | "GMT"
            | "ETC/UTC"
            | "ETC/GMT"
            | "UT"
            | "ZULU"
            | "UNIVERSAL"
            | "COORDINATED UNIVERSAL TIME"
    ) {
        return Some(Zone::Utc);
    }
    if let Ok(tz) = n.parse::<Tz>() {
        return Some(if tz == Tz::UTC {
            Zone::Utc
        } else {
            Zone::Named(tz)
        });
    }
    if let Some(iana) = windows_zone_to_iana(n) {
        return iana.parse::<Tz>().ok().map(Zone::Named);
    }
    if let Some(off) = parse_offset(n) {
        return Some(if off == 0 {
            Zone::Utc
        } else {
            Zone::Fixed(off)
        });
    }
    // Vendor prefixes ("/mozilla.org/20050126_1/Europe/Berlin", "/softwarestudio.org/Olson_20011030_5/America/…").
    let parts: Vec<&str> = n.split('/').filter(|p| !p.is_empty()).collect();
    for k in (2..=3).rev() {
        if parts.len() >= k {
            if let Ok(tz) = parts[parts.len() - k..].join("/").parse::<Tz>() {
                return Some(Zone::Named(tz));
            }
        }
    }
    // Case-insensitive IANA match.
    chrono_tz::TZ_VARIANTS
        .iter()
        .find(|tz| tz.name().eq_ignore_ascii_case(n))
        .map(|tz| Zone::Named(*tz))
}

/// The stored form of a zone name (`"Europe/Berlin"` for `"W. Europe Standard Time"`), or `None` when unknown.
pub fn canonical_time_zone(name: &str) -> Option<String> {
    resolve_zone(name).map(Zone::name)
}

/// True for names [`canonical_time_zone`] understands.
pub fn is_valid_time_zone(name: &str) -> bool {
    resolve_zone(name).is_some()
}

/// Wall clock in `tz` → Unix seconds. Floating (`""`) times use `display_tz`.
pub fn local_to_utc(wall: i64, tz: &str, display_tz: &str) -> i64 {
    let display = resolve_zone(display_tz).unwrap_or(Zone::Utc);
    resolve_zone(tz)
        .unwrap_or(Zone::Floating)
        .to_utc(wall, display)
}

/// Unix seconds → wall clock in `tz` (`""` or an unknown name is taken as UTC).
pub fn utc_to_local(utc: i64, tz: &str) -> i64 {
    resolve_zone(tz)
        .unwrap_or(Zone::Utc)
        .wall_at(utc, Zone::Utc)
}

/// The UTC span of a day in a zone (23 or 25 hours on DST days).
pub fn day_range(day: Day, tz: &str) -> TimeRange {
    days_range(day, 1, tz)
}

/// The UTC span of `count` consecutive days starting at `first`.
pub fn days_range(first: Day, count: u32, tz: &str) -> TimeRange {
    TimeRange {
        start_utc: local_to_utc(first.midnight(), "", tz),
        end_utc: local_to_utc(first.add_days(i64::from(count)).midnight(), "", tz),
    }
}

/// Every IANA zone name chrono-tz knows (for zone pickers).
pub fn all_time_zones() -> Vec<String> {
    chrono_tz::TZ_VARIANTS
        .iter()
        .map(|t| t.name().to_string())
        .collect()
}

/// The zone of this computer: `TZ`, then the `/etc/localtime` link (Linux, macOS), else `"UTC"`.
/// Windows and browsers should pass their own zone (`Intl.DateTimeFormat().resolvedOptions().timeZone`, the
/// Windows zone name mapped with [`windows_zone_to_iana`]).
pub fn system_time_zone() -> String {
    if let Ok(tz) = std::env::var("TZ") {
        let t = tz.trim_start_matches(':');
        if let Some(name) = canonical_time_zone(t).filter(|n| !n.is_empty()) {
            return name;
        }
    }
    #[cfg(unix)]
    if let Ok(target) = std::fs::read_link("/etc/localtime") {
        let s = target.to_string_lossy();
        if let Some(i) = s.find("zoneinfo/") {
            if let Some(name) = canonical_time_zone(&s[i + 9..]) {
                return name;
            }
        }
    }
    "UTC".into()
}

/// Windows zone name (as Outlook and Exchange write TZID) → IANA name, for common zones (CLDR primary mapping).
pub fn windows_zone_to_iana(name: &str) -> Option<&'static str> {
    const MAP: &[(&str, &str)] = &[
        ("Dateline Standard Time", "Etc/GMT+12"),
        ("UTC-11", "Etc/GMT+11"),
        ("Hawaiian Standard Time", "Pacific/Honolulu"),
        ("Alaskan Standard Time", "America/Anchorage"),
        ("Pacific Standard Time", "America/Los_Angeles"),
        ("Pacific Standard Time (Mexico)", "America/Tijuana"),
        ("US Mountain Standard Time", "America/Phoenix"),
        ("Mountain Standard Time", "America/Denver"),
        ("Mountain Standard Time (Mexico)", "America/Mazatlan"),
        ("Central America Standard Time", "America/Guatemala"),
        ("Central Standard Time", "America/Chicago"),
        ("Central Standard Time (Mexico)", "America/Mexico_City"),
        ("Canada Central Standard Time", "America/Regina"),
        ("SA Pacific Standard Time", "America/Bogota"),
        ("Eastern Standard Time", "America/New_York"),
        ("Eastern Standard Time (Mexico)", "America/Cancun"),
        ("US Eastern Standard Time", "America/Indianapolis"),
        ("Venezuela Standard Time", "America/Caracas"),
        ("Atlantic Standard Time", "America/Halifax"),
        ("SA Western Standard Time", "America/La_Paz"),
        ("Pacific SA Standard Time", "America/Santiago"),
        ("Newfoundland Standard Time", "America/St_Johns"),
        ("E. South America Standard Time", "America/Sao_Paulo"),
        ("Argentina Standard Time", "America/Buenos_Aires"),
        ("SA Eastern Standard Time", "America/Cayenne"),
        ("Greenland Standard Time", "America/Godthab"),
        ("Montevideo Standard Time", "America/Montevideo"),
        ("UTC-02", "Etc/GMT+2"),
        ("Azores Standard Time", "Atlantic/Azores"),
        ("Cape Verde Standard Time", "Atlantic/Cape_Verde"),
        ("UTC", "Etc/UTC"),
        ("Coordinated Universal Time", "Etc/UTC"),
        ("GMT Standard Time", "Europe/London"),
        ("Greenwich Standard Time", "Atlantic/Reykjavik"),
        ("Morocco Standard Time", "Africa/Casablanca"),
        ("W. Europe Standard Time", "Europe/Berlin"),
        ("Central Europe Standard Time", "Europe/Budapest"),
        ("Romance Standard Time", "Europe/Paris"),
        ("Central European Standard Time", "Europe/Warsaw"),
        ("W. Central Africa Standard Time", "Africa/Lagos"),
        ("GTB Standard Time", "Europe/Bucharest"),
        ("Middle East Standard Time", "Asia/Beirut"),
        ("Egypt Standard Time", "Africa/Cairo"),
        ("E. Europe Standard Time", "Europe/Chisinau"),
        ("South Africa Standard Time", "Africa/Johannesburg"),
        ("FLE Standard Time", "Europe/Kiev"),
        ("Israel Standard Time", "Asia/Jerusalem"),
        ("Kaliningrad Standard Time", "Europe/Kaliningrad"),
        ("Jordan Standard Time", "Asia/Amman"),
        ("Arabic Standard Time", "Asia/Baghdad"),
        ("Turkey Standard Time", "Europe/Istanbul"),
        ("Arab Standard Time", "Asia/Riyadh"),
        ("Belarus Standard Time", "Europe/Minsk"),
        ("Russian Standard Time", "Europe/Moscow"),
        ("E. Africa Standard Time", "Africa/Nairobi"),
        ("Iran Standard Time", "Asia/Tehran"),
        ("Arabian Standard Time", "Asia/Dubai"),
        ("Azerbaijan Standard Time", "Asia/Baku"),
        ("Georgian Standard Time", "Asia/Tbilisi"),
        ("Caucasus Standard Time", "Asia/Yerevan"),
        ("Afghanistan Standard Time", "Asia/Kabul"),
        ("West Asia Standard Time", "Asia/Tashkent"),
        ("Ekaterinburg Standard Time", "Asia/Yekaterinburg"),
        ("Pakistan Standard Time", "Asia/Karachi"),
        ("India Standard Time", "Asia/Kolkata"),
        ("Sri Lanka Standard Time", "Asia/Colombo"),
        ("Nepal Standard Time", "Asia/Katmandu"),
        ("Central Asia Standard Time", "Asia/Almaty"),
        ("Bangladesh Standard Time", "Asia/Dhaka"),
        ("Myanmar Standard Time", "Asia/Rangoon"),
        ("SE Asia Standard Time", "Asia/Bangkok"),
        ("N. Central Asia Standard Time", "Asia/Novosibirsk"),
        ("China Standard Time", "Asia/Shanghai"),
        ("North Asia Standard Time", "Asia/Krasnoyarsk"),
        ("Singapore Standard Time", "Asia/Singapore"),
        ("W. Australia Standard Time", "Australia/Perth"),
        ("Taipei Standard Time", "Asia/Taipei"),
        ("Ulaanbaatar Standard Time", "Asia/Ulaanbaatar"),
        ("Tokyo Standard Time", "Asia/Tokyo"),
        ("Korea Standard Time", "Asia/Seoul"),
        ("Cen. Australia Standard Time", "Australia/Adelaide"),
        ("AUS Central Standard Time", "Australia/Darwin"),
        ("E. Australia Standard Time", "Australia/Brisbane"),
        ("AUS Eastern Standard Time", "Australia/Sydney"),
        ("West Pacific Standard Time", "Pacific/Port_Moresby"),
        ("Tasmania Standard Time", "Australia/Hobart"),
        ("Vladivostok Standard Time", "Asia/Vladivostok"),
        ("Magadan Standard Time", "Asia/Magadan"),
        ("Central Pacific Standard Time", "Pacific/Guadalcanal"),
        ("New Zealand Standard Time", "Pacific/Auckland"),
        ("UTC+12", "Etc/GMT-12"),
        ("Fiji Standard Time", "Pacific/Fiji"),
        ("Tonga Standard Time", "Pacific/Tongatapu"),
        ("Samoa Standard Time", "Pacific/Apia"),
        ("Line Islands Standard Time", "Pacific/Kiritimati"),
    ];
    let n = name.trim();
    MAP.iter()
        .find(|(w, _)| w.eq_ignore_ascii_case(n))
        .map(|(_, i)| *i)
}

#[cfg(test)]
pub(crate) fn hms(wall: i64) -> (u32, u32, u32) {
    use chrono::Timelike;
    let t = naive_from_wall(wall).time();
    (t.hour(), t.minute(), t.second())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wall_clock_round_trip() {
        let w = wall_clock(2026, 3, 29, 2, 30, 0).unwrap();
        assert_eq!(format_wall(w), "2026-03-29T02:30:00");
        assert_eq!(parse_wall("2026-03-29T02:30:00"), Some(w));
        assert_eq!(
            parse_wall("2026-03-29"),
            Some(Day::new(2026, 3, 29).unwrap().midnight())
        );
        assert_eq!(Day::from_wall(w), Day::new(2026, 3, 29).unwrap());
    }

    #[test]
    fn zones_resolve() {
        assert_eq!(
            canonical_time_zone("W. Europe Standard Time").unwrap(),
            "Europe/Berlin"
        );
        assert_eq!(
            canonical_time_zone("/mozilla.org/20050126_1/Europe/Vilnius").unwrap(),
            "Europe/Vilnius"
        );
        assert_eq!(
            canonical_time_zone("europe/vilnius").unwrap(),
            "Europe/Vilnius"
        );
        assert_eq!(canonical_time_zone("Z").unwrap(), "UTC");
        assert_eq!(canonical_time_zone("+05:30").unwrap(), "+05:30");
        assert_eq!(canonical_time_zone("UTC+3").unwrap(), "+03:00");
        assert_eq!(canonical_time_zone("").unwrap(), "");
        assert!(canonical_time_zone("Nowhere/Atlantis").is_none());
    }

    #[test]
    fn dst_gap_and_overlap() {
        // Europe/Vilnius: 2026-03-29 03:00 → 04:00 (gap), 2026-10-25 04:00 → 03:00 (repeat).
        let gap = wall_clock(2026, 3, 29, 3, 30, 0).unwrap();
        let utc = local_to_utc(gap, "Europe/Vilnius", "UTC");
        assert_eq!(
            utc_to_local(utc, "Europe/Vilnius"),
            wall_clock(2026, 3, 29, 4, 30, 0).unwrap()
        );
        let rep = wall_clock(2026, 10, 25, 3, 30, 0).unwrap();
        let utc = local_to_utc(rep, "Europe/Vilnius", "UTC");
        assert_eq!(utc, wall_clock(2026, 10, 25, 0, 30, 0).unwrap()); // first one, +03:00
        let r = day_range(Day::new(2026, 3, 29).unwrap(), "Europe/Vilnius");
        assert_eq!(r.end_utc - r.start_utc, 23 * 3600);
    }

    #[test]
    fn week_start() {
        let d = Day::new(2026, 12, 20).unwrap(); // Sunday
        assert_eq!(d.weekday(), Weekday::Sunday);
        assert_eq!(
            d.start_of_week(WeekStart::Monday),
            Day::new(2026, 12, 14).unwrap()
        );
        assert_eq!(d.start_of_week(WeekStart::Sunday), d);
        assert_eq!(Day::days_in_month(2028, 2), 29);
    }
}
