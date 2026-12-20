import AVFoundation
import SwiftUI

/// People get a round avatar; rooms a rounded square; Saved Messages a bookmark (the Mac's ComRoomAvatar).
struct ComAvatar: View {
    let kind: ComRoomKind
    let title: String
    var size: CGFloat = 44
    var tint: Color = Theme.accent

    static func initials(_ name: String) -> String {
        let parts = name.split(separator: " ").prefix(2)
        let s = parts.compactMap { $0.first.map(String.init) }.joined()
        return s.isEmpty ? "?" : s.uppercased()
    }

    var body: some View {
        let shape = kind == .direct ? AnyShape(Circle()) : AnyShape(RoundedRectangle(cornerRadius: size * 0.26, style: .continuous))
        ZStack {
            shape.fill(tint.opacity(0.18))
            if kind == .saved {
                Image(suite: "bookmark", side: size * 0.45, solid: true).foregroundStyle(tint)
            } else if kind == .meeting && title.isEmpty {
                Image(suite: "video", side: size * 0.45).foregroundStyle(tint)
            } else {
                Text(Self.initials(title)).font(.system(size: size * 0.36, weight: .semibold, design: .rounded))
                    .foregroundStyle(tint).minimumScaleFactor(0.5)
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

/// Rounded-rect buttons for chat cards: primary filled with the tint, secondary tint-tinted (the Mac's ComCardButtonStyle).
struct ComCardButtonStyle: ButtonStyle {
    let primary: Bool
    var tint: Color = Theme.accent
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.subheadline.weight(.semibold))
            .lineLimit(1)
            .minimumScaleFactor(0.8)
            .foregroundStyle(primary ? (tint == .white ? Color.black : Color.white) : tint)
            .padding(.horizontal, 14)
            .frame(minHeight: 34)
            .background(RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous)
                .fill(primary ? tint : tint.opacity(0.16)))
            .opacity(isEnabled ? (configuration.isPressed ? 0.7 : 1) : 0.45)
            .contentShape(RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
    }
}

/// The relay's delivery ticks (⏱ waiting, ✓ on the server, ✓✓ delivered, accent ✓✓ seen).
struct ComDeliveryMark: View {
    let status: ComDeliveryStatus

    var body: some View {
        Group {
            switch status {
            case .pending: Image(systemName: "clock").font(.caption2).foregroundStyle(Theme.sub)
            case .sent: Text(verbatim: "✓").font(.caption2.weight(.semibold)).foregroundStyle(Theme.sub)
            case .delivered: Text(verbatim: "✓✓").font(.caption2.weight(.semibold)).foregroundStyle(Theme.sub)
            case .read: Text(verbatim: "✓✓").font(.caption2.weight(.bold)).foregroundStyle(Theme.accentText)
            }
        }
        .accessibilityLabel(Self.label(status))
    }

    static func label(_ s: ComDeliveryStatus) -> String {
        switch s {
        case .pending: return tr("com_status_pending")
        case .sent: return tr("com_status_sent")
        case .delivered: return tr("com_status_delivered")
        case .read: return tr("com_status_read")
        }
    }
}

/// Voice messages: AAC to a temporary file, then sent like any attachment (the Mac's VoiceRecorder).
final class ComVoiceRecorder: NSObject, ObservableObject {
    @Published private(set) var isRecording = false
    @Published private(set) var elapsed: TimeInterval = 0
    private var recorder: AVAudioRecorder?
    private var timer: Timer?
    private var fileURL: URL?

    var elapsedText: String { String(format: "%d:%02d", Int(elapsed) / 60, Int(elapsed) % 60) }

    /// Needs the microphone usage text in the app's Info.plist (COM42 has it; the combined OFF42 app does not).
    static var available: Bool { Bundle.main.object(forInfoDictionaryKey: "NSMicrophoneUsageDescription") != nil }

    func start(_ completion: @escaping (Bool) -> Void) {
        guard Self.available else { completion(false); return }
        AVAudioApplication.requestRecordPermission { granted in
            DispatchQueue.main.async { completion(granted && self.begin()) }
        }
    }

    private func begin() -> Bool {
        try? AVAudioSession.sharedInstance().setCategory(.playAndRecord, mode: .default, options: [.defaultToSpeaker, .allowBluetooth])
        try? AVAudioSession.sharedInstance().setActive(true)
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("\(tr("com_voice_message")) \(Int(Date().timeIntervalSince1970)).m4a")
        let settings: [String: Any] = [AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: 44_100, AVNumberOfChannelsKey: 1,
                                       AVEncoderAudioQualityKey: AVAudioQuality.medium.rawValue]
        guard let rec = try? AVAudioRecorder(url: url, settings: settings), rec.record() else { return false }
        recorder = rec
        fileURL = url
        elapsed = 0
        isRecording = true
        timer = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in self?.elapsed = self?.recorder?.currentTime ?? 0 }
        return true
    }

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
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }
}

/// The section title row of the lists (small caps-free Apple style header with an optional trailing control).
struct ComEmptyState: View {
    let symbol: String
    let title: String
    let detail: String

    var body: some View {
        VStack(spacing: 10) {
            Image(suite: symbol, side: 40).foregroundStyle(Theme.accent)
            Text(title).font(.headline).multilineTextAlignment(.center)
            Text(detail).font(.subheadline).foregroundStyle(Theme.sub).multilineTextAlignment(.center)
        }
        .frame(maxWidth: 340)
        .padding(24)
    }
}
