import AppKit
import OpenCanvasCore
import SwiftUI

// Adapted from OpenBoard's SpacePager.swift, SpaceTheme.swift and SpaceBar.swift
// (https://github.com/igorsyrbu/openboard), MIT License, Copyright (c) 2026 igorsyrbu and
// OpenBoard contributors. Changes: pages are OpenCanvas Spaces; the theme is the Space colour's
// tint; clicks and ⌃1–9 switch at once (only swipes slide); no "+" page.

/// Slides the sidebar from one Space's page to the next: a two-finger swipe in the sidebar drags
/// the pages and the Space colour under the fingers. The model's current Space is the page at
/// `offset`; the neighbour page sits one sidebar width to its left or right.
///
/// The canvas switches Spaces near the end of a slide, when the page has only a few points left to
/// travel; the pages keep their own anchor until the slide has settled, so nothing jumps.
@Observable
final class SpacePager {
    /// Horizontal shift of the current page, in points.
    private(set) var offset: CGFloat = 0
    /// The Space page beside the current one while a swipe or slide is under way.
    private(set) var neighborID: String?
    /// Which side the neighbour sits on: +1 right, -1 left.
    private(set) var neighborSide: CGFloat = 1
    /// The Space the pages are anchored on during a slide, while the model may already show the target.
    private(set) var anchorID: String?
    @ObservationIgnored var width: CGFloat = 248

    func currentID(model: CanvasModel) -> String {
        anchorID ?? model.spaceId
    }

    /// How far the theme has blended from the current Space toward the neighbour, 0 to 1.
    var progress: Double {
        guard neighborID != nil, width > 0 else { return 0 }
        return Double(min(1, abs(offset) / width))
    }

    /// Pages trail the fingers on a short spring, so large jumps between events become motion.
    static let follow = Animation.interactiveSpring(response: 0.24, dampingFraction: 0.92)
    /// Release and snap-back take a set time however fast the fingers moved; the more of the page
    /// is left to travel, the longer.
    static func slideDuration(remaining fraction: CGFloat) -> Double {
        0.32 + 0.25 * Double(min(max(fraction, 0), 1))
    }

    static func slide(duration: Double) -> Animation {
        .timingCurve(0.3, 0.55, 0.25, 1, duration: duration)
    }

    private enum Phase { case idle, undecided, horizontal, vertical }
    @ObservationIgnored private var phase = Phase.idle
    @ObservationIgnored private var travel = CGSize.zero
    @ObservationIgnored private var fingers: CGFloat = 0
    @ObservationIgnored private var velocity: CGFloat = 0
    @ObservationIgnored private var swallowsMomentum = false
    @ObservationIgnored private var generation = 0
    /// The Space a running slide will switch to when it comes to rest.
    @ObservationIgnored private var pendingTarget: String?

    /// The Space `step` places away, if there is one.
    func adjacentID(_ step: Int, model: CanvasModel) -> String? {
        let ids = model.spaces.map(\.id)
        guard let index = ids.firstIndex(of: pendingTarget ?? currentID(model: model)) else { return nil }
        let next = index + step
        return ids.indices.contains(next) ? ids[next] : nil
    }

    /// Puts the pages in a given state without animation (self-test and snapshots).
    func pose(neighbor: String?, side: CGFloat, offset: CGFloat) {
        withoutAnimation {
            setNeighbor(neighbor, side: side)
            self.offset = offset
        }
    }

    /// Slides to the Space `step` away, as a released swipe would (self-test).
    func slideAdjacent(_ step: Int, model: CanvasModel) {
        guard let id = adjacentID(step, model: model) else { return }
        finishPending(model: model)
        withoutAnimation {
            setNeighbor(id, side: step > 0 ? 1 : -1)
            offset = 0
        }
        slide(to: id, model: model, duration: 0.42)
    }

    // MARK: Trackpad

    /// Takes a scroll event from the sidebar's window. Returns `true` when the swipe used it, so the
    /// scroll view under the pointer doesn't scroll too. Only gestures that start over the sidebar count.
    func handle(_ event: NSEvent, inside: Bool, model: CanvasModel) -> Bool {
        guard event.hasPreciseScrollingDeltas else { return false }
        if !event.momentumPhase.isEmpty {
            let swallows = swallowsMomentum
            if event.momentumPhase.contains(.ended) || event.momentumPhase.contains(.cancelled) {
                swallowsMomentum = false
            }
            return swallows
        }
        // Finger motion, whatever the natural scrolling setting.
        let dx = event.isDirectionInvertedFromDevice ? event.scrollingDeltaX : -event.scrollingDeltaX
        if event.phase.contains(.began) || event.phase.contains(.mayBegin) {
            phase = inside && model.spaces.count > 1 ? .undecided : .idle
            travel = .zero
            swallowsMomentum = false
            return false
        }
        if event.phase.contains(.changed) {
            switch phase {
            case .undecided:
                travel.width += dx
                travel.height += event.scrollingDeltaY
                guard abs(travel.width) + abs(travel.height) >= 6 else { return false }
                if abs(travel.width) > abs(travel.height) * 1.5 {
                    phase = .horizontal
                    begin(model: model)
                    drag(to: travel.width, model: model)
                    return true
                }
                phase = .vertical
                return false
            case .horizontal:
                velocity = velocity * 0.5 + dx * 0.5
                drag(to: fingers + dx, model: model)
                return true
            case .idle, .vertical:
                return false
            }
        }
        if event.phase.contains(.ended) || event.phase.contains(.cancelled) {
            let wasHorizontal = phase == .horizontal
            phase = .idle
            guard wasHorizontal else { return false }
            swallowsMomentum = true
            finish(cancelled: event.phase.contains(.cancelled), model: model)
            return true
        }
        return false
    }

    /// Lands a slide still under way, so a new swipe starts from a page at rest.
    private func begin(model: CanvasModel) {
        finishPending(model: model)
        generation += 1
        withoutAnimation {
            offset = 0
            setNeighbor(nil, side: neighborSide)
        }
        fingers = 0
        velocity = 0
    }

    /// Follows the fingers. Past the first or last Space the page gives way with resistance.
    private func drag(to newFingers: CGFloat, model: CanvasModel) {
        fingers = newFingers
        let side: CGFloat = fingers < 0 ? 1 : -1
        let neighbor = fingers == 0 ? nil : adjacentID(Int(side), model: model)
        let target = neighbor == nil
            ? (fingers < 0 ? -rubberBand(-fingers) : rubberBand(fingers))
            : (fingers < 0 ? -resisted(-fingers) : resisted(fingers))
        withoutAnimation { setNeighbor(neighbor, side: side) }
        withAnimation(Self.follow) { offset = target }
    }

    /// One to one for the first part of the way, then the page gives way, so the release always
    /// has a good part of the slide left to show.
    private func resisted(_ distance: CGFloat) -> CGFloat {
        let free = width * 0.45
        let distance = min(distance, width)
        return distance <= free ? distance : free + (distance - free) * 0.4
    }

    private func rubberBand(_ distance: CGFloat) -> CGFloat {
        let limit = width * 0.12
        return limit * (1 - 1 / (distance / limit * 0.55 + 1))
    }

    private func finish(cancelled: Bool, model: CanvasModel) {
        let flicked = abs(velocity) > 4 && (velocity < 0) == (offset < 0)
        let passed = abs(offset) > width * 0.3
        if !cancelled, let target = neighborID, passed || flicked {
            slide(to: target, model: model, duration: Self.slideDuration(remaining: 1 - abs(offset) / max(1, width)))
        } else {
            snapBack()
        }
    }

    /// Glides the neighbour into place. The canvas switches when the page is almost there; the
    /// pages hand over once the slide has settled.
    private func slide(to target: String, model: CanvasModel, duration: Double) {
        if anchorID == nil {
            let current = currentID(model: model)
            withoutAnimation { anchorID = current }
        }
        pendingTarget = target
        generation += 1
        let sliding = generation
        withAnimation(Self.slide(duration: duration)) {
            offset = -neighborSide * width
        }
        after(duration * 0.78, generation: sliding) {
            guard self.pendingTarget == target else { return }
            self.withoutAnimation { model.openSpace(target) }
        }
        after(duration + 0.02, generation: sliding) {
            self.finishPending(model: model)
        }
    }

    private func snapBack() {
        generation += 1
        let settling = generation
        let duration = Self.slideDuration(remaining: abs(offset) / max(1, width))
        withAnimation(Self.slide(duration: duration)) { offset = 0 }
        after(duration + 0.02, generation: settling) {
            self.withoutAnimation { self.setNeighbor(nil, side: self.neighborSide) }
        }
    }

    /// Switches to the Space a slide was heading for, with the pages at rest on it.
    func finishPending(model: CanvasModel) {
        guard let target = pendingTarget else { return }
        pendingTarget = nil
        generation += 1
        withoutAnimation {
            if model.spaceId != target { model.openSpace(target) }
            anchorID = nil
            offset = 0
            setNeighbor(nil, side: neighborSide)
        }
    }

    /// Writes only real changes: every write to an observed property redraws its readers.
    private func setNeighbor(_ id: String?, side: CGFloat) {
        if neighborID != id { neighborID = id }
        if neighborSide != side { neighborSide = side }
    }

    /// Runs `action` once the slide has had `seconds` to play, unless a newer slide or swipe took over.
    private func after(_ seconds: Double, generation expected: Int, _ action: @escaping () -> Void) {
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(seconds))
            guard let self, self.generation == expected else { return }
            action()
        }
    }

    private func withoutAnimation(_ changes: () -> Void) {
        var transaction = Transaction()
        transaction.disablesAnimations = true
        withTransaction(transaction, changes)
    }
}

/// The sidebar's Space tint, blended from the current Space toward the neighbour by `progress`
/// (animatable, so a slide carries the colour along).
struct SpaceTint: View, Animatable {
    let color: Color
    let other: Color?
    var progress: Double

    var animatableData: Double {
        get { progress }
        set { progress = newValue }
    }

    var body: some View {
        let shown = other.map { color.mix(with: $0, by: progress) } ?? color
        RoundedRectangle(cornerRadius: Space.panelRadius, style: .continuous).fill(shown.opacity(0.06))
    }
}

/// Hands the window's scroll events to the pager, with whether the pointer is over this view.
/// The view itself never takes clicks.
struct SwipeCatcher: NSViewRepresentable {
    let handle: (NSEvent, Bool) -> Bool

    func makeNSView(context: Context) -> CatcherView {
        let view = CatcherView()
        view.handle = handle
        return view
    }

    func updateNSView(_ view: CatcherView, context: Context) {
        view.handle = handle
    }

    static func dismantleNSView(_ view: CatcherView, coordinator: ()) {
        view.stopMonitoring()
    }

    final class CatcherView: NSView {
        var handle: ((NSEvent, Bool) -> Bool)?
        private var monitor: Any?

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            stopMonitoring()
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { [weak self] event in
                guard let self, let window = self.window, event.window === window else { return event }
                let inside = self.bounds.contains(self.convert(event.locationInWindow, from: nil))
                return self.handle?(event, inside) == true ? nil : event
            }
        }

        func stopMonitoring() {
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
        }
    }
}

/// The Space icons at the bottom of the sidebar, in one capsule. Up to four show; with more they
/// scroll and the current one stays in view. The current Space shows its icon (a larger dot without
/// one); the others are small dots that show their icon under the pointer. Click or ⌃1–9 switches
/// at once; drag an icon to reorder Spaces.
struct SpaceBar: View {
    let model: CanvasModel
    let palette: Palette

    private static let visibleCount = 4
    static let iconSize = 26.0
    private static let spacing = 2.0

    var body: some View {
        let scrolls = model.spaces.count > Self.visibleCount
        Group {
            if scrolls {
                ScrollViewReader { proxy in
                    ScrollView(.horizontal) { LazyHStack(spacing: Self.spacing) { icons }.scrollTargetLayout() }
                        .scrollIndicators(.never)
                        .scrollTargetBehavior(.viewAligned)
                        .frame(width: Self.width(of: Self.visibleCount), height: Self.iconSize)
                        .onAppear { scroll(proxy, animated: false) }
                        .onChange(of: model.spaceId) { scroll(proxy, animated: true) }
                }
            } else {
                HStack(spacing: Self.spacing) { icons }
            }
        }
        .padding(3)
        .background(Capsule().fill(palette.field))
        .frame(maxWidth: .infinity)
        .frame(height: 36)
    }

    private var icons: some View {
        ForEach(Array(model.spaces.enumerated()), id: \.element.id) { index, space in
            SpaceIcon(model: model, space: space, index: index).id(space.id)
        }
    }

    private static func width(of count: Int) -> Double {
        Double(count) * iconSize + Double(max(count - 1, 0)) * spacing
    }

    /// Brings the current Space's icon into view, second from the left where it can be.
    private func scroll(_ proxy: ScrollViewProxy, animated: Bool) {
        let ids = model.spaces.map(\.id)
        guard let current = ids.firstIndex(of: model.spaceId) else { return }
        let first = min(max(current - 1, 0), max(ids.count - Self.visibleCount, 0))
        withAnimation(animated ? .snappy : nil) { proxy.scrollTo(ids[first], anchor: .leading) }
    }
}

private struct SpaceIcon: View {
    let model: CanvasModel
    let space: SpaceRecord
    let index: Int
    @State private var hovered = false
    @State private var targeted = false

    private var current: Bool { model.spaceId == space.id }
    private var showsIcon: Bool { !space.icon.isEmpty && (current || hovered || targeted) }

    var body: some View {
        Button {
            model.openSpace(space.id)
        } label: {
            Group {
                if showsIcon {
                    SpaceGlyph(icon: space.icon, size: 13)
                        .foregroundStyle(current ? Color(hex: space.color) : .secondary)
                } else {
                    let size: CGFloat = current || hovered ? 8 : 5
                    Circle()
                        .fill(current ? Color(hex: space.color) : Color.secondary)
                        .frame(width: size, height: size)
                        .opacity(current || hovered ? 1 : 0.55)
                }
            }
            .animation(.snappy(duration: 0.15), value: showsIcon)
            .frame(width: SpaceBar.iconSize, height: SpaceBar.iconSize)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .help(index < 9 ? "\(space.name) (⌃\(index + 1))" : space.name)
        .accessibilityLabel(space.name)
        .accessibilityAddTraits(current ? .isSelected : [])
        .draggable(SpaceDrag(id: space.id)) {
            SpaceGlyph(icon: space.icon.isEmpty ? "circle.fill" : space.icon, size: 18)
                .foregroundStyle(Color(hex: space.color))
        }
        .dropDestination(for: SpaceDrag.self) { items, _ in
            guard let moved = items.first, moved.id != space.id else { return false }
            model.moveSpace(moved.id, to: index)
            return true
        } isTargeted: { targeted = $0 }
    }
}

/// A Space icon being dragged to a new place in the bar.
struct SpaceDrag: Codable, Transferable {
    let id: String
    static var transferRepresentation: some TransferRepresentation {
        CodableRepresentation(contentType: .data)
    }
}

/// A Space icon: an emoji, or an SF Symbol name.
struct SpaceGlyph: View {
    let icon: String
    var size: CGFloat = 13

    var body: some View {
        if NSImage(systemSymbolName: icon, accessibilityDescription: nil) != nil {
            Image(systemName: icon).font(.system(size: size, weight: .medium))
        } else {
            Text(icon).font(.system(size: size))
        }
    }
}
