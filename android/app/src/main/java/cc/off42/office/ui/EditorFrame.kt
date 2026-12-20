package cc.off42.office.ui

import androidx.compose.foundation.layout.height
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.layout.widthIn
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.horizontalScroll
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconToggleButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import cc.off42.mobile.FileKind
import cc.off42.mobile.saveFormats
import cc.off42.office.FileContent
import cc.off42.office.Location
import cc.off42.office.Off42ViewModel
import cc.off42.office.OpenedFile
import cc.off42.office.Place
import cc.off42.office.R
import cc.off42.office.UiState
import cc.off42.office.documentSaveFormats
import cc.off42.office.officeSaveFormats
import kotlinx.coroutines.launch
import androidx.compose.foundation.background
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.derivedStateOf
import cc.off42.mobile.presentationPdf
import cc.off42.office.DocumentView
import cc.off42.office.autoSumFormula
import cc.off42.office.cellPosition
import cc.off42.office.documentPdfFor
import cc.off42.office.engine
import cc.off42.office.ui.theme.LocalPaper

/** True in the tablet frame (Mac layout: panels beside the file); false on phones (bottom panels). */
val LocalWideLayout = androidx.compose.runtime.staticCompositionLocalOf { false }

/** "Google Drive", "Downloads", "On this device", a folder name, or another provider's name. */
@Composable
fun locationName(location: Location?): String? = when (location?.place) {
    null -> null
    Place.APP -> stringResource(R.string.place_device)
    Place.DRIVE -> stringResource(R.string.place_drive)
    Place.DOWNLOADS -> stringResource(R.string.place_downloads)
    Place.DEVICE -> location.folder ?: stringResource(R.string.place_device)
    Place.OTHER -> location.folder
}

/**
 * The file state under the title (approved: "Saved · iCloud", "Edited"): saved files say where they are, files
 * that cannot be saved in place say so ("Read only") until Save As.
 */
@Composable
fun fileStateText(file: OpenedFile, state: UiState, dirty: Boolean): String {
    val id = file.id
    val changed = dirty || state.savedVersions[id] != file.version
    val where = locationName(state.places[id])
    val status = when {
        id in state.saveFailed -> stringResource(R.string.state_not_saved)
        id in state.inPlace && (id in state.saving || changed) -> stringResource(R.string.state_saving)
        id in state.inPlace -> stringResource(R.string.state_saved)
        changed -> stringResource(R.string.state_edited)
        else -> stringResource(R.string.state_read_only)
    }
    return if (where != null) "$status · $where" else status
}

/**
 * The editor's top bar (approved page 12): back, file name with its state, then Undo, Redo, Share and the settings
 * panel (inspector), and a menu with Save As… and Close. Every target is 48 dp.
 */
@Composable
fun EditorTopBar(
    viewModel: Off42ViewModel,
    file: OpenedFile,
    state: UiState,
    inspectorOpen: Boolean,
    onInspector: (() -> Unit)?,
    onSaveAs: () -> Unit,
) {
    val share = rememberShare()
    val scope = rememberCoroutineScope()
    val dirty = viewModel.editorDirty(file.id)
    val readOnly = (file.content as? FileContent.Spreadsheet)?.workbook?.readOnly == true || file.content == null
    Surface(tonalElevation = 2.dp, modifier = Modifier.testTag("editor-top-bar")) {
        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = { viewModel.leave(file.id) }, modifier = Modifier.testTag("back")) {
                Icon(SuiteIcons.named("back"), contentDescription = stringResource(R.string.back))
            }
            Column(Modifier.weight(1f).padding(horizontal = 4.dp)) {
                Text(file.name, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold,
                    maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.testTag("file-title"))
                Text(fileStateText(file, state, dirty), style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.testTag("file-state"))
            }
            if (!readOnly) {
                IconButton(onClick = { viewModel.undoRedo(file.id, true) }, enabled = dirty || file.id in state.previous,
                    modifier = Modifier.testTag("undo")) {
                    Icon(SuiteIcons.named("undo"), stringResource(R.string.editor_undo))
                }
                IconButton(onClick = { viewModel.undoRedo(file.id, false) }, enabled = !dirty && file.id in state.following,
                    modifier = Modifier.testTag("redo")) {
                    Icon(SuiteIcons.named("redo"), stringResource(R.string.editor_redo))
                }
            }
            // Share opens a menu: send the file, or Save As… (which converts; there is no Export). Back closes.
            var menu by remember { mutableStateOf(false) }
            Box {
                IconButton(onClick = { menu = true }, modifier = Modifier.testTag("share")) {
                    Icon(SuiteIcons.named("share"), stringResource(R.string.share))
                }
                DropdownMenu(menu, onDismissRequest = { menu = false }) {
                    DropdownMenuItem(text = { Text(stringResource(R.string.share)) },
                        leadingIcon = { Icon(SuiteIcons.named("share"), null) },
                        onClick = {
                            menu = false
                            scope.launch {
                                viewModel.flushEdits(file.id)
                                val current = viewModel.state.value.files.firstOrNull { it.id == file.id } ?: return@launch
                                share(current.name, cc.off42.mobile.mimeType(current.extension), current.bytes)
                            }
                        }, modifier = Modifier.testTag("share-file"))
                    DropdownMenuItem(text = { Text(stringResource(R.string.save_as_dialog)) },
                        leadingIcon = { Icon(SuiteIcons.named("download"), null) },
                        onClick = { menu = false; scope.launch { viewModel.flushEdits(file.id); onSaveAs() } },
                        modifier = Modifier.testTag("save-as"))
                }
            }
            if (onInspector != null) IconToggleButton(inspectorOpen, { onInspector() }, modifier = Modifier.testTag("inspector")) {
                Icon(SuiteIcons.named("inspector"), stringResource(R.string.inspector_show))
            }
        }
    }
}

/**
 * The tablet frame's single bar (mobile v3 TabDoc, TabXls, TabPpt), 64 dp at touch sizes: Back, the sidebar switch,
 * the file and its state, Undo/Redo, the file's [tools] as 48 dp icons, Share (Send, Save As…, Print), the
 * inspector switch and, for a deck, Play.
 */
@Composable
fun TabletBar(viewModel: Off42ViewModel, file: OpenedFile, state: UiState, sidebar: Boolean?, onSidebar: () -> Unit, inspectorOpen: Boolean,
              onInspector: (() -> Unit)?, onSaveAs: () -> Unit, onPlay: (() -> Unit)?, tools: @Composable RowScope.() -> Unit) {
    val kit = cc.off42.office.ui.theme.LocalKit.current
    val dirty = viewModel.editorDirty(file.id)
    val readOnly = (file.content as? FileContent.Spreadsheet)?.workbook?.readOnly == true || file.content == null
    Column(Modifier.fillMaxWidth().background(kit.bg).testTag("editor-top-bar")) {
        Row(Modifier.fillMaxWidth().height(64.dp).padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            KitIconButton("back", stringResource(R.string.back), "back", { viewModel.leave(file.id) })
            if (sidebar != null) Box(Modifier.clip(RoundedCornerShape(12.dp)).background(if (sidebar) kit.on else Color.Transparent)) {
                KitIconButton("sidebar", stringResource(R.string.sidebar_show), "sidebar", onSidebar, tint = if (sidebar) kit.onText else kit.text)
            }
            Column(Modifier.widthIn(max = 240.dp).padding(horizontal = 8.dp)) {
                Text(file.name, fontSize = 17.sp, fontWeight = FontWeight.Medium, color = kit.text, maxLines = 1,
                    overflow = TextOverflow.Ellipsis, modifier = Modifier.testTag("file-title"))
                Text(fileStateText(file, state, dirty), fontSize = 12.sp, color = kit.sub, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.testTag("file-state"))
            }
            if (!readOnly) {
                KitIconButton("undo", stringResource(R.string.editor_undo), "undo", { viewModel.undoRedo(file.id, true) },
                    enabled = dirty || file.id in state.previous)
                KitIconButton("redo", stringResource(R.string.editor_redo), "redo", { viewModel.undoRedo(file.id, false) },
                    enabled = !dirty && file.id in state.following)
            }
            KitToolDivider()
            Row(Modifier.weight(1f).horizontalScroll(rememberScrollState()).testTag("editor-toolbar"),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                CompositionLocalProvider(LocalCompactTools provides true) { tools() }
            }
            PhoneMenu(viewModel, file, onSaveAs = onSaveAs, print = printable(file))
            if (onInspector != null) Box(Modifier.clip(RoundedCornerShape(12.dp)).background(if (inspectorOpen) kit.on else Color.Transparent)) {
                KitIconButton("inspector", stringResource(R.string.inspector_show), "inspector", onInspector,
                    tint = if (inspectorOpen) kit.onText else kit.text)
            }
            if (onPlay != null) KitPrimaryButton(stringResource(R.string.ppt_play), "tab-play", onPlay, Modifier.padding(start = 8.dp))
        }
        HorizontalDivider(color = kit.line)
    }
}

/**
 * Selection settings (approved inspector pattern, page 3 and 12): on a tablet a 272 dp panel at the right edge;
 * on a phone a half-height bottom panel that applies every change at once and closes with Done.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun InspectorSheet(title: String, onDone: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    ModalBottomSheet(onDismissRequest = onDone, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = false),
        modifier = Modifier.testTag("inspector-sheet")) {
        Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(title, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
            TextButton(onClick = onDone, modifier = Modifier.testTag("inspector-done")) {
                Text(stringResource(R.string.done), fontWeight = FontWeight.SemiBold)
            }
        }
        Column(Modifier.fillMaxWidth().imePadding().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp)
            .padding(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(12.dp), content = content)
    }
}

@Composable
fun InspectorPanel(title: String, content: @Composable ColumnScope.() -> Unit) {
    // Tablet frame (mobile v3): a 340 dp panel at touch sizes on the kit's sheet colour.
    val kit = cc.off42.office.ui.theme.LocalKit.current
    Surface(color = kit.sheet, contentColor = kit.text, modifier = Modifier.width(340.dp).fillMaxHeight().testTag("inspector-panel")) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp, vertical = 16.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Text(title, fontSize = 18.sp, fontWeight = FontWeight.SemiBold, color = kit.text)
            content()
        }
    }
}

/** A status bar along the bottom of an editor: position and counters on the left. */
@Composable
fun EditorStatusBar(text: String, textTag: String? = null, trailing: @Composable () -> Unit = {}) {
    val kit = cc.off42.office.ui.theme.LocalKit.current
    Surface(color = kit.bar, modifier = Modifier.fillMaxWidth().testTag("editor-status-bar")) {
        Row(Modifier.heightIn(min = 40.dp).padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(text, Modifier.weight(1f).padding(vertical = 8.dp).then(if (textTag != null) Modifier.testTag(textTag) else Modifier),
                fontSize = 13.sp, color = kit.sub, maxLines = 1, overflow = TextOverflow.Ellipsis)
            trailing()
        }
    }
}

/** Save As choices besides formats: a workbook's PDF of every sheet and a sheet's values as CSV. */
const val SAVE_PDF_ALL = "pdf-all"
const val SAVE_VALUES_CSV = "values-csv"

/** The Save As… formats of [file]: Save As converts (there is no Export). */
fun saveChoices(file: OpenedFile): List<String> = when (file.kind) {
    FileKind.DOCUMENT -> documentSaveFormats(file.extension, saveFormats(file.kind))
    FileKind.SPREADSHEET -> {
        val book = (file.content as? FileContent.Spreadsheet)?.workbook
        val formats = officeSaveFormats(if (book?.readOnly == true) emptyList() else saveFormats(file.kind))
        formats + listOfNotNull(SAVE_PDF_ALL.takeIf { (book?.sheets?.size ?: 0) > 1 }, SAVE_VALUES_CSV)
    }
    FileKind.PRESENTATION -> officeSaveFormats(saveFormats(file.kind))
    FileKind.IMAGE -> (listOf(file.extension.lowercase()).filter { it in saveFormats(FileKind.IMAGE) } + saveFormats(FileKind.IMAGE)).distinct()
    FileKind.PDF -> listOf("pdf")
}

/**
 * The whole editor. Phone: top bar, the file, its tools at the bottom and the inspector as a bottom sheet. Tablet
 * (the Mac frame, approved page 12): top bar, toolbar, the pages/slides/sheets in a sidebar on the left, the file,
 * the inspector on the right and the status bar.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun EditorScreen(viewModel: Off42ViewModel, file: OpenedFile, state: UiState, wide: Boolean) {
    // Phones (compact and medium width): Word, OpenDocument and RTF files open in the mobile reader/editor.
    if (!wide && file.content is FileContent.Document && cc.off42.office.typesOnPage(file.extension)) {
        DocPhoneScreen(viewModel, file, state)
        return
    }
    // Phones: PDF files open in the mobile PDF screen (reading first, Edit for the tools).
    if (!wide && file.content is FileContent.Pdf) {
        PdfPhoneScreen(viewModel, file, state)
        return
    }
    // Phones: pictures open in the mobile photo viewer (on black; Edit, Text, Info).
    if (!wide && file.content is FileContent.Image) {
        ImgPhoneScreen(viewModel, file, state)
        return
    }
    // Phones: presentations open in the mobile slides screen (overview first, Edit, Play and Presenter view).
    if (!wide && file.content is FileContent.Presentation) {
        PptPhoneScreen(viewModel, file, state)
        return
    }
    // Phones: Markdown, HTML and text files open in the mobile text screen (reading first, Preview/Text).
    if (!wide && (file.content is FileContent.Markup || file.content is FileContent.Text)) {
        TextPhoneScreen(viewModel, file, state)
        return
    }
    var selectedIndex by rememberSaveable(file.id) { mutableIntStateOf(0) }
    var cell by rememberSaveable(file.id) { mutableStateOf("A1") }
    val content = file.content
    val maxIndex = when (content) {
        is FileContent.Presentation -> content.slides.lastIndex
        is FileContent.Spreadsheet -> content.workbook.sheets.lastIndex
        else -> 0
    }
    val current = selectedIndex.coerceIn(0, maxIndex.coerceAtLeast(0))
    // Tablets show the inspector and the sidebar by default (the Mac frame); phones open the inspector when asked.
    var inspector by rememberSaveable(file.id, wide) { mutableStateOf(wide) }
    var sidebar by rememberSaveable(file.id) { mutableStateOf(true) }
    var choosing by rememberSaveable(file.id) { mutableStateOf(false) }
    var artwork by rememberSaveable(file.id) { mutableStateOf(false) }
    var playing by rememberSaveable(file.id) { mutableStateOf(false) }
    val markup = remember(file.id) { PdfMarkupState() }
    val scope = rememberCoroutineScope()
    BackHandler { viewModel.leave(file.id) }
    if (state.editingId == file.id) OfficeEditor(viewModel, file, state.editIndex, state.editAddress)

    // Pages and slides drawn by the engine (shared by the view and the sidebar).
    val documentView = rememberDocumentView(file)
    val pagesList = rememberLazyListState()
    val showSidebar = wide && sidebar
    val documentPages = rememberEnginePages(file, content is FileContent.Document &&
        (documentView.value == DocumentView.PAGES || showSidebar)) { documentPdfFor(it) }
    val slidePages = rememberEnginePages(file, content is FileContent.Presentation) {
        presentationPdf(it.bytes, it.extension, """{"hidden": true}""")
    }
    val pdfPages = if (content is FileContent.Pdf) rememberPdfPages(file.id, file.bytes) else null
    val pdfPage by remember(pagesList) { derivedStateOf { pagesList.firstVisibleItemIndex } }
    val sidebarKind = when (content) {
        is FileContent.Document, is FileContent.Presentation, is FileContent.Spreadsheet -> true
        is FileContent.Pdf -> !content.info.encrypted
        else -> false
    }

    val resources = androidx.compose.ui.platform.LocalResources.current
    val title = inspectorTitle(file, current, cell)
    val hasInspector = title != null
    val pageFormat = remember(file.id) { mutableStateOf<PageFormatHandle?>(null) }
    CompositionLocalProvider(LocalPageFormat provides pageFormat.takeIf { wide }) {
    Column(Modifier.fillMaxSize().testTag("file-detail")) {
        // The tablet frame (mobile v3 TabDoc/TabXls/TabPpt): one bar with the sidebar switch, the file, Undo/Redo,
        // the tools, Share, the inspector switch (and Play for a deck).
        if (wide) TabletBar(viewModel, file, state, sidebar = sidebar.takeIf { sidebarKind }, onSidebar = { sidebar = !sidebar },
            inspectorOpen = inspector, onInspector = if (hasInspector) { { inspector = !inspector } } else null,
            onSaveAs = { choosing = true }, onPlay = if (content is FileContent.Presentation) { { playing = true } } else null) {
            if (content != null && content !is FileContent.Markup && content !is FileContent.Text) {
                EditorTools(viewModel, file, state, current, cell, pdfPage, markup) { artwork = true }
            }
        }
        // Phones: a spreadsheet's Format is the first tool under the grid (mobile v3), not a bar button.
        else PhoneEditorBar(viewModel, file, state, onInspector = if (hasInspector && content !is FileContent.Spreadsheet) { { inspector = !inspector } } else null,
            onSaveAs = { choosing = true })
        if (state.busy) LinearProgressIndicator(Modifier.fillMaxWidth().testTag("busy"))
        Row(Modifier.weight(1f).fillMaxWidth()) {
            if (showSidebar && sidebarKind) {
                when (content) {
                    is FileContent.Document -> {
                        val count = documentPages.pages?.count ?: 0
                        val first by remember(pagesList) { derivedStateOf { pagesList.firstVisibleItemIndex } }
                        PageSidebar(documentPages.pages, count, first, { resources.getString(R.string.pdf_page, it + 1, count) }, "page-sidebar") { index ->
                            documentView.value = DocumentView.PAGES
                            scope.launch { pagesList.animateScrollToItem(index) }
                        }
                    }
                    is FileContent.Presentation -> PageSidebar(slidePages.pages?.takeIf { it.count == content.slides.size },
                        content.slides.size, current, { resources.getString(R.string.slide_number, it + 1) }, "slide-sidebar") { selectedIndex = it }
                    is FileContent.Spreadsheet -> SheetSidebar(content.workbook.sheets.map { it.name }, current) { selectedIndex = it }
                    is FileContent.Pdf -> {
                        val pages = pdfPages?.getOrNull()
                        val count = pages?.count ?: content.info.pages.toInt()
                        PageSidebar(pages, count, pdfPage, { resources.getString(R.string.pdf_page, it + 1, count) }, "page-sidebar") { index ->
                            scope.launch { pagesList.animateScrollToItem(index) }
                        }
                    }
                    else -> Unit
                }
                VerticalDivider()
            }
            Column(Modifier.weight(1f).fillMaxHeight()) {
                when (content) {
                    null -> ErrorText(file.error ?: "", Modifier.padding(16.dp))
                    is FileContent.Document -> DocumentViewer(file, content, documentView, documentPages, pagesList, viewModel)
                    is FileContent.Markup -> MarkupViewer(viewModel, file, content, state)
                    is FileContent.Text -> TextFileViewer(viewModel, file, content, state)
                    is FileContent.Spreadsheet -> SpreadsheetViewer(viewModel, file, content.workbook, current, cell,
                        selectCell = { cell = it }, openSettings = { inspector = true }) { selectedIndex = it }
                    is FileContent.Presentation -> PresentationViewer(file, content.slides, current, slidePages, wide, pagesList) { selectedIndex = it }
                    is FileContent.Image -> {
                        PngImage(content.png, file.name, Modifier.weight(1f).fillMaxWidth().background(LocalPaper.current.desk), checker = true)
                        if (!wide) ImageTools(viewModel, file, state.busy)
                        // Tablet frame: the status bar with the format and size, and the provenance badge (opens the inspector).
                        else {
                            val provenance = rememberProvenance(viewModel, file)
                            EditorStatusBar(listOf(file.extension.uppercase(), formatSize(file.bytes.size.toLong())).joinToString(" · ")) {
                                ProvenanceBadge(provenance, onClick = { inspector = true })
                            }
                        }
                    }
                    is FileContent.Pdf -> PdfViewer(viewModel, file, content.info, state.busy, pdfPages, pagesList,
                        pdfPage.coerceIn(0, (content.info.pages.toInt() - 1).coerceAtLeast(0)), tools = !wide, markup = markup) { artwork = true }
                }
            }
            if (wide && inspector && title != null) {
                VerticalDivider()
                InspectorPanel(title) { InspectorContent(viewModel, file, state, current, cell) }
            }
        }
    }
    }
    if (!wide && inspector && title != null) {
        InspectorSheet(title, onDone = { inspector = false }) { InspectorContent(viewModel, file, state, current, cell) }
    }
    if (artwork) PdfArtworkSheet(viewModel, file, onPlace = if ((content as? FileContent.Pdf)?.info?.editable == true) { png ->
        artwork = false
        markup.place(png, if (markup.active) markup.page else pdfPage)
    } else null) { artwork = false }
    if (choosing) SaveAsFlow(viewModel, file, current) { choosing = false }
    if (playing && content is FileContent.Presentation) {
        val resources2 = androidx.compose.ui.platform.LocalResources.current
        SlideShow(file, content.slides, slidePages.pages?.takeIf { it.count == content.slides.size },
            { resources2.getString(R.string.slide_number, it + 1) }, current, presenter = false) { playing = false }
    }
}

/** Save As…: the formats of [file] (Save As converts; there is no Export); [current] is the sheet for one-sheet formats. */
@Composable
fun SaveAsFlow(viewModel: Off42ViewModel, file: OpenedFile, current: Int, onDone: () -> Unit) {
    val choices = saveChoices(file)
    SaveAsDialog(file.name, file.extension, choices, onDismiss = onDone,
        credentials = viewModel.cachedProvenance(file)?.hasAny() == true) { choice, stem, options ->
        onDone()
        val latest = viewModel.state.value.files.firstOrNull { it.id == file.id } ?: return@SaveAsDialog
        when (choice) {
            SAVE_PDF_ALL -> viewModel.saveAs(latest, "pdf", sheet = null, stem = stem, pdfOptions = options)
            SAVE_VALUES_CSV -> (latest.content as? FileContent.Spreadsheet)?.workbook?.sheets?.getOrNull(current)?.let {
                viewModel.saveSheetValues(latest, current, it.name)
            }
            else -> viewModel.saveAs(latest, choice, sheet = if (latest.kind == FileKind.SPREADSHEET) current else null, stem = stem, pdfOptions = options)
        }
    }
}

/** What Print sends to the system print dialog for [file] (the same PDF as Save As PDF), or null. */
fun printable(file: OpenedFile): (suspend (OpenedFile) -> ByteArray)? = when (file.content) {
    is FileContent.Document, is FileContent.Markup, is FileContent.Text -> { f -> engine { documentPdfFor(f) } }
    is FileContent.Spreadsheet -> { f -> engine { cc.off42.mobile.spreadsheetPdf(f.bytes, f.extension, cc.off42.office.spreadsheetPdfOptions(null)) } }
    is FileContent.Presentation -> { f -> engine { presentationPdf(f.bytes, f.extension, """{"hidden": false}""") } }
    is FileContent.Pdf -> if ((file.content as FileContent.Pdf).info.encrypted) null else { f -> f.bytes }
    else -> null
}

/** The phone editor's bar (mobile v2): back, title and state, Undo, Redo, the settings sheet and the ⋮ menu. */
@Composable
private fun PhoneEditorBar(viewModel: Off42ViewModel, file: OpenedFile, state: UiState, onInspector: (() -> Unit)?, onSaveAs: () -> Unit) {
    val dirty = viewModel.editorDirty(file.id)
    val readOnly = (file.content as? FileContent.Spreadsheet)?.workbook?.readOnly == true || file.content == null
    PhoneTopBar(file.name, fileStateText(file, state, dirty), "back", stringResource(R.string.back), "back", onLeading = { viewModel.leave(file.id) }) {
        if (!readOnly) {
            IconButton(onClick = { viewModel.undoRedo(file.id, true) }, enabled = dirty || file.id in state.previous,
                modifier = Modifier.testTag("undo")) { Icon(SuiteIcons.named("undo"), stringResource(R.string.editor_undo)) }
            IconButton(onClick = { viewModel.undoRedo(file.id, false) }, enabled = !dirty && file.id in state.following,
                modifier = Modifier.testTag("redo")) { Icon(SuiteIcons.named("redo"), stringResource(R.string.editor_redo)) }
        }
        if (onInspector != null) IconButton(onClick = onInspector, modifier = Modifier.testTag("inspector")) {
            Icon(SuiteIcons.named("textFormat"), stringResource(R.string.inspector_show))
        }
        PhoneMenu(viewModel, file, onSaveAs = onSaveAs, print = printable(file))
    }
}

/** The tablet toolbar's tools for the open file (on a phone these sit at the bottom or in the inspector). */
@Composable
private fun EditorTools(viewModel: Off42ViewModel, file: OpenedFile, state: UiState, current: Int, cell: String, pdfPage: Int,
                        markup: PdfMarkupState, onArtwork: () -> Unit) {
    val busy = state.busy
    when (val content = file.content) {
        is FileContent.Document -> {
            // Typing on the page (Continuous view): style, B I U, alignment and lists in the bar (mobile v3 TabDoc).
            LocalPageFormat.current?.value?.let { handle ->
                FormatBar(handle.typing, handle.editable, handle.run)
                KitToolDivider()
            }
            if (cc.off42.office.savesInOwnFormat(file.extension)) {
                ToolButton("pen", stringResource(R.string.edit_office), "edit-file") { viewModel.edit(file.id, 0) }
            }
        }
        is FileContent.Spreadsheet -> if (!content.workbook.readOnly) {
            val sheet = content.workbook.sheets.getOrNull(current)
            val position = cellPosition(cell)
            val sum = if (sheet != null && position != null) autoSumFormula(sheet.cells, position.first, position.second) else null
            ToolButton("sum", stringResource(R.string.sheet_autosum), "autosum", enabled = sum != null && !busy) {
                if (sum != null) viewModel.setCell(file, current, cell, sum)
            }
            ToolButton("eraser", stringResource(R.string.cell_clear), "clear-cell", enabled = !busy) {
                viewModel.setCell(file, current, cell, "")
            }
        }
        is FileContent.Presentation -> ToolButton("slideAdd", stringResource(R.string.editor_add_slide), "toolbar-add-slide", enabled = !busy) {
            viewModel.edit(file.id, content.slides.size)
        }
        is FileContent.Pdf -> if (!content.info.encrypted) {
            if (content.info.editable) {
                ToolButton("rotate", stringResource(R.string.image_rotate), "pdf-rotate-$pdfPage", enabled = !busy) {
                    viewModel.editPdfPage(file, pdfPage, false)
                }
                ToolButton("pageRemove", stringResource(R.string.pdf_extract_page), "pdf-extract-$pdfPage", enabled = !busy) {
                    viewModel.editPdfPage(file, pdfPage, true)
                }
            }
            if (content.info.editable) PdfMarkupTools(markup, if (markup.active) markup.page else pdfPage, enabled = !busy)
            ToolButton("sign", stringResource(R.string.section_marks), "pdf-artwork", onClick = onArtwork)
        }
        is FileContent.Image -> {
            ToolButton("rotateLeft", stringResource(R.string.image_rotate_left), "image-rotate-left", enabled = !busy) {
                viewModel.transformImage(file, "rotate_left")
            }
            ToolButton("rotate", stringResource(R.string.image_rotate), "image-rotate", enabled = !busy) {
                viewModel.transformImage(file, "rotate")
            }
            ToolButton("flip", stringResource(R.string.image_flip), "image-flip", enabled = !busy) {
                viewModel.transformImage(file, "flip")
            }
            ToolButton("flip", stringResource(R.string.image_flip_vertical), "image-flip-vertical", enabled = !busy) {
                viewModel.transformImage(file, "flip_vertical")
            }
        }
        else -> Unit
    }
}

/** The inspector's heading for the current selection, or null when the file has no settings to show. */
@Composable
private fun inspectorTitle(file: OpenedFile, index: Int, cell: String): String? = when (file.content) {
    is FileContent.Spreadsheet -> stringResource(R.string.editor_cell, cell)
    is FileContent.Presentation -> stringResource(R.string.slide_number, index + 1)
    is FileContent.Image -> stringResource(R.string.inspector_image)
    is FileContent.Pdf -> stringResource(R.string.inspector_document)
    is FileContent.Document -> stringResource(R.string.inspector_document)
    else -> null
}

@Composable
private fun ColumnScope.InspectorContent(viewModel: Off42ViewModel, file: OpenedFile, state: UiState, index: Int, cell: String) {
    when (val content = file.content) {
        is FileContent.Spreadsheet -> CellSettings(viewModel, file, content.workbook, index, cell)
        is FileContent.Presentation -> SlideSettings(viewModel, file, index, content.slides.size)
        is FileContent.Image -> {
            InspectorRow(stringResource(R.string.save_format), file.extension.uppercase())
            val size = remember(content.png) {
                val options = android.graphics.BitmapFactory.Options().apply { inJustDecodeBounds = true }
                android.graphics.BitmapFactory.decodeByteArray(content.png, 0, content.png.size, options)
                options.outWidth to options.outHeight
            }
            if (size.first > 0) InspectorRow(stringResource(R.string.image_size), "${size.first} × ${size.second} px")
            ProvenanceSection(rememberProvenance(viewModel, file))
        }
        is FileContent.Pdf -> PdfInfoTable(content.info)
        is FileContent.Document -> {
            // Tablet (mobile v3 TabDoc): Text / Paragraph from the phone's Format sheet, then the Document details.
            val wideFrame = LocalWideLayout.current
            var picked by rememberSaveable(file.id) { mutableStateOf(0) }
            val tab = if (wideFrame) picked else 2
            if (wideFrame) {
                KitTabs(listOf(stringResource(R.string.fmt_text), stringResource(R.string.paragraph), stringResource(R.string.inspector_document)),
                    tab, listOf("inspector-tab-text", "inspector-tab-paragraph", "inspector-tab-document"), { picked = it })
            }
            if (tab < 2) {
                val handle = LocalPageFormat.current?.value
                if (handle != null && handle.editable) FormatContents(handle.typing, handle.run, tab)
                else Text(stringResource(R.string.doc_format_hint), Modifier.testTag("inspector-format-hint"),
                    color = cc.off42.office.ui.theme.LocalKit.current.sub, fontSize = 14.sp)
                return
            }
            val info = content.info
            InspectorRow(stringResource(R.string.save_format), formatName(file.extension))
            Text(stringResource(R.string.doc_stats, info.words.toString(), info.characters.toString(), info.paragraphs.toString()),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (cc.off42.office.savesInOwnFormat(file.extension)) FilledTonalButton(onClick = { viewModel.edit(file.id, 0) },
                modifier = Modifier.testTag("edit-file")) { Text(stringResource(R.string.edit_office)) }
        }
        else -> Unit
    }
}

@Composable
fun InspectorRow(label: String, value: String) {
    Row(Modifier.fillMaxWidth().heightIn(min = 40.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        Text(value, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    HorizontalDivider()
}

/** Rotate and flip: under the picture on a phone, in the inspector on a tablet. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ImageTools(viewModel: Off42ViewModel, file: OpenedFile, busy: Boolean) {
    FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
        IconButton(enabled = !busy, onClick = { viewModel.transformImage(file, "rotate_left") }) {
            Icon(SuiteIcons.named("rotateLeft"), stringResource(R.string.image_rotate_left))
        }
        IconButton(enabled = !busy, onClick = { viewModel.transformImage(file, "rotate") }) {
            Icon(SuiteIcons.named("rotate"), stringResource(R.string.image_rotate))
        }
        IconButton(enabled = !busy, onClick = { viewModel.transformImage(file, "flip") }) {
            Icon(SuiteIcons.named("flip"), stringResource(R.string.image_flip))
        }
        IconButton(enabled = !busy, onClick = { viewModel.transformImage(file, "flip_vertical") }) {
            Icon(SuiteIcons.named("flip"), stringResource(R.string.image_flip_vertical), Modifier.rotate(90f))
        }
    }
    Spacer(Modifier.padding(2.dp))
}
