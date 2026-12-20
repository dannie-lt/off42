import AppKit
import Shared

let args = CommandLine.arguments
let output: URL
if let index = args.firstIndex(of: "--output"), args.indices.contains(index + 1) {
    output = URL(fileURLWithPath: args[index + 1], isDirectory: true)
} else {
    output = FileManager.default.temporaryDirectory.appendingPathComponent("suite42-production-audit-\(UUID().uuidString)", isDirectory: true)
}
var failures: [String] = []
func run(_ name: String, _ checks: () -> [String]) {
    let errors = checks()
    print("\(name): \(errors.isEmpty ? "PASS" : "FAIL")")
    errors.forEach { print("  \($0)") }
    failures += errors.map { "\(name): \($0)" }
}
if args.contains("--archive-only") {
    run("Office archives and PDF streams", checkCompression)
    exit(failures.isEmpty ? 0 : 1)
}
run("PDF cross-reference tables", checkXref)
if args.contains("--xref-only") { exit(failures.isEmpty ? 0 : 1) }
run("Office archives and PDF streams", checkCompression)
_ = NSApplication.shared
NSApp.setActivationPolicy(.prohibited)
run("Technical symbols and independent barcode decoding", TechnicalElementChecks.run)
run("Save-to-file printing and calibration") { ProductionPrintChecks.run(outputDirectory: output) }
run("Color artwork and annotation on saved print jobs") { PrintColorChecks.run(in: output) }
if args.contains("--ui") {
    run("Native technical-element controls", TechnicalElementChecks.runUI)
}
print("Artifacts: \(output.path)")
print(failures.isEmpty ? "ALL PRODUCTION CHECKS PASSED" : "\(failures.count) PRODUCTION CHECKS FAILED")
exit(failures.isEmpty ? 0 : 1)
