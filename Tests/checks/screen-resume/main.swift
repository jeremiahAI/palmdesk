import Foundation
// ScreenResume: what a session that ended by itself kept, and how the next session to the same Mac shows
// it again. Compiled with Sources/StreamProtocol and Sources/SillClientCore/ScreenResume.swift (its
// `import StreamProtocol` dropped).
var failures = 0, checks = 0
func check(_ ok: Bool, _ what: @autoclosure () -> String, line: Int = #line) {
    checks += 1
    if !ok { failures += 1; print("FAIL (line \(line)): \(what())") }
}
typealias R = ScreenResume
typealias M = ScreenResume.Memory
typealias P = ScreenResume.Plan

func w(_ id: UInt32, _ bundle: String, _ title: String) -> WindowInfo {
    WindowInfo(id: id, title: title, appName: bundle, bundleID: bundle, width: 1200, height: 800)
}
let claude = w(41, "com.anthropic.claudefordesktop", "Claude")
let safari = w(7, "com.apple.Safari", "Start Page")
let mail = w(9, "com.apple.mail", "Inbox")
let list = [safari, claude, mail]
let t0 = 1_800_000_000.0
let mac = "Studio"

// What a session's end keeps.
let kept = R.remember(macID: "M1", macName: mac, active: .window(41), windows: list, fullScreen: true, now: t0)
check(kept == M(macID: "M1", macName: mac, source: .window(id: 41, bundleID: claude.bundleID, title: "Claude"),
               fullScreen: true, endedAt: t0), "a window in full screen: its ID, app and title, and full screen")
check(R.remember(macID: nil, macName: mac, active: .desktop, windows: [], fullScreen: false, now: t0)
      == M(macID: nil, macName: mac, source: .desktop, fullScreen: false, endedAt: t0), "the Desktop, controls shown")
check(R.remember(macID: "M1", macName: mac, active: .desktop, windows: [], fullScreen: true, now: t0)?.fullScreen == true,
      "the Desktop in full screen")
check(R.remember(macID: "M1", macName: mac, active: .none, windows: list, fullScreen: true, now: t0) == nil,
      "nothing streaming keeps nothing")
check(R.remember(macID: "M1", macName: mac, active: .window(99), windows: list, fullScreen: false, now: t0) == nil,
      "a window the list does not name keeps nothing")
check(R.remember(macID: nil, macName: "", active: .desktop, windows: [], fullScreen: false, now: t0) == nil,
      "no Mac to tell it by keeps nothing")
check(R.remember(macID: "M1", macName: "", active: .desktop, windows: [], fullScreen: false, now: t0) != nil,
      "a saved ID alone is enough")

// Which Mac it belongs to.
let m = kept!
check(R.sameMac(m, macID: "M1", macName: mac), "the same ID and name")
check(R.sameMac(m, macID: "M1", macName: "Renamed"), "the same ID, the Mac renamed")
check(!R.sameMac(m, macID: "M2", macName: mac), "another saved Mac under the same name")
check(R.sameMac(m, macID: nil, macName: mac), "the ID not learned yet on this session's first list: the name")
check(!R.sameMac(m, macID: nil, macName: "Other"), "another name, no ID")
check(!R.sameMac(M(macID: nil, macName: "", source: .desktop, fullScreen: false, endedAt: t0), macID: nil, macName: ""),
      "two empty names are not one Mac")

// The plan on the next session's first list: the report's case, Claude in full screen, back from the background.
func plan(_ m: M?, id: String? = "M1", name: String = mac, windows: [WindowInfo] = list, active: StreamSource = .none,
          now: Double = t0 + 30) -> P { R.plan(m, macID: id, macName: name, windows: windows, active: active, now: now) }
check(plan(m) == P(pick: .window(41), fullScreenFor: .window(41)), "back from a short background: Claude, full screen")
check(plan(m, now: t0 + 3 * 3600) == P(pick: .window(41), fullScreenFor: .window(41)), "after hours away, a reconnect")
check(plan(m, now: t0 + R.keepFor) == P(pick: .window(41), fullScreenFor: .window(41)), "at keepFor exactly")
check(plan(m, now: t0 + R.keepFor + 1) == P(pick: nil, fullScreenFor: nil), "past keepFor: the usual start")
check(plan(m, now: t0 - 5) == P(pick: nil, fullScreenFor: nil), "a clock set back: the usual start")
check(plan(nil) == P(pick: nil, fullScreenFor: nil), "no memory: the usual start")
check(plan(m, id: "M2") == P(pick: nil, fullScreenFor: nil), "another Mac: nothing of this one's")
check(plan(m, id: nil, name: "Other") == P(pick: nil, fullScreenFor: nil), "another Mac by name")
var shown = m; shown.fullScreen = false
check(plan(shown) == P(pick: .window(41), fullScreenFor: nil), "controls shown when it ended: shown again")
let desk = M(macID: "M1", macName: mac, source: .desktop, fullScreen: true, endedAt: t0)
check(plan(desk) == P(pick: .desktop, fullScreenFor: .desktop), "the Desktop in full screen")

// A window that is gone, or under another ID.
let relaunched = w(77, claude.bundleID, "Claude")
check(plan(m, windows: [safari, relaunched]) == P(pick: .window(77), fullScreenFor: .window(77)),
      "the app relaunched: its window with the same title, under its new ID")
let two = [w(80, claude.bundleID, "Settings"), w(81, claude.bundleID, "Claude"), safari]
check(plan(m, windows: two) == P(pick: .window(81), fullScreenFor: .window(81)), "the title chooses among the app's windows")
let retitled = w(90, claude.bundleID, "Claude — New chat")
check(plan(m, windows: [safari, retitled]) == P(pick: .window(90), fullScreenFor: .window(90)), "the app's only window, retitled")
check(plan(m, windows: [safari, w(91, claude.bundleID, "A"), w(92, claude.bundleID, "B")]) == P(pick: nil, fullScreenFor: nil),
      "several other windows of the app: none is a guess, the usual start")
check(plan(m, windows: [safari, mail]) == P(pick: nil, fullScreenFor: nil), "the app quit: the usual start, controls shown")
check(plan(m, windows: []) == P(pick: nil, fullScreenFor: nil), "a locked Mac's empty list: the usual start")
check(plan(m, windows: [w(41, "com.apple.Notes", "Claude")]) == P(pick: nil, fullScreenFor: nil),
      "the ID reused by another app's window: never that window")
check(R.match(id: 5, bundleID: "", title: "x", in: [w(6, "", "x")]) == nil, "an empty bundle ID matches nothing by title")

// The Mac already streams something (another device's pick).
check(plan(m, active: .window(41)) == P(pick: nil, fullScreenFor: .window(41)), "already the remembered window: full screen only")
check(plan(m, active: .desktop) == P(pick: nil, fullScreenFor: nil), "another source: left as it is, controls shown")
check(plan(shown, active: .window(41)) == P(pick: nil, fullScreenFor: nil), "already it, shown when it ended: nothing")

// Expiry, and what stays of other Macs (the Mac viewer's windows share the one memory).
check(!R.expired(m, now: t0) && !R.expired(m, now: t0 + R.keepFor), "fresh up to keepFor")
check(R.expired(m, now: t0 + R.keepFor + 1), "older than keepFor: expired, and dropped")
check(R.expired(m, now: t0 - 1), "from the future: expired")
let other = M(macID: "M2", macName: "Mini", source: .desktop, fullScreen: true, endedAt: t0)
check(R.kept(other, ended: m, macID: "M1", macName: mac) == m, "a session's own memory replaces another's")
check(R.kept(other, ended: nil, macID: "M1", macName: mac) == other, "a session that kept nothing leaves another Mac's")
check(R.kept(m, ended: nil, macID: "M1", macName: mac) == nil, "a session that kept nothing drops its own Mac's")
check(R.kept(nil, ended: nil, macID: "M1", macName: mac) == nil, "nothing and nothing")
check(R.forget(m, macID: "M1", macName: mac) == nil, "a Disconnect forgets its Mac's memory")
check(R.forget(m, macID: nil, macName: mac) == nil, "by name too")
check(R.forget(other, macID: "M1", macName: mac) == other, "a Disconnect leaves another Mac's")
check(R.forget(other, macID: nil, macName: "") == nil, "a Disconnect from no Mac it can name forgets all")
check(R.forget(nil, macID: "M1", macName: mac) == nil, "nothing to forget")

// Kept across a relaunch: UserDefaults' bytes and back.
check(R.decode(R.encode(m)) == m, "a window's memory round trip")
check(R.decode(R.encode(desk)) == desk, "the Desktop's memory round trip")
check(R.encode(nil) == nil && R.decode(nil) == nil, "none is none")
check(R.decode(Data("not json".utf8)) == nil, "unreadable bytes are none")

// Random lists: a pick is always on the list, of the remembered app (or the Desktop for the Desktop), and the
// controls hide only for that pick, never when the memory had them shown.
var rng = SystemRandomNumberGenerator()
let bundles = ["a", "b", "c", ""]
for _ in 0..<20_000 {
    let windows = (0..<Int.random(in: 0...5, using: &rng)).map { _ in
        w(UInt32.random(in: 1...8, using: &rng), bundles.randomElement(using: &rng)!, ["x", "y", "z"].randomElement(using: &rng)!)
    }
    let source: R.Source = Bool.random(using: &rng) ? .desktop
        : .window(id: UInt32.random(in: 1...8, using: &rng), bundleID: bundles.randomElement(using: &rng)!, title: "x")
    let mem = M(macID: "M1", macName: mac, source: source, fullScreen: Bool.random(using: &rng), endedAt: t0)
    let actives: [StreamSource] = [.none, .desktop, .window(UInt32.random(in: 1...8, using: &rng))]
    let active = actives.randomElement(using: &rng)!
    let p = plan(mem, windows: windows, active: active)
    if let pick = p.pick {
        check(active == .none, "a pick only when nothing streams")
        switch (pick, source) {
        case (.desktop, .desktop): break
        case (.window(let id), .window(_, let bundle, _)):
            check(windows.contains { $0.id == id && $0.bundleID == bundle }, "a picked window is listed, of the remembered app")
        default: check(false, "picked \(pick) for \(source)")
        }
    }
    if let f = p.fullScreenFor {
        check(mem.fullScreen, "full screen only when it was")
        check(f == (p.pick ?? active), "full screen only for what will stream")
    }
}

print("\(checks) checks, \(failures) failed")
exit(failures == 0 ? 0 : 1)
