package cc.off42.office.comm

import android.content.Context
import android.content.Intent
import androidx.compose.material3.windowsizeclass.WindowSizeClass
import androidx.compose.runtime.Composable
import cc.off42.office.CommEntry

/** The file editors have no communication apps (no network, no permissions): nothing to list or show. */
object CommGate {
    val entries: List<CommEntry> = emptyList()

    /** The app's only screen when the product is a communication app; null in the editors. */
    val standalone: String? = null

    fun handle(context: Context, intent: Intent?): String? = null

    @Composable
    @Suppress("UNUSED_PARAMETER")
    fun Screen(key: String, windowSize: WindowSizeClass, onExit: (() -> Unit)?) = Unit
}
