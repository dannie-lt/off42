// The Open panel's file browser runs outside PDF42. Select only the named
// fixture in the requesting audit app. Never send events to the desktop.
import AppKit
import ApplicationServices

func fail(_ message: String) -> Never {
    print("PDF printer panel: \(message)")
    exit(1)
}

func attribute(_ element: AXUIElement, _ key: String) -> CFTypeRef? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, key as CFString, &value) == .success else { return nil }
    return value
}

func fixtureRow(in element: AXUIElement, parentRow: AXUIElement? = nil, depth: Int = 0) -> AXUIElement? {
    guard depth < 32 else { return nil }
    let role = attribute(element, kAXRoleAttribute) as? String
    if role == kAXMenuBarRole || role == kAXToolbarRole { return nil }
    let row = role == kAXRowRole || ((role == kAXGroupRole || role == kAXCellRole) && parentRow == nil) ? element : parentRow
    if let row {
        let name = (attribute(element, kAXURLAttribute) as? URL)?.lastPathComponent
        if name == "sample.zpl" || [kAXValueAttribute, kAXTitleAttribute, kAXDescriptionAttribute].contains(where: {
            guard let label = attribute(element, $0) as? String else { return false }
            return label == "sample.zpl" || label == "sample"
        }) { return row }
    }
    let children = attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? []
    // Column view can focus the parent of our temporary folder. Do not enumerate it.
    if role == kAXListRole && children.count > 8 { return nil }
    for child in children {
        if let found = fixtureRow(in: child, parentRow: row, depth: depth + 1) { return found }
    }
    return nil
}

// Remote panels expose the controls through the host, but the split view
// separator belongs to the service that actually receives keyboard events.
func servicePID(_ window: AXUIElement) -> pid_t? {
    for group in attribute(window, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
        for child in attribute(group, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
            guard attribute(child, kAXRoleAttribute) as? String == kAXSplitterRole else { continue }
            var pid: pid_t = 0
            guard AXUIElementGetPid(child, &pid) == .success, pid > 0,
                  let service = NSRunningApplication(processIdentifier: pid) else { continue }
            if service.bundleIdentifier == "com.apple.appkit.xpc.openAndSavePanelService" { return pid }
        }
    }
    return nil
}

func sendKey(_ key: CGKeyCode, to pid: pid_t) {
    for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: down) else { return }
        event.flags = []
        event.postToPid(pid)
    }
}

let executable = URL(fileURLWithPath: CommandLine.arguments[1]).resolvingSymlinksInPath()
let log = URL(fileURLWithPath: CommandLine.arguments[2])
guard AXIsProcessTrusted() else { fail("Accessibility permission unavailable") }
var deadline = Date(timeIntervalSinceNow: 25)
var requested = false
var selectAfter: Date?
var selected = false
var opened = false
var saveReady: Date?
let prefix = "PDF42 select fixture "
while Date() < deadline {
    defer { Thread.sleep(forTimeInterval: 0.05) }
    guard let text = try? String(contentsOf: log, encoding: .utf8),
          let request = text.split(separator: "\n").last(where: { $0.hasPrefix(prefix) }),
          let pid = Int32(request.dropFirst(prefix.count)) else { continue }
    guard let target = NSRunningApplication(processIdentifier: pid),
          let bundle = target.bundleIdentifier, let binary = target.executableURL else { continue }
    guard bundle == "com.sfzorin.uiaudit.pdf42",
          binary.resolvingSymlinksInPath().path == executable.path else { fail("unexpected application") }
    guard target.isActive else { continue }
    if !requested {
        requested = true
        deadline = Date(timeIntervalSinceNow: 30)
        print("PDF printer panel: received selection request"); fflush(stdout)
    }
    let app = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(app, 0.4)
    guard let focused = attribute(app, kAXFocusedWindowAttribute),
          CFGetTypeID(focused) == AXUIElementGetTypeID() else { continue }
    let window = focused as! AXUIElement
    if text.contains("PDF42 Open:") {
        guard opened, text.contains("PDF42 imported sample.zpl"),
              text.contains("PDF42 waiting to save export.zpl"),
              attribute(window, kAXRoleAttribute) as? String == kAXSheetRole,
              let field = attribute(app, kAXFocusedUIElementAttribute),
              CFGetTypeID(field) == AXUIElementGetTypeID(),
              attribute(field as! AXUIElement, kAXValueAttribute) as? String == "export.zpl" else { continue }
        // The text field is exposed during the sheet's opening animation.
        if saveReady == nil { saveReady = Date(timeIntervalSinceNow: 0.8) }
        guard let saveReady, Date() >= saveReady else { continue }
        if let service = servicePID(window) {
            sendKey(36, to: service)
            print("Confirmed export.zpl in the save panel")
            exit(0)
        }
        if let button = attribute(window, kAXDefaultButtonAttribute),
           CFGetTypeID(button) == AXUIElementGetTypeID(),
           AXUIElementPerformAction(button as! AXUIElement, kAXPressAction as CFString) == .success {
            print("Pressed Save for export.zpl")
            exit(0)
        }
        continue
    }
    if opened { continue }
    if !text.contains("PDF42 confirm fixture") && selectAfter == nil {
        // Type-select the only item in the isolated folder without sending
        // a keystroke to the desktop or changing the system clipboard.
        selectAfter = Date(timeIntervalSinceNow: 0.5)
        if let service = servicePID(window) {
            print("Selecting sample.zpl in the remote panel"); fflush(stdout)
            sendKey(124, to: service)
            continue
        }
        for down in [true, false] {
            guard let event = CGEvent(keyboardEventSource: nil, virtualKey: 1, keyDown: down) else { break }
            event.flags = []
            var letter = UniChar(115)
            event.keyboardSetUnicodeString(stringLength: 1, unicodeString: &letter)
            event.postToPid(pid)
        }
        continue
    }
    if text.contains("PDF42 confirm fixture") {
        if let service = servicePID(window) {
            sendKey(36, to: service)
            print("Confirmed sample.zpl in the open panel"); fflush(stdout)
            opened = true
            continue
        }
        guard let button = attribute(window, kAXDefaultButtonAttribute),
              CFGetTypeID(button) == AXUIElementGetTypeID() else { continue }
        if AXUIElementPerformAction(button as! AXUIElement, kAXPressAction as CFString) == .success {
            print("Pressed Open for sample.zpl"); fflush(stdout)
            opened = true
        }
        continue
    }
    guard !selected, let selectAfter, Date() >= selectAfter else { continue }
    var row: AXUIElement?
    if let focus = attribute(app, kAXFocusedUIElementAttribute),
       CFGetTypeID(focus) == AXUIElementGetTypeID() {
        row = fixtureRow(in: focus as! AXUIElement)
    }
    if let item = row ?? fixtureRow(in: window) {
        selected = AXUIElementSetAttributeValue(item, kAXSelectedAttribute as CFString, kCFBooleanTrue) == .success
        if !selected { selected = AXUIElementPerformAction(item, kAXPressAction as CFString) == .success }
        print("PDF printer panel: row selected", selected); fflush(stdout)
    }
}
fail("sample.zpl was not confirmed by the Open panel")
