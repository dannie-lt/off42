package cc.off42.office

import androidx.compose.ui.test.onFirst
import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.net.Uri
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performScrollToKey
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextInputSelection
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.click
import androidx.compose.ui.test.swipe
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
import androidx.core.content.FileProvider
import androidx.test.espresso.Espresso.closeSoftKeyboard
import androidx.test.core.graphics.writeToTestStorage
import androidx.test.espresso.intent.Intents
import androidx.test.espresso.intent.Intents.intending
import androidx.test.espresso.intent.matcher.IntentMatchers.hasAction
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import cc.off42.mobile.documentHtml
import cc.off42.mobile.presentationOutline
import cc.off42.mobile.spreadsheetOpen
import java.io.File
import cc.off42.office.ui.formatName
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * End-to-end tests on a device or emulator (CI runs them on a tablet and a phone profile): every fixture format
 * opens in its viewer, conversions go through the real "Save as" flow (with the system picker answered by a stub),
 * the generators draw, and the open file survives rotation and a switch to dark mode. Screenshots for the Play
 * listing are written to test storage.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class AppTest {
    companion object {
        @org.junit.BeforeClass @JvmStatic fun officePreview() {
            org.junit.Assume.assumeTrue(BuildConfig.FLAVOR == "office")
        }
    }

    @get:Rule
    val compose = createAndroidComposeRule<MainActivity>()

    private val instrumentation get() = InstrumentationRegistry.getInstrumentation()
    private val target get() = instrumentation.targetContext
    private val activity get() = compose.activity
    private val device: String
        get() = if (target.resources.configuration.smallestScreenWidthDp >= 600) "tablet" else "phone"

    private var resized = false

    // Exercise compact controls in a narrow window on a tablet too. A phone
    // already has the requested width. Always restore the emulator after a test.
    private fun compactWindow() {
        if (device == "tablet") {
            resized = true
            shell("wm size 720x1440")
            compose.waitUntil(30_000) { exists("home-menu") }
        }
    }

    private fun returnToCompact() {
        shell(if (resized) "wm size 720x1440" else "wm size reset")
    }

    @Before
    fun setUp() {
        Intents.init()
        // Emulator system apps (the launcher) sometimes stall on CI machines; keep their "not responding" dialogs
        // out of the tests and the screenshots.
        shell("settings put global hide_error_dialogs 1")
        shell("am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS")
        shell("cmd uimode night no")
        // Each test starts from the formats' default views (Pages for Word files, Continuous for Markdown/HTML).
        target.getSharedPreferences("doc42-views", android.content.Context.MODE_PRIVATE).edit().clear().commit()
        waitFor("file-list")
    }

    @After
    fun tearDown() {
        Intents.release()
        if (resized) shell("wm size reset")
        shell("cmd uimode night no")
    }

    private fun shell(command: String) {
        val output = instrumentation.uiAutomation.executeShellCommand(command)
        android.os.ParcelFileDescriptor.AutoCloseInputStream(output).use { it.readBytes() }
    }

    private fun fixture(name: String): ByteArray = instrumentation.context.assets.open("fixtures/$name").use { it.readBytes() }

    private fun waitFor(tag: String, timeout: Long = 30_000) {
        compose.waitUntil(timeout) { compose.onAllNodes(hasTestTag(tag), useUnmergedTree = true).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty() }
    }

    private fun waitForText(text: String, timeout: Long = 30_000) {
        compose.waitUntil(timeout) { compose.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty() }
    }

    /** Waits until no snackbar (a polite live region) is on screen. */
    private fun waitForNoticeGone(timeout: Long = 15_000) {
        compose.waitUntil(timeout) {
            compose.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.LiveRegion), useUnmergedTree = true)
                .fetchSemanticsNodes(atLeastOneRootRequired = false).isEmpty()
        }
    }

    private fun open(name: String) {
        runBlocking { activity.viewModel.openBytes(name, null, fixture(name)) }
        compose.waitUntil(30_000) {
            compose.onAllNodes(hasTestTag("file-title") and hasText(name)).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
        }
    }

    private fun node(tag: String): SemanticsNodeInteraction = compose.onNodeWithTag(tag, useUnmergedTree = true)

    private fun exists(tag: String) =
        compose.onAllNodes(hasTestTag(tag), useUnmergedTree = true).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()

    /** Save As… is in the Share menu of the title bar (approved 2026-12-08): it opens the format list. */
    private fun openSaveAs() {
        waitFor("share")
        node("share").performClick()
        waitFor("save-as")
        node("save-as").performClick()
        waitFor("save-formats")
    }

    private fun saveAs(format: String) {
        openSaveAs()
        node("save-$format").performScrollTo().assertIsDisplayed().performClick()
        node("save-confirm").performClick()
    }

    /** The selection settings: the right panel on a tablet, a half-height bottom sheet on a phone. */
    private fun openInspector() {
        if (!exists("inspector-panel") && !exists("inspector-sheet")) node("inspector").performClick()
        compose.waitUntil(10_000) { exists("inspector-panel") || exists("inspector-sheet") }
    }

    /** Done closes the phone's settings sheet (what was typed is applied); the tablet panel stays open. */
    private fun inspectorDone() {
        if (exists("inspector-done")) node("inspector-done").performClick()
        compose.waitUntil(10_000) { !exists("inspector-sheet") }
    }

    /** DOC42's structured editor: Edit is in the tablet toolbar, or in the inspector on a phone. */
    private fun editDocument() {
        if (!exists("edit-file")) openInspector()
        node("edit-file").performScrollTo().performClick()
    }

    /** A slide's text and notes: the inspector on a tablet; on a phone (mobile v3 PptText) Edit, then the Text tool's sheet. */
    private fun openSlideText() {
        if (exists("edit-start") && !exists("inspector")) node("edit-start").performClick()
        openInspector()
    }

    /** Selects a slide: in the sidebar on a tablet, on the slide itself on a phone. */
    private fun selectSlide(index: Int) {
        waitFor("slide-0")
        if (exists("slide-sidebar")) node("slide-sidebar-$index").performClick()
        else node("slide-$index").performSemanticsAction(SemanticsActions.OnClick)
    }

    /** The open file's field (slide or cell) as the engine reads it. */
    private fun field(name: String, index: Int, address: String) =
        current(name).let { cc.off42.mobile.officeRead(it.bytes, it.extension, index.toUInt(), address) }

    private fun screenshot(name: String) {
        shell("am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS")
        compose.waitForIdle()
        Thread.sleep(600)
        // The system screenshot (SurfaceFlinger), so nothing in the app is drawn on the test thread.
        instrumentation.uiAutomation.takeScreenshot()?.writeToTestStorage("$device-$name")
    }

    /** Answers the next ACTION_CREATE_DOCUMENT with a file in the app's cache and returns that file. */
    private fun stubSaveDialog(name: String): File {
        val file = File(File(target.cacheDir, "shared").apply { mkdirs() }, name).apply { delete(); createNewFile() }
        val uri: Uri = FileProvider.getUriForFile(target, "${target.packageName}.files", file)
        intending(hasAction(Intent.ACTION_CREATE_DOCUMENT))
            .respondWith(Instrumentation.ActivityResult(Activity.RESULT_OK, Intent().setData(uri)))
        return file
    }

    private fun awaitWritten(file: File): ByteArray {
        // writePending clears pendingOutput after closing the output stream. Require two
        // matching nonempty sizes after that signal. Compose yields between probes.
        var last = -1L
        compose.waitUntil(30_000) {
            if (activity.viewModel.state.value.pendingOutput != null) {
                last = -1L
                return@waitUntil false
            }
            val now = file.length()
            val stable = now > 0 && now == last
            last = now
            stable
        }
        return file.readBytes()
    }

    /** New (the home screen's floating button) creates a blank file of the section at once and opens it. */
    private fun newFile() {
        waitFor("new-file-fab")
        node("new-file-fab").performClick()
    }

    /** Switches app section: the rail on an expanded-width screen, the navigation drawer (menu button) otherwise. */
    private fun section(name: String) {
        val tag = "nav-$name"
        if (exists("home-menu")) {
            node("home-menu").performClick()
            compose.waitForIdle()
        }
        node(tag).performClick()
        compose.waitUntil(10_000) { activity.viewModel.state.value.section.name == name }
    }

    @Test
    fun newPresentationSavesTheTitleAndNotes() {
        section("PRESENTATIONS")
        newFile()
        // New creates the deck at once and opens it; the slide's title and notes are set in the inspector.
        waitFor("file-title")
        val name = activity.viewModel.state.value.files.last().name
        openSlideText()
        waitFor("editor-title")
        node("editor-title").performTextReplacement("Quarterly results")
        node("editor-notes").performScrollTo().performTextReplacement("Discuss totals")
        closeSoftKeyboard()
        inspectorDone()
        compose.waitUntil(10_000) { field(name, 0, "").let { it.title == "Quarterly results" && it.notes == "Discuss totals" } }
        val destination = stubSaveDialog("edited.pptx")
        saveAs("pptx")
        val bytes = awaitWritten(destination)
        val field = cc.off42.mobile.officeRead(bytes, "pptx", 0u, "")
        assertEquals("Quarterly results", field.title)
        assertEquals("Discuss totals", field.notes)
    }

    @Test
    fun editsSelectedSlideAndWorksheet() {
        open("sample.pptx")
        selectSlide(1)
        openSlideText()
        waitFor("editor-title")
        waitForText("Next steps")
        node("editor-title").performTextReplacement("Follow-up")
        closeSoftKeyboard()
        inspectorDone()
        compose.waitUntil(10_000) { field("sample.pptx", 1, "").title == "Follow-up" }
        val deck = stubSaveDialog("selected.pptx")
        saveAs("pptx")
        val slides = awaitWritten(deck)
        assertEquals("Quarterly review", cc.off42.mobile.officeRead(slides, "pptx", 0u, "").title)
        assertEquals("Follow-up", cc.off42.mobile.officeRead(slides, "pptx", 1u, "").title)

        open("two-sheets.xlsx")
        // The "saved" notice sits over the sheet tabs at the bottom of a phone; let it go before tapping a tab.
        waitForNoticeGone()
        node("sheet-tab-1").performClick()
        compose.waitUntil(5_000) { node("sheet-tab-1").fetchSemanticsNode().config.getOrNull(SemanticsProperties.Selected) == true }
        // A1 of the second sheet, in the cell settings.
        openInspector()
        waitFor("cell-value")
        waitForText("Second value")
        node("cell-value").performTextReplacement("Updated second sheet")
        closeSoftKeyboard()
        inspectorDone()
        waitForText("Updated second sheet")
        val book = stubSaveDialog("selected.xlsx")
        saveAs("xlsx")
        val data = awaitWritten(book)
        assertEquals("Item", cc.off42.mobile.officeRead(data, "xlsx", 0u, "A1").text)
        assertEquals("Updated second sheet", cc.off42.mobile.officeRead(data, "xlsx", 1u, "A1").text)
    }

    @Test
    fun bookmarkedDocumentKeepsItsAnchorAfterAnEdit() {
        open("bookmarked.docx")
        waitFor("doc-preview")
        if (phoneWord()) {
            // A phone edits Word files on the page (mobile v2): type at the end of the heading.
            startTyping()
            waitFor("paragraph-0")
            node("paragraph-0").performClick()
            waitFor("page-field")
            node("page-field").performTextInput(" updated")
            compose.waitUntil(15_000) { paragraphs("bookmarked.docx").first().text == "Quarterly notes updated" }
            closeSoftKeyboard()
            node("edit-done").performClick()
        } else {
            editDocument()
            waitFor("editor-body")
            waitForText("Quarterly notes")
            node("editor-body").performTextReplacement("Quarterly notes updated")
            closeSoftKeyboard()
            node("apply-edit").performScrollTo().performClick()
            compose.waitUntil(30_000) { activity.viewModel.state.value.editingId == null }
        }
        val destination = stubSaveDialog("with-bookmark.docx")
        saveAs("docx")
        val data = awaitWritten(destination)
        assertEquals(6uL, cc.off42.mobile.documentInfo(data, "docx").paragraphs)
        val namespace = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
        val xml = java.util.zip.ZipInputStream(data.inputStream()).use { zip ->
            while (checkNotNull(zip.nextEntry).name != "word/document.xml") zip.closeEntry()
            javax.xml.parsers.DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
                .newDocumentBuilder().parse(zip)
        }
        val anchors = mutableMapOf<String, Pair<String, String>>()
        val paragraphs = xml.getElementsByTagNameNS(namespace, "p")
        for (p in 0 until paragraphs.length) {
            val paragraph = paragraphs.item(p) as org.w3c.dom.Element
            val elements = paragraph.getElementsByTagNameNS(namespace, "*")
            val active = mutableMapOf<String, Pair<String, String>>()
            val text = StringBuilder()
            for (n in 0 until elements.length) {
                val element = elements.item(n) as org.w3c.dom.Element
                val id = element.getAttributeNS(namespace, "id")
                when (element.localName) {
                    "t" -> text.append(element.textContent)
                    "bookmarkStart" -> active[id] = element.getAttributeNS(namespace, "name") to text.toString()
                    "bookmarkEnd" -> {
                        val (name, prefix) = checkNotNull(active.remove(id))
                        anchors[name] = prefix to text.substring(prefix.length)
                    }
                }
            }
            assertTrue(active.isEmpty())
        }
        assertEquals(mapOf("FirstHeading" to ("" to "Quarterly notes"),
            "Growth" to ("Revenue " to "grew by 12%"), "BeforeCosts" to ("Revenue grew by 12%" to "")), anchors)
        assertEquals("Quarterly notes updated", cc.off42.mobile.officeRead(data, "docx", 0u, "").text)
    }

    @Test
    fun restoresOnlyOpenDocumentsAndTheirEdits() = runBlocking {
        val handle = androidx.lifecycle.SavedStateHandle()
        val app = activity.application
        fun restore(): Off42ViewModel {
            val state = androidx.lifecycle.SavedStateHandle(handle.keys().associateWith { handle.get<Any?>(it) })
            return compose.runOnUiThread { Off42ViewModel(app, state) }
        }
        val before = compose.runOnUiThread { Off42ViewModel(app, handle) }
        val original = fixture("sample.docx")
        val imported = before.openBytes("report.docx", null, original)!!
        val field = cc.off42.mobile.officeRead(original, "docx", 0u, "")
        before.applyEdit(imported, 0, "", field.copy(text = "First revision"))
        val first = before.state.value.files.single()
        before.applyEdit(first, 0, "", field.copy(text = "Second revision"))
        val oldBook = before.openBytes("table.csv", null, "A,5".toByteArray())!!
        before.applyEdit(oldBook, 0, "B1", cc.off42.mobile.officeRead(oldBook.bytes, "csv", 0u, "B1").copy(text = "6"))
        val discarded = before.state.value.files.last()
        compose.runOnUiThread { before.requestClose(discarded) }
        assertEquals(discarded.id, before.state.value.closing?.id)
        compose.runOnUiThread { before.close(discarded) }
        compose.waitUntil(10_000) { before.state.value.files.none { it.id == discarded.id } }
        val newBook = before.openBytes("table.csv", null, "A,42".toByteArray())!!
        val again = restore()
        compose.waitUntil(10_000) { again.state.value.files.size == 2 }
        val state = again.state.value
        assertEquals(newBook.id, state.selectedFile(cc.off42.mobile.FileKind.SPREADSHEET)?.id)
        assertTrue(state.files.none { it.id == discarded.id })
        assertEquals("42", cc.off42.mobile.officeRead(state.files.last().bytes, "csv", 0u, "B1").text)
        val current = state.files.first()
        assertEquals("Second revision", cc.off42.mobile.officeRead(current.bytes, "docx", 0u, "").text)
        assertEquals("First revision", cc.off42.mobile.officeRead(state.previous.getValue(current.id).bytes, "docx", 0u, "").text)
        assertEquals(imported.version, state.savedVersions[current.id])
        assertEquals(field.text, cc.off42.mobile.officeRead(original, "docx", 0u, "").text)
        compose.runOnUiThread { again.history(current, true) }
        compose.waitUntil(10_000) { again.state.value.following.containsKey(current.id) }
        val undone = restore()
        compose.waitUntil(10_000) { undone.state.value.files.size == 2 }
        val reverted = undone.state.value.files.first()
        assertEquals(first.version, reverted.version)
        compose.runOnUiThread { undone.history(reverted, false) }
        compose.waitUntil(10_000) { undone.state.value.files.first().version == current.version }
        for (file in undone.state.value.files) compose.runOnUiThread { undone.close(file) }
        compose.waitUntil(10_000) { undone.state.value.files.isEmpty() }
    }

    @Test
    fun restoredExportMarksOnlyTheWrittenVersionSaved() = runBlocking {
        val handle = androidx.lifecycle.SavedStateHandle()
        val app = activity.application
        val before = compose.runOnUiThread { Off42ViewModel(app, handle) }
        val original = before.openBytes("message.txt", null, "Original text".toByteArray())!!
        val field = cc.off42.mobile.officeRead(original.bytes, "txt", 0u, "")
        before.applyEdit(original, 0, "", field.copy(text = "Sent to picker"))
        val sent = before.state.value.files.single()
        compose.runOnUiThread { before.output(sent.name, sent.bytes, sent) }
        compose.waitUntil(10_000) { before.state.value.pendingOutput != null }
        before.applyEdit(sent, 0, "", field.copy(text = "More recent edit"))
        val after = compose.runOnUiThread {
            Off42ViewModel(app, androidx.lifecycle.SavedStateHandle(handle.keys().associateWith { handle.get<Any?>(it) }))
        }
        val destination = File(File(target.cacheDir, "shared").apply { mkdirs() }, "version.txt")
        val uri = FileProvider.getUriForFile(target, "${target.packageName}.files", destination)
        compose.runOnUiThread { after.writePending(uri) }
        compose.waitUntil(10_000) { after.state.value.pendingOutput == null }
        val current = after.state.value.files.single()
        assertEquals("Sent to picker", destination.readText())
        assertEquals("More recent edit", cc.off42.mobile.officeRead(current.bytes, "txt", 0u, "").text)
        assertEquals(sent.version, after.state.value.savedVersions[current.id])
        compose.runOnUiThread { after.requestClose(current) }
        assertEquals(current.version, after.state.value.closing?.version)
        compose.runOnUiThread { after.close(current) }
        compose.waitUntil(10_000) { after.state.value.files.isEmpty() }
    }

    @Test
    fun gridAnnouncesCellAddressAndValue() {
        if (compose.onAllNodes(hasTestTag("nav-more")).fetchSemanticsNodes().isNotEmpty()) {
            compose.onNode(hasTestTag("nav-SPREADSHEETS") and hasContentDescription(target.getString(R.string.section_spreadsheets)))
                .assertExists()
        }
        runBlocking { activity.viewModel.openBytes("positions.csv", null, "Item,Qty\nA,7".toByteArray()) }
        val b2 = target.getString(R.string.editor_cell, "B2")
        val b3 = target.getString(R.string.editor_cell, "B3")
        val empty = target.getString(R.string.sheet_empty_cell)
        compose.onNodeWithContentDescription("$b2, 7").assertExists()
        // A tap selects the cell: the formula bar shows its address; typing there and Done writes it.
        compose.onNodeWithContentDescription("$b3, $empty").performClick()
        compose.onNode(hasTestTag("cell-address") and hasText("B3"), useUnmergedTree = true).assertExists()
        node("formula-bar").performTextReplacement("19")
        node("formula-bar").performImeAction()
        closeSoftKeyboard()
        compose.waitUntil(10_000) {
            compose.onAllNodesWithContentDescription("$b3, 19").fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
        }
        val dest = stubSaveDialog("positions.csv")
        saveAs("csv")
        val saved = awaitWritten(dest)
        assertEquals("7", cc.off42.mobile.officeRead(saved, "csv", 0u, "B2").text)
        assertEquals("19", cc.off42.mobile.officeRead(saved, "csv", 0u, "B3").text)
    }

    @Test
    fun multipleAttachmentsKeepBothFilesWithTheSameDisplayName() = runBlocking {
        val contents = listOf("first", "second")
        val entries = contents.map { text ->
            val incoming = cc.off42.office.ui.shareIntent(target, "notes.txt", "text/plain", text.toByteArray())
            val source = androidx.core.content.IntentCompat.getParcelableExtra(incoming, Intent.EXTRA_STREAM, Uri::class.java)!!
            RecentFile(source.toString(), "notes.txt", "TEXT", Location(Place.APP), 0L)
        }
        val batch = File(File(target.cacheDir, "shared"), java.util.UUID.randomUUID().toString())
        try {
            val (intent, count) = cc.off42.office.ui.shareFiles(target, entries, batch)
            assertEquals(2, count)
            val sent = requireNotNull(intent)
            assertEquals(Intent.ACTION_SEND_MULTIPLE, sent.action)
            assertTrue((sent.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION) != 0)
            val uris = androidx.core.content.IntentCompat.getParcelableArrayListExtra(sent, Intent.EXTRA_STREAM, Uri::class.java)!!
            assertEquals(2, uris.distinct().size)
            assertEquals(contents, uris.map { uri ->
                target.contentResolver.openInputStream(uri)!!.bufferedReader().use { it.readText() }
            })
        } finally { batch.deleteRecursively() }
    }

    @Test
    fun independentShareUrisAndRestoredPendingOutput() = runBlocking {
        val first = fixture("sample.pdf")
        val second = fixture("sample.pptx")
        suspend fun share(bytes: ByteArray): Uri = androidx.core.content.IntentCompat.getParcelableExtra(
            cc.off42.office.ui.shareIntent(target, "report.pdf", "application/pdf", bytes), Intent.EXTRA_STREAM, Uri::class.java)!!
        val one = share(first)
        val two = share(second)
        assertTrue(one != two)
        assertTrue(target.contentResolver.openInputStream(one)!!.use { it.readBytes() }.contentEquals(first))
        assertTrue(target.contentResolver.openInputStream(two)!!.use { it.readBytes() }.contentEquals(second))

        val handle = androidx.lifecycle.SavedStateHandle()
        val app = activity.application
        lateinit var before: Off42ViewModel
        compose.runOnUiThread { before = Off42ViewModel(app, handle); before.output("original.pdf", first) }
        compose.waitUntil(30_000) { before.state.value.pendingOutput != null }
        val snapshot = androidx.lifecycle.SavedStateHandle(mapOf("output" to handle.get<android.os.Bundle>("output")))
        val destination = File(File(target.cacheDir, "shared"), "restored.pdf").apply { writeBytes(byteArrayOf()) }
        val destinationUri = FileProvider.getUriForFile(target, "${target.packageName}.files", destination)
        lateinit var after: Off42ViewModel
        compose.runOnUiThread { after = Off42ViewModel(app, snapshot); after.writePending(destinationUri) }
        compose.waitUntil(30_000) { after.state.value.pendingOutput == null }
        assertTrue(destination.readBytes().contentEquals(first))
        // Clearing pendingOutput promises that the next picker result will be handled immediately.
        repeat(3) { attempt ->
            compose.runOnUiThread { after.output("cancelled-$attempt.pdf", second) }
            compose.waitUntil(30_000) { after.state.value.pendingOutput != null }
            compose.runOnUiThread { after.writePending(null) }
            compose.waitUntil(30_000) { after.state.value.pendingOutput == null }
        }
        assertTrue(destination.readBytes().contentEquals(first))
    }

    @Test
    fun documentsOpenInEveryFormat() {
        for (name in listOf("sample.docx", "sample.odt", "sample.rtf")) {
            open(name)
            waitFor("doc-preview")
            if (phoneWord()) {
                // The format and counts: More > Document info on a phone (mobile v3).
                node("share").performClick()
                waitFor("doc-info")
                node("doc-info").performClick()
                waitFor("doc-stats")
                compose.onNode(hasTestTag("doc-stats") and hasText(formatName(current(name).extension), substring = true), useUnmergedTree = true).assertExists()
                node("doc-info-sheet-close").performClick()
                compose.waitUntil(5_000) { !exists("doc-stats") }
            } else waitFor("doc-stats")
            node("doc-preview").assertIsDisplayed()
        }
        screenshot("1-document")
        // Markdown and HTML open as their own text in the formatted view; plain text in the text editor.
        for (name in listOf("sample.md", "sample.html")) {
            open(name)
            waitFor("formatted-view")
            // Phone (mobile v3): Preview | Text under the app bar; the frame keeps the status-bar switch.
            node(if (exists("md-preview")) "md-preview" else "view-continuous").assertIsSelected()
        }
        open("sample.txt")
        waitFor("code-editor")
        if (exists("edit-start") || exists("edit-done"))
            compose.onNode(hasTestTag("file-title-sub") and hasText("UTF-8", substring = true), useUnmergedTree = true).assertExists()
        else waitFor("text-status")
    }

    /** Phones (mobile v3) open Markdown/text for reading: "Edit" starts editing (Done, Undo, Redo in the bar). */
    private fun textEdit() {
        compose.waitUntil(10_000) { exists("edit-start") || exists("edit-done") || exists("text-undo") || exists("markup-undo") || exists("formatted-view") }
        if (exists("edit-start")) node("edit-start").performClick()
    }

    /** A text-editor tool: in the tool row on a tablet, in ⋮ on a phone. */
    private fun textTool(tag: String) {
        if (!exists(tag)) { node("share").performClick(); waitFor(tag) }
        node(tag).performClick()
    }

    /** The text editor's Undo: the tool row on a tablet, the edit bar on a phone. */
    private fun textUndo() = node(if (exists("text-undo")) "text-undo" else "undo").performClick()

    /** Where the caret position and file settings are shown: the status bar, or the phone's subtitle. */
    private fun textStatus() = if (exists("text-status")) "text-status" else "file-title-sub"

    private fun current(name: String): OpenedFile = activity.viewModel.state.value.files.last { it.name == name }

    @Test
    fun markdownEditsInTheFormattedViewAreSavedAsMarkdown() {
        open("sample.md")
        waitFor("block-1")
        textEdit()
        // Tap the paragraph, type at its end, make a word bold through the toolbar.
        node("block-1").performClick()
        waitFor("formatted-field")
        val field = node("formatted-field")
        field.performTextReplacement("Revenue grew by 12% while costs stayed flat. Margins improved.")
        compose.waitUntil(10_000) { (current("sample.md").content as FileContent.Markup).source.contains("Margins improved.") }
        assertTrue((current("sample.md").content as FileContent.Markup).source.contains("**12%**"))
        field.performTextInputSelection(androidx.compose.ui.text.TextRange(0, 7))
        node("format-bold").performClick()
        compose.waitUntil(10_000) { (current("sample.md").content as FileContent.Markup).source.contains("**Revenue**") }
        // Undo removes the bold, Redo restores it.
        node("markup-undo").performClick()
        compose.waitUntil(10_000) { !(current("sample.md").content as FileContent.Markup).source.contains("**Revenue**") }
        node("markup-redo").performClick()
        compose.waitUntil(10_000) { (current("sample.md").content as FileContent.Markup).source.contains("**Revenue**") }
        // Heading 2 from the style menu.
        node("format-style").performClick()
        node("style-heading-2").performClick()
        compose.waitUntil(10_000) { (current("sample.md").content as FileContent.Markup).source.contains("## **Revenue**") }
        screenshot("9-markdown")

        // The file is edited in place; Save As Markdown writes the source with the edits.
        val destination = stubSaveDialog("edited.md")
        saveAs("md")
        val saved = String(awaitWritten(destination))
        assertTrue(saved, saved.startsWith("# Quarterly notes\n"))
        assertTrue(saved, saved.contains("## **Revenue** grew by **12%** while costs stayed flat. Margins improved."))
        assertTrue(saved, saved.contains("[off42](https://off42.cc)"))
    }

    @Test
    fun markupViewEditsApplyAsOneStepWhenSwitchingBack() {
        open("sample.md")
        compose.waitUntil(10_000) { exists("view-text") || exists("md-text") }
        val phone = exists("md-text")
        node(if (phone) "md-text" else "view-text").performClick()
        if (phone) textEdit()
        waitFor("code-editor")
        val source = (current("sample.md").content as FileContent.Markup).source
        node("code-editor").performTextReplacement(source.replace("Next steps", "Later steps"))
        // Phone: Done applies the Text view's edit as one step; then back to Preview.
        if (phone) { node("edit-done").performClick(); waitFor("md-preview") }
        node(if (phone) "md-preview" else "view-continuous").performClick()
        compose.waitUntil(10_000) { (current("sample.md").content as FileContent.Markup).source.contains("Later steps") }
        waitForText("Later steps")
        if (phone) { textEdit(); node("undo").performClick() } else node("markup-undo").performClick()
        compose.waitUntil(10_000) { (current("sample.md").content as FileContent.Markup).source == source }
    }

    @Test
    fun sourceFileEditorIndentsCommentsAndKeepsItsEncoding() {
        // CRLF with a UTF-8 BOM: edits keep both when saved.
        val bytes = byteArrayOf(0xEF.toByte(), 0xBB.toByte(), 0xBF.toByte()) + "def f():\r\n    pass\r\n".toByteArray()
        runBlocking { activity.viewModel.openBytes("tool.py", null, bytes) }
        waitFor("code-editor")
        textEdit()
        compose.onNode(hasTestTag(textStatus()) and hasText("UTF-8 BOM", substring = true), useUnmergedTree = true).assertExists()
        compose.onNode(hasTestTag(textStatus()) and hasText("CRLF", substring = true), useUnmergedTree = true).assertExists()
        val editor = node("code-editor")
        // Establish the input connection before placing the caret. Otherwise
        // the keyboard can restore its initial selection over the requested one.
        editor.performSemanticsAction(SemanticsActions.RequestFocus)
        fun placeCaret(offset: Int) {
            val selection = androidx.compose.ui.text.TextRange(offset)
            editor.performTextInputSelection(selection)
            compose.waitUntil(10_000) {
                editor.fetchSemanticsNode().config[SemanticsProperties.TextSelectionRange] == selection
            }
        }
        // Return after ":" keeps (deepens) the indentation.
        placeCaret(8)
        editor.performTextInput("\n")
        compose.waitUntil(10_000) { (current("tool.py").content as FileContent.Text).text.startsWith("def f():\n    \n") }
        // Wait for the caret to reach the first line before toggling its comment.
        placeCaret(0)
        if (exists("text-comment")) {
            node("text-comment").assertIsDisplayed().performSemanticsAction(SemanticsActions.OnClick)
        } else textTool("text-comment")
        compose.waitUntil(10_000) { (current("tool.py").content as FileContent.Text).text.startsWith("# def f():") }
        textUndo()
        compose.waitUntil(10_000) { (current("tool.py").content as FileContent.Text).text.startsWith("def f():") }
        // Go to Line.
        textTool("text-go-to-line")
        node("go-to-line-number").performTextReplacement("3")
        node("go-to-line-go").performClick()
        compose.waitUntil(5_000) {
            compose.onAllNodes(hasTestTag(textStatus()) and hasText(target.getString(R.string.text_line_column, 3, 1), substring = true), useUnmergedTree = true)
                .fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
        }
        // Wrap Lines is remembered.
        val wrapped = target.getSharedPreferences("doc42-text", android.content.Context.MODE_PRIVATE).getBoolean("wrap", true)
        textTool("text-wrap")
        assertEquals(!wrapped, target.getSharedPreferences("doc42-text", android.content.Context.MODE_PRIVATE).getBoolean("wrap", true))
        textTool("text-wrap")

        val destination = stubSaveDialog("tool.py")
        saveAs("py")
        val saved = awaitWritten(destination)
        assertEquals(listOf(0xEF.toByte(), 0xBB.toByte(), 0xBF.toByte()), saved.take(3))
        assertEquals("def f():\r\n    \r\n    pass\r\n", String(saved.copyOfRange(3, saved.size)))
        screenshot("10-code")
    }

    @Test
    fun textFileSavesAsAnotherFormatThroughTheRichPath() {
        open("sample.txt")
        waitFor("code-editor")
        val text = (current("sample.txt").content as FileContent.Text).text.lines().first { it.isNotBlank() }
        val docx = stubSaveDialog("text.docx")
        saveAs("docx")
        val html = documentHtml(awaitWritten(docx), "docx")
        assertTrue(html.contains(text.trim().take(10)))
        // Save As converts: the screen now shows the Word file.
        compose.waitUntil(30_000) { activity.viewModel.state.value.files.any { it.name == "text.docx" && it.content is FileContent.Document } }
    }

    @Test
    fun spreadsheetsShowTheirCells() {
        for (name in listOf("sample.xlsx", "sample.ods", "sample.csv", "sample.xls")) {
            open(name)
            waitFor("cell-0-0")
            compose.onNode(hasTestTag("cell-0-0") and hasText("Item")).assertExists()
        }
        screenshot("2-spreadsheet")
    }

    @Test
    fun presentationsShowTheirOutline() {
        for (name in listOf("sample.pptx", "sample.odp")) {
            open(name)
            waitFor("slide-0")
        }
        screenshot("3-presentation")
    }

    @Test
    fun sharedGifRotatesAndExportsTheDisplayedPixels() {
        val file = File(File(target.cacheDir, "shared").apply { mkdirs() }, "download").apply {
            writeBytes(fixture("pixels.gif"))
        }
        val uri = FileProvider.getUriForFile(target, "${target.packageName}.files", file)
        val intent = Intent(Intent.ACTION_VIEW).setDataAndType(uri, "image/gif").setPackage(target.packageName)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        activity.startActivity(intent)
        waitForText("download")
        // Rotate: in Edit under the picture on a phone (mobile v3 ImgCrop), in the toolbar on a tablet.
        if (exists("edit-start")) {
            // Info (mobile v3 ImgInfo): the picture's pixel size.
            node("image-info").performClick()
            compose.onNode(hasAnyAncestor(hasTestTag("image-info-size")) and hasText(target.getString(R.string.img_dimensions, 3, 2)),
                useUnmergedTree = true).assertExists()
            node("image-info-sheet-close").performClick()
            compose.waitUntil(5_000) { !exists("image-info-sheet") }
            node("edit-start").performClick()
        }
        val rotate = target.getString(R.string.image_rotate)
        compose.onAllNodes(hasText(rotate) or hasContentDescription(rotate))[0].performClick()
        waitForText("download.png")
        compose.onNodeWithContentDescription(target.getString(R.string.editor_undo)).performClick()
        compose.waitUntil(10_000) { activity.viewModel.state.value.files.last().name == "download" }
        compose.onNodeWithContentDescription(target.getString(R.string.editor_redo)).performClick()
        waitForText("download.png")
        val exported = stubSaveDialog("turned.png")
        saveAs("png")
        val data = awaitWritten(exported)
        val image = android.graphics.BitmapFactory.decodeByteArray(data, 0, data.size)
        assertEquals(2, image.width)
        assertEquals(3, image.height)
        assertEquals(android.graphics.Color.WHITE, image.getPixel(0, 0))
        assertEquals(android.graphics.Color.RED, image.getPixel(1, 0))
    }

    @Test
    fun pdfPagesRender() {
        open("sample.pdf")
        // The document's details are in the inspector (Document info in ⋮ on a phone, mobile v3).
        pdfInfo()
        waitFor("pdf-page-0")
        screenshot("4-pdf")
        pdfEdit()
        node("pdf-rotate-0").assertIsDisplayed().performClick()
        val extracted = stubSaveDialog("extracted.pdf")
        compose.waitUntil(30_000) { runCatching { node("pdf-extract-0").assertIsEnabled() }.isSuccess }
        node("pdf-extract-0").assertIsDisplayed().performClick()
        assertEquals(1u, cc.off42.mobile.pdfInfo(awaitWritten(extracted)).pages)
    }

    @Test
    fun openWithIntentUsesAContentUri() {
        val file = File(File(target.cacheDir, "shared").apply { mkdirs() }, "intent.docx").apply { writeBytes(fixture("sample.docx")) }
        val uri = FileProvider.getUriForFile(target, "${target.packageName}.files", file)
        activity.startActivity(
            Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/vnd.openxmlformats-officedocument.wordprocessingml.document")
                .setClass(target, MainActivity::class.java).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
        )
        compose.waitUntil(30_000) {
            compose.onAllNodes(hasTestTag("file-title") and hasText("intent.docx")).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
        }
    }

    /** Pages | Continuous | Text per format, at the right end of the bottom status bar (spec 2026-12-08). */
    @Test
    fun viewButtonsFollowTheFormatAtTheRightOfTheStatusBar() {
        fun views() = listOf("view-pages", "view-continuous", "view-text").filter(::exists)
        target.getSharedPreferences("doc42-views", android.content.Context.MODE_PRIVATE).edit().clear().commit()
        open("sample.docx")
        waitFor("doc-preview")
        if (phoneWord()) {
            // Phone (mobile v2): no status-bar switch for Word files; "View: Pages" in the ⋮ menu toggles the print layout.
            assertFalse(exists("view-switch"))
            togglePhonePages()
            waitFor("doc-pages")
            node("share").performClick()
            waitFor("view-pages")
            node("view-pages").assertIsSelected().performClick()
            compose.waitUntil(10_000) { !exists("doc-pages") }
            waitFor("paragraph-0")
        } else {
        waitFor("view-switch")
        assertEquals(listOf("view-pages", "view-continuous"), views())
        node("view-pages").assertIsSelected()
        compose.onNode(hasTestTag("view-pages") and hasContentDescription(target.getString(R.string.view_pages))).assertExists()
        compose.onNode(hasTestTag("view-continuous") and hasContentDescription(target.getString(R.string.view_continuous))).assertExists()
        // The switch sits at the right end of the status bar along the bottom of the document.
        val bar = node("doc-status-bar").fetchSemanticsNode().boundsInRoot
        val buttons = node("view-switch").fetchSemanticsNode().boundsInRoot
        val detail = node("file-detail").fetchSemanticsNode().boundsInRoot
        assertTrue("$buttons in $bar", buttons.right <= bar.right && bar.right - buttons.right < 64f && buttons.top >= bar.top && buttons.bottom <= bar.bottom)
        assertTrue("$bar at the bottom of $detail", detail.bottom - bar.bottom < 2f)
        node("view-continuous").performClick()
        node("view-continuous").assertIsSelected()
        node("view-pages").performClick()
        }

        for (name in listOf("sample.md", "sample.html")) {
            open(name)
            compose.waitUntil(10_000) { exists("view-switch") || exists("md-preview") }
            if (exists("md-preview")) {
                // Phone (mobile v3): Preview | Text under the app bar instead of the status-bar switch.
                assertTrue(views().isEmpty() && !exists("view-switch"))
                node("md-preview").assertIsSelected()
                compose.onNode(hasTestTag("md-text") and hasText(target.getString(R.string.view_text))).assertExists()
                continue
            }
            assertEquals(name, listOf("view-continuous", "view-text"), views())
            compose.onNode(hasTestTag("view-text") and hasContentDescription(target.getString(R.string.view_text))).assertExists()
            node("view-continuous").assertIsSelected()
        }
        if (exists("md-preview")) {
            node("md-text").performClick()
            waitFor("code-editor")
            node("md-text").assertIsSelected()
            node("md-preview").performClick()
            waitFor("formatted-view")
        } else {
        // Text view keeps the switch at the right end of the editor's status bar.
        node("view-text").performClick()
        waitFor("code-editor")
        node("view-text").assertIsSelected()
        node("view-continuous").performClick()
        waitFor("formatted-view")
        }

        // Plain text and source files: the text editor only, no view buttons.
        open("sample.txt")
        waitFor("code-editor")
        assertTrue(views().isEmpty() && !exists("view-switch") && !exists("md-preview"))
        runBlocking { activity.viewModel.openBytes("main.rs", null, "fn main() {}\n".toByteArray()) }
        waitFor("code-editor")
        compose.waitUntil(10_000) { activity.viewModel.state.value.files.any { it.name == "main.rs" } }
        assertTrue(views().isEmpty() && !exists("view-switch"))
    }

    /** No Export: Save As… lists every format DOC42 writes, says what is lost, and the screen follows the new file. */
    @Test
    fun saveAsOffersFormatsWithTheLossLineAndOpensTheSavedFile() {
        target.getSharedPreferences("doc42-views", android.content.Context.MODE_PRIVATE).edit().clear().commit()
        open("sample.md")
        waitFor("formatted-view")
        assertTrue(compose.onAllNodes(hasText("Export", substring = true, ignoreCase = true))
            .fetchSemanticsNodes(atLeastOneRootRequired = false).isEmpty())
        openSaveAs()
        for (format in listOf("md", "docx", "odt", "rtf", "html", "txt")) node("save-$format").assertExists()
        node("save-pdf").assertExists()
        assertTrue(!exists("save-markdown"))
        node("save-md").assertIsSelected()
        assertTrue(!exists("save-loss"))
        node("save-txt").performClick()
        compose.onNode(hasTestTag("save-loss") and hasText(target.getString(R.string.save_loss_text))).assertExists()
        node("save-html").performClick()
        assertTrue(!exists("save-loss"))
        // PDF: the note says the screen stays on this file.
        node("save-pdf").performScrollTo().performClick()
        compose.onNode(hasTestTag("save-loss") and hasText(target.getString(R.string.save_loss_pdf, "sample.md"))).assertExists()
        node("save-docx").performScrollTo().performClick()
        assertTrue(!exists("save-loss"))
        val docx = stubSaveDialog("converted.docx")
        node("save-confirm").performClick()
        assertTrue(documentHtml(awaitWritten(docx), "docx").contains("Quarterly"))
        compose.waitUntil(30_000) {
            compose.onAllNodes(hasTestTag("file-title") and hasText("converted.docx")).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
        }
        assertTrue(activity.viewModel.state.value.files.none { it.name == "sample.md" })
        waitFor("doc-preview")
        // The Word file opens in Word's view: Pages in the frame, reflowed reading on a phone (mobile v2).
        if (phoneWord()) waitFor("paragraph-0") else node("view-pages").assertIsSelected()
        // A Word file saved as Markdown shows the Markdown loss line.
        openSaveAs()
        node("save-md").performScrollTo().performClick()
        compose.onNode(hasTestTag("save-loss") and hasText(target.getString(R.string.save_loss_markdown))).assertExists()
    }

    /** The text of every page, through PdfRenderer (Android 15 / S extension 13), or null where it cannot read text. */
    @android.annotation.SuppressLint("NewApi")
    private fun pdfText(bytes: ByteArray): String? {
        if (android.os.Build.VERSION.SDK_INT < 30 ||
            android.os.ext.SdkExtensions.getExtensionVersion(android.os.Build.VERSION_CODES.S) < 13) return null
        val file = File.createTempFile("check", ".pdf", target.cacheDir).apply { writeBytes(bytes) }
        try {
            android.graphics.pdf.PdfRenderer(android.os.ParcelFileDescriptor.open(file, android.os.ParcelFileDescriptor.MODE_READ_ONLY)).use { pdf ->
                return (0 until pdf.pageCount).joinToString("\n") { i ->
                    pdf.openPage(i).use { page -> PdfPageText.read(page, "") }
                }
            }
        } finally {
            file.delete()
        }
    }

    /** Save As PDF writes the edited text as a PDF copy; the screen stays on the original file, still unsaved. */
    @Test
    fun saveAsPdfWritesTheEditedTextAndStaysOnTheOriginal() {
        open("sample.md")
        compose.waitUntil(10_000) { exists("view-text") || exists("md-text") }
        node(if (exists("md-text")) "md-text" else "view-text").performClick()
        textEdit()
        waitFor("code-editor")
        val source = (current("sample.md").content as FileContent.Markup).source
        // Saved straight from the Text view: Save As applies the pending markup edit first.
        node("code-editor").performTextReplacement(source.replace("Next steps", "Edited before PDF"))
        val pdf = stubSaveDialog("sample.pdf")
        saveAs("pdf")
        val bytes = awaitWritten(pdf)
        assertEquals("%PDF-", String(bytes.copyOfRange(0, 5), Charsets.ISO_8859_1))
        assertTrue(cc.off42.mobile.pdfInfo(bytes).pages >= 1u)
        pdfText(bytes)?.let { assertTrue(it, it.replace(Regex("\\s+"), " ").contains("Edited before PDF")) }
        // Still on the Markdown file, with its edit and unsaved.
        compose.onNode(hasTestTag("file-title") and hasText("sample.md")).assertExists()
        val file = current("sample.md")
        assertTrue((file.content as FileContent.Markup).source.contains("Edited before PDF"))
        assertTrue(activity.viewModel.state.value.files.none { it.name.endsWith(".pdf") })
        assertTrue(activity.viewModel.state.value.savedVersions[file.id] != file.version)

        // A Word file: the PDF has its text and the Word file stays open.
        open("sample.docx")
        val docxPdf = stubSaveDialog("sample-docx.pdf")
        saveAs("pdf")
        val fromDocx = awaitWritten(docxPdf)
        assertTrue(cc.off42.mobile.pdfInfo(fromDocx).pages >= 1u)
        pdfText(fromDocx)?.let { assertTrue(it, it.contains("Quarterly")) }
        compose.onNode(hasTestTag("file-title") and hasText("sample.docx")).assertExists()
    }

    /** EPUB opens in Continuous only and Save writes EPUB; a Word 97 file shows Pages and saves as .docx. */
    @Test
    fun epubAndWord97FilesOpenAndSave() {
        open("sample.epub")
        waitFor("doc-preview")
        assertTrue("EPUB has one view, so no switch", !exists("view-switch"))
        assertTrue(!exists("view-pages"))
        // EPUB is not edited in place: Save As offers EPUB first and writes it.
        val epub = stubSaveDialog("book.epub")
        openSaveAs()
        node("save-epub").assertIsSelected()
        node("save-pdf").performScrollTo().assertExists()
        node("save-epub").performScrollTo().performClick()
        node("save-confirm").performClick()
        val saved = awaitWritten(epub)
        assertTrue(cc.off42.mobile.documentInfo(saved, "epub").words > 10u)

        open("sample.doc")
        waitFor("doc-preview")
        node("view-pages").assertIsSelected()
        node("view-continuous").assertExists()
        waitFor("doc-page-0")
        openInspector()
        assertTrue("Word 97 files are not edited in place", !exists("edit-file"))
        inspectorDone()
        // Save As offers .docx first, with the Word 97 line.
        openSaveAs()
        assertTrue(!exists("save-doc"))
        node("save-docx").assertIsSelected()
        compose.onNode(hasTestTag("save-loss") and hasText(target.getString(R.string.save_loss_word97))).assertExists()
        node("save-epub").performScrollTo().assertExists()
        node("save-docx").performScrollTo().performClick()
        val docx = stubSaveDialog("sample.docx")
        node("save-confirm").performClick()
        assertTrue(documentHtml(awaitWritten(docx), "docx").contains("Привет, мир"))
        compose.waitUntil(30_000) {
            compose.onAllNodes(hasTestTag("file-title") and hasText("sample.docx")).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
        }
        assertTrue(activity.viewModel.state.value.files.none { it.name == "sample.doc" })
    }

    /** Arabic, Hebrew, Chinese, Thai, Cyrillic and emoji print with the device's own fonts (no bundled packs). */
    @Test
    fun otherScriptsPrintWithTheDevicesFonts() {
        val samples = listOf("Привет мир", "مرحبا بالعالم", "שלום עולם", "你好世界", "สวัสดีครับ", "😀")
        val markdown = "# Scripts\n\n" + samples.joinToString("\n\n") + "\n"
        val docx = cc.off42.mobile.documentConvert(markdown.toByteArray(), "md", "docx", false)
        @Suppress("UNCHECKED_CAST")
        val scripts = JsonReader(cc.off42.mobile.documentFontNeeds(docx, "docx")).read().let { (it as Map<String, Any?>)["scripts"] as List<Map<String, Any?>> }
        assertTrue(scripts.toString(), scripts.map { it["id"] }.containsAll(listOf("arabic", "hebrew", "cjk", "thai", "emoji")))
        for (script in scripts) assertEquals("${script["id"]}: ${script}", true, script["available"])

        runBlocking { activity.viewModel.openBytes("scripts.docx", null, docx) }
        // Pages in the frame; a phone shows Word files reflowed for reading (mobile v2).
        compose.waitUntil(30_000) { exists("doc-page-0") || exists("paragraph-0") }
        val pdf = stubSaveDialog("scripts.pdf")
        saveAs("pdf")
        val bytes = awaitWritten(pdf)
        val text = pdfText(bytes)?.replace(Regex("\\s+"), "")
        // PdfRenderer reads right-to-left runs in drawing order (Arabic lam-alef as one glyph), so Arabic and
        // Hebrew are checked letter by letter; the others as written.
        val rtl = setOf("مرحبا بالعالم", "שלום עולם")
        // PdfRenderer's text reader skips the emoji's text (kept as invisible text under the drawn glyph); their
        // colour is checked below.
        if (text != null) for (sample in samples.filter { it != "😀" }) {
            val plain = sample.replace(" ", "")
            if (sample in rtl) assertTrue("$sample in $text", plain.all { it in text })
            else assertTrue("$sample in $text", text.contains(plain))
        }
        // The page is drawn: dark text and the emoji in colour.
        val (dark, colour) = pagePixels(bytes) { r, g, b -> r < 80 && g < 80 && b < 80 } to
            pagePixels(bytes) { r, g, b -> maxOf(r, g, b) - minOf(r, g, b) > 100 }
        assertTrue("text drawn: $dark dark pixels", dark > 2000)
        assertTrue("emoji drawn in colour: $colour pixels", colour > 50)
    }

    /** Pixels of the first page (rendered at twice its size on white) that [matches] (red, green, blue). */
    private fun pagePixels(pdf: ByteArray, matches: (Int, Int, Int) -> Boolean): Int {
        val file = File.createTempFile("page", ".pdf", target.cacheDir).apply { writeBytes(pdf) }
        try {
            android.graphics.pdf.PdfRenderer(android.os.ParcelFileDescriptor.open(file, android.os.ParcelFileDescriptor.MODE_READ_ONLY)).use { renderer ->
                renderer.openPage(0).use { page ->
                    val bitmap = android.graphics.Bitmap.createBitmap(page.width * 2, page.height * 2, android.graphics.Bitmap.Config.ARGB_8888)
                    bitmap.eraseColor(android.graphics.Color.WHITE)
                    page.render(bitmap, null, null, android.graphics.pdf.PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                    val pixels = IntArray(bitmap.width * bitmap.height).also { bitmap.getPixels(it, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height) }
                    return pixels.count { p -> matches((p shr 16) and 0xFF, (p shr 8) and 0xFF, p and 0xFF) }
                }
            }
        } finally {
            file.delete()
        }
    }

    /** A picture chosen while editing Markdown is printed by Save As PDF (the engine gets it by its address). */
    @Test
    fun chosenPicturesArePrintedInThePdf() = runBlocking {
        val picture = File(File(target.cacheDir, "shared").apply { mkdirs() }, "chart.png")
        val png = android.graphics.Bitmap.createBitmap(40, 30, android.graphics.Bitmap.Config.ARGB_8888).apply { eraseColor(android.graphics.Color.RED) }
        picture.outputStream().use { png.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }
        val markdown = "# Picture\n\n![Chart](chart.png)\n"
        val opened = activity.viewModel.openBytes("picture.md", null, markdown.toByteArray())!!
        val uri = FileProvider.getUriForFile(target, "${target.packageName}.files", picture)
        assertEquals("chart.png", activity.viewModel.pickPicture(opened.id, uri))
        val file = current("picture.md")
        val bare = documentPdfFor(file)
        val pdf = stubSaveDialog("picture.pdf")
        waitFor("share")
        saveAs("pdf")
        val bytes = awaitWritten(pdf)
        // The red picture is drawn in the saved PDF; without the picture's bytes the engine prints a link instead.
        val red = { r: Int, g: Int, b: Int -> r > 200 && g < 60 && b < 60 }
        assertTrue("red pixels in the saved PDF", pagePixels(bytes, red) > 500)
        assertEquals(0, pagePixels(bare, red))
        picture.delete()
        Unit
    }

    /**
     * Relative pictures of a Markdown file opened from a folder the app cannot read: the notice offers folder access
     * once; after the grant the pictures show in Continuous and print in the PDF, and the folder is not offered again.
     * The system folder picker is answered by a stub and the granted tree is read by a stub reader (a test cannot
     * grant a real tree); [PictureFolders] path resolution is covered by the unit tests.
     */
    @Test
    fun picturesNextToAFileAreReadAfterFolderAccessIsGranted() = runBlocking {
        val png = java.io.ByteArrayOutputStream().also { out ->
            android.graphics.Bitmap.createBitmap(40, 30, android.graphics.Bitmap.Config.ARGB_8888).apply { eraseColor(android.graphics.Color.RED) }
                .compress(android.graphics.Bitmap.CompressFormat.PNG, 100, out)
        }.toByteArray()
        val authority = "com.android.externalstorage.documents"
        val folder = "primary:Off42Test-${java.util.UUID.randomUUID()}"
        val tree = android.provider.DocumentsContract.buildTreeDocumentUri(authority, folder)
        val source = android.provider.DocumentsContract.buildDocumentUri(authority, "$folder/notes.md")
        var reads = 0
        activity.viewModel.readFolderPicture = { t, s, src -> reads++; if (t == tree && s.authority == authority && src == "img/chart.png") png else null }
        val markdown = "# Pictures\n\n![Chart](img/chart.png)\n"
        activity.viewModel.openBytes("notes.md", null, markdown.toByteArray(), source)
        waitFor("picture-folder-notice")
        assertEquals("nothing is read before the grant", 0, reads)
        intending(hasAction(Intent.ACTION_OPEN_DOCUMENT_TREE))
            .respondWith(Instrumentation.ActivityResult(Activity.RESULT_OK, Intent().setData(tree)))
        node("picture-folder-allow").performClick()
        compose.waitUntil(10_000) { activity.viewModel.pictures(current("notes.md").id)["img/chart.png"] != null }
        compose.waitUntil(10_000) { !exists("picture-folder-notice") }
        // Shown in Continuous as the picture itself (the address placeholder has no description).
        if (exists("view-continuous")) node("view-continuous").performClick()
        compose.waitUntil(10_000) {
            compose.onAllNodes(hasTestTag("picture") and hasContentDescription("img/chart.png"), useUnmergedTree = true)
                .fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
        }
        val pdf = stubSaveDialog("notes.pdf")
        saveAs("pdf")
        val red = { r: Int, g: Int, b: Int -> r > 200 && g < 60 && b < 60 }
        assertTrue("red pixels in the saved PDF", pagePixels(awaitWritten(pdf), red) > 500)
        // Another file of that folder is read at once, without an offer.
        activity.viewModel.openBytes("other.md", null, markdown.toByteArray(),
            android.provider.DocumentsContract.buildDocumentUri(authority, "$folder/other.md"))
        compose.waitUntil(10_000) { activity.viewModel.pictures(current("other.md").id).isNotEmpty() }
        assertTrue(!exists("picture-folder-notice"))

        // Declined: the notice goes and does not come back for that folder.
        val elsewhere = android.provider.DocumentsContract.buildDocumentUri(authority, "$folder-b/report.md")
        activity.viewModel.openBytes("report.md", null, markdown.toByteArray(), elsewhere)
        waitFor("picture-folder-notice")
        node("picture-folder-later").performClick()
        compose.waitUntil(10_000) { !exists("picture-folder-notice") }
        activity.viewModel.openBytes("again.md", null, markdown.toByteArray(),
            android.provider.DocumentsContract.buildDocumentUri(authority, "$folder-b/again.md"))
        compose.waitUntil(10_000) { activity.viewModel.state.value.files.any { it.name == "again.md" } }
        Thread.sleep(1500)
        assertTrue("offered once per folder", !exists("picture-folder-notice"))
        // Files opened without an address (created here, or shared as bytes) are never offered.
        activity.viewModel.openBytes("plain.md", null, markdown.toByteArray())
        Thread.sleep(1500)
        assertTrue(!exists("picture-folder-notice"))
        Unit
    }

    /**
     * Workbooks and decks are saved as PDF through Save As: a copy, the screen stays on the original. A workbook's
     * PDF prints the sheet on screen; "PDF, all sheets" prints every sheet.
     */
    @Test
    fun spreadsheetsAndPresentationsSaveAsPdf() {
        open("two-sheets.xlsx")
        waitFor("sheet-tab-1")
        node("sheet-tab-1").performClick()
        val shown = stubSaveDialog("book.pdf")
        saveAs("pdf")
        val sheet = awaitWritten(shown)
        assertEquals("%PDF-", String(sheet.copyOfRange(0, 5), Charsets.ISO_8859_1))
        // The second sheet's page, not the first's: drawn like the engine's PDF of that sheet.
        val dark = { r: Int, g: Int, b: Int -> r < 100 && g < 100 && b < 100 }
        val second = cc.off42.mobile.spreadsheetPdf(fixture("two-sheets.xlsx"), "xlsx", """{"sheet":1,"charts":true}""")
        val first = cc.off42.mobile.spreadsheetPdf(fixture("two-sheets.xlsx"), "xlsx", """{"sheet":0,"charts":true}""")
        assertEquals(pagePixels(second, dark), pagePixels(sheet, dark))
        assertTrue(pagePixels(first, dark) != pagePixels(sheet, dark))
        val all = stubSaveDialog("all.pdf")
        openSaveAs()
        node("save-pdf-all").performScrollTo().performClick()
        node("save-confirm").performClick()
        val sheets = cc.off42.mobile.pdfInfo(awaitWritten(all)).pages
        assertEquals(cc.off42.mobile.pdfInfo(first).pages + cc.off42.mobile.pdfInfo(second).pages, sheets)
        compose.onNode(hasTestTag("file-title") and hasText("two-sheets.xlsx")).assertExists()
        assertTrue(activity.viewModel.state.value.files.none { it.name.endsWith(".pdf") })
        // A read-only XLS workbook is saved as PDF too.
        open("sample.xls")
        val xls = stubSaveDialog("old.pdf")
        saveAs("pdf")
        assertTrue(cc.off42.mobile.pdfInfo(awaitWritten(xls)).pages >= 1u)

        open("sample.pptx")
        val deck = stubSaveDialog("deck.pdf")
        saveAs("pdf")
        val slides = awaitWritten(deck)
        val visible = presentationOutline(fixture("sample.pptx"), "pptx").count { !it.hidden }
        assertEquals(visible, cc.off42.mobile.pdfInfo(slides).pages.toInt())
        compose.onNode(hasTestTag("file-title") and hasText("sample.pptx")).assertExists()
        val file = current("sample.pptx")
        assertTrue("a PDF copy does not mark the deck saved", activity.viewModel.state.value.savedVersions[file.id] == file.version)
    }

    /** Pages shows the engine's paginated layout: one separate sheet per page of the PDF it saves. */
    @Test
    fun pagesViewShowsTheLaidOutPages() {
        val markdown = buildString {
            append("# Long report\n\n")
            repeat(90) { append("Paragraph ${it + 1}: the quick brown fox jumps over the lazy dog, again and again.\n\n") }
        }
        val docx = cc.off42.mobile.documentConvert(markdown.toByteArray(), "md", "docx", false)
        val expected = cc.off42.mobile.pdfInfo(cc.off42.mobile.documentPdf(docx, "docx", "long")).pages.toInt()
        assertTrue("$expected pages", expected > 1)
        runBlocking { activity.viewModel.openBytes("long.docx", null, docx) }
        compose.waitUntil(30_000) {
            compose.onAllNodes(hasTestTag("file-title") and hasText("long.docx")).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
        }
        waitFor("doc-preview")
        if (phoneWord()) togglePhonePages() else node("view-pages").assertIsSelected()
        waitFor("doc-pages")
        waitFor("doc-page-0")
        compose.onNode(hasTestTag("doc-page-0") and hasContentDescription(target.getString(R.string.pdf_page, 1, expected))).assertExists()
        // Separate sheets: the second page starts below the first, with the grey desk between them.
        // A short landscape viewport can fit less than one page. Scroll to the
        // boundary so the lazy list composes both sheets before measuring.
        if (!exists("doc-page-1")) {
            val height = node("doc-page-0").fetchSemanticsNode().size.height
            val viewport = node("doc-pages").fetchSemanticsNode().size.height
            node("doc-pages").performSemanticsAction(SemanticsActions.ScrollBy) { it(0f, height - viewport / 2f) }
            waitFor("doc-page-1")
        }
        val first = node("doc-page-0").fetchSemanticsNode().boundsInRoot
        val second = node("doc-page-1").fetchSemanticsNode().boundsInRoot
        assertTrue("$first / $second", second.top > first.bottom)
        node("doc-pages").performScrollToIndex(expected - 1)
        waitFor("doc-page-${expected - 1}")
        compose.onNode(hasTestTag("doc-page-${expected - 1}") and
            hasContentDescription(target.getString(R.string.pdf_page, expected, expected))).assertExists()
        assertTrue(!exists("doc-page-$expected"))
        // Continuous (the phone's reflowed reading) shows the flowing text instead of pages.
        if (phoneWord()) togglePhonePages() else node("view-continuous").performClick()
        compose.waitUntil(10_000) { !exists("doc-pages") }
        waitFor("doc-preview")
    }

    @Test
    fun saveAsConvertsThroughTheSystemSaveDialog() {
        open("sample.md")
        val docx = stubSaveDialog("out.docx")
        saveAs("docx")
        val bytes = awaitWritten(docx)
        assertTrue(documentHtml(bytes, "docx").contains("Quarterly"))

        // A Word file keeps package parts that ODT cannot carry: the app asks first.
        open("sample.docx")
        val odt = stubSaveDialog("out.odt")
        saveAs("odt")
        waitFor("convert-anyway")
        node("convert-anyway").performClick()
        assertTrue(documentHtml(awaitWritten(odt), "odt").contains("Quarterly"))

        open("sample.csv")
        val ods = stubSaveDialog("out.ods")
        saveAs("ods")
        val book = spreadsheetOpen(awaitWritten(ods), "ods", 100u, 100u)
        assertTrue(book.sheets[0].cells.any { it.text == "Item" })

        open("sample.pptx")
        val odp = stubSaveDialog("out.odp")
        saveAs("odp")
        assertEquals(presentationOutline(fixture("sample.pptx"), "pptx").size, presentationOutline(awaitWritten(odp), "odp").size)
    }

    /** LBL42: New opens the label sheet editor; the sheet is laid out again as the labels change, and Save As
     * always writes the sheet for the current labels (never an earlier layout). Undo returns the previous labels. */
    @Test
    fun changingLabelInputsInvalidatesExport() {
        section("LABELS")
        node("new-labels").performClick()
        waitFor("label-editor")
        waitFor("sheet-status")
        val first = activity.viewModel.labelSheet
        openInspector()
        node("label-lines").performScrollTo().performTextReplacement("New batch | BATCH-2 | 200")
        closeSoftKeyboard()
        compose.waitUntil(30_000) { activity.viewModel.labelSheet?.input?.lines == "New batch | BATCH-2 | 200" }
        assertTrue(activity.viewModel.labelSheet !== first)
        inspectorDone()
        waitFor("sheet-status")
        val destination = stubSaveDialog("revised-labels.pdf")
        node("share").performClick()
        node("sheet-save").performClick()
        assertTrue(cc.off42.mobile.pdfInfo(awaitWritten(destination)).pages > 1u)
        // Undo returns the sample labels and lays them out again.
        node("undo").performClick()
        compose.waitUntil(30_000) { activity.viewModel.labelSheet?.input?.lines?.startsWith("Box 1") == true }
        node("redo").assertIsEnabled()
    }

    @Test
    fun codesAndLabelSheetsGenerate() {
        section("LABELS")
        node("new-labels").performClick()
        waitFor("sheet-status")
        // A new sheet opens with its settings; on a phone they cover the tools until Done.
        inspectorDone()
        node("labels-codes").performClick()
        waitFor("code-preview")
        node("code-value").performTextReplacement("OFF42-0001")
        closeSoftKeyboard()
        waitFor("code-preview")
        screenshot("5-codes")
        val png = stubSaveDialog("code.png")
        // These controls live in a regular scroll column. Their accessibility actions
        // run on the UI thread even while the phone is resizing after text entry.
        node("code-save-png").assertIsEnabled().performSemanticsAction(SemanticsActions.OnClick)
        assertTrue(awaitWritten(png).copyOfRange(1, 4).contentEquals("PNG".toByteArray()))
        node("tool-done").performClick()
        // The tool sheet slides away before the toolbar under it takes taps again.
        compose.waitUntil(10_000) { !exists("tool-done") }
        // The "saved" notice for the PNG sits over the phone's bottom tools.
        waitForNoticeGone()
        node("labels-marks").performClick()
        waitFor("marks-search")
        node("marks-search").performTextReplacement("CE")
        closeSoftKeyboard()
        // The search keeps CE among its results; in the half-height sheet it may sit below the first rows.
        compose.waitUntil(30_000) {
            runCatching { node("marks-grid").performScrollToKey("ce") }.isSuccess && exists("mark-ce")
        }
        node("mark-ce").assertIsDisplayed()
    }

    // MARK: - Typing on the page, cell formats and sheets, PDF markup, New PDF/image, scan text layer

    private fun paragraphs(name: String): List<DocBlock> = current(name).let { file ->
        cc.off42.mobile.EditSession.open(file.bytes, file.extension).use { parseDocSnapshot(it.snapshot("")).blocks.filter(DocBlock::isParagraph) }
    }

    /**
     * Starts typing in a Word/OpenDocument/RTF file: on a phone the file opens for reading and the pencil starts
     * editing (mobile v2); the wide frame types in its Continuous view.
     */
    private fun startTyping() {
        compose.waitUntil(10_000) { exists("edit-start") || exists("view-continuous") }
        if (exists("edit-start")) node("edit-start").performClick() else node("view-continuous").performClick()
    }

    /** A Word/OpenDocument/RTF file on a phone (mobile v3): reflowed for reading, Pages and Document info in More. */
    private fun phoneWord() = exists("edit-start")

    /** Toggles the phone's "View: Pages" menu item. */
    private fun togglePhonePages() {
        node("share").performClick()
        waitFor("view-pages")
        node("view-pages").performClick()
    }

    /** A format control: in the wide frame's format bar, or in the phone's "A" sheet (Text or Paragraph tab). */
    private fun formatControl(tag: String, paragraph: Boolean = false) {
        if (!exists(tag) || (paragraph && exists("page-format"))) {
            if (!exists("format-sheet")) node("page-format").performClick()
            waitFor("format-sheet")
            node(if (paragraph) "format-tab-paragraph" else "format-tab-text").performClick()
            waitFor(tag)
        }
        node(tag).performScrollTo().performClick()
    }

    /** Closes the phone's "A" sheet when it is open. */
    private fun closeFormatSheet() {
        if (exists("format-sheet-close")) node("format-sheet-close").performClick()
        compose.waitUntil(10_000) { !exists("format-sheet") }
    }

    @Test
    fun wordFileIsTypedOnThePageWithFormatsUndoAndSaving() {
        compactWindow()
        open("sample.docx")
        startTyping()
        waitFor("paragraph-1")
        val first = paragraphs("sample.docx").first().text
        node("paragraph-0").performClick()
        waitFor("page-field")
        // A centred tap can put the caret inside the text at a different density.
        // The editable field includes a start marker before the first character.
        node("page-field").performTextInputSelection(androidx.compose.ui.text.TextRange(first.length + 1))
        node("page-field").performTextInput(" typed")
        // A pause applies the typing as one step of the file.
        compose.waitUntil(15_000) { paragraphs("sample.docx").first().text == "$first typed" }
        // Return starts a new paragraph, applied at once; the field moves into it.
        node("page-field").performTextInput("\nNext line")
        compose.waitUntil(15_000) { paragraphs("sample.docx").getOrNull(1)?.text == "Next line" }
        assertEquals("$first typed", paragraphs("sample.docx").first().text)
        // Bold over "Next" (the field holds an invisible start mark before the text).
        node("page-field").performTextInputSelection(androidx.compose.ui.text.TextRange(1, 5))
        node("page-bold").performClick()
        compose.waitUntil(15_000) { paragraphs("sample.docx")[1].runs.firstOrNull()?.let { it.text == "Next" && it.bold } == true }
        formatControl("page-style")
        node("page-style-heading1").performClick()
        compose.waitUntil(15_000) { paragraphs("sample.docx")[1].style == "heading1" }
        formatControl("page-align-center", paragraph = true)
        compose.waitUntil(15_000) { paragraphs("sample.docx")[1].align == "center" }
        closeFormatSheet()
        // Undo and Redo in the title bar step through the same history.
        node("undo").performClick()
        compose.waitUntil(15_000) { paragraphs("sample.docx")[1].align != "center" }
        assertEquals("heading1", paragraphs("sample.docx")[1].style)
        node("redo").performClick()
        compose.waitUntil(15_000) { paragraphs("sample.docx")[1].align == "center" }
        closeSoftKeyboard()
        val destination = stubSaveDialog("typed.docx")
        saveAs("docx")
        val saved = awaitWritten(destination)
        val reopened = cc.off42.mobile.EditSession.open(saved, "docx").use { parseDocSnapshot(it.snapshot("")).blocks.filter(DocBlock::isParagraph) }
        assertEquals("$first typed", reopened[0].text)
        assertEquals("Next line", reopened[1].text)
        assertEquals("heading1", reopened[1].style)
        assertTrue(reopened[1].runs.first().bold)
    }

    /**
     * Regression: with the device keyboard, Return used to copy the paragraph it left into the new one (the keyboard
     * sent the old text once more), and Backspace at the start of a paragraph joined it twice and reported an error.
     */
    /** Waits until the device keyboard is shown (its window insets are visible). */
    private fun awaitKeyboard() {
        compose.waitUntil(10_000) {
            var shown = false
            instrumentation.runOnMainSync {
                shown = androidx.core.view.ViewCompat.getRootWindowInsets(activity.window.decorView)
                    ?.isVisible(androidx.core.view.WindowInsetsCompat.Type.ime()) == true
            }
            shown
        }
        Thread.sleep(500)
    }

    @Test
    fun keyboardReturnAndBackspaceKeepParagraphsApart() {
        compactWindow()
        open("sample.rtf")
        startTyping()
        waitFor("paragraph-0")
        val count = paragraphs("sample.rtf").size
        node("paragraph-0").performClick()
        waitFor("page-field")
        // The device keyboard takes the caret from the field when it starts: type once it is up and has the caret.
        awaitKeyboard()
        node("page-field").performTextInputSelection(androidx.compose.ui.text.TextRange(1))
        compose.waitForIdle()
        shell("input text First")
        shell("input keyevent 66")
        shell("input text Second")
        compose.waitUntil(15_000) { paragraphs("sample.rtf").let { it.size == count + 1 && it[0].text == "First" && it[1].text.startsWith("Second") } }
        val rest = paragraphs("sample.rtf")[1].text.removePrefix("Second")
        // Backspace at the start of the second paragraph joins it to the first, once.
        node("page-field").performTextInputSelection(androidx.compose.ui.text.TextRange(1))
        // As above: the keyboard deletes at the caret it was told about, so let the new caret reach it first.
        compose.waitForIdle()
        Thread.sleep(500)
        shell("input keyevent 67")
        compose.waitUntil(15_000) { paragraphs("sample.rtf").size == count }
        compose.waitForIdle()
        Thread.sleep(1500)
        val joined = paragraphs("sample.rtf")
        assertEquals(count, joined.size)
        assertEquals("FirstSecond$rest", joined[0].text)
        assertTrue(activity.viewModel.state.value.notice?.error != true)
    }

    @Test
    fun cellFormatsAndSheetCommandsAreUndoable() {
        open("sample.xlsx")
        fun format() = current("sample.xlsx").let { cc.off42.mobile.spreadsheetCellFormat(it.bytes, it.extension, 0u, "A1") }
        fun sheets() = current("sample.xlsx").let { cc.off42.mobile.spreadsheetOpen(it.bytes, it.extension, 10u, 10u).sheets.map { s -> s.name } }
        openInspector()
        waitFor("cell-number-format")
        // Number formats are chips (mobile v3 XlsFormat), not a dropdown.
        node("cell-number-number").performScrollTo().performClick()
        compose.waitUntil(15_000) { format().numberFormat == "0.00" }
        node("cell-decimals-more").performScrollTo().performClick()
        compose.waitUntil(15_000) { format().decimals.toInt() == 3 }
        node("cell-thousands").performScrollTo().performClick()
        compose.waitUntil(15_000) { format().numberFormat == "#,##0.000" }
        if (exists("cell-tab-cell")) node("cell-tab-cell").performClick()
        node("cell-bold").performScrollTo().performClick()
        compose.waitUntil(15_000) { format().bold }
        node("cell-fill-FFF2CC").performScrollTo().performClick()
        compose.waitUntil(15_000) { format().fill.equals("#FFF2CC", ignoreCase = true) }
        node("cell-border-all").performScrollTo().performClick()
        compose.waitUntil(15_000) { format().let { it.borderTop && it.borderBottom && it.borderLeft && it.borderRight } }
        node("cell-align-center").performScrollTo().performClick()
        compose.waitUntil(15_000) { format().align == "center" }
        // Each change is one step: Undo takes back the alignment only.
        inspectorDone()
        node("undo").performClick()
        compose.waitUntil(15_000) { format().align != "center" }
        assertTrue(format().borderTop)

        val before = sheets()
        waitForNoticeGone()
        node("sheet-add").performClick()
        compose.waitUntil(15_000) { sheets().size == before.size + 1 }
        val added = before.size
        compose.waitUntil(5_000) { node("sheet-tab-$added").fetchSemanticsNode().config.getOrNull(SemanticsProperties.Selected) == true }
        node("sheet-tab-$added").performTouchInput { longClick() }
        node("sheet-rename").performClick()
        node("sheet-name-field").performTextReplacement("Totals")
        node("sheet-rename-confirm").performClick()
        compose.waitUntil(15_000) { sheets().last() == "Totals" }
        node("sheet-tab-$added").performTouchInput { longClick() }
        node("sheet-delete").performClick()
        node("sheet-delete-confirm").performClick()
        compose.waitUntil(15_000) { sheets() == before }
        node("undo").performClick()
        compose.waitUntil(15_000) { sheets() == before + "Totals" }
    }

    /** PDF details: the inspector on a tablet; More > Document info on a phone (mobile v3). */
    private fun pdfInfo() {
        waitFor("pdf-pages")
        if (exists("edit-start")) {
            node("share").performClick()
            waitFor("pdf-doc-info")
            node("pdf-doc-info").performClick()
            waitFor("pdf-info")
            node("pdf-info").assertIsDisplayed()
            node("pdf-info-sheet-close").performClick()
            compose.waitUntil(5_000) { !exists("pdf-info") }
        } else {
            openInspector()
            waitFor("pdf-info")
            node("pdf-info").assertIsDisplayed()
            inspectorDone()
        }
    }

    /** PDF tools: the tablet toolbar; on a phone (mobile v3) Edit shows the tool strip. */
    private fun pdfEdit() {
        waitFor("pdf-pages")
        if (exists("edit-start")) node("edit-start").performClick()
        // Both the wide toolbar and the compact strip expose the artwork action.
        waitFor("pdf-artwork")
    }

    @Test
    fun pdfMarkupAndSignatureAreWrittenIntoThePage() {
        open("sample.pdf")
        pdfEdit()
        fun text() = String(current("sample.pdf").bytes, Charsets.ISO_8859_1)
        val original = text()
        fun draw(tool: String, marker: String) {
            assertFalse(marker in original)
            node(tool).performClick()
            waitFor("pdf-markup-canvas")
            node("pdf-markup-canvas").performTouchInput {
                swipe(androidx.compose.ui.geometry.Offset(width * 0.2f, height * 0.3f), androidx.compose.ui.geometry.Offset(width * 0.6f, height * 0.4f), 400)
            }
            compose.waitUntil(15_000) { marker in text() }
        }
        draw("pdf-pen", "/Ink")
        draw("pdf-rectangle", "/Square")
        draw("pdf-highlight", "/Highlight")
        node("pdf-text").performClick()
        node("pdf-markup-canvas").performTouchInput { click(center) }
        node("pdf-text-field").performTextReplacement("Checked")
        node("pdf-text-confirm").performClick()
        compose.waitUntil(15_000) { "/FreeText" in text() }
        node("undo").performClick()
        compose.waitUntil(15_000) { "/FreeText" !in text() }
        assertTrue("/Highlight" in text())
        node("redo").performClick()
        compose.waitUntil(15_000) { "/FreeText" in text() }
        node("pdf-markup-done").performClick()
        waitFor("pdf-pages")

        // A signature from the library goes into the page content (an image, not an annotation).
        fun pictures() = Regex("/Subtype\\s*/Image").findAll(text()).count()
        val before = pictures()
        node("pdf-artwork").performClick()
        waitFor("sig-name")
        node("sig-name").performTextReplacement("Anna Smith")
        closeSoftKeyboard()
        node("sig-generate").performScrollTo().performClick()
        val grid = node("signatures")
        compose.waitUntil(30_000) {
            grid.performScrollToIndex(1)
            exists("sig-place-0") && runCatching { node("sig-place-0").assertIsEnabled() }.isSuccess
        }
        node("sig-place-0").performClick()
        waitFor("pdf-place-ghost")
        node("pdf-place-ghost").performTouchInput { swipe(center, center + androidx.compose.ui.geometry.Offset(0f, 80f), 300) }
        node("pdf-place-confirm").performClick()
        compose.waitUntil(15_000) { pictures() > before }
        assertFalse(exists("pdf-place-ghost"))
        node("undo").performClick()
        compose.waitUntil(15_000) { pictures() == before }
    }

    @Test
    fun newCreatesABlankPdfAndImage() {
        section("PDF")
        newFile()
        compose.waitUntil(15_000) { activity.viewModel.state.value.files.any { it.extension == "pdf" } }
        val pdf = activity.viewModel.state.value.files.last { it.extension == "pdf" }
        assertEquals(1u, cc.off42.mobile.pdfInfo(pdf.bytes).pages)
        waitFor("pdf-pages")
        node("back").performClick()
        section("IMAGES")
        newFile()
        compose.waitUntil(15_000) { activity.viewModel.state.value.files.any { it.extension == "png" } }
        val png = activity.viewModel.state.value.files.last { it.extension == "png" }.bytes
        val bitmap = android.graphics.BitmapFactory.decodeByteArray(png, 0, png.size)
        assertEquals(1600, bitmap.width)
        assertEquals(1200, bitmap.height)
        assertEquals(android.graphics.Color.WHITE, bitmap.getPixel(800, 600))
    }

    @Test
    fun savedScansCarryTheRecognisedTextInvisibly() {
        org.junit.Assume.assumeTrue(android.os.Build.VERSION.SDK_INT >= 35)
        val png = cc.off42.mobile.imageBlank(1240u, 1754u, "")
        val page = load(1L, "page.png", "png", cc.off42.mobile.FileKind.IMAGE, png)
        val words = RecognizedText("Invoice 118", listOf(cc.off42.mobile.ScanTextBox("Invoice", 120u, 150u, 300u, 60u),
            cc.off42.mobile.ScanTextBox("118", 450u, 150u, 120u, 60u)))
        val pdf = cc.off42.office.ui.scannedPdf(listOf(page), listOf(words))
        val file = File(target.cacheDir, "scan-text.pdf").apply { writeBytes(pdf) }
        val renderer = android.graphics.pdf.PdfRenderer(android.os.ParcelFileDescriptor.open(file, android.os.ParcelFileDescriptor.MODE_READ_ONLY))
        try {
            val p = renderer.openPage(0)
            try {
                val text = PdfPageText.read(p, " ")
                assertTrue(text, text.contains("Invoice") && text.contains("118"))
                // A4 portrait: the picture fills the page at the resolution that fits it.
                assertTrue("${p.width}", p.width in 590..600)
            } finally { p.close() }
        } finally { renderer.close() }
        file.delete()
    }

    private fun assertTransparentArtwork(bytes: ByteArray) {
        assertTrue(bytes.take(8).toByteArray().contentEquals(byteArrayOf(-119, 80, 78, 71, 13, 10, 26, 10)))
        val bitmap = android.graphics.BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
        try {
            val pixels = IntArray(bitmap.width * bitmap.height)
            bitmap.getPixels(pixels, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
            assertTrue(pixels.any { android.graphics.Color.alpha(it) > 0 })
            assertTrue(pixels.any { android.graphics.Color.alpha(it) == 0 })
        } finally { bitmap.recycle() }
    }

    @Test
    fun signaturesAndStampsDraw() {
        open("sample.pdf")
        pdfEdit()
        node("pdf-artwork").assertIsDisplayed()
        screenshot("6-pdf-tools")
        node("pdf-artwork").performClick()
        waitFor("sig-name")
        node("sig-name").performTextReplacement("Anna Smith")
        closeSoftKeyboard()
        node("sig-generate").performScrollTo().assertIsDisplayed().performClick()
        // The form occupies item 0 on both screen sizes. Bring item 1 into composition
        // when the background generator finishes, even if it was initially off screen.
        val grid = node("signatures")
        val firstDesign = compose.onAllNodes(hasTestTag("signature-0"), useUnmergedTree = true)
        compose.waitUntil(30_000) {
            grid.performScrollToIndex(1)
            firstDesign.fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
        }
        node("signature-0").assertIsDisplayed()
        val inSignature = hasAnyAncestor(hasTestTag("signature-0"))
        val drawing = hasContentDescription(target.getString(R.string.sig_alt, "Anna Smith"))
        compose.waitUntil(30_000) {
            compose.onAllNodes(inSignature and drawing).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
        }
        val signature = stubSaveDialog("generated-signature.png")
        compose.onNode(inSignature and hasText(target.getString(R.string.save_png))).performScrollTo().performClick()
        assertTransparentArtwork(awaitWritten(signature))
        node("marks-tab-1").performClick()
        waitFor("stamp-preview")
        compose.waitUntil(30_000) { runCatching { node("stamp-save").assertIsEnabled() }.isSuccess }
        val stamp = stubSaveDialog("generated-stamp.png")
        node("stamp-save").performScrollTo().performClick()
        assertTransparentArtwork(awaitWritten(stamp))
        node("close-pdf-artwork").performClick()
        if (exists("edit-done")) node("edit-done").performClick()
        pdfInfo()
    }

    @Test
    fun worksheetAndUnappliedEditSurviveRotation() {
        fun rotate(orientation: Int, expected: Int) {
            compose.runOnUiThread { activity.requestedOrientation = orientation }
            compose.waitUntil(15_000) { activity.resources.configuration.orientation == expected }
            compose.waitForIdle()
        }
        try {
            rotate(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT, Configuration.ORIENTATION_PORTRAIT)
            open("two-sheets.xlsx")
            node("sheet-tab-1").performClick()
            openInspector()
            waitFor("cell-value")
            waitForText("Second value")
            node("cell-value").performTextReplacement("Draft from portrait")
            closeSoftKeyboard()
            // Turned before the pause that applies it: the typed value is kept (applied when the panel goes).
            rotate(ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE, Configuration.ORIENTATION_LANDSCAPE)
            compose.waitUntil(10_000) { field("two-sheets.xlsx", 1, "A1").text == "Draft from portrait" }
            node("sheet-tab-1").assertIsSelected()
            node("cell-0-0").assertIsDisplayed()
            // The document browser is its own screen: it is not shown beside an open file on any size.
            node("file-list").assertDoesNotExist()
            rotate(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT, Configuration.ORIENTATION_PORTRAIT)
            node("sheet-tab-1").assertIsSelected()
            val destination = stubSaveDialog("after-rotation.xlsx")
            saveAs("xlsx")
            val data = awaitWritten(destination)
            assertEquals("Item", cc.off42.mobile.officeRead(data, "xlsx", 0u, "A1").text)
            assertEquals("Draft from portrait", cc.off42.mobile.officeRead(data, "xlsx", 1u, "A1").text)
        } finally {
            compose.runOnUiThread { activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED }
        }
    }

    @Test
    fun darkModeFollowsTheSystem() {
        open("sample.pptx")
        shell("cmd uimode night yes")
        compose.waitUntil(15_000) {
            (activity.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES
        }
        compose.waitUntil(15_000) {
            compose.onAllNodes(hasTestTag("file-title") and hasText("sample.pptx")).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
        }
        waitFor("slide-0")
        screenshot("8-dark")
    }

    /** XLS42 on a phone: a long press extends the selection to a range; the strip sums it and Clear empties it (one Undo step). */
    @Test
    fun rangeSelectionSumsAndClears() {
        runBlocking { activity.viewModel.openBytes("range.csv", null, "Item,Qty\nA,7\nB,5".toByteArray()) }
        waitFor("cell-1-1")
        node("cell-1-1").performClick()
        node("cell-2-1").performTouchInput { longClick() }
        waitFor("range-strip")
        compose.onNode(hasTestTag("range-sum") and hasText("12", substring = true), useUnmergedTree = true).assertExists()
        compose.onNode(hasTestTag("range-average") and hasText("6", substring = true), useUnmergedTree = true).assertExists()
        node("range-clear").performClick()
        compose.waitUntil(15_000) { field("range.csv", 0, "B2").text.isEmpty() && field("range.csv", 0, "B3").text.isEmpty() }
        assertEquals("A", field("range.csv", 0, "A2").text)
        node("undo").performClick()
        compose.waitUntil(15_000) { field("range.csv", 0, "B2").text == "7" && field("range.csv", 0, "B3").text == "5" }
        // A column header selects the whole column.
        node("column-1").performClick()
        compose.onNode(hasTestTag("range-sum") and hasText("12", substring = true), useUnmergedTree = true).assertExists()
    }

    /** Home: a new file is created at once in the app's folder; its ⋮ menu renames, copies and deletes it on disk. */
    @Test
    fun homeRenamesCopiesAndDeletesFiles() {
        val stem = "Plan" + System.currentTimeMillis() % 100000
        activity.viewModel.createFile(stem, "csv", "a,b\n1,2".toByteArray())
        waitFor("file-title")
        node("back").performClick()
        waitFor("recent-more-$stem.csv")
        val root = activity.viewModel.filesRoot
        assertTrue(File(root, "$stem.csv").exists())
        node("recent-more-$stem.csv").performClick()
        node("file-rename").performClick()
        node("name-field").performTextReplacement("${stem}x")
        node("name-confirm").performClick()
        waitFor("recent-more-${stem}x.csv")
        assertTrue(File(root, "${stem}x.csv").exists())
        assertFalse(File(root, "$stem.csv").exists())
        node("recent-more-${stem}x.csv").performClick()
        node("file-copy").performClick()
        val copy = "${stem}x " + target.getString(R.string.copy_suffix) + ".csv"
        waitFor("recent-more-$copy")
        assertEquals("a,b\n1,2", File(root, copy).readText())
        // After removal, rows move up and a notice can overlap the next row.
        // Wait for the menu and confirmation, then check both the list and disk.
        fun deleteFromHome(name: String) {
            val menu = "recent-more-$name"
            waitForNoticeGone()
            waitFor(menu)
            // The copied row can still be moving. Invoke the visible button by
            // its semantics instead of injecting a tap at a stale screen position.
            node(menu).assertIsDisplayed().performSemanticsAction(SemanticsActions.OnClick)
            waitFor("file-menu")
            waitFor("file-delete")
            node("file-delete").performClick()
            waitFor("file-delete-confirm")
            node("file-delete-confirm").performClick()
            compose.waitUntil(10_000) {
                !exists("file-delete-confirm") && !exists(menu) && !File(root, name).exists()
            }
        }
        deleteFromHome(copy)
        assertTrue(File(root, "${stem}x.csv").exists())
        deleteFromHome("${stem}x.csv")
    }

    /** Home (mobile v3): a long press starts selecting; the tinted bar counts, the bottom action bar deletes them all. */
    @Test
    fun homeSelectsSeveralFilesAndDeletesThem() {
        val stem = "Many" + System.currentTimeMillis() % 100000
        for (n in 1..2) {
            activity.viewModel.createFile("$stem-$n", "csv", "x\n$n".toByteArray())
            waitFor("file-title")
            node("back").performClick()
            waitFor("recent-more-$stem-$n.csv")
        }
        val root = activity.viewModel.filesRoot
        node("recent-$stem-1.csv").performTouchInput { longClick() }
        waitFor("selection-count")
        node("recent-$stem-2.csv").performClick()
        compose.onNode(hasTestTag("selection-count") and hasText(target.getString(R.string.selected_count, 2)), useUnmergedTree = true).assertExists()
        assertFalse(exists("new-file-fab"))
        node("selection-delete").performClick()
        node("file-delete-confirm").performClick()
        compose.waitUntil(10_000) { !File(root, "$stem-1.csv").exists() && !File(root, "$stem-2.csv").exists() }
        compose.waitUntil(10_000) { !exists("selection-count") }
        waitFor("new-file-fab")
    }

    /** Settings is a full screen from the drawer; the theme chips switch the theme at once. */
    @Test
    fun settingsScreenSwitchesTheTheme() {
        val before = activity.viewModel.themeMode
        if (exists("home-menu")) node("home-menu").performClick()
        compose.waitForIdle()
        node("settings").performScrollTo().performClick()
        waitFor("settings-screen")
        node("theme-dark").performClick()
        compose.waitUntil(5_000) { activity.viewModel.themeMode == "dark" }
        node("theme-dark").assertIsSelected()
        node("theme-$before").performClick()
        compose.waitUntil(5_000) { activity.viewModel.themeMode == before }
        node("settings-done").performClick()
        compose.waitUntil(5_000) { !exists("settings-screen") }
    }

    /** Markdown on a phone (mobile v3 MdRead/MdCheck/MdToc/MdSource): a task ticks as one step with Undo in the toast,
     *  Contents jumps to a heading, and the Text view's key strip writes Markdown marks. */
    @Test
    fun markdownPhoneTicksTasksJumpsAndWritesMarks() {
        val md = "# Shift\n\n- [ ] Check the scanner\n- [x] Print the notes\n\n## Labels\n\nText.\n"
        runBlocking { activity.viewModel.openBytes("tasks.md", null, md.toByteArray()) }
        waitFor("formatted-view")
        org.junit.Assume.assumeTrue("phone layout", exists("md-preview"))
        fun source() = (current("tasks.md").content as FileContent.Markup).source
        // Reading: the boxes tick (one source edit) and the toast's Undo puts it back.
        waitFor("task-1")
        val original = source()
        node("task-1").performClick()
        compose.waitUntil(10_000) { source().contains("- [x] Check the scanner") }
        // The engine reads the saved source's tasks back (markupTasksOf): both ticked now.
        assertEquals(listOf(true, true), cc.off42.mobile.markupTasksOf(source()).map { it.checked })
        waitFor("task-toast")
        // The toast hides itself after a delay that runs on the test's virtual clock, which the idle waits advance
        // as fast as they can: hold the clock so Undo is tapped while the toast is still there.
        compose.mainClock.autoAdvance = false
        try {
            compose.onNode(hasText(target.getString(R.string.editor_undo)) and hasAnyAncestor(hasTestTag("task-toast")), useUnmergedTree = true).performClick()
            compose.mainClock.advanceTimeByFrame()
        } finally { compose.mainClock.autoAdvance = true }
        compose.waitUntil(10_000) { source() == original }
        node("task-2").performClick()
        compose.waitUntil(10_000) { source().contains("- [ ] Print the notes") }
        // Contents: the headings; a tap closes the sheet.
        node("md-toc").performClick()
        waitFor("md-toc-sheet")
        compose.onNode(hasTestTag("toc-0") and hasText("Shift", substring = true)).assertExists()
        compose.onNode(hasTestTag("toc-3") and hasText("Labels")).performClick()
        compose.waitUntil(5_000) { !exists("md-toc-sheet") }
        // Text view: reading is read-only; Edit shows the Markdown keys; Heading and Bold write the source.
        node("md-text").performClick()
        waitFor("code-editor")
        assertFalse(exists("markdown-keys"))
        textEdit()
        waitFor("markdown-keys")
        val before = source()
        node("code-editor").performTextInputSelection(androidx.compose.ui.text.TextRange(2, 7))
        node("md-bold").performClick()
        node("edit-done").performClick()
        compose.waitUntil(10_000) { source().startsWith("# **Shift**\n") }
        textEdit()
        node("undo").performClick()
        compose.waitUntil(10_000) { source() == before }
    }

    /** Text files on a phone (mobile v3 TxtEncoding): line endings rewrite the file as one step; another encoding reads it again. */
    @Test
    fun textEncodingSheetChangesLineEndingsAndRereads() {
        runBlocking { activity.viewModel.openBytes("crlf.txt", null, "caf\u00e9\r\nb\r\n".toByteArray(Charsets.ISO_8859_1)) }
        waitFor("code-editor")
        org.junit.Assume.assumeTrue("phone layout", exists("edit-start"))
        node("share").performClick()
        waitFor("text-encoding")
        node("text-encoding").performClick()
        waitFor("encoding-sheet")
        node("encoding-iso-8859-1").performScrollTo().performClick()
        node("ending-lf").performScrollTo().performClick()
        node("encoding-sheet-primary").performClick()
        compose.waitUntil(10_000) {
            val c = current("crlf.txt").content as FileContent.Text
            c.text == "caf\u00e9\nb\n" && c.settings.lineEnding.equals("lf", true) && c.settings.encoding.equals("iso-8859-1", true)
        }
        assertEquals("caf\u00e9\nb\n", String(current("crlf.txt").bytes, Charsets.ISO_8859_1))
        compose.onNode(hasTestTag("file-title-sub") and hasText("LF", substring = true), useUnmergedTree = true).assertExists()
        // Undo restores the CRLF bytes.
        activity.runOnUiThread { activity.viewModel.undoRedo(current("crlf.txt").id, true) }
        compose.waitUntil(10_000) { String(current("crlf.txt").bytes, Charsets.ISO_8859_1) == "caf\u00e9\r\nb\r\n" }
    }

    /** Re-decoding (mobile v3 TxtEncoding) through the engine: a KOI8-R file read in KOI8-R, then saved in UTF-8. */
    @Test
    fun textEncodingSheetRereadsKoi8R() {
        val words = "Привет, мир\nСтрока два\n"
        runBlocking { activity.viewModel.openBytes("koi8.txt", null, cc.off42.mobile.textEncode(words, "koi8-r", false, "lf")) }
        waitFor("code-editor")
        org.junit.Assume.assumeTrue("phone layout", exists("edit-start"))
        node("share").performClick()
        waitFor("text-encoding")
        node("text-encoding").performClick()
        waitFor("encoding-sheet")
        node("encoding-koi8-r").performScrollTo().performClick()
        node("encoding-sheet-primary").performClick()
        compose.waitUntil(10_000) {
            val c = current("koi8.txt").content as FileContent.Text
            c.text == words && c.settings.encoding.equals("koi8-r", true)
        }
        // The bytes are unchanged (only read again); the status names KOI8-R.
        org.junit.Assert.assertArrayEquals(cc.off42.mobile.textEncode(words, "koi8-r", false, "lf"), current("koi8.txt").bytes)
        compose.onNode(hasTestTag("file-title-sub") and hasText("KOI8-R", substring = true), useUnmergedTree = true).assertExists()
        // Save in UTF-8: the file is written anew.
        node("share").performClick()
        waitFor("text-encoding")
        node("text-encoding").performClick()
        waitFor("encoding-sheet")
        node("encoding-utf8").performScrollTo().performClick()
        node("encoding-sheet-primary").performClick()
        compose.waitUntil(10_000) { String(current("koi8.txt").bytes, Charsets.UTF_8) == words }
    }

    /** DOC42 on a phone (mobile v3 DocFind): Replace all rewrites every match as one Undo step. */
    @Test
    fun docFindReplacesEveryMatch() {
        open("sample.docx")
        waitFor("doc-preview")
        org.junit.Assume.assumeTrue("phone layout", phoneWord())
        node("doc-search").performClick()
        waitFor("doc-search-field")
        node("doc-search-field").performTextReplacement("ship")
        compose.waitUntil(10_000) {
            compose.onAllNodes(hasTestTag("doc-search-count") and hasText(target.getString(R.string.match_of, 1, 1)), useUnmergedTree = true)
                .fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
        }
        // Aa: the lower-case query no longer matches "Ship".
        node("doc-match-case").performClick()
        compose.waitUntil(10_000) { !compose.onAllNodes(hasTestTag("doc-search-count") and hasText(target.getString(R.string.match_of, 1, 1)), useUnmergedTree = true)
            .fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty() }
        node("doc-match-case").performClick()
        node("doc-replace-field").performTextReplacement("Launch")
        node("doc-replace-all").performClick()
        compose.waitUntil(15_000) { documentHtml(current("sample.docx").bytes, "docx").contains("Launch the web version") }
        activity.runOnUiThread { activity.viewModel.undoRedo(current("sample.docx").id, true) }
        compose.waitUntil(15_000) { documentHtml(current("sample.docx").bytes, "docx").contains("Ship the web version") }
    }

    /** Owner decisions 2026-12-09: Save As starts in the last used folder, named on the folder row. */
    @Test
    fun saveAsRemembersTheLastFolder() {
        target.getSharedPreferences("settings", android.content.Context.MODE_PRIVATE).edit().remove("last-save").commit()
        open("sample.md")
        waitFor("formatted-view")
        openSaveAs()
        compose.onNode(hasAnyAncestor(hasTestTag("save-folder")) and hasText(target.getString(R.string.folder_on_save)), useUnmergedTree = true).assertExists()
        node("save-folder-close".let { if (exists(it)) it else "save-formats-close" }).performClick()
        val first = stubSaveDialog("first.md")
        saveAs("md")
        awaitWritten(first)
        val uri = FileProvider.getUriForFile(target, "${target.packageName}.files", first)
        openSaveAs()
        waitFor("save-folder")
        compose.onNode(hasAnyAncestor(hasTestTag("save-folder")) and hasText(target.getString(R.string.folder_on_save)), useUnmergedTree = true).assertDoesNotExist()
        val second = stubSaveDialog("second.md")
        node("save-md").performScrollTo().performClick()
        node("save-confirm").performClick()
        awaitWritten(second)
        androidx.test.espresso.intent.Intents.intended(androidx.test.espresso.intent.matcher.IntentMatchers.hasExtra(
            android.provider.DocumentsContract.EXTRA_INITIAL_URI, uri))
    }

    /** Owner decision 2026-12-09: folder views and search list ZIP archives (no type chip); a tap opens them in another app. */
    @Test
    fun folderViewListsZipArchivesAndOpensThemElsewhere() {
        val name = "bundle" + System.currentTimeMillis() % 100000 + ".zip"
        val zip = File(activity.viewModel.filesRoot.apply { mkdirs() }, name)
        java.util.zip.ZipOutputStream(zip.outputStream()).use { it.putNextEntry(java.util.zip.ZipEntry("a.txt")); it.write("a".toByteArray()); it.closeEntry() }
        try {
            if (exists("home-menu")) node("home-menu").performClick()
            compose.waitForIdle()
            node("drawer-device").performClick()
            waitFor("recent-$name")
            intending(hasAction(Intent.ACTION_VIEW)).respondWith(Instrumentation.ActivityResult(Activity.RESULT_OK, null))
            node("recent-$name").performClick()
            androidx.test.espresso.intent.Intents.intended(hasAction(Intent.ACTION_VIEW))
            // Not a type chip: a chosen type hides it.
            assertFalse(exists("filter-zip"))
            assertTrue(activity.viewModel.state.value.files.none { it.name == name })
        } finally { zip.delete() }
    }

    /** Home search (mobile v3 FilesSearch): name matches and text matches under two headings. */
    @Test
    fun homeSearchGroupsNameAndTextMatches() {
        val stem = "engineers" + System.currentTimeMillis() % 100000
        val notes = "notes" + System.currentTimeMillis() % 100000
        activity.viewModel.createFile(notes, "md", "# Notes\n\nHire two engineers soon.\n".toByteArray())
        waitFor("file-title")
        node("back").performClick()
        waitFor("recent-more-$notes.md")
        activity.viewModel.createFile(stem, "md", "# Plan\n".toByteArray())
        waitFor("file-title")
        node("back").performClick()
        waitFor("browser-search")
        node("browser-search").performTextReplacement("engineers")
        waitFor("search-group-name")
        waitFor("search-group-text")
        compose.onNode(hasTestTag("search-snippet") and hasText("engineers", substring = true), useUnmergedTree = true).assertExists()
        File(activity.viewModel.filesRoot, "$stem.md").delete()
        File(activity.viewModel.filesRoot, "$notes.md").delete()
    }

    /** PDF42 on a phone (mobile v3 PdfRead/PdfPages): reading first with the page pill; Pages lists every page to jump to. */
    @Test
    fun pdfPhoneReadsFirstAndJumpsFromThePagesSheet() {
        open("sample.pdf")
        waitFor("pdf-pages")
        org.junit.Assume.assumeTrue("phone layout", exists("edit-start"))
        assertFalse(exists("pdf-tools"))
        compose.onNode(hasTestTag("pdf-page-pill") and hasText("1 / ", substring = true), useUnmergedTree = true).assertExists()
        // Search is enabled now that the engine has pdfSearch (pdfSearchFillsTheFormAndEditsPages covers its hits).
        node("pdf-search").assertIsEnabled()
        node("pdf-pages-button").performClick()
        waitFor("pdf-pages-sheet")
        waitFor("pdf-thumb-0")
        node("pdf-thumb-0").performClick()
        compose.waitUntil(5_000) { !exists("pdf-pages-sheet") }
        // Edit shows the tools under Done; Done returns to reading.
        node("edit-start").performClick()
        waitFor("pdf-tools")
        node("edit-done").performClick()
        compose.waitUntil(5_000) { !exists("pdf-tools") && exists("edit-start") }
    }

    /** The text of the zip entries of [bytes] whose names match [name] (an XLSX part). */
    private fun zipEntries(bytes: ByteArray): List<Pair<String, String>> =
        java.util.zip.ZipInputStream(bytes.inputStream()).use { zip -> generateSequence { zip.nextEntry }.map { it.name to String(zip.readBytes()) }.toList() }

    private fun zipText(bytes: ByteArray, name: Regex): String {
        val out = StringBuilder()
        java.util.zip.ZipInputStream(bytes.inputStream()).use { zip ->
            generateSequence { zip.nextEntry }.forEach { e -> if (name.matches(e.name)) out.append(String(zip.readBytes())) }
        }
        return out.toString()
    }

    /** XLS42 on a phone (mobile v3 XlsRow, sort, XlsFilter, freeze, XlsChart, XlsSheetMenu): every tool writes the workbook. */
    @Test
    fun xlsPhoneToolsWriteTheWorkbook() {
        val xlsx = cc.off42.mobile.spreadsheetConvert("Item,Qty\nb,2\na,1\nc,3\n".toByteArray(), "csv", "xlsx")
        runBlocking { activity.viewModel.openBytes("tools.xlsx", null, xlsx) }
        waitFor("cell-1-1")
        org.junit.Assume.assumeTrue("phone layout", exists("xls-tools"))
        fun a(row: Int) = field("tools.xlsx", 0, "A$row").text
        fun sheetXml() = zipText(current("tools.xlsx").bytes, Regex("xl/worksheets/sheet1\\.xml"))
        // Insert a row above B2; Undo removes it.
        node("cell-1-1").performClick()
        node("xls-insert").performClick()
        node("insert-row-above").performClick()
        compose.waitUntil(15_000) { a(2).isEmpty() && a(3) == "b" }
        node("undo").performClick()
        compose.waitUntil(15_000) { a(2) == "b" }
        // Sort Z to A by column B (Qty), the first row a header.
        node("cell-1-1").performClick()
        node("xls-sort").performClick()
        node("sort-descending").performClick()
        compose.waitUntil(15_000) { a(1) == "Item" && a(2) == "c" && a(3) == "b" && a(4) == "a" }
        // Freeze above and left of B2.
        node("xls-freeze").performClick()
        node("freeze-here").performClick()
        compose.waitUntil(15_000) { Regex("<pane[^>]*xSplit=\"1\"[^>]*ySplit=\"1\"|<pane[^>]*ySplit=\"1\"[^>]*xSplit=\"1\"").containsMatchIn(sheetXml()) }
        // Filter: rows whose column A contains "a".
        node("cell-0-0").performClick()
        node("xls-filter").performClick()
        node("filter-text").performTextReplacement("a")
        node("xls-filter-sheet-primary").performClick()
        compose.waitUntil(15_000) { sheetXml().contains("autoFilter") }
        node("xls-filter").performClick()
        node("filter-clear").performClick()
        compose.waitUntil(15_000) { !sheetXml().contains("autoFilter") }
        // A chart of the data.
        node("xls-chart").performClick()
        node("chart-line").performClick()
        node("xls-chart-sheet-primary").performClick()
        compose.waitUntil(15_000) { zipText(current("tools.xlsx").bytes, Regex("xl/charts/chart\\d+\\.xml")).contains("lineChart") }
        // Sheet menu: Duplicate a sheet with its chart: the copy has its own chart, reading the copy's cells.
        node("sheet-tab-0").performTouchInput { longClick() }
        node("sheet-duplicate").performClick()
        compose.waitUntil(15_000) { (current("tools.xlsx").content as FileContent.Spreadsheet).workbook.sheets.size == 2 }
        waitFor("sheet-tab-1")
        val copy = (current("tools.xlsx").content as FileContent.Spreadsheet).workbook.sheets[1].name
        val charts = zipEntries(current("tools.xlsx").bytes).filter { Regex("xl/charts/chart\\d+\\.xml").matches(it.first) }.map { it.second }
        assertEquals(2, charts.size)
        assertTrue(charts.all { it.contains("lineChart") })
        assertTrue(charts.any { it.contains("'$copy'!") || it.contains("$copy!") })
    }

    /** XLS42 on a phone (mobile v3 XlsFormula, XlsCsv): function chips while typing a formula; CSV shows the XLSX banner. */
    @Test
    fun xlsPhoneFormulaChipsAndCsvBanner() {
        runBlocking { activity.viewModel.openBytes("f.csv", null, "n\n2\n3\n".toByteArray()) }
        waitFor("cell-1-0")
        org.junit.Assume.assumeTrue("phone layout", exists("xls-tools"))
        waitFor("csv-banner")
        node("cell-3-0").performClick()
        node("cell-3-0").performClick()
        node("formula-bar").performTextReplacement("=")
        waitFor("formula-functions")
        node("formula-fn-SUM").performClick()
        compose.onNode(hasTestTag("formula-bar") and hasText("=SUM("), useUnmergedTree = true).assertExists()
        node("formula-bar").performTextReplacement("=SUM(A2:A3)")
        node("formula-bar").performImeAction()
        compose.waitUntil(15_000) { field("f.csv", 0, "A4").text == "=SUM(A2:A3)" || field("f.csv", 0, "A4").text == "5" }
    }

    /** PPT42 on a phone (mobile v3 PptOverview, PptShow, PptPresenter): Play steps through the shown slides; Presenter view has the notes. */
    @Test
    fun pptPhonePlaysTheShowAndPresenterView() {
        open("sample.pptx")
        waitFor("slide-0")
        org.junit.Assume.assumeTrue("phone layout", exists("ppt-play"))
        val outline = presentationOutline(fixture("sample.pptx"), "pptx")
        val shown = outline.indices.filter { !outline[it].hidden }
        // Selecting a slide in the grid shows it large with its caption.
        node("slide-1").performClick()
        compose.onNode(hasTestTag("ppt-caption") and hasText(target.getString(R.string.slide_of, 2, outline.size), substring = true)).assertExists()
        node("ppt-play").performClick()
        waitFor("ppt-show")
        compose.onNode(hasTestTag("ppt-show-count") and hasText("${shown.indexOf(1) + 1} / ${shown.size}")).assertExists()
        // Next through the end: every shown slide in order, hidden ones skipped, then the end screen.
        for (step in shown.indexOf(1) + 1 until shown.size) {
            node("ppt-show-next").performClick()
            waitFor("ppt-show-slide-${shown[step]}")
        }
        node("ppt-show-next").performClick()
        waitFor("ppt-show-end")
        node("ppt-show-close").performClick()
        compose.waitUntil(5_000) { !exists("ppt-show") }
        // Presenter view: the current slide, and its notes when it has any.
        node("slide-0").performClick()
        node("share").performClick() // the More menu (PhoneMenu)
        node("ppt-presenter").performClick()
        waitFor("ppt-presenter-view")
        waitFor("ppt-show-slide-${shown.first()}")
        if (outline[shown.first()].notes.isNotBlank()) compose.onNode(hasTestTag("ppt-notes") and hasText(outline[shown.first()].notes)).assertExists()
        node("ppt-show-next").performClick()
        if (shown.size > 1) waitFor("ppt-show-slide-${shown[1]}")
        node("ppt-show-close").performClick()
        compose.waitUntil(5_000) { !exists("ppt-presenter-view") }
    }

    /** LBL42 on a phone (mobile v3 LblData): Data lists each label line as a row of text, code and copies. */
    @Test
    fun labelDataSheetListsTheLabels() {
        section("LABELS")
        node("new-labels").performClick()
        waitFor("sheet-status")
        inspectorDone()
        org.junit.Assume.assumeTrue("phone layout", exists("label-data"))
        node("label-data").performClick()
        waitFor("label-row-0")
        compose.onNode(hasAnyAncestor(hasTestTag("label-row-0")) and hasText("Box 1"), useUnmergedTree = true).assertExists()
        compose.onNode(hasAnyAncestor(hasTestTag("label-row-0")) and hasText("BOX-1"), useUnmergedTree = true).assertExists()
        compose.onNode(hasAnyAncestor(hasTestTag("label-row-0")) and hasText("3"), useUnmergedTree = true).assertExists()
        compose.onNode(hasAnyAncestor(hasTestTag("label-row-2")) and hasText("Shelf A"), useUnmergedTree = true).assertExists()
        // Edit labels opens the sheet's settings with the lines.
        node("label-data-edit").performClick()
        waitFor("label-lines")
    }

    /**
     * The one width switch follows live resizing (mobile v3 TabHome, TabDoc): an expanded-width window keeps the home
     * drawer open beside the files and opens files in the wide frame; back at phone width the drawer is behind the
     * menu button and the same file is the phone screen.
     */
    @Test
    fun widthSwitchFollowsLiveResizing() {
        compactWindow()
        waitFor("file-list")
        assertTrue(exists("home-menu"))
        try {
            shell("wm size 2560x1600")
            compose.waitUntil(20_000) { exists("home-drawer") && !exists("home-menu") }
            open("sample.pptx")
            // The wide frame: the slide sidebar and the inspector panel; no phone Play button.
            compose.waitUntil(20_000) { exists("slide-sidebar") }
            assertFalse(exists("ppt-play"))
            // The tablet frame's single bar: tools as icons, the inspector panel and Play (mobile v3 TabPpt).
            waitFor("editor-toolbar"); waitFor("inspector-panel"); waitFor("tab-play")
        } finally { returnToCompact() }
        compose.waitUntil(20_000) { exists("ppt-play") }
        assertFalse(exists("slide-sidebar"))
    }

    /**
     * The tablet word processor (mobile v3 TabDoc): style, B I U, alignment and lists sit in the top bar, not above
     * the page; the inspector has Text / Paragraph / Document tabs with the phone Format sheet's controls.
     */
    @Test
    fun tabletWordFormatsFromTheBarAndTheInspectorTabs() {
        compactWindow()
        waitFor("file-list")
        try {
            shell("wm size 2560x1600")
            compose.waitUntil(20_000) { exists("home-drawer") }
            open("sample.docx")
            startTyping()
            waitFor("paragraph-0")
            node("paragraph-0").performClick()
            waitFor("page-field")
            // The format tools are in the bar (editor-toolbar), and no format row stands above the page.
            fun inBar(tag: String) = compose.onNode(hasTestTag(tag) and hasAnyAncestor(hasTestTag("editor-toolbar")), useUnmergedTree = true)
            waitFor("page-format-bar")
            inBar("page-format-bar").assertExists()
            assertEquals(1, compose.onAllNodes(hasTestTag("page-format-bar"), useUnmergedTree = true).fetchSemanticsNodes().size)
            val first = paragraphs("sample.docx").first().text
            node("page-field").performTextInputSelection(androidx.compose.ui.text.TextRange(1, 5))
            inBar("page-bold").performClick()
            compose.waitUntil(15_000) { paragraphs("sample.docx").first().runs.firstOrNull()?.let { it.bold && first.startsWith(it.text) } == true }
            inBar("page-align-center").performClick()
            compose.waitUntil(15_000) { paragraphs("sample.docx").first().align == "center" }
            inBar("page-bullets").performClick()
            compose.waitUntil(15_000) { paragraphs("sample.docx").first().style == "bullet_list" }
            inBar("page-style").performClick()
            node("page-style-heading2").performClick()
            compose.waitUntil(15_000) { paragraphs("sample.docx").first().style == "heading2" }

            // The inspector: Text (the Format sheet's Text tab), Paragraph, Document.
            openInspector()
            fun inPanel(tag: String) = compose.onNode(hasTestTag(tag) and hasAnyAncestor(hasTestTag("inspector-panel")), useUnmergedTree = true)
            inPanel("inspector-tab-paragraph").performClick()
            inPanel("page-align-right").performScrollTo().performClick()
            compose.waitUntil(15_000) { paragraphs("sample.docx").first().align == "right" }
            inPanel("sheet-numbered").performScrollTo().performClick()
            compose.waitUntil(15_000) { paragraphs("sample.docx").first().style == "numbered_list" }
            // The tabs scroll with the panel: bring them back into view before each tap.
            inPanel("inspector-tab-text").performScrollTo().performClick()
            inPanel("page-font").assertExists()
            inPanel("inspector-tab-document").performScrollTo().performClick()
            compose.onNode(hasText(target.getString(R.string.save_format)) and hasAnyAncestor(hasTestTag("inspector-panel"))).assertExists()
            // Each tool is one Undo step of the same history.
            node("undo").performClick()
            compose.waitUntil(15_000) { paragraphs("sample.docx").first().style == "heading2" }
            assertEquals("right", paragraphs("sample.docx").first().align)
        } finally { returnToCompact() }
        // Back on a phone the format bar leaves the top bar again.
        compose.waitUntil(20_000) { !exists("editor-toolbar") }
    }

    /** The tablet spreadsheet inspector (mobile v3 TabXls): Number / Cell / Sheet tabs in kit components write the cell. */
    @Test
    fun tabletCellInspectorTabsWriteTheCellFormat() {
        waitFor("file-list")
        try {
            shell("wm size 2560x1600")
            compose.waitUntil(20_000) { exists("home-drawer") }
            open("sample.xlsx")
            fun format() = current("sample.xlsx").let { cc.off42.mobile.spreadsheetCellFormat(it.bytes, it.extension, 0u, "A1") }
            openInspector()
            waitFor("cell-tab-number")
            node("cell-tab-number").performClick()
            node("cell-number-percent").performScrollTo().performClick()
            compose.waitUntil(15_000) { format().numberFormat.endsWith("%") }
            node("cell-decimals-more").performScrollTo().performClick()
            compose.waitUntil(15_000) { format().decimals.toInt() >= 1 }
            // The Number tab holds no cell controls; the Cell tab holds style, alignment, fill and borders.
            assertFalse(exists("cell-fill-FFF2CC"))
            node("cell-tab-cell").performScrollTo().performClick()
            assertFalse(exists("cell-thousands"))
            node("cell-italic").performScrollTo().performClick()
            compose.waitUntil(15_000) { format().italic }
            node("cell-fill-FFF2CC").performScrollTo().performClick()
            compose.waitUntil(15_000) { format().fill.equals("#FFF2CC", ignoreCase = true) }
            node("cell-border-bottom").performScrollTo().performClick()
            compose.waitUntil(15_000) { format().borderBottom && !format().borderTop }
            node("cell-tab-sheet").performScrollTo().performClick()
            val sheetName = current("sample.xlsx").let { cc.off42.mobile.spreadsheetOpen(it.bytes, it.extension, 10u, 10u).sheets[0].name }
            compose.onNode(hasText(sheetName) and hasAnyAncestor(hasTestTag("inspector-panel"))).assertExists()
            assertFalse(exists("cell-italic"))
            node("undo").performClick()
            compose.waitUntil(15_000) { !format().borderBottom }
            assertTrue(format().italic)
        } finally { shell("wm size reset") }
    }

    /** Send (mobile v3 ShareOut): Send as PDF makes the PDF as Save As does and hands it to the system share sheet. */
    @Test
    fun sendSheetConvertsAndHandsTheCopyToTheShareSheet() {
        open("sample.docx")
        node("share").performClick()
        node("share-file").performClick()
        waitFor("send-sheet")
        node("send-pdf").performClick()
        compose.onNode(hasTestTag("send-name") and hasText("sample.pdf")).assertExists()
        val sent = java.util.concurrent.atomic.AtomicReference<Pair<String?, ByteArray>>()
        // Intents are recorded for every test (setUp); the chooser is answered here.
        run {
            intending(hasAction(Intent.ACTION_CHOOSER)).respondWithFunction { chooser ->
                val inner = androidx.core.content.IntentCompat.getParcelableExtra(chooser, Intent.EXTRA_INTENT, Intent::class.java)!!
                val uri = androidx.core.content.IntentCompat.getParcelableExtra(inner, Intent.EXTRA_STREAM, Uri::class.java)!!
                sent.set(inner.type to target.contentResolver.openInputStream(uri)!!.use { it.readBytes() })
                Instrumentation.ActivityResult(Activity.RESULT_OK, null)
            }
            node("send-confirm").performClick()
            compose.waitUntil(30_000) { sent.get() != null }
        }
        val (type, bytes) = requireNotNull(sent.get())
        assertEquals("application/pdf", type)
        assertTrue(cc.off42.mobile.pdfInfo(bytes).pages >= 1u)
        compose.waitUntil(10_000) { !exists("send-sheet") }
    }

    /**
     * A deck with cropped pictures (srcRect) is drawn by the engine (2026-12-09): the slides are pictures, not the
     * text-card fallback, in the grid and in the show. Before the engine change it failed with "unsupported visual
     * content: srcRect" and the phone showed the slide text on white cards.
     */
    @Test
    fun croppedPictureDeckIsDrawnOnAPhone() {
        val bytes = instrumentation.context.assets.open("gallery/Studio workshop.pptx").use { it.readBytes() }
        val slides = presentationOutline(bytes, "pptx").size
        assertEquals(slides, android.graphics.pdf.PdfRenderer(android.os.ParcelFileDescriptor.open(
            File(target.cacheDir, "deck.pdf").apply { writeBytes(cc.off42.mobile.presentationPdf(bytes, "pptx", """{"hidden": true}""")) },
            android.os.ParcelFileDescriptor.MODE_READ_ONLY)).use { it.pageCount })
        runBlocking { activity.viewModel.openBytes("Studio workshop.pptx", null, bytes) }
        waitFor("slide-0")
        org.junit.Assume.assumeTrue("phone layout", exists("ppt-play"))
        val label = target.getString(R.string.slide_number, 1)
        compose.waitUntil(30_000) {
            compose.onAllNodes(hasAnyAncestor(hasTestTag("ppt-current")) and hasContentDescription(label), useUnmergedTree = true)
                .fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
        }
        assertFalse(exists("slide-card-0"))
        node("ppt-play").performClick()
        waitFor("ppt-show-slide-0")
        assertFalse(exists("slide-card-0"))
        node("ppt-show-close").performClick()
    }

    /**
     * LBL42 on a phone (mobile v3 LblEdit): one label filled from a data row; the stepper changes the row, the text
     * field's context bar edits that row (written into the sheet's lines, one Undo step), and Barcode sets the code type.
     */
    @Test
    fun labelEditFillsFieldsFromTheDataRow() {
        section("LABELS")
        node("new-labels").performClick()
        waitFor("sheet-status")
        inspectorDone()
        org.junit.Assume.assumeTrue("phone layout", exists("label-view-toggle"))
        node("label-view-toggle").performClick()
        waitFor("label-card")
        compose.onNode(hasTestTag("label-row-current") and hasText(target.getString(R.string.label_row, 1, "Box 1"))).assertExists()
        node("label-row-next").performClick()
        compose.onNode(hasTestTag("label-row-current") and hasText(target.getString(R.string.label_row, 2, "Box 2"))).assertExists()
        node("label-field-text").performClick()
        waitFor("context-bar")
        node("label-field-edit").performClick()
        node("label-field-value").performTextReplacement("Crate 2")
        node("label-field-done").performClick()
        compose.waitUntil(30_000) { activity.viewModel.labelSheet?.input?.lines == "Box 1 | BOX-1 | 3\nCrate 2 | BOX-2\nShelf A" }
        compose.onNode(hasTestTag("label-row-current") and hasText(target.getString(R.string.label_row, 2, "Crate 2"))).assertExists()
        node("label-tool-code").performClick()
        node("label-code-code128").performClick()
        compose.waitUntil(30_000) { activity.viewModel.labelSheet?.input?.code == "code128" }
        node("undo").performClick()
        compose.waitUntil(30_000) { activity.viewModel.labelSheet?.input?.code == "qr" }
    }

    /**
     * The live width switch keeps the open document and what was typed (mobile v3 TabDoc, TabSplit): typing on a phone
     * and widening the window at once keeps the text and the file; a half-tablet pane (TabSplit, < 840 dp) is the
     * phone screen again with the same file and its Undo.
     */
    @Test
    fun widthSwitchKeepsTheOpenDocumentAndItsEdits() {
        compactWindow()
        open("sample.docx")
        startTyping()
        waitFor("paragraph-1")
        val first = paragraphs("sample.docx").first().text
        node("paragraph-0").performClick()
        waitFor("page-field")
        // A centred tap can put the caret inside the text at a different density.
        // The editable field includes a start marker before the first character.
        node("page-field").performTextInputSelection(androidx.compose.ui.text.TextRange(first.length + 1))
        node("page-field").performTextInput(" kept")
        try {
            // At once, before the pause that applies typing: the switch must not lose it.
            shell("wm size 2560x1600")
            compose.waitUntil(20_000) { exists("editor-toolbar") && exists("inspector") }
            compose.onNode(hasTestTag("file-title") and hasText("sample.docx")).assertExists()
            compose.waitUntil(15_000) { paragraphs("sample.docx").first().text == "$first kept" }
            assertEquals(1, activity.viewModel.state.value.files.size)
            // Half of a tablet (split screen): a compact pane shows the phone screen with the same file.
            shell("wm size 720x1440")
            compose.waitUntil(20_000) { exists("edit-start") || exists("edit-done") }
            assertFalse(exists("editor-toolbar"))
            compose.onNode(hasTestTag("file-title") and hasText("sample.docx")).assertExists()
            assertEquals("$first kept", paragraphs("sample.docx").first().text)
        } finally { returnToCompact() }
        compose.waitUntil(20_000) { exists("edit-start") || exists("edit-done") }
        node("undo").assertIsEnabled()
    }

    // ------------------------------------------------------------------ engine features (2026-12-09, later)

    /** Answers the next ACTION_OPEN_DOCUMENT with [bytes] written to the app's cache under [name]. */
    private fun stubOpenDialog(name: String, bytes: ByteArray) {
        val file = File(File(target.cacheDir, "shared").apply { mkdirs() }, name).apply { writeBytes(bytes) }
        val uri: Uri = FileProvider.getUriForFile(target, "${target.packageName}.files", file)
        intending(hasAction(Intent.ACTION_OPEN_DOCUMENT))
            .respondWith(Instrumentation.ActivityResult(Activity.RESULT_OK, Intent().setData(uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)))
    }

    /** The sent copy: Send is answered at the system share sheet and its stream returned. */
    private fun captureShare(send: () -> Unit): ByteArray {
        var sent: ByteArray? = null
        intending(hasAction(Intent.ACTION_CHOOSER)).respondWithFunction { chooser ->
            val inner = androidx.core.content.IntentCompat.getParcelableExtra(chooser, Intent.EXTRA_INTENT, Intent::class.java)!!
            val uri = androidx.core.content.IntentCompat.getParcelableExtra(inner, Intent.EXTRA_STREAM, Uri::class.java)!!
            sent = target.contentResolver.openInputStream(uri)!!.use { it.readBytes() }
            Instrumentation.ActivityResult(Activity.RESULT_OK, null)
        }
        send()
        compose.waitUntil(30_000) { sent != null }
        return sent!!
    }

    /** PDF (mobile v3 PdfSearch, PdfFill, PdfPages): hits are highlighted; the form is filled; pages move, go and come in. */
    @Test
    fun pdfSearchFillsTheFormAndEditsPages() {
        compactWindow()
        open("report-form.pdf")
        fun bytes() = current("report-form.pdf").bytes
        // Find: both pages show the title; the count steps and the hits are drawn over the page.
        node("pdf-search").performClick()
        node("pdf-search-field").performTextInput("quarterly")
        compose.waitUntil(15_000) { compose.onAllNodes(hasTestTag("pdf-search-count") and hasText("1 of 2"), useUnmergedTree = true)
            .fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty() }
        waitFor("pdf-hits-0")
        node("pdf-search-next").performClick()
        compose.onNode(hasTestTag("pdf-search-count") and hasText("2 of 2"), useUnmergedTree = true).assertExists()
        node("search-close").performClick()
        compose.waitUntil(10_000) { !exists("pdf-hits-0") }

        // Fill in form: the text field is written and stays a live field.
        compose.onNode(hasText(target.getString(R.string.pdf_fill))).performClick()
        waitFor("pdf-form-sheet")
        compose.waitUntil(15_000) { exists("pdf-field-0") }
        node("pdf-field-0").performTextReplacement("Ola Nordmann")
        node("pdf-form-apply").performClick()
        compose.waitUntil(15_000) { cc.off42.mobile.pdfFormFields(bytes()).single().value == "Ola Nordmann" }
        node("undo").performClick()
        compose.waitUntil(15_000) { cc.off42.mobile.pdfFormFields(bytes()).single().value == "Anna Smith" }
        node("redo").performClick()
        compose.waitUntil(15_000) { cc.off42.mobile.pdfFormFields(bytes()).single().value == "Ola Nordmann" }

        // Pages: page 1 (with the field) moves after page 2, then is removed; Undo brings it back.
        node("pdf-pages-button").performClick()
        waitFor("pdf-pages-sheet")
        node("pdf-pages-select").performClick()
        node("pdf-thumb-0").performClick()
        node("pdf-pages-later").performClick()
        compose.waitUntil(15_000) { cc.off42.mobile.pdfFormFields(bytes()).single().page == 1u }
        // The selection follows the moved page.
        node("pdf-pages-delete").performClick()
        compose.waitUntil(15_000) { cc.off42.mobile.pdfInfo(bytes()).pages == 1u }
        assertTrue(cc.off42.mobile.pdfFormFields(bytes()).isEmpty())
        // Insert another PDF at the end (nothing selected).
        stubOpenDialog("insert.pdf", fixture("sample.pdf"))
        node("pdf-pages-insert").performClick()
        compose.waitUntil(15_000) { cc.off42.mobile.pdfInfo(bytes()).pages == 2u }
        node("pdf-pages-sheet-close").performClick()
        compose.waitUntil(10_000) { !exists("pdf-pages-sheet") }
        node("undo").performClick()
        node("undo").performClick()
        compose.waitUntil(15_000) { cc.off42.mobile.pdfInfo(bytes()).pages == 2u && cc.off42.mobile.pdfFormFields(bytes()).single().page == 1u }
    }

    /** Save As PDF options and Send (mobile v3 PdfSaveAs, ShareOut): a protected copy; a copy without hidden data. */
    @Test
    fun pdfSaveAsProtectsAndSendRemovesHiddenData() {
        open("report-form.pdf")
        val original = current("report-form.pdf").bytes
        assertTrue(String(original, Charsets.ISO_8859_1).contains("OFF42 test"))
        openSaveAs()
        node("save-pdf-clean-switch").performScrollTo().performClick()
        node("save-pdf-protect-switch").performScrollTo().performClick()
        // A Cyrillic password is refused before saving (the engine takes printable ASCII).
        node("save-pdf-password").performScrollTo().performTextInput("пароль")
        node("save-confirm").performClick()
        assertTrue(exists("save-formats"))
        node("save-pdf-password").performTextReplacement("s3cret!")
        val destination = stubSaveDialog("protected.pdf")
        node("save-confirm").performClick()
        val saved = awaitWritten(destination)
        assertTrue(cc.off42.mobile.pdfInfo(saved).encrypted)
        // The open file is the original, unchanged.
        assertTrue(current("report-form.pdf").bytes.contentEquals(original))

        node("share").performClick()
        node("share-file").performClick()
        waitFor("send-sheet")
        node("send-strip-switch").performScrollTo().performClick()
        val sent = captureShare { node("send-confirm").performClick() }
        val text = String(sent, Charsets.ISO_8859_1)
        assertFalse(text.contains("OFF42 test"))
        assertFalse(text.contains("EmbeddedFiles"))
        assertEquals(2u, cc.off42.mobile.pdfInfo(sent).pages)
    }


    private fun pngOf(width: Int, height: Int, paint: (android.graphics.Canvas) -> Unit): ByteArray {
        val bitmap = android.graphics.Bitmap.createBitmap(width, height, android.graphics.Bitmap.Config.ARGB_8888)
        paint(android.graphics.Canvas(bitmap))
        return java.io.ByteArrayOutputStream().also { bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
    }

    private fun bitmapOf(bytes: ByteArray) = android.graphics.BitmapFactory.decodeByteArray(bytes, 0, bytes.size)!!

    /** IMG42 edit tabs (mobile v3 ImgCrop, ImgAdjust, ImgMarkup): each Apply writes real pixels as one Undo step. */
    @Test
    fun imageEditTabsWriteCropSizeFilterLightAndMarkup() {
        compactWindow()
        val png = pngOf(200, 100) { c ->
            c.drawColor(android.graphics.Color.RED)
            c.drawRect(100f, 0f, 200f, 100f, android.graphics.Paint().apply { color = android.graphics.Color.BLUE })
        }
        runBlocking { activity.viewModel.openBytes("photo.png", null, png) }
        waitFor("edit-start")
        fun picture() = bitmapOf(current("photo.png").bytes)
        node("edit-start").performClick()
        // Crop 1:1: the centred square keeps red on the left and blue on the right.
        node("image-aspect-1").performClick()
        node("image-apply").performClick()
        compose.waitUntil(15_000) { picture().width == 100 }
        picture().let { assertEquals(100, it.height); assertEquals(android.graphics.Color.RED, it.getPixel(10, 50)); assertEquals(android.graphics.Color.BLUE, it.getPixel(90, 50)) }
        node("undo").performClick()
        compose.waitUntil(15_000) { picture().width == 200 }
        // Size: half.
        node("image-tab-size").performClick()
        node("image-size-50").performClick()
        node("image-apply").performClick()
        compose.waitUntil(15_000) { picture().width == 100 && picture().height == 50 }
        // Filters: greyscale.
        node("image-tab-filters").performClick()
        node("image-filter-gray").performClick()
        node("image-apply").performClick()
        compose.waitUntil(15_000) { picture().getPixel(10, 10).let { android.graphics.Color.red(it) == android.graphics.Color.green(it) && android.graphics.Color.green(it) == android.graphics.Color.blue(it) } }
        val grey = android.graphics.Color.red(picture().getPixel(10, 10))
        // Light & colour: brightness up.
        node("image-tab-adjust").performClick()
        node("image-adjust-brightness").performClick()
        node("image-adjust-slider").performSemanticsAction(androidx.compose.ui.semantics.SemanticsActions.SetProgress) { it(60f) }
        node("image-apply").performClick()
        compose.waitUntil(15_000) { android.graphics.Color.red(picture().getPixel(10, 10)) > grey + 20 }
        // Markup: a white box drawn across the middle.
        node("image-tab-markup").performClick()
        node("image-markup-box").performClick()
        node("image-colour-FFFFFF").performClick()
        node("image-overlay").performTouchInput { swipe(center - Offset(150f, 60f), center + Offset(150f, 60f), 400) }
        node("image-apply").performClick()
        compose.waitUntil(15_000) {
            val b = picture()
            (0 until b.width).any { x -> (0 until b.height).any { y -> b.getPixel(x, y) == android.graphics.Color.WHITE } }
        }
        // One step each: Undo removes only the box.
        node("undo").performClick()
        compose.waitUntil(15_000) { picture().let { b -> (0 until b.width).none { x -> (0 until b.height).any { y -> b.getPixel(x, y) == android.graphics.Color.WHITE } } } }
        assertEquals(100, picture().width)
    }

    /** IMG42 Info (mobile v3 ImgInfo): the camera's date and place are shown; Remove location drops only the GPS data. */
    @Test
    fun imageInfoShowsCameraDataAndRemovesTheLocation() {
        compactWindow()
        val jpeg = java.io.File(target.cacheDir, "gps.jpg").apply {
            val bitmap = android.graphics.Bitmap.createBitmap(64, 48, android.graphics.Bitmap.Config.ARGB_8888).apply { eraseColor(android.graphics.Color.GREEN) }
            outputStream().use { bitmap.compress(android.graphics.Bitmap.CompressFormat.JPEG, 90, it) }
            android.media.ExifInterface(path).apply {
                setAttribute(android.media.ExifInterface.TAG_MAKE, "Off42Cam")
                setAttribute(android.media.ExifInterface.TAG_DATETIME_ORIGINAL, "2026:12:01 10:20:30")
                setAttribute(android.media.ExifInterface.TAG_GPS_LATITUDE, "59/1,54/1,45828/1000")
                setAttribute(android.media.ExifInterface.TAG_GPS_LATITUDE_REF, "N")
                setAttribute(android.media.ExifInterface.TAG_GPS_LONGITUDE, "10/1,44/1,45924/1000")
                setAttribute(android.media.ExifInterface.TAG_GPS_LONGITUDE_REF, "E")
                saveAttributes()
            }
        }.readBytes()
        runBlocking { activity.viewModel.openBytes("gps.jpg", null, jpeg) }
        waitFor("image-info")
        node("image-info").performClick()
        waitFor("image-info-location")
        compose.onNode(hasText("59.91273, 10.74609")).assertExists()
        compose.onNode(hasText("2026-12-01 10:20:30")).assertExists()
        node("image-remove-location").performScrollTo().performClick()
        compose.waitUntil(15_000) { cc.off42.mobile.imageMetadata(current("gps.jpg").bytes).latitude == null }
        waitFor("image-info-no-location")
        val after = cc.off42.mobile.imageMetadata(current("gps.jpg").bytes)
        assertEquals("Off42Cam", after.cameraMake)
        assertEquals(64u, after.width)
    }


    private fun deckState(name: String) = current(name).let { f ->
        cc.off42.mobile.PresentationSession.open(f.bytes, f.extension).use { org.json.JSONObject(it.state()) }
    }

    /** Slide 1 as the engine draws it from the current bytes (the slide PDF is deterministic). */
    private fun slidePicture(name: String): ByteArray = current(name).let { f ->
        cc.off42.mobile.PresentationSession.open(f.bytes, f.extension).use { it.slidePdf(0u) }
    }

    private fun deckObjects(name: String, slide: Int): List<org.json.JSONObject> = current(name).let { f ->
        cc.off42.mobile.PresentationSession.open(f.bytes, f.extension).use { s ->
            val array = org.json.JSONObject(s.slide(slide.toUInt(), """{"objects":true}""")).getJSONArray("objects")
            (0 until array.length()).map { array.getJSONObject(it) }
        }
    }

    /** PPT42 edit tools (mobile v3 PptEdit, PptLayout, PptStyle): slide commands, inserts, layout, theme, text and geometry. */
    @Test
    fun pptToolsEditSlidesObjectsLayoutAndTheme() {
        compactWindow()
        open("sample.pptx")
        val name = "sample.pptx"
        val slides = deckState(name).getJSONArray("slides").length()
        node("edit-start").performClick()
        waitFor("ppt-tools")
        // Duplicate slide 1, then hide the copy (slide 2).
        node("ppt-slide").performClick()
        node("ppt-slide-duplicate").performClick()
        compose.waitUntil(15_000) { deckState(name).getJSONArray("slides").length() == slides + 1 }
        node("ppt-slide").performClick()
        compose.waitUntil(10_000) { exists("ppt-slide-hide") }
        node("ppt-slide-hide").performClick()
        compose.waitUntil(15_000) { deckState(name).getJSONArray("slides").getJSONObject(1).optBoolean("hidden") }
        // Move the hidden copy before slide 1.
        node("ppt-slide").performClick()
        node("ppt-slide-earlier").performClick()
        compose.waitUntil(15_000) { deckState(name).getJSONArray("slides").getJSONObject(0).optBoolean("hidden") }
        val before = deckObjects(name, 0).size
        // Insert a rectangle and a chart on the current slide (now slide 1).
        node("ppt-shapes").performClick()
        node("ppt-insert-rectangle").performClick()
        compose.waitUntil(15_000) { deckObjects(name, 0).size == before + 1 }
        node("ppt-shapes").performClick()
        val chart = cc.off42.mobile.presentationChartTypes().first()
        node("ppt-chart-" + chart.lowercase().replace(' ', '-')).performScrollTo().performClick()
        compose.waitUntil(15_000) { deckObjects(name, 0).any { it.optBoolean("chart") } }
        // A picture from the device.
        stubOpenDialog("dot.png", pngOf(40, 20) { it.drawColor(android.graphics.Color.MAGENTA) })
        node("ppt-picture").performClick()
        compose.waitUntil(15_000) { deckObjects(name, 0).any { it.getString("kind") == "Picture" } }
        // Style: the theme, then the rectangle moved right and its text bold.
        node("ppt-style").performClick()
        waitFor("ppt-style-sheet")
        val theme = cc.off42.mobile.PresentationSession.blank("").use { org.json.JSONObject(it.state()) }.getJSONArray("themes").getJSONObject(1).getString("name")
        // A built-in theme is not a named part of a PPTX: its colours and fonts are written to the slides, so the saved
        // slide draws differently.
        val drawn = slidePicture(name)
        node("ppt-theme-$theme").performScrollTo().performClick()
        compose.waitUntil(15_000) { !slidePicture(name).contentEquals(drawn) }
        val rect = deckObjects(name, 0).indexOfFirst { it.getString("kind") == "Rectangle" }
        val x = deckObjects(name, 0)[rect].getDouble("x")
        compose.waitUntil(10_000) { exists("ppt-object-$rect") }
        node("ppt-object-$rect").performScrollTo().performClick()
        node("ppt-obj-x-more").performScrollTo().performClick()
        compose.waitUntil(15_000) { deckObjects(name, 0).first { it.getString("kind") == "Rectangle" }.getDouble("x") > x }
        // Bold on a text box of the slide.
        val textBox = deckObjects(name, 0).indexOfFirst { it.optBoolean("canEditText") && it.optString("text").isNotBlank() }
        val textId = deckObjects(name, 0)[textBox].getLong("id")
        val wasBold = deckObjects(name, 0)[textBox].getJSONObject("style").getBoolean("bold")
        node("ppt-object-$textBox").performScrollTo().performClick()
        node("ppt-obj-bold").performScrollTo().performClick()
        compose.waitUntil(15_000) { deckObjects(name, 0).first { it.getLong("id") == textId }.getJSONObject("style").getBoolean("bold") != wasBold }
        node("ppt-style-sheet-close").performClick()
        compose.waitUntil(10_000) { !exists("ppt-style-sheet") }
        // Layout: Blank on the current slide keeps the other objects.
        node("ppt-layout").performClick()
        node("ppt-layout-title-only").performClick()
        compose.waitUntil(15_000) { deckObjects(name, 0).any { it.optBoolean("chart") }  }
        // Undo steps back one change at a time.
        node("undo").performClick()
        node("undo").performClick()
        compose.waitUntil(15_000) { deckObjects(name, 0).first { it.getLong("id") == textId }.getJSONObject("style").getBoolean("bold") == wasBold }
        // Saved through PPTX: reopening the bytes shows the hidden slide and the chart.
        val reopened = cc.off42.mobile.presentationOutline(current(name).bytes, "pptx")
        assertEquals(slides + 1, reopened.size)
        assertTrue(reopened[0].hidden)
    }


    private fun docSnapshot(name: String): DocSnapshot = current(name).let { file ->
        cc.off42.mobile.EditSession.open(file.bytes, file.extension).use { parseDocSnapshot(it.snapshot("")) }
    }

    /**
     * DOC42 engine features (mobile v3 DocFormat, DocInsert, DocTable, DocComments, DocRead): superscript, line and
     * paragraph spacing, checklists, a page break, a link, a comment, a table cell; Comments while reading (reply,
     * resolve) and the printed page count. Each is checked in the saved DOCX.
     */
    @Test
    fun wordFormatsLinksCommentsChecklistsAndTableCells() {
        compactWindow()
        open("sample.docx")
        val name = "sample.docx"
        startTyping()
        waitFor("paragraph-1")
        node("paragraph-1").performClick()
        waitFor("page-field")
        val text = paragraphs(name)[1].text
        // Superscript over the first word.
        node("page-field").performTextInputSelection(androidx.compose.ui.text.TextRange(1, 4))
        formatControl("page-superscript")
        compose.waitUntil(15_000) { docSnapshot(name).blocks.filter { it.isParagraph }[1].runs.first().position == "superscript" }
        // Paragraph: line spacing 1.5, 12 pt after, a checklist item, ticked.
        formatControl("page-line-1.5", paragraph = true)
        compose.waitUntil(15_000) { paragraphs(name)[1].lineSpacing == 1.5 }
        node("page-after-12").performScrollTo().performClick()
        compose.waitUntil(15_000) { paragraphs(name)[1].spaceAfter == 12.0 }
        node("sheet-checklist").performScrollTo().performClick()
        compose.waitUntil(15_000) { paragraphs(name)[1].checked == false }
        waitFor("sheet-checked")
        node("sheet-checked").performScrollTo().performClick()
        compose.waitUntil(15_000) { paragraphs(name)[1].checked == true }
        closeFormatSheet()
        // A link and a comment on a word of the first paragraph.
        node("paragraph-0").performClick()
        compose.waitUntil(10_000) { exists("page-field") }
        node("page-field").performTextInputSelection(androidx.compose.ui.text.TextRange(1, 5))
        node("page-insert").performClick()
        waitFor("insert-sheet")
        node("insert-link-url").performScrollTo().performTextReplacement("https://off42.example/report")
        closeSoftKeyboard()
        compose.waitForIdle()
        compose.waitUntil(5_000) { runCatching { node("insert-link").assertIsEnabled() }.isSuccess }
        node("insert-link").performScrollTo().performClick()
        compose.waitUntil(15_000) { paragraphs(name)[0].runs.any { it.link == "https://off42.example/report" } }
        node("page-field").performTextInputSelection(androidx.compose.ui.text.TextRange(1, 5))
        node("page-insert").performClick()
        waitFor("insert-sheet")
        node("insert-comment-text").performScrollTo().performTextInput("Check this figure")
        closeSoftKeyboard()
        compose.waitForIdle()
        compose.waitUntil(5_000) { runCatching { node("insert-comment").assertIsEnabled() }.isSuccess }
        node("insert-comment").performScrollTo().performClick()
        compose.waitUntil(15_000) { docSnapshot(name).comments.any { it.text == "Check this figure" } }
        // A page break inside the second paragraph's text: the rest starts a new page.
        val count = paragraphs(name).size
        node("page-field").performTextInputSelection(androidx.compose.ui.text.TextRange(5))
        node("page-insert").performClick()
        waitFor("insert-sheet")
        node("insert-page-break").performScrollTo().performClick()
        compose.waitUntil(15_000) { paragraphs(name).size == count + 1 && paragraphs(name)[1].pageBreakBefore && !paragraphs(name)[0].pageBreakBefore }
        // A table, then its first cell typed in its sheet.
        node("page-insert").performClick()
        waitFor("insert-sheet")
        node("insert-table").performScrollTo().performClick()
        compose.waitUntil(15_000) { docSnapshot(name).blocks.any { it.kind == "table" } }
        val table = docSnapshot(name).blocks.indexOfFirst { it.kind == "table" }
        node("page-typing").performScrollToIndex(table)
        waitFor("table-$table-cell-0-0")
        node("table-$table-cell-0-0").performClick()
        waitFor("cell-edit-sheet")
        node("cell-edit-field").performTextReplacement("Q4")
        closeSoftKeyboard()
        compose.waitForIdle()
        node("cell-edit-apply").performClick()
        compose.waitUntil(15_000) { docSnapshot(name).blocks.first { it.kind == "table" }.tableText[0][0] == "Q4" }
        // Reading: the page count and Comments (reply and resolve).
        closeSoftKeyboard()
        node("edit-done").performClick()
        waitFor("doc-page-count")
        val pages = cc.off42.mobile.EditSession.open(current(name).bytes, "docx").use { it.pageCount().toInt() }
        compose.onNode(hasTestTag("doc-page-count") and hasText(target.getString(R.string.pdf_pages_count, pages)), useUnmergedTree = true).assertExists()
        node("doc-comments").performClick()
        waitFor("comment-0")
        node("comment-0-reply-field").performScrollTo().performTextInput("Updated")
        closeSoftKeyboard()
        compose.waitForIdle()
        node("comment-0-reply").performScrollTo().performClick()
        compose.waitUntil(15_000) { docSnapshot(name).comments.any { it.text == "Updated" && it.replyTo != null } }
        node("comment-0-resolve").performScrollTo().performClick()
        compose.waitUntil(15_000) { docSnapshot(name).comments.first { it.replyTo == null }.resolved }
        // Saved as DOCX: the resolved state is in the package (w15:done in word/commentsExtended*.xml).
        val docx = current(name).bytes
        val extended = java.util.zip.ZipInputStream(docx.inputStream()).use { zip ->
            generateSequence { zip.nextEntry }.firstOrNull { it.name.startsWith("word/commentsExtended") }?.let { zip.readBytes().decodeToString() }
        }
        assertTrue(extended.orEmpty().take(400), extended.orEmpty().contains("w15:done=\"1\""))
        assertTrue(text.isNotEmpty())
    }


    /**
     * LBL42 engine features (mobile v3 LblData, LblEdit, LblPrint): a CSV imported by the engine with its columns
     * chosen (the template's fields and first label shown), the EAN-13 check digit completed and a wrong one refused
     * in the Codes tool,
     * and a ZPL roll printer file with darkness and cut.
     */
    @Test
    fun labelImportCheckDigitAndRollPrinterFile() {
        section("LABELS")
        node("new-labels").performClick()
        waitFor("sheet-status")
        inspectorDone()
        org.junit.Assume.assumeTrue("phone layout", exists("label-data"))
        // Import: name and SKU columns from a CSV.
        stubOpenDialog("items.csv", "Name,SKU,Shelf\nTea,4006381333931,A\nCoffee,4006381333948,B\n".toByteArray())
        node("label-data").performClick()
        node("label-data-import").performScrollTo().performClick()
        waitFor("label-import-sheet")
        compose.onNode(hasTestTag("label-import-size") and hasText("3 × 2")).assertExists()
        waitFor("label-import-used")
        compose.onNode(hasTestTag("label-import-used") and hasText(target.getString(R.string.label_import_used, "Name, SKU"))).assertExists()
        waitFor("label-import-preview")
        node("label-import-apply").performClick()
        compose.waitUntil(30_000) { activity.viewModel.labelSheet?.input?.lines == "Tea | 4006381333931\nCoffee | 4006381333948" }
        compose.waitUntil(30_000) { activity.viewModel.labelSheet?.count == 2L }
        // Codes tool, EAN-13: twelve digits get their check digit; a wrong check digit is refused with the reason.
        node("labels-codes").performClick()
        waitFor("code-type")
        node("code-type").performClick()
        compose.onNodeWithText("EAN-13").performClick()
        node("code-value").performTextReplacement("400638133393")
        closeSoftKeyboard()
        waitFor("label-code-complete")
        node("label-code-complete").performSemanticsAction(SemanticsActions.OnClick)
        compose.waitUntil(10_000) { exists("label-code-check") && !exists("label-code-complete") }
        compose.onNode(hasTestTag("code-value") and hasText("4006381333931")).assertExists()
        node("code-value").performTextReplacement("4006381333932")
        closeSoftKeyboard()
        waitFor("label-code-error")
        node("tool-done").performClick()
        compose.waitUntil(10_000) { !exists("tool-done") }
        waitForNoticeGone()
        // Roll printer: a ZPL profile with darkness and cut writes one label per row.
        val zpl = cc.off42.mobile.labelPrinters().first { it.language.equals("zpl", true) && it.cutter && it.darknessMax > 0u }
        val half = zpl.darknessMax.toInt() / 2
        waitFor("sheet-status")
        node("share").performClick()
        node("label-roll").performClick()
        waitFor("label-roll-sheet")
        node("label-printer-${zpl.id}").performScrollTo().performClick()
        node("label-darkness-more").performScrollTo().performClick()
        compose.onNode(hasTestTag("label-darkness") and hasText("${half + 1} / ${zpl.darknessMax}")).assertExists()
        node("label-cut").performScrollTo().performClick()
        val saved = stubSaveDialog("labels.zpl")
        node("label-roll-save").performClick()
        val text = String(awaitWritten(saved))
        assertTrue(text, text.contains("~SD%02d".format(half + 1)))
        assertTrue(text, text.contains("^MMC"))
        assertEquals(2, Regex("\\^XA").findAll(text).count())
        // ZPL labels are raster graphics: the two rows draw two different labels.
        val graphics = text.split("^XA").drop(1).map { it.substringAfter("^GFA").substringBefore("^FS") }
        assertEquals(2, graphics.distinct().size)
    }


    /** Page [index] of [pdf] drawn at [pxPerMm] on white. */
    private fun pdfPageBitmap(pdf: ByteArray, index: Int, pxPerMm: Double): android.graphics.Bitmap {
        val file = File(target.cacheDir, "page-${System.nanoTime()}.pdf").apply { writeBytes(pdf) }
        try {
            android.graphics.pdf.PdfRenderer(android.os.ParcelFileDescriptor.open(file, android.os.ParcelFileDescriptor.MODE_READ_ONLY)).use { renderer ->
                renderer.openPage(index).use { page ->
                    val w = (page.width / 72.0 * 25.4 * pxPerMm).toInt()
                    val h = (page.height / 72.0 * 25.4 * pxPerMm).toInt()
                    val bitmap = android.graphics.Bitmap.createBitmap(w, h, android.graphics.Bitmap.Config.ARGB_8888)
                    bitmap.eraseColor(android.graphics.Color.WHITE)
                    page.render(bitmap, null, null, android.graphics.pdf.PdfRenderer.Page.RENDER_MODE_FOR_PRINT)
                    return bitmap
                }
            }
        } finally { file.delete() }
    }

    /** Every EAN-13 value read from horizontal scanlines of [bitmap] (bars, digit patterns and check digit verified). */
    private fun readEan13(bitmap: android.graphics.Bitmap): Set<String> {
        val l = listOf("0001101", "0011001", "0010011", "0111101", "0100011", "0110001", "0101111", "0111011", "0110111", "0001011")
        val g = l.map { code -> code.map { if (it == '0') '1' else '0' }.joinToString("").reversed() }
        val r = l.map { code -> code.map { if (it == '0') '1' else '0' }.joinToString("") }
        val parity = listOf("LLLLLL", "LLGLGG", "LLGGLG", "LLGGGL", "LGLLGG", "LGGLLG", "LGGGLL", "LGLGLG", "LGLGGL", "LGGLGL")
        val found = HashSet<String>()
        val row = IntArray(bitmap.width)
        for (y in 0 until bitmap.height step 3) {
            bitmap.getPixels(row, 0, bitmap.width, 0, y, bitmap.width, 1)
            // Runs of dark and light pixels.
            val runs = ArrayList<Pair<Boolean, Int>>()
            for (px in row) {
                val dark = (android.graphics.Color.red(px) + android.graphics.Color.green(px) + android.graphics.Color.blue(px)) < 384
                if (runs.isNotEmpty() && runs.last().first == dark) runs[runs.size - 1] = dark to runs.last().second + 1 else runs += dark to 1
            }
            for (start in runs.indices) {
                if (!runs[start].first || start + 59 > runs.size) continue
                val part = runs.subList(start, start + 59)
                val module = part.sumOf { it.second } / 95.0
                if (module < 1.5) continue
                val bits = StringBuilder()
                var ok = true
                for ((dark, width) in part) {
                    val n = Math.round(width / module).toInt()
                    if (n !in 1..4) { ok = false; break }
                    repeat(n) { bits.append(if (dark) '1' else '0') }
                }
                if (!ok || bits.length != 95 || !bits.startsWith("101") || bits.substring(45, 50) != "01010" || !bits.endsWith("101")) continue
                val left = (0 until 6).map { bits.substring(3 + 7 * it, 10 + 7 * it) }
                val right = (0 until 6).map { bits.substring(50 + 7 * it, 57 + 7 * it) }
                val leftDigits = left.map { code -> l.indexOf(code).takeIf { it >= 0 }?.let { it to 'L' } ?: g.indexOf(code).takeIf { it >= 0 }?.let { it to 'G' } }
                val rightDigits = right.map { r.indexOf(it) }
                if (leftDigits.any { it == null } || rightDigits.any { it < 0 }) continue
                val first = parity.indexOf(leftDigits.joinToString("") { it!!.second.toString() })
                if (first < 0) continue
                val digits = listOf(first) + leftDigits.map { it!!.first } + rightDigits
                val sum = digits.dropLast(1).withIndex().sumOf { (i, d) -> if (i % 2 == 0) d else 3 * d }
                if ((10 - sum % 10) % 10 == digits.last()) found += digits.joinToString("")
            }
        }
        return found
    }

    /**
     * LBL42 label code types EAN-13/UPC-A: the code field spans the label (the engine needs at least 29.3 mm for an
     * EAN-13 with its quiet zones), so a 70 x 37 mm label prints each row's EAN-13, read back with the right digits;
     * a label narrower than the code's minimum gets the engine's reason.
     */
    @Test
    fun labelSheetPrintsEan13OnA70x37Label() {
        section("LABELS")
        node("new-labels").performClick()
        waitFor("sheet-status")
        waitFor("stock-picker")
        node("stock-picker").performScrollTo().performClick()
        compose.onNodeWithText(target.getString(R.string.labels_custom)).performClick()
        node("label-lines").performScrollTo().performTextReplacement("Tea | 4006381333931\nCoffee | 5901234123457")
        closeSoftKeyboard()
        compose.waitUntil(30_000) { activity.viewModel.labelSheet?.input?.let { it.stock == "custom" && it.lines.startsWith("Tea") } == true }
        inspectorDone()
        org.junit.Assume.assumeTrue("phone layout", exists("label-view-toggle"))
        node("label-view-toggle").performClick()
        node("label-tool-code").performClick()
        node("label-code-ean13").performScrollTo().performClick()
        compose.waitUntil(30_000) { activity.viewModel.labelSheet?.input?.code == "ean13" }
        val sheet = activity.viewModel.labelSheet!!
        assertEquals(70.0, sheet.input.width, 0.0)
        assertEquals(37.0, sheet.input.height, 0.0)
        assertEquals(2L, sheet.count)
        assertEquals(setOf("4006381333931", "5901234123457"), readEan13(pdfPageBitmap(sheet.bytes, 0, 12.0)))
        // UPC-A is offered too and drawn the same way (a UPC-A reads as an EAN-13 with a leading 0).
        node("label-tool-code").performClick()
        node("label-code-upca").performScrollTo().performClick()
        node("label-view-toggle").performClick()
        waitFor("inspector")
        node("inspector").performClick()
        node("label-lines").performScrollTo().performTextReplacement("Tea | 036000291452")
        closeSoftKeyboard()
        compose.waitUntil(30_000) { activity.viewModel.labelSheet?.input?.let { it.code == "upca" && it.lines == "Tea | 036000291452" } == true }
        assertEquals(setOf("0036000291452"), readEan13(pdfPageBitmap(activity.viewModel.labelSheet!!.bytes, 0, 12.0)))
        // A 20 mm wide label cannot hold an EAN-13: the engine says how wide the code must be.
        val narrow = activity.viewModel.labelSheet!!.input.copy(width = 20.0, code = "ean13", lines = "Tea | 4006381333931")
        val reason = runCatching { cc.off42.office.ui.labelTemplateSheetPdf(emptyList(), narrow) }.exceptionOrNull()?.message.orEmpty()
        assertTrue(reason, reason.contains("29.3"))
    }


    // ------------------------------------------------------------------ image provenance (2026-12-09)

    /** A small JPEG drawn here, with [segments] (marker to body) inserted after SOI. */
    private fun jpegWith(vararg segments: Pair<Int, ByteArray>): ByteArray {
        val plain = java.io.ByteArrayOutputStream().also { out ->
            android.graphics.Bitmap.createBitmap(24, 16, android.graphics.Bitmap.Config.ARGB_8888).apply { eraseColor(0xFF3366AA.toInt()) }
                .compress(android.graphics.Bitmap.CompressFormat.JPEG, 90, out)
        }.toByteArray()
        val out = java.io.ByteArrayOutputStream()
        out.write(plain, 0, 2)
        for ((marker, body) in segments) {
            out.write(0xFF); out.write(marker)
            val len = body.size + 2
            out.write(len shr 8); out.write(len and 0xFF)
            out.write(body)
        }
        out.write(plain, 2, plain.size - 2)
        return out.toByteArray()
    }

    /** A small PNG drawn here, with a tEXt chunk [keyword] = [text] before IEND. */
    private fun pngWithText(keyword: String, text: String): ByteArray {
        val plain = java.io.ByteArrayOutputStream().also { out ->
            android.graphics.Bitmap.createBitmap(24, 16, android.graphics.Bitmap.Config.ARGB_8888).apply { eraseColor(0xFF884422.toInt()) }
                .compress(android.graphics.Bitmap.CompressFormat.PNG, 100, out)
        }.toByteArray()
        val data = keyword.toByteArray(Charsets.ISO_8859_1) + byteArrayOf(0) + text.toByteArray(Charsets.ISO_8859_1)
        val chunk = java.io.ByteArrayOutputStream()
        val type = "tEXt".toByteArray()
        chunk.write(java.nio.ByteBuffer.allocate(4).putInt(data.size).array())
        chunk.write(type); chunk.write(data)
        val crc = java.util.zip.CRC32().apply { update(type); update(data) }.value
        chunk.write(java.nio.ByteBuffer.allocate(4).putInt(crc.toInt()).array())
        val iend = plain.size - 12
        return plain.copyOfRange(0, iend) + chunk.toByteArray() + plain.copyOfRange(iend, plain.size)
    }

    private fun badgeText(): String = compose.onNode(hasTestTag("provenance-badge-text"), useUnmergedTree = true)
        .fetchSemanticsNode().config[androidx.compose.ui.semantics.SemanticsProperties.Text].joinToString("") { it.text }

    private fun provValue(tag: String): String = compose.onNode(hasTestTag("$tag-value"), useUnmergedTree = true)
        .fetchSemanticsNode().config[androidx.compose.ui.semantics.SemanticsProperties.Text].joinToString("") { it.text }

    private fun openPicture(name: String, bytes: ByteArray) {
        runBlocking { activity.viewModel.openBytes(name, null, bytes) }
        compose.waitUntil(30_000) { compose.onAllNodes(hasTestTag("file-title") and hasText(name), useUnmergedTree = true).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty() }
    }

    private fun openProvenanceInfo() {
        node("provenance-badge").performClick()
        waitFor("image-info-sheet")
        waitFor("provenance-verdict")
    }

    private fun closeInfo() {
        node("image-info-sheet-close").performClick()
        compose.waitUntil(10_000) { !exists("image-info-sheet") }
    }

    /**
     * IMG42 provenance (owner request; BRIEF-provenance-ui): the viewer's badge and Info → Provenance for an
     * AI-generated C2PA file (signature verified), the same file changed after signing (does not match), an
     * IPTC-only AI declaration, a Stable Diffusion PNG (prompt, seed, Copy), a camera EXIF picture, and a picture
     * without metadata (no badge, "No provenance information"); Save As says converting drops it, and Save As JPEG of
     * a .jpg keeps the file (and its signature) as it is.
     */
    @Test
    fun imageProvenanceBadgeAndInfo() {
        val signed = fixture("provenance/c2pa-ai-es256.jpg")
        openPicture("lighthouse.jpg", signed)
        org.junit.Assume.assumeTrue("phone layout", exists("image-info"))
        // C2PA, AI-generated, signature verified.
        waitFor("provenance-badge")
        assertEquals("${target.getString(R.string.prov_ai_generated)} · Example Imaging AI", badgeText())
        waitFor("provenance-badge-verified")
        openProvenanceInfo()
        assertEquals(target.getString(R.string.prov_ai_generated), provValue("provenance-verdict"))
        assertEquals("Example Imaging AI 2.1 · ExampleDiffusion 3.0", provValue("provenance-generator"))
        assertEquals("Example Imaging AI", provValue("provenance-organisation"))
        assertEquals("Example Imaging AI Signer", provValue("provenance-signer"))
        compose.onNode(hasAnyAncestor(hasTestTag("provenance-signer")) and hasText(target.getString(R.string.prov_issuer, "OFF42 Test Root"), substring = true),
            useUnmergedTree = true).assertExists()
        assertEquals("2026-11-30T10:00:00Z", provValue("provenance-date"))
        assertEquals(target.getString(R.string.prov_act_created), provValue("provenance-actions"))
        assertEquals("Lighthouse at dusk", provValue("provenance-title"))
        assertEquals(target.getString(R.string.prov_signature_valid), provValue("provenance-signature"))
        assertFalse(exists("provenance-prompt-toggle"))
        node("provenance-all-toggle").performScrollTo().performClick()
        waitFor("provenance-group-C2PA")
        compose.onNode(hasAnyAncestor(hasTestTag("provenance-field-c2pa.algorithm")) and hasText("ES256"), useUnmergedTree = true).assertExists()
        node("provenance-footnote").performScrollTo().assertExists()
        closeInfo()
        // Save As: converting to PNG says the provenance is not kept; the same format says nothing.
        node("share").performClick()
        node("save-as").performClick()
        waitFor("save-formats")
        node("save-png").performScrollTo().performClick()
        waitFor("save-provenance-note")
        node("save-jpeg").performScrollTo().performClick()
        compose.waitUntil(5_000) { !exists("save-provenance-note") }
        // Save As JPEG writes the .jpg file's own bytes, so the credentials stay valid.
        val kept = runBlocking { activity.viewModel.convertedBytes(current("lighthouse.jpg"), "jpeg") }
        assertTrue(kept.contentEquals(signed))
        node("save-formats-close").performClick()
        compose.waitUntil(10_000) { !exists("save-formats") }
        // The same file with one bit changed in its pixels: changed after signing, the AI declaration kept.
        val tampered = signed.copyOf().also { it[it.size - 6] = (it[it.size - 6].toInt() xor 1).toByte() }
        openPicture("tampered.jpg", tampered)
        waitFor("provenance-badge")
        assertEquals("${target.getString(R.string.prov_changed_after_signing)} · ${target.getString(R.string.prov_ai_generated)} · Example Imaging AI", badgeText())
        assertFalse(exists("provenance-badge-verified"))
        openProvenanceInfo()
        assertEquals(target.getString(R.string.prov_signature_invalid), provValue("provenance-signature"))
        compose.onNode(hasAnyAncestor(hasTestTag("provenance-signature")) and hasText("content hash mismatch", substring = true), useUnmergedTree = true).assertExists()
        closeInfo()
        // IPTC only (unsigned XMP + IIM): AI-generated, credited organisation, no signature row.
        val xmp = "<?xpacket begin=\"\uFEFF\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">" +
            "<rdf:Description rdf:about=\"\" xmlns:Iptc4xmpExt=\"http://iptc.org/std/Iptc4xmpExt/2008-02-29/\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" " +
            "xmlns:photoshop=\"http://ns.adobe.com/photoshop/1.0/\" Iptc4xmpExt:DigitalSourceType=\"http://cv.iptc.org/newscodes/digitalsourcetype/trainedAlgorithmicMedia\" " +
            "xmp:CreatorTool=\"Example Image Model\" xmp:CreateDate=\"2026-10-02T08:00:00Z\" photoshop:Credit=\"Made with Example AI\"/></rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>"
        openPicture("iptc.jpg", jpegWith(0xE1 to ("http://ns.adobe.com/xap/1.0/\u0000".toByteArray() + xmp.toByteArray())))
        waitFor("provenance-badge")
        assertEquals("${target.getString(R.string.prov_ai_generated)} · Made with Example AI", badgeText())
        openProvenanceInfo()
        assertEquals("Example Image Model", provValue("provenance-generator"))
        assertEquals("2026-10-02T08:00:00Z", provValue("provenance-date"))
        assertFalse(exists("provenance-signature"))
        node("provenance-all-toggle").performScrollTo().performClick()
        waitFor("provenance-field-xmp.Iptc4xmpExt:DigitalSourceType")
        closeInfo()
        // Stable Diffusion WebUI parameters in a PNG: the prompt (collapsed), seed and sampler, and Copy.
        val prompt = "a lighthouse at dusk, oil painting"
        openPicture("sd.png", pngWithText("parameters", "$prompt\nNegative prompt: blurry, lowres\n" +
            "Steps: 30, Sampler: DPM++ 2M, Schedule type: Karras, CFG scale: 7, Seed: 1234567890, Size: 512x768, Model: v1-5-pruned-emaonly"))
        waitFor("provenance-badge")
        assertEquals("${target.getString(R.string.prov_ai_generated)} · Stable Diffusion WebUI", badgeText())
        openProvenanceInfo()
        assertFalse(exists("provenance-prompt"))
        node("provenance-prompt-toggle").performScrollTo().performClick()
        waitFor("provenance-prompt-text")
        compose.onNode(hasTestTag("provenance-prompt-text") and hasText(prompt), useUnmergedTree = true).assertExists()
        assertEquals("blurry, lowres", provValue("provenance-negative"))
        assertEquals("1234567890", provValue("provenance-seed"))
        assertEquals("DPM++ 2M (Karras)", provValue("provenance-sampler"))
        node("provenance-prompt-copy").performScrollTo().performClick()
        compose.waitForIdle()
        val copied = runBlocking(kotlinx.coroutines.Dispatchers.Main) {
            (target.getSystemService(android.content.Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager).primaryClip?.getItemAt(0)?.text?.toString()
        }
        assertEquals("$prompt\nNegative prompt: blurry, lowres", copied)
        closeInfo()
        // Camera EXIF (make, model, exposure): camera capture, neutral, no signature.
        val camera = File(target.cacheDir, "camera.jpg").apply { writeBytes(jpegWith()) }
        android.media.ExifInterface(camera.path).apply {
            setAttribute(android.media.ExifInterface.TAG_MAKE, "Canon")
            setAttribute(android.media.ExifInterface.TAG_MODEL, "Canon EOS R6")
            setAttribute(android.media.ExifInterface.TAG_DATETIME_ORIGINAL, "2026:05:01 09:30:00")
            setAttribute(android.media.ExifInterface.TAG_EXPOSURE_TIME, "0.004")
            setAttribute(android.media.ExifInterface.TAG_F_NUMBER, "2.8")
            saveAttributes()
        }
        openPicture("camera.jpg", camera.readBytes())
        waitFor("provenance-badge")
        assertEquals("${target.getString(R.string.prov_camera)} · Canon EOS R6", badgeText())
        openProvenanceInfo()
        assertEquals(target.getString(R.string.prov_camera), provValue("provenance-verdict"))
        assertFalse(exists("provenance-signature"))
        closeInfo()
        // No metadata: no badge; Info says there is no provenance information, with the footnote (never "not AI").
        openPicture("plain.png", pngWithText("Comment", "holiday"))
        node("image-info").performClick()
        waitFor("provenance-section")
        compose.waitUntil(10_000) { exists("provenance-none") }
        assertFalse(exists("provenance-badge"))
        node("provenance-footnote").performScrollTo().assertExists()
        closeInfo()
    }


    /** Tablet frame (wm size 2560x1600): the status bar carries the provenance badge; it opens the inspector's Provenance. */
    @Test
    fun tabletImageStatusBarShowsProvenance() {
        waitFor("file-list")
        try {
            shell("wm size 2560x1600")
            compose.waitUntil(20_000) { exists("home-drawer") }
            openPicture("lighthouse.jpg", fixture("provenance/c2pa-ai-edit-es256.jpg"))
            waitFor("editor-status-bar")
            compose.waitUntil(15_000) {
                compose.onAllNodes(hasTestTag("provenance-badge") and hasAnyAncestor(hasTestTag("editor-status-bar")), useUnmergedTree = true)
                    .fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
            }
            assertEquals("${target.getString(R.string.prov_ai_edited)} · Example Imaging AI", badgeText())
            node("provenance-badge").performClick()
            waitFor("provenance-section")
            assertEquals(target.getString(R.string.prov_ai_edited), provValue("provenance-verdict"))
            assertEquals("1", provValue("provenance-parents"))
            assertEquals("Harbour (edited)", provValue("provenance-title"))
            assertEquals("${target.getString(R.string.prov_act_opened)}, ${target.getString(R.string.prov_act_edited)}: Generative fill", provValue("provenance-actions"))
        } finally {
            shell("wm size reset")
        }
    }

}

// Keep the newer PDF content types out of the methods JUnit reflects on older devices.
private object PdfPageText {
    @android.annotation.SuppressLint("NewApi")
    fun read(page: android.graphics.pdf.PdfRenderer.Page, separator: String) =
        page.textContents.joinToString(separator) { it.text.orEmpty() }
}
