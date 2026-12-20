//! Cell formatting, borders, merges, sizes, panes, AutoFill, Replace All, filters, conditional formats and charts.

use super::{a1, cells, failed, range_text, within, Result};
use serde_json::{json, Value};
use xls42_core::{
    CellStyle, Chart, ChartKind, ChartSeries, Condition, ConditionalFormat, Range, SheetFilter, Workbook, MAX_COLS, MAX_ROWS,
};

const TOO_MANY: &str = "At most 100,000 cells at a time";

fn rgb(text: &str) -> Result<Option<u32>> {
    let text = text.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let hex = text.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    hex.and_then(|h| u32::from_str_radix(h, 16).ok()).map(Some).ok_or_else(|| format!("Expected a color in #RRGGBB format: {text}"))
}

/// The properties a `set_cell_format` request changes.
pub(crate) struct FormatPatch {
    font: Option<String>,
    font_size: Option<u16>,
    color: Option<Option<u32>>,
    background: Option<Option<u32>>,
    align: Option<u8>,
    valign: Option<u8>,
    wrap: Option<bool>,
}

impl FormatPatch {
    pub(crate) fn new(
        font: &Option<String>,
        font_size: Option<u16>,
        color: &Option<String>,
        background: &Option<String>,
        align: &Option<String>,
        valign: &Option<String>,
        wrap: Option<bool>,
    ) -> Result<Self> {
        if font.as_ref().is_some_and(|f| f.chars().count() > 64 || f.chars().any(char::is_control)) {
            return Err("Font names are at most 64 characters".into());
        }
        if font_size.is_some_and(|s| s > 409) {
            return Err("Font sizes are 1 to 409 points (0 resets)".into());
        }
        let align = align
            .as_deref()
            .map(|a| match a {
                "general" => Ok(0),
                "left" => Ok(1),
                "center" => Ok(2),
                "right" => Ok(3),
                other => Err(format!("Unknown alignment {other}: use general, left, center or right")),
            })
            .transpose()?;
        let valign = valign
            .as_deref()
            .map(|a| match a {
                "bottom" => Ok(0),
                "top" => Ok(1),
                "middle" => Ok(2),
                other => Err(format!("Unknown vertical alignment {other}: use bottom, middle or top")),
            })
            .transpose()?;
        let patch = Self {
            font: font.as_ref().map(|f| f.trim().to_owned()),
            font_size,
            color: color.as_deref().map(rgb).transpose()?,
            background: background.as_deref().map(rgb).transpose()?,
            align,
            valign,
            wrap,
        };
        if patch.font.is_none()
            && patch.font_size.is_none()
            && patch.color.is_none()
            && patch.background.is_none()
            && patch.align.is_none()
            && patch.valign.is_none()
            && patch.wrap.is_none()
        {
            return Err("Choose a font, size, colour, alignment or wrapping".into());
        }
        Ok(patch)
    }

    pub(crate) fn apply(&self, s: &CellStyle) -> CellStyle {
        CellStyle {
            font: self.font.clone().unwrap_or_else(|| s.font.clone()),
            font_size: self.font_size.unwrap_or(s.font_size),
            foreground: self.color.unwrap_or(s.foreground),
            background: self.background.unwrap_or(s.background),
            align: self.align.unwrap_or(s.align),
            valign: self.valign.unwrap_or(s.valign),
            wrap: self.wrap.unwrap_or(s.wrap),
            ..s.clone()
        }
    }
}

const TOP: u8 = 1;
const RIGHT: u8 = 2;
const BOTTOM: u8 = 4;
const LEFT: u8 = 8;

pub(crate) fn set_borders(w: &mut Workbook, r: Range, mode: &str) -> Result<Value> {
    if !matches!(mode, "all" | "outline" | "inside" | "none" | "top" | "bottom" | "left" | "right") {
        return Err(format!("Unknown borders {mode}: use all, outline, inside, none, top, bottom, left or right"));
    }
    if cells(r) > 100_000 {
        return Err(TOO_MANY.into());
    }
    within(w, r, |w| {
        let mut changed = false;
        for row in r.top..=r.bottom {
            for col in r.left..=r.right {
                let outer = (if row == r.top { TOP } else { 0 })
                    | (if row == r.bottom { BOTTOM } else { 0 })
                    | (if col == r.left { LEFT } else { 0 })
                    | (if col == r.right { RIGHT } else { 0 });
                let old = w.style(row, col).map_or(0, |s| s.borders);
                let edges = old & 15;
                let next = match mode {
                    "all" => 15,
                    "none" => 0,
                    "outline" => outer,
                    "inside" => edges | (15 & !outer),
                    "top" => edges | (outer & TOP),
                    "bottom" => edges | (outer & BOTTOM),
                    "left" => edges | (outer & LEFT),
                    _ => edges | (outer & RIGHT),
                };
                if next != edges {
                    let cell = Range { top: row, left: col, bottom: row, right: col };
                    let bits = (old & !15) | next;
                    changed |= w.update_style(cell, |s| CellStyle { borders: bits, ..s.clone() }).map_err(failed)?;
                }
            }
        }
        Ok(json!({ "changed": changed }))
    })
}

pub(crate) fn unmerge(w: &mut Workbook, r: Range) -> Result<Value> {
    let overlapping: Vec<Range> = w
        .merges()
        .iter()
        .copied()
        .filter(|m| m.top <= r.bottom && r.top <= m.bottom && m.left <= r.right && r.left <= m.right)
        .collect();
    for m in &overlapping {
        w.unmerge(*m).map_err(failed)?;
    }
    Ok(json!({ "unmerged": overlapping.iter().map(|m| range_text(*m)).collect::<Vec<_>>() }))
}

fn grow(w: &mut Workbook, rows: usize, cols: usize, edit: impl FnOnce(&mut Workbook) -> Result<Value>) -> Result<Value> {
    let range = Range { top: 0, left: 0, bottom: rows.max(1) - 1, right: cols.max(1) - 1 };
    within(w, range, edit)
}

pub(crate) fn set_widths(w: &mut Workbook, column: usize, count: usize, width: u16) -> Result<Value> {
    if count == 0 || column.checked_add(count).is_none_or(|end| end > MAX_COLS) {
        return Err("Choose columns on the sheet".into());
    }
    if !(2..=1785).contains(&width) {
        return Err("Column widths are 2 to 1,785 pixels".into());
    }
    grow(w, 1, column + count, |w| {
        let mut changed = false;
        for col in column..column + count {
            changed |= w.set_column_width(col, width).map_err(failed)?;
        }
        Ok(json!({ "changed": changed }))
    })
}

pub(crate) fn set_heights(w: &mut Workbook, row: usize, count: usize, height: u16) -> Result<Value> {
    if count == 0 || count > 100_000 || row.checked_add(count).is_none_or(|end| end > MAX_ROWS) {
        return Err("Choose rows on the sheet".into());
    }
    if !(2..=545).contains(&height) {
        return Err("Row heights are 2 to 545 pixels".into());
    }
    grow(w, row + count, 1, |w| {
        let mut changed = false;
        for r in row..row + count {
            changed |= w.set_row_height(r, height).map_err(failed)?;
        }
        Ok(json!({ "changed": changed }))
    })
}

pub(crate) fn set_freeze(w: &mut Workbook, rows: usize, columns: usize) -> Result<Value> {
    if rows >= 1000 || columns >= 100 {
        return Err("Freeze at most 999 rows and 99 columns".into());
    }
    grow(w, rows + 1, columns + 1, |w| {
        let mut view = w.sheet_view().clone();
        view.frozen_rows = rows;
        view.frozen_columns = columns;
        w.set_sheet_view(view).map(|changed| json!({ "changed": changed })).map_err(|e| match e {
            xls42_core::Error::Invalid(_) => "Frozen panes cannot split merged cells".into(),
            e => failed(e),
        })
    })
}

pub(crate) fn hide(w: &mut Workbook, rows: bool, at: usize, count: usize, hidden: bool) -> Result<Value> {
    let limit = if rows { MAX_ROWS } else { MAX_COLS };
    if count == 0 || at.checked_add(count).is_none_or(|end| end > limit) {
        return Err(if rows { "Choose rows on the sheet" } else { "Choose columns on the sheet" }.into());
    }
    let edit = |w: &mut Workbook| {
        let mut view = w.sheet_view().clone();
        let set = if rows { &mut view.hidden_rows } else { &mut view.hidden_columns };
        for i in at..at + count {
            if hidden {
                set.insert(i);
            } else {
                set.remove(&i);
            }
        }
        w.set_sheet_view(view).map(|changed| json!({ "changed": changed })).map_err(|e| match e {
            xls42_core::Error::Invalid(_) if hidden => "At least one row and column stays visible; merged cells cannot be partly hidden".into(),
            e => failed(e),
        })
    };
    if hidden {
        if rows { grow(w, at + count, 1, edit) } else { grow(w, 1, at + count, edit) }
    } else {
        edit(w)
    }
}

// MARK: - AutoFill

/// Days since 1970-01-01 of an ISO date "YYYY-MM-DD", and back.
fn days(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let y: i64 = text[0..4].parse().ok()?;
    let m: i64 = text[5..7].parse().ok()?;
    let d: i64 = text[8..10].parse().ok()?;
    if !(1..=12).contains(&m) || d < 1 || d > month_days(y, m) {
        return None;
    }
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

fn month_days(y: i64, m: i64) -> i64 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn date(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// "Item 7" → ("Item ", 7, 1 digit).
fn numbered(text: &str) -> Option<(&str, i64, usize)> {
    let digits = text.bytes().rev().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits == text.len() || digits > 15 {
        return None;
    }
    let (prefix, n) = text.split_at(text.len() - digits);
    Some((prefix, n.parse().ok()?, digits))
}

fn number_text(n: f64) -> String {
    let rounded = (n * 1e10).round() / 1e10;
    if rounded.fract() == 0.0 && rounded.abs() < 1e15 {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded}")
    }
}

/// The values a series lane continues with, or None when the lane repeats (formulas, plain text, single numbers).
fn series(values: &[String], count: usize, backwards: bool) -> Option<Vec<String>> {
    if values.is_empty() || values.iter().any(|v| v.starts_with('=') || v.is_empty()) {
        return None;
    }
    let n = values.len() as f64;
    let at = |k: usize| if backwards { -(k as f64) - 1.0 } else { n + k as f64 };
    if let Some(numbers) = values.iter().map(|v| v.trim().parse::<f64>().ok().filter(|x| x.is_finite())).collect::<Option<Vec<_>>>() {
        if numbers.len() < 2 {
            return None;
        }
        let step = (numbers[numbers.len() - 1] - numbers[0]) / (n - 1.0);
        return Some((0..count).map(|k| number_text(numbers[0] + step * at(k))).collect());
    }
    if let Some(dates) = values.iter().map(|v| days(v.trim())).collect::<Option<Vec<_>>>() {
        let step = if dates.len() < 2 { 1.0 } else { (dates[dates.len() - 1] - dates[0]) as f64 / (n - 1.0) };
        return Some((0..count).map(|k| date(dates[0] + (step * at(k)).round() as i64)).collect());
    }
    let parts: Vec<_> = values.iter().map(|v| numbered(v)).collect::<Option<Vec<_>>>()?;
    if parts.iter().any(|(prefix, _, _)| *prefix != parts[0].0) {
        return None;
    }
    let step = if parts.len() < 2 { 1.0 } else { (parts[parts.len() - 1].1 - parts[0].1) as f64 / (n - 1.0) };
    let width = parts[0].2;
    Some(
        (0..count)
            .map(|k| {
                let value = (parts[0].1 as f64 + step * at(k)).round() as i64;
                if value < 0 {
                    format!("{}{value}", parts[0].0)
                } else {
                    format!("{}{value:0width$}", parts[0].0)
                }
            })
            .collect(),
    )
}

pub(crate) fn autofill(w: &mut Workbook, source: Range, destination: Range) -> Result<Value> {
    let contains = destination.top <= source.top
        && destination.left <= source.left
        && destination.bottom >= source.bottom
        && destination.right >= source.right;
    if !contains || destination == source {
        return Err("The destination extends the source down, up, right or left".into());
    }
    let vertical = destination.left == source.left && destination.right == source.right;
    let horizontal = destination.top == source.top && destination.bottom == source.bottom;
    let both_v = vertical && destination.top < source.top && destination.bottom > source.bottom;
    let both_h = horizontal && destination.left < source.left && destination.right > source.right;
    if (!vertical && !horizontal) || both_v || both_h {
        return Err("Fill in one direction at a time".into());
    }
    if cells(destination) > 100_000 {
        return Err(TOO_MANY.into());
    }
    let backwards = if vertical { destination.top < source.top } else { destination.left < source.left };
    // The new part only: before the source when filling up or left, after it otherwise.
    let extension = match (vertical, backwards) {
        (true, false) => Range { top: source.bottom + 1, ..destination },
        (true, true) => Range { bottom: source.top - 1, ..destination },
        (false, false) => Range { left: source.right + 1, ..destination },
        (false, true) => Range { right: source.left - 1, ..destination },
    };
    within(w, destination, |w| {
        let lanes: Vec<(Range, Range)> = if vertical {
            (source.left..=source.right)
                .map(|c| (Range { left: c, right: c, ..source }, Range { left: c, right: c, ..extension }))
                .collect()
        } else {
            (source.top..=source.bottom)
                .map(|r| (Range { top: r, bottom: r, ..source }, Range { top: r, bottom: r, ..extension }))
                .collect()
        };
        for (lane, target) in lanes {
            let positions: Vec<(usize, usize)> =
                (lane.top..=lane.bottom).flat_map(|r| (lane.left..=lane.right).map(move |c| (r, c))).collect();
            let values: Vec<String> = positions.iter().map(|&(r, c)| w.cell(r, c).unwrap_or_default().to_owned()).collect();
            let targets: Vec<(usize, usize)> = (target.top..=target.bottom)
                .flat_map(|r| (target.left..=target.right).map(move |c| (r, c)))
                .collect();
            let ordered: Vec<(usize, usize)> = if backwards { targets.iter().rev().copied().collect() } else { targets.clone() };
            match series(&values, ordered.len(), backwards) {
                Some(next) => {
                    let styles: Vec<CellStyle> = positions.iter().map(|&(r, c)| w.style(r, c).cloned().unwrap_or_default()).collect();
                    for (k, (&(r, c), text)) in ordered.iter().zip(next).enumerate() {
                        w.set_cell(r, c, text).map_err(failed)?;
                        let style = if backwards {
                            styles[styles.len() - 1 - (k % styles.len())].clone()
                        } else {
                            styles[k % styles.len()].clone()
                        };
                        let cell = Range { top: r, left: c, bottom: r, right: c };
                        w.update_style(cell, |_| style.clone()).map_err(failed)?;
                    }
                }
                None => {
                    w.fill_range(lane, target).map_err(failed)?;
                }
            }
        }
        Ok(json!({ "range": range_text(destination) }))
    })
}

// MARK: - Replace All

pub(crate) fn replace_all(
    w: &mut Workbook,
    find: &str,
    replace: &str,
    match_case: bool,
    whole_cell: bool,
    formulas: bool,
    workbook: bool,
) -> Result<Value> {
    if find.is_empty() {
        return Err("Give text to find".into());
    }
    let active = w.active_sheet();
    let sheets: Vec<_> = if workbook { w.sheets().into_iter().map(|(id, _)| id).collect() } else { vec![active] };
    let lower = find.to_lowercase();
    let mut changes = Vec::new();
    for (sheet, row, col, input) in w.cell_inputs() {
        if !sheets.contains(&sheet) || input.is_empty() || (!formulas && input.starts_with('=')) {
            continue;
        }
        let next = if whole_cell {
            let same = if match_case { input == find } else { input.to_lowercase() == lower };
            same.then(|| replace.to_owned())
        } else if match_case {
            input.contains(find).then(|| input.replace(find, replace))
        } else {
            replace_folded(input, find, replace)
        };
        if let Some(next) = next.filter(|n| n != input) {
            changes.push((sheet, row, col, next));
        }
    }
    if changes.len() > 100_000 {
        return Err(TOO_MANY.into());
    }
    let count = changes.len();
    for (sheet, row, col, text) in changes {
        if w.active_sheet() != sheet {
            w.select_sheet(sheet).map_err(failed)?;
        }
        w.set_cell(row, col, text).map_err(failed)?;
    }
    if w.active_sheet() != active {
        w.select_sheet(active).map_err(failed)?;
    }
    Ok(json!({ "replaced": count }))
}

/// Case-insensitive replacement of every occurrence, keeping the rest of the text as it was.
fn replace_folded(text: &str, find: &str, replace: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let needle: Vec<char> = find.chars().flat_map(char::to_lowercase).collect();
    let mut out = String::new();
    let mut i = 0;
    let mut found = false;
    while i < chars.len() {
        let mut j = i;
        let mut k = 0;
        while k < needle.len() && j < chars.len() {
            let folded: Vec<char> = chars[j].to_lowercase().collect();
            if needle[k..].starts_with(&folded) {
                k += folded.len();
                j += 1;
            } else {
                break;
            }
        }
        if k == needle.len() && j > i {
            out.push_str(replace);
            i = j;
            found = true;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    found.then_some(out)
}

// MARK: - Filters and conditional formats

pub(crate) fn set_filter(w: &mut Workbook, range: Range, column: usize, contains: &str) -> Result<Value> {
    if column < range.left || column > range.right {
        return Err("The filter column lies outside the range".into());
    }
    if range.bottom == range.top {
        return Err("Filter a header row and the rows below it".into());
    }
    if contains.chars().count() > 255 {
        return Err("Filter text is at most 255 characters".into());
    }
    let range = Range { bottom: range.bottom.min(w.rows().saturating_sub(1)), right: range.right.min(w.cols().saturating_sub(1)), ..range };
    let filter = SheetFilter { range, column, contains: contains.to_owned() };
    w.set_filter(Some(filter)).map(|changed| json!({ "changed": changed, "range": range_text(range) })).map_err(failed)
}

pub(crate) fn add_conditional_format(
    w: &mut Workbook,
    range: Range,
    rule: &str,
    value: &str,
    color: Option<&str>,
    background: Option<&str>,
    bold: bool,
) -> Result<Value> {
    let number = || value.trim().replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite()).ok_or("Give a number for this rule");
    let condition = match rule {
        "greater" => Condition::GreaterThan(number()?),
        "less" => Condition::LessThan(number()?),
        "equal" => Condition::EqualTo(number()?),
        "contains" if !value.is_empty() => Condition::TextContains(value.to_owned()),
        "contains" => return Err("Give text for this rule".into()),
        other => return Err(format!("Unknown rule {other}: use greater, less, equal or contains")),
    };
    let foreground = color.map(rgb).transpose()?.flatten();
    let background = background.map(rgb).transpose()?.flatten();
    if foreground.is_none() && background.is_none() && !bold {
        return Err("Choose a text colour, fill or bold for the highlight".into());
    }
    within(w, range, |w| {
        w.add_conditional_format(ConditionalFormat { range, condition, foreground, background, bold })
            .map(|changed| json!({ "changed": changed }))
            .map_err(failed)
    })
}

pub(crate) fn clear_conditional_formats(w: &mut Workbook, range: Range) -> Result<Value> {
    let overlapping: Vec<Range> = w
        .conditional_formats()
        .iter()
        .map(|f| f.range)
        .filter(|m| m.top <= range.bottom && range.top <= m.bottom && m.left <= range.right && range.left <= m.right)
        .collect();
    let mut changed = false;
    for r in overlapping {
        changed |= w.remove_conditional_formats(r).map_err(failed)?;
    }
    Ok(json!({ "changed": changed }))
}

pub(crate) fn rule_json(f: &ConditionalFormat) -> Value {
    let (rule, value) = match &f.condition {
        Condition::GreaterThan(n) => ("greater", number_text(*n)),
        Condition::LessThan(n) => ("less", number_text(*n)),
        Condition::EqualTo(n) => ("equal", number_text(*n)),
        Condition::TextContains(t) => ("contains", t.clone()),
    };
    let hex = |c: Option<u32>| c.map(|c| format!("#{c:06X}"));
    json!({ "range": range_text(f.range), "rule": rule, "value": value, "color": hex(f.foreground), "background": hex(f.background), "bold": f.bold })
}

// MARK: - Charts

fn chart_kind(kind: &str) -> Result<ChartKind> {
    match kind {
        "bar" | "column" => Ok(ChartKind::Bar),
        "line" => Ok(ChartKind::Line),
        "pie" => Ok(ChartKind::Pie),
        "scatter" => Ok(ChartKind::Scatter),
        other => Err(format!("Unknown chart type {other}: use bar, line, pie or scatter")),
    }
}

pub(crate) fn chart_kind_name(kind: ChartKind) -> &'static str {
    match kind {
        ChartKind::Bar => "bar",
        ChartKind::Line => "line",
        ChartKind::Pie => "pie",
        ChartKind::Scatter => "scatter",
    }
}

/// Series of a data range: a first column of text (or any first column of a scatter chart) gives the categories,
/// a first row of text the names.
fn chart_series(w: &Workbook, kind: ChartKind, range: Range) -> Result<Vec<ChartSeries>> {
    let shown = w.display_cells();
    let text = |r: usize, c: usize| shown.get(&(r, c)).map(String::as_str).unwrap_or("");
    let numeric = |t: &str| t.trim().replace([',', ' ', '%'], "").parse::<f64>().is_ok();
    let header = (range.left..=range.right).any(|c| !text(range.top, c).is_empty() && !numeric(text(range.top, c)))
        && range.bottom > range.top;
    let top = if header { range.top + 1 } else { range.top };
    let labels = range.right > range.left
        && (kind == ChartKind::Scatter || (top..=range.bottom).any(|r| !text(r, range.left).is_empty() && !numeric(text(r, range.left))));
    let first = if labels { range.left + 1 } else { range.left };
    if first > range.right {
        return Err("Select a column of numbers to chart".into());
    }
    if !(first..=range.right).any(|c| (top..=range.bottom).any(|r| numeric(text(r, c)))) {
        return Err("Select a column of numbers to chart".into());
    }
    let sheet = w.active_sheet();
    let categories = labels.then_some(Range { top, bottom: range.bottom, left: range.left, right: range.left });
    let columns = if kind == ChartKind::Pie { first..=first } else { first..=range.right };
    Ok(columns
        .map(|c| ChartSeries {
            name: if header { text(range.top, c).to_owned() } else { format!("Series {}", c - first + 1) },
            sheet,
            values: Range { top, bottom: range.bottom, left: c, right: c },
            categories,
        })
        .collect())
}

pub(crate) fn add_chart(w: &mut Workbook, kind: &str, range: Range, title: &str, anchor: Option<(usize, usize)>) -> Result<Value> {
    let kind = chart_kind(kind)?;
    let (anchor_row, anchor_col) = anchor.unwrap_or((range.top, (range.right + 2).min(MAX_COLS - 1)));
    let series = chart_series(w, kind, range)?;
    let chart = Chart { id: 0, title: title.to_owned(), kind, series, anchor_row, anchor_col };
    let area = Range { top: 0, left: 0, bottom: anchor_row.max(range.bottom), right: anchor_col.max(range.right) };
    within(w, area, |w| {
        let id = w.add_chart(chart).map_err(|e| match e {
            xls42_core::Error::Invalid(_) => "This range cannot be charted: use one column of numbers per series (at most 32, 1,000 rows; a pie takes one series of up to 128)".into(),
            e => failed(e),
        })?;
        Ok(json!({ "id": id, "anchor": a1(anchor_row, anchor_col) }))
    })
}

pub(crate) fn update_chart(
    w: &mut Workbook,
    id: u64,
    kind: Option<&str>,
    title: Option<&str>,
    anchor: Option<(usize, usize)>,
    range: Option<Range>,
) -> Result<Value> {
    let mut chart = w.charts().iter().find(|c| c.id == id).cloned().ok_or_else(|| format!("No chart {id} on this sheet"))?;
    if let Some(kind) = kind {
        chart.kind = chart_kind(kind)?;
    }
    if let Some(title) = title {
        chart.title = title.to_owned();
    }
    if let Some((r, c)) = anchor {
        chart.anchor_row = r;
        chart.anchor_col = c;
    }
    if let Some(range) = range {
        chart.series = chart_series(w, chart.kind, range)?;
    } else if kind.is_some() {
        // A pie keeps one series; other types keep what they had.
        if chart.kind == ChartKind::Pie {
            chart.series.truncate(1);
        }
        if chart.kind == ChartKind::Scatter && chart.series.iter().any(|s| s.categories.is_none()) {
            return Err("A scatter chart needs a first column of X values: choose its data range again".into());
        }
    }
    let area = Range { top: 0, left: 0, bottom: chart.anchor_row, right: chart.anchor_col };
    within(w, area, |w| {
        w.update_chart(chart).map(|changed| json!({ "changed": changed })).map_err(|e| match e {
            xls42_core::Error::Invalid(_) => "This chart cannot use that data or type".into(),
            e => failed(e),
        })
    })
}

/// Charts of the active sheet with their computed points, for drawing.
pub(crate) fn charts_json(w: &Workbook) -> Vec<Value> {
    w.charts()
        .iter()
        .map(|chart| {
            let data = w.chart_data(chart.id).ok();
            let range = chart.series.first().map(|s| {
                let left = s.categories.map_or(s.values.left, |c| c.left.min(s.values.left));
                let right = chart.series.iter().map(|s| s.values.right).max().unwrap_or(s.values.right);
                let named = !s.name.starts_with("Series ") && s.values.top > 0;
                let top = if named { s.values.top - 1 } else { s.values.top };
                range_text(Range { top, left, bottom: s.values.bottom, right })
            });
            json!({
                "id": chart.id,
                "title": chart.title,
                "kind": chart_kind_name(chart.kind),
                "anchor": [chart.anchor_row, chart.anchor_col],
                "range": range,
                "series": data.map(|d| d.series.into_iter().map(|(name, points)| json!({
                    "name": name,
                    "points": points.into_iter().map(|(label, value)| json!([label, value])).collect::<Vec<_>>(),
                })).collect::<Vec<_>>()).unwrap_or_default(),
            })
        })
        .collect()
}
