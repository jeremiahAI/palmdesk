// The mic-setup check: MicrophoneSetup (Sources/SillHost/MicrophoneSetup.swift): Palmdesk Microphone's states from what
// is read, every word Sill for Mac says of it (the Settings section, its row in Settings › Permissions, the menu),
// and the scripts macOS's administrator prompt runs: their quoting (run through /bin/sh and osascript, which only
// echo), their order, and what they refuse.
import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String) { if !ok { failures += 1; print("FAIL \(what)") } }
typealias M = MicrophoneSetup
typealias C = MicrophoneSetup.Copy

// The actual route controller, with a fake Core Audio device list. Never write the test Mac's input.
do {
    var current: String? = "desk"
    var saved: String?
    var writes = [String]()
    var allow = true
    var delayed = false
    func driver() -> M.InputRoute {
        M.InputRoute(previous: saved, read: { current }, select: { expected, uid in
            guard allow, expected == current else { return false }
            writes.append(uid)
            if !delayed { current = uid }
            return true
        }, save: { saved = $0 })
    }
    let tap = UUID(), second = UUID()
    let route = driver()
    let sill = M.microphoneUID
    _ = route.update(nil, at: 0)
    check(writes.isEmpty, "idle does nothing")
    check(route.update(tap, at: 1) == true && current == sill && saved == "desk", "tap selects and saves")
    _ = route.update(second, at: 2)
    check(writes == [sill] && saved == "desk", "takeover preserves the first input")
    _ = route.update(nil, at: 3)
    check(current == "desk" && saved == nil && writes == [sill, "desk"], "stop restores")
    _ = route.update(tap, at: 4)
    current = "headset"
    check(route.update(tap, at: 5) == false && current == "headset", "manual override wins")
    _ = route.update(tap, at: 6)
    _ = route.update(nil, at: 7)
    check(current == "headset" && saved == nil && writes.count == 3, "no reclaim or restore over user choice")
    current = sill
    _ = route.update(tap, at: 8)
    _ = route.update(nil, at: 9)
    check(current == sill && saved == nil && writes.count == 3, "preexisting default stays put")
    current = "desk"; allow = false
    check(route.update(tap, at: 10) == false && saved == nil, "failed select is reported")
    allow = true
    _ = route.update(second, at: 11)
    allow = false
    _ = route.update(nil, at: 12)
    check(saved == "desk" && current == sill, "unplugged input kept for recovery")
    allow = true
    _ = driver().update(nil, at: 13)
    check(current == "desk" && saved == nil, "restart can recover the previous input")
    saved = "desk"; current = "new"
    _ = driver().update(nil, at: 14)
    check(current == "new" && saved == nil, "restart respects later choices")
    let asyncRoute = driver()
    delayed = true
    check(asyncRoute.update(tap, at: 15) == nil, "wait for readback")
    _ = asyncRoute.update(nil, at: 15.05)
    current = sill; delayed = false
    _ = asyncRoute.update(nil, at: 16)
    check(current == "new" && saved == nil, "undo late completion after quick off")
    delayed = true
    _ = asyncRoute.update(tap, at: 20)
    check(asyncRoute.update(tap, at: 21.1) == nil && saved == "new", "slow select retains original")
    current = sill
    check(asyncRoute.update(tap, at: 21.2) == true, "slow selection confirmed")
    _ = asyncRoute.update(nil, at: 22)
    check(asyncRoute.update(second, at: 22.05) == nil, "pending restore cannot confirm a rapid re-tap")
    current = "new"; delayed = false
    check(asyncRoute.update(second, at: 22.1) == true && current == sill, "re-tap applies after restore")
    _ = asyncRoute.update(nil, at: 23)
    check(current == "new" && saved == nil, "re-tap returns to the original")
    let slowOff = driver()
    delayed = true
    _ = slowOff.update(tap, at: 30)
    _ = slowOff.update(nil, at: 31.1)
    current = sill; delayed = false
    _ = slowOff.update(nil, at: 31.3)
    check(current == "new", "off still restores a select that completed past one second")
    let lost = driver()
    delayed = true
    _ = lost.update(tap, at: 32)
    _ = lost.update(nil, at: 37)
    delayed = false
    check(lost.update(second, at: 38) == true && current == sill, "fresh tap retries an unobserved selection")
    delayed = true
    _ = lost.update(nil, at: 39)
    delayed = false
    _ = lost.update(nil, at: 59)
    check(current == "new" && saved == nil, "retry a restore with no readback")
    let retry = driver()
    delayed = true
    _ = retry.update(tap, at: 35)
    _ = retry.update(nil, at: 36)
    allow = false
    check(retry.update(second, at: 37) == false && saved == "new", "failed retry retains original for late write")
    current = sill; delayed = false; allow = true
    _ = retry.update(nil, at: 38)
    check(current == "new" && saved == nil, "undo a late first write after a refused retry")
    let quit = driver()
    _ = quit.update(tap, at: 40)
    allow = false
    _ = quit.update(nil, at: 41)
    allow = true
    quit.finish(at: 41.1, wait: {})
    check(current == "new" && saved == nil, "quit bypasses a failed restore’s cooldown")
    let pendingQuit = driver()
    delayed = true
    _ = pendingQuit.update(tap, at: 50)
    pendingQuit.finish(at: 50.01) { current = sill; delayed = false }
    check(current == "new" && saved == nil, "quit drains selection and restores")
    let userWins = driver()
    _ = userWins.update(tap, at: 60)
    delayed = true
    _ = userWins.update(nil, at: 61)
    _ = userWins.update(second, at: 61.01)
    current = "manual"; delayed = false
    check(userWins.update(second, at: 62) == false && saved == nil && current == "manual",
          "a third device during delayed restore cancels the re-tap")
}

// Palmdesk opens again after a crash. macOS fell back to a real microphone when ours went, and picks ours again as
// it comes back, up to 3 s later.
do {
    var current: String?
    var saved: String?
    var plugged = true
    let ours = M.microphoneUID
    func opened(_ now: String?) -> M.InputRoute {
        current = now; saved = "desk"; plugged = true
        return M.InputRoute(previous: saved, read: { current }, select: { expected, uid in
            guard expected == current, uid != "desk" || plugged else { return false }
            current = uid
            return true
        }, save: { saved = $0 })
    }
    var r = opened(ours)
    r.launched(at: 0)
    check(current == "desk" && saved == nil, "opened on our microphone: the person's own at once")

    r = opened("builtin")
    r.launched(at: 0)
    _ = r.update(nil, at: 1)
    check(current == "builtin" && saved == "desk", "fell back: wait for macOS to pick ours again")
    current = ours
    _ = r.update(nil, at: 2.9)
    check(current == "desk" && saved == nil, "macOS picked ours again: the person's own")

    r = opened("usb")
    r.launched(at: 0)
    _ = r.update(nil, at: 2.9)
    check(saved == "desk", "still waiting")
    _ = r.update(nil, at: 3)
    check(current == "usb" && saved == nil, "macOS did not: what is chosen now stays")
    current = ours
    _ = r.update(nil, at: 4)
    check(current == ours, "and a later choice of ours is the person's")

    r = opened(ours); plugged = false
    r.launched(at: 0)
    check(current == ours && saved == "desk", "the person's own unplugged: nothing in its place")
    plugged = true
    _ = r.update(nil, at: 1.9)
    check(current == ours, "tried again every 2 s, no sooner")
    _ = r.update(nil, at: 2)
    check(current == "desk" && saved == nil, "back when it is")

    r = opened("builtin")
    r.launched(at: 0)
    let tap = UUID()
    check(r.update(tap, at: 1) == true && current == ours && saved == "desk", "a phone back at once: the person's own still saved")
    _ = r.update(nil, at: 1.5)
    check(current == "desk" && saved == nil, "and given back after, not the fallback")
    _ = r.update(UUID(), at: 1.6)
    check(current == ours && saved == "desk", "the next tap saves again, though 3 s are not over")
    current = "usb"
    _ = r.update(nil, at: 1.7)
    check(current == "usb" && saved == nil, "a microphone chosen after a tap is the person's, though 3 s are not over")

    r = opened("builtin")
    r.launched(at: 0)
    let again = UUID()
    _ = r.update(again, at: 1)
    current = "usb"
    _ = r.update(again, at: 1.2)
    check(saved == nil, "chosen while the phone's is on: nothing to give back")

    r = opened("builtin"); saved = nil
    let fresh = M.InputRoute(previous: nil, read: { current }, select: { _, _ in false }, save: { saved = $0 })
    fresh.launched(at: 0)
    current = ours
    _ = fresh.update(nil, at: 1)
    check(current == ours, "nothing saved: nothing to put back")
}

// The microphone's queue tells the route it opened before anything else, or an update would take macOS's fallback
// for the person's choice and forget their own.
do {
    let s = (try? String(contentsOfFile: "Sources/SillHost/MicrophoneReceiver.swift", encoding: .utf8)) ?? ""
    let body = s.range(of: "func start(switchOn: Bool) {").map { String(s[$0.upperBound...].prefix(1_600)) } ?? ""
    if let opened = body.range(of: "inputRoute?.launched("), let first = body.range(of: "handle(.switchChanged(switchOn))") {
        check(opened.lowerBound < first.lowerBound, "the route opens before the first event")
    } else { check(false, "start's order not found") }
}

// The setup list ends with what is optional, and the row's button waits while the installer works, "Update…" too.
do {
    let list = (try? String(contentsOfFile: "Sources/SillMenuBar/ThisMac.swift", encoding: .utf8)) ?? ""
    if let last = list.range(of: "RemovableVolumesRow(access:"), let mic = list.range(of: "MicrophoneRow(on:") {
        check(last.lowerBound < mic.lowerBound, "the optional microphone comes after every counted permission")
    } else { check(false, "the setup rows not found") }
    let view = (try? String(contentsOfFile: "Sources/SillMenuBar/MicrophoneSettings.swift", encoding: .utf8)) ?? ""
    let row = view.range(of: "struct MicrophoneRow: View {").map { String(view[$0.upperBound...]) } ?? ""
    let buttons = row.components(separatedBy: "Button(MicrophoneSetup.Copy.rowButton(state), action: action)").dropFirst()
    check(!buttons.isEmpty && buttons.allSatisfy { $0.drop(while: \.isWhitespace).hasPrefix(".disabled(busy)") }, "the row's button waits while the installer works")
}

// States.
check(M.state(installed: nil, bundled: nil, feedFound: false) == .unavailable, "no plug-in anywhere: unavailable")
check(M.state(installed: nil, bundled: 1304, feedFound: false) == .missing, "inside Sill only: missing")
check(M.state(installed: nil, bundled: 1304, feedFound: true) == .missing, "removed but still loaded: missing")
check(M.state(installed: 1304, bundled: 1304, feedFound: false) == .notLoaded, "installed, no feed: not loaded")
check(M.state(installed: 1200, bundled: 1304, feedFound: true) == .old, "older than Sill's: old")
check(M.state(installed: 1304, bundled: 1304, feedFound: true) == .setUp, "the same: set up")
check(M.state(installed: 1400, bundled: 1304, feedFound: true) == .setUp, "newer: set up")
check(M.state(installed: 1304, bundled: nil, feedFound: true) == .setUp, "a bare binary with it installed: set up")
check(M.ready(.setUp) && M.ready(.old) && !M.ready(.notLoaded) && !M.ready(.missing) && !M.ready(.unavailable), "ready: loaded, any version")
check(M.buildNumber("1304") == 1304 && M.buildNumber(1304) == 1304, "a build number")
check(M.buildNumber("13a") == nil && M.buildNumber("") == nil && M.buildNumber("-3") == nil && M.buildNumber(-3) == nil
      && M.buildNumber("1234567890") == nil && M.buildNumber("１２") == nil && M.buildNumber(nil) == nil, "no other")

// Selecting the hidden output can itself post a configuration change. Resetting it on
// every notification made the Duo start seven recordings and hit the host's limit.
check(M.feedChange(feed: 7, output: 7, running: true) == .keep, "selecting the feed leaves a running engine alone")
check(M.feedChange(feed: 7, output: 7, running: false) == .resume, "restart the same stopped engine on its feed")
for running in [true, false] {
    check(M.feedChange(feed: 7, output: 8, running: running) == .reset, "never resume on another output")
    check(M.feedChange(feed: nil, output: 7, running: running) == .reset, "the feed disappeared")
    check(M.feedChange(feed: 7, output: nil, running: running) == .reset, "the output cannot be read")
    check(M.feedChange(feed: nil, output: nil, running: running) == .reset, "two missing devices never match")
}

var recovery = M.Recovery()
check(recovery.mayResume(at: 0) && recovery.mayResume(at: 0.1), "allow startup and a second configuration change")
check(!recovery.mayResume(at: 0.2), "bound repeated engine stops")
check(recovery.mayResume(at: 1.1), "a later route change can resume")
var periodic = M.Recovery()
let attempts = (0..<20).filter { periodic.mayResume(at: Double($0) * 1.01) }
check(attempts.count <= 6, "periodic configuration changes back off too")
check([0.0, 1, 5, 20, 80].map { recovery.retryDelay(at: $0) } == [1, 4, 15, 60, 1],
      "failed starts back off, then recover after a quiet minute")

// Words.
let all = M.State.allCases
check(all.count == 5, "five states")
// The approved words, exactly.
check(C.switchTitle == "Use phone and tablet microphones (beta)", "the switch")
check(C.line(.setUp) == "Palmdesk Microphone is ready" && C.line(.missing) == "Palmdesk Microphone isn’t installed"
      && C.line(.old) == "Palmdesk Microphone needs an update" && C.line(.notLoaded) == "Your Mac hasn’t loaded it yet", "a line for each state")
check(C.warns(.old) && C.warns(.notLoaded) && C.warns(.unavailable) && !C.warns(.missing) && !C.warns(.setUp), "the lines that stand out")
let off = "Tap Mic on your phone and this Mac will hear you through it."
let password = "Your Mac will ask for your password, and all sound will stop for a moment."
let ready = "Tap Mic on your phone and this Mac will switch to it, then switch back when you turn it off. An app set to a particular mic won’t follow: set that app to use the system’s default mic."
check(all.allSatisfy { C.footnote(on: false, $0) == off }, "off: what it is")
check([M.State.missing, .old, .notLoaded].allSatisfy { C.footnote(on: true, $0) == password }, "before macOS's prompt: the password, and that the sound stops")
check(C.footnote(on: true, .setUp) == ready, "ready: how it is used, and the app set to a particular mic")
check(C.removing == "Remove Palmdesk Microphone?" && C.cancel == "Cancel" && C.confirmRemove == "Remove" && C.passwordNote == password, "removing asks first")
check(C.button(.missing) == C.install && C.button(.notLoaded) == C.restart && C.button(.old) == C.update
      && C.button(.setUp) == nil && C.button(.unavailable) == nil, "each state's button")
check(C.removable(.setUp) && C.removable(.old) && C.removable(.notLoaded) && !C.removable(.missing) && !C.removable(.unavailable),
      "Remove while installed")
// Setup shows the row from the first launch, so it is found there, as something to skip until the switch is on.
check(all.allSatisfy { C.rowShown($0) == ($0 != .unavailable) }, "the row: always, unless this copy can’t install it")
check(all.allSatisfy { C.rowOptional(switchOn: false, $0) == ($0 == .missing) && !C.rowOptional(switchOn: true, $0) },
      "optional: only while it is off and not installed")
check(C.optional == "Optional" && C.rowExplanation(.missing) == C.rowPurpose + " " + password && C.rowExplanation(.old) == C.rowPurpose + " " + password
      && C.rowExplanation(.notLoaded) == C.rowPurpose + " " + password && C.rowExplanation(.setUp) == C.rowPurpose, "the row says the password comes, before its button asks")
check(all.allSatisfy { M.turnsOn($0) == ($0 == .missing) }, "a first install turns the switch on; an update leaves it as it was")
check(C.rowAllowed(.setUp) && C.rowAllowed(.old) && !C.rowAllowed(.notLoaded) && !C.rowAllowed(.missing), "Installed once loaded")
check(C.rowButton(.missing) == "Install…" && C.rowButton(.notLoaded) == "Restart Sound…" && C.rowButton(.old) == "Update…"
      && C.rowButton(.setUp) == "Open Sound Settings…", "the row's buttons")
check(C.inUse(device: "iPad") == "Palmdesk Microphone hears iPad." && C.inUse(device: nil) == "Palmdesk Microphone hears a device.", "the menu's line")
check(C.failed(.install, detail: nil) == "Palmdesk Microphone wasn’t installed." && C.failed(.remove, detail: "x") == "Palmdesk Microphone wasn’t removed. x"
      && C.failed(.restart, detail: String(repeating: "y", count: 500)).count == "This Mac’s sound wasn’t restarted. ".count + 200, "a failure, its detail cut")
check(C.install == "Install…" && C.update == "Update…" && C.restart == "Restart Sound…" && C.remove == "Remove…", "the buttons")
var words = [C.switchTitle, C.passwordNote, C.removing, C.install, C.update, C.restart, C.remove, C.rowTitle, C.rowPurpose, C.optional, C.installed, C.openSound,
             C.installPrompt, C.removePrompt, C.restartPrompt, C.rowWord] + all.map(C.line) + all.map(C.rowButton) + all.map { C.footnote(on: true, $0) } + all.map { C.footnote(on: false, $0) }
words += [C.failed(.install, detail: nil), C.failed(.remove, detail: nil), C.failed(.restart, detail: nil)]
check(words.allSatisfy { !$0.contains("'") && !$0.contains("\"") && !$0.contains("...") }, "typographic quotes and ellipses only")
check([C.install, C.update, C.restart, C.remove, C.openSound].allSatisfy { $0.hasSuffix("…") }, "each button that asks more ends in …")
check(!words.contains { $0.contains("Sill") }, "Palmdesk's name, never Sill's: \(words.filter { $0.contains("Sill") })")
check(!words.contains { $0.contains("iPhone") || $0.contains("iPad") }, "any phone or tablet")

// Names. The plug-in is Palmdesk's own: Sill's can be installed beside it.
check(M.microphoneUID == "dev.palmdesk.microphone" && M.feedUID == "dev.palmdesk.microphone.feed", "the two devices' UIDs")
check(M.installedPath == "/Library/Audio/Plug-Ins/HAL/Palmdesk Microphone.driver", "where it is installed")
check(M.requirement(team: "CXY2WY28N2").contains("identifier \"dev.palmdesk.microphone\""), "Palmdesk's team and identifier")

// The plug-in has a version of its own, so an app update that leaves it alone asks for no password. A changed
// source needs a higher one: plugin.sha holds "<version> <SHA-256 of SillMicrophone.c>" (run.sh passes both).
do {
    let args = CommandLine.arguments
    check(args.count == 4, "run.sh passes the plug-in's version, its hash and plugin.sha")
    if args.count == 4 {
        let recorded = args[3].split(separator: " ").map(String.init)
        let version = M.buildNumber(args[1]) ?? 0, was = recorded.first.flatMap { M.buildNumber($0) } ?? 0
        check(version >= 1, "the plug-in's Info.plist has a version of its own")
        if recorded.last != args[2] {
            check(false, version > was ? "write \"\(version) \(args[2])\" to Tests/checks/mic-setup/plugin.sha"
                                       : "SillMicrophone.c changed: raise the plug-in's version (Sources/SillMicrophone/Info.plist)")
        } else { check(version == was, "plugin.sha names the plug-in's version") }
    }
}

// Scripts.
func sh(_ script: String) -> String {
    let p = Process(); p.executableURL = URL(fileURLWithPath: "/bin/sh"); p.arguments = ["-c", script]
    let o = Pipe(); p.standardOutput = o; try! p.run(); p.waitUntilExit()
    return String(decoding: o.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
}
for s in ["plain", "with space", "it's", "'", "''", "a\"b", "$HOME", "`id`", "\\", "a;b", "*", "é ü"] {
    check(sh("printf %s " + M.quote(s)) == s, "quote round-trips \(s)")
}
for s in ["plain", "a\"b", "\\", "\\\"", "it's", "x\\ny"] {
    let p = Process(); p.executableURL = URL(fileURLWithPath: "/usr/bin/osascript"); p.arguments = ["-e", "return " + M.appleScriptString(s)]
    let o = Pipe(); p.standardOutput = o; try! p.run(); p.waitUntilExit()
    let got = String(decoding: o.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
    check(got == s + "\n", "an AppleScript string round-trips \(s) (got \(got))")
}
check(M.validTeam("9B2KKVM937") && !M.validTeam("9b2kkvm937") && !M.validTeam("9B2KKVM93") && !M.validTeam("9B2KKVM9370")
      && !M.validTeam("9B2KKVM93\"") && !M.validTeam("9B2KKVM93 "), "a team ID: ten capitals and digits")
check(M.requirement(team: nil) == "identifier \"dev.palmdesk.microphone\"", "ad hoc: the identifier alone")
check(M.requirement(team: "9B2KKVM937") == "identifier \"dev.palmdesk.microphone\" and anchor apple generic and certificate leaf[subject.OU] = \"9B2KKVM937\"",
      "with a team: Apple's certificate for that team")
let app = "/Applications/Noah's Apps/Palmdesk.app"
let install = M.script(.install, app: app, team: "9B2KKVM937") ?? ""
let parts = install.components(separatedBy: "; ")
func at(_ prefix: String) -> Int { parts.firstIndex { $0.hasPrefix(prefix) } ?? -1 }
check(parts.first == "set -eu", "install stops at the first failure")
check(parts.contains("/usr/bin/ditto " + M.quote(app + "/Contents/Library/Audio/Palmdesk Microphone.driver") + " \"$tmp/Palmdesk Microphone.driver\""),
      "it copies the plug-in from the running Sill.app, quoted")
check(parts.contains("/usr/bin/codesign --verify --strict -R=" + M.quote(M.requirement(team: "9B2KKVM937")) + " \"$tmp/Palmdesk Microphone.driver\""),
      "and checks the copy's signature against Sill's team")
check(at("tmp=$(/usr/bin/mktemp -d /private/tmp/") >= 0 && at("trap ") > at("tmp="), "into a folder only root can change, removed at the end")
// Root's before it is checked, and checked before it leaves the folder only root can enter: in the HAL folder a
// bundle still the person's could be changed after the check.
check(at("/usr/bin/ditto") < at("/usr/sbin/chown") && at("/usr/sbin/chown") < at("/usr/bin/codesign")
      && at("/usr/bin/codesign") < at("/bin/rm -rf") && at("/bin/rm -rf") < at("/bin/mv") && at("/bin/mv") < at("/usr/bin/killall")
      && at("/usr/bin/ditto") > 0, "copy, own, check, replace, then restart the sound, in that order")
check(parts.contains("/bin/mv \"$tmp/Palmdesk Microphone.driver\" '/Library/Audio/Plug-Ins/HAL/Palmdesk Microphone.driver'"), "into the HAL folder")
check(parts.contains("/usr/sbin/chown -R root:wheel \"$tmp/Palmdesk Microphone.driver\""), "owned by root")
check(M.script(.install, app: app, team: nil) == nil, "Palmdesk's own signature not read: no install")
check(M.script(.install, app: app, team: nil, adHoc: true)?.contains(M.quote(M.requirement(team: nil))) == true, "an ad hoc Sill checks the identifier")
check(M.script(.install, app: "Sill.app", team: nil, adHoc: true) == nil && M.script(.install, app: "/Applications/Sill", team: nil, adHoc: true) == nil
      && M.script(.install, app: "/Applications/Si\nll.app", team: nil, adHoc: true) == nil && M.script(.install, app: app, team: "bad team") == nil,
      "no install from a relative path, a non-app, a line break, or a bad team")
check(M.script(.install, app: app + "/", team: nil, adHoc: true)?.contains(M.quote(app + "/Contents/Library/Audio/Palmdesk Microphone.driver")) == true, "a trailing slash dropped")
check(M.script(.remove, app: app, team: nil) == "set -eu; /bin/rm -rf '/Library/Audio/Plug-Ins/HAL/Palmdesk Microphone.driver'; /usr/bin/killall coreaudiod || true",
      "remove: that bundle alone, then the sound")
check(M.script(.restart, app: "", team: nil) == "/usr/bin/killall coreaudiod", "restart: the sound alone")
check(M.appleScript("echo hi", prompt: "Sill is …") == "do shell script \"echo hi\" with prompt \"Sill is …\" with administrator privileges",
      "macOS's administrator prompt, with Sill's line")
// The install script parses as sh (sh -n reads it and runs nothing).
let n = Process(); n.executableURL = URL(fileURLWithPath: "/bin/sh"); n.arguments = ["-n", "-c", install]; try! n.run(); n.waitUntilExit()
check(n.terminationStatus == 0, "the install script parses")

print("mic-setup: \(failures == 0 ? "all passed" : "\(failures) failed")")
exit(failures == 0 ? 0 : 1)
