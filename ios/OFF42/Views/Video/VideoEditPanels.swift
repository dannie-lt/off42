import AVFoundation
import SwiftUI
import UIKit

/// The tools of the selected edit mode, above the dock (the Mac's mode panels): Trim, Crop, Color, Audio, Merge.
struct VideoEditPanel: View {
    let model: VideoPlayerModel
    let mode: VideoEditorMode
    let addClips: () -> Void
    let extractAudio: () -> Void

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                switch mode {
                case .trim: trim
                case .crop: crop
                case .color: color
                case .audio: audio
                case .merge: merge
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.vertical, 4)
        }
        .scrollBounceBehavior(.basedOnSize)
        .frame(height: 204)
        .foregroundStyle(Theme.text)
    }

    // MARK: Trim

    private var trim: some View {
        VStack(alignment: .leading, spacing: 10) {
            VideoTrimStrip(model: model)
            HStack(spacing: 8) {
                Text(VideoTime.format(model.plan.trimStart) + " – " + VideoTime.format(model.plan.trimEnd ?? model.duration))
                    .font(.footnote.monospacedDigit()).foregroundStyle(Theme.sub)
                    .accessibilityIdentifier("video-trim-range")
                Spacer(minLength: 4)
            }
            KitFlow(spacing: 8) {
                Chip(title: tr("img_video_set_start"), identifier: "video-trim-in", symbol: "first") {
                    let at = model.current
                    model.edit { plan in
                        plan.trimStart = min(at, (plan.trimEnd ?? model.duration) - 0.2)
                    }
                }
                Chip(title: tr("img_video_set_end"), identifier: "video-trim-out", symbol: "last") {
                    let at = model.current
                    model.edit { plan in
                        let end = max(at, plan.trimStart + 0.2)
                        plan.trimEnd = end >= model.duration - 0.05 ? nil : end
                    }
                }
                Chip(title: tr("img_video_reset"), identifier: "video-trim-reset", symbol: "refresh") {
                    model.edit { $0.trimStart = 0; $0.trimEnd = nil; $0.cutStart = nil; $0.cutEnd = nil }
                }
                .disabled(model.plan.trimStart < 0.05 && model.plan.trimEnd == nil)
            }
        }
    }

    // MARK: Crop

    private var crop: some View {
        VStack(alignment: .leading, spacing: 12) {
            KitFlow(spacing: 8) {
                ForEach(VideoCropPreset.allCases, id: \.self) { preset in
                    Chip(title: preset.title, selected: model.plan.cropPreset == preset, identifier: "video-crop-\(preset)") {
                        model.edit { $0.cropPreset = preset }
                    }
                }
            }
            KitFlow(spacing: 8) {
                Chip(title: tr("img_video_rotate"), identifier: "video-rotate", symbol: "rotate") {
                    model.edit { $0.rotationDeg = ($0.rotationDeg + 90) % 360 }
                }
                Chip(title: tr("img_video_flip"), selected: model.plan.flipH, identifier: "video-flip", symbol: "flip") {
                    model.edit { $0.flipH.toggle() }
                }
                Chip(title: tr("img_video_reset"), identifier: "video-crop-reset", symbol: "refresh") {
                    model.edit { $0.cropPreset = .full; $0.rotationDeg = 0; $0.flipH = false }
                }
                .disabled(model.plan.cropPreset == .full && model.plan.rotationDeg == 0 && !model.plan.flipH)
            }
        }
    }

    // MARK: Color

    private var color: some View {
        VStack(alignment: .leading, spacing: 8) {
            KitFlow(spacing: 8) {
                ForEach(VideoColorFilter.allCases, id: \.self) { filter in
                    Chip(title: filter.title, selected: model.plan.filter == filter, identifier: "video-filter-\(filter)") {
                        model.edit { $0.filter = filter }
                    }
                }
                Chip(title: tr("img_video_reset"), identifier: "video-color-reset", symbol: "refresh") {
                    model.edit { $0.brightness = 0; $0.contrast = 1; $0.saturation = 1; $0.filter = .none }
                }
                .disabled(!model.plan.hasColor)
            }
            slider(tr("img_video_brightness"), value: \.brightness, range: -0.5...0.5, identifier: "video-brightness")
            slider(tr("img_video_contrast"), value: \.contrast, range: 0.5...1.5, identifier: "video-contrast")
            slider(tr("img_video_saturation"), value: \.saturation, range: 0...2, identifier: "video-saturation")
        }
    }

    private func slider(_ title: String, value: WritableKeyPath<VideoEditPlan, Float>, range: ClosedRange<Float>, identifier: String) -> some View {
        HStack(spacing: 10) {
            Text(title).font(.subheadline).frame(width: 96, alignment: .leading).lineLimit(1).minimumScaleFactor(0.7)
            Slider(value: Binding(get: { model.plan[keyPath: value] }, set: { model.plan[keyPath: value] = $0 }), in: range) { began in
                model.continuous(began)
            }
            .tint(Theme.accent)
            .accessibilityLabel(title)
            .accessibilityIdentifier(identifier)
        }
    }

    // MARK: Audio

    private static let speeds: [Float] = [0.5, 1, 1.5, 2]

    private var audio: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(tr("img_video_mute")).font(.body)
                Spacer()
                Toggle("", isOn: Binding(get: { model.plan.mute }, set: { value in model.edit { $0.mute = value } }))
                    .labelsHidden().tint(Theme.accent)
                    .accessibilityLabel(tr("img_video_mute"))
                    .accessibilityIdentifier("video-mute")
            }
            HStack(spacing: 10) {
                Text(tr("img_video_volume")).font(.subheadline).frame(width: 96, alignment: .leading).lineLimit(1).minimumScaleFactor(0.7)
                Slider(value: Binding(get: { model.plan.volume }, set: { model.plan.volume = $0 }), in: 0...2) { model.continuous($0) }
                    .tint(Theme.accent)
                    .disabled(model.plan.mute)
                    .accessibilityLabel(tr("img_video_volume"))
                    .accessibilityIdentifier("video-volume")
            }
            HStack(spacing: 10) {
                Text(tr("img_video_speed")).font(.subheadline).frame(width: 96, alignment: .leading).lineLimit(1).minimumScaleFactor(0.7)
                KitSegments(items: Self.speeds.map { ($0, VideoTime.rate($0)) },
                            selection: Binding(get: { model.plan.speed }, set: { value in model.edit { $0.speed = value } }),
                            identifier: "video-edit-speed")
            }
            Chip(title: tr("img_video_extract_audio"), identifier: "video-extract-audio", symbol: "waveform", action: extractAudio)
                .disabled(model.plan.mute)
        }
    }

    // MARK: Merge

    private var merge: some View {
        VStack(alignment: .leading, spacing: 8) {
            clipRow(1, model.url.lastPathComponent, model.duration)
            ForEach(Array(model.plan.extraClips.enumerated()), id: \.offset) { i, clip in
                clipRow(i + 2, clip.lastPathComponent, model.extraDurations[clip])
            }
            KitFlow(spacing: 8) {
                Chip(title: tr("img_video_add_clip"), identifier: "video-merge-add", symbol: "plus", action: addClips)
                Chip(title: tr("img_video_remove_last"), identifier: "video-merge-remove", symbol: "minus") {
                    model.edit { _ = $0.extraClips.popLast() }
                }
                .disabled(model.plan.extraClips.isEmpty)
            }
        }
    }

    private func clipRow(_ number: Int, _ name: String, _ duration: Double?) -> some View {
        HStack(spacing: 10) {
            Text("\(number)").font(.footnote.weight(.semibold).monospacedDigit()).foregroundStyle(Theme.onText)
                .frame(width: 24, height: 24).background(Theme.on, in: RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous))
            Text(name).font(.subheadline).lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 8)
            Text(duration.map(VideoTime.format) ?? "").font(.footnote.monospacedDigit()).foregroundStyle(Theme.sub)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("video-clip-\(number)")
    }
}

/// Trim: frames of the video with the kept range framed between two handles, and the playhead.
struct VideoTrimStrip: View {
    let model: VideoPlayerModel
    @State private var dragBase: Double?
    private let height: CGFloat = 52
    private let handle: CGFloat = 16

    var body: some View {
        GeometryReader { geo in
            let w = max(1, geo.size.width - handle * 2)
            let d = max(model.duration, 0.1)
            let startX = handle + w * model.plan.trimStart / d
            let endX = handle + w * (model.plan.trimEnd ?? d) / d
            ZStack(alignment: .topLeading) {
                HStack(spacing: 0) {
                    ForEach(model.stripImages.indices, id: \.self) { i in
                        Image(uiImage: model.stripImages[i]).resizable().scaledToFill()
                            .frame(width: w / CGFloat(max(1, model.stripImages.count)), height: height).clipped()
                    }
                }
                .frame(width: w, height: height, alignment: .leading)
                .background(Theme.fill)
                .offset(x: handle)
                Rectangle().fill(.black.opacity(0.6)).frame(width: max(0, startX - handle), height: height).offset(x: handle)
                Rectangle().fill(.black.opacity(0.6)).frame(width: max(0, handle + w - endX), height: height).offset(x: endX)
                RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous)
                    .stroke(Theme.accent, lineWidth: 3)
                    .frame(width: max(0, endX - startX + handle * 2), height: height)
                    .offset(x: startX - handle)
                Rectangle().fill(.white).frame(width: 2, height: height + 8)
                    .offset(x: handle + w * model.current / d - 1, y: -4)
                    .allowsHitTesting(false)
                grip(start: true).offset(x: startX - handle)
                    .gesture(drag(width: w, duration: d, start: true))
                grip(start: false).offset(x: endX)
                    .gesture(drag(width: w, duration: d, start: false))
            }
        }
        .frame(height: height)
        .task(id: model.url) {
            if model.stripImages.isEmpty { model.stripImages = await VideoExporter.strip(of: model.url, count: 10, height: height) }
        }
    }

    private func grip(start: Bool) -> some View {
        let seconds = start ? model.plan.trimStart : (model.plan.trimEnd ?? model.duration)
        return RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous)
            .fill(Theme.accent)
            .overlay(KitIcon(name: start ? "prev" : "next", side: 12).foregroundStyle(.white))
            .frame(width: handle, height: height)
            .contentShape(Rectangle().inset(by: -10))
            .accessibilityElement()
            .accessibilityLabel(start ? tr("img_video_trim_start") : tr("img_video_trim_end"))
            .accessibilityValue(VideoTime.format(seconds))
            .accessibilityAdjustableAction { direction in
                let step = direction == .increment ? 0.5 : -0.5
                model.edit { plan in
                    if start {
                        plan.trimStart = max(0, min((plan.trimEnd ?? model.duration) - 0.2, plan.trimStart + step))
                    } else {
                        let end = max(plan.trimStart + 0.2, min(model.duration, (plan.trimEnd ?? model.duration) + step))
                        plan.trimEnd = end >= model.duration - 0.05 ? nil : end
                    }
                }
            }
            .accessibilityIdentifier(start ? "video-trim-start" : "video-trim-end")
    }

    private func drag(width w: CGFloat, duration d: Double, start: Bool) -> some Gesture {
        DragGesture(minimumDistance: 1)
            .onChanged { value in
                if dragBase == nil {
                    dragBase = start ? model.plan.trimStart : (model.plan.trimEnd ?? d)
                    model.continuous(true)
                    if model.playing { model.player.pause() }
                }
                let seconds = max(0, min(d, (dragBase ?? 0) + Double(value.translation.width / w) * d))
                if start {
                    model.plan.trimStart = max(0, min(seconds, (model.plan.trimEnd ?? d) - 0.2))
                    model.seek(to: model.plan.trimStart)
                } else {
                    let end = max(seconds, model.plan.trimStart + 0.2)
                    model.plan.trimEnd = end >= d - 0.05 ? nil : end
                    model.seek(to: min(end, d))
                }
            }
            .onEnded { _ in
                dragBase = nil
                model.continuous(false)
            }
    }
}

/// Save: the Mac's export presets (Original, 1080p, 720p, audio M4A, animated GIF) into a new file.
struct VideoSaveSheet: View {
    let model: VideoPlayerModel
    let source: URL
    let app: AppModel
    let close: () -> Void
    let done: (URL) -> Void
    @State private var preset: VideoExportPreset = .original
    @State private var working = false
    @State private var error: String?

    var body: some View {
        KitSheet(title: tr("img_video_save_title"), primary: working ? tr("img_video_saving") : tr("img_video_save"),
                 primaryIdentifier: "video-export-save", primaryEnabled: !working, closeIdentifier: "video-export-close",
                 close: close, action: save) {
            VStack(spacing: 0) {
                ForEach(VideoExportPreset.allCases, id: \.self) { item in
                    Button { preset = item } label: {
                        HStack {
                            Text(item.title).font(.body).foregroundStyle(Theme.text)
                            Spacer()
                            if preset == item { KitIcon(name: "check", side: 18).foregroundStyle(Theme.accentText) }
                        }
                        .frame(minHeight: 48).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(working || (item == .audioM4A && model.plan.mute))
                    .opacity(item == .audioM4A && model.plan.mute ? 0.4 : 1)
                    .accessibilityAddTraits(preset == item ? .isSelected : [])
                    .accessibilityIdentifier("video-preset-\(item.identifier)")
                    if item != VideoExportPreset.allCases.last { Divider() }
                }
            }
            .padding(.horizontal, 14)
            .background(Theme.card, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
            Text(summary).font(.footnote).foregroundStyle(Theme.sub).frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityIdentifier("video-export-summary")
            if working { ProgressView().frame(maxWidth: .infinity) }
            if let error {
                Text(error).font(.footnote).foregroundStyle(Theme.danger).accessibilityIdentifier("video-export-error")
            }
        }
        .interactiveDismissDisabled(working)
    }

    private var summary: String {
        let plan = model.plan
        var parts: [String] = []
        if plan.trimStart > 0.05 || plan.trimEnd != nil { parts.append(tr("img_video_trim")) }
        if plan.cropPreset != .full { parts.append(plan.cropPreset.title) }
        if plan.rotationDeg % 360 != 0 { parts.append("\(plan.rotationDeg)°") }
        if plan.flipH { parts.append(tr("img_video_flip")) }
        if plan.hasColor { parts.append(plan.filter == .none ? tr("img_video_color") : plan.filter.title) }
        if plan.mute { parts.append(tr("img_video_mute")) }
        if abs(plan.speed - 1) >= 0.01 { parts.append(VideoTime.rate(plan.speed)) }
        if !plan.extraClips.isEmpty { parts.append(tr("img_video_merge") + " \(plan.extraClips.count + 1)") }
        let edits = parts.isEmpty ? tr("img_video_no_edits") : parts.joined(separator: " · ")
        return edits + " · " + VideoTime.format(model.outputDuration) + " · " + tr("img_video_new_file")
    }

    private func save() {
        var plan = model.plan
        plan.exportPreset = preset
        working = true
        error = nil
        Task {
            do {
                let url = try await VideoSaving.save(source: source, plan: plan, app: app)
                working = false
                done(url)
            } catch {
                working = false
                self.error = error.localizedDescription
            }
        }
    }
}
