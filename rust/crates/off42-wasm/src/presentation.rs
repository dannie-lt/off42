//! Presentations: engine calls for the web editor that go beyond the shared office conversions. Logic lives in plain functions
//! (tested natively in this module); the JavaScript exports sit in the `js` submodule, which only builds for wasm32.
//! Each web app stream owns its module so parallel work does not touch `bindings.rs` or `lib.rs`.
//!
//! An open deck is a presentation session: the PPT42 core deck (`ppt42_core::Presentation`), the package it came from
//! (kept so a same-format save writes back the parts the core does not edit) and an Undo history. The page sends
//! commands as JSON (`commands.rs`); one request is one Undo step, and a request that fails changes nothing. Slides
//! are drawn by `render.rs` from the same scene the PPT42 PDF export and the Windows/Linux editor use.

use crate::Result;
use ppt42_core::Presentation;
use serde_json::{json, Value};
use std::{cell::RefCell, collections::BTreeMap};
use suite42_app::office::{presentation_encode, presentation_open, DeckSource};

mod commands;
mod pdf;
mod render;
#[cfg(test)]
mod tests;

pub use pdf::images_pdf;

/// Undo steps kept per deck, and the memory they may hold (conservative estimate including shared pictures).
const HISTORY_STEPS: usize = 100;
const HISTORY_BYTES: usize = 384 * 1024 * 1024;

pub struct Deck {
    deck: Presentation,
    source: Option<DeckSource>,
    file_history: bool,
    undo: Vec<(Presentation, u64, usize)>,
    redo: Vec<(Presentation, u64, usize)>,
    generation: u64,
    next_generation: u64,
    saved: u64,
}

impl Deck {
    /// A new deck: one title slide (title and subtitle boxes), with nothing to undo.
    pub fn blank() -> Self {
        let mut d = Self::with(Presentation::new(), None);
        let _ = commands::place_layout(&mut d, "title", &[None, None]);
        d.deck = d.deck.snapshot_copy();
        d
    }

    /// A new deck in a built-in theme (the start screen's theme cards), with nothing to undo and nothing unsaved.
    pub fn blank_themed(theme: &str) -> Result<Self> {
        let mut d = Self::blank();
        if !theme.trim().is_empty() {
            d.apply(&json!({ "command": "set_theme", "name": theme }).to_string(), &[])?;
            d.undo.clear();
            d.redo.clear();
            d.saved = d.generation;
        }
        Ok(d)
    }

    pub fn open(bytes: &[u8], format: &str) -> Result<Self> {
        let (deck, source) = presentation_open(bytes, format)?;
        Ok(Self::with(deck, Some(source)))
    }

    fn with(mut deck: Presentation, source: Option<DeckSource>) -> Self {
        deck.set_history_limit(0);
        let _ = deck.select(0);
        Self { deck, source, file_history: false, undo: Vec::new(), redo: Vec::new(), generation: 0, next_generation: 1, saved: 0 }
    }

    pub fn deck(&self) -> &Presentation {
        &self.deck
    }

    pub fn source(&self) -> Option<&DeckSource> {
        self.source.as_ref()
    }

    /// Slide coordinates: PPTX geometry is normalized to 720 × 405, ODP geometry is in points of the page.
    pub fn space(&self) -> (f64, f64) {
        match &self.source {
            Some(DeckSource::Odp(s)) => s.size_points().unwrap_or((720.0, 405.0)),
            _ => (720.0, 405.0),
        }
    }

    /// The physical slide size in points.
    pub fn size(&self) -> (f64, f64) {
        match &self.source {
            Some(DeckSource::Pptx(s)) => s.size_points(),
            Some(DeckSource::Odp(s)) => s.size_points().unwrap_or((720.0, 405.0)),
            None => (720.0, 405.0),
        }
    }

    /// Text sizes are physical points even where geometry is normalized: divide by this for slide units.
    pub fn text_scale(&self) -> f64 {
        let scale = self.size().0 / self.space().0;
        if scale.is_finite() && scale > 0.0 { scale } else { 1.0 }
    }

    pub fn use_file_history(&mut self) {
        self.file_history = true;
        self.undo.clear();
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn is_dirty(&self) -> bool {
        self.generation != self.saved
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.generation;
    }

    /// Runs a request (one command or an array) as one Undo step; on failure the deck is left as it was.
    pub fn apply(&mut self, request: &str, media: &[u8]) -> Result<String> {
        let request: Value = serde_json::from_str(request).map_err(|e| format!("Invalid command: {e}"))?;
        let (list, single) = match request {
            Value::Array(items) => (items, false),
            item => (vec![item], true),
        };
        if list.len() > 1000 {
            return Err("At most 1000 commands per request".into());
        }
        let before = self.deck.snapshot_copy();
        let mut results = Vec::with_capacity(list.len());
        for command in list {
            match commands::run(self, command, media) {
                Ok(value) => results.push(value),
                Err(error) => {
                    self.deck = before;
                    return Err(error);
                }
            }
        }
        if self.deck.slides() != before.slides() || self.deck.theme() != before.theme() {
            if !self.file_history {
                let weight = weight(&before);
                self.undo.push((before, self.generation, weight));
                self.trim();
            }
            self.redo.clear();
            self.generation = self.next_generation;
            self.next_generation += 1;
        }
        let value = if single { results.into_iter().next().unwrap_or(Value::Null) } else { Value::Array(results) };
        Ok(json!({ "result": value, "current": self.deck.current(), "status": self.status() }).to_string())
    }

    fn trim(&mut self) {
        if self.undo.len() > HISTORY_STEPS {
            self.undo.remove(0);
        }
        // First use the cheap upper estimate. Only count shared allocations when
        // the estimate would evict a revision that might fit.
        let estimate = self.undo.iter().fold(0usize, |n, s| n.saturating_add(s.2));
        if estimate <= HISTORY_BYTES || self.undo.len() <= 1 { return; }
        let mut seen = std::collections::HashSet::new();
        let mut total = 0usize;
        let mut retained = 0;
        for (state, _, cost) in self.undo.iter().rev() {
            let mut unique = *cost;
            for object in state.slides().iter().flat_map(|s| &s.objects) {
                if !object.media.is_empty() && !seen.insert(object.media.as_ptr()) {
                    unique = unique.saturating_sub(object.media.len());
                }
            }
            total = total.saturating_add(unique);
            if total > HISTORY_BYTES && retained > 0 { break; }
            retained += 1;
        }
        self.undo.drain(..self.undo.len() - retained);
    }

    pub fn undo(&mut self) -> bool {
        let Some((state, generation, _)) = self.undo.pop() else { return false };
        let current = std::mem::replace(&mut self.deck, state);
        let w = weight(&current);
        self.redo.push((current, self.generation, w));
        self.generation = generation;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some((state, generation, _)) = self.redo.pop() else { return false };
        let current = std::mem::replace(&mut self.deck, state);
        let w = weight(&current);
        self.undo.push((current, self.generation, w));
        self.generation = generation;
        true
    }

    pub fn status(&self) -> Value {
        json!({ "canUndo": self.can_undo(), "canRedo": self.can_redo(), "dirty": self.is_dirty() })
    }

    /// Deck overview for the slide strip, inspector and outline: slides with their outline text and permissions.
    pub fn state(&self) -> Value {
        let slides: Vec<Value> = self
            .deck
            .slides()
            .iter()
            .map(|slide| {
                let [title, body] = self.outline(slide);
                let id = slide.source_identity();
                json!({
                    "id": slide.id,
                    "title": title,
                    "body": body,
                    "notes": slide.notes,
                    "hidden": slide.hidden,
                    "objects": slide.objects.len(),
                    "canEditNotes": self.can_edit_notes(id),
                    "canDelete": self.can_delete(id),
                    "canDuplicate": self.can_duplicate(id),
                    "canHide": self.can_hide(id),
                })
            })
            .collect();
        let (sw, sh) = self.space();
        let (w, h) = self.size();
        json!({
            "slides": slides,
            "current": self.deck.current(),
            "space": { "width": sw, "height": sh },
            "size": { "width": w, "height": h },
            "textScale": self.text_scale(),
            "theme": self.deck.theme().map(|t| t.name.clone()),
            "themes": ppt42_core::theme::BUILT_IN.iter().map(|t| json!({
                "name": t.0, "background": hex(t.1[1]), "text": hex(t.1[0]), "accent": hex(t.1[4]),
                "major": t.2, "minor": t.3,
            })).collect::<Vec<_>>(),
            "format": self.source.as_ref().map(|s| s.format()),
            "canAdd": self.can_add(),
            "status": self.status(),
        })
    }

    /// The text boxes that hold a slide's outline title and body: placeholders with those roles, or (on slides
    /// without placeholders, like the ones off42 writes) the first and second text boxes.
    pub(crate) fn text_slots(&self, slide: &ppt42_core::Slide) -> [Option<u64>; 2] {
        use ppt42_core::{ObjectKind, OutlineRole};
        let id = slide.source_identity();
        let role = |object: u64| match &self.source {
            Some(DeckSource::Pptx(s)) => s.outline_role(id, object),
            Some(DeckSource::Odp(s)) => s.outline_role(id, object),
            None => None,
        };
        let texts: Vec<u64> = slide.objects.iter().filter(|o| o.kind == ObjectKind::Text).map(|o| o.id).collect();
        if texts.iter().all(|o| role(*o).is_none()) {
            [texts.first().copied(), texts.get(1).copied()]
        } else {
            [
                texts.iter().copied().find(|o| role(*o) == Some(OutlineRole::Title)),
                texts.iter().copied().find(|o| role(*o) == Some(OutlineRole::Body)),
            ]
        }
    }

    /// Outline title and body of a slide (its own text, else its title and body text boxes).
    pub(crate) fn outline(&self, slide: &ppt42_core::Slide) -> [String; 2] {
        let slots = self.text_slots(slide);
        let text = |slot: Option<u64>, native: &str| {
            if native.is_empty() {
                slot.and_then(|id| slide.objects.iter().find(|o| o.id == id)).map(|o| o.text.clone()).unwrap_or_default()
            } else {
                native.to_owned()
            }
        };
        [text(slots[0], &slide.title), text(slots[1], &slide.body)]
    }

    pub fn save(&self, format: &str) -> Result<Vec<u8>> {
        presentation_encode(&self.deck, self.source.as_ref(), format)
    }

    /// One slide as [`deck_slide`] gives it (SVG and, with `{"objects": true}`, the editable objects), for hosts that
    /// keep the deck themselves.
    pub fn slide_json(&self, index: usize, options: &str) -> Result<Value> {
        render::slide(self, index, options)
    }

    /// The deck as a PDF with the options of `crate::presentation_pdf` (see [`deck_pdf`]).
    pub fn pdf(&self, options: &str) -> Result<Vec<u8>> {
        let options = suite42_app::print_pdf::slide_pdf_options(options)?;
        suite42_app::slides::pdf::export_with(&self.deck, self.source.as_ref(), options)
    }

    // Permissions of the source package: what the overlay writers can write back without losing content.

    fn can_edit_notes(&self, slide: u64) -> bool {
        match &self.source {
            Some(DeckSource::Pptx(s)) => s.can_edit_notes(slide),
            Some(DeckSource::Odp(s)) => s.can_edit_notes(slide),
            None => true,
        }
    }

    fn can_delete(&self, slide: u64) -> bool {
        self.deck.slides().len() > 1
            && match &self.source {
                Some(DeckSource::Pptx(s)) => s.can_delete(),
                Some(DeckSource::Odp(s)) => s.can_delete_slide(slide),
                None => true,
            }
    }

    fn can_duplicate(&self, slide: u64) -> bool {
        self.deck.slides().len() < 200
            && match &self.source {
                Some(DeckSource::Pptx(s)) => s.can_duplicate(slide),
                _ => true,
            }
    }

    fn can_add(&self) -> bool {
        self.deck.slides().len() < 200
            && match &self.source {
                Some(DeckSource::Pptx(s)) => s.can_add(),
                _ => true,
            }
    }

    fn can_hide(&self, slide: u64) -> bool {
        match &self.source {
            Some(DeckSource::Odp(s)) => s.can_edit_visibility(slide),
            _ => true,
        }
    }

    fn can_edit_text(&self, slide: u64, object: u64) -> bool {
        match &self.source {
            Some(DeckSource::Pptx(s)) => s.can_edit_text(slide, object),
            Some(DeckSource::Odp(s)) => s.can_edit_text(slide, object),
            None => true,
        }
    }

    fn can_edit_rich(&self, slide: u64, object: u64) -> bool {
        match &self.source {
            Some(DeckSource::Pptx(s)) => s.can_edit_rich(slide, object),
            Some(DeckSource::Odp(s)) => s.can_edit_rich(slide, object),
            None => true,
        }
    }

    fn can_rotate(&self, slide: u64, object: u64) -> bool {
        match &self.source {
            Some(DeckSource::Pptx(s)) => s.can_rotate(slide, object),
            _ => true,
        }
    }

    fn can_edit_cell(&self, slide: u64, object: u64, row: usize, column: usize) -> bool {
        match &self.source {
            Some(DeckSource::Pptx(s)) => s.can_edit_cell(slide, object, row, column),
            Some(DeckSource::Odp(s)) => s.can_edit_cell(slide, object, row, column),
            None => true,
        }
    }

    fn is_original(&self, slide: u64, object: u64) -> bool {
        match &self.source {
            Some(DeckSource::Pptx(s)) => s.is_original_object(slide, object),
            Some(DeckSource::Odp(s)) => s.is_original_object(slide, object),
            None => false,
        }
    }
}

fn weight(deck: &Presentation) -> usize {
    let mut total = 64usize * 1024;
    for slide in deck.slides() {
        total = total.saturating_add(slide.notes.len() + slide.title.len() + slide.body.len());
        for object in &slide.objects {
            total = total.saturating_add(std::mem::size_of_val(object))
                .saturating_add(object.media.len()).saturating_add(object.text.len());
            for cell in object.cells.iter().flatten() {
                total = total.saturating_add(cell.len());
            }
        }
    }
    total
}

pub(crate) fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

// MARK: - Open decks

thread_local! {
    static DECKS: RefCell<BTreeMap<u32, Deck>> = const { RefCell::new(BTreeMap::new()) };
    static NEXT: std::cell::Cell<u32> = const { std::cell::Cell::new(1) };
}

fn keep(deck: Deck) -> Result<u32> {
    DECKS.with_borrow_mut(|decks| {
        if decks.len() >= 16 {
            return Err("Too many open presentations: close one first".into());
        }
        let id = NEXT.get();
        NEXT.set(id.checked_add(1).ok_or("Too many presentations")?);
        decks.insert(id, deck);
        Ok(id)
    })
}

fn with<T>(id: u32, f: impl FnOnce(&mut Deck) -> Result<T>) -> Result<T> {
    DECKS.with_borrow_mut(|decks| f(decks.get_mut(&id).ok_or("This presentation is no longer open; open it again.")?))
}

/// A new deck (one title slide), in the built-in `theme` unless it is empty; returns its handle.
pub fn deck_new(theme: &str) -> Result<u32> {
    keep(Deck::blank_themed(theme)?)
}

/// Opens a PPTX or ODP file; returns its handle.
pub fn deck_open(bytes: &[u8], format: &str) -> Result<u32> {
    keep(Deck::open(bytes, format)?)
}

/// Applies a request (see `commands.rs`); `media` carries the bytes of an inserted picture.
pub fn deck_apply(id: u32, request: &str, media: &[u8]) -> Result<String> {
    with(id, |d| d.apply(request, media))
}

pub fn deck_undo(id: u32) -> Result<String> {
    with(id, |d| Ok(json!({ "changed": d.undo(), "current": d.deck.current(), "status": d.status() }).to_string()))
}

pub fn deck_redo(id: u32) -> Result<String> {
    with(id, |d| Ok(json!({ "changed": d.redo(), "current": d.deck.current(), "status": d.status() }).to_string()))
}

pub fn deck_state(id: u32) -> Result<String> {
    with(id, |d| Ok(d.state().to_string()))
}

/// One slide: its SVG and, with `{"objects": true}`, the editable objects. Options: `objects`, `prompts`
/// (`{"title": "...", "text": "..."}` drawn in empty text boxes) and `selection` (unused by the renderer).
pub fn deck_slide(id: u32, index: usize, options: &str) -> Result<String> {
    with(id, |d| render::slide(d, index, options).map(|v| v.to_string()))
}

/// Bytes of a picture the slide SVG refers to by key (`off42-media:KEY`).
pub fn deck_media(id: u32, key: &str) -> Result<Vec<u8>> {
    with(id, |d| render::media(d, key))
}

pub fn deck_save(id: u32, format: &str) -> Result<Vec<u8>> {
    with(id, |d| d.save(format))
}

/// The open deck as a PDF with the options of `crate::presentation_pdf` (slides, notes pages or handouts).
pub fn deck_pdf(id: u32, options: &str) -> Result<Vec<u8>> {
    let options = suite42_app::print_pdf::slide_pdf_options(options)?;
    with(id, |d| suite42_app::slides::pdf::export_with(&d.deck, d.source.as_ref(), options))
}

pub fn deck_mark_saved(id: u32) -> Result<()> {
    with(id, |d| {
        d.mark_saved();
        Ok(())
    })
}

/// Preset shape names offered by Insert › Shape.
pub fn deck_shapes() -> String {
    json!(ppt42_core::geometry::catalog().iter().map(|d| d.name.as_str()).collect::<Vec<_>>()).to_string()
}

pub fn deck_close(id: u32) {
    DECKS.with_borrow_mut(|decks| decks.remove(&id));
}

#[cfg(target_arch = "wasm32")]
mod js {
    use wasm_bindgen::prelude::*;

    type JsResult<T> = std::result::Result<T, JsError>;

    fn js<T>(result: crate::Result<T>) -> JsResult<T> {
        result.map_err(|e| JsError::new(&e))
    }

    #[wasm_bindgen(js_name = deckNew)]
    pub fn deck_new(theme: &str) -> JsResult<u32> {
        js(super::deck_new(theme))
    }

    #[wasm_bindgen(js_name = deckOpen)]
    pub fn deck_open(bytes: &[u8], format: &str) -> JsResult<u32> {
        js(super::deck_open(bytes, format))
    }

    #[wasm_bindgen(js_name = deckApply)]
    pub fn deck_apply(id: u32, request: &str, media: Option<Vec<u8>>) -> JsResult<String> {
        js(super::deck_apply(id, request, media.as_deref().unwrap_or_default()))
    }

    #[wasm_bindgen(js_name = deckUndo)]
    pub fn deck_undo(id: u32) -> JsResult<String> {
        js(super::deck_undo(id))
    }

    #[wasm_bindgen(js_name = deckRedo)]
    pub fn deck_redo(id: u32) -> JsResult<String> {
        js(super::deck_redo(id))
    }

    #[wasm_bindgen(js_name = deckState)]
    pub fn deck_state(id: u32) -> JsResult<String> {
        js(super::deck_state(id))
    }

    #[wasm_bindgen(js_name = deckSlide)]
    pub fn deck_slide(id: u32, index: usize, options: &str) -> JsResult<String> {
        js(super::deck_slide(id, index, options))
    }

    #[wasm_bindgen(js_name = deckMedia)]
    pub fn deck_media(id: u32, key: &str) -> JsResult<Vec<u8>> {
        js(super::deck_media(id, key))
    }

    #[wasm_bindgen(js_name = deckSave)]
    pub fn deck_save(id: u32, format: &str) -> JsResult<Vec<u8>> {
        js(super::deck_save(id, format))
    }

    /// The open deck as a PDF: `options` JSON `{"layout": "slides" | "notes" | "handouts", "handouts": n,
    /// "hidden": bool}` or empty.
    #[wasm_bindgen(js_name = deckPdf)]
    pub fn deck_pdf(id: u32, options: &str) -> JsResult<Vec<u8>> {
        js(super::deck_pdf(id, options))
    }

    #[wasm_bindgen(js_name = deckMarkSaved)]
    pub fn deck_mark_saved(id: u32) -> JsResult<()> {
        js(super::deck_mark_saved(id))
    }

    #[wasm_bindgen(js_name = deckShapes)]
    pub fn deck_shapes() -> String {
        super::deck_shapes()
    }

    #[wasm_bindgen(js_name = deckClose)]
    pub fn deck_close(id: u32) {
        super::deck_close(id)
    }

    /// A PDF of slide pictures (JPEG); `pages` is JSON `[{"length", "width", "height"}]` describing `data` in order.
    #[wasm_bindgen(js_name = deckImagesPdf)]
    pub fn deck_images_pdf(width: f64, height: f64, data: &[u8], pages: &str) -> JsResult<Vec<u8>> {
        js(super::images_pdf(width, height, data, pages))
    }
}
