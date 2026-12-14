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
                        InfoButton("Each iPhone or iPad pairs once: over the USB cable by itself, or on Wi\u{2011}Fi with a code this Mac shows when the device asks. Everything devices send and receive is encrypted.")
                    }
                    Text("Only devices you pair can connect.")
                }
                if let problem = unavailable {
                    Warning("Devices can’t connect: Sill couldn’t use its key in your keychain (\(withoutFullStop(problem))). Quit Sill and open it again, and choose Always Allow if the keychain asks.")
                } else if let p = requirePairingProblem {
                    let reason = withoutFullStop(p.reason)
                    Warning(p.wanted
                            ? "Pairing is required until Sill quits: Sill couldn’t update the keychain (\(reason)). Try again."
                            : "Pairing is still required: Sill couldn’t update the keychain (\(reason)). Try again.")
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
                        InfoButton("For a Mac you reach only through Sill. While another user, or the login window, is on this Mac’s screen, devices see this account’s own desktop and windows instead of nothing: not what the screen shows, and nothing they tap or type reaches this account until it’s back on the screen.")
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
        PairedDevicesSection(status: model.coordinator?.status.snapshot.remote ?? RemoteStatus(),
                             actions: PairedDevicesSection.Actions(pair: { model.pairDevice() },
                                                                   remove: { model.removeDevice($0) },
                                                                   rename: { model.renameDevice($0, to: $1) }))
    }
}

/// The devices paired with this Mac at home and from afar (one trust list), each with how it paired and how it last
/// connected, Remove, rename and Pair iPhone or iPad… (the old Settings › Devices' list), under the main window's
/// Devices. Values in, actions out. Errors show inline, never in alerts.
struct PairedDevicesSection: View {
    struct Actions {
        var pair: () -> Void = {}
        /// Nil when the device was removed; otherwise why it is still paired.
        var remove: (String) -> String? = { _ in nil }
        var rename: (String, String) -> Void = { _, _ in }
    }

    let status: RemoteStatus
    let actions: Actions
    /// "Last connected 2 minutes ago" counts from here (fixed in the previews).
    var now: Date?

    @State private var removedName: String?
    /// A Remove the keychain did not keep: the device's name and why.
    @State private var removeProblem: (name: String, reason: String)?

    private var unavailable: String? {
        if let problem = status.identityProblem { return problem }
        if case .unavailable(let why) = status.homeDoor { return why }
        return nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 4) {
                Text("Paired with this Mac").font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
                InfoButton("A paired device can see and control this Mac on your network, nearby, and from afar while Remote Access is on. If one is lost, remove it here.")
                Spacer()
                Button("Pair iPhone or iPad…") { actions.pair() }
                    .disabled(unavailable != nil)
            }
            if let removedName {
                Text("\(removedName) can no longer connect. To use it again, pair it again.").foregroundStyle(.secondary)
            }
            if let removeProblem {
                Warning("\(removeProblem.name) is still paired: Sill couldn’t update the keychain (\(withoutFullStop(removeProblem.reason))). Try again.")
            }
            if unavailable != nil {
                // The trust list lives with the key: unread, not empty.
                Text("Your paired devices show here once Sill can use its key again.").foregroundStyle(.secondary)
            } else if status.paired.isEmpty {
                HStack(spacing: 12) {
                    Image(systemName: "iphone.gen3.radiowaves.left.and.right")
                        .font(.system(size: 22))
                        .foregroundStyle(Color.pink.opacity(0.7))
                    Text("No paired iPhone or iPad yet.").foregroundStyle(.secondary)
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
                    ForEach(Array(status.paired.enumerated()), id: \.element.id) { index, device in
                        if index > 0 { Divider().padding(.leading, 44) }
                        PairedDeviceRow(device: device, now: now,
                                        remove: {
                                            // Said only once the keychain kept it: otherwise the device
                                            // would be trusted again at the next launch.
                                            if let reason = actions.remove(device.id) {
                                                removedName = nil
                                                removeProblem = (device.name, reason)
                                            } else {
                                                removedName = device.name
                                                removeProblem = nil
                                            }
                                        },
                                        rename: { actions.rename(device.id, $0) })
                            .padding(.horizontal, 12).padding(.vertical, 8)
                    }
                }
                .background(.background.secondary, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                .overlay { RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(.separator, lineWidth: 0.5) }
            }
        }
    }
}

/// One paired device: its name (double-click to rename: Return saves, Esc cancels), how it paired,
/// when and how it last connected (at home or from away), and Remove, with no confirmation since
/// it only takes access away.
struct PairedDeviceRow: View {
    let device: PairedDeviceSummary
    let now: Date?
    let remove: () -> Void
    let rename: (String) -> Void

    @State private var editing = false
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
            TintedSymbol(kind.symbol, tint: kind.tint, size: 26)
            VStack(alignment: .leading, spacing: 2) {
            if editing {
                TextField("Name", text: $text)
                    .focused($focused)
                    .onSubmit {
                        rename(text)
                        editing = false
                    }
                    .onExitCommand { editing = false }
            } else {
                Text(device.name)
                    .onTapGesture(count: 2) { startEditing() }
                    .accessibilityAction(named: "Rename") { startEditing() }
            }
            Text(Self.detail(device, now: now ?? Date()))
                .font(.callout)
                .foregroundStyle(.secondary)
            }
            Spacer(minLength: 8)
            Button("Remove", action: remove)
        }
    }

    private func startEditing() {
        text = device.name
        editing = true
        focused = true
    }

    /// "Paired Sep 25 over the USB cable · last connected 2 minutes ago over Wi‑Fi", "Paired Sep 24
    /// with the QR code · last connected yesterday through Tailscale".
    static func detail(_ device: PairedDeviceSummary, now: Date) -> String {
        var out = "Paired \(day(device.pairedAt, now: now))"
        if let method = device.displayMethod { out += " \(method)" }
        if let seen = device.lastSeen {
            let formatter = RelativeDateTimeFormatter()
            formatter.unitsStyle = .full
            formatter.dateTimeStyle = .named
            let when = now.timeIntervalSince(seen) < 60 ? "just now" : formatter.localizedString(for: seen, relativeTo: now)
            out += " · last connected \(when)"
            if let route = device.lastRoute { out += " \(route)" }
        }
        return out
    }

    static func day(_ date: Date, now: Date) -> String {
        let sameYear = Calendar.current.component(.year, from: date) == Calendar.current.component(.year, from: now)
        return sameYear ? date.formatted(.dateTime.month(.abbreviated).day()) : date.formatted(.dateTime.month(.abbreviated).day().year())
    }
}
