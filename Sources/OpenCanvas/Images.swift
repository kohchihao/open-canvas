import AppKit
import CoreImage
import CryptoKit
import ImageIO
import OpenCanvasCore
import UniformTypeIdentifiers

/// A picture decoded with ImageIO (PNG, JPEG, HEIC, TIFF, GIF, …) for the Rust core: its
/// original bytes (stored once per library by SHA-256), premultiplied RGBA8 pixels, and its size in points.
nonisolated struct DecodedImage: Sendable {
    let fileId: String
    let mime: String
    let bytes: Data
    let rgba: Data
    let pixelWidth: Int
    let pixelHeight: Int
    let size: CGSize

    /// Image types the canvas accepts.
    static let types: [UTType] = [.png, .jpeg, .heic, .heif, .tiff, .gif, .bmp, .webP]

    /// `maxPixels`: the long side's limit (4096 for the canvas, less for card pictures).
    init?(data: Data, maxPixels: Double = 4096) {
        guard let src = CGImageSourceCreateWithData(data as CFData, nil),
              let type = CGImageSourceGetType(src) as String?,
              let image = CGImageSourceCreateImageAtIndex(src, 0, [kCGImageSourceShouldCacheImmediately: true] as CFDictionary)
        else { return nil }
        let props = CGImageSourceCopyPropertiesAtIndex(src, 0, nil) as? [CFString: Any] ?? [:]
        // EXIF orientation: draw upright.
        let orientation = (props[kCGImagePropertyOrientation] as? UInt32).flatMap(CGImagePropertyOrientation.init) ?? .up
        guard let rgba = Self.pixels(image, orientation, maxPixels) else { return nil }
        let dpi = (props[kCGImagePropertyDPIWidth] as? Double).flatMap { $0 > 0 ? $0 : nil } ?? 72
        self.fileId = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
        self.mime = UTType(type)?.preferredMIMEType ?? "application/octet-stream"
        self.bytes = data
        self.rgba = rgba.data
        self.pixelWidth = rgba.width
        self.pixelHeight = rgba.height
        self.size = CGSize(width: Double(rgba.width) * 72 / dpi, height: Double(rgba.height) * 72 / dpi)
    }

    /// Premultiplied RGBA8 in sRGB, turned upright, at most `maxPixels` on the long side. Rows run
    /// top first (a bitmap context's memory order), as the core expects.
    private static func pixels(_ image: CGImage, _ o: CGImagePropertyOrientation, _ maxPixels: Double) -> (data: Data, width: Int, height: Int)? {
        var upright = image
        if o != .up {
            let ci = CIImage(cgImage: image).oriented(o)
            guard let cg = CIContext().createCGImage(ci, from: ci.extent) else { return nil }
            upright = cg
        }
        let scale = min(1, maxPixels / Double(max(upright.width, upright.height)))
        let w = max(1, Int(Double(upright.width) * scale))
        let h = max(1, Int(Double(upright.height) * scale))
        var data = Data(count: w * h * 4)
        let ok = data.withUnsafeMutableBytes { buf -> Bool in
            guard let ctx = CGContext(data: buf.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                      space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
            ctx.interpolationQuality = .high
            ctx.draw(upright, in: CGRect(x: 0, y: 0, width: w, height: h))
            return true
        }
        return ok ? (data, w, h) : nil
    }
}

extension CanvasModel {
    /// Adds a picture centred at view point `at` (the visible centre when nil).
    @discardableResult
    func insertImage(data: Data, at: CGPoint? = nil) -> Bool {
        canvasView?.commitText()
        guard let img = DecodedImage(data: data) else { return false }
        let p = at ?? visibleCenter()
        do {
            _ = try session.addImage(
                fileId: img.fileId, mime: img.mime, bytes: img.bytes, rgba: img.rgba,
                pixelWidth: UInt32(img.pixelWidth), pixelHeight: UInt32(img.pixelHeight),
                width: img.size.width, height: img.size.height, x: p.x, y: p.y)
        } catch {
            note("image failed: \(error)")
            return false
        }
        refresh()
        return true
    }

    /// Image tool (I): pick pictures, added at the centre of the view.
    func chooseImage() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = DecodedImage.types
        panel.allowsMultipleSelection = true
        panel.message = "Choose pictures to add to the canvas."
        guard panel.runModal() == .OK else { return }
        var offset = 0.0
        for url in panel.urls {
            guard let data = try? Data(contentsOf: url) else { continue }
            let c = visibleCenter()
            insertImage(data: data, at: CGPoint(x: c.x + offset, y: c.y + offset))
            offset += 24
        }
    }

    /// Decodes pictures the canvas shows but the core has no pixels for (after opening a canvas).
    func loadMissingImages() {
        for id in session.missingImages() where !failedImages.contains(id) {
            guard let data = session.imageFile(fileId: id), let img = DecodedImage(data: data) else {
                failedImages.insert(id)
                continue
            }
            session.setImagePixels(fileId: id, rgba: img.rgba, pixelWidth: UInt32(img.pixelWidth), pixelHeight: UInt32(img.pixelHeight))
        }
    }

    func visibleCenter() -> CGPoint {
        guard let v = canvasView else { return CGPoint(x: 400, y: 300) }
        let l = showSidebar && !focusMode ? Space.panelWidth + Space.panelInset : 0
        let r = showInspector && !focusMode ? Space.panelWidth + Space.panelInset : 0
        return CGPoint(x: l + (v.bounds.width - l - r) / 2, y: v.bounds.height / 2)
    }
}
