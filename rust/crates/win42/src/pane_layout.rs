//! Portable geometry of the Win32 pane host (`pane.rs`), the window of EML42, CAL42, NOT42 and COM42.
//!
//! The host draws a `pane42::Screen` with the cross-platform kit (DESIGN.md "Web kit and app layout", "Shape and
//! navigation rules — approved 2026-12-20", "Windows window layout"; canvas board `cal_win`): a 48 px top bar, an
//! optional tool strip, up to three columns separated by 1 px lines (tinted sidebar, list, detail) and a status line.
//! Everything here is in 96-dpi logical pixels and free of Win32, so it is unit-tested on every platform: the frame
//! and column widths, every block turned into a display list (`Draw`), its clickable areas (`HitArea`) and the native
//! controls it needs (`ControlSlot`), calendar slot/minute mapping, wall drag maths, chat bubble wrapping, shortcut
//! parsing and the small rules the host applies (safe links, date fields, menu changes). The Win32 side only paints
//! the display list, places one native control per slot and turns hits into `pane42::Event`s.
#![cfg_attr(not(windows), allow(dead_code))]
use pane42::*;
use std::collections::HashMap;

pub(crate) type Rgb = [u8; 3];

/// The top bar under the title row.
pub(crate) const TOP_H: f32 = 48.0;
/// The optional tool strip.
pub(crate) const STRIP_H: f32 = 40.0;
pub(crate) const STATUS_H: f32 = 26.0;
pub(crate) const SIDEBAR_W: f32 = 240.0;
pub(crate) const LIST_W: f32 = 360.0;
pub(crate) const DETAIL_MIN: f32 = 320.0;
pub(crate) const DIALOG_W: f32 = 480.0;
/// Calendar day/week geometry (`cal_win`: 56 px hour gutter, 44 px day header, 52 px hours).
pub(crate) const CAL_GUTTER: f32 = 56.0;
pub(crate) const CAL_HEAD: f32 = 44.0;
pub(crate) const CAL_HOUR_MIN: f32 = 48.0;
pub(crate) const CAL_ALLDAY_ROW: f32 = 24.0;
/// Minutes a calendar click snaps to, and a dragged event.
pub(crate) const SLOT_MINUTES: u32 = 30;
pub(crate) const MOVE_MINUTES: u32 = 15;
/// Pointer travel (logical px) before a press becomes a drag.
pub(crate) const DRAG_START: f32 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct R {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl R {
    pub(crate) const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub(crate) fn right(&self) -> f32 {
        self.x + self.w
    }
    pub(crate) fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub(crate) fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub(crate) fn offset(&self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            ..*self
        }
    }
    pub(crate) fn inset(&self, d: f32) -> Self {
        Self {
            x: self.x + d,
            y: self.y + d,
            w: (self.w - 2.0 * d).max(0.0),
            h: (self.h - 2.0 * d).max(0.0),
        }
    }
    pub(crate) fn intersects(&self, other: &R) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }
}

/// Semantic colours; the painter resolves them for the current appearance and app accent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Ink {
    Text,
    Secondary,
    Disabled,
    /// The app accent as text or an icon.
    Accent,
    /// The accent's soft container and the text on it.
    Soft,
    OnSoft,
    /// Content background (list and detail columns, dialogs).
    Surface,
    /// The tinted sidebar.
    Sidebar,
    /// Window chrome (top bar, status line).
    Chrome,
    /// Search capsules, segmented tracks, code blocks.
    Field,
    /// 1 px lines between panels; row lines are lighter.
    Separator,
    Divider,
    RowLine,
    Strip,
    /// Tool groups in the strip: fill and border.
    Group,
    GroupLine,
    /// Destructive actions.
    Danger,
    White,
    /// Another person's chat bubble.
    Bubble,
    /// Today's column in a week view: the accent barely tinting the surface.
    TodayTint,
    /// An exact colour (avatars, calendar colours, swatches).
    Rgb(Rgb),
    /// A colour's soft fill on the surface (calendar events, wall groups).
    Tint(Rgb),
    /// A wall card's paper colour (kept light in light mode, darkened in dark mode).
    Card(Rgb),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Font {
    pub size: u8,
    pub weight: u16,
    pub italic: bool,
    pub mono: bool,
}

impl Font {
    pub(crate) const fn new(size: u8, weight: u16) -> Self {
        Self {
            size,
            weight,
            italic: false,
            mono: false,
        }
    }
    pub(crate) const fn body() -> Self {
        Self::new(14, 400)
    }
    pub(crate) fn line_height(&self) -> f32 {
        (f32::from(self.size) * 1.42).round()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Align {
    Left,
    Center,
    Right,
}

/// One painting step.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Draw {
    /// Filled rectangle; `radius` 0 is square.
    Fill { r: R, radius: f32, ink: Ink },
    Outline {
        r: R,
        radius: f32,
        width: f32,
        ink: Ink,
    },
    /// One line of text, vertically centred in `r`, cut with an ellipsis when too long.
    Text {
        r: R,
        text: String,
        font: Font,
        ink: Ink,
        align: Align,
    },
    /// A suite icon (design/icons/suite-icons.json) in the square `r`.
    Icon { r: R, name: String, ink: Ink },
    /// The app's own icon (top bar).
    AppIcon { r: R },
    Line {
        a: (f32, f32),
        b: (f32, f32),
        width: f32,
        ink: Ink,
    },
    Path {
        points: Vec<(f32, f32)>,
        width: f32,
        ink: Ink,
        dashed: bool,
    },
    /// Restrict the following steps to `r` (`None` lifts the restriction).
    Clip(Option<R>),
}

/// What a click on an area means.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Hit {
    /// Buttons, chips, cards, card actions, month chips, mini-month days: `Event::Click(id)`.
    Button(String),
    /// Segmented control or underline tabs.
    Tab {
        id: String,
        index: usize,
    },
    /// A list row: click selects, double click or Enter activates.
    Row {
        list: String,
        id: String,
    },
    /// A row checkbox or a toggle field's label.
    Toggle {
        id: String,
        value: bool,
    },
    Task {
        id: String,
        index: u32,
        checked: bool,
    },
    Link(String),
    /// A day header, all-day row or month cell.
    CalSlot {
        id: String,
        date: String,
    },
    /// The hour grid: the minute is worked out where the click lands.
    CalGrid {
        id: String,
        geo: CalGeo,
    },
    /// A calendar event; timed events can be dragged.
    CalItem {
        id: String,
        item: String,
        timed: Option<TimedItem>,
    },
    /// A wall card at its wall position.
    WallCard {
        id: String,
        card: String,
        x: f32,
        y: f32,
        zoom: f32,
    },
}

impl Hit {
    pub(crate) fn draggable(&self) -> bool {
        matches!(
            self,
            Hit::CalItem { timed: Some(_), .. } | Hit::WallCard { .. }
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HitArea {
    pub r: R,
    pub hit: Hit,
    pub enabled: bool,
    /// Hover highlight radius (`None`: no highlight).
    pub hover: Option<f32>,
    /// Tooltip (icon buttons).
    pub tip: String,
}

/// A native control the host keeps for an id.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ControlKind {
    Edit {
        multiline: bool,
        secret: bool,
        placeholder: String,
        mono: bool,
        submit: bool,
    },
    Combo {
        options: Vec<String>,
        selected: usize,
    },
    Check {
        value: bool,
    },
    Date,
    Time,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ControlSlot {
    pub id: String,
    pub kind: ControlKind,
    pub value: String,
    pub r: R,
    /// Background behind the control's text.
    pub ink: Ink,
}

/// A list's rows in order, for keyboard selection and scrolling a row into view.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ListInfo {
    pub id: String,
    pub rows: Vec<(String, R)>,
    pub selected: Option<usize>,
}

/// An area with its own scrolling (calendar hours, a wall).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Scroller {
    pub id: String,
    pub r: R,
    pub offset: (f32, f32),
    pub max: (f32, f32),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Display {
    pub draws: Vec<Draw>,
    pub hits: Vec<HitArea>,
    pub controls: Vec<ControlSlot>,
    pub lists: Vec<ListInfo>,
    pub scrollers: Vec<Scroller>,
    /// Height of everything laid out.
    pub height: f32,
    /// The column holds a chat: it stays scrolled to the newest message.
    pub chat: bool,
}

impl Display {
    fn fill(&mut self, r: R, radius: f32, ink: Ink) {
        self.draws.push(Draw::Fill { r, radius, ink });
    }
    fn text(&mut self, r: R, text: impl Into<String>, font: Font, ink: Ink, align: Align) {
        let text = text.into();
        if !text.is_empty() {
            self.draws.push(Draw::Text {
                r,
                text,
                font,
                ink,
                align,
            });
        }
    }
    fn icon(&mut self, r: R, name: &str, ink: Ink) {
        if !name.is_empty() {
            self.draws.push(Draw::Icon {
                r,
                name: name.into(),
                ink,
            });
        }
    }
    fn hit(&mut self, r: R, hit: Hit, enabled: bool, hover: Option<f32>) {
        self.hits.push(HitArea {
            r,
            hit,
            enabled,
            hover,
            tip: String::new(),
        });
    }
    fn line(&mut self, a: (f32, f32), b: (f32, f32), ink: Ink) {
        self.draws.push(Draw::Line {
            a,
            b,
            width: 1.0,
            ink,
        });
    }
    /// Moves everything by (`dx`, `dy`) (footer blocks laid out from 0 and pinned later).
    pub(crate) fn shift(&mut self, dx: f32, dy: f32) {
        for d in &mut self.draws {
            match d {
                Draw::Fill { r, .. }
                | Draw::Outline { r, .. }
                | Draw::Text { r, .. }
                | Draw::Icon { r, .. }
                | Draw::AppIcon { r } => *r = r.offset(dx, dy),
                Draw::Line { a, b, .. } => {
                    *a = (a.0 + dx, a.1 + dy);
                    *b = (b.0 + dx, b.1 + dy);
                }
                Draw::Path { points, .. } => {
                    points.iter_mut().for_each(|p| *p = (p.0 + dx, p.1 + dy))
                }
                Draw::Clip(Some(r)) => *r = r.offset(dx, dy),
                Draw::Clip(None) => {}
            }
        }
        for h in &mut self.hits {
            h.r = h.r.offset(dx, dy);
            if let Hit::CalGrid { geo, .. }
            | Hit::CalItem {
                timed: Some(TimedItem { geo, .. }),
                ..
            } = &mut h.hit
            {
                geo.shift(dx, dy);
            }
        }
        for c in &mut self.controls {
            c.r = c.r.offset(dx, dy);
        }
        for l in &mut self.lists {
            l.rows.iter_mut().for_each(|(_, r)| *r = r.offset(dx, dy));
        }
        for s in &mut self.scrollers {
            s.r = s.r.offset(dx, dy);
        }
    }
}

/// Text widths in logical pixels; the Win32 host measures with GDI, tests with a fixed advance.
pub(crate) trait Measure {
    fn width(&self, text: &str, font: Font) -> f32;
}

/// Which column a block sits in (rows are full-width with lines in the list, inset pills in the sidebar).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Sidebar,
    List,
    Detail,
    Dialog,
}

/// A drag in progress: the item follows the pointer.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DragPreview {
    pub block: String,
    pub item: String,
    pub dx: f32,
    pub dy: f32,
}

pub(crate) struct Ctx<'a> {
    pub measure: &'a dyn Measure,
    pub place: Place,
    pub width: f32,
    /// Visible height of the scrolling area (calendars and walls fill what is left of it).
    pub viewport: f32,
    /// Scroll offsets of calendars and walls by block id.
    pub offsets: &'a HashMap<String, (f32, f32)>,
    pub drag: Option<&'a DragPreview>,
}

// ---------------------------------------------------------------------------------------------------------------
// Window frame
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FrameGeo {
    pub top: R,
    pub strip: Option<R>,
    pub sidebar: Option<R>,
    pub list: Option<R>,
    pub detail: R,
    pub status: Option<R>,
    /// 1 px lines between the bars and columns.
    pub lines: Vec<R>,
}

/// Places the bars and columns in a client area of `width` × `height` whose first `top` pixels are the title row.
/// Column widths come from the app (0: 240 sidebar, 360 list); when the window is narrow the list, then the sidebar
/// give way so the detail keeps at least 320 px. The last column present takes what is left.
pub(crate) fn frame(width: f32, height: f32, top: f32, screen: &Screen) -> FrameGeo {
    let mut f = FrameGeo {
        top: R::new(0.0, top, width, TOP_H),
        ..Default::default()
    };
    let mut y = top + TOP_H;
    f.lines.push(R::new(0.0, y, width, 1.0));
    y += 1.0;
    if !screen.strip.is_empty() {
        f.strip = Some(R::new(0.0, y, width, STRIP_H));
        y += STRIP_H;
        f.lines.push(R::new(0.0, y, width, 1.0));
        y += 1.0;
    }
    let mut bottom = height;
    if !screen.status.is_empty() {
        bottom -= STATUS_H;
        f.status = Some(R::new(0.0, bottom, width, STATUS_H));
        f.lines.push(R::new(0.0, bottom - 1.0, width, 1.0));
        bottom -= 1.0;
    }
    let h = (bottom - y).max(0.0);
    let pick = |c: &Column, default: f32| {
        (!c.is_empty()).then_some(if c.width > 0 { c.width as f32 } else { default })
    };
    let mut side = pick(&screen.sidebar, SIDEBAR_W);
    let mut list = pick(&screen.list, LIST_W);
    let detail_used = !screen.detail.is_empty() || (side.is_none() && list.is_none());
    if detail_used {
        let lines = side.map_or(0.0, |_| 1.0) + list.map_or(0.0, |_| 1.0);
        let mut over = side.unwrap_or(0.0) + list.unwrap_or(0.0) + lines + DETAIL_MIN - width;
        if over > 0.0 {
            if let Some(l) = list.as_mut() {
                let give = over.min((*l - 240.0).max(0.0));
                *l -= give;
                over -= give;
            }
        }
        if over > 0.0 {
            if let Some(s) = side.as_mut() {
                let give = over.min((*s - 180.0).max(0.0));
                *s -= give;
            }
        }
    }
    let mut x = 0.0;
    if let Some(w) = side {
        let w = if !detail_used && list.is_none() {
            width
        } else {
            w.min(width)
        };
        f.sidebar = Some(R::new(x, y, w, h));
        x += w;
        if x < width {
            f.lines.push(R::new(x, y, 1.0, h));
            x += 1.0;
        }
    }
    if let Some(w) = list {
        let w = if !detail_used {
            (width - x).max(0.0)
        } else {
            w.min((width - x).max(0.0))
        };
        f.list = Some(R::new(x, y, w, h));
        x += w;
        if detail_used && x < width {
            f.lines.push(R::new(x, y, 1.0, h));
            x += 1.0;
        }
    }
    f.detail = if detail_used {
        R::new(x, y, (width - x).max(0.0), h)
    } else {
        R::new(width, y, 0.0, h)
    };
    f
}

// ---------------------------------------------------------------------------------------------------------------
// Text wrapping
// ---------------------------------------------------------------------------------------------------------------

/// A styled run before wrapping.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RunIn {
    pub text: String,
    pub font: Font,
    pub ink: Ink,
    pub link: Option<String>,
    pub strike: bool,
}

impl RunIn {
    pub(crate) fn plain(text: impl Into<String>, font: Font, ink: Ink) -> Self {
        Self {
            text: text.into(),
            font,
            ink,
            link: None,
            strike: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Piece {
    pub run: usize,
    pub text: String,
    pub x: f32,
    pub w: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Line {
    pub pieces: Vec<Piece>,
    pub width: f32,
    pub height: f32,
}

fn tokens(text: &str) -> Vec<&str> {
    // Words, single whitespace runs and line breaks, in order.
    let mut out = Vec::new();
    let mut start = 0;
    let mut kind: Option<u8> = None;
    for (i, c) in text.char_indices() {
        let k = if c == '\n' {
            2
        } else if c.is_whitespace() {
            1
        } else {
            0
        };
        if kind != Some(k) || k == 2 {
            if i > start {
                out.push(&text[start..i]);
            }
            start = i;
            kind = Some(k);
        }
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// Wraps styled runs into lines of at most `width` (a word longer than a line is cut between characters).
pub(crate) fn wrap(runs: &[RunIn], width: f32, m: &dyn Measure) -> Vec<Line> {
    let width = width.max(1.0);
    let mut lines = vec![Line::default()];
    let base = runs
        .first()
        .map(|r| r.font.line_height())
        .unwrap_or(Font::body().line_height());
    fn push(line: &mut Line, run: usize, text: &str, w: f32, h: f32) {
        match line.pieces.last_mut() {
            Some(last) if last.run == run && (last.x + last.w - line.width).abs() < 0.01 => {
                last.text.push_str(text);
                last.w += w;
            }
            _ => line.pieces.push(Piece {
                run,
                text: text.into(),
                x: line.width,
                w,
            }),
        }
        line.width += w;
        line.height = line.height.max(h);
    }
    for (index, run) in runs.iter().enumerate() {
        let h = run.font.line_height();
        for token in tokens(&run.text) {
            if token == "\n" {
                let last = lines.last_mut().unwrap();
                last.height = last.height.max(h);
                lines.push(Line::default());
                continue;
            }
            let w = m.width(token, run.font);
            let line = lines.last_mut().unwrap();
            if token.chars().all(char::is_whitespace) {
                if line.width > 0.0 && line.width + w <= width {
                    push(line, index, token, w, h);
                }
                continue;
            }
            if line.width + w <= width {
                push(line, index, token, w, h);
                continue;
            }
            if line.width > 0.0 {
                // Drop the space the line ended with and start a new line.
                if let Some(last) = line.pieces.last_mut() {
                    let trimmed = last.text.trim_end().to_string();
                    if trimmed.len() != last.text.len() {
                        let cut = m.width(&last.text[trimmed.len()..], runs[last.run].font);
                        last.w -= cut;
                        line.width -= cut;
                        last.text = trimmed;
                    }
                }
                lines.push(Line::default());
            }
            if w <= width {
                push(lines.last_mut().unwrap(), index, token, w, h);
                continue;
            }
            // A very long word: as many characters per line as fit.
            let mut part = String::new();
            for c in token.chars() {
                let mut next = part.clone();
                next.push(c);
                if !part.is_empty() && m.width(&next, run.font) > width {
                    let pw = m.width(&part, run.font);
                    push(lines.last_mut().unwrap(), index, &part, pw, h);
                    lines.push(Line::default());
                    part = c.to_string();
                } else {
                    part = next;
                }
            }
            if !part.is_empty() {
                let pw = m.width(&part, run.font);
                push(lines.last_mut().unwrap(), index, &part, pw, h);
            }
        }
    }
    for line in &mut lines {
        if line.height == 0.0 {
            line.height = base;
        }
    }
    lines
}

/// Plain text wrapped in one style: the lines' strings.
pub(crate) fn wrap_text(text: &str, font: Font, width: f32, m: &dyn Measure) -> Vec<String> {
    wrap(&[RunIn::plain(text, font, Ink::Text)], width, m)
        .into_iter()
        .map(|l| l.pieces.into_iter().map(|p| p.text).collect())
        .collect()
}

/// Draws wrapped runs from (`x`, `y`) with link hits; returns the height used.
fn place_runs(
    out: &mut Display,
    runs: &[RunIn],
    x: f32,
    y: f32,
    width: f32,
    align: Align,
    m: &dyn Measure,
) -> f32 {
    let lines = wrap(runs, width, m);
    let mut top = y;
    for line in &lines {
        let shift = match align {
            Align::Left => 0.0,
            Align::Center => ((width - line.width) / 2.0).max(0.0),
            Align::Right => (width - line.width).max(0.0),
        };
        for piece in &line.pieces {
            let run = &runs[piece.run];
            let r = R::new(x + shift + piece.x, top, piece.w + 1.0, line.height);
            out.text(r, piece.text.clone(), run.font, run.ink, Align::Left);
            if run.strike {
                let mid = top + line.height / 2.0;
                out.line((r.x, mid), (r.x + piece.w, mid), run.ink);
            }
            if let Some(link) = &run.link {
                out.hit(r, Hit::Link(link.clone()), true, None);
            }
        }
        top += line.height;
    }
    top - y
}

// ---------------------------------------------------------------------------------------------------------------
// Blocks
// ---------------------------------------------------------------------------------------------------------------

/// Horizontal padding of a column.
pub(crate) fn padding(place: Place) -> f32 {
    match place {
        Place::Sidebar => 12.0,
        Place::List => 12.0,
        Place::Detail => 24.0,
        Place::Dialog => 24.0,
    }
}

fn full_bleed(block: &Block) -> bool {
    matches!(block, Block::Calendar(_) | Block::Wall(_))
}

/// Lays out a column's blocks (or a dialog's) from the top; `height` is their total.
pub(crate) fn blocks(list: &[Block], ctx: &Ctx) -> Display {
    let mut out = Display::default();
    let pad = padding(ctx.place);
    let gap = 10.0;
    let mut y = if list.first().is_some_and(full_bleed) || ctx.place == Place::Dialog {
        0.0
    } else {
        12.0
    };
    let count = list.len();
    for (index, block) in list.iter().enumerate() {
        let bleed = full_bleed(block)
            || matches!(block, Block::List { .. } if ctx.place == Place::List)
            || matches!(block, Block::Tabs(_) if ctx.place != Place::Dialog);
        let (x, w) = if bleed {
            (0.0, ctx.width)
        } else {
            (pad, (ctx.width - 2.0 * pad).max(40.0))
        };
        let last = index + 1 == count;
        let h = block_at(&mut out, block, x, y, w, last, ctx);
        y += h;
        if !last && h > 0.0 && !bleed {
            y += gap;
        } else if !last && h > 0.0 && matches!(block, Block::Tabs(_)) {
            y += 6.0;
        }
    }
    if count > 0 && !list.last().is_some_and(full_bleed) && ctx.place != Place::Dialog {
        y += 12.0;
    }
    out.height = y;
    out
}

/// The button shape of a style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ButtonSize {
    pub w: f32,
    pub h: f32,
}

pub(crate) fn button_size(b: &Button, m: &dyn Measure, height: f32) -> ButtonSize {
    if b.style == ButtonStyle::Icon {
        return ButtonSize {
            w: height,
            h: height,
        };
    }
    let font = Font::new(13, 500);
    let text = m.width(&b.label, font);
    let icon = if b.icon.is_empty() { 0.0 } else { 16.0 + 6.0 };
    let pad = if b.style == ButtonStyle::Plain {
        10.0
    } else {
        14.0
    };
    ButtonSize {
        w: (text + icon + 2.0 * pad).ceil(),
        h: height,
    }
}

/// Draws one button in `r` and registers its hit.
pub(crate) fn draw_button(out: &mut Display, b: &Button, r: R, big: bool) {
    let font = Font::new(
        if big { 14 } else { 13 },
        if b.style == ButtonStyle::Primary {
            600
        } else {
            500
        },
    );
    let cap = r.h / 2.0;
    let (ink, radius) = match b.style {
        ButtonStyle::Primary => {
            out.fill(r, cap, Ink::Soft);
            (Ink::OnSoft, cap)
        }
        ButtonStyle::Secondary => {
            if b.on {
                out.fill(r, cap, Ink::Soft);
            } else {
                out.draws.push(Draw::Outline {
                    r: r.inset(0.5),
                    radius: cap - 0.5,
                    width: 1.0,
                    ink: Ink::Divider,
                });
            }
            (if b.on { Ink::OnSoft } else { Ink::Text }, cap)
        }
        ButtonStyle::Danger => {
            out.fill(r, cap, Ink::Danger);
            (Ink::White, cap)
        }
        ButtonStyle::Plain => (Ink::Accent, 6.0),
        ButtonStyle::Icon => {
            if b.on {
                out.fill(r, 6.0, Ink::Soft);
            }
            (if b.on { Ink::Accent } else { Ink::Text }, 6.0)
        }
    };
    let ink = if b.enabled { ink } else { Ink::Disabled };
    if b.style == ButtonStyle::Icon {
        let s = (r.h * 0.56).round();
        out.icon(
            R::new(r.x + (r.w - s) / 2.0, r.y + (r.h - s) / 2.0, s, s),
            if b.icon.is_empty() { "more" } else { &b.icon },
            ink,
        );
    } else {
        let pad = if b.style == ButtonStyle::Plain {
            10.0
        } else {
            14.0
        };
        let has_icon = !b.icon.is_empty();
        let content = R::new(r.x + pad, r.y, (r.w - 2.0 * pad).max(0.0), r.h);
        if has_icon {
            // Icon and label are centred as one block.
            out.icon(
                R::new(content.x, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0),
                &b.icon,
                ink,
            );
            out.text(
                R::new(content.x + 22.0, r.y, (content.w - 22.0).max(0.0), r.h),
                b.label.clone(),
                font,
                ink,
                Align::Center,
            );
        } else {
            out.text(content, b.label.clone(), font, ink, Align::Center);
        }
    }
    out.hits.push(HitArea {
        r,
        hit: Hit::Button(b.id.clone()),
        enabled: b.enabled,
        hover: Some(radius),
        tip: if b.style == ButtonStyle::Icon {
            b.label.clone()
        } else {
            String::new()
        },
    });
}

/// Lays buttons out left to right from `x`, wrapping at `w`; returns the height.
fn flow_buttons(
    out: &mut Display,
    buttons: &[Button],
    x: f32,
    y: f32,
    w: f32,
    m: &dyn Measure,
    full: bool,
) -> f32 {
    if buttons.is_empty() {
        return 0.0;
    }
    if full {
        // A lone action in the sidebar spans it ("+ Event", "Import .ics…"); a primary one is taller.
        let b = &buttons[0];
        let h = if b.style == ButtonStyle::Primary {
            40.0
        } else {
            32.0
        };
        draw_button(out, b, R::new(x, y, w, h), b.style == ButtonStyle::Primary);
        return h;
    }
    let (mut cx, mut cy, mut row) = (x, y, 0.0f32);
    for b in buttons {
        let s = button_size(b, m, 32.0);
        if cx > x && cx + s.w > x + w {
            cx = x;
            cy += row + 8.0;
            row = 0.0;
        }
        draw_button(out, b, R::new(cx, cy, s.w.min(w), s.h), false);
        cx += s.w + 8.0;
        row = row.max(s.h);
    }
    cy + row - y
}

/// Buttons right-aligned in `r` (Person actions, input actions, dialog buttons); returns the left edge used.
fn right_buttons(
    out: &mut Display,
    buttons: &[Button],
    right: f32,
    y: f32,
    h: f32,
    m: &dyn Measure,
) -> f32 {
    let mut x = right;
    for b in buttons.iter().rev() {
        let s = button_size(b, m, h);
        x -= s.w;
        draw_button(out, b, R::new(x, y, s.w, h), false);
        x -= 8.0;
    }
    x + 8.0
}

fn avatar(out: &mut Display, a: &Avatar, r: R) {
    out.fill(r, r.w / 2.0, Ink::Rgb(a.color));
    let size = if r.w >= 40.0 {
        15
    } else if r.w >= 30.0 {
        12
    } else {
        10
    };
    out.text(
        r,
        a.initials.clone(),
        Font::new(size, 600),
        Ink::White,
        Align::Center,
    );
    if a.online {
        let d = (r.w * 0.3).max(8.0);
        let dot = R::new(r.right() - d + 1.0, r.bottom() - d + 1.0, d, d);
        out.fill(dot, d / 2.0, Ink::Surface);
        out.fill(dot.inset(1.5), d / 2.0 - 1.5, Ink::Rgb([0x18, 0x80, 0x38]));
    }
}

fn checkbox(out: &mut Display, r: R, checked: bool) {
    if checked {
        out.fill(r, 4.0, Ink::Accent);
        out.icon(r.inset(1.0), "check", Ink::White);
    } else {
        out.draws.push(Draw::Outline {
            r: r.inset(0.5),
            radius: 3.5,
            width: 1.0,
            ink: Ink::Secondary,
        });
    }
}

fn text_style(style: TextStyle) -> (Font, Ink) {
    match style {
        TextStyle::Body => (Font::new(14, 400), Ink::Text),
        TextStyle::Secondary => (Font::new(13, 400), Ink::Secondary),
        TextStyle::Caption => (Font::new(12, 400), Ink::Secondary),
        TextStyle::Title => (Font::new(16, 600), Ink::Text),
        TextStyle::Mono => (
            Font {
                mono: true,
                ..Font::new(13, 400)
            },
            Ink::Text,
        ),
        TextStyle::Error => (Font::new(13, 400), Ink::Danger),
        TextStyle::Accent => (Font::new(13, 500), Ink::Accent),
    }
}

fn heading_font(level: u8) -> Font {
    match level {
        0 | 1 => Font::new(20, 600),
        2 => Font::new(17, 600),
        _ => Font::new(15, 600),
    }
}

/// Lays out one block at (`x`, `y`) with width `w`; returns its height.
fn block_at(
    out: &mut Display,
    block: &Block,
    x: f32,
    y: f32,
    w: f32,
    last: bool,
    ctx: &Ctx,
) -> f32 {
    let m = ctx.measure;
    match block {
        Block::Heading { text, level } => place_runs(
            out,
            &[RunIn::plain(text.clone(), heading_font(*level), Ink::Text)],
            x,
            y,
            w,
            Align::Left,
            m,
        ),
        Block::Text { text, style } => {
            let (font, ink) = text_style(*style);
            place_runs(
                out,
                &[RunIn::plain(text.clone(), font, ink)],
                x,
                y,
                w,
                Align::Left,
                m,
            )
        }
        Block::Label { text } => {
            let font = Font::new(11, 600);
            out.text(
                R::new(x, y, w, 20.0),
                text.to_uppercase(),
                font,
                Ink::Secondary,
                Align::Left,
            );
            20.0
        }
        Block::Rich { id, paragraphs } => rich(out, id, paragraphs, x, y, w, 0, m),
        Block::Person {
            avatar: a,
            title,
            subtitle,
            actions,
        } => {
            let h = 44.0;
            avatar(out, a, R::new(x, y + 4.0, 36.0, 36.0));
            let left = right_buttons(out, actions, x + w, y + 6.0, 32.0, m);
            let tw = (left - 8.0 - (x + 46.0)).max(20.0);
            if subtitle.is_empty() {
                out.text(
                    R::new(x + 46.0, y, tw, h),
                    title.clone(),
                    Font::new(14, 600),
                    Ink::Text,
                    Align::Left,
                );
            } else {
                out.text(
                    R::new(x + 46.0, y + 3.0, tw, 20.0),
                    title.clone(),
                    Font::new(14, 600),
                    Ink::Text,
                    Align::Left,
                );
                out.text(
                    R::new(x + 46.0, y + 23.0, tw, 18.0),
                    subtitle.clone(),
                    Font::new(12, 400),
                    Ink::Secondary,
                    Align::Left,
                );
            }
            h
        }
        Block::Buttons { buttons } => {
            let full = ctx.place == Place::Sidebar
                && buttons.len() == 1
                && buttons[0].style != ButtonStyle::Icon;
            flow_buttons(out, buttons, x, y, w, m, full)
        }
        Block::Chips { chips } => {
            let font = Font::new(13, 500);
            let (mut cx, mut cy) = (x, y);
            for chip in chips {
                let cw = (m.width(&chip.label, font)
                    + 20.0
                    + if chip.icon.is_empty() { 0.0 } else { 20.0 })
                .ceil();
                if cx > x && cx + cw > x + w {
                    cx = x;
                    cy += 32.0;
                }
                let r = R::new(cx, cy, cw, 26.0);
                if chip.on {
                    out.fill(r, 8.0, Ink::Soft);
                } else {
                    out.draws.push(Draw::Outline {
                        r: r.inset(0.5),
                        radius: 7.5,
                        width: 1.0,
                        ink: Ink::Divider,
                    });
                }
                let ink = if !chip.enabled {
                    Ink::Disabled
                } else if chip.on {
                    Ink::OnSoft
                } else {
                    Ink::Text
                };
                let mut tx = r.x + 10.0;
                if !chip.icon.is_empty() {
                    out.icon(R::new(tx, r.y + 5.0, 16.0, 16.0), &chip.icon, ink);
                    tx += 20.0;
                }
                out.text(
                    R::new(tx, r.y, r.right() - 10.0 - tx, r.h),
                    chip.label.clone(),
                    font,
                    ink,
                    Align::Left,
                );
                out.hit(r, Hit::Button(chip.id.clone()), chip.enabled, Some(8.0));
                cx += cw + 6.0;
            }
            if chips.is_empty() {
                0.0
            } else {
                cy + 26.0 - y
            }
        }
        Block::Tabs(seg) => tabs(out, seg, x, y, w, m),
        Block::List { id, rows, empty } => list(out, id, rows, empty, x, y, w, ctx),
        Block::Cards { cards } => {
            let cw = w.min(340.0);
            let (mut cx, mut cy) = (x, y);
            for card in cards {
                if cx > x && cx + cw > x + w {
                    cx = x;
                    cy += 64.0;
                }
                let r = R::new(cx, cy, cw, 56.0);
                out.hit(r, Hit::Button(card.id.clone()), true, Some(12.0));
                out.draws.push(Draw::Outline {
                    r: r.inset(0.5),
                    radius: 11.5,
                    width: 1.0,
                    ink: Ink::Separator,
                });
                let well = R::new(r.x + 10.0, r.y + 10.0, 36.0, 36.0);
                out.fill(well, 8.0, Ink::Soft);
                out.icon(
                    well.inset(8.0),
                    if card.icon.is_empty() {
                        "file"
                    } else {
                        &card.icon
                    },
                    Ink::OnSoft,
                );
                let left = right_buttons(out, &card.actions, r.right() - 10.0, r.y + 12.0, 32.0, m);
                let tw = (left - 8.0 - (r.x + 56.0)).max(20.0);
                out.text(
                    R::new(r.x + 56.0, r.y + 9.0, tw, 20.0),
                    card.title.clone(),
                    Font::new(13, 500),
                    Ink::Text,
                    Align::Left,
                );
                out.text(
                    R::new(r.x + 56.0, r.y + 28.0, tw, 18.0),
                    card.subtitle.clone(),
                    Font::new(12, 400),
                    Ink::Secondary,
                    Align::Left,
                );
                cx += cw + 12.0;
            }
            if cards.is_empty() {
                0.0
            } else {
                cy + 56.0 - y
            }
        }
        Block::Form { id: _, fields } => form(out, fields, x, y, w, m),
        Block::Editor { input, rows, mono } => {
            let line = if *mono { 19.0 } else { 20.0 };
            let mut h = (*rows).max(3) as f32 * line + 16.0;
            if last {
                // The last editor of a column fills the column (note and message bodies).
                h = h.max(ctx.viewport - y - 12.0);
            }
            let r = R::new(x, y, w, h);
            out.draws.push(Draw::Outline {
                r: r.inset(0.5),
                radius: 5.5,
                width: 1.0,
                ink: Ink::Divider,
            });
            out.controls.push(ControlSlot {
                id: input.id.clone(),
                kind: ControlKind::Edit {
                    multiline: true,
                    secret: false,
                    placeholder: input.placeholder.clone(),
                    mono: *mono,
                    submit: false,
                },
                value: input.value.clone(),
                r: r.inset(7.0),
                ink: Ink::Surface,
            });
            h
        }
        Block::Input { input, buttons } => {
            let h = 36.0;
            let left = right_buttons(out, buttons, x + w, y + 2.0, 32.0, m);
            let field = R::new(x, y, (left - 8.0 - x).max(60.0), h);
            out.fill(field, h / 2.0, Ink::Field);
            out.controls.push(ControlSlot {
                id: input.id.clone(),
                kind: ControlKind::Edit {
                    multiline: false,
                    secret: false,
                    placeholder: input.placeholder.clone(),
                    mono: false,
                    submit: true,
                },
                value: input.value.clone(),
                r: R::new(
                    field.x + 14.0,
                    field.y + 8.0,
                    (field.w - 28.0).max(10.0),
                    20.0,
                ),
                ink: Ink::Field,
            });
            h
        }
        Block::Chat { id: _, bubbles } => {
            out.chat = true;
            chat(out, bubbles, x, y, w, m)
        }
        Block::Calendar(view) => {
            let h = (ctx.viewport - y).max(if view.mode == CalMode::Month {
                420.0
            } else {
                360.0
            });
            match view.mode {
                CalMode::Month => month(out, view, x, y, w, h, m),
                _ => week(out, view, x, y, w, h, ctx),
            }
            h
        }
        Block::MiniMonth(mini) => mini_month(out, mini, x, y, w),
        Block::Wall(wall) => {
            let h = (ctx.viewport - y).max(320.0);
            wall_view(out, wall, x, y, w, h, ctx);
            h
        }
        Block::Empty {
            icon,
            title,
            text,
            button,
        } => {
            let mut cy = y + 32.0;
            if !icon.is_empty() {
                out.icon(
                    R::new(x + (w - 40.0) / 2.0, cy, 40.0, 40.0),
                    icon,
                    Ink::Secondary,
                );
                cy += 52.0;
            }
            if !title.is_empty() {
                cy += place_runs(
                    out,
                    &[RunIn::plain(title.clone(), Font::new(16, 600), Ink::Text)],
                    x,
                    cy,
                    w,
                    Align::Center,
                    m,
                ) + 6.0;
            }
            if !text.is_empty() {
                let tw = w.min(360.0);
                cy += place_runs(
                    out,
                    &[RunIn::plain(
                        text.clone(),
                        Font::new(13, 400),
                        Ink::Secondary,
                    )],
                    x + (w - tw) / 2.0,
                    cy,
                    tw,
                    Align::Center,
                    m,
                ) + 12.0;
            }
            if let Some(b) = button {
                let s = button_size(b, m, 32.0);
                draw_button(out, b, R::new(x + (w - s.w) / 2.0, cy, s.w, 32.0), false);
                cy += 32.0;
            }
            cy + 24.0 - y
        }
        Block::Divider => {
            out.fill(R::new(x, y + 4.0, w, 1.0), 0.0, Ink::Separator);
            9.0
        }
    }
}

/// Underline tabs: the chosen label in the accent with a 3 px bar, a 1 px divider under the row.
fn tabs(out: &mut Display, seg: &Segmented, x: f32, y: f32, w: f32, m: &dyn Measure) -> f32 {
    let h = 36.0;
    let font = Font::new(13, 500);
    out.fill(R::new(x, y + h - 1.0, w, 1.0), 0.0, Ink::Separator);
    let mut cx = x + 6.0;
    for (index, item) in seg.items.iter().enumerate() {
        let tw = (m.width(item, font) + 24.0).ceil();
        let r = R::new(cx, y, tw, h);
        let on = index == seg.selected;
        out.text(
            r,
            item.clone(),
            if on { Font::new(13, 600) } else { font },
            if on { Ink::Accent } else { Ink::Secondary },
            Align::Center,
        );
        if on {
            out.fill(
                R::new(r.x + 4.0, y + h - 3.0, r.w - 8.0, 3.0),
                1.5,
                Ink::Accent,
            );
        }
        out.hit(
            r,
            Hit::Tab {
                id: seg.id.clone(),
                index,
            },
            true,
            Some(6.0),
        );
        cx += tw;
    }
    h
}

/// Row height for the lines it shows.
pub(crate) fn row_height(row: &Row, place: Place) -> f32 {
    let lines = 1 + usize::from(!row.subtitle.is_empty()) + usize::from(!row.detail.is_empty());
    match (lines, place) {
        (1, Place::Sidebar) => 34.0,
        (1, _) => 40.0,
        (2, _) => 54.0,
        _ => 72.0,
    }
}

#[allow(clippy::too_many_arguments)]
fn list(
    out: &mut Display,
    id: &str,
    rows: &[Row],
    empty: &str,
    x: f32,
    y: f32,
    w: f32,
    ctx: &Ctx,
) -> f32 {
    let m = ctx.measure;
    if rows.is_empty() {
        if empty.is_empty() {
            return 0.0;
        }
        let pad = if ctx.place == Place::List { 14.0 } else { 0.0 };
        return place_runs(
            out,
            &[RunIn::plain(empty, Font::new(13, 400), Ink::Secondary)],
            x + pad,
            y + 12.0,
            w - 2.0 * pad,
            Align::Center,
            m,
        ) + 24.0;
    }
    // In the list column rows run edge to edge with a line under each; elsewhere they are inset pills (radius 8).
    let lined = ctx.place == Place::List;
    let mut info = ListInfo {
        id: id.into(),
        ..Default::default()
    };
    let mut cy = y;
    for (index, row) in rows.iter().enumerate() {
        let h = row_height(row, ctx.place);
        let r = R::new(x, cy, w, h);
        if row.selected {
            out.fill(r, if lined { 0.0 } else { 8.0 }, Ink::Soft);
            info.selected = Some(index);
        }
        if lined {
            out.fill(R::new(x, cy + h - 1.0, w, 1.0), 0.0, Ink::RowLine);
        }
        out.hit(
            r,
            Hit::Row {
                list: id.into(),
                id: row.id.clone(),
            },
            true,
            if row.selected {
                None
            } else {
                Some(if lined { 0.0 } else { 8.0 })
            },
        );
        info.rows.push((row.id.clone(), r));
        let pad = if lined { 14.0 } else { 10.0 };
        let mut left = x + pad;
        let mid = cy + h / 2.0;
        if let Some(checked) = row.checked {
            let b = R::new(left, mid - 8.0, 16.0, 16.0);
            checkbox(out, b, checked);
            out.hit(
                b.inset(-4.0),
                Hit::Toggle {
                    id: row.id.clone(),
                    value: !checked,
                },
                true,
                Some(4.0),
            );
            left += 24.0;
        }
        if let Some(c) = row.swatch {
            out.fill(R::new(left, mid - 7.0, 14.0, 14.0), 4.0, Ink::Rgb(c));
            left += 22.0;
        }
        if let Some(a) = &row.avatar {
            let s = if h >= 54.0 { 36.0 } else { 28.0 };
            let top = if h >= 54.0 { cy + 10.0 } else { mid - s / 2.0 };
            avatar(out, a, R::new(left, top, s, s));
            left += s + 12.0;
        } else if !row.icon.is_empty() {
            let ink = if row.selected { Ink::OnSoft } else { Ink::Text };
            out.icon(
                R::new(
                    left,
                    if h > 40.0 { cy + 10.0 } else { mid - 9.0 },
                    18.0,
                    18.0,
                ),
                &row.icon,
                ink,
            );
            left += 28.0;
        }
        let right = x + w - pad;
        let on_soft = row.selected && !lined;
        let title_ink = if on_soft { Ink::OnSoft } else { Ink::Text };
        let title_font = Font::new(
            13,
            if row.bold || (row.selected && ctx.place == Place::Sidebar) {
                700
            } else {
                400
            },
        );
        let small = Font::new(12, 400);
        let trailing_w = if row.trailing.is_empty() {
            0.0
        } else {
            m.width(&row.trailing, small).ceil() + 8.0
        };
        let marks_w = row.marks.len() as f32 * 18.0;
        let line1 = if h <= 40.0 {
            R::new(left, cy, 0.0, h)
        } else {
            R::new(left, cy + 8.0, 0.0, 20.0)
        };
        let tw = (right - trailing_w - marks_w - left).max(10.0);
        out.text(
            R::new(left, line1.y, tw, line1.h),
            row.title.clone(),
            title_font,
            title_ink,
            Align::Left,
        );
        let title_end = left + m.width(&row.title, title_font).min(tw);
        for (i, mark) in row.marks.iter().enumerate() {
            out.icon(
                R::new(
                    title_end + 4.0 + i as f32 * 18.0,
                    line1.y + (line1.h - 14.0) / 2.0,
                    14.0,
                    14.0,
                ),
                mark,
                Ink::Secondary,
            );
        }
        if !row.trailing.is_empty() {
            out.text(
                R::new(right - trailing_w, line1.y, trailing_w, line1.h),
                row.trailing.clone(),
                small,
                if on_soft { Ink::OnSoft } else { Ink::Secondary },
                Align::Right,
            );
        }
        let mut ly = line1.y + line1.h;
        if !row.subtitle.is_empty() {
            out.text(
                R::new(left, ly, right - left, 18.0),
                row.subtitle.clone(),
                Font::new(13, if row.bold { 600 } else { 400 }),
                title_ink,
                Align::Left,
            );
            ly += 18.0;
        }
        if !row.detail.is_empty() {
            out.text(
                R::new(left, ly, right - left, 18.0),
                row.detail.clone(),
                small,
                Ink::Secondary,
                Align::Left,
            );
        }
        cy += h + if lined { 0.0 } else { 2.0 };
    }
    out.lists.push(info);
    cy - y
}

fn form(out: &mut Display, fields: &[Field], x: f32, y: f32, w: f32, m: &dyn Measure) -> f32 {
    let label = Font::new(12, 500);
    let mut cy = y;
    for (index, field) in fields.iter().enumerate() {
        if index > 0 {
            cy += 12.0;
        }
        match &field.kind {
            FieldKind::Toggle { value } => {
                let r = R::new(x, cy, w, 24.0);
                // A native checkbox with the label drawn beside it (the label also toggles).
                out.controls.push(ControlSlot {
                    id: field.id.clone(),
                    kind: ControlKind::Check { value: *value },
                    value: String::new(),
                    r: R::new(x, cy + 2.0, 20.0, 20.0),
                    ink: Ink::Surface,
                });
                out.text(
                    R::new(x + 28.0, cy, w - 28.0, 24.0),
                    field.label.clone(),
                    Font::new(13, 400),
                    Ink::Text,
                    Align::Left,
                );
                out.hit(
                    R::new(
                        x + 24.0,
                        cy,
                        m.width(&field.label, Font::new(13, 400)) + 8.0,
                        24.0,
                    ),
                    Hit::Toggle {
                        id: field.id.clone(),
                        value: !*value,
                    },
                    true,
                    None,
                );
                cy += r.h;
                continue;
            }
            FieldKind::Note { text } => {
                cy += place_runs(
                    out,
                    &[RunIn::plain(
                        text.clone(),
                        Font::new(12, 400),
                        Ink::Secondary,
                    )],
                    x,
                    cy,
                    w,
                    Align::Left,
                    m,
                );
                continue;
            }
            _ => {}
        }
        if !field.label.is_empty() {
            out.text(
                R::new(x, cy, w, 18.0),
                field.label.clone(),
                label,
                Ink::Secondary,
                Align::Left,
            );
            cy += 20.0;
        }
        let (kind, value, fw, h) = match &field.kind {
            FieldKind::Text {
                value,
                placeholder,
                multiline,
                secret,
            } => (
                ControlKind::Edit {
                    multiline: *multiline,
                    secret: *secret,
                    placeholder: placeholder.clone(),
                    mono: false,
                    submit: false,
                },
                value.clone(),
                w,
                if *multiline { 96.0 } else { 30.0 },
            ),
            FieldKind::Choice { options, selected } => (
                ControlKind::Combo {
                    options: options.clone(),
                    selected: *selected,
                },
                options.get(*selected).cloned().unwrap_or_default(),
                w.min(320.0),
                30.0,
            ),
            FieldKind::Date { value } => (ControlKind::Date, value.clone(), w.min(140.0), 30.0),
            FieldKind::Time { value } => (ControlKind::Time, value.clone(), w.min(90.0), 30.0),
            FieldKind::Toggle { .. } | FieldKind::Note { .. } => unreachable!(),
        };
        let r = R::new(x, cy, fw, h);
        if matches!(kind, ControlKind::Combo { .. }) {
            out.controls.push(ControlSlot {
                id: field.id.clone(),
                kind,
                value,
                r,
                ink: Ink::Surface,
            });
        } else {
            // Text fields: radius 6 with a 1 px border; the borderless native edit sits inside.
            out.draws.push(Draw::Outline {
                r: r.inset(0.5),
                radius: 5.5,
                width: 1.0,
                ink: Ink::Divider,
            });
            let inner = if h > 30.0 {
                r.inset(6.0)
            } else {
                R::new(r.x + 8.0, r.y + 6.0, (r.w - 16.0).max(10.0), 18.0)
            };
            out.controls.push(ControlSlot {
                id: field.id.clone(),
                kind,
                value,
                r: inner,
                ink: Ink::Surface,
            });
        }
        cy += h;
    }
    cy - y
}

/// Rich paragraphs (Markdown-like): headings, lists, task boxes, quotes, code and rules. Task boxes send
/// `Event::Task` with `id`; link spans `Event::Link`. `smaller` shrinks the text (wall cards).
#[allow(clippy::too_many_arguments)]
pub(crate) fn rich(
    out: &mut Display,
    id: &str,
    paragraphs: &[Paragraph],
    x: f32,
    y: f32,
    w: f32,
    smaller: u8,
    m: &dyn Measure,
) -> f32 {
    let mut cy = y;
    for (index, p) in paragraphs.iter().enumerate() {
        if index > 0 {
            cy += 6.0;
        }
        let base = match p.kind {
            ParagraphKind::Heading(level) => heading_font(level),
            ParagraphKind::Code => Font {
                mono: true,
                ..Font::new(13, 400)
            },
            _ => Font::new(14, 400),
        };
        let base = Font {
            size: base.size.saturating_sub(smaller).max(9),
            ..base
        };
        let indent = f32::from(p.indent) * 20.0;
        let (mut lx, mut lw) = (x + indent, (w - indent).max(20.0));
        let line_h = base.line_height();
        let checked = matches!(p.kind, ParagraphKind::Task { checked: true, .. });
        let quote = matches!(p.kind, ParagraphKind::Quote);
        let runs: Vec<RunIn> = p
            .spans
            .iter()
            .map(|s| {
                let font = Font {
                    weight: if s.bold { 600 } else { base.weight },
                    italic: s.italic || quote,
                    mono: s.code || base.mono,
                    ..base
                };
                let ink = if s.link.is_some() {
                    Ink::Accent
                } else if checked || quote {
                    Ink::Secondary
                } else {
                    Ink::Text
                };
                RunIn {
                    text: s.text.clone(),
                    font,
                    ink,
                    link: s.link.clone(),
                    strike: s.strike || checked,
                }
            })
            .collect();
        match &p.kind {
            ParagraphKind::Rule => {
                out.fill(R::new(x, cy + 6.0, w, 1.0), 0.0, Ink::Separator);
                cy += 13.0;
                continue;
            }
            ParagraphKind::Bullet => {
                out.text(
                    R::new(lx, cy, 16.0, line_h),
                    "•",
                    base,
                    Ink::Secondary,
                    Align::Left,
                );
                lx += 18.0;
                lw -= 18.0;
            }
            ParagraphKind::Numbered(n) => {
                let label = format!("{n}.");
                let nw = m.width(&label, base).max(14.0) + 6.0;
                out.text(
                    R::new(lx, cy, nw, line_h),
                    label,
                    base,
                    Ink::Secondary,
                    Align::Left,
                );
                lx += nw;
                lw -= nw;
            }
            ParagraphKind::Task { index, checked } => {
                let b = R::new(lx, cy + (line_h - 16.0) / 2.0, 16.0, 16.0);
                checkbox(out, b, *checked);
                out.hit(
                    b.inset(-4.0),
                    Hit::Task {
                        id: id.into(),
                        index: *index,
                        checked: !*checked,
                    },
                    true,
                    Some(4.0),
                );
                lx += 24.0;
                lw -= 24.0;
            }
            ParagraphKind::Quote => {
                lx += 12.0;
                lw -= 12.0;
            }
            ParagraphKind::Code => {
                lx += 10.0;
                lw -= 20.0;
            }
            _ => {}
        }
        let mut body = Display::default();
        let start = if matches!(p.kind, ParagraphKind::Code) {
            cy + 8.0
        } else {
            cy
        };
        let h = if runs.iter().all(|r| r.text.is_empty()) {
            line_h
        } else {
            place_runs(&mut body, &runs, lx, start, lw.max(20.0), Align::Left, m)
        };
        match p.kind {
            ParagraphKind::Quote => out.fill(R::new(x + indent, cy, 3.0, h), 1.5, Ink::Divider),
            ParagraphKind::Code => out.fill(
                R::new(x + indent, cy, w - indent, h + 16.0),
                6.0,
                Ink::Field,
            ),
            _ => {}
        }
        out.draws.extend(body.draws);
        out.hits.extend(body.hits);
        cy = start
            + h
            + if matches!(p.kind, ParagraphKind::Code) {
                8.0
            } else {
                0.0
            };
        if matches!(p.kind, ParagraphKind::Heading(_)) {
            cy += 2.0;
        }
    }
    cy - y
}

// ---------------------------------------------------------------------------------------------------------------
// Chat
// ---------------------------------------------------------------------------------------------------------------

pub(crate) const BUBBLE_PAD_X: f32 = 13.0;
pub(crate) const BUBBLE_PAD_Y: f32 = 9.0;

/// Size of a bubble's text box: wrapped lines at most `max_w` wide (padding included).
pub(crate) fn bubble_size(text: &str, max_w: f32, m: &dyn Measure) -> (f32, f32, Vec<Line>) {
    let font = Font::new(14, 400);
    let lines = wrap(
        &[RunIn::plain(text, font, Ink::Text)],
        (max_w - 2.0 * BUBBLE_PAD_X).max(20.0),
        m,
    );
    let w = lines.iter().map(|l| l.width).fold(0.0f32, f32::max);
    let h: f32 = lines.iter().map(|l| l.height).sum();
    (w + 2.0 * BUBBLE_PAD_X, h, lines)
}

fn chat(out: &mut Display, bubbles: &[Bubble], x: f32, y: f32, w: f32, m: &dyn Measure) -> f32 {
    let max_w = (w * 0.72).clamp(160.0, 460.0).min(w);
    let small = Font::new(11, 400);
    let mut cy = y + 6.0;
    for b in bubbles {
        if b.system {
            let h = place_runs(
                out,
                &[RunIn::plain(
                    b.text.clone(),
                    Font::new(12, 400),
                    Ink::Secondary,
                )],
                x,
                cy,
                w,
                Align::Center,
                m,
            );
            cy += h + 10.0;
            continue;
        }
        let (tw, th, lines) = bubble_size(&b.text, max_w, m);
        let author = !b.mine && !b.author.is_empty();
        let meta = if b.status.is_empty() {
            b.time.clone()
        } else {
            format!("{} · {}", b.time, b.status)
        };
        let meta_w = m.width(&meta, small) + 2.0 * BUBBLE_PAD_X;
        let reply_h = if b.reply_preview.is_empty() {
            0.0
        } else {
            26.0
        };
        let author_w = if author {
            m.width(&b.author, Font::new(12, 600)) + 2.0 * BUBBLE_PAD_X
        } else {
            0.0
        };
        let bw = tw
            .max(meta_w)
            .max(author_w)
            .max(if reply_h > 0.0 { 140.0 } else { 0.0 })
            .min(max_w);
        let bh =
            BUBBLE_PAD_Y + if author { 18.0 } else { 0.0 } + reply_h + th + 16.0 + BUBBLE_PAD_Y
                - 2.0;
        let bx = if b.mine { x + w - bw } else { x };
        let r = R::new(bx, cy, bw, bh);
        out.fill(r, 16.0, if b.mine { Ink::Soft } else { Ink::Bubble });
        // Clicking a bubble sends `Event::Click(bubble id)`; buttons drawn on it later take precedence.
        if !b.id.is_empty() {
            out.hit(r, Hit::Button(b.id.clone()), true, None);
        }
        let ink = if b.mine { Ink::OnSoft } else { Ink::Text };
        let mut ty = cy + BUBBLE_PAD_Y;
        if author {
            out.text(
                R::new(bx + BUBBLE_PAD_X, ty, bw - 2.0 * BUBBLE_PAD_X, 18.0),
                b.author.clone(),
                Font::new(12, 600),
                Ink::Accent,
                Align::Left,
            );
            ty += 18.0;
        }
        if reply_h > 0.0 {
            out.fill(
                R::new(bx + BUBBLE_PAD_X, ty + 2.0, 3.0, 20.0),
                1.5,
                Ink::Accent,
            );
            out.text(
                R::new(
                    bx + BUBBLE_PAD_X + 9.0,
                    ty,
                    bw - 2.0 * BUBBLE_PAD_X - 9.0,
                    24.0,
                ),
                b.reply_preview.clone(),
                Font::new(12, 400),
                Ink::Secondary,
                Align::Left,
            );
            ty += reply_h;
        }
        for line in &lines {
            for piece in &line.pieces {
                out.text(
                    R::new(bx + BUBBLE_PAD_X + piece.x, ty, piece.w + 1.0, line.height),
                    piece.text.clone(),
                    Font::new(14, 400),
                    ink,
                    Align::Left,
                );
            }
            ty += line.height;
        }
        out.text(
            R::new(bx + BUBBLE_PAD_X, ty, bw - 2.0 * BUBBLE_PAD_X, 16.0),
            meta,
            small,
            if b.mine { Ink::OnSoft } else { Ink::Secondary },
            Align::Right,
        );
        cy += bh + 4.0;
        if !b.reactions.is_empty() {
            let mut rx = if b.mine { bx + bw } else { bx };
            let font = Font::new(12, 400);
            let mut chips = Vec::new();
            for reaction in &b.reactions {
                let cw = m.width(reaction, font) + 14.0;
                chips.push((reaction, cw));
            }
            if b.mine {
                rx -= chips.iter().map(|c| c.1 + 4.0).sum::<f32>();
            }
            for (reaction, cw) in chips {
                let cr = R::new(rx, cy, cw, 22.0);
                out.fill(cr, 8.0, Ink::Field);
                out.text(cr, reaction.clone(), font, Ink::Text, Align::Center);
                rx += cw + 4.0;
            }
            cy += 26.0;
        }
        if let Some(card) = &b.attachment {
            let cw = max_w.min(320.0);
            let cr = R::new(if b.mine { x + w - cw } else { x }, cy, cw, 56.0);
            out.hit(cr, Hit::Button(card.id.clone()), true, Some(12.0));
            out.draws.push(Draw::Outline {
                r: cr.inset(0.5),
                radius: 11.5,
                width: 1.0,
                ink: Ink::Separator,
            });
            let well = R::new(cr.x + 10.0, cr.y + 10.0, 36.0, 36.0);
            out.fill(well, 8.0, Ink::Soft);
            out.icon(
                well.inset(8.0),
                if card.icon.is_empty() {
                    "file"
                } else {
                    &card.icon
                },
                Ink::OnSoft,
            );
            let left = right_buttons(out, &card.actions, cr.right() - 10.0, cr.y + 12.0, 32.0, m);
            let tw = (left - 8.0 - (cr.x + 56.0)).max(20.0);
            out.text(
                R::new(cr.x + 56.0, cr.y + 9.0, tw, 20.0),
                card.title.clone(),
                Font::new(13, 500),
                Ink::Text,
                Align::Left,
            );
            out.text(
                R::new(cr.x + 56.0, cr.y + 28.0, tw, 18.0),
                card.subtitle.clone(),
                Font::new(12, 400),
                Ink::Secondary,
                Align::Left,
            );
            cy += 60.0;
        }
        cy += 6.0;
    }
    cy - y
}

// ---------------------------------------------------------------------------------------------------------------
// Calendar
// ---------------------------------------------------------------------------------------------------------------

/// Where the hour grid of a day/week view lies, in the column's content coordinates.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CalGeo {
    /// Left edge of the first day column.
    pub left: f32,
    /// Where minute 0 of the day would be (already moved by the view's own scrolling).
    pub top: f32,
    pub col_w: f32,
    pub hour_h: f32,
    pub dates: Vec<String>,
    /// The visible hour area.
    pub area: R,
}

impl CalGeo {
    fn shift(&mut self, dx: f32, dy: f32) {
        self.left += dx;
        self.top += dy;
        self.area = self.area.offset(dx, dy);
    }
}

/// A timed event that can be dragged.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TimedItem {
    pub geo: CalGeo,
    pub column: usize,
    pub start: u32,
    pub duration: u32,
}

/// The day column and minute (rounded down to 30) under a point of the hour grid.
pub(crate) fn cal_slot(geo: &CalGeo, x: f32, y: f32) -> Option<(usize, u32)> {
    if !geo.area.contains(x, y) || geo.col_w <= 0.0 || geo.hour_h <= 0.0 {
        return None;
    }
    let column = ((x - geo.left) / geo.col_w).floor();
    if column < 0.0 || column as usize >= geo.dates.len() {
        return None;
    }
    let minute = ((y - geo.top) / geo.hour_h * 60.0).max(0.0) as u32;
    let minute = (minute / SLOT_MINUTES * SLOT_MINUTES).min(24 * 60 - SLOT_MINUTES);
    Some((column as usize, minute))
}

/// The y of a minute in the grid.
pub(crate) fn cal_y(geo: &CalGeo, minute: u32) -> f32 {
    geo.top + minute as f32 / 60.0 * geo.hour_h
}

/// Where a timed event dragged by (`dx`, `dy`) lands: its day column and start minute, snapped to 15 minutes and
/// kept inside the day.
pub(crate) fn cal_move(item: &TimedItem, dx: f32, dy: f32) -> (usize, u32) {
    let geo = &item.geo;
    let columns = geo.dates.len().max(1) as i64;
    let shift = if geo.col_w > 0.0 {
        (dx / geo.col_w).round() as i64
    } else {
        0
    };
    let column = (item.column as i64 + shift).clamp(0, columns - 1) as usize;
    let minutes = if geo.hour_h > 0.0 {
        dy / geo.hour_h * 60.0
    } else {
        0.0
    };
    let latest = (24 * 60 - item.duration.min(24 * 60)) as f32;
    let start = (item.start as f32 + minutes).clamp(0.0, latest);
    let snapped = ((start / MOVE_MINUTES as f32).round() * MOVE_MINUTES as f32)
        .min(latest - latest % MOVE_MINUTES as f32)
        .max(0.0);
    (column, snapped as u32)
}

/// Hour height so that `first..last` fills `area_h` (never below 48 px).
pub(crate) fn hour_height(first: u32, last: u32, area_h: f32) -> f32 {
    let hours = last.saturating_sub(first).clamp(1, 24) as f32;
    (area_h / hours).max(CAL_HOUR_MIN).floor()
}

fn week(out: &mut Display, v: &CalendarView, x: f32, y: f32, w: f32, h: f32, ctx: &Ctx) {
    let m = ctx.measure;
    let n = v.columns.len().max(1);
    let col_w = ((w - CAL_GUTTER) / n as f32).max(20.0);
    let left = x + CAL_GUTTER;
    // Day headers (a click asks for an all-day event on that day).
    for (i, c) in v.columns.iter().enumerate() {
        let r = R::new(left + i as f32 * col_w, y, col_w, CAL_HEAD);
        out.fill(R::new(r.x, y, 1.0, CAL_HEAD), 0.0, Ink::Separator);
        out.text(
            r,
            c.label.clone(),
            Font::new(13, if c.today { 700 } else { 500 }),
            if c.today {
                Ink::Accent
            } else if c.weekend {
                Ink::Secondary
            } else {
                Ink::Text
            },
            Align::Center,
        );
        out.hit(
            r,
            Hit::CalSlot {
                id: v.id.clone(),
                date: c.date.clone(),
            },
            true,
            Some(0.0),
        );
    }
    let mut top = y + CAL_HEAD;
    out.fill(R::new(x, top - 1.0, w, 1.0), 0.0, Ink::Separator);
    // All-day banners.
    let rows = v.all_day.iter().map(|i| i.lane + 1).max().unwrap_or(0);
    if rows > 0 {
        let ah = rows as f32 * CAL_ALLDAY_ROW + 6.0;
        for (i, c) in v.columns.iter().enumerate() {
            out.hit(
                R::new(left + i as f32 * col_w, top, col_w, ah),
                Hit::CalSlot {
                    id: v.id.clone(),
                    date: c.date.clone(),
                },
                true,
                None,
            );
        }
        for item in &v.all_day {
            let span = item.span.max(1) as f32;
            let r = R::new(
                left + item.column as f32 * col_w + 3.0,
                top + 3.0 + item.lane as f32 * CAL_ALLDAY_ROW,
                span * col_w - 6.0,
                CAL_ALLDAY_ROW - 3.0,
            );
            out.fill(r, 6.0, Ink::Tint(item.color));
            if item.selected {
                out.draws.push(Draw::Outline {
                    r,
                    radius: 6.0,
                    width: 2.0,
                    ink: Ink::Rgb(item.color),
                });
            }
            out.text(
                R::new(r.x + 8.0, r.y, r.w - 12.0, r.h),
                item.title.clone(),
                Font::new(12, 600),
                Ink::Text,
                Align::Left,
            );
            out.hit(
                r,
                Hit::CalItem {
                    id: v.id.clone(),
                    item: item.id.clone(),
                    timed: None,
                },
                true,
                Some(6.0),
            );
        }
        top += ah;
        out.fill(R::new(x, top - 1.0, w, 1.0), 0.0, Ink::Separator);
    }
    // Hours: their own scrolling, starting at the first hour.
    let area = R::new(x, top, w, (y + h - top).max(40.0));
    let hour_h = hour_height(v.first_hour, v.last_hour, area.h);
    let total = 24.0 * hour_h;
    let max = (total - area.h).max(0.0);
    let offset = ctx
        .offsets
        .get(&v.id)
        .map(|o| o.1)
        .unwrap_or(v.first_hour as f32 * hour_h)
        .clamp(0.0, max);
    out.scrollers.push(Scroller {
        id: v.id.clone(),
        r: area,
        offset: (0.0, offset),
        max: (0.0, max),
    });
    let geo = CalGeo {
        left,
        top: area.y - offset,
        col_w,
        hour_h,
        dates: v.columns.iter().map(|c| c.date.clone()).collect(),
        area: R::new(left, area.y, col_w * n as f32, area.h),
    };
    out.hit(
        geo.area,
        Hit::CalGrid {
            id: v.id.clone(),
            geo: geo.clone(),
        },
        true,
        None,
    );
    out.draws.push(Draw::Clip(Some(area)));
    for (i, c) in v.columns.iter().enumerate() {
        let cx = left + i as f32 * col_w;
        if c.today {
            out.fill(R::new(cx, area.y, col_w, area.h), 0.0, Ink::TodayTint);
        }
        out.fill(R::new(cx, area.y, 1.0, area.h), 0.0, Ink::Separator);
    }
    let first = (offset / hour_h).floor() as u32;
    let last = (((offset + area.h) / hour_h).ceil() as u32).min(24);
    for hour in first..=last {
        let hy = geo.top + hour as f32 * hour_h;
        if hour > 0 && hour < 24 {
            out.fill(R::new(left, hy, col_w * n as f32, 1.0), 0.0, Ink::RowLine);
        }
        if let Some(label) = v
            .hour_labels
            .get(hour as usize)
            .filter(|_| hour > 0 && hour < 24)
        {
            out.text(
                R::new(x, hy - 8.0, CAL_GUTTER - 8.0, 16.0),
                label.clone(),
                Font::new(11, 400),
                Ink::Secondary,
                Align::Right,
            );
        }
    }
    for item in &v.timed {
        let lanes = item.lanes.max(1) as f32;
        let lane_w = (col_w - 8.0) / lanes;
        let duration = item.end_minute.saturating_sub(item.start_minute).max(15);
        let timed = TimedItem {
            geo: geo.clone(),
            column: item.column as usize,
            start: item.start_minute,
            duration,
        };
        let (column, start) = match ctx.drag {
            Some(d) if d.block == v.id && d.item == item.id => cal_move(&timed, d.dx, d.dy),
            _ => (item.column as usize, item.start_minute),
        };
        let r = R::new(
            left + column as f32 * col_w + 3.0 + item.lane as f32 * lane_w,
            cal_y(&geo, start) + 1.0,
            (lane_w - 2.0).max(8.0),
            (duration as f32 / 60.0 * hour_h - 3.0).max(16.0),
        );
        out.fill(r, 6.0, Ink::Tint(item.color));
        out.fill(R::new(r.x, r.y, 3.0, r.h), 1.5, Ink::Rgb(item.color));
        if item.selected {
            out.draws.push(Draw::Outline {
                r: r.inset(0.5),
                radius: 6.0,
                width: 2.0,
                ink: Ink::Rgb(item.color),
            });
        }
        out.draws.push(Draw::Clip(Some(r)));
        out.text(
            R::new(r.x + 9.0, r.y + 4.0, r.w - 13.0, 16.0),
            item.title.clone(),
            Font::new(12, 600),
            Ink::Text,
            Align::Left,
        );
        if r.h >= 36.0 {
            out.text(
                R::new(r.x + 9.0, r.y + 20.0, r.w - 13.0, 16.0),
                item.subtitle.clone(),
                Font::new(12, 400),
                Ink::Secondary,
                Align::Left,
            );
        }
        out.draws.push(Draw::Clip(Some(area)));
        out.hit(
            r,
            Hit::CalItem {
                id: v.id.clone(),
                item: item.id.clone(),
                timed: Some(timed),
            },
            true,
            Some(6.0),
        );
    }
    if let Some((column, minute)) = v.now {
        let ny = cal_y(&geo, minute);
        let cx = left + column as f32 * col_w;
        out.fill(R::new(cx, ny - 1.0, col_w, 2.0), 0.0, Ink::Accent);
        out.fill(R::new(cx - 4.0, ny - 4.0, 8.0, 8.0), 4.0, Ink::Accent);
    }
    out.draws.push(Draw::Clip(None));
    let _ = m;
}

fn month(out: &mut Display, v: &CalendarView, x: f32, y: f32, w: f32, h: f32, m: &dyn Measure) {
    let head = 28.0;
    let col_w = w / 7.0;
    for (i, name) in v.weekdays.iter().take(7).enumerate() {
        out.text(
            R::new(x + i as f32 * col_w, y, col_w, head),
            name.clone(),
            Font::new(12, 500),
            Ink::Secondary,
            Align::Center,
        );
    }
    out.fill(R::new(x, y + head - 1.0, w, 1.0), 0.0, Ink::Separator);
    let rows = v.cells.len().div_ceil(7).max(1);
    let cell_h = ((h - head) / rows as f32).floor();
    let chip_h = 20.0;
    for (index, cell) in v.cells.iter().enumerate() {
        let (row, col) = (index / 7, index % 7);
        let r = R::new(
            x + col as f32 * col_w,
            y + head + row as f32 * cell_h,
            col_w,
            cell_h,
        );
        if cell.selected {
            out.fill(r, 0.0, Ink::TodayTint);
        }
        out.fill(R::new(r.x, r.y, 1.0, r.h), 0.0, Ink::RowLine);
        out.fill(R::new(r.x, r.bottom() - 1.0, r.w, 1.0), 0.0, Ink::RowLine);
        out.hit(
            r,
            Hit::CalSlot {
                id: v.id.clone(),
                date: cell.date.clone(),
            },
            true,
            None,
        );
        let label = R::new(r.x + 6.0, r.y + 4.0, 24.0, 22.0);
        if cell.today {
            out.fill(R::new(label.x, label.y, 24.0, 22.0), 11.0, Ink::Accent);
        }
        let ink = if cell.today {
            Ink::White
        } else if cell.in_month {
            Ink::Text
        } else {
            Ink::Disabled
        };
        out.text(
            label,
            cell.label.clone(),
            Font::new(12, if cell.today { 700 } else { 500 }),
            ink,
            Align::Center,
        );
        // Chips that fit; the rest become "+N".
        let room = (((r.h - 30.0 - chip_h) / (chip_h + 2.0)).floor().max(0.0)) as usize + 1;
        let chips: Vec<&CalItem> = v
            .chips
            .iter()
            .filter(|c| c.column as usize == index)
            .collect();
        let shown = if chips.len() as f32 * (chip_h + 2.0) <= r.h - 30.0 {
            chips.len()
        } else {
            room.saturating_sub(1).min(chips.len())
        };
        for (k, chip) in chips.iter().take(shown).enumerate() {
            let cr = R::new(
                r.x + 3.0,
                r.y + 28.0 + k as f32 * (chip_h + 2.0),
                r.w - 6.0,
                chip_h,
            );
            out.fill(cr, 4.0, Ink::Tint(chip.color));
            out.fill(R::new(cr.x, cr.y, 3.0, cr.h), 1.5, Ink::Rgb(chip.color));
            if chip.selected {
                out.draws.push(Draw::Outline {
                    r: cr,
                    radius: 4.0,
                    width: 1.5,
                    ink: Ink::Rgb(chip.color),
                });
            }
            out.text(
                R::new(cr.x + 7.0, cr.y, cr.w - 9.0, cr.h),
                chip.title.clone(),
                Font::new(11, 500),
                Ink::Text,
                Align::Left,
            );
            out.hit(
                cr,
                Hit::CalItem {
                    id: v.id.clone(),
                    item: chip.id.clone(),
                    timed: None,
                },
                true,
                Some(4.0),
            );
        }
        let more = cell.more as usize + chips.len() - shown;
        if more > 0 {
            let text = format!("+{more}");
            let my = r.y + 28.0 + shown as f32 * (chip_h + 2.0);
            if my + 16.0 <= r.bottom() {
                out.text(
                    R::new(r.x + 8.0, my, r.w - 10.0, 16.0),
                    text,
                    Font::new(11, 600),
                    Ink::Secondary,
                    Align::Left,
                );
            }
        }
    }
    let _ = m;
}

fn mini_month(out: &mut Display, mm: &MiniMonth, x: f32, y: f32, w: f32) -> f32 {
    let head = 28.0;
    let nav = 26.0;
    out.text(
        R::new(x, y, w - 2.0 * nav - 4.0, head),
        mm.title.clone(),
        Font::new(13, 600),
        Ink::Text,
        Align::Left,
    );
    for (i, b) in [&mm.prev, &mm.next].into_iter().enumerate() {
        if b.id.is_empty() {
            continue;
        }
        let r = R::new(x + w - (2 - i) as f32 * nav, y + 1.0, nav, nav);
        let icon = if b.icon.is_empty() {
            if i == 0 {
                "prev"
            } else {
                "next"
            }
        } else {
            &b.icon
        };
        out.icon(
            r.inset(5.0),
            icon,
            if b.enabled { Ink::Text } else { Ink::Disabled },
        );
        out.hits.push(HitArea {
            r,
            hit: Hit::Button(b.id.clone()),
            enabled: b.enabled,
            hover: Some(6.0),
            tip: b.label.clone(),
        });
    }
    let cw = w / 7.0;
    let ch = 26.0;
    let mut cy = y + head;
    if !mm.weekdays.is_empty() {
        for (i, d) in mm.weekdays.iter().take(7).enumerate() {
            out.text(
                R::new(x + i as f32 * cw, cy, cw, 20.0),
                d.clone(),
                Font::new(11, 500),
                Ink::Secondary,
                Align::Center,
            );
        }
        cy += 22.0;
    }
    for (index, cell) in mm.cells.iter().enumerate() {
        let r = R::new(
            x + (index % 7) as f32 * cw,
            cy + (index / 7) as f32 * (ch + 2.0),
            cw,
            ch,
        );
        let dot = R::new(r.x + (cw - ch) / 2.0, r.y, ch, ch);
        let ink = if cell.selected {
            out.fill(dot, ch / 2.0, Ink::Accent);
            Ink::White
        } else if cell.today {
            out.draws.push(Draw::Outline {
                r: dot.inset(0.5),
                radius: ch / 2.0,
                width: 1.5,
                ink: Ink::Accent,
            });
            Ink::Accent
        } else if cell.in_month {
            Ink::Text
        } else {
            Ink::Disabled
        };
        out.text(
            r,
            cell.label.clone(),
            Font::new(
                12,
                if cell.today || cell.selected {
                    600
                } else {
                    400
                },
            ),
            ink,
            Align::Center,
        );
        out.hit(
            dot,
            Hit::Button(format!("{}:{}", mm.id, cell.date)),
            true,
            Some(ch / 2.0),
        );
    }
    let rows = mm.cells.len().div_ceil(7) as f32;
    cy + rows * (ch + 2.0) - y
}

// ---------------------------------------------------------------------------------------------------------------
// Wall
// ---------------------------------------------------------------------------------------------------------------

/// Wall zoom used for drawing (0 or less means 1).
pub(crate) fn wall_zoom(z: f32) -> f32 {
    if z > 0.05 {
        z.clamp(0.25, 4.0)
    } else {
        1.0
    }
}

/// Where a card dragged by (`dx`, `dy`) screen pixels lands, in wall points (never left of or above the origin).
pub(crate) fn wall_drop(x: f32, y: f32, dx: f32, dy: f32, zoom: f32) -> (f32, f32) {
    let z = wall_zoom(zoom);
    (
        ((x + dx / z).max(0.0)).round(),
        ((y + dy / z).max(0.0)).round(),
    )
}

/// The wall's scrollable size in screen pixels: everything plus a margin.
pub(crate) fn wall_extent(v: &WallView) -> (f32, f32) {
    let z = wall_zoom(v.zoom);
    let mut w: f32 = 0.0;
    let mut h: f32 = 0.0;
    for c in &v.cards {
        w = w.max(c.x + c.w);
        h = h.max(c.y + c.h);
    }
    for g in &v.groups {
        w = w.max(g.x + g.w);
        h = h.max(g.y + g.h);
    }
    ((w + 200.0) * z, (h + 200.0) * z)
}

/// A dashed connection from the right side of `a` to the left side of `b` (or the other way round), as a flattened
/// cubic curve.
pub(crate) fn connection(a: R, b: R) -> Vec<(f32, f32)> {
    let (p0, p3) = if a.x + a.w / 2.0 <= b.x + b.w / 2.0 {
        ((a.right(), a.y + a.h / 2.0), (b.x, b.y + b.h / 2.0))
    } else {
        ((a.x, a.y + a.h / 2.0), (b.right(), b.y + b.h / 2.0))
    };
    let pull = ((p3.0 - p0.0).abs() / 2.0).max(30.0) * if p3.0 >= p0.0 { 1.0 } else { -1.0 };
    let (p1, p2) = ((p0.0 + pull, p0.1), (p3.0 - pull, p3.1));
    (0..=16)
        .map(|i| {
            let t = i as f32 / 16.0;
            let u = 1.0 - t;
            (
                u * u * u * p0.0
                    + 3.0 * u * u * t * p1.0
                    + 3.0 * u * t * t * p2.0
                    + t * t * t * p3.0,
                u * u * u * p0.1
                    + 3.0 * u * u * t * p1.1
                    + 3.0 * u * t * t * p2.1
                    + t * t * t * p3.1,
            )
        })
        .collect()
}

fn wall_view(out: &mut Display, v: &WallView, x: f32, y: f32, w: f32, h: f32, ctx: &Ctx) {
    let z = wall_zoom(v.zoom);
    let area = R::new(x, y, w, h);
    let (ew, eh) = wall_extent(v);
    let max = ((ew - w).max(0.0), (eh - h).max(0.0));
    let (ox, oy) = ctx.offsets.get(&v.id).copied().unwrap_or((0.0, 0.0));
    let (ox, oy) = (ox.clamp(0.0, max.0), oy.clamp(0.0, max.1));
    out.scrollers.push(Scroller {
        id: v.id.clone(),
        r: area,
        offset: (ox, oy),
        max,
    });
    out.fill(area, 0.0, Ink::Sidebar);
    out.draws.push(Draw::Clip(Some(area)));
    // The dotted board.
    let step = (22.0 * z).max(8.0);
    let mut dy = y - oy % step + step / 2.0;
    while dy < y + h {
        let mut dx = x - ox % step + step / 2.0;
        while dx < x + w {
            out.fill(R::new(dx.round(), dy.round(), 1.0, 1.0), 0.0, Ink::Divider);
            dx += step;
        }
        dy += step;
    }
    let to_screen = |wx: f32, wy: f32, ww: f32, wh: f32| {
        R::new(x + wx * z - ox, y + wy * z - oy, ww * z, wh * z)
    };
    for g in &v.groups {
        let r = to_screen(g.x, g.y, g.w, g.h);
        out.fill(r, 16.0 * z, Ink::Tint(g.color));
        out.draws.push(Draw::Outline {
            r: r.inset(0.75),
            radius: 16.0 * z,
            width: 1.5,
            ink: Ink::Rgb(g.color),
        });
        out.text(
            R::new(r.x + 16.0 * z, r.y + 8.0 * z, r.w - 32.0 * z, 20.0),
            g.title.clone(),
            Font::new(13, 600),
            Ink::Text,
            Align::Left,
        );
    }
    let card_rect = |c: &WallCard| {
        let mut r = to_screen(c.x, c.y, c.w, c.h);
        if let Some(d) = ctx.drag.filter(|d| d.block == v.id && d.item == c.id) {
            r = r.offset(d.dx, d.dy);
        }
        r
    };
    for (from, to) in &v.connections {
        let (Some(a), Some(b)) = (
            v.cards.iter().find(|c| &c.id == from),
            v.cards.iter().find(|c| &c.id == to),
        ) else {
            continue;
        };
        out.draws.push(Draw::Path {
            points: connection(card_rect(a), card_rect(b)),
            width: 2.0,
            ink: Ink::Accent,
            dashed: true,
        });
    }
    let smaller = if z < 0.9 { 2 } else { 0 };
    for c in &v.cards {
        let r = card_rect(c);
        if !r.intersects(&area) {
            continue;
        }
        out.fill(r.offset(0.0, 1.0), 12.0 * z, Ink::Separator);
        out.fill(r, 12.0 * z, Ink::Card(c.color));
        if c.selected {
            out.draws.push(Draw::Outline {
                r: r.inset(1.0),
                radius: 12.0 * z,
                width: 2.0,
                ink: Ink::Accent,
            });
        }
        out.hit(
            r,
            Hit::WallCard {
                id: v.id.clone(),
                card: c.id.clone(),
                x: c.x,
                y: c.y,
                zoom: z,
            },
            true,
            None,
        );
        out.draws.push(Draw::Clip(Some(
            R::new(r.x, r.y, r.w, r.h).intersect(&area),
        )));
        let pad = 14.0 * z;
        let mut cy = r.y + pad;
        if !c.title.is_empty() {
            let font = Font::new(((15.0 * z).round() as u8).clamp(9, 30), 600);
            out.text(
                R::new(r.x + pad, cy, r.w - 2.0 * pad, font.line_height()),
                c.title.clone(),
                font,
                Ink::Text,
                Align::Left,
            );
            cy += font.line_height() + 4.0;
        }
        rich(
            out,
            &c.id,
            &c.body,
            r.x + pad,
            cy,
            (r.w - 2.0 * pad).max(20.0),
            smaller,
            ctx.measure,
        );
        out.draws.push(Draw::Clip(Some(area)));
    }
    out.draws.push(Draw::Clip(None));
}

impl R {
    pub(crate) fn intersect(&self, o: &R) -> R {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        R::new(
            x,
            y,
            (self.right().min(o.right()) - x).max(0.0),
            (self.bottom().min(o.bottom()) - y).max(0.0),
        )
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Top bar, strip, status, dialog
// ---------------------------------------------------------------------------------------------------------------

/// The 48 px top bar: app icon, title and subtitle, navigation buttons; at the right the segmented switch, the
/// search capsule, the busy note and the actions. Laid out at (0, 0) with width `w`.
pub(crate) fn top_bar(top: &TopBar, busy: Option<&str>, w: f32, m: &dyn Measure) -> Display {
    let mut out = Display {
        height: TOP_H,
        ..Default::default()
    };
    out.fill(R::new(0.0, 0.0, w, TOP_H), 0.0, Ink::Chrome);
    out.draws.push(Draw::AppIcon {
        r: R::new(12.0, 11.0, 26.0, 26.0),
    });
    // Right side first, from the right edge.
    let mut right = w - 12.0;
    right = right_buttons(&mut out, &top.actions, right, 8.0, 32.0, m) - 8.0;
    if top.actions.is_empty() {
        right += 8.0;
    }
    if let Some(note) = busy.filter(|b| !b.is_empty()) {
        let font = Font::new(12, 400);
        let bw = m.width(note, font).min(220.0) + 22.0;
        let r = R::new(right - bw, 0.0, bw, TOP_H);
        out.fill(R::new(r.x, TOP_H / 2.0 - 3.0, 6.0, 6.0), 3.0, Ink::Accent);
        out.text(
            R::new(r.x + 12.0, 0.0, bw - 12.0, TOP_H),
            note.to_string(),
            font,
            Ink::Secondary,
            Align::Left,
        );
        right = r.x - 10.0;
    }
    let title_font = Font::new(15, 600);
    let title_w = m
        .width(&top.title, title_font)
        .max(m.width(&top.subtitle, Font::new(11, 400)))
        .ceil();
    let nav_w: f32 = top
        .nav
        .iter()
        .map(|b| {
            button_size(
                b,
                m,
                if b.style == ButtonStyle::Icon {
                    32.0
                } else {
                    28.0
                },
            )
            .w + 6.0
        })
        .sum();
    let left_min = 48.0 + title_w.min(260.0) + 12.0 + nav_w;
    if let Some(search) = &top.search {
        let sw = (right - left_min - 8.0 - if top.segmented.is_some() { 200.0 } else { 0.0 })
            .clamp(140.0, 280.0);
        let r = R::new(right - sw, 8.0, sw, 32.0);
        out.fill(r, 16.0, Ink::Field);
        out.icon(
            R::new(r.x + 12.0, r.y + 8.0, 16.0, 16.0),
            "search",
            Ink::Secondary,
        );
        out.controls.push(ControlSlot {
            id: search.id.clone(),
            kind: ControlKind::Edit {
                multiline: false,
                secret: false,
                placeholder: search.placeholder.clone(),
                mono: false,
                submit: true,
            },
            value: search.value.clone(),
            r: R::new(r.x + 36.0, r.y + 7.0, sw - 48.0, 18.0),
            ink: Ink::Field,
        });
        right = r.x - 10.0;
    }
    if let Some(seg) = &top.segmented {
        let font = Font::new(12, 500);
        let widths: Vec<f32> = seg
            .items
            .iter()
            .map(|i| (m.width(i, font) + 20.0).ceil())
            .collect();
        let total: f32 = widths.iter().sum::<f32>() + 4.0;
        let track = R::new(right - total, 10.0, total, 28.0);
        out.fill(track, 8.0, Ink::Field);
        let mut sx = track.x + 2.0;
        for (index, (item, iw)) in seg.items.iter().zip(&widths).enumerate() {
            let r = R::new(sx, track.y + 2.0, *iw, 24.0);
            let on = index == seg.selected;
            if on {
                out.fill(r, 6.0, Ink::Soft);
            }
            out.text(
                r,
                item.clone(),
                font,
                if on { Ink::OnSoft } else { Ink::Text },
                Align::Center,
            );
            out.hit(
                r,
                Hit::Tab {
                    id: seg.id.clone(),
                    index,
                },
                true,
                if on { None } else { Some(6.0) },
            );
            sx += iw;
        }
        right = track.x - 10.0;
    }
    // Title block and navigation on the left, in what is left.
    let mut x = 48.0;
    let avail = (right - x - nav_w).max(60.0);
    let tw = title_w.min(avail).clamp(60.0, 300.0);
    if top.subtitle.is_empty() {
        out.text(
            R::new(x, 0.0, tw, TOP_H),
            top.title.clone(),
            title_font,
            Ink::Text,
            Align::Left,
        );
    } else {
        out.text(
            R::new(x, 6.0, tw, 20.0),
            top.title.clone(),
            Font::new(14, 600),
            Ink::Text,
            Align::Left,
        );
        out.text(
            R::new(x, 26.0, tw, 16.0),
            top.subtitle.clone(),
            Font::new(11, 400),
            Ink::Secondary,
            Align::Left,
        );
    }
    x += tw + 12.0;
    for b in &top.nav {
        let h = if b.style == ButtonStyle::Icon {
            32.0
        } else {
            28.0
        };
        let s = button_size(b, m, h);
        if x + s.w > right {
            break;
        }
        draw_button(&mut out, b, R::new(x, (TOP_H - h) / 2.0, s.w, h), false);
        x += s.w + 6.0;
    }
    out
}

/// The tool strip: groups of 30×28 tool buttons (radius 6) in group capsules (radius 8), 8 px apart.
pub(crate) fn strip(groups: &[Vec<Button>], w: f32, m: &dyn Measure) -> Display {
    let mut out = Display {
        height: STRIP_H,
        ..Default::default()
    };
    out.fill(R::new(0.0, 0.0, w, STRIP_H), 0.0, Ink::Strip);
    let mut x = 12.0;
    for group in groups.iter().filter(|g| !g.is_empty()) {
        let widths: Vec<f32> = group
            .iter()
            .map(|b| {
                if b.style == ButtonStyle::Icon || b.label.is_empty() {
                    30.0
                } else {
                    button_size(b, m, 28.0).w
                }
            })
            .collect();
        let gw = widths.iter().sum::<f32>() + 2.0 * (group.len() as f32 - 1.0) + 8.0;
        if x + gw > w - 12.0 {
            break;
        }
        let g = R::new(x, 4.0, gw, 32.0);
        out.fill(g, 8.0, Ink::Group);
        out.draws.push(Draw::Outline {
            r: g.inset(0.5),
            radius: 7.5,
            width: 1.0,
            ink: Ink::GroupLine,
        });
        let mut bx = x + 4.0;
        for (b, bw) in group.iter().zip(widths) {
            let r = R::new(bx, 6.0, bw, 28.0);
            if b.style == ButtonStyle::Icon || b.label.is_empty() {
                if b.on {
                    out.fill(r, 6.0, Ink::Soft);
                }
                let ink = if !b.enabled {
                    Ink::Disabled
                } else if b.on {
                    Ink::Accent
                } else {
                    Ink::Text
                };
                out.icon(
                    R::new(r.x + 6.5, r.y + 5.5, 17.0, 17.0),
                    if b.icon.is_empty() { "more" } else { &b.icon },
                    ink,
                );
                out.hits.push(HitArea {
                    r,
                    hit: Hit::Button(b.id.clone()),
                    enabled: b.enabled,
                    hover: Some(6.0),
                    tip: b.label.clone(),
                });
            } else {
                draw_button(&mut out, b, r, false);
            }
            bx += bw + 2.0;
        }
        x += gw + 8.0;
    }
    out
}

/// A dialog: title row with a close button, the blocks, the buttons right-aligned at the bottom.
pub(crate) struct DialogLayout {
    pub width: f32,
    pub title: Display,
    pub body: Display,
    pub buttons: Display,
    pub title_h: f32,
    pub buttons_h: f32,
}

pub(crate) fn dialog(
    d: &Dialog,
    viewport: f32,
    offsets: &HashMap<String, (f32, f32)>,
    m: &dyn Measure,
) -> DialogLayout {
    let width = if d.width > 0 {
        d.width as f32
    } else {
        DIALOG_W
    };
    let mut title = Display::default();
    let title_h = 56.0;
    let lines = wrap_text(&d.title, Font::new(17, 600), width - 24.0 - 56.0, m);
    title.text(
        R::new(24.0, 0.0, width - 24.0 - 56.0, title_h),
        lines.first().cloned().unwrap_or_default(),
        Font::new(17, 600),
        Ink::Text,
        Align::Left,
    );
    let close = R::new(width - 48.0, 12.0, 32.0, 32.0);
    title.icon(close.inset(8.0), "close", Ink::Secondary);
    title.hits.push(HitArea {
        r: close,
        hit: Hit::Button(format!("{}:cancel", d.id)),
        enabled: true,
        hover: Some(6.0),
        tip: String::new(),
    });
    title.height = title_h;
    let ctx = Ctx {
        measure: m,
        place: Place::Dialog,
        width,
        viewport,
        offsets,
        drag: None,
    };
    let mut body = blocks(&d.blocks, &ctx);
    body.shift(0.0, 0.0);
    let mut buttons = Display::default();
    let buttons_h = if d.buttons.is_empty() { 20.0 } else { 68.0 };
    if !d.buttons.is_empty() {
        right_buttons(&mut buttons, &d.buttons, width - 24.0, 18.0, 32.0, m);
    }
    buttons.height = buttons_h;
    DialogLayout {
        width,
        title,
        body,
        buttons,
        title_h,
        buttons_h,
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Events from hits
// ---------------------------------------------------------------------------------------------------------------

/// The event of a click (or double click) at content point (`x`, `y`) on `hit`.
pub(crate) fn click_event(hit: &Hit, x: f32, y: f32, double: bool) -> Option<Event> {
    Some(match hit {
        Hit::Button(id) => Event::Click(id.clone()),
        Hit::Tab { id, index } => Event::Segment {
            id: id.clone(),
            index: *index,
        },
        Hit::Row { list, id } if double => Event::Activate {
            list: list.clone(),
            id: id.clone(),
        },
        Hit::Row { list, id } => Event::Select {
            list: list.clone(),
            id: id.clone(),
        },
        Hit::Toggle { id, value } => Event::Toggle {
            id: id.clone(),
            value: *value,
        },
        Hit::Task { id, index, checked } => Event::Task {
            id: id.clone(),
            index: *index,
            checked: *checked,
        },
        Hit::Link(link) => Event::Link(link.clone()),
        Hit::CalSlot { id, date } => Event::CalSlot {
            id: id.clone(),
            date: date.clone(),
            minute: None,
        },
        Hit::CalGrid { id, geo } => {
            let (column, minute) = cal_slot(geo, x, y)?;
            Event::CalSlot {
                id: id.clone(),
                date: geo.dates.get(column)?.clone(),
                minute: Some(minute),
            }
        }
        Hit::CalItem { item, .. } => Event::Click(item.clone()),
        Hit::WallCard { id, card, .. } if double => Event::Activate {
            list: id.clone(),
            id: card.clone(),
        },
        Hit::WallCard { card, .. } => Event::Click(card.clone()),
    })
}

/// The event of dragging `hit` by (`dx`, `dy`) logical pixels; `None` when nothing moved.
pub(crate) fn drag_event(hit: &Hit, dx: f32, dy: f32) -> Option<Event> {
    match hit {
        Hit::CalItem {
            id,
            item,
            timed: Some(t),
        } => {
            let (column, minute) = cal_move(t, dx, dy);
            if column == t.column && minute == t.start {
                return None;
            }
            Some(Event::CalMove {
                id: id.clone(),
                item: item.clone(),
                date: t.geo.dates.get(column)?.clone(),
                minute,
            })
        }
        Hit::WallCard {
            id,
            card,
            x,
            y,
            zoom,
        } => {
            let (nx, ny) = wall_drop(*x, *y, dx, dy, *zoom);
            if (nx - x).abs() < 0.5 && (ny - y).abs() < 0.5 {
                return None;
            }
            Some(Event::CardMove {
                id: id.clone(),
                card: card.clone(),
                x: nx,
                y: ny,
            })
        }
        _ => None,
    }
}

/// The topmost enabled area under a point.
pub(crate) fn hit_at(hits: &[HitArea], x: f32, y: f32) -> Option<usize> {
    hits.iter().rposition(|h| h.r.contains(x, y))
}

/// The row Up/Down moves to in a list (`None` at either end).
pub(crate) fn list_step(count: usize, selected: Option<usize>, down: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match (selected, down) {
        (None, true) => Some(0),
        (None, false) => Some(count - 1),
        (Some(i), true) => (i + 1 < count).then_some(i + 1),
        (Some(i), false) => i.checked_sub(1),
    }
}

/// The scroll offset that brings `r` (content coordinates) into a viewport of `height` scrolled by `scroll`.
pub(crate) fn reveal(scroll: f32, height: f32, r: R) -> f32 {
    if r.y < scroll {
        r.y
    } else if r.bottom() > scroll + height {
        r.bottom() - height
    } else {
        scroll
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Shortcuts and menus
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shortcut {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// Windows virtual-key code.
    pub key: u16,
}

/// Parses a portable shortcut ("Ctrl+N", "Ctrl+Shift+R", "Delete", "F5", "Ctrl+,") into a virtual key.
pub(crate) fn parse_shortcut(text: &str) -> Option<Shortcut> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let mut s = Shortcut {
        ctrl: false,
        shift: false,
        alt: false,
        key: 0,
    };
    // "Ctrl++" names the plus key: split on '+' but keep a trailing "+".
    let mut parts: Vec<&str> = text.split('+').collect();
    if text.ends_with("++") || text == "+" {
        parts.retain(|p| !p.is_empty());
        parts.push("+");
    }
    let (key, modifiers) = parts.split_last()?;
    for m in modifiers {
        match m.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "cmd" | "command" | "primary" => s.ctrl = true,
            "shift" => s.shift = true,
            "alt" | "option" => s.alt = true,
            _ => return None,
        }
    }
    let key = key.trim();
    let upper = key.to_ascii_uppercase();
    s.key = match upper.as_str() {
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric() => u16::from(k.as_bytes()[0]),
        k if k.starts_with('F')
            && k.len() <= 3
            && k[1..].parse::<u16>().is_ok_and(|n| (1..=24).contains(&n)) =>
        {
            0x6f + k[1..].parse::<u16>().ok()?
        }
        "DELETE" | "DEL" => 0x2e,
        "BACKSPACE" => 0x08,
        "ENTER" | "RETURN" => 0x0d,
        "ESCAPE" | "ESC" => 0x1b,
        "SPACE" => 0x20,
        "TAB" => 0x09,
        "UP" => 0x26,
        "DOWN" => 0x28,
        "LEFT" => 0x25,
        "RIGHT" => 0x27,
        "HOME" => 0x24,
        "END" => 0x23,
        "PAGEUP" | "PGUP" => 0x21,
        "PAGEDOWN" | "PGDN" => 0x22,
        "INSERT" | "INS" => 0x2d,
        "," => 0xbc,
        "." => 0xbe,
        "/" => 0xbf,
        "-" => 0xbd,
        "=" | "+" => 0xbb,
        ";" => 0xba,
        "'" => 0xde,
        "[" => 0xdb,
        "]" => 0xdd,
        "\\" => 0xdc,
        "`" => 0xc0,
        _ => return None,
    };
    Some(s)
}

/// The menu command a key press runs. Keys a text field needs (plain keys, Delete, arrows, the editing
/// Ctrl+A/C/V/X/Y/Z) stay with the field when one has the focus.
pub(crate) fn match_shortcut(
    table: &[(Shortcut, String)],
    pressed: Shortcut,
    in_text: bool,
) -> Option<&str> {
    if in_text {
        let editing = pressed.ctrl
            && !pressed.alt
            && b"ACVXYZ".contains(&(pressed.key as u8))
            && pressed.key < 0x80;
        let plain = !pressed.ctrl && !pressed.alt && !(0x70..=0x87).contains(&pressed.key);
        if editing || plain {
            return None;
        }
    }
    table
        .iter()
        .find(|(s, _)| *s == pressed)
        .map(|(_, id)| id.as_str())
}

/// Whether two menu bars differ only in enabled/checked states (no rebuild needed then).
pub(crate) fn same_menu_structure(a: &[Menu], b: &[Menu]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.title == y.title
                && x.items.len() == y.items.len()
                && x.items.iter().zip(&y.items).all(|(i, j)| {
                    i.id == j.id
                        && i.label == j.label
                        && i.shortcut == j.shortcut
                        && i.separator == j.separator
                })
        })
}

// ---------------------------------------------------------------------------------------------------------------
// Small host rules
// ---------------------------------------------------------------------------------------------------------------

/// Links the host hands to the system: web, mail and phone links only (never a program or a local file).
pub(crate) fn openable_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    ["https://", "http://", "mailto:", "tel:", "callto:", "sip:"]
        .iter()
        .any(|p| lower.starts_with(p))
        && !lower.contains(['\n', '\r', '"'])
}

/// Files the host opens with their default app: anything but programs and scripts (attachments come from mail).
pub(crate) fn openable_path(path: &std::path::Path) -> bool {
    const RISKY: [&str; 24] = [
        "exe",
        "com",
        "bat",
        "cmd",
        "scr",
        "pif",
        "msi",
        "msp",
        "cpl",
        "ps1",
        "psm1",
        "vbs",
        "vbe",
        "js",
        "jse",
        "wsf",
        "wsh",
        "hta",
        "lnk",
        "reg",
        "jar",
        "appref-ms",
        "url",
        "inf",
    ];
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    !RISKY.contains(&ext.as_str())
}

/// "YYYY-MM-DD" with a real day of the month.
pub(crate) fn valid_date(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let num = |s: &str| {
        s.parse::<u32>()
            .ok()
            .filter(|_| s.bytes().all(|c| c.is_ascii_digit()))
    };
    let (Some(y), Some(m), Some(d)) = (num(&text[0..4]), num(&text[5..7]), num(&text[8..10]))
    else {
        return false;
    };
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    y >= 1 && (1..=days).contains(&d)
}

/// "HH:MM" on a 24-hour clock (a single-digit hour is accepted and padded by `normal_time`).
pub(crate) fn normal_time(text: &str) -> Option<String> {
    let (h, m) = text.trim().split_once(':')?;
    if h.is_empty()
        || h.len() > 2
        || m.len() != 2
        || !h.bytes().chain(m.bytes()).all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
    (h < 24 && m < 60).then(|| format!("{h:02}:{m:02}"))
}

/// View ▸ Appearance as stored in `Preferences/appearance.json`: `None` follows the system.
pub(crate) fn parse_appearance(json: &str) -> Option<bool> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    match value.get("appearance")?.as_str()? {
        "dark" => Some(true),
        "light" => Some(false),
        _ => None,
    }
}

pub(crate) fn appearance_json(preference: Option<bool>) -> String {
    let name = match preference {
        Some(true) => "dark",
        Some(false) => "light",
        None => "system",
    };
    format!("{{\"version\":1,\"appearance\":\"{name}\"}}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character is 7 px (bold 8), whatever the font size: enough to check wrapping and placement.
    struct Fixed;
    impl Measure for Fixed {
        fn width(&self, text: &str, font: Font) -> f32 {
            text.chars().count() as f32 * if font.weight >= 600 { 8.0 } else { 7.0 }
        }
    }

    fn screen(side: bool, list: bool, detail: bool) -> Screen {
        let col = |on: bool| {
            if on {
                Column::new(0, vec![Block::text("x")])
            } else {
                Column::default()
            }
        };
        Screen {
            sidebar: col(side),
            list: col(list),
            detail: col(detail),
            ..Default::default()
        }
    }

    #[test]
    fn three_columns_take_their_widths_and_the_detail_takes_the_rest() {
        let f = frame(1440.0, 900.0, 40.0, &screen(true, true, true));
        assert_eq!(f.top, R::new(0.0, 40.0, 1440.0, TOP_H));
        let side = f.sidebar.unwrap();
        let list = f.list.unwrap();
        assert_eq!(
            (side.x, side.w, side.y),
            (0.0, SIDEBAR_W, 40.0 + TOP_H + 1.0)
        );
        assert_eq!((list.x, list.w), (SIDEBAR_W + 1.0, LIST_W));
        assert_eq!(f.detail.x, SIDEBAR_W + LIST_W + 2.0);
        assert_eq!(f.detail.right(), 1440.0);
        assert_eq!(
            side.bottom(),
            900.0,
            "no status line when the status is empty"
        );
        // Separators: under the top bar and between the columns.
        assert_eq!(f.lines.len(), 3);
    }

    #[test]
    fn narrow_windows_shrink_the_list_then_the_sidebar() {
        let f = frame(900.0, 600.0, 0.0, &screen(true, true, true));
        assert_eq!(
            (f.sidebar.unwrap().w, f.list.unwrap().w, f.detail.w),
            (SIDEBAR_W, 338.0, DETAIL_MIN)
        );
        let f = frame(800.0, 600.0, 0.0, &screen(true, true, true));
        assert_eq!(
            (f.sidebar.unwrap().w, f.list.unwrap().w, f.detail.w),
            (238.0, 240.0, DETAIL_MIN)
        );
        let f = frame(700.0, 600.0, 0.0, &screen(true, true, true));
        assert_eq!(f.sidebar.unwrap().w, 180.0);
        assert_eq!(f.list.unwrap().w, 240.0);
    }

    #[test]
    fn strip_and_status_take_their_rows_and_a_lone_list_fills_the_window() {
        let mut s = screen(true, true, false);
        s.strip = vec![vec![Button::icon("a", "A", "plus")]];
        s.status = "12 messages".into();
        let f = frame(1000.0, 700.0, 40.0, &s);
        assert_eq!(
            f.strip,
            Some(R::new(0.0, 40.0 + TOP_H + 1.0, 1000.0, STRIP_H))
        );
        assert_eq!(
            f.status,
            Some(R::new(0.0, 700.0 - STATUS_H, 1000.0, STATUS_H))
        );
        assert_eq!(f.list.unwrap().right(), 1000.0);
        assert_eq!(f.detail.w, 0.0);
        let side = f.sidebar.unwrap();
        assert_eq!(side.y, 40.0 + TOP_H + 1.0 + STRIP_H + 1.0);
        assert_eq!(side.bottom(), 700.0 - STATUS_H - 1.0);
    }

    #[test]
    fn app_widths_are_kept() {
        let mut s = screen(true, false, true);
        s.sidebar.width = 300;
        let f = frame(1200.0, 800.0, 0.0, &s);
        assert_eq!(f.sidebar.unwrap().w, 300.0);
        assert!(f.list.is_none());
        assert_eq!(f.detail.x, 301.0);
    }

    #[test]
    fn wrapping_breaks_between_words_and_cuts_long_words() {
        let lines = wrap_text("hello wide world", Font::body(), 80.0, &Fixed);
        assert_eq!(lines, vec!["hello wide", "world"]);
        let lines = wrap_text("abcdefghijklmnop", Font::body(), 35.0, &Fixed);
        assert_eq!(lines, vec!["abcde", "fghij", "klmno", "p"]);
        let lines = wrap_text("one\ntwo", Font::body(), 500.0, &Fixed);
        assert_eq!(lines, vec!["one", "two"]);
    }

    #[test]
    fn chat_bubbles_wrap_to_their_maximum_width() {
        let (w, h, lines) = bubble_size("short", 300.0, &Fixed);
        assert_eq!(lines.len(), 1);
        assert_eq!(w, 5.0 * 7.0 + 2.0 * BUBBLE_PAD_X);
        assert_eq!(h, Font::body().line_height());
        // 60 characters at 7 px do not fit in 300 - 26 px: three lines, none wider than the room.
        let text = "aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk llll";
        let (w, h, lines) = bubble_size(text, 160.0, &Fixed);
        assert!(lines.len() >= 3, "{lines:?}");
        assert!(w <= 160.0);
        assert!(lines.iter().all(|l| l.width <= 160.0 - 2.0 * BUBBLE_PAD_X));
        assert_eq!(h, lines.len() as f32 * Font::body().line_height());
    }

    #[test]
    fn mine_are_right_aligned_and_others_left() {
        let offsets = HashMap::new();
        let ctx = Ctx {
            measure: &Fixed,
            place: Place::Detail,
            width: 600.0,
            viewport: 600.0,
            offsets: &offsets,
            drag: None,
        };
        let bubbles = vec![
            Bubble {
                id: "1".into(),
                text: "hi".into(),
                time: "09:12".into(),
                ..Default::default()
            },
            Bubble {
                id: "2".into(),
                mine: true,
                text: "hello".into(),
                time: "09:30".into(),
                status: "Read".into(),
                ..Default::default()
            },
        ];
        let d = blocks(
            &[Block::Chat {
                id: "c".into(),
                bubbles,
            }],
            &ctx,
        );
        assert!(d.chat);
        let fills: Vec<R> = d
            .draws
            .iter()
            .filter_map(|d| match d {
                Draw::Fill { r, radius, .. } if *radius == 16.0 => Some(*r),
                _ => None,
            })
            .collect();
        assert_eq!(fills.len(), 2);
        assert_eq!(fills[0].x, padding(Place::Detail));
        assert_eq!(fills[1].right(), 600.0 - padding(Place::Detail));
    }

    fn geo() -> CalGeo {
        CalGeo {
            left: 56.0,
            top: -400.0,
            col_w: 100.0,
            hour_h: 50.0,
            dates: (14..21).map(|d| format!("2026-12-{d}")).collect(),
            area: R::new(56.0, 50.0, 700.0, 500.0),
        }
    }

    #[test]
    fn calendar_points_map_to_half_hour_slots() {
        let g = geo();
        // y = top + 9.5 h → 09:30; 09:44 still the 09:30 slot.
        assert_eq!(cal_slot(&g, 60.0, -400.0 + 9.5 * 50.0), Some((0, 570)));
        assert_eq!(cal_slot(&g, 160.0, -400.0 + 9.74 * 50.0), Some((1, 570)));
        assert_eq!(cal_slot(&g, 160.0, -400.0 + 10.0 * 50.0), Some((1, 600)));
        assert_eq!(
            cal_slot(&g, 20.0, 200.0),
            None,
            "the hour gutter is not a slot"
        );
        assert_eq!(cal_slot(&g, 60.0, 600.0), None, "below the visible area");
        assert_eq!(cal_y(&g, 600), 100.0);
        let ev = click_event(
            &Hit::CalGrid {
                id: "cal".into(),
                geo: g.clone(),
            },
            260.0,
            cal_y(&g, 13 * 60 + 10),
            false,
        );
        assert_eq!(
            ev,
            Some(Event::CalSlot {
                id: "cal".into(),
                date: "2026-12-16".into(),
                minute: Some(13 * 60)
            })
        );
    }

    #[test]
    fn dragged_events_snap_to_quarter_hours_and_stay_in_the_week() {
        let item = TimedItem {
            geo: geo(),
            column: 1,
            start: 9 * 60,
            duration: 60,
        };
        // Down 37 px = 44.4 min → 45; right 1.4 columns → +1.
        assert_eq!(cal_move(&item, 140.0, 37.0), (2, 9 * 60 + 45));
        assert_eq!(cal_move(&item, -500.0, 0.0), (0, 540));
        assert_eq!(cal_move(&item, 0.0, 10_000.0), (1, 23 * 60));
        assert_eq!(cal_move(&item, 0.0, -10_000.0), (1, 0));
        let hit = Hit::CalItem {
            id: "cal".into(),
            item: "e1".into(),
            timed: Some(item),
        };
        assert_eq!(
            drag_event(&hit, 2.0, 3.0),
            None,
            "a tiny drag moves nothing"
        );
        assert_eq!(
            drag_event(&hit, 0.0, 50.0),
            Some(Event::CalMove {
                id: "cal".into(),
                item: "e1".into(),
                date: "2026-12-15".into(),
                minute: 600
            })
        );
    }

    #[test]
    fn hour_height_fits_the_working_day_but_not_below_the_minimum() {
        assert_eq!(hour_height(8, 20, 624.0), 52.0);
        assert_eq!(hour_height(0, 24, 300.0), CAL_HOUR_MIN);
        assert_eq!(hour_height(9, 9, 100.0), 100.0);
    }

    #[test]
    fn week_view_opens_at_the_first_hour_and_scrolls_on_its_own() {
        let offsets = HashMap::new();
        let ctx = Ctx {
            measure: &Fixed,
            place: Place::Detail,
            width: 756.0,
            viewport: 700.0,
            offsets: &offsets,
            drag: None,
        };
        let view = CalendarView {
            id: "cal".into(),
            columns: (14..21)
                .map(|d| CalColumn {
                    date: format!("2026-12-{d}"),
                    label: format!("D {d}"),
                    ..Default::default()
                })
                .collect(),
            timed: vec![CalItem {
                id: "e".into(),
                title: "Standup".into(),
                column: 0,
                span: 1,
                start_minute: 540,
                end_minute: 600,
                lanes: 1,
                color: [200, 0, 0],
                ..Default::default()
            }],
            first_hour: 8,
            last_hour: 20,
            hour_labels: (0..24).map(|h| format!("{h:02}:00")).collect(),
            ..Default::default()
        };
        let d = blocks(&[Block::Calendar(view)], &ctx);
        let s = &d.scrollers[0];
        let hour_h = hour_height(8, 20, 700.0 - CAL_HEAD);
        assert_eq!(s.offset.1, 8.0 * hour_h);
        let item = d
            .hits
            .iter()
            .find(|h| matches!(&h.hit, Hit::CalItem { item, .. } if item == "e"))
            .unwrap();
        assert_eq!(
            item.r.y,
            CAL_HEAD + hour_h + 1.0,
            "09:00 is one hour under the top of the area"
        );
        assert_eq!(d.height, 700.0);
        // A click on the empty slot at 08:30 in the second column.
        let grid = d
            .hits
            .iter()
            .find(|h| matches!(h.hit, Hit::CalGrid { .. }))
            .unwrap();
        let ev = click_event(
            &grid.hit,
            CAL_GUTTER + 100.0 + 5.0,
            CAL_HEAD + hour_h * 0.5 + 2.0,
            false,
        );
        assert_eq!(
            ev,
            Some(Event::CalSlot {
                id: "cal".into(),
                date: "2026-12-15".into(),
                minute: Some(510)
            })
        );
    }

    #[test]
    fn month_cells_send_slots_and_extra_events_become_more() {
        let offsets = HashMap::new();
        let ctx = Ctx {
            measure: &Fixed,
            place: Place::Detail,
            width: 700.0,
            viewport: 450.0,
            offsets: &offsets,
            drag: None,
        };
        let cells: Vec<MonthCell> = (0..42)
            .map(|i| MonthCell {
                date: format!("d{i}"),
                label: format!("{}", i + 1),
                in_month: true,
                ..Default::default()
            })
            .collect();
        let chips: Vec<CalItem> = (0..6)
            .map(|i| CalItem {
                id: format!("c{i}"),
                title: "x".into(),
                column: 3,
                ..Default::default()
            })
            .collect();
        let view = CalendarView {
            id: "m".into(),
            mode: CalMode::Month,
            weekdays: vec!["M".into(); 7],
            cells,
            chips,
            ..Default::default()
        };
        let d = blocks(&[Block::Calendar(view)], &ctx);
        let shown = d
            .hits
            .iter()
            .filter(|h| matches!(&h.hit, Hit::CalItem { .. }))
            .count();
        assert!(shown < 6, "a 70 px cell cannot hold six chips");
        let more = format!("+{}", 6 - shown);
        assert!(d
            .draws
            .iter()
            .any(|dr| matches!(dr, Draw::Text { text, .. } if *text == more)));
        let cell = d
            .hits
            .iter()
            .find(|h| matches!(&h.hit, Hit::CalSlot { date, .. } if date == "d8"))
            .unwrap();
        assert_eq!(
            click_event(&cell.hit, 0.0, 0.0, false),
            Some(Event::CalSlot {
                id: "m".into(),
                date: "d8".into(),
                minute: None
            })
        );
    }

    #[test]
    fn wall_drags_divide_by_the_zoom_and_stay_on_the_board() {
        assert_eq!(wall_drop(100.0, 50.0, 40.0, -20.0, 2.0), (120.0, 40.0));
        assert_eq!(wall_drop(10.0, 10.0, -100.0, -100.0, 1.0), (0.0, 0.0));
        assert_eq!(
            wall_drop(10.0, 10.0, 15.0, 0.0, 0.0),
            (25.0, 10.0),
            "zoom 0 means 1"
        );
        let hit = Hit::WallCard {
            id: "w".into(),
            card: "a".into(),
            x: 60.0,
            y: 80.0,
            zoom: 1.0,
        };
        assert_eq!(drag_event(&hit, 0.2, 0.2), None);
        assert_eq!(
            drag_event(&hit, 30.0, 10.0),
            Some(Event::CardMove {
                id: "w".into(),
                card: "a".into(),
                x: 90.0,
                y: 90.0
            })
        );
        assert_eq!(
            click_event(&hit, 0.0, 0.0, true),
            Some(Event::Activate {
                list: "w".into(),
                id: "a".into()
            })
        );
        assert_eq!(
            click_event(&hit, 0.0, 0.0, false),
            Some(Event::Click("a".into()))
        );
    }

    #[test]
    fn wall_cards_follow_scroll_zoom_and_a_drag_preview() {
        let mut offsets = HashMap::new();
        offsets.insert("w".to_string(), (10.0, 20.0));
        let wall = WallView {
            id: "w".into(),
            cards: vec![
                WallCard {
                    id: "a".into(),
                    x: 60.0,
                    y: 80.0,
                    w: 280.0,
                    h: 120.0,
                    title: "Plan".into(),
                    ..Default::default()
                },
                WallCard {
                    id: "b".into(),
                    x: 400.0,
                    y: 80.0,
                    w: 200.0,
                    h: 100.0,
                    ..Default::default()
                },
            ],
            connections: vec![("a".into(), "b".into())],
            zoom: 1.0,
            ..Default::default()
        };
        let drag = DragPreview {
            block: "w".into(),
            item: "a".into(),
            dx: 5.0,
            dy: 7.0,
        };
        let ctx = Ctx {
            measure: &Fixed,
            place: Place::Detail,
            width: 500.0,
            viewport: 300.0,
            offsets: &offsets,
            drag: Some(&drag),
        };
        let d = blocks(&[Block::Wall(wall)], &ctx);
        let a = d
            .hits
            .iter()
            .find(|h| matches!(&h.hit, Hit::WallCard { card, .. } if card == "a"))
            .unwrap();
        assert_eq!(
            a.r,
            R::new(60.0 - 10.0 + 5.0, 80.0 - 20.0 + 7.0, 280.0, 120.0)
        );
        assert!(d
            .draws
            .iter()
            .any(|dr| matches!(dr, Draw::Path { dashed: true, .. })));
        assert_eq!(d.scrollers[0].offset, (10.0, 20.0));
    }

    #[test]
    fn connections_run_from_the_nearer_sides() {
        let a = R::new(0.0, 0.0, 100.0, 50.0);
        let b = R::new(300.0, 100.0, 100.0, 50.0);
        let p = connection(a, b);
        assert_eq!(p.first(), Some(&(100.0, 25.0)));
        assert_eq!(p.last(), Some(&(300.0, 125.0)));
        let p = connection(b, a);
        assert_eq!(p.first(), Some(&(300.0, 125.0)));
        assert_eq!(p.last(), Some(&(100.0, 25.0)));
    }

    #[test]
    fn list_rows_select_activate_toggle_and_step() {
        let offsets = HashMap::new();
        let ctx = Ctx {
            measure: &Fixed,
            place: Place::Sidebar,
            width: 240.0,
            viewport: 600.0,
            offsets: &offsets,
            drag: None,
        };
        let rows = vec![
            Row {
                id: "work".into(),
                title: "Work".into(),
                swatch: Some([1, 2, 3]),
                checked: Some(true),
                ..Default::default()
            },
            Row {
                id: "home".into(),
                title: "Home".into(),
                selected: true,
                ..Default::default()
            },
            Row {
                id: "inbox".into(),
                title: "Inbox".into(),
                subtitle: "2 unread".into(),
                ..Default::default()
            },
        ];
        let d = blocks(
            &[Block::List {
                id: "cals".into(),
                rows,
                empty: String::new(),
            }],
            &ctx,
        );
        let info = &d.lists[0];
        assert_eq!(info.selected, Some(1));
        assert_eq!(info.rows.len(), 3);
        assert_eq!(info.rows[0].1.h, 34.0);
        assert_eq!(info.rows[2].1.h, 54.0);
        let (_, row) = &info.rows[2];
        let at = hit_at(&d.hits, row.x + 100.0, row.y + 10.0).unwrap();
        assert_eq!(
            click_event(&d.hits[at].hit, 0.0, 0.0, false),
            Some(Event::Select {
                list: "cals".into(),
                id: "inbox".into()
            })
        );
        assert_eq!(
            click_event(&d.hits[at].hit, 0.0, 0.0, true),
            Some(Event::Activate {
                list: "cals".into(),
                id: "inbox".into()
            })
        );
        // The checkbox of the first row lies over the row and toggles it.
        let (_, first) = &info.rows[0];
        let at = hit_at(&d.hits, first.x + 18.0, first.y + first.h / 2.0).unwrap();
        assert_eq!(
            click_event(&d.hits[at].hit, 0.0, 0.0, false),
            Some(Event::Toggle {
                id: "work".into(),
                value: false
            })
        );
        assert_eq!(list_step(3, Some(1), true), Some(2));
        assert_eq!(list_step(3, Some(2), true), None);
        assert_eq!(list_step(3, Some(0), false), None);
        assert_eq!(list_step(3, None, true), Some(0));
        assert_eq!(list_step(0, None, true), None);
        assert_eq!(reveal(0.0, 100.0, R::new(0.0, 150.0, 10.0, 40.0)), 90.0);
        assert_eq!(reveal(200.0, 100.0, R::new(0.0, 150.0, 10.0, 40.0)), 150.0);
        assert_eq!(reveal(120.0, 100.0, R::new(0.0, 150.0, 10.0, 40.0)), 120.0);
    }

    #[test]
    fn forms_ask_for_one_native_control_per_field() {
        let offsets = HashMap::new();
        let ctx = Ctx {
            measure: &Fixed,
            place: Place::Dialog,
            width: 480.0,
            viewport: 600.0,
            offsets: &offsets,
            drag: None,
        };
        let fields = vec![
            Field::text("name", "Name", "Anna"),
            Field::secret("pw", "App password", ""),
            Field::multiline("notes", "Notes", ""),
            Field::choice("kind", "Kind", vec!["IMAP".into(), "POP".into()], 1),
            Field::toggle("ssl", "Use SSL", true),
            Field::date("day", "Day", "2026-12-20"),
            Field::time("at", "At", "09:30"),
            Field::note("hint", "Read only"),
        ];
        let d = blocks(
            &[Block::Form {
                id: "f".into(),
                fields,
            }],
            &ctx,
        );
        let ids: Vec<&str> = d.controls.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["name", "pw", "notes", "kind", "ssl", "day", "at"]);
        assert!(matches!(
            d.controls[1].kind,
            ControlKind::Edit { secret: true, .. }
        ));
        assert!(matches!(
            d.controls[2].kind,
            ControlKind::Edit {
                multiline: true,
                ..
            }
        ));
        assert!(matches!(
            d.controls[3].kind,
            ControlKind::Combo { selected: 1, .. }
        ));
        assert!(matches!(
            d.controls[4].kind,
            ControlKind::Check { value: true }
        ));
        // Controls never overlap and go down the dialog.
        for pair in d.controls.windows(2) {
            assert!(
                pair[1].r.y >= pair[0].r.bottom(),
                "{} overlaps {}",
                pair[1].id,
                pair[0].id
            );
        }
        // The toggle's drawn label toggles it too.
        let label = d
            .hits
            .iter()
            .find(|h| matches!(&h.hit, Hit::Toggle { id, .. } if id == "ssl"))
            .unwrap();
        assert_eq!(
            click_event(&label.hit, 0.0, 0.0, false),
            Some(Event::Toggle {
                id: "ssl".into(),
                value: false
            })
        );
        assert!(d
            .draws
            .iter()
            .any(|dr| matches!(dr, Draw::Text { text, .. } if text == "Read only")));
    }

    #[test]
    fn rich_text_sends_tasks_and_links() {
        let offsets = HashMap::new();
        let ctx = Ctx {
            measure: &Fixed,
            place: Place::Detail,
            width: 500.0,
            viewport: 600.0,
            offsets: &offsets,
            drag: None,
        };
        let paragraphs = vec![
            Paragraph {
                kind: ParagraphKind::Heading(1),
                spans: vec![Span::plain("Plan")],
                ..Default::default()
            },
            Paragraph {
                kind: ParagraphKind::Task {
                    index: 3,
                    checked: false,
                },
                spans: vec![Span::plain("Call Anna")],
                ..Default::default()
            },
            Paragraph {
                spans: vec![
                    Span::plain("See "),
                    Span {
                        text: "docs".into(),
                        link: Some("https://off42.cc".into()),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        ];
        let d = blocks(
            &[Block::Rich {
                id: "note".into(),
                paragraphs,
            }],
            &ctx,
        );
        let task = d
            .hits
            .iter()
            .find(|h| matches!(h.hit, Hit::Task { .. }))
            .unwrap();
        assert_eq!(
            click_event(&task.hit, 0.0, 0.0, false),
            Some(Event::Task {
                id: "note".into(),
                index: 3,
                checked: true
            })
        );
        let link = d
            .hits
            .iter()
            .find(|h| matches!(h.hit, Hit::Link(_)))
            .unwrap();
        assert_eq!(
            click_event(&link.hit, 0.0, 0.0, false),
            Some(Event::Link("https://off42.cc".into()))
        );
        assert!(
            link.r.x > padding(Place::Detail) + 20.0,
            "the link follows the plain text"
        );
    }

    #[test]
    fn top_bar_places_search_segments_and_actions_without_overlap() {
        let top = TopBar {
            title: "14–20 December 2026".into(),
            nav: vec![
                Button::icon("prev", "Previous", "back"),
                Button::new("today", "Today"),
            ],
            search: Some(TextInput::new("search", "", "Search")),
            segmented: Some(Segmented {
                id: "mode".into(),
                items: vec!["Day".into(), "Week".into(), "Month".into()],
                selected: 1,
            }),
            actions: vec![Button::icon("settings", "Settings", "settings")],
            ..Default::default()
        };
        let d = top_bar(&top, Some("Syncing…"), 1400.0, &Fixed);
        let search = d.controls.iter().find(|c| c.id == "search").unwrap();
        let tabs: Vec<&HitArea> = d
            .hits
            .iter()
            .filter(|h| matches!(h.hit, Hit::Tab { .. }))
            .collect();
        assert_eq!(tabs.len(), 3);
        assert!(tabs.iter().all(|t| t.r.right() <= search.r.x));
        let settings = d
            .hits
            .iter()
            .find(|h| h.hit == Hit::Button("settings".into()))
            .unwrap();
        assert!(settings.r.x > search.r.right());
        assert_eq!(settings.tip, "Settings");
        let today = d
            .hits
            .iter()
            .find(|h| h.hit == Hit::Button("today".into()))
            .unwrap();
        assert!(today.r.right() < tabs[0].r.x);
        assert_eq!(
            click_event(&tabs[2].hit, 0.0, 0.0, false),
            Some(Event::Segment {
                id: "mode".into(),
                index: 2
            })
        );
    }

    #[test]
    fn dialogs_have_a_close_box_that_cancels() {
        let d = Dialog {
            id: "acct".into(),
            title: "Add account".into(),
            blocks: vec![Block::text("x")],
            buttons: vec![Button::primary("acct:ok", "Add", "")],
            width: 0,
        };
        let layout = dialog(&d, 600.0, &HashMap::new(), &Fixed);
        assert_eq!(layout.width, DIALOG_W);
        assert!(layout
            .title
            .hits
            .iter()
            .any(|h| h.hit == Hit::Button("acct:cancel".into())));
        let ok = &layout.buttons.hits[0];
        assert_eq!(ok.r.right(), DIALOG_W - 24.0);
    }

    #[test]
    fn shortcuts_parse_into_virtual_keys() {
        assert_eq!(
            parse_shortcut("Ctrl+N"),
            Some(Shortcut {
                ctrl: true,
                shift: false,
                alt: false,
                key: 0x4e
            })
        );
        assert_eq!(
            parse_shortcut("Ctrl+Shift+R"),
            Some(Shortcut {
                ctrl: true,
                shift: true,
                alt: false,
                key: 0x52
            })
        );
        assert_eq!(
            parse_shortcut("Delete"),
            Some(Shortcut {
                ctrl: false,
                shift: false,
                alt: false,
                key: 0x2e
            })
        );
        assert_eq!(
            parse_shortcut("F5"),
            Some(Shortcut {
                ctrl: false,
                shift: false,
                alt: false,
                key: 0x74
            })
        );
        assert_eq!(parse_shortcut("F12").unwrap().key, 0x7b);
        assert_eq!(
            parse_shortcut("Alt+1").unwrap(),
            Shortcut {
                ctrl: false,
                shift: false,
                alt: true,
                key: 0x31
            }
        );
        assert_eq!(parse_shortcut("Ctrl+,").unwrap().key, 0xbc);
        assert_eq!(
            parse_shortcut("Ctrl++").unwrap(),
            Shortcut {
                ctrl: true,
                shift: false,
                alt: false,
                key: 0xbb
            }
        );
        assert_eq!(parse_shortcut("ctrl+enter").unwrap().key, 0x0d);
        assert_eq!(parse_shortcut(""), None);
        assert_eq!(parse_shortcut("Hyper+K"), None);
        assert_eq!(parse_shortcut("Ctrl+F99"), None);
    }

    #[test]
    fn text_fields_keep_their_editing_keys() {
        let table = vec![
            (parse_shortcut("Delete").unwrap(), "delete".to_string()),
            (parse_shortcut("Ctrl+A").unwrap(), "select-all".to_string()),
            (parse_shortcut("Ctrl+N").unwrap(), "new".to_string()),
            (parse_shortcut("F5").unwrap(), "sync".to_string()),
        ];
        let key = |s: &str| parse_shortcut(s).unwrap();
        assert_eq!(match_shortcut(&table, key("Delete"), false), Some("delete"));
        assert_eq!(match_shortcut(&table, key("Delete"), true), None);
        assert_eq!(match_shortcut(&table, key("Ctrl+A"), true), None);
        assert_eq!(
            match_shortcut(&table, key("Ctrl+A"), false),
            Some("select-all")
        );
        assert_eq!(match_shortcut(&table, key("Ctrl+N"), true), Some("new"));
        assert_eq!(match_shortcut(&table, key("F5"), true), Some("sync"));
        assert_eq!(match_shortcut(&table, key("Ctrl+Q"), false), None);
    }

    #[test]
    fn menu_state_changes_do_not_rebuild_the_bar() {
        let a = vec![Menu {
            title: "File".into(),
            items: vec![
                MenuItem::new("new", "New").shortcut("Ctrl+N"),
                MenuItem::new("del", "Delete"),
            ],
        }];
        let mut b = a.clone();
        b[0].items[1].enabled = false;
        b[0].items[0].checked = true;
        assert!(same_menu_structure(&a, &b));
        b[0].items[1].label = "Remove".into();
        assert!(!same_menu_structure(&a, &b));
        assert!(!same_menu_structure(&a, &[]));
    }

    #[test]
    fn only_web_mail_and_phone_links_and_documents_are_opened() {
        assert!(openable_url("https://login.dannie.cc/realms/projects"));
        assert!(openable_url("mailto:anna@example.org"));
        assert!(!openable_url("file:///C:/Windows/system32/calc.exe"));
        assert!(!openable_url("C:\\Windows\\notepad.exe"));
        assert!(!openable_url("javascript:alert(1)"));
        assert!(openable_path(std::path::Path::new("Contract.docx")));
        assert!(openable_path(std::path::Path::new("photo.JPG")));
        assert!(!openable_path(std::path::Path::new("invoice.pdf.exe")));
        assert!(!openable_path(std::path::Path::new("run.CMD")));
    }

    #[test]
    fn date_and_time_fields_validate() {
        assert!(valid_date("2026-12-20"));
        assert!(valid_date("2028-02-29"));
        assert!(!valid_date("2026-02-29"));
        assert!(!valid_date("2026-13-01"));
        assert!(!valid_date("2026-1-01"));
        assert!(!valid_date("20261220xx"));
        assert_eq!(normal_time("9:05"), Some("09:05".into()));
        assert_eq!(normal_time("23:59"), Some("23:59".into()));
        assert_eq!(normal_time("24:00"), None);
        assert_eq!(normal_time("12:5"), None);
        assert_eq!(normal_time("ab:cd"), None);
    }

    #[test]
    fn appearance_round_trips() {
        for p in [None, Some(true), Some(false)] {
            assert_eq!(parse_appearance(&appearance_json(p)), p);
        }
        assert_eq!(parse_appearance("not json"), None);
    }

    #[test]
    fn footer_shift_moves_every_part() {
        let mut d = Display::default();
        d.fill(R::new(0.0, 0.0, 10.0, 10.0), 0.0, Ink::Text);
        d.hit(
            R::new(1.0, 1.0, 2.0, 2.0),
            Hit::Button("b".into()),
            true,
            None,
        );
        d.controls.push(ControlSlot {
            id: "i".into(),
            kind: ControlKind::Date,
            value: String::new(),
            r: R::new(0.0, 0.0, 5.0, 5.0),
            ink: Ink::Surface,
        });
        d.shift(0.0, 100.0);
        assert!(matches!(d.draws[0], Draw::Fill { r, .. } if r.y == 100.0));
        assert_eq!(d.hits[0].r.y, 101.0);
        assert_eq!(d.controls[0].r.y, 100.0);
    }

    #[test]
    fn every_block_kind_lays_out_with_a_height() {
        let offsets = HashMap::new();
        let ctx = Ctx {
            measure: &Fixed,
            place: Place::Detail,
            width: 640.0,
            viewport: 800.0,
            offsets: &offsets,
            drag: None,
        };
        let all = vec![
            Block::heading("Title", 1),
            Block::text("Body"),
            Block::label("Calendars"),
            Block::Person {
                avatar: Avatar {
                    initials: "IS".into(),
                    color: [1, 2, 3],
                    online: true,
                },
                title: "Irina".into(),
                subtitle: "online".into(),
                actions: vec![Button::icon("call", "Call", "phone")],
            },
            Block::buttons(vec![
                Button::primary("send", "Send", "send"),
                Button::new("cancel", "Cancel"),
                Button::new("del", "Delete").style(ButtonStyle::Danger),
            ]),
            Block::Chips {
                chips: vec![
                    Button::new("all", "All").on(true),
                    Button::new("unread", "Unread"),
                ],
            },
            Block::Tabs(Segmented {
                id: "t".into(),
                items: vec!["Chats".into(), "Calls".into()],
                selected: 0,
            }),
            Block::Cards {
                cards: vec![Card {
                    id: "att".into(),
                    title: "a.docx".into(),
                    subtitle: "188 KB".into(),
                    actions: vec![Button::new("open", "Open")],
                    ..Default::default()
                }],
            },
            Block::Input {
                input: TextInput::new("msg", "", "Message"),
                buttons: vec![Button::primary("send2", "Send", "")],
            },
            Block::MiniMonth(MiniMonth {
                id: "mini".into(),
                title: "December 2026".into(),
                cells: (0..42)
                    .map(|i| MonthCell {
                        date: format!("{i}"),
                        label: format!("{i}"),
                        ..Default::default()
                    })
                    .collect(),
                prev: Button::icon("p", "Prev", "prev"),
                next: Button::icon("n", "Next", "next"),
                ..Default::default()
            }),
            Block::Empty {
                icon: "envelope".into(),
                title: "No mail".into(),
                text: "Nothing here".into(),
                button: Some(Button::primary("add", "Add account", "plus")),
            },
            Block::Divider,
            Block::Editor {
                input: TextInput::new("body", "", ""),
                rows: 6,
                mono: false,
            },
        ];
        for block in &all {
            let d = blocks(std::slice::from_ref(block), &ctx);
            assert!(d.height > 24.0, "{block:?}");
        }
        let d = blocks(&all, &ctx);
        assert!(d
            .hits
            .iter()
            .any(|h| h.hit == Hit::Button("mini:41".into())));
        assert!(d.hits.iter().any(|h| h.hit == Hit::Button("att".into())));
        assert!(d.hits.iter().any(|h| h.hit == Hit::Button("open".into())));
        let editor = d.controls.iter().find(|c| c.id == "body").unwrap();
        assert!(
            editor.r.bottom() <= d.height,
            "the last editor fills the column"
        );
        assert!(d
            .controls
            .iter()
            .any(|c| c.id == "msg" && matches!(c.kind, ControlKind::Edit { submit: true, .. })));
    }
}
