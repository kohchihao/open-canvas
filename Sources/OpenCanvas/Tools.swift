import OpenCanvasCore
import SwiftUI

/// Name, symbol and single-key shortcut of each tool, in capsule order. Groups are split by a
/// divider in the capsule and the Tools menu. N (note) and I (image) are kept free for later tools.
extension Tool {
    static let groups: [[Tool]] = [
        [.select],
        [.rectangle, .ellipse, .diamond, .arrow, .line],
        [.pen, .text],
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
        case .eraser: "Eraser"
        }
    }

    var symbol: String {
        switch self {
        case .select: "cursorarrow"
        case .rectangle: "rectangle"
        case .ellipse: "circle"
        case .diamond: "diamond"
        case .arrow: "arrow.up.right"
        case .line: "line.diagonal"
        case .pen: "pencil.and.scribble"
        case .text: "textformat"
        case .eraser: "eraser"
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
        case .eraser: "e"
        }
    }

    /// Tooltip, ending with the key.
    var help: String { "\(name) — \(String(key).uppercased())" }
}

/// Colours offered in the inspector, stored as picked in the light theme.
enum Swatches {
    static let strokes: [(String, String)] = [
        ("#1f1f21", "Ink"), ("#5a63d8", "Indigo"), ("#c2600f", "Orange"), ("#2f8a5f", "Green"), ("#b0417a", "Pink"),
        ("#8a8a93", "Gray"),
    ]
    static let fills: [(String, String)] = [
        ("#e9ebfb", "Lavender"), ("#f6e2a4", "Sand"), ("#d4ecdd", "Mint"), ("#f4d8e6", "Rose"), ("#e6e6ea", "Mist"),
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
