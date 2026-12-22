// AppZoom (Sources/SillHost/AppZoom.swift) with PanelShape (Sources/SillHost/CaptureScale.swift): Aa's scale
// made up with the app's own zoom where its window keeps a larger minimum than the size Aa asks.
// Compiled with those two files alone (run.sh):
//   swiftc -O Sources/SillHost/AppZoom.swift Sources/SillHost/CaptureScale.swift Tests/checks/app-zoom/main.swift
// The bug's own sizes first (Sill.log, 2026-12-18), then random panels, minimums and scales against the
// rule's properties.
import CoreGraphics
import Foundation

var failures = 0, checks = 0
func check(_ ok: Bool, _ what: @autoclosure () -> String) {
    checks += 1
    if ok { print("ok   \(what())") } else { failures += 1; print("FAIL \(what())") }
}
let limit = CGSize(width: 4096, height: 4096)

/// What the host does for a panel at Aa's scale with an app that keeps `minimum`: asks the panel ÷ the
/// scale, the app takes at least its minimum, PanelShape asks the device's shape at a size it takes, and
/// AppZoom presses Zoom In for the rest. Returns the window, the presses, and the text scale the device
/// sees: device points per page point, the panel over the window's width times the app's zoom.
func stream(panel: CGSize, scale: Double?, minimum: CGSize, virtualDisplay: Bool = true)
    -> (window: CGSize, presses: Int, seen: Double)? {
    guard let asked = AppZoom.asked(panel: panel, scale: scale, onVirtualDisplay: virtualDisplay) else { return nil }
    func take(_ s: CGSize) -> CGSize { CGSize(width: max(s.width, minimum.width), height: max(s.height, minimum.height)) }
    var window = take(asked)
    if let shaped = PanelShape.fit(asked: asked, took: window, limit: limit) { window = take(shaped) }
    let presses = AppZoom.presses(asked: asked, took: window)
    let seen = Double(panel.width / window.width) * pow(AppZoom.step, Double(presses))
    return (window, presses, seen)
}

// The bug: Claude (600 points at the least) on the S25 Ultra's 384×798 panel, the Virtual Display on.
let s25 = CGSize(width: 384, height: 798), claude = CGSize(width: 600, height: 400)
var seenByScale: [Double: Double] = [:]
for scale in [0.5, 0.75, 1.0, 1.25, 1.5] {
    guard let r = stream(panel: s25, scale: scale, minimum: claude) else { check(false, "S25 \(scale)× streams"); continue }
    seenByScale[scale] = r.seen
    let within = abs(log(r.seen / scale)) <= log(AppZoom.step) / 2 + 1e-9
    check(within, "S25 Ultra, Claude at \(scale)×: window \(Int(r.window.width))×\(Int(r.window.height)), \(r.presses) presses, "
          + "text seen at \(String(format: "%.3f", r.seen))× (within half a press of \(scale)×)")
}
// Without the zoom every scale from 0.75× up was the same picture: 384 ÷ 600 = 0.64×.
for scale in [0.75, 1.0, 1.25, 1.5] {
    let r = stream(panel: s25, scale: scale, minimum: claude)!
    check(Int(r.window.width) == 600 && Int(r.window.height) == 1247, "S25 \(scale)×: Claude kept the 600×1247 window Sill.log shows")
}
let order = [0.5, 0.75, 1.0, 1.25, 1.5].compactMap { seenByScale[$0] }
check(order.count == 5 && zip(order, order.dropFirst()).allSatisfy { $0 < $1 }, "S25: each Aa step shows larger text than the one below it")
check(stream(panel: s25, scale: 1.25, minimum: claude)!.presses == 7, "S25 1.25×: 7 presses (asked 307×638, took 600×1247)")
check(stream(panel: s25, scale: 1.5, minimum: claude)!.presses == 9, "S25 1.5×: 9 presses (asked 256×532, took 600×1247)")
check(stream(panel: s25, scale: 0.5, minimum: claude)!.presses == 0, "S25 0.5×: the 768-point window takes the ask, no zoom")

// A window that takes the ask needs no zoom; nor a larger one asked.
check(AppZoom.presses(asked: CGSize(width: 800, height: 600), took: CGSize(width: 800, height: 600)) == 0, "a window that took the ask: no presses")
check(AppZoom.presses(asked: CGSize(width: 800, height: 600), took: CGSize(width: 802, height: 601)) == 0, "two points over: no presses")
check(AppZoom.presses(asked: CGSize(width: 800, height: 600), took: CGSize(width: 700, height: 500)) == 0, "a window smaller than asked: no presses")
// Only one side kept a minimum and no reshape followed (the display's ceiling): the side closer to the ask counts.
check(AppZoom.presses(asked: CGSize(width: 300, height: 600), took: CGSize(width: 600, height: 600)) == 0,
      "only the width kept its minimum and the height took the ask: no presses (the page is not taller)")
// The most it presses.
check(AppZoom.presses(asked: CGSize(width: 10, height: 10), took: CGSize(width: 4000, height: 4000)) == AppZoom.maxPresses,
      "at most \(AppZoom.maxPresses) presses")
// Unusable sizes.
for (a, t) in [(CGSize.zero, CGSize(width: 600, height: 600)), (CGSize(width: 300, height: 300), .zero),
               (CGSize(width: -1, height: 300), CGSize(width: 600, height: 600)),
               (CGSize(width: CGFloat.nan, height: 300), CGSize(width: 600, height: 600)),
               (CGSize(width: 300, height: 300), CGSize(width: CGFloat.infinity, height: 600))] {
    check(AppZoom.presses(asked: a, took: t) == 0, "asked \(a), took \(t): no presses")
}

// What is asked: the virtual display takes no scale as 1×; regular mode with no scale asks nothing (Aa Off).
check(AppZoom.asked(panel: s25, scale: nil, onVirtualDisplay: true) == s25, "virtual display, no scale: the panel at 1×")
check(AppZoom.asked(panel: s25, scale: nil, onVirtualDisplay: false) == nil, "regular mode, Aa Off: nothing asked, so no zoom")
check(AppZoom.asked(panel: s25, scale: 1.5, onVirtualDisplay: false) == CGSize(width: 256, height: 532), "regular mode at 1.5×: 256×532")
check(AppZoom.asked(panel: .zero, scale: 1, onVirtualDisplay: true) == nil, "no panel: nothing asked")
check(AppZoom.asked(panel: s25, scale: 0, onVirtualDisplay: true) == nil, "a scale of 0: nothing asked")
check(AppZoom.asked(panel: s25, scale: .nan, onVirtualDisplay: true) == nil, "a scale that is not a number: nothing asked")

// The presses to make, and taken back.
check(AppZoom.change(applied: 0, wanted: 7) == 7, "7 wanted from none: 7 in")
check(AppZoom.change(applied: 7, wanted: 9) == 2, "Aa up a step: 2 more in")
check(AppZoom.change(applied: 9, wanted: 0) == -9, "the window stops streaming: 9 out, every press taken back")

// The menu keys: ⌘+ or ⌘= in, ⌘- out, ⌘ alone.
check(AppZoom.direction(cmdChar: "+", modifiers: 0) == 1, "⌘+ zooms in (Claude's Zoom In)")
check(AppZoom.direction(cmdChar: "=", modifiers: 0) == 1, "⌘= zooms in (Electron's zoomIn role)")
check(AppZoom.direction(cmdChar: "-", modifiers: 0) == -1, "⌘- zooms out")
check(AppZoom.direction(cmdChar: "0", modifiers: 0) == nil, "⌘0 (Actual Size) is never pressed: it would lose the app's own zoom")
check(AppZoom.direction(cmdChar: "+", modifiers: 1) == nil, "⇧⌘+ is not Zoom In")
check(AppZoom.direction(cmdChar: "-", modifiers: 8) == nil, "⌃- (no ⌘) is not Zoom Out")
check(AppZoom.direction(cmdChar: "+", modifiers: nil) == nil, "a key with no modifiers read: not pressed")
// Actual Size (⌘0): only to take the presses back from an app that was at its own size.
check(AppZoom.isActualSize(cmdChar: "0", modifiers: 0), "⌘0 is Actual Size")
check(!AppZoom.isActualSize(cmdChar: "0", modifiers: 1), "⇧⌘0 is not Actual Size")
check(!AppZoom.isActualSize(cmdChar: "0", modifiers: nil), "⌘0 with no modifiers read: not Actual Size")
check(!AppZoom.isActualSize(cmdChar: "-", modifiers: 0), "⌘- is not Actual Size")
check(AppZoom.direction(cmdChar: nil, modifiers: 0) == nil, "an item with no key: not pressed")

// Which windows Aa's zoom makes up (AppZoom.makesUp). The second bug: Claude kept 1987 points, as wide as the
// virtual display the host built around it, so the window covered 98 % of the display and the stage's 90 %
// full-screen fallback read it as full screen: no zoom (Sill.log, 2026-12-18: "Claude keeps 1987×400 pt
// (asked 294×184)", window 1987×1244 on a 1987×1274 display).
let covered = Double(1987 * 1244) / Double(1987 * 1274)
check(AppZoom.makesUp(staged: true, fitted: false, axFullScreen: false, stageFullScreen: false, coverage: covered),
      "Claude kept 1987 pt on a 1987×1274 display (covers \(Int(covered * 100)) %, not full screen): zoomed")
check(AppZoom.makesUp(staged: true, fitted: false, axFullScreen: false, stageFullScreen: false, coverage: 1),
      "a staged window covering the whole display that never went full screen: zoomed")
check(AppZoom.makesUp(staged: true, fitted: false, axFullScreen: false, stageFullScreen: false, coverage: 0.37),
      "Claude kept 600 pt on a 1987×1626 display (the first bug's window): zoomed")
check(!AppZoom.makesUp(staged: true, fitted: false, axFullScreen: true, stageFullScreen: false, coverage: 1),
      "AppKit says full screen: not zoomed (it fills the display whatever Aa asks)")
check(!AppZoom.makesUp(staged: true, fitted: false, axFullScreen: true, stageFullScreen: true, coverage: 1),
      "the stage captured a full-screen Space and AppKit agrees: not zoomed")
check(!AppZoom.makesUp(staged: true, fitted: false, axFullScreen: false, stageFullScreen: true, coverage: 0.95),
      "full screen mid-transition (AppKit silent, 95 % covered): not zoomed")
check(AppZoom.makesUp(staged: true, fitted: false, axFullScreen: false, stageFullScreen: true, coverage: 0.5),
      "a window that has left full screen (half the display): zoomed")
check(AppZoom.makesUp(staged: false, fitted: true, axFullScreen: false, stageFullScreen: false, coverage: 0),
      "regular mode, a window the host sized: zoomed")
check(!AppZoom.makesUp(staged: false, fitted: false, axFullScreen: false, stageFullScreen: false, coverage: 0),
      "regular mode, a window the host did not size: not zoomed")

// Which focused window is owed the presses (AppZoom.isStreamed). The third bug: Claude names its one window after
// the open conversation, and the presses waited for a focused window with the title of the first press, so after
// a change of conversation Aa did nothing (Palmdesk.log, 2026-12-20: Claude kept 600 pt at 1.25× and 1.5× for a
// minute in "CRM WhatsApp group review" with no press, then zoomed at once when the conversation went back to
// "Sill remote desktop: Android client test"). The streamed window's title is the window server's now.
let firstTitle = "Sill remote desktop: Android client test — Claude", nowTitle = "CRM WhatsApp group review — Claude"
check(AppZoom.isStreamed(axTitle: nowTitle, serverTitle: nowTitle, framesAgree: true),
      "Claude after a change of conversation: the focused window, titled as the window server titles it now, is the streamed one")
check(AppZoom.isStreamed(axTitle: firstTitle, serverTitle: firstTitle, framesAgree: true), "the title of the first press, still current: the streamed one")
check(!AppZoom.isStreamed(axTitle: nowTitle, serverTitle: firstTitle, framesAgree: true),
      "two windows of one app at one frame, the focused one titled otherwise: not the streamed one")
check(!AppZoom.isStreamed(axTitle: nowTitle, serverTitle: nowTitle, framesAgree: false), "same title, another frame: not the streamed one")
check(AppZoom.isStreamed(axTitle: "", serverTitle: nowTitle, framesAgree: true), "a focused window with no title, at the frame: the streamed one")
check(AppZoom.isStreamed(axTitle: nowTitle, serverTitle: nil, framesAgree: true), "no title from the window server, at the frame: the streamed one")
check(!AppZoom.isStreamed(axTitle: nil, serverTitle: nil, framesAgree: false), "nothing agrees: not the streamed one")

// Random panels, minimums and scales: the text seen is within half a press of Aa's scale wherever the zoom
// can reach it, never past it by more, and never larger at a smaller scale.
var rng = SystemRandomNumberGenerator()
var within = 0, reached = 0, monotonic = true, overshoot = false
for _ in 0..<20_000 {
    let panel = CGSize(width: CGFloat(Int.random(in: 300...1400, using: &rng)), height: CGFloat(Int.random(in: 300...1400, using: &rng)))
    let minimum = CGSize(width: CGFloat(Int.random(in: 200...1200, using: &rng)), height: CGFloat(Int.random(in: 100...900, using: &rng)))
    var last = 0.0
    for scale in [0.5, 0.75, 1.0, 1.25, 1.5] {
        guard let r = stream(panel: panel, scale: scale, minimum: minimum) else { continue }
        if r.seen + 0.02 < last { monotonic = false }
        last = max(last, r.seen)
        if r.seen > scale * pow(AppZoom.step, 0.5) * 1.03 { overshoot = true }
        // At the display's ceiling (4096 points) the reshape cannot keep the panel's shape and the picture is
        // letterboxed: the side closer to the ask counts, so the zoom falls short there, never past.
        let shapeKept = abs((r.window.width / r.window.height) / (panel.width / panel.height) - 1) < 0.01
        if r.presses < AppZoom.maxPresses, shapeKept {
            reached += 1
            if abs(log(r.seen / scale)) <= log(AppZoom.step) / 2 + 0.03 { within += 1 }
        }
    }
}
check(within == reached, "20,000 random panels and minimums: the text seen within half a press of Aa's scale (\(within) of \(reached) in the panel's shape and within reach)")
check(!overshoot, "the text seen never more than half a press past Aa's scale")
check(monotonic, "a larger Aa scale never shows smaller text")

print("\(checks - failures) of \(checks) checks passed")
exit(failures == 0 ? 0 : 1)
