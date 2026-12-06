import AppKit
import OpenCanvasCore
import QuartzCore
import SwiftUI

struct CanvasRepresentable: NSViewRepresentable {
    let model: CanvasModel

    func makeNSView(context: Context) -> CanvasNSView {
        CanvasNSView(model: model)
    }

    func updateNSView(_ view: CanvasNSView, context: Context) {}
}

/// An NSView backed by a CAMetalLayer that Rust (wgpu + vello) renders into.
final class CanvasNSView: NSView {
    private let model: CanvasModel
    private let metalLayer = CAMetalLayer()
    private var attached = false
    private var link: CADisplayLink?

    init(model: CanvasModel) {
        self.model = model
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .duringViewResize
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func makeBackingLayer() -> CALayer { metalLayer }
    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    private var scale: CGFloat { window?.backingScaleFactor ?? 2 }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil else {
            link?.invalidate()
            link = nil
            return
        }
        window?.makeFirstResponder(self)
        metalLayer.contentsScale = scale
        attachIfNeeded()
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

    @objc private func step(_ link: CADisplayLink) {
        model.tick(link, viewSize: bounds.size)
    }

    // MARK: Input

    private func point(_ event: NSEvent) -> CGPoint {
        convert(event.locationInWindow, from: nil)
    }

    /// Tablet pens report real pressure; mouse and trackpad don't, so Rust simulates it.
    private func hasPressure(_ event: NSEvent) -> Bool {
        event.subtype == .tabletPoint
    }

    override func mouseDown(with event: NSEvent) {
        let p = point(event)
        model.session.pointerDown(
            x: p.x, y: p.y, pressure: event.pressure, hasPressure: hasPressure(event), timestamp: event.timestamp)
    }

    override func mouseDragged(with event: NSEvent) {
        let p = point(event)
        model.session.pointerDrag(x: p.x, y: p.y, pressure: event.pressure, timestamp: event.timestamp)
    }

    override func mouseUp(with event: NSEvent) {
        let p = point(event)
        model.session.pointerUp(x: p.x, y: p.y, pressure: event.pressure, timestamp: event.timestamp)
    }

    override func scrollWheel(with event: NSEvent) {
        let factor: CGFloat = event.hasPreciseScrollingDeltas ? 1 : 10
        if event.modifierFlags.contains(.command) {
            let p = point(event)
            model.session.magnify(factor: exp(event.scrollingDeltaY * factor * 0.002), x: p.x, y: p.y)
        } else {
            model.session.scroll(dx: event.scrollingDeltaX * factor, dy: event.scrollingDeltaY * factor)
        }
    }

    override func magnify(with event: NSEvent) {
        let p = point(event)
        model.session.magnify(factor: 1 + event.magnification, x: p.x, y: p.y)
    }

    override func keyDown(with event: NSEvent) {
        switch event.charactersIgnoringModifiers?.lowercased() {
        case "p": model.tool = .pen
        case "r": model.tool = .rectangle
        case "h": model.tool = .hand
        default: super.keyDown(with: event)
        }
    }
}
