import AppKit
import OpenCanvasCore

/// The save panel's accessory for PNG export: scale, background and appearance.
/// AppKit controls, as in Preview's and Keynote's export panels.
final class PNGExportOptionsView: NSView {
    private let scale = NSPopUpButton()
    private let background = NSButton(checkboxWithTitle: "Background", target: nil, action: nil)
    private let look = NSPopUpButton()

    init(dark: Bool) {
        super.init(frame: .zero)
        scale.addItems(withTitles: ["1x", "2x", "3x", "4x"])
        scale.selectItem(at: Self.saved("pngScale", 2) - 1)
        background.state = Self.saved("pngBackground", 1) == 1 ? .on : .off
        look.addItems(withTitles: ["Light", "Dark"])
        look.selectItem(at: dark ? 1 : 0)
        let row = NSStackView(views: [
            NSTextField(labelWithString: "Scale:"), scale,
            background,
            NSTextField(labelWithString: "Appearance:"), look,
        ])
        row.spacing = 8
        row.setCustomSpacing(20, after: scale)
        row.setCustomSpacing(20, after: background)
        row.edgeInsets = NSEdgeInsets(top: 12, left: 20, bottom: 12, right: 20)
        row.translatesAutoresizingMaskIntoConstraints = false
        addSubview(row)
        NSLayoutConstraint.activate([
            row.leadingAnchor.constraint(equalTo: leadingAnchor),
            row.trailingAnchor.constraint(equalTo: trailingAnchor),
            row.topAnchor.constraint(equalTo: topAnchor),
            row.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
        frame.size = row.fittingSize
    }

    required init?(coder: NSCoder) { fatalError() }

    private static func saved(_ key: String, _ fallback: Int) -> Int {
        UserDefaults.standard.object(forKey: key) as? Int ?? fallback
    }

    func options(selectionOnly: Bool) -> PngOptions {
        let s = scale.indexOfSelectedItem + 1
        UserDefaults.standard.set(s, forKey: "pngScale")
        UserDefaults.standard.set(background.state == .on ? 1 : 0, forKey: "pngBackground")
        return PngOptions(selectionOnly: selectionOnly, scale: Double(s), background: background.state == .on,
                          dark: look.indexOfSelectedItem == 1)
    }
}
