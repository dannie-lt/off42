package cc.off42.office.comm

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import cc.off42.mobile.NoteExportFormat
import cc.off42.mobile.NoteFilter
import cc.off42.mobile.NoteInfo
import cc.off42.mobile.NoteKind
import cc.off42.mobile.NoteLabels
import cc.off42.mobile.NoteNew
import cc.off42.mobile.NoteSortOrder
import cc.off42.mobile.NoteTask
import cc.off42.mobile.NoteTint
import cc.off42.mobile.NoteTrashed
import cc.off42.mobile.NoteWall
import cc.off42.mobile.NoteWelcomeTexts
import cc.off42.office.R
import cc.off42.office.ui.KitAppBar
import cc.off42.office.ui.KitChip
import cc.off42.office.ui.KitChipRow
import cc.off42.office.ui.KitFab
import cc.off42.office.ui.KitField
import cc.off42.office.ui.KitIconButton
import cc.off42.office.ui.KitLabel
import cc.off42.office.ui.KitMenu
import cc.off42.office.ui.KitMenuDivider
import cc.off42.office.ui.KitMenuItem
import cc.off42.office.ui.KitSearchBar
import cc.off42.office.ui.KitSheet
import cc.off42.office.ui.KitSheetRow
import cc.off42.office.ui.SuiteIcons
import cc.off42.office.ui.rememberShare
import cc.off42.office.ui.theme.LocalKit
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The card colours of NOT42 (the same hues as the Mac and iPhone apps). */
fun tintColor(tint: NoteTint, dark: Boolean): Color = when (tint) {
    NoteTint.PLAIN -> Color.Transparent
    NoteTint.AMBER -> if (dark) Color(0xFF4A3A12) else Color(0xFFFFF1C2)
    NoteTint.MINT -> if (dark) Color(0xFF173F2F) else Color(0xFFD7F5E6)
    NoteTint.SKY -> if (dark) Color(0xFF16344F) else Color(0xFFD9ECFF)
    NoteTint.LAVENDER -> if (dark) Color(0xFF332A4F) else Color(0xFFE8E0FF)
    NoteTint.ROSE -> if (dark) Color(0xFF4A2030) else Color(0xFFFFDDE6)
}

/** One-time setup of the notes folder: the engine's labels in the user's language and the welcome wall. */
private fun prepareNotes(context: android.content.Context) {
    val notes = Comm.notes
    notes.setLabels(NoteLabels(context.getString(R.string.not_my_wall), context.getString(R.string.not_see),
        context.getString(R.string.not_new_note), context.getString(R.string.not_new_group),
        context.getString(R.string.not_first_task), context.getString(R.string.not_second_task)))
    val prefs = context.getSharedPreferences("not42", android.content.Context.MODE_PRIVATE)
    if (!prefs.getBoolean("welcomed", false)) {
        val tryBody = listOf("- [x] " + context.getString(R.string.not_try_open), "- [ ] " + context.getString(R.string.not_try_edit),
            "- [ ] " + context.getString(R.string.not_try_pinch), "- [ ] " + context.getString(R.string.not_try_group) + " #off42").joinToString("\n")
        if (notes.count() == 0UL) notes.seedWelcome(NoteWelcomeTexts(context.getString(R.string.not_getting_started),
            context.getString(R.string.not_try), tryBody, context.getString(R.string.not_ideas),
            context.getString(R.string.not_ideas_body) + " #ideas", context.getString(R.string.not_calls_body) + " #off42"))
        prefs.edit().putBoolean("welcomed", true).apply()
    }
}

/**
 * NOT42: walls of Markdown notes in a folder of the app (notes42-core). The list of a wall with tags and search; the
 * editor keeps the Markdown, its tasks can be ticked, wiki links [[…]] open the note they name and backlinks are shown.
 */
@Composable
fun NotesScreen() {
    val context = LocalContext.current
    val resources = androidx.compose.ui.platform.LocalResources.current
    val toast = LocalCommToast.current
    val wide = LocalCommWide.current
    val scope = rememberCoroutineScope()
    val openMenu = LocalCommMenu.current
    var version by remember { mutableIntStateOf(0) }
    var walls by remember { mutableStateOf<List<NoteWall>>(emptyList()) }
    var wallId by rememberSaveable { mutableStateOf("") }
    var tag by rememberSaveable { mutableStateOf("") }
    var query by rememberSaveable { mutableStateOf("") }
    var searching by rememberSaveable { mutableStateOf(false) }
    var notes by remember { mutableStateOf<List<NoteInfo>>(emptyList()) }
    var tags by remember { mutableStateOf<List<String>>(emptyList()) }
    var open by rememberSaveable { mutableStateOf<String?>(null) }
    var menu by remember { mutableStateOf(false) }
    var wallsSheet by remember { mutableStateOf(false) }
    var trashSheet by remember { mutableStateOf(false) }
    var exportBytes by remember { mutableStateOf<ByteArray?>(null) }
    fun reload() { version++ }

    LaunchedEffect(Unit) {
        runCatching { io { prepareNotes(context) } }.onFailure { toast(it.commText(context)) }
        reload()
    }
    LaunchedEffect(CommIntents.noteText, CommIntents.noteFile) {
        CommIntents.noteText?.let { text ->
            CommIntents.noteText = null
            runCatching {
                val wall = wallId.ifEmpty { io { Comm.notes.defaultWallId() } }
                val title = text.lineSequence().firstOrNull { it.isNotBlank() }?.take(60) ?: resources.getString(R.string.not_new_note)
                open = io { Comm.notes.createNote(NoteNew(title, text, NoteKind.NOTE, NoteTint.PLAIN, "", wall, null)) }.fileName
            }.onFailure { toast(it.commText(context)) }
            reload()
        }
        CommIntents.noteFile?.let { uri ->
            CommIntents.noteFile = null
            runCatching {
                val (name, bytes) = io { readUri(context, uri) }
                val report = io { Comm.notes.importFile(name, bytes, null, wallId.ifEmpty { Comm.notes.defaultWallId() }) }
                report.created.firstOrNull()?.let { open = it }
            }.onFailure { toast(it.commText(context)) }
            reload()
        }
    }
    LaunchedEffect(version, wallId, tag, query) {
        runCatching {
            walls = io { Comm.notes.walls() }
            if (wallId.isEmpty() || walls.none { it.id == wallId }) wallId = io { Comm.notes.defaultWallId() }
            tags = io { Comm.notes.tags() }
            notes = io { Comm.notes.list(NoteFilter(wallId, tag, null, query, NoteSortOrder.MODIFIED_NEWEST, true)) }
        }.onFailure { toast(it.commText(context)) }
    }
    val pickers = rememberPickers(onOpen = { uris ->
        scope.launch {
            var notesIn = 0L
            var filesIn = 0L
            for (uri in uris) runCatching {
                val (name, bytes) = io { readUri(context, uri) }
                val r = io { Comm.notes.importFile(name, bytes, null, wallId) }
                notesIn += r.notes; filesIn += r.files
            }.onFailure { toast(it.commText(context)) }
            toast(if (notesIn + filesIn == 0L) resources.getString(R.string.not_import_nothing)
                else resources.getString(R.string.not_import_done, notesIn, filesIn))
            reload()
        }
    }, bytesForCreate = { exportBytes })

    val current = open
    if (current != null && !wide) {
        NoteEditor(current, onClose = { open = null; reload() }, onOpen = { open = it }, onChanged = { reload() })
        return
    }
    Row(Modifier.fillMaxSize()) {
        Column(Modifier.then(if (wide) Modifier.width(380.dp) else Modifier.weight(1f)).fillMaxHeight()) {
            if (searching) {
                KitSearchBar(query, { query = it }, stringResource(R.string.not_search), onBack = { searching = false; query = "" }, fieldTag = "notes-search")
            } else {
                KitAppBar(walls.find { it.id == wallId }?.title ?: stringResource(R.string.comm_notes), null,
                    navIcon = commNavIcon(), navLabel = stringResource(R.string.menu), navTag = "comm-menu", onNav = { openMenu?.invoke() }, titleTag = "notes-title") {
                    KitIconButton("search", stringResource(R.string.not_search), "notes-search-open", { searching = true })
                    KitIconButton("layers", stringResource(R.string.not_walls), "notes-walls", { wallsSheet = true })
                    Box {
                        KitIconButton("more", stringResource(R.string.more_options), "notes-more", { menu = true })
                        KitMenu(menu, { menu = false }) {
                            KitMenuItem("download", stringResource(R.string.not_import), "notes-import") {
                                menu = false; pickers.openMany(arrayOf("text/markdown", "text/x-markdown", "text/plain", "application/zip", "*/*"))
                            }
                            KitMenuItem("upload", stringResource(R.string.not_export_wall), "notes-export") {
                                menu = false
                                val title = walls.find { it.id == wallId }?.title ?: "Notes"
                                exportBytes = runCatching { Comm.notes.exportArchive(wallId, title) }.getOrNull()
                                pickers.create("$title.zip", "application/zip")
                            }
                            KitMenuDivider()
                            KitMenuItem("trash", stringResource(R.string.eml_trash), "notes-trash") { menu = false; trashSheet = true }
                        }
                    }
                }
            }
            if (tags.isNotEmpty()) KitChipRow {
                KitChip(stringResource(R.string.not_all_notes), tag.isEmpty(), "notes-tag-all") { tag = "" }
                tags.forEach { t -> KitChip("#$t", tag == t, "notes-tag-$t") { tag = if (tag == t) "" else t } }
            }
            Box(Modifier.weight(1f)) {
                if (notes.isEmpty()) CommEmpty("notes", stringResource(if (query.isNotBlank()) R.string.not_no_results else R.string.not_no_notes), tag = "notes-empty")
                else LazyColumn(Modifier.fillMaxSize().testTag("notes-list"), contentPadding = cc.off42.office.ui.KitFabClearance) {
                    items(notes, key = { it.fileName }) { n -> NoteRow(n, selected = n.fileName == open) { open = n.fileName } }
                }
                KitFab("plus", stringResource(R.string.not_new_note), "notes-new", {
                    scope.launch {
                        runCatching {
                            open = io { Comm.notes.createNote(NoteNew(resources.getString(R.string.not_new_note), "", NoteKind.NOTE, NoteTint.PLAIN, "", wallId, null)) }.fileName
                        }.onFailure { toast(it.commText(context)) }
                        reload()
                    }
                }, Modifier.align(Alignment.BottomEnd).padding(16.dp))
            }
        }
        if (wide) {
            VerticalDivider(color = LocalKit.current.line)
            Box(Modifier.weight(1f).fillMaxHeight()) {
                if (current != null) NoteEditor(current, onClose = { open = null; reload() }, onOpen = { open = it }, onChanged = { reload() })
                else CommEmpty("notes", stringResource(R.string.not_no_notes_touch))
            }
        }
    }
    if (wallsSheet) WallsSheet(walls, wallId, onDismiss = { wallsSheet = false }, onSelect = { wallId = it; wallsSheet = false }, onChanged = { reload() })
    if (trashSheet) TrashSheet(onDismiss = { trashSheet = false }, onChanged = { reload() })
}

@Composable
private fun NoteRow(n: NoteInfo, selected: Boolean, onClick: () -> Unit) {
    val context = LocalContext.current
    val kit = LocalKit.current
    val dark = kit.bg.red < 0.5f
    CommRow(n.title.ifEmpty { n.fileName }, "note-${n.fileName}", detail = n.excerpt,
        meta = shortTime(context, n.modifiedMs / 1000), selected = selected,
        subtitle = listOfNotNull(
            if (n.openTasks + n.doneTasks > 0) stringResource(R.string.not_n_of_n_done, n.doneTasks, n.openTasks + n.doneTasks) else null,
            n.tags.joinToString(" ") { "#$it" }.ifEmpty { null }).joinToString(" · ").ifEmpty { null },
        leading = {
            Box(Modifier.size(40.dp).clip(RoundedCornerShape(8.dp)).background(if (n.tint == NoteTint.PLAIN) kit.surf else tintColor(n.tint, dark)),
                contentAlignment = Alignment.Center) {
                Icon(SuiteIcons.named(when (n.kind) { NoteKind.CHECKLIST -> "check"; NoteKind.LINK -> "link"; NoteKind.FILE -> "attach"; else -> "notes" }),
                    null, Modifier.size(20.dp), tint = kit.sub)
            }
        },
        trailing = { if (n.pinned) Icon(SuiteIcons.named("pin"), stringResource(R.string.not_pin), Modifier.size(16.dp), tint = kit.accentText) },
        onClick = onClick)
}

/** The editor: title, tint, the Markdown text (saved as you type), its tasks, links and backlinks. */
@Composable
private fun NoteEditor(name: String, onClose: () -> Unit, onOpen: (String) -> Unit, onChanged: () -> Unit) {
    val context = LocalContext.current
    val toast = LocalCommToast.current
    val kit = LocalKit.current
    val scope = rememberCoroutineScope()
    val share = rememberShare()
    var info by remember(name) { mutableStateOf<NoteInfo?>(null) }
    var title by remember(name) { mutableStateOf("") }
    var text by remember(name) { mutableStateOf<String?>(null) }
    var saved by remember(name) { mutableStateOf("") }
    var tasks by remember(name) { mutableStateOf<List<NoteTask>>(emptyList()) }
    var backlinks by remember(name) { mutableStateOf<List<NoteInfo>>(emptyList()) }
    var menu by remember { mutableStateOf(false) }
    var version by remember { mutableIntStateOf(0) }
    LaunchedEffect(name, version) {
        runCatching {
            info = io { Comm.notes.note(name) }
            val body = io { Comm.notes.read(name) }
            if (text == null || version > 0) { text = body; saved = body }
            title = info?.title.orEmpty()
            tasks = io { Comm.notes.tasks(name) }
            backlinks = io { Comm.notes.backlinks(name) }
        }.onFailure { toast(it.commText(context)); onClose() }
    }
    suspend fun saveNow() {
        val t = text ?: return
        if (t != saved) {
            runCatching { io { Comm.notes.write(name, t) } }.onSuccess { saved = t; tasks = io { Comm.notes.tasks(name) } }
                .onFailure { toast(it.commText(context)) }
        }
    }
    LaunchedEffect(text) { delay(800); saveNow() }
    DisposableEffect(name) {
        onDispose {
            val t = text
            if (t != null && t != saved) runCatching { Comm.notes.write(name, t) }
        }
    }
    BackHandler { scope.launch { saveNow(); onClose() } }
    val note = info
    Column(Modifier.fillMaxSize().imePadding().background(if (note == null || note.tint == NoteTint.PLAIN) kit.bg else tintColor(note.tint, kit.bg.red < 0.5f))) {
        KitAppBar(title.ifEmpty { stringResource(R.string.not_new_note) }, navIcon = if (LocalCommWide.current) null else "back", navLabel = stringResource(R.string.back),
            navTag = "note-back", onNav = { scope.launch { saveNow(); onClose() } }, titleTag = "note-title") {
            KitIconButton("pin", stringResource(if (note?.pinned == true) R.string.not_unpin else R.string.not_pin), "note-pin", {
                scope.launch { io { Comm.notes.togglePin(name) }; version++; onChanged() }
            }, tint = if (note?.pinned == true) kit.accentText else androidx.compose.ui.graphics.Color.Unspecified)
            Box {
                KitIconButton("more", stringResource(R.string.more_options), "note-more", { menu = true })
                KitMenu(menu, { menu = false }) {
                    KitMenuItem("check", stringResource(R.string.not_add_task), "note-add-task") {
                        menu = false
                        scope.launch { saveNow(); io { Comm.notes.appendTask(name, "") }; version++; onChanged() }
                    }
                    KitMenuItem("share", stringResource(R.string.not_share), "note-share") {
                        menu = false
                        scope.launch {
                            saveNow()
                            runCatching {
                                val bytes = io { Comm.notes.exportNote(name, NoteExportFormat.MARKDOWN) }
                                share(io { Comm.notes.exportFileName(name, NoteExportFormat.MARKDOWN) }, "text/markdown", bytes)
                            }.onFailure { toast(it.commText(context)) }
                        }
                    }
                    KitMenuDivider()
                    KitMenuItem("trash", stringResource(R.string.not_delete_note), "note-delete", danger = true) {
                        menu = false
                        scope.launch {
                            runCatching { io { Comm.notes.deleteNote(name) } }.onFailure { toast(it.commText(context)) }
                            text = null
                            onChanged(); onClose()
                        }
                    }
                }
            }
        }
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            BasicTextField(title, { title = it }, singleLine = true,
                textStyle = TextStyle(color = kit.text, fontSize = 22.sp, fontWeight = FontWeight.SemiBold), cursorBrush = SolidColor(kit.accent),
                modifier = Modifier.fillMaxWidth().testTag("note-title-field").onFocusLost {
                    if (title.isNotBlank() && title != note?.title) scope.launch {
                        runCatching { io { Comm.notes.setTitle(name, title) } }.onFailure { toast(it.commText(context)) }
                        onChanged()
                    }
                })
            KitChipRow {
                NoteTint.entries.forEach { t ->
                    KitChip(tintName(t), note?.tint == t, "note-tint-${t.name.lowercase()}") {
                        scope.launch { io { Comm.notes.setTint(name, t) }; version++; onChanged() }
                    }
                }
            }
            if (tasks.isNotEmpty()) {
                KitLabel(stringResource(R.string.not_n_of_n_done, tasks.count { it.checked }.toLong(), tasks.size.toLong()))
                tasks.forEach { task ->
                    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(start = (task.indent * 16).toInt().dp)) {
                        Checkbox(task.checked, {
                            scope.launch {
                                saveNow()
                                runCatching { io { Comm.notes.toggleTask(name, task.index) } }.onFailure { toast(it.commText(context)) }
                                version++; onChanged()
                            }
                        }, modifier = Modifier.testTag("note-task-${task.index}"), colors = CheckboxDefaults.colors(checkedColor = kit.accent))
                        Text(task.text.ifEmpty { "…" }, color = if (task.checked) kit.sub else kit.text, fontSize = 15.sp)
                    }
                }
            }
            Box(Modifier.fillMaxWidth().heightIn(min = 240.dp)) {
                val t = text.orEmpty()
                if (t.isEmpty()) Text(stringResource(R.string.not_body_text), color = kit.dim, fontSize = 16.sp)
                BasicTextField(t, { text = it }, textStyle = TextStyle(color = kit.text, fontSize = 16.sp, lineHeight = 24.sp),
                    cursorBrush = SolidColor(kit.accent), modifier = Modifier.fillMaxWidth().testTag("note-body"))
            }
            val links = note?.links.orEmpty()
            if (links.isNotEmpty()) {
                KitLabel(stringResource(R.string.comm_note_links))
                links.forEach { target ->
                    KitSheetRow("link", target, "note-link-$target") {
                        scope.launch {
                            saveNow()
                            val resolved = io { Comm.notes.resolveLink(target) }
                            if (resolved != null) onOpen(resolved) else {
                                val created = io { Comm.notes.createNote(NoteNew(target, "", NoteKind.NOTE, NoteTint.PLAIN, "", Comm.notes.wallOf(name), null)) }
                                onChanged(); onOpen(created.fileName)
                            }
                        }
                    }
                }
            }
            if (note?.linkUrl?.isNotEmpty() == true) KitSheetRow("globe", note.linkUrl, "note-url") { openUrl(context, note.linkUrl) }
            if (backlinks.isNotEmpty()) {
                KitLabel(stringResource(R.string.comm_note_backlinks))
                backlinks.forEach { b -> KitSheetRow("link", b.title, "note-backlink-${b.fileName}") { scope.launch { saveNow(); onOpen(b.fileName) } } }
            }
        }
    }
}

private fun Modifier.onFocusLost(block: () -> Unit): Modifier {
    var focused = false
    return onFocusChanged { if (focused && !it.isFocused) block(); focused = it.isFocused }
}

@Composable
private fun tintName(t: NoteTint): String = when (t) {
    NoteTint.PLAIN -> stringResource(R.string.not_tint_none)
    NoteTint.AMBER -> stringResource(R.string.not_tint_yellow)
    NoteTint.MINT -> stringResource(R.string.not_tint_green)
    NoteTint.SKY -> stringResource(R.string.not_tint_blue)
    NoteTint.LAVENDER -> stringResource(R.string.not_tint_purple)
    NoteTint.ROSE -> stringResource(R.string.not_tint_pink)
}

/** Walls: choose, add, rename, delete (a deleted wall's notes move to the first wall). */
@Composable
private fun WallsSheet(walls: List<NoteWall>, current: String, onDismiss: () -> Unit, onSelect: (String) -> Unit, onChanged: () -> Unit) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val toast = LocalCommToast.current
    var name by remember { mutableStateOf("") }
    var renaming by remember { mutableStateOf<NoteWall?>(null) }
    KitSheet(stringResource(R.string.not_walls), "walls-sheet", onDismiss) {
        walls.forEach { w ->
            KitSheetRow(if (w.id == current) "check" else "layers", w.title, "wall-${w.title}", trailing = {
                Row {
                    KitIconButton("pen", stringResource(R.string.not_rename), "wall-rename-${w.title}", { renaming = w; name = w.title })
                    if (walls.size > 1) KitIconButton("trash", stringResource(R.string.not_delete_wall), "wall-delete-${w.title}", {
                        scope.launch { runCatching { io { Comm.notes.deleteWall(w.id) } }.onFailure { toast(it.commText(context)) }; onChanged() }
                    })
                }
            }) { onSelect(w.id) }
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Box(Modifier.weight(1f)) { KitField(name, { name = it }, "wall-name", stringResource(if (renaming != null) R.string.not_rename else R.string.not_new_wall)) }
            KitIconButton(if (renaming != null) "check" else "plus", stringResource(R.string.not_new_wall), "wall-add", {
                val title = name.trim()
                if (title.isNotEmpty()) scope.launch {
                    runCatching {
                        val r = renaming
                        if (r != null) io { Comm.notes.renameWall(r.id, title) } else onSelect(io { Comm.notes.createWall(title) }.id)
                    }.onFailure { toast(it.commText(context)) }
                    name = ""; renaming = null
                    onChanged()
                }
            })
        }
    }
}

@Composable
private fun TrashSheet(onDismiss: () -> Unit, onChanged: () -> Unit) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val toast = LocalCommToast.current
    var items by remember { mutableStateOf<List<NoteTrashed>>(emptyList()) }
    var version by remember { mutableIntStateOf(0) }
    LaunchedEffect(version) { items = runCatching { io { Comm.notes.trash() } }.getOrDefault(emptyList()) }
    KitSheet(stringResource(R.string.eml_trash), "trash-sheet", onDismiss) {
        if (items.isEmpty()) Text(stringResource(R.string.comm_note_trash_empty), color = LocalKit.current.sub)
        items.forEach { t ->
            KitSheetRow("history", t.title.ifEmpty { t.originalName }, "trash-${t.originalName}", subtitle = stringResource(R.string.comm_note_restore)) {
                scope.launch { runCatching { io { Comm.notes.restoreNote(t.trashName) } }.onFailure { toast(it.commText(context)) }; version++; onChanged() }
            }
        }
        if (items.isNotEmpty()) KitSheetRow("trash", stringResource(R.string.comm_note_empty_trash), "trash-empty", danger = true) {
            scope.launch { io { Comm.notes.emptyTrash() }; version++ }
        }
    }
}
