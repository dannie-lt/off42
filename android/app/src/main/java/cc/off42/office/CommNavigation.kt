package cc.off42.office

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * A communication app (EML42, COM42, CAL42, NOT42 or the shared contacts) as the drawer of the combined preview lists
 * it: [key] is the app's screen in [cc.off42.office.comm.CommGate], [code] its product name.
 */
data class CommEntry(val key: String, val code: String, val caption: Int, val icon: Int)

/** Which communication app is in front ("mail", "calls", "calendar", "notes", "contacts"), or null for the files. */
object CommNavigation {
    var current by mutableStateOf<String?>(null)
}
