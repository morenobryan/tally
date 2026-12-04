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
            if let notice = model.notice {
                ListNoticeBanner(message: notice)
            }
            rowsArea
            ComposerRow(model: model, focus: $focus)
            ListFooter()
        }
        .padding(.top, PaperInk.titleStrip)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PaperInk.background)
        // `dim_drag_surface`: dim the column while a task is dragged, so the
        // sidebar targets stand out.
        .overlay {
            if model.draggingTaskID != nil {
                Color.black.opacity(0.47).allowsHitTesting(false)
            }
        }
        .onAppear {
            model.reduceMotion = reduceMotion || ListGalleryOptions.forceReduceMotion
            focus = .list
            model.focus = .list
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
            if model.rows.isEmpty {
                EmptyListState(searching: model.searching)
            } else if ListGalleryOptions.useSwiftUIList {
                SwiftUIListProbe(model: model)
            } else {
                TaskTable(model: model)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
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
