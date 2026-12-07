// An MCP client changed the vault through the app bridge (Rust's
// `app_bridge`, on its own thread): repaint the window on the main thread,
// as after any write made in the window itself.

import Foundation
import TallyFFI

final class VaultChangeRelay: VaultObserver, @unchecked Sendable {
    private weak var core: TallyCore?

    @MainActor
    init(core: TallyCore) {
        self.core = core
    }

    func vaultChanged() {
        DispatchQueue.main.async { [weak self] in
            MainActor.assumeIsolated { self?.core?.dataChanged() }
        }
    }
}
