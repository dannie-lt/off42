//! CAL42, the OFF42 calendar on Windows and Linux: a `pane42::PaneApp` over `cal42-core`.
//!
//! Day, week and month views, calendars with colours and visibility, events with repetition, alerts, time zones and
//! COM42 call links, `.ics` import and export, read-only subscriptions (webcal/https), quick add, search and
//! Undo/Redo. Data lives in `<local data>/CAL42` (`calendar.json`, `calendars.json`, `subscriptions.json`), or in
//! `$OFF42_DATA_DIR/CAL42` when that variable is set. Accounts (CalDAV, Google, Exchange) are not supported off Apple.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use cal42_core::time::{local_to_utc, system_time_zone, utc_to_local};
use cal42_core::{
    all_day_banners, call, day_layout, month_grid, parse_quick_add, week_days, CalendarKind, CalendarStore, Clock, Day,
    Event as CalEvent, FetchRequest, FetchResponse, Occurrence, StoreOptions, SystemClock, WeekStart,
};
use pane42::{
    hex_color, Block, Button, ButtonStyle, CalColumn, CalItem, CalMode, CalendarView, Column, Dialog, Effect, Event,
    Field, FieldKind, FileFilter, Menu, MenuItem, MiniMonth, MonthCell, PaneApp, Row, Screen, Segmented, TextInput,
    TextStyle, TopBar,
};

pub mod dates;

pub(crate) fn t(s: &str) -> String {
    suite42_app::localization::text(s)
}

/// Translates `s`, then fills `{name}` placeholders.
pub(crate) fn tf(s: &str, args: &[(&str, String)]) -> String {
    let mut out = t(s);
    for (k, v) in args {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

pub(crate) fn tc(s: &str, count: usize) -> String {
    suite42_app::localization::count_text(s, count)
}

fn language() -> String {
    suite42_app::localization::current().code.to_string()
}

/// `$OFF42_DATA_DIR/CAL42`, else `<local data>/CAL42`.
pub fn data_dir() -> Option<PathBuf> {
    let base = std::env::var_os("OFF42_DATA_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(suite42_app::storage::local_data)?;
    Some(base.join("CAL42"))
}

/// The computer's IANA zone (Windows names mapped by `iana-time-zone`).
pub fn local_zone() -> String {
    iana_time_zone::get_timezone()
        .ok()
        .filter(|z| cal42_core::time::is_valid_time_zone(z))
        .unwrap_or_else(system_time_zone)
}

const REPEATS: [(&str, &str); 6] = [
    ("Never", ""),
    ("Every Day", "FREQ=DAILY"),
    ("Every Weekday", "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"),
    ("Every Week", "FREQ=WEEKLY"),
    ("Every Month", "FREQ=MONTHLY"),
    ("Every Year", "FREQ=YEARLY"),
];
const ALERTS: [(&str, Option<i64>); 7] = [
    ("None", None),
    ("At time of event", Some(0)),
    ("5 minutes before", Some(5)),
    ("15 minutes before", Some(15)),
    ("30 minutes before", Some(30)),
    ("1 hour before", Some(60)),
    ("1 day before", Some(1440)),
];
const COLORS: [&str; 8] = ["#BE185D", "#4F46E5", "#A16207", "#127A3E", "#0F7C86", "#E11D48", "#D97706", "#6A2BD9"];

/// The open event editor.
#[derive(Clone, Debug, Default, PartialEq)]
struct Editor {
    /// Event being edited (`None` = new) and the instance's recurrence id when one occurrence of a series was opened.
    event_id: Option<String>,
    recurrence_id: Option<i64>,
    title: String,
    calendar: usize,
    all_day: bool,
    start_date: String,
    start_time: String,
    end_date: String,
    end_time: String,
    time_zone: String,
    repeat: usize,
    /// A repetition rule that is not one of `REPEATS` (kept as it is).
    custom_rule: String,
    alert: usize,
    location: String,
    url: String,
    notes: String,
    error: String,
}

#[derive(Clone, Debug, PartialEq)]
enum Modal {
    Details(String),
    NewCalendar { id: Option<String>, name: String, color: usize },
    Subscribe { url: String, name: String, error: String },
    QuickAdd { text: String, error: String },
    /// Change of a repeating event: apply to this occurrence or the whole series.
    Scope { action: ScopeAction, instance: String },
}

#[derive(Clone, Debug, PartialEq)]
enum ScopeAction {
    Delete,
    Save(Box<Editor>),
    Move(i64),
}

/// The CAL42 window model.
pub struct CalApp {
    store: CalendarStore,
    tz: String,
    mode: CalMode,
    anchor: Day,
    week_start: WeekStart,
    hour24: bool,
    selected: Option<String>,
    editor: Option<Editor>,
    modal: Option<Modal>,
    query: String,
    fetch_tx: Sender<(String, Result<FetchResponse, String>)>,
    fetch_rx: Receiver<(String, Result<FetchResponse, String>)>,
    fetching: HashSet<String>,
    alerted: HashSet<String>,
    last_due_check: i64,
}

fn parse_hm(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn hm(minute: u32) -> String {
    format!("{:02}:{:02}", minute / 60 % 24, minute % 60)
}

fn wall(day: Day, minute: u32) -> i64 {
    day.midnight() + i64::from(minute) * 60
}

impl CalApp {
    /// Opens the user's calendar (see [`data_dir`]).
    pub fn open_default() -> Result<CalApp, String> {
        let dir = data_dir().ok_or("No data folder")?;
        Self::open(&dir, &local_zone(), Arc::new(SystemClock))
    }

    /// Opens the calendar in `dir` with a time zone and a clock (tests inject both).
    pub fn open(dir: &Path, tz: &str, clock: Arc<dyn Clock>) -> Result<CalApp, String> {
        suite42_app::localization::prefer_app_catalogs(&["cal42"]);
        let store = CalendarStore::open_with(dir, StoreOptions { local_time_zone: tz.into() }, clock)
            .map_err(|e| e.to_string())?;
        let lang = language();
        let today = Day::from_wall(utc_to_local(store.now_utc(), tz));
        let (fetch_tx, fetch_rx) = channel();
        let mut app = CalApp {
            store,
            tz: tz.into(),
            mode: CalMode::Week,
            anchor: today,
            week_start: dates::default_week_start(&lang),
            hour24: dates::default_hour24(&lang),
            selected: None,
            editor: None,
            modal: None,
            query: String::new(),
            fetch_tx,
            fetch_rx,
            fetching: HashSet::new(),
            alerted: HashSet::new(),
            last_due_check: i64::MIN,
        };
        app.refresh_due();
        Ok(app)
    }

    pub fn store(&self) -> &CalendarStore {
        &self.store
    }

    pub fn anchor(&self) -> Day {
        self.anchor
    }

    pub fn mode(&self) -> CalMode {
        self.mode
    }

    fn today(&self) -> Day {
        Day::from_wall(utc_to_local(self.store.now_utc(), &self.tz))
    }

    fn calendar_name(&self, id: &str) -> String {
        match self.store.calendar(id) {
            Some(c) if cal42_core::store::BUILT_IN_CALENDARS.iter().any(|(n, _)| *n == c.name) => t(&c.name),
            Some(c) => c.name,
            None => id.into(),
        }
    }

    fn writable_calendars(&self) -> Vec<cal42_core::Calendar> {
        self.store.calendars().into_iter().filter(|c| !c.is_read_only()).collect()
    }

    /// The days shown by the current view.
    fn days(&self) -> Vec<Day> {
        match self.mode {
            CalMode::Day => vec![self.anchor],
            CalMode::Week => week_days(self.anchor, self.week_start),
            CalMode::Month => month_grid(self.anchor.year, self.anchor.month, self.week_start, true).concat(),
        }
    }

    fn occurrences(&self, days: &[Day]) -> Vec<Occurrence> {
        let (Some(first), Some(last)) = (days.first(), days.last()) else { return Vec::new() };
        let r = cal42_core::time::days_range(*first, (first.days_until(*last) + 1) as u32, &self.tz);
        self.store.occurrences_in_range(r.start_utc, r.end_utc, &self.tz, true)
    }

    fn occurrence(&self, instance: &str) -> Option<Occurrence> {
        let ev_id = instance.rsplit_once('@').map_or(instance, |(id, _)| id);
        let ev = self.store.event(ev_id)?;
        let tz = &self.tz;
        let around = local_to_utc(ev.start, &ev.time_zone, tz);
        let days = self.days();
        let mut list = self.occurrences(&days);
        if !list.iter().any(|o| o.instance_id == instance) {
            list = self.store.occurrences_in_range(around - 400 * 86_400, around + 4000 * 86_400, tz, false);
        }
        list.into_iter().find(|o| o.instance_id == instance)
    }

    fn period_title(&self) -> String {
        match self.mode {
            CalMode::Day => dates::long_date(self.anchor),
            CalMode::Week => {
                let d = week_days(self.anchor, self.week_start);
                dates::week_title(d[0], d[6])
            }
            CalMode::Month => dates::month_title(self.anchor.year, self.anchor.month),
        }
    }

    fn step(&mut self, forward: bool) {
        let sign = if forward { 1 } else { -1 };
        self.anchor = match self.mode {
            CalMode::Day => self.anchor.add_days(sign),
            CalMode::Week => self.anchor.add_days(7 * sign),
            CalMode::Month => {
                let (mut y, mut m) = (self.anchor.year, self.anchor.month as i32 + sign as i32);
                if m < 1 {
                    m = 12;
                    y -= 1;
                } else if m > 12 {
                    m = 1;
                    y += 1;
                }
                let d = self.anchor.day.min(Day::days_in_month(y, m as u32));
                Day::new(y, m as u32, d).unwrap_or(self.anchor)
            }
        };
    }

    fn color_of(o: &Occurrence) -> [u8; 3] {
        hex_color(&o.color)
    }

    fn calendar_view(&self) -> CalendarView {
        let days = self.days();
        let occ = self.occurrences(&days);
        let today = self.today();
        let mut view = CalendarView {
            id: "calendar".into(),
            mode: self.mode,
            first_hour: 8,
            last_hour: 20,
            hour_labels: dates::hour_labels(self.hour24),
            weekdays: dates::week_header(self.week_start),
            ..Default::default()
        };
        let sel = |o: &Occurrence| self.selected.as_deref() == Some(o.instance_id.as_str());
        if self.mode == CalMode::Month {
            let mut counts = vec![0u32; days.len()];
            for (i, day) in days.iter().enumerate() {
                view.cells.push(MonthCell {
                    date: day.iso(),
                    label: day.day.to_string(),
                    in_month: day.month == self.anchor.month,
                    today: *day == today,
                    selected: *day == self.anchor,
                    more: 0,
                });
                let mut todays: Vec<&Occurrence> = occ
                    .iter()
                    .filter(|o| {
                        let (s, e) = (o.start_local, o.end_local.max(o.start_local + 1));
                        s < day.add_days(1).midnight() && e > day.midnight()
                    })
                    .collect();
                todays.sort_by_key(|o| (!o.all_day, o.start_local));
                for o in todays {
                    counts[i] += 1;
                    if counts[i] > 3 {
                        view.cells[i].more += 1;
                        continue;
                    }
                    let subtitle =
                        if o.all_day { String::new() } else { dates::time(dates::minute_of(o.start_local), self.hour24) };
                    view.chips.push(CalItem {
                        id: o.instance_id.clone(),
                        title: o.title.clone(),
                        subtitle,
                        color: Self::color_of(o),
                        column: i as u32,
                        span: 1,
                        lane: counts[i] - 1,
                        lanes: 1,
                        selected: sel(o),
                        ..Default::default()
                    });
                }
            }
            return view;
        }
        for d in &days {
            let wd = d.weekday();
            view.columns.push(CalColumn {
                date: d.iso(),
                label: dates::column_label(*d),
                today: *d == today,
                weekend: matches!(wd, cal42_core::Weekday::Saturday | cal42_core::Weekday::Sunday),
            });
        }
        for b in all_day_banners(&occ, days[0], days.len() as u32, true) {
            let o = &occ[b.index as usize];
            view.all_day.push(CalItem {
                id: o.instance_id.clone(),
                title: o.title.clone(),
                color: Self::color_of(o),
                column: b.column,
                span: b.span,
                lane: b.row,
                lanes: 1,
                selected: sel(o),
                ..Default::default()
            });
        }
        let banners: HashSet<String> = view.all_day.iter().map(|i| i.id.clone()).collect();
        for (col, d) in days.iter().enumerate() {
            for item in day_layout(&occ, *d, 20) {
                let o = &occ[item.index as usize];
                if banners.contains(&o.instance_id) {
                    continue;
                }
                let (s, e) = (item.start_minute as u32, item.end_minute.max(item.start_minute + 15) as u32);
                view.timed.push(CalItem {
                    id: o.instance_id.clone(),
                    title: o.title.clone(),
                    subtitle: dates::time_range(dates::minute_of(o.start_local), dates::minute_of(o.end_local), self.hour24),
                    color: Self::color_of(o),
                    column: col as u32,
                    span: 1,
                    start_minute: s,
                    end_minute: e.min(1440),
                    lane: item.lane,
                    lanes: item.lanes,
                    selected: sel(o),
                });
            }
        }
        if let Some(col) = days.iter().position(|d| *d == today) {
            view.now = Some((col as u32, dates::minute_of(utc_to_local(self.store.now_utc(), &self.tz))));
        }
        if let Some(first) = view.timed.iter().map(|i| i.start_minute / 60).min() {
            view.first_hour = first.min(8);
        }
        view
    }

    fn mini_month(&self) -> MiniMonth {
        let today = self.today();
        let cells = month_grid(self.anchor.year, self.anchor.month, self.week_start, true)
            .concat()
            .into_iter()
            .map(|d| MonthCell {
                date: d.iso(),
                label: d.day.to_string(),
                in_month: d.month == self.anchor.month,
                today: d == today,
                selected: d == self.anchor,
                more: 0,
            })
            .collect();
        MiniMonth {
            id: "mini".into(),
            title: dates::month_title(self.anchor.year, self.anchor.month),
            weekdays: dates::week_header(self.week_start),
            cells,
            prev: Button::icon("mini:prev", t("Previous Month"), "prev"),
            next: Button::icon("mini:next", t("Next Month"), "next"),
        }
    }

    fn sidebar(&self) -> Column {
        let mut rows = Vec::new();
        for c in self.store.calendars() {
            let sub = c.kind == CalendarKind::Subscription;
            let mut row = Row::new(format!("cal:{}", c.id), self.calendar_name(&c.id));
            row.swatch = Some(hex_color(&c.color));
            row.checked = Some(c.visible);
            if sub {
                row.subtitle = match &c.subscription {
                    Some(s) if !s.last_error.is_empty() => s.last_error.clone(),
                    _ => t("Subscription"),
                };
                row.marks.push("link".into());
            }
            rows.push(row);
        }
        let mut blocks = vec![
            Block::buttons(vec![Button::primary("new-event", t("New Event"), "plus")]),
            Block::MiniMonth(self.mini_month()),
            Block::label(t("Calendars")),
            Block::List { id: "calendars".into(), rows, empty: String::new() },
        ];
        if !self.query.trim().is_empty() {
            blocks.push(Block::label(t("Search Results")));
            blocks.push(self.search_results());
        }
        Column {
            width: 248,
            blocks,
            footer: vec![Block::buttons(vec![Button::new("import", t("Import…")).with_icon("upload")])],
        }
    }

    fn search_results(&self) -> Block {
        let q = self.query.trim();
        let mut rows: Vec<Row> = self
            .store
            .search(q)
            .into_iter()
            .take(50)
            .map(|e| {
                let mut r = Row::new(format!("found:{}", e.id), e.title.clone());
                let start = utc_to_local(local_to_utc(e.start, &e.time_zone, &self.tz), &self.tz);
                let end = utc_to_local(local_to_utc(e.end, &e.time_zone, &self.tz), &self.tz);
                r.subtitle = dates::when(start, end, e.all_day, self.hour24);
                r.swatch = self.store.calendar(&e.calendar_id).map(|c| hex_color(&c.color));
                r
            })
            .collect();
        rows.sort_by(|a, b| a.subtitle.cmp(&b.subtitle));
        Block::List { id: "found".into(), rows, empty: t("No events found") }
    }

    fn menus(&self) -> Vec<Menu> {
        let sel = self.selected.is_some();
        let editable = self
            .selected
            .as_deref()
            .and_then(|s| self.occurrence(s))
            .is_some_and(|o| self.store.calendar(&o.calendar_id).is_some_and(|c| !c.is_read_only()));
        let mut file = vec![
            MenuItem::new("new-event", t("New Event…")).shortcut("Ctrl+N"),
            MenuItem::new("quick-add", t("Quick Add…")).shortcut("Ctrl+Shift+N"),
            MenuItem::new("new-calendar", t("New Calendar…")).separated(),
            MenuItem::new("subscribe", t("New Calendar Subscription…")),
            MenuItem::new("refresh", t("Refresh Subscriptions")).shortcut("F5"),
            MenuItem::new("import", t("Import…")).shortcut("Ctrl+O").separated(),
            MenuItem::new("export-all", t("Export All Calendars…")),
            MenuItem::new("export-event", t("Export Event…")).enabled(sel),
        ];
        for c in self.store.calendars() {
            if c.kind == CalendarKind::Local {
                file.push(MenuItem::new(&format!("export-cal:{}", c.id), tf("Export “{name}”…", &[("name", self.calendar_name(&c.id))])));
            }
        }
        file.push(MenuItem::new("quit", t("Quit")).shortcut("Ctrl+Q").separated());
        let edit = vec![
            MenuItem::new("undo", t("Undo")).shortcut("Ctrl+Z").enabled(self.store.can_undo()),
            MenuItem::new("redo", t("Redo")).shortcut("Ctrl+Shift+Z").enabled(self.store.can_redo()),
            MenuItem::new("open-event", t("Edit Event…")).enabled(editable).separated(),
            MenuItem::new("duplicate", t("Duplicate")).shortcut("Ctrl+D").enabled(editable),
            MenuItem::new("delete", t("Delete")).shortcut("Delete").enabled(editable),
        ];
        let view = vec![
            MenuItem::new("mode:day", t("Day")).shortcut("Ctrl+1").checked(self.mode == CalMode::Day),
            MenuItem::new("mode:week", t("Week")).shortcut("Ctrl+2").checked(self.mode == CalMode::Week),
            MenuItem::new("mode:month", t("Month")).shortcut("Ctrl+3").checked(self.mode == CalMode::Month),
            MenuItem::new("today", t("Go to Today")).shortcut("Ctrl+T").separated(),
            MenuItem::new("prev", t("Previous")).shortcut("Ctrl+Left"),
            MenuItem::new("next", t("Next")).shortcut("Ctrl+Right"),
            MenuItem::new("week-monday", t("Week Starts on Monday")).checked(self.week_start == WeekStart::Monday).separated(),
            MenuItem::new("week-sunday", t("Week Starts on Sunday")).checked(self.week_start == WeekStart::Sunday),
            MenuItem::new("hour24", t("24-Hour Time")).checked(self.hour24),
        ];
        let cal = self
            .store
            .calendars()
            .into_iter()
            .map(|c| {
                MenuItem::new(&format!("edit-cal:{}", c.id), tf("Edit “{name}”…", &[("name", self.calendar_name(&c.id))]))
            })
            .collect();
        vec![
            Menu { title: t("File"), items: file },
            Menu { title: t("Edit"), items: edit },
            Menu { title: t("View"), items: view },
            Menu { title: t("Calendars"), items: cal },
        ]
    }

    fn editor_dialog(&self, e: &Editor) -> Dialog {
        let cals = self.writable_calendars();
        let mut repeat: Vec<String> = REPEATS.iter().map(|(l, _)| t(l)).collect();
        if !e.custom_rule.is_empty() {
            repeat.push(t("Custom"));
        }
        let mut zones = vec![self.tz.clone()];
        if !e.time_zone.is_empty() && e.time_zone != self.tz {
            zones.push(e.time_zone.clone());
        }
        zones.push("UTC".into());
        let zone_index = zones.iter().position(|z| *z == e.time_zone).unwrap_or(0);
        let mut fields = vec![
            Field::text("ed:title", t("Title"), &e.title).placeholder(t("New Event")),
            Field::choice("ed:calendar", t("Calendar"), cals.iter().map(|c| self.calendar_name(&c.id)).collect(), e.calendar),
            Field::toggle("ed:allday", t("All-day"), e.all_day),
            Field::date("ed:start-date", t("Starts"), &e.start_date),
        ];
        if !e.all_day {
            fields.push(Field::time("ed:start-time", t("Start time"), &e.start_time));
        }
        fields.push(Field::date("ed:end-date", t("Ends"), &e.end_date));
        if !e.all_day {
            fields.push(Field::time("ed:end-time", t("End time"), &e.end_time));
            fields.push(Field::choice("ed:tz", t("Time Zone"), zones, zone_index));
        }
        fields.extend([
            Field::choice("ed:repeat", t("Repeat"), repeat, e.repeat),
            Field::choice("ed:alert", t("Alert"), ALERTS.iter().map(|(l, _)| t(l)).collect(), e.alert),
            Field::text("ed:location", t("Location"), &e.location),
            Field::text("ed:url", t("Call or link"), &e.url).placeholder("https://com.off42.cc/join/…"),
            Field::multiline("ed:notes", t("Notes"), &e.notes),
        ]);
        let mut blocks = vec![Block::Form { id: "editor".into(), fields }];
        blocks.push(Block::buttons(vec![Button::new("ed:add-call", t("Add COM42 Call")).with_icon("camera")]));
        if !e.error.is_empty() {
            blocks.push(Block::Text { text: e.error.clone(), style: TextStyle::Error });
        }
        let mut buttons = Vec::new();
        if e.event_id.is_some() {
            buttons.push(Button::new("ed:delete", t("Delete")).style(ButtonStyle::Danger));
        }
        buttons.push(Button::new("editor:cancel", t("Cancel")));
        buttons.push(Button::primary("ed:save", t("Save"), ""));
        Dialog {
            id: "editor".into(),
            title: if e.event_id.is_some() { t("Edit Event") } else { t("New Event") },
            blocks,
            buttons,
            width: 520,
        }
    }

    fn details_dialog(&self, instance: &str) -> Option<Dialog> {
        let o = self.occurrence(instance)?;
        let ev = self.store.event(&o.event_id)?;
        let mut blocks = vec![
            Block::Text { text: dates::when(o.start_local, o.end_local, o.all_day, self.hour24), style: TextStyle::Body },
            Block::secondary(self.calendar_name(&o.calendar_id)),
        ];
        if o.recurring {
            blocks.push(Block::secondary(t("Repeating event")));
        }
        if !ev.location.is_empty() {
            blocks.push(Block::text(ev.location.clone()));
        }
        let link = if ev.url.is_empty() { call::call_link_in(&ev.notes).unwrap_or_default() } else { ev.url.clone() };
        if !ev.notes.trim().is_empty() {
            blocks.push(Block::text(ev.notes.trim().to_string()));
        }
        let mut actions = Vec::new();
        if !link.is_empty() {
            actions.push(Button::primary("join", t("Join Call"), "camera"));
        }
        let read_only = self.store.calendar(&o.calendar_id).is_some_and(|c| c.is_read_only());
        if !read_only {
            actions.push(Button::new("open-event", t("Edit…")).with_icon("pen"));
            actions.push(Button::new("duplicate", t("Duplicate")));
        }
        actions.push(Button::new("export-event", t("Export…")));
        if !read_only {
            actions.push(Button::new("delete", t("Delete")).style(ButtonStyle::Danger));
        }
        blocks.push(Block::buttons(actions));
        Some(Dialog {
            id: "details".into(),
            title: if o.title.is_empty() { t("New Event") } else { o.title.clone() },
            blocks,
            buttons: vec![Button::new("details:cancel", t("Close"))],
            width: 440,
        })
    }

    fn modal_dialog(&self) -> Option<Dialog> {
        if let Some(e) = &self.editor {
            return Some(self.editor_dialog(e));
        }
        Some(match self.modal.as_ref()? {
            Modal::Details(i) => return self.details_dialog(i),
            Modal::NewCalendar { id, name, color } => Dialog {
                id: "calendar-edit".into(),
                title: if id.is_some() { t("Edit Calendar") } else { t("New Calendar") },
                blocks: vec![Block::Form {
                    id: "calendar-form".into(),
                    fields: vec![
                        Field::text("cal:name", t("Name"), name),
                        Field::choice(
                            "cal:color",
                            t("Colour"),
                            COLORS.iter().map(|c| c.to_string()).collect(),
                            *color,
                        ),
                    ],
                }],
                buttons: {
                    let mut b = Vec::new();
                    if id.is_some() {
                        b.push(Button::new("cal:delete", t("Delete Calendar")).style(ButtonStyle::Danger));
                    }
                    b.push(Button::new("calendar-edit:cancel", t("Cancel")));
                    b.push(Button::primary("cal:save", t("Save"), ""));
                    b
                },
                width: 420,
            },
            Modal::Subscribe { url, name, error } => {
                let mut blocks = vec![Block::Form {
                    id: "subscribe-form".into(),
                    fields: vec![
                        Field::text("sub:url", t("Calendar URL"), url).placeholder("webcal://…"),
                        Field::text("sub:name", t("Name"), name),
                        Field::note("sub:note", t("Events from a subscription are read-only and refresh every hour.")),
                    ],
                }];
                if !error.is_empty() {
                    blocks.push(Block::Text { text: error.clone(), style: TextStyle::Error });
                }
                Dialog {
                    id: "subscribe".into(),
                    title: t("New Calendar Subscription"),
                    blocks,
                    buttons: vec![Button::new("subscribe:cancel", t("Cancel")), Button::primary("sub:save", t("Subscribe"), "")],
                    width: 480,
                }
            }
            Modal::QuickAdd { text, error } => {
                let mut blocks = vec![
                    Block::secondary(t("For example: Lunch with Anna tomorrow at 13:00")),
                    Block::Input { input: TextInput::new("quick:text", text, t("Event")), buttons: vec![] },
                ];
                if !error.is_empty() {
                    blocks.push(Block::Text { text: error.clone(), style: TextStyle::Error });
                }
                Dialog {
                    id: "quick".into(),
                    title: t("Quick Add"),
                    blocks,
                    buttons: vec![Button::new("quick:cancel", t("Cancel")), Button::primary("quick:add", t("Add"), "")],
                    width: 460,
                }
            }
            Modal::Scope { action, .. } => {
                let (title, this, all) = match action {
                    ScopeAction::Delete => (t("Delete Repeating Event"), t("Delete This Event"), t("Delete All Events")),
                    _ => (t("Change Repeating Event"), t("Change This Event"), t("Change All Events")),
                };
                Dialog {
                    id: "scope".into(),
                    title,
                    blocks: vec![Block::text(t("This is a repeating event. Change only this occurrence or all of them?"))],
                    buttons: vec![
                        Button::new("scope:cancel", t("Cancel")),
                        Button::new("scope:all", all),
                        Button::primary("scope:this", this, ""),
                    ],
                    width: 460,
                }
            }
        })
    }

    // MARK: editing

    fn new_editor(&self, day: Day, minute: Option<u32>) -> Editor {
        let cals = self.writable_calendars();
        let default = self.store.default_calendar_id();
        let calendar = cals.iter().position(|c| c.id == default).unwrap_or(0);
        let start = minute.unwrap_or(9 * 60);
        let end = (start + 60).min(23 * 60 + 59);
        Editor {
            calendar,
            start_date: day.iso(),
            start_time: hm(start),
            end_date: day.iso(),
            end_time: hm(end),
            time_zone: self.tz.clone(),
            ..Default::default()
        }
    }

    fn editor_for(&self, instance: &str) -> Option<Editor> {
        let o = self.occurrence(instance)?;
        let ev = self.store.event(&o.event_id)?;
        let cals = self.writable_calendars();
        // Show the instance's own times when one occurrence of a series is opened.
        let (start, end) = if o.recurring && !o.is_override {
            let shift = o.recurrence_id - ev.start;
            (ev.start + shift, ev.end + shift)
        } else {
            (ev.start, ev.end)
        };
        let end_shown = if ev.all_day { end - 86_400 } else { end };
        let repeat = REPEATS.iter().position(|(_, r)| *r == ev.rrule).unwrap_or(if ev.rrule.is_empty() { 0 } else { REPEATS.len() });
        let alert = ev.alarms.first().and_then(|a| ALERTS.iter().position(|(_, m)| *m == Some(*a))).unwrap_or(0);
        Some(Editor {
            event_id: Some(ev.id.clone()),
            recurrence_id: (o.recurring && !o.is_override).then_some(o.recurrence_id),
            title: ev.title.clone(),
            calendar: cals.iter().position(|c| c.id == ev.calendar_id).unwrap_or(0),
            all_day: ev.all_day,
            start_date: Day::from_wall(start).iso(),
            start_time: hm(dates::minute_of(start)),
            end_date: Day::from_wall(end_shown.max(start)).iso(),
            end_time: hm(dates::minute_of(end)),
            time_zone: if ev.time_zone.is_empty() { self.tz.clone() } else { ev.time_zone.clone() },
            repeat,
            custom_rule: if repeat == REPEATS.len() { ev.rrule.clone() } else { String::new() },
            alert,
            location: ev.location.clone(),
            url: ev.url.clone(),
            notes: ev.notes.clone(),
            error: String::new(),
        })
    }

    /// The event the editor describes (validated).
    fn event_from_editor(&self, e: &Editor) -> Result<CalEvent, String> {
        let cals = self.writable_calendars();
        let cal = cals.get(e.calendar).ok_or_else(|| t("Choose a calendar."))?;
        let (Some(sd), Some(ed)) = (Day::parse(&e.start_date), Day::parse(&e.end_date)) else {
            return Err(t("Enter dates as YYYY-MM-DD."));
        };
        let mut ev = match &e.event_id {
            Some(id) => self.store.event(id).ok_or_else(|| t("The event no longer exists."))?,
            None => CalEvent::default(),
        };
        ev.title = e.title.trim().to_string();
        ev.calendar_id = cal.id.clone();
        ev.all_day = e.all_day;
        if e.all_day {
            if ed < sd {
                return Err(t("The event ends before it starts."));
            }
            ev.start = sd.midnight();
            ev.end = ed.add_days(1).midnight();
            ev.time_zone.clear();
        } else {
            let (Some(sm), Some(em)) = (parse_hm(&e.start_time), parse_hm(&e.end_time)) else {
                return Err(t("Enter times as HH:MM."));
            };
            ev.start = wall(sd, sm);
            ev.end = wall(ed, em);
            if ev.end <= ev.start {
                return Err(t("The event ends before it starts."));
            }
            ev.time_zone = if e.time_zone.is_empty() { self.tz.clone() } else { e.time_zone.clone() };
        }
        ev.rrule = if e.repeat < REPEATS.len() { REPEATS[e.repeat].1.to_string() } else { e.custom_rule.clone() };
        ev.alarms = ALERTS[e.alert.min(ALERTS.len() - 1)].1.into_iter().collect();
        ev.location = e.location.trim().to_string();
        ev.url = e.url.trim().to_string();
        ev.notes = e.notes.clone();
        Ok(ev)
    }

    fn save_editor(&mut self, scope_all: Option<bool>) -> Vec<Effect> {
        let Some(e) = self.editor.clone() else { return Vec::new() };
        let ev = match self.event_from_editor(&e) {
            Ok(ev) => ev,
            Err(msg) => {
                if let Some(ed) = self.editor.as_mut() {
                    ed.error = msg;
                }
                return Vec::new();
            }
        };
        if let (Some(rid), None) = (e.recurrence_id, scope_all) {
            let instance = format!("{}@{rid}", e.event_id.clone().unwrap_or_default());
            self.modal = Some(Modal::Scope { action: ScopeAction::Save(Box::new(e)), instance });
            return Vec::new();
        }
        let result = match (&e.event_id, e.recurrence_id, scope_all) {
            (Some(id), Some(rid), Some(false)) => {
                let mut one = ev.clone();
                one.rrule.clear();
                self.store.update_occurrence(id, rid, &one)
            }
            (Some(id), Some(rid), Some(true)) => {
                // Keep the series' first start; apply the edited times as a shift of the time of day and length.
                let master = self.store.event(id);
                let mut all = ev.clone();
                if let Some(m) = master {
                    let shift = rid - m.start;
                    all.start -= shift;
                    all.end -= shift;
                }
                self.store.update_event(&all)
            }
            (Some(_), _, _) => self.store.update_event(&ev),
            (None, _, _) => self.store.add_event(&ev),
        };
        match result {
            Ok(saved) => {
                self.editor = None;
                self.modal = None;
                self.selected = None;
                let _ = saved;
                Vec::new()
            }
            Err(err) => {
                if let Some(ed) = self.editor.as_mut() {
                    ed.error = err.to_string();
                }
                Vec::new()
            }
        }
    }

    fn delete_instance(&mut self, instance: &str, all: Option<bool>) -> Vec<Effect> {
        let Some(o) = self.occurrence(instance) else { return Vec::new() };
        if o.recurring && all.is_none() {
            self.modal = Some(Modal::Scope { action: ScopeAction::Delete, instance: instance.into() });
            return Vec::new();
        }
        let result = if o.recurring && all == Some(false) {
            self.store.delete_occurrence(&o.event_id, o.recurrence_id)
        } else {
            self.store.delete_event(&o.event_id)
        };
        self.modal = None;
        self.editor = None;
        self.selected = None;
        match result {
            Ok(()) => vec![Effect::toast(t("Event deleted"))],
            Err(e) => vec![Effect::error(e.to_string())],
        }
    }

    fn move_instance(&mut self, instance: &str, new_start_local: i64, all: Option<bool>) -> Vec<Effect> {
        let Some(o) = self.occurrence(instance) else { return Vec::new() };
        let Some(ev) = self.store.event(&o.event_id) else { return Vec::new() };
        if self.store.calendar(&ev.calendar_id).is_some_and(|c| c.is_read_only()) {
            return vec![Effect::error(t("Events from a subscription can't be changed."))];
        }
        if o.recurring && all.is_none() {
            self.modal = Some(Modal::Scope { action: ScopeAction::Move(new_start_local), instance: instance.into() });
            return Vec::new();
        }
        // The new start in the event's own zone.
        let utc = local_to_utc(new_start_local, &self.tz, &self.tz);
        let target = if ev.time_zone.is_empty() { new_start_local } else { utc_to_local(utc, &ev.time_zone) };
        let delta = target - utc_to_local(local_to_utc(o.start_local, &self.tz, &self.tz), if ev.time_zone.is_empty() { &self.tz } else { &ev.time_zone });
        let result = if o.recurring && all == Some(false) {
            let mut one = ev.clone();
            let shift = o.recurrence_id - ev.start;
            one.start = ev.start + shift + delta;
            one.end = ev.end + shift + delta;
            one.rrule.clear();
            self.store.update_occurrence(&ev.id, o.recurrence_id, &one).map(|_| ())
        } else {
            self.store.move_event(&ev.id, ev.start + delta).map(|_| ())
        };
        self.modal = None;
        match result {
            Ok(()) => Vec::new(),
            Err(e) => vec![Effect::error(e.to_string())],
        }
    }

    fn duplicate(&mut self, instance: &str) -> Vec<Effect> {
        let Some(o) = self.occurrence(instance) else { return Vec::new() };
        let Some(mut ev) = self.store.event(&o.event_id) else { return Vec::new() };
        ev.id.clear();
        ev.uid.clear();
        ev.recurrence_id = None;
        match self.store.add_event(&ev) {
            Ok(_) => vec![Effect::toast(t("Event duplicated"))],
            Err(e) => vec![Effect::error(e.to_string())],
        }
    }

    // MARK: subscriptions

    /// Starts background fetches for subscriptions that are due.
    fn refresh_due(&mut self) {
        let now = self.store.now_utc();
        self.last_due_check = now;
        for id in self.store.subscriptions_due() {
            self.start_fetch(&id);
        }
    }

    fn start_fetch(&mut self, id: &str) {
        if self.fetching.contains(id) {
            return;
        }
        let Ok(req) = self.store.subscription_request(id) else { return };
        self.fetching.insert(id.into());
        let tx = self.fetch_tx.clone();
        let id = id.to_string();
        std::thread::spawn(move || {
            let result = fetch(&req);
            let _ = tx.send((id, result));
        });
    }

    fn import_paths(&mut self, paths: &[PathBuf]) -> Vec<Effect> {
        let mut effects = Vec::new();
        for p in paths {
            let text = match std::fs::read(p) {
                Ok(b) => String::from_utf8_lossy(&b).into_owned(),
                Err(e) => {
                    effects.push(Effect::error(format!("{}: {e}", p.display())));
                    continue;
                }
            };
            match self.store.import_ics(&text, None) {
                Ok(r) => {
                    effects.push(Effect::toast(tf(
                        "Imported: {added} new, {updated} updated",
                        &[("added", r.added.to_string()), ("updated", r.updated.to_string())],
                    )));
                    if let Some(first) = r.event_ids.first().and_then(|id| self.store.event(id)) {
                        let start = utc_to_local(local_to_utc(first.start, &first.time_zone, &self.tz), &self.tz);
                        self.anchor = Day::from_wall(start);
                    }
                }
                Err(e) => effects.push(Effect::error(tf("Couldn't import {file}: {error}", &[("file", p.display().to_string()), ("error", e.to_string())]))),
            }
        }
        effects
    }

    fn save_to(path: &Path, ext: &str, text: &str) -> Vec<Effect> {
        let mut path = path.to_path_buf();
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
            let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
            name.push(format!(".{ext}"));
            path.set_file_name(name);
        }
        match std::fs::write(&path, text) {
            Ok(()) => vec![Effect::toast(tf("Saved {file}", &[("file", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())]))],
            Err(e) => vec![Effect::error(e.to_string())],
        }
    }

    fn ics_filter() -> Vec<FileFilter> {
        vec![FileFilter::new(t("Calendar (.ics)"), &["ics", "ical", "ifb"])]
    }

    fn click(&mut self, id: &str) -> Vec<Effect> {
        match id {
            "new-event" => {
                self.editor = Some(self.new_editor(self.anchor, Some(9 * 60)));
            }
            "quick-add" => self.modal = Some(Modal::QuickAdd { text: String::new(), error: String::new() }),
            "quick:cancel" | "subscribe:cancel" | "calendar-edit:cancel" | "details:cancel" | "scope:cancel" => {
                self.modal = None
            }
            "editor:cancel" => self.editor = None,
            "quick:add" => return self.quick_add(),
            "new-calendar" => self.modal = Some(Modal::NewCalendar { id: None, name: String::new(), color: 4 }),
            "subscribe" => {
                self.modal = Some(Modal::Subscribe { url: String::new(), name: String::new(), error: String::new() })
            }
            "sub:save" => return self.subscribe(),
            "cal:save" => return self.save_calendar(),
            "cal:delete" => {
                if let Some(Modal::NewCalendar { id: Some(cid), .. }) = &self.modal {
                    return vec![Effect::Confirm {
                        request: format!("delete-cal:{cid}"),
                        title: tf("Delete “{name}”?", &[("name", self.calendar_name(cid))]),
                        text: t("The calendar and all its events are deleted."),
                        ok: t("Delete"),
                        cancel: t("Cancel"),
                        danger: true,
                    }];
                }
            }
            "refresh" => {
                for c in self.store.calendars() {
                    if c.kind == CalendarKind::Subscription {
                        self.start_fetch(&c.id);
                    }
                }
            }
            "import" => {
                return vec![Effect::PickOpen {
                    request: "import".into(),
                    title: t("Import"),
                    filters: Self::ics_filter(),
                    multiple: true,
                }]
            }
            "export-all" => {
                return vec![Effect::PickSave {
                    request: "export-all".into(),
                    title: t("Export All Calendars…"),
                    name: format!("{}.ics", t("Calendars")),
                    filters: Self::ics_filter(),
                }]
            }
            "export-event" => {
                if let Some(o) = self.selected.as_deref().and_then(|s| self.occurrence(s)) {
                    let name = if o.title.is_empty() { t("Event") } else { o.title.clone() };
                    return vec![Effect::PickSave {
                        request: format!("export-event:{}", o.event_id),
                        title: t("Export Event…"),
                        name: format!("{name}.ics"),
                        filters: Self::ics_filter(),
                    }];
                }
            }
            "quit" => return vec![Effect::Quit],
            "undo" => {
                let _ = self.store.undo();
            }
            "redo" => {
                let _ = self.store.redo();
            }
            "open-event" => {
                if let Some(s) = self.selected.clone() {
                    self.modal = None;
                    self.editor = self.editor_for(&s);
                }
            }
            "duplicate" => {
                if let Some(s) = self.selected.clone() {
                    self.modal = None;
                    return self.duplicate(&s);
                }
            }
            "delete" | "ed:delete" => {
                let s = if id == "ed:delete" {
                    self.editor.as_ref().and_then(|e| {
                        e.event_id.as_ref().map(|ev| match e.recurrence_id {
                            Some(r) => format!("{ev}@{r}"),
                            None => self.selected.clone().unwrap_or_else(|| ev.clone()),
                        })
                    })
                } else {
                    self.selected.clone()
                };
                if let Some(s) = s {
                    let s = if self.occurrence(&s).is_some() {
                        s
                    } else {
                        self.selected.clone().unwrap_or(s)
                    };
                    self.editor = None;
                    return self.delete_instance(&s, None);
                }
            }
            "join" => {
                if let Some(ev) = self.selected.as_deref().and_then(|s| self.occurrence(s)).and_then(|o| self.store.event(&o.event_id)) {
                    let link = if ev.url.is_empty() { call::call_link_in(&ev.notes).unwrap_or_default() } else { ev.url };
                    if !link.is_empty() {
                        return vec![Effect::OpenUrl(link)];
                    }
                }
            }
            "ed:save" => return self.save_editor(None),
            "ed:add-call" => {
                if let Some(e) = self.editor.as_mut() {
                    if e.url.is_empty() {
                        e.url = call::new_call_link(&e.title);
                    }
                }
            }
            "scope:this" | "scope:all" => {
                let all = id == "scope:all";
                if let Some(Modal::Scope { action, instance }) = self.modal.clone() {
                    self.modal = None;
                    return match action {
                        ScopeAction::Delete => self.delete_instance(&instance, Some(all)),
                        ScopeAction::Move(start) => self.move_instance(&instance, start, Some(all)),
                        ScopeAction::Save(e) => {
                            self.editor = Some(*e);
                            self.save_editor(Some(all))
                        }
                    };
                }
            }
            "today" => self.anchor = self.today(),
            "prev" | "mini:prev" => {
                if id == "mini:prev" && self.mode != CalMode::Month {
                    let m = self.mode;
                    self.mode = CalMode::Month;
                    self.step(false);
                    self.mode = m;
                } else {
                    self.step(false)
                }
            }
            "next" | "mini:next" => {
                if id == "mini:next" && self.mode != CalMode::Month {
                    let m = self.mode;
                    self.mode = CalMode::Month;
                    self.step(true);
                    self.mode = m;
                } else {
                    self.step(true)
                }
            }
            "mode:day" => self.mode = CalMode::Day,
            "mode:week" => self.mode = CalMode::Week,
            "mode:month" => self.mode = CalMode::Month,
            "week-monday" => self.week_start = WeekStart::Monday,
            "week-sunday" => self.week_start = WeekStart::Sunday,
            "hour24" => self.hour24 = !self.hour24,
            _ => {
                if let Some(date) = id.strip_prefix("mini:") {
                    if let Some(d) = Day::parse(date) {
                        self.anchor = d;
                    }
                } else if let Some(cid) = id.strip_prefix("export-cal:") {
                    return vec![Effect::PickSave {
                        request: id.into(),
                        title: t("Export Calendar…"),
                        name: format!("{}.ics", self.calendar_name(cid)),
                        filters: Self::ics_filter(),
                    }];
                } else if let Some(cid) = id.strip_prefix("edit-cal:") {
                    if let Some(c) = self.store.calendar(cid) {
                        let color = COLORS.iter().position(|x| x.eq_ignore_ascii_case(&c.color)).unwrap_or(0);
                        self.modal = Some(Modal::NewCalendar { id: Some(c.id.clone()), name: self.calendar_name(&c.id), color });
                    }
                } else if self.occurrence(id).is_some() {
                    // A calendar item: select it and show its details.
                    self.selected = Some(id.into());
                    self.modal = Some(Modal::Details(id.into()));
                }
            }
        }
        Vec::new()
    }

    fn quick_add(&mut self) -> Vec<Effect> {
        let Some(Modal::QuickAdd { text, .. }) = self.modal.clone() else { return Vec::new() };
        let now = utc_to_local(self.store.now_utc(), &self.tz);
        match parse_quick_add(&text, now) {
            Some(q) => {
                let title = if q.title.is_empty() { t("New Event") } else { q.title };
                let mut ev = CalEvent::new(&title, q.start, q.end, &self.tz);
                ev.calendar_id = self.store.default_calendar_id();
                match self.store.add_event(&ev) {
                    Ok(_) => {
                        self.modal = None;
                        self.anchor = Day::from_wall(q.start);
                        vec![Effect::toast(tf("Added “{title}”", &[("title", title)]))]
                    }
                    Err(e) => vec![Effect::error(e.to_string())],
                }
            }
            None => {
                if let Some(Modal::QuickAdd { error, .. }) = self.modal.as_mut() {
                    *error = t("Couldn't find a date or time. Try “Meeting tomorrow at 10”.");
                }
                Vec::new()
            }
        }
    }

    fn subscribe(&mut self) -> Vec<Effect> {
        let Some(Modal::Subscribe { url, name, .. }) = self.modal.clone() else { return Vec::new() };
        let name = if name.trim().is_empty() { url.split('/').nth(2).unwrap_or("").to_string() } else { name };
        let color = COLORS[self.store.calendars().len() % COLORS.len()];
        match self.store.add_subscription(url.trim(), name.trim(), color, 60) {
            Ok(c) => {
                self.modal = None;
                self.start_fetch(&c.id);
                Vec::new()
            }
            Err(e) => {
                if let Some(Modal::Subscribe { error, .. }) = self.modal.as_mut() {
                    *error = e.to_string();
                }
                Vec::new()
            }
        }
    }

    fn save_calendar(&mut self) -> Vec<Effect> {
        let Some(Modal::NewCalendar { id, name, color }) = self.modal.clone() else { return Vec::new() };
        let name = name.trim().to_string();
        if name.is_empty() {
            return vec![Effect::error(t("Enter a name for the calendar."))];
        }
        let result = match id {
            Some(id) => match self.store.calendar(&id) {
                Some(mut c) => {
                    if name != self.calendar_name(&id) {
                        c.name = name;
                    }
                    c.color = COLORS[color.min(COLORS.len() - 1)].into();
                    self.store.update_calendar(&c).map(|_| ())
                }
                None => Ok(()),
            },
            None => self.store.add_calendar(&name, COLORS[color.min(COLORS.len() - 1)]).map(|_| ()),
        };
        match result {
            Ok(()) => {
                self.modal = None;
                Vec::new()
            }
            Err(e) => vec![Effect::error(e.to_string())],
        }
    }

    fn text_changed(&mut self, id: &str, value: String) {
        if id == "search" {
            self.query = value;
            return;
        }
        if let Some(e) = self.editor.as_mut() {
            match id {
                "ed:title" => e.title = value,
                "ed:location" => e.location = value,
                "ed:url" => e.url = value,
                "ed:notes" => e.notes = value,
                "ed:start-date" => e.start_date = value,
                "ed:end-date" => e.end_date = value,
                "ed:start-time" => e.start_time = value,
                "ed:end-time" => e.end_time = value,
                _ => {}
            }
            return;
        }
        match self.modal.as_mut() {
            Some(Modal::NewCalendar { name, .. }) if id == "cal:name" => *name = value,
            Some(Modal::Subscribe { url, .. }) if id == "sub:url" => *url = value,
            Some(Modal::Subscribe { name, .. }) if id == "sub:name" => *name = value,
            Some(Modal::QuickAdd { text, .. }) if id == "quick:text" => *text = value,
            _ => {}
        }
    }

    fn segment(&mut self, id: &str, index: usize) {
        if id == "mode" {
            self.mode = [CalMode::Day, CalMode::Week, CalMode::Month][index.min(2)];
            return;
        }
        if let Some(e) = self.editor.as_mut() {
            match id {
                "ed:calendar" => e.calendar = index,
                "ed:repeat" => e.repeat = index,
                "ed:alert" => e.alert = index,
                "ed:tz" => {
                    let mut zones = vec![self.tz.clone()];
                    if !e.time_zone.is_empty() && e.time_zone != self.tz {
                        zones.push(e.time_zone.clone());
                    }
                    zones.push("UTC".into());
                    if let Some(z) = zones.get(index) {
                        e.time_zone = z.clone();
                    }
                }
                _ => {}
            }
        } else if let Some(Modal::NewCalendar { color, .. }) = self.modal.as_mut() {
            if id == "cal:color" {
                *color = index;
            }
        }
    }

    /// Alerts due since the last poll (once per occurrence and alarm).
    fn due_alerts(&mut self) -> Vec<Effect> {
        let now = self.store.now_utc();
        let list = self.store.occurrences_in_range(now - 120, now + 86_400 * 2, &self.tz, true);
        let mut effects = Vec::new();
        for o in list {
            let Some(ev) = self.store.event(&o.event_id) else { continue };
            for a in &ev.alarms {
                let at = o.start_utc - a * 60;
                let key = format!("{}#{a}", o.instance_id);
                if at <= now && now - at < 120 && self.alerted.insert(key) {
                    effects.push(Effect::Notify {
                        title: if o.title.is_empty() { t("New Event") } else { o.title.clone() },
                        text: dates::when(o.start_local, o.end_local, o.all_day, self.hour24),
                    });
                }
            }
        }
        effects
    }
}

fn fetch(req: &FetchRequest) -> Result<FetchResponse, String> {
    cal42_core::subscription::fetch(req).map_err(|e| e.to_string())
}

impl PaneApp for CalApp {
    fn app_id(&self) -> &'static str {
        "CAL42"
    }

    fn screen(&mut self) -> Screen {
        let title = self.period_title();
        let busy = (!self.fetching.is_empty()).then(|| t("Refreshing subscriptions…"));
        let count = self.occurrences(&self.days()).len();
        Screen {
            title: format!("{title} — CAL42"),
            top: TopBar {
                title,
                subtitle: String::new(),
                nav: vec![
                    Button::icon("prev", t("Previous"), "prev"),
                    Button::icon("next", t("Next"), "next"),
                    Button::new("today", t("Today")),
                ],
                search: Some(TextInput::new("search", &self.query, t("Search"))),
                segmented: Some(Segmented {
                    id: "mode".into(),
                    items: vec![t("Day"), t("Week"), t("Month")],
                    selected: match self.mode {
                        CalMode::Day => 0,
                        CalMode::Week => 1,
                        CalMode::Month => 2,
                    },
                }),
                actions: vec![Button::icon("quick-add", t("Quick Add…"), "plus")],
            },
            menus: self.menus(),
            strip: Vec::new(),
            sidebar: self.sidebar(),
            list: Column::default(),
            detail: Column::new(0, vec![Block::Calendar(self.calendar_view())]),
            dialog: self.modal_dialog(),
            status: tc("%d event|%d events", count),
            busy,
        }
    }

    fn event(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Click(id) => self.click(&id),
            Event::Select { list, id } | Event::Activate { list, id } => {
                if list == "found" {
                    if let Some(ev) = id.strip_prefix("found:").and_then(|i| self.store.event(i)) {
                        let start = utc_to_local(local_to_utc(ev.start, &ev.time_zone, &self.tz), &self.tz);
                        self.anchor = Day::from_wall(start);
                    }
                }
                Vec::new()
            }
            Event::Toggle { id, value } => {
                if let Some(cid) = id.strip_prefix("cal:") {
                    if let Err(e) = self.store.set_calendar_visible(cid, value) {
                        return vec![Effect::error(e.to_string())];
                    }
                } else if id == "ed:allday" {
                    if let Some(e) = self.editor.as_mut() {
                        e.all_day = value;
                    }
                }
                Vec::new()
            }
            Event::Text { id, value } | Event::Value { id, value } => {
                self.text_changed(&id, value);
                Vec::new()
            }
            Event::Submit(id) => match id.as_str() {
                "quick:text" => self.quick_add(),
                "search" => {
                    if let Some(ev) = self.store.search(self.query.trim()).first() {
                        let start = utc_to_local(local_to_utc(ev.start, &ev.time_zone, &self.tz), &self.tz);
                        self.anchor = Day::from_wall(start);
                    }
                    Vec::new()
                }
                _ => Vec::new(),
            },
            Event::Segment { id, index } => {
                self.segment(&id, index);
                Vec::new()
            }
            Event::CalSlot { date, minute, .. } => {
                if let Some(day) = Day::parse(&date) {
                    if self.mode == CalMode::Month && minute.is_none() {
                        self.anchor = day;
                        self.editor = Some(self.new_editor(day, Some(9 * 60)));
                    } else {
                        let mut e = self.new_editor(day, minute);
                        if minute.is_none() {
                            e.all_day = true;
                        }
                        self.editor = Some(e);
                    }
                }
                Vec::new()
            }
            Event::CalMove { item, date, minute, .. } => match Day::parse(&date) {
                Some(day) => self.move_instance(&item, wall(day, minute), None),
                None => Vec::new(),
            },
            Event::Picked { request, paths } => {
                let Some(path) = paths.first() else { return Vec::new() };
                if request == "import" {
                    return self.import_paths(&paths);
                }
                if request == "export-all" {
                    return Self::save_to(path, "ics", &self.store.export_all_ics());
                }
                if let Some(id) = request.strip_prefix("export-event:") {
                    return match self.store.export_event_ics(id) {
                        Ok(text) => Self::save_to(path, "ics", &text),
                        Err(e) => vec![Effect::error(e.to_string())],
                    };
                }
                if let Some(id) = request.strip_prefix("export-cal:") {
                    return match self.store.export_calendar_ics(id) {
                        Ok(text) => Self::save_to(path, "ics", &text),
                        Err(e) => vec![Effect::error(e.to_string())],
                    };
                }
                Vec::new()
            }
            Event::Confirmed { request, ok } => {
                if let (true, Some(cid)) = (ok, request.strip_prefix("delete-cal:")) {
                    self.modal = None;
                    return match self.store.remove_calendar(cid) {
                        Ok(n) => vec![Effect::toast(tc("Calendar deleted with %d event|Calendar deleted with %d events", n as usize))],
                        Err(e) => vec![Effect::error(e.to_string())],
                    };
                }
                Vec::new()
            }
            Event::Key(k) => {
                match k.as_str() {
                    "Escape" => {
                        if self.editor.take().is_none() {
                            self.modal = None;
                            self.selected = None;
                        }
                    }
                    "Delete" => {
                        if let Some(s) = self.selected.clone() {
                            return self.delete_instance(&s, None);
                        }
                    }
                    _ => {}
                }
                Vec::new()
            }
            Event::Dropped(paths) => self.import_paths(&paths),
            Event::Task { .. } | Event::Link(_) | Event::CardMove { .. } => Vec::new(),
        }
    }

    fn poll(&mut self) -> (bool, Vec<Effect>) {
        let mut changed = false;
        let mut effects = Vec::new();
        while let Ok((id, result)) = self.fetch_rx.try_recv() {
            self.fetching.remove(&id);
            changed = true;
            let report = match result {
                Ok(resp) => self.store.apply_subscription_response(&id, &resp).map_err(|e| e.to_string()),
                Err(e) => {
                    let resp = FetchResponse { status: 0, body: String::new(), etag: String::new(), last_modified: String::new() };
                    let _ = self.store.apply_subscription_response(&id, &resp);
                    Err(e)
                }
            };
            match report {
                Ok(r) if r.status == "failed" => effects.push(Effect::error(tf(
                    "Couldn't refresh “{name}”: {error}",
                    &[("name", self.calendar_name(&id)), ("error", r.error)],
                ))),
                Err(e) => effects.push(Effect::error(tf("Couldn't refresh “{name}”: {error}", &[("name", self.calendar_name(&id)), ("error", e)]))),
                _ => {}
            }
        }
        let now = self.store.now_utc();
        if now - self.last_due_check >= 300 {
            self.refresh_due();
            changed |= !self.fetching.is_empty();
        }
        let alerts = self.due_alerts();
        changed |= !alerts.is_empty();
        effects.extend(alerts);
        (changed, effects)
    }

    fn poll_interval_ms(&self) -> u32 {
        1000
    }

    fn open_args(&mut self, args: &[String]) -> Vec<Effect> {
        let paths: Vec<PathBuf> = args.iter().filter(|a| !a.starts_with("--")).map(PathBuf::from).collect();
        if paths.is_empty() {
            return Vec::new();
        }
        self.import_paths(&paths)
    }
}

#[cfg(test)]
mod tests;
#[cfg(all(test, not(windows)))]
mod ui_tests;

#[doc(hidden)]
pub fn field_value(screen: &Screen, id: &str) -> Option<String> {
    pane42::testing::field(screen, id).map(|f| match &f.kind {
        FieldKind::Text { value, .. } | FieldKind::Date { value } | FieldKind::Time { value } => value.clone(),
        FieldKind::Choice { options, selected } => options.get(*selected).cloned().unwrap_or_default(),
        FieldKind::Toggle { value } => value.to_string(),
        FieldKind::Note { text } => text.clone(),
    })
}
