// Cross-screen foundation types. Owned by the lead: change only by agreement,
// because every screen agent builds against these.

import AppKit
import CoreText
import os
import SwiftUI

// MARK: - Localization

/// Translates one English UI string. Every user-visible literal in TallyUI goes
/// through `L` so the Rust catalog (tally-viewmodel's PT_BR) stays the single
/// source of translations; the app installs a Rust-backed translator at launch.
/// Literals must be plain string literals (`L("Save")`), never interpolated, so
/// the catalog test can scan them. For placeholders use `LF("Archive {}?", name)`.
public func L(_ english: String) -> String {
    Localization.translate(english)
}

/// Translates a format string whose `{}` placeholders are filled in order.
public func LF(_ english: String, _ args: String...) -> String {
    var result = Localization.translate(english)
    for arg in args {
        guard let range = result.range(of: "{}") else { break }
        result.replaceSubrange(range, with: arg)
    }
    return result
}

/// Picks the plural form for `count` and translates it, following the app
/// language's rule (pt-BR treats 0 as singular). Mirrors Rust `i18n::tn`.
/// Both forms must be plain literals; `{}` in them is replaced by `count`.
public func LN(_ count: Int, _ one: String, _ other: String) -> String {
    Localization.plural(count, one, other).replacingOccurrences(of: "{}", with: String(count))
}

@MainActor
public enum Localization {
    /// Installed by the app; defaults to English (identity). Installing one
    /// forgets every remembered translation.
    nonisolated(unsafe) public static var translator: (String) -> String = { $0 } {
        didSet { translations.withLock { $0 = Translations(generation: $0.generation &+ 1) } }
    }

    /// Translations already asked of `translator`, which crosses into Rust.
    /// The language is fixed once the app installed it, and views translate
    /// the same literals on every redraw, so each is asked once. `LF` remembers
    /// the template and fills it per call.
    private struct Translations: Sendable {
        var generation: UInt64 = 0
        var byEnglish: [String: String] = [:]
    }

    nonisolated private static let translations = OSAllocatedUnfairLock(initialState: Translations())

    nonisolated public static func translate(_ english: String) -> String {
        let (hit, generation) = translations.withLock { ($0.byEnglish[english], $0.generation) }
        if let hit { return hit }
        let translated = translator(english)
        translations.withLock { cache in
            // A translator installed meanwhile may have answered differently.
            if cache.generation == generation { cache.byEnglish[english] = translated }
        }
        return translated
    }

    /// Installed by the app (Rust `tn`); defaults to the English rule.
    nonisolated(unsafe) public static var pluralizer: (Int, String, String) -> String = { count, one, other in
        translate(count == 1 ? one : other)
    }

    nonisolated public static func plural(_ count: Int, _ one: String, _ other: String) -> String {
        pluralizer(count, one, other)
    }

    /// The interface language's BCP 47 tag ("en", "pt-BR"), installed by the
    /// app from Rust `interface_language`. Only for the rare string whose
    /// shape differs by language (Triage's summary).
    nonisolated(unsafe) public static var languageTag: () -> String = { "en" }

    nonisolated public static var isPortuguese: Bool {
        languageTag().lowercased().hasPrefix("pt")
    }
}

// MARK: - Fonts

public enum TallyFonts {
    /// Registers the bundled Newsreader and Instrument Sans faces. Call once,
    /// before the first view renders (the gallery and the app both do).
    public static func register() {
        guard let urls = Bundle.module.urls(forResourcesWithExtension: "ttf", subdirectory: "Fonts") else {
            return
        }
        for url in urls {
            CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
        }
    }
}

// MARK: - Navigation

/// The window's screens, matching tally-shell's `AppMode`.
public enum AppMode: String, CaseIterable, Sendable {
    case list, day, focus, waiting, triage
}

// MARK: - Shared models

/// One run of inline markdown in a task title, as the Rust parser
/// (tally-viewmodel `markdown::parse_title`) produces it.
public struct InlineSpanModel: Hashable, Sendable {
    public var text: String
    public var bold: Bool
    public var italic: Bool
    public var code: Bool
    public var strike: Bool
    /// The link target, when the span is a link.
    public var link: String?

    public init(text: String, bold: Bool = false, italic: Bool = false, code: Bool = false, strike: Bool = false, link: String? = nil) {
        self.text = text
        self.bold = bold
        self.italic = italic
        self.code = code
        self.strike = strike
        self.link = link
    }
}

/// A refusal or failure to show in a notice banner.
public struct BackendError: Error, Hashable, Sendable {
    public let message: String
    public init(message: String) { self.message = message }
}
