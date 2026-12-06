import AppKit
import OpenCanvasCore
import SwiftUI

@main
struct OpenCanvasApp: App {
    @NSApplicationDelegateAdaptor private var appDelegate: AppDelegate
    @State private var model = CanvasModel()

    var body: some Scene {
        Window("OpenCanvas", id: "main") {
            ContentView(model: model)
        }
        .defaultSize(width: 1280, height: 800)
        .commands {
            CommandMenu("Debug") {
                Button("Insert 1,000 Rough Rectangles") { model.insertRandom(1_000) }
                    .keyboardShortcut("b", modifiers: [.command, .shift])
                Button("Insert 10,000 Rough Rectangles") { model.insertRandom(10_000) }
                    .keyboardShortcut("b", modifiers: [.command, .shift, .option])
                Button("Clear Canvas") { model.clear() }
                    .keyboardShortcut("k", modifiers: [.command, .shift])
                Divider()
                Button("Run Pan Benchmark (1k + 10k)") { model.runBenchmark(output: nil, quitWhenDone: false) }
                    .keyboardShortcut("p", modifiers: [.command, .shift])
                Button("Log Frame Stats") { model.logStats() }
                    .keyboardShortcut("l", modifiers: [.command, .shift])
                Button("Export PNG to /tmp/opencanvas-export.png") { model.exportPNG() }
                    .keyboardShortcut("e", modifiers: [.command, .shift])
            }
            CommandGroup(after: .toolbar) {
                Button("Zoom to Fit") { model.session.zoomToFit() }
                    .keyboardShortcut("1", modifiers: [.shift])
            }
        }
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}

struct ContentView: View {
    let model: CanvasModel

    var body: some View {
        CanvasRepresentable(model: model)
            .ignoresSafeArea()
            .overlay(alignment: .bottomLeading) { HUD(model: model).padding(12) }
            .toolbar {
                ToolbarItem(placement: .principal) {
                    Picker("Tool", selection: Binding(get: { model.tool }, set: { model.tool = $0 })) {
                        Label("Pen", systemImage: "pencil.tip").tag(Tool.pen)
                        Label("Rectangle", systemImage: "rectangle").tag(Tool.rectangle)
                        Label("Hand", systemImage: "hand.raised").tag(Tool.hand)
                    }
                    .pickerStyle(.segmented)
                    .help("Pen (P), Rectangle (R), Hand (H)")
                }
            }
            .task { model.startIfBenchmarkRequested() }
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
        .padding(8)
        .glassEffect(in: .rect(cornerRadius: 10))
        .allowsHitTesting(false)
    }
}
