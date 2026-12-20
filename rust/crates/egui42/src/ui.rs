//! The Linux/macOS document window: home screen, title row with menu bar, one toolbar strip,
//! paper canvas, side strips, sheet tabs and a single snackbar. The layout and colours follow
//! the suite's web design so the web, Windows and Linux apps look alike.
use crate::files::{FileDialog, Outcome, Purpose};
use crate::icons::{self, Icon, Icons};
use crate::scene::{self, SceneTextures};
use crate::theme::{self, AppInfo, Palette};
use crate::{existing_identity, open_document, run_file_action, save_to_version, table_rows, REDO, UNDO};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Frame, Key, Layout, Margin, Modifiers,
    Pos2, Rect, Response, RichText, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use suite42_app::sheet::formula_edit::{self, PointTarget};
use suite42_app::start::{self, StartLayout};
use suite42_app::{localization, recents, App, DialogRequest, DialogResult};
use suite42_core::session::FileIdentity;

#[cfg(all(test, feature = "kittest"))]
#[path = "rejected_edit_tests.rs"]
mod rejected_edit_tests;
#[cfg(test)]
#[path = "print_tests.rs"]
mod print_tests;
#[cfg(target_os = "linux")]
#[path = "portal_host.rs"]
mod portal_host;
#[path = "frame.rs"]
mod frame;
pub(crate) use frame::InspectorTab;
use frame::STATUS_HEIGHT;
#[cfg(any(test, feature = "kittest"))]
pub(crate) use frame::STRIP_HEIGHT as STRIP_HEIGHT_PUB;

fn tr(source: &str) -> String {
    localization::text(source)
}

#[cfg(any(test, feature = "kittest"))]
pub(crate) fn tr_pub(source: &str) -> String {
    tr(source)
}

/// Menu and command titles without Windows mnemonics.

fn clean(title: &str) -> String {
    let t = title.replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&");
    tr(&t)
}

/// Height of the spreadsheet's sheet-tab bar above the status bar.
const SHEET_TABS_HEIGHT: f32 = 40.0;
const FORMULA_BAR_ID: &str = "xls42_formula_bar";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormulaDrag {
    Cells(usize, usize),
    Rows(usize),
    Cols(usize),
}

#[derive(Clone, Debug)]
struct TableFormulaState {
    bar_id: egui::Id,
    bar_active: bool,
    grid_pressed: bool,
    origin_sheet: Option<usize>,
    origin_cell: Option<(usize, usize)>,
    caret_byte: usize,
    pointed: Option<(usize, usize)>,
    drag: Option<FormulaDrag>,
    last_axis: Option<FormulaDrag>,
    arrow_anchor: Option<(usize, usize)>,
    arrow_cursor: Option<(usize, usize)>,
    point_keyboard: bool,
    focus_caret: Option<usize>,
}

impl TableFormulaState {
    fn new() -> Self {
        Self {
            bar_id: egui::Id::unique(FORMULA_BAR_ID),
            bar_active: false,
            grid_pressed: false,
            origin_sheet: None,
            origin_cell: None,
            caret_byte: 0,
            pointed: None,
            drag: None,
            last_axis: None,
            arrow_anchor: None,
            arrow_cursor: None,
            point_keyboard: false,
            focus_caret: None,
        }
    }

    fn reset(&mut self) {
        let bar_id = self.bar_id;
        let grid_pressed = self.grid_pressed;
        *self = Self {
            bar_id,
            bar_active: false,
            grid_pressed,
            origin_sheet: None,
            origin_cell: None,
            caret_byte: 0,
            pointed: None,
            drag: None,
            last_axis: None,
            arrow_anchor: None,
            arrow_cursor: None,
            point_keyboard: false,
            focus_caret: None,
        };
    }
}

struct Snack {
    pub(crate) text: String,
    error: bool,
    first_frame_time: Option<f64>,
}

pub(crate) struct InputForm {
    id: u16,
    title: String,
    fields: Vec<(String, String)>,
    choices: Vec<(usize, Vec<String>)>,
    multiline: Vec<usize>,
    password: bool,
    /// Settings collected for a file action; the file chooser follows.
    file_action: bool,
    /// A property form (`App::input_live`): every change applies at once and replaces the previous live change, so
    /// the edit stays one Undo step.
    live: bool,
    /// The values of the live change now in the document (and on the Undo stack), if any.
    pub(crate) applied: Option<Vec<String>>,
    /// The values the form opened with.
    pub(crate) initial: Option<Vec<String>>,
    /// The file the portal chooser already picked for this file action's settings (Save As › a converted format).
    path: Option<PathBuf>,
}

enum Dialog {
    Confirm { id: u16, title: String, text: String },
    Info { title: String, text: String },
    Choices { id: u16, values: Vec<String>, checked: Option<usize> },
    Color { id: u16, color: [u8; 3] },
    /// Family, size and style of the selection; the families offered are the installed font pack's and the
    /// selection's own.
    Font { id: u16, choice: suite42_app::FontChoice },
    /// Status of the optional font pack, with Download and Remove.
    FontPack { status: String },
}

enum DocumentAction {
    New,
    Open(PathBuf),
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Text,
    Table,
    Image,
    Slides,
    /// The whole working surface is the app's canvas scene and takes pointer and key events (LBL42).
    Canvas,
}

/// Host command ID of Open, which an app may request through `take_pending_command`.
pub(crate) const OPEN: u16 = 1;

/// Apps whose window is one interactive canvas scene (LBL42's label editor).
fn interactive_canvas(app: &dyn App) -> bool {
    app.name() == "LBL42"
}

pub struct Host {
    pub(crate) app: Box<dyn App>,
    pub(crate) info: AppInfo,
    pub(crate) path: Option<PathBuf>,
    opened_version: Option<FileIdentity>,
    save_conflict: bool,
    pub(crate) home: bool,
    pub(crate) text: String,
    pub(crate) text_edited: bool,
    edited_at: Option<Instant>,
    snack: Option<Snack>,
    texture: Option<egui::TextureHandle>,
    image_stamp: u64,
    document_body: crate::document_body::Body,
    /// DOC42's text editor (Markup view, text and source files) and formatted Markdown/HTML view.
    code_editor: crate::text_views::CodeEditor,
    pub(crate) markup_body: crate::text_views::MarkupBody,
    pub(crate) pdf_thumbnails: std::collections::BTreeMap<usize, crate::pdf_page::Preview>,
    pub(crate) pdf_page: Option<crate::pdf_page::Preview>,
    icons: Icons,
    scenes: SceneTextures,
    input: Option<InputForm>,
    dialog: Option<Dialog>,
    files: Option<FileDialog>,
    pending_document: Option<DocumentAction>,
    close_approved: bool,
    /// Page/grid/image magnification; `None` fits images and slides to the window.
    zoom: Option<f32>,
    about: bool,
    search: String,
    pub(crate) recent: Vec<PathBuf>,
    /// Pinned documents, listed first on the start window.
    pub(crate) pinned: Vec<PathBuf>,
    /// Frame parts the View menu shows or hides.
    pub(crate) show_sidebar: bool,
    pub(crate) show_strip: bool,
    pub(crate) show_status: bool,
    pub(crate) inspector: bool,
    /// The inspector state last written to the window preferences (`persist` windows only).
    inspector_saved: bool,
    pub(crate) inspector_tab: InspectorTab,
    /// An app section (`InfoSection::id`) to scroll into view in the inspector, set by a status-badge click.
    pub(crate) reveal_section: Option<&'static str>,
    /// An error of the inspector's command form, shown under its fields.
    pub(crate) form_error: Option<String>,
    form_focus: bool,
    find: String,
    replace: String,
    pub(crate) keys_window: bool,
    pub(crate) settings_window: bool,
    pub(crate) templates_window: bool,
    template_search: String,
    /// The card chosen in the templates window: `Some(None)` is the blank document.
    template_choice: Option<Option<String>>,
    /// The header bar draws the window's own close button and moves the window (GNOME client-side decorations).
    pub(crate) csd: bool,
    /// Ctrl+N opens another process window (off in headless tests).
    spawn_windows: bool,
    /// When this window started or last answered a Quit from another window of the app.
    started: std::time::SystemTime,
    /// A file chooser open in the XDG portal (Linux).
    #[cfg(target_os = "linux")]
    portal: Option<portal_host::PortalJob>,
    /// A print job in the system print dialog (Linux).
    #[cfg(target_os = "linux")]
    print_portal: Option<portal_host::PrintJob>,
    /// The portal did not answer once; the host's own dialogs are used from then on.
    #[cfg(target_os = "linux")]
    portal_off: bool,
    fullscreen: bool,
    app_icon: Option<egui::TextureHandle>,
    window_title: String,
    /// The app offers templates (File › New from Template…), asked once.
    pub(crate) has_templates: bool,
    /// The app's templates for the "New" tab, read once.
    templates: Option<Vec<start::TemplateCard>>,
    /// Template card pictures by template id (`None`: the app has no picture for it).
    previews: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    styled: bool,
    /// Whether the recent-documents list is read from and written to the user's data folder.
    persist: bool,
    /// The primary button went down on the interactive canvas and has not been released yet.
    canvas_pressed: bool,
    /// Formula point-mode state for `Kind::Table` (cell/range/row/column/cross-sheet pointing).
    table_formula: TableFormulaState,
    /// The print dialog of a PDF print job (CUPS).
    print: Option<crate::print::PdfPrint>,
    /// How printers are listed and jobs submitted (`lp`/`lpstat`; replaced in tests).
    pub(crate) spooler: crate::print::Spooler,
}

#[cfg(any(test, feature = "kittest"))]
impl Host {
    /// Whether the host home screen is shown (tests of apps outside this crate).
    pub fn is_home(&self) -> bool {
        self.home
    }
    /// Whether the templates window (New from Template…) is open.
    pub fn templates_window_open(&self) -> bool {
        self.templates_window
    }
    pub fn app_mut(&mut self) -> &mut dyn App {
        self.app.as_mut()
    }
    pub fn app(&self) -> &dyn App {
        self.app.as_ref()
    }
    /// Run an app command as a menu item would (tests of apps outside this crate).
    pub fn run_command(&mut self, ctx: &egui::Context, id: u16) {
        self.command(ctx, id);
    }
    /// Hand the editor's draft to the model, as a command or save would (tests of apps outside this crate).
    pub fn commit_edits(&mut self) -> bool {
        self.commit_text()
    }
    /// Replace the CUPS commands so a test never reaches a real printer.
    pub fn set_spooler(&mut self, spooler: crate::print::Spooler) {
        self.spooler = spooler;
    }
    /// Pages of the open print dialog's PDF, if the dialog is shown.
    pub fn print_dialog_pages(&self) -> Option<usize> {
        self.print.as_ref().map(|p| p.pages)
    }
}

impl Host {
    pub fn new(app: Box<dyn App>, file: Option<PathBuf>) -> Self {
        Self::with_storage(app, file, true)
    }

    /// `persist: false` keeps the recent list in memory only (headless tests).
    pub fn with_storage(app: Box<dyn App>, file: Option<PathBuf>, persist: bool) -> Self {
        let recent = if persist { recents::load(app.name()) } else { Vec::new() };
        let mut host = Self::with_recent(app, file, persist, recent);
        if persist {
            host.pinned = recents::load_pinned(host.app.name());
        }
        host
    }

    /// A window that starts with a new document (another window's Ctrl+N).
    pub fn new_blank(app: Box<dyn App>) -> Self {
        let mut host = Self::new(app, None);
        if host.home && host.app.supports_new() {
            host.create_blank();
            host.snack = None;
        }
        host
    }

    /// A window whose recent list starts as `recent` (the start window opens on "Recent" when it has files).
    pub fn with_recent(app: Box<dyn App>, file: Option<PathBuf>, persist: bool, recent: Vec<PathBuf>) -> Self {
        let info = theme::app_info(app.name());
        let layout = app.start_layout();
        // The inspector opens as the person last left it; at first only SCN42's is open, with its scan settings
        // (approved page 10). Headless windows (`persist: false`) ignore the saved state.
        let scanner = app.name() == "SCN42";
        let inspector = if persist { suite42_app::window_layout::load_inspector(app.name()).unwrap_or(scanner) } else { scanner };
        let has_templates = app.supports_new() && (app.templates_pending() || !app.templates().is_empty());
        let mut host = Host {
            app,
            info,
            path: None,
            opened_version: None,
            save_conflict: false,
            home: file.is_none() && layout != StartLayout::Hidden,
            text: String::new(),
            text_edited: false,
            edited_at: None,
            snack: None,
            texture: None,
            image_stamp: 0,
            document_body: Default::default(),
            code_editor: Default::default(),
            markup_body: Default::default(),
            pdf_page: None,
            pdf_thumbnails: Default::default(),
            icons: Icons::default(),
            scenes: SceneTextures::default(),
            input: None,
            dialog: None,
            files: None,
            pending_document: None,
            close_approved: false,
            zoom: None,
            about: false,
            search: String::new(),
            recent,
            pinned: Vec::new(),
            show_sidebar: true,
            show_strip: true,
            show_status: true,
            inspector,
            inspector_saved: inspector,
            inspector_tab: InspectorTab::Document,
            reveal_section: None,
            form_error: None,
            form_focus: false,
            find: String::new(),
            replace: String::new(),
            keys_window: false,
            settings_window: false,
            templates_window: false,
            template_search: String::new(),
            template_choice: None,
            csd: !cfg!(target_os = "macos") || !persist,
            spawn_windows: persist,
            started: std::time::SystemTime::now(),
            #[cfg(target_os = "linux")]
            portal: None,
            #[cfg(target_os = "linux")]
            print_portal: None,
            #[cfg(target_os = "linux")]
            portal_off: false,
            fullscreen: false,
            app_icon: None,
            window_title: String::new(),
            has_templates,
            templates: None,
            previews: Default::default(),
            styled: false,
            persist,
            canvas_pressed: false,
            table_formula: TableFormulaState::new(),
            print: None,
            spooler: Default::default(),
        };
        host.zoom = host.default_zoom();
        if let Some(file) = file {
            host.open_path(&file);
        } else if host.app.supports_new() {
            let _ = host.app.new_document();
        }
        host.reload();
        host
    }

    fn default_zoom(&self) -> Option<f32> {
        if self.app.has_image() || self.app.canvas_scene().is_some() {
            None
        } else {
            Some(1.0)
        }
    }

    // ----- document state -------------------------------------------------------------

    fn notify(&mut self, text: impl Into<String>) {
        self.snack = Some(Snack { text: text.into(), error: false, first_frame_time: None });
    }

    fn report(&mut self, result: Result<(), String>, done: impl Into<String>) {
        match result {
            Ok(()) => {
                self.notify(done);
                self.reload();
            }
            Err(e) => {
                self.snack = Some(Snack { text: e, error: true, first_frame_time: None });
                self.refresh();
            }
        }
    }

    fn reload(&mut self) {
        self.text_edited = false;
        self.edited_at = None;
        self.table_formula.reset();
        self.document_body.take_edit();
        self.markup_body.clear();
        self.refresh();
    }

    fn refresh(&mut self) {
        if !self.text_edited {
            // The text editor keeps the file's own line breaks.
            self.text = if self.app.source_editor().is_some() { self.app.text() } else { suite42_app::from_native_text(&self.app.text()) };
        }
        self.document_body.invalidate_pictures();
        self.markup_body.invalidate_pictures();
        self.image_stamp += 1;
        self.texture = None;
        self.pdf_page = None;
        self.pdf_thumbnails.clear();
    }

    #[cfg_attr(not(any(test, feature = "kittest")), allow(dead_code))]
    pub(crate) fn snack_text(&self) -> Option<String> {
        self.snack.as_ref().map(|s| s.text.clone())
    }

    /// Hand typed text to the model before any command, save or selection change. A model
    /// that refuses the edit leaves the draft available for correction in the editor.
    #[must_use = "a rejected draft must stay in the current editor"]
    pub(crate) fn commit_text(&mut self) -> bool {
        if let Some((id, text)) = self.document_body.take_edit() {
            if let Err(error) = self.app.edit_paragraph(id, &text) {
                self.snack = Some(Snack { text: error, error: true, first_frame_time: None });
                self.document_body.restore_edit(id, text);
                return false;
            }
        }
        if let Some((from, to, text)) = self.markup_body.pending_edit() {
            if let Err(error) = self.app.markup_replace(from, to, &text) {
                self.snack = Some(Snack { text: error, error: true, first_frame_time: None });
                return false;
            }
            self.markup_body.clear();
            self.markup_body.invalidate_pictures();
        } else if self.markup_body.commit_requested() {
            self.markup_body.clear();
        }
        if !self.text_edited {
            self.table_formula.reset();
            return true;
        }
        if let Some(origin_sheet) = self.table_formula.origin_sheet {
            let current_sheet = self.app.grid_sheets().map(|(_, cur)| cur);
            if current_sheet != Some(origin_sheet) {
                self.app.select_grid_sheet(origin_sheet);
            }
            if let Some((r, c)) = self.table_formula.origin_cell {
                if self.app.selected_cell() != Some((r, c)) {
                    self.app.select_cell(r, c);
                }
            }
        }
        self.text_edited = false;
        self.edited_at = None;
        let text = if self.app.source_editor().is_some() { self.text.clone() } else { suite42_app::to_native_text(&self.text) };
        if let Err(e) = self.app.edit(text) {
            self.snack = Some(Snack { text: e, error: true, first_frame_time: None });
            self.text_edited = true;
            return false;
        }
        self.table_formula.reset();
        true
    }

    fn kind(&self) -> Kind {
        if interactive_canvas(self.app.as_ref()) {
            Kind::Canvas
        } else if self.app.table().is_some() || self.app.sparse_table().is_some() {
            Kind::Table
        } else if self.app.has_image() {
            Kind::Image
        } else if self.app.canvas_scene().is_some() {
            Kind::Slides
        } else {
            Kind::Text
        }
    }

    fn open_path(&mut self, path: &Path) {
        self.request_document_action(DocumentAction::Open(path.to_owned()));
    }

    fn request_document_action(&mut self, action: DocumentAction) {
        if self.pending_document.is_some() {
            return;
        }
        let adds_pages = matches!(&action, DocumentAction::Open(path) if self.app.opens_as_import(path));
        let accepted = self.commit_text();
        if !adds_pages && (!accepted || self.app.dirty()) {
            self.pending_document = Some(action);
        } else if accepted {
            self.perform_document_action(action);
        }
    }

    fn perform_document_action(&mut self, action: DocumentAction) {
        match action {
            DocumentAction::New => self.create_blank(),
            DocumentAction::Open(path) => self.open_document(&path),
            DocumentAction::Close => self.close_approved = true,
        }
    }

    fn open_document(&mut self, path: &Path) {
        let import = self.app.opens_as_import(path);
        let result = open_document(self.app.as_mut(), path, true);
        if let Ok(Some(identity)) = &result {
            self.opened_version = Some(identity.clone());
        }
        let ok = result.is_ok();
        let name = display_name(path);
        self.report(result.map(|_| ()), format!("{} {name}", tr("Opened")));
        if ok {
            self.home = false;
            if !import {
                self.path = Some(path.to_path_buf());
            }
            self.zoom = self.default_zoom();
            self.remember(path);
        }
    }

    fn remember(&mut self, path: &Path) {
        if !self.persist {
            if !self.recent.iter().any(|p| p == path) {
                self.recent.insert(0, path.to_path_buf());
            }
            return;
        }
        if let Ok(absolute) = std::path::absolute(path) {
            let _ = recents::remember(self.app.name(), &absolute);
        }
        self.recent = recents::load(self.app.name());
    }

    fn save_to(&mut self, path: &Path, expected: Option<&FileIdentity>) {
        let next = self.pending_document.take();
        if !self.commit_text() {
            return;
        }
        let current = self.path.as_deref().is_some_and(|source| source == path ||
            source.canonicalize().ok().zip(path.canonicalize().ok()).is_some_and(|(a, b)| a == b));
        let identity = match save_to_version(self.app.as_mut(), path, expected, current) {
            Ok(identity) => identity,
            Err(error) => {
                self.report(Err(error), String::new());
                return;
            }
        };
        let native = identity.is_some();
        if native {
            self.path = Some(path.to_path_buf());
            self.opened_version = identity;
        }
        self.report(Ok(()), format!("{} {}", tr("Saved"), display_name(path)));
        self.remember(path);
        if let Some(action) = next.filter(|_| native && !self.app.dirty()) {
            self.perform_document_action(action);
        }
    }

    /// Save in place when the current file has a writable format, otherwise ask for a name.
    fn save(&mut self) {
        if !self.app.can_save() {
            self.pending_document = None;
            self.notify(tr("This document cannot be saved"));
            return;
        }
        let in_place = self.path.clone().filter(|_| self.app.can_save_in_place()).filter(|p| {
            let ext = ext_of(p);
            ext == self.app.extension().to_ascii_lowercase()
                || self.app.save_formats().iter().any(|f| f.extensions.iter().any(|e| e.eq_ignore_ascii_case(&ext)))
        });
        match in_place {
            Some(path) => match existing_identity(&path) {
                Ok(version) if version.is_some() && version == self.opened_version => {
                    self.save_to(&path, version.as_ref());
                }
                Ok(_) => self.save_conflict = true,
                Err(error) => {
                    self.pending_document = None;
                    self.report(Err(error), String::new());
                }
            },
            None => {
                let ext = self.default_save_extension();
                self.choose_save(ext);
            }
        }
    }

    fn default_save_extension(&self) -> String {
        let current = self.path.as_deref().map(ext_of);
        let formats = self.app.save_formats();
        if let Some(ext) = current.filter(|e| formats.iter().any(|f| f.extensions.contains(&e.as_str()))) {
            return ext;
        }
        formats
            .first()
            .and_then(|f| f.extensions.first().map(|e| e.to_string()))
            .unwrap_or_else(|| self.app.extension().to_string())
    }

    fn start_dir(&self) -> Option<PathBuf> {
        self.path.as_deref().and_then(Path::parent).map(Path::to_path_buf)
    }

    fn stem(&self) -> String {
        self.path
            .as_deref()
            .and_then(Path::file_stem)
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| tr("Untitled"))
    }

    fn choose_open(&mut self) {
        let extensions = pattern_extensions(&self.app.open_filter()).map(|mut extensions| {
            extensions.push(self.app.extension().to_ascii_lowercase());
            for format in self.app.open_formats() {
                extensions.extend(format.extensions.iter().map(|e| e.to_ascii_lowercase()));
            }
            extensions.sort_unstable();
            extensions.dedup();
            extensions
        }).unwrap_or_default();
        self.files = Some(FileDialog::new(Purpose::Open, tr("Open"), self.start_dir().as_deref(), String::new(), extensions));
    }

    /// Everything Save As can write: the app's formats, then the formats its file actions write (Save As converts;
    /// there are no separate Export items). Each with what it would not keep of this document.
    pub(crate) fn save_choices(&self) -> Vec<crate::files::SaveChoice> {
        let current = self.path.clone();
        let mut out: Vec<crate::files::SaveChoice> = Vec::new();
        if self.app.can_save() {
            for f in self.app.save_formats() {
                let Some(extension) = f.extensions.first() else { continue };
                out.push(crate::files::SaveChoice::format(tr(f.title), extension.to_string(), self.app.save_format_note(f.id, current.as_deref())));
            }
            let native = self.app.extension();
            if !out.iter().any(|c| c.extension.eq_ignore_ascii_case(native)) && !self.app.save_formats().is_empty() {
                out.push(crate::files::SaveChoice::format(tr(self.app.format_name()), native.to_ascii_lowercase(), None));
            }
        }
        for action in self.app.file_actions().iter().filter(|a| a.save) {
            let request = self.app.file_input_request(action.id);
            let choices = self.app.input_choices(action.id);
            let fields = request
                .map(|r| {
                    r.fields
                        .into_iter()
                        .enumerate()
                        .map(|(i, (label, value))| (clean(label), value, choices.iter().find(|(f, _)| *f == i).map(|c| c.1.clone()).unwrap_or_default()))
                        .collect()
                })
                .unwrap_or_default();
            out.push(crate::files::SaveChoice {
                title: suite42_app::menus::save_as_title(action.title),
                extension: action.extension.to_ascii_lowercase(),
                note: None,
                action: Some(action.id),
                prefix: self.app.file_action_uses_prefix(action.id),
                fields,
                stem: self.app.suggested_export_name(action.id),
            });
        }
        out
    }

    fn choose_save(&mut self, ext: String) {
        if !self.commit_text() {
            self.pending_document = None;
            return;
        }
        let formats = self.save_choices();
        if formats.is_empty() {
            self.pending_document = None;
            self.notify(tr("This document cannot be saved"));
            return;
        }
        let chosen = formats.iter().position(|f| f.extension.eq_ignore_ascii_case(&ext) && f.action.is_none()).unwrap_or(0);
        let ext = formats[chosen].extension.clone();
        let name = if formats[chosen].action.is_some() {
            let stem = formats[chosen].action.and_then(|id| self.app.suggested_export_name(id)).unwrap_or_else(|| self.stem());
            format!("{stem}.{ext}")
        } else {
            format!("{}.{ext}", self.stem())
        };
        let dialog = FileDialog::new(Purpose::SaveAs, tr("Save As…").trim_end_matches('…').to_string(), self.start_dir().as_deref(), name, vec![ext]);
        let mut dialog = dialog.with_formats(formats, chosen);
        dialog.choose_format(chosen);
        self.files = Some(dialog);
    }

    fn choose_file_action(&mut self, id: u16, values: Option<Vec<String>>) {
        let Some(action) = self.app.file_actions().iter().find(|a| a.id == id).copied() else { return };
        let action = match &values {
            Some(v) => self.app.configured_file_action(id, v).unwrap_or(action),
            None => action,
        };
        let ext = action.extension.to_ascii_lowercase();
        let name = if action.save {
            let stem = self.app.suggested_export_name(id).unwrap_or_else(|| self.stem());
            format!("{stem}.{ext}")
        } else {
            String::new()
        };
        let extensions = if action.save {
            vec![ext]
        } else {
            pattern_extensions(action.pattern).unwrap_or_default()
        };
        let mut dialog = FileDialog::new(
            Purpose::Action { id, save: action.save, values },
            clean(action.title),
            self.start_dir().as_deref(),
            name,
            extensions,
        );
        dialog.filename_prefix = action.save && self.app.file_action_uses_prefix(id);
        self.files = Some(dialog);
    }

    fn file_action(&mut self, id: u16) {
        if !self.commit_text() {
            return;
        }
        if let Some(request) = self.app.file_input_request(id) {
            self.show_form(InputForm {
                id,
                title: clean(request.title),
                fields: request.fields.into_iter().map(|(l, v)| (clean(l), v)).collect(),
                choices: self.app.input_choices(id),
                multiline: Vec::new(),
                password: false,
                file_action: true,
                live: false,
                applied: None,
                initial: None,
                path: None,
            });
        } else {
            self.choose_file_action(id, None);
        }
    }

    /// A command's settings go to the inspector (formerly a modal form).
    fn show_form(&mut self, form: InputForm) {
        self.input = Some(form);
        self.form_error = None;
        self.form_focus = true;
        self.inspector = true;
        self.inspector_tab = InspectorTab::Form;
    }

    fn file_chosen(&mut self, purpose: Purpose, path: PathBuf, expected: Option<&FileIdentity>, action: Option<(u16, Vec<String>, bool)>) -> Option<String> {
        match purpose {
            Purpose::Open => self.open_path(&path),
            Purpose::Folder => match self.app.folder_open_target(&path) {
                Ok(file) => self.open_path(&file),
                Err(error) => self.report(Err(error), String::new()),
            },
            Purpose::SaveAs => match action {
                // A format written by a file action (formerly an export).
                Some((id, values, with_settings)) => {
                    if !self.commit_text() {
                        return None;
                    }
                    let result = if with_settings { self.app.file_action_with_input(id, &path, &values) } else { run_file_action(self.app.as_mut(), id, &path) };
                    if let Err(error) = result {
                        return Some(error);
                    }
                    self.report(Ok(()), format!("{} {}", tr("Saved"), display_name(&path)));
                }
                None => self.save_to(&path, expected),
            },
            Purpose::Action { id, save, values } => {
                if !self.commit_text() {
                    return None;
                }
                let result = match values {
                    Some(values) => self.app.file_action_with_input(id, &path, &values),
                    None => run_file_action(self.app.as_mut(), id, &path),
                };
                if save {
                    if let Err(error) = result { return Some(error); }
                }
                self.report(result, format!("{} {}", tr("Done:"), display_name(&path)));
                self.home = false;
            }
        }
        None
    }

    fn new_document(&mut self) {
        self.request_document_action(DocumentAction::New);
    }

    fn create_blank(&mut self) {
        let result = self.app.new_document();
        if result.is_ok() {
            self.path = None;
            self.opened_version = None;
            self.home = false;
            self.zoom = self.default_zoom();
        }
        self.report(result, tr("New document"));
    }

    fn new_from_template(&mut self, id: &str) {
        if !self.commit_text() {
            return;
        }
        let result = self.app.new_from_template(id);
        if result.is_ok() {
            self.path = None;
            self.home = false;
            self.zoom = self.default_zoom();
        }
        self.report(result, tr("New document"));
    }

    // ----- commands -------------------------------------------------------------------

    fn is_print(&self, id: u16, title: &str) -> bool {
        self.app.default_print_command() == Some(id) || title.trim_start_matches('&').to_ascii_lowercase().starts_with("print")
    }

    /// The app's ordinary Print command (File > Print…, Ctrl+P). Every job prints through CUPS as a PDF: PDF jobs
    /// as they are, scene pages drawn into one (`suite42_app::print_pdf`).
    fn pdf_print_command(&self) -> Option<u16> {
        self.app.default_print_command()
    }

    /// Open the print dialog for a print job, made a PDF first if it is pages of scenes.
    fn start_print(&mut self, job: suite42_app::PrintJob) {
        let (pdf, fit) = match suite42_app::print_pdf::job_pdf(job) {
            Ok(pdf) => pdf,
            Err(error) => {
                self.report(Err(error), String::new());
                return;
            }
        };
        // Linux: the system print dialog with its preview, through the XDG portal.
        #[cfg(target_os = "linux")]
        if self.start_print_portal(pdf.clone(), fit) {
            return;
        }
        match crate::print::PdfPrint::new(pdf, fit, &self.spooler) {
            Ok(job) => self.print = Some(job),
            Err(error) => self.report(Err(error), String::new()),
        }
    }

    /// Whether the Linux host can carry out a command (no printing or Windows-only dialogs).
    fn available(&self, id: u16) -> bool {
        if let Some(request) = self.app.clipboard_request(id) {
            return matches!(
                request,
                suite42_app::ClipboardRequest::WriteText(_) | suite42_app::ClipboardRequest::WriteDataAndText { .. }
            );
        }
        match self.app.dialog_request(id) {
            None => true,
            Some(d) => matches!(
                d,
                DialogRequest::Confirmation { .. }
                    | DialogRequest::Information { .. }
                    | DialogRequest::RichTextStatistics { .. }
                    | DialogRequest::GridChoices { .. }
                    | DialogRequest::Color(_)
                    | DialogRequest::Font
            ),
        }
    }

    fn command_enabled(&self, id: u16) -> bool {
        match id {
            UNDO => self.app.can_undo(),
            REDO => self.app.can_redo(),
            _ => self.app.enabled(id) && self.app.command_state(id).enabled,
        }
    }

    pub(crate) fn command(&mut self, ctx: &egui::Context, id: u16) {
        if !self.commit_text() {
            return;
        }
        if let Some(request) = self.app.clipboard_request(id) {
            match request {
                suite42_app::ClipboardRequest::WriteText(text)
                | suite42_app::ClipboardRequest::WriteDataAndText { text, .. } => {
                    ctx.copy_text(text);
                    self.notify(tr("Copied"));
                }
                _ => self.notify(tr("Reading the clipboard from this command is not available on Linux yet")),
            }
            return;
        }
        if self.app.prints_pdf(id) {
            match self.app.print_job(id) {
                Some(job) => self.start_print(job),
                None => self.notify(tr("This document cannot be printed")),
            }
            return;
        }
        // Scene jobs (XLS42, PPT42) are ready at once; IMG42 and SCN42 render theirs in the background through
        // `action` and hand them over in `take_pending_print_job` (see `draw`).
        if let Some(job) = self.app.print_job(id) {
            self.start_print(job);
            return;
        }
        if self.app.rich_preview(id).is_some() {
            self.notify(tr("Printing is not available on Linux yet"));
            return;
        }
        if let Some(request) = self.app.dialog_request(id) {
            self.dialog = match request {
                DialogRequest::Confirmation { title, text } => Some(Dialog::Confirm { id, title: clean(title), text }),
                DialogRequest::Information { title, text } | DialogRequest::RichTextStatistics { title, text, .. } => {
                    Some(Dialog::Info { title: clean(title), text })
                }
                DialogRequest::GridChoices { values, checked } => Some(Dialog::Choices { id, values, checked }),
                DialogRequest::Color(color) => Some(Dialog::Color { id, color }),
                DialogRequest::Font => match self.app.font_choice(id) {
                    Some(choice) => Some(Dialog::Font { id, choice }),
                    None => {
                        self.notify(tr("Select text within one paragraph"));
                        None
                    }
                },
                _ => {
                    self.notify(tr("This command needs a dialog that is not available on Linux yet"));
                    None
                }
            };
            return;
        }
        if let Some(request) = self.app.input_request(id) {
            let mut multiline = self.app.input_multiline_fields(id);
            if self.app.multiline_input(id) && !multiline.contains(&0) {
                multiline.push(0);
            }
            self.show_form(InputForm {
                id,
                title: clean(request.title),
                fields: request.fields.into_iter().map(|(l, v)| (clean(l), v)).collect(),
                choices: self.app.input_choices(id),
                multiline,
                password: self.app.password_input(id),
                file_action: false,
                live: self.app.input_live(id),
                applied: None,
                initial: None,
                path: None,
            });
            return;
        }
        let result = self.app.action(id);
        self.report(result, tr("Done"));
    }

    /// The toolbar's primary text button, if the app has one (LBL42's Print…).
    pub(crate) fn toolbar_primary_title(&self) -> Option<String> {
        let id = self.app.toolbar_primary()?;
        Some(self.app_commands().into_iter().find(|c| c.1 == id).map(|c| clean(&c.2)).unwrap_or_else(|| tr("Print…")))
    }

    /// App commands in menu order: (group, id, title, accelerator).
    fn app_commands(&self) -> Vec<(String, u16, String, Option<String>)> {
        let mut out: Vec<(String, u16, String, Option<String>)> = Vec::new();
        let mut push = |group: &str, id: u16, title: &str, acc: Option<&str>| {
            if id == UNDO || id == REDO {
                return;
            }
            match out.iter_mut().find(|c| c.1 == id) {
                // A menu action listed again in `command_specs` lends it its accelerator (DOC42's View > Pages, Ctrl+1).
                Some(known) => {
                    if known.3.is_none() {
                        known.3 = acc.map(str::to_string);
                    }
                }
                None => out.push((group.to_string(), id, title.to_string(), acc.map(str::to_string))),
            }
        };
        for (id, title) in self.app.actions() {
            push("Edit", *id, title, None);
        }
        for (id, title) in self.app.view_actions() {
            push("View", *id, title, None);
        }
        for spec in self.app.command_specs() {
            push(spec.group, spec.id, spec.title, spec.accelerator);
        }
        out
    }

    /// Toolbar commands: the app's toolbar set, each as an icon button. A curated set (twelve
    /// or fewer) shows every command, with the generic command glyph where the suite has none;
    /// a larger set shows only the commands that have a suite icon.
    pub(crate) fn toolbar_commands(&self) -> Vec<(u16, String, Icon, bool)> {
        let all = self.app_commands();
        let visible: Vec<_> = all
            .iter()
            .filter(|c| self.app.toolbar_command_visible(c.1) && !self.is_print(c.1, &c.2))
            .collect();
        let curated = visible.len() <= 12;
        let mut out = Vec::new();
        let mut group = None;
        for (g, id, title, _) in visible {
            let icon = match icons::for_command(&title.replace('&', "")) {
                Some(icon) => icon,
                None if curated => Icon::Command,
                None => continue,
            };
            if !self.available(*id) {
                continue;
            }
            let new_group = group.as_ref() != Some(g);
            group = Some(g.clone());
            out.push((*id, clean(title), icon, new_group));
        }
        out
    }

    // ----- frame ----------------------------------------------------------------------

    pub fn draw(&mut self, root: &mut Ui) {
        let ctx = root.ctx().clone();
        if !self.styled {
            theme::install(&ctx);
            self.styled = true;
        }
        self.icons.load(&ctx);
        if self.app.poll_background() {
            self.refresh();
        }
        // A print job prepared in the background (IMG42, SCN42) opens the print dialog once it is ready.
        if let Some(job) = self.app.take_pending_print_job() {
            match job {
                Ok(job) => self.start_print(job),
                Err(error) => self.report(Err(error), String::new()),
            }
        }
        if let Some(path) = self.app.take_pending_open() {
            self.open_path(&path);
        }
        if let Some(id) = self.app.take_pending_command() {
            if id == OPEN {
                self.choose_open();
            } else if self.app.file_actions().iter().any(|a| a.id == id) {
                self.file_action(id);
            } else {
                self.command(&ctx, id);
            }
        }
        if self.text_edited && self.edited_at.is_some_and(|t| t.elapsed() > Duration::from_millis(900)) {
            let _ = self.commit_text(); // The idle editor stays available on rejection.
        }
        ctx.request_repaint_after(Duration::from_millis(self.app.background_poll_ms().max(50) as u64));
        let modal_open = self.files.is_some()
            || self.dialog.is_some()
            || self.pending_document.is_some()
            || self.save_conflict
            || self.print.is_some()
            || self.keys_window
            || self.settings_window
            || self.templates_window
            || self.about;
        // Another window of this app chose Quit (Ctrl+Q): close this one too, through the unsaved-changes prompt.
        if self.spawn_windows && !self.close_approved && self.pending_document.is_none() {
            if crate::quit_signal::received(self.app.name(), self.started) {
                self.started = std::time::SystemTime::now();
                self.request_document_action(DocumentAction::Close);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.close_approved {
            if !modal_open {
                self.request_document_action(DocumentAction::Close);
            }
            if !self.close_approved {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }
        if !modal_open && self.pending_document.is_none() && !self.close_approved {
            self.handle_shortcuts(&ctx);
        }
        let title = self.system_title();
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
        self.resize_edges(&ctx);
        let p = theme::palette(&ctx);
        if self.home {
            self.home_ui(root, &p);
        } else {
            self.document_ui(root, &p);
        }
        self.overlays(&ctx, &p);
        if self.templates_window {
            self.templates_window_ui(&ctx, &p);
        }
        if self.close_approved {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.scenes.end_frame();
    }

    // ----- shared widgets -------------------------------------------------------------

    fn icon_button(&self, ui: &mut Ui, icon: Icon, label: &str, enabled: bool, checked: bool, p: &Palette) -> Response {
        // Tool buttons: 30 × 28, radius 6; a checked tool sits on the app's soft tint with an accent icon.
        let size = Vec2::new(30.0, 28.0);
        let (rect, response) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
        let (soft, _) = theme::pill(&self.info, p);
        let label = label.to_string();
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::Button, enabled, &label);
            info.selected = checked.then_some(true);
            info
        });
        let bg = if checked {
            soft
        } else if enabled && response.is_pointer_button_down_on() {
            p.pressed
        } else if enabled && response.hovered() {
            p.hover
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, f32::from(theme::RADIUS_TOOL), bg);
        let color = if !enabled {
            p.icon.gamma_multiply(0.38)
        } else if checked {
            theme::accent_text(&self.info, p)
        } else {
            p.icon
        };
        self.icons.paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(18.0)), icon, color);
        response.on_hover_text(label)
    }

    /// The entries of an app's toolbar menu (`App::toolbar_menu`); returns the chosen command.
    fn toolbar_menu_items(&self, ui: &mut Ui, menu: &[Option<(u16, &'static str)>]) -> Option<u16> {
        let mut picked = None;
        for entry in menu {
            match entry {
                None => {
                    ui.separator();
                }
                Some((id, title)) => {
                    if self.menu_item(ui, None, &tr(title), None, self.command_enabled(*id), false).clicked() {
                        picked = Some(*id);
                        ui.close();
                    }
                }
            }
        }
        picked
    }

    fn menu_item(&self, ui: &mut Ui, icon: Option<Icon>, title: &str, shortcut: Option<&str>, enabled: bool, checked: bool) -> Response {
        let image = if checked {
            self.icons.image(Icon::Check, 16.0)
        } else if let Some(icon) = icon {
            self.icons.image(icon, 16.0)
        } else {
            self.icons.image(Icon::Check, 16.0).tint(Color32::TRANSPARENT)
        };
        let mut button = egui::Button::new((image, title))
            .image_tint_follows_text_color(true)
            .min_size(Vec2::new(ui.available_width().max(200.0), 30.0));
        if let Some(s) = shortcut {
            button = button.shortcut_text(RichText::new(s).size(12.5));
        }
        ui.add_enabled(enabled, button)
    }

    fn separator(ui: &mut Ui, p: &Palette, vertical: bool) {
        if vertical {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(13.0, 20.0), Sense::hover());
            ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, p.separator));
        } else {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 13.0), Sense::hover());
            ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, p.line));
        }
    }

    /// An accessible landmark over a laid-out region, so tests and screen readers find it by name.
    fn landmark(ui: &Ui, rect: Rect, role: Role, name: &str) {
        let response = ui.interact(rect, ui.scope_id().with(("landmark", name)), Sense::hover());
        let name = name.to_string();
        response.widget_info(|| WidgetInfo::labeled(role, true, &name));
    }

    // ----- start window ---------------------------------------------------------------
    //
    // The suite's start window on every platform: a tinted left column (app mark, name, one line about the
    // app, the primary "New …" and a secondary "Open…", the language at the bottom) and on the right the
    // "New" tab (blank document, then the app's templates) and the "Recent" tab (search and recent files).

    fn template_preview(&mut self, ctx: &egui::Context, id: &str) -> Option<egui::TextureHandle> {
        if let Some(texture) = self.previews.get(id) {
            return texture.clone();
        }
        let texture = self.app.template_preview(id).filter(|p| p.rgba.len() == (p.width * p.height * 4) as usize).map(|p| {
            let image = egui::ColorImage::from_rgba_unmultiplied([p.width as usize, p.height as usize], &p.rgba);
            ctx.load_texture(format!("template-{id}"), image, egui::TextureOptions::LINEAR)
        });
        self.previews.insert(id.to_string(), texture.clone());
        texture
    }

    /// One card of the "New" tab: a preview well, the title and one or two lines of description.
    fn card(&self, ui: &mut Ui, card: &start::TemplateCard, preview: Option<&egui::TextureHandle>, blank: bool, p: &Palette) -> Response {
        let (title, description) = (card.title.as_str(), card.description.as_str());
        let (rect, response) = ui.allocate_exact_size(Vec2::new(176.0, 228.0), Sense::click());
        let border = if response.hovered() { self.info.accent } else { p.line };
        ui.painter().rect(rect, f32::from(theme::RADIUS_CARD), p.surface, Stroke::new(1.0, border), StrokeKind::Inside);
        let well = Rect::from_min_size(rect.min + Vec2::new(8.0, 8.0), Vec2::new(rect.width() - 16.0, 120.0));
        ui.painter().rect_filled(well, f32::from(theme::RADIUS_CHIP), p.field);
        match preview {
            Some(texture) => {
                let size = texture.size_vec2();
                let scale = ((well.width() - 20.0) / size.x).min((well.height() - 20.0) / size.y);
                let shown = Rect::from_center_size(well.center(), size * scale);
                ui.painter().image(texture.id(), shown, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
            None if blank => {
                let page = Rect::from_center_size(well.center(), Vec2::new(64.0, 84.0));
                ui.painter().rect(page, 3.0, Color32::WHITE, Stroke::new(1.0, theme::LIGHT.separator), StrokeKind::Inside);
                self.icons.paint(ui.painter(), Rect::from_center_size(page.center(), Vec2::splat(30.0)), Icon::Plus, self.info.accent);
            }
            None => {
                self.icons.paint(ui.painter(), Rect::from_center_size(well.center(), Vec2::splat(32.0)), Icon::NewFile, p.muted);
            }
        }
        let text = Rect::from_min_max(Pos2::new(rect.left() + 10.0, well.bottom() + 8.0), Pos2::new(rect.right() - 10.0, rect.bottom() - 6.0));
        let painter = ui.painter_at(text);
        let title_galley = painter.layout(title.to_string(), theme::semibold(13.5), p.text, text.width());
        let title_h = title_galley.size().y.min(36.0);
        painter.galley(text.min, title_galley, p.text);
        let mut y = title_h + 4.0;
        if !description.is_empty() {
            let galley = painter.layout(description.to_string(), FontId::proportional(11.5), p.muted, text.width());
            y += galley.size().y.min(30.0) + 3.0;
            painter.galley(text.min + Vec2::new(0.0, title_h + 4.0), galley, p.muted);
        }
        if !card.detail.is_empty() {
            let galley = painter.layout(card.detail.clone(), FontId::proportional(10.5), self.info.accent, text.width());
            painter.galley(text.min + Vec2::new(0.0, y), galley, self.info.accent);
        }
        let label = title.to_string();
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
        if description.is_empty() {
            response
        } else {
            response.on_hover_text(description)
        }
    }

    /// The app's choices above the cards (LBL42: shelf, A4 sheets or label printer, printer, label size). A change
    /// asks the app for its templates and their previews again.
    fn template_filters(&mut self, ui: &mut Ui, p: &Palette) {
        let filters = self.app.template_filters();
        if filters.is_empty() {
            return;
        }
        let mut picked: Option<(String, usize)> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 8.0);
            for filter in &filters {
                if filter.segmented() {
                    let group = ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (i, option) in filter.options.iter().enumerate() {
                            let on = i == filter.selected;
                            // Filter chips: radius 8, outlined; the chosen one on the app's soft tint.
                            let (soft, ink) = theme::pill(&self.info, p);
                            let button = egui::Button::new(RichText::new(option).size(13.0).color(if on { ink } else { p.text }))
                                .fill(if on { soft } else { Color32::TRANSPARENT })
                                .stroke(if on { Stroke::NONE } else { Stroke::new(1.0, p.separator) })
                                .corner_radius(theme::RADIUS_CHIP)
                                .min_size(Vec2::new(0.0, 28.0));
                            let response = ui.add(button);
                            let label = option.clone();
                            response.widget_info(|| {
                                let mut info = WidgetInfo::labeled(Role::RadioButton, true, &label);
                                info.selected = Some(on);
                                info
                            });
                            if response.clicked() && !on {
                                picked = Some((filter.id.clone(), i));
                            }
                        }
                    });
                    Self::landmark(ui, group.response.rect, Role::RadioGroup, &filter.label);
                    ui.add_space(14.0);
                } else {
                    ui.label(RichText::new(&filter.label).size(13.0).color(p.muted));
                    let current = filter.options.get(filter.selected).cloned().unwrap_or_default();
                    let button = egui::Button::new(RichText::new(format!("{current}  ▾")).size(13.0).color(p.text)).corner_radius(theme::RADIUS_CHIP).min_size(Vec2::new(0.0, 28.0));
                    let menu = egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
                        for (i, option) in filter.options.iter().enumerate() {
                            if ui.selectable_label(i == filter.selected, option).clicked() {
                                if i != filter.selected {
                                    picked = Some((filter.id.clone(), i));
                                }
                                ui.close();
                            }
                        }
                    });
                    let label = filter.label.clone();
                    menu.0.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &label));
                    ui.add_space(14.0);
                }
            }
        });
        ui.add_space(12.0);
        if let Some((id, index)) = picked {
            self.app.set_template_filter(&id, index);
            self.templates = None;
            self.previews.clear();
        }
    }

    // ----- document window ------------------------------------------------------------

    fn document_ui(&mut self, root: &mut Ui, p: &Palette) {
        let ctx = root.ctx().clone();
        let kind = self.kind();
        self.header_bar(root, &ctx, p);
        if self.show_strip {
            self.tool_strip(root, &ctx, p);
        }
        if self.show_status {
            self.status_bar(root, &ctx, kind, p);
        }
        if self.inspector {
            self.inspector_ui(root, &ctx, p);
        }
        if self.persist && self.inspector != self.inspector_saved {
            self.inspector_saved = self.inspector;
            let _ = suite42_app::window_layout::save_inspector(self.app.name(), self.inspector);
        }
        let sidebar = self.show_sidebar;
        match kind {
            Kind::Table => {
                let (rows, cols) = self.table_grid_bounds();
                self.handle_table_keys(&ctx, rows, cols);
                self.sheet_tabs(root, p);
                self.formula_bar(root, p);
                egui::CentralPanel::default().frame(Frame::new().fill(p.grid_cell)).show(root, |ui| self.grid(ui, p));
            }
            Kind::Canvas => {
                egui::CentralPanel::default().frame(Frame::new().fill(p.canvas)).show(root, |ui| self.interactive_canvas(ui, p));
            }
            Kind::Slides => {
                if sidebar {
                    self.slide_strip(root, p);
                }
                egui::CentralPanel::default().frame(Frame::new().fill(p.canvas)).show(root, |ui| self.slide_canvas(ui, p));
            }
            Kind::Image => {
                if sidebar {
                    self.item_list(root, p);
                }
                egui::CentralPanel::default().frame(Frame::new().fill(p.canvas)).show(root, |ui| self.image_canvas(ui, p));
            }
            Kind::Text => {
                if !sidebar {
                } else if self.app.name() == "PDF42" {
                    self.page_strip(root, p);
                } else {
                    self.item_list(root, p);
                }
                egui::CentralPanel::default().frame(Frame::new().fill(p.canvas)).show(root, |ui| self.page(ui, p));
            }
        }
    }

    /// The window's title for the system (task switcher, dock): "File — DOC42".
    fn system_title(&self) -> String {
        if self.home {
            format!("{} · {}", self.app.name(), tr(self.info.title))
        } else {
            format!("{} — {}", self.file_title(), self.app.name())
        }
    }

    /// The readable part of `App::status` for the status chip: its first field (word count,
    /// page or slide position, picture size), or nothing when that field looks like debug output.
    /// Spreadsheets show the sheet and cell in the tabs and the formula bar instead.
    pub(crate) fn status_summary(&self) -> Option<String> {
        if self.home || matches!(self.kind(), Kind::Table) {
            return None;
        }
        let status = self.app.status();
        let first = status.split('|').next().unwrap_or_default().trim().to_string();
        let debug = first.is_empty() || first.contains(['[', ']', '{', '}', '=']) || first.ends_with(':');
        (!debug).then_some(first)
    }

    fn step_zoom(&mut self, dir: i32) {
        const STEPS: [f32; 9] = [0.5, 0.67, 0.75, 0.9, 1.0, 1.25, 1.5, 2.0, 3.0];
        let current = self.zoom.unwrap_or(1.0);
        let i = STEPS.iter().position(|z| *z >= current - 0.001).unwrap_or(4) as i32;
        let next = (i + dir).clamp(0, STEPS.len() as i32 - 1) as usize;
        self.zoom = Some(STEPS[next]);
    }

    // ----- canvases -------------------------------------------------------------------

    /// The text editor in place of the page: DOC42's Markup view and text/source files.
    fn source_page(&mut self, ui: &mut Ui, p: &Palette, editor: suite42_app::SourceEditor) {
        use crate::text_views::CodeAction;
        let zoom = self.zoom.unwrap_or(1.0);
        if let Some(selection) = self.app.take_source_selection() {
            self.code_editor.requested = Some(selection);
        }
        let mut out = None;
        let tint = if p.dark { Color32::from_white_alpha(10) } else { Color32::from_black_alpha(10) };
        let frame = Frame::new().fill(p.paper).inner_margin(Margin::symmetric(8, 10)).show(ui, |ui| {
            let scroll = if editor.wrap { egui::ScrollArea::vertical() } else { egui::ScrollArea::both() };
            scroll.auto_shrink([false, false]).show(ui, |ui| {
                out = Some(self.code_editor.show(ui, &mut self.text, self.app.as_ref(), &editor, zoom, p.paper_text, p.muted, tint));
            });
        });
        Self::landmark(ui, frame.response.rect, Role::Document, "Text");
        let Some(out) = out else { return };
        if out.changed {
            self.text_edited = true;
            self.edited_at = Some(Instant::now());
        }
        if out.selection_changed {
            self.app.set_source_selection(self.code_editor.selection);
        }
        let ctx = ui.ctx().clone();
        match out.action {
            Some(CodeAction::Key(key)) => {
                if self.commit_text() {
                    match self.app.source_key(key, self.code_editor.selection) {
                        Ok(Some(selection)) => {
                            self.reload();
                            self.app.take_source_selection();
                            self.code_editor.requested = Some(selection);
                        }
                        Ok(None) => {}
                        Err(e) => self.snack = Some(Snack { text: e, error: true, first_frame_time: None }),
                    }
                }
            }
            Some(CodeAction::Undo) => {
                if self.commit_text() && self.app.can_undo() {
                    self.command(&ctx, UNDO);
                }
            }
            Some(CodeAction::Redo) => {
                if self.commit_text() && self.app.can_redo() {
                    self.command(&ctx, REDO);
                }
            }
            Some(CodeAction::Command(id)) => {
                if self.command_enabled(id) {
                    self.command(&ctx, id);
                }
            }
            None => {
                if out.lost {
                    let _ = self.commit_text(); // A rejected edit stays in the editor.
                }
            }
        }
    }

    /// Read-only pages as printed (DOC42's Pages view): sheets stacked in a scroll area, each page's scene drawn
    /// from its top-left margin corner.
    fn pages_page(&mut self, ui: &mut Ui, p: &Palette, view: suite42_app::PageView) {
        let scale = 96.0 / 72.0 * f32::from(view.zoom_percent.clamp(25, 400)) / 100.0 * self.zoom.unwrap_or(1.0);
        let frame = egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(20.0);
            for page in view.pages.iter() {
                let g = page.geometry;
                let size = Vec2::new(g.width_twips as f32, g.height_twips as f32) / 20.0 * scale;
                let avail = ui.available_width();
                let (outer, _) = ui.allocate_exact_size(Vec2::new(avail.max(size.x + 32.0), size.y + 20.0), Sense::hover());
                let sheet = Rect::from_min_size(Pos2::new(outer.center().x - size.x / 2.0, outer.min.y), size);
                if ui.is_rect_visible(sheet) {
                    ui.painter().add(theme::paper_shadow(p.dark).as_shape(sheet, 0.0));
                    ui.painter().rect_filled(sheet, 0.0, Color32::WHITE);
                    let origin = sheet.min + Vec2::new(g.margin_left_twips as f32, g.margin_top_twips as f32) / 20.0 * scale;
                    scene::paint_at(ui, &mut self.scenes, &page.scene, origin, scale, sheet);
                }
            }
        });
        Self::landmark(ui, frame.inner_rect, Role::Document, "Pages");
    }

    fn page(&mut self, ui: &mut Ui, p: &Palette) {
        if let Some(view) = self.app.page_view() {
            self.pages_page(ui, p, view);
            return;
        }
        if let Some(editor) = self.app.source_editor() {
            self.source_page(ui, p, editor);
            return;
        }
        let zoom = self.zoom.unwrap_or(1.0);
        let readonly = self.app.text_readonly();
        // DOC42's Continuous view: no sheet, the text runs at the window's width with a comfortable margin.
        let continuous = self.app.continuous_layout() == Some(true);
        let mut page_w = 816.0 * zoom;
        let page_h = if continuous { ui.available_height() - 40.0 } else { 1056.0 * zoom };
        let (mut mx, my) = (96.0 * zoom, if continuous { 24.0 } else { 84.0 * zoom });
        let mut changed = false;
        let mut lost = false;
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(20.0);
            let avail = ui.available_width();
            if continuous {
                page_w = (avail - 32.0).max(240.0);
                mx = 48.0f32.min(page_w / 8.0);
            }
            let left = ((avail - page_w) / 2.0).max(16.0);
            ui.horizontal(|ui| {
                ui.add_space(left);
                if readonly && self.app.name() == "PDF42" && !self.app.items().is_empty() {
                    let preview = self.pdf_page.get_or_insert_with(|| crate::pdf_page::Preview::new(ui.ctx().clone(), self.app.pdf_page_source(), [1500, 2000]));
                    let frame = ui.vertical(|ui| preview.show(ui, page_w));
                    Self::landmark(ui, frame.response.rect, Role::Document, "Page");
                    return;
                }
                let frame = ui.vertical(|ui| {
                    // Paper grows with its text; at least one page tall.
                    let top = ui.cursor().min;
                    let paper = ui.painter().add(egui::Shape::Noop);
                    let content = ui.scope_builder(
                        egui::UiBuilder::new().max_rect(Rect::from_min_size(top + Vec2::new(mx, my), Vec2::new(page_w - 2.0 * mx, f32::INFINITY))),
                        |ui| {
                        ui.set_width(page_w - 2.0 * mx);
                        ui.set_min_height(page_h - 2.0 * my);
                        let v = ui.visuals_mut();
                        v.text_cursor.stroke = Stroke::new(1.5, p.paper_text);
                        v.selection.bg_fill = Color32::from_rgb(0xc9, 0xdc, 0xfb);
                        v.override_text_color = Some(p.paper_text);
                        if let Some(blocks) = self.app.markup_blocks() {
                            self.markup_body.show(ui, blocks, self.app.markup_folder(), zoom, p.paper_text);
                        } else if let Some(document) = self.app.document_body() {
                            self.document_body.show(ui, document, zoom, p.paper_text);
                        } else if readonly {
                            ui.add(egui::Label::new(RichText::new(&self.text).size(15.0 * zoom).color(p.paper_text)).wrap());
                        } else {
                            let edit = egui::TextEdit::multiline(&mut self.text)
                                .id_salt("document-text")
                                .frame(egui::Frame::NONE)
                                .font(FontId::proportional(15.0 * zoom))
                                .text_color(p.paper_text)
                                .desired_width(f32::INFINITY)
                                .desired_rows(((page_h - 2.0 * my) / (22.0 * zoom)) as usize)
                                .lock_focus(true);
                            let response = ui.add(edit);
                            response.widget_info(|| WidgetInfo::labeled(Role::MultilineTextInput, true, "Document text"));
                            changed = response.changed();
                            lost = response.lost_focus();
                        }
                    });
                    let bottom = (content.response.rect.bottom() + my).max(top.y + page_h);
                    let rect = Rect::from_min_max(top, Pos2::new(top.x + page_w, bottom));
                    let sheet = if continuous {
                        egui::Shape::rect_filled(rect, 6.0, p.paper)
                    } else {
                        egui::Shape::Vec(vec![theme::paper_shadow(p.dark).as_shape(rect, 0.0).into(), egui::Shape::rect_filled(rect, 0.0, p.paper)])
                    };
                    ui.painter().set(paper, sheet);
                    ui.allocate_rect(rect, Sense::hover());
                    rect
                });
                Self::landmark(ui, frame.inner, Role::Document, if continuous { "Continuous" } else { "Page" });
            });
            ui.add_space(32.0);
        });
        if changed {
            self.text_edited = true;
            self.edited_at = Some(Instant::now());
        }
        if let Some(selection) = self.markup_body.selection() {
            self.app.set_rich_selection(selection);
        }
        if lost || self.document_body.commit_requested() || self.markup_body.commit_requested() {
            let _ = self.commit_text(); // Keep the editor and any rejected draft on screen.
        }
    }

    fn image_canvas(&mut self, ui: &mut Ui, p: &Palette) {
        let ctx = ui.ctx().clone();
        if self.texture.is_none() {
            let Some((w, h, pixels)) = self.app.image() else { return };
            if pixels.len() != (w as usize) * (h as usize) * 4 {
                return;
            }
            let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &pixels);
            self.texture = Some(ctx.load_texture(format!("doc-{}", self.image_stamp), image, Default::default()));
        }
        let Some(texture) = self.texture.as_ref() else { return };
        let size = texture.size_vec2();
        let area = ui.available_size() - Vec2::splat(48.0);
        let scale = match self.zoom {
            None => (area.x / size.x).min(area.y / size.y).min(1.0),
            Some(z) => z,
        };
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            let shown = size * scale;
            let full = Vec2::new(shown.x.max(ui.available_width() - 48.0), shown.y.max(ui.available_height() - 48.0)) + Vec2::splat(48.0);
            let (outer, _) = ui.allocate_exact_size(full, Sense::hover());
            let rect = Rect::from_center_size(outer.center(), shown);
            let shadow = theme::paper_shadow(p.dark).as_shape(rect, 0.0);
            ui.painter().add(shadow);
            ui.painter().image(texture.id(), rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            Self::landmark(ui, rect, Role::Image, "Picture");
        });
    }

    /// The app's scene fitted to the window (or at the chosen zoom, scrolled), with pointer and key events in
    /// scene coordinates.
    fn interactive_canvas(&mut self, ui: &mut Ui, p: &Palette) {
        let Some(scene) = self.app.canvas_scene() else { return };
        let size = scene::scene_size(&scene);
        let area = ui.available_size() - Vec2::splat(16.0);
        let fit = (area.x / size.x).min(area.y / size.y).max(0.1);
        let scale = self.zoom.unwrap_or(fit);
        let mut events = Vec::new();
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            let shown = size * scale;
            let full = Vec2::new(shown.x.max(ui.available_width()), shown.y.max(ui.available_height()));
            let (outer, response) = ui.allocate_exact_size(full, Sense::click_and_drag());
            let rect = Rect::from_center_size(outer.center(), shown);
            ui.painter().add(theme::paper_shadow(p.dark).as_shape(rect, 0.0));
            scene::paint(ui, &mut self.scenes, &scene, rect);
            Self::landmark(ui, rect, Role::Document, "Label canvas");
            let point = |pos: Pos2| suite42_app::Point { x: f64::from((pos.x - rect.min.x) / scale), y: f64::from((pos.y - rect.min.y) / scale) };
            let (pressed, released, position, moved) = ui.input(|i| {
                (i.pointer.primary_pressed(), i.pointer.primary_released(), i.pointer.interact_pos(), i.pointer.delta() != Vec2::ZERO)
            });
            if let Some(pos) = position {
                if pressed && response.hovered() && rect.contains(pos) {
                    self.canvas_pressed = true;
                    events.push(suite42_app::CanvasEvent::PointerDown(point(pos)));
                }
                if response.double_clicked() && rect.contains(pos) {
                    events.push(suite42_app::CanvasEvent::DoubleClick(point(pos)));
                }
                if self.canvas_pressed && moved && !pressed {
                    events.push(suite42_app::CanvasEvent::PointerMove(point(pos)));
                }
                if self.canvas_pressed && released {
                    self.canvas_pressed = false;
                    events.push(suite42_app::CanvasEvent::PointerUp(point(pos)));
                }
            } else if self.canvas_pressed && released {
                self.canvas_pressed = false;
                events.push(suite42_app::CanvasEvent::Cancel);
            }
            let typing = ui.ctx().memory(|m| m.focused().is_some()) && ui.ctx().egui_wants_keyboard_input();
            if response.hovered() && !typing {
                // Windows virtual-key codes, as the Win32 host sends them.
                for (key, code) in [(Key::Delete, 0x2e), (Key::ArrowLeft, 0x25), (Key::ArrowUp, 0x26), (Key::ArrowRight, 0x27), (Key::ArrowDown, 0x28), (Key::Escape, 0x1b)] {
                    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                        events.push(suite42_app::CanvasEvent::Key { code, modifiers: 0 });
                    }
                }
            }
        });
        for event in events {
            if let Err(error) = self.app.canvas_event(event) {
                self.snack = Some(Snack { text: error, error: true, first_frame_time: None });
            }
        }
    }

    fn slide_canvas(&mut self, ui: &mut Ui, p: &Palette) {
        let notes_h = 120.0;
        let full = ui.available_rect_before_wrap();
        let canvas = Rect::from_min_max(full.min, Pos2::new(full.max.x, full.max.y - notes_h));
        if let Some(scene) = self.app.canvas_scene() {
            let size = scene::scene_size(&scene);
            let area = canvas.shrink2(Vec2::new(32.0, 20.0));
            let fit = (area.width() / size.x).min(area.height() / size.y);
            let scale = self.zoom.unwrap_or(fit);
            let rect = Rect::from_center_size(area.center(), size * scale);
            ui.painter().add(theme::paper_shadow(p.dark).as_shape(rect, 0.0));
            ui.painter().rect_filled(rect, 0.0, p.paper);
            scene::paint(ui, &mut self.scenes, &scene, rect);
            Self::landmark(ui, rect, Role::Document, "Slide");
        }
        // Slide text below the slide: first line is the title, the rest the body.
        let notes = Rect::from_min_max(Pos2::new(full.min.x, full.max.y - notes_h), full.max);
        ui.painter().rect_filled(notes, 0.0, if p.dark { p.surface } else { Color32::WHITE });
        ui.painter().hline(notes.x_range(), notes.top(), Stroke::new(1.0, p.line));
        let mut changed = false;
        let mut lost = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(notes.shrink2(Vec2::new(32.0, 12.0))), |ui| {
            ui.label(RichText::new(tr("Slide text — first line is the title")).size(12.0).color(p.muted));
            egui::ScrollArea::vertical().show(ui, |ui| {
                let response = ui.add(
                    egui::TextEdit::multiline(&mut self.text)
                        .id_salt("slide-text")
                        .frame(egui::Frame::NONE)
                        .desired_width(f32::INFINITY)
                        .desired_rows(3)
                        .text_color(p.text),
                );
                response.widget_info(|| WidgetInfo::labeled(Role::MultilineTextInput, true, "Slide text"));
                changed = response.changed();
                lost = response.lost_focus();
            });
        });
        if changed {
            self.text_edited = true;
            self.edited_at = Some(Instant::now());
        }
        if lost && self.commit_text() {
            self.reload();
        }
    }

    fn slide_strip(&mut self, root: &mut Ui, p: &Palette) {
        let items = self.app.items();
        let selected = self.app.selected();
        let mut clicked = None;
        let panel = egui::Panel::left("slides")
            .exact_size(212.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.side).inner_margin(Margin { left: 0, right: 12, top: 8, bottom: 8 }))
            .show(root, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 14.0;
                    for (i, item) in items.iter().enumerate().take(2000) {
                        let (row, response) = ui.allocate_exact_size(Vec2::new(200.0, 92.0), Sense::click());
                        let number = Pos2::new(row.left() + 22.0, row.top() + 2.0);
                        ui.painter().text(number, Align2::RIGHT_TOP, (i + 1).to_string(), FontId::proportional(12.0), p.muted);
                        let card = Rect::from_min_size(Pos2::new(row.left() + 30.0, row.top()), Vec2::new(164.0, 92.0));
                        let ring = if i == selected { Stroke::new(2.0, self.info.accent) } else { Stroke::new(1.0, p.line) };
                        ui.painter().rect_filled(card, 6.0, p.paper);
                        let preview = (card.is_positive() && ui.is_rect_visible(card)).then(|| self.app.presenter_preview(i)).flatten();
                        match preview {
                            Some(scene) => {
                                let size = scene::scene_size(&scene);
                                let s = (card.width() / size.x).min(card.height() / size.y);
                                let inner = Rect::from_center_size(card.center(), size * s);
                                let clip = ui.new_child(egui::UiBuilder::new().max_rect(card));
                                scene::paint(&clip, &mut self.scenes, &scene, inner);
                            }
                            None => {
                                let title = item.split_once(": ").map_or(item.as_str(), |(_, t)| t);
                                ui.painter().text(card.left_top() + Vec2::new(12.0, 10.0), Align2::LEFT_TOP, title, theme::semibold(9.0), p.paper_text);
                            }
                        }
                        ui.painter().rect_stroke(card, 6.0, ring, StrokeKind::Outside);
                        let label = format!("{} {}", tr("Slide"), i + 1);
                        response.widget_info(|| {
                            let mut info = WidgetInfo::labeled(Role::Button, true, &label);
                            info.selected = Some(i == selected);
                            info
                        });
                        if response.clicked() {
                            clicked = Some(i);
                        }
                    }
                });
            });
        let r = panel.response.rect;
        root.painter().vline(r.right(), r.y_range(), Stroke::new(1.0, p.line));
        Self::landmark(root, r, Role::List, "Slides");
        if let Some(i) = clicked {
            if !self.commit_text() { return; }
            self.app.select(i);
            self.reload();
        }
    }

    fn page_strip(&mut self, root: &mut Ui, p: &Palette) {
        let items = self.app.items();
        if items.is_empty() {
            return;
        }
        let selected = self.app.selected();
        let mut clicked = None;
        let panel = egui::Panel::left("pages")
            .exact_size(180.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.side).inner_margin(Margin { left: 12, right: 12, top: 16, bottom: 12 }))
            .show(root, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                let mut source = None;
                egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 150.0, items.len(), |ui, visible| {
                    self.pdf_thumbnails.retain(|i,_| *i >= visible.start.saturating_sub(4) && *i < visible.end.saturating_add(4));
                    for i in visible {
                        let item = &items[i];
                        let preview = self.pdf_thumbnails.entry(i).or_insert_with(|| {
                            let snapshot = source.get_or_insert_with(|| self.app.pdf_page_source()).clone();
                            crate::pdf_page::Preview::new(ui.ctx().clone(), snapshot.map(|s| s.map(|(bytes,_)| (bytes,i))), [192,248])
                        });
                        let (row, response) = ui.allocate_exact_size(Vec2::new(156.0, 150.0), Sense::click());
                        let center = Pos2::new(row.center().x, row.top() + 64.0);
                        let bounds = Vec2::new(132.0, 124.0);
                        let texture = preview.texture(ui);
                        let size = texture.map(|t| {
                            let size = t.size_vec2();
                            size * (bounds.x / size.x).min(bounds.y / size.y)
                        }).unwrap_or(Vec2::new(96.0,124.0));
                        let card = Rect::from_center_size(center,size);
                        ui.painter().add(theme::paper_shadow(p.dark).as_shape(card, 0.0));
                        ui.painter().rect_filled(card, 0.0, p.paper);
                        if let Some(texture) = texture {
                            ui.painter().image(texture.id(), card, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0,1.0)), Color32::WHITE);
                        }
                        if i == selected {
                            ui.painter().rect_stroke(card.expand(3.0), 4.0, Stroke::new(2.0, self.info.accent), StrokeKind::Outside);
                        }
                        let label = item.split(" — ").next().unwrap_or(item).to_string();
                        ui.painter().text(Pos2::new(row.center().x, row.bottom() - 10.0), Align2::CENTER_CENTER, &label, FontId::proportional(12.0), if i == selected { p.text } else { p.muted });
                        let name = label.clone();
                        response.widget_info(|| {
                            let mut info = WidgetInfo::labeled(Role::Button, true, &name);
                            info.selected = Some(i == selected);
                            info
                        });
                        if response.on_hover_text(item).clicked() {
                            clicked = Some(i);
                        }
                    }
                });
            });
        let r = panel.response.rect;
        root.painter().vline(r.right(), r.y_range(), Stroke::new(1.0, p.line));
        Self::landmark(root, r, Role::List, "Pages");
        if let Some(i) = clicked {
            if !self.commit_text() { return; }
            self.app.select(i);
            let thumbnails = std::mem::take(&mut self.pdf_thumbnails);
            self.reload();
            self.pdf_thumbnails = thumbnails;
        }
    }

    fn item_list(&mut self, root: &mut Ui, p: &Palette) {
        if !self.app.list_visible() {
            return;
        }
        let items = self.app.items();
        let selected = self.app.selected();
        let mut clicked = None;
        let panel = egui::Panel::left("items")
            .default_size(220.0)
            .resizable(true)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.side).inner_margin(Margin::symmetric(8, 8)))
            .show(root, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    theme::flat(ui);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (i, item) in items.iter().enumerate().take(5000) {
                        let on = i == selected;
                        // Side lists: no indicator pill; the selected row is bold on a soft row (radius 8).
                        let (soft, ink) = theme::pill(&self.info, p);
                        let text = if on { RichText::new(item).font(theme::semibold(14.0)).color(ink) } else { RichText::new(item).color(p.text) };
                        let button = egui::Button::new(text).fill(if on { soft } else { Color32::TRANSPARENT }).corner_radius(theme::RADIUS_CHIP).min_size(Vec2::new(ui.available_width(), 32.0)).truncate();
                        if ui.add(button).clicked() {
                            clicked = Some(i);
                        }
                    }
                });
            });
        let r = panel.response.rect;
        root.painter().vline(r.right(), r.y_range(), Stroke::new(1.0, p.line));
        Self::landmark(root, r, Role::List, "Side list");
        if let Some(i) = clicked {
            if !self.commit_text() { return; }
            self.app.select(i);
            self.reload();
        }
    }

    // ----- spreadsheet ----------------------------------------------------------------

    fn byte_to_char(s: &str, byte_idx: usize) -> usize {
        let mut idx = byte_idx.min(s.len());
        while idx > 0 && !s.is_char_boundary(idx) {
            idx -= 1;
        }
        s[..idx].chars().count()
    }

    fn char_to_byte(s: &str, char_idx: usize) -> usize {
        s.char_indices().nth(char_idx).map_or(s.len(), |(i, _)| i)
    }

    fn active_formula_bar_id(&self) -> egui::Id {
        self.table_formula.bar_id
    }

    fn table_grid_bounds(&self) -> (usize, usize) {
        let sparse = self.app.sparse_table();
        let dense = if sparse.is_none() { table_rows(self.app.as_ref(), 5000, 200) } else { None };
        let (data_rows, data_cols) = match (&sparse, &dense) {
            (Some(s), _) => (s.len(), s.columns()),
            (None, Some(d)) => (d.len(), d.iter().map(Vec::len).max().unwrap_or(0)),
            _ => (0, 0),
        };
        ((data_rows + 50).max(100).min(100_000), (data_cols + 4).max(26).min(702))
    }

    fn focus_formula_bar_id(ctx: &egui::Context, id: egui::Id, text: &str, caret_byte: usize) {
        let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
        let c = egui::text::CCursor::new(Self::byte_to_char(text, caret_byte));
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(c)));
        state.store(ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
    }

    fn ensure_table_origin(&mut self) {
        if self.table_formula.origin_sheet.is_none() {
            self.table_formula.origin_sheet = self.app.grid_sheets().map(|(_, cur)| cur);
        }
        if self.table_formula.origin_cell.is_none() {
            self.table_formula.origin_cell = self.app.selected_cell();
        }
    }

    fn is_table_pointing(&self, ctx: &egui::Context) -> bool {
        if self.app.text_readonly() {
            return false;
        }
        let bar_id = self.active_formula_bar_id();
        let focused = ctx.memory(|m| m.has_focus(bar_id)) || self.table_formula.bar_active;
        if !focused && !self.text_edited && self.table_formula.focus_caret.is_none() {
            return false;
        }
        let caret = if self.table_formula.caret_byte == 0 && self.text.starts_with('=') && !focused {
            self.text.len()
        } else {
            self.table_formula.caret_byte.min(self.text.len())
        };
        formula_edit::can_insert_reference(&self.text, caret, self.table_formula.pointed)
    }

    fn cross_sheet_name(&self) -> Option<String> {
        let (names, current) = self.app.grid_sheets()?;
        let origin = self.table_formula.origin_sheet.unwrap_or(current);
        if origin != current {
            names.get(current).cloned()
        } else {
            None
        }
    }

    fn point_table_reference(&mut self, ctx: &egui::Context, target: PointTarget, replace: bool) {
        self.ensure_table_origin();
        let sheet = self.cross_sheet_name();
        let caret = self.table_formula.caret_byte.min(self.text.len());
        let (next, pointed, new_caret) = formula_edit::insert_reference(
            &self.text,
            (caret, caret),
            self.table_formula.pointed,
            sheet.as_deref(),
            target,
            replace,
        );
        self.text = next;
        self.text_edited = true;
        self.table_formula.pointed = Some(pointed);
        self.table_formula.caret_byte = new_caret;
        self.table_formula.point_keyboard = true;
        self.table_formula.focus_caret = Some(new_caret);
        let id = self.active_formula_bar_id();
        Self::focus_formula_bar_id(ctx, id, &self.text, new_caret);
    }

    fn cancel_table_edit(&mut self, ctx: &egui::Context) {
        let origin_sheet = self.table_formula.origin_sheet;
        let origin_cell = self.table_formula.origin_cell;
        let id = self.active_formula_bar_id();
        self.text_edited = false;
        self.edited_at = None;
        self.table_formula.reset();
        if let Some(sheet) = origin_sheet {
            if self.app.grid_sheets().map(|(_, cur)| cur) != Some(sheet) {
                self.app.select_grid_sheet(sheet);
            }
        }
        if let Some((r, c)) = origin_cell {
            self.app.select_cell(r, c);
        }
        ctx.memory_mut(|m| {
            if m.has_focus(id) {
                m.surrender_focus(id);
            }
        });
        self.reload();
    }

    fn step_table_cell(&mut self, dr: isize, dc: isize, rows: usize, cols: usize, extend: bool) {
        let Some((r, c)) = self.app.selected_cell() else { return };
        let nr = (r as isize + dr).clamp(0, rows.saturating_sub(1) as isize) as usize;
        let nc = (c as isize + dc).clamp(0, cols.saturating_sub(1) as isize) as usize;
        if extend {
            let prior = self.app.grid_selection().unwrap_or(suite42_app::GridRange {
                top: r,
                left: c,
                bottom: r,
                right: c,
            });
            let anchor_r = if r == prior.top { prior.top } else { prior.bottom };
            let anchor_c = if c == prior.left { prior.left } else { prior.right };
            self.app.select_grid_range_with_focus(
                suite42_app::GridRange {
                    top: anchor_r.min(nr),
                    left: anchor_c.min(nc),
                    bottom: anchor_r.max(nr),
                    right: anchor_c.max(nc),
                },
                (anchor_r, anchor_c),
            );
        } else {
            self.app.select_cell(nr, nc);
        }
        self.reload();
    }

    fn handle_table_keys(&mut self, ctx: &egui::Context, rows: usize, cols: usize) {
        let modal_open = self.home
            || self.files.is_some()
            || self.dialog.is_some()
            || self.input.is_some()
            || self.print.is_some()
            || self.keys_window
            || self.settings_window
            || self.templates_window
            || self.about;
        if modal_open {
            return;
        }
        let bar_id = self.active_formula_bar_id();
        let bar_focused = ctx.memory(|m| m.has_focus(bar_id));
        if bar_focused || (self.text_edited && self.text.starts_with('=')) {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.cancel_table_edit(ctx);
                return;
            }
            if !bar_focused {
                if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                    if self.commit_text() {
                        self.step_table_cell(1, 0, rows, cols, false);
                    }
                    return;
                }
                if ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Enter)) {
                    if self.commit_text() {
                        self.step_table_cell(-1, 0, rows, cols, false);
                    }
                    return;
                }
                if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)) {
                    if self.commit_text() {
                        self.step_table_cell(0, 1, rows, cols, false);
                    }
                    return;
                }
                if ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Tab)) {
                    if self.commit_text() {
                        self.step_table_cell(0, -1, rows, cols, false);
                    }
                    return;
                }
                let has_ctrl = ctx.input(|i| i.modifiers.ctrl || i.modifiers.command || i.modifiers.alt);
                if !has_ctrl {
                    let mut typed = String::new();
                    ctx.input_mut(|i| {
                        i.events.retain(|ev| {
                            if let egui::Event::Text(t) = ev {
                                if !t.is_empty() && t.chars().all(|c| !c.is_control()) {
                                    typed.push_str(t);
                                    return false;
                                }
                            }
                            true
                        });
                    });
                    if !typed.is_empty() {
                        self.ensure_table_origin();
                        let mut pos = self.table_formula.caret_byte.min(self.text.len());
                        while pos > 0 && !self.text.is_char_boundary(pos) {
                            pos -= 1;
                        }
                        self.text.insert_str(pos, &typed);
                        let next_caret = pos + typed.len();
                        self.text_edited = true;
                        self.table_formula.caret_byte = next_caret;
                        self.table_formula.pointed = None;
                        self.table_formula.arrow_anchor = None;
                        self.table_formula.arrow_cursor = None;
                        self.table_formula.point_keyboard =
                            formula_edit::can_insert_reference(&self.text, next_caret, None);
                        self.table_formula.focus_caret = Some(next_caret);
                        Self::focus_formula_bar_id(ctx, bar_id, &self.text, next_caret);
                        return;
                    }
                }
                if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Backspace)) {
                    let mut pos = self.table_formula.caret_byte.min(self.text.len());
                    while pos > 0 && !self.text.is_char_boundary(pos) {
                        pos -= 1;
                    }
                    if pos > 0 {
                        let prev = self.text[..pos]
                            .char_indices()
                            .next_back()
                            .map_or(0, |(idx, _)| idx);
                        self.text.replace_range(prev..pos, "");
                        self.text_edited = true;
                        self.table_formula.caret_byte = prev;
                        self.table_formula.pointed = None;
                        self.table_formula.arrow_anchor = None;
                        self.table_formula.arrow_cursor = None;
                        self.table_formula.point_keyboard =
                            formula_edit::can_insert_reference(&self.text, prev, None);
                        self.table_formula.focus_caret = Some(prev);
                        Self::focus_formula_bar_id(ctx, bar_id, &self.text, prev);
                    }
                    return;
                }
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F2)) {
                self.table_formula.point_keyboard = !self.table_formula.point_keyboard;
                return;
            }
            if self.table_formula.point_keyboard && self.is_table_pointing(ctx) {
                let arrows = [
                    (Key::ArrowUp, -1isize, 0isize),
                    (Key::ArrowDown, 1, 0),
                    (Key::ArrowLeft, 0, -1),
                    (Key::ArrowRight, 0, 1),
                ];
                for (key, dr, dc) in arrows {
                    let plain = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
                    let shifted = if !plain {
                        ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, key))
                    } else {
                        false
                    };
                    if plain || shifted {
                        let same_sheet = self.table_formula.origin_sheet
                            == self.app.grid_sheets().map(|(_, cur)| cur);
                        let base = (if same_sheet {
                            self.table_formula.origin_cell
                        } else {
                            None
                        })
                        .or_else(|| self.app.selected_cell())
                        .unwrap_or((0, 0));
                        let cur = self.table_formula.arrow_cursor.unwrap_or(base);
                        let nr = (cur.0 as isize + dr).clamp(0, rows.saturating_sub(1) as isize) as usize;
                        let nc = (cur.1 as isize + dc).clamp(0, cols.saturating_sub(1) as isize) as usize;
                        let anc = if shifted {
                            self.table_formula.arrow_anchor.unwrap_or(cur)
                        } else {
                            (nr, nc)
                        };
                        self.table_formula.arrow_anchor = Some(anc);
                        self.table_formula.arrow_cursor = Some((nr, nc));
                        self.point_table_reference(
                            ctx,
                            PointTarget::cells(anc.0, anc.1, nr, nc),
                            true,
                        );
                        return;
                    }
                }
            }
            return;
        }

        // Grid keyboard handling when no other text input owns focus.
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let readonly = self.app.text_readonly();
        if !readonly {
            let mut typed_start = String::new();
            let has_ctrl = ctx.input(|i| i.modifiers.ctrl || i.modifiers.command || i.modifiers.alt);
            if !has_ctrl {
                ctx.input_mut(|i| {
                    i.events.retain(|ev| {
                        if let egui::Event::Text(t) = ev {
                            if !t.is_empty() && t.chars().all(|c| !c.is_control()) {
                                typed_start.push_str(t);
                                return false;
                            }
                        }
                        true
                    });
                });
            }
            if !typed_start.is_empty() {
                self.ensure_table_origin();
                self.text = typed_start;
                self.text_edited = true;
                let len = self.text.len();
                self.table_formula.caret_byte = len;
                self.table_formula.pointed = None;
                self.table_formula.arrow_anchor = None;
                self.table_formula.arrow_cursor = None;
                self.table_formula.point_keyboard =
                    formula_edit::can_insert_reference(&self.text, len, None);
                self.table_formula.focus_caret = Some(len);
                let id = self.active_formula_bar_id();
                Self::focus_formula_bar_id(ctx, id, &self.text, len);
                return;
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F2)) {
                self.ensure_table_origin();
                let len = self.text.len();
                self.table_formula.caret_byte = len;
                self.table_formula.point_keyboard = false;
                self.table_formula.focus_caret = Some(len);
                let id = self.active_formula_bar_id();
                Self::focus_formula_bar_id(ctx, id, &self.text, len);
                return;
            }
            if ctx.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::Delete)
                    || i.consume_key(Modifiers::NONE, Key::Backspace)
            }) {
                if let Err(e) = self.app.edit(String::new()) {
                    self.snack = Some(Snack { text: e, error: true, first_frame_time: None });
                } else {
                    self.reload();
                }
                return;
            }
        }

        let nav = [
            (Key::ArrowUp, -1isize, 0isize),
            (Key::ArrowDown, 1, 0),
            (Key::ArrowLeft, 0, -1),
            (Key::ArrowRight, 0, 1),
        ];
        for (key, dr, dc) in nav {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                if self.commit_text() {
                    self.step_table_cell(dr, dc, rows, cols, false);
                }
                return;
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, key)) {
                if self.commit_text() {
                    self.step_table_cell(dr, dc, rows, cols, true);
                }
                return;
            }
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            if self.commit_text() {
                self.step_table_cell(1, 0, rows, cols, false);
            }
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Enter)) {
            if self.commit_text() {
                self.step_table_cell(-1, 0, rows, cols, false);
            }
        }
    }

    fn formula_bar(&mut self, root: &mut Ui, p: &Palette) {
        let cell = self.table_formula.origin_cell.or_else(|| self.app.selected_cell());
        let readonly = self.app.text_readonly();
        let ctx = root.ctx().clone();
        egui::Panel::top("formula")
            .exact_size(31.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.grid_cell))
            .show(root, |ui| {
                let rect = ui.max_rect();
                ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.grid_line));
                ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.grid_line));
                let name_box = Rect::from_min_size(rect.min, Vec2::new(84.0, rect.height()));
                let fx = Rect::from_min_size(Pos2::new(name_box.right(), rect.top()), Vec2::new(44.0, rect.height()));
                ui.painter().vline(name_box.right(), rect.y_range(), Stroke::new(1.0, p.grid_line));
                ui.painter().vline(fx.right(), rect.y_range(), Stroke::new(1.0, p.grid_line));
                let reference = cell.map(|(r, c)| format!("{}{}", column_name(c), r + 1)).unwrap_or_default();
                ui.painter().text(Pos2::new(name_box.left() + 12.0, rect.center().y), Align2::LEFT_CENTER, &reference, FontId::proportional(13.0), p.text);
                Self::landmark(ui, name_box, Role::Label, &format!("Cell {reference}"));

                let fx_resp = ui.interact(fx, ui.make_persistent_id("xls42_fx_button"), Sense::click());
                let bar_id = self.active_formula_bar_id();
                let formula_active = !readonly
                    && (self.text_edited || ui.ctx().memory(|m| m.has_focus(bar_id)))
                    && self.text.starts_with('=');
                if fx_resp.hovered() && !readonly {
                    ui.painter().rect_filled(fx.shrink(1.0), 0.0, p.hover);
                }
                ui.painter().text(
                    fx.center(),
                    Align2::CENTER_CENTER,
                    "fx",
                    if formula_active { theme::semibold(14.0) } else { FontId::proportional(14.0) },
                    if formula_active { self.info.accent } else { p.muted },
                );
                if fx_resp.clicked() && !readonly {
                    self.ensure_table_origin();
                    if !self.text.starts_with('=') {
                        self.text = format!("={}", self.text);
                        self.text_edited = true;
                    }
                    let len = self.text.len();
                    self.table_formula.caret_byte = len;
                    self.table_formula.pointed = None;
                    self.table_formula.point_keyboard = true;
                    self.table_formula.focus_caret = Some(len);
                    Self::focus_formula_bar_id(&ctx, bar_id, &self.text, len);
                }

                let edit_rect = Rect::from_min_max(Pos2::new(fx.right() + 10.0, rect.top() + 4.0), Pos2::new(rect.right() - 8.0, rect.bottom() - 4.0));
                let mut commit_move: Option<(isize, isize)> = None;
                let pending_focus = self.table_formula.focus_caret.take();
                ui.scope_builder(egui::UiBuilder::new().max_rect(edit_rect), |ui| {
                    let mut output = egui::TextEdit::singleline(&mut self.text)
                        .id(bar_id)
                        .frame(egui::Frame::NONE)
                        .font(FontId::monospace(13.0))
                        .interactive(!readonly)
                        .desired_width(f32::INFINITY)
                        .show(ui);
                    let response = &output.response;
                    self.table_formula.bar_id = response.id;
                    response.widget_info(|| WidgetInfo::labeled(Role::TextInput, !readonly, "Formula bar"));
                    if let Some(target_byte) = pending_focus {
                        let c = egui::text::CCursor::new(Self::byte_to_char(&self.text, target_byte));
                        output.state.cursor.set_char_range(Some(egui::text::CCursorRange::one(c)));
                        output.state.store(ui.ctx(), response.id);
                        response.request_focus();
                        self.table_formula.caret_byte = target_byte.min(self.text.len());
                    } else if let Some(cursor) = output.cursor_range {
                        self.table_formula.caret_byte =
                            Self::char_to_byte(&self.text, cursor.primary.index.into());
                    }
                    self.table_formula.bar_active =
                        response.has_focus() || response.lost_focus() || pending_focus.is_some();
                    if response.has_focus() || pending_focus.is_some() {
                        ui.memory_mut(|m| {
                            m.set_focus_lock_filter(
                                response.id,
                                egui::EventFilter {
                                    tab: true,
                                    horizontal_arrows: true,
                                    vertical_arrows: true,
                                    escape: true,
                                },
                            );
                        });
                    }
                    if response.gained_focus() {
                        self.ensure_table_origin();
                    }
                    if response.clicked() {
                        self.table_formula.point_keyboard = false;
                    }
                    if response.changed() {
                        self.ensure_table_origin();
                        self.text_edited = true;
                        self.table_formula.pointed = None;
                        self.table_formula.arrow_anchor = None;
                        self.table_formula.arrow_cursor = None;
                        self.table_formula.point_keyboard = formula_edit::can_insert_reference(
                            &self.text,
                            self.table_formula.caret_byte,
                            None,
                        );
                    }
                    if (response.has_focus() || response.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter)) {
                        let up = ui.input(|i| i.modifiers.shift);
                        commit_move = Some((if up { -1 } else { 1 }, 0));
                    } else if (response.has_focus() || response.lost_focus()) && ui.input(|i| i.key_pressed(Key::Tab)) {
                        let left = ui.input(|i| i.modifiers.shift);
                        commit_move = Some((0, if left { -1 } else { 1 }));
                    }
                });
                if let Some((dr, dc)) = commit_move {
                    let id = self.active_formula_bar_id();
                    if !self.text_edited || self.commit_text() {
                        ctx.memory_mut(|m| {
                            if m.has_focus(id) {
                                m.surrender_focus(id);
                            }
                        });
                        if let Some((r, c)) = self.app.selected_cell() {
                            let nr = (r as isize + dr).max(0) as usize;
                            let nc = (c as isize + dc).max(0) as usize;
                            self.app.select_cell(nr, nc);
                        }
                        self.reload();
                    } else {
                        Self::focus_formula_bar_id(&ctx, id, &self.text, self.table_formula.caret_byte);
                    }
                }
            });
    }

    fn grid(&mut self, ui: &mut Ui, p: &Palette) {
        // Selection in the app's accent: soft headers and range, an accent outline on the focused cell.
        let (select_soft, _) = theme::pill(&self.info, p);
        let select = self.info.accent;
        let zoom = self.zoom.unwrap_or(1.0);
        let sparse = self.app.sparse_table();
        let dense = if sparse.is_none() { table_rows(self.app.as_ref(), 5000, 200) } else { None };
        let (data_rows, data_cols) = match (&sparse, &dense) {
            (Some(s), _) => (s.len(), s.columns()),
            (None, Some(d)) => (d.len(), d.iter().map(Vec::len).max().unwrap_or(0)),
            _ => (0, 0),
        };
        let rows = (data_rows + 50).max(100).min(100_000);
        let cols = (data_cols + 4).max(26).min(702);
        let ctx = ui.ctx().clone();

        let cell = |r: usize, c: usize| -> &str {
            match (&sparse, &dense) {
                (Some(s), _) if r < s.len() && c < s.columns() => s.cell(r, c),
                (None, Some(d)) => d.get(r).and_then(|row| row.get(c)).map_or("", String::as_str),
                _ => "",
            }
        };
        let custom = self.app.uses_custom_grid();
        let widths: Vec<f32> = (0..cols)
            .map(|c| if custom { f32::from(self.app.grid_column_width(c)) } else { 100.0 } * zoom)
            .collect();
        let row_h = 24.0 * zoom;
        let head_w = 46.0;
        let selected = self.app.selected_cell();
        let range = self.app.grid_selection();
        let sheets_info = self.app.grid_sheets();
        let current_sheet_name = sheets_info
            .as_ref()
            .and_then(|(names, cur)| names.get(*cur).cloned());
        let same_origin_sheet = self
            .table_formula
            .origin_sheet
            .zip(sheets_info.as_ref().map(|(_, cur)| *cur))
            .is_none_or(|(orig, cur)| orig == cur);
        let bar_id = self.active_formula_bar_id();
        let show_formula_refs = !self.app.text_readonly()
            && self.text.starts_with('=')
            && (self.text_edited || ctx.memory(|m| m.has_focus(bar_id)));
        let formula_refs = if show_formula_refs {
            formula_edit::find_references(&self.text)
        } else {
            Vec::new()
        };

        enum GridPointer {
            Cell { r: usize, c: usize, shift: bool, double: bool, drag_update: bool },
            Row { r: usize, shift: bool, drag_update: bool },
            Col { c: usize, shift: bool, drag_update: bool },
            Corner,
        }
        let mut pointer_action: Option<GridPointer> = None;
        let mut drag_released = false;

        let total_w = head_w + widths.iter().sum::<f32>();
        let font = FontId::proportional(13.0 * zoom);
        let line = Stroke::new(1.0, p.grid_line);
        let area = egui::ScrollArea::both()
            .auto_shrink([false, false])
            .scroll_source(egui::scroll_area::ScrollSource::SCROLL_BAR | egui::scroll_area::ScrollSource::MOUSE_WHEEL)
            .show_viewport(ui, |ui, viewport| {
            let (rect, response) = ui.allocate_exact_size(
                Vec2::new(total_w, row_h * (rows + 1) as f32),
                Sense::click_and_drag(),
            );
            response.widget_info(|| WidgetInfo::labeled(Role::Grid, true, "Cells"));
            let origin = rect.min;
            let painter = ui.painter();
            let first_row = ((viewport.min.y / row_h).floor() as usize).saturating_sub(1).min(rows);
            let last_row = (((viewport.max.y / row_h).ceil() as usize) + 1).min(rows);
            // Column x positions.
            let mut xs = Vec::with_capacity(cols + 1);
            let mut x = head_w;
            for w in &widths {
                xs.push(x);
                x += w;
            }
            xs.push(x);
            let first_col = xs[1..].partition_point(|right| *right <= viewport.min.x);
            let last_col = xs.iter().position(|x| *x > viewport.max.x).unwrap_or(cols).min(cols);
            let in_range = |r: usize, c: usize| range.is_some_and(|g| r >= g.top && r <= g.bottom && c >= g.left && c <= g.right);
            for r in first_row..last_row {
                let y = origin.y + row_h * (r + 1) as f32;
                for c in (first_col..last_col).filter(|&c| widths[c] > 0.0) {
                    let cell_rect = Rect::from_min_max(Pos2::new(origin.x + xs[c], y), Pos2::new(origin.x + xs[c + 1], y + row_h));
                    if in_range(r, c) && range.is_some_and(|g| g.top != g.bottom || g.left != g.right) {
                        painter.rect_filled(cell_rect, 0.0, select_soft.gamma_multiply(0.6));
                    }
                    let value = cell(r, c);
                    if !value.is_empty() {
                        let numeric = value.trim().replace([' ', '\u{a0}'], "").parse::<f64>().is_ok();
                        let clip = painter.with_clip_rect(cell_rect.shrink(1.0).intersect(painter.clip_rect()));
                        let (pos, align) = if numeric {
                            (Pos2::new(cell_rect.right() - 6.0, cell_rect.center().y), Align2::RIGHT_CENTER)
                        } else {
                            (Pos2::new(cell_rect.left() + 6.0, cell_rect.center().y), Align2::LEFT_CENTER)
                        };
                        clip.text(pos, align, value, font.clone(), p.text);
                    }
                    painter.vline(cell_rect.right(), cell_rect.y_range(), line);
                }
                painter.hline(origin.x + head_w..=origin.x + xs[last_col], y + row_h, line);
            }

            let top = viewport.min.y.max(0.0) + origin.y;
            let left = viewport.min.x.max(0.0) + origin.x;

            // Coloured boxes around formula references on this sheet.
            for r in &formula_refs {
                let on_this_sheet = match (&r.sheet, &current_sheet_name) {
                    (Some(s), Some(cur)) => s.eq_ignore_ascii_case(cur),
                    (Some(_), None) => false,
                    (None, _) => same_origin_sheet,
                };
                if !on_this_sheet {
                    continue;
                }
                let (r0, c0, r1, c1) = match r.target {
                    PointTarget::Cells { top, left, bottom, right } => (
                        top.min(rows.saturating_sub(1)),
                        left.min(cols.saturating_sub(1)),
                        bottom.min(rows.saturating_sub(1)),
                        right.min(cols.saturating_sub(1)),
                    ),
                    PointTarget::Rows { first, last } => (
                        first.min(rows.saturating_sub(1)),
                        0,
                        last.min(rows.saturating_sub(1)),
                        cols.saturating_sub(1),
                    ),
                    PointTarget::Columns { first, last } => (
                        0,
                        first.min(cols.saturating_sub(1)),
                        rows.saturating_sub(1),
                        last.min(cols.saturating_sub(1)),
                    ),
                };
                let box_rect = Rect::from_min_max(
                    Pos2::new(origin.x + xs[c0], origin.y + row_h * (r0 + 1) as f32),
                    Pos2::new(origin.x + xs[c1 + 1], origin.y + row_h * (r1 + 2) as f32),
                );
                let visible_cells = Rect::from_min_max(
                    Pos2::new(left + head_w, top + row_h),
                    rect.max,
                );
                if box_rect.intersects(visible_cells) {
                    let color = Color32::from_rgb(r.color[0], r.color[1], r.color[2]);
                    let clip = painter.with_clip_rect(visible_cells.intersect(painter.clip_rect()));
                    clip.rect_filled(box_rect, 0.0, color.gamma_multiply(0.10));
                    clip.rect_stroke(box_rect, 0.0, Stroke::new(2.0, color), StrokeKind::Inside);
                }
            }

            // Column headers, row headers and corner stay visible while scrolling.
            for c in (first_col..last_col).filter(|&c| widths[c] > 0.0) {
                let head = Rect::from_min_max(Pos2::new(origin.x + xs[c], top), Pos2::new(origin.x + xs[c + 1], top + row_h));
                let on = selected.is_some_and(|(_, sc)| sc == c);
                painter.rect_filled(head, 0.0, if on { select_soft } else { p.grid_head });
                painter.vline(head.right(), head.y_range(), line);
                painter.hline(head.x_range(), head.bottom(), line);
                let f = if on { theme::semibold(13.0 * zoom) } else { font.clone() };
                painter.text(head.center(), Align2::CENTER_CENTER, column_name(c), f, if on { theme::accent_text(&self.info, p) } else { p.muted });
            }
            for r in first_row..last_row {
                let y = origin.y + row_h * (r + 1) as f32;
                let head = Rect::from_min_size(Pos2::new(left, y), Vec2::new(head_w, row_h));
                if head.bottom() <= top + row_h {
                    continue;
                }
                let on = selected.is_some_and(|(sr, _)| sr == r);
                painter.rect_filled(head, 0.0, if on { select_soft } else { p.grid_head });
                painter.vline(head.right(), head.y_range(), line);
                painter.hline(head.x_range(), head.bottom(), line);
                let f = if on { theme::semibold(12.0 * zoom) } else { FontId::proportional(12.0 * zoom) };
                painter.text(head.center(), Align2::CENTER_CENTER, self.app.grid_row_label(r), f, if on { theme::accent_text(&self.info, p) } else { p.muted });
            }
            let corner = Rect::from_min_size(Pos2::new(left, top), Vec2::new(head_w, row_h));
            painter.rect_filled(corner, 0.0, p.grid_head);
            painter.vline(corner.right(), corner.y_range(), line);
            painter.hline(corner.x_range(), corner.bottom(), line);
            // Focused cell.
            if same_origin_sheet {
                if let Some((r, c)) = selected.filter(|(r, c)| *r < rows && *c < cols && widths[*c] > 0.0) {
                    let y = origin.y + row_h * (r + 1) as f32;
                    let focus = Rect::from_min_max(Pos2::new(origin.x + xs[c], y), Pos2::new(origin.x + xs[c + 1], y + row_h));
                    if focus.top() >= top + row_h - 1.0 && focus.left() >= left + head_w - 1.0 {
                        painter.rect_stroke(focus, 0.0, Stroke::new(2.0, select), StrokeKind::Inside);
                    }
                }
            }

            let (pressed, released, position, moved) = ui.input(|i| {
                (
                    i.pointer.primary_pressed(),
                    i.pointer.primary_released(),
                    i.pointer.interact_pos(),
                    i.pointer.delta() != Vec2::ZERO,
                )
            });
            let double = response.double_clicked();
            let down_on_grid = pressed && (response.is_pointer_button_down_on() || response.contains_pointer());
            let a11y_click = !self.table_formula.grid_pressed && response.clicked();
            if down_on_grid {
                self.table_formula.grid_pressed = true;
            }
            let started = down_on_grid || double || a11y_click;
            let dragging = self.table_formula.grid_pressed && moved && !pressed;
            if started || dragging {
                if let Some(pos) = position
                    .or_else(|| response.interact_pointer_pos())
                    .or_else(|| a11y_click.then(|| viewport.center() + origin.to_vec2()))
                {
                    let shift = ui.input(|i| i.modifiers.shift);
                    let in_top_header = pos.y < top + row_h;
                    let in_left_header = pos.x < left + head_w;
                    let local = pos - origin;
                    let r = ((local.y / row_h).floor().max(0.0) as usize).min(rows);
                    let col_opt = xs.windows(2).position(|w| local.x >= w[0] && local.x < w[1]);
                    if in_top_header && in_left_header && started {
                        pointer_action = Some(GridPointer::Corner);
                    } else if in_top_header {
                        if let Some(c) = col_opt {
                            pointer_action = Some(GridPointer::Col { c, shift, drag_update: dragging });
                        }
                    } else if in_left_header && r >= 1 {
                        pointer_action = Some(GridPointer::Row { r: r - 1, shift, drag_update: dragging });
                    } else if r >= 1 && !in_left_header {
                        if let Some(c) = col_opt {
                            pointer_action = Some(GridPointer::Cell {
                                r: (r - 1).min(rows.saturating_sub(1)),
                                c,
                                shift,
                                double,
                                drag_update: dragging,
                            });
                        }
                    }
                }
            }
            if released || response.drag_stopped() {
                self.table_formula.grid_pressed = false;
                drag_released = true;
            }
            rect
        });
        let _ = area;

        let pointing = self.is_table_pointing(&ctx);
        if let Some(action) = pointer_action {
            match action {
                GridPointer::Corner => {
                    if pointing {
                        self.point_table_reference(&ctx, PointTarget::rows(0, 1_048_575), false);
                    } else if self.commit_text() {
                        let focus = selected.unwrap_or((0, 0));
                        self.app.select_grid_range_with_focus(
                            suite42_app::GridRange {
                                top: 0,
                                left: 0,
                                bottom: rows.saturating_sub(1),
                                right: cols.saturating_sub(1),
                            },
                            focus,
                        );
                        self.reload();
                    }
                }
                GridPointer::Row { r, shift, drag_update } => {
                    if drag_update {
                        if let Some(FormulaDrag::Rows(a)) = self.table_formula.drag {
                            self.point_table_reference(&ctx, PointTarget::rows(a, r), true);
                        }
                    } else if pointing {
                        let start = match (shift, self.table_formula.last_axis) {
                            (true, Some(FormulaDrag::Rows(a))) => a,
                            _ => r,
                        };
                        self.table_formula.drag = Some(FormulaDrag::Rows(start));
                        self.table_formula.last_axis = Some(FormulaDrag::Rows(start));
                        self.point_table_reference(&ctx, PointTarget::rows(start, r), false);
                    } else if self.commit_text() {
                        self.app.select_grid_range_with_focus(
                            suite42_app::GridRange {
                                top: r,
                                left: 0,
                                bottom: r,
                                right: cols.saturating_sub(1),
                            },
                            (r, 0),
                        );
                        self.reload();
                    }
                }
                GridPointer::Col { c, shift, drag_update } => {
                    if drag_update {
                        if let Some(FormulaDrag::Cols(a)) = self.table_formula.drag {
                            self.point_table_reference(&ctx, PointTarget::columns(a, c), true);
                        }
                    } else if pointing {
                        let start = match (shift, self.table_formula.last_axis) {
                            (true, Some(FormulaDrag::Cols(a))) => a,
                            _ => c,
                        };
                        self.table_formula.drag = Some(FormulaDrag::Cols(start));
                        self.table_formula.last_axis = Some(FormulaDrag::Cols(start));
                        self.point_table_reference(&ctx, PointTarget::columns(start, c), false);
                    } else if self.commit_text() {
                        self.app.select_grid_range_with_focus(
                            suite42_app::GridRange {
                                top: 0,
                                left: c,
                                bottom: rows.saturating_sub(1),
                                right: c,
                            },
                            (0, c),
                        );
                        self.reload();
                    }
                }
                GridPointer::Cell { r, c, shift, double, drag_update } => {
                    if drag_update {
                        if let Some(FormulaDrag::Cells(ar, ac)) = self.table_formula.drag {
                            self.table_formula.arrow_cursor = Some((r, c));
                            self.point_table_reference(&ctx, PointTarget::cells(ar, ac, r, c), true);
                        }
                    } else if pointing && !double {
                        let start = match (shift, self.table_formula.arrow_anchor) {
                            (true, Some(a)) => a,
                            _ => (r, c),
                        };
                        self.table_formula.drag = Some(FormulaDrag::Cells(start.0, start.1));
                        self.table_formula.arrow_anchor = Some(start);
                        self.table_formula.arrow_cursor = Some((r, c));
                        self.point_table_reference(&ctx, PointTarget::cells(start.0, start.1, r, c), false);
                    } else if self.commit_text() {
                        match (shift, selected) {
                            (true, Some((sr, sc))) => self.app.select_grid_range_with_focus(
                                suite42_app::GridRange {
                                    top: sr.min(r),
                                    left: sc.min(c),
                                    bottom: sr.max(r),
                                    right: sc.max(c),
                                },
                                (sr, sc),
                            ),
                            _ => self.app.select_cell(r, c),
                        }
                        self.reload();
                        if double && !self.app.text_readonly() {
                            self.ensure_table_origin();
                            let len = self.text.len();
                            self.table_formula.caret_byte = len;
                            self.table_formula.point_keyboard = false;
                            self.table_formula.focus_caret = Some(len);
                            let id = self.active_formula_bar_id();
                            Self::focus_formula_bar_id(&ctx, id, &self.text, len);
                        }
                    }
                }
            }
        }
        if drag_released {
            self.table_formula.drag = None;
        }
    }

    fn sheet_tabs(&mut self, root: &mut Ui, p: &Palette) {
        let sheets = self.app.grid_sheets();
        let add = self.app_commands().into_iter().find(|c| c.2.replace('&', "").eq_ignore_ascii_case("Add sheet")).map(|c| c.1);
        let status = self.app.status();
        let ctx = root.ctx().clone();
        let mut select = None;
        let panel = egui::Panel::bottom("sheets")
            .exact_size(SHEET_TABS_HEIGHT)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.chrome).inner_margin(Margin::symmetric(8, 0)))
            .show(root, |ui| {
                let r = ui.max_rect();
                ui.painter().hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, p.line));
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    theme::flat(ui);
                    if let Some(id) = add {
                        if self.icon_button(ui, Icon::Plus, &tr("Add sheet"), self.command_enabled(id), false, p).clicked() {
                            self.command(&ctx, id);
                        }
                    }
                    if let Some((names, current)) = &sheets {
                        let all = egui::containers::menu::MenuButton::from_button(egui::Button::image(self.icons.image(Icon::List, 18.0).tint(p.icon)).corner_radius(theme::RADIUS_TOOL).min_size(Vec2::new(30.0, 28.0))).ui(ui, |ui| {
                            for (i, name) in names.iter().enumerate() {
                                if self.menu_item(ui, None, name, None, true, i == *current).clicked() {
                                    select = Some(i);
                                    ui.close();
                                }
                            }
                        });
                        all.0.widget_info(|| WidgetInfo::labeled(Role::Button, true, "All sheets"));
                        ui.add_space(8.0);
                        // Worksheet tabs are underline tabs: the selected sheet on the page colour with its name in the
                        // accent and a 3 px accent bar beneath.
                        let accent = theme::accent_text(&self.info, p);
                        let tab_height = ui.available_height();
                        for (i, name) in names.iter().enumerate() {
                            let on = i == *current;
                            let font = if on { theme::semibold(13.5) } else { FontId::proportional(13.5) };
                            let galley = ui.painter().layout_no_wrap(name.clone(), font.clone(), p.text);
                            let (rect, response) = ui.allocate_exact_size(Vec2::new(galley.size().x + 32.0, tab_height), Sense::click());
                            let color = if on {
                                accent
                            } else if response.hovered() {
                                p.text
                            } else {
                                p.icon
                            };
                            if on {
                                ui.painter().rect_filled(rect, 0.0, p.bg);
                                ui.painter().vline(rect.left(), rect.y_range(), Stroke::new(1.0, p.line));
                                ui.painter().vline(rect.right(), rect.y_range(), Stroke::new(1.0, p.line));
                                theme::underline(ui.painter(), rect, accent);
                            } else if response.hovered() {
                                ui.painter().rect_filled(rect, 0.0, p.hover.gamma_multiply(0.5));
                            }
                            ui.painter().text(rect.center(), Align2::CENTER_CENTER, name, font, color);
                            let label = name.clone();
                            response.widget_info(|| {
                                let mut info = WidgetInfo::labeled(Role::Tab, true, &label);
                                info.selected = Some(on);
                                info
                            });
                            if response.clicked() {
                                select = Some(i);
                            }
                        }
                    }
                    if !status.is_empty() {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(8.0);
                            let chip = Frame::new().stroke(Stroke::new(1.0, p.separator)).corner_radius(theme::RADIUS_CHIP).inner_margin(Margin::symmetric(10, 3)).show(ui, |ui| {
                                ui.label(RichText::new(&status).size(12.0).color(p.icon));
                            });
                            Self::landmark(ui, chip.response.rect, Role::Status, "Workbook status");
                        });
                    }
                });
            });
        Self::landmark(root, panel.response.rect, Role::TabList, "Sheets");
        if let Some(i) = select {
            if self.is_table_pointing(&ctx) {
                self.ensure_table_origin();
                self.table_formula.drag = None;
                self.table_formula.arrow_anchor = None;
                self.table_formula.arrow_cursor = None;
                self.app.select_grid_sheet(i);
                let caret = self.table_formula.caret_byte.min(self.text.len());
                self.table_formula.focus_caret = Some(caret);
                let id = self.active_formula_bar_id();
                Self::focus_formula_bar_id(&ctx, id, &self.text, caret);
                return;
            }
            if !self.commit_text() { return; }
            self.app.select_grid_sheet(i);
            self.reload();
        }
    }

    // ----- overlays -------------------------------------------------------------------

    /// Height of a bar along the window's bottom edge (the sheet tabs) that floating chips must clear.
    fn bottom_bar(&self) -> f32 {
        if self.home {
            return 0.0;
        }
        let tabs = if matches!(self.kind(), Kind::Table) { SHEET_TABS_HEIGHT } else { 0.0 };
        tabs + if self.show_status { STATUS_HEIGHT } else { 0.0 }
    }


    /// Icon and accessible label of a status-bar view button: the view's title and its shortcut ("Pages Ctrl+1").
    pub(crate) fn view_button(&self, id: u16, title: &str) -> (Icon, String) {
        let icon = match title {
            "Pages" => Icon::Page,
            "Continuous" => Icon::AlignLeft,
            "Text" => Icon::Code,
            _ => Icon::Command,
        };
        let shortcut = self.app_commands().into_iter().find(|c| c.1 == id).and_then(|c| c.3);
        let label = match shortcut {
            Some(shortcut) => format!("{} {shortcut}", tr(title)),
            None => tr(title),
        };
        (icon, label)
    }

    fn overlays(&mut self, ctx: &egui::Context, p: &Palette) {
        // Linux: the system file chooser through the XDG portal; the host's dialog when it does not answer.
        #[cfg(target_os = "linux")]
        {
            if self.portal.is_none() && !self.portal_off && self.spawn_windows && crate::portal::enabled() {
                if let Some(dialog) = self.files.take() {
                    self.start_portal(dialog, ctx);
                }
            }
            self.poll_portal(ctx);
            self.poll_print_portal(ctx);
        }
        if let Some(mut dialog) = self.files.take() {
            match dialog.show(ctx, &self.icons, p) {
                Outcome::None => self.files = Some(dialog),
                Outcome::Cancel => self.pending_document = None,
                Outcome::Chosen(path, expected) => {
                    if let Some(error) = self.file_chosen(dialog.purpose.clone(), path, expected.as_ref(), dialog.chosen_action()) {
                        dialog.error = Some(error);
                        self.files = Some(dialog);
                    }
                }
            }
        } else if self.save_conflict {
            let modal = egui::Modal::new(egui::Id::unique("off42-file-changed")).show(ctx, |ui| {
                ui.label(tr("The file has changed on disk."));
                if let Some(path) = &self.path { ui.label(path.display().to_string()); }
                ui.horizontal(|ui| {
                    if ui.button(tr("Cancel")).clicked() {
                        self.save_conflict = false;
                        self.pending_document = None;
                    }
                    if primary_button(ui, &tr("Save Copy…"), p).clicked() {
                        self.save_conflict = false;
                        let ext = self.default_save_extension();
                        let name = format!("{} ({}).{ext}", self.stem(), tr("Copy"));
                        self.choose_save(ext);
                        if let Some(dialog) = &mut self.files { dialog.name = name; }
                    }
                });
            });
            if modal.should_close() && self.save_conflict {
                self.save_conflict = false;
                self.pending_document = None;
            }
        } else if self.pending_document.is_some() {
            let modal = egui::Modal::new(egui::Id::unique("off42-unsaved")).show(ctx, |ui| {
                let name = self.path.as_deref().map(display_name).unwrap_or_else(|| tr("Untitled"));
                let question = tr("Save changes to “%@”?").replace("%@", &name);
                ui.label(RichText::new(question).font(theme::semibold(18.0)));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.button(tr("Cancel")).clicked() {
                        self.pending_document = None;
                    }
                    if ui.button(tr("Don't Save")).clicked() {
                        if let Some(action) = self.pending_document.take() {
                            self.perform_document_action(action);
                        }
                    }
                    if primary_button(ui, &tr("Save"), p).clicked() {
                        self.save();
                    }
                });
            });
            if modal.should_close() && self.files.is_none() {
                self.pending_document = None;
            }
        }
        if let Some(job) = self.print.take() {
            self.print_dialog(ctx, job, p);
        }
        if self.keys_window {
            self.keys_window_ui(ctx, p);
        }
        if self.settings_window {
            self.settings_ui(ctx, p);
        }
        if let Some(dialog) = self.dialog.take() {
            self.dialog_ui(ctx, dialog, p);
        }
        if self.about {
            let modal = egui::Modal::new(egui::Id::unique("off42-about")).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                    icons::paint_logo(ui.painter(), rect, self.info.logo, self.info.accent);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(format!("{} — {}", self.app.name(), tr(self.info.title))).font(theme::semibold(18.0)));
                        ui.label(RichText::new(format!("off42 {} · {}", env!("CARGO_PKG_VERSION"), tr("Linux preview"))).color(p.muted));
                    });
                });
                ui.add_space(12.0);
                ui.label(RichText::new(tr("Documents are processed on this computer. Interface font: Inter (SIL Open Font License).")).color(p.muted));
                if let Some((name, email)) = suite42_app::desktop_developer(self.app.name()) {
                    ui.add_space(8.0);
                    ui.label(format!("{} · {name}", tr("Author")));
                    ui.add(egui::Label::new(email).selectable(true));
                }
                ui.add_space(16.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| primary_button(ui, &tr("Close"), p).clicked()).inner
            });
            if modal.inner || modal.should_close() {
                self.about = false;
            }
        }
        if let Some(snack) = &mut self.snack {
            let life = if snack.error { 10.0 } else { 6.0 };
            // File loading and the first layout can take longer than the message's lifetime.
            let frame_time = ctx.input(|input| input.time);
            let first_frame = *snack.first_frame_time.get_or_insert(frame_time);
            if frame_time - first_frame > life {
                self.snack = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }
        if let Some(snack) = &self.snack {
            let mut close = false;
            let text = snack.text.clone();
            let error = snack.error;
            let screen = ctx.content_rect();
            egui::Area::new(egui::Id::unique("off42-snackbar"))
                .order(egui::Order::Tooltip)
                .anchor(Align2::LEFT_BOTTOM, Vec2::new(24.0, -24.0 - self.bottom_bar()))
                .show(ctx, |ui| {
                    let frame = Frame::new()
                        .fill(p.snack)
                        .corner_radius(theme::RADIUS_CHIP)
                        .inner_margin(Margin { left: 16, right: 8, top: 8, bottom: 8 })
                        .shadow(egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(64) })
                        .show(ui, |ui| {
                            ui.set_max_width((screen.width() - 96.0).min(560.0));
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 16.0;
                                let color = if error { theme::mix(p.snack_text, Color32::from_rgb(0xf2, 0x8b, 0x82), 0.6) } else { p.snack_text };
                                ui.add(egui::Label::new(RichText::new(&text).color(color)).wrap());
                                theme::flat(ui);
                                let dismiss = ui.add(egui::Button::new(RichText::new(tr("Dismiss")).font(theme::semibold(14.0)).color(p.snack_action)));
                                close = dismiss.clicked();
                            });
                        });
                    Self::landmark(ui, frame.response.rect, Role::Status, "Notification");
                });
            if close {
                self.snack = None;
            }
        }
    }

    /// Print: printer (CUPS), copies and pages, then the PDF goes to `lp`.
    fn print_dialog(&mut self, ctx: &egui::Context, mut job: crate::print::PdfPrint, p: &Palette) {
        let mut close = false;
        let mut print = false;
        let modal = egui::Modal::new(egui::Id::unique("off42-print")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new(tr("Print")).font(theme::semibold(18.0)));
            ui.add_space(12.0);
            egui::Grid::new("off42-print-grid").num_columns(2).spacing(Vec2::new(12.0, 10.0)).show(ui, |ui| {
                ui.label(tr("Printer"));
                if job.printers.is_empty() {
                    ui.label(RichText::new(tr("No printers found. Add a printer in the system settings (CUPS).")).color(p.muted));
                } else {
                    let current = job.printers[job.printer.min(job.printers.len() - 1)].clone();
                    let combo = egui::ComboBox::from_id_salt("off42-print-printer").selected_text(current.clone()).show_ui(ui, |ui| {
                        for (i, name) in job.printers.iter().enumerate() {
                            ui.selectable_value(&mut job.printer, i, name);
                        }
                    });
                    combo.response.widget_info(|| {
                        let mut info = WidgetInfo::labeled(Role::ComboBox, true, "Printer");
                        info.current_text_value = Some(current.clone());
                        info
                    });
                }
                ui.end_row();
                ui.label(tr("Copies"));
                let copies = ui.add(egui::DragValue::new(&mut job.copies).range(1..=999));
                copies.widget_info(|| WidgetInfo::labeled(Role::SpinButton, true, "Copies"));
                ui.end_row();
                ui.label(tr("Pages"));
                ui.vertical(|ui| {
                    let all = job.range.is_none();
                    if ui.radio(all, format!("{} ({})", tr("All"), job.pages)).clicked() {
                        job.range = None;
                    }
                    ui.horizontal(|ui| {
                        if ui.radio(!all, tr("From")).clicked() && all {
                            job.range = Some((1, job.pages));
                        }
                        let (mut first, mut last) = job.range.unwrap_or((1, job.pages));
                        let pages = job.pages;
                        let a = ui.add_enabled(!all, egui::DragValue::new(&mut first).range(1..=pages));
                        a.widget_info(|| WidgetInfo::labeled(Role::SpinButton, true, "First page"));
                        ui.label(tr("to"));
                        let b = ui.add_enabled(!all, egui::DragValue::new(&mut last).range(1..=pages));
                        b.widget_info(|| WidgetInfo::labeled(Role::SpinButton, true, "Last page"));
                        if !all {
                            job.range = Some((first, last.max(first)));
                        }
                    });
                });
                ui.end_row();
            });
            if let Some(error) = &job.error {
                ui.add_space(8.0);
                ui.label(RichText::new(error).color(Color32::from_rgb(0xd9, 0x30, 0x25)));
            }
            ui.add_space(16.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let enabled = !job.printers.is_empty();
                let button = ui.add_enabled(enabled, egui::Button::new(RichText::new(tr("Print")).color(Color32::WHITE)).fill(self.info.accent));
                button.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, "Print"));
                if button.clicked() {
                    print = true;
                }
                if ui.button(tr("Cancel")).clicked() {
                    close = true;
                }
            });
        });
        if modal.should_close() {
            close = true;
        }
        if print {
            let title = self.path.as_deref().map(display_name).unwrap_or_else(|| tr("Untitled"));
            match crate::print::submit(&job, &title, &self.spooler) {
                Ok(_) => {
                    self.notify(format!("{} {title}", tr("Sent to the printer:")));
                    return;
                }
                Err(error) => job.error = Some(error),
            }
        }
        if !close {
            self.print = Some(job);
        }
    }

    fn dialog_ui(&mut self, ctx: &egui::Context, mut dialog: Dialog, p: &Palette) {
        let mut done: Option<Option<(u16, DialogResult)>> = None;
        let modal = egui::Modal::new(egui::Id::unique("off42-dialog")).show(ctx, |ui| {
            ui.set_width(420.0);
            match &mut dialog {
                Dialog::Confirm { id, title, text } => {
                    ui.label(RichText::new(title.as_str()).font(theme::semibold(18.0)));
                    ui.add_space(8.0);
                    ui.label(text.as_str());
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_button(ui, &tr("Yes"), p).clicked() {
                            done = Some(Some((*id, DialogResult::Confirmed(true))));
                        }
                        if ui.add(egui::Button::new(tr("No")).corner_radius(theme::capsule(32.0)).min_size(Vec2::new(88.0, 32.0))).clicked() {
                            done = Some(Some((*id, DialogResult::Confirmed(false))));
                        }
                    });
                }
                Dialog::Info { title, text } => {
                    ui.label(RichText::new(title.as_str()).font(theme::semibold(18.0)));
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| ui.label(text.as_str()));
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_button(ui, &tr("OK"), p).clicked() {
                            done = Some(None);
                        }
                    });
                }
                Dialog::Choices { id, values, checked } => {
                    ui.label(RichText::new(tr("Choose a value")).font(theme::semibold(18.0)));
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        for (i, v) in values.iter().enumerate() {
                            if ui.selectable_label(*checked == Some(i), v).clicked() {
                                done = Some(Some((*id, DialogResult::GridChoice(v.clone()))));
                            }
                        }
                    });
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(egui::Button::new(tr("Cancel")).corner_radius(theme::capsule(32.0)).min_size(Vec2::new(88.0, 32.0))).clicked() {
                            done = Some(None);
                        }
                    });
                }
                Dialog::Font { id, choice } => {
                    ui.label(RichText::new(tr("Font")).font(theme::semibold(18.0)));
                    ui.add_space(8.0);
                    let mut families: Vec<String> = theme::document_fonts().iter().map(|f| f.name.clone()).collect();
                    if !families.contains(&choice.family) {
                        families.insert(0, choice.family.clone());
                    }
                    egui::ComboBox::from_label(tr("Family"))
                        .selected_text(choice.family.as_str())
                        .height(360.0)
                        .show_ui(ui, |ui| {
                            for family in &families {
                                let (font, _) = theme::document_font(family, false, false, 15.0);
                                let text = RichText::new(family.as_str()).font(font);
                                ui.selectable_value(&mut choice.family, family.clone(), text);
                            }
                        });
                    if families.len() == 1 {
                        ui.label(RichText::new(tr("Install the font pack (Help ▸ Font Pack…) for more fonts.")).color(p.muted));
                    }
                    ui.add(egui::DragValue::new(&mut choice.points).range(1.0..=400.0).speed(0.5).suffix(" pt"));
                    ui.checkbox(&mut choice.bold, tr("Bold"));
                    ui.checkbox(&mut choice.italic, tr("Italic"));
                    ui.checkbox(&mut choice.underline, tr("Underline"));
                    let (font, slant) = theme::document_font(&choice.family, choice.bold, choice.italic, 22.0);
                    let mut sample = egui::text::LayoutJob::default();
                    let mut format = egui::TextFormat::simple(font, p.text);
                    format.italics = slant;
                    sample.append("AaBbCc АаБбВв 123", 0.0, format);
                    ui.add_space(6.0);
                    ui.label(sample);
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_button(ui, &tr("OK"), p).clicked() {
                            done = Some(Some((*id, DialogResult::Font(choice.clone()))));
                        }
                        if ui.add(egui::Button::new(tr("Cancel")).corner_radius(theme::capsule(32.0)).min_size(Vec2::new(88.0, 32.0))).clicked() {
                            done = Some(None);
                        }
                    });
                }
                Dialog::FontPack { status } => {
                    ui.label(RichText::new(tr("Font Pack")).font(theme::semibold(18.0)));
                    ui.add_space(8.0);
                    ui.label(tr("Open-source fonts (SIL Open Font License) that stand in for Calibri, Cambria, Arial, Times New Roman and Courier New with the same metrics, so documents keep their line and page breaks, plus more families for documents. About 20 MB."));
                    ui.add_space(8.0);
                    ui.label(RichText::new(status.as_str()).color(p.muted));
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_button(ui, &tr("Download"), p).clicked() {
                            *status = install_font_pack(ctx);
                        }
                        if ui.add(egui::Button::new(tr("Remove")).corner_radius(theme::capsule(32.0)).min_size(Vec2::new(88.0, 32.0))).clicked() {
                            *status = match theme::font_pack_dir().map(|d| fonts42::pack::remove(&d)) {
                                Some(Ok(())) => {
                                    theme::install(ctx);
                                    tr("The font pack was removed.")
                                }
                                Some(Err(e)) => e,
                                None => tr("This computer has no folder for the font pack."),
                            };
                        }
                        if ui.add(egui::Button::new(tr("Close")).corner_radius(theme::capsule(32.0)).min_size(Vec2::new(88.0, 32.0))).clicked() {
                            done = Some(None);
                        }
                    });
                }
                Dialog::Color { id, color } => {
                    ui.label(RichText::new(tr("Color")).font(theme::semibold(18.0)));
                    ui.add_space(8.0);
                    let mut c = Color32::from_rgb(color[0], color[1], color[2]);
                    egui::color_picker::color_picker_color32(ui, &mut c, egui::color_picker::Alpha::Opaque);
                    *color = [c.r(), c.g(), c.b()];
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_button(ui, &tr("OK"), p).clicked() {
                            done = Some(Some((*id, DialogResult::Color(*color))));
                        }
                        if ui.add(egui::Button::new(tr("Cancel")).corner_radius(theme::capsule(32.0)).min_size(Vec2::new(88.0, 32.0))).clicked() {
                            done = Some(None);
                        }
                    });
                }
            }
        });
        if modal.should_close() && done.is_none() {
            done = Some(None);
        }
        match done {
            None => self.dialog = Some(dialog),
            Some(None) => {}
            Some(Some((id, result))) => {
                if !self.commit_text() { return; }
                let result = self.app.dialog_result(id, result);
                self.report(result, tr("Done"));
            }
        }
    }
}

impl eframe::App for Host {
    fn ui(&mut self, root: &mut Ui, _frame: &mut eframe::Frame) {
        self.draw(root);
    }
}

fn primary_button(ui: &mut Ui, label: &str, p: &Palette) -> Response {
    let text = if p.dark { Color32::from_rgb(0x06, 0x2e, 0x6f) } else { Color32::WHITE };
    ui.add(egui::Button::new(RichText::new(label).color(text)).fill(p.select).stroke(Stroke::NONE).corner_radius(theme::capsule(32.0)).min_size(Vec2::new(88.0, 32.0)))
}

pub(crate) fn display_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

fn ext_of(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase()
}

/// None means the chooser must list all files, including names without an extension.
fn pattern_extensions(pattern: &str) -> Option<Vec<String>> {
    let mut extensions = Vec::new();
    for glob in pattern.split(';').map(str::trim) {
        if matches!(glob, "*" | "*.*") { return None; }
        if let Some(extension) = glob.strip_prefix("*.") {
            extensions.push(extension.to_ascii_lowercase());
        }
    }
    Some(extensions)
}

#[cfg(test)]
#[test]
fn wildcard_file_filters_include_extensionless_attachments() {
    assert_eq!(pattern_extensions("*.*"), None);
    assert_eq!(pattern_extensions("*.pdf; *"), None);
    assert_eq!(pattern_extensions("*.png; *.JPEG"), Some(vec!["png".into(), "jpeg".into()]));
}

pub(crate) fn column_name(mut c: usize) -> String {
    let mut name = String::new();
    loop {
        name.insert(0, (b'A' + (c % 26) as u8) as char);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn column_names_follow_spreadsheet_letters() {
        assert_eq!(column_name(0), "A");
        assert_eq!(column_name(25), "Z");
        assert_eq!(column_name(26), "AA");
        assert_eq!(column_name(701), "ZZ");
    }
}

/// How many fonts of the pack are installed, and where.
fn font_pack_status() -> String {
    let Some(dir) = theme::font_pack_dir() else { return tr("This computer has no folder for the font pack.") };
    let faces = fonts42::pack::installed(&dir);
    if faces.is_empty() {
        return tr("The font pack is not installed.");
    }
    let families: std::collections::BTreeSet<&str> = faces.iter().map(|f| f.id.as_str()).collect();
    format!("{} {} ({})", families.len(), tr("font families installed"), dir.display())
}

/// Installs the pack (from OFF42_FONT_PACK_SOURCE, a folder laid out like fonts42/dist, when set; otherwise downloaded
/// from the web site, every file checked against the manifest) and registers it with egui.
fn install_font_pack(ctx: &egui::Context) -> String {
    let Some(dir) = theme::font_pack_dir() else { return tr("This computer has no folder for the font pack.") };
    let result = match std::env::var_os("OFF42_FONT_PACK_SOURCE") {
        Some(source) => fonts42::pack::install_from_dir(std::path::Path::new(&source), &dir),
        None => fonts42::pack::download(
            &std::env::var("OFF42_FONT_PACK_URL").unwrap_or_else(|_| fonts42::pack::DEFAULT_URL.to_string()),
            &dir,
        ),
    };
    match result {
        Ok(_) => {
            theme::install(ctx);
            font_pack_status()
        }
        Err(e) => e,
    }
}
