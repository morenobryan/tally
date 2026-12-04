// swift-tools-version: 6.0
// Tally: the SwiftUI app over the Rust bridge (crates/tally-ffi, over
// tally-shell). Screens live in ../TallyUI; this package links the bridge,
// adapts each screen's backend protocol to it (Sources/Tally/Adapters/), and
// owns the App entry. Plan: docs/superpowers/plans/2026-12-04-swiftui-rewrite.md.
//
// PREREQUISITE: run `scripts/build-ffi.sh` (from the repository root) before
// `swift build`. It writes the git-ignored Generated/ folder:
//   Generated/include/  C header + module.modulemap (module `tally_ffiFFI`)
//   Generated/Sources/  UniFFI's generated Swift (compiled as `TallyFFI`)
//   Generated/lib/      libtally_ffi.a, the Rust static library
// Re-run it after any change to crates/tally-ffi or the crates it uses.
//
// Development runs need TALLY_DEV_VAULT_DIR (see Sources/Tally/Core/SessionLauncher.swift):
//   TALLY_DEV_VAULT_DIR=$(mktemp -d) TALLY_DEV_SEED=500 swift run Tally
// Release bundles: scripts/package.sh (--dev for Tally Dev.app).

import Foundation
import PackageDescription

/// The package directory, so the linker search path is absolute.
let packageRoot = URL(fileURLWithPath: #filePath).deletingLastPathComponent().path

let package = Package(
    name: "Tally",
    platforms: [.macOS(.v14)],
    dependencies: [
        .package(path: "../TallyUI"),
    ],
    targets: [
        // The C side of the bindings: the header and modulemap UniFFI emits.
        .systemLibrary(
            name: "tally_ffiFFI",
            path: "Generated/include"
        ),
        // UniFFI's generated Swift, plus the Rust static library it calls.
        .target(
            name: "TallyFFI",
            dependencies: ["tally_ffiFFI"],
            path: "Generated/Sources",
            swiftSettings: [.swiftLanguageMode(.v5)],
            linkerSettings: [
                .unsafeFlags(["-L\(packageRoot)/Generated/lib"]),
                .linkedLibrary("tally_ffi"),
            ]
        ),
        .executableTarget(
            name: "Tally",
            dependencies: [
                "TallyFFI",
                .product(name: "TallyUI", package: "TallyUI"),
            ],
            path: "Sources/Tally",
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
    ]
)
