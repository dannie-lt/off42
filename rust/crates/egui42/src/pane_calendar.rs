//! CAL42's views: day and week (header row, all-day banners, hour grid with timed events in lanes, the now line),
//! month (6 × 7 cells with chips) and the sidebar's mini month. Empty slots answer `Event::CalSlot`, dragging a
//! timed event `Event::CalMove`, items `Event::Click`.
use super::blocks::{elide, Kit};
use super::*;
use eframe::egui::{CornerRadius, Pos2, ScrollArea};
use pane42::{CalItem, CalMode, CalendarView, MiniMonth};
use std::collections::HashSet;

/// Height of one hour in the day and week views.
pub(crate) const HOUR_HEIGHT: f32 = 52.0;
/// Width of the hour labels at the left.
pub(crate) const GUTTER: f32 = 56.0;
const HEADER_HEIGHT: f32 = 44.0;
/// Pad above midnight so its label is not cut.
const GRID_PAD: f32 = 6.0;

#[derive(Default)]
pub(crate) struct CalState {
    /// Views already scrolled to their first hour (`<id>:<first hour>`).
    scrolled: HashSet<String>,
    /// The timed event being dragged and where the pointer grabbed it (minutes below its start).
    drag: Option<(String, f32)>,
}

fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// An event's fill: its colour mixed into the background (soft in light mode, deep in dark mode).
fn event_fill(color: Color32, p: &Palette) -> Color32 {
    if p.dark {
        theme::mix(color, p.bg, 0.62)
    } else {
        theme::mix(color, Color32::WHITE, 0.78)
    }
}

pub(crate) fn draw(kit: &mut Kit, ui: &mut Ui, view: &CalendarView) {
    match view.mode {
        CalMode::Month => month(kit, ui, view),
        CalMode::Day | CalMode::Week => timed(kit, ui, view),
    }
}

fn timed(kit: &mut Kit, ui: &mut Ui, view: &CalendarView) {
    let p = kit.p;
    let accent = kit.accent();
    let width = ui.available_width();
    let columns = view.columns.len().max(1);
    let col_w = (width - GUTTER) / columns as f32;
    // Header: the day names, today in the accent.
    let (header, _) = ui.allocate_exact_size(Vec2::new(width, HEADER_HEIGHT), Sense::hover());
    let painter = ui.painter();
    for (i, c) in view.columns.iter().enumerate() {
        let rect = Rect::from_min_size(Pos2::new(header.left() + GUTTER + i as f32 * col_w, header.top()), Vec2::new(col_w, HEADER_HEIGHT));
        let (font, color) = if c.today { (theme::semibold(13.5), accent) } else { (theme::semibold(13.5), if c.weekend { p.muted } else { p.text }) };
        let g = elide(ui, &c.label, font, color, col_w - 8.0);
        painter.galley(rect.center() - g.size() / 2.0, g, color);
        if i > 0 {
            painter.vline(rect.left(), rect.y_range(), Stroke::new(1.0, p.line));
        }
    }
    painter.hline(header.x_range(), header.bottom() - 0.5, Stroke::new(1.0, p.line));
    let column_at = |x: f32, left: f32| -> Option<usize> {
        let i = ((x - left - GUTTER) / col_w).floor();
        (i >= 0.0 && (i as usize) < view.columns.len()).then_some(i as usize)
    };
    // All-day row: banners spanning their days.
    let rows = view.all_day.iter().map(|i| i.lane + 1).max().unwrap_or(0).max(1);
    let row_h = 22.0;
    let (all_day, all_day_r) = ui.allocate_exact_size(Vec2::new(width, rows as f32 * row_h + 8.0), Sense::click());
    all_day_r.widget_info(|| WidgetInfo::labeled(Role::Grid, true, "All-day"));
    for i in 1..view.columns.len() {
        ui.painter().vline(all_day.left() + GUTTER + i as f32 * col_w, all_day.y_range(), Stroke::new(1.0, p.line));
    }
    ui.painter().hline(all_day.x_range(), all_day.bottom() - 0.5, Stroke::new(1.0, p.line));
    if all_day_r.clicked() {
        if let Some(col) = all_day_r.interact_pointer_pos().and_then(|pos| column_at(pos.x, all_day.left())) {
            kit.events.push(Event::CalSlot { id: view.id.clone(), date: view.columns[col].date.clone(), minute: None });
        }
    }
    for item in &view.all_day {
        let left = all_day.left() + GUTTER + item.column as f32 * col_w + 2.0;
        let rect = Rect::from_min_size(Pos2::new(left, all_day.top() + 4.0 + item.lane as f32 * row_h), Vec2::new(item.span.max(1) as f32 * col_w - 4.0, row_h - 3.0));
        banner(kit, ui, item, rect);
    }
    // Hour grid.
    let mut area = ScrollArea::vertical().id_salt(("pane-cal", &view.id)).auto_shrink([false, false]);
    let key = format!("{}:{}", view.id, view.first_hour);
    if !kit.cal.scrolled.contains(&key) {
        area = area.vertical_scroll_offset(view.first_hour.min(23) as f32 * HOUR_HEIGHT);
        kit.cal.scrolled.insert(key);
    }
    area.show(ui, |ui| {
        let (grid, grid_r) = ui.allocate_exact_size(Vec2::new(width, 24.0 * HOUR_HEIGHT + 2.0 * GRID_PAD), Sense::click());
        grid_r.widget_info(|| WidgetInfo::labeled(Role::Grid, true, "Hours"));
        let top = grid.top() + GRID_PAD;
        let y_of = |minute: f32| top + minute / 60.0 * HOUR_HEIGHT;
        let painter = ui.painter().clone();
        for (i, c) in view.columns.iter().enumerate() {
            let x = grid.left() + GUTTER + i as f32 * col_w;
            let rect = Rect::from_x_y_ranges(x..=x + col_w, grid.y_range());
            if c.today {
                painter.rect_filled(rect, 0.0, theme::mix(p.bg, accent, if p.dark { 0.07 } else { 0.04 }));
            } else if c.weekend {
                painter.rect_filled(rect, 0.0, p.text.gamma_multiply(0.015));
            }
            if i > 0 {
                painter.vline(x, grid.y_range(), Stroke::new(1.0, p.line));
            }
        }
        painter.vline(grid.left() + GUTTER, grid.y_range(), Stroke::new(1.0, p.line));
        for h in 0..=24u32 {
            let y = y_of(h as f32 * 60.0);
            painter.hline(grid.left() + GUTTER - 4.0..=grid.right(), y, Stroke::new(1.0, p.line));
            if let Some(label) = view.hour_labels.get(h as usize).filter(|_| h < 24) {
                painter.text(Pos2::new(grid.left() + GUTTER - 8.0, y), Align2::RIGHT_CENTER, label, FontId::proportional(11.0), p.muted);
            }
        }
        if let Some((col, minute)) = view.now {
            if (col as usize) < view.columns.len() {
                let x = grid.left() + GUTTER + col as f32 * col_w;
                let y = y_of(minute as f32);
                painter.hline(x..=x + col_w, y, Stroke::new(2.0, accent));
                painter.circle_filled(Pos2::new(x, y), 4.0, accent);
            }
        }
        if grid_r.clicked() {
            if let Some(pos) = grid_r.interact_pointer_pos() {
                if let Some(col) = column_at(pos.x, grid.left()) {
                    let minute = (((pos.y - top) / HOUR_HEIGHT * 60.0).max(0.0) as u32 / 30 * 30).min(23 * 60 + 30);
                    kit.events.push(Event::CalSlot { id: view.id.clone(), date: view.columns[col].date.clone(), minute: Some(minute) });
                }
            }
        }
        for item in &view.timed {
            if item.column as usize >= view.columns.len() {
                continue;
            }
            let lanes = item.lanes.max(1) as f32;
            let lane_w = col_w / lanes;
            let x = grid.left() + GUTTER + item.column as f32 * col_w + item.lane as f32 * lane_w + 2.0;
            let end = item.end_minute.max(item.start_minute + 15);
            let rect = Rect::from_min_max(Pos2::new(x, y_of(item.start_minute as f32) + 1.0), Pos2::new(x + lane_w - 4.0, y_of(end as f32) - 1.0));
            let r = ui.interact(rect, ui.scope_id().with(("pane-cal-item", &item.id)), Sense::click_and_drag());
            let title = item.title.clone();
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &title));
            if r.drag_started() {
                let press = ui.input(|i| i.pointer.press_origin()).or_else(|| r.interact_pointer_pos());
                let grab = press.map_or(0.0, |pos| (pos.y - rect.top()) / HOUR_HEIGHT * 60.0);
                kit.cal.drag = Some((item.id.clone(), grab));
            }
            let dragging = kit.cal.drag.as_ref().filter(|(id, _)| id == &item.id).map(|(_, grab)| *grab);
            let mut target = None;
            if let (Some(grab), Some(pos)) = (dragging, r.interact_pointer_pos().or_else(|| ui.ctx().pointer_latest_pos())) {
                let duration = end - item.start_minute;
                let col = column_at(pos.x, grid.left()).unwrap_or(item.column as usize);
                let raw = (pos.y - top) / HOUR_HEIGHT * 60.0 - grab;
                let minute = ((raw / 15.0).round() * 15.0).clamp(0.0, (1440 - duration.min(1440)) as f32) as u32;
                target = Some((col, minute));
            }
            if let Some((col, minute)) = target {
                // The event stays dimmed in place; a copy follows the pointer.
                timed_block(kit, ui, item, rect, 0.35);
                let gx = grid.left() + GUTTER + col as f32 * col_w + 2.0;
                let ghost = Rect::from_min_size(Pos2::new(gx, y_of(minute as f32) + 1.0), Vec2::new(col_w - 4.0, rect.height()));
                timed_block(kit, ui, item, ghost, 1.0);
                if r.drag_stopped() {
                    kit.cal.drag = None;
                    if col != item.column as usize || minute != item.start_minute {
                        kit.events.push(Event::CalMove { id: view.id.clone(), item: item.id.clone(), date: view.columns[col].date.clone(), minute });
                    }
                }
            } else {
                timed_block(kit, ui, item, rect, 1.0);
            }
            if r.clicked() {
                kit.events.push(Event::Click(item.id.clone()));
            }
        }
    });
}

/// A timed event: rounded block on its soft colour with a 3 px bar in the event colour at the left.
fn timed_block(kit: &mut Kit, ui: &Ui, item: &CalItem, rect: Rect, alpha: f32) {
    let p = kit.p;
    let color = rgb(item.color);
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, event_fill(color, &p).gamma_multiply(alpha));
    let bar = Rect::from_min_max(rect.min, Pos2::new(rect.left() + 3.0, rect.bottom()));
    painter.rect_filled(bar, CornerRadius { nw: 6, sw: 6, ne: 0, se: 0 }, color.gamma_multiply(alpha));
    if item.selected {
        painter.rect_stroke(rect, 6.0, Stroke::new(1.5, color), egui::StrokeKind::Inside);
    }
    let ink = p.text.gamma_multiply(alpha);
    let clip = painter.with_clip_rect(rect.shrink(1.0));
    let width = rect.width() - 14.0;
    let title = elide(ui, &item.title, theme::semibold(12.0), ink, width);
    let h = title.size().y;
    clip.galley(Pos2::new(rect.left() + 8.0, rect.top() + 4.0), title, ink);
    if !item.subtitle.is_empty() && rect.height() > 34.0 {
        let sub = elide(ui, &item.subtitle, FontId::proportional(11.5), ink, width);
        clip.galley(Pos2::new(rect.left() + 8.0, rect.top() + 5.0 + h), sub, ink);
    }
}

/// An all-day banner or a month chip; clicking sends `Event::Click(item id)`.
fn banner(kit: &mut Kit, ui: &mut Ui, item: &CalItem, rect: Rect) {
    let p = kit.p;
    let r = ui.interact(rect, ui.scope_id().with(("pane-cal-banner", &item.id)), Sense::click());
    let title = item.title.clone();
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &title));
    let color = rgb(item.color);
    let fill = event_fill(color, &p);
    ui.painter().rect_filled(rect, 4.0, if r.hovered() { theme::mix(fill, color, 0.12) } else { fill });
    ui.painter().rect_filled(Rect::from_min_max(rect.min, Pos2::new(rect.left() + 3.0, rect.bottom())), CornerRadius { nw: 4, sw: 4, ne: 0, se: 0 }, color);
    if item.selected {
        ui.painter().rect_stroke(rect, 4.0, Stroke::new(1.5, color), egui::StrokeKind::Inside);
    }
    let g = elide(ui, &item.title, FontId::proportional(11.5), p.text, rect.width() - 12.0);
    ui.painter().galley(Pos2::new(rect.left() + 7.0, rect.center().y - g.size().y / 2.0), g, p.text);
    if r.clicked() {
        kit.events.push(Event::Click(item.id.clone()));
    }
}

fn month(kit: &mut Kit, ui: &mut Ui, view: &CalendarView) {
    let p = kit.p;
    let accent = kit.accent();
    let (soft, _) = kit.soft();
    let size = ui.available_size().max(Vec2::new(280.0, 320.0));
    let (area, _) = ui.allocate_exact_size(size, Sense::hover());
    let head = 30.0;
    let cell_w = area.width() / 7.0;
    for (i, name) in view.weekdays.iter().enumerate().take(7) {
        let center = Pos2::new(area.left() + (i as f32 + 0.5) * cell_w, area.top() + head / 2.0);
        ui.painter().text(center, Align2::CENTER_CENTER, name, theme::semibold(12.0), p.muted);
    }
    ui.painter().hline(area.x_range(), area.top() + head - 0.5, Stroke::new(1.0, p.line));
    let rows = view.cells.len().div_ceil(7).max(1);
    let cell_h = (area.height() - head) / rows as f32;
    let chips_fit = (((cell_h - 30.0) / 20.0).floor().max(0.0)) as usize;
    for (i, cell) in view.cells.iter().enumerate() {
        let (row, col) = (i / 7, i % 7);
        let rect = Rect::from_min_size(Pos2::new(area.left() + col as f32 * cell_w, area.top() + head + row as f32 * cell_h), Vec2::new(cell_w, cell_h));
        let r = ui.interact(rect, ui.scope_id().with(("pane-cal-cell", &view.id, i)), Sense::click());
        let date = cell.date.clone();
        r.widget_info(|| WidgetInfo::selected(Role::Cell, true, cell.selected, &date));
        if cell.selected {
            ui.painter().rect_filled(rect.shrink(1.0), 0.0, soft.gamma_multiply(0.45));
        } else if r.hovered() {
            ui.painter().rect_filled(rect.shrink(1.0), 0.0, p.hover.gamma_multiply(0.5));
        }
        if col > 0 {
            ui.painter().vline(rect.left(), rect.y_range(), Stroke::new(1.0, p.line));
        }
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.line));
        let number = Pos2::new(rect.left() + 18.0, rect.top() + 14.0);
        if cell.today {
            ui.painter().circle_filled(number, 11.0, accent);
            ui.painter().text(number, Align2::CENTER_CENTER, &cell.label, theme::semibold(12.0), if p.dark { p.bg } else { Color32::WHITE });
        } else {
            let color = if cell.in_month { p.text } else { p.muted.gamma_multiply(0.6) };
            ui.painter().text(number, Align2::CENTER_CENTER, &cell.label, FontId::proportional(12.0), color);
        }
        if r.clicked() {
            kit.events.push(Event::CalSlot { id: view.id.clone(), date: cell.date.clone(), minute: None });
        }
        let mut chips: Vec<&CalItem> = view.chips.iter().filter(|c| c.column as usize == i).collect();
        chips.sort_by_key(|c| c.lane);
        let shown = chips.len().min(chips_fit);
        for (k, chip) in chips.iter().take(shown).enumerate() {
            let chip_rect = Rect::from_min_size(Pos2::new(rect.left() + 4.0, rect.top() + 28.0 + k as f32 * 20.0), Vec2::new(cell_w - 8.0, 18.0));
            banner(kit, ui, chip, chip_rect);
        }
        let more = cell.more as usize + chips.len() - shown;
        if more > 0 {
            let pos = Pos2::new(rect.left() + 8.0, rect.top() + 28.0 + shown as f32 * 20.0 + 8.0);
            if pos.y < rect.bottom() - 4.0 {
                ui.painter().text(pos, Align2::LEFT_CENTER, format!("+{more}"), FontId::proportional(11.5), p.muted);
            } else {
                ui.painter().text(Pos2::new(rect.right() - 8.0, rect.top() + 14.0), Align2::RIGHT_CENTER, format!("+{more}"), FontId::proportional(11.5), p.muted);
            }
        }
    }
}

/// The sidebar's month: title with previous/next, weekday initials and 42 days; today filled in the accent, the
/// chosen day outlined. A day sends `Event::Click("<id>:<date>")`.
pub(crate) fn mini(kit: &mut Kit, ui: &mut Ui, month: &MiniMonth) {
    let p = kit.p;
    let accent = kit.accent();
    ui.horizontal(|ui| {
        ui.label(RichText::new(&month.title).font(theme::semibold(14.0)).color(p.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for b in [&month.next, &month.prev] {
                if !b.id.is_empty() {
                    let b = Button { style: ButtonStyle::Icon, ..b.clone() };
                    kit.button(ui, &b, false, 26.0);
                }
            }
        });
    });
    let width = ui.available_width();
    let cell = (width / 7.0).min(32.0);
    let left = ui.cursor().left() + (width - cell * 7.0) / 2.0;
    let (head, _) = ui.allocate_exact_size(Vec2::new(width, 20.0), Sense::hover());
    for (i, name) in month.weekdays.iter().enumerate().take(7) {
        ui.painter().text(Pos2::new(left + (i as f32 + 0.5) * cell, head.center().y), Align2::CENTER_CENTER, name, FontId::proportional(11.0), p.muted);
    }
    let rows = month.cells.len().div_ceil(7);
    let (grid, _) = ui.allocate_exact_size(Vec2::new(width, rows as f32 * cell), Sense::hover());
    for (i, c) in month.cells.iter().enumerate() {
        let center = Pos2::new(left + ((i % 7) as f32 + 0.5) * cell, grid.top() + ((i / 7) as f32 + 0.5) * cell);
        let rect = Rect::from_center_size(center, Vec2::splat(cell));
        let r = ui.interact(rect, ui.scope_id().with(("pane-mini", &month.id, i)), Sense::click());
        let date = c.date.clone();
        r.widget_info(|| WidgetInfo::selected(Role::Button, true, c.selected, &date));
        let radius = (cell / 2.0 - 2.0).min(13.0);
        let ink = if c.today {
            ui.painter().circle_filled(center, radius, accent);
            if p.dark { p.bg } else { Color32::WHITE }
        } else {
            if c.selected {
                ui.painter().circle_stroke(center, radius, Stroke::new(1.5, accent));
            } else if r.hovered() {
                ui.painter().circle_filled(center, radius, p.hover);
            }
            if c.in_month { p.text } else { p.muted.gamma_multiply(0.6) }
        };
        let font = if c.today || c.selected { theme::semibold(12.0) } else { FontId::proportional(12.0) };
        ui.painter().text(center, Align2::CENTER_CENTER, &c.label, font, ink);
        if r.clicked() {
            kit.events.push(Event::Click(format!("{}:{}", month.id, c.date)));
        }
    }
}
