import AppKit
import SwiftUI
@_spi(iOSApp) import SillClientCore
import StreamProtocol

/// The stream window's toolbar, from plain values so its states can be drawn without a session
/// (`StreamToolbarPreviews`): Source, Keys, Text Size (Aa), Capture Keyboard, the host's sound, Stream Settings, Files, Record,
/// Full Screen, the round trip and Disconnect.
struct StreamToolbar: View {
    struct Actions {
        var showSources: () -> Void = {}
        var setMuted: (Bool) -> Void = { _ in }
        var setHostSendsAudio: (Bool) -> Void = { _ in }
        var changeSettings: (HostSettingsChange) -> Void = { _ in }
        var fullScreen: () -> Void = {}
        var disconnect: () -> Void = {}
        var sendFiles: () -> Void = {}
        var getFiles: () -> Void = {}
        var setTextScale: (Double?) -> Void = { _ in }
        /// The host's menus, popped up under the view it is given (HostMenus).
        var hostMenus: (NSView) -> Void = { _ in }
        /// The Menus button's view, once drawn (TEST ONLY: the harness opens the pull-down from it).
        var hostMenusAnchor: (NSView) -> Void = { _ in }
        /// The Gestures pull-down (ViewerGestures), under the view it is given, and that view once drawn.
        var gestures: (NSView) -> Void = { _ in }
        var gesturesAnchor: (NSView) -> Void = { _ in }
        /// Recording the stream (RecordControl).
        var startRecording: () -> Void = {}
        var stopRecording: () -> Void = {}
        var setRecordSound: (Bool) -> Void = { _ in }
        var showRecordings: () -> Void = {}
    }
    let hostName: String
    /// What is shown ("Desktop", "Mail — Inbox"), on the Source button that opens the picker (SourcePicker).
    let source: String
    let sourceIcon: NSImage?
    var pickerOpen = false
    let rttMs: Int?
    /// The away line while the host counts this connection as away (ViewerLinkStatus.away): "Away" on the chip.
    var away: (text: String, spoken: String)? = nil
    @Binding var exact: Bool
    @Binding var capture: Bool
    let sound: HostSound
    let muted: Bool
    var settings: ViewerSettings
    @Binding var settingsShown: Bool
    var filesSend = FilePolicy.Offering.hidden
    var filesGet = FilePolicy.Offering.hidden
    /// Aa (TextSizeControl); nil draws none.
    var textSize: ViewerTextSize? = nil
    /// The host app's name on the Menus pull-down (HostMenus.title); nil hides it.
    var hostMenus: String? = nil
    /// The Menus pull-down is open: its button stays lit, as Source's does while the picker shows.
    var hostMenusOpen = false
    /// The host takes gestures (its window list's `gestures`): the Gestures pull-down shows, lit while open.
    var gestures = false
    var gesturesOpen = false
    /// Record and its light (RecordControl); nil draws none.
    var recording: ViewerRecording? = nil
    var actions = Actions()

    var body: some View {
        HStack(spacing: 12) {
            Button(action: actions.showSources) {
                HStack(spacing: 6) {
                    if let sourceIcon {
                        Image(nsImage: sourceIcon).resizable().interpolation(.high).frame(width: 16, height: 16)
                    } else {
                        Image(systemName: "menubar.dock.rectangle").frame(width: 16, height: 16)
                    }
                    Text(source).lineLimit(1).truncationMode(.middle).frame(maxWidth: 200, alignment: .leading).fixedSize(horizontal: true, vertical: false)
                    Image(systemName: "chevron.down").font(.system(size: 9, weight: .semibold)).foregroundStyle(ViewerStyle.muted)
                        .rotationEffect(.degrees(pickerOpen ? 180 : 0))
                }
                .font(.system(size: 13, weight: .medium)).foregroundStyle(ViewerStyle.text)
                .padding(.horizontal, 8).frame(height: 28)
                .background(pickerOpen ? Color.white.opacity(0.12) : .clear, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                .contentShape(Rectangle())
                .animation(.easeOut(duration: 0.15), value: pickerOpen)
            }
            .help("Choose what to show · \u{2303}\u{2318}K")
            .accessibilityLabel("Source: \(source)")
            if let hostMenus { HostMenusButton(title: hostMenus, shown: hostMenusOpen, open: actions.hostMenus, drawn: actions.hostMenusAnchor) }
            Divider().frame(height: 20)
            Picker("Keys", selection: $exact) {
                Text("Shortcuts").tag(false)
                Text("Exact").tag(true)
            }.pickerStyle(.segmented).labelsHidden().frame(width: 145).help("Choose shortcut mapping or exact physical keys")
            if let textSize { TextSizeControl(model: textSize, set: actions.setTextScale) }
            if gestures { GesturesButton(shown: gesturesOpen, open: actions.gestures, drawn: actions.gesturesAnchor) }
            Toggle(isOn: $capture) { Image(systemName: "keyboard").frame(width: 28, height: 28).contentShape(Rectangle()).accessibilityLabel("Capture keyboard") }.toggleStyle(.button).help("Capture keyboard · Control–Option to release")
            SoundControl(hostName: hostName, sound: sound, muted: muted, actions: actions)
            StreamSettingsButton(model: settings, shown: $settingsShown, change: actions.changeSettings, setMuted: actions.setMuted)
            FilesControl(hostName: hostName, send: filesSend, get: filesGet, actions: actions)
            if let recording {
                RecordControl(model: recording, hostName: hostName, start: actions.startRecording, stop: actions.stopRecording,
                              setRecordSound: actions.setRecordSound, showFolder: actions.showRecordings)
            }
            Button(action: actions.fullScreen) { Image(systemName: "arrow.up.left.and.arrow.down.right").frame(width: 28, height: 28).contentShape(Rectangle()) }.help("Full Screen")
            LinkChip(rttMs: rttMs, away: away).fixedSize()
            Button(action: actions.disconnect) { Image(systemName: "xmark.circle.fill").frame(width: 28, height: 28).contentShape(Rectangle()) }.help("Disconnect").accessibilityLabel("Disconnect")
        }.buttonStyle(.borderless).padding(.horizontal, 18).padding(.vertical, 12)
            .background(.ultraThinMaterial, in: Capsule()).environment(\.colorScheme, .dark)
    }
}

/// The host's menus: the host app's name, as the Source button draws its source, opening the host's menu bar as a
/// pull-down (HostMenus). AppKit's menu rather than SwiftUI's `Menu`, which has no callback when a submenu opens.
private struct HostMenusButton: View {
    let title: String
    let shown: Bool
    let open: (NSView) -> Void
    var drawn: (NSView) -> Void = { _ in }
    @State private var anchor: NSView?

    var body: some View {
        Button {
            guard let anchor else { return }
            open(anchor)
        } label: {
            HStack(spacing: 6) {
                Image(systemName: "filemenu.and.selection").frame(width: 16, height: 16)
                Text(title).lineLimit(1).truncationMode(.tail).frame(maxWidth: 140, alignment: .leading).fixedSize(horizontal: true, vertical: false)
                Image(systemName: "chevron.down").font(.system(size: 9, weight: .semibold)).foregroundStyle(ViewerStyle.muted)
            }
            .font(.system(size: 13, weight: .medium)).foregroundStyle(ViewerStyle.text)
            .padding(.horizontal, 8).frame(height: 28)
            .background(shown ? Color.white.opacity(0.12) : .clear, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
            .contentShape(Rectangle())
            .background(MenuAnchor(view: $anchor, drawn: drawn))
        }
        .help("\(title)\u{2019}s menus on the host")
        .accessibilityLabel("\(title) menus")
    }
}

/// Gestures on the host (ViewerGestures): Mission Control, App Exposé, the Spaces, Apps and Show Desktop, as the
/// phones' three- and four-finger strokes send them. A pull-down, as Menus is, the same menu as Stream › Gestures.
private struct GesturesButton: View {
    let shown: Bool
    let open: (NSView) -> Void
    var drawn: (NSView) -> Void = { _ in }
    @State private var anchor: NSView?

    var body: some View {
        Button {
            guard let anchor else { return }
            open(anchor)
        } label: {
            Image(systemName: "hand.draw").frame(width: 28, height: 28)
                .background(shown ? Color.white.opacity(0.12) : .clear, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                .contentShape(Rectangle())
                .background(MenuAnchor(view: $anchor, drawn: drawn))
        }
        .help("Gestures on the host: Mission Control, Spaces, Show Desktop")
        .accessibilityLabel("Gestures")
    }
}

/// The view a pull-down hangs from, handed out once drawn.
private struct MenuAnchor: NSViewRepresentable {
    @Binding var view: NSView?
    let drawn: (NSView) -> Void
    func makeNSView(context: Context) -> NSView {
        let v = NSView()
        DispatchQueue.main.async { view = v; drawn(v) }
        return v
    }
    func updateNSView(_ nsView: NSView, context: Context) {}
}

/// The host's sound in the toolbar, next to Capture Keyboard. Sending: a toggle like Capture Keyboard's, lit
/// while muted, the speaker struck through. Send Audio off on the host: a dimmed speaker with a badge, a menu
/// that says so and turns it on. A host without sound: nothing.
struct SoundControl: View {
    let hostName: String
    let sound: HostSound
    let muted: Bool
    let actions: StreamToolbar.Actions

    var body: some View {
        switch sound {
        case .none:
            EmptyView()
        case .sending:
            Toggle(isOn: Binding(get: { muted }, set: { actions.setMuted($0) })) {
                Image(systemName: muted ? "speaker.slash.fill" : "speaker.wave.2.fill")
                    .contentTransition(.symbolEffect(.replace))
                    .frame(width: 28, height: 28).contentShape(Rectangle())
            }
            .toggleStyle(.button)
            .help(muted ? "Unmute \(hostName) · ⇧⌘M" : "Mute \(hostName) · ⇧⌘M")
            .accessibilityLabel("Mute sound from \(hostName)")
        case .off:
            Menu {
                Text("\(hostName) isn’t sending sound")
                Button("Turn On Send Audio") { actions.setHostSendsAudio(true) }
            } label: {
                Image(systemName: "speaker.badge.exclamationmark").foregroundStyle(ViewerStyle.muted)
                    .frame(width: 28, height: 28).contentShape(Rectangle())
            }
            .menuIndicator(.hidden).fixedSize()
            .help("\(hostName) isn’t sending sound")
            .accessibilityLabel("Sound off on \(hostName)")
        }
    }
}

/// The clipboard's note of the moment, under the toolbar: "Sent to ‹Mac›’s clipboard. Press ⌘V there.",
/// "Copied from ‹Mac›.", or a warning in orange ("Too long to send…", "Didn’t reach…").
struct ClipboardNoteView: View {
    let text: String
    let warning: Bool
    var body: some View {
        HStack(spacing: 7) {
            Image(systemName: warning ? "exclamationmark.triangle.fill" : "doc.on.clipboard")
                .foregroundStyle(warning ? Color.orange : ViewerStyle.accent)
            Text(text).font(.system(size: 12, weight: .medium)).foregroundStyle(ViewerStyle.text)
                .lineLimit(2).fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, 14).padding(.vertical, 8)
        .background(.ultraThinMaterial, in: Capsule()).environment(\.colorScheme, .dark)
        .frame(maxWidth: 460)
        .accessibilityElement(children: .combine)
    }
}

/// TEST ONLY: the toolbar's states and the notes drawn offscreen, for the step's Before | After shots
/// (the bare SillMenuBar's -SillRenderPreviews), and the files chip's (`files-…`).
public enum StreamToolbarPreviews {
    @MainActor public static func write(to dir: URL) {
        let host = "Studio"
        func toolbar(_ sound: HostSound, muted: Bool, rtt: Int = 4, away: AwayQuality? = nil,
                     files: FilePolicy.Offering = .hidden, textSize: ViewerTextSize? = nil,
                     recording: ViewerRecording? = ViewerRecording(row: .start, soundRow: .shown)) -> some View {
            StreamToolbar(hostName: host, source: "Safari \u{2014} Palmdesk", sourceIcon: nil, rttMs: rtt,
                          away: AwayCopy.headerLine(away), exact: .constant(false), capture: .constant(false),
                          sound: sound, muted: muted, settings: settings(.sending), settingsShown: .constant(false),
                          filesSend: files, filesGet: files, textSize: textSize, recording: recording)
        }
        func recording(_ phase: RecordingPolicy.Phase, seconds: Double? = nil, bytes: Int64 = 0, minutesLeft: Int? = nil) -> some View {
            toolbar(.sending, muted: false, recording: ViewerRecording(status: RecordingStatus(phase: phase, seconds: seconds, bytes: bytes,
                                                                                              minutesLeft: minutesLeft), row: .stop, soundRow: .shown))
        }
        // Fake signals: away from home with every device away (the away quality runs), away with a device at home,
        // and a link that cannot carry Pro (the host suggests Balanced).
        let awayRunning = AwayQuality(homeBitrate: QualityPreset.pro.rawValue, homeCaptureScale: 2, awayBitrate: QualityPreset.balanced.rawValue,
                                      awayCaptureScale: 2, thisConnectionAway: true, awayRunning: true)
        let awayHeld = AwayQuality(homeBitrate: QualityPreset.pro.rawValue, homeCaptureScale: 2, awayBitrate: QualityPreset.low.rawValue,
                                   awayCaptureScale: 1, thisConnectionAway: true, awayRunning: false)
        let behind = LinkReport(state: LinkReport.behind, withheldPerSecond: 21, bitrate: QualityPreset.balanced.rawValue, carriedKbps: 6_100,
                                suggestedBitrate: QualityPreset.low.rawValue, suggestedCaptureScale: 1)
        let behindAtHome = LinkReport(state: LinkReport.behind, withheldPerSecond: 21, bitrate: QualityPreset.pro.rawValue, carriedKbps: 9_400,
                                      suggestedBitrate: QualityPreset.balanced.rawValue)
        let lowest = LinkReport(state: LinkReport.behind, withheldPerSecond: 30, bitrate: QualityPreset.low.rawValue)
        func settings(_ sound: HostSound, pending: Set<SettingsField> = [], vdAvailable: Bool = true, paired: Bool = true,
                      encoderBusy: Bool = false, older: Bool = false, loading: Bool = false, pc: Bool = false,
                      away: AwayQuality? = nil, link: LinkReport? = nil) -> ViewerSettings {
            var state = HostSettingsState(settings: StreamSettings(maxFPS: 120, bitrate: QualityPreset.high.rawValue, captureScale: 2,
                                                                   prioritizeSpeed: false, virtualDisplay: false, directWireless: true,
                                                                   sendAudio: sound == .none ? nil : sound == .sending,
                                                                   virtualDesktop: false, virtualDesktopApps: true),
                                          persistent: true, virtualDisplayAvailable: vdAvailable,
                                          virtualDisplayNote: nil,
                                          softwareEncoder: encoderBusy, sessionPaired: paired)
            state.virtualDesktopState = VirtualDesktopState(available: true, shown: false)
            state.away = away
            state.link = link
            if let away, away.thisConnectionAway, away.awayRunning {
                state.settings.bitrate = away.awayBitrate; state.settings.captureScale = away.awayCaptureScale
            }
            if let link { state.settings.bitrate = link.bitrate }
            if let away, away.thisConnectionAway, !away.awayRunning {
                state.settings.bitrate = away.awayBitrate; state.settings.captureScale = away.awayCaptureScale
            }
            if pc {
                state.os = "windows"
                state.settings = StreamSettings(maxFPS: 60, bitrate: 15_000_000, captureScale: 0.75, prioritizeSpeed: false,
                                                virtualDisplay: false, directWireless: nil, sendAudio: true,
                                                virtualDesktop: nil, virtualDesktopApps: nil)
                state.virtualDisplayAvailable = false
                state.virtualDisplayNote = "Install the Palmdesk display driver on \(host) to use it."
            }
            var shown = state.settings
            if pending.contains(.bitrate) { shown.bitrate = QualityPreset.ultra.rawValue }
            return ViewerSettings(host: loading || older ? nil : state, shown: loading || older ? nil : shown, pending: pending,
                                  problem: nil, hostName: host, hasSound: sound != .none, muted: false, waitedLong: older,
                                  remoteAccessOn: true)
        }
        /// A stream window's top: a picture (a plain gradient), the toolbar, the line under it, and the cover.
        func window(line: ViewerLinkStatus? = nil, shade: LockedMac.Shade? = nil, away: AwayQuality? = nil, pcHost: Bool = false) -> some View {
            ZStack(alignment: .top) {
                LinearGradient(colors: [Color(red: 0.25, green: 0.33, blue: 0.48), Color(red: 0.12, green: 0.14, blue: 0.2)],
                               startPoint: .topLeading, endPoint: .bottomTrailing)
                if let shade { LockShadeView(shade: shade, hostName: host, paired: true, pc: pcHost) }
                VStack(spacing: 8) {
                    toolbar(.sending, muted: false, rtt: away == nil ? 4 : 48, away: away)
                    if let text = line?.streamLine { LinkLineView(text: text, lines: line?.streamLineLines ?? 2) }
                }.padding(.top, 12)
            }
            .frame(width: 704, height: 400)
            .clipShape(RoundedRectangle(cornerRadius: 10))
        }
        func status(_ away: AwayQuality?, _ link: LinkReport?, lockView: Bool = false) -> ViewerLinkStatus {
            var s = HostSettingsState(settings: StreamSettings(maxFPS: 60, bitrate: link?.bitrate ?? 0, captureScale: 2, prioritizeSpeed: false,
                                                               virtualDisplay: false, directWireless: true, sendAudio: nil, virtualDesktop: nil, virtualDesktopApps: nil),
                                      persistent: true, virtualDisplayAvailable: true, virtualDisplayNote: nil, softwareEncoder: false)
            s.away = away; s.link = link
            return ViewerLinkStatus(host: s, hostName: host, lockView: lockView)
        }
        func panel(_ model: ViewerSettings) -> some View {
            StreamSettingsPanel(model: model).clipShape(RoundedRectangle(cornerRadius: 12))
                .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(ViewerStyle.stroke))
        }
        func files(_ chip: ViewerFiles.Chip?) -> AnyView {
            AnyView(VStack(spacing: 8) { toolbar(.sending, muted: false, files: .yes); if let chip { FilesChipView(chip: chip) } })
        }
        let pc = "Studio PC"
        func sent(_ phase: OutgoingFiles.Phase, acked: UInt64 = 0) -> ViewerFiles.Chip? {
            ViewerFiles.chip(out: OutgoingFiles(serial: 1, phase: phase, names: ["Quarterly notes.txt", "Floor plan.pdf"], total: 2_400_000,
                                                acked: acked, since: 1), incoming: nil, host: pc)
        }
        func got(_ phase: IncomingFiles.Phase, written: UInt64 = 0) -> ViewerFiles.Chip? {
            ViewerFiles.chip(out: nil, incoming: IncomingFiles(serial: 2, phase: phase, names: ["Invoice 0412.pdf"], total: 1_800_000,
                                                               written: written, since: 1, asked: phase != .asking), host: pc)
        }
        let shots: [(String, AnyView)] = [
            ("toolbar-record-idle", AnyView(toolbar(.sending, muted: false))),
            ("toolbar-record-count", AnyView(recording(.counting(2)))),
            ("toolbar-record-starting", AnyView(recording(.starting))),
            ("toolbar-record-on", AnyView(recording(.recording, seconds: 42, bytes: 126_000_000))),
            ("toolbar-record-low", AnyView(recording(.recording, seconds: 3_723, bytes: 1_400_000_000, minutesLeft: 4))),
            ("note-recording-saved", AnyView(VStack(spacing: 8) { toolbar(.sending, muted: false)
                RecordingNoteChip(note: RecordingNote(text: RecordingPolicy.Copy.note(.stop, movies: 1, failure: nil, device: "Mac", mac: host,
                    macTakesAsks: true, place: ViewerRecordings.place) ?? "", warning: false), show: {}) })),
            ("toolbar-sound", AnyView(toolbar(.sending, muted: false))),
            ("toolbar-muted", AnyView(toolbar(.sending, muted: true))),
            ("toolbar-send-audio-off", AnyView(toolbar(.off, muted: false))),
            ("toolbar-no-sound", AnyView(toolbar(.none, muted: false))),
            ("note-sent", AnyView(VStack(spacing: 8) { toolbar(.sending, muted: false)
                ClipboardNoteView(text: ClipboardPolicy.Copy.sent(mac: host), warning: false) })),
            ("note-copied", AnyView(VStack(spacing: 8) { toolbar(.sending, muted: false)
                ClipboardNoteView(text: ViewerClipboard.copiedNote(mac: host), warning: false) })),
            ("settings-panel", AnyView(panel(settings(.sending)))),
            ("settings-panel-pending", AnyView(panel(settings(.sending, pending: [.bitrate])))),
            ("settings-panel-limits", AnyView(panel(settings(.off, vdAvailable: false, paired: false, encoderBusy: true)))),
            ("settings-panel-loading", AnyView(panel(settings(.sending, loading: true)))),
            ("settings-panel-older", AnyView(panel(settings(.none, older: true)))),
            ("settings-panel-pc-host", AnyView(panel(settings(.sending, pc: true)))),
            ("toolbar-away", AnyView(toolbar(.sending, muted: false, rtt: 48, away: awayRunning))),
            ("link-line-behind", AnyView(window(line: status(awayRunning, behind), away: awayRunning))),
            ("link-line-lowest", AnyView(window(line: status(awayRunning, lowest), away: awayRunning))),
            ("settings-panel-away", AnyView(panel(settings(.sending, away: awayRunning)))),
            ("settings-panel-away-behind", AnyView(panel(settings(.sending, away: awayRunning, link: behind)))),
            ("settings-panel-home-held", AnyView(panel(settings(.sending, away: awayHeld, link: behindAtHome)))),
            ("settings-panel-behind-at-home", AnyView(panel(settings(.sending, link: behindAtHome)))),
            ("locked-other-user", AnyView(window(shade: .locked(.otherUser)))),
            ("locked-other-user-pc", AnyView(window(shade: .locked(.otherUser), pcHost: true))),
            ("locked-unlocking", AnyView(window(shade: .unlocking))),
            ("locked-off-console-view", AnyView(window(line: status(nil, nil, lockView: true)))),
            ("note-too-long", AnyView(VStack(spacing: 8) { toolbar(.sending, muted: false)
                ClipboardNoteView(text: ClipboardPolicy.Copy.tooLong(mac: host), warning: true) })),
            ("toolbar-files", AnyView(toolbar(.sending, muted: false, files: .yes))),
            ("toolbar-textsize-off", AnyView(toolbar(.sending, muted: false, textSize: ViewerTextSize(scale: nil, offersOff: true, available: true)))),
            ("toolbar-textsize-125", AnyView(toolbar(.sending, muted: false, textSize: ViewerTextSize(scale: 1.25, offersOff: true, available: true)))),
            ("toolbar-textsize-desktop", AnyView(toolbar(.sending, muted: false, textSize: ViewerTextSize(scale: 1.25, offersOff: true, available: false)))),
            ("files-offering", files(sent(.offering))),
            ("files-sending", files(sent(.sending, acked: 1_080_000))),
            ("files-sent", files(sent(.done(FileTransfer(op: "done", transfer: 1, place: "Downloads\\Palmdesk"))))),
            ("files-folder", files(sent(.stopped(reason: DeviceFilesCopy.folderReason, message: nil, byPeer: false, name: "Photos")))),
            ("files-off", files(sent(.stopped(reason: FileReason.off.rawValue, message: nil, byPeer: true, name: nil)))),
            ("files-picking", files(got(.picking))),
            ("files-asking", files(got(.asking))),
            ("files-receiving", files(got(.receiving, written: 1_260_000))),
            ("files-received", files(got(.done(["Invoice 0412.pdf"])))),
            ("files-receive-lost", files(got(.stopped(reason: FileReason.lost.rawValue, message: nil, byPeer: false, name: nil)))),
        ]
        for (name, view) in shots {
            let framed = view.padding(28).frame(width: 760)
                .background(LinearGradient(colors: [Color(white: 0.30), Color(white: 0.16)], startPoint: .top, endPoint: .bottom))
                .tint(ViewerStyle.accent).preferredColorScheme(.dark)
            let hosting = NSHostingView(rootView: framed)
            hosting.appearance = NSAppearance(named: .darkAqua)
            hosting.frame.size = hosting.fittingSize
            let window = NSWindow(contentRect: hosting.frame, styleMask: [.borderless], backing: .buffered, defer: false)
            window.contentView = hosting
            hosting.layoutSubtreeIfNeeded()
            guard let rep = hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds) else { continue }
            hosting.cacheDisplay(in: hosting.bounds, to: rep)
            try? rep.representation(using: .png, properties: [:])?.write(to: dir.appendingPathComponent("\(name).png"))
        }
    }
}
