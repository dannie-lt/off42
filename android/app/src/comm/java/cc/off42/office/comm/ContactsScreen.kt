package cc.off42.office.comm

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import cc.off42.mobile.ContactEntry
import cc.off42.mobile.ContactVCardVersion
import cc.off42.office.R
import cc.off42.office.ui.KitAppBar
import cc.off42.office.ui.KitFab
import cc.off42.office.ui.KitField
import cc.off42.office.ui.KitIconButton
import cc.off42.office.ui.KitMenu
import cc.off42.office.ui.KitMenuItem
import cc.off42.office.ui.KitOption
import cc.off42.office.ui.KitQuickActions
import cc.off42.office.ui.KitAction
import cc.off42.office.ui.KitSearchBar
import cc.off42.office.ui.KitSheet
import cc.off42.office.ui.KitSheetRow
import cc.off42.office.ui.KitSwitch
import cc.off42.office.ui.theme.LocalKit
import kotlinx.coroutines.launch

private fun contactsGranted(context: Context) =
    ContextCompat.checkSelfPermission(context, Manifest.permission.READ_CONTACTS) == PackageManager.PERMISSION_GRANTED

/**
 * The shared contacts (contacts42-core) of the mail, calls and calendar screens: list, search, a card editor, vCard
 * import and export, and optional sync with the phone's Contacts (permission asked only when turned on). The address
 * book is never uploaded.
 */
@Composable
fun ContactsScreen() {
    val context = LocalContext.current
    val resources = androidx.compose.ui.platform.LocalResources.current
    val toast = LocalCommToast.current
    val scope = rememberCoroutineScope()
    val openMenu = LocalCommMenu.current
    var version by remember { mutableIntStateOf(0) }
    var query by rememberSaveable { mutableStateOf("") }
    var searching by rememberSaveable { mutableStateOf(false) }
    var contacts by remember { mutableStateOf<List<ContactEntry>>(emptyList()) }
    var editing by remember { mutableStateOf<ContactEntry?>(null) }
    var menu by remember { mutableStateOf(false) }
    var settings by remember { mutableStateOf(false) }
    var syncOn by remember { mutableStateOf(false) }
    var exportBytes by remember { mutableStateOf<ByteArray?>(null) }

    fun reload() { version++ }
    suspend fun syncNow() {
        runCatching { io { Comm.contacts.syncFromSystem(SystemContacts(context)) } }
            .onSuccess { toast(resources.getString(R.string.com_contacts_updated)) }
            .onFailure { toast(it.commText(context)) }
        reload()
    }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { granted ->
        if (granted[Manifest.permission.READ_CONTACTS] == true) scope.launch {
            io { Comm.contacts.setSyncEnabled(true) }
            syncOn = true
            syncNow()
        } else toast(resources.getString(R.string.com_contacts_denied))
    }
    LaunchedEffect(version, query) {
        contacts = runCatching { io { if (query.isBlank()) Comm.contacts.contacts() else Comm.contacts.search(query) } }
            .getOrElse { toast(it.commText(context)); emptyList() }.sortedBy { it.name.lowercase() }
    }
    LaunchedEffect(Unit) {
        syncOn = runCatching { io { Comm.contacts.syncEnabled() } }.getOrDefault(false)
        if (syncOn && contactsGranted(context)) syncNow()
    }
    val pickers = rememberPickers(onOpen = { uris ->
        scope.launch {
            var added = 0L
            for (uri in uris) runCatching {
                val (_, bytes) = io { readUri(context, uri) }
                val r = io { Comm.contacts.importFile(bytes) }
                added += (r.added + r.updated).toLong()
            }.onFailure { toast(it.commText(context)) }
            toast(if (added == 0L) resources.getString(R.string.com_vcard_none) else resources.getString(R.string.com_vcard_imported, added))
            reload()
        }
    }, bytesForCreate = { exportBytes })

    Column(Modifier.fillMaxSize()) {
        if (searching) {
            KitSearchBar(query, { query = it }, stringResource(R.string.eml_search_contacts), onBack = { searching = false; query = "" },
                fieldTag = "contacts-search")
        } else {
            KitAppBar(stringResource(R.string.eml_contacts), stringResource(R.string.eml_contacts_one_book), navIcon = commNavIcon(),
                navLabel = stringResource(R.string.menu), navTag = "comm-menu", onNav = { openMenu?.invoke() }, titleTag = "contacts-title") {
                KitIconButton("search", stringResource(R.string.eml_search_contacts), "contacts-search-open", { searching = true })
                Box {
                    KitIconButton("more", stringResource(R.string.more_options), "contacts-more", { menu = true })
                    KitMenu(menu, { menu = false }) {
                        KitMenuItem("download", stringResource(R.string.com_vcard_import), "contacts-import") {
                            menu = false; pickers.openMany(arrayOf("text/vcard", "text/x-vcard", "text/directory", "text/csv", "text/comma-separated-values", "application/octet-stream"))
                        }
                        KitMenuItem("upload", stringResource(R.string.com_vcard_export_all), "contacts-export") {
                            menu = false
                            exportBytes = Comm.contacts.exportVcard(emptyList(), ContactVCardVersion.V3).toByteArray()
                            pickers.create("Contacts.vcf", "text/vcard")
                        }
                        KitMenuItem("settings", stringResource(R.string.eml_settings), "contacts-settings") { menu = false; settings = true }
                    }
                }
            }
        }
        Box(Modifier.weight(1f)) {
            if (contacts.isEmpty()) CommEmpty("person", stringResource(R.string.eml_no_contacts_yet), stringResource(R.string.eml_contact_appears_note), tag = "contacts-empty")
            else LazyColumn(Modifier.fillMaxSize().testTag("contacts-list"), contentPadding = cc.off42.office.ui.KitFabClearance) {
                items(contacts, key = { it.id }) { c ->
                    CommRow(c.name.ifEmpty { c.email.ifEmpty { c.phone } }, "contact-${c.id}",
                        detail = listOf(c.email, c.phone, c.company).filter { it.isNotBlank() }.joinToString(" · "),
                        meta = if (c.source == "system") stringResource(R.string.eml_source_system) else null,
                        leading = { Avatar(c.name.ifEmpty { c.email }) }) { editing = c }
                }
            }
            KitFab("plus", stringResource(R.string.eml_add_contact), "contacts-add", { editing = contactEntry() },
                Modifier.align(Alignment.BottomEnd).padding(16.dp))
        }
    }
    editing?.let { c ->
        ContactSheet(c, onDismiss = { editing = null }, onSave = { saved ->
            scope.launch {
                runCatching { io {
                    if (syncOn && saved.systemId.isNotEmpty() && contactsGranted(context)) Comm.contacts.saveUserEdit(SystemContacts(context), saved)
                    else Comm.contacts.upsert(saved)
                } }.onFailure { toast(it.commText(context)) }
                editing = null
                reload()
            }
        }, onDelete = {
            scope.launch {
                runCatching { io { Comm.contacts.delete(c.id) } }.onFailure { toast(it.commText(context)) }
                editing = null
                reload()
            }
        })
    }
    if (settings) KitSheet(stringResource(R.string.eml_settings), "contacts-settings-sheet", { settings = false }) {
        KitOption(stringResource(R.string.com_sync_device_contacts), stringResource(R.string.com_sync_device_contacts_detail), "contacts-sync-option") {
            KitSwitch(syncOn, "contacts-sync") { on ->
                if (on) {
                    if (contactsGranted(context)) scope.launch { io { Comm.contacts.setSyncEnabled(true) }; syncOn = true; syncNow() }
                    else permission.launch(arrayOf(Manifest.permission.READ_CONTACTS, Manifest.permission.WRITE_CONTACTS))
                } else scope.launch { io { Comm.contacts.setSyncEnabled(false) }; syncOn = false }
            }
        }
        if (syncOn) KitSheetRow("refresh", stringResource(R.string.cal_sync_now), "contacts-sync-now") { scope.launch { syncNow() } }
    }
}

/** A contact card: quick actions (write, call, phone) and the fields. */
@Composable
private fun ContactSheet(c: ContactEntry, onDismiss: () -> Unit, onSave: (ContactEntry) -> Unit, onDelete: () -> Unit) {
    val context = LocalContext.current
    var edit by remember(c.id) { mutableStateOf(c) }
    KitSheet(c.name.ifEmpty { stringResource(R.string.eml_new_contact) }, "contact-sheet", onDismiss,
        primary = stringResource(R.string.eml_save) to { onSave(edit) },
        primaryEnabled = edit.name.isNotBlank() || edit.email.isNotBlank() || edit.phone.isNotBlank()) {
        if (c.id.isNotEmpty()) {
            val actions = buildList {
                if (c.email.isNotBlank()) add(KitAction("envelope", stringResource(R.string.eml_write), "contact-write") {
                    if (CommApp.MAIL in commApps) {
                        CommIntents.mailto = Uri.parse("mailto:" + Uri.encode(c.email))
                        cc.off42.office.CommNavigation.current = CommApp.MAIL.key
                    } else openExternal(context, Intent(Intent.ACTION_SENDTO, Uri.parse("mailto:" + c.email)))
                })
                if (c.registeredUserId.isNotBlank() && CommApp.CALLS in commApps) add(KitAction("camera", stringResource(R.string.com_video_call), "contact-call") {
                    CommIntents.callRoom = "user:" + c.registeredUserId + "\u001f" + c.name
                    cc.off42.office.CommNavigation.current = CommApp.CALLS.key
                })
                if (c.phone.isNotBlank()) add(KitAction("phone", stringResource(R.string.eml_phone), "contact-dial") {
                    openExternal(context, Intent(Intent.ACTION_DIAL, Uri.parse("tel:" + Uri.encode(c.phone))))
                })
            }
            if (actions.isNotEmpty()) KitQuickActions(actions)
        }
        KitField(edit.name, { edit = edit.copy(name = it) }, "contact-name", stringResource(R.string.eml_name))
        KitField(edit.email, { edit = edit.copy(email = it) }, "contact-email", stringResource(R.string.eml_email),
            keyboard = KeyboardOptions(keyboardType = KeyboardType.Email))
        KitField(edit.phone, { edit = edit.copy(phone = it) }, "contact-phone", stringResource(R.string.eml_phone),
            keyboard = KeyboardOptions(keyboardType = KeyboardType.Phone))
        KitField(edit.company, { edit = edit.copy(company = it) }, "contact-company", stringResource(R.string.eml_company))
        KitField(edit.dnccId, { edit = edit.copy(dnccId = it) }, "contact-dncc", stringResource(R.string.comm_dannie_id))
        KitField(edit.note, { edit = edit.copy(note = it) }, "contact-note", stringResource(R.string.cal_notes), singleLine = false)
        Text(stringResource(R.string.com_contact_on_device), fontSize = 12.sp, color = LocalKit.current.sub)
        if (c.id.isNotEmpty()) KitSheetRow("trash", stringResource(R.string.eml_delete_contact), "contact-delete", danger = true, onClick = onDelete)
    }
}
