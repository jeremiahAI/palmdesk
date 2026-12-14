import LocalAuthentication
import Security
import Network
import Combine
import Foundation
import StreamProtocol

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
        /// The Mac viewer's sound and clipboard (ViewerSync): this session's Mute, what the host says of its
        /// Send Audio, whether it takes the clipboard and images, and the clipboard's note of the moment.
        public var soundMuted = false
        public var hostSound = HostSound.none
        public var hostTakesClipboard = false
        public var hostTakesImages = false
        public var clipboardNote: ClipboardNoteText? = nil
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
        let context = LAContext()
        context.interactionNotAllowed = true
        var key: CFTypeRef?
        let query: [String: Any] = [kSecClass as String: kSecClassKey,
            kSecAttrApplicationTag as String: Data("me.saffer.sill.remote.host-key".utf8),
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
            kSecAttrService as String: "me.saffer.sill.remote", kSecAttrAccount as String: "recognition-key",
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

    public init() {
        let client = StreamClient()
        self.client = client
        if !Self.allowSelf {
            client.excludedHostID = Self.localHost.id
            client.excludedRecognitionKey = Self.localHost.recognition
        }
        state = Self.snapshot(client)
        // Finish the optional renderer's lazy installation before callers attach their frame callbacks.
        _ = client.display
        reporter.attach(to: client)
        subscription = client.objectWillChange.sink { [weak self] in
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                self.state = Self.snapshot(self.client)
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
        client.connect(to: host)
    }
    public func connectSaved(_ macID: String) {
        if let host = client.macs.first(where: { $0.savedID == macID && $0.route != .remote }) {
            client.connect(to: host)
        } else { client.connectRemotely(macID) }
    }
    public func pair(code: String, address: String) { client.pairTyped(code: code, address: address, overlay: false) }
    public func pair(link: PairLink) {
        if client.homeAsk?.phase == .shown { client.pairLinkAtHome(link, overlay: false, scanned: false) }
        else { client.pair(link: link, overlay: false) }
    }
    public func pairHome(code: String) { client.pairHome(code: code) }
    public func cancelPairing() { client.cancelPairing() }
    public func disconnect() { client.disconnect() }
    public func selectSource(_ source: StreamSource) { client.select(source) }
    public func synchronizeInput(completion: @escaping (Bool) -> Void) { client.synchronizeInput(completion: completion) }
    /// Modifier bits are exact wire flags; the native UI maps host-specific shortcuts before calling.
    public func sendInput(_ input: InputEvent) { client.sendInput(input) }
    public func sendViewport(_ viewport: Viewport) { client.sendViewport(viewport) }
    public func changeSettings(_ change: HostSettingsChange) { client.changeSettings(change) }
    public func setSoundMuted(_ muted: Bool) { client.setSoundMuted(muted) }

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
    package func windowKey(_ key: Bool) { client.viewerWindowKey(key) }
    /// The clipboard changed while the stream window is key.
    package func clipboardMayHaveChanged() { client.sendViewerClipboard() }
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
        if StreamClient.clipboardOn { client.sendViewerClipboard() }
    }

    public func connect(address raw: String) throws {
        let address = try AddressParser.parse(raw).get()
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
    public func nextDisplay() { client.tapDesktop() }
    public func requestKeyframe() { client.sendKeyframeRequest() }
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

    /// Multiple Mac viewer sessions share the same paired identities. Opt in only for the
    /// windowed viewer, so a pairing or last-connected update reaches every session before
    /// another session persists its own copy of that list.
    package func observeViewerSavedHosts() {
        guard savedHostsSubscription == nil else { return }
        savedHostsSubscription = NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification)
            .sink { [weak self] _ in
                guard let self else { return }
                let refresh = { [weak self] in
                    guard let self, !self.client.savedMacsSeeded else { return }
                    let saved = SavedMacs.decode(UserDefaults.standard.string(forKey: SavedMacs.defaultsKey))
                    guard saved != self.client.savedMacs else { return }
                    self.client.savedMacs = saved
                    self.client.recomputeMacs()
                }
                if Thread.isMainThread { refresh() }
                else { DispatchQueue.main.async(execute: refresh) }
            }
    }

    package var viewerSavedHosts: [(id: String, name: String, lastConnected: Date?)] {
        client.savedMacs.map { ($0.macID, $0.name, $0.lastConnectedAt) }
    }

    private static func snapshot(_ c: StreamClient) -> State {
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
                     hostOS: c.macInfo?.os ?? c.settings.host?.os ?? "macos", pairing: pairing, pairingHost: c.homeAsk?.name, stats: stats)
        state.soundMuted = c.soundMuted
        state.hostSound = HostSound(hasSound: c.macHasSound, sendAudio: c.settings.displayed?.sendAudio)
        state.hostTakesClipboard = ClipboardPolicy.hostTakes(c.hostClipboard)
        state.hostTakesImages = ClipboardPolicy.hostTakesImages(c.hostClipboard)
        state.clipboardNote = c.clipboardNote.map { ClipboardNoteText(text: $0.text, warning: $0.warning, at: $0.at) }
        return state
    }
}
