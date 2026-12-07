import OpenCanvasCore
import SwiftUI

/// One slot of the tool capsule, in the mockup's order: a working tool, or one that is shown
/// but not built yet (Sticky Note N, Image I).
enum ToolSlot: Hashable {
    case tool(Tool)
    case soon(name: String, key: Character, icon: String)
    /// Image (I): opens a file panel rather than staying on as a tool.
    case image

    static let all: [ToolSlot] = [
        .tool(.select), .tool(.rectangle), .tool(.ellipse), .tool(.diamond), .tool(.arrow), .tool(.line),
        .tool(.pen), .tool(.text),
        .tool(.sticky),
        .image,
        .tool(.eraser),
    ]

    var name: String {
        switch self {
        case .tool(let t): t.name
        case .soon(let name, _, _): name
        case .image: "Image"
        }
    }

    var icon: String {
        switch self {
        case .tool(let t): t.icon
        case .soon(_, _, let icon): icon
        case .image: "M3 5h18v14H3zM21 16l-5-5-8 8"
        }
    }

    var help: String {
        switch self {
        case .tool(let t): t.help
        case .soon: "Coming soon"
        case .image: "Add a picture (I)"
        }
    }
}

extension Tool {
    /// Tools menu order (the capsule's, without the ones not built yet).
    static let menuGroups: [[Tool]] = [
        [.select],
        [.rectangle, .ellipse, .diamond, .arrow, .line, .pen, .text, .sticky, .frame],
        [.eraser],
    ]

    var name: String {
        switch self {
        case .select: "Select"
        case .rectangle: "Rectangle"
        case .ellipse: "Ellipse"
        case .diamond: "Diamond"
        case .arrow: "Arrow"
        case .line: "Line"
        case .pen: "Pen"
        case .text: "Text"
        case .sticky: "Sticky Note"
        case .frame: "Frame"
        case .eraser: "Eraser"
        }
    }

    /// Icon path data (24×24) from the mockup; `E` draws an ellipse.
    var icon: String {
        switch self {
        case .select: "M5 3l14 8-6 1.5L10 19z"
        case .rectangle: "M4 6h16v12H4z"
        case .ellipse: "E12 12 8.5 6.5"
        case .diamond: "M12 3l9 9-9 9-9-9z"
        case .arrow: "M5 19L19 5M10 5h9v9"
        case .line: "M5 19L19 5"
        case .pen: "M4 20c3-1 4-6 7-6s2 4 5 4 3-3 4-5M14 4l4 4"
        case .text: "M5 6V4h14v2M12 4v16M9 20h6"
        case .sticky: "M4 4h16v10l-6 6H4zM14 20v-6h6"
        case .frame: "M7 3v18M17 3v18M3 7h18M3 17h18"
        case .eraser: "M8 20h12M5 14l8-8 6 6-8 8H8z"
        }
    }

    var key: Character {
        switch self {
        case .select: "v"
        case .rectangle: "r"
        case .ellipse: "o"
        case .diamond: "d"
        case .arrow: "a"
        case .line: "l"
        case .pen: "p"
        case .text: "t"
        case .sticky: "n"
        case .frame: "f"
        case .eraser: "e"
        }
    }

    /// Tooltip, ending with the key.
    var help: String {
        let k = String(key).uppercased()
        return switch self {
        case .select: "Select and move shapes (\(k))"
        case .text: "Add text (\(k))"
        case .sticky: "Add a sticky note (\(k))"
        case .frame: "Draw a frame that holds the shapes inside it (\(k))"
        case .eraser: "Erase shapes by dragging over them (\(k))"
        default: "Draw with the \(name.lowercased()) tool (\(k))"
        }
    }
}

/// Colours offered in the inspector, stored as picked in the light theme. The accent swatch is
/// the Space's colour and is added by the inspector.
enum Swatches {
    static let ink = "#1f1f21"
    static let strokes: [(String, String)] = [("#c2600f", "Orange"), ("#2f8a5f", "Green"), ("#b0417a", "Pink")]
    static let fills: [(String, String)] = [
        ("#e9ebfb", "Tint"), ("#f6e2a4", "Sand"), ("#d4ecdd", "Mint"), ("#f4d8e6", "Rose"),
    ]
}

extension Color {
    /// `#rrggbb` → Color.
    init(hex: String) {
        var v: UInt64 = 0
        Scanner(string: hex.trimmingCharacters(in: CharacterSet(charactersIn: "#"))).scanHexInt64(&v)
        self.init(
            .sRGB, red: Double((v >> 16) & 0xff) / 255, green: Double((v >> 8) & 0xff) / 255,
            blue: Double(v & 0xff) / 255)
    }
}

extension NSColor {
    /// sRGB `#rrggbb`.
    var hex: String {
        let c = usingColorSpace(.sRGB) ?? self
        let v = [c.redComponent, c.greenComponent, c.blueComponent].map { Int(($0 * 255).rounded()).clamped(0, 255) }
        return String(format: "#%02x%02x%02x", v[0], v[1], v[2])
    }
}

extension Int {
    func clamped(_ lo: Int, _ hi: Int) -> Int { Swift.min(Swift.max(self, lo), hi) }
}
