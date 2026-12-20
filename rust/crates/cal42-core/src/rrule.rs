//! RFC 5545 repeat rules (`RRULE`) and expansion of events into concrete instances.
//!
//! Supported: `FREQ` = `DAILY`/`WEEKLY`/`MONTHLY`/`YEARLY`, `INTERVAL`, `COUNT`, `UNTIL` (date, local or UTC),
//! `BYDAY` (with ordinals such as `2MO`, `-1FR`), `BYMONTHDAY` (also negative), `BYMONTH`, `BYSETPOS`, `WKST`;
//! plus `EXDATE`, `RDATE` and changed instances (`RECURRENCE-ID`). Other parts (`BYYEARDAY`, `BYWEEKNO`, `BYHOUR`,
//! `BYMINUTE`, `BYSECOND`) and the sub-daily frequencies are kept in [`RRule::unsupported`] and written back on export,
//! but do not shape the expansion: an event with `FREQ=HOURLY` is shown once.
//!
//! Instances keep the wall-clock time of the first one in the event's time zone, so a 09:00 meeting in
//! `Europe/Vilnius` stays at 09:00 across daylight-saving changes.

use crate::model::{Event, Occurrence};
use crate::time::{
    naive_from_wall, resolve_zone, seconds_of_day, wall_from_naive, Day, Weekday, Zone, DAY_SECS,
};
use crate::{Error, Result};
use chrono::{Datelike, Duration, NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Most instances returned by one expansion call (protects views from runaway rules).
pub const MAX_OCCURRENCES: usize = 10_000;
/// Most repeat periods examined by one expansion call.
const MAX_PERIODS: i64 = 200_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Frequency {
    Secondly,
    Minutely,
    Hourly,
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl Frequency {
    pub fn code(self) -> &'static str {
        match self {
            Frequency::Secondly => "SECONDLY",
            Frequency::Minutely => "MINUTELY",
            Frequency::Hourly => "HOURLY",
            Frequency::Daily => "DAILY",
            Frequency::Weekly => "WEEKLY",
            Frequency::Monthly => "MONTHLY",
            Frequency::Yearly => "YEARLY",
        }
    }

    fn parse(s: &str) -> Option<Frequency> {
        Some(match s.to_ascii_uppercase().as_str() {
            "SECONDLY" => Frequency::Secondly,
            "MINUTELY" => Frequency::Minutely,
            "HOURLY" => Frequency::Hourly,
            "DAILY" => Frequency::Daily,
            "WEEKLY" => Frequency::Weekly,
            "MONTHLY" => Frequency::Monthly,
            "YEARLY" => Frequency::Yearly,
            _ => return None,
        })
    }
}

/// One `BYDAY` entry: `ordinal` 0 = every such weekday; `2` = second; `-1` = last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ByDay {
    pub ordinal: i32,
    pub weekday: Weekday,
}

/// A parsed `RRULE`. Build one, then store `to_rrule_string()` in `Event::rrule`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RRule {
    pub freq: Frequency,
    /// ≥ 1.
    pub interval: u32,
    pub count: Option<u32>,
    /// `UNTIL` as written: `"20261231"`, `"20261231T235959"` (event zone) or `"20261231T225959Z"` (UTC); "" = none.
    pub until: String,
    pub by_day: Vec<ByDay>,
    pub by_month_day: Vec<i32>,
    pub by_month: Vec<u32>,
    pub by_set_pos: Vec<i32>,
    pub week_start: Weekday,
    /// Rule parts this engine keeps but does not expand (`"BYHOUR=9,10"`, …).
    pub unsupported: Vec<String>,
}

impl RRule {
    pub fn new(freq: Frequency) -> RRule {
        RRule {
            freq,
            interval: 1,
            count: None,
            until: String::new(),
            by_day: Vec::new(),
            by_month_day: Vec::new(),
            by_month: Vec::new(),
            by_set_pos: Vec::new(),
            week_start: Weekday::Monday,
            unsupported: Vec::new(),
        }
    }

    /// Parses `"FREQ=MONTHLY;BYDAY=-1FR;COUNT=5"` (an `RRULE:` prefix is accepted).
    pub fn parse(s: &str) -> Result<RRule> {
        let body = s.trim();
        let body = body.strip_prefix("RRULE:").unwrap_or(body);
        let mut rule: Option<RRule> = None;
        let mut parts: Vec<(String, String)> = Vec::new();
        for part in body.split(';').filter(|p| !p.trim().is_empty()) {
            let (k, v) = part
                .split_once('=')
                .ok_or_else(|| Error::Invalid(format!("RRULE part {part}")))?;
            let k = k.trim().to_ascii_uppercase();
            if k == "FREQ" {
                let f = Frequency::parse(v.trim())
                    .ok_or_else(|| Error::Invalid(format!("FREQ={v}")))?;
                rule = Some(RRule::new(f));
            } else {
                parts.push((k, v.trim().to_string()));
            }
        }
        let mut r = rule.ok_or_else(|| Error::Invalid("RRULE without FREQ".into()))?;
        let ints = |v: &str| -> Result<Vec<i32>> {
            v.split(',')
                .map(|x| {
                    x.trim()
                        .parse::<i32>()
                        .map_err(|_| Error::Invalid(format!("number {x}")))
                })
                .collect()
        };
        for (k, v) in parts {
            match k.as_str() {
                "INTERVAL" => {
                    r.interval = v
                        .parse::<u32>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or_else(|| Error::Invalid(format!("INTERVAL={v}")))?
                }
                "COUNT" => {
                    r.count = Some(
                        v.parse()
                            .map_err(|_| Error::Invalid(format!("COUNT={v}")))?,
                    )
                }
                "UNTIL" => r.until = v.to_ascii_uppercase(),
                "BYDAY" => {
                    for item in v.split(',') {
                        let item = item.trim();
                        if item.len() < 2 {
                            return Err(Error::Invalid(format!("BYDAY={v}")));
                        }
                        let (num, wd) = item.split_at(item.len() - 2);
                        let weekday = Weekday::from_code(wd)
                            .ok_or_else(|| Error::Invalid(format!("BYDAY={v}")))?;
                        let ordinal = if num.is_empty() || num == "+" {
                            0
                        } else {
                            num.trim_start_matches('+')
                                .parse::<i32>()
                                .map_err(|_| Error::Invalid(format!("BYDAY={v}")))?
                        };
                        if ordinal.abs() > 53 {
                            return Err(Error::Invalid(format!("BYDAY={v}")));
                        }
                        r.by_day.push(ByDay { ordinal, weekday });
                    }
                }
                "BYMONTHDAY" => {
                    r.by_month_day = ints(&v)?;
                    if r.by_month_day.iter().any(|d| *d == 0 || d.abs() > 31) {
                        return Err(Error::Invalid(format!("BYMONTHDAY={v}")));
                    }
                }
                "BYMONTH" => {
                    r.by_month = ints(&v)?.into_iter().map(|m| m as u32).collect();
                    if r.by_month.iter().any(|m| !(1..=12).contains(m)) {
                        return Err(Error::Invalid(format!("BYMONTH={v}")));
                    }
                }
                "BYSETPOS" => r.by_set_pos = ints(&v)?,
                "WKST" => {
                    r.week_start =
                        Weekday::from_code(&v).ok_or_else(|| Error::Invalid(format!("WKST={v}")))?
                }
                _ => r.unsupported.push(format!("{k}={v}")),
            }
        }
        Ok(r)
    }

    /// The `RRULE` value (without the `RRULE:` prefix).
    pub fn to_rrule_string(&self) -> String {
        let mut s = format!("FREQ={}", self.freq.code());
        if self.interval > 1 {
            s += &format!(";INTERVAL={}", self.interval);
        }
        if let Some(c) = self.count {
            s += &format!(";COUNT={c}");
        } else if !self.until.is_empty() {
            s += &format!(";UNTIL={}", self.until);
        }
        if !self.by_month.is_empty() {
            s += &format!(";BYMONTH={}", join(self.by_month.iter()));
        }
        if !self.by_month_day.is_empty() {
            s += &format!(";BYMONTHDAY={}", join(self.by_month_day.iter()));
        }
        if !self.by_day.is_empty() {
            let days: Vec<String> = self
                .by_day
                .iter()
                .map(|d| {
                    if d.ordinal == 0 {
                        d.weekday.code().to_string()
                    } else {
                        format!("{}{}", d.ordinal, d.weekday.code())
                    }
                })
                .collect();
            s += &format!(";BYDAY={}", days.join(","));
        }
        if !self.by_set_pos.is_empty() {
            s += &format!(";BYSETPOS={}", join(self.by_set_pos.iter()));
        }
        if self.week_start != Weekday::Monday {
            s += &format!(";WKST={}", self.week_start.code());
        }
        for u in &self.unsupported {
            s += ";";
            s += u;
        }
        s
    }

    /// True when the engine expands this rule faithfully.
    pub fn is_fully_supported(&self) -> bool {
        self.unsupported.is_empty()
            && matches!(
                self.freq,
                Frequency::Daily | Frequency::Weekly | Frequency::Monthly | Frequency::Yearly
            )
    }
}

fn join<T: ToString>(it: impl Iterator<Item = T>) -> String {
    it.map(|x| x.to_string()).collect::<Vec<_>>().join(",")
}

// MARK: date candidates per period

fn expand_by_day(first: NaiveDate, last: NaiveDate, by_day: &[ByDay]) -> Vec<NaiveDate> {
    let mut out = Vec::new();
    for bd in by_day {
        let target = bd.weekday.index_from_monday();
        let first_match = first
            + Duration::days(((7 + target - first.weekday().num_days_from_monday()) % 7) as i64);
        let mut all = Vec::new();
        let mut d = first_match;
        while d <= last {
            all.push(d);
            d += Duration::days(7);
        }
        match bd.ordinal {
            0 => out.extend(all),
            n if n > 0 => {
                if let Some(d) = all.get((n - 1) as usize) {
                    out.push(*d);
                }
            }
            n => {
                let i = all.len() as i64 + n as i64;
                if i >= 0 {
                    out.push(all[i as usize]);
                }
            }
        }
    }
    out
}

fn month_days(year: i32, month: u32, by_month_day: &[i32]) -> Vec<NaiveDate> {
    let dim = crate::time::days_in_month(year, month) as i32;
    by_month_day
        .iter()
        .filter_map(|&d| {
            let day = if d > 0 { d } else { dim + d + 1 };
            if day >= 1 && day <= dim {
                NaiveDate::from_ymd_opt(year, month, day as u32)
            } else {
                None
            }
        })
        .collect()
}

fn month_bounds(year: i32, month: u32) -> (NaiveDate, NaiveDate) {
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap_or(NaiveDate::MIN);
    (
        first,
        first + Duration::days(crate::time::days_in_month(year, month) as i64 - 1),
    )
}

/// Days of one month for MONTHLY rules, or for YEARLY rules with BYMONTH.
fn month_candidates(r: &RRule, year: i32, month: u32, start: NaiveDate) -> Vec<NaiveDate> {
    let (first, last) = month_bounds(year, month);
    if !r.by_month_day.is_empty() {
        let days = month_days(year, month, &r.by_month_day);
        if r.by_day.is_empty() {
            return days;
        }
        let allowed: BTreeSet<NaiveDate> =
            expand_by_day(first, last, &r.by_day).into_iter().collect();
        return days.into_iter().filter(|d| allowed.contains(d)).collect();
    }
    if !r.by_day.is_empty() {
        return expand_by_day(first, last, &r.by_day);
    }
    NaiveDate::from_ymd_opt(year, month, start.day())
        .into_iter()
        .collect()
}

fn add_months(year: i32, month: u32, n: i64) -> (i32, u32) {
    let total = year as i64 * 12 + (month as i64 - 1) + n;
    (
        total.div_euclid(12) as i32,
        (total.rem_euclid(12) + 1) as u32,
    )
}

fn week_start_of(d: NaiveDate, wkst: Weekday) -> NaiveDate {
    let back = (7 + d.weekday().num_days_from_monday() - wkst.index_from_monday()) % 7;
    d - Duration::days(back as i64)
}

/// Candidate dates of period `k` (sorted, BYSETPOS applied).
fn period_candidates(r: &RRule, start: NaiveDate, k: i64) -> Vec<NaiveDate> {
    let step = k * r.interval as i64;
    let mut c: Vec<NaiveDate> = match r.freq {
        Frequency::Daily => {
            let d = start + Duration::days(step);
            let ok_month = r.by_month.is_empty() || r.by_month.contains(&d.month());
            let ok_mday = r.by_month_day.is_empty()
                || month_days(d.year(), d.month(), &r.by_month_day).contains(&d);
            let ok_wday = r.by_day.is_empty()
                || r.by_day
                    .iter()
                    .any(|b| b.weekday == Weekday::from_chrono(d.weekday()));
            if ok_month && ok_mday && ok_wday {
                vec![d]
            } else {
                vec![]
            }
        }
        Frequency::Weekly => {
            let ws = week_start_of(start, r.week_start) + Duration::days(step * 7);
            let wdays: Vec<Weekday> = if r.by_day.is_empty() {
                vec![Weekday::from_chrono(start.weekday())]
            } else {
                r.by_day.iter().map(|b| b.weekday).collect()
            };
            wdays
                .into_iter()
                .map(|w| {
                    ws + Duration::days(
                        ((7 + w.index_from_monday() - r.week_start.index_from_monday()) % 7) as i64,
                    )
                })
                .filter(|d| r.by_month.is_empty() || r.by_month.contains(&d.month()))
                .collect()
        }
        Frequency::Monthly => {
            let (y, m) = add_months(start.year(), start.month(), step);
            if !r.by_month.is_empty() && !r.by_month.contains(&m) {
                vec![]
            } else {
                month_candidates(r, y, m, start)
            }
        }
        Frequency::Yearly => {
            let y = start.year() + step as i32;
            if !r.by_month.is_empty() {
                r.by_month
                    .iter()
                    .flat_map(|&m| month_candidates(r, y, m, start))
                    .collect()
            } else if !r.by_month_day.is_empty() {
                (1..=12)
                    .flat_map(|m| month_candidates(r, y, m, start))
                    .collect()
            } else if !r.by_day.is_empty() {
                let first = NaiveDate::from_ymd_opt(y, 1, 1).unwrap_or(NaiveDate::MIN);
                let last = NaiveDate::from_ymd_opt(y, 12, 31).unwrap_or(NaiveDate::MIN);
                expand_by_day(first, last, &r.by_day)
            } else {
                NaiveDate::from_ymd_opt(y, start.month(), start.day())
                    .into_iter()
                    .collect()
            }
        }
        _ => vec![],
    };
    c.sort();
    c.dedup();
    if !r.by_set_pos.is_empty() && !c.is_empty() {
        let n = c.len() as i32;
        let mut picked: Vec<NaiveDate> = r
            .by_set_pos
            .iter()
            .filter_map(|&p| {
                let i = if p > 0 { p - 1 } else { n + p };
                (i >= 0 && i < n).then(|| c[i as usize])
            })
            .collect();
        picked.sort();
        picked.dedup();
        c = picked;
    }
    c
}

/// Index of the period containing wall-clock `bound` (lower estimate), for skipping to a view range.
fn period_index_near(r: &RRule, start: NaiveDate, bound: NaiveDate) -> i64 {
    if bound <= start {
        return 0;
    }
    let interval = r.interval.max(1) as i64;
    let periods = match r.freq {
        Frequency::Daily => (bound - start).num_days(),
        Frequency::Weekly => {
            (week_start_of(bound, r.week_start) - week_start_of(start, r.week_start)).num_days() / 7
        }
        Frequency::Monthly => {
            (bound.year() as i64 - start.year() as i64) * 12 + bound.month() as i64
                - start.month() as i64
        }
        Frequency::Yearly => bound.year() as i64 - start.year() as i64,
        _ => 0,
    };
    (periods / interval - 1).max(0)
}

enum Until {
    None,
    Wall(i64),
    Utc(i64),
}

fn parse_until(s: &str) -> Until {
    let s = s.trim();
    if s.is_empty() {
        return Until::None;
    }
    let utc = s.ends_with('Z');
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    let Some(day) = Day::parse(digits.get(..8).unwrap_or_default()) else {
        return Until::None;
    };
    if digits.len() >= 14 {
        let t = |a: usize| digits[a..a + 2].parse::<i64>().unwrap_or(0);
        let wall = day.midnight() + t(8) * 3600 + t(10) * 60 + t(12);
        if utc {
            Until::Utc(wall)
        } else {
            Until::Wall(wall)
        }
    } else {
        Until::Wall(day.midnight() + DAY_SECS - 1)
    }
}

/// Wall-clock starts of the series in `[from_wall, to_wall]` (event zone), honouring COUNT/UNTIL from the start.
fn series_starts(
    event: &Event,
    rule: &RRule,
    zone: Zone,
    display: Zone,
    from_wall: i64,
    to_wall: i64,
) -> Vec<i64> {
    let dt = naive_from_wall(event.start);
    let start = dt.date();
    let tod = seconds_of_day(event.start);
    let until = parse_until(&rule.until);
    let past_until = |w: i64| match until {
        Until::None => false,
        Until::Wall(u) => w > u,
        Until::Utc(u) => zone.to_utc(w, display) > u,
    };
    let mut out = Vec::new();
    let mut emitted: u64 = 0;
    let limit = rule.count.map(u64::from);
    let k0 = if rule.count.is_none() {
        period_index_near(rule, start, naive_from_wall(from_wall).date())
    } else {
        0
    };
    // DTSTART is the first instance (RFC 5545 §3.8.5.3), whether or not it matches the rule.
    if k0 == 0 {
        emitted = 1;
        if event.start >= from_wall && event.start <= to_wall {
            out.push(event.start);
        }
    }
    let mut k = k0;
    'periods: while k - k0 < MAX_PERIODS {
        let cands = period_candidates(rule, start, k);
        for d in cands {
            let w = wall_from_naive(d.and_time(NaiveTime::MIN)) + tod;
            if w <= event.start {
                continue;
            }
            if past_until(w) || limit.is_some_and(|l| emitted >= l) || w > to_wall {
                break 'periods;
            }
            emitted += 1;
            if w >= from_wall {
                out.push(w);
                if out.len() >= MAX_OCCURRENCES {
                    break 'periods;
                }
            }
        }
        // Stop once a whole period lies after the range (candidates are ascending across periods).
        let period_first = match rule.freq {
            Frequency::Daily => start + Duration::days(k * rule.interval as i64),
            Frequency::Weekly => {
                week_start_of(start, rule.week_start) + Duration::days(k * rule.interval as i64 * 7)
            }
            Frequency::Monthly => {
                let (y, m) = add_months(start.year(), start.month(), k * rule.interval as i64);
                month_bounds(y, m).0
            }
            Frequency::Yearly => {
                NaiveDate::from_ymd_opt(start.year() + (k * rule.interval as i64) as i32, 1, 1)
                    .unwrap_or(NaiveDate::MAX)
            }
            _ => break,
        };
        if wall_from_naive(period_first.and_time(NaiveTime::MIN)) > to_wall {
            break;
        }
        k += 1;
    }
    out
}

/// Instance starts of an event (wall clock, event zone) whose instance overlaps the given wall window.
fn instance_starts(
    event: &Event,
    zone: Zone,
    display: Zone,
    from_wall: i64,
    to_wall: i64,
) -> Vec<i64> {
    let dur = event.duration();
    let lo = from_wall - dur - DAY_SECS;
    let hi = to_wall + DAY_SECS;
    let mut set: BTreeSet<i64> = BTreeSet::new();
    match RRule::parse(&event.rrule)
        .ok()
        .filter(|_| !event.rrule.trim().is_empty())
    {
        Some(rule)
            if matches!(
                rule.freq,
                Frequency::Daily | Frequency::Weekly | Frequency::Monthly | Frequency::Yearly
            ) =>
        {
            set.extend(series_starts(event, &rule, zone, display, lo, hi));
        }
        _ => {
            if event.start >= lo && event.start <= hi {
                set.insert(event.start);
            }
        }
    }
    for &r in &event.rdates {
        if r >= lo && r <= hi {
            set.insert(r);
        }
    }
    for x in &event.exdates {
        if event.all_day {
            let d = Day::from_wall(*x);
            set.retain(|w| Day::from_wall(*w) != d);
        } else {
            set.remove(x);
        }
    }
    set.into_iter().collect()
}

fn make_occurrence(
    event: &Event,
    start_wall: i64,
    rid: i64,
    zone: Zone,
    display: Zone,
    recurring: bool,
    is_override: bool,
) -> Occurrence {
    let end_wall = start_wall + event.duration();
    let (start_utc, end_utc, start_local, end_local) = if event.all_day {
        (
            display.to_utc(start_wall, Zone::Utc),
            display.to_utc(end_wall, Zone::Utc),
            start_wall,
            end_wall,
        )
    } else {
        let su = zone.to_utc(start_wall, display);
        let eu = zone.to_utc(end_wall, display).max(su);
        (
            su,
            eu,
            display.wall_at(su, Zone::Utc),
            display.wall_at(eu, Zone::Utc),
        )
    };
    Occurrence {
        event_id: event.id.clone(),
        instance_id: format!("{}@{}", event.id, rid),
        calendar_id: event.calendar_id.clone(),
        title: event.title.clone(),
        color: String::new(),
        start_utc,
        end_utc,
        start_local,
        end_local,
        all_day: event.all_day,
        recurrence_id: rid,
        recurring,
        is_override,
        status: event.status.clone(),
    }
}

fn overlaps(o: &Occurrence, start: i64, end: i64) -> bool {
    if o.end_utc > o.start_utc {
        o.start_utc < end && o.end_utc > start
    } else {
        o.start_utc >= start && o.start_utc < end
    }
}

fn event_zone(event: &Event) -> Zone {
    if event.all_day {
        Zone::Floating
    } else {
        resolve_zone(&event.time_zone).unwrap_or(Zone::Floating)
    }
}

/// Instances of one event that overlap `[range_start_utc, range_end_utc)`, sorted by start. `display_tz` is the
/// viewer's zone: it places floating and all-day events and gives `start_local`/`end_local`. A changed instance
/// stored as a separate event is not known here; use [`occurrences_with_overrides`] for a series with changes.
pub fn occurrences(
    event: &Event,
    range_start_utc: i64,
    range_end_utc: i64,
    display_tz: &str,
) -> Vec<Occurrence> {
    occurrences_with_overrides(event, &[], range_start_utc, range_end_utc, display_tz)
}

/// Like [`occurrences`], with the series' changed instances (events with the same `uid` and a `recurrence_id`).
/// A changed instance replaces the original one; a changed instance with `STATUS:CANCELLED` removes it.
pub fn occurrences_with_overrides(
    master: &Event,
    overrides: &[Event],
    range_start_utc: i64,
    range_end_utc: i64,
    display_tz: &str,
) -> Vec<Occurrence> {
    let display = match resolve_zone(display_tz) {
        Some(Zone::Floating) | None => Zone::Utc,
        Some(z) => z,
    };
    let zone = event_zone(master);
    let recurring = master.is_recurring();
    // Window in the event's wall clock (a day of slack on both sides covers any offset).
    let from_wall = zone.or(display).wall_at(range_start_utc, display) - DAY_SECS;
    let to_wall = zone.or(display).wall_at(range_end_utc, display) + DAY_SECS;

    let rid_utc = |e: &Event, rid: i64| -> i64 {
        if e.all_day {
            Day::from_wall(rid).midnight()
        } else {
            event_zone(e).to_utc(rid, display)
        }
    };
    let replaced: BTreeSet<i64> = overrides
        .iter()
        .filter_map(|o| o.recurrence_id.map(|r| rid_utc(o, r)))
        .collect();

    let mut out = Vec::new();
    if master.recurrence_id.is_some() {
        // A lone changed instance (its series is not available).
        let o = make_occurrence(
            master,
            master.start,
            master.recurrence_id.unwrap_or(master.start),
            zone,
            display,
            true,
            true,
        );
        if overlaps(&o, range_start_utc, range_end_utc) {
            out.push(o);
        }
        return out;
    }
    let master_rid_utc = |w: i64| {
        if master.all_day {
            Day::from_wall(w).midnight()
        } else {
            zone.to_utc(w, display)
        }
    };
    for w in instance_starts(master, zone, display, from_wall, to_wall) {
        if !replaced.is_empty() && replaced.contains(&master_rid_utc(w)) {
            continue;
        }
        let o = make_occurrence(master, w, w, zone, display, recurring, false);
        if overlaps(&o, range_start_utc, range_end_utc) {
            out.push(o);
            if out.len() >= MAX_OCCURRENCES {
                break;
            }
        }
    }
    for ov in overrides {
        let Some(rid) = ov.recurrence_id else {
            continue;
        };
        if ov.status.eq_ignore_ascii_case("CANCELLED") {
            continue;
        }
        let o = make_occurrence(ov, ov.start, rid, event_zone(ov), display, true, true);
        if overlaps(&o, range_start_utc, range_end_utc) {
            out.push(o);
        }
    }
    out.sort_by(|a, b| {
        a.start_utc
            .cmp(&b.start_utc)
            .then(b.all_day.cmp(&a.all_day))
            .then(a.title.cmp(&b.title))
    });
    out.truncate(MAX_OCCURRENCES);
    out
}

/// Wall-clock starts of the first `limit` instances (no range; for "ends after N times" previews and tests).
pub fn first_starts(event: &Event, limit: usize) -> Vec<i64> {
    let zone = event_zone(event);
    let mut out = instance_starts(
        event,
        zone,
        Zone::Utc,
        event.start,
        event.start + 400 * 366 * DAY_SECS,
    );
    out.truncate(limit);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::{format_wall, local_to_utc, wall_clock};

    fn ev(start: &str, rrule: &str) -> Event {
        let s = crate::time::parse_wall(start).unwrap();
        Event {
            id: "e".into(),
            uid: "e".into(),
            start: s,
            end: s + 3600,
            time_zone: "Europe/Vilnius".into(),
            rrule: rrule.into(),
            ..Default::default()
        }
    }

    fn starts(e: &Event, n: usize) -> Vec<String> {
        first_starts(e, n).into_iter().map(format_wall).collect()
    }

    #[test]
    fn parse_and_print() {
        let r =
            RRule::parse("RRULE:FREQ=MONTHLY;INTERVAL=2;BYDAY=2MO,-1FR;COUNT=5;WKST=SU;BYHOUR=9")
                .unwrap();
        assert_eq!(r.freq, Frequency::Monthly);
        assert_eq!(r.interval, 2);
        assert_eq!(
            r.by_day,
            vec![
                ByDay {
                    ordinal: 2,
                    weekday: Weekday::Monday
                },
                ByDay {
                    ordinal: -1,
                    weekday: Weekday::Friday
                }
            ]
        );
        assert_eq!(r.week_start, Weekday::Sunday);
        assert_eq!(r.unsupported, vec!["BYHOUR=9".to_string()]);
        assert_eq!(
            r.to_rrule_string(),
            "FREQ=MONTHLY;INTERVAL=2;COUNT=5;BYDAY=2MO,-1FR;WKST=SU;BYHOUR=9"
        );
        assert!(RRule::parse("INTERVAL=2").is_err());
        assert!(RRule::parse("FREQ=DAILY;BYMONTH=13").is_err());
    }

    #[test]
    fn daily_count_and_interval() {
        assert_eq!(
            starts(
                &ev("2026-01-30T09:00:00", "FREQ=DAILY;INTERVAL=2;COUNT=3"),
                10
            ),
            [
                "2026-01-30T09:00:00",
                "2026-02-01T09:00:00",
                "2026-02-03T09:00:00"
            ]
        );
    }

    #[test]
    fn weekly_byday_wkst() {
        // RFC 5545 example: every other week on Tuesday and Sunday, WKST=SU vs MO gives different days.
        let e = ev(
            "1997-08-05T09:00:00",
            "FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=MO",
        );
        assert_eq!(
            starts(&e, 10),
            [
                "1997-08-05T09:00:00",
                "1997-08-10T09:00:00",
                "1997-08-19T09:00:00",
                "1997-08-24T09:00:00"
            ]
        );
        let e = ev(
            "1997-08-05T09:00:00",
            "FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=SU",
        );
        assert_eq!(
            starts(&e, 10),
            [
                "1997-08-05T09:00:00",
                "1997-08-17T09:00:00",
                "1997-08-19T09:00:00",
                "1997-08-31T09:00:00"
            ]
        );
    }

    #[test]
    fn monthly_ordinals_and_setpos() {
        let e = ev("2026-01-30T18:00:00", "FREQ=MONTHLY;BYDAY=-1FR;COUNT=3");
        assert_eq!(
            starts(&e, 10),
            [
                "2026-01-30T18:00:00",
                "2026-02-27T18:00:00",
                "2026-03-27T18:00:00"
            ]
        );
        let e = ev("2026-01-12T10:00:00", "FREQ=MONTHLY;BYDAY=2MO;COUNT=3");
        assert_eq!(
            starts(&e, 10),
            [
                "2026-01-12T10:00:00",
                "2026-02-09T10:00:00",
                "2026-03-09T10:00:00"
            ]
        );
        // Last weekday of the month.
        let e = ev(
            "2026-01-30T10:00:00",
            "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1;COUNT=3",
        );
        assert_eq!(
            starts(&e, 10),
            [
                "2026-01-30T10:00:00",
                "2026-02-27T10:00:00",
                "2026-03-31T10:00:00"
            ]
        );
        // The 31st only in months that have it; -1 is the last day.
        let e = ev("2026-01-31T10:00:00", "FREQ=MONTHLY;COUNT=3");
        assert_eq!(
            starts(&e, 10),
            [
                "2026-01-31T10:00:00",
                "2026-03-31T10:00:00",
                "2026-05-31T10:00:00"
            ]
        );
        let e = ev("2026-01-31T10:00:00", "FREQ=MONTHLY;BYMONTHDAY=-1;COUNT=3");
        assert_eq!(
            starts(&e, 10),
            [
                "2026-01-31T10:00:00",
                "2026-02-28T10:00:00",
                "2026-03-31T10:00:00"
            ]
        );
        // Friday the 13th.
        let e = ev(
            "2026-02-13T10:00:00",
            "FREQ=MONTHLY;BYDAY=FR;BYMONTHDAY=13;COUNT=3",
        );
        assert_eq!(
            starts(&e, 10),
            [
                "2026-02-13T10:00:00",
                "2026-03-13T10:00:00",
                "2026-11-13T10:00:00"
            ]
        );
    }

    #[test]
    fn yearly_rules() {
        // US Thanksgiving: fourth Thursday of November.
        let e = ev(
            "2026-11-26T12:00:00",
            "FREQ=YEARLY;BYMONTH=11;BYDAY=4TH;COUNT=3",
        );
        assert_eq!(
            starts(&e, 10),
            [
                "2026-11-26T12:00:00",
                "2027-11-25T12:00:00",
                "2028-11-23T12:00:00"
            ]
        );
        // Leap day only in leap years.
        let e = ev("2028-02-29T08:00:00", "FREQ=YEARLY;COUNT=2");
        assert_eq!(
            starts(&e, 10),
            ["2028-02-29T08:00:00", "2032-02-29T08:00:00"]
        );
        // 20th Monday of the year (RFC example: 1997-05-19).
        let e = ev("1997-05-19T09:00:00", "FREQ=YEARLY;BYDAY=20MO;COUNT=2");
        assert_eq!(
            starts(&e, 10),
            ["1997-05-19T09:00:00", "1998-05-18T09:00:00"]
        );
    }

    #[test]
    fn until_inclusive_and_utc() {
        let e = ev("2026-03-01T09:00:00", "FREQ=DAILY;UNTIL=20260303");
        assert_eq!(starts(&e, 10).len(), 3);
        // 09:00 Vilnius = 07:00Z in March; UNTIL 07:00Z on the 3rd is inclusive.
        let e = ev("2026-03-01T09:00:00", "FREQ=DAILY;UNTIL=20260303T070000Z");
        assert_eq!(starts(&e, 10).len(), 3);
        let e = ev("2026-03-01T09:00:00", "FREQ=DAILY;UNTIL=20260303T065959Z");
        assert_eq!(starts(&e, 10).len(), 2);
    }

    #[test]
    fn dst_keeps_wall_clock() {
        let e = ev("2026-03-27T09:00:00", "FREQ=DAILY;COUNT=4");
        let from = local_to_utc(wall_clock(2026, 3, 27, 0, 0, 0).unwrap(), "UTC", "UTC");
        let occ = occurrences(&e, from, from + 5 * DAY_SECS, "Europe/Vilnius");
        assert_eq!(occ.len(), 4);
        // 09:00 EET = 07:00Z, 09:00 EEST = 06:00Z after 29 March.
        assert_eq!(occ[0].start_utc, wall_clock(2026, 3, 27, 7, 0, 0).unwrap());
        assert_eq!(occ[3].start_utc, wall_clock(2026, 3, 30, 6, 0, 0).unwrap());
        assert!(occ
            .iter()
            .all(|o| crate::time::hms(o.start_local) == (9, 0, 0)));
        // Seen from New York the local times follow (US already on DST on 27 March: 03:00).
        let ny = occurrences(&e, from, from + 5 * DAY_SECS, "America/New_York");
        assert_eq!(crate::time::hms(ny[0].start_local), (3, 0, 0));
        assert_eq!(crate::time::hms(ny[3].start_local), (2, 0, 0));
    }

    #[test]
    fn exdate_rdate_and_overrides() {
        let mut e = ev("2026-05-04T10:00:00", "FREQ=WEEKLY;COUNT=4");
        e.exdates
            .push(crate::time::parse_wall("2026-05-11T10:00:00").unwrap());
        e.rdates
            .push(crate::time::parse_wall("2026-05-13T15:00:00").unwrap());
        let mut moved = e.clone();
        moved.id = "e#2".into();
        moved.rrule.clear();
        moved.exdates.clear();
        moved.rdates.clear();
        moved.recurrence_id = Some(crate::time::parse_wall("2026-05-18T10:00:00").unwrap());
        moved.start = crate::time::parse_wall("2026-05-19T12:00:00").unwrap();
        moved.end = moved.start + 1800;
        let mut cancelled = moved.clone();
        cancelled.id = "e#3".into();
        cancelled.recurrence_id = Some(crate::time::parse_wall("2026-05-25T10:00:00").unwrap());
        cancelled.status = "CANCELLED".into();
        let from = wall_clock(2026, 5, 1, 0, 0, 0).unwrap();
        let occ = occurrences_with_overrides(
            &e,
            &[moved, cancelled],
            from,
            from + 40 * DAY_SECS,
            "Europe/Vilnius",
        );
        let got: Vec<String> = occ.iter().map(|o| format_wall(o.start_local)).collect();
        assert_eq!(
            got,
            [
                "2026-05-04T10:00:00",
                "2026-05-13T15:00:00",
                "2026-05-19T12:00:00"
            ]
        );
        assert!(occ[2].is_override);
        assert_eq!(
            occ[2].instance_id,
            format!(
                "e#2@{}",
                crate::time::parse_wall("2026-05-18T10:00:00").unwrap()
            )
        );
    }

    #[test]
    fn all_day_and_floating_follow_viewer() {
        let mut e = Event::new_all_day(
            "Holiday",
            Day::new(2026, 12, 24).unwrap(),
            Day::new(2026, 12, 26).unwrap(),
        );
        e.id = "h".into();
        e.rrule = "FREQ=YEARLY".into();
        let from = local_to_utc(wall_clock(2027, 12, 1, 0, 0, 0).unwrap(), "", "Asia/Tokyo");
        let occ = occurrences(&e, from, from + 31 * DAY_SECS, "Asia/Tokyo");
        assert_eq!(occ.len(), 1);
        assert_eq!(format_wall(occ[0].start_local), "2027-12-24T00:00:00");
        assert_eq!(format_wall(occ[0].end_local), "2027-12-27T00:00:00");
        assert_eq!(
            occ[0].start_utc,
            wall_clock(2027, 12, 23, 15, 0, 0).unwrap()
        );
    }

    #[test]
    fn far_future_and_safety_limit() {
        // An old daily series viewed decades later is skipped forward, not walked from the start.
        let e = ev("1990-01-01T08:00:00", "FREQ=DAILY");
        let from = wall_clock(2090, 6, 1, 0, 0, 0).unwrap();
        let occ = occurrences(&e, from, from + 7 * DAY_SECS, "Europe/Vilnius");
        assert_eq!(occ.len(), 7);
        // A huge range is capped.
        let all = occurrences(&e, 0, wall_clock(2200, 1, 1, 0, 0, 0).unwrap(), "UTC");
        assert_eq!(all.len(), MAX_OCCURRENCES);
        // A rule that never matches terminates.
        let never = ev("2026-02-28T08:00:00", "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30");
        assert_eq!(starts(&never, 5).len(), 1);
    }

    #[test]
    fn unsupported_frequency_shows_once() {
        let e = ev("2026-02-01T08:00:00", "FREQ=HOURLY;COUNT=5");
        assert_eq!(starts(&e, 10).len(), 1);
    }
}
