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
    private(set) var field: SystemPrompts.Up?
    var mayReadField: () -> Bool = { false }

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
                if current != nil || field != nil { current = nil; field = nil; onChange?(nil) }
            }
        }
    }

    private func poll() {
        let next = Self.read()
        let nextField = next == nil && mayReadField() ? Self.focusedField() : nil
        guard next != current || nextField != field else { return }
        current = next
        field = nextField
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
        var up = SystemPrompts.detect(windows, displays: displays)
        if up?.kind == .touchID, let window = sheetWindow("coreautha") {
            var remaining = 40
            if descendants(window, attributeName: kAXSubroleAttribute, role: "AXSecureTextField", remaining: &remaining) != nil {
                up?.kind = .password
                up?.app = sheetApp("coreautha")
            }
        }
        // SecurityAgent keeps its windows out of accessibility (measured 2026-12-20), so its sheets name no app.
        return up
    }

    /// The Mac as a password arrives: secure input, and whether the focused element anywhere is a password field.
    func reading(lockScreen: Bool) -> (reading: SecretGate.Reading, shown: SystemPrompts.Up?) {
        let sheet = Self.read()
        let focusedSecure = Self.focusedIsSecure()
        let field = focusedSecure ? SystemPrompts.Up(kind: .field, display: nil) : nil
        let reading = SecretGate.Reading(secureInput: IsSecureEventInputEnabled(), focusedSecure: focusedSecure,
                                         sheetUp: sheet != nil, lockScreen: lockScreen)
        return (reading, SystemPrompts.shown(sheet: sheet, lockScreen: lockScreen, field: field))
    }

    private static func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else { return nil }
        return value
    }

    private static func element(_ value: CFTypeRef?) -> AXUIElement? {
        guard let value, CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
        return unsafeBitCast(value, to: AXUIElement.self)
    }

    private static func descendants(_ root: AXUIElement, attributeName: String = kAXRoleAttribute, role: String, remaining: inout Int) -> AXUIElement? {
        guard remaining > 0 else { return nil }
        remaining -= 1
        if attribute(root, attributeName) as? String == role { return root }
        for child in attribute(root, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
            if let found = descendants(child, attributeName: attributeName, role: role, remaining: &remaining) { return found }
        }
        return nil
    }

    private static func sheetWindow(_ owner: String) -> AXUIElement? {
        guard AXIsProcessTrusted(),
              let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]],
              let window = windows.first(where: {
                  $0[kCGWindowOwnerName as String] as? String == owner &&
                  ($0[kCGWindowLayer as String] as? Int ?? 0) >= SystemPrompts.minLayer
              }), let pid = window[kCGWindowOwnerPID as String] as? pid_t else { return nil }
        let root = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(root, 0.1)
        return element(attribute(root, kAXFocusedWindowAttribute)) ?? (attribute(root, kAXWindowsAttribute) as? [AXUIElement])?.first
    }

    private static func sheetApp(_ owner: String) -> String? {
        guard let window = sheetWindow(owner) else { return nil }
        var remaining = 30
        guard let label = descendants(window, role: kAXStaticTextRole, remaining: &remaining) else { return nil }
        let text = attribute(label, kAXValueAttribute) as? String ?? attribute(label, kAXTitleAttribute) as? String
        return text.flatMap(SystemPrompts.askingApp)
    }

    func usePassword(_ action: PromptAction) {
        guard SystemPrompts.allows(action, sheet: Self.read()), let window = Self.sheetWindow("coreautha") else { return }
        var remaining = 40
        func press(_ node: AXUIElement) -> Bool {
            guard remaining > 0 else { return false }
            remaining -= 1
            if Self.attribute(node, kAXRoleAttribute) as? String == kAXButtonRole,
               (Self.attribute(node, kAXTitleAttribute) as? String)?.hasPrefix("Use Password") == true {
                return AXUIElementPerformAction(node, kAXPressAction as CFString) == .success
            }
            return (Self.attribute(node, kAXChildrenAttribute) as? [AXUIElement] ?? []).contains(where: press)
        }
        _ = press(window)
    }

    private static func focusedField() -> SystemPrompts.Up? {
        guard AXIsProcessTrusted(), let app = NSWorkspace.shared.frontmostApplication else { return nil }
        let root = AXUIElementCreateApplication(app.processIdentifier)
        AXUIElementSetMessagingTimeout(root, 0.1)
        guard let focused = element(attribute(root, kAXFocusedUIElementAttribute)),
              attribute(focused, kAXSubroleAttribute) as? String == "AXSecureTextField" else { return nil }
        var site: String?
        var ancestor: AXUIElement? = focused
        for _ in 0..<30 {
            guard let node = ancestor else { break }
            if attribute(node, kAXRoleAttribute) as? String == "AXWebArea" {
                let url = attribute(node, kAXURLAttribute)
                site = (url as? URL)?.host ?? (url as? String).flatMap { URL(string: $0)?.host }
                break
            }
            ancestor = element(attribute(node, kAXParentAttribute))
        }
        return .init(kind: .field, display: nil, app: app.localizedName, site: site)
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
