import AVFoundation
import VideoToolbox
import StreamProtocol
import SillClientCore

/// Both display-layer playback and the headless decoder consume the same HEVC samples.
package final class VideoDecoder {
    private(set) var format: CMVideoFormatDescription?
    private var previous: Data?
    private var waiting = true
    package struct Session {
        var decode: (CMSampleBuffer) -> (succeeded: Bool, image: CVPixelBuffer?)
        var invalidate: () -> Void
    }
    private var session: Session?
    private let makeSession: (CMVideoFormatDescription) -> Session?
    package convenience init() { self.init(makeSession: VideoDecoder.makeSession) }
    init(makeSession: @escaping (CMVideoFormatDescription) -> Session?) {
        self.makeSession = makeSession
    }
    private static func makeSession(_ format: CMVideoFormatDescription) -> Session? {
        var session: VTDecompressionSession?
        guard VTDecompressionSessionCreate(allocator: nil, formatDescription: format, decoderSpecification: nil,
            imageBufferAttributes: [kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_32BGRA] as CFDictionary,
            outputCallback: nil, decompressionSessionOut: &session) == noErr, let session else { return nil }
        return Session(decode: { sample in
            var decoded: CVPixelBuffer?
            let status = VTDecompressionSessionDecodeFrame(session, sampleBuffer: sample, flags: [], infoFlagsOut: nil) { status, _, image, _, _ in
                guard status == noErr else { return }
                decoded = image
            }
            VTDecompressionSessionWaitForAsynchronousFrames(session)
            return (status == noErr && decoded != nil, decoded)
        }, invalidate: { VTDecompressionSessionInvalidate(session) })
    }
    package var onPictureBack: (() -> Void)?
    package var onFailure: (() -> Void)?
    package var onSize: ((CGSize) -> Void)?
    package var onSample: ((CMSampleBuffer) -> Void)?
    package var onImage: ((CVPixelBuffer, Double) -> Void)?
    package var headless = false
    /// The last keyframe enqueued, with its format: what the device tile's picture is decoded from when
    /// the session ends (TilePictures). One sample, replaced at each keyframe.
    package private(set) var lastKeyframe: CMSampleBuffer?
    /// Told when a keyframe is enqueued (a picture waiting for a fresh one: StreamView.takePicture).
    package var onKeyframe: (() -> Void)?
    deinit { if let session { session.invalidate() } }
    package func apply(_ sets: ParameterSets) {
        guard sets.sets.count >= 3, sets.sets.allSatisfy({ !$0.isEmpty }), [1,2,4].contains(sets.nalUnitHeaderLength) else { interrupted(clearFormat: true); return }
        guard previous != sets.encoded() || (headless && session == nil) else { return }
        let buffers = sets.sets.map { data -> UnsafeMutablePointer<UInt8> in
            let p = UnsafeMutablePointer<UInt8>.allocate(capacity: max(1,data.count))
            data.copyBytes(to: p,count: data.count); return p
        }
        defer { buffers.forEach { $0.deallocate() } }
        var desc: CMVideoFormatDescription?
        guard CMVideoFormatDescriptionCreateFromHEVCParameterSets(allocator: nil, parameterSetCount: buffers.count,
            parameterSetPointers: buffers.map { UnsafePointer($0) }, parameterSetSizes: sets.sets.map(\.count),
            nalUnitHeaderLength: Int32(sets.nalUnitHeaderLength), extensions: nil, formatDescriptionOut: &desc) == noErr,
              let desc else { interrupted(clearFormat: true); return }
        previous = sets.encoded()
        applyFormat(desc)
    }
    /// `sample` (a keyframe) decoded on its own into a picture, or nil when it does not decode.
    package static func picture(of sample: CMSampleBuffer) -> CGImage? {
        guard let format = CMSampleBufferGetFormatDescription(sample), let session = makeSession(format) else { return nil }
        defer { session.invalidate() }
        let result = session.decode(sample)
        guard result.succeeded, let buffer = result.image else { return nil }
        var image: CGImage?
        VTCreateCGImageFromCVPixelBuffer(buffer, options: nil, imageOut: &image)
        return image
    }
    package func applyFormat(_ desc: CMVideoFormatDescription) {
        session?.invalidate(); session = nil
        format = desc; waiting = true
        onFailure?()
        let d = CMVideoFormatDescriptionGetDimensions(desc)
        onSize?(CGSize(width: Int(d.width),height: Int(d.height)))
    }
    package func blank() { waiting = true }
    package func interrupted(clearFormat: Bool = false) {
        waiting = true
        if clearFormat { session?.invalidate(); session = nil; format = nil; previous = nil }
        onFailure?()
    }
    package func enqueue(_ data: Data, keyframe: Bool) {
        guard !data.isEmpty else { interrupted(); return }
        guard let format else { interrupted(); return }
        guard !waiting || keyframe else { return }
        if headless, session == nil {
            session = makeSession(format)
            guard session != nil else { interrupted(); return }
        }
        waiting = false
        var block: CMBlockBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(allocator: nil,memoryBlock: nil,blockLength: data.count,
            blockAllocator: nil,customBlockSource: nil,offsetToData: 0,dataLength: data.count,flags: 0,blockBufferOut: &block) == noErr,
              let block else { interrupted(); return }
        let copied = data.withUnsafeBytes { bytes in
            CMBlockBufferReplaceDataBytes(with: bytes.baseAddress!,blockBuffer: block,offsetIntoDestination: 0,dataLength: data.count)
        }
        guard copied == noErr else { interrupted(); return }
        var size = data.count
        var timing = CMSampleTimingInfo(duration: .invalid,presentationTimeStamp: .zero,decodeTimeStamp: .invalid)
        var sample: CMSampleBuffer?
        guard CMSampleBufferCreateReady(allocator: nil,dataBuffer: block,formatDescription: format,sampleCount: 1,
            sampleTimingEntryCount: 1,sampleTimingArray: &timing,sampleSizeEntryCount: 1,sampleSizeArray: &size,sampleBufferOut: &sample) == noErr,
              let sample else { interrupted(); return }
        if let a = CMSampleBufferGetSampleAttachmentsArray(sample,createIfNecessary: true) as? [NSMutableDictionary] {
            a.first?[kCMSampleAttachmentKey_DisplayImmediately] = true
        }
        if keyframe { lastKeyframe = sample; onKeyframe?() }
        onSample?(sample)
        if !headless, keyframe, !waiting { onPictureBack?() }
        if headless, let session {
            let start = CACurrentMediaTime()
            let result = session.decode(sample)
            if result.succeeded, let image = result.image {
                if keyframe { onPictureBack?() }
                onImage?(image, (CACurrentMediaTime()-start)*1000)
            }
            if !result.succeeded {
                session.invalidate()
                self.session = nil
                interrupted()
            }
        }
    }
}
