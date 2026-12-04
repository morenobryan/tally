// Registers the bundled Newsreader and Instrument Sans faces for this process
// and checks that the family names PaperInk uses resolve to them.
//
// A SwiftPM executable has no Info.plist (no ATSApplicationFontsPath), so the
// fonts must be registered by URL before the first view asks for them.

import CoreText
import SwiftUI

@MainActor
enum Fonts {
    /// Registers every font file under Resources/Fonts. Call once, before the
    /// first body renders.
    static func registerBundled() {
        let start = Trace.now()
        guard let folder = Bundle.module.url(forResource: "Fonts", withExtension: nil) else {
            Trace.log("fonts: Resources/Fonts missing from the bundle")
            return
        }
        let files = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
        var registered = 0
        var failures: [String] = []
        for url in files where ["ttf", "otf"].contains(url.pathExtension.lowercased()) {
            var error: Unmanaged<CFError>?
            if CTFontManagerRegisterFontsForURL(url as CFURL, .process, &error) {
                registered += 1
            } else {
                let reason = error?.takeRetainedValue().localizedDescription ?? "unknown error"
                failures.append("\(url.lastPathComponent): \(reason)")
            }
        }
        LaunchTimer.note("fonts registered")
        summary = "registered \(registered) files in \(Trace.ms(Trace.now() - start))"
        if !failures.isEmpty { summary += "; failed: " + failures.joined(separator: ", ") }
        // Resolving fonts through SwiftUI costs ~40 ms of one-off setup, so
        // the check runs once launch is interactive, off the measured path.
        LaunchTimer.whenInteractive { verify() }
    }

    private static var summary = ""

    /// Logs whether the families PaperInk names resolve to the bundled faces.
    static func verify() {
        let start = Trace.now()
        let checks = [PaperInk.serif, PaperInk.sans].map(check).joined(separator: "; ")
        Trace.log("fonts: \(summary); checked in \(Trace.ms(Trace.now() - start)); \(checks)")
    }

    /// "Newsreader → Newsreader-Regular ok", or a miss naming the fallback.
    private static func check(_ family: String) -> String {
        let font: CTFont
        if #available(macOS 26, *) {
            // Ask SwiftUI itself what Font.custom resolves to.
            font = Font.custom(family, size: 14).resolve(in: EnvironmentValues().fontResolutionContext).ctFont
        } else {
            font = CTFontCreateWithName(family as CFString, 14, nil)
        }
        let resolved = CTFontCopyFamilyName(font) as String
        let postScript = CTFontCopyPostScriptName(font) as String
        let ok = resolved == family
        return "\(family) → \(postScript) \(ok ? "ok" : "MISSING (fell back to \(resolved))")"
    }
}
