import CoreGraphics
import Foundation
import StreamProtocol

/// macOS's password sheets as the window list shows them, and when a device's password (kind 66) may be
/// typed. Pure, without AppKit or Accessibility, so both are checked alone (Tests/checks/secret-policy).
enum SystemPrompts {
    /// One on-screen window, as CGWindowListCopyWindowInfo gives it.
    struct Window: Equatable {
        var owner: String
        var layer: Int
        var bounds: CGRect
    }

    /// The sheet up, and the display it is on.
    struct Up: Equatable {
        var kind: SystemPrompt.Kind
        var display: CGDirectDisplayID?
        var app: String? = nil
        var site: String? = nil
        var lockScreen: Bool? = nil
        var displayAsleep: Bool? = nil
        /// An app's own sheet (SystemPromptWatcher.inAppTouchID), not macOS's.
        var inApp = false
        var web: Bool { kind == .field || inApp }
    }

    /// The processes that draw macOS's own sheets, measured on macOS 27.2 (2026-12-18): SecurityAgent for an
    /// administrator's or a keychain's password, coreautha for Touch ID (with "Use Password…"). Both at layer
    /// 1000 and capturable. The passkey sheet's owner is not measured yet.
    static let owners: [String: SystemPrompt.Kind] = [
        "SecurityAgent": .password,
        "coreautha": .touchID,
        "AuthenticationServicesAgent": .passkey,
    ]
    static let minLayer = 1000
    /// Smaller than this is a leftover, not a sheet (the measured ones are 260 by 269 and 260 by 435).
    static let minSide: CGFloat = 80

    /// What a device is told is up: the lock screen's login password (loginwindow draws it, which the window
    /// list does not name as a sheet; a sheet left open behind it is not what the screen asks for), else a
    /// sheet, else a focused password field, else nothing.
    static func shown(sheet: Up?, lockScreen: Bool, field: Up? = nil, displayAsleep: Bool = false) -> Up? {
        lockScreen ? Up(kind: .password, display: nil, lockScreen: true, displayAsleep: displayAsleep ? true : nil) : (sheet ?? field)
    }

    static func askingApp(_ text: String) -> String? {
        guard let range = text.range(of: " wants "), range.lowerBound != text.startIndex else { return nil }
        let name = text[..<range.lowerBound].trimmingCharacters(in: .whitespacesAndNewlines)
        return name.isEmpty ? nil : name
    }

    static func allows(_ action: PromptAction, sheet: Up?) -> Bool {
        action.action == "usePassword" && sheet?.kind == .touchID
    }

    /// The first sheet in `windows` (front to back), with the display that holds its middle.
    static func detect(_ windows: [Window], displays: [(id: CGDirectDisplayID, frame: CGRect)]) -> Up? {
        for w in windows {
            guard let kind = owners[w.owner], w.layer >= minLayer,
                  w.bounds.width >= minSide, w.bounds.height >= minSide else { continue }
            let mid = CGPoint(x: w.bounds.midX, y: w.bounds.midY)
            return Up(kind: kind, display: displays.first { $0.frame.contains(mid) }?.id)
        }
        return nil
    }

    /// Kind 65 is for a device whose hello said it shows these.
    static func takesPrompts(_ hello: Hello) -> Bool { (hello.secrets ?? 0) >= SystemPrompt.generation }
}

enum SecretGate {
    /// What the Mac reads as the password arrives.
    struct Reading: Equatable {
        /// IsSecureEventInputEnabled: some password field has the keyboard.
        var secureInput: Bool
        /// The focused element (system-wide) is an AXSecureTextField.
        var focusedSecure: Bool
        /// One of SystemPrompts' sheets is up.
        var sheetUp: Bool
        /// The lock screen, at which the lock already let this device type (LockPolicy).
        var lockScreen: Bool
    }

    /// Typed only where a password goes: the lock screen, or with secure input on and a sheet up or a password
    /// field focused. Secure input alone is not enough: Terminal's Secure Keyboard Entry turns it on over any
    /// text. A control character (a line break, a tab) would press a key, so it makes the text invalid.
    static func decide(_ text: String, sinceLast: Double?, reading r: Reading, prompt: String? = nil, shown: SystemPrompts.Up? = nil) -> SystemPrompt.Result? {
        guard !text.isEmpty, text.count <= SecretText.maxCharacters,
              !text.unicodeScalars.contains(where: { $0.properties.generalCategory == .control }) else { return .invalid }
        if let sinceLast, sinceLast < SecretText.minInterval { return .tooSoon }
        if let prompt {
            switch prompt {
            case "password":
                guard shown?.kind == .password,
                      r.lockScreen || r.sheetUp else { return .notPasswordField }
            case "field":
                guard shown?.kind == .field, !r.lockScreen, !r.sheetUp,
                      r.secureInput, r.focusedSecure else { return .notPasswordField }
            default: return .notPasswordField
            }
        }
        if r.lockScreen { return nil }
        guard r.secureInput, r.sheetUp || r.focusedSecure else { return .notPasswordField }
        return nil
    }

    /// After closing a list over a website's field (Escape): a password field still has the keyboard.
    static func stillField(_ r: Reading) -> Bool { r.secureInput && r.focusedSecure && !r.sheetUp && !r.lockScreen }
}
