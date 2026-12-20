import SwiftUI
import UIKit

/// OFF42's interface icon set for the Apple system on iPhone and iPad (design/icons/APPLE-ICONS.md): the suite drawings
/// fitted to Apple text and controls — three weights, optical scales (menu 16, toolbar 18, iOS 22 pt), outline and
/// fill variants. The same data and drawing as the Mac apps (`Sources/Shared/AppleIcon.swift`); not SF Symbols.
enum AppleIcon {
    enum Weight: Int { case light = 0, regular, semibold }

    static func strokeUnits(side: CGFloat, weight: Weight) -> CGFloat {
        let scale = side <= 16 ? 0 : side < 21 ? 1 : 2
        return AppleIconData.weights[weight.rawValue][scale] * 24 / side
    }

    static func entry(_ name: String) -> AppleIconData.E? {
        AppleIconData.icons[name] ?? AppleIconData.aliases[name].flatMap { AppleIconData.icons[$0] }
    }

    static func has(_ name: String) -> Bool { entry(name) != nil }

    /// A template image `side` points square, or nil when the Apple set has no such icon.
    static func image(_ name: String, side: CGFloat, solid: Bool = false, weight: Weight = .regular) -> UIImage? {
        guard let entry = entry(name) else { return nil }
        let format = UIGraphicsImageRendererFormat.preferred()
        let image = UIGraphicsImageRenderer(size: CGSize(width: side, height: side), format: format).image { context in
            draw(entry, in: context.cgContext, scale: side / 24, side: side, solid: solid, weight: weight)
        }
        return image.withRenderingMode(.alwaysTemplate)
    }

    /// Draws an icon on the 24-unit grid (y down) scaled by `scale`, in black.
    static func draw(_ e: AppleIconData.E, in ctx: CGContext, scale: CGFloat, side: CGFloat, solid: Bool, weight: Weight) {
        let small = side <= 16
        let stroke = max(strokeUnits(side: side, weight: weight), 1 / scale)
        ctx.saveGState()
        ctx.scaleBy(x: scale, y: scale)
        ctx.setFillColor(UIColor.black.cgColor)
        ctx.setStrokeColor(UIColor.black.cgColor)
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

/// SwiftUI form of the Apple icon set: a template image in the current foreground style.
struct AppleIconView: View {
    let name: String
    let side: CGFloat
    let solid: Bool
    let weight: AppleIcon.Weight

    init(_ name: String, side: CGFloat = 22, solid: Bool = false, weight: AppleIcon.Weight = .regular) {
        self.name = SuiteIcon.name(for: name) ?? name
        self.side = side
        self.solid = solid || name.hasSuffix(".fill")
        self.weight = weight
    }

    var body: some View {
        Image(suite: name, side: side, solid: solid, weight: weight)
            .frame(width: side, height: side)
            .accessibilityHidden(true)
    }
}
