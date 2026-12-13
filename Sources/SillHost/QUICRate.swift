import Foundation

/// Step 2 §6.1; version 2 (step3-contract.md §3) adds the decoded trailer. No transport or clock:
/// offsets are relative even for a sliced Data.
struct QUICFeedback: Equatable {
    struct Entry: Equatable {
        let frame: UInt32
        let first: UInt32
        let last: UInt32
        let received: UInt16
        let expected: UInt16
    }
    let seq: UInt16
    let epoch: UInt16
    let highest: UInt32
    let completed: UInt32
    let bitmap: UInt32
    let nack: UInt32
    let lossPermille: UInt16
    let entries: [Entry]
    var version: UInt8 = 1
    /// Version 2: the newest frame of `epoch` handed to the decoder (0 if none), and bit i = frame
    /// (decoded − i) was handed to it.
    var decoded: UInt32 = 0
    var decodedBitmap: UInt32 = 0

    /// Version 2: the device handed `frame` of this report's epoch to its decoder.
    func decodedFrame(_ frame: UInt32) -> Bool {
        guard version >= 2, decoded > 0, frame > 0, frame <= decoded, decoded - frame < 32 else { return false }
        return decodedBitmap & (1 << (decoded - frame)) != 0
    }

    static func parse(_ data: Data) -> Self? {
        guard (25...1100).contains(data.count) else { return nil }
        let b = [UInt8](data)
        func u16(_ i: Int) -> UInt16 { UInt16(b[i]) << 8 | UInt16(b[i + 1]) }
        func u32(_ i: Int) -> UInt32 { UInt32(u16(i)) << 16 | UInt32(u16(i + 2)) }
        let n = Int(b[24])
        guard b[0] == 2, b[1] == 1 || b[1] == 2, n <= 67, b.count == 25 + n * 16 + (b[1] == 2 ? 8 : 0),
              u16(22) <= 1000 else { return nil }
        let entries = (0..<n).map { index in
            let i = 25 + index * 16
            return Entry(frame: u32(i), first: u32(i + 4), last: u32(i + 8),
                         received: u16(i + 12), expected: u16(i + 14))
        }
        let end = 25 + n * 16
        return Self(seq: u16(2), epoch: u16(4), highest: u32(6), completed: u32(10),
                    bitmap: u32(14), nack: u32(18), lossPermille: u16(22), entries: entries,
                    version: b[1], decoded: b[1] == 2 ? u32(end) : 0, decodedBitmap: b[1] == 2 ? u32(end + 4) : 0)
    }
}

/// Queue-confined, per-connection estimator and controller (§§6.2–6.3).
/// Host times are monotonic seconds; wire times are wrapping microseconds on independent clocks.
struct QUICRate {
    enum Signal { case normal, underuse, overuse }
    struct FrameKey: Hashable { let epoch: UInt16; let frame: UInt32 }
    struct Sent {
        let first: UInt32
        let last: UInt32
        /// Data packets; `parity` more went with them.
        let packets: Int
        var parity = 0
        let at: Double
        /// Packets of this frame the device's reports said arrived (their entries count parity too).
        var heard = 0
        /// A report that may have named it was lost or cut short: its count is not known.
        var tainted = false
        var settled = false
        var bytes: Int { (packets + parity) * 1100 }
    }
    private(set) var sent: [FrameKey: Sent] = [:]
    /// When each frame of the last 10 s went out: the stale rule's measure of a report's age
    /// (`sent` keeps 2 s, as long as the device's own entries, which reach the host a one-way
    /// delay later, so a report could name only frames just pruned with nothing stale about it).
    private var sentAt: [FrameKey: Double] = [:]
    /// Points the delay trend needs before it may signal: two points make a slope out of any
    /// jitter (a trend reset gave 25,106 on the tablet's profile B and cut the rate to 0.9 Mbps).
    static let trendPoints = 8
    private(set) var target: Double
    private(set) var ceiling: Double
    private(set) var received = 0.0 // bits/s
    private(set) var trend = 0.0 // ms, scaled slope
    private(set) var reportTrendMaximum = 0.0
    private(set) var threshold = 12.5
    static let trace = ProcessInfo.processInfo.environment["SILL_TEST_RATE_TRACE"] != nil
    private(set) var signal = Signal.normal
    private(set) var lastOveruse: Double?
    /// Why the target moved or did not, since the last `takeCounts` (the `[1s]` line's `rate.cut*`
    /// and `rate.noInc*`): step3-contract.md §5, "Rate controller on random loss".
    struct Counts: Equatable {
        var cutOveruse = 0, cutLoss = 0, cutSilence = 0
        var noIncrease = 0, noIncUnderuse = 0, noIncHold = 0, noIncRecv = 0, noIncCeiling = 0
        /// Increases made with received under half the target because the encoder was dropping
        /// frames to fit it: rate-limited, not app-limited.
        var incRateLimited = 0
        /// Reports over 100 ‰ that did not cut: loss parity and nacks recover, the trend not rising.
        var randomLoss = 0
    }
    private(set) var counts = Counts()
    /// Frames settled in the last second: packets lost and sent. The device counts only frames it saw
    /// part of, so a whole lost frame of one packet never reaches its own `videoLoss`.
    private var settledLoss: [(at: Double, lost: Int, total: Int)] = []
    /// The previous report's epoch and completed frame: a frame settles once two reports passed it.
    private var passed: (epoch: UInt16, completed: UInt32)?
    /// Raw packet loss over the frames settled in the last second, percent (0 with none). For parity
    /// sizing only: random loss is not congestion, so the controller never reads it.
    var hostLossPercent: Double {
        let total = settledLoss.reduce(0) { $0 + $1.total }
        return total > 0 ? 100 * Double(settledLoss.reduce(0) { $0 + $1.lost }) / Double(total) : 0
    }
    private var lastRun: FrameKey?
    private var sequence: UInt16?
    private var lastReport: Double?
    private var lastVideo: Double?
    private var silenceAnchor: Double?
    private var decreasedAt: Double?
    private var lossAt: Double?
    private var staleAt: Double?
    /// An arrival group (libwebrtc's InterArrival): whole frames the path delivered as one burst.
    /// `key` is its newest frame; sends are the host's wire stamps, arrivals the device's.
    private struct ArrivalGroup {
        var key: FrameKey
        let firstSend: UInt32
        var lastSend: UInt32
        let firstArrival: UInt32
        var lastArrival: UInt32
        var packets: Int
    }
    /// The group still open (later frames may join its burst) and the last one completed.
    private var openGroup: ArrivalGroup?
    private var completedGroup: ArrivalGroup?
    private var arrivalTime = 0.0
    private var accumulated = 0.0
    private var smoothed = 0.0
    private var points: [(x: Double, y: Double)] = []
    private var overSince: Double?
    private var overGroups = 0
    private struct RateSample { let at: Double; let first: UInt32; let last: UInt32; let bytes: Double }
    private var samples: [RateSample] = []
    /// When the encoder last threw a frame away to fit the target (its frame admission, byte budget
    /// or VideoToolbox's data-rate cap). Within `samples`' 0.5 s, a received rate under half the
    /// target is the target's own doing and says nothing about the path.
    private var rateDropAt: Double?

    /// A new running bitrate (a pipeline restart) keeps what the link taught: only the ceiling moves.
    mutating func setCeiling(_ value: Double) {
        ceiling = max(300_000, value)
        target = min(target, ceiling)
    }

    /// The encoder dropped a frame because of the rate at `at` (host monotonic seconds).
    mutating func rateLimitedDrop(at: Double) {
        rateDropAt = max(rateDropAt ?? at, at)
    }

    mutating func takeCounts() -> Counts {
        defer { counts = Counts() }
        return counts
    }

    /// The longest run of frames this host sent before `completed` that never completed, and the
    /// newest frame of that run (bitmap bit i = frame completed − i). A frame it numbered but
    /// withheld (waiting for a keyframe, the lock gate) breaks no run and makes none.
    func lossRun(_ report: QUICFeedback) -> (length: Int, newest: UInt32) {
        var best = (length: 0, newest: UInt32(0)), run = 0
        let span = Int(min(32, report.completed))
        for i in 1..<max(1, span) {
            let frame = report.completed - UInt32(i)
            guard sent[FrameKey(epoch: report.epoch, frame: frame)] != nil else { continue }
            if report.bitmap & (1 << UInt32(i)) == 0 {
                run += 1
                if run > best.length { best = (run, frame + UInt32(run - 1)) }
            } else { run = 0 }
        }
        return best
    }

    init(ceiling: Double) {
        self.ceiling = max(300_000, ceiling)
        target = self.ceiling
    }

    mutating func remember(epoch: UInt16, frame: UInt32, first: UInt32, last: UInt32, packets: Int, parity: Int = 0, now: Double) {
        tick(now: now)
        sent[FrameKey(epoch: epoch, frame: frame)] = Sent(first: first, last: last, packets: packets, parity: parity, at: now)
        sentAt[FrameKey(epoch: epoch, frame: frame)] = now
        if lastVideo == nil || now - lastVideo! > 1 { silenceAnchor = now }
        lastVideo = now
    }

    private static func milliseconds(_ a: UInt32, _ b: UInt32) -> Double {
        Double(Int32(bitPattern: a &- b)) / 1000
    }

    private mutating func prune(now: Double) {
        sent = sent.filter { now - $0.value.at <= 2 }
        if sentAt.count > 64 { sentAt = sentAt.filter { now - $0.value <= 10 } }
        samples.removeAll { now - $0.at > 0.5 }
        settledLoss.removeAll { now - $0.at > 1 }
        measureReceived()
    }

    /// Settles each frame this host sent once a report's completed window has passed it and the
    /// report before had passed it too (frames go out in order, so a frame behind a completed one has
    /// arrived or is lost; the extra report gives a reordered packet ~50 ms more).
    private mutating func settle(_ report: QUICFeedback, now: Double) {
        defer { passed = report.completed == 0 ? nil : (report.epoch, report.completed) }
        guard report.completed != 0, let passed, passed.epoch == report.epoch else { return }
        for i in UInt32(1)..<32 {
            let frame = report.completed &- i
            let behind = passed.completed &- frame
            let key = FrameKey(epoch: report.epoch, frame: frame)
            guard behind >= 1, behind < 1 << 31, var s = sent[key], !s.settled else { continue }
            s.settled = true
            sent[key] = s
            guard !s.tainted else { continue }
            let total = s.packets + s.parity
            let completed = report.bitmap & (1 << i) != 0
            settledLoss.append((now, s.heard > 0 ? max(0, total - s.heard) : completed ? 0 : total, total))
        }
    }

    /// Returns false for duplicates/reordered reports, including across the u16 wrap.
    @discardableResult
    mutating func report(_ report: QUICFeedback, now: Double, rtt: Double) -> Bool {
        if let sequence, Int16(bitPattern: report.seq &- sequence) <= 0 { return false }
        // A report lost, or one whose entries were cut to fit (the device drops the oldest), may have
        // named any frame not yet settled: those frames count for nothing.
        if sequence.map({ report.seq &- $0 != 1 }) ?? true || report.entries.count >= 66 {
            for key in sent.keys where !sent[key]!.settled { sent[key]!.tainted = true }
        }
        for entry in report.entries {
            sent[FrameKey(epoch: report.epoch, frame: entry.frame)]?.heard += Int(entry.received)
        }
        tick(now: now)
        let elapsed = min(0.1, max(0, now - (lastReport ?? now)))
        reportTrendMaximum = 0
        sequence = report.seq
        lastReport = now
        silenceAnchor = now
        var groups = 0
        for entry in report.entries {
            let key = FrameKey(epoch: report.epoch, frame: entry.frame)
            guard let frame = sent[key], entry.received > 0 else { continue }
            if Self.milliseconds(entry.last, entry.first) >= 0 {
                samples.append(RateSample(at: now, first: entry.first, last: entry.last, bytes: Double(entry.received) * 1100))
            }
            // A frame that lost a packet has a wrong last arrival (its tail may be the packet lost):
            // random loss must not read as a delay trend. Only whole frames are groups.
            guard entry.expected > 0, entry.received >= entry.expected else { continue }
            let started = ArrivalGroup(key: key, firstSend: frame.last, lastSend: frame.last, firstArrival: entry.last,
                                       lastArrival: entry.last, packets: frame.packets + frame.parity)
            guard var open = openGroup, open.key.epoch == key.epoch else {
                // A new epoch or expired baseline starts a fresh trend, never a clock jump.
                accumulated = 0; smoothed = 0; arrivalTime = 0; trend = 0; threshold = 12.5
                points = [(0, 0)]; overSince = nil; overGroups = 0; signal = .normal
                openGroup = started; completedGroup = nil
                groups += 1
                continue
            }
            guard key.frame >= open.key.frame else { continue }
            let arrivalDelta = Self.milliseconds(entry.last, open.lastArrival)
            guard arrivalDelta >= 0 else { continue }
            // The tablet hands frames over in clumps (0 ms apart, then a 50–125 ms gap): a frame that
            // arrives within 5 ms of the group's last, sooner than it was sent after it, and within
            // 100 ms of the group's first, is the same burst, not delay going up and down. Frames
            // sent within 1 ms of the group's first are one group too.
            let propagation = arrivalDelta - Self.milliseconds(frame.last, open.lastSend)
            if Self.milliseconds(frame.last, open.firstSend) <= 1
                || (arrivalDelta <= 5 && propagation < 0 && Self.milliseconds(entry.last, open.firstArrival) <= 100) {
                open.key = key; open.lastSend = frame.last; open.lastArrival = entry.last
                open.packets += frame.packets + frame.parity
                openGroup = open
                continue
            }
            // This frame closes the open group: its delta against the last completed one is a point.
            defer { completedGroup = open; openGroup = started }
            guard let p = completedGroup else { groups += 1; continue }
            let dt = Self.milliseconds(open.lastArrival, p.lastArrival)
            guard dt > 0 else { continue }
            let sendDelta = Self.milliseconds(open.lastSend, p.lastSend)
            accumulated += dt - sendDelta
            smoothed = 0.9 * smoothed + 0.1 * accumulated
            arrivalTime += dt
            points.append((arrivalTime, smoothed))
            if points.count > 20 { points.removeFirst() }
            let count = Double(points.count)
            let x = points.reduce(0) { $0 + $1.x } / count
            let y = points.reduce(0) { $0 + $1.y } / count
            let denominator = points.reduce(0) { $0 + ($1.x - x) * ($1.x - x) }
            trend = denominator > 0 && points.count >= Self.trendPoints ? points.reduce(0) { $0 + ($1.x - x) * ($1.y - y) } / denominator * 20 * 4 : 0
            reportTrendMaximum = max(reportTrendMaximum, abs(trend))
            if Self.trace { FileHandle.standardError.write(Data(String(format: "RT %.3f f%u n%d dt%.1f sd%.1f acc%.1f sm%.1f tr%.1f th%.1f\n", now, open.key.frame, open.packets, dt, sendDelta, accumulated, smoothed, trend, threshold).utf8)) }
            if trend > threshold {
                if overSince == nil { overSince = arrivalTime }
                overGroups += 1
                signal = overGroups >= 2 && arrivalTime - overSince! >= 10 ? .overuse : .normal
            } else {
                overSince = nil; overGroups = 0
                signal = trend < -threshold ? .underuse : .normal
            }
            let magnitude = abs(trend)
            if magnitude <= threshold + 15 {
                threshold += min(dt, 100) * (magnitude < threshold ? 0.039 : 0.0087) * (magnitude - threshold)
                threshold = min(600, max(6, threshold))
            }
            groups += 1
        }
        measureReceived()
        settle(report, now: now)
        // A report with no usable group holds the last signal back from acting (overuse needs a
        // group), but a normal increase still counts its elapsed time.
        if groups == 0 { signal = .normal }
        // Every frame the report names is older than what the host still remembers (2 s): the
        // queue is longer than the memory, so no delay sample can come. Act as on silence.
        // Its age is the newest named frame's: sent over 2 s and a round trip ago, or before
        // anything the last 10 s remember.
        let newest = report.entries.map(\.frame).max()
        let sentNewest = newest.flatMap { sentAt[FrameKey(epoch: report.epoch, frame: $0)] }
        let oldestKept = sentAt.keys.filter({ $0.epoch == report.epoch }).map(\.frame).min()
        let stale = sentNewest.map { now - $0 >= 2 + max(0.5, rtt) }
            ?? (newest != nil && oldestKept.map { newest! < $0 } == true)
        if groups == 0, stale, staleAt.map({ now - $0 >= 1 }) ?? true {
            counts.cutSilence += 1
            target = max(300_000, target * 0.5)
            lastOveruse = target
            decreasedAt = now
            staleAt = now
        }
        do {
            let holding = decreasedAt.map { now - $0 < 0.3 } ?? false
            switch signal {
            case .overuse:
                if !holding, received > 0 {
                    if 0.85 * received < target { counts.cutOveruse += 1 }
                    target = min(ceiling, max(300_000, min(target, 0.85 * received)))
                    lastOveruse = target
                    decreasedAt = now
                }
            case .normal:
                // Under half the target is app-limited only if the encoder dropped nothing to fit it.
                let rateLimited = rateDropAt.map { now - $0 <= 0.5 } ?? false
                let low = received < 0.5 * target
                if holding { counts.noIncrease += 1; counts.noIncHold += 1 }
                else if low, !rateLimited { counts.noIncrease += 1; counts.noIncRecv += 1 }
                else if target >= ceiling { counts.noIncrease += 1; counts.noIncCeiling += 1 }
                else if lastOveruse == nil || target < 0.9 * lastOveruse! {
                    if low { counts.incRateLimited += 1 }
                    target *= pow(1.08, elapsed)
                } else {
                    if low { counts.incRateLimited += 1 }
                    // The round trip is the control stream's ping, which waits behind its own
                    // retransmissions under random loss (1.6–4 s on profile C, where the datagram
                    // path's is ~0.2 s): read as is, one packet a round trip is a few kbit/s a second.
                    target += 1100 * 8 * elapsed / min(0.5, max(0.05, rtt))
                }
            case .underuse: counts.noIncrease += 1; counts.noIncUnderuse += 1
            }
        }
        // Loss is congestion only in runs (≥ 3 frames in a row that never completed) or when over
        // 100 ‰ with the delay trend rising; otherwise parity and nacks recover it (random loss).
        let run = lossRun(report)
        let newRun = run.length >= 3 && lastRun.map { $0.epoch != report.epoch || run.newest > $0.frame } ?? true
        if newRun { lastRun = FrameKey(epoch: report.epoch, frame: run.newest) }
        let congested = newRun || (report.lossPermille > 100 && trend > threshold)
        if congested, lossAt.map({ now - $0 >= 1 }) ?? true {
            target *= 1 - 0.5 * Double(max(report.lossPermille, newRun ? 100 : 0)) / 1000
            lossAt = now
            counts.cutLoss += 1
        } else if report.lossPermille > 100, !congested {
            counts.randomLoss += 1
        }
        target = min(ceiling, max(300_000, target))
        return true
    }

    private mutating func measureReceived() {
        guard let anchor = samples.last?.last else { received = 0; return }
        var minFirst = Double.infinity
        var maxLast = -Double.infinity
        var totalBytes = 0.0
        for s in samples {
            let first = Self.milliseconds(s.first, anchor)
            let last = first + Self.milliseconds(s.last, s.first)
            if first < minFirst { minFirst = first }
            if last > maxLast { maxLast = last }
            totalBytes += s.bytes
        }
        received = maxLast > minFirst ? totalBytes * 8000 / (maxLast - minFirst) : 0
    }

    /// Also called without reports, so a congested feedback path cannot leave the rate unbounded.
    mutating func tick(now: Double) {
        prune(now: now)
        // A group whose newest frame is forgotten (2 s) is an expired baseline: the next frame starts afresh.
        if [openGroup, completedGroup].contains(where: { $0.map { !sent.keys.contains($0.key) } ?? false }) {
            openGroup = nil; completedGroup = nil
        }
        guard let lastVideo, now - lastVideo <= 1,
              let anchor = silenceAnchor, now - anchor >= 1 else { return }
        counts.cutSilence += 1
        target = max(300_000, target * 0.5)
        silenceAnchor = now
    }
}

/// What the encoder actually puts out over the last second (encoded frames out of the VT callback).
/// Keyframes count as frames but not as cost: a delta's mean size stands in for each, so one IDR
/// cannot make the picture look too expensive for its frame rate.
struct EncodedOutputMeter {
    struct Measure: Equatable {
        /// Delta cost times frames encoded, in bytes per second.
        var bytesPerSecond: Double
        /// Frames encoded per second.
        var fps: Double
    }
    private var frames: [(at: Double, bytes: Int, keyframe: Bool)] = []
    private var since: Double?

    mutating func reset() { frames = []; since = nil }

    mutating func record(bytes: Int, keyframe: Bool, at now: Double) {
        if since == nil { since = now }
        frames.append((now, bytes, keyframe))
        prune(now: now)
    }

    /// Every byte out (keyframes included) per second, for the `enc.outKbps` gauge.
    mutating func bytesPerSecond(now: Double) -> Double? {
        prune(now: now)
        guard let since, now - since >= 0.5 else { return nil }
        return Double(frames.reduce(0) { $0 + $1.bytes }) / min(1, now - since)
    }

    /// Nil under half a second of data or with no delta frame in the last second.
    mutating func measure(now: Double) -> Measure? {
        prune(now: now)
        guard let since, now - since >= 0.5 else { return nil }
        let deltas = frames.filter { !$0.keyframe }
        guard !deltas.isEmpty else { return nil }
        let cost = Double(deltas.reduce(0) { $0 + $1.bytes }) / Double(deltas.count)
        let fps = Double(frames.count) / min(1, now - since)
        return Measure(bytesPerSecond: cost * fps, fps: fps)
    }

    private mutating func prune(now: Double) {
        if let keep = frames.firstIndex(where: { now - $0.at <= 1 }) { frames.removeFirst(keep) }
        else { frames.removeAll() }
    }
}

/// The no-restart actuator policy (§6.4), independent of VideoToolbox and its queue.
struct QUICRateOutput {
    let configuredBitrate: Int
    let configuredFPS: Int
    let floor: Double
    private(set) var bitrate: Int
    private(set) var fps: Int
    private var bitrateAt: Double?
    private var belowSince: Double?
    private var headroomSince: Double?
    private var overSince: Double?

    init(bitrate: Int, fps: Int, width: Int, height: Int) {
        configuredBitrate = bitrate; configuredFPS = fps
        self.bitrate = bitrate; self.fps = fps
        floor = min(Double(bitrate), 0.02 * Double(width) * Double(height) * Double(fps))
    }

    /// `output`: the encoder's measured output (nil while unknown). With it, the frame rate follows
    /// what a frame really costs; without it, the bitrate floor stands in for that cost.
    mutating func update(target: Double?, followsBitrate: Bool, now: Double, output: EncodedOutputMeter.Measure? = nil) {
        guard let requested = target else {
            bitrate = configuredBitrate; fps = configuredFPS
            bitrateAt = nil; belowSince = nil; headroomSince = nil; overSince = nil
            return
        }
        let target = min(Double(configuredBitrate), max(0, requested))
        if followsBitrate {
            let wanted = Int(max(floor, target))
            if abs(Double(wanted - bitrate)) >= Double(bitrate) * 0.05,
               bitrateAt.map({ now - $0 >= 0.2 }) ?? true {
                bitrate = wanted; bitrateAt = now
            }
        } else { bitrate = configuredBitrate }
        if target < floor {
            if belowSince == nil { belowSince = now }
        } else { belowSince = nil }
        let steps = ([configuredFPS] + [120, 60, 30, 20, 15, 10].filter { $0 < configuredFPS })
        if let output, output.fps > 0 {
            stepMeasured(cost: output.bytesPerSecond * 8 / output.fps, target: target, steps: steps,
                         waits: followsBitrate, now: now)
            return
        }
        overSince = nil
        let runningFPS = Double(configuredFPS), runningBitrate = Double(bitrate)
        let allowed = runningFPS * target / runningBitrate
        let need: (Int) -> Double = { step in 0.9 * (Double(step) / runningFPS) * runningBitrate }
        if (!followsBitrate || belowSince.map({ now - $0 >= 2 }) ?? false), target < need(fps) {
            let wanted = steps.first { Double($0) <= allowed } ?? steps.last!
            if wanted < fps { fps = wanted; headroomSince = nil }
        }
        guard let i = steps.firstIndex(of: fps), i > 0 else { headroomSince = nil; return }
        // Require sustained spare capacity before climbing one rung.
        if target >= need(steps[i - 1]) {
            if headroomSince == nil { headroomSince = now }
            if now - headroomSince! >= 2 { fps = steps[i - 1]; headroomSince = nil }
        } else { headroomSince = nil }
    }

    /// `cost`: bits per encoded frame. Steps down when a frame rate's cost (with a tenth to spare)
    /// would exceed the target, to the highest rung that fits; climbs one rung after two seconds
    /// in which the next rung would cost at most 0.9 of the target.
    private mutating func stepMeasured(cost: Double, target: Double, steps: [Int], waits: Bool, now: Double) {
        let fits: (Int) -> Bool = { cost * Double($0) * 1.1 <= target }
        if fits(fps) { overSince = nil }
        else {
            if overSince == nil { overSince = now }
            if !waits || now - overSince! >= 2 {
                let wanted = steps.first(where: fits) ?? steps.last!
                if wanted < fps { fps = wanted; headroomSince = nil }
                overSince = nil
            }
        }
        guard let i = steps.firstIndex(of: fps), i > 0 else { headroomSince = nil; return }
        if cost * Double(steps[i - 1]) <= 0.9 * target {
            if headroomSince == nil { headroomSince = now }
            if now - headroomSince! >= 2 { fps = steps[i - 1]; headroomSince = nil }
        } else { headroomSince = nil }
    }
}
