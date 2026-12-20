import SwiftUI
import UIKit
import WebKit

// EML42 on iPhone and iPad: small shared pieces (avatar, the All/Unread/Attachments tabs, the safe HTML reader).

/// Whether EML42 runs as the iPhone stack (the root's width class: the iPad's list and reading columns are narrow too,
/// but keep the iPad layout).
private struct EmlPhoneKey: EnvironmentKey { static let defaultValue = true }

/// Whether the message sits beside the list in the combined app's own navigation bar (the list owns the title there).
private struct EmlInlineDetailKey: EnvironmentKey { static let defaultValue = false }

extension EnvironmentValues {
    var emlPhone: Bool {
        get { self[EmlPhoneKey.self] }
        set { self[EmlPhoneKey.self] = newValue }
    }

    var emlInlineDetail: Bool {
        get { self[EmlInlineDetailKey.self] }
        set { self[EmlInlineDetailKey.self] = newValue }
    }
}

extension View {
    /// An empty, inline title for a detail screen, unless the detail shares the list's bar.
    @ViewBuilder
    func emlDetailTitle(_ inline: Bool) -> some View {
        if inline { self } else { self.navigationTitle("").navigationBarTitleDisplayMode(.inline) }
    }
}

/// A person: a filled circle with initials (avatars are the one place for full circles).
struct EmlAvatar: View {
    let name: String
    var side: CGFloat = 40

    var body: some View {
        Text(emlInitials(for: name))
            .font(.system(size: side * 0.38, weight: .semibold))
            .dynamicTypeSize(...DynamicTypeSize.xxLarge)
            .foregroundStyle(.white)
            .frame(width: side, height: side)
            .background(emlAvatarColor(for: name), in: Circle())
            .accessibilityHidden(true)
    }
}

/// The Mac's rounded-rect tab switch (radius 10, the selected tab tinted with the accent): All · Unread · Attachments.
struct EmlTabSwitch: View {
    @Binding var selection: EmlListFilter

    var body: some View {
        HStack(spacing: 2) {
            ForEach(EmlListFilter.allCases, id: \.self) { f in
                let on = f == selection
                Button { selection = f } label: {
                    Text(f.title)
                        .font(.subheadline.weight(on ? .semibold : .regular))
                        .foregroundStyle(on ? Theme.accentText : Theme.sub)
                        .lineLimit(1)
                        .minimumScaleFactor(0.75)
                        .padding(.horizontal, 10)
                        .frame(maxWidth: .infinity, minHeight: 32)
                        .background(RoundedRectangle(cornerRadius: Theme.buttonRadius - 2, style: .continuous)
                            .fill(on ? Theme.accent.opacity(0.16) : Color.clear))
                        .contentShape(RoundedRectangle(cornerRadius: Theme.buttonRadius - 2, style: .continuous))
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(on ? [.isSelected] : [])
                .accessibilityIdentifier("eml-filter-\(f.rawValue)")
            }
        }
        .padding(2)
        .background(RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous).fill(Theme.fill))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(tr("eml_show"))
    }
}

/// A small accent-tinted label button (the "Contact" chip next to the sender): radius 6, as on the Mac.
struct EmlChip: View {
    let icon: String
    let title: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 4) {
                KitIcon(name: icon, side: 13)
                Text(title).lineLimit(1)
            }
            .font(.footnote.weight(.medium))
            .foregroundStyle(Theme.accentText)
            .padding(.horizontal, 8).padding(.vertical, 4)
            .background(Theme.accent.opacity(0.14), in: RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

/// The file badge of an attachment: the OFF42 app's code on its colour (DOC, XLS, PDF, …).
struct EmlFileBadge: View {
    let filename: String
    var width: CGFloat = 36
    var height: CGFloat = 44

    var body: some View {
        let info = EmlApps.app(for: filename)
        Text(verbatim: info.code)
            .font(.system(size: width * 0.28, weight: .bold))
            .dynamicTypeSize(...DynamicTypeSize.large)
            .foregroundStyle(.white)
            .frame(width: width, height: height)
            .background(info.color, in: RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous))
            .accessibilityHidden(true)
    }
}

// MARK: - Safe HTML reader

/// The HTML of a message in a web view as tall as its content (the surrounding scroll view scrolls the whole message,
/// so attachments follow the text). Page scripts are off; remote content (images, styles, fonts, frames) is blocked by
/// a content rule list and a Content-Security-Policy until the user asks for it. Links open outside the app; mailto:
/// opens a new message.
struct EmlHTMLView: UIViewRepresentable {
    let html: String
    let allowRemote: Bool
    @Binding var height: CGFloat
    var onMailto: (String) -> Void = { _ in }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> WKWebView {
        let cfg = WKWebViewConfiguration()
        cfg.defaultWebpagePreferences.allowsContentJavaScript = false
        cfg.websiteDataStore = .nonPersistent()
        cfg.dataDetectorTypes = [.link, .phoneNumber]
        let wv = WKWebView(frame: .zero, configuration: cfg)
        wv.isOpaque = false
        wv.backgroundColor = .clear
        wv.scrollView.backgroundColor = .clear
        wv.scrollView.isScrollEnabled = false
        wv.scrollView.bounces = false
        wv.navigationDelegate = context.coordinator
        wv.accessibilityIdentifier = "eml-html"
        return wv
    }

    func updateUIView(_ wv: WKWebView, context: Context) {
        context.coordinator.parent = self
        context.coordinator.load(into: wv, html: html, allowRemote: allowRemote)
    }

    final class Coordinator: NSObject, WKNavigationDelegate {
        var parent: EmlHTMLView
        private var loaded = ""
        private var lastWidth: CGFloat = 0

        init(_ parent: EmlHTMLView) { self.parent = parent }

        func load(into wv: WKWebView, html: String, allowRemote: Bool) {
            let key = "\(allowRemote)|\(html)"
            if key == loaded {
                if abs(wv.bounds.width - lastWidth) > 0.5 { lastWidth = wv.bounds.width; measure(wv) }
                return
            }
            loaded = key
            let page = EmlHTML.page(html, allowRemote: allowRemote)
            let controller = wv.configuration.userContentController
            controller.removeAllContentRuleLists()
            if allowRemote {
                wv.loadHTMLString(page, baseURL: nil)
                return
            }
            EmlWebRules.blockRemote { [weak wv] list in
                guard let wv else { return }
                if let list { controller.add(list) }
                wv.loadHTMLString(page, baseURL: nil)
            }
        }

        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                     decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
            guard let url = action.request.url else { decisionHandler(.cancel); return }
            if action.navigationType == .linkActivated {
                decisionHandler(.cancel)
                if url.scheme?.lowercased() == "mailto" {
                    let to = url.absoluteString.dropFirst("mailto:".count).split(separator: "?").first.map(String.init) ?? ""
                    parent.onMailto(to.removingPercentEncoding ?? to)
                } else if ["http", "https", "tel"].contains(url.scheme?.lowercased() ?? "") {
                    UIApplication.shared.open(url)
                }
                return
            }
            // Only the message page itself loads in the reader.
            decisionHandler(url.scheme == "about" || url.scheme == "data" || action.targetFrame?.isMainFrame == false ? .allow : .cancel)
        }

        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
            lastWidth = webView.bounds.width
            measure(webView)
            for delay in [0.3, 1.0, 2.5] {
                DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self, weak webView] in
                    if let webView { self?.measure(webView) }
                }
            }
        }

        /// A script run by the app (page scripts stay disabled).
        func measure(_ webView: WKWebView) {
            webView.evaluateJavaScript("Math.ceil(document.getElementById('eml42-body').getBoundingClientRect().height)") { [weak self] value, _ in
                guard let self, let h = (value as? NSNumber).map({ CGFloat($0.doubleValue) }), h > 0 else { return }
                if abs(self.parent.height - h) > 1 { self.parent.height = h }
            }
        }
    }
}

/// The compiled rule list that blocks every network load in the reader (compiled once).
enum EmlWebRules {
    private static var cached: WKContentRuleList?
    private static var waiting: [(WKContentRuleList?) -> Void] = []

    static func blockRemote(_ done: @escaping (WKContentRuleList?) -> Void) {
        if let cached { done(cached); return }
        waiting.append(done)
        guard waiting.count == 1 else { return }
        let rules = """
        [{"trigger":{"url-filter":".*"},"action":{"type":"block"}},
         {"trigger":{"url-filter":"^(about|data):"},"action":{"type":"ignore-previous-rules"}}]
        """
        WKContentRuleListStore.default().compileContentRuleList(forIdentifier: "eml42-block-remote", encodedContentRuleList: rules) { list, _ in
            DispatchQueue.main.async {
                cached = list
                let all = waiting
                waiting = []
                all.forEach { $0(list) }
            }
        }
    }
}
