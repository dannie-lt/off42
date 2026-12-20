//! Document commands over doc42-core. Positions are `{id, offset}`: a body paragraph id and an offset in Unicode
//! characters (code points) within its text; the core works in UTF-8 bytes and the conversion happens here.

use crate::{Result, Rgb};
use doc42_core::rich::{
    ops, Alignment, Block, Error as DocError, Format, ListMarker, Paragraph, ParagraphStyle, Position, RichDocument,
    Run, Selection, State, TextStyle,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

mod objects;
mod review;
use review::TextPosition;

pub fn format(name: &str) -> Result<Format> {
    Ok(match name.trim().trim_start_matches('.').to_ascii_lowercase().as_str() {
        "doc42" => Format::Project,
        "docx" => Format::Docx,
        "odt" => Format::Odt,
        "rtf" => Format::Rtf,
        "md" | "markdown" => Format::Markdown,
        "html" | "htm" => Format::Html,
        "txt" | "text" => Format::Text,
        "epub" => Format::Epub,
        "doc" => Format::Doc,
        other => return Err(format!("Unsupported document format: {other}")),
    })
}

/// A position in a body paragraph: id and character offset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pos {
    pub id: u64,
    pub offset: usize,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Marks {
    #[serde(default)]
    bold: Option<bool>,
    #[serde(default)]
    italic: Option<bool>,
    #[serde(default)]
    underline: Option<bool>,
    /// Text colour, or "none" for the automatic colour.
    #[serde(default)]
    color: Option<Paint>,
    /// Font family name, stored as written (the library's substitutes apply only when drawing).
    #[serde(default)]
    font: Option<String>,
    #[serde(default)]
    strike: Option<bool>,
    /// Font size in points (1–400).
    #[serde(default)]
    size: Option<f64>,
    /// Highlight colour, or "none" to remove it.
    #[serde(default)]
    highlight: Option<Paint>,
    /// "superscript", "subscript" or "baseline".
    #[serde(default)]
    position: Option<TextPosition>,
}

/// A colour that may also be "none" (highlight off).
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(try_from = "String")]
enum Paint {
    None,
    Rgb(u32),
}

impl TryFrom<String> for Paint {
    type Error = &'static str;

    fn try_from(value: String) -> std::result::Result<Self, Self::Error> {
        if value.eq_ignore_ascii_case("none") {
            return Ok(Self::None);
        }
        Rgb::try_from(value).map(|Rgb(c)| Self::Rgb(c)).map_err(|_| "Expected a color in #RRGGBB format or \"none\"")
    }
}

fn half_points(size: f64) -> Result<u16> {
    if !(1.0..=400.0).contains(&size) {
        return Err("Font size must be between 1 and 400 points".into());
    }
    Ok((size * 2.0).round() as u16)
}

impl Marks {
    fn check(&self) -> Result<()> {
        if let Some(size) = self.size {
            half_points(size)?;
        }
        Ok(())
    }
    fn apply(&self, style: &TextStyle) -> TextStyle {
        let mut s = style.clone();
        if let Some(v) = self.bold {
            s.bold = v;
        }
        if let Some(v) = self.italic {
            s.italic = v;
        }
        if let Some(v) = self.underline {
            s.underline = v;
        }
        if let Some(paint) = self.color {
            s.color = match paint {
                Paint::None => None,
                Paint::Rgb(rgb) => Some(rgb),
            };
            s.theme_color = None;
            s.theme_tint = None;
            s.theme_shade = None;
        }
        if let Some(font) = &self.font {
            s.font = font.clone();
        }
        if let Some(v) = self.strike {
            s.strike = v;
        }
        if let Some(size) = self.size {
            s.size_half_points = (size * 2.0).round().clamp(2.0, 800.0) as u16;
        }
        match self.highlight {
            Some(Paint::None) => s.highlight = None,
            Some(Paint::Rgb(c)) => s.highlight = Some(c),
            None => {}
        }
        if let Some(position) = self.position {
            ops::set_text_position(&mut s, position.value());
        }
        s
    }
    fn is_empty(&self) -> bool {
        self.bold.is_none()
            && self.italic.is_none()
            && self.underline.is_none()
            && self.color.is_none()
            && self.font.is_none()
            && self.strike.is_none()
            && self.size.is_none()
            && self.highlight.is_none()
            && self.position.is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StyleName {
    Normal,
    Heading1,
    Heading2,
    Heading3,
    BulletList,
    NumberedList,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Align {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NewParagraph {
    text: String,
    style: StyleName,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    /// Replace the range `at`..`to` (or insert at `at`) with text; line breaks start new paragraphs. `marks`
    /// overrides the formatting of the inserted text; `typing` joins consecutive typing into one Undo step.
    InsertText {
        at: Pos,
        #[serde(default)]
        to: Option<Pos>,
        text: String,
        #[serde(default)]
        marks: Option<Marks>,
        #[serde(default)]
        typing: bool,
    },
    /// Delete from one position to another (across paragraphs: the rest joins the first paragraph).
    Delete { from: Pos, to: Pos },
    /// Enter: split the paragraph at `at` (replacing `at`..`to`). In an empty list item it ends the list instead.
    SplitParagraph {
        at: Pos,
        #[serde(default)]
        to: Option<Pos>,
    },
    SetParagraphStyle { ids: Vec<u64>, style: StyleName },
    SetAlignment { ids: Vec<u64>, alignment: Align },
    /// Paragraph indents in points (only the given ones change): `left_pt`, `first_line_pt` (relative to the left
    /// indent; negative hangs) and `right_pt`, each -1584 to 1584 (22 inches; left and right at least 0).
    SetParagraphIndent {
        ids: Vec<u64>,
        #[serde(default)]
        left_pt: Option<f64>,
        #[serde(default)]
        first_line_pt: Option<f64>,
        #[serde(default)]
        right_pt: Option<f64>,
    },
    /// Replaces the tab stops of the paragraphs (an empty list restores the default stops). Positions are points
    /// from the left indent's origin (0–5000), at most 64; only left-aligned stops are stored.
    SetTabStops { ids: Vec<u64>, stops: Vec<TabStop> },
    /// Apply the supplied marks over `from`..`to`, or occurrences of `find` (in `ids` or everywhere), or all of `ids`.
    ApplyTextStyle {
        #[serde(default)]
        from: Option<Pos>,
        #[serde(default)]
        to: Option<Pos>,
        #[serde(default)]
        ids: Option<Vec<u64>>,
        #[serde(default)]
        find: Option<String>,
        #[serde(default)]
        match_case: bool,
        #[serde(default)]
        bold: Option<bool>,
        #[serde(default)]
        italic: Option<bool>,
        #[serde(default)]
        underline: Option<bool>,
        #[serde(default)]
        color: Option<Paint>,
        #[serde(default)]
        font: Option<String>,
        #[serde(default)]
        strike: Option<bool>,
        #[serde(default)]
        size: Option<f64>,
        #[serde(default)]
        highlight: Option<Paint>,
        /// "superscript", "subscript" or "baseline".
        #[serde(default)]
        position: Option<TextPosition>,
    },
    /// With id and find: every occurrence in that paragraph; find only: everywhere; id only: the whole paragraph.
    ReplaceText {
        #[serde(default)]
        id: Option<u64>,
        #[serde(default)]
        find: Option<String>,
        replace: String,
        /// Whether `find` everywhere compares letter case (default true).
        #[serde(default)]
        match_case: Option<bool>,
    },
    /// Replace `length` characters at `offset` of one paragraph (body or table cell); the replacement takes the style
    /// of the first replaced character.
    ReplaceRange { id: u64, offset: usize, length: usize, text: String },
    /// New paragraphs after `after_id` (0: at the start).
    InsertParagraphs { after_id: u64, paragraphs: Vec<NewParagraph> },
    InsertTable { after_id: u64, rows: Vec<Vec<String>> },
    /// A picture after `after_id`: with credit and source (stock pictures) a caption paragraph follows it; without
    /// them (the user's own picture, a signature or stamp) it stands alone, `width_pt` wide or at its natural size.
    InsertImage { after_id: u64, picture: objects::Picture },
    /// Page size and margins in millimetres, for every section.
    SetPageSetup {
        width_mm: f64,
        height_mm: f64,
        margin_top_mm: f64,
        margin_right_mm: f64,
        margin_bottom_mm: f64,
        margin_left_mm: f64,
    },
    AcceptRevision { id: u64 },
    RejectRevision { id: u64 },
    ResolveAllRevisions { accept: bool },
    SetTrackChanges { on: bool },
    ResizeImage { id: u64, width_px: u32 },
    RemoveObject { id: u64 },
    ReadTable { id: u64, row: Option<usize>, col: Option<usize>, rows: Option<usize>, cols: Option<usize> },
    EditTableStructure { id: u64, axis: objects::Axis, operation: objects::Operation, index: usize },
    MergeTableCells { id: u64, top: usize, left: usize, bottom: usize, right: usize },
    SplitTableCell { id: u64, row: usize, col: usize },
    DeleteParagraphs { ids: Vec<u64> },
    DocumentContext { start: Option<Pos>, end: Option<Pos> },
    GetOutline { offset: Option<usize>, limit: Option<usize> },
    ReadRange { ids: Vec<u64>, start: Option<usize>, length: Option<usize> },
    Find {
        text: String,
        #[serde(default)]
        match_case: bool,
        /// Most matches to return (default 50, at most 1000).
        #[serde(default)]
        limit: Option<usize>,
    },
    /// A comment on text of one paragraph (`from`..`to`); returns `{comment: id}`.
    AddComment {
        from: Pos,
        to: Pos,
        text: String,
        #[serde(default)]
        author: Option<String>,
    },
    /// A reply in the thread of comment `id` (stored as a comment on the same text).
    ReplyComment {
        id: u64,
        text: String,
        #[serde(default)]
        author: Option<String>,
    },
    /// New text and/or resolved state (resolving a comment resolves its thread).
    EditComment {
        id: u64,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        resolved: Option<bool>,
    },
    /// Deletes a comment (the first comment of a thread with its replies).
    DeleteComment { id: u64 },
    /// `{comments: [{id, author, date, text, resolved, start, end, quote, replyTo}]}` in reading order.
    ListComments {},
    /// Links `from`..`to` to `url` (http, https, mailto, tel or #bookmark); without `url` removes the link.
    SetLink {
        from: Pos,
        to: Pos,
        #[serde(default)]
        url: Option<String>,
    },
    /// Splits the paragraph at `at` so the text after it starts on a new page.
    InsertPageBreak { at: Pos },
    /// Whether the paragraphs start on a new page.
    SetPageBreakBefore { ids: Vec<u64>, on: bool },
    /// Space before and after in points (0–1584) and line spacing: `line` lines (0.5–5) or `line_exact_pt`.
    SetSpacing {
        ids: Vec<u64>,
        #[serde(default)]
        before_pt: Option<f64>,
        #[serde(default)]
        after_pt: Option<f64>,
        #[serde(default)]
        line: Option<f64>,
        #[serde(default)]
        line_exact_pt: Option<f64>,
    },
    /// Makes paragraphs checklist items (a ☐ box before the text) or removes the box.
    SetChecklist { ids: Vec<u64>, on: bool },
    /// Ticks (☒) or clears (☐) a checklist item; without `checked` toggles it.
    SetChecked {
        id: u64,
        #[serde(default)]
        checked: Option<bool>,
    },
    /// Replaces the text of a table cell (0-based row and column); line breaks make paragraphs in the cell.
    SetCellText { id: u64, row: usize, col: usize, text: String },
}

impl Command {
    fn reads_only(&self) -> bool {
        matches!(self, Self::DocumentContext { .. } | Self::GetOutline { .. } | Self::ReadRange { .. } | Self::Find { .. } | Self::ReadTable { .. } | Self::ListComments { .. })
    }
    /// Review commands work in documents with tracked changes, which are otherwise read-only here.
    fn reviews(&self) -> bool {
        matches!(
            self,
            Self::AcceptRevision { .. } | Self::RejectRevision { .. } | Self::ResolveAllRevisions { .. } | Self::SetTrackChanges { .. }
        ) || self.reads_only()
    }
}

pub struct DocumentSession {
    pub(crate) doc: RichDocument,
    /// Where consecutive typing would continue (the caret after the last typed text).
    typing: Option<Pos>,
}

fn failed(e: DocError) -> String {
    e.to_string()
}

impl DocumentSession {
    pub(crate) fn editing_copy(&self) -> Self {
        Self { doc: self.doc.editing_copy(), typing: None }
    }

    pub fn blank() -> Self {
        let mut doc = RichDocument::new();
        doc.set_history_limit(crate::HISTORY_DEPTH);
        Self { doc, typing: None }
    }

    pub fn open(bytes: &[u8], from: &str) -> Result<Self> {
        let mut doc = RichDocument::decode(bytes, format(from)?).map_err(failed)?;
        doc.set_history_limit(crate::HISTORY_DEPTH);
        Ok(Self { doc, typing: None })
    }

    pub fn document(&self) -> &RichDocument {
        &self.doc
    }

    /// Why the document cannot be edited here, if it cannot.
    pub fn read_only_reason(&self) -> Option<&'static str> {
        let s = self.doc.state();
        if s.track_changes || !s.revisions.is_empty() {
            Some("This document has tracked changes. Accept or reject them (Review) and turn off Track Changes to edit it.")
        } else {
            None
        }
    }

    pub(crate) fn undo(&mut self) -> bool {
        self.typing = None;
        self.doc.undo()
    }

    pub(crate) fn redo(&mut self) -> bool {
        self.typing = None;
        self.doc.redo()
    }

    pub(crate) fn apply(&mut self, commands: Vec<Value>) -> Result<Vec<Value>> {
        let commands = commands
            .into_iter()
            .map(|c| serde_json::from_value::<Command>(c).map_err(|e| format!("Invalid command: {e}")))
            .collect::<Result<Vec<_>>>()?;
        if commands.iter().all(Command::reads_only) {
            return commands.iter().map(|c| read(self.doc.state(), c)).collect();
        }
        if let Some(reason) = self.read_only_reason().filter(|_| !commands.iter().all(Command::reviews)) {
            return Err(reason.into());
        }
        // Consecutive typing at the caret the previous typing left joins its Undo step.
        let amend = matches!(&commands[..], [Command::InsertText { at, to: None, typing: true, text, .. }]
            if Some(at) == self.typing.as_ref() && !text.contains('\n'));
        let typing = matches!(&commands[..], [Command::InsertText { typing: true, .. }]);
        let mut results = Vec::new();
        let mut caret = None;
        let mut error = None;
        let operation = |state: &mut State| -> std::result::Result<(), DocError> {
            state.selection = Selection::default();
            for command in &commands {
                match run(state, command) {
                    Ok((value, at)) => {
                        results.push(value);
                        if at.is_some() {
                            caret = at;
                        }
                    }
                    Err(e) => {
                        error = Some(e);
                        return Err(DocError::Invalid(String::new()));
                    }
                }
            }
            if let Some(at) = &caret {
                let position = to_position(state, at).map_err(DocError::Invalid)?;
                state.selection = Selection { anchor: Some(position.clone()), focus: Some(position) };
            }
            Ok(())
        };
        let outcome = if amend { self.doc.transact_amend(operation) } else { self.doc.transact(operation) };
        if let Some(e) = error {
            return Err(e);
        }
        outcome.map_err(failed)?;
        self.typing = if typing { caret } else { None };
        Ok(results)
    }

    /// The document as JSON for drawing: blocks (paragraphs with runs, tables with cell text, images without their
    /// bytes), the selection, statistics and whether it can be edited.
    pub(crate) fn snapshot(&self) -> Value {
        let s = self.doc.state();
        let spans = revision_spans(s);
        let blocks: Vec<Value> = s.blocks.iter().map(|b| block_json(b, &spans)).collect();
        let selection = match (&s.selection.anchor, &s.selection.focus) {
            (Some(a), Some(f)) => json!({ "anchor": from_position(s, a), "focus": from_position(s, f) }),
            _ => Value::Null,
        };
        let stats = self.doc.statistics();
        let reason = self.read_only_reason();
        json!({
            "kind": "document",
            "editable": reason.is_none(),
            "reason": reason,
            "blocks": blocks,
            "selection": selection,
            "page": page_json(s),
            "trackChanges": s.track_changes,
            "revisions": revisions_json(s),
            "comments": review::comments_json(s),
            "stats": {
                "words": stats.words,
                "characters": stats.characters,
                "charactersWithoutSpaces": stats.characters_without_spaces,
                "paragraphs": stats.paragraphs,
            },
        })
    }

    /// The bytes of an image block.
    pub fn image(&self, id: u64) -> Result<(String, Vec<u8>)> {
        self.doc
            .state()
            .blocks
            .iter()
            .find_map(|b| match b {
                Block::Image(i) if i.id == id => Some((i.mime.clone(), i.data.clone())),
                _ => None,
            })
            .ok_or_else(|| "No such image".into())
    }

    pub(crate) fn save(&self, to: &str, drop_package_parts: bool) -> Result<Vec<u8>> {
        encode_document(&self.doc, format(to)?, drop_package_parts)
    }
}

/// Every caller chooses whether conversion may discard foreign package parts. Project files retain both sets.
pub fn encode_document(doc: &RichDocument, to: Format, drop_package_parts: bool) -> Result<Vec<u8>> {
    if !drop_package_parts {
        return doc.encode(to).map_err(failed);
    }
    let mut state = doc.snapshot();
    if !matches!(to, Format::Docx | Format::Project) {
        state.docx_parts.clear();
    }
    if !matches!(to, Format::Odt | Format::Project) {
        state.odt_parts.clear();
    }
    RichDocument::encode_snapshot(state, to).map_err(failed)
}

// MARK: - Positions

fn byte_offset(text: &str, chars: usize) -> Result<usize> {
    if chars == 0 {
        return Ok(0);
    }
    match text.char_indices().nth(chars) {
        Some((b, _)) => Ok(b),
        None if text.chars().count() == chars => Ok(text.len()),
        None => Err(format!("Offset {chars} is beyond the end of the paragraph")),
    }
}

fn char_offset(text: &str, bytes: usize) -> usize {
    text.get(..bytes).map_or_else(|| text.chars().count(), |t| t.chars().count())
}

fn paragraph_text(s: &State, id: u64) -> Result<String> {
    ops::paragraph(s, id).map(ops::text).ok_or_else(|| format!("No paragraph {id}"))
}

fn to_position(s: &State, p: &Pos) -> std::result::Result<Position, String> {
    let text = paragraph_text(s, p.id)?;
    Ok(Position { paragraph: p.id, offset: byte_offset(&text, p.offset)? })
}

fn from_position(s: &State, p: &Position) -> Value {
    let offset = ops::paragraph(s, p.paragraph).map_or(p.offset, |para| char_offset(&ops::text(para), p.offset));
    json!({ "id": p.paragraph, "offset": offset })
}

/// Document order of a body position (block index, offset).
fn order(s: &State, p: &Pos) -> Result<(usize, usize)> {
    let index = ops::body_index(s, p.id).ok_or_else(|| format!("No paragraph {} in the document body", p.id))?;
    Ok((index, p.offset))
}

/// Reading-order index of a paragraph (body and table-cell paragraphs).
fn reading_index(s: &State, id: u64) -> Result<usize> {
    ops::paragraphs(s).position(|p| p.id == id).ok_or_else(|| format!("No paragraph {id}"))
}

fn ordered(s: &State, a: &Pos, b: &Pos) -> Result<(Pos, Pos)> {
    if a.id == b.id {
        return Ok(if a.offset <= b.offset { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) });
    }
    let (x, y) = ((reading_index(s, a.id)?, a.offset), (reading_index(s, b.id)?, b.offset));
    Ok(if x <= y { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) })
}

fn delete_between(s: &mut State, from: &Pos, to: &Pos) -> Result<Pos> {
    let (from, to) = ordered(s, from, to)?;
    if from == to {
        return Ok(from);
    }
    let (a, b) = (to_position(s, &from)?, to_position(s, &to)?);
    ops::delete_range(s, &a, &b).map_err(failed)?;
    Ok(from)
}

// MARK: - Styles

fn style_name(p: &Paragraph) -> String {
    if let Some(level) = p.style.outline_level {
        return format!("heading{}", level + 1);
    }
    match &p.style.list {
        Some(l) if l.numbered => "numbered_list".into(),
        Some(_) => "bullet_list".into(),
        None => "normal".into(),
    }
}

fn body_paragraph(s: &State, index: usize) -> Option<&Paragraph> {
    match s.blocks.get(index) {
        Some(Block::Paragraph(p)) => Some(p),
        _ => None,
    }
}

/// Applies a named style to paragraphs; body list paragraphs join an adjacent list of the same kind, paragraphs of
/// table cells join a list among themselves.
fn set_style(s: &mut State, ids: &[u64], name: StyleName) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut indexes = Vec::new();
    let mut cells = Vec::new();
    for id in ids {
        match ops::body_index(s, *id) {
            Some(index) => indexes.push(index),
            None if ops::paragraph(s, *id).is_some() => cells.push(*id),
            None => return Err(format!("No paragraph {id}")),
        }
    }
    indexes.sort_unstable();
    let numbered = name == StyleName::NumberedList;
    let is_list = matches!(name, StyleName::BulletList | StyleName::NumberedList);
    let same = |p: Option<&Paragraph>| p.and_then(|p| p.style.list.clone()).filter(|l| l.numbered == numbered);
    let mut targets: Vec<(u64, Option<(u64, bool)>)> = Vec::new();
    if !indexes.is_empty() {
        let list_id = if is_list {
            let before = indexes[0].checked_sub(1).and_then(|i| same(body_paragraph(s, i)));
            let after = same(body_paragraph(s, indexes[indexes.len() - 1] + 1));
            let inside = indexes.iter().find_map(|i| same(body_paragraph(s, *i)));
            match before.or(inside).or(after) {
                Some(l) => Some((l.id, numbered)),
                None => Some((ops::allocate_id(s).map_err(failed)?, numbered)),
            }
        } else {
            None
        };
        for index in indexes {
            if let Some(Block::Paragraph(p)) = s.blocks.get(index) {
                targets.push((p.id, list_id));
            }
        }
    }
    if !cells.is_empty() {
        let list_id = if is_list {
            match cells.iter().find_map(|id| same(ops::paragraph(s, *id))) {
                Some(l) => Some((l.id, numbered)),
                None => Some((ops::allocate_id(s).map_err(failed)?, numbered)),
            }
        } else {
            None
        };
        targets.extend(cells.into_iter().map(|id| (id, list_id)));
    }
    for (id, list_id) in targets {
        let Some(p) = ops::paragraph(s, id) else { continue };
        let mut style = p.style.clone();
        let level = match name {
            StyleName::Heading1 => Some(0),
            StyleName::Heading2 => Some(1),
            StyleName::Heading3 => Some(2),
            _ => None,
        };
        let list = list_id.map(|(id, numbered)| ListMarker {
            id,
            level: style.list.as_ref().map_or(0, |l| l.level),
            numbered,
        });
        if style.outline_level != level || style.list != list {
            // A named Word/OpenDocument paragraph style would keep the old look; the new style replaces it.
            style.source_style = None;
        }
        style.outline_level = level;
        style.list = list;
        ops::set_paragraph_style(s, id, style).map_err(failed)?;
    }
    Ok(())
}

/// One tab stop of `set_tab_stops`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TabStop {
    pos_pt: f64,
    /// "left" (the default); center, right and decimal stops are not stored by the document model.
    #[serde(default)]
    align: Option<String>,
}

fn twips(points: f64, min: f64, max: f64, what: &str) -> Result<i32> {
    if !points.is_finite() || points < min || points > max {
        return Err(format!("{what} must be {min} to {max} points"));
    }
    Ok((points * 20.0).round() as i32)
}

fn set_indent(s: &mut State, ids: &[u64], left: Option<f64>, first: Option<f64>, right: Option<f64>) -> Result<()> {
    if left.is_none() && first.is_none() && right.is_none() {
        return Err("Give left_pt, first_line_pt or right_pt".into());
    }
    let left = left.map(|v| twips(v, 0.0, 1584.0, "The left indent")).transpose()?;
    let first = first.map(|v| twips(v, -1584.0, 1584.0, "The first-line indent")).transpose()?;
    let right = right.map(|v| twips(v, 0.0, 1584.0, "The right indent")).transpose()?;
    for id in ids {
        let mut style = ops::paragraph(s, *id).ok_or_else(|| format!("No paragraph {id}"))?.style.clone();
        style.left_twips = left.unwrap_or(style.left_twips);
        style.first_line_twips = first.unwrap_or(style.first_line_twips);
        style.right_twips = right.unwrap_or(style.right_twips);
        ops::set_paragraph_style(s, *id, style).map_err(failed)?;
    }
    Ok(())
}

fn set_tab_stops(s: &mut State, ids: &[u64], stops: &[TabStop]) -> Result<()> {
    if stops.len() > 64 {
        return Err("At most 64 tab stops".into());
    }
    let mut tabs = Vec::with_capacity(stops.len());
    for stop in stops {
        if stop.align.as_deref().is_some_and(|a| !a.eq_ignore_ascii_case("left")) {
            return Err("Only left tab stops are supported".into());
        }
        tabs.push(twips(stop.pos_pt, 0.0, 5000.0, "A tab stop")?);
    }
    tabs.sort_unstable();
    tabs.dedup();
    for id in ids {
        let mut style = ops::paragraph(s, *id).ok_or_else(|| format!("No paragraph {id}"))?.style.clone();
        style.tabs_twips = tabs.clone();
        ops::set_paragraph_style(s, *id, style).map_err(failed)?;
    }
    Ok(())
}

fn set_alignment(s: &mut State, ids: &[u64], align: Align) -> Result<()> {
    for id in ids {
        let mut style = ops::paragraph(s, *id).ok_or_else(|| format!("No paragraph {id}"))?.style.clone();
        style.alignment = match align {
            Align::Left => Alignment::Left,
            Align::Center => Alignment::Center,
            Align::Right => Alignment::Right,
            Align::Justify => Alignment::Justify,
        };
        ops::set_paragraph_style(s, *id, style).map_err(failed)?;
    }
    Ok(())
}

/// Byte ranges of `needle` in `text` (case-insensitive unless `match_case`).
fn matches(text: &str, needle: &str, match_case: bool) -> Vec<std::ops::Range<usize>> {
    if needle.is_empty() {
        return vec![];
    }
    if match_case {
        return text.match_indices(needle).map(|(i, m)| i..i + m.len()).collect();
    }
    // Compare character by character so byte offsets stay those of the original text.
    let needle: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let mut k = 0;
        let mut j = i;
        while j < chars.len() && k < needle.len() {
            let lower: Vec<char> = chars[j].1.to_lowercase().collect();
            if needle[k..].starts_with(&lower) {
                k += lower.len();
                j += 1;
            } else {
                break;
            }
        }
        if k == needle.len() {
            let end = chars.get(j).map_or(text.len(), |c| c.0);
            found.push(chars[i].0..end);
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    found
}

// MARK: - Commands

/// Runs one command; returns its result and the caret it leaves (if any).
fn run(s: &mut State, command: &Command) -> Result<(Value, Option<Pos>)> {
    match command {
        Command::InsertText { at, to, text, marks, .. } => {
            let mut caret = match to {
                Some(to) => delete_between(s, at, to)?,
                None => at.clone(),
            };
            let text = text.replace("\r\n", "\n").replace('\r', "\n");
            if text.contains('\0') {
                return Err("Text cannot contain NUL characters".into());
            }
            let marks = marks.clone().unwrap_or_default();
            marks.check()?;
            let start = to_position(s, &caret)?;
            let base = ops::paragraph(s, caret.id).map(|p| ops::style_at(p, start.offset)).unwrap_or_default();
            let style = marks.apply(&base);
            for (i, line) in text.split('\n').enumerate() {
                if i > 0 {
                    let at = to_position(s, &caret)?;
                    let id = ops::split_paragraph(s, caret.id, at.offset).map_err(failed)?;
                    caret = Pos { id, offset: 0 };
                }
                if !line.is_empty() {
                    let at = to_position(s, &caret)?;
                    ops::replace_text(s, caret.id, at.offset..at.offset, line, style.clone()).map_err(failed)?;
                    caret.offset += line.chars().count();
                }
            }
            Ok((json!({ "caret": caret }), Some(caret)))
        }
        Command::Delete { from, to } => {
            let caret = delete_between(s, from, to)?;
            Ok((json!({ "caret": caret }), Some(caret)))
        }
        Command::SplitParagraph { at, to } => {
            let caret = match to {
                Some(to) => delete_between(s, at, to)?,
                None => at.clone(),
            };
            let p = ops::paragraph(s, caret.id).ok_or_else(|| format!("No paragraph {}", caret.id))?;
            if p.style.list.is_some() && ops::text(p).is_empty() {
                // Enter in an empty list item ends the list.
                set_style(s, &[caret.id], StyleName::Normal)?;
                return Ok((json!({ "caret": caret }), Some(caret)));
            }
            let length = ops::text(p).chars().count();
            let heading = p.style.outline_level.is_some();
            let at = to_position(s, &caret)?;
            let id = ops::split_paragraph(s, caret.id, at.offset).map_err(failed)?;
            if heading && caret.offset == length {
                // After a heading the next paragraph is body text.
                set_style(s, &[id], StyleName::Normal)?;
            }
            let caret = Pos { id, offset: 0 };
            Ok((json!({ "caret": caret }), Some(caret)))
        }
        Command::SetParagraphStyle { ids, style } => {
            set_style(s, ids, *style)?;
            Ok((json!({ "changed": ids.len() }), None))
        }
        Command::SetAlignment { ids, alignment } => {
            set_alignment(s, ids, *alignment)?;
            Ok((json!({ "changed": ids.len() }), None))
        }
        Command::SetParagraphIndent { ids, left_pt, first_line_pt, right_pt } => {
            set_indent(s, ids, *left_pt, *first_line_pt, *right_pt)?;
            Ok((json!({ "changed": ids.len() }), None))
        }
        Command::SetTabStops { ids, stops } => {
            set_tab_stops(s, ids, stops)?;
            Ok((json!({ "changed": ids.len() }), None))
        }
        Command::ApplyTextStyle { from, to, ids, find, match_case, bold, italic, underline, color, font, strike, size, highlight, position } => {
            let font = font.as_deref().map(str::trim);
            if font.is_some_and(|f| f.is_empty() || f.chars().count() > 64 || f.chars().any(char::is_control)) {
                return Err("A font name must have 1 to 64 printable characters".into());
            }
            let marks = Marks {
                bold: *bold,
                italic: *italic,
                underline: *underline,
                color: *color,
                font: font.map(str::to_string),
                strike: *strike,
                size: *size,
                highlight: *highlight,
                position: *position,
            };
            if marks.is_empty() {
                return Err("Choose bold, italic, underline, strikethrough, superscript or subscript, a text color, highlight, size or a font".into());
            }
            marks.check()?;
            let patch = |style: &TextStyle| marks.apply(style);
            let mut spans: Vec<(u64, std::ops::Range<usize>)> = Vec::new();
            match (from, to) {
                (Some(from), Some(to)) => {
                    let (from, to) = ordered(s, from, to)?;
                    let (a, b) = (reading_index(s, from.id)?, reading_index(s, to.id)?);
                    for (index, p) in ops::paragraphs(s).enumerate().take(b + 1).skip(a) {
                        let text = ops::text(p);
                        let start = if index == a { byte_offset(&text, from.offset)? } else { 0 };
                        let end = if index == b { byte_offset(&text, to.offset)? } else { text.len() };
                        if start < end {
                            spans.push((p.id, start..end));
                        }
                    }
                }
                (None, None) => {
                    let mut add_spans = |p: &Paragraph| {
                        let text = ops::text(p);
                        if let Some(needle) = find {
                            spans.extend(matches(&text, needle, *match_case).into_iter().map(|r| (p.id, r)));
                        } else {
                            spans.push((p.id, 0..text.len()));
                        }
                    };
                    if let Some(ids) = ids {
                        for id in ids {
                            let p = ops::paragraph(s, *id).ok_or_else(|| format!("No paragraph {id}"))?;
                            add_spans(p);
                        }
                    } else if find.is_some() {
                        ops::paragraphs(s).for_each(add_spans);
                    } else {
                        return Err("Give a range, paragraph ids or text to find".into());
                    }
                }
                _ => return Err("Give both ends of the range".into()),
            }
            let count = spans.len();
            for (id, range) in spans {
                ops::style_text(s, id, range, &patch).map_err(failed)?;
            }
            Ok((json!({ "spans": count }), None))
        }
        Command::ReplaceText { id, find, replace, match_case } => {
            if replace.contains(['\n', '\r']) {
                return Err("Use insert_paragraphs for new paragraphs".into());
            }
            let Some(id) = *id else {
                let needle = find.as_deref().ok_or("Give a paragraph id or text to find")?;
                if match_case.unwrap_or(true) {
                    let count = ops::replace_all_in_paragraphs(s, needle, replace).map_err(failed)?;
                    return Ok((json!({ "replaced": count }), None));
                }
                let found: Vec<(u64, Vec<std::ops::Range<usize>>)> = ops::paragraphs(s)
                    .map(|p| (p.id, matches(&ops::text(p), needle, false)))
                    .filter(|(_, r)| !r.is_empty())
                    .collect();
                let mut count = 0;
                for (id, ranges) in found {
                    for range in ranges.into_iter().rev() {
                        let p = ops::paragraph(s, id).ok_or_else(|| format!("No paragraph {id}"))?;
                        let style = ops::style_at(p, range.start + usize::from(range.start < range.end));
                        ops::replace_text(s, id, range, replace, style).map_err(failed)?;
                        count += 1;
                    }
                }
                return Ok((json!({ "replaced": count }), None));
            };
            let text = paragraph_text(s, id)?;
            let ranges = match find {
                Some(needle) => matches(&text, needle, true),
                None => vec![0..text.len()],
            };
            let count = ranges.len();
            // Original offsets stay valid from the end. Use the first replaced character's style.
            for range in ranges.into_iter().rev() {
                let p = ops::paragraph(s, id).ok_or_else(|| format!("No paragraph {id}"))?;
                let style = ops::style_at(p, range.start + usize::from(range.start < range.end));
                ops::replace_text(s, id, range, replace, style).map_err(failed)?;
            }
            Ok((json!({ "replaced": count }), None))
        }
        Command::ReplaceRange { id, offset, length, text } => {
            if text.contains(['\n', '\r', '\0']) {
                return Err("The replacement must be one line of text".into());
            }
            let all = paragraph_text(s, *id)?;
            let start = byte_offset(&all, *offset)?;
            let end = byte_offset(&all, offset.saturating_add(*length))?;
            let p = ops::paragraph(s, *id).ok_or_else(|| format!("No paragraph {id}"))?;
            let style = ops::style_at(p, start + usize::from(start < end));
            ops::replace_text(s, *id, start..end, text, style).map_err(failed)?;
            let caret = Pos { id: *id, offset: offset + text.chars().count() };
            Ok((json!({ "caret": caret }), Some(caret)))
        }
        Command::InsertParagraphs { after_id, paragraphs } => {
            if paragraphs.is_empty() || paragraphs.len() > 1000 {
                return Err("Insert 1 to 1000 paragraphs".into());
            }
            let mut index = objects::insertion_index(s, *after_id)?;
            let base = match body_paragraph(s, index.saturating_sub(1)).or_else(|| body_paragraph(s, index)) {
                Some(p) => p.runs.first().map(|r| r.style.clone()).unwrap_or_default(),
                None => TextStyle::default(),
            };
            let mut base = base;
            base.bold = false;
            base.italic = false;
            base.underline = false;
            let mut ids = Vec::new();
            for new in paragraphs {
                if new.text.contains(['\n', '\r']) {
                    return Err("Paragraph text cannot contain line breaks".into());
                }
                let style = ParagraphStyle::default();
                let run = Run { text: new.text.clone(), style: base.clone(), link: None };
                let id = ops::insert_paragraph(s, index, style, vec![run]).map_err(failed)?;
                ids.push(id);
                index += 1;
            }
            // Styles in runs of the same name, so consecutive list items share one list.
            let mut i = 0;
            while i < ids.len() {
                let mut j = i + 1;
                while j < ids.len() && paragraphs[j].style == paragraphs[i].style {
                    j += 1;
                }
                set_style(s, &ids[i..j], paragraphs[i].style)?;
                i = j;
            }
            let caret = Pos { id: *ids.last().unwrap(), offset: paragraphs.last().unwrap().text.chars().count() };
            Ok((json!({ "ids": ids }), Some(caret)))
        }
        Command::DeleteParagraphs { ids } => {
            for id in ids {
                let index = ops::body_index(s, *id).ok_or_else(|| format!("No paragraph {id} in the document body"))?;
                if s.blocks.len() == 1 {
                    // The last paragraph is emptied instead.
                    let text = paragraph_text(s, *id)?;
                    let style = ops::paragraph(s, *id).map(|p| ops::style_at(p, 0)).unwrap_or_default();
                    ops::replace_text(s, *id, 0..text.len(), "", style).map_err(failed)?;
                    continue;
                }
                let neighbour = (0..index)
                    .rev()
                    .chain(index + 1..s.blocks.len())
                    .find_map(|i| body_paragraph(s, i).filter(|p| !ids.contains(&p.id)).map(|p| (i, p.id, ops::text(p).len())));
                let to = neighbour.map(|(i, id, len)| Position { paragraph: id, offset: if i < index { len } else { 0 } });
                ops::remove_block(s, index, to).map_err(failed)?;
            }
            Ok((json!({ "deleted": ids.len() }), None))
        }
        Command::InsertTable { after_id, rows } => Ok((objects::insert_table(s, *after_id, rows)?, None)),
        Command::InsertImage { after_id, picture } => Ok((objects::insert_image(s, *after_id, picture)?, None)),
        Command::SetPageSetup { width_mm, height_mm, margin_top_mm, margin_right_mm, margin_bottom_mm, margin_left_mm } => {
            let twips = |mm: f64| (mm * 1440.0 / 25.4).round() as u32;
            let values = [*width_mm, *height_mm, *margin_top_mm, *margin_right_mm, *margin_bottom_mm, *margin_left_mm];
            if values.iter().any(|v| !v.is_finite()) || !(25.0..=600.0).contains(width_mm) || !(25.0..=600.0).contains(height_mm) {
                return Err("Page width and height must be between 25 and 600 mm".into());
            }
            if values[2..].iter().any(|m| *m < 0.0) {
                return Err("Margins cannot be negative".into());
            }
            if values[2..].iter().any(|m| *m > 600.0) {
                return Err("The margins leave no room for text".into());
            }
            let (w, h) = (twips(*width_mm), twips(*height_mm));
            let (top, right, bottom, left) =
                (twips(*margin_top_mm), twips(*margin_right_mm), twips(*margin_bottom_mm), twips(*margin_left_mm));
            // At least 12.7 mm of text width and height must remain.
            if left.saturating_add(right).saturating_add(720) > w || top.saturating_add(bottom).saturating_add(720) > h {
                return Err("The margins leave no room for text".into());
            }
            for section in &mut s.sections {
                let page = &mut section.page;
                page.width_twips = w;
                page.height_twips = h;
                page.margin_top = top;
                page.margin_right = right;
                page.margin_bottom = bottom;
                page.margin_left = left;
            }
            Ok((page_json(s), None))
        }
        Command::AcceptRevision { id } | Command::RejectRevision { id } => {
            let accept = matches!(command, Command::AcceptRevision { .. });
            ops::resolve_revision(s, *id, accept).map_err(failed)?;
            Ok((json!({ "resolved": 1, "left": s.revisions.len() }), None))
        }
        Command::ResolveAllRevisions { accept } => {
            let count = s.revisions.len();
            while let Some(id) = s.revisions.first().map(|r| r.id) {
                ops::resolve_revision(s, id, *accept).map_err(failed)?;
            }
            Ok((json!({ "resolved": count, "left": 0 }), None))
        }
        Command::SetTrackChanges { on } => {
            s.track_changes = *on;
            Ok((json!({ "trackChanges": on }), None))
        }
        Command::ResizeImage { id, width_px } => Ok((objects::resize_image(s, *id, *width_px)?, None)),
        Command::RemoveObject { id } => Ok((objects::remove(s, *id)?, None)),
        Command::EditTableStructure { id, axis, operation, index } => {
            ops::edit_table_structure(s, *id, matches!(axis, objects::Axis::Row), matches!(operation, objects::Operation::Insert), *index).map_err(failed)?;
            Ok((json!({ "id": id }), None))
        }
        Command::MergeTableCells { id, top, left, bottom, right } => {
            ops::merge_table_rectangle(s, *id, *top, *left, *bottom, *right).map_err(failed)?;
            Ok((json!({ "id": id }), None))
        }
        Command::SplitTableCell { id, row, col } => {
            ops::split_table_cell(s, *id, *row, *col).map_err(failed)?;
            Ok((json!({ "id": id }), None))
        }
        Command::AddComment { from, to, text, author } => Ok((review::add_comment(s, from, to, text, author)?, None)),
        Command::ReplyComment { id, text, author } => Ok((review::reply_comment(s, *id, text, author)?, None)),
        Command::EditComment { id, text, resolved } => Ok((review::edit_comment(s, *id, text, *resolved)?, None)),
        Command::DeleteComment { id } => Ok((review::delete_comment(s, *id)?, None)),
        Command::SetLink { from, to, url } => Ok((review::set_link(s, from, to, url)?, None)),
        Command::InsertPageBreak { at } => review::insert_page_break(s, at),
        Command::SetPageBreakBefore { ids, on } => {
            review::set_page_break(s, ids, *on)?;
            Ok((json!({ "changed": ids.len() }), None))
        }
        Command::SetSpacing { ids, before_pt, after_pt, line, line_exact_pt } => {
            review::set_spacing(s, ids, *before_pt, *after_pt, *line, *line_exact_pt)?;
            Ok((json!({ "changed": ids.len() }), None))
        }
        Command::SetChecklist { ids, on } => {
            review::set_checklist(s, ids, *on)?;
            Ok((json!({ "changed": ids.len() }), None))
        }
        Command::SetChecked { id, checked } => Ok((review::set_checked(s, *id, *checked)?, None)),
        Command::SetCellText { id, row, col, text } => review::set_cell_text(s, *id, *row, *col, text),
        command => Ok((read(s, command)?, None)),
    }
}

fn block_preview(index: usize, block: &Block) -> Value {
    match block {
        Block::Paragraph(p) => {
            let mut chars = p.runs.iter().flat_map(|r| r.text.chars());
            let text: String = chars.by_ref().take(100).collect();
            let length = text.chars().count() + chars.count();
            json!({"index":index,"id":p.id,"style":style_name(p),"length":length,"text":text})
        }
        Block::Table(t) => {
            json!({"index":index,"id":t.id,"style":"table","rows":t.rows.len(),"columns":t.rows.first().map_or(0,Vec::len)})
        }
        Block::Image(i) => {
            json!({"index":index,"id":i.id,"style":"image","alt":i.alt.chars().take(80).collect::<String>()})
        }
        Block::SectionBreak => json!({"index":index,"style":"section_break"}),
    }
}

/// Offsets in this protocol count Unicode characters, including in split formatted runs.
fn document_context(s: &State, start: Option<&Pos>, end: Option<&Pos>) -> Result<Value> {
    let total = s.blocks.len();
    let headings: Vec<_> = s
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| matches!(block, Block::Paragraph(p) if p.style.outline_level.is_some()))
        .collect();
    // Sample the heading map across the whole file, including its last section.
    let count = headings.len().min(6);
    let map: Vec<_> = (0..count)
        .map(|n| {
            let (i, b) = headings[n * (headings.len() - 1) / count.saturating_sub(1).max(1)];
            block_preview(i, b)
        })
        .collect();
    let mut focus = 0;
    let mut selection = Value::Null;
    if let (Some(a), Some(b)) = (start, end) {
        let (a, b) = ordered(s, a, b)?;
        focus = order(s, &a)?.0;
        let last = order(s, &b)?.0;
        let mut selected = s.blocks[focus..=last]
            .iter()
            .filter_map(|block| match block {
                Block::Paragraph(p) => Some(p),
                _ => None,
            })
            .enumerate()
            .flat_map(|(n, p)| {
                let from = if p.id == a.id { a.offset } else { 0 };
                let until = if p.id == b.id { b.offset } else { usize::MAX };
                (n != 0)
                    .then_some('\n')
                    .into_iter()
                    .chain(p.runs.iter().flat_map(|r| r.text.chars()).skip(from).take(until.saturating_sub(from)))
            });
        let text: String = selected.by_ref().take(320).collect();
        selection = json!({"start":a,"end":b,"text":text,"truncated":selected.next().is_some()});
        // The block preview starts at the top. A caret deep in a long paragraph needs the words at the caret.
        if a.offset > 100 {
            if let Block::Paragraph(paragraph) = &s.blocks[focus] {
                let from = a.offset.saturating_sub(64);
                let excerpt: String = paragraph.runs.iter().flat_map(|r| r.text.chars()).skip(from).take(128).collect();
                selection["near_start"] = json!({"offset":from,"text":excerpt});
            }
        }
    }
    let near: Vec<_> = s
        .blocks
        .iter()
        .enumerate()
        .skip(focus.saturating_sub(1))
        .take(if focus == 0 { 2 } else { 3 })
        .map(|(i, b)| block_preview(i, b))
        .collect();
    let section = headings.iter().rev().find(|(i, _)| *i <= focus).map(|(i, b)| block_preview(*i, b));
    Ok(json!({"kind":"document","block_count":total,"selection":selection,"section":section,
        "near_selection":near,"headings":map,"headings_omitted":headings.len()-count}))
}

fn read(s: &State, command: &Command) -> Result<Value> {
    match command {
        Command::DocumentContext { start, end } => document_context(s, start.as_ref(), end.as_ref()),
        Command::GetOutline { offset, limit } => {
            let offset = offset.unwrap_or(0);
            let limit = limit.unwrap_or(s.blocks.len());
            let paragraphs: Vec<_> =
                s.blocks.iter().enumerate().skip(offset).take(limit).map(|(i, b)| block_preview(i, b)).collect();
            let end = offset.saturating_add(paragraphs.len());
            Ok(
                json!({"paragraphs":paragraphs,"block_count":s.blocks.len(),"next_offset":(end<s.blocks.len()).then_some(end)}),
            )
        }
        Command::ReadRange { ids, start, length } => {
            if ids.len() > 50 {
                return Err("Read at most 50 paragraphs at a time".into());
            }
            let from = start.unwrap_or(0);
            let to = from.saturating_add(length.unwrap_or(usize::MAX));
            let items = ids.iter().map(|id| {
                let p = ops::paragraph(s,*id).ok_or_else(|| format!("No paragraph {id}"))?;
                let mut spans = Vec::new();
                let mut text = String::new();
                let mut pos = 0;
                for run in &p.runs {
                    let len = run.text.chars().count();
                    let left = from.max(pos);
                    let right = to.min(pos+len);
                    if left < right {
                        text.extend(run.text.chars().skip(left-pos).take(right-left));
                        let st = &run.style;
                        if st.bold || st.italic || st.underline || st.color.is_some() {
                            let mut span = json!({"start":left,"end":right,"bold":st.bold,"italic":st.italic,"underline":st.underline});
                            if st.color.is_some() {
                                span["color"] = color(st.color);
                            }
                            spans.push(span);
                        }
                    }
                    pos += len;
                }
                Ok(json!({"id":id,"style":style_name(p),"alignment":alignment_name(&p.style.alignment),"text":text,"spans":spans,"start":from,"length":pos,
                    "next_start":(to<pos).then_some(to)}))
            }).collect::<Result<Vec<_>>>()?;
            Ok(json!({"paragraphs":items}))
        }
        Command::Find { text, match_case, limit } => {
            if text.is_empty() {
                return Err("Give text to find".into());
            }
            let limit = limit.unwrap_or(50).clamp(1, 1000);
            let mut found = Vec::new();
            'outer: for p in ops::paragraphs(s) {
                let id = p.id;
                let all = ops::text(p);
                for range in matches(&all, text, *match_case) {
                    if found.len() == limit {
                        break 'outer;
                    }
                    let offset = char_offset(&all, range.start);
                    let before: String =
                        all[..range.start].chars().rev().take(30).collect::<Vec<_>>().into_iter().rev().collect();
                    let after: String = all[range.end..].chars().take(30).collect();
                    let length = all[range.clone()].chars().count();
                    found.push(json!({ "id": id, "offset": offset, "length": length,
                        "context": format!("{before}{}{after}", &all[range.clone()]) }));
                }
            }
            Ok(json!({ "matches": found }))
        }
        Command::ReadTable { id, row, col, rows, cols } =>
            objects::read_table(s, *id, row.unwrap_or(0), col.unwrap_or(0), rows.unwrap_or(8), cols.unwrap_or(8)),
        Command::ListComments {} => Ok(json!({ "comments": review::comments_json(s) })),
        _ => Err("Not a document read command".into()),
    }
}

// MARK: - Snapshot

fn color(value: Option<u32>) -> Value {
    value.map_or(Value::Null, |c| format!("#{:06x}", c & 0xff_ffff).into())
}

fn alignment_name(alignment: &Alignment) -> &'static str {
    match alignment {
        Alignment::Left => "left",
        Alignment::Center => "center",
        Alignment::Right => "right",
        Alignment::Justify => "justify",
    }
}

/// Page size and margins of the first section, in millimetres (one decimal).
fn page_json(s: &State) -> Value {
    let page = s.sections.first().map(|x| x.page.clone()).unwrap_or_default();
    let mm = |t: u32| (f64::from(t) * 254.0 / 1440.0).round() / 10.0;
    json!({
        "widthMm": mm(page.width_twips),
        "heightMm": mm(page.height_twips),
        "marginTopMm": mm(page.margin_top),
        "marginRightMm": mm(page.margin_right),
        "marginBottomMm": mm(page.margin_bottom),
        "marginLeftMm": mm(page.margin_left),
    })
}

/// Byte ranges of tracked changes in each paragraph: (range, revision id, insertion).
type RevisionSpans = std::collections::HashMap<u64, Vec<(std::ops::Range<usize>, u64, bool)>>;

fn revision_spans(s: &State) -> RevisionSpans {
    let mut spans = RevisionSpans::new();
    if s.revisions.is_empty() {
        return spans;
    }
    let paragraphs: Vec<&Paragraph> = ops::paragraphs(s).collect();
    let order: std::collections::HashMap<u64, usize> = paragraphs.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
    for r in &s.revisions {
        let (Some(&a), Some(&b)) = (order.get(&r.start.paragraph), order.get(&r.end.paragraph)) else { continue };
        for (k, p) in paragraphs.iter().enumerate().take(b + 1).skip(a) {
            let len = p.runs.iter().map(|r| r.text.len()).sum::<usize>();
            let start = if k == a { r.start.offset.min(len) } else { 0 };
            let end = if k == b { r.end.offset.min(len) } else { len };
            if start < end {
                spans.entry(p.id).or_default().push((start..end, r.id, r.insertion));
            }
        }
    }
    spans
}

/// Tracked changes in reading order, with the changed text (up to 200 characters) for the review list.
fn revisions_json(s: &State) -> Value {
    let spans = revision_spans(s);
    let mut items: Vec<((usize, usize), Value)> = Vec::new();
    let order: std::collections::HashMap<u64, usize> = ops::paragraphs(s).enumerate().map(|(i, p)| (p.id, i)).collect();
    for r in &s.revisions {
        let mut text = String::new();
        for p in ops::paragraphs(s) {
            let Some(ranges) = spans.get(&p.id) else { continue };
            let all = ops::text(p);
            for (range, id, _) in ranges {
                if *id == r.id {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(all.get(range.clone()).unwrap_or_default());
                }
            }
        }
        let text: String = text.chars().take(200).collect();
        let key = (order.get(&r.start.paragraph).copied().unwrap_or(usize::MAX), r.start.offset);
        items.push((key, json!({
            "id": r.id,
            "insertion": r.insertion,
            "author": r.author,
            "date": r.date,
            "start": from_position(s, &r.start),
            "end": from_position(s, &r.end),
            "text": text,
        })));
    }
    items.sort_by_key(|(key, _)| *key);
    Value::Array(items.into_iter().map(|(_, v)| v).collect())
}

fn run_json(r: &Run, text: &str, revision: Option<(u64, bool)>) -> Value {
    let st = &r.style;
    let mut run = serde_json::Map::new();
    run.insert("text".into(), text.into());
    for (key, on) in [("bold", st.bold), ("italic", st.italic), ("underline", st.underline), ("strike", st.strike)] {
        if on {
            run.insert(key.into(), true.into());
        }
    }
    if st.size_half_points != 24 {
        run.insert("size".into(), (f64::from(st.size_half_points) / 2.0).into());
    }
    if !st.font.is_empty() {
        run.insert("font".into(), st.font.clone().into());
    }
    if st.color.is_some() {
        run.insert("color".into(), color(st.color));
    }
    if st.highlight.is_some() {
        run.insert("highlight".into(), color(st.highlight));
    }
    if let Some(link) = &r.link {
        run.insert("link".into(), link.clone().into());
    }
    if let Some(position) = review::position_name(st) {
        run.insert("position".into(), position.into());
    }
    if let Some((id, insertion)) = revision {
        run.insert("revision".into(), id.into());
        run.insert(if insertion { "inserted" } else { "deleted" }.into(), true.into());
    }
    Value::Object(run)
}

fn paragraph_json(p: &Paragraph, spans: &RevisionSpans) -> Value {
    let marks = spans.get(&p.id).map(Vec::as_slice).unwrap_or_default();
    let mut runs: Vec<Value> = Vec::new();
    let mut pos = 0;
    for r in p.runs.iter().filter(|r| !r.text.is_empty()) {
        let end = pos + r.text.len();
        // Cut the run where tracked changes start or end inside it.
        let mut cuts: Vec<usize> = marks
            .iter()
            .flat_map(|(range, _, _)| [range.start, range.end])
            .filter(|c| *c > pos && *c < end && r.text.is_char_boundary(c - pos))
            .collect();
        cuts.push(end);
        cuts.sort_unstable();
        cuts.dedup();
        let mut at = pos;
        for cut in cuts {
            let revision = marks.iter().find(|(range, _, _)| range.start <= at && at < range.end).map(|(_, id, ins)| (*id, *ins));
            runs.push(run_json(r, &r.text[at - pos..cut - pos], revision));
            at = cut;
        }
        pos = end;
    }
    json!({
        "type": "paragraph",
        "id": p.id,
        "style": style_name(p),
        "level": p.style.outline_level,
        "list": p.style.list.as_ref().map(|l| json!({ "id": l.id, "numbered": l.numbered, "level": l.level })),
        "align": alignment_name(&p.style.alignment),
        "indent": p.style.left_twips.max(0) / 20,
        "leftIndent": f64::from(p.style.left_twips) / 20.0,
        "firstLineIndent": f64::from(p.style.first_line_twips) / 20.0,
        "rightIndent": f64::from(p.style.right_twips) / 20.0,
        "tabs": p.style.tabs_twips.iter().map(|t| json!({ "pos": f64::from(*t) / 20.0, "align": "left" })).collect::<Vec<_>>(),
        "spacing": review::spacing_json(p),
        "pageBreakBefore": p.style.page_break_before,
        "checked": review::check_state(p),
        "runs": runs,
    })
}

fn block_json(block: &Block, spans: &RevisionSpans) -> Value {
    match block {
        Block::Paragraph(p) => paragraph_json(p, spans),
        Block::Table(t) => json!({
            "type": "table",
            "id": t.id,
            "rows": t.rows.iter().map(|row| row.iter().map(|cell| json!({
                "paragraphs": cell.paragraphs.iter().map(|p| paragraph_json(p, spans)).collect::<Vec<_>>(),
                "rowSpan": cell.row_span,
                "colSpan": cell.col_span,
                "fill": color(cell.fill),
            })).collect::<Vec<_>>()).collect::<Vec<_>>(),
        }),
        Block::Image(i) => json!({
            "type": "image",
            "id": i.id,
            "mime": i.mime,
            "alt": i.alt,
            "width": f64::from(i.width_twips) / 15.0,
            "height": f64::from(i.height_twips) / 15.0,
        }),
        Block::SectionBreak => json!({ "type": "break" }),
    }
}
