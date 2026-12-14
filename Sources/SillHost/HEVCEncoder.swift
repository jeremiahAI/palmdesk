import Foundation
import QuartzCore
import VideoToolbox
import CoreMedia
import StreamProtocol

/// HEVC encoder tuned for low latency: real time, no B-frames, keyframes on demand.
///
/// Threading, by hand and deliberately:
/// - `encode()` is called on the capture queue (and `requestKeyframe()` on the network queue or the
///   main actor). It never touches VideoToolbox itself and never waits: the frame is let in, or
///   waits in a one-slot mailbox, and it returns, so ScreenCaptureKit is never blocked by the
///   encoder. A newer frame replaces an older waiting one.
/// - `encodeQueue` (serial) hands frames to VideoToolbox one after another, in the order they were
///   let in (each is queued on it under the lock that let it in), so timestamps only go forward and
///   a requested keyframe goes with the next frame in.
///   One frame is inside VT at a time: the next goes in when the last came back, and a frame that
///   finds the place taken waits in the mailbox, where a newer one replaces it (`EncoderMailbox`,
///   which keeps this bookkeeping and is checked on its own). Latency beats quality: a frame the
///   encoder has no room for waits in the mailbox, never inside VT behind another. Two inside at
///   once was measured against the hardware's slow state and dropped (CLAUDE.md, "The 33 fps
///   plateau").
/// - A watchdog on its own queue declares the session dead when a frame has been inside VT
///   `hangAfter` seconds without an output. The owner is told (`onHung`) and starts over on the
///   software encoder, and leaves it again once a re-check finds the hardware keeping up with the
///   stream (StreamCoordinator, EncoderProbe). It has fired for two different reasons:
///   - Stuck. 2026-09-22 the Mac's hardware encoder wedged system-wide for about three hours: a
///     fresh session in a fresh process never returned a single frame. With the old direct call
///     that froze the capture queue, then `stopCapture`, then every later source switch.
///   - Busy. 2026-09-24, twice: the iOS Simulator's screen recorder runs its hardware session at
///     the encoder firmware's priority 80, a real-time session like this one at 0, and the one
///     encoder engine served the recorder while this session's frame waited 1.8 s and 8.6 s. Both
///     frames came back, and fresh sessions answered at once. The kernel's AppleAVE2 log showed it
///     (CLAUDE.md, "Frozen stream").
///   A session given up on reports on its way out whether its stalled frame ever came back
///   (`deinit`): a busy encoder hands it back, a stuck one never does.
/// - The hardware's slow state (CLAUDE.md, "The 33 fps plateau"): a session fed sparse frames for
///   about a second can settle at ~29 ms a frame instead of 9–16 and stay there through any motion
///   that follows (34 fps out of 57 captured at 3024×1964). When a stream's session does
///   (`EncoderSlowState`), the stream gets a new one in place (`replacesSlowSessions`): made on a
///   queue of its own while the old one goes on, taken at the next hand-over with a forced keyframe
///   (whose parameter sets go out with it), and the old one, holding no frame by then, completed
///   first (so its last output reaches `onEncoded` before the new session's keyframe) and
///   invalidated.
///   The mailbox, its frame ids, the watchdog and the capture carry on: a new session never counts
///   against a frame's clock, and one that hangs is a hang like any other.
final class HEVCEncoder {
    let width: Int
    let height: Int
    let software: Bool
    /// A probe's session: no counters and no lines, so a re-check while streaming leaves the
    /// stats line (whose `enc.out` is the menu's encoded fps) and the log as they were.
    let quiet: Bool
    /// Increases with every encoder this process creates, so the owner can tell an encoder made
    /// before some moment from one made after it (`latestSerial` then).
    let serial: Int
    private let fps: Int
    private let bitrate: Int
    // Policy and VT properties belong to encodeQueue; target, budget and admission settings belong to lock.
    private var rateOutput: QUICRateOutput
    private var rateTarget: Double?
    private var rateDebt: Double = 0
    private var lastRateDrain: CFTimeInterval?
    private var admissionFPS: Int
    private var lastRateAdmission: CFTimeInterval?
    private var pendingRateFrame: (CVPixelBuffer, CMTime)?
    private var rateTimer: DispatchSourceTimer?
    private var rateTimerID = 0
    private var rateRetired = false
    /// Under `lock`: host uptime of the last frame dropped to fit the rate (`enc.rateDrop`, which
    /// includes `enc.budgetDrop`, and `enc.vtDropped`), for QUICRate's app-limited guard.
    private var rateDropAt: Double?
    /// Under `lock`: the encoder's real output over the last second (`enc.outKbps`), which the
    /// frame-rate rungs judge instead of the bitrate floor.
    private var outputMeter = EncodedOutputMeter()
    var lastRateDropAt: Double? { lock.lock(); defer { lock.unlock() }; return rateDropAt }
    private let prioritizeSpeed: Bool
    /// The session frames go into. It changes only in `submit`, on `encodeQueue`, when a new one
    /// replaces it; read there and in `deinit`.
    private var session: VTCompressionSession?

    /// Called on VideoToolbox's callback thread with one access unit (length-prefixed NALs).
    var onEncoded: ((_ data: Data, _ isKeyframe: Bool, _ parameterSets: ParameterSets?) -> Void)?
    /// The stream's callback, with session-scoped LTR metadata. Probes keep using `onEncoded`.
    var onOutput: ((Data, Bool, ParameterSets?, RecoveryPolicy.Frame) -> Void)?
    /// The session stopped returning frames. Called once, on the watchdog's queue. The encoder is
    /// dead afterwards: it drops every further frame.
    var onHung: (() -> Void)?
    /// For a session given up on (the watchdog, or `abandon`) with a frame still inside: called on a
    /// utility queue once VideoToolbox has let go of that frame, with the seconds since it went in.
    /// Never called while the frame stays inside, which is what a stuck encoder does. Set it before
    /// the encoder is released.
    var onStalledFrameBack: ((TimeInterval) -> Void)?
    /// TEST ONLY (EncoderProbe's SILL_TEST_PROBE_HOLD): every frame waits this long on
    /// `encodeQueue` before it goes in, as in a starved encoder (tens of ms), a busy one (seconds)
    /// or a stuck one (for good).
    var testHoldEachFrame: TimeInterval = 0

    private static let serialLock = NSLock()
    private static var lastSerial = 0
    /// The serial of the newest encoder created so far.
    static var latestSerial: Int { serialLock.lock(); defer { serialLock.unlock() }; return lastSerial }

    // Guarded by `lock`.
    private let lock = NSLock()
    /// The frame inside VideoToolbox, the one waiting behind it, whether the session is dead, and
    /// what the next frame to go in carries (its timestamp, a requested keyframe).
    private var mailbox = EncoderMailbox<(CVPixelBuffer, CMTime)>()
    /// Forced keyframes VideoToolbox dropped and we asked for again (bounded, see `submit`).
    private var forcedRetries = 0
    /// Most recent captured frame. ScreenCaptureKit only delivers frames when the window repaints,
    /// so a client that connects while the window is static would otherwise never get a keyframe.
    private var lastFrame: CVPixelBuffer?
    private var lastFrameAt: CFTimeInterval = 0
    /// The watchdog gave up on this session (not `abandon`): its deinit says whether the frame came back.
    private var hungReported = false
    /// Watches the stream's session for the slow state; nil when it is never replaced (a quiet probe,
    /// the software encoder, or `replacesSlowSessions` off). The launch probe has one, and its one
    /// frame never meets the rule.
    private var slowState: EncoderSlowState?
    /// A new session, made and prepared, that the next frame handed over goes into.
    private var replacement: VTCompressionSession?
    private var replacementMode: EncoderMode.Mode?
    private var replacementDone: ((Bool) -> Void)?
    /// Under `lock`: a low-latency session of this stream's size could not be made.
    private var lowLatencyFailedLocked = false
    var lowLatencyFailed: Bool { lock.lock(); defer { lock.unlock() }; return lowLatencyFailedLocked }
    private var makingMode = false
    private var mode: EncoderMode.Mode
    private var epoch = UUID()
    private var acknowledgedToken: Int64?
    private var refreshRequested = false
    private var refreshRetries = 0
    /// Each failing status said once, with what went into that encode (`enc.error` counts them all,
    /// `enc.vtDropped` the frames VideoToolbox's rate control dropped with status 0).
    private var statusesSaid: Set<String> = []
    private var fakeToken: Int64 = 0
    private let fakeLTR: Bool

    private let encodeQueue = DispatchQueue(label: "sill.encode", qos: .userInteractive)
    /// The watchdog must not share `encodeQueue`: when VideoToolbox hangs, it hangs *inside*
    /// `submit` on that queue, and a timer queued behind it would never fire (seen in the self-test).
    /// A keyframe request's second look (`keyframeCheck`) runs here for the same reason.
    private let watchdogQueue = DispatchQueue(label: "sill.encode.watchdog", qos: .utility)
    private var watchdog: DispatchSourceTimer?
    static let hangAfter: CFTimeInterval = 1.5
    /// A hardware stream session that settles in the slow state is replaced (`EncoderSlowState`).
    /// Measured alone on the engine (CLAUDE.md, "The 33 fps plateau"): the resumed motion ran at
    /// 57 fps against 34 without it. False keeps each session for the stream's life.
    static let replacesSlowSessions = true
    /// `replacesSlowSessions`, unless TEST ONLY `SILL_TEST_ENCODER_RECYCLE=1` or `0` says otherwise for
    /// this process (an A/B from one binary), which it says once, when the first hardware session
    /// that is not a quiet probe's is made (in a host, the launch probe's).
    static let replacingSlowSessions: Bool = {
        guard let value = ProcessInfo.processInfo.environment["SILL_TEST_ENCODER_RECYCLE"], let n = Int(value) else {
            return replacesSlowSessions
        }
        print("TEST: a hardware stream session settled in the slow state is \(n != 0 ? "replaced" : "kept") (SILL_TEST_ENCODER_RECYCLE=\(value))")
        return n != 0
    }()

    init(width: Int, height: Int, fps: Int, bitrate: Int, prioritizeSpeed: Bool, software: Bool = false,
         quiet: Bool = false, mode: EncoderMode.Mode = .normal, fakeLTR: Bool = false) throws {
        self.width = width
        self.height = height
        self.software = software
        self.quiet = quiet
        self.fps = fps
        self.bitrate = bitrate
        self.rateOutput = QUICRateOutput(bitrate: bitrate, fps: fps, width: width, height: height)
        self.admissionFPS = fps
        self.prioritizeSpeed = prioritizeSpeed
        self.fakeLTR = software && fakeLTR
        self.mode = software && !fakeLTR ? .normal : mode
        Self.serialLock.lock(); Self.lastSerial += 1; serial = Self.lastSerial; Self.serialLock.unlock()
        session = try Self.makeSession(width: width, height: height, fps: fps, bitrate: bitrate, prioritizeSpeed: prioritizeSpeed,
                                       software: software, mode: self.mode)
        if !software, !quiet, self.mode == .normal, Self.replacingSlowSessions { slowState = EncoderSlowState(now: CACurrentMediaTime()) }

        let t = DispatchSource.makeTimerSource(queue: watchdogQueue)
        t.schedule(deadline: .now() + 0.5, repeating: 0.5, leeway: .milliseconds(100))
        t.setEventHandler { [weak self] in self?.checkWatchdog() }
        t.resume()
        watchdog = t
    }

    /// Whether this Mac's hardware makes an HEVC session of this size: VideoToolbox asked for one that
    /// must be hardware (without that it quietly makes a software one, #278), a few milliseconds, then
    /// let go. Asked once a size for the process's life.
    static func hardwareTakes(width: Int, height: Int) -> Bool {
        let key = "\(width)×\(height)"
        serialLock.lock(); let known = hardwareSizes[key]; serialLock.unlock()
        if let known { return known }
        var s: VTCompressionSession?
        let spec = [kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder: true] as CFDictionary
        let status = VTCompressionSessionCreate(allocator: nil, width: Int32(width), height: Int32(height),
                                                codecType: kCMVideoCodecType_HEVC, encoderSpecification: spec,
                                                imageBufferAttributes: nil, compressedDataAllocator: nil,
                                                outputCallback: nil, refcon: nil, compressionSessionOut: &s)
        if let s { VTCompressionSessionInvalidate(s) }
        let takes = status == noErr && s != nil
        serialLock.lock(); hardwareSizes[key] = takes; serialLock.unlock()
        return takes
    }
    private static var hardwareSizes: [String: Bool] = [:]   // under serialLock

    /// A session with this encoder's settings, ready for its first frame: the stream's first, and
    /// each one that replaces a session settled in the slow state.
    private static func makeSession(width: Int, height: Int, fps: Int, bitrate: Int, prioritizeSpeed: Bool,
                                    software: Bool, mode: EncoderMode.Mode = .normal) throws -> VTCompressionSession {
        var s: VTCompressionSession?
        var spec: [CFString: Any] = [:]
        if software { spec[kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder] = false }
        if !software, mode == .lowLatency { spec[kVTVideoEncoderSpecification_EnableLowLatencyRateControl] = true }
        let status = VTCompressionSessionCreate(
            allocator: nil, width: Int32(width), height: Int32(height),
            codecType: kCMVideoCodecType_HEVC, encoderSpecification: spec.isEmpty ? nil : spec as CFDictionary,
            imageBufferAttributes: nil, compressedDataAllocator: nil,
            outputCallback: nil, refcon: nil, compressionSessionOut: &s)
        guard status == noErr, let session = s else { throw EncoderError.create(status) }
        if !software, mode == .lowLatency {
            let ltr = VTSessionSetProperty(session, key: kVTCompressionPropertyKey_EnableLTR, value: kCFBooleanTrue)
            guard ltr == noErr else { VTCompressionSessionInvalidate(session); throw EncoderError.create(ltr) }
        }

        func set(_ key: CFString, _ value: CFTypeRef) { VTSessionSetProperty(session, key: key, value: value) }
        set(kVTCompressionPropertyKey_RealTime, kCFBooleanTrue)
        set(kVTCompressionPropertyKey_ProfileLevel, kVTProfileLevel_HEVC_Main_AutoLevel)
        set(kVTCompressionPropertyKey_AllowFrameReordering, kCFBooleanFalse)      // no B-frames
        // Keyframes are requested on demand (new client, dropped delta, source switch); this is
        // only a safety interval. Longer intervals cut the periodic IDR hitch; 4 s is the value
        // every working stream so far has used.
        // In low-latency mode recovery is by LTR refresh (step3-contract.md §2): the periodic
        // keyframe is effectively off (an hour of frames; 0 is not documented for this key).
        set(kVTCompressionPropertyKey_MaxKeyFrameInterval, (mode == .lowLatency ? fps * 3600 : fps * 4) as CFNumber)
        set(kVTCompressionPropertyKey_ExpectedFrameRate, fps as CFNumber)
        set(kVTCompressionPropertyKey_AverageBitRate, bitrate as CFNumber)
        set(kVTCompressionPropertyKey_DataRateLimits, [bitrate / 8, 1] as CFArray)
        if (prioritizeSpeed || software) && (software || mode == .normal), #available(macOS 14.0, *) {
            set(kVTCompressionPropertyKey_PrioritizeEncodingSpeedOverQuality, kCFBooleanTrue)
        }
        VTCompressionSessionPrepareToEncodeFrames(session)
        return session
    }

    /// The watchdog gave up on this session. The owner checks this after installing an encoder,
    /// because a hang report that arrived mid-switch was ignored (see StreamCoordinator).
    var isDead: Bool { lock.lock(); defer { lock.unlock() }; return mailbox.dead }

    /// Give up on this session quietly: no watchdog report, no `enc.hung`. A probe calls this when
    /// its frame has not come back in time, since the owner already knows. True when that frame
    /// is still inside VideoToolbox (then `onStalledFrameBack` tells when it comes out); false
    /// when it came back just now.
    @discardableResult
    func abandon() -> Bool {
        lock.lock()
        let inside = mailbox.giveUp()
        rateRetired = true
        resetRateBudgetLocked()
        lastFrame = nil
        pendingRateFrame = nil
        rateTimerID += 1
        let timer = rateTimer; rateTimer = nil
        let spare = replacement; replacement = nil
        lock.unlock()
        timer?.cancel()
        watchdog?.cancel()
        if let spare { Self.retire(spare) }
        return inside
    }

    deinit {
        rateTimer?.cancel()
        watchdog?.cancel()
        if let spare = replacement { Self.retire(spare) }   // made for the slow state, never used
        guard let session else { return }
        lock.lock()
        // Drain a live session with a frame let in. One given up on with a frame inside VideoToolbox
        // (the watchdog, or a probe's `abandon`) is stalled: a dead session never clears it, and
        // `since` is when that frame went in.
        let teardown = mailbox.teardown
        let report = hungReported && !quiet
        lock.unlock()
        let described = "\(software ? "software" : "hardware") HEVC \(width)×\(height)"
        let back = onStalledFrameBack
        // Never tear a live session down with a frame still inside the hardware encoder. The system
        // log for 2026-09-22 shows every wedge began with a session whose first frame never came
        // back after the session was invalidated under it (the encoder service then logs "Frame
        // POC 0 timed out" every 4 s for good, and two such orphans stalled the hardware for every
        // later session until a reboot). Draining first costs up to a frame's time on a healthy
        // session (a few ms; about 29 ms in the hardware's slow state). A dead session is not
        // drained: that call would never return if the encoder is stuck. Invalidating it can itself
        // block, so none of this runs on the caller's thread.
        //
        // The invalidate waits for a frame still inside (measured 2026-09-25: 17 ms for a 3024×1898
        // frame in flight, whose output handler ran just before it returned; 2026-09-24 the encoder
        // service's own invalidate waited 0.17 s and 7.06 s for the stalled frames, which then
        // completed). So its return is when a stalled frame came back: a busy encoder, not a stuck
        // one, which never lets go and leaves this thread blocked for good.
        DispatchQueue.global(qos: .utility).async {
            if teardown == .drain { VTCompressionSessionCompleteFrames(session, untilPresentationTimeStamp: .invalid) }
            VTCompressionSessionInvalidate(session)
            guard case .stalled(let since) = teardown else { return }
            let seconds = CACurrentMediaTime() - since
            if report {
                print("Encoder (\(described)): the stalled frame came back after \(String(format: "%.1f", seconds)) s; the encoder was busy, not stuck.")
            }
            back?(seconds)
        }
    }

    /// A window with no repaint for this long is still: a keyframe asked for then re-encodes the
    /// last frame, since no captured frame is coming to carry it.
    static let stillAfter: CFTimeInterval = 0.05

    /// Next frame becomes a keyframe (client connected, a delta was dropped, source switched).
    /// While frames are flowing the next captured frame simply carries the flag. When the window is
    /// still (no repaint in the last `stillAfter`) the last frame is re-encoded at once. A request
    /// that comes within `stillAfter` of a repaint is looked at again just after that much time has
    /// passed since the repaint (`keyframeCheck`): the window may have stopped then, and nothing
    /// would carry the flag until it repaints (a device joining, or one whose delta was dropped,
    /// waited with a black or stale picture). The flag, the decision and the re-encode's admission
    /// are one hold of the lock: a repaint that lands meanwhile goes in after the re-encode, never
    /// before it (the older picture would then go into VideoToolbox last and stay on the device
    /// until the next repaint, and `lastFrame` fall back to it).
    func requestKeyframe() {
        requestRecovery(keyframe: true)
    }

    func requestRefresh() {
        requestRecovery(keyframe: false)
    }

    /// Network queue → lock, sharing the still-window path and the existing one-slot mailbox.
    private func requestRecovery(keyframe: Bool) {
        lock.lock()
        if keyframe { mailbox.keyframeRequested = true }
        else if mode == .lowLatency { refreshRequested = true; refreshRetries = 0 }
        else { lock.unlock(); return }   // normal mode again: nothing to refresh, no extra frame
        let now = CACurrentMediaTime()
        var admission: Admission?
        var timerToCancel: DispatchSourceTimer?
        var lookAgainIn: CFTimeInterval?
        if now - lastFrameAt >= Self.stillAfter {
            if let last = lastFrame { (admission, timerToCancel) = admitLocked(last, pts: reencodePTS(), fromCapture: false, now: now) }
        } else {
            lookAgainIn = lastFrameAt + Self.stillAfter + 0.01 - now
        }
        lock.unlock()
        timerToCancel?.cancel()
        if let admission { count(admission) }
        // The watchdog's queue: never blocked by VideoToolbox, and this takes the lock only briefly.
        if let lookAgainIn { watchdogQueue.asyncAfter(deadline: .now() + lookAgainIn) { [weak self] in self?.keyframeCheck() } }
    }

    /// watchdogQueue, a little over `stillAfter` after the repaint a keyframe request came right
    /// after: the last frame is re-encoded if the flag is still set, no frame is on its way to
    /// VideoToolbox to carry it (on `encodeQueue`, or waiting in the mailbox), and the window has
    /// not repainted since. A repaint since either carried the flag or came before a later request,
    /// which then looks again itself.
    private func keyframeCheck() {
        lock.lock()
        let now = CACurrentMediaTime()
        var admission: Admission?
        var timerToCancel: DispatchSourceTimer?
        if (mailbox.keyframeRequested || refreshRequested), !mailbox.dead, !mailbox.frameOnItsWay, now - lastFrameAt >= Self.stillAfter,
           let last = lastFrame {
            (admission, timerToCancel) = admitLocked(last, pts: reencodePTS(), fromCapture: false, now: now)
        }
        lock.unlock()
        timerToCancel?.cancel()
        if let admission { count(admission) }
    }

    /// Capture queue. Returns at once.
    func encode(_ pixelBuffer: CVPixelBuffer, pts: CMTime) {
        lock.lock()
        let now = CACurrentMediaTime()
        let (admission, timerToCancel) = admitLocked(pixelBuffer, pts: pts, fromCapture: true, now: now)
        lock.unlock()
        timerToCancel?.cancel()
        count(admission)
    }

    /// Network queue → encodeQueue. Changes the live session; never creates a replacement.
    func setRateTarget(_ target: Double?) {
        encodeQueue.async { [weak self] in
            guard let self else { return }
            self.lock.lock()
            guard !self.rateRetired else { self.lock.unlock(); return }
            let now = CACurrentMediaTime()
            // Settle elapsed time at the old target before changing the drain rate.
            self.drainRateBudgetLocked(now: now)
            // The controller never goes below 300 kbit/s; anything not positive and finite means no budget.
            let target = target.flatMap { $0.isFinite && $0 > 0 ? $0 : nil }
            self.rateTarget = target
            if target == nil { self.resetRateBudgetLocked() }
            else { self.drainRateBudgetLocked(now: now) }
            self.lock.unlock()
            self.applyRate(now: now)
        }
    }

    /// Stops further rate updates and clears the live `rate.fps` gauge. Serialized against
    /// `applyRate` under `lock`, so an in-flight `encodeQueue` block cannot re-set the gauge
    /// after teardown and this retired encoder cannot clear a successor's gauge.
    func retireRate() {
        lock.lock()
        rateRetired = true
        resetRateBudgetLocked()
        pendingRateFrame = nil
        rateTimerID += 1
        let timer = rateTimer; rateTimer = nil
        if !quiet { Stats.shared.gauge("rate.fps", nil); Stats.shared.gauge("enc.outKbps", nil) }
        outputMeter.reset()
        lock.unlock()
        timer?.cancel()
    }

    private func applyRate(now: CFTimeInterval, newSession: Bool = false) {
        guard let session else { return }
        lock.lock()
        let retired = rateRetired
        let follows = software || mode == .lowLatency
        let target = rateTarget
        if newSession { outputMeter.reset() }
        let measured = outputMeter.measure(now: CACurrentMediaTime())
        let outBytes = outputMeter.bytesPerSecond(now: CACurrentMediaTime())
        lock.unlock()
        guard !retired else { return }
        let oldBitrate = rateOutput.bitrate, oldFPS = rateOutput.fps
        rateOutput.update(target: target, followsBitrate: follows, now: now, output: measured)
        if follows, newSession || oldBitrate != rateOutput.bitrate {
            VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AverageBitRate,
                                 value: rateOutput.bitrate as CFNumber)
            VTSessionSetProperty(session, key: kVTCompressionPropertyKey_DataRateLimits,
                                 value: [rateOutput.bitrate / 8, 1] as CFArray)
        }
        if newSession || oldFPS != rateOutput.fps {
            VTSessionSetProperty(session, key: kVTCompressionPropertyKey_ExpectedFrameRate,
                                 value: rateOutput.fps as CFNumber)
        }
        var oldTimer: DispatchSourceTimer?
        var flushAdmission: Admission?
        lock.lock()
        admissionFPS = rateOutput.fps
        if admissionFPS >= fps { lastRateAdmission = nil }
        if !quiet, !rateRetired {
            Stats.shared.gauge("rate.fps", rateTarget == nil ? nil : rateOutput.fps)
            Stats.shared.gauge("enc.outKbps", rateTarget == nil ? nil : outBytes.map { Int($0 * 8 / 1000) })
        }
        if !rateRetired, !mailbox.dead, pendingRateFrame != nil {
            let flushNow = CACurrentMediaTime()
            let delay = rateAdmissionDelayLocked(now: flushNow)
            if delay == 0, let (pb, pts) = pendingRateFrame {
                pendingRateFrame = nil
                rateTimerID += 1
                oldTimer = rateTimer; rateTimer = nil
                lastRateAdmission = admissionFPS < fps ? flushNow : nil
                flushAdmission = admitDirectLocked(pb, pts: pts, fromCapture: true, now: flushNow)
            } else {
                oldTimer = armRateTimerLocked(delay: delay)
            }
        }
        lock.unlock()
        oldTimer?.cancel()
        if let flushAdmission { count(flushAdmission) }
    }

    /// Under `lock`: encoded bytes are debt; idle time earns at most 100 ms of credit.
    private func drainRateBudgetLocked(now: CFTimeInterval) {
        guard !rateRetired, let target = rateTarget else { return }
        let bytesPerSecond = target / 8
        let elapsed = lastRateDrain.map { max(0, now - $0) } ?? 0
        rateDebt = max(-bytesPerSecond * 0.1, rateDebt - bytesPerSecond * elapsed)
        lastRateDrain = now
    }

    private func resetRateBudgetLocked() {
        rateDebt = 0
        lastRateDrain = nil
    }

    /// Under `lock`: both gates must be open. Keep the existing fps tolerance, but never
    /// spend positive byte debt early. The timer rechecks this when callbacks add more debt.
    private func rateAdmissionDelayLocked(now: CFTimeInterval) -> CFTimeInterval {
        drainRateBudgetLocked(now: now)
        var delay: CFTimeInterval = 0
        if !rateRetired, let target = rateTarget, rateDebt > 0 {
            delay = rateDebt / (target / 8)
        }
        if admissionFPS < fps, let lastRateAdmission {
            let remaining = lastRateAdmission + 1 / Double(admissionFPS) - now
            if remaining > 0.001 { delay = max(delay, remaining) }
        }
        return delay
    }

    private typealias Admission = EncoderMailbox<(CVPixelBuffer, CMTime)>.Admission

    /// Under `lock`: arms (or replaces) the one-shot encodeQueue timer that flushes `pendingRateFrame`
    /// when both the admission interval and byte debt expire. Returns any previous timer to cancel outside `lock`.
    private func armRateTimerLocked(delay: CFTimeInterval) -> DispatchSourceTimer? {
        let old = rateTimer
        rateTimerID += 1
        let token = rateTimerID
        let t = DispatchSource.makeTimerSource(queue: encodeQueue)
        t.schedule(deadline: .now() + delay, repeating: .never, leeway: .milliseconds(1))
        t.setEventHandler { [weak self] in self?.flushPendingRateFrame(timerID: token) }
        t.resume()
        rateTimer = t
        return old
    }

    /// Under `lock`: hands an admitted frame to the mailbox and queues `submit` on `encodeQueue`
    /// before `lock` is released.
    private func admitDirectLocked(_ pixelBuffer: CVPixelBuffer, pts: CMTime, fromCapture: Bool, now: CFTimeInterval) -> Admission {
        // Deliberately skipped captures are not evidence that the encoder is slow.
        if fromCapture, !mailbox.dead { slowState?.captured(at: now) }
        let admission = mailbox.admit((pixelBuffer, pts), now: now)
        if admission != .dropped {
            lastFrame = pixelBuffer
            // A re-encode of the last frame is not a repaint: it must not make the window look live
            // to the next requestKeyframe, or a retry after a dropped keyframe would do nothing.
            if fromCapture { lastFrameAt = now }
        }
        if case .goesIn(let id) = admission { encodeQueue.async { [weak self] in self?.submit(pixelBuffer, pts: pts, id: id) } }
        return admission
    }

    /// Under `lock`: a new frame goes in, waits in the mailbox, or is dropped. A frame let in is
    /// queued on `encodeQueue` before the lock is released, so the queue's order is the order the
    /// frames were let in, whichever thread let each in (the capture queue, the network queue, the
    /// main actor, VideoToolbox's callback thread): `async` never waits, and the capture queue
    /// still never waits on VideoToolbox.
    private func admitLocked(_ pixelBuffer: CVPixelBuffer, pts: CMTime, fromCapture: Bool, now: CFTimeInterval) -> (Admission, DispatchSourceTimer?) {
        var timerToCancel: DispatchSourceTimer?
        // Recovery re-encodes wait for the budget too, and go out as the next admitted frame;
        // `budgetPTS` keeps the debt to about one frame's worth, so the wait stays short.
        if !mailbox.dead, (fromCapture && admissionFPS < fps) || (!rateRetired && rateTarget != nil) {
            // Retain the newest picture so still-window recovery encodes the latest view,
            // without advancing `lastFrameAt` (keyframeCheck relies on it).
            lastFrame = pixelBuffer
            let delay = rateAdmissionDelayLocked(now: now)
            if delay > 0 {
                if fromCapture, rateTarget != nil, rateDebt > 0 { bump("enc.budgetDrop") }
                pendingRateFrame = (pixelBuffer, pts)
                if rateTimer == nil {
                    timerToCancel = armRateTimerLocked(delay: delay)
                }
                return (.dropped, timerToCancel)
            }
            lastRateAdmission = admissionFPS < fps ? now : nil
            pendingRateFrame = nil
            if rateTimer != nil {
                rateTimerID += 1
                timerToCancel = rateTimer
                rateTimer = nil
            }
        } else if !fromCapture, let pending = pendingRateFrame, pending.0 === pixelBuffer {
            // Still-window recovery is encoding this exact picture now; no need to flush it again.
            pendingRateFrame = nil
            if rateTimer != nil {
                rateTimerID += 1
                timerToCancel = rateTimer
                rateTimer = nil
            }
        }
        return (admitDirectLocked(pixelBuffer, pts: pts, fromCapture: fromCapture, now: now), timerToCancel)
    }

    /// encodeQueue: admission interval expired after a rate-dropped capture. Encodes the newest
    /// dropped frame so a static screen never stays stuck on the previous picture.
    private func flushPendingRateFrame(timerID: Int) {
        var oldTimer: DispatchSourceTimer?
        var admission: Admission?
        lock.lock()
        guard timerID == rateTimerID else { lock.unlock(); return }
        let now = CACurrentMediaTime()
        if mailbox.dead || rateRetired {
            pendingRateFrame = nil
            rateTimerID += 1
            oldTimer = rateTimer; rateTimer = nil
            lock.unlock()
            oldTimer?.cancel()
            return
        }
        guard let (pb, pts) = pendingRateFrame else {
            rateTimerID += 1
            oldTimer = rateTimer; rateTimer = nil
            lock.unlock()
            oldTimer?.cancel()
            return
        }
        let delay = rateAdmissionDelayLocked(now: now)
        if delay > 0 {
            oldTimer = armRateTimerLocked(delay: delay)
            lock.unlock()
            oldTimer?.cancel()
            return
        }
        pendingRateFrame = nil
        rateTimerID += 1
        oldTimer = rateTimer; rateTimer = nil
        lastRateAdmission = admissionFPS < fps ? now : nil
        admission = admitDirectLocked(pb, pts: pts, fromCapture: true, now: now)
        lock.unlock()
        oldTimer?.cancel()
        if let admission { count(admission) }
    }

    /// Under `lock`: a re-encode of the last frame is stamped just after the last timestamp handed
    /// to VideoToolbox (`EncoderMailbox.handOver` still moves it past any frame let in before it).
    private func reencodePTS() -> CMTime {
        let lastPTS = mailbox.lastPTS
        return lastPTS.isValid ? CMTimeAdd(lastPTS, CMTime(value: 1, timescale: 1000)) : CMClockGetTime(CMClockGetHostTimeClock())
    }

    /// The counters for an admission, once the lock is released.
    private func count(_ admission: Admission) {
        switch admission {
        case .goesIn: break
        case .waits(let replaced): if replaced { bump("enc.mailboxDrop") }   // newer frame wins
        case .dropped:
            if isDead { bump("enc.deadDrop") } else { bump("enc.rateDrop"); noteRateDrop() }
        }
    }

    private func noteRateDrop() {
        lock.lock()
        rateDropAt = ProcessInfo.processInfo.systemUptime
        lock.unlock()
    }

    /// encodeQueue: frames go into VideoToolbox one after another, in the order they were let in,
    /// one inside at a time (`EncoderMailbox`).
    /// encodeQueue only. While the byte budget holds frames back, the gap before a frame is the
    /// budget's doing, and VideoToolbox spends a gap's worth of bitrate on the frame after it: a
    /// 3 s gap buys a 3 s frame, whose debt makes the next gap 3 s again. So the encoder is shown
    /// at most one nominal frame interval between frames (`budgetSkew` is taken off every later
    /// timestamp; nothing downstream reads the timestamps). Off while no rate target is set.
    private var budgetSkew = CMTime.zero
    private var lastRealPTS: CMTime?
    private func budgetPTS(_ real: CMTime) -> CMTime {
        lock.lock()
        let budgeted = !rateRetired && rateTarget != nil
        lock.unlock()
        defer { lastRealPTS = real }
        guard budgeted, let last = lastRealPTS, real.isValid, last.isValid else { return CMTimeSubtract(real, budgetSkew) }
        let cap = CMTime(seconds: 1 / Double(max(fps, 1)), preferredTimescale: 1_000_000)
        let gap = CMTimeSubtract(real, last)
        if CMTimeCompare(gap, cap) > 0 { budgetSkew = CMTimeAdd(budgetSkew, CMTimeSubtract(gap, cap)) }
        return CMTimeSubtract(real, budgetSkew)
    }

    private func submit(_ pixelBuffer: CVPixelBuffer, pts requested: CMTime, id: Int) {
        guard var session else { return }
        lock.lock()
        let now = CACurrentMediaTime()
        let handOver = mailbox.handOver(id, pts: requested, now: now)
        // A new session is waiting (the slow state): this frame goes into it. The old one holds no
        // frame now, since this one was let in only once the last came back.
        var retired: VTCompressionSession?
        var switched: ((Bool) -> Void)?
        if handOver != nil, let next = replacement {
            replacement = nil
            retired = session
            session = next
            self.session = next
            if let nextMode = replacementMode {
                mode = nextMode
                slowState = !software && !quiet && nextMode == .normal && Self.replacingSlowSessions
                    ? EncoderSlowState(now: now) : nil
                replacementMode = nil
                switched = replacementDone
                replacementDone = nil
                makingMode = false
            }
            resetRateBudgetLocked()
            epoch = UUID()
            acknowledgedToken = nil
            refreshRequested = false
            slowState?.swapped(at: now)
        }
        let outputEpoch = epoch, outputMode = mode
        let refresh = handOver != nil && refreshRequested && mode == .lowLatency
        if handOver != nil { refreshRequested = false }
        let ack = acknowledgedToken
        if handOver != nil { acknowledgedToken = nil }
        let syntheticToken: Int64? = fakeLTR && mode == .lowLatency ? fakeToken : nil
        if syntheticToken != nil { fakeToken += 1 }
        lock.unlock()
        guard let handOver else { return }   // a frame queued just before the watchdog gave up
        if let retired {
            // The old session's last output may not have reached `onEncoded` yet: its handler let
            // this frame in (`frameReturned`) before handing its own frame on (`handle`), and the new
            // session calls back on a thread of its own. Should that handler be descheduled for longer
            // than the new keyframe takes (22–30 ms at 3024×1964), the device would get the old
            // delta after the keyframe that flushed its references, and show nothing new until the
            // next keyframe (up to 4 s). Completing the old session first waits for that handler to
            // return (it holds no frame: measured on this Mac's hardware, 0.07–0.13 ms after the
            // handler ends). Never under `lock`, which the handler takes. Were this ever to block
            // for good, this frame's clock, started at its hand-over, still fires the watchdog.
            VTCompressionSessionCompleteFrames(retired, untilPresentationTimeStamp: .invalid)
            Self.retire(retired)
        }
        if retired != nil { applyRate(now: now, newSession: true) }
        switched?(true)
        if handOver.ptsFixed { bump("enc.ptsFixed") }
        // A new session starts with a keyframe anyway; forcing it keeps the retry below for it.
        let forced = handOver.keyframe || retired != nil
        var options: [CFString: Any] = [:]
        if forced { options[kVTEncodeFrameOptionKey_ForceKeyFrame] = true }
        if outputMode == .lowLatency, !fakeLTR {
            if let ack { options[kVTEncodeFrameOptionKey_AcknowledgedLTRTokens] = [NSNumber(value: ack)] }
            if refresh && !forced { options[kVTEncodeFrameOptionKey_ForceLTRRefresh] = true }
        }
        let props: CFDictionary? = options.isEmpty ? nil : options as CFDictionary
        let pts = budgetPTS(handOver.pts)

        if testHoldEachFrame > 0 { Thread.sleep(forTimeInterval: testHoldEachFrame) }
        if id == TestHang.frame, !quiet, !software, TestHang.take() {
            // TEST ONLY (SILL_TEST_ENCODER_HANG): this frame waits here, then goes in late and comes
            // back, as frames did in a busy engine on 2026-09-24. The watchdog fires meanwhile.
            print("TEST: holding frame \(id) of the hardware HEVC \(width)×\(height) session for \(Int(TestHang.hold)) s before it goes in (SILL_TEST_ENCODER_HANG)")
            Thread.sleep(forTimeInterval: TestHang.hold)
        }
        let status = VTCompressionSessionEncodeFrame(session, imageBuffer: pixelBuffer, presentationTimeStamp: pts,
                                                     duration: .invalid, frameProperties: props, infoFlagsOut: nil) { [weak self] status, flags, sampleBuffer in
            guard let self else { return }
            // A session the watchdog gave up on may still cough up late output. Its clients have
            // moved on to a new session (new size, new parameter sets): never forward it.
            let bytes = status == noErr ? sampleBuffer.map { CMSampleBufferGetTotalSampleSize($0) } : nil
            guard self.frameReturned(id, bytes: bytes, keyframe: sampleBuffer.map(Self.isKeyframe) ?? false) else { return }
            guard status == noErr, let sampleBuffer else {
                self.bump("enc.error")
                // Status 0 with FrameDropped: the low-latency rate control skipped it (no error).
                if status == noErr, flags.contains(.frameDropped) { self.bump("enc.vtDropped"); self.noteRateDrop() }
                self.sayStatus(status, refused: false, ack: ack, refresh: refresh, forced: forced, mode: outputMode)
                // A dropped frame's acknowledgement may never have reached the encoder: pass it again.
                if let ack { self.rearm(ack, epoch: outputEpoch) }
                // VideoToolbox dropped the frame (real-time mode over its data-rate cap). A forced
                // keyframe must not go with it: on a static window nothing would ask again and a
                // client waiting for a keyframe would wait for good.
                if forced { self.retryKeyframe() }
                else if refresh { self.retryRefresh() }
                return
            }
            self.bump("enc.out")
            self.handle(sampleBuffer, epoch: outputEpoch, mode: outputMode, refresh: refresh && !forced, syntheticToken: syntheticToken, acknowledged: ack, forced: forced)
        }
        if status != noErr {
            // Refused outright; the handler may never run. Free the slot ourselves, or the watchdog
            // would call a transient error a hang and drop the stream to the software encoder.
            bump("enc.refused")
            sayStatus(status, refused: true, ack: ack, refresh: refresh, forced: forced, mode: outputMode)
            if let ack { rearm(ack, epoch: outputEpoch) }
            if forced { retryKeyframe() }
            else if refresh { retryRefresh() }
            frameReturned(id, bytes: nil)
        }
    }

    /// A failing VideoToolbox status, once per value and what the encode carried, so a run says
    /// why frames fail (`enc.error` alone does not).
    private func sayStatus(_ status: OSStatus, refused: Bool, ack: Int64?, refresh: Bool, forced: Bool, mode: EncoderMode.Mode) {
        guard !quiet else { return }
        let carried = [ack.map { _ in "an acknowledged LTR token" }, refresh && !forced ? "ForceLTRRefresh" : nil,
                       forced ? "a forced keyframe" : nil].compactMap { $0 }
        let key = "\(status) \(refused) \(carried)"
        lock.lock(); let fresh = statusesSaid.insert(key).inserted; lock.unlock()
        guard fresh else { return }
        print("Encoder (\(software ? "software" : "hardware") HEVC \(width)×\(height), \(mode.rawValue)): a frame \(refused ? "was refused" : status == noErr ? "was dropped (no output)" : "came back") with status \(status)\(carried.isEmpty ? "" : " (it carried \(carried.joined(separator: ", ")))").")
    }

    /// Tokens cross the network queue back to the encoder lock. A retired session's delayed ack
    /// must never acknowledge a numerically identical token of its successor.
    func acknowledge(_ token: Int64, epoch: UUID) {
        lock.lock(); defer { lock.unlock() }
        guard self.epoch == epoch, mode == .lowLatency else { return }
        // Only the newest globally delivered frame is needed, keeping this mailbox bounded too.
        acknowledgedToken = token
    }

    private func rearm(_ token: Int64, epoch: UUID) {
        lock.lock(); defer { lock.unlock() }
        if self.epoch == epoch, mode == .lowLatency, acknowledgedToken == nil { acknowledgedToken = token }
    }

    private func retryRefresh() {
        lock.lock()
        let again = refreshRetries < 3 && mode == .lowLatency && !mailbox.dead
        if again { refreshRetries += 1; refreshRequested = true }
        lock.unlock()
        if again { watchdogQueue.asyncAfter(deadline: .now() + Self.stillAfter + 0.01) { [weak self] in self?.keyframeCheck() } }
    }

    /// Network queue. Build off-thread while capture carries on, then use the existing swap at
    /// hand-over. A still window also needs a hand-over to take the replacement.
    func switchMode(_ wanted: EncoderMode.Mode, done: @escaping (Bool) -> Void) {
        lock.lock()
        guard !mailbox.dead, !makingMode, wanted != mode, !software || fakeLTR else {
            let same = wanted == mode
            lock.unlock(); done(same); return
        }
        makingMode = true
        lock.unlock()
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            guard let self else { done(false); return }
            func make() -> VTCompressionSession? {
                try? Self.makeSession(width: self.width, height: self.height, fps: self.fps,
                                      bitrate: self.bitrate, prioritizeSpeed: self.prioritizeSpeed,
                                      software: self.software, mode: wanted)
            }
            // Creating a low-latency session can fail once and work the next time (-12902, seen
            // on this hardware): one more try before the stream stays on keyframe recovery.
            let made = make() ?? (wanted == .lowLatency ? make() : nil)
            self.lock.lock()
            if made == nil, wanted == .lowLatency { self.lowLatencyFailedLocked = true }
            let taken = made != nil && !self.mailbox.dead
            let spare = taken ? self.replacement : nil
            if taken {
                self.replacement = made
                self.replacementMode = wanted
                self.replacementDone = done
            } else { self.makingMode = false }
            self.lock.unlock()
            if let spare { Self.retire(spare) }
            if taken { self.requestKeyframe() }
            else { if let made { Self.retire(made) }; done(false) }
        }
    }

    /// The forced keyframe was dropped: ask again, a bounded number of times per request.
    private func retryKeyframe() {
        lock.lock()
        let again = forcedRetries < 3
        if again { forcedRetries += 1 }
        lock.unlock()
        if again { requestKeyframe() }
    }

    /// VT callback thread (or `submit` on a refusal): the frame's place is free; the waiting frame,
    /// if there is one, takes it. Returns false when the session is dead, so late output is not
    /// forwarded. A duplicate notice for a frame already back (an error status *and* a handler
    /// call) frees nothing. `bytes`: it came back encoded, this long (nil: refused or dropped).
    @discardableResult
    private func frameReturned(_ id: Int, bytes: Int?, keyframe: Bool = false) -> Bool {
        lock.lock()
        let now = CACurrentMediaTime()
        // The slow state is judged on frames that came back encoded, timed from their hand-over.
        var event: EncoderSlowState.Event?
        if let bytes, !mailbox.dead, let inside = mailbox.inside, inside.id == id, inside.handed {
            event = slowState?.returned(turnaround: now - inside.since, bytes: bytes, at: now)
            outputMeter.record(bytes: bytes, keyframe: keyframe, at: now)
            if !rateRetired, rateTarget != nil {
                drainRateBudgetLocked(now: now)
                let before = rateDebt
                rateDebt += Double(bytes)
                // A keyframe holds back at most one frame interval more: paying it off at a low
                // target would withhold every capture for hundreds of ms, each one a stall.
                if keyframe, let target = rateTarget {
                    rateDebt = min(rateDebt, max(before, 0) + target / 8 / Double(max(1, admissionFPS)))
                }
            }
        }
        let outcome = mailbox.returned(id, now: now)
        // Queued before the lock is released, like every frame let in (`admitLocked`).
        if case .next(let (pb, pts), let next) = outcome { encodeQueue.async { [weak self] in self?.submit(pb, pts: pts, id: next) } }
        lock.unlock()
        if let event { slowStateSays(event) }
        switch outcome {
        case .late: return false
        case .duplicate, .freed, .next: return true
        }
    }

    /// watchdogQueue, every 0.5 s. `encodeQueue` may be blocked inside VideoToolbox for good at this
    /// point; that thread is abandoned with the session.
    private func checkWatchdog() {
        lock.lock()
        let hung = mailbox.giveUpIfHung(now: CACurrentMediaTime(), after: Self.hangAfter)
        var spare: VTCompressionSession?
        var timer: DispatchSourceTimer?
        if hung {
            hungReported = true
            lastFrame = nil
            pendingRateFrame = nil
            rateTimerID += 1
            timer = rateTimer; rateTimer = nil
            spare = replacement; replacement = nil
        }   // lastFrame: 8+ MB at Retina size, no longer needed
        lock.unlock()
        guard hung else { return }
        timer?.cancel()
        if let spare { Self.retire(spare) }
        watchdog?.cancel()
        bump("enc.hung")
        if !quiet {
            print("Encoder (\(software ? "software" : "hardware") HEVC \(width)×\(height)) returned nothing for \(Int(Self.hangAfter * 1000)) ms: giving up on this session")
        }
        onHung?()
    }

    /// What the slow-state watch asks for, outside the lock: a new session, or the one line saying
    /// how the last one went.
    private func slowStateSays(_ event: EncoderSlowState.Event) {
        switch event {
        case .replace: makeReplacement()
        case .judged(let report): print(Self.describe(report, session: "hardware HEVC \(width)×\(height)"))
        }
    }

    /// A new session with the stream's settings, made on a queue of its own while the old one goes
    /// on (making one takes tens of ms, which must count against no frame's clock); `submit` hands
    /// the next frame to it. One that cannot be made leaves the stream on the old one.
    private func makeReplacement() {
        let (w, h, fps, bitrate, speed) = (width, height, fps, bitrate, prioritizeSpeed)
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let made = try? HEVCEncoder.makeSession(width: w, height: h, fps: fps, bitrate: bitrate, prioritizeSpeed: speed, software: false)
            guard let self else { if let made { HEVCEncoder.retire(made) }; return }
            self.lock.lock()
            let taken = made != nil && !self.mailbox.dead && !self.makingMode && self.mode == .normal && self.replacement == nil
            if taken { self.replacement = made } else { self.slowState?.replacementFailed(at: CACurrentMediaTime()) }
            self.lock.unlock()
            if !taken, let made { HEVCEncoder.retire(made) }
        }
    }

    /// A session holding no frame, invalidated off the caller's queue (the call can block).
    private static func retire(_ session: VTCompressionSession) {
        DispatchQueue.global(qos: .utility).async {
            VTCompressionSessionCompleteFrames(session, untilPresentationTimeStamp: .invalid)
            VTCompressionSessionInvalidate(session)
        }
    }

    /// The line a new session's verdict prints, once per new session.
    static func describe(_ r: EncoderSlowState.Report, session: String) -> String {
        func ms(_ t: CFTimeInterval) -> String { "\(Int((t * 1000).rounded())) ms" }
        let size = r.keyframeBytes >= 1_000_000 ? String(format: "%.1f MB", Double(r.keyframeBytes) / 1_000_000)
                                                : "\(Int((Double(r.keyframeBytes) / 1000).rounded())) kB"
        let before = "Encoder (\(session)): frames took \(ms(r.slow.turnaround)) each (\(Int(r.slow.outputFPS.rounded())) fps out of \(Int(r.slow.inputFPS.rounded())) captured)"
        let cost = "a \(size) keyframe, \(ms(r.gap)) between frames"
        guard let t = r.turnaround else {
            return "\(before); a new session took over (\(cost)), and the picture went still before it could be timed."
        }
        if r.noFaster {
            return "\(before); a new session takes \(ms(t)), no faster, so this stream keeps it and gets no other (\(cost))."
        }
        return "\(before); a new session takes \(ms(t)) (\(cost))."
    }

    /// Every counter this encoder keeps goes through here: a quiet one (a probe) keeps none.
    private func bump(_ key: String) {
        if !quiet { Stats.shared.bump(key) }
    }

    private static func isKeyframe(_ sb: CMSampleBuffer) -> Bool {
        guard let arr = CMSampleBufferGetSampleAttachmentsArray(sb, createIfNecessary: false) as? [[CFString: Any]],
              let first = arr.first, let notSync = first[kCMSampleAttachmentKey_NotSync] as? Bool else { return true }
        return !notSync
    }

    private func handle(_ sb: CMSampleBuffer, epoch: UUID, mode: EncoderMode.Mode, refresh: Bool, syntheticToken: Int64?, acknowledged: Int64?, forced: Bool) {
        let isKey = Self.isKeyframe(sb)
        var ps: ParameterSets?
        if isKey, let desc = CMSampleBufferGetFormatDescription(sb) {
            ps = Self.parameterSets(from: desc)
            lock.lock(); forcedRetries = 0; lock.unlock()
        }
        guard let block = CMSampleBufferGetDataBuffer(sb) else { return }
        let length = CMBlockBufferGetDataLength(block)
        var data = Data(count: length)
        let copied = data.withUnsafeMutableBytes { raw -> OSStatus in
            CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: length, destination: raw.baseAddress!)
        }
        guard copied == noErr else { return }
        let attachments = CMSampleBufferGetSampleAttachmentsArray(sb, createIfNecessary: false) as? [[CFString: Any]]
        let token = syntheticToken ?? (CMGetAttachment(sb, key: kVTSampleAttachmentKey_RequireLTRAcknowledgementToken,
                                                     attachmentModeOut: nil) as? NSNumber)?.int64Value
            ?? (attachments?.first?[kVTSampleAttachmentKey_RequireLTRAcknowledgementToken] as? NSNumber)?.int64Value
        // TEST ONLY: a software refresh is an ordinary delta marked recovery. This is correct
        // only because the fake never drops an encoder reference; it does not prove HEVC LTR.
        let frame = RecoveryPolicy.Frame(epoch: epoch, mode: mode, token: mode == .lowLatency ? token : nil,
                                         recovery: refresh && !isKey, acknowledged: acknowledged,
                                         forced: forced, refreshAsked: refresh)
        onOutput?(data, isKey, ps, frame)
        onEncoded?(data, isKey, ps)
    }

    static func parameterSets(from desc: CMFormatDescription) -> ParameterSets? {
        var count = 0
        var nalLen: Int32 = 0
        guard CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(desc, parameterSetIndex: 0, parameterSetPointerOut: nil,
                                                                 parameterSetSizeOut: nil, parameterSetCountOut: &count,
                                                                 nalUnitHeaderLengthOut: &nalLen) == noErr else { return nil }
        var sets: [Data] = []
        for i in 0..<count {
            var ptr: UnsafePointer<UInt8>?
            var size = 0
            guard CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(desc, parameterSetIndex: i, parameterSetPointerOut: &ptr,
                                                                     parameterSetSizeOut: &size, parameterSetCountOut: nil,
                                                                     nalUnitHeaderLengthOut: nil) == noErr, let ptr else { return nil }
            sets.append(Data(bytes: ptr, count: size))
        }
        return ParameterSets(nalUnitHeaderLength: Int(nalLen), sets: sets)
    }

    enum EncoderError: Error { case create(OSStatus) }

    /// TEST ONLY. `SILL_TEST_ENCODER_HANG=N`: the first N hardware stream sessions of this process
    /// each hold their 90th frame on `encodeQueue` for 3 s before handing it to VideoToolbox (later
    /// frames wait in the mailbox), so the watchdog fires 1.5 s after it went in, the owner falls
    /// back to the software encoder, and the frame then goes in and comes back late, as in a busy
    /// engine (2026-09-24). N = 2 makes the return to the hardware hang once more, for the
    /// re-check's backoff. Probes (quiet) never take one. Read once; nothing else changes without
    /// the variable.
    private enum TestHang {
        static let frame = 90
        static let hold: TimeInterval = 3
        private static let lock = NSLock()
        private static var left = Int(ProcessInfo.processInfo.environment["SILL_TEST_ENCODER_HANG"] ?? "") ?? 0
        static func take() -> Bool {
            lock.lock(); defer { lock.unlock() }
            guard left > 0 else { return false }
            left -= 1
            return true
        }
    }
}
