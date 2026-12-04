import AppKit
import XCTest
@testable import TallyUI

final class ShellIconTests: XCTestCase {
    func testTheCatalogueIsCompleteAndEveryIconHasSvg() {
        XCTAssertGreaterThanOrEqual(TablerIcons.all.count, 5_000)
        for icon in TablerIcons.all {
            XCTAssertFalse(icon.name.isEmpty)
            let svg = TablerIcons.svgData(icon.name)!
            XCTAssertTrue(svg.starts(with: Array("<svg".utf8)), "\(icon.name) has SVG bytes")
            XCTAssertTrue(svg.suffix(6).elementsEqual(Array("</svg>".utf8)), "\(icon.name) is complete")
        }
        XCTAssertTrue(TablerIcons.has("home"))
        XCTAssertFalse(TablerIcons.has("not-a-real-icon"))
    }

    func testSearchRanksNamesBeforeTagsAndFindsTagWords() {
        XCTAssertEqual(TablerIcons.search("home", limit: 20).first?.name, "home")
        XCTAssertTrue(TablerIcons.search("house", limit: 20).contains { $0.name == "home" })
        let buildings = TablerIcons.search("", category: "Buildings", limit: 5)
        XCTAssertFalse(buildings.isEmpty)
        XCTAssertTrue(buildings.allSatisfy { $0.category == "Buildings" })
        XCTAssertEqual(TablerIcons.search("zzzzzz", limit: 20).count, 0)
        XCTAssertFalse(TablerIcons.categories.isEmpty)
        XCTAssertEqual(TablerIcons.categories, TablerIcons.categories.sorted())
        XCTAssertEqual(TablerIcons.search("", limit: 3).map(\.name), Array(TablerIcons.all.prefix(3)).map(\.name))
        XCTAssertEqual(TablerIcons.search("  HOME ", limit: 1).first?.name, "home", "queries are trimmed and lowercased")
    }

    func testSlugStripsThePrefixOnly() {
        XCTAssertEqual(TablerIcons.slug("tabler:home"), "home")
        XCTAssertNil(TablerIcons.slug("home"))
        XCTAssertNil(TablerIcons.slug("sf:house"))
        XCTAssertEqual(TablerIcons.search("folder", limit: 1).first?.stored, "tabler:folder")
    }

    @MainActor
    func testIconsDecodeAsTemplateImages() {
        let image = TablerIcons.image("folder")
        XCTAssertNotNil(image)
        XCTAssertTrue(image?.isTemplate ?? false)
        XCTAssertNil(TablerIcons.image("not-a-real-icon"))
    }

    /// Tabler.bin is generated; fail when it no longer matches the assets.
    func testTheBlobMatchesTheVendoredAssets() throws {
        let assets = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("assets/icons/tabler/svg")
        guard let files = try? FileManager.default.contentsOfDirectory(atPath: assets.path) else {
            throw XCTSkip("assets/icons/tabler is not next to the package")
        }
        let names = files.filter { $0.hasSuffix(".svg") }.map { String($0.dropLast(4)) }.sorted()
        XCTAssertEqual(TablerIcons.all.map(\.name).sorted(), names,
                       "run Sources/TallyUI/Shared/Icons/make-tabler-blob.py")
    }

    func testParsingAMalformedBlobNeverCrashes() {
        XCTAssertEqual(TablerIcons.parse(Data()).icons.count, 0)
        XCTAssertEqual(TablerIcons.parse(Data([5, 0, 0, 0, 3, 0, 0x61])).icons.count, 0)
    }
}
