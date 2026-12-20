package cc.off42.office

import android.app.Application
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import android.provider.OpenableColumns
import androidx.core.net.toUri
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import cc.off42.mobile.FileKind
import cc.off42.mobile.MarkupDocument
import cc.off42.mobile.Off42Exception
import cc.off42.mobile.officeBlank
import cc.off42.mobile.OfficeField
import cc.off42.mobile.officeWrite
import cc.off42.mobile.officeRead
import cc.off42.mobile.mimeType
import cc.off42.mobile.sourceSave
import cc.off42.mobile.presentationConvert
import cc.off42.mobile.spreadsheetConvert
import cc.off42.mobile.spreadsheetPdf
import cc.off42.mobile.presentationPdf
import cc.off42.mobile.spreadsheetValuesCsv
import java.io.File
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import cc.off42.mobile.documentConvert as coreDocumentConvert

/**
 * The options of a workbook's PDF: the sheet shown on screen ([sheet], 0-based) with its charts, or every sheet
 * when [sheet] is null ("PDF, all sheets").
 */
fun spreadsheetPdfOptions(sheet: Int?): String =
    if (sheet == null) """{"allSheets":true,"charts":true}""" else """{"sheet":$sheet,"charts":true}"""

/** Save As formats of a workbook or deck: the formats it is written in, then PDF (a copy; the screen stays). */
fun officeSaveFormats(writable: List<String>): List<String> = (writable + "pdf").distinct()

/** Undo steps kept in memory for a Markdown, HTML or text file. */
const val MAX_TEXT_UNDO = 200

/** Undo steps kept in memory for other files (each step is a whole version of the file), and for large files. */
const val MAX_FILE_UNDO = 100
const val MAX_LARGE_FILE_UNDO = 10
const val LARGE_FILE_BYTES = 8 * 1024 * 1024

/** How many Undo steps a file keeps: many for text, fewer for files whose every step is a large copy. */
fun undoLimit(file: OpenedFile): Int = when {
    file.content is FileContent.Markup || file.content is FileContent.Text -> MAX_TEXT_UNDO
    file.bytes.size > LARGE_FILE_BYTES -> MAX_LARGE_FILE_UNDO
    else -> MAX_FILE_UNDO
}

/** Seconds of quiet before an edit is written back to its file. */
const val AUTOSAVE_DELAY_MS = 800L

/**
 * Whether changes to [file] can be written back in its own format: not a Word 97 file, a read-only workbook (XLS,
 * signed) or an image format the engine does not write.
 */
fun savesInPlace(file: OpenedFile): Boolean {
    if (file.content == null || file.error != null) return false
    return when (file.kind) {
        FileKind.DOCUMENT -> savesInOwnFormat(file.extension) && canonicalFormat(file.extension) != "epub"
        FileKind.SPREADSHEET -> (file.content as? FileContent.Spreadsheet)?.workbook?.readOnly != true
        FileKind.IMAGE -> file.extension.lowercase().let { it == "jpg" || it in cc.off42.mobile.saveFormats(FileKind.IMAGE) }
        FileKind.PRESENTATION, FileKind.PDF -> true
    }
}

/** Typing an editor holds back until a pause: Undo, Save As and leaving the file apply it first. */
class EditorHook(val flush: suspend () -> Unit, val dirty: () -> Boolean)

enum class Section { DOCUMENTS, SPREADSHEETS, PRESENTATIONS, PDF, IMAGES, LABELS, SCANS }

val productSections: List<Section> = when (BuildConfig.FLAVOR) {
    "doc42" -> listOf(Section.DOCUMENTS)
    "xls42" -> listOf(Section.SPREADSHEETS)
    "ppt42" -> listOf(Section.PRESENTATIONS)
    "pdf42" -> listOf(Section.PDF)
    "img42" -> listOf(Section.IMAGES)
    "scn42" -> listOf(Section.SCANS)
    "lbl42" -> listOf(Section.LABELS)
    // The communication apps have no file sections (cc.off42.office.comm).
    "eml42", "com42", "cal42", "not42" -> emptyList()
    else -> Section.entries.filterNot { it == Section.SCANS }
}

/** The kinds of file a section lists in Recent: scans are PDFs and pictures, label sheets are PDFs. */
/** ZIP archives are listed in folder views and search (owner decision 2026-12-09) and open in another app. */
const val ARCHIVE_KIND = "ARCHIVE"

fun isArchive(name: String): Boolean = name.substringAfterLast('.', "").lowercase() == "zip"

fun Section.recentKinds(): Set<String> = when (this) {
    Section.SCANS -> setOf(FileKind.PDF.name, FileKind.IMAGE.name)
    Section.LABELS -> setOf(FileKind.PDF.name)
    else -> setOfNotNull(fileKind()?.name)
}

fun sectionFor(kind: FileKind): Section = when (kind) {
    FileKind.DOCUMENT -> Section.DOCUMENTS
    FileKind.SPREADSHEET -> Section.SPREADSHEETS
    FileKind.PRESENTATION -> Section.PRESENTATIONS
    FileKind.IMAGE -> Section.IMAGES
    FileKind.PDF -> Section.PDF
}

fun Section.fileKind(): FileKind? = when (this) {
    Section.DOCUMENTS -> FileKind.DOCUMENT
    Section.SPREADSHEETS -> FileKind.SPREADSHEET
    Section.PRESENTATIONS -> FileKind.PRESENTATION
    Section.IMAGES -> FileKind.IMAGE
    Section.PDF -> FileKind.PDF
    else -> null
}

/**
 * The private staged file and the current system picker request. [fileId]/[version] name the open file it was
 * made from: saved in its own format it marks that version saved; with [reopen] (Save As in another editable
 * document format) the open file becomes the saved one.
 */
data class PendingOutput(val id: String, val name: String, val mimeType: String, val request: String = id,
                         val fileId: Long? = null, val version: String? = null, val reopen: Boolean = false)

/** A document conversion that would drop package parts, waiting for the user's consent. */
data class ConversionQuestion(val fileId: Long, val to: String, val error: String)

/** A message for the snackbar; [error] messages are shown longer. */
data class Notice(val text: String, val error: Boolean, val id: Long = System.nanoTime())

data class UiState(
    val section: Section = Section.DOCUMENTS,
    val files: List<OpenedFile> = emptyList(),
    val selected: Map<FileKind, Long> = emptyMap(),
    val busy: Boolean = false,
    val notice: Notice? = null,
    val editingId: Long? = null,
    val editIndex: Int = 0,
    val editAddress: String = "A1",
    val savedVersions: Map<Long, String> = emptyMap(),
    val closing: OpenedFile? = null,
    val previous: Map<Long, OpenedFile> = emptyMap(),
    val following: Map<Long, OpenedFile> = emptyMap(),
    val pendingOutput: PendingOutput? = null,
    val question: ConversionQuestion? = null,
    /** Markdown/HTML files whose pictures are in a folder the app may ask access to (shown once per folder). */
    val pictureFolderOffers: Set<Long> = emptySet(),
    /** Changes when pictures of an open file are added (chosen or read from its folder). */
    val picturesVersion: Int = 0,
    /** The start screen's Recent list (pinned first). */
    val recents: List<RecentFile> = emptyList(),
    /** Where each open file lives (top bar: "Saved · Google Drive"). */
    val places: Map<Long, Location> = emptyMap(),
    /** Open files edited in place: every change is written back to the file by itself (no copies, no Save). */
    val inPlace: Set<Long> = emptySet(),
    /** Files being written back now, and files whose last write failed. */
    val saving: Set<Long> = emptySet(),
    val saveFailed: Set<Long> = emptySet(),
    /** SCN42: the text recognised on each page. */
    val recognized: Map<Long, String> = emptyMap(),
) {
    fun filesOf(kind: FileKind) = files.filter { it.kind == kind }
    fun selectedFile(kind: FileKind): OpenedFile? = selected[kind]?.let { id -> files.firstOrNull { it.id == id } }
}

class Off42ViewModel(application: Application, private val savedState: SavedStateHandle) : AndroidViewModel(application) {
    private val restored = savedState.get<Bundle>("output")?.let {
        PendingOutput(it.getString("id")!!, it.getString("name")!!, it.getString("mime")!!, it.getString("request")!!,
            it.getLong("fileId").takeIf { id -> id != 0L }, it.getString("version"), it.getBoolean("reopen"))
    }
    private val restoredSectionName = when (val previous = savedState.get<String>("section")) {
        "MARKS" -> Section.PDF.name
        else -> previous
    }
    private val _state = MutableStateFlow(UiState(pendingOutput = restored, busy = savedState.contains("documentSession"),
        section = productSections.find { it.name == restoredSectionName } ?: productSections.first(),
        selected = FileKind.entries.mapNotNull { kind -> savedState.get<Long>("selected-$kind")?.let { kind to it } }.toMap()))
    private var staging = false
    private var writing = false
    val state: StateFlow<UiState> = _state.asStateFlow()
    internal var labelSheet: cc.off42.office.ui.GeneratedLabelSheet? = null

    /** "system", "light" or "dark", chosen in Settings (the drawer). */
    var themeMode by androidx.compose.runtime.mutableStateOf(cc.off42.office.ui.theme.themePreference(application))
        private set

    fun setTheme(mode: String) {
        themeMode = mode
        cc.off42.office.ui.theme.setThemePreference(app, mode)
    }

    /** LBL42 shows its label sheet editor (true) or its start screen; the app's navigation hides while editing. */
    var labelEditing by androidx.compose.runtime.mutableStateOf<Boolean>(savedState.get<Boolean>("label-editing") ?: false)
        private set

    fun editLabels(editing: Boolean) {
        labelEditing = editing
        savedState["label-editing"] = editing
    }
    private var nextId = System.currentTimeMillis()

    private val app get() = getApplication<Application>()

    private val session = savedState.get<String>("documentSession") ?: UUID.randomUUID().toString().also { savedState["documentSession"] = it }
    private val drafts = DocumentDrafts(File(app.noBackupFilesDir, "document-sessions/$session"))
    private val changes = Mutex()

    // Markdown/HTML: the engine session of each open file and the version it shows (it keeps the empty paragraph
    // Markdown cannot store after Enter). Text files keep more than one Undo step in memory; the working copy
    // keeps the nearest step, as for other files. All three are used under [changes].
    private val markupSessions = HashMap<Long, Pair<String, MarkupDocument>>()
    private val olderUndo = HashMap<Long, ArrayDeque<OpenedFile>>()
    private val olderRedo = HashMap<Long, ArrayDeque<OpenedFile>>()

    // Pictures chosen on this device for a Markdown/HTML file, by the address inserted (Save As PDF prints them).
    private val pictures = java.util.concurrent.ConcurrentHashMap<Long, Map<String, ByteArray>>()

    /** The pictures of [fileId] the app can supply to the engine by relative address. */
    fun pictures(fileId: Long): Map<String, ByteArray> = pictures[fileId].orEmpty()

    // Where each file was opened from (for the pictures in its folder), and the pictures already looked for there.
    private val sources = java.util.concurrent.ConcurrentHashMap<Long, Uri>()
    private val looked = java.util.concurrent.ConcurrentHashMap<Long, Set<String>>()
    private val folders by lazy { PictureFolderAccess(app) }

    /** Reads a picture of a file from a granted folder tree (tree, file, address → bytes); replaced by tests. */
    internal var readFolderPicture: (Uri, Uri, String) -> ByteArray? = { tree, source, src -> folders.read(tree, source, src) }

    /** The address a file was opened from, or null (created here, or opened by tests). */
    fun sourceOf(fileId: Long): Uri? =
        sources[fileId] ?: savedState.get<String>("source-$fileId")?.toUri()?.also { sources[fileId] = it }

    private fun addPictures(fileId: Long, found: Map<String, ByteArray>) {
        if (found.isEmpty()) return
        // Pictures chosen on this device stay as chosen.
        pictures.merge(fileId, found) { old, new -> new + old }
        _state.update { it.copy(picturesVersion = it.picturesVersion + 1) }
    }

    /**
     * Reads the relative pictures of a Markdown/HTML file that the app does not hold yet from its folder, when the
     * user has granted access to that folder; otherwise offers the grant once per folder (an inline notice).
     */
    fun loadFolderPictures(fileId: Long) {
        viewModelScope.launch { readFolderPictures(fileId) }
    }

    /** See [loadFolderPictures]; returns how many of the missing pictures were looked for and how many were found. */
    private suspend fun readFolderPictures(fileId: Long): Pair<Int, Int> {
        val file = _state.value.files.firstOrNull { it.id == fileId } ?: return 0 to 0
        val content = file.content as? FileContent.Markup ?: return 0 to 0
        val source = sourceOf(fileId) ?: return 0 to 0
        val missing = relativePictures(content).filter { it !in pictures(fileId) && it !in looked[fileId].orEmpty() }
        if (missing.isEmpty()) return 0 to 0
        val (tree, offered) = withContext(Dispatchers.IO) { folders.treeFor(source) to folders.offered(source) }
        if (tree == null) {
            if (!offered) _state.update { it.copy(pictureFolderOffers = it.pictureFolderOffers + fileId) }
            return 0 to 0
        }
        val found = withContext(Dispatchers.IO) {
            missing.mapNotNull { src -> readFolderPicture(tree, source, src)?.let { src to it } }.toMap()
        }
        looked.merge(fileId, missing.toSet()) { old, new -> old + new }
        addPictures(fileId, found)
        return missing.size to found.size
    }

    /**
     * The answer to the folder offer of [fileId]: the granted tree, or null when the user declined or cancelled.
     * Either way the folder is not offered again. Pictures are then read for every open file from that folder.
     */
    fun answerPictureFolder(fileId: Long, tree: Uri?) {
        _state.update { it.copy(pictureFolderOffers = it.pictureFolderOffers - fileId) }
        val source = sourceOf(fileId) ?: return
        viewModelScope.launch {
            val key = withContext(Dispatchers.IO) {
                folders.markOffered(source)
                if (tree != null) {
                    folders.persist(tree)
                    folders.remember(source, tree)
                }
                folders.folderKey(source)
            }
            val same = _state.value.files.map { it.id }.filter { id -> id == fileId || sourceOf(id)?.let(folders::folderKey) == key }
            _state.update { it.copy(pictureFolderOffers = it.pictureFolderOffers - same.toSet()) }
            if (tree == null) return@launch
            same.forEach { looked.remove(it) }
            for (id in same) {
                val (wanted, found) = readFolderPictures(id)
                if (id == fileId && wanted > 0 && found == 0) notify(app.getString(R.string.picture_folder_none))
            }
        }
    }

    /** Remembers the folder of [fileId] as offered without a grant. */
    fun declinePictureFolder(fileId: Long) = answerPictureFolder(fileId, null)
    private val restore = viewModelScope.launch {
        var failure: Exception? = null
        val opened = withContext(Dispatchers.IO) { drafts.read { failure = it } }
        if (opened.isNotEmpty()) {
            nextId = maxOf(nextId, opened.maxOf { it.file.id } + 1)
            _state.update { state -> opened.fold(state) { current, draft -> current.withDraft(draft) } }
            for (draft in opened) {
                val id = draft.file.id
                val uri = sourceOf(id) ?: continue
                place(id, uri, savedState.get<Boolean>("in-place-$id") == true)
                if (id in _state.value.inPlace && draft.file.version != draft.savedVersion) scheduleSave(id, 0)
            }
        }
        busy(false)
        failure?.let { notify(app.getString(R.string.file_unreadable) + " " + it.localizedMessage, true) }
    }

    init {
        if (restored != null) savedState.get<String>("outputDestination")?.let { writePending(Uri.parse(it)) }
    }

    override fun onCleared() {
        super.onCleared()
        markupSessions.values.forEach { it.second.close() }
        markupSessions.clear()
        docSessions.values.forEach { it.second.close() }
        docSessions.clear()
        CoroutineScope(Dispatchers.IO).launch { changes.withLock { drafts.clear() } }
    }

    fun show(section: Section) {
        if (section !in productSections) return
        savedState["section"] = section.name
        _state.update { it.copy(section = section) }
    }

    fun select(kind: FileKind, id: Long?) {
        savedState["selected-$kind"] = id
        _state.update { it.copy(selected = if (id == null) it.selected - kind else it.selected + (kind to id)) }
    }

    fun edit(id: Long?, index: Int = 0, address: String = "A1") =
        _state.update { it.copy(editingId = id, editIndex = index, editAddress = address) }

    fun requestClose(file: OpenedFile) {
        if (_state.value.savedVersions[file.id] == file.version) close(file)
        else _state.update { it.copy(closing = file) }
    }

    fun cancelClose() = _state.update { it.copy(closing = null) }

    fun create(kind: FileKind) {
        val (label, extension) = when (kind) {
            FileKind.DOCUMENT -> R.string.blank_doc_name to "docx"
            FileKind.SPREADSHEET -> R.string.blank_book_name to "xlsx"
            FileKind.PRESENTATION -> R.string.blank_deck_name to "pptx"
            FileKind.PDF -> R.string.blank_pdf_name to "pdf"
            FileKind.IMAGE -> R.string.blank_image_name to "png"
            else -> return
        }
        viewModelScope.launch {
            try {
                val bytes = engine {
                    when (kind) {
                        // One page in the paper size of the device's region; a white picture of 1600 × 1200 pixels.
                        FileKind.PDF -> cc.off42.mobile.pdfBlank(1u, blankPaperSize())
                        FileKind.IMAGE -> cc.off42.mobile.imageBlank(1600u, 1200u, "")
                        else -> officeBlank(kind)
                    }
                }
                createFile(app.getString(label), extension, bytes)
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) { notify(e.message ?: e.toString(), true) }
        }
    }

    /** "From Template…": the template is built by the engine and created at once like "New". */
    fun createFromTemplate(template: Template) {
        viewModelScope.launch {
            busy(true)
            try {
                val bytes = engine { buildTemplate(template, siteLanguage()) }
                createFile(app.getString(template.name), template.extension, bytes)
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) { notify(e.message ?: e.toString(), true) }
            finally { busy(false) }
        }
    }

    suspend fun applyEdit(file: OpenedFile, index: Int, address: String, field: OfficeField) {
        val updated = engine {
            val bytes = officeWrite(file.bytes, file.extension, index.toUInt(), address, field)
            load(file.id, file.name, file.extension, file.kind, bytes)
        }
        replace(file, updated)
    }

    /** Writes [text] (a value or a formula) into one cell as one Undo step, after typing held back elsewhere. */
    fun setCell(file: OpenedFile, sheet: Int, address: String, text: String) {
        viewModelScope.launch {
            try {
                flushEdits(file.id)
                val latest = _state.value.files.firstOrNull { it.id == file.id } ?: return@launch
                val base = engine { officeRead(latest.bytes, latest.extension, sheet.toUInt(), address) }
                if (base.text == text) return@launch
                applyEdit(latest, sheet, address, OfficeField(base.count, base.title, text, base.notes))
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) { notify(e.message ?: e.toString(), true) }
        }
    }

    /**
     * An IMG42 edit through the engine ([operationsJson]: crop, resize, adjust, filter, annotate…) as one Undo step;
     * like [transformImage], the file keeps its format when it is edited in place and becomes a PNG otherwise.
     */
    suspend fun editImage(file: OpenedFile, operationsJson: String, source: ByteArray? = null): Boolean {
        if (_state.value.busy) return false
        busy(true)
        return try {
            val own = file.id in _state.value.inPlace && savesInPlace(file)
            val edited = engine {
                val input = source ?: file.bytes
                val png = cc.off42.mobile.imageEdit(input, operationsJson, "png")
                if (own) {
                    val bytes = cc.off42.mobile.imageEdit(input, operationsJson, "")
                    OpenedFile(file.id, file.name, file.extension, FileKind.IMAGE, bytes, FileContent.Image(png), null)
                } else OpenedFile(file.id, file.stem + ".png", "png", FileKind.IMAGE, png, FileContent.Image(png), null)
            }
            replace(file, edited)
            true
        } catch (e: CancellationException) { throw e }
        catch (err: Exception) { notify(err.message ?: err.toString(), true); false }
        finally { busy(false) }
    }

    fun transformImage(file: OpenedFile, action: String) {
        if (_state.value.busy) return
        busy(true)
        viewModelScope.launch {
            try {
                // Edited in place, the image keeps its own format; otherwise it becomes a PNG.
                val own = file.id in _state.value.inPlace && savesInPlace(file)
                val edited = engine {
                    val png = cc.off42.mobile.imageOutput(file.bytes, action, "png")
                    if (own) {
                        val bytes = cc.off42.mobile.imageOutput(file.bytes, action, if (file.extension.lowercase() == "jpg") "jpeg" else file.extension.lowercase())
                        OpenedFile(file.id, file.name, file.extension, FileKind.IMAGE, bytes, FileContent.Image(png), null)
                    } else OpenedFile(file.id, file.stem + ".png", "png", FileKind.IMAGE, png, FileContent.Image(png), null)
                }
                replace(file, edited)
            } catch (err: Exception) { notify(err.message ?: err.toString(), true) }
            finally { busy(false) }
        }
    }

    /**
     * A new version of [file] from the engine ([make] runs on the engine dispatcher and returns the new bytes) as one
     * Undo step: cell formats, sheet commands, PDF annotations and placed pictures. Held-back typing is applied first.
     * Returns whether the file changed; errors are shown.
     */
    suspend fun transformFile(fileId: Long, make: (OpenedFile) -> ByteArray?): Boolean {
        flushEdits(fileId)
        val file = _state.value.files.firstOrNull { it.id == fileId } ?: return false
        busy(true)
        return try {
            val updated = engine {
                val bytes = make(file) ?: return@engine null
                load(file.id, file.name, file.extension, file.kind, bytes)
            } ?: return false
            replace(file, updated)
            true
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) { notify(e.message ?: e.toString(), true); false }
        finally { busy(false) }
    }

    fun transformFileLater(fileId: Long, make: (OpenedFile) -> ByteArray?) = later { transformFile(fileId, make) }

    /**
     * A PPT42 deck command (`PresentationSession.apply`: slides, objects, layout, theme, text formats) as one Undo
     * step of the file; [media] carries picture bytes. Returns whether the deck changed; errors are shown.
     */
    suspend fun deckCommand(fileId: Long, command: String, media: ByteArray = ByteArray(0)): Boolean =
        transformFile(fileId) { latest ->
            cc.off42.mobile.PresentationSession.open(latest.bytes, latest.extension).use { session ->
                session.apply(command, media)
                session.save(latest.extension)
            }
        }

    /** Applies an edit42 workbook command (JSON, e.g. `{"command":"clear","sheet":0,"range":"A1:B4"}`) as one Undo step. */
    fun sheetCommand(fileId: Long, json: String) = later {
        transformFile(fileId) { latest ->
            val session = cc.off42.mobile.EditSession.open(latest.bytes, latest.extension)
            session.apply(json)
            session.save(latest.extension, false)
        }
    }

    fun editPdfPage(file: OpenedFile, index: Int, extract: Boolean) {
        if (_state.value.busy) return
        busy(true)
        viewModelScope.launch {
            try {
                val bytes = engine { cc.off42.mobile.pdfPageOutput(file.bytes, index.toUInt(), extract) }
                if (extract) output(file.stem + "-" + (index + 1) + ".pdf", bytes)
                else replace(file, engine { load(file.id, file.name, file.extension, file.kind, bytes) })
            } catch (err: Exception) { notify(err.message ?: err.toString(), true) }
            finally { busy(false) }
        }
    }

    private fun UiState.withDraft(draft: DocumentDraft): UiState {
        val id = draft.file.id
        return copy(files = if (files.any { it.id == id }) files.map { if (it.id == id) draft.file else it } else files + draft.file,
            savedVersions = savedVersions + (id to draft.savedVersion),
            previous = previous - id + listOfNotNull(draft.previous?.let { id to it }),
            following = following - id + listOfNotNull(draft.following?.let { id to it }))
    }

    private suspend fun persist(draft: DocumentDraft) {
        withContext(Dispatchers.IO) { drafts.write(draft) }
        _state.update { it.withDraft(draft) }
        if (draft.file.id in _state.value.inPlace && draft.file.version != draft.savedVersion) scheduleSave(draft.file.id)
    }

    // MARK: - Editing in place (approved 2026-12-08: no copies, no Save; the file saves itself)

    private val saveJobs = HashMap<Long, Job>()
    private val writes = Mutex()

    private fun scheduleSave(id: Long, wait: Long = AUTOSAVE_DELAY_MS) {
        saveJobs.remove(id)?.cancel()
        saveJobs[id] = viewModelScope.launch {
            delay(wait)
            writeInPlace(id)
        }
    }

    /** Writes the current version of [id] back to its file; marks it saved when nothing changed meanwhile. */
    private suspend fun writeInPlace(id: Long) = writes.withLock {
        val file = _state.value.files.firstOrNull { it.id == id } ?: return@withLock
        val uri = sourceOf(id) ?: return@withLock
        if (id !in _state.value.inPlace || _state.value.savedVersions[id] == file.version) return@withLock
        _state.update { it.copy(saving = it.saving + id) }
        try {
            withContext(Dispatchers.IO) { writeTo(uri, file.bytes) }
            changes.withLock {
                val s = _state.value
                if (s.files.any { it.id == id }) {
                    val current = s.files.first { it.id == id }
                    val draft = DocumentDraft(current, file.version, s.previous[id], s.following[id])
                    withContext(Dispatchers.IO) { drafts.write(draft) }
                    _state.update { it.withDraft(draft).copy(saveFailed = it.saveFailed - id) }
                }
            }
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) {
            _state.update { it.copy(saveFailed = it.saveFailed + id) }
            notify(app.getString(R.string.file_unwritable) + " " + (e.localizedMessage ?: ""), true)
        } finally {
            _state.update { it.copy(saving = it.saving - id) }
        }
    }

    private fun writeTo(uri: Uri, bytes: ByteArray) {
        val resolver = app.contentResolver
        val stream = try { resolver.openOutputStream(uri, "wt") } catch (_: IllegalArgumentException) { null }
            catch (_: java.io.FileNotFoundException) { null }
            ?: resolver.openOutputStream(uri, "w")
            ?: throw java.io.IOException(app.getString(R.string.file_unwritable))
        stream.use { it.write(bytes) }
    }

    /** Writes every pending change now (the app goes to the background, or a file is left). */
    fun saveNow() {
        val s = _state.value
        for (file in s.files) if (file.id in s.inPlace && s.savedVersions[file.id] != file.version) scheduleSave(file.id, 0)
    }

    /** Applies held-back typing and waits until the file's changes are written back. */
    suspend fun settle(id: Long) {
        flushEdits(id)
        saveJobs.remove(id)?.cancel()
        writeInPlace(id)
    }

    // MARK: - Editors with typing held back until a pause

    private val editorHooks = HashMap<Long, MutableList<EditorHook>>()

    // Read by the top bar so that it follows editors appearing and leaving (their typing is snapshot state).
    private val hooksChanged = androidx.compose.runtime.mutableIntStateOf(0)

    fun registerEditor(id: Long, hook: EditorHook) {
        editorHooks.getOrPut(id) { ArrayList() } += hook
        hooksChanged.intValue++
    }

    fun unregisterEditor(id: Long, hook: EditorHook) {
        editorHooks[id]?.let { list -> list.removeAll { it === hook }; if (list.isEmpty()) editorHooks.remove(id) }
        hooksChanged.intValue++
    }

    /** Whether an editor of [id] holds typing not yet applied (Undo is then available before any step exists). */
    fun editorDirty(id: Long): Boolean {
        hooksChanged.intValue
        return editorHooks[id]?.any { it.dirty() } == true
    }

    suspend fun flushEdits(id: Long) {
        for (hook in editorHooks[id]?.toList().orEmpty()) {
            try { hook.flush() }
            catch (e: CancellationException) { throw e }
            catch (e: Exception) { notify(e.message ?: e.toString(), true) }
        }
    }

    /** Undo or Redo from the top bar: held-back typing first. */
    fun undoRedo(id: Long, undo: Boolean) {
        viewModelScope.launch {
            flushEdits(id)
            try { historyNow(id, undo) }
            catch (e: CancellationException) { throw e }
            catch (e: Exception) { notify(app.getString(R.string.file_unwritable) + " " + e.localizedMessage, true) }
        }
    }

    /** Back from the editor: the file is written back and closed; a file that cannot be saved in place asks first. */
    fun leave(id: Long) {
        viewModelScope.launch {
            settle(id)
            val file = _state.value.files.firstOrNull { it.id == id } ?: return@launch
            remember(file)
            requestClose(file)
        }
    }

    // MARK: - Recent files

    private val recentStore = RecentStore(File(app.noBackupFilesDir, "recents.json"))

    /** Folder of the files created here ("New" creates at once, without a save dialog). */
    private val documentsFolder get() = File(app.filesDir, "Documents")

    private val loadRecents = viewModelScope.launch {
        val list = withContext(Dispatchers.IO) { recentStore.read() }
        _state.update { it.copy(recents = recentOrder(list)) }
    }

    private suspend fun storeRecents(update: (List<RecentFile>) -> Pair<List<RecentFile>, List<RecentFile>>) {
        loadRecents.join()
        val (list, dropped) = update(_state.value.recents)
        _state.update { it.copy(recents = recentOrder(list)) }
        withContext(Dispatchers.IO) {
            dropped.forEach { release(Uri.parse(it.uri)) }
            try { recentStore.write(list) } catch (_: Exception) { /* The list is rebuilt as files are opened. */ }
        }
    }

    // MARK: - File management (home screen): folders of the app's own files, rename, copy, move, delete, share

    /** The app's own documents ("On this device"): New and templates create files here, in [createFolder]. */
    val filesRoot: File get() = documentsFolder

    /** Bytes the stored thumbnails take (Settings). */
    fun thumbnailsSize(): Long = File(app.noBackupFilesDir, "thumbs").walkTopDown().filter { it.isFile }.sumOf { it.length() }

    /** Deletes the stored thumbnails; they are drawn again when the files are shown. */
    fun clearThumbnails() {
        File(app.noBackupFilesDir, "thumbs").listFiles()?.forEach { it.delete() }
        thumbnailJobs.clear()
        thumbnailsVersion++
    }

    /** The folder the home screen's file view shows; New creates files in it. */
    var createFolder: File = documentsFolder

    /** Bumped when files of the app's folders change, so that the file view lists them again. */
    var filesVersion by androidx.compose.runtime.mutableIntStateOf(0)
        private set

    /** The folders and files of [folder] (a folder of the app's own documents), as entries of the home screen. */
    suspend fun listFolder(folder: File): Pair<List<File>, List<RecentFile>> = withContext(Dispatchers.IO) {
        val children = folder.listFiles().orEmpty().filterNot { it.name.startsWith(".") }
        val known = _state.value.recents.associateBy { it.uri }
        val folders = children.filter { it.isDirectory }.sortedBy { it.name.lowercase() }
        val files = children.filter { it.isFile }.mapNotNull { file ->
            val kind = kindOf(extensionFor(file.name, null))?.name ?: ARCHIVE_KIND.takeIf { isArchive(file.name) } ?: return@mapNotNull null
            val uri = Uri.fromFile(file).toString()
            known[uri]?.copy(opened = file.lastModified()) ?: RecentFile(uri, file.name, kind, Location(Place.APP), file.lastModified())
        }
        folders to files
    }

    /** Folders the user granted through the system folder picker ("On this device" > Add folder). */
    fun grantedFolders(): List<Uri> = app.contentResolver.persistedUriPermissions
        .filter { it.isReadPermission && android.provider.DocumentsContract.isTreeUri(it.uri) }.map { it.uri }

    /** Keeps read/write access to a folder chosen with ACTION_OPEN_DOCUMENT_TREE. */
    fun addFolder(tree: Uri) {
        val both = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        try { app.contentResolver.takePersistableUriPermission(tree, both) }
        catch (_: SecurityException) {
            try { app.contentResolver.takePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
            catch (_: SecurityException) { notify(app.getString(R.string.file_unreadable), true); return }
        }
        filesVersion++
    }

    /** Stops listing a granted folder (its files stay where they are). */
    fun removeFolder(tree: Uri) {
        try { app.contentResolver.releasePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION) }
        catch (_: SecurityException) {
            try { app.contentResolver.releasePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION) } catch (_: SecurityException) {}
        }
        filesVersion++
    }

    /** The display name of a granted folder (or one of its documents). */
    suspend fun treeName(tree: Uri, documentId: String? = null): String = withContext(Dispatchers.IO) {
        val id = documentId ?: android.provider.DocumentsContract.getTreeDocumentId(tree)
        val uri = android.provider.DocumentsContract.buildDocumentUriUsingTree(tree, id)
        runCatching {
            app.contentResolver.query(uri, arrayOf(android.provider.DocumentsContract.Document.COLUMN_DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(0) else null
            }
        }.getOrNull() ?: id.substringAfterLast('/').substringAfterLast(':')
    }

    /** Subfolders (name, document id) and openable files of a granted folder's document [documentId] (its top when null). */
    suspend fun listTree(tree: Uri, documentId: String?): Pair<List<Pair<String, String>>, List<RecentFile>> = withContext(Dispatchers.IO) {
        val id = documentId ?: android.provider.DocumentsContract.getTreeDocumentId(tree)
        val children = android.provider.DocumentsContract.buildChildDocumentsUriUsingTree(tree, id)
        val known = _state.value.recents.associateBy { it.uri }
        val folders = ArrayList<Pair<String, String>>()
        val files = ArrayList<RecentFile>()
        val columns = arrayOf(android.provider.DocumentsContract.Document.COLUMN_DOCUMENT_ID, android.provider.DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            android.provider.DocumentsContract.Document.COLUMN_MIME_TYPE, android.provider.DocumentsContract.Document.COLUMN_LAST_MODIFIED)
        try {
            app.contentResolver.query(children, columns, null, null, null)?.use { c ->
                while (c.moveToNext()) {
                    val child = c.getString(0) ?: continue
                    val name = c.getString(1) ?: continue
                    if (name.startsWith(".")) continue
                    val mime = c.getString(2)
                    if (mime == android.provider.DocumentsContract.Document.MIME_TYPE_DIR) { folders += name to child; continue }
                    val kind = kindOf(extensionFor(name, mime))?.name ?: ARCHIVE_KIND.takeIf { isArchive(name) } ?: continue
                    val uri = android.provider.DocumentsContract.buildDocumentUriUsingTree(tree, child).toString()
                    val modified = if (c.isNull(3)) 0L else c.getLong(3)
                    files += known[uri]?.copy(opened = modified) ?: RecentFile(uri, name, kind, locationOf("content", tree.authority, child), modified)
                }
            }
        } catch (e: Exception) { notify(e.message ?: e.toString(), true) }
        folders.sortedBy { it.first.lowercase() } to files
    }

    fun newFolder(parent: File, name: String) = viewModelScope.launch {
        val clean = name.trim().replace(Regex("""[\\/:*?"<>|]"""), "_")
        if (clean.isEmpty() || clean == "." || clean == "..") return@launch
        val ok = withContext(Dispatchers.IO) { parent.path.startsWith(documentsFolder.path) && File(parent, clean).let { !it.exists() && it.mkdirs() } }
        if (ok) filesVersion++ else notify(app.getString(R.string.file_unwritable), true)
    }

    /** Local permissions are known before the sheet opens. Only provider flags need a query. */
    internal fun localFileAbilities(uri: Uri): Pair<Boolean, Boolean>? {
        if (uri.scheme != "file") return null
        val path = uri.path?.let { File(it).normalize() }
        val own = path != null && path != documentsFolder && path.startsWith(documentsFolder)
        return own to own
    }

    internal suspend fun providerFileAbilities(uri: Uri): Pair<Boolean, Boolean> = withContext(Dispatchers.IO) {
        try {
            if (!android.provider.DocumentsContract.isDocumentUri(app, uri)) return@withContext false to false
            app.contentResolver.query(uri, arrayOf(android.provider.DocumentsContract.Document.COLUMN_FLAGS), null, null, null)?.use { c ->
                if (!c.moveToFirst()) false to false else {
                    val flags = c.getInt(0)
                    (flags and android.provider.DocumentsContract.Document.FLAG_SUPPORTS_RENAME != 0) to
                        (flags and android.provider.DocumentsContract.Document.FLAG_SUPPORTS_DELETE != 0)
                }
            } ?: (false to false)
        } catch (_: Exception) { false to false }
    }

    /** An open file's entry follows its file to a new address (rename, move). */
    private suspend fun readdress(old: RecentFile, newUri: Uri, newName: String) {
        val oldUri = Uri.parse(old.uri)
        _state.value.files.filter { sourceOf(it.id) == oldUri }.forEach { file ->
            sources[file.id] = newUri
            savedState["source-${file.id}"] = newUri.toString()
            _state.update { s -> s.copy(files = s.files.map { if (it.id == file.id) it.copy(name = newName) else it },
                places = s.places + (file.id to locationFor(newUri))) }
        }
        withContext(Dispatchers.IO) { thumbnails.fileFor(old.uri).renameTo(thumbnails.fileFor(newUri.toString())) }
        val moved = old.copy(uri = newUri.toString(), name = newName, location = locationFor(newUri))
        storeRecents { list -> (if (list.any { it.uri == old.uri }) list.map { if (it.uri == old.uri) moved else it } else list + moved) to emptyList() }
        thumbnailsVersion++
        filesVersion++
    }

    /** Renames a file in place (the extension is kept when the new name has none). */
    fun rename(entry: RecentFile, newName: String) = viewModelScope.launch {
        val extension = entry.name.substringAfterLast('.', "")
        var name = newName.trim().replace(Regex("""[\\/:*?"<>|]"""), "_")
        if (name.isEmpty() || name == entry.name) return@launch
        if (!name.contains('.') && extension.isNotEmpty()) name = "$name.$extension"
        val uri = Uri.parse(entry.uri)
        val renamed: Uri? = withContext(Dispatchers.IO) {
            try {
                if (uri.scheme == "file") {
                    val file = File(uri.path!!)
                    val target = File(file.parentFile, name)
                    if (target.exists() || !file.renameTo(target)) null else Uri.fromFile(target)
                } else android.provider.DocumentsContract.renameDocument(app.contentResolver, uri, name)?.also { keepGrant(it) }
            } catch (_: Exception) { null }
        }
        if (renamed == null) notify(app.getString(R.string.file_unwritable), true)
        else readdress(entry, renamed, if (renamed.scheme == "file") renamed.lastPathSegment ?: name else displayNameOf(renamed) ?: name)
    }

    /** Reserve a new file and finish writing it before a move may remove its source. */
    private fun streamCopy(uri: Uri, target: File) {
        val source = app.contentResolver.openInputStream(uri) ?: error(app.getString(R.string.file_unreadable))
        var created = false
        try {
            source.use { input ->
                created = target.createNewFile()
                if (!created) error(app.getString(R.string.file_unwritable))
                target.outputStream().use { output ->
                    input.copyTo(output, 64 * 1024)
                    output.fd.sync()
                }
            }
        } catch (e: Exception) {
            if (created) target.delete()
            throw e
        }
    }

    /** "Make a copy": a new file next to the app's own files (or in its folder), added to Recent. */
    fun copy(entry: RecentFile) = viewModelScope.launch {
        try {
            val uri = Uri.parse(entry.uri)
            val target = withContext(Dispatchers.IO) {
                require(File(entry.name).name == entry.name)
                val folder = if (uri.scheme == "file") File(uri.path!!).parentFile!! else createFolder.takeIf { it.isDirectory } ?: documentsFolder
                folder.mkdirs()
                val stem = entry.name.substringBeforeLast('.', entry.name) + " " + app.getString(R.string.copy_suffix)
                val extension = entry.name.substringAfterLast('.', "bin")
                File(folder, freeName(stem, extension) { File(folder, it).exists() }).also { streamCopy(uri, it) }
            }
            val copyUri = Uri.fromFile(target)
            withContext(Dispatchers.IO) { thumbnails.fileFor(entry.uri).takeIf { it.exists() }?.copyTo(thumbnails.fileFor(copyUri.toString()), true) }
            storeRecents { recentAdd(it, entry.copy(uri = copyUri.toString(), name = target.name, location = Location(Place.APP),
                opened = System.currentTimeMillis(), pinned = false)) }
            thumbnailsVersion++
            filesVersion++
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) { notify(e.message ?: e.toString(), true) }
    }

    /** Moves a file into one of the app's folders (from another place or another folder of its own). */
    fun moveInto(entry: RecentFile, folder: File) = viewModelScope.launch {
        val uri = Uri.parse(entry.uri)
        val target: File? = withContext(Dispatchers.IO) {
            try {
                if (File(entry.name).name != entry.name || !folder.canonicalFile.startsWith(documentsFolder.canonicalFile)) return@withContext null
                folder.mkdirs()
                val target = File(folder, freeName(entry.name.substringBeforeLast('.', entry.name), entry.name.substringAfterLast('.', "bin")) {
                    File(folder, it).exists() })
                if (uri.scheme == "file") {
                    val file = File(uri.path!!)
                    if (file.parentFile == folder) return@withContext null
                    if (!file.renameTo(target)) return@withContext null
                } else {
                    streamCopy(uri, target)
                    if (!android.provider.DocumentsContract.deleteDocument(app.contentResolver, uri)) { target.delete(); return@withContext null }
                }
                target
            } catch (_: Exception) { null }
        }
        if (target == null) notify(app.getString(R.string.file_unwritable), true)
        else readdress(entry, Uri.fromFile(target), target.name)
    }

    /** Deletes files (the caller asked first); open ones are closed, their entries leave Recent. */
    fun delete(entries: List<RecentFile>) = viewModelScope.launch {
        val failed = ArrayList<RecentFile>()
        for (entry in entries) {
            val uri = Uri.parse(entry.uri)
            _state.value.files.filter { sourceOf(it.id) == uri }.forEach { close(it) }
            val ok = withContext(Dispatchers.IO) {
                try {
                    if (uri.scheme == "file") File(uri.path!!).let { it.path.startsWith(documentsFolder.path) && it.delete() }
                    else android.provider.DocumentsContract.deleteDocument(app.contentResolver, uri)
                } catch (_: Exception) { false }
            }
            if (ok) {
                withContext(Dispatchers.IO) { thumbnails.forget(entry.uri) }
                storeRecents { list -> list.filterNot { it.uri == entry.uri } to emptyList() }
            } else failed += entry
        }
        filesVersion++
        if (failed.isNotEmpty()) notify(app.getString(R.string.delete_failed, failed.joinToString(", ") { it.name }), true)
    }

    /** Deletes an empty folder of the app's own documents. */
    fun deleteFolder(folder: File) = viewModelScope.launch {
        val ok = withContext(Dispatchers.IO) { folder.path.startsWith(documentsFolder.path) && folder != documentsFolder && folder.delete() }
        if (ok) filesVersion++ else notify(app.getString(R.string.folder_not_empty), true)
    }

    private fun release(uri: Uri) {
        if (uri.scheme != "content") return
        try {
            app.contentResolver.releasePersistableUriPermission(uri,
                Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
        } catch (_: SecurityException) { /* Not persisted. */ }
    }

    /** Adds or refreshes the Recent entry of an open file that can be opened again (with its text for search). */
    private fun remember(file: OpenedFile) {
        val uri = sourceOf(file.id) ?: return
        if (uri.scheme == "content" && app.contentResolver.persistedUriPermissions.none { it.uri == uri && it.isReadPermission }) return
        val location = _state.value.places[file.id] ?: locationFor(uri)
        val entry = RecentFile(uri.toString(), displayNameOf(uri) ?: file.name, file.kind.name, location,
            System.currentTimeMillis(), text = searchText(file.content))
        viewModelScope.launch { storeRecents { recentAdd(it, entry) } }
        storeThumbnail(entry.uri, file)
    }

    // MARK: - Thumbnails of recent files (home screen)

    val thumbnails = Thumbnails(File(app.noBackupFilesDir, "thumbs"), File(app.cacheDir, "thumbs"))

    /** Bumped whenever a thumbnail is written, so that the home screen reloads it. */
    var thumbnailsVersion by androidx.compose.runtime.mutableIntStateOf(0)
        private set

    private val thumbnailJobs = HashSet<String>()

    private fun storeThumbnail(uri: String, file: OpenedFile) {
        if (file.content == null) return
        viewModelScope.launch {
            if (withContext(Dispatchers.Default) { thumbnails.store(uri, file) }) thumbnailsVersion++
        }
    }

    /** The thumbnail key of a template in the current language (templates are drawn by the engine, once). */
    fun templateKey(template: Template): String = "template:${template.id}:${siteLanguage()}"

    fun ensureTemplateThumbnail(template: Template) {
        val key = templateKey(template)
        if (thumbnails.has(key) || !thumbnailJobs.add(key)) return
        viewModelScope.launch {
            val stored = withContext(Dispatchers.Default) {
                runCatching {
                    val bytes = buildTemplate(template, siteLanguage())
                    thumbnails.store(key, load(-1, "template.${template.extension}", template.extension, template.kind, bytes))
                }.getOrDefault(false)
            }
            if (stored) thumbnailsVersion++
        }
    }

    // Do not decode a screenful of independent documents simultaneously.
    private val thumbnailLock = Mutex()

    /** Draws the thumbnail of a recent file that has none yet (read from its address; once per session). */
    fun ensureThumbnail(entry: RecentFile) {
        if (thumbnails.has(entry.uri) || !thumbnailJobs.add(entry.uri)) return
        val kind = runCatching { FileKind.valueOf(entry.kind) }.getOrNull() ?: return
        viewModelScope.launch {
            val stored = withContext(Dispatchers.Default) {
                runCatching {
                    thumbnailLock.withLock {
                        if (thumbnails.has(entry.uri)) return@withLock false
                        val bytes = app.readPickedFile(Uri.parse(entry.uri))
                        val extension = extensionFor(entry.name, null)
                        thumbnails.store(entry.uri, load(-1, entry.name, extension, kind, bytes))
                    }
                }.getOrDefault(false)
            }
            if (stored) thumbnailsVersion++
        }
    }

    private fun displayNameOf(uri: Uri): String? = if (uri.scheme == "file") uri.lastPathSegment else try {
        app.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) c.getString(0) else null
        }
    } catch (_: Exception) { null }

    fun pin(entry: RecentFile, pinned: Boolean) = viewModelScope.launch {
        storeRecents { list -> list.map { if (it.uri == entry.uri) it.copy(pinned = pinned) else it } to emptyList() }
    }

    fun forget(entry: RecentFile) = viewModelScope.launch {
        withContext(Dispatchers.IO) { thumbnails.forget(entry.uri) }
        storeRecents { list -> list.filterNot { it.uri == entry.uri } to list.filter { it.uri == entry.uri } }
    }

    /** Opens a Recent entry again, or shows it when it is open already. */
    fun openRecent(entry: RecentFile) {
        val uri = Uri.parse(entry.uri)
        val open = _state.value.files.firstOrNull { sourceOf(it.id) == uri }
        if (open != null) {
            select(open.kind, open.id)
            sectionFor(open.kind).takeIf { it in productSections }?.let(::show)
            return
        }
        open(uri)
    }

    /** Where a file lives, for the top bar and the Recent list. */
    fun locationFor(uri: Uri): Location {
        val authority = uri.authority
        val documentId = try {
            if (uri.scheme == "content" && android.provider.DocumentsContract.isDocumentUri(app, uri))
                android.provider.DocumentsContract.getDocumentId(uri) else null
        } catch (_: Exception) { null }
        val label = authority?.let {
            try { app.packageManager.resolveContentProvider(it, 0)?.loadLabel(app.packageManager)?.toString() }
            catch (_: Exception) { null }
        }
        return locationOf(uri.scheme, authority, documentId, label)
    }

    /** Whether the app may write [uri] back (a persisted or current write grant, or its own folder). */
    private fun writable(uri: Uri): Boolean {
        if (uri.scheme == "file") return uri.path?.startsWith(documentsFolder.path) == true
        val granted = app.contentResolver.persistedUriPermissions.any { it.uri == uri && it.isWritePermission } ||
            app.checkCallingOrSelfUriPermission(uri, Intent.FLAG_GRANT_WRITE_URI_PERMISSION) == android.content.pm.PackageManager.PERMISSION_GRANTED
        if (!granted) return false
        return try {
            if (!android.provider.DocumentsContract.isDocumentUri(app, uri)) return true
            app.contentResolver.query(uri, arrayOf(android.provider.DocumentsContract.Document.COLUMN_FLAGS), null, null, null)?.use { c ->
                !c.moveToFirst() || c.getInt(0) and android.provider.DocumentsContract.Document.FLAG_SUPPORTS_WRITE != 0
            } ?: true
        } catch (_: Exception) { true }
    }

    /** Keeps the grant of a picked file so that it can be saved in place and opened again from Recent. */
    private fun keepGrant(uri: Uri) {
        if (uri.scheme != "content") return
        val both = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        try { app.contentResolver.takePersistableUriPermission(uri, both) }
        catch (_: SecurityException) {
            try { app.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
            catch (_: SecurityException) { /* A temporary grant ("Open with", Share): this session only. */ }
        }
    }

    /** Marks an open file as edited in place at [uri] (or not), and where it lives. */
    private fun place(id: Long, uri: Uri, inPlace: Boolean) {
        sources[id] = uri
        savedState["source-$id"] = uri.toString()
        savedState["in-place-$id"] = inPlace
        val location = locationFor(uri)
        _state.update { it.copy(places = it.places + (id to location),
            inPlace = if (inPlace) it.inPlace + id else it.inPlace - id, saveFailed = it.saveFailed - id) }
    }

    /** "New" creates the file at once, in the app's own Documents folder, and opens it for editing in place. */
    /** US Letter in the regions that use it, A4 elsewhere. */
    private fun blankPaperSize(): String =
        if (java.util.Locale.getDefault().country in setOf("US", "CA", "MX", "PH", "CL", "CO", "VE", "GT", "PR")) "Letter" else "A4"

    fun createFile(stem: String, extension: String, bytes: ByteArray) {
        viewModelScope.launch {
            try {
                val target = withContext(Dispatchers.IO) {
                    val folder = createFolder.takeIf { it.isDirectory && it.path.startsWith(documentsFolder.path) } ?: documentsFolder
                    folder.mkdirs()
                    val name = freeName(stem.replace(Regex("""[\\/:*?"<>|]"""), "_"), extension) { File(folder, it).exists() }
                    File(folder, name).also { it.writeBytes(bytes) }
                }
                val uri = Uri.fromFile(target)
                openBytes(target.name, null, bytes, source = uri)?.let { remember(it) }
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) { notify(app.getString(R.string.file_unwritable) + " " + e.localizedMessage, true) }
        }
    }

    private suspend fun replace(file: OpenedFile, updated: OpenedFile) {
        updated.error?.let { error(it) }
        changes.withLock {
            val state = _state.value
            if (state.files.none { it.id == file.id && it.version == file.version }) return
            state.previous[file.id]?.let { push(olderUndo, file.id, it) }
            olderRedo.remove(file.id)
            persist(DocumentDraft(updated, state.savedVersions.getValue(file.id), previous = file))
            _state.update { it.copy(editingId = null) }
        }
    }

    private fun change(action: suspend () -> Unit) {
        viewModelScope.launch {
            try { changes.withLock { action() } }
            catch (e: CancellationException) { throw e }
            catch (e: Exception) { notify(app.getString(R.string.file_unwritable) + " " + e.localizedMessage, true) }
        }
    }

    fun history(file: OpenedFile, undo: Boolean) = change {
        val s = _state.value
        if (s.files.none { it.id == file.id && it.version == file.version }) return@change
        val version = (if (undo) s.previous else s.following)[file.id] ?: return@change
        if (hasDeepHistory(file)) return@change stepHistory(file, version, undo)
        persist(DocumentDraft(version, s.savedVersions.getValue(file.id), previous = file.takeUnless { undo }, following = file.takeIf { undo }))
    }

    // MARK: - Markdown, HTML and text files

    // Every file keeps several Undo steps in memory (approved: multi-step Undo/Redo in the top bar); the working
    // copy keeps the nearest step.
    @Suppress("UNUSED_PARAMETER")
    private fun hasDeepHistory(file: OpenedFile) = true

    private fun push(stacks: HashMap<Long, ArrayDeque<OpenedFile>>, id: Long, file: OpenedFile) {
        val stack = stacks.getOrPut(id) { ArrayDeque() }
        stack.addLast(file)
        val depth = undoLimit(file)
        val budget = minOf(96L * 1024 * 1024, Runtime.getRuntime().maxMemory() / 8)
        var bytes = stack.sumOf { it.bytes.size.toLong() }
        while (stack.size > 1 && (stack.size > depth || bytes > budget)) {
            bytes -= stack.removeFirst().bytes.size
        }
    }

    private fun pop(stacks: HashMap<Long, ArrayDeque<OpenedFile>>, id: Long): OpenedFile? = stacks[id]?.removeLastOrNull()

    private suspend fun stepHistory(file: OpenedFile, version: OpenedFile, undo: Boolean) {
        val s = _state.value
        val saved = s.savedVersions.getValue(file.id)
        if (undo) {
            s.following[file.id]?.let { push(olderRedo, file.id, it) }
            persist(DocumentDraft(version, saved, previous = pop(olderUndo, file.id), following = file))
        } else {
            s.previous[file.id]?.let { push(olderUndo, file.id, it) }
            persist(DocumentDraft(version, saved, previous = file, following = pop(olderRedo, file.id)))
        }
    }

    /** Undo or Redo of the file's current version, awaited (the text editor first applies its own pending edit). */
    suspend fun historyNow(fileId: Long, undo: Boolean) = changes.withLock {
        val s = _state.value
        val file = s.files.firstOrNull { it.id == fileId } ?: return@withLock
        val version = (if (undo) s.previous else s.following)[fileId] ?: return@withLock
        if (hasDeepHistory(file)) stepHistory(file, version, undo)
        else persist(DocumentDraft(version, s.savedVersions.getValue(fileId), previous = file.takeUnless { undo }, following = file.takeIf { undo }))
    }

    /** Makes a new version of the current file [id] with [make] (on the engine dispatcher) as one Undo step. */
    private suspend fun <T> revise(id: Long, make: (OpenedFile) -> Pair<OpenedFile, T>?): T? = changes.withLock {
        val file = _state.value.files.firstOrNull { it.id == id } ?: return@withLock null
        val (updated, result) = engine { make(file) } ?: return@withLock null
        if (updated !== file) {
            val state = _state.value
            if (hasDeepHistory(file)) state.previous[id]?.let { push(olderUndo, id, it) }
            olderRedo.remove(id)
            persist(DocumentDraft(updated, state.savedVersions.getValue(id), previous = file))
        }
        result
    }

    /** The engine session showing [file]'s version (opened again from its bytes after Undo/Redo or process death). */
    private fun markupSession(file: OpenedFile): MarkupDocument {
        markupSessions[file.id]?.let { (version, session) -> if (version == file.version) return session }
        markupSessions.remove(file.id)?.second?.close()
        return MarkupDocument.open(file.bytes, file.extension).also { markupSessions[file.id] = file.version to it }
    }

    /**
     * Applies a formatted-view command (JSON, see [MarkupCommand]) to the current version of Markdown/HTML file
     * [fileId] as one Undo step. Returns the change, or null when the file is not open; throws when the engine
     * refuses the command (nothing changes then).
     */
    suspend fun markupApply(fileId: Long, command: String): MarkupChange? = revise(fileId) { file ->
        if (file.content !is FileContent.Markup) return@revise null
        val session = markupSession(file)
        val change = parseMarkupChange(session.apply(command))
        val content = markupContent(session)
        val version = UUID.randomUUID().toString()
        if (content == file.content) return@revise file to change
        markupSessions[file.id] = version to session
        file.copy(bytes = session.save(), content = content, version = version) to change
    }

    // MARK: - Image provenance (AI generation, Content Credentials)

    private val provenance = java.util.concurrent.ConcurrentHashMap<Long, Pair<String, cc.off42.mobile.ImageProvenance>>()

    /** The provenance already read for [file]'s current version, or null. */
    fun cachedProvenance(file: OpenedFile): cc.off42.mobile.ImageProvenance? =
        provenance[file.id]?.takeIf { it.first == file.version }?.second

    /** Provenance of [file]'s current bytes (imageProvenance never fails), read once per version off the main thread. */
    suspend fun imageProvenance(file: OpenedFile): cc.off42.mobile.ImageProvenance =
        cachedProvenance(file) ?: engine { cc.off42.mobile.imageProvenance(file.bytes) }.also { provenance[file.id] = file.version to it }

    // MARK: - Word, OpenDocument and RTF typed on the page (the engine's edit session)

    private val docSessions = HashMap<Long, Pair<String, cc.off42.mobile.EditSession>>()

    /** The edit session showing [file]'s version (opened again from its bytes after Undo/Redo or process death). */
    private fun docSession(file: OpenedFile): cc.off42.mobile.EditSession {
        docSessions[file.id]?.let { (version, session) -> if (version == file.version) return session }
        docSessions.remove(file.id)?.second?.close()
        return cc.off42.mobile.EditSession.open(file.bytes, file.extension).also {
            it.useFileHistory()
            docSessions[file.id] = file.version to it
        }
    }

    /** The paragraphs of the current version of document [fileId], or null when it cannot be typed on. */
    suspend fun documentSnapshot(fileId: Long): DocSnapshot? = changes.withLock {
        val file = _state.value.files.firstOrNull { it.id == fileId } ?: return@withLock null
        if (file.content !is FileContent.Document || !typesOnPage(file.extension)) return@withLock null
        engine { runCatching { parseDocSnapshot(docSession(file).snapshot("")) }.getOrNull() }
    }

    /** The printed page count of document [fileId] (the layout of its PDF), or null. */
    suspend fun documentPageCount(fileId: Long): Int? = changes.withLock {
        val file = _state.value.files.firstOrNull { it.id == fileId } ?: return@withLock null
        if (file.content !is FileContent.Document || !typesOnPage(file.extension)) return@withLock null
        engine { runCatching { docSession(file).pageCount().toInt() }.getOrNull() }
    }

    /**
     * Applies edit42 commands (a JSON array) to document [fileId] as one Undo step and writes the file in its own
     * format. Returns the caret the last command left and the new paragraphs; throws when the engine refuses.
     */
    suspend fun documentApply(fileId: Long, commands: String): Pair<Pair<Long, Int>?, DocSnapshot>? = revise(fileId) { file ->
        if (file.content !is FileContent.Document || !typesOnPage(file.extension)) return@revise null
        val session = docSession(file)
        try {
            val caret = parseCaret(session.apply(commands))
            val snapshot = parseDocSnapshot(session.snapshot(""))
            val saved = session.saveDocumentWithPreview(file.extension)
            val bytes = saved.bytes
            val preview = saved.preview
            val version = UUID.randomUUID().toString()
            docSessions[file.id] = version to session
            file.copy(bytes = bytes, content = FileContent.Document(preview.html, preview.info), version = version) to (caret to snapshot)
        } catch (e: Exception) {
            // The session may hold half of the change: open it again from the file next time.
            docSessions.remove(file.id)?.second?.close()
            throw e
        }
    }

    /** A picture of document [fileId] (its bytes as stored), or null. */
    suspend fun documentImage(fileId: Long, id: Long): ByteArray? = changes.withLock {
        val file = _state.value.files.firstOrNull { it.id == fileId } ?: return@withLock null
        if (file.content !is FileContent.Document || !typesOnPage(file.extension)) return@withLock null
        engine { runCatching { docSession(file).image(id.toULong()) }.getOrNull() }
    }

    fun documentApplyLater(fileId: Long, commands: String) = later { documentApply(fileId, commands) }

    /**
     * Ticks or clears the task-list item of block [block] of Markdown file [fileId] through the engine (it rewrites
     * only "[ ]" and "[x]" in the source), one Undo step. Returns the new state, or null when the block has no task.
     */
    suspend fun markupToggleTask(fileId: Long, block: Int): Boolean? = revise(fileId) { file ->
        if (file.content !is FileContent.Markup) return@revise null
        val session = markupSession(file)
        val tasks = cc.off42.mobile.markupTasks(session)
        val index = tasks.indexOfFirst { it.block.toInt() == block }.takeIf { it >= 0 } ?: return@revise null
        val next = !tasks[index].checked
        cc.off42.mobile.markupSetTask(session, index.toUInt(), next)
        val version = UUID.randomUUID().toString()
        markupSessions[file.id] = version to session
        file.copy(bytes = session.save(), content = markupContent(session), version = version) to next
    }

    /** The markup view's text applied to Markdown/HTML file [fileId] as one source edit (one Undo step). */
    suspend fun editMarkupSource(fileId: Long, source: String): Boolean {
        val content = _state.value.files.firstOrNull { it.id == fileId }?.content as? FileContent.Markup ?: return false
        val command = MarkupCommand.sourceDiff(content.source, source) ?: return false
        return markupApply(fileId, command) != null
    }

    /** The text editor's text as the next version of text file [fileId] (one Undo step). */
    suspend fun editText(fileId: Long, text: String): Boolean = revise(fileId) { file ->
        val content = file.content as? FileContent.Text ?: return@revise null
        if (content.text == text) return@revise null
        file.copy(bytes = sourceSave(text, content.settings), content = content.copy(text = text),
            version = UUID.randomUUID().toString()) to true
    } ?: false

    /**
     * Encoding and line endings of text file [fileId] (canvas TxtEncoding), one Undo step: [encoding] reads the
     * file's bytes again in that encoding; [lineEnding] ("lf"/"crlf") and [utf8] (save in UTF-8) write it anew.
     */
    suspend fun setTextSettings(fileId: Long, encoding: String, lineEnding: String, utf8: Boolean): Boolean = revise(fileId) { file ->
        val content = file.content as? FileContent.Text ?: return@revise null
        val old = content.settings
        val reread = !encoding.equals(old.encoding, ignoreCase = true)
        // Read again by the engine (UTF-8/16, Windows-1251/1252, KOI8-R, ISO-8859-1); invalid UTF is refused, not replaced.
        val text = if (!reread) content.text else cc.off42.mobile.textDecode(file.bytes, encoding).replace("\r\n", "\n").replace('\r', '\n')
        val target = cc.off42.mobile.TextFileSettings(if (utf8) "utf-8" else encoding, if (utf8) false else old.bom && !reread, lineEnding)
        if (!reread && target == old) return@revise null
        val rewrite = target.encoding != encoding || !target.lineEnding.equals(old.lineEnding, ignoreCase = true) || !reread && target != old
        val bytes = if (rewrite) cc.off42.mobile.textEncode(text, target.encoding, target.bom, target.lineEnding) else file.bytes
        file.copy(bytes = bytes, content = content.copy(text = text, settings = target), version = UUID.randomUUID().toString()) to true
    } ?: false

    /** For editors that close with an unapplied edit (the screen left or the file switched). */
    private fun later(action: suspend () -> Unit) {
        viewModelScope.launch {
            try { action() }
            catch (e: CancellationException) { throw e }
            catch (e: Exception) { notify(e.message ?: e.toString(), true) }
        }
    }

    /** Applies an editor's held-back change after it has left the screen. */
    fun applyLater(action: suspend () -> Unit) = later(action)

    fun editTextLater(fileId: Long, text: String) = later { editText(fileId, text) }

    fun editMarkupSourceLater(fileId: Long, source: String) = later { editMarkupSource(fileId, source) }

    fun markupApplyLater(fileId: Long, command: String) = later { markupApply(fileId, command) }

    /** Saves a Markdown, HTML or text file in its own format: the source as read, with the edits. */
    fun save(file: OpenedFile) {
        val extension = file.name.substringAfterLast('.', "")
        val mime = mimeType(extension).takeUnless { it == "application/octet-stream" }
            ?: android.webkit.MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension.lowercase())
            ?: "application/octet-stream"
        output(file.name, file.bytes, file, mime)
    }

    /**
     * The address of a picture chosen for Markdown/HTML file [fileId]: its name (Android's picker gives no folder).
     * Its bytes are kept for this session so that the Pages layout and Save As PDF can print it.
     */
    suspend fun pickPicture(fileId: Long, uri: Uri): String {
        val reference = imageReference(displayName(uri))
        val bytes = try { app.readPickedFile(uri) }
        catch (e: CancellationException) { throw e }
        catch (_: Exception) { null }
        if (bytes != null) {
            pictures.merge(fileId, mapOf(reference to bytes)) { old, new -> old + new }
            _state.update { it.copy(picturesVersion = it.picturesVersion + 1) }
        }
        return reference
    }

    /** The display name of a picked file (for picture references). */
    suspend fun displayName(uri: Uri): String = withContext(Dispatchers.IO) {
        app.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) c.getString(0) else null
        } ?: uri.lastPathSegment?.substringAfterLast('/') ?: "image"
    }

    fun close(file: OpenedFile) = change {
        withContext(Dispatchers.IO) { drafts.remove(file.id) }
        markupSessions.remove(file.id)?.second?.close()
        docSessions.remove(file.id)?.second?.close()
        recognizedWords.remove(file.id)
        olderUndo.remove(file.id)
        olderRedo.remove(file.id)
        pictures.remove(file.id)
        sources.remove(file.id)
        looked.remove(file.id)
        saveJobs.remove(file.id)?.cancel()
        savedState.remove<String>("source-${file.id}")
        savedState.remove<Boolean>("in-place-${file.id}")
        if (_state.value.selected[file.kind] == file.id) select(file.kind, null)
        _state.update { s -> s.copy(files = s.files.filterNot { it.id == file.id }, savedVersions = s.savedVersions - file.id,
            closing = null, previous = s.previous - file.id, recognized = s.recognized - file.id, places = s.places - file.id, inPlace = s.inPlace - file.id,
            saveFailed = s.saveFailed - file.id, pictureFolderOffers = s.pictureFolderOffers - file.id, following = s.following - file.id, editingId = s.editingId.takeUnless { it == file.id }) }
    }

    fun notify(text: String, error: Boolean = false) = _state.update { it.copy(notice = Notice(text, error)) }

    fun noticeShown() = _state.update { it.copy(notice = null) }

    fun recognized(id: Long, text: String) = _state.update { it.copy(recognized = it.recognized + (id to text)) }

    /** Word boxes of each scanned page's version, for the saved PDF's invisible text layer. */
    private val recognizedWords = java.util.concurrent.ConcurrentHashMap<Long, Pair<String, RecognizedText>>()

    fun recognized(page: OpenedFile, text: RecognizedText) {
        recognizedWords[page.id] = page.version to text
        recognized(page.id, text.text)
    }

    /** The recognised words of [page]'s current version, or null when it has not been recognised since it changed. */
    fun recognizedWords(page: OpenedFile): RecognizedText? = recognizedWords[page.id]?.takeIf { it.first == page.version }?.second

    /** Opens several files one after another, in this order (SCN42's scanned pages). */
    fun openInOrder(uris: List<Uri>, mimeHint: String?) {
        viewModelScope.launch { for (uri in uris) openNow(uri, mimeHint) }
    }

    private val _video = MutableStateFlow<List<VideoClip>?>(null)
    /** The montage open in IMG42's video player (its clips in order), or null. */
    val video: StateFlow<List<VideoClip>?> = _video.asStateFlow()

    private val _videoTitles = MutableStateFlow<List<VideoTitle>>(emptyList())
    /** Titles over the open montage, on its own timeline. */
    val videoTitles: StateFlow<List<VideoTitle>> = _videoTitles.asStateFlow()

    private val _videoSubtitles = MutableStateFlow<VideoSubtitles?>(null)
    /** Subtitles opened for one of the montage's videos (picked, or found beside the video), or null. */
    val videoSubtitles: StateFlow<VideoSubtitles?> = _videoSubtitles.asStateFlow()

    /** The subtitles' cues on the last saved video's timeline, for the .srt saved beside it. */
    private var exportedCues: List<SubtitleCue> = emptyList()
    private val exportCancel = java.util.concurrent.atomic.AtomicBoolean(false)

    private suspend fun openVideoNow(uri: Uri, name: String) {
        val clip = clipOf(uri, name) ?: return
        _video.value = listOf(clip)
        _videoTitles.value = emptyList()
        _videoSubtitles.value = null
        show(Section.IMAGES)
        sidecarSubtitles(uri, name)?.let { _videoSubtitles.value = it }
    }

    /**
     * A subtitle file named as the video (movie.mp4 → movie.srt, .vtt or .ass) in the video's folder, when the app can
     * read that folder: a file address, or a folder the user granted (Images and Markdown pictures share the grants).
     */
    private suspend fun sidecarSubtitles(uri: Uri, name: String): VideoSubtitles? = withContext(Dispatchers.IO) {
        val base = name.substringBeforeLast('.')
        for (ext in listOf("srt", "vtt", "ass", "ssa")) {
            val file = "$base.$ext"
            val bytes = try {
                when (uri.scheme) {
                    "file" -> uri.path?.let { java.io.File(it).resolveSibling(file) }?.takeIf { it.isFile && it.length() <= SUBTITLE_LIMIT }?.readBytes()
                    "content" -> folders.treeFor(uri)?.let { folders.read(it, uri, file) }
                    else -> null
                }
            } catch (_: Exception) { null } ?: continue
            val parsed = runCatching { parseSubtitles(bytes) }.getOrNull() ?: continue
            return@withContext VideoSubtitles(file, uri, parsed.first, parsed.second)
        }
        null
    }

    private suspend fun clipOf(uri: Uri, name: String): VideoClip? = try {
        val info = withContext(Dispatchers.IO) { keepGrant(uri); videoInfo(app, uri) }
        if (info.durationUs <= 0) { notify(app.getString(R.string.file_unreadable), error = true); null }
        else VideoClip(uri, name, info.durationUs)
    } catch (e: CancellationException) { throw e } catch (e: Exception) {
        notify(app.getString(R.string.file_unreadable), error = true); null
    }

    /** Adds a clip at the end of the open montage (Clips ▸ Add). */
    fun addVideoClip(uri: Uri) {
        viewModelScope.launch {
            val name = withContext(Dispatchers.IO) {
                app.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
            } ?: uri.lastPathSegment?.substringAfterLast('/') ?: "video"
            val clip = clipOf(uri, name) ?: return@launch
            _video.value = (_video.value ?: emptyList()) + clip
        }
    }

    fun setVideoClips(clips: List<VideoClip>) { _video.value = clips.ifEmpty { null } }

    fun setVideoTitles(titles: List<VideoTitle>) { _videoTitles.value = titles }

    fun setVideoSubtitles(subtitles: VideoSubtitles?) { _videoSubtitles.value = subtitles }

    fun closeVideo() {
        exportCancel.set(true)
        _video.value = null
        _videoTitles.value = emptyList()
        _videoSubtitles.value = null
    }

    /** Opens a subtitle file (SRT, WebVTT, ASS) for the video [source]; [done] gets whether it could be read. */
    fun openSubtitles(uri: Uri, source: Uri, done: (Boolean) -> Unit = {}) {
        viewModelScope.launch {
            val read = try {
                val (name, bytes) = withContext(Dispatchers.IO) {
                    val name = app.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
                        ?: uri.lastPathSegment?.substringAfterLast('/') ?: "subtitles"
                    name to app.contentResolver.openInputStream(uri)!!.use { it.readBounded(SUBTITLE_LIMIT, "Unreadable subtitles") }
                }
                val (format, cues) = engine { parseSubtitles(bytes) }
                VideoSubtitles(name, source, format, cues)
            } catch (e: CancellationException) { throw e } catch (e: Exception) { null }
            if (read == null) notify(app.getString(R.string.video_subtitles_unreadable), error = true) else _videoSubtitles.value = read
            done(read != null)
        }
    }

    /** Saves the open subtitles with their timing shift as an SRT file at [out]. */
    fun saveSubtitles(out: Uri) {
        val subtitles = _videoSubtitles.value ?: return
        writeSrt(out, subtitlesToSrt(subtitles.cues, subtitles.offsetMs))
    }

    /** Saves the subtitles of the video just exported, on its timeline, as an SRT file at [out]. */
    fun saveExportedSubtitles(out: Uri) = writeSrt(out, subtitlesToSrt(exportedCues))

    private fun writeSrt(out: Uri, text: String) {
        viewModelScope.launch {
            try {
                withContext(Dispatchers.IO) { app.contentResolver.openOutputStream(out, "wt")!!.use { it.write(text.toByteArray()) } }
                notify(app.getString(R.string.video_subtitles_saved))
            } catch (e: CancellationException) { throw e } catch (e: Exception) {
                notify(app.getString(R.string.video_export_failed), error = true)
            }
        }
    }

    /** Stops the video being saved (the partial file is deleted). */
    fun cancelVideoExport() = exportCancel.set(true)

    /**
     * Writes the montage to [out] (an MP4 the user chose). Without titles or burned-in subtitles the clips are copied
     * without re-encoding; with them the picture is re-encoded with the overlay drawn in ([renderMontage]). [done]
     * gets whether the video was saved and, for [SubtitleExport.FILE], whether an .srt is to be saved beside it.
     */
    fun exportVideo(out: Uri, keepAudio: Boolean, subtitles: SubtitleExport, onProgress: (Float) -> Unit,
                    done: (saved: Boolean, saveSubtitles: Boolean) -> Unit) {
        val clips = _video.value ?: return
        val subs = _videoSubtitles.value?.takeIf { it.cues.isNotEmpty() && clips.any { c -> c.uri == it.source } }
        val overlay = MontageOverlay(_videoTitles.value, subs.takeIf { subtitles == SubtitleExport.BURN })
        exportCancel.set(false)
        viewModelScope.launch {
            val segments = try {
                withContext(Dispatchers.IO) {
                    app.contentResolver.openFileDescriptor(out, "rwt")!!.use { fd ->
                        if (overlay.isEmpty) ArrayList<MontageSegment>().also { writeMontage(app, clips, fd.fileDescriptor, keepAudio, onProgress, it, exportCancel::get) }
                        else renderMontage(app, clips, fd.fileDescriptor, keepAudio, overlay, onProgress, exportCancel::get)
                    }
                }
            } catch (e: CancellationException) { throw e } catch (e: Exception) {
                withContext(Dispatchers.IO) { runCatching { android.provider.DocumentsContract.deleteDocument(app.contentResolver, out) } }
                notify(when (e) {
                    is VideoCancelledException -> app.getString(R.string.video_export_cancelled)
                    is VideoEditException -> app.getString(e.reason, e.clip)
                    else -> app.getString(R.string.video_export_failed)
                }, error = e !is VideoCancelledException)
                null
            }
            if (segments != null) notify(app.getString(R.string.video_saved))
            exportedCues = if (segments != null && subs != null && subtitles == SubtitleExport.FILE) montageCues(subs, segments) else emptyList()
            done(segments != null, exportedCues.isNotEmpty())
        }
    }

    /** Opens a file chosen in the system picker or received through "Open with"/share. */
    fun open(uri: Uri, mimeHint: String? = null, afterRead: () -> Unit = {}) {
        viewModelScope.launch { openNow(uri, mimeHint, afterRead) }
    }

    private suspend fun openNow(uri: Uri, mimeHint: String?, afterRead: () -> Unit = {}) {
        busy(true)
        try {
            // Videos open in IMG42's player straight from their address (never read into memory).
            if (Section.IMAGES in productSections) {
                val (name, mime) = withContext(Dispatchers.IO) {
                    val resolver = app.contentResolver
                    (resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
                        ?: uri.lastPathSegment?.substringAfterLast('/') ?: "video") to (mimeHint ?: resolver.getType(uri))
                }
                if (isVideo(name, mime)) { openVideoNow(uri, name); return }
            }
            val (name, bytes, mime) = withContext(Dispatchers.IO) {
                val resolver = app.contentResolver
                val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                    if (c.moveToFirst()) c.getString(0) else null
                } ?: uri.lastPathSegment?.substringAfterLast('/') ?: "file"
                val bytes = app.readPickedFile(uri)
                keepGrant(uri)
                Triple(name, bytes, mimeHint ?: resolver.getType(uri))
            }
            openBytes(name, mime, bytes, source = uri)?.let { remember(it) }
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) {
            notify(e.message ?: e.toString(), error = true)
        } finally {
            afterRead()
            busy(false)
        }
    }

    /**
     * Opens bytes under a name; also the entry point of the instrumented tests. [source] is the address the file was
     * read from (the folder of its pictures).
     */
    suspend fun openBytes(name: String, mimeType: String?, bytes: ByteArray, source: Uri? = null): OpenedFile? {
        val extension = extensionFor(name, mimeType)
        // DOC42 accepts text/* from other apps: a CSV there opens as plain text, not in a spreadsheet it lacks.
        val kind = kindOf(extension).let {
            if (it == FileKind.SPREADSHEET && extension.lowercase() in setOf("csv", "tsv") && Section.SPREADSHEETS !in productSections
                && Section.DOCUMENTS in productSections) FileKind.DOCUMENT else it
        }
        val section = if (productSections.first() == Section.SCANS && kind == FileKind.IMAGE) Section.SCANS else kind?.let(::sectionFor)
        if (kind == null || section == null || section !in productSections) {
            notify(app.getString(R.string.file_unsupported, extension), error = true)
            return null
        }
        busy(true)
        try {
            restore.join()
            return withContext(Dispatchers.Main.immediate) {
                changes.withLock {
                    val id = nextId++
                    val file = engine { load(id, name, extension, kind, bytes) }
                    if (source != null) place(id, source, savesInPlace(file) && withContext(Dispatchers.IO) { writable(source) })
                    persist(DocumentDraft(file, file.version))
                    select(kind, id)
                    show(section)
                    file
                }
            }
        } finally {
            busy(false)
        }
    }

    // MARK: - Saving

    /** Converts an opened file and asks for a destination. */
    /** [sheet]: the sheet a workbook's PDF prints (the one on screen), or null for every sheet. */
    fun saveAs(file: OpenedFile, to: String, dropPackageParts: Boolean = false, sheet: Int? = null, stem: String? = null,
               pdfOptions: PdfSaveOptions = PdfSaveOptions()) {
        viewModelScope.launch {
            busy(true)
            try {
                val converted = engine { convertedBytes(file, to, dropPackageParts, sheet) }
                val bytes = if (to == "pdf" && pdfOptions.any) engine { pdfOptions.apply(converted) } else converted
                if (bytes !== converted) {
                    // A smaller, cleaned or protected copy is a new file: the open one stays as it is.
                    output("${(stem ?: file.stem).replace(Regex("""[\\/:*?"<>|]"""), "_")}.pdf", bytes)
                    return@launch
                }
                // Save As in another editable format converts: the screen then refers to the saved file (never PDF).
                val reopen = file.kind == FileKind.DOCUMENT && reopensAfterSaveAs(file.extension, to)
                val outName = (stem ?: file.stem).replace(Regex("""[\\/:*?"<>|]"""), "_")
                output("$outName.$to", bytes, file.takeIf { to == it.extension || reopen }, reopen = reopen)
            } catch (e: Off42Exception.PackagePartsWouldBeLost) {
                _state.update { it.copy(question = ConversionQuestion(file.id, to, e.message ?: "")) }
            } catch (e: Off42Exception) {
                notify(e.message ?: e.toString(), error = true)
            } finally {
                busy(false)
            }
        }
    }


    /** Save As PDF options (mobile v3 PdfSaveAs, ShareOut): smaller file, hidden data removed, a password. */
    data class PdfSaveOptions(val compress: Boolean = false, val sanitize: Boolean = false, val password: String = "") {
        val any get() = compress || sanitize || password.isNotEmpty()

        /** Applies the options in order (the password last: protected PDFs are not compressed or cleaned). */
        fun apply(pdf: ByteArray): ByteArray {
            var bytes = pdf
            if (sanitize) bytes = cc.off42.mobile.pdfSanitize(bytes, cc.off42.mobile.PdfSanitizeOptions(true, true, true)).bytes
            if (compress) bytes = cc.off42.mobile.pdfCompress(bytes, cc.off42.mobile.PdfCompressionLevel.BALANCED).bytes
            if (password.isNotEmpty()) bytes = cc.off42.mobile.pdfEncrypt(bytes, password)
            return bytes
        }
    }

    /** [file] in format [to] as Save As writes it (on the engine thread); the file's own bytes when [to] is its format. */
    internal fun convertedBytes(file: OpenedFile, to: String, dropPackageParts: Boolean = false, sheet: Int? = null): ByteArray =
            if (file.extension == to) file.bytes else when (file.kind) {
                // Markdown/HTML and text files convert from their current text through the rich path.
                // PDF is the engine's paginated layout of the current (edited) text, written as a copy.
                FileKind.DOCUMENT -> if (to == "pdf") documentPdfFor(file, pictures(file.id))
                    else file.documentSource().let { (source, from) -> coreDocumentConvert(source, from, to, dropPackageParts) }
                // PDF of a workbook or deck: printed as XLS42/PPT42 print it, saved as a copy.
                FileKind.SPREADSHEET -> if (to == "pdf") spreadsheetPdf(file.bytes, file.extension, spreadsheetPdfOptions(sheet))
                    else spreadsheetConvert(file.bytes, file.extension, to)
                FileKind.PRESENTATION -> if (to == "pdf") presentationPdf(file.bytes, file.extension, "")
                    else presentationConvert(file.bytes, file.extension, to)
                FileKind.IMAGE -> if (file.extension.lowercase().replace("jpeg", "jpg") == to.lowercase().replace("jpeg", "jpg")) file.bytes
                    else cc.off42.mobile.imageOutput(file.bytes, "info", to)
                FileKind.PDF -> file.bytes
            }

    fun answer(question: ConversionQuestion, convert: Boolean) {
        _state.update { it.copy(question = null) }
        if (!convert) return
        _state.value.files.firstOrNull { it.id == question.fileId }?.let { saveAs(it, question.to, dropPackageParts = true) }
    }

    fun saveSheetValues(file: OpenedFile, sheet: Int, sheetName: String) {
        viewModelScope.launch {
            busy(true)
            try {
                output("${file.stem} - $sheetName.csv", engine { spreadsheetValuesCsv(file.bytes, file.extension, sheet.toUInt()) })
            } catch (e: Off42Exception) {
                notify(e.message ?: e.toString(), error = true)
            } finally {
                busy(false)
            }
        }
    }

    private val outputDirectory get() = File(app.noBackupFilesDir, "pending-exports")

    /** Finish staging the bytes before opening the picker. Only the ticket goes into saved instance state. */
    fun output(name: String, bytes: ByteArray, source: OpenedFile? = null, mime: String = mimeType(name.substringAfterLast('.')),
               reopen: Boolean = false) {
        if (staging || _state.value.pendingOutput != null) return
        staging = true
        val item = PendingOutput(UUID.randomUUID().toString(), name, mime,
            fileId = source?.id, version = source?.version, reopen = reopen && source != null)
        viewModelScope.launch {
            try {
                withContext(Dispatchers.IO) {
                    val directory = outputDirectory
                    directory.mkdirs()
                    val expiry = System.currentTimeMillis() - 7 * 24 * 60 * 60 * 1000L
                    directory.listFiles()?.filter { it.lastModified() < expiry }?.forEach { it.delete() }
                    val file = File(directory, item.id)
                    try {
                        file.outputStream().use { it.write(bytes) }
                    } catch (e: Exception) {
                        file.delete()
                        throw e
                    }
                }
                setPending(item)
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) { notify(app.getString(R.string.file_unwritable) + " " + e.localizedMessage, true) }
            finally { staging = false }
        }
    }

    private fun setPending(item: PendingOutput?) {
        savedState["output"] = item?.let {
            Bundle().apply {
                putString("id", it.id)
                putString("name", it.name)
                putString("mime", it.mimeType)
                putString("request", it.request)
                it.fileId?.let { id -> putLong("fileId", id) }
                putString("version", it.version)
                putBoolean("reopen", it.reopen)
            }
        }
        _state.update { it.copy(pendingOutput = item) }
    }

    /** Resumes with the staged bytes even when Android recreated the process while the picker was open. */
    fun writePending(uri: Uri?) {
        val pending = _state.value.pendingOutput ?: return
        if (writing) return
        writing = true
        val file = File(outputDirectory, pending.id)
        savedState["outputDestination"] = uri?.toString()
        var kept = false
        viewModelScope.launch {
            var retry: PendingOutput? = null
            try {
                if (uri != null) {
                    withContext(Dispatchers.IO) {
                        try {
                            app.contentResolver.takePersistableUriPermission(uri,
                                Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
                        } catch (_: SecurityException) {
                            try { app.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_WRITE_URI_PERMISSION) }
                            catch (_: SecurityException) { /* Some providers grant only temporary access. */ }
                        }
                        file.inputStream().use { input ->
                            app.contentResolver.openOutputStream(uri, "wt")?.use { out -> input.copyTo(out) }
                                ?: throw java.io.IOException(app.getString(R.string.file_unwritable))
                        }
                    }
                    restore.join()
                    cc.off42.office.ui.rememberLastSave(app, uri)
                    val savedName = if (pending.reopen) savedName(uri, pending.name) else pending.name
                    changes.withLock {
                        val state = _state.value
                        val source = state.files.find { it.id == pending.fileId }
                        if (source != null && pending.version != null) {
                            if (pending.reopen) {
                                // Unchanged since Save As: the screen now refers to the saved file in its new format.
                                if (source.version == pending.version) {
                                    reopenAs(source, savedName, withContext(Dispatchers.IO) { file.readBytes() })
                                    kept = retarget(source.id, uri)
                                }
                            } else {
                                // Saved in its own format: the screen now edits the saved file in place.
                                kept = retarget(source.id, uri)
                                persist(DocumentDraft(source, pending.version, state.previous[source.id], state.following[source.id]))
                            }
                        }
                    }
                    // A saved file this app edits goes to Recent (SCN42's scans, a copy saved elsewhere).
                    val savedKind = kindOf(extensionFor(savedName, pending.mimeType))
                    if (!kept && savedKind != null && productSections.any { savedKind.name in it.recentKinds() } &&
                        app.contentResolver.persistedUriPermissions.any { it.uri == uri && it.isReadPermission }) {
                        kept = true
                        val entry = RecentFile(uri.toString(), savedName, savedKind.name, locationFor(uri), System.currentTimeMillis())
                        storeRecents { recentAdd(it, entry) }
                    }
                    notify(app.getString(R.string.saved, savedName))
                }
                withContext(Dispatchers.IO) { file.delete() }
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) {
                notify(app.getString(R.string.file_unwritable) + " " + e.localizedMessage, true)
                if (file.exists()) retry = pending.copy(request = UUID.randomUUID().toString())
            } finally {
                try {
                    if (uri != null && !kept) withContext(NonCancellable + Dispatchers.IO) { release(uri) }
                } finally {
                    writing = false
                }
            }
            // Observers can immediately start or cancel another export once the state
            // changes. All cleanup and the writer guard must be finished first.
            savedState.remove<String>("outputDestination")
            setPending(retry)
        }
    }

    /** The name the provider gave the saved file when it kept the chosen format's extension, else the suggested name. */
    private suspend fun savedName(uri: Uri, suggested: String): String {
        val name = try { displayName(uri) } catch (e: CancellationException) { throw e } catch (_: Exception) { suggested }
        return name.takeIf { canonicalFormat(it.substringAfterLast('.', "")) == canonicalFormat(suggested.substringAfterLast('.', "")) }
            ?: suggested
    }

    /** After Save As the open file [id] is the saved one at [uri]; returns whether its grant is kept. */
    private suspend fun retarget(id: Long, uri: Uri): Boolean {
        val file = _state.value.files.firstOrNull { it.id == id } ?: return false
        val writable = withContext(Dispatchers.IO) { writable(uri) }
        place(id, uri, writable && savesInPlace(file))
        remember(file)
        return true
    }

    /** Replaces the open file [source] with the converted bytes it was saved as (a new file: saved, no Undo history). */
    private suspend fun reopenAs(source: OpenedFile, name: String, bytes: ByteArray) {
        val extension = name.substringAfterLast('.', "").lowercase()
        val reopened = engine { load(source.id, name, extension, FileKind.DOCUMENT, bytes) }
        markupSessions.remove(source.id)?.second?.close()
        olderUndo.remove(source.id)
        olderRedo.remove(source.id)
        persist(DocumentDraft(reopened, reopened.version))
        _state.update { it.copy(editingId = it.editingId.takeUnless { id -> id == source.id }) }
    }

    private fun busy(value: Boolean) = _state.update { it.copy(busy = value) }
}
