//! Drawing of `pane42::Block`s with the cross-platform kit, and the controls the top bar, strip and dialogs share.
//! Every interaction becomes a `pane42::Event` in `Kit::events`; the host hands them to the model after the frame.
use super::*;
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{CornerRadius, Galley, Pos2, ScrollArea, TextEdit};
use pane42::{Avatar, Bubble, Card, Dialog, Field, FieldKind, Paragraph, ParagraphKind, Row, Segmented, Span, TextInput, TextStyle};
use std::collections::HashMap;
use std::sync::Arc;

/// Where blocks are drawn: a sidebar's single button fills its width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Area {
    Sidebar,
    List,
    Detail,
    Dialog,
}

/// Red of destructive buttons (hang up, delete).
pub(crate) const DANGER: Color32 = Color32::from_rgb(0xd9, 0x30, 0x25);

/// Per-window drawing state.
pub(crate) struct Kit {
    pub icons: Icons,
    pub events: Vec<Event>,
    pub info: AppInfo,
    pub p: Palette,
    pub ctx: egui::Context,
    /// The list that last had a click: Up/Down and Enter act on it.
    active_list: Option<String>,
    /// A row to bring into view (after keyboard navigation).
    scroll_to: Option<String>,
    /// Date and time fields holding text that is not a valid value yet.
    drafts: HashMap<String, String>,
    pub walls: HashMap<String, super::wall::WallState>,
    pub cal: super::calendar::CalState,
    /// Height of the detail column's pinned footer this frame (the status chip sits above it).
    pub detail_footer: f32,
}

impl Kit {
    pub fn new(info: AppInfo) -> Self {
        Kit {
            icons: Icons::default(),
            events: Vec::new(),
            info,
            p: theme::LIGHT,
            ctx: egui::Context::default(),
            active_list: None,
            scroll_to: None,
            drafts: HashMap::new(),
            walls: HashMap::new(),
            cal: Default::default(),
            detail_footer: 0.0,
        }
    }

    pub fn begin(&mut self, ctx: &egui::Context, p: Palette) {
        self.ctx = ctx.clone();
        self.p = p;
        self.detail_footer = 0.0;
    }

    /// The app's soft container and the ink on it.
    pub fn soft(&self) -> (Color32, Color32) {
        theme::pill(&self.info, &self.p)
    }

    /// The accent as text or icon colour on the window background.
    pub fn accent(&self) -> Color32 {
        theme::accent_text(&self.info, &self.p)
    }

    /// Paint a suite icon by name; false when the name is empty or unknown.
    pub fn icon(&mut self, painter: &egui::Painter, rect: Rect, name: &str, color: Color32) -> bool {
        !name.is_empty() && self.icons.paint_name(&self.ctx.clone(), painter, rect, name, color)
    }

    // ----- columns --------------------------------------------------------------------

    pub fn column(&mut self, ui: &mut Ui, key: &str, column: &mut Column, area: Area) {
        let p = self.p;
        if !column.footer.is_empty() {
            let footer = egui::Panel::bottom(format!("pane-footer-{key}"))
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new().inner_margin(Margin { left: 0, right: 0, top: 10, bottom: 0 }))
                .show(ui, |ui| self.blocks(ui, &mut column.footer, area));
            let r = footer.response.rect;
            if area == Area::Detail {
                self.detail_footer = r.height();
            }
            if area != Area::Sidebar {
                ui.painter().hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, p.line));
            }
        }
        let fills = column.blocks.iter().any(|b| matches!(b, Block::Calendar(_) | Block::Wall(_)));
        if fills {
            self.blocks(ui, &mut column.blocks, area);
            return;
        }
        // A conversation that ends the column stays scrolled to its latest message.
        let chat = matches!(column.blocks.last(), Some(Block::Chat { .. }));
        ScrollArea::vertical()
            .id_salt(("pane-scroll", key))
            .auto_shrink([false, false])
            .stick_to_bottom(chat)
            .show(ui, |ui| self.blocks(ui, &mut column.blocks, area));
    }

    pub fn blocks(&mut self, ui: &mut Ui, blocks: &mut [Block], area: Area) {
        ui.spacing_mut().item_spacing.y = 8.0;
        for block in blocks.iter_mut() {
            self.block(ui, block, area);
        }
    }

    fn block(&mut self, ui: &mut Ui, block: &mut Block, area: Area) {
        let p = self.p;
        match block {
            Block::Heading { text, level } => {
                let size = match level {
                    0 | 1 => 22.0,
                    2 => 18.0,
                    3 => 15.5,
                    _ => 14.0,
                };
                ui.add(egui::Label::new(RichText::new(text.as_str()).font(theme::semibold(size)).color(p.text)).wrap());
            }
            Block::Text { text, style } => {
                let rt = RichText::new(text.as_str());
                let rt = match style {
                    TextStyle::Body => rt.size(14.0).color(p.text),
                    TextStyle::Secondary => rt.size(13.0).color(p.muted),
                    TextStyle::Caption => rt.size(12.0).color(p.muted),
                    TextStyle::Title => rt.font(theme::semibold(18.0)).color(p.text),
                    TextStyle::Mono => rt.font(FontId::monospace(13.0)).color(p.text),
                    TextStyle::Error => rt.size(13.0).color(p.error),
                    TextStyle::Accent => rt.size(13.0).color(self.accent()),
                };
                let selectable = matches!(style, TextStyle::Body | TextStyle::Mono);
                ui.add(egui::Label::new(rt).wrap().selectable(selectable));
            }
            Block::Label { text } => {
                ui.add_space(4.0);
                let rt = RichText::new(text.to_uppercase()).font(theme::semibold(11.5)).color(p.muted).extra_letter_spacing(0.6);
                ui.add(egui::Label::new(rt).truncate());
            }
            Block::Rich { id, paragraphs } => self.rich(ui, id, paragraphs, 1.0),
            Block::Person { avatar, title, subtitle, actions } => self.person(ui, avatar, title, subtitle, actions),
            Block::Buttons { buttons } => {
                let fill = area == Area::Sidebar && buttons.len() == 1;
                if fill {
                    self.button(ui, &buttons[0], true, 40.0);
                } else {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for b in buttons.iter() {
                            self.button(ui, b, false, 32.0);
                        }
                    });
                }
            }
            Block::Chips { chips } => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    for chip in chips.iter() {
                        self.chip(ui, chip);
                    }
                });
            }
            Block::Tabs(seg) => self.tabs(ui, seg),
            Block::List { id, rows, empty } => self.list(ui, id, rows, empty),
            Block::Cards { cards } => {
                for card in cards.iter() {
                    self.card(ui, card);
                }
            }
            Block::Form { id: _, fields } => self.form(ui, fields),
            Block::Editor { input, rows, mono } => self.editor(ui, input, *rows, *mono),
            Block::Input { input, buttons } => self.input(ui, input, buttons),
            Block::Chat { id: _, bubbles } => self.chat(ui, bubbles),
            Block::Calendar(view) => super::calendar::draw(self, ui, view),
            Block::MiniMonth(month) => super::calendar::mini(self, ui, month),
            Block::Wall(view) => super::wall::draw(self, ui, view),
            Block::Empty { icon, title, text, button } => self.empty(ui, icon, title, text, button.as_ref()),
            Block::Divider => {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
                ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, p.line));
            }
        }
    }

    // ----- buttons --------------------------------------------------------------------

    /// A button that sends `Event::Click(id)` when clicked.
    pub fn button(&mut self, ui: &mut Ui, b: &Button, fill: bool, height: f32) -> Response {
        let r = self.draw_button(ui, b, fill, height);
        if r.clicked() && b.enabled {
            self.events.push(Event::Click(b.id.clone()));
        }
        r
    }

    /// A button in the kit's styles: capsules for actions (primary on the soft container, secondary outlined),
    /// plain text, icon buttons (radius 6, the label as tooltip) and red destructive capsules.
    pub fn draw_button(&mut self, ui: &mut Ui, b: &Button, fill: bool, height: f32) -> Response {
        let p = self.p;
        let (soft, on) = self.soft();
        let enabled = b.enabled;
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let label = b.label.clone();
        if b.style == ButtonStyle::Icon {
            let (rect, r) = ui.allocate_exact_size(Vec2::splat(height), sense);
            r.widget_info(|| {
                let mut info = WidgetInfo::labeled(Role::Button, enabled, &label);
                info.selected = b.on.then_some(true);
                info
            });
            let bg = if b.on {
                soft
            } else if enabled && r.is_pointer_button_down_on() {
                p.pressed
            } else if enabled && r.hovered() {
                p.hover
            } else {
                Color32::TRANSPARENT
            };
            ui.painter().rect_filled(rect, f32::from(theme::RADIUS_TOOL), bg);
            let color = if !enabled {
                p.icon.gamma_multiply(0.38)
            } else if b.on {
                self.accent()
            } else {
                p.icon
            };
            let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(18.0));
            if !self.icon(ui.painter(), icon_rect, &b.icon, color) {
                let initial: String = b.label.chars().take(1).collect();
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, initial, theme::semibold(13.0), color);
            }
            return r.on_hover_text(&b.label);
        }
        let (bg, stroke, ink) = match b.style {
            ButtonStyle::Primary => (soft, Stroke::NONE, on),
            ButtonStyle::Secondary if b.on => (soft, Stroke::NONE, on),
            ButtonStyle::Secondary => (Color32::TRANSPARENT, Stroke::new(1.0, p.separator), p.text),
            ButtonStyle::Plain => (Color32::TRANSPARENT, Stroke::NONE, self.accent()),
            ButtonStyle::Danger => (DANGER, Stroke::NONE, Color32::WHITE),
            ButtonStyle::Icon => unreachable!(),
        };
        let font = theme::semibold(13.5);
        let galley = ui.painter().layout_no_wrap(b.label.clone(), font.clone(), ink);
        let icon_w = if b.icon.is_empty() { 0.0 } else { 16.0 + if b.label.is_empty() { 0.0 } else { 6.0 } };
        let pad = if b.style == ButtonStyle::Plain { 8.0 } else { 14.0 };
        let content = galley.size().x + icon_w;
        let width = if fill { ui.available_width() } else { content + 2.0 * pad };
        let (rect, r) = ui.allocate_exact_size(Vec2::new(width, height), sense);
        r.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::Button, enabled, &label);
            info.selected = b.on.then_some(true);
            info
        });
        let radius = theme::capsule(height);
        let alpha = if enabled { 1.0 } else { 0.45 };
        ui.painter().rect(rect, radius, bg.gamma_multiply(alpha), stroke, egui::StrokeKind::Inside);
        if enabled && r.hovered() {
            let tint = if b.style == ButtonStyle::Danger { Color32::from_black_alpha(30) } else { p.text.gamma_multiply(0.06) };
            ui.painter().rect_filled(rect, radius, tint);
        }
        let ink = ink.gamma_multiply(alpha);
        let start = if fill { rect.left() + pad } else { rect.center().x - content / 2.0 };
        let mut x = start;
        if !b.icon.is_empty() {
            let icon_rect = Rect::from_center_size(Pos2::new(x + 8.0, rect.center().y), Vec2::splat(16.0));
            self.icon(ui.painter(), icon_rect, &b.icon, ink);
            x += icon_w;
        }
        ui.painter().galley(Pos2::new(x, rect.center().y - galley.size().y / 2.0), galley, ink);
        r
    }

    /// A tool of the strip: 30 × 28, radius 6; the chosen tool on the soft container with an accent icon.
    pub fn tool_button(&mut self, ui: &mut Ui, b: &Button) {
        if b.icon.is_empty() {
            let b = Button { style: ButtonStyle::Plain, ..b.clone() };
            self.button(ui, &b, false, 28.0);
            return;
        }
        let p = self.p;
        let (soft, _) = self.soft();
        let sense = if b.enabled { Sense::click() } else { Sense::hover() };
        let (rect, r) = ui.allocate_exact_size(Vec2::new(30.0, 28.0), sense);
        let label = b.label.clone();
        r.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::Button, b.enabled, &label);
            info.selected = b.on.then_some(true);
            info
        });
        let bg = if b.on {
            soft
        } else if b.enabled && r.is_pointer_button_down_on() {
            p.pressed
        } else if b.enabled && r.hovered() {
            p.hover
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, f32::from(theme::RADIUS_TOOL), bg);
        let color = if !b.enabled {
            p.icon.gamma_multiply(0.38)
        } else if b.on {
            self.accent()
        } else {
            p.icon
        };
        self.icon(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(18.0)), &b.icon, color);
        if r.on_hover_text(&b.label).clicked() && b.enabled {
            self.events.push(Event::Click(b.id.clone()));
        }
    }

    /// A filter chip: radius 8, the chosen one on the soft container.
    fn chip(&mut self, ui: &mut Ui, b: &Button) {
        let p = self.p;
        let (soft, on) = self.soft();
        let ink = if b.on { on } else { p.text };
        let galley = ui.painter().layout_no_wrap(b.label.clone(), FontId::proportional(13.0), ink);
        let icon_w = if b.icon.is_empty() { 0.0 } else { 20.0 };
        let (rect, r) = ui.allocate_exact_size(Vec2::new(galley.size().x + icon_w + 20.0, 28.0), if b.enabled { Sense::click() } else { Sense::hover() });
        let label = b.label.clone();
        r.widget_info(|| WidgetInfo::selected(Role::Button, b.enabled, b.on, &label));
        let (bg, stroke) = if b.on { (soft, Stroke::NONE) } else { (Color32::TRANSPARENT, Stroke::new(1.0, p.separator)) };
        ui.painter().rect(rect, theme::RADIUS_CHIP, bg, stroke, egui::StrokeKind::Inside);
        if r.hovered() && b.enabled {
            ui.painter().rect_filled(rect, theme::RADIUS_CHIP, p.text.gamma_multiply(0.05));
        }
        let mut x = rect.left() + 10.0;
        if !b.icon.is_empty() {
            self.icon(ui.painter(), Rect::from_center_size(Pos2::new(x + 7.0, rect.center().y), Vec2::splat(14.0)), &b.icon, ink);
            x += icon_w;
        }
        ui.painter().galley(Pos2::new(x, rect.center().y - galley.size().y / 2.0), galley, ink);
        if r.clicked() && b.enabled {
            self.events.push(Event::Click(b.id.clone()));
        }
    }

    /// The top bar's segmented control: radius 8 outside on the field colour, 6 inside, the chosen item on the soft
    /// container.
    pub fn segmented(&mut self, ui: &mut Ui, seg: &Segmented) {
        let p = self.p;
        let (soft, on) = self.soft();
        let mut chosen = None;
        // Measured first, so the items keep their order inside a right-to-left bar.
        let total: f32 = seg
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let font = if i == seg.selected { theme::semibold(13.0) } else { FontId::proportional(13.0) };
                ui.painter().layout_no_wrap(item.clone(), font, p.text).size().x + 20.0
            })
            .sum();
        Frame::new().fill(p.field).corner_radius(theme::RADIUS_CHIP).inner_margin(Margin::same(2)).show(ui, |ui| {
            ui.allocate_ui_with_layout(Vec2::new(total, 28.0), Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for (i, item) in seg.items.iter().enumerate() {
                    let selected = i == seg.selected;
                    let ink = if selected { on } else { p.text };
                    let font = if selected { theme::semibold(13.0) } else { FontId::proportional(13.0) };
                    let galley = ui.painter().layout_no_wrap(item.clone(), font, ink);
                    let (rect, r) = ui.allocate_exact_size(Vec2::new(galley.size().x + 20.0, 28.0), Sense::click());
                    let label = item.clone();
                    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, &label));
                    if selected {
                        ui.painter().rect_filled(rect, theme::RADIUS_TOOL, soft);
                    } else if r.hovered() {
                        ui.painter().rect_filled(rect, theme::RADIUS_TOOL, p.hover);
                    }
                    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink);
                    if r.clicked() && !selected {
                        chosen = Some(i);
                    }
                }
            });
        });
        if let Some(index) = chosen {
            self.events.push(Event::Segment { id: seg.id.clone(), index });
        }
    }

    /// The top bar's search capsule: typing sends `Event::Text`, Enter `Event::Submit`.
    pub fn search(&mut self, ui: &mut Ui, input: &mut TextInput, width: f32) {
        let p = self.p;
        let hint = if input.placeholder.is_empty() { tr("Search") } else { input.placeholder.clone() };
        let frame = Frame::new().fill(p.field).corner_radius(theme::capsule(32.0)).inner_margin(Margin::symmetric(12, 4));
        let field = frame
            .show(ui, |ui| {
                ui.allocate_ui_with_layout(Vec2::new(width, 24.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_min_size(Vec2::new(width, 24.0));
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (icon, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                    self.icons.paint(ui.painter(), icon, Icon::Search, p.muted);
                    ui.add(
                        TextEdit::singleline(&mut input.value)
                            .id(egui::Id::unique(("pane-search", &input.id)))
                            .frame(Frame::NONE)
                            .margin(Margin::ZERO)
                            .align(Align2::LEFT_CENTER)
                            .min_size(Vec2::new(0.0, 24.0))
                            .hint_text(hint.clone())
                            .desired_width(f32::INFINITY),
                    )
                })
                .inner
            })
            .inner;
        field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, &hint));
        if field.changed() {
            self.events.push(Event::Text { id: input.id.clone(), value: input.value.clone() });
        }
        if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.events.push(Event::Submit(input.id.clone()));
        }
    }

    /// A menu entry with a check mark column and its shortcut at the right.
    pub fn menu_item(&mut self, ui: &mut Ui, title: &str, shortcut: &str, enabled: bool, checked: bool) -> Response {
        let image = if checked { self.icons.image(Icon::Check, 16.0) } else { self.icons.image(Icon::Check, 16.0).tint(Color32::TRANSPARENT) };
        let mut button = egui::Button::new((image, title.to_string())).image_tint_follows_text_color(true).min_size(Vec2::new(ui.available_width().max(200.0), 30.0));
        if !shortcut.is_empty() {
            button = button.shortcut_text(RichText::new(shortcut).size(12.5));
        }
        ui.add_enabled(enabled, button)
    }

    /// Underline tabs: the chosen label in the accent with a 3 px accent bar, a 1 px divider under the row.
    fn tabs(&mut self, ui: &mut Ui, seg: &Segmented) {
        let p = self.p;
        let accent = self.accent();
        let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::hover());
        ui.painter().hline(row.x_range(), row.bottom() - 0.5, Stroke::new(1.0, p.line));
        let mut x = row.left();
        for (i, item) in seg.items.iter().enumerate() {
            let selected = i == seg.selected;
            let ink = if selected { accent } else { p.muted };
            let font = if selected { theme::semibold(13.5) } else { FontId::proportional(13.5) };
            let galley = ui.painter().layout_no_wrap(item.clone(), font, ink);
            let rect = Rect::from_min_size(Pos2::new(x, row.top()), Vec2::new(galley.size().x + 24.0, row.height()));
            let r = ui.interact(rect, ui.scope_id().with(("pane-tab", &seg.id, i)), Sense::click());
            let label = item.clone();
            r.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, &label));
            if r.hovered() && !selected {
                ui.painter().rect_filled(rect.shrink2(Vec2::new(2.0, 4.0)), theme::RADIUS_TOOL, p.hover);
            }
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink);
            if selected {
                theme::underline(ui.painter(), rect.shrink2(Vec2::new(6.0, 0.0)), accent);
            }
            if r.clicked() && !selected {
                self.events.push(Event::Segment { id: seg.id.clone(), index: i });
            }
            x = rect.right();
        }
    }

    // ----- people, rows and cards ----------------------------------------------------------

    pub fn avatar(&self, painter: &egui::Painter, center: Pos2, radius: f32, avatar: &Avatar) {
        let [r, g, b] = avatar.color;
        painter.circle_filled(center, radius, Color32::from_rgb(r, g, b));
        painter.text(center, Align2::CENTER_CENTER, &avatar.initials, theme::semibold(radius * 0.72), Color32::WHITE);
        if avatar.online {
            let dot = center + Vec2::splat(radius * 0.68);
            painter.circle_filled(dot, radius * 0.26 + 1.5, self.p.bg);
            painter.circle_filled(dot, radius * 0.26, Color32::from_rgb(0x1e, 0x8e, 0x3e));
        }
    }

    fn person(&mut self, ui: &mut Ui, avatar: &Avatar, title: &str, subtitle: &str, actions: &[Button]) {
        let p = self.p;
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
            self.avatar(ui.painter(), rect.center(), 20.0, avatar);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.add_space(2.0);
                ui.add(egui::Label::new(RichText::new(title).font(theme::semibold(15.0)).color(p.text)).truncate());
                if !subtitle.is_empty() {
                    ui.add(egui::Label::new(RichText::new(subtitle).size(12.5).color(p.muted)).truncate());
                }
            });
            if !actions.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for b in actions.iter().rev() {
                        self.button(ui, b, false, 32.0);
                    }
                });
            }
        });
    }

    fn list(&mut self, ui: &mut Ui, list: &str, rows: &[Row], empty: &str) {
        let p = self.p;
        if rows.is_empty() {
            if !empty.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| ui.add(egui::Label::new(RichText::new(empty).size(13.0).color(p.muted)).wrap()));
            }
            return;
        }
        let (soft, on) = self.soft();
        let accent = self.accent();
        ui.spacing_mut().item_spacing.y = 2.0;
        for row in rows {
            let lines = 1 + usize::from(!row.subtitle.is_empty()) + usize::from(!row.detail.is_empty());
            let height: f32 = match lines {
                1 => 34.0_f32,
                2 => 50.0,
                _ => 66.0,
            }
            .max(if row.avatar.is_some() { 52.0 } else { 0.0 });
            let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
            let title = row.title.clone();
            r.widget_info(|| match row.checked {
                Some(checked) => WidgetInfo::selected(Role::CheckBox, true, checked, &title),
                None => WidgetInfo::selected(Role::ListItem, true, row.selected, &title),
            });
            if self.scroll_to.as_deref() == Some(row.id.as_str()) {
                r.scroll_to_me(None);
                self.scroll_to = None;
            }
            let painter = ui.painter();
            if row.selected {
                painter.rect_filled(rect, theme::RADIUS_CHIP, soft);
            } else if r.hovered() {
                painter.rect_filled(rect, theme::RADIUS_CHIP, p.hover.gamma_multiply(0.7));
            }
            let mut x = rect.left() + 10.0;
            let first_line = if lines == 1 { rect.center().y } else { rect.top() + 9.0 + 8.0 };
            let mut check_box = None;
            if let Some(checked) = row.checked {
                let color = row.swatch.map(|[r, g, b]| Color32::from_rgb(r, g, b)).unwrap_or(accent);
                let b = Rect::from_center_size(Pos2::new(x + 8.0, first_line), Vec2::splat(16.0));
                if checked {
                    painter.rect_filled(b, 4.0, color);
                    self.icons.paint(painter, b.shrink(2.0), Icon::Check, Color32::WHITE);
                } else {
                    painter.rect_stroke(b, 4.0, Stroke::new(1.5, color), egui::StrokeKind::Inside);
                }
                check_box = Some(b.expand(4.0));
                x += 26.0;
            } else if let Some([r, g, b]) = row.swatch {
                painter.rect_filled(Rect::from_center_size(Pos2::new(x + 6.0, first_line), Vec2::splat(12.0)), 3.0, Color32::from_rgb(r, g, b));
                x += 22.0;
            }
            if let Some(avatar) = &row.avatar {
                self.avatar(painter, Pos2::new(x + 18.0, rect.center().y), 18.0, avatar);
                x += 46.0;
            } else if !row.icon.is_empty() {
                let color = if row.selected { accent } else { p.icon };
                let icon_rect = Rect::from_center_size(Pos2::new(x + 9.0, first_line), Vec2::splat(18.0));
                if self.icons.paint_name(&self.ctx, painter, icon_rect, &row.icon, color) {
                    x += 28.0;
                }
            }
            let right = rect.right() - 10.0;
            let trailing = (!row.trailing.is_empty()).then(|| {
                let color = if row.bold && row.checked.is_none() && row.avatar.is_none() && row.subtitle.is_empty() { p.text } else { p.muted };
                painter.layout_no_wrap(row.trailing.clone(), FontId::proportional(12.0), color)
            });
            let trailing_w = trailing.as_ref().map_or(0.0, |g| g.size().x + 8.0);
            let bold = row.bold || (row.selected && lines == 1 && row.avatar.is_none());
            let title_color = if row.selected && lines == 1 { on } else { p.text };
            let font = if bold { theme::semibold(14.0) } else { FontId::proportional(14.0) };
            let marks_w = row.marks.len() as f32 * 18.0;
            let title_g = elide(ui, &row.title, font, title_color, right - x - trailing_w - marks_w);
            let mut y = if lines == 1 { rect.center().y - title_g.size().y / 2.0 } else { rect.top() + 8.0 };
            let title_end = x + title_g.size().x;
            let title_h = title_g.size().y;
            ui.painter().galley(Pos2::new(x, y), title_g, title_color);
            for (i, mark) in row.marks.iter().enumerate() {
                let m = Rect::from_center_size(Pos2::new(title_end + 11.0 + i as f32 * 18.0, y + title_h / 2.0), Vec2::splat(13.0));
                self.icons.paint_name(&self.ctx, ui.painter(), m, mark, p.muted);
            }
            if let Some(g) = trailing {
                ui.painter().galley(Pos2::new(right - g.size().x, y + (title_h - g.size().y) / 2.0), g, p.muted);
            }
            y += title_h + 1.0;
            if !row.subtitle.is_empty() {
                let font = if row.bold { theme::semibold(13.0) } else { FontId::proportional(13.0) };
                let g = elide(ui, &row.subtitle, font, p.text, right - x);
                let h = g.size().y;
                ui.painter().galley(Pos2::new(x, y), g, p.text);
                y += h + 1.0;
            }
            if !row.detail.is_empty() {
                let g = elide(ui, &row.detail, FontId::proportional(12.5), p.muted, right - x);
                ui.painter().galley(Pos2::new(x, y), g, p.muted);
            }
            if r.clicked() {
                self.active_list = Some(list.to_string());
                let on_box = check_box.zip(r.interact_pointer_pos()).is_some_and(|(b, pos)| b.contains(pos));
                match row.checked {
                    Some(checked) if on_box => self.events.push(Event::Toggle { id: row.id.clone(), value: !checked }),
                    _ => self.events.push(Event::Select { list: list.to_string(), id: row.id.clone() }),
                }
            }
            if r.double_clicked() || r.triple_clicked() {
                self.events.push(Event::Activate { list: list.to_string(), id: row.id.clone() });
            }
        }
    }

    /// The list Up/Down and Enter act on: the last clicked one, else the list column's first list.
    fn keyboard_list<'s>(&self, screen: &'s Screen) -> Option<(&'s str, &'s [Row])> {
        let all = [&screen.list, &screen.sidebar, &screen.detail];
        let lists = all.into_iter().flat_map(|c| c.blocks.iter().chain(&c.footer)).filter_map(|b| match b {
            Block::List { id, rows, .. } => Some((id.as_str(), rows.as_slice())),
            _ => None,
        });
        let lists: Vec<_> = lists.collect();
        if let Some(active) = &self.active_list {
            if let Some(found) = lists.iter().find(|(id, _)| id == active) {
                return Some(*found);
            }
        }
        screen.list.blocks.iter().find_map(|b| match b {
            Block::List { id, rows, .. } => Some((id.as_str(), rows.as_slice())),
            _ => None,
        })
    }

    /// Move the keyboard list's selection by `step`; false when there is no list to move in.
    pub fn step_list(&mut self, screen: &Screen, step: isize) -> bool {
        let Some((list, rows)) = self.keyboard_list(screen) else { return false };
        if rows.is_empty() {
            return false;
        }
        let current = rows.iter().position(|r| r.selected);
        let next = match current {
            Some(i) => (i as isize + step).clamp(0, rows.len() as isize - 1) as usize,
            None if step > 0 => 0,
            None => rows.len() - 1,
        };
        if Some(next) != current {
            let id = rows[next].id.clone();
            self.events.push(Event::Select { list: list.to_string(), id: id.clone() });
            self.scroll_to = Some(id);
        }
        self.active_list = Some(list.to_string());
        true
    }

    /// Open the keyboard list's selected row (Enter).
    pub fn activate_list(&mut self, screen: &Screen) -> bool {
        let Some((list, rows)) = self.keyboard_list(screen) else { return false };
        let Some(row) = rows.iter().find(|r| r.selected) else { return false };
        self.events.push(Event::Activate { list: list.to_string(), id: row.id.clone() });
        true
    }

    /// A file card: radius 12, 1 px border, icon, name and size, its actions at the right. Clicking the card
    /// sends `Event::Click(card id)`.
    pub fn card(&mut self, ui: &mut Ui, card: &Card) {
        let p = self.p;
        let width = ui.available_width().min(380.0);
        let accent = self.accent();
        let inner = ui.scope_builder(egui::UiBuilder::new().sense(Sense::click()), |ui| {
            ui.set_max_width(width);
            Frame::new()
                .fill(p.surface)
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(theme::RADIUS_CARD)
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(width - 24.0);
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                        let name = if card.icon.is_empty() { "file" } else { card.icon.as_str() };
                        self.icon(ui.painter(), rect.shrink(2.0), name, accent);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.add(egui::Label::new(RichText::new(&card.title).size(13.5).color(p.text)).truncate());
                            if !card.subtitle.is_empty() {
                                ui.add(egui::Label::new(RichText::new(&card.subtitle).size(12.0).color(p.muted)).truncate());
                            }
                        });
                        if !card.actions.is_empty() {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                for b in card.actions.iter().rev() {
                                    self.button(ui, b, false, 28.0);
                                }
                            });
                        }
                    });
                });
        });
        let r = inner.response;
        let title = card.title.clone();
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &title));
        if r.clicked() {
            self.events.push(Event::Click(card.id.clone()));
        }
    }

    // ----- forms and text ---------------------------------------------------------------

    fn form(&mut self, ui: &mut Ui, fields: &mut [Field]) {
        let p = self.p;
        let side = ui.available_width() >= 360.0;
        ui.spacing_mut().item_spacing.y = 10.0;
        for field in fields.iter_mut() {
            if let FieldKind::Note { text } = &field.kind {
                ui.horizontal(|ui| {
                    if side {
                        ui.add_space(118.0);
                    }
                    ui.add(egui::Label::new(RichText::new(text.as_str()).size(12.5).color(p.muted)).wrap());
                });
                continue;
            }
            if side {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(110.0, 28.0), Sense::hover());
                    let g = elide(ui, &field.label, FontId::proportional(13.0), p.muted, 106.0);
                    ui.painter().galley(Pos2::new(rect.left(), rect.center().y - g.size().y / 2.0), g, p.muted);
                    ui.add_space(0.0);
                    self.field(ui, field);
                });
            } else {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(RichText::new(field.label.as_str()).size(12.5).color(p.muted));
                    self.field(ui, field);
                });
            }
        }
    }

    fn field(&mut self, ui: &mut Ui, field: &mut Field) {
        let p = self.p;
        let id = field.id.clone();
        let label = field.label.clone();
        let date = matches!(field.kind, FieldKind::Date { .. });
        match &mut field.kind {
            FieldKind::Text { value, placeholder, multiline, secret } => {
                let edit = if *multiline { TextEdit::multiline(value).desired_rows(4) } else { TextEdit::singleline(value) };
                let r = ui.add(
                    edit.id(egui::Id::unique(("pane-field", &id)))
                        .password(*secret)
                        .hint_text(placeholder.as_str())
                        .margin(Margin::symmetric(8, 5))
                        .desired_width(f32::INFINITY),
                );
                let role = if *multiline { Role::MultilineTextInput } else if *secret { Role::PasswordInput } else { Role::TextInput };
                r.widget_info(|| WidgetInfo::labeled(role, true, &label));
                if r.changed() {
                    self.events.push(Event::Text { id, value: value.clone() });
                }
            }
            FieldKind::Choice { options, selected } => {
                let mut chosen = None;
                let current = options.get(*selected).cloned().unwrap_or_default();
                let combo = egui::ComboBox::from_id_salt(("pane-choice", &id)).selected_text(current).width(ui.available_width().min(320.0)).show_ui(ui, |ui| {
                    for (i, option) in options.iter().enumerate() {
                        if ui.selectable_label(i == *selected, option).clicked() {
                            chosen = Some(i);
                        }
                    }
                });
                combo.response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &label));
                if let Some(index) = chosen.filter(|i| i != selected) {
                    *selected = index;
                    self.events.push(Event::Segment { id, index });
                }
            }
            FieldKind::Toggle { value } => {
                let (rect, r) = ui.allocate_exact_size(Vec2::new(40.0, 22.0), Sense::click());
                let on = *value;
                r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, &label));
                let track = if on { self.info.accent } else { p.separator };
                ui.painter().rect_filled(rect, CornerRadius::same(11), track);
                let knob = if on { rect.right() - 11.0 } else { rect.left() + 11.0 };
                ui.painter().circle_filled(Pos2::new(knob, rect.center().y), 8.0, Color32::WHITE);
                if r.clicked() {
                    *value = !on;
                    self.events.push(Event::Toggle { id, value: !on });
                }
            }
            FieldKind::Date { value } | FieldKind::Time { value } => {
                let mut text = self.drafts.get(&id).cloned().unwrap_or_else(|| value.clone());
                let invalid = self.drafts.contains_key(&id);
                let mut edit = TextEdit::singleline(&mut text)
                    .id(egui::Id::unique(("pane-field", &id)))
                    .hint_text(if date { "YYYY-MM-DD" } else { "HH:MM" })
                    .margin(Margin::symmetric(8, 5))
                    .desired_width(if date { 120.0 } else { 72.0 });
                if invalid {
                    edit = edit.text_color(p.error);
                }
                let r = ui.add(edit);
                r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &label));
                if invalid {
                    ui.painter().rect_stroke(r.rect, theme::RADIUS_FIELD, Stroke::new(1.0, p.error), egui::StrokeKind::Inside);
                }
                if r.changed() {
                    let valid = if date { valid_date(&text) } else { valid_time(&text) };
                    if valid {
                        self.drafts.remove(&id);
                        *value = text.clone();
                        self.events.push(Event::Value { id, value: text });
                    } else {
                        self.drafts.insert(id, text);
                    }
                }
            }
            FieldKind::Note { .. } => {}
        }
    }

    fn editor(&mut self, ui: &mut Ui, input: &mut TextInput, rows: u32, mono: bool) {
        let label = if input.placeholder.is_empty() { tr("Text") } else { input.placeholder.clone() };
        let font = if mono { egui::TextStyle::Monospace } else { egui::TextStyle::Body };
        let r = ui.add(
            TextEdit::multiline(&mut input.value)
                .id(egui::Id::unique(("pane-editor", &input.id)))
                .hint_text(input.placeholder.as_str())
                .font(font)
                .margin(Margin::symmetric(10, 8))
                .desired_rows(rows.max(3) as usize)
                .desired_width(f32::INFINITY),
        );
        r.widget_info(|| WidgetInfo::labeled(Role::MultilineTextInput, true, &label));
        if r.changed() {
            self.events.push(Event::Text { id: input.id.clone(), value: input.value.clone() });
        }
    }

    /// A one-line input with its buttons at the right (composer): Enter sends `Event::Submit(id)`.
    fn input(&mut self, ui: &mut Ui, input: &mut TextInput, buttons: &[Button]) {
        let p = self.p;
        let label = if input.placeholder.is_empty() { tr("Message") } else { input.placeholder.clone() };
        let row = Vec2::new(ui.available_width(), 40.0);
        ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for b in buttons.iter().rev() {
                self.button(ui, b, false, 36.0);
            }
            let id = egui::Id::unique(("pane-input", &input.id));
            let r = Frame::new()
                .fill(p.field)
                .corner_radius(theme::capsule(36.0))
                .inner_margin(Margin::symmetric(14, 6))
                .show(ui, |ui| {
                    ui.add(
                        TextEdit::singleline(&mut input.value)
                            .id(id)
                            .frame(Frame::NONE)
                            .margin(Margin::ZERO)
                            .align(Align2::LEFT_CENTER)
                            .min_size(Vec2::new(0.0, 24.0))
                            .hint_text(input.placeholder.as_str())
                            .desired_width(f32::INFINITY),
                    )
                })
                .inner;
            r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &label));
            if r.changed() {
                self.events.push(Event::Text { id: input.id.clone(), value: input.value.clone() });
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                self.events.push(Event::Submit(input.id.clone()));
                r.request_focus();
            }
        });
    }

    // ----- chat ---------------------------------------------------------------------------

    fn chat(&mut self, ui: &mut Ui, bubbles: &[Bubble]) {
        let p = self.p;
        let (soft, on) = self.soft();
        let accent = self.accent();
        let other = if p.dark { Color32::from_rgb(0x2f, 0x2f, 0x32) } else { Color32::from_rgb(0xf2, 0xf2, 0xf4) };
        let max_w = (ui.available_width() * 0.72).max(220.0);
        ui.spacing_mut().item_spacing.y = 6.0;
        for b in bubbles {
            if b.system {
                ui.vertical_centered(|ui| ui.add(egui::Label::new(RichText::new(&b.text).size(12.0).color(p.muted)).wrap()));
                continue;
            }
            let layout = if b.mine { Layout::right_to_left(Align::Min) } else { Layout::left_to_right(Align::Min) };
            ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 0.0), layout, |ui| {
                ui.vertical(|ui| {
                    ui.set_max_width(max_w);
                    let (fill, ink) = if b.mine { (soft, on) } else { (other, p.text) };
                    let radius = if b.mine { CornerRadius { nw: 16, ne: 16, sw: 16, se: 4 } } else { CornerRadius { nw: 16, ne: 16, sw: 4, se: 16 } };
                    let has_text = !b.text.is_empty() || !b.reply_preview.is_empty() || b.attachment.is_none();
                    if has_text {
                        let frame = Frame::new().fill(fill).corner_radius(radius).inner_margin(Margin { left: 12, right: 12, top: 8, bottom: 6 }).show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            if !b.mine && !b.author.is_empty() {
                                ui.label(RichText::new(&b.author).font(theme::semibold(12.5)).color(accent));
                            }
                            if !b.reply_preview.is_empty() {
                                let quote = Frame::new().fill(p.text.gamma_multiply(0.06)).corner_radius(6).inner_margin(Margin { left: 10, right: 8, top: 4, bottom: 4 }).show(ui, |ui| {
                                    ui.add(egui::Label::new(RichText::new(&b.reply_preview).size(12.0).color(p.muted)).truncate());
                                });
                                let r = quote.response.rect;
                                ui.painter().vline(r.left() + 1.5, r.y_range().shrink(3.0), Stroke::new(3.0, accent));
                            }
                            if !b.text.is_empty() {
                                ui.add(egui::Label::new(RichText::new(&b.text).size(14.0).color(ink)).wrap().selectable(false));
                            }
                            let meta = [b.time.as_str(), b.status.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ");
                            if !meta.is_empty() {
                                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                    ui.label(RichText::new(meta).size(11.0).color(if b.mine { ink.gamma_multiply(0.7) } else { p.muted }));
                                });
                            }
                        });
                        // Clicking a bubble sends `Event::Click(bubble id)` (the app shows the message's actions).
                        if !b.id.is_empty() {
                            let r = ui.interact(frame.response.rect, ui.scope_id().with(("pane-bubble", &b.id)), Sense::click());
                            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &b.text));
                            if r.clicked() {
                                self.events.push(Event::Click(b.id.clone()));
                            }
                        }
                    }
                    if let Some(card) = &b.attachment {
                        self.card(ui, card);
                    }
                    if !b.reactions.is_empty() {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for reaction in &b.reactions {
                                Frame::new().fill(p.field).corner_radius(theme::RADIUS_CHIP).inner_margin(Margin::symmetric(6, 2)).show(ui, |ui| {
                                    ui.label(RichText::new(reaction).size(12.5));
                                });
                            }
                        });
                    }
                });
            });
        }
    }

    // ----- rich text ------------------------------------------------------------------------

    /// Paragraphs with headings, lists, tasks, quotes, code and rules; `scale` enlarges or shrinks the type (wall).
    pub fn rich(&mut self, ui: &mut Ui, id: &str, paragraphs: &[Paragraph], scale: f32) {
        let p = self.p;
        let accent = self.accent();
        ui.spacing_mut().item_spacing.y = 4.0 * scale;
        for para in paragraphs {
            let indent = f32::from(para.indent) * 18.0 * scale;
            let body = 14.0 * scale;
            match &para.kind {
                ParagraphKind::Heading(level) => {
                    let size = match level {
                        0 | 1 => 22.0,
                        2 => 18.0,
                        3 => 15.5,
                        _ => 14.0,
                    } * scale;
                    ui.add_space(4.0 * scale);
                    self.spans(ui, &para.spans, size, true, false, p.text);
                }
                ParagraphKind::Paragraph => self.spans(ui, &para.spans, body, false, false, p.text),
                ParagraphKind::Bullet | ParagraphKind::Numbered(_) => {
                    let marker = match &para.kind {
                        ParagraphKind::Numbered(n) => format!("{n}."),
                        _ => "•".into(),
                    };
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0 * scale;
                        ui.add_space(indent);
                        ui.label(RichText::new(marker).size(body).color(p.muted));
                        self.spans(ui, &para.spans, body, false, false, p.text);
                    });
                }
                ParagraphKind::Task { index, checked } => {
                    let (index, checked) = (*index, *checked);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0 * scale;
                        ui.add_space(indent);
                        let size = 15.0 * scale;
                        let (rect, r) = ui.allocate_exact_size(Vec2::new(size, body * 1.3), Sense::click());
                        let text: String = para.spans.iter().map(|s| s.text.as_str()).collect();
                        r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, checked, &text));
                        let b = Rect::from_center_size(rect.center(), Vec2::splat(size));
                        if checked {
                            ui.painter().rect_filled(b, 3.0 * scale, accent);
                            self.icons.paint(ui.painter(), b.shrink(2.0 * scale), Icon::Check, if p.dark { p.bg } else { Color32::WHITE });
                        } else {
                            let color = if r.hovered() { accent } else { p.muted };
                            ui.painter().rect_stroke(b, 3.0 * scale, Stroke::new(1.4, color), egui::StrokeKind::Inside);
                        }
                        if r.clicked() {
                            self.events.push(Event::Task { id: id.to_string(), index, checked: !checked });
                        }
                        self.spans(ui, &para.spans, body, false, checked, if checked { p.muted } else { p.text });
                    });
                }
                ParagraphKind::Quote => {
                    let inner = ui.horizontal_top(|ui| {
                        ui.add_space(indent + 12.0 * scale);
                        self.spans(ui, &para.spans, body, false, false, p.muted);
                    });
                    let r = inner.response.rect;
                    ui.painter().vline(r.left() + indent + 1.5, r.y_range(), Stroke::new(3.0, p.separator));
                }
                ParagraphKind::Code => {
                    let text: String = para.spans.iter().map(|s| s.text.as_str()).collect();
                    Frame::new().fill(p.field).corner_radius(theme::RADIUS_FIELD).inner_margin(Margin::same((8.0 * scale) as i8)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(egui::Label::new(RichText::new(text).font(FontId::monospace(13.0 * scale)).color(p.text)).wrap().selectable(true));
                    });
                }
                ParagraphKind::Rule => {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 13.0 * scale), Sense::hover());
                    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, p.line));
                }
            }
        }
    }

    /// One paragraph's runs, wrapped; link runs send `Event::Link`.
    fn spans(&mut self, ui: &mut Ui, spans: &[Span], size: f32, bold_all: bool, strike_all: bool, color: Color32) {
        let p = self.p;
        let accent = self.accent();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for s in spans {
                let mut rt = RichText::new(&s.text).size(size).color(color);
                if s.bold || bold_all {
                    rt = rt.font(theme::semibold(size));
                }
                if s.italic {
                    rt = rt.italics();
                }
                if s.strike || strike_all {
                    rt = rt.strikethrough();
                }
                if s.code {
                    rt = rt.font(FontId::monospace(size * 0.92)).background_color(p.field);
                }
                match &s.link {
                    Some(link) => {
                        let r = ui.add(egui::Label::new(rt.color(accent).underline()).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
                        let name = s.text.clone();
                        r.widget_info(|| WidgetInfo::labeled(Role::Link, true, &name));
                        if r.clicked() {
                            self.events.push(Event::Link(link.clone()));
                        }
                    }
                    None => {
                        ui.add(egui::Label::new(rt).wrap());
                    }
                }
            }
        });
    }

    fn empty(&mut self, ui: &mut Ui, icon: &str, title: &str, text: &str, button: Option<&Button>) {
        let p = self.p;
        let space = ((ui.available_height() - 180.0) / 2.0).clamp(24.0, 240.0);
        ui.vertical_centered(|ui| {
            ui.add_space(space);
            if !icon.is_empty() {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                self.icon(ui.painter(), rect, icon, p.muted.gamma_multiply(0.8));
                ui.add_space(4.0);
            }
            if !title.is_empty() {
                ui.label(RichText::new(title).font(theme::semibold(16.0)).color(p.text));
            }
            if !text.is_empty() {
                ui.set_max_width(360.0);
                ui.add(egui::Label::new(RichText::new(text).size(13.0).color(p.muted)).wrap());
            }
            if let Some(b) = button {
                ui.add_space(8.0);
                let b = Button { style: if b.style == ButtonStyle::Secondary { ButtonStyle::Primary } else { b.style }, ..b.clone() };
                self.button(ui, &b, false, 36.0);
            }
        });
    }

    // ----- dialog ------------------------------------------------------------------------

    /// The model's dialog as a modal (radius 12): title, close box, blocks and the buttons at the right.
    pub fn dialog(&mut self, ctx: &egui::Context, dialog: &mut Dialog) {
        let p = self.p;
        let width = if dialog.width > 0 { dialog.width as f32 } else { 480.0 };
        let cancel = format!("{}:cancel", dialog.id);
        egui::Modal::new(egui::Id::unique(("pane-dialog", &dialog.id)))
            .frame(Frame::new().fill(p.surface).corner_radius(theme::RADIUS_CARD).inner_margin(Margin::same(20)).stroke(Stroke::new(1.0, p.line)))
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&dialog.title).font(theme::semibold(18.0)).color(p.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let close = Button::icon(&cancel, tr("Close"), "close");
                        self.button(ui, &close, false, 28.0);
                    });
                });
                ui.add_space(8.0);
                ScrollArea::vertical()
                    .id_salt(("pane-dialog-scroll", &dialog.id))
                    .max_height((ctx.content_rect().height() * 0.7).max(200.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| self.blocks(ui, &mut dialog.blocks, Area::Dialog));
                if !dialog.buttons.is_empty() {
                    ui.add_space(14.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for b in dialog.buttons.iter().rev() {
                            self.button(ui, b, false, 32.0);
                        }
                    });
                }
            });
    }
}

/// `text` on one line, cut with "…" to `width`.
pub(crate) fn elide(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = TextWrapping { max_width: width.max(1.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}

/// "YYYY-MM-DD" with a real month and day.
pub(crate) fn valid_date(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    let [y, m, d] = parts.as_slice() else { return false };
    if y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return false;
    }
    let (Ok(y), Ok(m), Ok(d)) = (y.parse::<u32>(), m.parse::<u32>(), d.parse::<u32>()) else { return false };
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&d)
}

/// "HH:MM", 00:00 to 23:59.
pub(crate) fn valid_time(text: &str) -> bool {
    let Some((h, m)) = text.split_once(':') else { return false };
    h.len() == 2 && m.len() == 2 && h.parse::<u32>().is_ok_and(|h| h < 24) && m.parse::<u32>().is_ok_and(|m| m < 60)
}

#[cfg(test)]
mod value_tests {
    use super::*;

    #[test]
    fn dates_and_times_are_validated() {
        assert!(valid_date("2026-12-20") && valid_date("2024-02-29"));
        assert!(!valid_date("2026-02-29") && !valid_date("2026-13-01") && !valid_date("2026-1-01") && !valid_date("x"));
        assert!(valid_time("09:30") && valid_time("23:59"));
        assert!(!valid_time("24:00") && !valid_time("9:30") && !valid_time("09:60"));
    }
}
