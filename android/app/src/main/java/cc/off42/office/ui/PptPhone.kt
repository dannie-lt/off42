package cc.off42.office.ui

import cc.off42.office.readPickedFile

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import cc.off42.mobile.presentationPdf
import cc.off42.office.FileContent
import cc.off42.office.OpenedFile
import cc.off42.office.Off42ViewModel
import cc.off42.office.R
import cc.off42.office.UiState
import cc.off42.office.ui.theme.LocalKit
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * PPT42 on a phone (mobile v3 PptOverview, PptEdit, PptText, PptShow, PptPresenter): the selected slide large over
 * a grid of all slides for reading; Edit adds the slide strip and tools; Play runs the show full screen and
 * Presenter view shows the notes and the next slide. Edit changes the slide's text and notes, adds, duplicates,
 * moves, hides and removes slides, inserts shapes, charts and pictures, sets the layout and theme, and formats and
 * places objects (PresentationSession; each change one Undo step).
 */
@Composable
fun PptPhoneScreen(viewModel: Off42ViewModel, file: OpenedFile, state: UiState) {
    val kit = LocalKit.current
    val slides = (file.content as FileContent.Presentation).slides
    var current by rememberSaveable(file.id) { mutableIntStateOf(0) }
    var editing by rememberSaveable(file.id) { mutableStateOf(false) }
    var textSheet by rememberSaveable(file.id) { mutableStateOf(false) }
    var show by rememberSaveable(file.id) { mutableStateOf<Boolean?>(null) } // false: show, true: presenter view
    var choosing by rememberSaveable(file.id) { mutableStateOf(false) }
    val index = current.coerceIn(0, (slides.size - 1).coerceAtLeast(0))
    val rendered = rememberEnginePages(file, true) { presentationPdf(it.bytes, it.extension, """{"hidden": true}""") }
    val pages = rendered.pages?.takeIf { it.count == slides.size }
    val dirty = viewModel.editorDirty(file.id)
    var sheet by rememberSaveable(file.id) { mutableStateOf<String?>(null) }
    val scope = androidx.compose.runtime.rememberCoroutineScope()
    val context = androidx.compose.ui.platform.LocalContext.current
    val unreadable = stringResource(R.string.file_unreadable)
    val deck: (String, ByteArray) -> Unit = { command, media -> scope.launch { viewModel.deckCommand(file.id, command, media) } }
    val picture = androidx.activity.compose.rememberLauncherForActivityResult(androidx.activity.result.contract.ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            val bytes = try { context.readPickedFile(uri) }
            catch (e: kotlinx.coroutines.CancellationException) { throw e }
            catch (_: Exception) {
                viewModel.notify(unreadable, true)
                return@launch
            }
            // Half the slide wide, in the picture's proportions.
            val bounds = android.graphics.BitmapFactory.Options().apply { inJustDecodeBounds = true }
            android.graphics.BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            val space = deckSpace(file)
            val width = space.first / 2
            val height = if (bounds.outWidth > 0) width * bounds.outHeight / bounds.outWidth else width * 3 / 4
            viewModel.deckCommand(file.id, """{"command":"insert","slide":$index,"kind":"picture","width":$width,"height":$height}""", bytes)
        }
    }
    val resources = androidx.compose.ui.platform.LocalResources.current
    val label: (Int) -> String = { resources.getString(R.string.slide_number, it + 1) }
    BackHandler {
        when {
            editing -> editing = false
            else -> viewModel.leave(file.id)
        }
    }
    Column(Modifier.fillMaxSize().background(kit.bg).testTag("file-detail")) {
        Box(Modifier.testTag("editor-top-bar")) {
            if (editing) KitEditBar(file.name, fileStateText(file, state, dirty).ifBlank { stringResource(R.string.slide_of, index + 1, slides.size) },
                onDone = { editing = false }, onUndo = { viewModel.undoRedo(file.id, true) }, onRedo = { viewModel.undoRedo(file.id, false) },
                canUndo = file.id in state.previous, canRedo = file.id in state.following) {
                PhoneMenu(viewModel, file, onSaveAs = { choosing = true }, print = printable(file))
            }
            else KitAppBar(file.name, stringResource(R.string.ppt_slides_count, slides.size), navLabel = stringResource(R.string.back),
                onNav = { viewModel.leave(file.id) }) {
                KitIconButton("play", stringResource(R.string.ppt_play), "ppt-play", { show = false }, enabled = slides.any { !it.hidden })
                PhoneMenu(viewModel, file, onSaveAs = { choosing = true }, print = printable(file)) { close ->
                    KitMenuItem("notes", stringResource(R.string.ppt_presenter), "ppt-presenter",
                        enabled = slides.any { !it.hidden }) { close(); show = true }
                    KitMenuDivider()
                }
            }
        }
        if (state.busy) LinearProgressIndicator(Modifier.fillMaxWidth().testTag("busy"))
        if (!editing) Box(Modifier.weight(1f).fillMaxWidth()) {
            LazyVerticalGrid(GridCells.Fixed(2), Modifier.fillMaxSize().background(kit.bg).testTag("slides"),
                contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 96.dp), horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp)) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    Column(Modifier.fillMaxWidth().padding(top = 12.dp)) {
                        SlideView(pages, slides, index, label(index), Modifier.fillMaxWidth().testTag("ppt-current"))
                        val notes = slides.getOrNull(index)?.notes.orEmpty().isNotBlank()
                        Text(listOfNotNull(stringResource(R.string.slide_of, index + 1, slides.size),
                            stringResource(R.string.ppt_has_notes).takeIf { notes }).joinToString(" · "),
                            Modifier.padding(top = 8.dp).testTag("ppt-caption"), color = kit.sub, fontSize = 13.sp)
                    }
                }
                itemsIndexed(slides) { i, slide ->
                    Row(Modifier.clickable { current = i }.testTag("slide-$i")
                        .then(if (slide.hidden) Modifier.alpha(0.5f) else Modifier)) {
                        Text("${i + 1}", Modifier.width(18.dp), color = if (i == index) kit.accentText else kit.sub, fontSize = 12.sp)
                        SlideView(pages, slides, i, label(i), Modifier.weight(1f), selected = i == index, small = true)
                    }
                }
            }
            KitFab("pen", stringResource(R.string.edit_office), "edit-start", { editing = true },
                Modifier.align(Alignment.BottomEnd).padding(16.dp))
        } else {
            Box(Modifier.weight(1f).fillMaxWidth().background(kit.desk).padding(16.dp), contentAlignment = Alignment.Center) {
                SlideView(pages, slides, index, label(index), Modifier.fillMaxWidth().clickable { textSheet = true }.testTag("slide-$index"))
            }
            // Tools: the slide's text and notes, and a new slide; objects, layouts and styles need engine support.
            KitToolStrip(tag = "ppt-tools") {
                KitToolGroup { KitTool("text", stringResource(R.string.ppt_slide_text), "inspector") { textSheet = true } }
                KitToolGroup {
                    KitTool("plus", stringResource(R.string.editor_add_slide), "toolbar-add-slide", enabled = !state.busy) {
                        viewModel.edit(file.id, slides.size)
                    }
                    KitTool("slides", stringResource(R.string.ppt_slide), "ppt-slide", enabled = !state.busy) { sheet = "slide" }
                }
                KitToolGroup {
                    KitTool("shapes", stringResource(R.string.ppt_shapes), "ppt-shapes", enabled = !state.busy) { sheet = "insert" }
                    KitTool("picture", stringResource(R.string.text_insert_image), "ppt-picture", enabled = !state.busy) {
                        picture.launch(arrayOf("image/png", "image/jpeg", "image/webp", "image/gif", "image/bmp"))
                    }
                }
                KitToolGroup {
                    KitTool("grid", stringResource(R.string.ppt_layout), "ppt-layout", enabled = !state.busy) { sheet = "layout" }
                    KitTool("palette", stringResource(R.string.ppt_style), "ppt-style", enabled = !state.busy) { sheet = "style" }
                }
            }
            Row(Modifier.fillMaxWidth().background(kit.bar).horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp, vertical = 8.dp)
                .testTag("ppt-strip"), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                slides.forEachIndexed { i, _ ->
                    SlideView(pages, slides, i, label(i), Modifier.width(88.dp).clickable { current = i }.testTag("ppt-thumb-$i"),
                        selected = i == index, small = true)
                }
            }
        }
    }
    when (sheet) {
        "slide" -> PptSlideSheet(file, slides, index, deck, onMoved = { current = it }) { sheet = null }
        "insert" -> PptInsertSheet(index, deck) { sheet = null }
        "layout" -> PptLayoutSheet(index, deck) { sheet = null }
        "style" -> PptStyleSheet(file, index, deck) { sheet = null }
    }
    if (textSheet && slides.isNotEmpty()) KitSheet(stringResource(R.string.ppt_slide_text), "inspector-sheet", onDismiss = { textSheet = false },
        primary = stringResource(R.string.done) to { textSheet = false }, primaryTag = "inspector-done") {
        SlideSettings(viewModel, file, index, slides.size)
    }
    if (state.editingId == file.id) OfficeEditor(viewModel, file, state.editIndex, state.editAddress)
    show?.let { presenter -> SlideShow(file, slides, pages, label, index, presenter) { show = null } }
    if (choosing) SaveAsFlow(viewModel, file, index) { choosing = false }
}

/** One slide as the engine draws it (a text card until the picture is ready). */
@Composable
private fun SlideView(pages: PdfPages?, slides: List<cc.off42.mobile.Slide>, index: Int, label: String, modifier: Modifier,
                      selected: Boolean = false, small: Boolean = false) {
    val kit = LocalKit.current
    val shape = RoundedCornerShape(if (small) 6.dp else 10.dp)
    BoxWithConstraints(modifier.clip(shape).border(if (selected) 2.dp else 1.dp, if (selected) kit.accent else kit.line, shape)) {
        if (pages != null) RenderedPage(pages, index, maxWidth, label)
        // The engine cannot draw every deck (for example cropped pictures): the slide's text on a white card.
        else Column(Modifier.fillMaxWidth().height(maxWidth * 9f / 16f).background(Color.White).padding(if (small) 6.dp else 16.dp)
            .testTag("slide-card-$index")) {
            val slide = slides.getOrNull(index)
            if (slide != null) {
                val titleIndex = cc.off42.mobile.slideTitleObject(slide)?.toInt()
                val title = slide.title.ifEmpty { titleIndex?.let { slide.objects.getOrNull(it)?.text } ?: "" }
                Text(title, color = Color.Black, fontSize = if (small) 8.sp else 18.sp, maxLines = 2,
                    fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold)
                val body = slide.body.ifEmpty {
                    slide.objects.filterIndexed { i, o -> i != titleIndex && o.text.isNotBlank() }.joinToString("\n") { it.text }
                }
                Text(body, color = Color(0xFF444444), fontSize = if (small) 6.sp else 12.sp, lineHeight = if (small) 8.sp else 16.sp,
                    modifier = Modifier.padding(top = 4.dp))
            }
        }
    }
}

/**
 * The slide show full screen (hidden slides skipped): tap the right half or Next for the next slide, the left half
 * or Back for the previous one. Presenter view shows the slide, the next one and the notes with large buttons.
 */
@Composable
internal fun SlideShow(file: OpenedFile, slides: List<cc.off42.mobile.Slide>, pages: PdfPages?, label: (Int) -> String, start: Int,
                      presenter: Boolean, onClose: () -> Unit) {
    val kit = LocalKit.current
    val order = remember(slides) { slides.indices.filter { !slides[it].hidden } }
    if (order.isEmpty()) return onClose()
    var step by rememberSaveable(file.id) { mutableIntStateOf(order.indexOfFirst { it >= start }.coerceAtLeast(0)) }
    var elapsed by remember { mutableLongStateOf(0L) }
    LaunchedEffect(Unit) { while (true) { delay(1000); elapsed++ } }
    val time = "%02d:%02d".format(elapsed / 60, elapsed % 60)
    val ended = step >= order.size
    fun next() { if (step < order.size) step++ }
    fun back() { if (step > 0) step-- }
    Dialog(onClose, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        if (!presenter) Box(Modifier.fillMaxSize().background(Color.Black).testTag("ppt-show")
            .pointerInput(order) { detectTapGestures { if (it.x > size.width / 2) next() else back() } }) {
            BoxWithConstraints(Modifier.fillMaxSize().safeDrawingPadding(), contentAlignment = Alignment.Center) {
                if (ended) Text(stringResource(R.string.ppt_show_end), color = Color.White, fontSize = 18.sp, modifier = Modifier.testTag("ppt-show-end"))
                else {
                    val width = minOf(maxWidth, maxHeight * 16f / 9f)
                    if (pages != null) RenderedPage(pages, order[step], width, label(order[step]), Modifier.testTag("ppt-show-slide-${order[step]}"))
                    else SlideView(null, slides, order[step], label(order[step]), Modifier.width(width).testTag("ppt-show-slide-${order[step]}"))
                }
            }
            Row(Modifier.align(Alignment.BottomCenter).fillMaxWidth().safeDrawingPadding().background(Color(0x99000000))
                .padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                KitIconButton("close", stringResource(R.string.close), "ppt-show-close", onClose, tint = Color.White)
                Text("${(step + 1).coerceAtMost(order.size)} / ${order.size}", color = Color.White, fontSize = 14.sp,
                    modifier = Modifier.testTag("ppt-show-count"))
                Spacer(Modifier.weight(1f))
                KitIconButton("prev", stringResource(R.string.editor_previous), "ppt-show-prev", ::back, enabled = step > 0, tint = Color.White)
                KitIconButton("next", stringResource(R.string.editor_next), "ppt-show-next", ::next, enabled = !ended, tint = Color.White)
                Text(time, color = Color.White, fontSize = 14.sp, modifier = Modifier.padding(end = 12.dp))
            }
        } else Column(Modifier.fillMaxSize().background(kit.bg).safeDrawingPadding().testTag("ppt-presenter-view")) {
            KitAppBar(file.name, stringResource(R.string.ppt_show_running, time), navIcon = "close", navLabel = stringResource(R.string.close),
                navTag = "ppt-show-close", onNav = onClose)
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                val shown = order.getOrNull(step)
                if (shown == null) Text(stringResource(R.string.ppt_show_end), color = kit.text, modifier = Modifier.testTag("ppt-show-end"))
                else {
                    SlideView(pages, slides, shown, label(shown), Modifier.fillMaxWidth().testTag("ppt-show-slide-$shown"))
                    order.getOrNull(step + 1)?.let { following ->
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            SlideView(pages, slides, following, label(following), Modifier.width(96.dp), small = true)
                            Column {
                                Text(stringResource(R.string.ppt_next_up, following + 1), color = kit.sub, fontSize = 14.sp)
                                Text(slides[following].title, color = kit.sub, fontSize = 14.sp, maxLines = 2)
                            }
                        }
                    }
                    val notes = slides[shown].notes
                    if (notes.isNotBlank()) Text(notes, Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(kit.surf)
                        .padding(16.dp).testTag("ppt-notes"), color = kit.text, fontSize = 17.sp)
                }
            }
            Row(Modifier.fillMaxWidth().padding(16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                KitSecondaryButton(stringResource(R.string.editor_previous), "ppt-show-prev", ::back, Modifier.weight(1f), enabled = step > 0)
                KitPrimaryButton(stringResource(R.string.editor_next), "ppt-show-next", ::next, Modifier.weight(1.6f), enabled = !ended)
            }
        }
    }
}

/** The deck's coordinate space (width, height) from the engine. */
private fun deckSpace(file: OpenedFile): Pair<Double, Double> = runCatching {
    cc.off42.mobile.PresentationSession.open(file.bytes, file.extension).use { session ->
        org.json.JSONObject(session.state()).getJSONObject("space").let { it.getDouble("width") to it.getDouble("height") }
    }
}.getOrDefault(960.0 to 540.0)

/** The deck state (`PresentationSession.state`), read again for each version of the file. */
@Composable
private fun rememberDeckState(file: OpenedFile): org.json.JSONObject? {
    val state by androidx.compose.runtime.produceState<org.json.JSONObject?>(null, file.version) {
        value = runCatching { cc.off42.office.engine {
            cc.off42.mobile.PresentationSession.open(file.bytes, file.extension).use { org.json.JSONObject(it.state()) }
        } }.getOrNull()
    }
    return state
}

/** Slide (mobile v3 PptEdit): duplicate, move earlier or later, hide or show, remove, as the file allows. */
@Composable
private fun PptSlideSheet(file: OpenedFile, slides: List<cc.off42.mobile.Slide>, index: Int, deck: (String, ByteArray) -> Unit,
                          onMoved: (Int) -> Unit, onDismiss: () -> Unit) {
    val state = rememberDeckState(file)
    val slide = state?.getJSONArray("slides")?.optJSONObject(index)
    val none = ByteArray(0)
    KitSheet(stringResource(R.string.slide_number, index + 1), "ppt-slide-sheet", onDismiss) {
        KitSheetRow("duplicate", stringResource(R.string.ppt_duplicate_slide), "ppt-slide-duplicate", enabled = slide?.optBoolean("canDuplicate") == true) {
            deck("""{"command":"duplicate_slide","slide":$index}""", none); onMoved(index + 1); onDismiss()
        }
        KitSheetRow("moveUp", stringResource(R.string.pdf_pages_earlier), "ppt-slide-earlier", enabled = state != null && index > 0) {
            deck("""{"command":"move_slide","from":$index,"to":${index - 1}}""", none); onMoved(index - 1); onDismiss()
        }
        KitSheetRow("moveDown", stringResource(R.string.pdf_pages_later), "ppt-slide-later", enabled = state != null && index < slides.size - 1) {
            deck("""{"command":"move_slide","from":$index,"to":${index + 1}}""", none); onMoved(index + 1); onDismiss()
        }
        val hidden = slide?.optBoolean("hidden") == true
        KitSheetRow(if (hidden) "eye" else "eyeOff", stringResource(if (hidden) R.string.ppt_show_slide else R.string.ppt_hide_slide), "ppt-slide-hide",
            enabled = slide?.optBoolean("canHide") == true) {
            deck("""{"command":"set_hidden","slide":$index,"hidden":${!hidden}}""", none); onDismiss()
        }
        KitSheetRow("trash", stringResource(R.string.ppt_delete_slide), "ppt-slide-delete", danger = true, enabled = slide?.optBoolean("canDelete") == true) {
            deck("""{"command":"delete_slide","slide":$index}""", none); onMoved((index - 1).coerceAtLeast(0)); onDismiss()
        }
    }
}

/** Insert (mobile v3 PptEdit): a text box, rectangle, ellipse, line, one of the preset shapes, a table or a chart. */
@Composable
private fun PptInsertSheet(index: Int, deck: (String, ByteArray) -> Unit, onDismiss: () -> Unit) {
    val none = ByteArray(0)
    val presets = remember { runCatching { cc.off42.mobile.presentationShapes() }.getOrDefault(emptyList()) }
    val charts = remember { runCatching { cc.off42.mobile.presentationChartTypes() }.getOrDefault(emptyList()) }
    fun insert(json: String) { deck("""{"command":"insert","slide":$index,$json}""", none); onDismiss() }
    KitSheet(stringResource(R.string.ppt_shapes), "ppt-insert-sheet", onDismiss) {
        KitChoices(listOf("text", "rectangle", "ellipse", "line", "table"), null, { kind ->
            stringResource(when (kind) { "text" -> R.string.img_tool_text; "rectangle" -> R.string.img_tool_box; "ellipse" -> R.string.ppt_ellipse
                "line" -> R.string.ppt_line; else -> R.string.text_insert_table })
        }, { "ppt-insert-$it" }) { kind ->
            insert(if (kind == "table") """"kind":"table","rows":3,"columns":3""" else """"kind":"$kind"""")
        }
        if (presets.isNotEmpty()) {
            KitLabel(stringResource(R.string.ppt_shapes))
            KitChoices(presets.take(24), null, { it }, { "ppt-preset-$it" }) { insert(""""kind":"shape","preset":${org.json.JSONObject.quote(it)}""") }
        }
        if (charts.isNotEmpty()) {
            KitLabel(stringResource(R.string.ppt_chart))
            KitChoices(charts, null, { it }, { "ppt-chart-" + it.lowercase().replace(' ', '-') }) {
                insert(""""kind":"chart","chartType":${org.json.JSONObject.quote(it)}""")
            }
        }
    }
}

/** Layout (mobile v3 PptLayout): the slide's title and body boxes follow the chosen layout; their text is kept. */
@Composable
private fun PptLayoutSheet(index: Int, deck: (String, ByteArray) -> Unit, onDismiss: () -> Unit) {
    val layouts = remember { runCatching { cc.off42.mobile.presentationLayouts() }.getOrDefault(emptyList()) }
    KitSheet(stringResource(R.string.ppt_layout), "ppt-layout-sheet", onDismiss) {
        KitChoices(layouts, null, { layoutName(it) }, { "ppt-layout-$it" }) {
            deck("""{"command":"set_layout","slide":$index,"layout":"$it"}""", ByteArray(0)); onDismiss()
        }
    }
}

@Composable
private fun layoutName(id: String): String = stringResource(when (id) {
    "title" -> R.string.ppt_layout_title
    "title-content" -> R.string.ppt_layout_title_content
    "section" -> R.string.ppt_layout_section
    "two-content" -> R.string.ppt_layout_two_content
    "title-only" -> R.string.ppt_layout_title_only
    else -> R.string.ppt_layout_blank
})

/**
 * Style (mobile v3 PptStyle): the deck's theme, and for an object of this slide its text style (bold, italic,
 * underline, size, colour) and its place and size on the slide.
 */
@Composable
private fun PptStyleSheet(file: OpenedFile, index: Int, deck: (String, ByteArray) -> Unit, onDismiss: () -> Unit) {
    val kit = LocalKit.current
    val state = rememberDeckState(file)
    val objects by androidx.compose.runtime.produceState<List<org.json.JSONObject>>(emptyList(), file.version, index) {
        value = runCatching { cc.off42.office.engine {
            cc.off42.mobile.PresentationSession.open(file.bytes, file.extension).use { session ->
                val array = org.json.JSONObject(session.slide(index.toUInt(), """{"objects":true}""")).optJSONArray("objects")
                (0 until (array?.length() ?: 0)).map { array!!.getJSONObject(it) }
            }
        } }.getOrDefault(emptyList())
    }
    var chosen by rememberSaveable(file.id, index) { mutableStateOf<Long?>(null) }
    val none = ByteArray(0)
    KitSheet(stringResource(R.string.ppt_style), "ppt-style-sheet", onDismiss) {
        val themes = state?.optJSONArray("themes")
        if (themes != null) {
            KitLabel(stringResource(R.string.ppt_theme))
            val names = (0 until themes.length()).map { themes.getJSONObject(it).getString("name") }
            KitChoices(names, state.optString("theme").takeIf { state.has("theme") && !state.isNull("theme") }, { it }, { "ppt-theme-$it" }) {
                deck("""{"command":"set_theme","name":${org.json.JSONObject.quote(it)}}""", none)
            }
        }
        if (objects.isEmpty()) return@KitSheet
        KitLabel(stringResource(R.string.ppt_objects))
        KitChoices(objects.map { it.getLong("id") }, chosen, { id ->
            val o = objects.first { it.getLong("id") == id }
            o.optString("text").lineSequence().firstOrNull()?.take(24)?.takeIf { it.isNotBlank() } ?: (o.optString("preset").takeIf { it.isNotEmpty() && it != "null" } ?: o.optString("kind"))
        }, { "ppt-object-" + objects.indexOfFirst { o -> o.getLong("id") == it } }) { chosen = it }
        val o = objects.firstOrNull { it.getLong("id") == chosen } ?: return@KitSheet
        val id = o.getLong("id")
        val style = o.optJSONObject("style")
        if (o.optBoolean("canEditText") && style != null) {
            Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(kit.surf), horizontalArrangement = Arrangement.SpaceEvenly,
                verticalAlignment = Alignment.CenterVertically) {
                listOf("bold", "italic", "underline").forEach { mark ->
                    val on = style.optBoolean(mark)
                    KitTool(mark, stringResource(when (mark) { "bold" -> R.string.text_bold; "italic" -> R.string.text_italic; else -> R.string.text_underline }),
                        "ppt-obj-$mark", active = on) { deck("""{"command":"format","slide":$index,"objects":[$id],"$mark":${!on}}""", none) }
                }
                val points = style.optDouble("points", 18.0)
                KitTool("minus", stringResource(R.string.size_smaller), "ppt-obj-smaller") {
                    deck("""{"command":"format","slide":$index,"objects":[$id],"points":${(points - 2).coerceAtLeast(6.0)}}""", none)
                }
                Text(points.toInt().toString(), color = kit.text, fontSize = 15.sp, modifier = Modifier.testTag("ppt-obj-points"))
                KitTool("plus", stringResource(R.string.size_larger), "ppt-obj-larger") {
                    deck("""{"command":"format","slide":$index,"objects":[$id],"points":${(points + 2).coerceAtMost(400.0)}}""", none)
                }
            }
            KitChoices(listOf("#000000", "#FFFFFF", "#C62828", "#1565C0", "#2E7D32"), style.optString("color").uppercase(), { it }, { "ppt-obj-colour-" + it.removePrefix("#") }) {
                deck("""{"command":"format","slide":$index,"objects":[$id],"color":"$it"}""", none)
            }
        }
        // Place and size, in the deck's units: steps of a twentieth of the slide.
        val space = state?.optJSONObject("space")
        val step = (space?.optDouble("width") ?: 960.0) / 20
        listOf("x" to R.string.ppt_obj_x, "y" to R.string.ppt_obj_y, "width" to R.string.img_width, "height" to R.string.img_height).forEach { (key, label) ->
            val value = o.optDouble(key)
            Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(kit.surf).padding(start = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(label), Modifier.weight(1f), color = kit.text, fontSize = 15.sp)
                KitIconButton("minus", stringResource(label), "ppt-obj-$key-less", {
                    deck("""{"command":"update","slide":$index,"objects":[{"id":$id,"$key":${if (key == "width" || key == "height") (value - step).coerceAtLeast(step) else value - step}}]}""", none)
                })
                Text(value.toInt().toString(), color = kit.text, fontSize = 15.sp, modifier = Modifier.testTag("ppt-obj-$key"))
                KitIconButton("plus", stringResource(label), "ppt-obj-$key-more", {
                    deck("""{"command":"update","slide":$index,"objects":[{"id":$id,"$key":${value + step}}]}""", none)
                })
            }
        }
        KitSheetRow("trash", stringResource(R.string.ppt_delete_object), "ppt-obj-delete", danger = true) {
            deck("""{"command":"delete_objects","slide":$index,"objects":[$id]}""", none); chosen = null
        }
    }
}
