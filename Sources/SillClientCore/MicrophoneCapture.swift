import AVFAudio
import Foundation
import QuartzCore
import StreamProtocol

/// This window's microphone while it records (docs/microphone-plan.md §3.5, §5.6, §6): its buffers in, kind 48's
/// messages out, on a queue of its own, `sill.mic`. The source is the microphone, through a tap on the window's
/// sound engine in its voice mode (AudioOutput.setMicrophone: iOS's voice processing takes what this device plays,
/// the Mac's sound included, out of what it hears), or the test tone: always in the simulator, whose microphone is
/// the Mac's and is never opened, and in a DEBUG build asked with `-SillMicSource tone`. Each tap buffer is copied
/// on the tap's thread (never a real-time one: AVFAudio's tap thread) and handed here, converted to 48 kHz mono if
/// the route gives another rate (Bluetooth's call profile). It records the whole time Mic is on, and until something
/// on the Mac listens the last second is kept in memory (MicrophonePolicy.PreRoll) and nothing is encoded or sent.
/// Then a new epoch: its format, the last 0.6 s kept, and the sound as it comes, through MicrophoneSender and
/// `onMessage`, on this queue, so they reach the session's link in that order.
///
/// Threads: `tap` on AVFAudio's tap thread (a copy and a hop, nothing else); everything else on `queue`.
final class MicrophoneCapture {
    enum Source: Equatable { case microphone, tone }
    /// What the capture sends: a type 1 (the epoch's format), or a type 2 of what was kept (which goes whole) or
    /// of live sound (which may be skipped).
    enum Kind { case format, kept, packets }

    /// The source this process records from: the tone in the simulator and when a DEBUG build asks; else the
    /// microphone.
    static let source: Source = {
        #if targetEnvironment(simulator)
        return .tone
        #else
        #if DEBUG
        if UserDefaults.standard.string(forKey: "SillMicSource") == "tone" { return .tone }
        #endif
        return .microphone
        #endif
    }()

    let queue = DispatchQueue(label: "sill.mic", qos: .userInteractive)
    private let sender = MicrophoneSender(lastEpoch: Int.random(in: 0...65_535))
    // This recording's, on `queue`: `start` brings them.
    /// Each message, in order: the session's link takes it.
    private var onMessage: ((StreamMessage, Kind) -> Void)?
    /// No encoder could be made: nothing can be sent.
    private var onFailed: (() -> Void)?
    private let wallClock: () -> Double
    // On `queue`.
    private var recording = false
    /// The mode it sends in; nil while nothing on the Mac listens.
    private var sending: MicrophoneMode?
    private var before = MicrophonePolicy.PreRoll()
    /// How far the wall clock is ahead of the host clock, read once an epoch: the clock may be set right in the
    /// middle of one, and stamps that jumped would reach the Mac as a hole in the sound.
    private var wallOffset = 0.0
    private var converter: AVAudioConverter?
    private var converterRate = 0.0
    private let target = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: Double(MicrophoneCodec.sampleRate), channels: 1, interleaved: false)!
    private var toneTimer: DispatchSourceTimer?
    private var toneHost = 0.0
    private var toneFrame = 0
    private var toneWallOffset = 0.0
    #if DEBUG
    private var bufferSaid: (frames: Int, rate: Double)?
    #endif

    /// The tap's block, which AudioOutput installs on its voice engine's input node: a copy of the buffer's
    /// first channel and its time, handed to `queue`.
    var tap: (AVAudioPCMBuffer, AVAudioTime) -> Void {
        { [weak self] buffer, when in
            guard let self, let ch = buffer.floatChannelData, buffer.frameLength > 0 else { return }
            let n = Int(buffer.frameLength)
            let samples = Array(UnsafeBufferPointer(start: ch[0], count: n))
            let rate = buffer.format.sampleRate
            let host = when.isHostTimeValid ? AVAudioTime.seconds(forHostTime: when.hostTime) : CACurrentMediaTime() - Double(n) / max(rate, 1)
            self.queue.async { self.take(samples, rate: rate, hostTime: host) }
        }
    }

    init(wallClock: @escaping () -> Double = { Date().timeIntervalSince1970 }) { self.wallClock = wallClock }

    /// Mic is on: it records, and keeps the last second. Both are called on `queue`, for this recording alone.
    func start(onMessage: @escaping (StreamMessage, Kind) -> Void, onFailed: @escaping () -> Void) {
        queue.async { [self] in
            guard !recording else { return }
            self.onMessage = onMessage
            self.onFailed = onFailed
            begin()
        }
    }

    /// Something on the Mac listens, or no longer does. Another mode is another epoch.
    func setSending(_ on: Bool, mode: MicrophoneMode) { queue.async { [self] in send(on ? mode : nil) } }

    /// Mic is off: nothing more is recorded or sent, and what was kept goes.
    func stop() { queue.async { [self] in end() } }

    private func begin() {
        recording = true
        #if DEBUG
        print("mic: records (\(Self.source == .tone ? "the test tone" : "the microphone"))")
        bufferSaid = nil
        #endif
        if Self.source == .tone { startTone() }
    }

    private func end() {
        guard recording else { return }
        send(nil)
        recording = false
        toneTimer?.cancel()
        toneTimer = nil
        converter = nil
        before.clear()
        onMessage = nil
        onFailed = nil
    }

    private func send(_ mode: MicrophoneMode?) {
        guard recording, mode != sending else { return }
        sender.stop()
        sending = nil
        guard let mode else { return }
        guard let format = sender.start(mode) else {
            print("mic: no encoder: \(sender.failure ?? "?")")
            onFailed?()
            return
        }
        sending = mode
        wallOffset = wallClock() - CACurrentMediaTime()
        #if DEBUG
        print("mic: sends (aac-eld \((format.format.bitrate ?? 0) / 1000) kbps, epoch \(format.format.epoch ?? -1), \(mode.rawValue))")
        #endif
        if let m = MicrophoneMessage.message(.format(format), now: wallClock()) { onMessage?(m, .format) }
        if let kept = before.drain() { push(kept.samples, hostTime: kept.hostTime, as: .kept) }
    }

    /// 48 kHz mono: to the Mac while something there listens, else kept.
    private func hear(_ samples: [Float], hostTime: Double) {
        if sending == nil { before.push(samples, hostTime: hostTime) } else { push(samples, hostTime: hostTime, as: .packets) }
    }

    private func push(_ samples: [Float], hostTime: Double, as kind: Kind) {
        for m in sender.push(samples, hostTime: hostTime, wallOffset: wallOffset) { onMessage?(m, kind) }
    }

    /// One buffer, mono at `rate`, from host time `hostTime`: at 48 kHz as it is, else through a converter kept
    /// across buffers (its state carries between them).
    private func take(_ samples: [Float], rate: Double, hostTime: Double) {
        guard recording, rate > 0 else { return }
        #if DEBUG
        if bufferSaid?.frames != samples.count || bufferSaid?.rate != rate {
            bufferSaid = (samples.count, rate)
            print("mic: tap \(samples.count) frames at \(Int(rate)) Hz")
        }
        #endif
        var mono = samples
        if rate != Double(MicrophoneCodec.sampleRate) {
            guard let converted = convert(samples, rate: rate) else { return }
            mono = converted
        }
        hear(mono, hostTime: hostTime)
    }

    private func convert(_ samples: [Float], rate: Double) -> [Float]? {
        if converter == nil || converterRate != rate {
            guard let from = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: rate, channels: 1, interleaved: false) else { return nil }
            converter = AVAudioConverter(from: from, to: target)
            converterRate = rate
        }
        guard let converter, let input = AVAudioPCMBuffer(pcmFormat: converter.inputFormat, frameCapacity: AVAudioFrameCount(samples.count)) else { return nil }
        input.frameLength = AVAudioFrameCount(samples.count)
        samples.withUnsafeBufferPointer { input.floatChannelData![0].update(from: $0.baseAddress!, count: samples.count) }
        let capacity = AVAudioFrameCount((Double(samples.count) * target.sampleRate / rate).rounded(.up)) + 64
        guard let output = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: capacity) else { return nil }
        var given = false
        var error: NSError?
        let status = converter.convert(to: output, error: &error) { _, outStatus in
            if given { outStatus.pointee = .noDataNow; return nil }
            given = true
            outStatus.pointee = .haveData
            return input
        }
        guard status != .error, let ch = output.floatChannelData, output.frameLength > 0 else { return nil }
        return Array(UnsafeBufferPointer(start: ch[0], count: Int(output.frameLength)))
    }

    // MARK: The test tone (the simulator, and DEBUG's -SillMicSource tone)

    /// A capture buffer's 100 ms at a time, as the tap gives them, generated as the clock goes: 440 Hz at
    /// −30 dBFS and a 4 ms 2 kHz click at −6 dBFS on each whole second of the wall clock, as the host's test tone
    /// is (Sources/SillHost/TestTone.swift), so a test host's file sink shows each click at its stamp.
    private func startTone() {
        toneHost = CACurrentMediaTime()
        toneFrame = 0
        toneWallOffset = wallClock() - toneHost
        let t = DispatchSource.makeTimerSource(queue: queue)
        t.schedule(deadline: .now() + 0.1, repeating: 0.1, leeway: .milliseconds(2))
        t.setEventHandler { [weak self] in self?.toneTick() }
        t.resume()
        toneTimer = t
    }

    private func toneTick() {
        let chunk = 4_800
        let now = CACurrentMediaTime()
        while recording, toneHost + Double(toneFrame + chunk) / 48_000 <= now {
            let start = toneHost + Double(toneFrame) / 48_000
            let samples = Self.tone(frames: chunk, wallStart: start + toneWallOffset)
            toneFrame += chunk
            hear(samples, hostTime: start)
        }
    }

    /// `frames` of the tone from wall-clock time `wallStart`.
    static func tone(frames: Int, wallStart: Double) -> [Float] {
        let rate = 48_000.0
        let tone = pow(10, -30.0 / 20), click = pow(10, -6.0 / 20)
        let clickFrames = 0.004 * rate
        var out = [Float](repeating: 0, count: frames)
        for i in 0..<frames {
            let wall = wallStart + Double(i) / rate
            let within = wall - wall.rounded(.down)
            var v = tone * sin(2 * .pi * 440 * within)
            let into = within * rate
            if into < clickFrames {
                v += click * (0.5 - 0.5 * cos(2 * .pi * into / clickFrames)) * sin(2 * .pi * 2_000 * into / rate)
            }
            out[i] = Float(v)
        }
        return out
    }
}
