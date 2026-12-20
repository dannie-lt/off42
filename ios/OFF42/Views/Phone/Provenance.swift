import SwiftUI
import UIKit

/// IMG42 image provenance (AI generated, by whom, when), read by the engine (`imageProvenance`) from the file's
/// metadata: C2PA Content Credentials, IPTC/XMP, generator text in PNG and EXIF. On iOS the engine checks the hashes
/// (a changed picture or changed credentials are reported as invalid) but not the signature itself, so an intact
/// signed file is "not verified", with the engine's reason. No invisible watermark is checked.
enum ProvenanceText {
    /// Reads the provenance off the main thread; never fails (`unknown` when nothing is declared).
    static func read(_ bytes: Data) async -> ImageProvenance? {
        try? await Engine.run { imageProvenance(bytes: bytes) }
    }

    static func isAI(_ p: ImageProvenance) -> Bool {
        [.aiGenerated, .aiEdited, .compositeWithAi].contains(p.verdict)
    }

    /// The verdict's name ("AI-generated"), nil for unknown.
    static func verdict(_ v: ProvenanceVerdict) -> String? {
        switch v {
        case .aiGenerated: return tr("prov_ai_generated")
        case .aiEdited: return tr("prov_ai_edited")
        case .compositeWithAi: return tr("prov_composite")
        case .cameraCapture: return tr("prov_camera")
        case .edited: return tr("prov_edited")
        case .unknown: return nil
        }
    }

    /// Who made it: the organisation or generator for AI and edits, make and model for a camera.
    static func who(_ p: ImageProvenance) -> String {
        if p.verdict == .cameraCapture {
            let make = field(p, "exif.make"), model = field(p, "exif.model")
            if !model.isEmpty { return model.lowercased().hasPrefix(make.lowercased()) || make.isEmpty ? model : make + " " + model }
            return first(p.model, p.generator, p.organisation)
        }
        if p.verdict == .edited { return first(p.generator, p.model, p.organisation) }
        return first(p.organisation, p.generator, p.model)
    }

    /// The badge ("AI-generated · OpenAI", "Changed after signing · AI-generated"), nil when there is nothing to show.
    static func badge(_ p: ImageProvenance) -> String? {
        let name = verdict(p.verdict)
        if p.signature == .invalid {
            // Keep an AI declaration visible next to the warning.
            return [tr("prov_changed"), isAI(p) ? name : nil].compactMap { $0 }.joined(separator: " · ")
        }
        guard let name else { return nil }
        let who = who(p)
        return who.isEmpty ? name : name + " · " + who
    }

    /// The verdict's outline icon (OFF42's Apple set, by its SF Symbol alias).
    static func symbol(_ p: ImageProvenance) -> String {
        if p.signature == .invalid { return "exclamationmark.triangle" }
        switch p.verdict {
        case .aiGenerated, .aiEdited, .compositeWithAi: return "wand.and.stars"
        case .cameraCapture: return "camera"
        default: return "pencil"
        }
    }

    /// "Signature verified · signer", "Signature not verified", "Signature does not match"; nil without credentials.
    static func signature(_ p: ImageProvenance) -> String? {
        switch p.signature {
        case .valid: return p.signer.isEmpty ? tr("prov_sig_valid") : tr("prov_sig_valid") + " · " + p.signer
        case .unverified: return tr("prov_sig_unverified")
        case .invalid: return tr("prov_sig_invalid")
        case .none: return nil
        }
    }

    /// Human name of a C2PA action ("c2pa.color_adjustments" → "colour adjusted").
    static func action(_ code: String) -> String {
        let known = ["created", "opened", "edited", "placed", "cropped", "color_adjustments", "resized", "converted",
                     "drawing", "filtered", "orientation", "published", "transcoded", "repackaged", "removed", "watermarked"]
        let bare = code.hasPrefix("c2pa.") ? String(code.dropFirst(5)) : code
        return known.contains(bare) ? tr("prov_act_" + bare) : code
    }

    static func date(_ raw: String) -> String {
        let iso = ISO8601DateFormatter()
        if let d = iso.date(from: raw) { return d.formatted(date: .abbreviated, time: .shortened) }
        return raw
    }

    static func source(_ s: ProvenanceSource) -> String {
        switch s {
        case .c2pa: return "C2PA"
        case .iptc: return "IPTC/XMP"
        case .pngText: return "PNG"
        case .exif: return "EXIF"
        case .none: return ""
        }
    }

    static func field(_ p: ImageProvenance, _ key: String) -> String { p.fields.first { $0.key == key }?.value ?? "" }

    private static func first(_ values: String...) -> String { values.first { !$0.isEmpty } ?? "" }
}

/// The provenance pill under the photo viewer's app bar (dark media palette); tapping it opens Info at Provenance.
struct ProvenanceBadge: View {
    let provenance: ImageProvenance
    let open: () -> Void

    var body: some View {
        if let text = ProvenanceText.badge(provenance) {
            let ai = ProvenanceText.isAI(provenance), invalid = provenance.signature == .invalid
            Button(action: open) {
                HStack(spacing: 6) {
                    Image(suite: ProvenanceText.symbol(provenance), side: 16)
                        .foregroundStyle(invalid ? Theme.danger : (ai ? Theme.onText : Theme.text))
                    Text(text).lineLimit(1)
                    if provenance.signature == .valid { Image(suite: "checkmark.seal", side: 16) }
                }
                .font(.footnote.weight(.medium))
                .foregroundStyle(ai ? Theme.onText : Theme.text)
                .padding(.horizontal, 12).frame(minHeight: 32)
                .background(ai ? Theme.on : Theme.surface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                .contentShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
            }
            .buttonStyle(.plain)
            .frame(minHeight: Theme.touch)
            .accessibilityLabel(text)
            .accessibilityValue(ProvenanceText.signature(provenance) ?? "")
            .accessibilityHint(tr("prov_section"))
            .accessibilityIdentifier("provenance-badge")
        }
    }
}

/// Info → Provenance: verdict, maker, signer, date, actions, parents, title, prompt (collapsed, with Copy), the
/// signature state with the engine's reason, every raw field grouped by source, and the footnote.
struct ProvenanceSection: View {
    let provenance: ImageProvenance?
    @State private var showPrompt = false
    @State private var showFields = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            KitLabel(text: tr("prov_section"))
            if let p = provenance {
                if p.verdict == .unknown && p.signature == .none {
                    Text(tr("prov_none")).font(.subheadline).frame(minHeight: 44, alignment: .leading)
                        .accessibilityIdentifier("prov-none")
                } else {
                    rows(p)
                }
            } else {
                ProgressView().frame(minHeight: 44)
            }
            Text(tr("prov_footnote"))
                .font(.caption).foregroundStyle(Theme.sub)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, 8)
                .accessibilityIdentifier("prov-footnote")
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("prov-section")
    }

    @ViewBuilder
    private func rows(_ p: ImageProvenance) -> some View {
        let source = ProvenanceText.source(p.source)
        row("prov_verdict", [ProvenanceText.verdict(p.verdict) ?? tr("prov_unknown"), source.isEmpty ? nil : "(\(source))"]
            .compactMap { $0 }.joined(separator: " "), "prov-verdict")
        let made = [p.generator, p.model].filter { !$0.isEmpty }
        if !made.isEmpty { row("prov_created_with", made.joined(separator: " · "), "prov-generator") }
        if !p.organisation.isEmpty { row("prov_organisation", p.organisation, "prov-organisation") }
        let signed = [p.signer, p.issuer].filter { !$0.isEmpty }
        if !signed.isEmpty { row("prov_signed_by", signed.joined(separator: " · "), "prov-signer") }
        if !p.when.isEmpty { row("prov_date", ProvenanceText.date(p.when), "prov-date") }
        if !p.actions.isEmpty {
            row("prov_actions", p.actions.map { a in
                [ProvenanceText.action(a.action), a.description.isEmpty ? nil : "(\(a.description))"].compactMap { $0 }.joined(separator: " ")
            }.joined(separator: ", "), "prov-actions")
        }
        if p.ingredients > 0 { row("prov_parents", "\(p.ingredients)", "prov-parents") }
        if !p.title.isEmpty { row("prov_title", p.title, "prov-title") }
        if let state = ProvenanceText.signature(p) {
            let reason = p.signature == .valid ? "" : p.signatureDetail
            row("prov_signature", reason.isEmpty ? state : state + " — " + reason, "prov-signature",
                tint: p.signature == .invalid ? Theme.danger : nil)
        }
        if !p.prompt.isEmpty { prompt(p) }
        if !p.fields.isEmpty { fields(p) }
    }

    private func prompt(_ p: ImageProvenance) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Button { withAnimation(.snappy) { showPrompt.toggle() } } label: {
                HStack {
                    Text(tr("prov_prompt")).foregroundStyle(Theme.sub)
                    Spacer()
                    Image(suite: showPrompt ? "chevron.up" : "chevron.down", side: 16).foregroundStyle(Theme.sub)
                }
                .font(.subheadline).frame(minHeight: 44).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(showPrompt ? "expanded" : "collapsed")
            .accessibilityIdentifier("prov-prompt-toggle")
            if showPrompt {
                Text(p.prompt).font(.subheadline).textSelection(.enabled)
                    .accessibilityIdentifier("prov-prompt")
                if !p.negativePrompt.isEmpty { row("prov_negative", p.negativePrompt, "prov-negative") }
                if !p.seed.isEmpty { row("prov_seed", p.seed, "prov-seed") }
                if !p.sampler.isEmpty { row("prov_sampler", p.sampler, "prov-sampler") }
                Button {
                    UIPasteboard.general.string = p.prompt
                } label: {
                    Label(tr("prov_copy"), suite: "copy").font(.subheadline).frame(minHeight: 44)
                }
                .accessibilityIdentifier("prov-prompt-copy")
            }
        }
    }

    private func fields(_ p: ImageProvenance) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Button { withAnimation(.snappy) { showFields.toggle() } } label: {
                HStack {
                    Text(tr("prov_all_fields")).foregroundStyle(Theme.sub)
                    Spacer()
                    Image(suite: showFields ? "chevron.up" : "chevron.down", side: 16).foregroundStyle(Theme.sub)
                }
                .font(.subheadline).frame(minHeight: 44).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("prov-all-fields")
            if showFields {
                let groups = p.fields.reduce(into: [String]()) { if !$0.contains($1.group) { $0.append($1.group) } }
                ForEach(groups, id: \.self) { group in
                    Text(group).font(.caption.weight(.semibold)).foregroundStyle(Theme.sub).padding(.top, 6)
                    ForEach(Array(p.fields.filter { $0.group == group }.enumerated()), id: \.offset) { _, f in
                        VStack(alignment: .leading, spacing: 1) {
                            Text(f.label).font(.caption).foregroundStyle(Theme.sub)
                            Text(f.value).font(.subheadline).textSelection(.enabled).lineLimit(8)
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityIdentifier("prov-field-" + f.key)
                    }
                }
            }
        }
    }

    private func row(_ key: String, _ value: String, _ id: String, tint: Color? = nil) -> some View {
        HStack(alignment: .firstTextBaseline) {
            Text(tr(key)).foregroundStyle(Theme.sub)
            Spacer(minLength: 12)
            Text(value).multilineTextAlignment(.trailing).foregroundStyle(tint ?? Theme.text)
        }
        .font(.subheadline)
        .frame(minHeight: 44)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(tr(key))
        .accessibilityValue(value)
        .accessibilityIdentifier(id)
    }
}
