import AppKit
import Shared

/// Layout regressions of the Apple-design polish pass (2026-12-19): the page fits above the dock, the page strip
/// sits right of the stage with a source-list selection, messages are a small fading card, and the empty stage
/// does not repeat the dock's actions. Run from `--audit core` and, without driving the desktop, from a snapshot
/// launch with `K42_STAGE_AUDIT=1` (prints the same PASS/FAIL lines).
extension ScanWindowController {
    @MainActor func auditStage() async -> (passed: Int, failed: Int) {
        guard let window else { return (0, 1) }
        var passed = 0, failed = 0
        func check(_ ok: Bool, _ name: String) {
            if ok { passed += 1 } else { failed += 1 }
            print(ok ? "PASS" : "FAIL", "SCN42 stage:", name)
        }
        func views(_ v: NSView) -> [NSView] { [v] + v.subviews.flatMap(views) }
        window.layoutIfNeeded()
        _ = await UITest.wait({ self.dock.dock?.window != nil }, seconds: 3)

        let wasDirty = doc.isDirty
        func setPages(_ list: [ScanPage]) {
            doc.setOrder(list, name: "Stage audit"); doc.undo.removeAllActions(); doc.markSaved(revision: doc.revision)
        }
        // Empty stage: explanation only, no second set of Scan/iPhone/Import buttons; page tools hidden in the dock.
        let savedPages = pages
        let stage = preview.view.convert(preview.view.bounds, to: nil)
        if !pages.isEmpty { setPages([]) }
        updateStatus()
        check(views(preview.empty).allSatisfy { !($0 is NSButton) }, "empty stage repeats none of the dock's buttons")
        check(!views(preview.view).contains { $0.identifier?.rawValue == "SCN42.emptyScan" }, "no Scan pill in the empty stage")
        if !canScan && !isScanning {
            check(!dockScanButton.showsTitle && dockScanButton.intrinsicContentSize.width <= 46 && !(dockScanButton.toolTip ?? "").isEmpty,
                  "an unusable Scan button shows no label and explains why in its tooltip")
        }
        if let floating = dock.dock {
            let pageTools = views(floating).compactMap { $0 as? StripButton }.filter { $0.action == Cmd.rotateRight.action || $0.action == Cmd.deletePage.action }
            check(!pageTools.isEmpty && pageTools.allSatisfy { $0.isHiddenOrHasHiddenAncestor }, "page tools stay out of the dock while there are no pages")
        }

        // A page at Fit sits wholly above the dock.
        guard let tall = Bitmap(width: 600, height: 900, channels: 1, fill: 230).cgImage(),
              let wide = Bitmap(width: 900, height: 600, channels: 1, fill: 200).cgImage() else { return (passed, failed + 1) }
        func fixture(_ image: CGImage) -> ScanPage { ScanPage(base: image, image: image, dpi: 100, options: settings.processing, report: ProcessReport()) }
        setPages(savedPages.count >= 2 ? savedPages : [fixture(tall), fixture(wide)])
        pageList.select([0]); showingGlass = false; refreshPreview(); updateStatus()
        preview.zoomToFit(); preview.scroll.magnification = 1
        window.layoutIfNeeded(); preview.view.layoutSubtreeIfNeeded()
        if let floating = dock.dock, !floating.isHidden, floating.window === window {
            check(views(floating).compactMap { $0 as? StripButton }.filter { $0.action == Cmd.rotateRight.action }.allSatisfy { !$0.isHiddenOrHasHiddenAncestor },
                  "page tools return to the dock with pages")
            let dockFrame = floating.convert(floating.bounds, to: nil)
            let pageFrame = preview.canvas.convert(preview.canvas.bounds, to: nil)
            let visible = preview.scroll.convert(preview.scroll.bounds, to: nil)
            check(!pageFrame.isEmpty && !pageFrame.intersects(dockFrame), "the page at Fit does not lie under the dock")
            check(!visible.intersects(dockFrame), "the scrolling stage ends above the dock")
            check(preview.bottomInset >= floating.frame.height + 12, "stage keeps the dock's height plus margins free")
            check(abs(dockFrame.midX - stage.midX) < 2 && dockFrame.minX >= stage.minX && dockFrame.maxX <= stage.maxX,
                  "the dock is centred on the stage, clear of the page strip")
        } else { check(false, "the dock floats over the stage") }

        // Page strip: right of the stage, source-list selection with a rounded accent outline.
        let strip = pageList.view.convert(pageList.view.bounds, to: nil)
        if !sidebarItem.isCollapsed { check(strip.minX >= stage.maxX - 1, "page strip sits right of the stage (canvas marker 3)") }
        pageList.select([1])
        pageList.table.layoutSubtreeIfNeeded()
        let selectedRow = pageList.table.rowView(atRow: 1, makeIfNecessary: true) as? PageRowView
        let otherRow = pageList.table.rowView(atRow: 0, makeIfNecessary: true) as? PageRowView
        check(selectedRow?.isSelected == true && otherRow?.isSelected == false && pageList.selection == [1], "strip selection follows the selected page")
        check(PageRowView.selectionRadius == 10 && (selectedRow.map { $0.selectionRect.width < $0.bounds.width } ?? false),
              "selection is a radius-10 rounded rectangle inset from the strip edges")
        check(preview.canvas.image === pages[1].image, "selecting in the strip shows that page on the stage")

        // Messages: a card under the title bar, not a full-width bar; confirmations fade, actions stay.
        let lifetime = banner.lifetime
        banner.lifetime = 0.3
        banner.show(.success, "Audit")
        window.layoutIfNeeded()
        let card = banner.convert(banner.bounds, to: nil)
        check(!banner.isHidden && banner.superview === preview.view && card.width < stage.width - 40 && card.maxY <= stage.maxY,
              "message is a card over the stage, not a full-width banner")
        check(views(window.contentView!).allSatisfy { !($0 is BannerView) || $0.isHidden }, "no full-width banner in the window")
        check(await UITest.wait({ self.banner.isHidden }, seconds: 3), "a confirmation fades on its own")
        banner.show(.warning, "Audit", action: "Retry") {}
        try? await Task.sleep(nanoseconds: 600_000_000)
        check(!banner.isHidden && !banner.fades, "a message with an action stays until used")
        banner.hide(); banner.lifetime = lifetime
        check(banner.isHidden, "Hide removes the message")

        setPages(savedPages)
        doc.isDirty = wasDirty
        refreshPreview(); updateStatus()
        return (passed, failed)
    }
}
