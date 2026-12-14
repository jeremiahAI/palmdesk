import AppKit
@_spi(iOSApp) import SillClientCore
import StreamProtocol

/// A drawing tablet's pen in the stream window (TabletPen): a Wacom-style tablet or Sidecar's Apple
/// Pencil, whose mouse events carry subtype tabletPoint with a pressure and a tilt. Under Stream › Pen
/// Pressure and Tilt, with a host that takes a pen, its strokes go as the phones' Pencil does (kind 45);
/// else, and for the eraser end and the barrel button, as the mouse, as before.
extension StreamView {
    /// Stream › Pen Pressure and Tilt, this Mac's own (`PencilSettings.pressureKey`, off unless turned on).
    static var penPressureOn: Bool { UserDefaults.standard.bool(forKey: PencilSettings.pressureKey) }
    /// A stroke that begins now goes as a pen's.
    var penMode: Bool {
        PenStrokes.penMode(switchOn: Self.penPressureOn, connected: client.state.connected,
                           hostPencil: client.state.hostPencil, generation: PenInput.generation)
    }

    /// A left-button or move event: true when the pen took it (sent as kind 45, or dropped as stale), false
    /// when it goes on as the mouse.
    func penMouse(_ event: NSEvent, _ action: PointerAction) -> Bool {
        guard !stopped, videoSize.width > 0 else { return false }
        if event.subtype == .tabletProximity, event.type == .mouseMoved {
            // A proximity carried in a mouse event (as Sidecar's comes), at the same place: it says which end is
            // near, as tabletProximity does; the pen's hover follows.
            penProximity(event)
            return penMode && !pen.eraser
        }
        guard event.subtype == .tabletPoint else { return false }
        let route: TabletPen.Route
        switch (event.type, action) {
        case (.mouseMoved, _):
            guard let r = penReading(event, clamp: false, pressure: nil) else {
                // Off the picture: a host told of the pen hears it left; the event goes on as the mouse.
                pen.away().forEach(client.sendPen)
                return pen.stroke == .pen || pen.cancelled
            }
            route = pen.hover(r, penMode: penMode)
        case (.leftMouseDown, _):
            guard let r = penReading(event, clamp: false, pressure: event.pressure) else { return pen.stroke == .pen }
            route = pen.down(r, penMode: penMode)
        case (.leftMouseDragged, _):
            guard let r = penReading(event, clamp: true, pressure: event.pressure) else { return pen.stroke == .pen }
            route = pen.drag([r])
        case (.leftMouseUp, _):
            guard let r = penReading(event, clamp: true, pressure: nil) else { return pen.stroke == .pen }
            route = pen.up(r)
        default:
            // The barrel button (a right or other button) while a pen stroke is down, or the rest of one taken
            // away: nothing, so no mouse event lands in the middle of the host's pen stroke.
            return pen.stroke == .pen || pen.cancelled
        }
        // AppKit merges a run of drags into one event, which would drop a fast stroke's samples: none merged
        // while a pen stroke is down.
        NSEvent.isMouseCoalescingEnabled = pen.stroke != .pen
        guard case .pen(let messages) = route else { return false }
        if event.type == .leftMouseDown { window?.makeFirstResponder(self) }
        messages.forEach(client.sendPen)
        // A zoomed picture follows the pen as it does the mouse.
        localMouse = convert(event.locationInWindow, from: nil)
        if zoom.zoomed { followHost = false; startFollowing() }
        return true
    }

    /// The pen came into range or left it (`tabletProximity`, or AppKit's own call for it).
    func penProximity(_ event: NSEvent) {
        pen.proximity(entering: event.isEnteringProximity, eraser: event.pointingDeviceType == .eraser).forEach(client.sendPen)
    }

    /// The window lost focus, the source changed or the view stops: a pen stroke under way is cancelled and
    /// the host hears the pen left.
    func penGone() {
        pen.gone().forEach(client.sendPen)
        NSEvent.isMouseCoalescingEnabled = true
    }

    private func penReading(_ event: NSEvent, clamp: Bool, pressure: Float?) -> PenStrokes.Reading? {
        guard let p = ViewerGeometry.fraction(convert(event.locationInWindow, from: nil), rect: pictureRect, clamp: clamp) else { return nil }
        return TabletPen.reading(x: p.x, y: p.y, pressure: pressure.map(Double.init),
                                 tiltX: Double(event.tilt.x), tiltY: Double(event.tilt.y), time: event.timestamp)
    }
}

extension StreamView {
    /// TEST ONLY (`-SillViewerAfter '<s> pen'`): a stroke as a tablet draws it, across the picture's middle,
    /// one event every 20 ms: the pen comes into range, hovers, lands at pressure 0.2, drags right as the
    /// pressure rises to 1 and the tilt turns from right to toward the user, lifts, and leaves. Each event is the
    /// window's own mouse event with a tablet point's fields (the ones a Wacom driver and Sidecar set) on its
    /// CGEvent, read back as the NSEvent AppKit would deliver and handed to this view's own handler. `eraser`: the eraser end, which goes as
    /// the mouse. Prints each event as AppKit reads it.
    func testPenStroke(eraser: Bool) {
        guard let window else { print("pen: no stream window"); return }
        let rect = pictureRect
        func event(_ type: NSEvent.EventType, x: Double, pressure: Double, tilt: CGPoint, buttons: Int64) -> NSEvent? {
            // The window's own event first (a CGEvent alone comes back with no window, its location the
            // screen's), then a tablet point's fields on it.
            let inWindow = convert(CGPoint(x: rect.minX + x * rect.width, y: rect.midY), to: nil)
            guard let mouse = NSEvent.mouseEvent(with: type, location: inWindow, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                 windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1,
                                                 pressure: Float(pressure)),
                  let cg = mouse.cgEvent else { return nil }
            cg.setIntegerValueField(.mouseEventSubtype, value: Int64(CGEventMouseSubtype.tabletPoint.rawValue))
            cg.setDoubleValueField(.mouseEventPressure, value: pressure)
            cg.setDoubleValueField(.tabletEventPointPressure, value: pressure)
            cg.setDoubleValueField(.tabletEventTiltX, value: tilt.x)
            cg.setDoubleValueField(.tabletEventTiltY, value: tilt.y)
            cg.setIntegerValueField(.tabletEventPointButtons, value: buttons)
            cg.setIntegerValueField(.tabletEventDeviceID, value: 0x7E57)
            return NSEvent(cgEvent: cg)
        }
        func proximity(_ entering: Bool) -> NSEvent? {
            guard let cg = CGEvent(source: nil) else { return nil }
            cg.type = .tabletProximity
            cg.setIntegerValueField(.tabletProximityEventDeviceID, value: 0x7E57)
            cg.setIntegerValueField(.tabletProximityEventPointerID, value: 1)
            cg.setIntegerValueField(.tabletProximityEventCapabilityMask, value: 0x0001 | 0x0080 | 0x0100 | 0x0400)
            cg.setIntegerValueField(.tabletProximityEventPointerType, value: eraser ? 3 : 1)
            cg.setIntegerValueField(.tabletProximityEventEnterProximity, value: entering ? 1 : 0)
            return NSEvent(cgEvent: cg)
        }
        var steps: [() -> NSEvent?] = [{ proximity(true) },
                                       { event(.mouseMoved, x: 0.3, pressure: 0, tilt: CGPoint(x: 0.5, y: 0), buttons: 0) },
                                       { event(.leftMouseDown, x: 0.3, pressure: 0.2, tilt: CGPoint(x: 0.5, y: 0), buttons: 1) }]
        for i in 1...10 {
            let f = Double(i) / 10
            steps.append { event(.leftMouseDragged, x: 0.3 + 0.4 * f, pressure: 0.2 + 0.8 * f,
                                 tilt: CGPoint(x: 0.5 * cos(f * .pi / 2), y: -0.5 * sin(f * .pi / 2)), buttons: 1) }
        }
        steps.append { event(.leftMouseUp, x: 0.7, pressure: 0, tilt: CGPoint(x: 0, y: -0.5), buttons: 0) }
        steps.append { proximity(false) }
        for (i, step) in steps.enumerated() {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.02 * Double(i)) { [weak self] in
                guard let self, let e = step() else { print("pen: no event"); return }
                if e.type == .tabletProximity {
                    print("pen: proximity \(e.isEnteringProximity ? "enters" : "leaves") (\(e.pointingDeviceType == .eraser ? "eraser" : "pen"))")
                    self.tabletProximity(with: e); return
                }
                let p = self.convert(e.locationInWindow, from: nil)
                print(String(format: "pen: %@ subtype %d at %.0f,%.0f pressure %.3f tilt %.2f,%.2f", "\(e.type)", e.subtype.rawValue,
                             p.x, p.y, e.pressure, e.tilt.x, e.tilt.y))
                switch e.type {
                case .mouseMoved: self.mouseMoved(with: e)
                case .leftMouseDown: self.mouseDown(with: e)
                case .leftMouseDragged: self.mouseDragged(with: e)
                case .leftMouseUp: self.mouseUp(with: e)
                default: break
                }
            }
        }
    }
}
