// The Calendar pane of the Settings window (⌘,), after the approved mockup.

import AppKit
import SwiftUI

/// The pane's text inks, in one place so the contrast test reads what the view draws.
enum CalendarSettingsLook {
    /// `muted`, not `faint`: the header is text and must reach 4.5:1.
    static let accountInk = PaperInk.muted
    static let newInk = PaperInk.muted
    static let footnoteInk = PaperInk.muted
    static let explanationInk = PaperInk.muted
    static var textInks: [(String, Color)] {
        [("account header", accountInk), ("New tag", newInk), ("footnote", footnoteInk),
         ("request/denied explanation", explanationInk)]
    }
}

public struct CalendarSettingsView: View {
    @State private var model: CalendarSettingsModel

    public init(backend: CalendarSettingsBackend) {
        _model = State(initialValue: CalendarSettingsModel(backend: backend))
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                if let labels = model.labels {
                    switch model.state {
                    case .granted: list(labels)
                    case .notDetermined: request(labels)
                    case .denied: denied(labels)
                    }
                }
            }
            .padding(.horizontal, 28)
            .padding(.vertical, 20)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(PaperInk.background)
        .frame(minWidth: 420)
        .onAppear { model.appear() }
        .onDisappear { model.disappear() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            model.refreshAccess()
        }
    }

    private func list(_ labels: CalendarSettingsLabels) -> some View {
        Group {
            ForEach(model.groups) { group in
                card {
                    Text(group.account.uppercased())
                        .font(TallyType.label)
                        .tracking(0.9)
                        .foregroundStyle(CalendarSettingsLook.accountInk)
                        .padding(.horizontal, 14).padding(.vertical, 8)
                        .accessibilityAddTraits(.isHeader)
                    ForEach(group.calendars) { row in
                        divider
                        calendarRow(row, labels)
                    }
                }
            }
            card {
                switchRow(labels.showAllDay, isOn: model.showAllDay) { model.setShowAllDay($0) }
                divider
                switchRow(labels.showDeclined, isOn: model.showDeclined) { model.setShowDeclined($0) }
            }
            Text(labels.footnote)
                .font(TallyType.meta)
                .foregroundStyle(CalendarSettingsLook.footnoteInk)
                .padding(.horizontal, 2)
        }
    }

    private func calendarRow(_ row: CalendarSettingsRow, _ labels: CalendarSettingsLabels) -> some View {
        HStack(spacing: 10) {
            Toggle(isOn: Binding(get: { row.on }, set: { model.setEnabled(row.id, $0) })) {
                HStack(spacing: 10) {
                    Circle()
                        .fill(DayEventLook.color(hex: row.color))
                        .frame(width: 8, height: 8)
                        .accessibilityHidden(true)
                    Text(row.title)
                }
            }
            .toggleStyle(.checkbox)
            Spacer(minLength: 0)
            if model.isNew(row.id) {
                Text(labels.new)
                    .font(TallyType.caption)
                    .foregroundStyle(CalendarSettingsLook.newInk)
            }
        }
        .font(TallyType.body)
        .foregroundStyle(PaperInk.text)
        .padding(.horizontal, 14).padding(.vertical, 8)
    }

    private func switchRow(_ title: String, isOn: Bool, set: @escaping (Bool) -> Void) -> some View {
        Toggle(title, isOn: Binding(get: { isOn }, set: set))
            .toggleStyle(.switch)
            .font(TallyType.body)
            .foregroundStyle(PaperInk.text)
            .padding(.horizontal, 14).padding(.vertical, 8)
    }

    private func request(_ labels: CalendarSettingsLabels) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(labels.requestExplanation)
                .font(TallyType.meta)
                .foregroundStyle(CalendarSettingsLook.explanationInk)
            Button(labels.requestButton) { Task { await model.requestAccess() } }
                .buttonStyle(CalendarSettingsPillStyle())
        }
    }

    private func denied(_ labels: CalendarSettingsLabels) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(labels.deniedExplanation)
                .font(TallyType.meta)
                .foregroundStyle(CalendarSettingsLook.explanationInk)
            Button(labels.deniedButton) { model.openPrivacySettings() }
                .buttonStyle(CalendarSettingsPillStyle())
        }
    }

    private var divider: some View {
        Rectangle().fill(PaperInk.border).frame(height: 1)
    }

    private func card<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 0, content: content)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(PaperInk.surface, in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(PaperInk.border, lineWidth: 1))
    }
}

/// The mockup's outlined pill button in the link colour.
private struct CalendarSettingsPillStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(TallyType.sans(TallyType.metaSize, weight: .semibold))
            .foregroundStyle(PaperInk.link)
            .padding(.horizontal, 14).padding(.vertical, 5)
            .overlay(Capsule().strokeBorder(PaperInk.link, lineWidth: 1))
            .opacity(configuration.isPressed ? 0.6 : 1)
    }
}
