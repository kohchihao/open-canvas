import AppKit
import OpenCanvasCore

/// The save panel's accessory for PNG and SVG export: scale (PNG), background, appearance and
/// whether the scene rides along (PNG). AppKit controls, as in Preview's and Keynote's export panels.
final class PNGExportOptionsView: NSView {
    private let scale = NSPopUpButton()
    private let background = NSButton(checkboxWithTitle: "Background", target: nil, action: nil)
    private let look = NSPopUpButton()
    private let embed = NSButton(checkboxWithTitle: "Editable", target: nil, action: nil)

    init(dark: Bool, svg: Bool = false) {
        super.init(frame: .zero)
        scale.addItems(withTitles: ["1x", "2x", "3x", "4x"])
        scale.selectItem(at: Self.saved("pngScale", 2) - 1)
        background.state = Self.saved("pngBackground", 1) == 1 ? .on : .off
        embed.state = Self.saved("pngEmbedScene", 1) == 1 ? .on : .off
        embed.toolTip = "Keep the shapes inside the file, so OpenCanvas and Excalidraw open it as an editable drawing"
        look.addItems(withTitles: ["Light", "Dark"])
        look.selectItem(at: dark ? 1 : 0)
        let views: [NSView] = svg
            ? [background, NSTextField(labelWithString: "Appearance:"), look, embed]
            : [NSTextField(labelWithString: "Scale:"), scale, background,
               NSTextField(labelWithString: "Appearance:"), look, embed]
        let row = NSStackView(views: views)
        row.spacing = 8
        row.setCustomSpacing(20, after: scale)
        row.setCustomSpacing(20, after: background)
        row.setCustomSpacing(20, after: look)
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
        UserDefaults.standard.set(embed.state == .on ? 1 : 0, forKey: "pngEmbedScene")
        return PngOptions(selectionOnly: selectionOnly, scale: Double(s), background: background.state == .on,
                          dark: look.indexOfSelectedItem == 1, embedScene: embed.state == .on)
    }

    func svgOptions(selectionOnly: Bool) -> SvgOptions {
        UserDefaults.standard.set(background.state == .on ? 1 : 0, forKey: "pngBackground")
        UserDefaults.standard.set(embed.state == .on ? 1 : 0, forKey: "pngEmbedScene")
        return SvgOptions(selectionOnly: selectionOnly, background: background.state == .on, dark: look.indexOfSelectedItem == 1,
                          embedScene: embed.state == .on)
    }
}
