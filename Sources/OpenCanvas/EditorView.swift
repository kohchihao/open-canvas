import AppKit
import OpenCanvasCore
import SwiftUI

/// Spacing on the 4 pt grid, and the fixed sizes of the "Canvas editor" mockup.
enum Space {
    static let xs: CGFloat = 4
    static let s: CGFloat = 8
    static let m: CGFloat = 12
    static let l: CGFloat = 16
    static let xl: CGFloat = 20
    /// The toolbar row over the canvas column (the window toolbar's height).
    static let barHeight: CGFloat = 52
    /// Room for the traffic lights at the left of the row while there is no sidebar.
    static let trafficLights: CGFloat = 60
    static let titleWidth: CGFloat = 156
    /// Floating panels: inset from the window edges, corner radius, width.
    static let panelInset: CGFloat = 8
    static let panelRadius: CGFloat = 18
    static let panelWidth: CGFloat = 248
    /// Capsule buttons (tools, zoom, export).
    static let button = CGSize(width: 32, height: 28)
}

/// The window: the canvas fills it; the toolbar row (title, tool capsule, export) and the zoom
/// capsule float over the canvas column, the inspector floats on the right. In M2 the sidebar
/// takes the left 256 pt and the canvas column shifts right with it.
struct EditorView: View {
    @Bindable var model: CanvasModel
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        let p = Palette.of(scheme)
        ZStack {
            CanvasRepresentable(model: model)
                .ignoresSafeArea()
                .accessibilityLabel("Canvas")
            HStack(spacing: 0) {
                if model.showSidebar {
                    SidebarView(model: model)
                        .frame(width: Space.panelWidth)
                        .padding([.top, .bottom, .leading], Space.panelInset)
                        .ignoresSafeArea(.container, edges: .top)
                        .transition(.move(edge: .leading))
                        .zIndex(1)
                }
                if model.showHome {
                    HomeView(model: model)
                        .ignoresSafeArea(.container, edges: .top)
                        .transition(.opacity)
                } else {
                    canvasColumn(p)
                }
                if model.showInspector && !model.showHome {
                    InspectorView(model: model)
                        .frame(width: Space.panelWidth)
                        .padding([.top, .bottom, .trailing], Space.panelInset)
                        .ignoresSafeArea(.container, edges: .top)
                        .transition(.move(edge: .trailing))
                        .zIndex(1)
                }
            }
        }
        .animation(reduceMotion ? nil : .smooth(duration: 0.45), value: model.showInspector)
        .animation(reduceMotion ? nil : .smooth(duration: 0.45), value: model.showSidebar)
        .animation(reduceMotion ? nil : .smooth(duration: 0.25), value: model.showHome)
        .animation(reduceMotion ? nil : .smooth(duration: 0.45), value: model.focusMode)
        .navigationTitle(model.title.canvas)  // for the Window menu; drawn by the toolbar row
        .toolbar(removing: .title)
        .toolbarBackgroundVisibility(.hidden, for: .windowToolbar)
        // An empty item keeps a 52 pt window toolbar, so the traffic lights sit centred in the
        // toolbar row. It sits over the (non-interactive) title; toolbar spacers or items over
        // the row would take its clicks.
        .toolbar {
            ToolbarItem(placement: .navigation) {
                Color.clear.frame(width: 1, height: 1).accessibilityHidden(true)
            }
            .sharedBackgroundVisibility(.hidden)
        }
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.willEnterFullScreenNotification)) { n in
            if (n.object as? NSWindow) === model.canvasView?.window { model.fullScreen = true }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.willExitFullScreenNotification)) { n in
            if (n.object as? NSWindow) === model.canvasView?.window { model.fullScreen = false }
        }
        .task {
            model.openMainWindow = { [openWindow] in openWindow(id: "main") }
            // The window comes back after being closed (the app stays running): start these once.
            guard !model.launchTasksStarted else { return }
            model.launchTasksStarted = true
            model.startIfBenchmarkRequested()
            model.startSelfTestIfRequested()
        }
    }

    private func canvasColumn(_ p: Palette) -> some View {
        VStack(spacing: 0) {
            ToolbarRow(model: model, palette: p)
                .frame(height: Space.barHeight)
                .ignoresSafeArea(.container, edges: .top)
            if let warning = model.storeWarning {
                Label(warning, systemImage: "exclamationmark.triangle")
                    .font(Fonts.body)
                    .padding(.horizontal, Space.m)
                    .padding(.vertical, Space.s)
                    .floating(Capsule(), p)
                    .padding(.top, Space.s)
            }
            Spacer(minLength: 0)
            HStack(alignment: .bottom, spacing: Space.s) {
                ZoomCapsule(model: model, palette: p)
                if model.showHUD {
                    HUD(model: model)
                }
                Spacer(minLength: 0)
                if model.focusMode {
                    Button { model.setFocusMode(false) } label: {
                        Label("Show Panels", systemImage: "sidebar.squares.left")
                            .font(Fonts.body)
                            .foregroundStyle(p.text)
                            .padding(.horizontal, Space.m)
                            .frame(height: Space.button.height)
                            .contentShape(Capsule())
                    }
                    .buttonStyle(.plain)
                    .padding(Space.xs)
                    .floating(Capsule(), p)
                    .help("Show the sidebar and the inspector (⇧⌘F)")
                    .transition(.opacity)
                }
            }
            .padding([.leading, .bottom, .trailing], Space.xl)
        }
        .frame(maxWidth: .infinity)
    }
}

/// 52 pt across the canvas column: the canvas title and Space, the tool capsule centred in the
/// space left over, and the Export capsule at the right.
struct ToolbarRow: View {
    let model: CanvasModel
    let palette: Palette

    var body: some View {
        HStack(spacing: Space.s) {
            // With the sidebar hidden the row starts after the traffic lights (none in full
            // screen), with a Show Sidebar button.
            if !model.showSidebar {
                if !model.fullScreen {
                    Color.clear.frame(width: Space.trafficLights)
                }
            }
            if !model.showSidebar && !model.focusMode {
                CapsuleButton(label: "Show Sidebar", help: "Show the sidebar (⌃⌘S)", selected: false, accent: .clear,
                              palette: palette) {
                    model.showSidebar = true
                } content: {
                    Image(systemName: "sidebar.left").font(.system(size: 15))
                }
                .padding(Space.xs)
                .floating(RoundedRectangle(cornerRadius: 20, style: .continuous), palette)
            }
            VStack(alignment: .leading, spacing: 0) {
                Text(model.title.canvas)
                    .font(Fonts.title)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .foregroundStyle(palette.text)
                Text(model.title.space)
                    .font(Fonts.label)
                    .lineLimit(1)
                    .foregroundStyle(palette.secondary)
            }
            // Gives way first when the window is narrow: the canvas name is also in the sidebar.
            .frame(minWidth: 0, maxWidth: Space.titleWidth, alignment: .leading)
            .accessibilityElement(children: .combine)
            Spacer(minLength: Space.s)
            ToolCapsule(model: model, palette: palette)
                .layoutPriority(1)
            Spacer(minLength: Space.s)
            ExportCapsule(model: model, palette: palette)
            if !model.showInspector && !model.focusMode {
                CapsuleButton(label: "Show Inspector", help: "Show the inspector (⌃⌘I)", selected: false, accent: .clear,
                              palette: palette) {
                    model.showInspector = true
                } content: {
                    Image(systemName: "sidebar.right").font(.system(size: 15))
                }
                .padding(Space.xs)
                .floating(RoundedRectangle(cornerRadius: 20, style: .continuous), palette)
            }
        }
        .padding(.horizontal, Space.xl)
        // The row's empty parts move the window, as a title bar would.
        .background(WindowDragArea())
    }
}

/// Drags the window (double-click zooms it, per the system setting) instead of passing the
/// click to the canvas underneath.
struct WindowDragArea: NSViewRepresentable {
    final class DragView: NSView {
        override func mouseDown(with event: NSEvent) {
            if event.clickCount == 2 {
                let action = UserDefaults.standard.string(forKey: "AppleActionOnDoubleClick") ?? "Maximize"
                if action == "Minimize" { window?.performMiniaturize(nil) } else if action != "None" { window?.performZoom(nil) }
            } else {
                window?.performDrag(with: event)
            }
        }
    }

    func makeNSView(context: Context) -> NSView { DragView() }
    func updateNSView(_ nsView: NSView, context: Context) {}
}

/// One capsule with every tool. The active tool is filled with the Space accent.
struct ToolCapsule: View {
    let model: CanvasModel
    let palette: Palette

    var body: some View {
        HStack(spacing: 0) {
            ForEach(ToolSlot.all, id: \.self) { slot in
                switch slot {
                case .tool(let tool):
                    CapsuleButton(label: tool.name, help: slot.help, selected: model.tool == tool,
                                  accent: Color(hex: model.title.spaceColor), palette: palette) {
                        model.tool = tool
                    } content: {
                        PathIcon(d: slot.icon)
                    }
                case .image:
                    CapsuleButton(label: slot.name, help: slot.help, selected: false,
                                  accent: Color(hex: model.title.spaceColor), palette: palette) {
                        model.chooseImage()
                    } content: {
                        PathIcon(d: slot.icon)
                    }
                case .soon:
                    CapsuleButton(label: slot.name, help: slot.help, selected: false, accent: .clear, palette: palette) {
                    } content: {
                        PathIcon(d: slot.icon)
                    }
                    .disabled(true)
                }
            }
        }
        .padding(Space.xs)
        .floating(RoundedRectangle(cornerRadius: 20, style: .continuous), palette)
        .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { model.toolCapsuleFrame = $0 }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Drawing tools")
    }
}

/// A 32×28 button with a radius-14 hover and selection fill.
struct CapsuleButton<Content: View>: View {
    let label: String
    let help: String
    let selected: Bool
    let accent: Color
    let palette: Palette
    let action: () -> Void
    @ViewBuilder let content: () -> Content
    @State private var hovering = false
    @Environment(\.isEnabled) private var enabled

    var body: some View {
        Button(action: action) {
            content()
                .frame(width: Space.button.width, height: Space.button.height)
                .foregroundStyle(selected ? Color.white : palette.text.opacity(enabled ? 1 : 0.35))
                .background {
                    if selected {
                        Capsule().fill(accent)
                    } else if hovering && enabled {
                        Capsule().fill(palette.field)
                    }
                }
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .help(help)
        .accessibilityLabel(label)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// Export: PNG, SVG, the .ocanvas file and .excalidraw.
struct ExportCapsule: View {
    let model: CanvasModel
    let palette: Palette

    var body: some View {
        Menu {
            Button("PNG Image…") { model.exportPNGWithPanel() }
            Button("Selection as PNG…") { model.exportPNGWithPanel(selection: true) }
                .disabled(model.state.selectionCount == 0)
            Button("SVG Image…") { model.exportSVGWithPanel() }
            Button("Selection as SVG…") { model.exportSVGWithPanel(selection: true) }
                .disabled(model.state.selectionCount == 0)
            Divider()
            Button("OpenCanvas File…") { model.exportCanvasFile() }
            Button("Excalidraw File…") { model.exportExcalidrawFile() }
        } label: {
            PathIcon(d: "M12 15V3M7 8l5-5 5 5M5 13v6c0 1 1 2 2 2h10c1 0 2-1 2-2v-6")
                .foregroundStyle(palette.text)
                .frame(width: Space.button.width, height: Space.button.height)
                .contentShape(Capsule())
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .fixedSize()
        .padding(Space.xs)
        .floating(RoundedRectangle(cornerRadius: 20, style: .continuous), palette)
        .help("Export this canvas as PNG, SVG or .excalidraw (⇧⌘E)")
        .accessibilityLabel("Export")
    }
}

/// Zoom Out, the zoom percentage (click for 100 %), Zoom In.
struct ZoomCapsule: View {
    let model: CanvasModel
    let palette: Palette

    var body: some View {
        let percent = Int((model.zoom * 100).rounded())
        HStack(spacing: 0) {
            CapsuleButton(label: "Zoom Out", help: "Zoom out (⌘−)", selected: false, accent: .clear, palette: palette) {
                model.zoomOut()
            } content: {
                Text("−").font(Fonts.body)
            }
            Button {
                model.zoomReset()
            } label: {
                Text("\(percent)%")
                    .font(Fonts.body.monospacedDigit())
                    .foregroundStyle(palette.text)
                    .frame(width: 48, height: Space.button.height)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("Zoom to 100% (⌥⌘0)")
            .accessibilityLabel("Zoom \(percent) percent, reset to 100 percent")
            CapsuleButton(label: "Zoom In", help: "Zoom in (⌘+)", selected: false, accent: .clear, palette: palette) {
                model.zoomIn()
            } content: {
                Text("+").font(Fonts.body)
            }
        }
        .padding(Space.xs)
        .floating(RoundedRectangle(cornerRadius: 20, style: .continuous), palette)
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
