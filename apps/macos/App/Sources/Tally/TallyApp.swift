// Entry point (SwiftUI lifecycle). Order matters:
//   1. the interface language and the Rust-backed translator,
//   2. fonts (unless the bundle's ATSApplicationFontsPath already did it),
//   3. the session (dev vault or, in release, the real vault),
// then one window showing either the app or the startup error.
//
// See Core/SessionLauncher.swift for TALLY_DEV_VAULT_DIR and the DEBUG guard.
// TALLY_DEV_QUIT_AFTER=<seconds> quits on a timer, for scripted runs.

import CoreText
import SwiftUI
import TallyUI

@main
struct TallyApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate

    init() {
        AppLaunch.start()
    }

    var body: some Scene {
        Window("Tally", id: "main") {
            AppRoot()
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(width: 1040, height: 720)
        .defaultPosition(.center)
        .windowResizability(.contentMinSize)
    }
}

/// What launching produced: the core, or why it could not open.
@MainActor
enum AppLaunch {
    private(set) static var outcome: Result<TallyCore, StartupFailure>?

    /// The open core, for the app delegate's quit handling.
    static var core: TallyCore? {
        if case .success(let core) = outcome { return core }
        return nil
    }

    static func start() {
        guard outcome == nil else { return }
        RustLocalization.install()
        registerFontsIfNeeded()
        scheduleScriptedQuit()
        switch SessionLauncher.open() {
        case .success(let opened):
            if let path = opened.devVaultPath {
                log("dev vault \(path)")
            }
            log("startup: \(opened.session.startupTrace())")
            let core = TallyCore(opened)
            log("showing \(core.mode.rawValue) with \(core.listRowCount) list rows")
            outcome = .success(core)
        case .failure(let failure):
            for line in failure.diagnostic.split(separator: "\n") {
                log(String(line))
            }
            outcome = .failure(failure)
        }
    }

    /// TALLY_DEV_QUIT_AFTER=<seconds> quits through the normal terminate
    /// path, so scripted runs exercise close-for-quit (and end even when
    /// startup failed).
    private static func scheduleScriptedQuit() {
        guard let raw = ProcessInfo.processInfo.environment["TALLY_DEV_QUIT_AFTER"],
              let seconds = Double(raw) else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds) {
            NSApplication.shared.terminate(nil)
        }
    }

    /// A packaged app registers its fonts through ATSApplicationFontsPath;
    /// `swift run` has no Info.plist, so register them from TallyUI's bundle.
    private static func registerFontsIfNeeded() {
        let fromPlist = Bundle.main.object(forInfoDictionaryKey: "ATSApplicationFontsPath") != nil
        if !fromPlist { TallyFonts.register() }
        if ProcessInfo.processInfo.environment["TALLY_TRACE"] == "1" {
            let families = [PaperInk.serif, PaperInk.sans].map { family -> String in
                let resolved = CTFontCopyFamilyName(CTFontCreateWithName(family as CFString, 14, nil)) as String
                return resolved == family ? "\(family) ok" : "\(family) MISSING (got \(resolved))"
            }
            log("fonts (\(fromPlist ? "ATSApplicationFontsPath" : "registered from TallyUI")): "
                + families.joined(separator: ", "))
        }
    }

    static func log(_ line: String) {
        FileHandle.standardError.write(Data("tally: \(line)\n".utf8))
    }
}

/// The window's content: the app, or the startup error screen.
struct AppRoot: View {
    var body: some View {
        switch AppLaunch.outcome {
        case .success(let core):
            TemporaryRootView(core: core)
                .frame(minWidth: 760, minHeight: 560)
                .onAppear { core.startWakes() }
        case .failure(let failure):
            StartupFailureView(failure: failure)
                .frame(minWidth: 560, minHeight: 360)
        case nil:
            EmptyView()
        }
    }
}
