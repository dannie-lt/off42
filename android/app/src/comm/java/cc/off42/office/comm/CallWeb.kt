package cc.off42.office.comm

import android.Manifest
import android.annotation.SuppressLint
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.webkit.JavascriptInterface
import android.webkit.PermissionRequest
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.ui.draw.clip
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import cc.off42.office.R
import cc.off42.office.ui.KitSheet
import cc.off42.office.ui.KitSheetRow
import cc.off42.office.ui.SuiteIcons
import kotlinx.coroutines.delay
import org.json.JSONObject

/** The call page's state, read twice a second (globals of web/com42-guest; the same script as the iPhone app). */
data class CallSnapshot(val joined: Boolean, val waiting: Boolean, val muted: Boolean, val camOff: Boolean, val host: Boolean,
                        val elapsed: Long, val peers: List<CallPeer>, val waitingList: List<CallPeer>) {
    companion object {
        fun parse(json: String): CallSnapshot? = runCatching {
            val o = JSONObject(json)
            if (o.has("error")) return null
            fun peers(key: String) = o.optJSONArray(key)?.let { a ->
                (0 until a.length()).map { i -> a.getJSONObject(i).let { p ->
                    CallPeer(p.optString("id"), p.optString("name"), p.optBoolean("mic", true), p.optBoolean("cam", true), p.optBoolean("me")) } }
            }.orEmpty()
            CallSnapshot(o.optBoolean("joined"), o.optBoolean("waiting"), o.optBoolean("muted"), o.optBoolean("camOff"), o.optBoolean("host"),
                o.optLong("elapsed"), peers("peers"), peers("waitingList"))
        }.getOrNull()
    }
}

data class CallPeer(val id: String, val name: String, val mic: Boolean, val cam: Boolean, val me: Boolean)

object CallPage {
    /** Hides the page's own bars, dock, panels and modals: the native controls below replace them. */
    const val STYLE = "(function(){if(document.getElementById('com42-native'))return;var s=document.createElement('style');s.id='com42-native';s.textContent=" +
        "'.topbar,#hudDock,#edgeTab,#mutedCorner,#drawBar,.stage-banners,#toast,#waitingModal,#leaveModal,#shareModal,#chatPanel," +
        "#pipRestoreBtn,#acousticSpatialHint,.collapse-pill-btn,#endedModal,#lobby,.pip-hide-btn,.tile-expand{display:none!important}" +
        "html,body{background:#000!important;overscroll-behavior:none}#annotateCanvas.drawing{touch-action:none}';" +
        "(document.head||document.documentElement).appendChild(s);})();"

    /** The page posts to `window.webkit.messageHandlers.com42` (the iPhone bridge); on Android that is this shim. */
    const val BRIDGE = "(function(){if(window.webkit&&window.webkit.messageHandlers)return;window.webkit={messageHandlers:{com42:{postMessage:" +
        "function(m){try{Com42Android.post(JSON.stringify(m));}catch(e){}}}}};})();"

    const val SNAPSHOT = "(function(){try{return JSON.stringify({joined:joined,waiting:isWaiting,muted:micMuted,camOff:camOff," +
        "host:canModerate(),elapsed:elapsed," +
        "peers:latestPeers.map(function(p){return {id:p.peerId,name:p.name,mic:!p.micMuted,cam:!p.camOff,me:p.peerId===myPeerId};})," +
        "waitingList:latestWaiting.map(function(p){return {id:p.peerId,name:p.name};})});}catch(e){return JSON.stringify({error:String(e)});}})()"

    fun quoted(s: String): String = JSONObject.quote(s)

    /** Hides and mutes the tiles of blocked people (the iPhone app's screening script). */
    fun screening(ids: List<String>): String = "(function(b){try{peers.forEach(function(e,id){var hide=b.indexOf(id)>=0;if(!hide&&!e.com42Hidden)return;" +
        "e.com42Hidden=hide;e.tileEl.style.display=hide?'none':'';e.videoEl.muted=hide;" +
        "var s=e.videoEl.srcObject;if(s&&s.getTracks)s.getTracks().forEach(function(t){t.enabled=!hide;});});}catch(x){}})(" +
        ids.joinToString(",", "[", "]") { quoted(it) } + ")"

    /** The camera and microphone go to the page only on the relay's own origin, after Android granted them to the app. */
    fun mayGrant(origin: Uri?, base: String): Boolean {
        val host = Uri.parse(base).host ?: return false
        return origin != null && origin.host == host && (origin.scheme == "https" || origin.host == "127.0.0.1" || origin.host == "localhost")
    }
}

/**
 * The call: the relay's call page in a WebView (camera and microphone granted after Android grants them), with
 * native controls for microphone, camera, flip, participants (Remove from Call for the host, Let In) and leave.
 */
@SuppressLint("SetJavaScriptEnabled")
@Composable
fun CallWebScreen(model: CallsModel, call: ActiveCall) {
    val context = LocalContext.current
    val resources = androidx.compose.ui.platform.LocalResources.current
    var web by remember { mutableStateOf<WebView?>(null) }
    var snapshot by remember { mutableStateOf<CallSnapshot?>(null) }
    var people by remember { mutableStateOf(false) }
    var leave by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf<CallPeer?>(null) }
    var pendingRequest by remember { mutableStateOf<PermissionRequest?>(null) }
    val base = remember { runCatching { Comm.calls.config().publicBaseUrl }.getOrDefault("") }
    val wanted = if (call.audioOnly) arrayOf(Manifest.permission.RECORD_AUDIO) else arrayOf(Manifest.permission.RECORD_AUDIO, Manifest.permission.CAMERA)
    val media = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { granted ->
        val request = pendingRequest ?: return@rememberLauncherForActivityResult
        pendingRequest = null
        val allowed = request.resources.filter {
            (it == PermissionRequest.RESOURCE_AUDIO_CAPTURE && granted[Manifest.permission.RECORD_AUDIO] != false &&
                ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) ||
                (it == PermissionRequest.RESOURCE_VIDEO_CAPTURE &&
                    ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED)
        }
        if (allowed.isEmpty()) {
            request.deny()
            model.toast = resources.getString(R.string.com_mic_unavailable)
        } else request.grant(allowed.toTypedArray())
    }
    fun js(code: String) = web?.evaluateJavascript("try{$code}catch(e){}", null)
    BackHandler { leave = true }
    LaunchedEffect(web) {
        var wasJoined = false
        while (web != null) {
            web?.evaluateJavascript(CallPage.SNAPSHOT) { raw ->
                val text = runCatching { JSONObject("{\"v\":$raw}").getString("v") }.getOrNull() ?: return@evaluateJavascript
                val snap = CallSnapshot.parse(text) ?: return@evaluateJavascript
                snapshot = snap
                if (snap.joined) wasJoined = true
            }
            val ids = model.blockedIds()
            if (ids.isNotEmpty()) web?.evaluateJavascript(CallPage.screening(ids), null)
            delay(500)
        }
        wasJoined.hashCode()
    }
    DisposableEffect(Unit) {
        onDispose {
            web?.evaluateJavascript("try{if(joined)window.com42Leave()}catch(e){}", null)
            web?.destroy()
        }
    }
    Box(Modifier.fillMaxSize().background(Color.Black).testTag("call-screen")) {
        AndroidView(factory = { ctx ->
            WebView(ctx).apply {
                settings.javaScriptEnabled = true
                settings.domStorageEnabled = true
                settings.mediaPlaybackRequiresUserGesture = false
                settings.allowFileAccess = false
                settings.allowContentAccess = false
                setBackgroundColor(android.graphics.Color.BLACK)
                addJavascriptInterface(object {
                    @JavascriptInterface
                    fun post(json: String) {
                        val type = runCatching { JSONObject(json).optString("type") }.getOrDefault("")
                        if (type == "call_ended") post { model.endCall() }
                    }
                }, "Com42Android")
                webViewClient = object : WebViewClient() {
                    override fun onPageStarted(view: WebView, url: String?, favicon: android.graphics.Bitmap?) {
                        view.evaluateJavascript(CallPage.BRIDGE, null)
                    }
                    override fun onPageFinished(view: WebView, url: String?) {
                        view.evaluateJavascript(CallPage.BRIDGE, null)
                        view.evaluateJavascript(CallPage.STYLE, null)
                    }
                    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                        val host = Uri.parse(base).host
                        if (request.url.host == host) return false
                        openExternal(context, Intent(Intent.ACTION_VIEW, request.url))
                        return true
                    }
                }
                webChromeClient = object : WebChromeClient() {
                    override fun onPermissionRequest(request: PermissionRequest) {
                        post {
                            if (!CallPage.mayGrant(request.origin, base)) { request.deny(); return@post }
                            pendingRequest = request
                            media.launch(wanted)
                        }
                    }
                }
                loadUrl(call.url)
                web = this
            }
        }, modifier = Modifier.fillMaxSize().statusBarsPadding().testTag("call-web"))
        val s = snapshot
        Column(Modifier.align(Alignment.TopStart).statusBarsPadding().padding(16.dp)) {
            Text(call.title, color = Color.White, fontSize = 17.sp)
            val status = when {
                s == null -> stringResource(R.string.com_connecting)
                s.waiting -> stringResource(R.string.com_waiting_host)
                s.peers.count { !it.me } == 0 -> stringResource(R.string.com_waiting_for_others)
                else -> "%d:%02d".format(s.elapsed / 60, s.elapsed % 60)
            }
            Text(status, color = Color.White.copy(alpha = 0.75f), fontSize = 13.sp, modifier = Modifier.testTag("call-status"))
            if (s != null && s.host && s.waitingList.isNotEmpty()) {
                Text(if (s.waitingList.size == 1) stringResource(R.string.com_guest_waiting, s.waitingList[0].name)
                    else stringResource(R.string.com_guests_waiting, s.waitingList.size.toLong()), color = Color.White, fontSize = 13.sp,
                    modifier = Modifier.clickable { people = true }.padding(top = 6.dp).testTag("call-waiting"))
            }
        }
        Row(Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(bottom = 24.dp),
            horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            CallButton(if (s?.muted == true) "xCircle" else "wave", stringResource(if (s?.muted == true) R.string.com_unmute else R.string.com_mute), "call-mic") { js("toggleMic()") }
            if (!call.audioOnly) {
                CallButton(if (s?.camOff == true) "eyeOff" else "camera", stringResource(if (s?.camOff == true) R.string.com_camera_off else R.string.com_camera_on), "call-camera") { js("toggleCam()") }
                CallButton("refresh", stringResource(R.string.com_flip), "call-flip") { js("switchCamera()") }
            }
            CallButton("person", stringResource(R.string.com_participants), "call-people") { people = true }
            CallButton("phone", stringResource(R.string.com_leave_call), "call-leave", danger = true) { leave = true }
        }
    }
    if (people) KitSheet(stringResource(R.string.com_participants), "call-people-sheet", { people = false }) {
        val s = snapshot
        s?.waitingList?.forEach { w ->
            KitSheetRow("person", w.name, "call-waiting-${w.id}", subtitle = stringResource(R.string.com_waiting_to_join), trailing = {
                Row {
                    TextButton({ js("admitGuest(${CallPage.quoted(w.id)},true,false)") }, Modifier.testTag("call-admit-${w.id}")) { Text(stringResource(R.string.com_admit)) }
                    TextButton({ js("admitGuest(${CallPage.quoted(w.id)},false,false)") }) { Text(stringResource(R.string.com_decline)) }
                }
            }) {}
        }
        if ((s?.waitingList?.size ?: 0) > 1) KitSheetRow("check", stringResource(R.string.com_admit_all), "call-admit-all") { js("admitAllWaiting()") }
        s?.peers?.forEach { p ->
            KitSheetRow(if (p.mic) "wave" else "xCircle", if (p.me) stringResource(R.string.com_you_name, p.name) else p.name, "call-peer-${p.id}",
                trailing = if (s.host && !p.me) ({
                    Row {
                        TextButton({ js("moderatePeer(${CallPage.quoted(p.id)},'force_mute')") }) { Text(stringResource(R.string.com_mute)) }
                        TextButton({ removing = p }, Modifier.testTag("call-remove-${p.id}")) { Text(stringResource(R.string.com_remove), color = Color(0xFFE5484D)) }
                    }
                }) else null) {}
        }
        KitSheetRow("link", stringResource(R.string.com_copy_link), "call-copy-link") {
            model.inviteLink(call.roomId)?.let { model.copy(it); model.toast = resources.getString(R.string.com_link_copied, it) }
        }
    }
    removing?.let { p ->
        AlertDialog(onDismissRequest = { removing = null }, title = { Text(stringResource(R.string.com_remove_title, p.name)) },
            text = { Text(stringResource(R.string.com_remove_detail)) },
            confirmButton = { TextButton({
                js("moderatePeer(${CallPage.quoted(p.id)},'kick')")
                model.toast = resources.getString(R.string.com_removed_toast, p.name)
                removing = null
            }, Modifier.testTag("call-remove-confirm")) { Text(stringResource(R.string.com_remove_from_call)) } },
            dismissButton = { TextButton({ removing = null }) { Text(stringResource(R.string.cancel)) } })
    }
    if (leave) AlertDialog(onDismissRequest = { leave = false }, title = { Text(stringResource(R.string.com_leave_title)) },
        confirmButton = { TextButton({ leave = false; js("executeLeave(false)"); model.endCall() }, Modifier.testTag("call-leave-confirm")) { Text(stringResource(R.string.com_leave_call)) } },
        dismissButton = {
            Row {
                if (snapshot?.host == true) TextButton({ leave = false; js("executeLeave(true)"); model.endCall() }, Modifier.testTag("call-end-all")) { Text(stringResource(R.string.com_end_for_all)) }
                TextButton({ leave = false }) { Text(stringResource(R.string.cancel)) }
            }
        })
}

@Composable
private fun CallButton(icon: String, label: String, tag: String, danger: Boolean = false, onClick: () -> Unit) {
    Box(Modifier.size(56.dp).clip(CircleShape).background(if (danger) Color(0xFFE5484D) else Color.White.copy(alpha = 0.18f))
        .clickable(onClick = onClick).semantics { contentDescription = label }.testTag(tag), contentAlignment = Alignment.Center) {
        Icon(SuiteIcons.named(icon), null, Modifier.size(26.dp), tint = Color.White)
    }
}
