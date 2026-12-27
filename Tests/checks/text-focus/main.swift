import Foundation
import CoreGraphics

var checks = 0
var failures = 0
func check(_ ok: Bool, _ name: String) {
    checks += 1
    if !ok { failures += 1 }
    print("\(ok ? "ok" : "FAIL"): \(name)")
}
let none = TextFocus(editable: false)
let text = TextFocus(editable: true)
let secure = TextFocus(editable: true, secure: true)
func focus(_ role: String?, _ subrole: String? = nil, settable: Bool = false,
           editable: Bool? = nil, belongs: Bool = true) -> TextFocus {
    TextFocusPolicy.focused(role: role, subrole: subrole, valueSettable: settable,
                            axEditable: editable, belongsToSource: belongs)
}
for role in ["AXTextField", "AXTextArea", "AXComboBox", "AXSearchField"] {
    check(focus(role, settable: true) == text, "\(role) with a settable value is editable without optional AXEditable")
    check(focus(role, editable: true) == text, "\(role) saying AXEditable is editable though its value is not settable")
    check(focus(role) == none, "\(role) whose value cannot be set is read-only")
    check(focus(role, settable: true, editable: false) == none, "\(role) saying AXEditable false is read-only")
    check(focus(role, settable: true, belongs: false) == none, "\(role) in another app is none")
}
check(focus("AXGroup", "AXSearchField", settable: true) == text, "search subrole is editable")
check(focus(nil, "AXSecureTextField", settable: true) == secure, "secure subrole forces editable")
check(focus("AXTextField", "AXSecureTextField", settable: true) == secure, "secure text field")
check(focus("AXTextField", "AXSecureTextField") == none, "a read-only secure field is neither editable nor secure")
check(focus(nil, "AXSecureTextField", settable: true, belongs: false) == none, "other-app secure field is neither editable nor secure")
for role in ["AXButton", "AXGroup", "AXStaticText", "AXWebArea", "future-role"] {
    check(focus(role) == none, "\(role) alone is none")
    check(focus(role, settable: true) == none, "\(role) settable without AXEditable is none")
    check(focus(role, settable: true, editable: false) == none, "\(role) settable but not editable")
    check(focus(role, editable: true) == none, "\(role) editable but not settable")
    check(focus(role, settable: true, editable: true) == text, "\(role) settable and editable")
    check(focus(role, settable: true, editable: true, belongs: false) == none, "generic field in another app is none")
}
check(focus(nil) == none, "missing focus metadata")
for generation: Int? in [nil, -1, 0, 1, 2, Int.max] {
    check(TextFocusPolicy.takesTextFocus(Hello(textFocus: generation)) == ((generation ?? 0) >= 1),
          "opt-in \(generation.map(String.init) ?? "nil")")
}
var d = TextFocusDebouncer()
check(d.remaining(at: 0) == nil, "no pending observation")
check(d.sample(none, at: 0) == nil, "baseline waits")
check(d.sample(none, at: 0.119) == nil, "119 ms is too early")
check(d.sample(none, at: 0.120) == none, "120 ms sends baseline")
check(d.sample(none, at: 10) == nil && d.remaining(at: 10) == nil, "unchanged baseline never repeats")
check(d.sample(text, at: 11) == nil, "new text waits")
check(d.sample(secure, at: 11.1) == nil, "secure change restarts stability")
check(d.sample(secure, at: 11.21) == nil, "old deadline does not send new candidate")
check(d.sample(secure, at: 11.221) == secure, "secure candidate settles")
check(d.sample(secure, at: 12) == nil, "duplicate secure is silent")
check(d.sample(text, at: 13) == nil, "secure-only change waits")
check(d.sample(text, at: 13.121) == text, "secure-only change sends")
check(d.sample(none, at: 14) == nil, "focus loss waits")
check(d.sample(text, at: 14.05) == nil, "transient focus loss cancelled")
check(d.sample(text, at: 15) == nil && d.remaining(at: 15) == nil, "return to last state is silent")
check(d.sample(none, at: 16) == nil, "second loss waits")
check(d.sample(none, at: 16.121) == none, "stable focus loss sends none")
d = TextFocusDebouncer()
check(d.sample(none, at: 20) == nil && d.sample(none, at: 20.121) == none, "new lifetime resends baseline after withholding")
// A tap's reading told outside the debounce (the I-beam guess): focus gone without a tap is still sent.
d = TextFocusDebouncer()
_ = d.sample(none, at: 30); _ = d.sample(none, at: 30.121)
d.adopt(text)
check(d.sample(none, at: 31) == nil && d.sample(none, at: 31.121) == none, "adopted tap reading: focus leaving is sent")
d = TextFocusDebouncer(); d.adopt(text)
check(d.sample(text, at: 40) == nil && d.remaining(at: 40) == nil, "adopted tap reading: the same reading is not repeated")
// After a device's tap: AX's answer wins; the I-beam decides only where AX has none.
check(TextFocusPolicy.afterTap(ax: text, pointerIsIBeam: false) == text, "tap: AX field without an I-beam is a field")
check(TextFocusPolicy.afterTap(ax: none, pointerIsIBeam: true) == none, "tap: AX says no field, an I-beam over static text is ignored")
check(TextFocusPolicy.afterTap(ax: secure, pointerIsIBeam: true) == secure, "tap: AX's secure field stays secure")
check(TextFocusPolicy.afterTap(ax: nil, pointerIsIBeam: true) == text, "tap: no AX answer, an I-beam means a field")
check(TextFocusPolicy.afterTap(ax: nil, pointerIsIBeam: false) == none, "tap: no AX answer, no I-beam means none")
check(TextFocusPolicy.sendsAfterTap(text, lastRead: false), "tap: a field on the first read is sent at once")
check(!TextFocusPolicy.sendsAfterTap(none, lastRead: false), "tap: no field on the first read waits for the second")
check(TextFocusPolicy.sendsAfterTap(none, lastRead: true), "tap: the second read is sent whatever it found")
check(TextFocusPolicy.firstRead >= 0.1 && TextFocusPolicy.firstRead < TextFocusPolicy.secondRead && TextFocusPolicy.secondRead <= 0.6,
      "tap: reads at ~150 ms then by 0.6 s")
let guess = TextFocusPolicy.afterTap(ax: nil, pointerIsIBeam: true)
d = TextFocusDebouncer()
d.adopt(guess)
var allHeld = true
for now in 0..<100 {
    let held = TextFocusPolicy.polled(ax: nil, last: guess, samePlace: true)
    let sent = d.sample(held, at: Double(now))
    allHeld = allHeld && held == guess && sent == nil && d.remaining(at: Double(now)) == nil
}
check(allHeld, "poll: the I-beam guess holds silently across repeated missing answers")
let answered = TextFocusPolicy.polled(ax: none, last: guess, samePlace: true)
check(answered == none && d.sample(answered, at: 100) == nil && d.sample(answered, at: 100.121) == none,
      "poll: a real none ends the guess through the debounce")
let moved = TextFocusPolicy.polled(ax: nil, last: guess, samePlace: false)
check(moved == none, "poll: another app or window ends the guess")
check(TextFocusPolicy.polled(ax: secure, last: none, samePlace: false) == secure, "poll: live AX wins")
let baseline = TextFocusPolicy.polled(ax: nil, last: none, samePlace: false)
d = TextFocusDebouncer()
check(d.sample(baseline, at: 0) == nil && d.sample(baseline, at: 0.121) == none
      && d.sample(baseline, at: 1) == nil, "poll: a fresh lifetime sends its unchanged baseline once")
var ledger = ManualAccessibilityLedger()
check(ledger.shouldAsk(42, at: 10), "manual accessibility: a new app is asked")
check(!ledger.shouldAsk(42, at: 14.999, unanswered: true), "manual accessibility: no retry before five seconds")
check(ledger.shouldAsk(43, at: 14.999), "manual accessibility: pids are independent")
check(ledger.shouldAsk(42, at: 15, unanswered: true), "manual accessibility: retry at five seconds despite a refusal")
check(!ledger.shouldAsk(42, at: 19.999, unanswered: true), "manual accessibility: a retry starts a new interval")
check(!ledger.shouldAsk(43, at: 25), "manual accessibility: an answered app is not re-asked")
check(ledger.shouldAsk(43, at: 26, unanswered: true), "manual accessibility: retry if that app stops answering")
var silence = TextFocusSilence()
check(!silence.ends(.noElement, pid: 7, at: 0) && !silence.ends(.noElement, pid: 7, at: 500),
      "silence: an app that never answered keeps its hold")
check(!silence.ends(.live, pid: 7, at: 501) && !silence.ends(.noElement, pid: 7, at: 502)
      && !silence.ends(.noElement, pid: 7, at: 511.9), "silence: an app that has answered is given ten seconds")
check(silence.ends(.noElement, pid: 7, at: 512), "silence: then nothing is focused")
check(!silence.ends(.unavailable, pid: 7, at: 513), "silence: a busy app never ends the hold")
silence.tapped()
check(!silence.ends(.noElement, pid: 7, at: 514) && silence.ends(.noElement, pid: 7, at: 524), "silence: a tap starts the wait again")
check(!silence.ends(.live, pid: 7, at: 525) && !silence.ends(.noElement, pid: 7, at: 526), "silence: a live answer starts the wait again")
check(!silence.ends(.live, pid: 8, at: 527) && !silence.ends(.noElement, pid: 7, at: 528)
      && !silence.ends(.noElement, pid: 8, at: 540), "silence: one app's wait is not another's")
// Field and caret frames: fractions of the streamed picture, optional on the wire.
let picture = CGRect(x: 100, y: 50, width: 1000, height: 500)
let mapped = TextFocusPolicy.frame(CGRect(x: 600, y: 300, width: 200, height: 50), in: picture)
check(mapped == TextFocus.Frame(x: 0.5, y: 0.5, w: 0.2, h: 0.1), "a field maps to fractions of the picture")
check(mapped?.bottom == 0.6, "a frame's bottom is its top plus its height")
check(TextFocusPolicy.frame(CGRect(x: 0, y: 0, width: 50, height: 20), in: picture) == nil, "a field off the picture sends no frame")
check(TextFocusPolicy.frame(CGRect(x: 600, y: 600, width: 50, height: 20), in: picture) == nil, "a field below the picture sends no frame")
check(TextFocusPolicy.frame(CGRect(x: 600, y: 300, width: 0, height: 18), in: picture) != nil, "a zero-width caret still maps")
check(TextFocusPolicy.frame(CGRect(x: 600, y: 300, width: 10, height: 0), in: picture) == nil, "a zero-height rect is no frame")
check(TextFocusPolicy.frame(CGRect(x: 600, y: 300, width: 10, height: 10), in: .zero) == nil, "an empty picture sends no frame")
check(TextFocus.Frame(x: 0.12345, y: 0, w: 0.1, h: 0.1).x == 0.123, "frames round to a thousandth")
check(TextFocus(editable: false, field: mapped).field == nil, "a non-editable focus carries no frame")
let framed = TextFocus(editable: true, field: mapped, caret: mapped)
let secureFramed = TextFocus(editable: true, secure: true, field: mapped, caret: mapped)
check(TextFocusPolicy.polled(ax: nil, last: secureFramed, samePlace: true) == framed,
      "poll: a missing answer clears secure but keeps the frames")
let round = try! JSONDecoder().decode(TextFocus.self, from: JSONEncoder().encode(framed))
check(round == framed, "frames survive the wire")
let bare = String(data: try! JSONEncoder().encode(text), encoding: .utf8)!
check(!bare.contains("field") && !bare.contains("caret"), "no frames: no keys, as before")
let old = try! JSONDecoder().decode(TextFocus.self, from: Data(#"{"editable":true,"secure":false}"#.utf8))
check(old == text && old.field == nil, "a host without frames still decodes")
let junk = try! JSONDecoder().decode(TextFocus.self, from: Data(#"{"editable":true,"field":"x"}"#.utf8))
check(junk == text, "a malformed frame is dropped, the focus kept")
let line60 = CGRect(x: 10, y: 779, width: 0, height: 13)
let newline = CGRect(x: 10, y: 779, width: 228, height: 13)
check(TextFocusPolicy.caret(line60, afterBreak: true, breakRect: newline) == CGRect(x: 10, y: 792, width: 0, height: 13),
      "a caret after a final newline, reported on the line above, moves down one line")
check(TextFocusPolicy.caret(line60, afterBreak: false, breakRect: newline) == line60, "a caret after an ordinary character stays")
check(TextFocusPolicy.caret(CGRect(x: 10, y: 792, width: 0, height: 13), afterBreak: true, breakRect: newline).minY == 792,
      "a caret already reported on its own line after a break stays")
check(TextFocusPolicy.caret(line60, afterBreak: true, breakRect: nil) == line60, "an unmeasured break leaves the caret")
print("\(checks) checks, \(failures) failed")
exit(failures == 0 ? 0 : 1)
