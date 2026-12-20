import AppKit
import Shared
import PDFKit

/// PDF42 status bar (approved 2026-12-08): page, signatures, markups on the left; Page / Two Pages / Thumbnails and
/// zoom on the right. Signatures are reported here rather than in a banner over the document: green when every
/// signature is valid, yellow when the document changed after signing (or an edit will remove the signatures), grey
/// when a signature could not be checked. A click opens the details in a popover at the value.
extension EditorWindowController {
    enum PageView: Int { case page, twoPages, thumbnails }

    func makeStatusValues() {
        pageValue.identifier = NSUserInterfaceItemIdentifier("PDF42.status.page")
        pageValue.onClick = { [weak self] _ in self?.goToPageAction(nil) }
        signatureIcon.imageScaling = .scaleProportionallyDown
        signatureIcon.setContentHuggingPriority(.required, for: .horizontal)
        signatureValue.identifier = NSUserInterfaceItemIdentifier("PDF42.status.signatures")
        signatureValue.onClick = { [weak self] value in self?.showSignaturePopover(from: value) }
        signatureItem.orientation = .horizontal
        signatureItem.spacing = 4
        signatureItem.setViews([signatureIcon, signatureValue], in: .leading)
        signatureItem.isHidden = true
        markupValue.identifier = NSUserInterfaceItemIdentifier("PDF42.status.markups")
        markupValue.onClick = { [weak self] _ in self?.selectNextMarkup() }
        for v in [pageValue, signatureItem, markupValue] as [NSView] { statusBar.leading.addArrangedSubview(v) }
        viewSwitch.segmentCount = 3
        for (i, (symbol, label)) in [("doc", L("Page")), ("book", L("Two Pages")), ("square.grid.2x2", L("Thumbnails"))].enumerated() {
            viewSwitch.setImage(NSImage.suite(symbol, label, pointSize: 12), forSegment: i)
            viewSwitch.setToolTip(label, forSegment: i)
            viewSwitch.setWidth(28, forSegment: i)
        }
        viewSwitch.segmentStyle = .rounded
        viewSwitch.controlSize = .small
        viewSwitch.trackingMode = .selectOne
        viewSwitch.selectedSegment = 0
        viewSwitch.target = self
        viewSwitch.action = #selector(viewSwitchChanged(_:))
        viewSwitch.identifier = NSUserInterfaceItemIdentifier("PDF42.viewSwitch")
        viewSwitch.setAccessibilityLabel(L("View"))
        statusBar.accessories.addArrangedSubview(viewSwitch)
    }

    // MARK: Page / Two Pages / Thumbnails

    var pageView: PageView {
        if !pageGrid.isHidden { return .thumbnails }
        return pdfView.displayMode == .twoUp || pdfView.displayMode == .twoUpContinuous ? .twoPages : .page
    }

    @objc func viewSwitchChanged(_ sender: NSSegmentedControl) {
        setPageView(PageView(rawValue: sender.selectedSegment) ?? .page)
    }

    func setPageView(_ view: PageView) {
        let grid = view == .thumbnails
        if grid != !pageGrid.isHidden {
            pageGrid.isHidden = !grid
            pdfView.isHidden = grid
            if grid {
                pageGrid.reload()
                pageGrid.selectPages(pdfView.currentPage.map { [$0] } ?? [])
                window?.makeFirstResponder(pageGrid)
            } else {
                window?.makeFirstResponder(pdfView)
            }
        }
        if !grid {
            let twoUp = view == .twoPages
            if twoUp != (pdfView.displayMode == .twoUp || pdfView.displayMode == .twoUpContinuous) {
                pdfView.displayMode = twoUp ? .twoUpContinuous : .singlePageContinuous
                applyZoom()
            }
        }
        statusBar.zoom.isHidden = grid
        syncStatusBar()
    }

    /// Rotate or delete from the buttons on a page in the Thumbnails view.
    func pageGridAction(_ index: Int, _ action: Int) {
        guard let pdf, let page = pdf.page(at: index) else { return }
        pageGrid.selectPages([page])
        switch action {
        case -90: rotateLeftAction(nil)
        case 90: rotateRightAction(nil)
        default: confirmDeletePagesAction(nil)   // asks first and names the page
        }
    }

    // MARK: Values

    func syncStatusValues() {
        guard let pdf else { return }
        let index = pdfView.currentPage.map { pdf.index(for: $0) } ?? 0
        pageValue.stringValue = pdf.pageCount == 0 ? "" : L("Page %d of %d", index + 1, pdf.pageCount)
        pageValue.toolTip = pageSizeValue.stringValue.isEmpty ? L("Go to Page…") : pageSizeValue.stringValue
        let count = markups.count
        markupValue.stringValue = count == 0 ? "" : L("Markups: %d", count)
        markupValue.isHidden = count == 0
        viewSwitch.selectedSegment = pageView.rawValue
    }

    /// Markup the user added (not form fields, links or the document's own widgets).
    var markups: [(PDFAnnotation, PDFPage)] {
        guard let pdf else { return [] }
        return (0..<pdf.pageCount).flatMap { i -> [(PDFAnnotation, PDFPage)] in
            guard let page = pdf.page(at: i) else { return [] }
            return page.annotations.filter { a in
                guard a.type != "Widget", a.type != "Link", a.type != "Popup" else { return false }
                if a is TemporaryHighlight { return false }
                if a is PageOverlay { return a is RedactOverlay }
                return true
            }.map { ($0, page) }
        }
    }

    /// The markups value: each click goes to the next markup.
    func selectNextMarkup() {
        let all = markups
        guard !all.isEmpty else { return }
        let current = pdfView.selectedAnnotation.flatMap { a in all.firstIndex { $0.0 === a } } ?? -1
        let (annotation, page) = all[(current + 1) % all.count]
        pdfView.go(to: annotation.bounds, on: page)
        pdfView.selectAnnotation(annotation)
    }

    // MARK: Signatures

    /// Signature summary in the status bar (replaces the signature banner).
    func updateSignatureStatus() {
        guard let signatures = pdfDoc?.signatures, !signatures.isEmpty else {
            signatureItem.isHidden = true
            return
        }
        signatureItem.isHidden = false
        let names = Array(Set(signatures.map(\.signer))).sorted().joined(separator: ", ")
        let text: String, color: NSColor, symbol: String
        if signedEditPending {
            text = L("Saving removes the signature"); color = .systemOrange; symbol = "exclamationmark.triangle"
        } else if signatures.contains(where: { $0.status == .invalid }) || signatures.contains(where: { $0.powerOfAttorney.contains { $0.level == .error } }) {
            text = L("Changed after signing"); color = .systemOrange; symbol = "exclamationmark.triangle"
        } else if signatures.contains(where: { $0.status == .notChecked || $0.status == .untrusted }) {
            text = L("Signature not verified"); color = .secondaryLabelColor; symbol = "questionmark.circle"
        } else if signatures.last?.coversWholeFile == false {
            text = L("Signed: %@ · extended after signing", names); color = .systemGreen; symbol = "checkmark.seal"
        } else {
            text = L("Signed: %@", names); color = .systemGreen; symbol = "checkmark.seal"
        }
        signatureValue.stringValue = text
        signatureValue.textColor = color
        signatureIcon.image = NSImage.suite(symbol, nil, pointSize: 11)
        signatureIcon.contentTintColor = color
        signatureValue.toolTip = L("Click for the signature details")
    }

    /// Who signed and when, whether the document changed, certificate, timestamp; Show on Page, Verification Report.
    func showSignaturePopover(from value: NSView) {
        let signatures = pdfDoc?.signatures ?? []
        guard !signatures.isEmpty else { return }
        let vc = NSViewController()
        let stack = NSStackView()
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 12
        stack.edgeInsets = NSEdgeInsets(top: 14, left: 16, bottom: 14, right: 16)
        if signedEditPending {
            let warning = NSTextField(wrappingLabelWithString: L("The document has been edited. Saving it removes the signatures; use Save As to keep a signed copy."))
            warning.textColor = .systemOrange
            warning.preferredMaxLayoutWidth = 400
            stack.addArrangedSubview(warning)
        }
        for (i, s) in signatures.enumerated() { stack.addArrangedSubview(SignDialog.card(s, index: i + 1)) }
        let show = NSButton(title: L("Show on Page"), target: self, action: #selector(showSignatureOnPage(_:)))
        show.identifier = NSUserInterfaceItemIdentifier("PDF42.signature.show")
        let report = NSButton(title: L("Verification Report…"), target: self, action: #selector(exportVerificationReportAction(_:)))
        report.identifier = NSUserInterfaceItemIdentifier("PDF42.signature.report")
        stack.addArrangedSubview(NSStackView(views: [show, report]))
        vc.view = stack
        stack.frame.size = stack.fittingSize
        signaturePopover = NSPopover.present(vc, from: value, edge: .maxY)
    }

    /// Scrolls to the first signature field on the pages.
    @objc func showSignatureOnPage(_ sender: Any?) {
        signaturePopover?.close()
        guard let pdf else { return }
        for i in 0..<pdf.pageCount {
            guard let page = pdf.page(at: i),
                  let field = page.annotations.first(where: { $0.widgetFieldType == .signature }) else { continue }
            if pageView == .thumbnails { setPageView(.page) }
            pdfView.go(to: field.bounds.insetBy(dx: -40, dy: -40), on: page)
            pdfView.selectAnnotation(field)
            return
        }
        NSSound.beep()
    }
}
