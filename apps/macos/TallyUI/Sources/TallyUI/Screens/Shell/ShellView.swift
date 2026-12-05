// The main window's content (task_list.rs `render`, `render_named_screen`,
// `render_triage`): the sidebar, its resize handle and the current screen,
// or Triage alone; the drag strip over the top; the keyboard reference over
// everything. Screens come from the injected `content` builder.

import AppKit
import SwiftUI

public struct ShellView: View {
    @State private var model: ShellModel
    private let content: (AppMode) -> AnyView
    private let projectMenu: ((String) -> AnyView)?
    private let folderMenu: ((String) -> AnyView)?

    @State private var rootTargeted = false
    @State private var rowTargeted = false
    @State private var resizeStart: Double?
    @FocusState private var focused: Bool

    /// - Parameters:
    ///   - backend: the app (or a mock).
    ///   - content: builds the screen for a mode. It runs inside the shell and
    ///     can read `@Environment(ShellModel.self)`.
    ///   - projectMenu: the right-click menu for a project row, by project id
    ///     (Rename…, Change icon…, Colour, Add section…), or nil for none.
    ///   - folderMenu: the right-click menu for a folder row, by folder id
    ///     (Rename…, Change icon…, Delete…), or nil for none.
    public init(backend: any ShellBackend,
                content: @escaping (AppMode) -> AnyView,
                projectMenu: ((String) -> AnyView)? = nil,
                folderMenu: ((String) -> AnyView)? = nil) {
        _model = State(initialValue: ShellModel(backend: backend))
        self.content = content
        self.projectMenu = projectMenu
        self.folderMenu = folderMenu
    }

    /// Builds the shell around an existing model (the gallery forces states through it).
    public init(model: ShellModel,
                content: @escaping (AppMode) -> AnyView,
                projectMenu: ((String) -> AnyView)? = nil,
                folderMenu: ((String) -> AnyView)? = nil) {
        _model = State(initialValue: model)
        self.content = content
        self.projectMenu = projectMenu
        self.folderMenu = folderMenu
    }

    private var dragging: Bool { model.taskDragActive || rootTargeted || rowTargeted }

    public var body: some View {
        let snapshot = model.snapshot
        GeometryReader { geometry in
            Group {
                if snapshot.mode == .triage {
                    content(.triage)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .padding(.top, PaperInk.titleStrip)
                } else {
                    HStack(spacing: 0) {
                        SidebarView(
                            model: model,
                            width: SidebarWidth.displayed(model.sidebarWidth, windowWidth: geometry.size.width),
                            dragging: dragging,
                            onTargetChange: { rowTargeted = $0 },
                            projectMenu: projectMenu,
                            folderMenu: folderMenu
                        )
                        resizeHandle(windowWidth: geometry.size.width)
                        main(snapshot)
                    }
                }
            }
            .frame(width: geometry.size.width, height: geometry.size.height)
        }
        .background(PaperInk.background)
        .font(TallyType.sans(13))
        .foregroundStyle(PaperInk.text)
        .overlay(alignment: .top) {
            DragStrip().frame(height: PaperInk.titleStrip)
        }
        .overlay {
            if model.shortcutsOpen {
                ShortcutSheet { model.shortcutsOpen = false }
            }
        }
        // The whole window notices a dragged task, so the sidebar can show its
        // targets while the pointer is still over the list.
        .dropDestination(for: TaskDragItem.self) { _, _ in
            model.endTaskDrag()
            return false
        } isTargeted: { now in
            rootTargeted = now
            if !now {
                DispatchQueue.main.async {
                    if !rootTargeted && !rowTargeted { model.endTaskDrag() }
                }
            }
        }
        .focusable()
        .focusEffectDisabled()
        .focused($focused)
        .onAppear {
            focused = true
            ShellRegistry.shared.register(model)
        }
        .onChange(of: snapshot) { ShellRegistry.shared.publish(model) }
        .onChange(of: model.shortcutsOpen) { _, open in
            // Give the keyboard back to the shell when the reference closes.
            if !open { focused = true }
        }
        .onKeyPress(phases: .down, action: keyDown)
        .environment(model)
        .focusedSceneValue(\.tallyShell, model)
        .background(ShellWindowChrome(theme: snapshot.themeMode))
        .ignoresSafeArea()
    }

    private func main(_ snapshot: ShellSnapshot) -> some View {
        VStack(spacing: 0) {
            if let notice = snapshot.notice, Self.showsBanner(snapshot.mode) {
                NoticeBanner(message: notice)
            }
            content(snapshot.mode)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .padding(.top, PaperInk.titleStrip)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        // `dim_drag_surface`: veil the content, leaving the sidebar targets visible.
        .overlay {
            if dragging { Color.black.opacity(Double(0x77) / 255).allowsHitTesting(false) }
        }
    }

    /// Calendar, Focus, Overview and Waiting show the app notice as a banner
    /// (`render_named_screen`); List, Day and Triage render their own.
    static func showsBanner(_ mode: AppMode) -> Bool {
        switch mode {
        case .calendar, .focus, .overview, .waiting: true
        case .list, .day, .triage: false
        }
    }

    private func resizeHandle(windowWidth: CGFloat) -> some View {
        ResizeHandle()
            .gesture(
                DragGesture(minimumDistance: 0, coordinateSpace: .global)
                    .onChanged { drag in
                        let start = resizeStart ?? SidebarWidth.displayed(model.sidebarWidth, windowWidth: windowWidth)
                        resizeStart = start
                        model.resizeSidebar(start: start, delta: drag.translation.width, windowWidth: windowWidth)
                    }
                    .onEnded { _ in
                        resizeStart = nil
                        model.finishSidebarResize()
                    }
            )
    }

    /// Keys that reach the shell (screens handle theirs first).
    private func keyDown(_ press: KeyPress) -> KeyPress.Result {
        // A plain key dismisses undo/redo feedback. Menu shortcuts are handled
        // before the view sees them, so their notice survives (`clear_app_notice`).
        if press.modifiers.isDisjoint(with: [.command, .control]) {
            model.backend.clearNotice()
        }
        // While the reference is open, "?" or esc closes it and every other
        // key is swallowed (the sheet handles keys itself when it has focus).
        if model.shortcutsOpen {
            if press.key == .escape || press.characters == "?" { model.shortcutsOpen = false }
            return .handled
        }
        if press.key == .tab, press.modifiers.isEmpty {
            model.backend.toggleTriage()
            return .handled
        }
        if press.characters == "?", model.snapshot.mode == .list {
            model.shortcutsOpen = true
            return .handled
        }
        return .ignored
    }
}

/// `notice_banner`.
struct NoticeBanner: View {
    let message: String

    var body: some View {
        Text(message)
            .font(TallyType.sans(12))
            .foregroundStyle(PaperInk.danger)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, PaperInk.gutter)
            .padding(.vertical, 9)
            .background(PaperInk.dangerBackground)
    }
}

/// `sidebar_resize_handle`: 6 pt, border colour on hover, column-resize cursor.
private struct ResizeHandle: View {
    @State private var hovered = false

    var body: some View {
        Rectangle()
            .fill(hovered ? PaperInk.border : PaperInk.background)
            .frame(width: 6)
            .frame(maxHeight: .infinity)
            .contentShape(Rectangle())
            .onHover { inside in
                hovered = inside
                // AppKit: `.pointerStyle(.columnResize)` is macOS 15+.
                if inside { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() }
            }
            .accessibilityHidden(true)
    }
}
