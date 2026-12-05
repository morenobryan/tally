// The icon set the picker searches. The Shell agent owns the bundled Tabler set
// (Shared/Icons/); until its search API lands, the picker codes against this
// protocol and the gallery uses MockManagementIconCatalog. The app plugs in the real
// catalog by conforming it to ManagementIconCatalog.

import Foundation

/// One icon and its search metadata (`icons::Icon`).
public struct ManagementIconEntry: Hashable, Sendable {
    /// Slug without the `tabler:` prefix.
    public var name: String
    /// Upstream category, the picker's chip filter key.
    public var category: String
    /// Lowercased search tags.
    public var tags: [String]

    public init(name: String, category: String, tags: [String] = []) {
        self.name = name
        self.category = category
        self.tags = tags
    }

    /// The value stored on an entity: `tabler:<name>`.
    public var slug: String { "tabler:" + name }
}

/// What the picker needs from an icon set (`icons::{all, categories, search}`).
public protocol ManagementIconCatalog {
    /// Size of the whole set, for the "{} icons" caption.
    var count: Int { get }
    /// Non-empty categories, sorted.
    var categories: [String] { get }
    /// Name-prefix matches, then name-contains, then tag matches, each by
    /// name; an empty query returns the first `limit` icons of the category.
    func search(query: String, category: String?, limit: Int) -> [ManagementIconEntry]
}

public extension ManagementIconCatalog {
    /// How many icons the picker asks for at once (`PICKER_LIMIT`).
    static var pickerLimit: Int { 240 }
}

/// `icons::search`'s ranking over any list, shared by the mock and any
/// Swift-side catalog that wants it.
public func managementRankIcons(_ icons: [ManagementIconEntry], query: String, category: String?, limit: Int) -> [ManagementIconEntry] {
    let query = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    let ranked: [(Int, ManagementIconEntry)] = icons.compactMap { icon in
        if let category, icon.category != category { return nil }
        if query.isEmpty { return (3, icon) }
        if icon.name.hasPrefix(query) { return (0, icon) }
        if icon.name.contains(query) { return (1, icon) }
        if icon.tags.contains(where: { $0.contains(query) }) { return (2, icon) }
        return nil
    }
    return ranked
        .sorted { $0.0 != $1.0 ? $0.0 < $1.0 : $0.1.name < $1.1.name }
        .prefix(limit)
        .map(\.1)
}

/// A few dozen real Tabler names across the first picker categories.
public struct MockManagementIconCatalog: ManagementIconCatalog {
    public let icons: [ManagementIconEntry]

    public init() {
        let table: [(String, [String])] = [
            ("Animals", ["cat", "dog", "fish", "butterfly", "paw", "spider"]),
            ("Arrows", ["arrow-up", "arrow-down", "arrow-left", "arrow-right", "arrows-shuffle", "refresh"]),
            ("Badges", ["badge", "award", "medal", "rosette"]),
            ("Buildings", ["building", "home", "building-store", "building-bank", "tent"]),
            ("Charts", ["chart-bar", "chart-line", "chart-pie", "chart-dots"]),
            ("Communication", ["mail", "message", "phone", "send", "inbox"]),
            ("Computers", ["device-laptop", "device-desktop", "keyboard", "mouse"]),
            ("Currencies", ["currency-dollar", "currency-euro", "coin", "wallet"]),
            ("Database", ["database", "server", "cloud"]),
            ("Design", ["palette", "brush", "pencil", "ruler", "color-swatch"]),
            ("Development", ["code", "terminal", "bug", "git-branch", "git-merge"]),
            ("Devices", ["device-mobile", "camera", "headphones", "printer"]),
            ("Document", ["file", "file-text", "folder", "notebook", "clipboard"]),
            ("System", ["settings", "checkbox", "briefcase", "calendar", "star", "heart", "flag", "bookmark"]),
        ]
        icons = table.flatMap { category, names in
            names.map { ManagementIconEntry(name: $0, category: category, tags: $0.split(separator: "-").map(String.init)) }
        }.sorted { $0.name < $1.name }
    }

    public var count: Int { icons.count }

    public var categories: [String] {
        Array(Set(icons.map(\.category))).sorted()
    }

    public func search(query: String, category: String?, limit: Int) -> [ManagementIconEntry] {
        managementRankIcons(icons, query: query, category: category, limit: limit)
    }
}

/// The real catalog: the bundled Tabler set (Shared/Icons/TablerIcons), with
/// its own `icons::search` ranking. The app hands this to `ManagementModel`.
public struct TablerManagementIconCatalog: ManagementIconCatalog {
    public init() {}

    public var count: Int { TablerIcons.all.count }

    public var categories: [String] { TablerIcons.categories }

    public func search(query: String, category: String?, limit: Int) -> [ManagementIconEntry] {
        TablerIcons.search(query, category: category, limit: limit).map { icon in
            ManagementIconEntry(
                name: icon.name,
                category: icon.category,
                tags: icon.tags.split(separator: "\n").map(String.init)
            )
        }
    }
}

/// The chip caption for a catalog category (`category_caption_in`). The filter
/// key stays the untranslated name; only these 14 are translated.
public func managementIconCategoryCaption(_ category: String) -> String {
    switch category {
    case "Animals": L("Animals")
    case "Arrows": L("Arrows")
    case "Badges": L("Badges")
    case "Brand": L("Brand")
    case "Buildings": L("Buildings")
    case "Charts": L("Charts")
    case "Communication": L("Communication")
    case "Computers": L("Computers")
    case "Currencies": L("Currencies")
    case "Database": L("Database")
    case "Design": L("Design")
    case "Development": L("Development")
    case "Devices": L("Devices")
    case "Document": L("Document")
    default: category
    }
}
