import AppKit
import OpenCanvasCore
import UniformTypeIdentifiers

/// Files in and out: SVG, `.ocanvas` documents, PNGs that carry their scene, and Excalidraw files.
extension CanvasModel {
    // The type the system gives files with the extension (a dynamic type unless an app declares
    // one). Asking for one that conforms to JSON would make a different type the files don't have,
    // and the open panel would grey them out.
    static let ocanvasType = UTType(filenameExtension: "ocanvas") ?? .data
    static let excalidrawType = UTType(filenameExtension: "excalidraw") ?? .data
    static let svgPasteboardType = NSPasteboard.PasteboardType("public.svg-image")

    /// What can be dropped or pasted onto the canvas as a file.
    static var droppableTypes: [UTType] { DecodedImage.types + [ocanvasType, excalidrawType, .svg] }

    /// File extensions Import… opens and the canvas takes on drop. Files are picked by extension, not
    /// by type: an .excalidraw file's type depends on which apps the Mac knows (none declare it, or
    /// an editor declares its own), and filtering by type greyed them out.
    static let importExtensions: Set<String> = ["ocanvas", "excalidraw", "png", "svg"]
    static var dropExtensions: Set<String> {
        importExtensions.union(DecodedImage.types.flatMap { $0.tags[.filenameExtension] ?? [] })
    }

    /// The scene in `data` as an `.ocanvas` document, with what didn't come across: an `.ocanvas`
    /// file, a PNG exported Editable, or an Excalidraw file, clipboard text or PNG.
    func sceneDocument(in data: Data) -> (json: String, skipped: [String])? {
        if let text = session.sceneInPng(png: data) { return (text, []) }
        if data.first == UInt8(ascii: "{"), let text = String(data: data, encoding: .utf8),
           text.contains("\"opencanvas\"") {
            return (text, [])
        }
        if let c = session.convertExcalidraw(bytes: data) { return (c.json, c.skipped) }
        return nil
    }

    /// A dropped or pasted file: a scene comes in as editable shapes, anything else as a picture.
    @discardableResult
    func insertDropped(data: Data, at: CGPoint? = nil, name: String = "The drawing") -> Bool {
        guard let scene = sceneDocument(in: data) else { return insertImage(data: data, at: at) }
        canvasView?.commitText()
        let p = at ?? visibleCenter()
        do {
            _ = try session.insertScene(text: scene.json, x: p.x, y: p.y)
        } catch {
            note("scene failed: \(error)")
            return false
        }
        refresh()
        loadMissingImages()
        report(skipped: scene.skipped, in: name)
        return true
    }

    /// After an Excalidraw import: one alert listing what didn't come across.
    func report(skipped: [String], in name: String) {
        guard !skipped.isEmpty, !CommandLine.arguments.contains("--selftest") else {
            if !skipped.isEmpty { note("not imported: \(skipped.joined(separator: ", "))") }
            return
        }
        let a = NSAlert()
        a.alertStyle = .informational
        a.messageText = "Some of \(name) couldn’t be brought in."
        a.informativeText = "OpenCanvas has nothing like these, so they were left out or changed:\n\n"
            + skipped.map { "• \($0)" }.joined(separator: "\n")
        a.runModal()
    }

    /// File › Export as Excalidraw File…: the whole canvas (or the selection) as `.excalidraw`.
    func exportExcalidrawFile(selection: Bool = false) {
        canvasView?.commitText()
        let selectionOnly = selection && state.selectionCount > 0
        let panel = NSSavePanel()
        panel.allowedContentTypes = [Self.excalidrawType]
        panel.nameFieldStringValue = selectionOnly ? "\(title.canvas) selection.excalidraw" : "\(title.canvas).excalidraw"
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            try Data(session.excalidrawData(selectionOnly: selectionOnly).utf8).write(to: url)
        } catch {
            alert("The canvas couldn’t be exported.", error)
        }
    }

    private var isDark: Bool { NSApp.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua }

    /// File › Export as SVG… / Export Selection as SVG…
    func exportSVGWithPanel(selection: Bool = false) {
        canvasView?.commitText()
        let selectionOnly = selection && state.selectionCount > 0
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.svg]
        panel.nameFieldStringValue = selectionOnly ? "\(title.canvas) selection.svg" : "\(title.canvas).svg"
        panel.canCreateDirectories = true
        let options = PNGExportOptionsView(dark: isDark, svg: true)
        panel.accessoryView = options
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            try Data(session.svgData(options: options.svgOptions(selectionOnly: selectionOnly)).utf8).write(to: url)
        } catch {
            alert(selectionOnly ? "The selection couldn’t be exported." : "The canvas couldn’t be exported.", error)
        }
    }

    /// Edit › Copy as SVG: the selection (or the whole canvas) as SVG markup on the pasteboard.
    func copyAsSVG() {
        canvasView?.commitText()
        let svg = session.svgData(options: SvgOptions(selectionOnly: state.selectionCount > 0, background: false, dark: isDark,
                                                      embedScene: false))
        let pb = NSPasteboard.general
        pb.clearContents()
        pb.setData(Data(svg.utf8), forType: Self.svgPasteboardType)
        pb.setString(svg, forType: .string)
        ownPasteboardChange = pb.changeCount
    }

    /// File › Export Canvas…: the whole canvas (or the selection) as an `.ocanvas` file.
    func exportCanvasFile() {
        canvasView?.commitText()
        let panel = NSSavePanel()
        panel.allowedContentTypes = [Self.ocanvasType]
        panel.nameFieldStringValue = "\(title.canvas).ocanvas"
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            try Data(session.sceneJson(selectionOnly: false).utf8).write(to: url)
        } catch {
            alert("The canvas couldn’t be exported.", error)
        }
    }

    /// File › Import…: an `.ocanvas` file, or a PNG exported with its scene, opens as a new canvas.
    func importFile() {
        canvasView?.commitText()
        let panel = NSOpenPanel()
        let filter = ExtensionFilter(Self.importExtensions)
        panel.delegate = filter
        panel.allowsMultipleSelection = false
        panel.message = "Choose an OpenCanvas or Excalidraw file, or a PNG or SVG exported from either with its scene, to open as a new canvas."
        let ok = panel.runModal() == .OK
        withExtendedLifetime(filter) {}
        guard ok, let url = panel.url else { return }
        importFile(at: url)
    }

    func importFile(at url: URL) {
        let name = url.deletingPathExtension().lastPathComponent
        guard let data = try? Data(contentsOf: url), let scene = sceneDocument(in: data) else {
            let a = NSAlert()
            a.messageText = "“\(url.lastPathComponent)” can’t be opened."
            a.informativeText = ["png", "svg"].contains(url.pathExtension.lowercased())
                ? "This picture doesn’t carry a drawing (export it from OpenCanvas with Editable on, or from Excalidraw with Embed scene). PNGs can be dropped on a canvas as a picture."
                : "It isn’t an OpenCanvas or Excalidraw file."
            a.runModal()
            return
        }
        do {
            showHome = false
            _ = try session.importScene(name: name, text: scene.json)
            reloadLibrary()
            refresh()
            loadMissingImages()
            report(skipped: scene.skipped, in: "“\(url.lastPathComponent)”")
        } catch {
            alert("“\(url.lastPathComponent)” can’t be opened.", error)
        }
    }

    private func alert(_ message: String, _ error: Error) {
        let a = NSAlert()
        a.messageText = message
        a.informativeText = error.localizedDescription
        a.runModal()
    }
}

/// Enables folders and files with one of `extensions` in an open panel.
final class ExtensionFilter: NSObject, NSOpenSavePanelDelegate {
    let extensions: Set<String>
    init(_ extensions: Set<String>) { self.extensions = extensions }

    func panel(_ sender: Any, shouldEnable url: URL) -> Bool {
        url.hasDirectoryPath || extensions.contains(url.pathExtension.lowercased())
    }
}
