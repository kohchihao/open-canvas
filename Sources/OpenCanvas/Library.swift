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
    }

    func openCanvas(_ id: String) { library { try session.openCanvas(id: id) } }
    func openSpace(_ id: String) { library { try session.openSpace(id: id) } }
    func newCanvas() { library { _ = try session.newCanvas() } }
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
    func setSpaceColor(_ hex: String) {
        guard let s = currentSpace else { return }
        library { try session.setSpaceStyle(id: s.id, color: hex, icon: s.icon) }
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

/// The floating sidebar of the "Canvas editor" mockup: the Space, a search field, and the
/// Space's canvases (pinned first). New Canvas and New Space live in the File menu.
struct SidebarView: View {
    @Bindable var model: CanvasModel
    @Environment(\.colorScheme) private var scheme
    @State private var search = ""
    @State private var renaming: String?
    @State private var draft = ""
    @FocusState private var fieldFocused: Bool

    var body: some View {
        let p = Palette.of(scheme)
        let accent = Color(hex: model.currentSpace?.color ?? model.title.spaceColor)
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
            .frame(height: 44)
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
                    let shown = model.canvases.filter { search.isEmpty || $0.name.localizedCaseInsensitiveContains(search) }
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
            SpaceBar(model: model, palette: p)
                .padding(.top, Space.s)
        }
        .padding(.bottom, Space.s)
        .background {
            RoundedRectangle(cornerRadius: Space.panelRadius, style: .continuous).fill(accent.opacity(0.05))
        }
        .floating(RoundedRectangle(cornerRadius: Space.panelRadius, style: .continuous), p, panel: true)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Sidebar")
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
                draft = model.currentSpace?.name ?? ""
                renaming = model.spaceId
            }
            Menu("Colour") {
                ForEach(SpaceColors.all, id: \.0) { hex, name in
                    Button(name) { model.setSpaceColor(hex) }
                }
            }
        } label: {
            HStack(spacing: Space.s) {
                RoundedRectangle(cornerRadius: 6, style: .continuous).fill(accent).frame(width: 24, height: 24)
                    .overlay { Text(model.currentSpace?.icon ?? "").font(.system(size: 13)) }
                if renaming == model.spaceId {
                    renameField(model.spaceId, space: true)
                } else {
                    Text(model.currentSpace?.name ?? model.title.space)
                        .font(Fonts.title).foregroundStyle(p.text).lineLimit(1)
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
        .accessibilityLabel("Space \(model.currentSpace?.name ?? "")")
    }

    private func sectionLabel(_ t: String, _ p: Palette) -> some View {
        Text(t).font(.system(size: 11, weight: .bold)).foregroundStyle(p.secondary)
            .padding(.horizontal, Space.s).padding(.top, Space.xs).padding(.bottom, 2)
    }

    private func row(_ c: CanvasRecord, _ p: Palette, _ accent: Color) -> some View {
        let current = c.id == model.canvasId
        return HStack(spacing: Space.s) {
            Image(systemName: c.pinned ? "pin" : "doc.richtext").font(.system(size: 12))
                .foregroundStyle(current ? accent : p.secondary).frame(width: 16)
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
            if current { RoundedRectangle(cornerRadius: 8, style: .continuous).fill(accent.opacity(0.14)) }
        }
        .contentShape(Rectangle())
        .onTapGesture(count: 2) { draft = c.name; renaming = c.id }
        .onTapGesture { model.openCanvas(c.id) }
        .contextMenu {
            Button("Rename…") { draft = c.name; renaming = c.id }
            Button(c.pinned ? "Unpin" : "Pin") { model.setPinned(c.id, !c.pinned) }
            Divider()
            Button("Archive Canvas") { model.archiveCanvas(c.id) }
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(current ? [.isButton, .isSelected] : .isButton)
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

/// The Space dots at the bottom of the sidebar: one per Space, the current one filled with its
/// colour. Click (or ⌃1–9) switches; each Space reopens its last canvas.
struct SpaceBar: View {
    let model: CanvasModel
    let palette: Palette

    var body: some View {
        HStack(spacing: 6) {
            Spacer()
            ForEach(Array(model.spaces.enumerated()), id: \.element.id) { i, s in
                let on = s.id == model.spaceId
                Button { model.openSpace(s.id) } label: {
                    Circle()
                        .fill(on ? Color(hex: s.color) : palette.secondary.opacity(0.4))
                        .frame(width: on ? 10 : 7, height: on ? 10 : 7)
                        .frame(width: 18, height: 18)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(i < 9 ? "\(s.name) (⌃\(i + 1))" : s.name)
                .accessibilityLabel(s.name)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
            Spacer()
        }
        .frame(height: 24)
    }
}
