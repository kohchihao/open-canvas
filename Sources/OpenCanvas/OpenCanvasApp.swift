import AppKit
import OpenCanvasCore
import SwiftUI

@main
struct OpenCanvasApp: App {
    @NSApplicationDelegateAdaptor private var appDelegate: AppDelegate

    var body: some Scene {
        let model = appDelegate.model
        Window("OpenCanvas", id: "main") {
            EditorView(model: model)
                // Title, tools and export in the canvas column, plus the inspector.
                .frame(minWidth: 1080, minHeight: 560)
                // In full screen the toolbar (and with it the title bar and traffic lights) slides
                // in with the menu bar on hover, instead of staying as an opaque strip over the
                // top row.
                .windowToolbarFullScreenVisibility(.onHover)
        }
        .defaultSize(width: 1280, height: 800)
        .commands { EditorCommands(model: model) }
        // Closing the window keeps OpenCanvas running for agents; this item brings it back.
        MenuBarExtra("OpenCanvas", systemImage: "scribble.variable") {
            MenuBarMenu(model: model)
        }
    }
}

/// The menu bar item's menu: OpenCanvas keeps serving agents with its window closed.
struct MenuBarMenu: View {
    let model: CanvasModel
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button("Open OpenCanvas") {
            if !model.showMainWindow() { openWindow(id: "main") }
            NSApp.activate()
        }
        Divider()
        Button("Quit OpenCanvas") { NSApp.terminate(nil) }
            .keyboardShortcut("q")
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    let model = CanvasModel()

    func applicationWillFinishLaunching(_ notification: Notification) {
        // `--appearance light|dark` forces one look (snapshots); otherwise the system decides.
        let args = CommandLine.arguments
        if let i = args.firstIndex(of: "--appearance"), args.count > i + 1 {
            NSApp.appearance = NSAppearance(named: args[i + 1] == "dark" ? .darkAqua : .aqua)
        }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        model.startAgents()
    }

    /// The app stays in the menu bar with its window closed, so agents can reach it.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    /// A Dock click (or `open` on the running app) with the window closed brings it back.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if !flag { model.showMainWindow() }
        return true
    }

    func applicationWillTerminate(_ notification: Notification) {
        model.canvasView?.commitText()
        model.session.stopAgentServer()
        model.session.shutdown()
    }
}

struct EditorCommands: Commands {
    let model: CanvasModel

    var body: some Commands {
        CommandGroup(replacing: .undoRedo) {
            Button(model.editingText ? "Undo" : model.state.undoLabel.map { "Undo \($0)" } ?? "Undo") { model.undo() }
                .keyboardShortcut("z")
                .disabled(!model.editingText && model.state.undoLabel == nil)
            Button(model.editingText ? "Redo" : model.state.redoLabel.map { "Redo \($0)" } ?? "Redo") { model.redo() }
                .keyboardShortcut("z", modifiers: [.command, .shift])
                .disabled(!model.editingText && model.state.redoLabel == nil)
        }
        CommandGroup(replacing: .newItem) {
            Button("New Canvas") { model.newCanvas() }
                .keyboardShortcut("n")
            Button("New Space") { model.newSpace() }
                .keyboardShortcut("n", modifiers: [.command, .shift])
        }
        CommandGroup(replacing: .importExport) {
            Button("Export as PNG…") { model.exportPNGWithPanel() }
                .keyboardShortcut("e", modifiers: [.command, .shift])
            Button(model.state.isFrame ? "Export Frame as PNG…" : "Export Selection as PNG…") { model.exportPNGWithPanel(selection: true) }
                .keyboardShortcut("e", modifiers: [.command, .shift, .option])
                .disabled(model.state.selectionCount == 0)
            Button(model.state.selectionCount > 0 ? "Export Selection as SVG…" : "Export as SVG…") {
                model.exportSVGWithPanel(selection: model.state.selectionCount > 0)
            }
            .disabled(model.state.shapeCount == 0)
            Divider()
            Button("Export Canvas…") { model.exportCanvasFile() }
                .keyboardShortcut("s", modifiers: [.command, .shift])
            Button(model.state.selectionCount > 0 ? "Export Selection as Excalidraw File…" : "Export as Excalidraw File…") {
                model.exportExcalidrawFile(selection: model.state.selectionCount > 0)
            }
            .disabled(model.state.shapeCount == 0)
            Divider()
            Button("Import…") { model.importFile() }
                .keyboardShortcut("o")
        }
        CommandGroup(after: .pasteboard) {
            Button("Duplicate") { model.perform { model.session.duplicate() } }
                .keyboardShortcut("d")
                .disabled(model.editingText || model.state.selectionCount == 0)
            Divider()
            Button(model.state.selectionCount > 0 ? "Copy Selection as PNG" : "Copy Canvas as PNG") { model.copyAsPNG() }
                .keyboardShortcut("c", modifiers: [.command, .shift])
                .disabled(model.editingText || model.state.shapeCount == 0)
            Button(model.state.selectionCount > 0 ? "Copy Selection as SVG" : "Copy Canvas as SVG") { model.copyAsSVG() }
                .keyboardShortcut("c", modifiers: [.command, .option, .shift])
                .disabled(model.editingText || model.state.shapeCount == 0)
        }
        CommandMenu("Object") {
            let off = model.editingText
            let none = off || model.state.selectionCount == 0
            Button("Group") { model.perform { model.session.group() } }
                .keyboardShortcut("g")
                .disabled(off || !model.state.canGroup)
            Button("Ungroup") { model.perform { model.session.ungroup() } }
                .keyboardShortcut("g", modifiers: [.command, .shift])
                .disabled(off || !model.state.canUngroup)
            Divider()
            Button("Frame Selection") { model.perform { model.session.frameSelection() } }
                .keyboardShortcut("g", modifiers: [.command, .option])
                .disabled(off || !model.state.canFrame)
            Button("Remove Frame") { model.perform { model.session.removeFrame() } }
                .disabled(off || !model.state.canRemoveFrame)
            Divider()
            Menu("Arrange") {
                Button("Bring to Front") { model.perform { model.session.arrange(order: .front) } }
                    .keyboardShortcut("]", modifiers: [.command, .shift])
                Button("Bring Forward") { model.perform { model.session.arrange(order: .forward) } }
                    .keyboardShortcut("]")
                Button("Send Backward") { model.perform { model.session.arrange(order: .backward) } }
                    .keyboardShortcut("[")
                Button("Send to Back") { model.perform { model.session.arrange(order: .back) } }
                    .keyboardShortcut("[", modifiers: [.command, .shift])
            }
            .disabled(none)
            Menu("Align") {
                Button("Left Edges") { model.perform { model.session.align(to: .left) } }
                Button("Centres") { model.perform { model.session.align(to: .center) } }
                Button("Right Edges") { model.perform { model.session.align(to: .right) } }
                Divider()
                Button("Top Edges") { model.perform { model.session.align(to: .top) } }
                Button("Middles") { model.perform { model.session.align(to: .middle) } }
                Button("Bottom Edges") { model.perform { model.session.align(to: .bottom) } }
            }
            .disabled(off || !model.state.canAlign)
            Menu("Distribute") {
                Button("Horizontally") { model.perform { model.session.distribute(horizontal: true) } }
                Button("Vertically") { model.perform { model.session.distribute(horizontal: false) } }
            }
            .disabled(off || !model.state.canDistribute)
            Divider()
            Button(model.state.allLocked ? "Unlock" : "Lock") { model.perform { model.session.toggleLock() } }
                .keyboardShortcut("l")
                .disabled(none)
        }
        CommandMenu("Tools") {
            ForEach(Array(Tool.menuGroups.enumerated()), id: \.offset) { i, group in
                if i > 0 { Divider() }
                ForEach(group, id: \.self) { tool in
                    Toggle(tool.name, isOn: Binding(get: { model.tool == tool }, set: { _ in model.tool = tool }))
                        .keyboardShortcut(KeyEquivalent(tool.key), modifiers: [])
                        // Letters type into the text view while a text is being edited.
                        .disabled(model.editingText)
                }
                if i == 1 {
                    Button("Image…") { model.chooseImage() }
                        .keyboardShortcut("i", modifiers: [])
                        .disabled(model.editingText)
                }
            }
        }
        CommandGroup(before: .toolbar) {
            Button("Zoom In") { model.zoomIn() }
                .keyboardShortcut("+")
            Button("Zoom Out") { model.zoomOut() }
                .keyboardShortcut("-")
            Button("Zoom to 100%") { model.zoomReset() }
                .keyboardShortcut("0", modifiers: [.command, .option])
            Button("Zoom to Fit") { model.zoomToFit() }
                .keyboardShortcut("0")
            Divider()
            Toggle("Show Grid", isOn: Binding(get: { model.showGrid }, set: { model.showGrid = $0 }))
                .keyboardShortcut("'")
            Toggle("Snap to Grid", isOn: Binding(get: { model.snapToGrid }, set: { model.snapToGrid = $0 }))
                .keyboardShortcut("'", modifiers: [.command, .shift])
            Button(model.focusMode ? "Leave Focus Mode" : "Focus Mode") { model.setFocusMode(!model.focusMode) }
                .keyboardShortcut("f", modifiers: [.command, .shift])
            Button(model.showSidebar ? "Hide Sidebar" : "Show Sidebar") { model.showSidebar.toggle() }
                .keyboardShortcut("s", modifiers: [.command, .control])
            Button(model.showInspector ? "Hide Inspector" : "Show Inspector") { model.showInspector.toggle() }
                .keyboardShortcut("i", modifiers: [.command, .control])
            Button(model.showHome ? "Back to Canvas" : "All Canvases") {
                if model.showHome { model.showHome = false } else { model.showSpaceHome() }
            }
            .keyboardShortcut("h", modifiers: [.command, .shift])
            Menu("Go to Space") {
                ForEach(Array(model.spaces.prefix(9).enumerated()), id: \.element.id) { i, s in
                    Button(s.name) { model.openSpace(at: i) }
                        .keyboardShortcut(KeyEquivalent(Character("\(i + 1)")), modifiers: .control)
                }
            }
            Divider()
        }
        // Developer tools: only with `--debug` or in a debug build, on ⌃⌥⌘ so they never take a
        // normal shortcut. Clear Canvas has none.
        if AppFlags.debugMenu {
            CommandMenu("Debug") {
                Button("Insert 1,000 Test Rectangles") { model.insertRandom(1_000) }
                    .keyboardShortcut("b", modifiers: [.command, .option, .control])
                Button("Insert 10,000 Test Rectangles") { model.insertRandom(10_000) }
                    .keyboardShortcut("b", modifiers: [.command, .option, .control, .shift])
                Button("Clear Canvas") { model.clear() }
                Divider()
                Toggle("Show Performance HUD", isOn: Binding(get: { model.showHUD }, set: { model.showHUD = $0 }))
                    .keyboardShortcut("h", modifiers: [.command, .option, .control])
                Button("Run Pan Benchmark (1k + 10k)") { model.runBenchmark(output: nil, quitWhenDone: false) }
                    .keyboardShortcut("p", modifiers: [.command, .option, .control])
                Button("Log Frame Stats") { model.logStats() }
                    .keyboardShortcut("l", modifiers: [.command, .option, .control])
                Button("Export PNG to /tmp/opencanvas-export.png") { model.exportPNG() }
            }
        }
    }
}

enum AppFlags {
    /// The Debug menu and performance HUD: `--debug` at launch, or a debug build.
    static let debugMenu: Bool = {
        #if DEBUG
        return true
        #else
        return CommandLine.arguments.contains("--debug")
        #endif
    }()
}
