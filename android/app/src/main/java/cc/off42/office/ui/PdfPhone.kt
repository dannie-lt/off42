package cc.off42.office.ui

import cc.off42.office.readPickedFile

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import cc.off42.office.FileContent
import cc.off42.office.OpenedFile
import cc.off42.office.Off42ViewModel
import cc.off42.office.R
import cc.off42.office.UiState
import cc.off42.office.ui.theme.LocalKit
import kotlinx.coroutines.launch

/**
 * PDF42 on a phone (mobile v3 PdfRead, PdfMarkup, PdfSign, PdfPages): pages for reading with the page pill, Edit
 * opens the tool strip (pen, text, highlight, rectangle, signature, rotate, extract) under Done/Undo/Redo, and the
 * pages button shows every page to jump to, and to move, remove or insert pages. Find highlights the engine's hits on
 * the pages; a form is filled in a sheet (mobile v3 PdfFill, PdfSearch, PdfPages).
 */
@Composable
fun PdfPhoneScreen(viewModel: Off42ViewModel, file: OpenedFile, state: UiState) {
    val kit = LocalKit.current
    val content = file.content as FileContent.Pdf
    val info = content.info
    var editing by rememberSaveable(file.id) { mutableStateOf(false) }
    var pagesSheet by rememberSaveable(file.id) { mutableStateOf(false) }
    var artwork by rememberSaveable(file.id) { mutableStateOf(false) }
    var choosing by rememberSaveable(file.id) { mutableStateOf(false) }
    var details by rememberSaveable(file.id) { mutableStateOf(false) }
    var searching by rememberSaveable(file.id) { mutableStateOf(false) }
    var query by rememberSaveable(file.id) { mutableStateOf("") }
    var hit by remember(file.id) { mutableStateOf(0) }
    var filling by rememberSaveable(file.id) { mutableStateOf(false) }
    val hits by androidx.compose.runtime.produceState<List<cc.off42.mobile.PdfSearchHit>>(emptyList(), query, file.version, searching) {
        value = emptyList()
        if (!searching || query.isBlank()) return@produceState
        kotlinx.coroutines.delay(250)
        value = runCatching { cc.off42.office.engine { cc.off42.mobile.pdfSearch(file.bytes, query, false) } }.getOrDefault(emptyList())
    }
    val markup = remember(file.id) { PdfMarkupState() }
    val list = rememberLazyListState()
    val scope = rememberCoroutineScope()
    val pages = rememberPdfPages(file.id, file.bytes)
    val page by remember(list) { derivedStateOf { list.firstVisibleItemIndex } }
    val count = pages?.getOrNull()?.count ?: info.pages.toInt()
    val dirty = viewModel.editorDirty(file.id)
    BackHandler {
        when {
            markup.active -> markup.finish()
            editing -> editing = false
            else -> viewModel.leave(file.id)
        }
    }
    val subtitle = listOf("PDF", stringResource(R.string.pdf_pages_count, count), formatSize(file.bytes.size.toLong()))
        .joinToString(" · ")
    Column(Modifier.fillMaxSize().background(kit.bg).testTag("file-detail")) {
        Box(Modifier.testTag("editor-top-bar")) {
            if (editing) KitEditBar(file.name, fileStateText(file, state, dirty).ifBlank { subtitle },
                onDone = { markup.finish(); editing = false },
                onUndo = { viewModel.undoRedo(file.id, true) }, onRedo = { viewModel.undoRedo(file.id, false) },
                canUndo = file.id in state.previous, canRedo = file.id in state.following) {
                if (!markup.active) KitIconButton("pages", stringResource(R.string.pdf_pages), "pdf-pages-button", { pagesSheet = true }, enabled = count > 0)
                PhoneMenu(viewModel, file, onSaveAs = { choosing = true }, print = printable(file)) { close ->
                    KitMenuItem("info", stringResource(R.string.doc_info), "pdf-doc-info") { close(); details = true }
                    KitMenuDivider()
                }
            }
            else if (searching) {
                val focus = remember { androidx.compose.ui.focus.FocusRequester() }
                KitSearchBar(query, { query = it; hit = 0 }, stringResource(R.string.text_find), onBack = { searching = false; query = "" },
                    count = if (query.isBlank()) null else if (hits.isEmpty()) "0" else stringResource(R.string.match_of, hit.mod(hits.size) + 1, hits.size),
                    onStep = { step -> if (hits.isNotEmpty()) hit = (hit + step).mod(hits.size) },
                    fieldTag = "pdf-search-field", countTag = "pdf-search-count", nextTag = "pdf-search-next", focus = focus)
                androidx.compose.runtime.LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
            }
            else KitAppBar(file.name, subtitle, navLabel = stringResource(R.string.back), onNav = { viewModel.leave(file.id) }) {
                KitIconButton("search", stringResource(R.string.text_find), "pdf-search", { searching = true }, enabled = !info.encrypted)
                KitIconButton("pages", stringResource(R.string.pdf_pages), "pdf-pages-button", { pagesSheet = true }, enabled = count > 0)
                PhoneMenu(viewModel, file, onSaveAs = { choosing = true }, print = printable(file)) { close ->
                    KitMenuItem("info", stringResource(R.string.doc_info), "pdf-doc-info") { close(); details = true }
                    KitMenuDivider()
                }
            }
        }
        if (state.busy) LinearProgressIndicator(Modifier.fillMaxWidth().testTag("busy"))
        androidx.compose.runtime.LaunchedEffect(hits, hit) { hits.getOrNull(hit)?.let { list.scrollToItem(it.page.toInt()) } }
        // A form (mobile v3 PdfFill): Fill opens the fields.
        if (info.formFields.isNotEmpty() && !info.encrypted && !editing && !searching)
            KitBanner(stringResource(R.string.pdf_form_banner), listOf(stringResource(R.string.pdf_fill) to { filling = true }), tag = "pdf-fill-banner")
        Box(Modifier.weight(1f).fillMaxWidth()) {
            Column(Modifier.fillMaxSize()) {
                androidx.compose.runtime.CompositionLocalProvider(LocalPdfHighlights provides
                    (if (searching && hits.isNotEmpty()) PdfHighlights(hits, hit) else null)) {
                PdfViewer(viewModel, file, info, state.busy, pages, list, page.coerceIn(0, (count - 1).coerceAtLeast(0)), tools = editing,
                    markup = markup, onArtwork = { artwork = true }, phone = true)
                }
            }
            if (count > 0 && !markup.active) Text("${page + 1} / $count", Modifier.align(Alignment.BottomStart).padding(16.dp)
                .clip(RoundedCornerShape(14.dp)).background(kit.toast).padding(horizontal = 12.dp, vertical = 6.dp).testTag("pdf-page-pill"),
                color = kit.toastText, fontSize = 13.sp)
            if (!editing && !info.encrypted) KitFab("pen", stringResource(R.string.edit_office), "edit-start", { editing = true },
                Modifier.align(Alignment.BottomEnd).padding(16.dp))
        }
    }
    // A change from the sheets switches to editing, where Undo and Redo are.
    if (pagesSheet) PdfPagesSheet(viewModel, file, pages?.getOrNull(), page, onJump = { index -> pagesSheet = false; scope.launch { list.scrollToItem(index) } },
        onChanged = { editing = true }) { pagesSheet = false }
    if (filling) PdfFormSheet(viewModel, file, onChanged = { editing = true }) { filling = false }
    if (artwork) PdfArtworkSheet(viewModel, file, onPlace = if (info.editable) { png ->
        artwork = false
        markup.place(png, if (markup.active) markup.page else page)
    } else null) { artwork = false }
    if (details) KitSheet(stringResource(R.string.doc_info), "pdf-info-sheet", onDismiss = { details = false }) { PdfInfoTable(info) }
    if (choosing) SaveAsFlow(viewModel, file, 0) { choosing = false }
}

/**
 * Pages (mobile v3 PdfPages): a thumbnail grid; tap jumps to a page. Select picks pages to move earlier or later,
 * remove, or to insert another PDF after; each change is one Undo step of the file.
 */
@Composable
private fun PdfPagesSheet(viewModel: Off42ViewModel, file: OpenedFile, renderer: PdfPages?, page: Int, onJump: (Int) -> Unit,
                          onChanged: () -> Unit, onDismiss: () -> Unit) {
    val kit = LocalKit.current
    val scope = rememberCoroutineScope()
    val context = androidx.compose.ui.platform.LocalContext.current
    val unreadable = stringResource(R.string.file_unreadable)
    val info = (file.content as? FileContent.Pdf)?.info
    val editable = info?.editable == true
    var selecting by rememberSaveable(file.id) { mutableStateOf(false) }
    var selected by remember(file.id) { mutableStateOf(setOf<Int>()) }
    val count = renderer?.count ?: 0
    fun change(make: (ByteArray) -> ByteArray, after: (Set<Int>) -> Set<Int> = { emptySet() }) {
        scope.launch { if (viewModel.transformFile(file.id) { make(it.bytes) }) { selected = after(selected); onChanged() } }
    }
    fun move(step: Int) {
        if (selected.isEmpty()) return
        val order = (0 until count).toMutableList()
        val picked = selected.sorted()
        if (step < 0) { if (picked.first() == 0) return; picked.forEach { i -> java.util.Collections.swap(order, i, i - 1) } }
        else { if (picked.last() == count - 1) return; picked.reversed().forEach { i -> java.util.Collections.swap(order, i, i + 1) } }
        change({ cc.off42.mobile.pdfReorderPages(it, order.map { o -> o.toUInt() }) }) { s -> s.map { it + step }.toSet() }
    }
    val picker = androidx.activity.compose.rememberLauncherForActivityResult(androidx.activity.result.contract.ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        val at = (selected.maxOrNull()?.plus(1) ?: count).toUInt()
        scope.launch {
            val other = try { context.readPickedFile(uri) }
            catch (e: kotlinx.coroutines.CancellationException) { throw e }
            catch (_: Exception) {
                viewModel.notify(unreadable, true)
                return@launch
            }
            if (viewModel.transformFile(file.id) { cc.off42.mobile.pdfInsertPages(it.bytes, at, other) }) { selected = emptySet(); onChanged() }
        }
    }
    KitSheet(stringResource(R.string.pdf_pages), "pdf-pages-sheet", onDismiss = onDismiss, scroll = false) {
        if (editable) Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(if (selecting) stringResource(R.string.pdf_pages_selected, selected.size) else stringResource(R.string.pdf_pages_count, count),
                Modifier.weight(1f).testTag("pdf-pages-status"), color = kit.sub, fontSize = 14.sp)
            KitChip(stringResource(R.string.pdf_pages_select), selecting, "pdf-pages-select") { selecting = !selecting; selected = emptySet() }
        }
        if (renderer != null) LazyVerticalGrid(GridCells.Adaptive(104.dp), Modifier.fillMaxWidth().heightIn(max = 460.dp),
            contentPadding = PaddingValues(4.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            items(renderer.count) { index ->
                val chosen = if (selecting) index in selected else index == page
                Column(Modifier.clip(RoundedCornerShape(10.dp)).background(if (chosen) kit.on else kit.bg)
                    .clickable {
                        if (selecting) selected = if (index in selected) selected - index else selected + index else onJump(index)
                    }.padding(6.dp).testTag("pdf-thumb-$index"),
                    horizontalAlignment = Alignment.CenterHorizontally) {
                    PdfPage(renderer, index, maxWidth = 96.dp)
                    Text("${index + 1}", Modifier.padding(top = 4.dp), color = if (chosen) kit.onText else kit.sub, fontSize = 12.sp)
                }
            }
        }
        if (editable && selecting) {
            val some = selected.isNotEmpty()
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
                KitTool("moveUp", stringResource(R.string.pdf_pages_earlier), "pdf-pages-earlier", enabled = some && 0 !in selected) { move(-1) }
                KitTool("moveDown", stringResource(R.string.pdf_pages_later), "pdf-pages-later", enabled = some && (count - 1) !in selected) { move(1) }
                KitTool("pageAdd", stringResource(R.string.pdf_pages_insert), "pdf-pages-insert") { picker.launch(arrayOf("application/pdf")) }
                KitTool("trash", stringResource(R.string.pdf_pages_delete), "pdf-pages-delete", enabled = some && selected.size < count) {
                    change({ cc.off42.mobile.pdfDeletePages(it, selected.sorted().map { i -> i.toUInt() }) })
                }
            }
        }
    }
}

/**
 * Fill form (mobile v3 PdfFill): the engine's fields (text, check box, radio, choice) by name; Apply writes them as
 * one Undo step, with appearances regenerated and the fields kept live.
 */
@Composable
private fun PdfFormSheet(viewModel: Off42ViewModel, file: OpenedFile, onChanged: () -> Unit, onDismiss: () -> Unit) {
    val scope = rememberCoroutineScope()
    val widgets by androidx.compose.runtime.produceState<List<cc.off42.mobile.PdfFormWidget>?>(null, file.version) {
        value = runCatching { cc.off42.office.engine { cc.off42.mobile.pdfFormFields(file.bytes) } }.getOrDefault(emptyList())
    }
    val fields = widgets?.groupBy { it.name }?.toList().orEmpty()
    val values = remember(file.version) { androidx.compose.runtime.mutableStateMapOf<String, String>() }
    fun value(name: String, original: String) = values[name] ?: original
    KitSheet(stringResource(R.string.pdf_fill), "pdf-form-sheet", onDismiss = onDismiss,
        primary = stringResource(R.string.pdf_form_apply) to {
            val changed = fields.mapNotNull { (name, ws) ->
                values[name]?.takeIf { it != ws.first().value }?.let { cc.off42.mobile.PdfFieldValue(name, it) }
            }
            scope.launch {
                if (changed.isEmpty()) onDismiss()
                else if (viewModel.transformFile(file.id) { cc.off42.mobile.pdfSetFormFields(it.bytes, changed) }) { onChanged(); onDismiss() }
            }
        }, primaryTag = "pdf-form-apply") {
        if (widgets == null) LinearProgressIndicator(Modifier.fillMaxWidth())
        fields.forEachIndexed { index, (name, ws) ->
            val first = ws.first()
            when (first.kind) {
                "checkbox" -> {
                    val on = first.options.firstOrNull() ?: "Yes"
                    val checked = value(name, first.value).let { it != "Off" && it.isNotEmpty() }
                    KitSheetRow("check", name, "pdf-field-$index", trailing = {
                        KitSwitch(checked, "pdf-field-$index-switch") { values[name] = if (it) on else "Off" }
                    }) { values[name] = if (checked) "Off" else on }
                }
                "radio" -> {
                    KitLabel(name)
                    KitChoices(ws.mapNotNull { it.options.firstOrNull() }.distinct(), value(name, first.value), { it }, { "pdf-field-$index-$it" }) { values[name] = it }
                }
                "choice", "multi-choice" -> {
                    KitLabel(name)
                    KitChoices(first.options, value(name, first.value), { it }, { "pdf-field-$index-$it" }) { values[name] = it }
                }
                else -> KitField(value(name, first.value), { values[name] = it }, "pdf-field-$index", name, singleLine = !first.multiline)
            }
        }
    }
}
