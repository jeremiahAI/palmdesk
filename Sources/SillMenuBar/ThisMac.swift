import AppKit
import SwiftUI
import SillHostCore
import SillViewerKit

/// The main window's This Mac section (docs/steps' one-window step): whether this Mac is hosting and who is
/// connected (the hero and Connected now, from the same StatusPresentation as the status item), whether it is
/// ready (the old Settings › Permissions, as a checklist) and how devices reach it (the old Settings › Remote
/// Access). Two columns when the window is wide, one when it is narrow.
struct ThisMacView: View {
    let model: AppModel
    @Bindable var settings: HostSettings

    var body: some View {
        VStack(spacing: 0) {
            PaneHeader(section: .thisMac, subtitle: Host.current().localizedName)
            Divider()
            GeometryReader { geo in
                if geo.size.width >= 760 {
                    HStack(alignment: .top, spacing: 0) {
                        Form { hosting }.formStyle(.grouped)
                            .frame(width: geo.size.width * 0.46)
                        Form { readiness; reachability }.formStyle(.grouped)
                    }
                } else {
                    Form { hosting; readiness; reachability }.formStyle(.grouped)
                }
            }
        }
    }

    @ViewBuilder private var hosting: some View {
        HostingHero(presentation: model.presentation)
        ConnectedNowSection(presentation: model.presentation)
    }

    private var readiness: some View {
        ReadinessSection(model: model)
    }

    private var reachability: some View {
        ReachabilitySections(status: model.coordinator?.status.snapshot.remote ?? RemoteStatus(),
                             remoteAccess: $settings.config.remoteAccess,
                             port: settings.config.remotePort,
                             setPort: { settings.config.remotePort = $0 })
    }
}

// MARK: Hosting

/// The hero: one symbol in the status colour, the status item's own header and its one line under it.
private struct HostingHero: View {
    let presentation: StatusPresentation
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let color = HostingLook.color(presentation.glyph)
        Section {
            HStack(spacing: 16) {
                Image(systemName: HostingLook.symbol(presentation.glyph))
                    .font(.system(size: 26, weight: .semibold))
                    .foregroundStyle(.white)
                    .frame(width: 58, height: 58)
                    .background(color.gradient, in: .rect(cornerRadius: 15, style: .continuous))
                    .shadow(color: color.opacity(0.35), radius: 8, y: 3)
                    .contentTransition(reduceMotion ? .identity : .symbolEffect(.replace))
                    .symbolEffect(.variableColor.iterative, options: .speed(0.5), isActive: presentation.glyph == .idle && !reduceMotion)
                VStack(alignment: .leading, spacing: 4) {
                    Text(presentation.header)
                        .font(.title2.weight(.semibold))
                    if let subtitle = presentation.subtitle {
                        Text(subtitle)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)   // wraps whole: it names this Mac
                    }
                }
                Spacer(minLength: 0)
            }
            .padding(14)
            .background {
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .fill(LinearGradient(colors: [color.opacity(0.24), color.opacity(0.05)], startPoint: .topLeading, endPoint: .bottomTrailing))
                    .overlay { RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(color.opacity(0.25), lineWidth: 0.5) }
            }
            .padding(.vertical, -4).padding(.horizontal, -6)
            .accessibilityElement(children: .combine)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: presentation.glyph)
        }
    }
}

/// Who is connected now: what is streaming, then each device. Empty: one muted icon and one line.
private struct ConnectedNowSection: View {
    let presentation: StatusPresentation

    var body: some View {
        Section {
            if presentation.source == nil && presentation.devices.isEmpty {
                HStack(spacing: 10) {
                    Image(systemName: "iphone.gen3.radiowaves.left.and.right")
                        .font(.title2)
                        .foregroundStyle(Color.indigo.opacity(0.6))
                    VStack(alignment: .leading, spacing: 2) {
                        Text("No devices connected")
                        Text("Open Palmstation on a phone or tablet to stream a window.")
                            .font(.callout).foregroundStyle(.secondary)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.vertical, 6)
            } else {
                if let source = presentation.source { row(source, tint: .accentColor) }
                ForEach(presentation.devices, id: \.id) { row($0, tint: .pink) }
            }
        } header: {
            Text("Connected now")
        }
        .animation(.easeOut(duration: 0.2), value: presentation.devices.map(\.id))
    }

    private func row(_ r: StatusPresentation.Row, tint: Color) -> some View {
        LabeledContent {
            if let detail = r.detail {
                Text(detail).foregroundStyle(.secondary).monospacedDigit()
            }
        } label: {
            Label { Text(r.title) } icon: { TintedSymbol(r.symbol, tint: tint, size: 24) }
        }
        .transition(.opacity.combined(with: .move(edge: .top)))
    }
}

// MARK: Readiness

/// The checklist: each permission Sill uses, ticked or with its one button (the old Settings › Permissions;
/// AGENT-RULES rule 16, every permission has its row). Why each is needed is behind its ⓘ.
struct ReadinessSection: View {
    let model: AppModel

    var body: some View {
        let permissions = model.permissions
        let network = model.coordinator?.status.snapshot.network
        let speakers = DarkenPolicy.Speakers.offered(permissions.systemAudio)
        let done = [permissions.screenRecording, permissions.accessibility].filter { $0 }.count
            + (speakers && DarkenPolicy.Speakers.rowAllowed(permissions.systemAudio) ? 1 : 0)
            + (permissions.removableVolumes == .allowed ? 1 : 0)
        let total = 3 + (speakers ? 1 : 0)
        Section {
            PermissionRow(title: "Screen Recording", allowed: permissions.screenRecording,
                          // Not "on this network": a device connected over Direct Wireless shares none.
                          explanation: "Lets Palmstation capture the windows you pick on your phone or tablet, and their sound when Send Audio is on. Nothing is recorded or saved; frames and sound go straight to your devices.",
                          button: model.settings.askedScreenRecording ? "Open System Settings…" : "Allow…") {
                permissions.requestScreenRecording()
            }
            PermissionRow(title: "Accessibility", allowed: permissions.accessibility,
                          explanation: "Lets your phone or tablet click, scroll and type on this Mac, and lets Palmstation move and size the window it streams, and move windows off the Virtual Desktop and back.",
                          button: model.settings.askedAccessibility ? "Open System Settings…" : "Allow…") {
                permissions.requestAccessibility()
            }
            // Run 9 of PR #400 (AGENT-RULES rule 16): Silence this Mac's speakers too's, where it is offered (14.2 on).
            if speakers {
                PermissionRow(title: DarkenPolicy.Speakers.rowTitle, allowed: DarkenPolicy.Speakers.rowAllowed(permissions.systemAudio),
                              explanation: DarkenPolicy.Speakers.rowExplanation,
                              button: DarkenPolicy.Speakers.rowButton(permissions.systemAudio)) {
                    permissions.requestSystemAudio()
                }
            }
            // AGENT-RULES rule 16: Removable Volumes, for the Apps list's external drives (#370) and a files folder on one (#391).
            RemovableVolumesRow(access: permissions.removableVolumes) {
                permissions.openPrivacyPane(RemovableVolumesPermission.anchor)
            }
            // AGENT-RULES rule 16: Palmdesk Microphone. Optional, so it isn't in the count above.
            let mic = model.coordinator?.status.snapshot.microphoneSetup ?? .unavailable
            if MicrophoneSetup.Copy.rowShown(mic) {
                MicrophoneRow(on: model.settings.config.deviceMicrophone, state: mic, busy: model.microphoneInstaller.busy != nil) {
                    switch mic {
                    case .setUp: model.microphoneInstaller.openSoundSettings()
                    case .notLoaded: model.microphoneInstaller.run(.restart)
                    case .missing, .old: model.microphoneInstaller.run(.install) {
                        if MicrophoneSetup.turnsOn(mic) { model.settings.config.deviceMicrophone = true }
                    }
                    case .unavailable: break
                    }
                }
                if let failure = model.microphoneInstaller.failure { Warning(failure) }
            }
            if permissions.relaunchSuggested, !permissions.screenRecording {
                LabeledContent("Screen Recording starts working once Palmstation opens again.") {
                    Button(permissions.canRelaunch ? "Relaunch Palmstation" : "Quit Palmstation") { permissions.relaunch() }
                }
            }
            if Self.networkNeedsHelp(network) {
                LabeledContent {
                    Button("Open Local Network…") { permissions.openPrivacyPane("Privacy_LocalNetwork") }
                } label: {
                    HStack(spacing: 4) {
                        Label("Local Network", systemImage: "exclamationmark.triangle.fill")
                            .foregroundStyle(.orange)
                        InfoButton("If your phone or tablet can’t find this Mac, allow Palmstation in Privacy & Security › Local Network.")
                    }
                }
            }
        } header: {
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text("Readiness")
                    Spacer()
                    Label("\(done) of \(total)", systemImage: done == total ? "checkmark.seal.fill" : "circle.dashed")
                        .monospacedDigit()
                        .foregroundStyle(done == total ? .green : .orange)
                        .contentTransition(.numericText())
                }
                ReadinessBar(done: done, total: total)
            }
        } footer: {
            Footnote("Access belongs to Palmstation itself, not to Terminal’s SillHost tool.")
        }
        // Back from System Settings with a permission given: the ticks follow.
        .task {
            while !Task.isCancelled {
                model.permissions.refresh()
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }

    static func networkNeedsHelp(_ network: HostStatusSnapshot.Network?) -> Bool {
        switch network {
        case .waiting, .failed: return true
        default: return false
        }
    }
}

/// Readiness as a bar: orange while something is missing, green once everything is allowed; it grows as access
/// is given.
private struct ReadinessBar: View {
    let done: Int
    let total: Int
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let color: Color = done == total ? .green : .orange
        GeometryReader { geo in
            ZStack(alignment: .leading) {
                Capsule().fill(.quaternary)
                Capsule().fill(color.gradient)
                    .frame(width: total == 0 ? 0 : geo.size.width * CGFloat(done) / CGFloat(total))
            }
        }
        .frame(height: 5)
        .animation(reduceMotion ? nil : .spring(duration: 0.4, bounce: 0.15), value: done)
        .accessibilityElement()
        .accessibilityLabel("\(done) of \(total) ready")
    }
}

// MARK: Help

/// ⓘ: the longer words behind one control, in a popover, so each control keeps one caption.
struct InfoButton: View {
    let text: String
    @State private var shown = false
    init(_ text: String) { self.text = text }

    var body: some View {
        Button { shown.toggle() } label: {
            Image(systemName: "info.circle")
                .foregroundStyle(.secondary)
        }
        .buttonStyle(.plain)
        .help(text)
        .accessibilityLabel("More about this")
        .accessibilityHint(text)
        .popover(isPresented: $shown, arrowEdge: .bottom) {
            Text(text)
                .fixedSize(horizontal: false, vertical: true)
                .frame(width: 280, alignment: .leading)
                .padding(14)
        }
    }
}
