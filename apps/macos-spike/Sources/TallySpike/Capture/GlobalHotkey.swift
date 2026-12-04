// Carbon global hotkey, ported from crates/tally-platform/src/hotkey.rs.
//
// `RegisterEventHotKey` needs no Accessibility or Input Monitoring
// permission and installs no event tap. The handler runs on the main thread
// (it is installed on the application event target), so it can touch AppKit.

import Carbon.HIToolbox
import Foundation

/// A parsed hotkey such as `alt+space` or `ctrl+alt+cmd+space`.
struct HotkeySpec: Equatable, CustomStringConvertible {
    var carbonModifiers: UInt32
    var keyCode: UInt32
    var spelling: String

    /// ⌃⌥⌘Space, not Tally's ⌥Space: Carbon accepts a duplicate registration
    /// silently and the running Tally keeps receiving the presses, so the spike
    /// must never share its hotkey. Override with TALLY_SPIKE_HOTKEY.
    static let defaultCapture = HotkeySpec.parse("ctrl+alt+cmd+space")!

    /// Parses `mod+mod+key`; only `space` is supported as the key, like v0.
    static func parse(_ spec: String) -> HotkeySpec? {
        var mods: UInt32 = 0
        var key: UInt32?
        for raw in spec.split(separator: "+", omittingEmptySubsequences: false) {
            let token = raw.trimmingCharacters(in: .whitespaces).lowercased()
            if token.isEmpty || key != nil { return nil }
            switch token {
            case "alt", "option": mods |= UInt32(optionKey)
            case "cmd", "command": mods |= UInt32(cmdKey)
            case "ctrl", "control": mods |= UInt32(controlKey)
            case "shift": mods |= UInt32(shiftKey)
            case "space": key = UInt32(kVK_Space)
            default: return nil
            }
        }
        guard mods != 0, let key else { return nil }
        return HotkeySpec(carbonModifiers: mods, keyCode: key, spelling: spec.lowercased())
    }

    /// The same modifiers as CGEvent flags, for synthesising the press.
    var cgFlags: CGEventFlags {
        var flags: CGEventFlags = []
        if carbonModifiers & UInt32(optionKey) != 0 { flags.insert(.maskAlternate) }
        if carbonModifiers & UInt32(cmdKey) != 0 { flags.insert(.maskCommand) }
        if carbonModifiers & UInt32(controlKey) != 0 { flags.insert(.maskControl) }
        if carbonModifiers & UInt32(shiftKey) != 0 { flags.insert(.maskShift) }
        return flags
    }

    var description: String { spelling }
}

enum HotkeyError: Error, CustomStringConvertible {
    case handler(OSStatus)
    case register(OSStatus)

    var description: String {
        switch self {
        case .handler(let status): "could not install the Carbon handler (OSStatus \(status))"
        case .register(let status) where status == OSStatus(eventHotKeyExistsErr):
            "the combination is already registered (eventHotKeyExistsErr, \(status)); another app such as Tally may own it"
        case .register(let status): "RegisterEventHotKey failed (OSStatus \(status))"
        }
    }
}

/// Keeps one registered hotkey alive; `unregister()` or deinit releases it.
final class GlobalHotkey {
    /// Called on the main thread with the Carbon event time (seconds since
    /// boot, the same clock as `CACurrentMediaTime`).
    typealias Handler = (_ eventTime: TimeInterval) -> Void

    private var hotKeyRef: EventHotKeyRef?
    private var handlerRef: EventHandlerRef?
    private let handler: Handler
    private static let signature: OSType = 0x544C_4C59 // 'TLLY'

    private init(handler: @escaping Handler) {
        self.handler = handler
    }

    static func register(_ spec: HotkeySpec, handler: @escaping Handler) -> Result<GlobalHotkey, HotkeyError> {
        let hotkey = GlobalHotkey(handler: handler)
        var type = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
        let context = Unmanaged.passUnretained(hotkey).toOpaque()
        let installed = InstallEventHandler(
            GetApplicationEventTarget(),
            { _, event, userData in
                guard let event, let userData else { return OSStatus(eventNotHandledErr) }
                var id = EventHotKeyID()
                let status = GetEventParameter(
                    event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID),
                    nil, MemoryLayout<EventHotKeyID>.size, nil, &id
                )
                guard status == noErr, id.signature == GlobalHotkey.signature else {
                    return OSStatus(eventNotHandledErr)
                }
                let time = GetEventTime(event)
                let me = Unmanaged<GlobalHotkey>.fromOpaque(userData).takeUnretainedValue()
                me.handler(time)
                return noErr
            },
            1, &type, context, &hotkey.handlerRef
        )
        guard installed == noErr else { return .failure(.handler(installed)) }

        let id = EventHotKeyID(signature: signature, id: 1)
        let status = RegisterEventHotKey(
            spec.keyCode, spec.carbonModifiers, id, GetApplicationEventTarget(), 0, &hotkey.hotKeyRef
        )
        guard status == noErr else {
            hotkey.unregister()
            return .failure(.register(status))
        }
        return .success(hotkey)
    }

    func unregister() {
        if let hotKeyRef { UnregisterEventHotKey(hotKeyRef) }
        if let handlerRef { RemoveEventHandler(handlerRef) }
        hotKeyRef = nil
        handlerRef = nil
    }

    deinit { unregister() }
}
