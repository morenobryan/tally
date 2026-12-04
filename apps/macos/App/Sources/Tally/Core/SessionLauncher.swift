// Opens the Rust session: the dev vault when TALLY_DEV_VAULT_DIR is set,
// otherwise (release builds only) the real vault.
//
// Environment:
//   TALLY_DEV_VAULT_DIR=<dir>  open a throwaway vault in <dir> (created if
//                              needed) with a fixed key; never the Keychain.
//   TALLY_DEV_SEED=N           seed an empty <dir> with N synthetic tasks.
//
// SAFETY GUARD: a DEBUG build refuses to start without TALLY_DEV_VAULT_DIR,
// so no development run can open the real vault in
// ~/Library/Application Support/Tally. The production path is not even
// compiled into DEBUG builds.

import Foundation
import TallyFFI

/// Why the app could not open its vault, ready for the startup error view.
struct StartupFailure: Error, Equatable, Sendable {
    let message: String
    let recovery: String
    /// English text for stderr and bug reports.
    let diagnostic: String
}

/// An open session and how it was opened.
struct OpenedSession {
    let session: TallySession
    /// The dev vault's database path, or nil for the real vault.
    let devVaultPath: String?
}

enum SessionLauncher {
    static let devVaultVariable = "TALLY_DEV_VAULT_DIR"
    static let devSeedVariable = "TALLY_DEV_SEED"

    /// The failure a DEBUG build reports when TALLY_DEV_VAULT_DIR is missing.
    static let missingDevVault = StartupFailure(
        message: "Development builds only open a development vault.",
        recovery: "Set \(devVaultVariable) to a folder for a throwaway vault, for example "
            + "TALLY_DEV_VAULT_DIR=$(mktemp -d) TALLY_DEV_SEED=500. "
            + "This guard keeps debug runs away from your real vault.",
        diagnostic: "refusing to start: \(devVaultVariable) is not set in a DEBUG build"
    )

    /// The dev folder this process was asked to use, if any.
    static func devVaultDirectory(_ environment: [String: String]) -> String? {
        guard let dir = environment[devVaultVariable]?.trimmingCharacters(in: .whitespaces),
              !dir.isEmpty else { return nil }
        return dir
    }

    /// Opens the session chosen by the environment. Call after the
    /// interface language is set (Localization+Rust.swift).
    static func open(environment: [String: String] = ProcessInfo.processInfo.environment)
        -> Result<OpenedSession, StartupFailure>
    {
        if let dir = devVaultDirectory(environment) {
            let seed = environment[devSeedVariable].flatMap { UInt32($0) } ?? 0
            return attempt {
                let session = try TallySession.openDev(dir: dir, seed: seed)
                return OpenedSession(session: session, devVaultPath: session.devVaultPath())
            }
        }
        #if DEBUG
        // The guard: never reach TallySession.openProduction from a debug run.
        return .failure(missingDevVault)
        #else
        return attempt { OpenedSession(session: try TallySession.openProduction(), devVaultPath: nil) }
        #endif
    }

    private static func attempt(_ open: () throws -> OpenedSession) -> Result<OpenedSession, StartupFailure> {
        do {
            return .success(try open())
        } catch let StartupError.Failed(message, recovery, diagnostic) {
            return .failure(StartupFailure(message: message, recovery: recovery, diagnostic: diagnostic))
        } catch {
            let text = String(describing: error)
            return .failure(StartupFailure(message: text, recovery: "", diagnostic: text))
        }
    }
}
