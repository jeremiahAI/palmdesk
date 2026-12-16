import AppKit
import CoreMedia
@_spi(iOSApp) import SillClientCore

/// Each device tile's picture: the host's screen at the end of the last session, as phones and tablets keep
/// it (issue #116, ConnectionList's "The tile's picture"). Decoded from the session's last keyframe, at most
/// `ConnectionList.previewPoints` × `previewScale` pixels wide, kept as `<id>.jpg` in this app's caches (a
/// cache: losing it costs a tile its picture until the next session ends). A picture that decodes black
/// never replaces one (`ConnectionList.looksBlack`). A tile without one keeps its colour and symbol.
@MainActor final class TilePictures: ObservableObject {
    static let shared = TilePictures()

    /// Bumped when a picture is kept, so tiles draw again; the cache below is filled while they draw, so it
    /// is not published itself.
    @Published private(set) var revision = 0
    private var images: [String: NSImage] = [:]
    private var missing: Set<String> = []

    private static var directory: URL? {
        FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first?
            .appendingPathComponent(Bundle.main.bundleIdentifier ?? "Palmdesk", isDirectory: true)
            .appendingPathComponent("TilePictures", isDirectory: true)
    }

    /// The device's kept picture, read from its file the first time it is asked for.
    func image(for id: String) -> NSImage? {
        if let image = images[id] { return image }
        guard !missing.contains(id), let dir = Self.directory, let name = ConnectionList.previewFileName(for: id),
              let image = NSImage(contentsOf: dir.appendingPathComponent(name)) else { missing.insert(id); return nil }
        images[id] = image
        return image
    }

    /// Forget: the device's picture goes, file and all.
    func forget(_ id: String) {
        images[id] = nil
        missing.insert(id)
        guard let dir = Self.directory, let name = ConnectionList.previewFileName(for: id) else { return }
        try? FileManager.default.removeItem(at: dir.appendingPathComponent(name))
    }

    /// The session's last keyframe decoded and kept as the device's picture. Nothing when it does not decode
    /// or comes out black: the old picture stays.
    func keep(_ keyframe: CMSampleBuffer, for ids: Set<String>) {
        guard !ids.isEmpty, let full = VideoDecoder.picture(of: keyframe),
              let size = ConnectionList.previewPixels(video: CGSize(width: full.width, height: full.height)),
              let context = CGContext(data: nil, width: size.width, height: size.height, bitsPerComponent: 8, bytesPerRow: 0,
                                      space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                      bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) else { return }
        context.interpolationQuality = .high
        context.draw(full, in: CGRect(x: 0, y: 0, width: size.width, height: size.height))
        guard let data = context.data,
              !ConnectionList.looksBlack(UnsafeRawBufferPointer(start: data, count: context.bytesPerRow * size.height),
                                         width: size.width, height: size.height, bytesPerRow: context.bytesPerRow),
              let small = context.makeImage() else { return }
        let image = NSImage(cgImage: small, size: NSSize(width: CGFloat(size.width) / ConnectionList.previewScale,
                                                         height: CGFloat(size.height) / ConnectionList.previewScale))
        let jpeg = NSBitmapImageRep(cgImage: small).representation(using: .jpeg, properties: [.compressionFactor: 0.72])
        if let dir = Self.directory, jpeg != nil {
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        }
        for id in ids {
            images[id] = image
            missing.remove(id)
            if let dir = Self.directory, let jpeg, let name = ConnectionList.previewFileName(for: id) {
                try? jpeg.write(to: dir.appendingPathComponent(name), options: .atomic)
            }
        }
        revision += 1
    }
}
