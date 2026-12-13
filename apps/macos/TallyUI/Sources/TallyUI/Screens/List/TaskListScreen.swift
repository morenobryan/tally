// The list column (`list_panel` in task_list.rs): header, search line,
// delegate picker, notice, rows or the empty state, composer and footer.
// The Shell places it beside its sidebar:
//
//     let model = TaskListScreenModel(backend: backend)
//     model.onIntent = { intent in … }        // see TaskListIntent
//     TaskListScreen(model: model)
//
// Keyboard: SwiftUI focus decides who owns the keyboard (`ListFocus`). The
// rows area is `.focusable()` and handles keys with `.onKeyPress`, whose phase
// tells a fresh press from auto-repeat; the fields own their typing. There is
// deliberately no `.defaultFocus`: in the spike it kept pulling focus back to
// the list, so `n` and ⌘K never reached the fields. `onAppear` gives the list
// the keyboard instead.

import SwiftUI

public struct TaskListScreen: View {
    @Bindable var model: TaskListScreenModel
    @FocusState private var focus: ListFocus?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The list area's width (the column the Shell gives this screen, not the window),
    /// which decides whether the day-plan rail has room.
    @State private var listWidth: CGFloat = 0

    public init(model: TaskListScreenModel) {
        self.model = model
    }

    public var body: some View {
        VStack(spacing: 0) {
            ListHeader(model: model)
            SearchBar(model: model, focus: $focus)
            if let picker = model.delegatePicker {
                DelegatePickerPanel(picker: picker)
            }
            HStack(alignment: .top, spacing: 0) {
                VStack(spacing: 0) {
                    if !model.rows.isEmpty { ListColumnHeader() }
                    rowsArea
                    ComposerRow(model: model, focus: $focus)
                    KeyFooter(hints: FooterHints.list(selected: model.selectedRow))
                }
                if ListBoardLayout.make(filter: model.viewFilter, listWidth: listWidth).showsRail {
                    DayPlanRail(blocks: model.nowStrip.blocks, title: model.nowStrip.railTitle)
                        .padding(.trailing, PaperInk.gutter)
                        .padding(.bottom, 16)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PaperInk.background)
        .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { listWidth = $0 }
        // The drag veil is the Shell's: one layer over the content and the
        // resize handle (`DragVeil`), so the column never dims twice.
        .onAppear {
            model.reduceMotion = reduceMotion || ListGalleryOptions.forceReduceMotion
            focus = .list
            model.focus = .list
        }
        // A closed modal or sheet: the list takes the keyboard again, unless
        // a field of this column still has it.
        .onReceive(NotificationCenter.default.publisher(for: ScreenFocus.reclaimNotification)) { _ in
            if focus == nil { focus = .list }
        }
        .onChange(of: reduceMotion) { _, value in model.reduceMotion = value || ListGalleryOptions.forceReduceMotion }
        // Keep SwiftUI focus and the model's focus in step, both ways.
        .onChange(of: model.focus) { _, value in
            if focus != value { focus = value }
        }
        .onChange(of: focus) { _, value in
            // nil: focus left the column (sidebar, modal). Record it without
            // pulling focus back.
            if model.focus != value { model.focus = value }
        }
    }

    private var rowsArea: some View {
        ZStack {
            if model.rows.isEmpty, model.headings.isEmpty, model.sectionDraft == nil {
                EmptyListState(searching: model.searching, filter: model.viewFilter)
            } else if ListGalleryOptions.useSwiftUIList {
                SwiftUIListProbe(model: model)
            } else {
                TaskTable(model: model)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .noticeOverlay(model.displayedNotice, onDismiss: model.dismissNotice)
        .focusable()
        .focusEffectDisabled()
        .focused($focus, equals: .list)
        .onKeyPress(phases: [.down, .repeat]) { press in
            model.handleListKey(ListKeyEvent(press)) ? .handled : .ignored
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(model.title)
    }
}
