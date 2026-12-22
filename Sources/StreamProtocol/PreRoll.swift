import Foundation

extension MicrophonePolicy {
    /// The last second the device heard while its Mic is on and nothing on the Mac listens yet. An app opens the
    /// microphone a moment before, or a moment after, the person starts to speak, and the Mac's word takes a
    /// while to arrive: what was said meanwhile goes first, so the first word is heard. In memory only, 48 kHz mono.
    /// Not locked: one queue's.
    public struct PreRoll: Sendable {
        /// Two buffers further apart than this do not follow each other: what came before is no use.
        static let gap = 0.05
        private static let rate = Double(MicrophoneCodec.sampleRate)
        private let most: Int
        private var samples: [Float] = []
        /// When the sample after the last one is due.
        private var end = 0.0

        public init(seconds: Double = 1.0) { most = Int((seconds * Self.rate).rounded()) }

        /// One buffer, from host time `hostTime` (seconds).
        public mutating func push(_ mono: [Float], hostTime: Double) {
            guard !mono.isEmpty, hostTime.isFinite else { return }
            if abs(hostTime - end) > Self.gap { samples.removeAll(keepingCapacity: true) }
            samples.append(contentsOf: mono)
            if samples.count > most { samples.removeFirst(samples.count - most) }
            end = hostTime + Double(mono.count) / Self.rate
        }

        /// The newest `seconds` of it, with the host time of the first; nil when nothing is kept. It is taken once.
        public mutating func drain(last seconds: Double = 0.6) -> (samples: [Float], hostTime: Double)? {
            defer { clear() }
            let taken = Array(samples.suffix(max(0, Int((seconds * Self.rate).rounded()))))
            return taken.isEmpty ? nil : (taken, end - Double(taken.count) / Self.rate)
        }

        public mutating func clear() { samples.removeAll(keepingCapacity: true) }
    }

    /// How many messages may wait for the connection when one is sent (`maxUnsentMessages`); nil: any. What was
    /// kept goes whole, since it is sent at once and is what the first word is in; live sound is skipped past it.
    public static func unsentAtMost(kept: Bool) -> Int? { kept ? nil : maxUnsentMessages }
}
