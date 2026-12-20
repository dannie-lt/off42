package cc.off42.office.comm

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.text.format.DateUtils
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import cc.off42.mobile.CalendarEvent
import cc.off42.mobile.ContactEntry
import cc.off42.mobile.MailAddress
import cc.off42.mobile.MailDraft
import cc.off42.office.ui.SuiteIcons
import cc.off42.office.ui.theme.LocalKit

// Empty records (UniFFI records have no defaults).

fun emptyDraft() = MailDraft(from = MailAddress("", ""), to = emptyList(), cc = emptyList(), bcc = emptyList(), replyTo = emptyList(),
    subject = "", textBody = "", htmlBody = null, attachments = emptyList(), inReplyTo = null, references = emptyList(),
    extraHeaders = emptyList())

fun contactEntry(name: String = "", email: String = "", phone: String = "", source: String = "local") = ContactEntry(
    id = "", name = name, email = email, phone = phone, company = "", com42Slug = "", favorite = false, source = source,
    registeredUserId = "", username = "", isOnline = null, extraEmails = emptyList(), extraPhones = emptyList(), note = "",
    systemId = "", givenName = "", middleName = "", familyName = "", dnccId = "", birthday = "", addresses = emptyList(),
    photoMime = "", photoBase64 = "", vcardExtras = emptyList())

fun newEvent(title: String, start: Long, end: Long, timeZone: String, calendarId: String = "", allDay: Boolean = false) = CalendarEvent(
    id = "", uid = "", calendarId = calendarId, title = title, location = "", notes = "", url = "", allDay = allDay,
    start = start, end = end, timeZone = if (allDay) "" else timeZone, rrule = "", exdates = emptyList(), rdates = emptyList(),
    recurrenceId = null, alarms = emptyList(), status = "", categories = emptyList(), organizer = null, attendees = emptyList(),
    sequence = 0, createdUtc = 0, lastModifiedUtc = 0, source = "local")

/** "Today 14:05", "Yesterday", "12 Mar" — Android's relative date of a Unix time in seconds. */
fun shortTime(context: Context, unixSeconds: Long): String {
    val ms = unixSeconds * 1000
    return if (DateUtils.isToday(ms)) DateUtils.formatDateTime(context, ms, DateUtils.FORMAT_SHOW_TIME)
    else DateUtils.formatDateTime(context, ms, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_MONTH)
}

fun longTime(context: Context, unixSeconds: Long): String = DateUtils.formatDateTime(context, unixSeconds * 1000,
    DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_SHOW_WEEKDAY or DateUtils.FORMAT_ABBREV_ALL)

/** Opens a link or address in another app; false when none can. */
fun openExternal(context: Context, intent: Intent): Boolean = try {
    context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)); true
} catch (_: ActivityNotFoundException) { false }

fun openUrl(context: Context, url: String) = openExternal(context, Intent(Intent.ACTION_VIEW, Uri.parse(url)))

/** A round letter avatar in the accent's soft container. */
@Composable
fun Avatar(name: String, size: Int = 40, tint: Color? = null) {
    val kit = LocalKit.current
    Box(Modifier.size(size.dp).clip(CircleShape).background(tint ?: kit.on), contentAlignment = Alignment.Center) {
        Text(name.trim().firstOrNull()?.uppercase() ?: "?", color = kit.onText, fontWeight = FontWeight.SemiBold, fontSize = (size * 0.42).sp)
    }
}

/** A list row: avatar or icon, title with trailing meta, one or two lines under it. */
@Composable
fun CommRow(title: String, tag: String, subtitle: String? = null, detail: String? = null, meta: String? = null, bold: Boolean = false,
            leading: @Composable (() -> Unit)? = null, trailing: @Composable (() -> Unit)? = null, selected: Boolean = false,
            onLongClick: (() -> Unit)? = null, onClick: () -> Unit) {
    val kit = LocalKit.current
    Row(Modifier.fillMaxWidth().heightIn(min = 64.dp).background(if (selected) kit.sel else Color.Transparent)
        .combinedClickable(onClick = onClick, onLongClick = onLongClick)
        .padding(horizontal = 16.dp, vertical = 10.dp).testTag(tag),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        leading?.invoke()
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(title, Modifier.weight(1f), fontSize = 15.sp, color = kit.text, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    fontWeight = if (bold) FontWeight.Bold else FontWeight.Normal)
                if (meta != null) Text(meta, fontSize = 12.sp, color = if (bold) kit.accentText else kit.sub, maxLines = 1)
            }
            if (!subtitle.isNullOrEmpty()) Text(subtitle, fontSize = 14.sp, color = kit.text, maxLines = 1, overflow = TextOverflow.Ellipsis,
                fontWeight = if (bold) FontWeight.SemiBold else FontWeight.Normal)
            if (!detail.isNullOrEmpty()) Text(detail, fontSize = 13.sp, color = kit.sub, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        trailing?.invoke()
    }
}

/** An empty screen: icon, title and one line. */
@Composable
fun CommEmpty(icon: String, title: String, detail: String? = null, tag: String = "comm-empty", action: @Composable (() -> Unit)? = null) {
    val kit = LocalKit.current
    Column(Modifier.fillMaxSize().padding(32.dp).testTag(tag), verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.size(64.dp).clip(RoundedCornerShape(16.dp)).background(kit.on), contentAlignment = Alignment.Center) {
            Icon(SuiteIcons.named(icon), null, Modifier.size(32.dp), tint = kit.onText)
        }
        Text(title, fontSize = 18.sp, fontWeight = FontWeight.SemiBold, color = kit.text, textAlign = TextAlign.Center)
        if (detail != null) Text(detail, fontSize = 14.sp, color = kit.sub, textAlign = TextAlign.Center)
        action?.invoke()
    }
}

/** System pickers of the communication screens. */
class CommPickers(val openOne: (Array<String>) -> Unit, val openMany: (Array<String>) -> Unit, val create: (String, String) -> Unit)

/**
 * Remembers the system file pickers: open one or several documents, or create one (Save to…). The results go to the
 * callbacks; [create] writes the bytes it was given to the chosen document.
 */
@Composable
fun rememberPickers(onOpen: (List<Uri>) -> Unit, bytesForCreate: () -> ByteArray?, onCreated: (Boolean) -> Unit = {}): CommPickers {
    val context = LocalContext.current
    val one = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { it?.let { uri -> onOpen(listOf(uri)) } }
    val many = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { if (it.isNotEmpty()) onOpen(it) }
    val pendingMime = remember { arrayOf("application/octet-stream") }
    val create = rememberLauncherForActivityResult(object : ActivityResultContracts.CreateDocument("application/octet-stream") {
        override fun createIntent(context: Context, input: String) = super.createIntent(context, input).setType(pendingMime[0])
    }) { uri ->
        if (uri != null) {
            val bytes = bytesForCreate()
            onCreated(bytes != null && runCatching { writeUri(context, uri, bytes) }.isSuccess)
        }
    }
    return remember { CommPickers({ one.launch(it) }, { many.launch(it) }, { name, mime -> pendingMime[0] = mime; create.launch(name) }) }
}
