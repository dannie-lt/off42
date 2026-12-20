import XCTest
@testable import OFF42

/// COM42 terms of use (ComTerms.swift, the Mac's ComTermsSelfTest): nothing is sent before the terms are accepted,
/// Cancel sends nothing, I Agree saves the version and sends once, a new version asks again, the link's language.
final class ComTermsTests: XCTestCase {
    private var folder: URL!

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("com-terms-\(UUID().uuidString)", isDirectory: true)
    }

    override func tearDownWithError() throws { try? FileManager.default.removeItem(at: folder) }

    func testTheFirstMessageWaitsForTheTermsAndCancelSendsNothing() {
        let gate = ComTermsGate(root: folder)
        var asked = 0, sent: [String] = []
        gate.onAsk = { asked += 1 }
        XCTAssertFalse(gate.isAccepted)
        XCTAssertNil(gate.acceptance)
        XCTAssertFalse(gate.acceptedOlderVersion)
        XCTAssertFalse(gate.require { sent.append("first") })
        XCTAssertEqual(sent, [], "nothing is sent before the terms are accepted")
        XCTAssertEqual(asked, 1, "the terms are shown")
        gate.cancel()
        XCTAssertEqual(sent, [])
        XCTAssertFalse(gate.isAccepted)
        XCTAssertNil(gate.pending)
        XCTAssertFalse(FileManager.default.fileExists(atPath: gate.fileURL.path), "Cancel accepts nothing")
    }

    func testIAgreeSavesTheVersionAndSendsOnce() {
        let gate = ComTermsGate(root: folder)
        var sent: [String] = []
        _ = gate.require { sent.append("hello") }
        let when = Date(timeIntervalSince1970: 1_797_724_800)
        gate.agree(date: when)
        XCTAssertEqual(sent, ["hello"])
        XCTAssertEqual(gate.acceptance, ComTermsAcceptance(version: ComTerms.version, acceptedAt: when))
        XCTAssertTrue(gate.require { sent.append("again") }, "accepted terms do not interrupt again")
        XCTAssertEqual(sent, ["hello", "again"])
        XCTAssertTrue(ComTermsGate(root: folder).isAccepted, "kept across launches")
    }

    func testANewVersionAsksAgain() {
        ComTermsGate(root: folder).accept()
        let next = ComTermsGate(root: folder, version: "2027-06-01")
        var sent = 0
        XCTAssertFalse(next.isAccepted)
        XCTAssertTrue(next.acceptedOlderVersion, "the sheet says the terms changed")
        XCTAssertFalse(next.require { sent += 1 })
        XCTAssertEqual(sent, 0)
        try? Data("{".utf8).write(to: next.fileURL)
        XCTAssertFalse(ComTermsGate(root: folder).isAccepted, "an unreadable file counts as not accepted")
    }

    func testTheLinkOpensTheSitePageInTheAppsLanguage() {
        XCTAssertEqual(ComTerms.url(preferred: ["zh-Hant"]).absoluteString, "https://off42.cc/zh-Hant/terms/")
        XCTAssertEqual(ComTerms.url(preferred: ["zh-HK"]).absoluteString, "https://off42.cc/zh-Hant/terms/")
        XCTAssertEqual(ComTerms.url(preferred: ["ar"]).absoluteString, "https://off42.cc/ar/terms/")
        XCTAssertEqual(ComTerms.url(preferred: ["pt-BR"]).absoluteString, "https://off42.cc/pt/terms/")
        XCTAssertEqual(ComTerms.url(preferred: ["tl"]).absoluteString, "https://off42.cc/fil/terms/")
        XCTAssertEqual(ComTerms.url(preferred: ["xx"]).absoluteString, "https://off42.cc/en/terms/")
        XCTAssertEqual(ComTerms.siteLanguages.count, 20)
        XCTAssertEqual(ComTerms.displayVersion("2026-12-20", locale: Locale(identifier: "en_US")), "December 20, 2026")
    }

    func testTheSummaryIsTranslatedWithTheReportAddress() throws {
        XCTAssertEqual(ComTerms.summary.count, 5)
        XCTAssertTrue(ComTerms.summary[3].contains(ComReport.address))
        // Every language has the sheet's texts, with the email in place of the placeholder.
        for lang in ComTerms.siteLanguages {
            let path = try XCTUnwrap(Bundle.main.path(forResource: lang, ofType: "lproj"), lang)
            let bundle = try XCTUnwrap(Bundle(path: path))
            for key in ["com_terms_title", "com_terms_intro", "com_terms_agree", "com_terms_report", "com_terms_accepted"] {
                let value = bundle.localizedString(forKey: key, value: "MISSING", table: nil)
                XCTAssertNotEqual(value, "MISSING", "\(lang) \(key)")
                XCTAssertNotEqual(value, key, "\(lang) \(key)")
            }
            XCTAssertTrue(bundle.localizedString(forKey: "com_terms_report", value: nil, table: nil).contains("%@"), lang)
        }
    }
}
