import XCTest
@testable import TallyUI

final class CaptureHotkeyTests: XCTestCase {
    /// `hotkey_spec_parses_default`, `the_default_capture_hotkey_is_alt_space`.
    func testDefaultIsAltSpace() throws {
        XCTAssertEqual(HotkeySpec.defaultCaptureSpelling, "alt+space")
        XCTAssertEqual(HotkeySpec.defaultCapture, HotkeySpec(modifiers: .alt, key: .space))
        XCTAssertEqual(try HotkeySpec.parse("alt+space"), HotkeySpec(modifiers: .alt, key: .space))
        XCTAssertThrowsError(try HotkeySpec.parse("alt+nonsense"))
    }

    /// `hotkey_spec_accepts_aliases_and_is_case_insensitive`.
    func testAliasesAndCase() throws {
        XCTAssertEqual(try HotkeySpec.parse("OPTION+Space"), try HotkeySpec.parse("alt+space"))
        XCTAssertEqual(try HotkeySpec.parse("Command+space"), try HotkeySpec.parse("cmd+space"))
        XCTAssertEqual(try HotkeySpec.parse("cmd+space").modifiers, .cmd)
        XCTAssertEqual(try HotkeySpec.parse("ctrl+shift+space").modifiers, [.ctrl, .shift])
        XCTAssertEqual(try HotkeySpec.parse("control+alt+command+space").modifiers, [.ctrl, .alt, .cmd])
        XCTAssertEqual(try HotkeySpec.parse(" ctrl + alt + cmd + space ").description, "ctrl+alt+cmd+space")
    }

    /// `hotkey_spec_rejects_unknown_and_malformed_specs`, with the Rust error kinds.
    func testRejectsMalformedSpecs() {
        let cases: [(String, HotkeyError)] = [
            ("", .emptySpec),
            ("space", .missingModifier),
            ("alt", .missingKey),
            ("alt+", .emptySpec),
            ("alt++space", .emptySpec),
            ("alt+space+space", .unexpectedToken("space")),
            ("alt+space+shift", .unexpectedToken("shift")),
            ("hyper+space", .unknownToken("hyper")),
            ("alt+enter", .unknownToken("enter")),
        ]
        for (spec, expected) in cases {
            XCTAssertThrowsError(try HotkeySpec.parse(spec), "\(spec.debugDescription) should not parse") { error in
                XCTAssertEqual(error as? HotkeyError, expected, spec)
            }
        }
    }

    func testCarbonAndEventFlags() throws {
        let spec = try HotkeySpec.parse("ctrl+alt+cmd+space")
        XCTAssertEqual(spec.carbonKeyCode, 49)
        XCTAssertEqual(spec.cgFlags, [.maskControl, .maskAlternate, .maskCommand])
    }
}
