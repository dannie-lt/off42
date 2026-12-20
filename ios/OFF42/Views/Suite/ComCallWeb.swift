import AVFoundation
import AVKit
import SwiftUI
import UIKit
import WebKit

/// The call itself: the relay's call page (https://com.off42.cc/join/<slug>?autojoin=1, the page the Mac's CallWebView
/// loads) in a WKWebView that WebRTC runs in, configured like the Mac (media without a user gesture, camera and
/// microphone granted to the page once iOS has granted them to the app) plus what iOS needs (inline playback,
/// picture in picture). The page's own Russian-only controls are hidden; the native Apple controls drive the page
/// through its functions (toggleMic, toggleCam, switchCamera, toggleDraw, setDrawColor, clearAnnotations, admitGuest,
/// executeLeave) and read its state twice a second.
final class ComCallWebController: NSObject, WKUIDelegate, WKScriptMessageHandler, WKNavigationDelegate, UIGestureRecognizerDelegate {
    private(set) var webView: WKWebView?
    private var pollTimer: Timer?
    private var sampleTimer: Timer?
    private(set) var loadedURL: URL?
    var onTap: (() -> Void)?

    /// Hides the page's own top bar, dock, side panel, banners and modals (the native HUD replaces them) and lets
    /// annotation strokes use the finger or Apple Pencil without scrolling the page.
    static let pageStyle = """
    (function(){var s=document.createElement('style');s.id='com42-native';s.textContent=\
    '.topbar,#hudDock,#edgeTab,#mutedCorner,#drawBar,.stage-banners,#toast,#waitingModal,#leaveModal,#shareModal,#chatPanel,\
    #pipRestoreBtn,#acousticSpatialHint,.collapse-pill-btn,#endedModal,#lobby,.pip-hide-btn,.tile-expand{display:none!important}\
    html,body{background:#000!important;overscroll-behavior:none}#annotateCanvas.drawing{touch-action:none}';\
    (document.head||document.documentElement).appendChild(s);})();
    """

    /// The page's state as JSON (globals of the call page; see web/com42-guest/index.html).
    static let snapshotScript = """
    (function(){try{return JSON.stringify({joined:joined,waiting:isWaiting,muted:micMuted,camOff:camOff,sharing:!!screenStream,\
    canShare:!!(navigator.mediaDevices&&navigator.mediaDevices.getDisplayMedia),drawMode:drawMode,canDraw:!!getSharedScreenTile(),\
    host:canModerate(),elapsed:elapsed,facing:facingMode,hasRemoteVideo:!!document.querySelector('.tile.remote video'),\
    peers:latestPeers.map(function(p){return {id:p.peerId,name:p.name,mic:!p.micMuted,cam:!p.camOff,screen:!!p.sharingScreen,me:p.peerId===myPeerId};}),\
    waitingList:latestWaiting.map(function(p){return {id:p.peerId,name:p.name};})});}catch(e){return JSON.stringify({error:String(e)});}})()
    """

    /// The page style, and the account token as `window.COM42_BEARER` (read by the page before its first request).
    static func installScripts(in ucc: WKUserContentController, bearer: String?) {
        ucc.removeAllUserScripts()
        ucc.addUserScript(WKUserScript(source: pageStyle, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
        if let bearer, !bearer.isEmpty {
            ucc.addUserScript(WKUserScript(source: bearerScript(bearer), injectionTime: .atDocumentStart, forMainFrameOnly: true))
        }
    }

    static func installScripts(in wv: WKWebView, bearer: String?) {
        installScripts(in: wv.configuration.userContentController, bearer: bearer)
    }

    static func bearerScript(_ token: String) -> String { "window.COM42_BEARER=\(quoted(token));" }

    func makeWebView() -> WKWebView {
        if let webView { return webView }
        let cfg = WKWebViewConfiguration()
        cfg.allowsInlineMediaPlayback = true
        cfg.allowsPictureInPictureMediaPlayback = true
        cfg.mediaTypesRequiringUserActionForPlayback = []
        cfg.preferences.isElementFullscreenEnabled = true
        cfg.userContentController.add(WeakHandler(self), name: "com42")
        Self.installScripts(in: cfg.userContentController, bearer: nil)
        let wv = WKWebView(frame: .zero, configuration: cfg)
        wv.uiDelegate = self
        wv.navigationDelegate = self
        wv.isOpaque = false
        wv.backgroundColor = .black
        wv.scrollView.backgroundColor = .black
        wv.scrollView.isScrollEnabled = false
        wv.scrollView.bounces = false
        wv.scrollView.contentInsetAdjustmentBehavior = .never
        wv.accessibilityIdentifier = "com-call-stage"
        #if DEBUG
        if #available(iOS 16.4, *) { wv.isInspectable = true }
        #endif
        let tap = UITapGestureRecognizer(target: self, action: #selector(stageTapped))
        tap.cancelsTouchesInView = false
        tap.delegate = self
        wv.addGestureRecognizer(tap)
        webView = wv
        return wv
    }

    @objc private func stageTapped() {
        if !ComAppState.shared.call.drawMode { onTap?() }
    }

    func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }

    // MARK: Lifecycle

    func start(room: ComRoom, audioOnly: Bool, callingName: String?) {
        let wv = makeWebView()
        configureAudioSession(video: !audioOnly)
        if ComEnvironment.isOffline {
            // Sample runs stay offline: a dark stage, the user alone, the native controls working on local state.
            loadedURL = nil
            wv.loadHTMLString("<html><body style='background:#000'></body></html>", baseURL: nil)
            startSampleCall(audioOnly: audioOnly)
            return
        }
        guard let url = ComStore.shared.embedCallURL(for: room, audioOnly: audioOnly, callingName: callingName,
                                                     roomToken: ComRelayClient.shared.cachedRoomToken(for: room.slug)) else { return }
        loadedURL = url
        // Signed in, the page exchanges the account's access token for its room token (so a direct-message room, open
        // only to its two accounts, admits the call); otherwise it uses the host key or joins as a guest.
        ComAccount.shared.withFreshToken { [weak self] token in
            guard let self, self.webView === wv, self.loadedURL == url else { return }
            Self.installScripts(in: wv, bearer: token)
            wv.load(URLRequest(url: url))
        }
        pollTimer?.invalidate()
        pollTimer = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in self?.pollState() }
    }

    func stop() {
        pollTimer?.invalidate()
        pollTimer = nil
        sampleTimer?.invalidate()
        sampleTimer = nil
        if let wv = webView {
            if loadedURL != nil { wv.evaluateJavaScript("try{if(joined)window.com42Leave()}catch(e){}") }
            wv.stopLoading()
            wv.loadHTMLString("", baseURL: nil)
        }
        loadedURL = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    func leave(endForAll: Bool) {
        if ComEnvironment.isOffline {
            DispatchQueue.main.async { ComAppState.shared.endCall(sendCancel: false) }
            return
        }
        js("executeLeave(\(endForAll ? "true" : "false"))")
    }

    private func configureAudioSession(video: Bool) {
        // WebKit plays call audio through the app's session: voice chat routing, the loudspeaker for video calls.
        let session = AVAudioSession.sharedInstance()
        try? session.setCategory(.playAndRecord, mode: video ? .videoChat : .voiceChat,
                                 options: [.allowBluetooth, .allowBluetoothA2DP, .defaultToSpeaker])
        try? session.setActive(true)
    }

    // MARK: Native → page

    func js(_ code: String) {
        guard let wv = webView, loadedURL != nil else { return }
        wv.evaluateJavaScript("try{\(code)}catch(e){}") { _, _ in }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { [weak self] in self?.pollState() }
    }

    func toggleMic() {
        if sampleTimer != nil { ComAppState.shared.call.muted.toggle(); syncSampleSelf(); return }
        js("toggleMic()")
    }

    func toggleCam() {
        if sampleTimer != nil { ComAppState.shared.call.camOff.toggle(); syncSampleSelf(); return }
        js("toggleCam()")
    }

    func flipCamera() {
        if sampleTimer != nil { ComAppState.shared.call.facingUser.toggle(); return }
        js("switchCamera()")
    }

    func toggleScreenShare() { js("screenStream?stopScreenShare():startScreenShare('monitor')") }
    func toggleDraw() { js("toggleDraw()") }
    func setDrawColor(_ hex: String) { js("setDrawColor('\(hex)',null)") }
    func clearDrawing() { js("clearAnnotations()") }
    func admit(_ peerId: String, allow: Bool) { js("admitGuest(\(Self.quoted(peerId)),\(allow ? "true" : "false"),false)") }
    func admitAll() { js("admitAllWaiting()") }
    func moderate(_ peerId: String, action: String) { js("moderatePeer(\(Self.quoted(peerId)),\(Self.quoted(action)))") }

    /// Blocked participants: their tiles hidden and their tracks silenced on this device (ComSafety.swift).
    func screenBlocked() {
        guard let wv = webView, loadedURL != nil else { return }
        let ids = ComBlockList.shared.people.map(\.id).filter { !$0.hasPrefix("name:") }
        wv.evaluateJavaScript(ComCallScreening.pageScript(blockedIds: ids)) { _, _ in }
    }

    /// Picture in picture for the main remote video (WebKit allows it for inline video on iPhone and iPad).
    func togglePictureInPicture() {
        js("""
        var v=document.querySelector('.tile.remote video')||document.getElementById('localVideo');\
        if(v&&v.webkitSupportsPresentationMode&&v.webkitSupportsPresentationMode('picture-in-picture')){\
        v.webkitSetPresentationMode(v.webkitPresentationMode==='picture-in-picture'?'inline':'picture-in-picture');}
        """)
    }

    static func quoted(_ s: String) -> String {
        let data = (try? JSONSerialization.data(withJSONObject: [s])) ?? Data("[\"\"]".utf8)
        return String(String(decoding: data, as: UTF8.self).dropFirst().dropLast())
    }

    // MARK: Page → native

    private func pollState() {
        guard let wv = webView, loadedURL != nil else { return }
        wv.evaluateJavaScript(Self.snapshotScript) { result, _ in
            guard let json = result as? String, let snap = ComCallSnapshot.parse(json) else { return }
            let state = ComAppState.shared
            if state.call != snap { state.call = snap }
            if snap.others.count > 0 { state.activeOutgoingCallId = nil }
        }
        if !ComBlockList.shared.people.isEmpty { screenBlocked() }
    }

    func userContentController(_ ucc: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let dict = message.body as? [String: Any], let type = dict["type"] as? String else { return }
        DispatchQueue.main.async {
            switch type {
            case "call_ended":
                if ComAppState.shared.callRoom != nil { ComAppState.shared.endCall(sendCancel: true) }
            case "collapse_capsule":
                ComAppState.shared.callCollapsed = true
            default:
                self.pollState()
            }
        }
    }

    // MARK: Permissions and navigation

    /// The page may use the camera and microphone once iOS has granted them to COM42 (the system asks once).
    func webView(_ webView: WKWebView, requestMediaCapturePermissionFor origin: WKSecurityOrigin, initiatedByFrame frame: WKFrameInfo,
                 type: WKMediaCaptureType, decisionHandler: @escaping (WKPermissionDecision) -> Void) {
        let base = URL(string: ComStore.shared.config.publicBaseURL)?.host
        decisionHandler(origin.host == base ? .grant : .prompt)
    }

    /// Links the page opens in a new window go to Safari; the call page itself stays on the relay.
    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for navigationAction: WKNavigationAction,
                 windowFeatures: WKWindowFeatures) -> WKWebView? {
        if let url = navigationAction.request.url { UIApplication.shared.open(url) }
        return nil
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { loadFailed(error) }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { loadFailed(error) }

    private func loadFailed(_ error: Error) {
        guard loadedURL != nil, (error as NSError).code != NSURLErrorCancelled else { return }
        DispatchQueue.main.async {
            ComAppState.shared.showToast(tr("com_call_unreachable"))
            ComAppState.shared.endCall(sendCancel: false)
        }
    }

    // MARK: Sample call (offline)

    private func startSampleCall(audioOnly: Bool) {
        let state = ComAppState.shared
        state.call = ComCallSnapshot(joined: true, muted: false, camOff: audioOnly)
        syncSampleSelf()
        sampleTimer?.invalidate()
        sampleTimer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { _ in state.call.elapsed += 1 }
    }

    private func syncSampleSelf() {
        let state = ComAppState.shared
        state.call.peers = [ComCallPeer(id: "me", name: state.displayName, mic: !state.call.muted, cam: !state.call.camOff, screen: false, me: true)]
    }
}

/// WKUserContentController retains its handlers; this breaks the cycle.
private final class WeakHandler: NSObject, WKScriptMessageHandler {
    weak var target: WKScriptMessageHandler?
    init(_ target: WKScriptMessageHandler) { self.target = target }
    func userContentController(_ ucc: WKUserContentController, didReceive message: WKScriptMessage) {
        target?.userContentController(ucc, didReceive: message)
    }
}

/// The call page's web view, kept alive by the controller while the call is minimised (audio never drops).
struct ComCallWebStage: UIViewRepresentable {
    let controller: ComCallWebController

    func makeUIView(context: Context) -> UIView {
        let host = UIView()
        host.backgroundColor = .black
        let wv = controller.makeWebView()
        wv.removeFromSuperview()
        wv.frame = host.bounds
        wv.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        host.addSubview(wv)
        return host
    }

    func updateUIView(_ uiView: UIView, context: Context) {
        let wv = controller.makeWebView()
        if wv.superview !== uiView {
            wv.removeFromSuperview()
            wv.frame = uiView.bounds
            uiView.addSubview(wv)
        }
    }
}

/// The system audio route button (speaker, receiver, AirPods, AirPlay) in the call's round button.
struct ComRoutePicker: UIViewRepresentable {
    func makeUIView(context: Context) -> AVRoutePickerView {
        let v = AVRoutePickerView()
        v.tintColor = .white
        v.activeTintColor = .white
        v.prioritizesVideoDevices = false
        v.backgroundColor = .clear
        v.accessibilityIdentifier = "com-call-route"
        v.accessibilityLabel = tr("com_audio_route")
        return v
    }

    func updateUIView(_ uiView: AVRoutePickerView, context: Context) {}
}
