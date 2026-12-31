import AppKit
import SwiftUI
import Combine
@_spi(iOSApp) import SillClientCore
import StreamProtocol

enum ViewerStyle {
    private static func rgb(_ hex: UInt32) -> NSColor {
        NSColor(srgbRed: CGFloat((hex >> 16) & 255) / 255,
                green: CGFloat((hex >> 8) & 255) / 255, blue: CGFloat(hex & 255) / 255, alpha: 1)
    }
    private static func adaptive(_ dark: NSColor, _ light: NSColor) -> NSColor {
        NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? dark : light
        }
    }
    private static let mint = rgb(0xA9F0C8)
    private static let spruce = rgb(0x0B7A52)
    private static let coal = rgb(0x161616)
    private static let ash = rgb(0x2E2E2E)
    static let accent = Color(nsColor: adaptive(mint, spruce))
    static let onAccent = Color(nsColor: adaptive(rgb(0x0C3B2B), .white))
    static let quietButton = Color(nsColor: adaptive(ash, .controlBackgroundColor))
    /// The selected row of a list on a `card`: it has to differ from the card in both appearances.
    static let selection = Color(nsColor: adaptive(ash, spruce.withAlphaComponent(0.16)))
    static let windowBackground = adaptive(rgb(0x000000), .windowBackgroundColor)
    static let card = Color(nsColor: adaptive(coal, .controlBackgroundColor))
    static let stroke = Color(nsColor: adaptive(ash, .black.withAlphaComponent(0.08)))
    static let iconBand = Color(nsColor: adaptive(ash, .black.withAlphaComponent(0.05)))
    static let muted = Color(nsColor: adaptive(rgb(0x9C9C99), .secondaryLabelColor))
    static let text = Color(nsColor: adaptive(rgb(0xF4F4F2), .labelColor))
}

/// The Devices pane's view state, shared by the pane and the app's menus (View › as Icons, as List, Show
/// Inspector; File › Connect to Selected, New Connection…).
@MainActor public final class DevicesPaneState: ObservableObject {
    @Published public var asList = UserDefaults.standard.bool(forKey: "SillDevicesAsList") {
        didSet { UserDefaults.standard.set(asList, forKey: "SillDevicesAsList") }
    }
    @Published public var inspector = UserDefaults.standard.bool(forKey: "SillDevicesInspector") {
        didSet { UserDefaults.standard.set(inspector, forKey: "SillDevicesInspector") }
    }
    @Published public var selection: String?
    @Published public var search = ""
    /// Bumped to open Add Device (File › New Connection…).
    @Published var addRequests = 0
    /// The devices a stream window is connected to, for their tiles' Streaming badge.
    @Published var streaming: Set<String> = []
    /// The device Forget asks about (its confirmation is up).
    @Published var forgetting: ViewerDevice?
    /// After a Forget: ViewerWindows closes a window that still shows that device's ended screen.
    var forgot: ((String) -> Void)?
}

/// Owns every viewer window; host windows have their own lifecycle.
@MainActor public final class ViewerWindows: NSObject, NSWindowDelegate {
    private var devicesWindow: NSWindow?
    private var streams: [NSWindow: ViewerSession] = [:]
    private let browser: SillClient
    public let devicesState = DevicesPaneState()
    /// Palmdesk.app's Show in Dock: on, the Dock icon stays when the last viewer window closes; off, it goes
    /// with it (the menu bar app). A change applies at once. Off for any other user of this type.
    public var keepsDockIcon = false { didSet { applyActivationPolicy() } }
    /// Set by an app with a main window of its own (Palmdesk.app): `showDevices` shows that window's Devices section
    /// instead of a Connect window. The standalone viewer leaves it nil.
    public var presentsDevices: (() -> Void)?
    /// That main window is on screen: it keeps the Dock icon as a viewer window does.
    public var mainWindowOpen = false { didSet { applyActivationPolicy() } }
    public init(localHostID: String? = nil, recognitionKey: Data? = nil) {
        // Set even when nil (the host has no identity): the fallback reads the login keychain, which can hold another
        // build's key and then asks for the keychain password.
        SillClient.viewerHostIdentity = (localHostID, recognitionKey)
        browser = SillClient()
        super.init()
        browser.observeViewerSavedHosts()
        SillClient.expireOldClipboard()   // a host's copy past its 10 minutes, from the last run
        devicesState.forgot = { [weak self] id in self?.closeEnded(id) }
    }
    /// A forgotten device's window, on its ended screen (Forget is off while one streams), closes: its
    /// Reconnect would dial a pairing that is gone.
    private func closeEnded(_ id: String) {
        for (window, session) in streams where session.device?.id == id && !session.client.state.connected { window.close() }
    }

    public func showDevices() {
        if let presentsDevices { presentsDevices(); return }
        if let window = devicesWindow { present(window); return }
        let window = makeWindow(title: "Connect", size: NSSize(width: 640, height: 460))
        window.minSize = NSSize(width: 520, height: 380)
        window.setFrameAutosaveName("SillConnectWindow")
        window.setFrameUsingName("SillConnectWindow")
        clampRestoredFrame(window)
        let hosting = NSHostingView(rootView: devicesView(below: AnyView(EmptyView()), ownWindow: true))
        hosting.sizingOptions = []
        window.contentView = hosting
        devicesWindow = window
        present(window)
    }

    /// The Devices pane, for a main window's Devices section; `below` goes under the devices (Palmdesk.app: the
    /// devices paired with this Mac). Browsing starts with it.
    public func devicesView(below: AnyView) -> AnyView { devicesView(below: below, ownWindow: false) }
    /// `ownWindow`: the pane fills the viewer's Connect window and paints its black; in a main window it
    /// takes that window's background, as the sections beside it do.
    private func devicesView(below: AnyView, ownWindow: Bool) -> AnyView {
        browser.startBrowsing()
        return AnyView(DevicesView(client: browser, state: devicesState, below: below, ownWindow: ownWindow) { [weak self] device, session in
            self?.open(device: device, session: session)
        })
    }

    /// File › New Connection…: the Devices pane's Add Device sheet.
    public func newConnection() {
        showDevices()
        devicesState.addRequests += 1
    }
    /// File › Connect to Selected (and Return, double-click).
    public func connectSelected() {
        guard let id = devicesState.selection, let device = devices.first(where: { $0.id == id }) else { return }
        open(device: device)
    }
    /// Edit › Forget “‹Name›”… (⌫): the selected device, when it has a pairing or an address to forget and no
    /// window streams it.
    public var forgettableSelection: String? {
        guard let id = devicesState.selection, let device = devices.first(where: { $0.id == id }),
              ViewerDevices.canForget(device, savedIDs: Set(browser.viewerSavedHosts.map(\.id))),
              !devicesState.streaming.contains(id) else { return nil }
        return device.name
    }
    /// Asks to forget the selected device (the confirmation names it).
    public func forgetSelected() {
        guard forgettableSelection != nil, let id = devicesState.selection else { return }
        devicesState.forgetting = devices.first { $0.id == id }
    }
    public var hasSelection: Bool { devicesState.selection.map { id in devices.contains { $0.id == id } } ?? false }
    /// Every device this viewer knows, by name, for File › Connect To and the status menu's Connect To.
    public var knownDevices: [(id: String, name: String)] { devices.map { ($0.id, $0.name) } }
    public func connect(id: String) {
        guard let device = devices.first(where: { $0.id == id }) else { return }
        open(device: device)
    }
    private var devices: [ViewerDevice] {
        ViewerDevices.all(client: browser, addressHosts: UserDefaults.standard.string(forKey: ViewerDevices.addressHostsKey) ?? "")
    }

    private func open(device: ViewerDevice?, session existing: ViewerSession? = nil) {
        // One window per device: a second Connect brings the first forward.
        if existing == nil, let device, let (window, _) = streams.first(where: { $0.value.device?.id == device.id }) {
            present(window); return
        }
        let session = existing ?? ViewerSession(device: device)
        session.onConnectedChange = { [weak self] in self?.refreshStreaming() }
        session.onHostMenusChange = { [weak self] in self?.onHostMenusChange?() }
        let window = makeWindow(title: session.client.state.hostInfo?.name ?? session.name, size: NSSize(width: 1100, height: 720))
        window.minSize = NSSize(width: 700, height: 420)
        window.backgroundColor = .black
        window.titlebarAppearsTransparent = true
        window.styleMask.insert(.fullSizeContentView)
        window.collectionBehavior.insert(.fullScreenPrimary)
        // An address window has no frame name until it learns the host's ID (the session sets it then),
        // so two address windows never fight over one name.
        if let id = session.client.state.hostInfo?.macID ?? device?.id {
            window.setFrameAutosaveName("SillStream-\(id)")
            window.setFrameUsingName("SillStream-\(id)")
        }
        clampRestoredFrame(window)
        window.appearance = NSAppearance(named: .darkAqua)
        streams[window] = session
        session.window = window
        let hosting = NSHostingView(rootView: StreamWindowView(session: session, client: session.client)
            .tint(ViewerStyle.accent).preferredColorScheme(.dark))
        hosting.sizingOptions = []
        window.contentView = hosting
        present(window)
        if existing == nil { session.connect() }
        refreshStreaming()
    }
    private func refreshStreaming() {
        let ids = Set(streams.values.filter { $0.client.state.connected }.compactMap { $0.device?.id })
        if devicesState.streaming != ids { devicesState.streaming = ids }
    }
    private func clampRestoredFrame(_ window: NSWindow) {
        var frame = window.frame
        frame.size.width = max(frame.width, window.minSize.width)
        frame.size.height = max(frame.height, window.minSize.height)
        window.setFrame(frame, display: false)
    }
    private func makeWindow(title: String, size: NSSize) -> NSWindow {
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: true)
        window.title = title
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.center()
        return window
    }
    private func present(_ window: NSWindow) {
        NSApp.setActivationPolicy(.regular)
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }
    public func windowWillClose(_ notification: Notification) {
        guard let window = notification.object as? NSWindow else { return }
        streams.removeValue(forKey: window)?.disconnect()
        if window === devicesWindow { devicesWindow = nil }
        applyActivationPolicy()
        refreshStreaming()
    }
    private func applyActivationPolicy() {
        let dock = AppPresence.wantsDockIcon(showInDock: keepsDockIcon,
                                             viewerWindowsOpen: !streams.isEmpty || devicesWindow != nil || mainWindowOpen)
        let policy: NSApplication.ActivationPolicy = dock ? .regular : .accessory
        if NSApp.activationPolicy() != policy { NSApp.setActivationPolicy(policy) }
    }
    public func toggleExactKeys() { active?.exact.toggle() }
    public func toggleCaptureKeyboard() { active?.capture.toggle() }
    public func toggleFullScreen() { active?.window?.toggleFullScreen(nil) }
    /// TEST ONLY (the bare SillMenuBar's -SillViewerAfter): one step of the picker's live check. Returns the active
    /// stream window's number, for `screencapture -l`.
    public func testStep(_ step: String) -> Int? {
        let target = active ?? streams.values.first
        let parts = step.split(separator: " ", maxSplits: 1).map(String.init)
        switch (parts.first ?? "", parts.count > 1 ? parts[1] : "") {
        case ("connect", let address):
            let session = ViewerSession(device: nil)
            session.address = address
            open(device: nil, session: session)
            session.connect()
        case ("pair", let rest):
            // "pair ADDRESS CODE": a stream window paired with a test host's code, as the pairing sheet sends it.
            let words = rest.split(separator: " ").map(String.init)
            guard words.count == 2 else { break }
            let session = ViewerSession(device: nil)
            session.address = words[0]
            open(device: nil, session: session)
            session.connecting = true
            session.client.pair(code: words[1], address: words[0])
        case ("menus", let hold):
            // "menus S": the toolbar's Menus pull-down, open for S seconds, from its own button.
            guard let target, let anchor = target.hostMenusAnchor else { print("menus: no Menus button"); break }
            target.popUpHostMenus(under: anchor) { Self.holdMenu($0, seconds: Double(hold) ?? 3, window: target.window) }
        case ("menu", let rest):
            // "menu TITLE S": the host menu TITLE alone, filled as it opens, open for S seconds under the Menus button.
            let words = rest.split(separator: " ").map(String.init)
            guard let target, let anchor = target.hostMenusAnchor, words.count >= 2 else { print("menu: no Menus button"); break }
            let top = NSMenu()
            target.hostMenus.fill(top)
            let title = words.dropLast().joined(separator: " ")
            guard let item = top.items.first(where: { $0.title == title }), let sub = item.submenu else { print("menu: no \(title)"); break }
            item.submenu = nil
            Self.holdMenu(sub, seconds: Double(words.last!) ?? 3, window: target.window)
            target.hostMenusOpen = true
            defer { target.hostMenusOpen = false }
            let y: CGFloat = anchor.isFlipped ? anchor.bounds.maxY + 6 : anchor.bounds.minY - 6
            sub.popUp(positioning: nil, at: NSPoint(x: anchor.bounds.minX, y: y), in: anchor)
        case ("choose", let path):
            // "choose TOP/ITEM": the host menu TOP fetched, then its item ITEM chosen, as a click on it would.
            let names = path.split(separator: "/").map(String.init)
            guard let target, names.count == 2 else { break }
            let top = target.client.state.hostMenus
            guard let version = top.version, let row = top.menus.first(where: { $0.title == names[0] }), let id = row.id else {
                print("choose: no \(names[0])"); break
            }
            target.client.fetchTopMenu(id: id, title: row.title, builtVersion: version) { [weak target] content in
                guard case .sections(let sections, _) = content,
                      let item = sections.joined().first(where: { $0.title == names[1] }) else { print("choose: no \(path): \(content)"); return }
                print("choose: \(path) (\(item.id ?? "?"))")
                target?.client.pressMenuItem(item)
            }
        case ("gesture", let name):
            // "gesture NAME": the Gestures menu's item for NAME (swipeUp, pinch…), chosen as a click on it would.
            guard let target, let entry = TrackpadGestures.menu(hostOS: target.client.state.hostOS).first(where: { $0.gesture.rawValue == name })
            else { print("gesture: no \(name)"); break }
            let menu = NSMenu()
            ViewerGestures.fill(menu, client: target.client)
            guard let item = menu.items.first(where: { $0.title == entry.title }), item.isEnabled, let action = item.action
            else { print("gesture: \(entry.title) greyed out"); break }
            NSApp.sendAction(action, to: item.target, from: item)
            print("gesture: \(entry.title)")
        case ("gestures", let hold):
            // "gestures S": the toolbar's Gestures pull-down, open for S seconds, from its own button.
            guard let target, let anchor = target.gesturesAnchor else { print("gestures: no Gestures button"); break }
            target.popUpGestures(under: anchor) { Self.holdMenu($0, seconds: Double(hold) ?? 3, window: target.window) }
        case ("stroke", let name):
            // "stroke NAME": a trackpad stroke for NAME replayed through the stream view's recognizer.
            guard let target, let gesture = TrackpadGestures.Gesture(rawValue: name) else { print("stroke: no \(name)"); break }
            // Sent only while the window is key, as a real stroke is: say so when it isn't.
            let key = target.window?.isKeyWindow == true
            print("stroke: \(name) -> \(target.streamView.testStroke(gesture))\(key ? "" : " (window not key: not sent)")")
        case ("picker", _): target?.pickerOpen.toggle()
        case ("settings", _): target?.settingsShown.toggle()
        case ("source", let value):
            // "source desktop" or "source <part of a window's title>": the source picked directly, no keys sent.
            guard let client = target?.client else { break }
            if value.lowercased() == "desktop" { client.selectSource(.desktop) }
            else if let window = client.state.windows.first(where: { $0.title.localizedCaseInsensitiveContains(value) }) {
                client.selectSource(.window(window.id))
            } else { print("SillViewerAfter: no window titled “\(value)”") }
        case ("textsize", let value):
            // "textsize 1.25" or "textsize off": Aa's pick, as its menu sets it.
            if value == "off" { target?.textScale = nil } else if let scale = Double(value), TextScale.scales.contains(scale) {
                target?.textScale = scale
            }
        case ("record", let value):
            // "record start" or "record stop": Start Recording from the toolbar's menu, or a click on the light.
            guard let client = target?.client else { break }
            if value == "stop" { client.stopRecording() } else { client.startRecording() }
        case ("place", _):
            // "place away": the window to the screen corner farthest from the pointer, so a pointer
            // that wanders by sends no moves to the host.
            guard let window = target?.window, let screen = window.screen ?? NSScreen.main else { break }
            let area = screen.visibleFrame, mouse = NSEvent.mouseLocation, size = window.frame.size
            let x = mouse.x < area.midX ? area.maxX - size.width : area.minX
            let y = mouse.y < area.midY ? area.maxY - size.height : area.minY
            window.setFrameOrigin(NSPoint(x: x, y: y))
        case ("size", let size):
            let wh = size.split(separator: "x").compactMap { Double($0) }
            if wh.count == 2 { target?.window?.setContentSize(NSSize(width: wh[0], height: wh[1])) }
        case ("type", let text):
            target?.window?.firstResponder?.insertText(text)
        case ("key", let name):
            let keys: [String: (UInt16, String)] = ["up": (126, "\u{F700}"), "down": (125, "\u{F701}"), "left": (123, "\u{F702}"),
                                                     "right": (124, "\u{F703}"), "return": (36, "\r"), "escape": (53, "\u{1B}")]
            guard let window = target?.window, let (code, chars) = keys[name] else { break }
            for type in [NSEvent.EventType.keyDown, .keyUp] {
                if let event = NSEvent.keyEvent(with: type, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                windowNumber: window.windowNumber, context: nil, characters: chars,
                                                charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code) {
                    window.sendEvent(event)
                }
            }
        case ("pen", let rest):
            // "pen" or "pen eraser": a drawing tablet's stroke drawn into the stream window (StreamView+Pen),
            // as AppKit hands a real tablet's events over: CGEvents with a tablet point's pressure and tilt, read
            // back as NSEvents and given to the view. Nothing is posted to this Mac's event stream.
            target?.streamView.testPenStroke(eraser: rest == "eraser")
        default: break
        }
        return (target ?? streams.values.first)?.window?.windowNumber
    }
    /// TEST ONLY: while a menu is open, the rectangle to capture (the stream window with its open menus) after 1.5 s, and
    /// the menu closed after `seconds`. Main-queue work runs during menu tracking.
    private static func holdMenu(_ menu: NSMenu, seconds: Double, window: NSWindow?) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) {
            let pid = ProcessInfo.processInfo.processIdentifier
            let list = (CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]]) ?? []
            var rect = window.map { CGRect(x: $0.frame.minX, y: (NSScreen.screens.first?.frame.maxY ?? 0) - $0.frame.maxY,
                                           width: $0.frame.width, height: $0.frame.height) } ?? .null
            // Each of this app's own windows (the stream window, then its open menus) by id and place, so a harness
            // can capture them alone (`screencapture -l`) and never another app's window over or under them.
            var own: [String] = window.map { ["\($0.windowNumber)@\(Int(rect.minX)),\(Int(rect.minY))"] } ?? []
            for info in list where (info[kCGWindowOwnerPID as String] as? Int32) == pid && ((info[kCGWindowLayer as String] as? Int) ?? 0) >= 101 {
                if let b = info[kCGWindowBounds as String] as? [String: CGFloat] {
                    rect = rect.union(CGRect(x: b["X"] ?? 0, y: b["Y"] ?? 0, width: b["Width"] ?? 0, height: b["Height"] ?? 0))
                    if let n = info[kCGWindowNumber as String] as? Int { own.append("\(n)@\(Int(b["X"] ?? 0)),\(Int(b["Y"] ?? 0))") }
                }
            }
            print("menus shown: capture -R\(Int(rect.minX)),\(Int(rect.minY)),\(Int(rect.width)),\(Int(rect.height)) windows \(own.joined(separator: " "))")
            print("menu items: \(menu.items.map { $0.isSeparatorItem ? "—" : $0.title }.joined(separator: " | "))")
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { menu.cancelTracking() }
    }
    /// Stream › Choose Source…: opens or closes the active window's source picker.
    public func toggleSourcePicker() {
        guard let session = active, session.client.state.connected else { return }
        session.pickerOpen.toggle()
    }
    public func disconnect() { active?.disconnect() }
    public func zoomIn() { active?.streamView.zoomIn() }
    public func zoomOut() { active?.streamView.zoomOut() }
    public func zoomToFit() { active?.streamView.zoomToFit() }
    public var zoomed: Bool { active?.streamView.zoom.zoomed ?? false }
    public var hasActiveStream: Bool { active != nil }
    public var exactKeys: Bool { active?.exact ?? false }
    public var capturesKeyboard: Bool { active?.capture ?? false }
    /// Stream › Source: the Desktop, each window the host offers, and the next display, as the stream bar's Source menu.
    public var sources: [String] {
        guard let client = active?.client, client.state.connected else { return [] }
        return ["Desktop"] + client.state.windows.map { "\($0.appName): \($0.title)" } + ["Next Display"]
    }
    public func selectSource(_ index: Int) {
        guard let client = active?.client else { return }
        let windows = client.state.windows
        if index == 0 { client.selectSource(.desktop) }
        else if index - 1 < windows.count { client.selectSource(.window(windows[index - 1].id)) }
        else { client.nextDisplay() }
    }
    // The host's sound and the clipboard (Stream menu; ViewerSync).
    public var muted: Bool { active?.client.state.soundMuted ?? false }
    public var hostSound: HostSound { active?.client.state.hostSound ?? .none }
    /// Stream › Stream Settings…: the toolbar's popover, opened or closed.
    public func toggleStreamSettings() { active.map { $0.settingsShown.toggle() } }
    public var streamSettingsShown: Bool { active?.settingsShown ?? false }
    public func toggleMute() { active.map { $0.setMuted(!$0.client.state.soundMuted) } }
    public func toggleHostSendsAudio() {
        guard let client = active?.client else { return }
        client.setHostSendsAudio(client.state.hostSound != .sending)
    }
    public static var shareClipboard: Bool { SillClient.shareClipboard }
    public static var includeImages: Bool { SillClient.includeImages }
    public func toggleShareClipboard() {
        SillClient.shareClipboard.toggle()
        streams.values.forEach { $0.client.clipboardSwitchesChanged() }
    }
    /// Stream › Pen Pressure and Tilt (TabletPen): a drawing tablet's pen as a pen, with pressure and tilt, to a
    /// host that takes one. Turned off, each window's pen leaves its host at once.
    public static var penPressure: Bool { StreamView.penPressureOn }
    public func togglePenPressure() {
        UserDefaults.standard.set(!Self.penPressure, forKey: PencilSettings.pressureKey)
        if !Self.penPressure { streams.values.forEach { $0.streamView.penGone() } }
    }
    /// The switch's footnote for the active window's host.
    public var penFootnote: String {
        let state = active?.client.state
        return TabletPen.footnote(on: Self.penPressure, hostPencil: state?.hostPencil, host: state?.hostInfo?.name ?? "the host")
    }
    public func toggleIncludeImages() {
        SillClient.includeImages.toggle()
        streams.values.forEach { $0.client.clipboardSwitchesChanged() }
    }
    // Files to and from the host (Stream menu; ViewerFiles).
    public var canSendFiles: Bool { active?.client.state.sendFiles == .yes }
    public var canGetFiles: Bool { active?.client.state.getFiles == .yes }
    public func sendFiles() { active?.pickFilesToSend() }
    public func getFiles() { active?.client.getFiles() }
    // The host's menus (HostMenus): the menu bar's host menu, after Stream, while a stream window is key.
    /// The host app's name for the menu bar's host menu; nil hides it (no stream key, or no menus from its host).
    public var hostMenusTitle: String? { active.flatMap { HostMenus.title($0.client.state.hostMenus) } }
    /// Stream › Gestures, filled as it opens: the key stream's host's gestures (ViewerGestures).
    public func fillGestures(_ menu: NSMenu) { ViewerGestures.fill(menu, client: active?.client) }
    /// The host menu's top level, filled as it opens: the key stream's host's menus.
    public func fillHostMenus(_ menu: NSMenu) {
        guard let session = active else { menu.removeAllItems(); menu.addItem(HostMenus.words("No Stream")); return }
        session.hostMenus.fill(menu)
    }
    /// The menu bar's host menu should look again: a stream window became key or stopped being, or its host's
    /// menus came, went or moved to another app.
    public var onHostMenusChange: (() -> Void)? {
        didSet {
            keyWatch.forEach(NotificationCenter.default.removeObserver)
            keyWatch = []
            guard onHostMenusChange != nil else { return }
            for name in [NSWindow.didBecomeKeyNotification, NSWindow.didResignKeyNotification] {
                keyWatch.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                    MainActor.assumeIsolated { self?.onHostMenusChange?() }
                })
            }
        }
    }
    private var keyWatch: [NSObjectProtocol] = []
    private var active: ViewerSession? { NSApp.keyWindow.flatMap { streams[$0] } }
}

@MainActor private final class ViewerSession: ObservableObject, Identifiable {
    let client: SillClient
    var streamView: StreamView
    @Published private(set) var renderID = UUID()
    private(set) var device: ViewerDevice?
    @Published var exact = false
    /// Aa's scale for this window (TextSizeControl); the stream view sends it in each viewport.
    @Published var textScale: Double? = nil { didSet { streamView.textScale = textScale } }
    @Published var capture = false { didSet { if pickerOpen || settingsShown { capturePause.changedByHand() } } }
    @Published var connecting = true
    @Published var disconnecting = false
    @Published var pairing = false
    /// The source picker is open over the stream (SourcePicker); Capture Keyboard waits while it is.
    @Published var pickerOpen = false { didSet { if pickerOpen != oldValue { overlayChanged(wasOpen: oldValue || settingsShown) } } }
    /// The toolbar's Stream Settings popover is open (its button, or Stream › Stream Settings…); Capture Keyboard
    /// waits while it is too, or its event tap would send the popover's keys to the host.
    @Published var settingsShown = false { didSet { if settingsShown != oldValue { overlayChanged(wasOpen: oldValue || pickerOpen) } } }
    private var capturePause = SourcePickerModel.CapturePause()
    /// The picker or the popover opened or closed: Capture Keyboard pauses while either is open, and comes back
    /// when both are closed (one replacing the other keeps it paused).
    private func overlayChanged(wasOpen: Bool) {
        let open = pickerOpen || settingsShown
        guard open != wasOpen else { return }
        if open { let was = capture; capture = false; capturePause.opened(capture: was) }
        else {
            if capturePause.closed() { capture = true }
            window?.makeFirstResponder(streamView)
        }
    }
    var address = ""
    weak var window: NSWindow? { didSet { observeKey() } }
    /// The window list's owner, told when the connection comes or goes (the Devices pane's Streaming badge).
    var onConnectedChange: (() -> Void)?
    private var wasConnected = false
    private var subscription: AnyCancellable?
    private var keyObservers: [NSObjectProtocol] = []
    /// While the window is key, the clipboard's change count is looked at each second (ViewerSync).
    private var clipboardLook: Timer?
    private var deadline: Timer?
    /// The client's status when this attempt began: a failure line left over from the last
    /// attempt must not end the new one.
    private var attemptStatus: String?
    /// The host `rememberAddress` last ran for; cleared by each new attempt.
    private var rememberedID: String?
    var name: String { device?.name ?? (address.isEmpty ? "New connection" : address) }
    /// The host's menus, for the toolbar's pull-down and the menu bar's host menu.
    private(set) lazy var hostMenus = HostMenus(client: client)
    /// The host sent another top level of its menus: the menu bar's host menu follows (ViewerWindows).
    var onHostMenusChange: (() -> Void)?
    private var shownHostMenus: String?
    /// The toolbar's Menus button, once drawn (the harness's `menus` steps open the pull-down from it).
    weak var hostMenusAnchor: NSView?
    /// The toolbar's Menus pull-down, under `anchor`; returns when it closes.
    func popUpHostMenus(under anchor: NSView, opened: (NSMenu) -> Void = { _ in }) {
        let menu = NSMenu()
        hostMenus.fill(menu)
        opened(menu)
        // One thing open at a time, and the toolbar stays while the pull-down hangs from it.
        pickerOpen = false
        settingsShown = false
        hostMenusOpen = true
        defer { hostMenusOpen = false }
        let y: CGFloat = anchor.isFlipped ? anchor.bounds.maxY + 6 : anchor.bounds.minY - 6
        menu.popUp(positioning: nil, at: NSPoint(x: anchor.bounds.minX, y: y), in: anchor)
    }
    /// The toolbar's Menus pull-down is open (it returns when it closes).
    @Published var hostMenusOpen = false
    /// The toolbar's Gestures button, once drawn, and its pull-down open (ViewerGestures).
    weak var gesturesAnchor: NSView?
    @Published var gesturesOpen = false
    func popUpGestures(under anchor: NSView, opened: (NSMenu) -> Void = { _ in }) {
        let menu = NSMenu()
        ViewerGestures.fill(menu, client: client)
        opened(menu)
        pickerOpen = false
        settingsShown = false
        gesturesOpen = true
        defer { gesturesOpen = false }
        let y: CGFloat = anchor.isFlipped ? anchor.bounds.maxY + 6 : anchor.bounds.minY - 6
        menu.popUp(positioning: nil, at: NSPoint(x: anchor.bounds.minX, y: y), in: anchor)
    }
    init(device: ViewerDevice?) {
        let client = SillClient()
        self.client = client
        // A menu choice the host refused, or one not sent: the beep (the phones' haptic).
        // (StreamClient has VoiceOver say why.)
        client.onMenuRefused = { _ in NSSound.beep() }
        client.observeViewerSavedHosts()
        streamView = StreamView(client: client)
        self.device = device
        subscription = client.$state.sink { [weak self] state in
            guard let self else { return }
            if state.connected != self.wasConnected {
                self.wasConnected = state.connected
                DispatchQueue.main.async { self.onConnectedChange?() }
            }
            if state.connected {
                self.connecting = false; self.pairing = false; self.deadline?.invalidate()
                self.window?.title = state.hostInfo?.name ?? self.name
                if let info = state.hostInfo {
                    if self.device == nil {
                        self.device = ViewerDevice(id: info.macID, name: info.name, platform: info.os)
                        self.window?.setFrameAutosaveName("SillStream-\(info.macID)")
                    }
                    self.streamView.pictureIDs = Set([self.device?.id, info.macID].compactMap { $0 })
                    if self.mutedHost != info.macID { self.mutedHost = info.macID; self.client.applySavedMute(host: info.macID) }
                    UserDefaults.standard.set(info.os, forKey: "ViewerPlatform-\(info.macID)")
                    self.rememberAddress(id: info.macID, name: info.name)
                }
            }
            if state.pairingHost != nil { self.pairing = true; self.connecting = false }
            if case .failed(let message) = state.pairing {
                self.connecting = false
                if message.localizedCaseInsensitiveContains("code") { self.pairing = true }
            }
            if ViewerDevices.attemptEnded(status: state.status, atStart: self.attemptStatus) { self.connecting = false }
            let hostMenus = HostMenus.title(state.hostMenus)
            if hostMenus != self.shownHostMenus {
                self.shownHostMenus = hostMenus
                DispatchQueue.main.async { self.onHostMenusChange?() }
            }
        }
    }
    /// The host whose kept Mute this session applied.
    private var mutedHost: String?
    func setMuted(_ muted: Bool) {
        client.setMuted(muted, host: client.state.hostInfo?.macID ?? device?.id)
    }
    /// Send Files to ‹host›…: this Mac's Open panel on the stream window.
    func pickFilesToSend() {
        guard client.state.sendFiles == .yes else { return }
        StreamFiles.pickAndSend(in: window, hostName: client.state.hostInfo?.name ?? name) { [weak self] in self?.client.sendFiles($0) }
    }
    private func observeKey() {
        keyObservers.forEach(NotificationCenter.default.removeObserver)
        keyObservers = []
        guard let window else { return }
        let center = NotificationCenter.default
        keyObservers.append(center.addObserver(forName: NSWindow.didBecomeKeyNotification, object: window, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.keyChanged(true) }
        })
        keyObservers.append(center.addObserver(forName: NSWindow.didResignKeyNotification, object: window, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.keyChanged(false) }
        })
        keyChanged(window.isKeyWindow)
    }
    private func keyChanged(_ key: Bool) {
        client.windowKey(key)
        clipboardLook?.invalidate(); clipboardLook = nil
        guard key else { return }
        clipboardLook = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                // Each look, not only on a new change count: one skipped while a receipt was awaited goes now
                // (ViewerClipboard.sends keeps a change already dealt with from going twice).
                self.client.clipboardMayHaveChanged()
            }
        }
    }
    func connect() {
        guard !disconnecting else { return }
        if let id = device?.id { mutedHost = id; client.applySavedMute(host: id) }
        streamView.stop()
        streamView = StreamView(client: client)
        streamView.textScale = textScale
        renderID = UUID()
        connecting = true
        attemptStatus = client.state.status
        rememberedID = nil
        // The automatic reconnect finds a nearby host again on the network (StreamClient's row redial).
        client.startBrowsing()
        guard let device else {
            // An address connection reconnects to the address it used; only a first one asks.
            if !address.isEmpty, (try? client.connect(address: address)) != nil { armDeadline(); return }
            connecting = false; pairing = true; return
        }
        // The browser's IDs describe its discoveries; a separate session resolves the saved identity
        // or waits for its own Bonjour snapshot before using an unsaved service ID.
        if device.nearbyID != nil {
            waitForNearby(device, until: Date().addingTimeInterval(8))
        } else if let typed = device.address, !client.viewerSavedHosts.contains(where: { $0.id == device.id }) {
            // A host reached only by address has no saved pairing to dial: its address is dialed again.
            address = typed
            guard (try? client.connect(address: typed)) != nil else { connecting = false; pairing = true; return }
        } else { client.connectSaved(device.id) }
        armDeadline()
    }
    /// A host this session reached by a typed address, with no pairing saved here, stays as a row.
    /// Once per connection: the state sink fires with every stats update.
    private func rememberAddress(id: String, name: String) {
        guard rememberedID != id else { return }
        rememberedID = id
        guard !address.isEmpty, !client.viewerSavedHosts.contains(where: { $0.id == id }) else { return }
        let defaults = UserDefaults.standard
        let hosts = ViewerDevices.decodeAddressHosts(defaults.string(forKey: ViewerDevices.addressHostsKey) ?? "")
        let saved = Set(client.viewerSavedHosts.map(\.id))
        let next = ViewerDevices.remembering(AddressHost(id: id, name: name, address: address, lastConnected: Date()),
                                             in: hosts, savedIDs: saved)
        defaults.set(ViewerDevices.encodeAddressHosts(next), forKey: ViewerDevices.addressHostsKey)
    }
    private func armDeadline() {
        deadline?.invalidate()
        deadline = Timer.scheduledTimer(withTimeInterval: 20, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.connecting = false }
        }
    }
    private func waitForNearby(_ device: ViewerDevice, until: Date) {
        if let host = client.state.hosts.first(where: { $0.savedID == device.id || $0.id == device.nearbyID }) {
            client.connect(hostID: host.id); return
        }
        guard Date() < until else { connecting = false; return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) { [weak self] in
            guard let self, self.connecting else { return }
            self.waitForNearby(device, until: until)
        }
    }
    func disconnect() {
        // The picker first: closing it would put back a Capture Keyboard it paused.
        deadline?.invalidate(); connecting = false; pickerOpen = false; capture = false
        client.cancelPairing()
        disconnecting = true
        // The tile's picture first: a fresh keyframe, waited for at most 300 ms (StreamView.takePicture).
        // Held until then: a closed window's session is let go of as this returns.
        streamView.takePicture { [self, client] in
            NotificationCenter.default.post(name: StreamView.willDisconnect, object: client)
            client.synchronizeInput { _ in
                client.disconnect()
                DispatchQueue.main.async { self.disconnecting = false }
            }
        }
    }
    deinit {
        deadline?.invalidate(); clipboardLook?.invalidate()
        keyObservers.forEach(NotificationCenter.default.removeObserver)
    }
}

extension ViewerDevices {
    /// Every device this viewer knows: nearby (Bonjour), reached by address, and saved pairings, one row per host.
    @MainActor static func all(client: SillClient, addressHosts: String) -> [ViewerDevice] {
        // A nearby row's OS comes from the host's TXT record (`os`); an older host and a saved
        // row fall back to the OS the host gave when last connected. Never guessed from the name.
        merge(nearby: client.state.hosts.map {
            ViewerDevice(id: $0.savedID ?? $0.id, name: $0.name, nearbyID: $0.route == "remote" ? nil : $0.id,
                         platform: $0.os ?? UserDefaults.standard.string(forKey: "ViewerPlatform-\($0.savedID ?? $0.id)"))
        }, saved: decodeAddressHosts(addressHosts).filter { host in
            !client.viewerSavedHosts.contains { $0.id == host.id }   // a pairing since: the saved row wins
        }.map {
            ViewerDevice(id: $0.id, name: $0.name, lastConnected: $0.lastConnected,
                         platform: UserDefaults.standard.string(forKey: "ViewerPlatform-\($0.id)"), address: $0.address)
        } + client.viewerSavedHosts.map {
            ViewerDevice(id: $0.id, name: $0.name, lastConnected: $0.lastConnected,
                         platform: UserDefaults.standard.string(forKey: "ViewerPlatform-\($0.id)"))
        }, ownID: SillClient.localHost.id, allowSelf: SillClient.allowSelf)
    }

    /// Forget, confirmed: the saved pairing with its sightings and group (StreamClient.forget, as the phones'), the
    /// remembered address, the tile's picture and the host's kind. A device still nearby stays, unsaved.
    @MainActor static func forget(_ device: ViewerDevice, client: SillClient) {
        if client.viewerSavedHosts.contains(where: { $0.id == device.id }) { client.forget(device.id) }
        let defaults = UserDefaults.standard
        let hosts = decodeAddressHosts(defaults.string(forKey: addressHostsKey) ?? "")
        if hosts.contains(where: { $0.id == device.id }) {
            defaults.set(encodeAddressHosts(forgetting(device.id, in: hosts)), forKey: addressHostsKey)
        }
        defaults.removeObject(forKey: "ViewerPlatform-\(device.id)")
        SoundMuteStore().forget(host: device.id)
        TilePictures.shared.forget(device.id)
    }

    /// A tile's one status line: "Nearby", "Saved · 12 hours ago", "By address · yesterday".
    static func statusLine(_ device: ViewerDevice, streaming: Bool) -> String {
        if streaming { return device.nearbyID != nil ? "Streaming · Nearby" : "Streaming" }
        if device.nearbyID != nil { return "Nearby" }
        let kind = device.address != nil ? "By address" : "Saved"
        guard let date = device.lastConnected else { return kind }
        return "\(kind) · \(date.formatted(.relative(presentation: .named)))"
    }
}

/// The Devices pane (the one-window design, 2026-12-13): a header with search, icons or list, and Add Device; the
/// devices nearby, then the saved ones; an inspector (⌥⌘I) for the selected one. A click selects, a double-click or
/// Return connects. `below` is the app's own section under the devices.
/// A white symbol on a rounded tile of one colour, lit from above: the sidebar's sections, the panes' headers
/// and a device's kind (System Settings' look).
public struct TintedSymbol: View {
    let symbol: String
    let tint: Color
    var size: CGFloat
    public init(_ symbol: String, tint: Color, size: CGFloat = 22) { self.symbol = symbol; self.tint = tint; self.size = size }

    public var body: some View {
        RoundedRectangle(cornerRadius: size * 0.27, style: .continuous)
            .fill(tint.gradient)
            .overlay {
                Image(systemName: symbol)
                    .font(.system(size: size * 0.5, weight: .semibold))
                    .foregroundStyle(.white)
            }
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

private struct DevicesView: View {
    @ObservedObject var client: SillClient
    @ObservedObject var state: DevicesPaneState
    let below: AnyView
    let ownWindow: Bool
    let connect: (ViewerDevice?, ViewerSession?) -> Void
    @State private var addressSession: ViewerSession?
    /// The saved device whose New Group alert is up, and the name typed in it.
    @State private var newGroupFor: String?
    @State private var newGroupName = ""
    @AppStorage(ViewerDevices.addressHostsKey) private var addressHosts = ""
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    private var devices: [ViewerDevice] { ViewerDevices.all(client: client, addressHosts: addressHosts) }
    private var shown: [ViewerDevice] {
        devices.filter { ViewerDevices.matches($0, query: state.search, group: groupName($0)) }
    }
    /// The device's group: only a saved pairing has one (as on the phones).
    private func groupName(_ device: ViewerDevice) -> String? {
        savedIDs.contains(device.id) ? ConnectionList.cleanGroup(client.groups[device.id]) : nil
    }
    private var selected: ViewerDevice? { state.selection.flatMap { id in devices.first { $0.id == id } } }

    var body: some View {
        let all = shown
        HStack(spacing: 0) {
            VStack(spacing: 0) {
                header
                if devices.isEmpty {
                    empty
                } else {
                    ScrollView {
                        let sections = ViewerDevices.sections(all, savedIDs: savedIDs, groups: client.groups)
                        VStack(alignment: .leading, spacing: 22) {
                            ForEach(sections.groups, id: \.title) { section in
                                group(section.title, section.devices)
                            }
                            group("Nearby", sections.nearby)
                            group("Saved", sections.saved)
                            if all.isEmpty {
                                Text("No device matches “\(state.search)”.").foregroundStyle(.secondary)
                                    .frame(maxWidth: .infinity).padding(.top, 40)
                            }
                            below
                        }.padding(.horizontal, 28).padding(.top, 4).padding(.bottom, 28)
                    }
                    .animation(reduceMotion ? .easeOut(duration: 0.15) : .easeOut(duration: 0.2), value: all.map(\.id))
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .contentShape(Rectangle())
            .onTapGesture { state.selection = nil }
            if state.inspector {
                Divider()
                DeviceInspector(device: selected, streaming: selected.map { state.streaming.contains($0.id) } ?? false,
                                forget: selected.flatMap(forgetAction), group: selected.flatMap(groupAction)) {
                    if let selected { connect(selected, nil) }
                }
                .frame(width: 250)
                .transition(.move(edge: .trailing).combined(with: .opacity))
            }
        }
        .background(ownWindow ? Color(nsColor: ViewerStyle.windowBackground) : .clear)
        .foregroundStyle(ViewerStyle.text)
        .tint(ViewerStyle.accent)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: state.inspector)
        .onChange(of: state.addRequests) { _, _ in add() }
        .alert("New Group", isPresented: Binding(get: { newGroupFor != nil }, set: { if !$0 { newGroupFor = nil } })) {
            TextField("Name", text: $newGroupName)
            // A blank name, or Other, names no group: Add would only take the device out of the one it is in.
            // Only while the device is still saved: another window may have forgotten it since the alert opened.
            Button("Add") { if let id = newGroupFor, savedIDs.contains(id) { client.setGroup(newGroupName, for: id) } }
                .keyboardShortcut(.defaultAction)
                .disabled(ConnectionList.cleanGroup(newGroupName) == nil)
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Saved devices in a group are listed together.")
        }
        .alert(state.forgetting.map { "Forget “\($0.name)”?" } ?? "", isPresented: Binding(
            get: { state.forgetting != nil }, set: { if !$0 { state.forgetting = nil } }), presenting: state.forgetting) { device in
            Button("Forget Device", role: .destructive) {
                if state.selection == device.id { state.selection = nil }
                ViewerDevices.forget(device, client: client)
                state.forgot?(device.id)
            }
            Button("Cancel", role: .cancel) {}.keyboardShortcut(.defaultAction)
        } message: { device in
            Text(ViewerDevices.forgetMessage(saved: savedIDs.contains(device.id)))
        }
        // `item:` hands the sheet the very session it was opened for, so the stream window
        // it opens watches the client that actually connected.
        .sheet(item: $addressSession) { session in
            PairingSheet(client: session.client, cancel: { addressSession = nil; session.disconnect() }, submitted: { session.address = $0 })
                .onReceive(session.client.$state) { state in
                    if state.connected && addressSession === session {
                        addressSession = nil
                        connect(nil, session)
                    }
                }
        }
    }

    private var header: some View {
        HStack(spacing: 10) {
            TintedSymbol("ipad.and.iphone", tint: ViewerStyle.muted, size: 28)
            Text("Devices").font(.title2.weight(.semibold)).lineLimit(1).fixedSize()
            Spacer(minLength: 12)
            HStack(spacing: 5) {
                Image(systemName: "magnifyingglass").foregroundStyle(.secondary).imageScale(.small)
                TextField("Search", text: $state.search).textFieldStyle(.plain)
                if !state.search.isEmpty {
                    Button { state.search = "" } label: { Image(systemName: "xmark.circle.fill").foregroundStyle(.tertiary) }
                        .buttonStyle(.plain).accessibilityLabel("Clear search")
                }
            }
            // Narrower before the title wraps or Add Device clips, with the Inspector open in a small window.
            .padding(.horizontal, 8).frame(minWidth: 96, idealWidth: 170, maxWidth: 170).frame(height: 26)
            .background(.quaternary.opacity(0.6), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
            Picker("View", selection: $state.asList) {
                Image(systemName: "square.grid.2x2").help("as Icons").accessibilityLabel("as Icons").tag(false)
                Image(systemName: "list.bullet").help("as List").accessibilityLabel("as List").tag(true)
            }
            .pickerStyle(.segmented).labelsHidden().fixedSize()
            Button { state.inspector.toggle() } label: { Image(systemName: "sidebar.right") }
                .help(state.inspector ? "Hide Inspector" : "Show Inspector").accessibilityLabel("Inspector")
            Button(action: add) { Label("Add Device", systemImage: "plus") }
                .buttonStyle(.borderedProminent).foregroundStyle(ViewerStyle.onAccent).fixedSize()
        }
        .controlSize(.regular)
        .padding(.horizontal, 28).padding(.top, 18).padding(.bottom, 16)
    }

    private var empty: some View {
        VStack(spacing: 10) {
            Image(systemName: "display.2").font(.system(size: 44, weight: .light)).foregroundStyle(ViewerStyle.muted)
            Text("No devices yet").font(.title3.weight(.semibold))
            Text("Computers running Palmstation on this network show up here.").foregroundStyle(.secondary)
            Button("Add Device…", action: add).buttonStyle(.borderedProminent)
                .foregroundStyle(ViewerStyle.onAccent).padding(.top, 4)
            below.padding(.top, 24).frame(maxWidth: 560)
        }
        .padding(24).frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    @ViewBuilder private func group(_ title: String, _ list: [ViewerDevice]) -> some View {
        if !list.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 6) {
                    Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
                    Text("\(list.count)").font(.caption.weight(.semibold)).monospacedDigit().foregroundStyle(.secondary)
                        .padding(.horizontal, 6).padding(.vertical, 1).background(.quaternary, in: Capsule())
                }
                if state.asList {
                    VStack(spacing: 0) {
                        ForEach(Array(list.enumerated()), id: \.element.id) { index, device in
                            if index > 0 { Divider().padding(.leading, 50) }
                            DeviceRow(device: device, selected: state.selection == device.id,
                                      streaming: state.streaming.contains(device.id), forget: forgetAction(device),
                                      group: groupAction(device), select: { state.selection = device.id }, connect: { connect(device, nil) })
                        }
                    }
                    .background(ViewerStyle.card, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .overlay { RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(.separator, lineWidth: 0.5) }
                } else {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 176, maximum: 240), spacing: 16)], alignment: .leading, spacing: 16) {
                        ForEach(list) { device in
                            DeviceTile(device: device, selected: state.selection == device.id,
                                       streaming: state.streaming.contains(device.id), forget: forgetAction(device),
                                       group: groupAction(device), select: { state.selection = device.id }, connect: { connect(device, nil) })
                                .transition(reduceMotion ? .opacity : .opacity.combined(with: .scale(scale: 0.94)))
                        }
                    }
                }
            }
        }
    }

    private func add() { addressSession = ViewerSession(device: nil) }
    private var savedIDs: Set<String> { Set(client.viewerSavedHosts.map(\.id)) }
    /// The device's Forget, nil when it has nothing to forget; disabled (not hidden) while it streams.
    private func forgetAction(_ device: ViewerDevice) -> ForgetAction? {
        guard ViewerDevices.canForget(device, savedIDs: savedIDs) else { return nil }
        return ForgetAction(enabled: !state.streaming.contains(device.id)) { state.forgetting = device }
    }
    /// The device's Group menu, nil unless it is a saved pairing.
    private func groupAction(_ device: ViewerDevice) -> GroupAction? {
        guard savedIDs.contains(device.id) else { return nil }
        let id = device.id
        return GroupAction(current: groupName(device), names: ConnectionList.availableGroups(in: client.groups),
                           set: { client.setGroup($0, for: id) },
                           new: { newGroupName = ""; newGroupFor = id })
    }
}

/// A saved device's Group: the group it is in now, the names to choose from (the phones' presets, then the names in
/// use), a choice, and New Group….
private struct GroupAction {
    let current: String?
    let names: [String]
    let set: (String?) -> Void
    let new: () -> Void
}

/// None and the groups as one choice, with the system's checkmark on the current one, then New Group….
private struct GroupChoices: View {
    let group: GroupAction
    var body: some View {
        Picker("Group", selection: Binding(get: { group.current }, set: group.set)) {
            Text("None").tag(String?.none)
            ForEach(group.names, id: \.self) { name in Text(name).tag(String?.some(name)) }
        }
        .pickerStyle(.inline).labelsHidden()
        Divider()
        Button("New Group\u{2026}", action: group.new)
    }
}

/// A device's Forget, for its context menu and the Inspector: asks first (DevicesView's confirmation).
private struct ForgetAction {
    let enabled: Bool
    let ask: () -> Void
}

/// A device's context menu: Connect, Group (a saved device), then Forget… when it has something to forget.
private struct DeviceMenu: View {
    let forget: ForgetAction?
    let group: GroupAction?
    let connect: () -> Void
    var body: some View {
        Button("Connect", action: connect)
        if let group {
            Menu(group.current.map { "Group: \($0)" } ?? "Group") { GroupChoices(group: group) }
        }
        if let forget {
            Divider()
            Button("Forget…", role: .destructive, action: forget.ask).disabled(!forget.enabled)
        }
    }
}

/// The dot before a device's status: green nearby, hollow saved, the accent while it streams.
private struct StatusDot: View {
    let device: ViewerDevice
    let streaming: Bool
    var body: some View {
        Group {
            if streaming { Circle().fill(ViewerStyle.accent) }
            else if device.nearbyID != nil { Circle().fill(Color.green) }
            else { Circle().strokeBorder(Color.secondary, lineWidth: 1) }
        }
        .frame(width: 7, height: 7)
        .animation(.easeOut(duration: 0.15), value: streaming)
    }
}

private struct DeviceTile: View {
    let device: ViewerDevice
    let selected: Bool
    let streaming: Bool
    let forget: ForgetAction?
    let group: GroupAction?
    let select: () -> Void
    let connect: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var hovered = false
    @FocusState private var focused: Bool
    @ObservedObject private var pictures = TilePictures.shared
    private var tint: Color { ViewerStyle.muted }
    /// Reachable now or streaming: the tile in full colour; a saved device only, muted.
    private var live: Bool { device.nearbyID != nil || streaming }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ZStack(alignment: .topTrailing) {
                if let picture = pictures.image(for: device.id) {
                    // The host's screen when its last session ended, cropped to fill the band.
                    Color.clear
                        .frame(height: 92)
                        .overlay {
                            Image(nsImage: picture).resizable().interpolation(.high).aspectRatio(contentMode: .fill)
                                .scaleEffect(hovered && !reduceMotion ? 1.04 : 1)
                        }
                        .clipped()
                        .saturation(live ? 1 : 0.6)
                        .accessibilityHidden(true)
                } else {
                    Rectangle()
                        .fill(LinearGradient(colors: [tint.opacity(live ? 0.42 : 0.2), tint.opacity(live ? 0.14 : 0.06)],
                                             startPoint: .topLeading, endPoint: .bottomTrailing))
                        .frame(height: 92)
                        .overlay {
                            Image(systemName: ViewerDevices.symbol(platform: device.platform))
                                .font(.system(size: 34, weight: .regular))
                                .foregroundStyle(live ? AnyShapeStyle(tint.gradient) : AnyShapeStyle(.secondary))
                                .scaleEffect(hovered && !reduceMotion ? 1.06 : 1)
                        }
                }
                if streaming {
                    Label("Streaming", systemImage: "play.fill")
                        .font(.caption2.weight(.semibold)).labelStyle(.titleAndIcon)
                        .padding(.horizontal, 7).padding(.vertical, 3)
                        .background(ViewerStyle.accent, in: Capsule()).foregroundStyle(ViewerStyle.onAccent)
                        .padding(8)
                }
            }
            VStack(alignment: .leading, spacing: 4) {
                Text(device.name).font(.system(size: 14, weight: .semibold)).lineLimit(1).truncationMode(.tail)
                HStack(spacing: 6) {
                    StatusDot(device: device, streaming: streaming)
                    Text(ViewerDevices.statusLine(device, streaming: streaming)).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
            }.padding(.horizontal, 14).padding(.vertical, 11).frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(.background.secondary)
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        .shadow(color: .black.opacity(hovered ? 0.22 : 0.06), radius: hovered ? 10 : 2, y: hovered ? 5 : 1)
        .offset(y: hovered && !reduceMotion ? -2 : 0)
        .overlay {
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(selected ? ViewerStyle.accent : hovered || focused ? ViewerStyle.muted : ViewerStyle.stroke,
                              lineWidth: selected ? 2 : 1)
        }
        .contentShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        .onTapGesture(count: 2, perform: connect)
        .onTapGesture(perform: select)
        .focusable().focused($focused)
        .onChange(of: focused) { _, now in if now { select() } }
        .onKeyPress(.return) { connect(); return .handled }
        .onHover { hovered = $0 }
        .animation(reduceMotion ? nil : .spring(duration: 0.22, bounce: 0.2), value: hovered)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: selected)
        .contextMenu { DeviceMenu(forget: forget, group: group, connect: connect) }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityAction(named: "Connect", connect)
        .accessibilityHint("Double-click to connect")
    }
}

private struct DeviceRow: View {
    let device: ViewerDevice
    let selected: Bool
    let streaming: Bool
    let forget: ForgetAction?
    let group: GroupAction?
    let select: () -> Void
    let connect: () -> Void
    @State private var hovered = false

    var body: some View {
        HStack(spacing: 12) {
            TintedSymbol(ViewerDevices.symbol(platform: device.platform), tint: ViewerStyle.muted, size: 26)
                .saturation(device.nearbyID != nil || streaming ? 1 : 0.15)
            Text(device.name).fontWeight(.medium).lineLimit(1)
            Spacer(minLength: 8)
            HStack(spacing: 6) {
                StatusDot(device: device, streaming: streaming)
                Text(ViewerDevices.statusLine(device, streaming: streaming)).font(.callout).foregroundStyle(.secondary).lineLimit(1)
            }
            Button("Connect", action: connect).controlSize(.small).opacity(hovered || selected ? 1 : 0)
        }
        .padding(.horizontal, 12).frame(height: 44)
        .background(selected ? ViewerStyle.selection : hovered ? Color.primary.opacity(0.04) : .clear)
        .animation(.easeOut(duration: 0.15), value: hovered)
        .contentShape(Rectangle())
        .onTapGesture(count: 2, perform: connect)
        .onTapGesture(perform: select)
        .onHover { hovered = $0 }
        .contextMenu { DeviceMenu(forget: forget, group: group, connect: connect) }
        .accessibilityElement(children: .combine)
        .accessibilityAction(named: "Connect", connect)
    }
}

private struct DeviceInspector: View {
    let device: ViewerDevice?
    let streaming: Bool
    let forget: ForgetAction?
    let group: GroupAction?
    let connect: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if let device {
                TintedSymbol(ViewerDevices.symbol(platform: device.platform), tint: ViewerStyle.muted, size: 56)
                    .padding(.top, 8)
                    .id(device.id)
                    .transition(.scale(scale: 0.85).combined(with: .opacity))
                VStack(alignment: .leading, spacing: 4) {
                    Text(device.name).font(.title3.weight(.semibold)).lineLimit(2)
                    HStack(spacing: 6) {
                        StatusDot(device: device, streaming: streaming)
                        Text(ViewerDevices.statusLine(device, streaming: streaming)).font(.callout).foregroundStyle(.secondary)
                    }
                }
                Grid(alignment: .leading, horizontalSpacing: 10, verticalSpacing: 6) {
                    if let platform = device.platform { fact("System", platform) }
                    fact("Reached", device.nearbyID != nil ? "On this network" : device.address != nil ? "By address" : "Saved pairing")
                    if let address = device.address { fact("Address", address) }
                    if let group {
                        GridRow {
                            Text("Group").foregroundStyle(.secondary)
                            Menu(group.current ?? "None") { GroupChoices(group: group) }
                                .menuStyle(.button).buttonStyle(.borderless).fixedSize()
                                .accessibilityLabel("Group")
                        }
                    }
                    if let last = device.lastConnected {
                        GridRow {
                            Text("Last").foregroundStyle(.secondary)
                            Text(last.formatted(.relative(presentation: .named))).help(last.formatted(date: .abbreviated, time: .shortened))
                        }
                    }
                }.font(.callout)
                Button(streaming ? "Show Stream" : "Connect", action: connect)
                    .buttonStyle(.borderedProminent).foregroundStyle(ViewerStyle.onAccent).controlSize(.large).frame(maxWidth: .infinity)
                    .keyboardShortcut(.defaultAction)
            } else {
                Spacer()
                Text("Select a device").foregroundStyle(.secondary).frame(maxWidth: .infinity)
            }
            Spacer()
            if let forget, let device {
                // At the foot, away from Connect, and neutral as a Mac inspector's is: the red is the confirmation's.
                Divider()
                Button("Forget This Device\u{2026}", role: .destructive, action: forget.ask)
                    .buttonStyle(.bordered).disabled(!forget.enabled)
                    .help(forget.enabled ? "" : "Disconnect from \(device.name) to forget it.")
            }
        }
        .padding(18)
        .frame(maxHeight: .infinity, alignment: .top)
    }

    private func fact(_ label: String, _ value: String) -> some View {
        GridRow {
            Text(label).foregroundStyle(.secondary)
            Text(value).textSelection(.enabled).lineLimit(2)
        }
    }
}

private struct PairingSheet: View {
    @ObservedObject var client: SillClient
    let cancel: () -> Void
    let submitted: (String) -> Void
    var initialAddress = ""
    @State private var address = ""
    @State private var code = ""
    @State private var addressError = ""
    @State private var codeError = ""
    @State private var connecting = false
    @State private var needsCode = false
    @State private var connectionDeadline: Task<Void, Never>?
    @FocusState private var focus: Field?
    private enum Field: Hashable { case address, code }
    private var busy: Bool {
        if connecting { return true }
        if case .working = client.state.pairing { return true }
        return false
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(client.state.pairingHost.map { "Pair with \($0)" } ?? "Add a device")
                .font(.system(size: 17, weight: .semibold))
            Text("Enter the address of a computer running Palmstation.")
                .font(.system(size: 13)).foregroundStyle(ViewerStyle.muted)
            if client.state.pairingHost == nil || !address.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Address").font(.system(size: 13, weight: .medium))
                    TextField("192.168.1.20 or a sill: link", text: $address)
                        .textFieldStyle(.plain).focused($focus, equals: .address)
                        .modifier(AddressFieldStyle()).disabled(busy || client.state.pairingHost != nil)
                    if !addressError.isEmpty { problem(addressError) }
                }
            }
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text("Pairing code").fontWeight(.medium)
                    Spacer()
                    Text("Optional").foregroundStyle(ViewerStyle.muted)
                }.font(.system(size: 13))
                TextField("000 000 000 000", text: $code)
                    .textFieldStyle(.plain).monospacedDigit().focused($focus, equals: .code)
                    .modifier(AddressFieldStyle()).disabled(busy)
                    .onChange(of: code) { _, value in code = ViewerDevices.pairingCode(value) }
                if !codeError.isEmpty { problem(codeError) }
                if case .failed(let message) = client.state.pairing { problem(message) }
                Text(needsCode ? "This device needs its pairing code the first time." : "Only needed the first time. Palmstation on the other computer shows it when you pair a new device.")
                    .font(.system(size: 12)).foregroundStyle(ViewerStyle.muted).fixedSize(horizontal: false, vertical: true)
            }
            if busy {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small).tint(ViewerStyle.accent)
                    Text("Connecting…").font(.system(size: 13)).foregroundStyle(ViewerStyle.muted)
                }
            }
            HStack {
                Button("Cancel") { client.cancelPairing(); cancel() }
                    .buttonStyle(.borderedProminent).tint(ViewerStyle.quietButton)
                    .foregroundStyle(ViewerStyle.text).keyboardShortcut(.cancelAction)
                Spacer()
                Button("Connect", action: submit).buttonStyle(.borderedProminent)
                    .foregroundStyle(ViewerStyle.onAccent).keyboardShortcut(.defaultAction)
                    .disabled(busy || (client.state.pairingHost == nil && address.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty))
            }
        }.padding(24).frame(width: 420)
            .foregroundStyle(ViewerStyle.text).background(Color(nsColor: ViewerStyle.windowBackground))
            .tint(ViewerStyle.accent)
            .onAppear {
                if address.isEmpty { address = initialAddress }
                needsCode = client.state.pairingHost != nil
                if case .failed(let message) = client.state.pairing, message.localizedCaseInsensitiveContains("code") { needsCode = true }
                focus = needsCode ? .code : .address
            }
            .onChange(of: client.state.pairingHost) { _, host in
                if host != nil { requestCode() }
            }
            // Published snapshots also report an identical failure on a second attempt.
            // onChange alone would leave that retry busy until the deadline.
            .onReceive(client.$state) { state in
                if connecting, case .failed(let message) = state.pairing {
                    connecting = false; connectionDeadline?.cancel()
                    if message.localizedCaseInsensitiveContains("code") { requestCode() }
                }
            }
            .onChange(of: client.state.status) { _, status in
                if connecting && ["failed", "disconnected", "refused", "couldn’t", "couldn't"].contains(where: { status.localizedCaseInsensitiveContains($0) }) {
                    connecting = false; connectionDeadline?.cancel(); addressError = status
                }
            }
            .onChange(of: client.state.connected) { _, connected in
                if connected { connecting = false; connectionDeadline?.cancel() }
            }
            .onDisappear { connectionDeadline?.cancel() }
    }
    private func problem(_ message: String) -> some View {
        Text(message).font(.system(size: 12)).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true)
    }
    private func requestCode() {
        connecting = false; connectionDeadline?.cancel(); needsCode = true; focus = .code
    }
    private func submit() {
        addressError = ""; codeError = ""
        // A Bonjour pairing request already holds the endpoint; it has no typed address.
        let action = ViewerDevices.addressAction(address: client.state.pairingHost == nil ? address : "home", code: code)
        do {
            switch action {
            case .invalid(let message):
                if address.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && client.state.pairingHost == nil { addressError = message; focus = .address }
                else { codeError = message; focus = .code }
                return
            case .link(let link): client.pair(link: try PairLink.parse(link).get())
            case .pair(let code, let address):
                if client.state.pairingHost != nil { client.pairHome(code: code) }
                else {
                    _ = try AddressParser.parse(address).get()
                    client.pair(code: code, address: address)
                }
            case .connect(let address):
                guard !needsCode else {
                    codeError = "This device needs its pairing code the first time."; focus = .code; return
                }
                try client.connect(address: address)
            }
            connecting = true
            connectionDeadline?.cancel()
            connectionDeadline = Task { @MainActor in
                try? await Task.sleep(for: .seconds(20))
                // A host still asking its user to approve gets up to two minutes in all.
                for _ in 0..<20 {
                    guard !Task.isCancelled, case .working = client.state.pairing else { break }
                    try? await Task.sleep(for: .seconds(5))
                }
                guard !Task.isCancelled else { return }
                connecting = false
                addressError = "The connection timed out. Check the address and try again."
                client.cancelPairing()
                client.disconnect()
            }
            submitted(address)
        } catch { addressError = String(describing: error); focus = .address }
    }
}

private struct AddressFieldStyle: ViewModifier {
    func body(content: Content) -> some View {
        content.font(.system(size: 13)).padding(.horizontal, 10).frame(height: 32)
            .background(ViewerStyle.card, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            .overlay { RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(ViewerStyle.stroke, lineWidth: 1) }
    }
}

private struct StreamWindowView: View {
    @ObservedObject var session: ViewerSession
    @ObservedObject var client: SillClient
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var toolbarVisible = true
    @State private var toolbarHovered = false
    @State private var hideTask: Task<Void, Never>?
    /// Connected a while with no settings from the host: an older one (the popover says to update it).
    @State private var settingsWaitedLong = false
    @State private var dropTargeted = false
    /// The link's line over time (the phones' LinkLine: at once, 2 s linger, hidden under the picker and the popover)
    /// and its next look.
    @State private var linkLine = LinkLine()
    @State private var linkLineCheck: Task<Void, Never>?
    var body: some View {
        ZStack(alignment: .top) {
            Color.black
            // While reconnecting the last frame stays, under the overlay: the window still shows where you were.
            if client.state.connected || session.connecting || reconnecting != nil {
                StreamSurface(view: session.streamView, exact: session.exact, capture: $session.capture)
                    .id(session.renderID)
                    .onContinuousHover { phase in
                        if case .active(let point) = phase, point.y < 100 { revealToolbar() }
                    }
                // Another user on the host's screen, then "Unlocking…" (LockedMac): over the picture, under the bar.
                if client.state.connected, let shade = client.state.lockShade {
                    LockShadeView(shade: shade, hostName: client.state.hostInfo?.name ?? session.name,
                                  paired: client.state.hostSettings?.sessionPaired, pc: client.state.hostOS == "windows")
                        .transition(.opacity)
                }
            }
            if let reconnecting {
                ReconnectOverlay(host: reconnecting.host, line: reconnecting.line, disconnect: { session.disconnect() })
                    .transition(.asymmetric(insertion: .opacity, removal: .opacity.animation(.easeIn(duration: 0.15))))
            } else if client.state.connected {
                VStack(spacing: 8) {
                    controls.padding(.horizontal, 12)
                        .opacity(reduceMotion || toolbarVisible ? 1 : 0)
                        .allowsHitTesting(reduceMotion || toolbarVisible)
                        .onHover { toolbarHovered = $0; revealToolbar() }
                        .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: toolbarVisible)
                    // The clipboard's note shows whether the toolbar does or not: it answers what was just done.
                    if let note = client.state.clipboardNote {
                        ClipboardNoteView(text: note.text, warning: note.warning)
                            .id(note.at)
                            .transition(reduceMotion ? .opacity : .opacity.combined(with: .offset(y: -6)))
                    }
                    // The transfer of the moment, either way (ViewerFiles): it shows whether the toolbar does or not.
                    if let chip = client.state.filesChip {
                        FilesChipView(chip: chip, cancel: { client.cancelFiles() }, accept: { client.acceptFiles() },
                                      decline: { client.declineFiles() }, show: { StreamFiles.show(chip.kept) })
                            .id(chip.id)
                            .transition(reduceMotion ? .opacity : .opacity.combined(with: .offset(y: -6)))
                    }
                    // The recording's note, after it ends: where the movie went.
                    if let note = client.state.recordingNote {
                        let movies = client.state.recordingMovies
                        RecordingNoteChip(note: note, show: movies.isEmpty ? nil : { RecordControl.show(movies) })
                            .transition(reduceMotion ? .opacity : .opacity.combined(with: .offset(y: -6)))
                    }
                    if let line = shownStreamLine {
                        LinkLineView(text: line, lines: linkStatus.streamLineLines)
                            .transition(.opacity)
                    }
                }
                .animation(reduceMotion ? .linear(duration: 0.12) : .easeOut(duration: 0.2), value: client.state.clipboardNote)
                .animation(reduceMotion ? .linear(duration: 0.12) : .easeOut(duration: 0.2), value: client.state.filesChip?.id)
                .animation(reduceMotion ? .linear(duration: 0.12) : .easeOut(duration: 0.2), value: client.state.recordingNote)
                .animation(.easeOut(duration: 0.2), value: shownStreamLine)
                .frame(maxWidth: .infinity)
                .padding(.top, titlebarHeight + 8)
                .zIndex(2)
                if session.pickerOpen { picker.zIndex(1) }
            } else {
                VStack(spacing: 18) {
                    if session.connecting {
                        Image(systemName: ViewerDevices.symbol(platform: session.device?.platform))
                            .font(.system(size: 40, weight: .light)).foregroundStyle(ViewerStyle.muted)
                        Text("Connecting to \(session.name)…").font(.system(size: 17, weight: .semibold))
                        ProgressView().controlSize(.small).tint(ViewerStyle.accent)
                        Button("Cancel") { session.window?.close() }.controlSize(.large).keyboardShortcut(.cancelAction)
                    } else {
                        Image(systemName: "network.slash").font(.system(size: 40, weight: .light)).foregroundStyle(ViewerStyle.muted)
                        Text(endedTitle).font(.system(size: 17, weight: .semibold))
                        Text(endedLine).font(.system(size: 13)).foregroundStyle(ViewerStyle.muted)
                            .multilineTextAlignment(.center).frame(maxWidth: 420)
                        HStack {
                            Button("Reconnect") { session.connect() }.buttonStyle(.borderedProminent)
                                .tint(ViewerStyle.quietButton).foregroundStyle(ViewerStyle.text).disabled(session.disconnecting)
                                .keyboardShortcut(.defaultAction)
                            Button("Close") { session.window?.close() }.keyboardShortcut(.cancelAction)
                        }.controlSize(.large).padding(.top, 4)
                    }
                }.padding(32).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            if dropTargeted && client.state.connected {
                FilesDropOverlay(hostName: hostName, offering: client.state.sendFiles).transition(.opacity)
            }
        }.foregroundStyle(ViewerStyle.text).preferredColorScheme(.dark).ignoresSafeArea()
            .animation(.easeOut(duration: reduceMotion ? 0.15 : 0.2), value: reconnecting != nil)
            .animation(.easeOut(duration: 0.2), value: client.state.lockShade)
            .onChange(of: linkStatus.streamLine, initial: true) { _, _ in updateLinkLine() }
            .onChange(of: linkLineAllowed) { _, _ in updateLinkLine() }
            .animation(.easeOut(duration: 0.12), value: dropTargeted)
            // Files dropped on the stream go to the host, as Send Files' do (ViewerFiles).
            .onDrop(of: [.fileURL], isTargeted: $dropTargeted) { providers in
                guard client.state.connected, client.state.sendFiles == .yes else { return false }
                StreamFiles.load(providers) { urls in if !urls.isEmpty { client.sendFiles(urls) } }
                return true
            }
            .sheet(isPresented: $session.pairing) {
                PairingSheet(client: client, cancel: { session.pairing = false; session.disconnect() }, submitted: { session.address = $0; session.connecting = true }, initialAddress: session.address)
                    .tint(ViewerStyle.accent).foregroundStyle(.primary)
            }
            .animation(reduceMotion ? .linear(duration: 0.12) : .easeOut(duration: 0.18), value: session.pickerOpen)
            .onAppear { if client.state.connected { revealToolbar() } }
            .onChange(of: client.state.connected) { _, connected in
                if connected { revealToolbar() } else { session.pickerOpen = false; session.settingsShown = false }
                settingsWaitedLong = false
            }
            .onChange(of: session.pickerOpen) { _, open in
                if open { session.settingsShown = false } else { revealToolbar() }
            }
            .task(id: client.state.connected) {
                guard client.state.connected else { return }
                try? await Task.sleep(for: .seconds(4))
                if !Task.isCancelled { settingsWaitedLong = true }
            }
            // The popover hangs from the toolbar: the toolbar stays while it is open, and hides as usual after.
            // One at a time: opening it closes the source picker.
            .onChange(of: session.settingsShown) { _, shown in
                if shown { session.pickerOpen = false }
                revealToolbar()
            }
            .onChange(of: session.hostMenusOpen) { _, _ in revealToolbar() }
            .onChange(of: session.gesturesOpen) { _, _ in revealToolbar() }
            // The recording's count and light keep the toolbar shown: it is the one sign that this Mac records.
            .onChange(of: recordingShown) { _, _ in revealToolbar() }
            .onDisappear { hideTask?.cancel(); linkLineCheck?.cancel() }
    }
    private var linkStatus: ViewerLinkStatus {
        ViewerLinkStatus(host: client.state.connected ? client.state.hostSettings : nil,
                         hostName: client.state.hostInfo?.name ?? session.name, lockView: client.state.lockView,
                         pc: client.state.hostOS == "windows")
    }
    /// The line shows while nothing is open over the stream (the phones' rule).
    private var linkLineAllowed: Bool { !session.pickerOpen && !session.settingsShown }
    private var shownStreamLine: String? { linkLine.visible ? linkLine.text : nil }
    /// Runs LinkLine on the report and what is open, says the line once a spell, and looks again at the linger's end.
    private func updateLinkLine() {
        if let words = linkLine.update(report: linkStatus.streamLine, allowed: linkLineAllowed, now: ProcessInfo.processInfo.systemUptime) {
            AccessibilityNotification.Announcement(words).post()
        }
        linkLineCheck?.cancel()
        linkLineCheck = nil
        guard let at = linkLine.recheckAt else { return }
        linkLineCheck = Task { @MainActor in
            try? await Task.sleep(for: .seconds(max(0, at - ProcessInfo.processInfo.systemUptime) + 0.05))
            if !Task.isCancelled { updateLinkLine() }
        }
    }
    /// The automatic reconnect under way (SillClient.Reconnect.trying), if any.
    private var reconnecting: (host: String, line: String)? {
        guard !client.state.connected, !session.disconnecting, case .trying(let host, let line) = client.state.reconnect else { return nil }
        return (host, line)
    }
    private var endedTitle: String {
        if case .stopped(let host, _) = client.state.reconnect { return "Can\u{2019}t reach \(host)" }
        return "Connection ended"
    }
    private var endedLine: String {
        if case .stopped(_, let line) = client.state.reconnect { return line }
        return ViewerDevices.endedLine(status: client.state.status, name: session.name)
    }
    private var titlebarHeight: CGFloat {
        guard let window = session.window else { return 28 }
        return max(0, window.frame.height - window.contentLayoutRect.height)
    }
    private var controls: some View {
        StreamToolbar(hostName: client.state.hostInfo?.name ?? session.name,
                      source: SourcePickerModel.label(active: client.state.activeSource, windows: client.state.windows,
                                                      displays: client.state.desktopDisplays, display: client.state.desktopDisplay),
                      sourceIcon: shownIcon, pickerOpen: session.pickerOpen,
                      rttMs: client.state.stats?.rttMs, away: linkStatus.away, exact: $session.exact, capture: $session.capture,
                      sound: client.state.hostSound, muted: client.state.soundMuted,
                      settings: settingsModel, settingsShown: $session.settingsShown,
                      filesSend: client.state.sendFiles, filesGet: client.state.getFiles,
                      textSize: ViewerTextSize(scale: session.textScale, state: client.state),
                      hostMenus: HostMenus.title(client.state.hostMenus), hostMenusOpen: session.hostMenusOpen,
                      gestures: TrackpadGestures.menuEnabled(connected: client.state.connected, hostGestures: client.state.hostGestures,
                                                             generation: TrackpadGesture.generation),
                      gesturesOpen: session.gesturesOpen,
                      recording: ViewerRecording(state: client.state, recordSound: client.recordSound),
                      actions: .init(showSources: { session.pickerOpen.toggle() },
                                     setMuted: { session.setMuted($0) }, setHostSendsAudio: { client.setHostSendsAudio($0) },
                                     changeSettings: { client.changeSettings($0) },
                                     fullScreen: { session.window?.toggleFullScreen(nil) }, disconnect: { session.disconnect() },
                                     sendFiles: { session.pickFilesToSend() }, getFiles: { client.getFiles() },
                                     setTextScale: { session.textScale = $0 },
                                     hostMenus: { session.popUpHostMenus(under: $0) },
                                     hostMenusAnchor: { session.hostMenusAnchor = $0 },
                                     gestures: { session.popUpGestures(under: $0) },
                                     gesturesAnchor: { session.gesturesAnchor = $0 },
                                     startRecording: { client.startRecording() }, stopRecording: { client.stopRecording() },
                                     setRecordSound: { client.recordSound = $0 },
                                     showRecordings: { RecordControl.show(client.state.recordingMovies) }))
    }
    private var hostName: String { client.state.hostInfo?.name ?? session.name }
    /// The shown window's app icon, for the Source button; nil for the Desktop.
    private var shownIcon: NSImage? {
        guard case .window(let id) = client.state.activeSource,
              let window = client.state.windows.first(where: { $0.id == id }) else { return nil }
        return client.state.icons[window.bundleID]
    }
    /// The source picker under the toolbar, over a light scrim that closes it.
    private var picker: some View {
        GeometryReader { proxy in
            let width = min(920, max(min(520, proxy.size.width - 24), proxy.size.width - 48))
            let top = titlebarHeight + 8 + 52 + 8
            ZStack(alignment: .top) {
                Color.black.opacity(0.35).contentShape(Rectangle())
                    .onTapGesture { session.pickerOpen = false }
                    .accessibilityHidden(true)
                SourcePicker(content: .init(hostName: client.state.hostInfo?.name ?? session.name,
                                            windows: client.state.windows, apps: client.state.apps,
                                            thumbnails: client.state.thumbnails, icons: client.state.icons,
                                            active: client.state.activeSource, displays: client.state.desktopDisplays,
                                            display: client.state.desktopDisplay, locked: client.state.locked),
                             actions: .init(select: { client.selectSource($0) }, launch: { client.launchApp($0) },
                                            nextDisplay: { client.nextDisplay() }, close: { session.pickerOpen = false }),
                             width: width, maxHeight: max(160, proxy.size.height - top - 24))
                    .padding(.top, top)
                    .transition(reduceMotion ? .opacity
                                : .asymmetric(insertion: .opacity.combined(with: .scale(scale: 0.97, anchor: .top)),
                                              removal: .opacity.animation(.easeIn(duration: 0.15))))
            }
        }
        .transition(.opacity)
    }
    private var settingsModel: ViewerSettings {
        let state = client.state
        return ViewerSettings(host: state.hostSettings, shown: state.settingsShown, pending: state.settingsPending,
                              problem: state.settingsProblem, hostName: state.hostInfo?.name ?? session.name,
                              hasSound: state.hostSound != .none, muted: state.soundMuted, waitedLong: settingsWaitedLong,
                              remoteAccessOn: state.hostInfo?.remoteAccess == true)
    }
    private func revealToolbar() {
        toolbarVisible = true
        hideTask?.cancel()
        guard !reduceMotion else { return }
        hideTask = Task { @MainActor in
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled else { return }
            if !toolbarHovered && !session.pickerOpen && !session.settingsShown && !session.hostMenusOpen && !session.gesturesOpen && !recordingShown { toolbarVisible = false }
        }
    }
    /// The recording counts, waits for its picture or records: its light is in the toolbar.
    private var recordingShown: Bool {
        switch client.state.recording.phase {
        case .counting, .starting, .recording: return true
        case .idle, .finishing: return false
        }
    }
}

/// Over the last frame while the window reconnects by itself: the frame dims, and one card says to whom and why,
/// with the one thing to do, Disconnect. It keeps its height as its line comes and goes.
private struct ReconnectOverlay: View {
    let host: String
    let line: String
    let disconnect: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var settled = false
    var body: some View {
        ZStack {
            Color.black.opacity(0.55)
            VStack(spacing: 10) {
                ProgressView().controlSize(.small).tint(ViewerStyle.accent).frame(height: 28)
                Text("Reconnecting to \(host)\u{2026}").font(.system(size: 15, weight: .semibold))
                    .multilineTextAlignment(.center)
                Text(line).font(.system(size: 13)).foregroundStyle(ViewerStyle.muted)
                    .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                    .frame(minHeight: 34, alignment: .top)
                    .animation(.easeOut(duration: 0.15), value: line)
                Button("Disconnect", action: disconnect).controlSize(.large)
                    .keyboardShortcut(.cancelAction)
            }
            .frame(width: 300).padding(.horizontal, 24).padding(.vertical, 22)
            .background(ViewerStyle.card, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            .overlay { RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(ViewerStyle.stroke, lineWidth: 1) }
            .environment(\.colorScheme, .dark)
            .accessibilityElement(children: .contain)
            .scaleEffect(settled || reduceMotion ? 1 : 0.97)
        }
        .onAppear {
            withAnimation(.easeOut(duration: 0.2)) { settled = true }
            AccessibilityNotification.Announcement("Reconnecting to \(host)").post()
        }
    }
}

private struct StreamSurface: NSViewRepresentable {
    let view: StreamView
    let exact: Bool
    @Binding var capture: Bool
    func makeNSView(context: Context) -> StreamView { view }
    func updateNSView(_ view: StreamView, context: Context) {
        view.exact = exact
        view.captureReleased = { capture = false }
        view.captureWanted = capture
    }
    // The session owns renderer cleanup. Dismantling an old surface after reconnect must
    // never clear callbacks that the replacement renderer just installed on the same client.
}
