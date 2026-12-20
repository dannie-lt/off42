//! `calendar.json` in the form the Mac and iOS apps read and write (an array of events with `startDate`/`endDate`
//! as Foundation reference-date seconds, `calendarName`, `repeatRule`/`reminder` raw values, …), plus an `x42`
//! object per event with the full portable model. The Swift decoders ignore `x42`; this crate prefers it when
//! present and otherwise derives the model from the Swift keys. Keys this crate does not know (`ekIdentifier`,
//! `systemCalendarID`, …) are kept as they are.

use crate::model::{Attendee, Event};
use crate::time::{format_wall, parse_wall, resolve_zone, Day, Zone};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Foundation's reference date (2001-01-01T00:00:00Z) in Unix seconds.
const REFERENCE: i64 = 978_307_200;

const REPEAT_NONE: &str = "Не повторять";
const REPEATS: &[(&str, &str)] = &[
    ("Каждый день", "FREQ=DAILY"),
    ("Каждую неделю", "FREQ=WEEKLY"),
    ("Каждый месяц", "FREQ=MONTHLY"),
];
const REMINDER_NONE: &str = "Без напоминания";
const REMINDERS: &[(&str, i64)] = &[("За 5 минут", 5), ("За 15 минут", 15), ("За 1 час", 60)];
/// Calendar names written by early builds.
pub(crate) const LEGACY_NAMES: &[(&str, &str)] = &[
    ("Работа", "Work"),
    ("Встречи", "Meetings"),
    ("Личное", "Personal"),
    ("Семья", "Family"),
];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Ext {
    uid: String,
    calendar_id: String,
    all_day: bool,
    start: String,
    end: String,
    time_zone: String,
    rrule: String,
    exdates: Vec<String>,
    rdates: Vec<String>,
    recurrence_id: Option<String>,
    alarms: Vec<i64>,
    status: String,
    categories: Vec<String>,
    organizer: Option<Attendee>,
    attendees: Vec<Attendee>,
    sequence: i64,
    created_utc: i64,
    last_modified_utc: i64,
}

/// One stored event with the name of its calendar and the keys this crate keeps untouched.
pub(crate) struct Stored {
    pub event: Event,
    pub calendar_name: String,
    pub extras: Map<String, Value>,
}

const KNOWN: &[&str] = &[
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
    "allDay",
    "rrule",
    "exceptionDates",
    "timeZone",
    "extraAlarms",
    "x42",
];

fn s(m: &Map<String, Value>, k: &str) -> String {
    m.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn wall_of(date: f64, zone: Zone, local: Zone, all_day: bool) -> i64 {
    let utc = (date + REFERENCE as f64).round() as i64;
    let w = zone.wall_at(utc, local);
    if all_day {
        Day::from_wall(w).midnight()
    } else {
        w
    }
}

/// Reads `calendar.json`; elements that are not events are skipped and counted.
pub(crate) fn decode(data: &[u8], local: Zone) -> crate::Result<(Vec<Stored>, usize)> {
    let items: Vec<Value> = serde_json::from_slice(data)?;
    let mut out = Vec::with_capacity(items.len());
    let mut bad = 0;
    for item in items {
        let Value::Object(mut m) = item else {
            bad += 1;
            continue;
        };
        let Some(id) = m.get("id").and_then(Value::as_str).map(str::to_string) else {
            bad += 1;
            continue;
        };
        let mut calendar_name = s(&m, "calendarName");
        if calendar_name.is_empty() {
            calendar_name = "Work".into();
        }
        if let Some((_, n)) = LEGACY_NAMES.iter().find(|(old, _)| *old == calendar_name) {
            calendar_name = (*n).into();
        }
        let mut ev = Event {
            id: id.clone(),
            uid: id,
            title: s(&m, "title"),
            location: s(&m, "location"),
            notes: s(&m, "notes"),
            url: s(&m, "callURL"),
            source: m
                .get("externalSource")
                .and_then(Value::as_str)
                .unwrap_or("local")
                .to_string(),
            ..Default::default()
        };
        let ext: Option<Ext> = m
            .get("x42")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok());
        match ext {
            Some(x) if parse_wall(&x.start).is_some() => {
                ev.uid = if x.uid.is_empty() {
                    ev.id.clone()
                } else {
                    x.uid
                };
                ev.calendar_id = x.calendar_id;
                ev.all_day = x.all_day;
                ev.start = parse_wall(&x.start).unwrap_or(0);
                ev.end = parse_wall(&x.end).unwrap_or(ev.start);
                ev.time_zone = x.time_zone;
                ev.rrule = x.rrule;
                ev.exdates = x.exdates.iter().filter_map(|w| parse_wall(w)).collect();
                ev.rdates = x.rdates.iter().filter_map(|w| parse_wall(w)).collect();
                ev.recurrence_id = x.recurrence_id.as_deref().and_then(parse_wall);
                ev.alarms = x.alarms;
                ev.status = x.status;
                ev.categories = x.categories;
                ev.organizer = x.organizer;
                ev.attendees = x.attendees;
                ev.sequence = x.sequence;
                ev.created_utc = x.created_utc;
                ev.last_modified_utc = x.last_modified_utc;
            }
            _ => {
                let Some(start) = m.get("startDate").and_then(Value::as_f64) else {
                    bad += 1;
                    continue;
                };
                let end = m
                    .get("endDate")
                    .and_then(Value::as_f64)
                    .unwrap_or(start + 3600.0);
                ev.all_day = m.get("allDay").and_then(Value::as_bool).unwrap_or(false);
                let tz = s(&m, "timeZone");
                let zone = resolve_zone(&tz).unwrap_or(Zone::Floating);
                ev.time_zone = if ev.all_day {
                    String::new()
                } else {
                    zone.name()
                };
                ev.start = wall_of(start, zone, local, ev.all_day);
                ev.end = wall_of(end, zone, local, ev.all_day).max(ev.start);
                if ev.all_day && ev.end == ev.start {
                    ev.end += crate::time::DAY_SECS;
                }
                ev.rrule = s(&m, "rrule");
                if ev.rrule.is_empty() {
                    let raw = s(&m, "repeatRule");
                    ev.rrule = REPEATS
                        .iter()
                        .find(|(r, _)| *r == raw)
                        .map(|(_, rule)| (*rule).to_string())
                        .unwrap_or_default();
                }
                ev.exdates = m
                    .get("exceptionDates")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_f64)
                            .map(|d| wall_of(d, zone, local, ev.all_day))
                            .collect()
                    })
                    .unwrap_or_default();
                let reminder = s(&m, "reminder");
                if let Some((_, mins)) = REMINDERS.iter().find(|(r, _)| *r == reminder) {
                    ev.alarms.push(*mins);
                }
                for a in m
                    .get("extraAlarms")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_i64)
                {
                    if !ev.alarms.contains(&a) {
                        ev.alarms.push(a);
                    }
                }
                ev.attendees = m
                    .get("attendees")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(Attendee::parse)
                            .collect()
                    })
                    .unwrap_or_default();
            }
        }
        for k in KNOWN {
            m.remove(*k);
        }
        out.push(Stored {
            event: ev,
            calendar_name,
            extras: m,
        });
    }
    Ok((out, bad))
}

/// Writes `calendar.json`.
pub(crate) fn encode(items: &[Stored], local: Zone) -> crate::Result<Vec<u8>> {
    let mut arr = Vec::with_capacity(items.len());
    for st in items {
        let ev = &st.event;
        let zone = if ev.all_day {
            Zone::Floating
        } else {
            resolve_zone(&ev.time_zone).unwrap_or(Zone::Floating)
        };
        let date = |w: i64| (zone.to_utc(w, local) - REFERENCE) as f64;
        let mut m = st.extras.clone();
        m.insert("id".into(), ev.id.clone().into());
        m.insert("title".into(), ev.title.clone().into());
        m.insert("startDate".into(), date(ev.start).into());
        m.insert("endDate".into(), date(ev.end.max(ev.start)).into());
        m.insert("location".into(), ev.location.clone().into());
        m.insert("notes".into(), ev.notes.clone().into());
        m.insert("callURL".into(), ev.url.clone().into());
        m.insert("calendarName".into(), st.calendar_name.clone().into());
        let simple = REPEATS
            .iter()
            .find(|(_, r)| r.eq_ignore_ascii_case(ev.rrule.trim()));
        m.insert(
            "repeatRule".into(),
            simple.map_or(REPEAT_NONE, |(raw, _)| raw).into(),
        );
        let first = ev
            .alarms
            .first()
            .and_then(|a| REMINDERS.iter().find(|(_, m)| m == a));
        m.insert(
            "reminder".into(),
            first.map_or(REMINDER_NONE, |(raw, _)| raw).into(),
        );
        m.insert(
            "attendees".into(),
            ev.attendees
                .iter()
                .map(|a| Value::from(a.display()))
                .collect::<Vec<_>>()
                .into(),
        );
        m.insert("externalSource".into(), ev.source.clone().into());
        if ev.all_day {
            m.insert("allDay".into(), true.into());
        }
        if simple.is_none() && !ev.rrule.trim().is_empty() {
            m.insert("rrule".into(), ev.rrule.clone().into());
        }
        if !ev.exdates.is_empty() {
            m.insert(
                "exceptionDates".into(),
                ev.exdates
                    .iter()
                    .map(|w| Value::from(date(*w)))
                    .collect::<Vec<_>>()
                    .into(),
            );
        }
        let tz = match zone {
            Zone::Fixed(_) => "UTC".to_string(),
            z => z.name(),
        };
        if !tz.is_empty() {
            m.insert("timeZone".into(), tz.into());
        }
        let extra: Vec<i64> = ev
            .alarms
            .iter()
            .skip(usize::from(first.is_some()))
            .copied()
            .collect();
        if !extra.is_empty() {
            m.insert("extraAlarms".into(), extra.into());
        }
        let x = Ext {
            uid: ev.uid.clone(),
            calendar_id: ev.calendar_id.clone(),
            all_day: ev.all_day,
            start: format_wall(ev.start),
            end: format_wall(ev.end),
            time_zone: ev.time_zone.clone(),
            rrule: ev.rrule.clone(),
            exdates: ev.exdates.iter().map(|w| format_wall(*w)).collect(),
            rdates: ev.rdates.iter().map(|w| format_wall(*w)).collect(),
            recurrence_id: ev.recurrence_id.map(format_wall),
            alarms: ev.alarms.clone(),
            status: ev.status.clone(),
            categories: ev.categories.clone(),
            organizer: ev.organizer.clone(),
            attendees: ev.attendees.clone(),
            sequence: ev.sequence,
            created_utc: ev.created_utc,
            last_modified_utc: ev.last_modified_utc,
        };
        m.insert("x42".into(), serde_json::to_value(x)?);
        arr.push(Value::Object(m));
    }
    Ok(serde_json::to_vec_pretty(&arr)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::wall_clock;

    #[test]
    fn reads_mac_file() {
        // Written by the Mac app: 2026-12-21 11:00 in Europe/Vilnius (09:00Z) = 788000400 s after 2001.
        let utc = wall_clock(2026, 12, 21, 9, 0, 0).unwrap();
        let start = (utc - REFERENCE) as f64;
        let json = format!(
            r#"[{{"id":"cal-1","title":"Team stand-up","startDate":{start},"endDate":{},"location":"COM42","notes":"",
            "callURL":"com42://join/daily-standup","calendarName":"Встречи","repeatRule":"Каждый день","reminder":"За 5 минут",
            "attendees":["Max Petrov <max@example.com>"],"externalSource":"local","extraAlarms":[30],"ekIdentifier":"EK1"}},
            {{"id":"x","title":"broken"}}]"#,
            start + 1800.0
        );
        let local = resolve_zone("Europe/Vilnius").unwrap();
        let (items, bad) = decode(json.as_bytes(), local).unwrap();
        assert_eq!(bad, 1);
        let st = &items[0];
        assert_eq!(st.calendar_name, "Meetings");
        assert_eq!(format_wall(st.event.start), "2026-12-21T11:00:00");
        assert_eq!(st.event.end - st.event.start, 1800);
        assert_eq!(st.event.rrule, "FREQ=DAILY");
        assert_eq!(st.event.alarms, vec![5, 30]);
        assert_eq!(st.event.attendees[0].email, "max@example.com");
        assert_eq!(
            st.extras.get("ekIdentifier").and_then(Value::as_str),
            Some("EK1")
        );

        // Written back: the Swift keys keep their meaning, and x42 carries the full model.
        let out = encode(&items, local).unwrap();
        let v: Vec<Value> = serde_json::from_slice(&out).unwrap();
        assert_eq!(v[0]["startDate"].as_f64(), Some(start));
        assert_eq!(v[0]["repeatRule"], "Каждый день");
        assert_eq!(v[0]["reminder"], "За 5 минут");
        assert_eq!(v[0]["extraAlarms"], serde_json::json!([30]));
        assert_eq!(v[0]["ekIdentifier"], "EK1");
        assert!(v[0].get("rrule").is_none());
        let (again, _) = decode(&out, local).unwrap();
        assert_eq!(again[0].event, st.event);
    }
}
