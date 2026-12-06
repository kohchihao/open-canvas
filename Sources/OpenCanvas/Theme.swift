import SwiftUI

/// Colours of the canvas editor, from the "Canvas editor" mockup (light and dark). Chrome uses
/// these exact values rather than system colours so the window matches the design.
struct Palette {
    let text: Color
    let secondary: Color
    let hairline: Color
    /// Tool and zoom capsules.
    let capsule: Color
    /// Inspector (and, in M2, sidebar) panel.
    let panel: Color
    /// Segmented-control track.
    let field: Color
    /// Selected segment.
    let segment: Color
    /// Gap ring between a selected swatch and its accent ring (the panel's colour).
    let ring: Color
    let accentText: Color

    static func of(_ scheme: ColorScheme) -> Palette {
        scheme == .dark
            ? Palette(
                text: Color(hex: "#f2f2f4"), secondary: Color(hex: "#a4a4ab"), hairline: .white.opacity(0.1),
                capsule: Color(red: 58 / 255, green: 58 / 255, blue: 64 / 255).opacity(0.82),
                panel: Color(red: 44 / 255, green: 45 / 255, blue: 54 / 255).opacity(0.78),
                field: .white.opacity(0.08), segment: Color(hex: "#5a5a62"), ring: Color(hex: "#2c2d36"),
                accentText: Color(hex: "#a9b0ff"))
            : Palette(
                text: Color(hex: "#1f1f21"), secondary: Color(hex: "#626268"), hairline: .black.opacity(0.08),
                capsule: .white.opacity(0.8),
                panel: Color(red: 250 / 255, green: 250 / 255, blue: 252 / 255).opacity(0.8),
                field: .black.opacity(0.05), segment: .white, ring: .white,
                accentText: Color(hex: "#3f48b8"))
    }
}

/// Type sizes on the macOS scale: body 13/16, labels 11/14, titles 15/20 bold.
enum Fonts {
    static let body = Font.system(size: 13)
    static let bodyBold = Font.system(size: 13, weight: .bold)
    static let label = Font.system(size: 11)
    static let title = Font.system(size: 15, weight: .bold)
}

/// A floating control or panel over the canvas: blurred, tinted, a hairline ring and a soft
/// shadow, as in the mockup (capsules: blur 20, shadow 0 2 8 / 8 %; panels: blur 24, 0 4 16 / 10 %).
struct Floating<S: InsettableShape>: ViewModifier {
    let shape: S
    let tint: Color
    let hairline: Color
    var panel = false

    func body(content: Content) -> some View {
        content
            .background {
                shape.fill(.ultraThinMaterial)
                shape.fill(tint)
            }
            .overlay { shape.strokeBorder(hairline, lineWidth: 1) }
            .shadow(color: .black.opacity(panel ? 0.1 : 0.08), radius: panel ? 8 : 4, y: panel ? 4 : 2)
    }
}

extension View {
    func floating(_ shape: some InsettableShape, _ p: Palette, panel: Bool = false) -> some View {
        modifier(Floating(shape: shape, tint: panel ? p.panel : p.capsule, hairline: p.hairline, panel: panel))
    }
}

/// A 24×24 stroke icon from the mockup's SVG path data, drawn at 16 pt with a 1.8 line.
struct PathIcon: View {
    let d: String
    var size: CGFloat = 16

    var body: some View {
        Canvas { ctx, sz in
            let s = sz.width / 24
            let path = SVGPath.parse(d).applying(CGAffineTransform(scaleX: s, y: s))
            ctx.stroke(path, with: .foreground, style: StrokeStyle(lineWidth: 1.8 * s, lineCap: .round, lineJoin: .round))
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

/// Just enough SVG path syntax for the icons: M L H V C S Z, absolute and relative,
/// with implicit repeats, plus `E cx cy rx ry` for an ellipse.
enum SVGPath {
    static func parse(_ d: String) -> Path {
        var path = Path()
        var tokens: [String] = []
        var num = ""
        func flush() { if !num.isEmpty { tokens.append(num); num = "" } }
        for ch in d {
            if ch.isLetter {
                flush(); tokens.append(String(ch))
            } else if ch == "-" {
                if !num.isEmpty && num.last != "e" { flush() }
                num.append(ch)
            } else if ch == "," || ch == " " {
                flush()
            } else if ch == "." && num.contains(".") {
                flush(); num = "."
            } else {
                num.append(ch)
            }
        }
        flush()
        var i = 0
        var cmd = "M"
        var cur = CGPoint.zero
        var start = CGPoint.zero
        var lastCtrl: CGPoint?
        func n() -> CGFloat { defer { i += 1 }; return CGFloat(Double(tokens[i]) ?? 0) }
        while i < tokens.count {
            if let c = tokens[i].first, c.isLetter { cmd = tokens[i]; i += 1 }
            let rel = cmd == cmd.lowercased() && cmd != "E"
            let o = rel ? cur : .zero
            switch cmd.uppercased() {
            case "M":
                cur = CGPoint(x: o.x + n(), y: o.y + n()); start = cur; path.move(to: cur)
                cmd = rel ? "l" : "L"; lastCtrl = nil
            case "L":
                cur = CGPoint(x: o.x + n(), y: o.y + n()); path.addLine(to: cur); lastCtrl = nil
            case "H":
                cur = CGPoint(x: (rel ? cur.x : 0) + n(), y: cur.y); path.addLine(to: cur); lastCtrl = nil
            case "V":
                cur = CGPoint(x: cur.x, y: (rel ? cur.y : 0) + n()); path.addLine(to: cur); lastCtrl = nil
            case "C":
                let c1 = CGPoint(x: o.x + n(), y: o.y + n()), c2 = CGPoint(x: o.x + n(), y: o.y + n())
                cur = CGPoint(x: o.x + n(), y: o.y + n()); path.addCurve(to: cur, control1: c1, control2: c2); lastCtrl = c2
            case "S":
                let c1 = lastCtrl.map { CGPoint(x: 2 * cur.x - $0.x, y: 2 * cur.y - $0.y) } ?? cur
                let c2 = CGPoint(x: o.x + n(), y: o.y + n())
                cur = CGPoint(x: o.x + n(), y: o.y + n()); path.addCurve(to: cur, control1: c1, control2: c2); lastCtrl = c2
            case "Z":
                path.closeSubpath(); cur = start; lastCtrl = nil
            case "E":
                let cx = n(), cy = n(), rx = n(), ry = n()
                path.addEllipse(in: CGRect(x: cx - rx, y: cy - ry, width: 2 * rx, height: 2 * ry))
            default:
                i += 1
            }
        }
        return path
    }
}
