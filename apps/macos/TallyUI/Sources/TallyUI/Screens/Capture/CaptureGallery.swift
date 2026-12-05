// Gallery entry for the Capture screen: a stand-in list window over the mock
// backend, with in-process triggers for the overlay.
//
//   TALLY_GALLERY=capture swift run TallyGallery
//   TALLY_CAPTURE_HOTKEY=ctrl+alt+cmd+space   the gallery's global hotkey (default);
//       ⌥Space is refused here: the real Tally may own it and Carbon would
//       silently keep delivering presses to it
//   TALLY_CAPTURE_DRIVE=…                      see CaptureDriver.swift

import SwiftUI

enum CaptureGallery {
    @MainActor static var installed: (CaptureController, MockCaptureBackend)?

    @MainActor
    static func make() -> AnyView {
        let (controller, backend) = installed ?? {
            let backend = MockCaptureBackend(captured: ["Renew passport", "Email the landlord about the boiler"])
            let env = ProcessInfo.processInfo.environment
            var hotkey = env["TALLY_CAPTURE_HOTKEY"] ?? "ctrl+alt+cmd+space"
            if (try? HotkeySpec.parse(hotkey)) == HotkeySpec.defaultCapture {
                FileHandle.standardError.write(Data("tally capture gallery: refusing ⌥Space; using ctrl+alt+cmd+space\n".utf8))
                hotkey = "ctrl+alt+cmd+space"
            }
            let controller = CaptureController.install(backend: backend, hotkey: hotkey)
            installed = (controller, backend)
            CaptureDriver.startIfRequested(controller: controller, backend: backend)
            return (controller, backend)
        }()
        return AnyView(CaptureGalleryView(controller: controller, backend: backend))
    }
}

private struct CaptureGalleryView: View {
    let controller: CaptureController
    @ObservedObject var backend: MockCaptureBackend
    @State private var refuse = false
    @State private var status = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(verbatim: "Capture gallery")
                .font(TallyType.screenTitle)
                .foregroundStyle(PaperInk.text)
            Text(verbatim: "Stand-in list window. The overlay files into the mock below.")
                .font(TallyType.meta)
                .foregroundStyle(PaperInk.muted)
            HStack(spacing: 10) {
                Button(L("Capture…")) { controller.requestLocal() }
                    .keyboardShortcut("n", modifiers: [.command, .shift])
                Button(action: { controller.requestFromHotkey() }) {
                    Text(verbatim: "Open as from the hotkey")
                }
                Toggle(isOn: $refuse) { Text(verbatim: "Refuse next capture") }
                    .onChange(of: refuse) { backend.refuseNext = refuse ? "the disk is full" : nil }
            }
            Text(verbatim: status)
                .font(TallyType.meta)
                .foregroundStyle(PaperInk.faint)
            Divider()
            ForEach(Array(backend.captured.enumerated()), id: \.offset) { _, title in
                Text(verbatim: title)
                    .font(TallyType.sans(15))
                    .foregroundStyle(PaperInk.text)
            }
            if let notice = backend.lastNotice {
                Text(verbatim: notice).font(TallyType.meta).foregroundStyle(PaperInk.muted)
            }
            Spacer()
        }
        .padding(PaperInk.gutter)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(PaperInk.background)
        .onAppear(perform: refreshStatus)
        .onReceive(Timer.publish(every: 0.5, on: .main, in: .common).autoconnect()) { _ in refreshStatus() }
    }

    private func refreshStatus() {
        let hotkey = switch controller.hotkeyStatus {
        case .none: "no global hotkey"
        case .unavailable(let reason): "hotkey unavailable: \(reason)"
        case .registered(let spec): "hotkey \(spec) registered (unconfirmed until a press arrives)"
        case .confirmed(let spec): "hotkey \(spec) confirmed"
        }
        status = "\(hotkey) · undo \(backend.canUndo ? "yes" : "no") · redo \(backend.canRedo ? "yes" : "no")"
        if !refuse || backend.refuseNext != nil { return }
        refuse = false
    }
}
