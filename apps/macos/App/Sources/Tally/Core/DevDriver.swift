// DEBUG only: a scripted in-process driver for checking the window against
// the real backend without posting system-wide events.
//
//   TALLY_DEV_DRIVE="menu:Show Day;log;key:z:cmd;shot:/tmp/x.png;capture;type:milk;key:return"
//
// Steps run 0.7 s apart:
//   menu:<title>          perform a main-menu item by its (translated) title
//   key:<char|name>[:mods] deliver a key event to this app's key window
//                          (names: tab, return, escape; mods: cmd,shift,alt,ctrl)
//   type:<text>           deliver each character as a key event
//   capture               ⇧⌘N's action: open the capture panel locally
//   choose:<sidebar id>   click a sidebar row through the shell adapter
//   drop:<task id>:<target id>  drop a task on a sidebar row (inbox|project:<id>)
//   management:<tab>      open the management overlay (projects, folders, people)
//   management:sections[:<project>]  add a section in Management: the
//                          Sections tab's + for the first project, or the one
//                          named by label or id (then cgtype:<name>;cgkey:return)
//   projectmenu:<item>    the list's project-menu intent for the first project
//                          (rename, archive, section, icon)
//   close                 close the overlay
//   closewindow / reopen  close the main window / act as a dock click
//   menus                 print every menu item and whether it is enabled
//   log                   print the shell state
//   shot:<path>           screenshot the main window
//   wait                  do nothing for one step
//   rows[:n]              print the list's first n rows (default 5) and the selection
//   hold:<key>:<n>        deliver n auto-repeat key downs back to back and time them
//   click:<x>,<y>[:<n>]   left click (n = click count) at a point in the main
//                          window's content (top-left origin), as CGEvents
//                          posted to this process only
//   rclick:<x>,<y>        right click there
//   drag:<x>,<y>:<x>,<y>  mouse down, a few drags, mouse up (this process only)
//   cgkey:<key>[:mods]    a key as a CGEvent posted to this process: it goes
//                          through the event queue, so local key monitors
//                          (details, management, menus) see it; `key` does not
//   cgtype:<text>         type text the same way
//   ctxmenu:<x>,<y>[:<item>]  build the AppKit context menu at a point, print
//                          it, perform an item (SwiftUI context menus: no)
//   openmenu[:<item>]     print / perform an item of a tracked context menu
//   project:<rename|icon|section|archive|colour=<hex|none>>:<label>
//                          what the project menu's items send
//   sidebar / mgmt        print the sidebar rows / the management state
//   ax:<class fragment>   print what VoiceOver sees for those AppKit views
//   choose: and drop: also take sidebar labels; drop: takes first|selected
//   details:first|<id>    open the details modal for the first row or a task
//   quit                  NSApp.terminate (close-for-quit runs)
// Key names: tab, return, escape, space, delete, up, down, left, right,
// pageup, pagedown, or a single character (letters get their real key codes).

#if DEBUG
import AppKit
import TallyUI

@MainActor
enum DevDriver {
    private static var started = false
    /// The context menu whose tracking loop is running, if any.
    private static var trackedMenu: NSMenu?

    static func startIfRequested(_ app: RunningApp) {
        guard !started else { return }
        started = true
        guard let script = ProcessInfo.processInfo.environment["TALLY_DEV_DRIVE"] else { return }
        let steps = script.split(separator: ";").map { String($0) }
        NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
            MainActor.assumeIsolated {
                if let menu = note.object as? NSMenu, menu !== NSApp.mainMenu { trackedMenu = menu }
            }
        }
        NotificationCenter.default.addObserver(forName: NSMenu.didEndTrackingNotification, object: nil, queue: nil) { note in
            MainActor.assumeIsolated {
                if (note.object as? NSMenu) === trackedMenu { trackedMenu = nil }
            }
        }
        // The driver needs the menus live: make this app and its window key.
        NSApp.activate(ignoringOtherApps: true)
        AppLaunch.mainWindow()?.makeKeyAndOrderFront(nil)
        run(steps[...], app: app)
    }

    private static func run(_ steps: ArraySlice<String>, app: RunningApp) {
        guard let step = steps.first else {
            AppLaunch.log("drive: done")
            return
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.7) {
            MainActor.assumeIsolated {
                // Schedule the next step first: a right click runs the context
                // menu's tracking loop inside `perform`, and later steps
                // (cgkey) must still reach it.
                run(steps.dropFirst(), app: app)
                perform(step, app: app)
            }
        }
    }

    private static func perform(_ step: String, app: RunningApp) {
        let parts = step.split(separator: ":", maxSplits: 1).map(String.init)
        let verb = parts[0]
        let argument = parts.count > 1 ? parts[1] : ""
        AppLaunch.log("drive: \(step)")
        switch verb {
        case "menu":
            if !performMenu(argument, in: NSApp.mainMenu) { AppLaunch.log("drive: no menu item \(argument)") }
        case "key":
            let pieces = argument.split(separator: ":").map(String.init)
            sendKey(pieces[0], modifiers: pieces.count > 1 ? pieces[1] : "")
            log(app)
        case "type":
            for character in argument { sendKey(String(character), modifiers: "") }
        case "capture":
            app.capture.requestLocal()
        case "choose":
            // A sidebar id ("inbox", "project:<id>") or a row's label.
            let kind: SidebarKind? = app.core.shell.sidebar.first {
                $0.id == argument || $0.label.lowercased() == argument.lowercased()
            }.map { SidebarKind($0.kind) }
            if let kind { app.shell.chooseSidebar(kind) } else { AppLaunch.log("drive: no sidebar row \(argument)") }
        case "sidebar":
            let rows: [String] = app.core.shell.sidebar.map { item in
                let count = String(item.count)
                let collapsed: String = item.collapsed ? "(collapsed)" : ""
                return "\(item.label)=\(count)\(collapsed)@\(item.id)"
            }
            AppLaunch.log("drive: sidebar " + rows.joined(separator: " | "))
        case "openmenu":
            // The context menu a right click opened (its tracking loop is
            // running): print it, and perform the named item.
            guard let menu = trackedMenu else {
                AppLaunch.log("drive: no open menu")
                return
            }
            AppLaunch.log("drive: open menu: " + describe(menu))
            if !argument.isEmpty {
                let found = performMenu(argument, in: menu)
                if !found { AppLaunch.log("drive: no item \(argument)") }
            }
            menu.cancelTracking()
        case "drop":
            // drop:<task id|first|selected>:<inbox|project:<id>|project label>
            let pieces = argument.split(separator: ":", maxSplits: 1).map(String.init)
            let task: String? = switch pieces[0] {
            case "first": app.core.listModel?.rows.first?.id
            case "selected": app.core.listModel?.selected
            default: pieces[0]
            }
            let byLabel = app.core.shell.sidebar.first { $0.label.lowercased() == pieces[1].lowercased() }
            let target: DropTarget = if pieces[1] == "inbox" {
                .inbox
            } else if let byLabel, case let .project(id) = byLabel.kind {
                .project(id)
            } else {
                .project(String(pieces[1].dropFirst("project:".count)))
            }
            if let task { app.shell.dropTask(task, on: target) }
        case "management":
            let pieces = argument.split(separator: ":", maxSplits: 1).map(String.init)
            guard pieces.first == "sections" else {
                app.shell.openManagement(ManagementTab(rawValue: argument) ?? .projects)
                return
            }
            // management:sections[:<project label|id>]: the section input for
            // a project, as the Sections tab's + opens it.
            let projects = app.core.session.managementSnapshot().projects
            let project = pieces.count > 1
                ? projects.first { $0.id == pieces[1] || $0.name.lowercased() == pieces[1].lowercased() }
                : projects.first
            guard let project else {
                AppLaunch.log("drive: no project \(pieces.count > 1 ? pieces[1] : "")")
                return
            }
            // The panel builds on its next render: log it with a later `mgmt`.
            app.core.openManagement(entry: .section(project: project.id))
        case "projectmenu":
            // The list's project-menu intent for the first project.
            guard let project = app.core.session.managementSnapshot().projects.first?.id else {
                AppLaunch.log("drive: no project")
                return
            }
            let intent: TaskListIntent? = switch argument {
            case "rename": .renameProject(projectID: project, name: "")
            case "archive": .requestArchive(projectID: project)
            case "section": .openSectionEditor(projectID: project)
            case "icon": .changeIcon(.project(project))
            default: nil
            }
            if let intent { app.core.handle(intent) } else { AppLaunch.log("drive: no project menu item \(argument)") }
            log(app)
        case "close":
            app.core.closeOverlay()
        case "closewindow":
            AppLaunch.mainWindow()?.performClose(nil)
        case "reopen":
            _ = NSApp.delegate?.applicationShouldHandleReopen?(NSApp, hasVisibleWindows: AppLaunch.mainWindow() != nil)
        case "log":
            log(app)
        case "menus":
            for top in NSApp.mainMenu?.items ?? [] {
                if let submenu = top.submenu {
                    submenu.delegate?.menuNeedsUpdate?(submenu)
                    submenu.update()
                }
                let entries = (top.submenu?.items ?? []).map { entry in
                    "\(entry.title)[\(entry.isEnabled ? "on" : "off")]"
                }
                AppLaunch.log("drive: menu \(top.title): \(entries.joined(separator: ", "))")
            }
        case "shot":
            shot(argument)
        case "rows":
            let count = Int(argument) ?? 5
            let model = app.core.listModel
            let rows = (model?.rows ?? []).prefix(count).map { "\($0.id.suffix(6)):\($0.title)" }
            AppLaunch.log("drive: rows title=\(model?.title ?? "-") count=\(model?.rows.count ?? 0) "
                + "selected=\(model?.selected.map { String($0.suffix(6)) } ?? "-") "
                + "focus=\(String(describing: model?.focus)) notice=\(model?.notice ?? "-") rows=\(rows)")
        case "hold":
            let pieces = argument.split(separator: ":").map(String.init)
            let count = pieces.count > 1 ? Int(pieces[1]) ?? 10 : 10
            var times: [Double] = []
            for index in 0..<count {
                let start = CFAbsoluteTimeGetCurrent()
                sendKey(pieces[0], modifiers: "", isRepeat: index > 0)
                // Let SwiftUI and AppKit finish the work the key caused.
                RunLoop.main.run(until: Date())
                times.append((CFAbsoluteTimeGetCurrent() - start) * 1000)
            }
            let sorted = times.sorted()
            func percentile(_ p: Double) -> Double { sorted[min(sorted.count - 1, Int(Double(sorted.count) * p))] }
            AppLaunch.log(String(format: "drive: hold %@ x%d p50 %.2f ms p95 %.2f ms max %.2f ms",
                                 pieces[0], count, percentile(0.5), percentile(0.95), sorted.last ?? 0))
            log(app)
        case "click", "rclick":
            let pieces = argument.split(separator: ":").map(String.init)
            let clicks = pieces.count > 1 ? Int(pieces[1]) ?? 1 : 1
            if let point = windowPoint(pieces[0]) {
                DevMouse.click(at: point, right: verb == "rclick", count: clicks)
            }
        case "drag":
            let pieces = argument.split(separator: ":").map(String.init)
            if pieces.count == 2, let from = windowPoint(pieces[0]), let to = windowPoint(pieces[1]) {
                DevMouse.drag(from: from, to: to)
            }
        case "cgkey":
            // A key posted as a CGEvent to this process: reaches an open
            // context menu's tracking loop, which NSApp.sendEvent does not.
            // Unlike `key`, it goes through the event queue, so local event
            // monitors (details, management, menu refresh) see it.
            let pieces = argument.split(separator: ":").map(String.init)
            postKey(pieces[0], modifiers: pieces.count > 1 ? pieces[1] : "")
        case "cgtype":
            for character in argument { postKey(String(character), modifiers: "", text: String(character)) }
            log(app)
        case "project":
            // project:<rename|icon|section|archive|colour=<hex|none>>:<label>:
            // what the project menu's items send (SwiftUI context menus
            // cannot be opened by synthetic events).
            let pieces = argument.split(separator: ":", maxSplits: 1).map(String.init)
            guard pieces.count == 2, let model = app.core.listModel,
                  let item = app.core.shell.sidebar.first(where: { $0.label.lowercased() == pieces[1].lowercased() }),
                  case let .project(id) = item.kind else {
                AppLaunch.log("drive: no project \(argument)")
                return
            }
            switch pieces[0] {
            case "rename": model.send(.renameProject(projectID: id, name: item.label))
            case "icon": model.send(.changeIcon(.project(id)))
            case "section": model.send(.openSectionEditor(projectID: id))
            case "archive": model.send(.requestArchive(projectID: id))
            case let colour where colour.hasPrefix("colour="):
                let hex = String(colour.dropFirst("colour=".count))
                model.setProjectColor(id, color: hex == "none" ? nil : hex)
            default: AppLaunch.log("drive: unknown project action \(pieces[0])")
            }
            logManagement(app)
        case "mgmt":
            logManagement(app)
        case "ax":
            // ax:<class name fragment>: AppKit views of that class that
            // VoiceOver sees, with their labels and actions (first five).
            var found: [String] = []
            func walk(_ view: NSView) {
                if found.count >= 5 { return }
                if String(describing: type(of: view)).contains(argument), view.isAccessibilityElement() {
                    let actions = (view.accessibilityCustomActions() ?? []).map(\.name).joined(separator: "/")
                    found.append("\(view.accessibilityRole()?.rawValue ?? "-") \"\(view.accessibilityLabel() ?? "-")\" [\(actions)]")
                }
                view.subviews.forEach(walk)
            }
            if let content = AppLaunch.mainWindow()?.contentView { walk(content) }
            AppLaunch.log("drive: ax \(argument): " + found.joined(separator: " | "))
        case "ctxmenu":
            // ctxmenu:<x>,<y>[:<item title>]: builds the context menu the view
            // at that point would show (without its tracking loop), prints its
            // items, and performs the named one.
            let pieces = argument.split(separator: ":", maxSplits: 1).map(String.init)
            contextMenu(at: pieces[0], perform: pieces.count > 1 ? pieces[1] : nil)
        case "details":
            let id = argument == "first" ? app.core.listModel?.rows.first?.id : argument
            if let id { app.core.openDetails(taskID: id) }
        case "quit":
            NSApp.terminate(nil)
        default:
            break
        }
    }

    private static func log(_ app: RunningApp) {
        let s = app.shell.snapshot
        let menuUndo = NSApp.mainMenu.flatMap { item(L("Undo"), in: $0) }
        AppLaunch.log("drive: mode=\(s.mode.rawValue) filter=\(s.viewFilter) notice=\(s.notice ?? "-") "
            + "canUndo=\(s.canUndo) canRedo=\(s.canRedo) theme=\(s.themeMode.rawValue) "
            + "overlay=\(String(describing: app.core.overlay)) revision=\(app.core.revision) "
            + "rows=\(app.core.list.rows.count) sidebar=\(s.sidebar.count) "
            + "captureVisible=\(app.capture.isVisible) hotkey=\(app.capture.hotkeyStatus) "
            + "undoMenuEnabled=\(menuUndo?.isEnabled ?? false) "
            + "windowAppearance=\(AppLaunch.mainWindow()?.appearance?.name.rawValue ?? "system") "
            + "registry=\(ShellRegistry.shared.active != nil)/\(ShellRegistry.shared.snapshot?.canUndo == true) "
            + "keyWindow=\(NSApp.keyWindow.map { String(describing: type(of: $0)) } ?? "none") "
            + "firstResponder=\(NSApp.keyWindow?.firstResponder.map { String(describing: type(of: $0)) } ?? "none") "
            + "listFocus=\(String(describing: app.core.listModel?.focus)) "
            + "selected=\(app.core.listModel?.selected.map { String($0.suffix(6)) } ?? "-") "
            + "counts=\(s.sidebar.prefix(4).map { "\($0.label)=\($0.count)" }) "
            + "undoBlocked=\(app.core.undoBlocked)")
    }

    private static func item(_ title: String, in menu: NSMenu) -> NSMenuItem? {
        for entry in menu.items {
            if entry.title == title { return entry }
            if let submenu = entry.submenu, let found = item(title, in: submenu) { return found }
        }
        return nil
    }

    private static func performMenu(_ title: String, in menu: NSMenu?) -> Bool {
        guard let menu else { return false }
        menu.delegate?.menuNeedsUpdate?(menu)
        menu.update()
        for (index, entry) in menu.items.enumerated() {
            if entry.title == title {
                AppLaunch.log("drive: item enabled=\(entry.isEnabled) action=\(String(describing: entry.action)) target=\(String(describing: entry.target))")
                menu.performActionForItem(at: index)
                return true
            }
            if let submenu = entry.submenu, performMenu(title, in: submenu) { return true }
        }
        return false
    }

    /// Characters and virtual key code for a key name (US layout).
    static func keySpelling(_ key: String) -> (String, UInt16) {
        func function(_ scalar: Int) -> String { String(Character(UnicodeScalar(UInt32(scalar))!)) }
        switch key {
        case "tab": return ("\t", 48)
        case "return": return ("\r", 36)
        case "escape": return ("\u{1b}", 53)
        case "space": return (" ", 49)
        case "delete": return ("\u{7f}", 51)
        case "up": return (function(NSUpArrowFunctionKey), 126)
        case "down": return (function(NSDownArrowFunctionKey), 125)
        case "left": return (function(NSLeftArrowFunctionKey), 123)
        case "right": return (function(NSRightArrowFunctionKey), 124)
        case "pageup": return (function(NSPageUpFunctionKey), 116)
        case "pagedown": return (function(NSPageDownFunctionKey), 121)
        default:
            let codes: [Character: UInt16] = [
                "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11,
                "q": 12, "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21,
                "6": 22, "5": 23, "9": 25, "7": 26, "8": 28, "0": 29, "o": 31, "u": 32, "i": 34, "p": 35,
                "l": 37, "j": 38, "k": 40, "n": 45, "m": 46, "/": 44, "?": 44, ".": 47, ",": 43, "-": 27,
            ]
            let code = key.count == 1 ? codes[Character(key.lowercased())] ?? 0 : 0
            return (key, code)
        }
    }

    /// A key as a CGEvent posted to this process only.
    private static func postKey(_ key: String, modifiers: String, text: String? = nil) {
        let (_, code) = keySpelling(key)
        var flags: CGEventFlags = []
        if modifiers.contains("cmd") { flags.insert(.maskCommand) }
        if modifiers.contains("shift") { flags.insert(.maskShift) }
        if modifiers.contains("alt") { flags.insert(.maskAlternate) }
        if modifiers.contains("ctrl") { flags.insert(.maskControl) }
        for down in [true, false] {
            guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else { continue }
            event.flags = flags
            if let text {
                let units = Array(text.utf16)
                event.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
            }
            event.postToPid(ProcessInfo.processInfo.processIdentifier)
        }
    }

    private static func sendKey(_ key: String, modifiers: String, isRepeat: Bool = false) {
        var flags: NSEvent.ModifierFlags = []
        if modifiers.contains("cmd") { flags.insert(.command) }
        if modifiers.contains("shift") { flags.insert(.shift) }
        if modifiers.contains("alt") { flags.insert(.option) }
        if modifiers.contains("ctrl") { flags.insert(.control) }
        let (typed, code) = keySpelling(key)
        let characters = flags.contains(.shift) ? typed.uppercased() : typed
        guard let window = NSApp.keyWindow ?? AppLaunch.mainWindow() else { return }
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            guard let event = NSEvent.keyEvent(
                with: type, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, characters: characters,
                charactersIgnoringModifiers: flags.contains(.shift) ? characters : characters.lowercased(),
                isARepeat: isRepeat, keyCode: code
            ) else { continue }
            NSApp.sendEvent(event)
        }
    }

    /// "x,y" in the main window (top-left origin, points) → a CoreGraphics
    /// screen point (top-left of the main display).
    private static func windowPoint(_ text: String) -> CGPoint? {
        let numbers = text.split(separator: ",").compactMap { Double($0) }
        guard numbers.count == 2, let window = AppLaunch.mainWindow(), let screen = NSScreen.screens.first
        else { return nil }
        let frame = window.frame
        let yFromBottom = frame.maxY - numbers[1]
        return CGPoint(x: frame.minX + numbers[0], y: screen.frame.maxY - yFromBottom)
    }

    private static func logManagement(_ app: RunningApp) {
        let m = app.core.session.managementSnapshot()
        AppLaunch.log("drive: management mode=\(m.mode) input=\(m.input) error=\(m.error ?? "-") "
            + "confirm=\(String(describing: m.confirm)) renamingProject=\(m.renamingProject ?? "-") "
            + "sectionTarget=\(m.sectionTarget ?? "-") iconPicker=\(m.iconPicker != nil) "
            + "overlay=\(String(describing: app.core.overlay))")
    }

    /// "Title ✓ [Sub, Items]" per item.
    private static func describe(_ menu: NSMenu) -> String {
        let items: [String] = menu.items.map { item in
            let title: String = item.title.isEmpty ? (item.attributedTitle?.string ?? "—") : item.title
            let check: String = item.state == .on ? " ✓" : ""
            let sub: String = item.submenu.map { " [" + describe($0) + "]" } ?? ""
            return title + check + sub
        }
        return items.joined(separator: " | ")
    }

    private static func contextMenu(at text: String, perform title: String?) {
        let numbers = text.split(separator: ",").compactMap { Double($0) }
        guard numbers.count == 2, let window = AppLaunch.mainWindow(), let content = window.contentView else { return }
        let inWindow = NSPoint(x: numbers[0], y: window.frame.height - numbers[1])
        guard let event = NSEvent.mouseEvent(
            with: .rightMouseDown, location: inWindow, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1
        ) else { return }
        // hitTest takes the point in the receiver's superview: window coordinates here.
        var view = content.hitTest(inWindow)
        var menu: NSMenu?
        while let current = view, menu == nil {
            menu = current.menu(for: event)
            view = current.superview
        }
        guard let menu else {
            AppLaunch.log("drive: no context menu at \(text)")
            return
        }
        menu.delegate?.menuNeedsUpdate?(menu)
        menu.update()
        AppLaunch.log("drive: context menu: " + menu.items.map { item in
            let title = item.title.isEmpty ? (item.attributedTitle?.string ?? "—") : item.title
            let sub = item.submenu.map { " [" + $0.items.map(\.title).joined(separator: ", ") + "]" } ?? ""
            return title + (item.state == .on ? " ✓" : "") + sub
        }.joined(separator: " | "))
        guard let title else { return }
        if !performMenu(title, in: menu) { AppLaunch.log("drive: no item \(title)") }
    }

    private static func shot(_ path: String) {
        guard let window = AppLaunch.mainWindow() else { return }
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        process.arguments = ["-x", "-o", "-l", String(window.windowNumber), path]
        try? process.run()
        process.waitUntilExit()
    }
}

/// Mouse events posted to this process only (never system-wide).
@MainActor
enum DevMouse {
    static func post(_ type: CGEventType, at point: CGPoint, button: CGMouseButton = .left, clicks: Int = 1) {
        guard let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point,
                                  mouseButton: button) else { return }
        event.setIntegerValueField(.mouseEventClickState, value: Int64(clicks))
        if let window = AppLaunch.mainWindow() {
            // Without a window number AppKit cannot route an event posted to a pid.
            event.setIntegerValueField(.mouseEventWindowUnderMousePointer, value: Int64(window.windowNumber))
            event.setIntegerValueField(.mouseEventWindowUnderMousePointerThatCanHandleThisEvent,
                                       value: Int64(window.windowNumber))
        }
        event.postToPid(ProcessInfo.processInfo.processIdentifier)
    }

    /// Clicks go through NSApp.sendEvent (in process, synchronous): the
    /// window routes them by location like a real click.
    static func click(at point: CGPoint, right: Bool, count: Int) {
        guard let window = AppLaunch.mainWindow(), let screen = NSScreen.screens.first else { return }
        let inWindow = NSPoint(x: point.x - window.frame.minX, y: screen.frame.maxY - point.y - window.frame.minY)
        let (down, up): (NSEvent.EventType, NSEvent.EventType) = right ? (.rightMouseDown, .rightMouseUp) : (.leftMouseDown, .leftMouseUp)
        for index in 1...max(1, count) {
            for type in [down, up] {
                guard let event = NSEvent.mouseEvent(
                    with: type, location: inWindow, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: index, pressure: 1
                ) else { continue }
                NSApp.sendEvent(event)
            }
        }
    }

    static func drag(from: CGPoint, to: CGPoint) {
        post(.leftMouseDown, at: from)
        let steps = 12
        for step in 1...steps {
            let t = Double(step) / Double(steps)
            let point = CGPoint(x: from.x + (to.x - from.x) * t, y: from.y + (to.y - from.y) * t)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05 * Double(step)) {
                MainActor.assumeIsolated { post(.leftMouseDragged, at: point) }
            }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05 * Double(steps + 4)) {
            MainActor.assumeIsolated { post(.leftMouseUp, at: to) }
        }
    }
}
#endif
