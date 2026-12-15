package cc.off42.office.ui

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.material3.Text
import cc.off42.mobile.LabelOutput
import cc.off42.mobile.LabelPrinter
import cc.off42.mobile.LabelStock
import cc.off42.mobile.LabelTable
import cc.off42.office.Off42ViewModel
import cc.off42.office.R
import cc.off42.office.engine
import cc.off42.office.ui.theme.LocalKit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Linear codes that need a wide code field (the quick sheet layout gives a code 43 % of the label width). */
internal val WideCodeFormats = setOf("ean13", "upca", "code39")

/**
 * An A4 sheet drawn from the label template ([labelTemplate]: the code field spans the label's width, so EAN-13,
 * UPC-A and Code 39 get the width the engine requires) on the sheet's stock, skipping the used places before the
 * first free label. Throws the engine's reason when the label itself is too narrow for the code.
 */
internal fun labelTemplateSheetPdf(stocks: List<LabelStock>, sheet: SheetInput): ByteArray {
    var doc = labelTemplate(stocks, sheet)
    val output = cc.off42.mobile.labelOutput(doc)
    doc = cc.off42.mobile.labelSetOutput(doc, output.copy(target = "sheet", stock = sheet.stock))
    val json = org.json.JSONObject(doc)
    val out = json.getJSONObject("output")
    if (sheet.stock == CUSTOM) out.put("custom", org.json.JSONObject().put("gapX", sheet.gapX).put("gapY", sheet.gapY))
    val first = sheet.first.toInt().coerceAtLeast(1)
    if (first > 1) out.put("used", org.json.JSONArray((0 until first - 1).toList()))
    val request = org.json.JSONObject().put("document", json).toString()
    // The engine's check first: a code its field cannot hold (too narrow for the minimum module, wrong check digit)
    // is reported there; the drawing itself would leave it out.
    val problems = org.json.JSONObject(cc.off42.mobile.labelCall("check", request)).optJSONArray("problems")
    if (problems != null && problems.length() > 0) {
        val problem = problems.getJSONObject(0)
        throw IllegalStateException("Label ${problem.optInt("label") + 1}: ${problem.optString("message")}")
    }
    val response = cc.off42.mobile.labelCall("sheetPdf", request)
    val encoded = org.json.JSONTokener(response).nextValue() as String
    return android.util.Base64.decode(encoded, android.util.Base64.DEFAULT)
}

/** The label's size in millimetres: the stock's, or the custom size. */
internal fun labelSize(stocks: List<LabelStock>, sheet: SheetInput): Pair<Double, Double> {
    val stock = stocks.firstOrNull { it.id == sheet.stock }
    return if (sheet.stock == CUSTOM || stock == null) sheet.width to sheet.height else stock.width to stock.height
}

/**
 * The sheet as an LBL42 label template (engine LabelDocument JSON): the data table from the label lines (columns
 * "Text" and "Code", each row repeated for its copies), a text field bound to {Text} and, with a code type, a code
 * bound to {Code}. Roll printer files and row previews are made from it.
 */
internal fun labelTemplate(stocks: List<LabelStock>, sheet: SheetInput, output: LabelOutput? = null): String {
    val (width, height) = labelSize(stocks, sheet)
    val rows = cc.off42.mobile.parseLabelLines(sheet.lines).flatMap { entry ->
        List(entry.copies.toInt().coerceIn(1, 1000)) { listOf(entry.text, entry.code?.takeIf { it.isNotBlank() } ?: entry.text) }
    }
    var doc = cc.off42.mobile.labelNew(width, height)
    doc = cc.off42.mobile.labelSetData(doc, LabelTable(listOf("Text", "Code"), rows, ""))
    val code = sheet.code
    val margin = minOf(2.0, width / 10)
    doc = cc.off42.mobile.labelAddField(doc, "Text", "", margin, margin, width - 2 * margin, if (code == null) height - 2 * margin else height * 0.3)
    if (code != null) doc = cc.off42.mobile.labelAddField(doc, "Code", code, margin, height * 0.36, width - 2 * margin, height * 0.6)
    if (output != null) doc = cc.off42.mobile.labelSetOutput(doc, output)
    return doc
}

/**
 * Import (mobile v3 LblData): a CSV, TSV, TXT, XLSX, XLS or ODS file read by the engine (first sheet, header row),
 * then its columns chosen for the label's text and code; the fields the template uses and the first label are shown
 * before the rows replace the label lines.
 */
@Composable
internal fun LabelImportSheet(stocks: List<LabelStock>, sheet: SheetInput, table: LabelTable, onApply: (String) -> Unit, onDismiss: () -> Unit) {
    val kit = LocalKit.current
    var text by remember(table) { mutableIntStateOf(0) }
    var code by remember(table) { mutableIntStateOf(if (table.headers.size > 1) 1 else -1) }
    fun lines() = table.rows.joinToString("\n") { row ->
        val t = row.getOrElse(text) { "" }.replace("|", "/").trim()
        val c = if (code >= 0) row.getOrElse(code) { "" }.replace("|", "/").trim() else ""
        if (c.isEmpty()) t else "$t | $c"
    }
    // The template with the chosen columns: the columns its fields use and the first label as the engine draws it.
    var preview by remember { mutableStateOf<Pair<List<String>, ByteArray?>?>(null) }
    androidx.compose.runtime.LaunchedEffect(table, text, code, sheet.code) {
        val made = runCatching {
            engine {
                val (width, height) = labelSize(stocks, sheet)
                var doc = cc.off42.mobile.labelNew(width, height)
                doc = cc.off42.mobile.labelSetData(doc, table)
                doc = cc.off42.mobile.labelAddField(doc, table.headers[text], "", 2.0, 2.0, width - 4, height * 0.3)
                if (code >= 0) doc = cc.off42.mobile.labelAddField(doc, table.headers[code], sheet.code ?: "code128", 2.0, height * 0.36, width - 4, height * 0.6)
                cc.off42.mobile.labelUsedColumns(doc) to runCatching { cc.off42.mobile.labelRowPng(doc, 0u, 150.0) }.getOrNull()
            }
        }.getOrNull()
        // Set on the main thread: the sheet is its own window and recomposes from main-thread writes.
        withContext(Dispatchers.Main) { preview = made }
    }
    KitSheet(stringResource(R.string.labels_import), "label-import-sheet", onDismiss,
        primary = stringResource(R.string.text_apply) to { onApply(lines()) }, primaryTag = "label-import-apply") {
        Text("${table.headers.size} × ${table.rows.size}",
            Modifier.testTag("label-import-size"), color = kit.sub, fontSize = 13.sp)
        KitLabel(stringResource(R.string.labels_data_text))
        KitChipRow { table.headers.forEachIndexed { i, h -> KitChip(h, text == i, "label-import-text-$i") { text = i } } }
        KitLabel(stringResource(R.string.labels_data_code))
        KitChipRow {
            KitChip(stringResource(R.string.labels_none), code < 0, "label-import-code-none") { code = -1 }
            table.headers.forEachIndexed { i, h -> KitChip(h, code == i, "label-import-code-$i") { code = i } }
        }
        preview?.let { (used, png) ->
            Text(stringResource(R.string.label_import_used, used.joinToString(", ")), Modifier.testTag("label-import-used"),
                color = kit.text, fontSize = 14.sp)
            png?.let { PngImage(it, table.rows.firstOrNull()?.getOrNull(text) ?: "", Modifier.fillMaxWidth().height(140.dp).testTag("label-import-preview")) }
        }
    }
}

/** A launcher for Import: the picked file is read by the engine and handed to [onTable]. */
@Composable
internal fun rememberLabelImport(viewModel: Off42ViewModel, onTable: (LabelTable) -> Unit): () -> Unit {
    val context = LocalContext.current
    val unreadable = stringResource(R.string.file_unreadable)
    val scope = rememberCoroutineScope()
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            try {
                val (name, bytes) = withContext(Dispatchers.IO) {
                    val name = context.contentResolver.query(uri, arrayOf(android.provider.OpenableColumns.DISPLAY_NAME), null, null, null)
                        ?.use { c -> if (c.moveToFirst()) c.getString(0) else null } ?: uri.lastPathSegment ?: "data.csv"
                    name to (context.contentResolver.openInputStream(uri)?.use { it.readBytes() } ?: ByteArray(0))
                }
                val table = engine { cc.off42.mobile.labelImport(name, bytes, true) }
                if (table.headers.isEmpty() || table.rows.isEmpty()) viewModel.notify(unreadable, true)
                else onTable(table)
            } catch (e: kotlinx.coroutines.CancellationException) { throw e }
            catch (e: Exception) { viewModel.notify(e.message ?: e.toString(), true) }
        }
    }
    return {
        launcher.launch(arrayOf("text/csv", "text/comma-separated-values", "text/tab-separated-values", "text/plain",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "application/vnd.ms-excel",
            "application/vnd.oasis.opendocument.spreadsheet", "application/octet-stream"))
    }
}

/**
 * Roll printer (mobile v3 LblPrint): the engine's printer profiles, darkness (when the printer takes it from the
 * file) and the cutter; Save writes the printer's command file (ZPL, TSPL, Brother raster, ...) of every label.
 */
@Composable
internal fun LabelRollSheet(viewModel: Off42ViewModel, stocks: List<LabelStock>, sheet: SheetInput, onDismiss: () -> Unit) {
    val kit = LocalKit.current
    val scope = rememberCoroutineScope()
    val printers = remember { runCatching { cc.off42.mobile.labelPrinters() }.getOrDefault(emptyList()) }
    var printer by remember { mutableStateOf(printers.firstOrNull()) }
    var darkness by remember(printer) { mutableStateOf<Int?>(null) }
    var cut by remember(printer) { mutableStateOf(false) }
    fun save(p: LabelPrinter) {
        scope.launch {
            try {
                val (width, height) = labelSize(stocks, sheet)
                val file = engine {
                    val output = LabelOutput("roll", sheet.stock, p.id, p.defaultGapMm, darkness?.toUByte(), cut)
                    cc.off42.mobile.labelPrinterFile(labelTemplate(stocks, sheet.copy(width = width, height = height), output))
                }
                viewModel.output("labels.${file.extension}", file.data, mime = "application/octet-stream")
                onDismiss()
            } catch (e: kotlinx.coroutines.CancellationException) { throw e }
            catch (e: Exception) { viewModel.notify(e.message ?: e.toString(), true) }
        }
    }
    KitSheet(stringResource(R.string.label_roll), "label-roll-sheet", onDismiss,
        primary = stringResource(R.string.label_roll_save) to { printer?.let(::save) }, primaryTag = "label-roll-save") {
        KitLabel(stringResource(R.string.label_printer))
        printers.forEach { p ->
            KitSheetRow("print", p.name, "label-printer-${p.id}", subtitle = "${p.language.uppercase()} · ${p.dpi} dpi",
                trailing = { if (printer?.id == p.id) androidx.compose.material3.Icon(SuiteIcons.named("check"), null, tint = kit.accent) }) { printer = p }
        }
        val p = printer ?: return@KitSheet
        if (p.darknessMax > 0u) {
            KitLabel(stringResource(R.string.label_darkness))
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                KitChip(stringResource(R.string.labels_none), darkness == null, "label-darkness-default") { darkness = null }
                KitIconButton("minus", "-", "label-darkness-less", { darkness = ((darkness ?: (p.darknessMax.toInt() / 2)) - 1).coerceAtLeast(0) })
                Text((darkness ?: (p.darknessMax.toInt() / 2)).toString() + " / ${p.darknessMax}", Modifier.testTag("label-darkness"),
                    color = kit.text, fontSize = 15.sp)
                KitIconButton("plus", "+", "label-darkness-more", { darkness = ((darkness ?: (p.darknessMax.toInt() / 2)) + 1).coerceAtMost(p.darknessMax.toInt()) })
            }
        }
        if (p.cutter) Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.label_cut), Modifier.weight(1f), color = kit.text, fontSize = 15.sp)
            KitSwitch(cut, "label-cut") { cut = it }
        }
    }
}

/** The engine's check of a code value: the encoded value (EAN/UPC check digits completed) or the reason it is refused. */
@Composable
internal fun LabelCodeCheck(format: String, code: String, onUse: (String) -> Unit) {
    val kit = LocalKit.current
    if (code.isBlank()) return
    var check by remember { mutableStateOf<Result<cc.off42.mobile.BarcodeValue>?>(null) }
    androidx.compose.runtime.LaunchedEffect(format, code) {
        val result = runCatching { engine { cc.off42.mobile.barcodeCheck(format, code) } }
        withContext(Dispatchers.Main) { check = result }
    }
    val result = check ?: return
    Column(Modifier.fillMaxWidth().padding(top = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        result.onSuccess { ok ->
            Text(stringResource(R.string.label_check_ok, ok.caption.ifEmpty { ok.encoded }), Modifier.testTag("label-code-check"),
                color = kit.text, fontSize = 14.sp)
            if (ok.encoded != code.trim()) KitChip(stringResource(R.string.label_use_code, ok.encoded), false, "label-code-complete") { onUse(ok.encoded) }
        }.onFailure { e ->
            Text(e.message ?: "", Modifier.testTag("label-code-error"), color = kit.danger, fontSize = 14.sp)
        }
    }
}
