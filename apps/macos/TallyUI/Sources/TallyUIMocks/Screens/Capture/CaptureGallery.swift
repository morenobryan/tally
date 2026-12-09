// Gallery entry for the Capture screen: a stand-in list window over the mock
// backend, with in-process triggers for the overlay.
//
//   TALLY_GALLERY=capture swift run TallyGallery
//   TALLY_CAPTURE_HOTKEY=ctrl+alt+cmd+space   the gallery's global hotkey (default);
//       ⌥Space is refused here: the real Tally may own it and Carbon would
//       silently keep delivering presses to it
//   TALLY_CAPTURE_DRIVE=…                      see CaptureDriver.swift
//   TALLY_GALLERY_CAPTURE=idle|text|notice|info   no stand-in window: the real
//       CaptureView alone, in that state (for screenshots)

@testable import TallyUI
import SwiftUI

enum CaptureGallery {
    @MainActor static var installed: (CaptureController, MockCaptureBackend)?

    @MainActor
    static func make() -> AnyView {
        if let name = ProcessInfo.processInfo.environment["TALLY_GALLERY_CAPTURE"],
           let frame = CaptureGalleryFrame.state(for: name) {
            return AnyView(CaptureFrameView(frame: frame))
        }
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
                .foregroundStyle(PaperInk.muted)
            Divider()
            ForEach(Array(backend.captured.enumerated()), id: \.offset) { _, title in
                Text(verbatim: title)
                    .font(TallyType.sans(13))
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

/// One state of the real capture view, for the gallery and the critique:
/// what is typed and which message shows.
struct CaptureGalleryFrame: Equatable {
    var text: String
    var notice: String?
    var info: String?

    /// `idle` (empty), `text` (a line typed), `notice` (a refusal) or `info`
    /// ("Added to Inbox"); nil for any other name.
    @MainActor
    static func state(for name: String) -> CaptureGalleryFrame? {
        switch name {
        case "idle": CaptureGalleryFrame(text: "", notice: nil, info: nil)
        case "text": CaptureGalleryFrame(text: "Call the dentist about Friday !p2 ~fri @work", notice: nil, info: nil)
        case "notice": CaptureGalleryFrame(text: "", notice: L("Add a title, then try again."), info: nil)
        case "info": CaptureGalleryFrame(text: "", notice: nil, info: L("Added to Inbox"))
        default: nil
        }
    }

    @MainActor
    func apply(to model: CaptureModel) {
        model.notice = notice
        model.info = info
        model.field?.stringValue = text
        model.preview = MockCaptureBackend().preview(text)
    }
}

/// The real `CaptureView`, centred on the paper (the overlay panel is a
/// separate window, so the gallery draws its content on its own).
private struct CaptureFrameView: View {
    let frame: CaptureGalleryFrame
    @StateObject private var model = CaptureModel()

    var body: some View {
        ZStack {
            PaperInk.background.ignoresSafeArea()
            CaptureView(model: model)
                .shadow(color: .black.opacity(0.18), radius: 14, y: 6)
        }
        .onAppear {
            // The field exists once the hosting view has built it. Settle the
            // text, then drop the field's focus: a focused field selects its
            // whole text in the system blue and offers completions, which the
            // real panel's own field editor does not.
            DispatchQueue.main.async { frame.apply(to: model) }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) {
                model.field?.window?.makeFirstResponder(nil)
            }
        }
    }
}
