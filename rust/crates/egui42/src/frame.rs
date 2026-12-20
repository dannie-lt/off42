//! The approved desktop frame on Linux (GNOME), shared with the Mac and Windows apps (canvas page 13):
//!
//! * header bar: sidebar, "Insert" with a drop-down chevron, the app's one text action, Undo/Redo on the left; the file name and
//!   "Modified" centred; search, the main menu ☰, the inspector and the window's close button on the right;
//! * tool strip (36): the app's tools as icon buttons;
//! * inspector (272) on the right: the forms commands used to ask for in modal dialogs, Find & Replace and the
//!   document's details, applied from the panel with Ctrl+Z to undo;
//! * status bar (28): position and counters with the file state on the left, views and zoom on the right;
//! * the main menu, keys and settings from the shared table (`suite42_app::menus`).
//!
//! The start window (one window for all seven apps) and the separate templates window live here too.
use super::*;
use suite42_app::menus::{self, Entry, HostCommands, Os, Shortcut, Standard, Target};

/// Height of the header bar.
pub(crate) const HEADER_HEIGHT: f32 = 46.0;
/// Height of the tool strip under the header bar.
pub(crate) const STRIP_HEIGHT: f32 = 36.0;
/// Width of the inspector.
pub(crate) const INSPECTOR_WIDTH: f32 = 272.0;
/// Height of the status bar.
pub(crate) const STATUS_HEIGHT: f32 = 28.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InspectorTab {
    /// The settings of the command that asked for them (formerly a modal form).
    Form,
    Find,
    Document,
}

/// The toolkit key and modifiers of a shared-table shortcut.
pub(crate) fn egui_shortcut(s: Shortcut) -> Option<(Modifiers, Key)> {
    use menus::Key as K;
    let key = match s.key {
        K::Char(c) => Key::from_name(&c.to_string())?,
        K::F(n) => Key::from_name(&format!("F{n}"))?,
        K::Plus => Key::Plus,
        K::Minus => Key::Minus,
        K::Comma => Key::Comma,
        K::Period => Key::Period,
        K::Question => Key::Questionmark,
        K::Escape => Key::Escape,
    };
    let mut m = Modifiers::NONE;
    if s.command {
        m = m | Modifiers::COMMAND;
    }
    if s.shift {
        m = m | Modifiers::SHIFT;
    }
    if s.alt {
        m = m | Modifiers::ALT;
    }
    Some((m, key))
}

/// Standard commands that work while a text field has the keyboard (they do not edit text).
fn window_command(s: Standard) -> bool {
    !matches!(s, Standard::Undo | Standard::Redo | Standard::Cut | Standard::Copy | Standard::Paste | Standard::SelectAll)
}

/// Standard commands of the start window.
fn start_command(s: Standard) -> bool {
    matches!(
        s,
        Standard::New
            | Standard::NewWindow
            | Standard::NewFromTemplate
            | Standard::Open
            | Standard::CloseWindow
            | Standard::Quit
            | Standard::Settings
            | Standard::KeyboardShortcuts
            | Standard::FullScreen
            | Standard::About
    )
}

impl Host {
    // ----- shared table ---------------------------------------------------------------

    fn find_command(&self, wanted: &[&str]) -> Option<u16> {
        self.app_commands().into_iter().find(|c| wanted.contains(&clean_source(&c.2).as_str())).map(|c| c.1)
    }

    /// What the host carries out next to the app's commands.
    pub(crate) fn host_commands(&self) -> HostCommands {
        HostCommands {
            templates: self.has_templates,
            print: self.pdf_print_command(),
            slide_show: self.find_command(&["Start Slide Show"]),
            scan: self.find_command(&["From Scanner..."]),
            ..Default::default()
        }
    }

    /// The header bar's main menu from the shared table.
    pub(crate) fn main_menu_entries(&self) -> Vec<Entry> {
        menus::main_menu(self.app.as_ref(), &self.host_commands())
    }

    /// The Insert entries of the header bar's Insert drop-down.
    pub(crate) fn insert_entries(&self) -> Vec<Entry> {
        menus::insert_entries(self.app.as_ref(), Os::Linux)
    }

    fn is_file_action(&self, id: u16) -> bool {
        self.app.file_actions().iter().any(|a| a.id == id)
    }

    pub(crate) fn target_enabled(&self, target: &Target) -> bool {
        match target {
            Target::App(id) if self.is_file_action(*id) => self.app.enabled(*id),
            Target::App(id) => self.available(*id) && self.command_enabled(*id),
            Target::Standard(s) => match s {
                Standard::Save => self.app.can_save(),
                Standard::SaveAs => self.app.can_save() || !self.save_choices().is_empty(),
                Standard::Undo => self.app.can_undo(),
                Standard::Redo => self.app.can_redo(),
                Standard::NewFromTemplate => self.has_templates,
                Standard::Find | Standard::Replace => self.app.supports_find_replace(),
                _ => true,
            },
        }
    }

    fn target_checked(&self, target: &Target) -> bool {
        match target {
            Target::App(id) => self.app.command_state(*id).checked,
            Target::Standard(Standard::ToggleSidebar) => self.show_sidebar,
            Target::Standard(Standard::ToggleToolStrip) => self.show_strip,
            Target::Standard(Standard::ToggleInspector) => self.inspector,
            Target::Standard(Standard::ToggleStatusBar) => self.show_status,
            Target::Standard(Standard::FullScreen) => self.fullscreen,
            _ => false,
        }
    }

    fn entry_title(&self, target: &Target, title: &str) -> String {
        match target {
            Target::Standard(Standard::About) => tr(title).replace("%@", self.app.name()),
            Target::Standard(_) => tr(title),
            Target::App(_) => clean(title),
        }
    }

    fn entry_icon(&self, target: &Target, title: &str) -> Option<Icon> {
        match target {
            Target::Standard(s) => match s {
                Standard::New | Standard::NewWindow => Some(Icon::NewFile),
                Standard::Open => Some(Icon::Folder),
                Standard::Save => Some(Icon::Download),
                Standard::Print => Some(Icon::Printer),
                Standard::Undo => Some(Icon::Undo),
                Standard::Redo => Some(Icon::Redo),
                Standard::Find | Standard::Replace => Some(Icon::Search),
                Standard::ZoomIn => Some(Icon::ZoomIn),
                Standard::ZoomOut => Some(Icon::ZoomOut),
                Standard::Settings => Some(Icon::Settings),
                Standard::KeyboardShortcuts => Some(Icon::Keyboard),
                Standard::About => Some(Icon::Info),
                Standard::CloseWindow => Some(Icon::Close),
                _ => None,
            },
            Target::App(id) if Some(*id) == self.pdf_print_command() => Some(Icon::Printer),
            Target::App(_) => icons::for_command(&title.replace('&', "")),
        }
    }

    /// Show `entries` in an open menu; returns what was chosen.
    /// A submenu row laid out like `menu_item`: the icon column (empty when there is no icon), the title and an
    /// outline chevron.
    fn submenu<'a>(&self, ui: &Ui, icon: Option<Icon>, title: &str) -> egui::containers::menu::SubMenuButton<'a> {
        let image = match icon {
            Some(icon) => self.icons.image(icon, 16.0),
            None => self.icons.image(Icon::Check, 16.0).tint(Color32::TRANSPARENT),
        };
        let button = egui::Button::new((image, title.to_string()))
            .image_tint_follows_text_color(true)
            .right_text(self.icons.image(Icon::ChevronRight, 12.0))
            .min_size(Vec2::new(ui.available_width().max(200.0), 30.0));
        egui::containers::menu::SubMenuButton::from_button(button)
    }

    pub(crate) fn menu_entries(&self, ui: &mut Ui, entries: &[Entry]) -> Option<Target> {
        let mut picked = None;
        for entry in entries {
            match entry {
                Entry::Separator => {
                    ui.separator();
                }
                Entry::Recent => {
                    let rows = start::pinned_rows(&self.recent, &self.pinned, "");
                    ui.add_enabled_ui(!rows.is_empty(), |ui| {
                        self.submenu(ui, Some(Icon::Folder), &tr("Open Recent")).ui(ui, |ui| {
                            for (row, _) in &rows {
                                let r = self.menu_item(ui, None, &row.name, None, row.exists(), false).on_hover_text(row.path.display().to_string());
                                if r.clicked() {
                                    picked = Some(Target::App(u16::MAX));
                                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("off42-open-recent"), row.path.clone()));
                                    ui.close();
                                }
                            }
                        });
                    });
                }
                Entry::Submenu { title, entries } => {
                    self.submenu(ui, None, &tr(title)).ui(ui, |ui| {
                        let scroll = entries.len() > 18;
                        if scroll {
                            egui::ScrollArea::vertical().max_height(ui.ctx().content_rect().height() - 160.0).show(ui, |ui| {
                                if let Some(t) = self.menu_entries(ui, entries) {
                                    picked = Some(t);
                                }
                            });
                        } else if let Some(t) = self.menu_entries(ui, entries) {
                            picked = Some(t);
                        }
                    });
                }
                Entry::Item { target, title, shortcut } => {
                    let enabled = self.target_enabled(target);
                    let label = self.entry_title(target, title);
                    let keys = shortcut.map(|s| s.label(Os::Linux));
                    let r = self.menu_item(ui, self.entry_icon(target, title), &label, keys.as_deref(), enabled, self.target_checked(target));
                    let r = match target {
                        Target::App(id) if !self.is_file_action(*id) && !self.available(*id) => r.on_disabled_hover_text(tr("Not available on Linux yet")),
                        _ => r,
                    };
                    if r.clicked() {
                        picked = Some(target.clone());
                        ui.close();
                    }
                }
            }
        }
        picked
    }

    /// Carry out a menu entry or shortcut.
    pub(crate) fn run_target(&mut self, ctx: &egui::Context, target: Target) {
        match target {
            Target::App(u16::MAX) => {
                if let Some(path) = ctx.data_mut(|d| d.remove_temp::<PathBuf>(egui::Id::unique("off42-open-recent"))) {
                    self.open_path(&path);
                }
            }
            Target::App(id) if self.is_file_action(id) => self.file_action(id),
            Target::App(id) => self.command(ctx, id),
            Target::Standard(s) => self.standard(ctx, s),
        }
    }

    pub(crate) fn standard(&mut self, ctx: &egui::Context, s: Standard) {
        match s {
            Standard::New => self.new_document(),
            Standard::NewWindow => self.new_window(),
            Standard::NewFromTemplate => {
                if self.has_templates {
                    self.templates_window = true;
                    self.template_choice = None;
                }
            }
            Standard::Open => self.choose_open(),
            Standard::OpenRecent => {}
            Standard::CloseWindow => self.request_document_action(DocumentAction::Close),
            // Ctrl+Q: every window of this app closes, each asking about its own unsaved changes.
            Standard::Quit => {
                if self.spawn_windows {
                    crate::quit_signal::send(self.app.name());
                }
                self.request_document_action(DocumentAction::Close);
            }
            Standard::Save => self.save(),
            Standard::SaveAs => {
                let ext = self.default_save_extension();
                self.choose_save(ext);
            }
            Standard::RevertToSaved | Standard::PageSetup | Standard::Properties => {}
            Standard::Print => {
                if let Some(id) = self.pdf_print_command() {
                    self.command(ctx, id);
                }
            }
            Standard::Undo => self.command(ctx, UNDO),
            Standard::Redo => self.command(ctx, REDO),
            Standard::Cut => ctx.send_viewport_cmd(egui::ViewportCommand::RequestCut),
            Standard::Copy => ctx.send_viewport_cmd(egui::ViewportCommand::RequestCopy),
            Standard::Paste => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
            Standard::SelectAll => ctx.input_mut(|i| {
                i.events.push(egui::Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND })
            }),
            Standard::Find | Standard::Replace => {
                if self.app.supports_find_replace() {
                    self.inspector = true;
                    self.inspector_tab = InspectorTab::Find;
                    ctx.memory_mut(|m| m.request_focus(egui::Id::unique("off42-find-field")));
                }
            }
            Standard::ToggleSidebar => self.show_sidebar = !self.show_sidebar,
            Standard::ToggleToolStrip => self.show_strip = !self.show_strip,
            Standard::ToggleInspector => self.inspector = !self.inspector,
            Standard::ToggleStatusBar => self.show_status = !self.show_status,
            Standard::ZoomIn => self.step_zoom(1),
            Standard::ZoomOut => self.step_zoom(-1),
            Standard::ActualSize => self.zoom = Some(1.0),
            Standard::FullScreen => {
                self.fullscreen = !self.fullscreen;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
            }
            Standard::Settings => self.settings_window = true,
            Standard::KeyboardShortcuts => self.keys_window = true,
            Standard::About => self.about = true,
            Standard::SlideShow | Standard::Scan => {}
        }
    }

    /// GNOME's Ctrl+N: a new window with a new document; this window stays as it is. Headless windows (tests) and
    /// an untouched start window create the document in place.
    fn new_window(&mut self) {
        let untouched = self.home || (self.path.is_none() && !self.app.dirty() && !self.text_edited);
        if !self.spawn_windows || untouched {
            self.new_document();
            return;
        }
        match std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--new").spawn()) {
            Ok(_) => {}
            Err(error) => self.report(Err(error.to_string()), String::new()),
        }
    }

    /// Run the shortcuts of the shared table. Window commands work while typing; editing ones and the app's keys
    /// wait until no text field has the keyboard (Ctrl+digit view keys excepted).
    pub(crate) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.memory(|m| m.focused().is_some()) && ctx.egui_wants_keyboard_input();
        let mut keys: Vec<(Shortcut, Target)> = menus::shortcuts(&self.main_menu_entries());
        keys.push((Standard::Undo.shortcut(Os::Linux).unwrap(), Target::Standard(Standard::Undo)));
        keys.push((Standard::Redo.shortcut(Os::Linux).unwrap(), Target::Standard(Standard::Redo)));
        // Windows' Ctrl+Y redo is common on Linux too.
        keys.push((Standard::Redo.shortcut(Os::Windows).unwrap(), Target::Standard(Standard::Redo)));
        keys.push((Standard::Find.shortcut(Os::Linux).unwrap(), Target::Standard(Standard::Find)));
        for s in [Standard::ToggleSidebar, Standard::ToggleInspector, Standard::FullScreen, Standard::ZoomIn, Standard::ZoomOut, Standard::ActualSize] {
            if let Some(k) = s.shortcut(Os::Linux) {
                keys.push((k, Target::Standard(s)));
            }
        }
        // Shortcuts with more modifiers first, so Ctrl+Shift+S is not taken for Ctrl+S.
        keys.sort_by_key(|(s, _)| std::cmp::Reverse(s.command as u8 + s.shift as u8 + s.alt as u8));
        let mut seen = std::collections::HashSet::new();
        for (shortcut, target) in keys {
            if !seen.insert(shortcut) {
                continue;
            }
            let allowed = match &target {
                Target::Standard(s) if self.home => start_command(*s),
                Target::Standard(s) => !typing || window_command(*s),
                Target::App(_) if self.home => false,
                Target::App(_) => !typing || (shortcut.command && matches!(shortcut.key, menus::Key::Char(c) if c.is_ascii_digit())) || matches!(shortcut.key, menus::Key::F(_)),
            };
            if !allowed || !self.target_enabled(&target) {
                continue;
            }
            let Some((m, k)) = egui_shortcut(shortcut) else { continue };
            if ctx.input_mut(|i| i.consume_key(m, k)) {
                self.run_target(ctx, target);
                return;
            }
        }
    }

    // ----- header bar -----------------------------------------------------------------

    /// The file name as the header bar and window title show it.
    pub(crate) fn file_title(&self) -> String {
        self.path.as_deref().map(display_name).unwrap_or_else(|| tr("Untitled"))
    }

    pub(crate) fn modified(&self) -> bool {
        self.app.dirty() || self.text_edited || self.document_body.modified() || self.markup_body.modified()
    }

    /// Whether the window has a left sidebar to show or hide.
    pub(crate) fn has_sidebar(&self) -> bool {
        match self.kind() {
            Kind::Slides => true,
            Kind::Text if self.app.name() == "PDF42" => !self.app.items().is_empty(),
            Kind::Text | Kind::Image => self.app.list_visible(),
            _ => false,
        }
    }

    fn header_icon(&self, ui: &mut Ui, icon: Icon, label: &str, enabled: bool, checked: bool, p: &Palette) -> Response {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(32.0), if enabled { Sense::click() } else { Sense::hover() });
        let label = label.to_string();
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::Button, enabled, &label);
            info.selected = checked.then_some(true);
            info
        });
        let fill = if checked {
            p.pressed
        } else if enabled && response.hovered() {
            p.hover
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, 6.0, fill);
        let color = if enabled { p.icon } else { p.icon.gamma_multiply(0.38) };
        self.icons.paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(18.0)), icon, color);
        response.on_hover_text(label)
    }

    pub(crate) fn header_bar(&mut self, root: &mut Ui, ctx: &egui::Context, p: &Palette) {
        let fill = p.chrome;
        let mut picked: Option<Target> = None;
        let title = self.file_title();
        let modified = self.modified();
        let insert = self.insert_entries();
        let main_menu = self.main_menu_entries();
        let primary = self.app.toolbar_primary().zip(self.toolbar_primary_title());
        let panel = egui::Panel::top("header")
            .exact_size(HEADER_HEIGHT)
            .show_separator_line(false)
            .frame(Frame::new().fill(fill).inner_margin(Margin::symmetric(8, 0)))
            .show(root, |ui| {
                let bar = ui.max_rect();
                ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.line));
                // The empty bar moves the window; a double click maximizes it (client-side decorations).
                let drag = ui.interact(bar, ui.scope_id().with("header-drag"), Sense::click_and_drag());
                if self.csd {
                    if drag.drag_started_by(egui::PointerButton::Primary) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if drag.double_clicked() {
                        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                    }
                }
                let mut left_end = bar.left();
                let mut right_start = bar.right();
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    theme::flat(ui);
                    if self.has_sidebar() {
                        let label = tr("Show Sidebar");
                        if self.header_icon(ui, Icon::Sidebar, &label, true, self.show_sidebar, p).clicked() {
                            picked = Some(Target::Standard(Standard::ToggleSidebar));
                        }
                    }
                    if !insert.is_empty() {
                        let button = egui::Button::new((self.icons.image(Icon::Plus, 16.0).tint(p.icon), RichText::new(tr("Insert")).font(theme::semibold(13.5)).color(p.text), self.icons.image(Icon::ChevronDown, 12.0).tint(p.muted)))
                            .fill(p.text.gamma_multiply(0.045))
                            .stroke(Stroke::new(1.0, p.text.gamma_multiply(0.08)))
                            .corner_radius(theme::RADIUS_CHIP)
                            .min_size(Vec2::new(0.0, 32.0));
                        let menu = egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
                            if let Some(t) = self.menu_entries(ui, &insert) {
                                picked = Some(t);
                            }
                        });
                        let label = tr("Insert");
                        menu.0.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
                    }
                    if let Some((id, title)) = &primary {
                        let enabled = self.command_enabled(*id);
                        // An action button: a capsule on the app's soft tint (Show, Print).
                        let (soft, on) = theme::pill(&self.info, p);
                        let button = egui::Button::new(RichText::new(title).font(theme::semibold(13.5)).color(on))
                            .fill(soft)
                            .corner_radius(theme::capsule(32.0))
                            .min_size(Vec2::new(0.0, 32.0));
                        let response = ui.add_enabled(enabled, button);
                        let label = title.clone();
                        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &label));
                        if response.clicked() {
                            picked = Some(Target::App(*id));
                        }
                    }
                    if self.header_icon(ui, Icon::Undo, &tr("Undo"), self.app.can_undo(), false, p).clicked() {
                        picked = Some(Target::Standard(Standard::Undo));
                    }
                    if self.header_icon(ui, Icon::Redo, &tr("Redo"), self.app.can_redo(), false, p).clicked() {
                        picked = Some(Target::Standard(Standard::Redo));
                    }
                    left_end = ui.cursor().left();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if self.csd {
                            let (rect, close) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
                            let label = tr("Close Window");
                            close.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
                            ui.painter().circle_filled(rect.center(), 12.0, if close.hovered() { p.pressed } else { p.hover });
                            self.icons.paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(14.0)), Icon::Close, p.icon);
                            if close.on_hover_text(&label).clicked() {
                                picked = Some(Target::Standard(Standard::CloseWindow));
                            }
                            ui.add_space(6.0);
                        }
                        let label = format!("{} ({})", tr("Inspector"), Standard::ToggleInspector.shortcut(Os::Linux).unwrap().label(Os::Linux));
                        if self.header_icon(ui, Icon::Inspector, &label, true, self.inspector, p).clicked() {
                            picked = Some(Target::Standard(Standard::ToggleInspector));
                        }
                        let button = egui::Button::image(self.icons.image(Icon::Menu, 18.0).tint(p.icon)).corner_radius(theme::RADIUS_TOOL).min_size(Vec2::splat(32.0));
                        let menu = egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
                            ui.set_min_width(280.0);
                            if let Some(t) = self.menu_entries(ui, &main_menu) {
                                picked = Some(t);
                            }
                        });
                        let label = tr("Main menu");
                        menu.0.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
                        if self.app.supports_find_replace() {
                            self.header_search(ui, p);
                        }
                        right_start = ui.cursor().right();
                    });
                });
                // The file name and its state, centred in the window and kept clear of the buttons.
                let name_galley = ui.painter().layout_no_wrap(title.clone(), theme::semibold(14.5), p.text);
                let state = tr("Modified");
                let room = (right_start - left_end - 24.0).max(40.0);
                let center = bar.center().x.clamp(left_end + room.min(name_galley.size().x) / 2.0 + 12.0, (right_start - room.min(name_galley.size().x) / 2.0 - 12.0).max(left_end + 12.0));
                let y = if modified { bar.center().y - 8.0 } else { bar.center().y };
                let clip = Rect::from_x_y_ranges(left_end + 8.0..=right_start - 8.0, bar.y_range());
                let painter = ui.painter_at(clip);
                let name_rect = Rect::from_center_size(Pos2::new(center, y), name_galley.size());
                painter.galley(name_rect.min, name_galley, p.text);
                Self::landmark(ui, name_rect, Role::Label, &title);
                if modified {
                    let galley = ui.painter().layout_no_wrap(state.clone(), FontId::proportional(12.0), p.muted);
                    let rect = Rect::from_center_size(Pos2::new(center, bar.center().y + 10.0), galley.size());
                    painter.galley(rect.min, galley, p.muted);
                    Self::landmark(ui, rect, Role::Label, &state);
                }
                if let Some(path) = &self.path {
                    let _ = ui.interact(name_rect, ui.scope_id().with("title-tip"), Sense::hover()).on_hover_text(path.display().to_string());
                }
            });
        Self::landmark(root, panel.response.rect, Role::Banner, "Title bar");
        if let Some(target) = picked {
            self.run_target(ctx, target);
        }
    }

    /// The header bar's search field (apps with Find & Replace): Enter opens Find & Replace in the inspector.
    fn header_search(&mut self, ui: &mut Ui, p: &Palette) {
        let hint = tr("Search");
        // Search fields are capsules on the field colour.
        let frame = Frame::new().fill(p.field).corner_radius(theme::capsule(30.0)).inner_margin(Margin::symmetric(12, 3));
        let inner = frame.show(ui, |ui| {
            // One 24-point row, the icon, the text and its hint all centred on it (the hint used to sit high: the
            // field kept its own top margin and the row aligned to the top).
            ui.allocate_ui_with_layout(Vec2::new(170.0, 24.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_size(Vec2::new(170.0, 24.0));
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add(self.icons.image(Icon::Search, 15.0).tint(p.muted));
                ui.add(
                    egui::TextEdit::singleline(&mut self.find)
                        .id(egui::Id::unique("off42-header-search"))
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .vertical_align(Align::Center)
                        .min_size(Vec2::new(0.0, 24.0))
                        .hint_text(hint.clone())
                        .desired_width(f32::INFINITY),
                )
            })
            .inner
        });
        let field = inner.inner;
        field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, &hint));
        if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.inspector = true;
            self.inspector_tab = InspectorTab::Find;
        }
    }

    // ----- tool strip -----------------------------------------------------------------

    /// The tool strip's commands: the app's tools, without Undo/Redo (header bar), Insert (its menu) and the
    /// primary action.
    pub(crate) fn strip_commands(&self) -> Vec<(u16, String, Icon, bool)> {
        let inserted: Vec<u16> = self
            .insert_entries()
            .iter()
            .filter_map(|e| match e {
                Entry::Item { target: Target::App(id), .. } => Some(*id),
                _ => None,
            })
            .collect();
        let primary = self.app.toolbar_primary();
        self.toolbar_commands().into_iter().filter(|c| !inserted.contains(&c.0) && Some(c.0) != primary).collect()
    }

    pub(crate) fn tool_strip(&mut self, root: &mut Ui, ctx: &egui::Context, p: &Palette) {
        let commands = self.strip_commands();
        let caption = self.app.toolbar_caption().filter(|c| !c.trim().is_empty());
        if commands.is_empty() && caption.is_none() {
            return;
        }
        let mut picked = None;
        let panel = egui::Panel::top("strip")
            .exact_size(STRIP_HEIGHT)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.toolbar).inner_margin(Margin::symmetric(12, 0)))
            .show(root, |ui| {
                let r = ui.max_rect();
                ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, p.line));
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    theme::flat(ui);
                    let trailing = caption.as_ref().map_or(0.0, |c| (c.chars().count() as f32 * 7.0 + 16.0).min(260.0));
                    let mut width_left = ui.available_width() - 40.0 - trailing;
                    let mut overflow = Vec::new();
                    // The tools that fit, split into the app's groups; each group is drawn as one rounded tool group.
                    let mut groups: Vec<Vec<(u16, String, Icon)>> = Vec::new();
                    for (i, (id, title, icon, new_group)) in commands.iter().enumerate() {
                        let starts = i == 0 || *new_group;
                        let w = 32.0 + if starts { 14.0 } else { 0.0 };
                        if w > width_left || !overflow.is_empty() {
                            overflow.push((*id, title.clone(), *icon));
                            continue;
                        }
                        width_left -= w;
                        if starts || groups.is_empty() {
                            groups.push(Vec::new());
                        }
                        groups.last_mut().expect("a tool group").push((*id, title.clone(), *icon));
                    }
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for group in &groups {
                        theme::tool_group(p).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                for (id, title, icon) in group {
                                    let enabled = self.command_enabled(*id);
                                    let checked = self.app.command_state(*id).checked;
                                    let response = self.icon_button(ui, *icon, title, enabled, checked, p);
                                    match self.app.toolbar_menu(*id).filter(|_| enabled) {
                                        Some(menu) => {
                                            let mut chosen = None;
                                            egui::Popup::menu(&response).show(|ui| chosen = self.toolbar_menu_items(ui, &menu));
                                            if let Some(command) = chosen {
                                                picked = Some(command);
                                            }
                                        }
                                        None if response.clicked() => picked = Some(*id),
                                        None => {}
                                    }
                                }
                            });
                        });
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(caption) = &caption {
                            let text = if caption.chars().count() > 36 { format!("{}…", caption.chars().take(35).collect::<String>()) } else { caption.clone() };
                            let response = ui.add(egui::Label::new(RichText::new(text).size(12.5).color(p.muted)).truncate());
                            let label = caption.clone();
                            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
                            ui.add_space(4.0);
                        }
                        if overflow.is_empty() {
                            return;
                        }
                        let more = egui::containers::menu::MenuButton::from_button(egui::Button::image(self.icons.image(Icon::More, 18.0).tint(p.icon)).corner_radius(theme::RADIUS_TOOL).min_size(Vec2::new(30.0, 28.0))).ui(ui, |ui| {
                            for (id, title, icon) in &overflow {
                                match self.app.toolbar_menu(*id).filter(|_| self.command_enabled(*id)) {
                                    Some(menu) => {
                                        ui.menu_button(title, |ui| {
                                            if let Some(command) = self.toolbar_menu_items(ui, &menu) {
                                                picked = Some(command);
                                            }
                                        });
                                    }
                                    None => {
                                        if self.menu_item(ui, Some(*icon), title, None, self.command_enabled(*id), self.app.command_state(*id).checked).clicked() {
                                            picked = Some(*id);
                                            ui.close();
                                        }
                                    }
                                }
                            }
                        });
                        more.0.widget_info(|| WidgetInfo::labeled(Role::Button, true, "More tools"));
                        more.0.on_hover_text(tr("More"));
                    });
                });
            });
        Self::landmark(root, panel.response.rect, Role::Toolbar, "Toolbar");
        if let Some(id) = picked {
            self.command(ctx, id);
        }
    }

    // ----- status bar -----------------------------------------------------------------

    /// Left side of the status bar: the app's readable status fields and the file state.
    pub(crate) fn status_fields(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if let Some(summary) = self.status_summary() {
            out.push(summary);
        }
        if self.modified() {
            out.push(tr("Modified"));
        } else if self.path.is_none() {
            out.push(tr("Not saved yet"));
        }
        out
    }

    pub(crate) fn status_bar(&mut self, root: &mut Ui, ctx: &egui::Context, kind: Kind, p: &Palette) {
        let switch = self.app.view_switch();
        let fields = self.status_fields();
        let badge = if self.home { None } else { self.app.status_badge() };
        let buttons: Vec<(u16, Icon, String, bool)> = switch
            .iter()
            .flat_map(|(views, selected)| views.iter().enumerate().map(move |(i, (id, title))| (*id, title, i == *selected)))
            .map(|(id, title, on)| {
                let (icon, label) = self.view_button(id, title);
                (id, icon, label, on)
            })
            .collect();
        let mut chosen = None;
        let mut badge_clicked = false;
        let panel = egui::Panel::bottom("status")
            .exact_size(STATUS_HEIGHT)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.chrome).inner_margin(Margin { left: 14, right: 10, top: 0, bottom: 0 }))
            .show(root, |ui| {
                let r = ui.max_rect();
                ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.line));
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let right = 190.0 + buttons.len() as f32 * 30.0;
                    let badge_width = badge.as_ref().map_or(0.0, |b| Self::status_badge_width(ui, b));
                    if !fields.is_empty() {
                        let text = fields.join(" · ");
                        let width = (ui.available_width() - right - badge_width).max(40.0);
                        let label = ui.scope(|ui| {
                            ui.set_max_width(width);
                            ui.add(egui::Label::new(RichText::new(&text).size(12.0).color(p.muted)).truncate())
                        });
                        Self::landmark(ui, label.inner.rect, Role::Status, "Document status");
                    }
                    if let Some(badge) = &badge {
                        ui.add_space(8.0);
                        if self.status_badge_ui(ui, ctx, badge, p) {
                            badge_clicked = true;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        self.zoom_control(ui, kind, p);
                        if !buttons.is_empty() {
                            ui.add_space(8.0);
                            let group = ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                theme::flat(ui);
                                for (id, icon, label, on) in buttons.iter().rev() {
                                    if self.icon_button(ui, *icon, label, true, *on, p).clicked() && !on {
                                        chosen = Some(*id);
                                    }
                                }
                            });
                            Self::landmark(ui, group.response.rect, Role::RadioGroup, "View");
                        }
                    });
                });
            });
        Self::landmark(root, panel.response.rect, Role::Footer, "Status bar");
        if let Some(id) = chosen {
            self.command(ctx, id);
        }
        if badge_clicked {
            self.status_badge_clicked(badge.and_then(|b| b.reveals));
            ctx.request_repaint();
        }
    }

    /// The app's status badge was clicked: tell the app, then open the inspector's Document tab at the section the
    /// badge names.
    pub(crate) fn status_badge_clicked(&mut self, reveals: Option<&'static str>) {
        self.app.status_badge_clicked();
        if let Some(id) = reveals {
            self.inspector = true;
            self.inspector_tab = InspectorTab::Document;
            self.reveal_section = Some(id);
        }
    }

    fn badge_color(&self, tint: suite42_app::BadgeTint, p: &Palette) -> Color32 {
        match tint {
            suite42_app::BadgeTint::Accent => self.info.accent,
            suite42_app::BadgeTint::Neutral => p.muted,
            suite42_app::BadgeTint::Danger => p.error,
        }
    }

    const BADGE_ICON: f32 = 14.0;

    fn status_badge_width(ui: &Ui, badge: &suite42_app::StatusBadge) -> f32 {
        let text = ui.painter().layout_no_wrap(badge.text.clone(), FontId::proportional(12.0), Color32::WHITE).size().x;
        let icons = [!badge.icon.is_empty(), badge.trailing.is_some()].iter().filter(|b| **b).count() as f32;
        text + icons * (Self::BADGE_ICON + 4.0) + 16.0
    }

    /// The badge: a rounded pill tinted like its text, with the icon before and the trailing mark after the text.
    /// Returns true when clicked.
    fn status_badge_ui(&mut self, ui: &mut Ui, ctx: &egui::Context, badge: &suite42_app::StatusBadge, p: &Palette) -> bool {
        let color = self.badge_color(badge.tint, p);
        let width = Self::status_badge_width(ui, badge).min(ui.available_width().max(0.0));
        let sense = if badge.reveals.is_some() { Sense::click() } else { Sense::hover() };
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 20.0), sense);
        let fill = match badge.tint {
            suite42_app::BadgeTint::Neutral => p.text.gamma_multiply(if response.hovered() { 0.12 } else { 0.07 }),
            _ => color.gamma_multiply(if response.hovered() { 0.24 } else { 0.16 }),
        };
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, f32::from(theme::RADIUS_CHIP), fill);
        let mut x = rect.left() + 8.0;
        if !badge.icon.is_empty() {
            let icon = Rect::from_min_size(Pos2::new(x, rect.center().y - Self::BADGE_ICON / 2.0), Vec2::splat(Self::BADGE_ICON));
            self.icons.paint_named(ctx, &painter, icon, badge.icon, color);
            x += Self::BADGE_ICON + 4.0;
        }
        let trailing = badge.trailing.map_or(0.0, |_| Self::BADGE_ICON + 4.0);
        let text_rect = Rect::from_min_max(Pos2::new(x, rect.top()), Pos2::new(rect.right() - 8.0 - trailing, rect.bottom()));
        let galley = painter.layout(badge.text.clone(), FontId::proportional(12.0), color, f32::INFINITY);
        let text_width = galley.size().x;
        ui.painter_at(text_rect).galley(Pos2::new(x, rect.center().y - galley.size().y / 2.0), galley, color);
        if let Some((name, tint)) = badge.trailing {
            let left = (x + text_width + 4.0).min(rect.right() - 8.0 - Self::BADGE_ICON);
            let icon = Rect::from_min_size(Pos2::new(left, rect.center().y - Self::BADGE_ICON / 2.0), Vec2::splat(Self::BADGE_ICON));
            let tint = self.badge_color(tint, p);
            self.icons.paint_named(ctx, &painter, icon, name, tint);
            if !badge.trailing_text.is_empty() {
                let mark = ui.interact(icon, ui.scope_id().with("status-badge-mark"), Sense::hover());
                mark.on_hover_text(&badge.trailing_text);
            }
        }
        let label = badge.plain_text();
        let tooltip = badge.tooltip.clone();
        let role = if badge.reveals.is_some() { Role::Button } else { Role::Label };
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(role, true, &label);
            if !tooltip.is_empty() {
                info.hint_text = Some(tooltip.clone());
            }
            info
        });
        let response = if badge.tooltip.is_empty() { response } else { response.on_hover_text(&badge.tooltip) };
        if badge.reveals.is_some() {
            response.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        response.clicked()
    }

    /// − slider + and the percentage; clicking the percentage fits the page (or returns to 100 %).
    fn zoom_control(&mut self, ui: &mut Ui, kind: Kind, p: &Palette) {
        theme::flat(ui);
        let fit = matches!(kind, Kind::Image | Kind::Slides | Kind::Canvas);
        let label = match self.zoom {
            None => tr("Fit"),
            Some(z) => format!("{} %", (z * 100.0).round()),
        };
        let percent = ui.add(egui::Button::new(RichText::new(&label).size(12.0).color(p.icon)).min_size(Vec2::new(50.0, 22.0)));
        let z = self.zoom;
        percent.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Zoom {}", z.map_or("fit".into(), |z| format!("{}%", (z * 100.0).round())))));
        if percent.on_hover_text(tr(if fit { "Fit" } else { "Actual Size" })).clicked() {
            self.zoom = if fit && self.zoom.is_some() { None } else { Some(1.0) };
        }
        if self.icon_button(ui, Icon::Plus, &tr("Zoom In"), true, false, p).clicked() {
            self.step_zoom(1);
        }
        // A thin track with a round knob on a logarithmic 25–400 % scale (drawn here: the flat toolbar style
        // hides egui's own slider rail).
        let (lo, hi) = ((0.25f32).ln(), (4.0f32).ln());
        let value = self.zoom.unwrap_or(1.0).clamp(0.25, 4.0).ln();
        let (rect, slider) = ui.allocate_exact_size(Vec2::new(90.0, 18.0), Sense::click_and_drag());
        let track = rect.shrink2(Vec2::new(6.0, 0.0));
        if let Some(pos) = slider.interact_pointer_pos().filter(|_| slider.dragged() || slider.clicked()) {
            let t = ((pos.x - track.left()) / track.width()).clamp(0.0, 1.0);
            self.zoom = Some(((lo + t * (hi - lo)).exp() * 100.0).round() / 100.0);
        }
        let t = (value - lo) / (hi - lo);
        let knob = Pos2::new(track.left() + t * track.width(), rect.center().y);
        let painter = ui.painter();
        painter.hline(track.x_range(), rect.center().y, Stroke::new(2.0, p.line));
        painter.hline(track.left()..=knob.x, rect.center().y, Stroke::new(2.0, self.info.accent));
        painter.circle(knob, 6.0, if p.dark { p.toolbar } else { Color32::WHITE }, Stroke::new(1.0, p.separator));
        let percent = (self.zoom.unwrap_or(1.0) * 100.0).round();
        slider.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::Slider, true, "Zoom");
            info.value = Some(percent as f64);
            info
        });
        if self.icon_button(ui, Icon::Minus, &tr("Zoom Out"), true, false, p).clicked() {
            self.step_zoom(-1);
        }
    }

    // ----- inspector ------------------------------------------------------------------

    pub(crate) fn inspector_tabs(&self) -> Vec<(InspectorTab, String)> {
        let mut tabs = Vec::new();
        if let Some(form) = &self.input {
            tabs.push((InspectorTab::Form, form.title.trim_end_matches(['…', '.']).to_string()));
        }
        if self.app.supports_find_replace() {
            tabs.push((InspectorTab::Find, tr("Find")));
        }
        tabs.push((InspectorTab::Document, tr("Document")));
        tabs
    }

    pub(crate) fn inspector_ui(&mut self, root: &mut Ui, ctx: &egui::Context, p: &Palette) {
        let tabs = self.inspector_tabs();
        if !tabs.iter().any(|t| t.0 == self.inspector_tab) {
            self.inspector_tab = tabs[0].0;
        }
        let panel = egui::Panel::right("inspector")
            .exact_size(INSPECTOR_WIDTH)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.side).inner_margin(Margin { left: 16, right: 16, top: 0, bottom: 12 }))
            .show(root, |ui| {
                let r = ui.max_rect().expand2(Vec2::new(16.0, 0.0));
                ui.painter().vline(r.left(), r.y_range(), Stroke::new(1.0, p.line));
                // Section switches are underline tabs: the selected label in the accent with a 3 px bar beneath,
                // a 1 px divider under the row.
                let accent = theme::accent_text(&self.info, p);
                let row_top = ui.cursor().top();
                ui.painter().hline(r.x_range(), row_top + 38.0 - 0.5, Stroke::new(1.0, p.line));
                let seg = ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (tab, title) in &tabs {
                        let on = *tab == self.inspector_tab;
                        let font = FontId::proportional(13.0);
                        let galley = ui.painter().layout_no_wrap(title.clone(), font.clone(), p.text);
                        let w = (galley.size().x + 24.0).min(ui.available_width().max(24.0));
                        let (rect, response) = ui.allocate_exact_size(Vec2::new(w, 38.0), Sense::click());
                        let color = if on { accent } else if response.hovered() { p.text } else { p.muted };
                        ui.painter_at(rect).text(rect.center() - Vec2::new(0.0, 1.0), Align2::CENTER_CENTER, title, font, color);
                        if on {
                            theme::underline(ui.painter(), rect.shrink2(Vec2::new(4.0, 0.0)), accent);
                        }
                        let label = title.clone();
                        response.widget_info(|| {
                            let mut info = WidgetInfo::labeled(Role::Tab, true, &label);
                            info.selected = Some(on);
                            info
                        });
                        if response.clicked() {
                            self.inspector_tab = *tab;
                        }
                    }
                });
                Self::landmark(ui, seg.response.rect, Role::TabList, "Inspector tabs");
                ui.add_space(14.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.inspector_tab {
                    InspectorTab::Form => self.form_ui(ui, ctx, p),
                    InspectorTab::Find => self.find_ui(ui, p),
                    InspectorTab::Document => self.document_info_ui(ui, p),
                });
            });
        Self::landmark(root, panel.response.rect, Role::Pane, "Inspector");
    }

    fn section(ui: &mut Ui, title: &str, p: &Palette) {
        ui.label(RichText::new(title).font(theme::semibold(13.5)).color(p.text));
        ui.add_space(6.0);
    }

    /// A command's settings, formerly a modal form: the fields, an inline error and the command's own button
    /// (Enter runs it). The panel is not modal, the result is one undo step, and nothing asks for OK.
    /// Apply a property form's current values when they changed: the previous live change is undone first, so the
    /// whole edit stays one Undo step. A rejected value shows its error and puts the last good values back.
    pub(crate) fn apply_live(&mut self, form: &mut crate::ui::InputForm) {
        let values: Vec<String> = form.fields.iter().map(|(_, v)| v.clone()).collect();
        let Some(initial) = &form.initial else {
            form.initial = Some(values);
            return;
        };
        let unchanged = match &form.applied {
            Some(applied) => *applied == values,
            None => *initial == values,
        };
        if unchanged || !self.commit_text() {
            return;
        }
        if form.applied.is_some() {
            let _ = self.app.action(crate::UNDO);
        }
        match self.app.input_action(form.id, &values) {
            Ok(()) => {
                form.applied = Some(values);
                self.form_error = None;
            }
            Err(error) => {
                self.form_error = Some(error);
                if let Some(last) = form.applied.clone() {
                    if self.app.input_action(form.id, &last).is_err() {
                        form.applied = None;
                    }
                }
            }
        }
        self.reload();
    }

    fn form_ui(&mut self, ui: &mut Ui, _ctx: &egui::Context, p: &Palette) {
        let Some(mut form) = self.input.take() else { return };
        Self::section(ui, &form.title, p);
        let mut run = false;
        let mut close = false;
        for (i, (label, value)) in form.fields.iter_mut().enumerate() {
            let caption = ui.label(RichText::new(tr(label)).size(12.5).color(p.muted));
            if let Some((_, choices)) = form.choices.iter().find(|(f, _)| *f == i) {
                egui::ComboBox::from_id_salt(("inspector-choice", form.id, i)).selected_text(tr(value)).width(ui.available_width()).show_ui(ui, |ui| {
                    for choice in choices {
                        ui.selectable_value(value, choice.clone(), tr(choice));
                    }
                });
            } else if form.multiline.contains(&i) {
                ui.add(egui::TextEdit::multiline(value).desired_width(f32::INFINITY).desired_rows(5)).labelled_by(caption.id);
            } else {
                let field = ui.add(egui::TextEdit::singleline(value).password(form.password && i == 0).desired_width(f32::INFINITY)).labelled_by(caption.id);
                if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    run = true;
                }
                if i == 0 && self.form_focus {
                    field.request_focus();
                    self.form_focus = false;
                }
            }
            ui.add_space(8.0);
        }
        if form.live {
            run = false;
            self.apply_live(&mut form);
        }
        if let Some(error) = &self.form_error {
            ui.label(RichText::new(error).size(12.5).color(p.error));
            ui.add_space(6.0);
        }
        ui.add_space(4.0);
        let action = form.title.trim_end_matches(['…', '.']).to_string();
        ui.horizontal(|ui| {
            if form.live {
                // Properties are already applied; Done only closes the form.
                if ui.add(egui::Button::new(RichText::new(tr("Done")).color(Color32::WHITE)).fill(self.info.accent).corner_radius(theme::capsule(30.0)).min_size(Vec2::new(0.0, 30.0))).clicked() {
                    close = true;
                }
                return;
            }
            let max_action = (ui.available_width() - 76.0).max(80.0);
            let button = egui::Button::new(RichText::new(&action).color(Color32::WHITE))
                .truncate()
                .fill(self.info.accent)
                .corner_radius(theme::capsule(30.0))
                .min_size(Vec2::new(0.0, 30.0));
            let response = ui.add_sized(Vec2::new(max_action.min(ui.available_width()), 30.0), button);
            let label = action.clone();
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
            if response.clicked() {
                run = true;
            }
            let done = ui.add(egui::Button::new(tr("Close")).corner_radius(theme::capsule(30.0)).min_size(Vec2::new(0.0, 30.0)));
            if done.clicked() {
                close = true;
            }
        });
        ui.add_space(10.0);
        ui.label(RichText::new(tr("Changes apply to the document; Ctrl+Z undoes them.")).size(11.5).color(p.muted));
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            close = true;
        }
        if close {
            self.form_error = None;
            return;
        }
        if run {
            if !self.commit_text() {
                self.input = Some(form);
                return;
            }
            let values: Vec<String> = form.fields.iter().map(|(_, v)| v.clone()).collect();
            if form.file_action {
                self.form_error = None;
                match form.path.clone() {
                    // Save As already chose the file (system chooser): run the converted format with these settings.
                    Some(path) => {
                        let result = self.app.file_action_with_input(form.id, &path, &values);
                        match result {
                            Ok(()) => self.report(Ok(()), format!("{} {}", tr("Saved"), crate::ui::display_name(&path))),
                            Err(error) => {
                                self.form_error = Some(error);
                                self.input = Some(form);
                            }
                        }
                    }
                    None => self.choose_file_action(form.id, Some(values)),
                }
                return;
            }
            match self.app.input_action(form.id, &values) {
                Ok(()) => {
                    self.form_error = None;
                    self.notify(tr("Done"));
                    self.reload();
                    self.inspector_tab = InspectorTab::Document;
                    return;
                }
                Err(error) => {
                    self.form_error = Some(error);
                    self.refresh();
                }
            }
        }
        self.input = Some(form);
    }

    fn find_ui(&mut self, ui: &mut Ui, p: &Palette) {
        Self::section(ui, &tr("Find & Replace"), p);
        let find_label = ui.label(RichText::new(tr("Find")).size(12.5).color(p.muted));
        ui.add(egui::TextEdit::singleline(&mut self.find).id(egui::Id::unique("off42-find-field")).desired_width(f32::INFINITY)).labelled_by(find_label.id);
        ui.add_space(6.0);
        let replace_label = ui.label(RichText::new(tr("Replace with")).size(12.5).color(p.muted));
        ui.add(egui::TextEdit::singleline(&mut self.replace).desired_width(f32::INFINITY)).labelled_by(replace_label.id);
        ui.add_space(8.0);
        let count = if self.find.is_empty() { 0 } else { self.app.text().to_lowercase().matches(&self.find.to_lowercase()).count() };
        if !self.find.is_empty() {
            let found = if count == 0 { tr("Nothing found") } else { tr("%d found").replace("%d", &count.to_string()) };
            ui.label(RichText::new(found).size(12.0).color(p.muted));
            ui.add_space(6.0);
        }
        let enabled = count > 0;
        let response = ui.add_enabled(enabled, egui::Button::new(tr("Replace All")).corner_radius(theme::capsule(30.0)).min_size(Vec2::new(0.0, 30.0)));
        if response.clicked() && self.commit_text() {
            let (find, replace) = (self.find.clone(), self.replace.clone());
            let options = suite42_core::text_search::Options { match_case: false, whole_words: false, regex: false };
            let result = match suite42_core::text_search::Search::new(&find, options) {
                Ok(Some(search)) => self.app.replace_all(&search, &replace).map(|n| suite42_app::localization::count_text("Replaced %d occurrence.|Replaced %d occurrences.", n)),
                Ok(None) => Ok(String::new()),
                Err(error) => Err(error.to_string()),
            };
            match result {
                Ok(done) => self.report(Ok(()), done),
                Err(error) => self.report(Err(error), String::new()),
            }
        }
    }

    fn document_info_ui(&mut self, ui: &mut Ui, p: &Palette) {
        Self::section(ui, &tr("Document"), p);
        let mut rows: Vec<(String, String)> = vec![(tr("Name"), self.file_title())];
        let ext = self.path.as_deref().map(ext_of).unwrap_or_else(|| self.app.extension().to_ascii_lowercase());
        rows.push((tr("Format"), format!(".{ext}")));
        if let Some(path) = &self.path {
            if let Some(folder) = path.parent() {
                rows.push((tr("Folder"), folder.display().to_string()));
            }
            if let Ok(meta) = std::fs::metadata(path) {
                rows.push((tr("Size"), human_size(meta.len())));
            }
        }
        rows.push((tr("State"), if self.modified() { tr("Modified") } else if self.path.is_some() { tr("Saved") } else { tr("Not saved yet") }));
        for field in self.app.status().split('|').map(str::trim).filter(|f| !f.is_empty() && !f.contains(['[', ']', '{', '}'])) {
            rows.push((String::new(), field.to_string()));
        }
        egui::Grid::new("inspector-document").num_columns(2).spacing(Vec2::new(10.0, 8.0)).show(ui, |ui| {
            for (label, value) in rows {
                ui.label(RichText::new(label).size(12.5).color(p.muted));
                ui.add(egui::Label::new(RichText::new(value).size(12.5).color(p.text)).wrap());
                ui.end_row();
            }
        });
        self.app_sections_ui(ui, p);
    }

    /// Label/value rows of an app section, labels wrapping in a narrow column.
    fn info_rows_ui(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, rows: &[(String, String)], p: &Palette) {
        egui::Grid::new(id).num_columns(2).spacing(Vec2::new(10.0, 6.0)).min_col_width(72.0).max_col_width(96.0).show(ui, |ui| {
            for (label, value) in rows {
                if value.is_empty() {
                    // A subheading (such as a metadata group in All Fields).
                    ui.label(RichText::new(label).font(theme::semibold(11.0)).color(p.muted));
                    ui.label("");
                } else {
                    ui.add(egui::Label::new(RichText::new(label).size(12.0).color(p.muted)).wrap());
                    ui.add(egui::Label::new(RichText::new(value).size(12.0).color(p.text)).wrap());
                }
                ui.end_row();
            }
        });
    }

    /// The app's own sections (`App::info_sections`): rows, collapsible groups with a copy button, and a footnote.
    /// A badge click scrolls its section into view.
    fn app_sections_ui(&mut self, ui: &mut Ui, p: &Palette) {
        for section in self.app.info_sections() {
            ui.add_space(16.0);
            let header = ui.label(RichText::new(&section.title).font(theme::semibold(13.5)).color(p.text));
            Self::landmark(ui, header.rect, Role::Heading, &format!("Inspector section {}", section.id));
            if self.reveal_section == Some(section.id) {
                header.scroll_to_me(Some(Align::TOP));
                self.reveal_section = None;
            }
            ui.add_space(6.0);
            Self::info_rows_ui(ui, ("inspector-app", section.id), &section.rows, p);
            for group in &section.groups {
                ui.add_space(4.0);
                egui::CollapsingHeader::new(RichText::new(&group.title).size(12.5).color(p.text))
                    .id_salt(("inspector-app-group", section.id, group.id))
                    .default_open(group.expanded)
                    .show(ui, |ui| {
                        Self::info_rows_ui(ui, ("inspector-app-rows", section.id, group.id), &group.rows, p);
                        if let Some((text, title)) = &group.copy {
                            ui.add_space(4.0);
                            if ui.button(RichText::new(title).size(12.0)).clicked() {
                                ui.ctx().copy_text(text.clone());
                            }
                        }
                    });
            }
            if let Some(note) = &section.footnote {
                ui.add_space(8.0);
                ui.add(egui::Label::new(RichText::new(note).size(11.0).color(p.muted)).wrap());
            }
        }
    }

    // ----- windows over the document ----------------------------------------------------

    /// Keyboard shortcuts: one table for all seven editors, as each system writes it, then this editor's own keys.
    pub(crate) fn keys_window_ui(&mut self, ctx: &egui::Context, p: &Palette) {
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::unique("off42-keys")).show(ctx, |ui| {
            ui.set_width(860.0);
            ui.label(RichText::new(tr("Keyboard Shortcuts")).font(theme::semibold(19.0)));
            ui.label(RichText::new(tr("One table for all seven editors; each system shows it by its own rules.")).size(12.5).color(p.muted));
            ui.add_space(12.0);
            let keycap = |ui: &mut Ui, text: &str| {
                if text.is_empty() {
                    ui.label("");
                    return;
                }
                Frame::new().fill(p.surface).stroke(Stroke::new(1.0, p.separator)).corner_radius(theme::RADIUS_TOOL).inner_margin(Margin::symmetric(6, 2)).show(ui, |ui| {
                    ui.label(RichText::new(text).monospace().size(12.0).color(p.text));
                });
            };
            egui::ScrollArea::vertical().max_height(520.0).show(ui, |ui| {
                egui::Grid::new("off42-keys-grid").num_columns(4).striped(true).spacing(Vec2::new(16.0, 6.0)).min_col_width(150.0).show(ui, |ui| {
                    for head in ["Command", "macOS", "Windows", "Linux"] {
                        ui.label(RichText::new(tr(head)).font(theme::semibold(12.5)).color(p.muted));
                    }
                    ui.end_row();
                    for row in menus::shared_keys() {
                        ui.label(tr(row.title));
                        for k in &row.keys {
                            keycap(ui, k);
                        }
                        ui.end_row();
                    }
                });
                let own: Vec<(String, Shortcut)> = self
                    .app_commands()
                    .into_iter()
                    .filter_map(|c| Some((clean(&c.2), c.3.as_deref().and_then(Shortcut::parse)?)))
                    .collect();
                if !own.is_empty() {
                    ui.add_space(14.0);
                    ui.label(RichText::new(self.app.name()).font(theme::semibold(14.0)));
                    ui.add_space(4.0);
                    egui::Grid::new("off42-keys-app").num_columns(4).spacing(Vec2::new(16.0, 6.0)).min_col_width(150.0).show(ui, |ui| {
                        for (title, s) in own {
                            ui.label(title);
                            for os in [Os::Mac, Os::Windows, Os::Linux] {
                                keycap(ui, &s.label(os));
                            }
                            ui.end_row();
                        }
                    });
                }
            });
            ui.add_space(12.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_button(ui, &tr("Close"), p).clicked() {
                    close = true;
                }
            });
        });
        if close || modal.should_close() {
            self.keys_window = false;
        }
    }

    /// Settings (Ctrl+,): appearance and the interface language (moved here from the start window).
    pub(crate) fn settings_ui(&mut self, ctx: &egui::Context, p: &Palette) {
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::unique("off42-settings")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(RichText::new(tr("Settings")).font(theme::semibold(19.0)));
            ui.add_space(14.0);
            egui::Grid::new("off42-settings-grid").num_columns(2).spacing(Vec2::new(16.0, 12.0)).show(ui, |ui| {
                ui.label(tr("Appearance"));
                let pref = ctx.options(|o| o.theme_preference);
                // A segmented control: radius 8 outside, 6 inside, the chosen segment on the soft tint.
                let (soft, on) = theme::pill(&self.info, p);
                Frame::new().fill(p.field).corner_radius(theme::RADIUS_CHIP).inner_margin(Margin::same(2)).show(ui, |ui| ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (label, value) in [("System", egui::ThemePreference::System), ("Light", egui::ThemePreference::Light), ("Dark", egui::ThemePreference::Dark)] {
                        let chosen = pref == value;
                        let r = ui.add(
                            egui::Button::new(RichText::new(tr(label)).color(if chosen { on } else { p.text }))
                                .fill(if chosen { soft } else { Color32::TRANSPARENT })
                                .stroke(Stroke::NONE)
                                .corner_radius(theme::RADIUS_TOOL),
                        );
                        let text = tr(label);
                        r.widget_info(|| {
                            let mut info = WidgetInfo::labeled(Role::RadioButton, true, &text);
                            info.selected = Some(pref == value);
                            info
                        });
                        if r.clicked() {
                            ctx.set_theme(value);
                        }
                    }
                }));
                ui.end_row();
                ui.label(tr("Language"));
                let current = localization::current();
                let mut chosen = None;
                let combo = egui::ComboBox::from_id_salt("off42-settings-language").selected_text(current.name).width(220.0).height(420.0).show_ui(ui, |ui| {
                    for language in localization::LANGUAGES {
                        if ui.selectable_label(language == current, language.name).clicked() {
                            chosen = Some(language);
                        }
                    }
                });
                let label = tr("Language");
                combo.response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &label));
                if let Some(language) = chosen {
                    match localization::save(language) {
                        Ok(()) if language == current => {}
                        Ok(()) => self.notify(format!("{} {} — {}", tr("Language"), language.name, tr("restart to apply"))),
                        Err(e) => self.snack = Some(Snack { text: e, error: true, first_frame_time: None }),
                    }
                }
                ui.end_row();
                ui.label("");
                ui.label(RichText::new(tr("Applies after restart")).size(12.0).color(p.muted));
                ui.end_row();
            });
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Font Pack…")).clicked() {
                    self.dialog = Some(Dialog::FontPack { status: font_pack_status() });
                    close = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if primary_button(ui, &tr("Close"), p).clicked() {
                        close = true;
                    }
                });
            });
        });
        if close || modal.should_close() {
            self.settings_window = false;
        }
    }

    // ----- start window ---------------------------------------------------------------
    //
    // One window for all seven apps (approved 2026-12-08): on the left the app's icon, code and caption, its buttons
    // (New creates at once; From Template… opens the templates window; Open…) and the version; on the right one
    // flat list of recent files, pinned first, with search. No tabs, no headings.

    fn app_icon(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        if self.app_icon.is_none() {
            let png = crate::app_icon_png(self.app.name())?;
            let image = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?.into_rgba8();
            let (w, h) = image.dimensions();
            let color = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], image.as_raw());
            self.app_icon = Some(ctx.load_texture("off42-app-icon", color, egui::TextureOptions::LINEAR));
        }
        self.app_icon.clone()
    }

    pub(crate) fn home_ui(&mut self, root: &mut Ui, p: &Palette) {
        let ctx = root.ctx().clone();
        let side = p.chrome;
        let surface = p.bg;
        let panel = egui::Panel::left("start-side")
            .exact_size(280.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(side).inner_margin(Margin { left: 20, right: 20, top: 40, bottom: 16 }))
            .show(root, |ui| self.start_side(ui, &ctx, p));
        let r = panel.response.rect;
        root.painter().vline(r.right(), r.y_range(), Stroke::new(1.0, p.line));
        Self::landmark(root, r, Role::Navigation, "Start panel");
        egui::CentralPanel::default()
            .frame(Frame::new().fill(surface).inner_margin(Margin { left: 24, right: 24, top: 14, bottom: 14 }))
            .show(root, |ui| self.recent_list(ui, p));
    }

    fn start_side(&mut self, ui: &mut Ui, ctx: &egui::Context, p: &Palette) {
        let name = self.app.name();
        ui.vertical_centered(|ui| {
            match self.app_icon(ctx) {
                Some(icon) => {
                    ui.add(egui::Image::new(&icon).fit_to_exact_size(Vec2::splat(72.0)));
                }
                None => {
                    let (logo, _) = ui.allocate_exact_size(Vec2::splat(72.0), Sense::hover());
                    icons::paint_logo(ui.painter(), logo.shrink(8.0), self.info.logo, self.info.accent);
                }
            }
            ui.add_space(10.0);
            ui.label(RichText::new(start::app_title(name)).font(theme::semibold(22.0)).color(p.text));
            ui.add_space(2.0);
            ui.label(RichText::new(tr(self.info.title)).size(13.5).color(p.muted));
        });
        ui.add_space(24.0);
        let actions = start::start_actions(name, self.app.start_layout(), self.has_templates, self.app.start_open_folder());
        let mut chosen = None;
        for (i, action) in actions.iter().enumerate() {
            let title = tr(start::action_title(name, *action));
            let keys = match action {
                start::StartAction::New => Standard::New.shortcut(Os::Linux),
                start::StartAction::FromTemplate => Standard::NewFromTemplate.shortcut(Os::Linux),
                start::StartAction::Open => Standard::Open.shortcut(Os::Linux),
                start::StartAction::OpenFolder => None,
            }
            .map(|s| s.label(Os::Linux));
            let primary = i == 0;
            let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
            // Action buttons are capsules: the primary one on the app's soft tint, the others outlined.
            let (soft, on) = theme::pill(&self.info, p);
            let (fill, ink) = if primary {
                (if response.hovered() { theme::mix(soft, self.info.accent, 0.12) } else { soft }, on)
            } else {
                (if response.hovered() { p.hover } else { Color32::TRANSPARENT }, p.text)
            };
            ui.painter().rect_filled(rect, theme::capsule(rect.height()), fill);
            if !primary {
                ui.painter().rect_stroke(rect, theme::capsule(rect.height()), Stroke::new(1.0, p.separator), StrokeKind::Inside);
            }
            let font = if primary { theme::semibold(13.5) } else { FontId::proportional(13.5) };
            ui.painter().text(Pos2::new(rect.left() + 16.0, rect.center().y), Align2::LEFT_CENTER, &title, font, ink);
            if let Some(keys) = &keys {
                ui.painter().text(Pos2::new(rect.right() - 16.0, rect.center().y), Align2::RIGHT_CENTER, keys, FontId::proportional(11.5), ink.gamma_multiply(0.7));
            }
            let label = title.clone();
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
            if response.clicked() {
                chosen = Some(*action);
            }
            ui.add_space(8.0);
        }
        ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
            ui.label(RichText::new(start::version_line(tr)).size(11.0).color(p.muted));
        });
        match chosen {
            Some(start::StartAction::New) => self.new_document(),
            Some(start::StartAction::FromTemplate) => self.standard(ctx, Standard::NewFromTemplate),
            Some(start::StartAction::Open) => self.choose_open(),
            Some(start::StartAction::OpenFolder) => {
                self.files = Some(FileDialog::new(Purpose::Folder, tr(start::words::OPEN_FOLDER), self.start_dir().as_deref(), String::new(), Vec::new()));
            }
            None => {}
        }
    }

    /// A filled red pushpin, tilted, beside the date of a pinned file.
    fn paint_pin(painter: &egui::Painter, center: Pos2, color: Color32) {
        let angle = 0.6f32;
        let rot = |x: f32, y: f32| center + Vec2::new(x * angle.cos() - y * angle.sin(), x * angle.sin() + y * angle.cos());
        painter.line_segment([rot(0.0, 1.0), rot(0.0, 8.0)], Stroke::new(1.6, theme::mix(color, Color32::BLACK, 0.3)));
        painter.add(egui::Shape::convex_polygon(vec![rot(-4.5, 1.5), rot(4.5, 1.5), rot(3.0, -3.5), rot(-3.0, -3.5)], color, Stroke::NONE));
        painter.circle_filled(rot(0.0, -5.5), 3.6, color);
    }

    fn recent_list(&mut self, ui: &mut Ui, p: &Palette) {
        let start = ui.cursor().min;
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            Frame::new().fill(p.field).corner_radius(theme::capsule(28.0)).inner_margin(Margin::symmetric(12, 5)).show(ui, |ui| {
                ui.set_width(220.0);
                ui.allocate_ui_with_layout(Vec2::new(220.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.add(self.icons.image(Icon::Search, 15.0).tint(p.muted));
                    let hint = tr(start::words::SEARCH_SHORT);
                    let field = ui.add(egui::TextEdit::singleline(&mut self.search).frame(Frame::NONE).margin(Margin::ZERO).hint_text(hint).desired_width(f32::INFINITY));
                    let label = tr(start::words::SEARCH);
                    field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, &label));
                });
            });
        });
        ui.add_space(10.0);
        let rows = start::pinned_rows(&self.recent, &self.pinned, &self.search);
        let now = std::time::SystemTime::now();
        let mut open = None;
        let mut pin: Option<(PathBuf, bool)> = None;
        let home = std::env::var_os("HOME").map(PathBuf::from);
        if self.recent.is_empty() && self.pinned.is_empty() {
            let area = ui.available_rect_before_wrap().shrink(8.0);
            ui.painter().add(egui::Shape::dashed_line(
                &[area.left_top(), area.right_top(), area.right_bottom(), area.left_bottom(), area.left_top()],
                Stroke::new(1.0, p.separator),
                6.0,
                4.0,
            ));
            let text = Rect::from_center_size(area.center(), Vec2::new(area.width().min(360.0), 48.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(text).layout(Layout::top_down(Align::Center)), |ui| {
                ui.label(egui::RichText::new(tr(start::words::EMPTY_TITLE)).font(theme::semibold(14.0)).color(p.text));
                ui.label(egui::RichText::new(tr(start::words::EMPTY_HINT)).font(FontId::proportional(12.5)).color(p.muted));
            });
            Self::landmark(ui, area, Role::List, "Recent files");
            return;
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (row, pinned) in &rows {
                let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 46.0), Sense::click());
                if response.hovered() {
                    ui.painter().rect_filled(rect, f32::from(theme::RADIUS_CHIP), p.menu_hover);
                }
                let label = format!("{}, {}", row.name, row.folder);
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
                // Thumbnail: the app's document mark, grey when the file is gone.
                let mark = Rect::from_min_size(Pos2::new(rect.left() + 10.0, rect.center().y - 12.0), Vec2::new(19.0, 24.0));
                icons::paint_logo(ui.painter(), mark, self.info.logo, if row.exists() { self.info.accent } else { p.muted });
                let date_w = 140.0;
                let x0 = rect.left() + 42.0;
                let painter = ui.painter_at(Rect::from_min_max(rect.min, Pos2::new(rect.right() - date_w - 28.0, rect.max.y)));
                painter.text(Pos2::new(x0, rect.top() + 15.0), Align2::LEFT_CENTER, &row.name, theme::semibold(13.5), if row.exists() { p.text } else { p.muted });
                let folder = match &home {
                    Some(home) if row.folder.starts_with(&*home.to_string_lossy()) => format!("~{}", &row.folder[home.to_string_lossy().len()..]),
                    _ => row.folder.clone(),
                };
                painter.text(Pos2::new(x0, rect.top() + 32.0), Align2::LEFT_CENTER, folder, FontId::proportional(11.5), p.muted);
                let date = match row.modified {
                    Some(t) => start::format_modified(t, now, |w| tr(w)),
                    None => tr(start::words::MISSING),
                };
                ui.painter().text(Pos2::new(rect.right() - 12.0, rect.center().y), Align2::RIGHT_CENTER, date, FontId::proportional(12.0), p.muted);
                // The pin: filled and red when pinned; a grey outline on hover offers it.
                let pin_rect = Rect::from_center_size(Pos2::new(rect.right() - date_w - 10.0, rect.center().y), Vec2::splat(22.0));
                let pin_response = ui.interact(pin_rect, ui.scope_id().with(("pin", &row.path)), Sense::click());
                let pin_label = tr(if *pinned { start::words::UNPIN } else { start::words::PIN });
                pin_response.widget_info(|| {
                    let mut info = WidgetInfo::labeled(Role::Button, true, &pin_label);
                    info.selected = Some(*pinned);
                    info
                });
                if *pinned {
                    Self::paint_pin(ui.painter(), pin_rect.center(), Color32::from_rgb(0xe5, 0x3e, 0x3e));
                } else if response.hovered() || pin_response.hovered() {
                    self.icons.paint(ui.painter(), pin_rect.shrink(3.0), Icon::Pin, p.muted);
                }
                if pin_response.clicked() {
                    pin = Some((row.path.clone(), !*pinned));
                } else if response.clicked() {
                    open = Some(row.path.clone());
                }
                response.context_menu(|ui| {
                    if ui.button(tr(if *pinned { start::words::UNPIN } else { start::words::PIN })).clicked() {
                        pin = Some((row.path.clone(), !*pinned));
                        ui.close();
                    }
                });
            }
            if rows.is_empty() {
                ui.add_space(12.0);
                ui.label(RichText::new(tr(start::words::NO_MATCH)).color(p.muted));
            }
        });
        let rect = Rect::from_min_max(start, ui.max_rect().max);
        Self::landmark(ui, rect, Role::List, "Recent files");
        if let Some((path, on)) = pin {
            self.set_pinned(&path, on);
        }
        if let Some(path) = open {
            self.open_path(&path);
        }
    }

    pub(crate) fn set_pinned(&mut self, path: &Path, on: bool) {
        if self.persist {
            match recents::set_pinned(self.app.name(), path, on) {
                Ok(pins) => self.pinned = pins,
                Err(error) => self.report(Err(error), String::new()),
            }
        } else {
            self.pinned.retain(|p| p != path);
            if on {
                self.pinned.insert(0, path.to_path_buf());
            }
        }
    }

    // ----- templates window -----------------------------------------------------------

    /// The templates window (File › New from Template…, Ctrl+Shift+N): a separate window with search, the app's
    /// choices (LBL42: A4 sheets or label printer), cards with true-proportion previews, Cancel and Create.
    pub(crate) fn templates_window_ui(&mut self, ctx: &egui::Context, p: &Palette) {
        let title = format!("{} — {}", tr("New from Template…").trim_end_matches('…'), self.app.name());
        let builder = egui::ViewportBuilder::default().with_title(title.clone()).with_inner_size([880.0, 600.0]).with_min_inner_size([560.0, 420.0]);
        let mut done: Option<Option<Option<String>>> = None;
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("off42-templates"), builder, |ui, class| {
            if ui.ctx().input(|i| i.viewport().close_requested()) {
                done = Some(None);
            }
            let mut body = |host: &mut Host, ui: &mut Ui| {
                Frame::new().fill(if p.dark { p.bg } else { Color32::WHITE }).inner_margin(Margin::same(16)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tr("Templates")).font(theme::semibold(18.0)).color(p.text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            Frame::new().fill(p.field).corner_radius(theme::capsule(28.0)).inner_margin(Margin::symmetric(12, 5)).show(ui, |ui| {
                                ui.set_width(220.0);
                                ui.allocate_ui_with_layout(Vec2::new(220.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                                    ui.add(host.icons.image(Icon::Search, 15.0).tint(p.muted));
                                    let hint = tr("Search");
                                    let field = ui.add(egui::TextEdit::singleline(&mut host.template_search).frame(Frame::NONE).margin(Margin::ZERO).hint_text(hint.clone()).desired_width(f32::INFINITY));
                                    field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Search templates"));
                                });
                            });
                        });
                    });
                    ui.add_space(10.0);
                    host.template_filters(ui, p);
                    let footer = 46.0;
                    let grid = ui.available_height() - footer;
                    ui.allocate_ui(Vec2::new(ui.available_width(), grid.max(100.0)), |ui| {
                        if let Some(choice) = host.template_grid(ui, p) {
                            done = Some(Some(choice));
                        }
                    });
                    ui.separator();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let create = ui.add(egui::Button::new(RichText::new(tr("Create")).color(Color32::WHITE)).fill(host.info.accent).corner_radius(theme::capsule(30.0)).min_size(Vec2::new(96.0, 30.0)));
                        if create.clicked() {
                            done = Some(Some(host.template_choice.clone().unwrap_or(None)));
                        }
                        if ui.add(egui::Button::new(tr("Cancel")).corner_radius(theme::capsule(30.0)).min_size(Vec2::new(96.0, 30.0))).clicked() {
                            done = Some(None);
                        }
                    });
                    if ui.input(|i| i.key_pressed(Key::Escape)) {
                        done = Some(None);
                    }
                });
            };
            if class == egui::ViewportClass::EmbeddedWindow {
                ui.set_width(840.0);
                ui.set_height(540.0);
                body(self, ui);
            } else {
                egui::CentralPanel::default().frame(Frame::NONE).show(ui, |ui| body(self, ui));
            }
        });
        match done {
            Some(None) => self.templates_window = false,
            Some(Some(choice)) => {
                self.templates_window = false;
                match choice {
                    None => self.new_document(),
                    Some(id) => self.new_from_template(&id),
                }
            }
            None => {}
        }
    }

    /// The cards of the templates window, the blank document first. Returns a card that was double-clicked.
    fn template_grid(&mut self, ui: &mut Ui, p: &Palette) -> Option<Option<String>> {
        let pending = self.app.templates_pending();
        if self.templates.is_none() {
            self.templates = Some(self.app.templates());
        }
        let templates = self.templates.clone().unwrap_or_default();
        let ctx = ui.ctx().clone();
        let note = if pending {
            self.templates = None;
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
            Some(tr("Preparing preview…"))
        } else {
            self.app.template_note().filter(|n| !n.trim().is_empty())
        };
        let words: Vec<String> = self.template_search.split_whitespace().map(str::to_lowercase).collect();
        let matches = |card: &start::TemplateCard| {
            let hay = format!("{} {} {}", card.title, card.description, card.detail).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        };
        let shown: Vec<start::TemplateCard> = templates.into_iter().filter(|t| matches(t)).collect();
        let previews: Vec<Option<egui::TextureHandle>> = shown.iter().map(|t| self.template_preview(&ctx, &t.id)).collect();
        let blank = start::TemplateCard { title: tr(start::blank_title(self.app.name())), description: tr(start::words::BLANK_SUBTITLE), ..Default::default() };
        let selected = self.template_choice.clone().unwrap_or(None);
        let mut chosen = None;
        let start = ui.cursor().min;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(16.0, 16.0);
                if matches(&blank) {
                    let r = self.card(ui, &blank, None, true, p);
                    if selected.is_none() && self.template_choice.is_some() {
                        ui.painter().rect_stroke(r.rect, 8.0, Stroke::new(2.0, self.info.accent), StrokeKind::Inside);
                    }
                    if r.clicked() {
                        self.template_choice = Some(None);
                    }
                    if r.double_clicked() {
                        chosen = Some(None);
                    }
                }
                for (template, preview) in shown.iter().zip(&previews) {
                    let r = self.card(ui, template, preview.as_ref(), false, p);
                    if selected.as_deref() == Some(template.id.as_str()) {
                        ui.painter().rect_stroke(r.rect, 8.0, Stroke::new(2.0, self.info.accent), StrokeKind::Inside);
                    }
                    if r.clicked() {
                        self.template_choice = Some(Some(template.id.clone()));
                    }
                    if r.double_clicked() {
                        chosen = Some(Some(template.id.clone()));
                    }
                }
            });
            if let Some(note) = &note {
                ui.add_space(12.0);
                ui.add(egui::Label::new(RichText::new(note).size(12.0).color(p.muted)).wrap());
            }
        });
        let rect = Rect::from_min_max(start, ui.max_rect().max);
        Self::landmark(ui, rect, Role::List, "Templates");
        chosen
    }

    // ----- window edges (client-side decorations) ----------------------------------------

    /// Without system decorations the window's edges resize it.
    pub(crate) fn resize_edges(&self, ctx: &egui::Context) {
        if !self.csd || self.fullscreen || ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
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

/// A command title without mnemonics or translation, to compare with English sources.
fn clean_source(title: &str) -> String {
    title.replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&")
}

fn human_size(bytes: u64) -> String {
    match bytes {
        b if b < 1024 => format!("{b} B"),
        b if b < 1024 * 1024 => format!("{:.0} KB", b as f64 / 1024.0),
        b => format!("{:.1} MB", b as f64 / (1024.0 * 1024.0)),
    }
}
