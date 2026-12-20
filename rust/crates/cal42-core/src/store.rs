//! The calendar store: calendars, events and subscriptions in a folder, with undo.
//!
//! Files (all written atomically):
//! * `calendar.json` — the events, in the Mac/iOS format plus an `x42` object per event (see `compat`);
//! * `calendars.json` — calendars with colours, visibility and subscription state (this crate);
//! * `subscriptions.json` — the subscribed addresses as a JSON array of strings (the Mac/iOS format).
//!
//! On wasm32 there is no file system: use [`CalendarStore::in_memory`] / [`CalendarStore::from_snapshot`] and persist
//! [`CalendarStore::snapshot_json`] in browser storage.

use crate::clock::{Clock, SystemClock};
use crate::compat::{self, Stored};
use crate::ics::{export_ics, parse_ics};
use crate::layout::{month_grid, week_days};
use crate::model::{
    Calendar, CalendarKind, Event, ImportReport, Occurrence, RefreshReport, SubscriptionInfo,
};
use crate::rrule::{occurrences_with_overrides, RRule};
use crate::subscription::{normalize_subscription_url, FetchRequest, FetchResponse};
use crate::time::{
    canonical_time_zone, days_range, resolve_zone, system_time_zone, Day, TimeRange, WeekStart,
    Zone, DAY_SECS,
};
use crate::{new_uid, Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const EVENTS_FILE: &str = "calendar.json";
const CALENDARS_FILE: &str = "calendars.json";
const SUBSCRIPTIONS_FILE: &str = "subscriptions.json";
const UNDO_LIMIT: usize = 100;

/// The built-in calendars (ids are the stored names; colours as on the Mac).
pub const BUILT_IN_CALENDARS: &[(&str, &str)] = &[
    ("Work", "#BE185D"),
    ("Meetings", "#4F46E5"),
    ("Personal", "#A16207"),
    ("Family", "#127A3E"),
];

/// Colour for a calendar without one, from its name (the Mac's palette and hash).
pub fn color_for_name(name: &str) -> String {
    if let Some((_, c)) = BUILT_IN_CALENDARS.iter().find(|(n, _)| *n == name) {
        return (*c).to_string();
    }
    const PALETTE: &[&str] = &["#30B0C7", "#FF9500", "#AF52DE", "#A2845E", "#32ADE6"];
    let mut h: i64 = 5381;
    for b in name.bytes() {
        h = (h << 5).wrapping_add(h).wrapping_add(i64::from(b));
    }
    PALETTE[(h.unsigned_abs() % PALETTE.len() as u64) as usize].to_string()
}

/// How a store is opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreOptions {
    /// The user's zone: places floating and all-day times when reading and writing the Mac's `calendar.json`
    /// (whose dates are instants). Default: [`system_time_zone`].
    pub local_time_zone: String,
}

impl Default for StoreOptions {
    fn default() -> Self {
        StoreOptions {
            local_time_zone: system_time_zone(),
        }
    }
}

/// Everything in a store, as plain data (wasm persistence, bindings, backups).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct StoreSnapshot {
    pub calendars: Vec<Calendar>,
    pub events: Vec<Event>,
}

#[derive(Clone)]
struct State {
    calendars: Vec<Calendar>,
    events: Vec<Event>,
}

pub struct CalendarStore {
    dir: Option<PathBuf>,
    local: Zone,
    clock: Arc<dyn Clock>,
    state: State,
    /// Keys of `calendar.json` this crate does not use, by event id.
    extras: HashMap<String, Map<String, Value>>,
    undo: Vec<State>,
    redo: Vec<State>,
}

fn compact(w: i64) -> String {
    crate::time::naive_from_wall(w)
        .format("%Y%m%dT%H%M%S")
        .to_string()
}

fn built_ins() -> Vec<Calendar> {
    BUILT_IN_CALENDARS
        .iter()
        .map(|(n, c)| Calendar {
            id: (*n).into(),
            name: (*n).into(),
            color: (*c).into(),
            kind: CalendarKind::Local,
            visible: true,
            subscription: None,
        })
        .collect()
}

fn host_of(url: &str) -> String {
    url.split("://")
        .nth(1)
        .unwrap_or(url)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(url)
        .to_string()
}

impl CalendarStore {
    /// Opens (or creates) the store in `dir` with the system zone and clock.
    pub fn open(dir: impl AsRef<Path>) -> Result<CalendarStore> {
        Self::open_with(dir, StoreOptions::default(), Arc::new(SystemClock))
    }

    pub fn open_with(
        dir: impl AsRef<Path>,
        options: StoreOptions,
        clock: Arc<dyn Clock>,
    ) -> Result<CalendarStore> {
        let dir = dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir)?;
        let mut store = Self::in_memory(options, clock)?;
        store.dir = Some(dir.clone());
        let cal_path = dir.join(CALENDARS_FILE);
        if cal_path.exists() {
            store.state.calendars = serde_json::from_slice(&std::fs::read(&cal_path)?)?;
        }
        let ev_path = dir.join(EVENTS_FILE);
        if ev_path.exists() {
            let (items, _bad) = compat::decode(&std::fs::read(&ev_path)?, store.local)?;
            for Stored {
                mut event,
                calendar_name,
                extras,
            } in items
            {
                event.calendar_id = store.resolve_calendar(&event.calendar_id, &calendar_name);
                if !extras.is_empty() {
                    store.extras.insert(event.id.clone(), extras);
                }
                store.state.events.push(event);
            }
        }
        let sub_path = dir.join(SUBSCRIPTIONS_FILE);
        if sub_path.exists() {
            let urls: Vec<String> =
                serde_json::from_slice(&std::fs::read(&sub_path)?).unwrap_or_default();
            for u in urls {
                let Ok(url) = normalize_subscription_url(&u) else {
                    continue;
                };
                if !store
                    .state
                    .calendars
                    .iter()
                    .any(|c| c.subscription.as_ref().is_some_and(|s| s.url == url))
                {
                    let name = host_of(&url);
                    store
                        .state
                        .calendars
                        .push(Self::subscription_calendar(&url, &name, "", 60));
                }
            }
        }
        if !cal_path.exists() || !sub_path.exists() {
            store.save_calendars()?;
        }
        Ok(store)
    }

    /// A store without files, starting with the built-in calendars.
    pub fn in_memory(options: StoreOptions, clock: Arc<dyn Clock>) -> Result<CalendarStore> {
        let local = resolve_zone(&options.local_time_zone)
            .filter(|z| *z != Zone::Floating)
            .ok_or_else(|| Error::Invalid(format!("time zone {}", options.local_time_zone)))?;
        Ok(CalendarStore {
            dir: None,
            local,
            clock,
            state: State {
                calendars: built_ins(),
                events: Vec::new(),
            },
            extras: HashMap::new(),
            undo: Vec::new(),
            redo: Vec::new(),
        })
    }

    /// A store without files, from [`CalendarStore::snapshot_json`].
    pub fn from_snapshot(
        json: &str,
        options: StoreOptions,
        clock: Arc<dyn Clock>,
    ) -> Result<CalendarStore> {
        let snap: StoreSnapshot = serde_json::from_str(json)?;
        let mut s = Self::in_memory(options, clock)?;
        s.state = State {
            calendars: snap.calendars,
            events: snap.events,
        };
        Ok(s)
    }

    pub fn snapshot(&self) -> StoreSnapshot {
        StoreSnapshot {
            calendars: self.state.calendars.clone(),
            events: self.state.events.clone(),
        }
    }

    pub fn snapshot_json(&self) -> String {
        serde_json::to_string(&self.snapshot()).unwrap_or_default()
    }

    /// The folder, `None` for an in-memory store.
    pub fn dir(&self) -> Option<String> {
        self.dir.as_ref().map(|d| d.to_string_lossy().into_owned())
    }

    pub fn local_time_zone(&self) -> String {
        self.local.name()
    }

    pub fn set_local_time_zone(&mut self, tz: &str) -> Result<()> {
        self.local = resolve_zone(tz)
            .filter(|z| *z != Zone::Floating)
            .ok_or_else(|| Error::Invalid(format!("time zone {tz}")))?;
        Ok(())
    }

    pub fn now_utc(&self) -> i64 {
        self.clock.now_utc()
    }

    // MARK: persistence

    fn save_events(&self) -> Result<()> {
        let Some(dir) = &self.dir else { return Ok(()) };
        let items: Vec<Stored> = self
            .state
            .events
            .iter()
            .map(|e| Stored {
                event: e.clone(),
                calendar_name: self
                    .calendar_ref(&e.calendar_id)
                    .map_or_else(|| e.calendar_id.clone(), |c| c.name.clone()),
                extras: self.extras.get(&e.id).cloned().unwrap_or_default(),
            })
            .collect();
        crate::fsutil::write_atomic(&dir.join(EVENTS_FILE), &compat::encode(&items, self.local)?)?;
        Ok(())
    }

    fn save_calendars(&self) -> Result<()> {
        let Some(dir) = &self.dir else { return Ok(()) };
        crate::fsutil::write_atomic(
            &dir.join(CALENDARS_FILE),
            &serde_json::to_vec_pretty(&self.state.calendars)?,
        )?;
        let urls: Vec<&str> = self
            .state
            .calendars
            .iter()
            .filter_map(|c| c.subscription.as_ref())
            .map(|s| s.url.as_str())
            .collect();
        crate::fsutil::write_atomic(
            &dir.join(SUBSCRIPTIONS_FILE),
            &serde_json::to_vec_pretty(&urls)?,
        )?;
        Ok(())
    }

    fn save_all(&self) -> Result<()> {
        self.save_calendars()?;
        self.save_events()
    }

    /// Records the state before a change the user can undo.
    fn checkpoint(&mut self) {
        self.undo.push(self.state.clone());
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Takes `target`, but keeps the current subscription calendars and their events (feeds are not undone).
    fn restore(&mut self, mut target: State) -> State {
        let current = self.state.clone();
        let subs: Vec<&Calendar> = current
            .calendars
            .iter()
            .filter(|c| c.is_read_only())
            .collect();
        for s in &subs {
            match target.calendars.iter_mut().find(|c| c.id == s.id) {
                Some(c) => *c = (*s).clone(),
                None => target.calendars.push((*s).clone()),
            }
        }
        let sub_ids: Vec<&str> = subs.iter().map(|c| c.id.as_str()).collect();
        target
            .events
            .retain(|e| !sub_ids.contains(&e.calendar_id.as_str()));
        target.events.extend(
            current
                .events
                .iter()
                .filter(|e| sub_ids.contains(&e.calendar_id.as_str()))
                .cloned(),
        );
        std::mem::replace(&mut self.state, target)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Reverts the last change of calendars or events (subscription refreshes are not undone).
    pub fn undo(&mut self) -> Result<bool> {
        let Some(prev) = self.undo.pop() else {
            return Ok(false);
        };
        let cur = self.restore(prev);
        self.redo.push(cur);
        self.save_all()?;
        Ok(true)
    }

    pub fn redo(&mut self) -> Result<bool> {
        let Some(next) = self.redo.pop() else {
            return Ok(false);
        };
        let cur = self.restore(next);
        self.undo.push(cur);
        self.save_all()?;
        Ok(true)
    }

    // MARK: calendars

    pub fn calendars(&self) -> Vec<Calendar> {
        self.state.calendars.clone()
    }

    fn calendar_ref(&self, id: &str) -> Option<&Calendar> {
        self.state.calendars.iter().find(|c| c.id == id)
    }

    pub fn calendar(&self, id: &str) -> Option<Calendar> {
        self.calendar_ref(id).cloned()
    }

    /// Where new events go: the first visible local calendar ("Work" in a new store).
    pub fn default_calendar_id(&self) -> String {
        let locals = || {
            self.state
                .calendars
                .iter()
                .filter(|c| c.kind == CalendarKind::Local)
        };
        locals()
            .find(|c| c.visible)
            .or_else(|| locals().next())
            .map(|c| c.id.clone())
            .unwrap_or_default()
    }

    /// Calendar id for a stored event: its `x42` id when known, else by name (creating a local calendar).
    fn resolve_calendar(&mut self, id: &str, name: &str) -> String {
        if !id.is_empty() && self.calendar_ref(id).is_some() {
            return id.to_string();
        }
        if let Some(c) = self
            .state
            .calendars
            .iter()
            .find(|c| c.id == name)
            .or_else(|| self.state.calendars.iter().find(|c| c.name == name))
        {
            return c.id.clone();
        }
        let new_id = if id.is_empty() {
            name.to_string()
        } else {
            id.to_string()
        };
        self.state.calendars.push(Calendar {
            id: new_id.clone(),
            name: name.to_string(),
            color: color_for_name(name),
            kind: CalendarKind::Local,
            visible: true,
            subscription: None,
        });
        new_id
    }

    fn valid_color(color: &str, name: &str) -> String {
        let c = color.trim();
        let ok =
            c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit());
        if ok {
            c.to_ascii_uppercase()
        } else {
            color_for_name(name)
        }
    }

    /// A new local calendar (`color` "#RRGGBB"; "" picks one from the name).
    pub fn add_calendar(&mut self, name: &str, color: &str) -> Result<Calendar> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("calendar name is empty".into()));
        }
        self.checkpoint();
        let cal = Calendar {
            id: new_uid(),
            name: name.into(),
            color: Self::valid_color(color, name),
            kind: CalendarKind::Local,
            visible: true,
            subscription: None,
        };
        self.state.calendars.push(cal.clone());
        self.save_calendars()?;
        Ok(cal)
    }

    /// Changes name, colour and visibility (and a subscription's refresh interval). Kind and address stay.
    pub fn update_calendar(&mut self, cal: &Calendar) -> Result<Calendar> {
        let i = self
            .state
            .calendars
            .iter()
            .position(|c| c.id == cal.id)
            .ok_or_else(|| Error::NotFound(cal.id.clone()))?;
        let name = cal.name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("calendar name is empty".into()));
        }
        self.checkpoint();
        let c = &mut self.state.calendars[i];
        c.name = name.into();
        c.color = Self::valid_color(&cal.color, name);
        c.visible = cal.visible;
        if let (Some(s), Some(new)) = (c.subscription.as_mut(), cal.subscription.as_ref()) {
            s.refresh_minutes = new.refresh_minutes.max(0);
        }
        let out = c.clone();
        self.save_all()?;
        Ok(out)
    }

    pub fn set_calendar_visible(&mut self, id: &str, visible: bool) -> Result<()> {
        let mut c = self
            .calendar(id)
            .ok_or_else(|| Error::NotFound(id.into()))?;
        c.visible = visible;
        self.update_calendar(&c).map(|_| ())
    }

    /// Removes a calendar (local or subscription) with its events; returns how many events went.
    pub fn remove_calendar(&mut self, id: &str) -> Result<u32> {
        if self.calendar_ref(id).is_none() {
            return Err(Error::NotFound(id.into()));
        }
        self.checkpoint();
        self.state.calendars.retain(|c| c.id != id);
        let before = self.state.events.len();
        self.state.events.retain(|e| e.calendar_id != id);
        let removed = (before - self.state.events.len()) as u32;
        self.save_all()?;
        Ok(removed)
    }

    // MARK: events

    pub fn events(&self) -> Vec<Event> {
        self.state.events.clone()
    }

    /// Events of one calendar.
    pub fn events_in_calendar(&self, calendar_id: &str) -> Vec<Event> {
        self.state
            .events
            .iter()
            .filter(|e| e.calendar_id == calendar_id)
            .cloned()
            .collect()
    }

    pub fn event(&self, id: &str) -> Option<Event> {
        self.state.events.iter().find(|e| e.id == id).cloned()
    }

    fn writable_calendar(&self, id: &str) -> Result<&Calendar> {
        let c = self
            .calendar_ref(id)
            .ok_or_else(|| Error::NotFound(format!("calendar {id}")))?;
        if c.is_read_only() {
            return Err(Error::ReadOnly(format!(
                "calendar {} is a subscription",
                c.name
            )));
        }
        Ok(c)
    }

    /// Checks and normalizes an event for storing (zone name, all-day midnights, end ≥ start, RRULE).
    fn normalize(&self, ev: &mut Event) -> Result<()> {
        if ev.all_day {
            ev.time_zone.clear();
            ev.start = Day::from_wall(ev.start).midnight();
            ev.end = Day::from_wall(ev.end + DAY_SECS - 1)
                .midnight()
                .max(ev.start + DAY_SECS);
            ev.exdates = ev
                .exdates
                .iter()
                .map(|w| Day::from_wall(*w).midnight())
                .collect();
        } else {
            ev.time_zone = canonical_time_zone(&ev.time_zone)
                .ok_or_else(|| Error::Invalid(format!("time zone {}", ev.time_zone)))?;
            if ev.end < ev.start {
                return Err(Error::Invalid("the event ends before it starts".into()));
            }
        }
        if !ev.rrule.trim().is_empty() {
            let r = RRule::parse(&ev.rrule)?;
            ev.rrule = r.to_rrule_string();
        }
        ev.exdates.sort();
        ev.exdates.dedup();
        ev.rdates.sort();
        ev.rdates.dedup();
        Ok(())
    }

    /// Adds an event. An empty `id` gets a new UID; an empty `calendar_id` the default calendar.
    pub fn add_event(&mut self, ev: &Event) -> Result<Event> {
        let mut ev = ev.clone();
        if ev.calendar_id.is_empty() {
            ev.calendar_id = self.default_calendar_id();
        }
        self.writable_calendar(&ev.calendar_id)?;
        if ev.id.is_empty() {
            ev.id = if ev.uid.is_empty() || self.event(&ev.uid).is_some() {
                new_uid()
            } else {
                ev.uid.clone()
            };
        } else if self.event(&ev.id).is_some() {
            return Err(Error::Invalid(format!("event id {} exists", ev.id)));
        }
        if ev.uid.is_empty() {
            ev.uid = ev.id.clone();
        }
        self.normalize(&mut ev)?;
        let now = self.now_utc();
        if ev.created_utc == 0 {
            ev.created_utc = now;
        }
        ev.last_modified_utc = now;
        if ev.source.is_empty() {
            ev.source = "local".into();
        }
        self.checkpoint();
        self.state.events.push(ev.clone());
        self.save_events()?;
        Ok(ev)
    }

    /// Replaces an event (same `id`). Raises `SEQUENCE` and `LAST-MODIFIED`.
    pub fn update_event(&mut self, ev: &Event) -> Result<Event> {
        let i = self
            .state
            .events
            .iter()
            .position(|e| e.id == ev.id)
            .ok_or_else(|| Error::NotFound(ev.id.clone()))?;
        let old = self.state.events[i].clone();
        self.writable_calendar(&old.calendar_id)?;
        let mut ev = ev.clone();
        if ev.calendar_id.is_empty() {
            ev.calendar_id = old.calendar_id.clone();
        }
        self.writable_calendar(&ev.calendar_id)?;
        self.normalize(&mut ev)?;
        if ev.uid.is_empty() {
            ev.uid = old.uid.clone();
        }
        ev.created_utc = old.created_utc;
        ev.sequence = ev.sequence.max(old.sequence) + 1;
        ev.last_modified_utc = self.now_utc();
        if ev == old {
            return Ok(old);
        }
        self.checkpoint();
        // Changed instances follow their series to another calendar.
        if ev.calendar_id != old.calendar_id && old.recurrence_id.is_none() {
            for e in self.state.events.iter_mut().filter(|e| {
                e.uid == old.uid && e.recurrence_id.is_some() && e.calendar_id == old.calendar_id
            }) {
                e.calendar_id = ev.calendar_id.clone();
            }
        }
        self.state.events[i] = ev.clone();
        self.save_events()?;
        Ok(ev)
    }

    /// Deletes an event; deleting a series also deletes its changed instances.
    pub fn delete_event(&mut self, id: &str) -> Result<()> {
        let ev = self.event(id).ok_or_else(|| Error::NotFound(id.into()))?;
        self.writable_calendar(&ev.calendar_id)?;
        self.checkpoint();
        self.state.events.retain(|e| {
            e.id != id
                && !(ev.recurrence_id.is_none()
                    && e.uid == ev.uid
                    && e.calendar_id == ev.calendar_id
                    && e.recurrence_id.is_some())
        });
        self.extras.remove(id);
        self.save_events()
    }

    /// Moves an event (a whole series) to start at `new_start` (wall clock in its zone), keeping its length.
    pub fn move_event(&mut self, id: &str, new_start: i64) -> Result<Event> {
        let mut ev = self.event(id).ok_or_else(|| Error::NotFound(id.into()))?;
        let delta = new_start - ev.start;
        let shift = |w: &mut i64| *w += delta;
        ev.start += delta;
        ev.end += delta;
        if ev.recurrence_id.is_none() {
            ev.exdates.iter_mut().for_each(shift);
            ev.rdates.iter_mut().for_each(|w| *w += delta);
        }
        self.update_event(&ev)
    }

    /// Changes the end (wall clock in the event's zone); it must not be before the start.
    pub fn resize_event(&mut self, id: &str, new_end: i64) -> Result<Event> {
        let mut ev = self.event(id).ok_or_else(|| Error::NotFound(id.into()))?;
        if new_end < ev.start {
            return Err(Error::Invalid("the event ends before it starts".into()));
        }
        ev.end = new_end;
        self.update_event(&ev)
    }

    pub fn move_event_to_calendar(&mut self, id: &str, calendar_id: &str) -> Result<Event> {
        let mut ev = self.event(id).ok_or_else(|| Error::NotFound(id.into()))?;
        ev.calendar_id = calendar_id.into();
        self.update_event(&ev)
    }

    fn master_of(&self, id: &str) -> Result<Event> {
        let ev = self.event(id).ok_or_else(|| Error::NotFound(id.into()))?;
        if ev.recurrence_id.is_none() {
            return Ok(ev);
        }
        self.state
            .events
            .iter()
            .find(|e| {
                e.uid == ev.uid && e.calendar_id == ev.calendar_id && e.recurrence_id.is_none()
            })
            .cloned()
            .ok_or_else(|| Error::NotFound(format!("series of {id}")))
    }

    fn override_index(&self, master: &Event, rid: i64) -> Option<usize> {
        self.state.events.iter().position(|e| {
            e.uid == master.uid
                && e.calendar_id == master.calendar_id
                && e.recurrence_id == Some(rid)
        })
    }

    /// Deletes one instance of a series ("this event only"): adds an `EXDATE` and drops a changed copy.
    /// `event_id` may be the series or a changed instance; `recurrence_id` is [`Occurrence::recurrence_id`].
    pub fn delete_occurrence(&mut self, event_id: &str, recurrence_id: i64) -> Result<()> {
        let mut master = self.master_of(event_id)?;
        self.writable_calendar(&master.calendar_id)?;
        if !master.is_recurring() {
            return self.delete_event(&master.id);
        }
        self.checkpoint();
        if let Some(i) = self.override_index(&master, recurrence_id) {
            self.state.events.remove(i);
        }
        master.exdates.push(recurrence_id);
        self.normalize(&mut master)?;
        master.sequence += 1;
        master.last_modified_utc = self.now_utc();
        if let Some(m) = self.state.events.iter_mut().find(|e| e.id == master.id) {
            *m = master;
        }
        self.save_events()
    }

    /// Changes one instance of a series ("this event only"). `changes` supplies title, times and the other fields;
    /// the result is a changed instance (`RECURRENCE-ID`) stored next to the series.
    pub fn update_occurrence(
        &mut self,
        event_id: &str,
        recurrence_id: i64,
        changes: &Event,
    ) -> Result<Event> {
        let master = self.master_of(event_id)?;
        self.writable_calendar(&master.calendar_id)?;
        if !master.is_recurring() {
            let mut ev = changes.clone();
            ev.id = master.id.clone();
            return self.update_event(&ev);
        }
        let mut ov = changes.clone();
        ov.uid = master.uid.clone();
        ov.calendar_id = master.calendar_id.clone();
        ov.recurrence_id = Some(recurrence_id);
        ov.all_day = master.all_day;
        ov.rrule.clear();
        ov.exdates.clear();
        ov.rdates.clear();
        ov.source = master.source.clone();
        self.normalize(&mut ov)?;
        ov.last_modified_utc = self.now_utc();
        self.checkpoint();
        match self.override_index(&master, recurrence_id) {
            Some(i) => {
                let old = &self.state.events[i];
                ov.id = old.id.clone();
                ov.created_utc = old.created_utc;
                ov.sequence = old.sequence + 1;
                self.state.events[i] = ov.clone();
            }
            None => {
                ov.id = format!("{}@{}", master.uid, compact(recurrence_id));
                if self.event(&ov.id).is_some() {
                    ov.id = new_uid();
                }
                ov.created_utc = ov.last_modified_utc;
                ov.sequence = master.sequence;
                self.state.events.push(ov.clone());
            }
        }
        self.save_events()?;
        Ok(ov)
    }

    /// "This and following events": ends the series before `recurrence_id` and returns a new series starting there
    /// (same rule, new UID). Changed instances from that point move to the new series.
    pub fn split_series(&mut self, event_id: &str, recurrence_id: i64) -> Result<Event> {
        let mut master = self.master_of(event_id)?;
        self.writable_calendar(&master.calendar_id)?;
        let mut rule = RRule::parse(&master.rrule)?;
        if recurrence_id <= master.start {
            return Ok(master);
        }
        let zone = if master.all_day {
            Zone::Floating
        } else {
            resolve_zone(&master.time_zone).unwrap_or(Zone::Floating)
        };
        // How many instances the old part keeps (for COUNT).
        // COUNT counts the rule's instances, deleted ones included.
        let bare = Event {
            exdates: Vec::new(),
            rdates: Vec::new(),
            ..master.clone()
        };
        let before = crate::rrule::first_starts(&bare, usize::MAX)
            .into_iter()
            .filter(|w| *w < recurrence_id)
            .count() as u32;
        let mut new = master.clone();
        new.id = new_uid();
        new.uid = new.id.clone();
        let delta = recurrence_id - master.start;
        new.start = recurrence_id;
        new.end += delta;
        new.exdates.retain(|w| *w >= recurrence_id);
        new.rdates.retain(|w| *w >= recurrence_id);
        new.sequence = 0;
        let mut tail = rule.clone();
        if let Some(c) = rule.count {
            tail.count = Some(c.saturating_sub(before).max(1));
            rule.count = Some(before.max(1));
        } else {
            rule.until = if master.all_day {
                crate::time::naive_from_wall(recurrence_id - DAY_SECS)
                    .format("%Y%m%d")
                    .to_string()
            } else if zone == Zone::Floating {
                compact(recurrence_id - 1)
            } else {
                format!("{}Z", compact(zone.to_utc(recurrence_id, Zone::Utc) - 1))
            };
        }
        new.rrule = tail.to_rrule_string();
        master.rrule = rule.to_rrule_string();
        master.exdates.retain(|w| *w < recurrence_id);
        master.rdates.retain(|w| *w < recurrence_id);
        master.sequence += 1;
        let now = self.now_utc();
        master.last_modified_utc = now;
        new.created_utc = now;
        new.last_modified_utc = now;
        self.checkpoint();
        for e in self.state.events.iter_mut() {
            if e.uid == master.uid
                && e.calendar_id == master.calendar_id
                && e.recurrence_id.is_some_and(|r| r >= recurrence_id)
            {
                e.uid = new.uid.clone();
                e.id = format!("{}@{}", new.uid, compact(e.recurrence_id.unwrap_or(0)));
            }
        }
        if let Some(m) = self.state.events.iter_mut().find(|e| e.id == master.id) {
            *m = master;
        }
        self.state.events.push(new.clone());
        self.save_events()?;
        Ok(new)
    }

    /// Events whose title, location, notes, URL, categories or participants contain `query` (case-insensitive),
    /// in start order. An empty query finds nothing.
    pub fn search(&self, query: &str) -> Vec<Event> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<Event> = self
            .state
            .events
            .iter()
            .filter(|e| {
                [&e.title, &e.location, &e.notes, &e.url]
                    .iter()
                    .any(|f| f.to_lowercase().contains(&q))
                    || e.categories.iter().any(|c| c.to_lowercase().contains(&q))
                    || e.attendees.iter().chain(e.organizer.iter()).any(|a| {
                        a.name.to_lowercase().contains(&q) || a.email.to_lowercase().contains(&q)
                    })
            })
            .cloned()
            .collect();
        out.sort_by_key(|e| e.start);
        out
    }

    // MARK: queries

    /// Instances overlapping `[start_utc, end_utc)`, sorted by start (all-day first at equal starts), with calendar
    /// colours. `display_tz` is the viewer's zone. `only_visible` skips hidden calendars.
    pub fn occurrences_in_range(
        &self,
        start_utc: i64,
        end_utc: i64,
        display_tz: &str,
        only_visible: bool,
    ) -> Vec<Occurrence> {
        let colors: HashMap<&str, (&str, bool)> = self
            .state
            .calendars
            .iter()
            .map(|c| (c.id.as_str(), (c.color.as_str(), c.visible)))
            .collect();
        let shown = |cal: &str| !only_visible || colors.get(cal).is_none_or(|c| c.1);
        let mut overrides: HashMap<(&str, &str), Vec<Event>> = HashMap::new();
        for e in self
            .state
            .events
            .iter()
            .filter(|e| e.recurrence_id.is_some())
        {
            overrides
                .entry((e.uid.as_str(), e.calendar_id.as_str()))
                .or_default()
                .push(e.clone());
        }
        let mut out = Vec::new();
        for e in self.state.events.iter().filter(|e| shown(&e.calendar_id)) {
            if e.recurrence_id.is_some() {
                let has_master = self.state.events.iter().any(|m| {
                    m.uid == e.uid && m.calendar_id == e.calendar_id && m.recurrence_id.is_none()
                });
                if !has_master {
                    out.extend(occurrences_with_overrides(
                        e,
                        &[],
                        start_utc,
                        end_utc,
                        display_tz,
                    ));
                }
                continue;
            }
            let ovs = overrides
                .get(&(e.uid.as_str(), e.calendar_id.as_str()))
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            out.extend(occurrences_with_overrides(
                e, ovs, start_utc, end_utc, display_tz,
            ));
        }
        for o in &mut out {
            o.color = colors
                .get(o.calendar_id.as_str())
                .map_or_else(|| color_for_name(&o.calendar_id), |c| c.0.to_string());
        }
        out.sort_by(|a, b| {
            a.start_utc
                .cmp(&b.start_utc)
                .then(b.all_day.cmp(&a.all_day))
                .then(a.title.cmp(&b.title))
        });
        out.truncate(crate::rrule::MAX_OCCURRENCES);
        out
    }

    /// Visible instances on one day.
    pub fn occurrences_on_day(&self, day: Day, display_tz: &str) -> Vec<Occurrence> {
        let r = days_range(day, 1, display_tz);
        self.occurrences_in_range(r.start_utc, r.end_utc, display_tz, true)
    }

    /// Visible instances in the week containing `day`.
    pub fn occurrences_in_week(
        &self,
        day: Day,
        week_start: WeekStart,
        display_tz: &str,
    ) -> Vec<Occurrence> {
        let r = days_range(week_days(day, week_start)[0], 7, display_tz);
        self.occurrences_in_range(r.start_utc, r.end_utc, display_tz, true)
    }

    /// Visible instances in the month grid (including the leading and trailing days of other months).
    pub fn occurrences_in_month(
        &self,
        year: i32,
        month: u32,
        week_start: WeekStart,
        display_tz: &str,
    ) -> Vec<Occurrence> {
        let r = month_range(year, month, week_start, display_tz);
        self.occurrences_in_range(r.start_utc, r.end_utc, display_tz, true)
    }

    /// Visible timed instances overlapping a proposed time (shown while editing), except those of `excluding_event_id`.
    pub fn conflicts(
        &self,
        start_utc: i64,
        end_utc: i64,
        display_tz: &str,
        excluding_event_id: &str,
    ) -> Vec<Occurrence> {
        let ex_uid = self
            .event(excluding_event_id)
            .map(|e| e.uid)
            .unwrap_or_default();
        self.occurrences_in_range(start_utc, end_utc, display_tz, true)
            .into_iter()
            .filter(|o| !o.all_day && o.event_id != excluding_event_id && o.status != "CANCELLED")
            .filter(|o| {
                ex_uid.is_empty() || self.event(&o.event_id).is_none_or(|e| e.uid != ex_uid)
            })
            .filter(|o| o.end_utc > start_utc && o.start_utc < end_utc)
            .collect()
    }

    // MARK: interchange

    /// Imports `.ics` text into `calendar_id` (`None`: the calendar named in `X-OFF42-CALENDAR` when it exists, else
    /// the default one). An event with the same UID (and instance) is replaced when the file's `SEQUENCE` is not
    /// lower (and, at the same sequence, its `LAST-MODIFIED` is not older); it keeps its calendar.
    /// Undo reverts the whole import.
    pub fn import_ics(&mut self, text: &str, calendar_id: Option<&str>) -> Result<ImportReport> {
        if let Some(id) = calendar_id {
            self.writable_calendar(id)?;
        }
        let parsed = parse_ics(text);
        let mut report = ImportReport {
            warnings: parsed.warnings.clone(),
            ..Default::default()
        };
        if parsed.events.is_empty() {
            return Ok(report);
        }
        let now = self.now_utc();
        self.checkpoint();
        for mut ev in parsed.events {
            let existing = self.state.events.iter().position(|e| {
                e.uid == ev.uid
                    && e.recurrence_id == ev.recurrence_id
                    && self
                        .calendar_ref(&e.calendar_id)
                        .is_some_and(|c| !c.is_read_only())
                    && calendar_id.is_none_or(|id| id == e.calendar_id)
            });
            if let Some(i) = existing {
                let old = &self.state.events[i];
                let older = ev.sequence < old.sequence
                    || (ev.sequence == old.sequence
                        && ev.last_modified_utc > 0
                        && old.last_modified_utc > ev.last_modified_utc);
                if older {
                    report.skipped += 1;
                    continue;
                }
                ev.id = old.id.clone();
                ev.calendar_id = old.calendar_id.clone();
                ev.source = old.source.clone();
                ev.created_utc = if ev.created_utc > 0 {
                    ev.created_utc
                } else {
                    old.created_utc
                };
                if ev.last_modified_utc == 0 {
                    ev.last_modified_utc = now;
                }
                if self.normalize(&mut ev).is_err() {
                    ev.rrule.clear();
                }
                report.updated += 1;
                report.event_ids.push(ev.id.clone());
                self.state.events[i] = ev;
            } else {
                let named = self
                    .state
                    .calendars
                    .iter()
                    .find(|c| {
                        !c.is_read_only() && (c.id == ev.calendar_id || c.name == ev.calendar_id)
                    })
                    .map(|c| c.id.clone());
                ev.calendar_id = calendar_id
                    .map(str::to_string)
                    .or(named)
                    .unwrap_or_else(|| self.default_calendar_id());
                if self.state.events.iter().any(|e| e.id == ev.id) {
                    ev.id = new_uid();
                }
                if ev.created_utc == 0 {
                    ev.created_utc = now;
                }
                if ev.last_modified_utc == 0 {
                    ev.last_modified_utc = now;
                }
                ev.source = "local".into();
                if self.normalize(&mut ev).is_err() {
                    report
                        .warnings
                        .push(format!("\"{}\": unreadable repeat rule dropped", ev.title));
                    ev.rrule.clear();
                }
                report.added += 1;
                report.event_ids.push(ev.id.clone());
                self.state.events.push(ev);
            }
        }
        self.save_events()?;
        Ok(report)
    }

    /// Events with calendar names in `calendar_id` (for `X-OFF42-CALENDAR`).
    fn for_export<'a>(&self, events: impl Iterator<Item = &'a Event>) -> Vec<Event> {
        events
            .map(|e| {
                let mut e = e.clone();
                if let Some(c) = self.calendar_ref(&e.calendar_id) {
                    e.calendar_id = c.name.clone();
                }
                e
            })
            .collect()
    }

    /// One calendar as `.ics` (named with `X-WR-CALNAME`).
    pub fn export_calendar_ics(&self, calendar_id: &str) -> Result<String> {
        let cal = self
            .calendar_ref(calendar_id)
            .ok_or_else(|| Error::NotFound(calendar_id.into()))?;
        let events = self.for_export(
            self.state
                .events
                .iter()
                .filter(|e| e.calendar_id == calendar_id),
        );
        Ok(export_ics(&events, &cal.name, self.now_utc()))
    }

    /// Every event of every calendar as one `.ics`.
    pub fn export_all_ics(&self) -> String {
        export_ics(
            &self.for_export(self.state.events.iter()),
            "",
            self.now_utc(),
        )
    }

    /// One event (with its changed instances when it is a series) as `.ics`.
    pub fn export_event_ics(&self, event_id: &str) -> Result<String> {
        let ev = self
            .event(event_id)
            .ok_or_else(|| Error::NotFound(event_id.into()))?;
        let events = self.for_export(self.state.events.iter().filter(|e| {
            e.id == ev.id
                || (ev.recurrence_id.is_none()
                    && e.uid == ev.uid
                    && e.calendar_id == ev.calendar_id
                    && e.recurrence_id.is_some())
        }));
        Ok(export_ics(&events, "", self.now_utc()))
    }

    // MARK: subscriptions

    fn subscription_calendar(url: &str, name: &str, color: &str, refresh_minutes: i64) -> Calendar {
        let name = if name.trim().is_empty() {
            host_of(url)
        } else {
            name.trim().to_string()
        };
        Calendar {
            id: new_uid(),
            color: Self::valid_color(color, &name),
            name,
            kind: CalendarKind::Subscription,
            visible: true,
            subscription: Some(SubscriptionInfo {
                url: url.into(),
                refresh_minutes: refresh_minutes.max(0),
                ..Default::default()
            }),
        }
    }

    /// Subscribes to a `webcal://`/`https://` address (not fetched yet: call `refresh_subscription` or fetch with
    /// `subscription_request`). `name` "" = the host until the feed names itself; `refresh_minutes` 0 = manual.
    pub fn add_subscription(
        &mut self,
        url: &str,
        name: &str,
        color: &str,
        refresh_minutes: i64,
    ) -> Result<Calendar> {
        let url = normalize_subscription_url(url)?;
        if let Some(c) = self
            .state
            .calendars
            .iter()
            .find(|c| c.subscription.as_ref().is_some_and(|s| s.url == url))
        {
            return Ok(c.clone());
        }
        self.checkpoint();
        let cal = Self::subscription_calendar(&url, name, color, refresh_minutes);
        self.state.calendars.push(cal.clone());
        self.save_calendars()?;
        Ok(cal)
    }

    fn subscription_ref(&self, calendar_id: &str) -> Result<&SubscriptionInfo> {
        self.calendar_ref(calendar_id)
            .ok_or_else(|| Error::NotFound(calendar_id.into()))?
            .subscription
            .as_ref()
            .ok_or_else(|| Error::Invalid(format!("{calendar_id} is not a subscription")))
    }

    /// The conditional GET for a subscription.
    pub fn subscription_request(&self, calendar_id: &str) -> Result<FetchRequest> {
        let s = self.subscription_ref(calendar_id)?;
        Ok(FetchRequest {
            url: s.url.clone(),
            if_none_match: s.etag.clone(),
            if_modified_since: s.last_modified.clone(),
        })
    }

    /// Subscriptions whose refresh interval has passed (or that were never fetched).
    pub fn subscriptions_due(&self) -> Vec<String> {
        let now = self.now_utc();
        self.state
            .calendars
            .iter()
            .filter_map(|c| c.subscription.as_ref().map(|s| (c, s)))
            .filter(|(_, s)| {
                s.last_fetched_utc == 0
                    || (s.refresh_minutes > 0 && now - s.last_fetched_utc >= s.refresh_minutes * 60)
            })
            .map(|(c, _)| c.id.clone())
            .collect()
    }

    /// Takes a fetched response: 200 replaces all events of the calendar with the feed's; 304 only records the time;
    /// anything else records the error and keeps the events.
    pub fn apply_subscription_response(
        &mut self,
        calendar_id: &str,
        resp: &FetchResponse,
    ) -> Result<RefreshReport> {
        self.subscription_ref(calendar_id)?;
        let now = self.now_utc();
        let mut report = RefreshReport {
            calendar_id: calendar_id.into(),
            http_status: resp.status,
            ..Default::default()
        };
        let ci = self
            .state
            .calendars
            .iter()
            .position(|c| c.id == calendar_id)
            .unwrap_or(0);
        match resp.status {
            200 => {
                let parsed = parse_ics(&resp.body);
                if parsed.events.is_empty() && !resp.body.contains("BEGIN:VCALENDAR") {
                    report.status = "failed".into();
                    report.error = "the address did not return a calendar".into();
                } else {
                    self.state.events.retain(|e| e.calendar_id != calendar_id);
                    let mut ids = std::collections::HashSet::new();
                    for mut ev in parsed.events {
                        ev.calendar_id = calendar_id.into();
                        ev.source = "ics-url".into();
                        ev.id = format!("{calendar_id}/{}", ev.id);
                        if !ids.insert(ev.id.clone()) {
                            continue;
                        }
                        if self.normalize(&mut ev).is_err() {
                            ev.rrule.clear();
                        }
                        self.state.events.push(ev);
                    }
                    report.events = ids.len() as u32;
                    report.status = "updated".into();
                    let cal = &mut self.state.calendars[ci];
                    if let Some(s) = cal.subscription.as_mut() {
                        s.etag = resp.etag.clone();
                        s.last_modified = resp.last_modified.clone();
                    }
                    if !parsed.name.is_empty()
                        && cal.name
                            == host_of(
                                &cal.subscription
                                    .as_ref()
                                    .map(|s| s.url.clone())
                                    .unwrap_or_default(),
                            )
                    {
                        cal.name = parsed.name;
                    }
                }
            }
            304 => {
                report.status = "not-modified".into();
                report.events = self
                    .state
                    .events
                    .iter()
                    .filter(|e| e.calendar_id == calendar_id)
                    .count() as u32;
            }
            s => {
                report.status = "failed".into();
                report.error = format!("HTTP {s}");
            }
        }
        if let Some(s) = self.state.calendars[ci].subscription.as_mut() {
            if report.status == "failed" {
                s.last_error = report.error.clone();
            } else {
                s.last_error.clear();
                s.last_fetched_utc = now;
            }
        }
        self.save_all()?;
        Ok(report)
    }

    /// Fetches and applies one subscription. Network failures are reported (status "failed"), not returned as errors.
    #[cfg(feature = "net")]
    pub fn refresh_subscription(&mut self, calendar_id: &str) -> Result<RefreshReport> {
        let req = self.subscription_request(calendar_id)?;
        match crate::subscription::fetch(&req) {
            Ok(resp) => self.apply_subscription_response(calendar_id, &resp),
            Err(e) => {
                let msg = e.to_string();
                if let Some(s) = self
                    .state
                    .calendars
                    .iter_mut()
                    .find(|c| c.id == calendar_id)
                    .and_then(|c| c.subscription.as_mut())
                {
                    s.last_error = msg.clone();
                }
                self.save_calendars()?;
                Ok(RefreshReport {
                    calendar_id: calendar_id.into(),
                    status: "failed".into(),
                    error: msg,
                    ..Default::default()
                })
            }
        }
    }

    /// Refreshes every subscription that is due.
    #[cfg(feature = "net")]
    pub fn refresh_due_subscriptions(&mut self) -> Vec<RefreshReport> {
        self.subscriptions_due()
            .into_iter()
            .map(|id| {
                self.refresh_subscription(&id)
                    .unwrap_or_else(|e| RefreshReport {
                        calendar_id: id,
                        status: "failed".into(),
                        error: e.to_string(),
                        ..Default::default()
                    })
            })
            .collect()
    }
}

/// The UTC span of a month view's grid (whole weeks).
pub fn month_range(year: i32, month: u32, week_start: WeekStart, display_tz: &str) -> TimeRange {
    let grid = month_grid(year, month, week_start, false);
    match grid.first().and_then(|r| r.first()) {
        Some(first) => days_range(*first, (grid.len() * 7) as u32, display_tz),
        None => TimeRange {
            start_utc: 0,
            end_utc: 0,
        },
    }
}

/// The UTC span of the week containing `day`.
pub fn week_range(day: Day, week_start: WeekStart, display_tz: &str) -> TimeRange {
    days_range(day.start_of_week(week_start), 7, display_tz)
}
