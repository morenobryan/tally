// The management modal's contract with the app: folders, projects, sections,
// people, icons and colours.
//
// Mirrors `ManagementViewModel` (crates/tally-viewmodel/src/view_model.rs) plus
// the `ManagementEdit` commands `TaskListView::manage_edit` dispatches
// (the original Rust task list). Every decision (validation, refusal
// messages, which state an action clears) stays in Rust; Swift renders the
// snapshot and forwards intent. Ids are the Rust UUIDs as strings.

import Foundation
import SwiftUI

// MARK: - State

/// Which management panel is open, as `ManagementMode`.
public enum ManagementMode: String, Sendable, CaseIterable {
    case closed, projects, people, folders, sections
}

/// The entity an icon is being chosen for, as tally-core's `IconTarget`.
public enum ManagementIconTarget: Hashable, Sendable {
    case project(String)
    case section(String)
    case folder(String)
}

/// The icon picker's transient state, as `IconPicker`.
public struct ManagementIconPicker: Hashable, Sendable {
    public var target: ManagementIconTarget
    /// Search text.
    public var query: String
    /// Index into the current results (the view clamps it to the results).
    public var selected: Int
    /// Category filter, by its untranslated catalog key.
    public var category: String?

    public init(target: ManagementIconTarget, query: String = "", selected: Int = 0, category: String? = nil) {
        self.target = target
        self.query = query
        self.selected = selected
        self.category = category
    }
}

/// A project waiting for the person to confirm archiving it, as `Confirm`.
public struct ManagementArchiveConfirm: Hashable, Sendable {
    public var project: String
    /// The project's name, or nil when it is unknown ("this project").
    public var name: String?
    /// Open tasks the project holds; archiving leaves them visible under All.
    public var openTasks: Int

    public init(project: String, name: String?, openTasks: Int = 0) {
        self.project = project
        self.name = name
        self.openTasks = openTasks
    }

    /// Archiving can be undone, and the confirm says so.
    public static var undoHint: String { L("⌘Z restores it.") }

    /// How the confirm's buttons answer the keys: return backs out.
    public static var hint: String { L("↵ or esc cancels · click Archive to confirm") }

    /// What archiving does to the project's tasks, as the confirm's second line.
    public var consequence: String {
        let who = name ?? L("this project")
        switch openTasks {
        case 0: return LF("{} has no open tasks.", who)
        case 1: return LF("{} has 1 open task. It stays in All.", who)
        default: return LF("{} has {} open tasks. They stay in All.", who, String(openTasks))
        }
    }
}

public struct ManagedFolder: Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    /// Stored icon slug (`tabler:folder`), or nil.
    public var icon: String?

    public init(id: String, name: String, icon: String? = nil) {
        self.id = id
        self.name = name
        self.icon = icon
    }
}

public struct ManagedProject: Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var icon: String?
    /// Stored `#RRGGBB` colour, or nil.
    public var color: String?
    public var folder: String?
    /// The folder's name, or nil when unfiled ("No folder").
    public var folderName: String?

    public init(id: String, name: String, icon: String? = nil, color: String? = nil, folder: String? = nil, folderName: String? = nil) {
        self.id = id
        self.name = name
        self.icon = icon
        self.color = color
        self.folder = folder
        self.folderName = folderName
    }
}

public struct ManagedSection: Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var icon: String?
    /// Tasks in the section, finished ones included: what a delete moves to
    /// no section.
    public var tasks: Int

    public init(id: String, name: String, icon: String? = nil, tasks: Int = 0) {
        self.id = id
        self.name = name
        self.icon = icon
        self.tasks = tasks
    }

    /// What deleting the section does to its tasks, as the confirm's second line.
    public var deleteConsequence: String {
        switch tasks {
        case 0: L("It has no tasks. Close this panel and press ⌘Z to undo.")
        default: LN(tasks, "Its {} task moves to no section. Close this panel and press ⌘Z to undo.",
                    "Its {} tasks move to no section. Close this panel and press ⌘Z to undo.")
        }
    }
}

/// One project's sections, for the Sections tab.
public struct ManagedSectionGroup: Hashable, Sendable, Identifiable {
    public var project: String
    public var projectName: String
    public var sections: [ManagedSection]
    public var id: String { project }

    public init(project: String, projectName: String, sections: [ManagedSection]) {
        self.project = project
        self.projectName = projectName
        self.sections = sections
    }
}

public struct ManagedPerson: Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var handle: String?
    /// Tasks waiting on them; a person with any cannot be deleted.
    public var waiting: Int

    public init(id: String, name: String, handle: String? = nil, waiting: Int = 0) {
        self.id = id
        self.name = name
        self.handle = handle
        self.waiting = waiting
    }

    /// The trailing "N waiting" in meta type, or nil when nothing waits on them.
    public var waitingLabel: String? {
        waiting > 0 ? LF("{} waiting", String(waiting)) : nil
    }

    /// What deleting the person does, as the confirm's second line.
    public var deleteConsequence: String {
        LF("{} leaves your people list. Close this panel and press ⌘Z to undo.", name)
    }
}

/// Everything the modal draws. The lists are ready to show: `projects` and
/// `sectionGroups` hold active projects sorted by lowercase name, `folders`
/// is in folder order, `people` in vault order.
public struct ManagementSnapshot: Hashable, Sendable {
    public var mode: ManagementMode = .closed
    /// The name input.
    public var input: String = ""
    /// Message from the most recent refusal.
    public var error: String?
    public var confirm: ManagementArchiveConfirm?
    /// Folder waiting for a delete confirmation.
    public var folderConfirm: String?
    /// Folder whose name is loaded into the input.
    public var renamingFolder: String?
    /// Project whose name is loaded into the input.
    public var renamingProject: String?
    /// Person whose name is loaded into the input.
    public var renamingPerson: String?
    /// Section whose name is loaded into the input.
    public var renamingSection: String?
    /// Person waiting for a delete confirmation.
    public var personConfirm: String?
    /// Section waiting for a delete confirmation.
    public var sectionConfirm: String?
    /// Project whose folder chooser is open.
    public var folderPicker: String?
    /// Project a section is being added to (`target`).
    public var sectionTarget: String?
    public var iconPicker: ManagementIconPicker?
    /// Icons assigned in this session, newest first (tracked, not drawn).
    public var recents: [String] = []

    public var folders: [ManagedFolder] = []
    public var projects: [ManagedProject] = []
    public var sectionGroups: [ManagedSectionGroup] = []
    public var people: [ManagedPerson] = []

    public init() {}

    /// `is_open`: the panel, an archive confirmation or the icon picker is showing.
    public var isOpen: Bool {
        confirm != nil || iconPicker != nil || mode != .closed
    }

    /// Whether any rename is in progress (footer hint and button label).
    public var isRenaming: Bool {
        renamingFolder != nil || renamingProject != nil || renamingPerson != nil || renamingSection != nil
    }
}

// MARK: - Keys and outcomes

/// One keystroke the panel understands, as `ManagementKey`.
public enum ManagementKey: Sendable {
    /// Submit; cancels while a confirmation is open.
    case enter
    /// The confirm button: carries out the pending archive, person delete or
    /// section delete. It is the only way to confirm one.
    case confirm
    case escape, backspace
}

/// An entity a successful submit created, as `ManagementCreated`.
public enum ManagementCreated: Hashable, Sendable {
    case project(String)
    case section(String)
    case person(String)
    case folder(String)
}

/// What the host should do after a key, as `ManagementAction`.
public enum ManagementAction: Hashable, Sendable {
    /// Refresh, and select the project when one was created.
    case created(ManagementCreated)
    /// Clear the list filter if it showed this project.
    case archived(String)
    case closed
    case cancelled
    case changed
}

// MARK: - Backend

/// The management modal's backend. Every call updates `snapshot`; refusals
/// land in `snapshot.error` (the bridge formats them with the Rust catalog).
@MainActor
public protocol ManagementBackend: AnyObject {
    var snapshot: ManagementSnapshot { get }

    // Opening tabs (`open_projects`, `open_section`, `open_people`,
    // `open_folders`, `open_sections`, `close`).
    func openProjects()
    func openSection(project: String)
    func openPeople()
    func openFolders()
    func openSections()
    func close()

    // Renaming (`open_project_rename`, `start_rename`, `cancel_rename`). The
    // backend loads the current name into the input.
    func openProjectRename(project: String)
    func startRename(folder: String)
    /// A person's name click: their name loaded for renaming.
    func startRename(person: String)
    /// A section's name click: its name loaded for renaming.
    func startRename(section: String)
    func cancelRename()

    /// Replaces the name input (the field's edit) and drops a stale error.
    func setInput(_ text: String)
    /// `handle_key`: Enter submits or archives, Escape steps back, Backspace edits.
    func handleKey(_ key: ManagementKey) -> ManagementAction?
    /// `request_archive`: shows the archive confirmation.
    func requestArchive(project: String)

    // Icon picker (`open_icon_picker`, `close_icon_picker`, `icon_query_char`,
    // `icon_query_backspace`, `icon_move`, `set_icon_category`).
    func openIconPicker(target: ManagementIconTarget)
    func closeIconPicker()
    func iconQueryAppend(_ text: String)
    func iconQueryBackspace()
    func iconMove(dx: Int, dy: Int, columns: Int, results: Int)
    func setIconCategory(_ category: String?)
    /// Remembers `icon` in recents (when set), closes the picker and
    /// dispatches `SetIcon` (nil clears).
    func assignIcon(target: ManagementIconTarget, icon: String?)

    // Folder chooser and folder rows (`open_folder_picker`,
    // `close_folder_picker`, `SetProjectFolder`, `MoveFolder`, `DeleteFolder`).
    func openFolderPicker(project: String)
    func closeFolderPicker()
    /// Closes the chooser and files `project` under `folder` (nil unfiles).
    func fileProject(_ project: String, folder: String?)
    func moveFolder(_ folder: String, position: Int)
    func requestFolderDelete(_ folder: String)
    func cancelFolderDelete()
    /// Clears the confirmation and deletes; its projects become unfiled.
    func deleteFolder(_ folder: String)

    // People and sections (`RenamePerson`, `DeletePerson`, `RenameSection`,
    // `MoveSection`, `DeleteSection`). Both deletes are confirmed through
    // `handleKey(.confirm)`; a person with waiting tasks is refused at the
    // request, in `snapshot.error`, and no confirmation opens.
    func requestPersonDelete(_ person: String)
    func requestSectionDelete(_ section: String)
    /// One place up (`up`) or down within the project; at an end nothing changes.
    func moveSection(_ section: String, up: Bool)

    /// `SetProjectColor` from the project menu's colour row (nil clears).
    func setProjectColor(_ project: String, color: String?)
}

/// The colours offered for a project (`PROJECT_COLOURS` in task_list.rs).
public enum ManagementPalette {
    public static let projectColours = [
        "#6F8F72", "#3F7F7B", "#AD8A24", "#42647F", "#7A5C7E", "#5F6B78", "#7D7F3A",
    ]

    /// Red is for danger only. Projects saved with the old Rust and Brick swatches
    /// keep their stored hex; they draw as these instead (never migrated). The old
    /// Ochre #B4832F sat 22.9 degrees from Pencil & Cream's danger hue, so it draws as
    /// the greener #AD8A24 (44.7 degrees away).
    static let retired: [String: String] = ["#B4552C": "#AD8A24", "#A9483A": "#7A5C7E", "#B4832F": "#AD8A24"]

    /// Whether `swatch` is the colour a project's stored value is drawn as: the pickers
    /// compare against the displayed colour, so a retired colour marks its stand-in.
    /// Nothing is persisted until the person picks.
    public static func isCurrent(stored: String?, swatch: String) -> Bool {
        guard let stored else { return false }
        return displayHex(stored).uppercased() == swatch.uppercased()
    }

    /// A lighter stand-in in dark appearance for swatches that fall under 3:1 on the
    /// dark card; the rest draw unchanged. The stored hex is the same in both.
    static let darkVariants: [String: String] = ["#42647F": "#7A9FB8", "#7A5C7E": "#9D7FA3", "#5F6B78": "#8E9BA8"]

    /// The swatch as a colour that follows the appearance.
    public static func color(forHex hex: String) -> Color? {
        let shown = displayHex(hex).uppercased()
        guard shown.hasPrefix("#"), shown.count == 7, let light = UInt32(shown.dropFirst(), radix: 16) else { return nil }
        let dark = darkVariants[shown].flatMap { UInt32($0.dropFirst(), radix: 16) } ?? light
        return Color(light: light, dark: dark)
    }

    /// The hex to draw for a stored project colour.
    public static func displayHex(_ hex: String) -> String {
        retired[hex.uppercased()] ?? hex
    }

    /// The palette's colour names, in the order of `projectColours`.
    @MainActor
    public static func name(forHex hex: String) -> String {
        let names = [L("Sage"), L("Teal"), L("Ochre"), L("Slate blue"), L("Plum"), L("Graphite"), L("Olive")]
        guard let index = projectColours.firstIndex(of: displayHex(hex).uppercased()) else { return hex }
        return names[index]
    }
}
