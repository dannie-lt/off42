// Draws AppIcon.iconset (16…1024 px) for a Suite42 app, macOS 11+ style.
// usage: swift make_icon.swift <out-dir> <PDF42|DOC42|XLS42|IMG42|PPT42|SCN42|LBL42> [preview.png]
//        swift make_icon.swift --png <out-dir> <APP>   writes <app>-<px>.png (16…512) for the web, Windows and Linux
//        (scripts/export-app-icons.sh copies them everywhere, so every platform shows these same icons).
//
// Family look: a coloured squircle (Apple icon grid: 824/1024 body, 100 px margins, soft drop shadow). Each app
// shows its tool rather than a generic file sheet: PDF42 a signed sheet with a seal, DOC42 a written page with a fountain-pen nib,
// XLS42 a table with a chart, IMG42 a photograph, PPT42 a screen on a tripod, SCN42 a page leaving a scanner,
// LBL42 a sheet of stickers with one barcode label peeling off.
// Glyphs are drawn in a 100×100, y-down space (the design mockups' SVG coordinates) mapped onto the body.
// Sizes ≤ 32 px keep only each object's silhouette with thicker marks.
import AppKit

var args = CommandLine.arguments
let pngMode = args.count > 1 && args[1] == "--png"
if pngMode { args.remove(at: 1) }
/// --bleed <out.png> <APP> [px]: a full square, 1024 px by default (iOS store/home icon; the platform applies the mask). It shows the
/// Mac icon's body without its squircle, background to the edges.
let bleedMode = args.count > 1 && args[1] == "--bleed"
/// --layer <out.png> <APP>: the glyph alone on transparency, 432 px, for an Android adaptive-icon foreground
/// (108 dp canvas; the files stay inside the circular safe zone).
let layerMode = args.count > 1 && args[1] == "--layer"
if bleedMode || layerMode { args.remove(at: 1) }
let outDir = URL(fileURLWithPath: args[1])
let app = args[2]

func rgb(_ hex: Int, _ a: CGFloat = 1) -> NSColor {
    NSColor(srgbRed: CGFloat(hex >> 16 & 0xFF) / 255, green: CGFloat(hex >> 8 & 0xFF) / 255, blue: CGFloat(hex & 0xFF) / 255, alpha: a)
}

/// Background gradient (top, bottom).
let palette: [String: (top: NSColor, bottom: NSColor)] = [
    "PDF42": (rgb(0xFF6A5C), rgb(0xD81E35)),
    "DOC42": (rgb(0x4FA3FF), rgb(0x1659D6)),
    "XLS42": (rgb(0x3FD486), rgb(0x0E8A4A)),
    "IMG42": (rgb(0xB57CFF), rgb(0x6A2BD9)),
    "PPT42": (rgb(0xFFB547), rgb(0xE5671A)),
    "SCN42": (rgb(0x3FD8E0), rgb(0x0B8FA6)),
    "LBL42": (rgb(0xFF9470), rgb(0xF2603A)),
    "EML42": (rgb(0x38BDF8), rgb(0x1D4ED8)),
    "COM42": (rgb(0x818CF8), rgb(0x4338CA)),
    "CAL42": (rgb(0xFB7185), rgb(0xE11D48)),
    "NOT42": (rgb(0xFCD34D), rgb(0xD97706)),
]

/// The OFF42 group mark: six lever-arch files, four and two, on a shelf board running off both edges, on ivory
/// (approved 2026-12-08). `OFF42` draws it; OFF42-<VARIANT>-<FOREST|IVORY> draws the round 7 drafts kept in
/// design/suite-logo/round7.
let isSuite = app.hasPrefix("OFF42")
let suiteParts = app.split(separator: "-").map(String.init)
let suiteVariant = suiteParts.count > 1 ? suiteParts[1] : "PLANK42"
let suiteIvory = suiteParts.count > 2 ? suiteParts[2] == "IVORY" : true
/// App colours in spectral order: PDF, LBL, PPT, XLS, SCN, DOC, IMG.
let suiteAccents = [0xE8394B, 0xF26A45, 0xF2812B, 0x21A862, 0x19A9BD, 0x2F74E8, 0x8A4CF2]
let suiteColors = suiteIvory ? (top: rgb(0xFFFCF3), bottom: rgb(0xE9DFC9)) : (top: rgb(0x3F9478), bottom: rgb(0x14493A))
guard let colors = isSuite ? suiteColors : palette[app] else { fatalError("unknown app \(app)") }

/// Output pixels per 1024-unit; shadows are specified in device space, so they are scaled by hand.
var deviceScale: CGFloat = 1

/// Superellipse (n = 5) — close to Apple's continuous-corner icon shape.
func squircle(_ r: NSRect) -> NSBezierPath {
    let p = NSBezierPath()
    let n: CGFloat = 5, steps = 720
    for i in 0..<steps {
        let t = CGFloat(i) / CGFloat(steps) * 2 * .pi
        let c = cos(t), s = sin(t)
        let x = r.midX + r.width / 2 * copysign(pow(abs(c), 2 / n), c)
        let y = r.midY + r.height / 2 * copysign(pow(abs(s), 2 / n), s)
        i == 0 ? p.move(to: NSPoint(x: x, y: y)) : p.line(to: NSPoint(x: x, y: y))
    }
    p.close()
    return p
}

/// `blur` and `dy` are in 1024-unit icon space; dy < 0 casts downwards.
func withShadow(_ color: NSColor, blur: CGFloat, dy: CGFloat, _ draw: () -> Void) {
    NSGraphicsContext.saveGraphicsState()
    let sh = NSShadow()
    sh.shadowColor = color
    sh.shadowBlurRadius = blur * deviceScale
    sh.shadowOffset = NSSize(width: 0, height: dy * deviceScale)
    sh.set()
    draw()
    NSGraphicsContext.restoreGraphicsState()
}

// MARK: - Glyph space (100×100, y down)

func rr(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ r: CGFloat) -> NSBezierPath {
    NSBezierPath(roundedRect: NSRect(x: x, y: y, width: w, height: h), xRadius: r, yRadius: r)
}

func circle(_ cx: CGFloat, _ cy: CGFloat, _ r: CGFloat) -> NSBezierPath {
    NSBezierPath(ovalIn: NSRect(x: cx - r, y: cy - r, width: r * 2, height: r * 2))
}

/// Absolute SVG path data: M, L, H, V, C and Z.
func path(_ d: String) -> NSBezierPath {
    let p = NSBezierPath()
    var tokens: [String] = []
    var number = ""
    for ch in d {
        if ch.isLetter { if !number.isEmpty { tokens.append(number); number = "" }; tokens.append(String(ch)) }
        else if ch == " " || ch == "," { if !number.isEmpty { tokens.append(number); number = "" } }
        else if ch == "-" && !number.isEmpty { tokens.append(number); number = "-" }
        else { number.append(ch) }
    }
    if !number.isEmpty { tokens.append(number) }
    var i = 0, command = "M", current = NSPoint.zero
    func next() -> CGFloat { defer { i += 1 }; return CGFloat(Double(tokens[i])!) }
    while i < tokens.count {
        if tokens[i].first!.isLetter { command = tokens[i]; i += 1; if command == "Z" { p.close(); continue } }
        switch command {
        case "M": current = NSPoint(x: next(), y: next()); p.move(to: current); command = "L"
        case "L": current = NSPoint(x: next(), y: next()); p.line(to: current)
        case "H": current = NSPoint(x: next(), y: current.y); p.line(to: current)
        case "V": current = NSPoint(x: current.x, y: next()); p.line(to: current)
        case "C":
            let c1 = NSPoint(x: next(), y: next()), c2 = NSPoint(x: next(), y: next())
            current = NSPoint(x: next(), y: next())
            p.curve(to: current, controlPoint1: c1, controlPoint2: c2)
        default: fatalError("unsupported path command \(command)")
        }
    }
    return p
}

func fill(_ p: NSBezierPath, _ color: NSColor) { color.setFill(); p.fill() }

func stroke(_ p: NSBezierPath, _ color: NSColor, _ width: CGFloat) {
    p.lineWidth = width
    p.lineCapStyle = .round
    p.lineJoinStyle = .round
    color.setStroke()
    p.stroke()
}

/// Fills with a soft drop shadow (icon-space units, scaled to glyph space).
func lifted(_ p: NSBezierPath, _ color: NSColor, alpha: CGFloat = 0.26) {
    withShadow(NSColor.black.withAlphaComponent(alpha), blur: 26, dy: -10) { fill(p, color) }
}

/// Rotates clockwise by `degrees` around (cx, cy), like SVG `rotate()`.
func rotated(_ degrees: CGFloat, _ cx: CGFloat, _ cy: CGFloat, _ draw: () -> Void) {
    NSGraphicsContext.saveGraphicsState()
    let t = NSAffineTransform()
    t.translateX(by: cx, yBy: cy)
    t.rotate(byDegrees: degrees)
    t.translateX(by: -cx, yBy: -cy)
    t.concat()
    draw()
    NSGraphicsContext.restoreGraphicsState()
}

func clipped(_ clip: NSBezierPath, _ draw: () -> Void) {
    NSGraphicsContext.saveGraphicsState()
    clip.addClip()
    draw()
    NSGraphicsContext.restoreGraphicsState()
}

func star(_ cx: CGFloat, _ cy: CGFloat, outer: CGFloat, inner: CGFloat, points: Int) -> NSBezierPath {
    let p = NSBezierPath()
    for k in 0..<(points * 2) {
        let r = k % 2 == 0 ? outer : inner
        let a = -CGFloat.pi / 2 + CGFloat(k) * .pi / CGFloat(points)
        let pt = NSPoint(x: cx + r * cos(a), y: cy + r * sin(a))
        k == 0 ? p.move(to: pt) : p.line(to: pt)
    }
    p.close()
    return p
}

/// Draws in a 1024×1024 coordinate space (origin bottom-left).
func drawIcon(small: Bool) {
    let bodyRect = NSRect(x: 100, y: 100, width: 824, height: 824)
    if layerMode {
        // Scaled so the files (glyph box 13…87 × 13…75, centred on 50, 46) fit a 64 dp circle around the canvas
        // centre: launchers may mask the 108 dp canvas to a 72 dp circle. The shelf board runs on to the edges.
        let dp: CGFloat = 1024.0 / 108, s: CGFloat = 0.667 * dp
        let t = NSAffineTransform()
        t.translateX(by: (54 - 50 * 0.667) * dp, yBy: 1024 - (54 - 46 * 0.667) * dp)
        t.scaleX(by: s, yBy: -s)
        t.concat()
        drawGlyph(small: small)
        return
    }
    if bleedMode {
        // The editors keep the square 150.5…873.5 of the Mac icon; the group mark's wide shelf keeps the whole body
        // (100…924), so its files clear the platform's corner mask. The background runs past it.
        let inset: CGFloat = isSuite ? 100 : 150.5
        let k: CGFloat = 1024 / (1024 - 2 * inset)
        let t = NSAffineTransform()
        t.scale(by: k)
        t.translateX(by: -inset, yBy: -inset)
        t.concat()
    }
    // Body
    let body = bleedMode ? NSBezierPath(rect: NSRect(x: 0, y: 0, width: 1024, height: 1024)) : squircle(bodyRect)
    if !bleedMode {
        withShadow(NSColor.black.withAlphaComponent(0.28), blur: 28, dy: -12) {
            colors.bottom.setFill()
            body.fill()
        }
    }
    NSGraphicsContext.saveGraphicsState()
    body.addClip()
    NSGradient(starting: colors.top, ending: colors.bottom)!.draw(in: bodyRect, angle: -90)
    // Soft top light
    NSGradient(colors: [NSColor.white.withAlphaComponent(0.22), NSColor.white.withAlphaComponent(0)])!
        .draw(in: NSRect(x: 100, y: 560, width: 824, height: 364), angle: -90)

    // Glyph space: (0, 0) top-left of the body, 100 units across, y down.
    let t = NSAffineTransform()
    t.translateX(by: bodyRect.minX, yBy: bodyRect.maxY)
    t.scaleX(by: bodyRect.width / 100, yBy: -bodyRect.height / 100)
    t.concat()
    drawGlyph(small: small)
    NSGraphicsContext.restoreGraphicsState()
    if bleedMode { return }

    NSColor.white.withAlphaComponent(0.18).setStroke()
    body.lineWidth = 4
    body.stroke()
}

func drawGlyph(small: Bool) {
    let white = NSColor.white
    if isSuite { drawSuite(small: small); return }
    switch app {
    case "PDF42":
        // A signed sheet, tilted, with a round seal overlapping its corner.
        let ink = rgb(0xB3122A)
        rotated(-6, 50, 50) {
            lifted(rr(22, 14, 52, 68, 5), white)
            guard !small else { return }
            fill(rr(29, 23, 30, 4, 2), rgb(0xF0C9CD))
            for (y, w) in [(31.0, 38.0), (37, 34), (43, 36)] { fill(rr(29, CGFloat(y), CGFloat(w), 3, 1.5), rgb(0xEEDDE0)) }
            stroke(path("M28 66 C32 54 37 70 42 60 C45 54 47 66 52 61"), rgb(0x1F3D94), 2.6)
        }
        if small {
            stroke(circle(66, 66, 16), ink, 6)
        } else {
            fill(circle(66, 66, 16), white.withAlphaComponent(0.15))
            stroke(circle(66, 66, 16), ink, 3.4)
            stroke(circle(66, 66, 10.5), ink, 1.4)
            fill(star(66, 66.4, outer: 6, inner: 2.6, points: 5), ink)
        }

    case "DOC42":
        // A written page, tilted like the family's sheets, with a blue fountain-pen nib finishing its last line.
        let nibBlue = rgb(0x2C6FE0)
        rotated(-6, 50, 50) {
            lifted(rr(18, 12, 56, 72, 5), white)
            if !small {
                fill(rr(25, 21, 28, 5, 2.5), rgb(0xBBD3FA))
                for (y, w) in [(32.0, 42.0), (39, 38), (46, 42), (53, 34), (60, 40), (67, 20)] {
                    fill(rr(25, CGFloat(y), CGFloat(w), 3, 1.5), rgb(0xDCE6F5))
                }
            }
        }
        rotated(38, 70, 62) {
            // Nib scaled to ~60 %, its tip at the end of the last line.
            let t = NSAffineTransform(); t.translateX(by: 70 - 52 * 0.6, yBy: 62 - 48 * 0.6); t.scale(by: 0.6)
            let nib = path("M52 10 C65 26 72 42 68 57 L60 70 L52 86 L44 70 L36 57 C32 42 39 26 52 10 Z")
            nib.transform(using: t as AffineTransform)
            withShadow(NSColor.black.withAlphaComponent(0.3), blur: 20, dy: -8) { fill(nib, small ? rgb(0x0E3A8C) : nibBlue) }
            if !small {
                clipped(nib) { NSGradient(starting: rgb(0x5C9BFF), ending: rgb(0x1B55C4))!.draw(in: NSRect(x: 50, y: 30, width: 40, height: 60), angle: 0) }
                stroke(path("M\(70) \(62 + 0.6) L70 \(62 + 38 * 0.6)"), white, 1.6)
                fill(circle(70, 61, 2.6), white)
            }
        }

    case "XLS42":
        // A table whose numbers rise into a bar chart.
        let panel = rr(17, 19, 66, 62, 8)
        lifted(panel, white)
        if !small {
            clipped(panel) {
                fill(NSBezierPath(rect: NSRect(x: 17, y: 19, width: 66, height: 13)), rgb(0xD5F3E2))
                stroke(path("M39 32 V81 M61 32 V81"), rgb(0xE6F2EA), 1.2)
            }
        }
        let bars: [(CGFloat, CGFloat, CGFloat, Int)] = small
            ? [(25, 56, 18, 0x13A35A), (44, 45, 29, 0x13A35A), (63, 34, 40, 0x0E8A4A)]
            : [(25, 58, 16, 0x13A35A), (45, 47, 27, 0x13A35A), (65, 37, 37, 0x0E8A4A)]
        for (x, y, h, c) in bars { fill(rr(x, y, small ? 12 : 10, h, 2), rgb(c)) }
        if !small { stroke(path("M30 52 L50 41 L70 31"), rgb(0xF2A93B), 2.6) }

    case "PPT42":
        // A presentation screen on a tripod, showing a pie and bars.
        let accent = rgb(0xE5671A)
        if !small { lifted(rr(13, 16, 74, 6, 3), rgb(0xFFF3E2), alpha: 0.2) }
        lifted(small ? rr(15, 18, 70, 44, 3) : rr(17, 20, 66, 42, 3), white)
        if small {
            fill(circle(38, 40, 12), accent)
        } else {
            fill(circle(36, 41, 11), rgb(0xFCE3CF))
            let wedge = NSBezierPath()
            wedge.move(to: NSPoint(x: 36, y: 41))
            wedge.appendArc(withCenter: NSPoint(x: 36, y: 41), radius: 11, startAngle: -90, endAngle: 17, clockwise: false)
            wedge.close()
            fill(wedge, accent)
            fill(rr(54, 44, 6, 11, 1.5), rgb(0xF4A259))
            fill(rr(63, 37, 6, 18, 1.5), accent)
            fill(rr(72, 30, 6, 25, 1.5), rgb(0xC9520F))
        }
        stroke(path("M50 62 V72 M50 72 L37 87 M50 72 L63 87"), white, small ? 7 : 4)

    case "SCN42":
        // A page leaving a dark scanner through a glowing slot.
        lifted(rr(26, 12, 48, 48, 4), white)
        if !small {
            fill(rr(32, 20, 26, 4, 2), rgb(0x7FD3DC))
            for (y, w) in [(28.0, 36.0), (34, 32), (40, 34)] { fill(rr(32, CGFloat(y), CGFloat(w), 3, 1.5), rgb(0xCDEBEF)) }
        }
        let scanner = rr(13, 54, 74, 28, 8)
        withShadow(NSColor.black.withAlphaComponent(0.3), blur: 24, dy: -10) { fill(scanner, rgb(0x0D3A47)) }
        if !small {
            clipped(scanner) { NSGradient(starting: rgb(0x175062), ending: rgb(0x0A2E39))!.draw(in: NSRect(x: 13, y: 54, width: 74, height: 28), angle: 90) }
            fill(rr(19, 60, 62, 3, 1.5), rgb(0x1E5766))
            fill(circle(76, 73, 2.6), rgb(0x5CF2A0))
            withShadow(rgb(0x7FF7FF, 0.95), blur: 40, dy: 0) { fill(rr(9, 49, 82, 6, 3), rgb(0xA6FCFF)) }
            fill(rr(9, 50, 82, 4, 2), rgb(0xE9FFFF))
        } else {
            fill(rr(9, 48, 82, 8, 4), rgb(0xE9FFFF))
        }

    case "LBL42":
        // A sticker sheet with one barcode label peeling off its corner.
        let coral = rgb(0xF2603A)
        rotated(-5, 50, 50) {
            lifted(rr(18, 12, 54, 72, 5), white)
            if !small {
                for row in 0..<4 { for col in 0..<2 {
                    fill(rr(23 + CGFloat(col) * 23, 17 + CGFloat(row) * 16.5, 20, 13, 3), rgb(0xFDE3DA))
                } }
            }
        }
        rotated(9, 58, 60) {
            let label = rr(34, 44, 46, 30, 6)
            withShadow(NSColor.black.withAlphaComponent(0.28), blur: 22, dy: -8) { fill(label, white) }
            if small {
                for (i, x) in [42.0, 50, 58, 66].enumerated() { fill(rr(CGFloat(x), 51, i % 2 == 0 ? 4 : 3, 16, 0), rgb(0x2A1A16)) }
            } else {
                fill(rr(39, 49, 13, 4, 2), coral)
                let bars: [(Double, Double)] = [(40, 1.6), (43, 0.8), (45, 2.4), (49, 0.8), (51, 1.6), (54, 0.8), (56, 2.4), (60, 1.2),
                                                (62.5, 0.8), (64.5, 2.4), (68, 0.8), (70, 1.6), (73, 0.8)]
                for (x, w) in bars { fill(rr(CGFloat(x), 56, CGFloat(w), 12, 0), rgb(0x2A1A16)) }
                // The peeled corner: the label's back curls up showing the liner colour.
                fill(path("M80 61 L80 68 C80 71.3 77.3 74 74 74 L67 74 C71 70 75 66 80 61 Z"), rgb(0xFFD2C2))
                stroke(path("M80 61 C75 66 71 70 67 74"), coral.withAlphaComponent(0.6), 1)
            }
        }

    case "EML42":
        // A crisp tilted envelope with a folded flap and a subtle blue wax/accent badge.
        rotated(-5, 50, 52) {
            let env = rr(15, 24, 70, 52, 7)
            lifted(env, white)
            if !small {
                clipped(env) {
                    fill(path("M15 24 L50 53 L85 24 Z"), rgb(0xEBF3FF))
                    stroke(path("M15 24 L50 53 L85 24"), rgb(0x2563EB).withAlphaComponent(0.35), 2.4)
                    stroke(path("M17 74 L40 50"), rgb(0xCBD5E1), 1.6)
                    stroke(path("M83 74 L60 50"), rgb(0xCBD5E1), 1.6)
                }
            } else {
                stroke(path("M18 28 L50 54 L82 28"), rgb(0x1D4ED8), 5)
            }
        }
        if !small {
            withShadow(NSColor.black.withAlphaComponent(0.22), blur: 14, dy: -6) {
                fill(circle(74, 28, 10), rgb(0x38BDF8))
            }
            fill(circle(74, 28, 4.5), white)
        }

    case "COM42":
        // Overlapping chat speech bubble and crisp video camera badge.
        let bubble = rr(14, 18, 56, 44, 12)
        lifted(bubble, white)
        fill(path("M24 58 L18 72 L38 61 Z"), white)
        if !small {
            for (y, w) in [(31.0, 34.0), (41, 24)] {
                fill(rr(24, CGFloat(y), CGFloat(w), 4.2, 2.1), rgb(0xC7D2FE))
            }
        }
        let cam = rr(44, 48, 34, 26, 7)
        withShadow(NSColor.black.withAlphaComponent(0.28), blur: 18, dy: -7) { fill(cam, rgb(0xEEF2FF)) }
        fill(path("M77 56 L89 49 L89 73 L77 66 Z"), rgb(0xEEF2FF))
        if !small {
            fill(circle(55, 61, 5), rgb(0x4F46E5))
        }

    case "CAL42":
        // Crisp desk calendar with crimson header band, binding rings, and date grid.
        rotated(-4, 50, 52) {
            let page = rr(17, 20, 66, 64, 9)
            lifted(page, white)
            clipped(page) {
                fill(rr(17, 20, 66, 20, 0), rgb(0xE11D48))
            }
            if !small {
                fill(rr(29, 13, 6.5, 14, 3.2), rgb(0xFFE4E6))
                fill(rr(64.5, 13, 6.5, 14, 3.2), rgb(0xFFE4E6))
                for row in 0..<3 {
                    for col in 0..<4 {
                        let isToday = (row == 1 && col == 2)
                        fill(rr(25 + CGFloat(col) * 13, 47 + CGFloat(row) * 11, 8.5, 6.5, 2),
                             isToday ? rgb(0xE11D48) : rgb(0xE2E8F0))
                    }
                }
            } else {
                fill(rr(28, 48, 44, 22, 4), rgb(0xE11D48))
            }
        }

    case "NOT42":
        // Warm ruled notepad sheet with amber header and bookmark ribbon.
        rotated(-5, 50, 50) {
            let pad = rr(20, 14, 60, 72, 7)
            lifted(pad, white)
            clipped(pad) {
                fill(rr(20, 14, 60, 15, 0), rgb(0xFEF3C7))
            }
            if !small {
                fill(path("M63 14 L73 14 L73 36 L68 31 L63 36 Z"), rgb(0xF59E0B))
                for (y, w) in [(39.0, 40.0), (49, 36), (59, 42), (69, 28)] {
                    fill(rr(29, CGFloat(y), CGFloat(w), 3.6, 1.8), rgb(0xE5E7EB))
                }
                fill(rr(29, 38, 6, 6, 1.8), rgb(0xF59E0B))
            } else {
                fill(rr(29, 38, 42, 6, 3), rgb(0xD97706))
                fill(rr(29, 52, 32, 6, 3), rgb(0xD97706).withAlphaComponent(0.6))
            }
        }

    default: // IMG42
        // A photograph on top of another, with a sparkle for editing.
        if !small { rotated(9, 54, 45) { fill(rr(26, 20, 56, 50, 5), white.withAlphaComponent(0.45)) } }
        rotated(-6, 48, 52) {
            lifted(rr(18, 26, 60, 54, 5), white)
            let inner = small ? rr(18, 26, 60, 54, 5) : rr(23, 31, 50, 38, 2.5)
            clipped(inner) {
                if !small { NSGradient(starting: rgb(0xC9B0FF), ending: rgb(0xF4ECFF))!.draw(in: NSRect(x: 23, y: 31, width: 50, height: 38), angle: 90) }
                fill(circle(61, 40, small ? 7 : 5), rgb(0xFFC23C))
                let bottom: CGFloat = small ? 80 : 69
                fill(path("M23 \(bottom) L38 49 L48 60 L56 52 L73 \(bottom) Z"), rgb(0x7B3FE4))
                if !small { fill(path("M23 69 L38 49 L44 56 L33 69 Z"), rgb(0x5A23C2)) }
            }
        }
        if !small { fill(star(80, 23, outer: 9, inner: 2.4, points: 4), white) }
    }
}

func drawSuite(small: Bool) {
    // On forest the object is white paper; on ivory it turns forest so it keeps its contrast.
    let paper = suiteIvory ? rgb(0x1F5E4B) : NSColor.white
    let line = suiteIvory ? rgb(0x4C9079) : rgb(0xDCE8E3)
    let accents = suiteAccents.map { rgb($0) }
    let white = NSColor.white
    switch suiteVariant {
    case "SHELF42", "BOLD42", "LEAN42", "LEAN2", "PLANK42", "LIE42", "CUBBY42", "FREE42":
        drawShelf42(small: small, paper: paper)

    case "SHELF":
        // Seven lever-arch files on a shelf, spines out: label and finger hole on each.
        let w: CGFloat = 8.4, gap: CGFloat = 0.8, bottom: CGFloat = 76
        let tops: [CGFloat] = [24, 20, 23, 18, 22, 19, 25]
        var x = 50 - (7 * w + 6 * gap) / 2
        for (i, c) in accents.enumerated() {
            lifted(rr(x, tops[i], w, bottom - tops[i], 1.6), c, alpha: 0.2)
            if !small {
                fill(rr(x + 1.6, tops[i] + 6, w - 3.2, 13, 1), white)
                fill(rr(x + 2.6, tops[i] + 9, w - 5.2, 1.4, 0.7), c.withAlphaComponent(0.55))
                fill(circle(x + w / 2, 66, 2.1), NSColor.black.withAlphaComponent(0.22))
                stroke(circle(x + w / 2, 66, 2.1), white.withAlphaComponent(0.85), 0.9)
            }
            x += w + gap
        }
        lifted(rr(12, bottom, 76, 7, 2.5), paper)

    case "DRAWER":
        // A card-index drawer: seven coloured cards standing in depth above the drawer front.
        let step: CGFloat = small ? 5 : 4.6
        for (i, c) in accents.enumerated() {
            let top = 18 + CGFloat(i) * step
            if !small {
                let tabX: CGFloat = [22, 43, 64][i % 3]
                fill(rr(tabX, top - 4.4, 14, 8, 2), c)
            }
            withShadow(NSColor.black.withAlphaComponent(0.16), blur: 10, dy: -4) { fill(rr(20, top, 60, 40, 1.5), c) }
        }
        lifted(rr(14, 52, 72, 34, 5), paper)
        if !small { stroke(rr(41, 58, 18, 7, 1), line, 1.2) }
        fill(rr(40, small ? 66 : 70, 20, small ? 7 : 5, small ? 3.5 : 2.5), line)

    case "STACK":
        // Seven coloured sheets stepped behind a top sheet: their edges form a staircase.
        let step: CGFloat = small ? 3.2 : 2.6, w: CGFloat = 46, h: CGFloat = 56
        let x0: CGFloat = small ? 16 : 18, y0: CGFloat = small ? 34 : 32
        rotated(-5, 50, 50) {
            for (i, c) in accents.enumerated().reversed() {
                let k = CGFloat(i + 1)
                withShadow(NSColor.black.withAlphaComponent(0.14), blur: 10, dy: -4) {
                    fill(rr(x0 + k * step, y0 - k * step, w, h, 1.2), c)
                }
            }
            lifted(rr(x0, y0, w, h, 1.2), paper)
            if !small {
                fill(rr(x0 + 6, y0 + 8, 18, 4, 2), accents[5].withAlphaComponent(suiteIvory ? 0.9 : 0.75))
                for (j, lw) in [30.0, 26, 32, 22].enumerated() { fill(rr(x0 + 6, y0 + 18 + CGFloat(j) * 7, CGFloat(lw), 3, 1.5), line) }
            }
        }

    default: // TABS
        // A white sheet with seven tall divider tabs rising above it in a staircase (r6-D).
        let tops: [CGFloat] = [30, 26.5, 23, 19.5, 16, 12.5, 9]
        let w: CGFloat = small ? 7.8 : 7, gap: CGFloat = small ? 0.5 : 1.3
        rotated(-5, 50, 50) {
            var x = 50 - (7 * w + 6 * gap) / 2
            for (i, c) in accents.enumerated() {
                lifted(rr(x, tops[i], w, 50 - tops[i], 2), c, alpha: 0.18)
                x += w + gap
            }
            lifted(rr(18, 38, 64, 48, 3), paper)
            if !small {
                fill(rr(25, 47, 26, 4, 2), accents[5].withAlphaComponent(suiteIvory ? 0.9 : 0.75))
                for (j, lw) in [44.0, 38, 42, 30].enumerated() { fill(rr(25, 56 + CGFloat(j) * 7, CGFloat(lw), 3, 1.5), line) }
            }
        }
    }
}

/// Lever-arch files grouped four and two — a quiet nod to "42" — in several stagings (round 7, B42 series).
/// Six app colours in spectral order; LBL's coral is left out as it reads as PPT's orange beside it.
func drawShelf42(small: Bool, paper: NSColor) {
    let white = NSColor.white
    let colours = [0xE8394B, 0xF2812B, 0x21A862, 0x19A9BD, 0x2F74E8, 0x8A4CF2].map { rgb($0) }
    let bold = suiteVariant != "SHELF42"
    let shelfTop = suiteIvory ? rgb(0x3B8A70) : rgb(0xF2F5F3)

    func shades(_ c: NSColor) -> (NSColor, NSColor) {
        (c.blended(withFraction: 0.22, of: .white)!, c.blended(withFraction: 0.22, of: .black)!)
    }
    /// An upright file, spine out.
    func upright(_ x: CGFloat, _ top: CGFloat, _ w: CGFloat, _ bottom: CGFloat, _ c: NSColor) {
        let spine = rr(x, top, w, bottom - top, 1.4)
        let (light, dark) = shades(c)
        lifted(spine, c, alpha: 0.22)
        guard !small else { return }
        clipped(spine) {
            NSGradient(colors: [light, c, c, dark], atLocations: [0, 0.3, 0.7, 1], colorSpace: .sRGB)!
                .draw(in: NSRect(x: x, y: top, width: w, height: bottom - top), angle: 0)
            fill(NSBezierPath(rect: NSRect(x: x, y: top, width: w, height: 1.5)), dark)
            fill(NSBezierPath(rect: NSRect(x: x, y: bottom - 1.5, width: w, height: 1.5)), dark)
        }
        if bold {
            fill(rr(x + 1.7, top + 6, w - 3.4, 15, 1.6), white)
            fill(rr(x + 3.1, top + 9, w - 6.2, 3, 1.5), c)
            fill(rr(x + 3.1, top + 14.5, w - 6.2, 1.6, 0.8), rgb(0xD5DBD6))
            let hole = bottom - 11
            fill(circle(x + w / 2, hole, 3), dark.blended(withFraction: 0.45, of: .black)!)
            stroke(circle(x + w / 2, hole, 3), rgb(0xF4F6F5), 1.4)
        } else {
            let label = rr(x + 1.8, top + 5.5, w - 3.6, 17, 1)
            fill(label, white)
            stroke(label, dark.withAlphaComponent(0.35), 0.5)
            fill(rr(x + 3, top + 8.5, w - 6, 2.4, 1.2), c)
            fill(rr(x + 3, top + 13, w - 6, 1.4, 0.7), rgb(0xD5DBD6))
            fill(rr(x + 3, top + 16, w - 7.4, 1.4, 0.7), rgb(0xD5DBD6))
            fill(circle(x + w / 2, bottom - 10, 2.6), dark.blended(withFraction: 0.45, of: .black)!)
            stroke(circle(x + w / 2, bottom - 10, 2.6), rgb(0xEEF1EF), 1.1)
        }
    }
    /// A file lying on its side, spine out, ring hole to the right.
    func lying(_ x: CGFloat, _ y: CGFloat, _ len: CGFloat, _ h: CGFloat, _ c: NSColor) {
        let spine = rr(x, y, len, h, 1.4)
        let (light, dark) = shades(c)
        lifted(spine, c, alpha: 0.22)
        guard !small else { return }
        clipped(spine) {
            NSGradient(colors: [light, c, c, dark], atLocations: [0, 0.3, 0.7, 1], colorSpace: .sRGB)!
                .draw(in: NSRect(x: x, y: y, width: len, height: h), angle: -90)
            fill(NSBezierPath(rect: NSRect(x: x, y: y, width: 1.5, height: h)), dark)
            fill(NSBezierPath(rect: NSRect(x: x + len - 1.5, y: y, width: 1.5, height: h)), dark)
        }
        fill(rr(x + 4.5, y + 1.8, 13, h - 3.6, 1.6), white)
        fill(rr(x + 6.5, y + h / 2 - 1.5, 7, 3, 1.5), c)
        fill(circle(x + len - 6, y + h / 2, 2.6), dark.blended(withFraction: 0.45, of: .black)!)
        stroke(circle(x + len - 6, y + h / 2, 2.6), rgb(0xF4F6F5), 1.3)
    }
    func shelf(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat) {
        lifted(rr(x, y, w, 9, small ? 2 : 1.8), paper)
        if !small { fill(rr(x, y, w, 2.6, 1.2), shelfTop) }
    }
    /// Lays out four + two upright files from `x0`; returns nothing, draws in order.
    func row(_ x0: CGFloat, _ w: CGFloat, _ gap: CGFloat, _ groupGap: CGFloat, _ bottom: CGFloat, _ tops: [CGFloat]) {
        var x = x0
        for (i, c) in colours.enumerated() {
            if i == 4 { x += groupGap - gap }
            upright(x, tops[i], w, bottom, c)
            x += w + gap
        }
    }

    switch suiteVariant {
    case "BOLD42":
        // Fewer, larger details: a plain label with one colour bar and a big ring.
        let w: CGFloat = small ? 11 : 10.5, gap: CGFloat = small ? 0.8 : 1, gg: CGFloat = small ? 10 : 9
        row(50 - (6 * w + 4 * gap + gg) / 2, w, gap, gg, 74, [19, 15.5, 18, 16.5, 15, 18])
        shelf(9, 74, 82)

    case "LEAN42":
        // Four upright; of the two, one stands and one leans on it.
        let w: CGFloat = small ? 10.5 : 9.8, gap: CGFloat = 0.9, bottom: CGFloat = 74, gg: CGFloat = small ? 8 : 6.5
        let tops: [CGFloat] = [21, 18, 20.5, 19, 18]
        let lean: CGFloat = 12, h6: CGFloat = 54
        let h5 = bottom - tops[4]
        let reach = h5 * tan(lean * .pi / 180)
        let total = 5 * w + 3 * gap + gg + reach + w * cos(lean * .pi / 180) + 2
        var x = 50 - total / 2
        for i in 0..<5 {
            if i == 4 { x += gg - gap }
            upright(x, tops[i], w, bottom, colours[i])
            x += w + gap
        }
        let x6 = x - gap + reach
        rotated(-lean, x6, bottom) { upright(x6, bottom - h6, w, bottom, colours[5]) }
        shelf(9, bottom, 82)

    case "PLANK42":
        // Six upright files, four and two, on a shelf board that runs off both edges of the icon.
        let bottom: CGFloat = 73, board: CGFloat = small ? 10.5 : 9.5
        // Soft shadow the board casts on the wall below it.
        withShadow(NSColor.black.withAlphaComponent(0.3), blur: 26, dy: -12) {
            fill(NSBezierPath(rect: NSRect(x: -40, y: bottom, width: 180, height: board)), rgb(0xCDB68D))
        }
        NSGradient(starting: rgb(0xDCC9A4), ending: rgb(0xC4AB80))!
            .draw(in: NSRect(x: -40, y: bottom, width: 180, height: board), angle: -90)
        fill(NSBezierPath(rect: NSRect(x: -40, y: bottom, width: 180, height: small ? 2.8 : 2.6)), rgb(0xE6D6B6))
        if !small { fill(NSBezierPath(rect: NSRect(x: -40, y: bottom + board - 0.8, width: 180, height: 0.8)), rgb(0xB0956A)) }
        let w: CGFloat = small ? 11 : 10.5, gap: CGFloat = small ? 0.8 : 1, gg: CGFloat = small ? 10 : 9
        row(50 - (6 * w + 4 * gap + gg) / 2, w, gap, gg, bottom + 1.3, [18, 14.5, 17, 15.5, 14, 17])

    case "LEAN2":
        // Four files stand; the last two lean into the gap, one on the other. The surface runs
        // edge to edge: OFF42-LEAN2-IVORY-<TABLE|DESK|PLANK|MOSS>.
        let surface = suiteParts.count > 3 ? suiteParts[3] : "TABLE"
        let w: CGFloat = small ? 10.8 : 10, gap: CGFloat = small ? 0.8 : 1, bottom: CGFloat = 76
        let tops: [CGFloat] = [21, 17.5, 20, 18.5]
        let lean: CGFloat = 14, rad = lean * .pi / 180
        let h5: CGFloat = 57, h6: CGFloat = 56
        let reach = h5 * sin(rad)
        let step = (w + 0.4) / cos(rad)
        let total = 4 * w + 3 * gap + gap + reach + step + w * cos(rad)
        let x0 = 50 - total / 2

        // The surface first, so the files' shadows fall on it. Clipped to the body by drawIcon.
        let full = NSRect(x: -5, y: bottom, width: 110, height: 40)
        func band(_ top: Int, _ low: Int, edge: Int) {
            NSGradient(starting: rgb(top), ending: rgb(low))!.draw(in: full, angle: -90)
            fill(NSBezierPath(rect: NSRect(x: -5, y: bottom, width: 110, height: small ? 1.5 : 0.9)), rgb(edge))
        }
        switch surface {
        case "DESK": band(0xD2BE98, 0xB89F76, edge: 0xE6D8BC)
        case "MOSS": band(0x8DAA97, 0x6D8F7B, edge: 0xA9C2B1)
        case "PLANK":
            // A shelf board running off both edges, background visible below it.
            NSGradient(starting: rgb(0xD9C6A0), ending: rgb(0xC7AF85))!.draw(in: NSRect(x: -5, y: bottom, width: 110, height: 9), angle: -90)
            fill(NSBezierPath(rect: NSRect(x: -5, y: bottom, width: 110, height: small ? 2.2 : 2)), rgb(0xEADFC8))
            withShadow(NSColor.black.withAlphaComponent(0.18), blur: 18, dy: -8) {
                fill(NSBezierPath(rect: NSRect(x: -5, y: bottom + 8, width: 110, height: 1)), rgb(0xB99F73))
            }
        default: band(0xE4D6B8, 0xD3C19C, edge: 0xF1E8D4) // TABLE
        }

        var x = x0
        for i in 0..<4 { upright(x, tops[i], w, bottom, colours[i]); x += w + gap }
        let x5 = x - gap + h5 * sin(rad) - 0.2
        rotated(-lean, x5, bottom) { upright(x5, bottom - h5, w, bottom, colours[4]) }
        let x6 = x5 + step
        rotated(-lean, x6, bottom) { upright(x6, bottom - h6, w, bottom, colours[5]) }

    case "LIE42":
        // Four files stand, two lie stacked beside them.
        let w: CGFloat = small ? 11 : 10.5, gap: CGFloat = small ? 0.8 : 1, bottom: CGFloat = 74
        let len: CGFloat = small ? 29 : 28, h: CGFloat = small ? 11 : 10.5, gg: CGFloat = small ? 6 : 5
        let total = 4 * w + 3 * gap + gg + len + 1.5
        var x = 50 - total / 2
        for i in 0..<4 { upright(x, [19, 15.5, 18, 16.5][i], w, bottom, colours[i]); x += w + gap }
        x += gg - gap
        lying(x, bottom - h, len, h, colours[4])
        lying(x + 1.5, bottom - 2 * h - 0.8, len, h, colours[5])
        shelf(9, bottom, 82)

    case "CUBBY42":
        // An open bookcase with a divider: four files in the wide cell, two in the narrow one.
        let frame = rr(10, 16, 80, 70, 4.5)
        let frameTop = suiteIvory ? rgb(0x2F7A61) : white, frameBottom = suiteIvory ? rgb(0x1C5644) : rgb(0xE4ECE8)
        withShadow(NSColor.black.withAlphaComponent(0.26), blur: 26, dy: -10) { fill(frame, frameBottom) }
        clipped(frame) { NSGradient(starting: frameTop, ending: frameBottom)!.draw(in: NSRect(x: 10, y: 16, width: 80, height: 70), angle: -90) }
        let back = suiteIvory ? rgb(0xE8DCC2) : rgb(0x2C7A60)
        let cells = [rr(14, 20, 45.5, 61, 1.5), rr(63.5, 20, 22.5, 61, 1.5)]
        for cell in cells {
            fill(cell, back)
            if !small {
                clipped(cell) {
                    NSGradient(starting: NSColor.black.withAlphaComponent(0.22), ending: NSColor.black.withAlphaComponent(0))!
                        .draw(in: NSRect(x: 0, y: 20, width: 100, height: 6), angle: -90)
                }
            }
        }
        let w: CGFloat = 10.2, gap: CGFloat = 0.9
        var x: CGFloat = 15.3
        for i in 0..<4 { upright(x, [28, 25, 27.5, 26][i], w, 81, colours[i]); x += w + gap }
        x = 64.4
        for i in 4..<6 { upright(x, [25.5, 28][i - 4], w, 81, colours[i]); x += w + gap }

    case "FREE42":
        // No shelf: six large files standing on their own soft shadow.
        let w: CGFloat = small ? 11.5 : 11, gap: CGFloat = small ? 0.8 : 1, gg: CGFloat = small ? 10 : 9
        let bottom: CGFloat = 80
        if !small {
            withShadow(NSColor.black.withAlphaComponent(0.25), blur: 30, dy: 0) {
                fill(NSBezierPath(ovalIn: NSRect(x: 14, y: bottom - 2, width: 72, height: 4)), NSColor.black.withAlphaComponent(0.12))
            }
        }
        row(50 - (6 * w + 4 * gap + gg) / 2, w, gap, gg, bottom, [22, 18, 21, 19.5, 17.5, 21])

    default: // SHELF42, the first draft
        let w: CGFloat = small ? 10.5 : 10, gap: CGFloat = small ? 0.8 : 1, gg: CGFloat = small ? 9.5 : 8.5
        row(50 - (6 * w + 4 * gap + gg) / 2, w, gap, gg, 74, [22, 19, 21.5, 20, 18.5, 21])
        shelf(10, 74, 80)
    }
}

func render(_ px: Int) -> NSBitmapImageRep {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px, bitsPerSample: 8,
                               samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                               colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    let ctx = NSGraphicsContext(bitmapImageRep: rep)!
    NSGraphicsContext.current = ctx
    ctx.imageInterpolation = .high
    let t = NSAffineTransform()
    t.scale(by: CGFloat(px) / 1024)
    deviceScale = CGFloat(px) / 1024
    t.concat()
    drawIcon(small: px <= 32)
    NSGraphicsContext.restoreGraphicsState()
    return rep
}

if bleedMode || layerMode {
    let px = layerMode ? 432 : (args.count > 3 ? Int(args[3])! : 1024)
    try render(px).representation(using: .png, properties: [:])!.write(to: outDir)
    exit(0)
}

if pngMode {
    try FileManager.default.createDirectory(at: outDir, withIntermediateDirectories: true)
    for px in [16, 32, 48, 64, 128, 256, 512] + (isSuite ? [1024] : []) {
        let name = "\(app.lowercased())-\(px).png"
        try render(px).representation(using: .png, properties: [:])!.write(to: outDir.appendingPathComponent(name))
    }
    exit(0)
}

let iconset = outDir.appendingPathComponent("AppIcon.iconset")
try? FileManager.default.removeItem(at: iconset)
try FileManager.default.createDirectory(at: iconset, withIntermediateDirectories: true)
for base in [16, 32, 128, 256, 512] {
    try render(base).representation(using: .png, properties: [:])!.write(to: iconset.appendingPathComponent("icon_\(base)x\(base).png"))
    try render(base * 2).representation(using: .png, properties: [:])!.write(to: iconset.appendingPathComponent("icon_\(base)x\(base)@2x.png"))
}
