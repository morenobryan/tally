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

    @Environment(\.shortcutSheetHostedByApp) private var sheetHostedByApp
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
                        // One veil over the handle and the content, so the
                        // handle does not stay bright beside the dimmed column.
                        HStack(spacing: 0) {
                            resizeHandle(windowWidth: geometry.size.width)
                            main(snapshot)
                        }
                        .dragVeil(active: dragging)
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
            // The app hosts the sheet itself, above its Details and
            // Management overlays (`ShortcutSheetLayer`).
            if model.shortcutsOpen, !sheetHostedByApp {
                ShortcutSheet(mode: snapshot.mode) { model.shortcutsOpen = false }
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
        // Every screen draws the app notice itself, above its own footer.
        VStack(spacing: 0) {
            content(snapshot.mode)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .padding(.top, PaperInk.titleStrip)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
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
        // AppKit: an active field editor means a text field has the keyboard.
        let editing = NSApp.keyWindow?.firstResponder is NSTextView
        return model.keyDown(ListKeyEvent(press), textEditing: editing) ? .handled : .ignored
    }
}

/// `dim_drag_surface`: while a task is dragged, the content (and the resize
/// handle beside it) dims once, leaving the sidebar targets visible. There was
/// a veil in the Shell and another in the list column: together about 72%.
enum DragVeil {
    /// How many layers draw it. Screens must not add their own.
    static let layers = 1
    static let opacity: Double = 0.3
    /// The darkness the content actually gets.
    static var effectiveOpacity: Double { 1 - pow(1 - opacity, Double(layers)) }
}

extension View {
    /// Dims this view for a task drag (`DragVeil`); it never takes a click.
    func dragVeil(active: Bool) -> some View {
        overlay {
            if active { Color.black.opacity(DragVeil.opacity).allowsHitTesting(false) }
        }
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


private struct ShortcutSheetHostedKey: EnvironmentKey {
    static let defaultValue = false
}

public extension EnvironmentValues {
    /// Set by the app on its ShellView when it draws the keyboard reference
    /// itself, topmost, with `ShortcutSheetLayer`.
    var shortcutSheetHostedByApp: Bool {
        get { self[ShortcutSheetHostedKey.self] }
        set { self[ShortcutSheetHostedKey.self] = newValue }
    }
}

/// The keyboard reference as the topmost layer of the window, above every
/// overlay (Details, Management), so ⌘/ shows it wherever you are. It reads
/// the active shell from `ShellRegistry`.
public struct ShortcutSheetLayer: View {
    @ObservedObject private var registry = ShellRegistry.shared

    public init() {}

    public var body: some View {
        if let model = registry.active, model.shortcutsOpen {
            ShortcutSheet(mode: registry.snapshot?.mode ?? model.snapshot.mode) { model.shortcutsOpen = false }
        }
    }
}
