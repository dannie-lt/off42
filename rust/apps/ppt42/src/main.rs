#![cfg_attr(windows, windows_subsystem = "windows")]
use ppt42_core::Presentation;
use suite42_app::office::{edit_slide_text, presentation_encode, presentation_open, slide_text, DeckSource};
use std::path::Path;
use suite42_app::slides::{chart_ui, outline, rich, scene, show_markup, show_overview, show_settings};
mod slide_images;
#[cfg(windows)]
mod slide_pdf;
use show_settings::ShowSettings;
const EXPORT_PDF: u16 = 78;
const THEME: u16 = 82;
const ANIMATION: u16 = 83;
const ANIMATE_EARLIER: u16 = 84;
const ANIMATE_LATER: u16 = 85;
const PRINT_LAYOUT: u16 = 79;
const PDF_LAYOUTS: [&str; 3] = ["Slides", "Notes Pages", "Handouts"];
const HANDOUT_COUNTS: [&str; 6] = ["1", "2", "3", "4", "6", "9"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlideLayout {
    Slides,
    Notes,
    Handouts(usize),
}

#[derive(Clone, Copy)]
struct SlideOutput {
    layout: SlideLayout,
    hidden: bool,
}

impl Default for SlideOutput {
    fn default() -> Self {
        Self { layout: SlideLayout::Slides, hidden: false }
    }
}

impl SlideOutput {
    fn from_choices(values: &[String]) -> Result<Self, String> {
        let [layout, hidden, count] = values else {
            return Err("Invalid presentation layout".into());
        };
        if !matches!(hidden.as_str(), "No" | "Yes") || !HANDOUT_COUNTS.contains(&count.as_str()) {
            return Err("Invalid presentation layout".into());
        }
        let layout = match layout.as_str() {
            "Slides" => SlideLayout::Slides,
            "Notes Pages" => SlideLayout::Notes,
            "Handouts" => SlideLayout::Handouts(count.parse().map_err(|_| "Invalid handout count")?),
            _ => return Err("Invalid presentation layout".into()),
        };
        Ok(Self { layout, hidden: hidden == "Yes" })
    }

    fn request(self, title: &'static str) -> suite42_app::InputRequest {
        let (layout, count) = match self.layout {
            SlideLayout::Slides => (PDF_LAYOUTS[0], 6),
            SlideLayout::Notes => (PDF_LAYOUTS[1], 6),
            SlideLayout::Handouts(count) => (PDF_LAYOUTS[2], count),
        };
        suite42_app::InputRequest {
            title,
            fields: vec![
                ("Layout", layout.into()),
                ("Include hidden slides", if self.hidden { "Yes" } else { "No" }.into()),
                ("Handouts:", count.to_string()),
            ],
        }
    }
}
fn object_point(o: &ppt42_core::SlideObject, x: f64, y: f64) -> suite42_app::Point {
    let cx = o.x + o.width / 2.0;
    let cy = o.y + o.height / 2.0;
    let (sin, cos) = o.rotation_degrees.rem_euclid(360.0).to_radians().sin_cos();
    suite42_app::Point {
        x: cx + cos * (x - cx) - sin * (y - cy),
        y: cy + sin * (x - cx) + cos * (y - cy),
    }
}

fn object_local_point(o: &ppt42_core::SlideObject, p: suite42_app::Point) -> suite42_app::Point {
    let cx = o.x + o.width / 2.0;
    let cy = o.y + o.height / 2.0;
    let (sin, cos) = o.rotation_degrees.rem_euclid(360.0).to_radians().sin_cos();
    suite42_app::Point {
        x: cx + cos * (p.x - cx) + sin * (p.y - cy),
        y: cy - sin * (p.x - cx) + cos * (p.y - cy),
    }
}

fn resize_object(o: &mut ppt42_core::SlideObject, start: suite42_app::Point, end: suite42_app::Point) {
    let (sin, cos) = o.rotation_degrees.rem_euclid(360.0).to_radians().sin_cos();
    let (dx, dy) = (end.x - start.x, end.y - start.y);
    let width = (o.width + cos * dx + sin * dy).max(1.0);
    let height = (o.height - sin * dx + cos * dy).max(1.0);
    let (dw, dh) = (width - o.width, height - o.height);
    o.x += (cos * dw - sin * dh - dw) / 2.0;
    o.y += (sin * dw + cos * dh - dh) / 2.0;
    o.width = width;
    o.height = height;
}
fn adjust_shape_handle(object: &mut ppt42_core::SlideObject, index: usize, point: suite42_app::Point) {
    let point = object_local_point(object, point);
    if let Some(preset) = &object.preset {
        object.preset = Some(preset.drag_handle(
            index,
            ppt42_core::geometry::Point {
                x: point.x - object.x,
                y: point.y - object.y,
            },
            object.width,
            object.height,
        ));
    }
}
struct Ppt {
    pending: Option<(u64, ppt42_core::SaveState)>,
    next_save: u64,
    deck: Presentation,
    source: Option<DeckSource>,
    selected_object: Option<u64>,
    selected_objects: Vec<u64>,
    drag: Option<Drag>,
    rubber_band: Option<(suite42_app::Point, suite42_app::Point, bool)>,
    presenting: bool,
    show: Option<Show>,
    print_layout: SlideOutput,
    rich_edit_object: Option<u64>,
    rich_draft: Option<ppt42_core::SlideObject>,
    pending_word:Option<(ppt42_core::SlideObject,ppt42_core::SlideObject)>,
    rich_selection: (usize, usize),
    pending_command: Option<u16>,
}
struct Show {
    started: std::time::Instant,
    since: std::time::Instant,
    previous: Option<usize>,
    paused: Option<std::time::Instant>,
    transition_ms: u32,
    windowed: bool,
    rehearsal: bool,
    blank: Option<(bool, std::time::Instant)>,
    digits: String,
    settings: ShowSettings,
    markup: show_markup::Markup,
    overview: Option<show_overview::Overview>,
    /// Click groups of the current slide's animations that have started.
    step: usize,
    step_since: std::time::Instant,
    /// The current group is shown finished (after stepping backwards).
    step_complete: bool,
}
impl Show {
    fn new(now: std::time::Instant, windowed: bool) -> Self {
        Self {
            started: now,
            since: now,
            previous: None,
            paused: None,
            transition_ms: 0,
            windowed,
            rehearsal: false,
            blank: None,
            digits: String::new(),
            settings: ShowSettings::default(),
            markup: show_markup::Markup::default(),
            overview: None,
            step: 0,
            step_since: now,
            step_complete: false,
        }
    }

    fn reveal(&mut self, now: std::time::Instant) -> bool {
        if let Some((_, started)) = self.blank.take() {
            if self.paused.is_none() {
                self.since += now.saturating_duration_since(started);
            }
            true
        } else {
            false
        }
    }
}
enum Drag {
    Move(suite42_app::Point, Vec<ppt42_core::SlideObject>),
    Resize(suite42_app::Point, ppt42_core::SlideObject),
    ShapeHandle(usize, ppt42_core::SlideObject),
}
impl Ppt {
    fn shown_slides(&self, settings: ShowSettings) -> impl DoubleEndedIterator<Item = usize> + '_ {
        self.deck.slides().iter().enumerate().filter_map(move |(index, slide)| {
            (settings.show_hidden || !slide.hidden).then_some(index)
        })
    }

    fn next_shown_slide(&self, settings: ShowSettings) -> Option<usize> {
        let current = self.deck.current();
        self.shown_slides(settings).find(|&index| index > current).or_else(|| {
            if settings.looped { self.shown_slides(settings).next() } else { None }
        })
    }

    fn advance_show(&mut self, now: std::time::Instant, settings: ShowSettings) -> Result<(), String> {
        let current = self.deck.current();
        match self.next_shown_slide(settings) {
            Some(index) if index == current => {
                if let Some(show) = self.show.as_mut() {
                    show.since = now;
                }
            }
            Some(index) => self.show_move(index, now)?,
            None => self.stop_show(),
        }
        Ok(())
    }

    fn stop_show(&mut self) {
        self.presenting = false;
        self.show = None;
    }

    fn rich_object(&self) -> Result<ppt42_core::SlideObject, String> {
        if let Some(object) = &self.rich_draft {
            return Ok(object.clone());
        }
        let id = self
            .rich_edit_object
            .ok_or("No text object is being edited")?;
        self.deck.slides()[self.deck.current()]
            .objects
            .iter()
            .find(|o| o.id == id)
            .cloned()
            .ok_or("Text object no longer exists".into())
    }
    fn save_rich_document(&mut self, doc: &doc42_core::rich::RichDocument) -> Result<(), String> {
        let mut object = self.rich_object()?;
        rich::update_object(&mut object, doc)?;
        self.rich_draft = Some(object);
        Ok(())
    }
    fn finish_rich(&mut self, commit: bool) -> Result<(), String> {
        let draft = self.rich_draft.take();
        self.rich_edit_object = None;
        if commit {
            if let Some(object) = draft {
                self.deck.update_object(object)?;
            }
        }
        Ok(())
    }
    fn format_rich_selection(&mut self, id: u16) -> Result<(), String> {
        let object = self.rich_object()?;
        let mut doc = rich::document(&object)?;
        let (paragraph, range, mut style, selection) =
            rich::selection_style(&doc, self.rich_selection)?;
        match id {
            59 => style.bold = !style.bold,
            60 => style.italic = !style.italic,
            61 => style.underline = !style.underline,
            _ => return Err("Unknown formatting action".into()),
        }
        doc.apply_text_style(paragraph, range, style, selection)
            .map_err(|e| e.to_string())?;
        self.save_rich_document(&doc)
    }
    fn format_rich_font(&mut self, font: suite42_app::FontChoice) -> Result<(), String> {
        let object = self.rich_object()?;
        let mut doc = rich::document(&object)?;
        let (p, range, mut style, selection) = rich::selection_style(&doc, self.rich_selection)?;
        style.font = font.family;
        style.size_half_points = (font.points * 2.0).round().clamp(2.0, 1024.0) as u16;
        style.bold = font.bold;
        style.italic = font.italic;
        style.underline = font.underline;
        style.color =
            Some((font.color[0] as u32) << 16 | (font.color[1] as u32) << 8 | font.color[2] as u32);
        doc.apply_text_style(p, range, style, selection)
            .map_err(|e| e.to_string())?;
        self.save_rich_document(&doc)
    }
    fn format_rich_paragraph(&mut self, id: u16) -> Result<(), String> {
        use doc42_core::rich::{Alignment, Block, ListMarker, Selection};
        let object = self.rich_object()?;
        let mut doc = rich::document(&object)?;
        let start = doc
            .position_from_utf16(self.rich_selection.0.min(self.rich_selection.1))
            .map_err(|e| e.to_string())?;
        let end = doc
            .position_from_utf16(self.rich_selection.0.max(self.rich_selection.1))
            .map_err(|e| e.to_string())?;
        if start.paragraph != end.paragraph {
            return Err("Select within one paragraph".into());
        }
        let mut style = doc
            .state()
            .blocks
            .iter()
            .find_map(|b| match b {
                Block::Paragraph(p) if p.id == start.paragraph => Some(p.style.clone()),
                _ => None,
            })
            .ok_or("Paragraph missing")?;
        match id {
            43 => style.alignment = Alignment::Left,
            44 => style.alignment = Alignment::Center,
            45 => style.alignment = Alignment::Right,
            62 => {
                style.list = if style.list.is_some() {
                    None
                } else {
                    Some(ListMarker {
                        id: 1,
                        level: 0,
                        numbered: false,
                    })
                }
            }
            _ => return Err("Unknown paragraph action".into()),
        };
        doc.set_paragraph_style(
            start.paragraph,
            style,
            Selection {
                anchor: Some(start),
                focus: Some(end),
            },
        )
        .map_err(|e| e.to_string())?;
        self.save_rich_document(&doc)
    }
    fn pptx_source(&self) -> Option<&ppt42_core::pptx::Source> { self.source.as_ref()?.pptx() }
    fn odp_source(&self) -> Option<&ppt42_core::odp::Source> { self.source.as_ref()?.odp() }

    fn new(deck: Presentation) -> Self {
        Self {
            deck,
            source: None,
            pending: None,
            next_save: 0,
            selected_object: None,
            selected_objects: Vec::new(),
            rubber_band: None,
            drag: None,
            presenting: false,
            show: None,
            print_layout: SlideOutput::default(),
            rich_edit_object: None,
            rich_draft: None,
            pending_word:None,
            rich_selection: (0, 0),
            pending_command: None,
        }
    }
}
impl Ppt {
    fn selected_chart(&self) -> Option<&ppt42_core::chart::Chart> {
        let id = self.selected_object?;
        self.deck.slides()[self.deck.current()].objects.iter().find(|o| o.id == id)?.chart.as_ref()
    }
    fn show_move(&mut self, index: usize, now: std::time::Instant) -> Result<(), String> {
        let old = self.deck.current();
        let show = self.show.get_or_insert_with(|| Show::new(now, false));
        show.reveal(now);
        show.digits.clear();
        if index == old {
            return Ok(());
        }
        let paused = show.paused.is_some();
        show.step = 0;
        show.step_since = now;
        show.step_complete = false;
        self.deck.select(index)?;
        show.markup.moved_slide();
        let timing = self.deck.slides()[index].timing;
        show.since = now;
        show.previous = (!paused && timing.transition != ppt42_core::Transition::Cut).then_some(old);
        show.paused = paused.then_some(now);
        show.transition_ms = show.previous.map_or(0, |_| timing.duration_ms);
        Ok(())
    }
    fn show_tick(&mut self, now: std::time::Instant) -> bool {
        if !self.presenting {
            self.show = None;
            return false;
        }
        let Some(show) = &mut self.show else {
            return false;
        };
        if show.paused.is_some() || show.blank.is_some() || show.overview.is_some() {
            return false;
        }
        let animations = &self.deck.slides()[self.deck.current()].animations;
        if !show.step_complete
            && !animations.is_empty()
            && now.saturating_duration_since(show.step_since).as_millis()
                <= u128::from(ppt42_core::animation::group_length(animations, show.step)) + 50
        {
            return true;
        }
        let timing = self.deck.slides()[self.deck.current()].timing;
        let elapsed = now.saturating_duration_since(show.since).as_millis();
        if show.previous.is_some() && elapsed < u128::from(timing.duration_ms) {
            return true;
        }
        if show.previous.take().is_some() {
            return true;
        }
        if timing
            .advance_ms
            .is_some_and(|ms| elapsed >= u128::from(ms) + u128::from(show.transition_ms))
        {
            let settings = show.settings;
            let _ = self.advance_show(now, settings);
            return true;
        }
        false
    }
    fn show_event(
        &mut self,
        event: suite42_app::CanvasEvent,
        now: std::time::Instant,
    ) -> Result<(), String> {
        use suite42_app::CanvasEvent::*;
        if let Some(overview) = self.show.as_mut().and_then(|show| show.overview.take()) {
            return self.overview_event(overview, event, now);
        }
        let Some(show) = self.show.as_mut() else {
            return Ok(());
        };
        let settings = show.settings;
        if matches!(event, Key { code: 71, modifiers: 0 }) && show.blank.is_none() {
            let indices = self.shown_slides(settings).collect();
            if let Some(mut overview) = show_overview::Overview::new(indices, self.deck.current(), now) {
                self.load_overview(&mut overview)?;
                let show = self.show.as_mut().ok_or("Presentation already ended")?;
                show.markup.moved_slide();
                show.overview = Some(overview);
            }
            return Ok(());
        }
        if show.markup.handle(event, self.deck.current(), show.blank.is_some()) {
            return Ok(());
        }
        match event {
            Key { code: 27, .. } if !show.digits.is_empty() => show.digits.clear(),
            Key { code: 27 | 81, .. } => self.stop_show(),
            Key { code: code @ (48..=57 | 96..=105), .. } => {
                if show.digits.len() < 3 {
                    let digit = if code >= 96 { code - 96 } else { code - 48 };
                    show.digits.push(char::from(b'0' + digit as u8));
                }
            }
            Key { code: 8, .. } if !show.digits.is_empty() => {
                show.digits.pop();
            }
            Key { code: 66 | 87 | 188 | 190, .. } => {
                if !show.reveal(now) {
                    let white = matches!(event, Key { code: 87 | 188, .. });
                    show.markup.moved_slide();
                    show.blank = Some((white, now));
                }
            }
            Key { code: 19, .. } | Key { code: 80, modifiers: 2 } if show.blank.is_none() => {
                if let Some(paused) = show.paused.take() {
                    show.since += now.saturating_duration_since(paused);
                } else {
                    show.paused = Some(now);
                }
            }
            Key { code: 13, .. } if !show.digits.is_empty() => {
                let number = std::mem::take(&mut show.digits).parse::<usize>().ok();
                if let Some(index) = number.and_then(|n| n.checked_sub(1)) {
                    let next = self.shown_slides(settings).find(|&candidate| candidate >= index);
                    if let Some(next) = next {
                        self.show_move(next, now)?;
                    }
                }
            }
            Key { code: 35 | 36, .. } => {
                let target = if matches!(event, Key { code: 36, .. }) {
                    self.shown_slides(settings).next()
                } else {
                    self.shown_slides(settings).next_back()
                };
                if let Some(index) = target {
                    self.show_move(index, now)?;
                }
            }
            Key { code: 13 | 39 | 40 | 32 | 34 | 78, .. } | PointerUp(_) => {
                if !show.reveal(now) {
                    let clicks = ppt42_core::animation::clicks(&self.deck.slides()[self.deck.current()].animations);
                    if show.step < clicks {
                        show.step += 1;
                        show.step_since = now;
                        show.step_complete = false;
                    } else {
                        self.advance_show(now, settings)?;
                    }
                }
            }
            Key { code: 8 | 37 | 38 | 33, .. } => {
                if show.reveal(now) {
                    return Ok(());
                }
                if show.step > 0 {
                    show.step -= 1;
                    show.step_complete = true;
                    return Ok(());
                }
                let current = self.deck.current();
                let previous = self.shown_slides(settings).rfind(|&index| index < current);
                if let Some(index) = previous {
                    self.show_move(index, now)?;
                    // Returning to a slide shows it as it was left: every animation finished.
                    let clicks = ppt42_core::animation::clicks(&self.deck.slides()[index].animations);
                    if let Some(show) = self.show.as_mut() {
                        show.step = clicks;
                        show.step_complete = true;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn load_overview(&self, overview: &mut show_overview::Overview) -> Result<(), String> {
        overview.load(|index| {
            let _scene = self.scene_for(index, false).ok_or("Could not render slide thumbnail")?;
            let size = show_overview::THUMBNAIL;
            #[cfg(windows)]
            {
                let rgb = win42::render_scene_rgb(_scene, (720.0, 405.0), size)?;
                Ok(rgb.chunks_exact(3).flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255]).collect())
            }
            #[cfg(not(windows))]
            Ok(vec![255; (size.0 * size.1 * 4) as usize])
        })
    }
    fn overview_event(
        &mut self, mut overview: show_overview::Overview, event: suite42_app::CanvasEvent,
        now: std::time::Instant,
    ) -> Result<(), String> {
        use show_overview::Outcome;
        let page = overview.page();
        let outcome = overview.handle(event);
        let loaded = if matches!(outcome, Outcome::Stay) && page != overview.page() {
            self.load_overview(&mut overview)
        } else {
            Ok(())
        };
        let show = self.show.as_mut().ok_or("Presentation already ended")?;
        if matches!(outcome, Outcome::Stay) && loaded.is_ok() {
            show.overview = Some(overview);
            return Ok(());
        }
        if show.paused.is_none() {
            show.since += now.saturating_duration_since(overview.opened);
        }
        loaded?;
        match outcome {
            Outcome::Jump(index) => self.show_move(index, now)?,
            Outcome::End => self.stop_show(),
            _ => {}
        }
        Ok(())
    }
    fn selection(&self) -> Vec<u64> {
        let slide = &self.deck.slides()[self.deck.current()];
        let mut ids = self
            .selected_objects
            .iter()
            .copied()
            .filter(|id| slide.objects.iter().any(|o| o.id == *id))
            .collect::<Vec<_>>();
        if ids.is_empty() {
            if let Some(id) = self.selected_object {
                if slide.objects.iter().any(|o| o.id == id) {
                    ids.push(id);
                }
            }
        }
        ids
    }
    fn pointer_down(&mut self, p: suite42_app::Point, add: bool) {
        let selected = self.selection();
        if !add && selected.len() == 1 {
            if let Some(object) = self.deck.slides()[self.deck.current()]
                .objects
                .iter()
                .find(|o| o.id == selected[0])
            {
                if let Some(preset) = &object.preset {
                    if let Some(index) = preset
                        .handles(object.width, object.height)
                        .iter()
                        .position(|h| {
                            let q = object_point(object, object.x + h.x, object.y + h.y);
                            (p.x - q.x).abs() <= 7.0 && (p.y - q.y).abs() <= 7.0
                        })
                    {
                        self.drag = Some(Drag::ShapeHandle(index, object.clone()));
                        self.rubber_band = None;
                        return;
                    }
                }
            }
            if let Some(object) = self.deck.slides()[self.deck.current()]
                .objects
                .iter()
                .find(|o| {
                    o.id == selected[0] && {
                        let handle = object_point(o, o.x + o.width, o.y + o.height);
                        (p.x - handle.x).abs() <= 7.0 && (p.y - handle.y).abs() <= 7.0
                    }
                })
                .cloned()
            {
                self.drag = Some(Drag::Resize(p, object));
                self.rubber_band = None;
                return;
            }
        }
        let object = self.deck.slides()[self.deck.current()]
            .objects
            .iter()
            .rev()
            .find(|o| {
                let p = object_local_point(o, p);
                p.x >= o.x && p.x <= o.x + o.width && p.y >= o.y && p.y <= o.y + o.height
            })
            .cloned();
        if let Some(object) = object {
            let mut selection = selected;
            let members = if let Some(group) = object.group_id {
                self.deck.slides()[self.deck.current()]
                    .objects
                    .iter()
                    .filter(|o| o.group_id == Some(group))
                    .map(|o| o.id)
                    .collect::<Vec<_>>()
            } else {
                vec![object.id]
            };
            if add {
                if selection.contains(&object.id) {
                    selection.retain(|id| !members.contains(id));
                    self.selected_object = selection.last().copied();
                    self.selected_objects = selection;
                    self.drag = None;
                    return;
                }
                for id in members {
                    if !selection.contains(&id) {
                        selection.push(id);
                    }
                }
            } else if !selection.contains(&object.id) {
                selection = members;
            }
            self.selected_object = Some(object.id);
            self.selected_objects = selection.clone();
            let objects = self.deck.slides()[self.deck.current()]
                .objects
                .iter()
                .filter(|o| selection.contains(&o.id))
                .cloned()
                .collect();
            self.drag = Some(Drag::Move(p, objects));
            self.rubber_band = None;
        } else {
            if !add {
                self.selected_object = None;
                self.selected_objects.clear();
            }
            self.drag = None;
            self.rubber_band = Some((p, p, add));
        }
    }
    fn slide_size_points(&self) -> Option<(f64, f64)> {
        if let Some(source) = self.odp_source() {
            source.size_points()
        } else {
            Some(self.pptx_source().map(|source| source.size_points()).unwrap_or((720.0, 405.0)))
        }
    }
    fn scene_for(&self, index: usize, show_selection: bool) -> Option<suite42_app::CanvasScene> {
        self.scene_with(index, show_selection, None)
    }
    /// Animation states of the current slide while presenting.
    fn show_visuals(&self) -> Option<std::collections::HashMap<u64, ppt42_core::animation::Visual>> {
        let show = self.show.as_ref().filter(|_| self.presenting)?;
        let slide = &self.deck.slides()[self.deck.current()];
        if slide.animations.is_empty() {
            return None;
        }
        let now = show.paused.unwrap_or_else(std::time::Instant::now);
        let elapsed = now.saturating_duration_since(show.step_since).as_millis() as u64;
        let elapsed = if show.step_complete { u64::MAX / 2 } else { elapsed };
        Some(ppt42_core::animation::visuals(&slide.animations, show.step, elapsed, |id| {
            slide.objects.iter().find(|o| o.id == id).map_or(405.0, |o| 405.0 - o.y + 20.0)
        }))
    }
    fn scene_with(
        &self,
        index: usize,
        show_selection: bool,
        visuals: Option<&std::collections::HashMap<u64, ppt42_core::animation::Visual>>,
    ) -> Option<suite42_app::CanvasScene> {
        use suite42_app::{CanvasScene, Point, SceneItem};
        let slide = &self.deck.slides()[index];
        let decorations = scene::decorations(self.source.as_ref(), slide);
        let mut items = scene::background_and_text(slide, self.deck.theme(), self.source.as_ref());
        for (editable, original) in decorations
            .iter()
            .map(|o| (false, o))
            .chain(slide.objects.iter().map(|o| (true, o)))
        {
            let original=if editable&&index==self.deck.current(){self.rich_draft.as_ref().filter(|draft|draft.id==original.id).unwrap_or(original)}else{original};
            let o = self
                .drag
                .as_ref()
                .filter(|_| editable && show_selection && index == self.deck.current())
                .and_then(|drag| match drag {
                    Drag::Move(_, objects) => objects.iter().find(|o| o.id == original.id),
                    Drag::Resize(_, object) | Drag::ShapeHandle(_, object)
                        if object.id == original.id =>
                    {
                        Some(object)
                    }
                    _ => None,
                })
                .unwrap_or(original);
            let visual = visuals.filter(|_| editable).and_then(|v| v.get(&o.id)).copied();
            if visual.is_some_and(|v| v.hidden()) {
                continue;
            }
            let moved;
            let o = match visual.filter(|v| v.dy != 0.0 || v.scale != 1.0) {
                Some(v) => {
                    let mut c = o.clone();
                    c.x += o.width * (1.0 - v.scale) / 2.0;
                    c.y += o.height * (1.0 - v.scale) / 2.0 + v.dy;
                    c.width *= v.scale;
                    c.height *= v.scale;
                    moved = c;
                    &moved
                }
                None => o,
            };
            let object_start = items.len();
            let selected = editable && show_selection && self.selection().contains(&o.id);
            let handles = selected && self.selection().len() == 1;
            let _ = scene::draw_object(&mut items, o, selected, handles);
            if let Some(opacity) = visual.map(|v| v.opacity).filter(|v| *v < 1.0) {
                let children = items.split_off(object_start);
                items.push(SceneItem::OpacityLayer {
                    bounds: suite42_app::CanvasRect { x: 0.0, y: 0.0, width: 720.0, height: 405.0 },
                    opacity: (opacity * 255.0).round().clamp(0.0, 255.0) as u8,
                    items: children,
                });
            }
        }
        if show_selection {
            if let Some((a, b, _)) = self.rubber_band {
                items.push(SceneItem::Path {
                    points: vec![
                        Point { x: a.x, y: a.y },
                        Point { x: b.x, y: a.y },
                        Point { x: b.x, y: b.y },
                        Point { x: a.x, y: b.y },
                    ],
                    color: [0, 100, 220],
                    closed: true,
                });
            }
        }
        Some(CanvasScene {
            viewport: suite42_app::Viewport::default(),
            items,
        })
    }
}
impl suite42_app::App for Ppt {
    fn supports_new(&self) -> bool {
        true
    }
    fn new_document(&mut self) -> Result<(), String> {
        *self = Self::new(Presentation::new());
        Ok(())
    }
    /// The start window's templates are the deck themes of the core (the six built-in themes).
    fn templates(&self) -> Vec<suite42_app::start::TemplateCard> {
        ppt42_core::theme::BUILT_IN
            .iter()
            .map(|(name, ..)| suite42_app::start::TemplateCard {
                id: (*name).into(),
                title: suite42_app::localization::text(name),
                description: suite42_app::localization::text("Theme"),
                detail: String::new(),
            })
            .collect()
    }
    /// A 16:9 thumbnail in the theme's colours: background, title and subtitle lines, the first accents.
    fn template_preview(&self, id: &str) -> Option<suite42_app::start::TemplatePreview> {
        let theme = ppt42_core::theme::Theme::built_in(id)?;
        let (w, h) = (160usize, 90usize);
        let mut rgba = vec![0u8; w * h * 4];
        let mut fill = |x0: usize, y0: usize, rw: usize, rh: usize, c: [u8; 3]| {
            for y in y0..(y0 + rh).min(h) {
                for x in x0..(x0 + rw).min(w) {
                    rgba[(y * w + x) * 4..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
        };
        fill(0, 0, w, h, theme.background());
        fill(16, 26, 100, 10, theme.text());
        fill(16, 44, 64, 6, theme.colors[2]);
        for i in 0..4 {
            fill(16 + i * 28, 66, 22, 8, theme.accent(i));
        }
        Some(suite42_app::start::TemplatePreview { width: w as u32, height: h as u32, rgba: rgba.into() })
    }
    /// A new deck with the theme already applied: no Undo step and nothing to save yet.
    fn new_from_template(&mut self, id: &str) -> Result<(), String> {
        let theme = ppt42_core::theme::Theme::built_in(id).ok_or("Choose a theme")?;
        let mut deck = Presentation::new();
        deck.set_theme(Some(theme))?;
        *self = Self::new(deck.snapshot_copy());
        Ok(())
    }
    fn supports_technical_elements(&self) -> bool {
        true
    }
    fn technical_targets(&self) -> Vec<suite42_app::TechnicalTarget> {
        self.deck.slides()[self.deck.current()]
            .objects
            .iter()
            .filter(|object| object.kind == ppt42_core::ObjectKind::Picture)
            .filter_map(|object| {
                suite42_app::TechnicalElement::from_png(&object.media).map(|mut element| {
                    element.width_mm = object.width * 25.4 / 72.0;
                    suite42_app::TechnicalTarget::new(object.id, element)
                })
            })
            .collect()
    }
    fn selected_technical_target(&self) -> Option<u64> {
        self.selected_object
    }
    fn apply_technical_element(
        &mut self,
        id: Option<u64>,
        raster: suite42_app::TechnicalRaster,
    ) -> Result<(), String> {
        let id = if let Some(id) = id {
            let mut object = self.deck.slides()[self.deck.current()]
                .objects
                .iter()
                .find(|object| object.id == id)
                .cloned()
                .ok_or("The technical object no longer exists")?;
            if suite42_app::TechnicalElement::from_png(&object.media).is_none() {
                return Err("Choose a technical object".into());
            }
            object.media = raster.png.into();
            object.width = raster.width_points;
            object.height = raster.height_points;
            self.deck.update_object(object)?;
            id
        } else {
            self.deck
                .insert_picture_sized(raster.png, raster.width_points, raster.height_points)?
        };
        self.selected_object = Some(id);
        self.selected_objects.clear();
        Ok(())
    }
    fn inline_rich_rect(&self) -> Option<suite42_app::CanvasRect> {
        let o = self.rich_draft.as_ref()?;
        Some(suite42_app::CanvasRect {
            x: o.x + 5.0,
            y: o.y + 5.0,
            width: (o.width - 10.0).max(1.0),
            height: (o.height - 10.0).max(1.0),
        })
    }
    fn finish_inline_rich(&mut self, commit: bool) -> Result<(), String> {
        self.finish_rich(commit)
    }
    fn uses_rich_edit(&self) -> bool {
        true
    }
    fn rich_text(&self) -> Option<Vec<u8>> {
        let object = self.rich_object().ok()?;
        rich::document(&object).ok()?.rich_edit_projection().ok()
    }
    fn edit_rich_text(&mut self, rtf: &[u8], selection: (usize, usize)) -> Result<(), String> {
        let object = self.rich_object()?;
        let mut doc = rich::document(&object)?;
        doc.apply_rich_edit_projection(rtf, selection)
            .map_err(|e| e.to_string())?;
        self.rich_selection = selection;
        self.save_rich_document(&doc)
    }
    fn prepare_rich_word(&mut self,native:&[u16],range:(usize,usize),replacement:&str)->Result<Vec<u8>,String>{
        self.pending_word=None;let original=self.rich_object()?;
        let word=native.get(range.0..range.1).and_then(|v|String::from_utf16(v).ok()).ok_or("Invalid word range")?;
        let doc=rich::document(&original)?;let edit=doc.prepare_word_edit(native,range,&word,replacement).map_err(|e|e.to_string())?;
        let projection=edit.projection().to_vec();let mut paragraphs=if original.paragraphs.is_empty(){original.text.replace("\r\n","\n").split('\n').map(|text|ppt42_core::RichParagraph{runs:vec![ppt42_core::RichRun{text:text.into(),style:original.text_style.clone()}],align:original.text_style.align,bullet:false}).collect::<Vec<_>>()}else{original.paragraphs.clone()};
        let paragraph=paragraphs.get_mut(edit.paragraph().checked_sub(1).ok_or("Invalid word paragraph")? as usize).ok_or("Invalid word paragraph")?;
        paragraph.runs=edit.run_texts().iter().map(|(index,text)|{let mut run=paragraph.runs.get(*index).ok_or("Invalid word run")?.clone();run.text=text.clone();Ok(run)}).collect::<Result<Vec<_>,String>>()?;
        let mut changed=original.clone();changed.text=paragraphs.iter().map(|p|p.runs.iter().map(|r|r.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n");if !original.paragraphs.is_empty(){changed.paragraphs=paragraphs;}
        self.pending_word=Some((original,changed));Ok(projection)
    }
    fn finish_rich_word(&mut self,commit:bool)->Result<(),String>{
        let(original,changed)=self.pending_word.take().ok_or("Word correction unavailable")?;
        if commit{if self.rich_object()?!=original{return Err("Text object changed before word correction".into())}self.rich_draft=Some(changed);}Ok(())
    }
    fn set_rich_selection(&mut self, selection: (usize, usize)) {
        self.rich_selection = selection;
    }
    fn rich_selection_to_restore(&self) -> Option<(usize, usize)> {
        self.rich_edit_object.map(|_| self.rich_selection)
    }
    fn canvas_pointer_modifiers(&self) -> bool {
        true
    }
    fn clipboard_request(&self, id: u16) -> Option<suite42_app::ClipboardRequest> {
        match id {
            56 => self.deck.copy_objects(&self.selection()).ok().map(|bytes| {
                suite42_app::ClipboardRequest::WriteData {
                    format: "Suite42.Presentation.Objects.v1".into(),
                    bytes,
                }
            }),
            57 => Some(suite42_app::ClipboardRequest::ReadData(
                "Suite42.Presentation.Objects.v1".into(),
            )),
            _ => None,
        }
    }
    fn clipboard_data(&mut self, id: u16, bytes: Vec<u8>) -> Result<(), String> {
        if id != 57 {
            return Err("Unknown clipboard command".into());
        }
        if (self.pptx_source().is_some() || self.odp_source().is_some())
            && Presentation::clipboard_has_groups(&bytes)?
        {
            return Err(
                "Pasting grouped objects into an existing office package is not supported yet"
                    .into(),
            );
        }
        let ids = self.deck.paste_objects(&bytes)?;
        self.selected_object = ids.last().copied();
        self.selected_objects = ids;
        Ok(())
    }
    fn presentation_size(&self) -> Option<(f64, f64)> {
        self.presenting.then_some((720.0, 405.0))
    }
    fn presentation_fullscreen(&self) -> bool {
        self.show.as_ref().is_none_or(|show| !show.windowed)
    }
    fn presentation_white_background(&self) -> bool {
        self.show.as_ref().and_then(|show| show.blank).is_some_and(|(white, _)| white)
    }
    fn presenter_view(&self) -> Option<suite42_app::PresenterView<'_>> {
        let show = self.show.as_ref().filter(|show| show.rehearsal)?;
        let current = self.deck.current();
        Some(suite42_app::PresenterView {
            position: self.shown_slides(show.settings).take_while(|&index| index <= current).count(),
            total: self.shown_slides(show.settings).count(),
            elapsed_seconds: show.started.elapsed().as_secs(),
            notes: &self.deck.slides()[current].notes,
            next: self.next_shown_slide(show.settings),
        })
    }
    fn presenter_preview(&self, index: usize) -> Option<suite42_app::CanvasScene> {
        self.scene_for(index, false)
    }
    fn end_presentation(&mut self) {
        self.stop_show();
    }
    fn print_job(&self, id: u16) -> Option<suite42_app::PrintJob> {
        if id != 40 {
            return None;
        }
        #[cfg(windows)]
        if self.print_layout.layout != SlideLayout::Slides {
            let bytes = slide_pdf::build(self, self.print_layout).ok()?;
            return Some(suite42_app::PrintJob::FitPdf(bytes.into()));
        }
        let (width, height) = self.slide_size_points()?;
        if !width.is_finite()
            || !height.is_finite()
            || width <= 0.0
            || height <= 0.0
            || width > 100000.0
            || height > 100000.0
        {
            return None;
        }
        let geometry = suite42_app::PrintGeometry {
            width_twips: (width * 20.0).round() as i32,
            height_twips: (height * 20.0).round() as i32,
            margin_left_twips: 0,
            margin_top_twips: 0,
            margin_right_twips: 0,
            margin_bottom_twips: 0,
        };
        // Fit the logical slide without distorting rotated content.
        let sx = (width / 720.0).min(height / 405.0);
        let sy = sx;
        let mut pages = Vec::new();
        for index in 0..self.deck.slides().len() {
            if self.deck.slides()[index].hidden && !self.print_layout.hidden {
                continue;
            }
            let mut scene = self.scene_for(index, false)?;
            fn scale_items(items: &mut [suite42_app::SceneItem], sx: f64, sy: f64) -> Option<()> {
                for item in items {
                    match item {
                        suite42_app::SceneItem::OpacityLayer { bounds, items, .. } => {
                            bounds.x *= sx;
                            bounds.y *= sy;
                            bounds.width *= sx;
                            bounds.height *= sy;
                            scale_items(items, sx, sy)?;
                        }
                        suite42_app::SceneItem::ClippedOffset {
                            clip,
                            offset,
                            items,
                        } => {
                            clip.x *= sx;
                            clip.y *= sy;
                            clip.width *= sx;
                            clip.height *= sy;
                            offset.x *= sx;
                            offset.y *= sy;
                            scale_items(items, sx, sy)?;
                        }
                        suite42_app::SceneItem::Transform { center, items, .. } => {
                            if (sx - sy).abs() > 1e-9 {
                                return None;
                            }
                            center.x *= sx;
                            center.y *= sy;
                            scale_items(items, sx, sy)?;
                        }
                        suite42_app::SceneItem::Rect {
                            x,
                            y,
                            width,
                            height,
                            ..
                        } => {
                            *x *= sx;
                            *y *= sy;
                            *width *= sx;
                            *height *= sy;
                        }
                        suite42_app::SceneItem::Ellipse {
                            x,
                            y,
                            width,
                            height,
                            ..
                        } => {
                            *x *= sx;
                            *y *= sy;
                            *width *= sx;
                            *height *= sy;
                        }
                        suite42_app::SceneItem::Text { x, y, .. } => {
                            *x *= sx;
                            *y *= sy;
                        }
                        suite42_app::SceneItem::TextBox {
                            x,
                            y,
                            width,
                            height,
                            font,
                            ..
                        } => {
                            *x *= sx;
                            *y *= sy;
                            *width *= sx;
                            *height *= sy;
                            font.points *= sy;
                        }
                        suite42_app::SceneItem::RichText {
                            x,
                            y,
                            width,
                            height,
                            paragraphs,
                        } => {
                            *x *= sx;
                            *y *= sy;
                            *width *= sx;
                            *height *= sy;
                            for p in paragraphs {
                                for r in &mut p.runs {
                                    r.font.points *= sy;
                                }
                            }
                        }
                        suite42_app::SceneItem::VectorPath { segments, .. } => {
                            for segment in segments {
                                segment.map_points(|p| suite42_app::Point {
                                    x: p.x * sx,
                                    y: p.y * sy,
                                });
                            }
                        }
                        suite42_app::SceneItem::Path { points, .. } => {
                            for p in points {
                                p.x *= sx;
                                p.y *= sy;
                            }
                        }
                        suite42_app::SceneItem::Image {
                            x,
                            y,
                            width,
                            height,
                            rgba,
                        } => {
                            *x *= sx;
                            *y *= sy;
                            let nw = ((*width as f64 * sx).round() as u32).clamp(1, 4096);
                            let nh = ((*height as f64 * sy).round() as u32).clamp(1, 4096);
                            let image =
                                image::RgbaImage::from_raw(*width, *height, std::mem::take(rgba))?;
                            *rgba = image::imageops::resize(
                                &image,
                                nw,
                                nh,
                                image::imageops::FilterType::Triangle,
                            )
                            .into_raw();
                            *width = nw;
                            *height = nh;
                        }
                        suite42_app::SceneItem::ImageScaled {
                            x,
                            y,
                            width,
                            height,
                            ..
                        } => {
                            *x *= sx;
                            *y *= sy;
                            *width *= sx;
                            *height *= sy;
                        }
                    }
                }
                Some(())
            }
            scale_items(&mut scene.items, sx, sy)?;
            pages.push(suite42_app::PrintPage { geometry, scene });
        }
        Some(suite42_app::PrintJob::Scenes(pages))
    }
    fn open_formats(&self) -> Vec<suite42_app::FileFormat> {
        vec![
            suite42_app::FileFormat {
                id: "pptx",
                title: "PowerPoint presentation",
                extensions: &["pptx"],
            },
            suite42_app::FileFormat {
                id: "odp",
                title: "OpenDocument presentation",
                extensions: &["odp"],
            },
            suite42_app::FileFormat {
                id: "json",
                title: "off42 slides JSON",
                extensions: &["json"],
            },
        ]
    }
    fn mark_file_action(&self) -> Option<u16> {
        Some(32)
    }
    fn file_actions(&self) -> &'static [suite42_app::FileAction] {
        &[suite42_app::FileAction {
            id: 32,
            title: "Insert Image…",
            save: false,
            extension: "png",
            format: "Images",
            pattern: "*.png;*.jpg;*.jpeg",
        }, suite42_app::FileAction {
            id: 76,
            title: "Export Outline…",
            save: true,
            extension: "rtf",
            format: "Rich Text Format",
            pattern: "*.rtf",
        }, suite42_app::FileAction {
            id: slide_images::COMMAND,
            title: "Export Slide Images…",
            save: true,
            extension: "png",
            format: "PNG filename prefix",
            pattern: "*.png",
        }, suite42_app::FileAction {
            id: EXPORT_PDF,
            title: "Export as PDF…",
            save: true,
            extension: "pdf",
            format: "PDF",
            pattern: "*.pdf",
        }]
    }
    fn file_action_uses_prefix(&self, id: u16) -> bool {
        id == slide_images::COMMAND
    }
    fn file_input_request(&self, id: u16) -> Option<suite42_app::InputRequest> {
        match id {
            76 => Some(suite42_app::InputRequest {
                title: "Export Outline",
                fields: vec![("Format", outline::Output::CHOICES[0].into())],
            }),
            slide_images::COMMAND => Some(suite42_app::InputRequest {
                title: "Export Slide Images",
                fields: vec![("Format", "PNG".into()), ("Width in pixels", "1920".into()),
                    ("Include hidden slides", "No".into())],
            }),
            EXPORT_PDF => Some(SlideOutput::default().request("Export as PDF")),
            _ => None,
        }
    }
    fn configured_file_action(&self, id: u16, values: &[String]) -> Result<suite42_app::FileAction, String> {
        let action = self.file_actions().iter().find(|action| action.id == id).copied()
            .ok_or("Unknown file action")?;
        if id == 76 && matches!(outline::Output::from_choice(values)?, outline::Output::Markdown) {
            return Ok(suite42_app::FileAction { extension: "md", format: "Markdown", pattern: "*.md", ..action });
        }
        if id == slide_images::COMMAND && slide_images::Options::parse(values)?.extension() == "jpg" {
            return Ok(suite42_app::FileAction { extension: "jpg", format: "JPEG filename prefix", pattern: "*.jpg", ..action });
        }
        Ok(action)
    }
    fn file_action_with_input(&mut self, id: u16, path: &Path, values: &[String]) -> Result<(), String> {
        if id == EXPORT_PDF {
            #[cfg(windows)]
            {
                let layout = SlideOutput::from_choices(values)?;
                if !path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("pdf")) {
                    return Err("The slide PDF filename must end in .pdf".into());
                }
                self.finish_rich(true)?;
                let bytes = slide_pdf::build(self, layout)?;
                return suite42_core::write_new(path, &bytes).map_err(|error| error.to_string());
            }
            #[cfg(not(windows))]
            return Err("Slide PDF rendering requires Windows".into());
        }
        if id == slide_images::COMMAND {
            #[cfg(windows)]
            {
                let options = slide_images::Options::parse(values)?;
                if !path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case(options.extension())) {
                    return Err("The slide image filename does not match its format".into());
                }
                self.finish_rich(true)?;
                return options.export(self, path);
            }
            #[cfg(not(windows))]
            return Err("Slide image rendering requires Windows".into());
        }
        if id != 76 {
            return self.file_action(id, path);
        }
        let format = outline::Output::from_choice(values)?;
        if !path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case(format.extension())) {
            return Err("The outline filename does not match its format".into());
        }
        self.finish_rich(true)?;
        let bytes = format.encode(&self.deck, self.pptx_source(), self.odp_source())?;
        suite42_core::write_new(path, &bytes).map_err(|error| error.to_string())
    }
    fn file_action(&mut self, id: u16, path: &Path) -> Result<(), String> {
        if id != 32 {
            return Err("Unknown file action".into());
        }
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        if bytes.len() > 16 * 1024 * 1024 {
            return Err("Image exceeds size limit".into());
        }
        scene::decode_image(&bytes)?;
        self.selected_object = Some(self.deck.insert_picture(bytes)?);
        self.selected_objects.clear();
        Ok(())
    }
    fn dialog_request(&self, id: u16) -> Option<suite42_app::DialogRequest> {
        if id == 40 {
            return Some(suite42_app::DialogRequest::Information {
                title: "Print",
                text: "Could not prepare the presentation for printing with the current layout.".into(),
            });
        }
        let object = self.selected_object.and_then(|id| {
            self.deck.slides()[self.deck.current()]
                .objects
                .iter()
                .find(|o| o.id == id)
        })?;
        match id {
            30 => Some(suite42_app::DialogRequest::Color(object.fill)),
            31 => Some(suite42_app::DialogRequest::Color(object.stroke)),
            42 => Some(suite42_app::DialogRequest::Font),
            _ => None,
        }
    }
    fn dialog_result(&mut self, id: u16, result: suite42_app::DialogResult) -> Result<(), String> {
        if id == 42 && self.rich_edit_object.is_some() {
            return match result {
                suite42_app::DialogResult::Font(font) => self.format_rich_font(font),
                _ => Err("Expected a font".into()),
            };
        }
        let object_id = self.selected_object.ok_or("Select an object")?;
        let mut object = self.deck.slides()[self.deck.current()]
            .objects
            .iter()
            .find(|o| o.id == object_id)
            .cloned()
            .ok_or("Object no longer exists")?;
        match (id, result) {
            (30, suite42_app::DialogResult::Color(color)) => object.fill = color,
            (31, suite42_app::DialogResult::Color(color)) => object.stroke = color,
            (42, suite42_app::DialogResult::Font(font)) => {
                let style = &mut object.text_style;
                style.family = font.family;
                style.points = font.points;
                style.bold = font.bold;
                style.italic = font.italic;
                style.underline = font.underline;
                style.color = font.color;
                for paragraph in &mut object.paragraphs {
                    for run in &mut paragraph.runs {
                        run.style = style.clone();
                    }
                }
            }
            _ => return Err("Unknown color action".into()),
        }
        self.deck.update_object(object)
    }
    fn input_request(&self, id: u16) -> Option<suite42_app::InputRequest> {
        let slide = &self.deck.slides()[self.deck.current()];
        match id {
            PRINT_LAYOUT => Some(self.print_layout.request("Print Layout")),
            74 => Some(suite42_app::InputRequest {
                title: "Speaker Notes",
                fields: vec![("Notes", suite42_app::to_native_text(&slide.notes))],
            }),
            72 => {
                let settings = ShowSettings::load();
                let yes_no = |value| if value { "Yes".into() } else { "No".into() };
                Some(suite42_app::InputRequest {
                    title: "Slide Show Settings",
                    fields: vec![
                        ("Loop", yes_no(settings.looped)),
                        ("Show hidden slides", yes_no(settings.show_hidden)),
                    ],
                })
            }
            68 | 69 => Some(suite42_app::InputRequest {
                title: if id == 68 {
                    "Insert shape"
                } else {
                    "Shape type"
                },
                fields: vec![(
                    "Shape",
                    self.selected_object
                        .and_then(|id| slide.objects.iter().find(|o| o.id == id))
                        .and_then(|o| o.preset.as_ref())
                        .map(|p| shape_label(&p.name))
                        .unwrap_or_else(|| shape_label("roundRect")),
                )],
            }),
            70 => self
                .selected_object
                .and_then(|id| slide.objects.iter().find(|o| o.id == id))
                .and_then(|o| o.preset.as_ref())
                .and_then(|p| {
                    let def = ppt42_core::geometry::definition(&p.name)?;
                    let values = def.adjustment_values(p);
                    Some(suite42_app::InputRequest {
                        title: "Shape adjustments",
                        fields: def
                            .adjustments
                            .iter()
                            .zip(values)
                            .enumerate()
                            .map(|(i, (_, v))| (ADJUSTMENT_LABELS[i], format!("{v:.0}")))
                            .collect(),
                    })
                }),
            66 => Some(suite42_app::InputRequest {
                title: "Slide timing and transition",
                fields: vec![
                    (
                        "Advance after milliseconds (empty = manual)",
                        slide
                            .timing
                            .advance_ms
                            .map(|v| v.to_string())
                            .unwrap_or_default(),
                    ),
                    (
                        "Transition (cut, fade, or push-left)",
                        match slide.timing.transition {
                            ppt42_core::Transition::Cut => "cut",
                            ppt42_core::Transition::PushLeft => "push-left",
                            ppt42_core::Transition::Fade => "fade",
                        }
                        .into(),
                    ),
                    (
                        "Transition duration milliseconds",
                        slide.timing.duration_ms.to_string(),
                    ),
                ],
            }),
            24 => {
                let (title, body) = slide_text(slide, self.source.as_ref());
                Some(suite42_app::InputRequest {
                    title: "Edit slide text",
                    fields: vec![("Title", title.to_owned()), ("Body", body.to_owned())],
                })
            }
            25 => self
                .selected_object
                .and_then(|id| slide.objects.iter().find(|o| o.id == id))
                .map(|o| suite42_app::InputRequest {
                    title: "Edit object text",
                    fields: vec![("Text", o.text.clone())],
                }),
            26 => self
                .selected_object
                .and_then(|id| slide.objects.iter().find(|o| o.id == id))
                .map(|o| suite42_app::InputRequest {
                    title: "Object geometry",
                    fields: vec![
                        ("X", o.x.to_string()),
                        ("Y", o.y.to_string()),
                        ("Width", o.width.to_string()),
                        ("Height", o.height.to_string()),
                        ("Rotation (degrees)", o.rotation_degrees.to_string()),
                    ],
                }),
            ANIMATION => self.selected_object.filter(|id| slide.objects.iter().any(|o| o.id == *id)).map(|id| {
                let current = slide.animations.iter().find(|a| a.object == id);
                suite42_app::InputRequest {
                    title: "Object Animation",
                    fields: vec![
                        ("Effect", current.map_or("None", |a| a.effect.label()).into()),
                        ("Start", current.map_or(ppt42_core::animation::Start::OnClick, |a| a.start).label().into()),
                        ("Duration (milliseconds)", current.map_or(500, |a| a.duration_ms).to_string()),
                        ("Delay (milliseconds)", current.map_or(0, |a| a.delay_ms).to_string()),
                    ],
                }
            }),
            THEME => Some(suite42_app::InputRequest {
                title: "Slide Theme",
                fields: vec![("Theme", self.deck.theme().map_or_else(|| "None".into(), |t| t.name.clone()))],
            }),
            chart_ui::INSERT => Some(chart_ui::request(id, &ppt42_core::chart::Chart::sample())),
            chart_ui::EDIT => self
                .selected_chart()
                .map(|chart| chart_ui::request(id, chart)),
            33 => Some(suite42_app::InputRequest {
                title: "Insert table",
                fields: vec![("Rows", "3".into()), ("Columns", "3".into())],
            }),
            65 => Some(suite42_app::InputRequest {
                title: "Rotate selected objects",
                fields: vec![("Clockwise degrees", "90".into())],
            }),
            34 => self
                .selected_object
                .and_then(|id| {
                    slide
                        .objects
                        .iter()
                        .find(|o| o.id == id && matches!(o.kind, ppt42_core::ObjectKind::Table))
                })
                .map(|_| suite42_app::InputRequest {
                    title: "Edit table cell",
                    fields: vec![
                        ("Row (1-based)", "1".into()),
                        ("Column (1-based)", "1".into()),
                        ("Text", String::new()),
                    ],
                }),
            _ => None,
        }
    }
    fn input_choices(&self, id: u16) -> Vec<(usize, Vec<String>)> {
        if id == 76 {
            vec![(0, outline::Output::CHOICES.map(str::to_owned).to_vec())]
        } else if id == slide_images::COMMAND {
            vec![(0, slide_images::FORMATS.map(str::to_owned).to_vec()),
                 (1, slide_images::WIDTHS.map(str::to_owned).to_vec()), (2, vec!["No".into(), "Yes".into()])]
        } else if matches!(id, EXPORT_PDF | PRINT_LAYOUT) {
            vec![(0, PDF_LAYOUTS.map(str::to_owned).to_vec()),
                 (1, vec!["No".into(), "Yes".into()]),
                 (2, HANDOUT_COUNTS.map(str::to_owned).to_vec())]
        } else if id == 72 {
            vec![(0, vec!["No".into(), "Yes".into()]), (1, vec!["No".into(), "Yes".into()])]
        } else if id == ANIMATION {
            vec![
                (0, std::iter::once("None".to_owned()).chain(ppt42_core::animation::EFFECTS.iter().map(|e| e.0.to_owned())).collect()),
                (1, ppt42_core::animation::STARTS.iter().map(|e| e.0.to_owned()).collect()),
            ]
        } else if id == THEME {
            vec![(0, std::iter::once("None".to_owned()).chain(ppt42_core::theme::Theme::names()).collect())]
        } else if matches!(id, chart_ui::INSERT | chart_ui::EDIT) {
            chart_ui::choices()
        } else if matches!(id, 68 | 69) {
            vec![(
                0,
                ppt42_core::geometry::catalog()
                    .iter()
                    .map(|d| shape_label(&d.name))
                    .collect(),
            )]
        } else {
            Vec::new()
        }
    }
    fn multiline_input(&self, id: u16) -> bool {
        id == 74
    }
    fn input_multiline_fields(&self, id: u16) -> Vec<usize> {
        match id {
            74 => vec![0],
            chart_ui::INSERT | chart_ui::EDIT => vec![chart_ui::DATA_FIELD],
            _ => Vec::new(),
        }
    }
    fn take_pending_command(&mut self) -> Option<u16> {
        self.pending_command.take()
    }
    fn toolbar_command_visible(&self, id: u16) -> bool {
        !matches!(id, 74 | 75 | PRINT_LAYOUT)
    }
    fn toolbar_actions(&self) -> &'static [u16] {
        &[10, 23, 68, 33, 41]
    }
    /// Speaker notes, shape adjustments and slide timing/transition are properties: the inspector applies them live.
    fn input_live(&self, id: u16) -> bool {
        matches!(id, 66 | 70 | 74)
    }
    /// Start Slide Show is the primary button (F5 on Windows and Linux).
    fn toolbar_primary(&self) -> Option<u16> {
        Some(41)
    }
    fn list_thumbnail_size(&self) -> Option<(f64, f64)> {
        Some((720.0, 405.0))
    }
    fn canvas_pages(&self) -> Vec<suite42_app::CanvasRect> {
        if self.presenting || self.show.is_some() {
            return Vec::new();
        }
        vec![suite42_app::CanvasRect { x: 0.0, y: 0.0, width: 720.0, height: 405.0 }]
    }
    fn input_action(&mut self, id: u16, values: &[String]) -> Result<(), String> {
        match id {
            PRINT_LAYOUT => {
                self.print_layout = SlideOutput::from_choices(values)?;
                Ok(())
            }
            74 if values.len() == 1 && self.enabled(id) => self.deck.set_notes(&values[0]),
            72 if values.len() == 2 && values.iter().all(|value| matches!(value.as_str(), "No" | "Yes")) => {
                ShowSettings { looped: values[0] == "Yes", show_hidden: values[1] == "Yes" }.save()
            }
            68 | 69 if values.len() == 1 => {
                let name = &ppt42_core::geometry::catalog()
                    .iter()
                    .find(|d| shape_label(&d.name) == values[0] || d.name == values[0])
                    .ok_or("Choose a shape")?
                    .name;
                let preset = ppt42_core::geometry::Preset::new(name)?;
                if id == 68 {
                    self.selected_object = Some(self.deck.insert_preset(preset)?);
                    self.selected_objects.clear();
                    Ok(())
                } else {
                    let id = self.selected_object.ok_or("Select a shape")?;
                    let mut object = self.deck.slides()[self.deck.current()]
                        .objects
                        .iter()
                        .find(|o| o.id == id && o.preset.is_some())
                        .cloned()
                        .ok_or("Select a preset shape")?;
                    object.preset = Some(preset);
                    self.deck.update_object(object)
                }
            }
            70 => {
                let id = self.selected_object.ok_or("Select a shape")?;
                let mut object = self.deck.slides()[self.deck.current()]
                    .objects
                    .iter()
                    .find(|o| o.id == id)
                    .cloned()
                    .ok_or("Select a shape")?;
                let preset = object.preset.as_mut().ok_or("Select a preset shape")?;
                let def = ppt42_core::geometry::definition(&preset.name).ok_or("Unknown shape")?;
                if values.len() != def.adjustments.len() {
                    return Err("Invalid adjustment count".into());
                }
                let values = values
                    .iter()
                    .map(|s| {
                        s.trim()
                            .parse::<i32>()
                            .map_err(|_| "Invalid shape adjustment")
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                preset.adjustments.clear();
                for ((name, _), value) in def.adjustments.iter().zip(values) {
                    preset.adjustments.insert(name.clone(), value);
                }
                self.deck.update_object(object)
            }
            66 if values.len() == 3 => {
                let advance_ms = if values[0].trim().is_empty() {
                    None
                } else {
                    Some(
                        values[0]
                            .trim()
                            .parse()
                            .map_err(|_| "Invalid advance time")?,
                    )
                };
                let transition = match values[1].trim().to_ascii_lowercase().as_str() {
                    "cut" => ppt42_core::Transition::Cut,
                    "push-left" => ppt42_core::Transition::PushLeft,
                    "fade" => ppt42_core::Transition::Fade,
                    _ => return Err("Use cut, fade, or push-left".into()),
                };
                let duration_ms = values[2]
                    .trim()
                    .parse()
                    .map_err(|_| "Invalid transition duration")?;
                if self.odp_source().is_some() && ![250, 500, 1000].contains(&duration_ms) {
                    return Err(
                        "ODP transition duration must be 250, 500, or 1000 milliseconds".into(),
                    );
                }
                let slide = self.deck.slides()[self.deck.current()].source_identity();
                if self
                    .pptx_source()
                    .is_some_and(|s| !s.can_edit_timing(slide))
                    || self
                        .odp_source()
                        .is_some_and(|s| !s.can_edit_timing(slide))
                {
                    return Err("This slide transition cannot be safely edited".into());
                }
                self.deck.set_timing(ppt42_core::SlideTiming {
                    advance_ms,
                    transition,
                    duration_ms,
                })
            }
            65 if values.len() == 1 => {
                let angle: f64 = values[0].parse().map_err(|_| "Invalid rotation")?;
                if !angle.is_finite() {
                    return Err("Invalid rotation".into());
                }
                let ids = self.selection();
                let slide_id = self.deck.slides()[self.deck.current()].source_identity();
                if self
                    .pptx_source()
                    .is_some_and(|s| ids.iter().any(|id| !s.can_rotate(slide_id, *id)))
                {
                    return Err("This source geometry cannot be rotated safely".into());
                }
                let mut objects = self.deck.slides()[self.deck.current()]
                    .objects
                    .iter()
                    .filter(|o| ids.contains(&o.id))
                    .cloned()
                    .collect::<Vec<_>>();
                if objects.is_empty() {
                    return Err("Select objects first".into());
                }
                let mut left = f64::INFINITY;
                let mut right = f64::NEG_INFINITY;
                let mut top = f64::INFINITY;
                let mut bottom = f64::NEG_INFINITY;
                for o in &objects {
                    for (x, y) in [
                        (o.x, o.y),
                        (o.x + o.width, o.y),
                        (o.x, o.y + o.height),
                        (o.x + o.width, o.y + o.height),
                    ] {
                        let p = object_point(o, x, y);
                        left = left.min(p.x);
                        right = right.max(p.x);
                        top = top.min(p.y);
                        bottom = bottom.max(p.y);
                    }
                }
                let (cx, cy) = ((left + right) / 2.0, (top + bottom) / 2.0);
                let (sin, cos) = angle.rem_euclid(360.0).to_radians().sin_cos();
                for o in &mut objects {
                    let (x, y) = (o.x + o.width / 2.0 - cx, o.y + o.height / 2.0 - cy);
                    o.x = cx + cos * x - sin * y - o.width / 2.0;
                    o.y = cy + sin * x + cos * y - o.height / 2.0;
                    o.rotation_degrees = (o.rotation_degrees.rem_euclid(360.0)
                        + angle.rem_euclid(360.0))
                    .rem_euclid(360.0);
                }
                self.deck.update_objects(objects)
            }
            ANIMATION if values.len() == 4 && self.enabled(id) => {
                let object = self.selected_object.ok_or("Select an object")?;
                let animation = match values[0].trim() {
                    "None" => None,
                    effect => {
                        let ms = |value: &String, name: &str| -> Result<u32, String> {
                            value.trim().parse::<u32>().ok().filter(|v| *v <= ppt42_core::animation::MAX_MS)
                                .ok_or_else(|| format!("{name} must be 0 to 60000 milliseconds"))
                        };
                        Some(ppt42_core::animation::Animation {
                            object,
                            effect: ppt42_core::animation::Effect::from_label(effect).ok_or("Choose an effect")?,
                            start: ppt42_core::animation::Start::from_label(&values[1]).ok_or("Choose when the effect starts")?,
                            duration_ms: ms(&values[2], "Duration")?,
                            delay_ms: ms(&values[3], "Delay")?,
                        })
                    }
                };
                self.deck.set_animation(object, animation)
            }
            THEME if values.len() == 1 && self.enabled(id) => {
                let theme = match values[0].trim() {
                    "None" => None,
                    name => Some(ppt42_core::theme::Theme::built_in(name).ok_or("Choose a theme")?),
                };
                self.deck.set_theme(theme)
            }
            chart_ui::INSERT => {
                let chart = chart_ui::parse(values, &ppt42_core::chart::Chart::sample())?;
                self.selected_object = Some(self.deck.insert_chart(chart)?);
                self.selected_objects.clear();
                Ok(())
            }
            chart_ui::EDIT if self.enabled(id) => {
                let id = self.selected_object.ok_or("Select a chart")?;
                let chart = chart_ui::parse(values, self.selected_chart().ok_or("Select a chart")?)?;
                self.deck.set_chart(id, chart)
            }
            33 if values.len() == 2 => {
                let rows = values[0].parse().map_err(|_| "Invalid row count")?;
                let cols = values[1].parse().map_err(|_| "Invalid column count")?;
                self.selected_object = Some(self.deck.insert_table(rows, cols)?);
                self.selected_objects.clear();
                Ok(())
            }
            34 if values.len() == 3 => {
                let row: usize = values[0]
                    .parse::<usize>()
                    .map_err(|_| "Invalid row")?
                    .checked_sub(1)
                    .ok_or("Invalid row")?;
                let column: usize = values[1]
                    .parse::<usize>()
                    .map_err(|_| "Invalid column")?
                    .checked_sub(1)
                    .ok_or("Invalid column")?;
                let id = self.selected_object.ok_or("Select a table")?;
                if let Some(source) = self.pptx_source() {
                    if values[2].contains('\n')
                        || !source.can_edit_cell(
                            self.deck.slides()[self.deck.current()].source_identity(),
                            id,
                            row,
                            column,
                        )
                    {
                        return Err("This PPTX cell cannot be edited without changing unsupported text structure".into());
                    }
                }
                if let Some(source) = self.odp_source() {
                    if values[2].contains('\n')
                        || !source.can_edit_cell(
                            self.deck.slides()[self.deck.current()].source_identity(),
                            id,
                            row,
                            column,
                        )
                    {
                        return Err("This ODP cell cannot be edited without changing unsupported text structure".into());
                    }
                }
                let mut object = self.deck.slides()[self.deck.current()]
                    .objects
                    .iter()
                    .find(|o| o.id == id)
                    .cloned()
                    .ok_or("Object no longer exists")?;
                *object
                    .cells
                    .get_mut(row)
                    .and_then(|r| r.get_mut(column))
                    .ok_or("Cell out of range")? = values[2].clone();
                self.deck.update_object(object)
            }
            24 if values.len() == 2 => edit_slide_text(&mut self.deck, self.source.as_ref(), &values[0], &values[1]),
            25 if values.len() == 1 => {
                if (self.pptx_source().is_some() || self.odp_source().is_some())
                    && values[0].contains('\n')
                {
                    return Err("Multiline PPTX text edits are not supported yet".into());
                }
                let id = self.selected_object.ok_or("Select an object")?;
                let mut object = self.deck.slides()[self.deck.current()]
                    .objects
                    .iter()
                    .find(|o| o.id == id)
                    .cloned()
                    .ok_or("Object no longer exists")?;
                object.text = values[0].clone();
                object.paragraphs.clear();
                self.deck.update_object(object)
            }
            26 if values.len() == 5 => {
                let id = self.selected_object.ok_or("Select an object")?;
                let mut object = self.deck.slides()[self.deck.current()]
                    .objects
                    .iter()
                    .find(|o| o.id == id)
                    .cloned()
                    .ok_or("Object no longer exists")?;
                let parsed = values
                    .iter()
                    .map(|v| v.parse::<f64>().map_err(|_| "Invalid geometry".to_string()))
                    .collect::<Result<Vec<_>, _>>()?;
                if parsed[4].rem_euclid(360.0) != object.rotation_degrees.rem_euclid(360.0)
                    && self.pptx_source().is_some_and(|s| {
                        !s.can_rotate(
                            self.deck.slides()[self.deck.current()].source_identity(),
                            id,
                        )
                    })
                {
                    return Err("This source geometry cannot be rotated safely".into());
                }
                object.x = parsed[0];
                object.y = parsed[1];
                object.width = parsed[2];
                object.height = parsed[3];
                object.rotation_degrees = parsed[4].rem_euclid(360.0);
                self.deck.update_object(object)
            }
            _ => Err("Invalid text input".into()),
        }
    }
    fn canvas_scene(&self) -> Option<suite42_app::CanvasScene> {
        if let Some(overview) = self.show.as_ref().and_then(|show| show.overview.as_ref()) {
            return Some(overview.scene());
        }
        if self.show.as_ref().is_some_and(|show| show.blank.is_some()) {
            return Some(suite42_app::CanvasScene::default());
        }
        let visuals = self.show_visuals();
        let mut current = self.scene_with(self.deck.current(), !self.presenting, visuals.as_ref())?;
        if let Some(show) = self.show.as_ref().filter(|_| self.presenting) {
            if let Some(previous) = show.previous {
                let now = show.paused.unwrap_or_else(std::time::Instant::now);
                let elapsed = now.saturating_duration_since(show.since).as_secs_f64();
                let duration =
                    self.deck.slides()[self.deck.current()].timing.duration_ms as f64 / 1000.0;
                let fraction = (elapsed / duration).clamp(0.0, 1.0);
                let old = self.scene_for(previous, false)?;
                let clip = suite42_app::CanvasRect {
                    x: 0.0,
                    y: 0.0,
                    width: 720.0,
                    height: 405.0,
                };
                current.items = if self.deck.slides()[self.deck.current()].timing.transition
                    == ppt42_core::Transition::Fade
                {
                    let mut layers = old.items;
                    layers.push(suite42_app::SceneItem::OpacityLayer {
                        bounds: clip,
                        opacity: (fraction * 255.0).round() as u8,
                        items: current.items,
                    });
                    layers
                } else {
                    vec![
                        suite42_app::SceneItem::ClippedOffset {
                            clip,
                            offset: suite42_app::Point {
                                x: -720.0 * fraction,
                                y: 0.0,
                            },
                            items: old.items,
                        },
                        suite42_app::SceneItem::ClippedOffset {
                            clip,
                            offset: suite42_app::Point {
                                x: 720.0 * (1.0 - fraction),
                                y: 0.0,
                            },
                            items: current.items,
                        },
                    ]
                };
            }
            show.markup.add_overlay(self.deck.current(), &mut current.items);
        }
        Some(current)
    }
    fn canvas_tracks_hover(&self) -> bool {
        self.show.as_ref().is_some_and(|show| show.blank.is_none() && show.overview.is_none() && show.markup.track_hover())
    }
    fn canvas_cursor_hidden(&self) -> bool {
        self.show.as_ref().is_some_and(|show| show.blank.is_none() && show.overview.is_none() && show.markup.hide_cursor())
    }
    fn poll_background(&mut self) -> bool {
        self.show_tick(std::time::Instant::now())
    }
    fn background_poll_ms(&self) -> u32 {
        if self.presenting
            && self
                .show
                .as_ref()
                .is_some_and(|s| (s.previous.is_some() || !s.step_complete) && s.paused.is_none() && s.blank.is_none() && s.overview.is_none())
            && (self.show.as_ref().is_some_and(|s| s.previous.is_some())
                || !self.deck.slides()[self.deck.current()].animations.is_empty())
        {
            16
        } else {
            100
        }
    }
    fn canvas_event(&mut self, event: suite42_app::CanvasEvent) -> Result<(), String> {
        use suite42_app::CanvasEvent::*;
        if self.presenting {
            return self.show_event(event, std::time::Instant::now());
        }
        match event {
            DoubleClick(p) => {
                self.pointer_down(p, false);
                self.drag = None;
                if self.selected_chart().is_some() {
                    self.pending_command = Some(chart_ui::EDIT);
                } else if self.enabled(58) {
                    self.action(58)?;
                }
            }
            PointerDown(p) => self.pointer_down(p, false),
            PointerDownModified { point, modifiers } => self.pointer_down(point, modifiers != 0),
            PointerMove(p) => {
                if let Some(drag) = self.drag.as_mut() {
                    match drag {
                        Drag::Move(start, objects) => {
                            for object in objects {
                                object.x += p.x - start.x;
                                object.y += p.y - start.y;
                            }
                            *start = p;
                        }
                        Drag::Resize(start, object) => {
                            resize_object(object, *start, p);
                            *start = p;
                        }
                        Drag::ShapeHandle(index, object) => adjust_shape_handle(object, *index, p),
                    }
                }
                if let Some((_, ref mut current, _)) = self.rubber_band {
                    *current = p;
                }
            }
            PointerUp(p) => {
                if let Some(drag) = self.drag.take() {
                    match drag {
                        Drag::Move(start, mut objects) => {
                            for object in &mut objects {
                                object.x += p.x - start.x;
                                object.y += p.y - start.y;
                            }
                            self.deck.update_objects(objects)?;
                        }
                        Drag::Resize(start, mut object) => {
                            resize_object(&mut object, start, p);
                            self.deck.update_object(object)?;
                        }
                        Drag::ShapeHandle(index, mut object) => {
                            adjust_shape_handle(&mut object, index, p);
                            self.deck.update_object(object)?;
                        }
                    }
                }
                if let Some((a, _, add)) = self.rubber_band.take() {
                    let (left, right) = (a.x.min(p.x), a.x.max(p.x));
                    let (top, bottom) = (a.y.min(p.y), a.y.max(p.y));
                    let mut ids = if add { self.selection() } else { Vec::new() };
                    for o in &self.deck.slides()[self.deck.current()].objects {
                        if [
                            (o.x, o.y),
                            (o.x + o.width, o.y),
                            (o.x, o.y + o.height),
                            (o.x + o.width, o.y + o.height),
                        ]
                        .into_iter()
                        .map(|(x, y)| object_point(o, x, y))
                        .all(|p| p.x >= left && p.x <= right && p.y >= top && p.y <= bottom)
                            && !ids.contains(&o.id)
                        {
                            ids.push(o.id);
                        }
                    }
                    let groups = self.deck.slides()[self.deck.current()]
                        .objects
                        .iter()
                        .filter(|o| ids.contains(&o.id))
                        .filter_map(|o| o.group_id)
                        .collect::<Vec<_>>();
                    for o in &self.deck.slides()[self.deck.current()].objects {
                        if o.group_id.is_some_and(|id| groups.contains(&id)) && !ids.contains(&o.id)
                        {
                            ids.push(o.id);
                        }
                    }
                    self.selected_object = ids.last().copied();
                    self.selected_objects = ids;
                }
            }
            Cancel => {
                self.drag = None;
                self.rubber_band = None;
            }
            Key { code: 46, .. } => {
                if self.enabled(27) {
                    let ids = self.selection();
                    self.deck.delete_objects(&ids)?;
                    self.selected_object = None;
                    self.selected_objects.clear();
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn supports_recovery(&self)->bool{true}
    fn recovery_snapshot(&self)->Result<Option<suite42_app::recovery::Snapshot>,String>{
        let mut copy=self.deck.snapshot_copy();
        if let Some(draft)=&self.rich_draft{copy.update_object(draft.clone())?;}
        let (extension, bytes) = if let Some(source) = &self.source {
            (source.format(), presentation_encode(&copy, Some(source), source.format())?)
        } else {
            ("json", copy.save_snapshot()?.0)
        };
        Ok(Some(suite42_app::recovery::Snapshot::new(extension,bytes)))
    }
    fn save_formats(&self) -> Vec<suite42_app::FileFormat> {
        if self.odp_source().is_some() {
            return vec![suite42_app::FileFormat {
                id: "odp",
                title: "OpenDocument presentation",
                extensions: &["odp"],
            }];
        }
        if self.pptx_source().is_some() {
            return vec![suite42_app::FileFormat {
                id: "pptx",
                title: "PowerPoint presentation",
                extensions: &["pptx"],
            }];
        }
        vec![
            suite42_app::FileFormat {
                id: "json",
                title: "off42 slides JSON",
                extensions: &["json"],
            },
            suite42_app::FileFormat {
                id: "odp",
                title: "OpenDocument presentation",
                extensions: &["odp"],
            },
            suite42_app::FileFormat {
                id: "pptx",
                title: "PowerPoint presentation",
                extensions: &["pptx"],
            },
        ]
    }
    fn save_snapshot(&mut self, format: &str) -> Result<Option<(u64, Vec<u8>)>, String> {
        if self.rich_edit_object.is_some() {
            self.finish_rich(true)?;
        }
        let (native_bytes, state) = (&self.deck).save_snapshot().map_err(|e| e.to_string())?;
        if self.source.as_ref().is_some_and(|source| source.format() != format) {
            return Err("Unsupported save format".into());
        }
        let bytes = if format == "json" { native_bytes }
            else { presentation_encode(&self.deck, self.source.as_ref(), format)? };
        self.next_save = self.next_save.wrapping_add(1);
        let revision = self.next_save;
        self.pending = Some((revision, state));
        Ok(Some((revision, bytes)))
    }
    fn saved_snapshot(&mut self, revision: u64) {
        if self.pending.as_ref().is_some_and(|(r, _)| *r == revision) {
            if let Some((_, state)) = self.pending.take() {
                if let Some(doc) = Some(&mut self.deck) {
                    doc.mark_saved_snapshot(state);
                }
            }
        }
    }

    fn default_print_command(&self)->Option<u16>{Some(40)}
    fn name(&self) -> &'static str {
        "PPT42"
    }
    fn extension(&self) -> &'static str {
        if self.odp_source().is_some() {
            "odp"
        } else if self.pptx_source().is_some() {
            "pptx"
        } else {
            "json"
        }
    }
    fn format_name(&self) -> &'static str {
        if self.odp_source().is_some() {
            "OpenDocument presentation"
        } else if self.pptx_source().is_some() {
            "PowerPoint presentation"
        } else {
            "OFF42 slides JSON"
        }
    }
    fn actions(&self) -> &'static [(u16, &'static str)] {
        &[
            (10, "&Add Slide"),
            (11, "&Delete Slide"),
            (12, "Move Slide &Up"),
            (13, "Move Slide D&own"),
            (14, "D&uplicate Slide"),
            (68, "Insert Shape…"),
            (69, "Shape Type…"),
            (70, "Shape Adjustments…"),
            (20, "Insert Rectangle"),
            (21, "Insert Ellipse"),
            (22, "Insert Line"),
            (23, "Insert Text Box"),
            (24, "Edit Slide Text…"),
            (25, "Edit Object Text…"),
            (26, "Object Geometry…"),
            (65, "Rotate Selected Objects…"),
            (27, "Delete Object"),
            (28, "Bring to Front"),
            (29, "Send to Back"),
            (30, "Fill Color…"),
            (31, "Line Color…"),
            (33, "Insert Table…"),
            (chart_ui::INSERT, "Insert Chart…"),
            (chart_ui::EDIT, "Edit Chart…"),
            (THEME, "Slide Theme…"),
            (ANIMATION, "Object Animation…"),
            (ANIMATE_EARLIER, "Animate Earlier"),
            (ANIMATE_LATER, "Animate Later"),
            (34, "Edit Table Cell…"),
            (40, "Print…"),
            (PRINT_LAYOUT, "Print Layout…"),
            (41, "Start Slide Show"),
            (67, "Start Slide Show from Beginning"),
            (71, "Present in Window"),
            (72, "Slide Show Settings…"),
            (73, "Hide Slide"),
            (74, "Edit Speaker Notes…"),
            (75, "Rehearse with Presenter View"),
            (66, "Slide Timing and Transition…"),
            (42, "Text Font…"),
            (43, "Align Text Left"),
            (44, "Align Text Center"),
            (45, "Align Text Right"),
            (46, "Select All Objects"),
            (47, "Align Objects Left"),
            (48, "Align Objects Center"),
            (49, "Align Objects Right"),
            (50, "Align Objects Top"),
            (51, "Align Objects Middle"),
            (52, "Align Objects Bottom"),
            (53, "Distribute Horizontally"),
            (54, "Distribute Vertically"),
            (55, "Duplicate Objects"),
            (56, "Copy Objects"),
            (57, "Paste Objects"),
            (58, "Edit Rich Text / Done"),
            (59, "Bold Selection"),
            (60, "Italic Selection"),
            (61, "Underline Selection"),
            (62, "Toggle Paragraph Bullet"),
            (63, "Group Objects"),
            (64, "Ungroup Objects"),
        ]
    }
    fn items(&self) -> Vec<String> {
        self.deck
            .slides()
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let hidden = if s.hidden { " ⊘" } else { "" };
                format!("{}{hidden}: {}", i + 1, slide_text(s, self.source.as_ref()).0)
            })
            .collect()
    }
    fn text(&self) -> String {
        let s = &self.deck.slides()[self.deck.current()];
        let (title, body) = slide_text(s, self.source.as_ref());
        format!("{title}\r\n{}", suite42_app::to_native_text(body))
    }
    fn status(&self) -> String {
        if self.presenting {
            let state = if self.show.as_ref().is_some_and(|show| show.paused.is_some()) {
                "Paused"
            } else {
                "Playing"
            };
            return format!(
                "Slide {} of {} | {} | arrows navigate, P pauses, Esc exits",
                self.deck.current() + 1,
                self.deck.slides().len(),
                state
            );
        }
        if self.rich_edit_object.is_some() {
            return "Editing text in place | Select text for formatting | click outside or Done to commit; Esc cancels".into();
        }
        if self.odp_source().is_some() {
            return format!("Slide {} of {} | ODP: supported objects editable; other content preserved but may not be displayed",self.deck.current()+1,self.deck.slides().len());
        }
        if self.pptx_source().is_some() {
            return format!("Slide {} of {} | PPTX: supported shapes editable; other content preserved but may not be displayed", self.deck.current()+1,self.deck.slides().len());
        }
        format!(
            "Slide {} of {} | first line is title; remaining text is body | OFF42 JSON",
            self.deck.current() + 1,
            self.deck.slides().len()
        )
    }
    fn dirty(&self) -> bool {
        self.deck.is_dirty()
            || self.rich_draft.as_ref().is_some_and(|draft| {
                self.deck.slides()[self.deck.current()]
                    .objects
                    .iter()
                    .find(|o| o.id == draft.id)
                    .is_none_or(|o| o != draft)
            })
    }
    fn can_undo(&self) -> bool {
        self.rich_draft.as_ref().is_some_and(|draft| {
            self.deck.slides()[self.deck.current()]
                .objects
                .iter()
                .find(|o| o.id == draft.id)
                .is_none_or(|o| o != draft)
        }) || self.deck.can_undo()
    }
    fn can_redo(&self) -> bool {
        self.rich_draft.is_none() && self.deck.can_redo()
    }
    fn selected(&self) -> usize {
        self.deck.current()
    }
    fn command_state(&self, id: u16) -> suite42_app::CommandState {
        suite42_app::CommandState {
            enabled: self.enabled(id),
            checked: id == 73 && self.deck.slides()[self.deck.current()].hidden,
        }
    }
    fn open(&mut self, p: &Path) -> Result<(), String> {
        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        if matches!(ext.as_str(), "odp" | "pptx") {
            let bytes = std::fs::read(p).map_err(|e| e.to_string())?;
            let (deck, source) = presentation_open(&bytes, &ext)?;
            *self = Ppt::new(deck);
            self.source = Some(source);
            return Ok(());
        }
        let presentation = Presentation::open(p)?;
        for slide in presentation.slides() {
            suite42_app::validate_editable(&slide.title)?;
            suite42_app::validate_editable(&slide.body)?;
            if slide.title.contains('\n') {
                return Err("Slide titles containing line breaks cannot be preserved by this editor. File was not opened.".into());
            }
        }
        *self = Ppt::new(presentation);
        Ok(())
    }
    fn save(&mut self, p: &Path) -> Result<(), String> {
        if self.rich_edit_object.is_some() {
            self.finish_rich(true)?;
        }
        if let Some(source) = &self.source {
            let bytes = presentation_encode(&self.deck, Some(source), source.format())?;
            return suite42_core::write_new(p, &bytes).map_err(|e| e.to_string());
        }
        self.deck.save_as(p)
    }
    fn edit(&mut self, s: String) -> Result<(), String> {
        let text = suite42_app::from_native_text(&s);
        let (title, body) = text.split_once('\n').unwrap_or((&text, ""));
        edit_slide_text(&mut self.deck, self.source.as_ref(), title, body)
    }
    fn select(&mut self, i: usize) {
        if self.rich_edit_object.is_some() {
            let _ = self.finish_rich(true);
        }
        let _ = self.deck.select(i);
        self.selected_object = None;
        self.selected_objects.clear();
        self.rich_edit_object = None;
        self.drag = None;
        self.rubber_band = None;
    }
    fn enabled(&self, id: u16) -> bool {
        if self.rich_edit_object.is_some() && id >= 10 && !matches!(id,40..=45|58..=62|67|71) {
            return false;
        }
        if self.pptx_source().is_some() && matches!(id, 28 | 29) {
            return false;
        }
        if id == 10 && self.pptx_source().is_some_and(|s| !s.can_add()) {
            return false;
        }
        if id == 14
            && self.pptx_source().is_some_and(|s| {
                !s.can_duplicate(self.deck.slides()[self.deck.current()].source_identity())
            })
        {
            return false;
        }
        if id == 11 && self.pptx_source().is_some() {
            let current = self.deck.slides()[self.deck.current()].id;
            if self
                .deck
                .slides()
                .iter()
                .any(|s| s.id != current && s.source_identity() == current)
            {
                return false;
            }
        }
        if self.pptx_source().is_some()
            && matches!(id, 27 | 30 | 31)
            && self.selection().iter().any(|object| {
                self.pptx_source().unwrap().is_original_object(
                    self.deck.slides()[self.deck.current()].source_identity(),
                    *object,
                )
            })
        {
            return false;
        }
        if self.odp_source().is_some() && matches!(id, 28 | 29) {
            return false;
        }
        if self.odp_source().is_some()
            && matches!(id, 27 | 30 | 31)
            && self.selection().iter().any(|object| {
                self.odp_source().unwrap().is_original_object(
                    self.deck.slides()[self.deck.current()].source_identity(),
                    *object,
                )
            })
        {
            return false;
        }
        if id == 11
            && self.odp_source().is_some_and(|s| {
                !s.can_delete_slide(self.deck.slides()[self.deck.current()].source_identity())
            })
        {
            return false;
        }
        if id == 11 && self.pptx_source().is_some_and(|s| !s.can_delete()) {
            return false;
        }
        let i = self.deck.current();
        let n = self.deck.slides().len();
        if self.rich_edit_object.is_none()
            && matches!(id, 25 | 42..=45)
            && (self.pptx_source().is_some() || self.odp_source().is_some())
            && self.selected_object.is_some_and(|id| {
                self.deck.slides()[i]
                    .objects
                    .iter()
                    .any(|o| o.id == id && !o.paragraphs.is_empty())
            })
        {
            return false;
        }
        match id {
            69 | 70 => self.selected_object.is_some_and(|object_id| {
                self.deck.slides()[i].objects.iter().any(|o| {
                    o.id == object_id
                        && o.preset.as_ref().is_some_and(|p| {
                            id == 69
                                || ppt42_core::geometry::definition(&p.name)
                                    .is_some_and(|d| !d.adjustments.is_empty())
                        })
                })
            }),
            66 => {
                self.pptx_source()
                    .is_none_or(|s| s.can_edit_timing(self.deck.slides()[i].source_identity()))
                    && self
                        .odp_source()
                        .is_none_or(|s| s.can_edit_timing(self.deck.slides()[i].source_identity()))
            }
            58 => {
                self.rich_edit_object.is_some()
                    || self.selected_object.is_some_and(|id| {
                        self.deck.slides()[i].objects.iter().any(|o| {
                            o.id == id
                                && !matches!(
                                    o.kind,
                                    ppt42_core::ObjectKind::Picture | ppt42_core::ObjectKind::Table | ppt42_core::ObjectKind::Chart
                                )
                                && o.rotation_degrees.rem_euclid(360.0) == 0.0
                                && rich::document(o).is_ok_and(|d| d.rich_edit_projection().is_ok())
                        }) && self.pptx_source().is_none_or(|s| {
                            s.can_edit_rich(self.deck.slides()[i].source_identity(), id)
                        }) && self.odp_source().is_none_or(|s| {
                            s.can_edit_rich(self.deck.slides()[i].source_identity(), id)
                        })
                    })
            }
            59..=62 => self.rich_edit_object.is_some(),
            65 => {
                !self.selection().is_empty()
                    && self.pptx_source().is_none_or(|s| {
                        self.selection()
                            .iter()
                            .all(|id| s.can_rotate(self.deck.slides()[i].source_identity(), *id))
                    })
            }
            46 => !self.deck.slides()[i].objects.is_empty(),
            47..=52 => self.selection().len() >= 2,
            53 | 54 => self.selection().len() >= 3,
            55 => {
                !self.selection().is_empty()
                    && ((self.pptx_source().is_none() && self.odp_source().is_none())
                        || !self.deck.slides()[i]
                            .objects
                            .iter()
                            .any(|o| self.selection().contains(&o.id) && o.group_id.is_some()))
            }
            63 => {
                self.pptx_source().is_none()
                    && self.odp_source().is_none()
                    && self.selection().len() >= 2
                    && self.deck.slides()[i]
                        .objects
                        .iter()
                        .filter(|o| self.selection().contains(&o.id))
                        .all(|o| o.group_id.is_none())
            }
            64 => {
                self.pptx_source().is_none()
                    && self.odp_source().is_none()
                    && self.deck.slides()[i]
                        .objects
                        .iter()
                        .any(|o| self.selection().contains(&o.id) && o.group_id.is_some())
            }
            56 => !self.selection().is_empty(),
            42..=45 => {
                self.selected_object.is_some_and(|id| {
                    self.deck.slides()[i].objects.iter().any(|o| {
                        o.id == id
                            && !o.text.is_empty()
                            && !matches!(
                                o.kind,
                                ppt42_core::ObjectKind::Picture | ppt42_core::ObjectKind::Table
                            )
                    })
                }) && self.pptx_source().is_none_or(|s| {
                    s.can_edit_text(
                        self.deck.slides()[i].source_identity(),
                        self.selected_object.unwrap(),
                    )
                }) && self.odp_source().is_none_or(|s| {
                    s.can_edit_text(
                        self.deck.slides()[i].source_identity(),
                        self.selected_object.unwrap(),
                    )
                })
            }
            40 => self.slide_size_points().is_some()
                && (self.print_layout.hidden || self.deck.slides().iter().any(|slide| !slide.hidden)),
            73 => self.odp_source().is_none_or(|source| {
                source.can_edit_visibility(self.deck.slides()[i].source_identity())
            }),
            74 => {
                let slide = self.deck.slides()[i].source_identity();
                self.pptx_source().is_none_or(|source| source.can_edit_notes(slide))
                    && self.odp_source().is_none_or(|source| source.can_edit_notes(slide))
            }
            10 => self.deck.can_add(),
            11 => n > 1,
            12 => i > 0,
            13 => i + 1 < n,
            14 => self.deck.can_duplicate(),
            25 if self.selected_chart().is_some() => false,
            25 if self.pptx_source().is_some() => self.selected_object.is_some_and(|id| {
                self.pptx_source()
                    .unwrap()
                    .can_edit_text(self.deck.slides()[i].source_identity(), id)
            }),
            25 if self.odp_source().is_some() => self.selected_object.is_some_and(|id| {
                self.odp_source()
                    .unwrap()
                    .can_edit_text(self.deck.slides()[i].source_identity(), id)
            }),
            25..=29 | 31 => self
                .selected_object
                .is_some_and(|id| self.deck.slides()[i].objects.iter().any(|o| o.id == id)),
            30 => self.selected_object.is_some_and(|id| {
                self.deck.slides()[i].objects.iter().any(|o| {
                    o.id == id
                        && matches!(
                            o.kind,
                            ppt42_core::ObjectKind::Rectangle | ppt42_core::ObjectKind::Text
                        )
                })
            }),
            34 => self.selected_object.is_some_and(|id| {
                self.deck.slides()[i]
                    .objects
                    .iter()
                    .any(|o| o.id == id && matches!(o.kind, ppt42_core::ObjectKind::Table))
            }),
            chart_ui::EDIT => self.selected_chart().is_some(),
            // Office sources keep their own theme parts; themes apply to native decks and new files.
            THEME => self.pptx_source().is_none() && self.odp_source().is_none(),
            ANIMATION | ANIMATE_EARLIER | ANIMATE_LATER => {
                let slide = &self.deck.slides()[i];
                let editable = self.pptx_source().is_none_or(|s| s.can_edit_animations(slide.source_identity()))
                    && self.odp_source().is_none_or(|s| s.can_edit_animations(slide.source_identity()));
                let position = self.selected_object.and_then(|id| slide.animations.iter().position(|a| a.object == id));
                editable
                    && self.selected_object.is_some_and(|id| slide.objects.iter().any(|o| o.id == id))
                    && match id {
                        ANIMATE_EARLIER => position.is_some_and(|p| p > 0),
                        ANIMATE_LATER => position.is_some_and(|p| p + 1 < slide.animations.len()),
                        _ => true,
                    }
            }
            _ => true,
        }
    }
    fn action(&mut self, id: u16) -> Result<(), String> {
        if id >= 10 && !self.enabled(id) {
            return Err("Command unavailable".into());
        }
        let i = self.deck.current();
        match id {
            4 => {
                if self.rich_edit_object.is_some() {
                    self.finish_rich(true)?;
                }
                self.deck.undo();
                Ok(())
            }
            5 => {
                if self.rich_edit_object.is_some() {
                    self.finish_rich(true)?;
                }
                self.deck.redo();
                Ok(())
            }
            10 => self.deck.add(),
            11 => self.deck.delete(),
            12 => self.deck.move_slide(i, i - 1),
            13 => self.deck.move_slide(i, i + 1),
            14 => self.deck.duplicate(),
            ANIMATE_EARLIER | ANIMATE_LATER => {
                let object = self.selected_object.ok_or("Select an object")?;
                self.deck.move_animation(object, id == ANIMATE_EARLIER)
            }
            46 => {
                self.selected_objects =
                    self.deck.slides()[i].objects.iter().map(|o| o.id).collect();
                self.selected_object = self.selected_objects.last().copied();
                Ok(())
            }
            47..=54 => {
                let mode = match id {
                    47 => ppt42_core::ObjectAlignment::Left,
                    48 => ppt42_core::ObjectAlignment::Center,
                    49 => ppt42_core::ObjectAlignment::Right,
                    50 => ppt42_core::ObjectAlignment::Top,
                    51 => ppt42_core::ObjectAlignment::Middle,
                    52 => ppt42_core::ObjectAlignment::Bottom,
                    53 => ppt42_core::ObjectAlignment::DistributeHorizontal,
                    _ => ppt42_core::ObjectAlignment::DistributeVertical,
                };
                self.deck.align_objects(&self.selection(), mode)
            }
            55 => {
                let ids = self.deck.duplicate_objects(&self.selection())?;
                self.selected_object = ids.last().copied();
                self.selected_objects = ids;
                Ok(())
            }
            58 => {
                if self.rich_edit_object.is_some() {
                    self.finish_rich(true)?;
                } else {
                    self.rich_edit_object = self.selected_object;
                    self.rich_draft = Some(self.rich_object()?);
                    self.rich_selection = (0, 0);
                }
                Ok(())
            }
            59..=61 => self.format_rich_selection(id),
            62 => self.format_rich_paragraph(id),
            63 => self.deck.group_objects(&self.selection()),
            64 => self.deck.ungroup_objects(&self.selection()),
            73 => self.deck.set_hidden(!self.deck.slides()[i].hidden),
            41 | 67 | 71 | 75 => {
                let settings = ShowSettings::load();
                let first = if id == 67 { 0 } else { i };
                let start = self.shown_slides(settings).find(|&index| index >= first)
                    .or_else(|| self.shown_slides(settings).next())
                    .ok_or("All slides are hidden")?;
                self.finish_rich(true)?;
                self.deck.select(start)?;
                self.presenting = true;
                let mut show = Show::new(std::time::Instant::now(), matches!(id, 71 | 75));
                show.rehearsal = id == 75;
                show.settings = settings;
                self.show = Some(show);
                self.selected_object = None;
                self.selected_objects.clear();
                self.rubber_band = None;
                self.drag = None;
                Ok(())
            }
            43..=45 => {
                if self.rich_edit_object.is_some() {
                    return self.format_rich_paragraph(id);
                }
                let object_id = self.selected_object.ok_or("Select an object")?;
                let mut object = self.deck.slides()[i]
                    .objects
                    .iter()
                    .find(|o| o.id == object_id)
                    .cloned()
                    .ok_or("Object no longer exists")?;
                object.text_style.align = match id {
                    43 => ppt42_core::TextAlign::Left,
                    44 => ppt42_core::TextAlign::Center,
                    _ => ppt42_core::TextAlign::Right,
                };
                for paragraph in &mut object.paragraphs {
                    paragraph.align = object.text_style.align;
                }
                self.deck.update_object(object)
            }
            27 => {
                let ids = self.selection();
                self.deck.delete_objects(&ids)?;
                self.selected_object = None;
                self.selected_objects.clear();
                Ok(())
            }
            28 | 29 => self
                .deck
                .arrange_object(self.selected_object.ok_or("Select an object")?, id == 28),
            20..=23 => {
                let kind = match id {
                    20 => ppt42_core::ObjectKind::Rectangle,
                    21 => ppt42_core::ObjectKind::Ellipse,
                    22 => ppt42_core::ObjectKind::Line,
                    _ => ppt42_core::ObjectKind::Text,
                };
                self.selected_object = Some(self.deck.insert_object(
                    kind,
                    if id == 23 {
                        "Text".into()
                    } else {
                        String::new()
                    },
                )?);
                self.selected_objects.clear();
                Ok(())
            }
            _ => Ok(()),
        }
    }
}
const ADJUSTMENT_LABELS: [&str; 10] = [
    "Adjustment 1",
    "Adjustment 2",
    "Adjustment 3",
    "Adjustment 4",
    "Adjustment 5",
    "Adjustment 6",
    "Adjustment 7",
    "Adjustment 8",
    "Adjustment 9",
    "Adjustment 10",
];
fn shape_label(name: &str) -> String {
    let mut label = String::new();
    for (i, c) in name.chars().enumerate() {
        if i > 0 && (c.is_ascii_uppercase() || c.is_ascii_digit()) {
            label.push(' ');
        }
        if i == 0 {
            label.extend(c.to_uppercase());
        } else {
            label.push(c);
        }
    }
    label
}
/// Win32 host on Windows; the experimental egui host elsewhere.
#[cfg(windows)]
use win42::run as run_host;
#[cfg(not(windows))]
use egui42::run as run_host;
fn main() {
    run_host(Box::new(Ppt::new(Presentation::new())))
}
#[cfg(test)]
mod tests {
    use super::*;
    use suite42_app::App;

    #[test]
    fn imported_slide_text_and_dialog_edits_survive_save_and_reopen() {
        let mut deck = Presentation::new();
        deck.edit("Plan 42".into(), "Confirm dates".into()).unwrap();
        deck.set_notes("Speaker notes").unwrap();
        for format in ["pptx", "odp"] {
            let bytes = presentation_encode(&deck, None, format).unwrap();
            let (opened, source) = presentation_open(&bytes, format).unwrap();
            let mut app = Ppt::new(opened);
            app.source = Some(source);
            assert_eq!(app.items(), ["1: Plan 42"]);
            assert_eq!(app.text(), "Plan 42\r\nConfirm dates");
            assert!(!app.dirty());
            assert!(app.edit("Partial title\r\nFirst line\r\nSecond line".into()).is_err());
            assert_eq!(app.text(), "Plan 42\r\nConfirm dates");
            assert!(!app.dirty());
            app.edit("Updated plan\r\nRevised dates".into()).unwrap();
            assert_eq!(app.items(), ["1: Updated plan"]);
            assert!(app.deck.undo());
            assert_eq!(app.text(), "Plan 42\r\nConfirm dates");
            assert!(!app.dirty());
            assert!(app.deck.redo());
            assert!(app.enabled(24));
            let fields = app.input_request(24).unwrap().fields;
            assert_eq!(fields[0].1, "Updated plan");
            assert_eq!(fields[1].1, "Revised dates");

            let verify_save = |app: &mut Ppt, title: &str, body: &str| {
                let (_, saved) = app.save_snapshot(format).unwrap().unwrap();
                let (reopened, source) = presentation_open(&saved, format).unwrap();
                let slide = &reopened.slides()[0];
                assert_eq!(slide_text(slide, Some(&source)), (title, body));
                assert_eq!(slide.objects.len(), 2);
                assert_eq!(slide.notes, "Speaker notes");
            };
            verify_save(&mut app, "Updated plan", "Revised dates");
            app.input_action(24, &["Final plan".into(), "Final dates".into()]).unwrap();
            verify_save(&mut app, "Final plan", "Final dates");
        }
    }

    #[test]
    fn show_visibility_jump_blank_and_loop_keep_navigation_out_of_history() {
        use std::time::{Duration, Instant};
        let mut app = Ppt::new(Presentation::new());
        app.deck.set_timing(ppt42_core::SlideTiming {
            advance_ms: Some(200),
            ..Default::default()
        }).unwrap();
        app.deck.add().unwrap();
        app.deck.set_hidden(true).unwrap();
        app.deck.add().unwrap();
        app.deck.select(0).unwrap();
        let (_, saved) = app.deck.save_snapshot().unwrap();
        app.deck.mark_saved_snapshot(saved);
        let now = Instant::now();
        app.presenting = true;
        app.show = Some(Show::new(now, true));
        app.show.as_mut().unwrap().settings.looped = true;
        let key = |code| suite42_app::CanvasEvent::Key { code, modifiers: 0 };
        app.show_event(key(66), now + Duration::from_millis(100)).unwrap();
        assert!(app.canvas_scene().unwrap().items.is_empty());
        assert!(!app.presentation_white_background());
        assert!(!app.show_tick(now + Duration::from_secs(2)));
        let reveal = now + Duration::from_secs(3);
        app.show_event(key(39), reveal).unwrap();
        assert_eq!(app.deck.current(), 0);
        assert!(!app.show_tick(reveal + Duration::from_millis(99)));
        assert!(app.show_tick(reveal + Duration::from_millis(100)));
        assert_eq!(app.deck.current(), 2);
        app.show_event(key(39), reveal).unwrap();
        assert_eq!(app.deck.current(), 0);
        app.show_event(key(b'2'.into()), reveal).unwrap();
        app.show_event(key(13), reveal).unwrap();
        assert_eq!(app.deck.current(), 2);
        app.show_event(key(36), reveal).unwrap();
        assert_eq!(app.deck.current(), 0);
        app.show_event(key(87), reveal).unwrap();
        assert!(app.presentation_white_background());
        app.show_event(key(81), reveal).unwrap();
        assert!(app.presentation_size().is_none());
        assert!(!app.deck.is_dirty());
    }

    #[test]
    fn paused_manual_navigation_waits_for_explicit_resume() {
        use std::time::{Duration, Instant};
        let mut app = Ppt::new(Presentation::new());
        for index in 0..3 {
            if index > 0 {
                app.deck.add().unwrap();
            }
            app.deck
                .set_timing(ppt42_core::SlideTiming {
                    advance_ms: Some(200),
                    transition: ppt42_core::Transition::PushLeft,
                    duration_ms: 500,
                })
                .unwrap();
        }
        app.deck.select(0).unwrap();
        let start = Instant::now();
        app.presenting = true;
        app.show = Some(Show::new(start, false));
        let key = |code| suite42_app::CanvasEvent::Key { code, modifiers: 0 };
        app.show_event(key(19), start + Duration::from_millis(50))
            .unwrap();
        app.show_event(key(39), start + Duration::from_millis(100))
            .unwrap();
        assert_eq!(app.deck.current(), 1);
        assert!(app.show.as_ref().unwrap().paused.is_some());
        assert!(app.show.as_ref().unwrap().previous.is_none());
        app.show_event(key(37), start + Duration::from_millis(200))
            .unwrap();
        assert_eq!(app.deck.current(), 0);
        app.show_event(
            suite42_app::CanvasEvent::PointerUp(suite42_app::Point { x: 0.0, y: 0.0 }),
            start + Duration::from_millis(300),
        )
        .unwrap();
        assert_eq!(app.deck.current(), 1);
        assert!(!app.show_tick(start + Duration::from_secs(20)));
        assert_eq!(app.deck.current(), 1);
        app.show_event(key(19), start + Duration::from_secs(20))
            .unwrap();
        assert!(!app.show_tick(start + Duration::from_secs(20) + Duration::from_millis(199)));
        assert!(app.show_tick(start + Duration::from_secs(20) + Duration::from_millis(200)));
        assert_eq!(app.deck.current(), 2);
        assert!(app.show.as_ref().unwrap().paused.is_none());
    }

    #[test]
    fn slideshow_advance_push_pause_and_cancel() {
        use std::time::{Duration, Instant};
        let mut app = Ppt::new(Presentation::new());
        app.deck
            .set_timing(ppt42_core::SlideTiming {
                advance_ms: Some(200),
                ..Default::default()
            })
            .unwrap();
        app.deck.add().unwrap();
        app.deck
            .set_timing(ppt42_core::SlideTiming {
                transition: ppt42_core::Transition::PushLeft,
                duration_ms: 500,
                advance_ms: Some(200),
            })
            .unwrap();
        app.deck.select(0).unwrap();
        let start = Instant::now();
        app.presenting = true;
        app.show = Some(Show::new(start, false));
        assert!(!app.show_tick(start + Duration::from_millis(199)));
        assert!(app.show_tick(start + Duration::from_millis(200)));
        assert_eq!(app.deck.current(), 1);
        assert_eq!(app.show.as_ref().unwrap().previous, Some(0));
        assert!(app.show_tick(start + Duration::from_millis(400)));
        app.show.as_mut().unwrap().paused = Some(start + Duration::from_millis(400));
        assert!(!app.show_tick(start + Duration::from_secs(5)));
        app.canvas_event(suite42_app::CanvasEvent::Key {
            code: 27,
            modifiers: 0,
        })
        .unwrap();
        assert!(!app.show_tick(start + Duration::from_secs(6)));
        assert!(app.show.is_none());
        app.deck.select(0).unwrap();
        app.deck.select(1).unwrap();
        app.deck
            .set_timing(ppt42_core::SlideTiming {
                transition: ppt42_core::Transition::Fade,
                ..Default::default()
            })
            .unwrap();
        app.deck.select(0).unwrap();
        app.presenting = true;
        app.show_move(1, Instant::now()).unwrap();
        let scene = app.canvas_scene().unwrap();
        assert!(scene.items.iter().any(
            |item| matches!(item, suite42_app::SceneItem::OpacityLayer { items, .. } if !items.is_empty())
        ));
    }

    #[test]
    fn rotation_hit_resize_and_group_undo() {
        let mut app = Ppt::new(Presentation::new());
        let a = app
            .deck
            .insert_object(ppt42_core::ObjectKind::Rectangle, String::new())
            .unwrap();
        let b = app
            .deck
            .insert_object(ppt42_core::ObjectKind::Ellipse, String::new())
            .unwrap();
        let mut second = app.deck.slides()[0]
            .objects
            .iter()
            .find(|o| o.id == b)
            .unwrap()
            .clone();
        second.x += 200.0;
        app.deck.update_object(second).unwrap();
        app.selected_object = Some(a);
        app.selected_objects = vec![a, b];
        let original = app.deck.slides()[0].objects.clone();
        app.input_action(65, &["90".into()]).unwrap();
        let rotated = app.deck.slides()[0].objects.clone();
        assert_eq!(rotated[0].rotation_degrees, 90.0);
        assert_eq!(rotated[1].rotation_degrees, 90.0);
        assert_ne!(rotated[0].y, original[0].y);
        assert!(app.deck.undo());
        assert_eq!(app.deck.slides()[0].objects, original);
        assert!(app.deck.redo());
        let mut object = rotated[0].clone();
        let corner = object_point(&object, object.x, object.y);
        let end = object_point(&object, object.x + object.width, object.y + object.height);
        resize_object(
            &mut object,
            end,
            suite42_app::Point {
                x: end.x - 10.0,
                y: end.y + 20.0,
            },
        );
        let after = object_point(&object, object.x, object.y);
        assert!((corner.x - after.x).abs() < 1e-9 && (corner.y - after.y).abs() < 1e-9);
        let local = object_local_point(
            &object,
            object_point(&object, object.x + 5.0, object.y + 5.0),
        );
        assert!((local.x - object.x - 5.0).abs() < 1e-9);
    }

    #[test]
    fn rich_draft_save_captures_revision_and_cancel_is_lossless() {
        let mut app = Ppt::new(Presentation::new());
        let id = app
            .deck
            .insert_object(ppt42_core::ObjectKind::Text, "hello".into())
            .unwrap();
        let (_, baseline) = app.deck.save_snapshot().unwrap();
        app.deck.mark_saved_snapshot(baseline);
        app.selected_object = Some(id);
        app.action(58).unwrap();
        app.set_rich_selection((0, 5));
        app.action(59).unwrap();
        assert!(app.dirty());
        assert!(app.can_undo());
        let (revision, bytes) = app.save_snapshot("json").unwrap().unwrap();
        assert!(app.rich_draft.is_none());
        assert!(std::str::from_utf8(&bytes).unwrap().contains("paragraphs"));
        let mut later = app.deck.slides()[0].objects[0].clone();
        later.x += 5.0;
        app.deck.update_object(later).unwrap();
        app.saved_snapshot(revision);
        assert!(app.dirty());
        app.selected_object = Some(id);
        app.action(58).unwrap();
        app.set_rich_selection((0, 5));
        app.action(60).unwrap();
        app.finish_inline_rich(false).unwrap();
        assert!(
            !app.deck.slides()[0].objects[0].paragraphs[0].runs[0]
                .style
                .italic
        );
    }
    #[test]
    fn rich_selection_edit_is_single_presentation_history_and_roundtrips_pptx() {
        let mut a = Ppt::new(Presentation::new());
        let id = a
            .deck
            .insert_object(ppt42_core::ObjectKind::Text, "hello world".into())
            .unwrap();
        a.selected_object = Some(id);
        a.action(58).unwrap();
        a.set_rich_selection((0, 5));
        a.action(59).unwrap();
        let projection = a.rich_text().unwrap();
        a.edit_rich_text(&projection, (0, 5)).unwrap();
        a.action(62).unwrap();
        assert!(a.deck.slides()[0].objects[0].paragraphs.is_empty());
        a.action(58).unwrap();
        let object = &a.deck.slides()[0].objects[0];
        assert_eq!(object.paragraphs[0].runs.len(), 2);
        assert!(object.paragraphs[0].runs[0].style.bold);
        assert!(object.paragraphs[0].bullet);
        assert!(!object.paragraphs[0].runs[1].style.bold);
        let bytes = ppt42_core::pptx::export_new(&a.deck).unwrap();
        let (opened, _) = ppt42_core::pptx::import(&bytes).unwrap();
        let runs = &opened.slides()[0].objects[0].paragraphs[0].runs;
        assert!(runs[0].style.bold);
        assert!(!runs[1].style.bold);
        assert!(opened.slides()[0].objects[0].paragraphs[0].bullet);
        let (source_deck, source) = ppt42_core::pptx::import(&bytes).unwrap();
        let mut source_app = Ppt::new(source_deck);
        source_app.source = Some(DeckSource::Pptx(source));
        source_app.selected_object = Some(source_app.deck.slides()[0].objects[0].id);
        assert!(source_app.enabled(58));
        source_app.action(58).unwrap();
        source_app.set_rich_selection((6, 11));
        source_app.action(60).unwrap();
        source_app.action(58).unwrap();
        let bytes =
            ppt42_core::pptx::export(&source_app.deck, source_app.pptx_source().unwrap())
                .unwrap();
        let (reopened, _) = ppt42_core::pptx::import(&bytes).unwrap();
        assert!(reopened.slides()[0].objects[0].paragraphs[0]
            .runs
            .iter()
            .any(|r| r.text == "world" && r.style.italic));
        let odp = ppt42_core::odp::export(&a.deck).unwrap();
        let (deck, source) = ppt42_core::odp::import_with_source(&odp).unwrap();
        let mut source_app = Ppt::new(deck);
        source_app.source = Some(DeckSource::Odp(source));
        source_app.selected_object = Some(source_app.deck.slides()[0].objects[0].id);
        assert!(source_app.enabled(58));
        source_app.action(58).unwrap();
        source_app.set_rich_selection((6, 11));
        source_app.action(60).unwrap();
        source_app.action(58).unwrap();
        let odp = ppt42_core::odp::export_overlay(
            &source_app.deck,
            source_app.odp_source().unwrap(),
        )
        .unwrap();
        let (opened, _) = ppt42_core::odp::import_with_source(&odp).unwrap();
        assert!(opened.slides()[0].objects[0].paragraphs[0]
            .runs
            .iter()
            .any(|r| r.text == "world" && r.style.italic));
        a.action(4).unwrap();
        assert!(a.deck.slides()[0].objects[0].paragraphs.is_empty());
        a.action(5).unwrap();
        assert!(
            a.deck.slides()[0].objects[0].paragraphs[0].runs[0]
                .style
                .bold
        );
        a.action(58).unwrap();
        a.set_rich_selection((0, 5));
        a.action(60).unwrap();
        a.finish_inline_rich(false).unwrap();
        assert!(
            !a.deck.slides()[0].objects[0].paragraphs[0].runs[0]
                .style
                .italic
        );
    }
    #[test]
    fn multiselect_drag_resize_and_history() {
        let mut a = Ppt::new(Presentation::new());
        let one = a
            .deck
            .insert_object(ppt42_core::ObjectKind::Rectangle, String::new())
            .unwrap();
        let two = a
            .deck
            .insert_object(ppt42_core::ObjectKind::Rectangle, String::new())
            .unwrap();
        let mut second = a.deck.slides()[0].objects[1].clone();
        second.x = 350.0;
        a.deck.update_object(second).unwrap();
        a.canvas_event(suite42_app::CanvasEvent::PointerDown(suite42_app::Point {
            x: 120.0,
            y: 140.0,
        }))
        .unwrap();
        a.canvas_event(suite42_app::CanvasEvent::PointerUp(suite42_app::Point {
            x: 120.0,
            y: 140.0,
        }))
        .unwrap();
        a.canvas_event(suite42_app::CanvasEvent::PointerDownModified {
            point: suite42_app::Point { x: 370.0, y: 140.0 },
            modifiers: 1,
        })
        .unwrap();
        a.canvas_event(suite42_app::CanvasEvent::PointerUp(suite42_app::Point {
            x: 370.0,
            y: 140.0,
        }))
        .unwrap();
        assert_eq!(a.selection().len(), 2);
        a.canvas_event(suite42_app::CanvasEvent::PointerDown(suite42_app::Point {
            x: 120.0,
            y: 140.0,
        }))
        .unwrap();
        a.canvas_event(suite42_app::CanvasEvent::PointerUp(suite42_app::Point {
            x: 140.0,
            y: 150.0,
        }))
        .unwrap();
        assert_eq!(a.deck.slides()[0].objects[0].x, 120.0);
        assert_eq!(a.deck.slides()[0].objects[1].x, 370.0);
        a.action(4).unwrap();
        assert_eq!(a.deck.slides()[0].objects[0].x, 100.0);
        assert_eq!(a.deck.slides()[0].objects[1].x, 350.0);
        a.action(5).unwrap();
        a.action(47).unwrap();
        assert_eq!(
            a.deck.slides()[0].objects[0].x,
            a.deck.slides()[0].objects[1].x
        );
        a.action(4).unwrap();
        assert_eq!(a.deck.slides()[0].objects[1].x, 370.0);
        a.selected_objects = vec![one];
        a.selected_object = Some(one);
        let before = a.deck.slides()[0].objects[0].width;
        let o = a.deck.slides()[0].objects[0].clone();
        a.canvas_event(suite42_app::CanvasEvent::PointerDown(suite42_app::Point {
            x: o.x + o.width,
            y: o.y + o.height,
        }))
        .unwrap();
        a.canvas_event(suite42_app::CanvasEvent::PointerUp(suite42_app::Point {
            x: o.x + o.width + 25.0,
            y: o.y + o.height + 10.0,
        }))
        .unwrap();
        assert_eq!(a.deck.slides()[0].objects[0].width, before + 25.0);
        a.action(4).unwrap();
        assert_eq!(a.deck.slides()[0].objects[0].width, before);
        assert_ne!(one, two);
    }
    #[test]
    fn duplicate_menu_dispatch_tracks_history() {
        let mut app = Ppt::new(Presentation::new());
        app.edit("Title\r\nBody".into()).unwrap();
        assert!(app.enabled(14));
        app.action(14).unwrap();
        assert_eq!(app.selected(), 1);
        assert_eq!(app.text(), "Title\r\nBody");
        assert_ne!(app.deck.slides()[0].id, app.deck.slides()[1].id);
        app.action(4).unwrap();
        assert_eq!(app.selected(), 0);
        app.action(5).unwrap();
        assert_eq!(app.selected(), 1);
    }
    #[test]
    fn slide_editor_preserves_crlf() {
        let mut p = Presentation::new();
        p.edit_raw("title".into(), "a\r\nb".into()).unwrap();
        let mut a = Ppt::new(p);
        assert_eq!(a.text(), "title\r\na\r\nb");
        a.edit("title\r\na".into()).unwrap();
        a.select(0);
        a.edit("title\r\na\r\nc".into()).unwrap();
        assert_eq!(a.deck.slides()[0].body, "a\r\nc");
    }
}
#[cfg(test)]
mod regression {
    use super::*;
    use suite42_app::App;
    #[test]
    fn policy_survives_reorder_undo_redo_and_context_switch() {
        let mut d = Presentation::new();
        d.edit_raw("one".into(), "a\r\nb".into()).unwrap();
        d.add().unwrap();
        d.edit("two".into(), "x\ny".into()).unwrap();
        let path = std::env::temp_dir().join(format!("ppt42-policy-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        d.save_as(&path).unwrap();
        let mut a = Ppt::new(Presentation::open(&path).unwrap());
        a.select(0);
        a.edit("one\r\na".into()).unwrap();
        a.action(13).unwrap();
        a.action(4).unwrap();
        a.action(5).unwrap();
        a.select(0);
        a.select(1);
        a.edit("one\r\na\r\nc".into()).unwrap();
        assert_eq!(a.deck.slides()[1].body, "a\r\nc");
        assert_eq!(a.deck.slides()[0].body, "x\ny");
        let out =
            std::env::temp_dir().join(format!("ppt42-policy-out-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&out);
        a.save(&out).unwrap();
        let re = Presentation::open(&out).unwrap();
        assert_eq!(re.slides()[1].body, "a\r\nc");
        assert_eq!(re.slides()[0].body, "x\ny");
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(out).unwrap();
    }
    #[test]
    fn rejected_and_noop_edit_do_not_desynchronize_policy_history() {
        let mut d = Presentation::new();
        d.edit_raw("one".into(), "a\r\nb".into()).unwrap();
        let path = std::env::temp_dir().join(format!("ppt42-branch-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        d.save_as(&path).unwrap();
        let mut a = Ppt::new(Presentation::open(&path).unwrap());
        a.edit("one\r\na".into()).unwrap();
        assert!(a.edit(format!("one\r\n{}", "x".repeat(32769))).is_err());
        a.edit("one\r\na".into()).unwrap();
        a.action(4).unwrap();
        assert_eq!(a.deck.slides()[0].body, "a\r\nb");
        a.edit("one\r\nbranch".into()).unwrap();
        assert!(!a.can_redo());
        a.edit("one\r\nbranch\r\nnext".into()).unwrap();
        assert_eq!(a.deck.slides()[0].body, "branch\r\nnext");
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn bounded_policy_history_stays_aligned() {
        let mut d = Presentation::new();
        d.edit_raw("one".into(), "a\r\nb".into()).unwrap();
        let p = std::env::temp_dir().join(format!("ppt42-limit-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&p);
        d.save_as(&p).unwrap();
        let mut a = Ppt::new(Presentation::open(&p).unwrap());
        for i in 0..15 {
            a.edit(format!("one\r\nvalue{i}")).unwrap();
        }
        for _ in 0..10 {
            a.action(4).unwrap();
        }
        assert!(!a.can_undo());
        a.edit("one\r\nlast\r\nline".into()).unwrap();
        assert_eq!(a.deck.slides()[0].body, "last\r\nline");
        assert!(!a.can_redo());
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn boundary_commands_are_refused() {
        let mut a = Ppt::new(Presentation::new());
        for id in [11, 12, 13] {
            assert!(!a.enabled(id));
            assert!(a.action(id).is_err());
        }
        a.action(10).unwrap();
        assert!(a.enabled(12));
        assert!(!a.enabled(13));
        a.action(12).unwrap();
        assert!(!a.enabled(12));
        assert!(a.enabled(13));
    }
}
#[cfg(test)]
mod identity_regression {
    use super::*;
    use suite42_app::App;
    #[test]
    fn identical_visible_slides_keep_identity_and_newlines_through_reorder_history_and_save() {
        let mut deck = Presentation::new();
        deck.edit_raw("same".into(), "a\r\nb".into()).unwrap();
        deck.add().unwrap();
        deck.edit_raw("same".into(), "a\nb".into()).unwrap();
        let crlf_id = deck.slides()[0].id;
        let lf_id = deck.slides()[1].id;
        let mut app = Ppt::new(deck);
        app.select(0);
        app.edit("same\r\none".into()).unwrap();
        app.select(1);
        app.edit("same\r\none".into()).unwrap();
        assert_eq!(app.deck.slides()[0].body, app.deck.slides()[1].body);
        app.select(0);
        app.action(13).unwrap();
        assert_eq!(app.deck.slides()[1].id, crlf_id);
        app.action(4).unwrap();
        assert_eq!(app.deck.slides()[0].id, crlf_id);
        app.action(5).unwrap();
        assert_eq!(app.deck.slides()[0].id, lf_id);
        let path = std::env::temp_dir().join(format!("ppt42-identity-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        app.save(&path).unwrap();
        let mut reopened = Ppt::new(Presentation::open(&path).unwrap());
        reopened.select(0);
        reopened.edit("same\r\none\r\nmore".into()).unwrap();
        reopened.select(1);
        reopened.edit("same\r\none\r\nmore".into()).unwrap();
        assert_eq!(
            (
                reopened.deck.slides()[0].id,
                reopened.deck.slides()[0].body.as_str()
            ),
            (lf_id, "one\nmore")
        );
        assert_eq!(
            (
                reopened.deck.slides()[1].id,
                reopened.deck.slides()[1].body.as_str()
            ),
            (crlf_id, "one\r\nmore")
        );
        reopened.action(4).unwrap();
        reopened.action(5).unwrap();
        reopened.action(4).unwrap();
        reopened.edit("same\r\nbranch\r\nend".into()).unwrap();
        assert!(!reopened.can_redo());
        assert_eq!(reopened.deck.slides()[1].body, "branch\r\nend");
        std::fs::remove_file(path).unwrap();
    }
}

#[cfg(test)]
mod technical_regression {
    use super::*;
    use suite42_app::App;
    #[test]
    fn technical_insert_edit_and_office_round_trip() {
        let mut app = Ppt::new(Presentation::new());
        let first = suite42_app::TechnicalElement {
            symbol_id: None,
            code_type: suite42_app::BarcodeFormat::Qr,
            value: "PCB-0007".into(),
            width_mm: 20.0,
            caption: false,
        };
        app.apply_technical_element(None, suite42_app::TechnicalRaster::render(first.clone()).unwrap())
            .unwrap();
        let id = app.technical_targets()[0].id;
        let mut second = first.clone();
        second.value = "PCB-0008".into();
        second.width_mm = 25.0;
        app.apply_technical_element(
            Some(id),
            suite42_app::TechnicalRaster::render(second.clone()).unwrap(),
        )
        .unwrap();
        app.action(4).unwrap();
        assert_eq!(app.technical_targets()[0].element, first);
        app.action(5).unwrap();
        for format in ["pptx", "odp"] {
            let (_, bytes) = app.save_snapshot(format).unwrap().unwrap();
            let restored = if format == "pptx" {
                ppt42_core::pptx::import(&bytes).unwrap().0
            } else {
                ppt42_core::odp::import(&bytes).unwrap()
            };
            let restored = Ppt::new(restored);
            assert_eq!(restored.technical_targets().len(), 1);
            let actual = &restored.technical_targets()[0].element;
            assert_eq!(actual.value, second.value);
            assert_eq!(actual.code_type, second.code_type);
            assert_eq!(actual.symbol_id, second.symbol_id);
            assert_eq!(actual.caption, second.caption);
            // Office geometry is quantized to integral EMUs (1/914400 inch).
            assert!((actual.width_mm - second.width_mm).abs() < 0.0001);
        }
    }
}

#[cfg(test)]
mod preset_ui_tests {
    use super::*;
    use suite42_app::{App, CanvasEvent, Point};
    #[test]
    fn preset_picker_handle_drag_cancel_history_and_rotation() {
        let mut app = Ppt::new(Presentation::new());
        let choices = app.input_choices(68);
        assert_eq!(choices[0].1.len(), 187);
        app.input_action(68, &["Round Rect".into()]).unwrap();
        assert!(app.enabled(69) && app.enabled(70));
        assert_eq!(app.deck.slides()[0].objects.len(), 1);
        assert!(app.deck.undo());
        assert!(app.deck.slides()[0].objects.is_empty());
        assert!(app.deck.redo());
        let original = app.deck.slides()[0].objects[0].clone();
        let p = original.preset.as_ref().unwrap();
        let handle = p.handles(original.width, original.height)[0];
        let start = Point {
            x: original.x + handle.x,
            y: original.y + handle.y,
        };
        let end = Point {
            x: original.x + 30.0,
            y: original.y,
        };
        app.canvas_event(CanvasEvent::PointerDown(start)).unwrap();
        assert!(matches!(app.drag, Some(Drag::ShapeHandle(0, _))));
        app.canvas_event(CanvasEvent::PointerMove(end)).unwrap();
        assert_eq!(
            app.deck.slides()[0].objects[0],
            original,
            "drag preview must not create history"
        );
        app.canvas_event(CanvasEvent::Cancel).unwrap();
        assert_eq!(app.deck.slides()[0].objects[0], original);
        app.canvas_event(CanvasEvent::PointerDown(start)).unwrap();
        app.canvas_event(CanvasEvent::PointerUp(end)).unwrap();
        let changed = app.deck.slides()[0].objects[0].clone();
        assert_ne!(changed.preset, original.preset);
        assert_eq!(
            (changed.x, changed.y, changed.width, changed.height),
            (original.x, original.y, original.width, original.height)
        );
        app.action(4).unwrap();
        assert_eq!(app.deck.slides()[0].objects[0], original);
        app.action(5).unwrap();
        assert_eq!(app.deck.slides()[0].objects[0], changed);
        let mut rotated = changed.clone();
        rotated.rotation_degrees = 37.0;
        app.deck.update_object(rotated.clone()).unwrap();
        let h = rotated
            .preset
            .as_ref()
            .unwrap()
            .handles(rotated.width, rotated.height)[0];
        let start = object_point(&rotated, rotated.x + h.x, rotated.y + h.y);
        let end = object_point(&rotated, rotated.x + 15.0, rotated.y);
        app.canvas_event(CanvasEvent::PointerDown(start)).unwrap();
        assert!(matches!(app.drag, Some(Drag::ShapeHandle(0, _))));
        app.canvas_event(CanvasEvent::PointerUp(end)).unwrap();
        let actual = &app.deck.slides()[0].objects[0];
        assert_eq!(actual.rotation_degrees, 37.0);
        assert_ne!(actual.preset, rotated.preset);
        let before = app.deck.save_snapshot().unwrap().0;
        assert!(app.input_action(70, &["invalid".into()]).is_err());
        assert_eq!(app.deck.save_snapshot().unwrap().0, before);
    }
    #[test]
    fn screen_and_print_keep_filled_curves_and_shape_text_frame() {
        let mut app = Ppt::new(Presentation::new());
        app.input_action(68, &["Round Rect".into()]).unwrap();
        app.input_action(25, &["Rounded shape".into()]).unwrap();
        let scene = app.canvas_scene().unwrap();
        let curved=scene.items.iter().filter(|i|matches!(i,suite42_app::SceneItem::VectorPath{segments,..} if segments.iter().any(|s|matches!(s,suite42_app::PathSegment::Cubic(..))))).count();
        assert!(curved >= 2);
        assert!(scene.items.iter().any(|i| matches!(
            i,
            suite42_app::SceneItem::VectorPath {
                fill: Some(_),
                stroke: None,
                ..
            }
        )));
        let suite42_app::PrintJob::Scenes(pages) = app.print_job(40).unwrap() else {
            panic!("Expected vector print pages")
        };
        let print = &pages[0].scene;
        assert!(print
            .items
            .iter()
            .any(|i| matches!(i, suite42_app::SceneItem::VectorPath { fill: Some(_), .. })));
        assert!(!print.items.iter().any(|i| matches!(
            i,
            suite42_app::SceneItem::Image { .. } | suite42_app::SceneItem::ImageScaled { .. }
        )));
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;
    use suite42_app::App;
    #[test]
    fn recovery_includes_inline_draft_without_committing_or_losing_cancel() {
        let mut app = Ppt::new(Presentation::new());
        let id = app
            .deck
            .insert_object(ppt42_core::ObjectKind::Text, "hello".into())
            .unwrap();
        let (_, saved) = app.deck.save_snapshot().unwrap();
        app.deck.mark_saved_snapshot(saved);
        app.selected_object = Some(id);
        app.action(58).unwrap();
        app.set_rich_selection((0, 5));
        app.action(59).unwrap();
        let original = app.deck.save_snapshot().unwrap().0;
        let draft = app.rich_draft.clone();
        assert!(app.enabled(40));
        fn has_bold(items: &[suite42_app::SceneItem]) -> bool {
            items.iter().any(|item| match item {
                suite42_app::SceneItem::RichText { paragraphs, .. } => paragraphs
                    .iter()
                    .any(|p| p.runs.iter().any(|r| r.text == "hello" && r.font.bold)),
                suite42_app::SceneItem::Transform { items, .. }
                | suite42_app::SceneItem::OpacityLayer { items, .. }
                | suite42_app::SceneItem::ClippedOffset { items, .. } => has_bold(items),
                _ => false,
            })
        }
        let suite42_app::PrintJob::Scenes(pages) = app.print_job(40).unwrap() else {
            panic!("Expected presentation scenes")
        };
        assert!(pages.iter().any(|page| has_bold(&page.scene.items)));

        let snapshot = app.recovery_snapshot().unwrap().unwrap();
        assert_eq!(snapshot.extension, "json");
        assert_ne!(snapshot.bytes, original);
        let path =
            std::env::temp_dir().join(format!("ppt42-recovery-draft-{}.json", std::process::id()));
        std::fs::write(&path, &snapshot.bytes).unwrap();
        let restored = Presentation::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert!(
            restored.slides()[0].objects[0].paragraphs[0].runs[0]
                .style
                .bold
        );
        assert_eq!(app.deck.save_snapshot().unwrap().0, original);
        assert_eq!(app.rich_draft, draft);
        assert!(app.dirty());
        app.finish_inline_rich(false).unwrap();
        assert!(!app.dirty());
        assert_eq!(app.deck.save_snapshot().unwrap().0, original);
    }
}

#[cfg(test)]
mod word_edit_regression {
    use super::*;
    use suite42_app::App;
    #[test]
    fn word_edit_retains_exact_slide_style_precision_geometry_cancel_and_history(){
        let mut app=Ppt::new(Presentation::new());let id=app.deck.insert_object(ppt42_core::ObjectKind::Text,"😀 speling world".into()).unwrap();let mut object=app.deck.slides()[0].objects.iter().find(|o|o.id==id).unwrap().clone();object.text_style.points=16.3;object.text_style.family="Arial".into();object.text_style.bold=true;app.deck.update_object(object.clone()).unwrap();app.selected_object=Some(id);app.action(58).unwrap();let original=app.rich_object().unwrap();let native:Vec<_>="😀 speling world\r".encode_utf16().collect();
        app.prepare_rich_word(&native,(3,10),"spelling").unwrap();assert_eq!(app.rich_object().unwrap(),original);app.finish_rich_word(false).unwrap();assert_eq!(app.rich_object().unwrap(),original);
        app.prepare_rich_word(&native,(3,10),"spelling").unwrap();app.finish_rich_word(true).unwrap();let mut expected=original.clone();expected.text="😀 spelling world".into();assert_eq!(app.rich_object().unwrap(),expected);app.finish_inline_rich(true).unwrap();assert_eq!(app.deck.slides()[0].objects.iter().find(|o|o.id==id),Some(&expected));app.action(4).unwrap();assert_eq!(app.deck.slides()[0].objects.iter().find(|o|o.id==id),Some(&object));app.action(5).unwrap();assert_eq!(app.deck.slides()[0].objects.iter().find(|o|o.id==id),Some(&expected));
    }
}
#[cfg(test)]
mod chart_ui_tests {
    use super::*;
    use suite42_app::App;
    fn values(request: &suite42_app::InputRequest) -> Vec<String> {
        request.fields.iter().map(|f| f.1.clone()).collect()
    }
    #[test]
    fn chart_dialogs_insert_edit_undo_draw_and_save() {
        let mut app = Ppt::new(Presentation::new());
        assert!(!app.enabled(chart_ui::EDIT));
        assert_eq!(app.input_multiline_fields(chart_ui::INSERT), vec![chart_ui::DATA_FIELD]);
        let mut form = values(&app.input_request(chart_ui::INSERT).unwrap());
        assert_eq!(form[0], "Column");
        assert!(app.input_choices(chart_ui::INSERT)[0].1.contains(&"Doughnut".to_owned()));
        form[1] = "Revenue".into();
        app.input_action(chart_ui::INSERT, &form).unwrap();
        assert!(app.enabled(chart_ui::EDIT) && !app.enabled(25) && !app.enabled(58));
        let scene = app.canvas_scene().unwrap();
        assert!(scene.items.iter().any(|i| matches!(i, suite42_app::SceneItem::TextBox { text, .. } if text == "Revenue")));
        let mut edit = values(&app.input_request(chart_ui::EDIT).unwrap());
        assert!(edit[3].contains("\r\nQ1\t4.3"));
        edit[0] = "Pie".into();
        edit[2] = "No".into();
        edit[3] = "\tShare\r\nA\t1\r\nB\t3".into();
        app.input_action(chart_ui::EDIT, &edit).unwrap();
        let chart = app.selected_chart().unwrap().clone();
        assert_eq!(chart.type_label(), "Pie");
        assert_eq!(chart.categories, vec!["A", "B"]);
        assert!(!chart.legend);
        let wedges = app.canvas_scene().unwrap().items.iter().filter(|i| matches!(i, suite42_app::SceneItem::VectorPath { .. })).count();
        assert_eq!(wedges, 2);
        edit[3] = "\tShare\r\nA\tx".into();
        assert!(app.input_action(chart_ui::EDIT, &edit).is_err());
        app.action(4).unwrap();
        assert_eq!(app.selected_chart().unwrap().type_label(), "Column");
        app.action(5).unwrap();
        // Double-click opens the chart editor through the pending command.
        let object = app.deck.slides()[0].objects[0].clone();
        app.canvas_event(suite42_app::CanvasEvent::DoubleClick(suite42_app::Point { x: object.x + 5.0, y: object.y + 5.0 })).unwrap();
        assert_eq!(app.take_pending_command(), Some(chart_ui::EDIT));
        for format in ["pptx", "odp"] {
            let (_, bytes) = app.save_snapshot(format).unwrap().unwrap();
            let restored = if format == "pptx" {
                ppt42_core::pptx::import(&bytes).unwrap().0
            } else {
                ppt42_core::odp::import(&bytes).unwrap()
            };
            let found = restored.slides()[0].objects[0].chart.clone().unwrap();
            assert_eq!(found.categories, chart.categories);
            assert_eq!(found.type_label(), "Pie");
            assert_eq!(found.series[0].values, chart.series[0].values);
        }
    }
    #[test]
    fn start_window_templates_are_the_core_themes() {
        use suite42_app::App as _;
        let mut app = Ppt::new(Presentation::new());
        let cards = app.templates();
        assert_eq!(cards.iter().map(|c| c.title.clone()).collect::<Vec<_>>(), ppt42_core::theme::Theme::names());
        assert!(cards.iter().all(|c| c.description == "Theme" && c.detail.is_empty()), "every theme card says Theme, as on the Mac");
        let preview = app.template_preview("Midnight").unwrap();
        assert_eq!((preview.width, preview.height, preview.rgba.len()), (160, 90, 160 * 90 * 4));
        let midnight = ppt42_core::theme::Theme::built_in("Midnight").unwrap();
        assert_eq!(&preview.rgba[..3], &midnight.background(), "the thumbnail uses the theme's background");
        app.deck.edit("Old".into(), String::new()).unwrap();
        app.new_from_template("Forest").unwrap();
        assert_eq!(app.deck.theme().map(|t| t.name.as_str()), Some("Forest"));
        assert_eq!(app.deck.slides().len(), 1);
        assert!(!app.deck.slides()[0].title.contains("Old"), "a new deck replaces the old one");
        assert!(!app.can_undo() && !app.dirty(), "a fresh deck has no Undo step and nothing to save");
        assert!(app.new_from_template("Nope").is_err());
        assert_eq!(app.deck.theme().map(|t| t.name.as_str()), Some("Forest"));
    }
    #[test]
    fn theme_dialog_applies_background_and_text_with_undo() {
        let mut app = Ppt::new(Presentation::new());
        app.deck.edit("Title".into(), String::new()).unwrap();
        assert_eq!(app.input_request(THEME).unwrap().fields[0].1, "None");
        assert_eq!(app.input_choices(THEME)[0].1.len(), 7);
        app.input_action(THEME, &["Forest".into()]).unwrap();
        let scene = app.canvas_scene().unwrap();
        assert!(matches!(scene.items[0], suite42_app::SceneItem::Rect { fill: [0xF6, 0xF8, 0xF3], .. }));
        assert!(scene.items.iter().any(|i| matches!(i, suite42_app::SceneItem::TextBox { text, color: [0x1E, 0x2B, 0x22], font, .. } if text == "Title" && font.family == "Georgia")));
        assert!(app.input_action(THEME, &["Missing".into()]).is_err());
        app.action(4).unwrap();
        assert!(app.deck.theme().is_none());
        let (_, bytes) = app.save_snapshot("pptx").unwrap().unwrap();
        app.source = Some(DeckSource::Pptx(ppt42_core::pptx::import(&bytes).unwrap().1));
        assert!(!app.enabled(THEME));
    }
    #[test]
    fn animation_dialog_and_click_steps_in_the_show() {
        use std::time::{Duration, Instant};
        let mut app = Ppt::new(Presentation::new());
        let a = app.deck.insert_object(ppt42_core::ObjectKind::Rectangle, "A".into()).unwrap();
        let b = app.deck.insert_object(ppt42_core::ObjectKind::Ellipse, String::new()).unwrap();
        app.deck.add().unwrap();
        app.deck.select(0).unwrap();
        app.selected_object = Some(a);
        assert_eq!(app.input_request(ANIMATION).unwrap().fields[0].1, "None");
        app.input_action(ANIMATION, &["Fade".into(), "On click".into(), "400".into(), "0".into()]).unwrap();
        app.selected_object = Some(b);
        app.input_action(ANIMATION, &["Fly in".into(), "After previous".into(), "300".into(), "100".into()]).unwrap();
        assert!(app.input_action(ANIMATION, &["Zoom".into(), "On click".into(), "x".into(), "0".into()]).is_err());
        assert!(app.enabled(ANIMATE_EARLIER) && !app.enabled(ANIMATE_LATER));
        app.action(ANIMATE_EARLIER).unwrap();
        assert_eq!(app.deck.slides()[0].animations[0].object, b);
        app.action(4).unwrap();
        assert_eq!(app.deck.slides()[0].animations[0].object, a);
        let edit = app.input_request(ANIMATION).unwrap();
        assert_eq!(edit.fields.iter().map(|f| f.1.as_str()).collect::<Vec<_>>(), ["Fly in", "After previous", "300", "100"]);

        let shapes = |app: &Ppt| app.canvas_scene().unwrap().items.iter().filter(|i| matches!(i, suite42_app::SceneItem::Rect { fill: [220, 230, 245], .. } | suite42_app::SceneItem::Ellipse { .. } | suite42_app::SceneItem::OpacityLayer { .. })).count();
        assert_eq!(shapes(&app), 2);
        let start = Instant::now();
        app.presenting = true;
        app.show = Some(Show::new(start, false));
        assert_eq!(shapes(&app), 0, "entrance effects hide their objects until their click");
        app.show_event(suite42_app::CanvasEvent::Key { code: 39, modifiers: 0 }, start).unwrap();
        assert_eq!(app.deck.current(), 0);
        assert_eq!(app.show.as_ref().unwrap().step, 1);
        assert!(app.show_tick(start + Duration::from_millis(100)));
        app.show.as_mut().unwrap().step_since = Instant::now() - Duration::from_millis(200);
        let partial = app.canvas_scene().unwrap();
        assert!(partial.items.iter().any(|i| matches!(i, suite42_app::SceneItem::OpacityLayer { opacity, .. } if *opacity > 60 && *opacity < 200)));
        app.show.as_mut().unwrap().step_since = Instant::now() - Duration::from_secs(5);
        assert_eq!(shapes(&app), 2);
        app.show_event(suite42_app::CanvasEvent::Key { code: 37, modifiers: 0 }, start).unwrap();
        assert_eq!((app.deck.current(), app.show.as_ref().unwrap().step), (0, 0));
        assert_eq!(shapes(&app), 0);
        app.show_event(suite42_app::CanvasEvent::Key { code: 39, modifiers: 0 }, start).unwrap();
        app.show_event(suite42_app::CanvasEvent::Key { code: 39, modifiers: 0 }, start).unwrap();
        assert_eq!((app.deck.current(), app.show.as_ref().unwrap().step), (1, 0));
        app.show_event(suite42_app::CanvasEvent::Key { code: 37, modifiers: 0 }, start).unwrap();
        assert_eq!((app.deck.current(), app.show.as_ref().unwrap().step), (0, 1));
        assert_eq!(shapes(&app), 2, "a revisited slide shows its finished animations");
    }
}

#[cfg(all(test, not(windows)))]
mod linux_window {
    #[test]
    fn linux_window_states() {
        let dir = std::env::temp_dir().join(format!("off42-ui-{}-{}", env!("CARGO_PKG_NAME"), std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        #[allow(unused_variables)]
        let sample: Option<std::path::PathBuf> = {
            use suite42_app::App as _;
            let p = dir.join("Quarterly results.json");
            let mut app = super::Ppt::new(super::Presentation::new());
            app.edit("Quarterly results\r\nRevenue +12%\r\nCosts flat\r\n148 new customers".into()).unwrap();
            app.action(10).unwrap();
            app.edit("Where growth came from\r\nSmall business\r\nNew regions".into()).unwrap();
            app.action(10).unwrap();
            app.edit("Next quarter\r\nBrowser version\r\nTablets".into()).unwrap();
            app.select(0);
            egui42::save_as(&mut app, &p).unwrap();
            Some(p)
        };
        egui42::testing::capture_states(env!("CARGO_PKG_NAME"), || Box::new(super::Ppt::new(super::Presentation::new())), sample.as_deref(), &["Slides", "Slide", "Slide text"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The Linux host prints through CUPS: every slide becomes a PDF page of the slide's proportions.
#[cfg(all(test, not(windows)))]
mod linux_print {
    use super::*;
    use suite42_app::App;
    #[test]
    fn slides_print_as_a_pdf() {
        let app = Ppt::new(Presentation::new());
        let job = app.print_job(app.default_print_command().unwrap()).unwrap();
        let suite42_app::PrintJob::Scenes(pages) = &job else { panic!("slides print as scenes") };
        let (pdf, fit) = suite42_app::print_pdf::job_pdf(job.clone()).unwrap();
        assert!(fit);
        let doc = lopdf::Document::load_mem(&pdf).unwrap();
        assert_eq!(doc.get_pages().len(), pages.len());
        assert!(!pages.is_empty());
    }
}
