import AVFAudio
import Foundation
import StreamProtocol
#if os(iOS)
import UIKit

// MARK: - This device's microphone as Palmdesk Microphone on the Mac (docs/microphone-plan.md §3.3, §3.5)
//
// What MicController needs of the phone and of the session: the microphone (MicrophoneCapture, through the window's
// sound engine), its permission, the clock, and the connection. Everything that bears on the button (the Mac's list
// and kind 16, the lock, what streams, the window in front or not) goes through `microphoneLook`.

/// One stream's microphone, for its MicController. Main thread.
final class PhoneMic: MicController.Device {
    /// The stream whose Mic was turned on last: one process has one microphone.
    private static weak var holder: PhoneMic?
    private static let modeKey = "Palmdesk.microphoneMode"

    weak var client: StreamClient?
    private let capture = MicrophoneCapture()

    /// Seconds on a clock that goes on while the device sleeps: a gap is as long as the Mac saw it.
    func now() -> Double { Double(clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW)) / 1e9 }

    func after(_ seconds: Double, _ run: @escaping () -> Void) {
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds, execute: run)
    }

    var permission: MicController.Permission {
        #if DEBUG
        // `-SillMicPermission granted|denied`: as if iOS said it, with no prompt (the harness).
        switch UserDefaults.standard.string(forKey: "SillMicPermission") {
        case "granted"?: return .granted
        case "denied"?: return .blocked
        default: break
        }
        #endif
        switch AVAudioApplication.shared.recordPermission {
        case .granted: return .granted
        case .denied: return .blocked      // iOS asks once
        default: return .ask
        }
    }

    func askPermission() {
        AVAudioApplication.requestRecordPermission { [weak self] granted in
            DispatchQueue.main.async { self?.client?.mic.answered(granted) }
        }
    }

    func openSettings() {
        if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
    }

    func record(_ mode: MicrophoneMode) -> Bool {
        guard let client else { return false }
        if Self.holder !== self { Self.holder?.client?.mic.giveUp() }
        Self.holder = self
        let real = MicrophoneCapture.source == .microphone
        guard !real || AVAudioSession.sharedInstance().isInputAvailable else { return false }
        let link = client.sessionLink
        let send = { (message: StreamMessage, kind: MicrophoneCapture.Kind) in
            switch kind {
            case .format: link.send(message.serialized())      // in order, as every type 1 goes
            case .kept, .packets:
                let most = MicrophonePolicy.unsentAtMost(kept: kind == .kept) ?? .max
                let sent = link.sendMicrophone(message.serialized(), unsentAtMost: most)
                #if DEBUG
                if sent == .behind { print("mic: skipped a message (\(Int(MicrophonePolicy.maxUnsentSeconds * 1000)) ms unsent)") }
                #endif
            }
        }
        if real { client.sound.setMicrophone(capture.tap, mode: mode) }
        capture.start(onMessage: send, onFailed: { [weak self] in DispatchQueue.main.async { self?.client?.mic.lost() } })
        return true
    }

    func stopRecording() {
        client?.sound.setMicrophone(nil)
        capture.stop()
        #if DEBUG
        print("mic: no longer records")
        #endif
    }

    func setSending(_ on: Bool, mode: MicrophoneMode) { capture.setSending(on, mode: mode) }

    var savedMode: MicrophoneMode {
        get { UserDefaults.standard.string(forKey: Self.modeKey).flatMap(MicrophoneMode.init) ?? .call }
        set { UserDefaults.standard.set(newValue.rawValue, forKey: Self.modeKey) }
    }
}

/// One connection of the session, for MicController.
final class MicLink: MicController.Link {
    private weak var client: StreamClient?
    init(_ client: StreamClient) { self.client = client }

    func send(_ message: MicrophoneMessage) {
        guard let client, let payload = message.serialized() else { return }
        switch message {
        case .format(let offer) where offer.inputRequest != nil:
            // It goes with this connection or not at all: a tap that waited must not reach the Mac on a later one.
            let frame = StreamMessage(kind: .microphone, timestamp: Date().timeIntervalSince1970, isKeyframe: false, payload: payload)
            client.sessionLink.send(frame.serialized(), micTap: true)
        case .end:
            client.sessionLink.cancelWaitingMicTap()
            client.send(.microphone, payload: payload)
        default:
            client.send(.microphone, payload: payload)
        }
        #if DEBUG
        switch message {
        case .format(let f): print("mic: offer\(f.claim == true ? " (claim)" : "")\(f.pause.map { " paused: \($0)" } ?? "")")
        case .end: print("mic: end")
        case .packets: break
        }
        #endif
    }
}

extension StreamClient {
    func makeMic() -> MicController {
        let phone = PhoneMic()
        phone.client = self
        let mic = MicController(phone)
        mic.onChange = { [weak self] in
            ClientUIHooks.idleUpdate()          // the screen stays awake while Mic is on
            guard let self else { return }
            let shows = self.mic.state != .hidden
            if self.showsMic != shows { self.showsMic = shows }
            #if DEBUG
            print("mic: \(self.mic.state)")
            // `-SillMicOn 1`: Mic tapped at the first moment it can be.
            if UserDefaults.standard.bool(forKey: "SillMicOn"), !self.micTappedAtLaunch, self.mic.state == .off(nil) {
                self.micTappedAtLaunch = true
                DispatchQueue.main.async { self.mic.press() }
            }
            #endif
        }
        return mic
    }

    /// What bears on the Mic button, as it is now. Main thread.
    func microphoneLook() {
        mic.saw(MicController.Seen(link: micLink, onStream: active != .none, list: hostMicrophone, locked: lockWhy != nil,
                                   state: micState, foreground: sceneInFront))
    }

    /// Each window list's `microphone`, once `lockWhy` is this list's.
    func hostMicrophoneChanged(_ value: Int?) {
        hostMicrophone = value
        if micLink == nil { micLink = MicLink(self) }
        microphoneLook()
    }

    /// Each kind 16's `microphone` (nil from a Mac without one, and while the Mac is locked).
    func microphoneStateChanged(_ state: MicrophoneState?) {
        #if DEBUG
        if micState != state { print("mic: the Mac says \(state.map { $0.state + ($0.device.map { " (\($0))" } ?? "") } ?? "nothing")") }
        #endif
        micState = state
        microphoneLook()
    }

    /// The session goes on over a new connection, which knows nothing of this device's microphone yet: Mic says it
    /// again there, and what is heard meanwhile is kept.
    func microphoneMoved() {
        micLink = MicLink(self)
        micState = nil
        microphoneLook()
    }

    /// The connection is gone, or another starts. Mic waits for the next one, ten seconds at most.
    func microphoneSessionEnded() {
        micLink = nil
        micState = nil
        hostMicrophone = nil
        microphoneLook()
    }

    /// The Mac ended the session for good (it quit, or no longer takes this device): no one waits for it.
    func microphoneMacLeft() { mic.macLeft() }

    /// The window and the microphone themselves, watched from init.
    func observeMicrophone() {
        let center = NotificationCenter.default
        for name in [UIScene.didActivateNotification, UIScene.willDeactivateNotification, UIScene.didEnterBackgroundNotification,
                     UIApplication.didBecomeActiveNotification] {
            center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                // A scene's activation state reads its new value once its notification has gone out.
                DispatchQueue.main.async { self?.microphoneLook() }
            }
        }
        sound.onMicrophoneFailed = { [weak self] _ in self?.mic.lost() }
        center.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) { [weak self] note in
            guard let raw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
                  AVAudioSession.InterruptionType(rawValue: raw) == .began else { return }
            // iOS says so late, on the return, of an app it had only put to sleep: a gap, not a call.
            let why = (note.userInfo?[AVAudioSessionInterruptionReasonKey] as? UInt).flatMap(AVAudioSession.InterruptionReason.init)
            if why != .appWasSuspended { self?.mic.lost() }
        }
    }
}
#else
// The Mac viewer sends no microphone: this Mac's own is already here.
extension StreamClient {
    func microphoneLook() {}
    func hostMicrophoneChanged(_ value: Int?) {}
    func microphoneStateChanged(_ state: MicrophoneState?) {}
    func microphoneMoved() {}
    func microphoneSessionEnded() {}
    func microphoneMacLeft() {}
    func observeMicrophone() {}
}
#endif
