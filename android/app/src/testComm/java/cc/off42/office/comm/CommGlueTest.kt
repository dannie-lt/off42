package cc.off42.office.comm

import cc.off42.mobile.CallsCallEvent
import cc.off42.mobile.CallsCallEventType
import cc.off42.mobile.CallsPersonRef
import cc.off42.mobile.CallsReportReason
import cc.off42.mobile.CallsSafety
import cc.off42.mobile.MailAccount
import cc.off42.mobile.MailAddress
import cc.off42.mobile.MailAuthKind
import cc.off42.mobile.MailEngine
import cc.off42.mobile.MailSecrets
import cc.off42.mobile.MailSecurity
import cc.off42.mobile.MailboxRole
import cc.off42.mobile.callsNewReport
import cc.off42.mobile.callsReportMailto
import cc.off42.mobile.callsTermsVersion
import cc.off42.office.comm.fakes.FakeImap
import cc.off42.office.comm.fakes.FakeSmtp
import cc.off42.office.comm.fakes.fakeMessage
import java.io.File
import java.nio.file.Files
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The Kotlin glue of the communication apps on the build machine's engine (rust-out/host), with local fakes only. */
class CommGlueTest {
    private val dir: File = Files.createTempDirectory("comm-glue").toFile()

    @After fun cleanUp() { dir.deleteRecursively() }

    /** A stand-in for the Keystore-backed store: remembers what the engine stores and deletes. */
    private class MapSecrets : MailSecrets {
        val map = mutableMapOf<String, String>()
        override fun get(accountId: String): String? = map[accountId]
        override fun set(accountId: String, secret: String) { map[accountId] = secret }
        override fun delete(accountId: String) { map.remove(accountId) }
    }

    private fun account(imapPort: Int, smtpPort: Int) = MailAccount("", "Me", "me@example.com", "custom", "127.0.0.1", imapPort.toUShort(),
        "127.0.0.1", smtpPort.toUShort(), "me@example.com", MailSecurity.PLAIN, MailSecurity.PLAIN, MailAuthKind.PASSWORD, "", emptyList())

    @Test fun callRingRoundTrip() {
        val event = CallsCallEvent("call-1", CallsCallEventType.RING, "call_ring", "user-a", "Ann \u00e9", "me", "room-x", true, "", 1)
        val ring = CallRing.decode(CallRing.encode(event))
        assertEquals(CallRing("call-1", "user-a", "Ann \u00e9", "room-x", true), ring)
        assertNull(CallRing.decode("broken"))
    }

    @Test fun remoteContentIsDetected() {
        assertTrue(hasRemoteContent("<p>Hi</p><img src=\"https://tracker.example/p.gif\">"))
        assertTrue(hasRemoteContent("<div style=\"background:url(http://x.example/a.png)\"></div>"))
        assertTrue(hasRemoteContent("<link rel=stylesheet href='//cdn.example/s.css'>"))
        assertFalse(hasRemoteContent("<p>Plain <a href=\"https://example.com\">link</a></p><img src=\"data:image/png;base64,AAAA\">"))
    }

    @Test fun mailPasswordsGoToTheAppsSecretStore() {
        val secrets = MapSecrets()
        val engine = MailEngine.openWithSecrets(dir.path, secrets)
        val acc = engine.addAccount(account(1, 1))
        engine.setPassword(acc.id, "secret pass")
        assertEquals("secret pass", secrets.map[acc.id])
        assertTrue(engine.hasPassword(acc.id))
        // Nothing readable in the mail folder.
        val leaked = dir.walkTopDown().filter { it.isFile }.any { it.readBytes().toString(Charsets.ISO_8859_1).contains("secret pass") }
        assertFalse(leaked)
        engine.removeAccount(acc.id)
        assertFalse(secrets.map.containsKey(acc.id))
        engine.destroy()
    }

    @Test fun mailSyncsAndSendsThroughLocalFakes() {
        FakeImap().use { imap ->
            FakeSmtp().use { smtp ->
                imap.box("INBOX").add(fakeMessage("Ann <ann@example.com>", "me@example.com", "Hello from Ann", "First line"))
                imap.box("INBOX").add(fakeMessage("Bob <bob@example.com>", "me@example.com", "Pictures", "See attached",
                    html = "<p>Hi</p><img src=\"https://tracker.example/p.gif\">"))
                val secrets = MapSecrets()
                val engine = MailEngine.openWithSecrets(dir.path, secrets)
                engine.testAccount(account(imap.port, smtp.port), "secret pass")
                val acc = engine.addAccount(account(imap.port, smtp.port))
                engine.setPassword(acc.id, "secret pass")
                val report = engine.syncAccount(acc.id, 50u, emptyList())
                assertTrue(report.errors.toString(), report.errors.isEmpty())
                val inbox = engine.mailboxes(acc.id).first { it.role == MailboxRole.INBOX }
                val messages = engine.messages(acc.id, inbox.path)
                assertEquals(setOf("Hello from Ann", "Pictures"), messages.map { it.subject }.toSet())
                val html = engine.message(acc.id, messages.first { it.subject == "Pictures" }.id).htmlBody
                assertNotNull(html)
                assertTrue(hasRemoteContent(html!!))
                // A reply is prepared from the opened message (the Reply action of the message screen).
                val ann = messages.first { it.subject == "Hello from Ann" }
                engine.message(acc.id, ann.id)
                val reply = engine.replyDraft(acc.id, ann.id, cc.off42.mobile.MailReplyKind.REPLY,
                    cc.off42.mobile.MailReplyTexts("On {date}, {name} wrote:", "Forwarded message", "Dec 20"))
                assertEquals("Re: Hello from Ann", reply.subject)
                assertEquals(listOf("ann@example.com"), reply.to.map { it.email })

                val draft = emptyDraft().copy(from = MailAddress("Me", "me@example.com"), to = listOf(MailAddress("Ann", "ann@example.com")),
                    subject = "Re: Hello", textBody = "Thanks!")
                val sent = engine.send(acc.id, draft, 1_798_000_000, 0)
                assertTrue(sent.failed.toString(), sent.failed.isEmpty())
                assertEquals(1, smtp.delivered.size)
                assertEquals(listOf("ann@example.com"), smtp.delivered[0].rcpts)
                assertTrue(String(smtp.delivered[0].data, Charsets.UTF_8).contains("Subject: Re: Hello"))
                engine.destroy()
            }
        }
    }

    @Test fun wrongMailPasswordIsAnAuthError() {
        FakeImap().use { imap ->
            FakeSmtp().use { smtp ->
                val engine = MailEngine.openWithSecrets(dir.path, MapSecrets())
                val error = runCatching { engine.testAccount(account(imap.port, smtp.port), "wrong") }.exceptionOrNull()
                assertTrue("$error", error is cc.off42.mobile.CommException.Auth)
                engine.destroy()
            }
        }
    }

    /** Account & contacts and account deletion open login.dannie.cc's own pages (PKCE, loopback redirect); nothing is fetched here. */
    @Test fun signInLinksUseTheLoginServicesActions() {
        val calls = cc.off42.mobile.CallsEngine.open(File(dir, "COM42").apply { mkdirs() }.path)
        for ((action, kc) in listOf(cc.off42.mobile.CallsSignInAction.ACCOUNT_CONTACTS to "kc_action=dncc-passport",
                cc.off42.mobile.CallsSignInAction.DELETE_ACCOUNT to "kc_action=zp-delete-account")) {
            val start = calls.startSignIn(action)
            val url = start.authorizeUrl
            assertTrue(url, url.startsWith("https://login.dannie.cc/realms/projects/protocol/openid-connect/auth?"))
            assertTrue(url, url.contains(kc) && url.contains("client_id=off42") && url.contains("code_challenge_method=S256"))
            assertTrue(start.redirectUri, start.redirectUri.startsWith("http://localhost:") || start.redirectUri.startsWith("http://127.0.0.1:"))
            calls.cancelSignIn()
        }
        // Account requests of the reworked relay need a Dannie ID: refused before anything is sent.
        assertTrue(runCatching { calls.lookup("DN-1234567890") }.exceptionOrNull() is cc.off42.mobile.CommException.NotSignedIn)
        assertTrue(runCatching { calls.heartbeat() }.exceptionOrNull() is cc.off42.mobile.CommException.NotSignedIn)
        assertTrue(runCatching { calls.events(null) }.exceptionOrNull() is cc.off42.mobile.CommException.NotSignedIn)
        val plain = calls.startSignIn(cc.off42.mobile.CallsSignInAction.SIGN_IN).authorizeUrl
        assertFalse(plain, plain.contains("kc_action"))
        calls.cancelSignIn()
        calls.destroy()
    }

    @Test fun safetyGatesAndReports() {
        val safety = CallsSafety.open(dir.path, "local")
        assertTrue(safety.termsNeedsAcceptance())
        val accepted = safety.acceptTerms(1_798_000_000_000)
        assertEquals(callsTermsVersion(), accepted.version)
        assertFalse(safety.termsNeedsAcceptance())
        val person = CallsPersonRef("user-b", "Bob", null, true)
        assertTrue(safety.block(person, 1))
        assertTrue(safety.isBlocked("user-b"))
        val ring = CallsCallEvent("c", CallsCallEventType.RING, "call_ring", "user-b", "Bob", "me", "room", false, "", 1)
        assertTrue(safety.shouldAutoDecline(ring))
        assertFalse(safety.presenceVisible("user-b"))
        assertTrue(safety.unblockEntry(safety.blocked().single().key))
        assertFalse(safety.shouldAutoDecline(ring))
        val mailto = callsReportMailto(callsNewReport(CallsReportReason.SPAM, person, "room", null).copy(details = "spam", platform = "COM42 for Android"))
        assertTrue(mailto, mailto.startsWith("mailto:info@dnn.cc"))
        safety.destroy()
    }
}
