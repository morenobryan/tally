// Entry point: one window that looks like Tally's (traffic lights floating over
// the content, Paper & Ink background), bundled fonts registered before the
// first render, and the backend chosen by makeBackend().
//
// Environment:
//   TALLY_SPIKE_BACKEND=mock|rust   which backend (rust: the spike vault over the UniFFI bridge)
//   TALLY_SPIKE_SEED=N              rust: tasks to seed an empty vault with (default 200)
//   TALLY_SPIKE_RESEED=1            rust: replace the spike vault with a fresh seed first
//   TALLY_SPIKE_BRIDGECHECK=1       time scripted bridge calls at 200/5k/50k, then exit (no window)
//   TALLY_SPIKE_ROWS=N              mock task count (default 60)
//   TALLY_SPIKE_AUTOPILOT=1         press a fixed key sequence, print latency, quit
//   TALLY_SPIKE_AUTOPILOT_KEYS=...  override the sequence ("100xdown,100xup,50xj,50xk")
//   TALLY_SPIKE_LATENCY_EVERY=N     print key latency every N keys (default 100, 0 = only on quit)
//   TALLY_SPIKE_TRACE=0             silence the timing lines
//   TALLY_SPIKE_SELFTEST=1          check and time the mock backend, then exit (no window)
//   TALLY_SPIKE_DEMO=details        show the details-modal prototype instead of the list
//   TALLY_SPIKE_CAPTURE=1           install the capture-overlay prototype and its global hotkey

import SwiftUI

@main
struct TallySpikeApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @State private var backend: any TallyBackend

    init() {
        LaunchTimer.markMain()
        if MockSelfTest.requested { exit(MockSelfTest.run()) }
        if BridgeCheck.requested { exit(BridgeCheck.run()) }
        Fonts.registerBundled()
        if ProcessInfo.processInfo.environment["TALLY_SPIKE_CAPTURE"] == "1" {
            CaptureController.install()
        }
        _backend = State(initialValue: makeBackend())
    }

    var body: some Scene {
        Window("Tally Spike", id: "main") {
            if ProcessInfo.processInfo.environment["TALLY_SPIKE_DEMO"] == "details" {
                DetailsDemoView()
            } else {
                ShellView(backend: backend)
            }
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(width: WindowMetrics.defaultSize.width, height: WindowMetrics.defaultSize.height)
        .defaultPosition(.center)
        .windowResizability(.contentMinSize)
    }
}

enum WindowMetrics {
    static let defaultSize = CGSize(width: 1040, height: 720)
    static let minimumSize = CGSize(width: 760, height: 560)
}
