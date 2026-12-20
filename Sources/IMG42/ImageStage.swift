import AppKit
import Shared

/// Apple system for IMG42 (DESIGN.md "Two design systems", IMG42 sketch, 2026-12-19): a dark stage like the video
/// player; the title bar holds the name, "4 of 9 · Edited" and the mode switch (View / Markup / Adjust); each mode's
/// tools float in a dock at the bottom; the inspector is a glass card that is hidden until asked for.
enum StageMode: Int, CaseIterable {
    case view, markup, adjust

    var title: String {
        switch self {
        case .view: return L("View")
        case .markup: return L("Markup")
        case .adjust: return L("Adjust")
        }
    }

    var toolTip: String {
        switch self {
        case .view: return L("Look through the folder without tools")
        case .markup: return L("Arrows, shapes, text and selections")
        case .adjust: return L("Light and colour, crop, rotate and size")
        }
    }
}

/// The inspector as a floating glass card (radius 14) at the right edge of the stage. `isCollapsed` mirrors the
/// split-view item it replaces, so panel bookkeeping and the UI tests read it the same way.
final class FloatingInspector {
    let card = NSVisualEffectView()
    static let width: CGFloat = 300

    var isCollapsed: Bool = true {
        didSet { card.isHidden = isCollapsed }
    }

    init(content: NSView) {
        card.material = .popover
        card.blendingMode = .withinWindow
        card.state = .active
        card.wantsLayer = true
        card.layer?.cornerRadius = Stage42.cardRadius
        card.layer?.cornerCurve = .continuous
        card.layer?.masksToBounds = true
        card.layer?.borderWidth = 0.5
        card.layer?.borderColor = NSColor(white: 1, alpha: 0.14).cgColor
        card.identifier = NSUserInterfaceItemIdentifier("IMG42.inspector")
        card.setAccessibilityElement(true)
        card.setAccessibilityRole(.group)
        card.setAccessibilityLabel(L("Inspector"))
        card.translatesAutoresizingMaskIntoConstraints = false
        content.translatesAutoresizingMaskIntoConstraints = false
        card.addSubview(content)
        NSLayoutConstraint.activate([
            content.leadingAnchor.constraint(equalTo: card.leadingAnchor),
            content.trailingAnchor.constraint(equalTo: card.trailingAnchor),
            content.topAnchor.constraint(equalTo: card.topAnchor),
            content.bottomAnchor.constraint(equalTo: card.bottomAnchor),
        ])
    }

    /// Floats the card over `root`, from just under the title bar to just above `bottom` (the stage's lower edge).
    /// The card never sets the window's size: it only fills the space the window already has (stretch below the
    /// window's stay-put priority), and stops above the current mode's dock (`keep(above:)`).
    func install(in root: NSView, below top: NSLayoutYAxisAnchor, above bottom: NSLayoutYAxisAnchor) {
        root.addSubview(card, positioned: .above, relativeTo: nil)
        let fill = card.bottomAnchor.constraint(equalTo: bottom, constant: -12)
        fill.priority = .defaultLow
        NSLayoutConstraint.activate([
            card.topAnchor.constraint(equalTo: top, constant: 10),
            card.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -12),
            card.widthAnchor.constraint(equalToConstant: Self.width),
            card.bottomAnchor.constraint(lessThanOrEqualTo: bottom, constant: -12),
            fill,
        ])
    }

    private var aboveDock: NSLayoutConstraint?
    private weak var keptAbove: NSView?

    /// Ends the card 12 pt above `dock` (the shown mode's dock) so the two never overlap. Weaker than the window's
    /// stay-put priority: opening the card can never widen or heighten the window.
    func keep(above dock: NSView?) {
        let target = dock?.window != nil && dock?.window === card.window ? dock : nil
        guard target !== keptAbove || (target != nil) != (aboveDock != nil) else { return }
        aboveDock?.isActive = false
        aboveDock = nil
        keptAbove = target
        guard let target else { return }
        let c = card.bottomAnchor.constraint(lessThanOrEqualTo: target.topAnchor, constant: -12)
        c.priority = NSLayoutConstraint.Priority(490)
        c.identifier = "IMG42.inspector.aboveDock"
        c.isActive = true
        aboveDock = c
    }
}

/// Adjust mode's dock: Auto first, then crop, rotate, flip, size and background; Reset and the primary Done last.
final class AdjustDock: NSObject {
    weak var owner: ImageWindowController?
    private(set) var strip: ToolStrip!
    let resetButton = NSButton(title: L("Reset"), target: nil, action: nil)
    let doneButton = NSButton(title: L("Done"), target: nil, action: nil)

    static let crop = Command(L("Crop"), #selector(ImageWindowController.cropModeAction(_:)), symbol: "crop",
                              toolTip: L("Crop"), label: L("Crop"))
    static let auto = Command(L("Auto Enhance"), #selector(ImageWindowController.autoEnhanceAction(_:)), symbol: "wand.and.stars",
                              toolTip: L("Auto"), label: L("Auto"))
    static let rotate = Command(L("Rotate Left"), #selector(ImageWindowController.rotateLeftAction(_:)), symbol: "rotate.left",
                                toolTip: L("Rotate"), label: L("Rotate"))
    static let flip = Command(L("Flip Horizontal"), #selector(ImageWindowController.flipHorizontalAction(_:)),
                              symbol: "arrow.left.and.right.righttriangle.left.righttriangle.right", toolTip: L("Flip"), label: L("Flip"))
    static let size = Command(L("Adjust Size…"), #selector(ImageWindowController.resizeAction(_:)), symbol: "arrow.up.left.and.arrow.down.right",
                              toolTip: L("Size"), label: L("Size"))
    static let background = Command(L("Remove Background"), #selector(ImageWindowController.removeBackgroundAction(_:)),
                                    symbol: "person.and.background.dotted", toolTip: L("Background"), label: L("Background"))
    static let compare = Command(L("Before"), #selector(ImageWindowController.compareAction(_:)), symbol: "square.split.2x1",
                                 toolTip: L("Before"), label: L("Before"))

    init(owner: ImageWindowController) {
        self.owner = owner
        super.init()
        resetButton.target = owner
        resetButton.action = #selector(ImageWindowController.resetAdjustmentsAction(_:))
        resetButton.bezelStyle = .push
        resetButton.controlSize = .large
        resetButton.toolTip = L("Reset light and colour")
        resetButton.identifier = NSUserInterfaceItemIdentifier("IMG42.adjust.reset")
        doneButton.target = owner
        doneButton.action = #selector(ImageWindowController.adjustDoneAction(_:))
        doneButton.bezelStyle = .push
        doneButton.controlSize = .large
        doneButton.bezelColor = .controlAccentColor
        doneButton.keyEquivalent = "\r"
        doneButton.toolTip = L("Finish adjusting and save")
        doneButton.identifier = NSUserInterfaceItemIdentifier("IMG42.adjust.done")
        let finish = NSStackView(views: [resetButton, doneButton])
        finish.spacing = 8
        finish.edgeInsets = NSEdgeInsets(top: 0, left: 6, bottom: 0, right: 6)
        strip = ToolStrip([
            .buttons([Self.auto, Self.crop, Self.rotate, Self.flip, Self.size, Self.background, Self.compare]),
            .view(finish),
        ])
    }
}

extension ImageWindowController {
    var stageMode: StageMode {
        if markupBar.strip.isShown { return .markup }
        if adjustActive { return .adjust }
        return .view
    }

    /// Mode switch, docks and title after any change of panels.
    func syncStageMode() {
        // Panels belong to modes: Markup and Adjust never show together (Markup was entered last).
        if markupBar.strip.isShown, adjustActive {
            adjustActive = false
            if inspectorShows === adjustPanel { inspectorItem.isCollapsed = true }
        }
        let mode = stageMode
        toolbarImpl.modeSwitch.selectedSegment = mode.rawValue
        toolbarImpl.modeSwitch.isEnabled = loaded?.image != nil || mode != .view
        let adjusting = mode == .adjust && window?.styleMask.contains(.fullScreen) != true
        if adjustDock.strip.isShown != adjusting { adjustDock.strip.isShown = adjusting }
        // The View dock (and the title bar's auto-hide) follow the mode; the inspector card then ends above the shown dock.
        photoHUD.syncState()
        anchorDocks()
    }

    /// Shared docks sit on the status line, which IMG42 hides by default (a hidden stack view has no usable top).
    /// Here they float 12 pt above the stage's lower edge instead, so they also clear the filmstrip.
    private static let anchoredDocks = NSHashTable<NSView>.weakObjects()

    func anchorDocks() {
        for strip in [markupBar.strip, adjustDock.strip] {
            guard let dock = strip?.dock, let host = dock.superview, canvas.isDescendant(of: host),
                  !Self.anchoredDocks.contains(dock) else { continue }
            for c in host.constraints where c.firstAttribute == .bottom && (c.firstItem === dock || c.secondItem === dock)
                && c.firstAttribute == c.secondAttribute { c.isActive = false }
            dock.bottomAnchor.constraint(equalTo: canvas.bottomAnchor, constant: -16).isActive = true
            Self.anchoredDocks.add(dock)
        }
        // An open inspector card ends above the mode's dock. (It used to push the dock sideways with a required
        // constraint, which widened the window by the card's width plus half the dock — even for a hidden dock.)
        let dock: NSView?
        switch stageMode {
        case .markup: dock = markupBar.strip.dock
        case .adjust: dock = adjustDock.strip.dock
        case .view: dock = photoHUD.dock.isHidden ? nil : photoHUD.dock
        }
        inspectorItem.keep(above: inspectorItem.isCollapsed ? nil : dock)
    }

    @objc func modeSwitchChanged(_ sender: NSSegmentedControl) {
        setStageMode(StageMode(rawValue: sender.selectedSegment) ?? .view)
    }

    func setStageMode(_ mode: StageMode) {
        let current = stageMode
        guard mode != current else { syncStageMode(); return }
        switch mode {
        case .view:
            if markupBar.strip.isShown { toggleEditAction(nil) }
            leaveAdjustMode()
        case .markup:
            leaveAdjustMode()
            if !markupBar.strip.isShown { toggleEditAction(nil) }
        case .adjust:
            // Opening the adjust panel leaves Markup (toggleInspector).
            toggleInspector(adjustPanel, forceShow: true)
        }
        syncStageMode()
    }

    /// Crop from the Adjust dock: the rectangle selection in Markup, with the straighten ruler.
    @objc func cropModeAction(_ sender: Any?) {
        setStageMode(.markup)
        markupBar.setTool(.selectRect)
    }

    /// "Before": shows the original until clicked again (M held does the same).
    @objc func compareAction(_ sender: Any?) {
        showOriginal(!showingOriginal)
    }

    @objc func resetAdjustmentsAction(_ sender: Any?) {
        if showingOriginal { showOriginal(false) }
        applyAdjustments(Adjustments(), name: L("Reset Adjustments"))
    }

    /// Done leaves Adjust; with changes it saves them (the usual Save, with its overwrite confirmation).
    @objc func adjustDoneAction(_ sender: Any?) {
        if showingOriginal { showOriginal(false) }
        let dirty = isDirty
        setStageMode(.view)
        if dirty { saveDocument(sender) }
    }
}
