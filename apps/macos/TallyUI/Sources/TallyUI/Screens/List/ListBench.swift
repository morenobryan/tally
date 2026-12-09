// Development-only switches for the list gallery: the SwiftUI `List`
// comparison variant, a key autopilot that posts synthetic CGEvents to this
// process, and the held-↓ main-thread timing used to justify the
// NSTableView (see TaskTable.swift). Everything is env-gated and inert in the
// app.
//
//   TALLY_LIST_ROWS=50000          rows in the mock (default 60)
//   TALLY_LIST_FILTER=project      start in a project view (headings, header);
//                                  also inbox | today | waiting | empty
//   TALLY_LIST_IMPL=swiftui        draw rows with a SwiftUI List instead
//   TALLY_GALLERY_LIST_SNOOZED=1   a short list with View ▸ Show Snoozed on and
//                                  snoozed rows at the bottom (=select also
//                                  selects the first snoozed row; =meta leaves
//                                  Show Snoozed off, so the header shows its
//                                  "· 3 snoozed" link)
//   TALLY_REDUCE_MOTION=1          behave as if Reduce Motion were on
//   TALLY_LIST_KEYS=steps          run steps, log state after each, then quit:
//       <n>x<key>   key: down up left right j k return esc space n cmdk s x d b tab
//                   question backspace, 1–4 (priority), cmd1–cmd6 (sidebar rows and
//                   screens), cmdz cmdshiftz (undo, redo)
//       type:<text> one key per character (`_` is a space)
//       held:<n>    n ↓ presses ~30 per second (a held key), each timed from
//                   dispatch to the end of the run-loop turn. Synthetic
//                   auto-repeat events are not delivered, so set
//                   TALLY_LIST_HELD_PLAIN=1 to send plain presses (the list
//                   treats ↓ presses and repeats alike)
//       time:on … time:off:<label>   time every key in between the same way
//                   (p50/p95/p99/max; the run ends with a `total` line over
//                   every timed key)
//       click:<slot> dclick:<slot> rclick:<slot> check:<slot>  (check = the
//                   completion circle), drag:<slot>/<x>/<y>, wclick:<x>/<y>,
//                   wrclick:<x>/<y> (window points from the top left). Mouse
//                   steps are NSEvents sent to the window, never the cursor.
//       do:<action> a window action the host performs, timed like a key (the
//                   app: list day focus waiting triage, today inbox all,
//                   undo redo; posted ⌘ keys do not reach SwiftUI's menus)
//       wait:<ms>   pause;  log:<label>  print state
//       shot:<label> log "shot <label>" and pause 1.5 s for a screenshot
//       filter:<all|inbox|today|waiting|project>
//   TALLY_LIST_KEEP_OPEN=1         do not quit after the steps

import AppKit
import CoreGraphics
import QuartzCore
import SwiftUI

enum ListGalleryOptions {
    static let env = ProcessInfo.processInfo.environment
    static let useSwiftUIList = env["TALLY_LIST_IMPL"] == "swiftui"
    static let forceReduceMotion = env["TALLY_REDUCE_MOTION"] == "1"
    static let rowCount = Int(env["TALLY_LIST_ROWS"] ?? "") ?? 60
    static let filter = env["TALLY_LIST_FILTER"] ?? "all"
    static let steps = env["TALLY_LIST_KEYS"]
    static let snoozed = env["TALLY_GALLERY_LIST_SNOOZED"]
    static let keepOpen = env["TALLY_LIST_KEEP_OPEN"] == "1"
}

// MARK: - SwiftUI List variant (comparison only)

/// The rows as a SwiftUI `List` with SwiftUI rows, kept only to re-measure
/// whether SwiftUI can meet the 50k bar. Selection and keys go through the
/// same model as the table.
struct SwiftUIListProbe: View {
    let model: TaskListScreenModel

    // Arranged so a selection move does not re-evaluate the List itself:
    // only `model.rows` is read here; each row and the scroller read the
    // selection on their own.
    var body: some View {
        ScrollViewReader { proxy in
            List(model.rows) { row in
                ProbeRow(row: row, model: model)
                    .listRowInsets(EdgeInsets())
                    .listRowSeparator(.hidden)
                    .listRowBackground(Color.clear)
                    .id(row.id)
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .environment(\.defaultMinListRowHeight, PaperInk.rowHeight)
            .background(ProbeScroller(model: model, proxy: proxy))
        }
    }
}

private struct ProbeScroller: View {
    let model: TaskListScreenModel
    let proxy: ScrollViewProxy

    var body: some View {
        Color.clear.onChange(of: model.selected) { _, id in
            if let id { proxy.scrollTo(id) }
        }
    }
}

private struct ProbeRow: View {
    let row: TaskList.Row
    let model: TaskListScreenModel

    var body: some View {
        let selected = model.selected == row.id
        HStack(spacing: 12) {
            Capsule().fill(selected ? PaperInk.accent : .clear).frame(width: 2, height: 26)
            Circle().strokeBorder(selected ? PaperInk.accent : PaperInk.faint, lineWidth: 1).frame(width: 15, height: 15)
                .frame(width: 24, height: 24)
            Circle().fill(PaperInk.priority(row.priorityLevel)).frame(width: 6, height: 6)
            InlineMarkdownText(row.titleSpans, look: .title(color: selected ? PaperInk.selectedText : PaperInk.text))
            Spacer(minLength: 12)
            Text(row.displayMeta).font(TallyType.meta).foregroundStyle(PaperInk.muted).lineLimit(1)
        }
        .padding(.leading, 6)
        .padding(.trailing, 16)
        .frame(height: PaperInk.rowHeight - 2)
        .background(RoundedRectangle(cornerRadius: 6).fill(selected ? PaperInk.selected : .clear))
        .padding(.horizontal, 8)
        .padding(.vertical, 1)
        .contentShape(Rectangle())
        .onTapGesture { model.select(row.id) }
    }
}

// MARK: - Autopilot

@MainActor
final class ListAutopilot {
    static var current: ListAutopilot?
    /// The project `filter:project` opens (the mock's by default).
    static var projectID: () -> String = { "pr-planning" }
    /// What a `do:<action>` step asks of the host (the app's window actions).
    static var perform: (String) -> Void = { _ in }

    private enum Step {
        case key(code: CGKeyCode, chars: String, flags: CGEventFlags, label: String)
        case held(Int)
        case mouse(kind: String, slot: Int)
        case wait(Double)
        case log(String)
        case filter(String)
        case timing(String?)
        case perform(String)
    }

    private let model: TaskListScreenModel
    private let intents: () -> [String]
    private var steps: [Step]
    private var index = 0

    // Held-key timing.
    private var monitor: Any?
    private var observer: CFRunLoopObserver?
    private var pendingStart: CFTimeInterval?
    /// The step that posted the key being timed (`type` for typed text).
    private var keyLabel = "held"
    private var pendingLabel = "held"
    /// Every timed key by its step, for the per-key lines `finish` prints.
    private var byKey: [String: [Double]] = [:]
    private var samples: [Double] = []

    static func start(model: TaskListScreenModel, intents: @escaping () -> [String]) {
        guard current == nil, let spec = ListGalleryOptions.steps else { return }
        let pilot = ListAutopilot(model: model, intents: intents, spec: spec)
        current = pilot
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.0) { pilot.next() }
    }

    private init(model: TaskListScreenModel, intents: @escaping () -> [String], spec: String) {
        self.model = model
        self.intents = intents
        steps = spec.split(separator: ",").flatMap { Self.parse(String($0)) }
    }

    private static func parse(_ raw: String) -> [Step] {
        if raw.hasPrefix("do:") { return [.perform(String(raw.dropFirst(3)))] }
        if raw.hasPrefix("wait:") { return [.wait((Double(raw.dropFirst(5)) ?? 0) / 1000)] }
        if raw.hasPrefix("log:") { return [.log(String(raw.dropFirst(4)))] }
        if raw.hasPrefix("shot:") { return [.log("shot " + raw.dropFirst(5)), .wait(1.5)] }
        if raw.hasPrefix("held:") { return [.held(Int(raw.dropFirst(5)) ?? 100)] }
        if raw == "time:on" { return [.timing(nil)] }
        if raw.hasPrefix("time:off:") { return [.timing(String(raw.dropFirst(9)))] }
        if raw.hasPrefix("filter:") { return [.filter(String(raw.dropFirst(7)))] }
        for kind in ["click", "dclick", "rclick", "check"] where raw.hasPrefix(kind + ":") {
            return [.mouse(kind: kind, slot: Int(raw.dropFirst(kind.count + 1)) ?? 0)]
        }
        if raw.hasPrefix("wclick:") {
            return [.mouse(kind: "wclick/" + raw.dropFirst(7), slot: 0)]
        }
        if raw.hasPrefix("wrclick:") {
            return [.mouse(kind: "wrclick/" + raw.dropFirst(8), slot: 0)]
        }
        if raw.hasPrefix("drag:") {
            // drag:<slot>/<x>/<y>
            let parts = raw.dropFirst(5).split(separator: "/")
            return [.mouse(kind: "drag/" + parts.dropFirst().joined(separator: "/"), slot: Int(parts.first ?? "") ?? 0)]
        }
        if raw.hasPrefix("type:") {
            return raw.dropFirst(5).map { ch in
                let text = ch == "_" ? " " : String(ch)
                return .key(code: text == " " ? 49 : 0, chars: text, flags: [], label: "type \(text)")
            }
        }
        var count = 1
        var name = raw
        if let x = raw.firstIndex(of: "x"), let n = Int(raw[..<x]) {
            count = n
            name = String(raw[raw.index(after: x)...])
        }
        guard let key = key(named: name) else { return [.log("unknown step \(raw)")] }
        return Array(repeating: key, count: count)
    }

    private static func key(named name: String) -> Step? {
        func fn(_ scalar: Int) -> String { String(Character(UnicodeScalar(scalar)!)) }
        let spec: (CGKeyCode, String, CGEventFlags)? = switch name {
        case "down": (125, fn(NSDownArrowFunctionKey), [.maskNumericPad, .maskSecondaryFn])
        case "up": (126, fn(NSUpArrowFunctionKey), [.maskNumericPad, .maskSecondaryFn])
        case "return": (36, "\r", [])
        case "esc": (53, "\u{1b}", [])
        case "space": (49, " ", [])
        case "tab": (48, "\t", [])
        case "backspace": (51, "\u{7f}", [])
        case "cmdk": (40, "k", [.maskCommand])
        case "question": (44, "?", [.maskShift])
        case "j": (38, "j", [])
        case "k": (40, "k", [])
        case "n": (45, "n", [])
        case "s": (1, "s", [])
        case "x": (7, "x", [])
        case "d": (2, "d", [])
        case "b": (11, "b", [])
        case "left": (123, fn(NSLeftArrowFunctionKey), [.maskNumericPad, .maskSecondaryFn])
        case "right": (124, fn(NSRightArrowFunctionKey), [.maskNumericPad, .maskSecondaryFn])
        case "cmdz": (6, "z", [.maskCommand])
        case "cmdshiftz": (6, "z", [.maskCommand, .maskShift])
        default: digit(name)
        }
        guard let (code, chars, flags) = spec else { return nil }
        return .key(code: code, chars: chars, flags: flags, label: name)
    }

    /// `1`–`4` (priority) and `cmd1`–`cmd6` (the sidebar's fixed rows and
    /// screens, see ShellShortcuts).
    private static func digit(_ name: String) -> (CGKeyCode, String, CGEventFlags)? {
        let command = name.hasPrefix("cmd")
        guard let digit = Int(command ? String(name.dropFirst(3)) : name), (1...6).contains(digit) else { return nil }
        let codes: [CGKeyCode] = [18, 19, 20, 21, 23, 22]
        return (codes[digit - 1], String(digit), command ? [.maskCommand] : [])
    }

    private func next() {
        guard index < steps.count else {
            finish()
            return
        }
        // Other apps (parallel test windows) can take activation between
        // steps; synthetic keys only reach the key window of an active app.
        if !NSApp.isActive || NSApp.keyWindow == nil {
            NSApp.activate(ignoringOtherApps: true)
            NSApp.windows.first { $0.canBecomeKey && $0.isVisible }?.makeKeyAndOrderFront(nil)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { self.next() }
            return
        }
        let step = steps[index]
        index += 1
        switch step {
        case let .key(code, chars, flags, label):
            keyLabel = label.hasPrefix("type ") ? "type" : label
            post(code: code, chars: chars, flags: flags, isRepeat: false)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) { self.next() }
        case let .held(count):
            startTiming()
            held(remaining: count, first: true)
        case let .timing(label):
            if let label { stopTiming(label: label) } else { startTiming() }
            next()
        case let .mouse(kind, slot):
            mouse(kind: kind, slot: slot)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { self.next() }
        case let .perform(action):
            // Timed like a key: from the call to the end of the run-loop turn.
            keyLabel = "do:" + action
            if monitor != nil {
                pendingStart = CACurrentMediaTime()
                pendingLabel = keyLabel
            }
            Self.perform(action)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) { self.next() }
        case let .wait(seconds):
            DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { self.next() }
        case let .log(label):
            print("list-pilot \(label): \(describe())")
            fflush(stdout)
            next()
        case let .filter(name):
            let filter: TaskList.ViewFilter = switch name {
            case "inbox": .inbox
            case "today": .today
            case "waiting": .waiting
            case "project": .project(ListAutopilot.projectID())
            default: .all
            }
            model.chooseFilter(filter)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) { self.next() }
        }
    }

    private func describe() -> String {
        let title = model.selected.flatMap { id in model.rows.firstIndex { $0.id == id }.map { "#\($0) " + model.rows[$0].title } } ?? "nil"
        return "focus=\(model.focus.map { "\($0)" } ?? "nil") selected=\"\(title)\" rows=\(model.rows.count) slots=\(model.slots.count) "
            + "query=\"\(model.query)\" search=\"\(model.searchText)\" composer=\"\(model.composerText)\" notice=\(model.notice ?? "nil") "
            + "picker=\(model.delegatePicker.map { "\($0.query)|\($0.selected)|\($0.matches.map(\.name))" } ?? "nil") "
            + "completing=\(model.completing.count) wip=\(model.wip.started)/\(model.wip.cap) filter=\(model.viewFilter) "
            + "dragging=\(model.draggingTaskID ?? "nil") intents=\(intents()) "
            + "responder=\(NSApp.keyWindow?.firstResponder.map { String(describing: type(of: $0)) } ?? "no key window") windows=\(NSApp.windows.map { "\(type(of: $0))\($0.isKeyWindow ? "*" : "")" }) active=\(NSApp.isActive)"
    }

    private func post(code: CGKeyCode, chars: String, flags: CGEventFlags, isRepeat: Bool) {
        let source = CGEventSource(stateID: .hidSystemState)
        for down in [true, false] {
            guard let event = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: down) else { continue }
            event.flags = flags
            let utf16 = Array(chars.utf16)
            event.keyboardSetUnicodeString(stringLength: utf16.count, unicodeString: utf16)
            if isRepeat { event.setIntegerValueField(.keyboardEventAutorepeat, value: 1) }
            if isRepeat && !down { continue }
            event.postToPid(getpid())
        }
    }

    /// Mouse steps are NSEvents sent to the window in-process: synthetic
    /// CGEvents posted to a pid do not reach a window's views, and HID events
    /// would move the person's cursor.
    private func mouse(kind: String, slot: Int) {
        guard let window = NSApp.keyWindow ?? NSApp.windows.first else { return }
        func send(_ type: NSEvent.EventType, at point: NSPoint, clicks: Int) {
            guard let event = NSEvent.mouseEvent(
                with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: clicks, pressure: 1
            ) else { return }
            window.sendEvent(event)
        }
        if kind.hasPrefix("wclick") || kind.hasPrefix("wrclick") {
            // wclick:<x>/<y> (wrclick: right button): top-left window coordinates.
            let parts = kind.split(separator: "/").compactMap { Double($0) }
            guard parts.count == 2, let content = window.contentView else { return }
            let point = NSPoint(x: parts[0], y: content.bounds.height - parts[1])
            if kind.hasPrefix("wrclick") {
                // Whatever menu opens (SwiftUI context menus included) is
                // read and closed once it starts tracking.
                Self.menuToken = NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
                    guard let menu = note.object as? NSMenu else { return }
                    func titles(_ menu: NSMenu) -> [String] {
                        menu.items.map { item in
                            if item.isSeparatorItem { return "—" }
                            let title = item.title + (item.state == .on ? " ✓" : "")
                            return item.submenu.map { "\(title) [\(titles($0).joined(separator: ", "))]" } ?? title
                        }
                    }
                    print("list-pilot menu: \(titles(menu))")
                    fflush(stdout)
                    let close = Timer(timeInterval: 0.3, repeats: false) { _ in menu.cancelTracking() }
                    RunLoop.main.add(close, forMode: .common)
                    MainActor.assumeIsolated {
                        if let token = ListAutopilot.menuToken { NotificationCenter.default.removeObserver(token) }
                        ListAutopilot.menuToken = nil
                    }
                }
                send(.rightMouseDown, at: point, clicks: 1)
                send(.rightMouseUp, at: point, clicks: 1)
                return
            }
            send(.leftMouseDown, at: point, clicks: 1)
            send(.leftMouseUp, at: point, clicks: 1)
            return
        }
        guard let table = Self.findTable(in: window.contentView) else {
            print("list-pilot: no table for \(kind)")
            return
        }
        let rect = table.rect(ofRow: slot)
        guard rect.width > 0 else { return }
        let x = kind == "check" ? rect.minX + 8 + 6 + 2 + 12 + 12 : rect.midX
        let inWindow = table.convert(NSPoint(x: x, y: rect.midY), to: nil)
        if kind.hasPrefix("drag") {
            // drag:<slot>/<x>/<y>: press on the row, move to a point given in
            // top-left window coordinates, release.
            let parts = kind.split(separator: "/").compactMap { Double($0) }
            guard parts.count == 2, let content = window.contentView else { return }
            let target = NSPoint(x: parts[0], y: content.bounds.height - parts[1])
            send(.leftMouseDown, at: inWindow, clicks: 1)
            for step in 1...12 {
                let t = Double(step) / 12
                send(.leftMouseDragged, at: NSPoint(x: inWindow.x + (target.x - inWindow.x) * t, y: inWindow.y + (target.y - inWindow.y) * t), clicks: 1)
            }
            send(.leftMouseUp, at: target, clicks: 1)
            return
        }
        if kind == "rclick" {
            // A context menu runs its own tracking loop; read and close it
            // from a timer that also fires in that mode.
            let timer = Timer(timeInterval: 0.8, repeats: false) { _ in
                MainActor.assumeIsolated {
                    let titles = ListAutopilot.lastMenu?.items.map { $0.isSeparatorItem ? "—" : ($0.attributedTitle?.string ?? $0.title) } ?? []
                    print("list-pilot menu: \(titles)")
                    fflush(stdout)
                    ListAutopilot.lastMenu?.cancelTracking()
                }
            }
            RunLoop.main.add(timer, forMode: .common)
            send(.rightMouseDown, at: inWindow, clicks: 1)
            send(.rightMouseUp, at: inWindow, clicks: 1)
            return
        }
        for click in 1...(kind == "dclick" ? 2 : 1) {
            send(.leftMouseDown, at: inWindow, clicks: click)
            send(.leftMouseUp, at: inWindow, clicks: click)
        }
    }

    nonisolated(unsafe) static var menuToken: NSObjectProtocol?

    /// The last task menu built, for logs.
    static weak var lastMenu: NSMenu?

    private static func findTable(in view: NSView?) -> NSTableView? {
        guard let view else { return nil }
        if let table = view as? NSTableView { return table }
        for sub in view.subviews { if let found = findTable(in: sub) { return found } }
        return nil
    }

    // MARK: Held ↓ timing

    private func startTiming() {
        samples = []
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            self?.pendingStart = CACurrentMediaTime()
            self?.pendingLabel = self?.keyLabel ?? ""
            return event
        }
        let observer = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue, true, CFIndex.max) { [weak self] _, _ in
            MainActor.assumeIsolated {
                guard let self, let start = self.pendingStart else { return }
                let ms = (CACurrentMediaTime() - start) * 1000
                self.samples.append(ms)
                self.byKey[self.pendingLabel, default: []].append(ms)
                self.pendingStart = nil
            }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        self.observer = observer
    }

    private func held(remaining: Int, first: Bool) {
        guard remaining > 0 else {
            stopTiming(label: "held-down")
            next()
            return
        }
        post(code: 125, chars: String(Character(UnicodeScalar(NSDownArrowFunctionKey)!)), flags: [.maskNumericPad, .maskSecondaryFn], isRepeat: !first && ListGalleryOptions.env["TALLY_LIST_HELD_PLAIN"] != "1")
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.033) { self.held(remaining: remaining - 1, first: false) }
    }

    private func stopTiming(label: String) {
        if let monitor { NSEvent.removeMonitor(monitor) }
        if let observer { CFRunLoopRemoveObserver(CFRunLoopGetMain(), observer, .commonModes) }
        monitor = nil
        observer = nil
        allSamples += samples
        report(label: label, samples: samples)
    }

    /// Every timed key so far, for the `total` line `finish` prints.
    private var allSamples: [Double] = []

    private func report(label: String, samples: [Double]) {
        let sorted = samples.sorted()
        func pct(_ p: Double) -> Double { sorted.isEmpty ? 0 : sorted[min(sorted.count - 1, Int(Double(sorted.count) * p))] }
        let impl = ListGalleryOptions.useSwiftUIList ? "swiftui-list" : "nstableview"
        print(String(format: "list-bench %@ %@ rows=%d steps=%d main-thread ms p50=%.2f p95=%.2f p99=%.2f max=%.2f over100=%d", impl, label, model.rows.count, sorted.count, pct(0.5), pct(0.95), pct(0.99), sorted.last ?? 0, sorted.filter { $0 > 100 }.count))
        fflush(stdout)
    }

    private func finish() {
        for (key, samples) in byKey.sorted(by: { $0.key < $1.key }) { report(label: "key:" + key, samples: samples) }
        if !allSamples.isEmpty { report(label: "total", samples: allSamples) }
        print("list-pilot done: \(describe())")
        fflush(stdout)
        if !ListGalleryOptions.keepOpen {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { NSApp.terminate(nil) }
        }
    }
}

/// The autopilot for the real app (`TALLY_LIST_KEYS`, see the top of this
/// file); inert unless that variable is set.
public enum ListDevPilot {
    @MainActor
    public static func start(
        model: TaskListScreenModel,
        intents: @escaping () -> [String] = { [] },
        projectID: (() -> String)? = nil,
        perform: ((String) -> Void)? = nil
    ) {
        if let projectID { ListAutopilot.projectID = projectID }
        if let perform { ListAutopilot.perform = perform }
        ListAutopilot.start(model: model, intents: intents)
    }
}
