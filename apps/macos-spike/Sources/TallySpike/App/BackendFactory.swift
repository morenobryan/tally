// Chooses the backend. TALLY_SPIKE_BACKEND=mock (default) or rust.
//
// rust opens the spike vault (~/Library/Application Support/TallySpike)
// through the UniFFI bridge; see Bridge/RustBackend.swift for TALLY_SPIKE_SEED,
// TALLY_SPIKE_RESEED and TALLY_SPIKE_BRIDGE_FULL. If it cannot be opened, the
// error is logged and the mock is used. Whatever is returned is wrapped in
// TimedBackend so every call's cost is measured.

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
        do {
            backend = try RustBackend.open(.fromEnvironment())
        } catch {
            Trace.log("backend: could not open the Rust bridge (\(RustBackend.message(of: error))); using the mock")
            backend = MockBackend(rowCount: MockBackend.requestedRowCount())
        }
    default:
        Trace.log("backend: unknown TALLY_SPIKE_BACKEND=\(choice); using the mock")
        backend = MockBackend(rowCount: MockBackend.requestedRowCount())
    }
    let rows = backend.snapshot().rows.count
    LaunchTimer.markBackend(seconds: Trace.now() - start, rows: rows)
    return TimedBackend(backend)
}
