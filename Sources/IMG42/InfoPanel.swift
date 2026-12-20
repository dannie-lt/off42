import AppKit
import ImageIO
import Shared

/// Side panel with file, camera and location information plus every metadata field.
final class InfoPanelController: NSViewController {
    /// Apple system (2026-12-19): four plain rows about the file on top, everything else behind "More".
    private let rootStack = NSStackView()
    private let detailStack = NSStackView()
    /// The stack the section builders add to (the details while they are built).
    private var stack = NSStackView()
    let moreButton = NSButton(title: "", target: nil, action: nil)
    private static let moreKey = "img.infoMoreExpanded"
    var detailsAreShown: Bool { !detailStack.isHidden }
    private var mapsURL: URL?

    static func exposureDescription(_ seconds: Double) -> String? {
        guard seconds.isFinite, seconds > 0 else { return nil }
        if seconds >= 1 { return String(format: "%g s", seconds) }
        let denominator = (1 / seconds).rounded()
        guard denominator.isFinite, denominator < Double(Int.max) else { return String(format: "%g s", seconds) }
        return "1/\(Int(denominator)) s"
    }

    override func loadView() {
        for s in [rootStack, detailStack] {
            s.orientation = .vertical
            s.alignment = .leading
            s.spacing = 6
            s.translatesAutoresizingMaskIntoConstraints = false
        }
        detailStack.identifier = NSUserInterfaceItemIdentifier("IMG42.info.details")
        moreButton.target = self
        moreButton.action = #selector(toggleMore(_:))
        moreButton.bezelStyle = .accessoryBarAction
        moreButton.isBordered = false
        moreButton.contentTintColor = .controlAccentColor
        moreButton.font = .systemFont(ofSize: 12)
        moreButton.identifier = NSUserInterfaceItemIdentifier("IMG42.info.more")
        stack = rootStack
        let document = FlippedView()
        document.translatesAutoresizingMaskIntoConstraints = false
        document.addSubview(rootStack)
        let stack = rootStack
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false
        scroll.documentView = document
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: document.topAnchor, constant: 16),
            stack.leadingAnchor.constraint(equalTo: document.leadingAnchor, constant: 16),
            stack.trailingAnchor.constraint(equalTo: document.trailingAnchor, constant: -16),
            stack.bottomAnchor.constraint(equalTo: document.bottomAnchor, constant: -16),
            document.widthAnchor.constraint(equalTo: scroll.contentView.widthAnchor),
        ])
        view = scroll
    }

    func show(url: URL?, loaded: LoadedImage?, provenance: ImageProvenance? = nil) {
        _ = view
        detailStack.arrangedSubviews.forEach { $0.removeFromSuperview() }
        rootStack.arrangedSubviews.forEach { $0.removeFromSuperview() }
        stack = rootStack
        mapsURL = nil
        provenanceHeader = nil; promptGrid = nil; fieldsGrid = nil; promptText = ""; disclosures.removeAll()
        guard let url else { return }
        let p = ImageLoader.properties(url)
        let exif = p[kCGImagePropertyExifDictionary] as? [CFString: Any] ?? [:]
        let tiff = p[kCGImagePropertyTIFFDictionary] as? [CFString: Any] ?? [:]
        let gps = p[kCGImagePropertyGPSDictionary] as? [CFString: Any] ?? [:]
        let aux = p[kCGImagePropertyExifAuxDictionary] as? [CFString: Any] ?? [:]
        let values = try? url.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey, .creationDateKey])

        let title = NSTextField(wrappingLabelWithString: url.lastPathComponent)
        title.font = .systemFont(ofSize: 14, weight: .semibold)
        title.isSelectable = true
        add(title)
        let date = DateFormatter()
        date.dateStyle = .medium
        date.timeStyle = .short
        summary(url: url, loaded: loaded, properties: p, exif: exif, tiff: tiff, gps: gps, date: date, fileSize: values?.fileSize)
        stack.addArrangedSubview(detailStack)
        detailStack.widthAnchor.constraint(equalTo: rootStack.widthAnchor).isActive = true
        detailStack.isHidden = !UserDefaults.standard.bool(forKey: Self.moreKey)
        updateMoreTitle()
        stack = detailStack

        var file: [(String, String)] = []
        if let size = values?.fileSize { file.append((L("Size"), ByteCountFormatter.string(fromByteCount: Int64(size), countStyle: .file))) }
        if let l = loaded {
            let w = Int(l.pixelSize.width), h = Int(l.pixelSize.height)
            let shown = Orientation.swapsAxes(l.orientation) ? "\(h) × \(w)" : "\(w) × \(h)"
            if w > 0 { file.append((L("Dimensions"), shown + " px")) }
            file.append((L("Format"), ImageFormats.formatName(url, typeIdentifier: l.typeIdentifier)))
            if l.isAnimated { file.append((L("Frames"), "\(l.pages.count)")) } else if l.pageCount > 1 { file.append((L("Pages"), "\(l.pageCount)")) }
            if l.orientation != .up { file.append((L("Orientation"), "\(l.orientation.rawValue)")) }
        }
        if let profile = p[kCGImagePropertyProfileName] as? String { file.append((L("Colour Profile"), profile)) }
        else if let model = p[kCGImagePropertyColorModel] as? String { file.append((L("Colour Model"), model)) }
        if let depth = p[kCGImagePropertyDepth] as? Int { file.append((L("Bit Depth"), "\(depth)")) }
        if let dpi = p[kCGImagePropertyDPIWidth] as? Double, dpi.isFinite, dpi > 0 { file.append((L("Resolution"), String(format: "%.0f dpi", dpi))) }
        if let alpha = p[kCGImagePropertyHasAlpha] as? Bool, alpha { file.append((L("Transparency"), L("Yes"))) }
        if let d = values?.contentModificationDate { file.append((L("Modified"), date.string(from: d))) }
        if let d = values?.creationDate { file.append((L("Created"), date.string(from: d))) }
        section(L("File"), file)
        if let provenance { provenanceSection(provenance) }

        var camera: [(String, String)] = []
        if let taken = ImageLoader.dateTaken(url) { camera.append((L("Date Taken"), date.string(from: taken))) }
        let make = (tiff[kCGImagePropertyTIFFMake] as? String ?? "").trimmingCharacters(in: .whitespaces)
        let model = (tiff[kCGImagePropertyTIFFModel] as? String ?? "").trimmingCharacters(in: .whitespaces)
        if !make.isEmpty || !model.isEmpty { camera.append((L("Camera"), model.hasPrefix(make) ? model : "\(make) \(model)".trimmingCharacters(in: .whitespaces))) }
        if let lens = exif[kCGImagePropertyExifLensModel] as? String ?? aux[kCGImagePropertyExifAuxLensModel] as? String { camera.append((L("Lens"), lens)) }
        if let f = exif[kCGImagePropertyExifFocalLength] as? Double {
            var s = String(format: "%g mm", f)
            if let f35 = exif[kCGImagePropertyExifFocalLenIn35mmFilm] as? Int { s += " (\(f35) mm)" }
            camera.append((L("Focal Length"), s))
        }
        var exposure: [String] = []
        if let t = exif[kCGImagePropertyExifExposureTime] as? Double, let value = Self.exposureDescription(t) { exposure.append(value) }
        if let fn = exif[kCGImagePropertyExifFNumber] as? Double { exposure.append(String(format: "ƒ/%g", fn)) }
        if let iso = (exif[kCGImagePropertyExifISOSpeedRatings] as? [Int])?.first { exposure.append("ISO \(iso)") }
        if let bias = exif[kCGImagePropertyExifExposureBiasValue] as? Double, bias != 0 { exposure.append(String(format: "%+.1f EV", bias)) }
        if !exposure.isEmpty { camera.append((L("Exposure"), exposure.joined(separator: "  "))) }
        if let flash = exif[kCGImagePropertyExifFlash] as? Int { camera.append((L("Flash"), flash & 1 == 1 ? L("Fired") : L("Did not fire"))) }
        section(L("Camera"), camera)

        if let lat = gps[kCGImagePropertyGPSLatitude] as? Double, let lon = gps[kCGImagePropertyGPSLongitude] as? Double,
           lat.isFinite, lon.isFinite, (0...90).contains(lat), (0...180).contains(lon) {
            let la = (gps[kCGImagePropertyGPSLatitudeRef] as? String) == "S" ? -lat : lat
            let lo = (gps[kCGImagePropertyGPSLongitudeRef] as? String) == "W" ? -lon : lon
            var rows = [(L("Coordinates"), String(format: "%.5f, %.5f", la, lo))]
            if let alt = gps[kCGImagePropertyGPSAltitude] as? Double, alt.isFinite {
                let sign: Double = (gps[kCGImagePropertyGPSAltitudeRef] as? Int) == 1 ? -1 : 1
                rows.append((L("Altitude"), String(format: "%.0f m", alt * sign)))
            }
            section(L("Location"), rows)
            mapsURL = URL(string: String(format: "maps://?ll=%.6f,%.6f&q=%.6f,%.6f", la, lo, la, lo))
            let maps = NSButton(title: L("Show in Maps"), target: self, action: #selector(openMaps))
            maps.bezelStyle = .push
            maps.image = NSImage.suite("map", nil)
            maps.imagePosition = .imageLeading
            add(maps)
        }

        // Everything else, as ImageIO reports it.
        var all: [(String, String)] = []
        func flatten(_ dict: [CFString: Any], prefix: String) {
            for (k, v) in dict.sorted(by: { ($0.key as String) < ($1.key as String) }) {
                let key = (k as String).replacingOccurrences(of: "{", with: "").replacingOccurrences(of: "}", with: "")
                if let sub = v as? [CFString: Any] { flatten(sub, prefix: key + " › ") } else { all.append((prefix + key, Self.describe(v))) }
            }
        }
        flatten(p, prefix: "")
        // The raw ImageIO dictionary repeats the File section, so it starts collapsed; the choice is remembered.
        if let grid = section(L("All Metadata"), all, small: true), let header = stack.arrangedSubviews.dropLast().last as? NSTextField {
            let expanded = UserDefaults.standard.bool(forKey: Self.allMetadataKey)
            let toggle = NSButton(title: header.stringValue, target: self, action: #selector(toggleAllMetadata(_:)))
            toggle.setButtonType(.pushOnPushOff)
            toggle.bezelStyle = .disclosure
            toggle.title = ""
            toggle.state = expanded ? .on : .off
            if let i = stack.arrangedSubviews.firstIndex(of: header) {
                let spacing = stack.customSpacing(after: header)
                header.removeFromSuperview()
                // Constructing a stack with `header` reparents it immediately: capture its old index first.
                let row = NSStackView(views: [toggle, header])
                row.spacing = 2
                stack.insertArrangedSubview(row, at: i)
                stack.setCustomSpacing(spacing, after: row)
                if i > 0 { stack.setCustomSpacing(16, after: stack.arrangedSubviews[i - 1]) }
            }
            grid.isHidden = !expanded
            allMetadataGrid = grid
        }
    }

    /// The short version (DESIGN.md, IMG42 sketch marker 4): size · format · file size · profile; camera · aperture ·
    /// shutter · ISO; date; place. One plain line each, then "More".
    private func summary(url: URL, loaded: LoadedImage?, properties p: [CFString: Any], exif: [CFString: Any], tiff: [CFString: Any],
                         gps: [CFString: Any], date: DateFormatter, fileSize: Int?) {
        var lines: [String] = []
        var file: [String] = []
        if let l = loaded {
            let w = Int(l.pixelSize.width), h = Int(l.pixelSize.height)
            if w > 0 { file.append(Orientation.swapsAxes(l.orientation) ? "\(h) × \(w)" : "\(w) × \(h)") }
            file.append(ImageFormats.formatName(url, typeIdentifier: l.typeIdentifier))
        }
        if let fileSize { file.append(ByteCountFormatter.string(fromByteCount: Int64(fileSize), countStyle: .file)) }
        if let profile = p[kCGImagePropertyProfileName] as? String { file.append(profile) }
        if !file.isEmpty { lines.append(file.joined(separator: " · ")) }
        var camera: [String] = []
        let make = (tiff[kCGImagePropertyTIFFMake] as? String ?? "").trimmingCharacters(in: .whitespaces)
        let model = (tiff[kCGImagePropertyTIFFModel] as? String ?? "").trimmingCharacters(in: .whitespaces)
        if !make.isEmpty || !model.isEmpty { camera.append(model.hasPrefix(make) ? model : "\(make) \(model)".trimmingCharacters(in: .whitespaces)) }
        if let fn = exif[kCGImagePropertyExifFNumber] as? Double, fn.isFinite { camera.append(String(format: "ƒ/%g", fn)) }
        if let t = exif[kCGImagePropertyExifExposureTime] as? Double, let value = Self.exposureDescription(t) { camera.append(value) }
        if let iso = (exif[kCGImagePropertyExifISOSpeedRatings] as? [Int])?.first { camera.append("ISO \(iso)") }
        if !camera.isEmpty { lines.append(camera.joined(separator: " · ")) }
        if let taken = ImageLoader.dateTaken(url) { lines.append(date.string(from: taken)) }
        else if let d = (try? url.resourceValues(forKeys: [.contentModificationDateKey]))?.contentModificationDate { lines.append(date.string(from: d)) }
        if let lat = gps[kCGImagePropertyGPSLatitude] as? Double, let lon = gps[kCGImagePropertyGPSLongitude] as? Double,
           lat.isFinite, lon.isFinite, (0...90).contains(lat), (0...180).contains(lon) {
            let la = (gps[kCGImagePropertyGPSLatitudeRef] as? String) == "S" ? -lat : lat
            let lo = (gps[kCGImagePropertyGPSLongitudeRef] as? String) == "W" ? -lon : lon
            lines.append(String(format: "%.5f, %.5f", la, lo))
        }
        let summary = NSStackView()
        summary.orientation = .vertical
        summary.alignment = .leading
        summary.spacing = 3
        summary.identifier = NSUserInterfaceItemIdentifier("IMG42.info.summary")
        for line in lines.prefix(4) {
            let label = NSTextField(wrappingLabelWithString: line)
            label.font = .systemFont(ofSize: 12)
            label.textColor = .secondaryLabelColor
            label.isSelectable = true
            summary.addArrangedSubview(label)
            label.widthAnchor.constraint(lessThanOrEqualTo: summary.widthAnchor).isActive = true
        }
        stack.addArrangedSubview(summary)
        summary.widthAnchor.constraint(equalTo: rootStack.widthAnchor).isActive = true
        stack.setCustomSpacing(8, after: summary)
        stack.addArrangedSubview(moreButton)
        stack.setCustomSpacing(14, after: moreButton)
    }

    private func updateMoreTitle() {
        let title = detailStack.isHidden ? L("All metadata and provenance") + " ›" : L("Fewer details") + " ‹"
        moreButton.title = title
        moreButton.setAccessibilityLabel(detailStack.isHidden ? L("All metadata and provenance") : L("Fewer details"))
    }

    func setDetailsShown(_ on: Bool) {
        detailStack.isHidden = !on
        UserDefaults.standard.set(on, forKey: Self.moreKey)
        updateMoreTitle()
    }

    @objc private func toggleMore(_ sender: Any?) { setDetailsShown(detailStack.isHidden) }

    private static let allMetadataKey = "img.allMetadataExpanded"
    private weak var allMetadataGrid: NSView?
    var metadataIsExpanded: Bool { allMetadataGrid?.isHidden == false }

    @objc private func toggleAllMetadata(_ sender: NSButton) {
        allMetadataGrid?.isHidden = sender.state != .on
        UserDefaults.standard.set(sender.state == .on, forKey: Self.allMetadataKey)
    }

    static func describe(_ v: Any) -> String {
        if let a = v as? [Any] { return a.map { describe($0) }.joined(separator: ", ") }
        if let d = v as? Double { return d == d.rounded() && abs(d) < 1e12 ? String(Int(d)) : String(format: "%g", d) }
        if let data = v as? Data { return "\(data.count) bytes" }
        return "\(v)"
    }

    private func add(_ v: NSView) {
        stack.addArrangedSubview(v)
    }

    @discardableResult
    private func section(_ title: String, _ rows: [(String, String)], small: Bool = false) -> NSView? {
        guard !rows.isEmpty else { return nil }
        let header = Inspector42.header(title)
        stack.addArrangedSubview(header)
        stack.setCustomSpacing(4, after: header)
        if let prev = stack.arrangedSubviews.dropLast().last { stack.setCustomSpacing(16, after: prev) }
        let grid = Self.grid(rows, small: small)
        stack.addArrangedSubview(grid)
        grid.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        return grid
    }

    // MARK: - Provenance

    /// The Provenance section's header, for the status-bar badge to scroll to.
    private(set) weak var provenanceHeader: NSView?
    /// Prompt and generation settings (collapsed by default) and the raw fields grouped by source (collapsed).
    private(set) weak var promptGrid: NSView?
    private(set) weak var fieldsGrid: NSView?
    private(set) var promptText = ""
    var pasteboard = NSPasteboard.general

    private func provenanceSection(_ p: ImageProvenance) {
        let header = Inspector42.header(L("Provenance"))
        header.identifier = NSUserInterfaceItemIdentifier("IMG42.info.provenance")
        if let prev = stack.arrangedSubviews.last { stack.setCustomSpacing(16, after: prev) }
        stack.addArrangedSubview(header)
        stack.setCustomSpacing(4, after: header)
        provenanceHeader = header
        if p.isUnknown {
            let none = NSTextField(wrappingLabelWithString: L("No provenance information"))
            none.font = .systemFont(ofSize: 12)
            none.identifier = NSUserInterfaceItemIdentifier("IMG42.info.provenance.none")
            stack.addArrangedSubview(none)
        } else {
            let grid = Self.grid(p.infoRows, small: false, wrapKeys: true)
            grid.identifier = NSUserInterfaceItemIdentifier("IMG42.info.provenance.rows")
            stack.addArrangedSubview(grid)
            grid.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        }
        let generation = p.generationRows
        if !generation.isEmpty {
            promptText = p.prompt
            let copy = NSButton(title: L("Copy Prompt"), target: self, action: #selector(copyPrompt(_:)))
            copy.bezelStyle = .push
            copy.controlSize = .small
            copy.font = .systemFont(ofSize: 11)
            copy.isEnabled = !p.prompt.isEmpty
            copy.identifier = NSUserInterfaceItemIdentifier("IMG42.info.provenance.copyPrompt")
            let grid = Self.grid(generation, small: false, wrapKeys: true)
            grid.identifier = NSUserInterfaceItemIdentifier("IMG42.info.provenance.prompt")
            promptGrid = disclosure(L("Prompt"), content: grid, accessory: copy)
        }
        let groups = p.fields.reduce(into: [String]()) { if !$0.contains($1.group) { $0.append($1.group) } }
        if !groups.isEmpty {
            let all = NSStackView()
            all.orientation = .vertical
            all.alignment = .leading
            all.spacing = 4
            all.identifier = NSUserInterfaceItemIdentifier("IMG42.info.provenance.fields")
            for group in groups {
                let title = NSTextField(labelWithString: group)
                title.font = .systemFont(ofSize: 10.5, weight: .semibold)
                title.textColor = .secondaryLabelColor
                all.addArrangedSubview(title)
                let grid = Self.grid(p.fields.filter { $0.group == group }.map { ($0.label, $0.value) }, small: true, wrapKeys: true)
                all.addArrangedSubview(grid)
                grid.widthAnchor.constraint(equalTo: all.widthAnchor).isActive = true
            }
            fieldsGrid = disclosure(L("All Fields"), content: all, accessory: nil)
        }
        let note = NSTextField(wrappingLabelWithString: ImageProvenance.footnote)
        note.font = .systemFont(ofSize: 10.5)
        note.textColor = .secondaryLabelColor
        note.identifier = NSUserInterfaceItemIdentifier("IMG42.info.provenance.footnote")
        stack.addArrangedSubview(note)
        note.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
    }

    /// A collapsed disclosure row (triangle, title, optional button) above `content`; returns the content.
    private func disclosure(_ title: String, content: NSView, accessory: NSView?) -> NSView {
        let toggle = NSButton(title: "", target: self, action: #selector(toggleDisclosure(_:)))
        toggle.setButtonType(.pushOnPushOff)
        toggle.bezelStyle = .disclosure
        toggle.state = .off
        toggle.setAccessibilityLabel(title)
        let label = NSTextField(labelWithString: title)
        label.font = .systemFont(ofSize: 12, weight: .medium)
        let row = NSStackView(views: [toggle, label] + (accessory.map { [$0] } ?? []))
        row.spacing = 4
        if let accessory { row.setCustomSpacing(10, after: label); accessory.isHidden = true }
        stack.addArrangedSubview(row)
        stack.setCustomSpacing(4, after: row)
        content.isHidden = true
        stack.addArrangedSubview(content)
        content.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        disclosures.append((toggle, content, accessory))
        return content
    }

    private var disclosures: [(toggle: NSButton, content: NSView, accessory: NSView?)] = []

    @objc private func toggleDisclosure(_ sender: NSButton) {
        guard let entry = disclosures.first(where: { $0.toggle === sender }) else { return }
        entry.content.isHidden = sender.state != .on
        entry.accessory?.isHidden = sender.state != .on
    }

    /// The disclosure button that shows `content` (Prompt, All Fields).
    func disclosureToggle(for content: NSView?) -> NSButton? {
        disclosures.first { $0.content === content }?.toggle
    }

    @objc func copyPrompt(_ sender: Any?) {
        guard !promptText.isEmpty else { return }
        pasteboard.clearContents()
        pasteboard.setString(promptText, forType: .string)
    }

    /// Scrolls the panel so the Provenance header is at the top.
    func scrollToProvenance() {
        guard let header = provenanceHeader, let scroll = view as? NSScrollView, let document = scroll.documentView else { return }
        if detailStack.isHidden { setDetailsShown(true) }
        view.layoutSubtreeIfNeeded()
        let frame = header.convert(header.bounds, to: document)
        let maxY = max(0, document.frame.height - scroll.contentView.bounds.height)
        scroll.contentView.scroll(to: NSPoint(x: 0, y: min(max(0, frame.minY - 12), maxY)))
        scroll.reflectScrolledClipView(scroll.contentView)
    }

    /// `wrapKeys`: long labels (translated provenance rows) wrap right-aligned instead of being cut in the middle.
    private static func grid(_ rows: [(String, String)], small: Bool, wrapKeys: Bool = false) -> NSGridView {
        let size: CGFloat = small ? 10.5 : 12
        let grid = NSGridView(views: rows.map { row in
            let k = wrapKeys ? NSTextField(wrappingLabelWithString: row.0) : NSTextField(labelWithString: row.0)
            k.font = .systemFont(ofSize: size)
            k.textColor = .secondaryLabelColor
            if wrapKeys {
                k.alignment = .right
                k.isSelectable = false
                k.preferredMaxLayoutWidth = small ? 120 : 92
            } else {
                k.lineBreakMode = .byTruncatingMiddle
            }
            k.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            let v = NSTextField(wrappingLabelWithString: row.1)
            v.font = .systemFont(ofSize: size)
            v.isSelectable = true
            v.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            return [k, v]
        })
        grid.rowSpacing = small ? 3 : 5
        grid.columnSpacing = 8
        grid.column(at: 0).xPlacement = .trailing
        grid.column(at: 0).width = small ? 120 : 92
        grid.rowAlignment = .firstBaseline
        return grid
    }

    @objc private func openMaps() {
        if let mapsURL { NSWorkspace.shared.open(mapsURL) }
    }
}
