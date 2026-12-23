import Foundation

// The Mic button from a tap to off, with a Mac, a microphone and a clock made here. Android's MicControllerTest is the
// same list.
var failures = 0, checks = 0
func check(_ ok: Bool, _ what: @autoclosure () -> String, line: Int = #line) {
    checks += 1
    if !ok { failures += 1; print("FAIL (line \(line)): \(what())") }
}
func same<T: Equatable>(_ got: T, _ want: T, _ what: String = "", line: Int = #line) {
    check(got == want, "\(what.isEmpty ? "" : what + ": ")\(got), not \(want)", line: line)
}

final class Phone: MicController.Device {
    var time = 100.0
    var may = MicController.Permission.granted
    var asked = 0, settingsOpened = 0
    var hasMic = true
    var recording: MicrophoneMode?
    var sending: MicrophoneMode?
    var savedMode = MicrophoneMode.call
    private var timers: [(at: Double, run: () -> Void)] = []

    func now() -> Double { time }
    func after(_ seconds: Double, _ run: @escaping () -> Void) { timers.append((time + seconds, run)) }
    var permission: MicController.Permission { may }
    func askPermission() { asked += 1 }
    func openSettings() { settingsOpened += 1 }
    func record(_ mode: MicrophoneMode) -> Bool { recording = hasMic ? mode : nil; return hasMic }
    func stopRecording() { recording = nil; sending = nil }
    func setSending(_ on: Bool, mode: MicrophoneMode) { sending = on ? mode : nil }

    func pass(_ seconds: Double) {
        let end = time + seconds
        while let i = timers.indices.filter({ timers[$0].at <= end }).min(by: { timers[$0].at < timers[$1].at }) {
            let next = timers.remove(at: i)
            time = max(time, next.at)
            next.run()
        }
        time = end
    }
    /// The app frozen: the clock goes on, no timer runs.
    func frozen(_ seconds: Double) { time += seconds }
}

final class Link: MicController.Link {
    var sent: [MicrophoneMessage] = []
    func send(_ message: MicrophoneMessage) { sent.append(message) }
    var offers: [MicrophoneFormat] { sent.compactMap { if case .format(let f) = $0 { return f }; return nil } }
    var request: UUID? { offers.last?.inputRequest }
    var ended: Bool { if case .end? = sent.last { return true }; return false }
}

/// One button, its phone and its Mac.
final class Rig {
    static let taken = ["aac-eld"]
    static func word(_ state: String, device: String? = nil, active: Bool? = false, request: UUID? = nil) -> MicrophoneState {
        var said = MicrophoneState(state: state, codecs: taken, device: device)
        said.defaultInput = active
        said.inputRequest = request
        return said
    }
    let phone: Phone, link = Link(), mic: MicController
    var seen = MicController.Seen()
    init(_ phone: Phone = Phone()) {
        self.phone = phone
        mic = MicController(phone)
        seen.link = link; seen.onStream = true; seen.list = 1; seen.state = Self.word(MicrophoneState.idle)
    }
    func see(_ change: (inout MicController.Seen) -> Void) { change(&seen); mic.saw(seen) }
    func ready() { mic.saw(seen) }
    func drop() { see { $0.link = nil; $0.onStream = false; $0.list = nil; $0.state = nil } }
    func confirms(_ to: Link? = nil, word: String = MicrophoneState.idle) {
        let request = (to ?? link).request
        see { $0.state = Self.word(word, active: true, request: request) }
    }
    func turnOn(line: Int = #line) { ready(); mic.press(); confirms(); same(mic.state, .on, "turned on", line: line) }
}

func olderMacShowsNoButton() {
    let r = Rig()
    r.see { $0.list = nil; $0.state = nil }
    same(r.mic.state, .hidden)
    r.mic.press()
    same(r.mic.state, .hidden)
    check(r.link.sent.isEmpty && r.phone.asked == 0, "nothing sent or asked")
}

func macNotSetUpSaysSo() {
    let r = Rig()
    for word in [MicrophoneState.off, MicrophoneState.notReady] {
        r.see { $0.state = Rig.word(word, active: nil) }
        same(r.mic.state, .notSetUp)
        r.mic.press()
        same(r.mic.state, .notSetUp)
        same(r.mic.said, .notSetUp, "a tap says what to do")
    }
    // Such a Mac says 0 in its window list, and nothing in its settings.
    r.see { $0.list = 0; $0.state = nil }
    same(r.mic.state, .notSetUp)
    check(r.phone.recording == nil && r.link.sent.isEmpty, "nothing recorded or sent")
}

func buttonStaysThroughAReconnectAndGoesWithTheMac() {
    let r = Rig()
    r.ready(); r.drop()
    same(r.mic.state, .off(nil))
    r.mic.left()
    same(r.mic.state, .hidden)
}

func firstTapAsksThenConnectsThenIsOn() {
    let r = Rig(), phone = r.phone, mic = r.mic
    phone.may = .ask
    r.ready()
    same(mic.state, .off(nil))
    mic.press()
    same(mic.state, .asking)
    same(phone.asked, 1)
    check(phone.recording == nil, "nothing is heard before the answer")
    mic.press()
    same(phone.asked, 1, "one prompt")

    phone.may = .granted
    mic.answered(true)
    same(mic.state, .connecting)
    same(phone.recording, .call, "the first word is kept")
    check(r.link.offers.count == 1 && r.link.offers[0].claim == true && r.link.request != nil, "one claim with its request")

    r.see { $0.state = Rig.word(MicrophoneState.idle, active: true, request: UUID()) }
    same(mic.state, .connecting, "another request")
    r.see { $0.state = Rig.word(MicrophoneState.idle, active: true) }
    same(mic.state, .connecting, "no request")
    r.confirms()
    same(mic.state, .on)
    same(mic.said, .on)
    check(phone.sending == nil, "nobody listens yet")
    r.confirms(word: MicrophoneState.inUse)
    same(phone.sending, .call)
    r.confirms()
    check(phone.sending == nil, "nobody listens any more")
    same(r.link.offers.count, 1, "one claim")
}

/// iOS's prompt takes Palmdesk out of the front, and its answer may come before Palmdesk is back.
func answerBeforeTheScreenIsBackWaits() {
    let r = Rig(), phone = r.phone
    phone.may = .ask
    r.ready(); r.mic.press()
    r.see { $0.foreground = false }
    phone.may = .granted
    r.mic.answered(true)
    same(r.mic.state, .asking)
    check(phone.recording == nil && r.link.sent.isEmpty, "nothing yet")
    r.see { $0.foreground = true }
    same(r.mic.state, .connecting)
    check(r.link.request != nil, "the claim asks for the Mac's input")
    r.confirms()
    same(r.mic.state, .on)
}

func macThatDoesNotSwitchLeavesItOff() {
    let r = Rig(), phone = r.phone, mic = r.mic
    r.ready(); mic.press()
    phone.pass(4.9)
    same(mic.state, .connecting)
    phone.pass(0.2)
    same(mic.state, .off(.failed))
    check(phone.recording == nil && r.link.ended, "stopped, and the Mac told")

    mic.press()
    r.see { $0.state = Rig.word(MicrophoneState.idle, active: false, request: r.link.request) }
    same(mic.state, .off(.failed), "the Mac said no")

    r.turnOn()
    phone.pass(20)
    same(mic.state, .on, "the earlier taps' timers")
}

func deniedForGoodExplainsAndOpensSettings() {
    let r = Rig(), phone = r.phone, mic = r.mic
    phone.may = .ask
    r.ready(); mic.press()
    phone.may = .blocked
    mic.answered(false)
    same(mic.state, .denied)
    same(mic.said, .notAllowed)
    same(phone.settingsOpened, 0)
    mic.press()
    same(phone.settingsOpened, 1)
    same(phone.asked, 1, "no prompt the system would not show")

    phone.may = .granted
    r.see { $0.foreground = false }
    r.see { $0.foreground = true }
    same(mic.state, .off(nil), "allowed in Settings")
    check(phone.recording == nil, "it never turns itself on")
}

func deniedLongAgoIsToldFirst() {
    let r = Rig()
    r.phone.may = .blocked
    r.ready()
    same(r.mic.state, .off(nil))
    r.mic.press()
    same(r.mic.state, .denied)
    same(r.mic.said, .notAllowed)
    same(r.phone.settingsOpened, 0, "told before Settings opens")
}

func answerAfterLeavingTurnsNothingOn() {
    let r = Rig()
    r.phone.may = .ask
    r.ready(); r.mic.press()
    r.mic.left()
    r.phone.may = .granted
    r.mic.answered(true)
    r.ready()
    same(r.mic.state, .off(nil))
    // The same with the answer given while the prompt still covers the screen.
    r.phone.may = .ask
    r.mic.press()
    r.see { $0.foreground = false }
    r.phone.may = .granted
    r.mic.answered(true)
    r.mic.left()
    r.see { $0.foreground = true }
    same(r.mic.state, .off(nil))
    check(r.phone.recording == nil, "nothing recorded")
}

func tappedOffGivesTheMacItsMicBack() {
    let r = Rig()
    r.turnOn(); r.mic.press()
    same(r.mic.state, .off(.you))
    check(r.phone.recording == nil && r.link.ended, "stopped, and the Mac told")
    same(r.mic.said, .offByYou)
    r.phone.pass(10)
    same(r.mic.said, nil, "said, then gone")
}

func leavingTheStreamIsOffAtOnce() {
    let r = Rig()
    r.turnOn(); r.mic.left()
    check(r.phone.recording == nil, "stopped")
    check(r.link.ended, "said before the connection goes")
    r.ready()
    same(r.mic.state, .off(nil))
}

func inTheBackgroundItIsHeldForTenSeconds() {
    let r = Rig(), phone = r.phone, mic = r.mic
    r.turnOn()
    r.see { $0.foreground = false }
    same(mic.state, .held)
    check(phone.recording == nil, "nothing is recorded in the background")
    same(r.link.offers.last?.pause, MicrophoneFormat.background)
    phone.pass(9)
    r.see { $0.foreground = true }
    same(mic.state, .on)
    same(phone.recording, .call)
    same(r.link.offers.last?.pause, nil)

    r.see { $0.foreground = false }
    phone.pass(10.5)
    same(mic.state, .off(.lost))
    check(r.link.ended, "the Mac told")
    r.see { $0.foreground = true }
    same(mic.state, .off(.lost), "only a tap turns it on")
    check(phone.recording == nil, "stopped")
}

func frozenLongerThanTheHoldItIsOff() {
    let r = Rig()
    r.turnOn()
    r.see { $0.foreground = false }
    r.phone.frozen(60)
    r.see { $0.foreground = true }
    same(r.mic.state, .off(.lost))
    check(r.phone.recording == nil, "stopped")
}

func newConnectionCarriesTheSameTapOn() {
    let r = Rig(), phone = r.phone, mic = r.mic
    r.turnOn()
    let request = r.link.request
    r.drop()
    same(mic.state, .held)
    same(phone.recording, .call, "the next word is kept")
    phone.pass(4)
    let next = Link()
    r.see { $0.link = next; $0.onStream = true; $0.list = 1 }
    same(next.request, request)
    check(next.offers.count == 1 && next.offers[0].claim == nil, "a renewal takes nothing from another phone")
    r.see { $0.state = Rig.word(MicrophoneState.idle) }
    same(mic.state, .held, "the Mac has not read it yet")
    r.confirms(next)
    same(mic.state, .on)
    phone.pass(20)
    same(mic.state, .on)

    r.drop()
    phone.pass(10.5)
    same(mic.state, .off(.lost))
    check(phone.recording == nil, "stopped")
}

/// Wi-Fi to cellular: the new connection comes before the old one is seen to go, with no gap between.
func movedWithoutAGapItGoesOn() {
    let r = Rig()
    r.turnOn()
    let request = r.link.request, next = Link()
    r.see { $0.link = next }
    same(next.request, request)
    r.confirms(next)
    same(r.mic.state, .on)
    same(r.phone.recording, .call)

    let last = Link()
    r.see { $0.link = last; $0.state = Rig.word(MicrophoneState.idle) }
    same(r.mic.state, .held, "the Mac spoke before it read the renewal")
    r.confirms(last)
    same(r.mic.state, .on)
}

func whatEndsItSaysWhy() {
    let r = Rig(), mic = r.mic
    r.turnOn()
    r.see { $0.state = Rig.word(MicrophoneState.another, device: "Tablet") }
    same(mic.state, .off(.another))
    same(mic.said, .offAnother)
    r.see { $0.state = Rig.word(MicrophoneState.idle) }
    r.turnOn()
    r.see { $0.locked = true; $0.list = nil; $0.state = nil }
    same(mic.state, .off(.lost))
    r.see { $0.locked = false; $0.list = 1; $0.state = Rig.word(MicrophoneState.idle) }
    r.turnOn()
    mic.lost()
    same(mic.state, .off(.lost), "a call took the microphone")
    check(r.phone.recording == nil, "stopped")
    r.turnOn()
    mic.macLeft()
    same(mic.state, .off(.lost), "Palmdesk quit on the Mac")
    r.turnOn()
}

func unpairedPhoneIsToldSo() {
    let r = Rig()
    r.see { $0.state = Rig.word(MicrophoneState.unpaired, active: nil) }
    r.mic.press()
    same(r.mic.state, .off(.notPaired))
    check(r.phone.recording == nil && r.link.sent.isEmpty, "nothing recorded or sent")
}

func phoneWithNoMicrophoneToGiveStaysOff() {
    let r = Rig()
    r.phone.hasMic = false
    r.ready(); r.mic.press()
    same(r.mic.state, .off(.failed))
    r.phone.hasMic = true
    r.turnOn()
}

func modeIsKeptAndMayChangeWhileOn() {
    let r = Rig(), phone = r.phone, mic = r.mic
    r.ready()
    same(mic.mode, .call)
    mic.setMode(.clean)
    same(phone.savedMode, .clean)
    check(phone.recording == nil, "choosing a mode turns nothing on")
    r.turnOn()
    r.confirms(word: MicrophoneState.inUse)
    same(phone.sending, .clean)
    mic.setMode(.call)
    same(phone.recording, .call)
    same(phone.sending, .call)
    same(mic.state, .on)
    mic.setMode(.clean)

    let launched = MicController(phone)
    launched.saw(r.seen)
    same(launched.mode, .clean)
    same(launched.state, .off(nil), "off at every launch")
    check(!launched.holdsScreen, "nothing holds the screen")
}

func screenStaysAwakeWhileItIsOn() {
    let r = Rig()
    r.ready(); check(!r.mic.holdsScreen, "off")
    r.turnOn(); check(r.mic.holdsScreen, "on")
    r.mic.press(); check(!r.mic.holdsScreen, "off again")
}

/// Another of Palmdesk's windows turned its Mic on: this one is off, and has nothing to explain.
func anotherWindowsTapEndsIt() {
    let r = Rig()
    r.turnOn()
    r.mic.giveUp()
    same(r.mic.state, .off(nil))
    same(r.mic.said, nil)
    check(r.phone.recording == nil && r.link.ended, "stopped, and the Mac told")
}

/// Off and tapped again before the Mac answered the first: the first's limit is not the second's.
func eachTapHasItsOwnLimit() {
    let r = Rig()
    r.ready(); r.mic.press(); r.phone.pass(4)
    r.mic.press(); r.mic.press()
    same(r.mic.state, .connecting)
    r.phone.pass(2)
    same(r.mic.state, .connecting, "the first tap's five seconds are over")
    r.phone.pass(4)
    same(r.mic.state, .off(.failed), "and now the second's")
}

func aReasonGoesWithTheStream() {
    let r = Rig()
    r.turnOn(); r.drop(); r.phone.pass(11)
    same(r.mic.state, .off(.lost))
    r.mic.left()
    r.see { $0.link = Link(); $0.onStream = true; $0.list = 1; $0.state = Rig.word(MicrophoneState.idle) }
    same(r.mic.state, .off(nil), "nothing to explain on the next stream")
}

func eachWordHasItsOwnTime() {
    let r = Rig()
    r.turnOn(); r.phone.pass(3)
    r.mic.press()
    same(r.mic.said, .offByYou)
    r.phone.pass(2)
    same(r.mic.said, .offByYou, "the first word's time is over, not this one's")
    r.phone.pass(3)
    same(r.mic.said, nil)
}

eachTapHasItsOwnLimit(); aReasonGoesWithTheStream(); eachWordHasItsOwnTime()
olderMacShowsNoButton(); macNotSetUpSaysSo(); buttonStaysThroughAReconnectAndGoesWithTheMac()
firstTapAsksThenConnectsThenIsOn(); answerBeforeTheScreenIsBackWaits(); macThatDoesNotSwitchLeavesItOff()
deniedForGoodExplainsAndOpensSettings(); deniedLongAgoIsToldFirst(); answerAfterLeavingTurnsNothingOn()
tappedOffGivesTheMacItsMicBack(); leavingTheStreamIsOffAtOnce(); inTheBackgroundItIsHeldForTenSeconds()
frozenLongerThanTheHoldItIsOff(); newConnectionCarriesTheSameTapOn(); movedWithoutAGapItGoesOn(); whatEndsItSaysWhy()
unpairedPhoneIsToldSo(); phoneWithNoMicrophoneToGiveStaysOff(); modeIsKeptAndMayChangeWhileOn()
screenStaysAwakeWhileItIsOn(); anotherWindowsTapEndsIt()
print(failures == 0 ? "all \(checks) checks passed" : "\(failures) of \(checks) checks failed")
exit(failures == 0 ? 0 : 1)
