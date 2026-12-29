import Foundation
import CoreGraphics

// The first-run tour of the stream screen (docs/first-run-walkthrough-plan.md): the rules, pure.
// What each layout's tour teaches and where it points, when it shows by itself, what it remembers,
// where it goes after a rotation, where its card sits, and every word it says. Foundation and
// CoreGraphics only, so it compiles with swiftc beside the pure files whose words it borrows (the switches'
// titles: TouchHold, PhoneKeyRow, PhoneKeyboardLift, FullScreenPolicy; Tests/checks/tour). TourOverlay.swift
// draws it, StreamScreen feeds it.
//
// Two parts since tour version 3 (0.7; Noah, 2026-11-29: "please update the tutorial to account for the
// new features. Since it seems sort of bloated, maybe you can freshen it up? Want it to be sleeker."):
// the basics, a card for each part of the screen, for a device's first picture; and What's New, one card
// of what this release adds, once on a device that used an earlier Sill. A release replaces What's New
// (`whatsNewRelease`, `whatsNewRows`, a higher `version`); the basics change only with the controls.

// MARK: - Steps, layouts and targets

/// One card of the tour: what it teaches. `allCases` is the tour's order, where things are: the
/// picture first, then the bar from left to right, then Settings at its end, then down the laptop
/// half; What's New, which is no part of the screen, last. The basics are `TourPolicy.steps`; What's
/// New is owed apart from them (`TourPolicy.owed`), saved as "whatsNew" in `Palmdesk.tourSeen` once
/// passed, and cleared from it when a release brings a new one (`TourPolicy.upgraded`). Tour version
/// 2's "sharing" (the clipboard's and the sound's card, 0.6) is gone: a saved name this build does not
/// know is ignored.
@_spi(iOSApp) public enum TourTopic: String, CaseIterable, Comparable {
    case touch, bar, settings, laptop, whatsNew

    public static func < (a: TourTopic, b: TourTopic) -> Bool { a.rank < b.rank }
    private var rank: Int { TourTopic.allCases.firstIndex(of: self) ?? 0 }
}

/// The layouts the tour knows: the bar over the picture (the Duo's inner and outer displays on
/// their side, phones and iPads held sideways); the laptop layout's halves held upright (the Duo's
/// inner display, an iPad, an iPad window narrower than 600 pt), the window bar and the keys under
/// the picture's half; and a phone held upright (`PhonePortraitLayout`: the picture in a 16:10 pane
/// at the top, then row 1 with Apps, Aa, Keyboard, Desktop and Settings, the thumbnails, six keys
/// and the trackpad; the Duo's outer display upright too). A phone with Larger Picture in effect (the
/// switch on while a window streams: no thumbnails, a taller picture) is still `.phone` to the rule,
/// so switching it, or a switch between the Desktop and a window that brings it or takes it away, is
/// no turn; only its bar card's targets and words differ (`thumbnails`).
@_spi(iOSApp) public enum TourLayout: String, Hashable {
    case landscape, portrait, phone

    /// Held upright: the halves or a phone's rows, both with the keys and the trackpad.
    public var upright: Bool { self != .landscape }
}

/// What a step lights: each reported by its view as a frame in the stream screen's space. `apps` is
/// a phone's row 1 Apps button, lit only where the thumbnails are hidden (Larger Picture); `menus`
/// the Menus button, which reports itself wherever it is drawn (MacMenuButton), so only while the
/// Mac sent menus and the bar has room for it; `desktop` the Desktop button, in every bar (tour
/// version 3, which names Aa and the Keyboard button no more: they sit inside the bar card's one lit
/// span, between the windows and Desktop, with no target of their own). `trackpadButton`: a phone's row 1
/// Trackpad button, which the keys card lights while the trackpad is off (no key row, no trackpad to light).
@_spi(iOSApp) public enum TourTarget: String, CaseIterable, Hashable {
    case stream, apps, strip, menus, desktop, settings, keys, trackpad, trackpadButton
}

/// What this device remembers (UserDefaults `Palmdesk.tourSeen`, `Palmdesk.tourSkipped`): the steps passed
/// with Next or Done, and whether Skip was ever tapped. Beside them `Palmdesk.tourVersion`, the tour's
/// version they are of: a memory of an older one is cleared once (`TourPolicy.upgraded`).
@_spi(iOSApp) public struct TourMemory: Equatable {
    public var seen: Set<TourTopic> = []
    public var skipped = false

    public init(seen: Set<TourTopic> = [], skipped: Bool = false) {
        self.seen = seen
        self.skipped = skipped
    }

    /// From the saved topic names: a name this build does not know is ignored.
    public init(names: [String], skipped: Bool) {
        self.init(seen: Set(names.compactMap(TourTopic.init(rawValue:))), skipped: skipped)
    }

    /// What is saved: the topics seen, in the tour's order.
    public var names: [String] { TourTopic.allCases.filter { seen.contains($0) }.map(\.rawValue) }
}

// MARK: - When it shows by itself

/// What the rule looks at, at one moment of a session. Times are `ProcessInfo.systemUptime`.
@_spi(iOSApp) public struct TourMoment: Equatable {
    public var now: Double
    /// This session's first picture: the Mac's first window list, a frame size and a source.
    public var pictureAt: Double?
    /// When the layout on screen (portrait or landscape) began.
    public var layoutAt: Double
    /// This session's picture has had its decision.
    public var decided: Bool
    /// The last touch anywhere on the screen, or input sent to the Mac.
    public var lastActivityAt: Double?
    /// Touches on the screen now.
    public var touchesDown: Int
    /// Something open (the Apps list, the Settings panel, a thumbnail's lights, the Aa ruler, the
    /// software keyboard, the pairing overlay or a link's confirmation), or the app not active.
    public var busy: Bool
    /// This session has had its decision in this layout.
    public var offered: Bool
    public var voiceOver: Bool
    /// Release: always; Debug: only with `-SillTourState`.
    public var enabled: Bool

    public init(
        now: Double,
        pictureAt: Double? = nil,
        layoutAt: Double,
        decided: Bool,
        lastActivityAt: Double? = nil,
        touchesDown: Int,
        busy: Bool,
        offered: Bool,
        voiceOver: Bool,
        enabled: Bool
    ) {
        self.now = now
        self.pictureAt = pictureAt
        self.layoutAt = layoutAt
        self.decided = decided
        self.lastActivityAt = lastActivityAt
        self.touchesDown = touchesDown
        self.busy = busy
        self.offered = offered
        self.voiceOver = voiceOver
        self.enabled = enabled
    }
}

@_spi(iOSApp) public enum TourReason: String, Equatable {
    /// Nothing to show here: all of it seen, skipped, already decided, or the tour off.
    case nothingOwed
    /// Something was touched or sent since the picture, or since the turn.
    case used
    /// A touch still down, or something open, at the decision.
    case busy
}

@_spi(iOSApp) public enum TourDecision: Equatable {
    /// Show these steps now.
    case show([TourTopic])
    /// Ask again at this time (nil: at the next change).
    case wait(until: Double?)
    /// Not in this session and layout. The caller marks the layout offered and the picture decided
    /// on any pass or show that comes once there is a picture.
    case pass(TourReason)
}

/// What the automatic tour decided in a session. It outlives the session's stream screen
/// (StreamClient keeps it), so the automatic reconnect's session can go on with it
/// (`TourPolicy.nextSession`).
@_spi(iOSApp) public struct TourSession: Equatable {
    /// The picture's decision was made.
    public var decided = false
    /// The layouts that had their decision.
    public var offered: Set<TourLayout> = []
    /// A run is on screen, or put aside under the pairing overlay.
    public var running = false

    public init(
        decided: Bool = false,
        offered: Set<TourLayout> = [],
        running: Bool = false
    ) {
        self.decided = decided
        self.offered = offered
        self.running = running
    }
}

// MARK: - A run of the tour

/// The tour on screen: its steps, the one showing, and those this run has passed.
@_spi(iOSApp) public struct TourRun: Equatable {
    public var steps: [TourTopic]
    public var at: TourTopic
    public var passed: Set<TourTopic> = []
    /// Take the Tour (every step of the layout), not the automatic tour (the steps owed).
    public var replay: Bool

    public var index: Int { steps.firstIndex(of: at) ?? 0 }
    public var count: Int { steps.count }
    public var isLast: Bool { at == steps.last }
    /// The laptop card's subtitle is its own only when it starts a run.
    public var firstOfRun: Bool { at == steps.first }

    public init(
        steps: [TourTopic],
        at: TourTopic,
        passed: Set<TourTopic> = [],
        replay: Bool
    ) {
        self.steps = steps
        self.at = at
        self.passed = passed
        self.replay = replay
    }
}

// MARK: - Where the card goes

@_spi(iOSApp) public struct TourTail: Equatable {
    public enum Edge: String, Equatable { case up, down }
    public var edge: Edge
    /// The tip's x, in the screen's space.
    public var x: CGFloat

    public init(edge: Edge, x: CGFloat) { self.edge = edge; self.x = x }
}

@_spi(iOSApp) public struct TourPlacement: Equatable {
    public var card: CGRect
    public var tail: TourTail?
    /// The card covers its step's lit part (a room too small beside it): the dim then has no cutout
    /// and no ring, since what is left of them would peek out beside the card as slivers.
    public var coversTargets = false

    public init(
        card: CGRect,
        tail: TourTail? = nil,
        coversTargets: Bool = false
    ) {
        self.card = card
        self.tail = tail
        self.coversTargets = coversTargets
    }
}

// MARK: - The words

/// A stretch of a row's words; `strong` is a control's name (as its screen writes it), set semibold.
@_spi(iOSApp) public struct TourSpan: Equatable {
    public var text: String
    public var strong = false

    public init(text: String, strong: Bool = false) { self.text = text; self.strong = strong }
}

@_spi(iOSApp) public struct TourRow: Equatable {
    /// An SF Symbol (iOS 17.0 or older), decorative: VoiceOver never reads it.
    public var symbol: String
    public var spans: [TourSpan]
    /// What VoiceOver reads for the row: its words, but the key row's caps by their full names and the
    /// arrow keys as words.
    public var spoken: String
    public var text: String { spans.map(\.text).joined() }

    public init(symbol: String, spans: [TourSpan], spoken: String) { self.symbol = symbol; self.spans = spans; self.spoken = spoken }
}

/// What some of the words depend on, on this Mac and this device as they are now (StreamScreen
/// builds it at each render): a row about something this Mac or this device lacks is left out or
/// worded for that, never said wrong.
@_spi(iOSApp) public struct TourFeatures: Equatable {
    /// The Menus button is on screen (its target reported: the Mac sent menus, and the bar holds it).
    public var menus: Bool
    /// This device's Hold, Then Drag is on (TouchHold, PR #292): a hold on the picture right-clicks at its
    /// lift, or drags once it moves; off, a hold right-clicks at once. On unless set, as the switch itself
    /// (`TouchHold.defaultOn`; Noah, 2026-11-20); StreamScreen always passes the switch.
    public var holdThenDrag = true
    /// The Desktop button's stops, the Mac's screens and the Virtual Desktop (`WindowList.desktopDisplays`,
    /// DesktopDisplays): 1 for one screen, or a Mac that says nothing of them; from 2 a tap on Desktop
    /// while it streams steps to the next.
    public var desktopStops = 1
    /// The last stop is the Virtual Desktop (`WindowList.desktopVirtual`); only with two stops or more.
    public var virtualDesktopStop = false
    /// The Mac's Virtual Desktop setting (Settings, the Mac's part; `StreamSettings.virtualDesktop`): nil
    /// for a Mac without it (a Sill for Mac before 0.7, or settings not here yet), else the switch.
    public var virtualDesktop: Bool? = nil
    /// Full Screen can hide the controls here: Sill's window covers the screen (FullScreenPolicy.offered).
    public var fullScreen = true
    /// This iPhone's Arrow Keys (PhoneKeyRow, off unless turned on): nil where it is not offered (an iPad).
    public var arrowKeys: Bool? = nil
    /// This iPhone's Hide Thumbnails While Typing (PhoneKeyboardLift, off unless turned on): nil where it is
    /// not offered (an iPad).
    public var hideThumbnails: Bool? = nil
    /// Pinch is Zoom on ‹Mac›, and the Mac takes the pinch (PinchRouting, PR #261): two fingers pinch what is under
    /// them on the Mac, not the picture. Zoom Picture unless chosen.
    public var pinchOnMac = false
    /// …and Rotate on ‹Mac› is on: they turn it too.
    public var rotateOnMac = false
    /// This device's Touch Mode (TouchMode, #178): true for Trackpad, the whole picture a trackpad over direct touch,
    /// whose own card the picture's step then shows; nil where it is not offered (the iPad app on a Mac). Direct
    /// Touch unless chosen.
    public var trackpadMode: Bool? = false
    /// This device's Hold to Lock Modifiers (ModifierLock, #268): off unless turned on.
    public var holdToLock = false
    /// A phone held upright with its trackpad off (PhonePortraitLayout.trackpadOff): the keys card is about the
    /// Trackpad button that brings the trackpad and the key row back.
    public var trackpadOff = false
    /// The Mac's Open Apps on the Virtual Desktop (`StreamSettings.virtualDesktopApps`, on unless turned off): nil for
    /// a Mac without it.
    public var virtualDesktopApps: Bool? = nil
    /// This session may send files and photos to the Mac now (FilePolicy.deviceOffers: `.yes` or `.busy`).
    public var files = false

    public init(
        menus: Bool,
        holdThenDrag: Bool = true,
        desktopStops: Int = 1,
        virtualDesktopStop: Bool = false,
        virtualDesktop: Bool? = nil,
        fullScreen: Bool = true,
        arrowKeys: Bool? = nil,
        hideThumbnails: Bool? = nil,
        pinchOnMac: Bool = false,
        rotateOnMac: Bool = false,
        trackpadMode: Bool? = false,
        holdToLock: Bool = false,
        trackpadOff: Bool = false,
        virtualDesktopApps: Bool? = nil,
        files: Bool = false
    ) {
        self.menus = menus
        self.holdThenDrag = holdThenDrag
        self.desktopStops = desktopStops
        self.virtualDesktopStop = virtualDesktopStop
        self.virtualDesktop = virtualDesktop
        self.fullScreen = fullScreen
        self.arrowKeys = arrowKeys
        self.hideThumbnails = hideThumbnails
        self.pinchOnMac = pinchOnMac
        self.rotateOnMac = rotateOnMac
        self.trackpadMode = trackpadMode
        self.holdToLock = holdToLock
        self.trackpadOff = trackpadOff
        self.virtualDesktopApps = virtualDesktopApps
        self.files = files
    }
}

@_spi(iOSApp) public struct TourCopy: Equatable {
    public var title: String
    public var subtitle: String?
    public var rows: [TourRow]
    /// Where the lit part is, as VoiceOver's hint on the title.
    public var hint: String

    public init(
        title: String,
        subtitle: String? = nil,
        rows: [TourRow],
        hint: String
    ) {
        self.title = title
        self.subtitle = subtitle
        self.rows = rows
        self.hint = hint
    }
}

// MARK: - The rules

@_spi(iOSApp) public enum TourPolicy {
    /// A second after the picture, or after a turn, with nothing happening in it.
    public static let beat = 1.0

    /// The basics of a layout, in order: three sideways (the picture, the bar, Settings), four upright
    /// (and the keys with the trackpad). Under VoiceOver the picture's step goes: VoiceOver takes its
    /// gestures for itself, and the picture is no accessibility element. What's New is no basic.
    public static func steps(_ layout: TourLayout, voiceOver: Bool) -> [TourTopic] {
        let all: [TourTopic] = layout == .landscape ? [.touch, .bar, .settings] : [.touch, .bar, .settings, .laptop]
        return voiceOver ? all.filter { $0 != .touch } : all
    }

    /// The steps only this layout has: all a turn offers. Upright: the keys and the trackpad;
    /// sideways: none.
    public static func only(_ layout: TourLayout) -> [TourTopic] {
        layout.upright ? [.laptop] : []
    }

    /// What each step lights. The bar card: the windows (the strip; a phone with Larger Picture in effect,
    /// whose thumbnails are hidden, its row 1 Apps button instead), the Menus button where it is drawn (after
    /// the strip; a phone's at the end of row 2, under Settings, or with Larger Picture in row 1 after Apps;
    /// while it is not, the rest), and Desktop, as one span that takes in Aa and Keyboard between them.
    /// `thumbnails`: false for a phone with Larger Picture in effect (a window streaming with the switch on:
    /// PhonePortraitLayout.largerPicture(switchOn:streaming:)); with the Desktop streaming the switch changes
    /// nothing, and the thumbnails show. Settings and What's New light the Settings button: What's New is
    /// mostly its switches.
    /// `trackpad`: false for a phone with its trackpad off, whose keys card lights the Trackpad button.
    public static func targets(_ topic: TourTopic, _ layout: TourLayout, thumbnails: Bool = true, trackpad: Bool = true) -> [TourTarget] {
        switch topic {
        case .laptop where layout == .phone && !trackpad: return [.trackpadButton]
        case .touch: return [.stream]
        case .bar where layout == .phone && !thumbnails: return [.apps, .menus, .desktop]
        case .bar: return [.strip, .menus, .desktop]
        case .settings, .whatsNew: return [.settings]
        case .laptop: return [.keys, .trackpad]
        }
    }

    /// The steps this device is owed in a layout: the basics not yet seen (none once skipped), then What's
    /// New until it has been passed, even after a Skip of the basics: it is how a device learns of a switch
    /// that came off (Noah's reason for the tour), and it shows once.
    public static func owed(_ layout: TourLayout, voiceOver: Bool, _ m: TourMemory) -> [TourTopic] {
        let basics = m.skipped ? [] : steps(layout, voiceOver: voiceOver).filter { !m.seen.contains($0) }
        return basics + (m.seen.contains(.whatsNew) ? [] : [.whatsNew])
    }

    /// The automatic tour's one decision per session and layout (§4): at the picture, or at the
    /// first turn after it, a beat later and only if nothing has happened since.
    public static func automatic(_ m: TourMoment, _ layout: TourLayout, _ memory: TourMemory) -> TourDecision {
        guard m.enabled else { return .pass(.nothingOwed) }
        guard !m.offered else { return .pass(.nothingOwed) }
        guard let picture = m.pictureAt else { return .wait(until: nil) }
        // Before the picture's decision every step owed in this layout, from the picture or from
        // a rotation during the beat, which starts it again. After it, a turn: only the steps this
        // layout has alone, from the turn, or from the picture of a session that went on with an
        // earlier one's decision (the automatic reconnect's: `nextSession`) in a layout that one
        // never decided in.
        let owedHere = owed(layout, voiceOver: m.voiceOver, memory)
        let list = m.decided ? owedHere.filter { only(layout).contains($0) } : owedHere
        let opens = max(picture, m.layoutAt)
        if list.isEmpty { return .pass(.nothingOwed) }
        if let activity = m.lastActivityAt, activity >= opens { return .pass(.used) }
        if m.now < opens + beat { return .wait(until: opens + beat) }
        if m.touchesDown > 0 { return .pass(.busy) }
        if m.busy { return .pass(.busy) }
        return .show(list)
    }

    // MARK: Memory

    /// The tour's version: 3 since 0.7, the basics and What's New (version 2, 0.6, marked its new rows
    /// "New:" and showed the whole tour once more). Raise it when a release brings a new What's New: a
    /// device that used an earlier Sill sees that card once, and its basics stay as they were.
    public static let version = 3
    /// The oldest version whose memory of the basics still holds: an older one (0.5 and 0.5.1 stored
    /// none) shows the basics once more. Raise it only when the basics change enough to show again.
    public static let basicsSince = 2

    /// What is saved, as this version reads it (TourStore, at the stream screen), and whether to write
    /// it back with this version:
    /// - this version's memory, or a later build's (back on this one after a downgrade): kept as it is,
    ///   nothing written, its version never lowered;
    /// - from `basicsSince` on (0.6's): the basics as they were (seen, skipped), What's New owed;
    /// - older, or with no version at all: the basics once more (nothing seen, not skipped); What's New
    ///   owed too on a device that had used Sill (something seen or skipped), and passed on a fresh
    ///   install, whose basics name what it needs.
    /// Idempotent: SwiftUI makes a TourStore at every StreamScreen init, and each reads what the first wrote.
    public static func upgraded(_ saved: TourMemory, savedVersion: Int?) -> (memory: TourMemory, write: Bool) {
        if let v = savedVersion, v >= version { return (saved, false) }   // this version's, or a later build's
        if let v = savedVersion, v >= basicsSince {
            var kept = saved
            kept.seen.remove(.whatsNew)
            return (kept, true)
        }
        let used = !saved.seen.isEmpty || saved.skipped
        return (TourMemory(seen: used ? [] : [.whatsNew]), true)
    }

    /// Next or Done passed a step.
    public static func passed(_ t: TourTopic, _ m: TourMemory) -> TourMemory {
        var memory = m
        memory.seen.insert(t)
        return memory
    }

    /// Skip: no automatic tour of the basics again on this device. Take the Tour still shows it.
    public static func skipped(_ m: TourMemory) -> TourMemory {
        var memory = m
        memory.skipped = true
        return memory
    }

    /// Skip on a card (Esc and VoiceOver's escape gesture are Skip too): in the automatic tour it
    /// turns the basics off for good on this device (`skipped`), and passes What's New when this run
    /// held it (it would come back alone next time); in Take the Tour it only closes the run, since the
    /// person asked for that one, and what the automatic tour still owes (the upright card, What's
    /// New) stays owed.
    public static func skip(_ run: TourRun, _ m: TourMemory) -> TourMemory {
        if run.replay { return m }
        let off = skipped(m)
        return run.steps.contains(.whatsNew) ? passed(.whatsNew, off) : off
    }

    // MARK: Sessions

    /// A new session's start. The automatic reconnect's session (a Wi-Fi drop, the Mac waking, an
    /// eviction after a trip to another app, Palmdesk.app relaunched) goes on with the last session's
    /// decisions, so someone who started at once is not walked through the tour when the picture
    /// comes back; unless the last one ended before its picture's decision, or in the middle of a
    /// run, which then comes back with a beat of its own. A session the person starts (a row's
    /// tap, pairing, a link, a launch) decides afresh.
    public static func nextSession(after last: TourSession, reconnected: Bool) -> TourSession {
        guard reconnected, last.decided, !last.running else { return TourSession() }
        return TourSession(decided: true, offered: last.offered, running: false)
    }

    // MARK: Runs

    /// The automatic tour: the steps owed, from the first.
    public static func run(owed list: [TourTopic]) -> TourRun? {
        guard let first = list.first else { return nil }
        return TourRun(steps: list, at: first, replay: false)
    }

    /// Take the Tour: the basics of the layout on screen (under VoiceOver, less what it leaves out),
    /// from `start` when the layout has it, else from the first. `start` What's New: its own run.
    public static func replay(_ layout: TourLayout, voiceOver: Bool, from start: TourTopic? = nil) -> TourRun? {
        if start == .whatsNew { return whatsNewRun }
        let list = steps(layout, voiceOver: voiceOver)
        guard let first = list.first else { return nil }
        let at = start.flatMap { list.contains($0) ? $0 : nil } ?? first
        return TourRun(steps: list, at: at, replay: true)
    }

    /// Settings › What's New: that card alone, in every layout.
    public static let whatsNewRun = TourRun(steps: [.whatsNew], at: .whatsNew, replay: true)

    /// Next or Done: the step showing is passed; the next step, or nil when that was the last.
    public static func next(_ run: TourRun) -> TourRun? {
        var moved = run
        moved.passed.insert(run.at)
        guard let i = run.steps.firstIndex(of: run.at), i + 1 < run.steps.count else { return nil }
        moved.at = run.steps[i + 1]
        return moved
    }

    /// A layout change mid-run (a rotation, a resize, the Duo folded): the run as the new layout
    /// has it, or nil when that layout has nothing left of it (the tour ends, nothing more saved).
    /// Its steps are the new layout's basics (Take the Tour: all of them; the automatic tour: those
    /// owed, and those this run passed, so the count goes on where it was), then What's New when the
    /// run holds it; Settings › What's New stays that card alone. The step on screen stays when the new
    /// layout has it; otherwise the next step after it that this run has not passed.
    public static func carry(_ run: TourRun, to layout: TourLayout, voiceOver: Bool, memory: TourMemory) -> TourRun? {
        let basics = run.steps == [.whatsNew] ? [] : steps(layout, voiceOver: voiceOver)
        let all = basics + (run.steps.contains(.whatsNew) ? [.whatsNew] : [])
        let list = run.replay ? all : all.filter { !memory.seen.contains($0) || run.passed.contains($0) }
        var carried = run
        carried.steps = list
        if list.contains(run.at) { return carried }
        guard let next = list.first(where: { $0 > run.at && !run.passed.contains($0) }) else { return nil }
        carried.at = next
        return carried
    }

    // MARK: Where the card goes

    /// From the screen's edges; the bottom one sits above the home indicator.
    public static let margin: CGFloat = 16
    /// Between a card and the targets it sits beside.
    public static let gap: CGFloat = 12
    public static let tailSize = CGSize(width: 16, height: 7)
    /// The tail's tip keeps this far from the card's corners, so its base stays on the straight edge.
    public static let tailCorner: CGFloat = 28
    /// Upright, a tail points down only at targets that begin this close below the card.
    public static let tailReach: CGFloat = 48
    /// The cutout is this much larger than its targets all round.
    public static let cutoutOutset: CGFloat = 4
    /// The least room beside its targets a card takes: its footer and a line or two of words at the
    /// largest text size. Only a smaller room (a tiny window) makes a card cover its targets.
    public static let minimumRoom: CGFloat = 200

    /// The card's width: 360 pt; 480 on a screen held sideways that is under 520 pt tall (a phone,
    /// the Duo's outer display), where height is what runs out; 560 at accessibility text sizes;
    /// never more than the screen less its margins, nor, across the book pose's fold, than the page
    /// its `targets` are on (DuoPosture.pageWidth), so the card stays beside them.
    public static func width(screen: CGSize, layout: TourLayout, accessibilityText: Bool, fold: FoldInfo = .inferred,
                      targets: CGRect? = nil) -> CGFloat {
        let short = layout == .landscape && screen.height < 520
        let preferred: CGFloat = accessibilityText ? 560 : (short ? 480 : 360)
        let page = DuoPosture.pageWidth(screenWidth: screen.width, margin: margin, fold: fold, for: targets) ?? .infinity
        return max(0, min(preferred, page, screen.width - 2 * margin))
    }

    /// The crease of the Duo half-folded upright, its laptop pose: on iOS 27.1 the top of the fold's
    /// real band; before it `ConnectLayout.topHalf`'s rule (taller than wide, 600 to 740 pt wide,
    /// under 1100 pt tall), where it is the portrait layout's own split (DuoPosture.crease). Nothing
    /// of the tour crosses it.
    public static func crease(_ screen: CGSize, _ fold: FoldInfo = .inferred) -> CGFloat? {
        guard let band = DuoPosture.crease(screen, fold) else { return nil }
        if case .inferred = fold { return band.top.rounded() }
        return band.top
    }

    /// The lit part: the step's targets as one rectangle, `cutoutOutset` larger all round and
    /// clipped to the screen.
    public static func cutout(_ targets: [CGRect], screen: CGSize) -> CGRect? {
        let found = targets.filter { !$0.isNull && !$0.isEmpty }
        guard let first = found.first else { return nil }
        let union = found.dropFirst().reduce(first) { $0.union($1) }
        let lit = union.insetBy(dx: -cutoutOutset, dy: -cutoutOutset).intersection(CGRect(origin: .zero, size: screen))
        return lit.isNull || lit.isEmpty ? nil : lit
    }

    /// The cutout's corner radius: the picture's 12 plus the outset; the bar's buttons (Settings for
    /// What's New too) and the laptop half's caps and pad, 20.
    public static func radius(_ topic: TourTopic) -> CGFloat {
        topic == .touch ? 16 : 20
    }

    /// Where the card goes, in the screen's space (§6.3). `card` is its width and the height its
    /// words want there; `targets` the union of what its step lights (nil before they are
    /// measured: centred in the picture); `stream` the picture's panel; `room`, with Larger Picture
    /// on a phone, the room the picture's frame sits at the top of, which counts as the picture's
    /// half (so a card can stand in the black under a short picture, its tail at row 1).
    ///
    /// - The picture's step: centred in the picture. Too tall for the picture, it grows toward the
    ///   top margin, then, upright without a crease, toward the bottom margin.
    /// - Sideways, a bar step: 12 pt below its targets, centred on them, with a tail up; too tall
    ///   for the room down to the bottom margin, as tall as that room, its words scrolling.
    /// - Upright: in the picture's half, so it never covers the laptop half it is about and never
    ///   crosses the crease; a lower step's bottom 12 pt above the picture's bottom, with a tail
    ///   down only when its targets begin within 48 pt and no crease lies between. Too tall for
    ///   that: it grows toward the top margin, then down to 12 pt above its targets (with a crease,
    ///   the picture's half), the same tail rule, its words scrolling past that.
    /// - A phone held upright has a short picture over its controls, whose rows sit in the middle
    ///   of the screen: a card too tall for the picture's pane stands 12 pt above its targets,
    ///   growing toward the top margin (from the top margin down, it would half cover a row), and
    ///   one that does not fit above them goes 12 pt under them when it fits there, or when the
    ///   room there is the larger (and holds a card), with a tail up, as sideways. The laptop
    ///   card's targets reach the bottom, so it stays above them.
    /// - A card never covers its own step's targets, so the lit control stays in view at every text
    ///   size; only a room beside them smaller than `minimumRoom` makes it grow over them (toward
    ///   the top sideways, toward the bottom margin upright), with no tail, `coversTargets`.
    /// - Past the whole screen less its margins (with a crease, the upper half), a card is as tall
    ///   as the room, and its words scroll.
    /// - The book pose (the Duo half-folded sideways, `info` its fold): a card that would cross the
    ///   fold goes onto the page its middle is on, or the other when only that one holds it.
    public static func place(card: CGSize, targets: CGRect?, isStream: Bool, screen: CGSize, layout: TourLayout,
                      stream: CGRect, room: CGRect? = nil, bottomInset: CGFloat, fold info: FoldInfo = .inferred) -> TourPlacement {
        let w = card.width
        let h = max(0, card.height)
        let top = margin
        let bottom = max(top, screen.height - margin - max(0, bottomInset))
        let fold = crease(screen, info)
        // Upright, how low a card goes while it stays in the picture's half: the picture's, or with
        // Larger Picture its room's, which a short picture leaves black below it.
        let half = room ?? stream
        let pictureBottom = min(bottom, max(top, min(half.maxY - gap, fold.map { $0 - margin } ?? .infinity)))

        func x(centredOn mid: CGFloat) -> CGFloat {
            DuoPosture.offTheFold(x: clamped(mid), width: w, screenWidth: screen.width, margin: margin, fold: info)
        }
        func clamped(_ mid: CGFloat) -> CGFloat {
            let lo = margin, hi = screen.width - margin - w
            return hi < lo ? (screen.width - w) / 2 : min(max(mid - w / 2, lo), hi)
        }
        func tip(_ card: CGRect, _ mid: CGFloat) -> CGFloat {
            card.width < 2 * tailCorner ? card.midX : min(max(mid, card.minX + tailCorner), card.maxX - tailCorner)
        }

        guard !isStream, let t = targets, !t.isNull, !t.isEmpty else {
            // The picture's step (or targets not measured yet): centred in the picture, then
            // toward the top; upright on a screen without a crease, also toward the bottom.
            let lowest = layout == .landscape ? bottom : pictureBottom
            let cardX = x(centredOn: stream.midX)
            if lowest - h >= top {
                let y = min(max(stream.midY - h / 2, top), lowest - h)
                return TourPlacement(card: CGRect(x: cardX, y: y, width: w, height: h), tail: nil)
            }
            let reach = layout.upright && fold == nil ? bottom : lowest
            return TourPlacement(card: CGRect(x: cardX, y: top, width: w, height: min(h, reach - top)), tail: nil)
        }

        let cardX = x(centredOn: t.midX)
        let lit = t.insetBy(dx: -cutoutOutset, dy: -cutoutOutset)
        if layout == .landscape {
            // Below the bar's targets, as tall as its words or as the room down to the bottom
            // margin; only a room too small for a card makes it grow toward the top, over them.
            let below = t.maxY + gap
            let room = bottom - below
            if h <= room || room >= minimumRoom {
                let rect = CGRect(x: cardX, y: below, width: w, height: min(h, room))
                return TourPlacement(card: rect, tail: TourTail(edge: .up, x: tip(rect, t.midX)))
            }
            let y = max(top, bottom - h)
            let rect = CGRect(x: cardX, y: y, width: w, height: min(h, bottom - y))
            return TourPlacement(card: rect, tail: nil, coversTargets: rect.intersects(lit))
        }

        // Upright: a tail down only at targets that begin within 48 pt, with no crease between.
        func tailDown(_ rect: CGRect) -> TourTail? {
            let reaches = t.minY >= rect.maxY && t.minY - rect.maxY <= tailReach
            let noFold = fold.map { !(rect.maxY <= $0 && $0 <= t.minY) } ?? true
            return reaches && noFold ? TourTail(edge: .down, x: tip(rect, t.midX)) : nil
        }
        // Its bottom 12 pt above the picture's bottom while it fits in the picture's half.
        if pictureBottom - h >= top {
            let rect = CGRect(x: cardX, y: pictureBottom - h, width: w, height: h)
            return TourPlacement(card: rect, tail: tailDown(rect))
        }
        // Too tall: from the top margin down to 12 pt above its targets (with a crease, the
        // picture's half); on a phone under its targets when it fits there, or when that room is
        // the larger; only a room too small for a card makes it grow toward the bottom margin, over
        // them.
        let above = fold == nil ? min(bottom, max(top, t.minY - gap)) : pictureBottom
        if layout == .phone && h > above - top {
            let under = t.maxY + gap
            let room = bottom - under
            if h <= room || (room > above - top && room >= minimumRoom) {
                let rect = CGRect(x: cardX, y: under, width: w, height: min(h, room))
                return TourPlacement(card: rect, tail: TourTail(edge: .up, x: tip(rect, t.midX)))
            }
        }
        if fold != nil || h <= above - top || above - top >= minimumRoom {
            // A phone's card stands on its targets; the halves' grows from the top margin, over the
            // picture, which is the most room there is.
            let y = layout == .phone ? max(top, above - h) : top
            let rect = CGRect(x: cardX, y: y, width: w, height: min(h, above - top))
            return TourPlacement(card: rect, tail: tailDown(rect))
        }
        let rect = CGRect(x: cardX, y: top, width: w, height: min(h, bottom - top))
        return TourPlacement(card: rect, tail: nil, coversTargets: rect.intersects(lit))
    }

    // MARK: The words (§7)

    public static let skipTitle = "Skip"
    public static let nextTitle = "Next"
    public static let doneTitle = "Done"
    public static let skipHint = "Ends the tour. Take the Tour in Settings shows it again."
    /// What's New's own button where Skip would be (its card is always a run's last): Done, then Settings.
    public static let openSettingsTitle = "Open Settings"
    public static let openSettingsHint = "Closes this and opens Settings."
    /// Settings' tour group, this device's part, before the version: Take the Tour, then What's New.
    public static let takeTourTitle = "Take the Tour"
    public static func takeTourHint(device: String) -> String { "Shows how to use Palmstation on this \(device)." }
    public static let whatsNewTitle = "What’s New"
    public static let whatsNewHint = "Shows what Palmstation \(whatsNewRelease) adds."
    /// Under the group, for both rows.
    public static func takeTourFootnote(device: String) -> String {
        "A short tour of Palmstation’s controls on this \(device), and what’s new in Palmstation \(whatsNewRelease)."
    }

    /// The release What's New is about: its card's title and the Settings row's words. A release that
    /// brings a new What's New changes it, `whatsNewRows` and `version` together.
    public static let whatsNewRelease = "0.7"

    /// The picture's card in Trackpad mode (TouchMode.trackpad).
    public static let trackpadCardTitle = "The Picture Is a Trackpad"

    /// The title as VoiceOver reads it: its place in the run, when the run has more than one card.
    public static func spokenTitle(_ copy: TourCopy, index: Int, count: Int) -> String {
        count > 1 ? "\(copy.title), step \(index + 1) of \(count)" : copy.title
    }

    /// A step's card. ‹Mac› is the Mac's name ("your Mac" when there is none yet); ‹device› is
    /// "iPad" or "iPhone". Under VoiceOver the rows that name a gesture say VoiceOver's way instead,
    /// or go (the trackpad's, and the picture's hold, then drag: the trackpad and the picture are no
    /// accessibility elements, and VoiceOver has no drag or hold of its own). `keysOnItsSide`: the
    /// iPhone Duo open (its inner display), which shows the keys and the trackpad with the device
    /// turned on its side, so its words say so where an iPhone's say upright. `thumbnails`: false for
    /// a phone with Larger Picture in effect (a window streaming with the switch on), whose bar card
    /// is about Apps where the thumbnails were. `features`: what this Mac and this device have now;
    /// a row about what they lack is left out or worded for that.
    ///
    /// Tour version 3 (0.7; Noah, 2026-11-29: "Want it to be sleeker"): one idea a card, at most four rows
    /// on a basic and five on What's New, each in the words of the screen it is about (a control's name as
    /// its button or row writes it). Gone from the basics, to their own rows' footnotes in Settings and the
    /// support page: the three-finger swipes, Virtual Display and Aa, Keyboard and a hardware keyboard, the
    /// clipboard, Send Audio and Mute, Reverse Scrolling, Hold to Show Window Controls, Larger Picture.
    public static func copy(_ t: TourTopic, _ layout: TourLayout, mac: String, device: String,
                     hostOS: String? = nil, voiceOver: Bool, firstOfRun: Bool, keysOnItsSide: Bool = false, thumbnails: Bool = true,
                     features: TourFeatures) -> TourCopy {
        let mac = mac.isEmpty ? HostWords.your(hostOS) : mac
        let iPad = device == "iPad"
        let windows = hostOS == "windows"
        let caps = windows ? "ctrl, alt and shift" : "cmd, opt, ctrl and shift"
        let capsSpoken = windows ? "Control, Alt and Shift" : "Command, Option, Control and Shift"
        let copyKey = windows ? "ctrl" : "cmd"
        let copyKeySpoken = windows ? "Control" : "Command"
        let keySymbol = windows ? "keyboard" : "command"
        // The Settings button's place, which Settings and What's New light.
        let settingsHint = layout == .phone ? "The last button in the row under the picture." : "The last button in the bar."
        switch t {
        case .touch where features.trackpadMode == true:
            // Trackpad mode (TouchMode, #178; set A's card for the old tour, 7a9417cb, in this tour's four rows): the
            // whole picture is a trackpad, so its card says what the trackpad does there, and the pinch, which zooms
            // nothing while the trackpad lies over the picture, has no row. Each tap shares a row with its drag. On an
            // iPad the Apple Pencil still clicks and drags where it touches (TouchMode.taker: only a finger is the
            // trackpad's). The subtitle and the hint are direct touch's: the same picture.
            var direct = features
            direct.trackpadMode = false
            let touch = copy(.touch, layout, mac: mac, device: device, voiceOver: voiceOver, firstOfRun: firstOfRun,
                             keysOnItsSide: keysOnItsSide, thumbnails: thumbnails, features: direct)
            var rows = [row("hand.point.up.left", [strong("Drag"), plain(" to move the pointer, "), strong("tap"), plain(" to click where it is.")]),
                        row("hand.tap", [strong("Tap with two fingers"), plain(" to right-click, "), strong("drag with two fingers"), plain(" to scroll.")]),
                        row("hand.draw", [strong("Touch and hold"), plain(", "), strong("then drag"), plain(", to move a window or select text.")])]
            if iPad { rows.append(row("applepencil", [strong("Apple Pencil"), plain(" still clicks and drags where it touches.")])) }
            return TourCopy(title: trackpadCardTitle, subtitle: touch.subtitle, rows: rows, hint: touch.hint)
        case .touch:
            // The hold's row follows this device's Hold, Then Drag (TouchHold, PR #292): on, the default since
            // Noah's 2026-11-20, the drag after the scroll; off, the drag's row is the scroll's alone.
            var rows = [row("hand.tap", [strong("Tap"), plain(" to click, "), strong("touch and hold"), plain(" to right-click.")]),
                        features.holdThenDrag
                            ? row("hand.draw", [strong("Drag"), plain(" to scroll, or "), strong("hold, then drag"), plain(" to move a window or select text.")])
                            : row("hand.draw", [strong("Drag"), plain(" to scroll.")]),
                        // Pinch to zoom (StreamZoom, PR #196): this device's alone, 1× to 5× about the pinch. Under
                        // Pinch's Zoom on ‹Mac› (PinchRouting, PR #261) the pinch is the Mac's instead, and with
                        // Rotate on ‹Mac› a turn too.
                        features.pinchOnMac
                            ? row("plus.magnifyingglass", features.rotateOnMac
                                ? [strong("Pinch"), plain(" or "), strong("turn two fingers"), plain(" to zoom or rotate what’s under them on \(mac), as its trackpad would.")]
                                : [strong("Pinch"), plain(" to zoom what’s under your fingers on \(mac), as its trackpad would.")])
                            : row("plus.magnifyingglass", [strong("Pinch"), plain(" to zoom in, up to 5×.")])]
            if iPad { rows.append(row("applepencil", [strong("Apple Pencil"), plain(" works as a mouse.")])) }
            let hint: String
            switch layout {
            case .landscape: hint = "The picture of \(mac) fills the screen below the bar."
            case .portrait: hint = "The picture of \(mac) fills the top half of the screen."
            case .phone: hint = "The picture of \(mac) is at the top of the screen."
            }
            return TourCopy(title: "Tap, Hold, Drag and Pinch", subtitle: "What you do here happens on \(mac).", rows: rows, hint: hint)
        case .bar:
            var rows: [TourRow]
            // A phone with Larger Picture has no thumbnails: windows come from Apps, which shows an
            // open app's next window when it is chosen again (AppDrawer).
            if layout == .phone && !thumbnails {
                rows = [voiceOver
                    ? row("magnifyingglass", [strong("Apps"), plain(" lists the apps on \(mac). Choose an open one again for its next window.")])
                    : row("magnifyingglass", [strong("Apps"), plain(" lists the apps on \(mac): tap an open one again for its next window.")])]
            } else if voiceOver {
                rows = [row("hand.point.up.left", [strong("Each window"), plain(" has actions: close, minimize, full screen, and move left or right. Swipe up or down to hear them.")])]
            } else {
                rows = [row("hand.point.up.left", [strong("Touch and hold"), plain(" a window to close, minimize or move it.")])]
            }
            // The Menus button (MacMenuButton): only while it is on screen.
            if features.menus {
                rows.append(row("filemenu.and.selection", [strong("Menus"), plain(" has the menu bar of the app you’re using.")]))
            }
            // The Desktop button (DesktopDisplays, PR #355): with two stops or more, a tap while the Desktop
            // streams steps to the next, the Mac's main screen first and the Virtual Desktop last (#408).
            let again = voiceOver ? "choose it again" : "tap it again"
            if features.desktopStops < 2 {
                rows.append(row("desktopcomputer", [strong("Desktop"), plain(" shows \(mac)’s whole screen.")]))
            } else if features.virtualDesktopStop {
                rows.append(row("desktopcomputer", [strong("Desktop"), plain(" shows \(mac)’s screens, the Virtual Desktop last: \(again) for the next.")]))
            } else {
                rows.append(row("desktopcomputer", [strong("Desktop"), plain(" shows \(mac)’s screens: \(again) for the next one.")]))
            }
            let hint: String
            switch layout {
            case .landscape: hint = "In the bar at the top, from the windows to Desktop."
            case .portrait: hint = "In the bar below the picture, from the windows to Desktop."
            case .phone where !thumbnails: hint = features.menus ? "Under the picture, in the row of buttons: Apps, Menus and Desktop."
                                                                 : "Under the picture, in the row of buttons: Apps and Desktop."
            case .phone: hint = features.menus ? "Under the picture: Desktop in the first row, the windows and Menus in the second."
                                               : "Under the picture: Desktop in the first row, the windows in the second."
            }
            return TourCopy(title: "Windows and Desktop", subtitle: nil, rows: rows, hint: hint)
        case .settings:
            // Settings is a whole-screen pane (#393): the Mac's part, then this device's. Full Screen (#360) and its
            // way back, while it can hide the controls here; where Disconnect is; the tour's own rows.
            var rows: [TourRow] = []
            // Its row's and its hint's own words (FullScreenPolicy.Copy), VoiceOver's way back for VoiceOver.
            if features.fullScreen {
                let back = voiceOver ? "The \(FullScreenPolicy.Copy.action) action, or the escape gesture, brings them back." : FullScreenPolicy.Copy.hintLine
                rows.append(row("arrow.up.left.and.arrow.down.right", [strong(FullScreenPolicy.Copy.rowTitle), plain(" hides Palmstation’s controls. " + back)]))
            }
            rows.append(row("xmark.circle", [strong("Disconnect"), plain(" is at the bottom of Settings.")]))
            rows.append(row("questionmark.circle", [strong(takeTourTitle), plain(" and "), strong(whatsNewTitle), plain(" are there too.")]))
            if layout == .landscape {
                let turn = keysOnItsSide ? "Turn your \(device) on its side" : "Hold your \(device) upright"
                rows.append(row(iPad ? "ipad" : "iphone", [strong(turn), plain(" for a trackpad and keys.")]))
            }
            return TourCopy(title: "Settings", subtitle: "\(mac)’s settings, then this \(device)’s.", rows: rows, hint: settingsHint)
        case .laptop where layout == .phone && features.trackpadOff:
            // The trackpad off (PhonePortraitLayout.trackpadOff): no key row or trackpad on screen, so the card is
            // about the button that brings them back, and where the keys are meanwhile.
            let tap = voiceOver ? "Choose" : "Tap"
            let rows = [row("hand.point.up.left", [strong(PhonePortraitLayout.trackpadTitle), plain(" is off: the picture takes its room. \(tap) it to bring the trackpad and the keys back.")]),
                        row(keySymbol, [strong(caps), plain(" come up with the keyboard.")],
                            spoken: "\(capsSpoken) come up with the keyboard.")]
            // Only a phone held upright turns its trackpad off.
            return TourCopy(title: "Keys and Trackpad", subtitle: firstOfRun ? "Upright, Palmstation adds keys and a trackpad." : nil, rows: rows,
                            hint: "In the row of buttons under the picture, before Settings.")
        case .laptop:
            var rows: [TourRow]
            if voiceOver {
                rows = [row(keySymbol, [strong(caps), plain(" stay on for the next key: \(copyKey), then C, copies.")],
                            spoken: "\(capsSpoken) stay on for the next key: \(copyKeySpoken), then C, copies.")]
            } else {
                rows = [row(keySymbol, [strong(caps), plain(" stay on for the next key or click: tap \(copyKey), then C, to copy.")],
                            spoken: "\(capsSpoken) stay on for the next key or click: tap \(copyKeySpoken), then C, to copy."),
                        row("cursorarrow.click.2", [strong("Tap with two fingers"), plain(" on the trackpad to right-click.")]),
                        row("hand.draw", [strong("Touch and hold"), plain(" the trackpad, "), strong("then drag"), plain(", to move a window or select text.")])]
            }
            // An iPhone's key row (PhoneKeyRow): Arrow Keys, where the card lights it.
            if layout == .phone, let on = features.arrowKeys {
                rows.append(arrowKeysRow(on: on, voiceOver: voiceOver, in: "this row"))
            }
            let subtitle = keysOnItsSide ? "On its side, Palmstation adds keys and a trackpad." : "Upright, Palmstation adds keys and a trackpad."
            let hint: String
            switch layout {
            case .landscape, .portrait: hint = "Below the bar: the row of keys, then the trackpad."
            case .phone: hint = thumbnails ? "Under the windows: the row of keys, then the trackpad." : "Under the buttons: the row of keys, then the trackpad."
            }
            return TourCopy(title: "Keys and Trackpad", subtitle: firstOfRun ? subtitle : nil, rows: rows, hint: hint)
        case .whatsNew:
            return TourCopy(title: "What’s New in Palmstation \(whatsNewRelease)", subtitle: nil,
                            rows: whatsNewRows(mac: mac, device: device, hostOS: hostOS, voiceOver: voiceOver, features: features), hint: settingsHint)
        }
    }

    /// What's New in Sill 0.7: five rows at most, a release replaces them all (tour-pass, 2026-12-08; Noah the same
    /// day: the row for the Virtual Desktop's 5 or 30 seconds out, so the card fits the open Duo held upright). In this order: the Virtual Desktop (#408, #395) with its apps (#452);
    /// this device's Touch Mode (#178), Hold to Lock Modifiers (#268); then, where those leave room, Start Recording (#284) and
    /// Send Files and Send Photos (#391); last, darkening the Mac's screen (#400). Each row names its feature as the
    /// screen does and says where its switch is: "in Settings" for this device's pane, Sill on ‹Mac› and its Settings
    /// tab for a Mac's own. A row about what this device or this Mac cannot use is left out: Touch Mode under
    /// VoiceOver (the picture is no accessibility element) and where it is not offered, the Mac's own rows for a Mac without the Virtual Desktop's setting (a Sill for Mac before 0.7, which
    /// the Virtual Desktop's row tells to update), Send Files where this session cannot send. 0.7's earlier rows went
    /// to the basics (Hold, Then Drag on the picture's card, Arrow Keys on an iPhone's keys card) or to their own
    /// footnotes in Settings (Hide Thumbnails While Typing; Sill for Mac with no screen, and its lock when the last
    /// device leaves).
    public static func whatsNewRows(mac: String, device: String, hostOS: String? = nil, voiceOver: Bool, features f: TourFeatures) -> [TourRow] {
        var rows: [TourRow] = []
        // StreamProtocol's VirtualDesktopWords.name, which the check holds it to: the app's TourPolicy imports no StreamProtocol.
        let vd = "Virtual Desktop"
        // The Virtual Desktop (#408): this device as another screen for the Mac, the Desktop button's last stop. With
        // Open Apps on the Virtual Desktop on (#452, the default), an app opened from the Apps list while there opens
        // there (VirtualDesktopWords.appsFootnote).
        switch f.virtualDesktop {
        case true?:
            let apps = f.virtualDesktopApps == true
            rows.append(voiceOver
                ? row("rectangle.dashed", [strong(vd), plain(" makes this \(device) another screen for \(mac): "), strong("Desktop"),
                                           plain(apps ? " reaches it, and apps open there." : " reaches it.")])
                : row("rectangle.dashed", [strong(vd), plain(" makes this \(device) another screen for \(mac). Tap "), strong("Desktop"),
                                           plain(apps ? " to reach it; apps open there." : " to reach it.")]))
        case false?:
            rows.append(row("rectangle.dashed", [strong(vd), plain(", in Settings, makes this \(device) another screen for \(mac).")]))
        case nil:
            rows.append(row("rectangle.dashed", [strong(vd), plain(": update Palmstation on \(mac) to make this \(device) another screen for it.")]))
        }
        let newMac = f.virtualDesktop != nil
        // Touch Mode (#178): a touch on the picture, which VoiceOver has no way to make.
        if let trackpad = f.trackpadMode, !voiceOver {
            rows.append(trackpad
                ? row("hand.point.up.left", [strong(touchModeTitle), plain(" is \(TouchMode.trackpad.title): the picture works as \(mac)’s trackpad.")])
                : row("hand.point.up.left", [strong(touchModeTitle), plain(", in Settings: choose \(TouchMode.trackpad.title) to use the picture as \(mac)’s trackpad.")]))
        }
        // Hold to Lock Modifiers (#268), off by default; VoiceOver locks a cap with its action instead of a hold.
        let caps = hostOS == "windows" ? "ctrl, alt or shift" : "cmd, opt, ctrl or shift"
        let capsSpoken = hostOS == "windows" ? "Control, Alt or Shift" : "Command, Option, Control or Shift"
        switch (f.holdToLock, voiceOver) {
        case (true, false):
            rows.append(row("lock.fill", [strong(holdToLockTitle), plain(" is on: hold \(caps) a second to keep it on.")],
                            spoken: "\(holdToLockTitle) is on: hold \(capsSpoken) a second to keep it on."))
        case (false, false):
            rows.append(row("lock.fill", [strong(holdToLockTitle), plain(", in Settings: hold \(caps) a second to keep it on.")],
                            spoken: "\(holdToLockTitle), in Settings: hold \(capsSpoken) a second to keep it on."))
        case (true, true):
            rows.append(row("lock.fill", [strong(holdToLockTitle), plain(" is on: \(capsSpoken) can lock with their \(holdToLockAction) action.")]))
        case (false, true):
            rows.append(row("lock.fill", [strong(holdToLockTitle), plain(", in Settings, lets \(capsSpoken) lock until released.")]))
        }
        // Darkening the Mac's screen (#400): Sill for Mac's Settings › Devices. Last; set B's rows go before it.
        let darken = newMac
            ? row("eye.slash", [strong("Darken"), plain(" \(mac)’s screen while you use it: Palmstation on \(mac), Settings › \(macDevicesTab).")])
            : nil
        // Set B, where the five leave room: Start Recording (#284, every Mac), then Send Files and Send Photos (#391,
        // where this session may send).
        var room = 5 - rows.count - (darken == nil ? 0 : 1)
        if room > 0 {
            rows.append(row("record.circle", [strong(startRecordingTitle), plain(", in Settings, records the picture to \(recordingsFolder).")]))
            room -= 1
        }
        if room > 0, f.files {
            rows.append(row("square.and.arrow.up", [strong("Send Files"), plain(" and "), strong("Send Photos"), plain(", in Settings, send them to \(mac).")]))
        }
        if let darken { rows.append(darken) }
        return rows
    }

    /// Settings' and Sill for Mac's names What's New gives, each as its own screen writes it; the check holds them
    /// to their sources' words (HostSettingsPanel's Touch Mode row, ModifierLock.Copy, RecordingPolicy.Copy, the Mac's
    /// SettingsWindow tabs), which this file does not compile with.
    public static let touchModeTitle = "Touch Mode"
    public static let holdToLockTitle = "Hold to Lock Modifiers"
    /// ModifierLock.Copy.lockAction: a cap's accessibility action with the switch on.
    public static let holdToLockAction = "Lock until released"
    public static let startRecordingTitle = "Start Recording"
    public static let recordingsFolder = "Files › Palmdesk Recordings"
    public static let macDevicesTab = "Privacy & Security"

    /// Arrow Keys (PhoneKeyRow, #410), on the laptop card (`this row`, the one it lights) and What's New (`the
    /// key row`): off, where it is and what it adds; on, how to reach them. VoiceOver hears the arrows' names.
    private static func arrowKeysRow(on: Bool, voiceOver: Bool, in place: String) -> TourRow {
        let name = PhoneKeyRow.Copy.title
        if on {
            return voiceOver
                ? row("arrowkeys", [strong(name), plain(" is on: the arrow keys follow shift in \(place).")])
                : row("arrowkeys", [strong(name), plain(" is on: swipe \(place) for \(arrows).")],
                      spoken: "\(name) is on: swipe \(place) for the arrow keys.")
        }
        return row("arrowkeys", [strong(name), plain(", in Settings, adds \(arrows) to \(place).")],
                   spoken: "\(name), in Settings, adds the arrow keys to \(place).")
    }

    /// The four arrows as one word that never breaks (no-break spaces between them): on Noah's iPhone 15 Pro
    /// the card's line ended after the third and left the last arrow on a line of its own (2026-11-29).
    public static let arrows = "←\u{00A0}↓\u{00A0}↑\u{00A0}→"

    private static func strong(_ text: String) -> TourSpan { TourSpan(text: text, strong: true) }
    private static func plain(_ text: String) -> TourSpan { TourSpan(text: text, strong: false) }
    /// A row, read by VoiceOver as its words unless `spoken` says otherwise.
    private static func row(_ symbol: String, _ spans: [TourSpan], spoken: String? = nil) -> TourRow {
        TourRow(symbol: symbol, spans: spans, spoken: spoken ?? spans.map(\.text).joined())
    }
}
