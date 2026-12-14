// Encoder-free check of the real HEVCEncoder.swift (with the real EncoderMailbox.swift and
// EncoderProbe.swift) against the stand-in VideoToolbox in FakeVT.swift, in real time: capture,
// network and callback threads as the host has them. What EncoderMailbox's own check cannot see:
// the glue's threads, locks and queues, the frames a stuck encoder keeps, the keyframe's second
// look on the watchdog's queue, a new session for the slow state (E7).
//
//   Scripts/encoder-check/run.sh encoder
// E7 checks whatever `HEVCEncoder.replacingSlowSessions` is for the run: run.sh runs the check with
// SILL_TEST_ENCODER_RECYCLE=1 (E1–E7) and =0 (E7 alone, `encoder-check E7`).
import Foundation
import CoreMedia
import CoreVideo
import QuartzCore

setvbuf(stdout, nil, _IOLBF, 0)
Inject.install()
let onlyE7 = CommandLine.arguments.dropFirst().first == "E7"
// Read before any encoder is made, so a TEST line from SILL_TEST_ENCODER_RECYCLE prints here, not
// inside E1's "prints nothing when made".
let replacing = HEVCEncoder.replacingSlowSessions
print("new sessions for the slow state: \(replacing ? "on" : "off")")

var checks = 0, failures = 0
func expect(_ ok: Bool, _ what: @autoclosure () -> String) {
    checks += 1
    if !ok { failures += 1; print("  FAIL: \(what())") }
}

print("== the real HEVCEncoder against a stand-in VideoToolbox")

func sleepUntil(_ t: CFTimeInterval) {
    let d = t - CACurrentMediaTime()
    if d > 0.002 { Thread.sleep(forTimeInterval: d - 0.0015) }
    while CACurrentMediaTime() < t {}
}

/// Runs `body` with stdout going to a pipe, and returns what it printed (a few lines at most).
func capturingStdout(_ body: () -> Void) -> String {
    fflush(stdout)
    let pipe = Pipe()
    let saved = dup(STDOUT_FILENO)
    dup2(pipe.fileHandleForWriting.fileDescriptor, STDOUT_FILENO)
    body()
    fflush(stdout)
    dup2(saved, STDOUT_FILENO); close(saved)
    pipe.fileHandleForWriting.closeFile()
    return String(data: pipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8) ?? ""
}

func makeEncoder(software: Bool = false, quiet: Bool = false) -> HEVCEncoder {
    try! HEVCEncoder(width: 16, height: 16, fps: 60, bitrate: 1_000_000, prioritizeSpeed: false, software: software, quiet: quiet)
}

/// Output times, thread-safe.
final class Outputs {
    private let lock = UnfairLock()
    private var times: [CFTimeInterval] = []
    private var keys = 0
    func add(key: Bool) { lock.run { times.append(CACurrentMediaTime()); if key { keys += 1 } } }
    var all: [CFTimeInterval] { lock.run { times } }
    var keyframes: Int { lock.run { keys } }
}

/// Feeds `count` new frames at `fps` from a capture queue, numbered from `from`. Returns when the
/// last went in, with the time the first did.
@discardableResult
func feed(_ enc: HEVCEncoder, count: Int, fps: Double = 60, from: Int = 0, capture: DispatchQueue) -> CFTimeInterval {
    let start = CACurrentMediaTime() + 0.005
    for i in 0..<count {
        sleepUntil(start + Double(i) / fps)
        let frame = makeFrame(seq: from + i)
        capture.sync { enc.encode(frame, pts: CMTime(value: CMTimeValue(from + i), timescale: 60)) }
    }
    return start
}

// E10: incompressible output ignores VT bitrate hints. Only input admission holds the rate.
if CommandLine.arguments.dropFirst().first == "E10" {
    let capture = DispatchQueue(label: "capture.budget")
    let frameBytes = 16_000
    let target = 500_000.0
    func waitFor(_ test: () -> Bool) {
        let deadline = CACurrentMediaTime() + 2
        while !test(), CACurrentMediaTime() < deadline { Thread.sleep(forTimeInterval: 0.002) }
    }
    func budgetEncoder(firstIsKey: Bool = false) -> HEVCEncoder {
        FakeVT.reset(plan: { _, _, _, _ in .returnAfter(0.001) }, frameBytes: frameBytes, firstIsKey: firstIsKey)
        let enc = makeEncoder(software: true)
        enc.setRateTarget(target)
        // The gauge is installed after the target and admission settings, under the encoder lock.
        waitFor { Stats.shared.take()["rate.fps"] == 60 }
        return enc
    }
    func send(_ enc: HEVCEncoder, _ seq: Int) {
        capture.sync { enc.encode(makeFrame(seq: seq), pts: CMTime(value: Int64(seq), timescale: 60)) }
    }

    do {
        _ = Stats.shared.take()
        let enc = budgetEncoder()
        let session = FakeVT.lastSession
        let sizes = Shared<[Int]>([])
        enc.onEncoded = { data, _, _ in sizes.value += [data.count] }
        let start = feed(enc, count: 600, capture: capture)
        sleepUntil(start + 10)
        let bytes = FakeVT.callsOf(session).filter { $0.at < start + 10 }.count * frameBytes
        let expected = target / 8 * 10
        print("E10: 60 fps capture, 16 KB frames: \(bytes) bytes / 10 s (target \(Int(expected)))")
        expect(abs(Double(bytes) - expected) <= expected * 0.1, "admitted bytes stay within 10% of target")
        expect(!sizes.value.isEmpty && sizes.value.allSatisfy { $0 == frameBytes }, "fake emits 16 KB despite VT bitrate hints")
        let counts = Stats.shared.take()
        expect((counts["enc.budgetDrop"] ?? 0) > 500, "budget reports withheld captures")
        expect(counts["enc.rateDrop"] == counts["enc.budgetDrop"], "budget withholds also count as rate drops")
        enc.retireRate()
    }

    // Stop capture during debt: the timer must flush just the newest picture, without a repaint.
    for keyframe in [false, true] {
        let enc = budgetEncoder()
        let session = FakeVT.lastSession
        let outputs = Outputs()
        enc.onEncoded = { _, key, _ in
            outputs.add(key: key)
        }
        send(enc, 1)
        waitFor { outputs.all.count == 1 }
        send(enc, 2)
        send(enc, 3)
        if keyframe { enc.requestKeyframe() }
        Thread.sleep(forTimeInterval: 0.1)
        expect(FakeVT.callsOf(session).count == 1, "debt withholds the burst and recovery")
        waitFor { outputs.all.count == 2 }
        let calls = FakeVT.callsOf(session)
        expect(calls.map(\.seq) == [1, 3], "still screen flushes only the newest picture")
        if calls.count == 2 {
            expect(calls[1].at - calls[0].at >= 0.15, "pending picture waits for byte debt")
            expect(calls[1].forced == keyframe, "next admitted picture carries the requested keyframe")
        }
        expect(outputs.keyframes == (keyframe ? 1 : 0), "requested recovery is encoded as a keyframe")
        Thread.sleep(forTimeInterval: 0.3)
        expect(FakeVT.callsOf(session).count == 2, "pending picture is encoded only once")
        enc.retireRate()
    }

    do {
        let enc = budgetEncoder()
        let session = FakeVT.lastSession
        let outputs = Outputs()
        enc.onEncoded = { _, key, _ in outputs.add(key: key) }
        send(enc, 1)
        waitFor { outputs.all.count == 1 }
        send(enc, 2)
        let removed = CACurrentMediaTime()
        enc.setRateTarget(nil)
        waitFor { outputs.all.count == 2 }
        expect((FakeVT.callsOf(session).last?.at ?? .infinity) - removed < 0.1,
               "nil target immediately flushes pending picture despite debt")
        _ = Stats.shared.take()
        let printed = capturingStdout { feed(enc, count: 30, from: 3, capture: capture) }
        Thread.sleep(forTimeInterval: 0.05)
        let restored = FakeVT.callsOf(session).count - 2
        // Allow ordinary mailbox replacement when the real-time harness is descheduled.
        // The counter assertion below separately forbids any rate/budget withholding.
        expect(restored >= 27, "nil target restores 60 fps capture throughput: \(restored) of 30")
        let counts = Stats.shared.take()
        expect(counts["enc.budgetDrop"] == nil && counts["enc.rateDrop"] == nil && counts["rate.fps"] == nil,
               "rate off adds no budget or rate stats")
        expect(printed.isEmpty, "rate off adds no stdout")
        enc.retireRate()
    }
    // A keyframe's debt holds back at most one frame interval: at a low target, paying off its
    // 16 KB (256 ms here) would withhold every capture behind it, a stall on the device.
    do {
        let enc = budgetEncoder(firstIsKey: true)
        let session = FakeVT.lastSession
        let outputs = Outputs()
        enc.onEncoded = { _, key, _ in outputs.add(key: key) }
        send(enc, 1)
        waitFor { outputs.all.count == 1 }
        expect(outputs.keyframes == 1, "the session's first frame is a keyframe")
        send(enc, 2)
        waitFor { outputs.all.count == 2 }
        let calls = FakeVT.callsOf(session)
        expect(calls.count == 2 && calls[1].at - calls[0].at < 0.1,
               "a keyframe's debt withholds at most one frame interval")
        send(enc, 3)
        Thread.sleep(forTimeInterval: 0.08)
        expect(FakeVT.callsOf(session).count == 2, "a delta's debt still withholds the next capture")
        enc.retireRate()
    }
    // Long idle time must not bank enough credit for a burst of oversized frames.
    do {
        let enc = budgetEncoder()
        let session = FakeVT.lastSession
        let outputs = Outputs()
        enc.onEncoded = { _, key, _ in outputs.add(key: key) }
        Thread.sleep(forTimeInterval: 0.7)
        send(enc, 1)
        waitFor { outputs.all.count == 1 }
        send(enc, 2)
        Thread.sleep(forTimeInterval: 0.08)
        expect(FakeVT.callsOf(session).count == 1, "idle credit is capped at 100 ms")
        waitFor { outputs.all.count == 2 }
        let calls = FakeVT.callsOf(session)
        expect(calls.count == 2 && calls[1].at - calls[0].at >= 0.15,
               "16 KB costs at least 156 ms after using 100 ms credit")
        // Retirement discards both debt and the pending picture, and cancels its timer.
        send(enc, 3)
        enc.retireRate()
        send(enc, 4)
        waitFor { outputs.all.count == 3 }
        Thread.sleep(forTimeInterval: 0.3)
        expect(FakeVT.callsOf(session).map(\.seq) == [1, 2, 4],
               "retirement clears budget and cancels pending flush")
        withExtendedLifetime(enc) {}
    }
    print(failures == 0 ? "PASS: \(checks) byte budget checks" : "FAIL: \(failures) of \(checks) byte budget checks")
    exit(failures == 0 ? 0 : 1)
}

// E9 proves the live property/admission wiring with the real encoder and no VT engine.
if CommandLine.arguments.dropFirst().first == "E9" {
    func property(_ session: Int, _ key: CFString) -> Int? {
        FakeVT.lock.run { (FakeVT.propertyValues[session]?[key as String] as? NSNumber)?.intValue }
    }
    func waitFor(_ test: () -> Bool) {
        let deadline = CACurrentMediaTime() + 2
        while !test(), CACurrentMediaTime() < deadline { Thread.sleep(forTimeInterval: 0.005) }
    }
    let capture = DispatchQueue(label: "capture.rate")
    for (software, mode) in [(false, EncoderMode.Mode.normal), (true, .normal), (false, .lowLatency)] {
        FakeVT.reset(plan: { _, _, _, _ in .returnAfter(0.001) })
        let enc = try! HEVCEncoder(width: 16, height: 16, fps: 60, bitrate: 1_000_000,
                                   prioritizeSpeed: false, software: software, quiet: true, mode: mode)
        let session = FakeVT.lastSession
        let live = software || mode == .lowLatency
        enc.setRateTarget(300_000)
        waitFor { property(session, live ? kVTCompressionPropertyKey_AverageBitRate : kVTCompressionPropertyKey_ExpectedFrameRate) == (live ? 300_000 : 15) }
        expect(property(session, kVTCompressionPropertyKey_AverageBitRate) == (live ? 300_000 : 1_000_000), "live bitrate only on capable encoders")
        expect(property(session, kVTCompressionPropertyKey_ExpectedFrameRate) == (live ? 60 : 15), "ExpectedFrameRate follows admission")
        if live {
            let limit = FakeVT.lock.run { (FakeVT.propertyValues[session]?[kVTCompressionPropertyKey_DataRateLimits as String] as? [Int])?.first }
            expect(limit == 37_500, "DataRateLimits follows live bitrate")
        }
        feed(enc, count: 30, from: 900_000, capture: capture)
        Thread.sleep(forTimeInterval: 0.05)
        let limited = FakeVT.callsOf(session).count
        expect(live ? limited >= 27 : (6...9).contains(limited), "actual frame admission at selected fps: \(limited)")
        enc.setRateTarget(nil)
        waitFor { property(session, kVTCompressionPropertyKey_AverageBitRate) == 1_000_000 && property(session, kVTCompressionPropertyKey_ExpectedFrameRate) == 60 }
        feed(enc, count: 30, from: 900_030, capture: capture)
        Thread.sleep(forTimeInterval: 0.05)
        expect(FakeVT.callsOf(session).count - limited >= 27, "full admission restored")
        expect(property(session, kVTCompressionPropertyKey_AverageBitRate) == 1_000_000, "configured bitrate restored")
        expect(FakeVT.lastSession == session, "rate control never creates a session")
    }
    FakeVT.reset(plan: { _, n, _, _ in .returnAfter(n <= 10 ? 0.009 : 0.030) })
    let limited = makeEncoder()
    let session = FakeVT.lastSession
    limited.setRateTarget(300_000)
    waitFor { property(session, kVTCompressionPropertyKey_ExpectedFrameRate) == 15 }
    feed(limited, count: 190, from: 910_000, capture: capture)
    Thread.sleep(forTimeInterval: 0.1)
    expect(FakeVT.lastSession == session, "skipped captures do not trigger slow-state replacement")

    // Static screen under lowered admission: newest dropped frame is flushed when the interval expires.
    FakeVT.reset(plan: { _, _, _, _ in .returnAfter(0.001) })
    let staticEnc = try! HEVCEncoder(width: 16, height: 16, fps: 60, bitrate: 1_000_000,
                                     prioritizeSpeed: false, software: false, quiet: true, mode: .normal)
    let staticSession = FakeVT.lastSession
    staticEnc.setRateTarget(300_000)
    waitFor { property(staticSession, kVTCompressionPropertyKey_ExpectedFrameRate) == 15 }
    capture.sync { staticEnc.encode(makeFrame(seq: 920_001), pts: CMTime(value: 1, timescale: 60)) }
    Thread.sleep(forTimeInterval: 0.01)
    capture.sync { staticEnc.encode(makeFrame(seq: 920_002), pts: CMTime(value: 2, timescale: 60)) }
    Thread.sleep(forTimeInterval: 0.01)
    capture.sync { staticEnc.encode(makeFrame(seq: 920_003), pts: CMTime(value: 3, timescale: 60)) }
    waitFor { FakeVT.callsOf(staticSession).count >= 1 }
    expect(FakeVT.callsOf(staticSession).map(\.seq) == [920_001], "only admitted frame goes in immediately")
    waitFor { FakeVT.callsOf(staticSession).count >= 2 }
    expect(FakeVT.callsOf(staticSession).map(\.seq) == [920_001, 920_003],
           "newest dropped frame encodes when admission interval expires: \(FakeVT.callsOf(staticSession).map(\.seq))")

    // Dropped frames must not advance lastFrameAt, so keyframeCheck still fires on a still screen.
    FakeVT.reset(plan: { _, _, _, _ in .returnAfter(0.001) })
    let kfEnc = try! HEVCEncoder(width: 16, height: 16, fps: 60, bitrate: 1_000_000,
                                 prioritizeSpeed: false, software: false, quiet: true, mode: .normal)
    let kfSession = FakeVT.lastSession
    kfEnc.setRateTarget(150_000)
    waitFor { property(kfSession, kVTCompressionPropertyKey_ExpectedFrameRate) == 10 }
    let t0 = CACurrentMediaTime()
    capture.sync { kfEnc.encode(makeFrame(seq: 930_001), pts: CMTime(value: 1, timescale: 60)) }
    sleepUntil(t0 + 0.015)
    kfEnc.requestKeyframe()
    sleepUntil(t0 + 0.035)
    capture.sync { kfEnc.encode(makeFrame(seq: 930_002), pts: CMTime(value: 2, timescale: 60)) }
    sleepUntil(t0 + 0.085)
    let beforeTimer = FakeVT.callsOf(kfSession)
    expect(beforeTimer.count == 1, "keyframeCheck preserves the request until rate admission opens")
    sleepUntil(t0 + 0.14)
    let afterTimer = FakeVT.callsOf(kfSession)
    expect(afterTimer.count == 2 && afterTimer[1].forced && afterTimer[1].seq == 930_002,
           "next admitted frame carries recovery once, with the newest picture")

    // Retiring rate clears rate.fps gauge and makes later setRateTarget calls no-ops.
    _ = Stats.shared.take()
    FakeVT.reset(plan: { _, _, _, _ in .returnAfter(0.001) })
    let retiredEnc = makeEncoder()
    let retiredSession = FakeVT.lastSession
    retiredEnc.setRateTarget(300_000)
    waitFor { property(retiredSession, kVTCompressionPropertyKey_ExpectedFrameRate) == 15 }
    retiredEnc.retireRate()
    retiredEnc.setRateTarget(500_000)
    Thread.sleep(forTimeInterval: 0.05)
    expect(Stats.shared.take()["rate.fps"] == nil, "retireRate clears rate.fps and blocks later setRateTarget")

    print(failures == 0 ? "PASS: \(checks) rate wiring checks" : "FAIL: \(failures) of \(checks) rate wiring checks")
    exit(failures == 0 ? 0 : 1)
}

// E1: every kind of session (a stream's on the hardware, a probe's, the software encoder's) lets
// one frame in at a time, and none prints anything when it is made.
// E8 exercises the real optional LTR path with stand-in VT; no probe pixel buffers are needed.
if CommandLine.arguments.dropFirst().first == "E8" {
    FakeVT.reset()
    let enc = try! HEVCEncoder(width: 16, height: 16, fps: 60, bitrate: 1_000_000,
                               prioritizeSpeed: true, quiet: true, mode: .lowLatency)
    let done = DispatchSemaphore(value: 0)
    let outputLock = UnfairLock()
    var outputs: [(key: Bool, frame: RecoveryPolicy.Frame)] = []
    enc.onOutput = { _, key, _, frame in
        outputLock.run { outputs.append((key, frame)) }
        done.signal()
    }
    enc.encode(makeFrame(seq: 1), pts: CMTime(value: 1, timescale: 60))
    expect(done.wait(timeout: .now() + 1) == .success, "LTR first frame returns")
    let first = outputLock.run { outputs[0] }
    expect(first.key && first.frame.token == 0, "sample-buffer token zero extracted from initial keyframe")
    enc.acknowledge(0, epoch: first.frame.epoch)
    Thread.sleep(forTimeInterval: 0.07)
    enc.requestRefresh()
    expect(done.wait(timeout: .now() + 1) == .success, "still-window refresh returns")
    let refreshed = outputLock.run { outputs.last! }
    expect(!refreshed.key && refreshed.frame.recovery, "still refresh is a non-key recovery output")
    let calls = FakeVT.callsOf(FakeVT.lastSession)
    expect(calls.last?.refresh == true && calls.last?.acks == [0], "VT receives ForceLTRRefresh and only delivered token")
    let ltrSession = FakeVT.lastSession
    let properties = FakeVT.lock.run { FakeVT.properties[ltrSession] ?? [] }
    expect(properties.contains(kVTCompressionPropertyKey_EnableLTR as String), "EnableLTR set")
    expect(!properties.contains(kVTCompressionPropertyKey_PrioritizeEncodingSpeedOverQuality as String), "unsupported speed property omitted")
    let switched = DispatchSemaphore(value: 0)
    enc.switchMode(.normal) { ok in expect(ok, "mode replacement installed"); switched.signal() }
    expect(switched.wait(timeout: .now() + 1) == .success, "still window installs normal replacement")
    expect(done.wait(timeout: .now() + 1) == .success, "replacement's first output returns")
    let normal = outputLock.run { outputs.last! }
    expect(normal.key && normal.frame.mode == .normal && normal.frame.epoch != first.frame.epoch,
           "replacement starts with a keyframe in a new epoch")
    let lowAgain = DispatchSemaphore(value: 0)
    enc.switchMode(.lowLatency) { ok in expect(ok, "low-latency replacement installed"); lowAgain.signal() }
    expect(lowAgain.wait(timeout: .now() + 1) == .success, "still window installs low-latency replacement")
    expect(done.wait(timeout: .now() + 1) == .success, "new low-latency first output")
    enc.acknowledge(999, epoch: first.frame.epoch)
    enc.requestRefresh()
    expect(done.wait(timeout: .now() + 1) == .success, "new epoch refresh returns")
    expect(FakeVT.callsOf(FakeVT.lastSession).last?.acks == [], "old epoch tokens never acknowledged to replacement")
    let fallback = outputLock.run { outputs.last! }
    expect(fallback.key && !fallback.frame.recovery, "VT IDR fallback follows the existing keyframe path")
    let fake = try! HEVCEncoder(width: 16, height: 16, fps: 60, bitrate: 1_000_000,
                                prioritizeSpeed: false, software: true, quiet: true, mode: .lowLatency, fakeLTR: true)
    let fakeDone = DispatchSemaphore(value: 0)
    var fakeOutputs: [(key: Bool, frame: RecoveryPolicy.Frame)] = []
    fake.onOutput = { _, key, _, frame in outputLock.run { fakeOutputs.append((key, frame)) }; fakeDone.signal() }
    fake.encode(makeFrame(seq: 2), pts: CMTime(value: 1, timescale: 60))
    expect(fakeDone.wait(timeout: .now() + 1) == .success, "fake software first frame returns")
    fake.requestRefresh()
    expect(fakeDone.wait(timeout: .now() + 1) == .success, "fake software still refresh returns")
    let fakeFrames = outputLock.run { fakeOutputs }
    expect(fakeFrames.count == 2 && fakeFrames.map { $0.frame.token } == [0, 1], "fake tokens increase")
    expect(fakeFrames.last?.key == false && fakeFrames.last?.frame.recovery == true, "fake refresh is a normal software delta")
    let fakeSession = FakeVT.lastSession
    let fakeSpec = FakeVT.lock.run { FakeVT.specifications[fakeSession] ?? [:] }
    let fakeProperties = FakeVT.lock.run { FakeVT.properties[fakeSession] ?? [] }
    expect(fakeSpec[kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder as String] == false
           && fakeSpec[kVTVideoEncoderSpecification_EnableLowLatencyRateControl as String] == nil,
           "fake mode never selects hardware or low-latency VT")
    expect(!fakeProperties.contains(kVTCompressionPropertyKey_EnableLTR as String), "fake mode never sets EnableLTR")
    withExtendedLifetime((enc, fake)) {}
    print(failures == 0 ? "PASS: \(checks) LTR checks" : "FAIL: \(failures) of \(checks) LTR checks")
    exit(failures == 0 ? 0 : 1)
}

if !onlyE7 {
    var held: [String: Int] = [:]
    var printed = ""
    for (name, software, quiet) in [("hardware", false, false), ("probe", false, true), ("software", true, false)] {
        FakeVT.reset(plan: { _, _, _, _ in .returnAfter(0.030) })
        var enc: HEVCEncoder?
        printed += capturingStdout { enc = makeEncoder(software: software, quiet: quiet) }
        let session = FakeVT.lastSession
        let capture = DispatchQueue(label: "capture.e1", qos: .userInteractive)
        feed(enc!, count: 12, capture: capture)
        Thread.sleep(forTimeInterval: 0.1)
        held[name] = FakeVT.lock.run { FakeVT.maxHeld[session] ?? 0 }
        withExtendedLifetime(enc) {}
    }
    print("inside at most: hardware \(held["hardware"] ?? -1), probe \(held["probe"] ?? -1), software \(held["software"] ?? -1); printed \(printed.isEmpty ? "nothing" : printed.debugDescription)")
    expect(held.values.allSatisfy { $0 == 1 } && held.count == 3, "frames inside at most: \(held), not 1 each")
    expect(printed.isEmpty, "making the sessions printed \(printed.debugDescription)")
}

// E2: a stream at 60 fps against frames that each take 30 ms, then 9 ms (outputs in decode
// order): one over the turnaround (~33 fps), then the capture rate.
for (turnaround, low, high) in [(0.030, 25.0, 34.0), (0.009, 55.0, 61.0)] where !onlyE7 {
    FakeVT.reset(plan: { _, _, _, _ in .returnAfter(turnaround) })
    let enc = makeEncoder()
    let session = FakeVT.lastSession
    let outs = Outputs()
    enc.onEncoded = { _, key, _ in outs.add(key: key) }
    let capture = DispatchQueue(label: "capture", qos: .userInteractive)
    let start = feed(enc, count: 90, capture: capture)
    Thread.sleep(forTimeInterval: 0.2)
    let window = outs.all.filter { $0 >= start + 0.5 && $0 < start + 1.5 }
    let rate = Double(window.count)
    let held = FakeVT.lock.run { FakeVT.maxHeld[session] ?? 0 }
    let calls = FakeVT.callsOf(session)
    let pts = calls.map(\.pts)
    print(String(format: "steady, %.0f ms a frame at 60 fps: %.0f fps out, at most %d inside, %d encode calls for 90 frames", turnaround * 1000, rate, held, calls.count))
    expect(held == 1, "\(Int(turnaround * 1000)) ms a frame: at most \(held) inside VideoToolbox, not 1")
    expect(rate >= low && rate <= high, "\(Int(turnaround * 1000)) ms a frame: \(rate) fps, not \(low) to \(high)")
    expect(zip(pts, pts.dropFirst()).allSatisfy { CMTimeCompare($0, $1) < 0 }, "timestamps handed to VideoToolbox went backwards")
    expect(outs.keyframes >= 1, "no keyframe (the session's first frame is one)")
    withExtendedLifetime(enc) {}
}

/// A value shared between threads.
final class Shared<T> {
    private let lock = UnfairLock()
    private var v: T
    init(_ v: T) { self.v = v }
    var value: T { get { lock.run { v } } set { lock.run { v = newValue } } }
}

/// A stream fed at 60 fps from a capture queue, each frame a new one numbered from `base`, until
/// the watchdog reports a hang or `seconds` pass; then the owner lets go of the encoder, as the
/// coordinator does when it restarts the source. The frames still alive `settle` seconds later are
/// the ones the encoder (or the stand-in VideoToolbox) never let go of.
func streamThenRelease(base: Int, seconds: Double, settle: Double) -> (hungAt: Double?, alive: [Int]) {
    let t0 = CACurrentMediaTime()
    let hungAt = Shared<Double?>(nil)
    var enc: HEVCEncoder? = makeEncoder()
    enc!.onHung = { hungAt.value = CACurrentMediaTime() - t0 }
    let capture = DispatchQueue(label: "capture", qos: .userInteractive)
    let count = Int(seconds * 60)
    for i in 0..<count {
        sleepUntil(t0 + Double(i) / 60)
        if hungAt.value != nil { break }
        let e = enc!
        // Each in its own pool: the main thread's is never drained here, and would keep frames.
        autoreleasepool { capture.sync { e.encode(makeFrame(seq: base + i), pts: CMTime(value: CMTimeValue(i), timescale: 60)) } }
    }
    enc = nil
    Thread.sleep(forTimeInterval: settle)
    return (hungAt.value, Tracker.alive.filter { $0 >= base && $0 < base + count })
}

/// `n` re-checks' tests in a row; the test frames still alive `settle` seconds after the last.
func probesThenSettle(_ n: Int, settle: Double) -> (ok: [Bool], alive: [Int]) {
    let from = probeSeqNow + 1
    var ok: [Bool] = []
    for _ in 0..<n { autoreleasepool { ok.append(EncoderProbe.throughput(width: 16, height: 16).ok) } }
    let to = probeSeqNow
    Thread.sleep(forTimeInterval: settle)
    return (ok, Tracker.alive.filter { $0 >= from && $0 <= to })
}

// E3: what a stuck encoder keeps for good: the one frame inside it, whether it stuck on its first
// frame (every session and probe through the 2026-09-22 wedge) or mid-stream. A busy encoder
// hands everything back.
if !onlyE7 {
    FakeVT.reset(plan: { _, call, _, software in call == 1 && !software ? .stuck : .returnAfter(0.005) })
    let r = streamThenRelease(base: 10_000, seconds: 3, settle: 0.5)
    print("stream stuck on its first frame: hung at \(r.hungAt.map { String(format: "%.2f s", $0) } ?? "never"), frames kept \(r.alive)")
    expect(r.hungAt != nil && r.alive == [10_000], "stuck on its first frame: frames kept \(r.alive), not [10000]")

    FakeVT.reset(plan: { _, call, _, software in call == 1 && !software ? .blockCall : .returnAfter(0.005) })
    let b = streamThenRelease(base: 20_000, seconds: 3, settle: 0.5)
    print("stream whose first encode call never returns: hung at \(b.hungAt.map { String(format: "%.2f s", $0) } ?? "never"), frames kept \(b.alive)")
    expect(b.hungAt != nil && b.alive == [20_000], "first call blocked: frames kept \(b.alive), not [20000]")

    FakeVT.reset(plan: { _, call, _, software in call == 50 && !software ? .stuck : .returnAfter(0.005) })
    let m = streamThenRelease(base: 30_000, seconds: 4, settle: 0.5)
    print("stream stuck at its 50th frame: hung at \(m.hungAt.map { String(format: "%.2f s", $0) } ?? "never"), frames kept \(m.alive)")
    expect(m.hungAt != nil && m.alive.count == 1, "stuck mid-stream: \(m.alive.count) frames kept, not 1")

    FakeVT.reset(plan: { _, call, _, software in call == 50 && !software ? .returnAfter(2.5) : .returnAfter(0.005) })
    let busy = streamThenRelease(base: 40_000, seconds: 4, settle: 3.0)
    print("stream whose 50th frame comes back after 2.5 s: hung at \(busy.hungAt.map { String(format: "%.2f s", $0) } ?? "never"), frames kept \(busy.alive)")
    expect(busy.hungAt != nil && busy.alive.isEmpty, "busy: frames kept \(busy.alive) after they came back")

    FakeVT.reset(plan: { _, call, _, _ in call == 1 ? .stuck : .returnAfter(0.005) })
    let stuckBefore = EncoderProbe.stuckProbes
    let wedge = probesThenSettle(8, settle: 0.5)
    print("eight re-checks, each stuck on its first frame: ok \(wedge.ok.filter { $0 }.count) of 8, test frames kept \(wedge.alive.count), stuckProbes \(EncoderProbe.stuckProbes - stuckBefore) more")
    expect(wedge.ok.allSatisfy { !$0 } && wedge.alive.count == 8, "eight wedged re-checks keep \(wedge.alive.count) test frames, not 8")
    expect(EncoderProbe.stuckProbes - stuckBefore == 8, "eight wedged re-checks: stuckProbes up by \(EncoderProbe.stuckProbes - stuckBefore), not 8")

    FakeVT.reset(plan: { _, call, _, _ in call == 5 ? .stuck : .returnAfter(0.005) })
    let fifth = probesThenSettle(1, settle: 0.5)
    print("a re-check stuck at its 5th frame: ok \(fifth.ok), test frames kept \(fifth.alive.count)")
    expect(fifth.ok == [false] && fifth.alive.count == 1, "a re-check stuck at its 5th frame keeps \(fifth.alive.count), not 1")
}

// E4: one engine doing one frame at a time, 0.9 s each: slow, not hung, so the watchdog stays
// quiet.
if !onlyE7 {
    FakeVT.reset(plan: { _, _, _, _ in .returnAfter(0.9) }, serial: true)
    let hungAt = Shared<Double?>(nil)
    let enc = makeEncoder()
    let session = FakeVT.lastSession
    let t0 = CACurrentMediaTime()
    enc.onHung = { hungAt.value = CACurrentMediaTime() - t0 }
    let outs = Outputs()
    enc.onEncoded = { _, key, _ in outs.add(key: key) }
    let capture = DispatchQueue(label: "capture", qos: .userInteractive)
    feed(enc, count: 240, capture: capture)
    let held = FakeVT.lock.run { FakeVT.maxHeld[session] ?? 0 }
    print("serial engine at 0.9 s a frame for 4 s: \(outs.all.count) out, at most \(held) inside, watchdog \(hungAt.value.map { String(format: "at %.2f s", $0) } ?? "quiet")")
    expect(hungAt.value == nil, "serial engine at 0.9 s a frame: the watchdog fired at \(hungAt.value ?? -1) s")
    expect(held == 1, "serial engine at 0.9 s a frame: at most \(held) inside, not 1")
    withExtendedLifetime(enc) {}
}

/// Frames that went into VideoToolbox after newer content (a lower number after a higher one).
func inversions(_ calls: [Call]) -> Int {
    let seqs = calls.filter { !$0.refused }.map(\.seq)
    return zip(seqs, seqs.dropFirst()).filter { $0.1 < $0.0 }.count
}

// E5: frames reach VideoToolbox in the order they were let in, whichever thread let each in.
// Deschedules are stood in for by `Inject`: the thread sleeps right after its Nth NSLock unlock.
if !onlyE7 {
    let capture = DispatchQueue(label: "sill.capture", qos: .userInteractive)
    let network = DispatchQueue(label: "sill.net", qos: .userInteractive)
    // (a) A still window: a keyframe request on the network queue re-encodes the last frame, and a
    // repaint lands 1 ms later. The network thread sleeps 4 ms after its first or second unlock
    // (the decision and the admission were two holds, and the re-encode was queued after the
    // second: either gap let the repaint go in first, then the older picture after it).
    for sleepOn in [1, 2] {
        var inverted = 0, trials = 0
        for t in 1...10 {
            FakeVT.reset(plan: { _, _, _, _ in .returnAfter(0.009) })
            let enc = makeEncoder()
            let session = FakeVT.lastSession
            let base = 100_000 + sleepOn * 10_000 + t * 100
            for i in 1...5 {
                autoreleasepool { capture.sync { enc.encode(makeFrame(seq: base + i), pts: CMClockGetTime(CMClockGetHostTimeClock())) } }
                Thread.sleep(forTimeInterval: 1.0 / 60)
            }
            Thread.sleep(forTimeInterval: 0.08)                    // still: the request re-encodes
            let done = DispatchSemaphore(value: 0)
            network.async {
                Inject.arm(sleepOn: sleepOn, delay: 0.004)
                enc.requestKeyframe()
                Inject.disarm()
                done.signal()
            }
            Thread.sleep(forTimeInterval: 0.001)
            autoreleasepool { capture.sync { enc.encode(makeFrame(seq: base + 6), pts: CMClockGetTime(CMClockGetHostTimeClock())) } }
            done.wait()
            Thread.sleep(forTimeInterval: 0.06)
            let calls = FakeVT.callsOf(session)
            trials += 1
            if inversions(calls) > 0 { inverted += 1 }
            let pts = calls.map(\.pts)
            expect(zip(pts, pts.dropFirst()).allSatisfy { CMTimeCompare($0, $1) < 0 }, "re-encode race: timestamps went backwards")
            expect(calls.last?.seq == base + 6, "re-encode race: the last frame into VideoToolbox is \((calls.last?.seq ?? 0) - base), not the repaint (6)")
            withExtendedLifetime(enc) {}
        }
        print("a re-encode and a repaint 1 ms apart, the network thread held 4 ms after unlock \(sleepOn): older picture into VideoToolbox last in \(inverted) of \(trials)")
        expect(inverted == 0, "re-encode race (after unlock \(sleepOn)): older picture last in \(inverted) of \(trials)")
    }
    // (b) No stand-in deschedule: four encoders, each a still window where a keyframe request and a
    // repaint are released together at a swept offset, for 2 s.
    FakeVT.reset(plan: { _, _, _, _ in .returnAfter(0.009) })
    let group = DispatchGroup()
    let tally = Shared<(trials: Int, both: Int, inverted: Int)>((0, 0, 0))
    let deadline = CACurrentMediaTime() + 2
    for e in 0..<4 {
        group.enter()
        Thread.detachNewThread {
            let enc = makeEncoder()
            let session = FakeVT.lastSession
            let cap = DispatchQueue(label: "sill.capture.\(e)", qos: .userInteractive)
            let net = DispatchQueue(label: "sill.net.\(e)", qos: .userInitiated)
            var seq = 300_000 + e * 10_000
            autoreleasepool { cap.sync { enc.encode(makeFrame(seq: seq), pts: CMClockGetTime(CMClockGetHostTimeClock())) } }
            var t = 0
            while CACurrentMediaTime() < deadline {
                Thread.sleep(forTimeInterval: 0.052)               // still for over 50 ms
                let before = FakeVT.callsOf(session).count
                seq += 1
                let frame = makeFrame(seq: seq)
                let go = UnsafeMutablePointer<Int>.allocate(capacity: 1); go.initialize(to: 0)
                let spin = (t * 37) % 400
                let pair = DispatchGroup()
                pair.enter(); pair.enter()
                net.async { while go.pointee == 0 { OSMemoryBarrier() }; enc.requestKeyframe(); pair.leave() }
                cap.async {
                    while go.pointee == 0 { OSMemoryBarrier() }
                    var x = 0; for i in 0..<spin { x &+= i }; if x == -1 { print("") }
                    enc.encode(frame, pts: CMClockGetTime(CMClockGetHostTimeClock())); pair.leave()
                }
                Thread.sleep(forTimeInterval: 0.0003)
                go.pointee = 1; OSMemoryBarrier()
                pair.wait()
                Thread.sleep(forTimeInterval: 0.03)
                go.deallocate()
                let calls = Array(FakeVT.callsOf(session).dropFirst(before))
                var v = tally.value
                v.trials += 1
                if calls.count == 2 { v.both += 1; if inversions(calls) > 0 { v.inverted += 1 } }
                tally.value = v
                t += 1
            }
            withExtendedLifetime(enc) {}
            group.leave()
        }
    }
    group.wait()
    let v = tally.value
    print("no stand-in deschedule, 4 encoders for 2 s: \(v.trials) requests beside a repaint, \(v.both) with both going in, older picture last in \(v.inverted)")
    expect(v.inverted == 0, "natural race: older picture into VideoToolbox last in \(v.inverted) of \(v.both)")
}

// E6: a keyframe asked for within 50 ms of the last repaint of a window that then stays still (a
// device joining, or one whose delta was dropped). No captured frame is coming to carry the flag,
// so the request is looked at again 60 ms after that repaint (`keyframeCheck`, on the watchdog's
// queue) and the last frame re-encoded; before, nothing went in until the window next repainted.
// While repaints go on, the next one carries the flag and nothing is re-encoded, and a last
// repaint still waiting in the mailbox at the second look carries it itself.
if !onlyE7 {
    let capture = DispatchQueue(label: "sill.capture.e6", qos: .userInteractive)
    let network = DispatchQueue(label: "sill.net.e6", qos: .userInteractive)
    /// Twelve repaints at 60 fps numbered from `base`, a keyframe request from the network queue
    /// `gap` after the last one's encode call, repaints at `repaintsAfter` seconds after it, then
    /// `watch` seconds. The session's encode calls, the forced ones among those made at or after
    /// the request, and when the last of the twelve went in.
    func run(turnaround: Double, gap: Double, repaintsAfter: [Double] = [], watch: Double = 0.5, base: Int)
        -> (calls: [Call], forced: [Call], lastAt: CFTimeInterval) {
        FakeVT.reset(plan: { _, _, _, _ in .returnAfter(turnaround) })
        let enc = makeEncoder()
        let session = FakeVT.lastSession
        var lastAt: CFTimeInterval = 0
        let start = CACurrentMediaTime() + 0.005
        for i in 0..<12 {
            sleepUntil(start + Double(i) / 60)
            autoreleasepool { capture.sync { enc.encode(makeFrame(seq: base + i), pts: CMTime(value: CMTimeValue(i), timescale: 60)) } }
            lastAt = CACurrentMediaTime()
        }
        sleepUntil(lastAt + gap)
        var requestAt: CFTimeInterval = 0
        network.sync { requestAt = CACurrentMediaTime(); enc.requestKeyframe() }
        for (k, offset) in repaintsAfter.enumerated() {
            sleepUntil(lastAt + offset)
            autoreleasepool { capture.sync { enc.encode(makeFrame(seq: base + 12 + k), pts: CMTime(value: CMTimeValue(12 + k), timescale: 60)) } }
        }
        Thread.sleep(forTimeInterval: watch)
        let calls = FakeVT.callsOf(session)
        withExtendedLifetime(enc) {}
        return (calls, calls.filter { $0.forced && $0.at >= requestAt }, lastAt)
    }
    func ms(_ t: Double) -> String { String(format: "%.0f ms", t * 1000) }
    var delays: [String] = []
    for (k, gap) in [0.005, 0.020, 0.040].enumerated() {
        let base = 400_000 + k * 100
        let r = run(turnaround: 0.009, gap: gap, base: base)
        let f = r.forced.first
        delays.append(f.map { ms($0.at - r.lastAt) } ?? "none")
        expect(r.forced.count == 1, "keyframe \(ms(gap)) after the last repaint, then still: \(r.forced.count) forced frames went in, not 1")
        expect(f?.seq == base + 11, "keyframe \(ms(gap)) after the last repaint: the forced frame is \(f.map { "\($0.seq - base)" } ?? "none"), not the last picture (11)")
        if let f { expect(f.at - r.lastAt < 0.3, "keyframe \(ms(gap)) after the last repaint: the forced frame went in \(ms(f.at - r.lastAt)) after it, not about 60 ms") }
    }
    print("a keyframe 5, 20 and 40 ms after the last repaint, then still: forced frame in \(delays.joined(separator: ", ")) after the repaint")
    // 150 ms a frame: the last repaint still waits in the mailbox at the second look, 60 ms after it.
    do {
        let base = 400_500
        let r = run(turnaround: 0.150, gap: 0.010, base: base)
        let f = r.forced.first
        print("a keyframe 10 ms after the last repaint, which waits in the mailbox behind a 150 ms frame: \(r.forced.count) forced, " +
              (f.map { "picture \($0.seq - base) with its own timestamp: \(CMTimeCompare($0.pts, CMTime(value: 11, timescale: 60)) == 0 ? "yes" : "no"), in \(ms($0.at - r.lastAt)) after the repaint" } ?? "none"))
        expect(r.forced.count == 1 && f?.seq == base + 11, "waiting in the mailbox: forced \(r.forced.map { $0.seq - base }), not the last picture (11) once")
        expect(f.map { CMTimeCompare($0.pts, CMTime(value: 11, timescale: 60)) == 0 } == true,
               "waiting in the mailbox: the forced frame went in with \(f.map { CMTimeGetSeconds($0.pts) } ?? -1) s, not the repaint's own 11/60 s (a re-encode replaced it)")
    }
    // Repaints go on after a request 5 ms after one: the next repaint carries it, nothing is re-encoded.
    do {
        let base = 400_600
        let r = run(turnaround: 0.009, gap: 0.005, repaintsAfter: (1...12).map { Double($0) / 60 }, watch: 0.3, base: base)
        let seqs = r.calls.map(\.seq)
        print("a keyframe 5 ms after a repaint while repaints go on: \(r.forced.count) forced (picture \(r.forced.map { "\($0.seq - base)" }.joined(separator: ", "))), \(seqs.count - Set(seqs).count) re-encodes")
        expect(r.forced.count == 1 && (r.forced.first?.seq ?? 0) > base + 11, "while repaints go on: forced \(r.forced.map { $0.seq - base }), not one later repaint")
        expect(Set(seqs).count == seqs.count, "while repaints go on: a picture went in twice (a re-encode)")
    }
}

// E7: a stream whose session settles in the slow state gets a new session in place
// (EncoderSlowState; `HEVCEncoder.replacesSlowSessions`, or SILL_TEST_ENCODER_RECYCLE): made while
// the old one goes on, taken at the next hand-over with a forced keyframe, the old one invalidated
// holding nothing; the watchdog, onHung and the counters see nothing of it, and one line says how
// it went. A new session that hangs is a hang like any other. A waiting new session is dropped
// when the stream's session dies, when the encoder goes, or when it is made after the encoder went.
// The old session's last frame reaches onEncoded before the new session's keyframe, however long
// its callback thread is held. Probes and the software encoder keep their session. With the
// switch off, every stream does.
do {
    struct Run {
        var printed = ""
        var first = 0, last = 0
        var hungAt: Double?
        var dead = false
        var outs: [CFTimeInterval] = []
        var t0: CFTimeInterval = 0
        var counts: [String: Int] = [:]
        var alive: [Int] = []
    }
    /// A stream at 60 fps on one engine: the first session's first `fastCalls` frames take 9 ms and
    /// the rest `slow`; each later session's frames go by `newPlan(call)`. Feeding stops after
    /// `seconds`, or when `during` says so; the encoder is let go `settle` seconds later.
    func run(seconds: Double, fastCalls: Int = 20, slow: Double = 0.030,
             newPlan: @escaping (Int) -> Behavior = { _ in .returnAfter(0.009) },
             software: Bool = false, quiet: Bool = false, createDelay: Double = 0, settle: Double = 0.2, after: Double = 0.4,
             base: Int, during: ((HEVCEncoder, Double) -> Bool)? = nil) -> Run {
        var r = Run()
        _ = Stats.shared.take()
        let firstBox = Shared(0)
        FakeVT.reset(plan: { session, call, _, _ in
            if session == firstBox.value { return call <= fastCalls ? .returnAfter(0.009) : .returnAfter(slow) }
            return newPlan(call)
        }, serial: true)
        FakeVT.lock.run { FakeVT.createDelay = createDelay }
        let hungAt = Shared<Double?>(nil)
        let outs = Outputs()
        r.printed = capturingStdout {
            var enc: HEVCEncoder? = makeEncoder(software: software, quiet: quiet)
            firstBox.value = FakeVT.lastSession
            let t0 = CACurrentMediaTime()
            r.t0 = t0
            enc!.onHung = { hungAt.value = CACurrentMediaTime() - t0 }
            enc!.onEncoded = { _, key, _ in outs.add(key: key) }
            let capture = DispatchQueue(label: "capture.e7", qos: .userInteractive)
            for i in 0..<Int(seconds * 60) {
                sleepUntil(t0 + Double(i) / 60)
                if let during, !during(enc!, CACurrentMediaTime() - t0) { break }
                let e = enc!
                autoreleasepool { capture.sync { e.encode(makeFrame(seq: base + i), pts: CMTime(value: CMTimeValue(i), timescale: 60)) } }
            }
            Thread.sleep(forTimeInterval: settle)
            r.dead = enc!.isDead
            enc = nil
            Thread.sleep(forTimeInterval: after)
        }
        r.first = firstBox.value
        r.last = FakeVT.lastSession
        r.hungAt = hungAt.value
        r.outs = outs.all
        r.counts = Stats.shared.take()
        r.alive = Tracker.alive.filter { $0 >= base && $0 < base + 100_000 }
        return r
    }
    func lines(_ printed: String, _ marker: String) -> [String] { printed.split(separator: "\n").map(String.init).filter { $0.contains(marker) } }
    let verdict = "Encoder (hardware HEVC 16×16): frames took"

    // (a) Slow after 20 frames; a new session at 9 ms.
    let a = run(seconds: 3.5, base: 600_000)
    let newCalls = FakeVT.callsOf(a.first + 1)
    let oldOuts = FakeVT.outputsOf(a.first)
    let late = Double(a.outs.filter { $0 >= a.t0 + 2.5 && $0 < a.t0 + 3.5 }.count)
    let allCalls = FakeVT.lock.run { FakeVT.calls }.filter { $0.session >= a.first }.sorted { $0.at < $1.at }
    let pts = allCalls.map(\.pts)
    let said = lines(a.printed, verdict)
    if replacing {
        let swapAt = newCalls.first.map { $0.at - a.t0 }
        print("slow after 20 frames, a new session at 9 ms: \(a.last - a.first + 1) sessions, the new one's first frame at " +
              "\(swapAt.map { String(format: "%.2f s", $0) } ?? "never") (forced: \(newCalls.first?.forced ?? false)), old one invalidated holding " +
              "\(FakeVT.invalidated[a.first].map { "\($0.held)" } ?? "?"), \(Int(late)) fps in the last second; said: \(said.first ?? "nothing")")
        expect(a.last == a.first + 1, "slow session: \(a.last - a.first + 1) sessions, not 2")
        expect(newCalls.first?.forced == true, "the new session's first frame was not forced")
        expect(FakeVT.invalidated[a.first]?.held == 0, "the old session was invalidated holding \(FakeVT.invalidated[a.first].map { "\($0.held)" } ?? "never invalidated")")
        if let n = newCalls.first, let o = oldOuts.last { expect(o.at <= n.at, "the old session's last output came after the new one's first frame went in") }
        if let n = newCalls.first, let inv = FakeVT.invalidated[a.first] { expect(inv.at >= n.at - 0.05, "the old session invalidated before the swap") }
        expect(swapAt.map { $0 > 1.9 && $0 < 2.4 } == true, "the swap at \(swapAt ?? -1) s, not about 2 s in")
        expect(late >= 50, "\(late) fps in the last second after the swap, not about 60")
        expect(said.count == 1 && !said[0].contains("no faster"), "the line: \(said)")
    } else {
        print("slow after 20 frames, switch off: \(a.last - a.first + 1) session, \(Int(late)) fps in the last second, said: \(said.first ?? "nothing")")
        expect(a.last == a.first, "switch off: \(a.last - a.first + 1) sessions")
        expect(said.isEmpty, "switch off: \(said)")
        expect(late <= 36, "switch off: \(late) fps in the last second")
    }
    expect(zip(pts, pts.dropFirst()).allSatisfy { CMTimeCompare($0, $1) < 0 }, "timestamps went backwards across the sessions")
    expect(a.hungAt == nil && !a.dead && a.counts["enc.hung"] == nil, "a new session counted as a hang: onHung \(a.hungAt ?? -1), dead \(a.dead), enc.hung \(a.counts["enc.hung"] ?? 0)")
    expect(lines(a.printed, "returned nothing").isEmpty && lines(a.printed, "stalled frame").isEmpty, "a hang or stalled line: \(a.printed.debugDescription)")
    expect(a.alive.isEmpty, "frames kept after the encoder went: \(a.alive.prefix(5))")

    // (b) The new session no faster.
    let b = run(seconds: 4, newPlan: { _ in .returnAfter(0.030) }, base: 610_000)
    let saidB = lines(b.printed, verdict)
    if replacing {
        print("a new session no faster: \(b.last - b.first + 1) sessions; said: \(saidB.first ?? "nothing")")
        expect(b.last == b.first + 1 && saidB.count == 1 && saidB[0].contains("no faster"), "no faster: \(b.last - b.first + 1) sessions, said \(saidB)")
    } else {
        expect(b.last == b.first && saidB.isEmpty, "switch off, no faster: \(b.last - b.first + 1) sessions, said \(saidB)")
    }
    expect(b.hungAt == nil, "no faster: onHung")

    // (c) The new session hangs on its first frame: the watchdog gives up on it like on any session,
    // and the old one, invalidated holding nothing, is not reported stalled.
    let c = run(seconds: 4.5, newPlan: { call in call == 1 ? .stuck : .returnAfter(0.009) }, base: 620_000)
    if replacing {
        let swapAt = FakeVT.callsOf(c.first + 1).first.map { $0.at - c.t0 }
        print("a new session stuck on its first frame: hung at \(c.hungAt.map { String(format: "%.2f s", $0) } ?? "never") (swap at \(swapAt.map { String(format: "%.2f s", $0) } ?? "never")), " +
              "old one invalidated holding \(FakeVT.invalidated[c.first].map { "\($0.held)" } ?? "?")")
        expect(c.hungAt != nil && swapAt != nil && abs((c.hungAt ?? 0) - (swapAt ?? 0) - 1.75) < 0.3, "stuck new session: hung at \(c.hungAt ?? -1), swap at \(swapAt ?? -1)")
        expect(FakeVT.invalidated[c.first]?.held == 0 && lines(c.printed, "stalled frame").isEmpty, "stuck new session: the old one held \(FakeVT.invalidated[c.first].map { "\($0.held)" } ?? "?") or was reported stalled")
        expect(lines(c.printed, "returned nothing").count == 1 && c.counts["enc.hung"] == 1 && lines(c.printed, verdict).isEmpty,
               "stuck new session: \(lines(c.printed, "returned nothing").count) hang lines, enc.hung \(c.counts["enc.hung"] ?? 0)")
    } else {
        expect(c.hungAt == nil && c.last == c.first, "switch off: a new session or a hang")
    }

    // (d) A probe and the software encoder keep their session.
    for (name, software, quiet) in [("probe", false, true), ("software", true, false)] {
        let d = run(seconds: 3, software: software, quiet: quiet, base: software ? 630_000 : 640_000)
        expect(d.last == d.first && lines(d.printed, "frames took").isEmpty, "\(name): \(d.last - d.first + 1) sessions")
    }

    if replacing {
        // (e) The session given up on (`abandon`) while its successor is made: the successor, made
        // after, is invalidated and never used.
        var abandoned = false
        let e = run(seconds: 3, createDelay: 0.3, base: 650_000, during: { enc, t in
            if t >= 2.15, !abandoned { abandoned = true; enc.abandon() }
            return true
        })
        let eNew = e.first + 1
        let eDropped = e.last == eNew && FakeVT.callsOf(eNew).isEmpty && FakeVT.invalidated[eNew] != nil
        expect(eDropped,
               "abandoned while the new session was made: sessions \(e.last - e.first + 1), its calls \(FakeVT.callsOf(eNew).count), invalidated \(FakeVT.invalidated[eNew] != nil)")
        // (f) No frame comes after the new session is made: it waits, and goes with the encoder.
        let f = run(seconds: 2.1, createDelay: 0.25, settle: 0.5, base: 660_000)
        let fNew = f.first + 1
        let fDropped = f.last == fNew && FakeVT.callsOf(fNew).isEmpty && FakeVT.invalidated[fNew] != nil
        expect(fDropped,
               "a new session never used: sessions \(f.last - f.first + 1), its calls \(FakeVT.callsOf(fNew).count), invalidated \(FakeVT.invalidated[fNew] != nil)")
        // (g) The encoder goes before its new session is made: made, then invalidated.
        let g = run(seconds: 2.1, createDelay: 0.6, settle: 0.2, after: 0.8, base: 670_000)
        let gNew = g.first + 1
        let gDropped = g.last == gNew && FakeVT.callsOf(gNew).isEmpty && FakeVT.invalidated[gNew] != nil
        expect(gDropped,
               "a new session made after the encoder went: sessions \(g.last - g.first + 1), its calls \(FakeVT.callsOf(gNew).count), invalidated \(FakeVT.invalidated[gNew] != nil)")
        print("a new session never used: dropped when the session is given up on, when the encoder goes, and when made after it went: " +
              "\([eDropped, fDropped, gDropped].map { $0 ? "yes" : "no" }.joined(separator: ", "))")

        // (h) The old session's last frame reaches onEncoded before the new session's first. That
        // frame's output handler lets the next frame in (`frameReturned`, which queues it for the new
        // session) before it hands its own output on, and each session calls back on a queue of its
        // own. Here every handler of the old session from when the new one exists is held 20 or 40 ms
        // right after `frameReturned` releases the lock, as a descheduled callback thread would be:
        // `submit` completes the old session before the new one's first frame goes in, and without
        // that the new keyframe reached onEncoded first at both holds.
        final class Delivered {
            private let lock = UnfairLock()
            private var items: [(session: Int, call: Int)] = []
            func add(_ x: (session: Int, call: Int)) { lock.run { items.append(x) } }
            var all: [(session: Int, call: Int)] { lock.run { items } }
        }
        for hold in [0.020, 0.040] {
            let firstBox = Shared(0)
            FakeVT.reset(plan: { session, call, _, _ in
                if session == firstBox.value { return call <= 20 ? .returnAfter(0.009) : .returnAfter(0.030) }
                return .returnAfter(0.009)
            }, serial: true)
            let held = Shared(0)
            let delivered = Delivered()
            let base = 680_000 + Int(hold * 1000) * 1000
            var first = 0
            let printed = capturingStdout {
                var enc: HEVCEncoder? = makeEncoder()
                first = FakeVT.lastSession
                firstBox.value = first
                let old = first
                FakeVT.lock.run {
                    FakeVT.beforeHandler = { session in
                        if session == old, FakeVT.lastSession > old { Inject.arm(sleepOn: 1, delay: hold) }
                    }
                    FakeVT.afterHandler = { _ in if Inject.disarm() >= 1 { held.value += 1 } }
                }
                enc!.onEncoded = { data, _, _ in if let o = FakeVT.origin(data) { delivered.add(o) } }
                let capture = DispatchQueue(label: "capture.e7h", qos: .userInteractive)
                let t0 = CACurrentMediaTime()
                for i in 0..<Int(3.2 * 60) {
                    sleepUntil(t0 + Double(i) / 60)
                    let e = enc!
                    autoreleasepool { capture.sync { e.encode(makeFrame(seq: base + i), pts: CMTime(value: CMTimeValue(i), timescale: 60)) } }
                }
                Thread.sleep(forTimeInterval: 0.3)
                enc = nil
                Thread.sleep(forTimeInterval: 0.3)
            }
            FakeVT.lock.run { FakeVT.beforeHandler = nil; FakeVT.afterHandler = nil }
            let d = delivered.all
            let k = d.firstIndex { $0.session == first + 1 }
            let lateOld = k.map { d[($0 + 1)...].filter { $0.session == first } } ?? []
            let around = k.map { d[max(0, $0 - 2)..<min(d.count, $0 + 3)].map { "s\($0.session - first + 1).\($0.call)" }.joined(separator: " ") } ?? "no swap"
            print("the old session's handlers held \(Int(hold * 1000)) ms once the new session exists: \(held.value) held; onEncoded around the swap: " +
                  "\(around); old frames after the new keyframe: \(lateOld.isEmpty ? "none" : lateOld.map { "\($0.call)" }.joined(separator: ", "))")
            expect(FakeVT.lastSession == first + 1 && k != nil, "held \(Int(hold * 1000)) ms: \(FakeVT.lastSession - first + 1) sessions, no output of a new one")
            expect(held.value >= 1, "held \(Int(hold * 1000)) ms: no old handler was held once the new session existed")
            expect(lateOld.isEmpty, "held \(Int(hold * 1000)) ms: the old session's frame(s) \(lateOld.map(\.call)) reached onEncoded after the new session's keyframe")
            expect(k.map { d[$0].call == 1 } == true, "held \(Int(hold * 1000)) ms: the new session's first output delivered is not its first frame")
            for s in [first, first + 1] {
                let calls = d.filter { $0.session == s }.map(\.call)
                expect(zip(calls, calls.dropFirst()).allSatisfy { $0 < $1 }, "held \(Int(hold * 1000)) ms: session \(s - first + 1)'s outputs delivered out of order")
            }
            expect(lines(printed, "returned nothing").isEmpty, "held \(Int(hold * 1000)) ms: a hang line")
        }
    }
}

print(failures == 0 ? "PASS: \(checks) checks" : "FAIL: \(failures) of \(checks) checks")
exit(failures == 0 ? 0 : 1)
