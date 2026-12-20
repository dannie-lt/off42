import AppKit
import AVFoundation
import Combine
import Shared
import SwiftUI

/// Which OFF42 app opens a file from a chat, so a card can say so and open it there.
enum Off42Apps {
    struct App { let name: String; let bundleId: String; let badge: String; let color: Color }

    static func app(for ext: String) -> App? {
        switch ext.lowercased() {
        case "doc", "docx", "odt", "rtf", "md", "txt", "pages":
            return App(name: "DOC42", bundleId: "com.sfzorin.doc42", badge: "DOC", color: .blue)
        case "xls", "xlsx", "ods", "csv", "tsv", "numbers":
            return App(name: "XLS42", bundleId: "com.sfzorin.xls42", badge: "XLS", color: .green)
        case "ppt", "pptx", "odp", "key":
            return App(name: "PPT42", bundleId: "com.sfzorin.ppt42", badge: "PPT", color: .orange)
        case "pdf":
            return App(name: "PDF42", bundleId: "com.sfzorin.pdf42", badge: "PDF", color: .red)
        case "png", "jpg", "jpeg", "heic", "gif", "tif", "tiff", "webp", "bmp":
            return App(name: "IMG42", bundleId: "com.sfzorin.img42", badge: "IMG", color: .purple)
        case "ics":
            return App(name: "CAL42", bundleId: "com.sfzorin.cal42", badge: "CAL", color: .red)
        case "eml":
            return App(name: "EML42", bundleId: "com.sfzorin.eml42", badge: "EML", color: .teal)
        default:
            return nil
        }
    }

    /// Opens in the matching OFF42 app when it is installed, otherwise in the system default.
    static func open(_ url: URL) {
        if let app = app(for: url.pathExtension),
           let appURL = NSWorkspace.shared.urlForApplication(withBundleIdentifier: app.bundleId) {
            NSWorkspace.shared.open([url], withApplicationAt: appURL, configuration: NSWorkspace.OpenConfiguration())
        } else {
            NSWorkspace.shared.open(url)
        }
    }
}

/// The few fields of an iCalendar invitation a chat card shows.
struct ICSSummary {
    var title: String?
    var start: Date?
    var end: Date?

    static func read(_ url: URL) -> ICSSummary? {
        guard let text = try? String(contentsOf: url, encoding: .utf8) else { return nil }
        return parse(text)
    }

    static func parse(_ text: String) -> ICSSummary? {
        var out = ICSSummary()
        for raw in text.components(separatedBy: .newlines) {
            let line = raw.trimmingCharacters(in: .whitespaces)
            guard let colon = line.firstIndex(of: ":") else { continue }
            let key = line[..<colon].split(separator: ";").first.map(String.init)?.uppercased() ?? ""
            let value = String(line[line.index(after: colon)...])
            switch key {
            case "SUMMARY" where out.title == nil: out.title = value
            case "DTSTART" where out.start == nil: out.start = date(value)
            case "DTEND" where out.end == nil: out.end = date(value)
            default: break
            }
        }
        return out.title == nil && out.start == nil ? nil : out
    }

    static func date(_ v: String) -> Date? {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        if v.hasSuffix("Z") {
            f.timeZone = TimeZone(identifier: "UTC")
            f.dateFormat = "yyyyMMdd'T'HHmmss'Z'"
        } else if v.count == 8 {
            f.dateFormat = "yyyyMMdd"
        } else {
            f.dateFormat = "yyyyMMdd'T'HHmmss"
        }
        return f.date(from: v)
    }
}

/// Voice messages: records AAC to a temporary file that is then sent like any attachment.
final class VoiceRecorder: NSObject, ObservableObject {
    @Published private(set) var isRecording = false
    @Published private(set) var elapsed: TimeInterval = 0
    private var recorder: AVAudioRecorder?
    private var timer: Timer?
    private var fileURL: URL?

    var elapsedText: String { String(format: "%d:%02d", Int(elapsed) / 60, Int(elapsed) % 60) }

    func start(_ completion: @escaping (Bool) -> Void) {
        AVCaptureDevice.requestAccess(for: .audio) { granted in
            DispatchQueue.main.async {
                guard granted else { completion(false); return }
                completion(self.begin())
            }
        }
    }

    private func begin() -> Bool {
        let stamp = Int(Date().timeIntervalSince1970)
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("\(L("Voice message")) \(stamp).m4a")
        let settings: [String: Any] = [
            AVFormatIDKey: kAudioFormatMPEG4AAC,
            AVSampleRateKey: 44_100,
            AVNumberOfChannelsKey: 1,
            AVEncoderAudioQualityKey: AVAudioQuality.medium.rawValue,
        ]
        guard let rec = try? AVAudioRecorder(url: url, settings: settings), rec.record() else { return false }
        recorder = rec
        fileURL = url
        elapsed = 0
        isRecording = true
        timer = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
            self?.elapsed = self?.recorder?.currentTime ?? 0
        }
        return true
    }

    /// Stops and returns the recording (nil if nothing usable was recorded).
    func stop() -> URL? {
        let long = (recorder?.currentTime ?? 0) >= 0.5
        finish()
        return long ? fileURL : nil
    }

    func cancel() {
        finish()
        if let url = fileURL { try? FileManager.default.removeItem(at: url) }
        fileURL = nil
    }

    private func finish() {
        recorder?.stop()
        recorder = nil
        timer?.invalidate()
        timer = nil
        isRecording = false
    }
}

/// Call events are stored as text in the language the app had when they happened (and peers may run another
/// language). Show them in the current language: recognise the known event texts in any language and re-localise.
enum ComSystemText {
    static let templates = [
        "Missed voice call", "Missed video call", "The call ended: everyone left.",
        "%@ joined the call", "%@ left the call", "%@ ended the call for everyone.",
    ]

    /// The English template and its argument (if any) when `body` is a known event text in any language.
    static func match(_ body: String) -> (template: String, argument: String?)? {
        let text = body.trimmingCharacters(in: .whitespacesAndNewlines)
        for template in templates {
            for language in Language.allCases {
                let t = Localization.lookup(template, language: language)
                if let r = t.range(of: "%@") {
                    let prefix = String(t[..<r.lowerBound]), suffix = String(t[r.upperBound...])
                    guard text.count > prefix.count + suffix.count, text.hasPrefix(prefix), text.hasSuffix(suffix) else { continue }
                    let arg = String(text.dropFirst(prefix.count).dropLast(suffix.count))
                    if !arg.isEmpty { return (template, arg) }
                } else if t == text {
                    return (template, nil)
                }
            }
        }
        return nil
    }

    /// The text to show for a stored system message or chat preview.
    static func display(_ body: String, language: Language = .current) -> String {
        guard let m = match(body) else { return body }
        let t = Localization.lookup(m.template, language: language)
        return m.argument.map { String(format: t, $0) } ?? t
    }

    /// true = missed voice call, false = missed video call, nil = something else.
    static func missedCall(_ body: String) -> Bool? {
        switch match(body)?.template {
        case "Missed voice call": return true
        case "Missed video call": return false
        default: return nil
        }
    }
}

/// The sidebar's Chats / Contacts / Calls switch: plain rounded-rect tabs, the selected one accent-tinted.
struct ComTabSwitch: View {
    @Binding var selection: ComSidebarTab
    let accent: Color
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 2) {
            ForEach(ComSidebarTab.allCases, id: \.self) { tab in
                let on = tab == selection
                Button { selection = tab } label: {
                    Text(tab.title)
                        .font(.system(size: 13, weight: on ? .semibold : .regular))
                        .foregroundStyle(on ? accent.comInk(scheme) : Color.secondary)
                        .lineLimit(1)
                        .minimumScaleFactor(0.85)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 5)
                        .background(RoundedRectangle(cornerRadius: Stage42.buttonRadius - 2, style: .continuous)
                            .fill(on ? accent.opacity(scheme == .dark ? 0.28 : 0.15) : Color.clear))
                        .contentShape(RoundedRectangle(cornerRadius: Stage42.buttonRadius - 2, style: .continuous))
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(on ? [.isSelected] : [])
            }
        }
        .padding(2)
        .background(RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous)
            .fill(Color.primary.opacity(0.05)))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L("Show"))
    }
}

/// Regular-size rounded-rect buttons for chat cards: primary filled with the accent, secondary accent-tinted.
struct ComCardButtonStyle: ButtonStyle {
    let primary: Bool
    let accent: Color
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.colorScheme) private var scheme

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 13, weight: .medium))
            .lineLimit(1)
            .foregroundStyle(primary ? Color.white : accent.comInk(scheme))
            .padding(.horizontal, 14)
            .frame(minHeight: 28)
            .background(RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous)
                .fill(primary ? accent : accent.opacity(scheme == .dark ? 0.26 : 0.13)))
            .opacity(isEnabled ? (configuration.isPressed ? 0.75 : 1) : 0.45)
            .contentShape(RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous))
    }
}

extension Color {
    /// The accent as text/icon ink: lifted towards white in Dark Mode so tinted controls stay readable.
    func comInk(_ scheme: ColorScheme) -> Color {
        guard scheme == .dark else { return self }
        let ns = NSColor(self).usingColorSpace(.sRGB) ?? NSColor(self)
        return Color(nsColor: ns.blended(withFraction: 0.42, of: .white) ?? ns)
    }
}
