import AppKit
import SwiftUI
import Combine
import SillClientCore
import StreamProtocol

private enum ViewerStyle {
    private static func rgb(_ hex: UInt32) -> NSColor {
        NSColor(srgbRed: CGFloat((hex >> 16) & 255) / 255,
                green: CGFloat((hex >> 8) & 255) / 255, blue: CGFloat(hex & 255) / 255, alpha: 1)
    }
    private static func adaptive(_ dark: NSColor, _ light: NSColor) -> NSColor {
        NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? dark : light
        }
    }
    static let accent = Color(nsColor: adaptive(rgb(0x9BB7FF), rgb(0x3D63D6)))
    static let windowBackground = adaptive(rgb(0x16181C), .windowBackgroundColor)
    static let card = Color(nsColor: adaptive(rgb(0x23262C), .controlBackgroundColor))
    static let stroke = Color(nsColor: adaptive(.white.withAlphaComponent(0.08), .black.withAlphaComponent(0.08)))
    static let iconBand = Color(nsColor: adaptive(rgb(0x3A3D44).withAlphaComponent(0.35), .black.withAlphaComponent(0.05)))
    static let muted = Color(nsColor: adaptive(rgb(0xA4ABB5), .secondaryLabelColor))
    static let text = Color(nsColor: adaptive(rgb(0xEEF0F3), .labelColor))
}

/// Owns every viewer window; host windows have their own lifecycle.
@MainActor public final class ViewerWindows: NSObject, NSWindowDelegate {
    private var devicesWindow: NSWindow?
    private var streams: [NSWindow: ViewerSession] = [:]
    private let browser: SillClient
    /// Sill.app's Show in Dock: on, the Dock icon stays when the last viewer window closes; off, it goes
    /// with it (the menu bar app). A change applies at once. Off for any other user of this type.
    public var keepsDockIcon = false { didSet { applyActivationPolicy() } }
    public init(localHostID: String? = nil, recognitionKey: Data? = nil) {
        if let localHostID { SillClient.viewerHostIdentity = (localHostID, recognitionKey) }
        browser = SillClient()
        super.init()
        browser.observeViewerSavedHosts()
    }

    public func showDevices() {
        if let window = devicesWindow { present(window); return }
        let window = makeWindow(title: "Connect", size: NSSize(width: 640, height: 460))
        window.minSize = NSSize(width: 520, height: 380)
        window.setFrameAutosaveName("SillConnectWindow")
        window.setFrameUsingName("SillConnectWindow")
        clampRestoredFrame(window)
        window.backgroundColor = ViewerStyle.windowBackground
        let hosting = NSHostingView(rootView: DevicesView(client: browser) { [weak self] device, session in
            self?.open(device: device, session: session)
        }.tint(ViewerStyle.accent))
        hosting.sizingOptions = []
        window.contentView = hosting
        devicesWindow = window
        browser.startBrowsing()
        present(window)
    }
    private func open(device: ViewerDevice?, session existing: ViewerSession? = nil) {
        let session = existing ?? ViewerSession(device: device)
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
    }
    private func applyActivationPolicy() {
        let dock = AppPresence.wantsDockIcon(showInDock: keepsDockIcon, viewerWindowsOpen: !streams.isEmpty || devicesWindow != nil)
        let policy: NSApplication.ActivationPolicy = dock ? .regular : .accessory
        if NSApp.activationPolicy() != policy { NSApp.setActivationPolicy(policy) }
    }
    public func toggleExactKeys() { active?.exact.toggle() }
    public func toggleCaptureKeyboard() { active?.capture.toggle() }
    public func toggleFullScreen() { active?.window?.toggleFullScreen(nil) }
    public func disconnect() { active?.disconnect() }
    public func zoomIn() { active?.streamView.zoomIn() }
    public func zoomOut() { active?.streamView.zoomOut() }
    public func zoomToFit() { active?.streamView.zoomToFit() }
    public var zoomed: Bool { active?.streamView.zoom.zoomed ?? false }
    public var hasActiveStream: Bool { active != nil }
    public var exactKeys: Bool { active?.exact ?? false }
    public var capturesKeyboard: Bool { active?.capture ?? false }
    private var active: ViewerSession? { NSApp.keyWindow.flatMap { streams[$0] } }
}

@MainActor private final class ViewerSession: ObservableObject, Identifiable {
    let client: SillClient
    var streamView: StreamView
    @Published private(set) var renderID = UUID()
    private(set) var device: ViewerDevice?
    @Published var exact = false
    @Published var capture = false
    @Published var connecting = true
    @Published var disconnecting = false
    @Published var pairing = false
    var address = ""
    weak var window: NSWindow?
    private var subscription: AnyCancellable?
    private var deadline: Timer?
    /// The client's status when this attempt began: a failure line left over from the last
    /// attempt must not end the new one.
    private var attemptStatus: String?
    /// The host `rememberAddress` last ran for; cleared by each new attempt.
    private var rememberedID: String?
    var name: String { device?.name ?? (address.isEmpty ? "New connection" : address) }
    init(device: ViewerDevice?) {
        let client = SillClient()
        self.client = client
        client.observeViewerSavedHosts()
        streamView = StreamView(client: client)
        self.device = device
        subscription = client.$state.sink { [weak self] state in
            guard let self else { return }
            if state.connected {
                self.connecting = false; self.pairing = false; self.deadline?.invalidate()
                self.window?.title = state.hostInfo?.name ?? self.name
                if let info = state.hostInfo {
                    if self.device == nil {
                        self.device = ViewerDevice(id: info.macID, name: info.name, platform: info.os)
                        self.window?.setFrameAutosaveName("SillStream-\(info.macID)")
                    }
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
        }
    }
    func connect() {
        guard !disconnecting else { return }
        streamView.stop()
        streamView = StreamView(client: client)
        renderID = UUID()
        connecting = true
        attemptStatus = client.state.status
        rememberedID = nil
        guard let device else {
            // An address connection reconnects to the address it used; only a first one asks.
            if !address.isEmpty, (try? client.connect(address: address)) != nil { armDeadline(); return }
            connecting = false; pairing = true; return
        }
        // The browser's IDs describe its discoveries; a separate session resolves the saved identity
        // or waits for its own Bonjour snapshot before using an unsaved service ID.
        if device.nearbyID != nil {
            client.startBrowsing()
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
        deadline?.invalidate(); connecting = false; capture = false
        client.cancelPairing()
        NotificationCenter.default.post(name: StreamView.willDisconnect, object: client)
        disconnecting = true
        client.synchronizeInput { [weak self, client] _ in
            client.disconnect()
            DispatchQueue.main.async { self?.disconnecting = false }
        }
    }
    deinit { deadline?.invalidate() }
}

private struct DevicesView: View {
    @ObservedObject var client: SillClient
    let connect: (ViewerDevice?, ViewerSession?) -> Void
    @State private var addressSession: ViewerSession?
    @AppStorage(ViewerDevices.addressHostsKey) private var addressHosts = ""
    private var devices: [ViewerDevice] {
        // A nearby row's OS comes from the host's TXT record (`os`); an older host and a saved
        // row fall back to the OS the host gave when last connected. Never guessed from the name.
        ViewerDevices.merge(nearby: client.state.hosts.map {
            ViewerDevice(id: $0.savedID ?? $0.id, name: $0.name, nearbyID: $0.route == "remote" ? nil : $0.id,
                         platform: $0.os ?? UserDefaults.standard.string(forKey: "ViewerPlatform-\($0.savedID ?? $0.id)"))
        }, saved: ViewerDevices.decodeAddressHosts(addressHosts).filter { host in
            !client.viewerSavedHosts.contains { $0.id == host.id }   // a pairing since: the saved row wins
        }.map {
            ViewerDevice(id: $0.id, name: $0.name, lastConnected: $0.lastConnected,
                         platform: UserDefaults.standard.string(forKey: "ViewerPlatform-\($0.id)"), address: $0.address)
        } + client.viewerSavedHosts.map {
            ViewerDevice(id: $0.id, name: $0.name, lastConnected: $0.lastConnected,
                         platform: UserDefaults.standard.string(forKey: "ViewerPlatform-\($0.id)"))
        }, ownID: SillClient.localHost.id, allowSelf: SillClient.allowSelf)
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            HStack(alignment: .top, spacing: 12) {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Connect to a device").font(.system(size: 22, weight: .bold))
                    Text(devices.isEmpty ? "Looking for devices on this network…" : "\(devices.count) \(devices.count == 1 ? "device" : "devices")")
                        .font(.system(size: 13)).foregroundStyle(ViewerStyle.muted)
                }.frame(maxWidth: .infinity, alignment: .leading)
                Button(action: add) { Label("Add by Address…", systemImage: "plus") }
                    .buttonStyle(.bordered).keyboardShortcut("n", modifiers: .command)
            }
            if devices.isEmpty {
                VStack(spacing: 12) {
                    Image(systemName: "display.2").font(.system(size: 44, weight: .light)).foregroundStyle(ViewerStyle.accent)
                    Text("No devices yet").font(.system(size: 17, weight: .semibold))
                    Text("Devices running Sill on this network show up here. To reach one over Tailscale or the internet, add it by address.")
                        .font(.system(size: 13)).foregroundStyle(ViewerStyle.muted)
                        .multilineTextAlignment(.center).frame(maxWidth: 380)
                    Button("Add by Address…", action: add).buttonStyle(.borderedProminent)
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollView {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 180, maximum: 240), spacing: 12)], spacing: 12) {
                        ForEach(devices) { device in
                            DeviceTile(device: device) { connect(device, nil) }
                        }
                    }
                }
            }
        }.padding(28).frame(maxWidth: .infinity, maxHeight: .infinity)
            .foregroundStyle(ViewerStyle.text).background(Color(nsColor: ViewerStyle.windowBackground))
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
    private func add() { addressSession = ViewerSession(device: nil) }
}

private struct DeviceTile: View {
    let device: ViewerDevice
    let connect: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var hovered = false
    @FocusState private var focused: Bool
    private var stateLine: String {
        if device.nearbyID != nil { return "Nearby" }
        if device.address != nil, let date = device.lastConnected {
            return "By address · last connected \(date.formatted(.relative(presentation: .named)))"
        }
        if let date = device.lastConnected { return "Remote · last connected \(date.formatted(.relative(presentation: .named)))" }
        return "Saved"
    }
    var body: some View {
        Button(action: connect) {
            VStack(alignment: .leading, spacing: 0) {
                Rectangle().fill(ViewerStyle.iconBand).frame(height: 96)
                    .overlay {
                        Image(systemName: ViewerDevices.symbol(platform: device.platform))
                            .font(.system(size: 30)).foregroundStyle(ViewerStyle.text.opacity(0.85))
                    }
                VStack(alignment: .leading, spacing: 4) {
                    Text(device.name).font(.system(size: 14, weight: .medium)).lineLimit(1).truncationMode(.tail)
                    HStack(spacing: 5) {
                        if device.nearbyID != nil { Circle().fill(.green).frame(width: 5, height: 5) }
                        Text(stateLine).font(.system(size: 12)).foregroundStyle(ViewerStyle.muted).lineLimit(2)
                    }
                }.padding(12).frame(maxWidth: .infinity, alignment: .leading)
            }.foregroundStyle(ViewerStyle.text)
                .background(hovered ? ViewerStyle.accent.opacity(0.12) : ViewerStyle.card)
                .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                .overlay {
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .strokeBorder(hovered || focused ? ViewerStyle.accent.opacity(0.55) : ViewerStyle.stroke, lineWidth: 1)
                }
                .contentShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        }.buttonStyle(.plain).focused($focused)
            .onKeyPress(.return) { connect(); return .handled }
            .onHover { hovered = $0 }
            .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: hovered)
            .contextMenu { Button("Connect", action: connect) }
            .accessibilityHint("Connect to this device")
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
            Text("Enter the address of a computer running Sill.")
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
                Text(needsCode ? "This device needs its pairing code the first time." : "Only needed the first time. Sill on the other computer shows it when you pair a new device.")
                    .font(.system(size: 12)).foregroundStyle(ViewerStyle.muted).fixedSize(horizontal: false, vertical: true)
            }
            if busy {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text("Connecting…").font(.system(size: 13)).foregroundStyle(ViewerStyle.muted)
                }
            }
            HStack {
                Button("Cancel") { client.cancelPairing(); cancel() }.keyboardShortcut(.cancelAction)
                Spacer()
                Button("Connect", action: submit).buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction)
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
    var body: some View {
        ZStack(alignment: .top) {
            Color.black
            if client.state.connected || session.connecting {
                StreamSurface(view: session.streamView, exact: session.exact, capture: $session.capture)
                    .id(session.renderID)
                    .onContinuousHover { phase in
                        if case .active(let point) = phase, point.y < 100 { revealToolbar() }
                    }
            }
            if client.state.connected {
                controls.padding(.horizontal, 12)
                    .opacity(reduceMotion || toolbarVisible ? 1 : 0)
                    .allowsHitTesting(reduceMotion || toolbarVisible)
                    .onHover { toolbarHovered = $0; revealToolbar() }
                    .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: toolbarVisible)
                    .frame(maxWidth: .infinity)
                    .padding(.top, titlebarHeight + 8)
            } else {
                VStack(spacing: 18) {
                    if session.connecting {
                        Image(systemName: ViewerDevices.symbol(platform: session.device?.platform))
                            .font(.system(size: 40, weight: .light)).foregroundStyle(ViewerStyle.muted)
                        Text("Connecting to \(session.name)…").font(.system(size: 17, weight: .semibold))
                        ProgressView().controlSize(.small)
                        Button("Cancel") { session.window?.close() }.buttonStyle(.plain)
                    } else {
                        Image(systemName: "network.slash").font(.system(size: 40, weight: .light)).foregroundStyle(ViewerStyle.muted)
                        Text("Connection ended").font(.system(size: 17, weight: .semibold))
                        Text(ViewerDevices.endedLine(status: client.state.status, name: session.name)).font(.system(size: 13)).foregroundStyle(ViewerStyle.muted)
                            .multilineTextAlignment(.center).frame(maxWidth: 420)
                        HStack {
                            Button("Reconnect") { session.connect() }.buttonStyle(.borderedProminent).disabled(session.disconnecting)
                            Button("Close") { session.window?.close() }
                        }
                    }
                }.padding(32).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }.foregroundStyle(ViewerStyle.text).preferredColorScheme(.dark).ignoresSafeArea()
            .sheet(isPresented: $session.pairing) {
                PairingSheet(client: client, cancel: { session.pairing = false; session.disconnect() }, submitted: { session.address = $0; session.connecting = true }, initialAddress: session.address)
                    .tint(ViewerStyle.accent).foregroundStyle(.primary)
            }
            .onAppear { if client.state.connected { revealToolbar() } }
            .onChange(of: client.state.connected) { _, connected in if connected { revealToolbar() } }
            .onDisappear { hideTask?.cancel() }
    }
    private var titlebarHeight: CGFloat {
        guard let window = session.window else { return 28 }
        return max(0, window.frame.height - window.contentLayoutRect.height)
    }
    private var controls: some View {
        HStack(spacing: 12) {
            Menu("Source") {
                Button("Desktop") { client.selectSource(.desktop) }
                ForEach(client.state.windows) { window in
                    Button("\(window.appName): \(window.title)") { client.selectSource(.window(window.id)) }
                }
                Button("Next display") { client.nextDisplay() }
            }.fixedSize()
            Divider().frame(height: 20)
            Picker("Keys", selection: $session.exact) {
                Text("Shortcuts").tag(false)
                Text("Exact").tag(true)
            }.pickerStyle(.segmented).labelsHidden().frame(width: 145).help("Choose shortcut mapping or exact physical keys")
            Toggle(isOn: $session.capture) { Image(systemName: "keyboard").frame(width: 28, height: 28).contentShape(Rectangle()).accessibilityLabel("Capture keyboard") }.toggleStyle(.button).help("Capture keyboard · Control–Option to release")
            Button { session.window?.toggleFullScreen(nil) } label: { Image(systemName: "arrow.up.left.and.arrow.down.right").frame(width: 28, height: 28).contentShape(Rectangle()) }.help("Full Screen")
            HStack(spacing: 5) {
                Circle().fill(chipColor).frame(width: 6, height: 6)
                Text(client.state.stats?.rttMs.map { "\($0) ms" } ?? "— ms").font(.caption.monospacedDigit())
            }.accessibilityLabel("Round trip time")
            Button { session.disconnect() } label: { Image(systemName: "xmark.circle.fill").frame(width: 28, height: 28).contentShape(Rectangle()) }.help("Disconnect").accessibilityLabel("Disconnect")
        }.buttonStyle(.borderless).padding(.horizontal, 18).padding(.vertical, 12)
            .background(.ultraThinMaterial, in: Capsule()).environment(\.colorScheme, .dark)
    }
    private var chipColor: Color {
        switch ConnectionQuality(rtt: client.state.stats?.rttMs) {
        case .unknown: return .gray
        case .green: return .green
        case .amber: return .orange
        case .red: return .red
        }
    }
    private func revealToolbar() {
        toolbarVisible = true
        hideTask?.cancel()
        guard !reduceMotion else { return }
        hideTask = Task { @MainActor in
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled else { return }
            if !toolbarHovered { toolbarVisible = false }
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
