// The sound a completed task makes. The list plays it the moment a task is
// completed (↵, the circle, the context menu), not when the strike-through
// animation ends, so it answers the action. Tally ▸ Sound on Complete turns
// it off; the choice is kept in UserDefaults.

import AppKit

@MainActor
public enum CompletionSound {
    /// The UserDefaults key behind Tally ▸ Sound on Complete.
    public static let defaultsKey = "completionSound"

    /// On unless turned off from the menu.
    public static var isEnabled: Bool {
        UserDefaults.standard.object(forKey: defaultsKey) as? Bool ?? true
    }

    /// A short system chime, quieter than an alert.
    private static let sound: NSSound? = {
        let sound = NSSound(named: "Glass")
        sound?.volume = 0.5
        return sound
    }()

    /// Plays the chime when enabled; a rapid second completion restarts it.
    public static func play() {
        guard isEnabled, let sound else { return }
        if sound.isPlaying { sound.stop() }
        sound.play()
    }
}
