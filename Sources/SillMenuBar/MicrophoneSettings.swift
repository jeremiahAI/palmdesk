import AppKit
import Observation
import Security
import SillHostCore
import SwiftUI

// Palmdesk Microphone in Sill for Mac (docs/microphone-plan.md §3.2, §7, §8): the switch and its setup in Settings ›
// Streaming, its row in Settings › Permissions (AGENT-RULES rule 16), and the installer behind their buttons. Every
// word is MicrophoneSetup.Copy's.

/// Install, update, restart the sound for, or remove Palmdesk Microphone, each only on the person's click and through
/// macOS's own administrator prompt (MicrophoneSetup's scripts, run by `osascript … with administrator privileges`
/// on a queue of its own, so the main actor, which streams, never waits for the password). Sill never sees the
/// password and keeps no right afterwards. A Cancel in macOS's prompt says nothing; a failure says so under the
/// buttons, never in an alert.
@MainActor @Observable
final class MicrophoneInstaller {
    /// What runs now (the buttons dim), and what the last one that failed said.
    private(set) var busy: MicrophoneSetup.Action?
    private(set) var failure: String?

    /// The running Sill.app and who signed it.
    @ObservationIgnored private let app: URL? = Bundle.main.bundleURL.pathExtension == "app" ? Bundle.main.bundleURL : nil
    @ObservationIgnored private lazy var signer = Self.signer()

    /// `done` runs once it worked: not on Cancel, not on a failure.
    func run(_ action: MicrophoneSetup.Action, done: @escaping @MainActor () -> Void = {}) {
        guard busy == nil else { return }
        if action == .install, signer.team == nil, !signer.adHoc {
            failure = MicrophoneSetup.Copy.failed(action, detail: "Palmdesk’s own signature couldn’t be read. Quit Palmdesk, open it again and try once more.")
            return
        }
        guard let app, let script = MicrophoneSetup.script(action, app: app.path, team: signer.team, adHoc: signer.adHoc) else {
            failure = MicrophoneSetup.Copy.failed(action, detail: "Only Palmdesk.app can do this.")
            return
        }
        let prompt: String
        switch action {
        case .install: prompt = MicrophoneSetup.Copy.installPrompt
        case .remove: prompt = MicrophoneSetup.Copy.removePrompt
        case .restart: prompt = MicrophoneSetup.Copy.restartPrompt
        }
        let source = MicrophoneSetup.appleScript(script, prompt: prompt)
        busy = action
        failure = nil
        print("Microphone: \(action.rawValue) asked; macOS asks for an administrator’s password.")
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Self.runAsAdministrator(source)
            Task { @MainActor in
                self.busy = nil
                switch result {
                case .done:
                    print("Microphone: \(action.rawValue) done.")
                    done()
                case .cancelled:
                    print("Microphone: \(action.rawValue) cancelled at macOS's prompt.")
                case .failed(let detail):
                    print("Microphone: \(action.rawValue) failed: \(detail)")
                    self.failure = MicrophoneSetup.Copy.failed(action, detail: detail)
                }
            }
        }
    }

    /// Sound in System Settings, where Palmdesk Microphone shows under Input once it is set up.
    func openSoundSettings() {
        for s in ["x-apple.systempreferences:com.apple.Sound-Settings.extension?input", "x-apple.systempreferences:com.apple.preference.sound"] {
            if let url = URL(string: s), NSWorkspace.shared.open(url) { return }
        }
    }

    private enum Outcome { case done, cancelled, failed(String) }

    /// `/usr/bin/osascript` with the script on its standard input; its error -128 is the person's Cancel.
    nonisolated private static func runAsAdministrator(_ source: String) -> Outcome {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/bin/osascript")
        p.arguments = ["-"]
        let input = Pipe(), errors = Pipe()
        p.standardInput = input
        p.standardOutput = FileHandle.nullDevice
        p.standardError = errors
        do { try p.run() } catch { return .failed(error.localizedDescription) }
        input.fileHandleForWriting.write(Data(source.utf8))
        try? input.fileHandleForWriting.close()
        let said = String(decoding: errors.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        p.waitUntilExit()
        if p.terminationStatus == 0 { return .done }
        if said.contains("-128") { return .cancelled }
        return .failed(said.trimmingCharacters(in: .whitespacesAndNewlines))
    }

    /// This process's signing team, or that it is ad hoc, from its own signature; neither when that can't be read.
    nonisolated private static func signer() -> (team: String?, adHoc: Bool) {
        var code: SecCode?
        guard SecCodeCopySelf([], &code) == errSecSuccess, let code else { return (nil, false) }
        var staticCode: SecStaticCode?
        guard SecCodeCopyStaticCode(code, [], &staticCode) == errSecSuccess, let staticCode else { return (nil, false) }
        var info: CFDictionary?
        guard SecCodeCopySigningInformation(staticCode, SecCSFlags(rawValue: kSecCSSigningInformation), &info) == errSecSuccess,
              let dict = info as? [String: Any] else { return (nil, false) }
        if let team = dict[kSecCodeInfoTeamIdentifier as String] as? String { return (MicrophoneSetup.validTeam(team) ? team : nil, false) }
        let flags = (dict[kSecCodeInfoFlags as String] as? NSNumber)?.uint32Value ?? 0
        return (nil, SecCodeSignatureFlags(rawValue: flags).contains(.adhoc))
    }
}

/// Settings › Streaming's section, after Send audio: Use phone and tablet microphones (beta), off unless turned on
/// (HostConfig.deviceMicrophone), and one row under it: what Palmdesk Microphone needs with the button that does it, or
/// that it is ready, with Remove. The row stays while it is installed, the switch on or off, so turning the feature
/// off never strands it in /Library. The footnote says what macOS will ask before it asks. Plain values in, so the
/// previews draw every state.
struct MicrophoneSection: View {
    @Binding var on: Bool
    let state: MicrophoneSetup.State
    var busy: MicrophoneSetup.Action?
    var failure: String?
    /// Remove was clicked, and the row asks.
    @State var removing = false
    var run: (MicrophoneSetup.Action) -> Void = { _ in }

    private typealias Copy = MicrophoneSetup.Copy
    private var asks: Bool { removing && Copy.removable(state) }

    var body: some View {
        Section {
            Toggle(Copy.switchTitle, isOn: $on)
            if on || Copy.removable(state) {
                LabeledContent {
                    HStack(spacing: 8) {
                        if busy != nil { ProgressView().controlSize(.small) }
                        if asks {
                            Button(Copy.cancel) { removing = false }
                            Button(Copy.confirmRemove) { removing = false; run(.remove) }
                        } else if on, let main = Copy.button(state) {
                            Button(main) { run(state == .notLoaded ? .restart : .install) }
                        } else if Copy.removable(state) {
                            Button(Copy.remove) { removing = true }
                        }
                    }
                    .disabled(busy != nil)
                } label: {
                    if asks {
                        Text(Copy.removing)
                    } else if Copy.warns(state) {
                        Label(Copy.line(state), systemImage: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                    } else {
                        Text(Copy.line(state))
                    }
                }
            }
            if let failure { Warning(failure) }
        } footer: {
            Footnote(asks ? Copy.passwordNote : Copy.footnote(on: on, state), whole: true)
        }
    }
}

/// Palmdesk Microphone's row in Settings › Permissions (AGENT-RULES rule 16), in the form of the others: its name, what
/// it is for, "Optional" while the switch is off and it isn't installed, "Installed" or the button that installs, restarts the sound or updates it, and once installed the way
/// to Sound in System Settings, where it shows under Input. DebugHooks draws it in each state.
struct MicrophoneRow: View {
    let on: Bool
    let state: MicrophoneSetup.State
    var busy = false
    let action: () -> Void

    var body: some View {
        LabeledContent {
            if MicrophoneSetup.Copy.rowAllowed(state) {
                HStack(spacing: 6) {
                    Label(MicrophoneSetup.Copy.installed, systemImage: "checkmark.circle.fill")
                        .foregroundStyle(.green)
                    Button(MicrophoneSetup.Copy.rowButton(state), action: action)
                }
            } else {
                HStack(spacing: 6) {
                    if busy {
                        ProgressView().controlSize(.small)
                    } else if MicrophoneSetup.Copy.rowOptional(switchOn: on, state) {
                        Text(MicrophoneSetup.Copy.optional).foregroundStyle(.secondary)
                    } else {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .foregroundStyle(.orange)
                    }
                    Button(MicrophoneSetup.Copy.rowButton(state), action: action)
                        .disabled(busy)
                }
            }
        } label: {
            Text(MicrophoneSetup.Copy.rowTitle)
            Text(MicrophoneSetup.Copy.rowExplanation(state))
        }
    }
}
