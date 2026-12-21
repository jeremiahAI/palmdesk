import Foundation

/// Kind 65, host → device: a macOS sheet asking for a password (an administrator's, Touch ID's or a
/// passkey's) came up or went, and the answer to a device's kind 66. Only to a device whose Hello.secrets is
/// at least 1. The host sends one with `up` false right after such a hello, so a device knows this host takes
/// kind 66; a device sends kind 66 only to a host it has heard a kind 65 from. No text crosses in it.
public struct SystemPrompt: Codable, Sendable, Equatable {
    public static let generation = 1
    /// A device whose hello's `secrets` is at least this also takes `web` prompts (experimental on the device).
    public static let webGeneration = 2

    /// A sheet is up on the Mac.
    public var up: Bool
    /// What asks, while `up`: one of `Kind`'s raw values; a device shows a newer one as `.other`.
    public var kind: String?
    /// The display the sheet is on (CGDirectDisplayID), while `up`.
    public var display: UInt32?
    /// The answer to the device's last kind 66: one of `Result`'s raw values. Absent on a sheet's change.
    public var result: String?
    public var app: String?
    public var site: String?
    public var lockScreen: Bool?
    /// At the lock screen: the Mac's display is off, so no picture comes until it wakes.
    public var displayAsleep: Bool?
    /// A password field in an app or on a website, or an app's own Touch ID sheet (Safari's AutoFill), not macOS's
    /// own password: sent only to a device that asked for these (`webGeneration`).
    public var web: Bool?

    public enum Kind: String, Sendable, CaseIterable {
        /// SecurityAgent: an administrator's name and password, a keychain's password.
        case password
        /// coreautha: Touch ID, or the login password in its place.
        case touchID
        /// A passkey's sheet (AuthenticationServices).
        case passkey
        case field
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

    public init(up: Bool, kind: Kind? = nil, display: UInt32? = nil, result: Result? = nil, app: String? = nil, site: String? = nil, lockScreen: Bool? = nil, displayAsleep: Bool? = nil, web: Bool? = nil) {
        self.up = up
        self.kind = up ? kind?.rawValue : nil
        self.display = up ? display : nil
        self.result = result?.rawValue
        self.app = up ? app : nil
        self.site = up ? site : nil
        self.lockScreen = up ? lockScreen : nil
        self.displayAsleep = up && lockScreen == true ? displayAsleep : nil
        self.web = up && web == true ? true : nil
    }

    public var knownKind: Kind? { up ? kind.map { Kind(rawValue: $0) ?? .other } : nil }
    public var knownResult: Result? { result.flatMap(Result.init(rawValue:)) }
    /// A password typed from the device can answer it: the Mac's password or a password field (Touch ID and
    /// passkeys can't take one).
    public var takesPassword: Bool { knownKind == .password || knownKind == .field }
    /// The device may keep the password it types here: only the lock screen's, this Mac's login password.
    public var savesPassword: Bool { knownKind == .password && lockScreen == true }

    public static func accepted(original: SystemPrompt, current: SystemPrompt?, typed: Bool, elapsed: Double) -> Bool {
        typed && (0...6).contains(elapsed) && (current == nil || current?.up == false || original.kind != current?.kind)
    }
}

/// Kind 66, device → host: a password, sent once, which the host types only where a password goes
/// (SecretGate: the lock screen, a sheet of SystemPrompt's, or a focused secure text field, with macOS's
/// secure input on). Never logged, counted only as `in.secret`, never put on any clipboard.
public struct SecretText: Codable, Sendable, Equatable {
    public var text: String
    /// Press Return after it. Absent means true.
    public var enter: Bool?
    /// The kind of prompt the device answered. Absent for older devices.
    public var prompt: String?

    public static let maxCharacters = 256
    /// The least time between two, per connection.
    public static let minInterval = 1.0

    public init(text: String, enter: Bool = true, prompt: String? = nil) {
        self.prompt = prompt
        self.text = text
        self.enter = enter ? nil : false
    }

    public var pressesReturn: Bool { enter ?? true }
}

/// Kind 67, device → host.
public struct PromptAction: Codable, Sendable, Equatable {
    public var action: String?
    public init(action: String = "usePassword") { self.action = action }
}
