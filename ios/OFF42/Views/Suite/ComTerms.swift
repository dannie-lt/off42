import SwiftUI
import UIKit

// MARK: - COM42 terms of use (https://off42.cc/<language>/terms/), the Mac's Sources/COM42/ComTerms.swift
//
// App stores require that users of calls and chats accept terms with the rules and the way to report before they create
// or share content. COM42 asks once per version of the terms, for guests too, before the first message, file, reaction,
// room or call (starting, joining by link or answering). The acceptance is kept in `terms.json` in COM42's data folder
// (the version and when it was accepted); a new version (a new effective date on the site) asks again.

struct ComTermsAcceptance: Codable, Equatable {
    var version: String
    var acceptedAt: Date
}

enum ComTerms {
    /// The effective date of the published terms (off42-site `terms.updated`). Change it with every new version.
    static let version = "2026-12-20"
    static let fileName = "terms.json"
    static let siteLanguages = ["en", "zh-Hans", "zh-Hant", "es", "ar", "fr", "pt", "id", "ru", "de", "ja", "vi", "tr", "fil",
                                "ko", "th", "it", "pl", "ms", "hu"]

    /// The terms page in the site language of `preferred` (the app's localization by default).
    static func url(preferred: [String] = Bundle.main.preferredLocalizations) -> URL {
        let code = siteLanguage(preferred)
        return URL(string: "https://off42.cc/\(siteLanguages.contains(code) ? code : "en")/terms/")!
    }

    static func versionDate(_ version: String) -> Date? {
        let f = DateFormatter()
        f.calendar = Calendar(identifier: .gregorian)
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = TimeZone(identifier: "UTC")
        f.dateFormat = "yyyy-MM-dd"
        return f.date(from: version)
    }

    static func displayDate(_ date: Date, locale: Locale = .current) -> String {
        let f = DateFormatter()
        f.locale = locale
        f.timeZone = TimeZone(identifier: "UTC")
        f.dateStyle = .long
        f.timeStyle = .none
        return f.string(from: date)
    }

    /// The version as the date it took effect ("December 20, 2026").
    static func displayVersion(_ version: String, locale: Locale = .current) -> String {
        versionDate(version).map { displayDate($0, locale: locale) } ?? version
    }

    /// The rules in short, as the sheet lists them.
    static var summary: [String] {
        [tr("com_terms_age"), tr("com_terms_rules"), tr("com_terms_responsibility"), tr("com_terms_report", ComReport.address),
         tr("com_terms_block")]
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

struct ComTermsSheet: View {
    @ObservedObject var state: ComAppState

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    Text(state.terms.acceptedOlderVersion ? tr("com_terms_changed") : tr("com_terms_intro"))
                        .font(.body)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("com-terms-intro")
                    VStack(alignment: .leading, spacing: 12) {
                        ForEach(Array(ComTerms.summary.enumerated()), id: \.offset) { _, point in
                            HStack(alignment: .firstTextBaseline, spacing: 10) {
                                Circle().fill(Theme.accent).frame(width: 6, height: 6).alignmentGuide(.firstTextBaseline) { $0[.bottom] + 1 }
                                Text(point).font(.subheadline).fixedSize(horizontal: false, vertical: true)
                            }
                        }
                    }
                    .padding(14)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
                    .accessibilityElement(children: .combine)
                    .accessibilityIdentifier("com-terms-summary")
                    Link(destination: ComTerms.url()) {
                        Label(tr("com_terms_read"), suite: "link")
                    }
                    .accessibilityIdentifier("com-terms-link")
                    Button { state.agreeToTerms() } label: {
                        Text(tr("com_terms_agree")).frame(maxWidth: .infinity)
                    }
                    .buttonStyle(ComCardButtonStyle(primary: true))
                    .accessibilityIdentifier("com-terms-agree")
                }
                .padding(20)
            }
            .navigationTitle(tr("com_terms_title"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(tr("cancel")) { state.cancelTerms() }.accessibilityIdentifier("com-terms-cancel")
                }
            }
        }
        .presentationDetents([.large])
        // Only "I Agree" or Cancel answer: a swipe would leave the message neither sent nor refused.
        .interactiveDismissDisabled()
        .accessibilityIdentifier("com-terms-sheet")
    }
}

/// "Terms of Use" in COM42 settings: the accepted version and the link.
struct ComTermsSection: View {
    @ObservedObject var state: ComAppState

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(tr("com_terms_section")).font(.subheadline.weight(.semibold))
            Group {
                if let accepted = state.termsAcceptance {
                    Text(tr("com_terms_accepted", ComTerms.displayVersion(accepted.version), ComTerms.displayDate(accepted.acceptedAt)))
                } else {
                    Text(tr("com_terms_not_accepted"))
                }
            }
            .font(.footnote).foregroundStyle(Theme.sub)
            .accessibilityIdentifier("com-terms-status")
            Link(tr("com_terms_read"), destination: ComTerms.url())
                .accessibilityIdentifier("com-terms-settings-link")
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("com-terms")
    }
}

extension ComAppState {
    /// True when the current terms are accepted; otherwise asks for them and runs `retry` after "I Agree".
    func termsAccepted(orRetry retry: @escaping () -> Void) -> Bool {
        if terms.isAccepted { return true }
        terms.require(retry)
        return false
    }

    /// Shows the terms once no other sheet is on screen (a sheet that started the action may still be closing).
    func presentTerms(attempt: Int = 0) {
        let presented = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
            .flatMap(\.windows).contains { $0.isKeyWindow && $0.rootViewController?.presentedViewController != nil }
        if presented && attempt < 12 {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) { [weak self] in self?.presentTerms(attempt: attempt + 1) }
        } else {
            showTerms = true
        }
    }

    func agreeToTerms() {
        showTerms = false
        // The waiting action runs after the sheet has closed (it may open the call screen or the mail composer).
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.45) { [weak self] in
            guard let self else { return }
            self.terms.agree()
            self.termsAcceptance = self.terms.acceptance
        }
    }

    func cancelTerms() {
        showTerms = false
        terms.cancel()
    }
}
