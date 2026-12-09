// swift-tools-version: 6.0
// TallyUI: every SwiftUI screen of Tally, independent of the Rust build.
//
// Screens talk to the app through per-screen backend protocols (see each
// Screens/<Name>/ folder). The real app (apps/macos/App) implements them over
// the Rust bridge; mocks (Sources/TallyUIMocks) implement them for development
// and tests.
// Plan: docs/superpowers/plans/2026-12-04-swiftui-rewrite.md.

import PackageDescription

let package = Package(
    name: "TallyUI",
    platforms: [.macOS(.v14)],
    products: [
        .library(name: "TallyUI", targets: ["TallyUI"]),
    ],
    targets: [
        .target(
            name: "TallyUI",
            path: "Sources/TallyUI",
            // Shell agent: the compiled Tabler icon set and its generator.
            exclude: ["Shared/Icons/make-tabler-blob.py"],
            resources: [.copy("Resources/Fonts"), .copy("Shared/Icons/Tabler.bin")],
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
        // The mock backends and gallery screens: development and tests only, so
        // none of it ships in the app, which links the TallyUI product alone.
        // The mocks reach TallyUI internals through `@testable import`, which
        // needs a build with testing enabled (any debug build); the app's
        // release build never compiles this target.
        .target(
            name: "TallyUIMocks",
            dependencies: ["TallyUI"],
            path: "Sources/TallyUIMocks",
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
        // Runs any screen against its mock: TALLY_GALLERY=<screen> swift run TallyGallery
        .executableTarget(
            name: "TallyGallery",
            dependencies: ["TallyUI", "TallyUIMocks"],
            path: "Sources/TallyGallery",
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
        .testTarget(
            name: "TallyUITests",
            dependencies: ["TallyUI", "TallyUIMocks"],
            path: "Tests/TallyUITests",
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
    ]
)
