import Foundation
import AppKit
import PDFKit

/// Headless regressions for malformed PDFs and safe attachment extraction.
enum PDFSelfTest {
    static var failures = 0

    static func check(_ condition: Bool, _ message: String = "check", file: StaticString = #fileID, line: UInt = #line) {
        if !condition { failures += 1; print("FAIL \(file):\(line) \(message)") }
    }

    static func equal<T: Equatable>(_ actual: T, _ expected: T, _ message: String = "values differ", file: StaticString = #fileID, line: UInt = #line) {
        check(actual == expected, message, file: file, line: line)
    }

    static func rejects<T>(_ operation: @autoclosure () throws -> T, _ message: String = "expected an error", file: StaticString = #fileID, line: UInt = #line) {
        do { _ = try operation(); check(false, message, file: file, line: line) } catch {}
    }

    static func unwrap<T>(_ value: T?) throws -> T {
        guard let value else { throw NSError(domain: "PDF42.SelfTest", code: 1) }
        return value
    }

    static func testUnterminatedStringsAreRejected() {
        for input in ["<", "<0123", "(", "(text", "(text\\", "(nested(inner)"] {
            var lexer = PDFLexer(bytes: Array(input.utf8), pos: 0)
            rejects(try lexer.parse(), input)
        }
    }

    static func testValidStringsAndNestedObjectsStillParse() throws {
        let input = "<< /Text (outer(inner)\\)end) /Hex <012F> /Array [1 2 0 R /Name] >>"
        var lexer = PDFLexer(bytes: Array(input.utf8), pos: 0)
        let object = try lexer.parse()
        equal(object["Text"]?.serialized, "(outer(inner)\\)end)")
        equal(object["Hex"]?.serialized, "<012F>")
        equal(object["Array"]?.items?.count, 3)
    }

    static func testInvalidLexerOffsetsAreRejected() {
        for offset in [-1, 2, Int.max] {
            var lexer = PDFLexer(bytes: [0x30], pos: offset)
            equal(lexer.word(), "")
            check(!lexer.peek("0"))
            rejects(try lexer.parse())
        }
    }

    static func testExcessiveNestingIsRejected() {
        var lexer = PDFLexer(bytes: Array((String(repeating: "[", count: 1000) + "0" + String(repeating: "]", count: 1000)).utf8), pos: 0)
        rejects(try lexer.parse())
    }

    static func testInvalidCrossReferenceTablesAreRejected() {
        let cases = [
            "startxref\n-1", "startxref\n9223372036854775807",
            "xref\n0 -1\ntrailer\n<<>>\nstartxref\n0",
            "xref\n9223372036854775807 2\n0 0 n\n0 0 n\ntrailer\n<<>>\nstartxref\n0",
            "xref\n0 1\n-1 0 n\ntrailer\n<<>>\nstartxref\n0",
            "xref\n0 1\n9223372036854775807 0 n\ntrailer\n<<>>\nstartxref\n0",
            "xref\n0 0\ntrailer\n<< /Prev -1 >>\nstartxref\n0",
            "xref\n0 0\ntrailer\n<< /Prev 0 >>\nstartxref\n0",
        ]
        for input in cases { rejects(try PDFFileStructure(Data(input.utf8)), input) }
    }

    static func testValidCrossReferenceTableAndObject() throws {
        var input = "%PDF-1.4\n"
        let objectOffset = input.utf8.count
        input += "1 0 obj\n<< /Type /Catalog >>\nendobj\n"
        let xrefOffset = input.utf8.count
        input += "xref\n0 2\n0000000000 65535 f\n\(String(format: "%010d", objectOffset)) 00000 n\n"
        input += "trailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n\(xrefOffset)\n%%EOF"
        let file = try PDFFileStructure(Data(input.utf8))
        equal(try file.object(1)["Type"]?.nameValue, "Catalog")
        // Incremental saves keep older objects through /Prev and take newer versions first.
        input += "\n"
        let updatedObjectOffset = input.utf8.count
        input += "1 0 obj\n<< /Type /Catalog /Updated true >>\nendobj\n"
        let updatedXrefOffset = input.utf8.count
        input += "xref\n1 1\n\(String(format: "%010d", updatedObjectOffset)) 00000 n\n"
        input += "trailer\n<< /Size 2 /Root 1 0 R /Prev \(xrefOffset) >>\nstartxref\n\(updatedXrefOffset)\n%%EOF"
        let updated = try PDFFileStructure(Data(input.utf8))
        equal(try updated.object(1)["Updated"]?.serialized, "true")
    }

    static func testMalformedSignatureRangesDoNotCrash() {
        let cases = [
            "/ByteRange <", "/ByteRange (\\",
            "/ByteRange [0 1 9223372036854775807 1]",
            "%PDF-1.4\n<>\n/ByteRange [0 9 11 -1]",
            "%PDF-1.4\n<>\n/ByteRange [0 9 11 9223372036854775807]",
            "%PDF-1.4\n<>\n/ByteRange [0 9 /Invalid 11 0]",
        ]
        for input in cases { check(PDFSignatureVerifier.verify(Data(input.utf8)).isEmpty, input) }
    }

    static func testMalformedStreamLengthsUseBoundedFallback() throws {
        for length in [-1, Int.max] {
            var input = "%PDF-1.4\n"
            let rootOffset = input.utf8.count
            input += "1 0 obj\n<< /Type /Catalog /Metadata 2 0 R >>\nendobj\n"
            let streamOffset = input.utf8.count
            input += "2 0 obj\n<< /Length \(length) >>\nstream\nabc\nendstream\nendobj\n"
            let xrefOffset = input.utf8.count
            input += "xref\n0 3\n0000000000 65535 f\n\(String(format: "%010d", rootOffset)) 00000 n\n\(String(format: "%010d", streamOffset)) 00000 n\n"
            input += "trailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n\(xrefOffset)\n%%EOF"
            let data = Data(input.utf8)
            let writer = try unwrap(Writer(data))
            equal(writer.stream(2)?.1, Array("abc".utf8))
            check(PDFCompactor.compact(data) != nil)
        }
    }

    static func testEmptySignatureIsReportedAsInvalid() {
        // /Contents may legally precede /ByteRange, including with a large gap.
        let input = "%PDF-1.4\n<>" + String(repeating: " ", count: 5000) + "/ByteRange [0 9 11 0]"
        let results = PDFSignatureVerifier.verify(Data(input.utf8))
        equal(results.count, 1)
        equal(results.first?.status, .invalid)
        check(results.first?.problem != nil)
    }

    static func testUntrustedNamesBecomeSingleFileNames() {
        let cases = ["../../secret.txt": "secret.txt", "/tmp/test.txt": "test.txt",
                     "C:\\folder\\report.pdf": "report.pdf", "..": "Attachment", ".": "Attachment",
                     "": "Attachment", "nested/": "Attachment", "bad\u{0000}name.txt": "bad_name.txt",
                     "Отчёт.pdf": "Отчёт.pdf"]
        for (name, expected) in cases { equal(AttachmentExport.fileName(name), expected) }
    }

    static func testExtractionStaysInsideDirectoryAndPreservesExistingFiles() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let destination = root.appendingPathComponent("attachments")
        try FileManager.default.createDirectory(at: destination, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let original = root.appendingPathComponent("report.txt")
        try Data("original".utf8).write(to: original)
        // A pre-existing symlink must not redirect extraction outside the destination either.
        try FileManager.default.createSymbolicLink(at: destination.appendingPathComponent("report.txt"), withDestinationURL: original)
        let extracted = try AttachmentExport.write(Data("first".utf8), name: "../report.txt", to: destination)
        let duplicate = try AttachmentExport.write(Data("second".utf8), name: "report.txt", to: destination)
        equal(extracted.lastPathComponent, "report (2).txt")
        equal(duplicate.lastPathComponent, "report (3).txt")
        equal(extracted.deletingLastPathComponent().standardizedFileURL, destination.standardizedFileURL)
        equal(try String(contentsOf: original, encoding: .utf8), "original")
        equal(try String(contentsOf: extracted, encoding: .utf8), "first")
        equal(try String(contentsOf: duplicate, encoding: .utf8), "second")
    }

    static func testPageMarkHelpers() {
        let forms = [1: "лист", 2: "листа", 4: "листа", 5: "листов", 11: "листов", 14: "листов", 21: "лист", 22: "листа", 111: "листов", 1001: "лист"]
        for (n, form) in forms { equal(PageMarks.russianPlural(n, "лист", "листа", "листов"), form, "\(n)") }
        check(PageMarks.certificationText(sheets: 12, signatory: "", date: Date(), language: .ru).joined(separator: " ").contains("12 (двенадцать) листов"))
        check(PageMarks.certificationText(sheets: 3, signatory: "", date: Date(), language: .tr).joined(separator: " ").contains("3 (üç) yaprak"))
        let slices = PageMarks.sliceColumns(width: 1000, count: 7)
        equal(slices.map(\.count).reduce(0, +), 1000)
        check(zip(slices, slices.dropFirst()).allSatisfy { $0.upperBound == $1.lowerBound })
        equal(PageMarks.Corner.topLeft.rect(CGSize(width: 50, height: 20), in: CGSize(width: 600, height: 800), margin: 10),
              CGRect(x: 10, y: 770, width: 50, height: 20))
        // Displayed ↔ page space on every rotation.
        for rotation in [0, 90, 180, 270] {
            let page = PDFPage()
            page.setBounds(CGRect(x: 0, y: 0, width: 595, height: 842), for: .mediaBox)
            page.rotation = rotation
            let display = CGRect(x: 20, y: 30, width: 100, height: 40)
            let back = PageMarks.displayRect(PageMarks.pageRect(display, on: page), on: page)
            check(abs(back.minX - display.minX) < 0.01 && abs(back.minY - display.minY) < 0.01 && abs(back.width - 100) < 0.01, "rotation \(rotation)")
            let size = PageMarks.displaySize(page)
            equal(size.width, rotation % 180 == 0 ? 595 : 842, "displayed width at \(rotation)")
        }
    }

    /// Find and Redact sets (approved 2026-12-08): phone numbers, e-mail, Luhn-valid card numbers, passports, names.
    static func testRedactionSets() {
        let text = "Call +7 (912) 345-67-89 or mail anna.k@example.com. Card 4111 1111 1111 1111, not 4111 1111 1111 1112. Passport 45 01 123456. Date 2026-12-08."
        func found(_ p: RedactInspector.Preset) -> [String] {
            RedactInspector.ranges(of: p, in: text).map { (text as NSString).substring(with: $0) }
        }
        equal(found(.emails), ["anna.k@example.com"], "e-mail")
        check(found(.phones).contains { $0.contains("912") }, "phone")
        check(!found(.phones).contains { $0.contains("2026") }, "a date is not a phone number")
        equal(found(.cards), ["4111 1111 1111 1111"], "only Luhn-valid card numbers")
        check(found(.passports).contains("45 01 123456"), "passport series and number")
        check(RedactInspector.luhn("79927398713") == false, "Luhn needs 13–19 digits")
        let names = RedactInspector.ranges(of: .names, in: "The contract was signed by John Smith in London.")
            .map { ("The contract was signed by John Smith in London." as NSString).substring(with: $0) }
        check(names.contains { $0.contains("Smith") }, "personal names: \(names)")
        // Matches map to page text: a one-page PDF with an e-mail finds one selection.
        let data = NSMutableData()
        var box = CGRect(x: 0, y: 0, width: 300, height: 200)
        if let consumer = CGDataConsumer(data: data), let ctx = CGContext(consumer: consumer, mediaBox: &box, nil) {
            ctx.beginPDFPage(nil)
            let ns = NSGraphicsContext(cgContext: ctx, flipped: false)
            NSGraphicsContext.saveGraphicsState(); NSGraphicsContext.current = ns
            ("Write to anna.k@example.com today" as NSString).draw(at: CGPoint(x: 20, y: 100), withAttributes: [.font: NSFont.systemFont(ofSize: 12)])
            NSGraphicsContext.restoreGraphicsState()
            ctx.endPDFPage(); ctx.closePDF()
        }
        if let pdf = PDFDocument(data: data as Data) {
            let matches = RedactInspector.find(in: pdf, text: "", presets: [.emails])
            equal(matches.count, 1, "e-mail found on the page")
            equal(matches.first?.text, "anna.k@example.com")
        } else { check(false, "fixture PDF") }
    }

    enum Scope: String { case selftest, core, localSigning }

    static func run(_ scope: Scope = .selftest) -> Int32 {
        failures = 0
        let core: [(String, () throws -> Void)] = [
            ("testUnterminatedStringsAreRejected", testUnterminatedStringsAreRejected),
            ("testValidStringsAndNestedObjectsStillParse", testValidStringsAndNestedObjectsStillParse),
            ("testInvalidLexerOffsetsAreRejected", testInvalidLexerOffsetsAreRejected),
            ("testExcessiveNestingIsRejected", testExcessiveNestingIsRejected),
            ("testInvalidCrossReferenceTablesAreRejected", testInvalidCrossReferenceTablesAreRejected),
            ("testValidCrossReferenceTableAndObject", testValidCrossReferenceTableAndObject),
            ("testMalformedSignatureRangesDoNotCrash", testMalformedSignatureRangesDoNotCrash),
            ("testMalformedStreamLengthsUseBoundedFallback", testMalformedStreamLengthsUseBoundedFallback),
            ("testEmptySignatureIsReportedAsInvalid", testEmptySignatureIsReportedAsInvalid),
            ("testUntrustedNamesBecomeSingleFileNames", testUntrustedNamesBecomeSingleFileNames),
            ("testExtractionStaysInsideDirectoryAndPreservesExistingFiles", testExtractionStaysInsideDirectoryAndPreservesExistingFiles),
            ("testDERObjectIdentifiers", testDERObjectIdentifiers),
            ("testIncrementalStreamsRoundTrip", testIncrementalStreamsRoundTrip),
            ("testGOSTReferenceCMSIsParsed", testGOSTReferenceCMSIsParsed),
            ("testCertmgrListIsParsed", testCertmgrListIsParsed),
            ("testPowerOfAttorneyIsParsed", testPowerOfAttorneyIsParsed),
            ("testPageMarkHelpers", testPageMarkHelpers),
            ("testRedactionSets", testRedactionSets),
        ]
        let signing: [(String, () throws -> Void)] = [
            ("testPAdESBaselineSignature", testPAdESBaselineSignature),
            ("testRevocationCoverageByCRL", testRevocationCoverageByCRL),
            ("testGOSTSignatureInPDFWithoutCSPIsNotChecked", testGOSTSignatureInPDFWithoutCSPIsNotChecked),
            ("testSignatureAppearanceUsesFreshImpressions", testSignatureAppearanceUsesFreshImpressions),
            ("testBatchSigningSignsEveryFileAndReportsFailures", testBatchSigningSignsEveryFileAndReportsFailures),
            ("testVerificationReportListsSignatureDetails", testVerificationReportListsSignatureDetails),
            ("testCompletionCertificateRoundTrip", testCompletionCertificateRoundTrip),
        ]
        let checks: [(String, () throws -> Void)]
        switch scope {
        case .core: checks = core
        case .localSigning: checks = signing
        case .selftest:
            checks = core + signing + [("testCertificateRequestAndEnclaveSignature", testCertificateRequestAndEnclaveSignature)]
        }
        for (name, run) in checks {
            let before = failures
            print("RUN \(name)")
            fflush(stdout)
            let start = ProcessInfo.processInfo.systemUptime
            do { try autoreleasepool(invoking: run) } catch { check(false, "\(name): \(error)") }
            let ms = Int((ProcessInfo.processInfo.systemUptime - start) * 1000)
            print("\(failures == before ? "PASS" : "FAIL") \(name) (\(ms) ms)")
        }
        print("PDF42 \(scope.rawValue): \(checks.count) groups, \(failures) failures")
        return failures == 0 ? 0 : 1
    }
}
