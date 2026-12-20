import AppKit
import Shared

Localization.register(rows: img42Strings)

#if DEBUG
if CommandLine.arguments.dropFirst().first == "--selftest-files" {
    exit(ImageFileSelfTest.run() == 0 ? 0 : 1)
}
#endif

#if APP_STORE
// The sandboxed App Store variant: shared library location, disabled features and its own strings.
if CommandLine.arguments.contains("--selftest"), !AppStoreEdition.selfCheck() { exit(1) }
#endif
// Suite icon set (Shared/SuiteIconSelfTest.swift).
if CommandLine.arguments.contains("--selftest"), SuiteIconSelfTest.run() != 0 { exit(1) }

if CommandLine.arguments.contains("--selftest"), PaintSelfTest.run() != 0 { exit(1) }
if CommandLine.arguments.contains("--selftest"), VectorSelfTest.run() != 0 { exit(1) }
if CommandLine.arguments.contains("--selftest") {
    let pixels = ImagePixelAudit.run(), files = ImageFileSelfTest.run(), recovery = ImageRecoverySelfTest.run()
    let provenance = ProvenanceSelfTest.run()
    let video = VideoSelfTest.run()
    let modes = MainActor.assumeIsolated { StageModeSelfTest.run() }
    exit(pixels == 0 && files == 0 && recovery == 0 && provenance == 0 && video == 0 && modes == 0 ? 0 : 1)
}

// Command-line checks (no UI): --info, --edit, --stats, --ocr, --types, --rotate. See CLI.swift.
if CLI.run(CommandLine.arguments) { exit(CLI.status) }

let documentController = ImageDocumentController()   // the first instance becomes NSDocumentController.shared
let app = NSApplication.shared
let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
