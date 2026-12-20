import AppKit
import Shared

/// `IMG42 --selftest` part: View / Markup / Adjust modes on a real, unshown window (no desktop interaction).
/// Regressions (2026-12-19 polish pass):
/// - a window opened after a session that ended in Adjust (or Markup) started in that mode instead of View;
/// - opening the adjust card widened the window (a 900 pt window became ~1 700 pt: a required constraint kept every
///   dock, even a hidden one, left of the card);
/// - the adjust panel stayed open in Markup mode; Info must stay independent of the modes;
/// - the title bar did not fade with the View dock after the pointer rested, and must not fade with a menu open or
///   outside View mode.
@MainActor enum StageModeSelfTest {
    static func run() -> Int {
        _ = NSApplication.shared
        var failures = 0
        func check(_ ok: Bool, _ name: String) {
            print(ok ? "PASS" : "FAIL", "IMG42 stage modes:", name)
            if !ok { failures += 1 }
        }
        func pump(_ seconds: Double = 0.15, until condition: () -> Bool = { false }) {
            let end = Date().addingTimeInterval(seconds)
            while Date() < end, !condition() { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
        }

        typealias Panels = ImageWindowController.Panels
        check(ImageWindowController.openingPanels([.toolbar, .markup, .adjust, .info, .filmstrip]) == [.toolbar, .info, .filmstrip],
              "opening panels drop Markup and Adjust and keep Info, filmstrip and title bar")

        // The test writes the user's panel and window-frame preferences only temporarily.
        let defaults = UserDefaults.standard
        let keys = ["panels", "NSWindow Frame IMG42.window"]
        let saved = keys.map { defaults.object(forKey: $0) }
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("IMG42-modes-\(UUID().uuidString)")
        defer {
            for (key, value) in zip(keys, saved) {
                if let value { defaults.set(value, forKey: key) } else { defaults.removeObject(forKey: key) }
            }
            try? FileManager.default.removeItem(at: folder)
        }
        let size = CGSize(width: 480, height: 320)
        guard (try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)) != nil,
              let image = ImageLoader.render(size: size, { ctx in
                  ctx.setFillColor(NSColor.systemTeal.cgColor); ctx.fill(CGRect(origin: .zero, size: size))
              }) else { check(false, "fixture image"); return failures }
        let url = folder.appendingPathComponent("modes.png")
        do { try ImageWriter.write(image, to: url, type: "public.png") } catch { check(false, "fixture image written"); return failures }

        // The last session ended in Adjust with Info open.
        defaults.set(Panels([.toolbar, .adjust, .info]).rawValue, forKey: "panels")
        let w = ImageWindowController(urls: [url], start: url)
        guard let window = w.window else { check(false, "window"); return failures }
        pump(5, until: { w.base != nil })
        pump(0.3)
        check(w.base != nil, "fixture loads")
        check(w.stageMode == .view && !w.adjustActive && !w.markupBar.strip.isShown && !w.adjustDock.strip.isShown,
              "a window opens in View mode even when the last session ended in Adjust")
        check(w.inspectorShows !== w.adjustPanel, "the adjust panel is not shown on opening")

        // Info stays open from the last session: it must not widen the window either.
        check(w.inspectorShows === w.infoPanel, "Info keeps the user's last choice")
        let frame = NSRect(x: 80, y: 80, width: 900, height: 600)
        window.setFrame(frame, display: false)
        func sameSize(_ name: String) {
            window.layoutIfNeeded(); pump(); window.layoutIfNeeded()
            check(window.frame.size == frame.size, name + " (\(Int(window.frame.width))×\(Int(window.frame.height)), was \(Int(frame.width))×\(Int(frame.height)))")
        }

        sameSize("an open Info card keeps the window size")
        w.toggleInfoAction(nil)
        sameSize("closing Info keeps the window size")
        w.setStageMode(.adjust)
        check(w.stageMode == .adjust && w.inspectorShows === w.adjustPanel && w.adjustDock.strip.isShown, "Adjust shows its panel and dock")
        sameSize("opening the Adjust panel keeps the window size")
        w.toggleAdjustAction(nil)
        check(w.stageMode == .view && w.inspectorShows == nil, "Adjust Colour toggles Adjust mode off again")
        sameSize("closing the Adjust panel keeps the window size")
        w.toggleAdjustAction(nil)
        sameSize("Adjust Colour from the menu keeps the window size")

        w.setStageMode(.markup)
        check(w.stageMode == .markup && w.markupBar.strip.isShown, "Markup mode shows its dock")
        check(w.inspectorShows !== w.adjustPanel && !w.adjustActive && !w.adjustDock.strip.isShown, "switching to Markup hides the adjust panel and dock")
        sameSize("Markup keeps the window size")
        w.toggleInfoAction(nil)
        check(w.inspectorShows === w.infoPanel && w.stageMode == .markup, "Info opens over Markup without changing the mode")
        sameSize("Info over Markup keeps the window size")
        w.toggleAdjustAction(nil)
        check(w.stageMode == .adjust && !w.markupBar.strip.isShown && w.inspectorShows === w.adjustPanel, "Adjust from Markup ends Markup")
        w.toggleInfoAction(nil)
        check(w.stageMode == .adjust && w.inspectorShows === w.infoPanel && w.adjustDock.strip.isShown, "Info is independent: it opens in Adjust mode")
        w.toggleInfoAction(nil)
        check(w.stageMode == .adjust && w.inspectorShows === w.adjustPanel, "closing Info in Adjust mode brings the adjust panel back")
        w.setPanels([.toolbar, .markup, .adjust], remember: false)
        check(!(w.markupBar.strip.isShown && w.inspectorShows === w.adjustPanel), "Markup and the adjust panel never show together")
        w.setStageMode(.view)
        check(w.stageMode == .view && w.inspectorShows !== w.adjustPanel && !w.markupBar.strip.isShown, "View mode closes both modes' tools")
        sameSize("returning to View keeps the window size")

        // Title bar auto-hide (View mode only, never with a menu open).
        if w.inspectorShows != nil { w.toggleInfoAction(nil) }
        let hud = w.photoHUD
        hud.wake(); hud.idleTimeout(); pump(0.5)
        check(hud.chromeHidden && (hud.titleBarView?.alphaValue ?? 1) < 0.01 && hud.dock.alphaValue < 0.01,
              "View mode fades the title bar and dock after the pointer rests")
        hud.wake(); pump(0.4)
        check(!hud.chromeHidden && hud.titleBarView?.alphaValue == 1, "pointer movement brings the title bar back")
        hud.menuTracking(true); hud.idleTimeout(); pump(0.4)
        check(!hud.chromeHidden && hud.titleBarView?.alphaValue == 1, "an open menu keeps the title bar")
        hud.menuTracking(false)
        hud.idleTimeout(); pump(0.4)
        w.setStageMode(.markup); pump(0.2)
        check(!hud.chromeHidden && hud.titleBarView?.alphaValue == 1, "leaving View mode restores the title bar")
        hud.idleTimeout(); pump(0.4)
        check(!hud.chromeHidden && hud.titleBarView?.alphaValue == 1, "the title bar never fades in Markup")
        w.setStageMode(.view)

        window.orderOut(nil)
        w.close()
        print("IMG42 stage mode regressions: \(failures) failures")
        return failures
    }
}
