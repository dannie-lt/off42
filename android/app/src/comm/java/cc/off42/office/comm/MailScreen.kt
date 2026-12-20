package cc.off42.office.comm

import android.Manifest
import android.annotation.SuppressLint
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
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
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.viewmodel.compose.viewModel
import cc.off42.mobile.MailReplyKind
import cc.off42.mobile.MailSecurity
import cc.off42.mobile.MailSummary
import cc.off42.mobile.MailboxRole
import cc.off42.office.R
import cc.off42.office.ui.KitAction
import cc.off42.office.ui.KitActionBar
import cc.off42.office.ui.KitAppBar
import cc.off42.office.ui.KitBanner
import cc.off42.office.ui.KitChip
import cc.off42.office.ui.KitChipRow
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
import cc.off42.office.ui.KitSearchBar
import cc.off42.office.ui.KitSecondaryButton
import cc.off42.office.ui.KitSheet
import cc.off42.office.ui.KitSheetRow
import cc.off42.office.ui.KitSwitch
import cc.off42.office.ui.SuiteIcons
import cc.off42.office.ui.theme.LocalKit

/** EML42: the mailbox list, reading and writing; a list beside the message on wide screens. */
@Composable
fun MailScreen(model: MailModel = viewModel()) {
    val context = LocalContext.current
    val toast = LocalCommToast.current
    val wide = LocalCommWide.current
    LaunchedEffect(model.error) { model.error?.let { toast(it); model.error = null } }
    LaunchedEffect(model.status) { model.status?.let { if (!model.busy) { toast(it); model.clearStatus() } } }
    // Intents: mailto links, files shared to EML42, .eml/.mbox files, a notification.
    LaunchedEffect(CommIntents.mailto, CommIntents.mailFile, CommIntents.mailMessage) {
        CommIntents.mailto?.let { model.write(it, CommIntents.mailFiles); CommIntents.mailto = null; CommIntents.mailFiles = emptyList() }
        CommIntents.mailFile?.let { model.openFile(it); CommIntents.mailFile = null }
        CommIntents.mailMessage?.let { (account, id) -> model.openById(account, id); CommIntents.mailMessage = null }
    }
    val notifications = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {}
    LaunchedEffect(model.accounts.size) {
        if (model.accounts.isNotEmpty() && Build.VERSION.SDK_INT >= 33 && MailPrefs.checkEnabled(context) && !CommNotifications.allowed(context)) {
            notifications.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }

    model.setup?.let { AccountSetupSheet(model, it) }
    val compose = model.compose
    if (compose != null) {
        ComposeScreen(model, compose)
        return
    }
    val open = model.open
    if (!wide && open != null) {
        BackHandler { model.closeMessage() }
        MessageScreen(model)
        return
    }
    Row(Modifier.fillMaxSize()) {
        Box(Modifier.then(if (wide) Modifier.width(400.dp) else Modifier.weight(1f)).fillMaxHeight()) { MailList(model) }
        if (wide) {
            VerticalDivider(color = LocalKit.current.line)
            Box(Modifier.weight(1f).fillMaxHeight()) {
                if (open != null) MessageScreen(model)
                else CommEmpty("envelope", stringResource(R.string.eml_no_message_selected))
            }
        }
    }
}

@Composable
private fun MailList(model: MailModel) {
    val kit = LocalKit.current
    val context = LocalContext.current
    val resources = androidx.compose.ui.platform.LocalResources.current
    var searching by rememberSaveable { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    var boxes by remember { mutableStateOf(false) }
    var settings by remember { mutableStateOf(false) }
    var confirmRemove by remember { mutableStateOf(false) }
    val pickers = rememberPickers(onOpen = { uris ->
        uris.forEach { uri ->
            val (name, bytes) = runCatching { readUri(context, uri) }.getOrNull() ?: return@forEach
            model.importFile(name, bytes)
        }
    }, bytesForCreate = { model.exportMbox() }, onCreated = { if (it) model.error = resources.getString(R.string.eml_saved_to_files) })
    val openMenu = LocalCommMenu.current
    Column(Modifier.fillMaxSize()) {
        val account = model.account
        if (searching) {
            KitSearchBar(model.query, { model.query = it; model.refreshList() }, stringResource(R.string.eml_search_mail),
                onBack = { searching = false; model.query = ""; model.refreshList() }, fieldTag = "mail-search")
        } else {
            val box = model.currentMailbox
            KitAppBar(box?.let { mailboxTitle(it.role, it.name) } ?: stringResource(R.string.comm_mail), account?.email,
                navIcon = commNavIcon(), navLabel = stringResource(R.string.menu), navTag = "comm-menu", onNav = { openMenu?.invoke() },
                titleTag = "mail-title") {
                if (account != null) {
                    KitIconButton("search", stringResource(R.string.eml_search_mail), "mail-search-open", { searching = true })
                    KitIconButton("refresh", stringResource(R.string.eml_get_new_mail), "mail-sync", { model.sync() }, enabled = !model.busy)
                }
                Box {
                    KitIconButton("more", stringResource(R.string.more_options), "mail-more", { menu = true })
                    KitMenu(menu, { menu = false }) {
                        if (account != null) KitMenuItem("folder", stringResource(R.string.eml_mailboxes), "mail-boxes") { menu = false; boxes = true }
                        KitMenuItem("plus", stringResource(R.string.eml_connect_mailbox), "mail-add-account") { menu = false; model.startSetup() }
                        if (account != null) {
                            KitMenuItem("download", stringResource(R.string.eml_import_mail), "mail-import") { menu = false; pickers.openMany(arrayOf("message/rfc822", "application/mbox", "application/octet-stream", "text/plain")) }
                            KitMenuItem("upload", stringResource(R.string.eml_export_mbox), "mail-export") {
                                menu = false
                                pickers.create("${model.currentMailbox?.name ?: "Mail"}.mbox", "application/mbox")
                            }
                        }
                        KitMenuItem("settings", stringResource(R.string.eml_settings), "mail-settings") { menu = false; settings = true }
                        if (account != null) {
                            KitMenuDivider()
                            KitMenuItem("trash", stringResource(R.string.eml_remove_item, account.email), "mail-remove-account", danger = true) {
                                menu = false; confirmRemove = true
                            }
                        }
                    }
                }
            }
        }
        if (model.busy) LinearProgressIndicator(Modifier.fillMaxWidth().testTag("mail-busy"))
        model.loadError?.let { KitBanner(it, tag = "mail-load-error") }
        if (account == null) {
            CommEmpty("envelope", stringResource(R.string.eml_connect_your_mail), stringResource(R.string.comm_mail_welcome), tag = "mail-welcome") {
                KitPrimaryButton(stringResource(R.string.eml_connect_mailbox), "mail-connect", { model.startSetup() })
            }
            return@Column
        }
        KitChipRow {
            MailFilter.entries.forEach { f ->
                KitChip(stringResource(when (f) {
                    MailFilter.ALL -> R.string.eml_filter_all
                    MailFilter.UNREAD -> R.string.eml_filter_unread
                    MailFilter.ATTACHMENTS -> R.string.eml_filter_attachments
                }), model.filter == f, "mail-filter-${f.name.lowercase()}") { model.filter = f; model.refreshList() }
            }
        }
        Box(Modifier.weight(1f)) {
            if (model.messages.isEmpty()) {
                CommEmpty("envelope", stringResource(if (model.query.isNotBlank()) R.string.eml_nothing_found else R.string.eml_no_messages))
            } else {
                LazyColumn(Modifier.fillMaxSize().testTag("mail-list"), contentPadding = cc.off42.office.ui.KitFabClearance) {
                    items(model.messages, key = { it.id }) { m -> MessageRow(model, m) }
                }
            }
            KitFab("pen", stringResource(R.string.eml_write), "mail-write", { model.write() },
                Modifier.align(Alignment.BottomEnd).padding(16.dp))
        }
    }
    if (boxes) MailboxesSheet(model) { boxes = false }
    if (settings) MailSettingsSheet { settings = false }
    if (confirmRemove) model.account?.let { account ->
        AlertDialog(onDismissRequest = { confirmRemove = false },
            title = { Text(stringResource(R.string.eml_remove_q, account.email)) },
            text = { Text(stringResource(R.string.eml_remove_note)) },
            confirmButton = { TextButton({ confirmRemove = false; model.removeAccount() }, Modifier.testTag("mail-remove-confirm")) { Text(stringResource(R.string.eml_remove)) } },
            dismissButton = { TextButton({ confirmRemove = false }) { Text(stringResource(R.string.cancel)) } })
    }
}

@Composable
private fun MessageRow(model: MailModel, m: MailSummary) {
    val context = LocalContext.current
    val kit = LocalKit.current
    val from = m.from.firstOrNull()?.let { it.name.ifEmpty { it.email } } ?: stringResource(R.string.eml_no_sender)
    val drafts = model.currentMailbox?.role == MailboxRole.DRAFTS
    CommRow(title = if (drafts) cc.off42.mobile.mailFormatAddresses(m.to).ifEmpty { stringResource(R.string.eml_draft) } else from,
        tag = "mail-row-${m.id}", subtitle = m.subject.ifEmpty { stringResource(R.string.eml_no_subject) }, detail = m.snippet,
        meta = shortTime(context, m.date), bold = !m.flags.seen, selected = model.open?.id == m.id,
        leading = { Avatar(from) },
        trailing = {
            Column(horizontalAlignment = Alignment.End) {
                if (m.flags.flagged) Icon(SuiteIcons.named("star"), stringResource(R.string.eml_important), Modifier.size(16.dp), tint = kit.accentText)
                if (m.attachmentNames.isNotEmpty()) Icon(SuiteIcons.named("attach"), null, Modifier.size(16.dp), tint = kit.sub)
            }
        }) {
        if (drafts) model.editDraft(m) else model.openMessage(m)
    }
}

@Composable
fun mailboxTitle(role: MailboxRole, name: String): String = when (role) {
    MailboxRole.INBOX -> stringResource(R.string.eml_inbox)
    MailboxRole.SENT -> stringResource(R.string.eml_sent)
    MailboxRole.DRAFTS -> stringResource(R.string.eml_drafts)
    MailboxRole.TRASH -> stringResource(R.string.eml_trash)
    MailboxRole.ARCHIVE -> stringResource(R.string.eml_archive)
    MailboxRole.OUTBOX -> stringResource(R.string.eml_outbox)
    MailboxRole.FLAGGED -> stringResource(R.string.eml_important)
    else -> name
}

@Composable
private fun MailboxesSheet(model: MailModel, onDismiss: () -> Unit) {
    KitSheet(stringResource(R.string.eml_mailboxes), "mail-boxes-sheet", onDismiss) {
        if (model.accounts.size > 1) {
            KitLabel(stringResource(R.string.cal_accounts))
            KitChoices(model.accounts, model.account, { it.email }, { "mail-account-${it.email}" }) { model.selectAccount(it.id) }
        }
        model.mailboxes.filter { it.selectable || it.localOnly }.forEach { box ->
            KitSheetRow(if (box.role == MailboxRole.INBOX) "envelope" else "folder", mailboxTitle(box.role, box.name), "mail-box-${box.path}",
                trailing = { if (box.unread > 0u) Text(box.unread.toString(), color = LocalKit.current.accentText, fontSize = 13.sp) }) {
                model.selectMailbox(box.path)
                onDismiss()
            }
        }
    }
}

@Composable
private fun MailSettingsSheet(onDismiss: () -> Unit) {
    val context = LocalContext.current
    var check by remember { mutableStateOf(MailPrefs.checkEnabled(context)) }
    KitSheet(stringResource(R.string.eml_settings), "mail-settings-sheet", onDismiss) {
        KitOption(stringResource(R.string.comm_mail_check), stringResource(R.string.comm_mail_check_note), "mail-check-option") {
            KitSwitch(check, "mail-check") { on ->
                check = on
                MailPrefs.setCheck(context, on)
                Background.schedule(context)
            }
        }
        Text(stringResource(R.string.comm_mail_keystore_note), fontSize = 13.sp, color = LocalKit.current.sub)
        Text(stringResource(R.string.eml_local_note), fontSize = 13.sp, color = LocalKit.current.sub)
    }
}

/** Connect Mailbox: address, password, servers (found automatically, editable), Test Connection, Add. */
@Composable
private fun AccountSetupSheet(model: MailModel, s: AccountSetup) {
    val context = LocalContext.current
    var servers by remember { mutableStateOf(false) }
    KitSheet(stringResource(R.string.eml_connect_mailbox), "mail-setup", { model.setup = null },
        primary = stringResource(R.string.eml_add) to { model.addAccount() },
        primaryEnabled = s.email.contains('@') && s.password.isNotEmpty() && s.imapHost.isNotBlank() && s.smtpHost.isNotBlank() && !model.busy) {
        Text(stringResource(R.string.comm_mail_setup_note), fontSize = 13.sp, color = LocalKit.current.sub)
        KitField(s.email, { model.detect(it) }, "setup-email", stringResource(R.string.eml_email),
            keyboard = KeyboardOptions(keyboardType = KeyboardType.Email))
        KitField(s.name, { model.setup = s.copy(name = it) }, "setup-name", stringResource(R.string.eml_name))
        SecretField(s.password, { model.setup = s.copy(password = it, tested = false) }, "setup-password", stringResource(R.string.eml_password_or_app))
        if (s.helpUrl.isNotEmpty()) KitSecondaryButton(stringResource(R.string.eml_create_app_password), "setup-help", { openUrl(context, s.helpUrl) })
        KitSheetRow("settings", stringResource(R.string.eml_servers), "setup-servers",
            subtitle = if (s.imapHost.isEmpty()) null else "${s.imapHost} · ${s.smtpHost}") { servers = !servers }
        if (servers) {
            KitLabel(stringResource(R.string.eml_imap_server))
            KitField(s.imapHost, { model.setup = s.copy(imapHost = it, tested = false) }, "setup-imap-host", stringResource(R.string.eml_imap_server))
            KitField(s.imapPort, { model.setup = s.copy(imapPort = it.filter(Char::isDigit), tested = false) }, "setup-imap-port", "IMAP port",
                keyboard = KeyboardOptions(keyboardType = KeyboardType.Number))
            SecurityChoice(s.imapSecurity, "imap") { model.setup = s.copy(imapSecurity = it, tested = false) }
            KitLabel(stringResource(R.string.eml_smtp_server))
            KitField(s.smtpHost, { model.setup = s.copy(smtpHost = it, tested = false) }, "setup-smtp-host", stringResource(R.string.eml_smtp_server))
            KitField(s.smtpPort, { model.setup = s.copy(smtpPort = it.filter(Char::isDigit), tested = false) }, "setup-smtp-port", "SMTP port",
                keyboard = KeyboardOptions(keyboardType = KeyboardType.Number))
            SecurityChoice(s.smtpSecurity, "smtp") { model.setup = s.copy(smtpSecurity = it, tested = false) }
            KitField(s.username, { model.setup = s.copy(username = it, tested = false) }, "setup-username", stringResource(R.string.comm_mail_username))
        }
        KitSecondaryButton(stringResource(if (s.tested) R.string.eml_connected_ok else R.string.eml_test_connection), "setup-test",
            { model.testSetup() }, Modifier.fillMaxWidth(), enabled = !model.busy && s.password.isNotEmpty() && s.imapHost.isNotBlank())
        if (model.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    }
}

@Composable
private fun SecurityChoice(value: MailSecurity, tag: String, onSelect: (MailSecurity) -> Unit) {
    KitChoices(listOf(MailSecurity.TLS, MailSecurity.START_TLS, MailSecurity.PLAIN), value, {
        when (it) {
            MailSecurity.TLS -> "SSL/TLS"
            MailSecurity.START_TLS -> "STARTTLS"
            else -> stringResource(R.string.comm_mail_no_encryption)
        }
    }, { "setup-$tag-${it.name.lowercase()}" }, onSelect)
}

/** A password field: the characters are hidden; nothing is kept outside the Keystore-encrypted store. */
@Composable
fun SecretField(value: String, onValue: (String) -> Unit, tag: String, label: String) {
    val kit = LocalKit.current
    Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).clip(RoundedCornerShape(6.dp)).background(kit.surf).padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f)) {
            if (value.isEmpty()) Text(label, color = kit.dim, fontSize = 16.sp)
            androidx.compose.foundation.text.BasicTextField(value, onValue, singleLine = true,
                visualTransformation = PasswordVisualTransformation(),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                textStyle = androidx.compose.ui.text.TextStyle(color = kit.text, fontSize = 16.sp),
                cursorBrush = androidx.compose.ui.graphics.SolidColor(kit.accent),
                modifier = Modifier.fillMaxWidth().testTag(tag))
        }
    }
}

/** A message: headers, the remote-content strip, the body (HTML in a locked-down WebView), attachments, actions. */
@Composable
private fun MessageScreen(model: MailModel) {
    val m = model.open ?: return
    val context = LocalContext.current
    val resources = androidx.compose.ui.platform.LocalResources.current
    val kit = LocalKit.current
    var menu by remember { mutableStateOf(false) }
    var saveIndex by remember { mutableStateOf<UInt?>(null) }
    val pickers = rememberPickers(onOpen = {}, bytesForCreate = {
        saveIndex?.let { model.attachmentBytes(it) } ?: model.rawMessage()
    }, onCreated = { if (it) model.error = resources.getString(R.string.eml_saved_to_files) })
    val share = cc.off42.office.ui.rememberShare()
    val fromFile = model.fileMessage != null
    Column(Modifier.fillMaxSize()) {
        KitAppBar(m.subject.ifEmpty { stringResource(R.string.eml_no_subject) }, navIcon = if (LocalCommWide.current) null else "back",
            navLabel = stringResource(R.string.back), navTag = "message-back", onNav = { model.closeMessage() }, titleTag = "message-subject") {
            Box {
                KitIconButton("more", stringResource(R.string.more_options), "message-more", { menu = true })
                KitMenu(menu, { menu = false }) {
                    if (!fromFile) {
                        val summary = model.messages.find { it.id == m.id }
                        KitMenuItem("envelope", stringResource(R.string.eml_mark_unread), "message-unread") { menu = false; summary?.let { model.setSeen(it, false) } }
                        KitMenuItem("star", stringResource(if (m.flags.flagged) R.string.eml_remove_important else R.string.eml_mark_important), "message-flag") {
                            menu = false; summary?.let { model.setFlagged(it, !m.flags.flagged) }
                        }
                    } else {
                        KitMenuItem("download", stringResource(R.string.comm_mail_import_message), "message-import", enabled = model.account != null) {
                            menu = false; model.importOpenFile()
                        }
                    }
                    KitMenuItem("share", stringResource(R.string.eml_share_eml), "message-share") {
                        menu = false; model.rawMessage()?.let { share("${m.subject.ifEmpty { "message" }.take(60)}.eml", "message/rfc822", it) }
                    }
                    KitMenuItem("download", stringResource(R.string.eml_save_eml_files), "message-save") {
                        menu = false; saveIndex = null; pickers.create("${m.subject.ifEmpty { "message" }.take(60)}.eml", "message/rfc822")
                    }
                    m.from.firstOrNull()?.let { sender ->
                        KitMenuItem("person", stringResource(R.string.eml_add_to_contacts), "message-add-contact") { menu = false; model.addToContacts(sender) }
                    }
                }
            }
        }
        Column(Modifier.weight(1f).fillMaxWidth()) {
            Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                val sender = m.from.firstOrNull()
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Avatar(sender?.name?.ifEmpty { sender.email } ?: "?")
                    Column(Modifier.weight(1f)) {
                        Text(sender?.let { it.name.ifEmpty { it.email } } ?: stringResource(R.string.eml_no_sender), fontWeight = FontWeight.SemiBold,
                            color = kit.text, modifier = Modifier.testTag("message-from"))
                        if (sender != null && sender.name.isNotEmpty()) Text(sender.email, fontSize = 12.sp, color = kit.sub)
                    }
                    Text(shortTime(context, m.date), fontSize = 12.sp, color = kit.sub)
                }
                if (m.to.isNotEmpty()) Text(stringResource(R.string.eml_to_list, cc.off42.mobile.mailFormatAddresses(m.to)), fontSize = 13.sp, color = kit.sub)
                if (m.cc.isNotEmpty()) Text(stringResource(R.string.eml_pdf_cc, cc.off42.mobile.mailFormatAddresses(m.cc)), fontSize = 13.sp, color = kit.sub)
            }
            HorizontalDivider(color = kit.line)
            val html = model.openHtml
            val allowed = m.id in model.remoteAllowed || (fromFile && "file" in model.remoteAllowed)
            if (html != null && hasRemoteContent(html) && !allowed) {
                KitBanner(stringResource(R.string.eml_remote_hidden), listOf(stringResource(R.string.eml_load_remote) to {
                    model.allowRemote(if (fromFile) "file" else m.id)
                }), tag = "remote-banner")
            }
            val attachments = m.attachments.filter { !it.inline || it.contentId.isEmpty() }
            if (attachments.isNotEmpty()) {
                Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp)) {
                    attachments.forEach { a ->
                        KitSheetRow("attach", a.filename.ifEmpty { "attachment" }, "attachment-${a.index}",
                            subtitle = android.text.format.Formatter.formatShortFileSize(context, a.size.toLong())) {
                            saveIndex = a.index
                            pickers.create(a.filename.ifEmpty { "attachment" }, a.mimeType.ifEmpty { "application/octet-stream" })
                        }
                    }
                }
            }
            if (html != null) {
                MailHtml(html, allowed, Modifier.weight(1f).fillMaxWidth())
            } else {
                Text(m.displayText, Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(16.dp).testTag("message-body"),
                    color = kit.text, fontSize = 15.sp)
            }
        }
        if (!fromFile) {
            KitActionBar(listOf(
                KitAction("back", stringResource(R.string.eml_reply), "message-reply") { model.reply(MailReplyKind.REPLY) },
                KitAction("sendBack", stringResource(R.string.eml_reply_all), "message-reply-all") { model.reply(MailReplyKind.REPLY_ALL) },
                KitAction("next", stringResource(R.string.eml_forward), "message-forward") { model.reply(MailReplyKind.FORWARD) },
                KitAction("archive", stringResource(R.string.eml_archive), "message-archive") { model.archive(m.id) },
                KitAction("trash", stringResource(R.string.eml_delete), "message-delete", danger = true) { model.delete(m.id) },
            ))
        }
    }
}

/**
 * An HTML body in a WebView with scripts, file and content access off. Remote pictures, styles and frames stay
 * blocked until the user taps Load for this message; links open in the browser.
 */
@SuppressLint("SetJavaScriptEnabled")
@Composable
private fun MailHtml(html: String, allowRemote: Boolean, modifier: Modifier) {
    val context = LocalContext.current
    AndroidView(factory = {
        WebView(it).apply {
            settings.javaScriptEnabled = false
            settings.allowFileAccess = false
            settings.allowContentAccess = false
            settings.domStorageEnabled = false
            settings.loadWithOverviewMode = true
            settings.useWideViewPort = true
            settings.builtInZoomControls = true
            settings.displayZoomControls = false
            webViewClient = object : WebViewClient() {
                override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                    openExternal(context, Intent(Intent.ACTION_VIEW, request.url))
                    return true
                }
            }
        }
    }, update = { view ->
        view.settings.blockNetworkLoads = !allowRemote
        view.settings.blockNetworkImage = !allowRemote
        val key = html.hashCode() * 31 + if (allowRemote) 1 else 0
        if (view.tag != key) {
            view.tag = key
            view.loadDataWithBaseURL(null, html, "text/html", "utf-8", null)
        }
    }, modifier = modifier.testTag("message-html"))
}

/** Writing a message: To, Cc, Bcc with suggestions from the shared contacts, subject, text, attachments. */
@Composable
private fun ComposeScreen(model: MailModel, c: Compose) {
    val kit = LocalKit.current
    var ask by remember { mutableStateOf(false) }
    var copies by rememberSaveable { mutableStateOf(c.cc.isNotEmpty() || c.bcc.isNotEmpty()) }
    val pickers = rememberPickers(onOpen = { model.attach(it) }, bytesForCreate = { null })
    val dirty = c.to.isNotBlank() || c.subject.isNotBlank() || c.body.isNotBlank() || c.attachments.isNotEmpty()
    BackHandler { if (dirty) ask = true else model.compose = null }
    Column(Modifier.fillMaxSize().imePadding()) {
        KitAppBar(stringResource(R.string.eml_new_message), model.account?.email, navIcon = "close", navLabel = stringResource(R.string.cancel),
            navTag = "compose-close", onNav = { if (dirty) ask = true else model.compose = null }, titleTag = "compose-title") {
            KitIconButton("attach", stringResource(R.string.eml_attach), "compose-attach", { pickers.openMany(arrayOf("*/*")) })
            KitIconButton("arrow", stringResource(R.string.eml_send), "compose-send", { model.send() }, enabled = !model.busy, tint = kit.accentText)
        }
        if (model.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)) {
            AddressField(model, stringResource(R.string.eml_to), c.to, "compose-to") { model.compose = c.copy(to = it) }
            if (copies) {
                AddressField(model, stringResource(R.string.eml_cc), c.cc, "compose-cc") { model.compose = c.copy(cc = it) }
                AddressField(model, "Bcc", c.bcc, "compose-bcc") { model.compose = c.copy(bcc = it) }
            } else {
                Text(stringResource(R.string.comm_mail_cc_bcc), color = kit.accentText, fontSize = 14.sp,
                    modifier = Modifier.clickable { copies = true }.padding(vertical = 4.dp).testTag("compose-copies"))
            }
            KitField(c.subject, { model.compose = c.copy(subject = it) }, "compose-subject", stringResource(R.string.eml_subject))
            c.attachments.forEachIndexed { i, a ->
                KitSheetRow("attach", a.filename, "compose-attachment-$i",
                    subtitle = android.text.format.Formatter.formatShortFileSize(LocalContext.current, a.data.size.toLong()),
                    trailing = { KitIconButton("close", stringResource(R.string.eml_remove), "compose-attachment-remove-$i",
                        { model.compose = c.copy(attachments = c.attachments.filterIndexed { j, _ -> j != i }) }) }) {}
            }
            Box(Modifier.fillMaxWidth().heightIn(min = 240.dp).clip(RoundedCornerShape(6.dp)).background(kit.surf).padding(12.dp)) {
                if (c.body.isEmpty()) Text(stringResource(R.string.eml_message_text), color = kit.dim, fontSize = 16.sp)
                androidx.compose.foundation.text.BasicTextField(c.body, { model.compose = c.copy(body = it) },
                    textStyle = androidx.compose.ui.text.TextStyle(color = kit.text, fontSize = 16.sp),
                    cursorBrush = androidx.compose.ui.graphics.SolidColor(kit.accent),
                    modifier = Modifier.fillMaxWidth().testTag("compose-body"))
            }
        }
    }
    if (ask) AlertDialog(onDismissRequest = { ask = false }, title = { Text(stringResource(R.string.eml_keep_draft_q)) },
        confirmButton = { TextButton({ ask = false; model.saveDraft() }, Modifier.testTag("compose-keep")) { Text(stringResource(R.string.eml_save_draft)) } },
        dismissButton = { TextButton({ ask = false; model.compose = null }, Modifier.testTag("compose-discard")) { Text(stringResource(R.string.eml_delete_draft)) } })
}

@Composable
private fun AddressField(model: MailModel, label: String, value: String, tag: String, onValue: (String) -> Unit) {
    Column {
        KitField(value, onValue, tag, label, keyboard = KeyboardOptions(keyboardType = KeyboardType.Email))
        val suggestions = remember(value) { model.suggestions(value) }
        suggestions.forEach { (name, email) ->
            Text("$name <$email>", fontSize = 14.sp, color = LocalKit.current.accentText,
                modifier = Modifier.fillMaxWidth().clickable {
                    val head = value.substringBeforeLast(',', "").trim()
                    onValue((if (head.isEmpty()) "" else "$head, ") + "$name <$email>, ")
                }.padding(vertical = 8.dp, horizontal = 4.dp).testTag("$tag-suggestion"))
        }
    }
}
