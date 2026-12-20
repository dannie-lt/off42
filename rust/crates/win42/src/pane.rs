//! The Win32 host of the pane apps (EML42, CAL42, NOT42, COM42): `run(Box<dyn pane42::PaneApp>)`.
//!
//! One top-level window per app (class `OFF42.<APP>.Pane`) with win42's title row (`title_bar`: app icon, the menu
//! bar built from `Screen::menus` plus View ▸ Appearance/Language and Help ▸ About, the window title and the caption
//! buttons). Under it the host paints the screen with the cross-platform kit from the display lists that
//! `pane_layout` computes: the 48 px top bar and the tool strip on the main window, each column in its own child
//! window (a frame that paints the pinned footer, with a scrolling "view" child for the blocks, so native controls
//! scroll and clip with it), and dialogs (the app's and the host's confirmations) in owned popups. Text fields,
//! editors, search, choices and form checkboxes are native `EDIT`/`COMBOBOX`/`BUTTON` controls, created once per id,
//! moved and updated on every render and destroyed when their id disappears; a control's text is only replaced when
//! the model's value differs from what the control last sent, so typing keeps its caret. Shortcuts come from
//! `MenuItem::shortcut`; app work runs through `PaneApp::event`/`poll` and the effects run here (system browser,
//! common item dialogs, clipboard, snackbar, confirmations, taskbar flash, quit).
use crate::chrome::{self as ui, Rgb};
use crate::pane_layout::{
    self as geo, Align, ControlKind, ControlSlot, Ctx, Display, DragPreview, Draw, Font, FrameGeo,
    Hit, Ink, Measure, Place, Shortcut, R,
};
use crate::wide;
use pane42::{
    Accent, Block, Button, ButtonStyle, Column, Dialog, Effect, Event, FileFilter, Menu, PaneApp,
    Screen,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{
        Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
        LibraryLoader::GetModuleHandleW,
    },
    UI::{
        Controls::{
            BST_CHECKED, EM_GETSEL, EM_SETCUEBANNER, EM_SETSEL, TOOLTIPS_CLASSW, TTF_ABSOLUTE,
            TTF_TRACK, TTM_ADDTOOLW, TTM_TRACKACTIVATE, TTM_TRACKPOSITION, TTM_UPDATETIPTEXTW,
            TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
        },
        HiDpi::{
            GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext,
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        },
        Input::KeyboardAndMouse::{
            EnableWindow, GetFocus, GetKeyState, IsWindowEnabled, ReleaseCapture, SetCapture,
            SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL, VK_DELETE,
            VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN,
            VK_RIGHT, VK_SHIFT, VK_TAB, VK_UP,
        },
        Shell::{
            DefSubclassProc, DragAcceptFiles, DragFinish, DragQueryFileW, SetWindowSubclass,
            ShellExecuteW, HDROP,
        },
        WindowsAndMessaging::*,
    },
};

const POLL_TIMER: usize = 1;
const WM_APP_RENDER: u32 = WM_APP + 42;
/// Menu command ids: the app's items from `FIRST_COMMAND`, the host's below.
const FIRST_COMMAND: u16 = 1000;
const APPEARANCE_FIRST: u16 = 900;
const LANGUAGE_FIRST: u16 = 920;
const ABOUT: u16 = 960;
/// Ids of the host's confirmation dialog (never sent to the app).
const CONFIRM: &str = "\u{1}confirm";
const AREA_CLASS: &str = "OFF42PaneArea";
const DIALOG_CLASS: &str = "OFF42PaneDialog";
/// `panes` indices: the main window, the three columns, the app's dialog and the host's confirmation.
const MAIN: usize = 0;
const DIALOG: usize = 4;
const CONFIRM_PANE: usize = 5;

type IconSet = (&'static str, &'static [u8], &'static [u8], &'static [u8]);
static ICONS: [IconSet; 4] = [
    (
        "EML42",
        include_bytes!("../../../resources/app-icons/eml42-16.png"),
        include_bytes!("../../../resources/app-icons/eml42-32.png"),
        include_bytes!("../../../resources/app-icons/eml42-128.png"),
    ),
    (
        "CAL42",
        include_bytes!("../../../resources/app-icons/cal42-16.png"),
        include_bytes!("../../../resources/app-icons/cal42-32.png"),
        include_bytes!("../../../resources/app-icons/cal42-128.png"),
    ),
    (
        "NOT42",
        include_bytes!("../../../resources/app-icons/not42-16.png"),
        include_bytes!("../../../resources/app-icons/not42-32.png"),
        include_bytes!("../../../resources/app-icons/not42-128.png"),
    ),
    (
        "COM42",
        include_bytes!("../../../resources/app-icons/com42-16.png"),
        include_bytes!("../../../resources/app-icons/com42-32.png"),
        include_bytes!("../../../resources/app-icons/com42-128.png"),
    ),
];

fn icon_pngs(app: &str) -> (&'static [u8], &'static [u8], &'static [u8]) {
    let i = ICONS.iter().find(|i| i.0 == app).unwrap_or(&ICONS[0]);
    (i.1, i.2, i.3)
}

fn tr(source: &str) -> String {
    crate::localization::text(source)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    Edit,
    Multi,
    Combo,
    Check,
    Date,
    Time,
}

struct Control {
    id: String,
    hwnd: HWND,
    parent: HWND,
    class: Class,
    secret: bool,
    mono: bool,
    submit: bool,
    /// What the control holds as far as the host knows: the value last set or last sent.
    known: String,
    options: Vec<String>,
    placeholder: String,
    ink: Ink,
}

#[derive(Default)]
struct PaneWin {
    hwnd: HWND,
    /// The scrolling child that paints `body` (null for the main window).
    view: HWND,
    bg: Option<Ink>,
    /// Painted on `hwnd`: the top bar and strip (main), a column's footer, a dialog's title and buttons.
    fixed: Display,
    body: Display,
    body_top: f32,
    body_h: f32,
    w: f32,
    h: f32,
    scroll: f32,
    /// Bring the selected row into view after the next layout (keyboard selection).
    reveal: bool,
    /// What the column shows (first heading, person, chat…): when it changes the column starts at the top.
    key: String,
    dialog_id: String,
    /// The dialog's default (Enter) and cancel ids.
    default_id: Option<String>,
}

struct Press {
    hwnd: HWND,
    hit: Hit,
    index: usize,
    x: f32,
    y: f32,
    dragging: bool,
    /// Dragging the scroll thumb of a view: the scroll when it started.
    thumb: Option<f32>,
}

#[derive(Clone)]
enum After {
    Answer,
    Close,
    Restart(usize),
}

#[derive(Clone)]
struct Confirm {
    request: String,
    title: String,
    text: String,
    ok: String,
    cancel: String,
    danger: bool,
    after: After,
}

struct Ui {
    app: &'static str,
    hwnd: HWND,
    screen: Screen,
    menu: HMENU,
    menus: Vec<Menu>,
    commands: Vec<String>,
    shortcuts: Vec<(Shortcut, String)>,
    frame: FrameGeo,
    panes: Vec<PaneWin>,
    controls: Vec<Control>,
    offsets: HashMap<String, (f32, f32)>,
    hover: Option<(HWND, usize)>,
    press: Option<Press>,
    drag: Option<DragPreview>,
    confirm: Option<Confirm>,
    appearance: Option<bool>,
    icons: HashMap<i32, Vec<u8>>,
    tooltip: HWND,
    tip: Vec<u16>,
    closing: bool,
    last_focus: HWND,
}

thread_local! {
    static APP: RefCell<Option<Box<dyn PaneApp>>> = RefCell::new(None);
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    static QUEUE: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
    static PUMPING: Cell<bool> = const { Cell::new(false) };
    static SETTING: Cell<bool> = const { Cell::new(false) };
    static RENDER_POSTED: Cell<bool> = const { Cell::new(false) };
    static MEASURES: RefCell<HashMap<(String, Font, i32), f32>> = RefCell::new(HashMap::new());
    static FONTS: RefCell<HashMap<(i32, u16, bool, bool), usize>> = RefCell::new(HashMap::new());
}

/// Runs `f` on the host state unless it is already in use (a message sent while the state is borrowed).
fn with_ui<T>(f: impl FnOnce(&mut Ui) -> T) -> Option<T> {
    UI.with(|u| u.try_borrow_mut().ok().and_then(|mut u| u.as_mut().map(f)))
}

fn with_app<T>(f: impl FnOnce(&mut dyn PaneApp) -> T) -> Option<T> {
    APP.with(|a| {
        a.try_borrow_mut()
            .ok()
            .and_then(|mut a| a.as_mut().map(|a| f(a.as_mut())))
    })
}

fn lo(l: isize) -> i32 {
    (l & 0xffff) as i16 as i32
}

fn hi(l: isize) -> i32 {
    ((l >> 16) & 0xffff) as i16 as i32
}

unsafe fn dpi_of(h: HWND) -> i32 {
    let d = if h.is_null() {
        GetDpiForSystem()
    } else {
        GetDpiForWindow(h)
    };
    (d as i32).max(96)
}

unsafe fn window_text(h: HWND) -> String {
    let n = GetWindowTextLengthW(h).max(0) as usize;
    let mut buffer = vec![0u16; n + 1];
    let got = GetWindowTextW(h, buffer.as_mut_ptr(), buffer.len() as i32).max(0) as usize;
    String::from_utf16_lossy(&buffer[..got.min(n)])
}

// ---------------------------------------------------------------------------------------------------------------
// Fonts and measuring
// ---------------------------------------------------------------------------------------------------------------

unsafe fn hfont(f: Font, dpi: i32) -> HFONT {
    let px = ((f32::from(f.size) * dpi as f32 / 96.0).round() as i32).max(6);
    if !f.italic && !f.mono {
        return ui::font(px, i32::from(f.weight));
    }
    let key = (px, f.weight, f.italic, f.mono);
    if let Some(font) = FONTS.with(|c| c.borrow().get(&key).copied()) {
        return font as HFONT;
    }
    let face = wide(if f.mono { "Consolas" } else { "Segoe UI" });
    let font = CreateFontW(
        -px,
        0,
        0,
        0,
        i32::from(f.weight),
        u32::from(f.italic),
        0,
        0,
        DEFAULT_CHARSET as u32,
        0,
        0,
        CLEARTYPE_QUALITY as u32,
        0,
        face.as_ptr(),
    );
    let font = if font.is_null() {
        ui::font(px, i32::from(f.weight))
    } else {
        font
    };
    FONTS.with(|c| c.borrow_mut().insert(key, font as usize));
    font
}

/// GDI text widths in logical pixels, cached per string, font and DPI.
struct Gdi {
    dc: HDC,
    dpi: i32,
}

impl Gdi {
    unsafe fn new(dpi: i32) -> Self {
        Self {
            dc: CreateCompatibleDC(null_mut()),
            dpi,
        }
    }
}

impl Drop for Gdi {
    fn drop(&mut self) {
        if !self.dc.is_null() {
            unsafe { DeleteDC(self.dc) };
        }
    }
}

impl Measure for Gdi {
    fn width(&self, text: &str, font: Font) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let key = (text.to_string(), font, self.dpi);
        if let Some(w) = MEASURES.with(|m| m.borrow().get(&key).copied()) {
            return w;
        }
        let w = unsafe { ui::text_size(self.dc, hfont(font, self.dpi), text).cx } as f32 * 96.0
            / self.dpi as f32;
        MEASURES.with(|m| {
            let mut m = m.borrow_mut();
            if m.len() > 40_000 {
                m.clear();
            }
            m.insert(key, w);
        });
        w
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Painting
// ---------------------------------------------------------------------------------------------------------------

struct Paint {
    p: ui::Palette,
    dark: bool,
    accent: Accent,
    s: f32,
    dpi: i32,
}

impl Paint {
    unsafe fn new(app: &str, dpi: i32) -> Self {
        Self {
            p: ui::palette(),
            dark: crate::theme::is_dark(),
            accent: pane42::accent(app),
            s: dpi as f32 / 96.0,
            dpi,
        }
    }
    fn ink(&self, i: Ink) -> Rgb {
        let p = &self.p;
        let dark = self.dark;
        let surface = ui::content_background(dark);
        let accent = self.accent.accent;
        match i {
            Ink::Text => p.text,
            Ink::Secondary => p.secondary,
            Ink::Disabled => ui::mix(p.secondary, surface, 0.4),
            Ink::Accent => ui::accent_text(accent, dark),
            Ink::Soft => ui::accent_fill(accent, dark),
            Ink::OnSoft => ui::accent_ink(accent, dark),
            Ink::Surface => surface,
            Ink::Sidebar => {
                if dark {
                    [0x23, 0x23, 0x25]
                } else {
                    [0xfa, 0xfa, 0xfa]
                }
            }
            Ink::Chrome => p.background,
            Ink::Field => {
                if dark {
                    p.strip
                } else {
                    [0xee, 0xf1, 0xf5]
                }
            }
            Ink::Separator => p.separator,
            Ink::Divider => p.divider,
            Ink::RowLine => {
                if dark {
                    ui::mix(surface, p.separator, 0.7)
                } else {
                    [0xee, 0xee, 0xf0]
                }
            }
            Ink::Strip => p.strip,
            Ink::Group => ui::tool_group(p).0,
            Ink::GroupLine => ui::tool_group(p).1,
            Ink::Danger => {
                if dark {
                    [0xef, 0x53, 0x50]
                } else {
                    [0xd3, 0x2f, 0x2f]
                }
            }
            Ink::White => [0xff; 3],
            Ink::Bubble => {
                if dark {
                    p.strip
                } else {
                    [0xf2, 0xf2, 0xf4]
                }
            }
            Ink::TodayTint => ui::mix(surface, accent, if dark { 0.10 } else { 0.04 }),
            Ink::Rgb(c) => c,
            Ink::Tint(c) => ui::mix(surface, c, if dark { 0.32 } else { 0.24 }),
            Ink::Card(c) => {
                if dark {
                    ui::mix(surface, c, 0.22)
                } else {
                    c
                }
            }
        }
    }
    fn dev(&self, r: R, dx: f32, dy: f32) -> RECT {
        let s = self.s;
        RECT {
            left: ((r.x + dx) * s).round() as i32,
            top: ((r.y + dy) * s).round() as i32,
            right: ((r.x + r.w + dx) * s).round() as i32,
            bottom: ((r.y + r.h + dy) * s).round() as i32,
        }
    }
}

fn meets(a: &RECT, b: &RECT) -> bool {
    a.left < b.right
        && b.left < a.right
        && a.top < b.bottom
        && b.top < a.bottom
        && a.right > a.left
        && a.bottom > a.top
}

/// Dashes along a polyline (device pixels).
fn dashes(points: &[(f64, f64)], on: f64, off: f64) -> Vec<Vec<(f64, f64)>> {
    let mut out = Vec::new();
    let mut current: Vec<(f64, f64)> = Vec::new();
    let (mut drawing, mut left) = (true, on);
    for pair in points.windows(2) {
        let (mut a, b) = (pair[0], pair[1]);
        let mut length = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        while length > 0.0 {
            let step = left.min(length);
            let t = step / length;
            let p = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            if drawing {
                if current.is_empty() {
                    current.push(a);
                }
                current.push(p);
            }
            left -= step;
            length -= step;
            a = p;
            if left <= 0.0 {
                if drawing && current.len() > 1 {
                    out.push(std::mem::take(&mut current));
                }
                current.clear();
                drawing = !drawing;
                left = if drawing { on } else { off };
            }
        }
    }
    if drawing && current.len() > 1 {
        out.push(current);
    }
    out
}

#[allow(clippy::too_many_arguments)]
unsafe fn paint_display(
    dc: HDC,
    d: &Display,
    dy: f32,
    pc: &Paint,
    base: RECT,
    hover: Option<usize>,
    icons: &mut HashMap<i32, Vec<u8>>,
    app: &str,
) {
    let mut level = SaveDC(dc);
    IntersectClipRect(dc, base.left, base.top, base.right, base.bottom);
    let s = f64::from(pc.s);
    for draw in &d.draws {
        match draw {
            Draw::Fill { r, radius, ink } => {
                let rc = pc.dev(*r, 0.0, dy);
                if !meets(&rc, &base) {
                    continue;
                }
                let colour = pc.ink(*ink);
                if *radius <= 0.0 {
                    ui::fill(dc, &rc, colour);
                } else {
                    let (w, h) = (f64::from(rc.right - rc.left), f64::from(rc.bottom - rc.top));
                    let radius = (f64::from(*radius) * s).min(w / 2.0).min(h / 2.0);
                    ui::paint(dc, rc, colour, 255, |c| {
                        c.round_rect(0.0, 0.0, w, h, radius)
                    });
                }
            }
            Draw::Outline {
                r,
                radius,
                width,
                ink,
            } => {
                let rc = pc.dev(*r, 0.0, dy);
                if !meets(&rc, &base) {
                    continue;
                }
                let (w, h) = (f64::from(rc.right - rc.left), f64::from(rc.bottom - rc.top));
                let lw = (f64::from(*width) * s).max(1.0);
                let radius = (f64::from(*radius) * s).min(w / 2.0).min(h / 2.0);
                ui::paint(dc, rc, pc.ink(*ink), 255, |c| {
                    c.round_outline(lw / 2.0, lw / 2.0, w - lw, h - lw, radius, lw)
                });
            }
            Draw::Text {
                r,
                text,
                font,
                ink,
                align,
            } => {
                let rc = pc.dev(*r, 0.0, dy);
                if !meets(&rc, &base) {
                    continue;
                }
                let flags = DT_SINGLELINE
                    | DT_VCENTER
                    | DT_END_ELLIPSIS
                    | match align {
                        Align::Left => DT_LEFT,
                        Align::Center => DT_CENTER,
                        Align::Right => DT_RIGHT,
                    };
                ui::text(dc, rc, text, pc.ink(*ink), hfont(*font, pc.dpi), flags);
            }
            Draw::Icon { r, name, ink } => {
                let rc = pc.dev(*r, 0.0, dy);
                if !meets(&rc, &base) {
                    continue;
                }
                let size = f64::from(rc.right - rc.left);
                ui::paint(dc, rc, pc.ink(*ink), 255, |c| {
                    c.named_icon(name, 0.0, 0.0, size)
                });
            }
            Draw::AppIcon { r } => {
                let rc = pc.dev(*r, 0.0, dy);
                draw_app_icon(dc, rc, icons, app);
            }
            Draw::Line { a, b, width, ink } => {
                let colour = pc.ink(*ink);
                if (a.0 - b.0).abs() < 0.01 || (a.1 - b.1).abs() < 0.01 {
                    let w = (*width).max(1.0 / pc.s);
                    let r = R::new(
                        a.0.min(b.0),
                        a.1.min(b.1),
                        (a.0 - b.0).abs().max(w),
                        (a.1 - b.1).abs().max(w),
                    );
                    ui::fill(dc, &pc.dev(r, 0.0, dy), colour);
                } else {
                    stroke(dc, &[*a, *b], *width, colour, false, pc, dy, &base);
                }
            }
            Draw::Path {
                points,
                width,
                ink,
                dashed,
            } => stroke(dc, points, *width, pc.ink(*ink), *dashed, pc, dy, &base),
            Draw::Clip(clip) => {
                RestoreDC(dc, level);
                level = SaveDC(dc);
                IntersectClipRect(dc, base.left, base.top, base.right, base.bottom);
                if let Some(r) = clip {
                    let rc = pc.dev(*r, 0.0, dy);
                    IntersectClipRect(dc, rc.left, rc.top, rc.right, rc.bottom);
                }
            }
        }
    }
    RestoreDC(dc, level);
    if let Some(area) = hover.and_then(|i| d.hits.get(i)).filter(|h| h.enabled) {
        if let Some(radius) = area.hover {
            let rc = pc.dev(area.r, 0.0, dy);
            if meets(&rc, &base) {
                let level = SaveDC(dc);
                IntersectClipRect(dc, base.left, base.top, base.right, base.bottom);
                let (w, h) = (f64::from(rc.right - rc.left), f64::from(rc.bottom - rc.top));
                let radius = (f64::from(radius) * s).min(w / 2.0).min(h / 2.0);
                ui::paint(dc, rc, pc.p.text, 18, |c| {
                    c.round_rect(0.0, 0.0, w, h, radius)
                });
                RestoreDC(dc, level);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn stroke(
    dc: HDC,
    points: &[(f32, f32)],
    width: f32,
    colour: Rgb,
    dashed: bool,
    pc: &Paint,
    dy: f32,
    base: &RECT,
) {
    if points.len() < 2 {
        return;
    }
    let s = pc.s;
    let device: Vec<(f64, f64)> = points
        .iter()
        .map(|p| (f64::from(p.0 * s), f64::from((p.1 + dy) * s)))
        .collect();
    let lw = (f64::from(width) * f64::from(s)).max(1.0);
    let (mut l, mut t, mut r, mut b) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for p in &device {
        l = l.min(p.0);
        t = t.min(p.1);
        r = r.max(p.0);
        b = b.max(p.1);
    }
    let area = RECT {
        left: ((l - lw).floor() as i32).max(base.left),
        top: ((t - lw).floor() as i32).max(base.top),
        right: ((r + lw).ceil() as i32).min(base.right),
        bottom: ((b + lw).ceil() as i32).min(base.bottom),
    };
    if area.right <= area.left || area.bottom <= area.top {
        return;
    }
    let (ox, oy) = (f64::from(area.left), f64::from(area.top));
    let local: Vec<(f64, f64)> = device.iter().map(|p| (p.0 - ox, p.1 - oy)).collect();
    let parts = if dashed {
        dashes(&local, 6.0 * f64::from(s), 5.0 * f64::from(s))
    } else {
        vec![local]
    };
    ui::paint(dc, area, colour, 255, |c| {
        for part in &parts {
            c.stroke(part, lw, false);
        }
    });
}

/// The app icon (premultiplied BGRA, resized once per device size) drawn with alpha.
unsafe fn draw_app_icon(dc: HDC, rc: RECT, icons: &mut HashMap<i32, Vec<u8>>, app: &str) {
    let size = (rc.right - rc.left).max(1);
    if let std::collections::hash_map::Entry::Vacant(slot) = icons.entry(size) {
        let (_, _, png) = icon_pngs(app);
        let pixels = image::load_from_memory_with_format(png, image::ImageFormat::Png)
            .map(|i| {
                image::imageops::resize(
                    &i.to_rgba8(),
                    size as u32,
                    size as u32,
                    image::imageops::FilterType::CatmullRom,
                )
            })
            .map(|i| {
                let mut out = Vec::with_capacity((size * size * 4) as usize);
                for p in i.pixels() {
                    let a = u32::from(p[3]);
                    let pre = |c: u8| (u32::from(c) * a / 255) as u8;
                    out.extend_from_slice(&[pre(p[2]), pre(p[1]), pre(p[0]), p[3]]);
                }
                out
            })
            .unwrap_or_default();
        slot.insert(pixels);
    }
    let Some(bits) = icons
        .get(&size)
        .filter(|b| b.len() == (size * size * 4) as usize)
    else {
        return;
    };
    let mut info: BITMAPINFO = zeroed();
    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = size;
    info.bmiHeader.biHeight = -size;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    let memory = CreateCompatibleDC(dc);
    if memory.is_null() {
        return;
    }
    let mut target = null_mut();
    let bitmap = CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut target, null_mut(), 0);
    if !bitmap.is_null() && !target.is_null() {
        std::ptr::copy_nonoverlapping(bits.as_ptr(), target as *mut u8, bits.len());
        let previous = SelectObject(memory, bitmap);
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        AlphaBlend(
            dc, rc.left, rc.top, size, size, memory, 0, 0, size, size, blend,
        );
        SelectObject(memory, previous);
    }
    if !bitmap.is_null() {
        DeleteObject(bitmap);
    }
    DeleteDC(memory);
}

/// Double-buffered painting of the whole client area.
unsafe fn buffered(h: HWND, draw: impl FnOnce(HDC, RECT)) {
    let mut ps: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(h, &mut ps);
    let mut client: RECT = zeroed();
    GetClientRect(h, &mut client);
    let (width, height) = (client.right.max(1), client.bottom.max(1));
    let memory = CreateCompatibleDC(dc);
    let bitmap = CreateCompatibleBitmap(dc, width, height);
    if memory.is_null() || bitmap.is_null() {
        draw(dc, client);
    } else {
        let previous = SelectObject(memory, bitmap);
        draw(memory, client);
        BitBlt(dc, 0, 0, width, height, memory, 0, 0, SRCCOPY);
        SelectObject(memory, previous);
    }
    if !bitmap.is_null() {
        DeleteObject(bitmap);
    }
    if !memory.is_null() {
        DeleteDC(memory);
    }
    EndPaint(h, &ps);
}

/// Which pane a window is, and whether it is the pane's scrolling view.
fn locate(ui: &Ui, h: HWND) -> Option<(usize, bool)> {
    ui.panes.iter().enumerate().find_map(|(i, p)| {
        if h.is_null() {
            None
        } else if p.hwnd == h {
            Some((i, false))
        } else if p.view == h {
            Some((i, true))
        } else {
            None
        }
    })
}

unsafe fn paint(h: HWND) {
    let done = with_ui(|ui| {
        let Some((index, view)) = locate(ui, h) else {
            return false;
        };
        let dpi = dpi_of(ui.hwnd);
        let pc = Paint::new(ui.app, dpi);
        let hover = ui.hover.filter(|(w, _)| *w == h).map(|(_, i)| i);
        let app = ui.app;
        let main = ui.hwnd;
        let frame = ui.frame.clone();
        let status = ui.screen.status.clone();
        let focus = GetFocus();
        let Ui { panes, icons, .. } = ui;
        let pane = &panes[index];
        buffered(h, |dc, client| {
            let bg = pane.bg.unwrap_or(Ink::Surface);
            ui::fill(dc, &client, pc.ink(bg));
            if view {
                paint_display(dc, &pane.body, -pane.scroll, &pc, client, hover, icons, app);
                let max = pane.body.height - pane.body_h;
                if max > 0.5 && pane.body_h > 0.0 {
                    // An overlay scroll thumb (drag it, or use the wheel, PageUp/PageDown, Home/End).
                    let thumb = (pane.body_h * pane.body_h / pane.body.height).max(24.0);
                    let y = pane.scroll / max * (pane.body_h - thumb);
                    let r = pc.dev(R::new(pane.w - 8.0, y + 2.0, 5.0, thumb - 4.0), 0.0, 0.0);
                    let (w, hh) = (f64::from(r.right - r.left), f64::from(r.bottom - r.top));
                    ui::paint(dc, r, pc.ink(Ink::Divider), 255, |c| {
                        c.round_rect(0.0, 0.0, w, hh, w / 2.0)
                    });
                }
                if focus == h {
                    // Keyboard focus: a ring around the selected row of the column's list.
                    if let Some((_, r)) = pane
                        .body
                        .lists
                        .iter()
                        .find_map(|l| l.selected.map(|s| l.rows[s].clone()))
                    {
                        let rc = pc.dev(r.inset(1.0), 0.0, -pane.scroll);
                        let (w, hh) =
                            (f64::from(rc.right - rc.left), f64::from(rc.bottom - rc.top));
                        let one = f64::from(pc.s);
                        ui::paint(dc, rc, pc.ink(Ink::Accent), 255, |c| {
                            c.round_outline(
                                one,
                                one,
                                w - 2.0 * one,
                                hh - 2.0 * one,
                                8.0 * one,
                                1.5 * one,
                            )
                        });
                    }
                }
            } else {
                if index == MAIN {
                    // The title row: app icon, menus, title and caption buttons (`title_bar`).
                    let t = crate::title_bar::height(main);
                    if t > 0 {
                        ui::fill(
                            dc,
                            &RECT {
                                bottom: t,
                                ..client
                            },
                            pc.p.background,
                        );
                        let s = pc.s;
                        let icon = RECT {
                            left: (10.0 * s) as i32,
                            top: (10.0 * s) as i32,
                            right: (10.0 * s) as i32 + (20.0 * s) as i32,
                            bottom: (10.0 * s) as i32 + (20.0 * s) as i32,
                        };
                        draw_app_icon(dc, icon, icons, app);
                        crate::title_bar::paint(main, dc, client.right);
                    }
                    for line in &frame.lines {
                        ui::fill(dc, &pc.dev(*line, 0.0, 0.0), pc.p.separator);
                    }
                    if let Some(r) = frame.status {
                        let rc = pc.dev(r, 0.0, 0.0);
                        ui::fill(dc, &rc, pc.p.background);
                        let pad = (12.0 * pc.s) as i32;
                        ui::text(
                            dc,
                            RECT {
                                left: rc.left + pad,
                                right: rc.right - pad,
                                ..rc
                            },
                            &status,
                            pc.p.secondary,
                            hfont(Font::new(12, 400), dpi),
                            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                        );
                    }
                }
                paint_display(dc, &pane.fixed, 0.0, &pc, client, hover, icons, app);
                if index >= DIALOG {
                    let (w, hh) = (f64::from(client.right), f64::from(client.bottom));
                    ui::paint(dc, client, pc.ink(Ink::Divider), 255, |c| {
                        c.round_outline(0.5, 0.5, w - 1.0, hh - 1.0, 8.0 * f64::from(pc.s), 1.0)
                    });
                }
            }
        });
        true
    });
    if done != Some(true) {
        let mut ps: PAINTSTRUCT = zeroed();
        let dc = BeginPaint(h, &mut ps);
        ui::fill(
            dc,
            &ps.rcPaint,
            ui::content_background(crate::theme::is_dark()),
        );
        EndPaint(h, &ps);
    }
}

unsafe fn invalidate_all(ui: &Ui) {
    InvalidateRect(ui.hwnd, null(), 0);
    for p in &ui.panes {
        for h in [p.hwnd, p.view] {
            if !h.is_null() && h != ui.hwnd {
                InvalidateRect(h, null(), 0);
            }
        }
    }
    for c in &ui.controls {
        InvalidateRect(c.hwnd, null(), 1);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Layout and native controls
// ---------------------------------------------------------------------------------------------------------------

/// What a column shows, so a new message or chat starts at the top (or the bottom of a chat).
fn content_key(column: &Column) -> String {
    for block in column.blocks.iter().take(3) {
        let key = match block {
            Block::Heading { text, .. } => text.clone(),
            Block::Person { title, .. } => title.clone(),
            Block::Rich { id, .. } | Block::Chat { id, .. } => id.clone(),
            Block::Editor { input, .. } => input.id.clone(),
            Block::Calendar(v) => v.id.clone(),
            Block::Wall(w) => w.id.clone(),
            _ => continue,
        };
        return key;
    }
    String::new()
}

unsafe fn create_area(parent: HWND, class: &str) -> HWND {
    CreateWindowExW(
        0,
        wide(class).as_ptr(),
        null(),
        WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
        0,
        0,
        0,
        0,
        parent,
        null_mut(),
        GetModuleHandleW(null()),
        null(),
    )
}

/// Lays out everything at the current window size and moves the windows and controls into place.
unsafe fn relayout_in(ui: &mut Ui) {
    let main = ui.hwnd;
    let dpi = dpi_of(main);
    let s = dpi as f32 / 96.0;
    let mut client: RECT = zeroed();
    GetClientRect(main, &mut client);
    let (w, h) = (client.right as f32 / s, client.bottom as f32 / s);
    let title = crate::title_bar::height(main) as f32 / s;
    let screen = ui.screen.clone();
    let frame = geo::frame(w, h, title, &screen);
    let m = Gdi::new(dpi);
    let offsets = ui.offsets.clone();
    let drag = ui.drag.clone();
    let mut fixed = geo::top_bar(&screen.top, screen.busy.as_deref(), w, &m);
    fixed.shift(0.0, frame.top.y);
    if let Some(r) = frame.strip {
        let mut strip = geo::strip(&screen.strip, w, &m);
        strip.shift(0.0, r.y);
        merge(&mut fixed, strip);
    }
    let pane = &mut ui.panes[MAIN];
    pane.fixed = fixed;
    pane.w = w;
    pane.h = h;
    pane.bg = Some(Ink::Chrome);
    ui.frame = frame.clone();
    let columns = [
        (frame.sidebar, &screen.sidebar, Place::Sidebar, Ink::Sidebar),
        (frame.list, &screen.list, Place::List, Ink::Surface),
        (
            Some(frame.detail).filter(|r| r.w > 0.0),
            &screen.detail,
            Place::Detail,
            Ink::Surface,
        ),
    ];
    for (i, (rect, column, place, bg)) in columns.into_iter().enumerate() {
        let pane = &mut ui.panes[1 + i];
        let Some(r) = rect else {
            ShowWindow(pane.hwnd, SW_HIDE);
            pane.body = Display::default();
            pane.fixed = Display::default();
            continue;
        };
        let ctx = Ctx {
            measure: &m,
            place,
            width: r.w,
            viewport: r.h,
            offsets: &offsets,
            drag: drag.as_ref(),
        };
        let mut footer = geo::blocks(&column.footer, &ctx);
        let footer_h = if column.footer.is_empty() {
            0.0
        } else {
            footer.height.min(r.h * 0.6)
        };
        if footer_h > 0.0 {
            footer.draws.insert(
                0,
                Draw::Fill {
                    r: R::new(0.0, 0.0, r.w, 1.0),
                    radius: 0.0,
                    ink: Ink::Separator,
                },
            );
            footer.shift(0.0, r.h - footer_h);
        }
        let body_h = (r.h - footer_h).max(0.0);
        let ctx = Ctx {
            viewport: body_h,
            ..ctx
        };
        let body = geo::blocks(&column.blocks, &ctx);
        let key = content_key(column);
        let old_max = (pane.body.height - pane.body_h).max(0.0);
        let at_bottom = pane.scroll >= old_max - 2.0;
        let max = (body.height - body_h).max(0.0);
        let mut scroll = pane.scroll;
        if key != pane.key {
            scroll = if body.chat { max } else { 0.0 };
        } else if body.chat && (at_bottom || !pane.body.chat) {
            scroll = max;
        }
        if std::mem::take(&mut pane.reveal) {
            if let Some((_, row)) = body
                .lists
                .iter()
                .find_map(|l| l.selected.map(|s| l.rows[s].clone()))
            {
                scroll = geo::reveal(scroll, body_h, row);
            }
        }
        pane.scroll = scroll.clamp(0.0, max);
        pane.key = key;
        pane.body = body;
        pane.fixed = footer;
        pane.body_top = 0.0;
        pane.body_h = body_h;
        pane.w = r.w;
        pane.h = r.h;
        pane.bg = Some(bg);
        let rc = Paint {
            p: ui::palette(),
            dark: false,
            accent: pane42::accent(ui.app),
            s,
            dpi,
        }
        .dev(r, 0.0, 0.0);
        SetWindowPos(
            pane.hwnd,
            null_mut(),
            rc.left,
            rc.top,
            rc.right - rc.left,
            rc.bottom - rc.top,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        SetWindowPos(
            pane.view,
            null_mut(),
            0,
            0,
            rc.right - rc.left,
            (body_h * s).round() as i32,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
    // Dialogs: the app's, then the host's confirmation on top.
    let confirm = ui.confirm.as_ref().map(|c| Dialog {
        id: CONFIRM.into(),
        title: c.title.clone(),
        blocks: vec![Block::text(c.text.clone())],
        buttons: vec![
            Button::new(&format!("{CONFIRM}:cancel"), c.cancel.clone()),
            Button {
                style: if c.danger {
                    ButtonStyle::Danger
                } else {
                    ButtonStyle::Primary
                },
                ..Button::new(&format!("{CONFIRM}:ok"), c.ok.clone())
            },
        ],
        width: 420,
    });
    let mut window: RECT = zeroed();
    GetWindowRect(main, &mut window);
    for (index, dialog) in [(DIALOG, screen.dialog.clone()), (CONFIRM_PANE, confirm)] {
        layout_dialog(ui, index, dialog.as_ref(), &window, h, &m, &offsets, s);
    }
    let modal = ui.panes[DIALOG].hwnd.is_null() && ui.panes[CONFIRM_PANE].hwnd.is_null();
    if (IsWindowEnabled(main) != 0) != modal {
        EnableWindow(main, i32::from(modal));
    }
    sync_controls(ui, s, dpi);
    invalidate_all(ui);
}

fn merge(into: &mut Display, other: Display) {
    into.draws.extend(other.draws);
    into.hits.extend(other.hits);
    into.controls.extend(other.controls);
    into.lists.extend(other.lists);
    into.scrollers.extend(other.scrollers);
}

#[allow(clippy::too_many_arguments)]
unsafe fn layout_dialog(
    ui: &mut Ui,
    index: usize,
    dialog: Option<&Dialog>,
    window: &RECT,
    main_h: f32,
    m: &Gdi,
    offsets: &HashMap<String, (f32, f32)>,
    s: f32,
) {
    let main = ui.hwnd;
    let pane = &mut ui.panes[index];
    let Some(d) = dialog else {
        if !pane.hwnd.is_null() {
            // Enable the owner first so activation returns to it, not to another app.
            EnableWindow(main, 1);
            DestroyWindow(pane.hwnd);
            *pane = PaneWin::default();
        }
        return;
    };
    let max_body = (main_h * 0.8 - 56.0 - 68.0).max(120.0);
    let layout = geo::dialog(d, max_body, offsets, m);
    let body_h = layout.body.height.min(max_body).max(8.0);
    let height = layout.title_h + body_h + layout.buttons_h;
    let mut fixed = layout.title;
    let mut buttons = layout.buttons;
    buttons.shift(0.0, layout.title_h + body_h);
    merge(&mut fixed, buttons);
    let (dw, dh) = (
        (layout.width * s).round() as i32,
        (height * s).round() as i32,
    );
    let fresh = pane.hwnd.is_null() || pane.dialog_id != d.id;
    if fresh {
        if !pane.hwnd.is_null() {
            DestroyWindow(pane.hwnd);
        }
        let x = (window.left + window.right - dw) / 2;
        let y = window.top + ((window.bottom - window.top) - dh) / 3;
        let popup = CreateWindowExW(
            0,
            wide(DIALOG_CLASS).as_ptr(),
            wide(&d.title).as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            x,
            y.max(window.top),
            dw,
            dh,
            main,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if popup.is_null() {
            return;
        }
        round_corners(popup);
        crate::theme::frame(popup);
        *pane = PaneWin {
            hwnd: popup,
            view: create_area(popup, AREA_CLASS),
            dialog_id: d.id.clone(),
            ..Default::default()
        };
    } else {
        SetWindowTextW(pane.hwnd, wide(&d.title).as_ptr());
        SetWindowPos(
            pane.hwnd,
            null_mut(),
            0,
            0,
            dw,
            dh,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    let max = (layout.body.height - body_h).max(0.0);
    pane.scroll = pane.scroll.clamp(0.0, max);
    pane.body = layout.body;
    pane.fixed = fixed;
    pane.body_top = layout.title_h;
    pane.body_h = body_h;
    pane.w = layout.width;
    pane.h = height;
    pane.bg = Some(Ink::Surface);
    pane.default_id = d
        .buttons
        .iter()
        .find(|b| b.enabled && matches!(b.style, ButtonStyle::Primary | ButtonStyle::Danger))
        .map(|b| b.id.clone());
    SetWindowPos(
        pane.view,
        null_mut(),
        0,
        (layout.title_h * s).round() as i32,
        dw,
        (body_h * s).round() as i32,
        SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
    if fresh {
        ShowWindow(pane.hwnd, SW_SHOW);
        let first = pane.body.controls.first().map(|c| c.id.clone());
        let view = pane.view;
        let popup = pane.hwnd;
        // Focus goes to the first field once it exists (after `sync_controls`); until then the dialog.
        SetFocus(if first.is_some() { view } else { popup });
        PostMessageW(popup, WM_APP_RENDER + 1, 0, 0);
    }
}

/// Windows 11 rounds the popup's corners (DWMWA_WINDOW_CORNER_PREFERENCE, round).
unsafe fn round_corners(h: HWND) {
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    type DwmSet = unsafe extern "system" fn(HWND, u32, *const core::ffi::c_void, u32) -> i32;
    let library = LoadLibraryExW(
        wide("dwmapi.dll").as_ptr(),
        null_mut(),
        LOAD_LIBRARY_SEARCH_SYSTEM32,
    );
    if library.is_null() {
        return;
    }
    if let Some(function) = GetProcAddress(library, c"DwmSetWindowAttribute".as_ptr() as _) {
        let set: DwmSet = std::mem::transmute(function);
        let value: u32 = 2;
        set(h, 33, &value as *const u32 as *const _, 4);
    }
}

fn class_of(kind: &ControlKind) -> Class {
    match kind {
        ControlKind::Edit {
            multiline: true, ..
        } => Class::Multi,
        ControlKind::Edit { .. } => Class::Edit,
        ControlKind::Combo { .. } => Class::Combo,
        ControlKind::Check { .. } => Class::Check,
        ControlKind::Date => Class::Date,
        ControlKind::Time => Class::Time,
    }
}

/// The value a slot asks for, in the form the control remembers (`Control::known`).
fn wanted(slot: &ControlSlot) -> String {
    match &slot.kind {
        ControlKind::Combo { selected, .. } => selected.to_string(),
        ControlKind::Check { value } => value.to_string(),
        _ => slot.value.clone(),
    }
}

unsafe fn set_text(h: HWND, text: &str) {
    SETTING.with(|s| s.set(true));
    let focused = GetFocus() == h;
    let (mut start, mut end) = (0u32, 0u32);
    if focused {
        SendMessageW(
            h,
            EM_GETSEL,
            &mut start as *mut u32 as WPARAM,
            &mut end as *mut u32 as LPARAM,
        );
    }
    // Edits show Windows line ends.
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    SetWindowTextW(h, wide(&text).as_ptr());
    if focused {
        let n = text.encode_utf16().count() as u32;
        SendMessageW(h, EM_SETSEL, start.min(n) as WPARAM, end.min(n) as LPARAM);
    }
    SETTING.with(|s| s.set(false));
}

unsafe fn control_font(slot: &ControlSlot, dpi: i32) -> HFONT {
    match &slot.kind {
        ControlKind::Edit { mono: true, .. } => hfont(
            Font {
                mono: true,
                ..Font::new(13, 400)
            },
            dpi,
        ),
        _ if slot.ink == Ink::Field && slot.r.h <= 18.5 => hfont(Font::new(13, 400), dpi),
        _ => hfont(Font::new(14, 400), dpi),
    }
}

unsafe fn create_control(parent: HWND, slot: &ControlSlot, rc: RECT, dpi: i32) -> Control {
    let instance = GetModuleHandleW(null());
    let base = WS_CHILD | WS_VISIBLE | WS_TABSTOP;
    let (class_name, style, height) = match &slot.kind {
        ControlKind::Edit {
            multiline: true,
            secret,
            ..
        } => (
            "EDIT",
            base | WS_VSCROLL
                | (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32
                | if *secret { ES_PASSWORD as u32 } else { 0 },
            rc.bottom - rc.top,
        ),
        ControlKind::Edit { secret, .. } => (
            "EDIT",
            base | ES_AUTOHSCROLL as u32 | if *secret { ES_PASSWORD as u32 } else { 0 },
            rc.bottom - rc.top,
        ),
        ControlKind::Date | ControlKind::Time => {
            ("EDIT", base | ES_AUTOHSCROLL as u32, rc.bottom - rc.top)
        }
        ControlKind::Combo { .. } => (
            "COMBOBOX",
            base | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
            rc.bottom - rc.top + (240 * dpi / 96),
        ),
        ControlKind::Check { .. } => ("BUTTON", base | BS_AUTOCHECKBOX as u32, rc.bottom - rc.top),
    };
    let h = CreateWindowExW(
        0,
        wide(class_name).as_ptr(),
        null(),
        style,
        rc.left,
        rc.top,
        rc.right - rc.left,
        height,
        parent,
        null_mut(),
        instance,
        null(),
    );
    SendMessageW(h, WM_SETFONT, control_font(slot, dpi) as WPARAM, 0);
    let mut control = Control {
        id: slot.id.clone(),
        hwnd: h,
        parent,
        class: class_of(&slot.kind),
        secret: matches!(slot.kind, ControlKind::Edit { secret: true, .. }),
        mono: matches!(slot.kind, ControlKind::Edit { mono: true, .. }),
        submit: matches!(slot.kind, ControlKind::Edit { submit: true, .. }),
        known: String::new(),
        options: Vec::new(),
        placeholder: String::new(),
        ink: slot.ink,
    };
    if matches!(
        control.class,
        Class::Edit | Class::Multi | Class::Date | Class::Time
    ) {
        SetWindowSubclass(h, Some(edit_subclass), 42, 0);
    }
    if control.class == Class::Combo {
        SendMessageW(
            h,
            CB_SETITEMHEIGHT,
            usize::MAX,
            (rc.bottom - rc.top - 6).max(8) as LPARAM,
        );
    }
    update_control(&mut control, slot, true);
    crate::theme::chrome(&[h]);
    control
}

/// Brings a control's value, options and placeholder in line with its slot without touching what the person typed.
unsafe fn update_control(c: &mut Control, slot: &ControlSlot, fresh: bool) {
    c.ink = slot.ink;
    if let ControlKind::Edit { placeholder, .. } = &slot.kind {
        if *placeholder != c.placeholder || fresh {
            c.placeholder = placeholder.clone();
            SendMessageW(
                c.hwnd,
                EM_SETCUEBANNER,
                0,
                wide(placeholder).as_ptr() as LPARAM,
            );
        }
    }
    if let ControlKind::Combo { options, .. } = &slot.kind {
        if *options != c.options {
            SETTING.with(|s| s.set(true));
            SendMessageW(c.hwnd, CB_RESETCONTENT, 0, 0);
            for option in options {
                SendMessageW(c.hwnd, CB_ADDSTRING, 0, wide(option).as_ptr() as LPARAM);
            }
            SETTING.with(|s| s.set(false));
            c.options = options.clone();
            c.known = String::from("\u{0}");
        }
    }
    let value = wanted(slot);
    if value == c.known && !fresh {
        return;
    }
    match &slot.kind {
        ControlKind::Combo { selected, .. } => {
            SETTING.with(|s| s.set(true));
            SendMessageW(c.hwnd, CB_SETCURSEL, *selected, 0);
            SETTING.with(|s| s.set(false));
        }
        ControlKind::Check { value } => {
            SendMessageW(
                c.hwnd,
                BM_SETCHECK,
                if *value { BST_CHECKED as usize } else { 0 },
                0,
            );
        }
        _ => {
            if window_text(c.hwnd).replace("\r\n", "\n") != value {
                set_text(c.hwnd, &value);
            }
        }
    }
    c.known = value;
}

/// Creates, moves, updates and destroys native controls to match every pane's slots.
unsafe fn sync_controls(ui: &mut Ui, s: f32, dpi: i32) {
    let pc = Paint {
        p: ui::palette(),
        dark: false,
        accent: pane42::accent(ui.app),
        s,
        dpi,
    };
    let mut wanted_slots: Vec<(HWND, ControlSlot, RECT, bool)> = Vec::new();
    for pane in &ui.panes {
        if pane.hwnd.is_null() {
            continue;
        }
        let fixed_parent = pane.hwnd;
        for slot in &pane.fixed.controls {
            wanted_slots.push((fixed_parent, slot.clone(), pc.dev(slot.r, 0.0, 0.0), true));
        }
        if !pane.view.is_null() && IsWindowVisible(pane.hwnd) != 0 {
            for slot in &pane.body.controls {
                let visible = slot.r.bottom() > pane.scroll && slot.r.y < pane.scroll + pane.body_h;
                wanted_slots.push((
                    pane.view,
                    slot.clone(),
                    pc.dev(slot.r, 0.0, -pane.scroll),
                    visible,
                ));
            }
        }
    }
    let mut keep: Vec<Control> = Vec::new();
    let mut old = std::mem::take(&mut ui.controls);
    for (parent, slot, rc, visible) in wanted_slots {
        if keep.iter().any(|c| c.id == slot.id) {
            continue;
        }
        let position = old.iter().position(|c| {
            c.id == slot.id
                && c.parent == parent
                && c.class == class_of(&slot.kind)
                && c.secret == matches!(slot.kind, ControlKind::Edit { secret: true, .. })
                && c.mono == matches!(slot.kind, ControlKind::Edit { mono: true, .. })
        });
        let mut control = match position {
            Some(i) => {
                let mut c = old.remove(i);
                let height = if c.class == Class::Combo {
                    rc.bottom - rc.top + 240 * dpi / 96
                } else {
                    rc.bottom - rc.top
                };
                SetWindowPos(
                    c.hwnd,
                    null_mut(),
                    rc.left,
                    rc.top,
                    rc.right - rc.left,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                c.submit = matches!(slot.kind, ControlKind::Edit { submit: true, .. });
                update_control(&mut c, &slot, false);
                c
            }
            None => create_control(parent, &slot, rc, dpi),
        };
        ShowWindow(control.hwnd, if visible { SW_SHOWNA } else { SW_HIDE });
        control.parent = parent;
        keep.push(control);
    }
    for c in old {
        DestroyWindow(c.hwnd);
    }
    ui.controls = keep;
}

/// Positions the body controls of every view after a scroll (no new layout).
unsafe fn place_controls(ui: &mut Ui) {
    let dpi = dpi_of(ui.hwnd);
    sync_controls(ui, dpi as f32 / 96.0, dpi);
}

// ---------------------------------------------------------------------------------------------------------------
// Events, effects and rendering
// ---------------------------------------------------------------------------------------------------------------

/// Hands an event to the app; effects run here, the screen is drawn again once the queue is empty.
unsafe fn send(event: Event) {
    QUEUE.with(|q| q.borrow_mut().push_back(event));
    pump(Vec::new);
}

unsafe fn pump(first: impl FnOnce() -> Vec<Effect>) {
    if PUMPING.with(|p| p.replace(true)) {
        return;
    }
    run_effects(first());
    while let Some(event) = QUEUE.with(|q| q.borrow_mut().pop_front()) {
        let effects = with_app(|a| a.event(event)).unwrap_or_default();
        run_effects(effects);
    }
    PUMPING.with(|p| p.set(false));
    request_render();
}

unsafe fn request_render() {
    if RENDER_POSTED.with(|r| r.replace(true)) {
        return;
    }
    if let Some(h) = with_ui(|ui| ui.hwnd) {
        PostMessageW(h, WM_APP_RENDER, 0, 0);
    }
}

unsafe fn poll() {
    if PUMPING.with(|p| p.get()) {
        return;
    }
    let Some((changed, effects)) = with_app(|a| a.poll()) else {
        return;
    };
    if changed || !effects.is_empty() {
        pump(move || effects);
    }
}

/// A click from a hit or menu: host confirmation answers stay here, everything else goes to the app.
unsafe fn activate(event: Event) {
    if let Event::Click(id) = &event {
        if let Some(rest) = id.strip_prefix(CONFIRM) {
            answer_confirm(rest == ":ok");
            return;
        }
    }
    send(event);
}

unsafe fn main_hwnd() -> HWND {
    with_ui(|ui| ui.hwnd).unwrap_or(null_mut())
}

unsafe fn toast(text: &str) {
    let Some((h, bottom)) = with_ui(|ui| {
        let s = dpi_of(ui.hwnd) as f32 / 96.0;
        (
            ui.hwnd,
            ui.frame.status.map_or(0, |r| (r.h * s).round() as i32),
        )
    }) else {
        return;
    };
    ui::snackbar::show(h, text, bottom);
}

unsafe fn run_effects(effects: Vec<Effect>) {
    for effect in effects {
        let h = main_hwnd();
        match effect {
            Effect::OpenUrl(url) => {
                if geo::openable_url(&url) {
                    ShellExecuteW(
                        h,
                        wide("open").as_ptr(),
                        wide(url.trim()).as_ptr(),
                        null(),
                        null(),
                        SW_SHOWNORMAL,
                    );
                } else {
                    toast(&tr("This link cannot be opened."));
                }
            }
            Effect::OpenPath(path) => {
                if geo::openable_path(&path) && path.exists() {
                    let target: Vec<u16> = path.as_os_str().encode_wide_null();
                    ShellExecuteW(
                        h,
                        wide("open").as_ptr(),
                        target.as_ptr(),
                        null(),
                        null(),
                        SW_SHOWNORMAL,
                    );
                } else {
                    toast(&tr("This file cannot be opened."));
                }
            }
            Effect::PickOpen {
                request,
                title,
                filters,
                multiple,
            } => {
                let paths = pick(h, &title, &filters, PickMode::Open { multiple });
                QUEUE.with(|q| q.borrow_mut().push_back(Event::Picked { request, paths }));
            }
            Effect::PickSave {
                request,
                title,
                name,
                filters,
            } => {
                let paths = pick(h, &title, &filters, PickMode::Save { name: &name });
                QUEUE.with(|q| q.borrow_mut().push_back(Event::Picked { request, paths }));
            }
            Effect::PickFolder { request, title } => {
                let paths = crate::native::pick_folder(h, &title)
                    .map(PathBuf::from)
                    .into_iter()
                    .collect();
                QUEUE.with(|q| q.borrow_mut().push_back(Event::Picked { request, paths }));
            }
            Effect::Toast { text, error: _ } => toast(&text),
            Effect::CopyText(text) => {
                if let Err(error) = crate::clipboard::write_text(h, &text) {
                    toast(&tr(&error));
                }
            }
            Effect::Confirm {
                request,
                title,
                text,
                ok,
                cancel,
                danger,
            } => {
                with_ui(|ui| {
                    ui.confirm = Some(Confirm {
                        request,
                        title,
                        text,
                        ok,
                        cancel,
                        danger,
                        after: After::Answer,
                    })
                });
            }
            Effect::Notify { title, text } => {
                toast(&if text.is_empty() {
                    title
                } else if title.is_empty() {
                    text
                } else {
                    format!("{title}: {text}")
                });
                if GetForegroundWindow() != h {
                    let info = FLASHWINFO {
                        cbSize: size_of::<FLASHWINFO>() as u32,
                        hwnd: h,
                        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
                        uCount: 3,
                        dwTimeout: 0,
                    };
                    FlashWindowEx(&info);
                }
            }
            Effect::Quit => {
                with_ui(|ui| ui.closing = true);
                PostMessageW(h, WM_CLOSE, 0, 0);
            }
        }
    }
}

trait WideNull {
    fn encode_wide_null(&self) -> Vec<u16>;
}

impl WideNull for std::ffi::OsStr {
    fn encode_wide_null(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain(Some(0)).collect()
    }
}

enum PickMode<'a> {
    Open { multiple: bool },
    Save { name: &'a str },
}

/// The common item dialog (open or save) with the app's file types; empty when cancelled.
unsafe fn pick(hwnd: HWND, title: &str, filters: &[FileFilter], mode: PickMode) -> Vec<PathBuf> {
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::HWND as WinHwnd,
            System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
            UI::Shell::{
                Common::COMDLG_FILTERSPEC, FileOpenDialog, FileSaveDialog, IFileOpenDialog,
                IFileSaveDialog, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
                FOS_NOCHANGEDIR, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, SIGDN_FILESYSPATH,
            },
        },
    };
    let names: Vec<(Vec<u16>, Vec<u16>)> = filters
        .iter()
        .filter(|f| !f.extensions.is_empty())
        .map(|f| {
            (
                wide(&f.name),
                wide(
                    &f.extensions
                        .iter()
                        .map(|e| format!("*.{}", e.trim_start_matches('.')))
                        .collect::<Vec<_>>()
                        .join(";"),
                ),
            )
        })
        .collect();
    let specs: Vec<COMDLG_FILTERSPEC> = names
        .iter()
        .map(|(n, s)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(n.as_ptr()),
            pszSpec: PCWSTR(s.as_ptr()),
        })
        .collect();
    let title = wide(title);
    let path_of = |path: windows::core::PWSTR| {
        let p = PathBuf::from(OsString::from_wide(path.as_wide()));
        windows_sys::Win32::System::Com::CoTaskMemFree(path.0 as _);
        p
    };
    let cancelled = |e: &windows::core::Error| e.code().0 as u32 == 0x800704c7;
    let result = (|| -> windows::core::Result<Vec<PathBuf>> {
        match mode {
            PickMode::Open { multiple } => {
                let picker: IFileOpenDialog =
                    CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
                let mut options = picker.GetOptions()?
                    | FOS_FORCEFILESYSTEM
                    | FOS_PATHMUSTEXIST
                    | FOS_FILEMUSTEXIST
                    | FOS_NOCHANGEDIR;
                if multiple {
                    options |= FOS_ALLOWMULTISELECT;
                }
                picker.SetOptions(options)?;
                picker.SetTitle(PCWSTR(title.as_ptr()))?;
                if !specs.is_empty() {
                    picker.SetFileTypes(&specs)?;
                }
                if let Err(e) = picker.Show(Some(WinHwnd(hwnd))) {
                    return if cancelled(&e) {
                        Ok(Vec::new())
                    } else {
                        Err(e)
                    };
                }
                let items = picker.GetResults()?;
                let mut out = Vec::new();
                for i in 0..items.GetCount()? {
                    out.push(path_of(
                        items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?,
                    ));
                }
                Ok(out)
            }
            PickMode::Save { name } => {
                let picker: IFileSaveDialog =
                    CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
                picker.SetOptions(
                    picker.GetOptions()?
                        | FOS_FORCEFILESYSTEM
                        | FOS_PATHMUSTEXIST
                        | FOS_OVERWRITEPROMPT
                        | FOS_NOCHANGEDIR,
                )?;
                picker.SetTitle(PCWSTR(title.as_ptr()))?;
                if !specs.is_empty() {
                    picker.SetFileTypes(&specs)?;
                }
                let extension = filters
                    .iter()
                    .flat_map(|f| f.extensions.first())
                    .next()
                    .map(|e| wide(e.trim_start_matches('.')));
                if let Some(e) = &extension {
                    picker.SetDefaultExtension(PCWSTR(e.as_ptr()))?;
                }
                let name = wide(name);
                picker.SetFileName(PCWSTR(name.as_ptr()))?;
                if let Err(e) = picker.Show(Some(WinHwnd(hwnd))) {
                    return if cancelled(&e) {
                        Ok(Vec::new())
                    } else {
                        Err(e)
                    };
                }
                Ok(vec![path_of(
                    picker.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?,
                )])
            }
        }
    })();
    match result {
        Ok(paths) => paths,
        Err(error) => {
            toast(&format!(
                "{}: {error}",
                tr("Could not open the file chooser")
            ));
            Vec::new()
        }
    }
}

unsafe fn answer_confirm(ok: bool) {
    let Some(confirm) = with_ui(|ui| ui.confirm.take()).flatten() else {
        return;
    };
    request_render();
    match confirm.after {
        After::Answer => send(Event::Confirmed {
            request: confirm.request,
            ok,
        }),
        After::Close => {
            send(Event::Confirmed {
                request: confirm.request,
                ok,
            });
            if ok {
                with_ui(|ui| ui.closing = true);
                PostMessageW(main_hwnd(), WM_CLOSE, 0, 0);
            }
        }
        After::Restart(language) => {
            send(Event::Confirmed {
                request: confirm.request,
                ok,
            });
            if ok {
                restart(language);
            }
        }
    }
}

/// Close or restart: ask the app first (`close_request`); a confirmation it returns is shown before going on.
unsafe fn leave(after: After) {
    match with_app(|a| a.close_request()).flatten() {
        Some(Effect::Confirm {
            request,
            title,
            text,
            ok,
            cancel,
            danger,
        }) => {
            with_ui(|ui| {
                ui.confirm = Some(Confirm {
                    request,
                    title,
                    text,
                    ok,
                    cancel,
                    danger,
                    after,
                })
            });
            request_render();
        }
        Some(other) => pump(|| vec![other]),
        None => match after {
            After::Restart(language) => restart(language),
            _ => {
                with_ui(|ui| ui.closing = true);
                PostMessageW(main_hwnd(), WM_CLOSE, 0, 0);
            }
        },
    }
}

/// View ▸ Language: save the choice and start the app again in it (as the other Windows apps do).
unsafe fn restart(index: usize) {
    let Some(language) = crate::localization::LANGUAGES.get(index).copied() else {
        return;
    };
    let result = (|| -> Result<(), String> {
        crate::localization::save(language)?;
        let executable = std::env::current_exe().map_err(|e| e.to_string())?;
        std::process::Command::new(executable)
            .arg("--language")
            .arg(language.code)
            .spawn()
            .map_err(|e| format!("{}: {e}", tr("Could not restart this app")))?;
        Ok(())
    })();
    match result {
        Ok(()) => {
            with_ui(|ui| ui.closing = true);
            PostMessageW(main_hwnd(), WM_CLOSE, 0, 0);
        }
        Err(error) => toast(&error),
    }
}

/// Reads the app's screen and draws it again.
unsafe fn render() {
    RENDER_POSTED.with(|r| r.set(false));
    let Some(screen) = with_app(|a| a.screen()) else {
        return;
    };
    let Some((h, title_changed, rebuild, states)) = with_ui(|ui| {
        let title_changed = ui.screen.title != screen.title;
        let same = geo::same_menu_structure(&ui.menus, &screen.menus);
        (
            ui.hwnd,
            title_changed,
            !same,
            same && ui.menus != screen.menus,
        )
    }) else {
        return;
    };
    if title_changed {
        SetWindowTextW(h, wide(&screen.title).as_ptr());
        crate::title_bar::refresh(h);
    }
    if rebuild {
        let app = with_ui(|ui| ui.app).unwrap_or("EML42");
        let appearance = with_ui(|ui| ui.appearance).flatten();
        let (menu, commands, shortcuts) = build_menu(&screen.menus, app, appearance);
        let old = with_ui(|ui| std::mem::replace(&mut ui.menu, menu)).unwrap_or(null_mut());
        crate::title_bar::attach(
            h,
            menu,
            crate::title_bar::Options {
                icon: true,
                background: || ui::palette().background,
            },
        );
        if !old.is_null() {
            DestroyMenu(old);
        }
        with_ui(|ui| {
            ui.commands = commands;
            ui.shortcuts = shortcuts;
            ui.menus = screen.menus.clone();
        });
        crate::title_bar::refresh(h);
    } else if states {
        with_ui(|ui| {
            for (index, item) in screen.menus.iter().flat_map(|m| &m.items).enumerate() {
                let id = u32::from(FIRST_COMMAND) + index as u32;
                EnableMenuItem(
                    ui.menu,
                    id,
                    MF_BYCOMMAND | if item.enabled { MF_ENABLED } else { MF_GRAYED },
                );
                CheckMenuItem(
                    ui.menu,
                    id,
                    MF_BYCOMMAND
                        | if item.checked {
                            MF_CHECKED
                        } else {
                            MF_UNCHECKED
                        },
                );
            }
            ui.menus = screen.menus.clone();
        });
    }
    with_ui(|ui| {
        ui.screen = screen;
        ui.hover = None;
        relayout_in(ui);
    });
    // A new dialog's first field takes the focus.
    focus_new_dialog();
}

unsafe fn focus_new_dialog() {
    let target = with_ui(|ui| {
        for index in [CONFIRM_PANE, DIALOG] {
            let pane = &ui.panes[index];
            if pane.hwnd.is_null() {
                continue;
            }
            let focus = GetFocus();
            if IsChild(pane.hwnd, focus) != 0 && focus != pane.view {
                return None;
            }
            if focus != pane.view && focus != pane.hwnd {
                return None;
            }
            return Some(
                ui.controls
                    .iter()
                    .find(|c| c.parent == pane.view || c.parent == pane.hwnd)
                    .map_or(pane.view, |c| c.hwnd),
            );
        }
        None
    })
    .flatten();
    if let Some(t) = target {
        SetFocus(t);
    }
}

unsafe fn relayout() {
    with_ui(|ui| relayout_in(ui));
}

// ---------------------------------------------------------------------------------------------------------------
// Menus and shortcuts
// ---------------------------------------------------------------------------------------------------------------

/// The menu bar: the app's menus, View ▸ Appearance and Language, Help ▸ About (merged into the app's View and Help
/// menus when it has them), and the shortcut table.
unsafe fn build_menu(
    menus: &[Menu],
    app: &str,
    appearance: Option<bool>,
) -> (HMENU, Vec<String>, Vec<(Shortcut, String)>) {
    let bar = CreateMenu();
    let mut commands = Vec::new();
    let mut shortcuts = Vec::new();
    let mut popups: Vec<(String, HMENU)> = Vec::new();
    for menu in menus {
        let popup = CreatePopupMenu();
        let mut shown = false;
        for item in &menu.items {
            let id = FIRST_COMMAND as usize + commands.len();
            commands.push(item.id.clone());
            if item.separator && shown {
                AppendMenuW(popup, MF_SEPARATOR, 0, null());
            }
            let mut text = item.label.replace('&', "&&");
            if !item.shortcut.is_empty() {
                text.push('\t');
                text.push_str(&item.shortcut);
                if let Some(s) = geo::parse_shortcut(&item.shortcut) {
                    shortcuts.push((s, item.id.clone()));
                }
            }
            let flags = MF_STRING
                | if item.enabled { MF_ENABLED } else { MF_GRAYED }
                | if item.checked {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                };
            AppendMenuW(popup, flags, id, wide(&text).as_ptr());
            shown = true;
        }
        popups.push((menu.title.clone(), popup));
    }
    // View ▸ Appearance and Language.
    let view_title = tr("View");
    let help_title = tr("Help");
    let view = match popups.iter().position(|(t, _)| *t == view_title) {
        Some(i) => {
            AppendMenuW(popups[i].1, MF_SEPARATOR, 0, null());
            popups[i].1
        }
        None => {
            let popup = CreatePopupMenu();
            let at = popups
                .iter()
                .position(|(t, _)| *t == help_title)
                .unwrap_or(popups.len());
            popups.insert(at, (view_title.clone(), popup));
            popup
        }
    };
    let looks = CreatePopupMenu();
    for (i, (label, value)) in [
        ("System", None),
        ("Light", Some(false)),
        ("Dark", Some(true)),
    ]
    .into_iter()
    .enumerate()
    {
        let flags = MF_STRING
            | if appearance == value {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
        AppendMenuW(
            looks,
            flags,
            (APPEARANCE_FIRST as usize) + i,
            wide(&tr(label)).as_ptr(),
        );
    }
    AppendMenuW(
        view,
        MF_POPUP,
        looks as usize,
        wide(&tr("Appearance")).as_ptr(),
    );
    let languages = CreatePopupMenu();
    let current = crate::localization::current();
    for (i, language) in crate::localization::LANGUAGES.iter().enumerate() {
        let flags = MF_STRING
            | if *language == current {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
        AppendMenuW(
            languages,
            flags,
            (LANGUAGE_FIRST as usize) + i,
            wide(language.name).as_ptr(),
        );
    }
    AppendMenuW(
        view,
        MF_POPUP,
        languages as usize,
        wide(&tr("Language")).as_ptr(),
    );
    // Help ▸ About.
    let help = match popups.iter().position(|(t, _)| *t == help_title) {
        Some(i) => {
            AppendMenuW(popups[i].1, MF_SEPARATOR, 0, null());
            popups[i].1
        }
        None => {
            let popup = CreatePopupMenu();
            popups.push((help_title, popup));
            popup
        }
    };
    AppendMenuW(
        help,
        MF_STRING,
        ABOUT as usize,
        wide(&tr("About %@").replace("%@", app)).as_ptr(),
    );
    for (title, popup) in popups {
        // Alt + the first letter opens a menu (titles carry no access keys of their own).
        let escaped = title.replace('&', "&&");
        let text = match escaped.char_indices().find(|(_, c)| c.is_alphanumeric()) {
            Some((i, _)) => format!("{}&{}", &escaped[..i], &escaped[i..]),
            None => escaped,
        };
        AppendMenuW(bar, MF_POPUP, popup as usize, wide(&text).as_ptr());
    }
    (bar, commands, shortcuts)
}

unsafe fn menu_command(id: u16) {
    match id {
        ABOUT => {
            let (h, app) = with_ui(|ui| (ui.hwnd, ui.app)).unwrap_or((null_mut(), "EML42"));
            let text = format!("{app}\n\n{}", suite42_app::start::version_line(tr));
            MessageBoxW(
                h,
                wide(&text).as_ptr(),
                wide(&tr("About %@").replace("%@", app)).as_ptr(),
                MB_OK | MB_ICONINFORMATION,
            );
        }
        i if (APPEARANCE_FIRST..APPEARANCE_FIRST + 3).contains(&i) => {
            let preference = [None, Some(false), Some(true)][usize::from(i - APPEARANCE_FIRST)];
            set_appearance(preference);
        }
        i if (LANGUAGE_FIRST..LANGUAGE_FIRST + crate::localization::LANGUAGES.len() as u16)
            .contains(&i) =>
        {
            let index = usize::from(i - LANGUAGE_FIRST);
            if crate::localization::LANGUAGES[index] != crate::localization::current() {
                leave(After::Restart(index));
            }
        }
        i if i >= FIRST_COMMAND => {
            let item =
                with_ui(|ui| ui.commands.get(usize::from(i - FIRST_COMMAND)).cloned()).flatten();
            if let Some(item) = item {
                activate(Event::Click(item));
            }
        }
        _ => {}
    }
}

fn appearance_path() -> Option<PathBuf> {
    suite42_app::storage::local_data().map(|p| p.join("Preferences").join("appearance.json"))
}

fn load_appearance() -> Option<bool> {
    let text = std::fs::read_to_string(appearance_path()?).ok()?;
    geo::parse_appearance(&text)
}

unsafe fn set_appearance(preference: Option<bool>) {
    if let Some(path) = appearance_path() {
        let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
        let _ = std::fs::write(&path, geo::appearance_json(preference));
    }
    crate::theme::set_preference(preference);
    let h = with_ui(|ui| {
        ui.appearance = preference;
        for (i, value) in [None, Some(false), Some(true)].into_iter().enumerate() {
            CheckMenuItem(
                ui.menu,
                u32::from(APPEARANCE_FIRST) + i as u32,
                MF_BYCOMMAND
                    | if value == preference {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
            );
        }
        ui.icons.clear();
        ui.hwnd
    });
    if let Some(h) = h {
        RedrawWindow(
            h,
            null(),
            null_mut(),
            RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN,
        );
        with_ui(|ui| invalidate_all(ui));
    }
}

/// Keys handled before the focused window sees them: dialog Escape/Enter, Tab between controls, menu shortcuts and
/// Escape for the app.
unsafe fn pre_key(m: &MSG) -> bool {
    let vk = m.wParam as u16;
    let ctrl = GetKeyState(i32::from(VK_CONTROL)) < 0;
    let shift = GetKeyState(i32::from(VK_SHIFT)) < 0;
    let alt = m.message == WM_SYSKEYDOWN || GetKeyState(i32::from(VK_MENU)) < 0;
    let focus = GetFocus();
    let Some((dialog, default_id, text, multiline, submit, shortcut)) = with_ui(|ui| {
        let dialog = [CONFIRM_PANE, DIALOG]
            .into_iter()
            .find(|&i| !ui.panes[i].hwnd.is_null())
            .map(|i| (i, ui.panes[i].dialog_id.clone()));
        let default_id = dialog
            .as_ref()
            .and_then(|(i, _)| ui.panes[*i].default_id.clone());
        let control = ui
            .controls
            .iter()
            .find(|c| c.hwnd == focus || IsChild(c.hwnd, focus) != 0);
        let text = control.is_some_and(|c| {
            matches!(
                c.class,
                Class::Edit | Class::Multi | Class::Date | Class::Time
            )
        });
        let multiline = control.is_some_and(|c| c.class == Class::Multi);
        let submit = control.is_some_and(|c| c.submit);
        let pressed = Shortcut {
            ctrl,
            shift,
            alt,
            key: vk,
        };
        let enabled = |id: &str| {
            ui.screen
                .menus
                .iter()
                .flat_map(|m| &m.items)
                .any(|i| i.id == id && i.enabled)
        };
        let shortcut = geo::match_shortcut(&ui.shortcuts, pressed, text)
            .filter(|id| enabled(id))
            .map(str::to_string);
        (dialog, default_id, text, multiline, submit, shortcut)
    }) else {
        return false;
    };
    if vk == VK_ESCAPE && !ctrl && !alt {
        if let Some((_, id)) = dialog {
            activate(Event::Click(format!("{id}:cancel")));
            return true;
        }
    }
    if vk == VK_TAB && !ctrl && !alt {
        move_focus(shift);
        return true;
    }
    if vk == VK_RETURN && !ctrl && !alt && !shift && dialog.is_some() && !multiline && !submit {
        if let Some(id) = default_id {
            activate(Event::Click(id));
            return true;
        }
    }
    if dialog.is_none() {
        if let Some(id) = shortcut {
            activate(Event::Click(id));
            return true;
        }
        if vk == VK_ESCAPE && !ctrl && !alt && !shift {
            send(Event::Key("Escape".into()));
            return !text;
        }
    }
    false
}

/// Tab and Shift+Tab: through the fields and the lists of the window (or of the open dialog).
unsafe fn move_focus(back: bool) {
    let Some(stops) = with_ui(|ui| {
        let dialog = [CONFIRM_PANE, DIALOG]
            .into_iter()
            .find(|&i| !ui.panes[i].hwnd.is_null());
        let panes: Vec<usize> = match dialog {
            Some(i) => vec![i],
            None => vec![MAIN, 1, 2, 3],
        };
        let mut stops = Vec::new();
        for i in panes {
            let pane = &ui.panes[i];
            if pane.hwnd.is_null() || IsWindowVisible(pane.hwnd) == 0 {
                continue;
            }
            if !pane.view.is_null() && !pane.body.lists.is_empty() {
                stops.push(pane.view);
            }
            for c in &ui.controls {
                if (c.parent == pane.hwnd || c.parent == pane.view)
                    && IsWindowVisible(c.hwnd) != 0
                    && IsWindowEnabled(c.hwnd) != 0
                {
                    stops.push(c.hwnd);
                }
            }
            if !pane.view.is_null() && pane.body.lists.is_empty() && stops.is_empty() && i >= DIALOG
            {
                stops.push(pane.view);
            }
        }
        stops
    }) else {
        return;
    };
    if stops.is_empty() {
        return;
    }
    let focus = GetFocus();
    let at = stops
        .iter()
        .position(|&s| s == focus || IsChild(s, focus) != 0);
    let next = match (at, back) {
        (None, false) => 0,
        (None, true) => stops.len() - 1,
        (Some(i), false) => (i + 1) % stops.len(),
        (Some(i), true) => (i + stops.len() - 1) % stops.len(),
    };
    SetFocus(stops[next]);
    if let Some(edit) = with_ui(|ui| {
        ui.controls.iter().any(|c| {
            c.hwnd == stops[next] && matches!(c.class, Class::Edit | Class::Date | Class::Time)
        })
    }) {
        if edit {
            SendMessageW(stops[next], EM_SETSEL, 0, -1isize as LPARAM);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Window procedures
// ---------------------------------------------------------------------------------------------------------------

unsafe extern "system" fn edit_subclass(
    h: HWND,
    m: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match m {
        WM_KEYDOWN if w == usize::from(VK_RETURN) => {
            let submit = with_ui(|ui| {
                ui.controls
                    .iter()
                    .find(|c| c.hwnd == h)
                    .filter(|c| c.submit)
                    .map(|c| c.id.clone())
            })
            .flatten();
            if let Some(id) = submit {
                send(Event::Submit(id));
                return 0;
            }
        }
        WM_KEYDOWN if w == usize::from(b'A') && GetKeyState(i32::from(VK_CONTROL)) < 0 => {
            SendMessageW(h, EM_SETSEL, 0, -1isize as LPARAM);
            return 0;
        }
        WM_CHAR if w == 0x0d || w == 0x1b || w == 0x01 => {
            // No beep for Enter, Escape or Ctrl+A in single-line fields.
            let multi = with_ui(|ui| {
                ui.controls
                    .iter()
                    .any(|c| c.hwnd == h && c.class == Class::Multi)
            })
            .unwrap_or(false);
            if !(multi && w == 0x0d) {
                return 0;
            }
        }
        _ => {}
    }
    DefSubclassProc(h, m, w, l)
}

/// Notifications from native controls (any pane, or the search field on the main window).
unsafe fn control_command(w: WPARAM, l: LPARAM) {
    if SETTING.with(|s| s.get()) {
        return;
    }
    let code = ((w >> 16) & 0xffff) as u32;
    let ctl = l as HWND;
    let Some((id, class, known)) = with_ui(|ui| {
        ui.controls
            .iter()
            .find(|c| c.hwnd == ctl)
            .map(|c| (c.id.clone(), c.class, c.known.clone()))
    })
    .flatten() else {
        return;
    };
    let remember = |value: &str| {
        let value = value.to_string();
        with_ui(|ui| {
            if let Some(c) = ui.controls.iter_mut().find(|c| c.hwnd == ctl) {
                c.known = value;
            }
        });
    };
    match (class, code) {
        (Class::Edit | Class::Multi, EN_CHANGE) => {
            let text = window_text(ctl).replace("\r\n", "\n");
            remember(&text);
            send(Event::Text { id, value: text });
        }
        (Class::Date, EN_CHANGE) => {
            let text = window_text(ctl).trim().to_string();
            if geo::valid_date(&text) && text != known {
                remember(&text);
                send(Event::Value { id, value: text });
            }
        }
        (Class::Time, EN_CHANGE) => {
            if let Some(time) = geo::normal_time(&window_text(ctl)).filter(|t| *t != known) {
                remember(&time);
                send(Event::Value { id, value: time });
            }
        }
        (Class::Date, EN_KILLFOCUS) => {
            if !geo::valid_date(window_text(ctl).trim()) {
                set_text(ctl, &known);
            }
        }
        (Class::Time, EN_KILLFOCUS) => {
            if geo::normal_time(&window_text(ctl)).is_none() {
                set_text(ctl, &known);
            }
        }
        (Class::Combo, CBN_SELCHANGE) => {
            let index = SendMessageW(ctl, CB_GETCURSEL, 0, 0);
            if index >= 0 {
                remember(&index.to_string());
                send(Event::Segment {
                    id,
                    index: index as usize,
                });
            }
        }
        (Class::Check, BN_CLICKED) => {
            let value = SendMessageW(ctl, BM_GETCHECK, 0, 0) as u32 == BST_CHECKED;
            remember(&value.to_string());
            send(Event::Toggle { id, value });
        }
        _ => {}
    }
}

unsafe fn ctl_color(w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let ink = with_ui(|ui| {
        ui.controls
            .iter()
            .find(|c| c.hwnd == l as HWND || IsChild(c.hwnd, l as HWND) != 0)
            .map(|c| (c.ink, ui.app))
    })
    .flatten()?;
    let pc = Paint::new(ink.1, 96);
    let bg = pc.ink(ink.0);
    let dc = w as HDC;
    SetTextColor(dc, ui::colorref(pc.p.text));
    SetBkColor(dc, ui::colorref(bg));
    Some(ui::brush(bg) as LRESULT)
}

/// Mouse and keyboard on the main window's bars, the column frames and views, and dialogs.
unsafe fn pointer(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    match m {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let (x, y) = (lo(l), hi(l));
            let found = with_ui(|ui| {
                let (index, view) = locate(ui, h)?;
                let s = dpi_of(ui.hwnd) as f32 / 96.0;
                let pane = &ui.panes[index];
                let (lx, ly) = (x as f32 / s, y as f32 / s + if view { pane.scroll } else { 0.0 });
                if view && pane.body.height > pane.body_h + 0.5 && lx >= pane.w - 12.0 {
                    ui.press = Some(Press { hwnd: h, hit: Hit::Button(String::new()), index: usize::MAX, x: x as f32, y: y as f32, dragging: false, thumb: Some(pane.scroll) });
                    return Some(None);
                }
                let display = if view { &pane.body } else { &pane.fixed };
                let i = geo::hit_at(&display.hits, lx, ly)?;
                let area = display.hits[i].clone();
                if !area.enabled {
                    return Some(None);
                }
                if m == WM_LBUTTONDBLCLK && matches!(area.hit, Hit::Row { .. } | Hit::WallCard { .. }) {
                    ui.press = None;
                    return Some(geo::click_event(&area.hit, lx, ly, true));
                }
                ui.press = Some(Press { hwnd: h, hit: area.hit, index: i, x: lx, y: ly, dragging: false, thumb: None });
                Some(None)
            })
            .flatten();
            if with_ui(|ui| locate(ui, h).is_some_and(|(_, view)| view)).unwrap_or(false) && GetFocus() != h {
                SetFocus(h);
            }
            match found {
                Some(Some(event)) => activate(event),
                Some(None) => {
                    SetCapture(h);
                }
                None => {}
            }
            Some(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = (lo(l), hi(l));
            enum Next {
                Nothing,
                Relayout,
                Place,
                Hover(bool),
            }
            let next = with_ui(|ui| {
                let s = dpi_of(ui.hwnd) as f32 / 96.0;
                let (index, view) = locate(ui, h)?;
                if let Some(press) = ui.press.as_mut().filter(|p| p.hwnd == h) {
                    if let Some(start) = press.thumb {
                        let pane = &mut ui.panes[index];
                        let max = (pane.body.height - pane.body_h).max(0.0);
                        let thumb = (pane.body_h * pane.body_h / pane.body.height).max(24.0);
                        let track = (pane.body_h - thumb).max(1.0);
                        pane.scroll = (start + (y as f32 - press.y) / s * max / track).clamp(0.0, max);
                        return Some(Next::Place);
                    }
                    if !press.hit.draggable() {
                        return Some(Next::Nothing);
                    }
                    let scroll = if view { ui.panes[index].scroll } else { 0.0 };
                    let (dx, dy) = (x as f32 / s - press.x, y as f32 / s + scroll - press.y);
                    if !press.dragging && dx.hypot(dy) < geo::DRAG_START {
                        return Some(Next::Nothing);
                    }
                    press.dragging = true;
                    let (block, item) = match &press.hit {
                        Hit::CalItem { id, item, .. } => (id.clone(), item.clone()),
                        Hit::WallCard { id, card, .. } => (id.clone(), card.clone()),
                        _ => return Some(Next::Nothing),
                    };
                    ui.drag = Some(DragPreview { block, item, dx, dy });
                    return Some(Next::Relayout);
                }
                let pane = &ui.panes[index];
                let (lx, ly) = (x as f32 / s, y as f32 / s + if view { pane.scroll } else { 0.0 });
                let display = if view { &pane.body } else { &pane.fixed };
                let hit = geo::hit_at(&display.hits, lx, ly);
                let new = hit.map(|i| (h, i));
                let changed = ui.hover != new;
                if changed {
                    // Tooltip of an icon button: under it, after the pointer settles on it.
                    let tip = hit.map(|i| display.hits[i].clone()).filter(|a| !a.tip.is_empty());
                    show_tip(ui, h, tip.as_ref(), if view { pane.scroll } else { 0.0 }, s);
                    if let Some((old, _)) = ui.hover {
                        InvalidateRect(old, null(), 0);
                    }
                    ui.hover = new;
                }
                Some(Next::Hover(changed))
            })
            .flatten();
            match next {
                Some(Next::Relayout) => relayout(),
                Some(Next::Place) => {
                    with_ui(|ui| {
                        place_controls(ui);
                        InvalidateRect(h, null(), 0);
                    });
                }
                Some(Next::Hover(true)) => {
                    InvalidateRect(h, null(), 0);
                    let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                    TrackMouseEvent(&mut track);
                }
                _ => {}
            }
            None
        }
        WM_LBUTTONUP => {
            let (x, y) = (lo(l), hi(l));
            let event = with_ui(|ui| {
                let press = ui.press.take().filter(|p| p.hwnd == h)?;
                let s = dpi_of(ui.hwnd) as f32 / 96.0;
                let (index, view) = locate(ui, h)?;
                let pane = &ui.panes[index];
                let (lx, ly) = (x as f32 / s, y as f32 / s + if view { pane.scroll } else { 0.0 });
                if press.thumb.is_some() {
                    return None;
                }
                if press.dragging {
                    ui.drag = None;
                    return Some(geo::drag_event(&press.hit, lx - press.x, ly - press.y).ok_or(()));
                }
                let display = if view { &pane.body } else { &pane.fixed };
                let same = geo::hit_at(&display.hits, lx, ly).is_some_and(|i| i == press.index && display.hits[i].hit == press.hit);
                same.then(|| geo::click_event(&press.hit, lx, ly, false).ok_or(()))
            })
            .flatten();
            ReleaseCapture();
            match event {
                Some(Ok(event)) => activate(event),
                Some(Err(())) => relayout(),
                None => {}
            }
            Some(0)
        }
        WM_CAPTURECHANGED => {
            let cancelled = with_ui(|ui| {
                if ui.press.as_ref().is_some_and(|p| p.hwnd == h && l as HWND != h) {
                    let dragging = ui.press.take().is_some_and(|p| p.dragging);
                    ui.drag = None;
                    dragging
                } else {
                    false
                }
            })
            .unwrap_or(false);
            if cancelled {
                relayout();
            }
            Some(0)
        }
        0x02A3 /* WM_MOUSELEAVE */ => {
            with_ui(|ui| {
                if ui.hover.is_some_and(|(w, _)| w == h) {
                    ui.hover = None;
                    show_tip(ui, h, None, 0.0, 1.0);
                }
            });
            InvalidateRect(h, null(), 0);
            None
        }
        WM_SETCURSOR if (l & 0xffff) as u32 == HTCLIENT => {
            let hand = with_ui(|ui| {
                ui.hover.filter(|(w, _)| *w == h).and_then(|(_, i)| {
                    let (index, view) = locate(ui, h)?;
                    let pane = &ui.panes[index];
                    let display = if view { &pane.body } else { &pane.fixed };
                    display.hits.get(i).map(|a| a.enabled && !matches!(a.hit, Hit::CalGrid { .. } | Hit::CalSlot { .. }))
                })
            })
            .flatten()
            .unwrap_or(false);
            SetCursor(LoadCursorW(null_mut(), if hand { IDC_HAND } else { IDC_ARROW }));
            Some(1)
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let delta = hi(w as isize) as f32;
            let mut pt = POINT { x: lo(l), y: hi(l) };
            ScreenToClient(h, &mut pt);
            let horizontal = m == WM_MOUSEHWHEEL || GetKeyState(i32::from(VK_SHIFT)) < 0;
            let what = with_ui(|ui| {
                let (index, view) = locate(ui, h)?;
                if !view {
                    return None;
                }
                let s = dpi_of(ui.hwnd) as f32 / 96.0;
                let pane = &mut ui.panes[index];
                let (lx, ly) = (pt.x as f32 / s, pt.y as f32 / s + pane.scroll);
                let step = -delta / 120.0 * 56.0 * if m == WM_MOUSEHWHEEL { -1.0 } else { 1.0 };
                if let Some(scroller) = pane.body.scrollers.iter().find(|sc| sc.r.contains(lx, ly)).cloned() {
                    let (mut ox, mut oy) = scroller.offset;
                    if horizontal && scroller.max.0 > 0.0 {
                        ox = (ox + step).clamp(0.0, scroller.max.0);
                    } else {
                        oy = (oy + step).clamp(0.0, scroller.max.1);
                    }
                    if (ox, oy) != scroller.offset {
                        ui.offsets.insert(scroller.id, (ox, oy));
                        return Some(true);
                    }
                    if scroller.max.1 > 0.0 && !horizontal {
                        return Some(false);
                    }
                }
                let max = (pane.body.height - pane.body_h).max(0.0);
                let next = (pane.scroll + step).clamp(0.0, max);
                if next != pane.scroll {
                    pane.scroll = next;
                    place_controls(ui);
                    InvalidateRect(h, null(), 0);
                }
                Some(false)
            })
            .flatten();
            if what == Some(true) {
                relayout();
            }
            Some(0)
        }
        WM_KEYDOWN => {
            let vk = w as u16;
            enum Key {
                Send(Event),
                Scroll,
                Pass,
            }
            let key = with_ui(|ui| {
                let (index, view) = locate(ui, h)?;
                if !view {
                    return None;
                }
                let pane = &mut ui.panes[index];
                let list = pane.body.lists.iter().find(|l| l.selected.is_some()).or(pane.body.lists.first()).cloned();
                let max = (pane.body.height - pane.body_h).max(0.0);
                let page = (pane.body_h - 40.0).max(40.0);
                Some(match vk {
                    VK_UP | VK_DOWN => match &list {
                        Some(list) => match geo::list_step(list.rows.len(), list.selected, vk == VK_DOWN) {
                            Some(next) => {
                                pane.reveal = true;
                                Key::Send(Event::Select { list: list.id.clone(), id: list.rows[next].0.clone() })
                            }
                            None => Key::Pass,
                        },
                        None => Key::Send(Event::Key(if vk == VK_UP { "Up" } else { "Down" }.into())),
                    },
                    VK_RETURN => match list.as_ref().and_then(|l| l.selected.map(|s| (l.id.clone(), l.rows[s].0.clone()))) {
                        Some((list, id)) => Key::Send(Event::Activate { list, id }),
                        None => Key::Send(Event::Key("Enter".into())),
                    },
                    VK_PRIOR | VK_NEXT | VK_HOME | VK_END => {
                        pane.scroll = match vk {
                            VK_PRIOR => pane.scroll - page,
                            VK_NEXT => pane.scroll + page,
                            VK_HOME => 0.0,
                            _ => max,
                        }
                        .clamp(0.0, max);
                        Key::Scroll
                    }
                    VK_DELETE => Key::Send(Event::Key("Delete".into())),
                    VK_BACK => Key::Send(Event::Key("Backspace".into())),
                    VK_LEFT => Key::Send(Event::Key("Left".into())),
                    VK_RIGHT => Key::Send(Event::Key("Right".into())),
                    _ => Key::Pass,
                })
            })
            .flatten();
            match key {
                Some(Key::Send(event)) => {
                    send(event);
                    Some(0)
                }
                Some(Key::Scroll) => {
                    with_ui(|ui| place_controls(ui));
                    InvalidateRect(h, null(), 0);
                    Some(0)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

unsafe fn show_tip(ui: &mut Ui, h: HWND, area: Option<&geo::HitArea>, scroll: f32, s: f32) {
    if ui.tooltip.is_null() {
        return;
    }
    let mut info = TTTOOLINFOW {
        cbSize: size_of::<TTTOOLINFOW>() as u32,
        uFlags: TTF_TRACK | TTF_ABSOLUTE,
        hwnd: ui.hwnd,
        uId: 1,
        ..Default::default()
    };
    match area {
        Some(area) => {
            ui.tip = wide(&area.tip);
            info.lpszText = ui.tip.as_mut_ptr();
            SendMessageW(
                ui.tooltip,
                TTM_UPDATETIPTEXTW,
                0,
                &info as *const _ as LPARAM,
            );
            let mut pt = POINT {
                x: (area.r.x * s) as i32,
                y: ((area.r.bottom() - scroll) * s) as i32 + 4,
            };
            ClientToScreen(h, &mut pt);
            SendMessageW(
                ui.tooltip,
                TTM_TRACKPOSITION,
                0,
                ((pt.y as u32 as usize) << 16 | (pt.x as u16 as usize)) as LPARAM,
            );
            SendMessageW(
                ui.tooltip,
                TTM_TRACKACTIVATE,
                1,
                &info as *const _ as LPARAM,
            );
        }
        None => {
            SendMessageW(
                ui.tooltip,
                TTM_TRACKACTIVATE,
                0,
                &info as *const _ as LPARAM,
            );
        }
    }
}

unsafe extern "system" fn area_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            paint(h);
            return 0;
        }
        WM_COMMAND if l != 0 => {
            control_command(w, l);
            return 0;
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
            if let Some(brush) = ctl_color(w, l) {
                return brush;
            }
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            InvalidateRect(h, null(), 0);
            return 0;
        }
        WM_NCHITTEST => {
            // A dialog moves by its title row (outside its close box).
            let r = DefWindowProcW(h, m, w, l);
            let drag = with_ui(|ui| {
                let (index, view) = locate(ui, h)?;
                if index < DIALOG || view {
                    return None;
                }
                let mut pt = POINT { x: lo(l), y: hi(l) };
                ScreenToClient(h, &mut pt);
                let s = dpi_of(ui.hwnd) as f32 / 96.0;
                let (x, y) = (pt.x as f32 / s, pt.y as f32 / s);
                let pane = &ui.panes[index];
                Some(y < pane.body_top && geo::hit_at(&pane.fixed.hits, x, y).is_none())
            })
            .flatten()
            .unwrap_or(false);
            return if drag && r == HTCLIENT as LRESULT {
                HTCAPTION as LRESULT
            } else {
                r
            };
        }
        WM_CLOSE => {
            // A dialog's close (Alt+F4 on the popup) cancels it.
            let id = with_ui(|ui| {
                locate(ui, h)
                    .filter(|(i, v)| *i >= DIALOG && !v)
                    .map(|(i, _)| ui.panes[i].dialog_id.clone())
            })
            .flatten();
            if let Some(id) = id {
                activate(Event::Click(format!("{id}:cancel")));
                return 0;
            }
        }
        WM_DROPFILES => {
            let target = main_hwnd();
            return SendMessageW(target, m, w, l);
        }
        WM_APP_RENDER_FOCUS => {
            focus_new_dialog();
            return 0;
        }
        _ => {}
    }
    if let Some(r) = pointer(h, m, w, l) {
        return r;
    }
    DefWindowProcW(h, m, w, l)
}

const WM_APP_RENDER_FOCUS: u32 = WM_APP_RENDER + 1;

unsafe extern "system" fn main_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_ERASEBKGND {
        return 1;
    }
    if let Some(r) = crate::title_bar::handle(h, m, w, l) {
        return r;
    }
    if matches!(
        m,
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN
    ) {
        if let Some(brush) = ctl_color(w, l) {
            return brush;
        }
    }
    if m != WM_SETTINGCHANGE {
        if let Some(r) = crate::theme::handle(h, m, w, l) {
            return r;
        }
    }
    match m {
        WM_PAINT => {
            paint(h);
            0
        }
        WM_SIZE => {
            ui::snackbar::hide();
            if w != SIZE_MINIMIZED as usize {
                relayout();
            }
            0
        }
        WM_MOVE => {
            ui::snackbar::hide();
            0
        }
        WM_GETMINMAXINFO => {
            let info = &mut *(l as *mut MINMAXINFO);
            let d = dpi_of(h);
            info.ptMinTrackSize = POINT {
                x: 720 * d / 96,
                y: 480 * d / 96,
            };
            0
        }
        WM_DPICHANGED => {
            let r = &*(l as *const RECT);
            MEASURES.with(|m| m.borrow_mut().clear());
            with_ui(|ui| ui.icons.clear());
            SetWindowPos(
                h,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            // New fonts for the native controls.
            with_ui(|ui| {
                let dpi = dpi_of(h);
                for c in &ui.controls {
                    let size = if c.ink == Ink::Field && !c.submit {
                        13
                    } else {
                        14
                    };
                    let font = hfont(
                        Font {
                            mono: c.mono,
                            ..Font::new(if c.mono { 13 } else { size }, 400)
                        },
                        dpi,
                    );
                    SendMessageW(c.hwnd, WM_SETFONT, font as WPARAM, 1);
                }
                relayout_in(ui);
            });
            0
        }
        WM_SETTINGCHANGE => {
            crate::theme::handle(h, m, w, l);
            with_ui(|ui| invalidate_all(ui));
            DefWindowProcW(h, m, w, l)
        }
        WM_TIMER if w == POLL_TIMER => {
            poll();
            0
        }
        WM_APP_RENDER => {
            render();
            0
        }
        WM_COMMAND => {
            if l == 0 {
                menu_command((w & 0xffff) as u16);
            } else {
                control_command(w, l);
            }
            0
        }
        WM_DROPFILES => {
            let drop = w as HDROP;
            let count = DragQueryFileW(drop, u32::MAX, null_mut(), 0);
            let mut paths = Vec::new();
            for index in 0..count {
                let length = DragQueryFileW(drop, index, null_mut(), 0);
                let mut buffer = vec![0u16; length as usize + 1];
                let copied = DragQueryFileW(drop, index, buffer.as_mut_ptr(), buffer.len() as u32);
                if copied == length && copied != 0 {
                    paths.push(PathBuf::from(OsString::from_wide(
                        &buffer[..copied as usize],
                    )));
                }
            }
            DragFinish(drop);
            if !paths.is_empty() {
                send(Event::Dropped(paths));
            }
            0
        }
        WM_ACTIVATE => {
            if (w & 0xffff) as u32 == WA_INACTIVE {
                let focus = GetFocus();
                with_ui(|ui| {
                    if !focus.is_null() && IsChild(h, focus) != 0 {
                        ui.last_focus = focus;
                    }
                });
            } else {
                let target = with_ui(|ui| {
                    if IsWindow(ui.last_focus) != 0 && IsWindowVisible(ui.last_focus) != 0 {
                        ui.last_focus
                    } else {
                        default_focus(ui)
                    }
                })
                .unwrap_or(null_mut());
                if !target.is_null() {
                    SetFocus(target);
                    return 0;
                }
            }
            DefWindowProcW(h, m, w, l)
        }
        WM_CLOSE => {
            if with_ui(|ui| ui.closing).unwrap_or(true) {
                DestroyWindow(h);
            } else {
                leave(After::Close);
            }
            0
        }
        WM_DESTROY => {
            KillTimer(h, POLL_TIMER);
            PostQuitMessage(0);
            0
        }
        _ => pointer(h, m, w, l).unwrap_or_else(|| DefWindowProcW(h, m, w, l)),
    }
}

/// The list column's view, else the sidebar's, else the detail's.
fn default_focus(ui: &Ui) -> HWND {
    for i in [2, 1, 3] {
        let p = &ui.panes[i];
        if !p.view.is_null() && unsafe { IsWindowVisible(p.hwnd) } != 0 && !p.body.lists.is_empty()
        {
            return p.view;
        }
    }
    ui.panes[3].view
}

/// Wheel messages go to the pane under the pointer (multi-line fields there keep their own scrolling).
unsafe fn route_wheel(m: &mut MSG) {
    let pt = POINT {
        x: lo(m.lParam),
        y: hi(m.lParam),
    };
    let target = WindowFromPoint(pt);
    let routed = with_ui(|ui| {
        let mut h = target;
        for _ in 0..4 {
            if h.is_null() {
                return None;
            }
            if ui
                .controls
                .iter()
                .any(|c| c.hwnd == h && c.class == Class::Multi)
            {
                return Some(h);
            }
            if let Some((index, view)) = locate(ui, h) {
                let pane = &ui.panes[index];
                return Some(if view || pane.view.is_null() {
                    h
                } else {
                    pane.view
                });
            }
            h = GetParent(h);
        }
        None
    })
    .flatten();
    if let Some(h) = routed {
        m.hwnd = h;
    }
}

/// Runs a pane app in its own window until it closes.
pub fn run(app: Box<dyn PaneApp>) {
    unsafe {
        let com = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let appearance = load_appearance();
        crate::theme::init();
        if appearance.is_some() {
            crate::theme::set_preference(appearance);
        }
        let name = app.app_id();
        let instance = GetModuleHandleW(null());
        let (small_png, big_png, _) = icon_pngs(name);
        let dpi = GetDpiForSystem().max(96) as i32;
        let load = |size: i32, png: &[u8]| {
            #[allow(clippy::manual_dangling_ptr)] // MAKEINTRESOURCE(1)
            let resource = LoadImageW(
                instance,
                1usize as *const u16,
                IMAGE_ICON,
                size,
                size,
                LR_DEFAULTCOLOR,
            ) as HICON;
            if resource.is_null() {
                CreateIconFromResourceEx(
                    png.as_ptr(),
                    png.len() as u32,
                    1,
                    0x0003_0000,
                    size,
                    size,
                    LR_DEFAULTCOLOR,
                )
            } else {
                resource
            }
        };
        let big = load(32 * dpi / 96, big_png);
        let small = load(16 * dpi / 96, small_png);
        let class = wide(&format!("OFF42.{name}.Pane"));
        let cursor = LoadCursorW(null_mut(), IDC_ARROW);
        RegisterClassW(&WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(main_proc),
            hInstance: instance,
            hCursor: cursor,
            hIcon: big,
            lpszClassName: class.as_ptr(),
            ..zeroed()
        });
        let area = wide(AREA_CLASS);
        RegisterClassW(&WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(area_proc),
            hInstance: instance,
            hCursor: cursor,
            lpszClassName: area.as_ptr(),
            ..zeroed()
        });
        let dialog = wide(DIALOG_CLASS);
        RegisterClassW(&WNDCLASSW {
            style: CS_DBLCLKS | CS_DROPSHADOW,
            lpfnWndProc: Some(area_proc),
            hInstance: instance,
            hCursor: cursor,
            lpszClassName: dialog.as_ptr(),
            ..zeroed()
        });
        APP.with(|a| *a.borrow_mut() = Some(app));
        let h = CreateWindowExW(
            0,
            class.as_ptr(),
            wide(name).as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1280 * dpi / 96,
            820 * dpi / 96,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if h.is_null() {
            return;
        }
        SendMessageW(h, WM_SETICON, ICON_BIG as usize, big as LPARAM);
        SendMessageW(h, WM_SETICON, ICON_SMALL as usize, small as LPARAM);
        crate::theme::frame(h);
        let tooltip = CreateWindowExW(
            WS_EX_TOPMOST,
            TOOLTIPS_CLASSW,
            null(),
            WS_POPUP | TTS_NOPREFIX | TTS_ALWAYSTIP,
            0,
            0,
            0,
            0,
            h,
            null_mut(),
            instance,
            null(),
        );
        let mut panes: Vec<PaneWin> = (0..6).map(|_| PaneWin::default()).collect();
        panes[MAIN].hwnd = h;
        for pane in panes.iter_mut().take(4).skip(1) {
            pane.hwnd = create_area(h, AREA_CLASS);
            pane.view = create_area(pane.hwnd, AREA_CLASS);
        }
        UI.with(|u| {
            *u.borrow_mut() = Some(Ui {
                app: name,
                hwnd: h,
                screen: Screen::default(),
                menu: null_mut(),
                menus: vec![Menu {
                    title: "\u{0}".into(),
                    items: Vec::new(),
                }],
                commands: Vec::new(),
                shortcuts: Vec::new(),
                frame: FrameGeo::default(),
                panes,
                controls: Vec::new(),
                offsets: HashMap::new(),
                hover: None,
                press: None,
                drag: None,
                confirm: None,
                appearance,
                icons: HashMap::new(),
                tooltip,
                tip: vec![0],
                closing: false,
                last_focus: null_mut(),
            })
        });
        if !tooltip.is_null() {
            let mut tip = [0u16];
            let info = TTTOOLINFOW {
                cbSize: size_of::<TTTOOLINFOW>() as u32,
                uFlags: TTF_TRACK | TTF_ABSOLUTE,
                hwnd: h,
                uId: 1,
                lpszText: tip.as_mut_ptr(),
                ..Default::default()
            };
            SendMessageW(tooltip, TTM_ADDTOOLW, 0, &info as *const _ as LPARAM);
        }
        render();
        ShowWindow(h, SW_SHOW);
        UpdateWindow(h);
        DragAcceptFiles(h, 1);
        let interval = with_app(|a| a.poll_interval_ms()).unwrap_or(250).max(16);
        SetTimer(h, POLL_TIMER, interval, None);
        // Files or links on the command line (an .eml, .ics, .vcf, .md or a join link).
        let files: Vec<String> = crate::localization::launch_arguments(std::env::args_os().skip(1))
            .map(|a| {
                a.files
                    .iter()
                    .map(|f| f.to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        if !files.is_empty() {
            let effects = with_app(|a| a.open_args(&files)).unwrap_or_default();
            pump(move || effects);
        }
        if let Some(target) = with_ui(|ui| default_focus(ui)) {
            SetFocus(target);
        }
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if (msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN) && pre_key(&msg) {
                continue;
            }
            if msg.message == WM_MOUSEWHEEL || msg.message == WM_MOUSEHWHEEL {
                route_wheel(&mut msg);
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        UI.with(|u| {
            if let Some(ui) = u.borrow_mut().take() {
                if !ui.menu.is_null() {
                    DestroyMenu(ui.menu);
                }
            }
        });
        APP.with(|a| a.borrow_mut().take());
        if com {
            CoUninitialize();
        }
    }
}
