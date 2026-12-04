// Chooses the backend. TALLY_SPIKE_BACKEND=mock (default) or rust.
//
// Wave 2 plugs the Rust adapter in here: replace the `.rust` branch with
// `RustBackend(...)`. Whatever is returned is wrapped in TimedBackend so every
// call's cost is measured.

import Foundation

@MainActor
func makeBackend() -> any TallyBackend {
    let environment = ProcessInfo.processInfo.environment
    let choice = environment["TALLY_SPIKE_BACKEND"] ?? "mock"
    let start = Trace.now()
    let backend: any TallyBackend
    switch choice {
    case "mock":
        backend = MockBackend(rowCount: MockBackend.requestedRowCount())
    case "rust":
        // Wave 2: return RustBackend(...) here.
        Trace.log("backend: rust is not linked yet; using the mock")
        backend = MockBackend(rowCount: MockBackend.requestedRowCount())
    default:
        Trace.log("backend: unknown TALLY_SPIKE_BACKEND=\(choice); using the mock")
        backend = MockBackend(rowCount: MockBackend.requestedRowCount())
    }
    let rows = backend.snapshot().rows.count
    LaunchTimer.markBackend(seconds: Trace.now() - start, rows: rows)
    return TimedBackend(backend)
}
