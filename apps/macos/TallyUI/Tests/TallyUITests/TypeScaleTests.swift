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

    // L14: UI text sits on the four steps.
    //
    // Scanned: `sans(N`, and on lines that set a font through `.custom(`,
    // `ofSize:`, `NSFont(`, `.system(size`, the `size:` literal. A `sans(`
    // size is always checked, even on a line that also names a serif face.
    // Allowlist (not scanned, by design): serif display faces (`TallyType.serif(`,
    // `PaperInk.serif`) on lines without `sans(`; sizes that are not literals
    // (`CaptureMetrics.fieldSize`, `look.size * 0.92`); icon sizes (`TallyIcon`).
    static func offScaleSizes(in source: String, scale: [Double] = [25, 13, 12, 11]) -> [(line: Int, size: Double, text: String)] {
        let sans = try! NSRegularExpression(pattern: #"sans\(\s*([0-9]+(?:\.[0-9]+)?)"#)
        let sized = try! NSRegularExpression(pattern: #"(?:size|ofSize):\s*([0-9]+(?:\.[0-9]+)?)"#)
        let fontish = [".custom(", "ofSize:", "NSFont(", ".system(size"]
        let serif = ["TallyType.serif(", "PaperInk.serif"]
        var found: [(Int, Double, String)] = []
        func scan(_ regex: NSRegularExpression, _ line: String, _ index: Int, _ trimmed: String) {
            for match in regex.matches(in: line, range: NSRange(line.startIndex..., in: line)) {
                guard let r = Range(match.range(at: 1), in: line), let size = Double(line[r]) else { continue }
                if !scale.contains(size) { found.append((index + 1, size, trimmed)) }
            }
        }
        for (index, line) in source.components(separatedBy: "\n").enumerated() {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix("//") { continue }
            scan(sans, line, index, trimmed)
            if fontish.contains(where: line.contains), !serif.contains(where: line.contains) {
                scan(sized, line, index, trimmed)
            }
        }
        return found
    }

    func testTheOffScaleScannerSeesAStrayStep() {
        XCTAssertEqual(Self.offScaleSizes(in: "Text(x).font(TallyType.sans(12.5))").count, 1)
        XCTAssertEqual(Self.offScaleSizes(in: "Text(x).font(TallyType.sans(14, weight: .semibold))").count, 1)
        XCTAssertEqual(Self.offScaleSizes(in: "Text(x).font(TallyType.sans(13))").count, 0)
        XCTAssertEqual(Self.offScaleSizes(in: "Text(x).font(TallyType.serif(17))").count, 0)
        XCTAssertEqual(Self.offScaleSizes(in: #"Text(x).font(.custom("X", size: 14))"#).count, 1)
        XCTAssertEqual(Self.offScaleSizes(in: "let f = NSFont.systemFont(ofSize: 14)").count, 1)
        XCTAssertEqual(Self.offScaleSizes(in: "let f = NSFont(name: PaperInk.sans, size: 15)").count, 1)
        XCTAssertEqual(Self.offScaleSizes(in: "let f = NSFont(name: PaperInk.serif, size: 15)").count, 0, "serif display face")
        XCTAssertEqual(Self.offScaleSizes(in: "a(TallyType.serif(17), TallyType.sans(14))").count, 1, "sans is checked on a serif line")
        XCTAssertEqual(Self.offScaleSizes(in: "TallyIcon(icon, size: 14)").count, 0, "icon sizes are not type")
    }

    func testNoTextSitsBetweenTheSteps() throws {
        let tests = URL(fileURLWithPath: #filePath)
        let package = tests.deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        var offenders: [String] = []
        for root in [package.appendingPathComponent("Sources"), package.deletingLastPathComponent().appendingPathComponent("App/Sources")] {
            guard let walker = FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil) else { continue }
            for case let url as URL in walker where url.pathExtension == "swift" {
                let source = try String(contentsOf: url, encoding: .utf8)
                for hit in Self.offScaleSizes(in: source) {
                    offenders.append("\(url.lastPathComponent):\(hit.line): \(hit.size) pt")
                }
            }
        }
        XCTAssertEqual(offenders, [], "text sizes belong to the 25 / 13 / 12 / 11 scale")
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

    // Text must not shrink under the floor: `.minimumScaleFactor(f)` on text of
    // size N renders at N*f. The size is the nearest `sans(N` in the six lines
    // above (11 when none is found, the smallest size in use).
    static func shrunkBelowFloor(in source: String, floor: Double = 11) -> [(line: Int, text: String)] {
        let factor = try! NSRegularExpression(pattern: #"minimumScaleFactor\(\s*([0-9]*\.?[0-9]+)"#)
        let size = try! NSRegularExpression(pattern: #"(?:sans|serif)\(\s*([0-9]+(?:\.[0-9]+)?)"#)
        let lines = source.components(separatedBy: "\n")
        var found: [(Int, String)] = []
        for (index, line) in lines.enumerated() {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix("//") { continue }
            guard let match = factor.firstMatch(in: line, range: NSRange(line.startIndex..., in: line)),
                  let r = Range(match.range(at: 1), in: line), let f = Double(line[r]) else { continue }
            var base = 11.0
            for back in stride(from: index, through: max(0, index - 6), by: -1) {
                let above = lines[back]
                if let m = size.firstMatch(in: above, range: NSRange(above.startIndex..., in: above)),
                   let sr = Range(m.range(at: 1), in: above), let n = Double(above[sr]) { base = n; break }
            }
            if base * f < floor { found.append((index + 1, trimmed)) }
        }
        return found
    }

    func testTheShrinkScannerSeesTextScaledUnderTheFloor() {
        XCTAssertEqual(Self.shrunkBelowFloor(in: "Text(x).font(TallyType.sans(11))\n.minimumScaleFactor(0.9)").count, 1)
        XCTAssertEqual(Self.shrunkBelowFloor(in: "Text(x).font(TallyType.sans(13))\n.minimumScaleFactor(0.9)").count, 0, "11.7 pt clears the floor")
        XCTAssertEqual(Self.shrunkBelowFloor(in: "Text(x)\n.minimumScaleFactor(1)").count, 0)
        XCTAssertEqual(Self.shrunkBelowFloor(in: "Text(x).font(TallyType.serif(19, weight: w))\n.minimumScaleFactor(0.8)").count, 0, "15.2 pt serif clears the floor")
    }

    func testNoTextShrinksBelowTheElevenPointFloor() throws {
        let tests = URL(fileURLWithPath: #filePath)
        let package = tests.deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        var offenders: [String] = []
        for root in [package.appendingPathComponent("Sources"), package.deletingLastPathComponent().appendingPathComponent("App/Sources")] {
            guard let walker = FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil) else { continue }
            for case let url as URL in walker where url.pathExtension == "swift" {
                let source = try String(contentsOf: url, encoding: .utf8)
                for hit in Self.shrunkBelowFloor(in: source) { offenders.append("\(url.lastPathComponent):\(hit.line)") }
            }
        }
        XCTAssertEqual(offenders, [], "minimumScaleFactor must not take text under 11 pt")
    }
}
