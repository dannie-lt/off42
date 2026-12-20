package cc.off42.office.ui

import androidx.compose.ui.unit.sp
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.selection.toggleable
import android.graphics.BitmapFactory
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconToggleButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.BaselineShift
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import cc.off42.mobile.sourceIndentUnit
import cc.off42.mobile.sourceLanguages
import cc.off42.office.FileContent
import cc.off42.office.MarkupBlock
import cc.off42.office.MarkupChange
import cc.off42.office.MarkupCommand
import cc.off42.office.DocumentView
import cc.off42.office.Off42ViewModel
import cc.off42.office.documentViews
import cc.off42.office.OpenedFile
import cc.off42.office.R
import cc.off42.office.Range16
import cc.off42.office.UiState
import cc.off42.office.blockStarts
import cc.off42.office.cellAt
import cc.off42.office.dataUriBytes
import cc.off42.office.encodingLabel
import cc.off42.office.hasSpan
import cc.off42.office.lineEndingLabel
import cc.off42.office.linkAt
import cc.off42.office.locate
import cc.off42.office.minimalReplace
import cc.off42.office.relativePictures
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** "Swift · UTF-8 BOM · CRLF" for the status line. */
private fun statusOf(language: String, settings: cc.off42.mobile.TextFileSettings): String {
    val name = languageNames[language] ?: language
    return "$name · ${encodingLabel(settings.encoding, settings.bom)} · ${lineEndingLabel(settings.lineEnding)}"
}

private val languageNames: Map<String, String> by lazy { sourceLanguages().associate { it.id to it.name } }

// MARK: - Plain-text and source files

@Composable
fun TextFileViewer(viewModel: Off42ViewModel, file: OpenedFile, content: FileContent.Text, state: UiState, phone: PhoneText? = null) {
    val editor = rememberCodeEditorState(file.id, content.text)
    LaunchedEffect(content.text) { editor.fileChanged(content.text) }
    val latest by rememberUpdatedState(file.id)
    val flush: suspend () -> Unit = { editor.commit { viewModel.editText(latest, it) } }
    // A pause in typing applies the edit: one Undo step per run of typing.
    LaunchedEffect(editor.value.text) {
        if (!editor.dirty) return@LaunchedEffect
        delay(700)
        try { flush() } catch (e: CancellationException) { throw e } catch (e: Exception) { viewModel.notify(e.message ?: e.toString(), true) }
    }
    DisposableEffect(file.id) {
        // Undo in the top bar, Save As and leaving the file apply the typing first.
        val hook = cc.off42.office.EditorHook(flush = { flush() }, dirty = { editor.dirty })
        viewModel.registerEditor(file.id, hook)
        onDispose {
            viewModel.unregisterEditor(file.id, hook)
            if (editor.dirty) viewModel.editTextLater(file.id, editor.value.text)
        }
    }
    val scope = rememberCoroutineScope()
    Column(Modifier.fillMaxSize().imePadding()) {
        CodeEditorPane(
            state = editor,
            language = content.language,
            indentUnit = content.indentUnit,
            status = statusOf(content.language, content.settings),
            description = stringResource(R.string.text_of_file),
            canUndo = editor.dirty || file.id in state.previous,
            canRedo = !editor.dirty && file.id in state.following,
            onUndo = { scope.launch { flush(); viewModel.historyNow(file.id, true) } },
            onRedo = { scope.launch { flush(); viewModel.historyNow(file.id, false) } },
            modifier = Modifier.weight(1f),
            compact = phone != null, readOnly = phone?.editing == false, find = phone?.find == true,
            keys = if (content.language == "text" || content.language == "plain") null else { keys -> CodeSymbolKeys(keys) },
            commands = phone?.commands,
        )
    }
}

/** The phone screen's state for the text editors (mobile v3): editing or reading, and Find open from the app bar. */
class PhoneText(val editing: Boolean, val find: Boolean, val list: androidx.compose.foundation.lazy.LazyListState? = null, val view: DocumentView? = null,
                val commands: CodeCommands? = null)

/** Code symbols above the keyboard (canvas TxtCode): Tab and the characters phones keep on a second page. */
@Composable
fun CodeSymbolKeys(keys: CodeKeys) {
    val kit = cc.off42.office.ui.theme.LocalKit.current
    KitToolStrip(tag = "code-keys") {
        Box(Modifier.heightIn(min = 44.dp).clip(RoundedCornerShape(10.dp)).clickable { keys.tab() }.padding(horizontal = 10.dp)
            .testTag("code-key-tab"), contentAlignment = Alignment.Center) {
            Text(stringResource(R.string.text_tab), color = kit.text, fontSize = 15.sp)
        }
        listOf("(", ")", "[", "]", "{", "}", ":", "=", "\"", "#", "_", "<", ">", "/", ";").forEach { key ->
            Box(Modifier.size(44.dp).clip(RoundedCornerShape(10.dp)).clickable { keys.insert(key) }.testTag("code-key-$key"),
                contentAlignment = Alignment.Center) {
                Text(key, color = kit.text, fontSize = 17.sp, fontFamily = FontFamily.Monospace)
            }
        }
    }
}

/** Markdown marks above the keyboard in the Text view (canvas MdSource): heading, bold, italic, link, lists, code, quote. */
@Composable
fun MarkdownKeys(keys: CodeKeys) {
    KitToolStrip(tag = "markdown-keys") {
        KitToolGroup {
            KitTool("textFormat", stringResource(R.string.text_heading_2), "md-heading") { keys.linePrefix("## ") }
            KitTool("bold", stringResource(R.string.text_bold), "md-bold") { keys.wrap("**", "**") }
            KitTool("italic", stringResource(R.string.text_italic), "md-italic") { keys.wrap("*", "*") }
        }
        KitToolGroup {
            KitTool("link", stringResource(R.string.text_insert_link), "md-link") { keys.wrap("[", "](https://)") }
            KitTool("bulletList", stringResource(R.string.text_bulleted), "md-bullets") { keys.linePrefix("- ") }
            KitTool("check", stringResource(R.string.text_checklist), "md-checklist") { keys.linePrefix("- [ ] ") }
        }
        KitToolGroup {
            KitTool("code", stringResource(R.string.text_code), "md-code") { keys.wrap("`", "`") }
            KitTool("quote", stringResource(R.string.text_quote), "md-quote") { keys.linePrefix("> ") }
        }
    }
}

// MARK: - Markdown and HTML

/** The paragraph (or table cell) being edited in the formatted view. */
data class EditTarget(val block: Int, val cell: Int? = null)

/** The block-relative range a target edits: a paragraph after its list marker, or one table cell. */
fun MarkupBlock.editRange(cell: Int?): Range16 =
    if (cell != null) cells.getOrNull(cell)?.rendered ?: Range16(0, 0) else Range16(editableStart, text.length)

/**
 * The formatted view's editing state: the edited paragraph, its field and the text it was synced with ([base]).
 * Typing is applied as one `replace` command after a pause, before any other command and when editing ends.
 */
@Stable
class FormattedState {
    var target by mutableStateOf<EditTarget?>(null)
    var field by mutableStateOf(TextFieldValue(""))
    var base by mutableStateOf("")
    private var sent: String? = null

    val dirty get() = target != null && field.text != base

    fun start(blocks: List<MarkupBlock>, target: EditTarget?, offset: Int? = null) {
        this.target = target
        val block = target?.let { blocks.getOrNull(it.block) }
        val text = block?.let { it.text.substring(it.editRange(target.cell).start, it.editRange(target.cell).end) } ?: ""
        base = text
        sent = null
        field = TextFieldValue(text, TextRange((offset ?: text.length).coerceIn(0, text.length)))
    }

    /** Follows the file after a change (Undo/Redo, our own commit, a command). */
    fun sync(blocks: List<MarkupBlock>) {
        val t = target ?: return
        val block = blocks.getOrNull(t.block)
        if (block == null || (t.cell != null && t.cell >= block.cells.size)) {
            // An empty file keeps its one empty paragraph.
            if (blocks.isNotEmpty() || t.block != 0) target = null
            return
        }
        val range = block.editRange(t.cell)
        val text = block.text.substring(range.start, range.end)
        if (text == base) return
        // [sent] marks the echo of our own command once; Redo back to the same text must update the field.
        val ours = text == sent || text == field.text
        sent = null
        base = text
        if (!ours) field = TextFieldValue(text, TextRange(field.selection.start.coerceAtMost(text.length), field.selection.end.coerceAtMost(text.length)))
    }

    /** The pending typing as a replace command at the rendered positions of [blocks], or null. */
    fun pendingCommand(blocks: List<MarkupBlock>): String? {
        val t = target ?: return null
        val (from, to, text) = minimalReplace(base, field.text) ?: return null
        val start = if (blocks.isEmpty()) 0 else blockStarts(blocks)[t.block] + blocks[t.block].editRange(t.cell).start
        sent = field.text
        return MarkupCommand.replace(start + from, start + to, text)
    }

    /** Rendered (document) positions of the field's selection. */
    fun selection(blocks: List<MarkupBlock>): Pair<Int, Int> {
        val t = target ?: return 0 to 0
        if (blocks.isEmpty()) return 0 to 0
        val start = blockStarts(blocks)[t.block] + blocks[t.block].editRange(t.cell).start
        return start + field.selection.min to start + field.selection.max
    }
}

private fun blocksOf(viewModel: Off42ViewModel, id: Long): List<MarkupBlock> =
    (viewModel.state.value.files.firstOrNull { it.id == id }?.content as? FileContent.Markup)?.blocks.orEmpty()

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MarkupViewer(viewModel: Off42ViewModel, file: OpenedFile, content: FileContent.Markup, state: UiState, phone: PhoneText? = null) {
    var view by rememberDocumentView(file)
    val views = documentViews(file.extension)
    val markupView = view == DocumentView.TEXT
    val editor = rememberCodeEditorState(file.id, content.source)
    val formatted = remember(file.id) { FormattedState() }
    LaunchedEffect(content.source) { editor.fileChanged(content.source) }
    LaunchedEffect(content.blocks) { formatted.sync(content.blocks) }
    val scope = rememberCoroutineScope()
    val id = file.id
    // Relative pictures are read from the file's folder when access to it was granted (or offered once).
    val references = remember(content.blocks) { relativePictures(content) }
    LaunchedEffect(id, references) { if (references.isNotEmpty()) viewModel.loadFolderPictures(id) }
    val pictures = remember(id, state.picturesVersion) { viewModel.pictures(id) }

    /** Applies a command after the pending typing; returns the change, or null (errors are shown). */
    suspend fun perform(command: (List<MarkupBlock>) -> String?): MarkupChange? = try {
        formatted.pendingCommand(blocksOf(viewModel, id))?.let { viewModel.markupApply(id, it) }
        command(blocksOf(viewModel, id))?.let { viewModel.markupApply(id, it) }
            .also { formatted.sync(blocksOf(viewModel, id)) }
    } catch (e: CancellationException) { throw e } catch (e: Exception) {
        viewModel.notify(e.message ?: e.toString(), true)
        null
    }

    val flush: suspend () -> Unit = {
        if (markupView) editor.commit { viewModel.editMarkupSource(id, it) } else perform { null }
    }
    // The hook outlives view switches: it calls the flush of the view shown now (Text or Continuous).
    val currentFlush by rememberUpdatedState(flush)
    DisposableEffect(id) {
        val hook = cc.off42.office.EditorHook(flush = { currentFlush() }, dirty = { editor.dirty || formatted.dirty })
        viewModel.registerEditor(id, hook)
        onDispose {
            viewModel.unregisterEditor(id, hook)
            if (editor.dirty) viewModel.editMarkupSourceLater(id, editor.value.text)
            formatted.pendingCommand(blocksOf(viewModel, id))?.let { viewModel.markupApplyLater(id, it) }
        }
    }

    /** Pages, Continuous or Text: the markup view's edits apply as one source step when leaving it. */
    fun select(next: DocumentView) {
        if (next == view || next !in views) return
        scope.launch {
            if (markupView) {
                try { editor.commit { viewModel.editMarkupSource(id, it) } }
                catch (e: CancellationException) { throw e } catch (e: Exception) { viewModel.notify(e.message ?: e.toString(), true) }
            } else {
                perform { null }
                formatted.target = null
            }
            view = next
        }
    }

    // Phones: Preview/Text is chosen in the screen's segmented control.
    LaunchedEffect(phone?.view) { phone?.view?.let { if (it in views) select(it) } }
    Column(Modifier.fillMaxSize().imePadding().viewShortcuts(views, ::select)) {
        if (id in state.pictureFolderOffers) PictureFolderNotice(viewModel, id)
        if (markupView) {
            val indent = remember(content.kind) { sourceIndentUnit(content.source, content.kind) }
            CodeEditorPane(
                state = editor,
                language = content.kind,
                indentUnit = indent,
                status = statusOf(content.kind, content.settings),
                description = stringResource(R.string.text_markup_text),
                canUndo = editor.dirty || id in state.previous,
                canRedo = !editor.dirty && id in state.following,
                onUndo = { scope.launch { flush(); viewModel.historyNow(id, true) } },
                onRedo = { scope.launch { flush(); viewModel.historyNow(id, false) } },
                modifier = Modifier.weight(1f),
                trailing = { ViewSwitch(views, view, ::select) },
                compact = phone != null, readOnly = phone?.editing == false, find = phone?.find == true,
                keys = if (content.kind == "html") null else { keys -> MarkdownKeys(keys) },
                commands = phone?.commands,
            )
        } else {
            // The format bar sits above the keyboard on a phone (approved page 12) and under the top bar on a tablet.
            val wide = LocalWideLayout.current
            val toolbar: @Composable () -> Unit = {
                FormattedToolbar(formatted, content, html = content.kind == "html",
                    canUndo = formatted.dirty || id in state.previous, canRedo = !formatted.dirty && id in state.following,
                    onUndo = { scope.launch { perform { null }; viewModel.historyNow(id, true) } },
                    onRedo = { scope.launch { viewModel.historyNow(id, false) } },
                    perform = { command -> scope.launch { perform(command) } },
                    pickImageName = { uri -> viewModel.pickPicture(id, uri) })
            }
            val reading = phone?.editing == false
            if (wide) { toolbar(); HorizontalDivider() }
            // A ticked task (canvas MdCheck) is one engine edit (markupSetTask swaps "[ ]" and "[x]"); a toast offers Undo.
            var ticked by remember(id) { mutableStateOf<Pair<String, Boolean>?>(null) }
            // An action toast stays long enough to reach its Undo (Material: at least 4–10 s).
            LaunchedEffect(ticked) { if (ticked != null) { delay(8000); ticked = null } }
            FormattedBlocks(formatted, content.blocks, pictures, html = content.kind == "html",
                readOnly = reading, list = phone?.list ?: rememberLazyListState(),
                onTask = { block ->
                    scope.launch {
                        val index = content.blocks.indexOf(block).takeIf { it >= 0 } ?: return@launch
                        perform { null }
                        try {
                            viewModel.markupToggleTask(id, index)?.let { on -> ticked = block.text.substring(block.editableStart + 1).trim() to on }
                        } catch (e: CancellationException) { throw e } catch (e: Exception) { viewModel.notify(e.message ?: e.toString(), true) }
                    }
                },
                onStart = { target, offset ->
                    scope.launch {
                        perform { null }
                        formatted.start(blocksOf(viewModel, id), target, offset)
                    }
                },
                onEnter = {
                    scope.launch {
                        val change = perform { null } ?: return@launch
                        val blocks = blocksOf(viewModel, id)
                        val (block, offset) = locate(blocks, change.caret)
                        val b = blocks.getOrNull(block)
                        val cell = b?.cellAt(offset)?.let { c -> b.cells.indexOf(c) }
                        val start = b?.editRange(cell)?.start ?: 0
                        formatted.start(blocks, EditTarget(block, cell), offset - start)
                    }
                },
                onIdle = { scope.launch { perform { null } } },
                modifier = Modifier.weight(1f))
            ticked?.let { (task, on) ->
                KitToast(stringResource(if (on) R.string.task_done else R.string.task_open, task),
                    stringResource(R.string.editor_undo) to { ticked = null; viewModel.undoRedo(id, true) },
                    // Above the reading screen's Edit button (canvas MdCheck).
                    Modifier.padding(start = 12.dp, end = 12.dp, top = 12.dp, bottom = if (reading) 84.dp else 12.dp).testTag("task-toast"))
            }
            if (!wide && !reading) { HorizontalDivider(); toolbar() }
            if (phone == null && (wide || formatted.target == null)) DocumentStatusBar(formatName(file.extension), views, view, select = ::select)
        }
    }
}

@Composable
private fun FormattedToolbar(
    formatted: FormattedState,
    content: FileContent.Markup,
    html: Boolean,
    canUndo: Boolean,
    canRedo: Boolean,
    onUndo: () -> Unit,
    onRedo: () -> Unit,
    perform: ((List<MarkupBlock>) -> String?) -> Unit,
    pickImageName: suspend (android.net.Uri) -> String,
) {
    val target = formatted.target
    val block = target?.let { content.blocks.getOrNull(it.block) }
    val editing = target != null
    val inSync = editing && formatted.field.text == formatted.base
    val range = block?.editRange(target.cell)
    val selStart = (range?.start ?: 0) + formatted.field.selection.min
    val selEnd = (range?.start ?: 0) + formatted.field.selection.max
    fun active(kind: String) = inSync && block?.hasSpan(kind, selStart, selEnd) == true
    var link by remember { mutableStateOf(false) }
    var image by remember { mutableStateOf(false) }
    var table by remember { mutableStateOf(false) }
    var replace by remember { mutableStateOf(false) }
    var styles by remember { mutableStateOf(false) }

    fun toggle(span: String) = perform { blocks -> formatted.selection(blocks).let { (a, b) -> MarkupCommand.toggle(span, a, b) } }
    fun style(style: String, level: Int = 0) = perform { blocks -> formatted.selection(blocks).let { (a, b) -> MarkupCommand.style(style, level, a, b) } }
    fun list(ordered: Boolean) = perform { blocks -> formatted.selection(blocks).let { (a, b) -> MarkupCommand.list(ordered, a, b) } }
    /** Insertions go after the edited paragraph, or at the end of the document. */
    fun insertAt(blocks: List<MarkupBlock>): Int =
        if (formatted.target != null) formatted.selection(blocks).second
        else blocks.lastOrNull()?.let { blockStarts(blocks).last() + it.text.length } ?: 0

    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = onUndo, enabled = canUndo, modifier = Modifier.testTag("markup-undo")) {
            Icon(SuiteIcons.named("undo"), stringResource(R.string.editor_undo))
        }
        IconButton(onClick = onRedo, enabled = canRedo, modifier = Modifier.testTag("markup-redo")) {
            Icon(SuiteIcons.named("redo"), stringResource(R.string.editor_redo))
        }
        IconToggleButton(active("strong"), { toggle("strong") }, enabled = editing, modifier = Modifier.testTag("format-bold")) {
            Icon(SuiteIcons.named("bold"), stringResource(R.string.text_bold))
        }
        IconToggleButton(active("emphasis"), { toggle("emphasis") }, enabled = editing, modifier = Modifier.testTag("format-italic")) {
            Icon(SuiteIcons.named("italic"), stringResource(R.string.text_italic))
        }
        IconToggleButton(active("strike"), { toggle("strike") }, enabled = editing, modifier = Modifier.testTag("format-strike")) {
            Icon(SuiteIcons.named("strike"), stringResource(R.string.text_strike))
        }
        // Markdown has no underline.
        if (html) IconToggleButton(active("underline"), { toggle("underline") }, enabled = editing, modifier = Modifier.testTag("format-underline")) {
            Icon(SuiteIcons.named("underline"), stringResource(R.string.text_underline))
        }
        IconToggleButton(active("code"), { toggle("code") }, enabled = editing, modifier = Modifier.testTag("format-code")) {
            Icon(SuiteIcons.named("code"), stringResource(R.string.text_code))
        }
        Box {
            val current = when {
                block == null -> R.string.text_style
                block.style == "heading" && block.level in 1..3 -> listOf(R.string.text_heading_1, R.string.text_heading_2, R.string.text_heading_3)[block.level - 1]
                block.quote > 0 -> R.string.text_quote
                else -> R.string.text_body
            }
            TextButton(onClick = { styles = true }, enabled = editing, modifier = Modifier.testTag("format-style")) {
                Text(stringResource(current), maxLines = 1)
                Icon(SuiteIcons.named("down"), contentDescription = null)
            }
            DropdownMenu(styles, onDismissRequest = { styles = false }) {
                DropdownMenuItem(text = { Text(stringResource(R.string.text_body)) }, onClick = { styles = false; style("paragraph") },
                    modifier = Modifier.testTag("style-body"))
                for (level in 1..3) DropdownMenuItem(
                    text = { Text(stringResource(listOf(R.string.text_heading_1, R.string.text_heading_2, R.string.text_heading_3)[level - 1])) },
                    onClick = { styles = false; style("heading", level) }, modifier = Modifier.testTag("style-heading-$level"))
                DropdownMenuItem(text = { Text(stringResource(R.string.text_quote)) }, onClick = { styles = false; style("quote") },
                    modifier = Modifier.testTag("style-quote"))
            }
        }
        val bulleted = block?.lists?.lastOrNull()?.ordered == false
        val numbered = block?.lists?.lastOrNull()?.ordered == true
        IconToggleButton(bulleted, { list(false) }, enabled = editing, modifier = Modifier.testTag("format-bulleted")) {
            Icon(SuiteIcons.named("bulletList"), stringResource(R.string.text_bulleted))
        }
        IconToggleButton(numbered, { list(true) }, enabled = editing, modifier = Modifier.testTag("format-numbered")) {
            Icon(SuiteIcons.named("numberedList"), stringResource(R.string.text_numbered))
        }
        IconButton(onClick = { link = true }, enabled = editing, modifier = Modifier.testTag("insert-link")) {
            Icon(SuiteIcons.named("link"), stringResource(R.string.text_insert_link))
        }
        IconButton(onClick = { image = true }, modifier = Modifier.testTag("insert-image")) {
            Icon(SuiteIcons.named("picture"), stringResource(R.string.text_insert_image))
        }
        IconButton(onClick = { table = true }, modifier = Modifier.testTag("insert-table")) {
            Icon(SuiteIcons.named("table"), stringResource(R.string.text_insert_table))
        }
        IconButton(onClick = { replace = true }, modifier = Modifier.testTag("replace-all")) {
            Icon(SuiteIcons.named("searchText"), stringResource(R.string.text_replace_all))
        }
    }

    if (link && block != null && target != null) {
        val existing = if (inSync) block.linkAt(selStart, selEnd) else null
        val hasSelection = !formatted.field.selection.collapsed
        LinkDialog(existing?.href, askText = existing == null && !hasSelection, onDismiss = { link = false }) { href, text ->
            link = false
            perform { blocks ->
                val (a, b) = formatted.selection(blocks)
                val from = if (existing != null && a == b) blockStarts(blocks)[target.block] + existing.content.start else a
                val to = if (existing != null && a == b) blockStarts(blocks)[target.block] + existing.content.end else b
                MarkupCommand.link(from, to, href, text?.takeIf { it.isNotEmpty() && from == to })
            }
        }
    }
    if (image) ImageDialog(pickImageName, onDismiss = { image = false }) { src, alt ->
        image = false
        perform { blocks -> MarkupCommand.image(insertAt(blocks), src, alt) }
    }
    if (table) TableDialog(onDismiss = { table = false }) { rows, columns ->
        table = false
        perform { blocks -> MarkupCommand.table(insertAt(blocks), rows, columns) }
    }
    if (replace) ReplaceAllDialog(onDismiss = { replace = false }) { find, with ->
        replace = false
        perform { MarkupCommand.replaceAll(find, with, false) }
    }
}

@Composable
private fun LinkDialog(href: String?, askText: Boolean, onDismiss: () -> Unit, onApply: (String, String?) -> Unit) {
    var address by rememberSaveable { mutableStateOf(href ?: "") }
    var text by rememberSaveable { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(if (href != null) R.string.text_edit_link else R.string.text_insert_link)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(address, { address = it }, singleLine = true, label = { Text(stringResource(R.string.text_address)) },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri), modifier = Modifier.testTag("link-address"))
                if (askText) OutlinedTextField(text, { text = it }, singleLine = true, label = { Text(stringResource(R.string.text_display)) },
                    modifier = Modifier.testTag("link-text"))
                if (href != null) TextButton(onClick = { onApply("", null) }, modifier = Modifier.testTag("link-remove")) {
                    Text(stringResource(R.string.text_remove_link))
                }
            }
        },
        confirmButton = {
            TextButton(onClick = { onApply(address.trim(), text) }, enabled = address.isNotBlank() && (!askText || text.isNotEmpty()),
                modifier = Modifier.testTag("link-apply")) { Text(stringResource(if (href != null) R.string.text_apply else R.string.text_insert)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
private fun ImageDialog(pickImageName: suspend (android.net.Uri) -> String, onDismiss: () -> Unit, onInsert: (String, String) -> Unit) {
    var address by rememberSaveable { mutableStateOf("") }
    var alt by rememberSaveable { mutableStateOf("") }
    val scope = rememberCoroutineScope()
    // The picture is referenced by its name (Android's picker does not say which folder it is in); the app keeps
    // its bytes for printing.
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) scope.launch { address = pickImageName(uri) }
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.text_insert_image)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(address, { address = it }, Modifier.weight(1f).testTag("image-address"), singleLine = true,
                        label = { Text(stringResource(R.string.text_address)) })
                    TextButton(onClick = { picker.launch(arrayOf("image/*")) }, modifier = Modifier.testTag("image-choose")) {
                        Text(stringResource(R.string.text_choose))
                    }
                }
                OutlinedTextField(alt, { alt = it }, singleLine = true, label = { Text(stringResource(R.string.text_image_description)) },
                    modifier = Modifier.testTag("image-alt"))
            }
        },
        confirmButton = {
            TextButton(onClick = { onInsert(address.trim(), alt) }, enabled = address.isNotBlank(), modifier = Modifier.testTag("image-insert")) {
                Text(stringResource(R.string.text_insert))
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
private fun TableDialog(onDismiss: () -> Unit, onInsert: (Int, Int) -> Unit) {
    var rows by rememberSaveable { mutableStateOf("3") }
    var columns by rememberSaveable { mutableStateOf("3") }
    val r = rows.toIntOrNull()?.takeIf { it in 1..100 }
    val c = columns.toIntOrNull()?.takeIf { it in 1..30 }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.text_insert_table)) },
        text = {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(rows, { rows = it.filter(Char::isDigit).take(3) }, Modifier.weight(1f).testTag("table-rows"), singleLine = true,
                    label = { Text(stringResource(R.string.text_rows)) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number))
                OutlinedTextField(columns, { columns = it.filter(Char::isDigit).take(2) }, Modifier.weight(1f).testTag("table-columns"), singleLine = true,
                    label = { Text(stringResource(R.string.text_columns)) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number))
            }
        },
        confirmButton = {
            TextButton(onClick = { if (r != null && c != null) onInsert(r, c) }, enabled = r != null && c != null,
                modifier = Modifier.testTag("table-insert")) { Text(stringResource(R.string.text_insert)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
private fun ReplaceAllDialog(onDismiss: () -> Unit, onReplace: (String, String) -> Unit) {
    var find by rememberSaveable { mutableStateOf("") }
    var with by rememberSaveable { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.text_replace_all)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(find, { find = it }, singleLine = true, label = { Text(stringResource(R.string.text_find)) },
                    modifier = Modifier.testTag("replace-find"))
                OutlinedTextField(with, { with = it }, singleLine = true, label = { Text(stringResource(R.string.text_replace_with)) },
                    modifier = Modifier.testTag("replace-with"))
            }
        },
        confirmButton = {
            TextButton(onClick = { onReplace(find, with) }, enabled = find.isNotEmpty(), modifier = Modifier.testTag("replace-apply")) {
                Text(stringResource(R.string.text_replace_all))
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

// MARK: - Rendering

private data class BlockLook(val style: TextStyle, val monospace: Boolean)

@Composable
private fun lookOf(block: MarkupBlock): BlockLook {
    val t = MaterialTheme.typography
    val base = when (block.style) {
        "heading" -> when (block.level) {
            1 -> t.headlineMedium
            2 -> t.headlineSmall
            3 -> t.titleLarge
            4 -> t.titleMedium
            else -> t.titleSmall
        }.copy(fontWeight = FontWeight.SemiBold)
        "code", "raw" -> t.bodyMedium.copy(fontFamily = FontFamily.Monospace)
        else -> t.bodyLarge
    }
    return BlockLook(base.copy(color = MaterialTheme.colorScheme.onSurface), block.style == "code" || block.style == "raw")
}

/** The block's text from [range] with its spans: U+2028 shows as a line break, pictures (U+FFFC) as nothing. */
@Composable
private fun styledText(block: MarkupBlock, range: Range16, current: String = block.text.substring(range.start, range.end)): AnnotatedString {
    val original = block.text.substring(range.start, range.end)
    val link = MaterialTheme.colorScheme.primary
    val codeBackground = MaterialTheme.colorScheme.surfaceVariant
    val shown = current.replace('\u2028', '\n').replace('\uFFFC', '\u200B')
    val builder = AnnotatedString.Builder(shown)
    val shift = if (current == original) null else minimalReplace(original, current)
    fun map(offset: Int): Int {
        val (from, to, inserted) = shift ?: return offset
        return when {
            offset <= from -> offset
            offset >= to -> offset + inserted.length - (to - from)
            else -> from + inserted.length
        }
    }
    for (span in block.spans) {
        val start = map((span.content.start - range.start).coerceIn(0, original.length)).coerceIn(0, shown.length)
        val end = map((span.content.end - range.start).coerceIn(0, original.length)).coerceIn(start, shown.length)
        if (end <= start) continue
        val style = when (span.kind) {
            "strong" -> SpanStyle(fontWeight = FontWeight.Bold)
            "emphasis" -> SpanStyle(fontStyle = FontStyle.Italic)
            "strike" -> SpanStyle(textDecoration = TextDecoration.LineThrough)
            "underline" -> SpanStyle(textDecoration = TextDecoration.Underline)
            "code" -> SpanStyle(fontFamily = FontFamily.Monospace, background = codeBackground)
            "link" -> SpanStyle(color = link, textDecoration = TextDecoration.Underline)
            "superscript" -> SpanStyle(baselineShift = BaselineShift.Superscript)
            "subscript" -> SpanStyle(baselineShift = BaselineShift.Subscript)
            "mark" -> SpanStyle(background = Color(0x66FFD60A))
            else -> null
        } ?: continue
        builder.addStyle(style, start, end)
    }
    return builder.toAnnotatedString()
}

/** Shows the field's text with its formatting while it is edited. */
private class FieldLook(private val styled: (String) -> AnnotatedString) : VisualTransformation {
    override fun filter(text: AnnotatedString) = TransformedText(styled(text.text), OffsetMapping.Identity)
}

@Composable
private fun FormattedBlocks(
    formatted: FormattedState,
    blocks: List<MarkupBlock>,
    pictures: Map<String, ByteArray>,
    html: Boolean,
    onStart: (EditTarget, Int?) -> Unit,
    onEnter: () -> Unit,
    onIdle: () -> Unit,
    modifier: Modifier,
    readOnly: Boolean = false,
    list: androidx.compose.foundation.lazy.LazyListState = rememberLazyListState(),
    onTask: (MarkupBlock) -> Unit = {},
) {
    val description = stringResource(R.string.text_formatted_document)
    LazyColumn(modifier.fillMaxWidth().semantics { contentDescription = description }.testTag("formatted-view"), state = list,
        contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (blocks.isEmpty()) item {
            // An empty file: one empty paragraph to type into.
            val editing = formatted.target != null
            if (editing) EditField(formatted, null, Range16(0, 0), MaterialTheme.typography.bodyLarge, onEnter, onIdle)
            else Box(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable { onStart(EditTarget(0), 0) }.testTag("block-0"))
        }
        itemsIndexed(blocks) { index, block ->
            val look = lookOf(block)
            val target = formatted.target?.takeIf { it.block == index }
            // The quote bars take the paragraph's height.
            Row(Modifier.fillMaxWidth().let { if (block.quote > 0) it.height(IntrinsicSize.Min) else it }.testTag("block-$index")) {
                repeat(block.quote) {
                    Box(Modifier.padding(end = 12.dp).width(3.dp).fillMaxHeight().background(MaterialTheme.colorScheme.outlineVariant))
                }
                if (block.lists.isNotEmpty()) {
                    Spacer(Modifier.width((24 * (block.lists.size - 1)).dp))
                    // A task-list item shows its checkbox instead of the bullet.
                    if (taskBox(block) == null) Text(if (block.marker) block.markerText else "", Modifier.widthIn(min = 24.dp).padding(end = 4.dp), style = look.style)
                }
                Column(Modifier.weight(1f)) {
                    when (block.style) {
                        "rule" -> HorizontalDivider(Modifier.padding(vertical = 8.dp))
                        "table" -> TableBlock(formatted, block, index, look.style, onStart, onEnter, onIdle)
                        else -> {
                            val range = block.editRange(null)
                            val shape = RoundedCornerShape(6.dp)
                            val boxed = if (look.monospace) Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceVariant, shape).padding(8.dp)
                                else Modifier.fillMaxWidth()
                            val task = taskBox(block)
                            if (target != null) Box(boxed) { EditField(formatted, block, range, look.style, onEnter, onIdle) }
                            else if (task != null) Row(verticalAlignment = Alignment.CenterVertically) {
                                // A task-list item: a real checkbox (tap ticks it, in reading and in editing).
                                TaskBox(task.second, Modifier.testTag("task-$index")) { onTask(block) }
                                val rest = Range16(range.start + 1, block.text.length)
                                Text(styledText(block, rest), Modifier.weight(1f).padding(start = 8.dp)
                                    .then(if (readOnly) Modifier else Modifier.clickable { onStart(EditTarget(index), null) }),
                                    style = look.style.copy(textDecoration = if (task.second) TextDecoration.LineThrough else null,
                                        color = if (task.second) MaterialTheme.colorScheme.onSurfaceVariant else look.style.color))
                            }
                            else if (block.text.substring(range.start).any { it != '\uFFFC' && !it.isWhitespace() } || block.images.isEmpty()) {
                                Text(styledText(block, range), boxed.then(if (readOnly) Modifier else Modifier.clickable { onStart(EditTarget(index), null) }),
                                    style = look.style)
                            }
                            block.images.forEach { (_, src) -> PictureView(src, pictures[src], Modifier.clickable { onStart(EditTarget(index), null) }) }
                        }
                    }
                }
            }
        }
    }
}

/** The source range of a task-list box ("[ ]" or "[x]") and whether it is ticked, or null (the engine draws it as ☐/☑). */
fun taskBox(block: MarkupBlock): Pair<Range16, Boolean>? {
    val at = block.editableStart
    val piece = block.pieces.firstOrNull { it.kind == "atom" && it.src == null && it.rendered.start == at } ?: return null
    return when (block.text.getOrNull(at)) {
        '\u2611' -> piece.source to true
        '\u2610' -> piece.source to false
        else -> null
    }
}

/** An outline checkbox in the app accent (filled with a drawn tick when on). */
@Composable
private fun TaskBox(on: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val kit = cc.off42.office.ui.theme.LocalKit.current
    Box(modifier.size(44.dp).clip(RoundedCornerShape(10.dp)).toggleable(on, role = androidx.compose.ui.semantics.Role.Checkbox) { onClick() },
        contentAlignment = Alignment.Center) {
        Box(Modifier.size(20.dp).clip(RoundedCornerShape(4.dp)).background(if (on) kit.accent else Color.Transparent)
            .border(2.dp, if (on) kit.accent else kit.sub, RoundedCornerShape(4.dp)), contentAlignment = Alignment.Center) {
            if (on) Icon(SuiteIcons.named("check"), null, Modifier.size(16.dp), tint = Color.White)
        }
    }
}

@Composable
private fun EditField(formatted: FormattedState, block: MarkupBlock?, range: Range16, style: TextStyle, onEnter: () -> Unit, onIdle: () -> Unit) {
    val focus = remember { FocusRequester() }
    // The formatted look is computed in composition for the current text.
    val styled = if (block != null) styledText(block, range, formatted.field.text)
        else AnnotatedString(formatted.field.text.replace('\u2028', '\n'))
    val transformation = remember(styled) { FieldLook { styled } }
    BasicTextField(
        value = formatted.field,
        onValueChange = { new ->
            val typedReturn = new.text.count { it == '\n' } > formatted.field.text.count { it == '\n' }
            formatted.field = new
            // Return starts a new paragraph (or a table row): applied at once.
            if (typedReturn) onEnter()
        },
        textStyle = style,
        cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
        visualTransformation = transformation,
        modifier = Modifier.fillMaxWidth().focusRequester(focus).testTag("formatted-field"),
    )
    LaunchedEffect(formatted.target) { focus.requestFocus() }
    // A pause in typing applies it: one Undo step per run of typing.
    LaunchedEffect(formatted.field.text) {
        if (formatted.field.text == formatted.base) return@LaunchedEffect
        delay(900)
        onIdle()
    }
}

@Composable
private fun TableBlock(
    formatted: FormattedState,
    block: MarkupBlock,
    index: Int,
    style: TextStyle,
    onStart: (EditTarget, Int?) -> Unit,
    onEnter: () -> Unit,
    onIdle: () -> Unit,
) {
    val rows = (block.cells.maxOfOrNull { it.row } ?: -1) + 1
    val columns = (block.cells.maxOfOrNull { it.column } ?: -1) + 1
    val outline = MaterialTheme.colorScheme.outlineVariant
    Column(Modifier.horizontalScroll(rememberScrollState()).border(BorderStroke(1.dp, outline))) {
        for (r in 0 until rows) Row(Modifier.height(IntrinsicSize.Min)) {
            for (c in 0 until columns) {
                val cellIndex = block.cells.indexOfFirst { it.row == r && it.column == c }
                val cell = block.cells.getOrNull(cellIndex)
                val editing = formatted.target == EditTarget(index, cellIndex) && cell != null
                Box(Modifier.width(140.dp).fillMaxHeight().border(BorderStroke(0.5.dp, outline))
                    .background(if (cell?.header == true) MaterialTheme.colorScheme.surfaceVariant else Color.Transparent)
                    .let { if (cell != null && !editing) it.clickable { onStart(EditTarget(index, cellIndex), null) } else it }
                    .padding(6.dp).testTag("cell-$index-$r-$c")) {
                    val cellStyle = if (cell?.header == true) style.copy(fontWeight = FontWeight.SemiBold) else style
                    if (cell == null) Spacer(Modifier.size(1.dp))
                    else if (editing) EditField(formatted, block, cell.rendered, cellStyle, onEnter, onIdle)
                    else Text(styledText(block, cell.rendered), style = cellStyle, maxLines = 6, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
}

/**
 * A picture of the document: `data:` pictures and the files next to the document the app holds ([bytes]: chosen on
 * this device or read from the granted folder) are shown; others by their address.
 */
@Composable
private fun PictureView(src: String, bytes: ByteArray?, modifier: Modifier = Modifier) {
    val bitmap = remember(src, bytes) { (bytes ?: dataUriBytes(src))?.let { BitmapFactory.decodeByteArray(it, 0, it.size)?.asImageBitmap() } }
    if (bitmap != null) {
        Image(bitmap, contentDescription = src.takeUnless { it.startsWith("data:") }, contentScale = ContentScale.Fit,
            modifier = modifier.fillMaxWidth().heightIn(max = 320.dp).testTag("picture"))
    } else {
        Row(modifier.border(BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant), RoundedCornerShape(6.dp)).padding(12.dp)
            .testTag("picture"), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Icon(SuiteIcons.named("picture"), contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(src, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}

/**
 * Offered once per folder: the file's pictures are in a folder the app cannot read. Allowing opens the system folder
 * picker at the file's location; either answer (or cancelling) stops the offer for that folder.
 */
@Composable
private fun PictureFolderNotice(viewModel: Off42ViewModel, fileId: Long) {
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { tree ->
        viewModel.answerPictureFolder(fileId, tree)
    }
    Surface(color = MaterialTheme.colorScheme.secondaryContainer, modifier = Modifier.fillMaxWidth().testTag("picture-folder-notice")) {
        Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
            Text(stringResource(R.string.picture_folder_notice), style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSecondaryContainer)
            Row(Modifier.align(Alignment.End), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TextButton(onClick = { viewModel.declinePictureFolder(fileId) }, modifier = Modifier.testTag("picture-folder-later")) {
                    Text(stringResource(R.string.picture_folder_not_now))
                }
                TextButton(onClick = { picker.launch(viewModel.sourceOf(fileId)) }, modifier = Modifier.testTag("picture-folder-allow")) {
                    Text(stringResource(R.string.picture_folder_allow))
                }
            }
        }
    }
}
