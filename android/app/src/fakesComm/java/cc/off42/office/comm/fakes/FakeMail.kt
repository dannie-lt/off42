package cc.off42.office.comm.fakes

import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.Base64
import kotlin.concurrent.thread

/**
 * Plain-TCP fakes of an IMAP and an SMTP server on 127.0.0.1 for the mail tests (the command subset the mail engine
 * uses, after eml42-core/tests/common). No real mail server is ever contacted by the tests.
 */
class FakeMailbox(val name: String, val attrs: List<String>) {
    class Msg(val uid: Int, val raw: ByteArray, val flags: MutableList<String>)
    val uidValidity = 7
    var uidNext = 1
    val msgs = mutableListOf<Msg>()
    fun add(raw: ByteArray, flags: List<String> = emptyList()): Int {
        val uid = uidNext++
        msgs += Msg(uid, raw, flags.toMutableList())
        return uid
    }
}

private class Conn(val socket: Socket) {
    val input = BufferedInputStream(socket.getInputStream())
    val output: OutputStream = socket.getOutputStream()

    /** A CRLF line as ISO-8859-1 (bytes preserved), or null at the end. */
    fun line(): String? {
        val buf = ByteArrayOutputStream()
        while (true) {
            val b = input.read()
            if (b < 0) return if (buf.size() == 0) null else buf.toString("ISO-8859-1")
            if (b == '\n'.code) return buf.toString("ISO-8859-1").trimEnd('\r')
            buf.write(b)
        }
    }

    fun bytes(n: Int): ByteArray? {
        val out = ByteArray(n)
        var read = 0
        while (read < n) {
            val k = input.read(out, read, n - read)
            if (k < 0) return null
            read += k
        }
        return out
    }

    fun send(data: ByteArray) { output.write(data); output.flush() }
    fun say(line: String) = send((line + "\r\n").toByteArray(Charsets.ISO_8859_1))
}

private fun serve(name: String, session: (Conn) -> Unit): Pair<ServerSocket, Int> {
    val server = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    thread(isDaemon = true, name = name) {
        while (!server.isClosed) {
            val s = runCatching { server.accept() }.getOrNull() ?: break
            thread(isDaemon = true) { s.use { runCatching { session(Conn(it)) } } }
        }
    }
    return server to server.localPort
}

class FakeImap(val user: String = "me@example.com", val pass: String = "secret pass") : AutoCloseable {
    val boxes = mutableListOf(
        FakeMailbox("INBOX", listOf("\\HasNoChildren")),
        FakeMailbox("Sent", listOf("\\HasNoChildren", "\\Sent")),
        FakeMailbox("Drafts", listOf("\\HasNoChildren", "\\Drafts")),
        FakeMailbox("Trash", listOf("\\HasNoChildren", "\\Trash")),
        FakeMailbox("Archive", listOf("\\HasNoChildren", "\\Archive")),
    )
    val log: MutableList<String> = java.util.Collections.synchronizedList(mutableListOf())
    private val server: ServerSocket
    val port: Int

    init {
        val (s, p) = serve("fake-imap") { session(it) }
        server = s; port = p
    }

    fun box(name: String) = synchronized(this) { boxes.first { it.name == name } }

    override fun close() = server.close()

    /** Tokens of a command; literals were inlined as \u0000 + 4-byte length + data. */
    private fun tokens(line: ByteArray): List<ByteArray> {
        val out = mutableListOf<ByteArray>()
        var i = 0
        while (i < line.size) {
            when (line[i].toInt().toChar()) {
                ' ' -> i++
                '"' -> {
                    i++
                    val t = ByteArrayOutputStream()
                    while (i < line.size && line[i] != '"'.code.toByte()) {
                        if (line[i] == '\\'.code.toByte()) i++
                        t.write(line[i].toInt()); i++
                    }
                    i++
                    out += t.toByteArray()
                }
                '(' -> {
                    var depth = 0
                    val s = i
                    while (i < line.size) {
                        if (line[i] == '('.code.toByte()) depth++
                        if (line[i] == ')'.code.toByte()) { depth--; if (depth == 0) { i++; break } }
                        i++
                    }
                    out += line.copyOfRange(s, i)
                }
                '\u0000' -> {
                    val n = ((line[i + 1].toInt() and 0xFF) shl 24) or ((line[i + 2].toInt() and 0xFF) shl 16) or
                        ((line[i + 3].toInt() and 0xFF) shl 8) or (line[i + 4].toInt() and 0xFF)
                    out += line.copyOfRange(i + 5, i + 5 + n)
                    i += 5 + n
                }
                else -> {
                    val s = i
                    while (i < line.size && line[i] != ' '.code.toByte()) i++
                    out += line.copyOfRange(s, i)
                }
            }
        }
        return out
    }

    private fun readCommand(c: Conn): ByteArray? {
        val out = ByteArrayOutputStream()
        while (true) {
            val l = c.line() ?: return null
            if (l.endsWith("}")) {
                val open = l.lastIndexOf('{')
                if (open >= 0) {
                    val n = l.substring(open + 1, l.length - 1).trimEnd('+').toIntOrNull() ?: return null
                    out.write(l.substring(0, open).toByteArray(Charsets.ISO_8859_1))
                    if (!l.substring(open).contains('+')) c.say("+ go ahead")
                    val data = c.bytes(n) ?: return null
                    out.write(0)
                    out.write(byteArrayOf((n ushr 24).toByte(), (n ushr 16).toByte(), (n ushr 8).toByte(), n.toByte()))
                    out.write(data)
                    continue
                }
            }
            out.write(l.toByteArray(Charsets.ISO_8859_1))
            return out.toByteArray()
        }
    }

    private fun parseSet(set: String, all: List<Int>): List<Int> {
        val max = all.maxOrNull() ?: 0
        val out = sortedSetOf<Int>()
        for (part in set.split(',')) {
            val parts = part.split(":"); val a = parts[0]; val b = parts.getOrElse(1) { parts[0] }
            fun p(s: String) = if (s == "*") max else s.toIntOrNull() ?: 0
            val lo = minOf(p(a), p(b)); val hi = maxOf(p(a), p(b))
            out += all.filter { it in lo..hi }
        }
        return out.toList()
    }

    private fun flagList(raw: ByteArray) = String(raw, Charsets.ISO_8859_1).trim('(', ')').split(' ').filter { it.isNotBlank() }

    private fun session(c: Conn) {
        c.say("* OK fake IMAP ready")
        var selected: String? = null
        var authed = false
        while (true) {
            val cmd = readCommand(c) ?: return
            val t = tokens(cmd)
            if (t.size < 2) continue
            val tag = String(t[0], Charsets.ISO_8859_1)
            var verb = String(t[1], Charsets.ISO_8859_1).uppercase()
            val args = t.drop(2).toMutableList()
            if (verb == "UID" && args.isNotEmpty()) { verb = "UID " + String(args.removeAt(0), Charsets.ISO_8859_1).uppercase() }
            fun arg(i: Int) = args.getOrNull(i)?.let { String(it, Charsets.UTF_8) }.orEmpty()
            log += if (verb == "LOGIN") "LOGIN" else "$verb ${arg(0)}".trim()
            synchronized(this) {
                when {
                    verb == "CAPABILITY" -> { c.say("* CAPABILITY IMAP4rev1 UIDPLUS AUTH=PLAIN SPECIAL-USE MOVE IDLE"); c.say("$tag OK done") }
                    verb == "LOGIN" -> if (arg(0) == user && arg(1) == pass) { authed = true; c.say("$tag OK logged in") }
                        else c.say("$tag NO [AUTHENTICATIONFAILED] Invalid credentials")
                    verb == "AUTHENTICATE" -> {
                        val initial = args.getOrNull(1)?.let { String(it, Charsets.ISO_8859_1) } ?: run { c.say("+ "); c.line().orEmpty() }
                        val decoded = runCatching { Base64.getDecoder().decode(initial.trim()) }.getOrDefault(ByteArray(0))
                        val ok = decoded.contentEquals(byteArrayOf(0) + user.toByteArray() + byteArrayOf(0) + pass.toByteArray())
                        authed = ok
                        c.say(if (ok) "$tag OK authenticated" else "$tag NO [AUTHENTICATIONFAILED] bad")
                    }
                    verb == "NOOP" -> c.say("$tag OK noop")
                    verb == "LOGOUT" -> { c.say("* BYE bye"); c.say("$tag OK logout"); return }
                    !authed -> c.say("$tag NO not authenticated")
                    verb == "ENABLE" || verb == "ID" -> c.say("$tag OK done")
                    verb == "LIST" || verb == "LSUB" -> {
                        boxes.forEach { b -> c.say("* $verb (${b.attrs.joinToString(" ")}) \"/\" \"${b.name}\"") }
                        c.say("$tag OK LIST done")
                    }
                    verb == "CREATE" -> {
                        if (boxes.none { it.name == arg(0) }) boxes += FakeMailbox(arg(0), listOf("\\HasNoChildren"))
                        c.say("$tag OK created")
                    }
                    verb == "STATUS" -> {
                        val b = boxes.firstOrNull { it.name == arg(0) }
                        if (b == null) c.say("$tag NO no such mailbox") else {
                            c.say("* STATUS \"${b.name}\" (MESSAGES ${b.msgs.size} UIDNEXT ${b.uidNext} UIDVALIDITY ${b.uidValidity} UNSEEN ${b.msgs.count { "\\Seen" !in it.flags }})")
                            c.say("$tag OK status done")
                        }
                    }
                    verb == "SELECT" || verb == "EXAMINE" -> {
                        val b = boxes.firstOrNull { it.name == arg(0) }
                        if (b == null) c.say("$tag NO no such mailbox") else {
                            selected = b.name
                            c.say("* ${b.msgs.size} EXISTS")
                            c.say("* FLAGS (\\Seen \\Flagged \\Answered \\Deleted \\Draft)")
                            c.say("* OK [UIDVALIDITY ${b.uidValidity}] ok")
                            c.say("* OK [UIDNEXT ${b.uidNext}] ok")
                            c.say("$tag OK [${if (verb == "SELECT") "READ-WRITE" else "READ-ONLY"}] selected")
                        }
                    }
                    verb == "UID SEARCH" -> {
                        val b = box(selected ?: "INBOX")
                        c.say("* SEARCH ${b.msgs.joinToString(" ") { it.uid.toString() }}".trim())
                        c.say("$tag OK search done")
                    }
                    verb == "UID FETCH" -> {
                        val items = arg(1).uppercase()
                        val b = box(selected ?: "INBOX")
                        for (uid in parseSet(arg(0), b.msgs.map { it.uid })) {
                            val seq = b.msgs.indexOfFirst { it.uid == uid }
                            val m = b.msgs[seq]
                            var head = "* ${seq + 1} FETCH (UID $uid FLAGS (${m.flags.joinToString(" ")})"
                            if ("RFC822.SIZE" in items) head += " RFC822.SIZE ${m.raw.size}"
                            if ("BODY.PEEK[]" in items || "BODY[]" in items) {
                                c.send((head + " BODY[] {${m.raw.size}}\r\n").toByteArray(Charsets.ISO_8859_1) + m.raw + ")\r\n".toByteArray())
                            } else c.say("$head)")
                        }
                        c.say("$tag OK fetch done")
                    }
                    verb == "UID STORE" -> {
                        val mode = arg(1).uppercase()
                        val flags = flagList(args[2])
                        val b = box(selected.orEmpty())
                        for (uid in parseSet(arg(0), b.msgs.map { it.uid })) {
                            val m = b.msgs.first { it.uid == uid }
                            when {
                                mode.startsWith("+") -> flags.filter { it !in m.flags }.forEach { m.flags += it }
                                mode.startsWith("-") -> m.flags.removeAll(flags)
                                else -> { m.flags.clear(); m.flags += flags }
                            }
                        }
                        c.say("$tag OK store done")
                    }
                    verb == "UID MOVE" || verb == "UID COPY" -> {
                        val dest = arg(1)
                        if (boxes.none { it.name == dest }) c.say("$tag NO [TRYCREATE] no such mailbox") else {
                            val src = box(selected.orEmpty())
                            val set = parseSet(arg(0), src.msgs.map { it.uid })
                            val moved = src.msgs.filter { it.uid in set }
                            if (verb == "UID MOVE") src.msgs.removeAll { it.uid in set }
                            moved.forEach { box(dest).add(it.raw, it.flags.filter { f -> f != "\\Deleted" }) }
                            c.say("$tag OK done")
                        }
                    }
                    verb == "UID EXPUNGE" || verb == "EXPUNGE" -> {
                        val b = box(selected.orEmpty())
                        val all = b.msgs.map { it.uid }
                        val set = if (verb == "EXPUNGE") all else parseSet(arg(0), all)
                        b.msgs.removeAll { it.uid in set && "\\Deleted" in it.flags }
                        c.say("$tag OK expunged")
                    }
                    verb == "APPEND" -> {
                        val b = boxes.firstOrNull { it.name == arg(0) }
                        val (flags, raw) = if (args.size >= 3) flagList(args[1]) to args.last() else emptyList<String>() to args[1]
                        if (b == null) c.say("$tag NO [TRYCREATE] no mailbox") else {
                            val uid = b.add(raw, flags)
                            c.say("$tag OK [APPENDUID ${b.uidValidity} $uid] append done")
                        }
                    }
                    verb == "IDLE" -> { c.say("+ idling"); if (c.line().equals("DONE", true)) c.say("$tag OK IDLE terminated") }
                    verb == "CLOSE" || verb == "UNSELECT" -> { selected = null; c.say("$tag OK closed") }
                    else -> c.say("$tag BAD unknown command $verb")
                }
            }
        }
    }
}

class FakeSmtp(val user: String = "me@example.com", val pass: String = "secret pass") : AutoCloseable {
    class Delivered(val from: String, val rcpts: List<String>, val data: ByteArray)
    val delivered: MutableList<Delivered> = java.util.Collections.synchronizedList(mutableListOf())
    private val server: ServerSocket
    val port: Int

    init {
        val (s, p) = serve("fake-smtp") { session(it) }
        server = s; port = p
    }

    override fun close() = server.close()

    private fun session(c: Conn) {
        fun b64(s: String) = runCatching { Base64.getDecoder().decode(s.trim()) }.getOrDefault(ByteArray(0))
        c.say("220 fake.smtp ESMTP ready")
        var authed = false
        var from = ""
        val rcpts = mutableListOf<String>()
        while (true) {
            val line = c.line() ?: return
            val upper = line.uppercase()
            when {
                upper.startsWith("EHLO") || upper.startsWith("HELO") -> {
                    c.say("250-fake.smtp greets you"); c.say("250-SIZE 10000000"); c.say("250-8BITMIME"); c.say("250 AUTH PLAIN LOGIN")
                }
                upper.startsWith("AUTH PLAIN") -> {
                    val payload = line.substring(10).trim().ifEmpty { c.say("334 "); c.line().orEmpty() }
                    authed = b64(payload).contentEquals(byteArrayOf(0) + user.toByteArray() + byteArrayOf(0) + pass.toByteArray())
                    c.say(if (authed) "235 2.7.0 accepted" else "535 5.7.8 Authentication credentials invalid")
                }
                upper == "AUTH LOGIN" -> {
                    c.say("334 VXNlcm5hbWU6"); val u = b64(c.line().orEmpty())
                    c.say("334 UGFzc3dvcmQ6"); val p = b64(c.line().orEmpty())
                    authed = u.contentEquals(user.toByteArray()) && p.contentEquals(pass.toByteArray())
                    c.say(if (authed) "235 2.7.0 accepted" else "535 5.7.8 bad")
                }
                upper.startsWith("MAIL FROM:") -> if (!authed) c.say("530 5.7.0 Authentication required") else {
                    from = line.substring(10).substringBefore('>').trimStart('<', ' ')
                    rcpts.clear(); c.say("250 2.1.0 ok")
                }
                upper.startsWith("RCPT TO:") -> { rcpts += line.substring(8).trim().trim('<', '>'); c.say("250 2.1.5 ok") }
                upper == "DATA" -> {
                    c.say("354 end with .")
                    val data = ByteArrayOutputStream()
                    while (true) {
                        val l = c.line() ?: return
                        if (l == ".") break
                        data.write(l.removePrefix(".").toByteArray(Charsets.ISO_8859_1)); data.write("\r\n".toByteArray())
                    }
                    delivered += Delivered(from, rcpts.toList(), data.toByteArray())
                    c.say("250 2.0.0 queued")
                }
                upper == "RSET" -> { rcpts.clear(); c.say("250 ok") }
                upper == "NOOP" -> c.say("250 ok")
                upper == "QUIT" -> { c.say("221 bye"); return }
                else -> c.say("502 unknown")
            }
        }
    }
}

/** A small RFC 5322 message for the tests. */
fun fakeMessage(from: String, to: String, subject: String, body: String, html: String? = null, messageId: String = "<${subject.hashCode()}@test>"): ByteArray {
    val head = "From: $from\r\nTo: $to\r\nSubject: $subject\r\nDate: Sun, 20 Dec 2026 10:00:00 +0000\r\nMessage-ID: $messageId\r\nMIME-Version: 1.0\r\n"
    val text = if (html == null) head + "Content-Type: text/plain; charset=utf-8\r\n\r\n$body\r\n"
    else head + "Content-Type: multipart/alternative; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n$body\r\n" +
        "--b1\r\nContent-Type: text/html; charset=utf-8\r\n\r\n$html\r\n--b1--\r\n"
    return text.toByteArray(Charsets.UTF_8)
}
