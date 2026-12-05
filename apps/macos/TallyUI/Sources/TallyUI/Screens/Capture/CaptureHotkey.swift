// The global capture hotkey: parsing (crates/tally-platform/src/hotkey.rs)
// and Carbon registration.
//
// Carbon: SwiftUI and AppKit have no system-wide hotkey API. NSEvent global
// monitors need the Accessibility permission and cannot consume the press;
// `RegisterEventHotKey` needs no permission and installs no event tap, exactly
// like the Rust app (`global-hotkey` uses the same call).

import Carbon.HIToolbox
import Foundation

/// A parsed global hotkey such as `alt+space`.
public struct HotkeySpec: Equatable, Sendable, CustomStringConvertible {
    public struct Modifiers: OptionSet, Sendable, Hashable {
        public let rawValue: UInt8
        public init(rawValue: UInt8) { self.rawValue = rawValue }
        public static let alt = Modifiers(rawValue: 0b0001)
        public static let cmd = Modifiers(rawValue: 0b0010)
        public static let ctrl = Modifiers(rawValue: 0b0100)
        public static let shift = Modifiers(rawValue: 0b1000)
    }

    /// The non-modifier key. v0 only needs Space, like the Rust `KeyCode`.
    public enum Key: Equatable, Sendable {
        case space

        static func parse(_ token: String) -> Key? {
            token == "space" ? .space : nil
        }

        var carbonCode: UInt32 {
            switch self {
            case .space: UInt32(kVK_Space)
            }
        }
    }

    public var modifiers: Modifiers
    public var key: Key

    public init(modifiers: Modifiers, key: Key) {
        self.modifiers = modifiers
        self.key = key
    }

    /// `DEFAULT_CAPTURE_HOTKEY`: the real app's combination.
    public static let defaultCaptureSpelling = "alt+space"
    public static let defaultCapture = try! HotkeySpec.parse(defaultCaptureSpelling)

    /// Parses `mod+mod+key` like `HotkeySpec::parse`: modifiers in any order
    /// before one key, case-insensitive, at least one modifier.
    public static func parse(_ spec: String) throws -> HotkeySpec {
        if spec.trimmingCharacters(in: .whitespaces).isEmpty { throw HotkeyError.emptySpec }
        var modifiers: Modifiers = []
        var key: Key?
        for raw in spec.split(separator: "+", omittingEmptySubsequences: false) {
            let token = raw.trimmingCharacters(in: .whitespaces)
            if token.isEmpty { throw HotkeyError.emptySpec }
            // A second key, or a modifier after the key, is malformed.
            if key != nil { throw HotkeyError.unexpectedToken(token) }
            switch token.lowercased() {
            case "alt", "option": modifiers.insert(.alt)
            case "cmd", "command": modifiers.insert(.cmd)
            case "ctrl", "control": modifiers.insert(.ctrl)
            case "shift": modifiers.insert(.shift)
            default:
                guard let parsed = Key.parse(token.lowercased()) else { throw HotkeyError.unknownToken(token) }
                key = parsed
            }
        }
        if modifiers.isEmpty { throw HotkeyError.missingModifier }
        guard let key else { throw HotkeyError.missingKey }
        return HotkeySpec(modifiers: modifiers, key: key)
    }

    var carbonModifiers: UInt32 {
        var bits: UInt32 = 0
        if modifiers.contains(.alt) { bits |= UInt32(optionKey) }
        if modifiers.contains(.cmd) { bits |= UInt32(cmdKey) }
        if modifiers.contains(.ctrl) { bits |= UInt32(controlKey) }
        if modifiers.contains(.shift) { bits |= UInt32(shiftKey) }
        return bits
    }

    /// The same modifiers as CGEvent flags (dev drivers post the press).
    var cgFlags: CGEventFlags {
        var flags: CGEventFlags = []
        if modifiers.contains(.alt) { flags.insert(.maskAlternate) }
        if modifiers.contains(.cmd) { flags.insert(.maskCommand) }
        if modifiers.contains(.ctrl) { flags.insert(.maskControl) }
        if modifiers.contains(.shift) { flags.insert(.maskShift) }
        return flags
    }

    var carbonKeyCode: UInt32 { key.carbonCode }

    public var description: String {
        var names: [String] = []
        if modifiers.contains(.ctrl) { names.append("ctrl") }
        if modifiers.contains(.alt) { names.append("alt") }
        if modifiers.contains(.shift) { names.append("shift") }
        if modifiers.contains(.cmd) { names.append("cmd") }
        names.append("space")
        return names.joined(separator: "+")
    }
}

/// Why a hotkey could not be parsed or registered (`HotkeyError` in Rust).
public enum HotkeyError: Error, Equatable, CustomStringConvertible {
    case emptySpec
    case unknownToken(String)
    case unexpectedToken(String)
    case missingKey
    case missingModifier
    case register(String)

    public var description: String {
        switch self {
        case .emptySpec: "the hotkey is empty"
        case .unknownToken(let token): "unknown hotkey name: \(token)"
        case .unexpectedToken(let token): "unexpected token after the hotkey key: \(token)"
        case .missingKey: "the hotkey names no key"
        case .missingModifier: "the hotkey needs at least one modifier"
        case .register(let message): "could not register the hotkey: \(message)"
        }
    }
}

/// Keeps one registered Carbon hotkey alive; `unregister()` or deinit releases it.
final class GlobalHotkey {
    /// Called on the main thread with the Carbon event time (seconds since
    /// boot, the clock `CACurrentMediaTime` uses).
    typealias Handler = (_ eventTime: TimeInterval) -> Void

    private var hotKeyRef: EventHotKeyRef?
    private var handlerRef: EventHandlerRef?
    private let handler: Handler
    private let id: UInt32
    private static let signature: OSType = 0x544C_4C59 // 'TLLY'
    nonisolated(unsafe) private static var nextID: UInt32 = 1

    private init(id: UInt32, handler: @escaping Handler) {
        self.id = id
        self.handler = handler
    }

    /// Registers `spec`. Must run on the main thread: the handler is installed
    /// on the application event target and runs there.
    ///
    /// Carbon returns `noErr` when another process already owns the combination,
    /// and WindowServer keeps delivering presses to that owner. Success here only
    /// means "not refused"; a press arriving is the only proof of ownership.
    static func register(_ spec: HotkeySpec, handler: @escaping Handler) -> Result<GlobalHotkey, HotkeyError> {
        let hotkey = GlobalHotkey(id: nextID, handler: handler)
        nextID += 1
        var type = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
        let context = Unmanaged.passUnretained(hotkey).toOpaque()
        let installed = InstallEventHandler(
            GetApplicationEventTarget(),
            { _, event, userData in
                guard let event, let userData else { return OSStatus(eventNotHandledErr) }
                var hotKeyID = EventHotKeyID()
                let status = GetEventParameter(
                    event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID),
                    nil, MemoryLayout<EventHotKeyID>.size, nil, &hotKeyID
                )
                let me = Unmanaged<GlobalHotkey>.fromOpaque(userData).takeUnretainedValue()
                guard status == noErr, hotKeyID.signature == GlobalHotkey.signature, hotKeyID.id == me.id else {
                    return OSStatus(eventNotHandledErr)
                }
                me.handler(GetEventTime(event))
                return noErr
            },
            1, &type, context, &hotkey.handlerRef
        )
        guard installed == noErr else {
            return .failure(.register("could not install the Carbon handler (OSStatus \(installed))"))
        }
        let status = RegisterEventHotKey(
            spec.carbonKeyCode, spec.carbonModifiers, EventHotKeyID(signature: signature, id: hotkey.id),
            GetApplicationEventTarget(), 0, &hotkey.hotKeyRef
        )
        guard status == noErr else {
            hotkey.unregister()
            if status == OSStatus(eventHotKeyExistsErr) {
                return .failure(.register("the combination is already registered in this process"))
            }
            return .failure(.register("RegisterEventHotKey failed (OSStatus \(status))"))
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
