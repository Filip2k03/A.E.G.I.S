// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "AegisMenuBar",
    platforms: [.macOS(.v14)],
    targets: [
        .executableTarget(
            name: "AegisMenuBar",
            path: "Sources/AegisMenuBar",
            linkerSettings: [
                .linkedFramework("AppKit"),
                .linkedFramework("ScreenCaptureKit"),
                .linkedFramework("AVFoundation"),
                .linkedFramework("Speech"),
                .linkedFramework("ApplicationServices"),
            ]
        )
    ]
)
