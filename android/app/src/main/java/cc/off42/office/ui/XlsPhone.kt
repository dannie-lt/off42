package cc.off42.office.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import cc.off42.mobile.Workbook
import cc.off42.office.OpenedFile
import cc.off42.office.Off42ViewModel
import cc.off42.office.R
import cc.off42.office.autoSumFormula
import cc.off42.office.cellPosition
import cc.off42.office.columnName
import cc.off42.office.ui.theme.LocalKit

/** One edit42 workbook command on [sheet] of [file] as one Undo step (JSON built here, values quoted). */
private fun Off42ViewModel.xls(file: OpenedFile, sheet: Int, command: String, fields: String) =
    sheetCommand(file.id, """{"command":"$command","sheet":$sheet$fields}""")

private fun quote(text: String) = "\"" + text.replace("\\", "\\\\").replace("\"", "\\\"") + "\""

/**
 * XLS42 on a phone (mobile v3 XlsGrid, XlsRow, XlsFormat, XlsFilter, XlsChart, XlsSheetMenu): the tool strip under
 * the grid, the status line (average and sum of a range) and the sheet chips. Every operation is an edit42 workbook
 * command (one Undo step).
 */
@Composable
fun XlsPhoneTools(viewModel: Off42ViewModel, file: OpenedFile, workbook: Workbook, current: Int, cell: String, range: CellRange?,
                  grid: List<Array<String>>, openFormat: () -> Unit, clearRange: () -> Unit) {
    val kit = LocalKit.current
    val sheet = workbook.sheets.getOrNull(current) ?: return
    val editable = !workbook.readOnly
    val position = cellPosition(cell)
    val row = (range?.top ?: position?.first ?: 0)
    val col = (range?.left ?: position?.second ?: 0)
    val target = range?.address ?: cell
    var tool by rememberSaveable(file.id) { mutableStateOf<String?>(null) }
    val sum = if (position != null) autoSumFormula(sheet.cells, position.first, position.second) else null

    if (editable) KitToolStrip(tag = "xls-tools") {
        KitToolGroup {
            KitTool("textFormat", stringResource(R.string.cell_format), "inspector", onClick = openFormat)
            KitTool("plus", stringResource(R.string.xls_insert), "xls-insert") { tool = "insert" }
        }
        KitToolGroup {
            KitTool("sum", stringResource(R.string.sheet_autosum), "autosum", enabled = sum != null) { if (sum != null) viewModel.setCell(file, current, cell, sum) }
        }
        KitToolGroup {
            KitTool("sortAsc", stringResource(R.string.xls_sort), "xls-sort") { tool = "sort" }
            KitTool("filter", stringResource(R.string.xls_filter), "xls-filter") { tool = "filter" }
            KitTool("table", stringResource(R.string.xls_freeze), "xls-freeze") { tool = "freeze" }
        }
        KitToolGroup { KitTool("chart", stringResource(R.string.xls_chart), "xls-chart") { tool = "chart" } }
    }
    // The status line: average, sum and count of a range (with Clear), or the cell's value.
    Row(Modifier.fillMaxWidth().background(kit.bar).heightIn(min = 40.dp).padding(horizontal = 16.dp).testTag("range-strip-line"),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp, Alignment.End)) {
        if (range != null) {
            val numbers = remember(range, grid) { rangeNumbers(range, grid) }
            Box(Modifier.testTag("range-strip"))
            if (editable) Text(stringResource(R.string.range_clear), Modifier.weight(1f).clip(RoundedCornerShape(8.dp))
                .clickable(onClick = clearRange).padding(vertical = 8.dp).testTag("range-clear"),
                color = kit.accentText, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
            else Spacer(Modifier.weight(1f))
            if (numbers.isNotEmpty()) {
                Text(stringResource(R.string.range_average, plainNumber(numbers.average())), Modifier.testTag("range-average"), color = kit.sub, fontSize = 13.sp)
                Text(stringResource(R.string.range_sum, plainNumber(numbers.sum())), Modifier.testTag("range-sum"), color = kit.text, fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold)
            }
            Text(stringResource(R.string.range_count, numbers.size), Modifier.testTag("range-count"), color = kit.sub, fontSize = 13.sp)
        } else {
            val value = position?.let { (r, c) -> grid.getOrNull(r)?.getOrNull(c) }.orEmpty()
            Text(listOf(sheet.name, cell, value).filter { it.isNotEmpty() }.joinToString(" · "), color = kit.sub, fontSize = 13.sp, maxLines = 1)
        }
    }

    when (tool) {
        "insert" -> KitSheet(stringResource(R.string.xls_insert), "xls-insert-sheet", { tool = null }) {
            fun run(command: String, fields: String) { tool = null; viewModel.xls(file, current, command, fields) }
            KitSheetRow("insertRow", stringResource(R.string.row_above), "insert-row-above") { run("insert_rows", ""","row":${row + 1},"count":1""") }
            KitSheetRow("insertRow", stringResource(R.string.row_below), "insert-row-below") { run("insert_rows", ""","row":${row + 2},"count":1""") }
            KitSheetRow("insertColumn", stringResource(R.string.column_left), "insert-column-left") { run("insert_columns", ""","column":"${columnName(col)}","count":1""") }
            KitSheetRow("insertColumn", stringResource(R.string.column_right), "insert-column-right") { run("insert_columns", ""","column":"${columnName(col + 1)}","count":1""") }
            HorizontalDivider(color = kit.line)
            KitSheetRow("deleteRow", stringResource(R.string.delete_row), "delete-row", danger = true) { run("delete_rows", ""","row":${row + 1},"count":${(range?.let { it.bottom - it.top } ?: 0) + 1}""") }
            KitSheetRow("deleteColumn", stringResource(R.string.delete_column), "delete-column", danger = true) {
                run("delete_columns", ""","column":"${columnName(col)}","count":${(range?.let { it.right - it.left } ?: 0) + 1}""")
            }
        }
        "sort" -> {
            // The block of filled cells around the selection (or the selected range) is sorted by the selected column.
            val block = range ?: usedBlock(grid)
            var header by rememberSaveable { mutableStateOf(true) }
            KitSheet(stringResource(R.string.xls_sort), "xls-sort-sheet", { tool = null }) {
                KitLabel(stringResource(R.string.sort_by_column, columnName(col)) + " · " + block.address)
                Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(stringResource(R.string.sort_header), Modifier.weight(1f), color = kit.text, fontSize = 15.sp)
                    KitSwitch(header, "sort-header") { header = it }
                }
                fun sort(descending: Boolean) {
                    tool = null
                    viewModel.xls(file, current, "sort_range", ""","range":"${block.address}","by_column":"${columnName(col)}","descending":$descending,"has_header":$header""")
                }
                KitSheetRow("sortAsc", stringResource(R.string.sort_az), "sort-ascending") { sort(false) }
                KitSheetRow("sortDesc", stringResource(R.string.sort_za), "sort-descending") { sort(true) }
            }
        }
        "filter" -> {
            var text by rememberSaveable { mutableStateOf("") }
            val block = range ?: usedBlock(grid)
            KitSheet(stringResource(R.string.xls_filter), "xls-filter-sheet", { tool = null },
                primary = stringResource(R.string.text_apply) to {
                    tool = null
                    viewModel.xls(file, current, "set_filter", ""","range":"${block.address}","column":"${columnName(col)}","contains":${quote(text)}""")
                }, primaryEnabled = text.isNotBlank()) {
                KitLabel(stringResource(R.string.filter_contains, columnName(col)))
                KitField(text, { text = it }, "filter-text", stringResource(R.string.marks_search))
                KitSheetRow("eye", stringResource(R.string.filter_clear), "filter-clear") { tool = null; viewModel.xls(file, current, "clear_filter", "") }
            }
        }
        "freeze" -> KitSheet(stringResource(R.string.xls_freeze), "xls-freeze-sheet", { tool = null }) {
            val here = columnName(col) + (row + 1)
            KitSheetRow("table", stringResource(R.string.freeze_here, here), "freeze-here") {
                tool = null; viewModel.xls(file, current, "set_freeze", ""","rows":$row,"columns":$col""")
            }
            KitSheetRow("close", stringResource(R.string.freeze_none), "freeze-none") { tool = null; viewModel.xls(file, current, "set_freeze", ""","rows":0,"columns":0""") }
        }
        "chart" -> {
            val block = range ?: usedBlock(grid)
            var kind by rememberSaveable { mutableStateOf("bar") }
            var title by rememberSaveable { mutableStateOf("") }
            KitSheet(stringResource(R.string.xls_chart), "xls-chart-sheet", { tool = null },
                primary = stringResource(R.string.chart_add) to {
                    tool = null
                    val anchor = columnName(block.right + 2) + (block.top + 1)
                    viewModel.xls(file, current, "add_chart", ""","kind":"$kind","range":"${block.address}","title":${quote(title)},"anchor":"$anchor"""")
                }) {
                KitLabel(stringResource(R.string.chart_of, block.address))
                KitChipRow {
                    listOf("bar" to R.string.chart_bar, "line" to R.string.chart_line, "pie" to R.string.chart_pie, "scatter" to R.string.chart_scatter)
                        .forEach { (k, label) -> KitChip(stringResource(label), kind == k, "chart-$k") { kind = k } }
                }
                KitLabel(stringResource(R.string.chart_title))
                KitField(title, { title = it }, "chart-title", stringResource(R.string.chart_title))
            }
        }
    }
}

/** The filled block from A1 to the last non-empty row and column (what Sort, Filter and Chart use without a range). */
fun usedBlock(grid: List<Array<String>>): CellRange {
    var bottom = 0
    var right = 0
    grid.forEachIndexed { r, row -> row.forEachIndexed { c, v -> if (v.isNotBlank()) { bottom = maxOf(bottom, r); right = maxOf(right, c) } } }
    return CellRange(0, 0, bottom, right)
}

fun plainNumber(value: Double): String =
    if (value == Math.rint(value) && kotlin.math.abs(value) < 1e15) value.toLong().toString()
    else java.math.BigDecimal(value).round(java.math.MathContext(10)).stripTrailingZeros().toPlainString()

/**
 * The sheets as chips (mobile v3): "+" adds one; a tap switches; a long press opens the sheet menu (XlsSheetMenu):
 * Rename, Duplicate, Move left/right and Delete (confirmed).
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun XlsSheetChips(viewModel: Off42ViewModel, file: OpenedFile, workbook: Workbook, current: Int, select: (Int) -> Unit,
                  add: () -> Unit, rename: (Int) -> Unit, delete: (Int) -> Unit) {
    val kit = LocalKit.current
    val editable = !workbook.readOnly
    var menu by remember { mutableStateOf<Int?>(null) }
    // Worksheets are underline tabs (cross-platform system on Android), "+" first.
    Row(Modifier.fillMaxWidth().background(kit.bar).horizontalScroll(rememberScrollState()).padding(horizontal = 4.dp)
        .testTag("sheet-tabs"), verticalAlignment = Alignment.CenterVertically) {
        if (editable) KitIconButton("plus", stringResource(R.string.new_sheet), "sheet-add", add, size = 44.dp)
        workbook.sheets.forEachIndexed { index, s ->
            val on = index == current
            Box(Modifier.height(44.dp).underline(on, kit.accent)
                .combinedClickable(role = Role.Tab, onClick = { select(index) }, onLongClick = if (editable) { { menu = index } } else null)
                .semantics { selected = on }.testTag("sheet-tab-$index")) {
                Text(s.name, color = if (on) kit.accentText else kit.sub, fontSize = 14.sp, fontWeight = FontWeight.Medium, maxLines = 1,
                    modifier = Modifier.align(Alignment.Center).padding(horizontal = 16.dp))
            }
        }
    }
    menu?.let { index ->
        val name = workbook.sheets.getOrNull(index)?.name.orEmpty()
        KitSheet(name, "sheet-menu", { menu = null }) {
            KitSheetRow("rename", stringResource(R.string.rename_sheet), "sheet-rename") { menu = null; rename(index) }
            KitSheetRow("duplicate", stringResource(R.string.duplicate_sheet), "sheet-duplicate") {
                menu = null
                val names = workbook.sheets.map { it.name }.toSet()
                val copy = generateSequence(2) { it + 1 }.map { "$name ($it)" }.first { it !in names }
                viewModel.xls(file, index, "duplicate_sheet", ""","name":${quote(copy)}""")
            }
            if (index > 0) KitSheetRow("moveLeft", stringResource(R.string.move_left), "sheet-move-left") {
                menu = null; viewModel.xls(file, index, "reorder_sheet", ""","index":${index - 1}"""); select(index - 1)
            }
            if (index < workbook.sheets.lastIndex) KitSheetRow("moveRight", stringResource(R.string.move_right), "sheet-move-right") {
                menu = null; viewModel.xls(file, index, "reorder_sheet", ""","index":${index + 1}"""); select(index + 1)
            }
            KitSheetRow("trash", stringResource(R.string.delete_sheet), "sheet-delete", danger = true, enabled = workbook.sheets.size > 1) {
                menu = null; delete(index)
            }
        }
    }
}
