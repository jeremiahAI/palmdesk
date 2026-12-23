import AVFAudio
import Foundation
import QuartzCore

// The device's microphone on its way to the Mac (docs/microphone-plan.md §3.4, §5.6): MicrophoneSender (a capture
// buffer in, kind 48's messages out) and MicrophoneCapture (a tap's buffers, at 48 kHz or another rate, and the
// test tone), compiled with SillAudio and StreamProtocol as one module (module.txt). On the Mac, with no audio
// device: every buffer is made here. The format; ten packets a capture buffer, the seq and the segment flag; each
// stamp the capture time of its packet's first decoded sample; every click of the tone decoded at its whole
// second ±2 frames; a gap a clean new segment; other buffer sizes; epochs and their wrap; the messages the wire
// takes and the Mac's limits take at their pace; and the capture's conversion of 16 and 24 kHz buffers.
var failures = 0, checks = 0
func check(_ ok: Bool, _ what: @autoclosure () -> String, line: Int = #line) {
    checks += 1
    if !ok { failures += 1; print("FAIL (line \(line)): \(what())") }
}
let rate = 48_000.0
let clickN = Int((0.004 * rate).rounded())
let click: [Float] = (0..<clickN).map { i in
    let x = Double(i)
    return Float(pow(10, -6.0 / 20) * (0.5 - 0.5 * cos(2 * .pi * x / Double(clickN))) * sin(2 * .pi * 2_000 * x / rate))
}
let clickEnergy = click.reduce(0.0) { $0 + Double($1) * Double($1) }

/// Each whole second's click in `samples` (a timeline from wall time `wall0`): its offset in frames from where the
/// second is, searched ±300 frames.
func clicks(_ samples: [Float], wall0: Double, seconds: ClosedRange<Int>) -> [Int: Int] {
    var found: [Int: Int] = [:]
    for s in seconds {
        let want = Int(((Double(s) - wall0) * rate).rounded())
        guard want - 300 >= 0, want + 300 + clickN <= samples.count else { continue }
        var best = -Double.infinity, at = 0
        for lag in -300...300 {
            var acc = 0.0
            for j in 0..<clickN { acc += Double(click[j]) * Double(samples[want + lag + j]) }
            if acc > best { best = acc; at = lag }
        }
        if best > 0.3 * clickEnergy { found[s] = at }
    }
    return found
}

/// The messages a sender makes of `seconds` of the tone in `chunk`-frame buffers from host time `h0`, the wall
/// clock `w0` then; buffers whose index is in `gaps` are lost.
func record(_ sender: MicrophoneSender, seconds: Double, chunk: Int, h0: Double, w0: Double, gaps: Set<Int> = []) -> [StreamMessage] {
    var out: [StreamMessage] = []
    for k in 0..<Int(seconds * rate) / chunk {
        if gaps.contains(k) { continue }
        let host = h0 + Double(k * chunk) / rate
        out += sender.push(MicrophoneCapture.tone(frames: chunk, wallStart: w0 + (host - h0)), hostTime: host, wallOffset: w0 - h0)
    }
    return out
}

/// The messages decoded as the Mac would, each packet placed by its stamp on a timeline from `w0`: (timeline,
/// packets, the first packet of each segment's error against the tone in dB).
func decode(_ messages: [StreamMessage], format f: MicrophoneFormat, w0: Double, seconds: Double) -> (samples: [Float], packets: Int, ok: Bool) {
    guard let dec = try? AudioDecoder(framesPerPacket: f.format.framesPerPacket ?? 480, cookie: f.format.cookie ?? Data(), channels: 1) else { return ([], 0, false) }
    let F = f.format.framesPerPacket ?? 480, P = f.format.primingFrames ?? 0
    var timeline = [Float](repeating: 0, count: Int((seconds + 1) * rate))
    var n = 0, ok = true
    for m in messages {
        guard case .packets(let p)? = MicrophoneMessage.parse(m.payload) else { ok = false; continue }
        for (i, data) in p.packets.enumerated() {
            let segmentStart = p.segmentStart && i == 0
            if segmentStart { dec.reset() }
            guard let (l, _) = dec.decode(data), l.count == F else { ok = false; continue }
            n += 1
            let stamp = m.timestamp + Double(i * F) / rate
            let at = Int(((stamp - w0) * rate).rounded())
            let skip = segmentStart ? P : 0
            for j in skip..<l.count where at + j >= 0 && at + j < timeline.count { timeline[at + j] = l[j] }
        }
    }
    return (timeline, n, ok)
}

// MARK: - The format and the first recording

let h0 = 1_000.0, w0 = 1_800_000_000.0
let sender = MicrophoneSender(lastEpoch: 41)
check(sender.format == nil && sender.push([0.1, 0.2], hostTime: 1, wallOffset: 0).isEmpty, "no recording: nothing made")
guard let f = sender.start(.call) else { print("FAIL: no encoder: \(sender.failure ?? "?")"); exit(1) }
check(sender.epoch == 42 && f.format.epoch == 42, "the next epoch: 42")
check(f.isValid && f.isEpoch && f.format.codec == "aac-eld" && f.format.sampleRate == 48_000 && f.format.channels == 1
      && f.format.framesPerPacket == 480 && f.format.primingFrames == 240 && f.claim == nil && f.pause == nil,
      "an epoch's format: AAC-ELD 48 kHz mono, 480 frames, priming 240: \(f)")
check((56_000...72_000).contains(f.format.bitrate ?? 0), "about 64 kbps (\(f.format.bitrate ?? 0))")
check(sender.format == f && MicrophoneMessage.format(f).serialized().flatMap(MicrophoneMessage.parse) == .format(f), "the format is kept and goes on the wire")
let messages = record(sender, seconds: 6.5, chunk: 4_800, h0: h0, w0: w0)
check(messages.count == 65, "one message a capture buffer: \(messages.count)")
var seqOK = true, flagsOK = true, stampsOK = true, sizesOK = true, kindOK = true
var expectSeq: UInt32 = 0
for (k, m) in messages.enumerated() {
    kindOK = kindOK && m.kind == .microphone && !m.isKeyframe
    guard case .packets(let p)? = MicrophoneMessage.parse(m.payload) else { sizesOK = false; continue }
    seqOK = seqOK && p.seq == expectSeq && p.epoch == 42 && p.packets.count == 10
    expectSeq &+= UInt32(p.packets.count)
    flagsOK = flagsOK && p.segmentStart == (k == 0)
    // Packet n decodes to input frames n·480 − 240 on: its stamp is that frame's capture time on the wall clock.
    let want = w0 + (Double(Int(p.seq) * 480) - 240) / rate
    stampsOK = stampsOK && abs(m.timestamp - want) < 1e-6
    sizesOK = sizesOK && m.payload.count <= MicrophoneMessage.maxPacketsPayload
}
check(kindOK, "kind 48, never a keyframe")
check(seqOK, "ten packets a message, the seq counting packets through epoch 42")
check(flagsOK, "the segment flag on the first message alone")
check(stampsOK, "each stamp the capture time of its first packet's first decoded sample")
check(sizesOK, "every message parses, within 16 KB")
let d = decode(messages, format: f, w0: w0, seconds: 6.5)
check(d.ok && d.packets == 650, "every packet decodes on the Mac's mono decoder: \(d.packets)")
let c = clicks(d.samples, wall0: w0, seconds: 1_800_000_001...1_800_000_006)
check(c.count == 6 && c.values.allSatisfy { abs($0) <= 2 }, "every click at its whole second ±2 frames: \(c.sorted { $0.key < $1.key })")
let bits = messages.reduce(0) { $0 + $1.payload.count } * 8
check(Double(bits) / 6.5 / 1000 < 80, "under 80 kbps with the messages' own bytes (\(Double(bits) / 6.5 / 1000))")

// MARK: - The Mac takes them at their pace

var host = MicrophonePolicy.Host()
_ = host.handle(.switchChanged(true), at: 0); _ = host.handle(.readyChanged(true), at: 0); _ = host.handle(.unlockedChanged(true), at: 0)
_ = host.handle(.appChanged(true), at: 0)
_ = host.handle(.joined(1, key: "k", paired: true, name: "iPad"), at: 0)
_ = host.handle(.format(1, MicrophoneFormat(claim: true)), at: 0)
_ = host.handle(.format(1, f), at: 0.05)
var taken = 0
for (k, m) in messages.enumerated() {
    guard case .packets(let p)? = MicrophoneMessage.parse(m.payload) else { continue }
    if host.takesPackets(1, epoch: p.epoch, packets: p.packets.count, framesPerPacket: 480, at: 0.1 * Double(k + 1)).take { taken += 1 }
}
check(taken == messages.count, "the Mac takes every message at a capture buffer's pace (\(taken) of \(messages.count))")

// MARK: - A lost buffer: a new segment

let gapSender = MicrophoneSender(lastEpoch: 7)
guard let gf = gapSender.start(.call) else { print("FAIL: no encoder"); exit(1) }
let gapped = record(gapSender, seconds: 6.5, chunk: 4_800, h0: h0, w0: w0, gaps: [25])
let flags = gapped.compactMap { m -> Bool? in if case .packets(let p)? = MicrophoneMessage.parse(m.payload) { return p.segmentStart }; return nil }
check(gapped.count == 64 && flags.filter { $0 }.count == 2 && flags[25] == true, "the buffer after a gap starts a segment: \(flags.enumerated().filter { $0.element }.map(\.offset))")
let seqs = gapped.compactMap { m -> UInt32? in if case .packets(let p)? = MicrophoneMessage.parse(m.payload) { return p.seq }; return nil }
check(seqs[24] == 240 && seqs[25] == 250, "the seq goes on through the gap (a segment, not a lost packet): \(seqs[24]), \(seqs[25])")
let gd = decode(gapped, format: gf, w0: w0, seconds: 6.5)
let gc = clicks(gd.samples, wall0: w0, seconds: 1_800_000_001...1_800_000_006)
check(gd.ok && gc.count == 6 && gc.values.allSatisfy { abs($0) <= 2 }, "across the gap every click at its second: \(gc.sorted { $0.key < $1.key })")

// MARK: - Other buffer sizes, and the cap

for chunk in [4_096, 1_024, 19_200] {
    let s = MicrophoneSender(lastEpoch: 0)
    guard let sf = s.start(.call) else { check(false, "an encoder"); continue }
    let ms = record(s, seconds: 6.4, chunk: chunk, h0: h0, w0: w0)
    let counts = ms.compactMap { m -> Int? in if case .packets(let p)? = MicrophoneMessage.parse(m.payload) { return p.packets.count }; return nil }
    let total = counts.reduce(0, +)
    check(counts.allSatisfy { $0 <= MicrophoneSender.maxPacketsPerMessage } && total == (Int(6.4 * rate) / chunk * chunk) / 480,
          "\(chunk)-frame buffers: every packet sent, at most \(MicrophoneSender.maxPacketsPerMessage) a message (\(total) in \(counts.count) messages)")
    let sd = decode(ms, format: sf, w0: w0, seconds: 6.4)
    let sc = clicks(sd.samples, wall0: w0, seconds: 1_800_000_001...1_800_000_005)
    check(sd.ok && sc.count == 5 && sc.values.allSatisfy { abs($0) <= 2 }, "\(chunk)-frame buffers: the clicks at their seconds: \(sc.sorted { $0.key < $1.key })")
}

// MARK: - Epochs: the next, the wrap, and stopping

let wrap = MicrophoneSender(lastEpoch: 65_535)
check(wrap.start(.call)?.format.epoch == 0, "after 65,535: epoch 0")
check(wrap.start(.call)?.format.epoch == 1, "the next recording: 1")
wrap.stop()
check(wrap.format == nil && wrap.push(MicrophoneCapture.tone(frames: 4_800, wallStart: w0), hostTime: h0, wallOffset: w0 - h0).isEmpty, "stopped: no format, nothing made")
check(wrap.push([], hostTime: 1, wallOffset: 0).isEmpty, "an empty buffer: nothing")
_ = wrap.start(.call)
check(wrap.push(MicrophoneCapture.tone(frames: 4_800, wallStart: w0), hostTime: .nan, wallOffset: 0).isEmpty, "a buffer with no time: nothing")

// MARK: - Clean: the same, at 128 kbps

let clean = MicrophoneSender(lastEpoch: 3)
check(MicrophoneMode.call.bitrate == 64_000 && MicrophoneMode.clean.bitrate == 128_000, "64 kbps for a call, 128 for a recording")
let cf = clean.start(.clean)
check((120_000...136_000).contains(cf?.format.bitrate ?? 0) && cf?.isValid == true, "Clean's format says about 128 kbps (\(cf?.format.bitrate ?? 0))")
let cm = record(clean, seconds: 4.5, chunk: 4_800, h0: h0, w0: w0)
let cbits = Double(cm.reduce(0) { $0 + $1.payload.count } * 8) / 4.5 / 1000
check(cbits < 150, "under 150 kbps with the messages' own bytes (\(cbits))")
if let cf {
    let cd = decode(cm, format: cf, w0: w0, seconds: 4.5)
    let cc = clicks(cd.samples, wall0: w0, seconds: 1_800_000_001...1_800_000_004)
    check(cd.ok && cc.count == 4 && cc.values.allSatisfy { abs($0) <= 2 }, "Clean's clicks at their seconds: \(cc.sorted { $0.key < $1.key })")
}

// MARK: - The capture: a tap's buffers at 48, 24 and 16 kHz

final class Collected: @unchecked Sendable {
    let lock = NSLock()
    var items: [(StreamMessage, MicrophoneCapture.Kind)] = []
    func add(_ m: StreamMessage, _ k: MicrophoneCapture.Kind) { lock.withLock { items.append((m, k)) } }
}
check(MicrophoneCapture.source == .microphone, "on the Mac (no simulator, no tone asked): the microphone's source")
/// A tap's 100 ms buffers, one after the other on the host clock, each sample `value(its number)`.
final class Microphone {
    let capture: MicrophoneCapture, got = Collected(), format: AVAudioFormat, per: Int
    var value: (Int) -> Float = { Float(0.1 * sin(2 * .pi * 440 * Double($0) / 48_000)) }
    var seconds = 5_000.0, sample = 0
    init(_ rate: Double = 48_000, wall: @escaping () -> Double = { Date().timeIntervalSince1970 }) {
        capture = MicrophoneCapture(wallClock: wall)
        format = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: rate, channels: 1, interleaved: false)!
        per = Int(rate * 0.1)
    }
    func start(_ to: Collected? = nil) { capture.start(onMessage: { [got] m, k in (to ?? got).add(m, k) }, onFailed: {}) }
    func hear(_ buffers: Int = 1) {
        for _ in 0..<buffers {
            let b = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(per))!
            b.frameLength = AVAudioFrameCount(per)
            for i in 0..<per { b.floatChannelData![0][i] = value(sample + i) }
            capture.tap(b, AVAudioTime(hostTime: AVAudioTime.hostTime(forSeconds: seconds)))
            sample += per
            seconds += 0.1
        }
        capture.queue.sync {}
    }
    func sending(_ on: Bool, _ mode: MicrophoneMode = .call) { capture.setSending(on, mode: mode); capture.queue.sync {} }
    var items: [(StreamMessage, MicrophoneCapture.Kind)] { got.lock.withLock { got.items } }
    var formats: [MicrophoneFormat] { items.compactMap { if case .format(let f)? = MicrophoneMessage.parse($0.0.payload) { return f }; return nil } }
    func packets(_ kinds: Set<MicrophoneCapture.Kind> = [.kept, .packets]) -> [(p: AudioPackets, at: Double)] {
        items.compactMap { m, k in
            guard kinds.contains(k), case .packets(let p)? = MicrophoneMessage.parse(m.payload) else { return nil }
            return (p, m.timestamp)
        }
    }
}

// MARK: Nothing leaves until the Mac listens; then the last 0.6 s first

let first = Microphone()
first.hear(3)
check(first.items.isEmpty, "not recording: nothing")
first.start()
first.hear(30)
check(first.items.isEmpty, "recording, and nothing on the Mac listens: nothing is sent")
let startsAt = first.seconds
first.sending(true, .clean)
check(first.formats.count == 1 && first.items.first?.1 == .format && (first.formats.first?.format.bitrate ?? 0) > 120_000, "the format first, Clean's")
check(first.items.dropFirst().allSatisfy { $0.1 == .kept } && first.packets([.kept]).reduce(0) { $0 + $1.p.packets.count } == 60,
      "then the last 0.6 s, marked as kept (\(first.packets([.kept]).map(\.p.packets.count)))")
first.hear(5)
let sent = first.packets()
check(first.packets([.packets]).count == 5 && first.formats.count == 1, "then each buffer as it comes, one format in all")
check(sent.map(\.p.seq) == [0, 40, 60, 70, 80, 90, 100], "unbroken from what was kept on: \(sent.map(\.p.seq))")
check(sent.map(\.p.segmentStart) == [true] + Array(repeating: false, count: 6), "one segment through both")
let base = sent[0].at
check(sent.allSatisfy { abs($0.at - base - Double($0.p.seq) * 0.01) < 1e-4 }, "the stamps run through both")
let offsetNow = Date().timeIntervalSince1970 - CACurrentMediaTime()
check(abs(base - (startsAt - 0.6 - 240 / rate + offsetNow)) < 0.05, "the first stamp is when it was heard, 0.6 s before")

// MARK: Stopping, starting, another mode

let again = Microphone()
again.start()
again.sending(true)
again.hear(3)
again.sending(false)
let sentBefore = again.items.count
again.hear(4)
check(again.items.count == sentBefore, "nothing listens again: nothing is sent")
again.sending(true)
again.hear()
check(again.formats.count == 2 && again.formats[1].format.epoch == ((again.formats[0].format.epoch ?? 0) + 1) & 0xFFFF, "an app listens again: a new epoch")
let second = again.packets().filter { $0.p.epoch == again.formats[1].format.epoch }
check(second.first?.p.seq == 0 && second.first?.p.segmentStart == true && second.reduce(0) { $0 + $1.p.packets.count } == 50,
      "with what was heard meanwhile and no more (\(second.map(\.p.packets.count)))")
again.sending(true)
again.hear()
check(again.formats.count == 2, "asked for what it does already: the same epoch")
again.sending(true, .clean)
again.hear()
check(again.formats.count == 3 && (again.formats[2].format.bitrate ?? 0) > 120_000, "another mode: a new epoch at its bitrate")
again.capture.stop()
again.hear(20)
let atStop = again.items.count
again.sending(true)
again.hear(3)
check(again.items.count == atStop, "off: nothing until it records again")
again.start()
again.hear()
check(again.items.count == atStop, "a new recording waits for the Mac too")
again.sending(true)
check(again.packets([.kept]).suffix(1).reduce(0) { $0 + $1.p.packets.count } == 10, "and has nothing heard while off")

// Off and on in one breath, the way another mode starts: what the first recording still had goes where it went.
let swapped = Microphone(), later = Collected()
swapped.start()
swapped.sending(true)
swapped.capture.queue.suspend()
swapped.capture.setSending(false, mode: .call)
swapped.capture.setSending(true, mode: .clean)
swapped.capture.stop()
swapped.start(later)
swapped.capture.queue.resume()
swapped.capture.queue.sync {}
check(swapped.formats.count == 2 && later.lock.withLock { later.items.isEmpty }, "the last recording's messages never reach the next one's connection")

// The Mac's sound stops with each connection; the engine that records must not stay stopped with it.
do {
    let s = (try? String(contentsOfFile: "Sources/SillClientCore/AudioOutput.swift", encoding: .utf8)) ?? ""
    let body = s.range(of: "public func sessionStarted(away: Bool) {").map { String(s[$0.upperBound...].prefix(1_100)) } ?? ""
    check(body.contains("if micTap != nil { startEngine() }"), "a reconnect while Mic is held records again")
}

// MARK: The device's clock set right in the middle of a recording

nonisolated(unsafe) var wallNow = 1_800_000_000.0
let stepped = Microphone(wall: { wallNow })
stepped.start()
stepped.sending(true)
stepped.hear(5)
wallNow += 0.4
stepped.hear(5)
let steps = stepped.packets()
check(steps.count == 10 && steps.allSatisfy { abs($0.at - steps[0].at - Double($0.p.seq) * 0.01) < 1e-4 }, "the stamps don't jump with it")

for inRate in [48_000.0, 24_000.0, 16_000.0] {
    let mic = Microphone(inRate)
    mic.value = { Float(0.1 * sin(2 * .pi * 440 * Double($0) / inRate)) }
    mic.start()
    mic.sending(true)
    mic.hear(30)
    let items = mic.items
    check(items.first?.1 == .format && mic.formats.first?.isEpoch == true, "\(Int(inRate)) Hz: the epoch's format first")
    check(items.dropFirst().allSatisfy { $0.1 == .packets }, "\(Int(inRate)) Hz: then packets only")
    // 3 s of sound: 300 packets of 10 ms, less what a resampler holds back (a few ms) and the priming's tail.
    let packets = mic.packets().reduce(0) { $0 + $1.p.packets.count }
    check((290...300).contains(packets), "\(Int(inRate)) Hz: about 3 s of packets at 48 kHz (\(packets))")
    mic.capture.stop()
    mic.capture.queue.sync {}
    mic.hear()
    check(mic.items.count == items.count, "\(Int(inRate)) Hz: a buffer after the stop sends nothing")
}

// MARK: - The test tone

let tone = MicrophoneCapture.tone(frames: 48_000, wallStart: 1_800_000_000.5)
let tc = clicks(tone, wall0: 1_800_000_000.5, seconds: 1_800_000_001...1_800_000_001)
check(tc[1_800_000_001] == 0, "the tone's click on the whole second exactly: \(tc)")
let quiet = tone[0..<20_000].map { abs($0) }.max() ?? 1
check(quiet < 0.04 && quiet > 0.025, "between clicks, 440 Hz at −30 dBFS (peak \(quiet))")

print(failures == 0 ? "mic-send: all \(checks) checks passed" : "mic-send: \(failures) of \(checks) checks FAILED")
exit(failures == 0 ? 0 : 1)
