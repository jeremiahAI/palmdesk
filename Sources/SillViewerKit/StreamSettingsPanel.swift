import AppKit
import SwiftUI
@_spi(iOSApp) import SillClientCore
import StreamProtocol

/// The stream window's Stream Settings popover: the host's settings a phone's Settings panel changes
/// (iOSClient/HostSettingsPanel.swift's Mac part), set from the viewer the same way — kind 17 through the phones'
/// ledger (`SillClient.changeSettings`), one field per control as an absolute value, the row showing the pick at once
/// with a spinner until the host answers. Nothing new on the wire. Direct Wireless is left to the host's own menu:
/// it is how devices reach the host, not how this stream looks.
///
/// `ViewerSettings` decides what each row shows from plain values, so the rules are tested without a view
/// (Tests/ViewerSettingsTests.swift) and the popover's states draw without a session (`StreamToolbarPreviews`).
struct ViewerSettings: Equatable {
    enum Phase: Equatable {
        /// No settings from this host yet.
        case loading
        /// Connected a while and still none: a host too old to take settings from a device.
        case older
        case ready
    }
    struct Toggle: Equatable {
        var on: Bool
        var enabled: Bool
        var pending: Bool
        /// Under the row: why it is disabled, or what it does.
        var note: String?
        var warning = false
    }
    struct Quality: Equatable, Identifiable {
        var bitrate: Int
        var title: String
        var id: Int { bitrate }
    }
    struct Scale: Equatable, Identifiable {
        var title: String
        var value: Double
        var id: Double { value }
    }
    /// A PC host's own choices (sill-windows' `design::QUALITIES`, `SCALES` and `FRAME_RATES`, which its tray
    /// and the Windows viewer offer); a Mac's are its menu's.
    static let pcQualities = [Quality(bitrate: 8_000_000, title: "Low"), Quality(bitrate: 15_000_000, title: "Standard"),
                              Quality(bitrate: 40_000_000, title: "High")]
    static let pcScales = [Scale(title: "Half", value: 0.5), Scale(title: "\u{be}", value: 0.75), Scale(title: "Full", value: 1)]
    static let pcRates = [30, 60, 120]
    static let macScales = [Scale(title: "Retina", value: 2), Scale(title: "Standard", value: 1)]
    static let macRates = [60, 120]

    var phase: Phase
    var hostName: String
    var bitrate = 0
    var qualityName = ""
    var qualities: [Quality] = []
    var captureScale = 2.0
    var scales: [Scale] = []
    var maxFPS = 60
    var rates: [Int] = []
    var pending: Set<SettingsField> = []
    var prioritizeSpeed = Toggle(on: false, enabled: true, pending: false)
    /// Nil: a Mac host that cannot make one (a SillHost without the AppKit loop) while it is off. Its
    /// only remedy is a command-line flag, nothing a viewer's user can do, so there is no row. A
    /// Windows host's reason (install the display driver) is one they can act on, so its row stays.
    var virtualDisplay: Toggle? = Toggle(on: false, enabled: true, pending: false)
    /// Nil: a host without the Virtual Desktop, or without Open Apps on it (no row).
    var virtualDesktop: Toggle?
    var virtualDesktopApps: Toggle?
    /// Nil: a host without sound (no Sound group).
    var sendAudio: Toggle?
    var muted = false
    /// Above the rows: the hardware encoder's note, an unanswered pick.
    var callouts: [String] = []
    /// Under the title while the host counts this connection as away: "Away: Low · Standard" (AwayCopy.headerLine).
    var awayLine: String?
    /// While the link cannot carry the quality: the phones' callout, with its "Use Low · Standard" (AwayCopy.callout).
    var linkCallout: AwayCopy.Callout?
    /// Under the stream rows' footer: what away from home streams at (AwayCopy.footnote).
    var awayNote: String?
    var footer: String

    init(host: HostSettingsState?, shown: StreamSettings?, pending: Set<SettingsField>, problem: String?,
         hostName: String, hasSound: Bool, muted: Bool, waitedLong: Bool, remoteAccessOn: Bool = false) {
        self.hostName = hostName
        self.footer = "Applies to every device streaming from \(hostName). The stream restarts for a moment."
        guard let host, let shown else {
            phase = waitedLong ? .older : .loading
            return
        }
        phase = .ready
        self.pending = pending
        bitrate = shown.bitrate
        let pc = host.os == "windows"
        qualities = pc ? Self.pcQualities : QualityPreset.allCases.map { Quality(bitrate: $0.rawValue, title: $0.title) }
        qualityName = pc ? Self.pcQualities.first { $0.bitrate == shown.bitrate }?.title ?? QualityPreset.name(forBitrate: shown.bitrate)
                         : QualityPreset.name(forBitrate: shown.bitrate)
        // A bitrate set by hand on the host: shown, never offered (the phones' menu does the same).
        if !qualities.contains(where: { $0.bitrate == shown.bitrate }) {
            qualities.append(Quality(bitrate: shown.bitrate, title: QualityPreset.title(forBitrate: shown.bitrate)))
        }
        captureScale = shown.captureScale
        scales = pc ? Self.pcScales : Self.macScales
        maxFPS = shown.maxFPS
        rates = pc ? Self.pcRates : Self.macRates
        if host.softwareEncoder {
            callouts.append("\(hostName)’s hardware encoder is busy or not responding, so for now streams run at up to 60 fps at Standard.")
        }
        if let problem { callouts.append(problem) }
        awayLine = AwayCopy.headerLine(host.away)?.text
        linkCallout = AwayCopy.callout(link: host.link, away: host.away, mac: hostName)
        awayNote = AwayCopy.footnote(host.away, mac: hostName, remoteAccessOn: remoteAccessOn)
        prioritizeSpeed = Toggle(on: shown.prioritizeSpeed, enabled: true, pending: pending.contains(.prioritizeSpeed),
                                 note: "Lower latency when \(hostName) is busy, at a softer picture.")
        // Off and impossible on this host: disabled, the reason under it, or no row from a Mac. On, it can
        // always be turned off.
        let unavailable = !host.virtualDisplayAvailable && !shown.virtualDisplay
        virtualDisplay = unavailable && host.os != "windows" ? nil : Toggle(on: shown.virtualDisplay, enabled: !unavailable, pending: pending.contains(.virtualDisplay),
                                note: host.virtualDisplayNote ?? "The window you pick moves onto an invisible display on \(hostName) while it streams, so it keeps updating when covered.",
                                warning: host.virtualDisplayNote != nil)
        if let vdesk = shown.virtualDesktop {
            let state = host.virtualDesktopState
            let paired = host.takesVirtualDesktop
            let cannot = state?.available == false && !vdesk
            let size = state?.size.flatMap(VirtualDesktopState.parse).map { ($0.widthPt, $0.heightPt) }
            let note: String
            var warning = false
            if !paired { note = VirtualDesktopWords.unpaired(mac: hostName); warning = true }
            else if let n = state?.note { note = n; warning = true }
            else { note = VirtualDesktopWords.panelFootnote(on: vdesk, mac: hostName, size: size, hz: state?.hz) }
            virtualDesktop = Toggle(on: vdesk, enabled: paired && !cannot, pending: pending.contains(.virtualDesktop),
                                    note: note, warning: warning)
            if let apps = shown.virtualDesktopApps {
                virtualDesktopApps = Toggle(on: apps, enabled: paired && vdesk, pending: pending.contains(.virtualDesktopApps),
                                            note: VirtualDesktopWords.appsPanelFootnote(virtualDesktopOn: vdesk))
            }
        }
        if hasSound || shown.sendAudio != nil {
            let send = shown.sendAudio
            let note: String
            var warning = false
            switch send {
            case true?:
                if let audio = host.audioNote { note = audio; warning = true }
                else { note = "Every connected device hears what streams, and \(hostName) keeps playing it too." }
            case false?: note = "Turn this on to hear what streams on every connected device; \(hostName) keeps playing it too."
            case nil: note = "Update Palmstation on \(hostName) to hear its sound here."
            }
            sendAudio = Toggle(on: send ?? false, enabled: send != nil, pending: pending.contains(.sendAudio),
                               note: note, warning: warning)
        }
        self.muted = muted
        if !host.persistent { footer += " SillHost keeps these until it quits." }
    }

    /// The change one control sends: that field alone, as an absolute value.
    static func change(_ field: SettingsField, _ value: Any) -> HostSettingsChange? {
        switch (field, value) {
        case (.bitrate, let v as Int): HostSettingsChange(bitrate: v)
        case (.captureScale, let v as Double): HostSettingsChange(captureScale: v)
        case (.maxFPS, let v as Int): HostSettingsChange(maxFPS: v)
        case (.prioritizeSpeed, let v as Bool): HostSettingsChange(prioritizeSpeed: v)
        case (.virtualDisplay, let v as Bool): HostSettingsChange(virtualDisplay: v)
        case (.virtualDesktop, let v as Bool): HostSettingsChange(virtualDesktop: v)
        case (.virtualDesktopApps, let v as Bool): HostSettingsChange(virtualDesktopApps: v)
        case (.sendAudio, let v as Bool): HostSettingsChange(sendAudio: v)
        default: nil
        }
    }
}

/// The toolbar's Stream Settings button and its popover.
struct StreamSettingsButton: View {
    let model: ViewerSettings
    @Binding var shown: Bool
    var change: (HostSettingsChange) -> Void = { _ in }
    var setMuted: (Bool) -> Void = { _ in }

    var body: some View {
        Button { shown.toggle() } label: {
            Image(systemName: "slider.horizontal.3").frame(width: 28, height: 28).contentShape(Rectangle())
        }
        .help("Stream Settings")
        .accessibilityLabel("Stream settings")
        .popover(isPresented: $shown, arrowEdge: .bottom) {
            StreamSettingsPanel(model: model, change: change, setMuted: setMuted)
        }
    }
}

struct StreamSettingsPanel: View {
    let model: ViewerSettings
    var change: (HostSettingsChange) -> Void = { _ in }
    var setMuted: (Bool) -> Void = { _ in }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline) {
                Text("Stream Settings").font(.system(size: 13, weight: .semibold))
                Spacer()
                Text(model.hostName).font(.system(size: 12)).foregroundStyle(ViewerStyle.muted).lineLimit(1)
            }
            .padding(.bottom, model.awayLine == nil ? 10 : 4)
            if model.phase == .ready, let away = model.awayLine {
                Label(away, systemImage: "globe").font(.system(size: 12)).foregroundStyle(ViewerStyle.muted)
                    .fixedSize(horizontal: false, vertical: true).padding(.bottom, 10)
            }
            switch model.phase {
            case .loading:
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text("Loading settings…").foregroundStyle(ViewerStyle.muted)
                }.frame(maxWidth: .infinity, minHeight: 60)
            case .older:
                Label("Update Palmstation on \(model.hostName) to change these from here.", systemImage: "arrow.down.circle")
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, minHeight: 60, alignment: .leading)
            case .ready:
                ready
            }
        }
        .font(.system(size: 13))
        .foregroundStyle(ViewerStyle.text)
        .padding(16)
        .frame(width: 360)
        .background(Color(nsColor: ViewerStyle.windowBackground))
        .environment(\.colorScheme, .dark)
        .tint(ViewerStyle.accent)
    }

    @ViewBuilder private var ready: some View {
        ForEach(model.callouts, id: \.self) { text in
            HStack(alignment: .top, spacing: 7) {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                Text(text).fixedSize(horizontal: false, vertical: true)
            }
            .font(.system(size: 12)).padding(10).frame(maxWidth: .infinity, alignment: .leading)
            .background(Color.orange.opacity(0.12), in: RoundedRectangle(cornerRadius: 8))
            .padding(.bottom, 10)
        }
        if let link = model.linkCallout {
            VStack(alignment: .leading, spacing: 8) {
                HStack(alignment: .top, spacing: 7) {
                    Image(systemName: "wifi.exclamationmark").foregroundStyle(.orange).accessibilityHidden(true)
                    Text(link.text).fixedSize(horizontal: false, vertical: true)
                }
                if let button = link.button {
                    Button(button.title) { change(button.change) }
                        .controlSize(.small).accessibilityLabel(button.spoken)
                }
            }
            .font(.system(size: 12)).padding(10).frame(maxWidth: .infinity, alignment: .leading)
            .background(Color.orange.opacity(0.12), in: RoundedRectangle(cornerRadius: 8))
            .padding(.bottom, 10)
        }
        Group {
            card {
                row("Quality", pending: model.pending.contains(.bitrate)) {
                    Picker("Quality", selection: binding(model.bitrate, .bitrate)) {
                        ForEach(model.qualities) { Text($0.title).tag($0.bitrate) }
                    }
                    .labelsHidden().pickerStyle(.menu).fixedSize()
                }
                divider
                row("Resolution", pending: model.pending.contains(.captureScale)) {
                    Picker("Resolution", selection: binding(model.captureScale, .captureScale)) {
                        ForEach(model.scales) { Text($0.title).tag($0.value) }
                    }
                    .labelsHidden().pickerStyle(.segmented).fixedSize()
                }
                divider
                row("Frame Rate", pending: model.pending.contains(.maxFPS)) {
                    // A host-held value such as 90 selects no segment, as on the host.
                    Picker("Frame Rate", selection: binding(model.maxFPS, .maxFPS)) {
                        ForEach(model.rates, id: \.self) { Text("\($0) fps").tag($0) }
                    }
                    .labelsHidden().pickerStyle(.segmented).fixedSize()
                }
            }
            card { toggleRow("Prioritize Encoding Speed", model.prioritizeSpeed, .prioritizeSpeed) }
            note(model.prioritizeSpeed)
            if model.virtualDisplay != nil || model.virtualDesktop != nil {
                card {
                    if let vd = model.virtualDisplay { toggleRow("Virtual Display", vd, .virtualDisplay) }
                    if let vdesk = model.virtualDesktop {
                        if model.virtualDisplay != nil { divider }
                        toggleRow(VirtualDesktopWords.name, vdesk, .virtualDesktop)
                        if let apps = model.virtualDesktopApps {
                            divider
                            toggleRow(VirtualDesktopWords.appsRow, apps, .virtualDesktopApps)
                        }
                    }
                }
            }
            if let vd = model.virtualDisplay { note(vd) }
            if let vdesk = model.virtualDesktop { note(vdesk, top: model.virtualDisplay == nil ? 6 : 2) }
            Text(model.footer).font(.system(size: 11)).foregroundStyle(ViewerStyle.muted)
                .fixedSize(horizontal: false, vertical: true).padding(.top, 8)
            if let away = model.awayNote {
                Text(away).font(.system(size: 11)).foregroundStyle(ViewerStyle.muted)
                    .fixedSize(horizontal: false, vertical: true).padding(.top, 4)
            }
            if let send = model.sendAudio {
                card {
                    toggleRow("Send Audio", send, .sendAudio, beta: true)
                    divider
                    HStack {
                        Text("Mute")
                        Spacer()
                        SwiftUI.Toggle("Mute", isOn: Binding(get: { model.muted }, set: { setMuted($0) }))
                            .labelsHidden().toggleStyle(.switch).controlSize(.small)
                            .disabled(!send.on)
                    }
                    .foregroundStyle(send.on ? ViewerStyle.text : ViewerStyle.muted)
                    .frame(minHeight: 34)
                    .accessibilityElement(children: .combine)
                    .accessibilityLabel("Mute sound from \(model.hostName)")
                }
                .padding(.top, 14)
                note(send)
            }
        }
    }

    private func card<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        VStack(spacing: 0) { content() }
            .padding(.horizontal, 12)
            .background(ViewerStyle.card, in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(ViewerStyle.stroke))
            .padding(.top, 6)
    }
    private var divider: some View { Rectangle().fill(ViewerStyle.stroke).frame(height: 1) }

    private func row<Control: View>(_ title: String, pending: Bool, @ViewBuilder control: () -> Control) -> some View {
        HStack(spacing: 8) {
            Text(title)
            if pending { ProgressView().controlSize(.mini).accessibilityLabel("Waiting for \(model.hostName)") }
            Spacer(minLength: 12)
            control()
        }
        .frame(minHeight: 38)
    }

    private func toggleRow(_ title: String, _ t: ViewerSettings.Toggle, _ field: SettingsField, beta: Bool = false) -> some View {
        HStack(spacing: 8) {
            Text(title).foregroundStyle(t.enabled ? ViewerStyle.text : ViewerStyle.muted)
            if beta {
                Text("BETA").font(.system(size: 9, weight: .bold)).foregroundStyle(ViewerStyle.accent)
                    .padding(.horizontal, 5).padding(.vertical, 1)
                    .overlay(Capsule().strokeBorder(ViewerStyle.accent.opacity(0.6)))
            }
            if t.pending { ProgressView().controlSize(.mini) }
            Spacer(minLength: 12)
            SwiftUI.Toggle(title, isOn: binding(t.on, field)).labelsHidden().toggleStyle(.switch).controlSize(.small)
                .disabled(!t.enabled)
        }
        .frame(minHeight: 34)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(beta ? "\(title), beta" : title)
        .accessibilityHint(t.enabled ? "" : (t.note ?? ""))
    }

    @ViewBuilder private func note(_ t: ViewerSettings.Toggle, top: CGFloat = 5) -> some View {
        if let text = t.note {
            Text(text).font(.system(size: 11)).foregroundStyle(t.warning ? Color.orange : ViewerStyle.muted)
                .fixedSize(horizontal: false, vertical: true).padding(.top, top).padding(.horizontal, 4)
        }
    }

    /// Shows the value the popover displays; moving the control sends that one field. Nothing else sends.
    private func binding<V>(_ value: V, _ field: SettingsField) -> Binding<V> {
        Binding(get: { value }, set: { if let c = ViewerSettings.change(field, $0) { change(c) } })
    }
}
