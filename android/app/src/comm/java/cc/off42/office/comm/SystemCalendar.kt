package cc.off42.office.comm

import android.Manifest
import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager
import android.provider.CalendarContract
import androidx.core.content.ContextCompat
import cc.off42.mobile.CalendarEvent
import cc.off42.mobile.calExportIcs
import cc.off42.mobile.calLocalToUtc
import cc.off42.mobile.calUtcToLocal
import java.util.TimeZone

/**
 * The device's calendars (Google, Exchange and other accounts, through CalendarContract) in CAL42, only after the user
 * turned "Device calendars" on and Android granted READ_CALENDAR / WRITE_CALENDAR. Each device calendar is mirrored
 * into a CAL42 calendar of the same name (events a year back and two ahead, repeats kept as RRULE); an event of CAL42
 * can be copied to a device calendar. Nothing leaves the device through CAL42.
 */
object SystemCalendar {
    private const val PREFS = "cal42-device"
    private const val UID_PREFIX = "android-"

    fun readable(context: Context) =
        ContextCompat.checkSelfPermission(context, Manifest.permission.READ_CALENDAR) == PackageManager.PERMISSION_GRANTED

    fun writable(context: Context) =
        ContextCompat.checkSelfPermission(context, Manifest.permission.WRITE_CALENDAR) == PackageManager.PERMISSION_GRANTED

    fun enabled(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getBoolean("on", false)

    fun setEnabled(context: Context, on: Boolean) {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        prefs.edit().putBoolean("on", on).apply()
        if (!on) {
            // Turning sync off removes the mirrored calendars (the device keeps its own events).
            for (key in prefs.all.keys.filter { it.startsWith("cal:") }) {
                prefs.getString(key, null)?.let { id -> runCatching { Comm.calendar.removeCalendar(id) } }
                prefs.edit().remove(key).apply()
            }
        }
    }

    data class DeviceCalendar(val id: Long, val name: String, val color: Int, val writable: Boolean)

    fun deviceCalendars(context: Context): List<DeviceCalendar> {
        if (!readable(context)) return emptyList()
        val list = mutableListOf<DeviceCalendar>()
        context.contentResolver.query(CalendarContract.Calendars.CONTENT_URI, arrayOf(CalendarContract.Calendars._ID,
            CalendarContract.Calendars.CALENDAR_DISPLAY_NAME, CalendarContract.Calendars.CALENDAR_COLOR,
            CalendarContract.Calendars.CALENDAR_ACCESS_LEVEL, CalendarContract.Calendars.VISIBLE), null, null, null)?.use { c ->
            while (c.moveToNext()) {
                if (c.getInt(4) == 0) continue
                list += DeviceCalendar(c.getLong(0), c.getString(1).orEmpty(), c.getInt(2),
                    c.getInt(3) >= CalendarContract.Calendars.CAL_ACCESS_CONTRIBUTOR)
            }
        }
        return list
    }

    /** Mirrors the device calendars into CAL42; returns the number of events read. */
    fun sync(context: Context): Int {
        if (!enabled(context) || !readable(context)) return 0
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val cal = Comm.calendar
        val mirroredIds = mirrored(context)
        val localUids = cal.events().filter { it.calendarId !in mirroredIds }.map { it.uid }.toSet()
        val now = System.currentTimeMillis()
        var total = 0
        val seen = mutableSetOf<String>()
        for (device in deviceCalendars(context)) {
            val key = "cal:${device.id}"
            val color = String.format("#%06X", device.color and 0xFFFFFF)
            val calendarId = prefs.getString(key, null)?.takeIf { id -> cal.calendar(id) != null }
                ?: cal.addCalendar(device.name.ifEmpty { "Device" }, color).id.also { prefs.edit().putString(key, it).apply() }
            seen += key
            val events = mutableListOf<CalendarEvent>()
            context.contentResolver.query(CalendarContract.Events.CONTENT_URI, arrayOf(CalendarContract.Events._ID, CalendarContract.Events.TITLE,
                CalendarContract.Events.DTSTART, CalendarContract.Events.DTEND, CalendarContract.Events.DURATION, CalendarContract.Events.ALL_DAY,
                CalendarContract.Events.EVENT_TIMEZONE, CalendarContract.Events.RRULE, CalendarContract.Events.EVENT_LOCATION,
                CalendarContract.Events.DESCRIPTION, CalendarContract.Events.UID_2445),
                "${CalendarContract.Events.CALENDAR_ID} = ? AND ${CalendarContract.Events.DELETED} = 0 AND " +
                    "(${CalendarContract.Events.RRULE} IS NOT NULL OR ${CalendarContract.Events.DTSTART} >= ?) AND ${CalendarContract.Events.DTSTART} <= ?",
                arrayOf(device.id.toString(), (now - 365L * 86_400_000).toString(), (now + 2 * 365L * 86_400_000).toString()), null)?.use { c ->
                while (c.moveToNext()) {
                    val uid2445 = c.getString(10).orEmpty()
                    // Events CAL42 copied to the device stay as they are in CAL42.
                    if (uid2445.isNotEmpty() && uid2445 in localUids) continue
                    val allDay = c.getInt(5) != 0
                    val startMs = c.getLong(2)
                    val endMs = if (!c.isNull(3)) c.getLong(3) else startMs + durationMs(c.getString(4), allDay)
                    val tz = if (allDay) "" else c.getString(6)?.takeIf { cc.off42.mobile.calIsValidTimeZone(it) } ?: TimeZone.getDefault().id
                    val start = if (allDay) startMs / 1000 else calUtcToLocal(startMs / 1000, tz)
                    val end = if (allDay) endMs / 1000 else calUtcToLocal(endMs / 1000, tz)
                    events += newEvent(c.getString(1).orEmpty(), start, maxOf(end, start), tz, calendarId, allDay).copy(
                        uid = "$UID_PREFIX${device.id}-${c.getLong(0)}@device", rrule = c.getString(7).orEmpty().removePrefix("RRULE:"),
                        location = c.getString(8).orEmpty(), notes = c.getString(9).orEmpty())
                }
            }
            total += events.size
            val keep = events.map { it.uid }.toSet()
            for (old in cal.eventsInCalendar(calendarId)) if (old.uid !in keep) runCatching { cal.deleteEvent(old.id) }
            if (events.isNotEmpty()) cal.importIcs(calExportIcs(events, device.name, now / 1000), calendarId)
        }
        for (key in prefs.all.keys.filter { it.startsWith("cal:") && it !in seen }) {
            prefs.getString(key, null)?.let { id -> runCatching { cal.removeCalendar(id) } }
            prefs.edit().remove(key).apply()
        }
        return total
    }

    /** The calendar ids CAL42 mirrors from the device (read-only in CAL42: edit them in their own app). */
    fun mirrored(context: Context): Set<String> = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).all
        .filterKeys { it.startsWith("cal:") }.values.filterIsInstance<String>().toSet()

    private fun durationMs(duration: String?, allDay: Boolean): Long {
        val d = duration ?: return if (allDay) 86_400_000 else 3_600_000
        val m = Regex("""P(?:(\d+)W)?(?:(\d+)D)?(?:T(?:(\d+)H)?(?:(\d+)M)?(?:(\d+)S)?)?""").find(d) ?: return 3_600_000
        val (w, day, h, min, s) = m.destructured
        return ((w.toLongOrNull() ?: 0) * 7 * 86_400 + (day.toLongOrNull() ?: 0) * 86_400 + (h.toLongOrNull() ?: 0) * 3600 +
            (min.toLongOrNull() ?: 0) * 60 + (s.toLongOrNull() ?: 0)) * 1000
    }

    /** Copies an event of CAL42 into a device calendar (keeping its UID, so the mirror does not import it back). */
    fun copyToDevice(context: Context, event: CalendarEvent, device: DeviceCalendar) {
        val tz = event.timeZone.ifEmpty { "UTC" }
        val startMs = if (event.allDay) event.start * 1000 else calLocalToUtc(event.start, tz, tz) * 1000
        val endMs = if (event.allDay) event.end * 1000 else calLocalToUtc(event.end, tz, tz) * 1000
        val values = ContentValues().apply {
            put(CalendarContract.Events.CALENDAR_ID, device.id)
            put(CalendarContract.Events.TITLE, event.title)
            put(CalendarContract.Events.EVENT_LOCATION, event.location)
            put(CalendarContract.Events.DESCRIPTION, event.notes)
            put(CalendarContract.Events.DTSTART, startMs)
            put(CalendarContract.Events.ALL_DAY, if (event.allDay) 1 else 0)
            put(CalendarContract.Events.EVENT_TIMEZONE, if (event.allDay) "UTC" else tz)
            put(CalendarContract.Events.UID_2445, event.uid)
            if (event.rrule.isNotEmpty()) {
                put(CalendarContract.Events.RRULE, event.rrule)
                put(CalendarContract.Events.DURATION, "PT${(endMs - startMs) / 60_000}M")
            } else put(CalendarContract.Events.DTEND, endMs)
        }
        context.contentResolver.insert(CalendarContract.Events.CONTENT_URI, values)
    }
}
