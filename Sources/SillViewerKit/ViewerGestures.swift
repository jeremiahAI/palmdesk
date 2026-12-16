import AppKit
@_spi(iOSApp) import SillClientCore
import StreamProtocol

/// Gestures to the host from the Mac viewer: the Gestures menu (Stream › Gestures and the toolbar's pull-down) and
/// three- and four-finger strokes on this Mac's trackpad. Both send kind 28 as a phone's glass does
/// (SillClient.sendGesture). The Mission Control and Launchpad keys go the same way from StreamView.keyboard.
///
/// macOS keeps the strokes it uses itself (System Settings › Trackpad › More Gestures): it takes their touches
/// from the view, which cancels them, so such a stroke decides nothing here and the viewer Mac does the action.
/// No public API takes them away from macOS; the menu is the way that always works.
enum ViewerGestures {
    /// This Mac's switch for its trackpad's strokes (Stream › Gestures › Send Trackpad Gestures): on unless turned off.
    /// The menu and the keys don't follow it. Never sent to the host.
    static let trackpadKey = "Palmdesk.viewerTrackpadGestures"
    static var trackpadOn: Bool {
        get { UserDefaults.standard.object(forKey: trackpadKey) == nil || UserDefaults.standard.bool(forKey: trackpadKey) }
        set { UserDefaults.standard.set(newValue, forKey: trackpadKey) }
    }
    static let trackpadHelp = "Three- and four-finger strokes macOS uses for itself stay on this Mac. To send them, give them the other finger count in System Settings \u{203A} Trackpad \u{203A} More Gestures."

    /// The Gestures menu for `client`'s host, filled as it opens: its six actions (TrackpadGestures.menu), then the
    /// trackpad's switch. Greyed out unless the host takes gestures.
    @MainActor
    static func fill(_ menu: NSMenu, client: SillClient?) {
        menu.removeAllItems()
        menu.autoenablesItems = false
        let state = client?.state
        let enabled = TrackpadGestures.menuEnabled(connected: state?.connected ?? false, hostGestures: state?.hostGestures,
                                                   generation: TrackpadGesture.generation)
        for entry in TrackpadGestures.menu(hostOS: state?.hostOS ?? "macos") {
            let item = NSMenuItem(title: entry.title, action: #selector(Target.send(_:)), keyEquivalent: "")
            item.target = Target.shared
            item.representedObject = Choice(client: client, gesture: entry.gesture, fingers: entry.fingers)
            item.isEnabled = enabled
            menu.addItem(item)
        }
        if !enabled {
            let why = NSMenuItem(title: state?.connected == true ? "This host takes no gestures" : "Not Connected", action: nil, keyEquivalent: "")
            why.isEnabled = false
            menu.addItem(why)
        }
        menu.addItem(.separator())
        let trackpad = NSMenuItem(title: "Send Trackpad Gestures", action: #selector(Target.toggleTrackpad(_:)), keyEquivalent: "")
        trackpad.target = Target.shared
        trackpad.state = trackpadOn ? .on : .off
        trackpad.toolTip = trackpadHelp
        menu.addItem(trackpad)
    }

    private final class Choice: NSObject {
        weak var client: SillClient?
        let gesture: TrackpadGestures.Gesture
        let fingers: Int
        init(client: SillClient?, gesture: TrackpadGestures.Gesture, fingers: Int) {
            self.client = client; self.gesture = gesture; self.fingers = fingers
        }
    }

    @MainActor
    private final class Target: NSObject {
        static let shared = Target()
        @objc func send(_ sender: NSMenuItem) {
            guard let choice = sender.representedObject as? Choice else { return }
            choice.client?.sendGesture(choice.gesture, fingers: choice.fingers)
        }
        @objc func toggleTrackpad(_ sender: NSMenuItem) { trackpadOn.toggle() }
    }
}

/// This Mac's trackpad as the phones' glass: its indirect touches (NSTouch) fed to the phones' recognizer
/// (TrackpadGestures), in the trackpad's own points with y down, as a surface on the glass measures them.
struct TrackpadCapture {
    private(set) var recognizer = TrackpadGestures()
    private var ids: [NSObject: Int] = [:]
    private var nextID = 0
    /// A silent stroke's fingers are still on the trackpad (TrackpadGestures.silent): the view sends no scroll for
    /// them. Once they lift, a mouse's wheel scrolls again; the cut scroll's momentum is the view's to drop.
    var holdsScroll: Bool { recognizer.silent && !ids.isEmpty }

    enum Phase { case began, moved, ended, cancelled }

    /// One touch of `event`'s, as the recognizer takes it. `holding`: a mouse button is down (three-finger drag).
    mutating func touch(_ id: Int, _ phase: Phase, at point: CGPoint, time: TimeInterval, holding: Bool) -> TrackpadGestures.Output {
        switch phase {
        case .began: return recognizer.down(id, at: point, time: time, holding: holding)
        case .moved: recognizer.moved(id, to: point, time: time); return .none
        case .ended: return recognizer.up(id, at: point, time: time)
        case .cancelled: recognizer.cancelled(id); return .none
        }
    }

    /// Every touch of `event` that changed, in order (began, moved, ended, cancelled), and what each decided.
    mutating func feed(_ event: NSEvent, in view: NSView) -> [TrackpadGestures.Output] {
        var outputs: [TrackpadGestures.Output] = []
        let holding = NSEvent.pressedMouseButtons != 0
        let groups: [(NSTouch.Phase, Phase)] = [(.began, .began), (.moved, .moved), (.ended, .ended), (.cancelled, .cancelled)]
        for (mask, phase) in groups {
            // Sorted by id, so the same touches give the same outputs (a Set has no order).
            let touches = event.touches(matching: mask, in: view).map { (id: id(for: $0, phase: phase), touch: $0) }.sorted { $0.id < $1.id }
            for (id, touch) in touches {
                let output = self.touch(id, phase, at: Self.point(touch), time: event.timestamp, holding: holding)
                if output != .none { outputs.append(output) }
                if phase == .ended || phase == .cancelled { ids[touch.identity as! NSObject] = nil }
            }
        }
        // A touch this view saw begin but no longer touching, whose end went elsewhere: cancelled, so it never holds
        // the stroke open (and the scroll silent) for good.
        let touching = Set(event.touches(matching: .touching, in: view).map { $0.identity as! NSObject })
        for (key, id) in ids where !touching.contains(key) {
            recognizer.cancelled(id)
            ids[key] = nil
        }
        return outputs
    }

    /// A mouse button went down during the stroke (three-finger drag): its touches decide nothing.
    mutating func abandon() {
        for id in ids.values { recognizer.cancelled(id) }
    }

    private mutating func id(for touch: NSTouch, phase: Phase) -> Int {
        let key = touch.identity as! NSObject
        if let id = ids[key] { return id }
        nextID += 1
        ids[key] = nextID
        return nextID
    }

    /// Where a touch is on the trackpad, in its points from its top left (normalizedPosition has y up).
    static func point(_ touch: NSTouch) -> CGPoint {
        let size = touch.deviceSize.width > 0 ? touch.deviceSize : CGSize(width: 400, height: 260)
        return CGPoint(x: touch.normalizedPosition.x * size.width, y: (1 - touch.normalizedPosition.y) * size.height)
    }

    /// TEST ONLY (the harness's `stroke` step): a three-finger stroke for `gesture` (four for pinch and spread),
    /// as a trackpad's touches would come, fed through the recognizer like real ones. Returns what it decided.
    mutating func replay(_ gesture: TrackpadGestures.Gesture, start: TimeInterval) -> [TrackpadGestures.Output] {
        let center = CGPoint(x: 200, y: 130)
        let starts: [CGPoint]
        let ends: [CGPoint]
        switch gesture {
        case .pinch, .spread:
            let out: CGFloat = gesture == .pinch ? 90 : 30, inn: CGFloat = gesture == .pinch ? 30 : 90
            let angles: [CGFloat] = [0.5 * .pi, 1.2 * .pi, 1.8 * .pi, 1.0 * .pi]
            starts = angles.map { CGPoint(x: center.x + out * cos($0), y: center.y + out * sin($0)) }
            ends = angles.map { CGPoint(x: center.x + inn * cos($0), y: center.y + inn * sin($0)) }
        default:
            let d = gesture.direction!
            starts = [-30, 0, 30].map { CGPoint(x: center.x + $0, y: center.y + $0 / 3) }
            ends = starts.map { CGPoint(x: $0.x + d.dx * 90, y: $0.y + d.dy * 90) }
        }
        var outputs: [TrackpadGestures.Output] = []
        let base = 10_000 + nextID
        nextID += starts.count
        func note(_ o: TrackpadGestures.Output) { if o != .none { outputs.append(o) } }
        var t = start
        for (i, p) in starts.enumerated() { note(touch(base + i, .began, at: p, time: t, holding: false)); t += 0.01 }
        for step in 1...10 {
            t += 0.016
            let f = CGFloat(step) / 10
            for i in starts.indices {
                let p = CGPoint(x: starts[i].x + (ends[i].x - starts[i].x) * f, y: starts[i].y + (ends[i].y - starts[i].y) * f)
                _ = touch(base + i, .moved, at: p, time: t, holding: false)
            }
        }
        for i in starts.indices { t += 0.01; note(touch(base + i, .ended, at: ends[i], time: t, holding: false)) }
        return outputs
    }
}
