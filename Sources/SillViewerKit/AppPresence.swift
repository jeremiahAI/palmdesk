import Foundation

/// Palmdesk.app as a full app (a Dock icon, ⌘-Tab, the Connect window on launch) or, with Settings ›
/// General's "Show in Dock" off, as the menu bar app it was before: what each launch and each closed
/// window does. Pure, so it is tested (AppPresenceTests); the app delegate and ViewerWindows act on it.
public enum AppPresence {
    /// UserDefaults key of "Show in Dock". Never saved until the user changes it, so every install
    /// gets the default, `true`.
    public static let showInDockKey = "showInDock"
    /// `SILL_TEST_LOGIN_LAUNCH=1`: TEST ONLY, the launch counts as a login launch (no logout needed).
    public static let testLoginLaunchVariable = "SILL_TEST_LOGIN_LAUNCH"

    /// "Show in Dock" from what UserDefaults holds: on unless the user turned it off. A launch
    /// argument (`-showInDock 0`) arrives as a string, read as UserDefaults.bool reads one.
    public static func showsInDock(saved: Any?) -> Bool {
        switch saved {
        case let flag as Bool: return flag
        case let number as NSNumber: return number.boolValue
        case let text as String:
            switch text.lowercased() {
            case "0", "no", "false", "off": return false
            default: return true
            }
        default: return true
        }
    }

    /// The launch's open-application Apple event says the login window started this app: Launch at
    /// login (SMAppService.mainApp), or "Reopen windows when logging back in". `eventID` and
    /// `launchedAs` are the event's ID and its keyAEPropData enum, nil when the launch had no event.
    public static func isLoginLaunch(eventID: UInt32?, launchedAs: UInt32?, environment: [String: String] = [:]) -> Bool {
        if environment[testLoginLaunchVariable] == "1" { return true }
        guard eventID == openApplicationEvent, let launchedAs else { return false }
        return launchedAs == launchedAsLoginItem || launchedAs == launchedAsServiceItem
    }

    /// Whether this launch opens the Connect window. Not at login (it only starts hosting), not for
    /// the new copy an update starts (another Sill was still running), not with Show in Dock off (the
    /// menu bar app showed nothing at launch); `--show-devices` always does, for UI tests.
    public static func launchShowsConnect(showInDock: Bool, loginLaunch: Bool, followsAnotherSill: Bool,
                                          arguments: [String]) -> Bool {
        if arguments.contains("--show-devices") { return true }
        return showInDock && !loginLaunch && !followsAnotherSill
    }

    /// A Dock icon (`.regular`) or none (`.accessory`): always with Show in Dock on, otherwise only
    /// while a viewer window is open, as before.
    public static func wantsDockIcon(showInDock: Bool, viewerWindowsOpen: Bool) -> Bool {
        showInDock || viewerWindowsOpen
    }

    /// Opening Sill again while it runs (Dock icon, Finder, `open`): Connect with Show in Dock on,
    /// Settings with it off (the way back when the menu bar has no room for the status item).
    public enum Reopen: Equatable { case connect, settings }
    public static func reopen(showInDock: Bool) -> Reopen { showInDock ? .connect : .settings }

    // kAEOpenApplication 'oapp', keyAELaunchedAsLogInItem 'lgit', keyAELaunchedAsServiceItem 'svit'.
    static let openApplicationEvent: UInt32 = fourCC("oapp")
    static let launchedAsLoginItem: UInt32 = fourCC("lgit")
    static let launchedAsServiceItem: UInt32 = fourCC("svit")
    static func fourCC(_ s: String) -> UInt32 { s.utf8.reduce(0) { $0 << 8 | UInt32($1) } }
}
