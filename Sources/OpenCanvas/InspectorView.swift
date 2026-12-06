import OpenCanvasCore
import SwiftUI

/// The floating inspector: the style of the selection, or of the next shape when nothing is
/// selected. Every change is one undo step (a slider drag included).
struct InspectorView: View {
    @Bindable var model: CanvasModel
    @State private var opacity: Double = 100

    private var st: EditorState { model.state }

    private var heading: String {
        switch st.selectionCount {
        case 0: "New Shapes"
        case 1: "Selection"
        default: "\(st.selectionCount) Shapes"
        }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.l) {
                Text(heading)
                    .font(.headline)
                    .padding(.bottom, -Space.xs)

                section("Stroke") {
                    SwatchRow(colors: Swatches.strokes, selected: st.stroke, model: model) { hex in
                        if let hex { model.perform { model.session.setStrokeColor(hex: hex) } }
                    }
                }

                if st.hasFill {
                    section("Background") {
                        SwatchRow(colors: Swatches.fills, selected: st.fillStyle == .none ? nil : st.fill, model: model,
                                  none: st.fillStyle == .none) { hex in
                            model.perform {
                                if let hex { model.session.setFillColor(hex: hex) } else { model.session.setFillStyle(fill: .none) }
                            }
                        }
                    }
                    section("Fill") {
                        TileRow(items: [(Fill.hachure, "Hachure"), (.crossHatch, "Cross-Hatch"), (.solid, "Solid")],
                                selected: st.fillStyle) { fill in
                            model.perform { model.session.setFillStyle(fill: fill) }
                        } tile: { fill in
                            FillGlyph(fill: fill)
                        }
                    }
                }

                section("Stroke Width") {
                    TileRow(items: [(1.0, "Thin"), (2.0, "Regular"), (4.0, "Bold")], selected: st.strokeWidth) { w in
                        model.perform { model.session.setStrokeWidth(width: w) }
                    } tile: { w in
                        Capsule().frame(width: 18, height: w + 0.5)
                    }
                }

                section("Stroke Style") {
                    TileRow(items: [(Dash.solid, "Solid"), (.dashed, "Dashed"), (.dotted, "Dotted")], selected: st.dash) { d in
                        model.perform { model.session.setDash(dash: d) }
                    } tile: { d in
                        DashGlyph(dash: d)
                    }
                }

                section("Look") {
                    TileRow(items: [(ShapeLook.clean, "Clean"), (.sketchy, "Sketchy")], selected: st.look) { l in
                        model.perform { model.session.setLook(look: l) }
                    } tile: { l in
                        LookGlyph(look: l)
                    }
                }

                if st.hasText {
                    section("Text Size") {
                        let sizes = fontSizes()
                        let names = ["S", "M", "L", "XL"]
                        let full = ["Small", "Medium", "Large", "Extra Large"]
                        TileRow(items: sizes.enumerated().map { ($0.element, full[$0.offset]) }, selected: st.fontSize) { size in
                            model.perform { model.session.setFontSize(size: size) }
                        } tile: { size in
                            Text(names[sizes.firstIndex(of: size) ?? 0]).font(.system(size: 12, weight: .medium))
                        }
                    }
                }

                section("Opacity") {
                    HStack(spacing: Space.s) {
                        Slider(value: $opacity, in: 0...100) { editing in
                            if editing {
                                model.session.beginContinuous()
                            } else {
                                model.perform { model.session.endContinuous() }
                            }
                        }
                        .onChange(of: opacity) { _, v in
                            if abs(v - st.opacity * 100) > 0.5 {
                                model.perform { model.session.setOpacity(opacity: v / 100) }
                            }
                        }
                        .accessibilityLabel("Opacity")
                        Text("\(Int(opacity.rounded()))%")
                            .font(.system(size: 11).monospacedDigit())
                            .foregroundStyle(.secondary)
                            .frame(width: 34, alignment: .trailing)
                    }
                }
            }
            .padding(Space.l)
        }
        .scrollBounceBehavior(.basedOnSize)
        .glassEffect(.regular, in: .rect(cornerRadius: Space.panelRadius))
        .onAppear { opacity = st.opacity * 100 }
        .onChange(of: st.opacity) { _, v in
            if abs(v * 100 - opacity) > 0.5 { opacity = v * 100 }
        }
    }

    private func section(_ title: String, @ViewBuilder content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: Space.s) {
            Text(title)
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(.secondary)
            content()
        }
    }
}

/// A row of colour circles; the selected one gets a ring. With `none`, a first "No Fill" swatch.
struct SwatchRow: View {
    let colors: [(String, String)]
    let selected: String?
    let model: CanvasModel
    var none: Bool? = nil
    let pick: (String?) -> Void

    var body: some View {
        HStack(spacing: Space.s) {
            if let none {
                swatch(selected: none, label: "No Fill") {
                    Circle().strokeBorder(.secondary, lineWidth: 1)
                        .overlay(Rectangle().fill(.secondary).frame(width: 1).rotationEffect(.degrees(45)))
                        .clipShape(Circle())
                } action: { pick(nil) }
            }
            ForEach(colors, id: \.0) { hex, name in
                swatch(selected: selected?.lowercased() == hex, label: name) {
                    Circle().fill(model.displayColor(hex))
                        .overlay(Circle().strokeBorder(.primary.opacity(0.12), lineWidth: 1))
                } action: { pick(hex) }
            }
        }
    }

    private func swatch(selected: Bool, label: String, @ViewBuilder content: () -> some View, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            content()
                .frame(width: 22, height: 22)
                .padding(3)
                .overlay {
                    if selected {
                        Circle().strokeBorder(Color.accentColor, lineWidth: 2)
                    }
                }
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .help(label)
        .accessibilityLabel(label)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// A row of square choice tiles with a drawn glyph; the selected tile is tinted.
struct TileRow<T: Equatable, Glyph: View>: View {
    let items: [(T, String)]
    let selected: T
    let pick: (T) -> Void
    @ViewBuilder let tile: (T) -> Glyph

    var body: some View {
        HStack(spacing: Space.xs) {
            ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                let on = item.0 == selected
                Button {
                    pick(item.0)
                } label: {
                    tile(item.0)
                        .frame(width: 36, height: 28)
                        .foregroundStyle(on ? Color.accentColor : Color.primary)
                        .background(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .fill(on ? Color.accentColor.opacity(0.16) : Color.primary.opacity(0.05)))
                        .contentShape(RoundedRectangle(cornerRadius: 8))
                }
                .buttonStyle(.plain)
                .help(item.1)
                .accessibilityLabel(item.1)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
    }
}

struct FillGlyph: View {
    let fill: Fill

    var body: some View {
        Canvas { ctx, size in
            let r = CGRect(x: 9, y: 6, width: size.width - 18, height: size.height - 12)
            let shape = Path(roundedRect: r, cornerRadius: 3)
            switch fill {
            case .solid:
                ctx.fill(shape, with: .foreground)
            case .hachure, .crossHatch:
                ctx.clip(to: shape)
                var lines = Path()
                for i in stride(from: -20.0, to: 40.0, by: 4) {
                    lines.move(to: CGPoint(x: r.minX + i, y: r.maxY))
                    lines.addLine(to: CGPoint(x: r.minX + i + r.height, y: r.minY))
                    if fill == .crossHatch {
                        lines.move(to: CGPoint(x: r.minX + i, y: r.minY))
                        lines.addLine(to: CGPoint(x: r.minX + i + r.height, y: r.maxY))
                    }
                }
                ctx.stroke(lines, with: .foreground, lineWidth: 1)
            case .none:
                break
            }
            if fill != .solid {
                var c = ctx
                c.clip(to: Path(CGRect(origin: .zero, size: size)))
                c.stroke(shape, with: .foreground, lineWidth: 1.25)
            }
        }
    }
}

struct DashGlyph: View {
    let dash: Dash

    var body: some View {
        Canvas { ctx, size in
            var p = Path()
            p.move(to: CGPoint(x: 8, y: size.height / 2))
            p.addLine(to: CGPoint(x: size.width - 8, y: size.height / 2))
            let pattern: [CGFloat] = switch dash {
            case .solid: []
            case .dashed: [4, 3]
            case .dotted: [0.5, 3]
            }
            ctx.stroke(p, with: .foreground, style: StrokeStyle(lineWidth: 2, lineCap: .round, dash: pattern))
        }
    }
}

struct LookGlyph: View {
    let look: ShapeLook

    var body: some View {
        Canvas { ctx, size in
            let r = CGRect(x: 9, y: 7, width: size.width - 18, height: size.height - 14)
            if look == .clean {
                ctx.stroke(Path(roundedRect: r, cornerRadius: 3), with: .foreground, lineWidth: 1.5)
            } else {
                var p = Path()
                p.move(to: CGPoint(x: r.minX - 1, y: r.minY + 0.5))
                p.addLine(to: CGPoint(x: r.maxX + 1, y: r.minY - 0.5))
                p.addLine(to: CGPoint(x: r.maxX - 0.5, y: r.maxY + 1))
                p.addLine(to: CGPoint(x: r.minX + 0.5, y: r.maxY))
                p.addLine(to: CGPoint(x: r.minX - 0.5, y: r.minY - 1))
                ctx.stroke(p, with: .foreground, lineWidth: 1.5)
            }
        }
    }
}
