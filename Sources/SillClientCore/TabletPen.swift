import Foundation
import StreamProtocol

/// A desktop viewer's tablet pen as the phones' Pencil (kind 45): a Wacom-style tablet or Sidecar's Apple
/// Pencil on the Mac viewer, whose events AppKit gives as mouse events of subtype tabletPoint with a
/// pressure and a tilt, and proximity events as it comes and goes. Pure: the stream view hands it each
/// event's reading and sends what it says; a stroke it does not take goes as the mouse, as before it.
///
/// A stroke goes as a pen when this viewer's Pen Pressure and Tilt is on and the host's window list
/// says it takes one (`PenStrokes.penMode`), fixed as the tip lands, so its up goes the way its down did.
/// The eraser end goes as the mouse: the wire has no eraser.
@_spi(iOSApp) public struct TabletPen: Equatable {
    public init() {}

    /// How an event goes.
    public enum Route: Equatable {
        /// As these pen messages (none: nothing to send).
        case pen([PenInput])
        /// As the mouse (kind 8), the way it went before.
        case mouse
    }

    /// A tip down, in this mode: nil between strokes.
    public private(set) var stroke: PenStrokes.Mode?
    /// When the stroke's tip landed (seconds, the event clock): its samples' times count from it.
    public private(set) var strokeBegan: Double?
    /// The host was sent a pen message since the last leave: it has the pen in range.
    public private(set) var told = false
    /// The proximity event said the eraser end is the one near the tablet.
    public private(set) var eraser = false
    /// A proximity event said which end is near: until one has, a tablet point's end is unknown, and it
    /// goes as the mouse (an eraser must never draw).
    public private(set) var inRange = false
    /// A pen stroke taken away while its tip was down (`gone`): the rest of it, to its up, says nothing.
    public private(set) var cancelled = false

    // MARK: Readings

    /// A tablet's tilt as the wire's angles. The tilt is macOS's (−1…1 on each axis, x toward +x of the
    /// frame, y positive away from the user), as the Mac host writes it from them (PenTablet.tilt: x =
    /// sin θ · cos az, y = −sin θ · sin az, θ the lean from upright), so this is that map backwards: the
    /// lean is the tilt's length, the azimuth its direction with y turned back. Upright (0, 0) is an
    /// altitude of π/2 and no azimuth to speak of: 0. Not finite: no angles.
    public static func angles(tiltX: Double, tiltY: Double) -> (altitude: Double, azimuth: Double)? {
        guard tiltX.isFinite, tiltY.isFinite else { return nil }
        let lean = min((tiltX * tiltX + tiltY * tiltY).squareRoot(), 1)
        let azimuth = lean == 0 ? 0 : atan2(-tiltY, tiltX)
        return (.pi / 2 - asin(lean), azimuth)
    }

    /// One event as a reading: where in the frame (fractions), its pressure (0…1; nil for a hover), its
    /// tilt, and when (seconds).
    public static func reading(x: Double, y: Double, pressure: Double?, tiltX: Double, tiltY: Double,
                               time: Double) -> PenStrokes.Reading {
        let angles = angles(tiltX: tiltX, tiltY: tiltY)
        return PenStrokes.Reading(x: x, y: y, pressure: pressure.map { $0.isFinite ? min(max($0, 0), 1) : 0 },
                                  altitude: angles?.altitude, azimuth: angles?.azimuth, time: time)
    }

    // MARK: Events

    /// The pen came into range (`entering`) or left it; `eraser` when it is the eraser end. Leaving tells
    /// the host the pen left (a stroke under way is cancelled first).
    public mutating func proximity(entering: Bool, eraser: Bool) -> [PenInput] {
        if entering {
            self.eraser = eraser
            inRange = true
            cancelled = false   // a pen coming back into range starts over
            return []
        }
        self.eraser = false
        inRange = false
        return gone()
    }

    /// The pen moved over the tablet, not touching. While a stroke is down it is stale and goes nowhere.
    public mutating func hover(_ reading: PenStrokes.Reading, penMode: Bool) -> Route {
        if stroke == .pen || cancelled { return .pen([]) }
        guard penMode, inRange, !eraser, stroke == nil else { return .mouse }
        told = true
        return .pen([PenStrokes.message(PenInput.hover, PenStrokes.Reading(x: reading.x, y: reading.y,
            altitude: reading.altitude, azimuth: reading.azimuth, time: reading.time))])
    }

    /// The tip landed. Its mode is the stroke's, to its up.
    public mutating func down(_ reading: PenStrokes.Reading, penMode: Bool) -> Route {
        if stroke == .pen { return .pen([]) }   // a second down without an up: the pen's own, already down
        cancelled = false
        let mode: PenStrokes.Mode = penMode && inRange && !eraser ? .pen : .mouse
        stroke = mode
        strokeBegan = reading.time
        guard mode == .pen else { return .mouse }
        told = true
        return .pen([PenStrokes.message(PenInput.down, reading)])
    }

    /// The tip moved on the tablet: readings oldest first (one event's, or a coalesced batch).
    public mutating func drag(_ readings: [PenStrokes.Reading]) -> Route {
        switch stroke {
        case .pen?: return .pen(PenStrokes.moves(readings, since: strokeBegan))
        case .mouse?: return .mouse
        case nil: return cancelled ? .pen([]) : .mouse
        }
    }

    /// The tip lifted.
    public mutating func up(_ reading: PenStrokes.Reading) -> Route {
        let mode = stroke
        let began = strokeBegan
        stroke = nil
        strokeBegan = nil
        if cancelled { cancelled = false; return .pen([]) }
        guard mode == .pen else { return .mouse }
        var lifted = reading
        lifted.pressure = nil
        return .pen([PenStrokes.message(PenInput.up, lifted, since: began)])
    }

    /// The stroke was taken away (the window lost focus, the source changed) or the view is going: a
    /// pen stroke under way is cancelled, and a host told of the pen hears it left. A mouse stroke
    /// is the mouse's to end.
    public mutating func gone() -> [PenInput] {
        var out: [PenInput] = []
        if stroke == .pen { out.append(PenInput(phase: PenInput.cancel)) }
        if stroke == .pen || told { out.append(PenInput(phase: PenInput.leave)) }
        if stroke == .pen { stroke = nil; strokeBegan = nil; cancelled = true }
        told = false
        return out
    }

    /// A hover away from the picture (the letterbox, the toolbar, outside the window): a host told of the pen
    /// hears it left, and the event goes on as the mouse.
    public mutating func away() -> [PenInput] {
        stroke == .pen ? [] : gone()
    }

    /// The switch's words (Stream › Pen Pressure and Tilt, and its footnote): why a pen is the mouse.
    public static let switchTitle = "Pen Pressure and Tilt"
    public static func footnote(on: Bool, hostPencil: Int?, host: String) -> String {
        guard on else { return "A drawing tablet’s pen works as a mouse while this is off." }
        guard PencilSettings.macTakes(hostPencil) else { return "Update Palmstation or Sill on \(host) to use this." }
        return "A drawing tablet’s pen draws with pressure and tilt in apps that support it."
    }
}
