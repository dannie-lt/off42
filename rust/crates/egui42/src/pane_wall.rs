//! NOT42's wall: cards, groups and dashed connections on a dotted board. Dragging empty space pans, Ctrl+wheel
//! zooms, the wheel scrolls. A card click sends `Event::Click(card)`, a double click `Event::Activate`, dragging a
//! card `Event::CardMove` with its final position in wall points.
use super::blocks::Kit;
use super::*;
use eframe::egui::epaint::CubicBezierShape;
use eframe::egui::{Pos2, Shape};
use pane42::{WallCard, WallView};

/// Board margin around the wall's origin.
const MARGIN: f32 = 24.0;

#[derive(Default)]
pub(crate) struct WallState {
    offset: Vec2,
    zoom: Option<f32>,
    /// The card being dragged and how far it has moved (wall points).
    drag: Option<(String, Vec2)>,
}

fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// A card's paper: white cards stay the surface colour, coloured ones a soft tint of their colour.
fn card_fill(color: [u8; 3], p: &Palette) -> Color32 {
    let c = rgb(color);
    let white = color.iter().all(|v| *v >= 0xf0);
    match (white, p.dark) {
        (true, _) => p.surface,
        (false, false) => theme::mix(c, Color32::WHITE, 0.8),
        (false, true) => theme::mix(c, p.surface, 0.72),
    }
}

pub(crate) fn draw(kit: &mut Kit, ui: &mut Ui, view: &WallView) {
    let p = kit.p;
    let size = ui.available_size().max(Vec2::new(320.0, 320.0));
    let (rect, board) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let wall_label = tr("Wall");
    board.widget_info(|| WidgetInfo::labeled(Role::Canvas, true, &wall_label));
    let state = kit.walls.entry(view.id.clone()).or_default();
    let mut zoom = state.zoom.unwrap_or(if view.zoom > 0.0 { view.zoom } else { 1.0 });
    if ui.rect_contains_pointer(rect) {
        let (scroll, zoom_delta, pointer) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
        if (zoom_delta - 1.0).abs() > f32::EPSILON {
            let new = (zoom * zoom_delta).clamp(0.25, 3.0);
            if let Some(pointer) = pointer {
                // Keep the point under the pointer in place.
                let origin = rect.min + state.offset + Vec2::splat(MARGIN);
                let wall = (pointer - origin) / zoom;
                state.offset = pointer - rect.min - Vec2::splat(MARGIN) - wall * new;
            }
            zoom = new;
            state.zoom = Some(zoom);
        } else if scroll != Vec2::ZERO {
            state.offset += scroll;
        }
    }
    if board.dragged() {
        state.offset += board.drag_delta();
    }
    let origin = rect.min + state.offset + Vec2::splat(MARGIN);
    let to_screen = |x: f32, y: f32| origin + Vec2::new(x, y) * zoom;
    let painter = ui.painter_at(rect);
    // Dotted board.
    let board_fill = if p.dark { p.bg } else { Color32::from_rgb(0xfa, 0xf8, 0xf4) };
    painter.rect_filled(rect, 0.0, board_fill);
    let step = 24.0 * zoom;
    if step >= 6.0 {
        let dot = if p.dark { p.separator } else { Color32::from_rgb(0xd8, 0xd3, 0xca) };
        let start = Vec2::new((origin.x - rect.left()).rem_euclid(step), (origin.y - rect.top()).rem_euclid(step));
        let mut y = rect.top() + start.y;
        while y < rect.bottom() {
            let mut x = rect.left() + start.x;
            while x < rect.right() {
                painter.circle_filled(Pos2::new(x, y), 1.0, dot);
                x += step;
            }
            y += step;
        }
    }
    let dragging = state.drag.clone();
    let place = |card: &WallCard| -> Rect {
        let moved = dragging.as_ref().filter(|(id, _)| id == &card.id).map_or(Vec2::ZERO, |(_, d)| *d);
        Rect::from_min_size(to_screen(card.x + moved.x, card.y + moved.y), Vec2::new(card.w, card.h) * zoom)
    };
    // Groups.
    for g in &view.groups {
        let r = Rect::from_min_size(to_screen(g.x, g.y), Vec2::new(g.w, g.h) * zoom);
        let c = rgb(g.color);
        let (fill, stroke) = if p.dark { (theme::mix(c, p.bg, 0.86), theme::mix(c, p.bg, 0.5)) } else { (theme::mix(c, Color32::WHITE, 0.88), theme::mix(c, Color32::WHITE, 0.45)) };
        painter.rect(r, 12.0 * zoom, fill, Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
        painter.text(r.min + Vec2::new(14.0, 14.0) * zoom, Align2::LEFT_TOP, &g.title, theme::semibold(13.0 * zoom), if p.dark { theme::mix(c, Color32::WHITE, 0.6) } else { theme::mix(c, Color32::BLACK, 0.45) });
    }
    // Connections: dashed curves from the side of one card to the facing side of the other.
    let accent = kit.accent();
    for (a, b) in &view.connections {
        let (Some(a), Some(b)) = (view.cards.iter().find(|c| &c.id == a), view.cards.iter().find(|c| &c.id == b)) else { continue };
        let (ra, rb) = (place(a), place(b));
        let (from, to, dir) = if ra.center().x <= rb.center().x { (ra.right_center(), rb.left_center(), 1.0) } else { (ra.left_center(), rb.right_center(), -1.0) };
        let bend = ((to.x - from.x).abs() * 0.5).max(30.0 * zoom) * dir;
        let curve = CubicBezierShape::from_points_stroke([from, from + Vec2::new(bend, 0.0), to - Vec2::new(bend, 0.0), to], false, Color32::TRANSPARENT, Stroke::NONE);
        let points = curve.flatten(Some(0.5));
        painter.extend(Shape::dashed_line(&points, Stroke::new(1.6, accent), 6.0 * zoom, 4.0 * zoom));
    }
    // Cards.
    let shadow = egui::Shadow { offset: [0, 2], blur: 10, spread: 0, color: Color32::from_black_alpha(if p.dark { 90 } else { 26 }) };
    for card in &view.cards {
        let r = place(card);
        if !r.intersects(rect) {
            continue;
        }
        let response = ui.interact(r, ui.scope_id().with(("pane-wall-card", &view.id, &card.id)), Sense::click_and_drag());
        let title = card.title.clone();
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, card.selected, &title));
        let radius = 12.0 * zoom;
        painter.add(shadow.as_shape(r, radius));
        let stroke = if card.selected { Stroke::new(2.0, accent) } else { Stroke::new(1.0, p.line) };
        painter.rect(r, radius, card_fill(card.color, &p), stroke, egui::StrokeKind::Inside);
        let inner = r.shrink(14.0 * zoom);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)));
        child.set_clip_rect(inner.intersect(rect));
        child.spacing_mut().item_spacing.y = 4.0 * zoom;
        if !card.title.is_empty() {
            child.add(egui::Label::new(RichText::new(&card.title).font(theme::semibold(15.0 * zoom)).color(p.text)).truncate());
        }
        kit.rich(&mut child, &card.id, &card.body, zoom * 0.95);
        let state = kit.walls.entry(view.id.clone()).or_default();
        if response.drag_started() {
            state.drag = Some((card.id.clone(), Vec2::ZERO));
        }
        if response.dragged() {
            if let Some((_, moved)) = state.drag.as_mut().filter(|(id, _)| id == &card.id) {
                *moved += response.drag_delta() / zoom;
            }
        }
        if response.drag_stopped() {
            if let Some((_, moved)) = state.drag.take().filter(|(id, _)| id == &card.id) {
                if moved != Vec2::ZERO {
                    kit.events.push(Event::CardMove { id: view.id.clone(), card: card.id.clone(), x: card.x + moved.x, y: card.y + moved.y });
                }
            }
        }
        if response.double_clicked() || response.triple_clicked() {
            kit.events.push(Event::Activate { list: view.id.clone(), id: card.id.clone() });
        } else if response.clicked() {
            kit.events.push(Event::Click(card.id.clone()));
        }
    }
}
