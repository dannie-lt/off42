//! The pane host with a small fake app: every block kind draws, and clicks, typing, keys and drags reach the model
//! as the right `pane42::Event`s. With `--features shots` and `OFF42_SHOTS_DIR` set, the states are saved as PNGs.
use crate::testing::{pane_harness, pane_shot, PaneHarness};
use eframe::egui::{self, Key, Modifiers, Pos2, Vec2};
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT as _, Queryable};
use pane42::*;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Mail,
    Week,
    Month,
    Wall,
    Dialog,
}

/// A fake model: one screen per mode, every event logged, a few events answered with effects.
struct Fake {
    mode: Mode,
    log: Arc<Mutex<Vec<Event>>>,
    selected: String,
    editor: String,
    task_done: bool,
}

impl Fake {
    fn new(mode: Mode) -> (Self, Arc<Mutex<Vec<Event>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        (Fake { mode, log: log.clone(), selected: "m1".into(), editor: "Draft".into(), task_done: false }, log)
    }
}

fn row(id: &str, title: &str, subtitle: &str, detail: &str, trailing: &str, selected: bool) -> Row {
    Row {
        id: id.into(),
        avatar: Some(Avatar { initials: initials(title), color: avatar_color(title), online: id == "m1" }),
        title: title.into(),
        subtitle: subtitle.into(),
        detail: detail.into(),
        trailing: trailing.into(),
        bold: id == "m2",
        selected,
        marks: if id == "m2" { vec!["attach".into()] } else { Vec::new() },
        ..Default::default()
    }
}

fn span(text: &str) -> Span {
    Span::plain(text)
}

fn rich(task_done: bool) -> Vec<Paragraph> {
    vec![
        Paragraph { kind: ParagraphKind::Heading(2), indent: 0, spans: vec![span("Contract No. 17 — changes")] },
        Paragraph {
            kind: ParagraphKind::Paragraph,
            indent: 0,
            spans: vec![
                span("I looked at the contract. "),
                Span { text: "Section 3.1".into(), bold: true, ..Default::default() },
                span(" moves the delivery to "),
                Span { text: "20 January".into(), italic: true, ..Default::default() },
                span(", see "),
                Span { text: "the plan".into(), link: Some("note:Plan.md".into()), ..Default::default() },
                span(" and "),
                Span { text: "old".into(), strike: true, ..Default::default() },
                span(" "),
                Span { text: "code()".into(), code: true, ..Default::default() },
                span("."),
            ],
        },
        Paragraph { kind: ParagraphKind::Bullet, indent: 0, spans: vec![span("Video player in IMG42")] },
        Paragraph { kind: ParagraphKind::Numbered(2), indent: 1, spans: vec![span("Contacts import")] },
        Paragraph { kind: ParagraphKind::Task { index: 0, checked: task_done }, indent: 0, spans: vec![span("Calls in COM42")] },
        Paragraph { kind: ParagraphKind::Quote, indent: 0, spans: vec![span("Two design systems.")] },
        Paragraph { kind: ParagraphKind::Code, indent: 0, spans: vec![span("cargo test -p egui42")] },
        Paragraph { kind: ParagraphKind::Rule, indent: 0, spans: vec![] },
    ]
}

fn week() -> CalendarView {
    let names = ["Mon 14", "Tue 15", "Wed 16", "Thu 17", "Fri 18", "Sat 19", "Sun 20"];
    let columns = names
        .iter()
        .enumerate()
        .map(|(i, l)| CalColumn { date: format!("2026-12-{}", 14 + i), label: l.to_string(), today: i == 6, weekend: i >= 5 })
        .collect();
    let item = |id: &str, title: &str, sub: &str, color: [u8; 3], column: u32, start: u32, end: u32, lane: u32, lanes: u32| CalItem {
        id: id.into(),
        title: title.into(),
        subtitle: sub.into(),
        color,
        column,
        span: 1,
        start_minute: start,
        end_minute: end,
        lane,
        lanes,
        selected: false,
    };
    CalendarView {
        id: "cal".into(),
        mode: CalMode::Week,
        columns,
        all_day: vec![CalItem { id: "trip".into(), title: "Trip to Vilnius".into(), color: [0x0f, 0x7c, 0x86], column: 1, span: 3, ..Default::default() }],
        timed: vec![
            item("standup", "Stand-up", "09:00–10:00", [0xe1, 0x1d, 0x48], 0, 540, 600, 0, 1),
            item("budget", "Budget review", "XLS42 · Budget 2027", [0x0e, 0x8a, 0x4a], 1, 660, 750, 0, 2),
            item("lunch", "Lunch", "Gedimino pr. 12", [0xe5, 0x67, 0x1a], 1, 690, 780, 1, 2),
            item("call", "Project call", "COM42 · link", [0x5b, 0x53, 0xf0], 3, 900, 960, 0, 1),
        ],
        first_hour: 8,
        last_hour: 20,
        now: Some((6, 14 * 60 + 30)),
        hour_labels: (0..24).map(|h| format!("{h:02}:00")).collect(),
        ..Default::default()
    }
}

fn month() -> CalendarView {
    let weekdays = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].map(String::from).to_vec();
    let cells = (0..42)
        .map(|i| {
            let day = i;
            let (date, label, in_month) = if day < 31 { (format!("2026-12-{:02}", day + 1), (day + 1).to_string(), true) } else { (format!("2027-01-{:02}", day - 30), (day - 30).to_string(), false) };
            MonthCell { date, label, in_month, today: i == 19, selected: i == 16, more: 0 }
        })
        .collect();
    let chips = (0..5)
        .map(|i| CalItem { id: format!("chip{i}"), title: format!("Event {i}"), color: [0xe1, 0x1d, 0x48], column: 15, lane: i, ..Default::default() })
        .chain([CalItem { id: "yoga".into(), title: "Yoga".into(), color: [0xd9, 0x77, 0x06], column: 3, ..Default::default() }])
        .collect();
    CalendarView { id: "cal".into(), mode: CalMode::Month, weekdays, cells, chips, ..Default::default() }
}

fn mini() -> MiniMonth {
    let cells = (0..42)
        .map(|i| MonthCell {
            date: format!("2026-12-{:02}", (i % 31) + 1),
            label: ((i % 31) + 1).to_string(),
            in_month: i < 31,
            today: i == 19,
            selected: i == 13,
            more: 0,
        })
        .collect();
    MiniMonth {
        id: "mini".into(),
        title: "December 2026".into(),
        weekdays: ["M", "T", "W", "T", "F", "S", "S"].map(String::from).to_vec(),
        cells,
        prev: Button::icon("mini:prev", "Previous Month", "back"),
        next: Button::icon("mini:next", "Next Month", "next"),
    }
}

fn wall(task_done: bool) -> WallView {
    let card = |id: &str, x: f32, y: f32, title: &str, body: Vec<Paragraph>, color: [u8; 3]| WallCard { id: id.into(), x, y, w: 260.0, h: 130.0, title: title.into(), body, color, selected: id == "ideas" };
    WallView {
        id: "wall".into(),
        cards: vec![
            card(
                "plan",
                40.0,
                60.0,
                "Week plan",
                vec![
                    Paragraph { kind: ParagraphKind::Task { index: 0, checked: task_done }, indent: 0, spans: vec![span("Video player")] },
                    Paragraph { kind: ParagraphKind::Task { index: 1, checked: true }, indent: 0, spans: vec![span("Calls in COM42")] },
                ],
                [0xff, 0xff, 0xff],
            ),
            card("ideas", 340.0, 60.0, "Ideas", vec![Paragraph { kind: ParagraphKind::Paragraph, indent: 0, spans: vec![span("Checklists right in cards.")] }], [0xfa, 0xcc, 0x15]),
            card("meeting", 720.0, 120.0, "Meeting 18.12", vec![Paragraph { kind: ParagraphKind::Paragraph, indent: 0, spans: vec![span("Two design systems.")] }], [0xff, 0xff, 0xff]),
        ],
        groups: vec![WallGroup { id: "g".into(), x: 20.0, y: 20.0, w: 600.0, h: 200.0, title: "Launch · 2 cards".into(), color: [0xd9, 0x77, 0x06] }],
        connections: vec![("ideas".into(), "meeting".into())],
        zoom: 1.0,
    }
}

impl PaneApp for Fake {
    fn app_id(&self) -> &'static str {
        match self.mode {
            Mode::Week | Mode::Month => "CAL42",
            Mode::Wall => "NOT42",
            _ => "EML42",
        }
    }

    fn screen(&mut self) -> Screen {
        let mut s = Screen {
            title: "Inbox — EML42".into(),
            status: "4 messages · 1 unread".into(),
            menus: vec![Menu {
                title: "File".into(),
                items: vec![
                    MenuItem::new("compose", "New Message").shortcut("Ctrl+N"),
                    MenuItem::new("refresh", "Check Mail").shortcut("Ctrl+Shift+R"),
                    MenuItem::new("delete", "Delete").shortcut("Delete").separated(),
                ],
            }],
            ..Default::default()
        };
        s.top = TopBar {
            title: self.app_id().into(),
            subtitle: "Inbox · synced".into(),
            search: Some(TextInput::new("search", "", "Search mail")),
            actions: vec![Button::icon("settings", "Settings", "settings")],
            ..Default::default()
        };
        match self.mode {
            Mode::Mail | Mode::Dialog => {
                s.sidebar = Column::new(
                    0,
                    vec![
                        Block::buttons(vec![Button::primary("compose", "Compose", "pen")]),
                        Block::List {
                            id: "folders".into(),
                            rows: vec![
                                Row { icon: "envelope".into(), trailing: "2".into(), selected: true, ..Row::new("inbox", "Inbox") },
                                Row { icon: "arrow".into(), ..Row::new("sent", "Sent") },
                                Row { icon: "trash".into(), ..Row::new("trash", "Trash") },
                            ],
                            empty: String::new(),
                        },
                        Block::label("Calendars"),
                        Block::List {
                            id: "calendars".into(),
                            rows: vec![Row { checked: Some(true), swatch: Some([0xe1, 0x1d, 0x48]), ..Row::new("work", "Work") }, Row { checked: Some(false), swatch: Some([0x5b, 0x53, 0xf0]), ..Row::new("home", "Home") }],
                            empty: String::new(),
                        },
                        Block::MiniMonth(mini()),
                    ],
                );
                s.sidebar.footer = vec![Block::buttons(vec![Button::new("import", "Import .ics…").with_icon("download")])];
                s.list = Column::new(
                    0,
                    vec![
                        Block::Chips { chips: vec![Button::new("all", "All").on(true), Button::new("unread", "Unread"), Button::new("files", "Attachments")] },
                        Block::List {
                            id: "messages".into(),
                            rows: vec![
                                row("m1", "Irina Sokolova", "Contract No. 17 — changes", "I looked at the contract. Section 3.1 moves the date", "10:02", self.selected == "m1"),
                                row("m2", "Alexei Kim", "Budget 2027 — final version", "The table is attached…", "Yesterday", self.selected == "m2"),
                                row("m3", "Olga Titova", "Photos from the fair", "Picked the best 9.", "Fri", self.selected == "m3"),
                            ],
                            empty: "No messages".into(),
                        },
                        Block::List { id: "none".into(), rows: vec![], empty: "Nothing here".into() },
                    ],
                );
                s.detail = Column::new(
                    0,
                    vec![
                        Block::heading("Contract No. 17 — changes", 1),
                        Block::Person {
                            avatar: Avatar { initials: "IS".into(), color: avatar_color("Irina"), online: true },
                            title: "Irina Sokolova".into(),
                            subtitle: "to me · 10:02".into(),
                            actions: vec![Button::new("reply", "Reply").with_icon("back"), Button::new("forward", "Forward")],
                        },
                        Block::Tabs(Segmented { id: "tabs".into(), items: vec!["Text".into(), "Details".into()], selected: 0 }),
                        Block::Rich { id: "body".into(), paragraphs: rich(self.task_done) },
                        Block::Cards {
                            cards: vec![Card { id: "att1".into(), icon: "file".into(), title: "Contract_17.docx".into(), subtitle: "188 KB · open in DOC42".into(), actions: vec![Button::new("att1:save", "Save As…")] }],
                        },
                        Block::Divider,
                        Block::text("Body text"),
                        Block::secondary("Secondary text"),
                        Block::Text { text: "Mono".into(), style: TextStyle::Mono },
                        Block::Text { text: "Error text".into(), style: TextStyle::Error },
                        Block::Text { text: "online".into(), style: TextStyle::Accent },
                        Block::Form {
                            id: "form".into(),
                            fields: vec![
                                Field::text("subject", "Subject", "Changes").placeholder("Subject"),
                                Field::secret("password", "App password", "secret"),
                                Field::multiline("notes", "Notes", "Line one"),
                                Field::choice("account", "Account", vec!["Work".into(), "Home".into()], 0),
                                Field::toggle("allday", "All day", false),
                                Field::date("date", "Date", "2026-12-20"),
                                Field::time("time", "Time", "09:30"),
                                Field::note("hint", "Times are in your time zone."),
                            ],
                        },
                        Block::Editor { input: TextInput::new("editor", self.editor.clone(), "Message text"), rows: 4, mono: false },
                        Block::Chat {
                            id: "chat".into(),
                            bubbles: vec![
                                Bubble { id: "b1".into(), author: "Irina".into(), text: "Hi! Look at the changes, I moved the date in 3.1.".into(), time: "09:12".into(), reactions: vec!["+2".into()], ..Default::default() },
                                Bubble { id: "b2".into(), mine: true, text: "Got it, 20 January works.".into(), time: "09:30".into(), status: "Read".into(), reply_preview: "I moved the date".into(), ..Default::default() },
                                Bubble { id: "b3".into(), system: true, text: "Missed call".into(), ..Default::default() },
                                Bubble { id: "b4".into(), attachment: Some(Card { id: "att2".into(), icon: "file".into(), title: "Plan.pdf".into(), subtitle: "1 MB".into(), actions: vec![] }), ..Default::default() },
                            ],
                        },
                        Block::Empty { icon: "envelope".into(), title: "No message selected".into(), text: "Choose a message in the list.".into(), button: Some(Button::new("compose2", "Write a Message")) },
                    ],
                );
                s.detail.footer = vec![Block::Input { input: TextInput::new("composer", "", "Message"), buttons: vec![Button::icon("attach", "Attach", "attach"), Button::primary("send", "Send", "arrow")] }];
                s.strip = vec![vec![Button::icon("bold", "Bold", "bold").on(true), Button::icon("italic", "Italic", "italic")], vec![Button::icon("link", "Link", "link")]];
                if self.mode == Mode::Dialog {
                    s.dialog = Some(Dialog {
                        id: "account".into(),
                        title: "Add Account".into(),
                        blocks: vec![Block::secondary("Sign-in opens in your browser."), Block::Form { id: "f".into(), fields: vec![Field::text("email", "Email", "")] }],
                        buttons: vec![Button::new("account:cancel", "Cancel"), Button::primary("account:ok", "Continue", "")],
                        width: 0,
                    });
                }
            }
            Mode::Week | Mode::Month => {
                s.title = "Calendar — CAL42".into();
                s.top.title = "14–20 December 2026".into();
                s.top.subtitle = String::new();
                s.top.nav = vec![Button::icon("prev", "Previous", "back"), Button::new("today", "Today")];
                s.top.segmented = Some(Segmented { id: "mode".into(), items: vec!["Day".into(), "Week".into(), "Month".into()], selected: if self.mode == Mode::Week { 1 } else { 2 } });
                s.busy = Some("Syncing calendars".into());
                s.sidebar = Column::new(0, vec![Block::buttons(vec![Button::primary("new", "Event", "plus")]), Block::MiniMonth(mini())]);
                s.detail = Column::new(0, vec![Block::Calendar(if self.mode == Mode::Week { week() } else { month() })]);
            }
            Mode::Wall => {
                s.title = "Launch — NOT42".into();
                s.top.title = "Launch OFF42".into();
                s.top.subtitle = "Wall · saved".into();
                s.sidebar = Column::new(0, vec![Block::buttons(vec![Button::primary("new", "New Note", "plus")])]);
                s.detail = Column::new(0, vec![Block::Wall(wall(self.task_done))]);
                s.strip = vec![vec![Button::icon("add", "Add Card", "plus"), Button::icon("zoomOut", "Zoom Out", "zoomOut")]];
            }
        }
        s
    }

    fn event(&mut self, event: Event) -> Vec<Effect> {
        self.log.lock().unwrap().push(event.clone());
        match event {
            Event::Select { list, id } if list == "messages" => {
                self.selected = id;
                vec![]
            }
            Event::Text { id, value } if id == "editor" => {
                self.editor = value;
                vec![]
            }
            Event::Task { checked, .. } => {
                self.task_done = checked;
                vec![]
            }
            Event::Click(id) if id == "reply" => vec![Effect::toast("Reply saved to Drafts")],
            Event::Click(id) if id == "account:cancel" => {
                self.mode = Mode::Mail;
                vec![]
            }
            Event::Click(id) if id == "forward" => vec![Effect::Confirm { request: "fwd".into(), title: "Forward?".into(), text: "With attachments".into(), ok: "Forward".into(), cancel: "Cancel".into(), danger: false }],
            Event::Click(id) if id == "att1:save" => vec![Effect::PickSave { request: "save".into(), title: "Save As".into(), name: "Contract_17.docx".into(), filters: vec![FileFilter::new("Word", &["docx"])] }],
            Event::Link(link) => vec![Effect::OpenUrl(format!("https://example.org/{link}"))],
            _ => vec![],
        }
    }
}

fn harness(mode: Mode, dark: bool) -> (PaneHarness, Arc<Mutex<Vec<Event>>>) {
    let (fake, log) = Fake::new(mode);
    (pane_harness(Box::new(fake), dark), log)
}

/// The element labelled `label` with `role` (a card's or task's own text is a label of the same name).
fn find<'a>(h: &'a PaneHarness, label: &'a str, role: Role) -> egui_kittest::Node<'a> {
    h.query_all_by_label(label).find(|n| n.accesskit_node().role() == role).unwrap_or_else(|| panic!("no {role:?} labelled {label:?}"))
}

fn has(log: &Arc<Mutex<Vec<Event>>>, wanted: &Event) -> bool {
    log.lock().unwrap().iter().any(|e| e == wanted)
}

fn press_at(h: &mut PaneHarness, pos: Pos2) {
    h.hover_at(pos);
    h.run_steps(1);
    h.drag_at(pos);
    h.run_steps(1);
    h.drop_at(pos);
    h.run_steps(2);
}

fn wheel(h: &mut PaneHarness, pos: Pos2, dy: f32) {
    h.hover_at(pos);
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: Vec2::new(0.0, dy),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(20);
}

/// Two clicks in one frame: a double click whatever time a harness step takes.
fn double_click(h: &mut PaneHarness, pos: Pos2) {
    h.hover_at(pos);
    h.run_steps(1);
    for pressed in [true, false, true, false] {
        h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    }
    h.run_steps(2);
}

fn drag(h: &mut PaneHarness, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.run_steps(1);
    h.drag_at(from);
    h.run_steps(1);
    for t in [0.25, 0.5, 0.75, 1.0] {
        h.hover_at(from + (to - from) * t);
        h.run_steps(1);
    }
    h.drop_at(to);
    h.run_steps(2);
}

#[test]
fn every_block_kind_draws_in_both_themes() {
    for dark in [false, true] {
        let theme = if dark { "dark" } else { "light" };
        for (mode, name) in [(Mode::Mail, "mail"), (Mode::Dialog, "dialog"), (Mode::Week, "week"), (Mode::Month, "month"), (Mode::Wall, "wall")] {
            let (mut h, _) = harness(mode, dark);
            h.run_steps(2);
            for label in ["Top bar", "Detail", "Status"] {
                assert!(h.query_by_label(label).is_some(), "{name} {theme}: {label:?} is drawn");
            }
            pane_shot(&mut h, &format!("pane-{name}-{theme}"));
        }
    }
    let (h, _) = harness(Mode::Mail, false);
    for label in ["Compose", "Inbox", "Work", "Irina Sokolova", "Contract_17.docx", "Subject", "App password", "Account", "All day", "Date", "Message text", "Calls in COM42", "the plan", "Message", "Send", "Bold", "Search mail", "Sidebar", "List", "Tool strip", "No message selected", "Nothing here"] {
        assert!(h.query_all_by_label(label).next().is_some(), "mail screen: no element labelled {label:?}");
    }
}

#[test]
fn row_click_selects_and_double_click_activates() {
    let (mut h, log) = harness(Mode::Mail, false);
    h.get_by_label("Alexei Kim").click();
    h.run_steps(2);
    assert!(has(&log, &Event::Select { list: "messages".into(), id: "m2".into() }));
    let rect = h.get_by_label("Alexei Kim").rect();
    double_click(&mut h, rect.center());
    assert!(has(&log, &Event::Activate { list: "messages".into(), id: "m2".into() }), "double click opens the row");
    // Down moves the selection in the last clicked list; Enter opens it.
    log.lock().unwrap().clear();
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    assert!(has(&log, &Event::Select { list: "messages".into(), id: "m3".into() }), "{:?}", log.lock().unwrap());
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(has(&log, &Event::Activate { list: "messages".into(), id: "m3".into() }));
    // A row's checkbox toggles; the rest of the row selects.
    let work = h.get_by_label("Work").rect();
    press_at(&mut h, Pos2::new(work.left() + 18.0, work.center().y));
    assert!(has(&log, &Event::Toggle { id: "work".into(), value: false }), "{:?}", log.lock().unwrap());
}

#[test]
fn buttons_chips_tabs_and_menus_send_clicks() {
    let (mut h, log) = harness(Mode::Mail, false);
    for (label, id) in [("Compose", "compose"), ("Unread", "unread"), ("Settings", "settings"), ("Bold", "bold"), ("Contract_17.docx", "att1")] {
        find(&h, label, Role::Button).click();
        h.run_steps(2);
        assert!(has(&log, &Event::Click(id.into())), "{label} sends Click({id}): {:?}", log.lock().unwrap());
    }
    h.get_by_label("Details").click();
    h.run_steps(2);
    assert!(has(&log, &Event::Segment { id: "tabs".into(), index: 1 }));
    // The form is below the fold: the wheel over the detail column scrolls it.
    let detail = h.get_by_label("Detail").rect();
    while h.get_by_label("All day").rect().bottom() > detail.bottom() - 80.0 {
        wheel(&mut h, detail.center(), -200.0);
    }
    h.get_by_label("All day").click();
    h.run_steps(2);
    assert!(has(&log, &Event::Toggle { id: "allday".into(), value: true }));
    h.get_by_label("2026-12-15").click();
    h.run_steps(2);
    assert!(has(&log, &Event::Click("mini:2026-12-15".into())), "mini month day");
    // Menu shortcuts: the most specific first; plain keys only outside text fields.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::R);
    h.run_steps(2);
    assert!(has(&log, &Event::Click("refresh".into())));
    h.key_press_modifiers(Modifiers::COMMAND, Key::N);
    h.run_steps(2);
    assert!(has(&log, &Event::Click("compose".into())));
    h.key_press(Key::Delete);
    h.run_steps(2);
    assert!(has(&log, &Event::Click("delete".into())), "Delete runs the menu item bound to it");
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(has(&log, &Event::Key("Escape".into())), "an unbound key goes to the model");
    // Links and the link effect (a fresh window: the text is at the top of the detail column).
    let (mut h, log) = harness(Mode::Mail, false);
    h.get_by_label("the plan").click();
    h.run_steps(3);
    assert!(has(&log, &Event::Link("note:Plan.md".into())));
    assert_eq!(h.state().opened(), ["https://example.org/note:Plan.md"]);
}

#[test]
fn typing_sends_text_and_enter_submits() {
    let (mut h, log) = harness(Mode::Mail, false);
    h.get_by_label("Message text").focus();
    h.run_steps(1);
    h.get_by_label("Message text").type_text("!");
    h.run_steps(2);
    let texts: Vec<Event> = log.lock().unwrap().iter().filter(|e| matches!(e, Event::Text { id, .. } if id == "editor")).cloned().collect();
    assert!(matches!(texts.last(), Some(Event::Text { value, .. }) if value.contains('!') && value.contains("Draft")), "{texts:?}");
    h.get_by_label("Message").focus();
    h.run_steps(1);
    h.get_by_label("Message").type_text("hi");
    h.run_steps(1);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(has(&log, &Event::Text { id: "composer".into(), value: "hi".into() }));
    assert!(has(&log, &Event::Submit("composer".into())));
    h.get_by_label("Search mail").focus();
    h.run_steps(1);
    h.get_by_label("Search mail").type_text("kim");
    h.run_steps(1);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(has(&log, &Event::Text { id: "search".into(), value: "kim".into() }));
    assert!(has(&log, &Event::Submit("search".into())));
    // A date field sends its value only once it is a real date.
    h.get_by_label("Date").focus();
    h.run_steps(1);
    h.key_press(Key::Backspace);
    h.run_steps(2);
    assert!(!log.lock().unwrap().iter().any(|e| matches!(e, Event::Value { id, .. } if id == "date")), "2026-12-2 is not a date");
    h.get_by_label("Date").type_text("1");
    h.run_steps(2);
    assert!(has(&log, &Event::Value { id: "date".into(), value: "2026-12-21".into() }));
}

#[test]
fn task_boxes_toggle() {
    let (mut h, log) = harness(Mode::Mail, false);
    find(&h, "Calls in COM42", Role::CheckBox).click();
    h.run_steps(2);
    assert!(has(&log, &Event::Task { id: "body".into(), index: 0, checked: true }));
    find(&h, "Calls in COM42", Role::CheckBox).click();
    h.run_steps(2);
    assert!(has(&log, &Event::Task { id: "body".into(), index: 0, checked: false }), "the box shows the model's new state");
}

#[test]
fn dialog_cancels_with_escape() {
    let (mut h, log) = harness(Mode::Dialog, false);
    assert!(h.query_by_label("Add Account").is_some());
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(has(&log, &Event::Click("account:cancel".into())));
    assert!(h.query_by_label("Add Account").is_none(), "the model closed the dialog");
    assert!(!has(&log, &Event::Key("Escape".into())), "Escape belongs to the dialog");
}

#[test]
fn toasts_confirmations_and_pickers() {
    let (mut h, log) = harness(Mode::Mail, false);
    h.get_by_label("Reply").click();
    h.run_steps(3);
    assert_eq!(h.state().snack_text(), Some("Reply saved to Drafts"));
    assert!(h.query_by_label("Notification").is_some());
    pane_shot(&mut h, "pane-mail-toast");
    h.get_by_label("Dismiss").click();
    h.run_steps(2);
    assert!(h.state().snack_text().is_none());
    h.get_by_label("Forward").click();
    h.run_steps(3);
    assert_eq!(h.state().confirm_request(), Some("fwd"));
    assert!(h.query_by_label("Forward?").is_some());
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(has(&log, &Event::Confirmed { request: "fwd".into(), ok: false }));
    h.get_by_label("Save As…").click();
    h.run_steps(3);
    assert_eq!(h.state().pick_request(), Some("save"));
    h.state_mut().answer_pick(vec!["/tmp/x.docx".into()]);
    assert!(has(&log, &Event::Picked { request: "save".into(), paths: vec!["/tmp/x.docx".into()] }));
}

#[test]
fn calendar_slots_and_moves() {
    let (mut h, log) = harness(Mode::Week, false);
    let grid = h.get_by_label("Hours").rect();
    let detail = h.get_by_label("Detail").rect();
    let col_w = (detail.width() - crate::pane::calendar_gutter()) / 7.0;
    // The view opens at 08:00: the top of the visible grid.
    let x = detail.left() + crate::pane::calendar_gutter() + 2.5 * col_w;
    let visible_top = h.get_by_label("All-day").rect().bottom();
    let hour = crate::pane::calendar_hour_height();
    let offset = visible_top - grid.top();
    let y = visible_top + 2.0 * hour + 20.0; // 10:20 when scrolled to 08:00
    press_at(&mut h, Pos2::new(x, y));
    let minute = (((y - grid.top() - 6.0) / hour * 60.0) as u32) / 30 * 30;
    assert!(offset > 7.0 * hour, "scrolled to the first hour (offset {offset})");
    assert!(has(&log, &Event::CalSlot { id: "cal".into(), date: "2026-12-16".into(), minute: Some(minute) }), "{:?}", log.lock().unwrap());
    assert_eq!(minute, 600, "10:20 rounds down to 10:00");
    h.get_by_label("Stand-up").click();
    h.run_steps(2);
    assert!(has(&log, &Event::Click("standup".into())));
    let block = h.get_by_label("Stand-up").rect();
    drag(&mut h, block.center(), block.center() + Vec2::new(col_w, hour));
    assert!(has(&log, &Event::CalMove { id: "cal".into(), item: "standup".into(), date: "2026-12-15".into(), minute: 600 }), "{:?}", log.lock().unwrap());
    h.get_by_label("Trip to Vilnius").click();
    h.run_steps(2);
    assert!(has(&log, &Event::Click("trip".into())));
    h.get_by_label("Month").click();
    h.run_steps(2);
    assert!(has(&log, &Event::Segment { id: "mode".into(), index: 2 }));

    let (mut h, log) = harness(Mode::Month, false);
    h.get_by_label("Event 0").click();
    h.run_steps(2);
    assert!(has(&log, &Event::Click("chip0".into())));
    let cell = h.query_all_by_label("2026-12-04").map(|n| n.rect()).max_by(|a, b| a.area().total_cmp(&b.area())).unwrap();
    press_at(&mut h, cell.center() + Vec2::new(0.0, cell.height() / 3.0));
    assert!(has(&log, &Event::CalSlot { id: "cal".into(), date: "2026-12-04".into(), minute: None }), "{:?}", log.lock().unwrap());
}

#[test]
fn wall_cards_click_open_drag_and_tick() {
    let (mut h, log) = harness(Mode::Wall, false);
    find(&h, "Ideas", Role::Button).click();
    h.run_steps(2);
    assert!(has(&log, &Event::Click("ideas".into())));
    let card = find(&h, "Meeting 18.12", Role::Button).rect();
    double_click(&mut h, card.center());
    assert!(has(&log, &Event::Activate { list: "wall".into(), id: "meeting".into() }), "{:?}", log.lock().unwrap());
    drag(&mut h, card.center(), card.center() + Vec2::new(40.0, 30.0));
    let moved = log.lock().unwrap().iter().find_map(|e| match e {
        Event::CardMove { id, card, x, y } if id == "wall" && card == "meeting" => Some((*x, *y)),
        _ => None,
    });
    let (x, y) = moved.expect("dragging a card sends CardMove");
    assert!((x - 760.0).abs() < 1.5 && (y - 150.0).abs() < 1.5, "moved by the drag in wall points: {x},{y}");
    find(&h, "Video player", Role::CheckBox).click();
    h.run_steps(2);
    assert!(has(&log, &Event::Task { id: "plan".into(), index: 0, checked: true }));
}
