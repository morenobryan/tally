// An in-memory ManagementBackend that behaves like ManagementViewModel over a
// tally-core Controller: the same state transitions, the same validation order
// (tally-core `validate_name` / `validate_token`, duplicate checks folded to
// lowercase) and the same refusal messages. Used by the gallery and tests; the
// real app adapts the Rust view model instead.

import Foundation

@MainActor
public final class MockManagementBackend: ManagementBackend {
    // Vault contents.
    public struct Project: Hashable {
        public var id: String
        public var name: String
        public var icon: String?
        public var color: String?
        public var folder: String?
        public var archived = false
    }

    public struct Folder: Hashable {
        public var id: String
        public var name: String
        public var icon: String?
    }

    public struct Section: Hashable {
        public var id: String
        public var project: String
        public var name: String
        public var icon: String?
    }

    public struct Person: Hashable {
        public var id: String
        public var name: String
        public var handle: String?
    }

    public private(set) var projects: [Project]
    /// In folder order (position = index).
    public private(set) var folders: [Folder]
    public private(set) var sections: [Section]
    public private(set) var persons: [Person]
    /// Every command that reached the "controller", for tests.
    public private(set) var commands: [String] = []

    // ManagementViewModel state.
    private var mode: ManagementMode = .closed
    private var input = ""
    private var error: String?
    private var confirm: String?
    /// Open task counts by project id, for the archive confirmation.
    public var openTaskCounts: [String: Int] = [:]
    /// Tasks waiting on each person (by id): shown beside the name, and a
    /// person with any cannot be deleted.
    public var waitingCounts: [String: Int] = [:]
    /// Tasks in each section (by id), for the delete confirmation.
    public var sectionTaskCounts: [String: Int] = [:]
    private var folderConfirm: String?
    private var personConfirm: String?
    private var sectionConfirm: String?
    private var renaming: String?
    private var renamingProject: String?
    private var renamingPerson: String?
    private var renamingSection: String?
    private var folderPicker: String?
    private var iconPicker: ManagementIconPicker?
    private var recents: [String] = []
    private var target: String?
    private var created: ManagementCreated?
    private var nextID = 1

    public init(projects: [Project] = [], folders: [Folder] = [], sections: [Section] = [], persons: [Person] = []) {
        self.projects = projects
        self.folders = folders
        self.sections = sections
        self.persons = persons
    }

    /// A small vault for the gallery.
    public static func sample() -> MockManagementBackend {
        let backend = MockManagementBackend(
            projects: [
                Project(id: "p-work", name: "Work", icon: "tabler:briefcase", color: "#6F8F72", folder: "f-office"),
                Project(id: "p-home", name: "Home", icon: "tabler:home", color: "#B4832F", folder: "f-life"),
                Project(id: "p-tally", name: "Tally", icon: "tabler:checkbox", color: "#42647F", folder: "f-office"),
                Project(id: "p-garden", name: "Garden", icon: nil, color: nil, folder: nil),
                Project(id: "p-old", name: "Archive-me", icon: nil, color: nil, folder: nil, archived: true),
            ],
            folders: [
                Folder(id: "f-office", name: "Office", icon: "tabler:building"),
                Folder(id: "f-life", name: "Life", icon: nil),
            ],
            sections: [
                Section(id: "s-ops", project: "p-work", name: "Ops", icon: "tabler:settings"),
                Section(id: "s-hiring", project: "p-work", name: "Hiring", icon: nil),
                Section(id: "s-design", project: "p-tally", name: "Design", icon: "tabler:palette"),
            ],
            persons: [
                Person(id: "u-priya", name: "Priya Raman", handle: "@priya"),
                Person(id: "u-sam", name: "Sam", handle: nil),
            ]
        )
        backend.waitingCounts = ["u-priya": 2]
        backend.sectionTaskCounts = ["s-ops": 3, "s-hiring": 1]
        return backend
    }

    // MARK: Snapshot

    public var snapshot: ManagementSnapshot {
        var snap = ManagementSnapshot()
        snap.mode = mode
        snap.input = input
        snap.error = error
        snap.confirm = confirm.map { id in
            ManagementArchiveConfirm(
                project: id,
                name: projects.first { $0.id == id }?.name,
                openTasks: openTaskCounts[id] ?? 0
            )
        }
        snap.folderConfirm = folderConfirm
        snap.renamingFolder = renaming
        snap.renamingProject = renamingProject
        snap.renamingPerson = renamingPerson
        snap.renamingSection = renamingSection
        snap.personConfirm = personConfirm
        snap.sectionConfirm = sectionConfirm
        snap.folderPicker = folderPicker
        snap.sectionTarget = target
        snap.iconPicker = iconPicker
        snap.recents = recents
        snap.folders = folders.map { ManagedFolder(id: $0.id, name: $0.name, icon: $0.icon) }
        let active = projects.filter { !$0.archived }.sorted { $0.name.lowercased() < $1.name.lowercased() }
        snap.projects = active.map { project in
            ManagedProject(
                id: project.id, name: project.name, icon: project.icon, color: project.color,
                folder: project.folder, folderName: folders.first { $0.id == project.folder }?.name
            )
        }
        snap.sectionGroups = active.map { project in
            ManagedSectionGroup(
                project: project.id, projectName: project.name,
                sections: sections.filter { $0.project == project.id }
                    .map { ManagedSection(id: $0.id, name: $0.name, icon: $0.icon, tasks: sectionTaskCounts[$0.id] ?? 0) }
            )
        }
        snap.people = persons.map {
            ManagedPerson(id: $0.id, name: $0.name, handle: $0.handle, waiting: waitingCounts[$0.id] ?? 0)
        }
        return snap
    }

    // MARK: Tabs

    public func openProjects() {
        // As in Rust (fixed in wave 3): a tab switch drops both renames, the
        // choosers and a folder delete confirmation.
        mode = .projects
        resetForTab()
    }

    public func openSection(project: String) {
        openProjects()
        target = project
    }

    public func openPeople() {
        mode = .people
        resetForTab()
    }

    public func openFolders() {
        mode = .folders
        resetForTab()
    }

    public func openSections() {
        mode = .sections
        resetForTab()
    }

    private func resetForTab() {
        input = ""
        error = nil
        confirm = nil
        folderConfirm = nil
        personConfirm = nil
        sectionConfirm = nil
        renaming = nil
        renamingProject = nil
        renamingPerson = nil
        renamingSection = nil
        folderPicker = nil
        iconPicker = nil
        target = nil
        created = nil
    }

    public func close() {
        mode = .closed
        resetForTab()
    }

    // MARK: Renaming

    public func openProjectRename(project: String) {
        let name = projects.first { $0.id == project }?.name ?? ""
        openProjects()
        renamingProject = project
        input = name
    }

    public func startRename(folder: String) {
        renaming = folder
        input = folders.first { $0.id == folder }?.name ?? ""
        error = nil
    }

    public func startRename(person: String) {
        renamingPerson = person
        personConfirm = nil
        input = persons.first { $0.id == person }?.name ?? ""
        error = nil
    }

    public func startRename(section: String) {
        renamingSection = section
        sectionConfirm = nil
        input = sections.first { $0.id == section }?.name ?? ""
        error = nil
    }

    public func cancelRename() {
        renaming = nil
        renamingPerson = nil
        renamingSection = nil
        input = ""
    }

    // MARK: Input and keys

    public func setInput(_ text: String) {
        input = text
        error = nil
    }

    public func handleKey(_ key: ManagementKey) -> ManagementAction? {
        switch key {
        case .enter:
            if confirm != nil {
                confirm = nil
                error = nil
                return .cancelled
            }
            if folderConfirm != nil || personConfirm != nil || sectionConfirm != nil {
                folderConfirm = nil
                personConfirm = nil
                sectionConfirm = nil
                error = nil
                return .changed
            }
            return submit() ? created.map(ManagementAction.created) : nil
        case .confirm:
            if let project = confirm { return archive() ? .archived(project) : nil }
            if let folder = folderConfirm {
                deleteFolder(folder)
                return .changed
            }
            if let person = personConfirm {
                personConfirm = nil
                return deletePerson(person) ? .changed : nil
            }
            if let section = sectionConfirm {
                sectionConfirm = nil
                return deleteSection(section) ? .changed : nil
            }
            return nil
        case .escape:
            if renaming != nil || renamingPerson != nil || renamingSection != nil {
                cancelRename()
                return .changed
            }
            if iconPicker != nil || folderPicker != nil || folderConfirm != nil || personConfirm != nil || sectionConfirm != nil {
                // Rust's `take()` chain stops at the first open one.
                if iconPicker != nil { iconPicker = nil }
                else if folderPicker != nil { folderPicker = nil }
                else if folderConfirm != nil { folderConfirm = nil }
                else if personConfirm != nil { personConfirm = nil }
                else { sectionConfirm = nil }
                return .changed
            }
            if confirm != nil {
                confirm = nil
                error = nil
                return .cancelled
            }
            if mode == .closed { return nil }
            close()
            return .closed
        case .backspace:
            if !input.isEmpty { input.removeLast() }
            error = nil
            return nil
        }
    }

    /// `submit`: rename, or create for the current tab. Returns success.
    @discardableResult
    func submit() -> Bool {
        if let id = renamingProject {
            switch renameProject(id, input) {
            case nil:
                renamingProject = nil
                input = ""
                error = nil
                return true
            case let failure?:
                error = LF("Could not rename the project. {}", failure.message)
                return false
            }
        }
        if let id = renamingPerson {
            switch renamePerson(id, input) {
            case nil:
                renamingPerson = nil
                input = ""
                error = nil
                return true
            case let failure?:
                error = LF("Could not rename the person. {}", failure.message)
                return false
            }
        }
        if let id = renamingSection {
            switch renameSection(id, input) {
            case nil:
                renamingSection = nil
                input = ""
                error = nil
                return true
            case let failure?:
                error = LF("Could not rename the section. {}", failure.message)
                return false
            }
        }
        if let id = renaming {
            switch renameFolder(id, input) {
            case nil:
                renaming = nil
                input = ""
                error = nil
                return true
            case let failure?:
                error = LF("Could not rename the folder. {}", failure.message)
                return false
            }
        }
        let entity: Entity
        let result: Result<ManagementCreated, DomainError>
        switch mode {
        case .closed:
            return false // "No management panel is open. Open one first."; not shown
        case .people:
            entity = .person
            result = createPerson(input).map(ManagementCreated.person)
        case .folders:
            entity = .folder
            result = createFolder(input).map(ManagementCreated.folder)
        case .sections:
            guard let project = target else {
                return false // "choose a project for the section"; returned, not shown
            }
            entity = .section
            result = createSection(project, input).map(ManagementCreated.section)
        case .projects:
            if let project = target {
                entity = .section
                result = createSection(project, input).map(ManagementCreated.section)
            } else {
                entity = .project
                result = createProject(input).map(ManagementCreated.project)
            }
        }
        switch result {
        case let .success(made):
            created = made
            mode = .closed
            input = ""
            error = nil
            target = nil
            return true
        case let .failure(failure):
            error = createFailure(entity, failure)
            return false
        }
    }

    public func requestArchive(project: String) {
        confirm = project
        error = nil
    }

    private func archive() -> Bool {
        guard let id = confirm else { return false }
        commands.append("ArchiveProject(\(id))")
        guard let index = projects.firstIndex(where: { $0.id == id }) else {
            error = LF("Could not archive the project. {}", DomainError.projectNotFound(id).message)
            return false
        }
        projects[index].archived = true
        confirm = nil
        error = nil
        return true
    }

    // MARK: Icon picker

    public func openIconPicker(target: ManagementIconTarget) {
        iconPicker = ManagementIconPicker(target: target)
        folderPicker = nil
    }

    public func closeIconPicker() {
        iconPicker = nil
    }

    public func iconQueryAppend(_ text: String) {
        guard iconPicker != nil else { return }
        for scalar in text.unicodeScalars where !CharacterSet.controlCharacters.contains(scalar) {
            iconPicker?.query.unicodeScalars.append(scalar)
            iconPicker?.selected = 0
        }
    }

    public func iconQueryBackspace() {
        guard iconPicker != nil else { return }
        if !(iconPicker?.query.isEmpty ?? true) { iconPicker?.query.removeLast() }
        iconPicker?.selected = 0
    }

    public func iconMove(dx: Int, dy: Int, columns: Int, results: Int) {
        guard let picker = iconPicker, results > 0 else { return }
        let moved = max(picker.selected + dx + dy * max(columns, 1), 0)
        iconPicker?.selected = min(moved, results - 1)
    }

    public func setIconCategory(_ category: String?) {
        guard iconPicker != nil else { return }
        iconPicker?.category = category
        iconPicker?.selected = 0
    }

    public func assignIcon(target: ManagementIconTarget, icon: String?) {
        if let icon {
            recents.removeAll { $0 == icon }
            recents.insert(icon, at: 0)
            if recents.count > 12 { recents.removeLast(recents.count - 12) }
        }
        iconPicker = nil
        manageEdit("SetIcon(\(target), \(icon ?? "nil"))") { try self.setIcon(target, icon) }
    }

    // MARK: Folders

    public func openFolderPicker(project: String) {
        folderPicker = project
        iconPicker = nil
    }

    public func closeFolderPicker() {
        folderPicker = nil
    }

    public func fileProject(_ project: String, folder: String?) {
        folderPicker = nil
        manageEdit("SetProjectFolder(\(project), \(folder ?? "nil"))") {
            guard let index = self.projects.firstIndex(where: { $0.id == project }) else {
                throw DomainError.projectNotFound(project)
            }
            if let folder, !self.folders.contains(where: { $0.id == folder }) {
                throw DomainError.folderNotFound(folder)
            }
            self.projects[index].folder = folder
        }
    }

    public func moveFolder(_ folder: String, position: Int) {
        manageEdit("MoveFolder(\(folder), \(position))") {
            guard let index = self.folders.firstIndex(where: { $0.id == folder }) else {
                throw DomainError.folderNotFound(folder)
            }
            let moving = self.folders.remove(at: index)
            self.folders.insert(moving, at: min(max(position, 0), self.folders.count))
        }
    }

    public func requestFolderDelete(_ folder: String) {
        folderConfirm = folder
    }

    public func cancelFolderDelete() {
        folderConfirm = nil
    }

    public func deleteFolder(_ folder: String) {
        folderConfirm = nil
        manageEdit("DeleteFolder(\(folder))") {
            guard let index = self.folders.firstIndex(where: { $0.id == folder }) else {
                throw DomainError.folderNotFound(folder)
            }
            self.folders.remove(at: index)
            for i in self.projects.indices where self.projects[i].folder == folder {
                self.projects[i].folder = nil
            }
        }
    }

    // MARK: People and sections

    public func requestPersonDelete(_ person: String) {
        error = nil
        dropEntityRename()
        let waiting = waitingCounts[person] ?? 0
        if waiting > 0 {
            personConfirm = nil
            let name = persons.first { $0.id == person }?.name ?? ""
            error = DomainError.personHasWaiting(name, waiting).message
            return
        }
        personConfirm = person
    }

    public func requestSectionDelete(_ section: String) {
        error = nil
        dropEntityRename()
        sectionConfirm = section
    }

    private func dropEntityRename() {
        if renamingPerson != nil || renamingSection != nil {
            renamingPerson = nil
            renamingSection = nil
            input = ""
        }
    }

    public func moveSection(_ section: String, up: Bool) {
        manageEdit("MoveSection(\(section), \(up ? "up" : "down"))") {
            guard let index = self.sections.firstIndex(where: { $0.id == section }) else {
                throw DomainError.sectionNotFound(section)
            }
            let project = self.sections[index].project
            let siblings = self.sections.indices.filter { self.sections[$0].project == project }
            guard let place = siblings.firstIndex(of: index) else { return }
            let neighbour = up ? place - 1 : place + 1
            guard siblings.indices.contains(neighbour) else { return } // at an end: nothing changes
            self.sections.swapAt(index, siblings[neighbour])
        }
    }

    private func deletePerson(_ id: String) -> Bool {
        commands.append("DeletePerson(\(id))")
        guard let index = persons.firstIndex(where: { $0.id == id }) else {
            error = DomainError.personNotFound(id).message
            return false
        }
        let waiting = waitingCounts[id] ?? 0
        if waiting > 0 {
            error = DomainError.personHasWaiting(persons[index].name, waiting).message
            return false
        }
        persons.remove(at: index)
        error = nil
        return true
    }

    private func deleteSection(_ id: String) -> Bool {
        commands.append("DeleteSection(\(id))")
        guard let index = sections.firstIndex(where: { $0.id == id }) else {
            error = DomainError.sectionNotFound(id).message
            return false
        }
        sections.remove(at: index)
        sectionTaskCounts[id] = nil
        error = nil
        return true
    }

    private func renamePerson(_ id: String, _ raw: String) -> DomainError? {
        commands.append("RenamePerson(\(id), \(raw))")
        guard let index = persons.firstIndex(where: { $0.id == id }) else { return .personNotFound(id) }
        switch attempt({ try Self.validateName(raw) }) {
        case let .failure(failure): return failure
        case let .success(name):
            if persons.contains(where: { $0.id != id && $0.name.lowercased() == name.lowercased() }) {
                return .duplicateName(.person)
            }
            persons[index].name = name
            return nil
        }
    }

    private func renameSection(_ id: String, _ raw: String) -> DomainError? {
        commands.append("RenameSection(\(id), \(raw))")
        guard let index = sections.firstIndex(where: { $0.id == id }) else { return .sectionNotFound(id) }
        switch attempt({ try Self.validateToken(raw) }) {
        case let .failure(failure): return failure
        case let .success(name):
            let project = sections[index].project
            if sections.contains(where: { $0.id != id && $0.project == project && $0.name.lowercased() == name.lowercased() }) {
                return .duplicateName(.section)
            }
            sections[index].name = name
            return nil
        }
    }

    public func setProjectColor(_ project: String, color: String?) {
        manageEdit("SetProjectColor(\(project), \(color ?? "nil"))") {
            guard let index = self.projects.firstIndex(where: { $0.id == project }) else {
                throw DomainError.projectNotFound(project)
            }
            if let color, ManagementHex.parse(color) == nil {
                throw DomainError.invalidColor(color)
            }
            self.projects[index].color = color?.uppercased()
        }
    }

    /// `manage_edit`: dispatch, then show an unprefixed refusal inline.
    private func manageEdit(_ command: String, _ body: () throws -> Void) {
        commands.append(command)
        do {
            try body()
            error = nil
        } catch let failure as DomainError {
            error = failure.message
        } catch {
            self.error = String(describing: error)
        }
    }

    // MARK: Controller rules (tally-core)

    enum Entity { case project, section, person, folder }

    enum DomainError: Error, Equatable {
        case emptyName
        case nameTooLong(Int)
        case nameContainsWhitespace
        case duplicateName(Entity)
        case archivedProject
        case projectNotFound(String)
        case folderNotFound(String)
        case personNotFound(String)
        case sectionNotFound(String)
        case personHasWaiting(String, Int)
        case invalidColor(String)
        case invalidIcon(String)

        /// `localized_error`.
        var message: String {
            switch self {
            case .emptyName: L("Add a name, then try again.")
            case let .nameTooLong(count): LF("That name is too long: {} characters, limit {}. Shorten it and try again.", String(count), String(MockManagementBackend.maxNameGraphemes))
            case .nameContainsWhitespace: L("Project and section names cannot contain spaces. Use a dash instead.")
            case let .duplicateName(entity): LF("A {} with that name already exists. Pick another name.", Self.word(entity))
            case .archivedProject: L("That project is archived. Restore it first.")
            case let .projectNotFound(id): LF("no project with id {}", id)
            case let .folderNotFound(id): LF("no folder with id {}", id)
            case let .personNotFound(id): LF("no person with id {}", id)
            case let .sectionNotFound(id): LF("no section with id {}", id)
            case let .personHasWaiting(name, count):
                count == 1
                    ? LF("{} has 1 waiting task. Reassign it first.", name)
                    : LF("{} has {} waiting tasks. Reassign them first.", name, String(count))
            case let .invalidColor(color): LF("\"{}\" is not a valid colour. Use a #RRGGBB value such as #3366CC.", color)
            case let .invalidIcon(icon): LF("\"{}\" is not a valid icon. Use the form tabler:<slug>, for example tabler:star.", icon)
            }
        }

        /// The entity noun in `DuplicateName` (`entity_word`).
        private static func word(_ entity: Entity) -> String {
            switch entity {
            case .project: L("project")
            case .section: L("section")
            case .person: L("person")
            case .folder: L("folder")
            }
        }
    }

    nonisolated static let maxNameGraphemes = 100

    /// `create_failure`: a rule broken by typing (duplicate, empty, too long,
    /// spaces) reads bare, anything else is prefixed.
    private func createFailure(_ entity: Entity, _ failure: DomainError) -> String {
        switch failure {
        case .duplicateName, .emptyName, .nameTooLong, .nameContainsWhitespace: return failure.message
        default: break
        }
        switch entity {
        case .person: return LF("Could not create the person. {}", failure.message)
        case .folder: return LF("Could not create the folder. {}", failure.message)
        case .section: return LF("Could not create the section. {}", failure.message)
        case .project: return LF("Could not create the project. {}", failure.message)
        }
    }

    /// `validate_name`: trimmed, non-empty, at most 100 graphemes.
    static func validateName(_ name: String) throws -> String {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty { throw DomainError.emptyName }
        if trimmed.count > maxNameGraphemes { throw DomainError.nameTooLong(trimmed.count) }
        return trimmed
    }

    /// `validate_token`: a project or section name is a capture token, so no
    /// internal whitespace.
    static func validateToken(_ name: String) throws -> String {
        let trimmed = try validateName(name)
        if trimmed.unicodeScalars.contains(where: { CharacterSet.whitespacesAndNewlines.contains($0) }) {
            throw DomainError.nameContainsWhitespace
        }
        return trimmed
    }

    private func makeID(_ prefix: String) -> String {
        defer { nextID += 1 }
        return "\(prefix)-new-\(nextID)"
    }

    private func attempt<T>(_ body: () throws -> T) -> Result<T, DomainError> {
        do { return .success(try body()) } catch let failure as DomainError { return .failure(failure) } catch { return .failure(.emptyName) }
    }

    private func createProject(_ raw: String) -> Result<String, DomainError> {
        commands.append("CreateProject(\(raw))")
        return attempt {
            let name = try Self.validateToken(raw)
            if projects.contains(where: { !$0.archived && $0.name.lowercased() == name.lowercased() }) {
                throw DomainError.duplicateName(.project)
            }
            let id = makeID("p")
            projects.append(Project(id: id, name: name))
            return id
        }
    }

    private func renameProject(_ id: String, _ raw: String) -> DomainError? {
        commands.append("RenameProject(\(id), \(raw))")
        guard let index = projects.firstIndex(where: { $0.id == id }) else { return .projectNotFound(id) }
        switch attempt({ try Self.validateToken(raw) }) {
        case let .failure(failure): return failure
        case let .success(name):
            if projects.contains(where: { $0.id != id && !$0.archived && $0.name.lowercased() == name.lowercased() }) {
                return .duplicateName(.project)
            }
            projects[index].name = name
            return nil
        }
    }

    private func createSection(_ project: String, _ raw: String) -> Result<String, DomainError> {
        commands.append("CreateSection(\(project), \(raw))")
        return attempt {
            guard let owner = projects.first(where: { $0.id == project }) else { throw DomainError.projectNotFound(project) }
            if owner.archived { throw DomainError.archivedProject }
            let name = try Self.validateToken(raw)
            if sections.contains(where: { $0.project == project && $0.name.lowercased() == name.lowercased() }) {
                throw DomainError.duplicateName(.section)
            }
            let id = makeID("s")
            sections.append(Section(id: id, project: project, name: name))
            return id
        }
    }

    private func createPerson(_ raw: String) -> Result<String, DomainError> {
        commands.append("CreatePerson(\(raw))")
        return attempt {
            let name = try Self.validateName(raw)
            if persons.contains(where: { $0.name.lowercased() == name.lowercased() }) {
                throw DomainError.duplicateName(.person)
            }
            let id = makeID("u")
            persons.append(Person(id: id, name: name))
            return id
        }
    }

    private func createFolder(_ raw: String) -> Result<String, DomainError> {
        commands.append("CreateFolder(\(raw))")
        return attempt {
            let name = try Self.validateName(raw)
            if folders.contains(where: { $0.name.lowercased() == name.lowercased() }) {
                throw DomainError.duplicateName(.folder)
            }
            let id = makeID("f")
            folders.append(Folder(id: id, name: name))
            return id
        }
    }

    private func renameFolder(_ id: String, _ raw: String) -> DomainError? {
        commands.append("RenameFolder(\(id), \(raw))")
        guard let index = folders.firstIndex(where: { $0.id == id }) else { return .folderNotFound(id) }
        switch attempt({ try Self.validateName(raw) }) {
        case let .failure(failure): return failure
        case let .success(name):
            if folders.contains(where: { $0.id != id && $0.name.lowercased() == name.lowercased() }) {
                return .duplicateName(.folder)
            }
            folders[index].name = name
            return nil
        }
    }

    private func setIcon(_ target: ManagementIconTarget, _ icon: String?) throws {
        if let icon, !icon.hasPrefix("tabler:") || icon.count <= "tabler:".count {
            throw DomainError.invalidIcon(icon)
        }
        switch target {
        case let .project(id):
            guard let index = projects.firstIndex(where: { $0.id == id }) else { throw DomainError.projectNotFound(id) }
            projects[index].icon = icon
        case let .folder(id):
            guard let index = folders.firstIndex(where: { $0.id == id }) else { throw DomainError.folderNotFound(id) }
            folders[index].icon = icon
        case let .section(id):
            guard let index = sections.firstIndex(where: { $0.id == id }) else { return }
            sections[index].icon = icon
        }
    }
}

/// `#RRGGBB` parsing for the mock's colour validation.
enum ManagementHex {
    static func parse(_ text: String) -> UInt32? {
        guard text.hasPrefix("#"), text.count == 7 else { return nil }
        return UInt32(text.dropFirst(), radix: 16)
    }
}
