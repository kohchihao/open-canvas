import AppKit
import OpenCanvasCore
import SwiftUI

/// Spaces and canvases: the sidebar's data and the commands that switch, create and rename.
/// The store is the source of truth; every change re-reads the lists.
extension CanvasModel {
    var currentSpace: SpaceRecord? { spaces.first { $0.id == spaceId } }

    func reloadLibrary() {
        do {
            spaces = try session.spaces()
            spaceId = try session.currentSpaceId()
            canvasId = session.currentCanvasId()
            canvases = try session.canvases(spaceId: spaceId)
            var all: [String: [CanvasRecord]] = [:]
            for sp in spaces { all[sp.id] = sp.id == spaceId ? canvases : try session.canvases(spaceId: sp.id) }
            canvasesBySpace = all
        } catch {
            storeWarning = "The library could not be read (\(error))."
        }
        title = session.title()
        state = session.state()
        zoom = session.zoom()
    }

    private func library(_ action: () throws -> Void) {
        canvasView?.commitText()
        do { try action() } catch { storeWarning = "\(error)" }
        reloadLibrary()
        loadMissingImages()
    }

    func openCanvas(_ id: String) {
        showHome = false
        library { try session.openCanvas(id: id) }
    }
    func showSpaceHome() {
        canvasView?.commitText()
        session.flushSaves()
        reloadLibrary()
        showHome = true
    }

    /// A card picture of a canvas, rendered off the main thread and cached until it changes.
    func thumbnail(_ c: CanvasRecord, dark: Bool) async -> NSImage? {
        let stamp = "\(c.updatedAt)-\(dark)"
        if let t = thumbnails[c.id], t.stamp == stamp { return t.image }
        let id = c.id
        let data = await Task.detached(priority: .userInitiated) {
            // The card is small: pictures decoded at up to 512 px are plenty.
            let pictures = ((try? canvasImageFiles(canvasId: id)) ?? []).compactMap { fileId -> CardPicture? in
                guard let bytes = libraryImageFile(fileId: fileId), let img = DecodedImage(data: bytes, maxPixels: 512) else { return nil }
                return CardPicture(fileId: fileId, rgba: img.rgba, width: UInt32(img.pixelWidth), height: UInt32(img.pixelHeight))
            }
            return try? canvasThumbnail(canvasId: id, width: 480, height: 300, dark: dark, pictures: pictures)
        }.value
        guard let data, let image = NSImage(data: data) else { return nil }
        image.size = NSSize(width: 240, height: 150)
        thumbnails[c.id] = (stamp, image)
        return image
    }
    func openSpace(_ id: String) { library { try session.openSpace(id: id) } }
    func newCanvas() {
        showHome = false
        library { _ = try session.newCanvas() }
    }
    func newSpace() { library { _ = try session.newSpace(name: "Space \(spaces.count + 1)") } }
    func renameCanvas(_ id: String, _ name: String) {
        let n = name.trimmingCharacters(in: .whitespaces)
        if !n.isEmpty { library { try session.renameCanvas(id: id, name: n) } }
    }
    func renameSpace(_ id: String, _ name: String) {
        let n = name.trimmingCharacters(in: .whitespaces)
        if !n.isEmpty { library { try session.renameSpace(id: id, name: n) } }
    }
    func setPinned(_ id: String, _ on: Bool) { library { try session.setPinned(id: id, pinned: on) } }
    func archiveCanvas(_ id: String) { library { try session.archiveCanvas(id: id) } }
    func setSpaceIcon(_ id: String, _ icon: String) {
        guard let s = spaces.first(where: { $0.id == id }) else { return }
        library { try session.setSpaceStyle(id: id, color: s.color, icon: icon) }
    }
    func setSpaceColor(_ hex: String) {
        guard let s = currentSpace else { return }
        library { try session.setSpaceStyle(id: s.id, color: hex, icon: s.icon) }
    }
    /// Drag a Space icon in the Space bar to a new place.
    func moveSpace(_ id: String, to index: Int) {
        var ids = spaces.map(\.id)
        guard let from = ids.firstIndex(of: id) else { return }
        ids.remove(at: from)
        ids.insert(id, at: min(index, ids.count))
        library { try session.reorderSpaces(ids: ids) }
    }

    /// Drag a canvas row onto another: it takes that row's place, so dragging down lands below
    /// it and dragging up lands above it (pinned rows stay first).
    func moveCanvas(_ id: String, onto target: String) {
        var ids = canvases.map(\.id)
        guard id != target, let from = ids.firstIndex(of: id), let was = ids.firstIndex(of: target) else { return }
        ids.remove(at: from)
        let to = ids.firstIndex(of: target)!
        ids.insert(id, at: from < was ? to + 1 : to)
        library { try session.reorderCanvases(ids: ids) }
    }

    /// ↑ / ↓ in the canvas list: opens the previous or next canvas, in list order.
    func openAdjacentCanvas(_ step: Int) {
        let ids = canvases.map(\.id)
        guard let i = ids.firstIndex(of: canvasId) else { return }
        let next = i + step
        if ids.indices.contains(next) { openCanvas(ids[next]) }
    }

    /// ⌃1–9: the nth Space.
    func openSpace(at index: Int) {
        if spaces.indices.contains(index) { openSpace(spaces[index].id) }
    }
}

/// Colours a Space can take (the store cycles through the same list for new Spaces).
enum SpaceColors {
    static let all: [(String, String)] = [
        ("#5a63d8", "Indigo"), ("#c2600f", "Orange"), ("#2f8a5f", "Green"), ("#b0417a", "Pink"),
        ("#2f7fb8", "Blue"), ("#8a5cc2", "Purple"), ("#b8962f", "Gold"), ("#5f6b7a", "Slate"),
    ]
}

/// The floating sidebar of the "Canvas editor" mockup: the traffic-light row with Hide Sidebar,
/// one page per Space (its name, a search field, and its canvases, pinned first), and the Space bar.
/// A two-finger swipe slides between Space pages (`SpacePager`). New Canvas and New Space live in
/// the File menu.
struct SidebarView: View {
    @Bindable var model: CanvasModel
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let p = Palette.of(scheme)
        let pager = model.pager
        VStack(alignment: .leading, spacing: 0) {
            // Top row: the traffic lights sit at its left; Hide Sidebar at its right.
            HStack {
                Spacer()
                Button { model.showSidebar = false } label: {
                    Image(systemName: "sidebar.left").font(.system(size: 15)).foregroundStyle(p.secondary)
                        .frame(width: 28, height: 28).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("Hide the sidebar (⌃⌘S)")
                .accessibilityLabel("Hide Sidebar")
            }
            .padding(.trailing, Space.s)
            .frame(height: 44)
            GeometryReader { geo in
                ZStack(alignment: .top) {
                    ForEach(pages, id: \.id) { page in
                        if let space = model.spaces.first(where: { $0.id == page.id }) {
                            SpacePage(model: model, space: space, current: page.current, palette: p)
                                .frame(width: geo.size.width, height: geo.size.height, alignment: .top)
                                .offset(x: page.current ? 0 : pager.neighborSide * geo.size.width)
                                .allowsHitTesting(page.current)
                        }
                    }
                }
                .offset(x: pager.offset)
                .onChange(of: geo.size.width, initial: true) { pager.width = max(1, geo.size.width) }
            }
            .clipped()
            SpaceBar(model: model, palette: p)
                .padding(.horizontal, Space.s)
                .padding(.top, Space.s)
        }
        .padding(.bottom, Space.s)
        .background {
            SpaceTint(color: Color(hex: color(of: pager.currentID(model: model))),
                      other: pager.neighborID.map { Color(hex: color(of: $0)) }, progress: pager.progress)
        }
        .floating(RoundedRectangle(cornerRadius: Space.panelRadius, style: .continuous), p, panel: true)
        .background(SwipeCatcher { event, inside in pager.handle(event, inside: inside, model: model) })
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Sidebar")
    }

    private func color(of id: String) -> String {
        model.spaces.first { $0.id == id }?.color ?? model.title.spaceColor
    }

    private var pages: [(id: String, current: Bool)] {
        let current = model.pager.currentID(model: model)
        var out = [(id: current, current: true)]
        if let n = model.pager.neighborID, n != current { out.append((n, false)) }
        return out
    }
}

/// One Space's page in the sidebar: the Space row (menu), a search field, and its canvases.
private struct SpacePage: View {
    @Bindable var model: CanvasModel
    let space: SpaceRecord
    let current: Bool
    let palette: Palette
    @State private var search = ""
    @State private var renaming: String?
    @State private var draft = ""
    @State private var pickingIcon = false
    @State private var dropTarget: String?
    @FocusState private var fieldFocused: Bool
    @FocusState private var listFocused: Bool

    var body: some View {
        let p = palette
        let accent = Color(hex: space.color)
        let all = model.canvasesBySpace[space.id] ?? []
        let shown = all.filter { search.isEmpty || $0.name.localizedCaseInsensitiveContains(search) }
        VStack(alignment: .leading, spacing: 0) {
            spaceRow(p, accent)
                .padding(.horizontal, Space.s)
                .padding(.bottom, Space.m)
            TextField("Search Canvases", text: $search)
                .textFieldStyle(.plain)
                .font(Fonts.body)
                .padding(.horizontal, Space.m)
                .frame(height: 28)
                .background(Capsule().fill(p.field))
                .padding(.horizontal, Space.s)
                .padding(.bottom, Space.m)
            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    homeRow(p, accent)
                    Color.clear.frame(height: Space.s)
                    let pinned = shown.filter(\.pinned)
                    if !pinned.isEmpty {
                        sectionLabel("Pinned", p)
                        ForEach(pinned, id: \.id) { row($0, p, accent) }
                        Color.clear.frame(height: Space.s)
                    }
                    sectionLabel("Canvases", p)
                    ForEach(shown.filter { !$0.pinned }, id: \.id) { row($0, p, accent) }
                    if shown.isEmpty {
                        Text(search.isEmpty ? "No canvases" : "No matches")
                            .font(Fonts.body).foregroundStyle(p.secondary).padding(.horizontal, Space.s)
                    }
                }
                .padding(.horizontal, Space.s)
            }
            .scrollEdgeEffectHidden(true, for: .all)
            // The list takes ↑ ↓ once a row was clicked (like a Finder sidebar).
            .focusable()
            .focused($listFocused)
            .focusEffectDisabled()
            .onKeyPress(.upArrow) { model.openAdjacentCanvas(-1); return .handled }
            .onKeyPress(.downArrow) { model.openAdjacentCanvas(1); return .handled }
        }
    }

    private func spaceRow(_ p: Palette, _ accent: Color) -> some View {
        Menu {
            ForEach(model.spaces, id: \.id) { s in
                Button {
                    model.openSpace(s.id)
                } label: {
                    if s.id == model.spaceId { Label(s.name, systemImage: "checkmark") } else { Text(s.name) }
                }
            }
            Divider()
            Button("New Space") { model.newSpace() }
            Button("Rename Space…") {
                draft = space.name
                renaming = space.id
            }
            Menu("Colour") {
                ForEach(SpaceColors.all, id: \.0) { hex, name in
                    Button(name) { model.setSpaceColor(hex) }
                }
            }
            Button("Icon…") { pickingIcon = true }
        } label: {
            HStack(spacing: Space.s) {
                RoundedRectangle(cornerRadius: 6, style: .continuous).fill(accent).frame(width: 24, height: 24)
                    .overlay { SpaceGlyph(icon: space.icon, size: 13).foregroundStyle(.white) }
                if renaming == space.id {
                    renameField(space.id, space: true)
                } else {
                    Text(space.name).font(Fonts.title).foregroundStyle(p.text).lineLimit(1)
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.up.chevron.down").font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(p.secondary)
            }
            .contentShape(Rectangle())
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .help("Switch Space")
        .accessibilityLabel("Space \(space.name)")
        .popover(isPresented: $pickingIcon, arrowEdge: .trailing) {
            IconPicker(icon: Binding(get: { space.icon }, set: { model.setSpaceIcon(space.id, $0) }))
        }
    }

    private func homeRow(_ p: Palette, _ accent: Color) -> some View {
        let on = model.showHome
        return HStack(spacing: Space.s) {
            Image(systemName: "square.grid.2x2").font(.system(size: 12))
                .foregroundStyle(on ? accent : p.secondary).frame(width: 16)
            Text("All Canvases").font(Fonts.body).foregroundStyle(p.text)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Space.s)
        .frame(height: 28)
        .background { if on { RoundedRectangle(cornerRadius: 8, style: .continuous).fill(accent.opacity(0.14)) } }
        .contentShape(Rectangle())
        .onTapGesture { model.showSpaceHome() }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(on ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { model.showSpaceHome() }
        .help("Show every canvas in this Space (⇧⌘H)")
    }

    private func sectionLabel(_ t: String, _ p: Palette) -> some View {
        Text(t).font(.system(size: 11, weight: .bold)).foregroundStyle(p.secondary)
            .padding(.horizontal, Space.s).padding(.top, Space.xs).padding(.bottom, 2)
    }

    private func row(_ c: CanvasRecord, _ p: Palette, _ accent: Color) -> some View {
        let isOpen = c.id == model.canvasId && !model.showHome
        return HStack(spacing: Space.s) {
            Image(systemName: c.pinned ? "pin" : "doc.richtext").font(.system(size: 12))
                .foregroundStyle(isOpen ? accent : p.secondary).frame(width: 16)
            if renaming == c.id {
                renameField(c.id, space: false)
            } else {
                Text(c.name).font(Fonts.body).foregroundStyle(p.text).lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Space.s)
        .frame(height: 28)
        .background {
            if isOpen { RoundedRectangle(cornerRadius: 8, style: .continuous).fill(accent.opacity(0.14)) }
        }
        .overlay(alignment: .top) {
            if dropTarget == c.id { Capsule().fill(accent).frame(height: 2).offset(y: -1) }
        }
        .contentShape(Rectangle())
        .onTapGesture(count: 2) { draft = c.name; renaming = c.id }
        .onTapGesture {
            listFocused = true
            model.openCanvas(c.id)
        }
        .draggable(CanvasDrag(id: c.id)) {
            Text(c.name).font(Fonts.body).padding(.horizontal, Space.s).frame(height: 28)
        }
        .dropDestination(for: CanvasDrag.self) { items, _ in
            guard let moved = items.first else { return false }
            model.moveCanvas(moved.id, onto: c.id)
            return true
        } isTargeted: { dropTarget = $0 ? c.id : (dropTarget == c.id ? nil : dropTarget) }
        .contextMenu {
            Button("Rename…") { draft = c.name; renaming = c.id }
            Button(c.pinned ? "Unpin" : "Pin") { model.setPinned(c.id, !c.pinned) }
            Divider()
            Button("Archive Canvas") { model.archiveCanvas(c.id) }
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isOpen ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { model.openCanvas(c.id) }
    }

    private func renameField(_ id: String, space: Bool) -> some View {
        TextField("Name", text: $draft)
            .textFieldStyle(.plain)
            .font(space ? Fonts.title : Fonts.body)
            .focused($fieldFocused)
            .onAppear { fieldFocused = true }
            .onSubmit {
                if space { model.renameSpace(id, draft) } else { model.renameCanvas(id, draft) }
                renaming = nil
            }
            .onExitCommand { renaming = nil }
    }
}

/// A canvas row being dragged to a new place in the sidebar.
struct CanvasDrag: Codable, Transferable {
    let id: String
    static var transferRepresentation: some TransferRepresentation {
        CodableRepresentation(contentType: .data)
    }
}
