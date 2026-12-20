package cc.off42.office.comm

import android.app.Application
import android.net.Uri
import android.util.Base64
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import cc.off42.mobile.MailAccount
import cc.off42.mobile.MailAddress
import cc.off42.mobile.MailDraft
import cc.off42.mobile.MailDraftAttachment
import cc.off42.mobile.MailMessage
import cc.off42.mobile.MailReplyKind
import cc.off42.mobile.MailReplyTexts
import cc.off42.mobile.MailSecurity
import cc.off42.mobile.MailSummary
import cc.off42.mobile.Mailbox
import cc.off42.mobile.MailboxRole
import cc.off42.mobile.mailDetectProvider
import cc.off42.mobile.mailFormatAddresses
import cc.off42.mobile.mailParse
import cc.off42.mobile.mailParseAddresses
import cc.off42.office.R
import java.util.TimeZone
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** The message list filters of EML42. */
enum class MailFilter { ALL, UNREAD, ATTACHMENTS }

/** A message being written: addresses as typed, attachments as bytes. */
data class Compose(
    val to: String = "",
    val cc: String = "",
    val bcc: String = "",
    val subject: String = "",
    val body: String = "",
    val attachments: List<MailDraftAttachment> = emptyList(),
    val inReplyTo: String? = null,
    val references: List<String> = emptyList(),
    /** The stored draft this message replaces when saved again. */
    val draftId: String? = null,
)

/** An account being set up: the address, password and the servers found for it (editable). */
data class AccountSetup(
    val email: String = "",
    val name: String = "",
    val password: String = "",
    val imapHost: String = "",
    val imapPort: String = "993",
    val imapSecurity: MailSecurity = MailSecurity.TLS,
    val smtpHost: String = "",
    val smtpPort: String = "465",
    val smtpSecurity: MailSecurity = MailSecurity.TLS,
    val username: String = "",
    val helpUrl: String = "",
    val tested: Boolean = false,
)

/**
 * EML42 on Android: accounts, mailboxes, the list, reading and writing, over the shared mail engine (eml42-core).
 * Mail is kept on the device (reading, search and drafts work offline); sync and sending use IMAP and SMTP.
 */
class MailModel(application: Application) : AndroidViewModel(application) {
    private val context get() = getApplication<Application>()

    var accounts by mutableStateOf<List<MailAccount>>(emptyList()); private set
    var accountId by mutableStateOf<String?>(null); private set
    var mailboxes by mutableStateOf<List<Mailbox>>(emptyList()); private set
    var mailbox by mutableStateOf(""); private set
    var filter by mutableStateOf(MailFilter.ALL)
    var query by mutableStateOf("")
    var messages by mutableStateOf<List<MailSummary>>(emptyList()); private set
    var open by mutableStateOf<MailMessage?>(null); private set
    /** The HTML of the open message with its inline pictures embedded, or null for plain text. */
    var openHtml by mutableStateOf<String?>(null); private set
    /** Messages whose remote pictures and styles the user chose to load (this session). */
    var remoteAllowed by mutableStateOf<Set<String>>(emptySet()); private set
    /** A message opened from a file (not in a mailbox): read-only. */
    var fileMessage by mutableStateOf<ByteArray?>(null); private set
    var compose by mutableStateOf<Compose?>(null)
    var setup by mutableStateOf<AccountSetup?>(null)
    var busy by mutableStateOf(false); private set
    var status by mutableStateOf<String?>(null); private set
    var error by mutableStateOf<String?>(null)
    var loadError by mutableStateOf<String?>(null); private set

    val account: MailAccount? get() = accounts.find { it.id == accountId }
    val currentMailbox: Mailbox? get() = mailboxes.find { it.path == mailbox }

    init { reload() }

    fun reload() = viewModelScope.launch {
        try {
            accounts = io { Comm.mail.accounts() }
            loadError = null
        } catch (e: Exception) {
            loadError = e.commText(context)
            return@launch
        }
        if (accountId == null || accounts.none { it.id == accountId }) accountId = accounts.firstOrNull()?.id
        loadMailboxes()
    }

    fun selectAccount(id: String) {
        accountId = id
        mailbox = ""
        open = null
        loadMailboxes()
    }

    private fun loadMailboxes() = viewModelScope.launch {
        val id = accountId ?: run { mailboxes = emptyList(); messages = emptyList(); return@launch }
        val boxes = runCatching { io { Comm.mail.ensureMailbox(id, MailboxRole.INBOX); Comm.mail.mailboxes(id) } }.getOrDefault(emptyList())
        mailboxes = boxes
        if (mailbox.isEmpty() || boxes.none { it.path == mailbox }) mailbox = boxes.find { it.role == MailboxRole.INBOX }?.path ?: boxes.firstOrNull()?.path.orEmpty()
        refreshList()
    }

    fun selectMailbox(path: String) {
        mailbox = path
        open = null
        refreshList()
    }

    private var listJob: Job? = null

    fun refreshList() {
        listJob?.cancel()
        listJob = viewModelScope.launch {
            val id = accountId ?: return@launch
            val q = query.trim()
            val list = runCatching {
                io { if (q.isEmpty()) Comm.mail.messages(id, mailbox) else Comm.mail.search(id, q, mailbox.ifEmpty { null }) }
            }.getOrElse { error = it.commText(context); emptyList() }
            messages = list.filter {
                when (filter) {
                    MailFilter.ALL -> true
                    MailFilter.UNREAD -> !it.flags.seen
                    MailFilter.ATTACHMENTS -> it.attachmentNames.isNotEmpty()
                }
            }.sortedByDescending { it.date }
            mailboxes = runCatching { io { Comm.mail.mailboxes(id) } }.getOrDefault(mailboxes)
        }
    }

    /** Get New Mail: sync the account, then send what waits in the Outbox. */
    fun sync() = viewModelScope.launch {
        val id = accountId ?: return@launch
        busy = true
        status = context.getString(R.string.eml_checking)
        try {
            val report = io { Comm.mail.syncAccount(id, 0u, emptyList()) }
            io { if (Comm.mail.outbox(id).isNotEmpty()) Comm.mail.sendOutbox(id) }
            status = when (val n = report.newMessages.toLong()) {
                0L -> context.getString(R.string.eml_updated_now)
                1L -> context.getString(R.string.eml_one_new)
                else -> context.getString(R.string.eml_n_new, n)
            }
            if (report.errors.isNotEmpty()) error = report.errors.first()
        } catch (e: Exception) {
            status = null
            error = e.commText(context)
        } finally {
            busy = false
            refreshList()
        }
    }

    fun openMessage(summary: MailSummary) = viewModelScope.launch {
        val id = accountId ?: return@launch
        try {
            val message = io { Comm.mail.message(id, summary.id) }
            show(message) { index -> Comm.mail.attachment(id, summary.id, index) }
            if (!summary.flags.seen) {
                io { Comm.mail.setSeen(id, summary.id, true) }
                refreshList()
            }
        } catch (e: Exception) {
            error = e.commText(context)
        }
    }

    fun openById(account: String, id: String) {
        if (accountId != account) selectAccount(account)
        if (id.isEmpty()) return
        viewModelScope.launch {
            runCatching { io { Comm.mail.summary(account, id) } }.getOrNull()?.let { openMessage(it) }
        }
    }

    private suspend fun show(message: MailMessage, attachment: (UInt) -> ByteArray) {
        val html = message.htmlBody?.let { body ->
            io {
                var text = body
                for (a in message.attachments) {
                    if (a.contentId.isEmpty()) continue
                    val bytes = runCatching { attachment(a.index) }.getOrNull() ?: continue
                    val uri = "data:${a.mimeType.ifEmpty { "application/octet-stream" }};base64," + Base64.encodeToString(bytes, Base64.NO_WRAP)
                    text = text.replace("cid:${a.contentId}", uri, ignoreCase = true)
                }
                text
            }
        }
        openHtml = html
        open = message
    }

    /** Opens an .eml or .mbox file: an .eml is shown (and can be imported); an .mbox is imported into the mailbox. */
    fun openFile(uri: Uri) = viewModelScope.launch {
        try {
            val (name, bytes) = io { readUri(context, uri) }
            if (name.lowercase().endsWith(".mbox")) {
                importFile(name, bytes)
                return@launch
            }
            val message = io { mailParse(bytes) }
            fileMessage = bytes
            show(message) { index -> cc.off42.mobile.mailAttachment(bytes, index) }
        } catch (e: Exception) {
            error = e.commText(context)
        }
    }

    fun closeMessage() {
        open = null
        openHtml = null
        fileMessage = null
    }

    fun allowRemote(id: String) {
        remoteAllowed = remoteAllowed + id
    }

    fun attachmentBytes(index: UInt): ByteArray? {
        val m = open ?: return null
        fileMessage?.let { return runCatching { cc.off42.mobile.mailAttachment(it, index) }.getOrNull() }
        val id = accountId ?: return null
        return runCatching { Comm.mail.attachment(id, m.id, index) }.getOrNull()
    }

    fun rawMessage(): ByteArray? {
        fileMessage?.let { return it }
        val m = open ?: return null
        val id = accountId ?: return null
        return runCatching { Comm.mail.rawMessage(id, m.id) }.getOrNull()
    }

    fun importOpenFile() = viewModelScope.launch {
        val bytes = fileMessage ?: return@launch
        importFile("message.eml", bytes)
        closeMessage()
    }

    fun importFile(name: String, bytes: ByteArray) = viewModelScope.launch {
        val id = accountId ?: run { error = context.getString(R.string.eml_no_mailboxes_yet); return@launch }
        val box = mailbox.ifEmpty { "INBOX" }
        try {
            val n = io {
                if (name.lowercase().endsWith(".mbox")) Comm.mail.importMbox(id, box, bytes).size.toLong()
                else { Comm.mail.importEml(id, box, bytes); 1L }
            }
            status = context.getString(R.string.eml_imported_n, n)
        } catch (e: Exception) {
            error = e.commText(context)
        }
        refreshList()
    }

    fun exportMbox(): ByteArray? {
        val id = accountId ?: return null
        return runCatching { Comm.mail.exportMbox(id, mailbox) }.getOrNull()
    }

    fun setFlagged(summary: MailSummary, on: Boolean) = act { Comm.mail.setFlagged(it, summary.id, on) }
    fun setSeen(summary: MailSummary, on: Boolean) = act { Comm.mail.setSeen(it, summary.id, on) }

    fun delete(id: String) = act {
        Comm.mail.deleteMessage(it, id)
        status = context.getString(R.string.eml_moved_to_trash)
    }

    fun archive(id: String) = act {
        val archive = Comm.mail.ensureMailbox(it, MailboxRole.ARCHIVE)
        Comm.mail.moveMessage(it, id, archive.path)
        status = context.getString(R.string.eml_archived)
    }

    private fun act(block: (String) -> Unit) = viewModelScope.launch {
        val id = accountId ?: return@launch
        try {
            io { block(id) }
            if (open != null && fileMessage == null) {
                open = null
            }
        } catch (e: Exception) {
            error = e.commText(context)
        }
        refreshList()
    }

    // Writing

    fun write(mailto: Uri? = null, files: List<Uri> = emptyList()) = viewModelScope.launch {
        var c = Compose()
        if (mailto != null) {
            val text = mailto.toString().removePrefix("mailto:")
            val address = Uri.decode(text.substringBefore('?'))
            val params = text.substringAfter('?', "").split('&').filter { it.contains('=') }
                .associate { it.substringBefore('=').lowercase() to Uri.decode(it.substringAfter('=')) }
            c = c.copy(to = listOf(address, params["to"].orEmpty()).filter { it.isNotBlank() }.joinToString(", "),
                cc = params["cc"].orEmpty(), bcc = params["bcc"].orEmpty(), subject = params["subject"].orEmpty(), body = params["body"].orEmpty())
        }
        compose = c
        if (files.isNotEmpty()) attach(files)
    }

    fun reply(kind: MailReplyKind) = viewModelScope.launch {
        val id = accountId ?: return@launch
        val m = open ?: return@launch
        try {
            val draft = io {
                Comm.mail.replyDraft(id, m.id, kind, MailReplyTexts(
                    attribution = context.getString(R.string.comm_reply_attribution, "{date}", "{name}"),
                    forwardHeader = context.getString(R.string.eml_forwarded_header), dateText = longTime(context, m.date)))
            }
            compose = Compose(to = mailFormatAddresses(draft.to), cc = mailFormatAddresses(draft.cc), subject = draft.subject,
                body = draft.textBody, attachments = draft.attachments, inReplyTo = draft.inReplyTo, references = draft.references)
        } catch (e: Exception) {
            error = e.commText(context)
        }
    }

    fun editDraft(summary: MailSummary) = viewModelScope.launch {
        val id = accountId ?: return@launch
        val d = runCatching { io { Comm.mail.loadDraft(id, summary.id) } }.getOrNull() ?: return@launch
        compose = Compose(mailFormatAddresses(d.to), mailFormatAddresses(d.cc), mailFormatAddresses(d.bcc), d.subject, d.textBody,
            d.attachments, d.inReplyTo, d.references, summary.id)
    }

    fun attach(uris: List<Uri>) = viewModelScope.launch {
        val c = compose ?: return@launch
        val added = mutableListOf<MailDraftAttachment>()
        for (uri in uris) {
            try {
                val (name, bytes) = io { readUri(context, uri, 25L shl 20) }
                added += MailDraftAttachment(filename = name, mimeType = context.contentResolver.getType(uri).orEmpty(), data = bytes,
                    contentId = "", inline = false)
            } catch (e: Exception) {
                error = e.commText(context)
            }
        }
        compose = (compose ?: c).copy(attachments = (compose ?: c).attachments + added)
    }

    private fun draftOf(c: Compose): MailDraft = emptyDraft().copy(to = mailParseAddresses(c.to), cc = mailParseAddresses(c.cc),
        bcc = mailParseAddresses(c.bcc), subject = c.subject, textBody = c.body, attachments = c.attachments, inReplyTo = c.inReplyTo,
        references = c.references)

    private fun offsetMinutes(now: Long) = TimeZone.getDefault().getOffset(now) / 60_000

    /** Sends at once when online; otherwise the message stays in the Outbox for the next check. */
    fun send() = viewModelScope.launch {
        val c = compose ?: return@launch
        val id = accountId ?: run { setup = AccountSetup(); return@launch }
        if (mailParseAddresses(c.to + "," + c.cc + "," + c.bcc).isEmpty()) {
            error = context.getString(R.string.comm_mail_no_recipient)
            return@launch
        }
        busy = true
        status = context.getString(R.string.eml_sending)
        val now = System.currentTimeMillis()
        try {
            val report = io { Comm.mail.send(id, draftOf(c), now / 1000, offsetMinutes(now)) }
            c.draftId?.let { draft -> io { runCatching { Comm.mail.deletePermanently(id, draft) } } }
            compose = null
            status = if (report.failed.isEmpty()) context.getString(R.string.eml_sent)
            else context.getString(R.string.comm_mail_in_outbox, report.failed.first().error)
        } catch (e: Exception) {
            // The message was queued before the network failed (send = queue + send the Outbox).
            compose = null
            status = context.getString(R.string.comm_mail_in_outbox, e.commText(context))
        } finally {
            busy = false
            refreshList()
        }
    }

    fun saveDraft() = viewModelScope.launch {
        val c = compose ?: return@launch
        val id = accountId ?: run { compose = null; return@launch }
        val now = System.currentTimeMillis()
        try {
            io { Comm.mail.saveDraft(id, draftOf(c), c.draftId, now / 1000, offsetMinutes(now)) }
            status = context.getString(R.string.eml_saved_to_drafts)
            compose = null
        } catch (e: Exception) {
            error = e.commText(context)
        }
        refreshList()
    }

    // Accounts

    fun startSetup() {
        setup = AccountSetup()
    }

    /** Fills the servers for the address (known providers, else imap./smtp. of the domain). */
    fun detect(email: String) {
        val s = setup ?: return
        if (!email.contains('@')) { setup = s.copy(email = email); return }
        val p = mailDetectProvider(email)
        setup = s.copy(email = email, imapHost = p.imapHost, imapPort = p.imapPort.toString(), imapSecurity = p.imapSecurity,
            smtpHost = p.smtpHost, smtpPort = p.smtpPort.toString(), smtpSecurity = p.smtpSecurity,
            username = if (s.username.isEmpty() || s.username == s.email) email else s.username, helpUrl = p.helpUrl, tested = false)
    }

    private fun accountOf(s: AccountSetup) = MailAccount(id = "", displayName = s.name.ifBlank { s.email.substringBefore('@') },
        email = s.email.trim(), provider = mailDetectProvider(s.email).provider, imapHost = s.imapHost.trim(),
        imapPort = s.imapPort.toUShortOrNull() ?: 993u, smtpHost = s.smtpHost.trim(), smtpPort = s.smtpPort.toUShortOrNull() ?: 465u,
        username = s.username.ifBlank { s.email }.trim(), imapSecurity = s.imapSecurity, smtpSecurity = s.smtpSecurity,
        auth = cc.off42.mobile.MailAuthKind.PASSWORD, signature = "", aliases = emptyList())

    fun testSetup() = viewModelScope.launch {
        val s = setup ?: return@launch
        busy = true
        status = context.getString(R.string.eml_checking_connection)
        try {
            io { Comm.mail.testAccount(accountOf(s), s.password) }
            setup = setup?.copy(tested = true)
            status = context.getString(R.string.eml_connected_ok)
        } catch (e: Exception) {
            status = null
            error = e.commText(context)
        } finally { busy = false }
    }

    /** Adds the account (password into the Keystore-encrypted store) and downloads its mail. */
    fun addAccount() = viewModelScope.launch {
        val s = setup ?: return@launch
        try {
            val added = io { Comm.mail.addAccount(accountOf(s)).also { Comm.mail.setPassword(it.id, s.password) } }
            setup = null
            accounts = io { Comm.mail.accounts() }
            selectAccount(added.id)
            Background.schedule(context)
            sync()
        } catch (e: Exception) {
            error = e.commText(context)
        }
    }

    fun removeAccount() = viewModelScope.launch {
        val id = accountId ?: return@launch
        runCatching { io { Comm.mail.removeAccount(id) } }.onFailure { error = it.commText(context) }
        accountId = null
        open = null
        reload()
        Background.schedule(context)
    }

    fun clearStatus() { status = null }

    /** Addresses of the shared contacts for the To/Cc fields. */
    fun suggestions(query: String): List<Pair<String, String>> {
        val q = query.substringAfterLast(',').trim()
        if (q.length < 2) return emptyList()
        return runCatching { Comm.contacts.emailSuggestions(q, 5u) }.getOrDefault(emptyList()).map { it.name to it.email }
    }

    fun addToContacts(address: MailAddress) = viewModelScope.launch {
        try {
            io {
                if (Comm.contacts.findByEmail(address.email) == null) Comm.contacts.upsert(contactEntry(address.name.ifEmpty { address.email }, address.email))
            }
            status = context.getString(R.string.eml_contact_added)
        } catch (e: Exception) { error = e.commText(context) }
    }
}

/** Whether an HTML body asks for anything from the network (pictures, styles, frames). */
fun hasRemoteContent(html: String): Boolean =
    Regex("""(?i)(src|background|href\s*=\s*["']?[^"'>]*\.css)\s*=\s*["']?\s*(https?:)?//""").containsMatchIn(html) ||
        Regex("""(?i)url\(\s*["']?\s*(https?:)?//""").containsMatchIn(html) ||
        Regex("""(?i)<link[^>]+href\s*=\s*["']?\s*(https?:)?//""").containsMatchIn(html)
