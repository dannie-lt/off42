use crate::{wide, App};
use std::{
    cell::{Cell, RefCell},
    ffi::OsString,
    mem::{size_of, zeroed},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{
        Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED},
        LibraryLoader::{GetModuleHandleW, LoadLibraryW},
        Memory::{GlobalLock,GlobalUnlock,GlobalSize},
        SystemServices::{SS_CENTER, SS_CENTERIMAGE, SS_ENDELLIPSIS, SS_LEFT, SS_NOPREFIX, SS_NOTIFY},
    },
    UI::{
        Controls::{Dialogs::*, *},
        HiDpi::*,
        Input::KeyboardAndMouse::{
            EnableWindow, IsWindowEnabled, GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, VK_CONTROL,
            TrackMouseEvent, TRACKMOUSEEVENT, TME_LEAVE, VK_MENU, VK_RETURN, VK_SHIFT, VK_TAB,
        },
        Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, ShellExecuteW, DefSubclassProc, SetWindowSubclass, RemoveWindowSubclass},
        WindowsAndMessaging::*,
    },
};
#[path = "presenter.rs"]
mod presenter;
#[path = "start_window.rs"]
mod start_window;
const OPEN: u16 = 1;
const SAVE: u16 = 2;
// Host-only IDs stay outside the applications’ 10+ command range.
const SAVE_AS: u16 = 65507;
const EXIT: u16 = 3;
const UNDO: u16 = 4;
const REDO: u16 = 5;
const ABOUT: u16 = 6;
const FIND: u16 = 7;
const REPLACE: u16 = 8;
const NEW: u16 = 9;
const LIST: usize = 100;
const EDIT: usize = 101;
const TABLE: usize = 102;
const TOOLBAR_MORE: u16 = 65520;
const CANCEL_OPEN: u16 = 65519;
const CREATE_BARCODE: u16 = 65517;
const IMPORT_MARK: u16 = 65516;
const INSERT_MARK: u16 = 65515;
const CREATE_SIGNATURE: u16 = 65498;
const CREATE_STAMP: u16 = 65497;
const LEARN_SIGNATURE: u16 = 65499;
const EXPORT_TECHNICAL: u16 = 65514;
const CONFIGURE_CALIBRATION: u16 = 65513;
const TOGGLE_CALIBRATION: u16 = 65512;
const CALIBRATION_SHEET: u16 = 65511;
const TOGGLE_PROOFING: u16 = 65510;
const INSERT_TECHNICAL: u16 = 65509;
const EDIT_TECHNICAL: u16 = 65508;
const NEW_WINDOW: u16 = 65506;
const RECOVER_DOCUMENT:u16=65505;
const CHECK_SPELLING:u16=65504;
const TOGGLE_SIDEBAR:u16=65503;
const TOGGLE_TOOLBAR:u16=65502;
const TOGGLE_STATUS:u16=65501;
/// Control id of the formula-bar name box.
const NAME_BOX: u16 = 104;
const TOGGLE_RULERS:u16=65500;
const TOGGLE_PRINT_LAYOUT: u16 = 65496;
const LANGUAGE_FIRST: u16 = 64000;
/// File > Save As > one entry per save format.
const SAVE_AS_FORMAT_FIRST: u16 = 63800;
const RECENT_FIRST: u16 = 62000;
const CLEAR_RECENTS: u16 = RECENT_FIRST + crate::recents::LIMIT as u16;
struct AsyncOpen {
    path: PathBuf,
    phase: AsyncOpenPhase,
}
enum AsyncOpenPhase {
    Loading,
    Checking {
        expected: suite42_core::session::FileIdentity,
        result: std::sync::mpsc::Receiver<std::io::Result<suite42_core::session::FileIdentity>>,
    },
}
struct State {
    app: Box<dyn App>,
    calibrate_print: bool,
    panels:crate::window_layout::Panels,
    deferred_commands: Vec<(u16, u16)>,
    close_confirmed: bool,
    recovery:Option<crate::recovery::Journal>,
    recovery_last:std::time::Instant,
    recovery_unsaved:bool,
    recovered_copy:Option<crate::recovery::Claim>,
    recovery_error:Option<String>,
    path: Option<PathBuf>,
    session: suite42_core::session::DocumentSession,
    async_open: Option<AsyncOpen>,
    hwnd: HWND,
    list: HWND,
    table: HWND,
    edit: HWND,
    canvas: HWND,
    status: HWND,
    /// Formula-bar name box (XLS42): the active cell or the selected range, as a native static control.
    name_box: HWND,
    menu: HMENU,
    recent_menu: HMENU,
    recent_paths: Vec<PathBuf>,
    grid_cache: Option<Vec<Vec<String>>>,
    sparse_grid:Option<crate::SparseTable>,
    toolbar: Vec<(u16, HWND)>,
    toolbar_more: HWND,
    /// The app's primary command as an accent pill at the right end of the toolbar strip (`App::toolbar_primary`).
    toolbar_primary: HWND,
    /// Per toolbar button: English source title, icon and group (host, app actions, app commands).
    toolbar_info: Vec<(&'static str, Option<crate::chrome::Icon>, u8)>,
    /// Primary Save pill in the title row.
    save_button: HWND,
    /// "+" beside the sheet tabs (XLS42).
    sheet_add: HWND,
    tooltip: HWND,
    frame: ChromeFrame,
    ruler_horizontal: HWND,
    ruler_vertical: HWND,
    ruler_format: Option<(crate::PrintGeometry, u16, i32, i32, i32)>,
    presentation_placement: Option<(isize, WINDOWPLACEMENT)>,
    presenter: Option<presenter::Controls>,
    /// Host zoom of the document (View › Zoom, status-bar zoom): `None` fits the window or shows 100 %.
    zoom: Option<f64>,
    /// Status-bar zoom controls: Zoom Out, the percentage (Actual Size), Zoom In.
    zoom_buttons: [HWND; 3],
}
/// Areas of the main window painted by the host rather than by child controls.
#[derive(Clone, Default)]
struct ChromeFrame {
    title: RECT,
    strip: Option<RECT>,
    /// The tool groups in the strip: each a rounded group (radius 8) behind its buttons.
    groups: Vec<RECT>,
    sidebar_line: Option<RECT>,
    formula: Option<RECT>,
    name_box: Option<RECT>,
    footer_line: Option<RECT>,
    /// Sheet-tab bar (XLS42): the last strip of the window; the status chip sits at its right end.
    tab_bar: Option<RECT>,
    /// Rounded status chip at the right end of the tab bar, when the spreadsheet has something to report.
    status_chip: Option<RECT>,
    /// The app's caption in the toolbar strip, before its primary pill (LBL42: the sheet or the printer).
    caption: Option<RECT>,
    /// The line between the document and the inspector.
    inspector_line: Option<RECT>,
    /// The line above the status bar.
    status_line: Option<RECT>,
}
impl State {
    fn dirty(&self) -> bool {
        self.app.dirty() || self.recovery_unsaved
    }
    fn status_text(&self) -> String {
        let extra = if self.async_open.is_some() {
            Some(crate::localization::text("Opening… (Esc to cancel)"))
        } else if let Some(error) = &self.recovery_error {
            Some(format!("{}: {error}", crate::localization::text("Recovery")))
        } else if self.recovery_unsaved {
            Some(crate::localization::text("Recovered copy; save to keep your changes"))
        } else {
            self.page_status()
        };
        // An empty app status (a spreadsheet with nothing to report) leaves no stray separator.
        // The status bar owns the file state: "Modified" appears here and never in the title.
        let modified = if self.dirty() { crate::localization::text("Modified") } else { String::new() };
        // The app's status badge (`App::status_badge`) follows its status text; clicking the status opens it.
        let badge = self.app.status_badge().map(|b| b.plain_text()).unwrap_or_default();
        [self.app.status(), badge, extra.unwrap_or_default(), modified]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }
    /// Name box text: the active cell, or the selected range ("B2:D5").
    fn name_box_text(&self) -> String {
        let label = |row: usize, col: usize| format!("{}{}", crate::grid::col_label(col), self.app.grid_row_label(row));
        match self.app.grid_selection() {
            Some(r) if r.top != r.bottom || r.left != r.right => {
                format!("{}:{}", label(r.top, r.left), label(r.bottom, r.right))
            }
            _ => self.app.selected_cell().map(|(row, col)| label(row, col)).unwrap_or_default(),
        }
    }
    fn page_status(&self) -> Option<String> {
        if !self.app.uses_rich_edit() || self.edit.is_null() {
            return None;
        }
        let caret = unsafe { crate::rich_edit::selection(self.edit) }.1;
        crate::rich_pages::status(crate::rich_pages::layout().as_ref(), caret)
    }
    fn clear_recovery(&mut self) {
        self.recovery_unsaved = false;
        if let Some(journal) = self.recovery.as_mut() {
            if let Err(error) = journal.clear() {
                self.recovery_error = Some(error);
            }
        }
        if let Some(copy) = self.recovered_copy.take() {
            if let Err(error) = copy.discard() {
                self.recovery_error = Some(error);
            }
        }
    }
}
unsafe fn poll_recovery() {
    let previous = STATE.with(|slot| {
        slot.borrow()
            .as_ref()
            .and_then(|state| state.recovery_error.clone())
    });
    STATE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(state) = slot.as_mut() else {
            return;
        };
        if !state.app.supports_recovery() {
            return;
        }
        if let Some(journal) = state.recovery.as_mut() {
            while let Some(result) = journal.poll() {
                state.recovery_error = result.err();
            }
        }
        if !state.dirty() {
            if let Some(journal) = state.recovery.as_mut() {
                if let Err(error) = journal.clear() {
                    state.recovery_error = Some(error);
                }
            }
            return;
        }
        let delay = std::env::var("OFF42_RECOVERY_INTERVAL_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(30000)
            .clamp(1000, 30000);
        if state.recovery_last.elapsed() < std::time::Duration::from_millis(delay)
            || state.async_open.is_some()
        {
            return;
        }
        state.recovery_last = std::time::Instant::now();
        let result = (|| -> Result<(), String> {
            let Some(snapshot) = state.app.recovery_snapshot()? else {
                return Ok(());
            };
            if state.recovery.is_none() {
                let root =
                    crate::recovery::directory().ok_or("Local recovery storage is unavailable")?;
                state.recovery = Some(crate::recovery::Journal::start(&root, state.app.name())?);
            }
            let origin = state.path.clone().or_else(|| {
                state
                    .recovered_copy
                    .as_ref()
                    .and_then(|copy| copy.origin().map(Path::to_path_buf))
            });
            state.recovery.as_mut().unwrap().record(snapshot, origin)?;
            Ok(())
        })();
        if let Err(error) = result {
            state.recovery_error = Some(error);
        }
    });
    if STATE.with(|slot| {
        slot.borrow()
            .as_ref()
            .and_then(|state| state.recovery_error.clone())
    }) != previous
    {
        update_caption();
    }
}
unsafe fn recover_document(hwnd: HWND) -> Result<(), String> {
    let (app, supported) = STATE.with(|slot| {
        let slot = slot.borrow();
        let state = slot.as_ref().unwrap();
        (state.app.name(), state.app.supports_recovery())
    });
    if !supported {
        return Ok(());
    }
    let root = crate::recovery::directory().ok_or("Local recovery storage is unavailable")?;
    let copies = crate::recovery::copies(&root, app);
    if copies.is_empty() {
        msg(
            hwnd,
            &crate::localization::text("No recovery copies are available."),
            MB_OK | MB_ICONINFORMATION,
        );
        return Ok(());
    }
    let choices = copies
        .iter()
        .enumerate()
        .map(|(index, copy)| format!("{}. {}", index + 1, copy.title()))
        .collect::<Vec<_>>();
    let request = crate::InputRequest {
        title: "Recover Unsaved Document",
        fields: vec![
            ("Recovery copy", choices[0].clone()),
            ("Action", "Recover".into()),
        ],
    };
    let Some(values) = crate::prompt::show_choices(
        hwnd,
        &request,
        false,
        false,
        &[
            (0, choices.clone()),
            (1, vec!["Recover".into(), "Delete Recovery Copy".into()]),
        ],
    ) else {
        return Ok(());
    };
    let index = choices
        .iter()
        .position(|v| v == &values[0])
        .ok_or("Choose a recovery copy")?;
    if values[1] == "Delete Recovery Copy" {
        copies[index].discard()?;
        return Ok(());
    }
    if values[1] != "Recover" {
        return Err("Choose a recovery action".into());
    }
    let claim=copies[index].acquire()?;
    if !confirm(hwnd) {
        return Ok(());
    }
    let allowed = STATE.with(|slot| {
        let slot = slot.borrow();
        let app = &slot.as_ref().unwrap().app;
        app.recovery_extensions().iter().any(|extension|extension.eq_ignore_ascii_case(claim.extension()))||app.open_formats()
            .iter()
            .chain(app.save_formats().iter())
            .any(|format| {
                format
                    .extensions
                    .iter()
                    .any(|extension| extension.eq_ignore_ascii_case(claim.extension()))
            })
    });
    if !allowed {
        return Err("This recovery format is unavailable in this application".into());
    }
    let path = claim.materialize()?;
    cancel_pending_open();
    STATE.with(|slot| -> Result<(), String> {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut().unwrap();
        state.app.open(&path)?;
        state.clear_recovery();
        state.path = None;
        state.session = Default::default();
        state.recovery_unsaved = true;
        state.recovered_copy = Some(claim);
        state.recovery_error = None;
        state.recovery_last = std::time::Instant::now() - std::time::Duration::from_secs(30);
        Ok(())
    })?;
    refresh();
    Ok(())
}

thread_local! { static STATE:RefCell<Option<State>>=const { RefCell::new(None) }; static REFRESHING:Cell<bool>=const {Cell::new(false)}; static DRAGGING:Cell<bool>=const {Cell::new(false)}; static POLL_MS:Cell<u32>=const {Cell::new(100)}; }

/// A message box. English source text is translated here, so every caller's message follows the interface
/// language; text that is already translated (or not in the catalog) is shown as it is.
unsafe fn msg(hwnd: HWND, s: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    MessageBoxW(hwnd, wide(&crate::localization::text(s)).as_ptr(), wide("off42").as_ptr(), flags)
}
pub(crate) unsafe fn pick_folder(hwnd: HWND, title: &str) -> Option<String> {
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::HWND as WinHwnd,
            System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
            UI::Shell::{
                FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
                FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
            },
        },
    };
    let initialized = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
    if initialized < 0 {
        return None;
    }
    let result = (|| -> windows::core::Result<String> {
        let picker: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let flags = picker.GetOptions()?
            | FOS_PICKFOLDERS
            | FOS_FORCEFILESYSTEM
            | FOS_PATHMUSTEXIST
            | FOS_NOCHANGEDIR;
        picker.SetOptions(flags)?;
        let title = wide(&crate::localization::text(title));
        picker.SetTitle(PCWSTR(title.as_ptr()))?;
        picker.Show(Some(WinHwnd(hwnd)))?;
        let item = picker.GetResult()?;
        let path = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let result = path.to_string();
        CoTaskMemFree(path.0.cast());
        Ok(result?)
    })()
    .ok();
    CoUninitialize();
    result
}
unsafe fn pick_multiple_files(hwnd:HWND,action:crate::FileAction)->Result<Option<Vec<PathBuf>>,String>{
    use windows::{core::PCWSTR,Win32::{Foundation::HWND as WinHwnd,System::Com::{CoCreateInstance,CLSCTX_INPROC_SERVER},UI::Shell::{Common::COMDLG_FILTERSPEC,FileOpenDialog,IFileOpenDialog,FOS_ALLOWMULTISELECT,FOS_FORCEFILESYSTEM,FOS_PATHMUSTEXIST,FOS_FILEMUSTEXIST,FOS_NOCHANGEDIR,FOS_DONTADDTORECENT,SIGDN_FILESYSPATH}}};
    if CoInitializeEx(null(),COINIT_APARTMENTTHREADED as u32)<0{return Err("Could not initialize the Windows file picker".into());}
    let result=(||->Result<Option<Vec<PathBuf>>,String>{
        let result=(||->windows::core::Result<Option<Vec<PathBuf>>>{
            let picker:IFileOpenDialog=CoCreateInstance(&FileOpenDialog,None,CLSCTX_INPROC_SERVER)?;
            picker.SetOptions(picker.GetOptions()?|FOS_ALLOWMULTISELECT|FOS_FORCEFILESYSTEM|FOS_PATHMUSTEXIST|FOS_FILEMUSTEXIST|FOS_NOCHANGEDIR|FOS_DONTADDTORECENT)?;
            let(title,format,pattern)=(wide(&crate::localization::text(action.title)),wide(&crate::localization::text(action.format)),wide(action.pattern));
            picker.SetTitle(PCWSTR(title.as_ptr()))?;picker.SetFileTypes(&[COMDLG_FILTERSPEC{pszName:PCWSTR(format.as_ptr()),pszSpec:PCWSTR(pattern.as_ptr())}])?;
            match picker.Show(Some(WinHwnd(hwnd))){Err(e)if e.code().0 as u32==0x800704c7=>return Ok(None),result=>result?,}
            let items=picker.GetResults()?;let mut paths=Vec::new();let count=items.GetCount()?;
            if count>128{return Err(windows::core::Error::new(windows::core::HRESULT(0x80070057u32 as i32),"Choose at most 128 files"));}
            for index in 0..count{let path=items.GetItemAt(index)?.GetDisplayName(SIGDN_FILESYSPATH)?;paths.push(PathBuf::from(OsString::from_wide(path.as_wide())));CoTaskMemFree(path.0.cast());}Ok(Some(paths))
        })();result.map_err(|e|format!("Could not select input files: {e}"))
    })();CoUninitialize();result
}

unsafe fn dialog(
    hwnd: HWND,
    save: bool,
    ext: &str,
    format: &str,
    pattern: &str,
) -> Option<PathBuf> {
    file_dialog(hwnd, save, ext, format, pattern, None, None)
}
unsafe fn file_dialog(
    hwnd: HWND,
    save: bool,
    ext: &str,
    format: &str,
    pattern: &str,
    private_title: Option<&str>,
    suggested_name: Option<&str>,
) -> Option<PathBuf> {
    let mut buf = vec![0u16; 32768];
    if let Some(name) = suggested_name.filter(|_| save) {
        let name = wide(&format!("{name}.{ext}"));
        if name.len() <= buf.len() {
            buf[..name.len()].copy_from_slice(&name);
        }
    }
    let filter: Vec<u16> = format!("{format}\0{pattern}\0\0").encode_utf16().collect();
    let extw = wide(ext);
    let mut f: OPENFILENAMEW = zeroed();
    f.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    f.hwndOwner = hwnd;
    f.lpstrFilter = filter.as_ptr();
    f.lpstrFile = buf.as_mut_ptr();
    f.nMaxFile = buf.len() as u32;
    f.lpstrDefExt = extw.as_ptr();
    f.Flags = OFN_EXPLORER
        | OFN_NOCHANGEDIR
        | OFN_PATHMUSTEXIST
        | if save { 0 } else { OFN_FILEMUSTEXIST };
    let title;
    if let Some(name) = private_title {
        title = wide(&crate::localization::text(name));
        f.lpstrTitle = title.as_ptr();
        f.Flags |= OFN_DONTADDTORECENT;
    }
    if (if save {
        GetSaveFileNameW(&mut f)
    } else {
        GetOpenFileNameW(&mut f)
    }) == 0
    {
        return None;
    }
    let n = buf.iter().position(|&x| x == 0).unwrap_or(buf.len());
    Some(PathBuf::from(OsString::from_wide(&buf[..n])))
}
unsafe fn format_dialog(
    hwnd: HWND,
    formats: &[crate::FileFormat],
    save: bool,
) -> Option<(PathBuf, usize)> {
    format_dialog_from(hwnd, formats, save, 0, None)
}
/// File dialog over `formats` with the filter at `preferred` selected first.
unsafe fn format_dialog_from(
    hwnd: HWND,
    formats: &[crate::FileFormat],
    save: bool,
    preferred: usize,
    suggested_stem: Option<&str>,
) -> Option<(PathBuf, usize)> {
    let mut buf = vec![0u16; 32768];
    let preferred = preferred.min(formats.len().saturating_sub(1));
    let default_ext = wide(formats.get(preferred).and_then(|f| f.extensions.first()).copied().unwrap_or(""));
    if let Some(stem) = suggested_stem.filter(|_| save) {
        let ext = formats.get(preferred).and_then(|f| f.extensions.first()).copied().unwrap_or("");
        let name = wide(&if ext.is_empty() { stem.to_owned() } else { format!("{stem}.{ext}") });
        if name.len() <= buf.len() {
            buf[..name.len()].copy_from_slice(&name);
        }
    }
    let mut filter = Vec::new();
    for format in formats {
        let pattern = format
            .extensions
            .iter()
            .map(|e| crate::text_editor::extension_pattern(e))
            .collect::<Vec<_>>()
            .join(";");
        filter.extend(crate::localization::text(format.title).encode_utf16());
        filter.push(0);
        filter.extend(pattern.encode_utf16());
        filter.push(0);
    }
    filter.push(0);
    let mut f: OPENFILENAMEW = zeroed();
    f.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    f.hwndOwner = hwnd;
    f.lpstrFilter = filter.as_ptr();
    f.nFilterIndex = preferred as u32 + 1;
    // With a default extension the dialog swaps the name's extension when another format is chosen.
    if save && default_ext.len() > 1 {
        f.lpstrDefExt = default_ext.as_ptr();
    }
    f.lpstrFile = buf.as_mut_ptr();
    f.nMaxFile = buf.len() as u32;
    f.Flags = OFN_EXPLORER
        | OFN_NOCHANGEDIR
        | OFN_PATHMUSTEXIST
        | if save { 0 } else { OFN_FILEMUSTEXIST };
    if (if save {
        GetSaveFileNameW(&mut f)
    } else {
        GetOpenFileNameW(&mut f)
    }) == 0
    {
        return None;
    }
    let index = (f.nFilterIndex as usize)
        .saturating_sub(1)
        .min(formats.len() - 1);
    let n = buf.iter().position(|&x| x == 0).unwrap_or(buf.len());
    let mut path = PathBuf::from(OsString::from_wide(&buf[..n]));
    if save && path.extension().is_none() {
        if let Some(ext) = formats[index].extensions.first() {
            path.set_extension(ext);
        }
    }
    Some((path, index))
}
unsafe fn save(hwnd: HWND) -> bool {
    save_mode(hwnd, false)
}
unsafe fn save_mode(hwnd: HWND, save_as: bool) -> bool {
    save_in_format(hwnd, save_as, None)
}
/// Save, or Save As with the dialog opened on the format `preferred` (an id from `save_formats`).
unsafe fn save_in_format(hwnd: HWND, save_as: bool, preferred: Option<&'static str>) -> bool {
    let opt_in = STATE.with(|s| !s.borrow().as_ref().unwrap().app.save_formats().is_empty());
    let saved = if opt_in {
        save_snapshot(hwnd, save_as, preferred)
    } else {
        legacy_save(hwnd)
    };
    if saved {
        notify_saved(hwnd);
    }
    saved
}
unsafe fn save_snapshot(hwnd: HWND, save_as: bool, preferred: Option<&'static str>) -> bool {
    use suite42_core::session::{publish_bundle, FileIdentity};
    let (mut formats, existing, recovery_extension) = STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref().unwrap();
        (s.app.save_formats(), s.session.location().cloned(),s.recovered_copy.as_ref().map(|copy|copy.extension().to_owned()))
    });
    if existing.is_none(){if let Some(extension)=recovery_extension{
        if let Some(index)=formats.iter().position(|format|format.extensions.iter().any(|value|value.eq_ignore_ascii_case(&extension))){formats.swap(0,index);}
    }}
    if formats.is_empty() {
        return false;
    }
    let can_save_in_place = STATE.with(|s| s.borrow().as_ref().unwrap().app.can_save_in_place());
    let selected = if !save_as && can_save_in_place {
        existing
            .as_ref()
            .and_then(|l| formats.iter().position(|f| f.id == l.format))
    } else {
        None
    };
    let mut note_shown = false;
    let (path, index) = if let (Some(location), Some(index)) = (&existing, selected) {
        (location.path.clone(), index)
    } else {
        // Save As opens on the document's current format, named after its file.
        let first = preferred
            .and_then(|id| formats.iter().position(|f| f.id == id))
            .or_else(|| existing.as_ref().and_then(|l| formats.iter().position(|f| f.id == l.format)))
            .unwrap_or(0);
        let stem = existing.as_ref().and_then(|l| l.path.file_stem()).map(|s| s.to_string_lossy().into_owned());
        // Every format's loss note is computed before the dialog runs its message loop, so the dialog's events never
        // borrow the app; the dialog shows the chosen format's note under the file name.
        let mut notes = STATE.with(|s| {
            let s = s.borrow();
            let s = s.as_ref().unwrap();
            crate::save_dialog::format_notes(&formats, |id| {
                s.app.save_format_note(id, existing.as_ref().map(|l| l.path.as_path()))
            })
        });
        // Save As converts: the formats the app's file actions write (former exports) are file types here too.
        let actions: Vec<&'static crate::FileAction> =
            STATE.with(|s| s.borrow().as_ref().unwrap().app.file_actions().iter().filter(|a| a.save).collect());
        let mut types = formats.clone();
        for &action in &actions {
            types.push(crate::FileFormat { id: "", title: action_format_title(action.title), extensions: std::slice::from_ref(&action.extension) });
            notes.push(None);
        }
        match crate::save_dialog::show(hwnd, &types, first, stem.as_deref(), notes) {
            Ok(Some((path, index))) if index >= formats.len() => {
                let action = *actions[index - formats.len()];
                let id = action.id;
                let path = if path.exists() && !STATE.with(|s| s.borrow().as_ref().unwrap().app.file_action_uses_prefix(id)) {
                    msg(hwnd, &crate::localization::text("A file with this name already exists. Exports never replace files; choose a new name."), MB_OK | MB_ICONWARNING);
                    return false;
                } else {
                    path
                };
                run_file_action_flow(hwnd, id, action, Some(path));
                return false;
            }
            Ok(Some(v)) => {
                note_shown = true;
                v
            }
            Ok(None) => return false,
            // Without the Common Item Dialog the old dialog is used, and the note is asked after it.
            Err(()) => match format_dialog_from(hwnd, &formats, true, first, stem.as_deref()) {
                Some(v) => v,
                None => return false,
            },
        }
    };
    let format = &formats[index];
    // The fallback dialog has no room for what the chosen format will not keep; ask before anything is written.
    let note = STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref().unwrap();
        if selected.is_some() || note_shown { None } else { s.app.save_format_note(format.id, existing.as_ref().map(|l| l.path.as_path())) }
    });
    if let Some(note) = note {
        let question = format!("{note}\n\n{}", crate::localization::text("Save in this format?"));
        if msg(hwnd, &question, MB_OKCANCEL | MB_ICONINFORMATION) != IDOK {
            return false;
        }
    }
    let writes_copy = STATE.with(|s| s.borrow().as_ref().unwrap().app.save_writes_copy(format.id));
    if crate::recovery::directory().is_some_and(|root|crate::recovery::owns_destination(&root,&path)){
        msg(hwnd,&crate::localization::text("Choose a save destination outside the automatic recovery folder."),MB_OK|MB_ICONWARNING);return false;
    }
    if !crate::text_editor::extension_matches(format.extensions, &path) {
        msg(
            hwnd,
            "The file extension does not match the selected format.",
            MB_OK | MB_ICONWARNING,
        );
        return false;
    }
    let is_current = existing.as_ref().is_some_and(|l| l.path == path);
    let expected = if is_current {
        existing.as_ref().map(|l| l.identity.clone())
    } else {
        None
    };
    let expected = if path.exists() {
        let actual = match FileIdentity::read(&path) {
            Ok(i) => i,
            Err(e) => {
                msg(hwnd, &e.to_string(), MB_OK | MB_ICONERROR);
                return false;
            }
        };
        if expected.as_ref() != Some(&actual) {
            if msg(
                hwnd,
                "This file exists or has changed since it was opened. Replace it?",
                MB_YESNO | MB_ICONWARNING,
            ) != IDYES
            {
                return false;
            }
            Some(actual)
        } else {
            expected
        }
    } else if expected.is_some() {
        if msg(
            hwnd,
            "The original file was removed. Recreate it?",
            MB_YESNO | MB_ICONWARNING,
        ) != IDYES
        {
            return false;
        }
        None
    } else {
        None
    };
    let snapshot = STATE.with(|s| {
        s.borrow_mut()
            .as_mut()
            .unwrap()
            .app
            .save_bundle_to(format.id, &path, is_current)
    });
    let (revision, bundle) = match snapshot {
        Ok(Some(v)) => v,
        Ok(None) => {
            msg(
                hwnd,
                "This document cannot be saved in that format.",
                MB_OK | MB_ICONERROR,
            );
            return false;
        }
        Err(e) => {
            msg(hwnd, &e, MB_OK | MB_ICONERROR);
            return false;
        }
    };
    if let Err(e) = publish_bundle(&path, &bundle, expected.as_ref()) {
        msg(hwnd, &e.to_string(), MB_OK | MB_ICONERROR);
        return false;
    }
    if writes_copy {
        // DOC42's PDF: the window stays on its own file, unsaved changes included.
        notify_saved_as(hwnd, Some(&path));
        return false;
    }
    let result = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut().unwrap();
        let result = s
            .session
            .published(path.clone(), format.id.into(), revision);
        if result.is_ok() {
            s.app.saved_snapshot(revision);
            s.clear_recovery();
            s.path = Some(path);
        }
        result
    });
    if let Err(e) = result {
        msg(hwnd, &e.to_string(), MB_OK | MB_ICONERROR);
        return false;
    }
    remember_current_document();
    true
}
unsafe fn legacy_save(hwnd: HWND) -> bool {
    let (ext, fmt) = STATE.with(|s| {
        let s = s.borrow();
        let a = &s.as_ref().unwrap().app;
        (a.extension(), a.format_name())
    });
    loop {
        let Some(p) = dialog(hwnd, true, ext, fmt, &format!("*.{ext}")) else {
            return false;
        };
        if p.extension()
            .and_then(|x| x.to_str())
            .is_none_or(|x| !x.eq_ignore_ascii_case(ext))
        {
            msg(
                hwnd,
                &format!("Choose a .{ext} file name."),
                MB_OK | MB_ICONWARNING,
            );
            continue;
        }
        if p.exists() {
            msg(
                hwnd,
                "Choose a new file name; existing files cannot be overwritten.",
                MB_OK | MB_ICONWARNING,
            );
            continue;
        }
        let r = STATE.with(|s| {
            let mut s = s.borrow_mut();
            let s = s.as_mut().unwrap();
            let r = s.app.save(&p);
            if r.is_ok() {
                s.clear_recovery();
                s.path = Some(p)
            }
            r
        });
        match r {
            Ok(()) => {
                remember_current_document();
                return true;
            }
            Err(e) => {
                msg(hwnd, &e, MB_OK | MB_ICONERROR);
                return false;
            }
        }
    }
}
unsafe fn confirm(hwnd: HWND) -> bool {
    if !STATE.with(|s| s.borrow().as_ref().unwrap().dirty()) {
        return true;
    }
    match msg(
        hwnd,
        "Save changes before continuing?",
        MB_YESNOCANCEL | MB_ICONWARNING,
    ) {
        IDYES => save(hwnd),
        IDNO => true,
        _ => false,
    }
}
unsafe fn refresh() {
    let (
        hwnd,
        list,
        table,
        edit,
        canvas,
        status,
        menu,
        title,
        items,
        text,
        info,
        undo,
        redo,
        visible,
        readonly,
        image,
        grid,
        sparse,
    ) = STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref().unwrap();
        (
            s.hwnd,
            s.list,
            s.table,
            s.edit,
            s.canvas,
            s.status,
            s.menu,
            // Windows 11 title: "File — DOC42"; the Modified state is shown only in the status bar.
            format!(
                "{} — {}",
                s.path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| crate::localization::text("Untitled")),
                s.app.name()
            ),
            s.app
                .grid_sheets()
                .map(|v| v.0)
                .unwrap_or_else(|| s.app.items()),
            s.app.text(),
            s.status_text(),
            s.app.can_undo(),
            s.app.can_redo(),
            s.app.list_visible(),
            s.app.text_readonly(),
            s.app.has_image() || s.app.canvas_scene().is_some() || s.app.page_view().is_some(),
            if s.app.uses_custom_grid(){None}else{s.app.table()},
            if s.app.uses_custom_grid(){s.app.sparse_table().or_else(||s.app.table().and_then(crate::SparseTable::from_dense))}else{None},
        )
    });
    let grid_visible=grid.is_some()||sparse.is_some();
    STATE.with(|s|s.borrow_mut().as_mut().unwrap().sparse_grid=sparse);
    REFRESHING.with(|x| x.set(true));
    SetWindowTextW(hwnd, wide(&title).as_ptr());
    SetWindowTextW(status, wide(&info).as_ptr());
    sync_spreadsheet_chrome(hwnd);
    let rich = STATE.with(|s| s.borrow().as_ref().unwrap().app.rich_text());
    let focus_rich = rich.is_some() && IsWindowVisible(edit) == 0;
    if let Some(rtf) = rich {
        let selection = if focus_rich {
            STATE
                .with(|s| s.borrow().as_ref().unwrap().app.rich_selection_to_restore())
                .unwrap_or_else(|| crate::rich_edit::selection(edit))
        } else {
            crate::rich_edit::selection(edit)
        };
        let _ = crate::rich_edit::load(edit, &rtf);
        text_editor_loaded(edit);
        crate::rich_edit::set_selection(edit, selection);
        crate::rich_pages::invalidate();
        // DOC42's text editor follows View > Wrap Lines; other documents wrap at the window edge.
        const EM_SETTARGETDEVICE: u32 = WM_USER + 72;
        let wrap = STATE.with(|s| s.borrow().as_ref().unwrap().app.source_editor().is_none_or(|e| e.wrap));
        SendMessageW(edit, EM_SETTARGETDEVICE, 0, if wrap { 0 } else { 1 });
    } else {
        SetWindowTextW(edit, wide(&text).as_ptr());
    }
    SendMessageW(edit, EM_SETREADONLY, readonly as usize, 0);
    SendMessageW(list, LB_RESETCONTENT, 0, 0);
    for item in items {
        SendMessageW(list, LB_ADDSTRING, 0, wide(&item).as_ptr() as isize);
    }
    let (selected, actions, can_save) = STATE.with(|s| {
        let s = s.borrow();
        let a = &s.as_ref().unwrap().app;
        (
            a.grid_sheets().map(|v| v.1).unwrap_or_else(|| a.selected()),
            a.actions()
                .iter()
                .chain(a.view_actions().iter())
                .map(|&(id, _)| (id, a.command_state(id)))
                .chain(
                    a.file_actions()
                        .iter()
                        .map(|action| (action.id, a.command_state(action.id))),
                )
                .chain(
                    a.command_specs()
                        .into_iter()
                        .map(|c| (c.id, a.command_state(c.id))),
                )
                .collect::<Vec<_>>(),
            a.can_save(),
        )
    });
    let file_enabled = STATE.with(|s| {
        let s = s.borrow();
        let a = &s.as_ref().unwrap().app;
        a.file_actions()
            .iter()
            .map(|f| (f.id, a.enabled(f.id)))
            .collect::<Vec<_>>()
    });
    for (id, enabled) in file_enabled {
        EnableMenuItem(
            menu,
            id as u32,
            MF_BYCOMMAND | if enabled { MF_ENABLED } else { MF_GRAYED },
        );
    }
    let can_insert_mark = STATE.with(|s| {
        let s = s.borrow();
        let app = &s.as_ref().unwrap().app;
        app.mark_file_action().map_or_else(
            || app.mark_canvas_size().is_some(),
            |id| app.command_state(id).enabled,
        )
    });
    EnableMenuItem(
        menu,
        INSERT_MARK as u32,
        MF_BYCOMMAND
            | if can_insert_mark {
                MF_ENABLED
            } else {
                MF_GRAYED
            },
    );
    let (insert_technical, edit_technical) = STATE.with(|state| {
        let state = state.borrow();
        let app = &state.as_ref().unwrap().app;
        (
            app.can_insert_technical_element(),
            !app.technical_targets().is_empty(),
        )
    });
    for (id, enabled) in [
        (INSERT_TECHNICAL, insert_technical),
        (EDIT_TECHNICAL, insert_technical && edit_technical),
    ] {
        EnableMenuItem(
            menu,
            id as u32,
            MF_BYCOMMAND | if enabled { MF_ENABLED } else { MF_GRAYED },
        );
    }
    let calibration_enabled = STATE.with(|state| state.borrow().as_ref().unwrap().calibrate_print);
    CheckMenuItem(
        menu,
        TOGGLE_CALIBRATION as u32,
        MF_BYCOMMAND
            | if calibration_enabled {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            },
    );
    let proofing = STATE.with(|state| {
        let state = state.borrow();
        let state = state.as_ref().unwrap();
        state.app.uses_rich_edit() && crate::rich_edit::proofing_enabled(state.edit)
    });
    CheckMenuItem(
        menu,
        TOGGLE_PROOFING as u32,
        MF_BYCOMMAND | if proofing { MF_CHECKED } else { MF_UNCHECKED },
    );
    let spelling_available=STATE.with(|slot|{
        let slot=slot.borrow();let state=slot.as_ref().unwrap();state.app.uses_rich_edit()&&!state.app.text_readonly()&&IsWindowVisible(state.edit)!=0&&state.async_open.is_none()
    });
    EnableMenuItem(menu,CHECK_SPELLING as u32,MF_BYCOMMAND|if spelling_available{MF_ENABLED}else{MF_GRAYED});
    let opening = STATE.with(|s| s.borrow().as_ref().is_some_and(|s| s.async_open.is_some()));
    EnableMenuItem(
        menu,
        CANCEL_OPEN as u32,
        MF_BYCOMMAND | if opening { MF_ENABLED } else { MF_GRAYED },
    );
    EnableMenuItem(
        menu,
        SAVE as u32,
        MF_BYCOMMAND | if can_save { MF_ENABLED } else { MF_GRAYED },
    );
    SendMessageW(list, LB_SETCURSEL, selected, 0);
    for (id, state) in actions {
        let state=effective_command_state(id,state);
        update_toolbar_command(id,state);
        EnableMenuItem(
            menu,
            id as u32,
            MF_BYCOMMAND | if state.enabled { MF_ENABLED } else { MF_GRAYED },
        );
        CheckMenuItem(
            menu,
            id as u32,
            MF_BYCOMMAND
                | if state.checked {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                },
        );
    }
    update_table(table, grid.as_deref());
    ShowWindow(table, if grid_visible { SW_SHOW } else { SW_HIDE });
    ShowWindow(
        list,
        if visible
            && (!grid_visible
                || STATE.with(|s| s.borrow().as_ref().unwrap().app.grid_sheets().is_some()))
        {
            SW_SHOW
        } else {
            SW_HIDE
        },
    );
    let inline = STATE.with(|s| {
        s.borrow()
            .as_ref()
            .unwrap()
            .app
            .inline_rich_rect()
            .is_some()
    });
    ShowWindow(edit, if image && !inline { SW_HIDE } else { SW_SHOW });
    if focus_rich && (!image || inline) {
        SetFocus(edit);
    }
    let pages_shown = IsWindowVisible(canvas) != 0;
    ShowWindow(canvas, if image { SW_SHOW } else { SW_HIDE });
    InvalidateRect(canvas, null(), 1);
    // DOC42: the status-bar view buttons, and the Pages view taking the keyboard when it opens.
    let (switch_segments, tooltip, pages, print_layout) = STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref().unwrap();
        let app = s.app.as_ref();
        // Pages | Continuous of a paginated document is the Print Layout desk on or off.
        let print_layout = app.continuous_layout().filter(|_| app.uses_rich_edit() && app.rich_ruler().is_some()).map(|continuous| !continuous);
        (crate::text_editor::switch_segments(app), s.tooltip, app.page_view().is_some(), print_layout)
    });
    let switch_changed = crate::text_editor::sync_switch(hwnd, switch_segments, tooltip);
    if let Some(on) = print_layout.filter(|on| *on != crate::rich_pages::requested()) {
        STATE.with(|s| s.borrow_mut().as_mut().unwrap().ruler_format = None);
        crate::rich_pages::set_requested(edit, on);
        layout(hwnd);
        sync_panel_menu();
    }
    if pages && !pages_shown {
        crate::text_editor::reset_page_scroll();
        SetFocus(canvas);
    }
    if switch_changed {
        layout(hwnd);
    }
    EnableMenuItem(
        menu,
        UNDO as u32,
        MF_BYCOMMAND | if undo { MF_ENABLED } else { MF_GRAYED },
    );
    EnableMenuItem(
        menu,
        REDO as u32,
        MF_BYCOMMAND | if redo { MF_ENABLED } else { MF_GRAYED },
    );
    sync_host_buttons(undo, redo);
    invalidate_chrome(hwnd);
    REFRESHING.with(|x| x.set(false));
    sync_presentation(hwnd);
    sync_panel_menu();
    sync_inspector();
    sync_zoom_controls(hwnd);
    crate::title_bar::refresh(hwnd);
    layout(hwnd);
    flush_deferred_commands();
}
unsafe fn sync_presentation(hwnd: HWND) {
    let (presenting, fullscreen, active) = STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref().unwrap();
        (
            s.app.presentation_size().is_some(),
            s.app.presentation_fullscreen(),
            s.presentation_placement.is_some(),
        )
    });
    if presenting && !active {
        let mut placement: WINDOWPLACEMENT = zeroed();
        placement.length = size_of::<WINDOWPLACEMENT>() as u32;
        if GetWindowPlacement(hwnd, &mut placement) == 0 {
            return;
        }
        let bounds = if fullscreen {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return;
            }
            Some(info.rcMonitor)
        } else {
            None
        };
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        STATE.with(|s| s.borrow_mut().as_mut().unwrap().presentation_placement = Some((style, placement)));
        crate::title_bar::set_enabled(hwnd, false);
        if let Some(bounds) = bounds {
            SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE) as isize);
            SetWindowPos(
                hwnd,
                HWND_TOP,
                bounds.left,
                bounds.top,
                bounds.right - bounds.left,
                bounds.bottom - bounds.top,
                SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            );
        } else {
            SetWindowPos(
                hwnd, null_mut(), 0, 0, 0, 0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
            );
        }
    } else if !presenting && active {
        let (style, placement) = STATE.with(|s| s.borrow_mut().as_mut().unwrap().presentation_placement.take().unwrap());
        SetWindowLongPtrW(hwnd, GWL_STYLE, style);
        crate::title_bar::set_enabled(hwnd, true);
        SetWindowPlacement(hwnd, &placement);
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
    }
}
unsafe fn scene_for_canvas(
    hwnd: HWND,
    mut scene: crate::CanvasScene,
    size: Option<(f64, f64)>,
) -> crate::CanvasScene {
    if let Some((width, height)) = size {
        if width > 0.0 && height > 0.0 {
            let mut r: RECT = zeroed();
            GetClientRect(hwnd, &mut r);
            let zoom = (r.right as f64 / width).min(r.bottom as f64 / height);
            if zoom.is_finite() && zoom > 0.0 {
                scene.viewport = crate::Viewport {
                    zoom,
                    pan: crate::Point {
                        x: (r.right as f64 - width * zoom) / 2.0,
                        y: (r.bottom as f64 - height * zoom) / 2.0,
                    },
                };
            }
        }
    } else {
        if canvas_has_pages() {
            // Pages and slides sit on the grey canvas with a margin; pointer mapping uses the same viewport.
            let margin = f64::from(crate::chrome::scale(GetDpiForWindow(hwnd).max(96) as i32, CANVAS_MARGIN));
            scene.viewport.pan.x += margin;
            scene.viewport.pan.y += margin;
        }
        // View › Zoom for what the host draws (slides, label sheets): around the middle of the canvas. Pointer
        // mapping goes through this same viewport, so clicks and drags stay on the zoomed objects.
        let zoom = host_zoom();
        if (zoom - 1.0).abs() > 1e-6 {
            let mut r: RECT = zeroed();
            GetClientRect(hwnd, &mut r);
            let (cx, cy) = (f64::from(r.right) / 2.0, f64::from(r.bottom) / 2.0);
            scene.viewport.pan.x = cx + (scene.viewport.pan.x - cx) * zoom;
            scene.viewport.pan.y = cy + (scene.viewport.pan.y - cy) * zoom;
            scene.viewport.zoom *= zoom;
        }
    }
    scene
}
/// The host's own zoom (View › Zoom) for apps that do not zoom themselves; 1.0 otherwise.
fn host_zoom() -> f64 {
    STATE.with(|s| {
        let s = s.try_borrow().ok()?;
        let s = s.as_ref()?;
        if s.app.zoom_level().is_some() || s.app.image_zoom().is_some() {
            return None;
        }
        s.zoom
    })
    .unwrap_or(1.0)
}
/// The grid's zoom: cell sizes, pictures and text are drawn this much larger.
pub(super) fn grid_zoom() -> f64 {
    host_zoom()
}
/// Space between the canvas edge and the first page or the slide, in logical pixels.
const CANVAS_MARGIN: i32 = 24;
fn canvas_has_pages() -> bool {
    STATE.with(|s| s.try_borrow().ok().and_then(|s| s.as_ref().map(|s| !s.app.canvas_pages().is_empty())).unwrap_or(false))
}
unsafe fn layout(hwnd: HWND) {
    let (
        list,
        table,
        edit,
        canvas,
        status,
        visible,
        grid,
        toolbar,
        toolbar_more,
        toolbar_primary,
        has_caption,
        ruler_horizontal,
        ruler_vertical,
        has_ruler,
        panels,
    ) = STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref().unwrap();
        (
            s.list,
            s.table,
            s.edit,
            s.canvas,
            s.status,
            s.app.list_visible()&&s.panels.sidebar,
            s.grid_cache.is_some()||s.sparse_grid.is_some(),
            s.toolbar.clone(),
            s.toolbar_more,
            s.toolbar_primary,
            s.app.toolbar_caption().is_some(),
            s.ruler_horizontal,
            s.ruler_vertical,
            s.panels.rulers && s.app.rich_ruler().is_some()
                && s.app.canvas_scene().is_none()
                && !s.app.has_image(),
            s.panels,
        )
    });
    let mut r: RECT = zeroed();
    GetClientRect(hwnd, &mut r);
    let presenting = STATE.with(|s| {
        s.borrow()
            .as_ref()
            .unwrap()
            .app
            .presentation_size()
            .is_some()
    });
    if presenting {
        let (save_button, sheet_add, name_box) = STATE.with(|s| {
            let s = s.borrow();
            let s = s.as_ref().unwrap();
            (s.save_button, s.sheet_add, s.name_box)
        });
        let zoom = STATE.with(|s| s.borrow().as_ref().unwrap().zoom_buttons);
        for control in [list, table, edit, status, save_button, sheet_add, name_box, crate::inspector::hwnd()].into_iter().chain(zoom) {
            if !control.is_null() {
                ShowWindow(control, SW_HIDE);
            }
        }
        crate::chrome::snackbar::hide();
        for (_, button) in &toolbar {
            ShowWindow(*button, SW_HIDE);
        }
        ShowWindow(toolbar_more, SW_HIDE);
        if !toolbar_primary.is_null() {
            ShowWindow(toolbar_primary, SW_HIDE);
        }
        if !ruler_horizontal.is_null() {
            ShowWindow(ruler_horizontal, SW_HIDE);
            ShowWindow(ruler_vertical, SW_HIDE);
        }
        ShowWindow(canvas, SW_SHOW);
        if presenter::layout(hwnd, canvas, r) {
            return;
        }
        MoveWindow(canvas, 0, 0, r.right.max(0), r.bottom.max(0), 1);
        SetFocus(canvas);
        return;
    }
    presenter::hide();
    let dpi = GetDpiForWindow(hwnd) as i32;
    let px = |v: i32| crate::chrome::scale(dpi, v);
    let (save_button, sheet_add, name_box, has_sheets, thumbnails, info) = STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref().unwrap();
        (
            s.save_button,
            s.sheet_add,
            s.name_box,
            s.app.grid_sheets().is_some(),
            s.app.list_thumbnail_size().is_some(),
            s.toolbar_info.clone(),
        )
    });
    let mut frame = ChromeFrame::default();
    // One title row (`title_bar`): app icon, menu bar, the centred "File — APP" and the caption buttons. There is
    // no Save pill: the status bar owns the file state, and Save is Ctrl+S and File › Save.
    let title_height = crate::title_bar::height(hwnd);
    frame.title = RECT { left: 0, top: 0, right: r.right, bottom: title_height };
    if !save_button.is_null() {
        ShowWindow(save_button, SW_HIDE);
    }
    let full_right = r.right;
    let mut top = title_height;
    // Spreadsheets (the windows with a name box) have no status row: their status is a chip in the tab bar.
    let chips = !name_box.is_null();
    if !chips {
        ShowWindow(status, if panels.status { SW_SHOW } else { SW_HIDE });
    }
    let sh = if panels.status && !chips { px(26) } else { 0 };
    // One rounded toolbar strip; buttons that do not fit go to "More…".
    let toolbar_len = if panels.toolbar { toolbar.len() } else { 0 };
    if toolbar_len > 0 || (panels.toolbar && !toolbar_primary.is_null()) {
        // The tool strip: one flat 36 px row across the window, its buttons 28 px high.
        let strip = RECT { left: 0, top, right: r.right.max(0), bottom: top + px(36) };
        // The app's primary command at the right end of the strip, its caption just before it.
        let mut end = strip.right;
        if !toolbar_primary.is_null() {
            let width = save_pill_width(hwnd, toolbar_primary) - px(8);
            end = (strip.right - px(10) - width).max(strip.left);
            MoveWindow(toolbar_primary, end, strip.top + px(4), width, px(28), 1);
            ShowWindow(toolbar_primary, SW_SHOW);
            if has_caption {
                let left = (end - px(8) - px(220)).max(strip.left + px(10));
                frame.caption = Some(RECT { left, top: strip.top, right: end - px(10), bottom: strip.bottom });
                end = left;
            }
        }
        let font = crate::chrome::font(px(crate::chrome::BODY), 400);
        let widths: Vec<i32> = toolbar
            .iter()
            .zip(&info)
            .map(|((_, button), (_, icon, _))| {
                if icon.is_some() {
                    px(32)
                } else {
                    crate::chrome::measure(*button, font, &window_text(*button)).cx + px(20)
                }
            })
            .collect();
        // Tools are grouped: each group a rounded frame (3 px padding) with 6 px between groups.
        let gap = |i: usize| if i > 0 && info[i].2 != info[i - 1].2 { px(10) } else { 0 };
        let total: i32 = (0..toolbar_len).map(|i| gap(i) + widths[i] + px(2)).sum();
        let limit = end - px(14);
        let reserve = if strip.left + px(15) + total > limit { px(40) } else { 0 };
        let mut x = strip.left + px(15);
        let mut placed = 0;
        let group_rect = |left: i32, right: i32| RECT { left: left - px(3), top: strip.top + px(2), right: right + px(3), bottom: strip.bottom - px(2) };
        let mut group_left = x;
        for i in 0..toolbar_len {
            if x + gap(i) + widths[i] > limit - reserve {
                break;
            }
            if gap(i) > 0 {
                frame.groups.push(group_rect(group_left, x - px(2)));
                group_left = x + gap(i);
            }
            x += gap(i);
            MoveWindow(toolbar[i].1, x, strip.top + px(4), widths[i], px(28), 1);
            ShowWindow(toolbar[i].1, SW_SHOW);
            x += widths[i] + px(2);
            placed += 1;
        }
        if placed > 0 {
            frame.groups.push(group_rect(group_left, x - px(2)));
            x += px(4);
        }
        for (_, button) in toolbar.iter().skip(placed) {
            ShowWindow(*button, SW_HIDE);
        }
        if placed < toolbar_len {
            MoveWindow(toolbar_more, x, strip.top + px(4), px(32), px(28), 1);
            ShowWindow(toolbar_more, SW_SHOW);
        } else {
            ShowWindow(toolbar_more, SW_HIDE);
        }
        frame.strip = Some(strip);
        top = strip.bottom;
    } else {
        for (_, button) in &toolbar {
            ShowWindow(*button, SW_HIDE);
        }
        ShowWindow(toolbar_more, SW_HIDE);
        if !toolbar_primary.is_null() {
            ShowWindow(toolbar_primary, SW_HIDE);
        }
        frame.strip = None;
        top += 1;
    }
    let bottom = (r.bottom - sh).max(top);
    // The inspector (272) at the right, between the strip and the status bar; the document takes the rest.
    let inspector = crate::inspector::hwnd();
    let inspector_width = if crate::inspector::visible() && !inspector.is_null() { px(crate::inspector::WIDTH).min(r.right / 2) } else { 0 };
    r.right = (full_right - inspector_width).max(0);
    if !inspector.is_null() {
        if inspector_width > 0 {
            MoveWindow(inspector, r.right, top, inspector_width, (bottom - top).max(0), 1);
            ShowWindow(inspector, SW_SHOW);
            frame.inspector_line = Some(RECT { left: r.right, top, right: r.right + 1, bottom });
        } else {
            ShowWindow(inspector, SW_HIDE);
        }
    }
    if !chips {
        // Status bar: position and file state on the left; the views and the zoom on the right.
        let switch = crate::text_editor::place_switch(hwnd, full_right, (r.bottom - sh).max(0), sh);
        let zoom = place_zoom(hwnd, full_right - switch, (r.bottom - sh).max(0), sh);
        MoveWindow(status, px(12), (r.bottom - sh).max(0), (full_right - px(12) - switch - zoom).max(0), sh, 1);
        frame.status_line = (sh > 0).then(|| RECT { left: 0, top: r.bottom - sh, right: full_right, bottom: r.bottom - sh + 1 });
    }
    if grid {
        if !ruler_horizontal.is_null() {
            ShowWindow(ruler_horizontal, SW_HIDE);
            ShowWindow(ruler_vertical, SW_HIDE);
        }
        // Formula bar: name box, fx and the cell editor on one line above the full-width grid.
        let formula = RECT { left: 0, top, right: r.right, bottom: top + px(32) };
        frame.formula = Some(formula);
        frame.name_box = Some(RECT { left: 0, top, right: px(84), bottom: formula.bottom });
        if chips {
            MoveWindow(name_box, px(12), top + px(4), px(84) - px(16), px(24), 1);
            ShowWindow(name_box, SW_SHOW);
        }
        let editor_left = px(128) + px(8);
        MoveWindow(edit, editor_left, top + px(5), (r.right - editor_left - px(8)).max(1), px(22), 1);
        let tabs = visible && has_sheets;
        let footer = if tabs { px(38) } else { 0 };
        let footer_top = (bottom - footer).max(formula.bottom);
        MoveWindow(table, 0, formula.bottom, r.right, (footer_top - formula.bottom).max(0), 1);
        ShowWindow(list, if tabs { SW_SHOW } else { SW_HIDE });
        if !sheet_add.is_null() {
            ShowWindow(sheet_add, if tabs { SW_SHOW } else { SW_HIDE });
        }
        if tabs {
            frame.footer_line = Some(RECT { left: 0, top: footer_top, right: r.right, bottom: footer_top + 1 });
            frame.tab_bar = Some(RECT { left: 0, top: footer_top, right: r.right, bottom: footer_top + footer });
            if !sheet_add.is_null() {
                MoveWindow(sheet_add, px(8), footer_top + px(4), px(32), px(32), 1);
            }
            SendMessageW(list, LB_SETCOLUMNWIDTH, px(132) as usize, 0);
        }
        STATE.with(|s| s.borrow_mut().as_mut().unwrap().frame = frame);
        place_status_chip(hwnd);
        InvalidateRect(hwnd, null(), 0);
        return;
    }
    if !sheet_add.is_null() {
        ShowWindow(sheet_add, SW_HIDE);
    }
    if chips {
        // A spreadsheet without its grid (a chart preview) has no tab bar to hold the chip.
        ShowWindow(status, SW_HIDE);
        ShowWindow(name_box, SW_HIDE);
    }
    ShowWindow(list, if visible { SW_SHOW } else { SW_HIDE });
    let left = if visible { px(if thumbnails { 212 } else { 240 }).min(r.right / 2) } else { 0 };
    MoveWindow(list, 0, top, left, (bottom - top).max(0), 1);
    if visible {
        frame.sidebar_line = Some(RECT { left, top, right: left + 1, bottom });
    }
    let left = if visible { left + 1 } else { 0 };
    let bar_height = top;
    let rw = if has_ruler {
        (26 * dpi / 96).max(16)
    } else {
        0
    };
    let rh = if has_ruler {
        (28 * dpi / 96).max(16)
    } else {
        0
    };
    if !ruler_horizontal.is_null() {
        ShowWindow(ruler_horizontal, if has_ruler { SW_SHOW } else { SW_HIDE });
        ShowWindow(ruler_vertical, if has_ruler { SW_SHOW } else { SW_HIDE });
        if has_ruler {
            MoveWindow(
                ruler_horizontal,
                left + rw,
                bar_height,
                (r.right - left - rw).max(0),
                rh,
                1,
            );
            MoveWindow(
                ruler_vertical,
                left,
                bar_height + rh,
                rw,
                (bottom - bar_height - rh).max(0),
                1,
            );
        }
    }
    let area = RECT {
        left: left + rw,
        top: bar_height + rh,
        right: r.right.max(left + rw),
        bottom: bottom.max(bar_height + rh),
    };
    if !crate::rich_pages::arrange(edit, area) {
        MoveWindow(edit, area.left, area.top, area.right - area.left, area.bottom - area.top, 1);
    }
    MoveWindow(
        canvas,
        left,
        bar_height,
        (r.right - left).max(0),
        (bottom - bar_height).max(0),
        1,
    );
    STATE.with(|s| s.borrow_mut().as_mut().unwrap().frame = frame);
    InvalidateRect(hwnd, null(), 0);
    let inline = STATE.with(|s| {
        let s = s.borrow();
        let a = &s.as_ref().unwrap().app;
        (
            a.inline_rich_rect(),
            a.canvas_scene(),
            a.presentation_size(),
        )
    });
    if let (Some(rect), Some(scene), size) = inline {
        let view = scene_for_canvas(canvas, scene, size).viewport;
        let a = view.document_to_view(crate::Point {
            x: rect.x,
            y: rect.y,
        });
        let b = view.document_to_view(crate::Point {
            x: rect.x + rect.width,
            y: rect.y + rect.height,
        });
        MoveWindow(
            edit,
            left + a.x.round() as i32,
            bar_height + a.y.round() as i32,
            (b.x - a.x).round().max(1.0) as i32,
            (b.y - a.y).round().max(1.0) as i32,
            1,
        );
        SetWindowPos(
            edit,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
    }
    if has_ruler {
        sync_rulers(hwnd);
    }
}
/// Synchronize the document page rectangle with the edit control and both rulers.
unsafe fn sync_rulers(_hwnd: HWND) {
    let (edit, horizontal, vertical) = STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref().unwrap();
        (s.edit, s.ruler_horizontal, s.ruler_vertical)
    });
    if edit.is_null() || horizontal.is_null() {
        return;
    }
    let selection = crate::rich_edit::selection(edit);
    let ruler = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let app = &mut s.as_mut().unwrap().app;
        app.set_rich_selection(selection);
        app.rich_ruler()
    });
    let Some(data) = ruler else { return };
    if !data.page.valid() || data.zoom_percent == 0 {
        return;
    }
    let mut rect: RECT = zeroed();
    GetClientRect(edit, &mut rect);
    if let Some((width, height)) = crate::rich_pages::view_size() {
        rect.right = width;
        rect.bottom = height;
    }
    let dpi = (GetDpiForWindow(edit) as i32).max(1);
    let px = |v: i32| {
        ((i64::from(v) * i64::from(dpi) * i64::from(data.zoom_percent)) / 144_000)
            .clamp(0, i64::from(i32::MAX)) as i32
    };
    let page_width = px(data.page.width_twips);
    let page_left = ((rect.right - page_width) / 2).max(0);
    let key = (data.page, data.zoom_percent, rect.right, rect.bottom, dpi);
    let changed = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut().unwrap();
        if s.ruler_format == Some(key) {
            false
        } else {
            s.ruler_format = Some(key);
            true
        }
    }) | crate::rich_pages::take_reformat();
    if changed {
        crate::rich_pages::invalidate();
        let mut a = u32::from(data.zoom_percent);
        let mut b = 100u32;
        let (mut x, mut y) = (a, b);
        while y != 0 {
            let t = x % y;
            x = y;
            y = t
        }
        a /= x;
        b /= x;
        SendMessageW(edit, WM_USER + 225, a as usize, b as isize);
        let left = page_left.saturating_add(px(data.page.margin_left_twips));
        let right = page_left
            .saturating_add(page_width)
            .saturating_sub(px(data.page.margin_right_twips))
            .max(left.saturating_add(1));
        let top = px(data.page.margin_top_twips);
        let bottom = rect
            .bottom
            .saturating_sub(px(data.page.margin_bottom_twips))
            .max(top.saturating_add(1));
        let format = RECT {
            left,
            top,
            right,
            bottom,
        };
        // Print Layout sizes the editor to the sheet body and sets its own format rectangle.
        if !crate::rich_pages::overlaid() {
            SendMessageW(edit, EM_SETRECT, 0, &format as *const _ as isize);
        }
    }
    crate::rich_pages::set_frame(edit, page_left, page_width, changed);
    let mut scroll: POINT = zeroed();
    SendMessageW(edit, WM_USER + 221, 0, &mut scroll as *mut _ as isize);
    let overlaid = crate::rich_pages::overlaid();
    crate::rich_ruler::update(horizontal, data.clone(), page_left - if overlaid { 0 } else { scroll.x });
    crate::rich_ruler::update(vertical, data, crate::rich_pages::vertical_origin().unwrap_or(-scroll.y));
}
unsafe fn cancel_pending_open() {
    let canceled = STATE.with(|s| {
        if let Some(state) = s.borrow_mut().as_mut() {
            if state.async_open.take().is_some() {
                state.app.cancel_async_open();
                return true;
            }
        }
        false
    });
    if canceled {
        update_caption();
    }
}
unsafe fn update_recent_menu() {
    let (hwnd, menu, app) = STATE.with(|state| {
        let state = state.borrow();
        let state = state.as_ref().unwrap();
        (state.hwnd, state.recent_menu, state.app.name())
    });
    let paths = crate::recents::load(app);
    while GetMenuItemCount(menu) > 0 {
        DeleteMenu(menu, 0, MF_BYPOSITION);
    }
    if paths.is_empty() {
        AppendMenuW(
            menu,
            MF_STRING | MF_GRAYED,
            0,
            wide(&crate::localization::text("No Recent Documents")).as_ptr(),
        );
    }
    for (index, path) in paths.iter().enumerate() {
        // Path text is user data: escape menu mnemonics, never translate it.
        let title = format!(
            "{}. {}",
            index + 1,
            path.to_string_lossy().replace('&', "&&")
        );
        AppendMenuW(
            menu,
            MF_STRING,
            usize::from(RECENT_FIRST) + index,
            wide(&title).as_ptr(),
        );
    }
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    item(menu, CLEAR_RECENTS, "Clear Menu");
    STATE.with(|state| state.borrow_mut().as_mut().unwrap().recent_paths = paths);
    DrawMenuBar(hwnd);
}
unsafe fn remember_current_document() {
    let document = STATE.with(|state| {
        let state = state.borrow();
        let state = state.as_ref()?;
        Some((state.app.name(), state.path.clone()?))
    });
    if let Some((app, path)) = document {
        if crate::recents::remember(app, &path).is_ok() {
            update_recent_menu();
        }
    }
}

/// The app's Open dialog; `None` when cancelled.
unsafe fn choose_open_path(hwnd: HWND) -> Option<PathBuf> {
    let (e, f, pattern) = STATE.with(|s| {
        let s = s.borrow();
        let a = &s.as_ref().unwrap().app;
        (a.extension(), a.format_name(), a.open_filter())
    });
    let formats = STATE.with(|s| s.borrow().as_ref().unwrap().app.open_formats());
    if formats.is_empty() {
        dialog(hwnd, false, e, f, &pattern)
    } else {
        format_dialog(hwnd, &formats, false).map(|v| v.0)
    }
}

/// Runs `f` on the app without holding the host state across window messages.
fn with_app<T>(f: impl FnOnce(&mut dyn App) -> T) -> T {
    STATE.with(|s| f(s.borrow_mut().as_mut().unwrap().app.as_mut()))
}

/// Environment variable a window started by File > New carries: it opens a blank document, not the start window.
const START_NEW: &str = "OFF42_START_NEW";
/// Environment variable a window started by New from Template… carries: the template it opens.
const START_TEMPLATE: &str = "OFF42_START_TEMPLATE";

/// Starts another window of this app with a new document from `template`.
fn spawn_template_window(template: &str) -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    std::process::Command::new(executable)
        .arg("--language")
        .arg(crate::localization::current().code)
        .arg("--")
        .env(START_TEMPLATE, template)
        .env_remove(START_NEW)
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// Shows the start window until a choice opens a document in the (still hidden) main window; `false` when the
/// window was closed without one.
unsafe fn run_start_window(hwnd: HWND) -> bool {
    loop {
        let result = match start_window::show() {
            start_window::Outcome::Exit => return false,
            start_window::Outcome::Blank => with_app(|a| a.new_document()),
            start_window::Outcome::Template(id) => with_app(|a| a.new_from_template(&id)),
            start_window::Outcome::Path(path) => open_document_path(path),
        };
        match result {
            Ok(()) => {
                refresh();
                return true;
            }
            Err(error) => {
                msg(hwnd, &crate::localization::text(&error), MB_OK | MB_ICONERROR);
            }
        }
    }
}

fn spawn_document_window(path: Option<&Path>) -> Result<(), String> {
    spawn_window(path, false)
}

/// Starts another window of this app; `blank` makes it open a new document instead of the start window.
fn spawn_window(path: Option<&Path>, blank: bool) -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let mut process = std::process::Command::new(executable);
    process
        .arg("--language")
        .arg(crate::localization::current().code)
        .arg("--");
    if let Some(path) = path {
        process.arg(path);
    }
    if blank {
        process.env(START_NEW, "1");
    } else {
        process.env_remove(START_NEW);
    }
    process
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}
unsafe fn restore_window_layout(hwnd: HWND) {
    let app = STATE.with(|state| state.borrow().as_ref().unwrap().app.name());
    if let Some(layout) = crate::window_layout::load(app) {
        let [left, top, right, bottom] = layout.normal;
        let placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            showCmd: if layout.maximized {
                SW_SHOWMAXIMIZED as u32
            } else {
                SW_SHOWNORMAL as u32
            },
            ptMinPosition: POINT { x: -1, y: -1 },
            ptMaxPosition: POINT { x: -1, y: -1 },
            rcNormalPosition: RECT {
                left,
                top,
                right,
                bottom,
            },
            ..zeroed()
        };
        // Keep WINDOWPLACEMENT coordinates paired with its API. Windows adjusts
        // entirely offscreen positions after monitor/resolution changes.
        if SetWindowPlacement(hwnd, &placement) != 0 {
            return;
        }
    }
    ShowWindow(hwnd, SW_SHOW);
}
unsafe fn remember_window_layout(hwnd: HWND) {
    let (app, fullscreen) = STATE.with(|state| {
        let state = state.borrow();
        let state = state.as_ref().unwrap();
        (
            state.app.name(),
            state.presentation_placement.as_ref().map(|(_, placement)| *placement),
        )
    });
    let mut placement = fullscreen.unwrap_or(WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..zeroed()
    });
    if fullscreen.is_none() && GetWindowPlacement(hwnd, &mut placement) == 0 {
        return;
    }
    let r = placement.rcNormalPosition;
    let maximized = placement.showCmd == SW_SHOWMAXIMIZED as u32
        || (placement.showCmd == SW_SHOWMINIMIZED as u32
            && placement.flags & WPF_RESTORETOMAXIMIZED != 0);
    if let Some(mut layout) =
        crate::window_layout::Layout::new([r.left, r.top, r.right, r.bottom], maximized)
    {
        layout.panels=STATE.with(|state|state.borrow().as_ref().unwrap().panels);
        // A preference write failure must not prevent closing a saved document.
        let _ = crate::window_layout::save(app, &layout);
    }
}
unsafe fn open_paths(hwnd: HWND, paths: Vec<PathBuf>) {
    let first_add = paths.first().is_some_and(|path| {
        STATE.with(|state| state.borrow().as_ref().unwrap().app.opens_as_import(path))
    });
    if !first_add && !confirm(hwnd) {
        return;
    }
    for (index, path) in paths.into_iter().enumerate() {
        let add = STATE.with(|state| state.borrow().as_ref().unwrap().app.opens_as_import(&path));
        let result = if index == 0 || add {
            open_document_path(path)
        } else {
            spawn_document_window(Some(&path))
        };
        if let Err(error) = result {
            msg(hwnd, &error, MB_OK | MB_ICONERROR);
        }
    }
    refresh();
}

unsafe fn open_document_path(path: PathBuf) -> Result<(), String> {
    cancel_pending_open();
    if STATE.with(|state| state.borrow().as_ref().unwrap().app.opens_as_import(&path)) {
        return STATE.with(|state| state.borrow_mut().as_mut().unwrap().app.import_open(&path));
    }
    let async_started = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut().unwrap();
        if s.app.open_is_add() {
            Ok(false)
        } else {
            s.app.begin_async_open(&path)
        }
    })?;
    if async_started {
        STATE.with(|s| {
            s.borrow_mut().as_mut().unwrap().async_open = Some(AsyncOpen {
                path,
                phase: AsyncOpenPhase::Loading,
            })
        });
        return Ok(());
    }
    let result = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut().unwrap();
        let result = s.app.open(&path);
        if result.is_ok() && !s.app.open_is_add() {
            s.clear_recovery();
            s.session = Default::default();
            let formats = s.app.save_formats();
            // Names without an extension (Makefile) match a format whose extension is empty.
            if let Some(format) = formats.iter().find(|f| crate::text_editor::extension_matches(f.extensions, &path)) {
                if let Ok(Some((revision, _))) = s.app.save_snapshot(format.id) {
                    if let Ok(session) = suite42_core::session::DocumentSession::opened(
                        path.clone(),
                        format.id.into(),
                        revision,
                    ) {
                        s.session = session;
                    }
                }
            }
            s.path = Some(path);
        }
        result
    });
    if result.is_ok() {
        remember_current_document();
    }
    result
}
unsafe fn poll_pending_open(hwnd: HWND) {
    use std::sync::mpsc::{self, TryRecvError};
    let pending = STATE.with(|s| s.borrow_mut().as_mut().and_then(|s| s.async_open.take()));
    let Some(mut pending) = pending else {
        return;
    };
    let result = match pending.phase {
        AsyncOpenPhase::Loading => {
            trace_command("open_loading", OPEN, 0);
            let ready = STATE.with(|s| {
                s.borrow_mut()
                    .as_mut()
                    .unwrap()
                    .app
                    .take_async_open_result()
            });
            match ready {
                None => {
                    let request = STATE.with(|s| {
                        s.borrow_mut()
                            .as_mut()
                            .unwrap()
                            .app
                            .take_async_open_password_request()
                    });
                    if let Some(request) = request {
                        if let Some(mut values) =
                            crate::prompt::show_options(hwnd, &request, false, true)
                        {
                            let result = STATE.with(|s| {
                                s.borrow_mut()
                                    .as_mut()
                                    .unwrap()
                                    .app
                                    .submit_async_open_password(values.first().map(String::as_str))
                            });
                            for value in values.iter_mut() {
                                value.as_bytes_mut().fill(0);
                            }
                            match result {
                                Ok(()) => {
                                    pending.phase = AsyncOpenPhase::Loading;
                                    Ok(Some(pending))
                                }
                                Err(error) => Err(error),
                            }
                        } else {
                            STATE
                                .with(|s| {
                                    s.borrow_mut()
                                        .as_mut()
                                        .unwrap()
                                        .app
                                        .submit_async_open_password(None)
                                })
                                .map(|_| None)
                        }
                    } else {
                        pending.phase = AsyncOpenPhase::Loading;
                        Ok(Some(pending))
                    }
                }
                Some(Err(e)) => Err(e),
                Some(Ok(expected)) => {
                    trace_command("open_decoded", OPEN, 0);
                    let path = pending.path.clone();
                    let (sender, receiver) = mpsc::channel();
                    match std::thread::Builder::new()
                        .name("suite42-open-verify".into())
                        .spawn(move || {
                            let _ = sender.send(suite42_core::session::FileIdentity::read(&path));
                        }) {
                        Ok(_) => {
                            pending.phase = AsyncOpenPhase::Checking {
                                expected,
                                result: receiver,
                            };
                            Ok(Some(pending))
                        }
                        Err(e) => Err(e.to_string()),
                    }
                }
            }
        }
        AsyncOpenPhase::Checking { expected, result } => match result.try_recv() {
            Err(TryRecvError::Empty) => {
                pending.phase = AsyncOpenPhase::Checking { expected, result };
                Ok(Some(pending))
            }
            Err(TryRecvError::Disconnected) => Err("Could not verify the opened file".into()),
            Ok(Err(e)) => Err(e.to_string()),
            Ok(Ok(actual)) => {
                trace_command("open_verified", OPEN, 0);
                if actual != expected
                    || !expected
                        .metadata_matches(&pending.path)
                        .map_err(|e| e.to_string())
                        .unwrap_or(false)
                {
                    Err("The source file changed while it was opening. Open it again.".into())
                } else {
                    STATE.with(|s| {
                        let mut s = s.borrow_mut();
                        let s = s.as_mut().unwrap();
                        let format = pending
                            .path
                            .extension()
                            .and_then(|x| x.to_str())
                            .unwrap_or("");
                        let all = s.app.open_formats().into_iter().chain(s.app.save_formats());
                        let format = all
                            .into_iter()
                            .find(|f| f.extensions.iter().any(|e| e.eq_ignore_ascii_case(format)))
                            .map(|f| f.id.to_string())
                            .unwrap_or_else(|| format.to_ascii_lowercase());
                        trace_command("open_commit_begin", OPEN, 0);
                        let revision = s.app.commit_async_open()?;
                        trace_command("open_commit_end", OPEN, 0);
                        s.clear_recovery();
                        s.session = suite42_core::session::DocumentSession::opened_with_identity(
                            pending.path.clone(),
                            format,
                            revision,
                            expected,
                        );
                        s.path = Some(pending.path);
                        Ok(None)
                    })
                }
            }
        },
    };
    match result {
        Ok(Some(pending)) => {
            STATE.with(|s| s.borrow_mut().as_mut().unwrap().async_open = Some(pending))
        }
        Ok(None) => {
            remember_current_document();
            refresh();
        }
        Err(e) => {
            STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.cancel_async_open());
            msg(hwnd, &e, MB_OK | MB_ICONERROR);
            refresh();
        }
    }
}
/// Load the app's projection again (reformatted or recoloured text) keeping the scroll position, and select what
/// the app asks for.
unsafe fn reload_text_editor(edit: HWND) {
    const EM_GETSCROLLPOS: u32 = WM_USER + 221;
    const EM_SETSCROLLPOS: u32 = WM_USER + 222;
    let rtf = STATE.with(|s| s.borrow().as_ref().unwrap().app.rich_text());
    if let Some(rtf) = rtf {
        let mut scroll = POINT { x: 0, y: 0 };
        SendMessageW(edit, EM_GETSCROLLPOS, 0, &mut scroll as *mut _ as LPARAM);
        let selection = crate::rich_edit::selection(edit);
        let previous = REFRESHING.with(|x| x.replace(true));
        let _ = crate::rich_edit::load(edit, &rtf);
        text_editor_loaded(edit);
        crate::rich_edit::set_selection(edit, selection);
        SendMessageW(edit, EM_SETSCROLLPOS, 0, &mut scroll as *mut _ as LPARAM);
        REFRESHING.with(|x| x.set(previous));
    }
    apply_requested_rich_selection();
}
/// After the rich editor was loaded with the app's projection: let the app check the editor's raw text (it may
/// project tables or pictures differently and ask for one more load) and number the text editor's lines.
unsafe fn text_editor_loaded(edit: HWND) {
    let native = STATE.with(|s| s.borrow().as_ref().is_some_and(|s| s.app.native_text_edits()));
    if native {
        if let Ok(raw) = crate::proofing::raw_text_for_search(edit) {
            let again = STATE.with(|s| {
                let mut s = s.borrow_mut();
                let app = &mut s.as_mut().unwrap().app;
                app.native_text_loaded(&raw);
                app.take_rich_reload().then(|| app.rich_text()).flatten()
            });
            if let Some(rtf) = again {
                let _ = crate::rich_edit::load(edit, &rtf);
                if let Ok(raw) = crate::proofing::raw_text_for_search(edit) {
                    STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.native_text_loaded(&raw));
                }
            }
        }
    }
    let source = STATE.with(|s| s.borrow().as_ref().is_some_and(|s| s.app.source_editor().is_some() && s.app.page_view().is_none()));
    crate::text_editor::editor_loaded(edit, source);
}
/// Return, Tab and Shift-Tab in DOC42's text editor (Markup view, text and source files): one edit of the app's
/// text with the editor selection. Returns whether the key was handled.
unsafe fn source_editor_key(hwnd: HWND, key: usize) -> bool {
    let (edit, active) = STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref().unwrap();
        (s.edit, s.app.source_editor().is_some() && GetFocus() == s.edit && !s.app.text_readonly())
    });
    if !active || GetKeyState(VK_CONTROL as i32) < 0 || GetKeyState(VK_MENU as i32) < 0 {
        return false;
    }
    let shift = GetKeyState(VK_SHIFT as i32) < 0;
    let key = match (key as u16, shift) {
        (VK_RETURN, false) => crate::SourceKey::Newline,
        (VK_TAB, false) => crate::SourceKey::Tab,
        (VK_TAB, true) => crate::SourceKey::ShiftLeft,
        _ => return false,
    };
    let selection = crate::rich_edit::selection(edit);
    let result = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let app = &mut s.as_mut().unwrap().app;
        app.set_source_selection(selection);
        app.source_key(key, selection)
    });
    match result {
        Ok(Some(_)) => {
            STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.take_rich_reload());
            reload_text_editor(edit);
            update_caption();
        }
        Ok(None) => {}
        Err(e) => {
            msg(hwnd, &e, MB_OK | MB_ICONERROR);
        }
    }
    true
}
unsafe fn apply_requested_rich_selection() {
    let (edit, selection) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut().unwrap();
        (s.edit, s.app.take_requested_rich_selection())
    });
    if let Some(selection) = selection {
        if !edit.is_null() {
            crate::rich_edit::set_selection(edit, selection);
            SetFocus(edit);
        }
    }
}
unsafe fn production_command(hwnd: HWND, id: u16) -> Result<(), String> {
    use crate::production;
    // Label sheets moved to LBL42; the Production menu keeps barcodes and symbols or codes.
    let request = if id == EXPORT_TECHNICAL {
        production::technical_request()
    } else {
        production::barcode_request(String::new())
    };
    let choices = if id == EXPORT_TECHNICAL {
        production::technical_choices()
    } else {
        production::barcode_choices()
    };
    let Some(fields) = crate::prompt::show_choices(hwnd, &request, false, false, &choices)
    else {
        return Ok(());
    };
    if id == EXPORT_TECHNICAL {
        let element = production::technical_element(&fields)?;
        let formats = [
            crate::FileFormat {
                id: "png",
                title: "PNG symbol or code",
                extensions: &["png"],
            },
            crate::FileFormat {
                id: "svg",
                title: "SVG vector symbol or code",
                extensions: &["svg"],
            },
            crate::FileFormat {
                id: "pdf",
                title: "PDF vector symbol or code",
                extensions: &["pdf"],
            },
        ];
        if let Some((path, index)) = format_dialog(hwnd, &formats, true) {
            let extension = formats[index].extensions[0];
            if !path
                .extension()
                .is_some_and(|value| value.eq_ignore_ascii_case(extension))
            {
                return Err(format!("Choose a file name ending in .{extension}."));
            }
            let output = match extension {
                "svg" => element.svg()?.into_bytes(),
                "pdf" => element.pdf()?,
                _ => element.png()?,
            };
            suite42_core::write_new(&path, &output)
                .map_err(|error| format!("Could not save the technical object: {error}"))?;
        }
        return Ok(());
    }
    let output=production::barcode_output(&fields)?;
    if let Some(path)=dialog(hwnd,true,"png","PNG barcode","*.png") {
        if !path.extension().is_some_and(|extension|extension.eq_ignore_ascii_case("png")){return Err("Choose a file name ending in .png".into());}
        suite42_core::write_new(&path,&output).map_err(|e|format!("Could not save the production file: {e}"))?;
    }
    Ok(())
}
unsafe fn technical_command(hwnd: HWND, edit: bool) -> Result<(), String> {
    let enabled = STATE.with(|state| {
        state
            .borrow()
            .as_ref()
            .unwrap()
            .app
            .can_insert_technical_element()
    });
    if !enabled {
        return Ok(());
    }
    let (target, request) = if edit {
        let (targets, selected) = STATE.with(|state| {
            let state = state.borrow();
            let app = &state.as_ref().unwrap().app;
            (app.technical_targets(), app.selected_technical_target())
        });
        if targets.is_empty() {
            return Err("The current document has no editable symbols or codes.".into());
        }
        let selected = selected
            .and_then(|id| targets.iter().position(|target| target.id == id))
            .unwrap_or(0);
        let selected = if targets.len() == 1 {
            0
        } else {
            let labels = targets
                .iter()
                .map(|target| format!("{} — {}", target.id, target.title))
                .collect::<Vec<_>>();
            let request = crate::InputRequest {
                title: "Choose Symbol or Code",
                fields: vec![("Object", labels[selected].clone())],
            };
            let Some(values) =
                crate::prompt::show_choices(hwnd, &request, false, false, &[(0, labels.clone())])
            else {
                return Ok(());
            };
            labels
                .iter()
                .position(|label| label == &values[0])
                .ok_or("Choose an existing technical object")?
        };
        let target = &targets[selected];
        (
            Some(target.id),
            crate::production::edit_technical_request(&target.element),
        )
    } else {
        (None, crate::production::technical_request())
    };
    let Some(values) = crate::prompt::show_choices(
        hwnd,
        &request,
        false,
        false,
        &crate::production::technical_choices(),
    ) else {
        return Ok(());
    };
    let element = crate::production::technical_element(&values)?;
    // Conformity marks, trademarks and unverified artwork: show the conditions of use first (Cancel keeps the document).
    if let Some(notice) = crate::production::mark_notice(&element) {
        if msg(hwnd, &notice, MB_OKCANCEL | MB_ICONINFORMATION) != IDOK {
            return Ok(());
        }
    }
    let raster = crate::TechnicalRaster::render(element)?;
    STATE.with(|state| {
        state
            .borrow_mut()
            .as_mut()
            .unwrap()
            .app
            .apply_technical_element(target, raster)
    })?;
    refresh();
    Ok(())
}

unsafe fn pick_library_image(hwnd: HWND, directory: &Path) -> Result<Option<PathBuf>, String> {
    pick_image(hwnd, directory, "Insert Signature or Stamp from Library")
}

/// The native PNG picker opened on `directory` (Explorer shows the pictures as thumbnails).
unsafe fn pick_image(hwnd: HWND, directory: &Path, title: &str) -> Result<Option<PathBuf>, String> {
    use windows::{
        core::{w, PCWSTR},
        Win32::{
            Foundation::HWND as WinHwnd,
            System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
            UI::Shell::{
                Common::COMDLG_FILTERSPEC, FileOpenDialog, IFileOpenDialog, IShellItem,
                SHCreateItemFromParsingName, FOS_DONTADDTORECENT, FOS_FORCEFILESYSTEM,
                FOS_NOCHANGEDIR, SIGDN_FILESYSPATH,
            },
        },
    };
    if CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) < 0 {
        return Err("Could not open the Windows image picker.".into());
    }
    let result = (|| -> windows::core::Result<Option<PathBuf>> {
        let picker: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        picker.SetOptions(
            picker.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_DONTADDTORECENT,
        )?;
        let title = crate::localization::text(title).encode_utf16().chain(Some(0)).collect::<Vec<_>>();
        picker.SetTitle(PCWSTR(title.as_ptr()))?;
        picker.SetFileTypes(&[COMDLG_FILTERSPEC {
            pszName: w!("Library images"),
            pszSpec: w!("*.png"),
        }])?;
        let folder = directory
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>();
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(folder.as_ptr()), None)?;
        picker.SetFolder(&item)?;
        match picker.Show(Some(WinHwnd(hwnd))) {
            Err(error) if error.code().0 as u32 == 0x800704c7 => return Ok(None),
            other => other?,
        }
        let path = picker.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path_buf = PathBuf::from(OsString::from_wide(path.as_wide()));
        CoTaskMemFree(path.0.cast());
        Ok(Some(path_buf))
    })();
    CoUninitialize();
    result.map_err(|error| format!("Could not open the signature and stamp library: {error}"))
}

/// Create Signature… / Learn Signature from Samples… / Create Stamp…: settings (or the user's own samples), then
/// generated variants chosen in the picker, kept in the library.
unsafe fn generator_command(hwnd: HWND, id: u16) -> Result<(), String> {
    use crate::generator;
    let library = crate::marks::library_directory()?;
    let scratch = library.parent().unwrap_or(&library).join("Generator");
    let (stem, images) = if id == CREATE_SIGNATURE {
        let request = crate::InputRequest {
            title: "Create Signature",
            fields: vec![
                ("Name", String::new()),
                ("Form:", "Any form".into()),
                ("Pen:", "Ballpoint pen".into()),
                ("Ink:", "Blue ink".into()),
            ],
        };
        let choices = [(1, generator::form_titles()), (2, generator::pen_titles()), (3, generator::ink_titles())];
        let Some(values) = crate::prompt::show_choices(hwnd, &request, false, false, &choices) else {
            return Ok(());
        };
        let request = generator::SignatureRequest::parse(&values)?;
        let images = request.variants(generator::VARIANTS, &mut marks42::SeededRandom::new(marks42::SeededRandom::fresh_seed()))?;
        (request.name, images)
    } else if id == LEARN_SIGNATURE {
        let pictures = crate::FileAction {
            id: LEARN_SIGNATURE,
            title: "Choose Pictures of Your Signature",
            save: false,
            extension: "png",
            format: "PNG or JPEG image",
            pattern: "*.png;*.jpg;*.jpeg",
        };
        let Some(paths) = pick_multiple_files(hwnd, pictures)? else {
            return Ok(());
        };
        if paths.is_empty() {
            return Ok(());
        }
        if paths.len() > generator::MAXIMUM_LEARN_SAMPLES {
            return Err(crate::localization::text("Choose one to five pictures of your signature."));
        }
        let pictures = paths
            .iter()
            .map(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                crate::marks::read_image(path).map(|image| (name, image))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let samples = generator::learn_samples(&pictures)?;
        let request = crate::InputRequest {
            title: "Learn Signature",
            fields: vec![("Pen:", "Ballpoint pen".into()), ("Ink:", "Blue ink".into())],
        };
        let choices = [(0, generator::pen_titles()), (1, generator::ink_titles())];
        let Some(values) = crate::prompt::show_choices(hwnd, &request, false, false, &choices) else {
            return Ok(());
        };
        let request = generator::LearnRequest::parse(&values)?;
        let images = request.variants(&samples, generator::VARIANTS, &mut marks42::SeededRandom::new(marks42::SeededRandom::fresh_seed()))?;
        (crate::localization::text("My Signature"), images)
    } else {
        let Some((title, images)) = generator::stamp_variants(hwnd)? else {
            return Ok(());
        };
        (title, images)
    };
    let variants = generator::write_variants(&scratch, &stem, &images)?;
    let signature = id != CREATE_STAMP;
    let Some(chosen) = pick_image(hwnd, &scratch, if signature { "Choose a Signature" } else { "Choose a Stamp" })? else {
        return Ok(());
    };
    let same = |a: &Path, b: &Path| matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y);
    if !variants.iter().any(|path| same(path, &chosen)) {
        return Err("Choose one of the generated pictures.".into());
    }
    let kind = if signature { "Signature" } else { "Stamp" };
    generator::keep_in_library(&chosen, &library, &format!("{} - {stem}", crate::localization::text(kind)))?;
    msg(hwnd, "Saved to the shared signature and stamp library.", MB_OK | MB_ICONINFORMATION);
    Ok(())
}

unsafe fn mark_command(hwnd: HWND, id: u16) -> Result<(), String> {
    let (supported, target, canvas) = STATE.with(|state| {
        let state = state.borrow();
        let app = &state.as_ref().unwrap().app;
        let target = app
            .mark_file_action()
            .filter(|&action| app.command_state(action).enabled);
        (app.supports_marks(), target, app.mark_canvas_size())
    });
    if !supported || (id != IMPORT_MARK && target.is_none() && canvas.is_none()) {
        return Ok(());
    }
    let directory = crate::marks::library_directory()?;
    if id == IMPORT_MARK {
        if let Some(source) = file_dialog(
            hwnd,
            false,
            "",
            "PNG or JPEG image",
            "*.png;*.jpg;*.jpeg",
            Some("Import Your Signature or Stamp"),
            None,
        ) {
            let request = crate::InputRequest {
                title: "Import Signature or Stamp",
                fields: vec![("Remove white paper background (yes/no)", "no".into())],
            };
            let Some(values) = crate::prompt::show_choices(
                hwnd,
                &request,
                false,
                false,
                &[(0, vec!["no".into(), "yes".into()])],
            ) else {
                return Ok(());
            };
            let cleanup = match values[0].trim().to_ascii_lowercase().as_str() {
                "yes" => true,
                "no" => false,
                _ => return Err("Choose yes or no for background cleanup.".into()),
            };
            crate::marks::import_image_with_cleanup(&source, &directory, cleanup)?;
            msg(
                hwnd,
                "Saved to the shared signature and stamp library.",
                MB_OK | MB_ICONINFORMATION,
            );
        }
    } else if let Some(path) = pick_library_image(hwnd, &directory)? {
        let path = crate::marks::library_image(&path, &directory)?;
        if let Some(target) = target {
            STATE.with(|state| {
                state
                    .borrow_mut()
                    .as_mut()
                    .unwrap()
                    .app
                    .file_action(target, &path)
            })?;
        } else if let Some((canvas_width, canvas_height)) = canvas {
            let mark = crate::marks::read_image(&path)?;
            let width = mark.width().min((canvas_width / 3).max(1));
            let height = ((f64::from(width) * f64::from(mark.height()) / f64::from(mark.width()))
                .round() as u32)
                .clamp(1, canvas_height);
            let request = crate::InputRequest {
                title: "Place Signature or Stamp",
                fields: vec![
                    ("Left (pixels)", ((canvas_width - width) / 2).to_string()),
                    ("Top (pixels)", ((canvas_height - height) / 2).to_string()),
                    ("Width (pixels)", width.to_string()),
                    ("Height (pixels)", height.to_string()),
                ],
            };
            let Some(fields) = crate::prompt::show(hwnd, &request) else {
                return Ok(());
            };
            let values = fields
                .iter()
                .map(|value| {
                    value
                        .trim()
                        .parse::<u32>()
                        .map_err(|_| "Enter whole pixel coordinates and dimensions.".to_string())
                })
                .collect::<Result<Vec<_>, _>>()?;
            STATE.with(|state| {
                let mut state = state.borrow_mut();
                let app = &mut state.as_mut().unwrap().app;
                if app.mark_canvas_size() != canvas {
                    return Err("The target page changed while choosing the mark.".into());
                }
                app.place_mark(
                    mark.width(),
                    mark.height(),
                    mark.as_raw(),
                    [values[0], values[1], values[2], values[3]],
                )
            })?;
        }
    }
    Ok(())
}

unsafe fn language_command(hwnd: HWND, index: usize) -> Result<(), String> {
    let language = *crate::localization::LANGUAGES
        .get(index)
        .ok_or("Unknown UI language")?;
    if language == crate::localization::current() || !confirm(hwnd) {
        return Ok(());
    }
    EnableWindow(hwnd, 0);
    let result = (|| -> Result<(), String> {
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        let path = STATE.with(|state| {
            let state = state.borrow();
            let state = state.as_ref().unwrap();
            state
                .session
                .location()
                .map(|location| location.path.clone())
                .or_else(|| state.path.clone())
        });
        crate::localization::save(language)?;
        let mut process = std::process::Command::new(executable);
        process.arg("--language").arg(language.code).arg("--");
        if let Some(path) = path {
            process.arg(path);
        }
        process
            .spawn()
            .map_err(|error| format!("Could not restart this app: {error}"))?;
        STATE.with(|state| state.borrow_mut().as_mut().unwrap().close_confirmed = true);
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
        Ok(())
    })();
    if result.is_err() {
        EnableWindow(hwnd, 1);
    }
    result
}
unsafe fn flush_deferred_commands() {
    if REFRESHING.with(|refreshing| refreshing.get()) {
        return;
    }
    let pending = STATE.with(|state| {
        let mut state = state.try_borrow_mut().ok()?;
        let state = state.as_mut()?;
        Some((state.hwnd, std::mem::take(&mut state.deferred_commands)))
    });
    if let Some((hwnd, commands)) = pending {
        for (id, notify) in commands {
            PostMessageW(
                hwnd,
                WM_COMMAND,
                usize::from(id) | (usize::from(notify) << 16),
                0,
            );
        }
    }
}
fn trace_command(stage: &str, id: u16, notify: u16) {
    use std::io::Write;
    static PATH: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    if let Some(path) =
        PATH.get_or_init(|| std::env::var_os("OFF42_UI_TRACE_FILE").map(PathBuf::from))
    {
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(
                file,
                "{} {stage} command={id} notify={notify} refreshing={}",
                std::process::id(),
                REFRESHING.with(|refreshing| refreshing.get())
            );
        }
    }
}
thread_local! {
    static PLAIN_EDIT_DEPTH:Cell<usize>=const{Cell::new(0)};
    static PLAIN_EDIT_CHANGED:Cell<bool>=const{Cell::new(false)};
}
// Standard multiline EDIT emits deletion and insertion EN_CHANGE notifications for
// a single replacement/paste. Deliver the final value once after the native operation.
unsafe extern "system" fn plain_edit_proc(
    h: HWND,
    m: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    if m == WM_NCDESTROY {
        RemoveWindowSubclass(h, Some(plain_edit_proc), id);
    }
    let grid_table = STATE.with(|s| {
        s.try_borrow()
            .ok()
            .and_then(|b| b.as_ref().and_then(|st| st.app.uses_custom_grid().then_some(st.table)))
    });
    if let Some(table) = grid_table.filter(|t| !t.is_null()) {
        if m == WM_LBUTTONDOWN {
            crate::grid::formula_bar_mouse_down(table);
        }
        if let Some(handled) = crate::grid::formula_bar_key(table, h, m, w) {
            return handled;
        }
    }
    let mutation = matches!(
        m,
        WM_SETTEXT | WM_PASTE | WM_CUT | WM_CLEAR | WM_CHAR | WM_KEYDOWN | WM_UNDO | EM_REPLACESEL
    );
    if mutation {
        PLAIN_EDIT_DEPTH.with(|depth| depth.set(depth.get() + 1));
    }
    let result = DefSubclassProc(h, m, w, l);
    if mutation {
        let outer = PLAIN_EDIT_DEPTH.with(|depth| {
            depth.set(depth.get() - 1);
            depth.get() == 0
        });
        if outer && PLAIN_EDIT_CHANGED.with(|changed| changed.replace(false)) {
            if let Some(table) = grid_table.filter(|t| !t.is_null()) {
                crate::grid::formula_bar_post_mutation(table, h);
            }
            command(GetParent(h), EDIT as u16, EN_CHANGE as u16);
            flush_deferred_commands();
        }
    }
    result
}

unsafe fn update_toolbar_command(id:u16,state:crate::CommandState){
    let button=STATE.with(|slot|{
        let slot=slot.borrow();let slot=slot.as_ref()?;
        slot.toolbar.iter().find(|(key,_)|*key==id).map(|(_,button)|(*button,slot.app.toolbar_command_toggle(id)))
    });
    if let Some((button,toggle))=button{
        EnableWindow(button,state.enabled as i32);
        if toggle{SendMessageW(button,BM_SETCHECK,if state.checked{BST_CHECKED}else{BST_UNCHECKED}as usize,0);}
    }
}

unsafe fn effective_command_state(id: u16, fallback: crate::CommandState) -> crate::CommandState {
    let native = STATE.with(|slot| {
        let state = slot.borrow();
        let state = state.as_ref()?;
        Some((
            state.edit,
            state.app.rich_format_command(id)?,
            !state.app.text_readonly(),
        ))
    });
    match native {
        Some((edit, command, editable)) if !edit.is_null() => {
            crate::rich_format::state(edit, command, editable && IsWindowVisible(edit) != 0)
        }
        _ => fallback,
    }
}

unsafe fn native_rich_format(
    hwnd: HWND,
    edit: HWND,
    command: crate::RichFormatCommand,
) -> Result<(), String> {
    let Some(format) = crate::rich_format::prepare(hwnd, edit, command)? else {
        SetFocus(edit);
        update_caption();
        return Ok(());
    };
    let selection = crate::rich_edit::selection(edit);
    let before = crate::rich_edit::extract(edit)?;
    let previous = REFRESHING.with(|flag| flag.replace(true));
    let result = (|| {
        crate::rich_format::apply(edit, &format)?;
        if format.affects_document(selection) {
            let bytes = crate::rich_edit::extract(edit)?;
            STATE.with(|slot| {
                slot.borrow_mut()
                    .as_mut()
                    .unwrap()
                    .app
                    .edit_rich_text(&bytes, selection)
            })?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = crate::rich_edit::load(edit, &before);
        crate::rich_edit::set_selection(edit, selection);
    }
    REFRESHING.with(|flag| flag.set(previous));
    flush_deferred_commands();
    SetFocus(edit);
    update_caption();
    result
}

unsafe fn native_rich_replace(edit:HWND,range:(usize,usize),value:&str,expected:&[u16])->Result<(),String>{
    if crate::proofing::raw_text(edit)?!=expected{return Err("The document changed before the replacement".into())}
    let before=crate::rich_edit::extract(edit)?;let selection=crate::rich_edit::selection(edit);
    let previous=REFRESHING.with(|flag|flag.replace(true));let mut prepared=false;
    let result=(||{
        let projection=STATE.with(|slot|slot.borrow_mut().as_mut().unwrap().app.prepare_rich_word(expected,range,value))?;prepared=true;
        crate::rich_edit::load(edit,&projection)?;
        let inserted:Vec<_>=value.encode_utf16().collect();let mut after=expected.to_vec();after.splice(range.0..range.1,inserted.iter().copied());
        if crate::proofing::raw_text(edit)?!=after{return Err("The replacement could not be preserved".into())}
        let caret=range.0+inserted.len();crate::rich_edit::set_selection(edit,(caret,caret));
        STATE.with(|slot|{let mut slot=slot.borrow_mut();let app=&mut slot.as_mut().unwrap().app;app.finish_rich_word(true)?;app.set_rich_selection((caret,caret));Ok::<(),String>(())})?;prepared=false;
        Ok(())
    })();
    if result.is_err(){
        if prepared{let _=STATE.with(|slot|slot.borrow_mut().as_mut().unwrap().app.finish_rich_word(false));}
        let _=crate::rich_edit::load(edit,&before);crate::rich_edit::set_selection(edit,selection);
    }
    REFRESHING.with(|flag|flag.set(previous));
    if result.is_ok() {
        schedule_rich_sidebar_refresh(GetParent(edit));
    }
    flush_deferred_commands();update_caption();result
}

const RICH_SIDEBAR_TIMER: usize = 43;

unsafe fn schedule_rich_sidebar_refresh(hwnd: HWND) {
    let live = STATE.with(|slot| {
        let slot = slot.borrow();
        slot.as_ref().is_some_and(|state| state.app.live_rich_sidebar() && state.panels.sidebar)
    });
    if live {
        SetTimer(hwnd, RICH_SIDEBAR_TIMER, 200, None);
    }
}

unsafe fn refresh_rich_sidebar() {
    let Some((list, items)) = STATE.with(|slot| {
        let slot = slot.borrow();
        let state = slot.as_ref()?;
        (state.app.live_rich_sidebar() && IsWindowVisible(state.list) != 0)
            .then(|| (state.list, state.app.items()))
    }) else {
        return;
    };
    let previous = REFRESHING.with(|flag| flag.replace(true));
    let top = SendMessageW(list, LB_GETTOPINDEX, 0, 0).max(0) as usize;
    SendMessageW(list, WM_SETREDRAW, 0, 0);
    SendMessageW(list, LB_RESETCONTENT, 0, 0);
    for item in &items {
        SendMessageW(list, LB_ADDSTRING, 0, wide(item).as_ptr() as isize);
    }
    SendMessageW(list, LB_SETTOPINDEX, top.min(items.len().saturating_sub(1)), 0);
    SendMessageW(list, WM_SETREDRAW, 1, 0);
    InvalidateRect(list, null(), 1);
    REFRESHING.with(|flag| flag.set(previous));
    flush_deferred_commands();
}

/// What the inspector's Find tab asks for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FindAction {
    Next,
    Previous,
    Replace,
    ReplaceAll,
}

/// Edit › Find/Replace on the inspector's Find tab: the find and replace texts and options are the pane's.
unsafe fn run_find(hwnd: HWND, action: FindAction) -> Result<(), String> {
    use suite42_core::text_search::{Options, Search};
    let (find, replacement) = crate::inspector::find_texts();
    let [match_case, whole_words, regex] = crate::inspector::find_options();
    let options = Options { match_case, whole_words, regex };
    let query = find.replace("\r\n", "\n").replace('\r', "\n");
    let Some(search) = Search::new(&query, options).map_err(|error| error.to_string())? else {
        return Ok(());
    };
    let replace = matches!(action, FindAction::Replace | FindAction::ReplaceAll);
    if replace && STATE.with(|slot| slot.borrow().as_ref().unwrap().app.text_readonly()) {
        return Err("This document is read-only".into());
    }
    if action == FindAction::ReplaceAll {
        let count = STATE.with(|slot| slot.borrow_mut().as_mut().unwrap().app.replace_all(&search, &replacement))?;
        if count > 0 {
            refresh();
        }
        msg(hwnd, &suite42_app::localization::count_text("Replaced %d occurrence.|Replaced %d occurrences.", count), MB_OK);
        return Ok(());
    }
    let Some(edit) = STATE.with(|slot| {
        let slot = slot.borrow();
        let state = slot.as_ref()?;
        (state.app.supports_find_replace() && state.app.uses_rich_edit()).then_some(state.edit)
    }) else {
        return Ok(());
    };
    let projection = |raw: &[u16]| {
        String::from_utf16(raw)
            .map(|text| text.replace('\r', "\n"))
            .map_err(|_| "Invalid UTF-16 in editor text")
    };
    let raw = crate::proofing::raw_text_for_search(edit)?;
    let mut selected = crate::rich_edit::selection(edit);
    let mut text = projection(&raw)?;
    let mut changed = false;
    if replace {
        if let Some(value) = search
            .selected(&text, selected, &replacement)
            .map_err(|error| error.to_string())?
        {
            let original = raw.get(selected.0..selected.1).ok_or("Invalid selection")?;
            let inserted: Vec<_> = value.encode_utf16().collect();
            if original != inserted {
                native_rich_replace(edit, selected, &value, &raw)?;
                changed = true;
                text = projection(&crate::proofing::raw_text_for_search(edit)?)?;
                selected = crate::rich_edit::selection(edit);
            }
        }
    }
    let result = search
        .find(&text, selected, action == FindAction::Previous)
        .map_err(|error| error.to_string())?;
    SetFocus(edit);
    if let Some(range) = result {
        crate::rich_edit::set_selection(edit, range);
        SendMessageW(edit, EM_SCROLLCARET, 0, 0);
    } else if !changed {
        msg(hwnd, "Text not found.", MB_OK);
    }
    Ok(())
}

/// Appends an app's toolbar menu (`App::toolbar_menu`) to `menu`, with each command's enabled state.
unsafe fn append_toolbar_menu(menu: HMENU, entries: &[Option<(u16, &'static str)>]) {
    for entry in entries {
        match entry {
            None => {
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
            }
            Some((id, title)) => {
                let state = STATE.with(|s| s.borrow().as_ref().unwrap().app.command_state(*id));
                let state = effective_command_state(*id, state);
                let flags = MF_STRING | if state.enabled { MF_ENABLED } else { MF_GRAYED };
                AppendMenuW(menu, flags, *id as usize, wide(&crate::localization::menu(title)).as_ptr());
            }
        }
    }
}

/// Opens the menu of a toolbar `button` whose command has one; `false` when it is an ordinary command.
unsafe fn toolbar_menu(hwnd: HWND, id: u16, button: HWND) -> bool {
    let entries = STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref()?;
        s.toolbar.iter().any(|&(i, b)| i == id && b == button).then(|| s.app.toolbar_menu(id)).flatten()
    });
    let Some(entries) = entries else { return false };
    let menu = CreatePopupMenu();
    append_toolbar_menu(menu, &entries);
    let mut r: RECT = zeroed();
    GetWindowRect(button, &mut r);
    let selected = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTALIGN | TPM_TOPALIGN, r.left, r.bottom, 0, hwnd, null());
    DestroyMenu(menu);
    if selected != 0 {
        command(hwnd, selected as u16, 0);
    }
    true
}

unsafe fn command(hwnd: HWND, id: u16, notify: u16) {
    trace_command("received", id, notify);
    if REFRESHING.with(|refreshing| refreshing.get()) {
        // RichEdit/TSF can pump posted messages during a model refresh. Keep
        // actual menu and toolbar clicks; ignore generated control notifications.
        if id != EDIT as u16 && id != LIST as u16 && notify == 0 {
            STATE.with(|state| {
                if let Some(state) = state.borrow_mut().as_mut() {
                    if state.deferred_commands.len() < 256 {
                        state.deferred_commands.push((id, notify));
                    }
                }
            });
        }
        return;
    }
    if is_inspector_command(id) {
        inspector_command(hwnd, id);
        return;
    }
    // While the inspector waits for an answer to a host question, the menus and keys wait too.
    if crate::inspector::asking() && id != EDIT as u16 && id != LIST as u16 && notify <= 1 {
        return;
    }
    if host_command(hwnd, id) {
        return;
    }
    if id==EDIT as u16 && notify==EN_CHANGE as u16 && PLAIN_EDIT_DEPTH.with(|depth|depth.get()>0) {
        PLAIN_EDIT_CHANGED.with(|changed|changed.set(true));
        return;
    }
    // Control notifications are not app commands. In particular, RichEdit
    // emits EN_UPDATE on focus/layout changes; treating ID 101 as an action
    // reloads the editor, which emits another EN_UPDATE and starves modal UI.
    if (id == EDIT as u16 && notify != EN_CHANGE as u16)
        || (id == LIST as u16 && notify != LBN_SELCHANGE as u16)
    {
        return;
    }
    if id == CLEAR_RECENTS {
        let app = STATE.with(|state| state.borrow().as_ref().unwrap().app.name());
        if let Err(error) = crate::recents::clear(app) {
            msg(hwnd, &error, MB_OK | MB_ICONERROR);
        }
        update_recent_menu();
        return;
    }
    if (RECENT_FIRST..CLEAR_RECENTS).contains(&id) {
        let path = STATE.with(|state| {
            state
                .borrow()
                .as_ref()
                .unwrap()
                .recent_paths
                .get(usize::from(id - RECENT_FIRST))
                .cloned()
        });
        if let Some(path) = path {
            open_paths(hwnd, vec![path]);
        }
        return;
    }
    if (LANGUAGE_FIRST..LANGUAGE_FIRST + crate::localization::LANGUAGES.len() as u16).contains(&id)
    {
        if let Err(error) = language_command(hwnd, usize::from(id - LANGUAGE_FIRST)) {
            msg(hwnd, &error, MB_OK | MB_ICONERROR);
        }
        return;
    }
    if id == TOOLBAR_MORE {
        let (button, items) = STATE.with(|s| {
            let s = s.borrow();
            let s = s.as_ref().unwrap();
            let items = s
                .toolbar
                .iter()
                .zip(&s.toolbar_info)
                .filter(|((_, h), _)| IsWindowVisible(*h) == 0)
                .map(|(&(id, _), &(title, _, _))| {
                    let state = match id {
                        UNDO => crate::CommandState { enabled: s.app.can_undo(), checked: false },
                        REDO => crate::CommandState { enabled: s.app.can_redo(), checked: false },
                        _ => s.app.command_state(id),
                    };
                    (id, title, state)
                })
                .collect::<Vec<_>>();
            (s.toolbar_more, items)
        });
        if !items.is_empty() {
            let menu = CreatePopupMenu();
            for (id, title, state) in items {
                // A command with a toolbar menu becomes a submenu of "More…".
                let submenu = STATE.with(|s| s.borrow().as_ref().unwrap().app.toolbar_menu(id));
                if let Some(entries) = submenu.filter(|_| state.enabled) {
                    let popup = CreatePopupMenu();
                    append_toolbar_menu(popup, &entries);
                    AppendMenuW(menu, MF_POPUP, popup as usize, wide(&crate::localization::menu(title)).as_ptr());
                    continue;
                }
                let state=effective_command_state(id,state);
                let flags = MF_STRING
                    | if state.enabled { MF_ENABLED } else { MF_GRAYED }
                    | if state.checked {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    };
                AppendMenuW(
                    menu,
                    flags,
                    id as usize,
                    wide(&crate::localization::menu(title)).as_ptr(),
                );
            }
            let mut r: RECT = zeroed();
            GetWindowRect(button, &mut r);
            let selected = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY,
                r.left,
                r.bottom,
                0,
                hwnd,
                null(),
            );
            DestroyMenu(menu);
            if selected != 0 {
                command(hwnd, selected as u16, 0);
            }
        }
        return;
    }
    if matches!(id,TOGGLE_SIDEBAR|TOGGLE_TOOLBAR|TOGGLE_STATUS|TOGGLE_RULERS){
        STATE.with(|slot|{
            let mut slot=slot.borrow_mut();let s=slot.as_mut().unwrap();if s.presentation_placement.is_some(){return}
            match id{
                TOGGLE_SIDEBAR if s.app.list_visible()=>s.panels.sidebar=!s.panels.sidebar,
                TOGGLE_TOOLBAR=>s.panels.toolbar=!s.panels.toolbar,
                TOGGLE_STATUS=>s.panels.status=!s.panels.status,
                TOGGLE_RULERS if s.app.rich_ruler().is_some()=>s.panels.rulers=!s.panels.rulers,
                _=>{}
            }
        });
        let previous_focus=GetFocus();
        layout(hwnd);sync_panel_menu();remember_window_layout(hwnd);
        if previous_focus.is_null()||IsWindowVisible(previous_focus)==0{
            let target=STATE.with(|slot|{let slot=slot.borrow();let s=slot.as_ref().unwrap();if IsWindowVisible(s.table)!=0{s.table}else if IsWindowVisible(s.edit)!=0{s.edit}else{s.canvas}});SetFocus(target);
        }
        DrawMenuBar(hwnd);return;
    }
    if id == TOGGLE_PRINT_LAYOUT {
        let edit = STATE.with(|slot| {
            let mut slot = slot.borrow_mut();
            let s = slot.as_mut().unwrap();
            s.ruler_format = None;
            (s.app.uses_rich_edit() && s.app.rich_ruler().is_some()).then_some(s.edit)
        });
        if let Some(edit) = edit {
            let on = !crate::rich_pages::requested();
            crate::rich_pages::set_requested(edit, on);
            // DOC42 keeps its Pages | Continuous view in step with the menu.
            STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.set_continuous_layout(!on));
            let (segs, tooltip) = STATE.with(|s| {
                let s = s.borrow();
                let s = s.as_ref().unwrap();
                (crate::text_editor::switch_segments(s.app.as_ref()), s.tooltip)
            });
            crate::text_editor::sync_switch(hwnd, segs, tooltip);
            layout(hwnd);
            sync_panel_menu();
            SetFocus(edit);
        }
        return;
    }
    if id==CHECK_SPELLING{
        let edit=STATE.with(|slot|{let slot=slot.borrow();let state=slot.as_ref().unwrap();(state.app.uses_rich_edit()&&!state.app.text_readonly()&&IsWindowVisible(state.edit)!=0&&state.async_open.is_none()).then_some(state.edit)});
        if let Some(edit)=edit{if let Err(error)=crate::proofing::show(hwnd,edit,|range,value,expected|native_rich_replace(edit,range,value,expected)){msg(hwnd,&crate::localization::text(&error),MB_OK|MB_ICONERROR);}}
        update_caption();return;
    }
    if id == TOGGLE_PROOFING {
        STATE.with(|state| {
            let state = state.borrow();
            let state = state.as_ref().unwrap();
            if state.app.uses_rich_edit() {
                crate::rich_edit::set_proofing(
                    state.edit,
                    !crate::rich_edit::proofing_enabled(state.edit),
                );
            }
        });
        refresh();
        return;
    }
    if matches!(
        id,
        CONFIGURE_CALIBRATION | TOGGLE_CALIBRATION | CALIBRATION_SHEET
    ) {
        if let Err(error) = calibration_command(hwnd, id) {
            msg(hwnd, &error, MB_OK | MB_ICONERROR);
        }
        refresh();
        return;
    }
    if id == CANCEL_OPEN {
        cancel_pending_open();
        refresh();
        return;
    }
    if id==RECOVER_DOCUMENT{
        if let Err(error)=recover_document(hwnd){msg(hwnd,&error,MB_OK|MB_ICONERROR);}return;
    }
    if matches!(id, NEW | NEW_WINDOW) {
        if id == NEW && !STATE.with(|s| s.borrow().as_ref().unwrap().app.supports_new()) {
            return;
        }
        // File > New opens a blank document at once; New Window shows the start window, as at launch.
        if let Err(error) = spawn_window(None, id == NEW) {
            msg(hwnd, &error, MB_OK | MB_ICONERROR);
        }
        return;
    }
    if id != LIST as u16 && (id != EDIT as u16 || notify == EN_CHANGE as u16) {
        cancel_pending_open();
    }
    if id == EDIT as u16 && (notify == EN_SETFOCUS as u16 || notify == EN_KILLFOCUS as u16) {
        let table = STATE.with(|s| {
            s.borrow()
                .as_ref()
                .and_then(|st| st.app.uses_custom_grid().then_some(st.table))
        });
        if let Some(table) = table.filter(|t| !t.is_null()) {
            let focused = notify == EN_SETFOCUS as u16;
            if focused || sheet_list_hwnd() != Some(GetFocus()) {
                crate::grid::on_formula_bar_focus(table, focused);
            }
            InvalidateRect(hwnd, null(), 0);
        }
        return;
    }
    if id == EDIT as u16 && notify == EN_CHANGE as u16 {
        let h = STATE.with(|s| s.borrow().as_ref().unwrap().edit);
        let rich = STATE.with(|s| s.borrow().as_ref().unwrap().app.uses_rich_edit());
        let native_edits = STATE.with(|s| s.borrow().as_ref().unwrap().app.native_text_edits());
        if rich && native_edits {
            // The app compares the editor's plain text with its projection and turns the difference into one edit
            // of its own text (DOC42 Markdown/HTML and text files), then reformats the editor.
            let selection = crate::rich_edit::selection(h);
            let result = crate::proofing::raw_text_for_search(h).and_then(|native| {
                STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.edit_native_text(&native, selection))
            });
            if let Err(e) = result {
                msg(hwnd, &e, MB_OK | MB_ICONERROR);
            }
            if STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.take_rich_reload()) {
                reload_text_editor(h);
            }
            update_caption();
            return;
        }
        if rich {
            let result = crate::rich_edit::extract(h).and_then(|bytes| {
                let selection = crate::rich_edit::selection(h);
                STATE.with(|s| {
                    s.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .app
                        .edit_rich_text(&bytes, selection)
                })
            });
            if let Err(e) = result {
                msg(hwnd, &e, MB_OK | MB_ICONERROR);
                refresh();
            } else {
                let reload = STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.take_rich_reload());
                if reload {
                    let rtf = STATE.with(|s| s.borrow().as_ref().unwrap().app.rich_text());
                    if let Some(rtf) = rtf {
                        let previous = REFRESHING.with(|x| x.replace(true));
                        let _ = crate::rich_edit::load(h, &rtf);
                        REFRESHING.with(|x| x.set(previous));
                        apply_requested_rich_selection();
                    }
                }
                crate::rich_pages::invalidate();
                schedule_rich_sidebar_refresh(hwnd);
                update_caption();
            }
            return;
        }
        let n = GetWindowTextLengthW(h) as usize;
        let mut b = vec![0u16; n + 1];
        GetWindowTextW(h, b.as_mut_ptr(), b.len() as i32);
        let custom_table = STATE.with(|s| {
            s.borrow()
                .as_ref()
                .and_then(|st| st.app.uses_custom_grid().then_some(st.table))
        });
        let origin = custom_table
            .filter(|t| !t.is_null())
            .and_then(|t| crate::grid::formula_origin(t));
        let result = match String::from_utf16(&b[..n]) {
            Ok(text) => STATE.with(|s| {
                let mut s = s.borrow_mut();
                let s = s.as_mut().unwrap();
                let cur_sheet = s.app.grid_sheets().map(|(_, cur)| cur);
                if let (Some((orig_sheet, (or, oc))), Some(cur_sheet)) = (origin, cur_sheet) {
                    if orig_sheet != cur_sheet {
                        s.app.select_grid_sheet(orig_sheet);
                        s.app.select_cell(or, oc);
                        let res = s.app.edit(text);
                        s.app.select_grid_sheet(cur_sheet);
                        return res;
                    }
                }
                s.app.edit(text)
            }),
            Err(_) => Err("Invalid UTF-16 input cannot be saved.".into()),
        };
        if let Some(table) = custom_table.filter(|t| !t.is_null()) {
            crate::grid::on_formula_bar_changed(table);
        }
        InvalidateRect(hwnd, null(), 0);
        if let Err(e) = result {
            msg(hwnd, &e, MB_OK | MB_ICONERROR);
            refresh()
        } else {
            let (table, grid, sparse, cell, list, items, selected) = STATE.with(|s| {
                let s = s.borrow();
                let s = s.as_ref().unwrap();
                (
                    s.table,
                    if s.app.uses_custom_grid(){None}else{s.app.table()},
                    if s.app.uses_custom_grid(){s.app.sparse_table().or_else(||s.app.table().and_then(crate::SparseTable::from_dense))}else{None},
                    s.app.selected_cell(),
                    s.list,
                    s.app.items(),
                    s.app.selected(),
                )
            });
            let _ = cell;
            STATE.with(|s|s.borrow_mut().as_mut().unwrap().sparse_grid=sparse);
            update_table(table, grid.as_deref());
            if !items.is_empty() {
                REFRESHING.with(|x| x.set(true));
                SendMessageW(list, LB_RESETCONTENT, 0, 0);
                for item in items {
                    SendMessageW(list, LB_ADDSTRING, 0, wide(&item).as_ptr() as isize);
                }
                SendMessageW(list, LB_SETCURSEL, selected, 0);
                REFRESHING.with(|x| x.set(false));
                flush_deferred_commands();
            }
            update_caption()
        }
        return;
    }
    if id == LIST as u16 && notify == LBN_SELCHANGE as u16 {
        let (l, edit, rich_sidebar) = STATE.with(|s| {
            let s = s.borrow();
            let s = s.as_ref().unwrap();
            (s.list, s.edit, s.app.live_rich_sidebar())
        });
        let i = SendMessageW(l, LB_GETCURSEL, 0, 0);
        if i >= 0 {
            if rich_sidebar {
                let result = crate::proofing::raw_text_for_search(edit).and_then(|native| {
                    STATE.with(|s| s.borrow().as_ref().unwrap().app.rich_sidebar_selection(i as usize, &native))
                });
                match result {
                    Ok(Some(selection)) => {
                        SetFocus(edit);
                        crate::rich_edit::set_selection(edit, selection);
                        SendMessageW(edit, EM_SCROLLCARET, 0, 0);
                        STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.set_rich_selection(selection));
                        update_caption();
                    }
                    Ok(None) => {}
                    Err(error) => { msg(hwnd, &error, MB_OK | MB_ICONERROR); }
                }
                return;
            }
            let point_table = STATE.with(|s| {
                let s = s.borrow();
                let st = s.as_ref().unwrap();
                (st.app.uses_custom_grid() && st.app.grid_sheets().is_some()).then_some(st.table)
            });
            if let Some(table) = point_table.filter(|t| !t.is_null() && crate::grid::is_pointing(*t)) {
                crate::grid::begin_cross_sheet_point(table, i as usize);
                SendMessageW(l, LB_SETCURSEL, i as usize, 0);
                InvalidateRect(hwnd, null(), 0);
                return;
            }
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                let a = &mut s.as_mut().unwrap().app;
                if a.grid_sheets().is_some() {
                    a.select_grid_sheet(i as usize);
                } else {
                    a.select(i as usize);
                }
            });
            refresh();
            SendMessageW(l, LB_SETCURSEL, i as usize, 0);
        }
        return;
    }
    match id {
        OPEN => {
            if let Some(path) = choose_open_path(hwnd) {
                open_paths(hwnd, vec![path]);
            }
        }
        SAVE => {
            save(hwnd);
        }
        SAVE_AS => {
            save_mode(hwnd, true);
        }
        id if (SAVE_AS_FORMAT_FIRST..SAVE_AS_FORMAT_FIRST + 64).contains(&id) => {
            let format = STATE.with(|s| {
                s.borrow().as_ref().unwrap().app.save_formats().get(usize::from(id - SAVE_AS_FORMAT_FIRST)).map(|f| f.id)
            });
            if let Some(format) = format {
                save_in_format(hwnd, true, Some(format));
            }
        }
        EXIT => {
            SendMessageW(hwnd, WM_CLOSE, 0, 0);
            return;
        }
        // Ctrl+W closes this window (one document per window; unsaved changes are asked about on close).
        crate::menu_table::CLOSE_WINDOW => {
            SendMessageW(hwnd, WM_CLOSE, 0, 0);
            return;
        }
        // Edit › Cut/Copy/Paste/Select All act on the focused control; their keys stay with that control.
        crate::menu_table::CUT | crate::menu_table::COPY | crate::menu_table::PASTE | crate::menu_table::SELECT_ALL => {
            let focus = GetFocus();
            if !focus.is_null() {
                match id {
                    crate::menu_table::CUT => SendMessageW(focus, WM_CUT, 0, 0),
                    crate::menu_table::COPY => SendMessageW(focus, WM_COPY, 0, 0),
                    crate::menu_table::PASTE => SendMessageW(focus, WM_PASTE, 0, 0),
                    _ => SendMessageW(focus, EM_SETSEL, 0, -1isize as LPARAM),
                };
            }
            return;
        }
        crate::menu_table::FULL_SCREEN => {
            toggle_full_screen(hwnd);
            return;
        }
        crate::menu_table::KEYBOARD_SHORTCUTS => {
            let rows = suite42_app::menus::shared_keys();
            let mut text = String::new();
            for row in rows {
                text.push_str(&format!("{}\t{}\n", crate::localization::text(row.title), row.keys[1]));
            }
            msg(hwnd, &text, MB_OK | MB_ICONINFORMATION);
            return;
        }
        FIND | REPLACE => {
            // Find & Replace live on the inspector's Find tab beside the document.
            if STATE.with(|s| s.borrow().as_ref().unwrap().app.supports_find_replace()) {
                crate::inspector::show_find(id == REPLACE);
                remember_inspector();
                layout(hwnd);
            }
            return;
        }
        ABOUT => {
            trace_command("about_begin", id, notify);
            let text = STATE.with(|s| {
                let state = s.borrow();
                let app = &state.as_ref().unwrap().app;
                let mut text = format!("{}\n\n{}", app.name(), app.status());
                if let Some((name, email)) = suite42_app::desktop_developer(app.name()) {
                    text.push_str(&format!("\n\n{} · {name}\n{email}", crate::localization::text("Author")));
                }
                text
            });
            msg(hwnd, &text, MB_OK | MB_ICONINFORMATION);
            trace_command("about_end", id, notify);
        }
        _ => {
            let (edit, rich) = STATE.with(|s| {
                let s = s.borrow();
                let s = s.as_ref().unwrap();
                (s.edit, s.app.uses_rich_edit())
            });
            if rich {
                let selection = crate::rich_edit::selection(edit);
                STATE.with(|s| {
                    s.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .app
                        .set_rich_selection(selection)
                });
            }
            if matches!(
                id,
                CREATE_BARCODE
                    | IMPORT_MARK
                    | INSERT_MARK
                    | CREATE_SIGNATURE
                    | LEARN_SIGNATURE
                    | CREATE_STAMP
                    | EXPORT_TECHNICAL
                    | INSERT_TECHNICAL
                    | EDIT_TECHNICAL
            ) {
                let result = match id {
                    CREATE_BARCODE | EXPORT_TECHNICAL => {
                        production_command(hwnd, id)
                    }
                    INSERT_TECHNICAL | EDIT_TECHNICAL => {
                        technical_command(hwnd, id == EDIT_TECHNICAL)
                    }
                    CREATE_SIGNATURE | LEARN_SIGNATURE | CREATE_STAMP => generator_command(hwnd, id),
                    _ => mark_command(hwnd, id),
                };
                if let Err(error) = result {
                    msg(hwnd, &error, MB_OK | MB_ICONERROR);
                }
                if id == INSERT_MARK {
                    refresh();
                }
                return;
            }
            let (file_action, request, enabled) = STATE.with(|s| {
                let s = s.borrow();
                let a = &s.as_ref().unwrap().app;
                (
                    a.file_actions().iter().find(|a| a.id == id).copied(),
                    a.input_request(id),
                    a.command_state(id).enabled,
                )
            });
            if !effective_command_state(id,crate::CommandState{enabled,checked:false}).enabled {
                return;
            }
            let native_format=STATE.with(|slot|slot.borrow().as_ref().unwrap().app.rich_format_command(id));
            if let Some(format)=native_format{
                if let Err(error)=native_rich_format(hwnd,edit,format){msg(hwnd,&error,MB_OK|MB_ICONERROR);}
                return;
            }
            if let Some(a) = file_action {
                run_file_action_flow(hwnd, id, a, None);
                return;
            }
            let clipboard_request =
                STATE.with(|s| s.borrow().as_ref().unwrap().app.clipboard_request(id));
            if let Some(request) = clipboard_request {
                let result = match request {
                    crate::ClipboardRequest::WriteText(text) => {
                        crate::clipboard::write_text(hwnd, &text)
                    }
                    crate::ClipboardRequest::WriteData { format, bytes } => {
                        crate::clipboard::write_data(hwnd, &format, &bytes)
                    }
                    crate::ClipboardRequest::WriteDataAndText {
                        format,
                        bytes,
                        text,
                    } => crate::clipboard::write_data_and_text(hwnd, &format, &bytes, &text),
                    crate::ClipboardRequest::ReadDataOrText(format) => {
                        match crate::clipboard::read_data_or_text(hwnd, &format) {
                            Ok(crate::clipboard::ClipboardValue::Data(bytes)) => STATE.with(|s| {
                                s.borrow_mut()
                                    .as_mut()
                                    .unwrap()
                                    .app
                                    .clipboard_data(id, bytes)
                            }),
                            Ok(crate::clipboard::ClipboardValue::Text(text)) => STATE.with(|s| {
                                s.borrow_mut()
                                    .as_mut()
                                    .unwrap()
                                    .app
                                    .clipboard_text(id, text)
                            }),
                            Err(error) => Err(error),
                        }
                    }
                    crate::ClipboardRequest::ReadData(format) => {
                        crate::clipboard::read_data(hwnd, &format).and_then(|bytes| {
                            STATE.with(|s| {
                                s.borrow_mut()
                                    .as_mut()
                                    .unwrap()
                                    .app
                                    .clipboard_data(id, bytes)
                            })
                        })
                    }
                    crate::ClipboardRequest::ReadText => crate::clipboard::read_text(hwnd)
                        .and_then(|text| {
                            STATE.with(|s| {
                                s.borrow_mut()
                                    .as_mut()
                                    .unwrap()
                                    .app
                                    .clipboard_text(id, text)
                            })
                        }),
                };
                if let Err(e) = result {
                    msg(hwnd, &e, MB_OK | MB_ICONERROR);
                }
                refresh();
                return;
            }
            let preview = STATE.with(|s| s.borrow().as_ref().unwrap().app.rich_preview(id));
            if let Some(geometry) = preview {
                let edit = STATE.with(|s| s.borrow().as_ref().unwrap().edit);
                if let Err(e) = crate::rich_preview::open(hwnd, edit, geometry) {
                    msg(hwnd, &e, MB_OK | MB_ICONERROR);
                }
                return;
            }
            let job = STATE.with(|s| s.borrow().as_ref().unwrap().app.print_job(id));
            if let Some(job) = job {
                if let Err(e) = print_job(hwnd, &job) {
                    msg(hwnd, &e, MB_OK | MB_ICONERROR);
                }
                return;
            }
            let dialog_request =
                STATE.with(|s| s.borrow().as_ref().unwrap().app.dialog_request(id));
            if let Some(request) = dialog_request {
                let result = match request {
                    crate::DialogRequest::Confirmation{title,text}=>Some(crate::DialogResult::Confirmed(
                        MessageBoxW(hwnd,wide(&text).as_ptr(),wide(&crate::localization::text(title)).as_ptr(),MB_YESNO|MB_ICONQUESTION)==IDYES
                    )),
                    crate::DialogRequest::BatchFolder{input,title}=>{
                        match pick_multiple_files(hwnd,input){
                            Ok(Some(inputs)) if !inputs.is_empty()=>pick_folder(hwnd,title).map(|output|crate::DialogResult::Files{inputs,output:output.into()}),
                            Ok(_)=>None,Err(error)=>{msg(hwnd,&error,MB_OK|MB_ICONERROR);None}
                        }
                    },
                    crate::DialogRequest::CombineFiles{input,output}=>{
                        match pick_multiple_files(hwnd,input){
                            Ok(Some(inputs))if !inputs.is_empty()=>{
                                if let Some(path)=file_dialog(hwnd,true,output.extension,output.format,output.pattern,Some(output.title),None){
                                    if path.exists(){msg(hwnd,"This file already exists; choose a new output file",MB_OK|MB_ICONWARNING);None}
                                    else if path.extension().and_then(|e|e.to_str()).is_none_or(|e|!e.eq_ignore_ascii_case(output.extension)){msg(hwnd,&format!("Choose a file name ending in .{}",output.extension),MB_OK|MB_ICONWARNING);None}
                                    else{Some(crate::DialogResult::Files{inputs,output:path})}
                                }else{None}
                            },Ok(_)=>None,Err(error)=>{msg(hwnd,&error,MB_OK|MB_ICONERROR);None}
                        }
                    },
                    crate::DialogRequest::Report(report)=>{crate::report::show(hwnd,id,report);None},
                    crate::DialogRequest::Information { title, text } => {
                        MessageBoxW(hwnd,wide(&text).as_ptr(),wide(&crate::localization::text(title)).as_ptr(),MB_OK|MB_ICONINFORMATION);
                        None
                    }
                    crate::DialogRequest::RichTextStatistics { title, mut text, describe } => {
                        let (start, end) = crate::rich_edit::selection(edit);
                        let (document_lines, selected_lines) = crate::rich_edit::layout_line_counts(edit, (start, end));
                        let lines = crate::localization::text("Lines");
                        text.push_str(&format!("\n{lines}: {document_lines}"));
                        if start < end {
                            let details = crate::proofing::raw_text_for_search(edit).ok()
                                .and_then(|raw| raw.get(start..end).and_then(describe))
                                .unwrap_or_else(|| crate::localization::text("Selection statistics unavailable"));
                            text.push_str("\n\n");
                            text.push_str(&details);
                            if let Some(count) = selected_lines {
                                text.push_str(&format!("\n{lines}: {count}"));
                            }
                        }
                        MessageBoxW(hwnd, wide(&text).as_ptr(), wide(&crate::localization::text(title)).as_ptr(), MB_OK | MB_ICONINFORMATION);
                        return;
                    }
                    crate::DialogRequest::GridChoices { values, checked } => {
                        let grid = STATE.with(|slot| slot.borrow().as_ref().unwrap().table);
                        let menu = CreatePopupMenu();
                        if menu.is_null() {
                            msg(hwnd, "Could not open the value list", MB_OK | MB_ICONERROR);
                            return;
                        }
                        let added = values.iter().enumerate().all(|(index, value)| {
                            let label = if value.is_empty() {
                                crate::localization::text("(Blank)")
                            } else {
                                value.chars().map(|c| if c.is_control() { ' ' } else { c })
                                    .collect::<String>().replace('&', "&&")
                            };
                            let flags = MF_STRING | if checked == Some(index) { MF_CHECKED } else { 0 };
                            AppendMenuW(menu, flags, index + 1, wide(&label).as_ptr()) != 0
                        });
                        let anchor = crate::grid::choice_anchor(grid);
                        let chosen = if added {
                            TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, anchor.x, anchor.y, 0, hwnd, null())
                        } else {
                            0
                        };
                        DestroyMenu(menu);
                        if !added {
                            msg(hwnd, "Could not open the value list", MB_OK | MB_ICONERROR);
                        }
                        (chosen as usize).checked_sub(1).and_then(|index| values.into_iter().nth(index))
                            .map(crate::DialogResult::GridChoice)
                    }
                    crate::DialogRequest::Color(c) => {
                        crate::dialogs::color(hwnd, c).map(crate::DialogResult::Color)
                    }
                    crate::DialogRequest::Font => {
                        crate::dialogs::font(hwnd).map(crate::DialogResult::Font)
                    }
                    crate::DialogRequest::PageSetup(margins) => {
                        crate::dialogs::page_setup(hwnd, margins)
                            .map(crate::DialogResult::PageSetup)
                    }
                };
                if let Some(result) = result {
                    if let Err(e) = STATE.with(|s| {
                        s.borrow_mut()
                            .as_mut()
                            .unwrap()
                            .app
                            .dialog_result(id, result)
                    }) {
                        msg(hwnd, &e, MB_OK | MB_ICONERROR);
                    }
                }
                refresh();
                return;
            }
            if let Some(mut req) = request {
                let folders =
                    STATE.with(|s| s.borrow().as_ref().unwrap().app.input_folder_fields(id));
                for (index, title) in folders {
                    let Some(path) = pick_folder(hwnd, title) else {
                        return;
                    };
                    let Some(field) = req.fields.get_mut(index) else {
                        return;
                    };
                    field.1 = path;
                }
                let (multiline, password) = STATE.with(|s| {
                    let s = s.borrow();
                    let a = &s.as_ref().unwrap().app;
                    (a.input_multiline_fields(id), a.password_input(id))
                });
                let choices = STATE.with(|s| s.borrow().as_ref().unwrap().app.input_choices(id));
                // A command form: the inspector shows it beside the document and runs it on its button (or applies a
                // property form live). Password forms still wait for their answer before anything else happens.
                if password || !crate::inspector::fits_form(req.fields.len(), &multiline) {
                    if let Some(mut values) =
                        crate::prompt::show_choices_for_fields(hwnd, &req, &multiline, password, &choices)
                    {
                        let _ = apply_input(hwnd, id, &mut values, password, true);
                    }
                } else {
                    let live = STATE.with(|s| s.borrow().as_ref().unwrap().app.input_live(id));
                    LIVE_APPLIED.with(|c| c.set(false));
                    crate::inspector::show_form(crate::inspector::Form {
                        command: Some(id),
                        title: req.title.to_string(),
                        fields: req.fields.iter().map(|(l, v)| (l.to_string(), v.clone())).collect(),
                        multiline,
                        password,
                        choices,
                        readonly: Vec::new(),
                        live,
                    });
                }
                refresh();
                apply_requested_rich_selection();
                return;
            }
            let (edit, rich) = STATE.with(|s| {
                let s = s.borrow();
                let s = s.as_ref().unwrap();
                (s.edit, s.app.uses_rich_edit())
            });
            if rich {
                let selection = crate::rich_edit::selection(edit);
                STATE.with(|s| {
                    s.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .app
                        .set_rich_selection(selection)
                });
            }
            let r = STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.action(id));
            if let Err(e) = r {
                msg(hwnd, &e, MB_OK | MB_ICONERROR);
            } else {
                let url = STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.take_external_url());
                if let Some(url) = url {
                    let valid = url.len() <= 4096
                        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
                        && (url.starts_with("https://")
                            || url.starts_with("http://")
                            || url.starts_with("mailto:"));
                    if !valid {
                        msg(
                            hwnd,
                            "This link has an unsupported or invalid address.",
                            MB_OK | MB_ICONERROR,
                        );
                    } else {
                        let target = wide(&url);
                        if ShellExecuteW(
                            hwnd,
                            null(),
                            target.as_ptr(),
                            null(),
                            null(),
                            SW_SHOWNORMAL,
                        ) as isize
                            <= 32
                        {
                            msg(hwnd, "Could not open this link.", MB_OK | MB_ICONERROR);
                        }
                    }
                }
                let pending =
                    STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.take_pending_open());
                if let Some(path) = pending {
                    if confirm(hwnd) {
                        if let Err(e) = open_document_path(path) {
                            msg(hwnd, &e, MB_OK | MB_ICONERROR);
                        }
                    }
                }
            }
        }
    }
    refresh();
    apply_requested_rich_selection();
    if id == UNDO || id == REDO {
        let (edit, selection) = STATE.with(|s| {
            let s = s.borrow();
            let s = s.as_ref().unwrap();
            (s.edit, s.app.rich_selection_to_restore())
        });
        if let Some(selection) = selection {
            crate::rich_edit::set_selection(edit, selection);
        }
    }
}
unsafe fn sync_panel_menu(){
    let (menu,items)=STATE.with(|slot|{let slot=slot.borrow();let s=slot.as_ref().unwrap();(s.menu,[(TOGGLE_SIDEBAR,s.app.list_visible(),s.panels.sidebar),(TOGGLE_TOOLBAR,!s.toolbar.is_empty(),s.panels.toolbar),(TOGGLE_STATUS,true,s.panels.status),(TOGGLE_RULERS,s.app.rich_ruler().is_some(),s.panels.rulers)])});
    for (id,available,shown) in items{
        EnableMenuItem(menu,id as u32,MF_BYCOMMAND|if available{MF_ENABLED}else{MF_GRAYED});
        CheckMenuItem(menu,id as u32,MF_BYCOMMAND|if available&&shown{MF_CHECKED}else{MF_UNCHECKED});
    }
    let checked = if crate::rich_pages::requested() { MF_CHECKED } else { MF_UNCHECKED };
    CheckMenuItem(menu, TOGGLE_PRINT_LAYOUT as u32, MF_BYCOMMAND | checked);
}
unsafe fn update_caption() {
    let (h, status, menu, title, info, u, r, actions) = STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref().unwrap();
        (
            s.hwnd,
            s.status,
            s.menu,
            // Windows 11 title: "File — DOC42"; the Modified state is shown only in the status bar.
            format!(
                "{} — {}",
                s.path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|x| x.to_string_lossy().into_owned())
                    .unwrap_or_else(|| crate::localization::text("Untitled")),
                s.app.name()
            ),
            s.status_text(),
            s.app.can_undo(),
            s.app.can_redo(),
            s.app
                .actions()
                .iter()
                .chain(s.app.view_actions().iter())
                .map(|&(id, _)| (id, s.app.command_state(id)))
                .chain(
                    s.app
                        .file_actions()
                        .iter()
                        .map(|action| (action.id, s.app.command_state(action.id))),
                )
                .chain(
                    s.app
                        .command_specs()
                        .into_iter()
                        .map(|c| (c.id, s.app.command_state(c.id))),
                )
                .collect::<Vec<_>>(),
        )
    });
    for (id, state) in actions {
        let state=effective_command_state(id,state);
        EnableMenuItem(
            menu,
            id as u32,
            MF_BYCOMMAND | if state.enabled { MF_ENABLED } else { MF_GRAYED },
        );
        CheckMenuItem(
            menu,
            id as u32,
            MF_BYCOMMAND
                | if state.checked {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                },
        );
        update_toolbar_command(id,state);
    }
    SetWindowTextW(h, wide(&title).as_ptr());
    SetWindowTextW(status, wide(&info).as_ptr());
    sync_spreadsheet_chrome(h);
    EnableMenuItem(
        menu,
        UNDO as u32,
        MF_BYCOMMAND | if u { MF_ENABLED } else { MF_GRAYED },
    );
    EnableMenuItem(
        menu,
        REDO as u32,
        MF_BYCOMMAND | if r { MF_ENABLED } else { MF_GRAYED },
    );
    sync_host_buttons(u, r);
    invalidate_chrome(h);
    let opening = STATE.with(|s| s.borrow().as_ref().is_some_and(|s| s.async_open.is_some()));
    EnableMenuItem(
        menu,
        CANCEL_OPEN as u32,
        MF_BYCOMMAND | if opening { MF_ENABLED } else { MF_GRAYED },
    );
    sync_panel_menu();
    DrawMenuBar(h);
}
/// Spreadsheet chrome that follows the selection: the name box text and the status chip in the tab bar.
unsafe fn sync_spreadsheet_chrome(hwnd: HWND) {
    let Some((name_box, text)) = STATE.with(|s| {
        let s = s.try_borrow().ok()?;
        let s = s.as_ref()?;
        (!s.name_box.is_null()).then(|| (s.name_box, s.name_box_text()))
    }) else {
        return;
    };
    if window_text(name_box) != text {
        SetWindowTextW(name_box, wide(&text).as_ptr());
    }
    place_status_chip(hwnd);
}
/// Sizes the status chip to its text at the right end of the sheet-tab bar and gives the tabs the rest of the
/// row. Nothing to report, a hidden status (View > Show Status Bar) or no tab bar hides the chip.
unsafe fn place_status_chip(hwnd: HWND) {
    let Some((status, list, sheet_add, bar, shown, previous)) = STATE.with(|s| {
        let s = s.try_borrow().ok()?;
        let s = s.as_ref()?;
        (!s.name_box.is_null()).then(|| {
            (s.status, s.list, s.sheet_add, s.frame.tab_bar, s.panels.status, s.frame.status_chip)
        })
    }) else {
        return;
    };
    let Some(bar) = bar else {
        ShowWindow(status, SW_HIDE);
        STATE.with(|s| {
            if let Some(s) = s.borrow_mut().as_mut() {
                s.frame.status_chip = None;
            }
        });
        return;
    };
    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
    let px = |v: i32| crate::chrome::scale(dpi, v);
    // The text refresh() and update_caption() just set; recomputing it would repeat the selection sum.
    let text = window_text(status);
    let end = bar.right - px(8);
    let chip = (shown && !text.is_empty()).then(|| {
        let font = crate::chrome::font(px(crate::chrome::SMALL), 400);
        let width = (crate::chrome::measure(status, font, &text).cx + px(24)).clamp(px(48), ((bar.right - bar.left) / 2).max(px(48)));
        RECT { left: end - width, top: bar.top + px(7), right: end, bottom: bar.top + px(31) }
    });
    match chip {
        Some(chip) => {
            MoveWindow(status, chip.left + px(10), chip.top + px(2), chip.right - chip.left - px(20), chip.bottom - chip.top - px(4), 1);
            ShowWindow(status, SW_SHOW);
        }
        None => {
            // Parked with no width at the end of the bar, so the chip never covers the tabs.
            ShowWindow(status, SW_HIDE);
            MoveWindow(status, end, bar.top + px(9), 0, px(20), 0);
        }
    }
    let left = px(8) + if sheet_add.is_null() { 0 } else { px(40) };
    let right = chip.map_or(end, |c| c.left - px(8));
    MoveWindow(list, left, bar.top + 1, (right - left).max(0), bar.bottom - bar.top - 1, 1);
    let key = |r: Option<RECT>| r.map(|r| (r.left, r.top, r.right, r.bottom));
    if key(chip) != key(previous) {
        STATE.with(|s| {
            if let Some(s) = s.borrow_mut().as_mut() {
                s.frame.status_chip = chip;
            }
        });
        InvalidateRect(hwnd, &bar, 0);
    }
}
unsafe fn select_grid_cell(row: usize, col: Option<usize>) {
    let next = STATE.with(|s| {
        crate::grid_selection_event(
            s.borrow().as_ref().unwrap().app.selected_cell(),
            Some(row),
            col,
            REFRESHING.with(|x| x.get()),
        )
    });
    if let Some((row, col)) = next {
        STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.select_cell(row, col));
        let (edit, text) = STATE.with(|s| {
            let s = s.borrow();
            let s = s.as_ref().unwrap();
            (s.edit, s.app.text())
        });
        let previous = REFRESHING.with(|x| x.replace(true));
        SetWindowTextW(edit, wide(&text).as_ptr());
        REFRESHING.with(|x| x.set(previous));
        flush_deferred_commands();
        update_caption();
    }
}
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if let Some(result) = crate::title_bar::handle(h, m, w, l) {
        return result;
    }
    if let Some(result) = crate::chrome::menubar::handle(h, m, w, l) {
        return result;
    }
    match m {
        WM_NCPAINT | WM_NCACTIVATE => {
            let result = DefWindowProcW(h, m, w, l);
            crate::chrome::menubar::bottom_line(h);
            return result;
        }
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            paint_main(h);
            return 0;
        }
        WM_CTLCOLORLISTBOX | WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => {
            if let Some(result) = chrome_ctlcolor(m, w, l) {
                return result;
            }
        }
        WM_MEASUREITEM if l != 0 && (*(l as *const MEASUREITEMSTRUCT)).CtlID as usize == LIST => {
            (*(l as *mut MEASUREITEMSTRUCT)).itemHeight = list_item_height(h).max(1) as u32;
            return 1;
        }
        WM_DRAWITEM if l != 0 && (*(l as *const DRAWITEMSTRUCT)).CtlID as usize == LIST => {
            draw_list_item(&*(l as *const DRAWITEMSTRUCT));
            return 1;
        }
        WM_NOTIFY if l != 0 && (*(l as *const NMHDR)).code == NM_CUSTOMDRAW => {
            if let Some(result) = custom_draw_button(&*(l as *const NMCUSTOMDRAW)) {
                return result;
            }
        }
        WM_MOVE | WM_ENTERSIZEMOVE => crate::chrome::snackbar::hide(),
        WM_LBUTTONDOWN => {
            let x = (l as u32 & 0xffff) as u16 as i16 as i32;
            let y = ((l as u32 >> 16) & 0xffff) as u16 as i16 as i32;
            let fx_table = STATE.with(|s| {
                let s = s.borrow();
                let st = s.as_ref()?;
                let name = st.frame.name_box?;
                let dpi = GetDpiForWindow(h) as i32;
                let fx_rect = RECT {
                    left: name.right,
                    top: name.top,
                    right: crate::chrome::scale(dpi, 128),
                    bottom: name.bottom,
                };
                (st.app.uses_custom_grid() && PtInRect(&fx_rect, POINT { x, y }) != 0)
                    .then_some(st.table)
            });
            if let Some(table) = fx_table.filter(|t| !t.is_null()) {
                crate::grid::activate_fx(table);
                InvalidateRect(h, null(), 0);
                return 0;
            }
        }
        _ => {}
    }
    if let Some(result) = crate::theme::handle(h, m, w, l) {
        return result;
    }
    match m {
        WM_TIMER if w == RICH_SIDEBAR_TIMER => {
            KillTimer(h, RICH_SIDEBAR_TIMER);
            refresh_rich_sidebar();
            0
        }
        WM_TIMER if w == 42 => {
            poll_pending_open(h);
            if STATE.with(|s| s.borrow().as_ref().is_some_and(|s| s.async_open.is_some())) {
                update_caption();
            }
            let changed = STATE.with(|s| {
                s.borrow_mut()
                    .as_mut()
                    .is_some_and(|s| s.app.poll_background())
            });
            poll_recovery();
            if changed {
                refresh();
            }
            presenter::sync();
            let interval = STATE.with(|s| {
                s.borrow()
                    .as_ref()
                    .map_or(100, |s| s.app.background_poll_ms().clamp(16, 1000))
            });
            POLL_MS.with(|previous| {
                if previous.get() != interval {
                    SetTimer(h, 42, interval, None);
                    previous.set(interval);
                }
            });
            if !crate::report::is_open() && IsWindowEnabled(h)!=0{
                let report=STATE.with(|s|s.borrow_mut().as_mut().and_then(|s|s.app.take_pending_report()));
                if let Some((id,report))=report{crate::report::show(h,id,report);}
            }
            if !crate::report::is_open() && IsWindowEnabled(h)!=0{
                let path=STATE.with(|s|s.borrow_mut().as_mut().and_then(|s|s.app.take_pending_new_window()));
                if let Some(path)=path{if let Err(error)=spawn_document_window(Some(&path)){msg(h,&error,MB_OK|MB_ICONERROR);}}
            }
            if !crate::report::is_open() && IsWindowEnabled(h)!=0 {
                let command=STATE.with(|s|s.borrow_mut().as_mut().and_then(|s|s.app.take_pending_command()));
                // OPEN lets a canvas (LBL42's gallery card) ask for the ordinary Open dialog.
                if let Some(id)=command.filter(|id|crate::application_command_id(*id)||*id==OPEN) { PostMessageW(h,WM_COMMAND,id as usize,0); }
            }
            sync_rulers(h);
            if crate::rich_pages::due() {
                let (edit, job) = STATE.with(|s| {
                    let s = s.borrow();
                    let s = s.as_ref().unwrap();
                    let live = s.app.uses_rich_edit() && IsWindowVisible(s.edit) != 0 && s.async_open.is_none();
                    (s.edit, live.then(|| s.app.page_layout()).flatten())
                });
                if crate::rich_pages::measure(edit, job.as_ref()) {
                    update_caption();
                }
            }
            let pending = STATE.with(|s| {
                s.borrow_mut()
                    .as_mut()
                    .and_then(|s| (!crate::report::is_open()&&IsWindowEnabled(h)!=0).then(||s.app.take_pending_print_job()).flatten())
            });
            if let Some(result) = pending {
                match result {
                    Ok(job) => {
                        if let Err(e) = print_job(h, &job) {
                            msg(h, &e, MB_OK | MB_ICONERROR);
                        }
                    }
                    Err(e) => {
                        msg(h, &e, MB_OK | MB_ICONERROR);
                    }
                }
                update_caption();
            }
            0
        }
        WM_COMMAND => {
            let id = (w & 0xffff) as usize;
            if l != 0 && (w >> 16) as u32 == STN_CLICKED && status_badge_click(h, l as HWND) {
                return 0;
            }
            if presenter::command(id as u16, (w >> 16) as u16) {
                return 0;
            }
            let notify_code = ((w >> 16) & 0xffff) as u16;
            let sheet_tab_select = id == LIST && notify_code == LBN_SELCHANGE as u16;
            if id != EDIT && !REFRESHING.with(|r| r.get()) {
                let table = STATE.with(|s| {
                    s.borrow()
                        .as_ref()
                        .and_then(|s| s.app.uses_custom_grid().then_some(s.table))
                });
                if let Some(table) = table.filter(|h| !h.is_null()) {
                    if !(sheet_tab_select && crate::grid::is_pointing(table))
                        && !crate::grid::finish_pending(table)
                    {
                        return 0;
                    }
                }
            }
            // A toolbar button whose command has a menu (LBL42's Shape) opens that menu under the button.
            if l != 0 && toolbar_menu(h, id as u16, l as HWND) {
                flush_deferred_commands();
                return 0;
            }
            command(h, (w & 0xffff) as u16, (w >> 16) as u16);
            flush_deferred_commands();
            0
        }
        WM_DRAWITEM if l != 0 && presenter::draw(&*(l as *const DRAWITEMSTRUCT)) => 1,
        WM_NOTIFY => {
            if !REFRESHING.with(|x| x.get()) && !l.eq(&0) {
                let header = &*(l as *const NMHDR);
                if header.idFrom==EDIT&&header.code==0x702 {
                    let selection=crate::rich_edit::selection(header.hwndFrom);
                    STATE.with(|slot|slot.borrow_mut().as_mut().unwrap().app.set_rich_selection(selection));
                    update_caption();
                    return 0;
                }
                if header.idFrom == TABLE {
                    if header.code == NM_CUSTOMDRAW {
                        let draw = &mut *(l as *mut NMLVCUSTOMDRAW);
                        if draw.nmcd.dwDrawStage == CDDS_PREPAINT {
                            return CDRF_NOTIFYITEMDRAW as isize;
                        }
                        if draw.nmcd.dwDrawStage == CDDS_ITEMPREPAINT {
                            return CDRF_NOTIFYSUBITEMDRAW as isize;
                        }
                        if draw.nmcd.dwDrawStage == (CDDS_ITEMPREPAINT | CDDS_SUBITEM) {
                            let row = draw.nmcd.dwItemSpec;
                            let col = draw.iSubItem.max(0) as usize;
                            let (style, selection) = STATE.with(|s| {
                                let s = s.borrow();
                                let a = &s.as_ref().unwrap().app;
                                (a.grid_cell_style(row, col), a.grid_selection())
                            });
                            let rgb =
                                |c: [u8; 3]| c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16;
                            if let Some(style) = style {
                                if style.bold
                                    || style.italic
                                    || style.merged.is_some()
                                    || style.borders != 0
                                {
                                    if let Some(merged) = style.merged {
                                        if row != merged.top || col != merged.left {
                                            return CDRF_SKIPDEFAULT as isize;
                                        }
                                    }
                                    let mut rect = RECT {
                                        left: LVIR_BOUNDS as i32,
                                        top: col as i32,
                                        right: 0,
                                        bottom: 0,
                                    };
                                    if SendMessageW(
                                        header.hwndFrom,
                                        LVM_GETSUBITEMRECT,
                                        row,
                                        &mut rect as *mut _ as isize,
                                    ) != 0
                                    {
                                        if let Some(merged) = style.merged {
                                            let mut last = RECT {
                                                left: LVIR_BOUNDS as i32,
                                                top: merged.right as i32,
                                                right: 0,
                                                bottom: 0,
                                            };
                                            if SendMessageW(
                                                header.hwndFrom,
                                                LVM_GETSUBITEMRECT,
                                                merged.bottom,
                                                &mut last as *mut _ as isize,
                                            ) != 0
                                            {
                                                rect.right = last.right;
                                                rect.bottom = last.bottom;
                                            }
                                        }
                                        let selected = selection.is_some_and(|r| {
                                            row >= r.top
                                                && row <= r.bottom
                                                && col >= r.left
                                                && col <= r.right
                                        });
                                        let bg = if selected {
                                            [190, 215, 245]
                                        } else {
                                            style.background.unwrap_or([255, 255, 255])
                                        };
                                        let brush = CreateSolidBrush(rgb(bg));
                                        FillRect(draw.nmcd.hdc, &rect, brush);
                                        DeleteObject(brush as _);
                                        if style.borders != 0 {
                                            let pen = CreatePen(PS_SOLID, 1, rgb([0, 0, 0]));
                                            let old = SelectObject(draw.nmcd.hdc, pen as _);
                                            let line = |x1, y1, x2, y2| {
                                                MoveToEx(draw.nmcd.hdc, x1, y1, null_mut());
                                                LineTo(draw.nmcd.hdc, x2, y2);
                                            };
                                            if style.borders & 1 != 0 {
                                                line(rect.left, rect.top, rect.right, rect.top);
                                            }
                                            if style.borders & 2 != 0 {
                                                line(
                                                    rect.right - 1,
                                                    rect.top,
                                                    rect.right - 1,
                                                    rect.bottom,
                                                );
                                            }
                                            if style.borders & 4 != 0 {
                                                line(
                                                    rect.left,
                                                    rect.bottom - 1,
                                                    rect.right,
                                                    rect.bottom - 1,
                                                );
                                            }
                                            if style.borders & 8 != 0 {
                                                line(rect.left, rect.top, rect.left, rect.bottom);
                                            }
                                            SelectObject(draw.nmcd.hdc, old);
                                            DeleteObject(pen as _);
                                        }
                                        let text = STATE.with(|s| {
                                            s.borrow()
                                                .as_ref()
                                                .unwrap()
                                                .grid_cache
                                                .as_ref()
                                                .and_then(|g| g.get(row))
                                                .and_then(|r| r.get(col))
                                                .cloned()
                                                .unwrap_or_default()
                                        });
                                        let mut lf: LOGFONTW = zeroed();
                                        GetObjectW(
                                            GetStockObject(DEFAULT_GUI_FONT),
                                            size_of::<LOGFONTW>() as i32,
                                            &mut lf as *mut _ as _,
                                        );
                                        if style.bold {
                                            lf.lfWeight = 700;
                                        }
                                        if style.italic {
                                            lf.lfItalic = 1;
                                        }
                                        let font = CreateFontIndirectW(&lf);
                                        let old = SelectObject(draw.nmcd.hdc, font as _);
                                        SetBkMode(draw.nmcd.hdc, TRANSPARENT as i32);
                                        SetTextColor(
                                            draw.nmcd.hdc,
                                            rgb(style.foreground.unwrap_or([0, 0, 0])),
                                        );
                                        let text: Vec<u16> = text.encode_utf16().collect();
                                        if !text.is_empty() {
                                            ExtTextOutW(
                                                draw.nmcd.hdc,
                                                rect.left + 3,
                                                rect.top + 2,
                                                ETO_CLIPPED,
                                                &rect,
                                                text.as_ptr(),
                                                text.len() as u32,
                                                null(),
                                            );
                                        }
                                        SelectObject(draw.nmcd.hdc, old);
                                        DeleteObject(font as _);
                                        return CDRF_SKIPDEFAULT as isize;
                                    }
                                }
                                if let Some(c) = style.foreground {
                                    draw.clrText = rgb(c);
                                }
                                if let Some(c) = style.background {
                                    draw.clrTextBk = rgb(c);
                                }
                            }
                            if selection.is_some_and(|r| {
                                row >= r.top && row <= r.bottom && col >= r.left && col <= r.right
                            }) {
                                draw.clrTextBk = rgb([190, 215, 245]);
                            }
                            return CDRF_DODEFAULT as isize;
                        }
                    }
                    if header.code == NM_CLICK {
                        let n = &*(l as *const NMITEMACTIVATE);
                        if n.iItem >= 0 && n.iSubItem >= 0 {
                            let row = n.iItem as usize;
                            let col = n.iSubItem as usize;
                            let anchor =
                                STATE.with(|s| s.borrow().as_ref().unwrap().app.selected_cell());
                            if GetKeyState(VK_SHIFT as i32) < 0 {
                                if let Some((ar, ac)) = anchor {
                                    STATE.with(|s| {
                                        s.borrow_mut().as_mut().unwrap().app.select_grid_range(
                                            crate::GridRange {
                                                top: ar.min(row),
                                                left: ac.min(col),
                                                bottom: ar.max(row),
                                                right: ac.max(col),
                                            },
                                        )
                                    });
                                }
                            } else {
                                select_grid_cell(row, Some(col));
                                STATE.with(|s| {
                                    s.borrow_mut().as_mut().unwrap().app.select_grid_range(
                                        crate::GridRange {
                                            top: row,
                                            left: col,
                                            bottom: row,
                                            right: col,
                                        },
                                    )
                                });
                            }
                            InvalidateRect(header.hwndFrom, null(), 0);
                        }
                    } else if header.code == LVN_ITEMCHANGED {
                        if GetKeyState(VK_SHIFT as i32) < 0 {
                            return 0;
                        }
                        let n = &*(l as *const NMLISTVIEW);
                        if n.iItem >= 0
                            && n.uChanged & LVIF_STATE != 0
                            && n.uNewState & LVIS_SELECTED != 0
                            && n.uOldState & LVIS_SELECTED == 0
                        {
                            select_grid_cell(n.iItem as usize, None);
                        }
                    }
                }
            }
            0
        }
        crate::rich_ruler::BEGIN => {
            let edit = STATE.with(|s| s.borrow().as_ref().unwrap().edit);
            let selection = crate::rich_edit::selection(edit);
            STATE.with(|s| {
                s.borrow_mut()
                    .as_mut()
                    .unwrap()
                    .app
                    .set_rich_selection(selection)
            });
            0
        }
        crate::rich_ruler::APPLY => {
            if l == 0 {
                return 0;
            }
            let command = &*(l as *const crate::rich_ruler::Command);
            let action = STATE.with(|s| {
                let s = s.borrow();
                let ruler = s.as_ref().unwrap().app.rich_ruler()?;
                let page = ruler.page;
                let paragraph = ruler.paragraph;
                let value = command.position;
                Some(match command.kind {
                    0 => crate::RichRulerAction::LeftMargin(value),
                    1 => crate::RichRulerAction::RightMargin(page.width_twips - value),
                    2 => crate::RichRulerAction::TopMargin(value),
                    3 => crate::RichRulerAction::BottomMargin(page.height_twips - value),
                    4 => crate::RichRulerAction::LeftIndent(value - page.margin_left_twips),
                    5 => crate::RichRulerAction::RightIndent(
                        page.width_twips - page.margin_right_twips - value,
                    ),
                    6 => crate::RichRulerAction::FirstIndent(
                        value - page.margin_left_twips - paragraph?.left_twips,
                    ),
                    7 => crate::RichRulerAction::AddTab(value - page.margin_left_twips),
                    8 => crate::RichRulerAction::MoveTab {
                        from: command.from,
                        to: value - page.margin_left_twips,
                    },
                    9 => crate::RichRulerAction::RemoveTab(command.from),
                    _ => return None,
                })
            });
            if let Some(action) = action {
                cancel_pending_open();
                let result = STATE.with(|s| {
                    s.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .app
                        .rich_ruler_action(action)
                });
                if let Err(e) = result {
                    msg(h, &e, MB_OK | MB_ICONERROR);
                }
                refresh();
            }
            0
        }
        WM_SIZE => {
            crate::chrome::snackbar::hide();
            if STATE.with(|s| s.borrow().as_ref().is_some_and(|s| !s.edit.is_null())) {
                layout(h)
            }
            0
        }
        WM_DROPFILES => {
            let drop = w as windows_sys::Win32::UI::Shell::HDROP;
            let count = DragQueryFileW(drop, u32::MAX, null_mut(), 0);
            let mut paths = Vec::new();
            for index in 0..count {
                let length = DragQueryFileW(drop, index, null_mut(), 0);
                let mut buffer = vec![0; length as usize + 1];
                let copied = DragQueryFileW(drop, index, buffer.as_mut_ptr(), buffer.len() as u32);
                if copied == length && copied != 0 {
                    paths.push(PathBuf::from(OsString::from_wide(
                        &buffer[..copied as usize],
                    )));
                }
            }
            DragFinish(drop);
            if !paths.is_empty() {
                open_paths(h, paths);
            }
            0
        }
        WM_DPICHANGED => {
            let r = &*(l as *const RECT);
            apply_fonts(h);
            SetWindowPos(
                h,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            0
        }
        WM_CLOSE => {
            let showing = STATE.with(|slot| {
                let mut slot = slot.borrow_mut();
                let Some(state) = slot.as_mut() else { return false };
                if state.app.presentation_size().is_none() {
                    return false;
                }
                state.app.end_presentation();
                true
            });
            if showing {
                refresh();
                return 0;
            }
            let table = STATE.with(|s| {
                s.borrow()
                    .as_ref()
                    .and_then(|s| s.app.uses_custom_grid().then_some(s.table))
            });
            if let Some(table) = table.filter(|h| !h.is_null()) {
                if !crate::grid::finish_pending(table) {
                    return 0;
                }
            }
            let confirmed = STATE.with(|state| {
                state
                    .borrow()
                    .as_ref()
                    .is_some_and(|state| state.close_confirmed)
            });
            if confirmed || confirm(h) {
                cancel_pending_open();
                remember_window_layout(h);
                STATE.with(|slot|{if let Some(state)=slot.borrow_mut().as_mut(){state.clear_recovery();}});
                DestroyWindow(h);
            }
            0
        }
        WM_DESTROY => {
            KillTimer(h, 42);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}
thread_local! {
    /// The window style and placement before F11 full screen, restored on the next F11.
    static FULL_SCREEN_RESTORE: Cell<Option<(isize, WINDOWPLACEMENT)>> = const { Cell::new(None) };
}

/// F11: a borderless window over the whole monitor, and back.
unsafe fn toggle_full_screen(hwnd: HWND) {
    if let Some((style, placement)) = FULL_SCREEN_RESTORE.with(|c| c.take()) {
        SetWindowLongPtrW(hwnd, GWL_STYLE, style);
        SetWindowPlacement(hwnd, &placement);
        SetWindowPos(hwnd, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED);
        return;
    }
    let mut placement: WINDOWPLACEMENT = zeroed();
    placement.length = size_of::<WINDOWPLACEMENT>() as u32;
    let mut monitor: MONITORINFO = zeroed();
    monitor.cbSize = size_of::<MONITORINFO>() as u32;
    if GetWindowPlacement(hwnd, &mut placement) == 0
        || GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY), &mut monitor) == 0
    {
        return;
    }
    let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
    FULL_SCREEN_RESTORE.with(|c| c.set(Some((style, placement))));
    SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW as isize));
    let r = monitor.rcMonitor;
    SetWindowPos(hwnd, HWND_TOP, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOOWNERZORDER | SWP_FRAMECHANGED);
}

/// Run a file action: its settings first (if it has any), then the file chooser unless Save As already chose the
/// file (`preset`), then the action itself.
unsafe fn run_file_action_flow(hwnd: HWND, id: u16, a: crate::FileAction, preset: Option<PathBuf>) {
    let settings =
        STATE.with(|s| s.borrow().as_ref().unwrap().app.file_input_request(id));
    let settings = if let Some(request) = settings {
        let choices = STATE.with(|s| s.borrow().as_ref().unwrap().app.input_choices(id));
        match crate::prompt::show_choices(hwnd, &request, false, false, &choices) {
            Some(values) => Some(values),
            None => return,
        }
    } else {
        None
    };
    let a = if let Some(values) = &settings {
        match STATE.with(|s| {
            s.borrow().as_ref().unwrap().app.configured_file_action(id, values)
        }) {
            Ok(action) => action,
            Err(error) => {
                msg(hwnd, &error, MB_OK | MB_ICONWARNING);
                return;
            }
        }
    } else {
        a
    };
    let suggestion = STATE.with(|s| {
        s.borrow().as_ref().unwrap().app.suggested_export_name(id)
    });
    let chosen = match preset {
        Some(path) => Some(path),
        None => file_dialog(hwnd, a.save, a.extension, a.format, a.pattern, None, suggestion.as_deref()),
    };
    if let Some(p) = chosen {
        let problem = if !a.save {
            None
        } else if p
            .extension()
            .and_then(|x| x.to_str())
            .is_none_or(|x| !x.eq_ignore_ascii_case(a.extension))
        {
            Some(format!("Choose a file name ending in .{}.", a.extension))
        } else if p.exists() {
            Some("A file with this name already exists. Exports never replace files; choose a new name.".into())
        } else {
            None
        };
        if let Some(problem) = problem {
            msg(hwnd, &problem, MB_OK | MB_ICONWARNING);
            return;
        }
        let r = STATE.with(|s| {
            let mut state = s.borrow_mut();
            let app = &mut state.as_mut().unwrap().app;
            if let Some(values) = &settings {
                app.file_action_with_input(id, &p, values)
            } else {
                app.file_action(id, &p)
            }
        });
        if let Err(e) = r {
            msg(hwnd, &e, MB_OK | MB_ICONERROR);
        }
    }
    refresh();
}

thread_local! {
    /// Save As titles made from file-action titles, kept for the process (the dialog's file types need `'static`).
    static ACTION_TITLES: RefCell<Vec<(&'static str, &'static str)>> = const { RefCell::new(Vec::new()) };
}

/// The Save As file-type title of a file action ("Export PDF..." becomes "PDF").
fn action_format_title(title: &'static str) -> &'static str {
    ACTION_TITLES.with(|cache| {
        if let Some((_, made)) = cache.borrow().iter().find(|(source, _)| *source == title) {
            return *made;
        }
        let made: &'static str = Box::leak(suite42_app::menus::save_as_title(title).into_boxed_str());
        cache.borrow_mut().push((title, made));
        made
    })
}

thread_local! {
    /// A live property change of the inspector form is on the Undo stack (the next change replaces it).
    static LIVE_APPLIED: Cell<bool> = const { Cell::new(false) };
}

/// Run a command with its form's values. `report` shows a failure in a message box; the inspector shows it inline.
unsafe fn apply_input(hwnd: HWND, id: u16, values: &mut Vec<String>, password: bool, report: bool) -> Result<(), String> {
    let r = STATE.with(|s| {
        s.borrow_mut()
            .as_mut()
            .unwrap()
            .app
            .input_action(id, &values)
    });
    if password {
        for value in values.iter_mut() {
            value.as_bytes_mut().fill(0);
        }
    }
    if let Err(e) = &r {
        if report {
            msg(hwnd, e, MB_OK | MB_ICONERROR);
        }
    } else if let Some(path) =
        STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.take_pending_open())
    {
        if confirm(hwnd) {
            if let Err(e) = open_document_path(path) {
                msg(hwnd, &e, MB_OK | MB_ICONERROR);
            }
        } else {
            STATE
                .with(|s| s.borrow_mut().as_mut().unwrap().app.cancel_async_open());
        }
    }
    refresh();
    apply_requested_rich_selection();
    r
}

/// Zoom steps of View › Zoom In/Out, as on Linux.
const ZOOM_STEPS: [f64; 9] = [0.5, 0.67, 0.75, 0.9, 1.0, 1.25, 1.5, 2.0, 3.0];

/// The app's own command with this title (PDF42/PPT42/IMG42 zoom their pages themselves).
fn app_command_titled(titles: &[&str]) -> Option<u16> {
    STATE.with(|s| {
        let s = s.borrow();
        let app = &s.as_ref()?.app;
        let clean = |t: &str| t.replace('&', "").trim_end_matches(['…', '.']).trim().to_lowercase();
        let wanted = |t: &str| titles.iter().any(|w| w.to_lowercase() == clean(t));
        app.actions()
            .iter()
            .chain(app.view_actions())
            .find(|(_, t)| wanted(t))
            .map(|(id, _)| *id)
            .or_else(|| app.command_specs().iter().find(|c| wanted(c.title)).map(|c| c.id))
    })
}

/// The zoom percentage the status bar shows: the app's own zoom, or the host's.
fn zoom_label() -> String {
    let zoom = STATE.with(|s| s.borrow().as_ref().and_then(|s| s.app.zoom_level().or(s.app.image_zoom()).or(s.zoom)));
    format!("{} %", (zoom.unwrap_or(1.0) * 100.0).round() as i32)
}

unsafe fn zoom_command(hwnd: HWND, id: u16) {
    // An app with its own zoom keeps it (its pages, slides or picture).
    let own = match id {
        crate::menu_table::ZOOM_IN => app_command_titled(&["Zoom In"]),
        crate::menu_table::ZOOM_OUT => app_command_titled(&["Zoom Out"]),
        _ => app_command_titled(&["Actual Size", "Zoom to 100%", "100%"]),
    };
    if id == crate::menu_table::ACTUAL_SIZE && STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.set_zoom_level(1.0)) {
        refresh();
        return;
    }
    if let Some(own) = own {
        command(hwnd, own, 0);
        sync_zoom_controls(hwnd);
        return;
    }
    let (edit, rich, current) = STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref().unwrap();
        (s.edit, s.app.uses_rich_edit() && s.app.zoom_level().is_none(), s.zoom)
    });
    let next = match id {
        crate::menu_table::ACTUAL_SIZE => None,
        _ => {
            let now = current.unwrap_or(1.0);
            let index = ZOOM_STEPS.iter().position(|z| *z >= now - 0.001).unwrap_or(4) as i32;
            let step = if id == crate::menu_table::ZOOM_IN { 1 } else { -1 };
            let next = ZOOM_STEPS[(index + step).clamp(0, ZOOM_STEPS.len() as i32 - 1) as usize];
            (next != 1.0).then_some(next)
        }
    };
    STATE.with(|s| s.borrow_mut().as_mut().unwrap().zoom = next);
    if rich && !edit.is_null() {
        // RichEdit scales its text by numerator/denominator; 0/0 turns the zoom off.
        let (n, d) = next.map_or((0, 0), |z| ((z * 100.0).round() as usize, 100isize));
        const EM_SETZOOM: u32 = WM_USER + 225;
        SendMessageW(edit, EM_SETZOOM, n, d);
    }
    sync_zoom_controls(hwnd);
    let (canvas, table) = STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref().unwrap();
        (s.canvas, s.table)
    });
    InvalidateRect(canvas, null(), 0);
    if STATE.with(|s| s.borrow().as_ref().unwrap().app.uses_custom_grid()) {
        crate::grid::refresh(table);
    }
    layout(hwnd);
}

/// Place the status bar's zoom controls (−, percentage, +) ending at `right`; returns the width they take.
/// They show where the zoom is known: text and pictures the host zooms, and apps that report their zoom.
unsafe fn place_zoom(hwnd: HWND, right: i32, top: i32, height: i32) -> i32 {
    // Every document view zooms: the app's own zoom where it has one, the host's for what it draws.
    let buttons = STATE.with(|s| s.borrow().as_ref().unwrap().zoom_buttons);
    let shown = height > 0;
    if buttons[1].is_null() {
        return 0;
    }
    if !shown {
        for button in buttons {
            ShowWindow(button, SW_HIDE);
        }
        return 0;
    }
    sync_zoom_controls(hwnd);
    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
    let px = |v: i32| crate::chrome::scale(dpi, v);
    let side = (height - px(4)).clamp(px(16), px(24));
    let label = px(52);
    let total = side * 2 + label + px(4);
    let mut x = right - total - px(8);
    for (i, button) in buttons.iter().enumerate() {
        let w = if i == 1 { label } else { side };
        MoveWindow(*button, x, top + (height - side) / 2, w, side, 1);
        ShowWindow(*button, SW_SHOW);
        x += w + px(2);
    }
    total + px(16)
}

/// Show the status bar's zoom controls where zoom applies, with the current percentage.
unsafe fn sync_zoom_controls(hwnd: HWND) {
    let buttons = STATE.with(|s| s.borrow().as_ref().map(|s| s.zoom_buttons));
    let Some(buttons) = buttons else { return };
    if buttons[1].is_null() {
        return;
    }
    let label = zoom_label();
    if window_text(buttons[1]) != label {
        SetWindowTextW(buttons[1], wide(&label).as_ptr());
        InvalidateRect(buttons[1], null(), 0);
    }
    let _ = hwnd;
}

/// The Document tab of the inspector: name, format, folder, size and state, then the app's status fields.
unsafe fn sync_inspector() {
    let rows = STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref()?;
        let t = crate::localization::text;
        let name = s.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| t("Untitled"));
        let ext = s.path.as_ref().and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_else(|| s.app.extension().to_ascii_lowercase());
        let mut rows = vec![(t("Name"), name), (t("Format"), format!(".{ext}"))];
        if let Some(path) = &s.path {
            if let Some(folder) = path.parent() {
                rows.push((t("Folder"), folder.display().to_string()));
            }
            if let Ok(meta) = std::fs::metadata(path) {
                let bytes = meta.len();
                let size = match bytes {
                    b if b < 1024 => format!("{b} B"),
                    b if b < 1024 * 1024 => format!("{:.0} KB", b as f64 / 1024.0),
                    b => format!("{:.1} MB", b as f64 / (1024.0 * 1024.0)),
                };
                rows.push((t("Size"), size));
            }
        }
        let state = if s.dirty() { t("Modified") } else if s.path.is_some() { t("Saved") } else { t("Not saved yet") };
        rows.push((t("State"), state));
        for field in s.app.status().split('|').map(str::trim).filter(|f| !f.is_empty() && !f.contains(['[', ']', '{', '}'])) {
            rows.push((String::new(), field.to_string()));
        }
        // The app's own sections (`App::info_sections`), flattened: the title, its rows, each group's title and rows
        // (copyable text is listed in full) and the footnote.
        for section in s.app.info_sections() {
            rows.push((String::new(), String::new()));
            rows.push((section.title.clone(), String::new()));
            rows.extend(section.rows.iter().cloned());
            for group in &section.groups {
                rows.push((group.title.clone(), String::new()));
                rows.extend(group.rows.iter().cloned());
            }
            if let Some(note) = &section.footnote {
                rows.push((String::new(), note.clone()));
            }
        }
        Some((rows, s.app.supports_find_replace()))
    });
    if let Some((rows, find)) = rows {
        crate::inspector::set_document(rows);
        crate::inspector::set_find_supported(find);
    }
    sync_inspector_button();
}

/// The strip's Inspector button shows whether the pane is open.
unsafe fn sync_inspector_button() {
    let button = STATE.with(|s| {
        s.borrow().as_ref().and_then(|s| s.toolbar.iter().find(|(id, _)| *id == crate::menu_table::TOGGLE_INSPECTOR).map(|(_, b)| *b))
    });
    if let Some(button) = button {
        let checked = if crate::inspector::visible() { BST_CHECKED } else { BST_UNCHECKED };
        if SendMessageW(button, BM_GETCHECK, 0, 0) as u32 != checked {
            SendMessageW(button, BM_SETCHECK, checked as usize, 0);
            InvalidateRect(button, null(), 0);
        }
    }
}

/// File › Revert to Saved: discard the changes and open the saved file again.
unsafe fn revert(hwnd: HWND) {
    let (path, dirty) = STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref().unwrap();
        (s.session.location().map(|l| l.path.clone()).or_else(|| s.path.clone()), s.dirty())
    });
    let Some(path) = path else { return };
    if !dirty {
        return;
    }
    let question = crate::localization::text("Discard your changes and reopen the saved file?");
    if msg(hwnd, &question, MB_OKCANCEL | MB_ICONWARNING) != IDOK {
        return;
    }
    if let Err(error) = open_document_path(path) {
        msg(hwnd, &crate::localization::text(&error), MB_OK | MB_ICONERROR);
    }
    let edit = STATE.with(|s| s.borrow().as_ref().unwrap().edit);
    if STATE.with(|s| s.borrow().as_ref().unwrap().app.uses_rich_edit()) {
        reload_text_editor(edit);
    }
    refresh();
}

/// Settings…: the interface language (the one setting the Windows app has), asked in the inspector.
unsafe fn settings(hwnd: HWND) {
    let languages = crate::localization::LANGUAGES;
    let names: Vec<String> = languages.iter().map(|l| l.name.to_string()).collect();
    let current = crate::localization::current().name.to_string();
    let form = crate::inspector::Form {
        command: None,
        title: crate::localization::text("Settings"),
        fields: vec![(crate::localization::text("Language"), current)],
        choices: vec![(0, names)],
        ..Default::default()
    };
    let Some(values) = crate::inspector::ask(form) else { return };
    let Some(index) = languages.iter().position(|l| Some(l.name) == values.first().map(String::as_str)) else { return };
    if let Err(error) = language_command(hwnd, index) {
        msg(hwnd, &error, MB_OK | MB_ICONERROR);
    }
}

/// File › New from Template…: the templates window; the choice opens in a new window, as File › New does.
unsafe fn new_from_template(hwnd: HWND) {
    if !start_window::has_templates() {
        return;
    }
    let choice = match start_window::templates(hwnd) {
        start_window::Outcome::Template(id) => Some(id),
        start_window::Outcome::Blank => None,
        _ => return,
    };
    let result = match choice {
        Some(id) => spawn_template_window(&id),
        None => spawn_window(None, true),
    };
    if let Err(error) = result {
        msg(hwnd, &error, MB_OK | MB_ICONERROR);
    }
}

/// Keep the inspector's open state for the next window (a failed write only loses the preference).
unsafe fn remember_inspector() {
    let app = STATE.with(|s| s.borrow().as_ref().unwrap().app.name());
    let _ = crate::window_layout::save_inspector(app, crate::inspector::visible());
}

/// A click on the status text: when the app shows a badge that names an inspector section, tell the app and open the
/// inspector's Document tab, where the app's sections follow the document rows. False for other controls.
unsafe fn status_badge_click(hwnd: HWND, control: HWND) -> bool {
    let reveals = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut()?;
        if s.status != control {
            return None;
        }
        let reveals = s.app.status_badge().and_then(|b| b.reveals);
        if reveals.is_some() {
            s.app.status_badge_clicked();
        }
        Some(reveals.is_some())
    });
    match reveals {
        Some(true) => {
            host_command(hwnd, crate::menu_table::PROPERTIES);
            true
        }
        Some(false) => true,
        None => false,
    }
}

/// The commands the host adds to the shared table: true when `id` was one of them.
unsafe fn host_command(hwnd: HWND, id: u16) -> bool {
    use crate::menu_table as t;
    match id {
        t::TOGGLE_INSPECTOR => {
            crate::inspector::set_visible(!crate::inspector::visible());
            remember_inspector();
            sync_inspector();
            layout(hwnd);
        }
        t::PROPERTIES => {
            crate::inspector::set_visible(true);
            remember_inspector();
            crate::inspector::select(crate::inspector::Tab::Document);
            sync_inspector();
            layout(hwnd);
        }
        t::REVERT => revert(hwnd),
        t::ZOOM_IN | t::ZOOM_OUT | t::ACTUAL_SIZE => zoom_command(hwnd, id),
        t::SETTINGS => settings(hwnd),
        t::NEW_FROM_TEMPLATE => new_from_template(hwnd),
        _ => return false,
    }
    true
}

/// The ids the inspector posts to the window.
fn is_inspector_command(id: u16) -> bool {
    use crate::inspector as i;
    matches!(id, i::APPLY | i::LIVE | i::REPLACE_ALL | i::CLOSED | i::FIND_NEXT | i::FIND_PREVIOUS | i::REPLACE_ONE)
}

/// The inspector's buttons and live changes.
unsafe fn inspector_command(hwnd: HWND, id: u16) {
    match id {
        crate::inspector::APPLY => {
            let Some(command) = crate::inspector::form_command() else { return };
            let mut values = crate::inspector::values();
            match apply_input(hwnd, command, &mut values, false, false) {
                Ok(()) => crate::inspector::close_form(),
                Err(error) => crate::inspector::set_error(Some(error)),
            }
        }
        crate::inspector::LIVE => {
            let Some(command) = crate::inspector::form_command() else { return };
            let mut values = crate::inspector::values();
            // The previous live change is undone first, so the whole edit stays one Undo step.
            if LIVE_APPLIED.with(|c| c.get()) {
                let _ = STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.action(UNDO));
            }
            match apply_input(hwnd, command, &mut values, false, false) {
                Ok(()) => {
                    LIVE_APPLIED.with(|c| c.set(true));
                    crate::inspector::set_error(None);
                }
                Err(error) => {
                    LIVE_APPLIED.with(|c| c.set(false));
                    crate::inspector::set_error(Some(error));
                }
            }
        }
        crate::inspector::REPLACE_ALL | crate::inspector::FIND_NEXT | crate::inspector::FIND_PREVIOUS | crate::inspector::REPLACE_ONE => {
            let action = match id {
                crate::inspector::FIND_NEXT => FindAction::Next,
                crate::inspector::FIND_PREVIOUS => FindAction::Previous,
                crate::inspector::REPLACE_ONE => FindAction::Replace,
                _ => FindAction::ReplaceAll,
            };
            if let Err(error) = run_find(hwnd, action) {
                msg(hwnd, &error, MB_OK | MB_ICONERROR);
            }
        }
        crate::inspector::CLOSED => {
            LIVE_APPLIED.with(|c| c.set(false));
            layout(hwnd);
            // Back to the document (Esc on the Find tab, a closed form).
            let (edit, canvas, table) = STATE.with(|s| {
                let s = s.borrow();
                let s = s.as_ref().unwrap();
                (s.edit, s.canvas, s.table)
            });
            if let Some(target) = [table, edit, canvas].into_iter().find(|h| !h.is_null() && IsWindowVisible(*h) != 0) {
                SetFocus(target);
            }
        }
        _ => {}
    }
}

/// The host ids of the shared table's standard commands.
fn host_ids() -> crate::menu_table::HostIds {
    crate::menu_table::HostIds {
        new: NEW,
        new_window: NEW_WINDOW,
        open: OPEN,
        save: SAVE,
        save_as: SAVE_AS,
        exit: EXIT,
        undo: UNDO,
        redo: REDO,
        find: FIND,
        replace: REPLACE,
        about: ABOUT,
        toggle_sidebar: TOGGLE_SIDEBAR,
        toggle_toolbar: TOGGLE_TOOLBAR,
        toggle_status: TOGGLE_STATUS,
    }
}

/// The Windows menu bar from the shared table, the Open Recent popup and the accelerators (flags, key, command).
/// Win32-only commands (printer calibration, proofing, rulers, language, production, signatures) join the table as
/// host extras so they keep their groups and separators.
unsafe fn build_menu_bar(app: &dyn App, print_command: Option<u16>) -> (HMENU, HMENU, Vec<(u8, u16, u16)>) {
    use suite42_app::menus::{Entry, HostCommands, Key, Os, Shortcut, Target};
    let entry = |id: u16, title: &str| Entry::Item { target: Target::App(id), title: title.into(), shortcut: None };
    let find = |titles: &[&str]| {
        app.command_specs().iter().find(|c| titles.contains(&c.title)).map(|c| c.id).or_else(|| {
            app.actions().iter().chain(app.view_actions()).find(|(_, t)| titles.contains(t)).map(|(id, _)| *id)
        })
    };
    let mut file = vec![Entry::Item {
        target: Target::App(CANCEL_OPEN),
        title: "Cancel opening".into(),
        shortcut: Some(Shortcut { command: false, shift: false, alt: false, control: false, key: Key::Escape }),
    }];
    if app.supports_recovery() {
        file.push(entry(RECOVER_DOCUMENT, "Recover Unsaved Document…"));
    }
    file.push(Entry::Submenu {
        title: "Printer Calibration".into(),
        entries: vec![
            entry(TOGGLE_CALIBRATION, "Use Saved Printer Calibration"),
            entry(CONFIGURE_CALIBRATION, "Configure Printer Calibration…"),
            entry(CALIBRATION_SHEET, "Export 100 mm Calibration Sheet…"),
        ],
    });
    let mut extras: Vec<(&'static str, Vec<Entry>)> = vec![("File", file)];
    if app.uses_rich_edit() {
        extras.push(("Edit", vec![entry(TOGGLE_PROOFING, "Check Spelling as You Type"), entry(CHECK_SPELLING, "Check Spelling…")]));
    }
    let mut view = vec![entry(TOGGLE_RULERS, "Show Rulers")];
    if app.uses_rich_edit() && app.rich_ruler().is_some() {
        view.push(entry(TOGGLE_PRINT_LAYOUT, "Print Layout"));
    }
    view.push(Entry::Submenu {
        title: "Language".into(),
        entries: crate::localization::LANGUAGES
            .iter()
            .enumerate()
            .map(|(index, language)| entry(LANGUAGE_FIRST + index as u16, language.name))
            .collect(),
    });
    extras.push(("View", view));
    if app.supports_production() || app.supports_technical_elements() {
        let mut production = Vec::new();
        if app.supports_production() {
            production.push(entry(CREATE_BARCODE, "Create Barcode…"));
        }
        production.push(entry(EXPORT_TECHNICAL, "Create Symbol or Code…"));
        if app.supports_technical_elements() {
            production.push(entry(INSERT_TECHNICAL, "Insert Symbol or Code…"));
            production.push(entry(EDIT_TECHNICAL, "Edit Symbol or Code…"));
        }
        extras.push(("Production", production));
    }
    if app.supports_marks() {
        extras.push((
            "Signatures && Stamps",
            vec![
                entry(CREATE_SIGNATURE, "Create Signature…"),
                entry(LEARN_SIGNATURE, "Learn Signature from Samples…"),
                entry(CREATE_STAMP, "Create Stamp…"),
                Entry::Separator,
                entry(IMPORT_MARK, "Import to Library…"),
                entry(INSERT_MARK, "Insert from Library…"),
            ],
        ));
    }
    let host = HostCommands {
        templates: app.supports_new() && (app.templates_pending() || !app.templates().is_empty()),
        revert: true,
        properties: true,
        print: print_command,
        slide_show: find(&["Start Slide Show"]),
        scan: find(&["From &Scanner...", "From Scanner..."]),
        extras,
        ..Default::default()
    };
    let menus = suite42_app::menus::menu_bar(app, &host, Os::Windows);
    let ids = host_ids();
    let bar = CreateMenu();
    let mut recent = null_mut();
    for menu in &menus {
        let popup = CreatePopupMenu();
        append_entries(popup, &menu.entries, &ids, app, &mut recent);
        AppendMenuW(bar, MF_POPUP, popup as usize, wide(&crate::localization::menu(&crate::menu_table::top_title(&menu.title))).as_ptr());
    }
    let current = crate::localization::LANGUAGES.iter().position(|l| *l == crate::localization::current());
    if let Some(index) = current {
        CheckMenuItem(bar, u32::from(LANGUAGE_FIRST) + index as u32, MF_BYCOMMAND | MF_CHECKED);
    }
    if recent.is_null() {
        recent = CreatePopupMenu();
    }
    let all: Vec<Entry> = menus.into_iter().flat_map(|m| m.entries).collect();
    (bar, recent, crate::menu_table::accelerators(&all, &ids))
}

/// Append table entries to a Win32 menu. Separators only fall between shown items, so an entry the host leaves
/// out never leaves a doubled or trailing line. Save As is one item: its dialog lists every format, the former
/// exports included (Save As converts; there is no Export).
unsafe fn append_entries(menu: HMENU, entries: &[suite42_app::menus::Entry], ids: &crate::menu_table::HostIds, app: &dyn App, recent: &mut HMENU) {
    use suite42_app::menus::Entry;
    let mut shown = false;
    let mut separator = false;
    let gap = |shown: &mut bool, separator: &mut bool| {
        if *shown && *separator {
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
        }
        *separator = false;
        *shown = true;
    };
    for e in entries {
        match e {
            Entry::Separator => separator = true,
            Entry::Recent => {
                gap(&mut shown, &mut separator);
                let popup = CreatePopupMenu();
                *recent = popup;
                AppendMenuW(menu, MF_POPUP, popup as usize, wide(&crate::localization::menu("Open Recent")).as_ptr());
            }
            Entry::Submenu { title, entries } => {
                gap(&mut shown, &mut separator);
                let popup = CreatePopupMenu();
                append_entries(popup, entries, ids, app, recent);
                AppendMenuW(menu, MF_POPUP, popup as usize, wide(&crate::localization::menu(title)).as_ptr());
            }
            Entry::Item { target, title, shortcut } => {
                let Some(id) = crate::menu_table::command_id(target, ids) else { continue };
                let (title, keys) = crate::menu_table::item_text(title, *shortcut);
                let text = match &keys {
                    Some(keys) => format!("{title}\t{keys}"),
                    None => title.clone(),
                };
                gap(&mut shown, &mut separator);
                {
                    item(menu, id, &text);
                }
            }
        }
    }
}

unsafe fn item(m: HMENU, id: u16, t: &str) {
    AppendMenuW(
        m,
        MF_STRING,
        id as usize,
        wide(&crate::localization::menu(t)).as_ptr(),
    );
}
struct ComApartment;
impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

pub fn run(app: Box<dyn App>) {
    unsafe {
        let invalid=app.actions().iter().map(|a|a.0).chain(app.file_actions().iter().map(|a|a.id)).chain(app.view_actions().iter().map(|a|a.0)).find(|id|!crate::application_command_id(*id));
        if let Some(id)=invalid{msg(null_mut(),&format!("Application command {id} conflicts with a native host identifier"),MB_OK|MB_ICONERROR);return;}
        if CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) < 0 {
            msg(
                null_mut(),
                "Could not initialize Windows text and document services.",
                MB_OK | MB_ICONERROR,
            );
            return;
        }
        let _apartment = ComApartment;
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        crate::theme::init();
        crate::font_pack::register();
        let instance = GetModuleHandleW(null());
        let class = wide("Suite42Native");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        if RegisterClassW(&wc) == 0 {
            return;
        }
        let canvas_class = wide("Suite42Canvas");
        let cc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(canvas_proc),
            hInstance: instance,
            hbrBackground: (COLOR_WINDOW + 1) as HBRUSH,
            lpszClassName: canvas_class.as_ptr(),
            ..zeroed()
        };
        RegisterClassW(&cc);
        // One shared menu/shortcut table for the seven editors (`suite42_app::menus`), presented by Windows rules.
        let print_command = app.default_print_command();
        let specs = app.command_specs();
        let (bar, recent_menu, table_accelerators) = build_menu_bar(app.as_ref(), print_command);
        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                panels:crate::window_layout::load(app.name()).map(|layout|layout.panels).unwrap_or_default(),
                app,
                calibrate_print: false,
                deferred_commands: Vec::new(),
                close_confirmed: false,
                recovery:None,
                recovery_last:std::time::Instant::now(),
                recovery_unsaved:false,
                recovered_copy:None,
                recovery_error:None,
                path: None,
                session: Default::default(),
                async_open: None,
                hwnd: null_mut(),
                list: null_mut(),
                table: null_mut(),
                edit: null_mut(),
                canvas: null_mut(),
                status: null_mut(),
                name_box: null_mut(),
                menu: bar,
                recent_menu,
                recent_paths: Vec::new(),
                grid_cache: None,
                sparse_grid:None,
                toolbar: Vec::new(),
                toolbar_more: null_mut(),
                toolbar_primary: null_mut(),
                toolbar_info: Vec::new(),
                save_button: null_mut(),
                sheet_add: null_mut(),
                tooltip: null_mut(),
                frame: ChromeFrame::default(),
                ruler_horizontal: null_mut(),
                ruler_vertical: null_mut(),
                ruler_format: None,
                presentation_placement: None,
                presenter: None,
                zoom: None,
                zoom_buttons: [null_mut(); 3],
            })
        });
        let h = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("off42").as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1000,
            700,
            null_mut(),
            bar,
            instance,
            null(),
        );
        if h.is_null() {
            return;
        }
        crate::theme::frame(h);
        // One title row: the menu bar moves into it (`title_bar`).
        crate::title_bar::attach(h, bar, crate::title_bar::Options { icon: true, background: || crate::chrome::palette().background });
        let mut entries: Vec<(u16, &'static str, u8, bool)> = vec![(UNDO, "Undo", 0, false), (REDO, "Redo", 0, false)];
        if let Some(id) = print_command {
            entries.push((id, "Print…", 0, false));
        }
        STATE.with(|s| {
            let s = s.borrow();
            let app = &s.as_ref().unwrap().app;
            for &id in app.toolbar_actions() {
                let title = app.actions().iter().chain(app.view_actions()).find(|(action, _)| *action == id).map(|(_, title)| *title);
                if let Some(title) = title.filter(|_| !entries.iter().any(|e| e.0 == id)) {
                    entries.push((id, title, 1, false));
                }
            }
            for spec in &specs {
                if app.toolbar_command_visible(spec.id) && !entries.iter().any(|e| e.0 == spec.id) {
                    entries.push((spec.id, spec.title, 2, app.toolbar_command_toggle(spec.id)));
                }
            }
        });
        let primary = STATE.with(|s| s.borrow().as_ref().unwrap().app.toolbar_primary());
        let primary_title = primary.and_then(|id| {
            let title = entries.iter().find(|e| e.0 == id).map(|e| e.1);
            title.or_else(|| {
                STATE.with(|s| {
                    let s = s.borrow();
                    let app = &s.as_ref().unwrap().app;
                    app.actions().iter().chain(app.view_actions()).find(|(action, _)| *action == id).map(|(_, title)| *title)
                })
            })
            .or_else(|| specs.iter().find(|spec| spec.id == id).map(|spec| spec.title))
        });
        entries.retain(|e| Some(e.0) != primary);
        // The inspector's toggle ends the strip, as on Linux and the Mac.
        entries.push((crate::menu_table::TOGGLE_INSPECTOR, "Inspector", 9, true));
        let mut toolbar = Vec::new();
        let mut toolbar_info = Vec::new();
        for &(id, title, group, toggle) in &entries {
            let label = crate::localization::text(title).replace('&', "");
            let button = CreateWindowExW(
                0,
                wide("BUTTON").as_ptr(),
                wide(&label).as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | if toggle{(BS_CHECKBOX|BS_PUSHLIKE)as u32}else{0},
                0,
                0,
                0,
                0,
                h,
                id as HMENU,
                instance,
                null(),
            );
            toolbar.push((id, button));
            // Every strip command is an icon button; its label stays the window text (accessible name) and tooltip.
            toolbar_info.push((title, Some(crate::chrome::toolbar_icon(title)), group));
        }
        let toolbar_more = CreateWindowExW(
            0,
            wide("BUTTON").as_ptr(),
            wide(&crate::localization::text("More…")).as_ptr(),
            WS_CHILD | WS_TABSTOP,
            0,
            0,
            0,
            0,
            h,
            TOOLBAR_MORE as HMENU,
            instance,
            null(),
        );
        let toolbar_primary = match (primary, primary_title) {
            (Some(id), Some(title)) => CreateWindowExW(
                0,
                wide("BUTTON").as_ptr(),
                wide(&crate::localization::text(title).replace('&', "")).as_ptr(),
                WS_CHILD | WS_TABSTOP,
                0,
                0,
                0,
                0,
                h,
                id as HMENU,
                instance,
                null(),
            ),
            _ => null_mut(),
        };
        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES,
        };
        InitCommonControlsEx(&icc);
        let custom_grid = STATE.with(|s| s.borrow().as_ref().unwrap().app.uses_custom_grid());
        let table = if custom_grid {
            crate::grid::create(h, TABLE)
        } else {
            CreateWindowExW(
                0,
                wide("SysListView32").as_ptr(),
                null(),
                WS_CHILD | WS_TABSTOP | WS_VISIBLE | LVS_REPORT | LVS_SHOWSELALWAYS | LVS_SINGLESEL,
                0,
                0,
                0,
                0,
                h,
                TABLE as HMENU,
                instance,
                null(),
            )
        };
        let sheet_tabs = STATE.with(|s| {
            let s = s.borrow();
            let app = &s.as_ref().unwrap().app;
            app.uses_custom_grid() && app.grid_sheets().is_some()
        });
        let list = CreateWindowExW(
            0,
            wide("LISTBOX").as_ptr(),
            null(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP
                | (LBS_NOTIFY | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT) as u32
                | if sheet_tabs { LBS_MULTICOLUMN as u32 } else { WS_VSCROLL },
            0,
            0,
            0,
            0,
            h,
            LIST as HMENU,
            instance,
            null(),
        );
        let rich = STATE.with(|s| s.borrow().as_ref().unwrap().app.uses_rich_edit());
        if rich {
            LoadLibraryW(wide("Msftedit.dll").as_ptr());
        }
        let edit = CreateWindowExW(
            0,
            wide(if rich { "RICHEDIT50W" } else { "EDIT" }).as_ptr(),
            null(),
            WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                // The formula bar is one line tall; longer cell text scrolls with the caret.
                | if sheet_tabs && !rich { 0 } else { WS_VSCROLL }
                | ES_MULTILINE as u32
                | ES_AUTOVSCROLL as u32
                | ES_WANTRETURN as u32,
            0,
            0,
            0,
            0,
            h,
            EDIT as HMENU,
            instance,
            null(),
        );
        if rich {
            SetWindowSubclass(edit, Some(crate::rich_pages::paint_proc), 43, 0);
            SetWindowSubclass(edit, Some(crate::text_editor::gutter_proc), 44, 0);
        }
        if !rich && SetWindowSubclass(edit,Some(plain_edit_proc),42,0)==0 {
            msg(h,"Could not initialize the document editor",MB_OK|MB_ICONERROR);
            DestroyWindow(h);
            return;
        }
        let canvas = CreateWindowExW(
            0,
            canvas_class.as_ptr(),
            null(),
            WS_CHILD,
            0,
            0,
            0,
            0,
            h,
            null_mut(),
            instance,
            null(),
        );
        SendMessageW(edit, EM_SETLIMITTEXT, 16777216, 0);
        if rich {
            crate::rich_edit::disable_undo(edit);
            crate::rich_edit::notify_changes(edit);
            crate::rich_edit::set_proofing(edit, true);
        }
        // Spreadsheets have no status row: the status is a centred chip at the end of the sheet-tab bar.
        let chip_style = if sheet_tabs { SS_CENTER | SS_CENTERIMAGE | SS_NOPREFIX | SS_ENDELLIPSIS } else { 0 };
        // SS_NOTIFY: a click on the status reports STN_CLICKED, which opens the app badge's inspector section.
        let chip_style = chip_style | SS_NOTIFY;
        let status = CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
            null(),
            WS_CHILD | WS_VISIBLE | chip_style,
            0,
            0,
            0,
            0,
            h,
            null_mut(),
            instance,
            null(),
        );
        let name_box = if sheet_tabs {
            CreateWindowExW(
                0,
                wide("STATIC").as_ptr(),
                null(),
                WS_CHILD | WS_VISIBLE | SS_LEFT | SS_CENTERIMAGE | SS_NOPREFIX | SS_ENDELLIPSIS,
                0,
                0,
                0,
                0,
                h,
                NAME_BOX as HMENU,
                instance,
                null(),
            )
        } else {
            null_mut()
        };
        // The inspector pane (272 px, right) and the status bar's zoom controls of the approved frame.
        crate::inspector::create(h);
        let mut zoom_buttons = [null_mut(); 3];
        for (slot, (id, title)) in zoom_buttons.iter_mut().zip([
            (crate::menu_table::ZOOM_OUT, crate::localization::text("Zoom Out")),
            (crate::menu_table::ACTUAL_SIZE, "100 %".to_string()),
            (crate::menu_table::ZOOM_IN, crate::localization::text("Zoom In")),
        ]) {
            *slot = CreateWindowExW(0, wide("BUTTON").as_ptr(), wide(&title).as_ptr(), WS_CHILD | WS_TABSTOP, 0, 0, 0, 0, h, id as HMENU, instance, null());
        }
        // The status bar owns the file state: Save is Ctrl+S and File › Save; the title row has no Save pill.
        let save_button = CreateWindowExW(
            0,
            wide("BUTTON").as_ptr(),
            wide(&crate::localization::text("Save")).as_ptr(),
            WS_CHILD | WS_TABSTOP,
            0,
            0,
            0,
            0,
            h,
            SAVE as HMENU,
            instance,
            null(),
        );
        let add_sheet = STATE.with(|s| s.borrow().as_ref().unwrap().app.add_sheet_command());
        let sheet_add = match add_sheet {
            Some((id, title)) if sheet_tabs => CreateWindowExW(
                0,
                wide("BUTTON").as_ptr(),
                wide(&crate::localization::text(title)).as_ptr(),
                WS_CHILD | WS_TABSTOP,
                0,
                0,
                0,
                0,
                h,
                id as HMENU,
                instance,
                null(),
            ),
            _ => null_mut(),
        };
        let font = GetStockObject(DEFAULT_GUI_FONT) as usize;
        // Buttons otherwise draw in the bitmap System font, which lacks "…".
        let buttons = toolbar.iter().map(|&(_, b)| b).chain([toolbar_more]).chain((!toolbar_primary.is_null()).then_some(toolbar_primary));
        for control in [list, table, edit, status].into_iter().chain(buttons) {
            SendMessageW(control, WM_SETFONT, font, 1);
        }
        // Sidebar, status bar and toolbar follow the system appearance; the document editor, table and canvas do not.
        crate::theme::chrome(&[list, status, name_box, toolbar_more, save_button, sheet_add, toolbar_primary]);
        crate::theme::chrome(&toolbar.iter().map(|&(_, b)| b).collect::<Vec<_>>());
        if sheet_tabs && !rich {
            // The formula bar's editor is part of the chrome strip.
            crate::theme::chrome(&[edit]);
        }
        let tooltip = CreateWindowExW(
            WS_EX_TOPMOST,
            wide("tooltips_class32").as_ptr(),
            null(),
            WS_POPUP | TTS_ALWAYSTIP as u32 | TTS_NOPREFIX as u32,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            h,
            null_mut(),
            instance,
            null(),
        );
        for ((_, button), (title, icon, _)) in toolbar.iter().zip(&toolbar_info).chain([(&(TOOLBAR_MORE, toolbar_more), &("More…", Some(crate::chrome::Icon::More), 0u8)), (&(0, sheet_add), &("", Some(crate::chrome::Icon::Plus), 0u8))]) {
            if tooltip.is_null() || button.is_null() || icon.is_none() {
                continue;
            }
            let label = if title.is_empty() { window_text(*button) } else { crate::localization::text(title).replace('&', "") };
            let mut text = wide(&label);
            let mut info: TTTOOLINFOW = zeroed();
            info.cbSize = size_of::<TTTOOLINFOW>() as u32;
            info.uFlags = TTF_IDISHWND | TTF_SUBCLASS;
            info.hwnd = h;
            info.uId = *button as usize;
            info.lpszText = text.as_mut_ptr();
            SendMessageW(tooltip, TTM_ADDTOOLW, 0, &info as *const _ as isize);
        }
        let ruler_horizontal = if rich {
            crate::rich_ruler::create(h, false)
        } else {
            null_mut()
        };
        let ruler_vertical = if rich {
            crate::rich_ruler::create(h, true)
        } else {
            null_mut()
        };
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            let s = s.as_mut().unwrap();
            s.hwnd = h;
            s.app.set_native_window(h as usize);
            s.list = list;
            s.table = table;
            s.edit = edit;
            s.canvas = canvas;
            s.status = status;
            s.name_box = name_box;
            s.toolbar = toolbar;
            s.toolbar_more = toolbar_more;
            s.toolbar_primary = toolbar_primary;
            s.toolbar_info = toolbar_info;
            s.save_button = save_button;
            s.zoom_buttons = zoom_buttons;
            s.sheet_add = sheet_add;
            s.tooltip = tooltip;
            s.ruler_horizontal = ruler_horizontal;
            s.ruler_vertical = ruler_vertical;
        });
        apply_fonts(h);
        // Accelerators come from the same table as the menu bar (F12 Save As, Ctrl+W, Alt+F4, F5, F11, …).
        let acc: Vec<ACCEL> = table_accelerators.iter().map(|&(flags, key, cmd)| ACCEL { fVirt: flags, key, cmd }).collect();
        let a = CreateAcceleratorTableW(acc.as_ptr(), acc.len() as i32);
        // The inspector opens as the person last left it; at first it is closed (forms open it), except SCN42's,
        // whose scan settings live there — as on Linux.
        let app_name = STATE.with(|s| s.borrow().as_ref().unwrap().app.name());
        if crate::window_layout::load_inspector(app_name).unwrap_or(app_name == "SCN42") {
            crate::inspector::set_visible(true);
        }
        update_recent_menu();
        refresh();
        SetTimer(h, 42, 100, None);
        let launch = crate::localization::launch_arguments(std::env::args_os().skip(1));
        let no_files = matches!(&launch, Ok(arguments) if arguments.files.is_empty());
        let should_recover = no_files
            && STATE.with(|slot|{let slot=slot.borrow();let state=slot.as_ref().unwrap();state.app.supports_recovery()&&crate::recovery::directory().is_some_and(|root|!crate::recovery::copies(&root,state.app.name()).is_empty())});
        // The suite's start window only at a launch with nothing to open (see `start_layout::launch`).
        let template = std::env::var(START_TEMPLATE).ok().filter(|t| !t.is_empty());
        let blank = std::env::var_os(START_NEW).is_some() || template.is_some();
        std::env::remove_var(START_NEW);
        std::env::remove_var(START_TEMPLATE);
        match crate::start_layout::launch(!no_files, should_recover, blank, with_app(|a| a.start_layout())) {
            crate::start_layout::Launch::Blank => {
                if with_app(|a| a.supports_new()) {
                    let result = match &template {
                        Some(id) => with_app(|a| a.new_from_template(id)),
                        None => with_app(|a| a.new_document()),
                    };
                    if let Err(error) = result {
                        msg(h, &crate::localization::text(&error), MB_OK | MB_ICONERROR);
                    }
                    refresh();
                }
            }
            crate::start_layout::Launch::Start => {
                if !run_start_window(h) {
                    DestroyAcceleratorTable(a);
                    STATE.with(|slot| {
                        slot.borrow_mut().take();
                    });
                    return;
                }
            }
            crate::start_layout::Launch::Files | crate::start_layout::Launch::Recovery => {}
        }
        restore_window_layout(h);
        DragAcceptFiles(h, 1);
        match launch {
            Ok(arguments) if !arguments.files.is_empty() => open_paths(h, arguments.files),
            Ok(_) => {
                if should_recover{PostMessageW(h,WM_COMMAND,RECOVER_DOCUMENT as usize,0);}
            }
            Err(error) => {
                msg(h, &error, MB_OK | MB_ICONERROR);
            }
        }
        let initial_grid = STATE.with(|s| {
            s.borrow()
                .as_ref()
                .and_then(|st| (st.app.uses_custom_grid() && IsWindowVisible(st.table) != 0).then_some(st.table))
        });
        if let Some(grid_hwnd) = initial_grid.filter(|g| !g.is_null()) {
            let cur_focus = GetFocus();
            if cur_focus.is_null() || cur_focus == h {
                SetFocus(grid_hwnd);
            }
        }
        let mut m: MSG = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            if m.message == WM_KEYDOWN && matches!(m.wParam as u16, VK_RETURN | VK_TAB) && source_editor_key(h, m.wParam) {
                continue;
            }
            // Ctrl+letter shortcuts of the text editor go before the menu's accelerators (DOC42: Ctrl+L Go to Line).
            if m.message == WM_KEYDOWN
                && (b'A'..=b'Z').contains(&(m.wParam as u8))
                && m.wParam < 0x80
                && GetKeyState(VK_CONTROL as i32) < 0
                && GetKeyState(VK_MENU as i32) >= 0
                && GetKeyState(VK_SHIFT as i32) >= 0
            {
                let command = STATE.with(|s| {
                    s.borrow().as_ref().and_then(|s| {
                        (GetFocus() == s.edit && s.app.source_editor().is_some()).then(|| s.app.source_shortcut(m.wParam as u8 as char)).flatten()
                    })
                });
                if let Some(id) = command {
                    PostMessageW(h, WM_COMMAND, id as usize, 0);
                    continue;
                }
            }
            if m.message == WM_KEYDOWN
                && m.wParam == windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE as usize
                && STATE.with(|s| {
                    s.borrow()
                        .as_ref()
                        .is_some_and(|s| s.app.inline_rich_rect().is_some() && GetFocus() == s.edit)
                })
            {
                let result = STATE.with(|s| {
                    s.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .app
                        .finish_inline_rich(false)
                });
                if let Err(e) = result {
                    msg(h, &e, MB_OK | MB_ICONERROR);
                }
                refresh();
                continue;
            }
            if m.message == WM_KEYDOWN
                && m.wParam == windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE as usize
                && STATE.with(|s| s.borrow().as_ref().is_some_and(|s| s.async_open.is_some()))
            {
                cancel_pending_open();
                refresh();
                continue;
            }
            let presenting = STATE.with(|slot| {
                slot.borrow().as_ref().is_some_and(|s| s.presentation_placement.is_some())
            });
            let rehearsal_canvas = STATE.with(|slot| {
                let slot = slot.borrow();
                let state = slot.as_ref()?;
                state.presenter.as_ref().map(|_| state.canvas)
            });
            if let Some(canvas) = rehearsal_canvas {
                if m.message == WM_KEYDOWN && m.wParam == 27 && m.hwnd != canvas {
                    SendMessageW(canvas, WM_KEYDOWN, m.wParam, m.lParam);
                    continue;
                }
            }
            let accelerator = if presenting { 0 } else { TranslateAcceleratorW(h, a, &m) };
            let presenter_tab = rehearsal_canvas.is_some() && m.message == WM_KEYDOWN && m.wParam == 9;
            // Keys in the inspector belong to the pane: Enter runs its form (or Find Next), Esc closes it, Tab moves
            // through its fields. They never reach the window as IDOK/IDCANCEL, which are Open and Save here.
            let pane = crate::inspector::hwnd();
            let in_pane = !pane.is_null() && !m.hwnd.is_null() && IsChild(pane, m.hwnd) != 0;
            let dialog = if in_pane && accelerator == 0 {
                IsDialogMessageW(pane, &m)
            } else if (!presenting || presenter_tab) && accelerator == 0 {
                IsDialogMessageW(h, &m)
            } else {
                0
            };
            if m.message == WM_COMMAND {
                trace_command(
                    if accelerator != 0 {
                        "accelerator_processed"
                    } else if dialog != 0 {
                        "dialog_processed"
                    } else {
                        "dispatch"
                    },
                    m.wParam as u16,
                    (m.wParam >> 16) as u16,
                );
            }
            if accelerator == 0 && dialog == 0 {
                TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        DestroyAcceleratorTable(a);
        // Flush normal-close cleanup before the process releases its recovery lock.
        STATE.with(|slot|{slot.borrow_mut().take();});
    }
}

unsafe extern "system" fn canvas_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // DOC42's Pages view: the pages stacked on the canvas, scrolled with the wheel and the paging keys.
    if matches!(m, WM_PAINT | WM_MOUSEWHEEL | WM_KEYDOWN | WM_LBUTTONDOWN | WM_ERASEBKGND) {
        if let Some(view) = STATE.with(|s| s.try_borrow().ok().and_then(|s| s.as_ref().and_then(|s| s.app.page_view()))) {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_END, VK_HOME, VK_NEXT, VK_PRIOR, VK_UP};
            let dpi = GetDpiForWindow(h).max(96) as i32;
            let line = crate::chrome::scale(dpi, 48);
            let mut client: RECT = zeroed();
            GetClientRect(h, &mut client);
            let page = (client.bottom - line).max(line);
            let delta = match (m, w as u16) {
                (WM_PAINT, _) => {
                    let mut ps: PAINTSTRUCT = zeroed();
                    let dc = BeginPaint(h, &mut ps);
                    crate::text_editor::paint_pages(h, dc, &view, draw_scene);
                    EndPaint(h, &ps);
                    return 0;
                }
                (WM_ERASEBKGND, _) => return 1,
                (WM_LBUTTONDOWN, _) => {
                    SetFocus(h);
                    return 0;
                }
                (WM_MOUSEWHEEL, _) => -i32::from((w >> 16) as u16 as i16) * line / 120,
                (_, VK_DOWN) => line,
                (_, VK_UP) => -line,
                (_, VK_NEXT) => page,
                (_, VK_PRIOR) => -page,
                (_, VK_HOME) => i32::MIN,
                (_, VK_END) => i32::MAX,
                _ => 0,
            };
            if delta != 0 {
                crate::text_editor::scroll_pages(h, &view, delta);
                return 0;
            }
        }
    }
    if m == WM_SETCURSOR && (l as u16) == HTCLIENT as u16
        && STATE.with(|slot| slot.borrow().as_ref().is_some_and(|state| state.app.canvas_cursor_hidden()))
    {
        SetCursor(null_mut());
        return 1;
    }
    if m == WM_MOUSELEAVE {
        if STATE.with(|slot| slot.borrow().as_ref().is_some_and(|state| state.app.canvas_tracks_hover())) {
            let _ = STATE.with(|slot| slot.borrow_mut().as_mut().unwrap().app.canvas_event(crate::CanvasEvent::Cancel));
            InvalidateRect(h, null(), 0);
        }
        return 0;
    }
    // SetCapture may deliver a move at the cursor's old position. Only moves
    // that still carry MK_LBUTTON belong to the active pointer gesture.
    const LEFT_BUTTON_DOWN: usize = 0x0001;
    let hover_move = m == WM_MOUSEMOVE
        && (w & LEFT_BUTTON_DOWN == 0 || !DRAGGING.with(|dragging| dragging.get()));
    if hover_move {
        if !STATE.with(|slot| slot.borrow().as_ref().is_some_and(|state| state.app.canvas_tracks_hover())) {
            return 0;
        }
        let mut tracking = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: h,
            dwHoverTime: 0,
        };
        TrackMouseEvent(&mut tracking);
    }
    if m == WM_CAPTURECHANGED || m == WM_CANCELMODE {
        if DRAGGING.with(|d| d.replace(false)) {
            let _ = STATE.with(|s| {
                s.borrow_mut()
                    .as_mut()
                    .unwrap()
                    .app
                    .canvas_event(crate::CanvasEvent::Cancel)
            });
        }
        update_caption();
        InvalidateRect(h, null(), 0);
        return 0;
    }
    if m == WM_KEYDOWN {
        cancel_pending_open();
        let was_presenting = STATE.with(|s| {
            s.borrow()
                .as_ref()
                .unwrap()
                .app
                .presentation_size()
                .is_some()
        });
        let result = STATE.with(|s| {
            s.borrow_mut()
                .as_mut()
                .unwrap()
                .app
                .canvas_event(crate::CanvasEvent::Key {
                    code: w as u32,
                    modifiers: if GetKeyState(VK_SHIFT as i32) < 0 { 2 } else { 0 }
                        | if GetKeyState(VK_CONTROL as i32) < 0 { 1 } else { 0 },
                })
        });
        if let Err(e) = result {
            msg(h, &e, MB_OK | MB_ICONERROR);
        }
        if w as u32==27&&DRAGGING.with(|dragging|dragging.get()){ReleaseCapture();}
        let pending=STATE.with(|s|s.borrow_mut().as_mut().unwrap().app.take_pending_open());
        if let Some(path)=pending {
            let owner=GetAncestor(h,GA_ROOT);
            if confirm(owner) {if let Err(e)=open_document_path(path){msg(owner,&e,MB_OK|MB_ICONERROR);}}
            refresh();return 0;
        }
        if was_presenting {
            refresh();
        } else {
            update_caption();
        }
        InvalidateRect(h, null(), 0);
        return 0;
    }
    if matches!(
        m,
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_MOUSEMOVE | WM_LBUTTONUP
    ) {
        if m == WM_LBUTTONDOWN {
            if STATE.with(|s| {
                s.borrow()
                    .as_ref()
                    .unwrap()
                    .app
                    .inline_rich_rect()
                    .is_some()
            }) {
                let result = STATE.with(|s| {
                    s.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .app
                        .finish_inline_rich(true)
                });
                if let Err(e) = result {
                    msg(h, &e, MB_OK | MB_ICONERROR);
                }
                refresh();
            }
            cancel_pending_open();
            DRAGGING.with(|d| d.set(true));
            SetCapture(h);
            SetFocus(h);
        }
        let (image, zoom, scene, presentation) = STATE.with(|s| {
            let s = s.borrow();
            let a = &s.as_ref().unwrap().app;
            if hover_move {
                return (None, a.image_zoom().or(s.as_ref().unwrap().zoom), Some(crate::CanvasScene::default()), a.presentation_size());
            }
            (
                a.image(),
                a.image_zoom().or(s.as_ref().unwrap().zoom),
                a.canvas_scene(),
                a.presentation_size(),
            )
        });
        if let Some(scene) = scene {
            let scene = scene_for_canvas(h, scene, presentation);
            let p = crate::Point {
                x: (l as u32 & 0xffff) as u16 as i16 as f64,
                y: ((l as u32 >> 16) & 0xffff) as u16 as i16 as f64,
            };
            if let Some(point) = scene.viewport.view_to_document(p) {
                let event = match m {
                    WM_LBUTTONDBLCLK => crate::CanvasEvent::DoubleClick(point),
                    WM_LBUTTONDOWN
                        if STATE.with(|s| {
                            s.borrow().as_ref().unwrap().app.canvas_pointer_modifiers()
                        }) && (GetKeyState(VK_CONTROL as i32) < 0
                            || GetKeyState(VK_SHIFT as i32) < 0) =>
                    {
                        crate::CanvasEvent::PointerDownModified {
                            point,
                            modifiers: (if GetKeyState(VK_CONTROL as i32) < 0 {
                                1
                            } else {
                                0
                            }) | (if GetKeyState(VK_SHIFT as i32) < 0 {
                                2
                            } else {
                                0
                            }),
                        }
                    }
                    WM_LBUTTONDOWN => crate::CanvasEvent::PointerDown(point),
                    WM_LBUTTONUP => crate::CanvasEvent::PointerUp(point),
                    _ => crate::CanvasEvent::PointerMove(point),
                };
                let result =
                    STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.canvas_event(event));
                if let Err(e) = result {
                    msg(h, &e, MB_OK | MB_ICONERROR);
                }
                if (m == WM_LBUTTONUP && presentation.is_some()) || (m == WM_LBUTTONDBLCLK
                    && STATE.with(|s| {
                        s.borrow()
                            .as_ref()
                            .unwrap()
                            .app
                            .inline_rich_rect()
                            .is_some()
                    }))
                {
                    refresh();
                } else if !hover_move {
                    update_caption();
                }
                InvalidateRect(h, null(), 0);
            }
        }
        if let Some((width, height, _)) = image {
            if width > 0 && height > 0 {
                let mut rect: RECT = zeroed();
                GetClientRect(h, &mut rect);
                let scale = zoom.unwrap_or_else(|| {
                    (rect.right as f64 / width as f64).min(rect.bottom as f64 / height as f64)
                });
                if scale > 0.0 {
                    let point = crate::Point {
                        x: ((l as u32 & 0xffff) as u16 as i16 as f64
                            - (rect.right as f64 - width as f64 * scale) / 2.0)
                            / scale,
                        y: (((l as u32 >> 16) & 0xffff) as u16 as i16 as f64
                            - (rect.bottom as f64 - height as f64 * scale) / 2.0)
                            / scale,
                    };
                    let event = match m {
                        WM_LBUTTONDBLCLK => crate::CanvasEvent::DoubleClick(point),
                        WM_LBUTTONDOWN => crate::CanvasEvent::PointerDown(point),
                        WM_LBUTTONUP => crate::CanvasEvent::PointerUp(point),
                        _ => crate::CanvasEvent::PointerMove(point),
                    };
                    let result = STATE.with(|s| {
                        let mut slot = s.borrow_mut();
                        let app = &mut slot.as_mut().unwrap().app;
                        if m == WM_LBUTTONDOWN {
                            let dpi = f64::from(GetDpiForWindow(h).max(1));
                            app.set_image_pointer_scale(scale * 96.0 / dpi);
                        }
                        app.canvas_event(event)
                    });
                    if let Err(e) = result {
                        msg(h, &e, MB_OK | MB_ICONERROR);
                    }
                    update_caption();
                    InvalidateRect(h, null(), 0);
                }
            }
        }
        if m == WM_LBUTTONUP {
            DRAGGING.with(|d| d.set(false));
            ReleaseCapture();
            let command=STATE.with(|slot|slot.borrow_mut().as_mut().and_then(|state|state.app.take_pending_command()));
            if let Some(id)=command.filter(|id|crate::application_command_id(*id)||*id==OPEN){PostMessageW(GetAncestor(h,GA_ROOT),WM_COMMAND,id as usize,0);}
        }
        return 0;
    }
    if m != WM_PAINT {
        return DefWindowProcW(h, m, w, l);
    }
    let mut ps: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(h, &mut ps);
    let mut rect: RECT = zeroed();
    GetClientRect(h, &mut rect);
    let (image, zoom, scene, presentation, white_background) = STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref().unwrap();
        (
            s.app.image(),
            s.app.image_zoom().or(s.zoom),
            s.app.canvas_scene(),
            s.app.presentation_size(),
            s.app.presentation_white_background(),
        )
    });
    if presentation.is_some() {
        let brush = if white_background { WHITE_BRUSH } else { BLACK_BRUSH };
        FillRect(dc, &rect, GetStockObject(brush) as HBRUSH);
    } else {
        crate::chrome::fill(dc, &rect, crate::chrome::palette().canvas);
    }
    let dpi = GetDpiForWindow(h).max(96) as i32;
    if let Some(scene) = scene {
        let scene = scene_for_canvas(h, scene, presentation);
        if presentation.is_none() {
            let pages = STATE.with(|s| s.borrow().as_ref().unwrap().app.canvas_pages());
            for page in pages {
                let a = scene.viewport.document_to_view(crate::Point { x: page.x, y: page.y });
                let b = scene.viewport.document_to_view(crate::Point { x: page.x + page.width, y: page.y + page.height });
                let sheet = RECT { left: a.x.round() as i32, top: a.y.round() as i32, right: b.x.round() as i32, bottom: b.y.round() as i32 };
                crate::chrome::page(dc, sheet, dpi, crate::chrome::palette().canvas);
            }
        }
        draw_scene(dc, &scene);
    }
    if let Some((width, height, pixels)) = image {
        if width > 0 && height > 0 {
            let scale = zoom.unwrap_or_else(|| {
                (rect.right as f64 / width as f64).min(rect.bottom as f64 / height as f64)
            });
            let dw = (width as f64 * scale).max(1.0) as i32;
            let dh = (height as f64 * scale).max(1.0) as i32;
            let mut bgra = Vec::with_capacity(pixels.len());
            for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
                let a = p[3] as u16;
                let bg = if (i % (width as usize) / 8 + i / (width as usize) / 8).is_multiple_of(2)
                {
                    255u16
                } else {
                    204u16
                };
                for c in [p[2], p[1], p[0]] {
                    bgra.push(((c as u16 * a + bg * (255 - a) + 127) / 255) as u8)
                }
                bgra.push(255)
            }
            let mut bmi: BITMAPINFO = zeroed();
            bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = width as i32;
            bmi.bmiHeader.biHeight = -(height as i32);
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;
            if presentation.is_none() {
                let left = (rect.right - dw) / 2;
                let top = (rect.bottom - dh) / 2;
                crate::chrome::page(dc, RECT { left, top, right: left + dw, bottom: top + dh }, dpi, crate::chrome::palette().canvas);
            }
            SetStretchBltMode(dc, HALFTONE);
            StretchDIBits(
                dc,
                (rect.right - dw) / 2,
                (rect.bottom - dh) / 2,
                dw,
                dh,
                0,
                0,
                width as i32,
                height as i32,
                bgra.as_ptr().cast(),
                &bmi,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            let items = STATE.with(|slot| slot.borrow().as_ref().unwrap().app.image_overlay());
            if !items.is_empty() {
                draw_scene(dc, &crate::CanvasScene {
                    viewport: crate::Viewport {
                        zoom: scale,
                        pan: crate::Point {
                            x: f64::from((rect.right - dw) / 2),
                            y: f64::from((rect.bottom - dh) / 2),
                        },
                    },
                    items,
                });
            }
        }
    }
    EndPaint(h, &ps);
    0
}

unsafe fn update_table(table: HWND, rows: Option<&[Vec<String>]>) {
    let custom = STATE.with(|s| {
        s.borrow()
            .as_ref()
            .is_some_and(|s| s.app.uses_custom_grid())
    });
    if custom {
        STATE.with(|s| {
            if let Some(s) = s.borrow_mut().as_mut() {
                s.grid_cache = rows.map(|v| v.to_vec())
            }
        });
        if rows.is_some()||STATE.with(|s|s.borrow().as_ref().unwrap().sparse_grid.is_some()) {
            crate::grid::refresh(table)
        }
        return;
    }
    let Some(rows) = rows else {
        STATE.with(|s| s.borrow_mut().as_mut().unwrap().grid_cache = None);
        return;
    };
    let (transition, selected) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut().unwrap();
        let selected = s.app.selected_cell();
        let transition = crate::grid_transition(s.grid_cache.as_deref(), rows, selected);
        s.grid_cache = Some(rows.to_vec());
        (transition, selected)
    });
    let was_refreshing = REFRESHING.with(|x| x.replace(true));
    match transition {
        crate::GridTransition::Rebuild { selection } => {
            populate_table(table, rows);
            if let Some((row, col)) = selection {
                if Some((row, col)) != selected {
                    STATE.with(|s| s.borrow_mut().as_mut().unwrap().app.select_cell(row, col));
                }
            }
        }
        crate::GridTransition::Update { cells } => {
            for (row, col) in cells {
                let mut text = wide(&rows[row][col]);
                let item = LVITEMW {
                    mask: LVIF_TEXT,
                    iItem: row as i32,
                    iSubItem: col as i32,
                    pszText: text.as_mut_ptr(),
                    ..zeroed()
                };
                SendMessageW(table, LVM_SETITEMTEXTW, row, &item as *const _ as isize);
            }
        }
    }
    let selected = STATE.with(|s| s.borrow().as_ref().unwrap().app.selected_cell());
    let actual = SendMessageW(table, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize);
    if let Some((row, _)) = selected {
        if actual != row as isize {
            let clear = LVITEMW {
                stateMask: LVIS_SELECTED | LVIS_FOCUSED,
                state: 0,
                ..zeroed()
            };
            SendMessageW(
                table,
                LVM_SETITEMSTATE,
                usize::MAX,
                &clear as *const _ as isize,
            );
            let item = LVITEMW {
                stateMask: LVIS_SELECTED | LVIS_FOCUSED,
                state: LVIS_SELECTED | LVIS_FOCUSED,
                ..zeroed()
            };
            SendMessageW(table, LVM_SETITEMSTATE, row, &item as *const _ as isize);
            SendMessageW(table, LVM_ENSUREVISIBLE, row, 0);
        }
    }
    REFRESHING.with(|x| x.set(was_refreshing));
    flush_deferred_commands();
}

unsafe fn populate_table(table: HWND, rows: &[Vec<String>]) {
    SendMessageW(table, LVM_DELETEALLITEMS, 0, 0);
    while SendMessageW(table, LVM_DELETECOLUMN, 0, 0) != 0 {}
    let cols = rows.first().map_or(0, Vec::len);
    for col in 0..cols {
        let mut title = wide(&format!("Column {}", col + 1));
        let column = LVCOLUMNW {
            mask: LVCF_TEXT | LVCF_WIDTH | LVCF_SUBITEM,
            cx: 140,
            pszText: title.as_mut_ptr(),
            iSubItem: col as i32,
            ..zeroed()
        };
        SendMessageW(table, LVM_INSERTCOLUMNW, col, &column as *const _ as isize);
    }
    for (row, cells) in rows.iter().enumerate() {
        for (col, text) in cells.iter().enumerate() {
            let mut text = wide(text);
            let item = LVITEMW {
                mask: LVIF_TEXT,
                iItem: row as i32,
                iSubItem: col as i32,
                pszText: text.as_mut_ptr(),
                ..zeroed()
            };
            SendMessageW(
                table,
                if col == 0 {
                    LVM_INSERTITEMW
                } else {
                    LVM_SETITEMTEXTW
                },
                if col == 0 { 0 } else { row },
                &item as *const _ as isize,
            );
        }
    }
}

unsafe fn draw_scene(dc: HDC, scene: &crate::CanvasScene) {
    draw_scene_items(dc, scene.viewport, &scene.items);
}

/// Measures text at the same font scale as the scene renderer.
pub struct SceneTextMeasurer {
    dc: HDC,
    font: HFONT,
    previous: HGDIOBJ,
}

impl SceneTextMeasurer {
    pub fn new(font: &crate::SceneFont, dpi: i32) -> Result<Self, String> {
        unsafe {
            let font = crate::rich_print::font(font, dpi)?;
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                DeleteObject(font);
                return Err("Could not create a text measurement context".into());
            }
            let previous = SelectObject(dc, font);
            if previous.is_null() || previous as isize == -1 {
                DeleteObject(font);
                DeleteDC(dc);
                return Err("Could not select the text measurement font".into());
            }
            Ok(Self { dc, font, previous })
        }
    }

    /// Returns the number of UTF-16 units that fit and the full measured width in pixels.
    pub fn fit(&self, text: &str, width: i32) -> Result<(usize, i32), String> {
        let mut units: Vec<u16> = text.encode_utf16().collect();
        let count = i32::try_from(units.len()).map_err(|_| "Text is too long to measure")?;
        if count == 0 {
            return Ok((0, 0));
        }
        units.push(0);
        let mut fit = 0;
        let mut size = SIZE { cx: 0, cy: 0 };
        let ok = unsafe {
            GetTextExtentExPointW(self.dc, units.as_ptr(), count, width, &mut fit, null_mut(), &mut size)
        };
        if ok == 0 || !(0..=count).contains(&fit) || size.cx < 0 {
            return Err("Could not measure scene text".into());
        }
        Ok((fit as usize, size.cx))
    }
}

impl Drop for SceneTextMeasurer {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.font);
            DeleteDC(self.dc);
        }
    }
}

/// Render a document scene against an opaque white background in a top-down RGB raster.
pub fn render_scene_rgb(
    mut scene: crate::CanvasScene,
    logical_size: (f64, f64),
    pixel_size: (u32, u32),
) -> Result<Vec<u8>, String> {
    let (width, height) = pixel_size;
    let pixels = u64::from(width) * u64::from(height);
    if width == 0 || height == 0 || pixels > 16_000_000
        || ![logical_size.0, logical_size.1].iter().all(|value| value.is_finite() && *value > 0.0)
    {
        return Err("Invalid slide image size".into());
    }
    let zoom = (f64::from(width) / logical_size.0).min(f64::from(height) / logical_size.1);
    if !zoom.is_finite() || zoom <= 0.0 {
        return Err("Invalid scene scaling".into());
    }
    scene.viewport = crate::Viewport {
        zoom,
        pan: crate::Point {
            x: (f64::from(width) - logical_size.0 * zoom) / 2.0,
            y: (f64::from(height) - logical_size.1 * zoom) / 2.0,
        },
    };
    unsafe {
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width as i32;
        info.bmiHeader.biHeight = -(height as i32);
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return Err("Could not create an image rendering context".into());
        }
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let previous = if bitmap.is_null() { null_mut() } else { SelectObject(dc, bitmap) };
        let output = if bits.is_null() || previous.is_null() || previous as isize == -1 {
            Err("Could not allocate the slide image".into())
        } else {
            let bounds = RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 };
            FillRect(dc, &bounds, GetStockObject(WHITE_BRUSH) as HBRUSH);
            let pan = scene.viewport.pan;
            IntersectClipRect(dc, pan.x.round() as i32, pan.y.round() as i32,
                (pan.x + logical_size.0 * zoom).round() as i32, (pan.y + logical_size.1 * zoom).round() as i32);
            draw_scene(dc, &scene);
            GdiFlush();
            let bgra = std::slice::from_raw_parts(bits.cast::<u8>(), pixels as usize * 4);
            let mut rgb = Vec::with_capacity(pixels as usize * 3);
            for p in bgra.chunks_exact(4) {
                rgb.extend_from_slice(&[p[2], p[1], p[0]]);
            }
            Ok(rgb)
        };
        if !previous.is_null() && previous as isize != -1 {
            SelectObject(dc, previous);
        }
        if !bitmap.is_null() {
            DeleteObject(bitmap);
        }
        DeleteDC(dc);
        output
    }
}

unsafe fn draw_scene_items(dc: HDC, viewport: crate::Viewport, items: &[crate::SceneItem]) {
    use crate::{Point, SceneItem};
    let cv = |p: Point| viewport.document_to_view(p);
    let rgb = |c: [u8; 3]| c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16;
    for item in items {
        match item {
            SceneItem::OpacityLayer {
                bounds,
                opacity,
                items,
            } => {
                crate::scene_transform::opacity_layer(
                    dc,
                    viewport,
                    *bounds,
                    *opacity,
                    |memory, view| draw_scene_items(memory, view, items),
                );
            }
            SceneItem::ClippedOffset {
                clip,
                offset,
                items,
            } => {
                if [clip.x, clip.y, clip.width, clip.height, offset.x, offset.y]
                    .iter()
                    .all(|v| v.is_finite())
                    && clip.width > 0.0
                    && clip.height > 0.0
                {
                    let a = cv(Point {
                        x: clip.x,
                        y: clip.y,
                    });
                    let b = cv(Point {
                        x: clip.x + clip.width,
                        y: clip.y + clip.height,
                    });
                    let saved = SaveDC(dc);
                    if saved != 0 {
                        IntersectClipRect(dc, a.x as i32, a.y as i32, b.x as i32, b.y as i32);
                        let shifted = crate::Viewport {
                            zoom: viewport.zoom,
                            pan: Point {
                                x: viewport.pan.x + offset.x * viewport.zoom,
                                y: viewport.pan.y + offset.y * viewport.zoom,
                            },
                        };
                        draw_scene_items(dc, shifted, items);
                        RestoreDC(dc, saved);
                    }
                }
            }
            SceneItem::Transform {
                center,
                degrees,
                items,
            } => {
                crate::scene_transform::with_rotation(dc, viewport, *center, *degrees, || {
                    draw_scene_items(dc, viewport, items)
                });
            }
            SceneItem::Rect {
                x,
                y,
                width,
                height,
                fill,
                stroke,
            } => {
                let a = cv(Point { x: *x, y: *y });
                let b = cv(Point {
                    x: x + width,
                    y: y + height,
                });
                let brush = CreateSolidBrush(rgb(*fill));
                let pen = CreatePen(PS_SOLID, 1, rgb(*stroke));
                let oldb = SelectObject(dc, brush as _);
                let oldp = SelectObject(dc, pen as _);
                Rectangle(dc, a.x as i32, a.y as i32, b.x as i32, b.y as i32);
                SelectObject(dc, oldb);
                SelectObject(dc, oldp);
                DeleteObject(brush as _);
                DeleteObject(pen as _);
            }
            SceneItem::Ellipse {
                x,
                y,
                width,
                height,
                fill,
                stroke,
            } => {
                let a = cv(Point { x: *x, y: *y });
                let b = cv(Point {
                    x: x + width,
                    y: y + height,
                });
                let brush = fill
                    .map(|c| CreateSolidBrush(rgb(c)))
                    .unwrap_or_else(|| GetStockObject(NULL_BRUSH) as _);
                let pen = stroke
                    .map(|c| CreatePen(PS_SOLID, 1, rgb(c)))
                    .unwrap_or_else(|| GetStockObject(NULL_PEN) as _);
                let oldb = SelectObject(dc, brush as _);
                let oldp = SelectObject(dc, pen as _);
                Ellipse(dc, a.x as i32, a.y as i32, b.x as i32, b.y as i32);
                SelectObject(dc, oldb);
                SelectObject(dc, oldp);
                if fill.is_some() {
                    DeleteObject(brush as _);
                }
                if stroke.is_some() {
                    DeleteObject(pen as _);
                }
            }
            SceneItem::Text { x, y, text, color } => {
                if text.is_empty() {
                    continue;
                }
                let p = cv(Point { x: *x, y: *y });
                let t: Vec<u16> = text.encode_utf16().collect();
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, rgb(*color));
                TextOutW(dc, p.x as i32, p.y as i32, t.as_ptr(), t.len() as i32);
            }
            SceneItem::TextBox {
                x,
                y,
                width,
                height,
                text,
                color,
                font,
                align,
                wrap,
            } => {
                let a = cv(Point { x: *x, y: *y });
                let b = cv(Point {
                    x: x + width,
                    y: y + height,
                });
                // DrawTextW reads the first character even for a zero count, and
                // an empty Vec's pointer is dangling.
                if text.is_empty()
                    || b.x <= a.x
                    || b.y <= a.y
                    || !font.points.is_finite()
                    || font.points <= 0.0
                {
                    continue;
                }
                let family = wide(&crate::font_pack::family(&font.family));
                let size = (font.points * viewport.zoom).round().clamp(1.0, 32767.0) as i32;
                let handle = CreateFontW(
                    -size,
                    0,
                    0,
                    0,
                    if font.bold { 700 } else { 400 },
                    font.italic as u32,
                    font.underline as u32,
                    0,
                    DEFAULT_CHARSET as u32,
                    OUT_DEFAULT_PRECIS as u32,
                    CLIP_DEFAULT_PRECIS as u32,
                    DEFAULT_QUALITY as u32,
                    DEFAULT_PITCH as u32,
                    family.as_ptr(),
                );
                if handle.is_null() {
                    continue;
                }
                let old = SelectObject(dc, handle as _);
                let saved = SaveDC(dc);
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, rgb(*color));
                let mut rect = RECT {
                    left: a.x as i32,
                    top: a.y as i32,
                    right: b.x as i32,
                    bottom: b.y as i32,
                };
                let t: Vec<u16> = text.encode_utf16().collect();
                let flags = DT_NOPREFIX
                    | match align {
                        crate::TextAlign::Left => DT_LEFT,
                        crate::TextAlign::Center => DT_CENTER,
                        crate::TextAlign::Right => DT_RIGHT,
                    }
                    | if *wrap { DT_WORDBREAK } else { DT_SINGLELINE };
                DrawTextW(
                    dc,
                    t.as_ptr(),
                    t.len().min(i32::MAX as usize) as i32,
                    &mut rect,
                    flags,
                );
                if saved != 0 {
                    RestoreDC(dc, saved);
                }
                SelectObject(dc, old);
                DeleteObject(handle as _);
            }
            SceneItem::RichText {
                x,
                y,
                width,
                height,
                paragraphs,
            } => {
                let a = cv(Point { x: *x, y: *y });
                let b = cv(Point {
                    x: x + width,
                    y: y + height,
                });
                draw_rich_scene(dc, a, b, viewport.zoom, paragraphs);
            }
            SceneItem::VectorPath {
                segments,
                fill,
                stroke,
            } => {
                if segments.is_empty() || (fill.is_none() && stroke.is_none()) {
                    continue;
                }
                let saved = SaveDC(dc);
                if saved == 0 {
                    continue;
                }
                let brush = fill.map(|c| CreateSolidBrush(rgb(c)));
                let pen = stroke.map(|c| CreatePen(PS_SOLID, 1, rgb(c)));
                SelectObject(dc, brush.unwrap_or_else(|| GetStockObject(NULL_BRUSH)) as _);
                SelectObject(dc, pen.unwrap_or_else(|| GetStockObject(NULL_PEN)) as _);
                SetPolyFillMode(dc, ALTERNATE);
                if BeginPath(dc) != 0 {
                    for segment in segments {
                        match segment {
                            crate::PathSegment::Move(p) => {
                                let p = cv(*p);
                                MoveToEx(dc, p.x as i32, p.y as i32, null_mut());
                            }
                            crate::PathSegment::Line(p) => {
                                let p = cv(*p);
                                LineTo(dc, p.x as i32, p.y as i32);
                            }
                            crate::PathSegment::Cubic(a, b, c) => {
                                let points = [*a, *b, *c].map(|p| {
                                    let p = cv(p);
                                    POINT {
                                        x: p.x as i32,
                                        y: p.y as i32,
                                    }
                                });
                                PolyBezierTo(dc, points.as_ptr(), 3);
                            }
                            crate::PathSegment::Close => {
                                CloseFigure(dc);
                            }
                        }
                    }
                    if EndPath(dc) != 0 {
                        if fill.is_some() && stroke.is_some() {
                            StrokeAndFillPath(dc);
                        } else if fill.is_some() {
                            FillPath(dc);
                        } else {
                            StrokePath(dc);
                        }
                    } else {
                        AbortPath(dc);
                    }
                }
                RestoreDC(dc, saved);
                if let Some(brush) = brush {
                    DeleteObject(brush as _);
                }
                if let Some(pen) = pen {
                    DeleteObject(pen as _);
                }
            }
            SceneItem::Path {
                points,
                color,
                closed,
            } => {
                if let Some(first) = points.first() {
                    let pen = CreatePen(PS_SOLID, 1, rgb(*color));
                    let old = SelectObject(dc, pen as _);
                    let a = cv(*first);
                    MoveToEx(dc, a.x as i32, a.y as i32, null_mut());
                    for point in &points[1..] {
                        let p = cv(*point);
                        LineTo(dc, p.x as i32, p.y as i32);
                    }
                    if *closed {
                        LineTo(dc, a.x as i32, a.y as i32);
                    }
                    SelectObject(dc, old);
                    DeleteObject(pen as _);
                }
            }
            SceneItem::Image {
                x,
                y,
                width,
                height,
                rgba,
            } => {
                let p = cv(Point { x: *x, y: *y });
                draw_rgba(
                    dc,
                    p.x,
                    p.y,
                    *width as f64 * viewport.zoom,
                    *height as f64 * viewport.zoom,
                    *width,
                    *height,
                    rgba,
                );
            }
            SceneItem::ImageScaled {
                x,
                y,
                width,
                height,
                pixel_width,
                pixel_height,
                rgba,
            } => {
                let p = cv(Point { x: *x, y: *y });
                draw_rgba(
                    dc,
                    p.x,
                    p.y,
                    *width * viewport.zoom,
                    *height * viewport.zoom,
                    *pixel_width,
                    *pixel_height,
                    rgba,
                );
            }
        }
    }
}

unsafe fn draw_rich_scene(
    dc: HDC,
    a: crate::Point,
    b: crate::Point,
    zoom: f64,
    paragraphs: &[crate::SceneParagraph],
) {
    if b.x <= a.x || b.y <= a.y || !zoom.is_finite() || zoom <= 0.0 {
        return;
    }
    struct Segment {
        text: Vec<u16>,
        font: HFONT,
        color: [u8; 3],
        width: i32,
        height: i32,
    }
    let saved = SaveDC(dc);
    if saved == 0 {
        return;
    }
    IntersectClipRect(dc, a.x as i32, a.y as i32, b.x as i32, b.y as i32);
    SetBkMode(dc, TRANSPARENT as i32);
    let max_width = (b.x - a.x).floor().max(1.0) as i32;
    let mut y = a.y as i32;
    let mut fonts = Vec::new();
    for paragraph in paragraphs {
        let mut lines: Vec<Vec<Segment>> = vec![Vec::new()];
        let mut width = 0i32;
        let mut runs = paragraph.runs.clone();
        if paragraph.bullet {
            let style = runs.first().cloned().unwrap_or(crate::SceneRun {
                text: String::new(),
                font: crate::SceneFont {
                    family: "Arial".into(),
                    points: 12.0,
                    bold: false,
                    italic: false,
                    underline: false,
                },
                color: [0, 0, 0],
            });
            runs.insert(
                0,
                crate::SceneRun {
                    text: "• ".into(),
                    ..style
                },
            );
        }
        for run in &runs {
            if !run.font.points.is_finite() || run.font.points <= 0.0 {
                continue;
            }
            let family = wide(&crate::font_pack::family(&run.font.family));
            let size = (run.font.points * zoom).round().clamp(1.0, 32767.0) as i32;
            let font = CreateFontW(
                -size,
                0,
                0,
                0,
                if run.font.bold { 700 } else { 400 },
                run.font.italic as u32,
                run.font.underline as u32,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                DEFAULT_QUALITY as u32,
                DEFAULT_PITCH as u32,
                family.as_ptr(),
            );
            if font.is_null() {
                continue;
            }
            fonts.push(font);
            let old = SelectObject(dc, font as _);
            let mut metrics: TEXTMETRICW = zeroed();
            GetTextMetricsW(dc, &mut metrics);
            let height = metrics.tmHeight.max(1);
            for token in run.text.split_inclusive(char::is_whitespace) {
                let text = token.encode_utf16().collect::<Vec<_>>();
                if text.is_empty() {
                    continue;
                }
                let mut size: SIZE = zeroed();
                if GetTextExtentPoint32W(
                    dc,
                    text.as_ptr(),
                    text.len().min(i32::MAX as usize) as i32,
                    &mut size,
                ) == 0
                {
                    continue;
                }
                let token_width = size.cx.max(0);
                if width > 0 && width.saturating_add(token_width) > max_width {
                    lines.push(Vec::new());
                    width = 0;
                }
                lines.last_mut().unwrap().push(Segment {
                    text,
                    font,
                    color: run.color,
                    width: token_width,
                    height,
                });
                width = width.saturating_add(token_width);
            }
            SelectObject(dc, old);
        }
        for line in lines {
            let line_width = line.iter().map(|s| s.width).sum::<i32>();
            let line_height = line
                .iter()
                .map(|s| s.height)
                .max()
                .unwrap_or((12.0 * zoom).round().max(1.0) as i32);
            let mut x = a.x as i32
                + match paragraph.align {
                    crate::TextAlign::Left => 0,
                    crate::TextAlign::Center => (max_width - line_width).max(0) / 2,
                    crate::TextAlign::Right => (max_width - line_width).max(0),
                };
            for segment in line {
                let old = SelectObject(dc, segment.font as _);
                SetTextColor(
                    dc,
                    segment.color[0] as u32
                        | ((segment.color[1] as u32) << 8)
                        | ((segment.color[2] as u32) << 16),
                );
                TextOutW(
                    dc,
                    x,
                    y,
                    segment.text.as_ptr(),
                    segment.text.len().min(i32::MAX as usize) as i32,
                );
                SelectObject(dc, old);
                x = x.saturating_add(segment.width);
            }
            y = y.saturating_add(line_height);
            if y >= b.y as i32 {
                break;
            }
        }
        if y >= b.y as i32 {
            break;
        }
    }
    RestoreDC(dc, saved);
    for font in fonts {
        DeleteObject(font as _);
    }
}

/// Draw an RGBA raster over the existing destination using premultiplied alpha.
pub(super) unsafe fn draw_rgba(
    dc: HDC,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    pixel_width: u32,
    pixel_height: u32,
    rgba: &[u8],
) {
    let expected = (pixel_width as usize)
        .checked_mul(pixel_height as usize)
        .and_then(|n| n.checked_mul(4));
    if expected != Some(rgba.len())
        || pixel_width == 0
        || pixel_height == 0
        || pixel_width > i32::MAX as u32
        || pixel_height > i32::MAX as u32
        || !x.is_finite()
        || !y.is_finite()
        || !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
        || width > i32::MAX as f64
        || height > i32::MAX as f64
    {
        return;
    }
    let mut pixels = Vec::with_capacity(rgba.len());
    for p in rgba.chunks_exact(4) {
        let a = p[3] as u16;
        for v in [p[2], p[1], p[0]] {
            pixels.push(((v as u16 * a + 127) / 255) as u8);
        }
        pixels.push(p[3]);
    }
    let mut bmi: BITMAPINFO = zeroed();
    bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = pixel_width as i32;
    bmi.bmiHeader.biHeight = -(pixel_height as i32);
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;
    let memory = CreateCompatibleDC(dc);
    if memory.is_null() {
        return;
    }
    let mut bits = null_mut();
    let bitmap = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if bitmap.is_null() || bits.is_null() {
        if !bitmap.is_null() {
            DeleteObject(bitmap as _);
        }
        DeleteDC(memory);
        return;
    }
    std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len());
    let previous = SelectObject(memory, bitmap as _);
    AlphaBlend(
        dc,
        x as i32,
        y as i32,
        width.round().max(1.0) as i32,
        height.round().max(1.0) as i32,
        memory,
        0,
        0,
        pixel_width as i32,
        pixel_height as i32,
        BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        },
    );
    SelectObject(memory, previous);
    DeleteObject(bitmap as _);
    DeleteDC(memory);
}

unsafe fn selected_printer_name(handle: HGLOBAL) -> Result<String, String> {
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    if handle.is_null() {
        return Err("Printer identity is unavailable.".into());
    }
    let size = GlobalSize(handle);
    let data = GlobalLock(handle);
    if data.is_null() {
        return Err("Could not read printer identity.".into());
    }
    let result = (|| {
        if size < size_of::<DEVNAMES>() {
            return Err("Invalid printer identity.".into());
        }
        let names = &*(data as *const DEVNAMES);
        let start = usize::from(names.wDeviceOffset);
        let units = std::slice::from_raw_parts(data as *const u16, size / 2);
        let rest = units.get(start..).ok_or("Invalid printer name offset.")?;
        let end = rest
            .iter()
            .position(|&value| value == 0)
            .ok_or("Invalid printer name.")?;
        String::from_utf16(&rest[..end]).map_err(|error| error.to_string())
    })();
    GlobalUnlock(handle);
    result
}

unsafe fn printer_profile_key(name: &str, dc: HDC) -> Result<String, String> {
    let (dx, dy) = (
        GetDeviceCaps(dc, LOGPIXELSX as i32),
        GetDeviceCaps(dc, LOGPIXELSY as i32),
    );
    let (w, h) = (
        GetDeviceCaps(dc, PHYSICALWIDTH as i32),
        GetDeviceCaps(dc, PHYSICALHEIGHT as i32),
    );
    if dx <= 0 || dy <= 0 || w <= 0 || h <= 0 {
        return Err("Printer reported invalid paper dimensions.".into());
    }
    let width = (f64::from(w) * 25400.0 / f64::from(dx)).round() as i64;
    let height = (f64::from(h) * 25400.0 / f64::from(dy)).round() as i64;
    Ok(format!("{name}/{width}x{height}um"))
}

unsafe fn calibration_command(hwnd: HWND, id: u16) -> Result<(), String> {
    if id == TOGGLE_CALIBRATION {
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            let state = state.as_mut().unwrap();
            state.calibrate_print = !state.calibrate_print;
        });
        return Ok(());
    }
    if id == CALIBRATION_SHEET {
        let bytes = label42::calibration_pdf()?;
        if let Some(path) = dialog(hwnd, true, "pdf", "PDF calibration sheet", "*.pdf") {
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
            {
                return Err("Choose a file name ending in .pdf.".into());
            }
            suite42_core::write_new(&path, &bytes).map_err(|error| error.to_string())?;
        }
        return Ok(());
    }
    let mut chooser: PRINTDLGW = zeroed();
    chooser.lStructSize = size_of::<PRINTDLGW>() as u32;
    chooser.hwndOwner = hwnd;
    chooser.Flags = PD_RETURNDC | PD_NOSELECTION | PD_NOPAGENUMS;
    let accepted = PrintDlgW(&mut chooser) != 0;
    let name = selected_printer_name(chooser.hDevNames);
    let key = name
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|name| printer_profile_key(name, chooser.hDC));
    if !chooser.hDevMode.is_null() {
        GlobalFree(chooser.hDevMode);
    }
    if !chooser.hDevNames.is_null() {
        GlobalFree(chooser.hDevNames);
    }
    if !chooser.hDC.is_null() {
        DeleteDC(chooser.hDC);
    }
    if !accepted {
        return Ok(());
    }
    let (name, key) = (name?, key?);
    let root = crate::print_calibration::directory()?;
    let value = crate::print_calibration::load(&root, &key)?.unwrap_or_default();
    let request = crate::InputRequest {
        title: "Printer Calibration",
        fields: vec![
            (
                "Measured horizontal 100 mm line (mm)",
                format!("{:.5}", 100.0 / value.scale_x),
            ),
            (
                "Measured vertical 100 mm line (mm)",
                format!("{:.5}", 100.0 / value.scale_y),
            ),
            (
                "Horizontal offset (mm, right is positive)",
                value.offset_x.to_string(),
            ),
            (
                "Vertical offset (mm, down is positive)",
                value.offset_y.to_string(),
            ),
        ],
    };
    let Some(fields) = crate::prompt::show(hwnd, &request) else {
        return Ok(());
    };
    let values = fields
        .iter()
        .map(|value| {
            value
                .trim()
                .parse::<f64>()
                .map_err(|_| "Enter measurements in millimetres.".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let correction = crate::print_calibration::PrintCorrection::measured(
        values[0], values[1], values[2], values[3],
    )?;
    crate::print_calibration::save(&root, &key, correction)?;
    msg(hwnd, &format!("Calibration saved for {name}. Turn on Use Saved Printer Calibration to apply it when printing."), MB_OK | MB_ICONINFORMATION);
    Ok(())
}

unsafe fn apply_rich_print_correction(
    dc: HDC,
    correction: crate::print_calibration::PrintCorrection,
    physical: (i32, i32),
    dpi: (i32, i32),
) -> Result<i32, String> {
    let saved = SaveDC(dc);
    if saved == 0 {
        return Err("Could not save print device state.".into());
    }
    if correction == crate::print_calibration::PrintCorrection::default() {
        return Ok(saved);
    }
    let (x, y) = correction.device_origin((0, 0), physical, dpi);
    let transform = XFORM {
        eM11: correction.scale_x as f32,
        eM12: 0.0,
        eM21: 0.0,
        eM22: correction.scale_y as f32,
        eDx: x as f32,
        eDy: y as f32,
    };
    if SetGraphicsMode(dc, GM_ADVANCED) == 0 || SetWorldTransform(dc, &transform) == 0 {
        RestoreDC(dc, saved);
        return Err("The printer does not support calibrated text output.".into());
    }
    Ok(saved)
}

/// Print explicit page coordinates against the selected printer's physical geometry.
pub(super) unsafe fn print_job(hwnd: HWND, job: &crate::PrintJob) -> Result<(), String> {
    use windows_sys::Win32::Storage::Xps::{
        AbortDoc, EndDoc, EndPage, StartDocW, StartPage, DOCINFOW,
    };
    let geometries: Vec<crate::PrintGeometry> = match job {
        crate::PrintJob::ActualSizePdf(bytes) | crate::PrintJob::FitPdf(bytes) => {
            let source = crate::pdfium::Document::open(
                bytes.clone(),
                &std::sync::atomic::AtomicBool::new(false),
            )?;
            (0..source.page_count())
                .map(|index| {
                    source.dimensions(index).map(|(w, h)| crate::PrintGeometry {
                        width_twips: (w * 20.).round() as i32,
                        height_twips: (h * 20.).round() as i32,
                        margin_left_twips: 0,
                        margin_right_twips: 0,
                        margin_top_twips: 0,
                        margin_bottom_twips: 0,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?
        }
        crate::PrintJob::Scenes(pages) | crate::PrintJob::ActualSizeScenes(pages) => {
            pages.iter().map(|p| p.geometry).collect()
        }
        crate::PrintJob::RichText(g) => vec![g.geometry],
    };
    if geometries.is_empty() || geometries.iter().any(|g| !g.valid()) {
        return Err("Invalid or empty print page geometry".into());
    }
    let mut dialog: PRINTDLGW = zeroed();
    dialog.lStructSize = size_of::<PRINTDLGW>() as u32;
    dialog.hwndOwner = hwnd;
    let pdf_job = matches!(
        job,
        crate::PrintJob::ActualSizePdf(_) | crate::PrintJob::FitPdf(_)
    );
    if pdf_job {
        dialog.Flags = PD_RETURNDEFAULT;
        let _ = PrintDlgW(&mut dialog);
        // Label PDFs are A4. Change this job's default paper without changing system printer preferences.
        if matches!(job, crate::PrintJob::ActualSizePdf(_))
            && geometries.iter().all(|g| {
                (g.width_twips - 11906).abs() <= 20 && (g.height_twips - 16838).abs() <= 20
            })
            && !dialog.hDevMode.is_null()
            && GlobalSize(dialog.hDevMode) >= size_of::<DEVMODEW>()
        {
            let mode = GlobalLock(dialog.hDevMode).cast::<DEVMODEW>();
            if !mode.is_null() {
                if (*mode).dmSize as usize >= size_of::<DEVMODEW>() {
                    (*mode).dmFields = ((*mode).dmFields & !(DM_PAPERLENGTH | DM_PAPERWIDTH))
                        | DM_PAPERSIZE
                        | DM_ORIENTATION;
                    (*mode).Anonymous1.Anonymous1.dmPaperSize = DMPAPER_A4 as i16;
                    (*mode).Anonymous1.Anonymous1.dmOrientation = DMORIENT_PORTRAIT as i16;
                }
                GlobalUnlock(dialog.hDevMode);
            }
        }
        dialog.nMinPage = 1;
        dialog.nMaxPage = geometries.len() as u16;
        dialog.nFromPage = 1;
        dialog.nToPage = dialog.nMaxPage;
    }
    dialog.Flags = PD_RETURNDC
        | PD_NOSELECTION
        | PD_USEDEVMODECOPIESANDCOLLATE
        | if pdf_job { 0 } else { PD_NOPAGENUMS };
    dialog.nCopies = 1;
    let accepted = PrintDlgW(&mut dialog) != 0;
    let printer_name = selected_printer_name(dialog.hDevNames);
    if !dialog.hDevMode.is_null() {
        GlobalFree(dialog.hDevMode);
    }
    if !dialog.hDevNames.is_null() {
        GlobalFree(dialog.hDevNames);
    }
    if !accepted {
        let error = CommDlgExtendedError();
        if error != 0 {
            return Err(format!("Print dialog failed (Windows code {error})"));
        }
        return Ok(());
    }
    let dc = dialog.hDC;
    if dc.is_null() {
        return Err("Printer did not return a device context".into());
    }
    let caps = |v| GetDeviceCaps(dc, v as i32);
    let (dpi_x, dpi_y) = (caps(LOGPIXELSX), caps(LOGPIXELSY));
    let (width, height) = (caps(PHYSICALWIDTH), caps(PHYSICALHEIGHT));
    let (offset_x, offset_y) = (caps(PHYSICALOFFSETX), caps(PHYSICALOFFSETY));
    let (print_w, print_h) = (caps(HORZRES), caps(VERTRES));
    if dpi_x <= 0
        || dpi_y <= 0
        || width <= 0
        || height <= 0
        || offset_x < 0
        || offset_y < 0
        || print_w <= 0
        || print_h <= 0
    {
        DeleteDC(dc);
        return Err("Printer reported invalid dimensions".into());
    }
    let correction = if STATE.with(|state| state.borrow().as_ref().unwrap().calibrate_print) {
        let result = printer_name.and_then(|name| {
            let key = printer_profile_key(&name, dc)?;
            crate::print_calibration::load(&crate::print_calibration::directory()?, &key)?
                .ok_or_else(|| "No calibration is saved for this printer and paper. Configure it before enabling calibration.".into())
        });
        match result {
            Ok(correction) => correction,
            Err(error) => {
                DeleteDC(dc);
                return Err(error);
            }
        }
    } else {
        crate::print_calibration::PrintCorrection::default()
    };
    let twips = |pixels: i32, dpi: i32| (i64::from(pixels) * 1440 / i64::from(dpi)) as i32;
    let paper = crate::PrintGeometry {
        width_twips: twips(width, dpi_x),
        height_twips: twips(height, dpi_y),
        margin_left_twips: twips(offset_x, dpi_x),
        margin_top_twips: twips(offset_y, dpi_y),
        margin_right_twips: twips((width - offset_x - print_w).max(0), dpi_x),
        margin_bottom_twips: twips((height - offset_y - print_h).max(0), dpi_y),
    };
    // A page that does not match the selected paper is reflowed onto it (rich text) or
    // shrunk to fit and centred (scenes, below) rather than refused: the Windows print
    // dialog offers no margins, and the default paper often differs from the document's.
    let reflowed;
    let job = match job {
        crate::PrintJob::RichText(rich) if !rich.geometry.fits_paper(paper) => {
            let mut rich = rich.clone();
            rich.geometry = rich.geometry.reflowed_onto(paper);
            if !rich.geometry.valid() {
                DeleteDC(dc);
                return Err("The selected paper is too small for this document's margins".into());
            }
            reflowed = crate::PrintJob::RichText(rich);
            &reflowed
        }
        _ => job,
    };
    // Keep embedded fonts and PDF resources alive until EndDoc has finished spooling.
    let pdf_document =
        if let crate::PrintJob::ActualSizePdf(bytes) | crate::PrintJob::FitPdf(bytes) = job {
            match crate::pdfium::Document::open(
                bytes.clone(),
                &std::sync::atomic::AtomicBool::new(false),
            ) {
                Ok(document) => Some(document),
                Err(error) => {
                    DeleteDC(dc);
                    return Err(error);
                }
            }
        } else {
            None
        };
    let title = wide("off42 document");
    let file_output = wide("FILE:");
    let info = DOCINFOW {
        cbSize: size_of::<DOCINFOW>() as i32,
        lpszDocName: title.as_ptr(),
        lpszOutput: if dialog.Flags & PD_PRINTTOFILE != 0 {
            file_output.as_ptr()
        } else {
            null()
        },
        ..zeroed()
    };
    if StartDocW(dc, &info) <= 0 {
        DeleteDC(dc);
        return Err("Could not start print job".into());
    }
    let result: Result<(), String> = (|| match job {
        crate::PrintJob::ActualSizePdf(_) | crate::PrintJob::FitPdf(_) => {
            let source = pdf_document
                .as_ref()
                .ok_or("PDF print document is unavailable")?;
            let (first, last) = if dialog.Flags & PD_PAGENUMS != 0 {
                (dialog.nFromPage as usize, dialog.nToPage as usize)
            } else {
                (1, source.page_count())
            };
            if first == 0 || last < first || last > source.page_count() {
                return Err("Invalid PDF print page range".into());
            }
            for index in first - 1..last {
                let (w, h) = source.dimensions(index)?;
                let destination = crate::pdf_print_layout::destination(
                    (w, h),
                    (width, height),
                    (dpi_x, dpi_y),
                    (offset_x, offset_y),
                    matches!(job, crate::PrintJob::FitPdf(_)),
                    correction,
                )?;
                if StartPage(dc) <= 0 {
                    return Err("Could not start PDF print page".into());
                }
                let saved = SaveDC(dc);
                if saved == 0 {
                    return Err("Could not save PDF print device state".into());
                }
                let painted = source.print_page(index, dc, destination);
                RestoreDC(dc, saved);
                painted?;
                if EndPage(dc) <= 0 {
                    return Err("Could not finish PDF print page".into());
                }
            }
            Ok(())
        }
        crate::PrintJob::Scenes(pages) | crate::PrintJob::ActualSizeScenes(pages) => {
            for page in pages {
                if StartPage(dc) <= 0 {
                    return Err("Could not start print page".into());
                }
                let saved = SaveDC(dc);
                if saved == 0 {
                    return Err("Could not save print device state".into());
                }
                let ox = (i64::from(page.geometry.margin_left_twips) * i64::from(dpi_x) / 1440)
                    as i32
                    - offset_x;
                let oy = (i64::from(page.geometry.margin_top_twips) * i64::from(dpi_y) / 1440)
                    as i32
                    - offset_y;
                let clip_w = (page.geometry.width_twips
                    - page.geometry.margin_left_twips
                    - page.geometry.margin_right_twips)
                    / 20;
                let clip_h = (page.geometry.height_twips
                    - page.geometry.margin_top_twips
                    - page.geometry.margin_bottom_twips)
                    / 20;
                // Points to device pixels at `scale`; 1000x extents keep the scale precise.
                let content = (
                    f64::from(clip_w) * f64::from(dpi_x) / 72.0,
                    f64::from(clip_h) * f64::from(dpi_y) / 72.0,
                );
                let (scale, ox, oy) = if matches!(job, crate::PrintJob::ActualSizeScenes(_)) {
                    (1.0, ox, oy)
                } else {
                    crate::fit_print_content(content, (ox, oy), (print_w, print_h))
                };
                let (ox, oy) =
                    correction.device_origin((ox, oy), (offset_x, offset_y), (dpi_x, dpi_y));
                SetMapMode(dc, MM_ANISOTROPIC);
                SetWindowExtEx(dc, 72_000, 72_000, null_mut());
                SetViewportExtEx(
                    dc,
                    (f64::from(dpi_x) * scale * correction.scale_x * 1000.0).round() as i32,
                    (f64::from(dpi_y) * scale * correction.scale_y * 1000.0).round() as i32,
                    null_mut(),
                );
                SetViewportOrgEx(dc, ox, oy, null_mut());
                IntersectClipRect(dc, 0, 0, clip_w, clip_h);
                let mut scene = page.scene.clone();
                scene.viewport = crate::Viewport::default();
                if GetDeviceCaps(dc, SHADEBLENDCAPS as i32) & SB_PIXEL_ALPHA as i32 == 0 {
                    crate::scene_transform::print_flattened(
                        dc,
                        clip_w,
                        clip_h,
                        ((f64::from(dpi_x.min(dpi_y)) * scale).round() as i32).max(1),
                        |memory, zoom| {
                            scene.viewport.zoom = zoom;
                            draw_scene(memory, &scene);
                        },
                    )?;
                } else {
                    draw_scene(dc, &scene);
                }
                RestoreDC(dc, saved);
                if EndPage(dc) <= 0 {
                    return Err("Could not finish print page".into());
                }
            }
            Ok(())
        }
        crate::PrintJob::RichText(job) => {
            let original = STATE.with(|s| s.borrow().as_ref().unwrap().edit);
            let (edit, temporary) = crate::rich_notes::temporary_edit(original, job)?;
            let ox = (i64::from(offset_x) * 1440 / i64::from(dpi_x)) as i32;
            let oy = (i64::from(offset_y) * 1440 / i64::from(dpi_y)) as i32;
            let result = (|| {
                if job.notes.is_empty() {
                    let pages = crate::rich_print::paginate(edit, dc, job.geometry, (ox, oy))?;
                    for (page, (start, end)) in pages.iter().copied().enumerate() {
                        if StartPage(dc) <= 0 {
                            return Err("Could not start print page".into());
                        }
                        let saved = apply_rich_print_correction(
                            dc,
                            correction,
                            (offset_x, offset_y),
                            (dpi_x, dpi_y),
                        )?;
                        if crate::rich_print::body(edit, dc, job.geometry, (ox, oy), start) != end {
                            return Err("Print pagination changed while rendering".into());
                        }
                        crate::rich_print::decorations(
                            dc,
                            job,
                            (offset_x, offset_y),
                            page,
                            pages.len(),
                        )?;
                        RestoreDC(dc, saved);
                        if EndPage(dc) <= 0 {
                            return Err("Could not finish print page".into());
                        }
                    }
                } else {
                    let layout = crate::rich_notes::paginate(edit, dc, job, (ox, oy))?;
                    for page in 0..layout.pages.len() {
                        if StartPage(dc) <= 0 {
                            return Err("Could not start print page".into());
                        }
                        let saved = apply_rich_print_correction(
                            dc,
                            correction,
                            (offset_x, offset_y),
                            (dpi_x, dpi_y),
                        )?;
                        crate::rich_notes::draw_page(
                            edit,
                            dc,
                            job,
                            &layout,
                            page,
                            (ox, oy),
                            (offset_x, offset_y),
                        )?;
                        RestoreDC(dc, saved);
                        if EndPage(dc) <= 0 {
                            return Err("Could not finish print page".into());
                        }
                    }
                }
                Ok(())
            })();
            crate::rich_print::release(edit);
            if temporary {
                DestroyWindow(edit);
            }
            result
        }
    })();
    let final_result = match result {
        Ok(()) => {
            if EndDoc(dc) > 0 {
                Ok(())
            } else {
                Err("Could not finish print job".into())
            }
        }
        Err(e) => {
            AbortDoc(dc);
            Err(e)
        }
    };
    DeleteDC(dc);
    final_result
}

pub(super) fn grid_snapshot() -> Option<crate::grid::Snapshot> {
    STATE.with(|s| {
        let s = s.borrow();
        let s = s.as_ref()?;
        let rows=s.sparse_grid.clone().or_else(||s.grid_cache.clone().and_then(crate::SparseTable::from_dense))?;
        let cols=rows.columns();
        let (widths,heights)=s.app.grid_axes().unwrap_or_else(||(
            crate::GridAxis::new(cols,0,(0..cols).map(|c|(c,s.app.grid_column_width(c))).collect()).unwrap(),
            crate::GridAxis::new(rows.len(),0,(0..rows.len()).map(|r|(r,s.app.grid_row_height(r))).collect()).unwrap()
        ));
        // View › Zoom: the grid is laid out at the zoomed sizes, so hit-testing and scrolling follow.
        let zoom=if s.app.zoom_level().is_none(){s.zoom.unwrap_or(1.0)}else{1.0};
        let (widths,heights)=(widths.scaled(zoom),heights.scaled(zoom));
        let mut pictures=s.app.grid_pictures();
        for picture in &mut pictures{picture.offset_x*=zoom;picture.offset_y*=zoom;picture.width*=zoom;picture.height*=zoom;}
        Some(crate::grid::Snapshot {
            identity: s.app.grid_view_identity(),
            rows,
            widths,
            heights,
            selected: s.app.selected_cell(),
            range: s.app.grid_selection(),
            frozen: s.app.grid_frozen_panes(),
            readonly: s.app.text_readonly(),
            clipboard: s.app.grid_clipboard_commands(),
            choice: s.app.grid_choice_command(),
            pictures,
        })
    })
}
pub(super) fn grid_row_label(row:usize)->String {
    STATE.with(|s|s.borrow().as_ref().map_or_else(String::new,|s|s.app.grid_row_label(row)))
}
pub(super) fn grid_extend_view(row:usize,col:usize)->bool {
    STATE.with(|state| {
        let mut state=state.borrow_mut();let Some(state)=state.as_mut()else{return false};
        if !state.app.extend_grid_view(row,col){return false}
        state.sparse_grid=state.app.sparse_table();true
    })
}
pub(super) fn grid_style(row: usize, col: usize) -> Option<crate::GridCellStyle> {
    STATE.with(|s| s.borrow().as_ref()?.app.grid_cell_style(row, col))
}
pub(super) fn grid_editor_text() -> String {
    STATE.with(|s| {
        s.borrow()
            .as_ref()
            .map_or_else(String::new, |s| s.app.text())
    })
}
pub(super) unsafe fn grid_select(row: usize, col: usize) {
    grid_select_range(
        crate::GridRange {
            top: row,
            left: col,
            bottom: row,
            right: col,
        },
        (row, col),
    )
}
pub(super) unsafe fn grid_select_range(range: crate::GridRange, focus: (usize, usize)) {
    STATE.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            s.app.select_grid_picture(None);
            s.app.select_grid_range_with_focus(range, focus)
        }
    });
    refresh();
}
pub(super) unsafe fn grid_select_picture(id: Option<u64>) {
    STATE.with(|state| {
        if let Some(state) = state.borrow_mut().as_mut() {
            state.app.select_grid_picture(id);
        }
    });
    refresh();
}
pub(super) unsafe fn grid_move_picture(id: u64, dx: f64, dy: f64) {
    let (dx, dy) = (dx / grid_zoom(), dy / grid_zoom());
    let (hwnd, result) = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let state = state.as_mut().unwrap();
        (state.hwnd, state.app.move_grid_picture(id, dx, dy))
    });
    if let Err(error) = result {
        msg(hwnd, &error, MB_OK | MB_ICONERROR);
    }
    refresh();
}
pub(super) unsafe fn grid_picture_command(delete: bool) -> bool {
    let target = STATE.with(|state| {
        let state = state.borrow();
        let state = state.as_ref()?;
        if !state
            .app
            .grid_pictures()
            .iter()
            .any(|picture| picture.selected)
        {
            return None;
        }
        let commands = state.app.grid_picture_commands()?;
        Some((state.hwnd, if delete { commands.1 } else { commands.0 }))
    });
    if let Some((hwnd, id)) = target {
        command(hwnd, id, 0);
        return true;
    }
    false
}
pub(super) unsafe fn grid_resize(row: bool, index: usize, pixels: u16) {
    cancel_pending_open();
    // The grid measures in zoomed pixels; the app keeps 100 % sizes.
    let pixels = (f64::from(pixels) / grid_zoom()).round().clamp(0.0, f64::from(u16::MAX)) as u16;
    let (window, result) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut().unwrap();
        let result = if row {
            s.app.resize_grid_row(index, pixels)
        } else {
            s.app.resize_grid_column(index, pixels)
        };
        (s.hwnd, result)
    });
    if let Err(e) = result {
        msg(window, &e, MB_OK | MB_ICONERROR);
    }
    refresh();
}
pub(super) fn formula_bar_hwnd() -> Option<HWND> {
    STATE.with(|s| {
        let s = s.borrow();
        let st = s.as_ref()?;
        (st.app.uses_custom_grid() && !st.edit.is_null()).then_some(st.edit)
    })
}

pub(super) fn sheet_list_hwnd() -> Option<HWND> {
    STATE.with(|s| {
        let s = s.borrow();
        let st = s.as_ref()?;
        (st.app.uses_custom_grid() && st.app.grid_sheets().is_some() && !st.list.is_null())
            .then_some(st.list)
    })
}

pub(super) fn grid_sheets() -> Option<(Vec<String>, usize)> {
    STATE.with(|s| s.borrow().as_ref()?.app.grid_sheets())
}

pub(super) unsafe fn grid_select_sheet_preview(sheet: usize) {
    let (table, list) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let st = s.as_mut().unwrap();
        st.app.select_grid_sheet(sheet);
        st.sparse_grid = st
            .app
            .sparse_table()
            .or_else(|| st.app.table().and_then(crate::SparseTable::from_dense));
        (st.table, st.list)
    });
    let prev = REFRESHING.with(|x| x.replace(true));
    if !list.is_null() {
        SendMessageW(list, LB_SETCURSEL, sheet, 0);
    }
    REFRESHING.with(|x| x.set(prev));
    if !table.is_null() {
        crate::grid::refresh(table);
    }
}

pub(super) unsafe fn grid_sync_formula_bar_preview(text: &str) {
    let (hwnd, edit) = STATE.with(|s| {
        let s = s.borrow();
        let st = s.as_ref().unwrap();
        (st.hwnd, st.edit)
    });
    if !edit.is_null() {
        let prev = REFRESHING.with(|x| x.replace(true));
        SetWindowTextW(edit, wide(text).as_ptr());
        REFRESHING.with(|x| x.set(prev));
    }
    InvalidateRect(hwnd, null(), 0);
}

pub(super) unsafe fn grid_apply_formula_bar_live(text: &str) {
    let origin = STATE.with(|s| {
        s.borrow()
            .as_ref()
            .and_then(|st| st.app.uses_custom_grid().then_some(st.table))
            .filter(|t| !t.is_null())
            .and_then(|t| crate::grid::formula_origin(t))
    });
    let (hwnd, table) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let st = s.as_mut().unwrap();
        let cur_sheet = st.app.grid_sheets().map(|(_, cur)| cur);
        if let (Some((orig_sheet, (or, oc))), Some(cur_sheet)) = (origin, cur_sheet) {
            if orig_sheet != cur_sheet {
                st.app.select_grid_sheet(orig_sheet);
                st.app.select_cell(or, oc);
                let _ = st.app.edit(text.to_string());
                st.app.select_grid_sheet(cur_sheet);
            } else {
                let _ = st.app.edit(text.to_string());
            }
        } else {
            let _ = st.app.edit(text.to_string());
        }
        st.sparse_grid = st
            .app
            .sparse_table()
            .or_else(|| st.app.table().and_then(crate::SparseTable::from_dense));
        (st.hwnd, st.table)
    });
    if !table.is_null() {
        crate::grid::refresh(table);
    }
    update_caption();
    InvalidateRect(hwnd, null(), 0);
}

pub(super) unsafe fn grid_commit_at(
    origin: Option<(usize, (usize, usize))>,
    value: String,
) -> bool {
    cancel_pending_open();
    let (window, result) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut().unwrap();
        if let Some((orig_sheet, (or, oc))) = origin {
            if s.app.grid_sheets().is_some() {
                s.app.select_grid_sheet(orig_sheet);
            }
            s.app.select_cell(or, oc);
        }
        (s.hwnd, s.app.edit(value))
    });
    match result {
        Ok(()) => {
            refresh();
            true
        }
        Err(e) => {
            msg(window, &e, MB_OK | MB_ICONERROR);
            false
        }
    }
}

pub(super) unsafe fn grid_commit(value: String) -> bool {
    grid_commit_at(None, value)
}

pub(super) unsafe fn report_event(owner: HWND, id: u16, event: crate::ReportEvent) -> bool {
    let result = STATE.with(|s| {
        s.borrow_mut()
            .as_mut()
            .ok_or_else(|| "Document is unavailable".to_string())
            .and_then(|s| s.app.report_event(id, event))
    });
    match result {
        Ok(()) => {
            refresh();
            true
        }
        Err(error) => {
            msg(owner, &error, MB_OK | MB_ICONERROR);
            false
        }
    }
}

// OFF42 window chrome: title row, toolbar strip, panels, formula bar, sheet tabs and slide strip.
// Child controls stay native (menu bar, buttons, list box, edit); the host paints them in the shared style.

unsafe fn window_text(h: HWND) -> String {
    let n = GetWindowTextLengthW(h).max(0) as usize;
    let mut b = vec![0u16; n + 1];
    let copied = GetWindowTextW(h, b.as_mut_ptr(), b.len() as i32).max(0) as usize;
    String::from_utf16_lossy(&b[..copied.min(n)])
}

unsafe fn save_pill_width(hwnd: HWND, button: HWND) -> i32 {
    let dpi = GetDpiForWindow(hwnd) as i32;
    let font = crate::chrome::font(crate::chrome::scale(dpi, crate::chrome::BODY), 600);
    crate::chrome::measure(button, font, &window_text(button)).cx + crate::chrome::scale(dpi, 16 + 18 + 8 + 20)
}

/// Height of one side-list row: slide thumbnails, sheet tabs or text rows.
unsafe fn list_item_height(hwnd: HWND) -> i32 {
    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
    let px = |v: i32| crate::chrome::scale(dpi, v);
    let mode = STATE.with(|s| {
        s.try_borrow().ok().and_then(|s| {
            s.as_ref().map(|s| (s.app.list_thumbnail_size(), s.app.uses_custom_grid() && s.app.grid_sheets().is_some()))
        })
    });
    match mode {
        Some((Some((width, height)), _)) if width > 0.0 && height > 0.0 => {
            let thumb = f64::from(px(212 - 30 - 14));
            (thumb * height / width).round() as i32 + px(16)
        }
        Some((_, true)) => px(36),
        _ => px(28),
    }
}

/// Interface fonts for chrome controls at the window's DPI. Rich text and the sheet grid keep theirs.
unsafe fn apply_fonts(h: HWND) {
    let dpi = GetDpiForWindow(h).max(96) as i32;
    let px = |v: i32| crate::chrome::scale(dpi, v);
    let body = crate::chrome::font(px(crate::chrome::BODY), 400) as usize;
    let small = crate::chrome::font(px(crate::chrome::SMALL), 400) as usize;
    let Some((list, table, edit, status, name_box, buttons, rich, custom_grid)) = STATE.with(|s| {
        s.borrow().as_ref().map(|s| {
            let mut buttons: Vec<HWND> = s.toolbar.iter().map(|&(_, b)| b).collect();
            buttons.extend([s.toolbar_more, s.save_button, s.sheet_add, s.toolbar_primary]);
            (s.list, s.table, s.edit, s.status, s.name_box, buttons, s.app.uses_rich_edit(), s.app.uses_custom_grid())
        })
    }) else {
        return;
    };
    SendMessageW(list, WM_SETFONT, small, 1);
    SendMessageW(status, WM_SETFONT, small, 1);
    if !name_box.is_null() {
        SendMessageW(name_box, WM_SETFONT, small, 1);
    }
    for button in buttons.into_iter().filter(|b| !b.is_null()) {
        SendMessageW(button, WM_SETFONT, body, 1);
    }
    if !custom_grid {
        SendMessageW(table, WM_SETFONT, small, 1);
    }
    if !rich {
        SendMessageW(edit, WM_SETFONT, body, 1);
    }
    SendMessageW(list, LB_SETITEMHEIGHT, 0, list_item_height(h) as isize);
}

fn app_accent(s: &State) -> crate::chrome::Rgb {
    crate::chrome::accent(s.app.name())
}

/// The running app's accent, for panes that do not hold the app state (the inspector).
pub(crate) fn current_accent() -> crate::chrome::Rgb {
    STATE.with(|s| s.try_borrow().ok().and_then(|s| s.as_ref().map(app_accent))).unwrap_or_else(|| crate::chrome::accent(""))
}

/// Background, title row, toolbar strip, separators and formula bar of the main window.
unsafe fn paint_main(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut client: RECT = zeroed();
    GetClientRect(hwnd, &mut client);
    let (width, height) = (client.right.max(1), client.bottom.max(1));
    let memory = CreateCompatibleDC(dc);
    let bitmap = CreateCompatibleBitmap(dc, width, height);
    if memory.is_null() || bitmap.is_null() {
        crate::chrome::fill(dc, &client, crate::chrome::palette().background);
    } else {
        let previous = SelectObject(memory, bitmap);
        paint_chrome(hwnd, memory, client);
        BitBlt(dc, 0, 0, width, height, memory, 0, 0, SRCCOPY);
        SelectObject(memory, previous);
    }
    if !bitmap.is_null() {
        DeleteObject(bitmap);
    }
    if !memory.is_null() {
        DeleteDC(memory);
    }
    EndPaint(hwnd, &ps);
}

struct TitleView {
    frame: ChromeFrame,
    presenting: bool,
    app: &'static str,
    caption: Option<String>,
    table: HWND,
}

/// What the window chrome paints; the file name and its state are the title row's and the status bar's.
unsafe fn title_view(_hwnd: HWND) -> Option<TitleView> {
    STATE.with(|s| {
        let s = s.try_borrow().ok()?;
        let s = s.as_ref()?;
        Some(TitleView { frame: s.frame.clone(), presenting: s.app.presentation_size().is_some(), app: s.app.name(), caption: s.app.toolbar_caption(), table: s.table })
    })
}

unsafe fn paint_chrome(hwnd: HWND, dc: HDC, client: RECT) {
    use crate::chrome::{self as ui, scale};
    let p = ui::palette();
    ui::fill(dc, &client, p.background);
    let Some(view) = title_view(hwnd) else { return };
    if view.presenting {
        return;
    }
    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
    let px = |v: i32| scale(dpi, v);
    let accent = ui::accent(view.app);
    let title = view.frame.title;
    if title.bottom > title.top {
        // The one title row: app icon, then the menus, the centred title and the caption buttons (`title_bar`).
        draw_app_mark(dc, RECT { left: px(12), top: px(10), right: px(12) + px(18), bottom: px(10) + px(21) }, accent, view.app);
        crate::title_bar::paint(hwnd, dc, client.right);
    }
    // The tool strip is flat, with a line under it (and under the title row when there is no strip).
    let under = view.frame.strip.map_or(title.bottom, |s| s.bottom - 1);
    ui::fill(dc, &RECT { left: 0, top: under, right: client.right, bottom: under + 1 }, p.separator);
    if let Some(line) = view.frame.inspector_line {
        ui::fill(dc, &line, p.separator);
    }
    if let Some(line) = view.frame.status_line {
        ui::fill(dc, &line, p.separator);
    }
    if let Some(strip) = view.frame.strip {
        ui::fill(dc, &RECT { left: strip.left, top: strip.top, right: strip.right, bottom: strip.bottom - 1 }, p.strip);
        let (group_fill, group_line) = ui::tool_group(&p);
        let radius = ui::RADIUS_CHIP * f64::from(dpi) / 96.0;
        for group in &view.frame.groups {
            let (w, h) = (f64::from(group.right - group.left), f64::from(group.bottom - group.top));
            ui::paint(dc, *group, group_line, 255, |s| s.round_rect(0.0, 0.0, w, h, radius));
            let one = f64::from(dpi) / 96.0;
            ui::paint(dc, *group, group_fill, 255, |s| s.round_rect(one, one, w - 2.0 * one, h - 2.0 * one, radius - one));
        }
        if let (Some(area), Some(caption)) = (view.frame.caption, &view.caption) {
            ui::text(dc, area, caption, p.secondary, ui::font(px(ui::SMALL), 400), DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
        }
    }
    if let Some(line) = view.frame.sidebar_line {
        ui::fill(dc, &line, p.separator);
    }
    if let Some(formula) = view.frame.formula {
        let field = if crate::theme::is_dark() { crate::theme::FIELD } else { [255; 3] };
        ui::fill(dc, &formula, field);
        ui::fill(dc, &RECT { bottom: formula.top + 1, ..formula }, p.separator);
        ui::fill(dc, &RECT { top: formula.bottom - 1, ..formula }, p.separator);
        if let Some(name) = view.frame.name_box {
            ui::fill(dc, &RECT { left: name.right, top: name.top, right: name.right + 1, bottom: name.bottom }, p.separator);
            ui::fill(dc, &RECT { left: px(128), top: name.top, right: px(128) + 1, bottom: name.bottom }, p.separator);
            // The cell or range itself is the native name-box control laid over this field.
            let fx_active = !view.table.is_null() && crate::grid::is_formula_editing(view.table);
            let body = ui::font(px(ui::SMALL), if fx_active { 600 } else { 400 });
            let fx_color = if fx_active { ui::accent(view.app) } else { p.secondary };
            ui::text(dc, RECT { left: name.right, right: px(128), ..name }, "fx", fx_color, body, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        }
    }
    if let Some(line) = view.frame.footer_line {
        ui::fill(dc, &line, p.separator);
    }
    // Status chip in the sheet-tab bar: a rounded pill behind the native static that carries its text.
    if let Some(chip) = view.frame.status_chip {
        let (w, h) = (f64::from(chip.right - chip.left), f64::from(chip.bottom - chip.top));
        let radius = (ui::RADIUS_CHIP * f64::from(dpi) / 96.0).min(h / 2.0);
        ui::paint(dc, chip, p.strip, 255, |s| s.round_rect(0.0, 0.0, w, h, radius));
    }
}

/// App mark in the title row: the accent sheet with a folded corner and the app's sign, as in the web app.
unsafe fn draw_app_mark(dc: HDC, area: RECT, accent: crate::chrome::Rgb, app: &str) {
    use crate::chrome as ui;
    let s = f64::from(area.right - area.left) / 28.0;
    let at = |x: f64, y: f64| (x * s, y * s - 2.0 * s);
    ui::paint(dc, area, accent, 255, |c| c.polygon(&[at(3.0, 2.0), at(18.0, 2.0), at(25.0, 9.0), at(25.0, 32.0), at(3.0, 32.0)]));
    ui::paint(dc, area, ui::mix(accent, [255; 3], 0.55), 255, |c| c.polygon(&[at(18.0, 2.0), at(18.0, 9.0), at(25.0, 9.0)]));
    let width = 1.9 * s;
    ui::paint(dc, area, [255; 3], 255, |c| match app {
        "XLS42" => {
            c.stroke(&[at(7.5, 15.0), at(20.5, 15.0), at(20.5, 26.0), at(7.5, 26.0)], width, true);
            c.stroke(&[at(7.5, 20.5), at(20.5, 20.5)], width, false);
            c.stroke(&[at(14.0, 15.0), at(14.0, 26.0)], width, false);
        }
        "PPT42" => {
            c.stroke(&[at(7.5, 15.0), at(20.5, 15.0), at(20.5, 24.0), at(7.5, 24.0)], width, true);
            c.stroke(&[at(10.0, 28.0), at(18.0, 28.0)], width, false);
        }
        "IMG42" => {
            c.circle(at(17.5, 15.5).0, at(17.5, 15.5).1, 2.0 * s);
            c.stroke(&[at(6.5, 27.0), at(11.5, 20.0), at(15.0, 24.0), at(17.0, 22.0), at(21.5, 27.0)], width, false);
        }
        "SCN42" => {
            c.stroke(&[at(8.0, 16.0), at(20.0, 16.0)], width, false);
            c.stroke(&[at(5.5, 21.0), at(22.5, 21.0)], width, false);
            c.stroke(&[at(8.0, 26.0), at(16.0, 26.0)], width, false);
        }
        // LBL42: a white tag; its string hole and two text lines follow in the accent colour.
        "LBL42" => c.polygon(&[at(6.5, 15.0), at(17.0, 15.0), at(22.0, 20.5), at(17.0, 26.0), at(6.5, 26.0)]),
        _ => {
            for (y, end) in [(16.0, 20.0), (20.5, 20.0), (25.0, 16.0)] {
                c.stroke(&[at(8.0, y), at(end, y)], width, false);
            }
        }
    });
    if app == "LBL42" {
        ui::paint(dc, area, accent, 255, |c| {
            c.circle(at(16.8, 20.5).0, at(16.8, 20.5).1, 1.5 * s);
            c.stroke(&[at(9.0, 19.0), at(13.5, 19.0)], 1.4 * s, false);
            c.stroke(&[at(9.0, 22.0), at(12.5, 22.0)], 1.4 * s, false);
        });
    }
}

/// Chrome colours for the side list, status line and the formula-bar editor.
unsafe fn chrome_ctlcolor(m: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let control = l as HWND;
    let (list, status, name_box, edit, formula) = STATE.with(|s| {
        let s = s.try_borrow().ok()?;
        let s = s.as_ref()?;
        Some((s.list, s.status, s.name_box, s.edit, s.frame.formula.is_some()))
    })?;
    let p = crate::chrome::palette();
    let dc = w as HDC;
    let (background, text) = if control == list && m == WM_CTLCOLORLISTBOX {
        (p.background, p.text)
    } else if control == status && m == WM_CTLCOLORSTATIC && !name_box.is_null() {
        // Spreadsheet status chip: the toolbar-strip pill painted behind it by the window.
        (p.strip, p.text)
    } else if control == status && m == WM_CTLCOLORSTATIC {
        (p.background, p.secondary)
    } else if control == name_box && !name_box.is_null() && m == WM_CTLCOLORSTATIC {
        (if crate::theme::is_dark() { crate::theme::FIELD } else { [255; 3] }, p.text)
    } else if control == edit && formula && matches!(m, WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC) {
        (if crate::theme::is_dark() { crate::theme::FIELD } else { [255; 3] }, p.text)
    } else if control == edit && m == WM_CTLCOLORSTATIC {
        // Read-only message pane (PDF42/IMG42/SCN42 empty state, "Rendering page…"): it sits on the
        // canvas, so it takes the canvas colour instead of the system dialog grey.
        (p.canvas, p.secondary)
    } else {
        return None;
    };
    SetBkColor(dc, crate::chrome::colorref(background));
    SetTextColor(dc, crate::chrome::colorref(text));
    Some(crate::chrome::brush(background) as LRESULT)
}

enum ButtonKind {
    /// A tool in the strip: inside a tool group (`true`) or on the bare strip (More…).
    Strip(Option<crate::chrome::Icon>, bool),
    /// An accent pill: Save in the title row, or the app's primary command in the toolbar strip (`true`).
    Pill(crate::chrome::Icon, bool),
    Plain(crate::chrome::Icon),
    /// Text on the window background (the status bar's zoom percentage).
    Text,
}

/// Paints the toolbar buttons, the Save pill and the sheet "+" through `NM_CUSTOMDRAW`, keeping the
/// native button for focus, keyboard, check state and accessibility.
unsafe fn custom_draw_button(draw: &NMCUSTOMDRAW) -> Option<LRESULT> {
    use crate::chrome::{self as ui, scale};
    let h = draw.hdr.hwndFrom;
    let (kind, accent) = STATE.with(|s| {
        let s = s.try_borrow().ok()?;
        let s = s.as_ref()?;
        let kind = if h == s.save_button {
            ButtonKind::Pill(ui::Icon::Save, false)
        } else if h == s.toolbar_primary {
            ButtonKind::Pill(ui::toolbar_icon(&window_text(h)), true)
        } else if h == s.sheet_add {
            ButtonKind::Plain(ui::Icon::Plus)
        } else if h == s.toolbar_more {
            ButtonKind::Strip(Some(ui::Icon::More), false)
        } else if let Some(icon) = crate::text_editor::switch_icon(h) {
            ButtonKind::Plain(icon)
        } else if h == s.zoom_buttons[0] {
            ButtonKind::Plain(ui::Icon::ZoomOut)
        } else if h == s.zoom_buttons[2] {
            ButtonKind::Plain(ui::Icon::ZoomIn)
        } else if h == s.zoom_buttons[1] {
            ButtonKind::Text
        } else {
            let index = s.toolbar.iter().position(|&(_, b)| b == h)?;
            ButtonKind::Strip(s.toolbar_info.get(index).and_then(|info| info.1), true)
        };
        Some((kind, app_accent(s)))
    })?;
    if draw.dwDrawStage != CDDS_PREPAINT {
        return Some(CDRF_DODEFAULT as LRESULT);
    }
    let dc = draw.hdc;
    let rc = draw.rc;
    let dpi = GetDpiForWindow(h).max(96) as i32;
    let one = f64::from(dpi) / 96.0;
    let p = ui::palette();
    let dark = crate::theme::is_dark();
    let state = SendMessageW(h, BM_GETSTATE, 0, 0) as u32;
    let enabled = IsWindowEnabled(h) != 0;
    let (checked, hot, pushed, focus) = (state & BST_CHECKED != 0, state & 0x200 != 0, state & BST_PUSHED != 0, state & BST_FOCUS != 0);
    let cues = SendMessageW(h, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS == 0;
    let (w, hgt) = (f64::from(rc.right - rc.left), f64::from(rc.bottom - rc.top));
    let label = window_text(h);
    match kind {
        ButtonKind::Pill(icon, in_strip) => {
            ui::fill(dc, &rc, if in_strip { p.strip } else { p.background });
            let base = ui::accent_fill(accent, dark);
            let ink = ui::accent_ink(accent, dark);
            let fill = if pushed { ui::mix(base, ink, 0.16) } else if hot { ui::mix(base, ink, 0.08) } else { base };
            let (fill, ink) = if enabled { (fill, ink) } else { (p.strip, ui::mix(p.secondary, p.background, 0.3)) };
            ui::paint(dc, rc, fill, 255, |s| s.round_rect(0.0, 0.0, w, hgt, hgt / 2.0));
            let size = f64::from(scale(dpi, 18));
            ui::paint(dc, rc, ink, 255, |s| s.icon(icon, f64::from(scale(dpi, 16)), (hgt - size) / 2.0, size));
            ui::text(dc, RECT { left: rc.left + scale(dpi, 16 + 18 + 8), right: rc.right - scale(dpi, 12), ..rc }, &label, ink, ui::font(scale(dpi, ui::BODY), 600), DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            if focus && cues {
                ui::paint(dc, rc, ink, 255, |s| s.round_outline(one, one, w - 2.0 * one, hgt - 2.0 * one, hgt / 2.0 - one, 1.5 * one));
            }
        }
        ButtonKind::Strip(..) | ButtonKind::Plain(_) | ButtonKind::Text => {
            let (icon, plain, grouped) = match kind {
                ButtonKind::Plain(icon) => (Some(icon), true, false),
                ButtonKind::Strip(icon, grouped) => (icon, false, grouped),
                ButtonKind::Text => (None, true, false),
                ButtonKind::Pill(..) => (None, false, false),
            };
            let behind = if plain { p.background } else if grouped { ui::tool_group(&p).0 } else { p.strip };
            ui::fill(dc, &rc, behind);
            // Tool buttons: radius 6; a checked tool on the soft tint with an accent icon.
            let radius = ui::RADIUS_TOOL * one;
            let fill = if checked {
                Some(ui::accent_fill(accent, dark))
            } else if pushed {
                Some(p.pressed)
            } else if hot && enabled {
                Some(p.hover)
            } else {
                None
            };
            if let Some(fill) = fill {
                ui::paint(dc, rc, fill, 255, |s| s.round_rect(0.0, 0.0, w, hgt, radius));
            }
            let ink = if checked {
                if icon.is_some() { ui::accent_text(accent, dark) } else { ui::accent_ink(accent, dark) }
            } else if icon.is_some() {
                p.icon
            } else {
                p.text
            };
            let ink = if enabled { ink } else { ui::mix(ink, behind, 0.6) };
            match icon {
                Some(icon) => {
                    let size = f64::from(scale(dpi, 18));
                    ui::paint(dc, rc, ink, 255, |s| s.icon(icon, (w - size) / 2.0, (hgt - size) / 2.0, size));
                }
                None => ui::text(dc, rc, &label, ink, ui::font(scale(dpi, ui::BODY), 400), DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS),
            }
            if focus && cues {
                ui::paint(dc, rc, accent, 255, |s| s.round_outline(one, one, w - 2.0 * one, hgt - 2.0 * one, radius, 1.5 * one));
            }
        }
    }
    Some(CDRF_SKIPDEFAULT as LRESULT)
}

/// Draws one side-list row: a sheet tab, a slide thumbnail with its number, or a text row.
unsafe fn draw_list_item(item: &DRAWITEMSTRUCT) {
    use crate::chrome::{self as ui, scale};
    let p = ui::palette();
    let dc = item.hDC;
    let rc = item.rcItem;
    ui::fill(dc, &rc, p.background);
    if item.itemID == u32::MAX {
        return;
    }
    let index = item.itemID as usize;
    let dpi = GetDpiForWindow(item.hwndItem).max(96) as i32;
    let px = |v: i32| scale(dpi, v);
    let one = f64::from(dpi) / 96.0;
    let selected = item.itemState & ODS_SELECTED != 0;
    let dark = crate::theme::is_dark();
    let length = SendMessageW(item.hwndItem, LB_GETTEXTLEN, index, 0);
    let label = if length > 0 {
        let mut buffer = vec![0u16; length as usize + 1];
        let copied = SendMessageW(item.hwndItem, LB_GETTEXT, index, buffer.as_mut_ptr() as isize).max(0) as usize;
        String::from_utf16_lossy(&buffer[..copied.min(length as usize)])
    } else {
        String::new()
    };
    let Some((accent, tabs, thumbnail)) = STATE.with(|s| {
        let s = s.try_borrow().ok()?;
        let s = s.as_ref()?;
        let tabs = s.app.uses_custom_grid() && s.app.grid_sheets().is_some();
        let thumbnail = s.app.list_thumbnail_size().and_then(|size| Some((size, s.app.presenter_preview(index)?)));
        Some((app_accent(s), tabs, thumbnail))
    }) else {
        return;
    };
    if tabs {
        // Worksheet tabs are underline tabs: the selected sheet on the content colour, its name in the accent and a
        // 3 px accent bar beneath.
        let area = rc;
        if selected {
            ui::fill(dc, &area, ui::content_background(dark));
            ui::fill(dc, &RECT { right: area.left + 1, ..area }, p.separator);
            ui::fill(dc, &RECT { left: area.right - 1, ..area }, p.separator);
            let (w, h) = (f64::from(area.right - area.left), f64::from(px(3)));
            let bar = RECT { top: area.bottom - px(3), ..area };
            ui::paint(dc, bar, ui::accent_text(accent, dark), 255, |s| s.round_rect(0.0, 0.0, w, h + one, one));
        }
        let font = ui::font(px(ui::BODY), if selected { 600 } else { 400 });
        let ink = if selected { ui::accent_text(accent, dark) } else { p.icon };
        ui::text(dc, RECT { left: area.left + px(12), right: area.right - px(12), ..area }, &label, ink, font, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
        return;
    }
    if let Some(((width, height), mut scene)) = thumbnail {
        let number = (index + 1).to_string();
        ui::text(dc, RECT { left: rc.left, top: rc.top + px(8), right: rc.left + px(26), bottom: rc.top + px(26) }, &number, p.secondary, ui::font(px(12), 400), DT_RIGHT | DT_TOP | DT_SINGLELINE);
        let left = rc.left + px(34);
        let thumb_width = (rc.right - left - px(12)).max(px(40));
        let thumb_height = ((f64::from(thumb_width) * height / width).round() as i32).min((rc.bottom - rc.top - px(14)).max(1));
        let slide = RECT { left, top: rc.top + px(8), right: left + thumb_width, bottom: rc.top + px(8) + thumb_height };
        ui::fill(dc, &slide, [255; 3]);
        let saved = SaveDC(dc);
        IntersectClipRect(dc, slide.left, slide.top, slide.right, slide.bottom);
        scene.viewport = crate::Viewport {
            zoom: f64::from(thumb_width) / width,
            pan: crate::Point { x: f64::from(slide.left), y: f64::from(slide.top) },
        };
        draw_scene(dc, &scene);
        RestoreDC(dc, saved);
        let ring = RECT { left: slide.left - px(3), top: slide.top - px(3), right: slide.right + px(3), bottom: slide.bottom + px(3) };
        let (w, h) = (f64::from(ring.right - ring.left), f64::from(ring.bottom - ring.top));
        if selected {
            ui::paint(dc, ring, accent, 255, |s| s.round_outline(2.0 * one, 2.0 * one, w - 4.0 * one, h - 4.0 * one, 5.0 * one, 2.0 * one));
        } else {
            ui::paint(dc, ring, p.divider, 255, |s| s.round_outline(2.5 * one, 2.5 * one, w - 5.0 * one, h - 5.0 * one, 4.0 * one, one));
        }
        return;
    }
    let area = RECT { left: rc.left + px(6), top: rc.top + px(1), right: rc.right - px(6), bottom: rc.bottom - px(1) };
    if selected {
        let (w, h) = (f64::from(area.right - area.left), f64::from(area.bottom - area.top));
        // Side lists: no indicator pill; the selected row is bold on a soft row (radius 8).
        ui::paint(dc, area, ui::accent_fill(accent, dark), 255, |s| s.round_rect(0.0, 0.0, w, h, (ui::RADIUS_CHIP * one).min(h / 2.0)));
    }
    let ink = if selected { ui::accent_ink(accent, dark) } else { p.text };
    ui::text(dc, RECT { left: area.left + px(10), right: area.right - px(8), ..area }, &label, ink, ui::font(px(ui::SMALL), if selected { 600 } else { 400 }), DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
}

/// One transient "Saved: name" message after a successful save.
unsafe fn notify_saved(hwnd: HWND) {
    notify_saved_as(hwnd, None)
}
/// "Saved: name" above the status row: the window's file, or `copy` written alongside it (DOC42's PDF).
unsafe fn notify_saved_as(hwnd: HWND, copy: Option<&Path>) {
    let Some((name, status, tab_bar)) = STATE.with(|s| {
        let s = s.try_borrow().ok()?;
        let s = s.as_ref()?;
        let name = copy.or(s.path.as_deref())?.file_name()?.to_string_lossy().into_owned();
        Some((name, s.panels.status && s.name_box.is_null(), s.frame.tab_bar))
    }) else {
        return;
    };
    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
    let mut client: RECT = zeroed();
    GetClientRect(hwnd, &mut client);
    // Above the status row, or above the sheet-tab bar that is the spreadsheet's last strip.
    let bottom = match tab_bar {
        Some(bar) => (client.bottom - bar.top).max(0),
        None if status => crate::chrome::scale(dpi, 26),
        None => 0,
    };
    crate::chrome::snackbar::show(hwnd, &format!("{}: {name}", crate::localization::text("Saved")), bottom);
}

/// Repaint the host-drawn title row and formula bar after the document, its state or the selection changed.
unsafe fn invalidate_chrome(hwnd: HWND) {
    let areas = STATE.with(|s| {
        s.try_borrow().ok().and_then(|s| s.as_ref().map(|s| (s.frame.title, s.frame.name_box, s.save_button, s.sheet_add)))
    });
    if let Some((title, name_box, save, add)) = areas {
        InvalidateRect(hwnd, &title, 0);
        if let Some(name_box) = name_box {
            InvalidateRect(hwnd, &name_box, 0);
        }
        for button in [save, add] {
            if !button.is_null() {
                InvalidateRect(button, null(), 0);
            }
        }
    }
}

/// Undo/Redo toolbar buttons, the Save pill and the sheet "+" follow the same state as their menu items.
unsafe fn sync_host_buttons(undo: bool, redo: bool) {
    let Some((buttons, save, can_save, add, add_enabled)) = STATE.with(|s| {
        let s = s.try_borrow().ok()?;
        let s = s.as_ref()?;
        let buttons: Vec<(HWND, bool)> = s
            .toolbar
            .iter()
            .filter_map(|&(id, b)| match id {
                UNDO => Some((b, undo)),
                REDO => Some((b, redo)),
                _ => None,
            })
            .collect();
        let add = s.app.add_sheet_command().map(|(id, _)| s.app.command_state(id).enabled);
        Some((buttons, s.save_button, s.app.can_save(), s.sheet_add, add.unwrap_or(false)))
    }) else {
        return;
    };
    for (button, enabled) in buttons {
        if (IsWindowEnabled(button) != 0) != enabled {
            EnableWindow(button, enabled as i32);
        }
    }
    if !save.is_null() && (IsWindowEnabled(save) != 0) != can_save {
        EnableWindow(save, can_save as i32);
    }
    if !add.is_null() && (IsWindowEnabled(add) != 0) != add_enabled {
        EnableWindow(add, add_enabled as i32);
    }
}
