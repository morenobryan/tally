// TallyUI's CaptureBackend over TallyCore: `shell_capture`, and undo/redo
// through the shell's own gate (repeat and Rust-side editors). The window's
// Swift-side gate does not apply: the panel is its own key window.

import Foundation
import TallyFFI
import TallyUI

@MainActor
final class CaptureAdapter: CaptureBackend {
    let core: TallyCore

    init(core: TallyCore) {
        self.core = core
    }

    func capture(_ text: String) throws { try core.capture(text) }

    nonisolated func preview(_ text: String) -> String { core.session.shellCapturePreview(text: text) }

    var canUndo: Bool { core.session.shellSnapshot().canUndo }
    var canRedo: Bool { core.session.shellSnapshot().canRedo }

    @discardableResult
    func undoShortcut(isRepeat: Bool) -> Bool {
        let undone = core.session.shellUndo(repeat: isRepeat)
        core.dataChanged()
        return undone
    }

    @discardableResult
    func redoShortcut(isRepeat: Bool) -> Bool {
        let redone = core.session.shellRedo(repeat: isRepeat)
        core.dataChanged()
        return redone
    }
}

/// Which global hotkey this run registers.
@MainActor
enum CaptureHotkeyChoice {
    static let devVariable = "TALLY_DEV_HOTKEY"
    /// Never collides with an installed Tally's ⌥Space.
    static let devDefault = "ctrl+alt+cmd+space"

    /// Release runs on the real vault use ⌥Space. DEBUG builds and dev vaults
    /// use `TALLY_DEV_HOTKEY` (default ⌃⌥⌘Space, "none" for no hotkey) and
    /// refuse ⌥Space, so a development run can never take the real app's key.
    static func spelling(devVault: Bool, environment: [String: String] = ProcessInfo.processInfo.environment)
        -> String?
    {
        guard devVault || isDebugBuild else { return HotkeySpec.defaultCaptureSpelling }
        let wanted = environment[devVariable]?.trimmingCharacters(in: .whitespaces) ?? devDefault
        if wanted.isEmpty || wanted == "none" { return nil }
        if let spec = try? HotkeySpec.parse(wanted), spec == HotkeySpec.defaultCapture {
            AppLaunch.log("refusing \(wanted) in a development run; using \(devDefault)")
            return devDefault
        }
        return wanted
    }

    /// Whether this is a DEBUG build. A computed property rather than an
    /// inline `#if`, so the release branch above is not flagged as dead code
    /// in debug builds.
    private static var isDebugBuild: Bool {
        #if DEBUG
        true
        #else
        false
        #endif
    }
}
