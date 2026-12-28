import AppKit
import ApplicationServices
import StreamProtocol

/// Like CursorShapeWatcher, lifecycle and state belong to the main actor. AXObserver's source is
/// on the main run loop (common modes); its C callback and workspace notifications hop with Task,
/// never assumeIsolated, because the CLI can drain the main queue on a worker thread. Dispatch
/// timers also work under the CLI's dispatchMain, where the AX run-loop source may not be serviced.
/// AX reads are bounded to 0.25 s per call; only metadata is read, never the field's value.
@MainActor
final class TextFocusWatcher {
    var onChange: ((TextFocus) -> Void)?
    var frontmostPID: () -> pid_t? = { NSWorkspace.shared.frontmostApplication?.processIdentifier }
    /// The coordinator's live lock gate, checked before every AX read, including delayed ones.
    var mayRead: () -> Bool = { false }
    /// The streamed source's rect in global points (top-left origin), the one input maps into: the
    /// field and caret frames are sent as fractions of it. Nil: no frames are sent.
    var pictureRect: () -> CGRect? = { nil }
    private(set) var current = TextFocus(editable: false)
    private struct FocusPlace {
        let pid: pid_t
        let window: CFTypeRef?

        /// A window the app was too busy to name counts as the same one: only a known different window
        /// ends the hold.
        func matches(_ other: FocusPlace?) -> Bool {
            guard let other, pid == other.pid else { return false }
            if let window, let otherWindow = other.window { return CFEqual(window, otherWindow) }
            return true
        }

        /// This place, with the window `last` knew when this reading could not name it.
        func keepingWindow(of last: FocusPlace?) -> FocusPlace {
            window == nil && matches(last) ? FocusPlace(pid: pid, window: last?.window) : self
        }
    }

    private var currentPlace: FocusPlace?
    private var source: StreamSource = .none
    private var windowPID: pid_t?
    var running = false {
        didSet {
            guard running != oldValue else { return }
            if running { start() } else { stop() }
        }
    }

    private var observer: AXObserver?
    private var application: AXUIElement?
    private var observedPID: pid_t?
    private var activation: NSObjectProtocol?
    private var timer: DispatchSourceTimer?
    private var settle: DispatchSourceTimer?
    private var debounce = TextFocusDebouncer()
    private var loggedUntrusted = false
    private var manualAccessibility = ManualAccessibilityLedger()
    private var silence = TextFocusSilence()
    private var tapReads = 0
    /// The focused text element watched for caret and value changes, so its frames follow typing.
    private var observedField: AXUIElement?

    deinit {
        timer?.cancel()
        settle?.cancel()
        if let activation { NSWorkspace.shared.notificationCenter.removeObserver(activation) }
        if let observer {
            CFRunLoopRemoveSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(observer), .commonModes)
        }
    }

    func setSource(_ source: StreamSource, pid: pid_t?) {
        guard self.source != source || windowPID != pid else { return }
        self.source = source
        windowPID = pid
        disarm()
        // Forget the previous source's candidate, and its state for a device that joins meanwhile
        // (devices already told keep it until the new source's reading settles).
        tapReads &+= 1
        debounce = TextFocusDebouncer()
        currentPlace = nil
        current = TextFocus(editable: false)
        if running { poll() }
    }

    private func start() {
        activation = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: nil
        ) { [weak self] _ in
            Task { @MainActor in self?.poll() }
        }
        let t = DispatchSource.makeTimerSource(queue: .main)
        t.schedule(deadline: .now(), repeating: .milliseconds(500), leeway: .milliseconds(50))
        t.setEventHandler { [weak self] in self?.poll() }
        timer = t
        t.resume()
    }

    private func stop() {
        timer?.cancel(); timer = nil
        settle?.cancel(); settle = nil
        if let activation { NSWorkspace.shared.notificationCenter.removeObserver(activation) }
        activation = nil
        disarm()
        tapReads &+= 1
        debounce = TextFocusDebouncer()
        currentPlace = nil
        current = TextFocus(editable: false)
        onChange?(current) // the network gate withholds this too while locked
    }

    private func disarm() {
        if let observer {
            CFRunLoopRemoveSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(observer), .commonModes)
        }
        observer = nil
        observedField = nil
        application = nil
        observedPID = nil
    }

    private func arm(_ pid: pid_t?) {
        guard pid != observedPID else { return }
        disarm()
        guard let pid else { return }
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 0.25)
        askManualAccessibility(app, pid: pid)
        application = app
        observedPID = pid
        var made: AXObserver?
        let result = AXObserverCreate(pid, { _, _, _, context in
            guard let context else { return }
            let watcher = Unmanaged<TextFocusWatcher>.fromOpaque(context).takeUnretainedValue()
            Task { @MainActor [weak watcher] in watcher?.poll() }
        }, &made)
        guard result == .success, let made else { return } // polling still works
        observer = made
        let context = Unmanaged.passUnretained(self).toOpaque()
        AXObserverAddNotification(made, app, kAXFocusedUIElementChangedNotification as CFString, context)
        AXObserverAddNotification(made, app, kAXFocusedWindowChangedNotification as CFString, context)
        CFRunLoopAddSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(made), .commonModes)
    }

    private func askManualAccessibility(_ app: AXUIElement, pid: pid_t, unanswered: Bool = false) {
        if manualAccessibility.shouldAsk(pid, at: ProcessInfo.processInfo.systemUptime, unanswered: unanswered) {
            AXUIElementSetAttributeValue(app, "AXManualAccessibility" as CFString, kCFBooleanTrue)
        }
    }

    private func poll() {
        guard running else { return }
        let reading = readSourceFocus()
        // A place set while its window could not be read takes the window once it can.
        if let place = reading.place, currentPlace?.window == nil, place.matches(currentPlace) { currentPlace = place }
        let next = TextFocusPolicy.polled(ax: reading.focus, last: current,
                                          samePlace: reading.place?.matches(currentPlace) == true)
        let now = ProcessInfo.processInfo.systemUptime
        let changed = debounce.sample(next, at: now)
        // A live answer can establish the same focus in another window without sending it again.
        if changed != nil || (reading.focus != nil && next == current) {
            currentPlace = reading.place?.keepingWindow(of: currentPlace)
        }
        if let value = changed {
            current = value
            onChange?(value)
        }
        settle?.cancel(); settle = nil
        if let remaining = debounce.remaining(at: now) {
            let t = DispatchSource.makeTimerSource(queue: .main)
            t.schedule(deadline: .now() + max(0.001, remaining))
            t.setEventHandler { [weak self] in self?.poll() } // re-read before committing the candidate
            settle = t
            t.resume()
        }
    }

    /// A device's tap (its left button's release): focus read afresh for it, and handed to `reply` even
    /// when unchanged, since re-tapping a field the Mac already has focused changes nothing the poll sees
    /// (StreamServer's `force`). Where Accessibility has no answer, an I-beam under the tap stands in.
    func readAfterTap(pointerIsIBeam: @escaping () -> Bool, reply: @escaping (TextFocus) -> Void) {
        guard running else { return }
        tapReads &+= 1
        let tap = tapReads
        func read(at delay: Double, last: Bool) {
            DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
                // A newer tap's reads replace this one's.
                guard let self, self.running, tap == self.tapReads else { return }
                let reading = self.readSourceFocus(forTap: true)
                let ax = reading.focus
                let focus = TextFocusPolicy.afterTap(ax: ax, pointerIsIBeam: pointerIsIBeam())
                if ax == nil { HostLog.shared.append("Text focus: no answer from Accessibility; I-beam \(focus.editable ? "yes" : "no")") }
                if TextFocusPolicy.sendsAfterTap(focus, lastRead: last) {
                    // Taken as the watcher's state, so focus leaving without a tap (an I-beam guess most of
                    // all) is still sent when the poll sees it.
                    self.debounce.adopt(focus)
                    let changed = focus != self.current
                    self.current = focus
                    self.currentPlace = reading.place?.keepingWindow(of: self.currentPlace)
                    self.silence.tapped()
                    reply(focus)
                    // The other devices too: the poll, having adopted this, will not send it.
                    if changed { self.onChange?(focus) }
                }
                else if !last { read(at: TextFocusPolicy.secondRead - TextFocusPolicy.firstRead, last: true) }
            }
        }
        read(at: TextFocusPolicy.firstRead, last: false)
    }

    private func readSourceFocus(forTap: Bool = false) -> (focus: TextFocus?, place: FocusPlace?) {
        let none = TextFocus(editable: false)
        guard mayRead() else {
            disarm()
            return (none, nil)
        }
        let front = frontmostPID()
        let pid: pid_t?
        switch source {
        case .none: pid = nil
        case .desktop: pid = front
        case .window: pid = windowPID == front ? windowPID : nil
        }
        guard AXIsProcessTrusted() else {
            disarm()
            if !forTap && !loggedUntrusted {
                HostLog.shared.append("Text focus: Accessibility is not allowed")
                loggedUntrusted = true
            }
            // No answer rather than "none", so a tap's I-beam guess is held here too.
            return pid.map { (nil, FocusPlace(pid: $0, window: nil)) } ?? (none, nil)
        }
        arm(pid)
        guard let pid, let application else { return (none, nil) }
        let window = attribute(application, kAXFocusedWindowAttribute)
        let (focus, answer) = readFocus(application, pid: pid)
        guard mayRead(), frontmostPID() == pid else { return (none, nil) }
        if focus == nil { askManualAccessibility(application, pid: pid, unanswered: true) }
        let ended = silence.ends(answer, pid: pid, at: ProcessInfo.processInfo.systemUptime)
        // A tap keeps the missing answer, so the I-beam can stand in for it.
        return (ended && !forTap ? none : focus, FocusPlace(pid: pid, window: window))
    }

    /// The focused element's reading; nil when the app gives no focused element at all, or was too busy.
    private func readFocus(_ application: AXUIElement, pid: pid_t) -> (TextFocus?, TextFocusSilence.Answer) {
        var value: CFTypeRef?
        let result = AXUIElementCopyAttributeValue(application, kAXFocusedUIElementAttribute as CFString, &value)
        guard result == .success, let raw = value, CFGetTypeID(raw) == AXUIElementGetTypeID() else {
            return (nil, result == .noValue ? .noElement : .unavailable)
        }
        let element = unsafeBitCast(raw, to: AXUIElement.self)
        AXUIElementSetMessagingTimeout(element, 0.25)
        // No owner-pid check: the app's own focused element is the source's, and a web field's element
        // can come from a WebKit helper process with another pid.
        let role = attribute(element, kAXRoleAttribute) as? String
        let subrole = attribute(element, kAXSubroleAttribute) as? String
        var settable: DarwinBoolean = false
        AXUIElementIsAttributeSettable(element, kAXValueAttribute as CFString, &settable)
        let editable = attribute(element, "AXEditable") as? Bool
        // An element that can say nothing of itself is stale or too busy: no answer, not "no field".
        if role == nil && subrole == nil && editable == nil { return (nil, .unavailable) }
        // The app may have lost the foreground while an AX call waited on it.
        let focus = TextFocusPolicy.focused(role: role, subrole: subrole, valueSettable: settable.boolValue,
                                            axEditable: editable, belongsToSource: frontmostPID() == pid && mayRead())
        guard focus.editable else { return (focus, .live) }
        watchField(element)
        guard let picture = pictureRect(), !picture.isEmpty else { return (focus, .live) }
        let field = frame(of: element).flatMap { TextFocusPolicy.frame($0, in: picture) }
        // A secure field's caret would tell how many characters it holds: its frame only.
        let caret = focus.secure ? nil : caretFrame(of: element).flatMap { TextFocusPolicy.frame($0, in: picture) }
        return (TextFocus(editable: true, secure: focus.secure, field: field, caret: caret), .live)
    }

    /// Caret and value changes on the focused field re-read it, so its frames follow typing (a
    /// composer that grows, a caret that moves to the next line); the 0.5 s poll covers an app that
    /// posts neither.
    private func watchField(_ element: AXUIElement) {
        guard let observer else { return }
        if let observedField, CFEqual(observedField, element) { return }
        if let observedField {
            AXObserverRemoveNotification(observer, observedField, kAXSelectedTextChangedNotification as CFString)
            AXObserverRemoveNotification(observer, observedField, kAXValueChangedNotification as CFString)
        }
        let context = Unmanaged.passUnretained(self).toOpaque()
        AXObserverAddNotification(observer, element, kAXSelectedTextChangedNotification as CFString, context)
        AXObserverAddNotification(observer, element, kAXValueChangedNotification as CFString, context)
        observedField = element
    }

    private func frame(of element: AXUIElement) -> CGRect? {
        guard let p = attribute(element, kAXPositionAttribute), CFGetTypeID(p) == AXValueGetTypeID(),
              let z = attribute(element, kAXSizeAttribute), CFGetTypeID(z) == AXValueGetTypeID() else { return nil }
        var origin = CGPoint.zero, size = CGSize.zero
        guard AXValueGetValue(p as! AXValue, .cgPoint, &origin), AXValueGetValue(z as! AXValue, .cgSize, &size) else { return nil }
        return CGRect(origin: origin, size: size)
    }

    /// The insertion point's rect: the selected range's bounds (an empty range answers a caret-wide
    /// rect in Cocoa, Chromium and WebKit). Besides ranges and rects, only the one character before the
    /// caret is read, here on the Mac and never sent, to tell a caret just after a line break.
    private func caretFrame(of element: AXUIElement) -> CGRect? {
        guard let range = attribute(element, kAXSelectedTextRangeAttribute), CFGetTypeID(range) == AXValueGetTypeID() else { return nil }
        var bounds: CFTypeRef?
        guard AXUIElementCopyParameterizedAttributeValue(element, kAXBoundsForRangeParameterizedAttribute as CFString,
                                                         range, &bounds) == .success,
              let bounds, CFGetTypeID(bounds) == AXValueGetTypeID() else { return nil }
        var rect = CGRect.zero
        guard AXValueGetValue(bounds as! AXValue, .cgRect, &rect) else { return nil }
        var sel = CFRange()
        guard AXValueGetValue(range as! AXValue, .cfRange, &sel), sel.length == 0, sel.location > 0 else { return rect }
        var before = CFRange(location: sel.location - 1, length: 1)
        guard let previous = AXValueCreate(.cfRange, &before) else { return rect }
        var text: CFTypeRef?, breakBounds: CFTypeRef?
        _ = AXUIElementCopyParameterizedAttributeValue(element, kAXStringForRangeParameterizedAttribute as CFString, previous, &text)
        _ = AXUIElementCopyParameterizedAttributeValue(element, kAXBoundsForRangeParameterizedAttribute as CFString, previous, &breakBounds)
        var breakRect = CGRect.zero
        let measured = breakBounds.map { CFGetTypeID($0) == AXValueGetTypeID() && AXValueGetValue($0 as! AXValue, .cgRect, &breakRect) } ?? false
        let afterBreak = (text as? String).map { $0 == "\n" || $0 == "\r" || $0 == "\u{2029}" || $0 == "\u{2028}" } ?? false
        return TextFocusPolicy.caret(rect, afterBreak: afterBreak, breakRect: measured ? breakRect : nil)
    }

    private func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else { return nil }
        return value
    }
}
