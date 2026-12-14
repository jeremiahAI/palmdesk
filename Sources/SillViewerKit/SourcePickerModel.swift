import Foundation
import StreamProtocol

/// What the source picker shows and how its keys move, from plain values (no views), so the Mac viewer and its
/// tests read the same rules. Top to bottom: the Desktop, one section per app with open windows (the shown app
/// first, then the host's order), then the installed apps to open, shown only while filtering or after All apps.
/// The Windows viewer keeps the same rules in its own `source_picker.rs`.
struct SourcePickerModel: Equatable {
    enum Item: Hashable {
        case desktop
        case window(UInt32)
        case app(String)
    }
    struct Section: Equatable, Identifiable {
        /// The app's bundle ID for an app's windows; "" for the Desktop's row, "apps" for the apps to open.
        let id: String
        let title: String
        let items: [Item]
    }
    let sections: [Section]

    static let desktopID = ""
    static let appsID = "apps"

    /// `filter` keeps the windows whose title or app name contains it (case and diacritics ignored) and the
    /// installed apps whose name does; the Desktop stays while the filter is empty or "desktop" matches it.
    /// A locked host lists nothing but the Desktop. Apps already open are not offered again.
    init(windows: [WindowInfo], apps: [AppInfo], active: StreamSource, filter: String, showAllApps: Bool, locked: Bool) {
        let needle = filter.trimmingCharacters(in: .whitespacesAndNewlines)
        func matches(_ text: String) -> Bool {
            needle.isEmpty || text.range(of: needle, options: [.caseInsensitive, .diacriticInsensitive]) != nil
        }
        var sections: [Section] = []
        if matches("Desktop") { sections.append(Section(id: Self.desktopID, title: "Desktop", items: [.desktop])) }
        guard !locked else { self.sections = sections; return }
        var order: [String] = []
        var byApp: [String: (name: String, windows: [UInt32])] = [:]
        for window in windows where matches(window.title) || matches(window.appName) {
            let key = Self.group(window)
            if byApp[key] == nil { order.append(key); byApp[key] = (window.appName, []) }
            byApp[key]?.windows.append(window.id)
        }
        if case .window(let id) = active, let shown = windows.first(where: { $0.id == id }).map(Self.group),
           let at = order.firstIndex(of: shown) {
            order.insert(order.remove(at: at), at: 0)
        }
        for bundleID in order {
            guard let app = byApp[bundleID] else { continue }
            sections.append(Section(id: bundleID, title: app.name, items: app.windows.map { .window($0) }))
        }
        if showAllApps || !needle.isEmpty {
            let open = Set(windows.map(\.bundleID))
            let closed = apps.filter { !open.contains($0.bundleID) && matches($0.name) }
                .sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
            if !closed.isEmpty { sections.append(Section(id: Self.appsID, title: "Open an App", items: closed.map { .app($0.bundleID) })) }
        }
        self.sections = sections
    }

    var items: [Item] { sections.flatMap(\.items) }

    /// The section a window goes in: its app's bundle ID, or its app's name when the host sent no bundle ID,
    /// so two such apps never share one (nor the Desktop's "").
    static func group(_ window: WindowInfo) -> String {
        window.bundleID.isEmpty ? "name:\(window.appName)" : window.bundleID
    }

    /// The tile the keys start on: the shown source if it is listed, else the first.
    func start(active: StreamSource) -> Item? {
        let shown: Item? = switch active {
        case .desktop: .desktop
        case .window(let id): .window(id)
        default: nil
        }
        if let shown, items.contains(shown) { return shown }
        return items.first
    }

    enum Move { case left, right, up, down, first, last }

    /// The tile a key moves to, in a grid of `columns` per row where every section starts a row. Left and right
    /// run through the list in reading order; up and down go to the row above or below, at the same column or
    /// the row's last tile when it is shorter. Nothing moves past either end.
    func move(_ from: Item?, _ move: Move, columns: Int) -> Item? {
        let columns = max(1, columns)
        let all = items
        guard !all.isEmpty else { return nil }
        guard let from, let index = all.firstIndex(of: from) else { return all.first }
        switch move {
        case .first: return all.first
        case .last: return all.last
        case .left: return all[max(0, index - 1)]
        case .right: return all[min(all.count - 1, index + 1)]
        case .up, .down:
            var rows: [[Item]] = []
            for section in sections {
                stride(from: 0, to: section.items.count, by: columns).forEach {
                    rows.append(Array(section.items[$0..<min($0 + columns, section.items.count)]))
                }
            }
            guard let row = rows.firstIndex(where: { $0.contains(from) }),
                  let column = rows[row].firstIndex(of: from) else { return from }
            let target = move == .up ? row - 1 : row + 1
            guard rows.indices.contains(target) else { return from }
            return rows[target][min(column, rows[target].count - 1)]
        }
    }

    /// How many tiles of `minimum` wide fit across `width` with `spacing` between them.
    static func columns(width: Double, minimum: Double, spacing: Double) -> Int {
        max(1, Int((width + spacing) / (minimum + spacing)))
    }

    /// The toolbar's label for what is shown: "Desktop", "Display 2 of 3", or the window's app and title.
    static func label(active: StreamSource, windows: [WindowInfo], displays: Int?, display: Int?) -> String {
        switch active {
        case .desktop:
            if let displays, displays > 1, let display { return "Display \(display) of \(displays)" }
            return "Desktop"
        case .window(let id):
            guard let window = windows.first(where: { $0.id == id }) else { return "Source" }
            return window.title.isEmpty ? window.appName : "\(window.appName) \u{2014} \(window.title)"
        default:
            return "Source"
        }
    }

    /// Capture Keyboard while the picker is open: paused when it opens, put back when it closes, unless it was
    /// changed by hand in between (that choice stays).
    struct CapturePause: Equatable {
        private var saved = false
        mutating func opened(capture: Bool) { saved = capture }
        mutating func changedByHand() { saved = false }
        /// Whether to turn Capture Keyboard back on.
        mutating func closed() -> Bool { defer { saved = false }; return saved }
    }

    /// VoiceOver's words for a tile, as the phones say them ("Safari window: Inbox, showing now").
    static func spoken(_ window: WindowInfo, showing: Bool) -> String {
        "\(window.appName) window: \(window.title.isEmpty ? "Untitled" : window.title)" + (showing ? ", showing now" : "")
    }
}
