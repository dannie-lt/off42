package cc.off42.office.ui

import androidx.compose.ui.res.painterResource

import androidx.compose.foundation.layout.ColumnScope
import cc.off42.office.ARCHIVE_KIND
import androidx.activity.result.contract.ActivityResultContracts
import cc.off42.office.ui.theme.LocalKit
import androidx.compose.foundation.layout.Spacer
import androidx.compose.ui.unit.sp
import androidx.compose.material3.NavigationDrawerItemDefaults
import androidx.compose.ui.text.TextStyle
import androidx.compose.foundation.shape.CircleShape
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import androidx.activity.compose.rememberLauncherForActivityResult
import android.graphics.BitmapFactory
import androidx.activity.compose.BackHandler
import androidx.compose.ui.semantics.selected
import java.io.File
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.NavigationDrawerItem
import androidx.compose.material3.RadioButton
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.produceState
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import cc.off42.office.STORAGE_AUTHORITY
import cc.off42.office.Template
import cc.off42.office.productSections
import cc.off42.office.ui.theme.LocalMobile
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import androidx.activity.result.contract.ActivityResultContract
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLocale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import cc.off42.mobile.FileKind
import cc.off42.office.DOWNLOADS_AUTHORITY
import cc.off42.office.DRIVE_AUTHORITY
import cc.off42.office.Off42ViewModel
import cc.off42.office.R
import cc.off42.office.RecentFile
import cc.off42.office.Section
import cc.off42.office.UiState
import cc.off42.office.fileKind
import cc.off42.office.recentKinds
import cc.off42.office.recentSearch
import java.text.DateFormat
import java.util.Calendar

/** ACTION_OPEN_DOCUMENT that starts in a given place (Google Drive, Downloads) when the picker honours it. */
class OpenDocumentAt : ActivityResultContract<Pair<Array<String>, Uri?>, Uri?>() {
    override fun createIntent(context: Context, input: Pair<Array<String>, Uri?>) = Intent(Intent.ACTION_OPEN_DOCUMENT)
        .addCategory(Intent.CATEGORY_OPENABLE)
        .setType("*/*")
        .putExtra(Intent.EXTRA_MIME_TYPES, input.first)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION or
            Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
        .apply { input.second?.let { putExtra(DocumentsContract.EXTRA_INITIAL_URI, it) } }

    override fun parseResult(resultCode: Int, intent: Intent?): Uri? = intent?.data
}

/** The product code shown above the caption ("DOC42" over "Documents"). */
val Section.code: String
    get() = when (this) {
        Section.DOCUMENTS -> "DOC42"
        Section.SPREADSHEETS -> "XLS42"
        Section.PRESENTATIONS -> "PPT42"
        Section.PDF -> "PDF42"
        Section.IMAGES -> "IMG42"
        Section.SCANS -> "SCN42"
        Section.LABELS -> "LBL42"
    }

/** The caption under the code (the same captions as the Mac start window). */
val Section.caption: Int
    get() = when (this) {
        Section.SCANS -> R.string.caption_scanner
        Section.LABELS -> R.string.nav_labels
        else -> title
    }

/** The app's heading on the home screen: its icon and caption, and the product code at the end ("DOC42"). */
@Composable
fun ProductTitle(section: Section, menu: @Composable () -> Unit = {}) {
    Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        ProductIcon(section, Modifier.size(28.dp))
        Text(stringResource(section.caption), Modifier.weight(1f).padding(start = 10.dp).testTag("product-title"),
            style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(section.code, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
            fontWeight = FontWeight.Medium)
        menu()
    }
}

/** Whether a document provider (Google Drive) is installed. */
private fun hasProvider(context: Context, authority: String): Boolean =
    try { context.packageManager.resolveContentProvider(authority, 0) != null } catch (_: Exception) { false }

/** How the home screen lists recent files: cards with thumbnails, or rows. */
private const val HOME_GRID = "grid"
private const val HOME_LIST = "list"

/** Type groups for the home filter chips: a label and the extensions it covers. */
private data class TypeFilter(val id: String, val label: Int?, val text: String?, val extensions: Set<String>)

private val SOURCE_EXTENSIONS = setOf("txt", "log", "csv", "tsv", "json", "xml", "yaml", "yml", "toml", "ini", "kt", "java", "swift", "rs",
    "py", "js", "ts", "c", "h", "cpp", "go", "rb", "sh", "sql", "css")

private fun typeFilters(section: Section): List<TypeFilter> = when (section) {
    Section.DOCUMENTS -> listOf(TypeFilter("word", null, "Word", setOf("docx", "doc", "dotx", "odt", "rtf", "epub")),
        TypeFilter("markdown", null, "Markdown", setOf("md", "markdown")), TypeFilter("html", null, "HTML", setOf("html", "htm")),
        TypeFilter("text", R.string.filter_text, null, SOURCE_EXTENSIONS))
    Section.SPREADSHEETS -> listOf(TypeFilter("excel", null, "Excel", setOf("xlsx", "xls", "xlsm")), TypeFilter("ods", null, "ODS", setOf("ods")),
        TypeFilter("csv", null, "CSV", setOf("csv", "tsv")))
    Section.PRESENTATIONS -> listOf(TypeFilter("pptx", null, "PowerPoint", setOf("pptx", "ppt")), TypeFilter("odp", null, "ODP", setOf("odp")))
    Section.IMAGES -> listOf(TypeFilter("jpeg", null, "JPEG", setOf("jpg", "jpeg")), TypeFilter("png", null, "PNG", setOf("png")),
        TypeFilter("heic", null, "HEIC", setOf("heic", "heif")))
    else -> emptyList()
}

/**
 * The home screen of every app (mobile v3, approved 2026-12-09; canvas Main, FilesDrawer, FilesFolder, FilesSearch,
 * FilesActions, FilesSelect): the search pill with the drawer button and the grid/list switch, filter chips by
 * type, "Create" (Blank first, the engine-drawn templates, "All templates"), Recent with real thumbnails and type
 * badges, and the extended FAB "Create". A long press selects (tinted selection bar + bottom action bar); ⋮ opens
 * the file's sheet. "On this device" shows the app's folders with a breadcrumb, sort and type chips.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun DocumentBrowser(
    viewModel: Off42ViewModel,
    state: UiState,
    section: Section,
    onNew: (() -> Unit)?,
    newLabel: Int = R.string.create,
    newTag: String = "new-file",
    onTemplates: (() -> Unit)?,
    onOpenRecent: (RecentFile) -> Unit = viewModel::openRecent,
    emptyText: Int = R.string.recent_empty,
    newIcon: String = "plus",
    templates: List<Template> = emptyList(),
    onTemplate: (Template) -> Unit = {},
) {
    val context = LocalContext.current
    val unreadable = stringResource(R.string.file_unreadable)
    val kit = LocalKit.current
    val kinds = section.recentKinds()
    // IMG42 also opens videos (its player); the scanner and other apps keep their own types.
    val types = (section.fileKind()?.let(::pickerTypes) ?: pickerTypes(if (section == Section.LABELS) FileKind.PDF else FileKind.IMAGE))
        .let { if (section == Section.IMAGES) it + "video/*" else it }
    val picker = rememberLauncherForActivityResult(OpenDocumentAt()) { uri -> if (uri != null) viewModel.open(uri) }
    var query by rememberSaveable { mutableStateOf("") }
    var showAbout by rememberSaveable { mutableStateOf(false) }
    var showSettings by rememberSaveable { mutableStateOf(false) }
    var layout by rememberSaveable { mutableStateOf(HOME_GRID) }
    var byName by rememberSaveable { mutableStateOf(false) }
    var filter by rememberSaveable(section) { mutableStateOf("") }
    if (showAbout) AboutDialog { showAbout = false }
    if (showSettings) { SettingsScreen(viewModel) { showSettings = false }; return }
    // "recent", "starred" or "files" (the app's own folders, "On this device"); the folder is relative to the app's documents.
    var place by rememberSaveable { mutableStateOf("recent") }
    var folderPath by rememberSaveable { mutableStateOf("") }
    val folder = remember(folderPath) { File(viewModel.filesRoot, folderPath) }
    LaunchedEffect(place, folder) { viewModel.createFolder = if (place == "files") folder else viewModel.filesRoot }
    var selected by rememberSaveable { mutableStateOf(listOf<String>()) }
    var action by remember { mutableStateOf<FileAction?>(null) }
    var sheetFor by remember { mutableStateOf<RecentFile?>(null) }
    action?.let { FileActionDialog(viewModel, it) { action = null; selected = emptyList() } }
    val share = rememberShareEntries(viewModel)
    // A folder granted through the system folder picker: its tree address and the document ids walked into.
    var tree by rememberSaveable { mutableStateOf<String?>(null) }
    var treePath by rememberSaveable { mutableStateOf(listOf<String>()) }
    var treeTitle by rememberSaveable { mutableStateOf("") }
    val addFolder = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri -> if (uri != null) viewModel.addFolder(uri) }
    val listing by produceState<Pair<List<File>, List<RecentFile>>>(emptyList<File>() to emptyList(), place, folder, tree, treePath, viewModel.filesVersion, state.recents) {
        if (place == "files" && tree == null) value = viewModel.listFolder(folder)
    }
    val treeListing by produceState<Pair<List<Pair<String, String>>, List<RecentFile>>>(emptyList<Pair<String, String>>() to emptyList(), place, tree, treePath, viewModel.filesVersion) {
        val root = tree
        value = if (place == "files" && root != null) viewModel.listTree(android.net.Uri.parse(root), treePath.lastOrNull()) else emptyList<Pair<String, String>>() to emptyList()
        if (root != null) treeTitle = viewModel.treeName(android.net.Uri.parse(root), treePath.lastOrNull())
    }
    val granted by produceState(emptyList<Pair<android.net.Uri, String>>(), place, viewModel.filesVersion) {
        value = if (place == "files") viewModel.grantedFolders().map { it to viewModel.treeName(it) } else emptyList()
    }
    fun folderUp() {
        when {
            tree != null && treePath.isNotEmpty() -> treePath = treePath.dropLast(1)
            tree != null -> tree = null
            folderPath.isNotEmpty() -> folderPath = File(folderPath).parent.orEmpty()
            else -> place = "recent"
        }
    }
    BackHandler(enabled = selected.isNotEmpty() || place != "recent" || query.isNotEmpty()) {
        when {
            selected.isNotEmpty() -> selected = emptyList()
            query.isNotEmpty() -> query = ""
            place == "files" -> folderUp()
            else -> place = "recent"
        }
    }
    val drive = remember { hasProvider(context, DRIVE_AUTHORITY) }
    val drawer = rememberDrawerState(DrawerValue.Closed)
    val scope = rememberCoroutineScope()
    fun closeDrawer(then: () -> Unit) { scope.launch { drawer.close() }; then() }
    val filters = typeFilters(section)
    val chosenFilter = filters.firstOrNull { it.id == filter }

    // Expanded width (mobile v3 TabHome): the drawer stays open beside the files; phones open it from the menu button.
    val wide = LocalWideLayout.current
    val drawerContent: @Composable () -> Unit = {
        HomeDrawer(section, place, state.recents.count { it.pinned && it.kind in kinds }, drive,
            onPlace = { closeDrawer { place = it; folderPath = ""; tree = null; treePath = emptyList(); selected = emptyList() } },
            onDownloads = { closeDrawer { picker.launch(types to DocumentsContract.buildDocumentUri(DOWNLOADS_AUTHORITY, "downloads")) } },
            onDrive = { closeDrawer { picker.launch(types to DocumentsContract.buildRootUri(DRIVE_AUTHORITY, "root")) } },
            onOther = { closeDrawer { picker.launch(types to null) } },
            onSection = { closeDrawer { viewModel.show(it) } },
            onSettings = { closeDrawer { showSettings = true } },
            onAbout = { closeDrawer { showAbout = true } }, permanent = wide)
    }
    HomeFrame(wide, drawer, drawerContent) {
        val files = place == "files"
        val source = when (place) {
            "files" -> (if (tree != null) treeListing.second else listing.second).sortedByDescending { it.opened }
            "starred" -> state.recents.filter { it.pinned }
            else -> state.recents
        }
        // Folder views also list ZIP archives (not a type chip; they open in another app).
        val entries = recentSearch(source.filter { it.kind in kinds || files && it.kind == ARCHIVE_KIND && chosenFilter == null }, query).filter { entry ->
            chosenFilter == null || entry.name.substringAfterLast('.', "").lowercase() in chosenFilter.extensions
        }.let { list ->
            if (byName) list.sortedWith(compareByDescending<RecentFile> { it.pinned }.thenBy(String.CASE_INSENSITIVE_ORDER) { it.name }) else list
        }
        val folders = if (files) listing.first.filter { query.isBlank() || it.name.contains(query.trim(), ignoreCase = true) } else emptyList()
        val searching = query.isNotBlank()
        val chosen = entries.filter { it.uri in selected }
        fun toggle(entry: RecentFile) { selected = if (entry.uri in selected) selected - entry.uri else selected + entry.uri }
        Column(Modifier.fillMaxSize().background(kit.bg).testTag("file-list")) {
            if (selected.isNotEmpty()) KitSelectionBar(chosen.size, onClose = { selected = emptyList() },
                onSelectAll = { selected = entries.map { it.uri } })
            else if (files) KitAppBar(if (tree != null) treeTitle else if (folderPath.isEmpty()) stringResource(R.string.place_device) else folder.name,
                navLabel = stringResource(R.string.back), navTag = "folder-up", titleTag = "place-title", onNav = ::folderUp) {
                if (tree == null) KitIconButton("folder", stringResource(R.string.folder_new), "folder-new", { action = FileAction.NewFolder(folder) })
                if (!wide) KitIconButton("menu", stringResource(R.string.menu), "home-menu", { scope.launch { drawer.open() } })
            }
            Box(Modifier.weight(1f).fillMaxWidth()) {
                BoxWithConstraints(Modifier.fillMaxSize()) {
                    val columns = if (layout == HOME_LIST) 1 else maxOf(2, (maxWidth / 180.dp).toInt())
                    LazyVerticalGrid(GridCells.Fixed(columns), Modifier.fillMaxSize().testTag("recent-grid"),
                        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 96.dp),
                        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        item(span = { GridItemSpan(maxLineSpan) }) {
                            Column {
                                if (!files && selected.isEmpty()) SearchPill(query, { query = it }, onMenu = if (wide) null else { { scope.launch { drawer.open() } } },
                                    layout = layout, onLayout = { layout = if (layout == HOME_GRID) HOME_LIST else HOME_GRID })
                                if (files && tree == null) Breadcrumb(folderPath, onRoot = { folderPath = "" })
                                if (state.busy) LinearProgressIndicator(Modifier.fillMaxWidth().padding(top = 4.dp).testTag("busy"))
                                if (filters.isNotEmpty() || files) Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(top = 12.dp),
                                    horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                                    if (files) SortChip(byName) { byName = it }
                                    if (filters.isNotEmpty()) {
                                        KitChip(stringResource(R.string.filter_all), filter.isEmpty(), "filter-all") { filter = "" }
                                        filters.forEach { f ->
                                            KitChip(f.text ?: stringResource(f.label!!), filter == f.id, "filter-${f.id}") { filter = if (filter == f.id) "" else f.id }
                                        }
                                    }
                                    if (files) {
                                        Spacer(Modifier.weight(1f))
                                        KitIconButton(if (layout == HOME_GRID) "list" else "grid",
                                            stringResource(if (layout == HOME_GRID) R.string.view_list else R.string.view_grid), "home-layout",
                                            { layout = if (layout == HOME_GRID) HOME_LIST else HOME_GRID })
                                    }
                                }
                                if (!searching && !files && place == "recent" && onNew != null && (templates.isNotEmpty() || onTemplates != null)) {
                                    TemplateStrip(viewModel, section, templates, onNew, newTag, onTemplates, onTemplate)
                                }
                                if (!files) Row(Modifier.fillMaxWidth().padding(top = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                                    Text(stringResource(when {
                                        searching -> R.string.search_results
                                        place == "starred" -> R.string.place_starred
                                        else -> R.string.chip_recent
                                    }), Modifier.weight(1f).testTag("place-title"), fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = kit.sub,
                                        maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    SortChip(byName) { byName = it }
                                }
                            }
                        }
                        if (files && tree == null && folderPath.isEmpty()) {
                            // Folders the user granted (persisted access), and "Add folder" (system folder picker).
                            items(granted, key = { "tree:" + it.first }, span = { GridItemSpan(maxLineSpan) }) { (uri, name) ->
                                GrantedFolderRow(name, onOpen = { tree = uri.toString(); treePath = emptyList(); treeTitle = name },
                                    onRemove = { viewModel.removeFolder(uri) })
                            }
                            item(key = "folder-add", span = { GridItemSpan(maxLineSpan) }) {
                                KitSheetRow("plus", stringResource(R.string.folder_add), "folder-add") { addFolder.launch(null) }
                            }
                        }
                        if (files && tree != null) items(treeListing.first.filter { query.isBlank() || it.first.contains(query.trim(), ignoreCase = true) },
                            key = { "treefolder:" + it.second }, span = { GridItemSpan(maxLineSpan) }) { (name, id) ->
                            GrantedFolderRow(name, onOpen = { treePath = treePath + id }, onRemove = null)
                        }
                        items(folders, key = { "folder:" + it.path }, span = { GridItemSpan(maxLineSpan) }) { child ->
                            FolderRow(child, onOpen = { folderPath = child.relativeTo(viewModel.filesRoot).path },
                                onDelete = { viewModel.deleteFolder(child) })
                        }
                        if (entries.isEmpty() && folders.isEmpty()) item(span = { GridItemSpan(maxLineSpan) }) {
                            Column(Modifier.padding(vertical = 16.dp)) {
                                Text(stringResource(if (searching) R.string.recent_none_found else emptyText), Modifier.testTag("recent-empty"),
                                    fontSize = 14.sp, color = kit.sub)
                                if (!searching) Text(stringResource(R.string.privacy_note), Modifier.padding(top = 8.dp), fontSize = 12.sp, color = kit.sub)
                            }
                        }
                        // Search (canvas FilesSearch): files whose name matches, then files found by their text, under two headings.
                        val words = query.trim().lowercase().split(Regex("\\s+")).filter { it.isNotEmpty() }
                        val groups = if (!searching) listOf(null to entries) else entries.partition { e -> words.all { e.name.lowercase().contains(it) } }
                            .let { (byName, byText) -> listOf(R.string.search_by_name to byName, R.string.search_in_text to byText) }.filter { it.second.isNotEmpty() }
                        groups.forEach { (heading, group) ->
                            if (heading != null) item(key = "heading-$heading", span = { GridItemSpan(maxLineSpan) }) {
                                Text(stringResource(heading), Modifier.padding(top = 8.dp).testTag(if (heading == R.string.search_by_name) "search-group-name" else "search-group-text"), fontSize = 13.sp,
                                    fontWeight = FontWeight.SemiBold, color = kit.sub)
                            }
                            items(group, key = { it.uri }, span = { if (layout == HOME_LIST || files || searching) GridItemSpan(maxLineSpan) else GridItemSpan(1) }) { entry ->
                                LaunchedEffect(entry.uri) { viewModel.ensureThumbnail(entry) }
                                val isSelected = entry.uri in selected
                                val click = {
                                    if (selected.isNotEmpty()) toggle(entry)
                                    else if (entry.kind == ARCHIVE_KIND) viewElsewhere(context, shareableUri(context, entry.uri)) {
                                        viewModel.notify(unreadable, true)
                                    }
                                    else onOpenRecent(entry)
                                }
                                if (layout == HOME_LIST || files || searching)
                                    RecentRow(viewModel, entry, section, isSelected, selected.isNotEmpty(), click, { toggle(entry) },
                                        snippet = if (heading == R.string.search_in_text) textSnippet(entry.text, words) else null) { sheetFor = entry }
                                else RecentCard(viewModel, entry, section, isSelected, click, { toggle(entry) }) { sheetFor = entry }
                            }
                        }
                    }
                }
                if (selected.isEmpty()) {
                    val fabAction = onNew ?: { picker.launch(types to null) }
                    KitFab(if (onNew != null) newIcon else "open", stringResource(if (onNew != null) newLabel else R.string.open_file),
                        if (onNew != null) newTag + "-fab" else "open-file-main", fabAction,
                        Modifier.align(Alignment.BottomEnd).padding(16.dp))
                }
            }
            if (selected.isNotEmpty()) KitActionBar(listOf(
                KitAction("share", stringResource(R.string.share), "selection-share", enabled = chosen.isNotEmpty()) { share(chosen) },
                KitAction("folder", stringResource(R.string.file_move), "selection-move", enabled = chosen.isNotEmpty()) { action = FileAction.Move(chosen) },
                KitAction("duplicate", stringResource(R.string.file_copy), "selection-copy", enabled = chosen.isNotEmpty()) {
                    chosen.forEach { viewModel.copy(it) }; selected = emptyList()
                },
                KitAction("star", stringResource(R.string.recent_pin), "selection-pin", enabled = chosen.isNotEmpty()) {
                    val pin = chosen.any { !it.pinned }; chosen.forEach { viewModel.pin(it, pin) }; selected = emptyList()
                },
                KitAction("trash", stringResource(R.string.file_delete), "selection-delete", danger = true, enabled = chosen.isNotEmpty()) {
                    action = FileAction.Delete(chosen)
                },
            ))
            // Phones: the places as a bottom navigation (accent icon and bold label, no indicator); wide screens keep the permanent drawer.
            else if (!wide) KitActionBar(listOf(
                KitAction("history", stringResource(R.string.chip_recent), "home-nav-recent", active = place == "recent") {
                    place = "recent"; folderPath = ""; tree = null; treePath = emptyList()
                },
                KitAction("star", stringResource(R.string.place_starred), "home-nav-starred", active = place == "starred") {
                    place = "starred"; folderPath = ""; tree = null; treePath = emptyList()
                },
                KitAction("phone", stringResource(R.string.place_device), "home-nav-device", active = place == "files") {
                    place = "files"; folderPath = ""; tree = null; treePath = emptyList()
                },
            ), Modifier.testTag("home-nav"))
        }
        sheetFor?.let { entry ->
            FileSheet(viewModel, entry, section, inRecent = !files, onDismiss = { sheetFor = null }, onAction = { action = it }, share = share)
        }
    }
}

/** "On this device › Contracts" under the folder's app bar. */
@Composable
private fun Breadcrumb(path: String, onRoot: () -> Unit) {
    val kit = LocalKit.current
    Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(stringResource(R.string.place_device), Modifier.clip(RoundedCornerShape(8.dp)).clickable(onClick = onRoot).padding(vertical = 6.dp),
            fontSize = 13.sp, color = kit.sub)
        path.split('/').filter { it.isNotEmpty() }.forEach { part ->
            Icon(SuiteIcons.named("next"), null, Modifier.size(16.dp).padding(horizontal = 2.dp), tint = kit.sub)
            Text(part, fontSize = 13.sp, color = kit.sub, maxLines = 1)
        }
    }
}

/** The home's frame: a permanent drawer at expanded width, else a modal one opened from the menu button. */
@Composable
private fun HomeFrame(wide: Boolean, drawer: androidx.compose.material3.DrawerState, drawerContent: @Composable () -> Unit,
                      content: @Composable () -> Unit) {
    if (wide) androidx.compose.material3.PermanentNavigationDrawer(drawerContent, Modifier.fillMaxSize(), content)
    else ModalNavigationDrawer(drawerState = drawer, drawerContent = drawerContent, content = content)
}

/** The drawer: the app's mark and caption, Recent, Starred, On this device, Downloads, storages, other apps, Settings. */
@Composable
private fun HomeDrawer(section: Section, place: String, starred: Int, drive: Boolean, onPlace: (String) -> Unit, onDownloads: () -> Unit,
                       onDrive: () -> Unit, onOther: () -> Unit, onSection: (Section) -> Unit, onSettings: () -> Unit, onAbout: () -> Unit,
                       permanent: Boolean = false) {
    val kit = LocalKit.current
    val sheet: @Composable (@Composable ColumnScope.() -> Unit) -> Unit = { body ->
        if (permanent) androidx.compose.material3.PermanentDrawerSheet(Modifier.width(280.dp).testTag("home-drawer"),
            drawerContainerColor = kit.surf, content = body)
        else ModalDrawerSheet(Modifier.widthIn(max = 320.dp).testTag("home-drawer"), drawerContainerColor = kit.bg, content = body)
    }
    sheet {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 12.dp, vertical = 16.dp)) {
            Row(Modifier.padding(start = 12.dp, bottom = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                ProductIcon(section, Modifier.size(36.dp))
                Column(Modifier.padding(start = 12.dp)) {
                    Text(section.code, fontSize = 17.sp, fontWeight = FontWeight.Bold, color = kit.text)
                    Text(stringResource(section.caption), fontSize = 13.sp, color = kit.sub)
                }
            }
            @Composable
            fun item(icon: String, label: String, tag: String, on: Boolean = false, badge: String? = null, onClick: () -> Unit) =
                NavigationDrawerItem(label = { Text(label, fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal) }, selected = on,
                    icon = { Icon(SuiteIcons.named(icon), null) }, badge = badge?.let { { Text(it, fontSize = 12.sp, color = kit.sub) } },
                    onClick = onClick, modifier = Modifier.heightIn(min = 52.dp).testTag(tag),
                    shape = RoundedCornerShape(8.dp),
                    colors = NavigationDrawerItemDefaults.colors(selectedContainerColor = kit.on, selectedTextColor = kit.onText,
                        selectedIconColor = kit.onText, unselectedContainerColor = Color.Transparent, unselectedTextColor = kit.text,
                        unselectedIconColor = kit.text))
            item("history", stringResource(R.string.chip_recent), "drawer-recent", place == "recent") { onPlace("recent") }
            item("star", stringResource(R.string.place_starred), "drawer-starred", place == "starred", starred.takeIf { it > 0 }?.toString()) { onPlace("starred") }
            item("phone", stringResource(R.string.place_device), "drawer-device", place == "files") { onPlace("files") }
            item("download", stringResource(R.string.place_downloads), "chip-downloads", onClick = onDownloads)
            HorizontalDivider(Modifier.padding(vertical = 8.dp), color = kit.line)
            Text(stringResource(R.string.storages), Modifier.padding(start = 16.dp, top = 4.dp, bottom = 4.dp), fontSize = 13.sp, color = kit.sub)
            if (drive) item("globe", stringResource(R.string.place_drive), "chip-drive", onClick = onDrive)
            item("grid", stringResource(R.string.other_apps), "open-file", onClick = onOther)
            if (productSections.size > 1) {
                HorizontalDivider(Modifier.padding(vertical = 8.dp), color = kit.line)
                productSections.forEach { other ->
                    NavigationDrawerItem(label = { Text(stringResource(other.caption)) }, selected = other == section,
                        icon = { ProductIcon(other, Modifier.size(24.dp)) },
                        badge = { Text(other.code, fontSize = 11.sp, color = kit.sub) },
                        onClick = { onSection(other) }, modifier = Modifier.testTag("nav-${other.name}"),
                        shape = RoundedCornerShape(8.dp),
                    colors = NavigationDrawerItemDefaults.colors(selectedContainerColor = kit.on, selectedTextColor = kit.onText,
                            unselectedContainerColor = Color.Transparent, unselectedTextColor = kit.text))
                }
            }
            // The communication apps of the combined preview (mail, calls, calendar, notes, contacts).
            if (cc.off42.office.comm.CommGate.entries.isNotEmpty()) {
                HorizontalDivider(Modifier.padding(vertical = 8.dp), color = kit.line)
                cc.off42.office.comm.CommGate.entries.forEach { app ->
                    NavigationDrawerItem(label = { Text(stringResource(app.caption)) }, selected = false,
                        icon = { Image(painterResource(app.icon), null, Modifier.size(24.dp)) },
                        badge = { Text(app.code, fontSize = 11.sp, color = kit.sub) },
                        onClick = { cc.off42.office.CommNavigation.current = app.key }, modifier = Modifier.testTag("nav-comm-${app.key}"),
                        shape = RoundedCornerShape(8.dp),
                        colors = NavigationDrawerItemDefaults.colors(unselectedContainerColor = Color.Transparent, unselectedTextColor = kit.text))
                }
            }
            HorizontalDivider(Modifier.padding(vertical = 8.dp), color = kit.line)
            item("settings", stringResource(R.string.settings), "settings", onClick = onSettings)
            item("info", stringResource(R.string.about_off42), "about", onClick = onAbout)
        }
    }
}

/** The search field: drawer button at the start, grid/list switch at the end (52 high, radius 26). */
@Composable
private fun SearchPill(query: String, onQuery: (String) -> Unit, onMenu: (() -> Unit)?, layout: String, onLayout: () -> Unit) {
    val kit = LocalKit.current
    Row(Modifier.fillMaxWidth().padding(top = 12.dp).height(52.dp).clip(RoundedCornerShape(26.dp)).background(kit.surf).padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically) {
        if (onMenu != null) KitIconButton("menu", stringResource(R.string.menu), "home-menu", onMenu, tint = kit.sub, size = 44.dp)
        else androidx.compose.foundation.layout.Spacer(Modifier.width(12.dp))
        Box(Modifier.weight(1f).padding(start = 4.dp), contentAlignment = Alignment.CenterStart) {
            if (query.isEmpty()) Text(stringResource(R.string.browser_search), fontSize = 16.sp, color = kit.sub, maxLines = 1, overflow = TextOverflow.Ellipsis)
            BasicTextField(query, onQuery, singleLine = true, textStyle = TextStyle(color = kit.text, fontSize = 16.sp),
                cursorBrush = SolidColor(kit.accent), modifier = Modifier.fillMaxWidth().testTag("browser-search"))
        }
        if (query.isNotEmpty()) KitIconButton("close", stringResource(R.string.cancel), "browser-search-clear", { onQuery("") }, tint = kit.sub, size = 44.dp)
        else KitIconButton(if (layout == HOME_GRID) "list" else "grid",
            stringResource(if (layout == HOME_GRID) R.string.view_list else R.string.view_grid), "home-layout", onLayout, tint = kit.sub, size = 44.dp)
    }
}

/** "Create": Blank (creates at once), the app's templates drawn by the engine, and "All templates". */
@Composable
private fun TemplateStrip(viewModel: Off42ViewModel, section: Section, templates: List<Template>, onNew: () -> Unit, newTag: String,
                          onTemplates: (() -> Unit)?, onTemplate: (Template) -> Unit) {
    val kit = LocalKit.current
    Row(Modifier.fillMaxWidth().padding(top = 16.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(stringResource(R.string.create), Modifier.weight(1f), fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = kit.sub)
        if (onTemplates != null) Text(stringResource(R.string.templates_all), color = kit.accentText, fontWeight = FontWeight.SemiBold, fontSize = 14.sp,
            modifier = Modifier.clip(RoundedCornerShape(8.dp)).clickable(onClick = onTemplates).heightIn(min = 40.dp)
                .padding(horizontal = 4.dp, vertical = 10.dp).testTag("from-template"))
    }
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(top = 4.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        // Blank: the app's mark on its soft colour with a "+" badge (cross-platform system), creates at once.
        TemplateCard(stringResource(R.string.template_blank), Modifier.testTag(newTag), onClick = onNew) {
            Box(Modifier.fillMaxSize().background(kit.on), contentAlignment = Alignment.Center) {
                ProductIcon(section, Modifier.size(40.dp))
                Box(Modifier.align(Alignment.TopEnd).padding(6.dp).size(22.dp).clip(RoundedCornerShape(11.dp)).background(Color.White),
                    contentAlignment = Alignment.Center) {
                    Icon(SuiteIcons.named("plus"), null, Modifier.size(14.dp), tint = kit.accent)
                }
            }
        }
        templates.forEach { template ->
            LaunchedEffect(template.id) { viewModel.ensureTemplateThumbnail(template) }
            TemplateCard(stringResource(template.name), Modifier.testTag("template-${template.id}"), onClick = { onTemplate(template) }) {
                Thumbnail(viewModel, viewModel.templateKey(template), template.kind.name, Modifier.fillMaxSize().background(Color.White))
            }
        }
    }
}

@Composable
private fun TemplateCard(name: String, modifier: Modifier, onClick: () -> Unit, preview: @Composable () -> Unit) {
    val kit = LocalKit.current
    Column(modifier.width(86.dp).clip(RoundedCornerShape(8.dp)).clickable(onClick = onClick, role = Role.Button),
        horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.fillMaxWidth().height(112.dp).border(1.dp, kit.line, RoundedCornerShape(8.dp)).clip(RoundedCornerShape(8.dp))) { preview() }
        Text(name, Modifier.fillMaxWidth().padding(top = 8.dp, bottom = 4.dp), fontSize = 12.sp, color = kit.text,
            textAlign = TextAlign.Center, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** "Last opened" or "Name": an outlined chip with a drop-down. */
@Composable
private fun SortChip(byName: Boolean, onChange: (Boolean) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        KitChip(stringResource(if (byName) R.string.sort_name else R.string.sort_opened), false, "recent-sort", trailingIcon = "down") { open = true }
        KitMenu(open, { open = false }) {
            KitMenuItem(null, stringResource(R.string.sort_opened), "sort-opened", selected = !byName) { open = false; onChange(false) }
            KitMenuItem(null, stringResource(R.string.sort_name), "sort-name", selected = byName) { open = false; onChange(true) }
        }
    }
}

/** The file type as a small coloured square with its short name (W, MD, TXT, X, P, PDF, JPG...). */
@Composable
fun TypeBadge(name: String, modifier: Modifier = Modifier, size: androidx.compose.ui.unit.Dp = 22.dp) {
    val ext = name.substringAfterLast('.', "").lowercase()
    val (label, color) = typeBadge(ext)
    Box(modifier.size(size).clip(RoundedCornerShape(size / 4)).background(color), contentAlignment = Alignment.Center) {
        Text(label, color = Color.White, fontWeight = FontWeight.Bold, fontSize = (size.value * (if (label.length > 2) 0.3f else 0.42f)).sp, maxLines = 1)
    }
}

fun typeBadge(ext: String): Pair<String, Color> = when (ext) {
    "docx", "doc", "dotx", "odt", "rtf" -> "W" to Color(0xFF2B6CDF)
    "md", "markdown" -> "MD" to Color(0xFF3A3D44)
    "html", "htm" -> "HTML" to Color(0xFF3A3D44)
    "epub" -> "EPUB" to Color(0xFF2B6CDF)
    "xlsx", "xls", "xlsm", "ods" -> "X" to Color(0xFF0E8A4A)
    "csv", "tsv" -> "CSV" to Color(0xFF0E8A4A)
    "pptx", "ppt", "odp" -> "P" to Color(0xFFE5671A)
    "pdf" -> "PDF" to Color(0xFFD81E35)
    "zip" -> "ZIP" to Color(0xFF8A6D1F)
    "jpg", "jpeg" -> "JPG" to Color(0xFF6A2BD9)
    "png", "webp", "gif", "heic", "heif", "bmp", "tif", "tiff" -> ext.uppercase().take(4) to Color(0xFF6A2BD9)
    else -> ext.uppercase().take(4).ifEmpty { "FILE" } to Color(0xFF6B7280)
}

/** A stored engine thumbnail (page 1, slide 1, sheet top-left, the picture), or the kind's icon while there is none. */
@Composable
internal fun Thumbnail(viewModel: Off42ViewModel, key: String, kind: String, modifier: Modifier, page: Boolean = false) {
    val version = viewModel.thumbnailsVersion
    val bitmap by produceState<android.graphics.Bitmap?>(null, key, version) {
        value = withContext(Dispatchers.IO) {
            viewModel.thumbnails.fileFor(key).takeIf { it.exists() }?.let { BitmapFactory.decodeFile(it.path) }
        } ?: value
    }
    val image = remember(bitmap) { bitmap?.asImageBitmap() }
    val fills = kind == FileKind.IMAGE.name || kind == FileKind.PRESENTATION.name
    Box(modifier.clipToBounds(), contentAlignment = Alignment.TopCenter) {
        if (image == null) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { KindIcon(kind) }
        } else if (page && !fills) {
            // A white page standing in the card, its top part visible.
            Image(image, null, Modifier.padding(start = 20.dp, end = 20.dp, top = 12.dp).fillMaxSize()
                .shadow(1.dp, RoundedCornerShape(topStart = 2.dp, topEnd = 2.dp)),
                contentScale = ContentScale.Crop, alignment = if (kind == FileKind.SPREADSHEET.name) Alignment.TopStart else Alignment.TopCenter)
        } else {
            Image(image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop,
                alignment = if (kind == FileKind.IMAGE.name || kind == FileKind.PRESENTATION.name) Alignment.Center else Alignment.TopCenter)
        }
    }
}

@Composable
private fun KindIcon(kind: String) {
    val icon = when (kind) {
        FileKind.SPREADSHEET.name -> "table"
        FileKind.PRESENTATION.name -> "slides"
        FileKind.IMAGE.name -> "picture"
        FileKind.PDF.name -> "file"
        else -> "alignLeft"
    }
    Icon(SuiteIcons.named(icon), contentDescription = null, tint = Color(0xFF9AA0A6), modifier = Modifier.size(28.dp))
}

@Composable
private fun recentActions(viewModel: Off42ViewModel, entry: RecentFile): List<CustomAccessibilityAction> {
    val pinLabel = stringResource(if (entry.pinned) R.string.recent_unpin else R.string.recent_pin)
    val removeLabel = stringResource(R.string.recent_remove)
    return listOf(
        CustomAccessibilityAction(pinLabel) { viewModel.pin(entry, !entry.pinned); true },
        CustomAccessibilityAction(removeLabel) { viewModel.forget(entry); true },
    )
}

private fun shownName(entry: RecentFile, section: Section) =
    entry.name.substringBeforeLast('.', entry.name).takeIf { section != Section.PDF && section != Section.IMAGES } ?: entry.name

/** A recent file as a card: the thumbnail with the type badge (and the pin), then the name, place · time and ⋮. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun RecentCard(viewModel: Off42ViewModel, entry: RecentFile, section: Section, selected: Boolean, open: () -> Unit,
                       longPress: () -> Unit, more: () -> Unit) {
    val kit = LocalKit.current
    val actions = recentActions(viewModel, entry)
    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp))
        .border(if (selected) 2.dp else 1.dp, if (selected) kit.accent else kit.line, RoundedCornerShape(14.dp))
        .background(if (selected) kit.sel else kit.card)
        .combinedClickable(onClick = open, onLongClick = longPress)
        .semantics { customActions = actions; this.selected = selected }.testTag("recent-${entry.name}")) {
        Box(Modifier.fillMaxWidth().height(132.dp).background(kit.thumbBg)) {
            Thumbnail(viewModel, entry.uri, entry.kind, Modifier.fillMaxSize(), page = true)
            TypeBadge(entry.name, Modifier.align(Alignment.TopStart).padding(8.dp))
            if (entry.pinned) Box(Modifier.align(Alignment.TopEnd).padding(6.dp).size(26.dp).clip(CircleShape).background(kit.card),
                contentAlignment = Alignment.Center) { PushPin(Modifier.size(14.dp).testTag("pinned")) }
            if (selected) Box(Modifier.align(Alignment.TopEnd).padding(6.dp).size(24.dp).clip(CircleShape).background(kit.accent),
                contentAlignment = Alignment.Center) { Icon(SuiteIcons.named("check"), null, Modifier.size(16.dp), tint = Color.White) }
        }
        Row(Modifier.fillMaxWidth().padding(start = 10.dp, top = 4.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(shownName(entry, section), fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = kit.text,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(listOfNotNull(locationName(entry.location), relativeDate(entry.opened)).joinToString(" · "), fontSize = 12.sp,
                    color = kit.sub, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            KitIconButton("more", stringResource(R.string.more_options), "recent-more-${entry.name}", more, tint = kit.sub, size = 40.dp)
        }
    }
}

/** A file as a row (list layout and folders): type badge (a check circle while selecting), name, size or place · time, ⋮. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun RecentRow(viewModel: Off42ViewModel, entry: RecentFile, section: Section, selected: Boolean, selecting: Boolean, open: () -> Unit,
                      longPress: () -> Unit, snippet: String? = null, more: () -> Unit) {
    val kit = LocalKit.current
    val actions = recentActions(viewModel, entry)
    Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp))
        .background(if (selected) kit.sel else Color.Transparent)
        .combinedClickable(onClick = open, onLongClick = longPress)
        .semantics { customActions = actions; this.selected = selected }.testTag("recent-${entry.name}").heightIn(min = 68.dp).padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically) {
        if (selecting) Box(Modifier.padding(start = 4.dp, end = 12.dp).size(24.dp).clip(CircleShape)
            .then(if (selected) Modifier.background(kit.accent) else Modifier.border(2.dp, kit.line2, CircleShape)), contentAlignment = Alignment.Center) {
            if (selected) Icon(SuiteIcons.named("check"), null, Modifier.size(16.dp), tint = Color.White)
        }
        TypeBadge(entry.name, size = 40.dp)
        Column(Modifier.weight(1f).padding(start = 14.dp)) {
            Text(shownName(entry, section), fontSize = 15.sp, color = kit.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(listOfNotNull(locationName(entry.location), relativeDate(entry.opened)).joinToString(" · "), fontSize = 12.sp,
                color = kit.sub, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (snippet != null) Text(snippet, fontSize = 12.sp, color = kit.text, maxLines = 2, overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(top = 2.dp).testTag("search-snippet"))
        }
        if (entry.pinned) PushPin(Modifier.padding(start = 8.dp).testTag("pinned"))
        if (!selecting) KitIconButton("more", stringResource(R.string.more_options), "recent-more-${entry.name}", more, tint = kit.sub, size = 44.dp)
    }
}

/** A folder of the app's own documents: tap opens it; ⋮ deletes it when it is empty. */
@Composable
private fun FolderRow(folder: File, onOpen: () -> Unit, onDelete: () -> Unit) {
    val kit = LocalKit.current
    var menu by remember { mutableStateOf(false) }
    val count = remember(folder) { folder.listFiles()?.count { !it.name.startsWith(".") } ?: 0 }
    Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).clickable(onClick = onOpen).heightIn(min = 68.dp)
        .testTag("folder-${folder.name}"), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(40.dp).clip(RoundedCornerShape(10.dp)).background(kit.surf), contentAlignment = Alignment.Center) {
            Icon(SuiteIcons.named("folder"), null, Modifier.size(22.dp), tint = kit.accentText)
        }
        Column(Modifier.weight(1f).padding(start = 14.dp)) {
            Text(folder.name, fontSize = 15.sp, color = kit.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(stringResource(R.string.folder_items, count), fontSize = 12.sp, color = kit.sub)
        }
        Box {
            KitIconButton("more", stringResource(R.string.more_options), "folder-more-${folder.name}", { menu = true }, tint = kit.sub, size = 44.dp)
            KitMenu(menu, { menu = false }) {
                KitMenuItem("trash", stringResource(R.string.file_delete), "folder-delete", danger = true) { menu = false; onDelete() }
            }
        }
    }
}

/** A folder granted through the system picker (or one inside it): tap opens it; ⋮ stops listing a granted folder. */
@Composable
private fun GrantedFolderRow(name: String, onOpen: () -> Unit, onRemove: (() -> Unit)?) {
    val kit = LocalKit.current
    var menu by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).clickable(onClick = onOpen).heightIn(min = 68.dp)
        .testTag("tree-$name"), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(40.dp).clip(RoundedCornerShape(10.dp)).background(kit.surf), contentAlignment = Alignment.Center) {
            Icon(SuiteIcons.named("folder"), null, Modifier.size(22.dp), tint = kit.accentText)
        }
        Text(name, Modifier.weight(1f).padding(start = 14.dp), fontSize = 15.sp, color = kit.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (onRemove != null) Box {
            KitIconButton("more", stringResource(R.string.more_options), "tree-more-$name", { menu = true }, tint = kit.sub, size = 44.dp)
            KitMenu(menu, { menu = false }) {
                KitMenuItem("close", stringResource(R.string.folder_forget), "tree-remove") { menu = false; onRemove() }
            }
        }
    }
}

/** Settings (from the drawer), a full screen (canvas FilesSettings): appearance, documents, files. */
@Composable
private fun SettingsScreen(viewModel: Off42ViewModel, onDismiss: () -> Unit) {
    val kit = LocalKit.current
    val context = LocalContext.current
    BackHandler(onBack = onDismiss)
    var openForReading by remember { mutableStateOf(readsFirst(context)) }
    var thumbs by remember { mutableStateOf(viewModel.thumbnailsSize()) }
    var components by remember { mutableStateOf(false) }
    if (components) { KitPreviewScreen { components = false }; return }
    Column(Modifier.fillMaxSize().background(kit.bg).testTag("settings-screen")) {
        KitAppBar(stringResource(R.string.settings), navLabel = stringResource(R.string.back), navTag = "settings-done", onNav = onDismiss, titleTag = "settings-title")
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            @Composable fun heading(id: Int) = Text(stringResource(id), Modifier.padding(top = 20.dp, bottom = 4.dp), fontSize = 14.sp,
                fontWeight = FontWeight.SemiBold, color = kit.sub)
            heading(R.string.settings_appearance)
            KitLabel(stringResource(R.string.theme))
            Row(Modifier.fillMaxWidth().selectableGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf("system" to R.string.theme_system, "light" to R.string.theme_light, "dark" to R.string.theme_dark).forEach { (mode, label) ->
                    KitChip(stringResource(label), viewModel.themeMode == mode, "theme-$mode") { viewModel.setTheme(mode) }
                }
            }
            heading(R.string.settings_documents)
            KitOption(stringResource(R.string.settings_open_reading), stringResource(R.string.settings_open_reading_note), "settings-reading") {
                KitSwitch(openForReading, "settings-reading-switch") { openForReading = it; setReadsFirst(context, it) }
            }
            heading(R.string.settings_files)
            KitOption(stringResource(R.string.settings_thumbnails), stringResource(R.string.settings_thumbnails_size, formatSize(thumbs)), "settings-thumbnails") {
                KitSecondaryButton(stringResource(R.string.settings_clear), "settings-thumbnails-clear", { viewModel.clearThumbnails(); thumbs = viewModel.thumbnailsSize() })
            }
            // Debug builds: the kit reference to compare with the approved canvas (not a user feature, not translated).
            if (cc.off42.office.BuildConfig.DEBUG) KitSheetRow("palette", "Components (debug)", "settings-components") { components = true }
            Text(stringResource(R.string.privacy_note), Modifier.padding(top = 20.dp, bottom = 24.dp), fontSize = 12.sp, color = kit.sub)
        }
    }
}

/** "Open for reading" (Settings): documents open in view mode, the pencil starts editing. */
fun readsFirst(context: Context): Boolean = context.getSharedPreferences("settings", Context.MODE_PRIVATE).getBoolean("reads-first", true)
fun setReadsFirst(context: Context, value: Boolean) = context.getSharedPreferences("settings", Context.MODE_PRIVATE).edit().putBoolean("reads-first", value).apply()

fun formatSize(bytes: Long): String = when {
    bytes < 1024 -> "$bytes B"
    bytes < 1024 * 1024 -> "%.0f KB".format(bytes / 1024.0)
    else -> "%.1f MB".format(bytes / 1024.0 / 1024.0)
}

/** The text around the first match of [words] ("…revenue grew by 12%…"), for full-text search results. */
fun textSnippet(text: String, words: List<String>): String? {
    val lower = text.lowercase()
    val at = words.map { lower.indexOf(it) }.filter { it >= 0 }.minOrNull() ?: return null
    val start = (at - 30).coerceAtLeast(0)
    val end = (at + 70).coerceAtMost(text.length)
    return (if (start > 0) "…" else "") + text.substring(start, end).replace(Regex("\\s+"), " ").trim() + (if (end < text.length) "…" else "")
}

/** The pin of a pinned (starred) file: the outline pin in the accent colour. */
@Composable
fun PushPin(modifier: Modifier = Modifier) {
    Icon(SuiteIcons.named("pin"), stringResource(R.string.recent_pinned), modifier.size(16.dp), tint = LocalKit.current.accentText)
}

/** "today, 9:12", "yesterday", "5 December" (with the year when it is not this year). */
@Composable
fun relativeDate(time: Long): String {
    val locale = LocalLocale.current.platformLocale
    val today = stringResource(R.string.date_today)
    val yesterday = stringResource(R.string.date_yesterday)
    val now = Calendar.getInstance()
    val then = Calendar.getInstance().apply { timeInMillis = time }
    fun dayOf(c: Calendar) = c.get(Calendar.YEAR) * 1000 + c.get(Calendar.DAY_OF_YEAR)
    val days = dayOf(now) - dayOf(then)
    return when {
        days == 0 -> today + ", " + DateFormat.getTimeInstance(DateFormat.SHORT, locale).format(then.time)
        days == 1 && now.get(Calendar.YEAR) == then.get(Calendar.YEAR) -> yesterday
        else -> {
            val skeleton = if (now.get(Calendar.YEAR) == then.get(Calendar.YEAR)) "dMMMM" else "dMMMMyyyy"
            android.text.format.DateFormat.format(android.text.format.DateFormat.getBestDateTimePattern(locale, skeleton), then).toString()
        }
    }
}

/** Opens a file with another app (SCN42 lists the PDFs it saved; another app shows them). */
/** A content address another app can open: files in the app's own folders go through the FileProvider. */
fun shareableUri(context: Context, uri: String): Uri {
    val parsed = Uri.parse(uri)
    if (parsed.scheme != "file") return parsed
    return runCatching { androidx.core.content.FileProvider.getUriForFile(context, context.packageName + ".files", File(parsed.path!!)) }
        .getOrDefault(parsed)
}

fun viewElsewhere(context: Context, uri: Uri, onFailure: () -> Unit) {
    try {
        context.startActivity(Intent(Intent.ACTION_VIEW, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
    } catch (_: ActivityNotFoundException) { onFailure() }
    catch (_: SecurityException) { onFailure() }
}
