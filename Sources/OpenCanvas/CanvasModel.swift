import AppKit
import OpenCanvasCore
import QuartzCore
import SwiftUI
import UniformTypeIdentifiers

struct HUDText {
    var line1 = "starting…"
    var line2 = ""
    var line3 = ""
}

/// Owns the Rust session, mirrors the editor state for SwiftUI, and runs the scripted benchmarks.
@Observable
final class CanvasModel {
    let session: CanvasSession
    var state: EditorState
    var title: CanvasTitle
    var zoom = 1.0
    var dark = false
    var showInspector = true { didSet { panelsChanged() } }
    var showSidebar = true { didSet { panelsChanged() } }
    /// Focus Mode (⇧⌘F): both panels hidden, a Show Panels capsule brings them back.
    private(set) var focusMode = false
    @ObservationIgnored private var panelsBeforeFocus = (sidebar: true, inspector: true)
    @ObservationIgnored private var changingFocus = false
    /// The library as the sidebar shows it (see Library.swift).
    var spaces: [SpaceRecord] = []
    var canvases: [CanvasRecord] = []
    var canvasesBySpace: [String: [CanvasRecord]] = [:]
    /// Two-finger swipes between Space pages in the sidebar.
    let pager = SpacePager()
    /// The Space home (card grid) is showing instead of the canvas.
    var showHome = false
    /// Card pictures by canvas id, with the `updatedAt` and look they were made for.
    @ObservationIgnored var thumbnails: [String: (stamp: String, image: NSImage)] = [:]
    var spaceId = ""
    var canvasId = ""
    /// The window is in full screen: no traffic lights, and no window toolbar (macOS would draw
    /// its full-screen toolbar as an opaque strip over the toolbar row).
    var fullScreen = false
    var showGrid = true {
        didSet { session.setShowGrid(on: showGrid) }
    }
    /// Snap to the grid: an app-wide preference, on by default.
    var snapToGrid = UserDefaults.standard.object(forKey: "snapToGrid") as? Bool ?? true {
        didSet {
            UserDefaults.standard.set(snapToGrid, forKey: "snapToGrid")
            session.setSnap(on: snapToGrid)
        }
    }
    /// Pictures whose stored bytes could not be decoded (not retried).
    @ObservationIgnored var failedImages: Set<String> = []
    /// The pasteboard's change count when Copy as PNG last wrote to it (⌘V then pastes shapes).
    @ObservationIgnored var ownPasteboardChange = -1
    var showHUD = false
    var hud = HUDText()
    var adapter = "?"
    /// Set when the library could not be opened and a temporary one is in use.
    var storeWarning: String?
    /// Agents' changes to the open canvas, newest first (the inspector's card).
    var agentActivity: [AgentActivity] = []
    /// The core's agent change counter when last read.
    @ObservationIgnored var agentVersion: UInt64 = 0
    /// Where agents connect, when this app serves them.
    @ObservationIgnored var agentSocket: String?
    /// Opens (or brings back) the main window: the Dock icon and the menu bar item use it.
    @ObservationIgnored var openMainWindow: (() -> Void)?
    @ObservationIgnored var launchTasksStarted = false
    /// True while a text view is open on the canvas: single-key tool shortcuts are off.
    var editingText = false
    /// The canvas view, for text editing and the responder chain.
    weak var canvasView: CanvasNSView?
    /// The tool capsule's frame in window content coordinates (top left origin); the self-test
    /// clicks through the window to check the toolbar row takes clicks.
    @ObservationIgnored var toolCapsuleFrame: CGRect = .zero

    // Rolling HUD window.
    private var windowStart = CACurrentMediaTime()
    private var windowFrames = 0
    private var windowCPU = 0.0
    private var lastNote = ""
    private var lastRender = 0.0
    /// Draw on pointer input instead of waiting for the display link (pen benchmark compares both).
    /// Off: measured on 6 Dec it added ~3.5 ms input→display (it competes with the display-link
    /// frame for a drawable), see docs/RESULTS.md.
    var immediateRender = false
    private var refreshInterval = 1.0 / 60

    // Benchmark state.
    private var bench: Benchmark?

    init() {
        if CommandLine.arguments.contains("--bench") {
            // Benchmarks never touch the real library.
            setenv("OPENCANVAS_STORE", NSTemporaryDirectory() + "opencanvas-bench-\(getpid()).sqlite", 1)
        }
        var warning: String?
        let session: CanvasSession
        do {
            session = try CanvasSession.open()
        } catch {
            warning = "Your library could not be opened (\(error)). Changes go to a temporary library."
            setenv("OPENCANVAS_STORE", NSTemporaryDirectory() + "opencanvas-fallback.sqlite", 1)
            session = try! CanvasSession.open()
        }
        self.session = session
        self.storeWarning = warning
        self.state = session.state()
        self.title = session.title()
        self.zoom = session.zoom()
        session.setSnap(on: snapToGrid)
        reloadLibrary()
        loadMissingImages()
        updateInsets()
    }

    /// Tells the core which part of the canvas the side panels cover, so centring and
    /// zooming use the visible area.
    func setFocusMode(_ on: Bool) {
        guard on != focusMode else { return }
        changingFocus = true
        if on {
            panelsBeforeFocus = (showSidebar, showInspector)
            showSidebar = false
            showInspector = false
        } else {
            showSidebar = panelsBeforeFocus.sidebar || !panelsBeforeFocus.inspector
            showInspector = panelsBeforeFocus.inspector || !panelsBeforeFocus.sidebar
        }
        focusMode = on
        changingFocus = false
    }

    /// Showing a panel by hand leaves Focus Mode.
    private func panelsChanged() {
        if !changingFocus && focusMode && (showSidebar || showInspector) { focusMode = false }
        updateInsets()
    }

    func updateInsets() {
        let panel = Space.panelWidth + Space.panelInset
        session.setViewInsets(left: showSidebar ? panel : 0, right: showInspector ? panel : 0)
    }

    // MARK: Editor state

    /// Re-reads the editor state when Rust says it changed (cheap to call every frame).
    func refresh() {
        let v = session.stateVersion()
        if v != state.version {
            state = session.state()
            loadMissingImages()
            // Undo and new edits change whether the latest agent edit can still be undone.
            if !agentActivity.isEmpty { agentActivity = session.agentActivity() }
        }
        let z = session.zoom()
        if abs(z - zoom) > 1e-9 { zoom = z }
    }

    func perform(_ action: () -> Void) {
        action()
        refresh()
    }

    var tool: Tool {
        get { state.tool }
        set {
            canvasView?.commitText()
            perform { session.setTool(tool: newValue) }
        }
    }

    func undo() {
        if editingText {
            NSApp.sendAction(Selector(("undo:")), to: nil, from: nil)
            return
        }
        perform { _ = session.undo() }
    }

    func redo() {
        if editingText {
            NSApp.sendAction(Selector(("redo:")), to: nil, from: nil)
            return
        }
        perform { _ = session.redo() }
    }

    func displayColor(_ hex: String) -> Color {
        Color(hex: OpenCanvasCore.displayColor(hex: hex, dark: dark))
    }

    // MARK: Zoom

    func zoomIn() { perform { session.zoomBy(factor: 1.25) } }
    func zoomOut() { perform { session.zoomBy(factor: 0.8) } }
    func zoomReset() { perform { session.zoomReset() } }
    func zoomToFit() { perform { session.zoomToFit() } }

    // MARK: Debug commands

    func insertRandom(_ count: UInt32) {
        let ms = session.insertRandomRects(count: count, look: .clean)
        session.zoomToFit()
        refresh()
        note(String(format: "inserted %d rectangles in %.0f ms", count, ms))
    }

    func clear() {
        session.clear()
        session.resetStats()
        refresh()
        note("cleared")
    }

    func exportPNG() {
        do {
            let info = try session.exportPng(path: "/tmp/opencanvas-export.png", scale: 2)
            note("exported /tmp/opencanvas-export.png (\(info))")
        } catch {
            note("export failed: \(error)")
        }
    }

    /// File › Export as PNG… (the whole canvas) and Export Selection as PNG…: a save panel with
    /// scale, background and appearance options, then the PNG.
    func exportPNGWithPanel(selection: Bool = false) {
        canvasView?.commitText()
        let selectionOnly = selection && state.selectionCount > 0
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.png]
        panel.nameFieldStringValue = !selectionOnly ? "\(title.canvas).png"
            : state.isFrame ? "\(title.canvas) frame.png" : "\(title.canvas) selection.png"
        panel.canCreateDirectories = true
        let options = PNGExportOptionsView(dark: NSApp.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua)
        panel.accessoryView = options
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            let data = try session.pngData(options: options.options(selectionOnly: selectionOnly))
            try data.write(to: url)
        } catch {
            let alert = NSAlert()
            alert.messageText = selectionOnly ? "The selection couldn’t be exported." : "The canvas couldn’t be exported."
            alert.informativeText = error.localizedDescription
            alert.runModal()
        }
    }

    /// Edit › Copy as PNG: the selection (or the whole canvas) at 2x on the pasteboard.
    func copyAsPNG() {
        canvasView?.commitText()
        let dark = NSApp.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
        guard let data = try? session.pngData(options: PngOptions(
            selectionOnly: state.selectionCount > 0, scale: 2, background: true, dark: dark, embedScene: false)) else { return }
        let pb = NSPasteboard.general
        pb.clearContents()
        pb.setData(data, forType: .png)
        ownPasteboardChange = pb.changeCount
    }

    func logStats() {
        let s = session.stats()
        let text = String(
            format: "frames %llu  cpu avg %.2f p95 %.2f ms  |  input→submit avg %.1f p95 %.1f ms, input→display avg %.1f p95 %.1f ms (%llu samples)",
            s.frames, s.cpuAvgMs, s.cpuP95Ms, s.latencySubmitAvgMs, s.latencySubmitP95Ms,
            s.latencyDisplayAvgMs, s.latencyDisplayP95Ms, s.latencySamples)
        print("[stats] \(text)")
        note(text)
    }

    func note(_ text: String) {
        lastNote = text
        print("[opencanvas] \(text)")
    }

    func startIfBenchmarkRequested() {
        let args = CommandLine.arguments
        guard let i = args.firstIndex(of: "--bench") else { return }
        let output = args.count > i + 1 ? args[i + 1] : nil
        // Give the window a moment to settle on screen.
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.0) {
            self.runBenchmark(output: output, quitWhenDone: true)
        }
    }

    func runBenchmark(output: String?, quitWhenDone: Bool) {
        // The surface skips frames while the window is covered, so bring it to the front.
        NSApp.activate()
        NSApp.windows.first?.makeKeyAndOrderFront(nil)
        NSApp.windows.first?.orderFrontRegardless()
        bench = Benchmark(output: output, quitWhenDone: quitWhenDone)
        note("benchmark started")
    }

    // MARK: Frame loop (called by the view's display link)

    func tick(_ link: CADisplayLink, viewSize: CGSize) {
        refreshInterval = max(link.targetTimestamp - link.timestamp, 1.0 / 240)
        if var b = bench {
            let done = b.step(session: session, link: link, viewSize: viewSize)
            bench = done ? nil : b
            if done { finish(b) }
        }
        refresh()
        // Skip when input already drew this frame (see `inputArrived`).
        if session.needsRender(), CACurrentMediaTime() - lastRender > refreshInterval * 0.5 {
            render(target: link.targetTimestamp, timestamp: link.timestamp)
        }
        updateHUD()
    }

    /// Draws right away after pointer input instead of waiting for the next display-link tick,
    /// at most about once per refresh, so a stroke shows up one frame sooner.
    func inputArrived() {
        let now = CACurrentMediaTime()
        guard immediateRender, now - lastRender > refreshInterval * 0.75 else { return }
        render(target: now + refreshInterval, timestamp: now)
    }

    private func render(target: Double, timestamp: Double) {
        let report = session.render(now: CACurrentMediaTime(), targetTimestamp: target)
        if report.rendered {
            lastRender = CACurrentMediaTime()
            windowFrames += 1
            windowCPU += report.cpuMs
            bench?.recordFrame(report: report, timestamp: timestamp)
        } else if let error = report.error, error != "occluded" {
            print("[render] \(error)")
        }
    }

    private func updateHUD() {
        let now = CACurrentMediaTime()
        let elapsed = now - windowStart
        guard elapsed >= 0.25 else { return }
        let fps = Double(windowFrames) / elapsed
        let cpu = windowFrames > 0 ? windowCPU / Double(windowFrames) : 0
        let s = session.stats()
        guard showHUD || bench != nil else { return }
        hud.line1 = String(
            format: "%@  ·  %llu shapes  ·  zoom %.0f%%", adapter, session.elementCount(), session.zoom() * 100)
        hud.line2 = String(
            format: "%.0f fps  ·  render cpu %.2f ms  ·  pen latency (input→display) avg %.1f / p95 %.1f ms",
            fps, cpu, s.latencyDisplayAvgMs, s.latencyDisplayP95Ms)
        hud.line3 = lastNote
        windowStart = now
        windowFrames = 0
        windowCPU = 0
    }

    private func finish(_ b: Benchmark) {
        let text = b.report(adapter: adapter)
        print(text)
        if let path = b.output {
            try? text.write(toFile: path, atomically: true, encoding: .utf8)
        }
        note("benchmark done (see log)")
        session.setWaitForGpu(on: false)
        if b.quitWhenDone {
            Task {
                let pen = await runPenBenchmark()
                print(pen)
                if let path = b.output {
                    try? (text + pen).write(toFile: path, atomically: true, encoding: .utf8)
                }
                NSApp.terminate(nil)
            }
        }
    }

    /// Posts synthetic pen strokes (mouse down / drag every 8 ms / up) through the normal AppKit
    /// event path and reports input → display latency, on an empty canvas and over 10k rects.
    /// Measures the software path (event queue → Rust → vello → present); it can't see mouse
    /// hardware or display scan-out.
    func runPenBenchmark() async -> String {
        guard let window = NSApp.windows.first(where: { $0.contentView != nil }),
              let content = window.contentView else { return "pen benchmark: no window\n" }
        var lines = [String(format: "\nPen latency (synthetic events posted every 8 ms; clock skew CACurrentMediaTime−systemUptime = %.3f ms)",
                            (CACurrentMediaTime() - ProcessInfo.processInfo.systemUptime) * 1000)]
        let previousTool = tool
        tool = .pen
        let immediate = immediateRender
        for (background, drawOnInput) in [(UInt32(0), false), (0, true), (10_000, false), (10_000, true)] {
            immediateRender = drawOnInput
            session.clear()
            if background > 0 {
                _ = session.insertRandomRects(count: background, look: .clean)
                session.zoomToFit()
            }
            try? await Task.sleep(for: .milliseconds(300))
            session.resetStats()
            let size = content.bounds.size
            for stroke in 0..<12 {
                let y0 = size.height * (0.25 + 0.04 * Double(stroke))
                func post(_ type: NSEvent.EventType, _ i: Int) {
                    let t = Double(i) / 60
                    let p = CGPoint(x: size.width * (0.2 + 0.6 * t), y: y0 + sin(t * 12) * 30)
                    if let e = NSEvent.mouseEvent(
                        with: type, location: p, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                        windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)
                    {
                        NSApp.postEvent(e, atStart: false)
                    }
                }
                post(.leftMouseDown, 0)
                for i in 1...60 {
                    try? await Task.sleep(for: .milliseconds(8))
                    post(.leftMouseDragged, i)
                }
                post(.leftMouseUp, 60)
                try? await Task.sleep(for: .milliseconds(100))
            }
            let s = session.stats()
            lines.append(String(
                format: "  %@ background %5d rects: input→submit avg %5.1f p95 %5.1f ms   input→display (display-link target) avg %5.1f p95 %5.1f ms   (%llu frames)",
                drawOnInput ? "draw on input  " : "display link   ", background, s.latencySubmitAvgMs, s.latencySubmitP95Ms, s.latencyDisplayAvgMs, s.latencyDisplayP95Ms, s.latencySamples))
        }
        tool = previousTool
        immediateRender = immediate
        return lines.joined(separator: "\n") + "\n"
    }
}

/// A scripted pan over 1k and 10k rough rectangles, at zoom-to-fit and 100%, measured twice:
/// once as the app normally runs (display-link paced; frame interval shows dropped frames) and once
/// waiting for the GPU every frame (CPU + GPU cost of a frame).
struct Benchmark {
    let output: String?
    let quitWhenDone: Bool

    struct Phase {
        let count: UInt32
        let fit: Bool
        let waitGPU: Bool
    }

    static let framesPerPhase = 240
    static let warmup = 20

    var phases: [Phase] = {
        var p: [Phase] = []
        for count: UInt32 in [1_000, 10_000] {
            for fit in [true, false] {
                p.append(Phase(count: count, fit: fit, waitGPU: false))
                p.append(Phase(count: count, fit: fit, waitGPU: true))
            }
        }
        return p
    }()
    var index = 0
    var frame = -1
    var base = (x: 0.0, y: 0.0, zoom: 1.0)
    var intervals: [Double] = []
    var lastTimestamp: Double?
    var lines: [String] = []
    var refresh = 0.0

    init(output: String?, quitWhenDone: Bool) {
        self.output = output
        self.quitWhenDone = quitWhenDone
    }

    /// Advances the script; returns true when finished.
    mutating func step(session: CanvasSession, link: CADisplayLink, viewSize: CGSize) -> Bool {
        guard index < phases.count else { return true }
        let phase = phases[index]
        refresh = link.targetTimestamp - link.timestamp
        if frame == -1 {
            // Set up the phase.
            if index == 0 || phases[index - 1].count != phase.count {
                session.clear()
                _ = session.insertRandomRects(count: phase.count, look: .clean)
            }
            session.zoomToFit()
            if !phase.fit {
                session.magnify(factor: 1.0 / session.zoom(), x: viewSize.width / 2, y: viewSize.height / 2)
            }
            // Read back the view by probing: pan is relative, so remember a base via set_view.
            base = (Double(viewSize.width) / 2, Double(viewSize.height) / 2, session.zoom())
            session.setWaitForGpu(on: phase.waitGPU)
            session.resetStats()
            intervals = []
            lastTimestamp = nil
            frame = 0
        }
        // World is centred near the origin; pan in a slow ellipse around it.
        let t = Double(frame)
        session.setView(
            panX: base.x + sin(t * 0.05) * 200, panY: base.y + cos(t * 0.03) * 150, zoom: base.zoom)
        frame += 1
        if frame > Self.framesPerPhase + Self.warmup {
            lines.append(summary(phase: phase, stats: session.stats()))
            index += 1
            frame = -1
        }
        return index >= phases.count
    }

    mutating func recordFrame(report: FrameReport, timestamp: Double) {
        guard frame > Self.warmup else {
            lastTimestamp = timestamp
            return
        }
        if let last = lastTimestamp { intervals.append((timestamp - last) * 1000) }
        lastTimestamp = timestamp
    }

    private func summary(phase: Phase, stats s: FrameStats) -> String {
        let label = String(format: "%5dk %-8@ %@", phase.count / 1000, phase.fit ? "fit" : "100%", phase.waitGPU ? "gpu-wait" : "normal  ")
        if phase.waitGPU {
            return String(format: "%@  cpu+gpu frame avg %6.2f ms  p95 %6.2f ms   (build %.2f ms)", label, s.gpuAvgMs, s.gpuP95Ms, s.buildAvgMs)
        }
        let sorted = intervals.sorted()
        let avg = intervals.isEmpty ? 0 : intervals.reduce(0, +) / Double(intervals.count)
        let p95 = sorted.isEmpty ? 0 : sorted[min(sorted.count - 1, Int(Double(sorted.count) * 0.95))]
        let budget = refresh * 1000
        let dropped = intervals.filter { $0 > budget * 1.5 }.count
        return String(
            format: "%@  render() cpu avg %5.2f p95 %5.2f ms, drawable wait avg %5.2f ms   display interval avg %6.2f p95 %6.2f ms, %d/%d late",
            label, s.cpuAvgMs, s.cpuP95Ms, s.acquireAvgMs, avg, p95, dropped, intervals.count)
    }

    func report(adapter: String) -> String {
        let screen = NSScreen.main
        let header = String(
            format: "OpenCanvas pan benchmark — %@, display %@ @ %.0f Hz (frame budget %.2f ms), window %@ pt @ %.0fx\n",
            adapter, screen?.localizedName ?? "?", 1.0 / max(refresh, 0.001), refresh * 1000,
            NSStringFromSize(NSApp.windows.first?.contentView?.bounds.size ?? .zero),
            NSApp.windows.first?.backingScaleFactor ?? 0)
        return header + lines.joined(separator: "\n") + "\n"
    }
}
