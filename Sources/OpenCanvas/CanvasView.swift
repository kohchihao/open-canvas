import AppKit
import CoreText
import OpenCanvasCore
import QuartzCore
import SwiftUI

struct CanvasRepresentable: NSViewRepresentable {
    let model: CanvasModel

    func makeNSView(context: Context) -> CanvasNSView {
        let view = CanvasNSView(model: model)
        model.canvasView = view
        return view
    }

    func updateNSView(_ view: CanvasNSView, context: Context) {}
}

/// An NSView backed by a CAMetalLayer that Rust (wgpu + vello) renders into. It forwards input
/// to the session, sets the cursor, and hosts the text view while a text is being typed.
final class CanvasNSView: NSView, NSTextViewDelegate, NSMenuItemValidation {
    private let model: CanvasModel
    private let metalLayer = CAMetalLayer()
    private var attached = false
    private var link: CADisplayLink?
    private var spaceHeld = false
    private var panning: CGPoint?
    private var textView: CanvasTextView?
    private var textEdit: TextEditInfo?

    init(model: CanvasModel) {
        self.model = model
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .duringViewResize
        CanvasNSView.registerFont()
        registerForDraggedTypes([.fileURL, .png, .tiff])
    }

    // MARK: Dropping pictures

    /// Picture or scene data on a pasteboard: picture and .ocanvas files first, then PNG or TIFF data.
    static func imageData(on pb: NSPasteboard) -> [Data] {
        let urls = droppedFiles(on: pb)
        if !urls.isEmpty {
            return urls.compactMap { try? Data(contentsOf: $0) }
        }
        for type in [NSPasteboard.PasteboardType.png, .tiff] {
            if let d = pb.data(forType: type) { return [d] }
        }
        return []
    }

    /// A drawing on the pasteboard as text: Excalidraw's clipboard JSON (`excalidraw/clipboard`),
    /// an `.excalidraw`/`.ocanvas` document, or an editable SVG. Browsers write it as plain text;
    /// other text types are checked too in case a page puts it under its own type.
    static func pastedScene(on pb: NSPasteboard) -> String? {
        func scene(_ text: String) -> String? {
            let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard t.hasPrefix("{") || t.hasPrefix("<") else { return nil }
            guard t.contains("excalidraw") || t.contains("\"opencanvas\"") || t.contains("opencanvas-payload")
            else { return nil }
            return t
        }
        if let text = pb.string(forType: .string), let s = scene(text) { return s }
        for item in pb.pasteboardItems ?? [] {
            for type in item.types where type != .string && type != .png && type != .tiff {
                guard let data = item.data(forType: type), data.count < 64 << 20,
                      let text = String(data: data, encoding: .utf8), let s = scene(text) else { continue }
                return s
            }
        }
        return nil
    }

    static func hasImage(on pb: NSPasteboard) -> Bool {
        !droppedFiles(on: pb).isEmpty || pb.availableType(from: [.png, .tiff]) != nil
    }

    /// Files on a pasteboard the canvas takes (by extension; see `CanvasModel.importExtensions`).
    static func droppedFiles(on pb: NSPasteboard) -> [URL] {
        let urls = pb.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
        let ok = CanvasModel.dropExtensions
        return urls.filter { ok.contains($0.pathExtension.lowercased()) }
    }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        Self.hasImage(on: sender.draggingPasteboard) ? .copy : []
    }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        let p = convert(sender.draggingLocation, from: nil)
        var added = false
        for (i, data) in Self.imageData(on: sender.draggingPasteboard).enumerated() {
            added = model.insertDropped(data: data, at: CGPoint(x: p.x + Double(i) * 24, y: p.y + Double(i) * 24)) || added
        }
        return added
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func makeBackingLayer() -> CALayer { metalLayer }
    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    private var scale: CGFloat { window?.backingScaleFactor ?? 2 }

    /// Registers the bundled Inter (from the Rust core) so the text view matches the canvas.
    private static let registerFont: () -> Void = {
        var done = false
        return {
            guard !done else { return }
            done = true
            let url = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("OpenCanvas-Inter.ttf")
            try? Data(bundledFont()).write(to: url)
            CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
        }
    }()

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil else {
            link?.invalidate()
            link = nil
            return
        }
        window?.makeFirstResponder(self)
        window?.acceptsMouseMovedEvents = true
        metalLayer.contentsScale = scale
        attachIfNeeded()
        updateAppearance()
        if link == nil {
            let link = displayLink(target: self, selector: #selector(step(_:)))
            link.add(to: .main, forMode: .common)
            self.link = link
        }
    }

    private func attachIfNeeded() {
        guard !attached, bounds.width > 0, bounds.height > 0 else { return }
        let pointer = UInt64(UInt(bitPattern: Unmanaged.passUnretained(metalLayer).toOpaque()))
        do {
            model.adapter = try model.session.attachSurface(
                layerPtr: pointer, width: bounds.width, height: bounds.height, scale: scale)
            attached = true
            model.refresh()
        } catch {
            model.note("could not attach Metal layer: \(error)")
        }
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        if attached {
            model.session.resize(width: newSize.width, height: newSize.height, scale: scale)
        } else {
            attachIfNeeded()
        }
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        metalLayer.contentsScale = scale
        if attached {
            model.session.resize(width: bounds.width, height: bounds.height, scale: scale)
        }
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        updateAppearance()
    }

    private func updateAppearance() {
        let dark = effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
        model.dark = dark
        model.session.setDark(dark: dark)
        textView?.applyColor(model: model)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(
            rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect, .cursorUpdate], owner: self))
    }

    @objc private func step(_ link: CADisplayLink) {
        model.tick(link, viewSize: bounds.size)
    }

    // MARK: Pointer

    private func point(_ event: NSEvent) -> CGPoint {
        convert(event.locationInWindow, from: nil)
    }

    /// Tablet pens report real pressure; mouse and trackpad don't, so Rust simulates it.
    private func hasPressure(_ event: NSEvent) -> Bool {
        event.subtype == .tabletPoint
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        let p = point(event)
        if textView != nil {
            // A click outside the text being typed commits it and does nothing else.
            commitText()
            return
        }
        if spaceHeld {
            panning = p
            NSCursor.closedHand.set()
            return
        }
        let shift = event.modifierFlags.contains(.shift)
        switch model.tool {
        case .text:
            beginText(id: model.session.textAt(x: p.x, y: p.y), at: p, inShape: true)
            return
        case .select where event.clickCount == 2:
            // Into a group first; on a lone shape, a label.
            if model.session.enterGroup(x: p.x, y: p.y) {
                model.refresh()
                return
            }
            beginText(id: model.session.textAt(x: p.x, y: p.y), at: p, inShape: true)
            return
        default:
            break
        }
        model.session.setSnapBypass(on: event.modifierFlags.contains(.command))
        model.session.pointerDown(
            x: p.x, y: p.y, shift: shift, pressure: event.pressure, hasPressure: hasPressure(event),
            timestamp: event.timestamp)
        model.inputArrived()
        model.refresh()
    }

    override func mouseDragged(with event: NSEvent) {
        let p = point(event)
        if let last = panning {
            model.session.scroll(dx: p.x - last.x, dy: p.y - last.y)
            panning = p
            model.inputArrived()
            return
        }
        model.session.setSnapBypass(on: event.modifierFlags.contains(.command))
        model.session.pointerDrag(
            x: p.x, y: p.y, shift: event.modifierFlags.contains(.shift), pressure: event.pressure,
            timestamp: event.timestamp)
        model.inputArrived()
    }

    override func mouseUp(with event: NSEvent) {
        let p = point(event)
        if panning != nil {
            panning = nil
            updateCursor(at: p)
            return
        }
        model.session.setSnapBypass(on: event.modifierFlags.contains(.command))
        model.session.pointerUp(
            x: p.x, y: p.y, shift: event.modifierFlags.contains(.shift), pressure: event.pressure,
            timestamp: event.timestamp)
        model.inputArrived()
        model.refresh()
        updateCursor(at: p)
        // A new sticky note: type into it at once.
        if let id = model.session.takeTextRequest() {
            beginText(id: id, at: p, inShape: false)
        }
    }

    override func mouseExited(with event: NSEvent) {
        model.session.aim(x: -1e9, y: -1e9)  // nothing under a pointer that left the canvas
    }

    override func mouseMoved(with event: NSEvent) {
        let p = point(event)
        updateCursor(at: p)
        model.session.aim(x: p.x, y: p.y)  // Arrow/Line: outline the shape and its snap points
    }

    override func cursorUpdate(with event: NSEvent) {
        updateCursor(at: point(event))
    }

    private func updateCursor(at p: CGPoint) {
        if spaceHeld {
            (panning == nil ? NSCursor.openHand : NSCursor.closedHand).set()
            return
        }
        switch model.tool {
        case .select:
            switch model.session.hover(x: p.x, y: p.y) {
            case .handle(let handle, _):
                cursor(for: handle).set()
            case .shape, .canvas:
                NSCursor.arrow.set()
            }
        case .text:
            NSCursor.iBeam.set()
        default:
            NSCursor.crosshair.set()
        }
    }

    private func cursor(for handle: Handle) -> NSCursor {
        switch handle {
        case .n: .frameResize(position: .top, directions: .all)
        case .s: .frameResize(position: .bottom, directions: .all)
        case .e: .frameResize(position: .right, directions: .all)
        case .w: .frameResize(position: .left, directions: .all)
        case .ne: .frameResize(position: .topRight, directions: .all)
        case .nw: .frameResize(position: .topLeft, directions: .all)
        case .se: .frameResize(position: .bottomRight, directions: .all)
        case .sw: .frameResize(position: .bottomLeft, directions: .all)
        case .rotate: .crosshair
        case .start, .end: .crosshair
        case .mid: .openHand
        }
    }

    override func scrollWheel(with event: NSEvent) {
        let factor: CGFloat = event.hasPreciseScrollingDeltas ? 1 : 10
        if event.modifierFlags.contains(.command) {
            let p = point(event)
            model.session.magnify(factor: exp(event.scrollingDeltaY * factor * 0.002), x: p.x, y: p.y)
        } else {
            model.session.scroll(dx: event.scrollingDeltaX * factor, dy: event.scrollingDeltaY * factor)
        }
        moveTextViewWithCanvas()
    }

    override func magnify(with event: NSEvent) {
        let p = point(event)
        model.session.magnify(factor: 1 + event.magnification, x: p.x, y: p.y)
        moveTextViewWithCanvas()
    }

    // MARK: Keyboard (tool letters are menu key equivalents, see the Tools menu)

    override func keyDown(with event: NSEvent) {
        let flags = event.modifierFlags.intersection([.command, .control, .option])
        let shift = event.modifierFlags.contains(.shift)
        let step: Double = shift ? 10 : 1
        switch event.keyCode {
        case 49:  // Space: hold to pan
            if !event.isARepeat {
                spaceHeld = true
                NSCursor.openHand.set()
            }
        case 53:  // Escape
            model.perform { model.session.escape() }
        case 51, 117:  // Delete, Forward Delete
            model.perform { model.session.deleteSelection() }
        case 123: model.perform { model.session.nudge(dx: -step, dy: 0) }
        case 124: model.perform { model.session.nudge(dx: step, dy: 0) }
        case 125: model.perform { model.session.nudge(dx: 0, dy: step) }
        case 126: model.perform { model.session.nudge(dx: 0, dy: -step) }
        case 18 where shift && flags.isEmpty:  // ⇧1
            model.zoomToFit()
        default:
            super.keyDown(with: event)
        }
    }

    override func keyUp(with event: NSEvent) {
        if event.keyCode == 49 {
            spaceHeld = false
            panning = nil
            NSCursor.arrow.set()
        } else {
            super.keyUp(with: event)
        }
    }

    // MARK: Edit menu (standard selectors, so a text view gets them while typing)

    @objc func copy(_ sender: Any?) {
        _ = model.session.copy()
        model.ownPasteboardChange = NSPasteboard.general.changeCount
        model.refresh()
    }
    @objc func cut(_ sender: Any?) {
        model.ownPasteboardChange = NSPasteboard.general.changeCount
        model.perform { model.session.cut() }
    }
    @objc func paste(_ sender: Any?) { paste(from: .general) }

    /// A picture copied elsewhere comes in as an image, shapes copied in Excalidraw as shapes,
    /// shapes copied here as shapes.
    func paste(from pb: NSPasteboard) {
        if pb.changeCount != model.ownPasteboardChange || !model.state.canPaste {
            // Shapes copied in Excalidraw.
            if let text = Self.pastedScene(on: pb),
               model.insertDropped(data: Data(text.utf8), name: "the pasted drawing") { return }
            let pictures = Self.imageData(on: pb)
            if !pictures.isEmpty {
                for data in pictures { model.insertDropped(data: data) }
                return
            }
        }
        model.perform { model.session.paste() }
    }
    @objc func delete(_ sender: Any?) { model.perform { model.session.deleteSelection() } }
    @objc override func selectAll(_ sender: Any?) { model.perform { model.session.selectAll() } }

    @objc func duplicateSelection(_ sender: Any?) { model.perform { model.session.duplicate() } }
    @objc func copyAsPNG(_ sender: Any?) { model.copyAsPNG() }
    @objc func copyAsSVG(_ sender: Any?) { model.copyAsSVG() }
    @objc func groupSelection(_ sender: Any?) { model.perform { model.session.group() } }
    @objc func ungroupSelection(_ sender: Any?) { model.perform { model.session.ungroup() } }
    @objc func frameSelection(_ sender: Any?) { model.perform { model.session.frameSelection() } }
    @objc func removeFrame(_ sender: Any?) { model.perform { model.session.removeFrame() } }
    @objc func bringToFront(_ sender: Any?) { model.perform { model.session.arrange(order: .front) } }
    @objc func sendToBack(_ sender: Any?) { model.perform { model.session.arrange(order: .back) } }
    @objc func toggleLock(_ sender: Any?) { model.perform { model.session.toggleLock() } }
    @objc func exportSelectionPNG(_ sender: Any?) { model.exportPNGWithPanel(selection: true) }

    /// Right-click: selects the shape under the pointer, then offers what applies to it.
    override func menu(for event: NSEvent) -> NSMenu? {
        guard model.tool == .select, !model.editingText else { return nil }
        let p = point(event)
        model.session.selectForMenu(x: p.x, y: p.y)
        model.refresh()
        let menu = NSMenu()
        func add(_ title: String, _ action: Selector) {
            let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
            item.target = self
            menu.addItem(item)
        }
        if model.state.selectionCount > 0 {
            add("Cut", #selector(cut(_:)))
            add("Copy", #selector(copy(_:)))
        }
        if model.state.canPaste { add("Paste", #selector(paste(_:))) }
        if model.state.selectionCount > 0 {
            add("Duplicate", #selector(duplicateSelection(_:)))
            add("Delete", #selector(delete(_:)))
            menu.addItem(.separator())
            if model.state.canGroup { add("Group", #selector(groupSelection(_:))) }
            if model.state.canUngroup { add("Ungroup", #selector(ungroupSelection(_:))) }
            if model.state.canFrame { add("Frame Selection", #selector(frameSelection(_:))) }
            if model.state.canRemoveFrame { add("Remove Frame", #selector(removeFrame(_:))) }
            menu.addItem(.separator())
            add("Bring to Front", #selector(bringToFront(_:)))
            add("Send to Back", #selector(sendToBack(_:)))
            add(model.state.allLocked ? "Unlock" : "Lock", #selector(toggleLock(_:)))
            menu.addItem(.separator())
            add("Copy as PNG", #selector(copyAsPNG(_:)))
            add("Copy as SVG", #selector(copyAsSVG(_:)))
            add(model.state.isFrame ? "Export Frame as PNG…" : "Export Selection as PNG…", #selector(exportSelectionPNG(_:)))
        } else if model.state.shapeCount > 0 {
            if !menu.items.isEmpty { menu.addItem(.separator()) }
            add("Select All", #selector(selectAll(_:)))
            add("Copy Canvas as PNG", #selector(copyAsPNG(_:)))
        }
        return menu.items.isEmpty ? nil : menu
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(copy(_:)), #selector(cut(_:)), #selector(delete(_:)):
            return model.state.selectionCount > 0
        case #selector(paste(_:)):
            return model.state.canPaste || Self.hasImage(on: .general) || Self.pastedScene(on: .general) != nil
        case #selector(selectAll(_:)):
            return model.state.shapeCount > 0
        default:
            return true
        }
    }

    // MARK: Text

    private func beginText(id: String?, at p: CGPoint, inShape: Bool) {
        guard let info = model.session.beginText(id: id, x: p.x, y: p.y, inShape: inShape) else { return }
        let view = CanvasTextView(info: info)
        view.delegate = self
        view.onCommit = { [weak self] in self?.commitText() }
        view.applyColor(model: model)
        addSubview(view)
        textView = view
        textEdit = info
        layoutTextView()
        window?.makeFirstResponder(view)
        model.editingText = true
        model.refresh()
    }

    /// Ends typing (Escape, a click outside, a tool change). Empty text is removed.
    func commitText() {
        guard let view = textView else { return }
        let text = view.string
        textView = nil
        textEdit = nil
        view.removeFromSuperview()
        _ = model.session.commitText(text: text)
        model.editingText = false
        window?.makeFirstResponder(self)
        model.refresh()
    }

    func textDidChange(_ notification: Notification) {
        layoutTextView()
    }

    private func moveTextViewWithCanvas() {
        guard textView != nil else { return }
        // The text keeps its place on the canvas; simplest is to end typing when the view moves.
        commitText()
    }

    private func layoutTextView() {
        guard let view = textView, let info = textEdit else { return }
        let size = view.fittingTextSize()
        var origin = CGPoint(x: info.x, y: info.y)
        if info.centered {
            origin = CGPoint(x: info.x - size.width / 2, y: info.y - size.height / 2)
        }
        view.frame = CGRect(origin: origin, size: size)
    }
}

/// The native text view used to type a text on the canvas: Inter at the canvas size, no
/// background, grows with its content. Escape or ⌘Return commits.
final class CanvasTextView: NSTextView {
    var onCommit: (() -> Void)?
    private let info: TextEditInfo

    init(info: TextEditInfo) {
        self.info = info
        let storage = NSTextStorage()
        let layout = NSLayoutManager()
        storage.addLayoutManager(layout)
        let wraps = info.wrapWidth > 0
        let container = NSTextContainer(size: CGSize(width: wraps ? info.wrapWidth : .greatestFiniteMagnitude, height: .greatestFiniteMagnitude))
        container.widthTracksTextView = false
        container.lineFragmentPadding = 0
        layout.addTextContainer(container)
        super.init(frame: .zero, textContainer: container)
        drawsBackground = false
        isRichText = false
        allowsUndo = true
        isHorizontallyResizable = !wraps
        isVerticallyResizable = true
        textContainerInset = .zero
        focusRingType = .none
        let font = NSFont(name: "Inter", size: info.fontSize) ?? .systemFont(ofSize: info.fontSize)
        let para = NSMutableParagraphStyle()
        para.minimumLineHeight = info.fontSize * info.lineHeight
        para.maximumLineHeight = info.fontSize * info.lineHeight
        para.alignment = switch info.align {
        case .left: .left
        case .center: .center
        case .right: .right
        }
        // Centre glyphs in the taller line like parley does (half the extra leading above).
        let extra = info.fontSize * info.lineHeight - (font.ascender - font.descender)
        typingAttributes = [.font: font, .paragraphStyle: para, .baselineOffset: extra / 2]
        string = info.text
        textStorage?.setAttributes(typingAttributes, range: NSRange(location: 0, length: (string as NSString).length))
        insertionPointColor = .controlAccentColor
        setAccessibilityLabel("Text on canvas")
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override init(frame frameRect: NSRect, textContainer container: NSTextContainer?) {
        fatalError()
    }

    func applyColor(model: CanvasModel) {
        let color = NSColor(model.displayColor(info.color))
        textColor = color
        typingAttributes[.foregroundColor] = color
    }

    func fittingTextSize() -> CGSize {
        guard let layout = layoutManager, let container = textContainer else { return .zero }
        layout.ensureLayout(for: container)
        let used = layout.usedRect(for: container)
        let line = info.fontSize * info.lineHeight
        if info.wrapWidth > 0 { return CGSize(width: info.wrapWidth, height: max(ceil(used.height), line)) }
        return CGSize(width: max(ceil(used.width) + 2, info.fontSize), height: max(ceil(used.height), line))
    }

    override func keyDown(with event: NSEvent) {
        if event.keyCode == 53 || (event.keyCode == 36 && event.modifierFlags.contains(.command)) {
            onCommit?()
            return
        }
        super.keyDown(with: event)
    }
}
