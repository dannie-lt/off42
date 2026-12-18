//! Workbook commands over xls42-core. Cells and ranges are in A1 notation ("B3", "A1:D20"); rows in
//! `insert_rows`/`delete_rows` are 1-based numbers and columns are letters, as a user would say them. Every command
//! may name a sheet by its 0-based index (`sheet`); without it the command acts on the active sheet.

use crate::{column_name, Result, Rgb};
use serde::Deserialize;
use serde_json::{json, Value};
use xls42_core::{CellStyle, GridEdit, Range, SheetId, SortKey, SortOptions, Workbook, MAX_COLS, MAX_ROWS};

mod format;
mod layout;
pub use format::{compose_number_format, number_format_parts, CellFormat};
#[cfg(test)]
mod tests;

pub(crate) fn kind(name: &str) -> Result<String> {
    let kind = name.trim().trim_start_matches('.').to_ascii_lowercase();
    match kind.as_str() {
        "xlsx" | "ods" | "xls" | "csv" => Ok(kind),
        other => Err(format!("Unsupported spreadsheet format: {other}")),
    }
}

/// Parses "B3" into (row, column), 0-based.
pub fn cell_ref(text: &str) -> Result<(usize, usize)> {
    let t = text.trim().replace('$', "").to_ascii_uppercase();
    let split = t.find(|c: char| c.is_ascii_digit()).ok_or_else(|| format!("Invalid cell: {text}"))?;
    let (letters, digits) = t.split_at(split);
    if letters.is_empty() || letters.len() > 3 || !letters.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(format!("Invalid cell: {text}"));
    }
    let col = letters.bytes().fold(0usize, |n, b| n * 26 + usize::from(b - b'A' + 1)) - 1;
    let row = digits.parse::<usize>().map_err(|_| format!("Invalid cell: {text}"))?;
    if row == 0 || row > MAX_ROWS || col >= MAX_COLS {
        return Err(format!("Cell outside the sheet: {text}"));
    }
    Ok((row - 1, col))
}

/// Parses "A1:D20" (or a single cell) into a range.
pub fn range_ref(text: &str) -> Result<Range> {
    let (a, b) = text.split_once(':').unwrap_or((text, text));
    let (r0, c0) = cell_ref(a)?;
    let (r1, c1) = cell_ref(b)?;
    Ok(Range { top: r0.min(r1), left: c0.min(c1), bottom: r0.max(r1), right: c0.max(c1) })
}

pub(crate) fn column_ref(text: &str) -> Result<usize> {
    cell_ref(&format!("{}1", text.trim())).map(|(_, c)| c)
}

pub(crate) fn a1(row: usize, col: usize) -> String {
    format!("{}{}", column_name(col), row + 1)
}

pub(crate) fn range_text(r: Range) -> String {
    if r.top == r.bottom && r.left == r.right {
        a1(r.top, r.left)
    } else {
        format!("{}:{}", a1(r.top, r.left), a1(r.bottom, r.right))
    }
}

pub(crate) fn cells(r: Range) -> usize {
    (r.bottom - r.top + 1).saturating_mul(r.right - r.left + 1)
}

fn one() -> usize {
    1
}

#[derive(Debug, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    /// Values row by row from the top-left of `range`; a string starting with = is a formula, "" or null clears.
    /// One value over a larger range fills it (formulas adjusted per cell, like fill down).
    SetCells {
        #[serde(default)]
        sheet: Option<usize>,
        range: String,
        values: Vec<Vec<Value>>,
        /// AutoSum must never replace a value, even outside the visible window.
        #[serde(default)]
        require_empty: bool,
    },
    /// Clear the contents (not the formatting) of a range.
    Clear {
        #[serde(default)]
        sheet: Option<usize>,
        range: String,
    },
    InsertRows {
        #[serde(default)]
        sheet: Option<usize>,
        row: usize,
        count: usize,
    },
    DeleteRows {
        #[serde(default)]
        sheet: Option<usize>,
        row: usize,
        count: usize,
    },
    InsertColumns {
        #[serde(default)]
        sheet: Option<usize>,
        column: String,
        count: usize,
    },
    DeleteColumns {
        #[serde(default)]
        sheet: Option<usize>,
        column: String,
        count: usize,
    },
    /// An Excel number format code ("0.00", "#,##0", "0%", "\"€\"#,##0.00", "General" to reset).
    SetNumberFormat {
        #[serde(default)]
        sheet: Option<usize>,
        range: String,
        format: String,
    },
    /// Show one more (delta 1) or one fewer (delta -1) decimal place.
    AdjustDecimals {
        #[serde(default)]
        sheet: Option<usize>,
        range: String,
        delta: i32,
    },
    SetTextStyle {
        #[serde(default)]
        sheet: Option<usize>,
        range: String,
        #[serde(default)]
        bold: Option<bool>,
        #[serde(default)]
        italic: Option<bool>,
        #[serde(default)]
        underline: Option<bool>,
        color: Option<Rgb>,
        background: Option<Rgb>,
    },
    SortRange {
        #[serde(default)]
        sheet: Option<usize>,
        range: String,
        by_column: String,
        descending: bool,
        has_header: bool,
    },
    /// Font, size, colours ("" removes a colour), alignment ("general", "left", "center", "right"), vertical
    /// alignment ("bottom", "middle", "top") and wrapping; only the given properties change.
    SetCellFormat {
        #[serde(default)]
        sheet: Option<usize>,
        range: String,
        #[serde(default)]
        font: Option<String>,
        #[serde(default)]
        font_size: Option<u16>,
        #[serde(default)]
        color: Option<String>,
        #[serde(default)]
        background: Option<String>,
        #[serde(default)]
        align: Option<String>,
        #[serde(default)]
        valign: Option<String>,
        #[serde(default)]
        wrap: Option<bool>,
    },
    /// Thin cell borders: "all", "outline" (outer edges, inner ones cleared), "inside", "none", "top", "bottom",
    /// "left" or "right" (edges of the range).
    SetBorders {
        #[serde(default)]
        sheet: Option<usize>,
        range: String,
        borders: String,
    },
    MergeCells {
        #[serde(default)]
        sheet: Option<usize>,
        range: String,
    },
    /// Removes every merge that overlaps the range.
    UnmergeCells {
        #[serde(default)]
        sheet: Option<usize>,
        range: String,
    },
    /// Width in pixels of `count` columns from `column`.
    SetColumnWidth {
        #[serde(default)]
        sheet: Option<usize>,
        column: String,
        #[serde(default = "one")]
        count: usize,
        width: u16,
    },
    /// Height in pixels of `count` rows from `row` (1-based).
    SetRowHeight {
        #[serde(default)]
        sheet: Option<usize>,
        row: usize,
        #[serde(default = "one")]
        count: usize,
        height: u16,
    },
    /// Rows above and columns left of the panes that stay in view (0 and 0 unfreeze).
    SetFreeze {
        #[serde(default)]
        sheet: Option<usize>,
        rows: usize,
        columns: usize,
    },
    HideRows {
        #[serde(default)]
        sheet: Option<usize>,
        row: usize,
        #[serde(default = "one")]
        count: usize,
        hidden: bool,
    },
    HideColumns {
        #[serde(default)]
        sheet: Option<usize>,
        column: String,
        #[serde(default = "one")]
        count: usize,
        hidden: bool,
    },
    /// Extends `source` over `destination` (which contains it): numbers, dates and "Item 1" continue their series,
    /// other values and formulas repeat with relative references adjusted, formatting is copied.
    Autofill {
        #[serde(default)]
        sheet: Option<usize>,
        source: String,
        destination: String,
    },
    /// Replaces text in cell values (or in formulas too) of the sheet or the whole workbook (`scope`: "workbook").
    ReplaceAll {
        #[serde(default)]
        sheet: Option<usize>,
        find: String,
        replace: String,
        #[serde(default)]
        match_case: bool,
        #[serde(default)]
        whole_cell: bool,
        #[serde(default)]
        formulas: bool,
        #[serde(default)]
        scope: Option<String>,
    },
    /// Shows only the rows of `range` (below its header row) whose `column` contains `contains`.
    SetFilter {
        #[serde(default)]
        sheet: Option<usize>,
        range: String,
        column: String,
        contains: String,
    },
    ClearFilter {
        #[serde(default)]
        sheet: Option<usize>,
    },
    /// Highlights cells of `range` when the rule holds: "greater", "less", "equal" (numbers) or "contains" (text).
    AddConditionalFormat {
        #[serde(default)]
        sheet: Option<usize>,
        range: String,
        rule: String,
        value: String,
        #[serde(default)]
        color: Option<String>,
        #[serde(default)]
        background: Option<String>,
        #[serde(default)]
        bold: bool,
    },
    /// Removes the conditional formats whose ranges overlap `range`.
    ClearConditionalFormats {
        #[serde(default)]
        sheet: Option<usize>,
        range: String,
    },
    /// A chart ("bar", "line", "pie", "scatter") of `range`: a text first column gives the categories, a text
    /// first row the series names; each further column is a series. Placed at `anchor` (a cell).
    AddChart {
        #[serde(default)]
        sheet: Option<usize>,
        kind: String,
        range: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        anchor: Option<String>,
    },
    /// Changes a chart's type, title, place or data range.
    UpdateChart {
        #[serde(default)]
        sheet: Option<usize>,
        id: u64,
        #[serde(default)]
        kind: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        anchor: Option<String>,
        #[serde(default)]
        range: Option<String>,
    },
    DeleteChart {
        #[serde(default)]
        sheet: Option<usize>,
        id: u64,
    },
    AddSheet { sheet: Option<usize>, name: String },
    DuplicateSheet { sheet: Option<usize>, name: String },
    RenameSheet { sheet: Option<usize>, name: String },
    ReorderSheet { sheet: Option<usize>, index: usize },
    DeleteSheet { sheet: usize },
    GetSheetInfo { sheet: Option<usize>, focus: Option<String> },
    AggregateCells { sheet: Option<usize>, range: String, function: String },
    FindCells { sheet: Option<usize>, text: String, range: Option<String>, after: Option<String> },
    ReadCells {
        sheet: Option<usize>,
        range: String,
        start: Option<usize>,
        length: Option<usize>,
    },
}

impl Command {
    fn sheet(&self) -> Option<usize> {
        match self {
            Self::SetCells { sheet, .. }
            | Self::Clear { sheet, .. }
            | Self::InsertRows { sheet, .. }
            | Self::DeleteRows { sheet, .. }
            | Self::InsertColumns { sheet, .. }
            | Self::DeleteColumns { sheet, .. }
            | Self::SetNumberFormat { sheet, .. }
            | Self::AdjustDecimals { sheet, .. }
            | Self::SetTextStyle { sheet, .. }
            | Self::SetCellFormat { sheet, .. }
            | Self::SetBorders { sheet, .. }
            | Self::MergeCells { sheet, .. }
            | Self::UnmergeCells { sheet, .. }
            | Self::SetColumnWidth { sheet, .. }
            | Self::SetRowHeight { sheet, .. }
            | Self::SetFreeze { sheet, .. }
            | Self::HideRows { sheet, .. }
            | Self::HideColumns { sheet, .. }
            | Self::Autofill { sheet, .. }
            | Self::ReplaceAll { sheet, .. }
            | Self::SetFilter { sheet, .. }
            | Self::ClearFilter { sheet }
            | Self::AddConditionalFormat { sheet, .. }
            | Self::ClearConditionalFormats { sheet, .. }
            | Self::AddChart { sheet, .. }
            | Self::UpdateChart { sheet, .. }
            | Self::DeleteChart { sheet, .. }
            | Self::AddSheet { sheet, .. }
            | Self::DuplicateSheet { sheet, .. }
            | Self::RenameSheet { sheet, .. }
            | Self::ReorderSheet { sheet, .. }
            | Self::SortRange { sheet, .. }
            | Self::AggregateCells { sheet, .. }
            | Self::FindCells { sheet, .. }
            | Self::GetSheetInfo { sheet, .. }
            | Self::ReadCells { sheet, .. } => *sheet,
            Self::DeleteSheet { sheet } => Some(*sheet),
        }
    }
    fn reads_only(&self) -> bool {
        matches!(self, Self::AggregateCells { .. } | Self::FindCells { .. } | Self::GetSheetInfo { .. } | Self::ReadCells { .. })
    }
}

pub struct SpreadsheetSession {
    pub(crate) book: Workbook,
}

pub(crate) fn failed(e: xls42_core::Error) -> String {
    e.to_string()
}

impl SpreadsheetSession {
    pub fn blank() -> Self {
        let mut book = Workbook::new(1, 1).expect("a 1×1 workbook");
        book.set_history_limit(crate::HISTORY_DEPTH);
        Self { book }
    }

    pub fn open(bytes: &[u8], from: &str) -> Result<Self> {
        let mut book = open_workbook(bytes, from)?;
        book.set_history_limit(crate::HISTORY_DEPTH);
        Ok(Self { book })
    }

    pub fn cell_input(mut self, index: usize, address: &str) -> Result<(usize, String, String)> {
        let sheets = self.book.sheets();
        let (id, name) = sheets.get(index).ok_or("No such sheet")?;
        self.book.select_sheet(*id).map_err(failed)?;
        let (row, col) = cell_ref(address)?;
        Ok((sheets.len(), name.clone(), self.book.cell(row, col).unwrap_or_default().into()))
    }

    pub fn workbook(&self) -> &Workbook {
        &self.book
    }
    /// The workbook for operations that only change which sheet is shown (printing every sheet); edits go through
    /// the session's commands so they can be undone.
    pub fn workbook_mut(&mut self) -> &mut Workbook {
        &mut self.book
    }

    pub(crate) fn undo(&mut self) -> bool {
        self.book.undo()
    }

    pub(crate) fn redo(&mut self) -> bool {
        self.book.redo()
    }

    fn sheet_id(&self, index: Option<usize>) -> Result<SheetId> {
        match index {
            None => Ok(self.book.active_sheet()),
            Some(i) => self.book.sheets().get(i).map(|s| s.0).ok_or_else(|| format!("No sheet {i}")),
        }
    }

    pub(crate) fn apply(&mut self, commands: Vec<Value>) -> Result<Vec<Value>> {
        // {"command": "detach_original"} alone: save from the workbook model from now on instead of patching the
        // opened Office file, which makes structural edits possible; parts the model does not represent are not
        // written again. A choice of the person editing (not an assistant tool) and not an Undo step.
        if commands.iter().any(|c| c.get("command").and_then(Value::as_str) == Some("detach_original")) {
            if commands.len() > 1 || commands[0].as_object().is_some_and(|o| o.len() > 1) {
                return Err("detach_original is sent on its own".into());
            }
            if self.book.is_signed() {
                return Err("The signed workbook is read-only to preserve its digital signature.".into());
            }
            let detached = self.book.detach_external_source().map_err(failed)?;
            return Ok(vec![json!({ "detached": detached })]);
        }
        let commands = commands
            .into_iter()
            .map(|c| serde_json::from_value::<Command>(c).map_err(|e| format!("Invalid command: {e}")))
            .collect::<Result<Vec<_>>>()?;
        if commands.iter().all(Command::reads_only) {
            return commands
                .iter()
                .map(|c| {
                    let id = self.sheet_id(c.sheet())?;
                    self.book.with_sheet(id, |w| read(w, c)).map_err(failed)?
                })
                .collect();
        }
        if self.book.is_signed() {
            return Err("The signed workbook is read-only to preserve its digital signature.".into());
        }
        if self.book.is_read_only() {
            return Err("XLS workbooks are read-only: save the values as CSV or open an XLSX or ODS copy.".into());
        }
        let active = self.book.active_sheet();
        let mut error = None;
        let outcome = self.book.batch(|w| {
            let mut results = Vec::new();
            // Resolve a target when the command runs. Earlier commands in this batch can
            // create or reorder sheets, as they did in the assistant's working copy.
            let mut default_sheet = active;
            for command in &commands {
                let id = if let Some(index) = command.sheet() {
                    let Some((id, _)) = w.sheets().into_iter().nth(index) else {
                        error = Some(format!("No sheet {index}"));
                        return Err(xls42_core::Error::Invalid("worksheet index"));
                    };
                    id
                } else {
                    default_sheet
                };
                if w.active_sheet() != id {
                    w.select_sheet(id)?;
                }
                let result = if command.reads_only() { read(w, command) } else { write(w, command) };
                match result {
                    Ok(v) => {
                        if matches!(command, Command::DeleteSheet { .. }) && id == default_sheet {
                            default_sheet = w.active_sheet();
                        }
                        results.push(v);
                    }
                    Err(e) => {
                        error = Some(e);
                        return Err(xls42_core::Error::Invalid(""));
                    }
                }
            }
            if w.active_sheet() != default_sheet {
                w.select_sheet(default_sheet)?;
            }
            Ok(results)
        });
        if let Some(e) = error {
            return Err(e);
        }
        outcome.map_err(failed)
    }

    /// One sheet for drawing: `{sheets: [{name}], active, sheet: {index, name, rows, cols, truncated,
    /// cells: [[row, col, text]], inputs: [[row, col, input]], styles: [[row, col, {bold, italic, underline,
    /// format}]]}}`. `inputs` lists cells whose input differs from the displayed text (formulas, formatted
    /// numbers); `styles` cells with non-default bold, italic, underline or number format.
    pub(crate) fn snapshot(&self, options: &Value) -> Result<Value> {
        let sheets = self.book.sheets();
        let active = sheets.iter().position(|s| s.0 == self.book.active_sheet()).unwrap_or(0);
        let index = options.get("sheet").and_then(Value::as_u64).map_or(active, |i| i as usize).min(sheets.len() - 1);
        let max_rows = options.get("maxRows").and_then(Value::as_u64).map_or(1000, |n| n as usize);
        let max_cols = options.get("maxCols").and_then(Value::as_u64).map_or(100, |n| n as usize);
        let (id, name) = sheets[index].clone();
        if options.get("print").and_then(Value::as_bool) == Some(true) {
            // The print view needs formatted values across the entire sheet, including formula spills.
            // Iterating occupied cells avoids building the empty rectangle between distant addresses.
            return self.book.with_sheet(id, |w| {
                let display = w.display_cells();
                let hidden = w.hidden_rows_from_cells(&display);
                let mut layout = w.sheet_print_layout(&hidden)?;
                let areas: Vec<Range> = serde_json::from_value(layout["areas"].clone()).map_err(|e| e.to_string())?;
                let cells = display.into_iter().filter(|((r,c),_)| !hidden.contains(r)
                    && !w.sheet_view().hidden_columns.contains(c)
                    && (areas.is_empty() || areas.iter().any(|a| a.top <= *r && *r <= a.bottom && a.left <= *c && *c <= a.right)))
                    .map(|((row, col), text)| {
                        let style = w.style(row, col);
                        json!([row, col, text, style.is_some_and(|s| s.bold),
                            style.is_some_and(|s| s.italic), style.is_some_and(|s| s.underline)])
                    }).collect::<Vec<_>>();
                layout["cells"] = Value::Array(cells);
                Ok(layout)
            }).map_err(failed)?;
        }
        let sheet = self
            .book
            .with_sheet(id, |w| {
                let mut truncated = false;
                let display = w.display_window(max_rows, max_cols);
                let hidden = w.hidden_rows_from_cells(&display);
                let axis_end = |count: usize, hidden: &std::collections::BTreeSet<usize>, limit: usize| {
                    let mut end = count.min(limit);
                    for index in hidden {
                        if *index >= end || end == limit { break; }
                        end += 1;
                    }
                    end
                };
                let max_rows = axis_end(max_rows, &hidden, MAX_ROWS);
                let max_cols = axis_end(max_cols, &w.sheet_view().hidden_columns, MAX_COLS);
                let mut cells = Vec::new();
                let mut inputs = Vec::new();
                let mut styles = Vec::new();
                for (&(row, col), text) in &display {
                    if hidden.contains(&row) || w.sheet_view().hidden_columns.contains(&col) { continue; }
                    if row >= max_rows || col >= max_cols {
                        truncated = true;
                        continue;
                    }
                    cells.push(json!([row, col, text]));
                }
                for (row, col, input) in w.active_inputs() {
                    if input.is_empty() {
                        if row < max_rows && col < max_cols && !hidden.contains(&row)
                            && !w.sheet_view().hidden_columns.contains(&col)
                        {
                            if let Some(style) = w.style(row, col).filter(|s| **s != CellStyle::default()) {
                                styles.push(style_json(row, col, style));
                            }
                        }
                        continue;
                    }
                    if hidden.contains(&row) || w.sheet_view().hidden_columns.contains(&col) { continue; }
                    if row >= max_rows || col >= max_cols {
                        truncated = true;
                        continue;
                    }
                    if display.get(&(row, col)).map(String::as_str) != Some(input) {
                        inputs.push(json!([row, col, input]));
                    }
                    if let Some(style) = w.style(row, col).filter(|s| **s != CellStyle::default()) {
                        styles.push(style_json(row, col, style));
                    }
                }
                // Conditional formats and table styles as they show, for the cells they change.
                let mut rendered = Vec::new();
                let mut seen = std::collections::BTreeSet::new();
                for rule in w.conditional_formats() {
                    let r = rule.range;
                    for row in r.top..=r.bottom.min(max_rows.saturating_sub(1)) {
                        for col in r.left..=r.right.min(max_cols.saturating_sub(1)) {
                            if !seen.insert((row, col)) {
                                continue;
                            }
                            if let (Some(shown), Some(base)) = (w.effective_style(row, col), w.style(row, col)) {
                                if shown != *base {
                                    rendered.push(style_json(row, col, &shown));
                                }
                            }
                        }
                    }
                }
                let view = w.sheet_view();
                let filtered: Vec<_> = hidden.difference(&view.hidden_rows).copied().collect();
                json!({
                    "index": index,
                    "name": name,
                    "rows": w.rows(),
                    "cols": w.cols(),
                    "truncated": truncated,
                    "cells": cells,
                    "inputs": inputs,
                    "styles": styles,
                    "rendered": rendered,
                    "widths": w.column_width_overrides().collect::<Vec<_>>(),
                    "heights": w.row_height_overrides().collect::<Vec<_>>(),
                    "merges": w.merges().iter().map(|m| [m.top, m.left, m.bottom, m.right]).collect::<Vec<_>>(),
                    "frozen": [view.frozen_rows, view.frozen_columns],
                    "hiddenRows": view.hidden_rows,
                    "hiddenCols": view.hidden_columns,
                    "filter": w.sheet_filter().map(|f| json!({ "range": range_text(f.range), "column": column_name(f.column), "contains": f.contains, "hidden": filtered })),
                    "conditional": w.conditional_formats().iter().map(layout::rule_json).collect::<Vec<_>>(),
                    "charts": layout::charts_json(w),
                    "protected": w.is_protected(),
                })
            })
            .map_err(failed)?;
        let read_only = self.book.is_read_only();
        Ok(json!({
            "kind": "spreadsheet",
            "editable": !read_only,
            "reason": if self.book.is_signed() { Some("The signed workbook is read-only to preserve its digital signature.") } else if read_only { Some("XLS workbooks are read-only: export the values as CSV.") } else { None },
            "readOnly": read_only,
            "external": self.book.has_external_source() && !read_only,
            "sheets": sheets.iter().map(|(_, name)| json!({ "name": name })).collect::<Vec<_>>(),
            "active": active,
            "sheet": sheet,
        }))
    }

    pub(crate) fn save(&self, to: &str) -> Result<Vec<u8>> {
        encode_workbook(&self.book, to)
    }
}

fn style_json(row: usize, col: usize, style: &CellStyle) -> Value {
    json!([row, col, cell_style(style)])
}

const ALIGN: [&str; 4] = ["general", "left", "center", "right"];
const VALIGN: [&str; 3] = ["bottom", "top", "middle"];

fn cell_style(style: &CellStyle) -> Value {
    let mut result = json!({ "bold":style.bold, "italic":style.italic, "underline":style.underline, "format":style.number_format });
    // Font, size, borders, alignment and wrapping only when set (defaults are left out).
    if !style.font.is_empty() {
        result["font"] = json!(style.font);
    }
    if style.font_size > 0 {
        result["size"] = json!(style.font_size);
    }
    if style.borders & 15 != 0 {
        result["borders"] = json!(style.borders & 15);
    }
    if style.align != 0 {
        result["align"] = json!(ALIGN.get(usize::from(style.align)).copied().unwrap_or("general"));
    }
    if style.valign != 0 {
        result["valign"] = json!(VALIGN.get(usize::from(style.valign)).copied().unwrap_or("bottom"));
    }
    if style.wrap {
        result["wrap"] = json!(true);
    }
    if let Some(rgb) = style.foreground {
        result["color"] = json!(format!("#{rgb:06X}"));
    }
    if let Some(rgb) = style.background {
        result["background"] = json!(format!("#{rgb:06X}"));
    }
    result
}

fn value_text(value: &Value) -> Result<String> {
    Ok(match value {
        Value::Null => String::new(),
        Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => return Err("Cell values are text, numbers, true/false or null".into()),
    })
}

/// Runs `edit` with the sheet's allocated area grown to cover `range` when it does not already.
pub(crate) fn within(w: &mut Workbook, range: Range, edit: impl FnOnce(&mut Workbook) -> Result<Value>) -> Result<Value> {
    if range.bottom < w.rows() && range.right < w.cols() {
        return edit(w);
    }
    let mut error = None;
    let outcome = w.edit_expanding(range, |w| {
        edit(w).map_err(|e| {
            error = Some(e);
            xls42_core::Error::Invalid("")
        })
    });
    match error {
        Some(e) => Err(e),
        None => outcome.map_err(failed),
    }
}

pub(crate) fn patch_styles(w: &mut Workbook, range: Range, patch: impl Fn(&CellStyle) -> CellStyle) -> Result<Value> {
    within(w, range, |w| w.update_style(range, &patch).map(|changed| json!({ "changed": changed })).map_err(failed))
}

/// Adds or removes one decimal place in a number format code ("" or General start from the shown value).
fn adjust_decimals(code: &str, shown: &str, delta: i32) -> String {
    let code = code.trim();
    if code.is_empty() || code.eq_ignore_ascii_case("general") {
        let decimals = shown.split_once('.').map_or(0, |(_, f)| f.chars().take_while(char::is_ascii_digit).count());
        let next = (decimals as i32).saturating_add(delta).clamp(0, 15) as usize;
        return if next == 0 { "0".into() } else { format!("0.{}", "0".repeat(next)) };
    }
    // The first run of digit placeholders is the number; keep what surrounds it (currency, %).
    let Some(start) = code.find(['0', '#']) else { return code.into() };
    let end = code[start..].find(|c: char| !matches!(c, '0' | '#' | ',' | '.')).map_or(code.len(), |n| start + n);
    let number = &code[start..end];
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    let next = (fraction.len() as i32).saturating_add(delta).clamp(0, 15) as usize;
    let fraction = if next == 0 { String::new() } else { format!(".{}", "0".repeat(next)) };
    format!("{}{whole}{fraction}{}", &code[..start], &code[end..])
}

fn write(w: &mut Workbook, command: &Command) -> Result<Value> {
    match command {
        Command::SetCells { range, values, require_empty, .. } => {
            let target = range_ref(range)?;
            if values.is_empty() || values.iter().any(Vec::is_empty) {
                return Err("Give at least one value".into());
            }
            let texts = values
                .iter()
                .map(|row| row.iter().map(value_text).collect::<Result<Vec<_>>>())
                .collect::<Result<Vec<_>>>()?;
            let fill = texts.len() == 1 && texts[0].len() == 1 && cells(target) > 1;
            let area = if fill {
                target
            } else {
                let width = texts.iter().map(Vec::len).max().unwrap_or(1);
                Range {
                    top: target.top,
                    left: target.left,
                    bottom: target.top + texts.len() - 1,
                    right: target.left + width - 1,
                }
            };
            if area.bottom >= MAX_ROWS || area.right >= MAX_COLS {
                return Err("The values do not fit on the sheet".into());
            }
            if cells(area) > 100_000 {
                return Err("At most 100,000 cells at a time".into());
            }
            within(w, area, |w| {
                // Extending the sheet can itself make a previously blocked array fit.
                if *require_empty && (cells(area) != 1 || !w.is_empty_destination(area.top, area.left)) {
                    return Err("Choose an empty cell for the result".into());
                }
                if fill && texts[0][0].starts_with('=') {
                    w.set_cell(area.top, area.left, texts[0][0].clone()).map_err(failed)?;
                    let source = Range { top: area.top, left: area.left, bottom: area.top, right: area.left };
                    w.fill_range(source, area).map_err(failed)?;
                } else if fill {
                    let text = texts[0][0].as_str();
                    w.write_cells((area.top..=area.bottom).flat_map(|r| {
                        (area.left..=area.right).map(move |c| (r, c, text))
                    })).map_err(failed)?;
                } else if cells(area) == 1 {
                    w.set_cell(area.top, area.left, texts[0][0].clone()).map_err(failed)?;
                } else {
                    w.write_cells(texts.iter().enumerate().flat_map(|(i, row)| {
                        row.iter().enumerate().map(move |(j, v)| (area.top + i, area.left + j, v.as_str()))
                    })).map_err(failed)?;
                }
                Ok(json!({ "range": range_text(area) }))
            })
        }
        Command::Clear { range, .. } => {
            let mut r = range_ref(range)?;
            if r.top >= w.rows() || r.left >= w.cols() {
                return Ok(json!({ "cleared": 0 }));
            }
            r.bottom = r.bottom.min(w.rows() - 1);
            r.right = r.right.min(w.cols() - 1);
            let targets: Vec<_> = w.active_inputs()
                .filter(|&(row, col, value)| !value.is_empty()
                    && (r.top..=r.bottom).contains(&row) && (r.left..=r.right).contains(&col))
                .map(|(row, col, _)| (row, col, ""))
                .collect();
            let count = targets.len();
            if count != 0 {
                w.write_cells(targets).map_err(failed)?;
            }
            Ok(json!({ "cleared": count }))
        }
        Command::InsertRows { row, count, .. } | Command::DeleteRows { row, count, .. } => {
            let delete = matches!(command, Command::DeleteRows { .. });
            if *row == 0 || *count == 0 || *count > 1000 {
                return Err("Rows are numbered from 1; insert or delete 1 to 1000 at a time".into());
            }
            let edit = if delete { GridEdit::DeleteRows } else { GridEdit::InsertRows };
            Ok(json!({ "changed": w.edit_grid(edit, row - 1, *count).map_err(failed)? }))
        }
        Command::InsertColumns { column, count, .. } | Command::DeleteColumns { column, count, .. } => {
            if *count == 0 || *count > 100 {
                return Err("Insert or delete 1 to 100 columns at a time".into());
            }
            let edit = if matches!(command, Command::DeleteColumns { .. }) { GridEdit::DeleteColumns } else { GridEdit::InsertColumns };
            Ok(json!({ "changed": w.edit_grid(edit, column_ref(column)?, *count).map_err(failed)? }))
        }
        Command::SetNumberFormat { range, format, .. } => {
            let r = range_ref(range)?;
            let code = if format.trim().eq_ignore_ascii_case("general") { String::new() } else { format.trim().to_owned() };
            patch_styles(w, r, |s| CellStyle { number_format: code.clone(), ..s.clone() })
        }
        Command::AdjustDecimals { range, delta, .. } => {
            let r = range_ref(range)?;
            if *delta == 0 {
                return Ok(json!({ "changed": false }));
            }
            if cells(r) > 100_000 {
                return Err("At most 100,000 cells at a time".into());
            }
            let shown = w.display_cells();
            let mut changed = false;
            within(w, r, |w| {
                for row in r.top..=r.bottom {
                    for col in r.left..=r.right {
                        let old = w.style(row, col).map(|s| s.number_format.clone()).unwrap_or_default();
                        let text = shown.get(&(row, col)).map(String::as_str).unwrap_or("");
                        let code = adjust_decimals(&old, text, *delta);
                        if code != old {
                            let cell = Range { top: row, left: col, bottom: row, right: col };
                            changed |= w
                                .update_style(cell, |s| CellStyle { number_format: code.clone(), ..s.clone() })
                                .map_err(failed)?;
                        }
                    }
                }
                Ok(json!({ "changed": changed }))
            })
        }
        Command::SetTextStyle { range, bold, italic, underline, color, background, .. } => {
            if bold.is_none() && italic.is_none() && underline.is_none() && color.is_none() && background.is_none() {
                return Err("Choose a text style, text color or cell background".into());
            }
            let r = range_ref(range)?;
            patch_styles(w, r, |s| CellStyle {
                bold: bold.unwrap_or(s.bold),
                italic: italic.unwrap_or(s.italic),
                underline: underline.unwrap_or(s.underline),
                foreground: color.map(|rgb| rgb.0).or(s.foreground),
                background: background.map(|rgb| rgb.0).or(s.background),
                ..s.clone()
            })
        }
        Command::SortRange { range, by_column, descending, has_header, .. } => {
            let mut r = range_ref(range)?;
            let key = column_ref(by_column)?;
            if key < r.left || key > r.right {
                return Err(format!("Column {by_column} is outside {range}"));
            }
            if r.top >= w.rows() || r.left >= w.cols() {
                return Ok(json!({ "changed": false }));
            }
            r.bottom = r.bottom.min(w.rows() - 1);
            r.right = r.right.min(w.cols() - 1);
            let options = SortOptions { header: *has_header, ..Default::default() };
            let changed = w
                .sort_with_options(r, &[SortKey { index: key, descending: *descending }], &options)
                .map_err(failed)?;
            Ok(json!({ "changed": changed }))
        }
        Command::AddSheet { name, .. } | Command::DuplicateSheet { name, .. } => {
            let id = if matches!(command, Command::AddSheet { .. }) {
                w.add_sheet(name)
            } else {
                w.duplicate_sheet(w.active_sheet(), name)
            }.map_err(failed)?;
            let index = w.sheets().iter().position(|(sheet, _)| *sheet == id).ok_or("New sheet is missing")?;
            Ok(json!({ "sheet": index, "name": name }))
        }
        Command::RenameSheet { name, .. } => w.rename_sheet(w.active_sheet(), name)
            .map(|changed| json!({ "changed": changed, "name": name })).map_err(failed),
        Command::ReorderSheet { index, .. } => w.reorder_sheet(w.active_sheet(), *index)
            .map(|changed| json!({ "changed": changed, "sheet": index })).map_err(failed),
        Command::DeleteSheet { .. } => w.delete_sheet(w.active_sheet())
            .map(|changed| json!({ "changed": changed, "sheet_count": w.sheets().len() })).map_err(failed),
        Command::SetCellFormat { range, font, font_size, color, background, align, valign, wrap, .. } => {
            let r = range_ref(range)?;
            let patch = layout::FormatPatch::new(font, *font_size, color, background, align, valign, *wrap)?;
            patch_styles(w, r, |s| patch.apply(s))
        }
        Command::SetBorders { range, borders, .. } => layout::set_borders(w, range_ref(range)?, borders),
        Command::MergeCells { range, .. } => {
            let r = range_ref(range)?;
            within(w, r, |w| w.merge(r).map(|changed| json!({ "changed": changed })).map_err(failed))
        }
        Command::UnmergeCells { range, .. } => layout::unmerge(w, range_ref(range)?),
        Command::SetColumnWidth { column, count, width, .. } => layout::set_widths(w, column_ref(column)?, *count, *width),
        Command::SetRowHeight { row, count, height, .. } => {
            if *row == 0 {
                return Err("Rows are numbered from 1".into());
            }
            layout::set_heights(w, row - 1, *count, *height)
        }
        Command::SetFreeze { rows, columns, .. } => layout::set_freeze(w, *rows, *columns),
        Command::HideRows { row, count, hidden, .. } => {
            if *row == 0 {
                return Err("Rows are numbered from 1".into());
            }
            layout::hide(w, true, row - 1, *count, *hidden)
        }
        Command::HideColumns { column, count, hidden, .. } => layout::hide(w, false, column_ref(column)?, *count, *hidden),
        Command::Autofill { source, destination, .. } => layout::autofill(w, range_ref(source)?, range_ref(destination)?),
        Command::ReplaceAll { find, replace, match_case, whole_cell, formulas, scope, .. } => {
            let workbook = match scope.as_deref() {
                None | Some("sheet") => false,
                Some("workbook") => true,
                Some(other) => return Err(format!("Unknown scope {other}: use sheet or workbook")),
            };
            layout::replace_all(w, find, replace, *match_case, *whole_cell, *formulas, workbook)
        }
        Command::SetFilter { range, column, contains, .. } => layout::set_filter(w, range_ref(range)?, column_ref(column)?, contains),
        Command::ClearFilter { .. } => w.set_filter(None).map(|changed| json!({ "changed": changed })).map_err(failed),
        Command::AddConditionalFormat { range, rule, value, color, background, bold, .. } => {
            layout::add_conditional_format(w, range_ref(range)?, rule, value, color.as_deref(), background.as_deref(), *bold)
        }
        Command::ClearConditionalFormats { range, .. } => layout::clear_conditional_formats(w, range_ref(range)?),
        Command::AddChart { kind, range, title, anchor, .. } => {
            let anchor = anchor.as_deref().map(cell_ref).transpose()?;
            layout::add_chart(w, kind, range_ref(range)?, title, anchor)
        }
        Command::UpdateChart { id, kind, title, anchor, range, .. } => {
            let anchor = anchor.as_deref().map(cell_ref).transpose()?;
            let range = range.as_deref().map(range_ref).transpose()?;
            layout::update_chart(w, *id, kind.as_deref(), title.as_deref(), anchor, range)
        }
        Command::DeleteChart { id, .. } => w.delete_chart(*id).map(|changed| json!({ "changed": changed })).map_err(failed),
        Command::AggregateCells { .. } | Command::FindCells { .. } | Command::GetSheetInfo { .. } | Command::ReadCells { .. } => read(w, command),
    }
}

fn read(w: &Workbook, command: &Command) -> Result<Value> {
    if let Command::AggregateCells { range, function, .. } = command {
        let value = w.range_statistic(range_ref(range)?, function).map_err(str::to_owned)?;
        return Ok(json!({"range":range,"function":function,"value":value}));
    }
    let shown = w.display_cells();
    match command {
        Command::GetSheetInfo { focus, .. } => {
            let used = shown.keys().fold(None, |acc: Option<(usize, usize)>, &(r, c)| {
                Some(acc.map_or((r, c), |(mr, mc)| (mr.max(r), mc.max(c))))
            });
            let sheets = w.sheets();
            let index = sheets.iter().position(|(id, _)| *id == w.active_sheet()).ok_or("No active sheet")?;
            let name = &sheets[index].1;
            let names: Vec<_> = sheets.iter().map(|(_, name)| name).collect();
            let (rows, cols) = used.map_or((0, 0), |(r, c)| (r + 1, c + 1));
            let used_range = used.map(|(bottom, right)| range_text(Range { top: 0, left: 0, bottom, right }));
            if let Some(focus) = focus {
                let selection = range_ref(focus)?;
                let (r, c) = (selection.top, selection.left);
                let left = c.saturating_sub(1);
                let right = (c + 1).min(MAX_COLS - 1);
                let cell = |row, col| {
                    let text = shown.get(&(row, col)).map(String::as_str).unwrap_or("");
                    let mut chars = text.chars();
                    let value: String = chars.by_ref().take(64).collect();
                    json!({"address":a1(row,col),"value":value,"truncated":chars.next().is_some()})
                };
                let headers: Vec<_> = (left..=right).map(|col| cell(0, col)).collect();
                let nearby: Vec<_> = (r.saturating_sub(1)..=(r + 1).min(MAX_ROWS - 1))
                    .flat_map(|row| (left..=right).map(move |col| cell(row, col)))
                    .collect();
                return Ok(
                    json!({"kind":"spreadsheet","sheet":name,"sheet_index":index,"sheets":names,"used_range":used_range,"selection":range_text(selection),
                    "headers_row_1":headers,"near_selection":nearby}),
                );
            }
            let preview: Vec<Vec<String>> = (0..rows.min(5))
                .map(|r| {
                    (0..cols.min(6))
                        .map(|c| shown.get(&(r, c)).map(|v| v.chars().take(100).collect()).unwrap_or_default())
                        .collect()
                })
                .collect();
            Ok(json!({
                "name": name, "sheet_index": index, "sheets": names,
                "used_range": used_range, "columns_not_shown":cols.saturating_sub(6),
                "rows": preview,
                "rows_not_shown": rows.saturating_sub(5),
            }))
        }
        Command::FindCells { text, range, after, .. } => {
            if text.is_empty() {
                return Err("Give text to find".into());
            }
            let needle = text.to_lowercase();
            let area = range.as_deref().map(range_ref).transpose()?;
            let after = after.as_deref().map(cell_ref).transpose()?;
            let mut matches = Vec::new();
            let mut next_after = None;
            let mut last = String::new();
            for (&(r, c), value) in &shown {
                if after.is_some_and(|p| (r, c) <= p)
                    || area.is_some_and(|a| r < a.top || r > a.bottom || c < a.left || c > a.right)
                {
                    continue;
                }
                if value.to_lowercase().contains(&needle) {
                    if matches.len() == 12 {
                        next_after = Some(last);
                        break;
                    }
                    last = a1(r, c);
                    matches.push(json!({"address":last,"preview":value.chars().take(100).collect::<String>()}));
                }
            }
            Ok(json!({"matches":matches,"next_after":next_after}))
        }
        Command::ReadCells { range, start, length, .. } => {
            let r = range_ref(range)?;
            if cells(r) > 2000 {
                return Err("Read at most 2000 cells at a time".into());
            }
            let start = start.unwrap_or(0);
            let length = length.unwrap_or(usize::MAX);
            let mut next_starts = serde_json::Map::new();
            let mut part = |text: &str, address: &str| {
                let mut chars = text.chars().skip(start);
                let result: String = chars.by_ref().take(length).collect();
                if chars.next().is_some() {
                    next_starts.insert(address.into(), json!(start.saturating_add(length)));
                }
                result
            };
            let mut formulas = serde_json::Map::new();
            let mut formats = serde_json::Map::new();
            let mut styles = serde_json::Map::new();
            let values: Vec<Vec<String>> = (r.top..=r.bottom)
                .map(|row| {
                    (r.left..=r.right)
                        .map(|col| {
                            if let Some(input) = w.cell(row, col).filter(|t| t.starts_with('=')) {
                                formulas.insert(a1(row, col), part(input, &a1(row, col)).into());
                            }
                            if let Some(style) = w.style(row, col) {
                                if !style.number_format.is_empty() {
                                    formats.insert(a1(row, col), part(&style.number_format, &a1(row, col)).into());
                                }
                                if style.bold || style.italic || style.underline || style.foreground.is_some() || style.background.is_some() {
                                    styles.insert(a1(row, col), cell_style(style));
                                }
                            }
                            shown.get(&(row, col)).map(|v| part(v, &a1(row, col))).unwrap_or_default()
                        })
                        .collect()
                })
                .collect();
            Ok(
                json!({ "range": range_text(r), "values": values, "formulas": formulas, "formats": formats, "styles":styles, "next_starts":next_starts }),
            )
        }
        _ => Err("Not a read command".into()),
    }
}

pub fn open_workbook(bytes: &[u8], from: &str) -> Result<Workbook> {
    let kind = kind(from)?;
    if kind == "csv" { Workbook::from_csv_bytes(bytes) } else { Workbook::from_office_bytes(bytes, &kind) }
        .map_err(failed)
}

pub fn encode_workbook(book: &Workbook, to: &str) -> Result<Vec<u8>> {
    match kind(to)?.as_str() {
        "xlsx" => book.xlsx_bytes(),
        "ods" => book.ods_bytes(),
        "csv" => book.csv_bytes(),
        other => return Err(format!("Cannot save spreadsheets as {other}")),
    }
    .map_err(failed)
}
