import AppKit

public enum ToolbarElement {
    /// Bordered icon button.
    case command(Command)
    /// Several icon buttons drawn as one control (zoom −/+, rotate ←/→).
    case group(id: String, label: String, [Command])
    /// Icon button that opens a menu of related commands (sort ascending/descending/custom).
    case menu(id: String, label: String, symbol: String, toolTip: String, [Command?])
    /// Icon button with its label beside the icon: one or two main actions per editor (DESIGN.md, Toolbar).
    case labeled(Command)
    /// Labelled pull-down: an icon, a label and a chevron that open a menu ("Insert ▾", "Sign ▾").
    case labeledMenu(id: String, label: String, symbol: String, toolTip: String, [Command?])
    /// The editor's main action as a tinted button with a chevron beside it for its variants ("▶ Play ▾").
    case primaryMenu(Command, [Command?])
    /// The system Share button; it shares the window's saved document.
    case share
    case search(id: String, placeholder: String, action: Selector)
    case view(id: String, label: String, NSView)
    case toggleSidebar, sidebarSeparator, flexibleSpace, space

    var identifier: NSToolbarItem.Identifier {
        switch self {
        case .command(let c), .labeled(let c), .primaryMenu(let c, _): return .init(c.id)
        case .labeledMenu(let id, _, _, _, _): return .init(id)
        case .share: return .init("share")
        case .group(let id, _, _), .menu(let id, _, _, _, _), .search(let id, _, _), .view(let id, _, _): return .init(id)
        case .toggleSidebar: return .toggleSidebar
        case .sidebarSeparator: return .sidebarTrackingSeparator
        case .flexibleSpace: return .flexibleSpace
        case .space: return .space
        }
    }
}

/// Builds an NSToolbar from Commands. Items send their actions to the first responder,
/// so they are validated like menu items.
public final class ToolbarController: NSObject, NSToolbarDelegate, NSSharingServicePickerToolbarItemDelegate {
    public let toolbar: NSToolbar
    public private(set) var searchItem: NSSearchToolbarItem?
    private let elements: [ToolbarElement]
    /// Items offered in Customize Toolbar but not placed by default.
    private let optional: [ToolbarElement]
    private var built: [NSToolbarItem.Identifier: NSToolbarItem] = [:]
    /// What the Share button shares. Defaults to the saved file of the window that shows this toolbar.
    public var shareItems: (() -> [Any])?

    public init(identifier: String, elements: [ToolbarElement], optional: [ToolbarElement] = []) {
        self.elements = elements
        self.optional = optional
        // ".4": saved layouts start over once (the default sets were trimmed; rarely used items moved to `optional`).
        // ".5": default sets trimmed again (Format Bar, Print, Scan and Remove Background moved to `optional`).
        // ".6": toolbar contract — Insert ▾, labelled main actions, Share and the inspector on the right.
        // ".7": zoom moved to the status bar in IMG42 and PDF42.
        toolbar = NSToolbar(identifier: identifier + ".7")
        super.init()
        toolbar.delegate = self
        // Icons only by default, like Preview and Finder: grouped icons stay calm; labels are one menu command away
        // (View › Show Toolbar Labels) and every item keeps a tooltip.
        toolbar.displayMode = .iconOnly
        toolbar.allowsUserCustomization = true
        toolbar.autosavesConfiguration = true
    }

    public func item(for command: Command) -> NSToolbarItem? { built[.init(command.id)] }
    public func item(id: String) -> NSToolbarItem? { built[.init(id)] }

    public func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        elements.map(\.identifier)
    }

    public func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        (elements + optional).map(\.identifier) + [.space, .flexibleSpace]
    }

    public func toolbar(_ toolbar: NSToolbar, itemForItemIdentifier id: NSToolbarItem.Identifier,
                        willBeInsertedIntoToolbar flag: Bool) -> NSToolbarItem? {
        guard let element = (elements + optional).first(where: { $0.identifier == id }) else { return nil }
        let item: NSToolbarItem
        switch element {
        case .command(let command):
            item = Self.button(command)

        case .group(_, let label, let commands):
            let group = NSToolbarItemGroup(itemIdentifier: id)
            group.subitems = commands.map(Self.button)
            group.controlRepresentation = .expanded
            group.selectionMode = .momentary
            group.label = label
            group.paletteLabel = label
            item = group

        case .menu(_, let label, let symbol, let toolTip, let commands):
            // A nil entry is a separator. Items target the first responder, so they validate like menu-bar items.
            let menu = NSMenu()
            for command in commands {
                if let command { menu.addItem(command.menuItem()) } else { menu.addItem(.separator()) }
            }
            let menuItem = NSMenuToolbarItem(itemIdentifier: id)
            menuItem.menu = menu
            menuItem.showsIndicator = true
            menuItem.image = NSImage.suite(symbol, label)
            menuItem.label = label
            menuItem.paletteLabel = label
            menuItem.toolTip = toolTip
            menuItem.isBordered = true
            item = menuItem

        case .labeled(let command):
            item = LabeledToolbarItem(command: command)

        case .labeledMenu(_, let label, let symbol, let toolTip, let commands):
            item = LabeledMenuToolbarItem(id: id, label: label, symbol: symbol, toolTip: toolTip, commands: commands)

        case .primaryMenu(let command, let commands):
            item = PrimaryMenuToolbarItem(command: command, commands: commands)

        case .share:
            let share = NSSharingServicePickerToolbarItem(itemIdentifier: id)
            share.delegate = self
            share.label = L("Share")
            share.paletteLabel = L("Share")
            share.toolTip = L("Share")
            item = share

        case .search(_, let placeholder, let action):
            let search = NSSearchToolbarItem(itemIdentifier: id)
            search.searchField.placeholderString = placeholder
            search.searchField.action = action
            search.searchField.target = nil
            // Apple system: the search field no longer takes a quarter of the title bar; it widens when focused.
            search.preferredWidthForSearchField = 150
            let cap = search.searchField.widthAnchor.constraint(lessThanOrEqualToConstant: 200)
            cap.priority = .defaultHigh
            cap.isActive = true
            searchItem = search
            item = search

        case .view(_, let label, let view):
            item = NSToolbarItem(itemIdentifier: id)
            item.view = view
            item.label = label
            item.paletteLabel = label

        default:
            return nil
        }
        built[id] = item
        return item
    }

    static func button(_ command: Command) -> NSToolbarItem {
        let item = NSToolbarItem(itemIdentifier: .init(command.id))
        item.label = command.shortLabel
        item.paletteLabel = command.shortLabel
        item.toolTip = command.fullToolTip
        item.image = command.image
        item.action = command.action
        item.tag = command.tag
        item.isBordered = true
        item.autovalidates = true
        return item
    }

    public func items(for pickerToolbarItem: NSSharingServicePickerToolbarItem) -> [Any] {
        if let shareItems { return shareItems() }
        guard let window = NSApp.windows.first(where: { $0.toolbar === toolbar }) else { return [] }
        if let url = (window.windowController?.document as? NSDocument)?.fileURL ?? window.representedURL { return [url] }
        return []
    }
}

/// Validates a toolbar item whose view is a control: finds the action's target in the responder chain and asks it,
/// like menu items and plain toolbar buttons are validated.
private func validateControlItem(_ item: NSToolbarItem, action: Selector) -> Bool {
    guard let target = NSApp.target(forAction: action, to: nil, from: item) as AnyObject? else { return false }
    if let validator = target as? NSToolbarItemValidation { return validator.validateToolbarItem(item) }
    if let validator = target as? NSMenuItemValidation {
        let probe = NSMenuItem(title: item.label, action: action, keyEquivalent: "")
        probe.tag = item.tag
        return validator.validateMenuItem(probe)
    }
    return true
}

/// A bordered toolbar button that shows its label beside the icon. The label stays visible in icon-only toolbars,
/// so the editor's main action reads at a glance.
final class LabeledToolbarItem: NSToolbarItem {
    private let button: NSButton

    init(command: Command) {
        button = NSButton(title: command.shortLabel, image: command.image ?? NSImage(), target: nil, action: command.action)
        super.init(itemIdentifier: .init(command.id))
        button.bezelStyle = .toolbar
        button.imagePosition = .imageLeading
        button.imageHugsTitle = true
        button.tag = command.tag
        button.toolTip = command.fullToolTip
        button.setAccessibilityLabel(command.shortLabel)
        view = button
        label = command.shortLabel
        paletteLabel = command.shortLabel
        toolTip = command.fullToolTip
        action = command.action
        tag = command.tag
        autovalidates = true
        // Overflow and text-only mode use the menu form.
        menuFormRepresentation = command.menuItem()
    }

    override func validate() {
        guard let action else { return }
        let enabled = validateControlItem(self, action: action)
        isEnabled = enabled
        button.isEnabled = enabled
    }
}

/// A labelled pull-down ("Insert ▾"): icon, label and chevron in one bordered button that opens a menu of commands.
/// Menu items target the first responder, so they validate like menu-bar items when the menu opens.
final class LabeledMenuToolbarItem: NSToolbarItem {
    init(id: NSToolbarItem.Identifier, label: String, symbol: String, toolTip: String, commands: [Command?]) {
        super.init(itemIdentifier: id)
        let popup = NSPopUpButton(frame: .zero, pullsDown: true)
        popup.bezelStyle = .toolbar
        popup.imagePosition = .imageLeading
        let menu = NSMenu()
        // A pull-down shows its first item as the button face.
        let face = NSMenuItem(title: label, action: nil, keyEquivalent: "")
        face.image = NSImage.suite(symbol, label)
        menu.addItem(face)
        for command in commands {
            if let command { menu.addItem(command.menuItem()) } else { menu.addItem(.separator()) }
        }
        popup.menu = menu
        popup.toolTip = toolTip
        popup.setAccessibilityLabel(label)
        view = popup
        self.label = label
        paletteLabel = label
        self.toolTip = toolTip
        let overflow = NSMenuItem(title: label, action: nil, keyEquivalent: "")
        let submenu = NSMenu(title: label)
        for command in commands {
            if let command { submenu.addItem(command.menuItem()) } else { submenu.addItem(.separator()) }
        }
        overflow.submenu = submenu
        menuFormRepresentation = overflow
    }
}

/// The editor's main action (approved 2026-12-08, PPT42 "▶ Play ▾"): an accent-tinted labelled button; the chevron
/// beside it opens the variants. Menu items target the first responder and validate like menu-bar items.
final class PrimaryMenuToolbarItem: NSToolbarItem {
    private let button: NSButton
    private let chevron = NSButton()
    private let menu = NSMenu()

    init(command: Command, commands: [Command?]) {
        button = NSButton(title: command.shortLabel, image: command.image ?? NSImage(), target: nil, action: command.action)
        super.init(itemIdentifier: .init(command.id))
        button.bezelStyle = .push
        button.bezelColor = .controlAccentColor
        button.contentTintColor = .white
        button.imagePosition = .imageLeading
        button.imageHugsTitle = true
        button.toolTip = command.fullToolTip
        button.setAccessibilityLabel(command.shortLabel)
        button.identifier = NSUserInterfaceItemIdentifier(command.id)
        for c in commands { if let c { menu.addItem(c.menuItem()) } else { menu.addItem(.separator()) } }
        chevron.bezelStyle = .push
        chevron.bezelColor = .controlAccentColor
        chevron.image = NSImage(systemSymbolName: "chevron.down", accessibilityDescription: L("More"))?
            .withSymbolConfiguration(.init(pointSize: 9, weight: .semibold))
        chevron.contentTintColor = .white
        chevron.toolTip = command.shortLabel
        chevron.setAccessibilityLabel(L("%@ options", command.shortLabel))
        chevron.identifier = NSUserInterfaceItemIdentifier(command.id + ".menu")
        chevron.target = self
        chevron.action = #selector(showMenu)
        chevron.widthAnchor.constraint(equalToConstant: 26).isActive = true
        let stack = NSStackView(views: [button, chevron])
        stack.spacing = 1
        view = stack
        label = command.shortLabel
        paletteLabel = command.shortLabel
        toolTip = command.fullToolTip
        action = command.action
        autovalidates = true
        let overflow = command.menuItem()
        let submenu = NSMenu(title: command.shortLabel)
        for c in commands { if let c { submenu.addItem(c.menuItem()) } else { submenu.addItem(.separator()) } }
        let group = NSMenuItem(title: command.shortLabel, action: nil, keyEquivalent: "")
        submenu.insertItem(overflow, at: 0)
        group.submenu = submenu
        menuFormRepresentation = group
    }

    @objc private func showMenu() {
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: chevron.bounds.height + 4), in: chevron)
    }

    override func validate() {
        guard let action else { return }
        let enabled = validateControlItem(self, action: action)
        isEnabled = enabled
        button.isEnabled = enabled
        chevron.isEnabled = enabled
    }
}
