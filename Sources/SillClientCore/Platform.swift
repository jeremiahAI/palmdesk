import Foundation
import CoreGraphics
import StreamProtocol
#if canImport(UIKit)
import UIKit
#elseif canImport(AppKit)
import AppKit
#endif

/// Native services used by the session, kept out of the transport and wire layers.
@_spi(iOSApp) public enum Platform {
    public static var voiceOverRunning: Bool {
        #if DEBUG
        if UserDefaults.standard.bool(forKey: "SillVoiceOver") { return true }
        #endif
        return Accessibility.isVoiceOverRunning
    }
    public static var hardwareIdentifier: String {
        if let simulated = ProcessInfo.processInfo.environment["SIMULATOR_MODEL_IDENTIFIER"] { return "\(simulated) simulator" }
        var info = utsname(); uname(&info)
        return withUnsafeBytes(of: &info.machine) { String(decoding: $0.prefix(while: { $0 != 0 }), as: UTF8.self) }
    }
    public static let statsDeviceName: String = {
        let id = hardwareIdentifier
        return id.isEmpty ? deviceName : "\(deviceName) (\(id))"
    }()
    #if canImport(UIKit)
    public typealias Image = UIImage
    public typealias Application = UIApplication
    public typealias BackgroundTask = UIBackgroundTaskIdentifier
    public typealias Accessibility = UIAccessibility
    public typealias Feedback = UINotificationFeedbackGenerator
    public typealias Pasteboard = UIPasteboard
    public static var deviceName: String { UIDevice.current.name }
    public static var isPhone: Bool { UIDevice.current.userInterfaceIdiom == .phone }
    public static let wireName = "ios"
    public static let activeNotifications = [UIApplication.didBecomeActiveNotification, UIScene.didActivateNotification]
    public static let inactiveNotifications = [UIApplication.willResignActiveNotification, UIScene.willDeactivateNotification]
    public static let sceneBackgroundNotification = UIScene.didEnterBackgroundNotification
    public static var maximumFPS: Int { max(30, screen?.maximumFramesPerSecond ?? 60) }
    private static var screen: UIScreen? {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        return (scenes.first { $0.activationState == .foregroundActive } ?? scenes.first)?.screen
    }
    public static func screenFacts() -> ViewportScreen? {
        guard let screen else { return nil }
        return ViewportScreen(pixelWidth: Int(screen.nativeBounds.width.rounded()),
                              pixelHeight: Int(screen.nativeBounds.height.rounded()), scale: Double(screen.scale), phone: isPhone)
    }
    public static func image(_ cgImage: CGImage, scale: CGFloat) -> Image { UIImage(cgImage: cgImage, scale: scale, orientation: .up) }
    #else
    public typealias Image = NSImage
    public static var deviceName: String { Host.current().localizedName ?? "Mac" }
    public static let isPhone = false
    public static let wireName = "macos"
    public static let activeNotifications = [NSApplication.didBecomeActiveNotification]
    public static let inactiveNotifications = [NSApplication.willResignActiveNotification]
    public static let sceneBackgroundNotification = NSApplication.didHideNotification
    public static var maximumFPS: Int { max(30, NSScreen.main?.maximumFramesPerSecond ?? 60) }
    public static func screenFacts() -> ViewportScreen? {
        guard let screen = NSScreen.main else { return nil }
        let scale = screen.backingScaleFactor
        return ViewportScreen(pixelWidth: Int((screen.frame.width * scale).rounded()),
                              pixelHeight: Int((screen.frame.height * scale).rounded()), scale: Double(scale), phone: false)
    }
    public static func image(_ cgImage: CGImage, scale: CGFloat) -> Image {
        NSImage(cgImage: cgImage, size: CGSize(width: CGFloat(cgImage.width) / scale, height: CGFloat(cgImage.height) / scale))
    }
    public enum BackgroundTask: Equatable { case invalid, active }
    public final class Application {
        public static let shared = Application()
        public enum State { case active, inactive, background }
        public var applicationState: State { NSApplication.shared.isActive ? .active : .inactive }
        public static let didBecomeActiveNotification = NSApplication.didBecomeActiveNotification
        public static let willResignActiveNotification = NSApplication.willResignActiveNotification
        public static let willEnterForegroundNotification = NSApplication.didUnhideNotification
        public static let didEnterBackgroundNotification = NSApplication.didHideNotification
        public static let protectedDataWillBecomeUnavailableNotification = Notification.Name("Palmdesk.macProtectedDataUnavailable")
        public func beginBackgroundTask(withName: String, expirationHandler: (() -> Void)? = nil) -> BackgroundTask { .active }
        public func endBackgroundTask(_ task: BackgroundTask) {}
    }
    public enum Accessibility {
        public enum Notification { case announcement }
        public static let voiceOverStatusDidChangeNotification = NSWorkspace.accessibilityDisplayOptionsDidChangeNotification
        public static var isVoiceOverRunning: Bool { NSWorkspace.shared.isVoiceOverEnabled }
        public static func post(notification: Notification, argument: Any?) {
            guard let text = argument as? String else { return }
            NSAccessibility.post(element: NSApplication.shared, notification: .announcementRequested,
                                 userInfo: [.announcement: text, .priority: NSAccessibilityPriorityLevel.medium.rawValue])
        }
    }
    public struct Feedback {
        public enum Kind { case warning, success, error }
        public func notificationOccurred(_ kind: Kind) {}

        public init() {  }
    }
    public final class Pasteboard {
        public static let general = Pasteboard()
        public enum OptionsKey: Hashable { case localOnly, expirationDate }
        /// TEST ONLY: a loopback test (`SILL_TEST_LOOPBACK=1`) may name its own pasteboard
        /// (`SILL_TEST_PASTEBOARD`, as a `--synthetic` host takes it), so a live check never touches the
        /// clipboard of the person at the Mac.
        private let board: NSPasteboard = {
            let env = ProcessInfo.processInfo.environment
            guard env["SILL_TEST_LOOPBACK"] == "1", let name = env["SILL_TEST_PASTEBOARD"], !name.isEmpty
            else { return .general }
            return NSPasteboard(name: NSPasteboard.Name(name))
        }()
        public var changeCount: Int { board.changeCount }
        public var hasStrings: Bool { board.availableType(from: [.string]) != nil }
        public var hasImages: Bool { NSImage.canInit(with: board) }
        public var string: String? { board.string(forType: .string) }
        public func setItems(_ items: [[String: Any]], options: [OptionsKey: Any]) {
            let objects = items.map { values in
                let item = NSPasteboardItem()
                for (type, value) in values {
                    if let text = value as? String { item.setString(text, forType: NSPasteboard.PasteboardType(type)) }
                    if let data = value as? Data { item.setData(data, forType: NSPasteboard.PasteboardType(type)) }
                }
                return item
            }
            // .localOnly, as the phones keep it: never to this Mac's other devices by Universal Clipboard.
            if options[.localOnly] as? Bool == true { board.prepareForNewContents(with: .currentHostOnly) }
            else { board.clearContents() }
            board.writeObjects(objects)
            // NSPasteboard keeps no expiry: Sill clears the copy itself if nothing replaced it (PasteboardExpiry).
            if let date = options[.expirationDate] as? Date {
                let expiry = PasteboardExpiry(changeCount: board.changeCount, expires: date)
                UserDefaults.standard.set(try? JSONEncoder().encode(expiry), forKey: PasteboardExpiry.key)
                expireWhenDue()
            }
        }
        public var types: [String] { board.types?.map(\.rawValue) ?? [] }
        public func data(forType type: String) -> Data? { board.data(forType: NSPasteboard.PasteboardType(type)) }
        /// A host's copy whose time has come is cleared, if nothing was copied since; one still to come is
        /// looked at again then. At launch and after each write. Main thread.
        public func expireWhenDue(now: Date = Date()) {
            let defaults = UserDefaults.standard
            guard let data = defaults.data(forKey: PasteboardExpiry.key),
                  let expiry = try? JSONDecoder().decode(PasteboardExpiry.self, from: data) else { return }
            switch expiry.step(changeCount: board.changeCount, at: now) {
            case .clear:
                board.clearContents()
                defaults.removeObject(forKey: PasteboardExpiry.key)
            case .forget:
                defaults.removeObject(forKey: PasteboardExpiry.key)
            case .wait(let seconds):
                DispatchQueue.main.asyncAfter(deadline: .now() + seconds + 0.5) { [weak self] in self?.expireWhenDue() }
            }
        }
    }
    #endif
}
#if canImport(AppKit) && !canImport(UIKit)
extension NSImage {
    @_spi(iOSApp) public func jpegData(compressionQuality: CGFloat) -> Data? {
        guard let data = tiffRepresentation, let bitmap = NSBitmapImageRep(data: data) else { return nil }
        return bitmap.representation(using: .jpeg, properties: [.compressionFactor: compressionQuality])
    }
}
#endif
