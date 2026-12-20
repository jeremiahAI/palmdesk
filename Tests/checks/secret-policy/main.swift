import Foundation
import CoreGraphics

var checks = 0
var failures = 0
func check(_ ok: Bool, _ name: String) {
    checks += 1
    if !ok { failures += 1 }
    print("\(ok ? "ok" : "FAIL"): \(name)")
}
typealias W = SystemPrompts.Window
let main = (id: CGDirectDisplayID(1), frame: CGRect(x: 0, y: 0, width: 1512, height: 982))
let side = (id: CGDirectDisplayID(2), frame: CGRect(x: 1512, y: 0, width: 1920, height: 1080))
let displays = [main, side]
let touch = W(owner: "coreautha", layer: 1000, bounds: CGRect(x: 626, y: 356, width: 260, height: 269))
let admin = W(owner: "SecurityAgent", layer: 1000, bounds: CGRect(x: 2000, y: 300, width: 260, height: 435))
let finder = W(owner: "Finder", layer: 0, bounds: CGRect(x: 0, y: 0, width: 800, height: 600))
check(SystemPrompts.detect([finder], displays: displays) == nil, "an ordinary window is no sheet")
check(SystemPrompts.detect([touch], displays: displays) == .init(kind: .touchID, display: 1), "Touch ID's sheet on the main display")
check(SystemPrompts.detect([admin], displays: displays) == .init(kind: .password, display: 2), "the password sheet on the second display")
check(SystemPrompts.detect([finder, admin, touch], displays: displays)?.kind == .password, "the frontmost sheet wins")
check(SystemPrompts.detect([W(owner: "coreautha", layer: 0, bounds: touch.bounds)], displays: displays) == nil, "below the sheets' layer is no sheet")
check(SystemPrompts.detect([W(owner: "SecurityAgent", layer: 1000, bounds: CGRect(x: 0, y: 0, width: 40, height: 40))], displays: displays) == nil,
      "a leftover sliver is no sheet")
check(SystemPrompts.detect([W(owner: "securityagent", layer: 1000, bounds: admin.bounds)], displays: displays) == nil, "owners match exactly")
check(SystemPrompts.detect([W(owner: "coreautha", layer: 1000, bounds: CGRect(x: 5000, y: 0, width: 260, height: 269))], displays: displays)
      == .init(kind: .touchID, display: nil), "a sheet off every display still counts, with no display")
check(SystemPrompts.takesPrompts(Hello(secrets: 1)), "secrets 1 takes prompts")
check(SystemPrompts.takesPrompts(Hello(secrets: 2)), "a later generation takes prompts")
check(!SystemPrompts.takesPrompts(Hello()), "an older device takes none")
check(!SystemPrompts.takesPrompts(Hello(secrets: 0)), "secrets 0 takes none")

typealias R = SecretGate.Reading
let sheet = R(secureInput: true, focusedSecure: false, sheetUp: true, lockScreen: false)
let field = R(secureInput: true, focusedSecure: true, sheetUp: false, lockScreen: false)
let terminal = R(secureInput: true, focusedSecure: false, sheetUp: false, lockScreen: false)
let touchOnly = R(secureInput: false, focusedSecure: false, sheetUp: true, lockScreen: false)
let plain = R(secureInput: false, focusedSecure: false, sheetUp: false, lockScreen: false)
let lock = R(secureInput: false, focusedSecure: false, sheetUp: false, lockScreen: true)
check(SecretGate.decide("hunter2", sinceLast: nil, reading: sheet) == nil, "typed into a sheet with secure input on")
check(SecretGate.decide("hunter2", sinceLast: 5, reading: field) == nil, "typed into a focused password field")
check(SecretGate.decide("hunter2", sinceLast: nil, reading: lock) == nil, "typed at the lock screen")
check(SecretGate.decide("hunter2", sinceLast: nil, reading: terminal) == .notPasswordField, "secure input alone (Terminal) refused")
check(SecretGate.decide("hunter2", sinceLast: nil, reading: touchOnly) == .notPasswordField, "Touch ID's sheet before Use Password… refused")
check(SecretGate.decide("hunter2", sinceLast: nil, reading: plain) == .notPasswordField, "an ordinary field refused")
check(SecretGate.decide("hunter2", sinceLast: nil, reading: R(secureInput: false, focusedSecure: true, sheetUp: false, lockScreen: false)) == .notPasswordField,
      "a secure field without secure input refused")
check(SecretGate.decide("", sinceLast: nil, reading: sheet) == .invalid, "empty refused")
check(SecretGate.decide(String(repeating: "a", count: 256), sinceLast: nil, reading: sheet) == nil, "256 characters typed")
check(SecretGate.decide(String(repeating: "a", count: 257), sinceLast: nil, reading: sheet) == .invalid, "257 characters refused")
check(SecretGate.decide("a\nb", sinceLast: nil, reading: sheet) == .invalid, "a line break refused")
check(SecretGate.decide("a\tb", sinceLast: nil, reading: lock) == .invalid, "a tab refused, even at the lock screen")
check(SecretGate.decide("pässwörd😀", sinceLast: nil, reading: sheet) == nil, "non-ASCII and emoji typed")
check(SecretGate.decide("hunter2", sinceLast: 0.5, reading: sheet) == .tooSoon, "a second within a second refused")
check(SecretGate.decide("hunter2", sinceLast: 1.0, reading: sheet) == nil, "a second after a second typed")
check(SecretGate.decide("", sinceLast: 0.1, reading: sheet) == .invalid, "invalid wins over too soon")
let sheetUp = SystemPrompts.Up(kind: .touchID, display: 2)
check(SystemPrompts.shown(sheet: nil, lockScreen: false) == nil, "nothing shown unlocked with no sheet")
check(SystemPrompts.shown(sheet: nil, lockScreen: true) == .init(kind: .password, display: nil), "the lock screen shows as a password prompt")
check(SystemPrompts.shown(sheet: sheetUp, lockScreen: true) == sheetUp, "a sheet wins over the lock screen")
check(SystemPrompts.shown(sheet: sheetUp, lockScreen: false) == sheetUp, "a sheet shown unlocked")
print("\(checks) checks, \(failures) failed")
exit(failures == 0 ? 0 : 1)
