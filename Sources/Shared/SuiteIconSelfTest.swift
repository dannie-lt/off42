import AppKit

/// --selftest checks for the suite icon set: every icon builds a path inside the 24-unit grid, every
/// SF Symbol name the code uses resolves to a suite icon, and rendered images carry ink.
public enum SuiteIconSelfTest {
    public static func run() -> Int32 {
        var checks = 0, failures = 0
        func expect(_ ok: Bool, _ message: @autoclosure () -> String) {
            checks += 1
            if !ok { failures += 1; print("FAIL SuiteIcon: \(message())") }
        }
        for name in SuiteIconData.icons.keys.sorted() {
            guard let (_, path) = SuiteIcon.path(name) else { expect(false, "\(name) has no path"); continue }
            let box = path.boundingBoxOfPath
            expect(!path.isEmpty && box.minX >= 0 && box.minY >= 0 && box.maxX <= 24 && box.maxY <= 24,
                   "\(name) outside the 24-unit grid: \(box)")
        }
        for (symbol, target) in SuiteIconData.sfSymbols {
            expect(SuiteIconData.icons[target] != nil, "\(symbol) maps to missing icon \(target)")
        }
        for alias in SuiteIconData.aliases.keys {
            expect(SuiteIcon.path(alias) != nil, "alias \(alias) does not resolve")
        }
        // A stroked, a filled and a solid (".fill") icon must all put ink on an 18-point image.
        for (symbol, label) in [("arrow.uturn.backward", "undo"), ("play.fill", "play"), ("checkmark.circle.fill", "solid check")] {
            let image = NSImage.suite(symbol, label)
            expect(image?.isTemplate == true && image?.size == NSSize(width: 18, height: 18), "\(label) is not an 18 pt template")
            expect(ink(image) > 0.04, "\(label) renders blank")
        }
        expect(ink(NSImage.suite("checkmark.circle.fill")) > ink(NSImage.suite("checkmark.circle")) * 1.5,
               "solid variant is not filled")
        // The Apple set (design/icons/APPLE-ICONS.md) covers every suite name and draws ink at every scale and weight;
        // a fill variant is not lighter than its outline (grid fills split into tiles, so they can be close).
        for name in SuiteIconData.icons.keys.sorted() {
            expect(AppleIcon.has(name), "Apple set has no \(name)")
        }
        for name in AppleIconData.icons.keys.sorted() {
            for side: CGFloat in [16, 18, 22] {
                for weight in [AppleIcon.Weight.light, .semibold] {
                    expect(ink(AppleIcon.image(name, side: side, weight: weight)) > 0.02, "Apple \(name) \(side) pt renders blank")
                }
            }
            if AppleIconData.icons[name]?.fill != nil {
                expect(ink(AppleIcon.image(name, side: 18, solid: true)) > ink(AppleIcon.image(name, side: 18)) * 0.9,
                       "Apple \(name) fill is not filled")
            }
        }
        expect(ink(AppleIcon.image("trash", side: 18, weight: .semibold)) > ink(AppleIcon.image("trash", side: 18, weight: .light)),
               "Apple semibold is not heavier than light")
        // Apple-side SF names (2026-12-19): every target is drawn, Apple-only icons are not suite names, and mapping
        // is stable — AppleIconView maps the name it is given again, so a mapped name must map to itself.
        for (symbol, target) in AppleIconData.sfSymbols {
            expect(AppleIcon.has(target), "Apple \(symbol) maps to missing icon \(target)")
        }
        for name in AppleIconData.appleOnly {
            expect(AppleIconData.icons[name] != nil && SuiteIconData.icons[name] == nil, "Apple-only \(name) is not Apple-only")
        }
        for symbol in Array(SuiteIconData.sfSymbols.keys) + Array(AppleIconData.sfSymbols.keys) {
            guard let mapped = SuiteIcon.name(forSymbol: symbol) else { continue }
            expect((SuiteIcon.name(forSymbol: mapped) ?? mapped) == mapped, "\(symbol) → \(mapped) maps again to another icon")
        }
        // The SF names the apps use for calls, mail, number formats and page rotation reach the intended drawing
        // (COM42 showed a smartphone for voice calls; PDF42's Rotate Left turned clockwise like Rotate Right).
        let intended: [(String, String)] = [
            ("phone", "handset"), ("phone.fill", "handset"), ("phone.arrow.up.right", "handset"), ("phone.down.fill", "hangUp"),
            ("video", "video"), ("video.fill", "video"), ("camera", "camera"), ("camera.fill", "camera"),
            ("tray", "inbox"), ("tray.fill", "inbox"), ("paperplane", "send"), ("paperplane.fill", "send"),
            ("arrowshape.turn.up.left", "reply"), ("arrowshape.turn.up.left.fill", "reply"),
            ("arrowshape.turn.up.right", "forward"), ("arrowshape.turn.up.left.2", "replyAll"),
            ("percent", "percent"), ("dollarsign", "currency"), ("eurosign", "currency"), ("banknote", "currency"),
            ("rotate.left", "rotateLeft"), ("arrow.counterclockwise", "rotateLeft"), ("rotate.right", "rotate"),
            ("waveform", "wave"), ("command", "shortcut"),
        ]
        for (symbol, icon) in intended {
            expect(SuiteIcon.name(forSymbol: symbol) == icon, "\(symbol) resolves to \(SuiteIcon.name(forSymbol: symbol) ?? "nil"), not \(icon)")
            expect(AppleIcon.has(icon), "Apple set has no \(icon)")
        }
        let smartphone = alpha(AppleIcon.image("phone", side: 18))
        expect(alpha(NSImage.suite("iphone")) == smartphone, "iphone no longer draws the smartphone")
        expect(difference(alpha(NSImage.suite("phone")), smartphone) > 0.2, "phone (call) still draws a smartphone")
        expect(difference(alpha(NSImage.suite("video")), alpha(NSImage.suite("camera"))) > 0.2, "video draws the photo camera")
        // Rotate Left is the mirror image of Rotate Right, so the two turn opposite ways.
        let left = alpha(NSImage.suite("rotate.left")), right = alpha(NSImage.suite("rotate.right"))
        expect(difference(left, right) > 0.2, "rotate.left and rotate.right draw the same arrow")
        expect(difference(left, mirrored(right)) < 0.05, "rotate.left is not the mirror image of rotate.right")
        print("Suite icons: \(checks - failures)/\(checks) passed (\(SuiteIconData.icons.count) icons, \(SuiteIconData.sfSymbols.count) SF names)")
        return failures == 0 ? 0 : 1
    }

    /// Coverage (alpha > 0.3) of a 36×36 rendering, row by row.
    private static func alpha(_ image: NSImage?) -> [Bool] {
        guard let image, let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 36, pixelsHigh: 36, bitsPerSample: 8,
                                                    samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                                    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else { return [] }
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
        image.draw(in: NSRect(x: 0, y: 0, width: 36, height: 36))
        NSGraphicsContext.restoreGraphicsState()
        var out: [Bool] = []
        for y in 0..<36 { for x in 0..<36 { out.append((rep.colorAt(x: x, y: y)?.alphaComponent ?? 0) > 0.3) } }
        return out
    }

    private static func mirrored(_ a: [Bool]) -> [Bool] {
        guard a.count == 36 * 36 else { return a }
        return (0..<36 * 36).map { a[($0 / 36) * 36 + 35 - $0 % 36] }
    }

    /// Pixels covered by exactly one of two renderings, as a share of the pixels either covers.
    private static func difference(_ a: [Bool], _ b: [Bool]) -> Double {
        guard a.count == b.count, !a.isEmpty else { return 1 }
        let either = zip(a, b).filter { $0 || $1 }.count, one = zip(a, b).filter { $0 != $1 }.count
        return either == 0 ? 0 : Double(one) / Double(either)
    }

    /// Share of covered pixels in a 36×36 rendering.
    private static func ink(_ image: NSImage?) -> Double {
        guard let image, let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 36, pixelsHigh: 36, bitsPerSample: 8,
                                                    samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                                    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else { return 0 }
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
        image.draw(in: NSRect(x: 0, y: 0, width: 36, height: 36))
        NSGraphicsContext.restoreGraphicsState()
        var covered = 0
        for y in 0..<36 { for x in 0..<36 where (rep.colorAt(x: x, y: y)?.alphaComponent ?? 0) > 0.3 { covered += 1 } }
        return Double(covered) / (36 * 36)
    }
}
