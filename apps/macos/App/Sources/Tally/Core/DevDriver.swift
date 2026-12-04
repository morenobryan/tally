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
//   management:<tab>      open the management overlay
//   projectmenu:<item>    the list's project-menu intent for the first project
//                          (rename, archive, section, icon)
//   close                 close the overlay
//   closewindow / reopen  close the main window / act as a dock click
//   menus                 print every menu item and whether it is enabled
//   log                   print the shell state
//   shot:<path>           screenshot the main window
//   wait                  do nothing for one step

#if DEBUG
import AppKit
import TallyUI

@MainActor
enum DevDriver {
    private static var started = false

    static func startIfRequested(_ app: RunningApp) {
        guard !started else { return }
        started = true
        guard let script = ProcessInfo.processInfo.environment["TALLY_DEV_DRIVE"] else { return }
        let steps = script.split(separator: ";").map { String($0) }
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
                perform(step, app: app)
                run(steps.dropFirst(), app: app)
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
            let kind: SidebarKind? = app.core.shell.sidebar.first { $0.id == argument }.map { SidebarKind($0.kind) }
            if let kind { app.shell.chooseSidebar(kind) } else { AppLaunch.log("drive: no sidebar row \(argument)") }
        case "drop":
            let pieces = argument.split(separator: ":", maxSplits: 1).map(String.init)
            let target: DropTarget = pieces[1] == "inbox" ? .inbox : .project(String(pieces[1].dropFirst("project:".count)))
            app.shell.dropTask(pieces[0], on: target)
        case "management":
            app.shell.openManagement(ManagementTab(rawValue: argument) ?? .projects)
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
            + "keyWindow=\(NSApp.keyWindow.map { String(describing: type(of: $0)) } ?? "none")")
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

    private static func sendKey(_ key: String, modifiers: String) {
        var flags: NSEvent.ModifierFlags = []
        if modifiers.contains("cmd") { flags.insert(.command) }
        if modifiers.contains("shift") { flags.insert(.shift) }
        if modifiers.contains("alt") { flags.insert(.option) }
        if modifiers.contains("ctrl") { flags.insert(.control) }
        let (typed, code): (String, UInt16) = switch key {
        case "tab": ("\t", 48)
        case "return": ("\r", 36)
        case "escape": ("\u{1b}", 53)
        case "space": (" ", 49)
        case "z": ("z", 6)
        case "?": ("?", 44)
        default: (key, 0)
        }
        let characters = flags.contains(.shift) ? typed.uppercased() : typed
        guard let window = NSApp.keyWindow ?? AppLaunch.mainWindow() else { return }
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            guard let event = NSEvent.keyEvent(
                with: type, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, characters: characters,
                charactersIgnoringModifiers: flags.contains(.shift) ? characters : characters.lowercased(),
                isARepeat: false, keyCode: code
            ) else { continue }
            NSApp.sendEvent(event)
        }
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
#endif
