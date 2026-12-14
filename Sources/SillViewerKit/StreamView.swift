import AppKit
import AVFoundation
@_spi(iOSApp) import SillClientCore
import StreamProtocol

final class StreamView: NSView, NSTextInputClient {
    static let willDisconnect = Notification.Name("SillViewerWillDisconnect")
    let client: SillClient
    let video = AVSampleBufferDisplayLayer()
    let decoder = VideoDecoder()
    private let remoteCursor = CALayer()
    private var lastViewport: Viewport?
    /// Aa's scale (TextSizeControl): sent in every viewport, nil to leave the host's window alone.
    var textScale: Double? { didSet { if textScale != oldValue { sendViewport() } } }
    private(set) var videoSize = CGSize.zero
    /// A drawing tablet's pen (StreamView+Pen): its stroke under way and whether the host has it in range.
    var pen = TabletPen()
    private var cursor = NSCursor.arrow
    private var pointer: CGPoint?
    private var keys = ViewerKeys()
    private var scrolling = false
    /// The window's own zoom of the picture (ViewerZoom); a pinch never reaches the host.
    private(set) var zoom = ViewerZoom()
    /// This scroll stroke pans the zoomed picture, its momentum included, instead of going to the host.
    private var panning = false
    /// A host scroll a pinch ended: the rest of that stroke is dropped.
    private var scrollCut = false
    /// This Mac's trackpad, for gestures to the host (ViewerGestures).
    private var trackpad = TrackpadCapture()
    /// While zoomed in the view follows the pointer (ViewerZoom's "Following the pointer"): this Mac's
    /// mouse in the view, for the edge push, and the host's own pointer, to keep in sight.
    private var localMouse: CGPoint?
    private var followHost = false
    private var followTimer: Timer?
    private var lastTick: CFTimeInterval = 0
    private(set) var stopped = false
    private var pendingTextKey: NSEvent?
    private var composing = false
    private var markedSelection = NSRange(location: 0,length: 0)
    private var marked = NSAttributedString(string: "")
    private let banner = NSTextField(labelWithString: "")
    private var disconnectObserver: NSObjectProtocol?
    /// A menu is open (the host's menus, Sill's own bar): Capture Keyboard lets its keys go to the menu.
    private var menuTracking = false
    private var menuObservers: [NSObjectProtocol] = []
    private var closeObserver: NSObjectProtocol?
    private var focusObserver: NSObjectProtocol?
    private var flushObserver: NSObjectProtocol?
    private var observer: NSObjectProtocol?
    private var recoveryTimer: Timer?
    private var recovery = KeyframeRecovery()
    /// The tiles that show this session's last picture (TilePictures), once the host is known: the device it
    /// was opened from and the host's Mac ID, which differ for a nearby host with no saved pairing here.
    var pictureIDs: Set<String> = []
    var exact = false { willSet { if newValue != exact { releaseKeys() } } }
    var captureReleased: (() -> Void)?
    var captureWanted = false { didSet { if oldValue != captureWanted { updateCapture() } } }
    private var tap: CFMachPort?
    private var tapSource: CFRunLoopSource?
    private var monitor: Any?
    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    init(client: SillClient) {
        self.client = client
        super.init(frame: .zero)
        wantsLayer = true; layer?.backgroundColor = NSColor.black.cgColor; layer?.masksToBounds = true
        video.videoGravity = .resizeAspect; layer?.addSublayer(video)
        remoteCursor.zPosition = 10; layer?.addSublayer(remoteCursor)
        banner.textColor = .systemOrange; banner.isHidden = true; addSubview(banner)
        allowedTouchTypes = [.indirect]
        decoder.onSample = { [weak self] sample in
            guard let self else { return }
            if self.video.status == .failed || self.video.requiresFlushToResumeDecoding {
                self.video.flush(); self.decoder.interrupted(); return
            }
            self.video.enqueue(sample)
        }
        decoder.onSize = { [weak self] size in
            guard let self else { return }
            self.videoSize = size; self.client.reportVideoSize(size); self.needsLayout = true
            self.window?.invalidateCursorRects(for: self)
        }
        decoder.onFailure = { [weak self] in self?.recovery.interrupted(now: ProcessInfo.processInfo.systemUptime) }
        decoder.onPictureBack = { [weak self] in self?.recovery.pictureBack(now: ProcessInfo.processInfo.systemUptime, active: true) }
        client.onParameterSets = { [weak self] sets in DispatchQueue.main.async { if let self, !self.stopped { self.decoder.apply(sets) } } }
        client.onFrame = { [weak self] data,key in DispatchQueue.main.async {
            if let self, !self.stopped { self.decoder.enqueue(data,keyframe: key) }
        } }
        client.onBlank = { [weak self] in DispatchQueue.main.async { if let self, !self.stopped { self.video.flushAndRemoveImage(); self.decoder.blank() } } }
        client.onCursor = { [weak self] shape in
            guard let self else { return }
            let fallback = NSCursor.arrow
            let image = shape.flatMap { NSImage(data: $0.imageData) } ?? fallback.image
            let size = shape?.size ?? image.size
            let hotspot = shape?.hotspot ?? fallback.hotSpot
            image.size = size
            self.cursor = NSCursor(image: image,hotSpot: hotspot)
            self.remoteCursor.contents = image.cgImage(forProposedRect: nil,context: nil,hints: nil)
            self.remoteCursor.bounds.size = size
            if size.width > 0, size.height > 0 {
                self.remoteCursor.anchorPoint = CGPoint(x: hotspot.x/size.width,y: hotspot.y/size.height)
            }
            self.window?.invalidateCursorRects(for: self)
        }
        client.onPointer = { [weak self] p in
            guard let self else { return }
            self.pointer = p; self.needsLayout = true
            if p != nil, self.zoom.zoomed { self.followHost = true; self.startFollowing() }
        }
        observer = NotificationCenter.default.addObserver(forName: .AVSampleBufferDisplayLayerFailedToDecode,object: video,queue: .main) { [weak self] _ in
            self?.video.flush(); self?.decoder.interrupted()
        }
        flushObserver = NotificationCenter.default.addObserver(forName: .AVSampleBufferDisplayLayerRequiresFlushToResumeDecodingDidChange,object: video,queue: .main) { [weak self] _ in
            guard let self, self.video.requiresFlushToResumeDecoding else { return }
            self.video.flush(); self.decoder.interrupted()
        }
        recoveryTimer = Timer.scheduledTimer(withTimeInterval: 1,repeats: true) { [weak self] _ in
            guard let self else { return }
            if self.captureWanted && self.tap == nil && AXIsProcessTrusted() { self.updateCapture() }
            let now = ProcessInfo.processInfo.systemUptime
            if case .askNow = self.recovery.consider(now: now, active: true, streaming: self.client.state.connected && self.client.state.activeSource != .none,
                wait: KeyframeRecovery.answerWait(worstRttMs: self.client.state.stats?.rttMaxMs)) { self.client.requestKeyframe() }
        }
        disconnectObserver = NotificationCenter.default.addObserver(forName: Self.willDisconnect,object: client,queue: .main) { [weak self] _ in self?.stop() }
        for (name, tracking) in [(NSMenu.didBeginTrackingNotification, true), (NSMenu.didEndTrackingNotification, false)] {
            menuObservers.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    guard let self, self.menuTracking != tracking else { return }
                    self.menuTracking = tracking
                    if tracking { self.releaseKeys() }
                }
            })
        }
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown,.keyUp,.flagsChanged]) { [weak self] event in
            guard let self, self.window?.isKeyWindow == true, self.tap == nil, !self.menuTracking else { return event }
            // AppKit never delivers keyUp while Command is held, so the host would keep repeating the key.
            if !self.captureWanted {
                guard event.type == .keyUp, event.modifierFlags.contains(.command), self.window?.firstResponder === self else { return event }
            }
            self.keyboard(event); return nil
        }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) is unsupported") }
    deinit { stop() }
    /// Before Disconnect: asks the host for a keyframe so the tile's picture is the screen as it is now,
    /// then `done` when it comes or after `ConnectionList.freshKeyframeWait`, whichever is first (the
    /// phones' Disconnect, ConnectionList.freshPicture). At once when nothing streams.
    func takePicture(then done: @escaping () -> Void) {
        guard !stopped, !pictureIDs.isEmpty, client.state.connected, client.state.activeSource != .none else { done(); return }
        var finished = false
        let finish = { [weak self] in
            guard !finished else { return }
            finished = true
            self?.decoder.onKeyframe = nil
            done()
        }
        decoder.onKeyframe = finish
        client.requestKeyframe()
        DispatchQueue.main.asyncAfter(deadline: .now() + ConnectionList.freshKeyframeWait, execute: finish)
    }
    func stop() {
        guard !stopped else { return }
        penGone()
        stopped = true
        if let keyframe = decoder.lastKeyframe, !pictureIDs.isEmpty { TilePictures.shared.keep(keyframe, for: pictureIDs) }
        followTimer?.invalidate(); followTimer = nil
        captureWanted = false
        releaseKeys(); removeTap(); recoveryTimer?.invalidate(); recoveryTimer = nil
        if let disconnectObserver { NotificationCenter.default.removeObserver(disconnectObserver) }; disconnectObserver = nil
        menuObservers.forEach(NotificationCenter.default.removeObserver); menuObservers = []
        if let closeObserver { NotificationCenter.default.removeObserver(closeObserver) }; closeObserver = nil
        if let focusObserver { NotificationCenter.default.removeObserver(focusObserver) }; focusObserver = nil
        if let monitor { NSEvent.removeMonitor(monitor) }; monitor = nil
        if let observer { NotificationCenter.default.removeObserver(observer) }; observer = nil
        if let flushObserver { NotificationCenter.default.removeObserver(flushObserver) }; flushObserver = nil
        client.onFrame = nil; client.onParameterSets = nil; client.onBlank = nil; client.onCursor = nil; client.onPointer = nil
    }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let focusObserver { NotificationCenter.default.removeObserver(focusObserver) }; focusObserver = nil
        if let closeObserver { NotificationCenter.default.removeObserver(closeObserver) }; closeObserver = nil
        guard let window, !stopped else { releaseKeys(); removeTap(); return }
        focusObserver = NotificationCenter.default.addObserver(forName: NSWindow.didResignKeyNotification,object: window,queue: .main) { [weak self] _ in
            self?.releaseKeys(); self?.trackpad = TrackpadCapture(); self?.penGone()   // its touches' ends may go elsewhere now
        }
        // The window's owner (ViewerWindows) disconnects the session, which stops the view once the tile's
        // picture is taken (takePicture, then willDisconnect); the closing window only lets go of input now.
        closeObserver = NotificationCenter.default.addObserver(forName: NSWindow.willCloseNotification,object: window,queue: .main) { [weak self] _ in
            guard let self else { return }
            self.captureWanted = false; self.releaseKeys(); self.removeTap()
        }
        window.acceptsMouseMovedEvents = true; window.makeFirstResponder(self)
        if captureWanted { updateCapture() }
    }
    override func layout() {
        super.layout(); CATransaction.begin(); CATransaction.setDisableActions(true)
        let rect = pictureRect
        video.frame = videoSize.width > 0 ? rect : bounds
        banner.frame = CGRect(x: 12,y: 12,width: max(0,bounds.width-24),height: 24)
        remoteCursor.isHidden = pointer == nil
        if let p = pointer { remoteCursor.position = CGPoint(x: rect.minX+p.x*rect.width,y: rect.minY+p.y*rect.height) }
        CATransaction.commit()
        sendViewport()
    }
    override func viewDidChangeBackingProperties() { super.viewDidChangeBackingProperties(); sendViewport() }
    private func sendViewport() {
        let scale = window?.backingScaleFactor ?? 1
        let screenSize = window?.screen?.frame.size ?? bounds.size
        remoteCursor.contentsScale = scale
        if let viewport = ViewportBounds.held(Viewport(width: bounds.width,height: bounds.height,scale: textScale,localCursor: true,fps: 60,
            screen: ViewportScreen(pixelWidth: Int(screenSize.width*scale),pixelHeight: Int(screenSize.height*scale),scale: scale,phone: false))) {
            guard viewport != lastViewport else { return }
            lastViewport = viewport
            client.sendViewport(viewport)
        }
    }
    override func updateTrackingAreas() {
        super.updateTrackingAreas(); trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: .zero,options: [.activeInKeyWindow,.inVisibleRect,.mouseMoved,.cursorUpdate,.mouseEnteredAndExited],owner: self,userInfo: nil))
    }
    /// The picture at fit, and where it is drawn at the window's zoom: every point sent to the host maps through the latter.
    private var fitRect: CGRect { ViewerGeometry.rect(in: bounds,video: videoSize) }
    var pictureRect: CGRect { zoom.rect(fit: fitRect,bounds: bounds) }
    override func resetCursorRects() { addCursorRect(pictureRect.intersection(bounds),cursor: cursor) }
    override func cursorUpdate(with event: NSEvent) {
        let pt = convert(event.locationInWindow, from: nil)
        (pictureRect.intersection(bounds).contains(pt) ? cursor : NSCursor.arrow).set()
    }
    private func zoomChanged() { needsLayout = true; window?.invalidateCursorRects(for: self) }
    override func mouseExited(with event: NSEvent) { localMouse = nil }
    private func startFollowing() {
        guard followTimer == nil, zoom.zoomed, !stopped else { return }
        lastTick = CACurrentMediaTime()
        let timer = Timer(timeInterval: 1.0/60, repeats: true) { [weak self] _ in self?.followTick() }
        RunLoop.main.add(timer, forMode: .common); followTimer = timer
    }
    /// One frame of following: the edge push for this Mac's mouse, then the glide after the host's pointer.
    /// The timer stops as soon as neither has anything left to do.
    private func followTick() {
        let now = CACurrentMediaTime(), dt = CGFloat(min(0.05, now - lastTick)); lastTick = now
        var moving = false
        if zoom.zoomed, let p = localMouse, window?.isKeyWindow == true {
            let v = zoom.edgeVelocity(at: p,fit: fitRect,bounds: bounds)
            if v != .zero {
                zoom.pan(dx: v.dx*dt,dy: v.dy*dt,fit: fitRect,bounds: bounds); moving = true
                // The picture moved under a still mouse: the host's pointer goes with what is under it now.
                if let f = ViewerGeometry.fraction(p,rect: pictureRect) { client.sendInput(.pointer(.move,x: f.x,y: f.y)) }
            }
        }
        if zoom.zoomed, followHost, !moving, let f = pointer {
            let offset = zoom.followOffset(for: f,fit: fitRect,bounds: bounds)
            if offset == .zero { followHost = false } else {
                let step = ViewerZoom.easedStep(offset,dt: dt)
                zoom.pan(dx: step.dx,dy: step.dy,fit: fitRect,bounds: bounds); moving = true
            }
        } else if !zoom.zoomed { followHost = false }
        if moving { zoomChanged() } else { followTimer?.invalidate(); followTimer = nil }
    }
    override func magnify(with e: NSEvent) {
        guard videoSize.width > 0 else { return }
        if e.phase.contains(.began), scrolling {
            if let p = point(e,clamp: true) { client.sendInput(.scrollGesture(.ended,x: p.x,y: p.y)) }
            scrolling = false; scrollCut = true
        }
        zoom.magnify(by: e.magnification,at: convert(e.locationInWindow,from: nil),fit: fitRect,bounds: bounds)
        zoomChanged()
    }
    override func smartMagnify(with e: NSEvent) {
        guard videoSize.width > 0 else { return }
        zoom.toggle(at: convert(e.locationInWindow,from: nil),fit: fitRect,bounds: bounds); zoomChanged()
    }
    func zoomIn() { zoomBy(1.5) }
    func zoomOut() { zoomBy(1/1.5) }
    func zoomToFit() { zoom.reset(); zoomChanged() }
    private func zoomBy(_ factor: CGFloat) {
        guard videoSize.width > 0 else { return }
        zoom.zoom(to: zoom.scale*factor,at: CGPoint(x: bounds.midX,y: bounds.midY),fit: fitRect,bounds: bounds); zoomChanged()
    }
    private var pressed: Set<PointerAction> = []
    private func point(_ event: NSEvent,clamp: Bool = false) -> CGPoint? {
        ViewerGeometry.fraction(convert(event.locationInWindow,from: nil),rect: pictureRect,clamp: clamp)
    }
    private func mouse(_ event: NSEvent,_ action: PointerAction) {
        if penMouse(event, action) { return }
        window?.makeFirstResponder(self)
        // A button pressed during a stroke (three-finger drag) is a drag, never also a gesture.
        if action == .leftDown || action == .rightDown { trackpad.abandon() }
        // Send an up only for a down this view sent, or the host sees a stray release.
        if action == .leftUp || action == .rightUp { guard pressed.remove(action) != nil else { return } }
        guard let p = point(event,clamp: action == .leftUp || action == .rightUp || event.type == .leftMouseDragged || event.type == .rightMouseDragged) else { return }
        if action == .leftDown { pressed.insert(.leftUp) } else if action == .rightDown { pressed.insert(.rightUp) }
        client.sendInput(.pointer(action,x: p.x,y: p.y))
        localMouse = convert(event.locationInWindow,from: nil)
        if zoom.zoomed { followHost = false; startFollowing() }
    }
    override func tabletProximity(with e: NSEvent) { penProximity(e) }
    override func mouseMoved(with e: NSEvent) { mouse(e,.move) }
    override func mouseDragged(with e: NSEvent) { mouse(e,.move) }
    override func rightMouseDragged(with e: NSEvent) { mouse(e,.move) }
    override func mouseDown(with e: NSEvent) { mouse(e,.leftDown) }
    override func mouseUp(with e: NSEvent) { mouse(e,.leftUp) }
    override func rightMouseDown(with e: NSEvent) { mouse(e,.rightDown) }
    override func rightMouseUp(with e: NSEvent) { mouse(e,.rightUp) }
    override func touchesBegan(with e: NSEvent) { trackpadTouches(e) }
    override func touchesMoved(with e: NSEvent) { trackpadTouches(e) }
    override func touchesEnded(with e: NSEvent) { trackpadTouches(e) }
    override func touchesCancelled(with e: NSEvent) { trackpadTouches(e) }
    /// Three- and four-finger strokes on this Mac's trackpad, while this window is key (ViewerGestures).
    private func trackpadTouches(_ e: NSEvent) {
        guard !stopped, ViewerGestures.trackpadOn else { trackpad = TrackpadCapture(); return }
        let p = point(e, clamp: true)
        trackpad.feed(e, in: self).forEach { trackpadDecided($0, at: p) }
    }
    private func trackpadDecided(_ output: TrackpadGestures.Output, at p: CGPoint?) {
        switch output {
        case .none: break
        case .silenced:
            // The host's scroll ends here, as a pinch ends it, and the rest of the stroke (its momentum too) sends none.
            if scrolling {
                let at = p ?? CGPoint(x: 0.5, y: 0.5)
                client.sendInput(.scrollGesture(.ended,x: at.x,y: at.y))
                scrolling = false; scrollCut = true
            }
        case .gesture(let gesture, let fingers):
            guard window?.isKeyWindow == true else { return }
            client.sendGesture(gesture, fingers: fingers)
        }
    }
    /// TEST ONLY (ViewerWindows.testStep "stroke"): a trackpad stroke for `gesture`, through the same recognizer.
    func testStroke(_ gesture: TrackpadGestures.Gesture) -> [TrackpadGestures.Output] {
        let outputs = trackpad.replay(gesture, start: ProcessInfo.processInfo.systemUptime)
        outputs.forEach { trackpadDecided($0, at: nil) }
        return outputs
    }
    override func scrollWheel(with e: NSEvent) {
        guard !e.phase.contains(.mayBegin) else { return }
        // A stroke is decided as it begins (a wheel's every notch is one): pan while zoomed, else the host's.
        if e.phase.contains(.began) || (e.phase.isEmpty && e.momentumPhase.isEmpty) { panning = zoom.zoomed && !scrolling; scrollCut = false }
        // A silent trackpad stroke's fingers (three or more) scroll nothing; a scroll they cut stays cut.
        if trackpad.holdsScroll && !e.phase.isEmpty { scrollCut = true; return }
        if scrollCut { return }
        if panning {
            let step: CGFloat = e.hasPreciseScrollingDeltas ? 1 : 10
            zoom.pan(dx: e.scrollingDeltaX*step,dy: e.scrollingDeltaY*step,fit: fitRect,bounds: bounds); zoomChanged()
            return
        }
        guard let p = point(e, clamp: scrolling), videoSize.width > 0 else { return }
        let rect = pictureRect
        let phases = ViewerScroll.boundaries(phase: e.phase.rawValue,momentum: e.momentumPhase.rawValue)
        // A lift and momentum can share one NSEvent: end the fingers before starting momentum.
        let transitioning = phases.contains(.ended) && phases.contains(.momentumBegan)
        if transitioning { client.sendInput(.scrollGesture(.ended,x: p.x,y: p.y)) }
        for phase in phases where phase == .began || phase == .momentumBegan { client.sendInput(.scrollGesture(phase,x: p.x,y: p.y)) }
        if let delta = ViewerScroll.delta(dx: e.scrollingDeltaX, dy: e.scrollingDeltaY, precise: e.hasPreciseScrollingDeltas, size: rect.size) {
            client.sendInput(.scroll(x: p.x,y: p.y,dx: delta.x,dy: delta.y))
        }
        for phase in phases {
            scrolling = phase == .began || phase == .momentumBegan
        }
        for phase in phases where (phase == .ended && !transitioning) || phase == .momentumEnded { client.sendInput(.scrollGesture(phase,x: p.x,y: p.y)) }
    }
    override func keyDown(with e: NSEvent) { keyboard(e) }
    override func keyUp(with e: NSEvent) { keyboard(e) }
    override func flagsChanged(with e: NSEvent) { keyboard(e) }
    func keyboard(_ e: NSEvent) {
        guard !stopped else { return }
        if captureWanted, e.modifierFlags.contains([.control,.option]) {
            captureWanted = false; captureReleased?(); return
        }
        if e.keyCode == 160 || e.keyCode == 131 {
            if e.type == .keyDown {
                if e.keyCode == 160 { client.missionControl() } else { client.showApps() }
            }
            return
        }
        guard let usage = MacHID.usage(e.keyCode) else { return }
        if e.type == .flagsChanged {
            keys.flagsChanged(usage, flags: UInt64(e.modifierFlags.rawValue), host: .init(rawValue: client.state.hostOS) ?? .macos,
                              mode: exact ? .exact : .shortcuts).forEach { client.sendInput($0) }
            return
        }
        let down = e.type == .keyDown
        // The text system must see the initial keystroke too: IMEs often start with ASCII.
        if e.type == .keyDown, !e.modifierFlags.contains(.command), !e.modifierFlags.contains(.control),
           hasMarkedText() || e.characters?.unicodeScalars.allSatisfy({ $0.value < 0xF700 || $0.value > 0xF8FF }) == true {
            pendingTextKey = e; composing = hasMarkedText()
            interpretKeyEvents([e]); pendingTextKey = nil; return
        }
        sendKey(usage, down: down, flags: UInt64(e.modifierFlags.rawValue))
    }
    private func sendKey(_ usage: UInt16, down: Bool, flags: UInt64) {
        keys.key(usage, down: down, flags: flags, host: .init(rawValue: client.state.hostOS) ?? .macos,
                 mode: exact ? .exact : .shortcuts).forEach { client.sendInput($0) }
    }
    private func releaseKeys() {
        keys.release().forEach { client.sendInput($0) }
    }
    override func resignFirstResponder() -> Bool { releaseKeys(); return super.resignFirstResponder() }
    private func updateCapture() {
        removeTap()
        guard captureWanted, window != nil, !stopped else { releaseKeys(); banner.isHidden = true; return }
        let options = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
        guard AXIsProcessTrustedWithOptions(options) else { fallback(); return }
        let keyMask = [CGEventType.keyDown,.keyUp,.flagsChanged].reduce(CGEventMask(0)) { $0 | (1 << $1.rawValue) }
        tap = CGEvent.tapCreate(tap: .cgSessionEventTap,place: .headInsertEventTap,options: .defaultTap,eventsOfInterest: keyMask,callback: { _,type,event,info in
            guard let info else { return Unmanaged.passUnretained(event) }
            let view = Unmanaged<StreamView>.fromOpaque(info).takeUnretainedValue()
            if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
                if let tap = view.tap { CGEvent.tapEnable(tap: tap,enable: true) }
                return Unmanaged.passUnretained(event)
            }
            guard view.captureWanted, !view.menuTracking, view.window?.isKeyWindow == true else { return Unmanaged.passUnretained(event) }
            if let native = NSEvent(cgEvent: event) { view.keyboard(native) }
            return nil
        },userInfo: Unmanaged.passUnretained(self).toOpaque())
        guard let tap else { fallback(); return }
        tapSource = CFMachPortCreateRunLoopSource(nil,tap,0)
        CFRunLoopAddSource(CFRunLoopGetMain(),tapSource,.commonModes)
        CGEvent.tapEnable(tap: tap,enable: true); banner.isHidden = true
    }
    private func fallback() {
        banner.stringValue = "Allow Accessibility in System Settings to capture system shortcuts. Local keys only."
        banner.isHidden = false
    }
    private func removeTap() {
        if let tap { CGEvent.tapEnable(tap: tap,enable: false); CFMachPortInvalidate(tap) }
        if let tapSource { CFRunLoopRemoveSource(CFRunLoopGetMain(),tapSource,.commonModes) }
        tap = nil; tapSource = nil
    }
    func insertText(_ string: Any,replacementRange: NSRange) {
        let text = (string as? NSAttributedString)?.string ?? (string as? String ?? "")
        if !composing, let event = pendingTextKey, let usage = MacHID.usage(event.keyCode) {
            sendKey(usage, down: true, flags: UInt64(event.modifierFlags.rawValue))
        } else { client.sendInput(.text(text)) }
        unmarkText()
    }
    func setMarkedText(_ string: Any,selectedRange: NSRange,replacementRange: NSRange) {
        composing = true
        markedSelection = selectedRange
        marked = (string as? NSAttributedString) ?? NSAttributedString(string: string as? String ?? "")
    }
    func unmarkText() { marked = NSAttributedString(string: "") }
    func selectedRange() -> NSRange { hasMarkedText() ? markedSelection : NSRange(location: 0,length: 0) }
    func markedRange() -> NSRange { hasMarkedText() ? NSRange(location: 0,length: marked.length) : NSRange(location: NSNotFound,length: 0) }
    func hasMarkedText() -> Bool { marked.length > 0 }
    func attributedSubstring(forProposedRange range: NSRange,actualRange: NSRangePointer?) -> NSAttributedString? {
        guard range.location != NSNotFound, range.location <= marked.length,
              range.length <= marked.length-range.location else { return nil }
        actualRange?.pointee = range
        return marked.attributedSubstring(from: range)
    }
    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }
    func firstRect(forCharacterRange range: NSRange,actualRange: NSRangePointer?) -> NSRect { window?.convertToScreen(convert(bounds,to: nil)) ?? .zero }
    func characterIndex(for point: NSPoint) -> Int { 0 }
    override func doCommand(by selector: Selector) {
        if let event = pendingTextKey, let usage = MacHID.usage(event.keyCode) {
            sendKey(usage, down: true, flags: UInt64(event.modifierFlags.rawValue))
        }
    }
}
