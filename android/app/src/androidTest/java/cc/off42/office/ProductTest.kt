package cc.off42.office

import androidx.compose.ui.test.onAllNodesWithTag
import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.net.Uri
import android.provider.MediaStore
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.core.content.IntentCompat
import androidx.core.content.FileProvider
import androidx.test.core.graphics.writeToTestStorage
import androidx.test.espresso.intent.Intents
import androidx.test.espresso.intent.matcher.IntentMatchers.hasAction
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Open real example files in each independently installable app and exercise its own editor. */
@RunWith(AndroidJUnit4::class)
class ProductTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private val instrument get() = InstrumentationRegistry.getInstrumentation()
    private val target get() = instrument.targetContext
    private val model get() = compose.activity.viewModel

    private fun open(name: String): OpenedFile {
        val bytes = instrument.context.assets.open("gallery/$name").use { it.readBytes() }
        return requireNotNull(runBlocking { model.openBytes(name, null, bytes) }).also { assertNull(it.error) }
    }

    private fun node(tag: String): SemanticsNodeInteraction {
        compose.waitUntil(60000) { compose.onAllNodes(hasTestTag(tag), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty() }
        return compose.onNodeWithTag(tag, useUnmergedTree = true)
    }

    /** A composited WebView can cover a button even though it remains in the accessibility tree. */
    private fun assertEditIconIsDrawn(tag: String = "edit-file") {
        compose.waitForIdle()
        val bounds = node(tag).fetchSemanticsNode().boundsInWindow
        val display = requireNotNull(instrument.uiAutomation.takeScreenshot())
        val screenshot = try { requireNotNull(display.copy(Bitmap.Config.ARGB_8888, false)) }
            finally { display.recycle() }
        try {
            var dimmest = 255
            var brightest = 0
            for (y in bounds.top.toInt() until bounds.bottom.toInt()) {
                for (x in bounds.left.toInt() until bounds.right.toInt()) {
                    val pixel = screenshot.getPixel(x, y)
                    val brightness = (Color.red(pixel) + Color.green(pixel) + Color.blue(pixel)) / 3
                    dimmest = minOf(dimmest, brightness)
                    brightest = maxOf(brightest, brightness)
                }
            }
            assertTrue("The document preview obscured the toolbar edit icon", brightest - dimmest >= 60)
        } finally { screenshot.recycle() }
    }

    private fun capture(index: Int) {
        compose.waitForIdle()
        val device = if (target.resources.configuration.smallestScreenWidthDp >= 600) "tablet" else "phone"
        val name = "${BuildConfig.FLAVOR}-$device-$index"
        val bitmap = requireNotNull(instrument.uiAutomation.takeScreenshot())
        try {
            val dir = File(target.cacheDir, "store-captures").apply { mkdirs() }
            File(dir, "$name.png").outputStream().use { check(bitmap.compress(Bitmap.CompressFormat.PNG, 100, it)) }
            if (InstrumentationRegistry.getArguments().getString("useTestStorageService") == "true") {
                bitmap.writeToTestStorage(name)
            }
        } finally { bitmap.recycle() }
    }

    @Test fun independentAppOpensItsEditor() {
        val product = BuildConfig.FLAVOR
        // The communication apps have no editor: CommProductTest (androidTestComm) covers them.
        assumeTrue(product != "office" && product !in listOf("eml42", "com42", "cal42", "not42"))
        assertEquals("cc.off42.$product", target.packageName)
        assertEquals(product.uppercase(), target.applicationInfo.loadLabel(target.packageManager).toString())
        assertEquals(productSections.first(), model.state.value.section)
        when (product) {
            "doc42", "xls42", "ppt42" -> {
                val (name, preview) = when (product) {
                    "doc42" -> "Field notes.docx" to "doc-preview"
                    "xls42" -> "Materials.xlsx" to "cell-0-0"
                    else -> "Studio workshop.pptx" to "slide-0"
                }
                open(name)
                node(preview).assertIsDisplayed()
                capture(1)
                // The selection settings: the right panel on a tablet, a bottom sheet on a phone.
                val wide = compose.onAllNodes(hasTestTag("inspector-panel"), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
                if (product == "doc42" && !wide) {
                    // Phone (mobile v2): the file opens for reading; the pencil button starts typing on the page.
                    assertEditIconIsDrawn("edit-start")
                    node("edit-start").performClick()
                    node("paragraph-0").performClick()
                    node("page-field").assertIsDisplayed()
                } else if (product == "doc42") {
                    // Edit is in the tablet toolbar.
                    assertEditIconIsDrawn()
                    node("edit-file").performClick()
                    node("editor-body").assertIsDisplayed()
                } else {
                    // Phone (mobile v3): a presentation opens for reading; Edit shows the tools (Text opens the slide's fields).
                    if (!wide && product == "ppt42") node("edit-start").performClick()
                    if (!wide) node("inspector").performClick()
                    node(if (product == "xls42") "cell-value" else "editor-title").assertIsDisplayed()
                }
                capture(2)
            }
            "img42" -> {
                val file = open("Studio materials.webp")
                node("file-title").assertIsDisplayed()
                capture(1)
                // Rotate: in Edit on a phone (mobile v3), in the toolbar on a tablet.
                if (compose.onAllNodesWithTag("edit-start").fetchSemanticsNodes().isNotEmpty()) node("edit-start").performClick()
                val rotate = target.getString(R.string.image_rotate)
                compose.onAllNodes(hasText(rotate) or hasContentDescription(rotate))[0].performClick()
                compose.waitUntil(60000) { model.state.value.files.single().version != file.version }
                capture(2)
            }
            "pdf42" -> {
                val file = open("Field guide.pdf")
                node("pdf-page-0").performScrollTo().assertIsDisplayed()
                capture(1)
                // Phone (mobile v3): Edit shows the tool strip with Rotate.
                if (compose.onAllNodesWithTag("edit-start").fetchSemanticsNodes().isNotEmpty()) node("edit-start").performClick()
                node("pdf-rotate-0").performScrollTo().performClick()
                compose.waitUntil(60000) { model.state.value.files.single().version != file.version }
                node("pdf-page-0").performScrollTo().assertIsDisplayed()
                capture(2)
            }
            "lbl42" -> {
                assertEquals(listOf(Section.LABELS), productSections)
                compose.onNodeWithTag("nav-MARKS").assertDoesNotExist()
                // The start screen, then New opens the label sheet editor with the sheet laid out.
                node("new-labels").performClick()
                node("sheet-status").assertIsDisplayed()
                capture(1)
                // A new sheet opens with its settings; on a phone they cover the tools until Done.
                if (compose.onAllNodesWithTag("inspector-done", useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()) {
                    node("inspector-done").performClick()
                    compose.waitUntil(10_000) {
                        compose.onAllNodesWithTag("inspector-sheet", useUnmergedTree = true).fetchSemanticsNodes().isEmpty()
                    }
                }
                node("labels-marks").performClick()
                node("marks-grid").assertIsDisplayed()
                capture(2)
            }
            "scn42" -> {
                // The start screen's Scan button; the camera button joins it once pages are scanned.
                // Home (mobile v3): the Scan button is the FAB ("scan-document-fab"); the review keeps "scan-document" for "+".
                node("scan-document-fab").assertIsDisplayed()
                open("scan-1.png")
                node("scan-page-0").assertIsDisplayed()
                capture(1)
                open("scan-2.png")
                node("scan-pages").performScrollToIndex(2)
                node("scan-page-1").assertIsDisplayed()
                capture(2)
                node("scan-pages").performScrollToIndex(0)
                // Filters (mobile v3 ScnReview): Greyscale from the page as scanned; Original brings it back.
                val first = model.state.value.files.first()
                val scanned = first.bytes
                fun page0() = model.state.value.files.first { it.id == first.id }
                fun bitmap0() = page0().bytes.let { BitmapFactory.decodeByteArray(it, 0, it.size) }
                node("scan-filter-2").performClick()
                compose.waitUntil(60000) {
                    val b = bitmap0()
                    (0 until b.width step 37).all { x -> (0 until b.height step 41).all { y -> b.getPixel(x, y).let { Color.red(it) == Color.green(it) && Color.green(it) == Color.blue(it) } } }
                }
                node("scan-filter-0").performClick()
                compose.waitUntil(60000) { page0().bytes.contentEquals(scanned) }
                // Edges: the default corners (a twentieth inside) straighten into a smaller page.
                val before = bitmap0().let { it.width to it.height }
                node("scan-edges").performClick()
                node("scan-edges-apply").performClick()
                compose.waitUntil(60000) { bitmap0().width < before.first && bitmap0().height < before.second }
                val output = File(File(target.cacheDir, "shared").apply { mkdirs() }, "scanned.pdf")
                Intents.init()
                try {
                    val uri = FileProvider.getUriForFile(target, "${target.packageName}.files", output)
                    Intents.intending(hasAction(Intent.ACTION_CREATE_DOCUMENT)).respondWith(
                        Instrumentation.ActivityResult(Activity.RESULT_OK, Intent().setData(uri)))
                    node("scan-save").performClick()
                    compose.waitUntil(60000) { output.length() > 0L && model.state.value.pendingOutput == null }
                    assertEquals(2u, cc.off42.mobile.pdfInfo(output.readBytes()).pages)
                    val sample = instrument.context.assets.open("gallery/scan-1.png").use(BitmapFactory::decodeStream)
                    val jpeg = java.io.ByteArrayOutputStream().use { bytes ->
                        try { check(sample.compress(Bitmap.CompressFormat.JPEG, 90, bytes)) }
                        finally { sample.recycle() }
                        bytes.toByteArray()
                    }
                    Intents.intending(hasAction(MediaStore.ACTION_IMAGE_CAPTURE)).respondWithFunction { request ->
                        val uri = requireNotNull(IntentCompat.getParcelableExtra(request, MediaStore.EXTRA_OUTPUT, Uri::class.java))
                        assertEquals("${target.packageName}.files", uri.authority)
                        requireNotNull(target.contentResolver.openOutputStream(uri)).use { it.write(jpeg) }
                        Instrumentation.ActivityResult(Activity.RESULT_OK, null)
                    }
                    node("scan-camera").performClick()
                    compose.waitUntil(60000) { model.state.value.files.size == 3 }
                    val photo = model.state.value.files.last()
                    assertTrue(photo.content is FileContent.Image)
                    assertArrayEquals(jpeg, photo.bytes)
                    compose.waitUntil(60000) { File(target.cacheDir, "scan-camera").listFiles().orEmpty().isEmpty() }
                } finally { Intents.release() }
            }
            else -> error("Unexpected product $product")
        }
    }
}
