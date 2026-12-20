package cc.off42.office.comm

import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import cc.off42.mobile.CallsBlockedPerson
import cc.off42.mobile.CallsCallEvent
import cc.off42.mobile.CallsCallEventType
import cc.off42.mobile.CallsCallResponse
import cc.off42.mobile.CallsCallbackPage
import cc.off42.mobile.CallsDirectoryMatch
import cc.off42.mobile.CallsRoomMembers
import cc.off42.mobile.CallsMessage
import cc.off42.mobile.CallsMessageDraft
import cc.off42.mobile.CallsPersonRef
import cc.off42.mobile.CallsProfile
import cc.off42.mobile.CallsReportReason
import cc.off42.mobile.CallsRoom
import cc.off42.mobile.CallsRoomKind
import cc.off42.mobile.CallsSignInAction
import cc.off42.mobile.CommException
import cc.off42.mobile.callsIso8601Utc
import cc.off42.mobile.callsNewReport
import cc.off42.mobile.callsParseInviteSlug
import cc.off42.mobile.callsReportBody
import cc.off42.mobile.callsReportEmail
import cc.off42.mobile.callsReportMailto
import cc.off42.office.R
import java.io.File
import java.util.Locale
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/** A call on screen: the relay's call page for a room. */
data class ActiveCall(val roomId: String, val slug: String, val title: String, val url: String, val audioOnly: Boolean,
                      val peerUserId: String?, val callId: String?)

/** What the terms gate holds back until the user agrees. */
private typealias Pending = () -> Unit

/**
 * COM42 state over the shared calls engine (com42-core): rooms and chats, the Dannie ID, polling of the open room
 * and of call events while the screen is open (no push service), the call page, blocking, reports and the terms gate.
 * All relay addresses and requests are the engine's.
 */
class CallsModel(application: Application) : AndroidViewModel(application) {
    private val context: Context get() = getApplication()
    private val calls get() = Comm.calls
    private val safety get() = Comm.safety

    var profile by mutableStateOf<CallsProfile?>(null)
    var rooms by mutableStateOf<List<CallsRoom>>(emptyList())
    var roomId by mutableStateOf<String?>(null)
    var room by mutableStateOf<CallsRoom?>(null)
    var messages by mutableStateOf<List<CallsMessage>>(emptyList())
    var hiddenCount by mutableStateOf(0)
    var activePeers by mutableStateOf(0L)
    val presence = mutableStateMapOf<String, Boolean>()
    var blocked by mutableStateOf<List<CallsBlockedPerson>>(emptyList())
    var replyTo by mutableStateOf<CallsMessage?>(null)
    var incoming by mutableStateOf<CallsCallEvent?>(null)
    var call by mutableStateOf<ActiveCall?>(null)
    var signingIn by mutableStateOf(false)
    var termsAsk by mutableStateOf(false)
    var busy by mutableStateOf(false)
    var toast by mutableStateOf<String?>(null)
    private var pending: Pending? = null
    private var polling: Job? = null

    val signedIn get() = profile?.userId?.isNotEmpty() == true

    init { reload() }

    fun reload() = viewModelScope.launch {
        runCatching {
            profile = io { if (calls.isSignedIn()) calls.profile() else null }
            rooms = io { calls.rooms() }
            blocked = io { safety.blocked() }
            roomId?.let { id -> room = io { calls.room(id) }; loadMessages() }
        }.onFailure { toast = it.commText(context) }
    }

    private suspend fun loadMessages() {
        val r = room ?: return
        val all = io { calls.messages(r.id) }
        messages = io { safety.visibleMessages(all, r) }
        hiddenCount = all.size - messages.size
    }

    // MARK: Polling (only while COM42 is on screen)

    fun startPolling() {
        if (polling?.isActive == true) return
        polling = viewModelScope.launch {
            var tick = 0
            while (isActive) {
                runCatching { pollOnce(tick) }
                tick++
                delay(2_500)
            }
        }
    }

    fun stopPolling() { polling?.cancel(); polling = null }

    /**
     * Before account requests (heartbeat, presence, invitations, events): renews the 5-minute access token when it is
     * close to expiring. False, and signed out here, when the session at login.dannie.cc has ended.
     */
    private suspend fun account(): Boolean {
        if (!signedIn) return false
        return try {
            io { calls.refreshIfNeeded() }
            true
        } catch (e: CommException.NotSignedIn) {
            profile = null
            io { safety.switchAccount("local") }
            false
        }
    }

    private suspend fun pollOnce(tick: Int) {
        if (account()) {
            if (tick % 12 == 0) io { calls.heartbeat() }
            val events = io { calls.events(call?.slug) }
            for (e in events) handleEvent(e)
        }
        val r = room
        if (r != null) {
            val outcome = io { calls.syncRoom(r.id) }
            activePeers = outcome.activeCallPeers
            if (outcome.newMessageIds.isNotEmpty() || outcome.updatedMessageIds.isNotEmpty() || outcome.ackedMessageIds.isNotEmpty()) {
                loadMessages()
                io { calls.markRead(r.id) }
            }
        }
        if (tick % 4 == 0) {
            rooms = io { calls.rooms() }
            val peers = rooms.mapNotNull { it.peerUserId }.filter { safety.presenceVisible(it) }
            if (peers.isNotEmpty() && account()) {
                io { calls.presence(peers) }.forEach { presence[it.userId] = it.online || it.inCall }
            }
        }
    }

    private suspend fun handleEvent(e: CallsCallEvent) {
        when (e.eventType) {
            CallsCallEventType.RING -> {
                if (io { safety.shouldAutoDecline(e) }) {
                    io { calls.callRespond(e.id, e.fromUserId, e.roomSlug, CallsCallResponse.DECLINE, null) }
                } else if (call != null) {
                    io { calls.callRespond(e.id, e.fromUserId, e.roomSlug, CallsCallResponse.BUSY, null) }
                } else {
                    incoming = e
                    CommNotifications.incomingCall(context, e)
                }
            }
            CallsCallEventType.CANCEL -> if (incoming?.id == e.id || incoming?.roomSlug == e.roomSlug) {
                incoming = null
                CommNotifications.cancelCall(context)
            }
            CallsCallEventType.DECLINE -> if (call?.slug == e.roomSlug) toast = context.getString(R.string.com_call_declined)
            else -> {}
        }
    }

    // MARK: Terms of use (before the first message, file, call or join; guests too)

    fun guarded(action: Pending) {
        if (safety.termsNeedsAcceptance()) {
            pending = action
            termsAsk = true
        } else action()
    }

    fun acceptTerms() {
        runCatching { safety.acceptTerms(System.currentTimeMillis()) }.onFailure { toast = it.commText(context) }
        termsAsk = false
        pending?.invoke()
        pending = null
    }

    fun declineTerms() { termsAsk = false; pending = null }

    // MARK: Dannie ID (browser sign-in at login.dannie.cc, PKCE, loopback redirect)

    fun signIn(action: CallsSignInAction = CallsSignInAction.SIGN_IN, activity: Context) = viewModelScope.launch {
        signingIn = true
        runCatching {
            val start = io { calls.startSignIn(action) }
            val tab = CustomTabsIntent.Builder().setShowTitle(true).build()
            runCatching { tab.launchUrl(activity, Uri.parse(start.authorizeUrl)) }
                .onFailure { openUrl(activity, start.authorizeUrl) }
            val page = CallsCallbackPage(Locale.getDefault().language, context.getString(R.string.comm_calls),
                context.getString(R.string.comm_signed_in_heading), context.getString(R.string.comm_signed_in_return),
                context.getString(R.string.com_sign_in_failed), context.getString(R.string.comm_signed_in_return))
            val p = io { calls.waitForSignIn(300u, page) }
            if (action == CallsSignInAction.DELETE_ACCOUNT && !io { calls.isSignedIn() }) {
                profile = null
            } else {
                profile = p
                runCatching { io { calls.syncIdentity() } }
            }
            io { safety.switchAccount(Comm.accountKey()) }
            blocked = io { safety.blocked() }
            if (p.displayName.isNotEmpty()) io { calls.setDisplayName(p.displayName) }
        }.onFailure { if (it !is CommException.Cancelled) toast = it.commText(context) }
        signingIn = false
        reload()
    }

    fun cancelSignIn() { runCatching { calls.cancelSignIn() }; signingIn = false }

    fun signOut() = viewModelScope.launch {
        runCatching { io { calls.signOut(); safety.switchAccount("local") } }.onFailure { toast = it.commText(context) }
        profile = null
        reload()
    }

    fun displayName(): String = runCatching { calls.config().displayName }.getOrDefault("")

    fun setDisplayName(name: String) = viewModelScope.launch {
        runCatching { io { calls.setDisplayName(name.trim()) } }.onFailure { toast = it.commText(context) }
    }

    // MARK: Rooms

    fun openRoom(id: String?) = viewModelScope.launch {
        roomId = id
        replyTo = null
        room = id?.let { io { calls.room(it) } }
        messages = emptyList()
        if (room != null) {
            loadMessages()
            runCatching { io { calls.markRead(id!!) } }
        }
    }

    fun newMeeting(title: String?, audioOnly: Boolean, startCall: Boolean) = guarded {
        viewModelScope.launch {
            runCatching {
                val r = io { calls.createQuickMeeting(title?.takeIf { it.isNotBlank() }) }
                io { calls.registerRoom(r.id, true) }
                rooms = io { calls.rooms() }
                openRoom(r.id).join()
                if (startCall) startCall(r, audioOnly, null)
            }.onFailure { toast = it.commText(context) }
        }
    }

    /** Joins a room by link (`https://…/join/<slug>`, `com42://join/<slug>` or a bare slug). */
    fun join(link: String, thenCall: Boolean = false) = guarded {
        viewModelScope.launch {
            val slug = callsParseInviteSlug(link.trim())
            if (slug == null) { toast = context.getString(R.string.comm_not_a_link); return@launch }
            runCatching {
                val r = io { calls.ensureRoom(slug, null, CallsRoomKind.MEETING, false) }
                rooms = io { calls.rooms() }
                openRoom(r.id).join()
                if (thenCall) startCall(r, false, null)
            }.onFailure { toast = it.commText(context) }
        }
    }

    fun savedMessages() = viewModelScope.launch {
        runCatching { openRoom(io { calls.ensureSavedMessagesRoom(context.getString(R.string.com_saved_messages)) }.id) }
            .onFailure { toast = it.commText(context) }
    }

    fun deleteRoom(id: String) = viewModelScope.launch {
        runCatching { io { calls.deleteRoom(id) } }.onFailure { toast = it.commText(context) }
        if (roomId == id) openRoom(null)
        reload()
    }

    fun inviteLink(id: String): String? = runCatching { calls.inviteLink(id) }.getOrNull()

    // MARK: Room details (people; the host removes, bans and unbans)

    var members by mutableStateOf<CallsRoomMembers?>(null)

    fun loadMembers(id: String) = viewModelScope.launch {
        members = null
        runCatching { members = io { calls.roomMembers(id) } }.onFailure { toast = it.commText(context) }
    }

    enum class HostAction { REMOVE, BAN, UNBAN }

    fun hostAction(id: String, action: HostAction, member: String, name: String) = viewModelScope.launch {
        runCatching {
            val result = io {
                when (action) {
                    HostAction.REMOVE -> calls.removeMember(id, member)
                    HostAction.BAN -> calls.banMember(id, member)
                    HostAction.UNBAN -> calls.unbanMember(id, member)
                }
            }
            toast = when (action) {
                HostAction.REMOVE -> context.getString(R.string.comm_member_removed, name)
                HostAction.BAN -> context.getString(R.string.comm_member_banned, name) +
                    (if (result.waitingRoom == true) " " + context.getString(R.string.comm_waiting_room_on) else "")
                HostAction.UNBAN -> context.getString(R.string.comm_member_unbanned, name)
            }
            members = io { calls.roomMembers(id) }
        }.onFailure { toast = it.commText(context) }
    }

    // MARK: Add by Dannie ID (exact DN-XXXXXXXXXX; signed in only)

    var found by mutableStateOf<CallsDirectoryMatch?>(null)
    var lookingUp by mutableStateOf(false)

    fun lookup(dnccId: String) = viewModelScope.launch {
        found = null
        val id = dnccId.trim().uppercase()
        if (!account()) { toast = context.getString(R.string.comm_err_not_signed_in); return@launch }
        lookingUp = true
        try {
            val match = io { calls.lookup(id) }
            if (match == null) toast = context.getString(R.string.comm_lookup_none, id) else found = match
        } catch (e: CommException.InvalidInput) {
            toast = context.getString(R.string.comm_lookup_format)
        } catch (e: Exception) {
            toast = e.commText(context)
        }
        lookingUp = false
    }

    /** A direct chat with the account found by [lookup]. */
    fun chatWith(match: CallsDirectoryMatch) = viewModelScope.launch {
        found = null
        runCatching {
            val r = io { calls.openDirectChat(match.userId, match.displayName.ifEmpty { match.dnccId }, "") }
            rooms = io { calls.rooms() }
            openRoom(r.id)
        }.onFailure { toast = it.commText(context) }
    }

    // MARK: Messages

    fun send(text: String) = guarded {
        val r = room ?: return@guarded
        if (r.peerUserId?.let { safety.isBlocked(it) } == true) {
            toast = context.getString(R.string.com_blocked_cannot_contact, r.title); return@guarded
        }
        viewModelScope.launch {
            runCatching {
                val m = io { calls.addMessage(r.slug, CallsMessageDraft(text.trim(), replyTo?.id, false)) }
                replyTo = null
                loadMessages()
                if (r.kind != CallsRoomKind.SAVED) io { calls.sendMessage(m.id) }
                loadMessages()
            }.onFailure { toast = it.commText(context); loadMessages() }
        }
    }

    fun sendFile(uri: Uri) = guarded {
        val r = room ?: return@guarded
        viewModelScope.launch {
            runCatching {
                val (name, bytes) = io { readUri(context, uri, FILE_LIMIT) }
                val tmp = File(context.cacheDir, "com42-send").apply { mkdirs() }.resolve(name.replace('/', '_'))
                io { tmp.writeBytes(bytes) }
                val m = io { calls.addFileMessage(r.slug, tmp.absolutePath, "") }
                tmp.delete()
                loadMessages()
                if (r.kind != CallsRoomKind.SAVED) io { calls.sendFile(m.id) }
                toast = context.getString(R.string.com_file_sent)
                loadMessages()
            }.onFailure {
                toast = if (it is CommException.FileTooLarge) context.getString(R.string.com_file_over_limit) else it.commText(context)
                loadMessages()
            }
        }
    }

    fun react(m: CallsMessage, emoji: String) = viewModelScope.launch {
        runCatching { io { if (room?.kind == CallsRoomKind.SAVED) calls.toggleReaction(m.id, emoji) else calls.react(m.id, emoji) } }
            .onFailure { toast = it.commText(context) }
        loadMessages()
    }

    fun isMine(m: CallsMessage): Boolean = m.senderId == null && m.deliveryStatus != null ||
        (profile?.userId?.isNotEmpty() == true && m.senderId == profile?.userId)

    fun deleteMessage(m: CallsMessage) = viewModelScope.launch {
        runCatching { io { if (isMine(m) && room?.kind != CallsRoomKind.SAVED) calls.deleteMessageEverywhere(m.id) else calls.markDeleted(m.id) } }
            .onFailure { toast = it.commText(context) }
        loadMessages()
    }

    /** The file of a message on this device (downloads it first if needed). */
    suspend fun filePath(m: CallsMessage): String? = runCatching {
        m.localFilePath?.takeIf { File(it).exists() } ?: io { calls.downloadFile(m.id) }
    }.onFailure { toast = it.commText(context) }.getOrNull()

    fun copy(text: String) {
        (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("COM42", text))
    }

    // MARK: People: blocking and reports

    fun sender(m: CallsMessage): CallsPersonRef? {
        val r = room ?: return null
        val known = rooms.mapNotNull { it.peerUserId }
        return runCatching { safety.messageSender(m, r, profile?.userId.orEmpty(), displayName(), known) }.getOrNull()
    }

    fun roomPerson(r: CallsRoom): CallsPersonRef? = r.peerUserId?.let { CallsPersonRef(it, r.title, null, true) }

    fun block(person: CallsPersonRef) = viewModelScope.launch {
        runCatching { io { safety.block(person, System.currentTimeMillis()) } }.onFailure { toast = it.commText(context) }
        blocked = io { safety.blocked() }
        toast = context.getString(R.string.com_blocked_toast, person.name)
        loadMessages()
    }

    fun unblock(entry: CallsBlockedPerson) = viewModelScope.launch {
        io { safety.unblockEntry(entry.key) }
        blocked = io { safety.blocked() }
        toast = context.getString(R.string.com_unblocked_toast, entry.name)
        loadMessages()
    }

    /** Opens the report as an email to the moderators for the user to review and send (nothing is sent by COM42). */
    fun report(activity: Context, reason: CallsReportReason, person: CallsPersonRef, message: CallsMessage?, details: String, alsoBlock: Boolean) {
        val draft = callsNewReport(reason, person, room?.slug, message).copy(
            details = details.trim(),
            reporterId = profile?.dnccId.orEmpty(),
            reporterAccount = profile?.userId.orEmpty(),
            reportedAt = callsIso8601Utc(System.currentTimeMillis()),
            platform = "COM42 for Android",
        )
        val opened = openExternal(activity, Intent(Intent.ACTION_SENDTO, Uri.parse(callsReportMailto(draft))))
        if (!opened) {
            copy(callsReportBody(draft))
            toast = context.getString(R.string.com_report_copied, callsReportEmail())
        }
        if (alsoBlock) block(person)
    }

    // MARK: Calls

    /** Opens the call page for a room; rings [peerUserId] when the room is a direct chat with an account. */
    fun startCall(r: CallsRoom, audioOnly: Boolean, ringing: String?) = guarded {
        viewModelScope.launch {
            runCatching {
                val peer = r.peerUserId
                if (peer != null && safety.isBlocked(peer)) {
                    toast = context.getString(R.string.com_blocked_cannot_contact, r.title); return@launch
                }
                var callId: String? = null
                if (peer != null && account()) {
                    val result = io { calls.callInvite(peer, r.slug, audioOnly) }
                    callId = result.callId
                    if (result.targetBusy) toast = context.getString(R.string.com_peer_busy, r.title)
                    else if (!result.targetOnline) toast = context.getString(R.string.com_peer_offline_invited, r.title)
                }
                // The page gets this device's room token (and the host key of rooms it organises) in the fragment;
                // the account's access token is never put into a URL.
                val url = io { calls.callPageUrlWithCredentials(r.id, audioOnly, ringing ?: if (peer != null) r.title else null) }
                if (account()) io { calls.setInCall(r.slug) }
                call = ActiveCall(r.id, r.slug, r.title, url, audioOnly, peer, callId)
            }.onFailure { toast = it.commText(context) }
        }
    }

    /** Answers the ring: opens the call room and tells the caller. */
    fun answer(e: CallsCallEvent) = guarded {
        viewModelScope.launch {
            incoming = null
            CommNotifications.cancelCall(context)
            runCatching {
                if (account()) io { calls.callRespond(e.id, e.fromUserId, e.roomSlug, CallsCallResponse.ACCEPT, null) }
                val r = io { calls.ensureRoom(e.roomSlug, e.fromName, CallsRoomKind.DIRECT, false) }
                openRoom(r.id).join()
                val url = io { calls.callPageUrlWithCredentials(r.id, e.audioOnly, null) }
                if (account()) io { calls.setInCall(r.slug) }
                call = ActiveCall(r.id, r.slug, e.fromName.ifEmpty { r.title }, url, e.audioOnly, e.fromUserId, null)
            }.onFailure { toast = it.commText(context) }
        }
    }

    fun decline(e: CallsCallEvent, text: String? = null) = viewModelScope.launch {
        incoming = null
        CommNotifications.cancelCall(context)
        runCatching { if (account()) io { calls.callRespond(e.id, e.fromUserId, e.roomSlug, CallsCallResponse.DECLINE, text) } }
    }

    fun endCall() = viewModelScope.launch {
        val c = call ?: return@launch
        call = null
        runCatching {
            if (account()) {
                if (c.callId != null && c.peerUserId != null) io { calls.callRespond(c.callId, c.peerUserId, c.slug, CallsCallResponse.CANCEL, null) }
                io { calls.setInCall(null) }
            }
        }
        loadMessages()
    }

    /** Ids of blocked people for screening the call page's tiles. */
    fun blockedIds(): List<String> = blocked.map { it.id }

    override fun onCleared() {
        stopPolling()
        super.onCleared()
    }

    companion object {
        const val FILE_LIMIT = 8L shl 20
    }
}
