@_spi(iOSApp) import SillClientCore
import LocalAuthentication
import Network
import CryptoKit
import Security
import StreamProtocol
import SwiftUI

/// A password for the Mac, typed once where macOS asks for one (kinds 65 and 66, docs in Secrets.swift):
/// the chip over the stream while a sheet is up on the Mac or its password field has the keyboard, and the
/// sheet it opens, with this iPhone's AutoFill, and the password saved here behind Face ID if the person asks.
enum PasswordCopy {
    static func chipTitle(_ prompt: SystemPrompt?, mac: String) -> String {
        switch prompt?.knownKind {
        case .field?: return "Password field in \(prompt?.app ?? mac)" + (prompt?.site.map { " · \($0)" } ?? "")
        case .touchID?: return "\(mac) wants Touch ID"
        case .passkey?: return "A passkey is needed on \(mac)"
        default:
            if prompt?.lockScreen == true { return "\(mac) is locked" }
            if let app = prompt?.app { return "\(app) wants your Mac password" }
            return "\(mac) is asking for a password"
        }
    }
    static func answer(_ r: SystemPrompt.Result) -> String {
        switch r {
        case .typed: return "Typed on the Mac."
        case .notPasswordField: return "Nothing on the Mac is asking for a password. On a Touch ID sheet, choose Use Password… first."
        case .invalid: return "That password can't be typed: it is empty, too long, or has a line break."
        case .tooSoon: return "Wait a second and try again."
        case .locked: return "This \(StreamClient.deviceWord) can't type at this Mac while it is locked."
        }
    }
}

/// This iPhone's saved Mac passwords: one keychain item per Mac, readable only after Face ID (or Touch ID)
/// with the biometrics enrolled now, never synced or backed up off this device.
enum SavedMacPassword {
    private static let service = "dev.palmdesk.mac-password"

    static func has(_ mac: String) -> Bool {
        let context = LAContext()
        context.interactionNotAllowed = true
        var query = base(mac)
        query[kSecUseAuthenticationContext as String] = context
        query[kSecReturnAttributes as String] = true
        let status = SecItemCopyMatching(query as CFDictionary, nil)
        return status == errSecSuccess || status == errSecInteractionNotAllowed
    }

    static func save(_ password: String, for mac: String, context: LAContext) -> Bool {
        let data = Data(password.utf8)
        if has(mac) {
            var query = base(mac)
            query[kSecUseAuthenticationContext as String] = context
            return SecItemUpdate(query as CFDictionary, [kSecValueData as String: data] as CFDictionary) == errSecSuccess
        }
        guard let access = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly,
                                                           .biometryCurrentSet, nil) else { return false }
        var item = base(mac)
        item[kSecAttrAccessControl as String] = access
        item[kSecUseAuthenticationContext as String] = context
        item[kSecValueData as String] = data
        return SecItemAdd(item as CFDictionary, nil) == errSecSuccess
    }

    /// Asks for Face ID, then hands the password over; nil when declined or gone.
    static func read(_ mac: String, reason: String, done: @escaping (String?) -> Void) {
        DispatchQueue.global(qos: .userInitiated).async {
            let context = LAContext()
            context.localizedReason = reason
            var query = base(mac)
            query[kSecUseAuthenticationContext as String] = context
            query[kSecReturnData as String] = true
            var out: CFTypeRef?
            let status = SecItemCopyMatching(query as CFDictionary, &out)
            let text = status == errSecSuccess ? (out as? Data).flatMap { String(data: $0, encoding: .utf8) } : nil
            DispatchQueue.main.async { done(text) }
        }
    }

    @discardableResult
    static func forget(_ mac: String) -> Bool {
        SecItemDelete(base(mac) as CFDictionary) == errSecSuccess
    }

    private static func base(_ mac: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: mac]
    }
}

@MainActor
final class PasswordFlow: ObservableObject {
    @Published var dismissed: SystemPrompt?
    @Published var note: String?
    @Published var revision = 0
    private var pending: (mac: String, prompt: SystemPrompt, box: AES.GCM.SealedBox, key: SymmetricKey, context: LAContext, answerCount: Int, typed: Bool, at: ContinuousClock.Instant, connection: NWConnection?)?
    private var failureTask: Task<Void, Never>?
    private var expiryTask: Task<Void, Never>?
    private var noteTask: Task<Void, Never>?

    func notice(_ text: String) {
        note = text
        noteTask?.cancel()
        noteTask = Task {
            try? await Task.sleep(for: .seconds(3))
            if !Task.isCancelled { note = nil }
        }
    }

    func changed(_ prompt: SystemPrompt?, client: StreamClient) {
        dismissed = nil
        failureTask?.cancel()
        acceptIfReady(client: client)
    }

    func answered(client: StreamClient) {
        if let p = pending, client.secretAnswerCount == p.answerCount {
            if client.secretAnswer == .typed { pending?.typed = true }
            else { rejected() }
        }
        acceptIfReady(client: client)
    }

    private func acceptIfReady(client: StreamClient) {
        guard let p = pending else { return }
        guard client.connection === p.connection else { rejected(); return }
        let elapsed = p.at.duration(to: .now).components
        guard SystemPrompt.accepted(original: p.prompt, current: client.macPrompt, typed: p.typed,
                                    elapsed: Double(elapsed.seconds) + Double(elapsed.attoseconds) / 1e18) else { return }
        rejected()
        guard client.hostTakesSecrets, client.pairedPasswordMacID == p.mac,
              let data = try? AES.GCM.open(p.box, using: p.key),
              let text = String(data: data, encoding: .utf8) else { return }
        let replaced = SavedMacPassword.has(p.mac)
        if SavedMacPassword.save(text, for: p.mac, context: p.context) {
            revision += 1
            notice(replaced ? "Saved password updated" : "Password saved")
        } else { notice("The password couldn't be saved.") }
    }

    func rejected() { pending = nil; expiryTask?.cancel() }

    func reset() {
        rejected()
        failureTask?.cancel()
        dismissed = nil
    }

    static var biometricAvailable: Bool {
        LAContext().canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
    }

    static var biometricIcon: String {
        let context = LAContext()
        _ = context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
        return context.biometryType == .touchID ? "touchid" : "faceid"
    }

    func send(_ text: String, save: Bool, enter: Bool, client: StreamClient, prompt: SystemPrompt?, done: @escaping () -> Void) {
        rejected()
        failureTask?.cancel()
        let mac = client.session?.macID
        let connection = client.connection
        func transmit() {
            guard client.macPrompt == prompt, client.session?.macID == mac, client.connection === connection else { done(); return }
            if client.sendSecret(text, pressReturn: enter, prompt: prompt) { done() }
            else { notice("The Mac isn't taking passwords right now."); pending = nil }
        }
        guard save, let mac, client.pairedPasswordMacID == mac, let prompt, prompt.savesPassword else { transmit(); return }
        let context = LAContext()
        Task {
            let ok = (try? await context.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: "Save the Mac password")) ?? false
            guard client.macPrompt == prompt, client.session?.macID == mac, client.connection === connection else { done(); return }
            if ok, client.pairedPasswordMacID == mac {
                let key = SymmetricKey(size: .bits256)
                if let box = try? AES.GCM.seal(Data(text.utf8), using: key) {
                    pending = (mac, prompt, box, key, context, client.secretSendCount + 1, false, .now, connection)
                    expiryTask?.cancel()
                    expiryTask = Task {
                        try? await Task.sleep(for: .seconds(6))
                        if !Task.isCancelled { self.pending = nil }
                    }
                }
            }
            transmit()
        }
    }

    func useSaved(client: StreamClient, prompt: SystemPrompt, open: @escaping () -> Void) {
        guard prompt.knownKind == .password, let mac = client.pairedPasswordMacID else { return }
        rejected()
        failureTask?.cancel()
        let connection = client.connection
        SavedMacPassword.read(mac, reason: "Type your saved password on \(client.macName)") { text in
            guard client.macPrompt == prompt, client.pairedPasswordMacID == mac, client.connection === connection else { return }
            guard let text else { self.notice("The saved password couldn't be read."); return }
            guard client.sendSecret(text, pressReturn: true, prompt: prompt) else { return }
            self.failureTask?.cancel()
            self.failureTask = Task {
                try? await Task.sleep(for: .seconds(4))
                if !Task.isCancelled, client.macPrompt == prompt, client.session?.macID == mac {
                    self.notice("The saved password didn't work")
                    open()
                }
            }
        }
    }
}

struct PasswordChip: View {
    @ObservedObject var client: StreamClient
    @ObservedObject var flow: PasswordFlow
    let prompt: SystemPrompt
    let open: () -> Void

    var body: some View {
        let saved = prompt.knownKind == .password && PasswordFlow.biometricAvailable && client.pairedPasswordMacID.map(SavedMacPassword.has) == true
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                Text(PasswordCopy.chipTitle(prompt, mac: client.macName)).font(.footnote.weight(.semibold))
                if saved { Text("Saved password ready").font(.caption).foregroundStyle(Palette.muted) }
            }
            Button {
                switch prompt.knownKind {
                case .touchID: client.usePassword()
                case .passkey: flow.dismissed = prompt
                default: if saved { flow.useSaved(client: client, prompt: prompt, open: open) } else { open() }
                }
            } label: {
                HStack(spacing: 4) {
                    if saved { Image(systemName: PasswordFlow.biometricIcon) }
                    Text(prompt.knownKind == .touchID ? "Use password" : prompt.knownKind == .passkey ? "OK" : saved ? (prompt.lockScreen == true ? "Unlock" : "Fill") : "Type")
                }
                .font(.footnote.weight(.semibold)).foregroundStyle(Palette.text)
                .padding(.horizontal, 12).padding(.vertical, 8)
            }.buttonStyle(PaletteButtonStyle(shape: Capsule(), fill: Palette.ash, pressedFill: Palette.coalRaised))
            if saved { Button("Type", action: open).font(.footnote.weight(.semibold)).foregroundStyle(Palette.text) }
        }
        .foregroundStyle(Palette.text)
        .padding(8)
        .background(Capsule().fill(Palette.bar))
    }
}


struct PasswordSheet: View {
    @ObservedObject var client: StreamClient
    @ObservedObject var flow: PasswordFlow
    @Environment(\.dismiss) private var dismiss
    @State private var password = ""
    @State private var pressReturn = true
    @State private var save = false
    @State private var saved = false
    @State private var prompt: SystemPrompt?
    @State private var macID: String?
    @State private var connection: NWConnection?
    @State private var waiting = false
    @FocusState private var focused: Bool

    var body: some View {
        NavigationStack {
            Form {
                SecureField("Password", text: $password)
                    .textContentType(.password)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .submitLabel(.send)
                    .focused($focused)
                    .onSubmit(send)
                Toggle("Press Return after it", isOn: $pressReturn)
                // Saved only from the lock screen, where the password asked for is this Mac's login password.
                if prompt?.savesPassword == true && client.pairedPasswordMacID != nil && PasswordFlow.biometricAvailable {
                    Toggle(saved ? "Replace saved password" : (PasswordFlow.biometricIcon == "touchid" ? "Save for Touch ID unlock" : "Save for Face ID unlock"), isOn: $save)
                }
                if saved, let mac = client.pairedPasswordMacID, mac == macID, client.connection === connection {
                    Button("Forget saved password") {
                        flow.rejected()
                        if SavedMacPassword.forget(mac) {
                            saved = false
                            save = false
                            flow.revision += 1
                            flow.notice("Saved password removed")
                        }
                    }.font(.footnote).disabled(waiting)
                }
                if let note = flow.note { Text(note).foregroundStyle(.secondary) }
            }
            .navigationTitle(PasswordCopy.chipTitle(prompt, mac: client.macName))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { password = ""; dismiss() }.disabled(waiting) }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Send", action: send).disabled(password.isEmpty || waiting)
                }
            }
        }
        .onAppear {
            prompt = client.macPrompt
            macID = client.session?.macID
            connection = client.connection
            saved = client.pairedPasswordMacID.map(SavedMacPassword.has) == true
            save = !saved && PasswordFlow.biometricAvailable
            focused = true
        }
        .onDisappear { password = "" }
        .presentationDetents([.medium])
    }

    private func send() {
        guard !password.isEmpty, !waiting else { return }
        guard client.session?.macID == macID, client.connection === connection else { dismiss(); return }
        waiting = true
        let text = password
        password = ""
        flow.send(text, save: save, enter: pressReturn, client: client, prompt: prompt) { dismiss() }
    }
}

struct PasswordFlowModifier: ViewModifier {
    @ObservedObject var client: StreamClient
    @ObservedObject var flow: PasswordFlow
    @Binding var sheet: Bool

    func body(content: Content) -> some View {
        content
            .sheet(isPresented: $sheet) { PasswordSheet(client: client, flow: flow).toggleStyle(LiveSwitchStyle()) }
            .onChange(of: client.macPrompt) { _, prompt in flow.changed(prompt, client: client) }
            .onChange(of: client.hostTakesSecrets) { _, takes in if !takes { flow.reset() } }
            .onDisappear { flow.reset() }
            .onChange(of: client.secretAnswerCount) { _, _ in
                flow.answered(client: client)
                if let answer = client.secretAnswer, answer != .typed {
                    flow.notice(PasswordCopy.answer(answer))
                }
            }
    }
}
