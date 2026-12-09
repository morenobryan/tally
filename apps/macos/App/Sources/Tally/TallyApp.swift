// Entry point (SwiftUI lifecycle). Order matters:
//   1. the interface language and the Rust-backed translator,
//   2. fonts (unless the bundle's ATSApplicationFontsPath already did it),
//   3. the session (dev vault or, in release, the real vault),
//   4. the global capture panel (hotkey, ⇧⌘N),
// then one window: the app, or the startup error, plus the Settings window
// (⌘,) with its Calendar pane, empty when startup failed.
//
// See Core/SessionLauncher.swift for TALLY_DEV_VAULT_DIR and the DEBUG guard.
// TALLY_DEV_QUIT_AFTER=<seconds> quits on a timer, for scripted runs.
// TALLY_DEV_HOTKEY=<spec|none> picks a development run's capture hotkey
// (default ctrl+alt+cmd+space; ⌥Space is refused, see CaptureAdapter.swift).

import CoreText
import SwiftUI
import TallyUI

@main
struct TallyApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate

    init() {
        AppLaunch.start()
    }

    // SceneBuilder has no `if`: one Window whose title, size, content and
    // commands follow how launch went. The startup error window
    // (`run_startup_error`) gets no ShellCommands: only the app menu items.
    var body: some Scene {
        Window(AppLaunch.windowTitle, id: AppLaunch.app != nil ? AppLaunch.mainWindowID : "startup-error") {
            if let app = AppLaunch.app {
                MainWindowContent(app: app)
            } else {
                StartupErrorContent()
            }
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(AppLaunch.app != nil ? ShellWindowMetrics.defaultSize : ShellWindowMetrics.startupErrorSize)
        .defaultPosition(.center)
        .windowResizability(.contentMinSize)
        .commands {
            if AppLaunch.app != nil { ShellCommands() }
        }

        Settings {
            SettingsContent()
        }
    }
}

/// The running app's parts, built once at launch.
@MainActor
final class RunningApp {
    let core: TallyCore
    let shell: ShellAdapter
    let capture: CaptureController
    /// The Settings window's Calendar pane.
    let calendarSettings: CalendarSettingsAdapter

    init(core: TallyCore) {
        self.core = core
        shell = ShellAdapter(core: core)
        calendarSettings = CalendarSettingsAdapter(core: core)
        let hotkey = CaptureHotkeyChoice.spelling(devVault: core.devVaultPath != nil)
        capture = CaptureController.install(
            backend: CaptureAdapter(core: core),
            hotkey: hotkey,
            prewarm: false,
            returnToList: { AppLaunch.showMainWindow() }
        )
        shell.captureController = capture
        ShellRegistry.shared.capture = capture
    }
}

/// What launching produced: the app, or why it could not open.
@MainActor
enum AppLaunch {
    static let mainWindowID = "main"
    static var windowTitle: String { app != nil ? "Tally" : StartupErrorView.windowTitle }
    private(set) static var app: RunningApp?
    private(set) static var failure: StartupFailure?
    /// SwiftUI's action that reopens the main window after it was closed.
    static var openMainWindow: OpenWindowAction?

    /// The open core, for the app delegate's quit handling.
    static var core: TallyCore? { app?.core }

    static func start() {
        guard app == nil, failure == nil else { return }
        // Draw text without macOS font smoothing (stem darkening), as the
        // former Rust UI did: with it, Newsreader and Instrument Sans render a
        // step heavier than the theme's weights. A registered default, so a
        // `defaults write dev.tally AppleFontSmoothing` still overrides it.
        UserDefaults.standard.register(defaults: ["AppleFontSmoothing": 0])
        RustLocalization.install()
        TablerIcons.prewarm()
        registerFontsIfNeeded()
        scheduleScriptedQuit()
        switch SessionLauncher.open() {
        case .success(let opened):
            if let path = opened.devVaultPath {
                log("dev vault \(path)")
            }
            log("startup: \(opened.session.startupTrace())")
            let core = TallyCore(opened)
            if let name = ProcessInfo.processInfo.environment["TALLY_DEV_SCREEN"],
               let mode = AppMode(rawValue: name), mode != core.mode {
                core.show(mode)
            }
            app = RunningApp(core: core)
            log("showing \(core.mode.rawValue) with \(core.list.rows.count) list rows")
        case .failure(let failure):
            for line in failure.diagnostic.split(separator: "\n") {
                log(String(line))
            }
            self.failure = failure
        }
    }

    /// Try Again on the startup error: runs the whole startup open again.
    ///
    /// Launches a new instance of this app with the same arguments and
    /// environment (so `TALLY_DEV_VAULT_DIR` and `TALLY_DEV_SEED` carry over),
    /// and quits this one only once the launch succeeded. The window scene
    /// (title, size, commands, the hotkey and capture panel `RunningApp`
    /// installs) is built once from how launch went, so only a new launch gives
    /// a recovered vault the normal app. On failure this process stays up and
    /// `onFailure` gets the reason to show.
    static func retryStartup(onFailure: @escaping @MainActor (String) -> Void) {
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.createsNewApplicationInstance = true
        configuration.arguments = Array(CommandLine.arguments.dropFirst())
        configuration.environment = ProcessInfo.processInfo.environment
        NSWorkspace.shared.openApplication(at: Bundle.main.bundleURL, configuration: configuration) { _, error in
            Task { @MainActor in
                if let error {
                    log("could not relaunch: \(error)")
                    onFailure(error.localizedDescription)
                } else {
                    NSApp.terminate(nil)
                }
            }
        }
    }

    /// Brings the main window forward, reopening it when it was closed
    /// (dock click, Show List, a capture that came from Tally closing).
    static func showMainWindow() {
        guard app != nil else { return }
        if let window = mainWindow() {
            if window.isMiniaturized { window.deminiaturize(nil) }
            window.makeKeyAndOrderFront(nil)
        } else {
            openMainWindow?(id: mainWindowID)
        }
        NSApp.activate()
    }

    /// The first time the main window appears: put it in front of every
    /// other app's windows, then ask to activate. Since macOS 14 activation
    /// is cooperative, so a launch the system doesn't credit to the user (a
    /// login item, a launch from another app or a script) is refused and the
    /// window would open behind whatever is in front. Ordering the window
    /// front regardless is always allowed, so Tally is at least visible and
    /// the first click lands in it.
    static func bringForwardAtLaunch() {
        guard !broughtForward else { return }
        broughtForward = true
        bringForward(attempt: 0)
    }

    /// SwiftUI shows the window a few turns after its content appears, so
    /// try every 50 ms for up to two seconds until it is on screen.
    private static func bringForward(attempt: Int) {
        guard let window = mainWindow(), window.isVisible else {
            if attempt < 40 {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { bringForward(attempt: attempt + 1) }
            } else {
                log("launch: main window never became visible to bring forward")
            }
            return
        }
        window.makeKeyAndOrderFront(nil)
        window.orderFrontRegardless()
        NSApp.activate()
        if ProcessInfo.processInfo.environment["TALLY_TRACE"] == "1" {
            log("launch: window brought forward after \(attempt) retries; active=\(NSApp.isActive)")
        }
    }

    private static var broughtForward = false

    /// The shell's window, if it exists (closed SwiftUI windows are released).
    static func mainWindow() -> NSWindow? {
        NSApp.windows.first { window in
            !(window is NSPanel) && window.canBecomeMain && window.contentView != nil
                && (window.isVisible || window.isMiniaturized)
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

/// The main window: the shell, plus the launch-time work that needs a frame.
private struct MainWindowContent: View {
    let app: RunningApp
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        AppRootView(core: app.core, shell: app.shell)
            .frame(minWidth: ShellWindowMetrics.minimumSize.width,
                   minHeight: ShellWindowMetrics.minimumSize.height)
            .onAppear {
                AppLaunch.openMainWindow = openWindow
                AppLaunch.bringForwardAtLaunch()
                app.core.startWakes()
                // Like `schedule_prewarm`: let the first frame go out first.
                DispatchQueue.main.async { app.capture.prewarm() }
                reportHotkey()
                #if DEBUG
                DevDriver.startIfRequested(app)
                #endif
            }
    }

    /// An unavailable hotkey is logged; local capture (⇧⌘N) keeps working.
    private func reportHotkey() {
        switch app.capture.hotkeyStatus {
        case .registered(let spec), .confirmed(let spec):
            AppLaunch.log("capture hotkey \(spec) registered")
        case .unavailable(let reason):
            AppLaunch.log("capture hotkey unavailable (\(reason)); ⇧⌘N still opens capture")
        case .none:
            AppLaunch.log("no capture hotkey; ⇧⌘N opens capture")
        }
    }
}

/// The Settings window: the Calendar pane, or nothing when startup failed.
private struct SettingsContent: View {
    var body: some View {
        if let app = AppLaunch.app {
            CalendarSettingsView(backend: app.calendarSettings)
                .frame(width: 520, height: 560)
        } else {
            EmptyView()
        }
    }
}

/// The startup error window (`run_startup_error`).
private struct StartupErrorContent: View {
    @State private var retryFailure: String?

    var body: some View {
        if let failure = AppLaunch.failure {
            StartupErrorView(
                error: StartupErrorModel(message: failure.message, recovery: failure.recovery),
                retryFailure: retryFailure,
                perform: { action in
                    switch action {
                    case .quit: NSApp.terminate(nil)
                    case .retry:
                        retryFailure = nil
                        AppLaunch.retryStartup { retryFailure = LF("Could not restart Tally. {}", $0) }
                    }
                }
            )
            .frame(minWidth: 480, minHeight: 240)
        }
    }
}
