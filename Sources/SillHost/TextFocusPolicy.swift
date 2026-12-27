import CoreGraphics
import StreamProtocol

/// Accessibility's text-entry rules, without AppKit or AX, so the wire decision is checked alone.
enum TextFocusPolicy {
    static func focused(role: String?, subrole: String?, valueSettable: Bool,
                        axEditable: Bool?, belongsToSource: Bool) -> TextFocus {
        guard belongsToSource else { return TextFocus(editable: false) }
        let secure = subrole == "AXSecureTextField"
        let textRole = ["AXTextField", "AXTextArea", "AXComboBox", "AXSearchField"].contains(role ?? "")
        // A text role still has to take text: a read-only field (an aria-readonly input, a read-only
        // NSTextView) keeps its role but says AXEditable false or that its value cannot be set.
        let takesText = axEditable != false && (valueSettable || axEditable == true)
        let editable = takesText && (secure || textRole || subrole == "AXSearchField" || (valueSettable && axEditable == true))
        return TextFocus(editable: editable, secure: secure)
    }

    /// `rect` (global points, top-left) as fractions of the streamed `picture`; nil when off it or empty.
    static func frame(_ rect: CGRect, in picture: CGRect) -> TextFocus.Frame? {
        TextFocus.Frame.within((Double(rect.minX), Double(rect.minY), Double(rect.width), Double(rect.height)),
                               picture: (Double(picture.minX), Double(picture.minY), Double(picture.width), Double(picture.height)))
    }

    /// The caret right after a line break, where Accessibility answers with the line the break ends (an
    /// empty last line after a final newline, measured in TextEdit 2026-12-14): one line lower, so the
    /// line being typed on is the one kept above the keyboard. Any other caret is as Accessibility says.
    static func caret(_ caret: CGRect, afterBreak: Bool, breakRect: CGRect?) -> CGRect {
        guard afterBreak, let breakRect, abs(breakRect.minY - caret.minY) < 0.5 else { return caret }
        return caret.offsetBy(dx: 0, dy: caret.height)
    }

    static func takesTextFocus(_ hello: Hello) -> Bool { (hello.textFocus ?? 0) >= TextFocus.generation }

    /// What a device is told after its tap: Accessibility's answer when it has one (`ax` nil: the app's
    /// focused element could not be read, or Accessibility is not allowed). With none, the Mac's pointer
    /// as an I-beam at the tapped point stands for a text field. Never secure: only AX can say that.
    static func afterTap(ax: TextFocus?, pointerIsIBeam: Bool) -> TextFocus {
        ax ?? TextFocus(editable: pointerIsIBeam)
    }

    /// A missing AX answer can keep the last focus in the same app and window.
    static func polled(ax: TextFocus?, last: TextFocus, samePlace: Bool) -> TextFocus {
        if let ax { return ax }
        guard samePlace else { return TextFocus(editable: false) }
        return TextFocus(editable: last.editable, field: last.field, caret: last.caret)
    }

    /// After a tap, focus is read at `firstRead` and, unless that found a field, again at `secondRead`
    /// (seconds after the tap): a click held while its app comes forward lands up to ~0.4 s late. Only
    /// the read that settles it is sent, so a field found on the second read never flickers the keyboard.
    static let firstRead = 0.15
    static let secondRead = 0.5
    static func sendsAfterTap(_ focus: TextFocus, lastRead: Bool) -> Bool { focus.editable || lastRead }
}

/// Chromium and Electron apps (Claude, Slack, VS Code, Notion) build their accessibility tree only
/// when asked. Set AXManualAccessibility on the app. Never AXEnhancedUserInterface, which makes
/// window moves animate and lag.
struct ManualAccessibilityLedger {
    private var lastAsked: [Int32: Double] = [:]

    /// Ask on first sight, then on a missing answer at least five seconds after the last ask.
    mutating func shouldAsk(_ pid: Int32, at now: Double, unanswered: Bool = false) -> Bool {
        if let last = lastAsked[pid], !unanswered || now - last < 5 { return false }
        lastAsked[pid] = now
        return true
    }
}

/// When "no focused element" ends the hold. An Electron app whose tree is not built and a native app
/// with nothing focused give the same answer (kAXErrorNoValue). An app that never answered is silent,
/// so its hold lasts. One that has answered gets `limit` seconds: a lost tree is asked for again within
/// five and took about 2.5 s to come back (Claude, 2026-12-27); after that, nothing is focused.
struct TextFocusSilence {
    enum Answer { case live, noElement, unavailable }
    static let limit = 10.0
    private var answered: Set<Int32> = []
    private var since: (pid: Int32, at: Double)?

    /// Whether `pid`'s missing answer now means that nothing is focused.
    mutating func ends(_ answer: Answer, pid: Int32, at now: Double) -> Bool {
        switch answer {
        case .live: answered.insert(pid); since = nil; return false
        case .unavailable: return false
        case .noElement:
            guard answered.contains(pid) else { return false }
            guard let since, since.pid == pid else { self.since = (pid, now); return false }
            return now - since.at >= Self.limit
        }
    }

    /// A tap's reading starts the wait again.
    mutating func tapped() { since = nil }
}

/// Monotonic seconds supplied by the caller. A new observation must remain stable for 120 ms.
/// A fresh lifetime sends its baseline once, including false, to clear a device's pre-lock state.
struct TextFocusDebouncer {
    static let delay = 0.120
    private var candidate: TextFocus?
    private var since = 0.0
    private(set) var lastSent: TextFocus?

    mutating func sample(_ value: TextFocus, at now: Double) -> TextFocus? {
        if candidate != value { candidate = value; since = now }
        guard value != lastSent, now - since >= Self.delay else { return nil }
        lastSent = value
        return value
    }

    /// What a device was just told outside the debounce (its tap's reading): taken as sent, so the poll's
    /// next different reading (focus gone without a tap) goes out to it in the usual way.
    mutating func adopt(_ value: TextFocus) {
        candidate = value
        lastSent = value
    }

    func remaining(at now: Double) -> Double? {
        guard candidate != nil, candidate != lastSent else { return nil }
        return max(0, Self.delay - (now - since))
    }
}
