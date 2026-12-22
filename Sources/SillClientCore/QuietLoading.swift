import Foundation

public struct QuietLoading: Equatable {
    public enum Wait: Equatable {
        case firstPicture, reconnect, window, desktop, viewport, launch, panel
        public var delay: Double {
            switch self {
            case .firstPicture: return 0
            case .reconnect: return 0.4
            default: return 0.3
            }
        }
        var timeout: Double? {
            switch self {
            case .window, .desktop, .launch: return 4
            case .viewport: return 3
            default: return nil
            }
        }
    }

    public private(set) var wait: Wait?
    public private(set) var started = 0.0
    public private(set) var indicator: Wait?
    public private(set) var shownAt: Double?
    public private(set) var fading = false
    public private(set) var pictureKind: Wait?

    public init() {}

    public mutating func begin(_ kind: Wait, now: Double) {
        guard wait != kind || kind == .window || kind == .viewport || kind == .launch || kind == .desktop else { return }
        wait = kind
        pictureKind = kind
        started = now
        fading = false
        tick(now: now)
    }

    public mutating func displayed(now: Double) {
        wait = nil
        fading = true
        tick(now: now)
    }

    public mutating func finishFade() { fading = false; pictureKind = nil }

    public mutating func tick(now: Double) {
        if let kind = wait, let timeout = kind.timeout, now >= started + timeout { wait = nil }
        if indicator != wait, let shownAt, now >= shownAt + 0.5 {
            indicator = nil
            self.shownAt = nil
        }
        if let kind = wait, indicator == nil, now >= started + kind.delay {
            indicator = kind
            shownAt = now
        }
    }

    public var nextTick: Double? {
        if let kind = wait {
            let show = indicator == nil ? started + kind.delay : nil
            let hide = indicator != kind ? shownAt.map { $0 + 0.5 } : nil
            let timeout = kind.timeout.map { started + $0 }
            return [show, hide, timeout].compactMap { $0 }.min()
        }
        return shownAt.map { $0 + 0.5 }
    }
}

/// The last picture copied of each Mac's stream, to stand in while the next one comes. A copy is kept only
/// until the stream shows again: from then on it is older than the screen, and at the next stall it would
/// cover the last frame with a window from minutes before.
struct QuietPictures<Picture> {
    private var kept: [String: Picture] = [:]

    subscript(mac: String?) -> Picture? { mac.flatMap { kept[$0] } }

    mutating func took(_ picture: Picture, of mac: String) { kept[mac] = picture }

    /// The stream itself is what the person sees again.
    mutating func live(_ mac: String?) { if let mac { kept[mac] = nil } }

    /// What covers the screen as the picture is interrupted. `fresh`: the copy made at that moment. `current`:
    /// what covers it now, which stays only while `waiting`: one that was fading out is older than the screen.
    /// Nil leaves the layer's own last frame in view.
    static func atInterruption(current: Picture?, fresh: Picture?, waiting: Bool) -> Picture? {
        waiting ? current ?? fresh : fresh
    }
}
