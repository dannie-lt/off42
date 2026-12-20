package cc.off42.office.comm

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.NavigationDrawerItem
import androidx.compose.material3.NavigationDrawerItemDefaults
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.rememberDrawerState
import androidx.compose.material3.windowsizeclass.WindowSizeClass
import androidx.compose.material3.windowsizeclass.WindowWidthSizeClass
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.safeDrawing
import androidx.core.content.IntentCompat
import cc.off42.office.BuildConfig
import cc.off42.office.CommEntry
import cc.off42.office.R
import cc.off42.office.ui.SuiteIcons
import cc.off42.office.ui.theme.KitApp
import cc.off42.office.ui.theme.KitTheme
import cc.off42.office.ui.theme.LocalKit
import kotlinx.coroutines.launch

/** The communication apps and their product names, accents and icons. */
enum class CommApp(val key: String, val code: String, val caption: Int, val icon: Int, val kit: KitApp) {
    MAIL("mail", "EML42", R.string.comm_mail, R.drawable.eml42_128, KitApp.EML),
    CALLS("calls", "COM42", R.string.comm_calls, R.drawable.com42_128, KitApp.COM),
    CALENDAR("calendar", "CAL42", R.string.comm_calendar, R.drawable.cal42_128, KitApp.CAL),
    NOTES("notes", "NOT42", R.string.comm_notes, R.drawable.not42_128, KitApp.NOT),
    CONTACTS("contacts", "Contacts", R.string.eml_contacts, R.drawable.com42_128, KitApp.COM),
}

/** The communication apps of this product: all of them in the combined preview, contacts with mail and calls. */
val commApps: List<CommApp> = when (BuildConfig.FLAVOR) {
    "eml42" -> listOf(CommApp.MAIL, CommApp.CONTACTS)
    "com42" -> listOf(CommApp.CALLS, CommApp.CONTACTS)
    "cal42" -> listOf(CommApp.CALENDAR)
    "not42" -> listOf(CommApp.NOTES)
    else -> CommApp.entries.toList()
}

/** What an intent asked a communication app to do, picked up by its screen. */
object CommIntents {
    var mailto by mutableStateOf<Uri?>(null)
    var mailFiles by mutableStateOf<List<Uri>>(emptyList())
    var mailFile by mutableStateOf<Uri?>(null)
    var mailMessage by mutableStateOf<Pair<String, String>?>(null)
    var calendarFile by mutableStateOf<Uri?>(null)
    var webcal by mutableStateOf<String?>(null)
    var calendarEvent by mutableStateOf<String?>(null)
    var join by mutableStateOf<String?>(null)
    var callRoom by mutableStateOf<String?>(null)
    var incomingCall by mutableStateOf<String?>(null)
    var noteText by mutableStateOf<String?>(null)
    var noteFile by mutableStateOf<Uri?>(null)
}

/** Whether the window is wide enough for a list beside its detail. */
val LocalCommWide = staticCompositionLocalOf { false }

/** Opens the drawer of the communication apps (null: one app only). */
val LocalCommMenu = staticCompositionLocalOf<(() -> Unit)?> { null }

/** Shows a short message at the bottom of the communication screens. */
val LocalCommToast = staticCompositionLocalOf<(String) -> Unit> { {} }

object CommGate {
    val entries: List<CommEntry> = if (BuildConfig.FLAVOR == "office") commApps.map { CommEntry(it.key, it.code, it.caption, it.icon) } else emptyList()

    val standalone: String? = if (BuildConfig.FLAVOR == "office") null else commApps.first().key

    private fun has(app: CommApp) = app in commApps

    /**
     * Routes an intent to a communication app; returns its key, or null when the files should handle it. Only
     * schemes and types this product registered in its manifest arrive here.
     */
    fun handle(context: Context, intent: Intent?): String? {
        intent ?: return null
        Comm.init(context)
        intent.getStringExtra(EXTRA_COMM)?.let { key ->
            when (key) {
                CommApp.MAIL.key -> intent.getStringExtra(EXTRA_ACCOUNT)?.let { a -> CommIntents.mailMessage = a to intent.getStringExtra(EXTRA_ID).orEmpty() }
                CommApp.CALENDAR.key -> CommIntents.calendarEvent = intent.getStringExtra(EXTRA_ID)
                CommApp.CALLS.key -> {
                    intent.getStringExtra(EXTRA_ID)?.let { CommIntents.callRoom = it }
                    intent.getStringExtra(EXTRA_CALL)?.let { CommIntents.incomingCall = it }
                }
            }
            return key.takeIf { k -> commApps.any { it.key == k } }
        }
        val data = intent.data
        val scheme = data?.scheme?.lowercase()
        val type = intent.type?.lowercase()
        when (intent.action) {
            Intent.ACTION_SENDTO, Intent.ACTION_VIEW -> {
                if (scheme == "mailto" && has(CommApp.MAIL)) {
                    CommIntents.mailto = data
                    return CommApp.MAIL.key
                }
                if ((scheme == "webcal" || scheme == "webcals") && has(CommApp.CALENDAR)) {
                    CommIntents.webcal = data.toString()
                    return CommApp.CALENDAR.key
                }
                if ((scheme == "com42" || (scheme == "https" && data?.path?.startsWith("/join/") == true)) && has(CommApp.CALLS)) {
                    CommIntents.join = data.toString()
                    return CommApp.CALLS.key
                }
                if (data != null && (type == "message/rfc822" || type == "application/mbox" || data.path.orEmpty().lowercase().let { it.endsWith(".eml") || it.endsWith(".mbox") }) && has(CommApp.MAIL)) {
                    CommIntents.mailFile = data
                    return CommApp.MAIL.key
                }
                if (data != null && (type == "text/calendar" || type == "application/ics" || data.path.orEmpty().lowercase().endsWith(".ics")) && has(CommApp.CALENDAR)) {
                    CommIntents.calendarFile = data
                    return CommApp.CALENDAR.key
                }
                if (data != null && BuildConfig.FLAVOR == "not42") {
                    CommIntents.noteFile = data
                    return CommApp.NOTES.key
                }
            }
            Intent.ACTION_SEND, Intent.ACTION_SEND_MULTIPLE -> {
                val streams = if (intent.action == Intent.ACTION_SEND_MULTIPLE)
                    IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
                else listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
                when (BuildConfig.FLAVOR) {
                    "eml42" -> {
                        CommIntents.mailFiles = streams
                        CommIntents.mailto = Uri.parse("mailto:?subject=" + Uri.encode(intent.getStringExtra(Intent.EXTRA_SUBJECT).orEmpty()) +
                            "&body=" + Uri.encode(intent.getStringExtra(Intent.EXTRA_TEXT).orEmpty()))
                        return CommApp.MAIL.key
                    }
                    "cal42" -> streams.firstOrNull()?.let { CommIntents.calendarFile = it; return CommApp.CALENDAR.key }
                    "not42" -> {
                        val file = streams.firstOrNull()
                        if (file != null) CommIntents.noteFile = file else CommIntents.noteText = intent.getStringExtra(Intent.EXTRA_TEXT)
                        return CommApp.NOTES.key
                    }
                }
            }
        }
        return null
    }

    @Composable
    fun Screen(key: String, windowSize: WindowSizeClass, onExit: (() -> Unit)?) {
        val context = LocalContext.current
        remember { Comm.init(context); 0 }
        val app = commApps.find { it.key == key } ?: commApps.first()
        val wide = windowSize.widthSizeClass == WindowWidthSizeClass.Expanded
        val drawer = rememberDrawerState(DrawerValue.Closed)
        val scope = rememberCoroutineScope()
        val snackbar = remember { SnackbarHostState() }
        var toast by remember { mutableStateOf<String?>(null) }
        LaunchedEffect(toast) {
            toast?.let { snackbar.showSnackbar(it); toast = null }
        }
        if (onExit != null) BackHandler(enabled = !drawer.isOpen) { onExit() }
        LaunchedEffect(Unit) { Background.schedule(context) }
        val menu: (() -> Unit)? = if (commApps.size > 1 || onExit != null) { { scope.launch { drawer.open() } } } else null
        KitTheme(app.kit) {
            val kit = LocalKit.current
            CompositionLocalProvider(LocalCommWide provides wide, LocalCommMenu provides menu, LocalCommToast provides { toast = it }) {
                ModalNavigationDrawer(drawerState = drawer, gesturesEnabled = drawer.isOpen, drawerContent = {
                    ModalDrawerSheet(Modifier.widthIn(max = 320.dp).testTag("comm-drawer"), drawerContainerColor = kit.bg) {
                        Column(Modifier.padding(horizontal = 12.dp, vertical = 16.dp)) {
                            commApps.forEach { item ->
                                NavigationDrawerItem(label = { Text(stringResource(item.caption), fontWeight = if (item == app) FontWeight.SemiBold else FontWeight.Normal) },
                                    selected = item == app, icon = { Image(painterResource(item.icon), null, Modifier.size(24.dp)) },
                                    badge = { Text(item.code, fontSize = 11.sp, color = kit.sub) },
                                    onClick = { scope.launch { drawer.close() }; cc.off42.office.CommNavigation.current = item.key },
                                    modifier = Modifier.heightIn(min = 52.dp).testTag("comm-nav-${item.key}"), shape = RoundedCornerShape(8.dp),
                                    colors = NavigationDrawerItemDefaults.colors(selectedContainerColor = kit.on, selectedTextColor = kit.onText,
                                        unselectedContainerColor = Color.Transparent, unselectedTextColor = kit.text))
                            }
                            if (onExit != null) {
                                HorizontalDivider(Modifier.padding(vertical = 8.dp), color = kit.line)
                                NavigationDrawerItem(label = { Text(stringResource(R.string.comm_files)) }, selected = false,
                                    icon = { Icon(SuiteIcons.named("folder"), null) },
                                    onClick = { scope.launch { drawer.close() }; onExit() }, modifier = Modifier.testTag("comm-nav-files"),
                                    shape = RoundedCornerShape(8.dp),
                                    colors = NavigationDrawerItemDefaults.colors(unselectedContainerColor = Color.Transparent, unselectedTextColor = kit.text,
                                        unselectedIconColor = kit.text))
                            }
                        }
                    }
                }) {
                    Scaffold(snackbarHost = { SnackbarHost(snackbar, Modifier.testTag("comm-toast")) }, contentWindowInsets = WindowInsets.safeDrawing, containerColor = kit.bg) { padding ->
                        Row(Modifier.fillMaxSize().padding(padding).consumeWindowInsets(padding), verticalAlignment = Alignment.Top) {
                            when (app) {
                                CommApp.MAIL -> MailScreen()
                                CommApp.CALLS -> CallsScreen()
                                CommApp.CALENDAR -> CalendarScreen()
                                CommApp.NOTES -> NotesScreen()
                                CommApp.CONTACTS -> ContactsScreen()
                            }
                        }
                    }
                }
            }
        }
    }

    const val EXTRA_COMM = "cc.off42.comm"
    const val EXTRA_ACCOUNT = "cc.off42.comm.account"
    const val EXTRA_ID = "cc.off42.comm.id"
    const val EXTRA_CALL = "cc.off42.comm.call"
}

/** The app bar's navigation: the drawer of the communication apps when there are several, else nothing. */
@Composable
fun commNavIcon(): String? = if (LocalCommMenu.current != null) "menu" else null
