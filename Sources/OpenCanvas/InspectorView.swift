import AppKit
import OpenCanvasCore
import SwiftUI

/// The floating inspector: the style of the selection, or of the next shape when nothing is
/// selected. Every change is one undo step (a slider drag included).
struct InspectorView: View {
    @Bindable var model: CanvasModel
    @State private var opacity: Double = 100
    @Environment(\.colorScheme) private var scheme

    private var st: EditorState { model.state }
    private var accentHex: String { model.title.spaceColor }
    private var accent: Color { Color(hex: accentHex) }

    var body: some View {
        let p = Palette.of(scheme)
        ZStack(alignment: .top) {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Text(st.title)
                        .font(Fonts.title)
                        .foregroundStyle(p.text)
                        .lineLimit(1)
                        .padding(.top, Space.xs)
                        .padding(.bottom, Space.m)
                    VStack(alignment: .leading, spacing: Space.xl) {
                        sections(p)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, Space.l)
                .padding(.bottom, Space.xl)
            }
            .scrollBounceBehavior(.basedOnSize)
            // The latest agent change sits under the sections, always in view.
            .safeAreaInset(edge: .bottom, spacing: 0) {
                AgentActivityCard(model: model, palette: p)
                    .padding(.horizontal, Space.s)
            }
            .scrollIndicators(.automatic)
            // Scroll views extend under the window's top bar, and their top edge effect is an
            // AppKit backdrop view: it covered the header and took the Hide button's clicks. The
            // content starts below the header instead, and the header sits on top.
            .contentMargins(.top, 44, for: .scrollContent)
            .scrollEdgeEffectHidden(true, for: .all)
            HStack {
                Spacer()
                Button {
                    model.showInspector = false
                } label: {
                    Image(systemName: "sidebar.right")
                        .font(.system(size: 15))
                        .foregroundStyle(p.secondary)
                        .frame(width: 28, height: 28)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("Hide the inspector (⌃⌘I)")
                .accessibilityLabel("Hide Inspector")
            }
            .frame(height: 44)
            .padding(.trailing, Space.s)
            .zIndex(1)
        }
        .padding(.bottom, Space.s)
        .floating(RoundedRectangle(cornerRadius: Space.panelRadius, style: .continuous), p, panel: true)
        .onAppear { opacity = st.opacity * 100 }
        .onChange(of: st.opacity) { _, v in
            if abs(v * 100 - opacity) > 0.5 { opacity = v * 100 }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Inspector")
    }

    @ViewBuilder
    private func sections(_ p: Palette) -> some View {
        section("Stroke", p) {
            let presets = [Swatches.ink, accentHex.lowercased()] + Swatches.strokes.map(\.0)
            HStack(spacing: Space.s) {
                swatch("Ink", Swatches.ink, p)
                swatch("Accent", accentHex.lowercased(), p)
                ForEach(Swatches.strokes, id: \.0) { hex, name in swatch(name, hex, p) }
                OtherColourSwatch(selected: !presets.contains(st.stroke.lowercased()), accent: accent, palette: p,
                                  current: st.stroke) { hex in
                    model.perform { model.session.setStrokeColor(hex: hex) }
                } begin: {
                    model.session.beginContinuous()
                } end: {
                    model.perform { model.session.endContinuous() }
                }
            }
        }

        if st.hasText {
            section("Text size", p) {
                let sizes = fontSizes()
                let names = ["S", "M", "L", "XL"]
                let full = ["Small", "Medium", "Large", "Extra Large"]
                Segmented(options: sizes.enumerated().map { ($0.element, names[$0.offset], full[$0.offset]) },
                          selected: st.fontSize, palette: p) { size in
                    model.perform { model.session.setFontSize(size: size) }
                }
            }
        }

        if st.hasFill {
            section("Fill", p) {
                HStack(spacing: Space.s) {
                    SwatchButton(label: "None", selected: st.fillStyle == .none, accent: accent, palette: p) {
                        Circle().strokeBorder(p.secondary, lineWidth: 1.5)
                    } action: {
                        model.perform { model.session.setFillStyle(fill: .none) }
                    }
                    ForEach(Swatches.fills, id: \.0) { hex, name in
                        SwatchButton(label: name, selected: st.fillStyle != .none && st.fill.lowercased() == hex,
                                     accent: accent, palette: p) {
                            Circle().fill(model.displayColor(hex))
                        } action: {
                            model.perform { model.session.setFillColor(hex: hex) }
                        }
                    }
                }
            }
            if st.look == .sketchy && st.fillStyle != .none {
                section("Fill style", p) {
                    Segmented(options: [(Fill.hachure, "Hachure", "Hachure"), (.crossHatch, "Cross-hatch", "Cross-hatch"),
                                        (.solid, "Solid", "Solid")],
                              selected: st.fillStyle, palette: p) { fill in
                        model.perform { model.session.setFillStyle(fill: fill) }
                    }
                }
            }
        }

        section("Stroke width", p) {
            Segmented(options: [(1.0, "Thin", "Thin"), (2.0, "Regular", "Regular"), (4.0, "Bold", "Bold")],
                      selected: st.strokeWidth, palette: p) { w in
                model.perform { model.session.setStrokeWidth(width: w) }
            }
        }
        section("Stroke style", p) {
            Segmented(options: [(Dash.solid, "Solid", "Solid"), (.dashed, "Dashed", "Dashed"), (.dotted, "Dotted", "Dotted")],
                      selected: st.dash, palette: p) { d in
                model.perform { model.session.setDash(dash: d) }
            }
        }
        section("Look", p) {
            Segmented(options: [(ShapeLook.clean, "Clean", "Clean"), (.sketchy, "Sketchy", "Sketchy")],
                      selected: st.look, palette: p) { l in
                model.perform { model.session.setLook(look: l) }
            }
        }
        if st.hasArrowType {
            section("Arrow type", p) {
                Segmented(options: [(ArrowKind.straight, "Straight", "Straight"), (.elbow, "Elbow", "Elbow: right angles")],
                          selected: st.arrowType, palette: p) { a in
                    model.perform { model.session.setArrowType(arrowType: a) }
                }
            }
        }
        if st.hasArrowheads {
            section("Arrowheads", p) {
                Segmented(options: [(Arrowheads.end, "End", "Head at the end"), (.both, "Both", "Heads at both ends")],
                          selected: st.arrowheads, palette: p) { h in
                    model.perform { model.session.setArrowheads(heads: h) }
                }
            }
        }
        if st.hasCorners {
            section("Corners", p) {
                Segmented(options: [(CornerStyle.sharp, "Sharp", "Sharp"), (.round, "Round", "Round")],
                          selected: st.corners, palette: p) { c in
                    model.perform { model.session.setCorners(corners: c) }
                }
            }
        }

        VStack(alignment: .leading, spacing: Space.s) {
            HStack {
                Text("Opacity").font(Fonts.bodyBold).foregroundStyle(p.text)
                Spacer()
                Text("\(Int(opacity.rounded()))%")
                    .font(Fonts.body.monospacedDigit())
                    .foregroundStyle(p.secondary)
            }
            Slider(value: $opacity, in: 0...100) { editing in
                if editing {
                    model.session.beginContinuous()
                } else {
                    model.perform { model.session.endContinuous() }
                }
            }
            .controlSize(.small)
            .tint(accent)
            .onChange(of: opacity) { _, v in
                if abs(v - st.opacity * 100) > 0.5 {
                    model.perform { model.session.setOpacity(opacity: v / 100) }
                }
            }
            .accessibilityLabel("Opacity")
        }
    }

    private func swatch(_ name: String, _ hex: String, _ p: Palette) -> some View {
        SwatchButton(label: name, selected: st.stroke.lowercased() == hex, accent: accent, palette: p) {
            Circle().fill(model.displayColor(hex))
        } action: {
            model.perform { model.session.setStrokeColor(hex: hex) }
        }
    }

    private func section(_ title: String, _ p: Palette, @ViewBuilder content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: Space.s) {
            Text(title).font(Fonts.bodyBold).foregroundStyle(p.text)
            content()
        }
    }
}

/// A 20 pt colour circle. Selected: a 2 pt ring of the panel's colour, then a 2 pt accent ring.
struct SwatchButton<Face: View>: View {
    let label: String
    let selected: Bool
    let accent: Color
    let palette: Palette
    @ViewBuilder let face: () -> Face
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            face()
                .frame(width: 20, height: 20)
                .background {
                    if selected {
                        Circle().fill(accent).frame(width: 28, height: 28)
                        Circle().fill(palette.ring).frame(width: 24, height: 24)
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

/// The rainbow swatch: opens the system colour panel; picking in it is one undo step per
/// visit to the panel.
struct OtherColourSwatch: View {
    let selected: Bool
    let accent: Color
    let palette: Palette
    let current: String
    let pick: (String) -> Void
    let begin: () -> Void
    let end: () -> Void

    var body: some View {
        SwatchButton(label: "Other Colour…", selected: selected, accent: accent, palette: palette) {
            Circle().fill(AngularGradient(
                colors: ["#ee4444", "#eecc33", "#33cc66", "#3399ee", "#aa44dd", "#ee4444"].map { Color(hex: $0) },
                center: .center))
        } action: {
            ColourPanelBridge.shared.open(current: current, pick: pick, begin: begin, end: end)
        }
    }
}

/// Owns the NSColorPanel target/action while the panel is used for the stroke colour.
@MainActor
final class ColourPanelBridge: NSObject {
    static let shared = ColourPanelBridge()
    private var pick: ((String) -> Void)?
    private var end: (() -> Void)?
    private var observer: NSObjectProtocol?

    func open(current: String, pick: @escaping (String) -> Void, begin: () -> Void, end: @escaping () -> Void) {
        finish()
        let panel = NSColorPanel.shared
        panel.showsAlpha = false
        panel.color = NSColor(Color(hex: current))
        self.pick = pick
        self.end = end
        begin()
        panel.setTarget(self)
        panel.setAction(#selector(changed(_:)))
        panel.isContinuous = true
        observer = NotificationCenter.default.addObserver(
            forName: NSWindow.willCloseNotification, object: panel, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.finish() }
        }
        panel.orderFront(nil)
    }

    @objc private func changed(_ sender: NSColorPanel) {
        pick?(sender.color.hex)
    }

    private func finish() {
        if let observer { NotificationCenter.default.removeObserver(observer) }
        observer = nil
        NSColorPanel.shared.setTarget(nil)
        NSColorPanel.shared.setAction(nil)
        end?()
        end = nil
        pick = nil
    }
}

/// The mockup's segmented control: a radius-8 track with 2 pt padding, 24 pt segments with
/// radius 6; the selected one is raised (white, or #5a5a62 in dark, with a small shadow).
/// Where each segmented option sits in the window (top-left origin), by its help text, so the
/// self-test can click the real control.
enum ControlFrames {
    static var byLabel: [String: CGRect] = [:]
}

struct Segmented<T: Equatable>: View {
    let options: [(T, String, String)]
    let selected: T
    let palette: Palette
    let pick: (T) -> Void

    var body: some View {
        HStack(spacing: 2) {
            ForEach(Array(options.enumerated()), id: \.offset) { _, o in
                let on = o.0 == selected
                Button {
                    pick(o.0)
                } label: {
                    Text(o.1)
                        .font(Fonts.body)
                        .foregroundStyle(palette.text)
                        .lineLimit(1)
                        .frame(maxWidth: .infinity)
                        .frame(height: 24)
                        .background {
                            if on {
                                RoundedRectangle(cornerRadius: 6, style: .continuous)
                                    .fill(palette.segment)
                                    .shadow(color: .black.opacity(0.15), radius: 1, y: 1)
                            }
                        }
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(o.2)
                .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .global) }) { ControlFrames.byLabel[o.2] = $0 }
                .accessibilityLabel(o.2)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
        .padding(2)
        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(palette.field))
        .accessibilityElement(children: .contain)
    }
}
