package cc.off42.office.comm

import android.Manifest
import android.app.AlarmManager
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import cc.off42.mobile.CallsCallEvent
import cc.off42.mobile.CallsCallResponse
import cc.off42.mobile.MailAccount
import cc.off42.mobile.MailSummary
import cc.off42.office.MainActivity
import cc.off42.office.R
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch

/** Settings of the mail screens kept outside the engine. */
object MailPrefs {
    private fun prefs(context: Context) = context.getSharedPreferences("eml42", Context.MODE_PRIVATE)
    fun checkEnabled(context: Context) = prefs(context).getBoolean("check", true)
    fun setCheck(context: Context, on: Boolean) = prefs(context).edit().putBoolean("check", on).apply()
}

/** The notifications of the communication apps: new mail, event alerts and incoming calls. */
object CommNotifications {
    const val MAIL = "mail"
    const val CALENDAR = "calendar"
    const val CALLS = "calls"

    fun allowed(context: Context): Boolean = Build.VERSION.SDK_INT < 33 ||
        ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

    private fun channels(context: Context) {
        if (Build.VERSION.SDK_INT < 26) return
        val manager = context.getSystemService(NotificationManager::class.java)
        if (CommApp.MAIL in commApps) manager.createNotificationChannel(
            NotificationChannel(MAIL, context.getString(R.string.comm_channel_mail), NotificationManager.IMPORTANCE_DEFAULT))
        if (CommApp.CALENDAR in commApps) manager.createNotificationChannel(
            NotificationChannel(CALENDAR, context.getString(R.string.cal_alerts), NotificationManager.IMPORTANCE_HIGH))
        if (CommApp.CALLS in commApps) manager.createNotificationChannel(
            NotificationChannel(CALLS, context.getString(R.string.comm_channel_calls), NotificationManager.IMPORTANCE_HIGH))
    }

    private fun open(context: Context, request: Int, extras: Intent.() -> Unit): PendingIntent =
        PendingIntent.getActivity(context, request, Intent(context, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP).apply(extras),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)

    @Suppress("MissingPermission")
    private fun post(context: Context, id: Int, builder: NotificationCompat.Builder) {
        if (!allowed(context)) return
        channels(context)
        NotificationManagerCompat.from(context).notify(id, builder.build())
    }

    fun newMail(context: Context, account: MailAccount, messages: List<MailSummary>) {
        val newest = messages.maxBy { it.date }
        val from = newest.from.firstOrNull()?.let { it.name.ifEmpty { it.email } } ?: context.getString(R.string.eml_no_sender)
        val title = if (messages.size == 1) from else context.getString(R.string.eml_n_new, messages.size.toLong())
        val text = if (messages.size == 1) newest.subject.ifEmpty { context.getString(R.string.eml_no_subject) } else "$from: ${newest.subject}"
        post(context, ("mail" + account.id).hashCode(), NotificationCompat.Builder(context, MAIL)
            .setSmallIcon(R.drawable.ic_stat_comm).setContentTitle(title).setContentText(text).setSubText(account.email)
            .setAutoCancel(true).setCategory(NotificationCompat.CATEGORY_EMAIL)
            .setContentIntent(open(context, ("mail" + account.id).hashCode()) {
                putExtra(CommGate.EXTRA_COMM, CommApp.MAIL.key)
                putExtra(CommGate.EXTRA_ACCOUNT, account.id)
                putExtra(CommGate.EXTRA_ID, if (messages.size == 1) newest.id else "")
            }))
    }

    fun eventAlert(context: Context, eventId: String, title: String, text: String) {
        post(context, ("event$eventId$text").hashCode(), NotificationCompat.Builder(context, CALENDAR)
            .setSmallIcon(R.drawable.ic_stat_comm).setContentTitle(title).setContentText(text).setAutoCancel(true)
            .setCategory(NotificationCompat.CATEGORY_EVENT).setPriority(NotificationCompat.PRIORITY_HIGH)
            .setContentIntent(open(context, eventId.hashCode()) {
                putExtra(CommGate.EXTRA_COMM, CommApp.CALENDAR.key)
                putExtra(CommGate.EXTRA_ID, eventId)
            }))
    }

    /** An incoming call (found by polling while COM42 runs): Answer opens the call, Decline answers the relay. */
    fun incomingCall(context: Context, event: CallsCallEvent) {
        val encoded = CallRing.encode(event)
        val decline = PendingIntent.getBroadcast(context, event.id.hashCode(), Intent(context, CallActionReceiver::class.java)
            .setAction(CallActionReceiver.DECLINE).putExtra(CommGate.EXTRA_CALL, encoded),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val answer = open(context, event.id.hashCode() + 1) {
            putExtra(CommGate.EXTRA_COMM, CommApp.CALLS.key)
            putExtra(CommGate.EXTRA_CALL, encoded)
        }
        post(context, CALL_ID, NotificationCompat.Builder(context, CALLS)
            .setSmallIcon(R.drawable.ic_stat_comm).setContentTitle(event.fromName.ifEmpty { event.fromUserId })
            .setContentText(context.getString(if (event.audioOnly) R.string.com_incoming_voice else R.string.com_incoming_video))
            .setCategory(NotificationCompat.CATEGORY_CALL).setPriority(NotificationCompat.PRIORITY_MAX).setOngoing(true)
            .setTimeoutAfter(45_000).setContentIntent(answer)
            .addAction(0, context.getString(R.string.com_decline), decline)
            .addAction(0, context.getString(R.string.com_answer), answer))
    }

    fun cancelCall(context: Context) = NotificationManagerCompat.from(context).cancel(CALL_ID)

    private const val CALL_ID = 4242
}

/** A ring as it travels in notification intents: the fields needed to answer it. */
data class CallRing(val callId: String, val fromUserId: String, val fromName: String, val roomSlug: String, val audioOnly: Boolean) {
    companion object {
        fun encode(e: CallsCallEvent) = listOf(e.id, e.fromUserId, e.fromName, e.roomSlug, if (e.audioOnly) "1" else "0")
            .joinToString("\u001f")

        fun decode(text: String): CallRing? = text.split('\u001f').takeIf { it.size == 5 }?.let {
            CallRing(it[0], it[1], it[2], it[3], it[4] == "1")
        }
    }
}

/** Decline from the call notification: answers the relay without opening the app. */
class CallActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val ring = intent.getStringExtra(CommGate.EXTRA_CALL)?.let(CallRing::decode) ?: return
        CommNotifications.cancelCall(context)
        Comm.init(context)
        val pending = goAsync()
        CoroutineScope(Dispatchers.IO).launch {
            try { runCatching { Comm.calls.callRespond(ring.callId, ring.fromUserId, ring.roomSlug, CallsCallResponse.DECLINE, null) } }
            finally { pending.finish() }
        }
    }

    companion object { const val DECLINE = "cc.off42.comm.DECLINE" }
}

/**
 * Event alerts (CAL42): one alarm at the next reminder time; when it fires, every reminder due by then is shown and the
 * next alarm is set. Exact where Android allows it (USE_EXACT_ALARM on Android 13+, else inexact while idle).
 */
object CalendarAlarms {
    private fun prefs(context: Context) = context.getSharedPreferences("cal42", Context.MODE_PRIVATE)

    fun alertsEnabled(context: Context) = prefs(context).getBoolean("alerts", true)
    fun setAlerts(context: Context, on: Boolean) {
        prefs(context).edit().putBoolean("alerts", on).apply()
        schedule(context)
    }

    /** Reminders between two instants (ms): (time, event id, title, occurrence start in ms). */
    fun reminders(fromMs: Long, toMs: Long): List<Reminder> {
        val cal = Comm.calendar
        val list = mutableListOf<Reminder>()
        for (o in cal.occurrencesInRange(fromMs / 1000 - 86_400, toMs / 1000 + 8 * 86_400, "", true)) {
            val event = cal.event(o.eventId) ?: continue
            for (minutes in event.alarms) {
                val at = o.startUtc * 1000 - minutes * 60_000
                if (at in (fromMs + 1)..toMs) list += Reminder(at, o.eventId, o.title, o.startUtc * 1000, o.allDay)
            }
        }
        return list.sortedBy { it.atMs }
    }

    data class Reminder(val atMs: Long, val eventId: String, val title: String, val startMs: Long, val allDay: Boolean)

    fun schedule(context: Context) {
        if (CommApp.CALENDAR !in commApps) return
        Comm.init(context)
        val alarm = context.getSystemService(AlarmManager::class.java)
        val pending = PendingIntent.getBroadcast(context, 1, Intent(context, CalendarAlarmReceiver::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        alarm.cancel(pending)
        if (!alertsEnabled(context)) return
        val now = System.currentTimeMillis()
        val next = runCatching { reminders(now, now + 8 * 86_400_000L).firstOrNull() }.getOrNull() ?: return
        if (Build.VERSION.SDK_INT < 31 || alarm.canScheduleExactAlarms()) {
            alarm.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, next.atMs, pending)
        } else {
            alarm.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, next.atMs, pending)
        }
    }

    /** Shows the reminders due since the last run, then sets the next alarm. */
    fun fire(context: Context) {
        Comm.init(context)
        val prefs = prefs(context)
        val now = System.currentTimeMillis()
        val last = prefs.getLong("fired", now - 15 * 60_000).coerceAtLeast(now - 24 * 3_600_000L)
        val time = java.text.DateFormat.getTimeInstance(java.text.DateFormat.SHORT)
        for (r in runCatching { reminders(last, now + 30_000) }.getOrDefault(emptyList())) {
            val text = if (r.allDay) context.getString(R.string.cal_all_day) else time.format(java.util.Date(r.startMs))
            CommNotifications.eventAlert(context, r.eventId, r.title.ifEmpty { context.getString(R.string.cal_no_title) }, text)
        }
        prefs.edit().putLong("fired", now + 30_000).apply()
        schedule(context)
    }
}

class CalendarAlarmReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val pending = goAsync()
        CoroutineScope(Dispatchers.IO).launch {
            try {
                when (intent.action) {
                    Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_TIMEZONE_CHANGED, Intent.ACTION_TIME_CHANGED,
                    "android.app.action.SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED" -> {
                        if (intent.action == Intent.ACTION_TIMEZONE_CHANGED) {
                            Comm.init(context)
                            runCatching { Comm.calendar.setLocalTimeZone(java.util.TimeZone.getDefault().id) }
                        }
                        CalendarAlarms.schedule(context)
                    }
                    else -> CalendarAlarms.fire(context)
                }
            } finally { pending.finish() }
        }
    }
}
