import AppKit
import OpenCanvasCore
import QuartzCore

struct HUDText {
    var line1 = "starting…"
    var line2 = ""
    var line3 = ""
}

/// Owns the Rust session, the HUD numbers and the scripted pan benchmark.
@Observable
final class CanvasModel {
    let session = CanvasSession()
    var hud = HUDText()
    var tool: Tool = .pen {
        didSet { session.setTool(tool: tool) }
    }
    var adapter = "?"

    // Rolling HUD window.
    private var windowStart = CACurrentMediaTime()
    private var windowFrames = 0
    private var windowCPU = 0.0
    private var lastNote = ""

    // Benchmark state.
    private var bench: Benchmark?

    init() {
        session.setTool(tool: tool)
    }

    // MARK: Commands

    func insertRandom(_ count: UInt32) {
        let ms = session.insertRandomRects(count: count)
        session.zoomToFit()
        note(String(format: "inserted %d rects in %.0f ms", count, ms))
    }

    func clear() {
        session.clear()
        session.resetStats()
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
        if var b = bench {
            let done = b.step(session: session, link: link, viewSize: viewSize)
            bench = done ? nil : b
            if done { finish(b) }
        }
        guard session.needsRender() else {
            updateHUD()
            return
        }
        let report = session.render(now: CACurrentMediaTime(), targetTimestamp: link.targetTimestamp)
        if report.rendered {
            windowFrames += 1
            windowCPU += report.cpuMs
            bench?.recordFrame(report: report, timestamp: link.timestamp)
        } else if let error = report.error, error != "occluded" {
            print("[render] \(error)")
        }
        updateHUD()
    }

    private func updateHUD() {
        let now = CACurrentMediaTime()
        let elapsed = now - windowStart
        guard elapsed >= 0.25 else { return }
        let fps = Double(windowFrames) / elapsed
        let cpu = windowFrames > 0 ? windowCPU / Double(windowFrames) : 0
        let s = session.stats()
        hud.line1 = String(
            format: "%@  ·  %llu elements  ·  zoom %.0f%%", adapter, session.elementCount(), session.zoom() * 100)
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
        for background: UInt32 in [0, 10_000] {
            session.clear()
            if background > 0 {
                _ = session.insertRandomRects(count: background)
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
                format: "  background %5d rects: input→submit avg %5.1f p95 %5.1f ms   input→display (display-link target) avg %5.1f p95 %5.1f ms   (%llu frames)",
                background, s.latencySubmitAvgMs, s.latencySubmitP95Ms, s.latencyDisplayAvgMs, s.latencyDisplayP95Ms, s.latencySamples))
        }
        tool = previousTool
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
                _ = session.insertRandomRects(count: phase.count)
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
