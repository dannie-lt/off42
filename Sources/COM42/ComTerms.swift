import AppKit
import Foundation
import Shared
import SwiftUI

// MARK: - COM42 terms of use (https://off42.cc/<language>/terms/)
//
// App stores require that users of calls and chats accept terms with the rules and the way to report before they create
// or share content. COM42 asks once per version of the terms, for guests too, before the first message, file, reaction,
// room or call (starting, joining by link or answering). The acceptance is kept in `terms.json` beside comstore.json:
// the version and when it was accepted. A new version (a new effective date on the site) asks again. The iPhone and
// iPad app (ios/OFF42/Views/Suite/ComTerms.swift) keeps the same file and rules.

struct ComTermsAcceptance: Codable, Equatable {
    var version: String
    var acceptedAt: Date
}

enum ComTerms {
    /// The effective date of the published terms (off42-site `terms.updated`). Change it with every new version.
    static let version = "2026-12-20"
    static let fileName = "terms.json"
    static let siteLanguages = Language.allCases.map(\.rawValue)

    /// The terms page in the site language matching `language` (the site has the app's twenty languages).
    static func url(language: String) -> URL {
        let code = Language.matching(language)?.rawValue ?? "en"
        return URL(string: "https://off42.cc/\(siteLanguages.contains(code) ? code : "en")/terms/")!
    }

    static var url: URL { url(language: Language.current.rawValue) }

    /// The version as the date it took effect, for display ("December 20, 2026").
    static func versionDate(_ version: String) -> Date? {
        let f = DateFormatter()
        f.calendar = Calendar(identifier: .gregorian)
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = TimeZone(identifier: "UTC")
        f.dateFormat = "yyyy-MM-dd"
        return f.date(from: version)
    }

    static func displayDate(_ date: Date, language: Language = .current) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: language.rawValue)
        f.timeZone = TimeZone(identifier: "UTC")
        f.dateStyle = .long
        f.timeStyle = .none
        return f.string(from: date)
    }

    static func displayVersion(_ version: String, language: Language = .current) -> String {
        versionDate(version).map { displayDate($0, language: language) } ?? version
    }
}

/// Asks for the terms before an action that sends or creates something, and runs it once they are accepted.
final class ComTermsGate {
    let root: URL
    let version: String
    /// The action waiting for the user's answer (only the latest one is kept).
    private(set) var pending: (() -> Void)?
    /// Called when the terms have to be shown.
    var onAsk: (() -> Void)?

    init(root: URL, version: String = ComTerms.version) {
        self.root = root
        self.version = version
    }

    var fileURL: URL { root.appendingPathComponent(ComTerms.fileName) }

    var acceptance: ComTermsAcceptance? {
        guard let data = try? Data(contentsOf: fileURL) else { return nil }
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        return try? decoder.decode(ComTermsAcceptance.self, from: data)
    }

    var isAccepted: Bool { acceptance?.version == version }

    /// An older version was accepted: the sheet says that the terms changed.
    var acceptedOlderVersion: Bool {
        guard let accepted = acceptance?.version else { return false }
        return accepted != version
    }

    /// Runs `action` now when the current terms are accepted (true); otherwise keeps it and asks (false).
    @discardableResult
    func require(_ action: @escaping () -> Void) -> Bool {
        if isAccepted { action(); return true }
        pending = action
        onAsk?()
        return false
    }

    /// "I Agree": saves the version and runs the waiting action.
    func agree(date: Date = Date()) {
        accept(date: date)
        let action = pending
        pending = nil
        action?()
    }

    /// "Cancel": nothing is sent or created.
    func cancel() { pending = nil }

    func accept(date: Date = Date()) {
        try? FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        if let data = try? encoder.encode(ComTermsAcceptance(version: version, acceptedAt: date)) {
            try? data.write(to: fileURL, options: .atomic)
        }
    }
}

// MARK: - Sheet and settings

/// The rules in short, as the sheet lists them.
enum ComTermsSummary {
    static var points: [String] {
        [
            L("COM42 is for people aged 13 and over."),
            L("Don’t send illegal content, harassment, hate, sexual content involving minors, spam, scams, malware or content you have no right to share, and don’t pretend to be someone else."),
            L("You are responsible for what you send and share in chats and calls."),
            L("Report people and messages with Report… or by email to %@. Reports are reviewed, usually within 24 hours on working days, and people who break the rules can lose access.", ComReport.address),
            L("You can block anyone on this device. Hosts can remove people from their calls."),
        ]
    }
}

struct ComTermsSheet: View {
    let changed: Bool
    let agree: () -> Void
    let cancel: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(L("COM42 Terms of Use")).font(.title3.bold())
            Text(changed ? L("The COM42 terms of use have changed. Please review them and agree to continue.")
                         : L("Before you send messages or files or make calls, please agree to the COM42 terms of use."))
                .fixedSize(horizontal: false, vertical: true)
            VStack(alignment: .leading, spacing: 10) {
                ForEach(Array(ComTermsSummary.points.enumerated()), id: \.offset) { _, point in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text("•").foregroundStyle(.secondary)
                        Text(point).font(.callout).fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            .accessibilityIdentifier("com-terms-summary")
            Link(L("Read the Terms of Use"), destination: ComTerms.url)
                .accessibilityIdentifier("com-terms-link")
            HStack {
                Spacer()
                Button(L("Cancel")) { cancel() }
                    .keyboardShortcut(.cancelAction)
                    .accessibilityIdentifier("com-terms-cancel")
                Button(L("I Agree")) { agree() }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("com-terms-agree")
            }
        }
        .padding(22)
        .frame(width: 460)
    }
}

/// "Terms of Use" in COM42 settings: the accepted version and the link.
struct ComTermsSection: View {
    @ObservedObject private var state = ComAppState.shared

    var body: some View {
        Section(L("Terms of Use")) {
            Group {
                if let accepted = state.termsAcceptance {
                    Text(L("Version of %@, accepted on %@", ComTerms.displayVersion(accepted.version),
                           ComTerms.displayDate(accepted.acceptedAt)))
                } else {
                    Text(L("Not accepted yet. COM42 asks before your first message, file or call."))
                }
            }
            .foregroundStyle(.secondary)
            .accessibilityIdentifier("com-terms-status")
            Link(L("Read the Terms of Use"), destination: ComTerms.url)
        }
    }
}

// MARK: - Self-test

enum ComTermsSelfTest {
    static func run(_ check: (Bool, String) -> Void) {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("com42-terms-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let gate = ComTermsGate(root: folder)
        var asked = 0, sent: [String] = []
        gate.onAsk = { asked += 1 }
        check(!gate.isAccepted && gate.acceptance == nil && !gate.acceptedOlderVersion, "The terms start unaccepted")
        check(!gate.require { sent.append("first") } && sent.isEmpty && asked == 1,
              "The first message waits for the terms and nothing is sent")
        gate.cancel()
        check(sent.isEmpty && !gate.isAccepted && gate.pending == nil && !FileManager.default.fileExists(atPath: gate.fileURL.path),
              "Cancel sends nothing and accepts nothing")
        _ = gate.require { sent.append("second") }
        let when = Date(timeIntervalSince1970: 1_797_724_800)
        gate.agree(date: when)
        check(sent == ["second"] && gate.isAccepted && gate.acceptance == ComTermsAcceptance(version: ComTerms.version, acceptedAt: when),
              "I Agree saves the version and date and sends the waiting message once")
        check(gate.require { sent.append("third") } && sent == ["second", "third"] && asked == 2,
              "With the terms accepted, sending is not interrupted again")
        check(ComTermsGate(root: folder).isAccepted, "The acceptance is kept across launches")
        let next = ComTermsGate(root: folder, version: "2027-06-01")
        check(!next.isAccepted && next.acceptedOlderVersion && !next.require { sent.append("new") } && sent.count == 2,
              "A new version of the terms asks again")
        try? Data("{".utf8).write(to: gate.fileURL)
        check(!ComTermsGate(root: folder).isAccepted, "An unreadable acceptance file counts as not accepted")
        check(ComTerms.url(language: "zh-Hant").absoluteString == "https://off42.cc/zh-Hant/terms/"
              && ComTerms.url(language: "zh-TW").absoluteString == "https://off42.cc/zh-Hant/terms/"
              && ComTerms.url(language: "ar").absoluteString == "https://off42.cc/ar/terms/"
              && ComTerms.url(language: "tl").absoluteString == "https://off42.cc/fil/terms/"
              && ComTerms.url(language: "xx").absoluteString == "https://off42.cc/en/terms/",
              "The terms link opens the site page in the app's language")
        check(ComTerms.versionDate(ComTerms.version) != nil
              && ComTerms.displayVersion("2026-12-20", language: .en) == "December 20, 2026",
              "The terms version is shown as its effective date")
        check(ComTermsSummary.points.count == 5 && ComTermsSummary.points[3].contains(ComReport.address),
              "The summary lists the rules and the report address")
        // Every language has the sheet's texts (not English fallbacks).
        let keys = ["COM42 Terms of Use", "I Agree", "Read the Terms of Use", "COM42 is for people aged 13 and over."]
        check(Language.allCases.filter { $0 != .en }.allSatisfy { lang in keys.allSatisfy { Localization.lookup($0, language: lang) != $0 } },
              "The terms sheet is translated into every language")
    }
}
