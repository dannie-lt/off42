package cc.off42.office.ui

import cc.off42.office.readPickedFile

import cc.off42.office.ui.theme.LocalKit
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconToggleButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SecondaryTabRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import cc.off42.office.DocCommand
import cc.off42.office.DocRun
import cc.off42.office.DocSnapshot
import cc.off42.office.Off42ViewModel
import cc.off42.office.OpenedFile
import cc.off42.office.R
import cc.off42.office.charOffset
import cc.off42.office.ui.theme.LocalMobile
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Fonts offered in the "A" sheet (the file keeps the name; the device draws a matching family). */
val documentFonts = listOf("Arial", "Calibri", "Times New Roman", "Georgia", "Courier New")

/** Text colours of the "A" sheet ("none" is the automatic colour). */
val textColours = listOf("none", "#6B7280", "#D93025", "#E8710A", "#188038", "#1A73E8", "#8430CE")

/** Highlight colours ("none" removes it). */
val highlightColours = listOf("none", "#FFF59D", "#B9F6CA", "#BBDEFB", "#F8BBD0", "#FFE0B2", "#E1BEE7")

/**
 * The range a text format applies to (UTF-16, in the paragraph text): the selection, or the word at the caret when
 * nothing is selected (as the desktop apps do for B/I/U without a selection).
 */
internal fun formatRange(typing: PageTypingState): TextRange? {
    val text = typing.text
    val sel = typing.selection
    if (!sel.collapsed) return sel
    var from = sel.start
    var to = sel.start
    while (from > 0 && text[from - 1].isLetterOrDigit()) from--
    while (to < text.length && text[to].isLetterOrDigit()) to++
    return if (to > from) TextRange(from, to) else null
}

/** Whether every character of [range] has [mark] (false while typing is still pending). */
internal fun marksAll(typing: PageTypingState, range: TextRange?, mark: (DocRun) -> Boolean): Boolean {
    val block = typing.block() ?: return false
    if (range == null || typing.dirty) return false
    var pos = 0
    var any = false
    for (run in block.runs) {
        val end = pos + run.text.length
        if (end > range.min && pos < range.max) { if (!mark(run)) return false; any = true }
        pos = end
    }
    return any
}

/** The run at the start of [range], for the sheet's current font, size and colours. */
private fun runAt(typing: PageTypingState, range: TextRange?): DocRun? {
    val block = typing.block() ?: return null
    var pos = 0
    val at = range?.min ?: typing.selection.start
    for (run in block.runs) {
        val end = pos + run.text.length
        if (at < end || run == block.runs.last()) return run
        pos = end
    }
    return null
}

/** A text-style command over [range] of the current paragraph (offsets in characters). */
private fun textCommand(typing: PageTypingState, range: TextRange?, make: (Long, Int, Int) -> String): List<String> {
    val block = typing.block() ?: return emptyList()
    val r = range ?: return emptyList()
    val text = typing.text
    return listOf(make(block.id, charOffset(text, r.min), charOffset(text, r.max)))
}

/**
 * The bar above the keyboard (mobile v2): "A" (format sheet), "+" (insert sheet), B I U, bulleted and numbered
 * lists, indent. Each tap is one Undo step.
 */
@Composable
fun KeyboardBar(viewModel: Off42ViewModel, file: OpenedFile, typing: PageTypingState, run: ((DocSnapshot) -> List<String>) -> Unit) {
    var sheet by rememberSaveable { mutableStateOf<String?>(null) }
    val block = typing.block()
    val range = formatRange(typing)
    // The kit's tool strip above the keyboard: A (format) and + (insert) first, then marks and lists.
    KitToolStrip(tag = "page-format-bar") {
        KitToolGroup {
            KitTool("textColor", stringResource(R.string.cell_format), "page-format", enabled = block != null) { sheet = "format" }
            KitTool("plus", stringResource(R.string.text_insert), "page-insert", enabled = block != null) { sheet = "insert" }
        }
        KitToolGroup {
            MarkToggle(typing, range, "bold", "bold", R.string.text_bold, { it.bold }, run)
            MarkToggle(typing, range, "italic", "italic", R.string.text_italic, { it.italic }, run)
            MarkToggle(typing, range, "underline", "underline", R.string.text_underline, { it.underline }, run)
        }
        KitToolGroup {
            ListToggle(typing, "bullet_list", "bulletList", R.string.style_bullet_list, "page-bullets", run)
            ListToggle(typing, "numbered_list", "numberedList", R.string.style_numbered_list, "page-numbered", run)
            KitTool("indentLess", stringResource(R.string.indent_less), "page-outdent", enabled = (block?.leftIndent ?: 0.0) > 0) {
                run { listOfNotNull(typing.block()?.let { DocCommand.indent(it.id, it.leftIndent - 36.0) }) }
            }
            KitTool("indentMore", stringResource(R.string.indent_more), "page-indent", enabled = block != null) {
                run { listOfNotNull(typing.block()?.let { DocCommand.indent(it.id, it.leftIndent + 36.0) }) }
            }
        }
    }
    when (sheet) {
        "format" -> FormatSheet(typing, run) { sheet = null }
        "insert" -> InsertSheet(viewModel, file, typing, run) { sheet = null }
    }
}

@Composable
private fun MarkToggle(typing: PageTypingState, range: TextRange?, mark: String, icon: String, label: Int, has: (DocRun) -> Boolean,
                       run: ((DocSnapshot) -> List<String>) -> Unit) {
    val on = marksAll(typing, range, has)
    KitTool(icon, stringResource(label), "page-$mark", active = on, enabled = range != null) {
        run { textCommand(typing, formatRange(typing)) { id, a, b -> DocCommand.mark(id, a, b, mark, !on) } }
    }
}

@Composable
internal fun ListToggle(typing: PageTypingState, style: String, icon: String, label: Int, tag: String, run: ((DocSnapshot) -> List<String>) -> Unit) {
    val block = typing.block()
    val on = block?.style == style
    KitTool(icon, stringResource(label), tag, active = on, enabled = block != null) {
        run { listOfNotNull(typing.block()?.let { DocCommand.style(it.id, if (on) "normal" else style) }) }
    }
}

/** A bottom sheet with a title row and a close button. */
@Composable
fun ToolSheet(title: String, tag: String, onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) =
    KitSheet(title, tag, onDismiss, content = content)

/** The "A" sheet: Text (style, font, size, B I U S, colour, highlight) and Paragraph (alignment, indent, lists). */
@Composable
private fun FormatSheet(typing: PageTypingState, run: ((DocSnapshot) -> List<String>) -> Unit, onDismiss: () -> Unit) {
    var tab by rememberSaveable { mutableIntStateOf(0) }
    ToolSheet(stringResource(R.string.cell_format), "format-sheet", onDismiss) {
        KitTabs(listOf(stringResource(R.string.fmt_text), stringResource(R.string.paragraph)), tab,
            listOf("format-tab-text", "format-tab-paragraph"), { tab = it })
        FormatContents(typing, run, tab)
    }
}

/**
 * The Text (tab 0: style, font, size, B I U S, colour, highlight) or Paragraph (tab 1: alignment, indent, lists)
 * settings of the typed paragraph: the phone's Format sheet and the tablet inspector's tabs.
 */
@Composable
internal fun ColumnScope.FormatContents(typing: PageTypingState, run: ((DocSnapshot) -> List<String>) -> Unit, tab: Int) {
    kotlin.run {
        val block = typing.block()
        val range = formatRange(typing)
        if (tab == 0) {
            StyleChooser(typing, run)
            val current = runAt(typing, range)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                var fonts by remember { mutableStateOf(false) }
                Box(Modifier.weight(1f)) {
                    OutlinedButton(onClick = { fonts = true }, enabled = range != null, modifier = Modifier.fillMaxWidth().testTag("page-font")) {
                        Text(current?.font ?: documentFonts.first(), Modifier.weight(1f), maxLines = 1)
                        Icon(SuiteIcons.named("down"), null)
                    }
                    DropdownMenu(fonts, onDismissRequest = { fonts = false }) {
                        documentFonts.forEach { name ->
                            DropdownMenuItem(text = { Text(name, fontFamily = fontFamilyOf(name)) }, modifier = Modifier.testTag("page-font-$name"),
                                onClick = { fonts = false; run { textCommand(typing, formatRange(typing)) { id, a, b -> DocCommand.font(id, a, b, name) } } })
                        }
                    }
                }
                val size = current?.size ?: 12.0
                IconButton(onClick = { run { textCommand(typing, formatRange(typing)) { id, a, b -> DocCommand.size(id, a, b, (size - 1).coerceAtLeast(1.0)) } } },
                    enabled = range != null, modifier = Modifier.testTag("page-size-down")) {
                    Icon(SuiteIcons.named("minus"), stringResource(R.string.size_smaller))
                }
                Text(size.let { if (it % 1.0 == 0.0) it.toInt().toString() else it.toString() }, Modifier.testTag("page-size"),
                    style = MaterialTheme.typography.titleMedium)
                IconButton(onClick = { run { textCommand(typing, formatRange(typing)) { id, a, b -> DocCommand.size(id, a, b, (size + 1).coerceAtMost(400.0)) } } },
                    enabled = range != null, modifier = Modifier.testTag("page-size-up")) {
                    Icon(SuiteIcons.named("plus"), stringResource(R.string.size_larger))
                }
            }
            Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(LocalKit.current.surf), horizontalArrangement = Arrangement.SpaceEvenly) {
                MarkToggle(typing, range, "bold", "bold", R.string.text_bold, { it.bold }, run)
                MarkToggle(typing, range, "italic", "italic", R.string.text_italic, { it.italic }, run)
                MarkToggle(typing, range, "underline", "underline", R.string.text_underline, { it.underline }, run)
                MarkToggle(typing, range, "strike", "strike", R.string.text_strike, { it.strike }, run)
            }
            // Superscript and subscript (DOCX w:vertAlign, RTF \\super/\\sub, ODT text-position).
            androidx.compose.foundation.layout.FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf("superscript" to R.string.text_superscript, "subscript" to R.string.text_subscript).forEach { (position, label) ->
                    val on = marksAll(typing, range) { it.position == position }
                    KitChip(stringResource(label), on, "page-$position") {
                        if (range != null) run { textCommand(typing, formatRange(typing)) { id, a, b -> DocCommand.position(id, a, b, if (on) "baseline" else position) } }
                    }
                }
            }
            KitLabel(stringResource(R.string.text_colour))
            Swatches(textColours, current?.color ?: "none", "page-colour", automatic = true, enabled = range != null) { colour ->
                run { textCommand(typing, formatRange(typing)) { id, a, b -> DocCommand.color(id, a, b, colour) } }
            }
            KitLabel(stringResource(R.string.highlight_colour))
            Swatches(highlightColours, current?.highlight ?: "none", "page-highlight", automatic = false, enabled = range != null) { colour ->
                run { textCommand(typing, formatRange(typing)) { id, a, b -> DocCommand.highlight(id, a, b, colour) } }
            }
        } else {
            KitLabel(stringResource(R.string.alignment))
            Row {
                listOf("left" to ("alignLeft" to R.string.align_left), "center" to ("alignCenter" to R.string.align_center),
                    "right" to ("alignRight" to R.string.align_right), "justify" to ("alignJustify" to R.string.align_justify)).forEach { (align, look) ->
                    KitTool(look.first, stringResource(look.second), "page-align-$align", active = block?.align == align, enabled = block != null) {
                        run { listOfNotNull(typing.block()?.id?.let { DocCommand.align(it, align) }) }
                    }
                }
            }
            KitLabel(stringResource(R.string.indent))
            Row(verticalAlignment = Alignment.CenterVertically) {
                IconButton(onClick = { run { listOfNotNull(typing.block()?.let { DocCommand.indent(it.id, it.leftIndent - 36.0) }) } },
                    enabled = (block?.leftIndent ?: 0.0) > 0) { Icon(SuiteIcons.named("indentLess"), stringResource(R.string.indent_less)) }
                Text("%.1f cm".format((block?.leftIndent ?: 0.0) / 72.0 * 2.54), Modifier.testTag("page-indent-value"))
                IconButton(onClick = { run { listOfNotNull(typing.block()?.let { DocCommand.indent(it.id, it.leftIndent + 36.0) }) } },
                    enabled = block != null) { Icon(SuiteIcons.named("indentMore"), stringResource(R.string.indent_more)) }
            }
            KitLabel(stringResource(R.string.lists))
            Row {
                ListToggle(typing, "bullet_list", "bulletList", R.string.style_bullet_list, "sheet-bullets", run)
                ListToggle(typing, "numbered_list", "numberedList", R.string.style_numbered_list, "sheet-numbered", run)
                // A checklist item: a box before the text; Done ticks it.
                KitTool("checkCircle", stringResource(R.string.doc_checklist), "sheet-checklist", active = block?.checked != null, enabled = block != null) {
                    run { listOfNotNull(typing.block()?.let { DocCommand.checklist(it.id, it.checked == null) }) }
                }
            }
            if (block?.checked != null) KitChip(stringResource(R.string.doc_checked), block.checked == true, "sheet-checked") {
                run { listOfNotNull(typing.block()?.let { DocCommand.checked(it.id, it.checked != true) }) }
            }
            KitLabel(stringResource(R.string.doc_line_spacing))
            KitChoices(listOf(1.0, 1.15, 1.5, 2.0), block?.lineSpacing ?: 1.0, { it.toString().removeSuffix(".0") },
                { "page-line-" + it.toString().removeSuffix(".0") }) { line ->
                run { listOfNotNull(typing.block()?.let { DocCommand.spacing(it.id, line, null, null) }) }
            }
            KitLabel(stringResource(R.string.doc_space_after))
            KitChoices(listOf(0.0, 6.0, 12.0, 24.0), block?.spaceAfter, { "${it.toInt()} pt" }, { "page-after-${it.toInt()}" }) { after ->
                run { listOfNotNull(typing.block()?.let { DocCommand.spacing(it.id, null, null, after) }) }
            }
        }
    }
}

/** Paragraph styles as a list of choices, each shown in its own look. */
@Composable
private fun StyleChooser(typing: PageTypingState, run: ((DocSnapshot) -> List<String>) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val block = typing.block()
    val names = listOf("normal" to stringResource(R.string.style_normal),
        "heading1" to stringResource(R.string.style_heading, 1), "heading2" to stringResource(R.string.style_heading, 2),
        "heading3" to stringResource(R.string.style_heading, 3), "bullet_list" to stringResource(R.string.style_bullet_list),
        "numbered_list" to stringResource(R.string.style_numbered_list))
    Box {
        OutlinedButton(onClick = { open = true }, enabled = block != null, modifier = Modifier.fillMaxWidth().testTag("page-style")) {
            Text(stringResource(R.string.paragraph_style), color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(names.firstOrNull { it.first == block?.style }?.second.orEmpty(), Modifier.weight(1f).padding(start = 12.dp), maxLines = 1)
            Icon(SuiteIcons.named("down"), null)
        }
        DropdownMenu(open, onDismissRequest = { open = false }) {
            names.forEach { (style, name) ->
                DropdownMenuItem(text = {
                    Text(name, fontWeight = if (style.startsWith("heading")) FontWeight.Bold else FontWeight.Normal,
                        style = when (style) { "heading1" -> MaterialTheme.typography.titleLarge; "heading2" -> MaterialTheme.typography.titleMedium
                            else -> MaterialTheme.typography.bodyLarge })
                }, onClick = { open = false; run { listOfNotNull(typing.block()?.id?.let { DocCommand.style(it, style) }) } },
                    modifier = Modifier.testTag("page-style-$style"))
            }
        }
    }
}

/** A row of round colour swatches; the current one has a ring. "none" is drawn white with a slash-free outline. */
@Composable
private fun Swatches(colours: List<String>, current: String, tag: String, automatic: Boolean, enabled: Boolean, pick: (String) -> Unit) {
    val ring = MaterialTheme.colorScheme.primary
    // One scrolling row in the phone sheet; wrapped rows in the narrower tablet inspector (mobile v3 TabDoc).
    val wide = LocalWideLayout.current
    val swatches: @Composable (@Composable () -> Unit) -> Unit = { items ->
        if (wide) androidx.compose.foundation.layout.FlowRow(horizontalArrangement = Arrangement.spacedBy(2.dp)) { items() }
        else Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) { items() }
    }
    swatches {
        colours.forEach { colour ->
            val selected = colour.equals(current, ignoreCase = true)
            val fill = if (colour == "none") (if (automatic) Color(0xFF1B1C1F) else Color.White) else Color(0xFF000000 or colour.substring(1).toLong(16))
            val label = if (colour == "none") stringResource(if (automatic) R.string.fmt_automatic else R.string.fill_none) else colour
            Box(Modifier.size(48.dp).clip(CircleShape).clickable(enabled = enabled, role = Role.Button) { pick(colour) }
                .semantics { contentDescription = label; this.selected = selected }.testTag("$tag-${colour.removePrefix("#")}"),
                contentAlignment = Alignment.Center) {
                Box(Modifier.size(34.dp).then(if (selected) Modifier.border(BorderStroke(2.dp, ring), CircleShape).padding(4.dp) else Modifier)
                    .clip(CircleShape).background(fill).border(1.dp, Color(0x33000000), CircleShape))
            }
        }
    }
}

/** The "+" sheet: a table (rows and columns) or a picture from the device, inserted after the current paragraph. */
@Composable
private fun InsertSheet(viewModel: Off42ViewModel, file: OpenedFile, typing: PageTypingState, run: ((DocSnapshot) -> List<String>) -> Unit,
                        onDismiss: () -> Unit) {
    val context = LocalContext.current
    val unreadable = stringResource(R.string.file_unreadable)
    val scope = rememberCoroutineScope()
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri: Uri? ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            val picture = withContext(Dispatchers.IO) {
                runCatching {
                    val mime = context.contentResolver.getType(uri) ?: "image/png"
                    val bytes = context.readPickedFile(uri)
                    // PNG and JPEG are stored as they are; other pictures are converted to PNG.
                    if (mime == "image/png" || mime == "image/jpeg") mime to bytes
                    else "image/png" to (android.graphics.BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.let { bitmap ->
                        java.io.ByteArrayOutputStream().also { bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
                    } ?: return@runCatching null)
                }.getOrNull()
            }
            if (picture == null) viewModel.notify(unreadable, true)
            else run { listOfNotNull(typing.block()?.id?.let { DocCommand.image(it, picture.first, picture.second, 360.0) }) }
            onDismiss()
        }
    }
    ToolSheet(stringResource(R.string.text_insert), "insert-sheet", onDismiss) {
        var rows by rememberSaveable { mutableIntStateOf(3) }
        var columns by rememberSaveable { mutableIntStateOf(3) }
        Text(stringResource(R.string.text_insert_table), style = MaterialTheme.typography.titleSmall)
        Stepper(stringResource(R.string.text_rows), rows, 1..50, "insert-rows") { rows = it }
        Stepper(stringResource(R.string.text_columns), columns, 1..20, "insert-columns") { columns = it }
        FilledTonalButton(onClick = {
            run { listOfNotNull(typing.block()?.id?.let { DocCommand.table(it, rows, columns) }) }
            onDismiss()
        }, modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).testTag("insert-table")) {
            Icon(SuiteIcons.named("table"), null)
            Text(stringResource(R.string.text_insert_table), Modifier.padding(start = 8.dp))
        }
        FilledTonalButton(onClick = { picker.launch("image/*") }, modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).testTag("insert-picture")) {
            Icon(SuiteIcons.named("picture"), null)
            Text(stringResource(R.string.text_insert_image), Modifier.padding(start = 8.dp))
        }
        // A page break at the caret; a link or a comment on the selected text (or the word at the caret).
        KitSheetRow("pageAdd", stringResource(R.string.doc_page_break), "insert-page-break", enabled = typing.block() != null) {
            run { snapshot ->
                val block = typing.block() ?: return@run emptyList()
                listOf(DocCommand.pageBreak(block.id, charOffset(typing.text, typing.selection.start)))
            }
            onDismiss()
        }
        val range = formatRange(typing)
        var url by rememberSaveable { mutableStateOf("https://") }
        KitLabel(stringResource(R.string.doc_link))
        KitField(url, { url = it }, "insert-link-url", stringResource(R.string.doc_link),
            keyboard = androidx.compose.foundation.text.KeyboardOptions(keyboardType = androidx.compose.ui.text.input.KeyboardType.Uri))
        KitSecondaryButton(stringResource(R.string.doc_link_apply), "insert-link", enabled = range != null && url.length > 8, onClick = {
            run { textCommand(typing, formatRange(typing)) { id, a, b -> DocCommand.link(id, a, b, url.trim()) } }
            onDismiss()
        })
        var note by rememberSaveable { mutableStateOf("") }
        KitLabel(stringResource(R.string.comments))
        KitField(note, { note = it }, "insert-comment-text", stringResource(R.string.doc_comment_hint), singleLine = false)
        val author = stringResource(R.string.doc_comment_author)
        KitSecondaryButton(stringResource(R.string.doc_comment_add), "insert-comment", enabled = range != null && note.isNotBlank(), onClick = {
            run { textCommand(typing, formatRange(typing)) { id, a, b -> DocCommand.comment(id, a, b, note.trim(), author) } }
            onDismiss()
        })
    }
}

@Composable
private fun Stepper(label: String, value: Int, range: IntRange, tag: String, change: (Int) -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(label, Modifier.weight(1f))
        IconButton(onClick = { change((value - 1).coerceIn(range)) }, enabled = value > range.first, modifier = Modifier.testTag("$tag-down")) {
            Icon(SuiteIcons.named("minus"), "-")
        }
        Text(value.toString(), Modifier.widthIn(min = 32.dp).testTag("$tag-value"), style = MaterialTheme.typography.titleMedium)
        IconButton(onClick = { change((value + 1).coerceIn(range)) }, enabled = value < range.last, modifier = Modifier.testTag("$tag-up")) {
            Icon(SuiteIcons.named("plus"), "+")
        }
    }
}
