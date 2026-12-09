// The vendored Tabler icon set: catalogue, search and images, ported from
// the original Rust icon module. Owned by the Shell agent.
//
// Tabler.bin is the whole set (5,525 outline SVGs plus name, category and tags)
// in the build.rs layout, DEFLATE-compressed; make-tabler-blob.py regenerates
// it from assets/icons/tabler. It is decoded once, on first use (a few ms;
// the app warms it off the main thread at launch with `prewarm()`);
// every lookup after that is a dictionary hit. Unknown names render nothing
// rather than failing, so a vault written by a newer build still opens.

import AppKit
import Foundation

/// One icon and its search metadata.
public struct TablerIcon: Hashable, Sendable {
    /// Slug, without the `tabler:` prefix.
    public let name: String
    /// Upstream category, used by the picker's chips.
    public let category: String
    /// Lowercased tags joined by newlines.
    let tags: String
    /// Range of the SVG bytes inside the decoded blob.
    let svg: Range<Int>

    /// The value stored in the vault for this icon (`tabler:<name>`).
    public var stored: String { "tabler:" + name }
}

/// The catalogue, mirroring `icons::{all, categories, has, slug, search}`.
public enum TablerIcons {
    /// How many icons a picker asks for at once (`PICKER_LIMIT`).
    public static let pickerLimit = 240

    /// Every icon, in name order.
    public static var all: [TablerIcon] { catalogue.icons }

    /// The non-empty categories, sorted.
    public static var categories: [String] { catalogue.categories }

    /// Whether `slug` is a known Tabler name.
    public static func has(_ slug: String) -> Bool { catalogue.byName[slug] != nil }

    /// Resolves a stored value (`tabler:home`) to a slug.
    public static func slug(_ stored: String) -> String? {
        stored.hasPrefix("tabler:") ? String(stored.dropFirst("tabler:".count)) : nil
    }

    /// Searches by name, then tags. An empty query returns the first `limit` icons.
    ///
    /// Name-prefix matches rank above name-contains, which rank above tag
    /// matches; ties are broken by name so results are stable between keystrokes.
    public static func search(_ query: String, category: String? = nil, limit: Int = pickerLimit) -> [TablerIcon] {
        let query = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        var matches: [(rank: UInt8, icon: TablerIcon)] = []
        for icon in catalogue.icons {
            if let category, icon.category != category { continue }
            let rank: UInt8
            if query.isEmpty {
                rank = 3
            } else if icon.name.hasPrefix(query) {
                rank = 0
            } else if icon.name.contains(query) {
                rank = 1
            } else if icon.tags.contains(query) {
                rank = 2
            } else {
                continue
            }
            matches.append((rank, icon))
        }
        // Rust compares names bytewise; Swift's String `<` is not bytewise for
        // every input, so compare UTF-8 explicitly.
        matches.sort { left, right in
            left.rank != right.rank
                ? left.rank < right.rank
                : left.icon.name.utf8.lexicographicallyPrecedes(right.icon.name.utf8)
        }
        return matches.prefix(max(0, limit)).map(\.icon)
    }

    /// The raw SVG bytes for `slug`.
    public static func svgData(_ slug: String) -> Data? {
        guard let index = catalogue.byName[slug] else { return nil }
        return catalogue.blob.subdata(in: catalogue.icons[index].svg)
    }

    /// A template image for `slug`, cached. SwiftUI tints it with
    /// `foregroundStyle` and NSImage keeps the SVG as vectors, so it renders
    /// crisply at any size.
    @MainActor
    public static func image(_ slug: String) -> NSImage? {
        if let cached = imageCache[slug] { return cached }
        guard let data = svgData(slug), let image = NSImage(data: data) else { return nil }
        image.isTemplate = true
        imageCache[slug] = image
        return image
    }

    @MainActor private static var imageCache: [String: NSImage] = [:]

    // MARK: - Decoding

    struct Catalogue {
        var blob = Data()
        var icons: [TablerIcon] = []
        var byName: [String: Int] = [:]
        var categories: [String] = []
    }

    static let catalogue: Catalogue = load()

    /// Decodes the catalogue on a background thread, so the first icon drawn
    /// does not pay for it on the main thread. A static `let` initialises
    /// once and thread-safely: a lookup racing the warm-up waits for it.
    public static func prewarm() {
        DispatchQueue.global(qos: .userInitiated).async { _ = catalogue }
    }

    private static func load() -> Catalogue {
        guard let url = Bundle.module.url(forResource: "Tabler", withExtension: "bin"),
              let packed = try? Data(contentsOf: url),
              let blob = try? (packed as NSData).decompressed(using: .zlib) as Data
        else { return Catalogue() }
        return parse(blob)
    }

    /// Parses the decoded blob. A malformed blob yields what parsed so far, never a crash.
    static func parse(_ blob: Data) -> Catalogue {
        var catalogue = Catalogue(blob: blob)
        let bytes = [UInt8](blob)
        var at = 0
        func u16() -> Int? {
            guard at + 2 <= bytes.count else { return nil }
            defer { at += 2 }
            return Int(bytes[at]) | Int(bytes[at + 1]) << 8
        }
        func u32() -> Int? {
            guard at + 4 <= bytes.count else { return nil }
            defer { at += 4 }
            return Int(bytes[at]) | Int(bytes[at + 1]) << 8 | Int(bytes[at + 2]) << 16 | Int(bytes[at + 3]) << 24
        }
        func text() -> String? {
            guard let length = u16(), at + length <= bytes.count else { return nil }
            defer { at += length }
            return String(decoding: bytes[at ..< at + length], as: UTF8.self)
        }
        func range() -> Range<Int>? {
            guard let length = u32(), at + length <= bytes.count else { return nil }
            defer { at += length }
            return at ..< at + length
        }
        let count = u32() ?? 0
        catalogue.icons.reserveCapacity(count)
        for _ in 0 ..< count {
            guard let name = text(), let category = text(), let tags = text(), let svg = range() else { break }
            catalogue.byName[name] = catalogue.icons.count
            catalogue.icons.append(TablerIcon(name: name, category: category, tags: tags, svg: svg))
        }
        catalogue.categories = Array(Set(catalogue.icons.map(\.category)).filter { !$0.isEmpty })
            .sorted { $0.utf8.lexicographicallyPrecedes($1.utf8) }
        return catalogue
    }
}
