import Foundation
import StreamProtocol

// Files to and from the host in the Mac viewer. The transfer itself is the phones' (DeviceFiles, StreamClient+Files,
// docs/files-plan.md): the same offer, chunks, acknowledgements and Get Files pick on the session's connection. What
// only a Mac viewer decides is here: files from a host go to Downloads, as a browser's or AirDrop's do, the chip under
// the stream toolbar says so in a Mac's words, and Show in Finder stands where the phones have Show and Save to Photos.

/// Where the Mac viewer keeps what a host sends, and its words for the chip. Pure but for `inbox`'s folders.
public enum ViewerFiles {
    /// ~/Downloads, or a test's own folder (`SILL_TEST_DOWNLOADS`, a scratch folder: a headless run never writes
    /// into the person's Downloads).
    public static var downloads: URL {
        if let dir = ProcessInfo.processInfo.environment["SILL_TEST_DOWNLOADS"], !dir.isEmpty {
            return URL(fileURLWithPath: dir, isDirectory: true)
        }
        return FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSHomeDirectory(), isDirectory: true).appendingPathComponent("Downloads", isDirectory: true)
    }

    /// Staged until whole and checked: Application Support/Palmdesk/Viewer Incoming, never the host's own staging (Palmdesk.app
    /// is a host too, and DeviceInbox clears its staging folder before each transfer).
    public static var staging: URL {
        if let dir = ProcessInfo.processInfo.environment["SILL_TEST_DOWNLOADS"], !dir.isEmpty {
            return URL(fileURLWithPath: dir, isDirectory: true).appendingPathComponent(".sill-incoming", isDirectory: true)
        }
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSHomeDirectory(), isDirectory: true).appendingPathComponent("Library/Application Support", isDirectory: true)
        return support.appendingPathComponent("Palmdesk/Viewer Incoming", isDirectory: true)
    }

    /// The word `done` tells the host, which its own Activity shows ("Saved in Downloads on ‹Mac›").
    public static let place = "Downloads"

    /// Each stream's own inbox, staged in its own folder under `staging`: several stream windows can receive at once,
    /// and an inbox clears its staging folder before each transfer. The first in a run clears what an earlier run left.
    @_spi(iOSApp) public static var inbox: DeviceInbox {
        _ = clearedLeftovers
        return DeviceInbox(staging: staging.appendingPathComponent(UUID().uuidString, isDirectory: true),
                           folder: { _ in downloads }, place: { _ in place })
    }
    private static let clearedLeftovers: Void = { try? FileManager.default.removeItem(at: staging) }()

    // MARK: The chip

    /// One button on the chip.
    public enum Button: Equatable { case cancel, accept, decline, showInFinder }

    /// What the chip under the toolbar shows: nil for nothing.
    public struct Chip: Equatable {
        public let title: String
        public let detail: String?
        /// The bar's share, 0 to 1, while bytes move; nil for none (waiting, or over).
        public let fraction: Double?
        /// A spinner instead of a bar: waiting for the host (its answer, its Open panel).
        public let waiting: Bool
        /// The triangle, in orange.
        public let warns: Bool
        /// Done: the check, in green.
        public let done: Bool
        public let buttons: [Button]
        /// Show in Finder's files: Downloads › each kept name.
        public let kept: [URL]
        /// Which transfer it is about, so a new one replaces the chip rather than animating into it.
        public let id: String
    }

    @_spi(iOSApp) public static func chip(out: OutgoingFiles?, incoming: IncomingFiles?, host: String) -> Chip? {
        switch DeviceFilesCopy.chip(out: out, incoming: incoming) {
        case .none: return nil
        case .outgoing:
            guard let o = out else { return nil }
            let running = !o.isOver
            var done = false
            if case .done = o.phase { done = true }
            let bytes: Bool
            switch o.phase { case .sending, .finishing: bytes = true; default: bytes = false }
            return Chip(title: DeviceFilesCopy.title(o, mac: host, device: "Mac"), detail: DeviceFilesCopy.detail(o, mac: host),
                        fraction: bytes ? o.fraction : nil, waiting: running && !bytes, warns: DeviceFilesCopy.warns(o), done: done,
                        buttons: running ? [.cancel] : [], kept: [], id: "out-\(o.serial)")
        case .incoming:
            guard let i = incoming else { return nil }
            var kept: [URL] = []
            var buttons: [Button] = []
            var title = DeviceFilesCopy.incomingTitle(i, mac: host, device: "Mac")
            var done = false
            switch i.phase {
            case .picking: title = "Choose files on \(host)"; buttons = [.cancel]
            case .asking: buttons = [.decline, .accept]
            case .receiving: buttons = [.cancel]
            case .done(let names):
                done = true
                title = names.count == 1 ? "“\(names[0])” from \(host) is in Downloads." : "\(names.count) files from \(host) are in Downloads."
                kept = names.map { downloadsFolder(i).appendingPathComponent($0) }
                buttons = [.showInFinder]
            case .stopped(let reason, let message, let byPeer, let name):
                title = incomingStopped(reason, message: message, byPeer: byPeer, name: name, names: i.names, host: host)
            }
            var receiving = false
            if case .receiving = i.phase { receiving = true }
            let detail: String? = {
                switch i.phase {
                case .picking: return "Waiting for \(host)…"
                case .asking: return "It goes to Downloads."
                default: return DeviceFilesCopy.incomingDetail(i)
                }
            }()
            return Chip(title: title, detail: detail, fraction: receiving ? i.fraction : nil, waiting: i.phase == .picking,
                        warns: DeviceFilesCopy.incomingWarns(i), done: done, buttons: buttons, kept: kept, id: "in-\(i.serial)")
        }
    }

    private static func downloadsFolder(_ i: IncomingFiles) -> URL { i.folder ?? downloads }

    /// The phones' words, but for this Mac's own: "this Mac", and a Mac never leaves the screen.
    static func incomingStopped(_ reason: String, message: String?, byPeer: Bool, name: String?, names: [String], host: String) -> String {
        DeviceFilesCopy.incomingStopped(reason, message: message, byPeer: byPeer, name: name, names: names, mac: host, device: "Mac")
    }

    // MARK: Drag and drop

    /// The drop target's line over the stream while files are dragged over it.
    public static func dropLine(host: String) -> String { "Drop to send to \(host)" }
}
