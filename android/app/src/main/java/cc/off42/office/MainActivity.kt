package cc.off42.office

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.material3.windowsizeclass.ExperimentalMaterial3WindowSizeClassApi
import androidx.compose.material3.windowsizeclass.calculateWindowSizeClass
import androidx.core.content.IntentCompat
import cc.off42.office.comm.CommGate
import cc.off42.office.ui.Off42App
import cc.off42.office.ui.theme.Off42Theme
import cc.off42.office.ui.theme.themePreference

class MainActivity : ComponentActivity() {
    val viewModel: Off42ViewModel by viewModels()

    /** The communication apps (EML42, COM42, CAL42, NOT42) have no file sections and never create the files model. */
    private val hasFiles get() = productSections.isNotEmpty()

    @OptIn(ExperimentalMaterial3WindowSizeClassApi::class)
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) handle(intent)
        else savedInstanceState.getString("comm")?.let { CommNavigation.current = it }
        if (CommNavigation.current == null) CommNavigation.current = CommGate.standalone
        setContent {
            val mode = if (hasFiles) viewModel.themeMode else themePreference(this)
            val dark = when (mode) {
                "light" -> false
                "dark" -> true
                else -> androidx.compose.foundation.isSystemInDarkTheme()
            }
            Off42Theme(dark = dark) {
                val comm = CommNavigation.current
                val size = calculateWindowSizeClass(this)
                if (comm != null || !hasFiles) {
                    CommGate.Screen(comm ?: CommGate.standalone.orEmpty(), size,
                        onExit = if (hasFiles) { { CommNavigation.current = null } } else null)
                } else {
                    Off42App(viewModel, size)
                }
            }
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        CommNavigation.current?.let { outState.putString("comm", it) }
    }

    /** Edits are written back to their files when the app goes to the background (no Save, no copies). */
    override fun onStop() {
        if (hasFiles) viewModel.saveNow()
        super.onStop()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handle(intent)
    }

    /**
     * "Open with" (ACTION_VIEW) and files shared to the app (ACTION_SEND). Mail, calendar and call links, .eml and .ics
     * files go to the communication app that handles them.
     */
    private fun handle(intent: Intent?) {
        CommGate.handle(this, intent)?.let {
            CommNavigation.current = it
            return
        }
        if (!hasFiles) return
        val uri: Uri? = when (intent?.action) {
            Intent.ACTION_VIEW -> intent.data
            Intent.ACTION_SEND -> IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
            else -> null
        }
        if (uri != null) viewModel.open(uri, intent?.type)
    }
}
