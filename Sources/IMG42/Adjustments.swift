import AppKit
import CoreImage
import Shared

/// Photo adjustments. Every value is a slider value; 0 means "unchanged".
struct Adjustments: Equatable {
    enum Key: String, CaseIterable {
        case exposure, brightness, contrast, saturation, vibrance, temperature, tint, highlights, shadows, sharpness, vignette

        var title: String {
            switch self {
            case .exposure: return L("Exposure")
            case .brightness: return L("Brightness")
            case .contrast: return L("Contrast")
            case .saturation: return L("Saturation")
            case .vibrance: return L("Vibrance")
            case .temperature: return L("Temperature")
            case .tint: return L("Tint")
            case .highlights: return L("Highlights")
            case .shadows: return L("Shadows")
            case .sharpness: return L("Sharpness")
            case .vignette: return L("Vignette")
            }
        }

        /// Slider range; values are shown as integers.
        var range: ClosedRange<Double> {
            switch self {
            case .sharpness, .vignette: return 0...100
            default: return -100...100
            }
        }
    }

    enum Look: Int, CaseIterable {
        case none, mono, noir, sepia, invert
        var title: String {
            switch self {
            case .none: return L("Original")
            case .mono: return L("Black & White")
            case .noir: return L("Noir")
            case .sepia: return L("Sepia")
            case .invert: return L("Invert")
            }
        }
    }

    var values: [Key: Double] = [:]
    var look: Look = .none
    var autoEnhance = false

    subscript(key: Key) -> Double {
        get { values[key] ?? 0 }
        set {
            let value = newValue.isFinite ? min(key.range.upperBound, max(key.range.lowerBound, newValue)) : 0
            values[key] = value == 0 ? nil : value
        }
    }

    var isIdentity: Bool { values.isEmpty && look == .none && !autoEnhance }

    /// Applies the adjustments (GPU, Core Image).
    func apply(to input: CIImage, autoFilters: [CIFilter]? = nil) -> CIImage {
        guard !isIdentity else { return input }
        let extent = input.extent
        var image = input
        if autoEnhance {
            for template in autoFilters ?? input.autoAdjustmentFilters() {
                // Live proxies and the delayed full-size render may run concurrently. CIFilter is mutable.
                guard let f = template.copy() as? CIFilter else { continue }
                f.setValue(image, forKey: kCIInputImageKey)
                image = f.outputImage ?? image
            }
        }
        if self[.exposure] != 0 {
            image = image.applyingFilter("CIExposureAdjust", parameters: [kCIInputEVKey: self[.exposure] / 50])
        }
        if self[.temperature] != 0 || self[.tint] != 0 {
            // Warmer = target neutral below 6500 K.
            let target = CIVector(x: 6500 - self[.temperature] * 30, y: self[.tint] * 1.0)
            image = image.applyingFilter("CITemperatureAndTint", parameters: ["inputNeutral": CIVector(x: 6500, y: 0), "inputTargetNeutral": target])
        }
        if self[.highlights] != 0 || self[.shadows] != 0 {
            image = image.applyingFilter("CIHighlightShadowAdjust", parameters: [
                "inputHighlightAmount": 1 + min(0, self[.highlights]) / 100,
                "inputShadowAmount": self[.shadows] / 100,
            ])
            // CIHighlightShadowAdjust caps highlights at 1 (its identity). Values above 1 silently do
            // nothing, so the positive half of our Highlights control needs a highlight-lifting curve.
            if self[.highlights] > 0 {
                image = image.applyingFilter("CIToneCurve", parameters: [
                    "inputPoint0": CIVector(x: 0, y: 0), "inputPoint1": CIVector(x: 0.25, y: 0.25),
                    "inputPoint2": CIVector(x: 0.5, y: 0.5),
                    "inputPoint3": CIVector(x: 0.75, y: 0.75 + self[.highlights] / 500),
                    "inputPoint4": CIVector(x: 1, y: 1),
                ])
            }
        }
        if self[.brightness] != 0 || self[.contrast] != 0 || self[.saturation] != 0 {
            image = image.applyingFilter("CIColorControls", parameters: [
                kCIInputBrightnessKey: self[.brightness] / 250,
                kCIInputContrastKey: 1 + self[.contrast] / (self[.contrast] > 0 ? 200 : 250),
                kCIInputSaturationKey: 1 + self[.saturation] / 100,
            ])
        }
        if self[.vibrance] != 0 {
            image = image.applyingFilter("CIVibrance", parameters: ["inputAmount": self[.vibrance] / 100])
        }
        switch look {
        case .none: break
        case .mono: image = image.applyingFilter("CIPhotoEffectMono")
        case .noir: image = image.applyingFilter("CIPhotoEffectNoir")
        case .sepia: image = image.applyingFilter("CISepiaTone", parameters: [kCIInputIntensityKey: 0.9])
        case .invert: image = image.applyingFilter("CIColorInvert")
        }
        if self[.sharpness] != 0 {
            image = image.applyingFilter("CISharpenLuminance", parameters: [kCIInputSharpnessKey: self[.sharpness] / 50,
                                                                             kCIInputRadiusKey: max(1.5, extent.width / 1500)])
        }
        if self[.vignette] != 0 {
            image = image.applyingFilter("CIVignetteEffect", parameters: [
                kCIInputCenterKey: CIVector(x: extent.midX, y: extent.midY),
                kCIInputRadiusKey: hypot(extent.width, extent.height) * 0.42,
                kCIInputIntensityKey: self[.vignette] / 100,
                "inputFalloff": 0.6,
            ])
        }
        return image.cropped(to: extent)
    }

    static let context = CIContext(options: [.cacheIntermediates: false, .highQualityDownsample: true])

    /// Renders the adjusted image in the source colour space (8 bit).
    func render(_ base: CGImage, autoFilters: [CIFilter]? = nil) -> CGImage {
        renderChecked(base, autoFilters: autoFilters) ?? base
    }

    /// File output must fail when rendering fails instead of silently dropping visible adjustments.
    func renderChecked(_ base: CGImage, autoFilters: [CIFilter]? = nil) -> CGImage? {
        guard !isIdentity else { return base }
        let input = CIImage(cgImage: base)
        let output = apply(to: input, autoFilters: autoFilters)
        let cs = base.colorSpace.flatMap { $0.model == .rgb ? $0 : nil } ?? CGColorSpace(name: CGColorSpace.sRGB)!
        return Self.context.createCGImage(output, from: input.extent, format: .RGBA8, colorSpace: cs)
    }
}

/// Slider that resets to 0 on double-click and reports the start and end of a drag.
final class ResettingSlider: NSSlider {
    var onReset: (() -> Void)?
    var onBegin: (() -> Void)?
    var onEnd: (() -> Void)?
    private(set) var isTrackingDrag = false

    override func mouseDown(with event: NSEvent) {
        if event.clickCount == 2 {
            onReset?()
            return
        }
        isTrackingDrag = true
        onBegin?()
        super.mouseDown(with: event)   // tracks until mouse up
        isTrackingDrag = false
        onEnd?()
    }
}

/// Button that is "pressed" only while the mouse is held (Show Original).
final class HoldButton: NSButton {
    var onChange: ((Bool) -> Void)?
    override func mouseDown(with event: NSEvent) {
        onChange?(true)
        highlight(true)
        while let e = window?.nextEvent(matching: [.leftMouseUp, .leftMouseDragged]), e.type != .leftMouseUp {}
        highlight(false)
        onChange?(false)
    }
}

/// Slider track for adjustments. Ranges that can go negative fill from zero, with a tick at zero, so the control
/// shows which way and how far a value moved; ranges starting at zero fill from the left, like a level.
final class AdjustSliderCell: NSSliderCell {
    override func drawBar(inside rect: NSRect, flipped: Bool) {
        let track = NSRect(x: rect.minX, y: rect.midY - 1.5, width: rect.width, height: 3)
        NSColor.quaternaryLabelColor.setFill()
        NSBezierPath(roundedRect: track, xRadius: 1.5, yRadius: 1.5).fill()
        let span = maxValue - minValue
        guard span > 0 else { return }
        let knob = knobRect(flipped: flipped)
        let travel = max(0, rect.width - knob.width)
        func x(_ value: Double) -> CGFloat { rect.minX + knob.width / 2 + CGFloat((value - minValue) / span) * travel }
        let origin = x(min(max(0, minValue), maxValue))
        if minValue < 0 {
            NSColor.tertiaryLabelColor.setFill()
            NSBezierPath(roundedRect: NSRect(x: origin - 1, y: rect.midY - 4.5, width: 2, height: 9), xRadius: 1, yRadius: 1).fill()
        }
        let value = x(doubleValue)
        guard abs(value - origin) > 0.5 else { return }
        (isEnabled ? NSColor.controlAccentColor : NSColor.disabledControlTextColor).setFill()
        NSBezierPath(roundedRect: NSRect(x: min(origin, value), y: track.minY, width: abs(value - origin), height: track.height),
                     xRadius: 1.5, yRadius: 1.5).fill()
    }
}

/// Luminance and RGB distribution of the displayed image, drawn as soft overlapping areas.
final class HistogramView: NSView {
    private var bins: [[CGFloat]] = []
    private var generation = 0

    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: 64) }

    func show(_ image: CGImage?) {
        generation += 1
        let current = generation
        guard let image else { bins = []; needsDisplay = true; return }
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let result = Self.compute(image)
            DispatchQueue.main.async { [weak self] in
                guard let self, self.generation == current else { return }
                self.bins = result
                self.needsDisplay = true
            }
        }
    }

    /// Red, green, blue and luminance, 64 bins each, normalised to the tallest bin (ignoring clipped ends).
    static func compute(_ image: CGImage) -> [[CGFloat]] {
        let scale = min(1, 192 / CGFloat(max(image.width, image.height)))
        let w = max(1, Int(CGFloat(image.width) * scale)), h = max(1, Int(CGFloat(image.height) * scale))
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                  space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
              let data = ctx.data else { return [] }
        ctx.interpolationQuality = .medium
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        let px = data.bindMemory(to: UInt8.self, capacity: w * h * 4)
        var counts = Array(repeating: Array(repeating: 0, count: 64), count: 4)
        for i in 0..<(w * h) {
            let r = Int(px[i * 4]), g = Int(px[i * 4 + 1]), b = Int(px[i * 4 + 2])
            counts[0][r >> 2] += 1; counts[1][g >> 2] += 1; counts[2][b >> 2] += 1
            counts[3][min(63, (r * 54 + g * 183 + b * 19) >> 10)] += 1
        }
        let peak = max(1, counts.flatMap { $0[1..<63] }.max() ?? 1)
        return counts.map { channel in channel.map { min(1, CGFloat($0) / CGFloat(peak)) } }
    }

    override func draw(_ dirtyRect: NSRect) {
        let frame = bounds.insetBy(dx: 0.5, dy: 0.5)
        let shape = NSBezierPath(roundedRect: frame, xRadius: 6, yRadius: 6)
        NSColor.quaternaryLabelColor.withAlphaComponent(0.5).setFill()
        shape.fill()
        guard bins.count == 4 else { return }
        NSGraphicsContext.saveGraphicsState()
        shape.addClip()
        let colours: [NSColor] = [.systemRed, .systemGreen, .systemBlue, .secondaryLabelColor]
        for (channel, colour) in zip(bins, colours) {
            let area = NSBezierPath()
            area.move(to: NSPoint(x: frame.minX, y: frame.minY))
            for (i, v) in channel.enumerated() {
                area.line(to: NSPoint(x: frame.minX + frame.width * CGFloat(i) / 63, y: frame.minY + 4 + (frame.height - 8) * v))
            }
            area.line(to: NSPoint(x: frame.maxX, y: frame.minY))
            area.close()
            colour.withAlphaComponent(colour == .secondaryLabelColor ? 0.35 : 0.22).setFill()
            area.fill()
        }
        NSGraphicsContext.restoreGraphicsState()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsDisplay = true
    }
}

/// Side panel: Auto Enhance, histogram, look, grouped adjustment sliders, Show Original and Reset All.
final class AdjustPanelController: NSViewController, NSTextFieldDelegate {
    /// Called on every change (live preview); `final` is true at the end of a slider drag or a click.
    var onChange: ((Adjustments, _ final: Bool) -> Void)?
    var onBeginChange: (() -> Void)?
    var onShowOriginal: ((Bool) -> Void)?

    private(set) var adjustments = Adjustments()
    private var sliders: [Adjustments.Key: ResettingSlider] = [:]
    private var valueFields: [Adjustments.Key: NSTextField] = [:]
    private var nameLabels: [Adjustments.Key: NSTextField] = [:]
    private let lookPopup = NSPopUpButton()
    private let autoButton = RoundedToggleButton(title: L("Auto Enhance"))
    let histogram = HistogramView()

    static let groups: [(title: String, keys: [Adjustments.Key])] = [
        (L("Lighting"), [.exposure, .brightness, .contrast, .highlights, .shadows]),
        (L("Colour"), [.saturation, .vibrance, .temperature, .tint]),
        (L("Detail"), [.sharpness, .vignette]),
    ]

    override func loadView() {

        autoButton.target = self
        autoButton.action = #selector(autoChanged)
        autoButton.toolTip = L("Let the computer balance exposure, colour and contrast")
        // The card belongs to Adjust mode (no Info | Adjust tabs): a plain heading, Auto on the right (IMG42 sketch 3).
        let title = NSTextField(labelWithString: L("Light and colour"))
        title.font = .systemFont(ofSize: 15, weight: .semibold)
        title.lineBreakMode = .byTruncatingTail
        title.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let header = NSStackView(views: [title, NSView(), autoButton])
        header.alignment = .centerY

        histogram.setAccessibilityElement(true)
        histogram.setAccessibilityRole(.image)
        histogram.setAccessibilityLabel(L("Histogram"))

        // Label above the field, a standard full-width pop-up (not a small tinted capsule).
        let lookLabel = NSTextField(labelWithString: L("Look"))
        lookLabel.font = .systemFont(ofSize: 12)
        lookLabel.textColor = .secondaryLabelColor
        for look in Adjustments.Look.allCases { lookPopup.addItem(withTitle: look.title) }
        lookPopup.controlSize = .regular
        lookPopup.bezelStyle = .push
        lookPopup.font = .systemFont(ofSize: NSFont.systemFontSize)
        lookPopup.setAccessibilityLabel(L("Look"))
        lookPopup.target = self
        lookPopup.action = #selector(lookChanged)
        let lookRow = NSStackView(views: [lookLabel, lookPopup])
        lookRow.orientation = .vertical
        lookRow.alignment = .leading
        lookRow.spacing = 4
        lookPopup.widthAnchor.constraint(equalTo: lookRow.widthAnchor).isActive = true

        var rows: [NSView] = [header, histogram, lookRow]
        for group in Self.groups {
            rows.append(separator())
            rows.append(groupHeader(group.title, keys: group.keys))
            for key in group.keys { rows.append(row(for: key)) }
        }

        let reset = NSButton(title: L("Reset All"), target: self, action: #selector(resetAll))
        reset.bezelStyle = .push
        let original = HoldButton(title: L("Before / After"), target: nil, action: nil)
        original.bezelStyle = .push
        original.toolTip = L("Hold to see the original; holding M does the same")
        original.onChange = { [weak self] on in self?.onShowOriginal?(on) }
        let buttons = NSStackView(views: [original, reset])
        buttons.distribution = .fillEqually
        buttons.spacing = 8
        rows += [separator(), buttons]

        let stack = NSStackView(views: rows)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 8
        stack.setCustomSpacing(12, after: header)
        stack.setCustomSpacing(12, after: histogram)
        stack.translatesAutoresizingMaskIntoConstraints = false
        for v in rows { v.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true }

        let document = FlippedView()
        document.translatesAutoresizingMaskIntoConstraints = false
        document.addSubview(stack)
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false
        scroll.documentView = document
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: document.topAnchor, constant: 14),
            stack.leadingAnchor.constraint(equalTo: document.leadingAnchor, constant: 16),
            stack.trailingAnchor.constraint(equalTo: document.trailingAnchor, constant: -16),
            stack.bottomAnchor.constraint(equalTo: document.bottomAnchor, constant: -16),
            document.widthAnchor.constraint(equalTo: scroll.contentView.widthAnchor),
        ])
        view = scroll
    }

    private func separator() -> NSView {
        let box = NSBox()
        box.boxType = .separator
        return box
    }

    private func groupHeader(_ title: String, keys: [Adjustments.Key]) -> NSView {
        let label = Inspector42.header(title)
        let reset = ActionButton(symbol: "arrow.counterclockwise", toolTip: L("Reset these adjustments")) { [weak self] in
            guard let self, keys.contains(where: { self.adjustments[$0] != 0 }) else { return }
            self.onBeginChange?()
            for key in keys { self.adjustments[key] = 0 }
            self.sync()
            self.onChange?(self.adjustments, true)
        }
        return NSStackView(views: [label, NSView(), reset])
    }

    private func row(for key: Adjustments.Key) -> NSView {
        let name = NSTextField(labelWithString: key.title)
        name.font = .systemFont(ofSize: 12)
        let value = NSTextField(string: "0")
        value.font = .monospacedDigitSystemFont(ofSize: 11, weight: .regular)
        value.alignment = .right
        value.isBordered = false
        value.drawsBackground = false
        value.focusRingType = .none
        value.delegate = self
        value.identifier = NSUserInterfaceItemIdentifier("value." + key.rawValue)
        value.setAccessibilityLabel(key.title)
        value.widthAnchor.constraint(equalToConstant: 44).isActive = true
        let header = NSStackView(views: [name, NSView(), value])
        let slider = ResettingSlider(value: 0, minValue: key.range.lowerBound, maxValue: key.range.upperBound, target: self, action: #selector(sliderMoved(_:)))
        let cell = AdjustSliderCell()
        cell.minValue = key.range.lowerBound
        cell.maxValue = key.range.upperBound
        cell.controlSize = .small
        slider.cell = cell
        slider.target = self
        slider.action = #selector(sliderMoved(_:))
        slider.isContinuous = true
        slider.controlSize = .small
        slider.toolTip = L("Double-click to reset")
        slider.onBegin = { [weak self] in self?.onBeginChange?() }
        slider.onEnd = { [weak self] in
            guard let self else { return }
            self.onChange?(self.adjustments, true)
        }
        slider.onReset = { [weak self] in
            guard let self, self.adjustments[key] != 0 else { return }
            self.onBeginChange?()
            self.adjustments[key] = 0
            self.sync()
            self.onChange?(self.adjustments, true)
        }
        sliders[key] = slider
        valueFields[key] = value
        nameLabels[key] = name
        slider.identifier = NSUserInterfaceItemIdentifier(key.rawValue)
        let stack = NSStackView(views: [header, slider])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 0
        header.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        slider.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        return stack
    }

    func set(_ adjustments: Adjustments) {
        self.adjustments = adjustments
        if isViewLoaded { sync() }
    }

    private func sync() {
        for key in Adjustments.Key.allCases { showValue(key) }
        lookPopup.selectItem(at: adjustments.look.rawValue)
        autoButton.state = adjustments.autoEnhance ? .on : .off
        autoButton.refresh()
    }

    /// Changed values read in full colour, untouched ones are muted, so edits stand out at a glance.
    private func showValue(_ key: Adjustments.Key) {
        let v = adjustments[key]
        sliders[key]?.doubleValue = v
        sliders[key]?.needsDisplay = true
        if valueFields[key]?.currentEditor() == nil { valueFields[key]?.stringValue = Self.format(v) }
        valueFields[key]?.textColor = v == 0 ? .tertiaryLabelColor : .labelColor
        nameLabels[key]?.textColor = v == 0 ? .secondaryLabelColor : .labelColor
    }

    static func format(_ v: Double) -> String {
        let i = Int(v.rounded())
        return i > 0 ? "+\(i)" : "\(i)"
    }

    override func viewWillAppear() {
        super.viewWillAppear()
        sync()
    }

    @objc private func sliderMoved(_ sender: ResettingSlider) {
        guard let raw = sender.identifier?.rawValue, let key = Adjustments.Key(rawValue: raw) else { return }
        // Keyboard/accessibility actions do not pass through mouseDown's begin/end callbacks.
        if !sender.isTrackingDrag { onBeginChange?() }
        adjustments[key] = sender.doubleValue.rounded()
        showValue(key)
        onChange?(adjustments, !sender.isTrackingDrag)
    }

    /// A typed value ("+25", "−10", "7") is clamped to the slider's range; anything else restores the shown value.
    func controlTextDidEndEditing(_ notification: Notification) {
        guard let field = notification.object as? NSTextField, let raw = field.identifier?.rawValue,
              raw.hasPrefix("value."), let key = Adjustments.Key(rawValue: String(raw.dropFirst(6))) else { return }
        let text = field.stringValue.trimmingCharacters(in: .whitespaces)
            .replacingOccurrences(of: "−", with: "-").replacingOccurrences(of: "+", with: "")
        guard let typed = Double(text.replacingOccurrences(of: ",", with: ".")), typed.isFinite else { showValue(key); return }
        let value = min(key.range.upperBound, max(key.range.lowerBound, typed.rounded()))
        guard value != adjustments[key] else { showValue(key); return }
        onBeginChange?()
        adjustments[key] = value
        showValue(key)
        onChange?(adjustments, true)
    }

    @objc private func lookChanged() {
        onBeginChange?()
        adjustments.look = Adjustments.Look(rawValue: lookPopup.indexOfSelectedItem) ?? .none
        onChange?(adjustments, true)
    }

    @objc private func autoChanged() {
        onBeginChange?()
        adjustments.autoEnhance = autoButton.state == .on
        autoButton.refresh()
        onChange?(adjustments, true)
    }

    @objc private func resetAll() {
        guard !adjustments.isIdentity else { return }
        onBeginChange?()
        adjustments = Adjustments()
        sync()
        onChange?(adjustments, true)
    }
}

/// Small borderless symbol button running a closure (group reset).
final class ActionButton: NSButton {
    private let handler: () -> Void

    init(symbol: String, toolTip: String, handler: @escaping () -> Void) {
        self.handler = handler
        super.init(frame: .zero)
        image = NSImage.suite(symbol, toolTip)
        imagePosition = .imageOnly
        isBordered = false
        contentTintColor = .secondaryLabelColor
        self.toolTip = toolTip
        target = self
        action = #selector(run)
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    @objc private func run() { handler() }
}

final class FlippedView: NSView {
    override var isFlipped: Bool { true }
}

/// A toggle drawn as a rounded rectangle (radius 10, Stage42.buttonRadius): a quiet fill when off, an accent-tinted
/// fill and accent text when on — instead of the small grey push-button capsule.
final class RoundedToggleButton: NSButton {
    convenience init(title: String) {
        self.init(frame: .zero)
        self.title = title
        setButtonType(.pushOnPushOff)
        isBordered = false
        wantsLayer = true
        layer?.cornerRadius = Stage42.buttonRadius
        layer?.cornerCurve = .continuous
        font = .systemFont(ofSize: 13, weight: .medium)
        setAccessibilityLabel(title)
        refresh()
    }

    override var intrinsicContentSize: NSSize {
        let text = (title as NSString).size(withAttributes: [.font: font ?? .systemFont(ofSize: 13)])
        return NSSize(width: ceil(text.width) + 24, height: 28)
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        refresh()
    }

    func refresh() {
        let on = state == .on
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = (on ? NSColor.controlAccentColor.withAlphaComponent(0.22)
                                         : NSColor.labelColor.withAlphaComponent(0.08)).cgColor
        }
        let style = NSMutableParagraphStyle()
        style.alignment = .center
        attributedTitle = NSAttributedString(string: title, attributes: [
            .font: font ?? .systemFont(ofSize: 13, weight: .medium),
            .foregroundColor: on ? NSColor.controlAccentColor : NSColor.labelColor,
            .paragraphStyle: style,
        ])
    }
}
