package cc.off42.office.ui

import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import cc.off42.mobile.OfficeField
import cc.off42.mobile.Workbook
import cc.off42.mobile.officeRead
import cc.off42.office.EditorHook
import cc.off42.office.Off42ViewModel
import cc.off42.office.OpenedFile
import cc.off42.office.R
import cc.off42.office.engine
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Quiet time after typing before a setting is applied (one Undo step per pause). */
private const val LIVE_APPLY_MS = 700L

/**
 * One paragraph, cell or slide of an office file being edited live: read from the current version, written back as
 * one Undo step after a pause in typing, on Done, on Undo and when the file is left. Undo/Redo elsewhere reload it.
 */
class LiveField(private val viewModel: Off42ViewModel, private val fileId: Long, private val index: Int, private val address: String) {
    var base by mutableStateOf<OfficeField?>(null)
    var title by mutableStateOf("")
    var text by mutableStateOf("")
    var notes by mutableStateOf("")
    var error by mutableStateOf("")
    val dirty: Boolean get() = base.let { it != null && (it.title != title || it.text != text || it.notes != notes) }

    suspend fun load(file: OpenedFile) {
        if (dirty) return
        try {
            val value = engine { officeRead(file.bytes, file.extension, index.toUInt(), address) }
            base = value
            title = value.title
            text = value.text
            notes = value.notes
            error = ""
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) { error = e.message.orEmpty() }
    }

    suspend fun apply() {
        val value = base ?: return
        if (!dirty) return
        val file = viewModel.state.value.files.firstOrNull { it.id == fileId } ?: return
        val next = OfficeField(value.count, title, text, notes)
        try {
            viewModel.applyEdit(file, index, address, next)
            base = next
            error = ""
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) { error = e.message.orEmpty() }
    }
}

@Composable
private fun rememberLiveField(viewModel: Off42ViewModel, file: OpenedFile, index: Int, address: String): LiveField {
    val field = remember(file.id, index, address) { LiveField(viewModel, file.id, index, address) }
    LaunchedEffect(field, file.version) { field.load(file) }
    LaunchedEffect(field, field.title, field.text, field.notes) {
        if (!field.dirty) return@LaunchedEffect
        delay(LIVE_APPLY_MS)
        field.apply()
    }
    DisposableEffect(field) {
        val hook = EditorHook(flush = { field.apply() }, dirty = { field.dirty })
        viewModel.registerEditor(file.id, hook)
        onDispose {
            viewModel.unregisterEditor(file.id, hook)
            if (field.dirty) viewModel.applyLater { field.apply() }
        }
    }
    return field
}

/** The selected cell: its value or formula, applied as typed (approved: the panel applies at once, Done closes). */
@Composable
fun ColumnScope.CellSettings(viewModel: Off42ViewModel, file: OpenedFile, workbook: Workbook, sheet: Int, address: String) {
    val field = rememberLiveField(viewModel, file, sheet, address)
    val scope = rememberCoroutineScope()
    val readOnly = workbook.readOnly
    OutlinedTextField(field.text, { field.text = it }, Modifier.fillMaxWidth().testTag("cell-value"),
        label = { Text(stringResource(R.string.editor_formula)) }, singleLine = true, enabled = !readOnly && field.base != null,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(onDone = { scope.launch { field.apply() } }))
    if (field.error.isNotEmpty()) ErrorText(field.error)
    // Tablet (mobile v3 TabXls): Number / Cell / Sheet tabs; the phone sheet lists every section.
    if (LocalWideLayout.current) {
        var tab by androidx.compose.runtime.saveable.rememberSaveable { androidx.compose.runtime.mutableIntStateOf(0) }
        KitTabs(listOf(stringResource(R.string.fmt_number), stringResource(R.string.cell_tab), stringResource(R.string.sheet_name)), tab,
            listOf("cell-tab-number", "cell-tab-cell", "cell-tab-sheet"), { tab = it })
        when (tab) {
            0 -> CellFormatSettings(viewModel, file, sheet, address, readOnly, number = true, cell = false)
            1 -> CellFormatSettings(viewModel, file, sheet, address, readOnly, number = false, cell = true)
            else -> workbook.sheets.getOrNull(sheet)?.let { s -> InspectorRow(stringResource(R.string.sheet_name), s.name) }
        }
    } else {
        workbook.sheets.getOrNull(sheet)?.let { s -> InspectorRow(stringResource(R.string.sheet_name), s.name) }
        CellFormatSettings(viewModel, file, sheet, address, readOnly)
    }
}

/** The selected slide: title, text and speaker notes, applied as typed; a new slide after the last one. */
@Composable
fun ColumnScope.SlideSettings(viewModel: Off42ViewModel, file: OpenedFile, index: Int, count: Int) {
    val field = rememberLiveField(viewModel, file, index, "A1")
    val ready = field.base != null
    OutlinedTextField(field.title, { field.title = it }, Modifier.fillMaxWidth().testTag("editor-title"), enabled = ready,
        label = { Text(stringResource(R.string.editor_title)) })
    OutlinedTextField(field.text, { field.text = it }, Modifier.fillMaxWidth().testTag("editor-body"), minLines = 3, enabled = ready,
        label = { Text(stringResource(R.string.editor_slide_body)) })
    OutlinedTextField(field.notes, { field.notes = it }, Modifier.fillMaxWidth().testTag("editor-notes"), enabled = ready,
        label = { Text(stringResource(R.string.slides_notes_title)) })
    // On a tablet Add slide is in the toolbar.
    if (!LocalWideLayout.current) TextButton(onClick = { viewModel.edit(file.id, count) }, modifier = Modifier.testTag("add-slide")) {
        Text(stringResource(R.string.editor_add_slide))
    }
    if (field.error.isNotEmpty()) ErrorText(field.error)
}
