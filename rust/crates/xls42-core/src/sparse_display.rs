//! Calculated/formatted text only for occupied cells and spills; empty worksheet area allocates no strings.
use super::*;
impl Workbook {
    fn can_use_external_values(&self) -> bool {
        self.external_baseline.as_ref().is_some_and(|base| {
            base.sheets.len() == self.history.current().sheets.len()
                && base
                    .sheets
                    .iter()
                    .zip(&self.history.current().sheets)
                    .all(|(a, b)| {
                        if a == b {
                            return true;
                        }
                        let mut a = a.clone();
                        a.solver = b.solver.clone();
                        a == *b
                    })
        })
    }
    /// Stored editor inputs in all sheets; implicit blank coordinates require no validation or allocation.
    pub fn cell_inputs(&self)->impl Iterator<Item=(SheetId,usize,usize,&str)>+'_ {
        self.history.current().sheets.iter().flat_map(|sheet|sheet.cells.iter().map(move|(&(r,c),cell)|(sheet.id,r,c,cell.text.raw())))
    }
    /// Includes stored blank cells with formatting, skips unallocated coordinates.
    pub fn active_inputs(&self) -> impl Iterator<Item = (usize, usize, &str)> + '_ {
        self.history.current().sheet().cells.iter().map(|(&(r, c), cell)| (r, c, cell.text.raw()))
    }
    pub fn display_cells(&self) -> BTreeMap<(usize, usize), String> {
        let calculation = formula::calculation_at(self, chrono::Local::now().naive_local());
        self.display_cells_with(&calculation)
    }
    /// Calculate cross-window references as usual. Skip allocating display strings for
    /// off-screen raw cells when filters or spilled formula results don't need them.
    pub fn display_window(&self, rows: usize, cols: usize) -> BTreeMap<(usize, usize), String> {
        let calculation = formula::calculation_at(self, chrono::Local::now().naive_local());
        let view = self.sheet_view();
        if self.sheet_filter().is_some() || !view.hidden_rows.is_empty() || !view.hidden_columns.is_empty()
            || calculation.values.keys().any(|&(r, c)| r >= rows || c >= cols)
        {
            return self.display_cells_with(&calculation);
        }
        // The snapshot also visits raw inputs to flag truncation.
        self.formatted_window(&calculation, rows, cols)
    }

    pub fn calculated_cells(&self) -> BTreeMap<(usize, usize), String> {
        let calculation = formula::calculation_at(self, chrono::Local::now().naive_local());
        self.calculated_cells_with(&calculation)
    }
    /// Sum, number count and nonempty count of visible cells in the physical selection.
    pub fn visible_selection_summary(&self, range: Range) -> Option<(f64, usize, usize)> {
        if range.top > range.bottom || range.left > range.right
            || (range.top == range.bottom && range.left == range.right) {
            return None;
        }
        let calculation = formula::calculation_at(self, chrono::Local::now().naive_local());
        let cells = self.calculated_cells_with(&calculation);
        let view = self.sheet_view();
        let filtered = self.sheet_filter().map(|_| {
            self.hidden_rows_from_cells(&self.display_cells_with(&calculation))
        });
        let hidden_rows = filtered.as_ref().unwrap_or(&view.hidden_rows);
        let (mut sum, mut numbers, mut filled) = (0.0, 0, 0);
        for (&(row, col), text) in cells.range((range.top, 0)..=(range.bottom, usize::MAX)) {
            if col < range.left || col > range.right || hidden_rows.contains(&row)
                || view.hidden_columns.contains(&col) || text.trim().is_empty() {
                continue;
            }
            filled += 1;
            let number = match calculation.values.get(&(row, col)) {
                Some(formula::Value::Number(n)) => Some(*n),
                Some(_) => None,
                None => match self.content(row, col) {
                    Some(CellContent::Number(value)) => value.raw().trim().parse().ok(),
                    Some(CellContent::Date(value)) => display::workbook_parse_serial(self, value.raw())
                        .or_else(|| value.raw().parse().ok()),
                    _ => None,
                },
            };
            if let Some(n) = number.filter(|n| n.is_finite()) {
                sum += n;
                numbers += 1;
            }
        }
        (numbers >= 2 && sum.is_finite()).then_some((sum, numbers, filled))
    }
    pub(super) fn calculated_cells_with(
        &self,
        calculation: &formula::Calculation,
    ) -> BTreeMap<(usize, usize), String> {
        self.calculated_window(calculation, usize::MAX, usize::MAX)
    }

    fn calculated_window(
        &self,
        calculation: &formula::Calculation,
        rows: usize,
        cols: usize,
    ) -> BTreeMap<(usize, usize), String> {
        let mut cells: BTreeMap<_, _> = self
            .history
            .current()
            .sheet()
            .cells
            .iter()
            .filter_map(|(&cell, value)| {
                if cell.0 >= rows || cell.1 >= cols { return None; }
                let text = match &value.text {
                    CellContent::Boolean(v) => {
                        if v.raw().eq_ignore_ascii_case("true") {
                            "TRUE".into()
                        } else {
                            "FALSE".into()
                        }
                    }
                    _ => value.text.raw().to_owned(),
                };
                (!text.is_empty()).then_some((cell, text))
            })
            .collect();
        for (&cell, value) in &calculation.values {
            let text = value.clone().display();
            if text.is_empty() {
                cells.remove(&cell);
            } else {
                cells.insert(cell, text);
            }
        }
        if self.can_use_external_values() {
            for (&(sheet, row, col), value) in &self.external_cache {
                if sheet == self.active_sheet()
                    && row < self.rows()
                    && col < self.cols()
                    && cells.get(&(row, col)).is_some_and(|s| s == "#ERROR!")
                {
                    cells.insert((row, col), value.clone());
                }
            }
        }
        cells
    }
    pub(super) fn display_cells_with(
        &self,
        calculation: &formula::Calculation,
    ) -> BTreeMap<(usize, usize), String> {
        self.formatted_window(calculation, usize::MAX, usize::MAX)
    }

    fn formatted_window(
        &self,
        calculation: &formula::Calculation,
        rows: usize,
        cols: usize,
    ) -> BTreeMap<(usize, usize), String> {
        let mut cells = self.calculated_window(calculation, rows, cols);
        for (&(r, c), text) in &mut cells {
            display::format_cell(
                self,
                self.active_sheet(),
                r,
                c,
                calculation.values.get(&(r, c)),
                text,
            );
        }
        cells.retain(|_, text| !text.is_empty());
        cells
    }
    /// Hidden physical rows, including the rows excluded by the current filter.
    pub fn hidden_rows_from_cells(&self, cells: &BTreeMap<(usize, usize), String>) -> std::collections::BTreeSet<usize> {
        let sheet = self.history.current().sheet();
        let mut hidden = sheet.view.hidden_rows.clone();
        if let Some(filter) = &sheet.filter {
            let needle = filter.contains.to_lowercase();
            for r in filter.range.top + 1..=filter.range.bottom {
                if !cells.get(&(r, filter.column)).map_or("", String::as_str).to_lowercase().contains(&needle) {
                    hidden.insert(r);
                }
            }
        }
        hidden
    }

    pub fn visible_rows_from_cells(&self, cells: &BTreeMap<(usize, usize), String>) -> Vec<usize> {
        let hidden = self.hidden_rows_from_cells(cells);
        (0..self.rows()).filter(|r| !hidden.contains(r)).collect()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visible_summary_uses_typed_values_across_the_entire_selection() {
        let mut book = Workbook::new(10_003, 510).unwrap();
        for (row, col, value) in [
            (0, 0, "1.125"), (0, 1, "=\"007\""), (1, 0, "=SEQUENCE(1,2,2,1)"),
            (1, 7, "500"), (2, 0, "300"), (10_002, 509, "5"),
        ] {
            book.set_cell(row, col, value.into()).unwrap();
        }
        let mut view = book.sheet_view().clone();
        view.hidden_rows.insert(2);
        view.hidden_columns.insert(7);
        book.set_sheet_view(view).unwrap();
        let range = Range { top: 0, left: 0, bottom: 10_002, right: 509 };
        assert_eq!(book.visible_selection_summary(range), Some((11.125, 4, 5)));
    }

    #[test]
    fn sparse_projection_has_precise_formats_spills_booleans_errors_and_empty_area() {
        let mut b = Workbook::new(1000, 100).unwrap();
        for (r, c, v) in [
            (0, 0, "1.2345678901234567"),
            (1, 0, "TRUE"),
            (2, 0, "=SEQUENCE(2,2,7,1)"),
            (4, 0, "=1/0"),
            (5, 0, "=\"\""),
            (999, 99, "LAST"),
        ] {
            b.set_cell(r, c, v.into()).unwrap();
        }
        let cells = b.display_cells();
        assert_eq!(cells.len(), 8);
        assert_eq!(cells[&(0, 0)], "1.2345678901");
        assert_eq!(cells[&(1, 0)], "TRUE");
        assert_eq!(cells[&(2, 0)], "7");
        assert_eq!(cells[&(2, 1)], "8");
        assert_eq!(cells[&(3, 0)], "9");
        assert_eq!(cells[&(3, 1)], "10");
        assert_eq!(cells[&(4, 0)], "#DIV/0!");
        assert_eq!(cells[&(999, 99)], "LAST");
        assert!(!cells.contains_key(&(5, 0)));
        b.set_filter(Some(SheetFilter {
            range: Range {
                top: 0,
                left: 0,
                bottom: 999,
                right: 99,
            },
            column: 0,
            contains: "9".into(),
        }))
        .unwrap();
        let rows = b.visible_rows_from_cells(&cells);
        assert!(rows.contains(&0) && rows.contains(&3) && !rows.contains(&4));
    }
}
