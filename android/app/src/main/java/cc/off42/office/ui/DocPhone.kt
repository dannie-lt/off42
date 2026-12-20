package cc.off42.office.ui

import cc.off42.office.typesOnPage
import cc.off42.office.DocCommand
import cc.off42.office.DocMatch
import cc.off42.office.docMatches
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.height
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.alpha
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.graphics.Color
import androidx.compose.foundation.background
import androidx.compose.ui.unit.sp
import cc.off42.office.ui.theme.LocalKit
import android.content.Context
import android.os.Bundle
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.print.PageRange
import android.print.PrintAttributes
import android.print.PrintDocumentAdapter
import android.print.PrintDocumentInfo
import android.print.PrintManager
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.size
import cc.off42.office.FileContent
import cc.off42.office.Off42ViewModel
import cc.off42.office.OpenedFile
import cc.off42.office.R
import cc.off42.office.UiState
import cc.off42.office.documentPdfFor
import cc.off42.office.engine
import cc.off42.office.ui.theme.LocalMobile
import java.io.FileOutputStream
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The phone's app bar (the kit's 64 bar): a leading button (back, or the accent check that ends editing), the title
 * with the file state, then at most three actions and More.
 */
@Composable
fun PhoneTopBar(
    title: String,
    subtitle: String?,
    leadingIcon: String,
    leadingLabel: String,
    leadingTag: String,
    onLeading: () -> Unit,
    actions: @Composable () -> Unit,
) {
    val kit = LocalKit.current
    Box(Modifier.testTag("editor-top-bar")) {
        KitAppBar(title, subtitle, navIcon = leadingIcon, navLabel = leadingLabel, navTag = leadingTag, onNav = onLeading,
            navTint = if (leadingIcon == "check") kit.accentText else Color.Unspecified) { actions() }
    }
}

/** More (the kit's menu card) of a phone editor: [extra] items, then Save As…, Share and Print. */
@Composable
fun PhoneMenu(viewModel: Off42ViewModel, file: OpenedFile, onSaveAs: () -> Unit, print: (suspend (OpenedFile) -> ByteArray)?,
              extra: @Composable (close: () -> Unit) -> Unit = {}) {
    var open by remember { mutableStateOf(false) }
    var sending by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    if (sending) {
        val state by viewModel.state.collectAsStateWithLifecycle()
        state.files.firstOrNull { it.id == file.id }?.let { SendSheet(viewModel, it) { sending = false } }
    }
    Box {
        KitIconButton("more", stringResource(R.string.more_options), "share", { open = true })
        KitMenu(open, { open = false }) {
            Box(Modifier.testTag("editor-menu"))
            extra { open = false }
            KitMenuItem("download", stringResource(R.string.save_as_dialog), "save-as") {
                open = false; scope.launch { viewModel.flushEdits(file.id); onSaveAs() }
            }
            KitMenuItem("share", stringResource(R.string.share), "share-file") {
                open = false
                scope.launch { viewModel.flushEdits(file.id); sending = true }
            }
            if (print != null) KitMenuItem("print", stringResource(R.string.print), "print") {
                open = false
                scope.launch {
                    viewModel.flushEdits(file.id)
                    val latest = viewModel.state.value.files.firstOrNull { it.id == file.id } ?: return@launch
                    printPdf(context, scope, latest.name) { print(latest) }
                }
            }
        }
    }
}

/**
 * Send (mobile v3 ShareOut): the file with its size, Send as (its own format, or PDF/DOCX made as Save As makes
 * them), and Send, which hands the copy to the system share sheet (mail, messages, cloud and other apps).
 * A PDF can be sent smaller and without hidden data (metadata, scripts, attachments); a picture without its location.
 */
@Composable
fun SendSheet(viewModel: Off42ViewModel, file: OpenedFile, onDismiss: () -> Unit) {
    val kit = cc.off42.office.ui.theme.LocalKit.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val own = file.extension.lowercase()
    val formats = buildList {
        add(own)
        if (file.kind != cc.off42.mobile.FileKind.PDF && file.kind != cc.off42.mobile.FileKind.IMAGE && own != "pdf") add("pdf")
        if (file.kind == cc.off42.mobile.FileKind.DOCUMENT && own != "docx") add("docx")
    }.distinct()
    var chosen by remember { mutableStateOf(own) }
    var preparing by remember { mutableStateOf(false) }
    var compress by remember { mutableStateOf(false) }
    var strip by remember { mutableStateOf(false) }
    val pdfOut = chosen == "pdf"
    val picture = file.kind == cc.off42.mobile.FileKind.IMAGE && chosen == own
    // A picture is sent as it is (its provenance kept); Remove location says what it does to the provenance.
    val credentials = picture && viewModel.cachedProvenance(file)?.hasAny() == true
    KitSheet(stringResource(R.string.send_title), "send-sheet", onDismiss, primary = stringResource(R.string.send_title) to {
        preparing = true
        scope.launch {
            try {
                val bytes = cc.off42.office.engine {
                    val converted = viewModel.convertedBytes(file, chosen, dropPackageParts = true)
                    when {
                        pdfOut -> Off42ViewModel.PdfSaveOptions(compress = compress, sanitize = strip).let { if (it.any) it.apply(converted) else converted }
                        picture && strip -> cc.off42.mobile.imageStripLocation(converted)
                        else -> converted
                    }
                }
                // Keep the sheet alive until the copy exists and the chooser has received it.
                // A second launch in this sheet's scope would be cancelled by onDismiss.
                val intent = shareIntent(context, "${file.stem}.$chosen", cc.off42.mobile.mimeType(chosen), bytes)
                context.startActivity(android.content.Intent.createChooser(intent, null))
                onDismiss()
            } catch (e: kotlinx.coroutines.CancellationException) { throw e }
            catch (e: Exception) { viewModel.notify(e.message ?: e.toString(), true) }
            finally { preparing = false }
        }
    }, primaryEnabled = !preparing, primaryTag = "send-confirm") {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            androidx.compose.material3.Icon(SuiteIcons.named("file"), null, Modifier.size(32.dp), tint = kit.accentText)
            Column {
                Text("${file.stem}.$chosen", color = kit.text, fontSize = 15.sp, modifier = Modifier.testTag("send-name"))
                Text(formatSize(file.bytes.size.toLong()), color = kit.sub, fontSize = 12.sp)
            }
        }
        if (formats.size > 1) {
            KitLabel(stringResource(R.string.send_as))
            KitChoices(formats, chosen, { formatChip(it) }, { "send-$it" }) { chosen = it }
        }
        KitSheetRow("compress", stringResource(R.string.send_compress), "send-compress",
            subtitle = if (pdfOut) stringResource(R.string.pdf_opt_smaller_note) else stringResource(R.string.send_pdf_only),
            enabled = pdfOut, trailing = { KitSwitch(compress && pdfOut, "send-compress-switch", enabled = pdfOut) { compress = it } }) { compress = !compress }
        KitSheetRow("eraser", stringResource(if (picture) R.string.img_remove_location else R.string.send_strip), "send-strip",
            subtitle = if (pdfOut) stringResource(R.string.pdf_opt_clean_note)
                else if (picture) stringResource(R.string.prov_strip_note).takeIf { credentials } else stringResource(R.string.send_pdf_only),
            enabled = pdfOut || picture, trailing = { KitSwitch(strip && (pdfOut || picture), "send-strip-switch", enabled = pdfOut || picture) { strip = it } }) { strip = !strip }
        if (preparing) LinearProgressIndicator(Modifier.fillMaxWidth())
    }
}

/**
 * Prints a PDF made by [make] through the system print dialog (which also offers "Save as PDF"); the PDF is drawn
 * by the engine, the same pages as Save As PDF.
 */
fun printPdf(context: Context, scope: CoroutineScope, name: String, make: suspend () -> ByteArray) {
    val manager = context.getSystemService(Context.PRINT_SERVICE) as? PrintManager ?: return
    var pdf: ByteArray? = null
    manager.print(name, object : PrintDocumentAdapter() {
        override fun onLayout(old: PrintAttributes?, new: PrintAttributes?, cancel: CancellationSignal?, callback: LayoutResultCallback, extras: Bundle?) {
            if (cancel?.isCanceled == true) { callback.onLayoutCancelled(); return }
            scope.launch {
                try {
                    val bytes = pdf ?: make().also { pdf = it }
                    val info = PrintDocumentInfo.Builder(name.substringBeforeLast('.') + ".pdf")
                        .setContentType(PrintDocumentInfo.CONTENT_TYPE_DOCUMENT).build()
                    callback.onLayoutFinished(info, old != new || bytes.isNotEmpty())
                } catch (e: Exception) { callback.onLayoutFailed(e.message) }
            }
        }

        override fun onWrite(pages: Array<out PageRange>?, destination: ParcelFileDescriptor, cancel: CancellationSignal?, callback: WriteResultCallback) {
            scope.launch {
                try {
                    val bytes = pdf ?: make().also { pdf = it }
                    withContext(Dispatchers.IO) { FileOutputStream(destination.fileDescriptor).use { it.write(bytes) } }
                    callback.onWriteFinished(arrayOf(PageRange.ALL_PAGES))
                } catch (e: Exception) { callback.onWriteFailed(e.message) }
            }
        }
    }, null)
}

/**
 * DOC42 on a phone (mobile v3, canvas DocRead, DocEdit, DocFind, DocMenu, DocPages) for Word, OpenDocument and RTF
 * files: the document opens for reading with large reflowed text (or for editing when Settings > Open for reading is
 * off); the extended FAB "Edit" starts editing (type in the text, the tool strip A / + / B I U / lists); the accent
 * check ends it, Undo and Redo are in the edit bar. Find (with a counter and up/down), View: Pages, document info,
 * Save As, Share and Print are in the bar and More. Edits are saved in place automatically.
 */
@Composable
fun DocPhoneScreen(viewModel: Off42ViewModel, file: OpenedFile, state: UiState) {
    val context = LocalContext.current
    var editing by rememberSaveable(file.id) { mutableStateOf(!readsFirst(context)) }
    var searching by rememberSaveable(file.id) { mutableStateOf(false) }
    var query by rememberSaveable(file.id) { mutableStateOf("") }
    var hit by rememberSaveable(file.id) { mutableIntStateOf(0) }
    var hits by remember(file.id) { mutableIntStateOf(0) }
    var replacement by rememberSaveable(file.id) { mutableStateOf("") }
    var matchCase by rememberSaveable(file.id) { mutableStateOf(false) }
    var wholeWord by rememberSaveable(file.id) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    /** Replaces the current match, or all of them, as one Undo step (the engine's insert_text/delete commands). */
    fun replace(all: Boolean) {
        scope.launch {
            val snapshot = viewModel.documentSnapshot(file.id) ?: return@launch
            val found = docMatches(snapshot.blocks, query, matchCase, wholeWord)
            if (found.isEmpty()) return@launch
            val chosen = if (all) found else listOf(found[hit.mod(found.size)])
            // From the end backwards, so earlier offsets stay valid.
            val commands = chosen.sortedWith(compareByDescending<DocMatch> { it.index }.thenByDescending { it.from })
                .map { DocCommand.replace(it.id, it.from, it.to, replacement) }
            runCatching { viewModel.documentApply(file.id, commands.joinToString(",", "[", "]")) }
                .onFailure { viewModel.notify(it.message ?: it.toString(), true) }
        }
    }
    var choosing by rememberSaveable(file.id) { mutableStateOf(false) }
    var details by rememberSaveable(file.id) { mutableStateOf(false) }
    var comments by rememberSaveable(file.id) { mutableStateOf(false) }
    // The printed page count (the layout of Pages and PDF), shown while reading.
    val pageCount by androidx.compose.runtime.produceState<Int?>(null, file.version) { value = viewModel.documentPageCount(file.id) }
    // The phone reads in the reflowed view; "View: Pages" in More shows the print layout.
    var pages by rememberSaveable(file.id) { mutableStateOf(false) }
    val list = rememberLazyListState()
    val rendered = rememberEnginePages(file, pages) { documentPdfFor(it) }
    val content = file.content as? FileContent.Document ?: return
    BackHandler {
        when {
            searching -> { searching = false; query = "" }
            editing -> editing = false
            else -> viewModel.leave(file.id)
        }
    }
    val dirty = viewModel.editorDirty(file.id)
    val kit = LocalKit.current
    Column(Modifier.fillMaxSize().background(kit.bg).imePadding().testTag("file-detail")) {
        val more: @Composable () -> Unit = {
            PhoneMenu(viewModel, file, onSaveAs = { choosing = true }, print = { engine { documentPdfFor(it) } }) { close ->
                KitMenuItem("search", stringResource(R.string.text_find), "doc-find") { close(); pages = false; searching = true }
                KitMenuItem("pages", stringResource(R.string.view_pages_menu), "view-pages", selected = pages) {
                    close(); pages = !pages; if (pages) { editing = false; searching = false }
                }
                KitMenuItem("info", stringResource(R.string.doc_info), "doc-info") { close(); details = true }
                KitMenuDivider()
            }
        }
        if (searching) {
            val focus = remember { FocusRequester() }
            KitSearchBar(query, { query = it; hit = 0 }, stringResource(R.string.text_find), onBack = { searching = false; query = "" },
                count = if (query.isEmpty()) null else if (hits == 0) "0" else stringResource(R.string.match_of, hit.mod(hits) + 1, hits),
                onStep = { hit += it }, fieldTag = "doc-search-field", countTag = "doc-search-count", nextTag = "doc-search-next", focus = focus)
            LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
            // Replace (canvas DocFind): the replacement, Replace and All, then the Aa and Whole word chips.
            if (content.info.paragraphs > 0uL && typesOnPage(file.extension)) Column(Modifier.fillMaxWidth().background(kit.bg)) {
                Row(Modifier.fillMaxWidth().padding(start = 56.dp, end = 8.dp, top = 6.dp, bottom = 6.dp),
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Box(Modifier.weight(1f).height(48.dp).clip(RoundedCornerShape(24.dp)).background(kit.surf).padding(horizontal = 16.dp),
                        contentAlignment = Alignment.CenterStart) {
                        if (replacement.isEmpty()) Text(stringResource(R.string.replace_with), color = kit.dim, fontSize = 16.sp, maxLines = 1)
                        BasicTextField(replacement, { replacement = it }, singleLine = true, textStyle = TextStyle(color = kit.text, fontSize = 16.sp),
                            cursorBrush = SolidColor(kit.accent), modifier = Modifier.fillMaxWidth().testTag("doc-replace-field"))
                    }
                    KitChip(stringResource(R.string.replace_one), false, "doc-replace") { replace(false) }
                    KitChip(stringResource(R.string.replace_all), false, "doc-replace-all") { replace(true) }
                }
                HorizontalDivider(color = kit.line)
                KitChipRow {
                    KitChip("Aa", matchCase, "doc-match-case") { matchCase = !matchCase; hit = 0 }
                    KitChip(stringResource(R.string.whole_word), wholeWord, "doc-whole-word") { wholeWord = !wholeWord; hit = 0 }
                }
            }
        } else if (editing) {
            KitEditBar(file.name, null, onDone = { editing = false }, onUndo = { viewModel.undoRedo(file.id, true) },
                onRedo = { viewModel.undoRedo(file.id, false) }, canUndo = dirty || file.id in state.previous,
                canRedo = !dirty && file.id in state.following) { more() }
        } else {
            PhoneTopBar(file.name, fileStateText(file, state, dirty), "back", stringResource(R.string.back), "back",
                onLeading = { viewModel.leave(file.id) }) {
                if (!pages) KitIconButton("search", stringResource(R.string.text_find), "doc-search", { searching = true })
                // Comments (mobile v3 DocComments): the thread list with reply, resolve and remove.
                KitIconButton("comment", stringResource(R.string.comments), "doc-comments", { comments = true }, enabled = typesOnPage(file.extension))
                more()
            }
        }
        if (state.busy) LinearProgressIndicator(Modifier.fillMaxWidth().testTag("busy"))
        Box(Modifier.weight(1f).fillMaxWidth()) {
            if (pages) DocumentPages(content.html, Modifier.fillMaxSize().testTag("doc-preview"), rendered, list)
            else PageTyping(viewModel, file, Modifier.fillMaxSize().testTag("doc-preview"), editing = editing,
                query = if (searching) query else "", hit = hit, onHits = { hits = it }, matchCase = matchCase, wholeWord = wholeWord)
            if (!editing && !searching) {
                KitFab("pen", stringResource(R.string.edit_office), "edit-start", { pages = false; editing = true },
                    Modifier.align(Alignment.BottomEnd).padding(16.dp))
            }
            if (!editing && !searching) pageCount?.let { count ->
                Text(stringResource(R.string.pdf_pages_count, count), Modifier.align(Alignment.BottomStart).padding(16.dp)
                    .clip(RoundedCornerShape(14.dp)).background(kit.toast).padding(horizontal = 12.dp, vertical = 6.dp).testTag("doc-page-count"),
                    color = kit.toastText, fontSize = 13.sp)
            }
        }
    }
    if (choosing) SaveAsFlow(viewModel, file, 0) { choosing = false }
    if (comments) DocCommentsSheet(viewModel, file) { comments = false }
    if (details) KitSheet(stringResource(R.string.doc_info), "doc-info-sheet", { details = false }) {
        val info = content.info
        Text(formatName(file.extension) + " · " + stringResource(R.string.doc_stats, info.words.toString(),
            info.characters.toString(), info.paragraphs.toString()), Modifier.testTag("doc-stats"), fontSize = 15.sp, color = kit.text)
        fileStateText(file, state, dirty)?.let { Text(it, fontSize = 13.sp, color = kit.sub) }
    }
}

/**
 * Comments (mobile v3 DocComments): each thread with the commented text, author and date, its replies, Reply,
 * Resolve and Remove; each change is one Undo step of the file, saved in its own format (DOCX keeps resolved
 * threads; ODT cannot store them, so saving one there reports it). New comments are added from "+" while editing.
 */
@Composable
fun DocCommentsSheet(viewModel: Off42ViewModel, file: OpenedFile, onDismiss: () -> Unit) {
    val kit = LocalKit.current
    val scope = rememberCoroutineScope()
    var notes by remember { mutableStateOf<List<cc.off42.office.DocNote>?>(null) }
    LaunchedEffect(file.version) {
        val loaded = viewModel.documentSnapshot(file.id)?.comments.orEmpty()
        withContext(Dispatchers.Main) { notes = loaded }
    }
    val author = stringResource(R.string.doc_comment_author)
    fun apply(command: String) = scope.launch {
        runCatching { viewModel.documentApply(file.id, "[$command]") }.onFailure { viewModel.notify(it.message ?: it.toString(), true) }
    }
    KitSheet(stringResource(R.string.comments), "comments-sheet", onDismiss) {
        val all = notes ?: return@KitSheet LinearProgressIndicator(Modifier.fillMaxWidth().testTag("comments-loading"))
        val threads = all.filter { it.replyTo == null }
        if (threads.isEmpty()) Text(stringResource(R.string.doc_no_comments), Modifier.testTag("comments-empty"), color = kit.sub, fontSize = 14.sp)
        threads.forEachIndexed { i, note ->
            Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(kit.surf).padding(14.dp)
                .then(if (note.resolved) Modifier.alpha(0.6f) else Modifier).testTag("comment-$i"), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                if (note.quote.isNotBlank()) Text("“${note.quote}”", color = kit.sub, fontSize = 13.sp, maxLines = 2)
                (listOf(note) + all.filter { it.replyTo == note.id }).forEachIndexed { r, n ->
                    Column(Modifier.padding(start = if (r == 0) 0.dp else 14.dp)) {
                        Text(listOf(n.author, n.date.take(10)).filter { it.isNotBlank() }.joinToString(" · "), color = kit.sub, fontSize = 12.sp)
                        Text(n.text, color = kit.text, fontSize = 15.sp, modifier = Modifier.testTag("comment-$i-text-$r"))
                    }
                }
                var reply by remember(note.id) { mutableStateOf("") }
                KitField(reply, { reply = it }, "comment-$i-reply-field", stringResource(R.string.doc_reply))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    KitChip(stringResource(R.string.doc_reply), false, "comment-$i-reply") {
                        if (reply.isNotBlank()) { apply(DocCommand.reply(note.id, reply.trim(), author)); reply = "" }
                    }
                    KitChip(stringResource(R.string.doc_resolved), note.resolved, "comment-$i-resolve") { apply(DocCommand.resolve(note.id, !note.resolved)) }
                    KitChip(stringResource(R.string.doc_remove), false, "comment-$i-delete") { apply(DocCommand.deleteComment(note.id)) }
                }
            }
        }
    }
}
