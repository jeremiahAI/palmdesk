import Combine
import Foundation
import StreamProtocol

/// What the Mic button shows.
@_spi(iOSApp) public enum MicButtonState: Equatable {
    /// `you`: tapped off. `lost`: a gap too long, a call, the Mac locked or gone.
    public enum Why: Equatable { case you, lost, another, failed, notPaired }
    /// This Mac says nothing of a microphone (an older Palmdesk).
    case hidden
    /// Its microphone is not installed, or off.
    case notSetUp
    /// What ended the last tap; nil when there was none.
    case off(Why?)
    case asking, connecting, on
    /// A short gap: the Mac waits ten seconds for this device.
    case held
    /// iOS does not let Palmdesk record.
    case denied
}

/// The Mic button of one stream (Android: MicController): MicrophonePolicy's rules, applied to what the client sees
/// each time it changes. On only once the Mac says this tap is its input; off at every launch, and only a tap turns it
/// on. Pure but for what `Device` does: Tests/checks/mic-button. Main thread.
@_spi(iOSApp) public final class MicController: ObservableObject {
    enum Permission { case granted, ask, blocked }

    /// The phone.
    protocol Device: AnyObject {
        /// Seconds, counting while the device sleeps.
        func now() -> Double
        func after(_ seconds: Double, _ run: @escaping () -> Void)
        var permission: Permission { get }
        /// Answered with `answered`.
        func askPermission()
        func openSettings()
        /// False: no microphone to be had.
        func record(_ mode: MicrophoneMode) -> Bool
        func stopRecording()
        /// What is recorded goes to the Mac, or is kept for when it does.
        func setSending(_ on: Bool, mode: MicrophoneMode)
        var savedMode: MicrophoneMode { get set }
    }

    /// One connection to the Mac, compared by identity.
    protocol Link: AnyObject { func send(_ message: MicrophoneMessage) }

    /// What the client knows now. `link` from its first window list.
    struct Seen {
        var link: Link?
        var onStream = false
        var list: Int?
        var locked = false
        var state: MicrophoneState?
        var foreground = true
    }

    /// What is told for a few seconds.
    public enum Said: Equatable {
        case on, offByYou, off, offAnother, failed, notPaired, notSetUp, notAllowed
        var seconds: Double { self == .notAllowed ? 8 : self == .notSetUp ? 6 : 4 }
    }

    /// The Mac's word on a tap comes within this, seconds.
    private static let confirm = 5.0

    @Published public private(set) var state = MicButtonState.hidden
    @Published public private(set) var said: Said?
    @Published public private(set) var mode: MicrophoneMode
    /// The screen stays awake: the device would lock and take the microphone away.
    var holdsScreen: Bool { tap != nil }
    var onChange: () -> Void = {}

    private let device: Device
    private var seen = Seen()
    private var offers = MicrophonePolicy.DeviceLink()
    private var tap: MicrophonePolicy.InputTap?
    private var claimOwed = false
    private var holding = false
    private var recording: MicrophoneMode?
    private var micGone = false
    private var asking = false
    /// The prompt was answered yes while it still covered Palmdesk, which may not record until it is in front.
    private var allowed = false
    private var refused = false
    private var why: MicButtonState.Why?
    /// This Mac takes a microphone: the button stays through a reconnect.
    private var shown = false
    private var words = 0

    init(_ device: Device) {
        self.device = device
        mode = device.savedMode
    }

    func saw(_ now: Seen) {
        if now.link !== seen.link {
            offers = MicrophonePolicy.DeviceLink()
            if now.link != nil { tap?.moved() }
        }
        if now.foreground, !seen.foreground, refused, device.permission == .granted { refused = false }
        if now.link != nil, !now.locked { shown = now.list != nil }
        seen = now
        if asking, allowed, now.foreground { asking = false; begin() } else { step() }
    }

    public func press() {
        switch state {
        case .hidden, .asking: return
        case .notSetUp: say(.notSetUp)
        case .connecting, .on, .held: end(.you)
        case .off, .denied:
            switch device.permission {
            case .granted: begin()
            case .ask: asking = true; allowed = false; said = nil; device.askPermission()
            case .blocked: if refused { device.openSettings() } else { refused = true; say(.notAllowed) }
            }
        }
        show()
    }

    public func openSettings() { device.openSettings() }

    /// iOS's prompt was answered.
    func answered(_ granted: Bool) {
        guard asking else { return }
        if granted, !seen.foreground { allowed = true; return }
        asking = false
        if granted { begin() } else { refused = true; say(.notAllowed) }
        show()
    }

    public func setMode(_ mode: MicrophoneMode) {
        guard mode != self.mode else { return }
        self.mode = mode
        device.savedMode = mode
        step()
        if state == .on { say(.on) }
    }

    /// A call or another app took the microphone, or it stopped working.
    func lost() {
        guard tap != nil else { return }
        micGone = true
        step()
    }

    /// The Mac said it is going: nothing there to hold it for.
    func macLeft() { if tap != nil { end(.lost) } }

    /// Another of Palmdesk's windows turned its Mic on.
    func giveUp() {
        finish(nil)
        said = nil
        show()
    }

    /// The person left the stream: before the connection closes.
    func left() {
        asking = false
        shown = false
        giveUp()
    }

    private func begin() {
        let t = MicrophonePolicy.InputTap()
        tap = t
        claimOwed = true
        refused = false
        why = nil
        said = nil
        device.after(Self.confirm) { [weak self] in
            guard let self, let now = self.tap, now.token == t.token, !now.selected else { return }
            self.end(.failed)
        }
        step()
    }

    private var rules: MicrophonePolicy.Device {
        var d = MicrophonePolicy.Device()
        d.switchOn = tap != nil
        d.permission = tap != nil && device.permission == .granted ? .granted : .undetermined
        d.connected = seen.link != nil
        d.list = seen.list
        d.locked = seen.locked
        d.state = seen.state
        d.foreground = seen.foreground
        d.interrupted = micGone
        return d
    }

    private func step() {
        let d = rules
        switch tap?.update(d, streaming: seen.onStream, at: device.now()) {
        case nil: break
        case .keep: holding = false
        case .hold:
            if !holding, let token = tap?.token {
                holding = true
                device.after(MicrophonePolicy.Host.grace + 0.05) { [weak self] in if self?.tap?.token == token { self?.step() } }
            }
        case .stop(let because):
            let was = tap?.selected == true
            return end(because == .another ? .another : because == .notPaired ? .notPaired : was ? .lost : .failed)
        case .failed: return end(.failed)
        }
        if run() { show() } else { end(.failed) }
    }

    /// The recording and the messages, as the rules have them now. False: the microphone gave nothing.
    @discardableResult private func run() -> Bool {
        let d = rules
        let wanted = MicrophonePolicy.captures(d, on: d.switchOn) ? mode : nil
        if wanted != recording {
            if recording != nil { device.stopRecording() }
            recording = wanted
            if let wanted, !device.record(wanted) { recording = nil; return false }
        }
        let step = offers.step(d, claimOwed: claimOwed, inputRequest: tap?.token)
        if step.claimed { claimOwed = false }
        for message in step.send { seen.link?.send(message) }
        if recording != nil { device.setSending(MicrophonePolicy.sends(d, on: d.switchOn), mode: mode) }
        return true
    }

    private func end(_ because: MicButtonState.Why) {
        finish(because)
        switch because {
        case .you: say(.offByYou)
        case .lost: say(.off)
        case .another: say(.offAnother)
        case .failed: say(.failed)
        case .notPaired: say(.notPaired)
        }
        show()
    }

    #if DEBUG
    /// `pose`: nothing else changes the look.
    private var posed = false
    #endif

    private func finish(_ because: MicButtonState.Why?) {
        tap = nil
        claimOwed = false
        holding = false
        micGone = false
        why = because
        run()
    }

    private func show() {
        #if DEBUG
        if posed { return }
        #endif
        let was = state
        let word = seen.state?.knownState
        let now: MicButtonState
        if asking { now = .asking }
        else if let tap { now = !tap.selected ? .connecting : holding ? .held : .on }
        else if !shown { now = .hidden }
        else if seen.link != nil, !seen.locked, seen.list == 0 || word == MicrophoneState.off || word == MicrophoneState.notReady { now = .notSetUp }
        else if refused { now = .denied }
        else { now = .off(why) }
        guard now != was else { return }
        state = now
        if now == .on { say(.on) }
        onChange()
    }

    private func say(_ what: Said) {
        said = what
        words += 1
        let mine = words
        device.after(what.seconds) { [weak self] in if self?.words == mine { self?.said = nil } }
    }
}

#if DEBUG
extension MicController {
    /// The harness's photos (`-SillMicCase`): a look, with nothing behind it.
    @_spi(iOSApp) public static let mocks: [String: (MicButtonState, Said?)] = [
        "off": (.off(nil), nil), "setup": (.notSetUp, .notSetUp), "denied": (.denied, .notAllowed), "connecting": (.connecting, nil),
        "on": (.on, .on), "onclean": (.on, .on), "held": (.held, nil), "offbyyou": (.off(.you), .offByYou),
        "lost": (.off(.lost), .off), "another": (.off(.another), .offAnother), "failed": (.off(.failed), .failed),
        "unpaired": (.off(.notPaired), .notPaired),
    ]

    public func pose(_ state: MicButtonState, said: Said?, mode: MicrophoneMode) {
        posed = true
        self.state = state
        self.said = said
        self.mode = mode
        onChange()
    }
}
#endif
