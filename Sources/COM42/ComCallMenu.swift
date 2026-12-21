import AppKit
import WebKit
import Shared

/// Lives with one WKWebView. Hiding the application never unloads the call.
final class ComCallMenu: NSObject {
    weak var webView: WKWebView?
    private var item: NSStatusItem?
    private var hiddenByCall = false
    private var muted = false
    private var source = ""

    func update(sharing: Bool, source: String, muted: Bool) {
        guard sharing else { remove(); return }
        let unchanged = item != nil && self.muted == muted && self.source == source
        guard !unchanged else { return }
        self.muted = muted
        self.source = source
        if item == nil {
            let status = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
            item = status
            status.button?.target = self
            status.button?.action = #selector(openStatus)
            status.button?.sendAction(on: [.leftMouseUp, .rightMouseUp])
        }
        item?.button?.title = muted ? "● COM42 · M" : "● COM42"
        item?.button?.toolTip = [L("Sharing screen"), source, L("Show Call")].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    func hideCall() {
        guard item?.button != nil, webView?.window != nil else { return }
        hiddenByCall = true
        NSApp.hide(nil)
    }

    @objc private func openStatus() {
        if NSApp.currentEvent?.type != .rightMouseUp, NSApp.isHidden || webView?.window?.isMiniaturized == true {
            restore()
            return
        }
        guard let button = item?.button else { return }
        let menu = NSMenu()
        menu.autoenablesItems = false
        let label = menu.addItem(withTitle: source.isEmpty ? L("Sharing screen") : String(source.prefix(72)), action: nil, keyEquivalent: "")
        label.isEnabled = false
        menu.addItem(.separator())
        func action(_ title: String, _ selector: Selector) {
            menu.addItem(withTitle: title, action: selector, keyEquivalent: "").target = self
        }
        action(L("Show Call"), #selector(restore))
        if !NSApp.isHidden { action(L("Hide Call"), #selector(hideFromMenu)) }
        action(muted ? L("Turn Microphone On") : L("Turn Microphone Off"), #selector(toggleMic))
        action(L("Stop Sharing"), #selector(stop))
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: button.bounds.minY), in: button)
    }

    @objc private func hideFromMenu() { hideCall() }
    @objc private func toggleMic() { webView?.evaluateJavaScript("window.com42ToggleMic()") }
    @objc private func stop() { webView?.evaluateJavaScript("window.com42StopShare()") }

    @objc func restore() {
        hiddenByCall = false
        NSApp.unhide(nil)
        webView?.window?.deminiaturize(nil)
        webView?.window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    func remove() {
        guard let item else { return }
        if hiddenByCall && NSApp.isHidden { restore() }
        hiddenByCall = false
        NSStatusBar.system.removeStatusItem(item)
        self.item = nil
    }
}
