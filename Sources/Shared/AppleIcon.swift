import AppKit

/// OFF42's interface icon set for the Apple system (design/icons/APPLE-ICONS.md, drawn 2026-12-19): the suite
/// drawings fitted to Apple text and controls — three weights, optical scales (menu 16, toolbar 18, iOS 22 pt),
/// outline and fill variants, dots that grow with the weight. It is not SF Symbols.
public enum AppleIcon {
    public enum Weight: Int { case light = 0, regular, semibold }

    /// The stroke in grid units for a side and weight: points on screen converted to the 24-unit grid.
    static func strokeUnits(side: CGFloat, weight: Weight) -> CGFloat {
        let scale = side <= 16 ? 0 : side < 21 ? 1 : 2
        let points = AppleIconData.weights[weight.rawValue][scale]
        return points * 24 / side
    }

    static func entry(_ name: String) -> AppleIconData.E? {
        AppleIconData.icons[name] ?? AppleIconData.aliases[name].flatMap { AppleIconData.icons[$0] }
    }

    public static func has(_ name: String) -> Bool { entry(name) != nil }

    /// A template image, or nil when the Apple set has no such icon.
    public static func image(_ name: String, side: CGFloat, solid: Bool = false, weight: Weight = .regular,
                             label: String? = nil) -> NSImage? {
        guard let entry = Self.entry(name) else { return nil }
        let image = NSImage(size: NSSize(width: side, height: side), flipped: true) { rect in
            guard let ctx = NSGraphicsContext.current?.cgContext else { return false }
            draw(entry, in: ctx, scale: rect.width / 24, side: side, solid: solid, weight: weight)
            return true
        }
        image.isTemplate = true
        image.accessibilityDescription = label
        return image
    }

    /// Draws an icon on the 24-unit grid (y down) scaled by `scale`, in black.
    static func draw(_ e: AppleIconData.E, in ctx: CGContext, scale: CGFloat, side: CGFloat, solid: Bool, weight: Weight) {
        let small = side <= 16
        let stroke = max(strokeUnits(side: side, weight: weight), 1 / scale)
        ctx.saveGState()
        ctx.scaleBy(x: scale, y: scale)
        ctx.setFillColor(NSColor.black.cgColor)
        ctx.setStrokeColor(NSColor.black.cgColor)
        ctx.setLineWidth(stroke)
        ctx.setLineCap(.round)
        ctx.setLineJoin(.round)

        func stroked(_ s: [Float]) { guard !s.isEmpty else { return }; ctx.addPath(SuiteIcon.build(s)); ctx.strokePath() }
        func filled(_ s: [Float]) { guard !s.isEmpty else { return }; ctx.addPath(SuiteIcon.build(s)); ctx.fillPath() }
        func both(_ s: [Float]) { guard !s.isEmpty else { return }; ctx.addPath(SuiteIcon.build(s)); ctx.drawPath(using: .fillStroke) }
        func dots(_ d: [Float]) {
            var i = 0
            while i + 2 < d.count {
                let r = d[i + 2] < 0 ? AppleIconData.dotRadius * stroke : CGFloat(d[i + 2]) * stroke / 1.8
                ctx.fillEllipse(in: CGRect(x: CGFloat(d[i]) - r, y: CGFloat(d[i + 1]) - r, width: 2 * r, height: 2 * r))
                i += 3
            }
        }

        let fill = small ? (e.smallFill ?? e.fill) : e.fill
        if solid, let f = fill {
            ctx.beginTransparencyLayer(auxiliaryInfo: nil)
            both(f.solid)
            ctx.setBlendMode(.clear)
            stroked(f.cut)
            filled(f.hole)
            dots(f.cutDots)
            ctx.setBlendMode(.normal)
            ctx.endTransparencyLayer()
            stroked(f.line)
            dots(f.dots)
        } else {
            both(e.solid)
            stroked(small ? (e.small ?? e.outline) : e.outline)
            dots(e.dots)
        }
        ctx.restoreGState()
    }
}

import SwiftUI

/// SwiftUI form of the Apple icon set (EML42, CAL42, NOT42, COM42): a template image in the current foreground style.
public struct AppleIconView: View {
    let name: String
    let side: CGFloat
    let solid: Bool
    let weight: AppleIcon.Weight

    public init(_ name: String, side: CGFloat = 18, solid: Bool = false, weight: AppleIcon.Weight = .regular) {
        self.name = SuiteIcon.name(forSymbol: name) ?? name
        self.side = side
        self.solid = solid
        self.weight = weight
    }

    public var body: some View {
        Image(nsImage: AppleIcon.image(name, side: side, solid: solid, weight: weight) ?? NSImage())
            .renderingMode(.template)
            .frame(width: side, height: side)
            .accessibilityHidden(true)
    }
}
