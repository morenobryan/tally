// The window's content: sidebar plus the list column. Wave 1, agent D owns
// this file and everything under Views/ and Input/.
//
// Keyboard: SwiftUI focus decides who owns the keyboard (`FocusTarget`).
// The list area is `.focusable()` and handles its keys with `.onKeyPress`,
// whose `phase` tells a fresh press from auto-repeat; the text fields own
// their keys while focused and intercept only ↑/↓, ↵ and esc. ⌘K works from
// anywhere through a hidden keyboard-shortcut button. The NSTableView under
// the list never becomes first responder.
//
// Dev: with TALLY_SPIKE_DEV_ROWS=N the view uses PreviewBackend instead of
// the app's backend; see DevSupport/DevEnvironment.swift for the switches.

import SwiftUI

struct RootView: View {
    let backend: any TallyBackend

    @State private var model: ListModel
    @FocusState private var focus: FocusTarget?
    @State private var searchText = ""
    @State private var composerText = ""
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init(backend: any TallyBackend) {
        self.backend = backend
        DevEnvironment.prepare()
        _model = State(initialValue: ListModel(backend: DevEnvironment.backend ?? backend))
    }

    var body: some View {
        HStack(spacing: 0) {
            SidebarView(model: model)
                .zIndex(1)
            listColumn
        }
        .background(PaperInk.background)
        .ignoresSafeArea()
        .frame(minWidth: 760, minHeight: 560)
        .background(shortcuts)
        .background(WindowReader { DevEnvironment.configure(window: $0) })
        // No `.defaultFocus($focus, .list)`: it kept pulling focus back to the
        // list, so `n` and ⌘K never reached the fields (found in E2's
        // measurement run). `onAppear` gives the list the keyboard instead.
        .onAppear {
            model.reduceMotion = reduceMotion
            searchText = model.query
            focus = .list
            DevProbe.chooseSidebar = { [model] id in model.chooseSidebar(id: id) }
            DevProbe.refresh = { [model] in model.apply(model.backend.snapshot()) }
            DevProbe.describeState = { [model] in
                "focus=\(String(describing: focus)) selected=\(model.selectedID ?? "nil") rows=\(model.rows.count) query=\"\(model.query)\" notice=\(model.notice ?? "nil")"
            }
        }
        .onChange(of: reduceMotion) { _, value in model.reduceMotion = value }
        .onChange(of: model.query) { _, value in
            if value != searchText { searchText = value }
        }
        .onChange(of: searchText) { _, value in model.setQuery(value) }
    }

    private var listColumn: some View {
        VStack(spacing: 0) {
            ListHeader(
                title: model.title,
                openCount: model.rows.count,
                wipStarted: model.wipStarted,
                wipCap: model.wipCap,
                onNewTask: { focus = .composer }
            )
            SearchBar(
                text: $searchText,
                focused: focus == .search,
                focus: $focus,
                onMove: { model.send($0) },
                onSubmit: { focus = .list },
                onEscape: {
                    model.send(.escape)
                    focus = .list
                }
            )
            if let notice = model.notice {
                NoticeBanner(message: notice)
            }
            listArea
            ComposerRow(
                text: $composerText,
                focused: focus == .composer,
                focus: $focus,
                onSubmit: submitComposer,
                onEscape: {
                    composerText = ""
                    focus = .list
                }
            )
            ListFooter()
        }
        .padding(.top, PaperInk.titleStrip)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var listArea: some View {
        ZStack {
            if model.rows.isEmpty {
                EmptyListState(searching: !model.query.trimmingCharacters(in: .whitespaces).isEmpty)
            } else if DevEnvironment.useLazyList {
                LazyTaskList(model: model, onActivate: { focus = .list })
            } else {
                TaskTable(model: model, onActivate: { focus = .list })
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .focusable()
        .focusEffectDisabled()
        .focused($focus, equals: .list)
        .onKeyPress(phases: [.down, .repeat], action: handleListKey)
    }

    /// ⌘K from anywhere, including while a text field has the caret.
    private var shortcuts: some View {
        Button("Search") { focus = .search }
            .keyboardShortcut("k", modifiers: .command)
            .opacity(0)
            .frame(width: 0, height: 0)
            .accessibilityHidden(true)
    }

    private func handleListKey(_ press: KeyPress) -> KeyPress.Result {
        let route = KeyRouting.route(
            key: press.key,
            characters: press.characters,
            modifiers: press.modifiers,
            isRepeat: press.phase == .repeat
        )
        switch route {
        case .pass:
            return .ignored
        case .swallow:
            return .handled
        case let .run(command):
            perform(command)
            return .handled
        }
    }

    private func perform(_ command: ListCommand) {
        if DevEnvironment.logKeys { DevEnvironment.log("list key: \(command)") }
        switch command {
        case .complete: model.completeSelected()
        case .focusComposer: focus = .composer
        case .focusSearch: focus = .search
        default:
            if let key = command.listKey { model.send(key) }
        }
    }

    private func submitComposer() {
        let text = composerText.trimmingCharacters(in: .whitespaces)
        guard !text.isEmpty else { return }
        model.capture(text)
        // Like the Rust composer: clear even on a refusal (the banner says
        // why) and keep the caret for the next line.
        composerText = ""
    }
}
