import CoreGraphics
import Foundation

/// Full screen's controls handle (Android: ControlsHandlePolicy.kt, the same rules): a small see-through pill
/// on an edge of the hidden picture. Dragged to any edge it snaps there, remembered on this device; idle 3 s it
/// fades; a tap opens a row of Keyboard, Apps, Zoom, Exit Full Screen and Settings. Plain numbers, checked by
/// Tests/checks/controls-handle.
@_spi(iOSApp) public enum ControlsHandlePolicy {
    public enum Edge: String, CaseIterable, Sendable { case left, right, top, bottom
        public var isSide: Bool { self == .left || self == .right }
    }

    /// An edge, and how far along it the handle's centre sits: 0 at the top or left end, 1 at the other.
    public struct Spot: Equatable, Sendable {
        public var edge: Edge
        public var along: CGFloat
        public init(edge: Edge, along: CGFloat) { self.edge = edge; self.along = along }
    }

    public static let defaultSpot = Spot(edge: .right, along: 0.35)
    public static let fadeAfter: TimeInterval = 3
    public static let fadedOpacity = 0.3
    public static let shownOpacity = 0.85
    /// Show Controls Handle in Full Screen (Settings, beside Shake to Show Controls): on unless turned off.
    public static let switchKey = "Palmdesk.controlsHandle"
    /// Where this device keeps it.
    public static let spotKey = "Palmdesk.controlsHandleSpot"

    /// The edge nearest a handle dropped with its centre at `point` in a room of `size`, and how far along it.
    public static func snap(_ point: CGPoint, in size: CGSize) -> Spot {
        guard size.width > 0, size.height > 0 else { return defaultSpot }
        let distances: [(Edge, CGFloat)] = [(.left, point.x), (.right, size.width - point.x),
                                            (.top, point.y), (.bottom, size.height - point.y)]
        let edge = distances.min { $0.1 < $1.1 }!.0
        let along = edge.isSide ? point.y / size.height : point.x / size.width
        return Spot(edge: edge, along: min(1, max(0, along)))
    }

    /// The pill's size on `edge`: long along the edge, short across it.
    public static func size(_ edge: Edge, long: CGFloat, short: CGFloat) -> CGSize {
        edge.isSide ? CGSize(width: short, height: long) : CGSize(width: long, height: short)
    }

    /// The top-left of a `handle`-sized handle at `spot`: `margin` inside what the room keeps clear (the home
    /// indicator, the sensor housing), and along the edge as far as the room allows.
    public static func place(_ spot: Spot, room: CGSize, handle: CGSize, clear: FullScreenPolicy.Insets, margin: CGFloat) -> CGPoint {
        let minX = clear.left + margin, maxX = max(minX, room.width - clear.right - margin - handle.width)
        let minY = clear.top + margin, maxY = max(minY, room.height - clear.bottom - margin - handle.height)
        let x: CGFloat
        switch spot.edge {
        case .left: x = minX
        case .right: x = maxX
        default: x = min(maxX, max(minX, spot.along * room.width - handle.width / 2))
        }
        let y: CGFloat
        switch spot.edge {
        case .top: y = minY
        case .bottom: y = maxY
        default: y = min(maxY, max(minY, spot.along * room.height - handle.height / 2))
        }
        return CGPoint(x: x, y: y)
    }

    /// The top-left of the opened row beside the handle (`handle` its frame): into the room from the handle's
    /// edge, `gap` away, centred on it and kept inside the room's clear area.
    public static func rowPlace(_ edge: Edge, handle: CGRect, row: CGSize, room: CGSize,
                                clear: FullScreenPolicy.Insets, gap: CGFloat) -> CGPoint {
        let minX = clear.left + gap, maxX = max(minX, room.width - clear.right - gap - row.width)
        let minY = clear.top + gap, maxY = max(minY, room.height - clear.bottom - gap - row.height)
        let p: CGPoint
        switch edge {
        case .left: p = CGPoint(x: handle.maxX + gap, y: handle.midY - row.height / 2)
        case .right: p = CGPoint(x: handle.minX - gap - row.width, y: handle.midY - row.height / 2)
        case .top: p = CGPoint(x: handle.midX - row.width / 2, y: handle.maxY + gap)
        case .bottom: p = CGPoint(x: handle.midX - row.width / 2, y: handle.minY - gap - row.height)
        }
        return CGPoint(x: min(maxX, max(minX, p.x)), y: min(maxY, max(minY, p.y)))
    }

    /// Whether the handle is faded: idle for `fadeAfter`, and its row closed.
    public static func faded(idle: TimeInterval, open: Bool) -> Bool { !open && idle >= fadeAfter }

    /// Zoom's button: the picture's scale ("1×" when whole); a tap brings it back to 1×.
    public static func zoomLabel(_ scale: CGFloat) -> String {
        scale <= 1.001 ? "1×" : String(format: "%.1f×", locale: Locale(identifier: "en_US_POSIX"), Double(scale))
    }

    public static func encode(_ spot: Spot) -> String { "\(spot.edge.rawValue):\(Double(spot.along))" }

    public static func decode(_ text: String?) -> Spot {
        guard let parts = text?.split(separator: ":"), parts.count == 2,
              let edge = Edge(rawValue: String(parts[0])),
              let along = Double(parts[1]), along.isFinite else { return defaultSpot }
        return Spot(edge: edge, along: min(1, max(0, CGFloat(along))))
    }
}
