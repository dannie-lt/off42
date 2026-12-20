package cc.off42.office.ui

import cc.off42.office.ui.theme.LocalKit
import cc.off42.office.Section
import androidx.compose.foundation.layout.Spacer
import androidx.compose.ui.unit.sp
import androidx.compose.material3.NavigationDrawerItemDefaults
import androidx.compose.ui.text.TextStyle
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.size
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import cc.off42.office.Off42ViewModel
import cc.off42.office.R
import cc.off42.office.RecentFile
import java.io.File
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.runInterruptible
import kotlinx.coroutines.withContext

/** What a file's ⋮ menu (or the selection bar) asked for; dialogs follow from it. */
sealed interface FileAction {
    data class Rename(val entry: RecentFile) : FileAction
    data class Move(val entries: List<RecentFile>) : FileAction
    data class Delete(val entries: List<RecentFile>) : FileAction
    data class NewFolder(val parent: File) : FileAction
}

/** Copy each source straight to its own path. Two providers can both call a file Report.pdf. */
internal suspend fun shareFiles(context: Context, entries: List<RecentFile>, batch: File): Pair<Intent?, Int> =
    withContext(Dispatchers.IO) {
        val root = File(context.cacheDir, "shared")
        val expiry = System.currentTimeMillis() - 7L * 24 * 60 * 60 * 1000
        root.listFiles()?.filter { it.lastModified() < expiry }?.forEach { it.deleteRecursively() }
        val uris = ArrayList<Uri>()
        val buffer = ByteArray(64 * 1024)
        var mime = "*/*"
        entries.forEachIndexed { index, entry ->
            val directory = File(batch, index.toString())
            try {
                ensureActive()
                val file = runInterruptible {
                    context.contentResolver.openInputStream(Uri.parse(entry.uri))?.use { input ->
                        cc.off42.office.copyAttachment(batch, index, entry.name, input, buffer) { ensureActive() }
                    }
                } ?: return@forEachIndexed
                mime = cc.off42.mobile.mimeType(file.extension)
                uris += FileProvider.getUriForFile(context, "${context.packageName}.files", file)
            } catch (cancel: CancellationException) {
                throw cancel
            } catch (_: Exception) {
                directory.deleteRecursively()
            }
        }
        val intent = when (uris.size) {
            0 -> null
            1 -> Intent(Intent.ACTION_SEND).setType(mime).putExtra(Intent.EXTRA_STREAM, uris.single())
            else -> Intent(Intent.ACTION_SEND_MULTIPLE).setType("*/*").putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
        }
        intent?.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION) to uris.size
    }

/** Reads the files of [entries] and opens the share sheet. */
@Composable
fun rememberShareEntries(viewModel: Off42ViewModel): (List<RecentFile>) -> Unit {
    val context = LocalContext.current
    val unreadable = stringResource(R.string.file_unreadable)
    val scope = rememberCoroutineScope()
    return remember(viewModel, context, scope, unreadable) { { entries ->
        scope.launch {
            val batch = File(File(context.cacheDir, "shared"), UUID.randomUUID().toString())
            var handedOff = false
            try {
                val (intent, count) = shareFiles(context, entries, batch)
                if (count < entries.size) viewModel.notify(unreadable, true)
                if (intent != null) {
                    context.startActivity(Intent.createChooser(intent, null))
                    handedOff = true
                }
            } catch (cancel: CancellationException) {
                throw cancel
            } catch (e: Exception) {
                viewModel.notify(e.message ?: e.toString(), true)
            } finally {
                // Cancellation can also arrive while switching back to the main thread.
                if (!handedOff) withContext(NonCancellable + Dispatchers.IO) { batch.deleteRecursively() }
            }
        }
    } }
}

/** Picture formats whose provenance the file sheet reads. */
internal val PROVENANCE_IMAGES = setOf("png", "jpg", "jpeg", "webp", "tif", "tiff", "heic", "heif", "avif", "gif")

/**
 * A file's sheet from ⋮ (canvas FilesActions): the name and where/when, quick actions Share, Star, Copy, Rename,
 * then Open in another app, Move, Remove from Recent, and Delete (red, last). Rename and Delete appear when the
 * file's place allows them (the app's own files always; providers by their flags).
 */
@Composable
fun FileSheet(viewModel: Off42ViewModel, entry: RecentFile, section: Section, inRecent: Boolean, onDismiss: () -> Unit,
              onAction: (FileAction) -> Unit, share: (List<RecentFile>) -> Unit) {
    val context = LocalContext.current
    val unreadable = stringResource(R.string.file_unreadable)
    val uri = remember(entry.uri) { Uri.parse(entry.uri) }
    val local = remember(uri) { viewModel.localFileAbilities(uri) }
    var provider by remember(uri) { mutableStateOf(false to false) }
    if (local == null) LaunchedEffect(uri) { provider = viewModel.providerFileAbilities(uri) }
    val abilities = local ?: provider
    fun then(action: () -> Unit) { onDismiss(); action() }
    val kit = cc.off42.office.ui.theme.LocalKit.current
    KitSheet(entry.name, "file-menu", onDismiss) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            TypeBadge(entry.name)
            Text(listOfNotNull(formatName(entry.name.substringAfterLast('.', "")), locationName(entry.location), relativeDate(entry.opened))
                .joinToString(" · "), fontSize = 13.sp, color = kit.sub)
        }
        KitQuickActions(listOfNotNull(
            KitAction("share", stringResource(R.string.share), "file-share") { then { share(listOf(entry)) } },
            KitAction("star", stringResource(if (entry.pinned) R.string.recent_unpin else R.string.recent_pin), "recent-pin") {
                then { viewModel.pin(entry, !entry.pinned) }
            },
            KitAction("duplicate", stringResource(R.string.file_copy), "file-copy") { then { viewModel.copy(entry) } },
            KitAction("rename", stringResource(R.string.file_rename), "file-rename", enabled = abilities.first) {
                then { onAction(FileAction.Rename(entry)) }
            },
        ))
        // A picture's provenance (AI generated, camera, edited) as a row; tapping it opens the picture.
        if (entry.name.substringAfterLast('.', "").lowercase() in PROVENANCE_IMAGES) {
            val provenance = rememberEntryProvenance(entry)
            provenanceBadgeLook(provenance)?.let { look ->
                val signature = when (provenance?.signature) {
                    cc.off42.mobile.ProvenanceSignature.VALID -> stringResource(R.string.prov_signature_valid_by, provenance.signer.ifBlank { provenance.organisation })
                    cc.off42.mobile.ProvenanceSignature.UNVERIFIED -> stringResource(R.string.prov_signature_unverified)
                    cc.off42.mobile.ProvenanceSignature.INVALID -> stringResource(R.string.prov_signature_invalid)
                    else -> null
                }
                KitSheetRow(look.icon, look.text, "file-provenance", subtitle = signature, danger = look.broken) {
                    then { viewModel.openRecent(entry) }
                }
            }
        }
        KitSheetRow("external", stringResource(R.string.open_elsewhere), "file-open-elsewhere") {
            then { viewElsewhere(context, uri) { viewModel.notify(unreadable, true) } }
        }
        KitSheetRow("folder", stringResource(R.string.file_move), "file-move") { then { onAction(FileAction.Move(listOf(entry))) } }
        if (inRecent) KitSheetRow("close", stringResource(R.string.recent_remove), "recent-remove") { then { viewModel.forget(entry) } }
        if (abilities.second) KitSheetRow("trash", stringResource(R.string.file_delete), "file-delete", danger = true) {
            then { onAction(FileAction.Delete(listOf(entry))) }
        }
    }
}

/** The dialogs of [action]: a name field (rename, new folder), the folder to move into, or the delete question. */
@Composable
fun FileActionDialog(viewModel: Off42ViewModel, action: FileAction, onDone: () -> Unit) {
    when (action) {
        is FileAction.Rename -> NameDialog(stringResource(R.string.file_rename), action.entry.name,
            selectStem = true, onDismiss = onDone) { viewModel.rename(action.entry, it); onDone() }
        is FileAction.NewFolder -> NameDialog(stringResource(R.string.folder_new), "", selectStem = false, onDismiss = onDone) {
            viewModel.newFolder(action.parent, it); onDone()
        }
        is FileAction.Delete -> AlertDialog(onDismissRequest = onDone,
            title = { Text(if (action.entries.size == 1) stringResource(R.string.file_delete_one, action.entries[0].name)
                else stringResource(R.string.file_delete_many, action.entries.size)) },
            text = { Text(stringResource(R.string.file_delete_note)) },
            confirmButton = {
                TextButton(onClick = { viewModel.delete(action.entries); onDone() }, modifier = Modifier.testTag("file-delete-confirm")) {
                    Text(stringResource(R.string.file_delete), color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = { TextButton(onClick = onDone) { Text(stringResource(R.string.cancel)) } })
        is FileAction.Move -> {
            val root = viewModel.filesRoot
            val folders = remember(viewModel.filesVersion) {
                (listOf(root) + root.walkTopDown().filter { it.isDirectory && it != root && !it.name.startsWith(".") }.toList().sortedBy { it.path.lowercase() })
            }
            AlertDialog(onDismissRequest = onDone, title = { Text(stringResource(R.string.file_move)) },
                text = {
                    Column(Modifier.verticalScroll(rememberScrollState())) {
                        folders.forEach { folder ->
                            val label = if (folder == root) stringResource(R.string.place_device) else folder.relativeTo(root).path
                            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable {
                                action.entries.forEach { viewModel.moveInto(it, folder) }
                                onDone()
                            }.testTag("move-to-${folder.relativeTo(root).path}"), verticalAlignment = Alignment.CenterVertically) {
                                Icon(SuiteIcons.named("folder"), null)
                                Text(label, Modifier.padding(start = 12.dp))
                            }
                        }
                    }
                },
                confirmButton = {}, dismissButton = { TextButton(onClick = onDone) { Text(stringResource(R.string.cancel)) } })
        }
    }
}

@Composable
private fun NameDialog(title: String, initial: String, selectStem: Boolean, onDismiss: () -> Unit, onConfirm: (String) -> Unit) {
    val stem = if (selectStem) initial.substringBeforeLast('.', initial).length else initial.length
    var value by remember { mutableStateOf(TextFieldValue(initial, TextRange(0, stem))) }
    AlertDialog(onDismissRequest = onDismiss, title = { Text(title) },
        text = { OutlinedTextField(value, { value = it }, singleLine = true, modifier = Modifier.fillMaxWidth().testTag("name-field")) },
        confirmButton = {
            TextButton(onClick = { onConfirm(value.text) }, enabled = value.text.isNotBlank(), modifier = Modifier.testTag("name-confirm")) {
                Text(stringResource(R.string.done))
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } })
}

