// TallyUI's `DetailsBackend` over the bridge (crates/tally-ffi/src/screens/details.rs).
//
// Vault calls (`details_*` on TallySession) hop to the Rust worker; the date
// and markdown helpers are free functions that run here. Dates cross as ISO
// `YYYY-MM-DD`. Every rule (filtering, date parsing, validation, the person
// commands, the post-save refresh) is Rust's; this file only converts.

import Foundation
import TallyFFI
import TallyUI

@MainActor
final class DetailsAdapter: DetailsBackend {
    let session: TallySession

    init(session: TallySession) {
        self.session = session
    }

    var today: DetailsDate { DetailsDate(detailsISO: session.detailsToday()) ?? .today() }

    /// Opens the modal on `id`: drops the app notice (`open_details`).
    func open(id: String) -> DetailsTask? { session.detailsOpen(id: id).map(DetailsTask.init) }

    func task(id: String) -> DetailsTask? { session.detailsTask(id: id).map(DetailsTask.init) }

    func projects(matching query: String) -> [DetailsProject] {
        session.detailsProjects(query: query).map { DetailsProject(id: $0.id, name: $0.name) }
    }

    func sections(of projectID: String, matching query: String) -> [DetailsSection] {
        session.detailsSections(projectId: projectID, query: query).map { DetailsSection(id: $0.id, name: $0.name) }
    }

    func persons(matching query: String) -> [DetailsPerson] {
        session.detailsPersons(query: query).map { DetailsPerson(id: $0.id, name: $0.name) }
    }

    func personPickerRefusal() -> String? { session.detailsPersonPickerRefusal() }

    func projectName(id: String) -> String? { session.detailsProjectName(id: id) }
    func sectionName(id: String) -> String? { session.detailsSectionName(id: id) }
    func personName(id: String) -> String? { session.detailsPersonName(id: id) }

    func parseDate(_ input: String, today: DetailsDate) -> DetailsDate? {
        detailsParseDate(input: input, today: today.description).flatMap(DetailsDate.init(detailsISO:))
    }

    func formatDate(_ date: DetailsDate) -> String { detailsFormatDate(date: date.description) }

    func relativeDate(_ date: DetailsDate, today: DetailsDate) -> String {
        detailsRelativeDate(date: date.description, today: today.description)
    }

    func formatMonthYear(_ date: DetailsDate) -> String { detailsFormatMonthYear(date: date.description) }

    func defaultChaseDate(today: DetailsDate) -> DetailsDate {
        DetailsDate(detailsISO: TallyFFI.detailsDefaultChaseDate(today: today.description)) ?? today
    }

    func parseTitle(_ raw: String) -> [InlineSpanModel] { detailsParseTitle(raw: raw).map(detailsSpan) }

    func parseNotes(_ raw: String) -> [DetailsNoteBlock] {
        let notes = detailsParseNotes(raw: raw)
        return notes.roots.map { Self.block(at: $0, in: notes.blocks) }
    }

    func repeatPreview(taskID: String, input: String, due: DetailsDate?) -> RepeatPreview {
        let preview = session.detailsRepeatPreview(taskId: taskID, input: input, due: due?.description)
        return RepeatPreview(ok: preview.ok, text: preview.text)
    }

    func blockChoices(taskID: String) -> [RepeatBlockChoice] {
        session.detailsBlockChoices(taskId: taskID).map {
            RepeatBlockChoice(startMin: $0.startMin, kind: $0.kind, label: $0.label, flexible: $0.flexible)
        }
    }

    func blockLabel(startMin: UInt16, kind: String) -> String {
        detailsBlockLabel(startMin: startMin, kind: kind)
    }

    var repeatLabels: RepeatFieldLabels {
        let labels = detailsRepeatLabels()
        return RepeatFieldLabels(repeat: labels.repeat, block: labels.block, noBlock: labels.noBlock)
    }

    func save(_ draft: DetailsDraft) -> DetailsSaveResult {
        switch session.detailsSave(draft: DetailsDraftRecord(draft)) {
        case .saved: .saved
        case .unchanged: .unchanged
        case .refused(let message): .refused(message)
        }
    }

    func delegate(_ draft: DetailsDraft, to personID: String) -> String? {
        session.detailsDelegate(draft: DetailsDraftRecord(draft), personId: personID)
    }

    /// Rebuilds one nested block from the flat table.
    private static func block(at index: UInt32, in table: [DetailsBlock]) -> DetailsNoteBlock {
        let children = { (indices: [UInt32]) in indices.map { block(at: $0, in: table) } }
        switch table[Int(index)] {
        case .paragraph(let spans): return .paragraph(spans.map(detailsSpan))
        case .heading(let level, let spans): return .heading(level: Int(level), spans: spans.map(detailsSpan))
        case .codeBlock(let text): return .codeBlock(text)
        case .quote(let indices): return .quote(children(indices))
        case .list(let start, let items):
            return .list(start: start.map { Int(clamping: $0) },
                         items: items.map { DetailsNoteListItem(checked: $0.checked, blocks: children($0.children)) })
        case .table(let header, let rows):
            return .table(header: header.map { $0.map(detailsSpan) },
                          rows: rows.map { $0.map { $0.map(detailsSpan) } })
        case .rule: return .rule
        }
    }
}

extension DetailsDate {
    /// Parses ISO `YYYY-MM-DD`.
    init?(detailsISO iso: String) {
        let parts = iso.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3 else { return nil }
        self.init(year: parts[0], month: parts[1], day: parts[2])
    }
}

extension DetailsTask {
    init(_ record: DetailsTaskRecord) {
        self.init(
            id: record.id, title: record.title, notes: record.notes,
            dueOn: record.dueOn.flatMap(DetailsDate.init(detailsISO:)),
            deadlineOn: record.deadlineOn.flatMap(DetailsDate.init(detailsISO:)),
            projectID: record.projectId, sectionID: record.sectionId,
            priority: Int(record.priority), state: DetailsTaskState(record.state),
            assigneeID: record.assigneeId,
            dueRelative: record.dueRelative, deadlineRelative: record.deadlineRelative,
            repeat: record.repeat, repeatBlockStart: record.repeatBlockStart,
            repeatBlockKind: record.repeatBlockKind)
    }
}

extension DetailsTaskState {
    init(_ state: DetailsBridgeState) {
        switch state {
        case .inbox: self = .inbox
        case .active: self = .active
        case .waiting: self = .waiting
        case .done: self = .done
        case .dropped: self = .dropped
        }
    }
}

extension DetailsDraftRecord {
    init(_ draft: DetailsDraft) {
        self.init(
            taskId: draft.taskID, title: draft.title, notes: draft.notes, due: draft.due,
            deadline: draft.deadline, originalDue: draft.originalDue?.description,
            originalDeadline: draft.originalDeadline?.description, projectId: draft.projectID,
            sectionId: draft.sectionID, priority: UInt8(clamping: draft.priority),
            repeat: draft.repeat, repeatBlockStart: draft.repeatBlockStart,
            repeatBlockKind: draft.repeatBlockKind)
    }
}

/// One bridge span as TallyUI's model. A free function, not an initializer,
/// so it cannot collide with another adapter's conversion.
private func detailsSpan(_ span: BridgeSpan) -> InlineSpanModel {
    InlineSpanModel(text: span.text, bold: span.bold, italic: span.italic, code: span.code,
                    strike: span.strike, link: span.link)
}
