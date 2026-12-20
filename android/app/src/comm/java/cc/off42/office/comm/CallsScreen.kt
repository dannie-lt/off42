package cc.off42.office.comm

import android.content.Intent
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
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
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.FileProvider
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.viewmodel.compose.viewModel
import cc.off42.mobile.CallsDeliveryStatus
import cc.off42.mobile.CallsMessage
import cc.off42.mobile.CallsPersonRef
import cc.off42.mobile.CallsReportReason
import cc.off42.mobile.CallsRoom
import cc.off42.mobile.CallsRoomKind
import cc.off42.mobile.CallsSignInAction
import cc.off42.mobile.callsReportEmail
import cc.off42.mobile.callsReportReasons
import cc.off42.mobile.callsTermsUrl
import cc.off42.mobile.callsTermsVersion
import cc.off42.office.R
import cc.off42.office.ui.KitAction
import cc.off42.office.ui.KitAppBar
import cc.off42.office.ui.KitChoices
import cc.off42.office.ui.KitFab
import cc.off42.office.ui.KitField
import cc.off42.office.ui.KitIconButton
import cc.off42.office.ui.KitLabel
import cc.off42.office.ui.KitMenu
import cc.off42.office.ui.KitMenuDivider
import cc.off42.office.ui.KitMenuItem
import cc.off42.office.ui.KitOption
import cc.off42.office.ui.KitPrimaryButton
import cc.off42.office.ui.KitQuickActions
import cc.off42.office.ui.KitSecondaryButton
import cc.off42.office.ui.KitSheet
import cc.off42.office.ui.KitSheetRow
import cc.off42.office.ui.theme.LocalKit
import java.io.File
import java.util.Locale
import kotlinx.coroutines.launch

private val reactions = listOf("👍", "❤️", "😂", "😮", "😢", "🙏")

/** Who is being reported, and which message (if any). */
private data class ReportTarget(val person: CallsPersonRef, val message: CallsMessage?)

/**
 * COM42: chats and calls. Rooms (meetings by link, direct chats with Dannie ID accounts, Saved Messages), the chat
 * of a room with replies, reactions, files up to 8 MB, receipts and deletion, calls in the relay's call page,
 * Report… and Block, the terms gate, and the Dannie ID (browser sign-in, Account & contacts, account deletion).
 */
@Composable
fun CallsScreen(model: CallsModel = viewModel()) {
    val context = LocalContext.current
    val resources = androidx.compose.ui.platform.LocalResources.current
    val toast = LocalCommToast.current
    val wide = LocalCommWide.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(model.toast) { model.toast?.let { toast(it); model.toast = null } }
    DisposableEffect(lifecycle) {
        val observer = LifecycleEventObserver { _, e ->
            when (e) {
                Lifecycle.Event.ON_START -> model.startPolling()
                Lifecycle.Event.ON_STOP -> model.stopPolling()
                else -> {}
            }
        }
        lifecycle.addObserver(observer)
        if (lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) model.startPolling()
        onDispose { lifecycle.removeObserver(observer); model.stopPolling() }
    }
    // Intents: join links, calls from contacts, the incoming-call notification.
    LaunchedEffect(CommIntents.join, CommIntents.callRoom, CommIntents.incomingCall) {
        CommIntents.join?.let { model.join(it); CommIntents.join = null }
        CommIntents.callRoom?.let { target ->
            CommIntents.callRoom = null
            val (userId, name) = target.removePrefix("user:").split('\u001f').let { it[0] to it.getOrElse(1) { "" } }
            runCatching {
                val r = io { Comm.calls.openDirectChat(userId, name, "") }
                model.reload().join()
                model.openRoom(r.id).join()
                model.startCall(r, false, null)
            }.onFailure { toast(it.commText(context)) }
        }
        CommIntents.incomingCall?.let { ring ->
            CommIntents.incomingCall = null
            CallRing.decode(ring)?.let { r ->
                val event = model.incoming?.takeIf { it.id == r.callId }
                if (event != null) model.answer(event) else model.join(r.roomSlug, thenCall = true)
            }
        }
    }

    val call = model.call
    if (call != null) {
        CallWebScreen(model, call)
        return
    }
    model.incoming?.let { e ->
        AlertDialog(onDismissRequest = {}, title = { Text(stringResource(if (e.audioOnly) R.string.com_incoming_voice else R.string.com_incoming_video)) },
            text = { Text(e.fromName, fontSize = 18.sp) },
            confirmButton = { TextButton({ model.answer(e) }, Modifier.testTag("incoming-answer")) { Text(stringResource(R.string.com_answer)) } },
            dismissButton = {
                Row {
                    TextButton({ model.decline(e, resources.getString(R.string.com_busy_reply)) }) { Text(stringResource(R.string.com_busy)) }
                    TextButton({ model.decline(e) }, Modifier.testTag("incoming-decline")) { Text(stringResource(R.string.com_decline)) }
                }
            })
    }
    if (model.termsAsk) TermsSheet(model)
    if (model.signingIn) AlertDialog(onDismissRequest = {}, title = { Text(stringResource(R.string.com_sign_in)) },
        text = { Column { Text(stringResource(R.string.comm_sign_in_browser)); LinearProgressIndicator(Modifier.fillMaxWidth().padding(top = 12.dp)) } },
        confirmButton = { TextButton({ model.cancelSignIn() }, Modifier.testTag("sign-in-cancel")) { Text(stringResource(R.string.cancel)) } })

    val room = model.room
    if (!wide && room != null) {
        BackHandler { model.openRoom(null) }
        ChatScreen(model, room)
        return
    }
    Row(Modifier.fillMaxSize()) {
        Box(Modifier.then(if (wide) Modifier.width(380.dp) else Modifier.weight(1f)).fillMaxHeight()) { RoomList(model) }
        if (wide) {
            VerticalDivider(color = LocalKit.current.line)
            Box(Modifier.weight(1f).fillMaxHeight()) {
                if (room != null) ChatScreen(model, room)
                else CommEmpty("chat", stringResource(R.string.com_no_chats), stringResource(R.string.com_no_chats_detail))
            }
        }
    }
}

@Composable
private fun RoomList(model: CallsModel) {
    val context = LocalContext.current
    val openMenu = LocalCommMenu.current
    var menu by remember { mutableStateOf(false) }
    var newSheet by remember { mutableStateOf(false) }
    var joinSheet by remember { mutableStateOf(false) }
    var settings by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize()) {
        KitAppBar(stringResource(R.string.com_chats), model.profile?.let { it.displayName.ifEmpty { it.dnccId } },
            navIcon = commNavIcon(), navLabel = stringResource(R.string.menu), navTag = "comm-menu", onNav = { openMenu?.invoke() }, titleTag = "calls-title") {
            KitIconButton("link", stringResource(R.string.com_join_by_link), "calls-join", { joinSheet = true })
            Box {
                KitIconButton("more", stringResource(R.string.more_options), "calls-more", { menu = true })
                KitMenu(menu, { menu = false }) {
                    KitMenuItem("star", stringResource(R.string.com_saved_messages), "calls-saved") { menu = false; model.savedMessages() }
                    KitMenuItem("settings", stringResource(R.string.com_settings), "calls-settings") { menu = false; settings = true }
                }
            }
        }
        if (!model.signedIn) {
            Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(stringResource(R.string.com_account_note), fontSize = 13.sp, color = LocalKit.current.sub)
                KitSecondaryButton(stringResource(R.string.com_sign_in), "calls-sign-in", { model.signIn(CallsSignInAction.SIGN_IN, context) })
            }
            HorizontalDivider(color = LocalKit.current.line)
        }
        Box(Modifier.weight(1f)) {
            if (model.rooms.isEmpty()) {
                CommEmpty("chat", stringResource(R.string.com_no_chats), stringResource(R.string.com_no_chats_detail), tag = "calls-empty")
            } else LazyColumn(Modifier.fillMaxSize().testTag("calls-rooms"), contentPadding = cc.off42.office.ui.KitFabClearance) {
                items(model.rooms, key = { it.id }) { r ->
                    val online = r.peerUserId?.let { model.presence[it] }
                    CommRow(r.title.ifEmpty { r.slug }, "room-${r.slug}", detail = r.lastMessagePreview,
                        subtitle = when {
                            r.kind == CallsRoomKind.SAVED -> stringResource(R.string.com_saved_messages_detail)
                            r.peerUserId != null && model.blocked.any { it.id == r.peerUserId } -> stringResource(R.string.com_blocked_tag)
                            online == true -> stringResource(R.string.com_online)
                            online == false -> stringResource(R.string.com_offline)
                            else -> null
                        },
                        meta = if (r.unreadCount > 0) r.unreadCount.toString() else null, bold = r.unreadCount > 0,
                        selected = model.roomId == r.id, leading = { Avatar(r.title.ifEmpty { "#" }) }) { model.openRoom(r.id) }
                }
            }
            KitFab("plus", stringResource(R.string.com_new_chat_or_call), "calls-new", { newSheet = true },
                Modifier.align(Alignment.BottomEnd).padding(16.dp))
        }
    }
    if (newSheet) NewSheet(model) { newSheet = false }
    if (joinSheet) JoinSheet(model) { joinSheet = false }
    if (settings) CallsSettings(model) { settings = false }
}

/** + : a meeting by link (with video or voice only), or a chat/call with a contact who has a Dannie ID. */
@Composable
private fun NewSheet(model: CallsModel, onDismiss: () -> Unit) {
    val scope = rememberCoroutineScope()
    val toast = LocalCommToast.current
    val context = LocalContext.current
    var title by remember { mutableStateOf("") }
    var people by remember { mutableStateOf(emptyList<cc.off42.mobile.ContactEntry>()) }
    LaunchedEffect(Unit) { people = runCatching { io { Comm.contacts.contacts().filter { it.registeredUserId.isNotEmpty() } } }.getOrDefault(emptyList()) }
    KitSheet(stringResource(R.string.com_new_chat_or_call), "calls-new-sheet", onDismiss) {
        KitField(title, { title = it }, "meeting-title", stringResource(R.string.com_room_name))
        Text(stringResource(R.string.com_meeting_note), fontSize = 12.sp, color = LocalKit.current.sub)
        KitSheetRow("camera", stringResource(R.string.com_new_call_by_link), "new-video-meeting") { onDismiss(); model.newMeeting(title, false, true) }
        KitSheetRow("phone", stringResource(R.string.com_new_voice_call_by_link), "new-voice-meeting") { onDismiss(); model.newMeeting(title, true, true) }
        KitSheetRow("chat", stringResource(R.string.com_new_meeting), "new-meeting-chat") { onDismiss(); model.newMeeting(title, false, false) }
        if (model.signedIn) {
            var byId by remember { mutableStateOf(false) }
            var dncc by remember { mutableStateOf("") }
            KitSheetRow("person", stringResource(R.string.comm_add_by_id), "new-by-id") { byId = !byId }
            if (byId) {
                KitField(dncc, { dncc = it; model.found = null }, "lookup-id", stringResource(R.string.comm_add_by_id_hint))
                KitSecondaryButton(stringResource(R.string.comm_find), "lookup-find", { model.lookup(dncc) },
                    enabled = dncc.isNotBlank() && !model.lookingUp)
                model.found?.let { f ->
                    KitSheetRow("chat", f.displayName.ifEmpty { f.dnccId }, "lookup-result",
                        subtitle = f.dnccId + if (f.online) " · " + stringResource(R.string.com_online) else "") {
                        onDismiss(); model.chatWith(f)
                    }
                }
            }
        }
        if (people.isNotEmpty()) {
            KitLabel(stringResource(R.string.com_contacts))
            people.forEach { c ->
                KitSheetRow("person", c.name.ifEmpty { c.dnccId }, "new-chat-${c.id}", subtitle = c.dnccId.ifEmpty { null }) {
                    scope.launch {
                        runCatching {
                            val r = io { Comm.calls.openDirectChat(c.registeredUserId, c.name, "") }
                            model.reload().join(); model.openRoom(r.id)
                        }.onFailure { toast(it.commText(context)) }
                        onDismiss()
                    }
                }
            }
        } else Text(stringResource(R.string.com_add_contact_detail), fontSize = 12.sp, color = LocalKit.current.sub)
    }
}

@Composable
private fun JoinSheet(model: CallsModel, onDismiss: () -> Unit) {
    var link by remember { mutableStateOf("") }
    KitSheet(stringResource(R.string.com_join_by_link), "join-sheet", onDismiss, primary = stringResource(R.string.com_join) to {
        onDismiss(); model.join(link)
    }, primaryEnabled = cc.off42.mobile.callsParseInviteSlug(link.trim()) != null) {
        KitField(link, { link = it }, "join-link", stringResource(R.string.com_link_placeholder))
    }
}

/** Settings: name, Dannie ID (Account & contacts, sign out, delete), blocked people, terms of use. */
@Composable
private fun CallsSettings(model: CallsModel, onDismiss: () -> Unit) {
    val context = LocalContext.current
    var name by remember { mutableStateOf(model.displayName()) }
    var deleting by remember { mutableStateOf(false) }
    KitSheet(stringResource(R.string.com_settings), "calls-settings-sheet", onDismiss) {
        KitLabel(stringResource(R.string.com_your_name))
        KitField(name, { name = it; model.setDisplayName(it) }, "calls-name", stringResource(R.string.com_your_name))
        Text(stringResource(R.string.com_your_name_detail), fontSize = 12.sp, color = LocalKit.current.sub)
        HorizontalDivider(color = LocalKit.current.line)
        KitLabel(stringResource(R.string.com_account))
        val p = model.profile
        if (p == null || p.userId.isEmpty()) {
            Text(stringResource(R.string.com_account_detail), fontSize = 13.sp, color = LocalKit.current.sub)
            KitPrimaryButton(stringResource(R.string.com_sign_in), "settings-sign-in", { model.signIn(CallsSignInAction.SIGN_IN, context) })
        } else {
            KitSheetRow("person", p.displayName.ifEmpty { p.dnccId }, "settings-profile", subtitle = p.dnccId) {}
            KitSheetRow("shield", stringResource(R.string.com_account_contacts), "settings-account-contacts") {
                model.signIn(CallsSignInAction.ACCOUNT_CONTACTS, context)
            }
            KitSheetRow("back", stringResource(R.string.com_sign_out), "settings-sign-out") { model.signOut() }
            KitSheetRow("trash", stringResource(R.string.com_delete_account), "settings-delete-account", danger = true) { deleting = true }
        }
        HorizontalDivider(color = LocalKit.current.line)
        KitLabel(stringResource(R.string.com_blocked_people))
        if (model.blocked.isEmpty()) Text(stringResource(R.string.com_blocked_none), fontSize = 13.sp, color = LocalKit.current.sub)
        model.blocked.forEach { b ->
            KitSheetRow("person", b.name.ifEmpty { b.id }, "blocked-${b.key}",
                subtitle = b.roomSlug?.let { stringResource(R.string.com_blocked_guest_in, it) },
                trailing = { TextButton({ model.unblock(b) }, Modifier.testTag("unblock-${b.key}")) { Text(stringResource(R.string.com_unblock)) } }) {}
        }
        HorizontalDivider(color = LocalKit.current.line)
        KitLabel(stringResource(R.string.com_terms_section))
        val accepted = remember { runCatching { Comm.safety.termsAccepted() }.getOrNull() }
        Text(if (accepted != null) stringResource(R.string.com_terms_accepted, accepted.version,
            android.text.format.DateUtils.formatDateTime(context, accepted.acceptedAtMs, android.text.format.DateUtils.FORMAT_SHOW_DATE))
            else stringResource(R.string.com_terms_not_accepted), fontSize = 13.sp, color = LocalKit.current.sub, modifier = Modifier.testTag("terms-state"))
        KitSheetRow("globe", stringResource(R.string.com_terms_read), "terms-read") { openUrl(context, callsTermsUrl(Locale.getDefault().language)) }
    }
    if (deleting) AlertDialog(onDismissRequest = { deleting = false }, title = { Text(stringResource(R.string.com_delete_account)) },
        text = { Text(stringResource(R.string.com_delete_account_detail)) },
        confirmButton = { TextButton({ deleting = false; model.signIn(CallsSignInAction.DELETE_ACCOUNT, context) }, Modifier.testTag("delete-account-continue")) {
            Text(stringResource(R.string.com_delete)) } },
        dismissButton = { TextButton({ deleting = false }) { Text(stringResource(R.string.cancel)) } })
}

/** The terms of use, before the first message, file, call or join (also for guests without an account). */
@Composable
private fun TermsSheet(model: CallsModel) {
    val context = LocalContext.current
    val changed = remember { runCatching { Comm.safety.termsAcceptedOlderVersion() }.getOrDefault(false) }
    KitSheet(stringResource(R.string.com_terms_title), "terms-sheet", { model.declineTerms() },
        primary = stringResource(R.string.com_terms_agree) to { model.acceptTerms() }) {
        Text(stringResource(if (changed) R.string.com_terms_changed else R.string.com_terms_intro), fontSize = 14.sp)
        listOf(stringResource(R.string.com_terms_age), stringResource(R.string.com_terms_rules), stringResource(R.string.com_terms_responsibility),
            stringResource(R.string.com_terms_report, callsReportEmail()), stringResource(R.string.com_terms_block)).forEach {
            Text("• $it", fontSize = 13.sp, color = LocalKit.current.sub)
        }
        Text(callsTermsVersion(), fontSize = 12.sp, color = LocalKit.current.dim)
        KitSheetRow("globe", stringResource(R.string.com_terms_read), "terms-open") { openUrl(context, callsTermsUrl(Locale.getDefault().language)) }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ChatScreen(model: CallsModel, room: CallsRoom) {
    val context = LocalContext.current
    val resources = androidx.compose.ui.platform.LocalResources.current
    val kit = LocalKit.current
    val scope = rememberCoroutineScope()
    var text by rememberSaveable(room.id) { mutableStateOf("") }
    var menu by remember { mutableStateOf(false) }
    var selected by remember { mutableStateOf<CallsMessage?>(null) }
    var report by remember { mutableStateOf<ReportTarget?>(null) }
    var blocking by remember { mutableStateOf<CallsPersonRef?>(null) }
    var exportText by remember { mutableStateOf<String?>(null) }
    var details by remember { mutableStateOf(false) }
    if (details) RoomDetailsSheet(model, room) { details = false }
    val listState = rememberLazyListState()
    val pickers = rememberPickers(onOpen = { uris -> uris.firstOrNull()?.let { model.sendFile(it) } }, bytesForCreate = { exportText?.toByteArray() })
    LaunchedEffect(model.messages.size) { if (model.messages.isNotEmpty()) listState.animateScrollToItem(model.messages.size - 1) }
    val person = model.roomPerson(room)
    Column(Modifier.fillMaxSize().imePadding()) {
        KitAppBar(room.title.ifEmpty { room.slug }, when {
            model.activePeers > 0 -> stringResource(R.string.com_call_in_progress, model.activePeers)
            room.peerUserId != null && model.presence[room.peerUserId] == true -> stringResource(R.string.com_online)
            else -> null
        }, navIcon = if (LocalCommWide.current) null else "back", navLabel = stringResource(R.string.back), navTag = "chat-back",
            onNav = { model.openRoom(null) }, titleTag = "chat-title") {
            if (room.kind != CallsRoomKind.SAVED) {
                KitIconButton("phone", stringResource(R.string.com_voice_call), "chat-voice-call", { model.startCall(room, true, null) })
                KitIconButton("camera", stringResource(R.string.com_video_call), "chat-video-call", { model.startCall(room, false, null) })
            }
            Box {
                KitIconButton("more", stringResource(R.string.more_options), "chat-more", { menu = true })
                KitMenu(menu, { menu = false }) {
                    if (room.kind != CallsRoomKind.SAVED && room.kind != CallsRoomKind.DIRECT) {
                        KitMenuItem("link", stringResource(R.string.com_copy_link), "chat-copy-link") {
                            menu = false
                            model.inviteLink(room.id)?.let { model.copy(it); model.toast = resources.getString(R.string.com_link_copied, it) }
                        }
                        KitMenuItem("share", stringResource(R.string.com_send_meeting_link), "chat-share-link") {
                            menu = false
                            model.inviteLink(room.id)?.let { link ->
                                openExternal(context, Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain")
                                    .putExtra(Intent.EXTRA_TEXT, resources.getString(R.string.com_meeting_invite_text) + "\n" + link), null))
                            }
                        }
                    }
                    KitMenuItem("upload", stringResource(R.string.com_export_text), "chat-export") {
                        menu = false
                        exportText = runCatching { Comm.calls.exportChat(room.id, cc.off42.mobile.CallsChatFormat.TEXT, Locale.getDefault().language) }.getOrNull()
                        pickers.create(runCatching { Comm.calls.exportFileName(room.id) }.getOrDefault("Chat") + ".txt", "text/plain")
                    }
                    if (person != null) {
                        KitMenuDivider()
                        KitMenuItem("warn", stringResource(R.string.com_report), "chat-report") { menu = false; report = ReportTarget(person, null) }
                        KitMenuItem("xCircle", stringResource(R.string.com_block), "chat-block", danger = true) { menu = false; blocking = person }
                    }
                    if (room.kind != CallsRoomKind.SAVED) {
                        KitMenuItem("person", stringResource(R.string.comm_room_details), "chat-details") { menu = false; details = true }
                    }
                    KitMenuItem("trash", stringResource(R.string.com_delete_chat), "chat-delete", danger = true) { menu = false; model.deleteRoom(room.id) }
                }
            }
        }
        if (model.activePeers > 0 && room.kind != CallsRoomKind.SAVED) {
            KitSheetRow("camera", stringResource(R.string.com_call_here, model.activePeers), "chat-join-call") { model.startCall(room, false, null) }
        }
        Box(Modifier.weight(1f)) {
            if (model.messages.isEmpty()) {
                CommEmpty("chat", stringResource(if (room.kind == CallsRoomKind.SAVED) R.string.com_saved_empty else R.string.com_no_messages),
                    stringResource(if (room.kind == CallsRoomKind.SAVED) R.string.com_saved_empty_detail else R.string.com_no_messages_detail))
            } else LazyColumn(Modifier.fillMaxSize().testTag("chat-messages"), state = listState,
                contentPadding = androidx.compose.foundation.layout.PaddingValues(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                items(model.messages, key = { it.id }) { m ->
                    MessageBubble(model, m, onLong = { selected = m }) {
                        if (m.fileId != null || m.localFilePath != null) scope.launch {
                            model.filePath(m)?.let { path -> io { openFile(context, File(path)) } }
                        }
                    }
                }
                if (model.hiddenCount > 0) item {
                    Text(stringResource(R.string.com_blocked_message) + " ×" + model.hiddenCount, fontSize = 12.sp, color = kit.dim,
                        modifier = Modifier.fillMaxWidth().padding(4.dp))
                }
            }
        }
        model.replyTo?.let { r ->
            Row(Modifier.fillMaxWidth().background(kit.surf).padding(horizontal = 12.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.com_reply_to, r.sender) + ": " + r.body.take(80), Modifier.weight(1f), fontSize = 13.sp, color = kit.sub, maxLines = 1)
                KitIconButton("close", stringResource(R.string.com_cancel_reply), "chat-reply-cancel", { model.replyTo = null }, size = 40.dp)
            }
        }
        Row(Modifier.fillMaxWidth().padding(8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            KitIconButton("attach", stringResource(R.string.com_attach_file), "chat-attach", { pickers.openOne(arrayOf("*/*")) })
            Box(Modifier.weight(1f).heightIn(min = 44.dp).clip(RoundedCornerShape(22.dp)).background(kit.surf).padding(horizontal = 16.dp, vertical = 10.dp)) {
                if (text.isEmpty()) Text(stringResource(R.string.com_message), color = kit.dim, fontSize = 16.sp)
                BasicTextField(text, { text = it }, textStyle = TextStyle(color = kit.text, fontSize = 16.sp), cursorBrush = SolidColor(kit.accent),
                    maxLines = 5, modifier = Modifier.fillMaxWidth().testTag("chat-input"))
            }
            KitIconButton("arrow", stringResource(R.string.com_send), "chat-send", {
                if (text.isNotBlank()) { model.send(text); text = "" }
            }, enabled = text.isNotBlank(), tint = kit.accentText)
        }
    }
    selected?.let { m ->
        val sender = model.sender(m)
        KitSheet(m.sender.ifEmpty { stringResource(R.string.com_message) }, "message-sheet", { selected = null }) {
            if (!m.deleted) KitQuickActions(reactions.take(4).map { e -> KitAction("", e, "react-$e") { model.react(m, e); selected = null } })
            KitSheetRow("back", stringResource(R.string.com_reply), "message-reply") { model.replyTo = m; selected = null }
            KitSheetRow("copy", stringResource(R.string.com_copy), "message-copy") { model.copy(m.body); selected = null }
            if (sender != null && !model.isMine(m)) {
                KitSheetRow("warn", stringResource(R.string.com_report), "message-report") { report = ReportTarget(sender, m); selected = null }
                KitSheetRow("xCircle", stringResource(R.string.com_block), "message-block", danger = true) { blocking = sender; selected = null }
            }
            KitSheetRow("trash", stringResource(R.string.com_delete_message), "message-delete", danger = true) { model.deleteMessage(m); selected = null }
        }
    }
    report?.let { target -> ReportSheet(model, target) { report = null } }
    blocking?.let { p ->
        AlertDialog(onDismissRequest = { blocking = null }, title = { Text(stringResource(R.string.com_block_title, p.name)) },
            text = { Text(if (p.isAccount) stringResource(R.string.com_block_detail) else stringResource(R.string.com_block_guest_detail, room.title)) },
            confirmButton = { TextButton({ model.block(p); blocking = null }, Modifier.testTag("block-confirm")) { Text(stringResource(R.string.com_block)) } },
            dismissButton = { TextButton({ blocking = null }) { Text(stringResource(R.string.cancel)) } })
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun MessageBubble(model: CallsModel, m: CallsMessage, onLong: () -> Unit, onClick: () -> Unit) {
    val kit = LocalKit.current
    val mine = model.isMine(m)
    if (m.isSystem) {
        Text(m.body, Modifier.fillMaxWidth().padding(4.dp), fontSize = 12.sp, color = kit.sub)
        return
    }
    Column(Modifier.fillMaxWidth(), horizontalAlignment = if (mine) Alignment.End else Alignment.Start) {
        if (!mine) Text(m.sender, fontSize = 12.sp, color = kit.sub, modifier = Modifier.padding(horizontal = 8.dp))
        Column(Modifier.widthIn(max = 320.dp).clip(RoundedCornerShape(16.dp)).background(if (mine) kit.sel else kit.surf)
            .combinedClickable(onLongClick = onLong, onClick = onClick).padding(horizontal = 12.dp, vertical = 8.dp).testTag("msg-${m.id}")) {
            m.replyPreview?.let { Text(it, fontSize = 12.sp, color = kit.sub, maxLines = 2) }
            if (m.deleted) Text(stringResource(R.string.comm_message_deleted), color = kit.dim, fontSize = 14.sp)
            else {
                m.attachmentName?.let { name ->
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        androidx.compose.material3.Icon(cc.off42.office.ui.SuiteIcons.named("attach"), null, Modifier.size(16.dp), tint = kit.accentText)
                        Text(name, fontSize = 14.sp, color = kit.accentText, fontWeight = FontWeight.Medium)
                    }
                }
                if (m.body.isNotEmpty()) Text(m.body, fontSize = 15.sp, color = kit.text)
            }
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                m.reactions.forEach { r -> Text("${r.emoji} ${r.actors.size}", fontSize = 12.sp, modifier = Modifier.testTag("reaction-${m.id}-${r.emoji}")) }
                if (mine) m.deliveryStatus?.let { s ->
                    Text(stringResource(when (s) {
                        CallsDeliveryStatus.PENDING -> R.string.com_status_pending
                        CallsDeliveryStatus.SENT -> R.string.com_status_sent
                        CallsDeliveryStatus.DELIVERED -> R.string.com_status_delivered
                        CallsDeliveryStatus.READ -> R.string.com_status_read
                    }), fontSize = 11.sp, color = kit.dim, modifier = Modifier.testTag("status-${m.id}"))
                }
            }
        }
    }
}

/** Report: reason, details, "Also block"; opens an email to the moderators for the user to send. */
/**
 * Room details: the people of the room as the relay sees them; the host removes (they may come back by the link), bans
 * and unbans, each after a confirmation. Others see the list only.
 */
@Composable
private fun RoomDetailsSheet(model: CallsModel, room: CallsRoom, onDismiss: () -> Unit) {
    val kit = LocalKit.current
    LaunchedEffect(room.id) { model.loadMembers(room.id) }
    var confirm by remember { mutableStateOf<Triple<CallsModel.HostAction, String, String>?>(null) }
    KitSheet(stringResource(R.string.comm_room_details), "room-details", onDismiss) {
        val m = model.members
        if (m == null) {
            androidx.compose.material3.LinearProgressIndicator(Modifier.fillMaxWidth())
            return@KitSheet
        }
        KitLabel(stringResource(R.string.comm_people))
        m.members.forEach { p ->
            val me = p.id == m.myMemberId
            val role = listOfNotNull(
                if (p.isHost) stringResource(R.string.comm_host) else null,
                if (p.kind == "guest") stringResource(R.string.comm_guest) else null,
                if (me) stringResource(R.string.comm_you) else null).joinToString(" · ").ifEmpty { null }
            KitSheetRow("person", p.name.ifEmpty { p.id }, "member-${p.id}", subtitle = role, trailing = if (m.isHost && !me && !p.isHost) {
                {
                    Row {
                        KitIconButton("close", stringResource(R.string.comm_remove_member), "member-remove-${p.id}",
                            { confirm = Triple(CallsModel.HostAction.REMOVE, p.id, p.name) })
                        KitIconButton("xCircle", stringResource(R.string.comm_ban_member), "member-ban-${p.id}",
                            { confirm = Triple(CallsModel.HostAction.BAN, p.id, p.name) }, tint = kit.danger)
                    }
                }
            } else null) {}
        }
        if (m.isHost && m.bans.isNotEmpty()) {
            KitLabel(stringResource(R.string.comm_banned))
            m.bans.forEach { b ->
                KitSheetRow("xCircle", b.name.ifEmpty { b.id }, "banned-${b.id}", trailing = {
                    TextButton({ confirm = Triple(CallsModel.HostAction.UNBAN, b.id, b.name) }, Modifier.testTag("member-unban-${b.id}")) {
                        Text(stringResource(R.string.comm_unban))
                    }
                }) {}
            }
        }
        if (!m.isHost) Text(stringResource(R.string.comm_host_only_note), fontSize = 12.sp, color = kit.sub)
    }
    confirm?.let { (action, id, name) ->
        val who = name.ifEmpty { id }
        AlertDialog(onDismissRequest = { confirm = null },
            text = {
                Text(when (action) {
                    CallsModel.HostAction.REMOVE -> stringResource(R.string.comm_remove_confirm, who)
                    CallsModel.HostAction.BAN -> stringResource(R.string.comm_ban_confirm, who)
                    CallsModel.HostAction.UNBAN -> stringResource(R.string.comm_unban_confirm, who)
                })
            },
            confirmButton = {
                TextButton({ confirm = null; model.hostAction(room.id, action, id, who) }, Modifier.testTag("member-confirm")) {
                    Text(stringResource(when (action) {
                        CallsModel.HostAction.REMOVE -> R.string.comm_remove_member
                        CallsModel.HostAction.BAN -> R.string.comm_ban_member
                        CallsModel.HostAction.UNBAN -> R.string.comm_unban
                    }), color = if (action == CallsModel.HostAction.UNBAN) kit.accentText else kit.danger)
                }
            },
            dismissButton = { TextButton({ confirm = null }) { Text(stringResource(R.string.cancel)) } })
    }
}

@Composable
private fun ReportSheet(model: CallsModel, target: ReportTarget, onDismiss: () -> Unit) {
    val context = LocalContext.current
    var reason by remember { mutableStateOf<CallsReportReason?>(null) }
    var details by remember { mutableStateOf("") }
    var alsoBlock by remember { mutableStateOf(false) }
    KitSheet(if (target.message != null) stringResource(R.string.com_report_message_title) else stringResource(R.string.com_report_person_title, target.person.name),
        "report-sheet", onDismiss, primary = stringResource(R.string.com_report_continue) to {
            reason?.let { model.report(context, it, target.person, target.message, details, alsoBlock) }
            onDismiss()
        }, primaryEnabled = reason != null) {
        KitLabel(stringResource(R.string.com_report_why))
        callsReportReasons().forEach { r ->
            KitSheetRow(if (reason == r) "checkCircle" else "circle", reasonText(r), "report-reason-${r.name.lowercase()}") { reason = r }
        }
        KitField(details, { details = it }, "report-details", stringResource(R.string.com_report_details), singleLine = false)
        KitOption(stringResource(R.string.com_report_also_block), tag = "report-block-option") {
            Checkbox(alsoBlock, { alsoBlock = it }, Modifier.testTag("report-also-block"), colors = CheckboxDefaults.colors(checkedColor = LocalKit.current.accent))
        }
        Text(stringResource(R.string.com_report_note, callsReportEmail()), fontSize = 12.sp, color = LocalKit.current.sub)
    }
}

@Composable
private fun reasonText(r: CallsReportReason): String = stringResource(when (r) {
    CallsReportReason.SPAM -> R.string.com_report_spam
    CallsReportReason.HARASSMENT_OR_HATE -> R.string.com_report_harassment
    CallsReportReason.SEXUAL_CONTENT -> R.string.com_report_sexual
    CallsReportReason.VIOLENCE_OR_THREATS -> R.string.com_report_violence
    CallsReportReason.ILLEGAL_CONTENT -> R.string.com_report_illegal
    CallsReportReason.OTHER -> R.string.com_report_other
})

/** Opens a received file in another app: a copy in the shared cache folder, through the app's file provider. */
fun openFile(context: android.content.Context, file: File) {
    val copy = File(context.cacheDir, "shared").apply { mkdirs() }.resolve(file.name)
    if (runCatching { file.copyTo(copy, overwrite = true) }.isFailure) return
    val uri = runCatching { FileProvider.getUriForFile(context, context.packageName + ".files", copy) }.getOrNull() ?: return
    val mime = android.webkit.MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "application/octet-stream"
    openExternal(context, Intent(Intent.ACTION_VIEW).setDataAndType(uri, mime).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
}
