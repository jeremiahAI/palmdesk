import AppKit
import ApplicationServices
import CoreGraphics

/// Presses an Electron app's own View › Zoom In and Zoom Out for Aa where its window would not take the
/// size Aa asked (AppZoom has the rule and why), and takes every press back when the window stops
/// streaming, Aa no longer needs it, or Sill quits.
///
/// Only Electron apps: their Zoom In scales the page and nothing else, and ⌘+ is Zoom In in all of them.
/// In a native app ⌘+ can be Bigger, which changes the document's font. The presses go through
/// Accessibility (AXPress on the menu item, found by its ⌘ key, not its title, which is translated), and
/// only while the app is frontmost with the streamed window focused: an Electron app zooms its focused
/// window and does nothing while in the background (tried on GitHub Desktop and read in Claude's
/// menu code, 2026-12-18), so a press made then would be counted and never happen. Until the window is
/// focused the presses wait; `settle` runs at every catalog poll and every app activation.
///
/// Taken back exactly where it can be: an app whose Actual Size (⌘0) is disabled at its own zoom (Claude
/// enables it only off zoom level 0) was at its own size before the first press, so ⌘0 takes every press
/// back however many went through (Zoom In stops at the app's largest zoom, and a press past it changes
/// nothing). Otherwise Zoom Out is pressed as many times as Zoom In was, which overshoots only where an
/// app already near its largest zoom stopped some presses.
///
/// Presses are worked out when the ask changes (Aa, a rotation, a new panel), not at every poll: should
/// an app widen its minimum as it zooms, a poll would read the wider window as more to make up and climb
/// to the cap.
///
/// What it costs: the app's zoom changes on the Mac too, for that window (the window is on Sill's
/// virtual display, or sized to the device already, so the Mac's view of it was the device's anyway);
/// Claude keeps a zoom level across launches, so if Sill dies before it takes the presses back, the
/// window stays zoomed until View › Actual Size. A window that stops streaming while another app is in
/// front is zoomed back the next time it is focused, as long as Sill runs.
@MainActor
final class AppZoomer {
    /// A window and the presses it has (`applied`) and should have (`wanted`) for the ask they were worked
    /// out for (`asked`); `resets` once known: whether ⌘0 takes the presses back exactly.
    private struct Held {
        let windowID: CGWindowID
        let pid: pid_t
        let appName: String
        let title: String
        var asked: CGSize?
        var applied: Int
        var wanted: Int
        var resets: Bool?
    }
    /// The streamed window, and windows that stopped streaming with presses still to take back.
    private var held: [Held] = []
    private var activation: NSObjectProtocol?
    /// Whether the host may act on windows now (LockPolicy): nothing is pressed while not.
    var mayAct: () -> Bool = { true }
    /// The frontmost app's process: AppKit's where its run loop runs, else the topmost window's (the CLI).
    var frontmostPID: () -> pid_t? = { NSWorkspace.shared.frontmostApplication?.processIdentifier }

    init() {
        // Not assumeIsolated (CLAUDE.md: never in core code; the CLI can drain the main queue on a worker thread).
        activation = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor [weak self] in self?.settle() }
        }
    }

    /// The streamed window, the size the host asked for it (nil: nothing to make up, as with Aa Off in
    /// regular mode, a window the host did not size, or one in full screen) and the size it took; or no
    /// window streams (`window` nil). Every other window's presses are to be taken back.
    func want(_ window: Streamed?, asked: CGSize?, took: CGSize) {
        for i in held.indices where held[i].windowID != window?.windowID { held[i].wanted = 0 }
        if let window, Self.isElectron(window.pid) {
            let presses = asked.map { AppZoom.presses(asked: $0, took: took) } ?? 0
            if let i = held.firstIndex(where: { $0.windowID == window.windowID }) {
                // The same ask with presses made: they stand (the window may have widened with the zoom).
                if !(held[i].asked == asked && held[i].applied > 0 && asked != nil) { held[i].wanted = presses }
                held[i].asked = asked
            } else if presses > 0 {
                held.append(Held(windowID: window.windowID, pid: window.pid, appName: window.appName, title: window.title,
                                 asked: asked, applied: 0, wanted: presses, resets: nil))
            }
        }
        settle()
    }

    /// Makes the presses owed by any window that is focused in the frontmost app now; forgets a window
    /// whose app has quit (its zoom went with it, or is the app's to keep).
    func settle() {
        held.removeAll { $0.applied == 0 && $0.wanted == 0 }
        guard !held.isEmpty, mayAct(), AXIsProcessTrusted() else { return }
        held.removeAll { NSRunningApplication(processIdentifier: $0.pid) == nil }
        guard let front = frontmostPID() else { return }
        for i in held.indices where held[i].pid == front {
            guard let focused = Self.focusedWindow(of: front), Self.matches(focused, held[i].windowID, title: held[i].title) else { continue }
            // A full-screen window fills the display whatever Aa asks: its presses are taken back while it is.
            let target = WindowSizer.isFullScreen(focused) ? 0 : held[i].wanted
            guard held[i].applied != target else { continue }
            if held[i].applied == 0 {
                // Before the first press: is the app at its own size, so ⌘0 can take every press back?
                held[i].resets = Self.zoomItem(pid: front, actualSize: true).map { !Self.enabled($0) } ?? false
            }
            if target == 0, held[i].resets == true, let reset = Self.zoomItem(pid: front, actualSize: true),
               AXUIElementPerformAction(reset, kAXPressAction as CFString) == .success {
                Stats.shared.bump("zoom.out")
                print("Zoom for Aa: \(held[i].appName) back to Actual Size (\(held[i].applied) step\(held[i].applied == 1 ? "" : "s") taken back)")
                held[i].applied = 0
                continue
            }
            let change = AppZoom.change(applied: held[i].applied, wanted: target)
            let made = Self.press(pid: front, direction: change > 0 ? 1 : -1, times: abs(change))
            held[i].applied += change > 0 ? made : -made
            if made > 0 {
                Stats.shared.bump(change > 0 ? "zoom.in" : "zoom.out")
                print("Zoom for Aa: \(held[i].appName) \(change > 0 ? "zoomed in" : "zoomed out") \(made) step\(made == 1 ? "" : "s"), "
                      + "\(held[i].applied) now (wanted \(target))")
            }
            if made < abs(change) {
                print("Zoom for Aa: \(held[i].appName) has no ⌘\(change > 0 ? "+" : "-") menu item to press; leaving its zoom at \(held[i].applied) steps.")
                held[i].wanted = held[i].applied
            }
        }
        held.removeAll { $0.applied == 0 && $0.wanted == 0 }
    }

    /// Sill quits: whatever can be taken back now is; a window not focused keeps its zoom, said in a line.
    func quit() {
        for i in held.indices { held[i].wanted = 0 }
        settle()
        for h in held where h.applied != 0 {
            print("Zoom for Aa: \(h.appName) keeps \(h.applied) zoom step\(h.applied == 1 ? "" : "s") (it was not in front); View › Actual Size undoes it.")
        }
        held.removeAll()
    }

    // MARK: Accessibility

    /// The streamed window as the zoomer needs it.
    struct Streamed {
        let windowID: CGWindowID
        let pid: pid_t
        let appName: String
        let title: String
    }

    private static var electron: [pid_t: Bool] = [:]

    /// Whether the app is an Electron app: Electron Framework.framework in its bundle.
    static func isElectron(_ pid: pid_t) -> Bool {
        if let known = electron[pid] { return known }
        let url = NSRunningApplication(processIdentifier: pid)?.bundleURL?
            .appendingPathComponent("Contents/Frameworks/Electron Framework.framework")
        let yes = url.map { FileManager.default.fileExists(atPath: $0.path) } ?? false
        electron[pid] = yes
        return yes
    }

    private static func focusedWindow(of pid: pid_t) -> AXUIElement? {
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 0.5)
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(app, kAXFocusedWindowAttribute as CFString, &value) == .success,
              let value, CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
        return (value as! AXUIElement)
    }

    /// Whether the AX window is the window server's `id`: their frames agree (WindowSizer's tolerance).
    private static func matches(_ element: AXUIElement, _ id: CGWindowID, title: String) -> Bool {
        // Two windows of one app at one frame (stacked new windows) are told apart by title, as WindowSizer's match does.
        if !title.isEmpty, let axTitle = string(element, kAXTitleAttribute), !axTitle.isEmpty, axTitle != title { return false }
        guard let f = WindowSizer.frame(of: element), let b = WindowSizer.liveBounds(of: id) else { return false }
        let t = WindowSizer.frameTolerance
        return abs(f.minX - b.minX) <= t && abs(f.minY - b.minY) <= t && abs(f.width - b.width) <= t && abs(f.height - b.height) <= t
    }

    /// Presses the app's ⌘+ (`direction` 1) or ⌘- menu item up to `times` times; how many went through.
    private static func press(pid: pid_t, direction: Int, times: Int) -> Int {
        guard times > 0, let item = zoomItem(pid: pid, direction: direction) else { return 0 }
        var made = 0
        for n in 0..<times {
            // A moment between presses: Claude reads its zoom level back after each (an await), and a press that
            // landed first would be stepped from the same level.
            if n > 0 { usleep(20_000) }
            if AXUIElementPerformAction(item, kAXPressAction as CFString) == .success { made += 1 }
        }
        return made
    }

    /// The enabled menu item whose ⌘ key zooms in `direction` (AppZoom.direction), anywhere in the menu bar;
    /// with `actualSize`, Actual Size's (⌘0), enabled or not.
    private static func zoomItem(pid: pid_t, direction: Int = 0, actualSize: Bool = false) -> AXUIElement? {
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 0.5)
        guard let bar = element(app, kAXMenuBarAttribute) else { return nil }
        for top in children(bar) {
            for menu in children(top) {
                for item in children(menu) {
                    let char = string(item, kAXMenuItemCmdCharAttribute)
                    let modifiers = number(item, kAXMenuItemCmdModifiersAttribute)
                    if actualSize {
                        if AppZoom.isActualSize(cmdChar: char, modifiers: modifiers) { return item }
                        continue
                    }
                    guard AppZoom.direction(cmdChar: char, modifiers: modifiers) == direction, enabled(item) else { continue }
                    return item
                }
            }
        }
        return nil
    }

    private static func value(_ e: AXUIElement, _ attribute: String) -> CFTypeRef? {
        var v: CFTypeRef?
        return AXUIElementCopyAttributeValue(e, attribute as CFString, &v) == .success ? v : nil
    }
    private static func element(_ e: AXUIElement, _ attribute: String) -> AXUIElement? {
        guard let v = value(e, attribute), CFGetTypeID(v) == AXUIElementGetTypeID() else { return nil }
        return (v as! AXUIElement)
    }
    private static func children(_ e: AXUIElement) -> [AXUIElement] {
        (value(e, kAXChildrenAttribute) as? [AXUIElement]) ?? []
    }
    private static func enabled(_ e: AXUIElement) -> Bool { number(e, kAXEnabledAttribute) != 0 }
    private static func string(_ e: AXUIElement, _ attribute: String) -> String? { value(e, attribute) as? String }
    private static func number(_ e: AXUIElement, _ attribute: String) -> Int? { (value(e, attribute) as? NSNumber)?.intValue }
}
