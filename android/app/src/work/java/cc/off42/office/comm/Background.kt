package cc.off42.office.comm

import android.content.Context
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import cc.off42.mobile.MailboxRole
import java.util.concurrent.TimeUnit

/**
 * Background work of EML42 and CAL42 (WorkManager, only with a network): the mail check every 15 minutes (new mail in
 * each account's Inbox, a notification for messages that arrived) and the calendar subscriptions every hour.
 * Nothing runs until an account or a subscription exists; the user can turn the mail check off in Mail settings.
 */
object Background {
    private const val MAIL = "eml42-check"
    private const val CALENDAR = "cal42-subscriptions"

    fun schedule(context: Context) {
        Comm.init(context)
        val work = WorkManager.getInstance(context)
        val online = Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()
        if (CommApp.MAIL in commApps && MailPrefs.checkEnabled(context) && runCatching { Comm.mail.accounts().isNotEmpty() }.getOrDefault(false)) {
            work.enqueueUniquePeriodicWork(MAIL, ExistingPeriodicWorkPolicy.KEEP,
                PeriodicWorkRequestBuilder<MailCheckWorker>(15, TimeUnit.MINUTES).setConstraints(online).build())
        } else {
            work.cancelUniqueWork(MAIL)
        }
        if (CommApp.CALENDAR in commApps && runCatching { Comm.calendar.calendars().any { it.subscription != null } }.getOrDefault(false)) {
            work.enqueueUniquePeriodicWork(CALENDAR, ExistingPeriodicWorkPolicy.KEEP,
                PeriodicWorkRequestBuilder<CalendarRefreshWorker>(1, TimeUnit.HOURS).setConstraints(online).build())
        } else {
            work.cancelUniqueWork(CALENDAR)
        }
    }
}

/** Checks each account's Inbox and notifies about mail that arrived since the last check. */
class MailCheckWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        Comm.init(applicationContext)
        val mail = Comm.mail
        for (account in mail.accounts()) {
            if (!runCatching { mail.hasPassword(account.id) }.getOrDefault(false)) continue
            val inbox = runCatching { mail.ensureMailbox(account.id, MailboxRole.INBOX) }.getOrNull() ?: continue
            val before = runCatching { mail.messages(account.id, inbox.path).map { it.id }.toSet() }.getOrDefault(emptySet())
            val report = runCatching { mail.syncAccount(account.id, 50u, listOf(inbox.path)) }.getOrElse { return Result.retry() }
            runCatching { mail.sendOutbox(account.id) }
            if (report.newMessages == 0u) continue
            val fresh = mail.messages(account.id, inbox.path).filter { it.id !in before && !it.flags.seen }
            if (fresh.isNotEmpty()) CommNotifications.newMail(applicationContext, account, fresh)
        }
        return Result.success()
    }
}

/** Downloads the calendar subscriptions that are due, then sets the event alerts again. */
class CalendarRefreshWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        Comm.init(applicationContext)
        Comm.calendar.refreshDueSubscriptions()
        CalendarAlarms.schedule(applicationContext)
        return Result.success()
    }
}
