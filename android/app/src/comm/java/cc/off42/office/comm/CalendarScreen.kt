package cc.off42.office.comm

import android.Manifest
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimePicker
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberTimePickerState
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import cc.off42.mobile.CalCalendar
import cc.off42.mobile.CalCalendarKind
import cc.off42.mobile.CalDay
import cc.off42.mobile.CalOccurrence
import cc.off42.mobile.CalWeekStart
import cc.off42.mobile.CalendarEvent
import cc.off42.mobile.calDayLayout
import cc.off42.mobile.calMonthGrid
import cc.off42.mobile.calWeekDays
import cc.off42.office.R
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
import cc.off42.office.ui.KitSheet
import cc.off42.office.ui.KitSheetRow
import cc.off42.office.ui.KitSwitch
import cc.off42.office.ui.KitTabs
import cc.off42.office.ui.theme.LocalKit
import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.time.format.TextStyle
import java.time.temporal.WeekFields
import java.util.Locale
import java.util.TimeZone
import kotlinx.coroutines.launch

/** Wall-clock seconds (the engine's event times) of a local date and time. */
fun wall(date: LocalDate, time: LocalTime = LocalTime.MIDNIGHT): Long = LocalDateTime.of(date, time).toEpochSecond(ZoneOffset.UTC)

fun wallDateTime(seconds: Long): LocalDateTime = LocalDateTime.ofEpochSecond(seconds, 0, ZoneOffset.UTC)

fun weekStart(locale: Locale = Locale.getDefault()): CalWeekStart = when (WeekFields.of(locale).firstDayOfWeek) {
    DayOfWeek.SUNDAY -> CalWeekStart.SUNDAY
    DayOfWeek.SATURDAY -> CalWeekStart.SATURDAY
    else -> CalWeekStart.MONDAY
}

private fun CalDay.date(): LocalDate = LocalDate.of(year, month.toInt(), day.toInt())

/** Calendar colour of a "#RRGGBB" string. */
fun hexColor(hex: String, fallback: Color): Color = runCatching {
    Color(android.graphics.Color.parseColor(if (hex.startsWith("#")) hex else "#$hex"))
}.getOrDefault(fallback)

/** The repeat rules offered when editing (the engine keeps any RRULE an imported file has). */
private val repeats = listOf("", "FREQ=DAILY", "FREQ=WEEKLY", "FREQ=MONTHLY", "FREQ=YEARLY")
private val alerts = listOf(-1L, 0L, 5L, 15L, 60L, 1440L)

/**
 * CAL42: day, week and month views over the shared calendar engine (cal42-core): events with repeats and alerts,
 * quick add, .ics import/export, webcal subscriptions and optional sync with the device calendars.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CalendarScreen() {
    val context = LocalContext.current
    val resources = androidx.compose.ui.platform.LocalResources.current
    val locale = androidx.compose.ui.platform.LocalConfiguration.current.locales[0]
    val toast = LocalCommToast.current
    val scope = rememberCoroutineScope()
    val openMenu = LocalCommMenu.current
    val kit = LocalKit.current
    var view by rememberSaveable { mutableIntStateOf(2) }
    var selectedEpoch by rememberSaveable { mutableStateOf(LocalDate.now().toEpochDay()) }
    val selected = LocalDate.ofEpochDay(selectedEpoch)
    var version by remember { mutableIntStateOf(0) }
    var calendars by remember { mutableStateOf<List<CalCalendar>>(emptyList()) }
    var occurrences by remember { mutableStateOf<List<CalOccurrence>>(emptyList()) }
    var editing by remember { mutableStateOf<CalendarEvent?>(null) }
    var editingOccurrence by remember { mutableStateOf<CalOccurrence?>(null) }
    var menu by remember { mutableStateOf(false) }
    var calendarsSheet by remember { mutableStateOf(false) }
    var subscribe by remember { mutableStateOf<String?>(null) }
    var quick by remember { mutableStateOf(false) }
    var exportText by remember { mutableStateOf<String?>(null) }
    val week = weekStart()
    fun reload() { version++ }

    val notifications = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {}
    fun afterChange() {
        reload()
        scope.launch { io { CalendarAlarms.schedule(context) } }
    }
    val pickers = rememberPickers(onOpen = { uris ->
        scope.launch {
            for (uri in uris) runCatching {
                val (_, bytes) = io { readUri(context, uri) }
                val report = io { Comm.calendar.importIcs(String(bytes, Charsets.UTF_8), null) }
                toast(resources.getString(R.string.cal_imported_n, (report.added + report.updated).toLong()))
            }.onFailure { toast(it.commText(context)) }
            afterChange()
        }
    }, bytesForCreate = { exportText?.toByteArray() })

    // Intents: .ics files, webcal links, an alert's notification.
    LaunchedEffect(CommIntents.calendarFile, CommIntents.webcal, CommIntents.calendarEvent) {
        CommIntents.calendarFile?.let { uri ->
            CommIntents.calendarFile = null
            runCatching {
                val (_, bytes) = io { readUri(context, uri) }
                val report = io { Comm.calendar.importIcs(String(bytes, Charsets.UTF_8), null) }
                toast(resources.getString(R.string.cal_imported_n, (report.added + report.updated).toLong()))
                report.eventIds.firstOrNull()?.let { id -> io { Comm.calendar.event(id) } }?.let { e -> selectedEpoch = wallDateTime(e.start).toLocalDate().toEpochDay() }
            }.onFailure { toast(it.commText(context)) }
            afterChange()
        }
        CommIntents.webcal?.let { subscribe = it; CommIntents.webcal = null }
        CommIntents.calendarEvent?.let { id ->
            CommIntents.calendarEvent = null
            io { Comm.calendar.event(id) }?.let { e -> selectedEpoch = wallDateTime(e.start).toLocalDate().toEpochDay(); view = 0; editing = e }
        }
    }
    LaunchedEffect(Unit) {
        if (SystemCalendar.enabled(context)) {
            runCatching { io { SystemCalendar.sync(context) } }
            reload()
        }
    }
    LaunchedEffect(version, view, selectedEpoch) {
        runCatching {
            calendars = io { Comm.calendar.calendars() }
            occurrences = io {
                val y = selected.year; val m = selected.monthValue.toUInt(); val d = selected.dayOfMonth.toUInt()
                when (view) {
                    0 -> Comm.calendar.occurrencesOnDay(y, m, d, "")
                    1 -> Comm.calendar.occurrencesInWeek(y, m, d, week, "")
                    else -> Comm.calendar.occurrencesInMonth(y, m, week, "")
                }
            }
        }.onFailure { toast(it.commText(context)) }
    }
    val mirrored = remember(version) { SystemCalendar.mirrored(context) }

    Column(Modifier.fillMaxSize()) {
        val title = when (view) {
            0 -> selected.format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM))
            else -> selected.month.getDisplayName(TextStyle.FULL_STANDALONE, locale).replaceFirstChar { it.titlecase() } + " " + selected.year
        }
        KitAppBar(title, navIcon = commNavIcon(), navLabel = stringResource(R.string.menu), navTag = "comm-menu", onNav = { openMenu?.invoke() },
            titleTag = "calendar-title") {
            KitIconButton("prev", stringResource(R.string.cal_previous_month), "calendar-prev", {
                selectedEpoch = when (view) { 0 -> selected.minusDays(1); 1 -> selected.minusWeeks(1); else -> selected.minusMonths(1) }.toEpochDay()
            })
            KitIconButton("next", stringResource(R.string.cal_next_month), "calendar-next", {
                selectedEpoch = when (view) { 0 -> selected.plusDays(1); 1 -> selected.plusWeeks(1); else -> selected.plusMonths(1) }.toEpochDay()
            })
            Box {
                KitIconButton("more", stringResource(R.string.more_options), "calendar-more", { menu = true })
                KitMenu(menu, { menu = false }) {
                    KitMenuItem("calendar", stringResource(R.string.cal_today), "calendar-today") { menu = false; selectedEpoch = LocalDate.now().toEpochDay() }
                    KitMenuItem("magic", stringResource(R.string.cal_quick_add), "calendar-quick") { menu = false; quick = true }
                    KitMenuItem("layers", stringResource(R.string.cal_calendars), "calendar-calendars") { menu = false; calendarsSheet = true }
                    KitMenuDivider()
                    KitMenuItem("download", stringResource(R.string.cal_import_ics), "calendar-import") {
                        menu = false; pickers.openMany(arrayOf("text/calendar", "application/ics", "application/octet-stream", "text/plain"))
                    }
                    KitMenuItem("upload", stringResource(R.string.cal_export_ics), "calendar-export") {
                        menu = false
                        exportText = Comm.calendar.exportAllIcs()
                        pickers.create("Calendar.ics", "text/calendar")
                    }
                    KitMenuItem("globe", stringResource(R.string.cal_subscribe), "calendar-subscribe") { menu = false; subscribe = "" }
                    if (calendars.any { it.kind == CalCalendarKind.SUBSCRIPTION }) {
                        KitMenuItem("refresh", stringResource(R.string.cal_refresh_subscriptions), "calendar-refresh") {
                            menu = false
                            scope.launch {
                                val reports = io { calendars.filter { it.kind == CalCalendarKind.SUBSCRIPTION }.map { Comm.calendar.refreshSubscription(it.id) } }
                                reports.firstOrNull { it.error.isNotEmpty() }?.let { toast(it.error) }
                                    ?: toast(resources.getString(R.string.cal_subscription_updated, reports.sumOf { it.events.toLong() }))
                                afterChange()
                            }
                        }
                    }
                    if (Comm.calendar.canUndo()) KitMenuItem("undo", stringResource(R.string.cal_undo), "calendar-undo") {
                        menu = false; scope.launch { io { Comm.calendar.undo() }; afterChange() }
                    }
                }
            }
        }
        KitTabs(listOf(stringResource(R.string.cal_day), stringResource(R.string.cal_week), stringResource(R.string.cal_month)), view,
            listOf("calendar-view-day", "calendar-view-week", "calendar-view-month"), { view = it })
        Box(Modifier.weight(1f)) {
            when (view) {
                0 -> TimeGrid(listOf(selected), occurrences, onDay = {}) { o -> editingOccurrence = o }
                1 -> {
                    val days = remember(selectedEpoch, week) {
                        runCatching { calWeekDays(selected.year, selected.monthValue.toUInt(), selected.dayOfMonth.toUInt(), week).map { it.date() } }
                            .getOrDefault(listOf(selected))
                    }
                    TimeGrid(days, occurrences, onDay = { selectedEpoch = it.toEpochDay(); view = 0 }) { o -> editingOccurrence = o }
                }
                else -> MonthView(selected, week, occurrences, onSelect = { selectedEpoch = it.toEpochDay() }) { o -> editingOccurrence = o }
            }
            KitFab("plus", stringResource(R.string.cal_new_event), "calendar-new", {
                val hour = LocalTime.now().hour.coerceAtMost(22) + 1
                editing = newEvent("", wall(selected, LocalTime.of(hour, 0)), wall(selected, LocalTime.of(hour, 0)) + 3600,
                    TimeZone.getDefault().id, Comm.calendar.defaultCalendarId())
            }, Modifier.align(Alignment.BottomEnd).padding(16.dp))
        }
    }

    editingOccurrence?.let { o ->
        LaunchedEffect(o) {
            editing = io { Comm.calendar.event(o.eventId) }
        }
    }
    editing?.let { event ->
        val readOnly = calendars.find { it.id == event.calendarId }?.let { it.kind == CalCalendarKind.SUBSCRIPTION || it.id in mirrored } ?: false
        EventSheet(event, editingOccurrence, calendars.filter { it.kind == CalCalendarKind.LOCAL && it.id !in mirrored }, readOnly,
            onDismiss = { editing = null; editingOccurrence = null },
            onSave = { e, onlyThis ->
                scope.launch {
                    runCatching {
                        io {
                            when {
                                e.id.isEmpty() -> Comm.calendar.addEvent(e)
                                onlyThis != null -> Comm.calendar.updateOccurrence(e.id, onlyThis, e)
                                else -> Comm.calendar.updateEvent(e)
                            }
                        }
                        toast(resources.getString(R.string.cal_added_toast, e.title.ifEmpty { resources.getString(R.string.cal_no_title) }))
                        if (e.alarms.isNotEmpty() && Build.VERSION.SDK_INT >= 33 && !CommNotifications.allowed(context)) {
                            notifications.launch(Manifest.permission.POST_NOTIFICATIONS)
                        }
                    }.onFailure { toast(it.commText(context)) }
                    editing = null; editingOccurrence = null
                    afterChange()
                }
            },
            onDelete = { e, onlyThis ->
                scope.launch {
                    runCatching { io { if (onlyThis != null) Comm.calendar.deleteOccurrence(e.id, onlyThis) else Comm.calendar.deleteEvent(e.id) } }
                        .onSuccess { toast(resources.getString(R.string.cal_deleted_toast, e.title)) }
                        .onFailure { toast(it.commText(context)) }
                    editing = null; editingOccurrence = null
                    afterChange()
                }
            })
    }
    if (calendarsSheet) CalendarsSheet(calendars, mirrored, onDismiss = { calendarsSheet = false }, onChanged = { afterChange() })
    subscribe?.let { url -> SubscribeSheet(url, onDismiss = { subscribe = null }) { afterChange(); subscribe = null } }
    if (quick) QuickAddSheet(onDismiss = { quick = false }) { text ->
        scope.launch {
            runCatching { io { Comm.calendar.quickAdd(text, null, resources.getString(R.string.cal_no_title)) } }
                .onSuccess { e ->
                    if (e != null) {
                        toast(resources.getString(R.string.cal_added_toast, e.title))
                        selectedEpoch = wallDateTime(e.start).toLocalDate().toEpochDay()
                    }
                }
                .onFailure { toast(it.commText(context)) }
            quick = false
            afterChange()
        }
    }
    kit.hashCode()
}

/** The month: a grid of the weeks with up to three event chips a day and "+N", the chosen day's events under it. */
@Composable
private fun MonthView(selected: LocalDate, week: CalWeekStart, occurrences: List<CalOccurrence>, onSelect: (LocalDate) -> Unit,
                      onOpen: (CalOccurrence) -> Unit) {
    val locale = androidx.compose.ui.platform.LocalConfiguration.current.locales[0]
    val kit = LocalKit.current
    val grid = remember(selected.year, selected.monthValue, week) {
        runCatching { calMonthGrid(selected.year, selected.monthValue.toUInt(), week, true) }.getOrDefault(emptyList())
    }
    val byDay = remember(occurrences) {
        occurrences.groupBy { wallDateTime(it.startLocal).toLocalDate() }
    }
    val today = LocalDate.now()
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
            grid.firstOrNull()?.forEach { d ->
                Text(d.date().dayOfWeek.getDisplayName(TextStyle.SHORT_STANDALONE, locale), Modifier.weight(1f),
                    fontSize = 12.sp, color = kit.sub, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
            }
        }
        Column(Modifier.fillMaxWidth().weight(1f).testTag("calendar-month")) {
            grid.forEach { row ->
                Row(Modifier.fillMaxWidth().weight(1f)) {
                    row.forEach { d ->
                        val date = d.date()
                        val events = byDay[date].orEmpty()
                        val on = date == selected
                        Column(Modifier.weight(1f).fillMaxHeight().border(0.5.dp, kit.line).background(if (on) kit.sel else Color.Transparent)
                            .clickable { onSelect(date) }.padding(2.dp).testTag("day-$date")) {
                            Box(Modifier.size(22.dp).clip(CircleShape).background(if (date == today) kit.accent else Color.Transparent),
                                contentAlignment = Alignment.Center) {
                                Text(date.dayOfMonth.toString(), fontSize = 12.sp, fontWeight = if (date == today) FontWeight.Bold else FontWeight.Normal,
                                    color = when { date == today -> Color.White; date.monthValue != selected.monthValue -> kit.dim; else -> kit.text })
                            }
                            events.take(3).forEach { o ->
                                Text(o.title, Modifier.fillMaxWidth().clip(RoundedCornerShape(3.dp)).background(hexColor(o.color, kit.accent).copy(alpha = 0.22f))
                                    .padding(horizontal = 2.dp), fontSize = 10.sp, maxLines = 1, overflow = TextOverflow.Clip, color = kit.text)
                            }
                            if (events.size > 3) Text(stringResource(R.string.cal_n_more, (events.size - 3).toLong()), fontSize = 10.sp, color = kit.sub)
                        }
                    }
                }
            }
        }
        HorizontalDivider(color = kit.line)
        val dayEvents = byDay[selected].orEmpty()
        LazyColumn(Modifier.fillMaxWidth().weight(0.6f).testTag("calendar-day-list"), contentPadding = cc.off42.office.ui.KitFabClearance) {
            if (dayEvents.isEmpty()) item { Text(stringResource(R.string.cal_no_events), Modifier.padding(16.dp), color = kit.sub) }
            items(dayEvents, key = { it.instanceId }) { o -> OccurrenceRow(o) { onOpen(o) } }
        }
    }
}

@Composable
private fun OccurrenceRow(o: CalOccurrence, onClick: () -> Unit) {
    val kit = LocalKit.current
    val time = if (o.allDay) stringResource(R.string.cal_all_day) else
        wallDateTime(o.startLocal).toLocalTime().format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT)) + " – " +
            wallDateTime(o.endLocal).toLocalTime().format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT))
    CommRow(o.title.ifEmpty { stringResource(R.string.cal_no_title) }, "event-${o.instanceId}", detail = time,
        leading = { Box(Modifier.size(width = 4.dp, height = 36.dp).clip(RoundedCornerShape(2.dp)).background(hexColor(o.color, kit.accent))) },
        onClick = onClick)
}

/** Day and week: hours down the side, a column per day, overlapping events side by side (cal_day_layout). */
@Composable
private fun TimeGrid(days: List<LocalDate>, occurrences: List<CalOccurrence>, onDay: (LocalDate) -> Unit, onOpen: (CalOccurrence) -> Unit) {
    val locale = androidx.compose.ui.platform.LocalConfiguration.current.locales[0]
    val kit = LocalKit.current
    val hour = 56.dp
    val scroll = rememberScrollState()
    LaunchedEffect(Unit) { scroll.scrollTo((scroll.maxValue * 7 / 24)) }
    Column(Modifier.fillMaxSize()) {
        if (days.size > 1) Row(Modifier.fillMaxWidth().padding(start = 44.dp)) {
            days.forEach { d ->
                Column(Modifier.weight(1f).clickable { onDay(d) }.padding(vertical = 4.dp).testTag("week-day-$d"),
                    horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(d.dayOfWeek.getDisplayName(TextStyle.SHORT_STANDALONE, locale), fontSize = 11.sp, color = kit.sub)
                    Text(d.dayOfMonth.toString(), fontSize = 15.sp, fontWeight = if (d == LocalDate.now()) FontWeight.Bold else FontWeight.Normal,
                        color = if (d == LocalDate.now()) kit.accentText else kit.text)
                }
            }
        }
        // All-day events above the hours.
        val allDay = occurrences.filter { it.allDay }
        if (allDay.isNotEmpty()) Row(Modifier.fillMaxWidth().padding(start = 44.dp)) {
            days.forEach { d ->
                Column(Modifier.weight(1f).padding(1.dp)) {
                    allDay.filter { val s = wallDateTime(it.startLocal).toLocalDate(); val e = wallDateTime(it.endLocal - 1).toLocalDate(); !d.isBefore(s) && !d.isAfter(e) }
                        .forEach { o -> EventChip(o, Modifier.fillMaxWidth().height(22.dp)) { onOpen(o) } }
                }
            }
        }
        HorizontalDivider(color = kit.line)
        Row(Modifier.fillMaxWidth().weight(1f).verticalScroll(scroll).testTag("calendar-grid")) {
            Column(Modifier.width(44.dp)) {
                for (h in 0 until 24) Box(Modifier.height(hour).fillMaxWidth(), contentAlignment = Alignment.TopEnd) {
                    Text(LocalTime.of(h, 0).format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT)), fontSize = 10.sp, color = kit.sub,
                        modifier = Modifier.padding(end = 4.dp))
                }
            }
            days.forEach { d ->
                BoxWithConstraints(Modifier.weight(1f).height(hour * 24)) {
                    for (h in 0 until 24) HorizontalDivider(Modifier.offset(y = hour * h), color = kit.line)
                    val timed = occurrences.filter { !it.allDay }
                    val layout = remember(timed, d) {
                        runCatching { calDayLayout(timed, d.year, d.monthValue.toUInt(), d.dayOfMonth.toUInt(), 30L) }.getOrDefault(emptyList())
                    }
                    val width = maxWidth
                    layout.forEach { item ->
                        val o = timed[item.index.toInt()]
                        val laneWidth = width / item.lanes.toInt().coerceAtLeast(1)
                        EventChip(o, Modifier.offset(x = laneWidth * item.lane.toInt(), y = hour * (item.startMinute / 60f))
                            .width(laneWidth).height((hour * ((item.endMinute - item.startMinute).coerceAtLeast(20) / 60f)))) { onOpen(o) }
                    }
                    if (d == LocalDate.now()) {
                        val now = LocalTime.now()
                        Box(Modifier.offset(y = hour * (now.hour + now.minute / 60f)).fillMaxWidth().height(2.dp).background(kit.accent))
                    }
                }
            }
        }
    }
}

@Composable
private fun EventChip(o: CalOccurrence, modifier: Modifier, onClick: () -> Unit) {
    val kit = LocalKit.current
    val color = hexColor(o.color, kit.accent)
    Box(modifier.padding(1.dp).clip(RoundedCornerShape(4.dp)).background(color.copy(alpha = 0.25f)).border(1.dp, color.copy(alpha = 0.6f), RoundedCornerShape(4.dp))
        .clickable(onClick = onClick).padding(horizontal = 4.dp, vertical = 2.dp).testTag("event-${o.instanceId}")) {
        Text(o.title.ifEmpty { stringResource(R.string.cal_no_title) }, fontSize = 11.sp, color = kit.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}

/** Editing an event (or one occurrence of a repeating one). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun EventSheet(event: CalendarEvent, occurrence: CalOccurrence?, calendars: List<CalCalendar>, readOnly: Boolean,
                       onDismiss: () -> Unit, onSave: (CalendarEvent, Long?) -> Unit, onDelete: (CalendarEvent, Long?) -> Unit) {
    val context = LocalContext.current
    var e by remember(event.id) { mutableStateOf(event) }
    // A repeating event opened from one occurrence: changes apply to that occurrence or the series.
    val recurring = event.rrule.isNotEmpty() && occurrence != null
    var onlyThis by remember(event.id) { mutableStateOf(recurring) }
    var picking by remember { mutableStateOf<String?>(null) }
    var askDelete by remember { mutableStateOf(false) }
    var devicePick by remember { mutableStateOf(false) }
    val start = wallDateTime(if (onlyThis && occurrence != null) e.start + (occurrence.recurrenceId - event.start) else e.start)
    val end = wallDateTime(if (onlyThis && occurrence != null) e.end + (occurrence.recurrenceId - event.start) else e.end)
    val dateFormat = DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM)
    val timeFormat = DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT)
    fun setStart(newStart: LocalDateTime) {
        val shift = newStart.toEpochSecond(ZoneOffset.UTC) - start.toEpochSecond(ZoneOffset.UTC)
        e = e.copy(start = e.start + shift, end = e.end + shift)
    }
    fun setEnd(newEnd: LocalDateTime) {
        val shift = newEnd.toEpochSecond(ZoneOffset.UTC) - end.toEpochSecond(ZoneOffset.UTC)
        e = e.copy(end = maxOf(e.start + if (e.allDay) 86_400 else 0, e.end + shift))
    }
    KitSheet(if (event.id.isEmpty()) stringResource(R.string.cal_new_event) else stringResource(if (readOnly) R.string.cal_event_details else R.string.cal_edit_event),
        "event-sheet", onDismiss, primary = if (readOnly) null else stringResource(R.string.eml_save) to {
            onSave(e, if (onlyThis && occurrence != null) occurrence.recurrenceId else null)
        }) {
        if (readOnly) Text(stringResource(R.string.cal_read_only), color = LocalKit.current.sub, fontSize = 13.sp)
        KitField(e.title, { if (!readOnly) e = e.copy(title = it) }, "event-title", stringResource(R.string.cal_title))
        if (recurring && !readOnly) KitChoices(listOf(true, false), onlyThis, { stringResource(if (it) R.string.comm_cal_this_event else R.string.comm_cal_all_events) },
            { "event-scope-$it" }) { onlyThis = it }
        KitOption(stringResource(R.string.cal_all_day), tag = "event-all-day-option") {
            KitSwitch(e.allDay, "event-all-day", enabled = !readOnly) { on ->
                val day = wallDateTime(e.start).toLocalDate()
                e = if (on) e.copy(allDay = true, timeZone = "", start = wall(day), end = wall(day.plusDays(1)))
                else e.copy(allDay = false, timeZone = TimeZone.getDefault().id, start = wall(day, LocalTime.of(9, 0)), end = wall(day, LocalTime.of(10, 0)))
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Column(Modifier.weight(1f)) {
                KitLabel(stringResource(R.string.cal_starts))
                KitSheetRow("calendar", start.toLocalDate().format(dateFormat), "event-start-date", enabled = !readOnly) { picking = "start-date" }
                if (!e.allDay) KitSheetRow("history", start.toLocalTime().format(timeFormat), "event-start-time", enabled = !readOnly) { picking = "start-time" }
            }
            Column(Modifier.weight(1f)) {
                KitLabel(stringResource(R.string.cal_ends))
                val shownEnd = if (e.allDay) end.minusDays(1) else end
                KitSheetRow("calendar", shownEnd.toLocalDate().format(dateFormat), "event-end-date", enabled = !readOnly) { picking = "end-date" }
                if (!e.allDay) KitSheetRow("history", end.toLocalTime().format(timeFormat), "event-end-time", enabled = !readOnly) { picking = "end-time" }
            }
        }
        if (!onlyThis) {
            KitLabel(stringResource(R.string.cal_repeat))
            KitChoices((repeats + e.rrule).distinct(), e.rrule, {
                when (it) {
                    "" -> stringResource(R.string.cal_repeat_none)
                    "FREQ=DAILY" -> stringResource(R.string.cal_repeat_daily)
                    "FREQ=WEEKLY" -> stringResource(R.string.cal_repeat_weekly)
                    "FREQ=MONTHLY" -> stringResource(R.string.cal_repeat_monthly)
                    "FREQ=YEARLY" -> stringResource(R.string.comm_cal_repeat_yearly)
                    else -> it
                }
            }, { "event-repeat-${it.lowercase().removePrefix("freq=").ifEmpty { "none" }}" }) { if (!readOnly) e = e.copy(rrule = it) }
        }
        KitLabel(stringResource(R.string.cal_alert))
        KitChoices(alerts, e.alarms.firstOrNull() ?: -1L, {
            when (it) {
                -1L -> stringResource(R.string.cal_alert_none)
                0L -> stringResource(R.string.comm_cal_alert_at_start)
                5L -> stringResource(R.string.cal_alert_5m)
                15L -> stringResource(R.string.cal_alert_15m)
                60L -> stringResource(R.string.cal_alert_1h)
                else -> stringResource(R.string.comm_cal_alert_1d)
            }
        }, { "event-alert-$it" }) { if (!readOnly) e = e.copy(alarms = if (it < 0) emptyList() else listOf(it)) }
        if (calendars.size > 1 && !readOnly) {
            KitLabel(stringResource(R.string.cal_calendar))
            KitChoices(calendars, calendars.find { it.id == e.calendarId }, { it.name }, { "event-calendar-${it.name}" }) { e = e.copy(calendarId = it.id) }
        }
        KitField(e.location, { if (!readOnly) e = e.copy(location = it) }, "event-location", stringResource(R.string.cal_location))
        KitField(e.notes, { if (!readOnly) e = e.copy(notes = it) }, "event-notes", stringResource(R.string.cal_notes), singleLine = false)
        if (e.url.isNotEmpty()) {
            KitSheetRow("camera", stringResource(R.string.cal_join), "event-join", subtitle = e.url) {
                if (CommApp.CALLS in commApps && cc.off42.mobile.callsParseInviteSlug(e.url) != null) {
                    CommIntents.join = e.url
                    cc.off42.office.CommNavigation.current = CommApp.CALLS.key
                } else openUrl(context, e.url)
            }
            if (!readOnly) KitSheetRow("close", stringResource(R.string.cal_remove_call), "event-remove-call") { e = e.copy(url = "") }
        } else if (!readOnly) {
            KitSheetRow("camera", stringResource(R.string.cal_add_call), "event-add-call") {
                val slug = java.util.UUID.randomUUID().toString().replace("-", "").take(12)
                e = e.copy(url = cc.off42.mobile.callsInviteLink(cc.off42.mobile.callsDefaultBaseUrl(), slug))
            }
        }
        if (event.id.isNotEmpty() && SystemCalendar.enabled(context) && SystemCalendar.writable(context) && !readOnly) {
            KitSheetRow("upload", stringResource(R.string.comm_cal_copy_to_device), "event-copy-device") { devicePick = true }
        }
        if (event.id.isNotEmpty() && !readOnly) KitSheetRow("trash", stringResource(R.string.cal_delete_event), "event-delete", danger = true) { askDelete = true }
    }
    when (picking) {
        "start-date", "end-date" -> {
            val base = if (picking == "start-date") start else if (e.allDay) end.minusDays(1) else end
            val state = rememberDatePickerState(initialSelectedDateMillis = base.toLocalDate().toEpochDay() * 86_400_000)
            DatePickerDialog(onDismissRequest = { picking = null }, confirmButton = {
                TextButton({
                    state.selectedDateMillis?.let { ms ->
                        val day = Instant.ofEpochMilli(ms).atZone(ZoneOffset.UTC).toLocalDate()
                        if (picking == "start-date") setStart(LocalDateTime.of(day, start.toLocalTime()))
                        else setEnd(LocalDateTime.of(if (e.allDay) day.plusDays(1) else day, end.toLocalTime()))
                    }
                    picking = null
                }, Modifier.testTag("date-ok")) { Text(stringResource(R.string.done)) }
            }) { DatePicker(state) }
        }
        "start-time", "end-time" -> {
            val base = if (picking == "start-time") start else end
            val state = rememberTimePickerState(base.hour, base.minute)
            AlertDialog(onDismissRequest = { picking = null }, text = { TimePicker(state) }, confirmButton = {
                TextButton({
                    val t = LocalTime.of(state.hour, state.minute)
                    if (picking == "start-time") setStart(LocalDateTime.of(start.toLocalDate(), t)) else setEnd(LocalDateTime.of(end.toLocalDate(), t))
                    picking = null
                }, Modifier.testTag("time-ok")) { Text(stringResource(R.string.done)) }
            })
        }
    }
    if (askDelete) AlertDialog(onDismissRequest = { askDelete = false }, title = { Text(stringResource(R.string.cal_delete_confirm)) },
        text = { if (event.rrule.isNotEmpty() && !onlyThis) Text(stringResource(R.string.cal_delete_repeat_note)) },
        confirmButton = { TextButton({ askDelete = false; onDelete(event, if (onlyThis && occurrence != null) occurrence.recurrenceId else null) },
            Modifier.testTag("event-delete-confirm")) { Text(stringResource(R.string.cal_delete)) } },
        dismissButton = { TextButton({ askDelete = false }) { Text(stringResource(R.string.cancel)) } })
    if (devicePick) {
        val devices = remember { SystemCalendar.deviceCalendars(context).filter { it.writable } }
        KitSheet(stringResource(R.string.cal_device_calendars), "device-calendars", { devicePick = false }) {
            devices.forEach { d ->
                KitSheetRow("calendar", d.name, "device-calendar-${d.id}") {
                    runCatching { SystemCalendar.copyToDevice(context, event, d) }
                    devicePick = false
                }
            }
        }
    }
}

/** Calendars: show or hide, add a local calendar, remove subscriptions; device calendars and event alerts. */
@Composable
private fun CalendarsSheet(calendars: List<CalCalendar>, mirrored: Set<String>, onDismiss: () -> Unit, onChanged: () -> Unit) {
    val context = LocalContext.current
    val resources = androidx.compose.ui.platform.LocalResources.current
    val scope = rememberCoroutineScope()
    val toast = LocalCommToast.current
    val kit = LocalKit.current
    var name by remember { mutableStateOf("") }
    var device by remember { mutableStateOf(SystemCalendar.enabled(context)) }
    var alertsOn by remember { mutableStateOf(CalendarAlarms.alertsEnabled(context)) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { granted ->
        if (granted[Manifest.permission.READ_CALENDAR] == true) {
            SystemCalendar.setEnabled(context, true)
            device = true
            scope.launch {
                val n = runCatching { io { SystemCalendar.sync(context) } }.getOrDefault(0)
                toast(resources.getString(R.string.cal_synced_n, n.toLong()))
                onChanged()
            }
        } else toast(resources.getString(R.string.comm_cal_no_access))
    }
    KitSheet(stringResource(R.string.cal_calendars), "calendars-sheet", onDismiss) {
        calendars.forEach { c ->
            KitOption(c.name, when {
                c.kind == CalCalendarKind.SUBSCRIPTION -> c.subscription?.url
                c.id in mirrored -> stringResource(R.string.cal_summary_device)
                else -> null
            }, "calendar-row-${c.name}") {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.size(14.dp).clip(CircleShape).background(hexColor(c.color, kit.accent)))
                    Spacer(Modifier.width(8.dp))
                    KitSwitch(c.visible, "calendar-visible-${c.name}") { on ->
                        scope.launch { io { Comm.calendar.setCalendarVisible(c.id, on) }; onChanged() }
                    }
                    if (c.kind == CalCalendarKind.SUBSCRIPTION) KitIconButton("trash", stringResource(R.string.cal_remove), "calendar-remove-${c.name}", {
                        scope.launch { io { Comm.calendar.removeCalendar(c.id) }; toast(resources.getString(R.string.cal_subscription_removed)); onChanged() }
                    })
                }
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Box(Modifier.weight(1f)) { KitField(name, { name = it }, "calendar-new-name", stringResource(R.string.cal_calendar)) }
            KitIconButton("plus", stringResource(R.string.cal_add), "calendar-new-add", {
                if (name.isNotBlank()) scope.launch {
                    io { Comm.calendar.addCalendar(name.trim(), listOf("#E11D48", "#2563EB", "#0E8A4A", "#D97706", "#6A2BD9").random()) }
                    name = ""
                    onChanged()
                }
            })
        }
        HorizontalDivider(color = kit.line)
        KitOption(stringResource(R.string.cal_device_calendars), stringResource(R.string.comm_cal_device_note), "calendar-device-option") {
            KitSwitch(device, "calendar-device") { on ->
                if (on) {
                    if (SystemCalendar.readable(context)) {
                        SystemCalendar.setEnabled(context, true); device = true
                        scope.launch { io { SystemCalendar.sync(context) }; onChanged() }
                    } else permission.launch(arrayOf(Manifest.permission.READ_CALENDAR, Manifest.permission.WRITE_CALENDAR))
                } else {
                    scope.launch { io { SystemCalendar.setEnabled(context, false) }; device = false; onChanged() }
                }
            }
        }
        KitOption(stringResource(R.string.cal_alerts), stringResource(R.string.cal_alerts_note), "calendar-alerts-option") {
            KitSwitch(alertsOn, "calendar-alerts") { on -> alertsOn = on; scope.launch { io { CalendarAlarms.setAlerts(context, on) } } }
        }
    }
}

/** Subscribe to a webcal:// or https:// calendar (read-only, refreshed hourly). */
@Composable
private fun SubscribeSheet(initial: String, onDismiss: () -> Unit, onDone: () -> Unit) {
    val context = LocalContext.current
    val resources = androidx.compose.ui.platform.LocalResources.current
    val scope = rememberCoroutineScope()
    val toast = LocalCommToast.current
    var url by remember { mutableStateOf(initial) }
    var name by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    KitSheet(stringResource(R.string.cal_subscribe), "subscribe-sheet", onDismiss, primary = stringResource(R.string.cal_subscribe) to {
        busy = true
        scope.launch {
            runCatching {
                val normalized = io { cc.off42.mobile.calNormalizeSubscriptionUrl(url.trim()) }
                val cal = io { Comm.calendar.addSubscription(normalized, name.ifBlank { normalized.substringAfter("//").substringBefore('/') }, "#6A2BD9", 60) }
                val report = io { Comm.calendar.refreshSubscription(cal.id) }
                if (report.error.isNotEmpty()) toast(report.error) else toast(resources.getString(R.string.cal_subscribed_toast, cal.name))
                Background.schedule(context)
            }.onFailure { toast(if (it is cc.off42.mobile.CommException.InvalidInput) resources.getString(R.string.cal_not_address) else it.commText(context)) }
            busy = false
            onDone()
        }
    }, primaryEnabled = url.isNotBlank() && !busy) {
        KitField(url, { url = it }, "subscribe-url", stringResource(R.string.cal_calendar_address))
        KitField(name, { name = it }, "subscribe-name", stringResource(R.string.cal_title))
    }
}

@Composable
private fun QuickAddSheet(onDismiss: () -> Unit, onAdd: (String) -> Unit) {
    var text by remember { mutableStateOf("") }
    val preview = remember(text) {
        cc.off42.mobile.calParseQuickAdd(text, wall(LocalDate.now(), LocalTime.now()))
    }
    KitSheet(stringResource(R.string.cal_quick_add), "quick-add", onDismiss, primary = stringResource(R.string.cal_add) to { onAdd(text) },
        primaryEnabled = text.isNotBlank()) {
        KitField(text, { text = it }, "quick-add-text", stringResource(R.string.cal_quick_placeholder))
        preview?.let { q ->
            val dt = wallDateTime(q.start)
            Text(stringResource(R.string.cal_understood, (q.title.ifEmpty { "…" }) + " · " +
                dt.format(DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT))),
                fontSize = 13.sp, color = LocalKit.current.sub, modifier = Modifier.testTag("quick-add-preview"))
        }
    }
}
