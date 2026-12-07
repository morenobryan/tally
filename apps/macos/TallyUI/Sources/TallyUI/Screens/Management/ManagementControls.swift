// Small controls the management modal shares, ported from controls.rs and
// the helpers at the bottom of management.rs.

import SwiftUI

enum ManagementStyle {
    /// The modal scrim, over the title strip too; always darkens the page.
    static let overlay = PaperInk.scrim
    // `floating_shadow`: hsla(0.08, 0.24, 0.06) ≈ #130F0C, and a fine highlight.
    static let floating = Color.dynamic(light: (0x130F0C, 0.11), dark: (0x130F0C, 0.34))
    static let floatingHighlight = Color.dynamic(light: (0xF8F5EF, 0.28), dark: (0xF8F5EF, 0.03))

    /// One card width for the panel, the archive confirm and the icon picker,
    /// so moving between them never resizes the card.
    static let panelWidth: CGFloat = 520
    static let confirmWidth: CGFloat = panelWidth
    static let pickerWidth: CGFloat = panelWidth
    /// Cards hang from the top, so one that grows (a chooser, an error) grows
    /// downward instead of shifting everything.
    static let anchorsTop = true
    static let topInset: CGFloat = 40
    /// The shadow belongs to the card's background shape, never to its content.
    static let shadowOnBackgroundOnly = true
}

extension View {
    /// The floating card every management surface uses.
    func managementCard(width: CGFloat, gap: CGFloat = 16) -> some View {
        let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        return self
            .padding(22)
            .frame(width: width, alignment: .topLeading)
            // The shadow sits on the background shape alone: on the whole card
            // it also drew a halo around the text.
            .background {
                shape.fill(PaperInk.surface)
                    .shadow(color: ManagementStyle.floating, radius: 7, x: 0, y: 5)
            }
            .overlay(shape.strokeBorder(PaperInk.border, lineWidth: 1))
            .overlay(alignment: .top) {
                shape.stroke(ManagementStyle.floatingHighlight, lineWidth: 1)
                    .mask(alignment: .top) { Rectangle().frame(height: 1) }
                    .allowsHitTesting(false)
            }
            .foregroundStyle(PaperInk.text)
    }
}

/// `section_title`: a small serif heading. The tab strip already names the
/// tab, so a heading appears only where it says something new (a rename, the
/// Sections view, an icon's target).
struct ManagementTitle: View {
    let text: String
    init(_ text: String) { self.text = text }
    var body: some View {
        Text(text).font(TallyType.serif(18, weight: TallyType.titleWeight)).foregroundStyle(PaperInk.text)
    }
}

/// `quiet_button`: muted text that warms on hover.
struct ManagementQuietButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        QuietBody(configuration: configuration)
    }

    private struct QuietBody: View {
        let configuration: Configuration
        @State private var hovering = false
        var body: some View {
            configuration.label
                .font(TallyType.sans(12))
                .foregroundStyle(hovering ? PaperInk.text : PaperInk.muted)
                .padding(.horizontal, 10)
                .padding(.vertical, 5)
                .background(
                    configuration.isPressed ? PaperInk.pressed : (hovering ? PaperInk.hover : Color.clear),
                    in: RoundedRectangle(cornerRadius: 5)
                )
                .contentShape(Rectangle())
                .onHover { hovering = $0 }
        }
    }
}

/// `primary_button`: filled with text colour, raised.
struct ManagementPrimaryButtonStyle: ButtonStyle {
    /// Disabled reads as an inert panel with muted text (5.2:1 light, 6.1:1 dark), not a faded button.
    static let disabledInk = PaperInk.muted
    static let disabledFill = PaperInk.panel

    func makeBody(configuration: Configuration) -> some View {
        PrimaryBody(configuration: configuration)
    }

    private struct PrimaryBody: View {
        let configuration: Configuration
        @State private var hovering = false
        var body: some View {
            let shape = RoundedRectangle(cornerRadius: 5)
            configuration.label
                .font(TallyType.sans(12))
                .foregroundStyle(isEnabled ? PaperInk.background : ManagementPrimaryButtonStyle.disabledInk)
                .padding(.horizontal, 12)
                .padding(.vertical, 5)
                .background(isEnabled ? PaperInk.text : ManagementPrimaryButtonStyle.disabledFill, in: shape)
                .overlay(shape.strokeBorder(isEnabled ? Color.clear : PaperInk.border, lineWidth: 1))
                .raisedShadow(shape)
                .opacity(!isEnabled ? 1 : (configuration.isPressed ? 0.85 : (hovering ? 1 : 0.94)))
                .contentShape(Rectangle())
                .onHover { hovering = $0 }
        }
        @Environment(\.isEnabled) private var isEnabled
    }
}

/// Whether the row holding an action is hovered or selected, so an action
/// that only shows then (the ↑ ↓ arrows) knows when to appear.
private struct ManagementRowActiveKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    var managementRowActive: Bool {
        get { self[ManagementRowActiveKey.self] }
        set { self[ManagementRowActiveKey.self] = newValue }
    }
}

/// The one row action: a 24 pt raised square with a muted icon (file, move,
/// delete, add). With `revealOnActive` it draws only while its row is hovered
/// or selected; it stays in the accessibility tree either way.
struct ManagementIconRowAction: View {
    /// The edge of the square, which is also the click target.
    static let size: CGFloat = 24

    let icon: String
    let help: String
    var revealOnActive = false
    let action: () -> Void
    @State private var hovering = false
    @Environment(\.managementRowActive) private var rowActive

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 4)
        Button(action: action) {
            TallyIcon(icon, size: 14, color: PaperInk.muted)
                .frame(width: Self.size, height: Self.size)
                .background(hovering ? PaperInk.hover : PaperInk.surface, in: shape)
                .raisedShadow(shape)
                .contentShape(shape)
        }
        .buttonStyle(.plain)
        .opacity(revealOnActive && !rowActive && !hovering ? 0 : 1)
        .onHover { hovering = $0 }
        .help(help)
        .accessibilityLabel(help)
    }
}

/// `icon_button`: a 24 pt bordered square showing the stored icon, or, with
/// none, a faint default glyph (a dashed box read as unfinished).
struct ManagementEntityIconButton: View {
    let stored: String?
    let action: () -> Void
    @State private var hovering = false

    /// The glyph a row with no icon shows, drawn faint.
    static let placeholderGlyph: String? = "tabler:mood-smile"
    static let placeholderOpacity: Double = 0.45

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 5)
        Button(action: action) {
            Group {
                if let stored {
                    TallyIcon(stored, size: 14, color: PaperInk.muted)
                } else if let glyph = Self.placeholderGlyph {
                    TallyIcon(glyph, size: 14, color: PaperInk.muted)
                        .opacity(hovering ? 0.8 : Self.placeholderOpacity)
                }
            }
            .frame(width: 24, height: 24)
            .background(hovering ? PaperInk.hover : PaperInk.surface, in: shape)
            .overlay(shape.strokeBorder(PaperInk.border, lineWidth: 1))
            .raisedShadow(shape)
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .help(L("Choose an icon"))
        .accessibilityLabel(L("Choose an icon"))
    }
}

/// The error line under the field. Its two lines are reserved only once an
/// error has shown in this view (`reserved`), so an error clearing never moves
/// the list below it, and a clean view has no dead band.
struct ManagementErrorSlot: View {
    let message: String?
    var reserved = true
    static let height: CGFloat = 30

    var body: some View {
        if message != nil || reserved {
            Text(verbatim: message ?? "")
                .font(TallyType.meta)
                .foregroundStyle(PaperInk.danger)
                .lineLimit(2)
                .frame(maxWidth: .infinity, alignment: .topLeading)
                .frame(height: Self.height, alignment: .top)
                .accessibilityHidden(message == nil)
        }
    }
}

/// A list row with the hover background (`.hover(bg(theme.hover))`).
struct ManagementHoverRow<Content: View>: View {
    var selected = false
    /// The row a delete confirmation is about: also outlined in danger,
    /// because the selected fill alone is about 1.1:1 on the card in dark.
    var confirming = false
    @ViewBuilder let content: () -> Content
    @State private var hovering = false

    var body: some View {
        HStack(spacing: 8, content: content)
            .environment(\.managementRowActive, hovering || selected)
            .padding(.horizontal, 6)
            .padding(.vertical, 5)
            .background(!(selected || confirming) && hovering ? PaperInk.hover : .clear, in: RoundedRectangle(cornerRadius: RibbonSelection.radius))
            .ribbonSelection(selected || confirming)
            .overlay(RoundedRectangle(cornerRadius: RibbonSelection.radius, style: .continuous).strokeBorder(PaperInk.danger, lineWidth: confirming ? 1.5 : 0))
            .onHover { hovering = $0 }
    }
}

/// The strip that switches between Folders, Projects and People: one track,
/// the active segment raised on it.
struct ManagementSegmentedControl: View {
    let segments: [(mode: ManagementMode, title: String)]
    let active: ManagementMode
    /// Off while a name is being edited: the tabs stand still until it is done.
    var enabled = true
    let choose: (ManagementMode) -> Void

    var body: some View {
        HStack(spacing: 2) {
            ForEach(segments, id: \.mode) { segment in
                Segment(title: segment.title, active: segment.mode == active) { choose(segment.mode) }
            }
        }
        .disabled(!enabled)
        .opacity(enabled ? 1 : 0.5)
        .padding(2)
        .background(PaperInk.background, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(PaperInk.border, lineWidth: 1))
        .fixedSize()
    }

    private struct Segment: View {
        let title: String
        let active: Bool
        let action: () -> Void
        @State private var hovering = false

        var body: some View {
            let shape = RoundedRectangle(cornerRadius: 5, style: .continuous)
            Button(action: action) {
                Text(title)
                    .font(TallyType.sans(12, weight: active ? .semibold : .regular))
                    .foregroundStyle(active || hovering ? PaperInk.text : PaperInk.muted)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 4)
                    .background(active ? PaperInk.surface : (hovering ? PaperInk.hover : .clear), in: shape)
                    .overlay(shape.strokeBorder(active ? PaperInk.border : .clear, lineWidth: 1))
                    .contentShape(shape)
            }
            .buttonStyle(.plain)
            .onHover { hovering = $0 }
            .accessibilityAddTraits(active ? .isSelected : [])
        }
    }
}

/// A text control in a row: 11 pt muted, the whole label clickable. With
/// `bordered` it reads as a dropdown ("Life ▾").
struct ManagementTextAction: View {
    let title: String
    let help: String
    var bordered = false
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 5)
        Button(action: action) {
            Text(title)
                .font(TallyType.sans(11))
                .foregroundStyle(hovering ? PaperInk.text : PaperInk.muted)
                .lineLimit(1)
                .fixedSize()
                .padding(.horizontal, 7)
                .padding(.vertical, 3)
                .background(hovering ? PaperInk.hover : .clear, in: shape)
                .overlay(shape.strokeBorder(bordered ? PaperInk.border : .clear, lineWidth: 1))
                .contentShape(shape)
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .help(help)
        .accessibilityLabel(bordered ? "\(help), \(title)" : title)
    }
}
