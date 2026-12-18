import Foundation

/// Kind 65, host → device: a macOS sheet asking for a password (an administrator's, Touch ID's or a
/// passkey's) came up or went, and the answer to a device's kind 66. Only to a device whose Hello.secrets is
/// at least 1. The host sends one with `up` false right after such a hello, so a device knows this host takes
/// kind 66; a device sends kind 66 only to a host it has heard a kind 65 from. No text crosses in it.
public struct SystemPrompt: Codable, Sendable, Equatable {
    public static let generation = 1

    /// A sheet is up on the Mac.
    public var up: Bool
    /// What asks, while `up`: one of `Kind`'s raw values; a device shows a newer one as `.other`.
    public var kind: String?
    /// The display the sheet is on (CGDirectDisplayID), while `up`.
    public var display: UInt32?
    /// The answer to the device's last kind 66: one of `Result`'s raw values. Absent on a sheet's change.
    public var result: String?

    public enum Kind: String, Sendable, CaseIterable {
        /// SecurityAgent: an administrator's name and password, a keychain's password.
        case password
        /// coreautha: Touch ID, or the login password in its place.
        case touchID
        /// A passkey's sheet (AuthenticationServices).
        case passkey
        case other
    }

    public enum Result: String, Sendable, CaseIterable {
        /// Typed.
        case typed
        /// Nothing on the Mac took a password: no password field had the keyboard and no sheet was up.
        case notPasswordField
        /// Empty, or longer than `SecretText.maxCharacters`.
        case invalid
        /// Another came less than `SecretText.minInterval` before.
        case tooSoon
        /// The Mac is locked and this device may not type there (not paired, or another user's screen).
        case locked
    }

    public init(up: Bool, kind: Kind? = nil, display: UInt32? = nil, result: Result? = nil) {
        self.up = up
        self.kind = up ? kind?.rawValue : nil
        self.display = up ? display : nil
        self.result = result?.rawValue
    }

    public var knownKind: Kind? { up ? kind.map { Kind(rawValue: $0) ?? .other } : nil }
    public var knownResult: Result? { result.flatMap(Result.init(rawValue:)) }
}

/// Kind 66, device → host: a password, sent once, which the host types only where a password goes
/// (SecretGate: the lock screen, a sheet of SystemPrompt's, or a focused secure text field, with macOS's
/// secure input on). Never logged, counted only as `in.secret`, never put on any clipboard.
public struct SecretText: Codable, Sendable, Equatable {
    public var text: String
    /// Press Return after it. Absent means true.
    public var enter: Bool?

    public static let maxCharacters = 256
    /// The least time between two, per connection.
    public static let minInterval = 1.0

    public init(text: String, enter: Bool = true) {
        self.text = text
        self.enter = enter ? nil : false
    }

    public var pressesReturn: Bool { enter ?? true }
}
