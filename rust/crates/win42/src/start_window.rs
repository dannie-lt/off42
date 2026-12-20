//! The native start window and the separate templates window (see `start_layout.rs` for their geometry). Every
//! clickable part is an owner-drawn `BUTTON`, so Tab, Space/Enter, focus cues and accessible names stay native; the
//! search field is an `EDIT`. Both are modal: `show` (at launch) and `templates` (New from Template…, from the start
//! window or a document window) return what was chosen and the host applies it.
use super::{draw_app_mark, msg, pick_folder, with_app};
use crate::chrome::{self as ui, scale, Icon, Rgb};
use crate::start_layout::{self as geo, Frame, Item, Model};
use crate::wide;
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use suite42_app::start::{self, words, RecentRow, StartAction, StartTab, TemplateCard, TemplateFilter};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::{SetScrollInfo, BST_CHECKED, NMHDR, CDDS_PREPAINT, CDIS_FOCUS, CDIS_SELECTED, CDRF_DODEFAULT, CDRF_SKIPDEFAULT, DRAWITEMSTRUCT, NMCUSTOMDRAW, NM_CUSTOMDRAW, ODS_FOCUS, ODS_SELECTED, ODT_STATIC},
        HiDpi::{GetDpiForSystem, GetDpiForWindow},
        Input::KeyboardAndMouse::{EnableWindow, GetFocus, GetKeyState, SetFocus, VK_CONTROL, VK_ESCAPE, VK_SHIFT},
        WindowsAndMessaging::*,
    },
};

/// What the start window asks the host to do.
pub(crate) enum Outcome {
    Blank,
    Template(String),
    /// Open this file (Open…, Open Folder…, a recent row).
    Path(PathBuf),
    /// The window was closed (or the app restarts in another language).
    Exit,
}

const FIRST_ID: usize = 1000;
const SEARCH_ID: usize = 999;
/// The "Version …" line: an owner-drawn `STATIC`, so screen readers and UI automation read it.
const VERSION_ID: usize = 998;
const EM_SETCUEBANNER: u32 = 0x1501;
/// Polls an app that works its cards out in the background (`App::templates_pending`).
const PENDING_TIMER: usize = 7;

struct Preview {
    width: i32,
    height: i32,
    bgra: Vec<u8>,
}

struct Start {
    hwnd: HWND,
    pane: HWND,
    search: HWND,
    version: HWND,
    app: &'static str,
    actions: Vec<StartAction>,
    /// `Recent`: the start window; `New`: the templates window.
    tab: StartTab,
    scroll: i32,
    filters: Vec<TemplateFilter>,
    cards: Vec<TemplateCard>,
    note: Option<String>,
    recent: Vec<PathBuf>,
    pinned: Vec<PathBuf>,
    rows: Vec<(RecentRow, bool)>,
    query: String,
    frame: Frame,
    controls: Vec<(HWND, Item)>,
    previews: HashMap<String, Option<Preview>>,
    outcome: Option<Outcome>,
}

// The windows on screen, the active one last: the templates window opens over the start window.
thread_local! { static START: RefCell<Vec<Start>> = const { RefCell::new(Vec::new()) }; }

/// Runs `f` on the active window's state unless it is already borrowed (a message sent while the state is in use).
fn with<T>(f: impl FnOnce(&mut Start) -> T) -> Option<T> {
    START.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.last_mut().map(f)))
}

/// Whether `h` is the active window or its pane (the start window under the templates window waits).
fn active(h: HWND) -> bool {
    with(|s| s.hwnd == h || s.pane == h).unwrap_or(false)
}

fn tr(source: &str) -> String {
    crate::localization::text(source)
}

/// The start window's left column: the kit's chrome colour.
fn side_colour() -> Rgb {
    ui::palette().background
}

/// The start window's right pane: the kit's content background.
fn surface_colour() -> Rgb {
    ui::content_background(crate::theme::is_dark())
}

/// Shows the start window and waits for a choice.
pub(crate) unsafe fn show() -> Outcome {
    run(StartTab::Recent, null_mut())
}

/// Shows the templates window over `owner` (the start window or a document window) and waits for a choice:
/// a template, the blank document, or `Exit` when it was closed.
pub(crate) unsafe fn templates(owner: HWND) -> Outcome {
    run(StartTab::New, owner)
}

/// Whether the app offers New from Template… (as on Linux and the Mac).
pub(crate) fn has_templates() -> bool {
    with_app(|a| a.supports_new() && (a.templates_pending() || !a.templates().is_empty()))
}

unsafe fn run(tab: StartTab, owner: HWND) -> Outcome {
    let instance = GetModuleHandleW(null());
    let class = wide("Suite42Start");
    let pane_class = wide("Suite42StartPane");
    let cursor = LoadCursorW(null_mut(), IDC_ARROW);
    // Registration fails harmlessly when the window is shown again after an error.
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, hCursor: cursor, lpszClassName: class.as_ptr(), ..zeroed() });
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(pane_proc), hInstance: instance, hCursor: cursor, lpszClassName: pane_class.as_ptr(), ..zeroed() });
    let (app, layout, open_folder) = with_app(|a| (a.name(), a.start_layout(), a.start_open_folder()));
    let start_window = tab == StartTab::Recent;
    let recent = if start_window { crate::recents::load(app) } else { Vec::new() };
    let pinned = if start_window { crate::recents::load_pinned(app) } else { Vec::new() };
    let actions = start::start_actions(app, layout, has_templates(), open_folder);
    let dpi = GetDpiForSystem().max(96) as i32;
    let (w, h) = if start_window { (scale(dpi, 940), scale(dpi, 640)) } else { (scale(dpi, 860), scale(dpi, 620)) };
    let mut work: RECT = zeroed();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut RECT as *mut _, 0);
    let x = work.left + ((work.right - work.left - w) / 2).max(0);
    let y = work.top + ((work.bottom - work.top - h) / 2).max(0);
    let title = wide(&if start_window { tr(start::app_title(app)) } else { tr(words::TEMPLATES) });
    let hwnd = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, x, y, w, h, owner, null_mut(), instance, null());
    if hwnd.is_null() {
        return Outcome::Exit;
    }
    crate::theme::frame(hwnd);
    // The suite's single-row caption, as in the editors (no menus here).
    crate::title_bar::attach(hwnd, null_mut(), crate::title_bar::Options { icon: !start_window, background: surface_colour });
    // WS_EX_CONTROLPARENT: Tab moves through the pane's cards and rows as if they were the window's own.
    let pane = CreateWindowExW(WS_EX_CONTROLPARENT, pane_class.as_ptr(), null(), WS_CHILD | WS_VISIBLE | WS_VSCROLL | WS_CLIPCHILDREN, 0, 0, 0, 0, hwnd, null_mut(), instance, null());
    let search = CreateWindowExW(WS_EX_CLIENTEDGE, wide("EDIT").as_ptr(), null(), WS_CHILD | WS_TABSTOP | ES_AUTOHSCROLL as u32, 0, 0, 0, 0, hwnd, SEARCH_ID as HMENU, instance, null());
    let version = if start_window {
        CreateWindowExW(0, wide("STATIC").as_ptr(), wide(&start::version_line(tr)).as_ptr(), WS_CHILD | WS_VISIBLE | windows_sys::Win32::System::SystemServices::SS_OWNERDRAW, 0, 0, 0, 0, hwnd, VERSION_ID as HMENU, instance, null())
    } else {
        null_mut()
    };
    let cue = wide(&tr(words::SEARCH));
    SendMessageW(search, EM_SETCUEBANNER, 1, cue.as_ptr() as isize);
    crate::theme::chrome(&[search, pane]);
    START.with(|s| {
        s.borrow_mut().push(Start {
            hwnd,
            pane,
            search,
            version,
            app,
            actions,
            tab,
            scroll: 0,
            filters: Vec::new(),
            cards: Vec::new(),
            note: None,
            recent,
            pinned,
            rows: Vec::new(),
            query: String::new(),
            frame: Frame::default(),
            controls: Vec::new(),
            previews: HashMap::new(),
            outcome: None,
        })
    });
    reload();
    rebuild(None);
    if !owner.is_null() {
        EnableWindow(owner, 0);
    }
    ShowWindow(hwnd, SW_SHOW);
    SetForegroundWindow(hwnd);
    let first = with(|s| s.controls.first().map(|c| c.0)).flatten();
    if let Some(first) = first {
        SetFocus(first);
    }
    let mut m: MSG = zeroed();
    loop {
        if with(|s| s.outcome.is_some()).unwrap_or(true) {
            break;
        }
        let got = GetMessageW(&mut m, null_mut(), 0, 0);
        if got <= 0 {
            if got == 0 {
                PostQuitMessage(m.wParam as i32);
            }
            break;
        }
        if m.message == WM_KEYDOWN && IsWindow(hwnd) != 0 {
            let control = GetKeyState(VK_CONTROL as i32) < 0;
            let shift = GetKeyState(VK_SHIFT as i32) < 0;
            let has = |action: StartAction| with(|s| s.actions.contains(&action)).unwrap_or(false);
            let item = match m.wParam as u16 {
                k if k == u16::from(b'N') && control && shift && start_window && has(StartAction::FromTemplate) => Some(Item::FromTemplate),
                k if k == u16::from(b'N') && control && !shift && start_window && has(StartAction::New) => Some(Item::New),
                k if k == u16::from(b'O') && control && start_window => Some(Item::Open),
                k if k == VK_ESCAPE && !start_window => {
                    finish(Outcome::Exit);
                    continue;
                }
                _ => None,
            };
            if let Some(item) = item {
                activate(item);
                continue;
            }
        }
        if IsWindow(hwnd) != 0 && IsDialogMessageW(hwnd, &m) != 0 {
            continue;
        }
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    let outcome = START.with(|s| s.borrow_mut().pop()).and_then(|s| s.outcome).unwrap_or(Outcome::Exit);
    if !owner.is_null() {
        EnableWindow(owner, 1);
        SetForegroundWindow(owner);
    }
    if IsWindow(hwnd) != 0 {
        DestroyWindow(hwnd);
    }
    if !owner.is_null() {
        RedrawWindow(owner, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN);
    }
    outcome
}

/// Asks the app for its filters, cards, note and the matching recent rows.
unsafe fn reload() {
    let Some((tab, recent, pinned, query)) = with(|s| (s.tab, s.recent.clone(), s.pinned.clone(), s.query.clone())) else { return };
    let (filters, cards, note, pending) = if tab == StartTab::New {
        with_app(|a| {
            let pending = a.templates_pending();
            let note = if pending { Some(tr("Preparing preview…")) } else { a.template_note() };
            (a.template_filters(), a.templates(), note, pending)
        })
    } else {
        (Vec::new(), Vec::new(), None, false)
    };
    if let Some(hwnd) = with(|s| s.hwnd) {
        if pending {
            SetTimer(hwnd, PENDING_TIMER, 120, None);
        } else {
            KillTimer(hwnd, PENDING_TIMER);
        }
    }
    let rows = if tab == StartTab::Recent { start::pinned_rows(&recent, &pinned, &query) } else { Vec::new() };
    with(|s| {
        s.filters = filters;
        s.cards = cards;
        s.note = note;
        s.rows = rows;
    });
}

unsafe fn dpi(hwnd: HWND) -> i32 {
    (GetDpiForWindow(hwnd) as i32).max(96)
}

/// Text width in logical pixels.
unsafe fn measure(hwnd: HWND, text: &str, bold: bool) -> i32 {
    let d = dpi(hwnd);
    let font = ui::font(scale(d, if bold { 15 } else { 13 }), if bold { 600 } else { 400 });
    ui::measure(hwnd, font, text).cx * 96 / d
}

unsafe fn compute(hwnd: HWND) -> Option<Frame> {
    let (model, scroll) = with(|s| {
        (
            Model { actions: s.actions.clone(), tab: s.tab, filters: s.filters.clone(), templates: s.cards.len(), rows: s.rows.len(), note: s.note.is_some() },
            s.scroll,
        )
    })?;
    let mut client: RECT = zeroed();
    GetClientRect(hwnd, &mut client);
    let d = dpi(hwnd);
    // Everything sits under the title row.
    let (w, h) = (client.right * 96 / d, (client.bottom - crate::title_bar::height(hwnd)) * 96 / d);
    let frame = geo::layout(&model, w, h, scroll, &|t, b| measure(hwnd, t, b));
    Some(frame)
}

/// Accessible name (window text) of a control.
fn label(s: &Start, item: &Item) -> String {
    match item {
        Item::New => tr(start::action_title(s.app, StartAction::New)),
        Item::FromTemplate => tr(words::FROM_TEMPLATE),
        Item::Open => tr(start::action_title(s.app, StartAction::Open)),
        Item::OpenFolder => tr(words::OPEN_FOLDER),
        Item::Segment { filter, option } => s.filters.get(*filter).and_then(|f| f.options.get(*option)).cloned().unwrap_or_default(),
        Item::Dropdown(filter) => s.filters.get(*filter).map(|f| f.label.clone()).unwrap_or_default(),
        Item::Card(0) => tr(start::blank_title(s.app)),
        Item::Card(n) => s.cards.get(n - 1).map(|c| c.title.clone()).unwrap_or_default(),
        Item::Recent(row) => s.rows.get(*row).map(|r| r.0.name.clone()).unwrap_or_default(),
        Item::Pin(row) => {
            let (row, pinned) = s.rows.get(*row).map(|r| (r.0.name.clone(), r.1)).unwrap_or_default();
            format!("{} {row}", tr(if pinned { words::UNPIN } else { words::PIN }))
        }
    }
}

/// For segments, whether this one is the selected one (`None`: not a choice).
fn selected(s: &Start, item: &Item) -> Option<bool> {
    match item {
        Item::Segment { filter, option } => Some(s.filters.get(*filter).is_some_and(|f| f.selected == *option)),
        _ => None,
    }
}

/// Recreates the controls after the content changed, then focuses `focus` when it is still there.
unsafe fn rebuild(focus: Option<Item>) {
    let Some((hwnd, pane, old)) = with(|s| (s.hwnd, s.pane, std::mem::take(&mut s.controls))) else { return };
    for (control, _) in old {
        DestroyWindow(control);
    }
    let Some(frame) = compute(hwnd) else { return };
    let labels: Vec<(String, Option<bool>)> = with(|s| frame.items.iter().map(|p| (label(s, &p.item), selected(s, &p.item))).collect()).unwrap_or_default();
    let instance = GetModuleHandleW(null());
    let mut controls = Vec::new();
    for (index, (placed, (text, on))) in frame.items.iter().zip(labels).enumerate() {
        let parent = if placed.pane { pane } else { hwnd };
        // Segments are push-like radio buttons painted through NM_CUSTOMDRAW: their check state tells
        // screen readers which one is selected. Everything else is an owner-drawn push button.
        let style = match on {
            Some(_) => (BS_RADIOBUTTON | BS_PUSHLIKE | BS_NOTIFY) as u32,
            None => (BS_OWNERDRAW | BS_NOTIFY) as u32,
        };
        let control = CreateWindowExW(
            0,
            wide("BUTTON").as_ptr(),
            wide(&text).as_ptr(),
            WS_CHILD | WS_TABSTOP | style,
            0,
            0,
            0,
            0,
            parent,
            (FIRST_ID + index) as HMENU,
            instance,
            null(),
        );
        if on == Some(true) {
            SendMessageW(control, BM_SETCHECK, BST_CHECKED as usize, 0);
        }
        controls.push((control, placed.item.clone()));
    }
    with(|s| s.controls = controls.clone());
    place();
    for (control, _) in &controls {
        ShowWindow(*control, SW_SHOW);
    }
    if let Some(focus) = focus {
        if let Some((control, _)) = controls.iter().find(|c| c.1 == focus) {
            SetFocus(*control);
        }
    }
    InvalidateRect(hwnd, null(), 1);
    InvalidateRect(pane, null(), 1);
}

/// Moves the controls to the current size and scroll position.
unsafe fn place() {
    let Some((hwnd, pane, search, version, controls)) = with(|s| (s.hwnd, s.pane, s.search, s.version, s.controls.clone())) else { return };
    let Some(frame) = compute(hwnd) else { return };
    let d = dpi(hwnd);
    let px = |v: i32| scale(d, v);
    let top = crate::title_bar::height(hwnd);
    if let (Some(v), false) = (frame.version, version.is_null()) {
        MoveWindow(version, px(v.x), top + px(v.y), px(v.w), px(v.h), 1);
    }
    let pr = frame.pane;
    MoveWindow(pane, px(pr.x), top + px(pr.y), px(pr.w) + GetSystemMetrics(SM_CXVSCROLL), px(pr.h), 1);
    match frame.search {
        Some(r) => {
            MoveWindow(search, px(r.x), top + px(r.y), px(r.w), px(r.h), 1);
            SendMessageW(search, WM_SETFONT, ui::font(px(ui::BODY), 400) as usize, 1);
            ShowWindow(search, SW_SHOW);
        }
        _ => {
            ShowWindow(search, SW_HIDE);
        }
    }
    for ((control, _), placed) in controls.iter().zip(&frame.items) {
        let r = placed.rect;
        let y = if placed.pane { px(r.y) } else { top + px(r.y) };
        MoveWindow(*control, px(r.x), y, px(r.w), px(r.h), 1);
    }
    let mut info = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
        nMin: 0,
        nMax: px(frame.content).max(0),
        nPage: px(pr.h).max(0) as u32 + 1,
        nPos: 0,
        nTrackPos: 0,
    };
    let scroll = with(|s| {
        s.scroll = s.scroll.clamp(0, frame.max_scroll());
        s.frame = frame.clone();
        s.scroll
    })
    .unwrap_or(0);
    info.nPos = px(scroll);
    SetScrollInfo(pane, SB_VERT as i32, &info, 1);
    InvalidateRect(pane, null(), 1);
}

unsafe fn scroll_by(delta: i32) {
    let changed = with(|s| {
        let next = (s.scroll + delta).clamp(0, s.frame.max_scroll());
        let changed = next != s.scroll;
        s.scroll = next;
        changed
    });
    if changed == Some(true) {
        place();
    }
}

/// Scrolls the pane so a card or row that got the keyboard focus is fully visible.
unsafe fn reveal(control: HWND) {
    let Some(delta) = with(|s| {
        let index = s.controls.iter().position(|c| c.0 == control)?;
        let placed = s.frame.items.get(index).filter(|p| p.pane)?;
        let (top, bottom) = (placed.rect.y, placed.rect.y + placed.rect.h);
        if top < 0 {
            Some(top - 8)
        } else if bottom > s.frame.pane.h {
            Some(bottom - s.frame.pane.h + 8)
        } else {
            None
        }
    })
    .flatten() else {
        return;
    };
    scroll_by(delta);
}

unsafe fn finish(outcome: Outcome) {
    // Wake the modal loop, which checks for an outcome before it waits for the next message.
    if let Some(hwnd) = with(|s| {
        s.outcome = Some(outcome);
        s.hwnd
    }) {
        PostMessageW(hwnd, WM_NULL, 0, 0);
    }
}

unsafe fn activate(item: Item) {
    let Some(hwnd) = with(|s| s.hwnd) else { return };
    match item {
        Item::New | Item::Card(0) => finish(Outcome::Blank),
        Item::FromTemplate => {
            // The separate templates window; closing it comes back here.
            match templates(hwnd) {
                Outcome::Exit => {}
                outcome => finish(outcome),
            }
        }
        Item::Pin(row) => {
            let Some((app, path, pinned)) = with(|s| s.rows.get(row).map(|r| (s.app, r.0.path.clone(), r.1))).flatten() else { return };
            match crate::recents::set_pinned(app, &path, !pinned) {
                Ok(list) => {
                    with(|s| s.pinned = list);
                    reload();
                    // Focus follows the document to its new place in the list.
                    let at = with(|s| s.rows.iter().position(|r| r.0.path == path)).flatten();
                    rebuild(at.map(Item::Pin));
                }
                Err(error) => {
                    msg(hwnd, &tr(&error), MB_OK | MB_ICONERROR);
                }
            }
        }
        Item::Card(n) => {
            if let Some(id) = with(|s| s.cards.get(n - 1).map(|c| c.id.clone())).flatten() {
                finish(Outcome::Template(id));
            }
        }
        Item::Open => {
            if let Some(path) = super::choose_open_path(hwnd) {
                finish(Outcome::Path(path));
            }
        }
        Item::OpenFolder => {
            if let Some(folder) = pick_folder(hwnd, words::OPEN_FOLDER) {
                match with_app(|a| a.folder_open_target(std::path::Path::new(&folder))) {
                    Ok(path) => finish(Outcome::Path(path)),
                    Err(error) => {
                        msg(hwnd, &tr(&error), MB_OK | MB_ICONWARNING);
                    }
                }
            }
        }
        Item::Recent(row) => {
            if let Some(path) = with(|s| s.rows.get(row).map(|r| r.0.path.clone())).flatten() {
                finish(Outcome::Path(path));
            }
        }
        Item::Segment { filter, option } => {
            choose_filter(filter, option);
            rebuild(Some(item));
        }
        Item::Dropdown(filter) => {
            let Some((options, selected, control)) = with(|s| {
                let f = s.filters.get(filter)?;
                let control = s.controls.iter().find(|c| c.1 == item)?.0;
                Some((f.options.clone(), f.selected, control))
            })
            .flatten() else {
                return;
            };
            if let Some(index) = popup(hwnd, control, &options, selected) {
                if index != selected {
                    choose_filter(filter, index);
                    rebuild(Some(item));
                }
            }
        }
    }
}

unsafe fn choose_filter(filter: usize, option: usize) {
    let Some(id) = with(|s| s.filters.get(filter).map(|f| f.id.clone())).flatten() else { return };
    with_app(|a| a.set_template_filter(&id, option));
    with(|s| s.previews.clear());
    reload();
}

/// A drop-down menu under `control`; returns the chosen index.
unsafe fn popup(hwnd: HWND, control: HWND, options: &[String], selected: usize) -> Option<usize> {
    let menu = CreatePopupMenu();
    for (i, option) in options.iter().enumerate() {
        let flags = MF_STRING | if i == selected { MF_CHECKED } else { 0 };
        AppendMenuW(menu, flags, i + 1, wide(option).as_ptr());
    }
    let mut r: RECT = zeroed();
    GetWindowRect(control, &mut r);
    let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN | TPM_NONOTIFY, r.left, r.bottom, 0, hwnd, null());
    DestroyMenu(menu);
    (picked > 0).then(|| picked as usize - 1)
}

unsafe fn item_of(control: HWND) -> Option<Item> {
    with(|s| s.controls.iter().find(|c| c.0 == control).map(|c| c.1.clone())).flatten()
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_ERASEBKGND {
        return 1;
    }
    if let Some(result) = crate::title_bar::handle(h, m, w, l) {
        return result;
    }
    if let Some(result) = crate::theme::handle(h, m, w, l) {
        return result;
    }
    if !active(h) {
        // The start window waits under the templates window; it is painted again when that closes.
        return DefWindowProcW(h, m, w, l);
    }
    match m {
        WM_PAINT => {
            paint_side(h);
            0
        }
        WM_SIZE => {
            place();
            InvalidateRect(h, null(), 1);
            0
        }
        WM_GETMINMAXINFO => {
            let info = &mut *(l as *mut MINMAXINFO);
            let d = dpi(h);
            info.ptMinTrackSize = POINT { x: scale(d, 720), y: scale(d, 480) };
            0
        }
        WM_DPICHANGED => {
            let r = &*(l as *const RECT);
            SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            place();
            0
        }
        WM_SETTINGCHANGE => {
            RedrawWindow(h, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN);
            DefWindowProcW(h, m, w, l)
        }
        WM_MOUSEWHEEL => {
            let delta = ((w >> 16) as u16 as i16) as i32;
            scroll_by(-delta * 64 / 120);
            0
        }
        WM_COMMAND => {
            command(w, l);
            0
        }
        WM_TIMER if w == PENDING_TIMER => {
            if !with_app(|a| a.templates_pending()) {
                // The cards are ready: show them, keeping the keyboard focus on the same control.
                let focus = item_of(GetFocus());
                reload();
                rebuild(focus);
            }
            0
        }
        WM_DRAWITEM => {
            draw_item(&*(l as *const DRAWITEMSTRUCT));
            1
        }
        WM_NOTIFY if l != 0 => custom_draw(l).unwrap_or_else(|| DefWindowProcW(h, m, w, l)),
        WM_CLOSE => {
            finish(Outcome::Exit);
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

unsafe fn command(w: WPARAM, l: LPARAM) {
    let (id, notify) = (w & 0xffff, (w >> 16) & 0xffff);
    if id == SEARCH_ID {
        if notify == EN_CHANGE as usize {
            let search = l as HWND;
            let n = GetWindowTextLengthW(search).max(0) as usize;
            let mut buffer = vec![0u16; n + 1];
            GetWindowTextW(search, buffer.as_mut_ptr(), buffer.len() as i32);
            let query = String::from_utf16_lossy(&buffer[..n]);
            with(|s| {
                s.query = query;
                s.scroll = 0;
            });
            reload();
            rebuild(None);
            SetFocus(search);
        }
        return;
    }
    // Enter reaches the window as IDOK (owner-drawn buttons are never the default button): it activates the focus.
    if id == IDOK as usize && l == 0 {
        if let Some(item) = item_of(GetFocus()) {
            activate(item);
        }
        return;
    }
    if notify == BN_CLICKED as usize && l != 0 {
        if let Some(item) = item_of(l as HWND) {
            activate(item);
        }
    }
    if notify == BN_SETFOCUS as usize && l != 0 {
        reveal(l as HWND);
    }
}

unsafe extern "system" fn pane_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if !active(h) {
        return DefWindowProcW(h, m, w, l);
    }
    match m {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_pane(h);
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((w >> 16) as u16 as i16) as i32;
            scroll_by(-delta * 64 / 120);
            0
        }
        WM_VSCROLL => {
            let d = dpi(h);
            let Some((scroll, page)) = with(|s| (s.scroll, s.frame.pane.h)) else { return 0 };
            let code = (w & 0xffff) as i32;
            let target = match code {
                c if c == SB_LINEUP as i32 => scroll - 40,
                c if c == SB_LINEDOWN as i32 => scroll + 40,
                c if c == SB_PAGEUP as i32 => scroll - page,
                c if c == SB_PAGEDOWN as i32 => scroll + page,
                c if c == SB_THUMBTRACK as i32 || c == SB_THUMBPOSITION as i32 => {
                    let mut info = SCROLLINFO { cbSize: size_of::<SCROLLINFO>() as u32, fMask: SIF_TRACKPOS, ..zeroed() };
                    GetScrollInfo(h, SB_VERT as i32, &mut info);
                    info.nTrackPos * 96 / d
                }
                c if c == SB_TOP as i32 => 0,
                c if c == SB_BOTTOM as i32 => i32::MAX / 2,
                _ => scroll,
            };
            scroll_by(target - scroll);
            0
        }
        WM_COMMAND => {
            command(w, l);
            0
        }
        WM_DRAWITEM => {
            draw_item(&*(l as *const DRAWITEMSTRUCT));
            1
        }
        WM_NOTIFY if l != 0 => custom_draw(l).unwrap_or_else(|| DefWindowProcW(h, m, w, l)),
        WM_SETFOCUS => {
            // The pane itself takes no input: pass focus to its first control.
            let first = with(|s| s.controls.iter().find(|c| GetParent(c.0) == h).map(|c| c.0)).flatten();
            if let Some(first) = first {
                SetFocus(first);
            }
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

/// Double-buffered painting: `draw` paints the whole client area of `h` into a memory DC.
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

/// The window behind the controls: the tinted left column with the app mark, name and line, and the right side.
unsafe fn paint_side(h: HWND) {
    let Some(app) = with(|s| s.app) else {
        let mut ps: PAINTSTRUCT = zeroed();
        BeginPaint(h, &mut ps);
        EndPaint(h, &ps);
        return;
    };
    buffered(h, |dc, client| {
        let d = dpi(h);
        let px = |v: i32| scale(d, v);
        let p = ui::palette();
        ui::fill(dc, &client, surface_colour());
        let accent = ui::accent(app);
        let t = crate::title_bar::height(h);
        if with(|s| s.tab) != Some(StartTab::Recent) {
            // The templates window: the row with its small app mark, as in the editors.
            if t > 0 {
                draw_app_mark(dc, RECT { left: px(12), top: px(10), right: px(12) + px(18), bottom: px(10) + px(21) }, accent, app);
                crate::title_bar::paint(h, dc, client.right);
                ui::fill(dc, &RECT { top: t - 1, bottom: t, ..client }, p.separator);
            }
            return;
        }
        // The tinted column runs up through the title row; the row's title and caption buttons lie over it.
        let side = RECT { right: px(geo::SIDE), ..client };
        ui::fill(dc, &side, side_colour());
        ui::fill(dc, &RECT { left: side.right, right: side.right + 1, ..client }, p.separator);
        draw_app_mark(dc, RECT { left: px(22), top: t + px(20), right: px(22) + px(34), bottom: t + px(20) + px(38) }, accent, app);
        ui::text(dc, RECT { left: px(20), top: t + px(70), right: px(geo::SIDE - 20), bottom: t + px(100) }, &tr(start::app_title(app)), p.text, ui::font(px(22), 600), DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS);
        ui::text(dc, RECT { left: px(20), top: t + px(104), right: px(geo::SIDE - 20), bottom: t + px(150) }, &tr(start::tagline(app)), p.secondary, ui::font(px(13), 400), DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS);
        if t > 0 {
            crate::title_bar::paint(h, dc, client.right);
        }
    });
}

/// The pane behind its controls: drop-down captions, the note under the cards, or the empty-list text.
unsafe fn paint_pane(h: HWND) {
    let Some((frame, filters, note, searching)) = with(|s| (s.frame.clone(), s.filters.clone(), s.note.clone(), !s.query.trim().is_empty())) else {
        let mut ps: PAINTSTRUCT = zeroed();
        BeginPaint(h, &mut ps);
        EndPaint(h, &ps);
        return;
    };
    buffered(h, |dc, client| {
        let d = dpi(h);
        let px = |v: i32| scale(d, v);
        let r = |g: geo::Rect| RECT { left: px(g.x), top: px(g.y), right: px(g.x + g.w), bottom: px(g.y + g.h) };
        let p = ui::palette();
        ui::fill(dc, &client, surface_colour());
        let small = ui::font(px(13), 400);
        for (index, rect) in &frame.captions {
            if let Some(filter) = filters.get(*index) {
                ui::text(dc, r(*rect), &filter.label, p.secondary, small, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            }
        }
        if let (Some(rect), Some(note)) = (frame.note, &note) {
            ui::text(dc, r(rect), note, p.secondary, ui::font(px(12), 400), DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS);
        }
        if let Some(rect) = frame.empty {
            let rect = r(rect);
            if searching {
                ui::text(dc, rect, &tr(words::NO_MATCH), p.secondary, ui::font(px(ui::BODY), 400), DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            } else {
                // The empty list's title and hint (also the window text of nothing: they are painted, so the
                // list's empty state is read from the search field's neighbours by screen readers).
                let mid = (rect.top + rect.bottom) / 2;
                ui::text(dc, RECT { bottom: mid, ..rect }, &tr(words::EMPTY_TITLE), p.text, ui::font(px(15), 600), DT_LEFT | DT_BOTTOM | DT_SINGLELINE | DT_END_ELLIPSIS);
                ui::text(dc, RECT { top: mid + px(4), ..rect }, &tr(words::EMPTY_HINT), p.secondary, ui::font(px(13), 400), DT_LEFT | DT_TOP | DT_SINGLELINE | DT_END_ELLIPSIS);
            }
        }
    });
}

/// What one control draws, taken from the state before painting.
enum Look {
    Action { title: String, icon: Icon, primary: bool },
    Pin(bool),
    Segment { title: String, on: bool },
    Dropdown(String),
    Card { card: TemplateCard, blank: bool },
    Recent(RecentRow),
}

unsafe fn look(item: &Item) -> Option<(Look, &'static str)> {
    with(|s| {
        let look = match item {
            Item::New => Look::Action { title: tr(start::action_title(s.app, StartAction::New)), icon: if s.app == "SCN42" { Icon::Scan } else { Icon::Plus }, primary: s.actions.first() == Some(&StartAction::New) },
            Item::FromTemplate => Look::Action { title: tr(words::FROM_TEMPLATE), icon: Icon::Page, primary: false },
            Item::Open => Look::Action { title: tr(start::action_title(s.app, StartAction::Open)), icon: Icon::Folder, primary: s.actions.first() == Some(&StartAction::Open) },
            Item::OpenFolder => Look::Action { title: tr(words::OPEN_FOLDER), icon: Icon::Folder, primary: false },
            Item::Segment { filter, option } => {
                let f = s.filters.get(*filter)?;
                Look::Segment { title: f.options.get(*option)?.clone(), on: f.selected == *option }
            }
            Item::Dropdown(filter) => Look::Dropdown(geo::dropdown_text(s.filters.get(*filter)?)),
            Item::Card(0) => Look::Card { card: TemplateCard { id: String::new(), title: tr(start::blank_title(s.app)), description: tr(words::BLANK_SUBTITLE), detail: String::new() }, blank: true },
            Item::Card(n) => Look::Card { card: s.cards.get(n - 1)?.clone(), blank: false },
            Item::Recent(row) => Look::Recent(s.rows.get(*row)?.0.clone()),
            Item::Pin(row) => Look::Pin(s.rows.get(*row)?.1),
        };
        Some((look, s.app))
    })
    .flatten()
}

/// The template's preview, blended onto white paper and kept as BGRA rows for `StretchDIBits`.
unsafe fn preview(id: &str) -> bool {
    if with(|s| s.previews.contains_key(id)).unwrap_or(true) {
        return with(|s| s.previews.get(id).is_some_and(|p| p.is_some())).unwrap_or(false);
    }
    let picture = with_app(|a| a.template_preview(id));
    let converted = picture.filter(|p| p.width > 0 && p.height > 0 && p.rgba.len() >= (p.width * p.height * 4) as usize).map(|p| {
        let mut bgra = Vec::with_capacity(p.rgba.len());
        for px in p.rgba.chunks_exact(4).take((p.width * p.height) as usize) {
            let a = u32::from(px[3]);
            let blend = |c: u8| ((u32::from(c) * a + 255 * (255 - a)) / 255) as u8;
            bgra.extend_from_slice(&[blend(px[2]), blend(px[1]), blend(px[0]), 255]);
        }
        Preview { width: p.width as i32, height: p.height as i32, bgra }
    });
    let ok = converted.is_some();
    with(|s| s.previews.insert(id.to_string(), converted));
    ok
}

unsafe fn draw_preview(dc: HDC, id: &str, area: RECT) {
    with(|s| {
        let Some(Some(p)) = s.previews.get(id) else { return };
        let (aw, ah) = (f64::from(area.right - area.left), f64::from(area.bottom - area.top));
        let k = (aw / f64::from(p.width)).min(ah / f64::from(p.height));
        let (w, h) = ((f64::from(p.width) * k) as i32, (f64::from(p.height) * k) as i32);
        let (x, y) = (area.left + (area.right - area.left - w) / 2, area.top + (area.bottom - area.top - h) / 2);
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = p.width;
        info.bmiHeader.biHeight = -p.height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        SetStretchBltMode(dc, HALFTONE);
        SetBrushOrgEx(dc, 0, 0, null_mut());
        StretchDIBits(dc, x, y, w, h, 0, 0, p.width, p.height, p.bgra.as_ptr().cast(), &info, DIB_RGB_COLORS, SRCCOPY);
    });
}

unsafe fn draw_item(dis: &DRAWITEMSTRUCT) {
    if dis.CtlType == ODT_STATIC {
        // The version under the language, as on the Mac.
        let d = dpi(dis.hwndItem);
        let p = ui::palette();
        ui::fill(dis.hDC, &dis.rcItem, side_colour());
        ui::text(dis.hDC, dis.rcItem, &start::version_line(tr), ui::mix(p.secondary, side_colour(), 0.25), ui::font(scale(d, 11), 400), DT_LEFT | DT_VCENTER | DT_SINGLELINE);
        return;
    }
    draw_control(dis.hwndItem, dis.hDC, dis.rcItem, dis.itemState & ODS_FOCUS != 0, dis.itemState & ODS_SELECTED != 0);
}

/// Paints the radio-button tabs and segments (`NM_CUSTOMDRAW`); `None` for other controls.
unsafe fn custom_draw(l: LPARAM) -> Option<LRESULT> {
    let header = &*(l as *const NMHDR);
    if header.code != NM_CUSTOMDRAW {
        return None;
    }
    let draw = &*(l as *const NMCUSTOMDRAW);
    item_of(draw.hdr.hwndFrom)?;
    if draw.dwDrawStage != CDDS_PREPAINT {
        return Some(CDRF_DODEFAULT as LRESULT);
    }
    draw_control(draw.hdr.hwndFrom, draw.hdc, draw.rc, draw.uItemState & CDIS_FOCUS != 0, draw.uItemState & CDIS_SELECTED != 0);
    Some(CDRF_SKIPDEFAULT as LRESULT)
}

unsafe fn draw_control(control: HWND, dc: HDC, rc: RECT, has_focus: bool, pressed: bool) {
    let Some(item) = item_of(control) else { return };
    let Some((look, app)) = look(&item) else { return };
    let d = dpi(control);
    let px = |v: i32| scale(d, v);
    let one = f64::from(d) / 96.0;
    let p = ui::palette();
    let dark = crate::theme::is_dark();
    let accent = ui::accent(app);
    let focus = has_focus && GetFocus() == control;
    let (w, h) = (f64::from(rc.right - rc.left), f64::from(rc.bottom - rc.top));
    let focus_ring = |radius: f64, colour: Rgb| {
        if focus {
            ui::paint(dc, rc, colour, 255, |s| s.round_outline(one, one, w - 2.0 * one, h - 2.0 * one, radius, 1.5 * one));
        }
    };
    match look {
        Look::Action { title, icon, primary } => {
            ui::fill(dc, &rc, side_colour());
            let (fill, ink) = if primary {
                let base = ui::accent_fill(accent, dark);
                let ink = ui::accent_ink(accent, dark);
                (Some(if pressed { ui::mix(base, ink, 0.16) } else { base }), ink)
            } else {
                (pressed.then_some(p.pressed), p.text)
            };
            if let Some(fill) = fill {
                ui::paint(dc, rc, fill, 255, |s| s.round_rect(0.0, 0.0, w, h, h / 2.0));
            }
            if !primary {
                ui::paint(dc, rc, p.divider, 255, |s| s.round_outline(0.5 * one, 0.5 * one, w - one, h - one, h / 2.0, one));
            }
            let size = f64::from(px(18));
            ui::paint(dc, rc, if primary { ink } else { p.icon }, 255, |s| s.icon(icon, f64::from(px(16)), (h - size) / 2.0, size));
            let font = ui::font(px(ui::BODY), if primary { 600 } else { 400 });
            ui::text(dc, RECT { left: rc.left + px(16 + 18 + 10), right: rc.right - px(12), ..rc }, &title, ink, font, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            focus_ring(h / 2.0 - one, if primary { ink } else { accent });
        }
        Look::Pin(pinned) => {
            // Pinned rows keep an accent pin; the others a quiet one.
            ui::fill(dc, &rc, surface_colour());
            if pressed || focus {
                ui::paint(dc, rc, if pressed { p.pressed } else { p.strip }, 255, |s| s.round_rect(0.0, 0.0, w, h, 6.0 * one));
            }
            let size = f64::from(px(18));
            ui::paint(dc, rc, if pinned { accent } else { p.secondary }, 255, |s| s.icon(Icon::Pin, (w - size) / 2.0, (h - size) / 2.0, size));
            focus_ring(6.0 * one, accent);
        }
        Look::Segment { title, on } => {
            ui::fill(dc, &rc, surface_colour());
            // Filter chips: radius 8, outlined; the chosen one on the soft tint.
            let radius = ui::RADIUS_CHIP * one;
            let (fill, ink) = if on { (Some(ui::accent_fill(accent, dark)), ui::accent_ink(accent, dark)) } else { (pressed.then_some(p.pressed), p.text) };
            if let Some(fill) = fill {
                ui::paint(dc, rc, fill, 255, |s| s.round_rect(0.0, 0.0, w, h, radius));
            }
            if !on {
                ui::paint(dc, rc, p.divider, 255, |s| s.round_outline(0.5 * one, 0.5 * one, w - one, h - one, radius, one));
            }
            ui::text(dc, rc, &title, ink, ui::font(px(13), if on { 600 } else { 400 }), DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            focus_ring(radius - one, if on { ink } else { accent });
        }
        Look::Dropdown(text) => {
            ui::fill(dc, &rc, surface_colour());
            let radius = ui::RADIUS_CHIP * one;
            ui::paint(dc, rc, if pressed { p.pressed } else { p.strip }, 255, |s| s.round_rect(0.0, 0.0, w, h, radius));
            ui::text(dc, rc, &text, p.text, ui::font(px(13), 400), DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            focus_ring(radius - one, accent);
        }
        Look::Card { card, blank } => {
            let behind = surface_colour();
            ui::fill(dc, &rc, behind);
            let fill = if dark { p.strip } else { [255; 3] };
            // Cards: radius 12 with a 1 px line; the preview well on the field colour, radius 8.
            let border = if focus || pressed { accent } else { p.separator };
            ui::paint(dc, rc, border, 255, |s| s.round_rect(0.0, 0.0, w, h, 12.0 * one));
            let inner = if focus { 2.0 * one } else { one };
            ui::paint(dc, rc, fill, 255, |s| s.round_rect(inner, inner, w - 2.0 * inner, h - 2.0 * inner, 12.0 * one - inner));
            let well = RECT { left: rc.left + px(8), top: rc.top + px(8), right: rc.right - px(8), bottom: rc.top + px(128) };
            let well_colour = if dark { p.background } else { [0xee, 0xf1, 0xf5] };
            let (ww, wh) = (f64::from(well.right - well.left), f64::from(well.bottom - well.top));
            ui::paint(dc, well, well_colour, 255, |s| s.round_rect(0.0, 0.0, ww, wh, ui::RADIUS_CHIP * one));
            if blank {
                let page = RECT { left: (well.left + well.right) / 2 - px(32), top: (well.top + well.bottom) / 2 - px(42), right: (well.left + well.right) / 2 + px(32), bottom: (well.top + well.bottom) / 2 + px(42) };
                ui::fill(dc, &page, ui::DESK_EDGE);
                ui::fill(dc, &RECT { left: page.left + 1, top: page.top + 1, right: page.right - 1, bottom: page.bottom - 1 }, [255; 3]);
                let size = px(30);
                let icon = RECT { left: (page.left + page.right - size) / 2, top: (page.top + page.bottom - size) / 2, right: (page.left + page.right + size) / 2, bottom: (page.top + page.bottom + size) / 2 };
                ui::paint(dc, icon, accent, 255, |s| s.icon(Icon::Plus, 0.0, 0.0, f64::from(size)));
            } else if preview(&card.id) {
                draw_preview(dc, &card.id, RECT { left: well.left + px(10), top: well.top + px(10), right: well.right - px(10), bottom: well.bottom - px(10) });
            } else {
                let size = px(32);
                let icon = RECT { left: (well.left + well.right - size) / 2, top: (well.top + well.bottom - size) / 2, right: (well.left + well.right + size) / 2, bottom: (well.top + well.bottom + size) / 2 };
                ui::paint(dc, icon, p.secondary, 255, |s| s.icon(Icon::Command, 0.0, 0.0, f64::from(size)));
            }
            let mut y = well.bottom + px(8);
            let (left, right) = (rc.left + px(10), rc.right - px(10));
            ui::text(dc, RECT { left, top: y, right, bottom: y + px(36) }, &card.title, p.text, ui::font(px(14), 600), DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS);
            let title_lines = if ui::measure(control, ui::font(px(14), 600), &card.title).cx > right - left { 2 } else { 1 };
            y += px(18) * title_lines + px(4);
            if !card.description.is_empty() {
                ui::text(dc, RECT { left, top: y, right, bottom: y + px(30) }, &card.description, p.secondary, ui::font(px(12), 400), DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS);
                let lines = if ui::measure(control, ui::font(px(12), 400), &card.description).cx > right - left { 2 } else { 1 };
                y += px(15) * lines + px(3);
            }
            if !card.detail.is_empty() {
                ui::text(dc, RECT { left, top: y, right, bottom: (rc.bottom - px(6)).max(y) }, &card.detail, ui::accent_fill(accent, dark), ui::font(px(11), 400), DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS);
            }
        }
        Look::Recent(row) => {
            ui::fill(dc, &rc, surface_colour());
            if focus || pressed {
                ui::paint(dc, rc, if pressed { p.pressed } else { p.strip }, 255, |s| s.round_rect(0.0, 0.0, w, h, ui::RADIUS_CHIP * one));
            }
            let mark = RECT { left: rc.left + px(10), top: rc.top + (rc.bottom - rc.top - px(30)) / 2, right: rc.left + px(10) + px(26), bottom: rc.top + (rc.bottom - rc.top - px(30)) / 2 + px(30) };
            draw_app_mark(dc, mark, if row.exists() { accent } else { p.divider }, app);
            let date = match row.modified {
                Some(modified) => start::format_modified(modified, std::time::SystemTime::now(), tr),
                None => tr(words::MISSING),
            };
            let small = ui::font(px(12), 400);
            let date_w = ui::measure(control, small, &date).cx + px(12);
            let left = mark.right + px(12);
            let right = rc.right - date_w - px(8);
            let mid = (rc.top + rc.bottom) / 2;
            ui::text(dc, RECT { left, top: rc.top + px(6), right, bottom: mid }, &row.name, if row.exists() { p.text } else { p.secondary }, ui::font(px(ui::BODY), 600), DT_LEFT | DT_BOTTOM | DT_SINGLELINE | DT_END_ELLIPSIS);
            ui::text(dc, RECT { left, top: mid + px(2), right, bottom: rc.bottom - px(4) }, &row.folder, p.secondary, small, DT_LEFT | DT_TOP | DT_SINGLELINE | DT_PATH_ELLIPSIS);
            ui::text(dc, RECT { left: right, top: rc.top, right: rc.right - px(10), bottom: rc.bottom }, &date, p.secondary, small, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
            if focus {
                ui::paint(dc, rc, accent, 255, |s| s.round_outline(one, one, w - 2.0 * one, h - 2.0 * one, 6.0 * one, 1.5 * one));
            }
        }
    }
}
