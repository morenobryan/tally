// An MCP client changed the vault through the app bridge (Rust's
// `app_bridge`, on its own thread): repaint the window on the main thread,
// as after any write made in the window itself.
//
// A burst of writes (an MCP tool touching several tasks) makes one main-queue
// hop and one refresh: a write that lands while a refresh is already queued
// rides on it, since that refresh reads the vault after it.

import Foundation
import os
import TallyFFI

final class VaultChangeRelay: VaultObserver, @unchecked Sendable {
    private weak var core: TallyCore?
    /// Whether a refresh is queued on the main thread and has not started.
    private let pending = OSAllocatedUnfairLock(initialState: false)

    @MainActor
    init(core: TallyCore) {
        self.core = core
    }

    func vaultChanged() {
        let queued = pending.withLock { pending in
            defer { pending = true }
            return pending
        }
        guard !queued else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            // Cleared first: a write during the refresh queues the next one.
            pending.withLock { $0 = false }
            MainActor.assumeIsolated { self.core?.dataChanged() }
        }
    }
}
