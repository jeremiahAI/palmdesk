import LocalAuthentication
import Security
import Network
import Combine
import Foundation
import StreamProtocol
#if canImport(UIKit)
import UIKit
/// A window's picture or an app's icon, as the host sent it.
public typealias SillPicture = UIImage
#else
import AppKit
/// A window's picture or an app's icon, as the host sent it.
public typealias SillPicture = NSImage
#endif

/// The shared viewer session. Create and use on the main thread; video callbacks run on the network queue.
/// The iOS application uses the iOS integration SPI; other applications use this small surface.
public final class SillClient: ObservableObject {
    public struct Host: Identifiable, Equatable {
        public let id: String
        public let name: String
        public let savedID: String?
        public let route: String
        /// The host's OS from its Bonjour TXT record; nil when it does not say.
        public var os: String? = nil
    }
    public struct Stats: Equatable {
        public let fps: Int
        public let frameAgeMs: Int?
        public let rttMs: Int?
        public let frameAgeMaxMs: Int?
        public let rttMaxMs: Int?
        public let audioBehindMs: Int?
        public let audioLate: Int?
    }
    public enum Pairing: Equatable {
        case idle, working(String), failed(String), paired(String)
    }
    /// The automatic reconnect after a session ended by itself (ViewerReconnectPolicy).
    public enum Reconnect: Equatable {
        /// Dialing again: the stream window keeps its last frame under a "Reconnecting" overlay. The line says
        /// why ("‹Host› quit Sill. This Mac reconnects when it’s back."); empty while it only dials.
        case trying(host: String, line: String)
        /// Given up `ViewerReconnectPolicy.cap` after the loss: the ended screen, with this line.
        case stopped(host: String, line: String)
    }
    public struct State {
        public let status: String
        public let connected: Bool
        public let hosts: [Host]
        public let windows: [WindowInfo]
        public let apps: [AppInfo]
        public let activeSource: StreamSource
        public let videoSize: CGSize
        public let hostSettings: HostSettingsState?
        public let hostInfo: MacInfo?
        public let hostOS: String
        public let pairing: Pairing
        public let pairingHost: String?
        public let stats: Stats?
        public var reconnect: Reconnect? = nil
        /// The Mac viewer's sound and clipboard (ViewerSync): this session's Mute, what the host says of its
        /// Send Audio, whether it takes the clipboard and images, and the clipboard's note of the moment.
        public var soundMuted = false
        public var hostSound = HostSound.none
        public var hostTakesClipboard = false
        public var hostTakesImages = false
        public var clipboardNote: ClipboardNoteText? = nil
        /// The source picker (SourcePicker): each window's latest picture by window ID, each app's icon by bundle
        /// ID, the Desktop's displays (count and the one shown, 1-based; nil with one), and why the host lists
        /// nothing while it is locked. Every host sends pictures and icons to every session (kinds 3 and 4).
        public var thumbnails: [UInt32: SillPicture] = [:]
        public var icons: [String: SillPicture] = [:]
        public var desktopDisplays: Int? = nil
        public var desktopDisplay: Int? = nil
        public var locked: LockedMac.Why? = nil
        /// What covers the stream (LockedMac.Shade, the phones' rule): another user on the host's screen, then
        /// "Unlocking…" until the picture's first keyframe. Nil while the picture shows, a locked screen's too.
        public var lockShade: LockedMac.Shade? = nil
        /// The host is off console and shows this session's own desktop anyway (LockedMac.view): its line goes
        /// where the link's would.
        public var lockView = false
        /// Aa (TextScale): whether it has Off, whether it can be used now, and why not (StreamClient+Viewport).
        public var textScaleOffersOff = true
        public var textScaleSelectable = false
        public var textScaleUnavailableHint = TextScale.unavailableHint
        /// The viewer's Stream Settings popover (ViewerSettings): the host's settings with this device's unanswered
        /// picks laid over them (`SettingsLedger.displayed`), which fields still wait for an answer, and why the last
        /// pick went unanswered.
        public var settingsShown: StreamSettings? = nil
        package var settingsPending: Set<SettingsField> = []
        public var settingsProblem: String? = nil
        /// Files to and from the host (ViewerFiles): what Send Files and Get Files offer now, and the chip.
        public var sendFiles = FilePolicy.Offering.hidden
        public var getFiles = FilePolicy.Offering.hidden
        public var filesChip: ViewerFiles.Chip? = nil
        /// The host's menus (kinds 24, 25 and 27; MacMenuState): the streamed app's menu bar as the host last sent it,
        /// for the stream toolbar's Menus pull-down and the menu bar's host menu (HostMenus).
        @_spi(iOSApp) public var hostMenus = MacMenuState().top
        /// The host's window list's `gestures` (kind 28's generation it takes); nil from a host that takes none.
        public var hostGestures: Int? = nil
        /// Whether the host takes a pen (kind 45; `WindowList.pencil`), nil from one before it: the Mac viewer's
        /// tablet pen (TabletPen) goes as a pen only to such a host.
        public var hostPencil: Int? = nil
        /// Recording the stream (ViewerRecordings, the phones' StreamRecorder): the light's phase and numbers, what
        /// Start Recording offers now, Record Sound's row, the note after, and the last recording's movies.
        @_spi(iOSApp) public var recording = RecordingStatus()
        @_spi(iOSApp) public var recordingRow = RecordingPolicy.Row.startDimmed(.notConnected)
        @_spi(iOSApp) public var recordSoundRow = RecordingPolicy.SoundRow.hidden
        @_spi(iOSApp) public var recordingNote: RecordingNote? = nil
        public var recordingMovies: [URL] = []
    }
    public struct ClipboardNoteText: Equatable {
        public let text: String
        public let warning: Bool
        /// When it came: two of the same words in a row are two notes.
        public let at: TimeInterval
    }

    @Published public private(set) var state: State
    private let client: StreamClient
    /// A headless test entry point keeps loopback addresses in release builds too (StreamClient.keepsLoopback).
    public static var keepsLoopbackForTests: Bool {
        get { StreamClient.testKeepsLoopback }
        set { StreamClient.testKeepsLoopback = newValue }
    }
    package static var allowSelf: Bool {
        CommandLine.arguments.contains("--allow-self") || UserDefaults.standard.bool(forKey: "AllowSelf")
    }
    /// The merged app supplies the identity its host already loaded, including a release's
    /// data-protection keychain identity. The CLI retains its read-only, noninteractive lookup.
    package static var viewerHostIdentity: (id: String?, recognition: Data?)?
    package static var localHost: (id: String?, recognition: Data?) { viewerHostIdentity ?? keychainLocalHost }
    /// Read only: never creates or changes the host's identity, and never prompts for its key.
    private static let keychainLocalHost: (id: String?, recognition: Data?) = {
        #if os(macOS)
        // A test run with a throwaway device key (`SILL_TEST_LOOPBACK=1 SILL_TEST_DEVICE_KEY=memory`, DeviceIdentity)
        // reads nothing from the login keychain: a rebuilt binary would wait at launch on the keychain's own prompt,
        // which interactionNotAllowed does not stop.
        let env = ProcessInfo.processInfo.environment
        if env["SILL_TEST_LOOPBACK"] == "1" && env["SILL_TEST_DEVICE_KEY"] == "memory" { return (nil, nil) }
        let context = LAContext()
        context.interactionNotAllowed = true
        var key: CFTypeRef?
        let query: [String: Any] = [kSecClass as String: kSecClassKey,
            kSecAttrApplicationTag as String: Data("dev.palmdesk.remote.host-key".utf8),
            kSecAttrKeyType as String: kSecAttrKeyTypeECSECPrimeRandom,
            kSecAttrKeyClass as String: kSecAttrKeyClassPrivate,
            kSecReturnRef as String: true, kSecUseAuthenticationContext as String: context]
        var id: String?
        if SecItemCopyMatching(query as CFDictionary, &key) == errSecSuccess, let key,
           CFGetTypeID(key) == SecKeyGetTypeID(), let fingerprint = SPKI.fingerprint(of: key as! SecKey) {
            id = MacID.make(fingerprint: fingerprint)
        }
        var recognition: CFTypeRef?
        let password: [String: Any] = [kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "dev.palmdesk.remote", kSecAttrAccount as String: "recognition-key",
            kSecReturnData as String: true, kSecUseAuthenticationContext as String: context]
        _ = SecItemCopyMatching(password as CFDictionary, &recognition)
        return (id, recognition as? Data)
        #else
        return (nil,nil)
        #endif
    }()
    private let reporter = ClientStatsReporter()
    private var subscription: AnyCancellable?
    private var savedHostsSubscription: AnyCancellable?
    /// The reconnect this client drives (ViewerReconnectPolicy), main thread only.
    private var wasConnected = false
    private var lostAt: Double?
    private var lostHost = ""
    /// What the session's end said ("‹Host› quit Sill. …"), shown between dials.
    private var lostLine = ""
    private var route: ViewerReconnectPolicy.Route = .none
    private var addressDials = 0
    private var stopped: Reconnect?
    private var reconnectTimers: [DispatchWorkItem] = []
    /// The address this session's own dial used (`connect(address:)`), for the reconnect of a host saved
    /// nowhere else. Any other dial clears it.
    private var typedAddress: String?

    public init() {
        let client = StreamClient()
        self.client = client
        if !Self.allowSelf {
            client.excludedHostID = Self.localHost.id
            client.excludedRecognitionKey = Self.localHost.recognition
        }
        state = Self.snapshot(client, reconnect: nil)
        // Finish the optional renderer's lazy installation before callers attach their frame callbacks.
        _ = client.display
        reporter.attach(to: client)
        subscription = client.objectWillChange.sink { [weak self] in
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                self.followReconnect()
                self.state = Self.snapshot(self.client, reconnect: self.reconnectState)
            }
        }
    }

    public var onParameterSets: ((ParameterSets) -> Void)? {
        get { client.onParameterSets }
        set { client.onParameterSets = newValue }
    }
    public var onFrame: ((Data, Bool) -> Void)? {
        get { client.onFrame }
        set { client.onFrame = newValue }
    }
    public var onBlank: (() -> Void)? {
        get { client.onBlank }
        set { client.onBlank = newValue }
    }

    public func startBrowsing() { client.startBrowsing() }
    public func connect(hostID: String) {
        guard let host = client.macs.first(where: { $0.id == hostID }) else { return }
        beginAttempt(typed: nil)
        client.connect(to: host)
    }
    public func connectSaved(_ macID: String) {
        beginAttempt(typed: nil)
        if let host = client.macs.first(where: { $0.savedID == macID && $0.route != .remote }) {
            client.connect(to: host)
        } else { client.connectRemotely(macID) }
    }
    public func pair(code: String, address: String) {
        beginAttempt(typed: nil)
        client.pairTyped(code: code, address: address, overlay: false)
    }
    public func pair(link: PairLink) {
        beginAttempt(typed: nil)
        if client.homeAsk?.phase == .shown { client.pairLinkAtHome(link, overlay: false, scanned: false) }
        else { client.pair(link: link, overlay: false) }
    }
    public func pairHome(code: String) {
        beginAttempt(typed: nil)
        client.pairHome(code: code)
    }
    public func cancelPairing() { client.cancelPairing() }
    /// Ends the session, or the reconnect after one: nothing dials this host again until asked.
    public func disconnect() {
        endReconnect()
        stopped = nil
        client.disconnect()
        publish()
    }
    /// Forget: the saved pairing, its sightings and its group, as the phones' Forget (StreamClient.forget).
    /// Every other viewer session reads the shorter list (`observeViewerSavedHosts`).
    public func forget(_ macID: String) { client.forget(macID) }
    public func selectSource(_ source: StreamSource) { client.select(source) }
    /// Open an installed app on the host; the host streams its first window by itself.
    public func launchApp(_ bundleID: String) { client.launch(bundleID: bundleID) }
    public func synchronizeInput(completion: @escaping (Bool) -> Void) { client.synchronizeInput(completion: completion) }
    /// Modifier bits are exact wire flags; the native UI maps host-specific shortcuts before calling.
    public func sendInput(_ input: InputEvent) { client.sendInput(input) }
    public func sendViewport(_ viewport: Viewport) { client.sendViewport(viewport) }
    /// One pen message (kind 45), only to a host whose window list says it takes one (`State.hostPencil`).
    public func sendPen(_ input: PenInput) { client.sendPen(input) }
    public func changeSettings(_ change: HostSettingsChange) { client.changeSettings(change) }
    public func setSoundMuted(_ muted: Bool) { client.setSoundMuted(muted) }
    // The host's menus (StreamClient's Mac's menus section): each completion runs once, on the main queue.
    @_spi(iOSApp) public func fetchTopMenu(id: String, title: String, builtVersion: Int, completion: @escaping (MacMenuState.Content) -> Void) {
        client.fetchTopMenu(id: id, title: title, builtVersion: builtVersion, completion: completion)
    }
    @_spi(iOSApp) public func fetchMenu(_ row: MacMenuState.Row, completion: @escaping (MacMenuState.Content) -> Void) {
        client.fetchMenu(row, completion: completion)
    }
    @_spi(iOSApp) public func pressMenuItem(_ row: MacMenuState.Row) { client.pressMenuItem(row) }
    /// A menu choice the host refused, or one not sent: the viewer beeps and VoiceOver says why.
    @_spi(iOSApp) public var onMenuRefused: ((MacMenuState.Refusal) -> Void)? {
        get { client.onMenuRefused }
        set { client.onMenuRefused = newValue }
    }

    // MARK: The Mac viewer's sound and clipboard (ViewerSync)

    /// This host's Mute (`SoundMuteStore`), at once and kept; never the device-wide one the phones keep.
    package func setMuted(_ muted: Bool, host: String?, store: SoundMuteStore = SoundMuteStore()) {
        if let host { store.set(muted, host: host) }
        client.soundMuted = muted
    }
    /// The Mute kept for `host`, applied before its sound starts (a saved host) or as it says who it is.
    package func applySavedMute(host: String, store: SoundMuteStore = SoundMuteStore()) {
        let muted = store.muted(host: host)
        if client.soundMuted != muted { client.soundMuted = muted }
    }
    /// The host's Send Audio, for every device, as a phone's Settings panel sets it.
    package func setHostSendsAudio(_ on: Bool) { client.changeSettings(HostSettingsChange(sendAudio: on)) }
    /// The stream window became key or stopped being (StreamClient.viewerWindowKey).
    package func windowKey(_ key: Bool) {
        #if os(macOS)
        client.viewerWindowKey(key)
        #endif
    }
    /// The clipboard changed while the stream window is key.
    package func clipboardMayHaveChanged() {
        #if os(macOS)
        client.sendViewerClipboard()
        #endif
    }
    /// Share Clipboard (on unless turned off) and Include Images (off unless turned on): the phones' keys,
    /// one switch for every host.
    package static var shareClipboard: Bool {
        get { StreamClient.clipboardOn }
        set { UserDefaults.standard.set(newValue, forKey: StreamClient.clipboardKey) }
    }
    package static var includeImages: Bool {
        get { StreamClient.clipboardImagesOn }
        set { UserDefaults.standard.set(newValue, forKey: StreamClient.clipboardImagesKey) }
    }
    /// A host's copy past its 10 minutes is cleared (Platform.Pasteboard.expireWhenDue). Main thread.
    package static func expireOldClipboard() {
        #if os(macOS)
        Platform.Pasteboard.general.expireWhenDue()
        #endif
    }
    /// Share Clipboard or Include Images moved (their keys are StreamClient's, read at each decision).
    package func clipboardSwitchesChanged() {
        client.updateClipboardSubscription()
        #if os(macOS)
        if StreamClient.clipboardOn { client.sendViewerClipboard() }
        #endif
    }

    // MARK: Files to and from the host (ViewerFiles; the phones' DeviceFiles)

    /// Send Files (the Open panel's, or a drop onto the stream): one transfer of these files. A folder among them
    /// stops it with the chip's "is a folder" line.
    package func sendFiles(_ urls: [URL]) {
        client.sendFiles(urls.filter(\.isFileURL).map { DeviceFiles.Source(url: $0, name: $0.lastPathComponent) })
    }
    /// Get Files: the host shows its own Open panel; what is chosen there comes to Downloads without asking.
    package func getFiles() { client.getFiles() }
    /// The chip's buttons. Cancel stops the transfer the chip shows, not one the other way under it.
    package func cancelFiles() {
        switch DeviceFilesCopy.chip(out: client.fileOut, incoming: client.fileIn) {
        case .outgoing: client.cancelFiles()
        case .incoming: client.cancelIncoming()
        case .none: break
        }
    }
    package func acceptFiles() { client.acceptIncoming() }
    package func declineFiles() { client.declineIncoming() }

    public func connect(address raw: String) throws {
        let address = try AddressParser.parse(raw).get()
        beginAttempt(typed: raw)
        dial(address, name: raw)
    }
    private func dial(_ address: ParsedAddress, name raw: String) {
        let port = address.port ?? 7455
        let endpoint = NWEndpoint.hostPort(host: .init(address.host), port: .init(rawValue: UInt16(port))!)
        // Port 7455 is the remote (TLS) door. Another port tries TLS first and, if the peer cannot
        // speak it, retries once as plain: before this, any other port was always dialed plain.
        _ = client.connect(to: endpoint, name: raw, trust: TypedAddressDialPolicy.initialTrust(),
                           typedCustomPort: address.port)
    }
    public func reportVideoSize(_ size: CGSize) { client.videoSize = size; client.pointerFrameChanged(); client.renderPointer() }
    public var receivedBytes: Int { client.receivedBytes }
    /// Hardware Mission Control/Apps keys use the same capability-gated host actions as iOS gestures.
    public func missionControl() { _ = client.sendGesture(.swipeUp, fingers: 3) }
    public func showApps() { _ = client.sendGesture(.pinch, fingers: 4) }
    /// A gesture from the stream window (its Gestures menu, or a stroke on this Mac's trackpad), to the host as
    /// kind 28, on the same terms as the phones' (StreamClient.sendGesture). True when it went.
    @_spi(iOSApp) @discardableResult
    public func sendGesture(_ gesture: TrackpadGestures.Gesture, fingers: Int) -> Bool { client.sendGesture(gesture, fingers: fingers) }
    public func nextDisplay() { client.tapDesktop() }
    public func requestKeyframe() { client.sendKeyframeRequest() }

    // Recording the stream (StreamClient+Recording, ViewerRecordings).
    /// Start Recording: 3, 2, 1 in the toolbar, then the light; Cancel during the count, Stop after it.
    public func startRecording() { client.startRecording() }
    public func stopRecording() {
        if case .counting = client.recording.phase { client.stopRecording(.cancel) } else { client.stopRecording(.stop) }
    }
    /// Record Sound (the phones' key, on unless turned off): read when the next recording starts.
    public var recordSound: Bool {
        get { UserDefaults.standard.object(forKey: StreamClient.recordSoundKey) as? Bool ?? true }
        set { UserDefaults.standard.set(newValue, forKey: StreamClient.recordSoundKey); publish() }
    }
    public var onPointer: ((CGPoint?) -> Void)? {
        get { client.onPointerChange }
        set { client.onPointerChange = newValue; client.renderPointer() }
    }
    public struct Cursor {
        public let imageData: Data
        public let hotspot: CGPoint
        public let size: CGSize
    }
    public var onCursor: ((Cursor?) -> Void)? {
        didSet {
            client.onCursorShapeChange = { [weak self] shape in
                self?.onCursor?(shape.map { Cursor(imageData: Self.cursorData($0.image), hotspot: $0.hotspot, size: $0.size) })
            }
            client.onCursorShapeChange?(client.cursorShape)
        }
    }
    private static func cursorData(_ image: Platform.Image) -> Data {
        #if canImport(UIKit)
        return image.pngData() ?? Data()
        #else
        return image.tiffRepresentation ?? Data()
        #endif
    }
    public var savedHosts: [(id: String, name: String)] { client.savedMacs.filter { Self.allowSelf || $0.macID != Self.localHost.id }.map { ($0.macID, $0.name) } }

    /// Multiple Mac viewer sessions share the same paired identities and their groups. Opt in only for
    /// the windowed viewer, so a pairing, last-connected or group update reaches every session before
    /// another session persists its own copy of that list.
    package func observeViewerSavedHosts() {
        guard savedHostsSubscription == nil else { return }
        savedHostsSubscription = NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification)
            .sink { [weak self] _ in
                guard let self else { return }
                let refresh = { [weak self] in
                    guard let self else { return }
                    // Groups first: a saved list stored below drops the groups of hosts it no longer has.
                    self.reloadGroups()
                    guard !self.client.savedMacsSeeded else { return }
                    let saved = SavedMacs.decode(UserDefaults.standard.string(forKey: SavedMacs.defaultsKey))
                    guard saved != self.client.savedMacs else { return }
                    self.client.savedMacs = saved
                    self.client.recomputeMacs()
                }
                if Thread.isMainThread { refresh() }
                else { DispatchQueue.main.async(execute: refresh) }
            }
    }

    /// Each saved host's group, the phones' (ConnectionList): host ID → name.
    package var groups: [String: String] { client.macGroups }
    /// Puts a saved host in a group, or in none for nil (ConnectionList.settingGroup). Read again from the
    /// defaults first: another viewer window's client may have changed them since.
    package func setGroup(_ group: String?, for hostID: String) {
        reloadGroups()
        client.setGroup(group, for: hostID)
    }
    private func reloadGroups() {
        guard !client.macGroupsSeeded else { return }
        let stored = ConnectionList.decodeGroups(UserDefaults.standard.string(forKey: ConnectionList.groupsKey))
        if stored != client.macGroups { client.macGroups = stored }
    }

    package var viewerSavedHosts: [(id: String, name: String, lastConnected: Date?)] {
        client.savedMacs.map { ($0.macID, $0.name, $0.lastConnectedAt) }
    }

    // MARK: The automatic reconnect (ViewerReconnectPolicy)

    /// A dial the person asked for: any reconnect or given-up line before it is over.
    private func beginAttempt(typed: String?) {
        endReconnect()
        stopped = nil
        typedAddress = typed
    }

    private var reconnectState: Reconnect? {
        // The end's own words between dials; none while a dial is under way, whose "Reconnecting to…" the title says.
        if lostAt != nil, !client.connected { return .trying(host: lostHost, line: ViewerReconnectPolicy.line(lost: lostLine, dialing: client.connection != nil)) }
        return stopped
    }

    /// At each change of the client: a session that just ended starts the reconnect GoodbyePolicy allows, and
    /// one that connected ends it. Main thread.
    private func followReconnect() {
        let c = client
        if c.connected {
            if lostAt != nil { endReconnect() }
            stopped = nil
            wasConnected = true
            return
        }
        if wasConnected {
            wasConnected = false
            let r = c.reconnect
            route = ViewerReconnectPolicy.route(pending: r != nil, saved: r?.macID.flatMap { c.savedMac($0) } != nil,
                                                bonjourName: r?.bonjourName, typedAddress: typedAddress)
            guard route != .none else { return }
            lostAt = ProcessInfo.processInfo.systemUptime
            lostHost = r?.name ?? c.hostName
            lostLine = c.status
            addressDials = 0
            after(ViewerReconnectPolicy.cap) { [weak self] in self?.giveUp() }
            if case .address(let raw) = route { scheduleAddressDial(raw) }
            #if DEBUG
            print("viewer reconnect: \(lostHost) lost; \(route)")
            #endif
            return
        }
        // The client's own reconnect ended without a session (a host that removed this device, another key):
        // its line stays, and the window shows its ended screen.
        if lostAt != nil, route == .client, c.reconnect == nil, c.connection == nil { endReconnect() }
    }

    private func scheduleAddressDial(_ raw: String) {
        after(ViewerReconnectPolicy.addressDelay(failures: addressDials)) { [weak self] in
            guard let self, self.lostAt != nil, !self.client.connected else { return }
            if self.client.connection == nil, let address = try? AddressParser.parse(raw).get() {
                self.addressDials += 1
                self.dial(address, name: raw)
            }
            self.scheduleAddressDial(raw)
        }
    }

    private func giveUp() {
        guard lostAt != nil, !client.connected else { return }
        let host = lostHost
        endReconnect()
        client.disconnect()
        stopped = .stopped(host: host, line: ViewerReconnectPolicy.stoppedLine(host: host))
        publish()
    }

    private func endReconnect() {
        reconnectTimers.forEach { $0.cancel() }
        reconnectTimers = []
        lostAt = nil
        route = .none
    }

    private func after(_ seconds: Double, _ body: @escaping () -> Void) {
        let work = DispatchWorkItem(block: body)
        reconnectTimers.append(work)
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds, execute: work)
    }

    private func publish() { state = Self.snapshot(client, reconnect: reconnectState) }

    private static func snapshot(_ c: StreamClient, reconnect: Reconnect?) -> State {
        let pairing: Pairing
        switch c.pairing {
        case .idle: pairing = .idle
        case .working(let name): pairing = .working(name)
        case .failed(let problem): pairing = .failed(problem.text)
        case .paired(let name): pairing = .paired(name)
        }
        let stats = c.linkStats.map { Stats(fps: $0.fps, frameAgeMs: $0.frameAge?.median, rttMs: $0.rtt?.median,
            frameAgeMaxMs: $0.frameAge?.max, rttMaxMs: $0.rtt?.max, audioBehindMs: $0.soundBehindMs, audioLate: $0.soundLate) }
        var state = State(status: c.status, connected: c.connected,
                     hosts: c.macs.filter { c.excludedHostID == nil || $0.savedID != c.excludedHostID }.map { Host(id: $0.id, name: $0.name, savedID: $0.savedID, route: $0.route.rawValue, os: $0.os) },
                     windows: c.windows, apps: c.apps, activeSource: c.active, videoSize: c.videoSize,
                     hostSettings: c.settings.host, hostInfo: c.macInfo,
                     hostOS: c.macInfo?.os ?? c.settings.host?.os ?? "macos", pairing: pairing, pairingHost: c.homeAsk?.name, stats: stats, reconnect: reconnect)
        state.soundMuted = c.soundMuted
        state.hostSound = HostSound(hasSound: c.macHasSound, sendAudio: c.settings.displayed?.sendAudio)
        state.hostTakesClipboard = ClipboardPolicy.hostTakes(c.hostClipboard)
        state.hostTakesImages = ClipboardPolicy.hostTakesImages(c.hostClipboard)
        state.settingsShown = c.settings.displayed
        state.settingsPending = Set(SettingsField.allCases.filter { c.settings.pendingSince($0) != nil })
        state.settingsProblem = c.settingsProblem
        state.clipboardNote = c.clipboardNote.map { ClipboardNoteText(text: $0.text, warning: $0.warning, at: $0.at) }
        state.thumbnails = c.thumbnails
        state.icons = c.icons
        state.desktopDisplays = c.hostDesktopDisplays
        state.desktopDisplay = c.hostDesktopDisplay
        state.locked = c.lockView ? nil : c.lockWhy
        state.sendFiles = c.filesOffering
        state.getFiles = c.filesGetting
        state.filesChip = ViewerFiles.chip(out: c.fileOut, incoming: c.fileIn, host: c.macInfo?.name ?? c.hostName)
        state.lockShade = c.lockShade
        state.lockView = c.lockView
        state.hostMenus = c.menus.top
        state.hostGestures = c.hostGestures
        state.hostPencil = c.hostPencil
        state.textScaleOffersOff = c.textScaleOffersOff
        state.textScaleSelectable = c.textScaleSelectable
        state.textScaleUnavailableHint = c.textScaleUnavailableHint
        state.recording = c.recording
        state.recordingRow = c.recordingRow
        state.recordSoundRow = RecordingPolicy.soundRow(macHasSound: c.macHasSound, sendAudio: c.settings.displayed?.sendAudio)
        state.recordingNote = c.recordingNote
        #if os(macOS)
        state.recordingMovies = c.recordingMovies
        #endif
        return state
    }
}
