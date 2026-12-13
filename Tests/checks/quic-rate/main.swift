import Foundation

var checks = 0
var failures = 0
func check(_ ok: Bool, _ message: String) {
    checks += 1
    if !ok { failures += 1; print("FAIL: \(message)") }
}
func near(_ a: Double, _ b: Double, _ tolerance: Double = 0.001) -> Bool { abs(a - b) <= tolerance }
func wire(_ us: Int64) -> UInt32 { UInt32(truncatingIfNeeded: us) }
func feedback(_ seq: UInt16, frame: UInt32, first: UInt32, last: UInt32, packets: UInt16 = 10,
              epoch: UInt16 = 1, loss: UInt16 = 0) -> QUICFeedback {
    QUICFeedback(seq: seq, epoch: epoch, highest: frame, completed: frame, bitmap: .max, nack: .max,
                 lossPermille: loss, entries: [.init(frame: frame, first: first, last: last, received: packets, expected: packets)])
}
func feed(_ rate: inout QUICRate, i: Int, now: Double, sent: Int64, arrival: Int64,
          packets: UInt16 = 10, loss: UInt16 = 0, epoch: UInt16 = 1) {
    rate.remember(epoch: epoch, frame: UInt32(i), first: wire(sent - 1000), last: wire(sent), packets: Int(packets), now: now)
    rate.report(feedback(UInt16(truncatingIfNeeded: i), frame: UInt32(i), first: wire(arrival - 1000), last: wire(arrival),
                         packets: packets, epoch: epoch, loss: loss), now: now, rtt: 0.04)
}
let hex = "02010001000300000029000000280000000fffffffff000c0100000029000f4240000f53d400070008"
let bytes = stride(from: 0, to: hex.count, by: 2).map { i -> UInt8 in
    let start = hex.index(hex.startIndex, offsetBy: i)
    return UInt8(hex[start..<hex.index(start, offsetBy: 2)], radix: 16)!
}
let vector = Data(bytes)
check(vector.count == 41, "41-byte exact vector")
let parsed = QUICFeedback.parse(vector)!
check(parsed == QUICFeedback(seq: 1, epoch: 3, highest: 41, completed: 40, bitmap: 15, nack: .max,
    lossPermille: 12, entries: [.init(frame: 41, first: 1_000_000, last: 1_004_500, received: 7, expected: 8)]), "every field of exact vector")
check(QUICFeedback.parse((Data([99]) + vector).dropFirst()) == parsed, "sliced data")
for n in 0..<vector.count { check(QUICFeedback.parse(vector.prefix(n)) == nil, "reject truncation \(n)") }
check(QUICFeedback.parse(vector + Data([0])) == nil, "reject trailing bytes")
for (offset, value) in [(0, 5), (1, 2), (24, 68), (22, 255)] {
    var bad = vector; bad[offset] = UInt8(value)
    check(QUICFeedback.parse(bad) == nil, "reject malformed field \(offset)")
}
for (offset, value) in [(1, 3), (1, 0)] {
    var bad = vector; bad[offset] = UInt8(value)
    check(QUICFeedback.parse(bad) == nil, "reject version \(value)")
}
check(parsed.version == 1 && parsed.decoded == 0 && !parsed.decodedFrame(41), "version 1 carries no decoded set")
// Version 2 (step3-contract.md §3), the contract's exact vector.
func bytesOf(_ hex: String) -> Data {
    let h = hex.replacingOccurrences(of: " ", with: "")
    return Data(stride(from: 0, to: h.count, by: 2).map { i in
        UInt8(h[h.index(h.startIndex, offsetBy: i)..<h.index(h.startIndex, offsetBy: i + 2)], radix: 16)! })
}
let v2 = bytesOf("02 02 0002 0003 0000002d 0000002d 00000003 0000002b 0000 00 0000002a 00000007")
check(v2.count == 33, "33-byte version 2 vector")
let p2 = QUICFeedback.parse(v2)
check(p2 == QUICFeedback(seq: 2, epoch: 3, highest: 45, completed: 45, bitmap: 3, nack: 43, lossPermille: 0, entries: [],
                         version: 2, decoded: 42, decodedBitmap: 7), "every field of the version 2 vector")
check(QUICFeedback.parse((Data([7, 7]) + v2).dropFirst(2)) == p2, "version 2 from sliced data")
for n in 0..<v2.count { check(QUICFeedback.parse(v2.prefix(n)) == nil, "reject version 2 truncation \(n)") }
check(QUICFeedback.parse(v2 + Data([0])) == nil, "reject version 2 trailing bytes")
check(QUICFeedback.parse(v2.prefix(25)) == nil, "version 2 without its trailer")
check(p2.map { [40, 41, 42, 43, 0, 10].map($0.decodedFrame) } == [true, true, true, false, false, false], "decoded set: 42, 41, 40")
var wide = v2; wide.replaceSubrange(25..<33, with: bytesOf("00000040 80000001"))
let pw = QUICFeedback.parse(wide)!
check(pw.decodedFrame(64) && pw.decodedFrame(33) && !pw.decodedFrame(32) && !pw.decodedFrame(34) && !pw.decodedFrame(65), "decoded bitmap's 32 bits")
var v2Entries = v2.prefix(25); v2Entries[24] = 66; v2Entries.append(Data(repeating: 0, count: 66 * 16 + 8))
check(QUICFeedback.parse(v2Entries)?.entries.count == 66, "version 2: 66 entries fit 1089 bytes")
v2Entries = v2.prefix(25); v2Entries[24] = 67; v2Entries.append(Data(repeating: 0, count: 67 * 16 + 8))
check(QUICFeedback.parse(v2Entries) == nil, "version 2: 67 entries exceed 1100 bytes")
var maxReport = vector.prefix(25); maxReport[24] = 67
maxReport.append(Data(repeating: 0, count: 67 * 16))
check(QUICFeedback.parse(maxReport)?.entries.count == 67, "67 entries fits 1097 bytes")

// Silence earns no headroom. Then full-rate stable groups grow 8% per second to the ceiling.
var stable = QUICRate(ceiling: 2_000_000)
stable.remember(epoch: 1, frame: 1, first: 0, last: 1000, packets: 10, now: 0)
stable.tick(now: 0.999)
check(stable.target == 2_000_000, "no early silence decrease")
stable.tick(now: 1)
check(stable.target == 1_000_000, "one second silence halves")
for i in 2...202 {
    let now = 1 + Double(i - 2) * 0.05
    feed(&stable, i: i, now: now, sent: Int64(now * 1_000_000), arrival: Int64(now * 1_000_000) + 5_000_000)
    if i == 22 { check(near(stable.target, 1_080_000, 1), "stable delay increases 8% in one second") }
    check(stable.signal == .normal && near(stable.trend, 0), "stable independent clocks")
}
check(stable.target == 2_000_000, "increase stops at ceiling")
check(stable.sent.count <= 41, "history prunes to two seconds")
let remembered = stable.sent.values.first!
check(remembered.bytes == 11000 && remembered.first != remembered.last, "first/last wire stamps and packet bytes retained")
var calm = QUICRate(ceiling: 8_000_000)
calm.remember(epoch: 1, frame: 1, first: 0, last: 1, packets: 1, now: 0)
calm.tick(now: 1)
for i in 2...102 {
    let t = 1 + Double(i - 2) * 0.05
    feed(&calm, i: i, now: t, sent: Int64(t * 1_000_000), arrival: Int64(t * 1_000_000), packets: 1)
}
check(calm.target == 4_000_000, "received below half target cannot earn headroom")
// Rate-limited is not app-limited: received under half the target while the encoder drops frames
// to fit it (admission, byte budget, VideoToolbox's cap) says nothing about the path.
func lowReceived(dropAge: Double?) -> QUICRate {
    var rate = QUICRate(ceiling: 8_000_000)
    rate.remember(epoch: 1, frame: 1, first: 0, last: 1, packets: 1, now: 0)
    rate.tick(now: 1)
    _ = rate.takeCounts()
    for i in 2...42 {
        let t = 1 + Double(i - 2) * 0.05
        if let dropAge { rate.rateLimitedDrop(at: t - dropAge) }
        feed(&rate, i: i, now: t, sent: Int64(t * 1_000_000), arrival: Int64(t * 1_000_000), packets: 1)
    }
    return rate
}
let limited = lowReceived(dropAge: 0.1)
check(limited.received < 0.5 * 4_000_000 && limited.target > 4_000_000 && limited.counts.incRateLimited > 0
      && limited.counts.noIncRecv == 0, "recent rate drops: a low received rate still increases (\(limited.target), \(limited.counts))")
check(limited.target <= limited.ceiling, "rate-limited increases stay under the ceiling")
let appLimited = lowReceived(dropAge: nil)
check(appLimited.target == 4_000_000 && appLimited.counts.noIncRecv > 0 && appLimited.counts.incRateLimited == 0,
      "no rate drops: a low received rate cannot increase (\(appLimited.counts))")
let oldDrops = lowReceived(dropAge: 0.6)
check(oldDrops.target == 4_000_000 && oldDrops.counts.noIncRecv > 0 && oldDrops.counts.incRateLimited == 0,
      "rate drops older than 0.5 s: no increase (\(oldDrops.counts))")
var bounded = lowReceived(dropAge: 0.1)
for i in 43...400 {
    let t = 1 + Double(i - 2) * 0.05
    bounded.rateLimitedDrop(at: t)
    feed(&bounded, i: i, now: t, sent: Int64(t * 1_000_000), arrival: Int64(t * 1_000_000), packets: 1)
}
check(bounded.target == bounded.ceiling, "rate-limited growth stops at the ceiling (\(bounded.target))")

var growing = QUICRate(ceiling: 8_000_000)
var decrease: (time: Double, target: Double)?
for i in 1...80 {
    let t = Double(i) * 0.025
    feed(&growing, i: i, now: t, sent: Int64(i) * 16_000, arrival: 8_000_000 + Int64(i) * 24_000, packets: 5)
    if decrease == nil, growing.signal == .overuse {
        check(near(growing.target, 0.85 * growing.received), "overuse sets 0.85 times received")
        decrease = (t, growing.target)
    } else if let decrease, t - decrease.time < 0.299 {
        check(growing.target == decrease.target, "300 ms hold after overuse")
    }
}
check(decrease != nil, "growing delay detects overuse")
check((6...600).contains(growing.threshold), "adaptive threshold bounds")
check(growing.lastOveruse != nil, "overuse remembered")

// Dropped report samples are simply absent; wrap both device and host microsecond clocks.
var gaps = QUICRate(ceiling: 2_000_000)
for i in 1...80 where i % 4 != 0 {
    let t = Double(i) * 0.05
    feed(&gaps, i: i, now: t, sent: Int64(UInt32.max) - 500_000 + Int64(i) * 50_000,
         arrival: Int64(UInt32.max) - 100_000 + Int64(i) * 50_000)
}
check(gaps.signal == .normal && near(gaps.trend, 0), "lost-report gaps and clock wraps do not fake overuse")
let oldTarget = gaps.target
check(!gaps.report(feedback(79, frame: 79, first: 1, last: 2), now: 4, rtt: 0.1), "duplicate report ignored")
check(!gaps.report(feedback(78, frame: 78, first: 1, last: 2), now: 4, rtt: 0.1), "reordered report ignored")
check(gaps.target == oldTarget, "old reports cannot change target")
var wrap = QUICRate(ceiling: 2_000_000)
check(wrap.report(feedback(.max, frame: 1, first: 0, last: 1), now: 0, rtt: 0.1), "first sequence accepted")
check(wrap.report(feedback(0, frame: 2, first: 0, last: 1), now: 0.05, rtt: 0.1), "sequence wrap accepted")
check(!wrap.report(feedback(.max, frame: 1, first: 0, last: 1), now: 0.1, rtt: 0.1), "old sequence across wrap rejected")

var silence = QUICRate(ceiling: 8_000_000)
for i in 0...100 {
    let now = Double(i) / 10
    silence.remember(epoch: 1, frame: UInt32(i + 1), first: 0, last: 1, packets: 1, now: now)
    // The send path itself checks silence; a coarse housekeeping timer is not required.
    let expected = max(300_000, 8_000_000 / pow(2, floor(now)))
    check(near(silence.target, expected), "silence halves at most once per second, clamps to floor")
}
silence.tick(now: 20)
check(silence.sent.isEmpty, "expired frames removed even without reports")
var idle = QUICRate(ceiling: 8_000_000)
idle.tick(now: 100)
check(idle.target == 8_000_000, "no silence penalty without video")
feed(&idle, i: 1, now: 100, sent: 1, arrival: 1000, loss: 200)
check(idle.target == 8_000_000 && idle.counts.randomLoss == 1 && idle.counts.cutLoss == 0,
      "loss above 100 permille with a flat trend is random loss: no cut")
// A run of three frames sent and never completed is congestion, at most once a second.
var runs = QUICRate(ceiling: 8_000_000)
for i in 1...5 { runs.remember(epoch: 1, frame: UInt32(i), first: 0, last: 1000, packets: 10, now: 200) }
runs.report(QUICFeedback(seq: 1, epoch: 1, highest: 5, completed: 5, bitmap: 0b10001, nack: .max, lossPermille: 200, entries: []),
            now: 200, rtt: 0.04)
check(runs.target == 7_200_000 && runs.counts.cutLoss == 1, "three frames lost in a row cut proportionally")
runs.report(QUICFeedback(seq: 2, epoch: 1, highest: 5, completed: 5, bitmap: 0b10001, nack: .max, lossPermille: 200, entries: []),
            now: 201.5, rtt: 0.04)
check(runs.target == 7_200_000 && runs.counts.cutLoss == 1, "the same run counts once")
var two = QUICRate(ceiling: 8_000_000)
for i in 1...5 { two.remember(epoch: 1, frame: UInt32(i), first: 0, last: 1000, packets: 10, now: 200) }
two.report(QUICFeedback(seq: 1, epoch: 1, highest: 5, completed: 5, bitmap: 0b11001, nack: .max, lossPermille: 200, entries: []),
           now: 200, rtt: 0.04)
check(two.target == 8_000_000, "two frames lost in a row are random loss")
var withheld = QUICRate(ceiling: 8_000_000)
for i in [1, 5] { withheld.remember(epoch: 1, frame: UInt32(i), first: 0, last: 1000, packets: 10, now: 200) }
withheld.report(QUICFeedback(seq: 1, epoch: 1, highest: 5, completed: 5, bitmap: 0b10001, nack: .max, lossPermille: 0, entries: []),
                now: 200, rtt: 0.04)
check(withheld.target == 8_000_000, "frames the host withheld make no run")
check(QUICRate(ceiling: 1).lossRun(QUICFeedback(seq: 1, epoch: 1, highest: 0, completed: 0, bitmap: 0, nack: .max,
      lossPermille: 0, entries: [])).length == 0, "no run before the first completed frame")

// Profile C: 5 % random packet loss, 20 frames a second of 6 packets and one parity, a report per
// frame, a control-stream rtt of 2.5 s. Random loss never cuts, and the target climbs off the floor.
struct LCG { var x: UInt64 = 42; mutating func next() -> Double { x = x &* 6364136223846793005 &+ 1442695040888963407; return Double(x >> 11) / Double(1 << 53) } }
var lcg = LCG()
var c = QUICRate(ceiling: 2_000_000)
var bitmap: UInt32 = 0, completed: UInt32 = 0, history: [(Double, Int, Int)] = []
var seq: UInt16 = 0, lowest = Double.infinity, cutsC = QUICRate.Counts()
for i in 1...1200 {
    let now = 300 + Double(i) * 0.05
    let sentUs = Int64(now * 1_000_000)
    c.remember(epoch: 1, frame: UInt32(i), first: wire(sentUs - 2000), last: wire(sentUs), packets: 7, now: now)
    var arrivals: [Int64] = []
    for p in 0..<7 where lcg.next() >= 0.05 { arrivals.append(sentUs - 2000 + Int64(p) * 333 + 100_000 + Int64(lcg.next() * 3000)) }
    history.append((now, 7, 7 - arrivals.count)); history.removeAll { now - $0.0 > 1 }
    let lost = history.reduce(0) { $0 + $1.2 }, expected = history.reduce(0) { $0 + $1.1 }
    let whole = arrivals.count >= 6
    bitmap = whole ? (bitmap << UInt32(UInt32(i) - completed)) | 1 : bitmap
    if whole { completed = UInt32(i) }
    seq &+= 1
    let entries = arrivals.isEmpty ? [] : [QUICFeedback.Entry(frame: UInt32(i), first: wire(arrivals.min()!), last: wire(arrivals.max()!),
                                                               received: UInt16(arrivals.count), expected: 7)]
    if lcg.next() < 0.05 { continue } // the report itself lost
    c.report(QUICFeedback(seq: seq, epoch: 1, highest: UInt32(i), completed: completed, bitmap: bitmap, nack: .max,
                          lossPermille: UInt16(lost * 1000 / max(1, expected)), entries: entries), now: now, rtt: 2.5)
    let n = c.takeCounts(); cutsC.cutLoss += n.cutLoss; cutsC.cutSilence += n.cutSilence; cutsC.randomLoss += n.randomLoss
    cutsC.cutOveruse += n.cutOveruse
    if i > 600 { lowest = min(lowest, c.target) }
}
check(cutsC.cutLoss == 0 && cutsC.cutSilence == 0, "profile C: random loss and lost reports cut nothing (\(cutsC))")
check(cutsC.randomLoss > 0, "profile C: reports over 100 permille happened and were read as random")
check(lowest > 900_000, "profile C: the target stays well off the floor (lowest \(Int(lowest)))")
// A frame that lost a packet is no delay group, however its last arrival reads.
var tail = QUICRate(ceiling: 8_000_000)
for i in 1...30 { feed(&tail, i: i, now: 500 + Double(i) * 0.05, sent: Int64(i) * 50_000, arrival: 9_000_000 + Int64(i) * 50_000) }
tail.remember(epoch: 1, frame: 31, first: wire(31 * 50_000 - 1000), last: wire(31 * 50_000), packets: 10, now: 501.55)
tail.report(QUICFeedback(seq: 31, epoch: 1, highest: 31, completed: 30, bitmap: .max, nack: .max, lossPermille: 0,
    entries: [.init(frame: 31, first: wire(9_000_000 + 31 * 50_000), last: wire(9_000_000 + 31 * 50_000 + 400_000), received: 9, expected: 10)]),
    now: 501.55, rtt: 0.04)
check(near(tail.trend, 0) && tail.signal == .normal, "a frame missing a packet does not move the trend")
// Near the last decrease, one packet a round trip with the control stream's rtt clamped to 0.5 s.
var additive = QUICRate(ceiling: 600_000)
for i in 10...20 { additive.remember(epoch: 1, frame: UInt32(i), first: 0, last: 1000, packets: 10, now: 600) }
additive.report(QUICFeedback(seq: 1, epoch: 1, highest: 20, completed: 20, bitmap: .max, nack: .max, lossPermille: 0,
    entries: [.init(frame: 5, first: 0, last: 1000, received: 10, expected: 10)]), now: 600, rtt: 2.5)
check(additive.target == 300_000 && additive.counts.cutSilence == 1, "stale report halves and counts as silence")
for i in 21...41 {
    let now = 600.3 + Double(i - 21) * 0.05, us = Int64(now * 1_000_000)
    additive.remember(epoch: 1, frame: UInt32(i), first: wire(us - 1000), last: wire(us), packets: 10, now: now)
    additive.report(feedback(UInt16(i), frame: UInt32(i), first: wire(us + 99_000), last: wire(us + 100_000)), now: now, rtt: 2.5)
}
check(additive.target > 312_000 && additive.target < 330_000, "additive increase reads a 2.5 s rtt as 0.5 s (\(Int(additive.target)))")
var noisyRising = QUICRate(ceiling: 8_000_000)
for i in 1...40 { // delay rising 6 ms a frame, then a lossy report: congestion
    feed(&noisyRising, i: i, now: 400 + Double(i) * 0.05, sent: Int64(i) * 50_000, arrival: 1_000_000 + Int64(i) * 56_000)
}
let beforeRising = noisyRising.target
feed(&noisyRising, i: 41, now: 402.05, sent: 41 * 50_000, arrival: 1_000_000 + 41 * 56_000, loss: 200)
check(noisyRising.trend > noisyRising.threshold && noisyRising.target <= 0.9 * beforeRising + 1,
      "loss over 100 permille with the trend rising cuts")

var falling = QUICRate(ceiling: 8_000_000)
var heldUnderuse = false
for i in 1...80 {
    let before = falling.target
    feed(&falling, i: i, now: Double(i) * 0.025, sent: Int64(i) * 24_000,
         arrival: 10_000_000 + Int64(i) * 16_000, packets: 5)
    if falling.signal == .underuse {
        heldUnderuse = true
        check(falling.target == before, "underuse holds")
    }
}
check(heldUnderuse, "falling delay detects underuse")
var absent = QUICRate(ceiling: 2_000_000)
absent.report(feedback(1, frame: 999, first: 1, last: 1000), now: 0, rtt: 0.1)
check(absent.received == 0 && absent.trend == 0, "unknown frame samples ignored")
feed(&absent, i: 2, now: 0.05, sent: 50_000, arrival: 100_000)
absent.tick(now: 0.551)
check(absent.received == 0, "received window expires without another report")
feed(&absent, i: 3, now: 3, sent: 3_000_000, arrival: 9_000_000, epoch: 2)
check(absent.trend == 0 && absent.signal == .normal, "new epoch/expired baseline cannot make a delay jump")

var output = QUICRateOutput(bitrate: 8_000_000, fps: 120, width: 1920, height: 1080)
output.update(target: 2_000_000, followsBitrate: false, now: 0)
check(output.bitrate == 8_000_000 && output.fps == 30, "normal hardware immediately uses admission")
output.update(target: 3_000_000, followsBitrate: false, now: 0.1)
output.update(target: 3_000_000, followsBitrate: false, now: 2.1)
check(output.fps == 30, "headroom must also carry the next rung without immediate fallback")
output.update(target: 8_000_000, followsBitrate: false, now: 3)
output.update(target: 8_000_000, followsBitrate: false, now: 4.99)
check(output.fps == 30, "headroom waits two seconds")
output.update(target: 8_000_000, followsBitrate: false, now: 5)
check(output.fps == 60, "headroom restores one step")
output.update(target: nil, followsBitrate: false, now: 5.01)
check(output.fps == 120 && output.bitrate == 8_000_000, "last client departure restores configuration")
var live = QUICRateOutput(bitrate: 8_000_000, fps: 60, width: 1920, height: 1080)
live.update(target: 4_000_000, followsBitrate: true, now: 0)
check(live.bitrate == 4_000_000 && live.fps == 60, "live rate first")
live.update(target: 3_000_000, followsBitrate: true, now: 0.199)
check(live.bitrate == 4_000_000, "200 ms property spacing")
live.update(target: 3_900_000, followsBitrate: true, now: 0.2)
check(live.bitrate == 4_000_000, "ignore changes below five percent")
live.update(target: 300_000, followsBitrate: true, now: 0.21)
check(live.bitrate == Int(live.floor) && live.fps == 60, "bitrate floor before fps")
live.update(target: 300_000, followsBitrate: true, now: 2.20)
check(live.fps == 60, "under floor waits two seconds")
live.update(target: 300_000, followsBitrate: true, now: 2.22)
check(live.fps == 10, "admission floor at ten fps")
live.update(target: nil, followsBitrate: true, now: 2.23)
check(live.bitrate == 8_000_000 && live.fps == 60, "software configuration restored")

// 1. Continuous streaming past 2^31 us (~36 min) re-anchors samples so received never collapses.
var longRun = QUICRate(ceiling: 2_000_000)
var minReceivedAfterWrap = Double.infinity
for i in 1...9000 {
    let t = Double(i) * 0.25
    let us = Int64(i) * 250_000
    feed(&longRun, i: i, now: t, sent: us, arrival: us + 10_000, packets: 10)
    if us > Int64(Int32.max) { minReceivedAfterWrap = min(minReceivedAfterWrap, longRun.received) }
}
check(minReceivedAfterWrap > 300_000 && minReceivedAfterWrap.isFinite, "continuous streaming past 2^31 us keeps received intact (\(Int(minReceivedAfterWrap)))")

// 2. Increase elapsed is capped at 100 ms per report after a pause.
var paused = QUICRate(ceiling: 8_000_000)
for s in 0...3 { paused.remember(epoch: 1, frame: UInt32(s + 1), first: 0, last: 1000, packets: 1, now: Double(s)) }
check(near(paused.target, 1_000_000), "silence halves target to 1 Mbps before pause")
paused.remember(epoch: 1, frame: 5, first: 0, last: 1000, packets: 1, now: 3)
paused.report(feedback(1, frame: 5, first: 0, last: 1000, packets: 1), now: 3, rtt: 0.04)
let beforePause = paused.target
paused.remember(epoch: 1, frame: 6, first: 62_950_000, last: 62_951_000, packets: 20, now: 62.95)
paused.remember(epoch: 1, frame: 7, first: 63_000_000, last: 63_001_000, packets: 20, now: 63.0)
let burst = QUICFeedback(seq: 2, epoch: 1, highest: 7, completed: 7, bitmap: 3, nack: .max, lossPermille: 0, entries: [
    .init(frame: 6, first: 62_950_000, last: 62_951_000, received: 20, expected: 20),
    .init(frame: 7, first: 63_000_000, last: 63_001_000, received: 20, expected: 20),
])
paused.report(burst, now: 63.0, rtt: 0.04)
check(near(paused.target, beforePause * pow(1.08, 0.1), 1), "elapsed after 60 s pause capped at 100 ms")

// 3. Reports with no usable groups (empty or unmatched) hold without re-applying overuse or increasing.
var noGroupOver = QUICRate(ceiling: 8_000_000)
var overAt = 0.0
var overSeq: UInt16 = 0
for i in 1...80 {
    let t = Double(i) * 0.025
    feed(&noGroupOver, i: i, now: t, sent: Int64(i) * 16_000, arrival: 8_000_000 + Int64(i) * 24_000, packets: 5)
    overAt = t; overSeq = UInt16(i)
    if noGroupOver.signal == .overuse { break }
}
check(noGroupOver.signal == .overuse, "setup reaches overuse")
let targetAtOveruse = noGroupOver.target
let emptyAfterOveruse = QUICFeedback(seq: overSeq &+ 1, epoch: 1, highest: 80, completed: 80, bitmap: 1, nack: .max, lossPermille: 0, entries: [])
noGroupOver.report(emptyAfterOveruse, now: overAt + 0.35, rtt: 0.04)
check(noGroupOver.signal == .normal && noGroupOver.target >= targetAtOveruse, "empty report after overuse never cuts again and clears overuse signal")
noGroupOver.report(feedback(overSeq &+ 2, frame: 999_999, first: 1, last: 1000, packets: 5), now: overAt + 0.40, rtt: 0.04)
check(noGroupOver.signal == .normal && noGroupOver.target >= targetAtOveruse, "unmatched report after overuse never cuts again and clears overuse signal")

var noGroupNormal = QUICRate(ceiling: 2_000_000)
noGroupNormal.remember(epoch: 1, frame: 1, first: 0, last: 1000, packets: 10, now: 0)
noGroupNormal.tick(now: 1)
for i in 2...10 {
    let t = 1 + Double(i - 2) * 0.05
    feed(&noGroupNormal, i: i, now: t, sent: Int64(t * 1_000_000), arrival: Int64(t * 1_000_000) + 100_000, packets: 10)
}
let beforeEmptyNormal = noGroupNormal.target
check(noGroupNormal.received >= 0.5 * beforeEmptyNormal && beforeEmptyNormal < 2_000_000, "setup eligible to increase")
let emptyNormal = QUICFeedback(seq: 11, epoch: 1, highest: 10, completed: 10, bitmap: .max, nack: .max, lossPermille: 0, entries: [])
noGroupNormal.report(emptyNormal, now: 1.45, rtt: 0.04)
let afterEmptyNormal = noGroupNormal.target
check(noGroupNormal.signal == .normal && afterEmptyNormal > beforeEmptyNormal, "empty report in normal state still earns its elapsed increase")
noGroupNormal.report(feedback(12, frame: 999_999, first: 1, last: 1000, packets: 10), now: 1.50, rtt: 0.04)
check(noGroupNormal.signal == .normal && noGroupNormal.target > afterEmptyNormal, "unmatched report in normal state still earns its elapsed increase")

// 5. QUICRateOutput climbs 30->60 at target = 0.92 * bitrate (and does not immediately fall back).
var climb = QUICRateOutput(bitrate: 8_000_000, fps: 60, width: 1920, height: 1080)
climb.update(target: 4_000_000, followsBitrate: false, now: 0)
check(climb.fps == 30, "60 fps stream drops to 30 at half bitrate")
climb.update(target: 0.89 * 8_000_000, followsBitrate: false, now: 1)
climb.update(target: 0.89 * 8_000_000, followsBitrate: false, now: 4)
check(climb.fps == 30, "below 0.9 * bitrate does not climb 30->60")
climb.update(target: 0.92 * 8_000_000, followsBitrate: false, now: 5)
climb.update(target: 0.92 * 8_000_000, followsBitrate: false, now: 6.99)
check(climb.fps == 30, "30->60 climb waits two seconds")
climb.update(target: 0.92 * 8_000_000, followsBitrate: false, now: 7)
check(climb.fps == 60, "30->60 recovers at target = 0.92 * bitrate")
climb.update(target: 0.92 * 8_000_000, followsBitrate: false, now: 7.05)
check(climb.fps == 60, "recovered 60 fps holds at target = 0.92 * bitrate")

// 5b. Measured output: the rungs judge what a frame really costs, not the bitrate floor.
func metered(bytes: Int, fps: Int, from start: Double = 0, until end: Double, keyframes: Set<Int> = [], into m: inout EncodedOutputMeter) {
    var i = 0
    while start + Double(i) / Double(fps) < end {
        m.record(bytes: keyframes.contains(i) ? 150_000 : bytes, keyframe: keyframes.contains(i), at: start + Double(i) / Double(fps))
        i += 1
    }
}
var youngMeter = EncodedOutputMeter()
metered(bytes: 1_300, fps: 60, until: 0.4, into: &youngMeter)
check(youngMeter.measure(now: 0.4) == nil && youngMeter.bytesPerSecond(now: 0.4) == nil, "no measurement under half a second")
var desktop = EncodedOutputMeter()
metered(bytes: 1_300, fps: 60, until: 3, into: &desktop)
let desk = desktop.measure(now: 3)!
check(abs(desk.fps - 60) <= 1 && abs(desk.bytesPerSecond - 1_300 * 60) <= 1_300, "meter: 60 fps of 1.3 KB deltas (\(desk))")
check(desktop.measure(now: 4.1) == nil, "meter: an empty window is no measurement")
// 1920x1200@60: floor 2.76 Mbps; a 1.75 Mbps target is under it.
var small = QUICRateOutput(bitrate: 8_000_000, fps: 60, width: 1920, height: 1200)
var floorOnly = QUICRateOutput(bitrate: 8_000_000, fps: 60, width: 1920, height: 1200)
for t in stride(from: 0.0, through: 5, by: 0.05) {
    small.update(target: 1_750_000, followsBitrate: true, now: t, output: desk)
    floorOnly.update(target: 1_750_000, followsBitrate: true, now: t)
}
check(small.fps == 60 && small.bitrate == Int(small.floor), "small frames under the floor keep 60 fps (\(small.fps))")
check(floorOnly.fps == 30, "no measurement keeps the floor rule: drops to 30 (\(floorOnly.fps))")
var legacy = QUICRateOutput(bitrate: 8_000_000, fps: 60, width: 1920, height: 1080)
var nilOutput = QUICRateOutput(bitrate: 8_000_000, fps: 60, width: 1920, height: 1080)
var same = true
for (i, target) in [4e6, 3e6, 3e5, 3e5, 3e5, 7.5e6, 7.5e6, 7.5e6, 2e6, 2e6].enumerated() {
    legacy.update(target: target, followsBitrate: i % 3 != 0, now: Double(i) * 0.7)
    nilOutput.update(target: target, followsBitrate: i % 3 != 0, now: Double(i) * 0.7, output: nil)
    same = same && legacy.fps == nilOutput.fps && legacy.bitrate == nilOutput.bitrate
}
check(same, "nil output is exactly today's behaviour")
var bigMeter = EncodedOutputMeter()
metered(bytes: 8_000, fps: 60, until: 2, into: &bigMeter)
let big = bigMeter.measure(now: 2)!
var heavy = QUICRateOutput(bitrate: 8_000_000, fps: 60, width: 1920, height: 1200)
heavy.update(target: 1_750_000, followsBitrate: true, now: 0, output: big)
heavy.update(target: 1_750_000, followsBitrate: true, now: 1.99, output: big)
check(heavy.fps == 60, "large frames over the target wait two seconds in live mode")
heavy.update(target: 1_750_000, followsBitrate: true, now: 2, output: big)
check(heavy.fps == 20, "large frames step down to the highest rung that fits (\(heavy.fps))")
var hard = QUICRateOutput(bitrate: 8_000_000, fps: 60, width: 1920, height: 1200)
hard.update(target: 1_750_000, followsBitrate: false, now: 0, output: big)
check(hard.fps == 20, "normal hardware steps down at once (\(hard.fps))")
var lighter = EncodedOutputMeter()
metered(bytes: 5_000, fps: 20, until: 2, into: &lighter)
let light = lighter.measure(now: 2)!
heavy.update(target: 1_750_000, followsBitrate: true, now: 3, output: light)
heavy.update(target: 1_750_000, followsBitrate: true, now: 4.99, output: light)
check(heavy.fps == 20, "climb waits two seconds of headroom")
heavy.update(target: 1_750_000, followsBitrate: true, now: 5, output: light)
check(heavy.fps == 30, "climbs one rung after two seconds of headroom (\(heavy.fps))")
for t in stride(from: 5.05, through: 9, by: 0.05) { heavy.update(target: 1_750_000, followsBitrate: true, now: t, output: light) }
check(heavy.fps == 30, "no climb to a rung that would not fit 0.9 of the target (\(heavy.fps))")
var idr = EncodedOutputMeter()
metered(bytes: 1_300, fps: 60, until: 2, keyframes: [100], into: &idr)
let withKey = idr.measure(now: 2)!
check(abs(withKey.bytesPerSecond - 1_300 * 60) <= 1_300 && idr.bytesPerSecond(now: 2)! > 150_000,
      "a keyframe counts in the output gauge but not in the frame cost (\(withKey))")
var keyed = QUICRateOutput(bitrate: 8_000_000, fps: 60, width: 1920, height: 1200)
for t in stride(from: 0.0, through: 3, by: 0.05) { keyed.update(target: 1_750_000, followsBitrate: false, now: t, output: withKey) }
check(keyed.fps == 60, "a keyframe in the window does not drop fps (\(keyed.fps))")

// 6. Threshold update uses k=0.039 when |m| < gamma, k=0.0087 otherwise, and caps dt at 100 ms.
var threshDown = QUICRate(ceiling: 2_000_000)
feed(&threshDown, i: 1, now: 0, sent: 0, arrival: 0)
feed(&threshDown, i: 2, now: 0.01, sent: 10_000, arrival: 10_000)
// A group's delta is taken when the next frame closes it (libwebrtc's InterArrival).
feed(&threshDown, i: 3, now: 0.02, sent: 20_000, arrival: 20_000)
check(near(threshDown.threshold, 12.5 + 10 * 0.039 * (0 - 12.5), 0.001), "k_down = 0.039 when |m| < gamma")

var threshUp = QUICRate(ceiling: 2_000_000)
// The trend signals only from its eighth point: warm it up flat first.
for i in 1...8 { feed(&threshUp, i: i, now: Double(i - 1) * 0.05, sent: Int64(i - 1) * 50_000, arrival: Int64(i - 1) * 50_000) }
check(near(threshUp.threshold, 6.0, 0.001), "threshold clamps to 6 ms floor")
feed(&threshUp, i: 9, now: 0.55, sent: 360_000, arrival: 2_000_000)
feed(&threshUp, i: 10, now: 0.6, sent: 410_000, arrival: 2_050_000)
let expectedUp = 6.0 + 100 * 0.0087 * (abs(threshUp.trend) - 6.0)
check(abs(threshUp.trend) > 6.0 && abs(threshUp.trend) <= 21.0 && near(threshUp.threshold, expectedUp, 0.001),
      "k_up = 0.0087 with dt capped at 100 ms")

// 7. Overuse never raises target, and lastOveruse stores the clamped target.
var noRaise = QUICRate(ceiling: 8_000_000)
for s in 0...4 { noRaise.remember(epoch: 1, frame: UInt32(s + 1), first: 0, last: 1000, packets: 1, now: Double(s)) }
check(near(noRaise.target, 500_000), "silence lowers target to 500 kbps")
var sawNoRaiseOveruse = false
for i in 1...80 {
    let t = 4 + Double(i) * 0.025
    let before = noRaise.target
    feed(&noRaise, i: 10 + i, now: t, sent: Int64(i) * 16_000, arrival: 8_000_000 + Int64(i) * 24_000, packets: 20)
    if noRaise.signal == .overuse {
        sawNoRaiseOveruse = true
        check(0.85 * noRaise.received > before, "received rate exceeds current target")
        check(noRaise.target <= before, "overuse never raises target")
        check(noRaise.lastOveruse == noRaise.target, "lastOveruse records clamped target")
        break
    }
}
check(sawNoRaiseOveruse, "high-rate overuse scenario triggered")

var lowFloor = QUICRate(ceiling: 8_000_000)
var sawFloorOveruse = false
for i in 1...80 {
    let t = Double(i) * 0.04
    feed(&lowFloor, i: i, now: t, sent: Int64(i) * 30_000, arrival: 5_000_000 + Int64(i) * 40_000, packets: 1)
    if lowFloor.signal == .overuse {
        sawFloorOveruse = true
        check(0.85 * lowFloor.received < 300_000, "0.85 * received is below 300 kbps floor")
        check(lowFloor.target == 300_000 && lowFloor.lastOveruse == 300_000, "overuse clamps both target and lastOveruse to 300 kbps floor")
        break
    }
}
check(sawFloorOveruse, "floor-clamped overuse scenario triggered")
// A report naming only frames older than the host's 2 s memory halves the target, once a second.
var stale = QUICRate(ceiling: 4_000_000)
for f in UInt32(100)..<UInt32(110) {
    stale.remember(epoch: 1, frame: f, first: f * 33_000, last: f * 33_000 + 5_000, packets: 5, now: 10 + Double(f - 100) * 0.033)
}
stale.report(feedback(1, frame: 3, first: 1, last: 1000), now: 10.4, rtt: 0.04)
check(stale.target == 2_000_000, "stale report halves the target")
stale.report(feedback(2, frame: 4, first: 2000, last: 3000), now: 10.6, rtt: 0.04)
check(stale.target == 2_000_000, "a second stale report within 1 s does not halve again")
stale.report(feedback(3, frame: 5, first: 4000, last: 5000), now: 11.5, rtt: 0.04)
check(stale.target == 1_000_000, "stale again after 1 s halves again")
// A report naming frames just past the 2 s memory (the device's entries arrive a one-way delay
// late) is no stale report: nothing is cut.
var late = QUICRate(ceiling: 4_000_000)
for f in UInt32(1)...UInt32(80) {
    let now = 20 + Double(f) * 0.033
    late.remember(epoch: 1, frame: f, first: f * 33_000, last: f * 33_000 + 5_000, packets: 5, now: now)
    late.report(QUICFeedback(seq: UInt16(f) + 100, epoch: 1, highest: f, completed: f, bitmap: .max, nack: .max, lossPermille: 0, entries: []), now: now, rtt: 0.04)
}
_ = late.takeCounts()
late.report(QUICFeedback(seq: 200, epoch: 1, highest: 20, completed: 20, bitmap: .max, nack: .max, lossPermille: 0,
    entries: [.init(frame: 20, first: 1, last: 1000, received: 5, expected: 5)]), now: 22.7, rtt: 0.04)
check(late.target == 4_000_000 && late.counts.cutSilence == 0, "frames 2.0 s old are not stale (\(late.counts))")
late.report(QUICFeedback(seq: 201, epoch: 1, highest: 20, completed: 20, bitmap: .max, nack: .max, lossPermille: 0,
    entries: [.init(frame: 20, first: 1, last: 1000, received: 5, expected: 5)]), now: 23.4, rtt: 0.04)
check(late.target == 2_000_000, "the same frames 2.7 s old are")
// A trend from fewer than eight points never signals overuse, however steep.
var young = QUICRate(ceiling: 8_000_000)
for i in 1...7 { feed(&young, i: i, now: 700 + Double(i) * 0.033, sent: Int64(i) * 33_000, arrival: Int64(i) * 33_000 + Int64(i * i) * 20_000) }
check(young.signal != .overuse && young.counts.cutOveruse == 0 && near(young.trend, 0), "seven points: no trend yet")
// A pipeline restart's new bitrate keeps the learned target and only moves the ceiling.
stale.setCeiling(3_000_000)
check(stale.target == 1_000_000 && stale.ceiling == 3_000_000, "setCeiling keeps the learned target")
stale.setCeiling(500_000)
check(stale.target == 500_000, "setCeiling clamps the target to a lower ceiling")
// Host-side loss: whole lost frames the device never counts (it saw no packet of them).
struct LossFeed {
    var rate = QUICRate(ceiling: 8_000_000)
    var seq: UInt16 = 0
    var done: Set<UInt32> = []
    var completed: UInt32 = 0
    var now = 100.0
    /// Frame `frame` goes out with `sent` data packets (none: withheld) and the device hears `heard`
    /// of them; one report follows. `complete` defaults to hearing them all.
    mutating func step(_ frame: UInt32, epoch: UInt16 = 1, sent: Int? = 1, heard: Int? = nil, complete: Bool? = nil,
                       skipSeq: Bool = false, report: Bool = true) {
        now += 0.005
        if let sent { rate.remember(epoch: epoch, frame: frame, first: 1, last: 2, packets: sent, now: now) }
        let heard = heard ?? sent ?? 0
        if complete ?? (sent != nil && heard >= sent!) { done.insert(frame); if completed == 0 || Int32(bitPattern: frame &- completed) > 0 { completed = frame } }
        var bitmap: UInt32 = 0
        for i in UInt32(0)..<32 where done.contains(completed &- i) { bitmap |= 1 << i }
        guard report else { return }
        seq &+= skipSeq ? 2 : 1
        rate.report(QUICFeedback(seq: seq, epoch: epoch, highest: frame, completed: completed, bitmap: bitmap, nack: .max,
            lossPermille: 0, entries: heard > 0 ? [.init(frame: frame, first: 1, last: 2, received: UInt16(heard), expected: UInt16(sent ?? 0))] : []),
            now: now, rtt: 0.04)
    }
}
// Frame 1 never counts: the first report has no sequence before it, so a lost one may have named it.
do {
    var a = LossFeed()
    for f in UInt32(1)...102 { a.step(f, heard: [10, 40, 70].contains(f) ? 0 : nil) }
    check(near(a.rate.hostLossPercent, 300.0 / 99), "3 whole one-packet frames of 99 lost: ~3 % (\(a.rate.hostLossPercent))")
    var b = LossFeed()
    for f in UInt32(1)...102 { b.step(f, sent: f == 50 ? 10 : 1, heard: f == 50 ? 8 : nil) }
    check(near(b.rate.hostLossPercent, 200.0 / 108), "a partial frame counts its 2 missing packets (\(b.rate.hostLossPercent))")
    var c = LossFeed()
    for f in UInt32(1)...102 { c.step(f, heard: f == 50 ? 0 : nil, complete: f == 50 ? true : nil) }
    check(c.rate.hostLossPercent == 0, "a completed frame never in entries loses nothing (\(c.rate.hostLossPercent))")
    var d = LossFeed()
    for f in UInt32(1)...102 { d.step(f, sent: f == 50 ? nil : 1) }
    check(d.rate.hostLossPercent == 0, "a withheld frame in the gap is not counted (\(d.rate.hostLossPercent))")
    var e = LossFeed()
    for f in UInt32(1)...50 { e.step(f) }
    e.done = []; e.completed = 0
    // The new epoch's first report passes frames 1–3 (2 lost): the old epoch's report passed none of them.
    for f in UInt32(1)...3 { e.step(f, epoch: 2, heard: f == 2 ? 0 : nil, report: false) }
    e.step(4, epoch: 2)
    check(e.rate.hostLossPercent == 0, "the first report of an epoch settles nothing (\(e.rate.hostLossPercent))")
    for f in UInt32(5)...50 { e.step(f, epoch: 2, heard: f == 20 ? 0 : nil) }
    check(near(e.rate.hostLossPercent, 200.0 / 95), "a new epoch: its own frames only (\(e.rate.hostLossPercent))")
    var w = LossFeed()
    let base = UInt32.max - 50
    for i in UInt32(1)...102 { w.step(base &+ i, sent: i == 51 ? nil : 1, heard: i == 10 || i == 60 ? 0 : nil) }
    check(near(w.rate.hostLossPercent, 200.0 / 98), "frame numbers across the u32 wrap (\(w.rate.hostLossPercent))")
    // In flight: a lost frame passed by one report is not settled yet; by two, it is.
    var g = LossFeed()
    for f in UInt32(1)...20 { g.step(f, heard: f == 20 ? 0 : nil) }
    g.step(21)
    check(g.rate.hostLossPercent == 0, "a frame passed by one report is still in flight")
    g.step(22)
    check(g.rate.hostLossPercent > 0, "passed by two reports it settles as lost (\(g.rate.hostLossPercent))")
    // A lost report may have named any unsettled frame: none of them counts.
    var h = LossFeed()
    for f in UInt32(1)...102 { h.step(f, heard: f == 50 ? 0 : nil, skipSeq: f == 51) }
    check(h.rate.hostLossPercent == 0, "a report gap taints the frames it may have named (\(h.rate.hostLossPercent))")
    // The estimate keeps one second and never moves the target.
    check(a.rate.target == 8_000_000, "host loss is not congestion")
    a.rate.tick(now: a.now + 1.1)
    check(a.rate.hostLossPercent == 0, "settled frames age out after 1 s")
}
// Arrival bursts (libwebrtc InterArrival::BelongsToBurst). Frames sent every 16 ms that the device
// hands over in clumps (three at once, then the 48 ms they took to send) are one group each clump: no queue, no trend.
func clumped(queue: Int64, seconds: Double = 10, clump: Int = 3, gapMs: Int64 = 48) -> (rate: QUICRate, overuse: Int, maxTrend: Double) {
    var rate = QUICRate(ceiling: 8_000_000)
    var overuse = 0, maxTrend = 0.0, seq: UInt16 = 0
    var arrival: Int64 = 3_000_000, i = 0
    var pending: [QUICFeedback.Entry] = []
    var reportAt = 0.0
    while Double(i) * 0.016 < seconds {
        i += 1
        let sentUs = Int64(i) * 16_000, now = 800 + Double(i) * 0.016
        rate.remember(epoch: 1, frame: UInt32(i), first: wire(sentUs - 500), last: wire(sentUs), packets: 3, now: now)
        if i % clump == 1 { arrival += gapMs * 1000 }
        let a = arrival + Int64((i - 1) % clump) * 500 + Int64(i) * queue * 1000 // 0.5 ms apart in a clump
        pending.append(.init(frame: UInt32(i), first: wire(a - 300), last: wire(a), received: 3, expected: 3))
        if now - reportAt >= 0.05 {
            seq &+= 1
            rate.report(QUICFeedback(seq: seq, epoch: 1, highest: UInt32(i), completed: UInt32(i), bitmap: .max, nack: .max,
                                     lossPermille: 0, entries: pending), now: now, rtt: 0.04)
            pending = []; reportAt = now
            overuse += rate.takeCounts().cutOveruse
            maxTrend = max(maxTrend, abs(rate.trend))
        }
    }
    return (rate, overuse, maxTrend)
}
let flatClumps = clumped(queue: 0)
check(flatClumps.overuse == 0 && flatClumps.rate.signal != .overuse, "clumped arrivals with no queue: no overuse in 10 s (\(flatClumps.overuse))")
check(flatClumps.maxTrend < 1, "clumped arrivals with no queue: the trend stays near 0 (max \(flatClumps.maxTrend))")
let queuedClumps = clumped(queue: 2)
check(queuedClumps.overuse > 0, "clumped arrivals over a queue growing 2 ms a frame: overuse (\(queuedClumps.overuse))")
// Only a burst joins a group: a frame more than 5 ms after the group's last (here 10 ms, sent 16 ms
// apart), or one later than it was sent after it (4 ms apart, sent 1.5 ms apart), starts its own.
// Frame 3 closes group 2, whose delta is the first point and moves the threshold off 12.5.
func thirdFrameThreshold(sendStepUs: Int64, arrivalStepUs: Int64) -> Double {
    var rate = QUICRate(ceiling: 8_000_000)
    for i in 1...3 {
        let sentUs = 1_000_000 + Int64(i) * sendStepUs, arrivalUs = 7_000_000 + Int64(i) * arrivalStepUs
        rate.remember(epoch: 1, frame: UInt32(i), first: wire(sentUs), last: wire(sentUs), packets: 1, now: 950 + Double(i) * 0.016)
        rate.report(feedback(UInt16(i), frame: UInt32(i), first: wire(arrivalUs), last: wire(arrivalUs), packets: 1),
                    now: 950 + Double(i) * 0.016, rtt: 0.04)
    }
    return rate.threshold
}
check(thirdFrameThreshold(sendStepUs: 16_000, arrivalStepUs: 10_000) < 12.5, "frames 10 ms apart are separate groups")
check(thirdFrameThreshold(sendStepUs: 1_500, arrivalStepUs: 4_000) < 12.5, "frames arriving later than sent apart are separate groups")
check(thirdFrameThreshold(sendStepUs: 16_000, arrivalStepUs: 4_000) == 12.5, "frames 4 ms apart, sent 16 ms apart, are one burst")
check(thirdFrameThreshold(sendStepUs: 800, arrivalStepUs: 8_000) == 12.5, "frames sent within 1 ms are one group")
// One burst is at most 100 ms from its first arrival: frames sent 16 ms apart arriving 4 ms apart make
// groups of 26 frames (100 ms), not one group that never closes. Frames 1–26 close as the baseline at
// frame 27, 27–52 at frame 53 make the first point (which moves the threshold); a never-closing
// group would leave it at 12.5.
do {
    var long = QUICRate(ceiling: 8_000_000)
    for i in 1...60 {
        let sentUs = Int64(i) * 16_000, arrivalUs = 5_000_000 + Int64(i) * 4_000, now = 900 + Double(i) * 0.016
        long.remember(epoch: 1, frame: UInt32(i), first: wire(sentUs - 500), last: wire(sentUs), packets: 3, now: now)
        long.report(feedback(UInt16(i), frame: UInt32(i), first: wire(arrivalUs - 300), last: wire(arrivalUs), packets: 3),
                    now: now, rtt: 0.04)
        if i == 52 { check(long.threshold == 12.5, "a burst up to 100 ms is one group: no point yet (\(long.threshold))") }
    }
    check(long.threshold < 12.5, "a burst longer than 100 ms is split (\(long.threshold))")
}
print("quic-rate: \(checks) checks, \(failures) failures")
exit(failures == 0 ? 0 : 1)
