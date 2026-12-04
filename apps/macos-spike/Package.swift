// swift-tools-version: 6.0
// The SwiftUI spike: a native shell over the Rust view model. Not shipped;
// see docs/superpowers/plans/2026-12-04-swiftui-spike.md.
//
// PREREQUISITE: run `scripts/build-ffi.sh` (from the repository root) before
// `swift build`. It writes the git-ignored Generated/ folder this package
// links:
//   Generated/include/  C header + module.modulemap (module `tally_ffiFFI`)
//   Generated/Sources/  UniFFI's generated Swift (compiled as `TallyFFI`)
//   Generated/lib/      libtally_ffi.a, the Rust static library
// Without it the build fails with a missing `tally_ffiFFI` module or a missing
// `-ltally_ffi`. Re-run it after any change to crates/tally-ffi or the crates
// it depends on.

import Foundation
import PackageDescription

/// The package directory, so the linker search path is absolute.
let packageRoot = URL(fileURLWithPath: #filePath).deletingLastPathComponent().path

let package = Package(
    name: "TallySpike",
    platforms: [.macOS(.v14)],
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
            name: "TallySpike",
            dependencies: ["TallyFFI"],
            path: "Sources/TallySpike",
            resources: [.copy("Resources/Fonts")],
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
    ]
)
