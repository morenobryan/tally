// The one confirmation for an action that cannot be undone or that moves
// data somewhere the person may not expect. It states the action, says what
// happens to what it touches, and defaults to Cancel: a bare return backs out,
// and only a deliberate click (or tab and space) on the danger button goes
// ahead. Archive, folder delete and, later, person and section delete use it.

import SwiftUI

public struct DestructiveConfirm: View {
    let title: String
    let consequence: String
    let confirmLabel: String
    let error: String?
    let onCancel: () -> Void
    let onConfirm: () -> Void
    @FocusState private var cancelFocused: Bool

    public init(
        title: String,
        consequence: String,
        confirmLabel: String,
        error: String? = nil,
        onCancel: @escaping () -> Void,
        onConfirm: @escaping () -> Void
    ) {
        self.title = title
        self.consequence = consequence
        self.confirmLabel = confirmLabel
        self.error = error
        self.onCancel = onCancel
        self.onConfirm = onConfirm
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(verbatim: title)
                .font(TallyType.sans(14, weight: .semibold))
                .foregroundStyle(PaperInk.text)
            Text(verbatim: consequence)
                .font(TallyType.meta)
                .foregroundStyle(PaperInk.muted)
                .fixedSize(horizontal: false, vertical: true)
            if let error {
                Text(verbatim: error)
                    .font(TallyType.meta)
                    .foregroundStyle(PaperInk.danger)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: 8) {
                Spacer()
                Button(L("Cancel"), action: onCancel)
                    .buttonStyle(ManagementQuietButtonStyle())
                    .focused($cancelFocused)
                Button(confirmLabel, action: onConfirm)
                    .buttonStyle(DestructiveConfirmButtonStyle())
            }
        }
        .onAppear { cancelFocused = true }
    }
}

/// The confirm button: danger-tinted so it reads as the risky choice.
struct DestructiveConfirmButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: 5)
        return configuration.label
            .font(TallyType.sans(12))
            .foregroundStyle(PaperInk.danger)
            .padding(.horizontal, 12)
            .padding(.vertical, 5)
            .background(PaperInk.dangerBackground, in: shape)
            .overlay(shape.strokeBorder(PaperInk.danger.opacity(0.5), lineWidth: 1))
            .opacity(configuration.isPressed ? 0.8 : 1)
            .contentShape(Rectangle())
    }
}
