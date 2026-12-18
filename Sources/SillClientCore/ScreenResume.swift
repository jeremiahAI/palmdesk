import Foundation
import StreamProtocol

/// What the screen showed when a session ended by itself, and how the next session to that Mac shows it
/// again. Pure; `Tests/checks/screen-resume`.
///
/// The case it answers: a phone or iPad in full screen on one Mac window (Claude, say) goes to the
/// background. iOS suspends Sill, the Mac takes no frame from it for `Backlog.deadAfter` (4 s) and drops
/// it, and with no device left it stops the stream (`select(.none)`, the window going home). Back in Sill
/// the reconnect makes a new session, whose first list says nothing streams, and the device used to ask
/// for the Desktop (DiscoveryPolicy.autoDesktop) with the controls shown: the person came back to the
/// whole Mac in a smaller picture instead of the app they left. The same happens after any loss of the
/// link, and after iOS ends Sill in the background and it is opened again.
///
/// So the session's end keeps what it streamed (`Memory`): the window by its ID, which macOS keeps for
/// the window's life, with its app and title for a window the Mac lists under a new ID (the app
/// relaunched, or the Mac's Sill did); the Desktop; and whether the controls were hidden. The next
/// session to the same Mac picks it on its first list when nothing streams there (`plan`), and the
/// controls hide again once it streams. A window that is gone falls back to another window of the same
/// app with the same title, then to the app's only window, then to the Desktop the device would have
/// asked for anyway, with the controls shown. A Disconnect the person chose forgets it, and so does
/// `keepFor` without a session.
public enum ScreenResume {
    /// How long a memory lasts without a session: a return the next morning still finds the app; one a
    /// week on starts on the Desktop, as a fresh connection does.
    public static let keepFor: TimeInterval = 12 * 60 * 60

    /// Where the memory is kept, so it outlives the app (UserDefaults, this device's own).
    public static let defaultsKey = "Sill.screenResume"

    /// What streamed.
    public enum Source: Codable, Equatable, Sendable {
        case desktop
        case window(id: UInt32, bundleID: String, title: String)
    }

    /// One session's screen at its end.
    public struct Memory: Codable, Equatable, Sendable {
        /// The Mac: its saved ID when the session knew it, and the name it gave in its window list.
        public var macID: String?
        public var macName: String
        public var source: Source
        /// The controls were hidden (full screen) while it streamed.
        public var fullScreen: Bool
        /// When the session ended (seconds since 1970).
        public var endedAt: TimeInterval

        public init(macID: String?, macName: String, source: Source, fullScreen: Bool, endedAt: TimeInterval) {
            self.macID = macID; self.macName = macName; self.source = source; self.fullScreen = fullScreen
            self.endedAt = endedAt
        }
    }

    /// What the next session does on its first list.
    public struct Plan: Equatable {
        /// Asked for when nothing streams on that Mac; nil: the device's usual start (the Desktop).
        public var pick: StreamSource?
        /// The controls hide once this streams; nil: they stay shown.
        public var fullScreenFor: StreamSource?

        public init(pick: StreamSource?, fullScreenFor: StreamSource?) {
            self.pick = pick; self.fullScreenFor = fullScreenFor
        }
    }

    /// Whether a memory is of this Mac: the same saved ID when both know one (a session learns it from the
    /// Mac's verified kind 18, which may come after its first list), else the same name, never an empty one.
    public static func sameMac(_ memory: Memory, macID: String?, macName: String) -> Bool {
        if let a = memory.macID, let b = macID, !a.isEmpty, !b.isEmpty { return a == b }
        return !macName.isEmpty && memory.macName == macName
    }

    /// A session with the Mac `macID`/`macName` ends with `active` streaming: what is kept. Nothing
    /// streaming, or no name to tell the Mac by, keeps nothing (`nil`), and the memory before it is dropped
    /// too: what the person last saw was no source at all. A window must be on the session's list, which
    /// names its app.
    public static func remember(macID: String?, macName: String, active: StreamSource, windows: [WindowInfo],
                                fullScreen: Bool, now: TimeInterval) -> Memory? {
        guard !macName.isEmpty || !(macID ?? "").isEmpty else { return nil }
        switch active {
        case .none:
            return nil
        case .desktop:
            return Memory(macID: macID, macName: macName, source: .desktop, fullScreen: fullScreen, endedAt: now)
        case .window(let id):
            guard let w = windows.first(where: { $0.id == id }) else { return nil }
            return Memory(macID: macID, macName: macName, source: .window(id: id, bundleID: w.bundleID, title: w.title),
                          fullScreen: fullScreen, endedAt: now)
        }
    }

    /// The first list of a session to the Mac `macID`/`macName`: what to pick and when the controls hide. A
    /// memory of another Mac, or one older than `keepFor` (or from the future: a clock set back), plans
    /// nothing. `active` is what the Mac already streams (another device's pick): it is left as it is, and
    /// the controls hide only if it is what was remembered.
    public static func plan(_ memory: Memory?, macID: String?, macName: String, windows: [WindowInfo],
                            active: StreamSource, now: TimeInterval) -> Plan {
        let nothing = Plan(pick: nil, fullScreenFor: nil)
        guard let memory, sameMac(memory, macID: macID, macName: macName) else { return nothing }
        guard !expired(memory, now: now) else { return nothing }
        let found: StreamSource?
        switch memory.source {
        case .desktop:
            found = .desktop
        case .window(let id, let bundleID, let title):
            found = match(id: id, bundleID: bundleID, title: title, in: windows).map { .window($0) }
        }
        guard let found else { return nothing }
        if active != .none {
            return Plan(pick: nil, fullScreenFor: memory.fullScreen && active == found ? found : nil)
        }
        return Plan(pick: found, fullScreenFor: memory.fullScreen ? found : nil)
    }

    /// Older than `keepFor`, or from the future (a clock set back): it plans nothing, and the device drops it
    /// rather than keep a window's title it will never use.
    public static func expired(_ memory: Memory, now: TimeInterval) -> Bool {
        let age = now - memory.endedAt
        return age < 0 || age > keepFor
    }

    /// What is kept once a session with the Mac `macID`/`macName` ends and `remember` gave `ended`: that, or
    /// with nothing of its own, no memory of this Mac, while one of another Mac stays (the Mac viewer's
    /// windows share the one memory: a window's session to one Mac does not wipe another's).
    public static func kept(_ stored: Memory?, ended: Memory?, macID: String?, macName: String) -> Memory? {
        if let ended { return ended }
        guard let stored, !sameMac(stored, macID: macID, macName: macName) else { return nil }
        return stored
    }

    /// A Disconnect the person chose from the Mac `macID`/`macName`: its memory goes, another Mac's stays. One
    /// from no Mac it can name (a Disconnect while the link was being found again) forgets all of it.
    public static func forget(_ stored: Memory?, macID: String?, macName: String) -> Memory? {
        guard !macName.isEmpty || !(macID ?? "").isEmpty else { return nil }
        guard let stored, !sameMac(stored, macID: macID, macName: macName) else { return nil }
        return stored
    }

    /// The window to show again: the same ID of the same app; else the app's window with the same title;
    /// else the app's only window. Nil: none of these (the window closed, or the app has several others).
    public static func match(id: UInt32, bundleID: String, title: String, in windows: [WindowInfo]) -> UInt32? {
        if let w = windows.first(where: { $0.id == id && $0.bundleID == bundleID }) { return w.id }
        let app = windows.filter { $0.bundleID == bundleID && !bundleID.isEmpty }
        if let w = app.first(where: { $0.title == title }) { return w.id }
        return app.count == 1 ? app[0].id : nil
    }

    /// The memory as UserDefaults keeps it, and back. An unreadable one is none.
    public static func encode(_ memory: Memory?) -> Data? {
        memory.flatMap { try? JSONEncoder().encode($0) }
    }

    public static func decode(_ data: Data?) -> Memory? {
        data.flatMap { try? JSONDecoder().decode(Memory.self, from: $0) }
    }
}
