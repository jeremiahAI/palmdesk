import AppKit

/// The app menu, shown whenever Sill has a Dock icon (AppPresence). An accessory app (Show in Dock off) has no menu bar,
/// but AppKit still routes key equivalents through the main menu, so without this ⌘C, ⌘A, ⌘F,
/// ⌘W and ⌘Q would do nothing in the Settings and Log windows.
///
/// Sill, File, Edit, View, Stream, the host's menus (while a stream window is key), Hosting, Window and Help (the
/// one-window design, 2026-12-13). View's sections are ⌘1–3;
/// Stream's items work only while a stream window is key (AppDelegate.validateMenuItem); zoom has no ⌘+, ⌘- or ⌘0, which
/// belong to the remote screen (pinch zooms, a two-finger double tap fits). Hosting's and Stream › Source's submenus are
/// filled as they open (AppDelegate's NSMenuDelegate).
enum MainMenu {
    /// The submenus AppDelegate fills each time they open.
    enum Dynamic: Int { case source = 1, copyAddress, connectTo, hostMenus, gestures }
    /// The host's menus, after Stream: titled with the host app's name, shown only while a stream window is key and its
    /// host sent menus (AppDelegate.refreshHostMenu, HostMenus).
    static let hostMenusItem = NSUserInterfaceItemIdentifier("dev.palmdesk.hostMenus")

    @MainActor
    static func make(delegate: NSMenuDelegate) -> NSMenu {
        let main = NSMenu()

        let sill = submenu(in: main, title: "Palmstation")
        sill.addItem(withTitle: "About Palmstation", action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
        if UpdatePolicy.palmdeskUpdateChecksEnabled {
            sill.addItem(withTitle: "Check for Updates…", action: #selector(AppDelegate.checkForUpdates(_:)), keyEquivalent: "")
        }
        sill.addItem(.separator())
        sill.addItem(withTitle: "Settings…", action: #selector(AppDelegate.showSettings(_:)), keyEquivalent: ",")
        sill.addItem(.separator())
        let services = sill.addItem(withTitle: "Services", action: nil, keyEquivalent: "")
        services.submenu = NSMenu(title: "Services")
        NSApp.servicesMenu = services.submenu
        sill.addItem(.separator())
        sill.addItem(withTitle: "Hide Palmstation", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        sill.addItem(withTitle: "Hide Others", action: #selector(NSApplication.hideOtherApplications(_:)), keyEquivalent: "h")
            .keyEquivalentModifierMask = [.command, .option]
        sill.addItem(withTitle: "Show All", action: #selector(NSApplication.unhideAllApplications(_:)), keyEquivalent: "")
        sill.addItem(.separator())
        sill.addItem(withTitle: "Quit Palmstation", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")

        let file = submenu(in: main, title: "File")
        file.addItem(withTitle: "New Connection…", action: #selector(AppDelegate.newConnection(_:)), keyEquivalent: "n")
        file.addItem(withTitle: "Connect to Selected", action: #selector(AppDelegate.connectSelected(_:)), keyEquivalent: "o")
        dynamic(in: file, title: "Connect To", tag: .connectTo, delegate: delegate)
        file.addItem(.separator())
        file.addItem(withTitle: "Pair a Device…", action: #selector(AppDelegate.pairDevice(_:)), keyEquivalent: "P")
        file.addItem(.separator())
        file.addItem(withTitle: "Close Window", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        file.addItem(withTitle: "Disconnect", action: #selector(AppDelegate.disconnectViewer(_:)), keyEquivalent: "W")

        let edit = submenu(in: main, title: "Edit")
        edit.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
        edit.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "Z")
        edit.addItem(.separator())
        edit.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        edit.addItem(.separator())
        // ⌫ with nothing held, off while a text field types (AppDelegate.validateMenuItem), so search keeps it.
        let forget = edit.addItem(withTitle: "Forget Device…", action: #selector(AppDelegate.forgetSelected(_:)),
                                  keyEquivalent: String(UnicodeScalar(NSBackspaceCharacter)!))
        forget.keyEquivalentModifierMask = []
        edit.addItem(.separator())
        let findItem = edit.addItem(withTitle: "Find", action: nil, keyEquivalent: "")
        let find = NSMenu(title: "Find")
        // performFindPanelAction: with the NSFindPanelAction tags, which a text view with a find
        // bar (Activity's log) answers.
        let actions: [(String, String, NSFindPanelAction)] = [("Find…", "f", .showFindPanel), ("Find Next", "g", .next),
                                                              ("Find Previous", "G", .previous)]
        for (title, key, tag) in actions {
            let item = find.addItem(withTitle: title, action: #selector(NSTextView.performFindPanelAction(_:)), keyEquivalent: key)
            item.tag = Int(tag.rawValue)
        }
        findItem.submenu = find

        let view = submenu(in: main, title: "View")
        for section in MainSection.allCases {
            let item = view.addItem(withTitle: section.title, action: #selector(AppDelegate.showSection(_:)),
                                    keyEquivalent: section.key)
            item.tag = section.rawValue
        }
        view.addItem(.separator())
        view.addItem(withTitle: "as Icons", action: #selector(AppDelegate.showDevicesAsIcons(_:)), keyEquivalent: "")
        view.addItem(withTitle: "as List", action: #selector(AppDelegate.showDevicesAsList(_:)), keyEquivalent: "")
        view.addItem(withTitle: "Hide Sidebar", action: #selector(NSSplitViewController.toggleSidebar(_:)), keyEquivalent: "s")
            .keyEquivalentModifierMask = [.command, .control]
        view.addItem(withTitle: "Show Inspector", action: #selector(AppDelegate.toggleInspector(_:)), keyEquivalent: "i")
            .keyEquivalentModifierMask = [.command, .option]
        view.addItem(.separator())
        // No key equivalents: ⌘+, ⌘- and ⌘0 belong to the remote screen.
        view.addItem(withTitle: "Zoom In", action: #selector(AppDelegate.viewerZoomIn(_:)), keyEquivalent: "")
        view.addItem(withTitle: "Zoom Out", action: #selector(AppDelegate.viewerZoomOut(_:)), keyEquivalent: "")
        view.addItem(withTitle: "Zoom to Fit", action: #selector(AppDelegate.viewerZoomToFit(_:)), keyEquivalent: "")
        view.addItem(.separator())
        view.addItem(withTitle: "Enter Full Screen", action: #selector(NSWindow.toggleFullScreen(_:)), keyEquivalent: "f")
            .keyEquivalentModifierMask = [.command, .control]

        let stream = submenu(in: main, title: "Stream")
        dynamic(in: stream, title: "Source", tag: .source, delegate: delegate)
        // ⌃⌘K: ⌘K alone belongs to the remote screen (Slack, browsers, editors).
        stream.addItem(withTitle: "Choose Source\u{2026}", action: #selector(AppDelegate.toggleSourcePicker(_:)), keyEquivalent: "k")
            .keyEquivalentModifierMask = [.command, .control]
        stream.addItem(withTitle: "Exact Keys", action: #selector(AppDelegate.toggleExactKeys(_:)), keyEquivalent: "")
        stream.addItem(withTitle: "Capture Keyboard", action: #selector(AppDelegate.toggleCaptureKeyboard(_:)), keyEquivalent: "")
        // Mission Control, Spaces and the rest, on the host (ViewerGestures), and this Mac's trackpad's switch.
        dynamic(in: stream, title: "Gestures", tag: .gestures, delegate: delegate)
        stream.addItem(.separator())
        // The host's sound: this window's Mute, and the host's own Send Audio (for every device).
        stream.addItem(withTitle: "Mute", action: #selector(AppDelegate.toggleMute(_:)), keyEquivalent: "m")
            .keyEquivalentModifierMask = [.command, .shift]   // not ⌥⌘M: that is Minimize All
        stream.addItem(withTitle: "Host Sends Audio", action: #selector(AppDelegate.toggleHostSendsAudio(_:)), keyEquivalent: "")
        stream.addItem(.separator())
        // The host's stream settings, as a phone's Settings panel sets them (the toolbar's popover). No key
        // equivalent: ⌘-keys belong to the remote screen.
        stream.addItem(withTitle: "Stream Settings…", action: #selector(AppDelegate.toggleStreamSettings(_:)), keyEquivalent: "")
        stream.addItem(.separator())
        // The clipboard, for every host: on unless turned off, images off unless turned on (the phones' switches).
        stream.addItem(withTitle: "Share Clipboard", action: #selector(AppDelegate.toggleShareClipboard(_:)), keyEquivalent: "")
        stream.addItem(withTitle: "Include Images", action: #selector(AppDelegate.toggleIncludeImages(_:)), keyEquivalent: "")
            .indentationLevel = 1
        stream.addItem(.separator())
        // A drawing tablet's pen, for every host: off unless turned on (the phones' Pencil Pressure and Tilt).
        stream.addItem(withTitle: "Pen Pressure and Tilt", action: #selector(AppDelegate.togglePenPressure(_:)), keyEquivalent: "")
        stream.addItem(.separator())
        // Files to and from the host (ViewerFiles): no key equivalents, ⌘O and the like belong to the remote screen.
        stream.addItem(withTitle: "Send Files…", action: #selector(AppDelegate.viewerSendFiles(_:)), keyEquivalent: "")
        stream.addItem(withTitle: "Get Files…", action: #selector(AppDelegate.viewerGetFiles(_:)), keyEquivalent: "")
        stream.addItem(.separator())
        stream.addItem(withTitle: "Disconnect", action: #selector(AppDelegate.disconnectViewer(_:)), keyEquivalent: "")

        let hostItem = main.addItem(withTitle: "Menus", action: nil, keyEquivalent: "")
        hostItem.identifier = hostMenusItem
        hostItem.isHidden = true
        let hostMenus = NSMenu(title: "Menus")
        hostMenus.delegate = delegate
        hostMenus.identifier = NSUserInterfaceItemIdentifier("dev.palmdesk.dynamic.\(Dynamic.hostMenus.rawValue)")
        hostItem.submenu = hostMenus

        let hosting = submenu(in: main, title: "Hosting")
        hosting.addItem(withTitle: "Remote Access", action: #selector(AppDelegate.toggleRemoteAccess(_:)), keyEquivalent: "")
        dynamic(in: hosting, title: "Copy Address", tag: .copyAddress, delegate: delegate)
        hosting.addItem(withTitle: "Send Audio", action: #selector(AppDelegate.toggleSendAudio(_:)), keyEquivalent: "")
        hosting.addItem(withTitle: "Direct Wireless Connection", action: #selector(AppDelegate.toggleDirectWireless(_:)), keyEquivalent: "")
        hosting.addItem(.separator())
        hosting.addItem(withTitle: "Privacy & Security…", action: #selector(AppDelegate.showPrivacySettings(_:)), keyEquivalent: "")

        let window = submenu(in: main, title: "Window")
        window.addItem(withTitle: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        window.addItem(withTitle: "Zoom", action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
        window.addItem(.separator())
        window.addItem(withTitle: "Palmstation", action: #selector(AppDelegate.showMainWindow(_:)), keyEquivalent: "0")
        window.addItem(.separator())
        window.addItem(withTitle: "Bring All to Front", action: #selector(NSApplication.arrangeInFront(_:)), keyEquivalent: "")
        NSApp.windowsMenu = window

        let help = submenu(in: main, title: "Help")
        help.addItem(withTitle: "Palmstation Help", action: #selector(AppDelegate.openHelp(_:)), keyEquivalent: "?")
        NSApp.helpMenu = help

        return main
    }

    @MainActor
    private static func submenu(in main: NSMenu, title: String) -> NSMenu {
        let item = main.addItem(withTitle: title, action: nil, keyEquivalent: "")
        let menu = NSMenu(title: title)
        item.submenu = menu
        return menu
    }

    @MainActor
    private static func dynamic(in menu: NSMenu, title: String, tag: Dynamic, delegate: NSMenuDelegate) {
        let item = menu.addItem(withTitle: title, action: nil, keyEquivalent: "")
        let sub = NSMenu(title: title)
        sub.delegate = delegate
        sub.identifier = NSUserInterfaceItemIdentifier("dev.palmdesk.dynamic.\(tag.rawValue)")
        item.submenu = sub
    }
}
