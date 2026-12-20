//! RFC 5545 iCalendar import and export.
//!
//! Import reads `VEVENT`s with their `VALARM`s and the file's `VTIMEZONE`s: folded lines, escaped text, quoted
//! parameters, `DTSTART`/`DTEND`/`DURATION`, dates and date-times (UTC, `TZID`, floating), `RRULE`, `EXDATE`,
//! `RDATE`, `RECURRENCE-ID`, `STATUS`, `CATEGORIES`, `ORGANIZER`, `ATTENDEE`, `UID`, `SEQUENCE`, `CREATED`,
//! `LAST-MODIFIED`, `URL` and the Mac app's `X-OFF42-CALENDAR`/`X-OFF42-ATTENDEE`. `VTODO`, `VJOURNAL` and
//! `VFREEBUSY` are skipped. `TZID`s resolve to IANA zones (also Windows names and vendor prefixes); a zone known only
//! from the file's `VTIMEZONE` becomes its standard offset (`"+05:30"`).
//!
//! Export writes `VERSION:2.0`, `PRODID:-//OFF42//CAL42 1.0//EN`, a `VTIMEZONE` for every IANA zone used, a
//! `DTSTAMP` from the caller's clock, lines folded at 75 octets and CRLF line ends.

use crate::call::call_link_in;
use crate::model::{Attendee, Event};
use crate::rrule::RRule;
use crate::time::{
    days_in_month, naive_from_wall, offset_string, parse_offset, resolve_zone, seconds_of_day, Day,
    Zone, DAY_SECS,
};
use chrono::Datelike;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Result of [`parse_ics`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct IcsCalendar {
    /// `X-WR-CALNAME` ("" when absent).
    pub name: String,
    /// `X-WR-TIMEZONE`, canonical ("" when absent); floating times of the file are placed in it.
    pub time_zone: String,
    /// Events and changed instances. `calendar_id` holds the `X-OFF42-CALENDAR` name ("" when absent);
    /// `id` is the UID (changed instances: `UID@<RECURRENCE-ID>`).
    pub events: Vec<Event>,
    pub warnings: Vec<String>,
}

// MARK: content lines

#[derive(Debug, Clone)]
struct Prop {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Prop {
    fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// Joins folded lines (CRLF or LF followed by a space or tab).
pub(crate) fn unfold(text: &str) -> Vec<String> {
    let text = text.trim_start_matches('\u{feff}');
    let mut out: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = line.strip_prefix([' ', '\t']) {
            if let Some(last) = out.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        if !line.trim().is_empty() {
            out.push(line.to_string());
        }
    }
    out
}

fn parse_line(line: &str) -> Option<Prop> {
    let mut chars = line.char_indices().peekable();
    let mut name_end = None;
    for (i, c) in chars.by_ref() {
        if c == ';' || c == ':' {
            name_end = Some((i, c));
            break;
        }
    }
    let (ne, mut sep) = name_end?;
    let name = line[..ne].trim().to_ascii_uppercase();
    if name.is_empty() {
        return None;
    }
    let mut params = Vec::new();
    let mut pos = ne + 1;
    while sep == ';' {
        // key
        let rest = &line[pos..];
        let eq = rest.find('=')?;
        let key = rest[..eq].trim().to_ascii_uppercase();
        pos += eq + 1;
        let mut value = String::new();
        let mut in_q = false;
        let mut end = None;
        for (i, c) in line[pos..].char_indices() {
            match c {
                '"' => in_q = !in_q,
                ';' | ':' if !in_q => {
                    end = Some((pos + i, c));
                    break;
                }
                _ => value.push(c),
            }
        }
        let (e, c) = end?;
        params.push((key, value));
        pos = e + 1;
        sep = c;
    }
    Some(Prop {
        name,
        params,
        value: line[pos..].to_string(),
    })
}

/// Undoes TEXT escaping (`\\`, `\;`, `\,`, `\n`).
pub(crate) fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(o) => out.push(o),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Splits a TEXT list at unescaped commas.
fn split_list(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut esc = false;
    for c in s.chars() {
        if esc {
            cur.push('\\');
            cur.push(c);
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == ',' {
            out.push(unescape(&cur));
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    out.push(unescape(&cur));
    out.into_iter()
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect()
}

pub(crate) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            _ => out.push(c),
        }
    }
    out
}

fn param_value(s: &str) -> String {
    let clean: String = s.chars().filter(|c| *c != '"' && !c.is_control()).collect();
    if clean.contains([':', ';', ',']) {
        format!("\"{clean}\"")
    } else {
        clean
    }
}

/// Folds a content line at 75 octets without splitting a UTF-8 character.
pub(crate) fn fold(line: &str) -> String {
    if line.len() <= 75 {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len() + line.len() / 70 * 3);
    let mut used = 0;
    let mut limit = 75;
    for c in line.chars() {
        let n = c.len_utf8();
        if used + n > limit {
            out.push_str("\r\n ");
            used = 1;
            limit = 75;
        }
        out.push(c);
        used += n;
    }
    out
}

// MARK: values

#[derive(Debug, Clone, Copy)]
struct Dt {
    wall: i64,
    zone: Zone,
    is_date: bool,
}

fn parse_dt_value(
    v: &str,
    tzid: Option<&str>,
    value_type: Option<&str>,
    zones: &HashMap<String, Zone>,
    default: Zone,
) -> Option<Dt> {
    let v = v.trim();
    let v = v.split('/').next().unwrap_or(v); // PERIOD: start/end or start/duration
    let digits: String = v.chars().filter(|c| c.is_ascii_digit()).collect();
    let day = Day::parse(digits.get(..8)?)?;
    let is_date = value_type.is_some_and(|t| t.eq_ignore_ascii_case("DATE"))
        || (!v.contains('T') && digits.len() == 8);
    if is_date {
        return Some(Dt {
            wall: day.midnight(),
            zone: Zone::Floating,
            is_date: true,
        });
    }
    if digits.len() < 12 {
        return None;
    }
    let num = |a: usize| {
        digits
            .get(a..a + 2)
            .and_then(|x| x.parse::<i64>().ok())
            .unwrap_or(0)
    };
    let (h, m, s) = (num(8), num(10), num(12));
    if h > 23 || m > 59 || s > 60 {
        return None;
    }
    let wall = day.midnight() + h * 3600 + m * 60 + s.min(59);
    let zone = if v.ends_with('Z') || v.ends_with('z') {
        Zone::Utc
    } else if let Some(id) = tzid {
        zones
            .get(id)
            .copied()
            .or_else(|| resolve_zone(id))
            .unwrap_or(default)
    } else {
        default
    };
    Some(Dt {
        wall,
        zone,
        is_date: false,
    })
}

fn parse_dt(p: &Prop, zones: &HashMap<String, Zone>, default: Zone) -> Option<Dt> {
    parse_dt_value(&p.value, p.param("TZID"), p.param("VALUE"), zones, default)
}

/// `[+-]P[nW][nD][T[nH][nM][nS]]` → seconds.
pub(crate) fn parse_duration(s: &str) -> Option<i64> {
    let s = s.trim().to_ascii_uppercase();
    let (sign, body) = match s.as_bytes().first()? {
        b'-' => (-1, &s[1..]),
        b'+' => (1, &s[1..]),
        _ => (1, &s[..]),
    };
    let body = body.strip_prefix('P')?;
    let mut total = 0i64;
    let mut num = String::new();
    let mut in_time = false;
    let mut any = false;
    for c in body.chars() {
        match c {
            '0'..='9' => num.push(c),
            'T' => in_time = true,
            'W' | 'D' | 'H' | 'M' | 'S' => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                any = true;
                total += n * match (c, in_time) {
                    ('W', _) => 7 * DAY_SECS,
                    ('D', _) => DAY_SECS,
                    ('H', true) => 3600,
                    ('M', true) => 60,
                    ('S', true) => 1,
                    _ => return None,
                };
            }
            _ => return None,
        }
    }
    (any && num.is_empty()).then_some(sign * total)
}

pub(crate) fn format_duration(secs: i64) -> String {
    let sign = if secs < 0 { "-" } else { "" };
    let a = secs.abs();
    if a == 0 {
        return "PT0S".into();
    }
    if a % (7 * DAY_SECS) == 0 {
        return format!("{sign}P{}W", a / (7 * DAY_SECS));
    }
    let (d, rest) = (a / DAY_SECS, a % DAY_SECS);
    let mut s = format!("{sign}P");
    if d > 0 {
        s += &format!("{d}D");
    }
    if rest > 0 {
        s.push('T');
        let (h, m, sec) = (rest / 3600, (rest % 3600) / 60, rest % 60);
        if h > 0 {
            s += &format!("{h}H");
        }
        if m > 0 {
            s += &format!("{m}M");
        }
        if sec > 0 {
            s += &format!("{sec}S");
        }
    }
    s
}

fn convert(dt: Dt, to: Zone) -> i64 {
    if dt.zone == to || dt.zone == Zone::Floating || to == Zone::Floating {
        dt.wall
    } else {
        to.wall_at(dt.zone.to_utc(dt.wall, Zone::Utc), Zone::Utc)
    }
}

fn mailto(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 7 && v[..7].eq_ignore_ascii_case("mailto:") {
        v[7..].to_string()
    } else {
        v.to_string()
    }
}

fn person(p: &Prop) -> Attendee {
    Attendee {
        name: p.param("CN").unwrap_or("").trim().to_string(),
        email: mailto(&p.value),
        role: p.param("ROLE").unwrap_or("").to_ascii_uppercase(),
        status: p.param("PARTSTAT").unwrap_or("").to_ascii_uppercase(),
        rsvp: p
            .param("RSVP")
            .is_some_and(|v| v.eq_ignore_ascii_case("TRUE")),
    }
}

fn utc_stamp(v: &str) -> i64 {
    parse_dt_value(v, None, None, &HashMap::new(), Zone::Utc)
        .map(|d| d.zone.to_utc(d.wall, Zone::Utc))
        .unwrap_or(0)
}

fn compact_wall(w: i64) -> String {
    naive_from_wall(w).format("%Y%m%dT%H%M%S").to_string()
}

fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

// MARK: import

#[derive(Default)]
struct Pending {
    ev: Event,
    start: Option<Dt>,
    end: Option<Dt>,
    duration: Option<i64>,
    exdates: Vec<Dt>,
    rdates: Vec<Dt>,
    rid: Option<Dt>,
    /// (seconds relative to start/end, related to end) or absolute UTC.
    triggers: Vec<(Option<i64>, bool, Option<i64>)>,
}

fn vtimezones(lines: &[String]) -> HashMap<String, Zone> {
    let mut zones = HashMap::new();
    let mut in_tz = false;
    let (mut tzid, mut lic, mut std_off, mut any_off) = (String::new(), String::new(), None, None);
    let mut sub = String::new();
    for l in lines {
        let Some(p) = parse_line(l) else { continue };
        match (
            p.name.as_str(),
            p.value.trim().to_ascii_uppercase().as_str(),
        ) {
            ("BEGIN", "VTIMEZONE") => {
                in_tz = true;
                tzid.clear();
                lic.clear();
                std_off = None;
                any_off = None;
            }
            ("END", "VTIMEZONE") => {
                in_tz = false;
                if !tzid.is_empty() {
                    let z = resolve_zone(&tzid)
                        .filter(|z| *z != Zone::Floating)
                        .or_else(|| resolve_zone(&lic).filter(|z| *z != Zone::Floating))
                        .or_else(|| {
                            std_off
                                .or(any_off)
                                .map(|o| if o == 0 { Zone::Utc } else { Zone::Fixed(o) })
                        });
                    if let Some(z) = z {
                        zones.insert(tzid.clone(), z);
                    }
                }
            }
            ("BEGIN", s) if in_tz => sub = s.to_string(),
            ("END", _) if in_tz => sub.clear(),
            ("TZID", _) if in_tz && sub.is_empty() => tzid = p.value.trim().to_string(),
            ("X-LIC-LOCATION", _) if in_tz => lic = p.value.trim().to_string(),
            ("TZOFFSETTO", _) if in_tz => {
                if let Some(o) = parse_offset(&p.value) {
                    if sub == "STANDARD" && std_off.is_none() {
                        std_off = Some(o);
                    }
                    any_off.get_or_insert(o);
                }
            }
            _ => {}
        }
    }
    zones
}

/// Parses iCalendar text. Never fails: unreadable parts are reported in `warnings`.
pub fn parse_ics(text: &str) -> IcsCalendar {
    let lines = unfold(text);
    let zones = vtimezones(&lines);
    let mut cal = IcsCalendar::default();
    // X-WR-TIMEZONE places the file's floating times (Google Calendar exports).
    let mut default_zone = Zone::Floating;
    for l in &lines {
        if let Some(p) = parse_line(l) {
            match p.name.as_str() {
                "X-WR-CALNAME" if cal.name.is_empty() => cal.name = unescape(p.value.trim()),
                "X-WR-TIMEZONE" => {
                    if let Some(z) = resolve_zone(&p.value) {
                        default_zone = z;
                        cal.time_zone = z.name();
                    }
                }
                "BEGIN" if p.value.trim().eq_ignore_ascii_case("VEVENT") => break,
                _ => {}
            }
        }
    }

    let mut stack: Vec<String> = Vec::new();
    let mut cur: Option<Pending> = None;
    let mut skipped_todos = 0;
    for (n, l) in lines.iter().enumerate() {
        let Some(p) = parse_line(l) else {
            if cur.is_some() {
                cal.warnings.push(format!("line {}: unreadable", n + 1));
            }
            continue;
        };
        if p.name == "BEGIN" {
            let what = p.value.trim().to_ascii_uppercase();
            if what == "VEVENT" && stack.last().is_some_and(|s| s == "VCALENDAR") {
                cur = Some(Pending::default());
            }
            if what == "VTODO" {
                skipped_todos += 1;
            }
            if what == "VALARM" {
                if let Some(c) = cur.as_mut() {
                    c.triggers.push((None, false, None));
                }
            }
            stack.push(what);
            continue;
        }
        if p.name == "END" {
            let what = p.value.trim().to_ascii_uppercase();
            if what == "VEVENT" {
                if let Some(pending) = cur.take() {
                    match finish(pending) {
                        Ok(ev) => cal.events.push(ev),
                        Err(w) => cal.warnings.push(w),
                    }
                }
            }
            if let Some(i) = stack.iter().rposition(|s| *s == what) {
                stack.truncate(i);
            }
            continue;
        }
        let Some(c) = cur.as_mut() else { continue };
        match stack.last().map(String::as_str) {
            Some("VALARM") => {
                if p.name == "TRIGGER" {
                    if let Some(t) = c.triggers.last_mut() {
                        if p.param("VALUE")
                            .is_some_and(|v| v.eq_ignore_ascii_case("DATE-TIME"))
                        {
                            t.2 = Some(utc_stamp(&p.value));
                        } else if let Some(secs) = parse_duration(&p.value) {
                            t.0 = Some(secs);
                            t.1 = p
                                .param("RELATED")
                                .is_some_and(|r| r.eq_ignore_ascii_case("END"));
                        }
                    }
                }
                continue;
            }
            Some("VEVENT") => {}
            _ => continue,
        }
        let ev = &mut c.ev;
        let text = || unescape(p.value.trim_end_matches(['\r']));
        match p.name.as_str() {
            "UID" => ev.uid = text().trim().to_string(),
            "SUMMARY" => ev.title = text(),
            "DESCRIPTION" => ev.notes = text(),
            "LOCATION" => ev.location = text(),
            "URL" => ev.url = p.value.trim().to_string(),
            "STATUS" => ev.status = p.value.trim().to_ascii_uppercase(),
            "CATEGORIES" => ev.categories.extend(split_list(&p.value)),
            "SEQUENCE" => ev.sequence = p.value.trim().parse().unwrap_or(0),
            "CREATED" => ev.created_utc = utc_stamp(&p.value),
            "LAST-MODIFIED" => ev.last_modified_utc = utc_stamp(&p.value),
            "ORGANIZER" => ev.organizer = Some(person(&p)),
            "ATTENDEE" => ev.attendees.push(person(&p)),
            "X-OFF42-ATTENDEE" => ev.attendees.push(Attendee::parse(&text())),
            "X-OFF42-CALENDAR" => ev.calendar_id = text(),
            "RRULE" => ev.rrule = p.value.trim().to_string(),
            "DTSTART" => match parse_dt(&p, &zones, default_zone) {
                Some(d) => {
                    if let Some(id) = p.param("TZID") {
                        if !zones.contains_key(id) && resolve_zone(id).is_none() {
                            cal.warnings
                                .push(format!("unknown time zone {id}; treated as floating"));
                        }
                    }
                    c.start = Some(d)
                }
                None => cal
                    .warnings
                    .push(format!("line {}: bad DTSTART {}", n + 1, p.value)),
            },
            "DTEND" => c.end = parse_dt(&p, &zones, default_zone),
            "DURATION" => c.duration = parse_duration(&p.value),
            "RECURRENCE-ID" => c.rid = parse_dt(&p, &zones, default_zone),
            "EXDATE" | "RDATE" => {
                for v in p.value.split(',') {
                    if let Some(d) =
                        parse_dt_value(v, p.param("TZID"), p.param("VALUE"), &zones, default_zone)
                    {
                        if p.name == "EXDATE" {
                            c.exdates.push(d)
                        } else {
                            c.rdates.push(d)
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if skipped_todos > 0 {
        cal.warnings
            .push(format!("{skipped_todos} to-do item(s) (VTODO) skipped"));
    }
    cal
}

fn finish(p: Pending) -> Result<Event, String> {
    let mut ev = p.ev;
    let Some(start) = p.start else {
        return Err(format!("event \"{}\" has no DTSTART; skipped", ev.title));
    };
    let zone = if start.is_date {
        Zone::Floating
    } else {
        start.zone
    };
    ev.all_day = start.is_date;
    ev.start = start.wall;
    ev.time_zone = zone.name();
    let tod = seconds_of_day(start.wall);
    let to_event = |d: Dt| -> i64 {
        if ev.all_day {
            Day::from_wall(d.wall).midnight()
        } else if d.is_date {
            d.wall + tod
        } else {
            convert(d, zone)
        }
    };
    ev.end = match (p.end, p.duration) {
        (Some(e), _) => to_event(e),
        (None, Some(d)) => ev.start + d,
        (None, None) if ev.all_day => ev.start + DAY_SECS,
        _ => ev.start,
    };
    if ev.all_day && ev.end <= ev.start {
        ev.end = ev.start + DAY_SECS;
    }
    if ev.end < ev.start {
        ev.end = ev.start;
    }
    ev.exdates = p.exdates.into_iter().map(to_event).collect();
    ev.rdates = p.rdates.into_iter().map(to_event).collect();
    ev.recurrence_id = p.rid.map(to_event);
    let duration = ev.end - ev.start;
    let start_utc = zone.to_utc(ev.start, Zone::Utc);
    for (rel, related_end, abs) in p.triggers {
        let secs_before = match (rel, abs) {
            (Some(r), _) => -(r + if related_end { duration } else { 0 }),
            (None, Some(a)) => start_utc - a,
            _ => continue,
        };
        let minutes = (secs_before as f64 / 60.0).round() as i64;
        if !ev.alarms.contains(&minutes) {
            ev.alarms.push(minutes);
        }
    }
    if ev.url.is_empty() {
        ev.url = call_link_in(&ev.notes).unwrap_or_default();
    }
    if ev.uid.is_empty() {
        ev.uid = format!(
            "off42-{:016x}",
            fnv(&format!(
                "{}|{}|{}|{}",
                ev.start, ev.time_zone, ev.title, ev.location
            ))
        );
    }
    ev.id = match ev.recurrence_id {
        Some(r) => format!("{}@{}", ev.uid, compact_wall(r)),
        None => ev.uid.clone(),
    };
    Ok(ev)
}

// MARK: export

fn date_line(name: &str, wall: i64, all_day: bool, zone: Zone) -> String {
    if all_day {
        return format!(
            "{name};VALUE=DATE:{}",
            naive_from_wall(wall).format("%Y%m%d")
        );
    }
    match zone {
        Zone::Floating => format!("{name}:{}", compact_wall(wall)),
        Zone::Utc => format!("{name}:{}Z", compact_wall(wall)),
        Zone::Fixed(_) => format!("{name}:{}Z", compact_wall(zone.to_utc(wall, Zone::Utc))),
        Zone::Named(tz) => format!("{name};TZID={}:{}", tz.name(), compact_wall(wall)),
    }
}

/// `STANDARD`/`DAYLIGHT` rules of a zone as in force in `year` (from the IANA data).
fn vtimezone(tz: chrono_tz::Tz, year: i32) -> Vec<String> {
    let zone = Zone::Named(tz);
    let mut lines = vec![
        "BEGIN:VTIMEZONE".to_string(),
        format!("TZID:{}", tz.name()),
        format!("X-LIC-LOCATION:{}", tz.name()),
    ];
    let start = Day::new(year, 1, 1).map(|d| d.midnight()).unwrap_or(0);
    let end = Day::new(year + 1, 1, 1)
        .map(|d| d.midnight())
        .unwrap_or(start);
    let step = 6 * 3600;
    let mut transitions = Vec::new();
    let mut t = start;
    let mut prev = zone.offset_at(t);
    while t < end {
        let next = t + step;
        let off = zone.offset_at(next);
        if off != prev {
            let (mut lo, mut hi) = (t, next);
            while hi - lo > 1 {
                let mid = (lo + hi) / 2;
                if zone.offset_at(mid) == prev {
                    lo = mid
                } else {
                    hi = mid
                }
            }
            transitions.push((hi, prev, off));
            prev = off;
        }
        t = next;
    }
    if transitions.is_empty() {
        let off = offset_string(zone.offset_at(start), false);
        lines.extend([
            "BEGIN:STANDARD".into(),
            "DTSTART:19700101T000000".into(),
            format!("TZOFFSETFROM:{off}"),
            format!("TZOFFSETTO:{off}"),
            "END:STANDARD".into(),
        ]);
    } else {
        let max_off = transitions.iter().map(|t| t.2.max(t.1)).max().unwrap_or(0);
        for (at, before, after) in transitions {
            let local = at + i64::from(before);
            let d = naive_from_wall(local).date();
            let dim = days_in_month(d.year(), d.month());
            let ordinal = if d.day() + 7 > dim {
                -1
            } else {
                ((d.day() - 1) / 7 + 1) as i32
            };
            let wd = crate::time::Weekday::from_chrono(d.weekday()).code();
            let kind = if after == max_off && after > before {
                "DAYLIGHT"
            } else {
                "STANDARD"
            };
            lines.extend([
                format!("BEGIN:{kind}"),
                format!("DTSTART:{}", compact_wall(local)),
                format!("TZOFFSETFROM:{}", offset_string(before, false)),
                format!("TZOFFSETTO:{}", offset_string(after, false)),
                format!(
                    "RRULE:FREQ=YEARLY;BYMONTH={};BYDAY={ordinal}{wd}",
                    d.month()
                ),
                format!("END:{kind}"),
            ]);
        }
    }
    lines.push("END:VTIMEZONE".into());
    lines
}

/// The RRULE as written for export: UNTIL in UTC for zoned events and as a date for all-day ones.
fn export_rrule(ev: &Event, zone: Zone) -> String {
    let Ok(mut r) = RRule::parse(&ev.rrule) else {
        return ev.rrule.trim().to_string();
    };
    if !r.until.is_empty() {
        let u = r.until.clone();
        let digits: String = u.chars().filter(|c| c.is_ascii_digit()).collect();
        if let Some(day) = digits.get(..8).and_then(Day::parse) {
            if ev.all_day {
                r.until = naive_from_wall(day.midnight()).format("%Y%m%d").to_string();
            } else if !u.ends_with('Z') && !matches!(zone, Zone::Floating) {
                let wall = if digits.len() >= 14 {
                    let n = |a: usize| digits[a..a + 2].parse::<i64>().unwrap_or(0);
                    day.midnight() + n(8) * 3600 + n(10) * 60 + n(12)
                } else {
                    day.midnight() + DAY_SECS - 1
                };
                r.until = format!("{}Z", compact_wall(zone.to_utc(wall, Zone::Utc)));
            }
        }
    }
    r.to_rrule_string()
}

fn person_line(name: &str, a: &Attendee, with_status: bool) -> Option<String> {
    if a.email.is_empty() {
        return None;
    }
    let mut s = name.to_string();
    if !a.name.is_empty() {
        s += &format!(";CN={}", param_value(&a.name));
    }
    if with_status {
        if !a.role.is_empty() {
            s += &format!(";ROLE={}", param_value(&a.role));
        }
        if !a.status.is_empty() {
            s += &format!(";PARTSTAT={}", param_value(&a.status));
        }
        if a.rsvp {
            s += ";RSVP=TRUE";
        }
    }
    Some(format!("{s}:mailto:{}", a.email))
}

/// Writes events as one `VCALENDAR`. `calendar_name` becomes `X-WR-CALNAME` (omitted when empty);
/// `Event::calendar_id` is written as `X-OFF42-CALENDAR` (pass names there for files read by the Mac app).
/// `now_utc` is the `DTSTAMP` (the time the file is made).
pub fn export_ics(events: &[Event], calendar_name: &str, now_utc: i64) -> String {
    let mut lines: Vec<String> = vec![
        "BEGIN:VCALENDAR".into(),
        "VERSION:2.0".into(),
        "PRODID:-//OFF42//CAL42 1.0//EN".into(),
        "CALSCALE:GREGORIAN".into(),
        "METHOD:PUBLISH".into(),
    ];
    if !calendar_name.is_empty() {
        lines.push(format!("X-WR-CALNAME:{}", escape(calendar_name)));
    }
    let mut zones: BTreeMap<String, (chrono_tz::Tz, i32)> = BTreeMap::new();
    for ev in events.iter().filter(|e| !e.all_day) {
        if let Some(Zone::Named(tz)) = resolve_zone(&ev.time_zone) {
            let year = Day::from_wall(ev.start).year;
            let e = zones.entry(tz.name().to_string()).or_insert((tz, year));
            e.1 = e.1.min(year);
        }
    }
    for (tz, year) in zones.values() {
        lines.extend(vtimezone(*tz, *year));
    }
    let stamp = format!("{}Z", compact_wall(now_utc));
    for ev in events {
        let zone = if ev.all_day {
            Zone::Floating
        } else {
            resolve_zone(&ev.time_zone).unwrap_or(Zone::Floating)
        };
        let uid = if ev.uid.is_empty() { &ev.id } else { &ev.uid };
        lines.push("BEGIN:VEVENT".into());
        lines.push(format!("UID:{}", escape(uid)));
        lines.push(format!("DTSTAMP:{stamp}"));
        lines.push(date_line("DTSTART", ev.start, ev.all_day, zone));
        lines.push(date_line("DTEND", ev.end.max(ev.start), ev.all_day, zone));
        if let Some(r) = ev.recurrence_id {
            lines.push(date_line("RECURRENCE-ID", r, ev.all_day, zone));
        }
        lines.push(format!("SUMMARY:{}", escape(&ev.title)));
        if !ev.location.is_empty() {
            lines.push(format!("LOCATION:{}", escape(&ev.location)));
        }
        if !ev.notes.is_empty() {
            lines.push(format!("DESCRIPTION:{}", escape(&ev.notes)));
        }
        if !ev.url.is_empty() {
            lines.push(format!("URL:{}", ev.url.trim()));
        }
        if !ev.status.is_empty() {
            lines.push(format!("STATUS:{}", ev.status));
        }
        if !ev.categories.is_empty() {
            let c: Vec<String> = ev.categories.iter().map(|c| escape(c)).collect();
            lines.push(format!("CATEGORIES:{}", c.join(",")));
        }
        if ev.sequence > 0 {
            lines.push(format!("SEQUENCE:{}", ev.sequence));
        }
        if ev.created_utc > 0 {
            lines.push(format!("CREATED:{}Z", compact_wall(ev.created_utc)));
        }
        if ev.last_modified_utc > 0 {
            lines.push(format!(
                "LAST-MODIFIED:{}Z",
                compact_wall(ev.last_modified_utc)
            ));
        }
        if !ev.rrule.trim().is_empty() && ev.recurrence_id.is_none() {
            lines.push(format!("RRULE:{}", export_rrule(ev, zone)));
        }
        for x in &ev.exdates {
            lines.push(date_line("EXDATE", *x, ev.all_day, zone));
        }
        for x in &ev.rdates {
            lines.push(date_line("RDATE", *x, ev.all_day, zone));
        }
        if !ev.calendar_id.is_empty() {
            lines.push(format!("X-OFF42-CALENDAR:{}", escape(&ev.calendar_id)));
        }
        if let Some(o) = ev
            .organizer
            .as_ref()
            .and_then(|o| person_line("ORGANIZER", o, false))
        {
            lines.push(o);
        }
        for a in &ev.attendees {
            match person_line("ATTENDEE", a, true) {
                Some(l) => lines.push(l),
                None => lines.push(format!("X-OFF42-ATTENDEE:{}", escape(&a.display()))),
            }
        }
        for m in &ev.alarms {
            lines.extend([
                "BEGIN:VALARM".into(),
                "ACTION:DISPLAY".into(),
                format!(
                    "DESCRIPTION:{}",
                    escape(if ev.title.is_empty() {
                        "Reminder"
                    } else {
                        &ev.title
                    })
                ),
                format!("TRIGGER:{}", format_duration(-m * 60)),
                "END:VALARM".into(),
            ]);
        }
        lines.push("END:VEVENT".into());
    }
    lines.push("END:VCALENDAR".into());
    let mut out = String::new();
    for l in lines {
        out.push_str(&fold(&l));
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::{format_wall, parse_wall, wall_clock};

    const OUTLOOK: &str = "BEGIN:VCALENDAR\r\nPRODID:-//Microsoft Corporation//Outlook 16.0//EN\r\nVERSION:2.0\r\nX-WR-CALNAME:Team\r\n\
BEGIN:VTIMEZONE\r\nTZID:W. Europe Standard Time\r\nBEGIN:STANDARD\r\nDTSTART:16011028T030000\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nEND:STANDARD\r\n\
BEGIN:DAYLIGHT\r\nDTSTART:16010325T020000\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\n\
BEGIN:VTIMEZONE\r\nTZID:Custom Zone\r\nBEGIN:STANDARD\r\nDTSTART:19700101T000000\r\nTZOFFSETFROM:+0530\r\nTZOFFSETTO:+0530\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n\
BEGIN:VEVENT\r\nUID:abc-1\r\nSUMMARY:Planning\\, Q1\\; budget\r\nDESCRIPTION:Line one\\nLine two with a long text that must be folded in the f\r\n ile because it is long\r\n\
DTSTART;TZID=W. Europe Standard Time:20260105T090000\r\nDTEND;TZID=W. Europe Standard Time:20260105T100000\r\n\
RRULE:FREQ=WEEKLY;BYDAY=MO;UNTIL=20260330T080000Z\r\nEXDATE;TZID=W. Europe Standard Time:20260112T090000,20260119T090000\r\n\
ORGANIZER;CN=\"Boss: Big\":mailto:boss@example.com\r\nATTENDEE;CN=Ann;ROLE=REQ-PARTICIPANT;PARTSTAT=ACCEPTED;RSVP=TRUE:MAILTO:ann@example.com\r\n\
CATEGORIES:Work,Planning\r\nSTATUS:CONFIRMED\r\nSEQUENCE:3\r\nLAST-MODIFIED:20251201T101500Z\r\n\
BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER;RELATED=END:PT0S\r\nEND:VALARM\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:abc-1\r\nRECURRENCE-ID;TZID=W. Europe Standard Time:20260126T090000\r\nSUMMARY:Planning (moved)\r\n\
DTSTART;TZID=W. Europe Standard Time:20260127T140000\r\nDURATION:PT30M\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:c-2\r\nSUMMARY:Custom\r\nDTSTART;TZID=Custom Zone:20260201T120000\r\nDTEND;TZID=Custom Zone:20260201T130000\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:d-3\r\nSUMMARY:Holiday\r\nDTSTART;VALUE=DATE:20260501\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:e-4\r\nSUMMARY:Floating\r\nDTSTART:20260601T080000\r\nDTEND:20260601T083000\r\n\
DESCRIPTION:Join com42://join/standup now\r\nEND:VEVENT\r\n\
BEGIN:VTODO\r\nUID:t\r\nSUMMARY:todo\r\nEND:VTODO\r\nBEGIN:VEVENT\r\nSUMMARY:No start\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn imports_outlook_file() {
        let cal = parse_ics(OUTLOOK);
        assert_eq!(cal.name, "Team");
        assert_eq!(cal.events.len(), 5, "{:?}", cal.warnings);
        assert!(cal.warnings.iter().any(|w| w.contains("VTODO")));
        assert!(cal.warnings.iter().any(|w| w.contains("No start")));
        let e = &cal.events[0];
        assert_eq!(e.title, "Planning, Q1; budget");
        assert_eq!(e.notes, "Line one\nLine two with a long text that must be folded in the file because it is long");
        assert_eq!(e.time_zone, "Europe/Berlin");
        assert_eq!(format_wall(e.start), "2026-01-05T09:00:00");
        assert_eq!(e.end - e.start, 3600);
        assert_eq!(
            e.exdates,
            vec![
                parse_wall("2026-01-12T09:00").unwrap(),
                parse_wall("2026-01-19T09:00").unwrap()
            ]
        );
        assert_eq!(e.organizer.as_ref().unwrap().name, "Boss: Big");
        assert_eq!(e.attendees[0].email, "ann@example.com");
        assert_eq!(e.attendees[0].status, "ACCEPTED");
        assert!(e.attendees[0].rsvp);
        assert_eq!(e.categories, vec!["Work", "Planning"]);
        assert_eq!(e.sequence, 3);
        assert_eq!(
            e.last_modified_utc,
            wall_clock(2025, 12, 1, 10, 15, 0).unwrap()
        );
        assert_eq!(e.alarms, vec![15, -60]);
        let o = &cal.events[1];
        assert_eq!(o.uid, "abc-1");
        assert_eq!(o.id, "abc-1@20260126T090000");
        assert_eq!(
            o.recurrence_id,
            Some(parse_wall("2026-01-26T09:00").unwrap())
        );
        assert_eq!(o.end - o.start, 1800);
        let c = &cal.events[2];
        assert_eq!(c.time_zone, "+05:30");
        let h = &cal.events[3];
        assert!(h.all_day);
        assert_eq!(h.end - h.start, DAY_SECS);
        let f = &cal.events[4];
        assert_eq!(f.time_zone, "");
        assert_eq!(f.url, "com42://join/standup");

        // The series with its exceptions and the moved instance.
        let from = wall_clock(2026, 1, 1, 0, 0, 0).unwrap();
        let occ = crate::rrule::occurrences_with_overrides(
            e,
            &cal.events[1..2],
            from,
            from + 120 * DAY_SECS,
            "Europe/Berlin",
        );
        let got: Vec<String> = occ.iter().map(|o| format_wall(o.start_local)).collect();
        assert_eq!(
            got,
            [
                "2026-01-05T09:00:00",
                "2026-01-27T14:00:00",
                "2026-02-02T09:00:00",
                "2026-02-09T09:00:00",
                "2026-02-16T09:00:00",
                "2026-02-23T09:00:00",
                "2026-03-02T09:00:00",
                "2026-03-09T09:00:00",
                "2026-03-16T09:00:00",
                "2026-03-23T09:00:00",
                "2026-03-30T09:00:00"
            ]
        );
    }

    #[test]
    fn parses_params_and_lines() {
        let p = parse_line("ATTENDEE;CN=\"Doe; John\";X=1:mailto:j@x.org").unwrap();
        assert_eq!(p.param("CN"), Some("Doe; John"));
        assert_eq!(p.value, "mailto:j@x.org");
        let lines = unfold("A:1\n  two\nB:2\r\n\tthree");
        assert_eq!(lines, vec!["A:1 two", "B:2three"]);
        assert_eq!(parse_duration("-P1DT2H"), Some(-(DAY_SECS + 7200)));
        assert_eq!(parse_duration("P2W"), Some(14 * DAY_SECS));
        assert_eq!(parse_duration("PT"), None);
        assert_eq!(format_duration(-15 * 60), "-PT15M");
        assert_eq!(format_duration(-DAY_SECS), "-P1D");
    }

    #[test]
    fn export_round_trip_and_format() {
        let cal = parse_ics(OUTLOOK);
        let now = wall_clock(2031, 7, 4, 12, 0, 0).unwrap();
        let text = export_ics(&cal.events, "Team, shared", now);
        assert!(text
            .starts_with("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//OFF42//CAL42 1.0//EN\r\n"));
        assert!(text.contains("X-WR-CALNAME:Team\\, shared\r\n"));
        assert!(text.contains("DTSTAMP:20310704T120000Z\r\n"));
        assert!(text.contains("BEGIN:VTIMEZONE\r\nTZID:Europe/Berlin\r\n"));
        assert!(text.contains("RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU"));
        assert!(text.contains("DTSTART;TZID=Europe/Berlin:20260105T090000\r\n"));
        assert!(text.contains("RECURRENCE-ID;TZID=Europe/Berlin:20260126T090000\r\n"));
        assert!(text.contains("DTSTART;VALUE=DATE:20260501\r\n"));
        assert!(
            text.contains("DTSTART:20260201T063000Z\r\n"),
            "fixed offsets are written in UTC"
        );
        assert!(text.contains("SUMMARY:Planning\\, Q1\\; budget\r\n"));
        assert!(text.contains("ORGANIZER;CN=\"Boss: Big\":mailto:boss@example.com"));
        assert!(text.contains("TRIGGER:-PT15M\r\n"));
        for line in text.split("\r\n") {
            assert!(line.len() <= 75, "{line}");
        }
        assert!(!text.replace("\r\n", "").contains('\n'));
        // Round trip.
        let again = parse_ics(&text);
        assert_eq!(again.events.len(), cal.events.len());
        for (a, b) in cal.events.iter().zip(&again.events) {
            assert_eq!(a.title, b.title);
            assert_eq!(a.notes, b.notes);
            assert_eq!(a.uid, b.uid);
            assert_eq!(a.recurrence_id, b.recurrence_id);
            assert_eq!(a.exdates, b.exdates);
            assert_eq!(a.alarms, b.alarms);
            assert_eq!(a.attendees, b.attendees);
            if a.time_zone == "+05:30" {
                assert_eq!(b.time_zone, "UTC");
            } else {
                assert_eq!(
                    (a.start, a.end, &a.time_zone),
                    (b.start, b.end, &b.time_zone)
                );
            }
        }
        // The series still ends where it did.
        let from = wall_clock(2026, 1, 1, 0, 0, 0).unwrap();
        let a = crate::rrule::occurrences(&cal.events[0], from, from + 200 * DAY_SECS, "UTC").len();
        let b =
            crate::rrule::occurrences(&again.events[0], from, from + 200 * DAY_SECS, "UTC").len();
        assert_eq!(a, b);
    }

    #[test]
    fn folding_keeps_utf8() {
        let long = format!("SUMMARY:{}", "Ж".repeat(80));
        let folded = fold(&long);
        for part in folded.split("\r\n") {
            assert!(part.len() <= 75);
        }
        assert_eq!(unfold(&folded)[0], long);
    }

    #[test]
    fn local_until_is_written_in_utc() {
        let mut e = Event::new(
            "Standup",
            parse_wall("2026-06-01T09:00").unwrap(),
            parse_wall("2026-06-01T09:15").unwrap(),
            "Europe/Vilnius",
        );
        e.uid = "u1".into();
        e.rrule = "FREQ=DAILY;UNTIL=20260605T090000".into();
        let text = export_ics(&[e], "", 0);
        assert!(
            text.contains("RRULE:FREQ=DAILY;UNTIL=20260605T060000Z\r\n"),
            "{text}"
        );
    }
}
