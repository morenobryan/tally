// swift-tools-version: 6.0
// The SwiftUI spike: a native shell over the Rust view model. Not shipped;
// see docs/superpowers/plans/2026-12-04-swiftui-spike.md.

import PackageDescription

let package = Package(
    name: "TallySpike",
    platforms: [.macOS(.v14)],
    targets: [
        .executableTarget(
            name: "TallySpike",
            path: "Sources/TallySpike",
            resources: [.copy("Resources/Fonts")],
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
    ]
)
