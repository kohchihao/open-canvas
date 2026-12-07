import AppKit
import OpenCanvasCore
import SwiftUI

/// The Space home: every canvas of the current Space as a card (picture, name, last change).
/// Click a card to open it. A Space with no canvases shows one New Canvas action.
struct HomeView: View {
    @Bindable var model: CanvasModel
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let p = Palette.of(scheme)
        let canvases = model.canvases
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Space.s) {
                if !model.showSidebar && !model.fullScreen { Color.clear.frame(width: Space.trafficLights) }
                Text(model.currentSpace?.name ?? model.title.space)
                    .font(.system(size: 22, weight: .bold)).foregroundStyle(p.text).lineLimit(1)
                Spacer()
                Button("New Canvas", systemImage: "plus") { model.newCanvas() }
                    .help("New canvas in this Space (⌘N)")
            }
            .padding(.horizontal, Space.xl)
            .frame(height: Space.barHeight)
            .background(WindowDragArea())
            if canvases.isEmpty {
                ContentUnavailableView {
                    Label("No Canvases", systemImage: "square.grid.2x2")
                } description: {
                    Text("Canvases in this Space show here.")
                } actions: {
                    Button("New Canvas") { model.newCanvas() }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollView {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 220, maximum: 300), spacing: Space.xl)],
                              alignment: .leading, spacing: Space.xl) {
                        ForEach(canvases, id: \.id) { c in
                            CanvasCard(model: model, canvas: c, palette: p, dark: scheme == .dark)
                        }
                    }
                    .padding(Space.xl)
                }
                .scrollEdgeEffectHidden(true, for: .all)
            }
        }
        .background(Color(nsColor: scheme == .dark ? .hex("#1b1b1d") : .hex("#fbfbfc")))
        .accessibilityElement(children: .contain)
        .accessibilityLabel("All Canvases")
    }
}

private struct CanvasCard: View {
    let model: CanvasModel
    let canvas: CanvasRecord
    let palette: Palette
    let dark: Bool
    @State private var image: NSImage?
    @State private var hovered = false

    var body: some View {
        Button {
            model.openCanvas(canvas.id)
        } label: {
            VStack(alignment: .leading, spacing: Space.s) {
                ZStack {
                    RoundedRectangle(cornerRadius: 12, style: .continuous).fill(palette.field)
                    if let image {
                        Image(nsImage: image).resizable().aspectRatio(contentMode: .fit)
                            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                    }
                }
                .aspectRatio(1.6, contentMode: .fit)
                .overlay {
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .strokeBorder(hovered ? Color(hex: model.currentSpace?.color ?? "#5a63d8") : palette.hairline,
                                      lineWidth: hovered ? 2 : 1)
                }
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 4) {
                        if canvas.pinned { Image(systemName: "pin.fill").font(.system(size: 10)) }
                        Text(canvas.name).font(Fonts.bodyBold).lineLimit(1)
                    }
                    .foregroundStyle(palette.text)
                    Text(Date(timeIntervalSince1970: Double(canvas.updatedAt) / 1000), format: .relative(presentation: .named))
                        .font(Fonts.label).foregroundStyle(palette.secondary)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .task(id: "\(canvas.id)-\(canvas.updatedAt)-\(dark)") { image = await model.thumbnail(canvas, dark: dark) }
        .contextMenu {
            Button(canvas.pinned ? "Unpin" : "Pin") { model.setPinned(canvas.id, !canvas.pinned) }
            Button("Archive Canvas") { model.archiveCanvas(canvas.id) }
        }
        .accessibilityLabel(canvas.name)
        .accessibilityHint("Opens the canvas")
    }
}

extension NSColor {
    static func hex(_ s: String) -> NSColor { NSColor(Color(hex: s)) }
}
