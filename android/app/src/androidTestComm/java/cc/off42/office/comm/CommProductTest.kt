package cc.off42.office.comm

import android.content.Intent
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import cc.off42.office.BuildConfig
import cc.off42.office.MainActivity
import cc.off42.office.productSections
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Each communication app installs on its own and opens straight into its screen; the combined preview lists all four. */
@RunWith(AndroidJUnit4::class)
class CommProductTest {
    @get:Rule val compose = createEmptyComposeRule()
    private val context get() = InstrumentationRegistry.getInstrumentation().targetContext

    private fun exists(tag: String) = compose.onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    @Test fun opensIntoItsOwnScreen() {
        Comm.init(context)
        Comm.useRootForTests(File(context.cacheDir, "comm-product/${System.nanoTime()}"))
        val product = BuildConfig.FLAVOR
        assertEquals(if (product == "office") "cc.off42.office" else "cc.off42.$product", context.packageName)
        val expected = when (product) {
            "eml42" -> listOf(CommApp.MAIL, CommApp.CONTACTS)
            "com42" -> listOf(CommApp.CALLS, CommApp.CONTACTS)
            "cal42" -> listOf(CommApp.CALENDAR)
            "not42" -> listOf(CommApp.NOTES)
            else -> CommApp.entries.toList()
        }
        assertEquals(expected, commApps)
        if (product != "office") {
            assertEquals(product.uppercase(), context.applicationInfo.loadLabel(context.packageManager).toString())
            assertTrue(productSections.isEmpty())
        }
        val start = Intent(context, MainActivity::class.java)
        if (product == "office") start.putExtra(CommGate.EXTRA_COMM, CommApp.MAIL.key)
        ActivityScenario.launch<MainActivity>(start).use {
            val title = when (commApps.first()) {
                CommApp.MAIL -> "mail-title"
                CommApp.CALLS -> "calls-title"
                CommApp.CALENDAR -> "calendar-title"
                CommApp.NOTES -> "notes-title"
                CommApp.CONTACTS -> "contacts-title"
            }
            compose.waitUntil(15_000) { exists(title) || exists("mail-welcome") }
            // Several apps (or the files of the preview) share a drawer; a single app has none.
            assertEquals(commApps.size > 1 || product == "office", exists("comm-menu"))
        }
    }
}
