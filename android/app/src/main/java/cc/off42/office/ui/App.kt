package cc.off42.office.ui

import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.navigationBars
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContract
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.runtime.mutableStateOf
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.material3.windowsizeclass.WindowHeightSizeClass
import androidx.compose.material3.windowsizeclass.WindowSizeClass
import androidx.compose.material3.windowsizeclass.WindowWidthSizeClass
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.key
import cc.off42.office.templatesFor
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import cc.off42.mobile.FileKind
import cc.off42.office.FileContent
import cc.off42.office.Off42ViewModel
import cc.off42.office.OpenedFile
import cc.off42.office.PendingOutput
import cc.off42.office.R
import cc.off42.office.Section
import cc.off42.office.fileKind
import cc.off42.office.productSections
import java.io.File
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
internal fun ProductIcon(section: Section, modifier: Modifier = Modifier.size(32.dp)) {
    val resource = when (section) {
        Section.DOCUMENTS -> R.drawable.doc42_128
        Section.SPREADSHEETS -> R.drawable.xls42_128
        Section.PRESENTATIONS -> R.drawable.ppt42_128
        Section.PDF -> R.drawable.pdf42_128
        Section.IMAGES -> R.drawable.img42_128
        Section.LABELS -> R.drawable.lbl42_128
        Section.SCANS -> R.drawable.scn42_128
        Section.MAIL -> R.drawable.eml42_128
        Section.COM -> R.drawable.com42_128
        Section.CALENDAR -> R.drawable.cal42_128
        Section.NOTES -> R.drawable.not42_128
    }
    Image(painterResource(resource), contentDescription = null, modifier = modifier)
}

@Composable
internal fun ProductHeading(section: Section, title: Int = section.title, style: TextStyle = MaterialTheme.typography.headlineSmall) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        ProductIcon(section)
        Text(stringResource(title), style = style)
    }
}

val Section.title: Int
    get() = when (this) {
        Section.DOCUMENTS -> R.string.section_documents
        Section.SPREADSHEETS -> R.string.section_spreadsheets
        Section.PRESENTATIONS -> R.string.section_presentations
        Section.IMAGES -> R.string.section_images
        Section.PDF -> R.string.section_pdf
        Section.LABELS -> R.string.section_labels
        Section.SCANS -> R.string.scan_title
        Section.MAIL -> R.string.section_mail
        Section.COM -> R.string.section_com
        Section.CALENDAR -> R.string.section_calendar
        Section.NOTES -> R.string.section_notes
    }

/** Short labels for the phone navigation bar. */
val Section.shortTitle: Int
    get() = when (this) {
        Section.DOCUMENTS -> R.string.nav_documents
        Section.SPREADSHEETS -> R.string.nav_spreadsheets
        Section.PRESENTATIONS -> R.string.nav_presentations
        Section.IMAGES -> R.string.section_images
        Section.PDF -> R.string.section_pdf
        Section.LABELS -> R.string.nav_labels
        Section.SCANS -> R.string.scan_title
        Section.MAIL -> R.string.section_mail
        Section.COM -> R.string.section_com
        Section.CALENDAR -> R.string.section_calendar
        Section.NOTES -> R.string.section_notes
    }

/** MIME types offered in the system picker for each kind (octet-stream: files that providers do not type). */
fun pickerTypes(kind: FileKind): Array<String> = when (kind) {
    FileKind.DOCUMENT -> arrayOf(
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "application/vnd.oasis.opendocument.text", "application/rtf", "text/rtf", "application/msword", "application/epub+zip",
        "text/markdown", "text/x-markdown",
        "text/html", "text/plain", "text/*", "application/json", "application/xml", "application/javascript",
        "application/x-yaml", "application/x-sh", "application/octet-stream",
    )
    FileKind.SPREADSHEET -> arrayOf(
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "application/vnd.oasis.opendocument.spreadsheet", "application/vnd.ms-excel", "text/csv",
        "text/comma-separated-values", "application/octet-stream",
    )
    FileKind.PRESENTATION -> arrayOf(
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "application/vnd.oasis.opendocument.presentation", "application/octet-stream",
    )
    FileKind.IMAGE -> arrayOf("image/png", "image/jpeg", "image/bmp", "image/webp", "image/gif")
    FileKind.PDF -> arrayOf("application/pdf")
}

/** ACTION_CREATE_DOCUMENT with the file's own MIME type and suggested name. */
private class CreateDocument : ActivityResultContract<PendingOutput, Uri?>() {
    override fun createIntent(context: Context, input: PendingOutput) = Intent(Intent.ACTION_CREATE_DOCUMENT)
        .addCategory(Intent.CATEGORY_OPENABLE)
        .setType(input.mimeType)
        .putExtra(Intent.EXTRA_TITLE, input.name)
        // The system picker starts in the folder of the last Save As (the Save As sheet's folder row names it).
        .apply { lastSaveUri(context)?.let { putExtra(android.provider.DocumentsContract.EXTRA_INITIAL_URI, it) } }

    override fun parseResult(resultCode: Int, intent: Intent?): Uri? = intent?.data
}

/** Hands bytes to the share sheet through the app's FileProvider (cache/shared only). */
internal suspend fun shareIntent(context: Context, name: String, mimeType: String, bytes: ByteArray): Intent =
    withContext(Dispatchers.IO) {
        val folder = File(context.cacheDir, "shared").apply { mkdirs() }
        val expiry = System.currentTimeMillis() - 7 * 24 * 60 * 60 * 1000L
        folder.listFiles()?.filter { it.lastModified() < expiry }?.forEach { it.deleteRecursively() }
        val batch = File(folder, UUID.randomUUID().toString()).apply { mkdir() }
        val safe = name.replace(Regex("""[\\/:*?"<>|]"""), "_").takeUnless { it.isBlank() || it == "." || it == ".." } ?: "file"
        val file = File(batch, safe)
        try {
            file.writeBytes(bytes)
            val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
            Intent(Intent.ACTION_SEND).setType(mimeType).putExtra(Intent.EXTRA_STREAM, uri)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        } catch (e: Exception) {
            batch.deleteRecursively()
            throw e
        }
    }

@Composable
fun Off42App(viewModel: Off42ViewModel, windowSize: WindowSizeClass) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val width = windowSize.widthSizeClass
    val snackbar = remember { SnackbarHostState() }
    val toolState = rememberSaveableStateHolder()

    // Saving: the picker is launched once per pending output, also across rotation.
    val saver = rememberLauncherForActivityResult(CreateDocument()) { viewModel.writePending(it) }
    var launchedFor by rememberSaveable { mutableStateOf<String?>(null) }
    val pending = state.pendingOutput
    LaunchedEffect(pending) {
        if (pending != null) {
            val key = pending.request
            if (launchedFor != key) {
                launchedFor = key
                saver.launch(pending)
            }
        } else {
            launchedFor = null
        }
    }
    LaunchedEffect(state.notice) {
        val notice = state.notice ?: return@LaunchedEffect
        snackbar.showSnackbar(notice.text, duration = if (notice.error) SnackbarDuration.Long else SnackbarDuration.Short)
        viewModel.noticeShown()
    }
    state.closing?.let { file ->
        AlertDialog(onDismissRequest = viewModel::cancelClose,
            title = { Text(stringResource(R.string.close_file)) },
            text = { Text(stringResource(R.string.discard_edits, file.name)) },
            confirmButton = { TextButton(onClick = { viewModel.close(file) }) { Text(stringResource(R.string.discard_button)) } },
            dismissButton = { TextButton(onClick = viewModel::cancelClose) { Text(stringResource(R.string.cancel)) } })
    }
    state.question?.let { question ->
        AlertDialog(
            onDismissRequest = { viewModel.answer(question, false) },
            title = { Text(stringResource(R.string.convert_title, question.to.uppercase())) },
            text = { Text(stringResource(R.string.doc_convert_anyway, question.error, question.to.uppercase())) },
            confirmButton = {
                TextButton(onClick = { viewModel.answer(question, true) }, modifier = Modifier.testTag("convert-anyway")) {
                    Text(stringResource(R.string.convert))
                }
            },
            dismissButton = { TextButton(onClick = { viewModel.answer(question, false) }) { Text(stringResource(R.string.cancel)) } },
        )
    }

    // The one width switch (owner, 2026-12-08): Expanded width (>= 840 dp) gets the desktop-style frame; compact and
    // medium widths (phones, small tablets, split screen) get the phone screens. It follows live resizing.
    val wide = width == WindowWidthSizeClass.Expanded && windowSize.heightSizeClass != WindowHeightSizeClass.Compact
    val section = state.section
    val openFile = section.fileKind()?.let { state.selectedFile(it) }?.takeIf { section != Section.SCANS }
    val navigation = productSections.size > 1 && openFile == null && !(section == Section.LABELS && viewModel.labelEditing)
    var templatesFor by rememberSaveable { mutableStateOf<String?>(null) }
    templatesFor?.let { name ->
        val kind = FileKind.valueOf(name)
        TemplatesScreen(viewModel, kind, onDismiss = { templatesFor = null },
            onBlank = { templatesFor = null; viewModel.create(kind) }) { template ->
            templatesFor = null
            viewModel.createFromTemplate(template)
        }
    }
    // The app accent is the only per-app difference of the kit (mobile v3).
    cc.off42.office.ui.theme.KitTheme(kitApp(section)) {
    val snackbarLift = remember { mutableStateOf(0.dp) }
    CompositionLocalProvider(LocalWideLayout provides wide, LocalSnackbarLift provides snackbarLift) {
    Scaffold(
        // Above a screen's bottom action bar (its height less the system bar inset the Scaffold already keeps).
        snackbarHost = {
            val inset = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
            SnackbarHost(snackbar, Modifier.padding(bottom = (snackbarLift.value - inset).coerceAtLeast(0.dp)))
        },
        contentWindowInsets = WindowInsets.safeDrawing,
    ) { padding ->
        Row(Modifier.fillMaxSize().padding(padding).consumeWindowInsets(padding)) {
            // On a wide home the permanent drawer lists the apps (mobile v3 TabHome); the rail is for screens without it.
            val homeDrawer = section.fileKind() != null && section != Section.SCANS
            if (wide && navigation && !homeDrawer) {
                NavigationRail(Modifier.verticalScroll(rememberScrollState()), windowInsets = WindowInsets(0)) {
                    Spacer(Modifier.padding(top = 8.dp))
                    productSections.forEach { item ->
                        NavigationRailItem(
                            selected = section == item,
                            onClick = { viewModel.show(item) },
                            icon = { ProductIcon(item) },
                            label = { Text(stringResource(item.shortTitle), maxLines = 1, overflow = TextOverflow.Ellipsis) },
                            modifier = Modifier.testTag("nav-${item.name}"),
                        )
                    }
                }
            }
            Column(Modifier.weight(1f).fillMaxHeight()) {
                when (section) {
                    Section.LABELS -> toolState.SaveableStateProvider("labels") { LabelsScreen(viewModel, state, wide = wide) }
                    Section.SCANS -> ScanScreen(viewModel, state, state.filesOf(FileKind.IMAGE), state.busy)
                    Section.MAIL -> MailScreen()
                    Section.COM -> ComScreen()
                    Section.CALENDAR -> CalendarScreen()
                    Section.NOTES -> NotesScreen()
                    else -> {
                        val kind = checkNotNull(section.fileKind())
                        if (openFile != null) {
                            key(openFile.id) { EditorScreen(viewModel, openFile, state, wide) }
                        } else {
                            val canCreate = kind in setOf(FileKind.DOCUMENT, FileKind.SPREADSHEET, FileKind.PRESENTATION, FileKind.PDF, FileKind.IMAGE)
                            DocumentBrowser(viewModel, state, section,
                                onNew = if (canCreate) { { viewModel.create(kind) } } else null,
                                onTemplates = if (templatesFor(kind).isNotEmpty()) { { templatesFor = kind.name } } else null,
                                templates = templatesFor(kind), onTemplate = viewModel::createFromTemplate)
                        }
                    }
                }
            }
        }
    }
    }
    }
}

/** About OFF42: the developer and a contact address (mail app, or copied when none is installed). */
@Composable
internal fun AboutDialog(onDismiss: () -> Unit) {
    val context = LocalContext.current
    val email = "info@dnn.cc"
    val mailLink = LinkAnnotation.Url("mailto:$email", TextLinkStyles(
        style = SpanStyle(color = MaterialTheme.colorScheme.primary, textDecoration = TextDecoration.Underline)
    )) {
        try {
            context.startActivity(Intent(Intent.ACTION_SENDTO, Uri.fromParts("mailto", email, null)))
        } catch (_: ActivityNotFoundException) {
            context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText(email, email))
            if (android.os.Build.VERSION.SDK_INT < 33) {
                android.widget.Toast.makeText(context, R.string.text_copied, android.widget.Toast.LENGTH_SHORT).show()
            }
        }
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.about_off42)) },
        text = {
            SelectionContainer {
                Column {
                    Text(stringResource(R.string.developer_credit))
                    Text(buildAnnotatedString { withLink(mailLink) { append(email) } })
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.close)) } },
    )
}

@Composable
fun ErrorText(text: String, modifier: Modifier = Modifier) {
    Text(text, modifier.testTag("error"), color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
}

/** "Save as" buttons for the formats a file converts to. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SaveAsRow(formats: List<String>, extra: @Composable () -> Unit = {}, onSave: (String) -> Unit) {
    BoxWithConstraints(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp)) {
        val compact = maxWidth < 600.dp
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp),
            itemVerticalAlignment = Alignment.CenterVertically) {
            if (formats.isNotEmpty() && compact) {
                var expanded by remember { mutableStateOf(false) }
                Box {
                    FilledTonalButton(onClick = { expanded = true }, modifier = Modifier.testTag("save-formats")) {
                        Text(stringResource(R.string.save_as))
                        Icon(SuiteIcons.named("down"), contentDescription = null)
                    }
                    DropdownMenu(expanded, onDismissRequest = { expanded = false }) {
                        formats.forEach { format ->
                            DropdownMenuItem(text = { Text(format.uppercase()) }, onClick = { expanded = false; onSave(format) },
                                modifier = Modifier.testTag("save-$format"))
                        }
                    }
                }
            } else if (formats.isNotEmpty()) {
                Text(stringResource(R.string.save_as), style = MaterialTheme.typography.labelLarge)
                formats.forEach { format ->
                    FilledTonalButton(onClick = { onSave(format) }, modifier = Modifier.testTag("save-$format")) {
                        Text(format.uppercase())
                    }
                }
            }
            extra()
        }
    }
}

/** The current context, for sharing. */
@Composable
fun rememberShare(): (String, String, ByteArray) -> Unit {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val writeError = stringResource(R.string.file_unwritable)
    return remember(context, scope, writeError) { { name, mime, bytes ->
        scope.launch {
            try {
                val intent = shareIntent(context, name, mime, bytes)
                context.startActivity(Intent.createChooser(intent, null))
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) {
                android.widget.Toast.makeText(context, writeError + " " + e.localizedMessage,
                    android.widget.Toast.LENGTH_LONG).show()
            }
        }
        Unit
    } }
}

/** The kit accent of a section (the apps of the combined preview take their own app's colour). */
fun kitApp(section: Section): cc.off42.office.ui.theme.KitApp = when (section) {
    Section.DOCUMENTS -> cc.off42.office.ui.theme.KitApp.DOC
    Section.SPREADSHEETS -> cc.off42.office.ui.theme.KitApp.XLS
    Section.PRESENTATIONS -> cc.off42.office.ui.theme.KitApp.PPT
    Section.PDF -> cc.off42.office.ui.theme.KitApp.PDF
    Section.IMAGES -> cc.off42.office.ui.theme.KitApp.IMG
    Section.SCANS -> cc.off42.office.ui.theme.KitApp.SCN
    Section.LABELS -> cc.off42.office.ui.theme.KitApp.LBL
    Section.MAIL, Section.COM, Section.CALENDAR, Section.NOTES -> cc.off42.office.ui.theme.KitApp.DOC
}

/** The document the last Save As wrote (its folder is where the next save starts). */
fun lastSaveUri(context: Context): Uri? =
    context.getSharedPreferences("settings", Context.MODE_PRIVATE).getString("last-save", null)?.let(Uri::parse)

fun rememberLastSave(context: Context, uri: Uri) =
    context.getSharedPreferences("settings", Context.MODE_PRIVATE).edit().putString("last-save", uri.toString()).apply()

/** The folder of the last Save As, as far as its address tells ("Documents", "Downloads", "Google Drive"), or null. */
fun lastSaveFolder(context: Context): String? {
    val uri = lastSaveUri(context) ?: return null
    val authority = uri.authority.orEmpty()
    return when {
        authority == cc.off42.office.DOWNLOADS_AUTHORITY -> context.getString(R.string.place_downloads)
        authority == cc.off42.office.DRIVE_AUTHORITY -> context.getString(R.string.place_drive)
        authority == "com.android.externalstorage.documents" -> runCatching {
            android.provider.DocumentsContract.getDocumentId(uri).substringAfter(':').substringBeforeLast('/', "")
                .substringAfterLast('/').ifEmpty { context.getString(R.string.place_device) }
        }.getOrNull()
        else -> runCatching {
            context.packageManager.resolveContentProvider(authority, 0)?.loadLabel(context.packageManager)?.toString()
        }.getOrNull()
    }
}
