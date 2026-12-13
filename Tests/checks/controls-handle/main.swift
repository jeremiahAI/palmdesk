import CoreGraphics
import Foundation

var checks = 0
var failures = 0
func check(_ ok: Bool, _ name: String) {
    checks += 1
    if !ok { failures += 1 }
    print("\(ok ? "ok" : "FAIL"): \(name)")
}
typealias P = ControlsHandlePolicy
let room = CGSize(width: 400, height: 1000)
check(P.snap(CGPoint(x: 10, y: 500), in: room) == .init(edge: .left, along: 0.5), "snap: near the left edge")
check(P.snap(CGPoint(x: 395, y: 250), in: room) == .init(edge: .right, along: 0.25), "snap: near the right edge")
check(P.snap(CGPoint(x: 200, y: 5), in: room) == .init(edge: .top, along: 0.5), "snap: near the top")
check(P.snap(CGPoint(x: 300, y: 990), in: room) == .init(edge: .bottom, along: 0.75), "snap: near the bottom")
check(P.snap(CGPoint(x: -50, y: -10), in: room) == .init(edge: .left, along: 0), "snap: dragged off the room is clamped")
check(P.snap(CGPoint(x: 1, y: 1), in: .zero) == P.defaultSpot, "snap: no room keeps the default")

let clear = FullScreenPolicy.Insets(top: 40, left: 30, bottom: 48, right: 0)
check(P.place(.init(edge: .bottom, along: 0.5), room: room, handle: CGSize(width: 60, height: 24), clear: clear, margin: 4).y == 1000 - 48 - 4 - 24,
      "place: on the bottom, above the home indicator")
check(P.place(.init(edge: .left, along: 0.5), room: room, handle: CGSize(width: 24, height: 60), clear: clear, margin: 4).x == 34,
      "place: on the left, clear of the sensor housing")
check(P.place(.init(edge: .right, along: 1), room: room, handle: CGSize(width: 24, height: 60), clear: clear, margin: 4).y == 1000 - 48 - 4 - 60,
      "place: at the foot of a side, still above the home indicator")
check(P.place(.init(edge: .right, along: 0.5), room: room, handle: CGSize(width: 24, height: 60), clear: clear, margin: 4).x == 400 - 4 - 24,
      "place: on the right edge")
check(P.size(.left, long: 60, short: 24) == CGSize(width: 24, height: 60), "size: upright on a side")
check(P.size(.bottom, long: 60, short: 24) == CGSize(width: 60, height: 24), "size: across on the bottom")

let row = CGSize(width: 268, height: 60)
let bottomOnly = FullScreenPolicy.Insets(bottom: 48)
check(P.rowPlace(.right, handle: CGRect(x: 372, y: 470, width: 24, height: 60), row: row, room: room, clear: bottomOnly, gap: 8)
      == CGPoint(x: 96, y: 470), "row: from the right edge, to its left, centred")
check(P.rowPlace(.bottom, handle: CGRect(x: 330, y: 924, width: 60, height: 24), row: row, room: room, clear: bottomOnly, gap: 8)
      == CGPoint(x: 400 - 8 - 268, y: 924 - 8 - 60), "row: from the bottom, above, pulled inside on the right")
check(P.rowPlace(.top, handle: CGRect(x: 170, y: 12, width: 60, height: 24), row: row, room: room, clear: bottomOnly, gap: 8).y == 44,
      "row: from the top, below")
check(P.rowPlace(.left, handle: CGRect(x: 4, y: 470, width: 24, height: 60), row: row, room: room, clear: bottomOnly, gap: 8).x == 36,
      "row: from the left, to its right")

check(!P.faded(idle: 2.999, open: false), "fade: not before 3 s")
check(P.faded(idle: 3, open: false), "fade: at 3 s idle")
check(!P.faded(idle: 60, open: true), "fade: never while open")
check(P.zoomLabel(1) == "1×" && P.zoomLabel(2.5) == "2.5×", "zoom label")

let spot = P.Spot(edge: .top, along: 0.42)
check(P.decode(P.encode(spot)) == spot, "memory: round trip")
check(P.decode(nil) == P.defaultSpot, "memory: nothing stored")
check(P.decode("sideways:0.5") == P.defaultSpot, "memory: a bad edge")
check(P.decode("left:nan") == P.defaultSpot, "memory: NaN")
check(P.decode("left:7") == .init(edge: .left, along: 1), "memory: out of range is clamped")
print("\(checks) checks, \(failures) failed")
exit(failures == 0 ? 0 : 1)
