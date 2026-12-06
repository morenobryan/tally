import XCTest
@testable import TallyUI

/// The four-step UI scale (title 25, body 13, meta 12, caption 11) and its
/// 11 pt floor for anything actionable or meaningful. Only the serif display
/// faces may go their own way; nothing else may set a size below the floor.
final class TypeScaleTests: XCTestCase {
    func testTheScaleHasFourStepsAndAnElevenPointFloor() {
        XCTAssertEqual(TallyType.titleSize, 25)
        XCTAssertEqual(TallyType.bodySize, 13)
        XCTAssertEqual(TallyType.metaSize, 12)
        XCTAssertEqual(TallyType.captionSize, 11)
        XCTAssertEqual(TallyType.floor, 11)
        XCTAssertEqual(TallyType.scale, [25, 13, 12, 11])
        XCTAssertGreaterThanOrEqual(TallyType.scale.min() ?? 0, TallyType.floor)
    }

    func testNoteHeadingsAreCappedAtSixteenPoints() {
        XCTAssertLessThanOrEqual(DetailsNoteType.headingSizes.max() ?? 99, 16)
        XCTAssertGreaterThan(DetailsNoteType.headingSizes.min() ?? 0, DetailsNoteType.body)
    }

    // MARK: Source scan

    /// A font-size literal below the floor on a line that sets a font, unless the
    /// line is one of the serif display faces (the explicit allowlist).
    static func subFloorSizes(in source: String, floor: Double = 11) -> [(line: Int, size: Double, text: String)] {
        let fontish = ["sans(", "serif(", "NSFont", "systemFont", ".custom(", ".system(size", "InlineTextLook(", "DetailsTextLook(", "BareTextField", ".title(size"]
        let serifAllowlist = ["TallyType.serif(", "family: PaperInk.serif", "NSFont(name: PaperInk.serif"]
        let patterns = [#"(?:sans|serif)\(\s*([0-9]+(?:\.[0-9]+)?)"#, #"(?:size|ofSize):\s*([0-9]+(?:\.[0-9]+)?)"#]
        var found: [(Int, Double, String)] = []
        for (index, line) in source.components(separatedBy: "\n").enumerated() {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix("//") { continue }
            guard fontish.contains(where: line.contains), !serifAllowlist.contains(where: line.contains) else { continue }
            for pattern in patterns {
                let regex = try! NSRegularExpression(pattern: pattern)
                let range = NSRange(line.startIndex..., in: line)
                for match in regex.matches(in: line, range: range) {
                    guard let r = Range(match.range(at: 1), in: line), let size = Double(line[r]) else { continue }
                    if size < floor { found.append((index + 1, size, trimmed)) }
                }
            }
        }
        return found
    }

    func testTheScannerSeesASubFloorSizeAndSparesSerifDisplayFaces() {
        XCTAssertEqual(Self.subFloorSizes(in: "Text(x).font(TallyType.sans(10))").count, 1)
        XCTAssertEqual(Self.subFloorSizes(in: "f = NSFont(name: PaperInk.sans, size: 9.5)").count, 1)
        XCTAssertEqual(Self.subFloorSizes(in: ".font(.system(size: 10, weight: .bold))").count, 1)
        XCTAssertEqual(Self.subFloorSizes(in: #"Text(x).font(.custom("X", size: 10))"#).count, 1)
        XCTAssertEqual(Self.subFloorSizes(in: "let f = NSFont.systemFont(ofSize: 10)").count, 1)
        XCTAssertEqual(Self.subFloorSizes(in: "Text(x).font(TallyType.sans(11))").count, 0)
        XCTAssertEqual(Self.subFloorSizes(in: "Text(x).font(TallyType.serif(9))").count, 0, "serif display faces are allowlisted")
        XCTAssertEqual(Self.subFloorSizes(in: "// .font(TallyType.sans(9))").count, 0)
        XCTAssertEqual(Self.subFloorSizes(in: "TallyIcon(icon, size: 9)").count, 0, "icon sizes are not type")
    }

    func testNoSourceFileSetsATypeSizeBelowTheFloor() throws {
        let tests = URL(fileURLWithPath: #filePath)
        let package = tests.deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        let roots = [
            package.appendingPathComponent("Sources"),
            package.deletingLastPathComponent().appendingPathComponent("App/Sources"),
        ]
        var offenders: [String] = []
        var scanned = 0
        for root in roots {
            guard let walker = FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil) else {
                XCTFail("missing source root \(root.path)"); continue
            }
            for case let url as URL in walker where url.pathExtension == "swift" {
                scanned += 1
                let source = try String(contentsOf: url, encoding: .utf8)
                for hit in Self.subFloorSizes(in: source) {
                    offenders.append("\(url.lastPathComponent):\(hit.line): \(hit.size) pt in \(hit.text)")
                }
            }
        }
        XCTAssertGreaterThan(scanned, 50, "the scan must really read the sources")
        XCTAssertEqual(offenders, [], "type below the 11 pt floor (serif display faces excepted)")
    }
}
