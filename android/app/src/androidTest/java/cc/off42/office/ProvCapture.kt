package cc.off42.office

import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.junit.Rule
import org.junit.Test

/** Temporary: screenshots for scratchpad/reports/provenance-png (deleted after use). */
class ProvCapture {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private fun shell(c: String) { instrumentation.uiAutomation.executeShellCommand(c).close(); Thread.sleep(300) }
    private fun exists(tag: String) = compose.onAllNodes(hasTestTag(tag), useUnmergedTree = true).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
    private fun waitFor(tag: String) = compose.waitUntil(30_000) { exists(tag) }
    private fun shot(name: String) { compose.waitForIdle(); Thread.sleep(1200); shell("screencap -p /sdcard/prov-$name.png"); Thread.sleep(800) }
    private fun fixture(n: String) = instrumentation.context.assets.open("fixtures/provenance/$n").use { it.readBytes() }

    private fun run(mode: String) {
        // Both emulator profiles must start the capture sequence in phone layout.
        shell("wm size 720x1440")
        shell("cmd uimode night $mode")
        Thread.sleep(1500)
        runBlocking { compose.activity.viewModel.openBytes("lighthouse.jpg", null, fixture("c2pa-ai-es256.jpg")) }
        waitFor("provenance-badge")
        compose.waitUntil(20_000) { !exists("editor-status-bar") }
        shot("phone-viewer-$mode")
        compose.onNodeWithTag("provenance-badge", useUnmergedTree = true).performClick()
        waitFor("provenance-verdict")
        Thread.sleep(800)
        shot("phone-info-$mode")
        compose.onNodeWithTag("image-info-sheet-close", useUnmergedTree = true).performClick()
        compose.waitUntil(10_000) { !exists("image-info-sheet") }
        shell("wm size 2560x1600")
        compose.waitUntil(20_000) { exists("editor-status-bar") }
        waitFor("provenance-badge")
        compose.onNodeWithTag("provenance-badge", useUnmergedTree = true).performClick()
        waitFor("provenance-section")
        shot("tablet-$mode")
        shell("wm size reset")
        Thread.sleep(1500)
    }

    @Test fun capture() {
        try { run("no"); run("yes") } finally { shell("wm size reset"); shell("cmd uimode night no") }
    }
}
