package cc.off42.office.comm

import android.Manifest
import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.net.Uri
import android.os.Build
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.printToLog
import androidx.core.content.FileProvider
import androidx.test.core.app.ActivityScenario
import androidx.test.espresso.intent.Intents
import androidx.test.espresso.intent.matcher.IntentMatchers.hasAction
import androidx.test.espresso.intent.matcher.IntentMatchers.hasData
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.rule.GrantPermissionRule
import cc.off42.mobile.MailAccount
import cc.off42.mobile.MailAuthKind
import cc.off42.mobile.MailSecurity
import cc.off42.office.BuildConfig
import cc.off42.office.MainActivity
import cc.off42.office.R
import cc.off42.office.comm.fakes.FakeImap
import cc.off42.office.comm.fakes.FakeSmtp
import cc.off42.office.comm.fakes.fakeMessage
import java.io.File
import org.hamcrest.Matchers.allOf
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The communication apps on a device, each against local fakes (IMAP/SMTP, the COM42 relay and call page): mail,
 * calendar, notes, contacts and calls/chats. Every test works in a fresh data folder.
 */
@RunWith(AndroidJUnit4::class)
class CommUiTest {
    @get:Rule val compose = createEmptyComposeRule()
    @get:Rule val notifications: GrantPermissionRule =
        if (Build.VERSION.SDK_INT >= 33 && BuildConfig.FLAVOR != "not42") GrantPermissionRule.grant(Manifest.permission.POST_NOTIFICATIONS)
        else GrantPermissionRule.grant()
    private val context get() = InstrumentationRegistry.getInstrumentation().targetContext
    private var scenario: ActivityScenario<MainActivity>? = null

    @Before fun freshData() {
        Comm.init(context)
        Comm.useRootForTests(File(context.cacheDir, "comm-tests/${System.nanoTime()}"))
        context.getSharedPreferences("not42", 0).edit().clear().apply()
        context.getSharedPreferences("eml42", 0).edit().putBoolean("check", false).apply()
    }

    @After fun close() { scenario?.close() }

    private fun has(app: CommApp) = app in commApps

    private fun launch(app: CommApp, intent: Intent? = null) {
        val start = intent ?: Intent(context, MainActivity::class.java).putExtra(CommGate.EXTRA_COMM, app.key)
        scenario = ActivityScenario.launch(start.setClass(context, MainActivity::class.java))
    }

    private fun string(id: Int, vararg args: Any) = context.getString(id, *args)

    private fun waitTag(tag: String, timeout: Long = 15_000) = try {
        compose.waitUntil(timeout) { compose.onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty() }
    } catch (e: Throwable) {
        // What was on screen instead (logcat tag CommUiTest), then the failure as it was.
        runCatching { compose.onAllNodes(androidx.compose.ui.test.isRoot()).printToLog("CommUiTest", maxDepth = Int.MAX_VALUE) }
        throw e
    }

    private fun waitText(text: String, timeout: Long = 15_000) = compose.waitUntil(timeout) {
        compose.onAllNodesWithText(text, substring = true, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
    }

    private fun waitGone(text: String, timeout: Long = 15_000) = compose.waitUntil(timeout) {
        compose.onAllNodesWithText(text, substring = true, useUnmergedTree = true).fetchSemanticsNodes().isEmpty()
    }

    /** Sheets, dialogs and messages at the bottom are gone: a tap then reaches the screen under them. */
    private fun noOverlays() {
        compose.waitUntil(20_000) {
            compose.onAllNodes(androidx.compose.ui.test.isRoot()).fetchSemanticsNodes().size == 1 &&
                compose.onAllNodesWithTag("comm-toast", useUnmergedTree = true).fetchSemanticsNodes().all { it.children.isEmpty() }
        }
        compose.waitForIdle()
    }

    private fun tag(tag: String): SemanticsNodeInteraction { waitTag(tag); return compose.onNodeWithTag(tag, useUnmergedTree = true) }

    private fun account(imap: FakeImap, smtp: FakeSmtp) = MailAccount("", "Me", "me@example.com", "custom", "127.0.0.1", imap.port.toUShort(),
        "127.0.0.1", smtp.port.toUShort(), "me@example.com", MailSecurity.PLAIN, MailSecurity.PLAIN, MailAuthKind.PASSWORD, "", emptyList())

    // MARK: EML42

    @Test fun mailAccountSetupThroughTheSheet() {
        assumeTrue(has(CommApp.MAIL))
        FakeImap().use { imap ->
            FakeSmtp().use { smtp ->
                imap.box("INBOX").add(fakeMessage("Ann <ann@example.com>", "me@example.com", "Hello from Ann", "First line"))
                launch(CommApp.MAIL)
                tag("mail-connect").performClick()
                tag("setup-email").performTextInput("me@example.com")
                tag("setup-password").performTextInput("secret pass")
                tag("setup-servers").performClick()
                tag("setup-imap-host").performTextReplacement("127.0.0.1")
                tag("setup-imap-port").performTextReplacement(imap.port.toString())
                tag("setup-imap-plain").performScrollTo().performClick()
                tag("setup-smtp-host").performScrollTo().performTextReplacement("127.0.0.1")
                tag("setup-smtp-port").performScrollTo().performTextReplacement(smtp.port.toString())
                tag("setup-smtp-plain").performScrollTo().performClick()
                tag("setup-test").performScrollTo().performClick()
                waitText(string(R.string.eml_connected_ok))
                tag("mail-setup-primary").performClick()
                waitText("Hello from Ann", 30_000)
                val acc = Comm.mail.accounts().single()
                assertTrue(Comm.mail.hasPassword(acc.id))
                // The password is kept encrypted with the Keystore key, not in a readable file.
                val plain = Comm.root.walkTopDown().filter { it.isFile }.any { it.readBytes().toString(Charsets.ISO_8859_1).contains("secret pass") }
                assertFalse(plain)
            }
        }
    }

    @Test fun mailReadsBlocksRemoteContentAndReplies() {
        assumeTrue(has(CommApp.MAIL))
        FakeImap().use { imap ->
            FakeSmtp().use { smtp ->
                imap.box("INBOX").add(fakeMessage("Ann <ann@example.com>", "me@example.com", "Hello from Ann", "First line", messageId = "<ann-1@test>"))
                imap.box("INBOX").add(fakeMessage("Bob <bob@example.com>", "me@example.com", "Pictures", "See the pictures",
                    html = "<p>Pictures here</p><img src=\"https://tracker.example/p.gif\">"))
                val acc = Comm.mail.addAccount(account(imap, smtp))
                Comm.mail.setPassword(acc.id, "secret pass")
                launch(CommApp.MAIL)
                tag("mail-sync").performClick()
                waitText("Hello from Ann", 30_000)
                compose.onNodeWithText("Pictures", useUnmergedTree = true).performClick()
                tag("remote-banner").assertIsDisplayed()
                compose.onNodeWithText(string(R.string.eml_load_remote), useUnmergedTree = true).performClick()
                compose.waitUntil(5_000) { compose.onAllNodesWithTag("remote-banner").fetchSemanticsNodes().isEmpty() }
                if (compose.onAllNodesWithTag("message-back").fetchSemanticsNodes().isNotEmpty()) tag("message-back").performClick()
                waitText("Hello from Ann")
                compose.onNodeWithText("Hello from Ann", useUnmergedTree = true).performClick()
                tag("message-reply")
                noOverlays()
                tag("message-reply").performClick()
                tag("compose-body").performTextInput("Thanks Ann")
                tag("compose-send").performClick()
                compose.waitUntil(30_000) { smtp.delivered.isNotEmpty() }
                val sent = smtp.delivered.single()
                assertEquals(listOf("ann@example.com"), sent.rcpts)
                val text = String(sent.data, Charsets.UTF_8)
                assertTrue(text, text.contains("Subject: Re: Hello from Ann"))
                assertTrue(text, text.contains("Thanks Ann"))
                assertTrue(text, text.contains("In-Reply-To: <ann-1@test>"))
            }
        }
    }

    @Test fun mailtoLinkOpensANewMessage() {
        assumeTrue(has(CommApp.MAIL))
        FakeImap().use { imap ->
            FakeSmtp().use { smtp ->
                val acc = Comm.mail.addAccount(account(imap, smtp))
                Comm.mail.setPassword(acc.id, "secret pass")
                launch(CommApp.MAIL, Intent(Intent.ACTION_VIEW, Uri.parse("mailto:bob@example.com?subject=Lunch&body=At%20noon")))
                tag("compose-to")
                compose.onNodeWithTag("compose-subject").assertExists()
                waitText("bob@example.com")
                waitText("Lunch")
            }
        }
    }

    // MARK: CAL42

    @Test fun calendarCreatesAnEventWithAnAlertAndDeletesIt() {
        assumeTrue(has(CommApp.CALENDAR))
        launch(CommApp.CALENDAR)
        tag("calendar-new").performClick()
        tag("event-title").performTextInput("Team sync")
        tag("event-alert-15").performScrollTo().performClick()
        tag("event-sheet-primary").performClick()
        compose.waitUntil(10_000) { Comm.calendar.events().any { it.title == "Team sync" } }
        val event = Comm.calendar.events().single { it.title == "Team sync" }
        assertEquals(listOf(15L), event.alarms)
        val now = System.currentTimeMillis()
        val reminders = CalendarAlarms.reminders(now - 3_600_000, now + 2 * 86_400_000)
        assertTrue(reminders.toString(), reminders.any { it.eventId == event.id })
        waitText("Team sync")
        // The month cell shows the title too; the day's list below it opens the event.
        noOverlays()
        compose.onAllNodesWithText("Team sync", substring = true).onLast().performClick()
        tag("event-delete").performScrollTo().performClick()
        tag("event-delete-confirm").performClick()
        compose.waitUntil(10_000) { Comm.calendar.events().none { it.title == "Team sync" } }
    }

    @Test fun calendarImportsAnIcsFileFromAnotherApp() {
        assumeTrue(has(CommApp.CALENDAR))
        val ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//test//EN\r\nBEGIN:VEVENT\r\nUID:imported-1@test\r\nDTSTAMP:20261220T080000Z\r\n" +
            "DTSTART:20261221T090000Z\r\nDTEND:20261221T100000Z\r\nSUMMARY:Imported meeting\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        val file = File(context.cacheDir, "shared").apply { mkdirs() }.resolve("meeting.ics").apply { writeText(ics) }
        val uri = FileProvider.getUriForFile(context, context.packageName + ".files", file)
        launch(CommApp.CALENDAR, Intent(Intent.ACTION_VIEW).setDataAndType(uri, "text/calendar").addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
        compose.waitUntil(15_000) { Comm.calendar.events().any { it.title == "Imported meeting" && it.uid == "imported-1@test" } }
    }

    @Test fun calendarQuickAdd() {
        assumeTrue(has(CommApp.CALENDAR))
        launch(CommApp.CALENDAR)
        tag("calendar-more").performClick()
        tag("calendar-quick").performClick()
        tag("quick-add-text").performTextInput("Lunch with Ann tomorrow 13:00")
        tag("quick-add-preview")
        tag("quick-add-primary").performClick()
        compose.waitUntil(10_000) { Comm.calendar.events().any { it.title.contains("Lunch") } }
        val e = Comm.calendar.events().first { it.title.contains("Lunch") }
        assertEquals(13, wallDateTime(e.start).hour)
    }

    // MARK: NOT42

    @Test fun notesWelcomeTasksAndWikiLinks() {
        assumeTrue(has(CommApp.NOTES))
        launch(CommApp.NOTES)
        waitText(string(R.string.not_try))
        noOverlays()
        tag("notes-new").performClick()
        tag("note-body").performTextInput("- [ ] Buy milk\n\nSee [[Plans]]")
        compose.waitUntil(10_000) { Comm.notes.notes().any { n -> Comm.notes.tasks(n.fileName).any { it.text == "Buy milk" } } }
        val note = Comm.notes.notes().first { n -> Comm.notes.tasks(n.fileName).any { it.text == "Buy milk" } }
        tag("note-task-0").performClick()
        compose.waitUntil(10_000) { Comm.notes.tasks(note.fileName).first().checked }
        tag("note-link-Plans").performScrollTo().performClick()
        compose.waitUntil(10_000) { Comm.notes.notes().any { it.title == "Plans" } }
        val plans = Comm.notes.notes().first { it.title == "Plans" }
        assertTrue(Comm.notes.backlinks(plans.fileName).any { it.fileName == note.fileName })
    }

    // MARK: Contacts

    @Test fun contactsAddSearchAndExport() {
        assumeTrue(has(CommApp.CONTACTS))
        launch(CommApp.CONTACTS)
        tag("contacts-add").performClick()
        tag("contact-name").performTextInput("Ann Example")
        tag("contact-email").performTextInput("ann@example.com")
        tag("contact-sheet-primary").performClick()
        waitText("Ann Example")
        assertTrue(Comm.contacts.findByEmail("ann@example.com") != null)
        tag("contacts-search-open").performClick()
        tag("contacts-search").performTextInput("zzz")
        waitGone("Ann Example")
        tag("contacts-search").performTextReplacement("Ann")
        waitText("Ann Example")
        val vcard = Comm.contacts.exportVcard(emptyList(), cc.off42.mobile.ContactVCardVersion.V3)
        assertTrue(vcard, vcard.contains("FN:Ann Example"))
    }

    // MARK: COM42

    @Test fun callsTermsChatReportBlockAndCallPage() {
        assumeTrue(has(CommApp.CALLS))
        FakeRelay().use { relay ->
            Comm.calls.setConfig(Comm.calls.config().copy(publicBaseUrl = relay.base, sfuWsUrl = relay.base.replace("http", "ws") + "/sfu"))
            launch(CommApp.CALLS)
            tag("calls-join").performClick()
            tag("join-link").performTextInput("com42://join/roomtest")
            tag("join-sheet-primary").performClick()
            // The terms come first, also for a guest without an account.
            tag("terms-sheet")
            assertTrue(Comm.safety.termsNeedsAcceptance())
            tag("terms-sheet-primary").performClick()
            tag("chat-input")
            assertFalse(Comm.safety.termsNeedsAcceptance())
            tag("chat-input").performTextInput("Hello relay")
            tag("chat-send").performClick()
            compose.waitUntil(15_000) { relay.sent("roomtest").any { it.optString("body") == "Hello relay" } }

            relay.inject("roomtest", "m-guest", "Guest", "Buy cheap watches")
            waitText("Buy cheap watches", 20_000)
            tag("msg-m-guest").performTouchInput { longClick() }
            tag("message-report").performClick()
            tag("report-reason-spam").performClick()
            tag("report-also-block").performClick()
            Intents.init()
            try {
                Intents.intending(hasAction(Intent.ACTION_SENDTO)).respondWith(Instrumentation.ActivityResult(Activity.RESULT_OK, null))
                tag("report-sheet-primary").performClick()
                compose.waitForIdle()
                Intents.intended(allOf(hasAction(Intent.ACTION_SENDTO), hasData(androidx.test.espresso.intent.matcher.UriMatchers.hasScheme("mailto"))))
                val mailto = Intents.getIntents().last { it.action == Intent.ACTION_SENDTO }.data.toString()
                assertTrue(mailto, mailto.startsWith("mailto:info@dnn.cc") && mailto.contains("COM42"))
            } finally {
                Intents.release()
            }
            waitGone("Buy cheap watches")
            assertEquals(1, Comm.safety.blocked().size)

            // Unblock in Settings: the message is shown again.
            if (compose.onAllNodesWithTag("chat-back", useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()) {
                compose.onNodeWithTag("chat-back", useUnmergedTree = true).performClick()
            }
            tag("calls-more").performClick()
            tag("calls-settings").performClick()
            val key = Comm.safety.blocked().single().key
            tag("unblock-$key").performScrollTo().performClick()
            compose.waitUntil(5_000) { Comm.safety.blocked().isEmpty() }
        }
    }

    @Test fun callPageIsDrivenNatively() {
        assumeTrue(has(CommApp.CALLS))
        FakeRelay().use { relay ->
            Comm.calls.setConfig(Comm.calls.config().copy(publicBaseUrl = relay.base, sfuWsUrl = relay.base.replace("http", "ws") + "/sfu"))
            Comm.safety.acceptTerms(System.currentTimeMillis())
            val room = Comm.calls.createQuickMeeting("Stand-up")
            launch(CommApp.CALLS)
            waitText("Stand-up")
            compose.onNodeWithText("Stand-up", useUnmergedTree = true).performClick()
            tag("chat-video-call").performClick()
            tag("call-screen")
            compose.waitUntil(20_000) {
                compose.onAllNodesWithText("0:07", useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
            }
            tag("call-mic").performClick()
            compose.waitUntil(10_000) { relay.pageActions.contains("toggleMic") }
            tag("call-people").performClick()
            tag("call-admit-w1").performClick()
            compose.waitUntil(10_000) { relay.pageActions.any { it.startsWith("admit:w1:true") } }
            tag("call-remove-p2").performScrollTo().performClick()
            tag("call-remove-confirm").performClick()
            compose.waitUntil(10_000) { relay.pageActions.contains("moderate:p2:kick") }
            // Close the participants sheet (again if a tap arrived while it was still settling).
            repeat(3) {
                if (compose.onAllNodesWithTag("call-people-sheet-close", useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()) {
                    compose.onNodeWithTag("call-people-sheet-close", useUnmergedTree = true).performClick()
                    compose.waitForIdle()
                }
            }
            noOverlays()
            tag("call-leave").performClick()
            tag("call-leave-confirm").performClick()
            compose.waitUntil(10_000) { relay.pageActions.any { it.startsWith("leave") } }
            tag("chat-input")
            assertTrue(room.slug.isNotEmpty())
        }
    }

    @Test fun callsHostRemovesBansAndUnbansInRoomDetails() {
        assumeTrue(has(CommApp.CALLS))
        FakeRelay().use { relay ->
            Comm.calls.setConfig(Comm.calls.config().copy(publicBaseUrl = relay.base, sfuWsUrl = relay.base.replace("http", "ws") + "/sfu"))
            Comm.safety.acceptTerms(System.currentTimeMillis())
            val room = Comm.calls.createQuickMeeting("Review")
            Comm.calls.registerRoom(room.id, true)
            relay.addMember(room.slug, "g:max", "Max")
            relay.addMember(room.slug, "g:bot", "Bot")
            launch(CommApp.CALLS)
            waitText("Review")
            compose.onNodeWithText("Review", useUnmergedTree = true).performClick()
            tag("chat-more").performClick()
            tag("chat-details").performClick()
            tag("member-g:max")
            // This device is the host: it may act on the others, not on itself.
            val mine = Comm.calls.roomMembers(room.id).myMemberId
            assertTrue(compose.onAllNodesWithTag("member-remove-$mine", useUnmergedTree = true).fetchSemanticsNodes().isEmpty())
            tag("member-remove-g:max").performClick()
            tag("member-confirm").performClick()
            compose.waitUntil(10_000) { synchronized(relay) { relay.members[room.slug]?.containsKey("g:max") == false } }
            assertTrue(synchronized(relay) { relay.bans[room.slug].isNullOrEmpty() })
            tag("member-ban-g:bot").performScrollTo().performClick()
            tag("member-confirm").performClick()
            compose.waitUntil(10_000) { synchronized(relay) { relay.bans[room.slug]?.containsKey("g:bot") == true } }
            tag("member-unban-g:bot").performScrollTo().performClick()
            tag("member-confirm").performClick()
            compose.waitUntil(10_000) { synchronized(relay) { relay.bans[room.slug].isNullOrEmpty() } }
            assertTrue(relay.requests.contains("POST /api/room/${room.slug}/ban") && relay.requests.contains("POST /api/room/${room.slug}/unban"))
        }
    }
}
