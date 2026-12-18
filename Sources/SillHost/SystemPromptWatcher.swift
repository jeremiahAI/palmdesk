import AppKit
import ApplicationServices
import Carbon
import CoreGraphics
import StreamProtocol

/// Watches the window list for macOS's password sheets (SystemPrompts) twice a second while `running`, and
/// reads what SecretGate needs when a device's password arrives. Main actor.
@MainActor
final class SystemPromptWatcher {
    var onChange: ((SystemPrompts.Up?) -> Void)?
    private(set) var current: SystemPrompts.Up?
    private var timer: DispatchSourceTimer?

    var running = false {
        didSet {
            guard running != oldValue else { return }
            if running {
                let t = DispatchSource.makeTimerSource(queue: .main)
                t.schedule(deadline: .now(), repeating: 0.5, leeway: .milliseconds(100))
                t.setEventHandler { [weak self] in MainActor.assumeIsolated { self?.poll() } }
                t.resume()
                timer = t
            } else {
                timer?.cancel()
                timer = nil
                if current != nil { current = nil; onChange?(nil) }
            }
        }
    }

    private func poll() {
        let next = Self.read()
        guard next != current else { return }
        current = next
        onChange?(next)
    }

    static func read() -> SystemPrompts.Up? {
        guard let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
                as? [[String: Any]] else { return nil }
        let windows: [SystemPrompts.Window] = list.compactMap { info in
            guard let owner = info[kCGWindowOwnerName as String] as? String,
                  SystemPrompts.owners[owner] != nil,
                  let layer = info[kCGWindowLayer as String] as? Int,
                  let b = info[kCGWindowBounds as String] as? NSDictionary,
                  let bounds = CGRect(dictionaryRepresentation: b) else { return nil }
            return SystemPrompts.Window(owner: owner, layer: layer, bounds: bounds)
        }
        guard !windows.isEmpty else { return nil }
        var ids = [CGDirectDisplayID](repeating: 0, count: 16)
        var count: UInt32 = 0
        CGGetActiveDisplayList(16, &ids, &count)
        let displays = ids.prefix(Int(count)).map { (id: $0, frame: CGDisplayBounds($0)) }
        return SystemPrompts.detect(windows, displays: displays)
    }

    /// The Mac as a password arrives: secure input, and whether the focused element anywhere is a password field.
    func reading(lockScreen: Bool) -> SecretGate.Reading {
        SecretGate.Reading(secureInput: IsSecureEventInputEnabled(), focusedSecure: Self.focusedIsSecure(),
                           sheetUp: Self.read() != nil, lockScreen: lockScreen)
    }

    private static func focusedIsSecure() -> Bool {
        let system = AXUIElementCreateSystemWide()
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(system, kAXFocusedUIElementAttribute as CFString, &raw) == .success,
              let raw, CFGetTypeID(raw) == AXUIElementGetTypeID() else { return false }
        let element = unsafeBitCast(raw, to: AXUIElement.self)
        var subrole: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXSubroleAttribute as CFString, &subrole) == .success else { return false }
        return (subrole as? String) == "AXSecureTextField"
    }
}
