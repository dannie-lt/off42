package cc.off42.office.ui

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color as AndroidColor
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconToggleButton
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import cc.off42.office.ui.theme.LocalPaper
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import cc.off42.mobile.PdfInfo
import cc.off42.office.Off42ViewModel
import cc.off42.office.OpenedFile
import cc.off42.office.R
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/**
 * Renders PDF pages on the device with Android's PdfRenderer. It needs a file descriptor, so the bytes are copied
 * to a private cache file for as long as the pages are shown. One page is open at a time (PdfRenderer is not
 * thread-safe).
 */
class PdfPages private constructor(private val file: File, private val renderer: PdfRenderer) : AutoCloseable {
    private val lock = Mutex()
    val count: Int = renderer.pageCount

    @Volatile
    private var closed = false

    /** Page width / height, or null once closed. */
    suspend fun aspect(index: Int): Float? = lock.withLock {
        if (closed) return@withLock null
        withContext(Dispatchers.IO) { renderer.openPage(index).use { it.width.toFloat() / it.height.toFloat() } }
    }

    /** Page width and height in points, or null once closed. */
    suspend fun size(index: Int): Pair<Float, Float>? = lock.withLock {
        if (closed) return@withLock null
        withContext(Dispatchers.IO) { renderer.openPage(index).use { it.width.toFloat() to it.height.toFloat() } }
    }

    /** The page at a pixel width, or null once closed. */
    suspend fun render(index: Int, widthPx: Int): Bitmap? = lock.withLock {
        if (closed) return@withLock null
        withContext(Dispatchers.IO) {
            renderer.openPage(index).use { page ->
                val width = widthPx.coerceIn(64, 2400)
                val height = (width.toLong() * page.height / page.width).toInt().coerceAtLeast(1)
                val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
                bitmap.eraseColor(AndroidColor.WHITE)
                page.render(bitmap, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                bitmap
            }
        }
    }

    /** Closes once no page is being rendered; later calls to [aspect] and [render] return null. */
    override fun close() {
        if (closed) return
        closed = true
        CoroutineScope(Dispatchers.IO).launch {
            lock.withLock {
                runCatching { renderer.close() }
                file.delete()
            }
        }
    }

    companion object {
        /** Opens PDF bytes, or returns the reason PdfRenderer refused them (for example a password). */
        suspend fun open(context: Context, bytes: ByteArray): Result<PdfPages> = withContext(Dispatchers.IO) {
            val folder = File(context.cacheDir, "render").apply { mkdirs() }
            val file = File.createTempFile("page", ".pdf", folder)
            runCatching {
                file.writeBytes(bytes)
                PdfPages(file, PdfRenderer(ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)))
            }.onFailure { file.delete() }
        }
    }
}

/** Search hits drawn over the pages, [current] stronger. */
class PdfHighlights(val hits: List<cc.off42.mobile.PdfSearchHit>, val current: Int)

val LocalPdfHighlights = androidx.compose.runtime.compositionLocalOf<PdfHighlights?> { null }

/** Opens PDF bytes for rendering while the composable is shown. */
@Composable
fun rememberPdfPages(key: Any, bytes: ByteArray): Result<PdfPages>? {
    val context = LocalContext.current
    val pages by produceState<Result<PdfPages>?>(null, key, bytes) { value = null; value = PdfPages.open(context, bytes) }
    // Capture this value: the effect of a previous value must close that renderer, not the current one.
    val current = pages
    DisposableEffect(current) { onDispose { current?.getOrNull()?.close() } }
    return current
}

/** Signatures and stamps for a PDF, in a bottom sheet over it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PdfArtworkSheet(viewModel: Off42ViewModel, file: OpenedFile, onPlace: ((ByteArray) -> Unit)? = null, onClose: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().fillMaxHeight(0.9f)) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(stringResource(R.string.section_marks), style = MaterialTheme.typography.titleMedium)
                    Text(file.name, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                TextButton(onClick = onClose, modifier = Modifier.testTag("close-pdf-artwork")) {
                    Text(stringResource(R.string.back))
                }
            }
            BoxWithConstraints(Modifier.fillMaxSize()) { MarksScreen(viewModel, wide = maxWidth >= 640.dp, onPlace = onPlace) }
        }
    }
}

/**
 * The pages of a PDF on the desk with the page number in the status bar. On a phone the page tools (rotate,
 * extract, pen, text, highlight, rectangle, signatures and stamps) sit along the bottom, as the markup strip on the
 * Mac (approved pages 8 and 12); on a tablet they are in the toolbar ([tools] false). With a markup tool chosen, or
 * a signature being placed, the page it works on is shown alone with the markup overlay.
 */
@Composable
fun PdfViewer(viewModel: Off42ViewModel, file: OpenedFile, info: PdfInfo, busy: Boolean, pages: Result<PdfPages>?,
              list: androidx.compose.foundation.lazy.LazyListState, page: Int, tools: Boolean, markup: PdfMarkupState,
              phone: Boolean = false, onArtwork: () -> Unit) {
    if (info.encrypted) {
        Text(stringResource(R.string.pdf_encrypted), Modifier.padding(16.dp).testTag("pdf-encrypted"))
        return
    }
    val count = pages?.getOrNull()?.count ?: info.pages.toInt()
    val renderer = pages?.getOrNull()
    Column(Modifier.fillMaxSize()) {
    if (markup.active && renderer != null) PdfMarkupPage(viewModel, file, renderer, markup, Modifier.weight(1f))
    else LazyColumn(Modifier.weight(1f).fillMaxWidth().background(LocalPaper.current.desk).testTag("pdf-pages"), state = list,
        contentPadding = PaddingValues(top = 12.dp, bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        when (val result = pages) {
            null -> item { CircularProgressIndicator(Modifier.padding(24.dp)) }
            else -> result.fold(
                onSuccess = { renderer -> items(renderer.count, key = { it }) { index -> PdfPage(renderer, index) } },
                onFailure = { e -> item { ErrorText(e.message ?: e.toString(), Modifier.padding(16.dp)) } },
            )
        }
    }
    val shown = if (markup.active) markup.page else page
    // Phones (mobile v3 PdfRead): the page count is a pill over the pages; the tools are a kit strip while editing.
    if (phone) {
        if (tools) KitToolStrip(tag = "pdf-tools") {
            if (markup.active) KitToolGroup { KitTool("check", stringResource(R.string.done), "pdf-markup-done") { markup.finish() } }
            KitToolGroup {
                if (info.editable) {
                    PdfTool.entries.forEach { tool ->
                        KitTool(tool.icon, stringResource(tool.label), tool.tag, active = markup.tool == tool, enabled = !busy) {
                            markup.choose(tool, if (markup.active) markup.page else page)
                        }
                    }
                }
                KitTool("sign", stringResource(R.string.section_marks), "pdf-artwork", onClick = onArtwork)
            }
            if (info.editable) KitToolGroup {
                KitTool("rotate", stringResource(R.string.image_rotate), "pdf-rotate-$page", enabled = !busy && !markup.active) {
                    viewModel.editPdfPage(file, page, false)
                }
                KitTool("pageRemove", stringResource(R.string.pdf_extract_page), "pdf-extract-$page", enabled = !busy && !markup.active) {
                    viewModel.editPdfPage(file, page, true)
                }
            }
        }
        return@Column
    }
    if (count > 0) EditorStatusBar(stringResource(R.string.pdf_page, shown + 1, count)) {
        if (markup.active) TextButton(onClick = { markup.finish() }, modifier = Modifier.testTag("pdf-markup-done")) {
            Text(stringResource(R.string.done))
        }
    }
    if (tools) {
        HorizontalDivider()
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 4.dp, vertical = 4.dp).testTag("pdf-tools"),
            verticalAlignment = Alignment.CenterVertically) {
            if (info.editable) {
                IconButton(onClick = { viewModel.editPdfPage(file, page, false) }, enabled = !busy && !markup.active, modifier = Modifier.testTag("pdf-rotate-$page")) {
                    Icon(SuiteIcons.named("rotate"), stringResource(R.string.image_rotate))
                }
                IconButton(onClick = { viewModel.editPdfPage(file, page, true) }, enabled = !busy && !markup.active, modifier = Modifier.testTag("pdf-extract-$page")) {
                    Icon(SuiteIcons.named("pageRemove"), stringResource(R.string.pdf_extract_page))
                }
                PdfTool.entries.forEach { tool ->
                    IconToggleButton(markup.tool == tool, { markup.choose(tool, if (markup.active) markup.page else page) }, enabled = !busy,
                        modifier = Modifier.testTag(tool.tag)) {
                        Icon(SuiteIcons.named(tool.icon), stringResource(tool.label))
                    }
                }
            }
            IconButton(onClick = onArtwork, modifier = Modifier.testTag("pdf-artwork")) {
                Icon(SuiteIcons.named("sign"), stringResource(R.string.section_marks))
            }
        }
    }
    }
}

@Composable
internal fun PdfInfoTable(info: PdfInfo) {
    val rows = buildList {
        add(stringResource(R.string.pdf_pages) to info.pages.toString())
        info.metadata.forEach { add(it.key to it.value) }
        if (info.bookmarks.isNotEmpty()) add(stringResource(R.string.pdf_bookmarks) to info.bookmarks.joinToString(" · "))
        if (info.attachments.isNotEmpty()) add(stringResource(R.string.pdf_attachments) to info.attachments.joinToString(", "))
        if (info.formFields.isNotEmpty()) add(stringResource(R.string.pdf_form_fields) to info.formFields.joinToString(", ") { it.name })
    }
    Column(Modifier.padding(horizontal = 16.dp).testTag("pdf-info"), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        rows.forEach { (key, value) ->
            Row {
                Text(key, Modifier.widthIn(min = 120.dp, max = 160.dp).padding(end = 12.dp), fontWeight = FontWeight.SemiBold,
                    style = MaterialTheme.typography.bodySmall)
                Text(value, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

/** One page, rendered at the width it is shown. */
@Composable
fun PdfPage(pages: PdfPages, index: Int, maxWidth: androidx.compose.ui.unit.Dp = 900.dp) {
    val label = stringResource(R.string.pdf_page, index + 1, pages.count)
    BoxWithConstraints(Modifier.fillMaxWidth().padding(horizontal = 16.dp), contentAlignment = Alignment.Center) {
        val width = minOf(this.maxWidth, maxWidth)
        val px = with(LocalDensity.current) { width.roundToPx() }
        val aspect by produceState(0.7071f, pages, index) { pages.aspect(index)?.let { value = it } }
        val bitmap by produceState<Bitmap?>(null, pages, index, px) { value = pages.render(index, px) }
        Surface(shadowElevation = 2.dp, modifier = Modifier.widthIn(max = width).fillMaxWidth().aspectRatio(aspect)
            .semantics { contentDescription = label }.testTag("pdf-page-$index")) {
            Box(Modifier.background(Color.White), contentAlignment = Alignment.Center) {
                val image = remember(bitmap) { bitmap?.asImageBitmap() }
                if (image != null) Image(image, contentDescription = null, modifier = Modifier.fillMaxSize())
                else CircularProgressIndicator()
                // Search hits (mobile v3 PdfSearch): the engine's rects in points from the bottom left.
                val highlights = LocalPdfHighlights.current
                val rects = highlights?.hits?.withIndex()?.filter { it.value.page.toInt() == index }.orEmpty()
                if (rects.isNotEmpty()) {
                    val points by produceState<Pair<Float, Float>?>(null, pages, index) { value = pages.size(index) }
                    points?.let { (w, h) ->
                        androidx.compose.foundation.Canvas(Modifier.fillMaxSize().testTag("pdf-hits-$index")) {
                            rects.forEach { (n, hit) ->
                                val colour = if (n == highlights!!.current) Color(0x88FF9800) else Color(0x55FFEB3B)
                                hit.rects.forEach { r ->
                                    drawRect(colour, androidx.compose.ui.geometry.Offset((r.x0 / w * size.width).toFloat(), ((h - r.y1) / h * size.height).toFloat()),
                                        androidx.compose.ui.geometry.Size(((r.x1 - r.x0) / w * size.width).toFloat(), ((r.y1 - r.y0) / h * size.height).toFloat()))
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
