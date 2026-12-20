import AppKit
import Shared

Localization.register(rows: lbl42Strings)

#if APP_STORE
if CommandLine.arguments.contains("--selftest"), !AppStoreEdition.selfCheck() { exit(1) }
#endif
// Suite icon set (Shared/SuiteIconSelfTest.swift).
if CommandLine.arguments.contains("--selftest"), SuiteIconSelfTest.run() != 0 { exit(1) }

#if DEBUG
if CommandLine.arguments.dropFirst().first == "--selftest-data" {
    guard CommandLine.arguments.count == 2 else { exit(2) }
    do { try LabelSelfTest.checkLargeTable(); exit(0) }
    catch { print("FAIL LBL42 data:", error); exit(1) }
}
if CommandLine.arguments.dropFirst().first == "--selftest-files" {
    guard CommandLine.arguments.count == 2 else { exit(2) }
    exit(LabelSelfTest.run(includeEditor: false) ? 0 : 1)
}
#endif
// The full suite also checks the window controller, editor controls and layout.
if CommandLine.arguments.contains("--selftest") { exit(LabelSelfTest.run(includeEditor: true) ? 0 : 1) }

let documentController = LabelDocumentController()   // the first instance becomes NSDocumentController.shared
let app = NSApplication.shared
let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
