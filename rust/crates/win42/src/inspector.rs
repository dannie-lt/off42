//! The Windows inspector: a 272 px pane at the right of the document window (the approved desktop frame), with
//! segmented tabs Form, Find and Document. It replaces the modal input dialogs:
//!
//! * a command form (a one-off action with parameters) runs on its button, named after the command, as one Undo
//!   step; Esc or Close leaves it;
//! * a property form (`App::input_live`) applies each change at once and replaces the previous live change, so the
//!   whole edit stays one Undo step; Done closes it;
//! * a host question that needs its answer before it can go on (`ask`, used by `prompt.rs`) shows the same form
//!   here and waits for it, while the document stays visible beside it.
//!
//! The pane posts `WM_COMMAND` with the ids below to its parent; the host reads the values with `values()`.
#![cfg(windows)]
use crate::chrome;
use crate::wide;
use std::cell::RefCell;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

/// Width of the pane at 96 dpi.
pub(crate) const WIDTH: i32 = 272;
/// Posted to the parent: run the command form's command with `values()`.
pub(crate) const APPLY: u16 = 65470;
/// Posted to the parent: a property form changed; apply `values()` live.
pub(crate) const LIVE: u16 = 65469;
/// Posted to the parent: Find › Replace All with `find_texts()`.
pub(crate) const REPLACE_ALL: u16 = 65468;
/// Posted to the parent: the pane was closed or its form dismissed.
pub(crate) const CLOSED: u16 = 65467;
/// Posted to the parent: Find › Next, Previous and Replace with `find_texts()` and `find_options()`.
pub(crate) const FIND_NEXT: u16 = 65452;
pub(crate) const FIND_PREVIOUS: u16 = 65451;
pub(crate) const REPLACE_ONE: u16 = 65450;

// The form keeps the ids of the dialog it replaced (fields from 100, OK = 1, Cancel = 2), so keyboard handling and UI
// automation find the same controls; the pane's window text is the form's title while a form is shown.
const FIELD_FIRST: usize = 100;
const PRIMARY: usize = IDOK as usize;
const SECONDARY: usize = IDCANCEL as usize;
const FIND_FIELD: usize = 192;
const REPLACE_FIELD: usize = 193;
const REPLACE_BUTTON: usize = 194;
const NEXT_BUTTON: usize = 195;
const PREVIOUS_BUTTON: usize = 196;
const REPLACE_ONE_BUTTON: usize = 197;
/// Match case, Whole words, Regular expression.
const OPTION_FIRST: usize = 180;
const LIVE_TIMER: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    Form,
    Find,
    Document,
}

/// A form for the pane.
#[derive(Clone, Debug, Default)]
pub(crate) struct Form {
    /// The command it belongs to (`None` for a host question).
    pub command: Option<u16>,
    pub title: String,
    pub fields: Vec<(String, String)>,
    pub multiline: Vec<usize>,
    pub password: bool,
    pub choices: Vec<(usize, Vec<String>)>,
    pub readonly: Vec<usize>,
    pub live: bool,
}

struct Pane {
    hwnd: HWND,
    parent: HWND,
    visible: bool,
    tab: Tab,
    form: Option<Form>,
    error: Option<String>,
    live_pending: bool,
    controls: Vec<HWND>,
    fields: Vec<HWND>,
    find: (String, String),
    /// Match case, whole words, regular expression.
    find_options: [bool; 3],
    find_supported: bool,
    document: Vec<(String, String)>,
    /// A host question waiting in `ask`: its answer once given (`Some(None)` = cancelled).
    asking: Option<Option<Option<Vec<String>>>>,
    tabs: Vec<(Tab, RECT)>,
}

thread_local! { static PANE: RefCell<Option<Pane>> = const { RefCell::new(None) }; }

fn with<R>(f: impl FnOnce(&mut Pane) -> R) -> Option<R> {
    PANE.with(|p| p.borrow_mut().as_mut().map(f))
}

unsafe fn px(hwnd: HWND, v: i32) -> i32 {
    chrome::scale(chrome::dpi(hwnd), v)
}

/// Keep every field and the commit button reachable. Long forms use the existing
/// multi-column dialog. Account for the title, tab strip, validation message and buttons.
pub(crate) unsafe fn fits_form(count: usize, multiline: &[usize]) -> bool {
    let pane = hwnd();
    if pane.is_null() {
        return false;
    }
    let mut bounds: RECT = zeroed();
    let height = if IsWindowVisible(pane) != 0 {
        GetClientRect(pane, &mut bounds);
        bounds.bottom
    } else {
        GetClientRect(GetParent(pane), &mut bounds);
        bounds.bottom - px(pane, 116)
    };
    let fields: i32 = (0..count).map(|i| {
        px(pane, 20) + px(pane, if multiline.contains(&i) { 120 } else { 26 }) + px(pane, 4) + px(pane, 6)
    }).sum();
    px(pane, 56) + px(pane, 30) + fields + px(pane, 40) + px(pane, 42) <= height
}

/// Create the (hidden) pane as a child of the document window.
pub(crate) unsafe fn create(parent: HWND) -> HWND {
    let instance = GetModuleHandleW(null());
    let class = wide("Suite42Inspector");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: instance,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: class.as_ptr(),
        ..zeroed()
    };
    RegisterClassW(&wc);
    let hwnd = CreateWindowExW(
        WS_EX_CONTROLPARENT,
        class.as_ptr(),
        wide("Inspector").as_ptr(),
        WS_CHILD | WS_CLIPCHILDREN,
        0,
        0,
        0,
        0,
        parent,
        null_mut(),
        instance,
        null(),
    );
    PANE.with(|p| {
        *p.borrow_mut() = Some(Pane {
            hwnd,
            parent,
            visible: false,
            tab: Tab::Document,
            form: None,
            error: None,
            live_pending: false,
            controls: Vec::new(),
            fields: Vec::new(),
            find: (String::new(), String::new()),
            find_options: [false; 3],
            find_supported: false,
            document: Vec::new(),
            asking: None,
            tabs: Vec::new(),
        })
    });
    hwnd
}

pub(crate) fn hwnd() -> HWND {
    with(|p| p.hwnd).unwrap_or(null_mut())
}

pub(crate) fn visible() -> bool {
    with(|p| p.visible).unwrap_or(false)
}

/// Whether a host question is waiting for its answer in the pane.
pub(crate) fn asking() -> bool {
    with(|p| p.asking.is_some()).unwrap_or(false)
}

/// The command of the form on show, if any.
pub(crate) fn form_command() -> Option<u16> {
    with(|p| p.form.as_ref().and_then(|f| f.command)).flatten()
}

/// Show or hide the pane; the parent lays the window out again.
pub(crate) unsafe fn set_visible(visible: bool) {
    let Some((hwnd, parent, changed)) = with(|p| {
        let changed = p.visible != visible;
        p.visible = visible;
        (p.hwnd, p.parent, changed)
    }) else {
        return;
    };
    if changed {
        ShowWindow(hwnd, if visible { SW_SHOW } else { SW_HIDE });
        if visible {
            rebuild();
        }
        SendMessageW(parent, WM_SIZE, 0, 0);
    }
}

pub(crate) unsafe fn select(tab: Tab) {
    if with(|p| p.tab = tab).is_some() {
        rebuild();
    }
}

/// Whether the document supports Find & Replace (the Find tab).
pub(crate) unsafe fn set_find_supported(supported: bool) {
    let changed = with(|p| {
        let changed = p.find_supported != supported;
        p.find_supported = supported;
        changed
    });
    if changed == Some(true) && visible() {
        rebuild();
    }
}

/// The Document tab's rows (name, format, folder, size, state).
pub(crate) unsafe fn set_document(rows: Vec<(String, String)>) {
    let changed = with(|p| {
        let changed = p.document != rows;
        p.document = rows;
        changed && p.tab == Tab::Document
    });
    if changed == Some(true) && visible() {
        rebuild();
    }
}

/// Show a form on the Form tab (and the pane).
pub(crate) unsafe fn show_form(form: Form) {
    with(|p| {
        p.live_pending = false;
        p.form = Some(form);
        p.error = None;
        p.tab = Tab::Form;
    });
    if visible() {
        rebuild();
    } else {
        set_visible(true);
    }
    if let Some(field) = with(|p| p.fields.first().copied()).flatten() {
        SetFocus(field);
        SendMessageW(field, EM_SETSEL, 0, -1);
    }
}

/// A click on Done can beat the debounce timer. Let the parent read the current fields
/// before the inspector destroys them. No borrow of the pane may span SendMessageW.
unsafe fn flush_live(hwnd: HWND, parent: HWND) {
    KillTimer(hwnd, LIVE_TIMER);
    let pending = with(|p| p.tab == Tab::Form && p.asking.is_none() && std::mem::take(&mut p.live_pending));
    if pending == Some(true) {
        SendMessageW(parent, WM_COMMAND, LIVE as usize, 0);
    }
}

/// Leave the form (after Close, Done or a successful command).
pub(crate) unsafe fn close_form() {
    with(|p| {
        p.live_pending = false;
        p.form = None;
        p.error = None;
        p.tab = Tab::Document;
    });
    rebuild();
}

pub(crate) unsafe fn set_error(error: Option<String>) {
    with(|p| p.error = error);
    rebuild_keep_values();
}

unsafe fn text_of(hwnd: HWND) -> String {
    let n = GetWindowTextLengthW(hwnd) as usize;
    let mut buffer = vec![0u16; n + 1];
    GetWindowTextW(hwnd, buffer.as_mut_ptr(), (n + 1) as i32);
    String::from_utf16_lossy(&buffer[..n])
}

/// The form's current values (choices as their untranslated originals).
pub(crate) unsafe fn values() -> Vec<String> {
    let Some((fields, choices)) = with(|p| (p.fields.clone(), p.form.as_ref().map(|f| f.choices.clone()).unwrap_or_default()))
    else {
        return Vec::new();
    };
    fields
        .iter()
        .enumerate()
        .map(|(index, field)| {
            let shown = text_of(*field);
            match choices.iter().find(|(f, _)| *f == index) {
                Some((_, options)) => {
                    let selected = SendMessageW(*field, CB_GETCURSEL, 0, 0);
                    options
                        .get(selected as usize)
                        .filter(|option| crate::localization::text(option) == shown)
                        .cloned()
                        .unwrap_or_else(|| crate::localization::choice_value(options, &shown))
                }
                None => shown,
            }
        })
        .collect()
}

/// Find and Replace texts of the Find tab.
pub(crate) fn find_texts() -> (String, String) {
    with(|p| p.find.clone()).unwrap_or_default()
}

/// Match case, whole words and regular expression on the Find tab.
pub(crate) fn find_options() -> [bool; 3] {
    with(|p| p.find_options).unwrap_or_default()
}

/// Show the Find tab (Edit › Find, Ctrl+F; Edit › Replace, Ctrl+H) with the find field, or the replace field,
/// focused and selected.
pub(crate) unsafe fn show_find(replace: bool) {
    with(|p| p.tab = Tab::Find);
    if visible() {
        rebuild();
    } else {
        set_visible(true);
    }
    let Some(pane) = with(|p| p.hwnd) else { return };
    let field = GetDlgItem(pane, if replace { REPLACE_FIELD } else { FIND_FIELD } as i32);
    if !field.is_null() {
        SetFocus(field);
        SendMessageW(field, EM_SETSEL, 0, -1);
    }
}

/// A host question in the pane: wait for Apply (the values) or Close/Esc (`None`). The document window stays
/// visible and repaints; other commands wait until the question is answered.
pub(crate) unsafe fn ask(form: Form) -> Option<Vec<String>> {
    if asking() || hwnd().is_null() {
        return None;
    }
    let previous = with(|p| (p.form.clone(), p.tab, p.visible)).unwrap();
    with(|p| p.asking = Some(None));
    show_form(form);
    let mut m: MSG = zeroed();
    loop {
        if let Some(Some(answer)) = with(|p| p.asking.clone()).flatten() {
            with(|p| p.asking = None);
            restore(previous);
            return answer;
        }
        let result = GetMessageW(&mut m, null_mut(), 0, 0);
        if result <= 0 {
            if result == 0 {
                PostQuitMessage(m.wParam as i32);
            }
            with(|p| p.asking = None);
            restore(previous);
            return None;
        }
        if m.message == WM_KEYDOWN && m.wParam == VK_ESCAPE as usize {
            with(|p| p.asking = Some(Some(None)));
            continue;
        }
        let pane = hwnd();
        if IsDialogMessageW(pane, &m) == 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

unsafe fn restore(previous: (Option<Form>, Tab, bool)) {
    with(|p| {
        p.form = previous.0;
        p.tab = if p.form.is_some() { previous.1 } else { Tab::Document };
        p.error = None;
    });
    rebuild();
    if !previous.2 {
        set_visible(false);
    }
}

unsafe fn rebuild_keep_values() {
    let values = values();
    let has_form = with(|p| {
        if let Some(form) = &mut p.form {
            for (field, value) in form.fields.iter_mut().zip(&values) {
                field.1 = value.clone();
            }
            true
        } else {
            false
        }
    });
    let _ = has_form;
    rebuild();
}

/// Destroy and recreate the pane's controls for the current tab.
pub(crate) unsafe fn rebuild() {
    let Some((hwnd, controls)) = with(|p| (p.hwnd, std::mem::take(&mut p.controls))) else { return };
    for control in controls {
        DestroyWindow(control);
    }
    with(|p| p.fields.clear());
    let caption = with(|p| match (&p.form, p.tab) {
        (Some(form), Tab::Form) => crate::localization::text(&form.title),
        _ => crate::localization::text("Inspector"),
    })
    .unwrap_or_default();
    SetWindowTextW(hwnd, wide(&caption).as_ptr());
    let mut rect: RECT = zeroed();
    GetClientRect(hwnd, &mut rect);
    let width = rect.right - rect.left;
    let instance = GetModuleHandleW(null());
    let body = chrome::font(px(hwnd, chrome::BODY), 400);
    let small = chrome::font(px(hwnd, chrome::SMALL), 400);
    let bold = chrome::font(px(hwnd, chrome::BODY), 600);
    let rtl = crate::localization::current().rtl;
    let margin = px(hwnd, 16);
    let inner = (width - 2 * margin).max(px(hwnd, 80));
    let mut y = px(hwnd, 56);
    let mut made: Vec<HWND> = Vec::new();
    let control = |class: &str, text: &str, style: u32, ex: u32, x: i32, y: i32, w: i32, h: i32, id: usize, font| {
        let c = CreateWindowExW(
            ex | if rtl { WS_EX_RTLREADING } else { 0 },
            wide(class).as_ptr(),
            wide(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            w,
            h,
            hwnd,
            id as HMENU,
            instance,
            null(),
        );
        SendMessageW(c, WM_SETFONT, font as usize, 1);
        c
    };
    let (tab, form, error, find, document, find_options) =
        with(|p| (p.tab, p.form.clone(), p.error.clone(), p.find.clone(), p.document.clone(), p.find_options)).unwrap();
    let static_style = windows_sys::Win32::System::SystemServices::SS_NOPREFIX as u32;
    match (tab, form) {
        (Tab::Form, Some(form)) => {
            made.push(control("STATIC", &crate::localization::text(form.title.trim_end_matches(['…', '.'])), static_style, 0, margin, y, inner, px(hwnd, 22), 0, bold));
            y += px(hwnd, 30);
            let mut fields = Vec::new();
            for (index, (label, value)) in form.fields.iter().enumerate() {
                made.push(control("STATIC", &crate::localization::text(label), static_style, 0, margin, y, inner, px(hwnd, 18), 0, small));
                y += px(hwnd, 20);
                let options = form.choices.iter().find(|(f, _)| *f == index).map(|(_, o)| o.clone());
                let multiline = form.multiline.contains(&index);
                let field = match &options {
                    Some(options) => {
                        let c = control("COMBOBOX", "", WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWN as u32 | CBS_AUTOHSCROLL as u32, 0, margin, y, inner, px(hwnd, 220), FIELD_FIRST + index, body);
                        for option in options {
                            SendMessageW(c, CB_ADDSTRING, 0, wide(&crate::localization::text(option)).as_ptr() as LPARAM);
                        }
                        match options.iter().position(|o| o == value) {
                            Some(selected) => {
                                SendMessageW(c, CB_SETCURSEL, selected, 0);
                            }
                            None => {
                                SetWindowTextW(c, wide(value).as_ptr());
                            }
                        }
                        y += px(hwnd, 30);
                        c
                    }
                    None => {
                        let style = WS_TABSTOP
                            | if multiline {
                                WS_VSCROLL | ES_MULTILINE as u32 | ES_AUTOVSCROLL as u32 | ES_WANTRETURN as u32
                            } else {
                                ES_AUTOHSCROLL as u32 | if form.password && index == 0 { ES_PASSWORD as u32 } else { 0 }
                            };
                        let h = if multiline { px(hwnd, 120) } else { px(hwnd, 26) };
                        let c = control("EDIT", value, style, WS_EX_CLIENTEDGE, margin, y, inner, h, FIELD_FIRST + index, body);
                        SendMessageW(c, EM_SETLIMITTEXT, if multiline { 65536 } else { 4096 }, 0);
                        if form.readonly.contains(&index) {
                            SendMessageW(c, EM_SETREADONLY, 1, 0);
                        }
                        y += h + px(hwnd, 4);
                        c
                    }
                };
                fields.push(field);
                made.push(field);
                y += px(hwnd, 6);
            }
            with(|p| p.fields = fields);
            if let Some(error) = error {
                made.push(control("STATIC", &error, static_style, 0, margin, y, inner, px(hwnd, 36), 0, small));
                y += px(hwnd, 40);
            }
            let (primary, secondary) = if form.live {
                (crate::localization::text("Done"), None)
            } else if form.command.is_some() {
                (crate::localization::text(form.title.trim_end_matches(['…', '.'])), Some(crate::localization::text("Close")))
            } else {
                (crate::localization::text("OK"), Some(crate::localization::text("Cancel")))
            };
            let button_w = (inner - px(hwnd, 8)) / 2;
            made.push(control("BUTTON", &primary, WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, margin, y, button_w, px(hwnd, 30), PRIMARY, body));
            if let Some(secondary) = secondary {
                made.push(control("BUTTON", &secondary, WS_TABSTOP | BS_PUSHBUTTON as u32, 0, margin + button_w + px(hwnd, 8), y, button_w, px(hwnd, 30), SECONDARY, body));
            }
            y += px(hwnd, 42);
            let hint = crate::localization::text("Changes apply to the document; Ctrl+Z undoes them.");
            made.push(control("STATIC", &hint, static_style, 0, margin, y, inner, px(hwnd, 36), 0, small));
        }
        (Tab::Find, _) => {
            made.push(control("STATIC", &crate::localization::text("Find & Replace"), static_style, 0, margin, y, inner, px(hwnd, 22), 0, bold));
            y += px(hwnd, 30);
            made.push(control("STATIC", &crate::localization::text("Find"), static_style, 0, margin, y, inner, px(hwnd, 18), 0, small));
            y += px(hwnd, 20);
            made.push(control("EDIT", &find.0, WS_TABSTOP | ES_AUTOHSCROLL as u32, WS_EX_CLIENTEDGE, margin, y, inner, px(hwnd, 26), FIND_FIELD, body));
            y += px(hwnd, 36);
            made.push(control("STATIC", &crate::localization::text("Replace with"), static_style, 0, margin, y, inner, px(hwnd, 18), 0, small));
            y += px(hwnd, 20);
            made.push(control("EDIT", &find.1, WS_TABSTOP | ES_AUTOHSCROLL as u32, WS_EX_CLIENTEDGE, margin, y, inner, px(hwnd, 26), REPLACE_FIELD, body));
            y += px(hwnd, 34);
            for (index, title) in ["Match case", "Whole words", "Regular expression"].into_iter().enumerate() {
                let c = control("BUTTON", &crate::localization::text(title), WS_TABSTOP | BS_AUTOCHECKBOX as u32, 0, margin, y, inner, px(hwnd, 22), OPTION_FIRST + index, body);
                if find_options[index] {
                    SendMessageW(c, BM_SETCHECK, BST_CHECKED as usize, 0);
                }
                made.push(c);
                y += px(hwnd, 24);
            }
            y += px(hwnd, 8);
            // Previous | Next, then Replace | Replace All.
            let half = (inner - px(hwnd, 8)) / 2;
            made.push(control("BUTTON", &crate::localization::text("Previous"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, margin, y, half, px(hwnd, 30), PREVIOUS_BUTTON, body));
            made.push(control("BUTTON", &crate::localization::text("Next"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, margin + half + px(hwnd, 8), y, half, px(hwnd, 30), NEXT_BUTTON, body));
            y += px(hwnd, 38);
            made.push(control("BUTTON", &crate::localization::text("Replace"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, margin, y, half, px(hwnd, 30), REPLACE_ONE_BUTTON, body));
            made.push(control("BUTTON", &crate::localization::text("Replace All"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, margin + half + px(hwnd, 8), y, half, px(hwnd, 30), REPLACE_BUTTON, body));
        }
        _ => {
            made.push(control("STATIC", &crate::localization::text("Document"), static_style, 0, margin, y, inner, px(hwnd, 22), 0, bold));
            y += px(hwnd, 30);
            let label_w = px(hwnd, 70);
            for (label, value) in document {
                made.push(control("STATIC", &crate::localization::text(&label), static_style, 0, margin, y, label_w, px(hwnd, 34), 0, small));
                made.push(control("STATIC", &value, static_style, 0, margin + label_w, y, inner - label_w, px(hwnd, 34), 0, body));
                y += px(hwnd, 36);
            }
        }
    }
    crate::theme::chrome(&made);
    with(|p| p.controls = made);
    InvalidateRect(hwnd, null(), 1);
}

/// The tabs shown: Form (when a form is open), Find (when supported), Document.
fn tabs(p: &Pane) -> Vec<(Tab, String)> {
    let mut out = Vec::new();
    if let Some(form) = &p.form {
        out.push((Tab::Form, crate::localization::text(form.title.trim_end_matches(['…', '.']))));
    }
    if p.find_supported {
        out.push((Tab::Find, crate::localization::text("Find")));
    }
    out.push((Tab::Document, crate::localization::text("Document")));
    out
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(hwnd, &mut ps);
    let palette = chrome::palette();
    let mut rect: RECT = zeroed();
    GetClientRect(hwnd, &mut rect);
    chrome::fill(dc, &rect, palette.background);
    // 1 px separator on the document side.
    let line = RECT { left: rect.left, top: rect.top, right: rect.left + 1, bottom: rect.bottom };
    chrome::fill(dc, &line, palette.separator);
    // Section switches are underline tabs: the selected label in the accent with a 3 px bar beneath, a 1 px
    // divider under the row.
    let titles = PANE.with(|p| p.borrow().as_ref().map(|p| (tabs(p), p.tab))).unwrap_or((Vec::new(), Tab::Document));
    let margin = px(hwnd, 10);
    let row = RECT { left: rect.left + 1, top: rect.top, right: rect.right, bottom: px(hwnd, 40) };
    chrome::fill(dc, &RECT { top: row.bottom - 1, ..row }, palette.separator);
    let dark = crate::theme::is_dark();
    let accent = chrome::accent_text(crate::native::current_accent(), dark);
    let font = chrome::font(px(hwnd, chrome::SMALL), 400);
    let selected_font = chrome::font(px(hwnd, chrome::SMALL), 600);
    let mut hits = Vec::new();
    let mut x = margin;
    for (tab, title) in titles.0.iter() {
        let on = *tab == titles.1;
        let width = (chrome::measure(hwnd, if on { selected_font } else { font }, title).cx + px(hwnd, 24)).min((row.right - margin - x).max(px(hwnd, 24)));
        let r = RECT { left: x, top: row.top, right: x + width, bottom: row.bottom };
        if on {
            let bar = RECT { left: r.left + px(hwnd, 4), top: r.bottom - px(hwnd, 3), right: r.right - px(hwnd, 4), bottom: r.bottom };
            chrome::fill(dc, &bar, accent);
        }
        chrome::text(dc, RECT { bottom: r.bottom - px(hwnd, 2), ..r }, title, if on { accent } else { palette.secondary }, if on { selected_font } else { font }, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
        hits.push((*tab, r));
        x = r.right;
    }
    with(|p| p.tabs = hits);
    EndPaint(hwnd, &ps);
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if let Some(result) = crate::theme::handle(h, m, w, l) {
        return result;
    }
    match m {
        WM_PAINT => {
            paint(h);
            0
        }
        WM_ERASEBKGND => 1,
        WM_SIZE => {
            rebuild_keep_values();
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = ((l & 0xffff) as i16 as i32, ((l >> 16) & 0xffff) as i16 as i32);
            let hit = with(|p| p.tabs.iter().find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|t| t.0)).flatten();
            if let Some(tab) = hit {
                if with(|p| p.tab).unwrap() == Tab::Form && tab != Tab::Form {
                    rebuild_keep_values();
                }
                select(tab);
            }
            0
        }
        WM_TIMER if w == LIVE_TIMER => {
            let parent = with(|p| p.parent).unwrap();
            flush_live(h, parent);
            0
        }
        WM_COMMAND => {
            let id = w & 0xffff;
            let code = (w >> 16) as u32;
            let (parent, asking, live) = with(|p| (p.parent, p.asking.is_some(), p.form.as_ref().is_some_and(|f| f.live))).unwrap();
            match id {
                PRIMARY | SECONDARY if code == BN_CLICKED && !asking && with(|p| p.tab == Tab::Find).unwrap_or(false) => {
                    // Enter on the Find tab is Find Next; Esc goes back to the document.
                    if id == PRIMARY {
                        PostMessageW(parent, WM_COMMAND, FIND_NEXT as usize, 0);
                    } else {
                        PostMessageW(parent, WM_COMMAND, CLOSED as usize, 0);
                    }
                }
                PRIMARY | SECONDARY if code == BN_CLICKED => {
                    if asking {
                        let answer = if id == PRIMARY { Some(values()) } else { None };
                        with(|p| p.asking = Some(Some(answer)));
                    } else if id == PRIMARY && !live {
                        PostMessageW(parent, WM_COMMAND, APPLY as usize, 0);
                    } else {
                        if live && id == PRIMARY {
                            flush_live(h, parent);
                            if with(|p| p.error.is_some()) == Some(true) {
                                return 0;
                            }
                        }
                        close_form();
                        PostMessageW(parent, WM_COMMAND, CLOSED as usize, 0);
                    }
                }
                REPLACE_BUTTON if code == BN_CLICKED => {
                    PostMessageW(parent, WM_COMMAND, REPLACE_ALL as usize, 0);
                }
                NEXT_BUTTON | PREVIOUS_BUTTON | REPLACE_ONE_BUTTON if code == BN_CLICKED => {
                    let posted = match id {
                        NEXT_BUTTON => FIND_NEXT,
                        PREVIOUS_BUTTON => FIND_PREVIOUS,
                        _ => REPLACE_ONE,
                    };
                    PostMessageW(parent, WM_COMMAND, posted as usize, 0);
                }
                _ if (OPTION_FIRST..OPTION_FIRST + 3).contains(&id) && code == BN_CLICKED => {
                    let checked = SendMessageW(l as HWND, BM_GETCHECK, 0, 0) as u32 == BST_CHECKED;
                    with(|p| p.find_options[id - OPTION_FIRST] = checked);
                }
                FIND_FIELD | REPLACE_FIELD if code == EN_CHANGE => {
                    let text = text_of(l as HWND);
                    with(|p| if id == FIND_FIELD { p.find.0 = text } else { p.find.1 = text });
                }
                _ if id >= FIELD_FIRST && live && !asking && (code == EN_CHANGE || code == CBN_SELCHANGE || code == CBN_EDITCHANGE) => {
                    // Ignore notifications from controls being built or another tab.
                    if with(|p| p.tab == Tab::Form && p.fields.contains(&(l as HWND))) == Some(true) {
                        with(|p| p.live_pending = true);
                        SetTimer(h, LIVE_TIMER, 250, None);
                    }
                }
                _ => {}
            }
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}
