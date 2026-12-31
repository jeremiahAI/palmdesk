import Foundation
import StreamProtocol
import UniformTypeIdentifiers

/// One transfer as this Mac shows it (Palmdesk.app's card under the menu bar): what it is, how far it is, and how it
/// ended. FileHub makes these on its queue; names and places stay on this Mac's screen and never go to the log.
package struct FileActivity: Equatable, Sendable, Identifiable {
    package enum Phase: Equatable, Sendable {
        /// Offered to a device whose person has not answered yet.
        case waiting
        case moving
        case done
        /// `byPeer`: the device ended it.
        case stopped(String, byPeer: Bool)
    }

    /// Which transfer: the way it goes, its device's connection and its number.
    package struct ID: Hashable, Sendable {
        package let connection: ObjectIdentifier
        package let transfer: UInt32
        package let toDevice: Bool

        package init(connection: ObjectIdentifier, transfer: UInt32, toDevice: Bool) {
            self.connection = connection; self.transfer = transfer; self.toDevice = toDevice
        }
    }

    package let id: ID
    package var device: String
    package var names: [String]
    package var total: UInt64
    package var moved: UInt64 = 0
    /// How many files are whole at the other end.
    package var arrived = 0
    package var phase: Phase
    /// Where received files are kept: the folder's own name.
    package var folder = FilesCopy.defaultPlace
    /// The files kept on this Mac, in order.
    package var saved: [URL] = []
    /// Copies of the first few for the card's pictures: reading a kept file would have macOS ask about Downloads.
    /// The card deletes them.
    package var previews: [URL] = []

    package init(id: ID, device: String, names: [String], total: UInt64, phase: Phase) {
        self.id = id; self.device = Self.short(device); self.names = names; self.total = total; self.phase = phase
    }

    /// "Galaxy Tab S11 Ultra (SM-X930)" without its model number.
    private static func short(_ name: String) -> String {
        guard let model = name.range(of: #" \([A-Z0-9]+-[A-Z0-9-]+\)$"#, options: .regularExpression), model.lowerBound != name.startIndex else { return name }
        return String(name[..<model.lowerBound])
    }

    package var isOver: Bool {
        switch phase {
        case .waiting, .moving: return false
        case .done, .stopped: return true
        }
    }

    /// How far, 0 to 1; nil while the device has not answered.
    package var fraction: Double? {
        switch phase {
        case .waiting: return nil
        case .done: return 1
        case .moving, .stopped: return total == 0 ? 0 : min(1, Double(moved) / Double(total))
        }
    }
}

/// The card's words (docs/files-plan.md §10): a title and one short line, or two (a line break) where one file has the title
/// to itself.
package enum FileActivityCopy {
    package enum Tone: Equatable, Sendable { case progress, good, warning, quiet }
    package enum Button: Equatable, Sendable { case showInFinder, chooseFolder }

    package struct Card: Equatable, Sendable {
        package var title: String
        package var detail: String
        package var tone: Tone
        package var button: Button?
    }

    /// "8 photos", "2 videos", "3 files"; one file by its name.
    package static func what(_ names: [String]) -> String {
        names.count == 1 ? names[0] : counted(names)
    }

    /// As `what`, but never a name: "8 photos", "the photo".
    private static func noun(_ names: [String]) -> String {
        let types = names.map { UTType(filenameExtension: ($0 as NSString).pathExtension) }
        let one = names.count == 1
        if !names.isEmpty, types.allSatisfy({ $0?.conforms(to: .image) == true }) { return one ? "photo" : "photos" }
        if !names.isEmpty, types.allSatisfy({ $0?.conforms(to: .movie) == true }) { return one ? "video" : "videos" }
        return one ? "file" : "files"
    }

    private static func counted(_ names: [String]) -> String { "\(names.count) \(noun(names))" }

    /// "62% · 11 MB of 18 MB".
    package static func progress(_ a: FileActivity) -> String {
        "\(Int(((a.fraction ?? 0) * 100).rounded(.down)))% · \(FilesCopy.size(a.moved)) of \(FilesCopy.size(a.total))"
    }

    /// "3 of 8 photos arrived", for a transfer that stopped.
    package static func arrived(_ a: FileActivity) -> String {
        if a.names.count == 1 { return "The \(noun(a.names)) didn’t arrive" }
        if a.arrived == 0 { return "None of the \(counted(a.names)) arrived" }
        return "\(a.arrived) of \(counted(a.names)) arrived"
    }

    /// The card, or nil for an end nobody needs to hear of (a pick with nothing chosen).
    package static func card(_ a: FileActivity) -> Card? {
        let out = a.id.toDevice
        let one = a.names.count == 1
        switch a.phase {
        case .waiting:
            return Card(title: "Waiting for \(a.device)", detail: one ? "Accept the \(noun(a.names)) there" : "Accept the \(counted(a.names)) there", tone: .progress)
        case .moving:
            // One file's name has the title to itself: a long one would crowd out whose it is.
            if one { return Card(title: a.names[0], detail: "\(out ? "To" : "From") \(a.device)\n\(progress(a))", tone: .progress) }
            return Card(title: out ? "Sending \(what(a.names)) to \(a.device)" : "\(what(a.names)) from \(a.device)", detail: progress(a), tone: .progress)
        case .done:
            if out { return Card(title: "\(what(a.names)) sent", detail: "On \(a.device)", tone: .good) }
            return one ? Card(title: what(a.names), detail: "From \(a.device)\nSaved in \(a.folder)", tone: .good, button: .showInFinder)
                       : Card(title: "\(what(a.names)) from \(a.device)", detail: "Saved in \(a.folder)", tone: .good, button: .showInFinder)
        case .stopped(let reason, let byPeer):
            return stopped(a, FileReason(rawValue: reason), byPeer: byPeer, out: out, one: one)
        }
    }

    private static func stopped(_ a: FileActivity, _ reason: FileReason?, byPeer: Bool, out: Bool, one: Bool) -> Card? {
        func warn(_ title: String, _ detail: String, _ button: Button? = nil) -> Card { Card(title: title, detail: detail, tone: .warning, button: button) }
        // What arrived can still be opened from the card.
        let show: Button? = a.saved.isEmpty ? nil : .showInFinder
        switch reason {
        case .nothingChosen: return nil
        case .cancelled: return Card(title: byPeer ? "\(a.device) cancelled" : "Cancelled", detail: arrived(a), tone: .quiet, button: show)
        case .declined: return Card(title: "\(a.device) declined", detail: "Nothing was sent", tone: .quiet)
        case .noAnswer: return warn("No answer from \(a.device)", "Nothing was sent")
        case .lost: return warn("\(a.device) disconnected", arrived(a), show)
        case .background: return warn("Palmstation closed on \(a.device)", arrived(a), show)
        case .locked: return warn("Stopped when this Mac locked", arrived(a), show)
        case .off: return byPeer ? warn("\(a.device) isn’t taking files", "Nothing was sent") : warn("File sharing was turned off", arrived(a), show)
        case .noRoom:
            let size = FilesCopy.size(a.total)
            return out ? warn("\(a.device) is out of space", "The \(one ? noun(a.names) : counted(a.names)) \(one ? "needs" : "need") \(size)")
                       : warn("Not enough space for \(one ? "a \(noun(a.names))" : counted(a.names))", "\(one ? "It needs" : "They need") \(size)")
        case .cantSave:
            return out ? warn("\(a.device) couldn’t save the \(noun(a.names))", arrived(a))
                       : warn("Couldn’t save to “\(a.folder)”", "Choose another folder for received files", .chooseFolder)
        case .cantRead: return out && !byPeer ? warn("Couldn’t read the \(noun(a.names))", arrived(a)) : warn("\(a.device) couldn’t read the \(noun(a.names))", arrived(a), show)
        case .tooMany: return warn("Too many files", "Send up to \(FilePolicy.maxFiles) at a time")
        case .tooBig: return warn("That’s too much at once", "Send up to \(FilePolicy.maxBytes / 1_000_000_000) GB at a time")
        case .busy: return warn("One transfer at a time", "Send these when this one is done")
        case .notPaired: return warn("\(a.device) isn’t paired", "Pair it with this Mac to share files")
        case .stalled, .damaged, .rate, nil: return warn("The transfer stopped", arrived(a), show)
        }
    }
}
