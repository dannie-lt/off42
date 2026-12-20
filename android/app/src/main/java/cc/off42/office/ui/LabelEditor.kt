package cc.off42.office.ui

import androidx.compose.foundation.layout.height
import androidx.compose.ui.draw.shadow
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.clickable
import androidx.compose.foundation.border
import androidx.compose.ui.unit.sp
import androidx.compose.ui.draw.clip
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconToggleButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import cc.off42.mobile.LabelSheetRequest
import cc.off42.mobile.LabelStock
import cc.off42.mobile.Off42Exception
import cc.off42.mobile.labelSheetPdf
import cc.off42.mobile.labelStocks
import cc.off42.mobile.parseLabelLines
import cc.off42.mobile.pdfInfo
import cc.off42.office.BuildConfig
import cc.off42.office.Off42ViewModel
import cc.off42.office.R
import cc.off42.office.Section
import cc.off42.office.UiState
import cc.off42.office.engine
import cc.off42.office.ui.theme.LocalPaper
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Quiet time after a change before the sheet is laid out again and the change becomes one Undo step. */
private const val LABEL_PAUSE_MS = 500L

private const val MAX_LABEL_UNDO = 100

/** The sheet a new label editor starts with: the first stock, a QR code and three sample labels. */
private fun defaultSheet(stock: String) = SheetInput(stock, 70.0, 37.0, 0.0, 0.0, 1.0, "qr", "Box 1 | BOX-1 | 3\nBox 2 | BOX-2\nShelf A")

private fun encode(i: SheetInput?): List<Any> =
    i?.let { listOf(it.stock, it.width, it.height, it.gapX, it.gapY, it.first, it.code ?: "", it.lines) } ?: emptyList()

private fun decode(v: List<Any?>): SheetInput? =
    if (v.size < 8) null
    else SheetInput(v[0] as String, v[1] as Double, v[2] as Double, v[3] as Double, v[4] as Double, v[5] as Double,
        (v[6] as String).ifEmpty { null }, v[7] as String)

private val SheetInputSaver: Saver<SheetInput?, Any> = listSaver(save = { encode(it) }, restore = { decode(it) })

/** Undo and Redo of the label sheet's settings: one step per pause in typing. */
private class LabelHistory(var current: SheetInput?, val undo: ArrayDeque<SheetInput> = ArrayDeque(), val redo: ArrayDeque<SheetInput> = ArrayDeque()) {
    var revision by mutableIntStateOf(0)

    fun commit(input: SheetInput) {
        val previous = current
        if (previous == input) return
        if (previous != null) {
            undo.addLast(previous)
            if (undo.size > MAX_LABEL_UNDO) undo.removeFirst()
        }
        redo.clear()
        current = input
        revision++
    }

    fun step(back: Boolean): SheetInput? {
        val from = if (back) undo else redo
        val to = if (back) redo else undo
        val target = from.removeLastOrNull() ?: return null
        current?.let { to.addLast(it) }
        current = target
        revision++
        return target
    }
}

private val LabelHistorySaver: Saver<LabelHistory, Any> = listSaver(
    save = { h -> listOf(encode(h.current), h.undo.map(::encode), h.redo.map(::encode)) },
    restore = { v ->
        @Suppress("UNCHECKED_CAST")
        fun list(x: Any?) = (x as List<List<Any?>>).mapNotNull(::decode)
        @Suppress("UNCHECKED_CAST")
        LabelHistory(decode(v[0] as List<Any?>), ArrayDeque(list(v[1])), ArrayDeque(list(v[2])))
    },
)

/**
 * LBL42 (approved pages 4, 9 and 12): the start screen lists saved label sheets with New and From Template… (a
 * label stock); the editor shows the sheet as it will print on the desk, its settings in the inspector (bottom
 * sheet on a phone, right panel on a tablet), Undo/Redo, and codes and product marks as tools.
 */
@Composable
fun LabelsScreen(viewModel: Off42ViewModel, state: UiState, wide: Boolean) {
    val context = LocalContext.current
    val stocks by produceState<List<LabelStock>>(emptyList()) { value = runCatching { engine { labelStocks() } }.getOrDefault(emptyList()) }
    var session by rememberSaveable { mutableIntStateOf(0) }
    var startStock by rememberSaveable { mutableStateOf<String?>(null) }
    var picking by remember { mutableStateOf(false) }
    val unreadable = stringResource(R.string.file_unreadable)
    fun start(stock: String?) {
        startStock = stock
        session++
        viewModel.labelSheet = null
        viewModel.editLabels(true)
    }
    if (!viewModel.labelEditing) {
        DocumentBrowser(viewModel, state, Section.LABELS, onNew = { start(null) }, onTemplates = { picking = true },
            emptyText = R.string.labels_empty, newTag = "new-labels",
            onOpenRecent = { entry ->
                // The combined app shows a saved sheet in its PDF section; LBL42 hands it to a PDF viewer.
                if (BuildConfig.FLAVOR == "office") viewModel.openRecent(entry)
                else viewElsewhere(context, Uri.parse(entry.uri)) { viewModel.notify(unreadable, true) }
            })
        if (picking) StockPicker(stocks, onPick = { picking = false; start(it) }, onDismiss = { picking = false })
        return
    }
    if (stocks.isEmpty()) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
        return
    }
    androidx.compose.runtime.key(session) {
        LabelEditor(viewModel, stocks, startStock ?: stocks.first().id, wide) { viewModel.editLabels(false) }
    }
}

@OptIn(ExperimentalLayoutApi::class, ExperimentalMaterial3Api::class)
@Composable
private fun LabelEditor(viewModel: Off42ViewModel, stocks: List<LabelStock>, initialStock: String, wide: Boolean, onClose: () -> Unit) {
    val initial = remember { defaultSheet(initialStock) }
    var input by rememberSaveable(stateSaver = SheetInputSaver) { mutableStateOf<SheetInput?>(initial) }
    val sheet = input ?: initial
    val history = rememberSaveable(saver = LabelHistorySaver) { LabelHistory(initial) }
    var saved by rememberSaveable(stateSaver = SheetInputSaver) { mutableStateOf<SheetInput?>(null) }
    var inspector by rememberSaveable { mutableStateOf(true) }
    var sidebar by rememberSaveable { mutableStateOf(true) }
    var picking by remember { mutableStateOf(false) }
    var tool by rememberSaveable { mutableStateOf<String?>(null) }
    var discarding by remember { mutableStateOf(false) }
    val share = rememberShare()
    val scope = rememberCoroutineScope()
    val statusFormat = stringResource(R.string.labels_status)
    val title = stringResource(R.string.tab_label_sheet)

    // The sheet as it will print, laid out again shortly after each change; Save always writes the current one.
    var generated by remember { mutableStateOf(viewModel.labelSheet?.takeIf { it.input == sheet }) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(sheet) {
        if (generated?.input == sheet) return@LaunchedEffect
        delay(LABEL_PAUSE_MS)
        history.commit(sheet)
        if (!sheet.valid) return@LaunchedEffect
        try {
            val result = engine {
                val labels = parseLabelLines(sheet.lines)
                val request = LabelSheetRequest(sheet.stock, sheet.width, sheet.height, sheet.gapX, sheet.gapY,
                    sheet.first.toLong().toUInt(), sheet.code, labels)
                // EAN-13, UPC-A and Code 39 are drawn from the template, whose code field spans the label.
                val output = if (sheet.code in WideCodeFormats) labelTemplateSheetPdf(stocks, sheet) else labelSheetPdf(request)
                GeneratedLabelSheet(sheet, output, labels.sumOf { it.copies.toLong() }, pdfInfo(output).pages.toInt())
            }
            viewModel.labelSheet = result
            generated = result
            error = null
        } catch (e: CancellationException) { throw e }
        catch (e: Off42Exception) { error = e.message }
        catch (e: org.json.JSONException) { error = e.message }
        catch (e: IllegalStateException) { error = e.message }
    }
    val current = generated?.takeIf { it.input == sheet }
    val changed = sheet != initial && sheet != saved
    fun leave() { if (changed) discarding = true else onClose() }
    fun undo(back: Boolean) {
        history.commit(sheet)
        history.step(back)?.let { input = it }
    }
    BackHandler { leave() }

    val pages = current?.let { rememberPdfPages(it.bytes, it.bytes) }?.getOrNull()
    val list = rememberLazyListState()
    val page by remember(list) { derivedStateOf { list.firstVisibleItemIndex } }
    val status = current?.let { String.format(statusFormat, it.count, it.pages) } ?: ""

    if (!wide) {
        LabelPhoneEditor(viewModel, stocks, { input = it }, title, sheet, current, error, pages, list, status, changed, saved == sheet,
            canUndo = history.undo.isNotEmpty() || sheet != history.current, canRedo = history.redo.isNotEmpty() && sheet == history.current,
            revision = history.revision, onBack = ::leave, onUndo = { undo(it) }, onInspector = { inspector = true }, onTool = { tool = it },
            onSave = { current?.let { viewModel.output("labels.pdf", it.bytes); saved = it.input } },
            onShare = { current?.let { share("labels.pdf", "application/pdf", it.bytes) } })
    } else Column(Modifier.fillMaxSize().testTag("label-editor")) {
        // Title bar: back, the sheet with its state, Undo, Redo, Share (Share / Save As…), inspector.
        Surface(tonalElevation = 2.dp, modifier = Modifier.testTag("editor-top-bar")) {
            Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton(onClick = { leave() }, modifier = Modifier.testTag("back")) {
                    Icon(SuiteIcons.named("back"), contentDescription = stringResource(R.string.back))
                }
                Column(Modifier.weight(1f).padding(horizontal = 4.dp)) {
                    Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold, maxLines = 1,
                        modifier = Modifier.testTag("file-title"))
                    Text(stringResource(if (saved == sheet) R.string.state_saved else if (changed) R.string.state_edited else R.string.state_not_saved),
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1,
                        modifier = Modifier.testTag("file-state"))
                }
                history.revision
                IconButton(onClick = { undo(true) }, enabled = history.undo.isNotEmpty() || sheet != history.current,
                    modifier = Modifier.testTag("undo")) { Icon(SuiteIcons.named("undo"), stringResource(R.string.editor_undo)) }
                IconButton(onClick = { undo(false) }, enabled = history.redo.isNotEmpty() && sheet == history.current,
                    modifier = Modifier.testTag("redo")) { Icon(SuiteIcons.named("redo"), stringResource(R.string.editor_redo)) }
                var menu by remember { mutableStateOf(false) }
                Box {
                    IconButton(onClick = { menu = true }, enabled = current != null, modifier = Modifier.testTag("share")) {
                        Icon(SuiteIcons.named("share"), stringResource(R.string.share))
                    }
                    DropdownMenu(menu, onDismissRequest = { menu = false }) {
                        DropdownMenuItem(text = { Text(stringResource(R.string.share)) }, leadingIcon = { Icon(SuiteIcons.named("share"), null) },
                            onClick = { menu = false; current?.let { share("labels.pdf", "application/pdf", it.bytes) } },
                            modifier = Modifier.testTag("share-file"))
                        DropdownMenuItem(text = { Text(stringResource(R.string.save_as_dialog)) }, leadingIcon = { Icon(SuiteIcons.named("download"), null) },
                            onClick = {
                                menu = false
                                current?.let { viewModel.output("labels.pdf", it.bytes); saved = it.input }
                            }, modifier = Modifier.testTag("sheet-save"))
                    }
                }
                IconToggleButton(inspector, { inspector = !inspector }, modifier = Modifier.testTag("inspector")) {
                    Icon(SuiteIcons.named("inspector"), stringResource(R.string.inspector_show))
                }
            }
        }
        if (wide) EditorToolbar(sidebar, { sidebar = !sidebar }, stringResource(R.string.sidebar_show)) {
            ToolButton("qr", stringResource(R.string.tab_codes), "labels-codes") { tool = "codes" }
            ToolButton("seal", stringResource(R.string.marks_title), "labels-marks") { tool = "marks" }
        }
        Row(Modifier.weight(1f).fillMaxWidth()) {
            if (wide && sidebar) {
                PageSidebar(pages, current?.pages ?: 0, page, { "${it + 1}" }, "page-sidebar") { index ->
                    scope.launch { list.animateScrollToItem(index) }
                }
                VerticalDivider()
            }
            Column(Modifier.weight(1f).fillMaxHeight()) {
                LazyColumn(Modifier.weight(1f).fillMaxWidth().background(LocalPaper.current.desk).testTag("label-pages"), state = list,
                    contentPadding = PaddingValues(vertical = 16.dp), verticalArrangement = Arrangement.spacedBy(16.dp),
                    horizontalAlignment = Alignment.CenterHorizontally) {
                    when {
                        error != null -> item { ErrorText(error ?: "", Modifier.padding(16.dp)) }
                        pages == null -> item { CircularProgressIndicator(Modifier.padding(24.dp)) }
                        else -> items(pages.count) { index -> PdfPage(pages, index, maxWidth = 720.dp) }
                    }
                }
                EditorStatusBar(status, textTag = "sheet-status".takeIf { status.isNotEmpty() })
                if (!wide) {
                    HorizontalDivider()
                    Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp).testTag("label-tools"),
                        horizontalArrangement = Arrangement.SpaceEvenly, verticalAlignment = Alignment.CenterVertically) {
                        IconButton(onClick = { tool = "codes" }, modifier = Modifier.testTag("labels-codes")) {
                            Icon(SuiteIcons.named("qr"), stringResource(R.string.tab_codes))
                        }
                        IconButton(onClick = { tool = "marks" }, modifier = Modifier.testTag("labels-marks")) {
                            Icon(SuiteIcons.named("seal"), stringResource(R.string.marks_title))
                        }
                    }
                }
            }
            if (wide && inspector) {
                VerticalDivider()
                InspectorPanel(title) { SheetSettings(stocks, sheet, { input = it }) { picking = true } }
            }
        }
    }
    if (!wide && inspector) InspectorSheet(title, onDone = { inspector = false }) {
        SheetSettings(stocks, sheet, { input = it }) { picking = true }
    }
    if (picking) StockPicker(stocks, onPick = { input = sheet.copy(stock = it); picking = false }, onDismiss = { picking = false })
    tool?.let { which ->
        ModalBottomSheet(onDismissRequest = { tool = null }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
            Column(Modifier.fillMaxWidth().fillMaxHeight(0.9f)) {
                Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(stringResource(if (which == "codes") R.string.tab_codes else R.string.marks_title), Modifier.weight(1f),
                        style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                    TextButton(onClick = { tool = null }, modifier = Modifier.testTag("tool-done")) { Text(stringResource(R.string.done)) }
                }
                if (which == "codes") CodeGenerator(viewModel, wide) else ProductMarks(viewModel)
            }
        }
    }
    if (discarding) AlertDialog(
        onDismissRequest = { discarding = false },
        text = { Text(stringResource(R.string.discard_edits, title)) },
        confirmButton = { TextButton(onClick = { discarding = false; onClose() }, modifier = Modifier.testTag("discard")) {
            Text(stringResource(R.string.discard_button))
        } },
        dismissButton = { TextButton(onClick = { discarding = false }) { Text(stringResource(R.string.cancel)) } },
    )
}

/** The sheet's settings: label stock (or a custom size), the first free label, the code type and the labels. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ColumnScope.SheetSettings(stocks: List<LabelStock>, sheet: SheetInput, change: (SheetInput) -> Unit, pickStock: () -> Unit) {
    val stock = stocks.firstOrNull { it.id == sheet.stock }
    OutlinedButton(onClick = pickStock, modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).testTag("stock-picker")) {
        Text(if (sheet.stock == CUSTOM) stringResource(R.string.labels_custom) else stock?.let(::stockTitle) ?: "…",
            maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
    if (sheet.stock == CUSTOM) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            NumberField(stringResource(R.string.width_mm), sheet.width, { change(sheet.copy(width = it)) }, Modifier.width(112.dp), invalidateOnError = true)
            NumberField(stringResource(R.string.height_mm), sheet.height, { change(sheet.copy(height = it)) }, Modifier.width(112.dp), invalidateOnError = true)
            NumberField(stringResource(R.string.labels_gap_x), sheet.gapX, { change(sheet.copy(gapX = it)) }, Modifier.width(112.dp), invalidateOnError = true)
            NumberField(stringResource(R.string.labels_gap_y), sheet.gapY, { change(sheet.copy(gapY = it)) }, Modifier.width(112.dp), invalidateOnError = true)
        }
    }
    NumberField(stringResource(R.string.labels_first), sheet.first, { change(sheet.copy(first = it)) }, Modifier.fillMaxWidth(), invalidateOnError = true)
    Choice(stringResource(R.string.labels_code), listOf(null) + CodeFormats, sheet.code, { codeFormatTitle(it) }, { change(sheet.copy(code = it)) })
    OutlinedTextField(sheet.lines, { change(sheet.copy(lines = it)) }, label = { Text(stringResource(R.string.labels_lines)) },
        supportingText = { Text(stringResource(R.string.labels_lines_format)) },
        modifier = Modifier.fillMaxWidth().testTag("label-lines"), minLines = 4)
}


/**
 * LBL42's sheet editor on a phone (mobile v3 LblSheet, LblData, LblPrint): the sheet as it prints on the desk with
 * its status, Print, and the tools under it: Labels (the sheet's settings and lines), Data (the labels as a table),
 * Codes and Product marks.
 */
@Composable
private fun LabelPhoneEditor(viewModel: Off42ViewModel, stocks: List<LabelStock>, onChange: (SheetInput) -> Unit, title: String, sheet: SheetInput, current: GeneratedLabelSheet?, error: String?,
                             pages: PdfPages?, list: androidx.compose.foundation.lazy.LazyListState, status: String, changed: Boolean,
                             isSaved: Boolean, canUndo: Boolean, canRedo: Boolean, revision: Int, onBack: () -> Unit,
                             onUndo: (Boolean) -> Unit, onInspector: () -> Unit, onTool: (String) -> Unit, onSave: () -> Unit,
                             onShare: () -> Unit) {
    val kit = cc.off42.office.ui.theme.LocalKit.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var data by remember { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    var roll by remember { mutableStateOf(false) }
    var imported by remember { mutableStateOf<cc.off42.mobile.LabelTable?>(null) }
    val importData = rememberLabelImport(viewModel) { data = false; imported = it }
    var labelView by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().background(kit.bg).testTag("label-editor")) {
        Box(Modifier.testTag("editor-top-bar")) {
            val state = stringResource(if (isSaved) R.string.state_saved else if (changed) R.string.state_edited else R.string.state_not_saved)
            KitAppBar(title, state, navLabel = stringResource(R.string.back), onNav = onBack) {
                revision
                KitIconButton(if (labelView) "grid" else "tag", stringResource(if (labelView) R.string.label_sheet_view else R.string.label_one_view),
                    "label-view-toggle", { labelView = !labelView })
                KitIconButton("undo", stringResource(R.string.editor_undo), "undo", { onUndo(true) }, enabled = canUndo)
                KitIconButton("redo", stringResource(R.string.editor_redo), "redo", { onUndo(false) }, enabled = canRedo)
                Box {
                    KitIconButton("more", stringResource(R.string.more_options), "share", { menu = true }, enabled = current != null)
                    KitMenu(menu, { menu = false }) {
                        KitMenuItem("download", stringResource(R.string.save_as_dialog), "sheet-save") { menu = false; onSave() }
                        KitMenuItem("share", stringResource(R.string.share), "share-file") { menu = false; onShare() }
                        KitMenuItem("print", stringResource(R.string.label_roll), "label-roll") { menu = false; roll = true }
                    }
                }
            }
        }
        // Sheet (LblSheet) or one label with its fields (LblEdit), switched in the bar.
        if (!labelView) {
            Box(Modifier.weight(1f).fillMaxWidth().background(kit.desk)) {
                LazyColumn(Modifier.fillMaxSize().testTag("label-pages"), state = list,
                    contentPadding = PaddingValues(top = 16.dp, bottom = 96.dp), verticalArrangement = Arrangement.spacedBy(16.dp),
                    horizontalAlignment = Alignment.CenterHorizontally) {
                    when {
                        error != null -> item { ErrorText(error, Modifier.padding(16.dp)) }
                        pages == null -> item { CircularProgressIndicator(Modifier.padding(24.dp)) }
                        else -> items(pages.count) { index -> PdfPage(pages, index, maxWidth = 720.dp) }
                    }
                }
                if (status.isNotEmpty()) Text(status, Modifier.align(Alignment.BottomStart).padding(16.dp)
                    .clip(androidx.compose.foundation.shape.RoundedCornerShape(14.dp)).background(kit.toast)
                    .padding(horizontal = 12.dp, vertical = 6.dp).testTag("sheet-status"), color = kit.toastText, fontSize = 13.sp)
                if (current != null) KitFab("print", stringResource(R.string.print), "label-print", {
                    printPdf(context, scope, "labels.pdf") { current.bytes }
                }, Modifier.align(Alignment.BottomEnd).padding(16.dp))
            }
            KitActionBar(listOf(
                KitAction("text", stringResource(R.string.tab_label_sheet), "inspector", onClick = onInspector),
                KitAction("table", stringResource(R.string.labels_data), "label-data") { data = true },
                KitAction("qr", stringResource(R.string.tab_codes), "labels-codes") { onTool("codes") },
                KitAction("seal", stringResource(R.string.marks_title), "labels-marks") { onTool("marks") },
            ))
        } else LabelFields(stocks, sheet, onChange, onInspector, onData = { data = true }, onCodes = { onTool("codes") })
    }
    if (data) KitSheet(stringResource(R.string.labels_data), "label-data-sheet", onDismiss = { data = false }) {
        val rows by produceState<List<cc.off42.mobile.LabelEntry>>(emptyList(), sheet.lines) {
            value = runCatching { engine { parseLabelLines(sheet.lines) } }.getOrDefault(emptyList())
        }
        KitBanner(stringResource(R.string.labels_data_note), tag = "label-data-note")
        Row(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
            Text("#", Modifier.width(28.dp), color = kit.sub, fontSize = 12.sp)
            Text(stringResource(R.string.labels_data_text), Modifier.weight(1f), color = kit.sub, fontSize = 12.sp)
            Text(stringResource(R.string.labels_data_code), Modifier.weight(0.8f), color = kit.sub, fontSize = 12.sp)
            Text("×", Modifier.width(36.dp), color = kit.sub, fontSize = 12.sp)
        }
        rows.forEachIndexed { i, row ->
            HorizontalDivider(color = kit.line)
            Row(Modifier.fillMaxWidth().padding(vertical = 8.dp).testTag("label-row-$i")) {
                Text("${i + 1}", Modifier.width(28.dp), color = kit.sub, fontSize = 14.sp)
                Text(row.text, Modifier.weight(1f), color = kit.text, fontSize = 14.sp)
                Text(row.code.orEmpty(), Modifier.weight(0.8f), color = kit.text, fontSize = 14.sp)
                Text("${row.copies}", Modifier.width(36.dp), color = kit.text, fontSize = 14.sp)
            }
        }
        KitSecondaryButton(stringResource(R.string.labels_data_edit), "label-data-edit", { data = false; onInspector() }, Modifier.fillMaxWidth())
        KitSecondaryButton(stringResource(R.string.labels_import), "label-data-import", { importData() }, Modifier.fillMaxWidth())
    }
    imported?.let { table ->
        LabelImportSheet(stocks, sheet, table, onApply = { lines -> onChange(sheet.copy(lines = lines)); imported = null }, onDismiss = { imported = null })
    }
    if (roll) LabelRollSheet(viewModel, stocks, sheet) { roll = false }
}


/** The label lines as rows: text, code and copies (the engine's "text | code | copies" format). */
private fun labelRows(lines: String): List<List<String>> =
    lines.lines().filter { it.isNotBlank() }.map { line -> line.split('|').map { it.trim() } }

/** [lines] with row [index] replaced by [row] (blank lines are kept where they were). */
private fun withRow(lines: String, index: Int, row: List<String>): String {
    var n = -1
    return lines.lines().joinToString("\n") { line ->
        if (line.isBlank()) line else { n++; if (n == index) row.dropLastWhile { it.isEmpty() }.joinToString(" | ") else line }
    }
}

/**
 * One label (mobile v3 LblEdit): its fields filled from the current data row (the text, and the code drawn as the
 * sheet's code type), the row stepper, and a context bar for the tapped field. Fonts, copying and placing fields
 * freely need a label template model in the engine (shown disabled).
 */
@Composable
private fun ColumnScope.LabelFields(stocks: List<LabelStock>, sheet: SheetInput, onChange: (SheetInput) -> Unit, onInspector: () -> Unit,
                                     onData: () -> Unit, onCodes: () -> Unit) {
    val kit = cc.off42.office.ui.theme.LocalKit.current
    val rows = remember(sheet.lines) { labelRows(sheet.lines) }
    var row by rememberSaveable { mutableIntStateOf(0) }
    val index = row.coerceIn(0, (rows.size - 1).coerceAtLeast(0))
    val values = rows.getOrNull(index).orEmpty()
    var field by rememberSaveable { mutableStateOf<String?>(null) }
    var editing by remember { mutableStateOf<String?>(null) }
    var codeTypes by remember { mutableStateOf(false) }
    val stock = stocks.firstOrNull { it.id == sheet.stock }
    val width = if (sheet.stock == CUSTOM) sheet.width else stock?.width ?: sheet.width
    val height = if (sheet.stock == CUSTOM) sheet.height else stock?.height ?: sheet.height
    val text = values.getOrNull(0).orEmpty()
    val code = values.getOrNull(1).orEmpty().ifEmpty { text }
    val picture by produceState<ByteArray?>(null, sheet.code, code) {
        value = sheet.code?.takeIf { code.isNotEmpty() }?.let { format -> runCatching { engine { cc.off42.mobile.barcodePng(format, code, 40.0) } }.getOrNull() }
    }
    Column(Modifier.weight(1f).fillMaxWidth().background(kit.desk).padding(24.dp).testTag("label-edit"),
        horizontalAlignment = Alignment.CenterHorizontally) {
        val shape = androidx.compose.foundation.shape.RoundedCornerShape(4.dp)
        val ratio = if (width > 0 && height > 0) (width / height).toFloat().coerceIn(0.4f, 4f) else 1.45f
        Column(Modifier.fillMaxWidth().aspectRatio(ratio).shadow(2.dp, shape).background(androidx.compose.ui.graphics.Color.White, shape)
            .padding(12.dp).testTag("label-card"), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            val tint = kit.on
            @Composable fun Modifier.field(name: String) = this.clip(androidx.compose.foundation.shape.RoundedCornerShape(4.dp))
                .background(tint.copy(alpha = 0.55f))
                .then(if (field == name) Modifier.border(2.dp, kit.accent, androidx.compose.foundation.shape.RoundedCornerShape(4.dp)) else Modifier)
                .clickable { field = name }.padding(horizontal = 6.dp, vertical = 2.dp).testTag("label-field-$name")
            Text(text.ifEmpty { stringResource(R.string.labels_data_text) }, Modifier.field("text"),
                color = androidx.compose.ui.graphics.Color(0xFF1B1B1F), fontSize = 26.sp, fontWeight = FontWeight.Bold, maxLines = 2)
            if (sheet.code != null) Column(Modifier.field("code"), horizontalAlignment = Alignment.CenterHorizontally) {
                picture?.let { PngImage(it, code, Modifier.height(64.dp).fillMaxWidth(0.7f)) }
                Text(code, color = androidx.compose.ui.graphics.Color(0xFF1B1B1F), fontSize = 12.sp)
            }
        }
        Text(listOfNotNull("%.0f × %.0f mm".format(width, height), stock?.name).joinToString(" · "), Modifier.padding(top = 8.dp),
            color = kit.sub, fontSize = 13.sp)
        field?.let { name ->
            val label = stringResource(if (name == "text") R.string.labels_data_text else R.string.labels_data_code)
            Box(Modifier.padding(top = 12.dp)) {
                KitContextBar(listOf(
                    stringResource(R.string.label_field, label) to { editing = name },
                    stringResource(if (name == "code") R.string.labels_code else R.string.label_edit_row) to {
                        if (name == "code") codeTypes = true else editing = name
                    },
                ), tags = listOf("label-field-edit", "label-field-more"))
            }
        }
    }
    // The row stepper: which data row fills the label.
    Row(Modifier.fillMaxWidth().background(kit.bar).padding(horizontal = 4.dp).testTag("label-rows"), verticalAlignment = Alignment.CenterVertically) {
        KitIconButton("prev", stringResource(R.string.editor_previous), "label-row-prev", { row = index - 1 }, enabled = index > 0)
        Text(stringResource(R.string.label_row, index + 1, text), Modifier.weight(1f).testTag("label-row-current"), color = kit.text,
            fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
        KitIconButton("next", stringResource(R.string.editor_next), "label-row-next", { row = index + 1 }, enabled = index < rows.size - 1)
    }
    KitActionBar(listOf(
        KitAction("text", stringResource(R.string.labels_data_text), "label-tool-text") { field = "text"; editing = "text" },
        KitAction("barcode", stringResource(R.string.labels_code), "label-tool-code") { codeTypes = true },
        KitAction("qr", stringResource(R.string.tab_codes), "labels-codes", onClick = onCodes),
        // Pictures on a label need the template editor (positions and sizes); not in this sheet editor yet.
        KitAction("picture", stringResource(R.string.text_insert_image), "label-tool-picture", enabled = false) {},
        KitAction("table", stringResource(R.string.labels_data), "label-data", onClick = onData),
    ))
    editing?.let { name ->
        var value by remember(name, index) { mutableStateOf(values.getOrNull(if (name == "text") 0 else 1).orEmpty()) }
        KitSheet(stringResource(R.string.label_field, stringResource(if (name == "text") R.string.labels_data_text else R.string.labels_data_code)),
            "label-field-sheet", { editing = null }, primary = stringResource(R.string.done) to {
                val next = values.toMutableList().apply { while (size < 2) add(""); set(if (name == "text") 0 else 1, value.replace("|", "/").trim()) }
                onChange(sheet.copy(lines = withRow(sheet.lines, index, next)))
                editing = null
            }, primaryTag = "label-field-done") {
            KitField(value, { value = it }, "label-field-value", stringResource(R.string.label_row, index + 1, text))
            // The code's check (EAN-13/UPC-A check digit, allowed characters) as the engine encodes it.
            if (name == "code") sheet.code?.let { format -> LabelCodeCheck(format, value) { value = it } }
        }
    }
    if (codeTypes) KitSheet(stringResource(R.string.labels_code), "label-code-sheet", { codeTypes = false }) {
        KitChoices(listOf<String?>(null) + CodeFormats, sheet.code, { codeFormatTitle(it) }, { "label-code-${it ?: "none"}" }) {
            onChange(sheet.copy(code = it)); codeTypes = false
        }
    }
}
