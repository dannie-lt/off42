import AppKit
import Shared

Localization.register(rows: doc42Strings)

#if DEBUG
if CommandLine.arguments.contains("--selftest-functions") {
    let document = TextDocument()
    var checks = 0, failures = 0
    do {
        try TableFormulaAudit.run(in: document) { ok, label in
            checks += 1
            if !ok { failures += 1; print("FAIL", label) }
        }
    } catch {
        print("FAIL table formula round trip", error)
        exit(1)
    }
    print("DOC table formulas: \(checks - failures)/\(checks) passed")
    exit(checks > 0 && failures == 0 ? 0 : 1)
}
#endif

// --sign-document / --verify-document: Office and OpenDocument digital signatures (Shared/DocumentSignatureCLI.swift).
if let code = DocumentSignatureCLI.run(CommandLine.arguments) { exit(code) }

// DOC42 --flatten in.docx out.docx: write the style-flattened document (for testing).
if let i = CommandLine.arguments.firstIndex(of: "--flatten"), CommandLine.arguments.count > i + 2 {
    let args = CommandLine.arguments
    try DocxStyles.flatten(Data(contentsOf: URL(fileURLWithPath: args[i + 1]))).write(to: URL(fileURLWithPath: args[i + 2]))
    exit(0)
}

// DOC42 --export in.docx out.(pdf|docx|rtf|odt|html|txt|md|epub): convert (for testing)
if let i = CommandLine.arguments.firstIndex(of: "--export"), CommandLine.arguments.count > i + 2 {
    let args = CommandLine.arguments
    let input = URL(fileURLWithPath: args[i + 1]), output = URL(fileURLWithPath: args[i + 2])
    let doc: TextDocument
    do {
        doc = try CLI.open(input.path)
    } catch {
        fputs("DOC42 input error: \(error.localizedDescription)\n", stderr)
        exit(2)
    }
    do {
        let ext = output.pathExtension.lowercased()
        if ProcessInfo.processInfo.environment["K42_DEBUG"] != nil { doc.debugPages() }
        let data = ext == "epub" ? try doc.epubData() : ext == "pdf" ? try doc.pdfData() : ext == "md" ? doc.markdownData() : try doc.exportData(TextDocument.documentType(for: ext == "doc" ? "com.microsoft.word.doc" : ext))
        try data.write(to: output, options: .atomic)
        print("\(ext): \(data.count) bytes")
    } catch {
        fputs("DOC42 output error: \(error.localizedDescription)\n", stderr)
        exit(3)
    }
    exit(0)
}

// Test hooks: --stats, --toc, --replace, --demo, --dump (see CLI.swift).
if try CLI.run(CommandLine.arguments) { exit(0) }

let app = NSApplication.shared
let documentController = DocDocumentController()
let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
