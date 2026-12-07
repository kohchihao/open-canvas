import AppKit
import OpenCanvasCore
import UniformTypeIdentifiers

/// Files in and out: SVG, `.ocanvas` documents, and PNGs that carry their scene.
extension CanvasModel {
    static let ocanvasType = UTType(filenameExtension: "ocanvas", conformingTo: .json) ?? .json
    static let svgPasteboardType = NSPasteboard.PasteboardType("public.svg-image")

    /// What can be dropped or pasted onto the canvas as a file.
    static var droppableTypes: [UTType] { DecodedImage.types + [ocanvasType] }

    /// The `.ocanvas` document in `data`: the file itself, or one carried inside a PNG.
    func sceneDocument(in data: Data) -> String? {
        if let text = session.sceneInPng(png: data) { return text }
        guard data.first == UInt8(ascii: "{"), let text = String(data: data, encoding: .utf8),
              text.contains("\"opencanvas\"") else { return nil }
        return text
    }

    /// A dropped or pasted file: a scene comes in as editable shapes, anything else as a picture.
    @discardableResult
    func insertDropped(data: Data, at: CGPoint? = nil) -> Bool {
        guard let text = sceneDocument(in: data) else { return insertImage(data: data, at: at) }
        canvasView?.commitText()
        let p = at ?? visibleCenter()
        do {
            _ = try session.insertScene(text: text, x: p.x, y: p.y)
        } catch {
            note("scene failed: \(error)")
            return false
        }
        refresh()
        loadMissingImages()
        return true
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
        let svg = session.svgData(options: SvgOptions(selectionOnly: state.selectionCount > 0, background: false, dark: isDark))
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
        panel.allowedContentTypes = [Self.ocanvasType, .png]
        panel.allowsMultipleSelection = false
        panel.message = "Choose an OpenCanvas file, or a PNG exported from OpenCanvas, to open as a new canvas."
        guard panel.runModal() == .OK, let url = panel.url else { return }
        importFile(at: url)
    }

    func importFile(at url: URL) {
        let name = url.deletingPathExtension().lastPathComponent
        guard let data = try? Data(contentsOf: url), let text = sceneDocument(in: data) else {
            let a = NSAlert()
            a.messageText = "“\(url.lastPathComponent)” can’t be opened."
            a.informativeText = url.pathExtension.lowercased() == "png"
                ? "This picture was not exported from OpenCanvas with Editable on. Drop it on a canvas to add it as a picture."
                : "It isn’t an OpenCanvas file."
            a.runModal()
            return
        }
        do {
            showHome = false
            _ = try session.importScene(name: name, text: text)
            reloadLibrary()
            refresh()
            loadMissingImages()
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
