import OpenCanvasCore
import SwiftUI

/// Spacing on the 4 pt grid.
enum Space {
    static let xs: CGFloat = 4
    static let s: CGFloat = 8
    static let m: CGFloat = 12
    static let l: CGFloat = 16
    static let xl: CGFloat = 20
    /// The floating inspector's inset from the window edges and its corner radius.
    static let panelInset: CGFloat = 8
    static let panelRadius: CGFloat = 20
    static let inspectorWidth: CGFloat = 248
}

/// The window: the canvas fills it; the tool capsule (top centre of the canvas column), the
/// zoom capsule (bottom left) and the inspector (right) float over it.
struct EditorView: View {
    @Bindable var model: CanvasModel

    var body: some View {
        ZStack {
            CanvasRepresentable(model: model)
                .ignoresSafeArea()
                .accessibilityLabel("Canvas")
            HStack(spacing: 0) {
                canvasColumn
                if model.showInspector {
                    InspectorView(model: model)
                        .frame(width: Space.inspectorWidth)
                        .padding([.top, .bottom, .trailing], Space.panelInset)
                        .transition(.move(edge: .trailing).combined(with: .opacity))
                }
            }
        }
        .animation(.snappy(duration: 0.2), value: model.showInspector)
        .navigationTitle(model.title.canvas)
        .navigationSubtitle(model.title.space)
        // The canvas runs under the title bar; the title and the inspector toggle float on it.
        .toolbarBackgroundVisibility(.hidden, for: .windowToolbar)
        .toolbar {
            ToolbarSpacer(.flexible)
            ToolbarItem {
                Button {
                    model.showInspector.toggle()
                } label: {
                    Label(model.showInspector ? "Hide Inspector" : "Show Inspector", systemImage: "sidebar.right")
                }
                .help("Show or hide the inspector (⌃⌘I)")
            }
        }
        .task {
            model.startIfBenchmarkRequested()
            model.startSelfTestIfRequested()
        }
    }

    private var canvasColumn: some View {
        VStack(spacing: 0) {
            ToolCapsule(model: model)
                .padding(.top, Space.s)
            if let warning = model.storeWarning {
                Label(warning, systemImage: "exclamationmark.triangle")
                    .font(.callout)
                    .padding(.horizontal, Space.m)
                    .padding(.vertical, Space.s)
                    .glassEffect(in: .capsule)
                    .padding(.top, Space.s)
            }
            Spacer(minLength: 0)
            HStack(alignment: .bottom) {
                ZoomCapsule(model: model)
                if model.showHUD {
                    HUD(model: model)
                }
                Spacer(minLength: 0)
            }
            .padding([.leading, .bottom], Space.l)
        }
        .frame(maxWidth: .infinity)
    }
}

/// One Liquid Glass capsule with every tool. The current tool is tinted with the Space colour.
struct ToolCapsule: View {
    let model: CanvasModel

    var body: some View {
        GlassEffectContainer {
            HStack(spacing: 2) {
                ForEach(Array(Tool.groups.enumerated()), id: \.offset) { i, group in
                    if i > 0 {
                        Divider().frame(height: 20).padding(.horizontal, Space.xs)
                    }
                    ForEach(group, id: \.self) { tool in
                        ToolButton(tool: tool, selected: model.tool == tool, tint: Color(hex: model.title.spaceColor)) {
                            model.tool = tool
                        }
                    }
                }
            }
            .padding(Space.xs)
            .glassEffect(.regular, in: .capsule)
        }
    }
}

struct ToolButton: View {
    let tool: Tool
    let selected: Bool
    let tint: Color
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            Image(systemName: tool.symbol)
                .font(.system(size: 15, weight: .regular))
                .frame(width: 32, height: 32)
                .foregroundStyle(selected ? Color.white : Color.primary)
                .background {
                    if selected {
                        Circle().fill(tint)
                    } else if hovering {
                        Circle().fill(.primary.opacity(0.08))
                    }
                }
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .help(tool.help)
        .accessibilityLabel(tool.name)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// Zoom Out, the zoom percentage (click for 100 %), Zoom In.
struct ZoomCapsule: View {
    let model: CanvasModel

    var body: some View {
        HStack(spacing: 0) {
            button("minus", "Zoom Out (⌘−)") { model.zoomOut() }
            Button {
                model.zoomReset()
            } label: {
                Text("\(Int((model.zoom * 100).rounded()))%")
                    .font(.system(size: 12).monospacedDigit())
                    .frame(width: 48, height: 28)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("Zoom to 100%")
            .accessibilityLabel("Zoom \(Int((model.zoom * 100).rounded())) percent, reset to 100 percent")
            button("plus", "Zoom In (⌘+)") { model.zoomIn() }
        }
        .padding(.horizontal, Space.xs)
        .glassEffect(.regular, in: .capsule)
    }

    private func button(_ symbol: String, _ help: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: 12, weight: .medium))
                .frame(width: 28, height: 28)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(help)
        .accessibilityLabel(help)
    }
}

struct HUD: View {
    let model: CanvasModel

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(model.hud.line1)
            Text(model.hud.line2)
            Text(model.hud.line3)
        }
        .font(.system(size: 11, design: .monospaced))
        .foregroundStyle(.secondary)
        .padding(Space.s)
        .glassEffect(in: .rect(cornerRadius: 12))
        .allowsHitTesting(false)
    }
}
