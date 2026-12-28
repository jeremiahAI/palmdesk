import CoreGraphics
import Foundation

var checks = 0
var failures = 0
func check(_ ok: Bool, _ name: String) {
    checks += 1
    if !ok { failures += 1 }
    print("\(ok ? "ok" : "FAIL"): \(name)")
}
typealias S = KeyboardSlide.Span
// A 1000 pt pane with a 400 pt keyboard: 600 pt above it, 10 pt margin.
func slide(_ a: S?, current: CGFloat = 0, keyboard: CGFloat = 400) -> CGFloat {
    KeyboardSlide.offset(anchor: a, current: current, paneHeight: 1000, keyboard: keyboard, margin: 10)
}
check(slide(S(top: 100, bottom: 140)) == 0, "a field above the keyboard stays")
check(slide(S(top: 900, bottom: 940)) == 350, "a field under the keyboard rises just above it")
check(slide(S(top: 980, bottom: 1200)) == 400, "never more than the keyboard")
check(slide(S(top: 900, bottom: 940), current: 300, keyboard: 0) == 0, "no keyboard, no slide")
check(slide(S(top: 700, bottom: 720), current: 300) == 300, "in view keeps the current slide")
check(slide(S(top: 900, bottom: 930), current: 300) == 340, "a caret below moves up by the least")
check(slide(S(top: 200, bottom: 220), current: 300) == 190, "a caret above moves down")
check(slide(S(top: 5, bottom: 20), current: 100) == 0, "never below zero")
check(slide(nil, current: 120) == 120, "no anchor keeps the slide")
let field = S(top: 700, bottom: 900), caret = S(top: 820, bottom: 840), press = S(top: 500, bottom: 540)
check(KeyboardSlide.anchor(field: field, caret: caret, press: nil, room: 580) == field, "a fitting field is the anchor")
check(KeyboardSlide.anchor(field: S(top: 0, bottom: 990), caret: caret, press: press, room: 580) == caret, "a tall field follows the caret")
check(KeyboardSlide.anchor(field: S(top: 0, bottom: 990), caret: nil, press: press, room: 580) == press, "a tall field without a caret keeps the press")
check(KeyboardSlide.anchor(field: S(top: 10, bottom: 990), caret: nil, press: nil, room: 580) == S(top: 10, bottom: 590), "a tall field alone keeps its top")
check(KeyboardSlide.anchor(field: nil, caret: nil, press: press, room: 580) == press, "no frame keeps the press")
check(KeyboardSlide.anchor(field: nil, caret: nil, press: nil, room: 580) == nil, "nothing is no anchor")
check(KeyboardSlide.pressSpan(y: 100, margin: 10) == S(top: 85, bottom: 120), "the pressed line: a line around the press")
check(KeyboardSlide.keysStripFits(room: 852, keyboard: 336, strip: 48), "a phone upright: the keys strip on the keyboard")
check(!KeyboardSlide.keysStripFits(room: 393, keyboard: 240, strip: 48), "a short room under a tall keyboard: no strip")
check(KeyboardSlide.keysStripFits(room: 900, keyboard: 450, strip: 150), "exactly a third left: the strip")
check(!KeyboardSlide.keysStripFits(room: 852, keyboard: 0, strip: 48), "no keyboard: no strip")
// A 1000-high pane, the picture letterboxed at 300...700, a 400 keyboard (its top at 600).
let boxed = S(top: 300, bottom: 700)
check(KeyboardSlide.offset(anchor: nil, current: 0, paneHeight: 1000, keyboard: 400, margin: 12, picture: boxed) == 100, "a letterboxed picture sits on the keyboard")
check(KeyboardSlide.freeLift(picture: S(top: 100, bottom: 900), paneHeight: 1000, keyboard: 600) == 100, "never past the pane's top")
check(KeyboardSlide.freeLift(picture: S(top: 0, bottom: 500), paneHeight: 1000, keyboard: 400) == 0, "a picture already clear stays")
check(KeyboardSlide.offset(anchor: S(top: 760, bottom: 800), current: 0, paneHeight: 1000, keyboard: 400, margin: 12, picture: boxed) == 212, "a field needing more still wins")
check(KeyboardSlide.offset(anchor: S(top: 350, bottom: 380), current: 0, paneHeight: 1000, keyboard: 400, margin: 12, picture: boxed) == 100, "a field needing less keeps the free lift")
check(KeyboardSlide.offset(anchor: nil, current: 50, paneHeight: 1000, keyboard: 0, margin: 12, picture: boxed) == 0, "no keyboard, no lift")
let tallPicture = S(top: 100, bottom: 900)
let free = KeyboardSlide.freeLift(picture: tallPicture, paneHeight: 1000, keyboard: 400)
func tapSlide(_ press: S?) -> CGFloat {
    let anchor = KeyboardSlide.anchor(field: nil, caret: nil, press: press, room: 576)
    return KeyboardSlide.offset(anchor: anchor, current: 0, paneHeight: 1000, keyboard: 400, margin: 12, picture: tallPicture)
}
let low = KeyboardSlide.pressSpan(y: 850, margin: 12)
check(low.bottom - tapSlide(low) == 600 - 12, "without frames, a low tap clears the keyboard by the margin")
check(tapSlide(KeyboardSlide.pressSpan(y: 400, margin: 12)) == free, "a visible tap needs only the free lift")
check(tapSlide(nil) == free, "no frames or tap needs only the free lift")
print("\(checks) checks, \(failures) failed")
exit(failures == 0 ? 0 : 1)
