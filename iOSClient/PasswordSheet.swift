@_spi(iOSApp) import SillClientCore
import LocalAuthentication
import Security
import StreamProtocol
import SwiftUI

/// A password for the Mac, typed once where macOS asks for one (kinds 65 and 66, docs in Secrets.swift):
/// the chip over the stream while a sheet is up on the Mac or its password field has the keyboard, and the
/// sheet it opens, with this iPhone's AutoFill, and the password saved here behind Face ID if the person asks.
enum PasswordCopy {
    static func chipTitle(_ kind: SystemPrompt.Kind?) -> String {
        switch kind {
        case .touchID?: return "Mac is asking for Touch ID"
        case .passkey?: return "Mac is asking for a passkey"
        case .password?, .other?: return "Mac is asking for a password"
        case nil: return "Password field on the Mac"
        }
    }
    static func chipSubtitle(_ kind: SystemPrompt.Kind?) -> String {
        kind == .touchID ? "Choose Use Password…, then type it here" : "Type it from this \(StreamClient.deviceWord)"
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

    static func save(_ password: String, for mac: String) -> Bool {
        forget(mac)
        guard let access = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly,
                                                           .biometryCurrentSet, nil) else { return false }
        var item = base(mac)
        item[kSecAttrAccessControl as String] = access
        item[kSecValueData as String] = Data(password.utf8)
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

struct PasswordChip: View {
    @ObservedObject var client: StreamClient
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            HStack(spacing: 10) {
                Image(systemName: client.macPrompt?.knownKind == .touchID ? "touchid" : "key.fill")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(Palette.accent)
                VStack(alignment: .leading, spacing: 1) {
                    Text(PasswordCopy.chipTitle(client.macPrompt?.knownKind))
                        .font(.footnote.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1)
                    Text(PasswordCopy.chipSubtitle(client.macPrompt?.knownKind))
                        .font(.caption).foregroundStyle(Palette.muted).lineLimit(1)
                }
                Text("Password")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(Color.black)
                    .padding(.horizontal, 12).padding(.vertical, 6)
                    .background(Capsule().fill(Palette.accent))
            }
            .padding(.leading, 14).padding(.trailing, 6).padding(.vertical, 6)
            .background(Capsule(style: .continuous).fill(Palette.bar))
            .overlay(Capsule(style: .continuous).strokeBorder(Color.white.opacity(0.10), lineWidth: 1))
            .shadow(color: .black.opacity(0.45), radius: 16, x: 0, y: 8)
        }
        .buttonStyle(.plain)
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
        .accessibilityLabel(PasswordCopy.chipTitle(client.macPrompt?.knownKind) + ". Type a password")
    }
}

struct PasswordSheet: View {
    @ObservedObject var client: StreamClient
    @Environment(\.dismiss) private var dismiss
    @State private var password = ""
    @State private var pressReturn = true
    @State private var save = false
    @State private var saved = false
    @State private var note: String?
    @State private var waiting = false
    @FocusState private var focused: Bool

    private var mac: String { client.session?.macID ?? client.session?.bonjourName ?? client.macName }
    private var macName: String { client.macName.isEmpty ? "the Mac" : client.macName }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    SecureField("Password", text: $password)
                        .textContentType(.password)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .submitLabel(.send)
                        .focused($focused)
                        .onSubmit(send)
                    Toggle("Press Return after it", isOn: $pressReturn)
                    if !saved {
                        Toggle("Save on this \(StreamClient.deviceWord) with Face ID", isOn: $save)
                    }
                } footer: {
                    Text("Typed once on \(macName), only into a password field or a macOS sheet. Never put on the clipboard.")
                }
                if saved {
                    Section {
                        Button { useSaved() } label: { Label("Use Face ID", systemImage: "faceid") }
                        Button("Forget saved password", role: .destructive) {
                            SavedMacPassword.forget(mac)
                            saved = false
                        }
                    }
                }
                if let note {
                    Section { Text(note).foregroundStyle(.secondary) }
                }
            }
            .navigationTitle(PasswordCopy.chipTitle(client.macPrompt?.knownKind))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { clear(); dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Type on Mac", action: send).disabled(password.isEmpty || waiting)
                }
            }
        }
        .onAppear {
            saved = SavedMacPassword.has(mac)
            focused = !saved
        }
        .onDisappear(perform: clear)
        .onChange(of: client.secretAnswerCount) { _, _ in
            guard waiting, let answer = client.secretAnswer else { return }
            waiting = false
            if answer == .typed { dismiss() } else { note = PasswordCopy.answer(answer) }
        }
        .presentationDetents([.medium])
    }

    private func send() {
        guard !password.isEmpty else { return }
        if save, !saved, SavedMacPassword.save(password, for: mac) { saved = true }
        transmit(password)
    }

    private func useSaved() {
        SavedMacPassword.read(mac, reason: "Type your saved password on \(macName)") { text in
            if let text { transmit(text) } else { note = "Face ID didn't unlock the saved password." }
        }
    }

    private func transmit(_ text: String) {
        note = nil
        waiting = client.sendSecret(text, pressReturn: pressReturn)
        if !waiting { note = "Update Palmdesk on the Mac to type passwords from here." }
        clear()
    }

    private func clear() { password = "" }
}
