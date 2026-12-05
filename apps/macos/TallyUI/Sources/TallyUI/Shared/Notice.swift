// The one transient message every screen uses. `.info` is a neutral
// confirmation ("Snoozed · ⌘Z") that dismisses itself; `.error` keeps the
// danger style and stays until the next key. Both are drawn as an overlay
// (`noticeOverlay`), so a message never moves the layout under it.

import AppKit
import SwiftUI

public enum NoticeStyle: Equatable, Sendable {
    case info, error

    /// The style of a message the shell posted: undo, redo and backup results
    /// are confirmations; anything else the shell says is a refusal.
    @MainActor
    public static func forAppNotice(_ text: String) -> NoticeStyle {
        let confirmations = [L("undid: {}"), L("redid: {}"), L("backed up to {}"), L("Changes discarded")]
        let isConfirmation = confirmations.contains { template in
            text.hasPrefix(template.replacingOccurrences(of: "{}", with: ""))
        }
        return isConfirmation ? .info : .error
    }
}

public struct Notice: Equatable, Sendable {
    public var text: String
    public var style: NoticeStyle

    public init(_ text: String, style: NoticeStyle) {
        self.text = text
        self.style = style
    }
}

public enum NoticeTiming {
    /// How long an `.info` notice stays.
    public static let infoDuration: Duration = .seconds(3)
}

public enum NoticeAutoDismiss {
    /// Waits `NoticeTiming.infoDuration`, then calls `onDismiss`. Errors never
    /// dismiss themselves, and a cancelled wait dismisses nothing. `sleep` is
    /// injectable so tests need no real clock.
    @MainActor
    public static func run(
        style: NoticeStyle,
        sleep: (Duration) async throws -> Void = { try await Task.sleep(for: $0) },
        onDismiss: @MainActor () -> Void
    ) async {
        guard style == .info else { return }
        do { try await sleep(NoticeTiming.infoDuration) } catch { return }
        onDismiss()
    }
}

public enum NoticeAnnouncer {
    /// Tells VoiceOver a notice appeared (it is drawn over the screen, not
    /// focused, so nothing else would speak it).
    @MainActor
    public static func announce(_ text: String) {
        guard let app = NSApp else { return }
        NSAccessibility.post(
            element: app,
            notification: .announcementRequested,
            userInfo: [
                .announcement: text,
                .priority: NSAccessibilityPriorityLevel.high.rawValue,
            ]
        )
    }
}

public struct NoticeView: View {
    let style: NoticeStyle
    let text: String
    var onDismiss: () -> Void

    public init(style: NoticeStyle, text: String, onDismiss: @escaping () -> Void = {}) {
        self.style = style
        self.text = text
        self.onDismiss = onDismiss
    }

    public var body: some View {
        let shape = RoundedRectangle(cornerRadius: 6)
        Text(verbatim: text)
            .font(TallyType.sans(12))
            .foregroundStyle(style == .error ? PaperInk.danger : PaperInk.text)
            .multilineTextAlignment(.leading)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 12)
            .padding(.vertical, 7)
            .background(style == .error ? PaperInk.dangerBackground : PaperInk.panel, in: shape)
            .overlay(shape.strokeBorder(style == .error ? PaperInk.danger.opacity(0.35) : PaperInk.border, lineWidth: 1))
            .task(id: text) {
                NoticeAnnouncer.announce(text)
                await NoticeAutoDismiss.run(style: style, onDismiss: onDismiss)
            }
            .accessibilityElement(children: .combine)
    }
}

public extension View {
    /// Floats `notice` over the bottom of this view without taking any layout
    /// space or any clicks. Apply it to a screen's content area, above its
    /// composer or footer, so it never covers a header or search field.
    func noticeOverlay(_ notice: Notice?, onDismiss: @escaping () -> Void = {}) -> some View {
        overlay(alignment: .bottom) {
            if let notice {
                NoticeView(style: notice.style, text: notice.text, onDismiss: onDismiss)
                    .padding(.horizontal, PaperInk.gutter)
                    .padding(.bottom, 8)
                    .allowsHitTesting(false)
            }
        }
    }
}
