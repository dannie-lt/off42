//! The window of the communication apps (EML42, COM42, CAL42, NOT42) on Linux, and on macOS for the screenshot
//! harness. The app model describes its window as a `pane42::Screen`; this host draws it with the cross-platform kit
//! (DESIGN.md, "Web kit and app layout" and "Shape and navigation rules"): a 48 pt top bar (app mark, title and
//! subtitle, navigation, search, a segmented switch, actions and a busy spinner), the egui menu bar (the app's menus
//! plus View ▸ Appearance and Language and Help ▸ About), an optional tool strip, then flat columns — sidebar, list
//! and detail — separated by 1 px lines, each scrolling on its own with its footer pinned at the bottom. Dialogs and
//! confirmations are egui modals; one snackbar reports toasts; the status chip sits at the bottom right.
//!
//! Interactions go back to the model as `pane42::Event`s; the `Effect`s it answers with are carried out here
//! (system browser, file choosers through the XDG portal or the in-window chooser, clipboard, confirmations).
use crate::files::{FileDialog, Outcome, Purpose};
use crate::icons::{Icon, Icons};
use crate::theme::{self, AppInfo, Palette};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Frame, Key, Layout, Margin, Modifiers, Rect, Response, RichText, Role, Sense,
    Stroke, Ui, Vec2, WidgetInfo,
};
use pane42::{Block, Button, ButtonStyle, Column, Effect, Event, FileFilter, Menu, PaneApp, Screen};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use suite42_app::localization;

#[path = "pane_blocks.rs"]
mod blocks;
#[path = "pane_calendar.rs"]
mod calendar;
#[path = "pane_wall.rs"]
mod wall;

use blocks::{Area, Kit};

#[cfg(test)]
pub(crate) fn calendar_gutter() -> f32 {
    calendar::GUTTER
}

#[cfg(test)]
pub(crate) fn calendar_hour_height() -> f32 {
    calendar::HOUR_HEIGHT
}

/// Height of the top bar.
pub const TOP_HEIGHT: f32 = 48.0;
/// Height of the menu bar under the top bar.
pub const MENU_HEIGHT: f32 = 28.0;
/// Height of the optional tool strip.
pub const STRIP_HEIGHT: f32 = 44.0;
/// Column widths when the model leaves them to the host (`Column::width` 0).
const SIDEBAR_WIDTH: f32 = 240.0;
const LIST_WIDTH: f32 = 360.0;

fn tr(source: &str) -> String {
    localization::text(source)
}

/// Open a pane app's window: `--help` and `--version` print and return; other arguments go to
/// `PaneApp::open_args` (files and links to open).
pub fn run(app: Box<dyn PaneApp>) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let id = app.app_id();
    match args.first().map(String::as_str) {
        Some("-h" | "--help") => {
            print!("{}", usage(id));
            return;
        }
        Some("--version") => {
            println!("{id} {} (Linux preview)", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some(flag) if flag.starts_with("--") => {
            eprint!("{}", usage(id));
            std::process::exit(2);
        }
        _ => {}
    }
    let mut host = PaneHost::new(app, true);
    host.open_args(&args);
    let title = host.screen.title.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(if title.is_empty() { id.to_string() } else { title })
            .with_app_id(crate::app_id(id))
            // GNOME: the top bar is the title bar (client-side decorations); macOS keeps its own frame.
            .with_decorations(cfg!(target_os = "macos"))
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([760.0, 480.0])
            .with_icon(crate::window_icon(id)),
        ..Default::default()
    };
    let result = eframe::run_native(
        id,
        options,
        Box::new(|cc| {
            theme::install(&cc.egui_ctx);
            Ok(Box::new(host))
        }),
    );
    if let Err(error) = result {
        eprintln!("Cannot open a window ({error}).");
        std::process::exit(1);
    }
}

fn usage(id: &str) -> String {
    format!("{id} (off42 Linux preview)\n\nUsage:\n  {id} [FILE|LINK]...   open the window (needs X11 or Wayland)\n  {id} --version\n  {id} --help\n")
}

pub(crate) struct Snack {
    text: String,
    error: bool,
    first_frame_time: Option<f64>,
}

struct Confirm {
    request: String,
    title: String,
    text: String,
    ok: String,
    cancel: String,
    danger: bool,
    /// Asked by `close_request`: OK also closes the window.
    closing: bool,
}

/// A file chooser waiting for its answer (`Effect::PickOpen`/`PickSave`/`PickFolder`).
struct Picker {
    request: String,
    dialog: Option<FileDialog>,
    #[cfg(target_os = "linux")]
    portal: Option<std::sync::mpsc::Receiver<Result<Option<crate::portal::Chosen>, String>>>,
}

/// The window of one pane app.
pub struct PaneHost {
    app: Box<dyn PaneApp>,
    screen: Screen,
    info: AppInfo,
    kit: Kit,
    queue: VecDeque<Effect>,
    snack: Option<Snack>,
    confirm: Option<Confirm>,
    picker: Option<Picker>,
    about: bool,
    /// A real window: opens links and files with the system, uses the XDG portal and starts other apps.
    live: bool,
    /// Draws the window's close button and moves the window from the top bar (client-side decorations).
    csd: bool,
    #[cfg(target_os = "linux")]
    portal_off: bool,
    last_poll: Option<Instant>,
    close_approved: bool,
    window_title: String,
    app_icon: Option<egui::TextureHandle>,
    styled: bool,
    /// What the host handed to the system (links, files, started apps), for tests.
    opened: Vec<String>,
    copied: Option<String>,
    quit: bool,
}

impl PaneHost {
    /// A host for `app`; `live` is false in headless tests (nothing is opened or started outside the window).
    pub fn new(mut app: Box<dyn PaneApp>, live: bool) -> Self {
        let info = theme::app_info(app.app_id());
        let screen = app.screen();
        PaneHost {
            kit: Kit::new(info),
            app,
            screen,
            info,
            queue: VecDeque::new(),
            snack: None,
            confirm: None,
            picker: None,
            about: false,
            live,
            csd: live && !cfg!(target_os = "macos"),
            #[cfg(target_os = "linux")]
            portal_off: false,
            last_poll: None,
            close_approved: false,
            window_title: String::new(),
            app_icon: None,
            styled: false,
            opened: Vec::new(),
            copied: None,
            quit: false,
        }
    }

    /// Hand command-line files and links to the model.
    pub fn open_args(&mut self, args: &[String]) {
        if args.is_empty() {
            return;
        }
        let effects = self.app.open_args(args);
        self.queue.extend(effects);
        self.screen = self.app.screen();
    }

    /// The model, for tests and harnesses.
    pub fn app_mut(&mut self) -> &mut dyn PaneApp {
        self.app.as_mut()
    }

    /// The screen as last drawn.
    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    /// Send an event as if the person had done it, run the effects and refresh the screen.
    pub fn send(&mut self, event: Event) {
        self.dispatch(event);
        self.screen = self.app.screen();
    }

    /// The snackbar's text, if one is shown.
    pub fn snack_text(&self) -> Option<&str> {
        self.snack.as_ref().map(|s| s.text.as_str())
    }

    /// Links, files and apps the host handed to the system (`OpenUrl`, `OpenPath`, the app switcher).
    pub fn opened(&self) -> &[String] {
        &self.opened
    }

    /// The text last copied by `Effect::CopyText`.
    pub fn copied(&self) -> Option<&str> {
        self.copied.as_deref()
    }

    /// Whether the model asked to close the window (`Effect::Quit`) or the close was approved.
    pub fn quit_requested(&self) -> bool {
        self.quit || self.close_approved
    }

    /// The request of the open confirmation, if any.
    pub fn confirm_request(&self) -> Option<&str> {
        self.confirm.as_ref().map(|c| c.request.as_str())
    }

    /// Answer the open confirmation as the OK or Cancel button would.
    pub fn answer_confirm(&mut self, ok: bool) {
        if let Some(confirm) = self.confirm.take() {
            self.finish_confirm(confirm, ok);
            self.screen = self.app.screen();
        }
    }

    /// The request of the file chooser waiting for an answer, if any.
    pub fn pick_request(&self) -> Option<&str> {
        self.picker.as_ref().map(|p| p.request.as_str())
    }

    /// Answer the open file chooser (empty: cancelled), as choosing in the dialog would.
    pub fn answer_pick(&mut self, paths: Vec<PathBuf>) {
        if let Some(picker) = self.picker.take() {
            self.dispatch(Event::Picked { request: picker.request, paths });
            self.screen = self.app.screen();
        }
    }

    /// Ask the model whether the window may close, as the window's close button does.
    pub fn request_close(&mut self) {
        if self.close_approved || self.confirm.as_ref().is_some_and(|c| c.closing) {
            return;
        }
        match self.app.close_request() {
            None => self.close_approved = true,
            Some(Effect::Confirm { request, title, text, ok, cancel, danger }) => {
                self.confirm = Some(Confirm { request, title, text, ok, cancel, danger, closing: true });
            }
            Some(other) => {
                self.queue.push_back(other);
                self.close_approved = true;
            }
        }
    }

    fn dispatch(&mut self, event: Event) {
        let effects = self.app.event(event);
        self.queue.extend(effects);
    }

    fn notify(&mut self, text: impl Into<String>, error: bool) {
        self.snack = Some(Snack { text: text.into(), error, first_frame_time: None });
    }

    fn open_external(&mut self, target: String) {
        if self.live {
            let program = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
            if let Err(error) = std::process::Command::new(program).arg(&target).spawn() {
                self.notify(format!("{program}: {error}"), true);
            }
        }
        self.opened.push(target);
    }

    /// Carry out queued effects until one needs an answer (a confirmation or a file chooser).
    fn run_effects(&mut self, ctx: &egui::Context) {
        while self.confirm.is_none() && self.picker.is_none() {
            let Some(effect) = self.queue.pop_front() else { break };
            match effect {
                Effect::OpenUrl(url) => self.open_external(url),
                Effect::OpenPath(path) => self.open_external(path.display().to_string()),
                Effect::PickOpen { request, title, filters, multiple: _ } => self.pick(ctx, request, Purpose::Open, title, String::new(), filters),
                Effect::PickSave { request, title, name, filters } => self.pick(ctx, request, Purpose::SaveAs, title, name, filters),
                Effect::PickFolder { request, title } => self.pick(ctx, request, Purpose::Folder, title, String::new(), Vec::new()),
                Effect::Toast { text, error } => self.notify(text, error),
                Effect::CopyText(text) => {
                    ctx.copy_text(text.clone());
                    self.copied = Some(text);
                }
                Effect::Confirm { request, title, text, ok, cancel, danger } => {
                    self.confirm = Some(Confirm { request, title, text, ok, cancel, danger, closing: false });
                }
                // DESIGN.md "Desktop notifications in egui": notifications are the snackbar.
                Effect::Notify { title, text } => {
                    let line = if text.is_empty() { title } else if title.is_empty() { text } else { format!("{title}: {text}") };
                    self.notify(line, false);
                }
                Effect::Quit => {
                    self.quit = true;
                    self.close_approved = true;
                }
            }
        }
    }

    fn pick(&mut self, ctx: &egui::Context, request: String, purpose: Purpose, title: String, name: String, filters: Vec<FileFilter>) {
        let extensions: Vec<String> = filters.iter().flat_map(|f| f.extensions.iter().map(|e| e.to_ascii_lowercase())).filter(|e| e != "*").collect();
        #[cfg(target_os = "linux")]
        if self.live && !self.portal_off && crate::portal::enabled() {
            let list: Vec<crate::portal::Filter> = filters
                .iter()
                .map(|f| crate::portal::Filter { name: f.name.clone(), patterns: f.extensions.iter().map(|e| format!("*.{e}")).collect() })
                .collect();
            let (send, answer) = std::sync::mpsc::channel();
            let ctx = ctx.clone();
            let folder = std::env::var_os("HOME").map(PathBuf::from);
            let (t, n, p) = (title.clone(), name.clone(), purpose.clone());
            std::thread::spawn(move || {
                let result = match p {
                    Purpose::SaveAs => crate::portal::save_file(&t, &n, folder.as_deref(), &list, 0),
                    Purpose::Folder => crate::portal::open_file(&t, &[], folder.as_deref(), true),
                    _ => crate::portal::open_file(&t, &list, folder.as_deref(), false),
                };
                let _ = send.send(result);
                ctx.request_repaint();
            });
            let dialog = FileDialog::new(purpose, title, None, name, extensions);
            self.picker = Some(Picker { request, dialog: Some(dialog), portal: Some(answer) });
            return;
        }
        let _ = ctx;
        let dialog = FileDialog::new(purpose, title, None, name, extensions);
        self.picker = Some(Picker {
            request,
            dialog: Some(dialog),
            #[cfg(target_os = "linux")]
            portal: None,
        });
    }

    fn finish_confirm(&mut self, confirm: Confirm, ok: bool) {
        self.dispatch(Event::Confirmed { request: confirm.request, ok });
        if confirm.closing && ok {
            self.close_approved = true;
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let interval = Duration::from_millis(u64::from(self.app.poll_interval_ms().max(16)));
        if self.last_poll.is_none_or(|t| t.elapsed() >= interval) {
            self.last_poll = Some(Instant::now());
            let (changed, effects) = self.app.poll();
            let had_effects = !effects.is_empty();
            self.queue.extend(effects);
            if changed || had_effects {
                self.screen = self.app.screen();
            }
        }
        ctx.request_repaint_after(interval);
    }

    fn app_icon(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        if self.app_icon.is_none() {
            let png = crate::app_icon_png(self.app.app_id())?;
            let image = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?.into_rgba8();
            let (w, h) = image.dimensions();
            let color = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], image.as_raw());
            self.app_icon = Some(ctx.load_texture("off42-pane-app-icon", color, egui::TextureOptions::LINEAR));
        }
        self.app_icon.clone()
    }

    // ----- keyboard -------------------------------------------------------------------

    /// Menu shortcuts, then the keys the model hears (`Event::Key`) and list navigation.
    fn keys(&mut self, ctx: &egui::Context) {
        if self.confirm.is_some() || self.picker.is_some() {
            return;
        }
        if self.about {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.about = false;
            }
            return;
        }
        if let Some(dialog) = &self.screen.dialog {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                let id = format!("{}:cancel", dialog.id);
                self.kit.events.push(Event::Click(id));
            }
            return;
        }
        let typing = ctx.text_edit_focused();
        let mut bound: Vec<(Modifiers, Key, String)> = Vec::new();
        for item in self.screen.menus.iter().flat_map(|m| &m.items) {
            if !item.enabled || item.shortcut.is_empty() {
                continue;
            }
            if let Some((mods, key)) = parse_shortcut(&item.shortcut) {
                bound.push((mods, key, item.id.clone()));
            }
        }
        // The most specific shortcut first (Ctrl+Shift+R before Ctrl+R).
        bound.sort_by_key(|(m, _, _)| std::cmp::Reverse(u8::from(m.command) + u8::from(m.shift) + u8::from(m.alt)));
        for (mods, key, id) in bound {
            let plain = !mods.command && !mods.alt && !matches!(key, Key::F1 | Key::F2 | Key::F3 | Key::F4 | Key::F5 | Key::F6 | Key::F7 | Key::F8 | Key::F9 | Key::F10 | Key::F11 | Key::F12);
            if plain && typing {
                continue;
            }
            if ctx.input_mut(|i| i.consume_key(mods, key)) {
                self.kit.events.push(Event::Click(id));
            }
        }
        if typing || egui::Popup::is_any_open(ctx) {
            return;
        }
        for (key, name) in [(Key::Escape, "Escape"), (Key::Delete, "Delete"), (Key::ArrowUp, "Up"), (Key::ArrowDown, "Down"), (Key::Enter, "Enter")] {
            if !ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                continue;
            }
            let handled = match key {
                Key::ArrowUp => self.kit.step_list(&self.screen, -1),
                Key::ArrowDown => self.kit.step_list(&self.screen, 1),
                Key::Enter => self.kit.activate_list(&self.screen),
                _ => false,
            };
            if !handled && key != Key::Enter {
                self.kit.events.push(Event::Key(name.into()));
            }
        }
    }

    // ----- drawing ----------------------------------------------------------------------

    pub fn draw(&mut self, root: &mut Ui) {
        let ctx = root.ctx().clone();
        if !self.styled {
            theme::install(&ctx);
            self.styled = true;
        }
        self.kit.icons.load(&ctx);
        self.poll(&ctx);
        if ctx.input(|i| i.viewport().close_requested()) && !self.close_approved {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.request_close();
        }
        self.run_effects(&ctx);
        let p = theme::palette(&ctx);
        self.kit.begin(&ctx, p);
        self.keys(&ctx);
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !dropped.is_empty() {
            self.kit.events.push(Event::Dropped(dropped));
        }
        let title = if self.screen.title.is_empty() { self.app.app_id().to_string() } else { self.screen.title.clone() };
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
        let mut screen = std::mem::take(&mut self.screen);
        self.top_bar(root, &ctx, &mut screen, &p);
        self.menu_bar(root, &ctx, &screen.menus, &p);
        if !screen.strip.is_empty() {
            self.tool_strip(root, &screen.strip, &p);
        }
        self.columns(root, &mut screen, &p);
        if let Some(dialog) = &mut screen.dialog {
            self.kit.dialog(&ctx, dialog);
        }
        self.screen = screen;
        self.overlays(&ctx, &p);
        self.drop_hint(&ctx, &p);
        let events = std::mem::take(&mut self.kit.events);
        let changed = !events.is_empty();
        for event in events {
            self.dispatch(event);
        }
        if changed {
            self.screen = self.app.screen();
            ctx.request_repaint();
        }
        if !self.queue.is_empty() {
            self.run_effects(&ctx);
            ctx.request_repaint();
        }
        if self.close_approved && self.live {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.resize_edges(&ctx);
    }

    fn landmark(ui: &Ui, rect: Rect, role: Role, name: &str) {
        let response = ui.interact(rect, ui.scope_id().with(("pane-landmark", name)), Sense::hover());
        let name = name.to_string();
        response.widget_info(|| WidgetInfo::labeled(role, true, &name));
    }

    fn top_bar(&mut self, root: &mut Ui, ctx: &egui::Context, screen: &mut Screen, p: &Palette) {
        let icon = self.app_icon(ctx);
        let mut switch_to: Option<&'static str> = None;
        let csd = self.csd;
        let mut close = false;
        let panel = egui::Panel::top("pane-top")
            .exact_size(TOP_HEIGHT)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.chrome).inner_margin(Margin::symmetric(12, 0)))
            .show(root, |ui| {
                let bar = ui.max_rect();
                ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.line));
                let drag = ui.interact(bar, ui.scope_id().with("pane-top-drag"), Sense::click_and_drag());
                if csd {
                    if drag.drag_started_by(egui::PointerButton::Primary) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if drag.double_clicked() {
                        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                    }
                }
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    // The app mark opens the switcher: the other OFF42 apps, started as sibling executables.
                    let mark = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click()).1;
                    if let Some(icon) = &icon {
                        ui.painter().image(icon.id(), Rect::from_center_size(mark.rect.center(), Vec2::splat(28.0)), Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
                    } else {
                        crate::icons::paint_logo(ui.painter(), mark.rect, self.info.logo, self.info.accent);
                    }
                    let apps_label = tr("Apps");
                    mark.widget_info(|| WidgetInfo::labeled(Role::Button, true, &apps_label));
                    egui::Popup::menu(&mark).show(|ui| {
                        ui.set_min_width(220.0);
                        for app in theme::APPS.iter().filter(|a| a.exe != self.info.exe) {
                            let r = ui.add(egui::Button::new(format!("{} — {}", app.exe, tr(app.title))).min_size(Vec2::new(ui.available_width(), 30.0)));
                            if r.clicked() {
                                switch_to = Some(app.exe);
                            }
                        }
                    });
                    let top = &mut screen.top;
                    let title = if top.title.is_empty() { self.info.exe.to_string() } else { top.title.clone() };
                    ui.label(RichText::new(&title).font(theme::semibold(15.5)).color(p.text));
                    if !top.subtitle.is_empty() {
                        ui.add(egui::Label::new(RichText::new(&top.subtitle).font(FontId::proportional(12.5)).color(p.muted)).truncate());
                    }
                    if !top.nav.is_empty() {
                        ui.add_space(8.0);
                        for b in &top.nav {
                            self.kit.button(ui, b, false, 32.0);
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if csd {
                            let (rect, r) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
                            let label = tr("Close Window");
                            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
                            ui.painter().circle_filled(rect.center(), 12.0, if r.hovered() { p.pressed } else { p.hover });
                            self.kit.icons.paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(14.0)), Icon::Close, p.icon);
                            if r.on_hover_text(&label).clicked() {
                                close = true;
                            }
                        }
                        for b in top.actions.iter().rev() {
                            self.kit.button(ui, b, false, 32.0);
                        }
                        if let Some(busy) = &screen.busy {
                            let r = ui.add(egui::Spinner::new().size(16.0).color(theme::accent_text(&self.info, p)));
                            let tip = busy.clone();
                            r.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, &tip));
                            r.on_hover_text(busy);
                        }
                        if let Some(seg) = &top.segmented {
                            self.kit.segmented(ui, seg);
                        }
                        if let Some(search) = &mut top.search {
                            let width = (ui.available_width() - 16.0).clamp(140.0, 360.0);
                            ui.add_space(8.0);
                            self.kit.search(ui, search, width);
                        }
                    });
                });
            });
        Self::landmark(root, panel.response.rect, Role::Banner, "Top bar");
        if close {
            self.request_close();
        }
        if let Some(exe) = switch_to {
            if self.live {
                if let Err(error) = crate::launch_app(exe) {
                    self.notify(error, true);
                }
            }
            self.opened.push(exe.to_string());
        }
    }

    fn menu_bar(&mut self, root: &mut Ui, ctx: &egui::Context, menus: &[Menu], p: &Palette) {
        let view = tr("View");
        let help = tr("Help");
        let mut clicked: Option<String> = None;
        let mut about = false;
        let mut notice: Option<(String, bool)> = None;
        egui::Panel::top("pane-menu")
            .exact_size(MENU_HEIGHT)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.chrome).inner_margin(Margin::symmetric(8, 0)))
            .show(root, |ui| {
                let bar = ui.max_rect();
                ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.line));
                theme::flat(ui);
                egui::MenuBar::new().ui(ui, |ui| {
                    let mut has_view = false;
                    let mut has_help = false;
                    for menu in menus {
                        let is_view = menu.title == view;
                        let is_help = menu.title == help;
                        has_view |= is_view;
                        has_help |= is_help;
                        ui.menu_button(&menu.title, |ui| {
                            ui.set_min_width(240.0);
                            for item in &menu.items {
                                if item.separator {
                                    ui.separator();
                                }
                                if self.kit.menu_item(ui, &item.label, &shortcut_label(&item.shortcut), item.enabled, item.checked).clicked() {
                                    clicked = Some(item.id.clone());
                                    ui.close();
                                }
                            }
                            if is_view {
                                ui.separator();
                                notice = self.host_view_items(ui, ctx);
                            }
                            if is_help {
                                ui.separator();
                                about |= self.about_item(ui);
                            }
                        });
                    }
                    if !has_view {
                        ui.menu_button(&view, |ui| {
                            ui.set_min_width(240.0);
                            notice = self.host_view_items(ui, ctx);
                        });
                    }
                    if !has_help {
                        ui.menu_button(&help, |ui| {
                            ui.set_min_width(240.0);
                            about |= self.about_item(ui);
                        });
                    }
                });
            });
        if let Some(id) = clicked {
            self.kit.events.push(Event::Click(id));
        }
        if about {
            self.about = true;
        }
        if let Some((text, error)) = notice {
            self.notify(text, error);
        }
    }

    fn about_item(&mut self, ui: &mut Ui) -> bool {
        let label = format!("{} {}", tr("About"), self.info.exe);
        let r = self.kit.menu_item(ui, &label, "", true, false);
        if r.clicked() {
            ui.close();
        }
        r.clicked()
    }

    /// View ▸ Appearance (System/Light/Dark) and Language ▸ (applies after restart), as in the document windows.
    fn host_view_items(&mut self, ui: &mut Ui, ctx: &egui::Context) -> Option<(String, bool)> {
        let mut notice = None;
        let pref = ctx.options(|o| o.theme_preference);
        ui.menu_button(tr("Appearance"), |ui| {
            for (label, value) in [("System", egui::ThemePreference::System), ("Light", egui::ThemePreference::Light), ("Dark", egui::ThemePreference::Dark)] {
                if self.kit.menu_item(ui, &tr(label), "", true, pref == value).clicked() {
                    ctx.set_theme(value);
                    ui.close();
                }
            }
        });
        ui.menu_button(tr("Language"), |ui| {
            let current = localization::current();
            egui::ScrollArea::vertical().max_height(ctx.content_rect().height() - 160.0).show(ui, |ui| {
                for language in localization::LANGUAGES {
                    if self.kit.menu_item(ui, language.name, "", true, language == current).clicked() {
                        notice = Some(match localization::save(language) {
                            Ok(()) => (format!("{} {} — {}", tr("Language"), language.name, tr("restart to apply")), false),
                            Err(e) => (e, true),
                        });
                        ui.close();
                    }
                }
            });
        });
        notice
    }

    fn tool_strip(&mut self, root: &mut Ui, strip: &[Vec<Button>], p: &Palette) {
        let panel = egui::Panel::top("pane-strip")
            .exact_size(STRIP_HEIGHT)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.toolbar).inner_margin(Margin::symmetric(12, 0)))
            .show(root, |ui| {
                let bar = ui.max_rect();
                ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.line));
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for group in strip {
                        theme::tool_group(p).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                for b in group {
                                    self.kit.tool_button(ui, b);
                                }
                            });
                        });
                    }
                });
            });
        Self::landmark(root, panel.response.rect, Role::Toolbar, "Tool strip");
    }

    fn columns(&mut self, root: &mut Ui, screen: &mut Screen, p: &Palette) {
        let fills = |c: &Column| c.blocks.iter().chain(&c.footer).any(|b| matches!(b, Block::Calendar(_) | Block::Wall(_)));
        if !screen.sidebar.is_empty() {
            let width = if screen.sidebar.width > 0 { screen.sidebar.width as f32 } else { SIDEBAR_WIDTH };
            let column = &mut screen.sidebar;
            let panel = egui::Panel::left("pane-sidebar")
                .exact_size(width)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new().fill(p.chrome).inner_margin(Margin::symmetric(12, 12)))
                .show(root, |ui| self.kit.column(ui, "sidebar", column, Area::Sidebar));
            let r = panel.response.rect;
            root.painter().vline(r.right() - 0.5, r.y_range(), Stroke::new(1.0, p.line));
            Self::landmark(root, r, Role::Navigation, "Sidebar");
        }
        if !screen.list.is_empty() {
            let width = if screen.list.width > 0 { screen.list.width as f32 } else { LIST_WIDTH };
            let margin = if fills(&screen.list) { Margin::ZERO } else { Margin::symmetric(8, 10) };
            let column = &mut screen.list;
            let panel = egui::Panel::left("pane-list")
                .exact_size(width)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new().fill(p.bg).inner_margin(margin))
                .show(root, |ui| self.kit.column(ui, "list", column, Area::List));
            let r = panel.response.rect;
            root.painter().vline(r.right() - 0.5, r.y_range(), Stroke::new(1.0, p.line));
            Self::landmark(root, r, Role::List, "List");
        }
        let margin = if fills(&screen.detail) { Margin::ZERO } else { Margin::symmetric(24, 16) };
        let column = &mut screen.detail;
        let panel = egui::CentralPanel::default()
            .frame(Frame::new().fill(p.bg).inner_margin(margin))
            .show(root, |ui| self.kit.column(ui, "detail", column, Area::Detail));
        Self::landmark(root, panel.response.rect, Role::Main, "Detail");
    }

    fn overlays(&mut self, ctx: &egui::Context, p: &Palette) {
        self.picker_ui(ctx, p);
        if let Some(confirm) = self.confirm.take() {
            let mut answer: Option<bool> = None;
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                answer = Some(false);
            }
            egui::Modal::new(egui::Id::unique("pane-confirm"))
                .frame(Frame::new().fill(p.surface).corner_radius(theme::RADIUS_CARD).inner_margin(Margin::same(20)).stroke(Stroke::new(1.0, p.line)))
                .show(ctx, |ui| {
                    ui.set_width(400.0);
                    ui.label(RichText::new(&confirm.title).font(theme::semibold(17.0)).color(p.text));
                    if !confirm.text.is_empty() {
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(RichText::new(&confirm.text).color(p.muted)).wrap());
                    }
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let style = if confirm.danger { ButtonStyle::Danger } else { ButtonStyle::Primary };
                        let ok = Button { id: "confirm:ok".into(), label: confirm.ok.clone(), style, enabled: true, ..Default::default() };
                        if self.kit.draw_button(ui, &ok, false, 32.0).clicked() {
                            answer = Some(true);
                        }
                        let cancel = Button::new("confirm:cancel", confirm.cancel.clone());
                        if self.kit.draw_button(ui, &cancel, false, 32.0).clicked() {
                            answer = Some(false);
                        }
                    });
                });
            match answer {
                Some(ok) => {
                    self.finish_confirm(confirm, ok);
                    self.screen = self.app.screen();
                }
                None => self.confirm = Some(confirm),
            }
        }
        if self.about {
            let icon = self.app_icon(ctx);
            let mut close = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            egui::Modal::new(egui::Id::unique("pane-about"))
                .frame(Frame::new().fill(p.surface).corner_radius(theme::RADIUS_CARD).inner_margin(Margin::same(20)).stroke(Stroke::new(1.0, p.line)))
                .show(ctx, |ui| {
                    ui.set_width(380.0);
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
                        match &icon {
                            Some(icon) => {
                                ui.painter().image(icon.id(), rect, Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
                            }
                            None => crate::icons::paint_logo(ui.painter(), rect, self.info.logo, self.info.accent),
                        }
                        ui.vertical(|ui| {
                            ui.label(RichText::new(format!("{} — {}", self.info.exe, tr(self.info.title))).font(theme::semibold(18.0)).color(p.text));
                            ui.label(RichText::new(format!("off42 {} · {}", env!("CARGO_PKG_VERSION"), tr("Linux preview"))).color(p.muted));
                        });
                    });
                    let tagline = suite42_app::start::tagline(self.info.exe);
                    if !tagline.is_empty() {
                        ui.add_space(10.0);
                        ui.label(RichText::new(tr(tagline)).color(p.text));
                    }
                    if let Some((name, email)) = suite42_app::desktop_developer(self.info.exe) {
                        ui.add_space(8.0);
                        ui.label(RichText::new(format!("{} · {name}", tr("Author"))).color(p.muted));
                        ui.add(egui::Label::new(email).selectable(true));
                    }
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let b = Button { id: "about:close".into(), label: tr("Close"), style: ButtonStyle::Primary, enabled: true, ..Default::default() };
                        if self.kit.draw_button(ui, &b, false, 32.0).clicked() {
                            close = true;
                        }
                    });
                });
            if close {
                self.about = false;
            }
        }
        self.status_chip(ctx, p);
        self.snackbar(ctx, p);
    }

    fn picker_ui(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(mut picker) = self.picker.take() else { return };
        #[cfg(target_os = "linux")]
        if let Some(answer) = &picker.portal {
            use std::sync::mpsc::TryRecvError;
            match answer.try_recv() {
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(150));
                    self.picker = Some(picker);
                    return;
                }
                Ok(Ok(chosen)) => {
                    let paths = chosen.map(|c| vec![c.path]).unwrap_or_default();
                    self.dispatch(Event::Picked { request: picker.request, paths });
                    self.screen = self.app.screen();
                    return;
                }
                // No portal: the in-window chooser, for this and later requests.
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                    self.portal_off = true;
                    picker.portal = None;
                }
            }
        }
        let Some(dialog) = picker.dialog.as_mut() else {
            self.dispatch(Event::Picked { request: picker.request, paths: Vec::new() });
            return;
        };
        match dialog.show(ctx, &self.kit.icons, p) {
            Outcome::None => self.picker = Some(picker),
            Outcome::Cancel => {
                self.dispatch(Event::Picked { request: picker.request, paths: Vec::new() });
                self.screen = self.app.screen();
            }
            Outcome::Chosen(path, _) => {
                self.dispatch(Event::Picked { request: picker.request, paths: vec![path] });
                self.screen = self.app.screen();
            }
        }
    }

    fn status_chip(&mut self, ctx: &egui::Context, p: &Palette) {
        let status = self.screen.status.trim().to_string();
        if status.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::unique("pane-status"))
            .order(egui::Order::Foreground)
            .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-12.0, -10.0 - self.kit.detail_footer))
            .interactable(false)
            .show(ctx, |ui| {
                let frame = Frame::new()
                    .fill(p.chrome)
                    .stroke(Stroke::new(1.0, p.line))
                    .corner_radius(theme::RADIUS_CHIP)
                    .inner_margin(Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.label(RichText::new(&status).font(FontId::proportional(12.0)).color(p.muted));
                    });
                Self::landmark(ui, frame.response.rect, Role::Status, "Status");
            });
    }

    fn snackbar(&mut self, ctx: &egui::Context, p: &Palette) {
        if let Some(snack) = &mut self.snack {
            let life = if snack.error { 10.0 } else { 6.0 };
            let now = ctx.input(|i| i.time);
            let first = *snack.first_frame_time.get_or_insert(now);
            if now - first > life {
                self.snack = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }
        let Some(snack) = &self.snack else { return };
        let mut close = false;
        let (text, error) = (snack.text.clone(), snack.error);
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique("pane-snackbar"))
            .order(egui::Order::Tooltip)
            .anchor(Align2::LEFT_BOTTOM, Vec2::new(24.0, -24.0))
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
                            close = ui.add(egui::Button::new(RichText::new(tr("Dismiss")).font(theme::semibold(14.0)).color(p.snack_action))).clicked();
                        });
                    });
                Self::landmark(ui, frame.response.rect, Role::Status, "Notification");
            });
        if close {
            self.snack = None;
        }
    }

    /// While files are dragged over the window: an accent outline and the hint that dropping hands them to the app.
    fn drop_hint(&self, ctx: &egui::Context, p: &Palette) {
        if ctx.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        let rect = ctx.content_rect().shrink(6.0);
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("pane-drop")));
        let accent = theme::accent_text(&self.info, p);
        painter.rect_filled(rect, theme::RADIUS_CARD, accent.gamma_multiply(0.08));
        painter.rect_stroke(rect, theme::RADIUS_CARD, Stroke::new(2.0, accent), egui::StrokeKind::Inside);
        painter.text(rect.center(), Align2::CENTER_CENTER, tr("Drop files here"), theme::semibold(16.0), accent);
    }

    fn resize_edges(&self, ctx: &egui::Context) {
        if !self.csd || ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)) {
            return;
        }
        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
        let r = ctx.content_rect();
        let m = 5.0;
        let (l, rt, t, b) = (pos.x - r.left() < m, r.right() - pos.x < m, pos.y - r.top() < m, r.bottom() - pos.y < m);
        use egui::viewport::ResizeDirection as D;
        let dir = match (l, rt, t, b) {
            (true, _, true, _) => D::NorthWest,
            (_, true, true, _) => D::NorthEast,
            (true, _, _, true) => D::SouthWest,
            (_, true, _, true) => D::SouthEast,
            (true, ..) => D::West,
            (_, true, ..) => D::East,
            (_, _, true, _) => D::North,
            (_, _, _, true) => D::South,
            _ => return,
        };
        ctx.set_cursor_icon(match dir {
            D::North | D::South => egui::CursorIcon::ResizeVertical,
            D::East | D::West => egui::CursorIcon::ResizeHorizontal,
            D::NorthWest | D::SouthEast => egui::CursorIcon::ResizeNwSe,
            D::NorthEast | D::SouthWest => egui::CursorIcon::ResizeNeSw,
        });
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
        }
    }
}

impl eframe::App for PaneHost {
    fn ui(&mut self, root: &mut Ui, _frame: &mut eframe::Frame) {
        self.draw(root);
    }
}

/// A portable shortcut ("Ctrl+Shift+R", "Delete", "F5") as egui modifiers and key; Ctrl is Cmd on macOS.
pub fn parse_shortcut(text: &str) -> Option<(Modifiers, Key)> {
    let mut mods = Modifiers::NONE;
    let parts: Vec<&str> = text.split('+').map(str::trim).collect();
    let (key, modifiers) = match parts.as_slice() {
        // "Ctrl++": the plus key.
        [.., "", ""] => ("+", &parts[..parts.len() - 2]),
        [rest @ .., key] => (*key, rest),
        [] => return None,
    };
    for m in modifiers {
        match m.to_ascii_lowercase().as_str() {
            "ctrl" | "cmd" | "control" | "command" => mods |= Modifiers::COMMAND,
            "shift" => mods |= Modifiers::SHIFT,
            "alt" | "option" => mods |= Modifiers::ALT,
            _ => return None,
        }
    }
    let key = match key {
        "+" | "Plus" => Key::Plus,
        "Del" => Key::Delete,
        "Esc" => Key::Escape,
        k if k.chars().count() == 1 => Key::from_name(&k.to_ascii_uppercase())?,
        k => Key::from_name(k)?,
    };
    Some((mods, key))
}

/// How a shortcut is shown in a menu: as written on Linux, with ⌘ for Ctrl on macOS.
fn shortcut_label(text: &str) -> String {
    if cfg!(target_os = "macos") {
        text.replace("Ctrl+", "⌘").replace("Shift+", "⇧").replace("Alt+", "⌥")
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod shortcut_tests {
    use super::*;

    #[test]
    fn portable_shortcuts_parse() {
        assert_eq!(parse_shortcut("Ctrl+N"), Some((Modifiers::COMMAND, Key::N)));
        assert_eq!(parse_shortcut("Ctrl+Shift+R"), Some((Modifiers::COMMAND | Modifiers::SHIFT, Key::R)));
        assert_eq!(parse_shortcut("Delete"), Some((Modifiers::NONE, Key::Delete)));
        assert_eq!(parse_shortcut("F5"), Some((Modifiers::NONE, Key::F5)));
        assert_eq!(parse_shortcut("Ctrl++"), Some((Modifiers::COMMAND, Key::Plus)));
        assert_eq!(parse_shortcut("Hyper+X"), None);
    }
}
