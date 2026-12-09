import AppKit
import OpenCanvasCore

/// `--selftest <dir>`: drives the real canvas view with synthetic mouse and key events (every
/// tool, text typing, styles, eraser, undo), exports the result in light and dark, writes a
/// report and quits, saving through the normal shutdown path.
/// `--selftest-verify <dir>`: run after a relaunch on the same store; reports what came back.
extension CanvasModel {
    func startSelfTestIfRequested() {
        let args = CommandLine.arguments
        if args.contains("--fullscreen") || args.contains("--fullscreen-cycle") {
            // For full-screen snapshots: enter full screen after launch (and leave it again).
            Task {
                await pause(600)
                canvasView?.window?.toggleFullScreen(nil)
                if args.contains("--fullscreen-cycle") {
                    await pause(2500)
                    canvasView?.window?.toggleFullScreen(nil)
                }
            }
        }
        if args.contains("--home") {
            // Snapshots: open the Space home after launch.
            Task {
                await pause(500)
                showSpaceHome()
            }
        }
        if let i = args.firstIndex(of: "--quit-after"), args.count > i + 1, let seconds = Double(args[i + 1]) {
            // Quits normally (state restoration included) after `seconds`.
            Task {
                try? await Task.sleep(for: .seconds(seconds))
                NSApp.terminate(nil)
            }
        }
        if let i = args.firstIndex(of: "--size"), args.count > i + 1 {
            // `--size WxH`: resize the window (points) after launch, for layout snapshots.
            let wh = args[i + 1].split(separator: "x").compactMap { Double($0) }
            if wh.count == 2 {
                Task {
                    await pause(400)
                    if let w = canvasView?.window {
                        w.setContentSize(CGSize(width: wh[0], height: wh[1]))
                    }
                }
            }
        }
        if let i = args.firstIndex(of: "--selftest"), args.count > i + 1 {
            let dir = args[i + 1]
            Task { await runSelfTest(dir: dir) }
        } else if let i = args.firstIndex(of: "--click"), args.count > i + 1 {
            // `--click x,y` (view points): a click with Select after launch, for snapshots.
            let xy = args[i + 1].split(separator: ",").compactMap { Double($0) }
            if xy.count == 2 {
                Task {
                    await pause(800)
                    await click(CGPoint(x: xy[0], y: xy[1]))
                }
            }
        } else if let i = args.firstIndex(of: "--selftest-verify"), args.count > i + 1 {
            let dir = args[i + 1]
            Task { await verifySelfTest(dir: dir) }
        }
    }

    private func pause(_ ms: Int = 60) async {
        try? await Task.sleep(for: .milliseconds(ms))
    }

    private func mouse(_ type: NSEvent.EventType, _ p: CGPoint, clicks: Int = 1, shift: Bool = false, command: Bool = false) -> NSEvent? {
        guard let view = canvasView, let window = view.window else { return nil }
        return NSEvent.mouseEvent(
            with: type, location: view.convert(p, to: nil),
            modifierFlags: NSEvent.ModifierFlags().union(shift ? .shift : []).union(command ? .command : []),
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
            eventNumber: 0, clickCount: clicks, pressure: 1)
    }

    private func drag(_ points: [CGPoint], shift: Bool = false, command: Bool = false) async {
        guard let view = canvasView, let first = points.first, let last = points.last else { return }
        if let e = mouse(.leftMouseDown, first, shift: shift, command: command) { view.mouseDown(with: e) }
        for p in points.dropFirst() {
            // Interpolate so moves arrive like real input.
            if let e = mouse(.leftMouseDragged, p, shift: shift, command: command) { view.mouseDragged(with: e) }
            await pause(8)
        }
        if let e = mouse(.leftMouseUp, last, shift: shift, command: command) { view.mouseUp(with: e) }
        await pause()
    }

    private func line(_ a: CGPoint, _ b: CGPoint, steps: Int = 8) -> [CGPoint] {
        (0...steps).map { i in
            let t = CGFloat(i) / CGFloat(steps)
            return CGPoint(x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t)
        }
    }

    private func click(_ p: CGPoint, clicks: Int = 1) async {
        guard let view = canvasView else { return }
        if let e = mouse(.leftMouseDown, p, clicks: clicks) { view.mouseDown(with: e) }
        if let e = mouse(.leftMouseUp, p, clicks: clicks) { view.mouseUp(with: e) }
        await pause()
    }

    private func type(_ text: String) async {
        guard let responder = canvasView?.window?.firstResponder as? NSTextView else {
            note("selftest: no text view to type into")
            return
        }
        responder.insertText(text, replacementRange: responder.selectedRange())
        await pause()
    }

    private func key(_ code: UInt16, _ chars: String) async {
        guard let window = canvasView?.window,
              let e = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, characters: chars, charactersIgnoringModifiers: chars,
                isARepeat: false, keyCode: code)
        else { return }
        window.firstResponder?.keyDown(with: e)
        await pause()
    }

    private func export(_ dir: String, _ name: String) {
        for dark in [false, true] {
            session.setDark(dark: dark)
            let path = "\(dir)/\(name)-\(dark ? "dark" : "light").png"
            _ = try? session.exportPng(path: path, scale: 2)
        }
        session.setDark(dark: self.dark)
    }

    /// Clicks the inspector option with this help text: a mouse down and up sent through the
    /// window, as a real click.
    private func pressInspector(_ label: String) async -> Bool {
        guard let window = canvasView?.window, let content = window.contentView,
              let r = ControlFrames.byLabel[label], r.width > 0 else { return false }
        let at = CGPoint(x: r.midX, y: content.bounds.height - r.midY)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            guard let e = NSEvent.mouseEvent(with: type, location: at, modifierFlags: [],
                                             timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                                             context: nil, eventNumber: 0, clickCount: 1, pressure: 1) else { return false }
            window.sendEvent(e)
            await pause(30)
        }
        await pause(120)
        refresh()
        return true
    }

    /// Dark pixels in a PNG of the selection, drawn with the app's own (cached) renderer.
    private func inkPixels() async -> Int {
        guard let data = try? session.pngData(options: PngOptions(selectionOnly: true, scale: 2, background: false, dark: false, embedScene: false)),
              let rep = NSBitmapImageRep(data: data) else { return -1 }
        var n = 0
        for x in 0..<rep.pixelsWide {
            for y in 0..<rep.pixelsHigh where (rep.colorAt(x: x, y: y)?.alphaComponent ?? 0) > 0.5 { n += 1 }
        }
        return n
    }

    /// True when a click at `p` (content coordinates, top left origin) lands in the SwiftUI
    /// content, not in the title bar or toolbar views above it.
    /// The view a click at `p` (content coordinates, top left origin) goes to.
    private func viewAt(_ p: CGPoint) -> NSView? {
        guard let window = canvasView?.window, let content = window.contentView, let frameView = content.superview
        else { return nil }
        let inWindow = CGPoint(x: p.x, y: content.bounds.height - p.y)
        return frameView.hitTest(frameView.convert(inWindow, from: nil))
    }

    /// True when a click at `p` lands on SwiftUI content itself: not the title bar or toolbar
    /// views, and not an AppKit view (canvas, drag area) under or over the SwiftUI control.
    private func reachesContent(_ p: CGPoint) -> Bool {
        guard let hit = viewAt(p), let content = canvasView?.window?.contentView else { return false }
        var chain: [String] = []
        var v: NSView? = hit
        while let cur = v, chain.count < 8 { chain.append("\(Swift.type(of: cur)) \(cur.frame)"); v = cur.superview }
        note("selftest: hit at \(p): \(chain.joined(separator: " < "))")
        return hit === content
    }

    func runSelfTest(dir: String) async {
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        await pause(800)
        var log: [String] = []
        func check(_ ok: Bool, _ what: String) {
            log.append("\(ok ? "PASS" : "FAIL")  \(what)")
        }
        // `--selftest-fullscreen`: the same checks in full screen.
        if CommandLine.arguments.contains("--selftest-fullscreen") {
            canvasView?.window?.toggleFullScreen(nil)
            await pause(2500)
            check(canvasView?.window?.styleMask.contains(.fullScreen) == true && fullScreen, "running in full screen")
        }
        // The drawing part uses M1's layout: no sidebar (it is checked at the end). Snapping is
        // off for it (set on the session only, so the app's saved preference is untouched).
        session.setSnap(on: false)
        showSidebar = false
        await pause(700)
        let start = session.elementCount()

        // Every key equivalent in the menu bar is used once (⇧⌘H once opened the HUD instead
        // of All Canvases).
        var seen: [String: String] = [:]
        var clashes: [String] = []
        func walk(_ menu: NSMenu) {
            // (no update: the items are current once the menu bar is built)
            for item in menu.items {
                if let sub = item.submenu { walk(sub) }
                guard !item.keyEquivalent.isEmpty, !item.isAlternate else { continue }
                let mods = item.keyEquivalentModifierMask.intersection([.command, .option, .control, .shift, .function])
                var key = item.keyEquivalent
                var m = mods
                if key != key.lowercased() { key = key.lowercased(); m.insert(.shift) }
                let id = "\(m.rawValue)-\(key)"
                if let other = seen[id], other != item.title { clashes.append("\(other) / \(item.title)") } else { seen[id] = item.title }
            }
        }
        if let main = NSApp.mainMenu { walk(main) }
        check(clashes.isEmpty && seen.count > 20, "no two menu items share a shortcut (\(seen.count) shortcuts\(clashes.isEmpty ? "" : "; clashes: " + clashes.joined(separator: ", ")))")
        check(AppFlags.debugMenu == (NSApp.mainMenu?.item(withTitle: "Debug") != nil), "the Debug menu shows only with --debug")

        // The toolbar row sits in the window's title area: a click there must reach the tools.
        let f = toolCapsuleFrame
        check(f.width > 0 && reachesContent(CGPoint(x: f.minX + 4 + 32 * 2.5, y: f.midY)),
              "clicks on the tool capsule in the title area reach it (not the title bar)")
        let w = canvasView?.bounds.width ?? 0
        check(reachesContent(CGPoint(x: w - Space.panelWidth - Space.panelInset - Space.xl - 20, y: 26))
              && reachesContent(CGPoint(x: w - Space.panelInset - Space.s - 14, y: Space.panelInset + 22)),
              "clicks on Export and on Hide Inspector reach them")
        let h = canvasView?.bounds.height ?? 0
        check(reachesContent(CGPoint(x: Space.xl + 4 + 32 + 48 + 16, y: h - Space.xl - 18))
              && reachesContent(CGPoint(x: Space.xl + 4 + 16, y: h - Space.xl - 18)),
              "clicks on Zoom In and Zoom Out reach them")
        // Hide and show the inspector through the View menu item and through ⌃⌘I; when hidden,
        // the Show Inspector capsule (right end of the toolbar row) must take clicks.
        func inspectorItem() -> NSMenuItem? {
            NSApp.mainMenu?.items.compactMap(\.submenu).flatMap(\.items)
                .first { $0.title == "Hide Inspector" || $0.title == "Show Inspector" }
        }
        func menuToggle() async {
            if let item = inspectorItem(), let menu = item.menu {
                menu.update()
                menu.performActionForItem(at: menu.index(of: item))
            }
            await pause(700)
        }
        func keyToggle() async {
            if let e = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [.command, .control],
                                        timestamp: ProcessInfo.processInfo.systemUptime,
                                        windowNumber: canvasView?.window?.windowNumber ?? 0, context: nil,
                                        characters: "i", charactersIgnoringModifiers: "i", isARepeat: false, keyCode: 34) {
                _ = NSApp.mainMenu?.performKeyEquivalent(with: e)
            }
            await pause(700)
        }
        let showAt = CGPoint(x: w - Space.xl - Space.xs - 16, y: 26)
        await menuToggle()
        check(!showInspector && reachesContent(showAt), "View › Hide Inspector hides it; Show Inspector takes clicks")
        await menuToggle()
        check(showInspector, "View › Show Inspector brings it back")
        await keyToggle()
        let hiddenByKey = !showInspector
        await keyToggle()
        check(hiddenByKey && showInspector, "⌃⌘I hides and shows the inspector")
        if let close = canvasView?.window?.standardWindowButton(.closeButton), let sup = close.superview {
            let r = sup.convert(close.frame, to: nil)
            note("selftest: close button centre y from top = \((canvasView?.window?.contentView?.bounds.height ?? 0) - r.midY)")
        }

        tool = .rectangle
        await drag(line(CGPoint(x: 160, y: 200), CGPoint(x: 360, y: 320)))
        check(session.elementCount() == start + 1 && tool == .select && state.selectionCount == 1, "rectangle drawn, selected, back to Select")
        tool = .ellipse
        await drag(line(CGPoint(x: 520, y: 200), CGPoint(x: 700, y: 320)))
        tool = .diamond
        await drag(line(CGPoint(x: 340, y: 420), CGPoint(x: 520, y: 540)))
        tool = .arrow
        await drag(line(CGPoint(x: 370, y: 260), CGPoint(x: 510, y: 260)))
        tool = .line
        await drag(line(CGPoint(x: 430, y: 330), CGPoint(x: 430, y: 410)))
        tool = .pen
        await drag((0...30).map { i in
            let t = CGFloat(i) / 30
            return CGPoint(x: 600 + t * 160, y: 470 + sin(t * 9) * 24)
        })
        check(session.elementCount() == start + 6 && tool == .pen, "ellipse, diamond, arrow, line, pen drawn; pen stays on")

        // Text inside the rectangle (Text tool on a shape centres the text on it).
        tool = .text
        await click(CGPoint(x: 260, y: 260))
        check(editingText, "text tool opens a text view")
        await type("Client")
        await key(53, "\u{1b}")
        check(!editingText && session.elementCount() == start + 7, "Escape commits the text")
        // Double-click empty canvas with Select starts a free text.
        tool = .select
        await click(CGPoint(x: 160, y: 600), clicks: 2)
        await type("Notes for later")
        await click(CGPoint(x: 800, y: 650))
        check(session.elementCount() == start + 8, "double-click adds a text, a click outside commits it")

        // Style the rectangle: click its edge, hachure fill in sand, indigo stroke.
        await click(CGPoint(x: 160, y: 230))
        // "Client" was typed into the rectangle, so it is its label: the click takes both.
        check(state.selectionCount == 2, "click selects a shape, with the label typed into it (\(state.selectionCount))")
        perform { session.setFillColor(hex: "#f6e2a4") }
        perform { session.setFillStyle(fill: .hachure) }
        perform { session.setStrokeColor(hex: "#5a63d8") }
        check(state.fillStyle == .hachure && state.stroke == "#5a63d8", "inspector changes apply to the selection")
        // Sketchy ellipse with a mint solid fill, moved a bit to the right.
        await click(CGPoint(x: 610, y: 200))
        perform { session.setLook(look: .sketchy) }
        perform { session.setFillColor(hex: "#d4ecdd") }
        await drag(line(CGPoint(x: 673.6, y: 217.6), CGPoint(x: 713.6, y: 217.6)))
        check(state.undoLabel == "Move", "dragging a shape moves it (undo label \(state.undoLabel ?? "-"))")
        // Double-click inside the moved ellipse: the label is centred on it.
        await click(CGPoint(x: 650, y: 260), clicks: 2)
        await type("Server")
        await key(53, "\u{1b}")
        // Dashed diamond.
        await click(CGPoint(x: 430, y: 420))
        perform { session.setDash(dash: .dashed) }
        // Eraser over the vertical line, then undo and redo it.
        tool = .eraser
        let before = session.elementCount()
        await drag(line(CGPoint(x: 400, y: 370), CGPoint(x: 460, y: 370)))
        check(session.elementCount() == before - 1, "eraser deletes the line")
        undo()
        check(session.elementCount() == before, "undo brings it back")
        redo()
        check(session.elementCount() == before - 1, "redo erases it again")
        tool = .select
        // Duplicate the diamond with ⌘D and nudge the copy.
        await click(CGPoint(x: 430, y: 420))
        perform { session.duplicate() }
        await key(124, "")
        check(session.elementCount() == before, "duplicate adds a copy")
        perform { _ = session.undo() }
        perform { _ = session.undo() }
        check(session.elementCount() == before - 1, "undo removes the copy")
        perform { session.escape() }

        export(dir, "selftest")
        log.append("shapes \(session.elementCount())")

        // M2: the sidebar, canvases and Spaces.
        showSidebar = true
        await pause(1200)  // after the slide-in
        check(reachesContent(CGPoint(x: Space.panelInset + Space.panelWidth - Space.s - 14, y: Space.panelInset + 22)),
              "Hide Sidebar takes clicks")
        let first = canvasId, shapes = session.elementCount()
        newCanvas()
        check(canvasId != first && session.elementCount() == 0 && canvases.count == 2, "New Canvas opens an empty canvas, listed in the sidebar")
        let panel = Space.panelWidth + Space.panelInset
        check(abs(session.camera()[0] - (panel + (w - 2 * panel) / 2)) < 1, "a new canvas is centred between the sidebar and the inspector")
        renameCanvas(canvasId, "Second")
        check(title.canvas == "Second" && canvases.contains { $0.name == "Second" }, "renaming a canvas updates the title and the list")
        await connectorChecks(dir, check)
        openCanvas(first)
        check(canvasId == first && session.elementCount() == shapes, "switching back shows the first canvas's shapes")
        newSpace()
        check(spaces.count == 2 && spaceId != spaces[0].id && session.elementCount() == 0 && canvases.count == 1,
              "New Space opens with one empty canvas")
        openSpace(at: 0)
        showSpaceHome()
        await pause(1500)
        let thumbs = canvases.compactMap { thumbnails[$0.id] }.count
        check(showHome && canvases.count == 2 && thumbs == 2, "All Canvases shows both canvases as cards with pictures (\(thumbs))")
        openCanvas(first)
        check(!showHome && canvasId == first, "clicking a card opens its canvas")
        // Reorder by drag (the drop handler's call) and ↑ ↓ in the list.
        let order = canvases.map(\.id)
        moveCanvas(order[1], onto: order[0])
        let moved = canvases.map(\.id) == [order[1], order[0]]
        openCanvas(canvases[0].id)
        openAdjacentCanvas(1)
        let down = canvasId == canvases[1].id
        openAdjacentCanvas(-1)
        check(moved && down && canvasId == canvases[0].id, "dragging a row reorders canvases; ↓ ↑ open the next and previous")
        openCanvas(first)
        setSpaceIcon(spaceId, "🧭")
        let iconSet = currentSpace?.icon == "🧭"
        setSpaceIcon(spaceId, "star.fill")
        check(iconSet && currentSpace?.icon == "star.fill" && SpaceIcons.all.count > 50 && EmojiCatalog.search("compass").contains("🧭"),
              "Space icons: emoji and SF Symbols are saved; emoji search finds compass")
        setSpaceIcon(spaceId, "")
        setFocusMode(true)
        await pause(700)
        let hAll = canvasView?.bounds.height ?? 0
        check(focusMode && !showSidebar && !showInspector
              && reachesContent(CGPoint(x: w - Space.xl - 40, y: hAll - Space.xl - 18)),
              "Focus Mode hides both panels; Show Panels takes clicks")
        setFocusMode(false)
        await pause(700)
        check(!focusMode && showSidebar && showInspector, "Show Panels brings both back")
        pager.slideAdjacent(1, model: self)
        await pause(200)
        // Mid-slide the neighbour page is in and the canvas has not switched yet.
        let midOK = pager.neighborID == spaces[1].id && spaceId == spaces[0].id
        await pause(600)
        check(midOK && spaceId == spaces[1].id && pager.offset == 0 && pager.neighborID == nil,
              "a swipe slides to the next Space, switches near the end and lands at rest")
        openSpace(at: 0)
        check(canvasId == first && session.elementCount() == shapes, "⌃1 goes back to the first Space and its last canvas")
        await pause(300)
        export(dir, "sidebar")
        await agentChecks(check, dir: dir)
        // Closing the window keeps the app (and the agent socket) running; reopening brings it back.
        let window = canvasView?.window
        window?.performClose(nil)
        await pause(600)
        let closed = window?.isVisible == false
        let served = agentSocket.flatMap { agentSocketCall(path: $0, line: #"{"v":1,"id":7,"method":"hello","params":{}}"#) }?.contains("\"protocol\":1") == true
        // What a Dock click sends (SwiftUI's app delegate passes it on to ours).
        _ = NSApp.delegate?.applicationShouldHandleReopen?(NSApp, hasVisibleWindows: false)
        await pause(1000)
        check(closed && served && canvasView?.window?.isVisible == true && session.elementCount() == shapes,
              "closing the window keeps the app serving agents; the Dock icon brings the window back (closed \(closed), served \(served), back \(canvasView?.window?.isVisible == true), \(session.elementCount()) of \(shapes) shapes)")
        let report = log.joined(separator: "\n") + "\n"
        try? report.write(toFile: "\(dir)/selftest.txt", atomically: true, encoding: .utf8)
        print(report)
        await pause(300)
        NSApp.terminate(nil)
    }

    /// An agent draws through the real socket: one labelled step, the inspector card, Undo Edit, ⌘Z.
    private func agentChecks(_ check: (Bool, String) -> Void, dir: String) async {
        guard let path = agentSocket else {
            check(false, "the app serves agents on a socket")
            return
        }
        let before = session.elementCount()
        let add = #"{"v":1,"id":1,"client":"claude-code","method":"add_elements","params":{"elements":[{"type":"rectangle","ref":"a","x":-400,"y":-300,"label":"Agent"},{"type":"ellipse","ref":"b","x":-100,"y":-300},{"type":"arrow","start":{"ref":"a"},"end":{"ref":"b"}}]}}"#
        let call = { (line: String) async -> String in
            await Task.detached { agentSocketCall(path: path, line: line) ?? "" }.value
        }
        let answer = await call(add)
        await pause(400)
        check(answer.contains("\"ids\"") && session.elementCount() == before + 4
              && state.undoLabel == "Added by Claude Code" && agentActivity.first?.label == "Added by Claude Code",
              "an agent adds a labelled box, an ellipse and a bound arrow through the socket as one step (\(state.undoLabel ?? "-"))")
        // The window's chrome (the canvas itself is a Metal layer and comes out empty).
        if let content = canvasView?.window?.contentView, let rep = content.bitmapImageRepForCachingDisplay(in: content.bounds) {
            content.cacheDisplay(in: content.bounds, to: rep)
            try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: "\(dir)/agent-card.png"))
        }
        let pressed = await pressInspector("Undo Edit")
        check(pressed && session.elementCount() == before && agentActivity.first?.canUndo == false,
              "the inspector card's Undo Edit takes the agent's edit back")
        let bad = await call(#"{"v":1,"id":2,"method":"add_elements","params":{"elements":[{"type":"blob"}]}}"#)
        check(bad.contains("invalid_params") && bad.contains("elements[0].type"), "a bad agent request gets a clear error")
        let again = await call(add)
        let refs = (try? JSONSerialization.jsonObject(with: Data(again.utf8)) as? [String: Any])
            .flatMap { $0["result"] as? [String: Any] }.flatMap { $0["refs"] as? [String: String] } ?? [:]
        let a = refs["a"] ?? "", b = refs["b"] ?? ""
        _ = await call(##"{"v":1,"id":3,"client":"claude-code","method":"update_elements","params":{"updates":[{"id":"\##(a)","y":-200,"fill":"#ffec99"}]}}"##)
        await pause(300)
        let changed = state.undoLabel == "Changed by Claude Code" && agentActivity.first?.summary == "Changed 1 shape"
        _ = await call(#"{"v":1,"id":4,"client":"claude-code","method":"delete_elements","params":{"ids":["\#(b)"]}}"#)
        await pause(300)
        check(changed && state.undoLabel == "Deleted by Claude Code" && session.elementCount() == before + 3 && agentActivity.count >= 4,
              "an agent's change and delete are their own labelled steps, listed in History (\(agentActivity.count))")
        undo(); undo(); undo()
        check(session.elementCount() == before, "⌘Z undoes an agent's whole edit, one call at a time")
        // Labels: wrapped in their box, re-fitted when it narrows, read back on the box, deleted with it.
        let boxed = await call(#"{"v":1,"id":5,"client":"claude-code","method":"add_elements","params":{"elements":[{"type":"rectangle","ref":"a","x":-400,"y":-300,"width":300,"label":"oc-model: elements, undo history"}]}}"#)
        let box = (try? JSONSerialization.jsonObject(with: Data(boxed.utf8)) as? [String: Any])
            .flatMap { $0["result"] as? [String: Any] }.flatMap { $0["refs"] as? [String: String] }?["a"] ?? ""
        _ = await call(##"{"v":1,"id":6,"client":"claude-code","method":"update_elements","params":{"updates":[{"id":"\##(box)","width":140,"height":100}]}}"##)
        let read = await call(#"{"v":1,"id":7,"method":"get_canvas","params":{}}"#)
        let els = (try? JSONSerialization.jsonObject(with: Data(read.utf8)) as? [String: Any])
            .flatMap { $0["result"] as? [String: Any] }.flatMap { $0["elements"] as? [[String: Any]] } ?? []
        let mine = els.first { ($0["id"] as? String) == box }
        let labelId = mine?["label_id"] as? String ?? ""
        let shot = (try? session.pngData(options: PngOptions(selectionOnly: false, scale: 1, background: false, dark: false, embedScene: false))) != nil
        _ = await call(##"{"v":1,"id":8,"client":"claude-code","method":"delete_elements","params":{"ids":["\##(box)"]}}"##)
        await pause(300)
        check(mine?["label"] as? String == "oc-model: elements, undo history" && !labelId.isEmpty
              && !els.contains { ($0["id"] as? String) == labelId } && shot && session.elementCount() == before,
              "an agent's box label reads back on the box, re-fits when it narrows, and goes with the box")
        undo(); undo(); undo()
        // An elbow arrow from A to C goes around B, which sits between them.
        let routed = await call(#"{"v":1,"id":9,"client":"claude-code","method":"add_elements","params":{"elements":[{"type":"rectangle","ref":"a","x":-600,"y":-300,"width":100,"height":60},{"type":"rectangle","ref":"b","x":-400,"y":-320,"width":100,"height":100},{"type":"rectangle","ref":"c","x":-200,"y":-300,"width":100,"height":60},{"type":"arrow","ref":"l","arrow_type":"elbow","start":{"ref":"a"},"end":{"ref":"c"}}]}}"#)
        let lineId = (try? JSONSerialization.jsonObject(with: Data(routed.utf8)) as? [String: Any])
            .flatMap { $0["result"] as? [String: Any] }.flatMap { $0["refs"] as? [String: String] }?["l"] ?? ""
        let all = await call(#"{"v":1,"id":10,"method":"get_canvas","params":{}}"#)
        let shapes = (try? JSONSerialization.jsonObject(with: Data(all.utf8)) as? [String: Any])
            .flatMap { $0["result"] as? [String: Any] }.flatMap { $0["elements"] as? [[String: Any]] } ?? []
        let pts = (shapes.first { ($0["id"] as? String) == lineId }?["points"] as? [[Double]]) ?? []
        let inB = { (p: [Double]) in p[0] > -400 && p[0] < -300 && p[1] > -320 && p[1] < -220 }
        let clear = pts.count >= 4 && zip(pts, pts.dropFirst()).allSatisfy { a, b in
            (0...20).allSatisfy { i in
                let t = Double(i) / 20
                return !inB([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t])
            }
        }
        check(clear, "an elbow arrow goes around a shape in its way (\(pts.count) points)")
        undo()
    }

    /// Connectors on the (empty) second canvas: bind, follow a moved shape, undo, elbow.
    private func connectorChecks(_ dir: String, _ check: (Bool, String) -> Void) async {
        tool = .rectangle
        await drag(line(CGPoint(x: 200, y: 200), CGPoint(x: 320, y: 300)))
        tool = .rectangle
        await drag(line(CGPoint(x: 500, y: 350), CGPoint(x: 620, y: 450)))
        tool = .arrow
        await drag(line(CGPoint(x: 260, y: 250), CGPoint(x: 495, y: 400)))
        let drawn = session.connectorPoints()
        check(session.boundEnds() == 2, "an arrow drawn from one shape to near another binds both ends (\(session.boundEnds()))")
        // Move the second shape up by its top edge: the arrow's end follows in the same step.
        await drag(line(CGPoint(x: 560, y: 350), CGPoint(x: 560, y: 250)))
        let moved = session.connectorPoints()
        check(state.undoLabel == "Move" && moved.count == 4 && drawn.count == 4 && moved[3] < drawn[3] - 50,
              "moving a shape moves the arrow bound to it (\(drawn) → \(moved), \(session.elementCount()) shapes, \(state.undoLabel ?? "-"))")
        undo()
        check(session.connectorPoints() == drawn, "undo puts the shape and the arrow back")
        let cam = session.camera()
        await click(CGPoint(x: (drawn[0] + drawn[2]) / 2 * cam[2] + cam[0], y: (drawn[1] + drawn[3]) / 2 * cam[2] + cam[1]))
        perform { session.setArrowType(arrowType: .elbow) }
        let elbow = session.connectorPoints()
        let pts = stride(from: 0, to: elbow.count - 1, by: 2).map { CGPoint(x: elbow[$0], y: elbow[$0 + 1]) }
        let square = zip(pts, pts.dropFirst()).allSatisfy { abs($0.x - $1.x) < 0.01 || abs($0.y - $1.y) < 0.01 }
        check(state.hasArrowType && state.arrowType == .elbow && pts.count >= 3 && square && session.boundEnds() == 2,
              "Arrow type Elbow routes the arrow at right angles, still bound (\(pts.count) points)")
        // Arrowheads: End or Both (an arrow never has none), pressed in the inspector on this
        // existing arrow both ways; the drawing must change too, not only the state (Marcus, 8 Dec:
        // the cached drawing kept its old heads).
        check(state.hasArrowheads && state.arrowheads == .end, "a new arrow has one head, at its end")
        let oneHead = await inkPixels()
        let pressedBoth = await pressInspector("Heads at both ends")
        let twoHeads = await inkPixels()
        check(pressedBoth && state.arrowheads == .both && state.undoLabel == "Change Arrowheads"
              && session.connectorPoints() == elbow && twoHeads > oneHead + 20,
              "Arrowheads › Both in the inspector draws a head at each end of an existing arrow (ink \(oneHead) → \(twoHeads), \(state.undoLabel ?? "-"))")
        let pressedEnd = await pressInspector("Head at the end")
        let backToOne = await inkPixels()
        check(pressedEnd && state.arrowheads == .end && abs(backToOne - oneHead) <= 2,
              "Arrowheads › End in the inspector takes the start head off again (ink \(twoHeads) → \(backToOne), want \(oneHead))")
        undo()
        let undone = await inkPixels()
        check(state.arrowheads == .both && abs(undone - twoHeads) <= 2, "undo puts the second head back (ink \(undone), want \(twoHeads))")
        perform { session.escape() }
        // With nothing selected it sets the next arrow's heads: back to one for the pictures below.
        perform { session.setArrowheads(heads: .end) }
        // An elbow arrow drawn from a shape's bottom edge leaves downwards, even toward a shape
        // below and to the side (Marcus, 7 Dec): down, across, down into the top.
        tool = .rectangle
        await drag(line(CGPoint(x: 700, y: 140), CGPoint(x: 860, y: 220)))
        let ba = session.selectionBounds()
        tool = .rectangle
        await drag(line(CGPoint(x: 880, y: 340), CGPoint(x: 1160, y: 420)))
        let bb = session.selectionBounds()
        let vc = session.camera()
        let view = { (x: Double, y: Double) in CGPoint(x: x * vc[2] + vc[0], y: y * vc[2] + vc[1]) }
        let (midA, midB) = ((ba[0] + ba[2]) / 2, (bb[0] + bb[2]) / 2)
        tool = .arrow
        // Pressed and let go a little off the middles of the sides: both ends snap onto them.
        await drag(line(view(midA + 7, ba[3] + 6), view(midB - 8, bb[1] - 5)))
        perform { session.setArrowType(arrowType: .elbow) }
        let down = session.connectorPoints()
        let dp = stride(from: 0, to: down.count - 1, by: 2).map { CGPoint(x: down[$0], y: down[$0 + 1]) }
        let snapped = dp.count >= 2 && abs(dp[0].x - midA) < 0.01 && abs(dp[dp.count - 1].x - midB) < 0.01
        check(snapped, "arrow ends let go near the middle of a side snap onto it (\(dp.first?.x ?? 0), want \(midA); \(dp.last?.x ?? 0), want \(midB))")
        let leavesDown = dp.count >= 4 && abs(dp[0].x - dp[1].x) < 0.01 && dp[1].y > dp[0].y
        let entersDown = dp.count >= 4 && abs(dp[dp.count - 1].x - dp[dp.count - 2].x) < 0.01 && dp[dp.count - 1].y > dp[dp.count - 2].y
        check(leavesDown && entersDown && session.boundEnds() >= 2,
              "an elbow arrow drawn from a shape's bottom edge leaves it downwards and enters the shape below from the top (\(dp.map { "(\(Int($0.x)),\(Int($0.y)))" }.joined(separator: " ")))")
        // Marcus's whole picture: a second box beside the first, its arrow from its bottom middle
        // into the same top middle; the two meet at one point and cross at one height.
        tool = .rectangle
        await drag(line(CGPoint(x: 1180, y: 140), CGPoint(x: 1340, y: 220)))
        let bc = session.selectionBounds()
        let midC = (bc[0] + bc[2]) / 2
        tool = .arrow
        await drag(line(view(midC - 6, bc[3] + 7), view(midB + 9, bb[1] - 6)))
        perform { session.setArrowType(arrowType: .elbow) }
        let down2 = session.connectorPoints()
        let dq = stride(from: 0, to: down2.count - 1, by: 2).map { CGPoint(x: down2[$0], y: down2[$0 + 1]) }
        let same = { (a: CGPoint?, b: CGPoint?) in a != nil && b != nil && abs(a!.x - b!.x) < 0.01 && abs(a!.y - b!.y) < 0.01 }
        let shape2 = dq.count == 4 && abs(dq[0].x - midC) < 0.01 && abs(dq[0].x - dq[1].x) < 0.01 && dq[1].y > dq[0].y
            && abs(dq[2].x - dq[3].x) < 0.01 && dq[3].y > dq[2].y
        check(shape2 && same(dq.last, dp.last) && dp.count == 4 && abs(dq[1].y - dp[1].y) < 0.01,
              "two boxes into one (Marcus's picture): both arrows leave their box's bottom middle, meet at the top middle below, and cross at one height (\(dq.map { "(\(Int($0.x)),\(Int($0.y)))" }.joined(separator: " ")))")
        perform { session.escape() }
        export(dir, "elbow-bottom")
        for _ in 0..<7 { undo() }  // 2 arrow types, 2 arrows, 3 boxes: the canvas is as it was
        // Snap to grid: a sloppy rectangle lands on the 20 pt grid; ⌘ (bypass) leaves it as drawn.
        session.setSnap(on: true)
        tool = .rectangle
        await drag(line(CGPoint(x: 203, y: 507), CGPoint(x: 297, y: 583)))
        let b = session.selectionBounds()
        let onGrid = b.count == 4 && b.allSatisfy { abs($0 / 20 - ($0 / 20).rounded()) < 0.001 }
        tool = .rectangle
        await drag(line(CGPoint(x: 403, y: 507), CGPoint(x: 497, y: 583)), command: true)
        let free = session.selectionBounds()
        session.setSnap(on: snapToGrid)
        check(onGrid && free.count == 4 && free[2] - free[0] > 93 && free[2] - free[0] < 95 && snapToGrid,
              "snap to grid (on by default) puts a drawn shape on the 20 pt grid; ⌘ draws freely (\(b), \(free), \(snapToGrid))")
        // Export Selection: only the selected (free) rectangle, tight bounds + 20 pt padding, 2x,
        // transparent corners; the whole canvas is larger.
        let sel = try? session.pngData(options: PngOptions(selectionOnly: true, scale: 2, background: false, dark: false, embedScene: false))
        let all = try? session.pngData(options: PngOptions(selectionOnly: false, scale: 2, background: true, dark: false, embedScene: false))
        let rep = sel.flatMap { NSBitmapImageRep(data: $0) }
        let whole = all.flatMap { NSBitmapImageRep(data: $0) }
        let w = free.count == 4 ? Int(((free[2] - free[0] + 40) * 2).rounded(.up)) : 0
        let corner = rep?.colorAt(x: 1, y: 1)?.alphaComponent ?? 1
        check(rep != nil && abs((rep?.pixelsWide ?? 0) - w) <= 10 && corner < 0.01 && (whole?.pixelsWide ?? 0) > (rep?.pixelsWide ?? 0),
              "Export Selection as PNG draws only the selection, tight, transparent (\(rep?.pixelsWide ?? 0) px, want \(w))")
        if let sel { try? sel.write(to: URL(fileURLWithPath: "\(dir)/selection.png")) }
        // Images: a 64×32 PNG (red left half, blue right) is added, drawn and exported.
        let pic = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 64, pixelsHigh: 32, bitsPerSample: 8,
                                   samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
                                   bytesPerRow: 0, bitsPerPixel: 0)!
        for x in 0..<64 { for y in 0..<32 { pic.setColor(x < 32 ? NSColor(deviceRed: 1, green: 0, blue: 0, alpha: 1) : NSColor(deviceRed: 0, green: 0, blue: 1, alpha: 1), atX: x, y: y) } }
        let before = session.elementCount()
        let added = insertImage(data: pic.representation(using: .png, properties: [:])!, at: CGPoint(x: 700, y: 560))
        let shotData = try? session.pngData(options: PngOptions(selectionOnly: true, scale: 1, background: false, dark: false, embedScene: false))
        if let shotData { try? shotData.write(to: URL(fileURLWithPath: "\(dir)/image.png")) }
        let shot = shotData.flatMap { NSBitmapImageRep(data: $0) }
        let mid = shot.map { $0.pixelsHigh / 2 } ?? 0
        let left = shot?.colorAt(x: (shot?.pixelsWide ?? 0) / 2 - 12, y: mid)
        let right = shot?.colorAt(x: (shot?.pixelsWide ?? 0) / 2 + 12, y: mid)
        check(added && session.elementCount() == before + 1 && session.missingImages().isEmpty && state.title == "Image"
              && (left?.redComponent ?? 0) > 0.9 && (right?.blueComponent ?? 0) > 0.9,
              "an image is added, selected, drawn and exported with its pixels (\(added) \(session.elementCount() - before) \(session.missingImages()) \(state.title) \(String(describing: left)) \(String(describing: right)) \(shot?.pixelsWide ?? 0))")
        perform { session.escape() }
        // Groups: ⌘G, a click on one member selects all; a double-click enters; ⇧⌘G undoes it.
        perform { session.selectAll() }
        let n = state.selectionCount
        perform { session.group() }
        perform { session.escape() }
        // On the first rectangle's left border, wherever the view has it (the window takes the
        // saved size, which can settle after the shapes were drawn).
        let edge = firstRectangleLeftEdge() ?? CGPoint(x: 200, y: 250)
        await click(edge)
        let grouped = state.selectionCount == n && state.canUngroup
        await click(edge, clicks: 2)
        let inner = state.selectionCount == 1
        perform { session.escape() }
        perform { session.ungroup() }
        await click(edge)
        check(n == 6 && grouped && inner && state.selectionCount == 1 && state.undoLabel == "Ungroup",
              "Group: a click selects the whole group, a double-click one member; Ungroup splits it (\(n) \(grouped) \(inner) \(state.selectionCount) \(state.undoLabel ?? "-"))")
        // Sticky note: a click places a note and opens its text at once; Escape keeps the words.
        let notes = session.elementCount()
        tool = .sticky
        await click(CGPoint(x: 840, y: 250))
        let typing = editingText
        await type("Ship the connectors")
        await key(53, "\u{1b}")
        check(typing && !editingText && session.elementCount() == notes + 1 && state.title == "Sticky Note" && state.hasFill,
              "a sticky note is placed by a click and typed into straight away")
        perform { session.escape() }
        // Frames: a frame drawn around the note holds it; Export Frame as PNG is exactly the frame.
        let shapes = session.elementCount()
        tool = .frame
        await drag(line(CGPoint(x: 712, y: 112), CGPoint(x: 968, y: 388)))
        let fb = session.selectionBounds()
        let framePNG = (try? session.pngData(options: PngOptions(selectionOnly: true, scale: 2, background: true, dark: false, embedScene: false)))
            .flatMap { NSBitmapImageRep(data: $0) }
        let fw = fb.count == 4 ? Int(((fb[2] - fb[0]) * 2).rounded()) : -1
        if let framePNG { try? framePNG.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: "\(dir)/frame.png")) }
        check(session.elementCount() == shapes + 1 && state.title == "Frame" && state.isFrame && !state.canFrame
              && abs((framePNG?.pixelsWide ?? 0) - fw) <= 2 && session.framedShapes() == 1,
              "a frame drawn around a note holds it; Export Frame as PNG is the frame's area (\(framePNG?.pixelsWide ?? 0) px, want \(fw), \(session.framedShapes()) inside)")
        perform { session.escape() }
        // Object menu: between the app's menus, with Group, Arrange, Align, Distribute and Lock.
        let object = NSApp.mainMenu?.items.first { $0.title == "Object" }?.submenu
        let titles = object?.items.map(\.title) ?? []
        let arrange = object?.item(withTitle: "Arrange")?.submenu?.items.map(\.keyEquivalent) ?? []
        let editTitles = NSApp.mainMenu?.items.first { $0.title == "Edit" }?.submenu?.items.map(\.title) ?? []
        perform { session.selectAll() }
        perform { session.toggleLock() }
        let locked = state.allLocked && state.undoLabel == "Lock"
        undo()
        perform { session.escape() }
        check(["Group", "Ungroup", "Frame Selection", "Remove Frame", "Arrange", "Align", "Distribute", "Lock"].allSatisfy(titles.contains)
              && arrange == ["]", "]", "[", "["] && !editTitles.contains("Group") && locked,
              "Object menu holds Group, Frame, Arrange (⌘] ⌘[), Align, Distribute and Lock (⌘L) (\(titles), \(arrange))")
        // SVG: the whole canvas as well-formed SVG with the picture embedded and the frame clipped.
        let svg = session.svgData(options: SvgOptions(selectionOnly: false, background: true, dark: false, embedScene: false))
        try? Data(svg.utf8).write(to: URL(fileURLWithPath: "\(dir)/canvas.svg"))
        let xml = try? XMLDocument(xmlString: svg, options: [])
        check(xml?.rootElement()?.name == "svg" && svg.contains("<image") && svg.contains("data:image/png;base64,")
              && svg.contains("clip-path") && svg.components(separatedBy: "<path").count > 8,
              "Export as SVG writes well-formed SVG with shapes, text outlines, the picture and the clipped frame (\(svg.count) bytes)")
        // A PNG exported Editable carries its shapes: dropping it back adds them as shapes.
        let count = session.elementCount()
        let editable = try? session.pngData(options: PngOptions(selectionOnly: false, scale: 1, background: true, dark: false, embedScene: true))
        let carried = editable.map { session.sceneInPng(png: $0) != nil } ?? false
        let dropped = editable.map { insertDropped(data: $0, at: CGPoint(x: 500, y: 400)) } ?? false
        check(carried && dropped && session.elementCount() == count * 2 && state.selectionCount == count && state.undoLabel == "Paste",
              "a PNG exported Editable drops back in as \(session.elementCount() - count) editable shapes (want \(count))")
        undo()
        // Editable SVG and PNG carry the drawing twice: for OpenCanvas (lossless) and for Excalidraw.
        let esvg = Data(session.svgData(options: SvgOptions(selectionOnly: false, background: true, dark: false, embedScene: true)).utf8)
        try? esvg.write(to: URL(fileURLWithPath: "\(dir)/editable.svg"))
        let ours = session.sceneInPng(png: esvg) != nil
        let theirs = session.convertExcalidraw(bytes: esvg)
        let pngTheirs = editable.flatMap { session.convertExcalidraw(bytes: $0) }
        let svgXML = (try? XMLDocument(data: esvg, options: [])) != nil
        let before3 = session.elementCount()
        let droppedSVG = insertDropped(data: esvg, at: CGPoint(x: 500, y: 400))
        check(ours && svgXML && theirs?.shapes == count + 1 && pngTheirs?.shapes == count + 1
              && droppedSVG && session.elementCount() == before3 + count,
              "an SVG exported Editable reopens in OpenCanvas and carries an Excalidraw scene (PNG too) (\(theirs?.shapes ?? 0), \(pngTheirs?.shapes ?? 0), want \(count + 1))")
        undo()
        // .ocanvas: the canvas round-trips through a file into a new canvas, pictures included.
        let doc = session.sceneJson(selectionOnly: false)
        let here = canvasId
        let imported = try? session.importScene(name: "Imported", text: doc)
        reloadLibrary()
        refresh()
        loadMissingImages()
        let importedCount = session.elementCount()
        let pictures = session.missingImages().isEmpty
        check(imported != nil && canvasId == imported && importedCount == count && pictures && title.canvas == "Imported",
              "Import… opens an .ocanvas file as a new canvas with all \(importedCount) shapes and the picture (want \(count))")
        openCanvas(here)
        if let imported { archiveCanvas(imported) }
        // Excalidraw: the canvas goes out as .excalidraw and comes back in as the same shapes.
        let exc = session.excalidrawData(selectionOnly: false)
        let excURL = URL(fileURLWithPath: "\(dir)/canvas.excalidraw")
        try? Data(exc.utf8).write(to: excURL)
        try? Data(session.sceneJson(selectionOnly: false).utf8).write(to: URL(fileURLWithPath: "\(dir)/canvas.ocanvas"))
        // Files with these extensions can be picked in Import… and dropped (their type is one we accept).
        let filter = ExtensionFilter(Self.importExtensions)
        let files = ["canvas.excalidraw", "canvas.ocanvas", "editable.svg", "selection.png"].map { URL(fileURLWithPath: "\(dir)/\($0)") }
        let pb = NSPasteboard(name: NSPasteboard.Name("opencanvas-selftest-drop"))
        pb.clearContents()
        pb.writeObjects(files as [NSURL])
        let droppable = CanvasNSView.droppedFiles(on: pb).count
        pb.releaseGlobally()
        check(files.allSatisfy { filter.panel(NSOpenPanel(), shouldEnable: $0) } && droppable == files.count
              && !filter.panel(NSOpenPanel(), shouldEnable: URL(fileURLWithPath: "\(dir)/selftest.txt")),
              "Import… enables and drop takes .excalidraw, .ocanvas, .svg and .png files (\(droppable) of \(files.count) droppable)")
        let parsed = (try? JSONSerialization.jsonObject(with: Data(exc.utf8))) as? [String: Any]
        let converted = session.convertExcalidraw(bytes: Data(exc.utf8))
        let stickies: UInt64 = 1
        let before2 = session.elementCount()
        let droppedExc = insertDropped(data: Data(exc.utf8), at: CGPoint(x: 500, y: 400))
        check(parsed?["type"] as? String == "excalidraw" && (parsed?["files"] as? [String: Any])?.count == 1
              && converted?.skipped.isEmpty == true && converted?.shapes == count + stickies
              && droppedExc && session.elementCount() == before2 + count + stickies,
              "Export as Excalidraw File… writes a file that comes back as the same shapes (\(converted?.shapes ?? 0), want \(count + stickies), skipped \(converted?.skipped ?? []))")
        undo()
        // ⌘V of shapes copied in Excalidraw: its clipboard JSON arrives as plain text, and Paste
        // must be enabled for it even with nothing copied here.
        var clip = parsed ?? [:]
        clip["type"] = "excalidraw/clipboard"
        for key in ["version", "source", "appState"] { clip.removeValue(forKey: key) }
        let clipText = (try? JSONSerialization.data(withJSONObject: clip)).map { String(decoding: $0, as: UTF8.self) } ?? ""
        let cpb = NSPasteboard(name: NSPasteboard.Name("opencanvas-selftest-paste"))
        cpb.clearContents()
        cpb.setString("\n" + clipText, forType: .string)
        let found = CanvasNSView.pastedScene(on: cpb) != nil
        let before4 = session.elementCount()
        canvasView?.paste(from: cpb)
        let pasted = session.elementCount() - before4
        cpb.releaseGlobally()
        check(found && pasted == count + stickies,
              "⌘V of shapes copied in Excalidraw adds them (\(pasted), want \(count + stickies))")
        undo()
        // Real Excalidraw output (crates/oc-ffi/tests/fixtures, from Marcus): what excalidraw.com puts
        // on the clipboard, pasted with ⌘V, and a file it saved, opened with Import….
        // $OC_FIXTURES, or crates/oc-ffi/tests/fixtures under the working folder (the app carries
        // no build paths).
        let fixtures = ProcessInfo.processInfo.environment["OC_FIXTURES"].map { URL(fileURLWithPath: $0) }
            ?? URL(fileURLWithPath: FileManager.default.currentDirectoryPath).appendingPathComponent("crates/oc-ffi/tests/fixtures")
        if let realClip = try? String(contentsOf: fixtures.appendingPathComponent("clipboard.json"), encoding: .utf8) {
            cpb.clearContents()
            cpb.setString(realClip, forType: .string)
            let before5 = session.elementCount()
            canvasView?.paste(from: cpb)
            let realPasted = session.elementCount() - before5
            cpb.releaseGlobally()
            check(realPasted == 49, "⌘V of a real excalidraw.com copy adds all its shapes (\(realPasted), want 49)")
            undo()
        } else {
            check(false, "the Excalidraw fixtures are at \(fixtures.path) (set OC_FIXTURES to crates/oc-ffi/tests/fixtures)")
        }
        let realFile = fixtures.appendingPathComponent("mezastar.excalidraw")
        let here2 = canvasId
        importFile(at: realFile)
        let realCount = session.elementCount()
        let realCanvas = canvasId
        check(realCanvas != here2 && realCount == 79 && title.canvas == "mezastar",
              "Import… opens a real Excalidraw file as a new canvas with all its shapes (\(realCount), want 79)")
        openCanvas(here2)
        if realCanvas != here2 { archiveCanvas(realCanvas) }
        perform { session.escape() }
        export(dir, "connectors")
    }

    /// The middle of the first rectangle's left side, in view points.
    private func firstRectangleLeftEdge() -> CGPoint? {
        guard let doc = (try? JSONSerialization.jsonObject(with: Data(session.sceneJson(selectionOnly: false).utf8))) as? [String: Any],
              let els = doc["elements"] as? [[String: Any]],
              let r = els.first(where: { ($0["kind"] as? [String: Any])?["type"] as? String == "rectangle" }),
              let x = r["x"] as? Double, let y = r["y"] as? Double, let h = r["height"] as? Double else { return nil }
        let cam = session.camera()
        return CGPoint(x: x * cam[2] + cam[0], y: (y + h / 2) * cam[2] + cam[1])
    }

    func verifySelfTest(dir: String) async {
        await pause(800)
        export(dir, "reopened")
        var bound = "-"
        if let second = canvases.first(where: { $0.name == "Second" }) {
            let back = canvasId
            openCanvas(second.id)
            let missing = session.missingImages().count
            refresh()
            bound = "\(session.boundEnds()), images to decode \(missing) → \(session.missingImages().count)"
            openCanvas(back)
            // The All Canvases card shows the picture itself (red and blue), not a grey box.
            var red = false
            if let card = await thumbnail(second, dark: false), let tiff = card.tiffRepresentation,
               let rep = NSBitmapImageRep(data: tiff) {
                try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: "\(dir)/card-second.png"))
                for x in stride(from: 0, to: rep.pixelsWide, by: 2) {
                    for y in stride(from: 0, to: rep.pixelsHigh, by: 2) {
                        if let c = rep.colorAt(x: x, y: y)?.usingColorSpace(.sRGB),
                           c.redComponent > 0.9, c.greenComponent < 0.2, c.blueComponent < 0.2 { red = true }
                    }
                }
            }
            bound += ", card shows the picture \(red)"
        }
        let line = "reopened: \(session.elementCount()) shapes, zoom \(Int(session.zoom() * 100))%, bound ends on Second \(bound)\n"
        let path = "\(dir)/selftest.txt"
        let old = (try? String(contentsOfFile: path, encoding: .utf8)) ?? ""
        try? (old + line).write(toFile: path, atomically: true, encoding: .utf8)
        print(line)
        NSApp.terminate(nil)
    }
}
