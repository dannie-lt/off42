package cc.off42.office.comm

import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URLDecoder
import java.util.Collections
import kotlin.concurrent.thread
import org.json.JSONArray
import org.json.JSONObject

/**
 * A fake of server/com42-relay on 127.0.0.1 for the endpoints the guest flows use (the same JSON as
 * com42-core/tests/fake_relay), plus a stand-in call page that records what the app asks it to do. The tests never
 * reach the production relay.
 */
class FakeRelay : AutoCloseable {
    val messages = mutableMapOf<String, MutableList<JSONObject>>()
    val receipts = mutableMapOf<String, JSONObject>()
    val rooms = mutableMapOf<String, JSONObject>()
    val requests: MutableList<String> = Collections.synchronizedList(mutableListOf())
    /** What the call page was asked to do (toggleMic, moderatePeer:<id>:<action>, leave). */
    val pageActions: MutableList<String> = Collections.synchronizedList(mutableListOf())
    private val server = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    val base: String get() = "http://127.0.0.1:${server.localPort}"

    init {
        thread(isDaemon = true, name = "fake-relay") {
            while (!server.isClosed) {
                val s = runCatching { server.accept() }.getOrNull() ?: break
                thread(isDaemon = true) { s.use { runCatching { handle(it) } } }
            }
        }
    }

    override fun close() = server.close()

    /** A room token the fake issued: for one room and one member. */
    data class Token(val slug: String, val principal: String, val name: String)
    val tokens = mutableMapOf<String, Token>()
    /** Room -> member id -> (kind, name). */
    val members = mutableMapOf<String, MutableMap<String, Pair<String, String>>>()
    /** Room -> banned member id -> name. */
    val bans = mutableMapOf<String, MutableMap<String, String>>()
    /** Room -> the host's member id and the host key that claimed it. */
    val hosts = mutableMapOf<String, Pair<String, String>>()
    private var guests = 0

    /** Another participant writes in a room (and so becomes one of its members). */
    fun inject(slug: String, id: String, sender: String, body: String, senderId: String = "g:$sender") = synchronized(this) {
        members.getOrPut(slug) { mutableMapOf() }[senderId] = (if (senderId.startsWith("g:")) "guest" else "user") to sender
        messages.getOrPut(slug) { mutableListOf() } += JSONObject().put("id", id).put("sender", sender).put("senderId", senderId)
            .put("senderKind", if (senderId.startsWith("g:")) "guest" else "user")
            .put("body", body).put("timestampISO", "12:00").put("createdAt", System.currentTimeMillis()).put("isSystem", false)
            .put("deliveryStatus", "sent").put("reactions", JSONObject())
        receipts.getOrPut(slug) { JSONObject() }.put(id, "sent")
    }

    /** Another participant joins without writing. */
    fun addMember(slug: String, id: String, name: String) = synchronized(this) {
        members.getOrPut(slug) { mutableMapOf() }[id] = (if (id.startsWith("g:")) "guest" else "user") to name
    }

    fun sent(slug: String): List<JSONObject> = synchronized(this) { messages[slug].orEmpty().toList() }

    private fun handle(socket: Socket) {
        val input = BufferedInputStream(socket.getInputStream())
        val head = ByteArrayOutputStream()
        while (true) {
            val b = input.read()
            if (b < 0) return
            head.write(b)
            val bytes = head.toByteArray()
            if (bytes.size >= 4 && bytes.copyOfRange(bytes.size - 4, bytes.size).contentEquals("\r\n\r\n".toByteArray())) break
        }
        val lines = head.toString("UTF-8").split("\r\n")
        val (method, target) = lines[0].split(' ').let { it[0] to it[1] }
        val length = lines.firstOrNull { it.lowercase().startsWith("content-length:") }?.substringAfter(':')?.trim()?.toIntOrNull() ?: 0
        val body = ByteArray(length).also { var r = 0; while (r < length) { val k = input.read(it, r, length - r); if (k < 0) break; r += k } }
        val bearer = lines.firstOrNull { it.lowercase().startsWith("authorization:") }?.substringAfter(':')?.trim()
            ?.removePrefix("Bearer ")?.trim()
        val path = URLDecoder.decode(target.substringBefore('?'), "UTF-8")
        val query = target.substringAfter('?', "").split('&').filter { it.contains('=') }
            .associate { URLDecoder.decode(it.substringBefore('='), "UTF-8") to URLDecoder.decode(it.substringAfter('='), "UTF-8") }
        requests += "$method $path"
        val out = socket.getOutputStream()
        if (!path.startsWith("/api/")) {
            val page = CALL_PAGE.toByteArray()
            out.write("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: ${page.size}\r\nConnection: close\r\n\r\n".toByteArray())
            out.write(page); out.flush(); return
        }
        val json = runCatching { JSONObject(String(body, Charsets.UTF_8)) }.getOrDefault(JSONObject())
        val (status, reply) = synchronized(this) { route(method, path, query, json, bearer) }
        val bytes = reply.toString().toByteArray()
        out.write("HTTP/1.1 $status X\r\nContent-Type: application/json\r\nContent-Length: ${bytes.size}\r\nConnection: close\r\n\r\n".toByteArray())
        out.write(bytes); out.flush()
    }

    private fun err(status: Int, code: String) = status to JSONObject().put("ok", false).put("error", code)

    private fun issue(slug: String, principal: String, name: String): JSONObject {
        val token = "rt1.fake.${tokens.size + 1}"
        tokens[token] = Token(slug, principal, name)
        members.getOrPut(slug) { mutableMapOf() }[principal] = (if (principal.startsWith("g:")) "guest" else "user") to name
        return JSONObject().put("ok", true).put("token", token).put("expiresAt", System.currentTimeMillis() + 12 * 3_600_000L)
            .put("principal", principal).put("isHost", hosts[slug]?.first == principal)
    }

    /** The relay's room API (server/com42-relay/API.md, 2026-12-20) for guests: room tokens, chat, members and bans. */
    private fun route(method: String, path: String, query: Map<String, String>, body: JSONObject, bearer: String?): Pair<Int, JSONObject> {
        if (path.startsWith("/api/test/")) {
            pageActions += path.removePrefix("/api/test/") + query.entries.joinToString("") { ":" + it.value }
            return 200 to JSONObject().put("ok", true)
        }
        if (path.startsWith("/api/users/") || path.startsWith("/api/rooms/")) return err(401, "account_required")
        val rest = path.removePrefix("/api/room/").split('/')
        if (!path.startsWith("/api/room/") || rest.isEmpty() || rest[0].isEmpty()) return err(404, "not_found")
        val slug = rest[0].lowercase()
        val action = rest.drop(1).joinToString("/")
        val held = bearer?.let { tokens[it] }
        if (bearer != null && held == null) return err(401, "invalid_token")
        if (held != null && held.slug != slug) return err(403, "wrong_room")
        if (held != null && bans[slug]?.containsKey(held.principal) == true) return err(403, "banned")
        when (method to action) {
            "POST" to "token" -> {
                val renew = body.optString("roomToken").takeIf { it.isNotEmpty() }?.let { tokens[it] }?.takeIf { it.slug == slug }
                val key = body.optString("hostKey")
                val principal = when {
                    renew != null -> renew.principal
                    key.isNotEmpty() && hosts[slug]?.second == key -> hosts[slug]!!.first
                    else -> "g:${++guests}"
                }
                if (bans[slug]?.containsKey(principal) == true) return err(403, "banned")
                if (key.isNotEmpty() && hosts[slug] == null) hosts[slug] = principal to key
                return 200 to issue(slug, principal, body.optString("name").ifEmpty { renew?.name ?: "Guest" })
            }
            "POST" to "create" -> {
                rooms[slug] = body
                val key = body.optString("hostKey").ifEmpty { body.optString("hostToken") }
                if (held == null) {
                    val principal = "g:${++guests}"
                    if (hosts[slug] == null) hosts[slug] = principal to key
                    val t = issue(slug, principal, body.optString("hostName").ifEmpty { body.optString("name").ifEmpty { "Host" } })
                    return 200 to JSONObject().put("ok", true).put("isHost", hosts[slug]?.first == principal)
                        .put("waitingRoom", body.optBoolean("waitingRoom", true)).put("roomToken", t.getString("token"))
                        .put("expiresAt", t.getLong("expiresAt"))
                }
                if (hosts[slug] == null) hosts[slug] = held.principal to key
                return 200 to JSONObject().put("ok", true).put("isHost", hosts[slug]?.first == held.principal)
                    .put("waitingRoom", body.optBoolean("waitingRoom", true))
            }
        }
        if (held == null) return err(401, "missing_token")
        val me = held.principal
        members.getOrPut(slug) { mutableMapOf() }.putIfAbsent(me, (if (me.startsWith("g:")) "guest" else "user") to held.name)
        val isHost = hosts[slug]?.first == me
        return when (method to action) {
            "POST" to "send" -> {
                val text = body.optString("body").trim()
                if (text.isEmpty() && !body.has("attachmentName")) return err(400, "empty_message")
                val msg = JSONObject().put("id", body.optString("id")).put("sender", held.name.ifEmpty { body.optString("sender") })
                    .put("senderId", me).put("senderKind", if (me.startsWith("g:")) "guest" else "user")
                    .put("body", text).put("timestampISO", "12:00").put("createdAt", System.currentTimeMillis()).put("isSystem", false)
                    .put("deliveryStatus", "sent").put("reactions", JSONObject())
                for (k in listOf("replyToId", "replyPreview", "attachmentName", "fileId", "fileSize")) if (body.has(k)) msg.put(k, body.get(k))
                messages.getOrPut(slug) { mutableListOf() } += msg
                receipts.getOrPut(slug) { JSONObject() }.put(msg.optString("id"), "sent")
                200 to JSONObject().put("ok", true).put("message", msg)
            }
            "GET" to "poll" -> 200 to JSONObject().put("ok", true).put("status", "chat").put("activeCallPeers", 0)
                .put("messages", JSONArray(messages[slug].orEmpty())).put("receipts", receipts[slug] ?: JSONObject())
                .put("closed", false).put("isHost", isHost)
            "POST" to "ack" -> {
                val status = body.optString("status", "delivered")
                val ids = body.optJSONArray("messageIds") ?: JSONArray()
                for (i in 0 until ids.length()) receipts.getOrPut(slug) { JSONObject() }.put(ids.getString(i), status)
                200 to JSONObject().put("ok", true).put("status", status).put("purgedCount", 0)
            }
            "POST" to "react" -> {
                val m = messages[slug]?.find { it.optString("id") == body.optString("messageId") } ?: return err(404, "not_found")
                val emoji = body.optString("emoji")
                val list = m.getJSONObject("reactions").optJSONArray(emoji) ?: JSONArray()
                val existing = (0 until list.length()).firstOrNull { list.get(it) == held.name }
                if (existing != null) list.remove(existing) else list.put(held.name)
                m.getJSONObject("reactions").put(emoji, list)
                200 to JSONObject().put("ok", true).put("reactions", m.getJSONObject("reactions"))
            }
            "POST" to "delete-msg" -> {
                messages[slug]?.removeAll { it.optString("id") == body.optString("messageId") }
                200 to JSONObject().put("ok", true)
            }
            "GET" to "members" -> {
                val list = JSONArray()
                members[slug].orEmpty().forEach { (id, v) ->
                    list.put(JSONObject().put("id", id).put("kind", v.first).put("name", v.second).put("isHost", hosts[slug]?.first == id))
                }
                val banned = JSONArray()
                if (isHost) bans[slug].orEmpty().forEach { (id, name) -> banned.put(JSONObject().put("id", id).put("name", name).put("at", 1L)) }
                200 to JSONObject().put("ok", true).put("isHost", isHost).put("hostId", hosts[slug]?.first ?: JSONObject.NULL)
                    .put("members", list).put("bans", banned)
            }
            "POST" to "remove", "POST" to "ban", "POST" to "unban" -> {
                if (!isHost) return err(403, "host_only")
                val target = body.optString("target")
                if (target == me) return err(400, "cannot_target_self")
                when (action) {
                    "unban" -> { bans[slug]?.remove(target) ?: return err(400, "unknown_target"); 200 to JSONObject().put("ok", true) }
                    else -> {
                        val gone = members[slug]?.remove(target) ?: return err(400, "unknown_target")
                        if (action == "remove") 200 to JSONObject().put("ok", true).put("removed", target)
                        else {
                            bans.getOrPut(slug) { mutableMapOf() }[target] = gone.second
                            200 to JSONObject().put("ok", true).put("banned", target).put("waitingRoom", target.startsWith("g:"))
                        }
                    }
                }
            }
            else -> err(404, "not_found")
        }
    }

    companion object {
        /** The call page's globals and functions that the app reads and drives (web/com42-guest names). */
        const val CALL_PAGE = """<!doctype html><html><head><meta charset="utf-8"><title>call</title></head><body>
<div id="lobby">lobby</div><div class="topbar">bar</div>
<script>
var joined=true,isWaiting=false,micMuted=false,camOff=false,screenStream=null,drawMode=false,elapsed=7,facingMode='user',myPeerId='me';
var latestPeers=[{peerId:'me',name:'Me'},{peerId:'p2',name:'Guest Two'}],latestWaiting=[{peerId:'w1',name:'Waiting One'}];
var peers=new Map();
function canModerate(){return true}
function ping(a,q){fetch('/api/test/'+a+(q?'?'+q:''))}
function toggleMic(){micMuted=!micMuted;ping('toggleMic')}
function toggleCam(){camOff=!camOff;ping('toggleCam')}
function switchCamera(){ping('switchCamera')}
function admitGuest(id,allow){latestWaiting=latestWaiting.filter(function(p){return p.peerId!==id});ping('admit','id='+id+'&allow='+allow)}
function admitAllWaiting(){latestWaiting=[];ping('admitAll')}
function moderatePeer(id,action){latestPeers=latestPeers.filter(function(p){return action!=='kick'||p.peerId!==id});ping('moderate','id='+id+'&action='+action)}
function executeLeave(all){joined=false;ping('leave','all='+all)}
window.com42Leave=function(){joined=false;ping('leave','all=false')};
</script></body></html>"""
    }
}
