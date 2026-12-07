// The Day screen's backend: the API of tally-viewmodel's `DayViewModel`.
//
// The real app adapts it over the Rust bridge; `MockDayBackend`
// implements it for the gallery and tests. Swift never decides planning
// rules: it reads `snapshot` and forwards keys.

import Foundation

@MainActor
public protocol DayBackend: AnyObject {
    /// The current cache. Changes only through the calls below.
    var snapshot: DaySnapshot { get }

    /// `DayViewModel::open`: opens `date` (ISO `YYYY-MM-DD`), materialising an
    /// empty today/future date's weekday template at most once. Opening today
    /// follows today; any other date is pinned.
    ///
    /// Returns `true` when an empty date received its template, `false` when
    /// it already had blocks or is in the past, or the localised notice when a
    /// block write failed partway. The caller (the shell) decides what notice
    /// to show, as `show_day_at` does.
    @discardableResult
    func open(date: String) -> Result<Bool, BackendError>

    /// Today's date, ISO `YYYY-MM-DD`, for the jump-to-today key.
    var todayDate: String { get }

    /// `DayViewModel::refresh`: rebuilds the cache for the open date. Clears
    /// the notice and any swap preview.
    func refresh()

    /// `DayViewModel::handle`: one Day key. Successful writes refresh; a
    /// refusal records `snapshot.notice` and returns nil.
    @discardableResult
    func handle(_ key: DayKey) -> DayAction?

    /// The WIP meter's `+` (1) and `−` (-1): moves the cap through the same
    /// write as the List's. `.changed` when the cap moved; a refusal is
    /// `snapshot.notice`.
    @discardableResult
    func adjustWipCap(_ delta: Int8) -> DayAction?

    /// `DayViewModel::resolve_held` (public in Rust): resolves the selected
    /// held item directly, without the swap preview.
    @discardableResult
    func resolveHeld(_ action: DayHeldResolution) -> DayAction?

    /// Sets the view's notice (the shell's startup template notice).
    func setNotice(_ message: String?)

    /// The block editor's ↵ (`DayViewModel::edit_block`): new times, kind and
    /// flexibility in one undoable write. A refusal is `snapshot.notice`.
    @discardableResult
    func editBlock(_ id: DayBlockID, start: Int, end: Int, kind: CalendarBlockKind,
                   flexibility: CalendarFlexibility) -> DayAction?

    /// "Save as template" (`DayViewModel::save_template`): the shown day's
    /// blocks become the template for its weekday, or Monday to Friday when
    /// `everyWeekday`. `snapshot.notice` confirms it or says why not.
    @discardableResult
    func saveTemplate(everyWeekday: Bool) -> DayAction?

    /// A task dropped on a block (`Command::PlanInto`): plans it there,
    /// moving it out of any other block. A refusal is `snapshot.notice`.
    @discardableResult
    func planTask(_ task: DayTaskID, into block: DayBlockID) -> DayAction?

    /// A planned task dropped on the Not planned lane: takes it out of its
    /// block. A refusal is `snapshot.notice`.
    @discardableResult
    func unplanTask(_ task: DayTaskID) -> DayAction?
}
