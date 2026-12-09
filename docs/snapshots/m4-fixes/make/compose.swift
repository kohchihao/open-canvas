// Side-by-side before/after sheets. Usage: swift compose.swift spec.json
// spec: [{"out": path, "title": s, "caption": s, "rows": [{"label": s, "before": path|"text:...", "after": same}]}]
import AppKit

struct Row: Decodable { let label: String?; let before: String; let after: String }
struct Sheet: Decodable { let out: String; let title: String; let caption: String; let rows: [Row] }

let sheets = try JSONDecoder().decode([Sheet].self, from: Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1])))

let W: CGFloat = 1400, pad: CGFloat = 40, gap: CGFloat = 32
let colW = (W - 2 * pad - gap) / 2
let inner: CGFloat = 24
let red = NSColor(srgbRed: 0.79, green: 0.16, blue: 0.16, alpha: 1)
let green = NSColor(srgbRed: 0.17, green: 0.54, blue: 0.24, alpha: 1)
let grey = NSColor(white: 0.38, alpha: 1)

func attr(_ s: String, _ font: NSFont, _ color: NSColor = .black) -> NSAttributedString {
    let p = NSMutableParagraphStyle(); p.lineSpacing = 3
    return NSAttributedString(string: s, attributes: [.font: font, .foregroundColor: color, .paragraphStyle: p])
}
func height(_ a: NSAttributedString, _ w: CGFloat) -> CGFloat {
    ceil(a.boundingRect(with: NSSize(width: w, height: 10000), options: [.usesLineFragmentOrigin]).height)
}
enum Content { case image(NSImage), text(NSAttributedString) }
func load(_ s: String) -> Content {
    if s.hasPrefix("text:") { return .text(attr(String(s.dropFirst(5)), .monospacedSystemFont(ofSize: 15, weight: .regular))) }
    let rep = NSBitmapImageRep(data: try! Data(contentsOf: URL(fileURLWithPath: s)))!
    let img = NSImage(size: NSSize(width: rep.pixelsWide / 2, height: rep.pixelsHigh / 2)); img.addRepresentation(rep)
    return .image(img)
}

for sheet in sheets {
    let titleA = attr(sheet.title, .systemFont(ofSize: 28, weight: .semibold))
    let capA = attr(sheet.caption, .systemFont(ofSize: 17), grey)
    let textW = W - 2 * pad
    var rows: [(String?, Content, Content, CGFloat, CGFloat)] = []  // label, before, after, scale, panel height
    for r in sheet.rows {
        let b = load(r.before), a = load(r.after)
        var scale: CGFloat = 1
        var hgt: CGFloat = 0
        let avail = colW - 2 * inner
        let imgs = [b, a].compactMap { if case .image(let i) = $0 { return i } else { return nil } }
        if !imgs.isEmpty {
            scale = min(1.4, imgs.map { avail / $0.size.width }.min()!, imgs.map { 420 / $0.size.height }.min()!)
        }
        for c in [b, a] {
            switch c {
            case .image(let i): hgt = max(hgt, i.size.height * scale)
            case .text(let t): hgt = max(hgt, height(t, avail))
            }
        }
        rows.append((r.label, b, a, scale, hgt + 2 * inner))
    }
    let header: CGFloat = 30
    var H = pad + height(titleA, textW) + 10 + height(capA, textW) + 28 + header
    for r in rows { H += (r.0 == nil ? 0 : 30) + r.4 + 20 }
    H += pad - 20

    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(W * 2), pixelsHigh: Int(H * 2), bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    rep.size = NSSize(width: W, height: H)
    NSGraphicsContext.saveGraphicsState()
    let ctx = NSGraphicsContext(bitmapImageRep: rep)!
    NSGraphicsContext.current = ctx
    // Flip so y grows down.
    let flip = NSAffineTransform(); flip.translateX(by: 0, yBy: H); flip.scaleX(by: 1, yBy: -1); flip.concat()
    NSColor.white.setFill(); NSRect(x: 0, y: 0, width: W, height: H).fill()
    func draw(_ a: NSAttributedString, _ x: CGFloat, _ y: CGFloat, _ w: CGFloat) {
        NSGraphicsContext.saveGraphicsState()
        let t = NSAffineTransform(); t.translateX(by: x, yBy: y + height(a, w)); t.scaleX(by: 1, yBy: -1); t.concat()
        a.draw(with: NSRect(x: 0, y: 0, width: w, height: height(a, w)), options: [.usesLineFragmentOrigin])
        NSGraphicsContext.restoreGraphicsState()
    }
    var y = pad
    draw(titleA, pad, y, textW); y += height(titleA, textW) + 10
    draw(capA, pad, y, textW); y += height(capA, textW) + 28
    draw(attr("BEFORE  ·  c9103ce", .systemFont(ofSize: 15, weight: .bold), red), pad, y, colW)
    draw(attr("AFTER  ·  e57061c", .systemFont(ofSize: 15, weight: .bold), green), pad + colW + gap, y, colW)
    y += header
    for (label, b, a, scale, ph) in rows {
        if let label { draw(attr(label, .systemFont(ofSize: 15, weight: .medium), grey), pad, y, textW); y += 30 }
        for (i, c) in [b, a].enumerated() {
            let x = pad + CGFloat(i) * (colW + gap)
            let box = NSRect(x: x, y: y, width: colW, height: ph)
            let path = NSBezierPath(roundedRect: box, xRadius: 12, yRadius: 12)
            NSColor(white: 0.975, alpha: 1).setFill(); path.fill()
            (i == 0 ? red : green).withAlphaComponent(0.55).setStroke(); path.lineWidth = 2; path.stroke()
            switch c {
            case .image(let img):
                let w = img.size.width * scale, h = img.size.height * scale
                let r = NSRect(x: x + (colW - w) / 2, y: y + (ph - h) / 2, width: w, height: h)
                NSGraphicsContext.saveGraphicsState()
                let t = NSAffineTransform(); t.translateX(by: 0, yBy: r.minY * 2 + r.height); t.scaleX(by: 1, yBy: -1); t.concat()
                img.draw(in: r)
                NSGraphicsContext.restoreGraphicsState()
            case .text(let t):
                draw(t, x + inner, y + inner, colW - 2 * inner)
            }
        }
        y += ph + 20
    }
    NSGraphicsContext.restoreGraphicsState()
    try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: sheet.out))
    print(sheet.out)
}
