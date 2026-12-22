@_spi(iOSApp) import SillClientCore
import SwiftUI
import UIKit

// Full screen's glue (docs/full-screen-plan.md): the swipe in's recognizer on the window (RevealEdgePan.swift)
// and the pointer's dwell at the left edge, whether Sill's window covers the screen, the shake, the hint, and
// the hidden picture as one element for VoiceOver, Switch Control and Voice Control. The rules are
// FullScreenPolicy.swift's; StreamScreen owns the state (`chrome`) and PortraitStreamScreen draws its part.

// MARK: - The window's edges

/// A view with no size and no touch that puts full screen's recognizers on its window, as TouchWatcher puts
/// the tour's: the swipe in from the left edge and a hover that sees the iPad's pointer held at the left edge,
/// both only while the interface is hidden (`hidden`): while it shows, neither listens and no touch waits for
/// either. It also says whether the window covers the screen, as it joins a window and at every layout (a
/// Stage Manager window resized, Split View): FullScreenPolicy.offered.
struct FullScreenEdges: UIViewRepresentable {
    var hidden: Bool
    /// The swipe in: `.began`, `.changed` with the finger's travel, `.ended` or `.cancelled` with its travel
    /// and speed (points, points a second, rightward).
    var onReveal: (UIGestureRecognizer.State, CGFloat, CGFloat, CGFloat) -> Void
    /// The pointer stayed at the left edge (EdgeDwell).
    var onDwell: () -> Void
    /// The device was shaken while this window was key (UIKit hands a shake to the key window's responders).
    var onShake: () -> Void
    /// Whether the window covers the screen.
    var onCoverage: (Bool) -> Void
    /// The window's safe area, as it changes (the swipe in's preview lands where the shown layout will be,
    /// the status bar's room included).
    var onInsets: (UIEdgeInsets) -> Void = { _ in }

    func makeUIView(context: Context) -> Anchor { Anchor() }

    func updateUIView(_ anchor: Anchor, context: Context) {
        anchor.reveal.isEnabled = hidden
        anchor.hover.isEnabled = hidden
        anchor.dwellArmed = hidden
        anchor.onReveal = onReveal
        anchor.onDwell = onDwell
        anchor.onShake = onShake
        anchor.onCoverage = onCoverage
        anchor.onInsets = onInsets
        anchor.reportCoverage()
    }

    static func dismantleUIView(_ anchor: Anchor, coordinator: ()) { anchor.detach() }

    final class Anchor: UIView, UIGestureRecognizerDelegate {
        let reveal = RevealEdgePan(target: nil, action: nil)
        let hover = UIHoverGestureRecognizer(target: nil, action: nil)
        var dwellArmed = false {
            didSet {
                guard dwellArmed != oldValue, !dwellArmed else { return }
                dwell.ended()
                dwellCheck?.invalidate()
                dwellCheck = nil
            }
        }
        var onReveal: (UIGestureRecognizer.State, CGFloat, CGFloat, CGFloat) -> Void = { _, _, _, _ in }
        var onDwell: () -> Void = {}
        var onShake: () -> Void = {}
        var onCoverage: (Bool) -> Void = { _ in }
        var onInsets: (UIEdgeInsets) -> Void = { _ in }
        private var insets: UIEdgeInsets?
        private var shakes: NSObjectProtocol?
        private var dwell = EdgeDwell()
        private var dwellCheck: Timer?
        private var covers: Bool?
        private weak var host: UIWindow?

        init() {
            super.init(frame: .zero)
            isUserInteractionEnabled = false
            isAccessibilityElement = false
            reveal.addTarget(self, action: #selector(revealChanged))
            reveal.isEnabled = false
            hover.addTarget(self, action: #selector(hovered))
            hover.isEnabled = false
            hover.delegate = self
            // A shake reaches the window it was given to (UIWindow.motionEnded, below): this one's only.
            shakes = NotificationCenter.default.addObserver(forName: .sillDeviceShaken, object: nil, queue: .main) { [weak self] note in
                guard let self, let window = self.window, note.object as? UIWindow === window else { return }
                self.onShake()
            }
        }
        required init?(coder: NSCoder) { fatalError("not used") }
        deinit { if let shakes { NotificationCenter.default.removeObserver(shakes) } }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            guard let window else { detach(); return }
            reportCoverage()
            guard host !== window else { return }
            detach()
            window.addGestureRecognizer(reveal)
            window.addGestureRecognizer(hover)
            host = window
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            reportCoverage()
        }

        override func safeAreaInsetsDidChange() {
            super.safeAreaInsetsDidChange()
            reportCoverage()
        }

        func detach() {
            for recognizer in [reveal, hover] as [UIGestureRecognizer] { host?.removeGestureRecognizer(recognizer) }
            host = nil
            dwellCheck?.invalidate()
            dwellCheck = nil
        }

        /// Whether the window covers its screen, and its safe area, each said when it changes.
        func reportCoverage() {
            guard let window, let screen = window.windowScene?.screen else { return }
            if window.safeAreaInsets != insets {
                insets = window.safeAreaInsets
                let report = onInsets, now = window.safeAreaInsets
                DispatchQueue.main.async { report(now) }
            }
            let frame = window.convert(window.bounds, to: screen.coordinateSpace)
            let now = FullScreenPolicy.offered(window: frame, screen: screen.bounds)
            guard now != covers else { return }
            covers = now
            #if DEBUG
            // Each change, with the frames that made it: on the first build Noah's iPad brought the controls back
            // by itself three times, a narrower window each time (docs/full-screen-plan.md, "The window").
            print(String(format: "full screen: Palmdesk's window %@ the screen: the window %.0f×%.0f at %.0f,%.0f on a screen %.0f×%.0f",
                         now ? "fills" : "does not fill", frame.width, frame.height, frame.minX, frame.minY,
                         screen.bounds.width, screen.bounds.height))
            #endif
            let report = onCoverage
            DispatchQueue.main.async { report(now) }
        }

        @objc private func revealChanged() {
            let travel = reveal.translation(in: window).x
            let speed = reveal.velocity(in: window).x
            onReveal(reveal.state, travel, speed, window?.bounds.width ?? 0)
        }

        // The pointer at the left edge (EdgeDwell): hovering only, a Pencil never.
        @objc private func hovered() {
            guard dwellArmed, let window else { return }
            switch hover.state {
            case .began, .changed:
                let pencil = hover.zOffset > 0 || hover.altitudeAngle > 0
                let x = Double(hover.location(in: window).x)
                if dwell.hover(x: x, t: ProcessInfo.processInfo.systemUptime, pencil: pencil) {
                    onDwell()
                } else if dwell.since != nil, !dwell.fired, dwellCheck == nil {
                    // A pointer held still sends nothing more: look again when the dwell has run.
                    dwellCheck = Timer.scheduledTimer(withTimeInterval: EdgeDwell.dwell + 0.01, repeats: false) { [weak self] _ in
                        guard let self else { return }
                        self.dwellCheck = nil
                        if self.dwellArmed, self.dwell.check(t: ProcessInfo.processInfo.systemUptime) { self.onDwell() }
                    }
                }
            default:
                dwell.ended()
                dwellCheck?.invalidate()
                dwellCheck = nil
            }
        }

        // The hover only watches: beside the picture's own hover, never in its way.
        func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
        func gestureRecognizer(_ g: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool { false }
    }
}

/// The safe area the harness's fake screen stands for (ContentView's LayoutHarness, DEBUG): full screen measures
/// its room by it there (StreamScreen's `deviceInsets`), as on a device by the window's. Nil on a device.
struct HarnessSafeAreaKey: EnvironmentKey {
    static let defaultValue: EdgeInsets? = nil
}

extension EnvironmentValues {
    var harnessSafeArea: EdgeInsets? {
        get { self[HarnessSafeAreaKey.self] }
        set { self[HarnessSafeAreaKey.self] = newValue }
    }
}

// MARK: - The system's own overlays

/// While hidden: no status bar, the home indicator fades (`persistentSystemOverlays`, UIKit's
/// prefersHomeIndicatorAutoHidden), and iPadOS's own left-edge gesture (Stage Manager's recent apps) waits for
/// a second swipe (`defersSystemGestures`, UIKit's preferredScreenEdgesDeferringSystemGestures), so the first is
/// Sill's swipe in; asked for only then. The status bar's preference in a background, as `duoStatusBar` puts
/// its own, so that hiding and showing it never rebuilds the screen's views.
struct FullScreenSystem: ViewModifier {
    let hidden: Bool

    func body(content: Content) -> some View {
        content
            .background { if hidden { Color.clear.statusBarHidden(true) } }
            .persistentSystemOverlays(hidden ? .hidden : .automatic)
            .defersSystemGestures(on: hidden ? .leading : [])
    }
}

// MARK: - The shake

extension Notification.Name {
    /// The device was shaken (UIKit's motion event, from the window: `UIWindow.motionEnded`).
    static let sillDeviceShaken = Notification.Name("SillDeviceShaken")
}

/// UIKit hands a shake to the first responder (the stream's input view, while a keyboard holds it), which
/// passes it up its responder chain to the window, or straight to the key window when nothing is first
/// responder: here, then, it is seen either way, and passed on as UIKit would (its next responder). While the
/// interface is hidden the stream screen turns iOS's Shake to Undo off for the app
/// (`applicationSupportsShakeToEdit`), so the shake brings Sill's controls back and never an Undo alert.
extension UIWindow {
    open override func motionEnded(_ motion: UIEvent.EventSubtype, with event: UIEvent?) {
        if motion == .motionShake { NotificationCenter.default.post(name: .sillDeviceShaken, object: self) }
        super.motionEnded(motion, with: event)
    }
}

// MARK: - The hint

/// As the interface hides, the first few times (FullScreenPolicy.showsHint): how to bring it back, by the left
/// edge where the swipe starts, for `hintSeconds`, then it fades. It takes no touch; VoiceOver hears it as an
/// announcement every time instead (StreamScreen), so it is hidden from it here.
struct FullScreenHint: View {
    var body: some View {
        HStack(spacing: 10) {
            HStack(spacing: 2) {
                Capsule().fill(Palette.accent).frame(width: 3, height: 22)
                Image(systemName: "chevron.right")
                    .font(.system(size: 15, weight: .semibold))
                    .foregroundStyle(Palette.accent)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(FullScreenPolicy.Copy.hintTitle)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Palette.text)
                Text(FullScreenPolicy.Copy.hintLine)
                    .font(.footnote)
                    .foregroundStyle(Palette.muted)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(Palette.bar.opacity(0.94)))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Color.white.opacity(0.1), lineWidth: 1))
        .frame(maxWidth: 340, alignment: .leading)
        .dynamicTypeSize(...DynamicTypeSize.accessibility2)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

// MARK: - The hidden picture for assistive technologies

/// While hidden, the picture is the only thing on the screen, and the stream's input view is not an element
/// (it would read as an unlabeled text field): one element over it, named for the Mac, whose activation, its
/// Show Controls action and VoiceOver's escape gesture bring the controls back, and which Voice Control knows
/// as "Show Controls". It takes no touch. While the controls show it is hidden from every assistive
/// technology, and the screen reads as before.
struct HiddenPictureElement: View {
    let hidden: Bool
    let mac: String
    let show: () -> Void

    var body: some View {
        Color.clear
            .allowsHitTesting(false)
            .accessibilityElement()
            .accessibilityLabel(FullScreenPolicy.Copy.pictureLabel(mac: mac))
            .accessibilityAddTraits(.isButton)
            .accessibilityInputLabels(FullScreenPolicy.Copy.inputLabels)
            .accessibilityAction { show() }
            .accessibilityAction(named: FullScreenPolicy.Copy.action) { show() }
            .accessibilityAction(.escape) { show() }
            .accessibilityHidden(!hidden)
    }
}

// MARK: - The controls handle

/// While hidden, a small see-through pill on an edge of the picture (ControlsHandlePolicy; Android's
/// ControlsHandle.kt, the same design). Drag it to any edge and it snaps there, remembered on this device;
/// idle 3 s it fades. A tap opens a row of Keyboard, Apps, Zoom, Text Size, Exit Full Screen and Settings, and Mic where the Mac takes one; a tap anywhere
/// else closes the row. It sits inside `clear` (the home indicator, the sensor housing). The swipe in from the
/// left edge and the shake still bring the controls back as before.
struct ControlsHandle: View {
    let room: CGSize
    let clear: FullScreenPolicy.Insets
    let keyboardUp: Bool
    let zoomScale: CGFloat
    let keyboard: () -> Void
    let apps: () -> Void
    let zoomToggle: () -> Void
    /// Text size (TextScale): the size it is at, for VoiceOver, and whether it applies (a window streams).
    let textScaleTitle: String
    let textScaleAvailable: Bool
    let textSize: () -> Void
    let exit: () -> Void
    let settings: () -> Void
    /// Mic, where the Mac takes one.
    let mic: MicController?

    @AppStorage(ControlsHandlePolicy.spotKey) private var storedSpot = ""
    @State private var open = Self.startsOpen

    /// The harness's `-SillControlsHandleOpen 1`: the handle's row open from the start, for a photo.
    private static var startsOpen: Bool {
        #if DEBUG
        UserDefaults.standard.bool(forKey: "SillControlsHandleOpen")
        #else
        false
        #endif
    }
    @State private var drag: CGPoint?
    @State private var faded = false
    @State private var touchedAt = Date()

    private static let long: CGFloat = 52, short: CGFloat = 22, touch: CGFloat = 44
    private static let button: CGFloat = 52, margin: CGFloat = 4, gap: CGFloat = 8

    var body: some View {
        let spot = ControlsHandlePolicy.decode(storedSpot)
        let shown = drag.map { ControlsHandlePolicy.snap($0, in: room) } ?? spot
        let pill = ControlsHandlePolicy.size(shown.edge, long: Self.long, short: Self.short)
        let target = ControlsHandlePolicy.size(shown.edge, long: Self.long + 8, short: Self.touch)
        let origin = drag.map { CGPoint(x: $0.x - target.width / 2, y: $0.y - target.height / 2) }
            ?? ControlsHandlePolicy.place(spot, room: room, handle: target, clear: clear, margin: Self.margin)
        let frame = CGRect(origin: origin, size: target)
        // Seven with Mic: narrower where a phone upright would not hold them.
        let count: CGFloat = mic == nil ? 6 : 7
        let button = mic == nil ? Self.button
            : min(Self.button, ((room.width - clear.left - clear.right - 2 * Self.margin - 16 - 4 * (count - 1)) / count).rounded(.down))
        let row = CGSize(width: button * count + 4 * (count - 1) + 16, height: Self.button + 16)
        let rowOrigin = ControlsHandlePolicy.rowPlace(spot.edge, handle: frame, row: row, room: room, clear: clear, gap: Self.gap)
        ZStack(alignment: .topLeading) {
            // A tap anywhere else closes the row, and goes no further.
            if open {
                Color.black.opacity(0.001)
                    .frame(width: room.width, height: room.height)
                    .onTapGesture { setOpen(false) }
                    .accessibilityHidden(true)
            }
            Capsule()
                .fill(Palette.bar.opacity(0.7))
                .overlay(Capsule().strokeBorder(Color.white.opacity(0.25), lineWidth: 1))
                .overlay(grip(side: shown.edge.isSide))
                .frame(width: pill.width, height: pill.height)
                .opacity(faded ? ControlsHandlePolicy.fadedOpacity : ControlsHandlePolicy.shownOpacity)
                .frame(width: target.width, height: target.height)
                .contentShape(Rectangle())
                .offset(x: origin.x, y: origin.y)
                .onTapGesture { setOpen(!open) }
                .gesture(DragGesture(minimumDistance: 6, coordinateSpace: .named(Self.space))
                    .onChanged { value in
                        if open { open = false }
                        drag = value.location
                        touched()
                    }
                    .onEnded { value in
                        storedSpot = ControlsHandlePolicy.encode(ControlsHandlePolicy.snap(value.location, in: room))
                        withAnimation(.spring(duration: 0.3, bounce: 0.15)) { drag = nil }
                        touched()
                    })
                .accessibilityElement()
                .accessibilityLabel("Palmdesk’s controls")
                .accessibilityAddTraits(.isButton)
                .accessibilityAction { setOpen(!open) }
            if open && drag == nil {
                HStack(spacing: 4) {
                    self.button(button, keyboardUp ? "Hide Keyboard" : "Keyboard", short: "Keyboard", symbol: "keyboard", lit: keyboardUp, action: keyboard)
                    if let mic {
                        let lit = [.on, .held, .connecting].contains(mic.state)
                        self.button(button, "Mic, \(MicLook.spoken(mic.state, mic.mode))", short: "Mic", symbol: MicLook.of(mic.state).symbol, lit: lit,
                                    hint: lit ? "Turn off" : "Turn on", action: mic.press)
                    }
                    self.button(button, "Apps", short: "Apps", symbol: "square.grid.2x2", action: apps)
                    self.button(button, "Zoom", short: "Zoom", label: ControlsHandlePolicy.zoomLabel(zoomScale), lit: zoomScale > 1.001,
                           hint: zoomScale > 1.001 ? "Back to 1×" : "Zoom to 2×", action: zoomToggle)
                    // Aa whatever the size, not a second 1× beside Zoom's; the size is in its spoken name.
                    self.button(button, "Text Size, \(textScaleTitle)", short: "Text Size", label: "Aa", enabled: textScaleAvailable,
                           hint: "Changes the window's text size", action: textSize)
                    self.button(button, "Exit Full Screen", short: "Exit", symbol: "arrow.down.right.and.arrow.up.left", action: exit)
                    self.button(button, "Settings", short: "Settings", symbol: "slider.horizontal.3", action: settings)
                }
                .padding(8)
                .background(RoundedRectangle(cornerRadius: 18, style: .continuous).fill(Palette.bar.opacity(0.94)))
                .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(Color.white.opacity(0.18), lineWidth: 1))
                .offset(x: rowOrigin.x, y: rowOrigin.y)
                .transition(.opacity.combined(with: .scale(scale: 0.92)))
            }
        }
        .frame(width: room.width, height: room.height, alignment: .topLeading)
        .coordinateSpace(.named(Self.space))
        .animation(.easeOut(duration: faded ? 0.6 : 0.15), value: faded)
        .animation(.easeOut(duration: 0.12), value: open)
        .task(id: touchedAt) {
            faded = false
            try? await Task.sleep(for: .seconds(ControlsHandlePolicy.fadeAfter))
            if !Task.isCancelled { faded = ControlsHandlePolicy.faded(idle: Date().timeIntervalSince(touchedAt), open: open) }
        }
        .onChange(of: open) { _, _ in touched() }
    }

    private static let space = "controlsHandle"

    private func touched() { touchedAt = Date() }

    private func setOpen(_ on: Bool) { open = on; touched() }

    private func grip(side: Bool) -> some View {
        let dots = ForEach(0..<3, id: \.self) { _ in Circle().fill(Color.white.opacity(0.8)).frame(width: 3, height: 3) }
        return Group {
            if side { VStack(spacing: 4) { dots } } else { HStack(spacing: 4) { dots } }
        }
    }

    private func button(_ width: CGFloat, _ title: String, short: String, symbol: String? = nil, label: String? = nil, lit: Bool = false,
                        enabled: Bool = true, hint: String? = nil, action: @escaping () -> Void) -> some View {
        Button {
            setOpen(false)
            action()
        } label: {
            VStack(spacing: 2) {
                if let symbol {
                    Image(systemName: symbol).font(.system(size: 19, weight: .medium))
                } else {
                    Text(label ?? title).font(.system(size: 15, weight: .semibold))
                }
                Text(short).font(.system(size: 9)).foregroundStyle(Palette.barLabel).lineLimit(1)
            }
            .foregroundStyle(lit ? Palette.accent : Palette.text)
            .frame(width: width, height: Self.button)
            .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(lit ? Palette.controlOpen : Color.clear))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .opacity(enabled ? 1 : 0.45)
        .accessibilityLabel(title)
        .accessibilityHint(hint ?? "")
    }
}

// MARK: - DEBUG

#if DEBUG
/// The harness's full screen (ContentView's contract): `-SillFullScreen 1` hidden from the start (in the mock
/// and live), `-SillFullScreenReveal P` with it, the swipe in caught at P of the way (0…1) for a photo,
/// `-SillFullScreenHint 1` the hint every time it hides (`hold`: and kept up, for a photo),
/// `-SillFullScreenRoom screen|housing|safe` where the hidden picture goes (FullScreenPolicy.Room),
/// `-SillFullScreenToggle <s>[,<s>…]` hidden or shown at those seconds after the stream screen shows (as
/// Settings › Full Screen and the swipe in do), `-SillFullScreenSwipe <s>[,<s>…]` a swipe in from the left edge
/// played at those seconds (its progress in steps, then its lift), `-SillFullScreenTakeBack <s>[,<s>…]` one taken
/// back (in 60 % of the width, then lifted moving back: it springs back), `-SillRevealSlow F` the swipe in's own
/// animations F times slower (photos mid-way), and `-SillShakeAt <s>[,<s>…]` a shake (the
/// window's notification) at those seconds.
struct FullScreenDebug {
    enum Hint { case off, every, hold }
    var startHidden = false
    var reveal: CGFloat? = nil
    var hint: Hint = .off
    var room: FullScreenPolicy.Room? = nil
    var toggles: [Double] = []
    var swipes: [Double] = []
    var takeBacks: [Double] = []
    var shakes: [Double] = []
    /// The swipe in's own animations (its landing, its spring back) this many times slower, for photos of them
    /// mid-way (`-SillRevealSlow`; 1 to 50).
    var slow: Double = 1

    static let current: FullScreenDebug = {
        let d = UserDefaults.standard
        func seconds(_ key: String) -> [Double] {
            (d.string(forKey: key) ?? "").split(whereSeparator: { $0 == "," || $0 == " " }).compactMap { Double($0) }.filter { $0 >= 0 }
        }
        var debug = FullScreenDebug()
        debug.startHidden = d.bool(forKey: "SillFullScreen")
        if let raw = d.string(forKey: "SillFullScreenReveal"), let p = Double(raw) { debug.reveal = CGFloat(min(max(p, 0), 1)) }
        switch d.string(forKey: "SillFullScreenHint") {
        case "hold"?: debug.hint = .hold
        case let v? where v != "0": debug.hint = .every
        default: break
        }
        debug.room = d.string(forKey: "SillFullScreenRoom").flatMap(FullScreenPolicy.Room.init(rawValue:))
        debug.toggles = seconds("SillFullScreenToggle")
        debug.swipes = seconds("SillFullScreenSwipe")
        debug.takeBacks = seconds("SillFullScreenTakeBack")
        debug.shakes = seconds("SillShakeAt")
        if let raw = d.string(forKey: "SillRevealSlow"), let f = Double(raw) { debug.slow = min(max(f, 1), 50) }
        return debug
    }()
}
#endif
