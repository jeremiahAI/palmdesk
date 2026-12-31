import AppKit
import SwiftUI
import SillHostCore
import StreamProtocol
import SillViewerKit

/// Settings › Privacy & Security, live (the old Settings › Devices, with the internet switch from the old Remote
/// Access; the paired devices moved to the main window's Devices): Require pairing, which the model keeps in the identity store beside
/// the trust list (never in UserDefaults), the pairing window's switch for screen sharing (in
/// UserDefaults, HostSettings), Darken this Mac's screen with its rows and Accessibility's
/// warning (the model's permissions), Lock this Mac when the last device leaves with its warning from
/// the host's status, and the paired devices from the host's status (pushed, so nothing polls), with
/// the model's actions. Opening the pane looks again at whether this Mac has a display to type its
/// password at (the lock's warning).
struct LivePrivacyPane: View {
    let model: AppModel
    @Bindable var settings: HostSettings

    var body: some View {
        PrivacyPane(status: model.coordinator?.status.snapshot.remote ?? RemoteStatus(),
                    requirePairing: Binding(get: { settings.config.requirePairing }, set: { model.setRequirePairing($0) }),
                    showPairingWindowToScreenSharing: $settings.showPairingWindowToScreenSharing,
                    internetAccess: $settings.config.internetAccess,
                    remoteAccess: settings.config.remoteAccess,
                    port: settings.config.remotePort,
                    addressName: settings.remoteAddressName,
                    offConsoleView: $settings.config.offConsoleView,
                    lockAfterSession: $settings.config.lockAfterSession,
                    lockSleepsDisplay: $settings.config.lockSleepsDisplay,
                    lockOnlyAfterAway: $settings.config.lockOnlyAfterAway,
                    lockWait: $settings.config.lockWait,
                    darkenScreen: $settings.darkenScreenOn,
                    darkenOnlyAway: $settings.darkenOnlyAway,
                    darkenKeysLock: $settings.config.darkenKeysLock,
                    darkenHidesPointer: $settings.config.darkenHidesPointer,
                    darkenWait: $settings.config.darkenWait,
                    darkenCoversDrops: $settings.config.darkenCoversDrops,
                    darkenVoiceOverLocks: $settings.config.darkenVoiceOverLocks,
                    lockNotAfterUnlockHere: $settings.config.lockNotAfterUnlockHere,
                    // Turned on, it asks for System Audio Recording (Noah, 2026-11-29).
                    darkenSilencesSpeakers: Binding(get: { settings.config.darkenSilencesSpeakers },
                                                    set: { on in
                                                        settings.config.darkenSilencesSpeakers = on
                                                        if on { model.permissions.requestSystemAudio() }
                                                    }),
                    systemAudio: model.permissions.systemAudio,
                    requirePairingProblem: model.requirePairingProblem,
                    privacyLock: model.coordinator?.status.snapshot.privacyLock ?? PrivacyLockStatus(),
                    accessibility: model.permissions.accessibility,
                    actions: PrivacyPane.Actions(setAddressName: { settings.remoteAddressName = $0 }))
            .onAppear { model.coordinator?.lookAtDisplaysForLock() }
    }
}

/// The Privacy & Security pane (docs/home-pairing-plan.md §6.1): Require pairing; Allow connections from the
/// internet (docs/remote-access-plan.md §6.1, shown while Remote Access is on); Show the pairing window to
/// screen sharing (issue #108, PairingWindowSharing); Show this account while another user is on the
/// screen (docs/off-console-plan.md); Darken this Mac's screen (docs/privacy-mode-plan.md, part 2);
/// and Lock this Mac when the last device leaves (part 1). One caption per control, the rest behind ⓘ; the two
/// switches that let others in (the internet, the pairing window to screen sharing) say what they do and ask
/// first. Values in, actions out, so the previews can draw every state. Errors show inline, never in alerts.
struct PrivacyPane: View {
    struct Actions {
        var setAddressName: (String) -> Void = { _ in }
    }

    let status: RemoteStatus
    @Binding var requirePairing: Bool
    /// Screen Sharing and other remote desktop apps show the pairing window (off by default).
    @Binding var showPairingWindowToScreenSharing: Bool
    /// Allow connections from the internet (HostConfig.internetAccess), only while Remote Access is on.
    @Binding var internetAccess: Bool
    var remoteAccess = false
    var port = 0
    var addressName = ""
    /// Show this account while another user is on the screen (HostConfig.offConsoleView; docs/off-console-plan.md).
    @Binding var offConsoleView: Bool
    /// Lock this Mac when the last device leaves (HostConfig.lockAfterSession; docs/privacy-mode-plan.md, part 1), and
    /// the two switches shown under it while it is on: Turn off its display too (HostConfig.lockSleepsDisplay) and
    /// Only after a device away from home (HostConfig.lockOnlyAfterAway), and Wait before locking (HostConfig.lockWait, 5
    /// or 30 seconds; Noah, 2026-12-08).
    @Binding var lockAfterSession: Bool
    @Binding var lockSleepsDisplay: Bool
    @Binding var lockOnlyAfterAway: Bool
    @Binding var lockWait: HostConfig.LockWait
    /// Darken this Mac's screen (HostConfig.darkenScreen; docs/privacy-mode-plan.md, part 2), and the rows shown under it
    /// while it is on: Only while a device is away from home (HostSettings.darkenOnlyAway, which the scope is made from:
    /// DarkenPolicy.scope), A key or click on this Mac locks it (HostConfig.darkenKeysLock), Hide the pointer too
    /// (HostConfig.darkenHidesPointer) and Stay dark after the last device leaves (HostConfig.darkenWait, 5 or 30 seconds).
    @Binding var darkenScreen: Bool
    @Binding var darkenOnlyAway: Bool
    @Binding var darkenKeysLock: Bool
    @Binding var darkenHidesPointer: Bool
    @Binding var darkenWait: HostConfig.DarkenWait
    /// Run 9 of PR #400: Stay dark 30 seconds if a connection drops (HostConfig.darkenCoversDrops, shown while the wait is
    /// 5 seconds), Starting VoiceOver on this Mac locks it (HostConfig.darkenVoiceOverLocks), and under the lock, while
    /// darkening is on, Not if you unlocked it here meanwhile (HostConfig.lockNotAfterUnlockHere).
    @Binding var darkenCoversDrops: Bool
    @Binding var darkenVoiceOverLocks: Bool
    @Binding var lockNotAfterUnlockHere: Bool
    /// Run 9 (known defect 2): Silence this Mac's speakers too (HostConfig.darkenSilencesSpeakers), shown on macOS 14.2 and
    /// later, with its warning while System Audio Recording is not allowed (PermissionsModel.systemAudio).
    @Binding var darkenSilencesSpeakers: Bool
    var systemAudio: DarkenPolicy.Speakers.Access = .unavailable
    /// The last Require pairing change the identity store did not keep.
    var requirePairingProblem: AppModel.RequirePairingProblem?
    /// The lock's state as the host runs it: its warning (no display to type the password at, or the last lock
    /// that failed).
    var privacyLock = PrivacyLockStatus()
    /// Sill has Accessibility (PermissionsModel): without it a key on the dark Mac goes unnoticed, so the darkening's
    /// section says so while keys lock.
    var accessibility = true
    let actions: Actions

    @State private var confirmingScreenSharing = false

    /// Why devices can't connect at all: the identity (the key, the trust list) could not be used,
    /// so the home door has no listener. Nil when it works.
    private var unavailable: String? {
        if let problem = status.identityProblem { return problem }
        if case .unavailable(let why) = status.homeDoor { return why }
        return nil
    }

    var body: some View {
        Form {
            Section {
                LabeledContent {
                    Toggle("Require pairing", isOn: $requirePairing)
                        .labelsHidden()
                        .toggleStyle(.switch)
                        .disabled(unavailable != nil)
                } label: {
                    HStack(spacing: 4) {
                        Text("Require pairing")
                        InfoButton("Each device pairs once: an iPhone or iPad over the USB cable by itself, or any device on Wi\u{2011}Fi with a code this Mac shows when the device asks. Everything devices send and receive is encrypted.")
                    }
                    Text("Only devices you pair can connect.")
                }
                if let problem = unavailable {
                    Warning("Devices can’t connect: Palmstation couldn’t use its key in your keychain (\(withoutFullStop(problem))). Quit Palmstation and open it again, and choose Always Allow if the keychain asks.")
                } else if let p = requirePairingProblem {
                    let reason = withoutFullStop(p.reason)
                    Warning(p.wanted
                            ? "Pairing is required until Palmstation quits: Palmstation couldn’t update the keychain (\(reason)). Try again."
                            : "Pairing is still required: Palmstation couldn’t update the keychain (\(reason)). Try again.")
                }
            } header: {
                Text("Who can connect")
            } footer: {
                if !requirePairing {
                    Label("Any device on your network (or nearby, with Direct Wireless Connection on) and any app on this Mac can see and control it without pairing. Connections are still encrypted.",
                          systemImage: "exclamationmark.triangle.fill")
                        .font(.footnote)
                        .foregroundStyle(.orange)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if remoteAccess {
                InternetSection(status: status, internetAccess: $internetAccess, port: port, addressName: addressName,
                                setAddressName: actions.setAddressName)
            }
            Section {
                LabeledContent {
                    Toggle("Show the pairing window to screen sharing", isOn: Binding(
                        get: { showPairingWindowToScreenSharing },
                        set: { if $0 { confirmingScreenSharing = true } else { showPairingWindowToScreenSharing = false } }))
                        .labelsHidden()
                        .toggleStyle(.switch)
                } label: {
                    HStack(spacing: 4) {
                        Text("Show the pairing window to screen sharing")
                        InfoButton("Turn this on to pair while you use this Mac through Screen Sharing or another remote desktop app, as you would a Mac without a display. Devices streaming this Mac never show the window.")
                    }
                    Text("Anyone who can see this Mac’s screen remotely can read the code.")
                }
                .confirmationDialog("Show the pairing window to screen sharing?", isPresented: $confirmingScreenSharing) {
                    Button("Show") { showPairingWindowToScreenSharing = true }
                    Button("Cancel", role: .cancel) {}
                } message: {
                    Text("While it’s on, anyone who can see this Mac’s screen through Screen Sharing or another remote desktop app can read the pairing code.")
                }
            }
            // The off-console view (docs/off-console-plan.md, issue #316): at once, no restart; the Mac's alone.
            Section {
                LabeledContent {
                    Toggle("Show this account while another user is on the screen", isOn: $offConsoleView)
                        .labelsHidden()
                        .toggleStyle(.switch)
                } label: {
                    HStack(spacing: 4) {
                        Text("Show this account while another user is on the screen")
                        InfoButton("For a Mac you reach only through Palmstation. While another user, or the login window, is on this Mac’s screen, devices see this account’s own desktop and windows instead of nothing: not what the screen shows, and nothing they tap or type reaches this account until it’s back on the screen.")
                    }
                }
            } header: {
                Text("This Mac’s screen")
            }
            // Darken this Mac's screen (docs/privacy-mode-plan.md, part 2; #133, #323): at once, no restart; the Mac's
            // alone. While it is on, its two switches (the plan's open decisions 2 and 3) and Accessibility's warning, the
            // pointer's switch (open decision 14) and the wait after the last device leaves (Noah, 2026-11-24).
            Section {
                LabeledContent {
                    Toggle(DarkenPolicy.Words.toggle, isOn: $darkenScreen)
                        .labelsHidden()
                        .toggleStyle(.switch)
                } label: {
                    HStack(spacing: 4) {
                        Text(DarkenPolicy.Words.toggle)
                        InfoButton(darkenScreen ? DarkenPolicy.Words.footnoteOn(onlyAway: darkenOnlyAway, keysLock: darkenKeysLock,
                                                                                wait: darkenWait.seconds, lock: lockAfterSession,
                                                                                drops: darkenCoversDrops)
                                                : DarkenPolicy.Words.footnoteOff)
                    }
                }
                if darkenScreen {
                    Toggle(DarkenPolicy.Words.awayToggle, isOn: $darkenOnlyAway)
                    Toggle(DarkenPolicy.Words.keysToggle, isOn: $darkenKeysLock)
                    if darkenKeysLock, !accessibility {
                        Warning(DarkenPolicy.Words.accessibilityWarning)
                    }
                    Toggle(DarkenPolicy.Words.voiceOverToggle, isOn: $darkenVoiceOverLocks)
                    if DarkenPolicy.Speakers.offered(systemAudio) {
                        Toggle(DarkenPolicy.Speakers.toggle, isOn: $darkenSilencesSpeakers)
                        if darkenSilencesSpeakers, let warning = DarkenPolicy.Speakers.warning(systemAudio) {
                            Warning(warning)
                        }
                    }
                    Toggle(DarkenPolicy.Words.pointerToggle, isOn: $darkenHidesPointer)
                    Picker(DarkenPolicy.Words.waitPicker, selection: $darkenWait) {
                        ForEach(HostConfig.DarkenWait.allCases, id: \.self) { wait in
                            Text(DarkenPolicy.Words.waitChoice(wait)).tag(wait)
                        }
                    }
                    if darkenWait == .short {
                        Toggle(DarkenPolicy.Words.dropsToggle, isOn: $darkenCoversDrops)
                    }
                }
            }
            // Lock this Mac when the last device leaves (docs/privacy-mode-plan.md, part 1; #283, #275): at once, no
            // restart; the Mac's alone. While it is on, its two switches (#275's display; the plan's open decision 5's
            // scope) and its warning, from the host's status.
            Section {
                LabeledContent {
                    Toggle(PrivacyPolicy.Words.toggle, isOn: $lockAfterSession)
                        .labelsHidden()
                        .toggleStyle(.switch)
                } label: {
                    HStack(spacing: 4) {
                        Text(PrivacyPolicy.Words.toggle)
                        InfoButton(lockAfterSession ? PrivacyPolicy.Words.footnoteOn(lockWait.seconds, drop: PrivacyPolicy.grace, sleeps: lockSleepsDisplay,
                                                                                     onlyAway: lockOnlyAfterAway,
                                                                                     unlockHere: darkenScreen && lockNotAfterUnlockHere)
                                                    : PrivacyPolicy.Words.footnoteOff)
                    }
                }
                if lockAfterSession {
                    Toggle(PrivacyPolicy.Words.sleepToggle, isOn: $lockSleepsDisplay)
                    Toggle(PrivacyPolicy.Words.awayToggle, isOn: $lockOnlyAfterAway)
                    // Run 9: only with darkening on, which tells the lock each unlock.
                    if darkenScreen {
                        Toggle(PrivacyPolicy.Words.unlockHereToggle, isOn: $lockNotAfterUnlockHere)
                    }
                    // Noah, 2026-12-08: "Make it a choice of 5 or 30 like darkening has" (its footnote says a drop's 30).
                    Picker(PrivacyPolicy.Words.waitPicker, selection: $lockWait) {
                        ForEach(HostConfig.LockWait.allCases, id: \.self) { wait in
                            Text(PrivacyPolicy.Words.seconds(wait.seconds)).tag(wait)
                        }
                    }
                    if let warning = privacyLock.warning {
                        Warning(warning)
                    }
                }
            }
        }
    }
}

/// The paired devices, live, under the main window's Devices: the host's status (pushed, so nothing polls) and the
/// model's actions.
struct LivePairedDevices: View {
    let model: AppModel

    var body: some View {
        let snapshot = model.coordinator?.status.snapshot
        PairedDevicesSection(status: snapshot?.remote ?? RemoteStatus(),
                             connected: snapshot?.devices ?? [], stream: snapshot?.stream,
                             actions: PairedDevicesSection.Actions(pair: { model.pairDevice() },
                                                                   remove: { model.removeDevice($0) },
                                                                   rename: { model.renameDevice($0, to: $1) },
                                                                   disconnect: { model.disconnectDevice($0) }))
    }
}

/// A paired device's session now, as its row shows it: what it watches (this Mac streams one source to every
/// device), whether it records, and its numbers in the status card's words. Pure.
struct PairedDeviceLive: Equatable {
    /// "Watching Safari — Apple Developer", "Recording Whole Desktop", "Connected · nothing chosen yet".
    var watching: String
    var recording: Bool
    /// "118 fps · RTT 7 ms · Wi‑Fi"; while its link does not keep up, the card's words for it ("Nothing is getting
    /// through · through Tailscale"). Nil before its first report and route.
    var stats: String?
    /// Its link does not keep up: the stats line shows in orange.
    var struggling: Bool

    /// The first session of `device` among `connected` (matched by key fingerprint), nil when it has none.
    static func of(_ device: PairedDeviceSummary, connected: [HostStatusSnapshot.Device],
                   stream: HostStatusSnapshot.Stream?) -> PairedDeviceLive? {
        guard let d = connected.first(where: { $0.fingerprint == device.id }) else { return nil }
        let watching: String
        if let stream { watching = (d.recording ? "Recording " : "Watching ") + stream.title }
        else { watching = "Connected · nothing chosen yet" }
        var parts: [String] = []
        if let link = d.link {
            parts.append(StatusText.linkWords(link, fps: d.fps, rttMs: d.rttMs))
        } else {
            if let fps = d.fps { parts.append(fps < 0 ? "– fps" : "\(fps) fps") }
            if let rtt = d.rttMs { parts.append("RTT \(StatusText.ms(rtt))") }
        }
        if let route = StatusText.routeWord(d) { parts.append(route) }
        return PairedDeviceLive(watching: watching, recording: d.recording && stream != nil,
                                stats: parts.isEmpty ? nil : parts.joined(separator: " · "), struggling: d.link != nil)
    }
}

/// The devices paired with this Mac at home and from afar (one trust list), connected ones first with what they
/// watch and a Disconnect, then the rest by when they last connected, each with Rename…, Disconnect and Remove in its
/// ⋯ menu and its context menu, and Pair iPhone or iPad…, under the main window's Devices. Values in, actions out.
/// Errors show inline, never in alerts.
struct PairedDevicesSection: View {
    struct Actions {
        var pair: () -> Void = {}
        /// Nil when the device was removed; otherwise why it is still paired.
        var remove: (String) -> String? = { _ in nil }
        var rename: (String, String) -> Void = { _, _ in }
        /// Ends the device's sessions; it stays paired.
        var disconnect: (String) -> Void = { _ in }
    }

    let status: RemoteStatus
    var connected: [HostStatusSnapshot.Device] = []
    var stream: HostStatusSnapshot.Stream?
    let actions: Actions
    /// "Last connected 2 minutes ago" counts from here (fixed in the previews).
    var now: Date?

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// What the last action did, under the list: "iPad was disconnected…", "iPad can no longer connect…".
    @State private var note: String?
    /// The device the note says was disconnected: the note goes once it is connected again.
    @State private var disconnectedID: String?
    /// A Remove the keychain did not keep: the device's name and why.
    @State private var removeProblem: (name: String, reason: String)?

    private var unavailable: String? {
        if let problem = status.identityProblem { return problem }
        if case .unavailable(let why) = status.homeDoor { return why }
        return nil
    }

    /// Connected first (by name), then by when each last connected, never-connected last (by when it paired).
    private var rows: [(device: PairedDeviceSummary, live: PairedDeviceLive?)] {
        let all = status.paired.map { ($0, PairedDeviceLive.of($0, connected: connected, stream: stream)) }
        return all.sorted { a, b in
            if (a.1 != nil) != (b.1 != nil) { return a.1 != nil }
            if a.1 != nil { return a.0.name.localizedStandardCompare(b.0.name) == .orderedAscending }
            switch (a.0.lastSeen, b.0.lastSeen) {
            case let (x?, y?): return x > y
            case (.some, nil): return true
            case (nil, .some): return false
            case (nil, nil): return a.0.pairedAt > b.0.pairedAt
            }
        }.map { (device: $0.0, live: $0.1) }
    }

    private var connectedCount: Int { rows.filter { $0.live != nil }.count }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 4) {
                Text("Paired with this Mac").font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
                if connectedCount > 0 {
                    Text("· \(connectedCount) connected")
                        .font(.subheadline).foregroundStyle(.secondary).monospacedDigit()
                        .transition(.opacity)
                }
                InfoButton("A paired device can see and control this Mac on your network, nearby, and from afar while Remote Access is on. Disconnect ends its session; Remove takes its access away.")
                Spacer()
                Button("Pair a Device…") { actions.pair() }
                    .disabled(unavailable != nil)
            }
            if unavailable != nil {
                // The trust list lives with the key: unread, not empty.
                Text("Your paired devices show here once Palmstation can use its key again.").foregroundStyle(.secondary)
            } else if status.paired.isEmpty {
                HStack(spacing: 12) {
                    Image(systemName: "iphone.gen3.radiowaves.left.and.right")
                        .font(.system(size: 22))
                        .foregroundStyle(Color.pink.opacity(0.7))
                    Text("No devices paired yet.").foregroundStyle(.secondary)
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 14).frame(height: 56)
                .background {
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .strokeBorder(style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
                        .foregroundStyle(.separator)
                }
            } else {
                VStack(spacing: 0) {
                    ForEach(Array(rows.enumerated()), id: \.element.device.id) { index, row in
                        if index > 0 { Divider().padding(.leading, 50) }
                        PairedDeviceRow(device: row.device, live: row.live, now: now,
                                        remove: { remove(row.device) },
                                        rename: { actions.rename(row.device.id, $0) },
                                        disconnect: {
                                            actions.disconnect(row.device.id)
                                            withAnimation(.easeOut(duration: 0.18)) {
                                                note = "\(row.device.name) was disconnected. It stays paired and can connect again from the device."
                                                disconnectedID = row.device.id
                                                removeProblem = nil
                                            }
                                        })
                            .padding(.horizontal, 12).padding(.vertical, 8)
                            .transition(.opacity)
                    }
                }
                .background(.background.secondary, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                .overlay { RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(.separator, lineWidth: 0.5) }
            }
            if let removeProblem {
                Warning("\(removeProblem.name) is still paired: Palmstation couldn’t update the keychain (\(withoutFullStop(removeProblem.reason))). Try again.")
                    .transition(.opacity)
            } else if let note, !rows.contains(where: { $0.device.id == disconnectedID && $0.live != nil }) {
                Text(note).font(.callout).foregroundStyle(.secondary).transition(.opacity)
            }
        }
        // A device connecting or leaving moves its row (Reduce Motion: a cross-fade in place).
        .animation(reduceMotion ? .easeInOut(duration: 0.15) : .easeInOut(duration: 0.22),
                   value: rows.map { "\($0.device.id)\($0.live == nil ? "" : "+")" })
    }

    /// Said only once the keychain kept it: otherwise the device would be trusted again at the next launch.
    private func remove(_ device: PairedDeviceSummary) {
        let reason = actions.remove(device.id)
        withAnimation(.easeOut(duration: 0.2)) {
            disconnectedID = nil
            if let reason {
                note = nil
                removeProblem = (device.name, reason)
            } else {
                note = "\(device.name) can no longer connect. To use it again, pair it again."
                removeProblem = nil
            }
        }
    }
}

/// One paired device: its kind's tile (a green dot while connected), its name (Rename… in its ⋯ menu, a double-click,
/// or the pencil on hover: Return saves, Esc cancels), what it watches now or when it last connected, and while it
/// is connected its numbers and Disconnect. Remove is in the ⋯ menu and the context menu, with no confirmation since
/// it only takes access away; its pairing date and method are the row's tooltip.
struct PairedDeviceRow: View {
    let device: PairedDeviceSummary
    var live: PairedDeviceLive?
    let now: Date?
    let remove: () -> Void
    let rename: (String) -> Void
    var disconnect: () -> Void = {}

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var editing = false
    @State private var hovering = false
    @State private var text = ""
    @FocusState private var focused: Bool

    /// Its icon and colour from its model ("iPad14,1", "iPhone16,2") or name: a Windows PC or an Android
    /// device pairs too, and must not show as an iPhone. Tints match the Devices tiles.
    private var kind: (symbol: String, tint: Color) {
        let model = device.model?.lowercased() ?? "", name = device.name.lowercased()
        if model.hasPrefix("ipad") || name.contains("ipad") { return ("ipad", .pink) }
        if model.hasPrefix("iphone") || name.contains("iphone") { return ("iphone", .pink) }
        if model.contains("windows") || name.contains("windows") { return ("pc", .teal) }
        return ("candybarphone", .gray)
    }

    var body: some View {
        HStack(spacing: 12) {
            tile
            VStack(alignment: .leading, spacing: 2) {
                nameLine
                subtitle
                if let stats = live?.stats {
                    Text(stats)
                        .font(.caption).monospacedDigit()
                        .foregroundStyle(live?.struggling == true ? AnyShapeStyle(.orange) : AnyShapeStyle(.tertiary))
                        .lineLimit(1).truncationMode(.tail)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if live != nil {
                // Text when it fits, the symbol alone in a narrow window.
                ViewThatFits(in: .horizontal) {
                    Button("Disconnect", action: disconnect)
                    Button(action: disconnect) { Image(systemName: "xmark.circle") }
                        .accessibilityLabel("Disconnect")
                }
                .help("Stop streaming to \(device.name). It stays paired.")
                .transition(.opacity)
            }
            Menu {
                menuItems
            } label: {
                Image(systemName: "ellipsis.circle")
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .fixedSize()
            .help("More")
            .accessibilityLabel("More")
        }
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .help(Self.pairedLine(device, now: now ?? Date()))
        .contextMenu { menuItems }
        .accessibilityElement(children: .combine)
        .accessibilityAction(named: "Rename") { startEditing() }
        .accessibilityAction(named: "Remove", remove)
        .modifier(DisconnectAction(on: live != nil, disconnect: disconnect))
    }

    private var tile: some View {
        TintedSymbol(kind.symbol, tint: kind.tint, size: 26)
            .overlay(alignment: .bottomTrailing) {
                if live != nil {
                    Circle().fill(Color.green)
                        .frame(width: 9, height: 9)
                        .background(Circle().strokeBorder(.background.secondary, lineWidth: 2).frame(width: 13, height: 13))
                        .offset(x: 3, y: 3)
                        .transition(reduceMotion ? .opacity : .opacity.combined(with: .scale(scale: 0.6)))
                        .accessibilityLabel("Connected")
                }
            }
            .animation(.easeOut(duration: reduceMotion ? 0.15 : 0.2), value: live != nil)
    }

    @ViewBuilder private var nameLine: some View {
        if editing {
            TextField("Name", text: $text)
                .textFieldStyle(.roundedBorder)
                .focused($focused)
                .onSubmit { save() }
                .onExitCommand { editing = false }
                .onChange(of: focused) { _, now in if !now && editing { save() } }
        } else {
            HStack(spacing: 5) {
                Text(device.name)
                    .fontWeight(live != nil ? .medium : .regular)
                    .lineLimit(1)
                    .onTapGesture(count: 2) { startEditing() }
                Button(action: startEditing) {
                    Image(systemName: "pencil").font(.system(size: 11)).foregroundStyle(.tertiary)
                }
                .buttonStyle(.plain)
                .opacity(hovering ? 1 : 0)
                .help("Rename")
                .accessibilityHidden(true)
            }
        }
    }

    private var subtitle: some View {
        HStack(spacing: 4) {
            if live?.recording == true {
                Image(systemName: "record.circle.fill").foregroundStyle(.red).font(.caption)
            }
            Text(live?.watching ?? Self.detail(device, now: now ?? Date()))
                .lineLimit(1).truncationMode(.middle)
                .contentTransition(.opacity)
        }
        .font(.callout)
        .foregroundStyle(.secondary)
        .animation(.easeInOut(duration: 0.18), value: live?.watching)
    }

    @ViewBuilder private var menuItems: some View {
        Button("Rename…", action: startEditing)
        if live != nil { Button("Disconnect", action: disconnect) }
        Divider()
        Button("Remove", role: .destructive, action: remove)
    }

    private func startEditing() {
        text = device.name
        editing = true
        focused = true
    }

    private func save() {
        editing = false
        if text != device.name { rename(text) }
    }

    /// Not connected now: "Last connected 2 minutes ago over Wi‑Fi"; never connected: "Paired Sep 24 with a code ·
    /// never connected".
    static func detail(_ device: PairedDeviceSummary, now: Date) -> String {
        guard let seen = device.lastSeen else { return "\(pairedLine(device, now: now)) · never connected" }
        let formatter = RelativeDateTimeFormatter()
        formatter.unitsStyle = .full
        formatter.dateTimeStyle = .named
        let when = now.timeIntervalSince(seen) < 60 ? "just now" : formatter.localizedString(for: seen, relativeTo: now)
        var out = "Last connected \(when)"
        if let route = device.lastRoute { out += " \(route)" }
        return out
    }

    /// "Paired Sep 25 over the USB cable", "Paired Sep 24 with the QR code".
    static func pairedLine(_ device: PairedDeviceSummary, now: Date) -> String {
        var out = "Paired \(day(device.pairedAt, now: now))"
        if let method = device.displayMethod { out += " \(method)" }
        return out
    }

    static func day(_ date: Date, now: Date) -> String {
        let sameYear = Calendar.current.component(.year, from: date) == Calendar.current.component(.year, from: now)
        return sameYear ? date.formatted(.dateTime.month(.abbreviated).day()) : date.formatted(.dateTime.month(.abbreviated).day().year())
    }
}

/// VoiceOver's Disconnect, only while the device is connected.
private struct DisconnectAction: ViewModifier {
    let on: Bool
    let disconnect: () -> Void
    func body(content: Content) -> some View {
        if on { content.accessibilityAction(named: "Disconnect", disconnect) } else { content }
    }
}
