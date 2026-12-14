import AppKit
@_spi(iOSApp) import SillClientCore

/// The host's menus as AppKit menus (kinds 24, 25 and 27; MacMenuState): the streamed app's menu bar, the
/// Desktop's frontmost app on a Mac host, the streamed window's on a PC. One builder for the stream toolbar's
/// Menus pull-down (HostMenusButton) and the menu bar's host menu (ViewerWindows.fillHostMenus), as the iPad's bar
/// and its Menus button share MacMenuElements.
///
/// Each submenu is filled as it opens (`menuNeedsUpdate`): "Loading…" while the host is asked, then its rows,
/// replaced in the open menu. A menu is asked for afresh at every opening, so a check mark or a dimmed item is the
/// app's state now. The host's shortcut is only drawn, right-aligned after the title, never a key equivalent: ⌘S in the
/// stream goes to the host as a key, not through this menu. Main thread.
@MainActor final class HostMenus: NSObject, NSMenuDelegate {
    private weak var client: SillClient?
    /// What each submenu shows when it opens: a menu of the top level (asked by its title, MacMenuState rule 11), or a
    /// submenu row of a fetched menu (asked in its row's version).
    private enum Source { case top(id: String, title: String, version: Int), row(MacMenuState.Row) }
    /// A submenu with what it shows, kept by the menu itself (gone with it), and the opening its answer is for.
    private final class SourceMenu: NSMenu {
        let source: Source
        /// Counts openings and closings: an answer for an earlier one (the menu closed, or opened again before it
        /// came) changes nothing.
        var opening = 0
        init(_ title: String, _ source: Source) { self.source = source; super.init(title: title) }
        required init(coder: NSCoder) { fatalError("init(coder:) is unsupported") }
    }

    init(client: SillClient) { self.client = client }

    /// The host app's name for the toolbar button and the bar menu; nil when the host sent no menus (an older host,
    /// a PC's Desktop, Sill frontmost on a Mac): neither shows.
    static func title(_ top: MacMenuState.Top) -> String? {
        guard top.version != nil, !top.menus.isEmpty || top.note != nil else { return nil }
        let app = top.app?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return app.isEmpty ? "Menus" : app
    }

    /// `menu` becomes the top level: one item per host menu, each with a submenu filled when it opens; the host's
    /// note (a window with no menu, the host locked, the app not answering) first, dimmed.
    func fill(_ menu: NSMenu) {
        menu.removeAllItems()
        menu.autoenablesItems = false
        guard let top = client?.state.hostMenus, let version = top.version else {
            menu.addItem(Self.words(MacMenuState.notConnected))
            return
        }
        if let note = top.note {
            menu.addItem(Self.words(note))
            if !top.menus.isEmpty { menu.addItem(.separator()) }
        }
        for row in top.menus {
            guard let id = row.id else { continue }
            let item = NSMenuItem(title: row.title, action: nil, keyEquivalent: "")
            // A stale top level (the app not answering) or a dimmed host menu cannot open: a dimmed row.
            item.isEnabled = row.enabled && !top.stale
            if item.isEnabled { item.submenu = submenu(row.title, .top(id: id, title: row.title, version: version)) }
            menu.addItem(item)
        }
        if menu.items.isEmpty { menu.addItem(Self.words("No Menus")) }
    }

    private func submenu(_ title: String, _ source: Source) -> NSMenu {
        let sub = SourceMenu(title, source)
        sub.autoenablesItems = false
        sub.delegate = self
        sub.addItem(Self.words("Loading\u{2026}"))
        return sub
    }

    /// The host's menus have no key equivalents here: AppKit must not open (and ask the host for) every submenu at
    /// each keystroke it looks for one.
    func menuHasKeyEquivalent(_ menu: NSMenu, for event: NSEvent, target: AutoreleasingUnsafeMutablePointer<AnyObject?>,
                              action: UnsafeMutablePointer<Selector?>) -> Bool { false }

    func menuDidClose(_ menu: NSMenu) { (menu as? SourceMenu)?.opening += 1 }

    func menuNeedsUpdate(_ menu: NSMenu) {
        guard let menu = menu as? SourceMenu else { return }
        menu.opening += 1
        let opening = menu.opening
        menu.removeAllItems()
        menu.addItem(Self.words("Loading\u{2026}"))
        guard let client else { show(.message(MacMenuState.notConnected), in: menu); return }
        let done: (MacMenuState.Content) -> Void = { [weak self, weak menu] content in
            guard let self, let menu, menu.opening == opening else { return }
            self.show(content, in: menu)
        }
        switch menu.source {
        case .top(let id, let title, let version): client.fetchTopMenu(id: id, title: title, builtVersion: version, completion: done)
        case .row(let row): client.fetchMenu(row, completion: done)
        }
    }

    /// A settled fetch for the menu's opening now: its rows, in the open menu (AppKit redraws it).
    private func show(_ content: MacMenuState.Content, in menu: NSMenu) {
        menu.removeAllItems()
        switch content {
        case .message(let text):
            menu.addItem(Self.words(text))
        case .sections(let sections, _):
            // One tab stop for the whole menu, so the shortcuts line up whatever each title's width.
            let tab = Self.tabStop(sections.joined().filter { $0.key?.isEmpty == false }.map(\.title))
            for (index, section) in sections.enumerated() {
                if index > 0 { menu.addItem(.separator()) }
                for row in section { menu.addItem(item(row, tab: tab)) }
            }
            if menu.items.isEmpty { menu.addItem(Self.words("No Items")) }
        }
    }

    private func item(_ row: MacMenuState.Row, tab: CGFloat) -> NSMenuItem {
        switch row.kind {
        case .note:
            return Self.words(row.title)
        case .submenu:
            let item = NSMenuItem(title: row.title, action: nil, keyEquivalent: "")
            item.isEnabled = row.enabled && row.id != nil
            if item.isEnabled { item.submenu = submenu(row.title, .row(row)) }
            return item
        case .item:
            let item = NSMenuItem(title: row.title, action: #selector(choose(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = RowBox(row)
            item.isEnabled = row.enabled
            switch row.mark {
            case .off: item.state = .off
            case .on: item.state = .on
            case .mixed: item.state = .mixed
            }
            if let key = row.key, !key.isEmpty { item.attributedTitle = Self.titled(row.title, key: key, tab: tab) }
            return item
        }
    }

    @objc private func choose(_ sender: NSMenuItem) {
        guard let row = (sender.representedObject as? RowBox)?.row else { return }
        client?.pressMenuItem(row)
    }

    private final class RowBox: NSObject {
        let row: MacMenuState.Row
        init(_ row: MacMenuState.Row) { self.row = row }
    }

    /// Words in a menu: dimmed, never chosen.
    static func words(_ text: String) -> NSMenuItem {
        let item = NSMenuItem(title: text, action: nil, keyEquivalent: "")
        item.isEnabled = false
        return item
    }

    /// The right tab stop for a menu whose rows with shortcuts have these titles: past the widest, at least 220.
    static func tabStop(_ titles: [String]) -> CGFloat {
        let font = NSFont.menuFont(ofSize: 0)
        let widest = titles.map { ($0 as NSString).size(withAttributes: [.font: font]).width }.max() ?? 0
        return max(220, widest + 120)
    }

    /// The title with the host's shortcut drawn at the right, in the menu's own font and the secondary color, as
    /// AppKit draws a key equivalent.
    static func titled(_ title: String, key: String, tab: CGFloat) -> NSAttributedString {
        let font = NSFont.menuFont(ofSize: 0)
        let style = NSMutableParagraphStyle()
        style.tabStops = [NSTextTab(textAlignment: .right, location: tab)]
        let out = NSMutableAttributedString(string: title, attributes: [.font: font, .paragraphStyle: style])
        out.append(NSAttributedString(string: "\t" + key, attributes: [.font: font, .paragraphStyle: style,
                                                                     .foregroundColor: NSColor.secondaryLabelColor]))
        return out
    }
}
