import AppKit
import OpenCanvasCore
import SwiftUI

/// Agents (Claude Code and others through `ocanvas mcp`) edit through the core's socket; the
/// app polls for their changes and shows the latest one in the inspector.
extension CanvasModel {
    func startAgents() {
        do {
            agentSocket = try session.startAgentServer()
        } catch {
            // Another OpenCanvas on this library already serves agents; this one still works.
            NSLog("OpenCanvas: agents not served: \(error)")
        }
        agentVersion = session.agentVersion()
        // Polled on a timer, not the display link: the window may be closed or showing a home page.
        let timer = Timer(timeInterval: 0.25, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.pollAgents() }
        }
        RunLoop.main.add(timer, forMode: .common)
    }

    /// Re-reads the library and the activity when an agent changed something.
    func pollAgents() {
        let v = session.agentVersion()
        guard v != agentVersion else { return }
        agentVersion = v
        let before = canvasId
        reloadLibrary()
        loadMissingImages()
        agentActivity = session.agentActivity()
        // An agent wrote to another canvas: the window shows it, so the person sees the change.
        if canvasId != before { showHome = false }
    }

    /// Brings the main window back after it was closed (SwiftUI keeps it, hidden).
    @discardableResult
    func showMainWindow() -> Bool {
        if let w = NSApp.windows.first(where: { $0.identifier?.rawValue == "main" }) {
            w.makeKeyAndOrderFront(nil)
            return true
        }
        openMainWindow?()
        return false
    }

    func undoAgentEdit() {
        canvasView?.commitText()
        perform { _ = session.undoAgentEdit() }
        agentActivity = session.agentActivity()
    }
}

/// The inspector's bottom card: the latest agent change on this canvas, Undo Edit, History.
struct AgentActivityCard: View {
    @Bindable var model: CanvasModel
    let palette: Palette
    @State private var showHistory = false

    var body: some View {
        if let latest = model.agentActivity.first {
            let p = palette
            VStack(alignment: .leading, spacing: Space.s) {
                HStack(spacing: Space.s) {
                    Image(systemName: "sparkles")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Color(hex: model.title.spaceColor))
                    Text(latest.label).font(Fonts.bodyBold).foregroundStyle(p.text).lineLimit(1)
                }
                TimelineView(.periodic(from: .now, by: 30)) { context in
                    Text("\(latest.summary) · \(Self.ago(latest.atMs, now: context.date))")
                        .font(Fonts.label)
                        .foregroundStyle(p.secondary)
                        .lineLimit(1)
                }
                HStack(spacing: Space.s) {
                    Button("Undo Edit") { model.undoAgentEdit() }
                        .disabled(!latest.canUndo)
                        .help(latest.canUndo ? "Undo \(latest.label)" : "Something changed since; use Edit › Undo")
                        .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .global) }) { ControlFrames.byLabel["Undo Edit"] = $0 }
                    Button("History") { showHistory.toggle() }
                        .help("Agent changes to this canvas since OpenCanvas started")
                        .popover(isPresented: $showHistory, arrowEdge: .leading) { history }
                }
                .controlSize(.small)
            }
            .padding(Space.m)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(p.field, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Agent activity")
        }
    }

    private var history: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            Text("Agent changes").font(Fonts.bodyBold)
            ForEach(Array(model.agentActivity.enumerated()), id: \.offset) { _, a in
                VStack(alignment: .leading, spacing: 2) {
                    Text(a.label).font(Fonts.body)
                    Text("\(a.summary) · \(Self.time(a.atMs))").font(Fonts.label).foregroundStyle(.secondary)
                }
            }
        }
        .padding(Space.m)
        .frame(width: 260, alignment: .leading)
    }

    static func ago(_ ms: Int64, now: Date) -> String {
        let s = now.timeIntervalSince1970 - Double(ms) / 1000
        if s < 60 { return "just now" }
        if s < 3600 { return "\(Int(s / 60)) min ago" }
        return time(ms)
    }

    static func time(_ ms: Int64) -> String {
        Date(timeIntervalSince1970: Double(ms) / 1000).formatted(date: .omitted, time: .shortened)
    }
}

/// One request on the agent socket, as `ocanvas` sends it (the self-test drives the real socket).
nonisolated func agentSocketCall(path: String, line: String) -> String? {
    let fd = socket(AF_UNIX, SOCK_STREAM, 0)
    guard fd >= 0 else { return nil }
    defer { close(fd) }
    var addr = sockaddr_un()
    addr.sun_family = sa_family_t(AF_UNIX)
    let bytes = Array(path.utf8)
    guard bytes.count < MemoryLayout.size(ofValue: addr.sun_path) else { return nil }
    withUnsafeMutableBytes(of: &addr.sun_path) { raw in
        for (i, b) in bytes.enumerated() { raw[i] = b }
    }
    let ok = withUnsafePointer(to: &addr) {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { connect(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size)) }
    }
    guard ok == 0 else { return nil }
    let out = Array((line + "\n").utf8)
    guard write(fd, out, out.count) == out.count else { return nil }
    var answer = [UInt8]()
    var buf = [UInt8](repeating: 0, count: 65536)
    while !answer.contains(10) {
        let n = read(fd, &buf, buf.count)
        if n <= 0 { break }
        answer += buf[0..<n]
    }
    return String(decoding: answer, as: UTF8.self)
}
