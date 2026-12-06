// swift-tools-version: 6.2
// Build pipeline (Rust staticlib linked by full path, UniFFI bindings, default MainActor isolation)
// adapted from OpenBoard by Igor Syrbu (MIT): https://github.com/igorsyrbu/openboard
import Foundation
import PackageDescription

let packageRoot = URL(fileURLWithPath: #filePath).deletingLastPathComponent().path
let rustCoreLibrary = "\(packageRoot)/target/aarch64-apple-darwin/release/libopencanvas_core.a"

let package = Package(
    name: "OpenCanvas",
    platforms: [.macOS(.v26)],
    targets: [
        .target(
            name: "OpenCanvasCoreFFI",
            linkerSettings: [
                // A full path, not -l: the same folder also holds the .dylib, which the linker would prefer.
                .unsafeFlags([rustCoreLibrary]),
                .linkedFramework("Metal"),
                .linkedFramework("QuartzCore"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("Foundation"),
                .linkedLibrary("objc"),
                .linkedLibrary("sqlite3"),
            ]
        ),
        .target(
            name: "OpenCanvasCore",
            dependencies: ["OpenCanvasCoreFFI"]
        ),
        .executableTarget(
            name: "OpenCanvas",
            dependencies: ["OpenCanvasCore"],
            swiftSettings: [
                .defaultIsolation(MainActor.self),
            ]
        ),
    ]
)
