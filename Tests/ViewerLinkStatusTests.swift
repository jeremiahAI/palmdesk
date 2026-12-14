import XCTest
import StreamProtocol
@_spi(iOSApp) import SillClientCore
@testable import SillViewerKit

/// The Mac viewer's link line, away line and locked host's cover (StreamStatus.swift, StreamSettingsPanel.swift), from
/// fake signals: the same words the phones show for the same kind 16 and window list.
final class ViewerLinkStatusTests: XCTestCase {
    private let awayRunning = AwayQuality(homeBitrate: QualityPreset.pro.rawValue, homeCaptureScale: 2,
                                          awayBitrate: QualityPreset.low.rawValue, awayCaptureScale: 1,
                                          thisConnectionAway: true, awayRunning: true)
    private let awayHeld = AwayQuality(homeBitrate: QualityPreset.pro.rawValue, homeCaptureScale: 2,
                                       awayBitrate: QualityPreset.low.rawValue, awayCaptureScale: 1,
                                       thisConnectionAway: true, awayRunning: false)
    private let home = AwayQuality(homeBitrate: QualityPreset.pro.rawValue, homeCaptureScale: 2,
                                   awayBitrate: QualityPreset.low.rawValue, awayCaptureScale: 1,
                                   thisConnectionAway: false, awayRunning: false)
    private let behind = LinkReport(state: LinkReport.behind, withheldPerSecond: 20, bitrate: QualityPreset.balanced.rawValue,
                                    suggestedBitrate: QualityPreset.low.rawValue, suggestedCaptureScale: 1)

    private func host(away: AwayQuality? = nil, link: LinkReport? = nil, os: String? = nil) -> HostSettingsState {
        var s = HostSettingsState(settings: StreamSettings(maxFPS: 60, bitrate: link?.bitrate ?? QualityPreset.balanced.rawValue,
                                                           captureScale: 2, prioritizeSpeed: false, virtualDisplay: false,
                                                           directWireless: true, sendAudio: nil, virtualDesktop: nil, virtualDesktopApps: nil),
                                  persistent: true, virtualDisplayAvailable: true, virtualDisplayNote: nil, softwareEncoder: false)
        s.away = away; s.link = link; s.os = os
        return s
    }
    private func settings(_ h: HostSettingsState, remoteAccess: Bool = false) -> ViewerSettings {
        ViewerSettings(host: h, shown: h.settings, pending: [], problem: nil, hostName: "Studio", hasSound: false,
                       muted: false, waitedLong: false, remoteAccessOn: remoteAccess)
    }

    func testAwayLineOnTheChipAndInThePopover() {
        let s = ViewerLinkStatus(host: host(away: awayRunning), hostName: "Studio", lockView: false)
        XCTAssertEqual(s.away?.text, "Away: Low\u{a0}·\u{a0}Standard")
        XCTAssertEqual(settings(host(away: awayRunning)).awayLine, "Away: Low\u{a0}·\u{a0}Standard")
        XCTAssertTrue(settings(host(away: awayHeld)).awayLine?.hasPrefix("Home quality: Pro") == true,
                      "away while a device at home is connected: the home quality, and why")
        XCTAssertNil(ViewerLinkStatus(host: host(away: home), hostName: "Studio", lockView: false).away, "at home: nothing")
        XCTAssertNil(ViewerLinkStatus(host: host(), hostName: "Studio", lockView: false).away, "a host without away: nothing")
        XCTAssertEqual(settings(host(away: awayRunning)).awayNote,
                       "Away from home, Studio streams at what you choose here and keeps it for next time. At home it goes back to Pro\u{a0}·\u{a0}Retina.")
        XCTAssertEqual(settings(host(away: home), remoteAccess: true).awayNote, "Away from home, Studio streams at Low\u{a0}·\u{a0}Standard.")
    }

    func testLinkLineAndCalloutWhileBehind() {
        let s = ViewerLinkStatus(host: host(away: awayRunning, link: behind), hostName: "Studio", lockView: false)
        XCTAssertEqual(s.streamLine, "The link can’t keep up with Balanced. Lower it in Settings.")
        XCTAssertEqual(s.streamLineLines, 2)
        let callout = settings(host(away: awayRunning, link: behind)).linkCallout
        XCTAssertEqual(callout?.button?.title, "Use Low\u{a0}·\u{a0}Standard")
        XCTAssertEqual(callout?.button?.change, HostSettingsChange(bitrate: QualityPreset.low.rawValue, captureScale: 1),
                       "the button sends the host's suggestion, as the phones' does")
        let held = settings(host(away: awayHeld, link: behind)).linkCallout
        XCTAssertNil(held?.button, "a device at home keeps the home quality: nothing to pick")
        XCTAssertEqual(ViewerLinkStatus(host: host(away: awayHeld, link: behind), hostName: "Studio", lockView: false).streamLine,
                       "The link to Studio can’t keep up.")
        XCTAssertEqual(ViewerLinkStatus(host: host(away: awayHeld, link: behind), hostName: "", lockView: false, pc: true).streamLine,
                       "The link to the PC can’t keep up.", "a PC host with no name yet is the PC, not the Mac")
        let stalled = LinkReport(state: LinkReport.stalled, withheldPerSecond: 0, bitrate: QualityPreset.balanced.rawValue)
        XCTAssertNil(ViewerLinkStatus(host: host(link: stalled), hostName: "Studio", lockView: false).streamLine, "stalled is the host's alone")
        XCTAssertNil(settings(host(link: stalled)).linkCallout)
        XCTAssertNil(ViewerLinkStatus(host: nil, hostName: "Studio", lockView: false).streamLine)
    }

    func testOffConsoleViewTakesTheLinksPlace() {
        let s = ViewerLinkStatus(host: host(link: behind), hostName: "Studio", lockView: true)
        XCTAssertEqual(s.streamLine, LockedMac.viewLine)
        XCTAssertEqual(s.streamLineLines, 3)
    }

    func testLinkLineTiming() {
        // The phones' LinkLine, as the window drives it: at once, a 2 s linger, gone at once under the popover.
        var line = LinkLine()
        XCTAssertEqual(line.update(report: "behind", allowed: true, now: 0), "behind", "said once as it shows")
        XCTAssertTrue(line.visible)
        XCTAssertNil(line.update(report: nil, allowed: true, now: 1))
        XCTAssertTrue(line.visible, "lingers after the report clears")
        XCTAssertEqual(line.recheckAt, 3)
        _ = line.update(report: nil, allowed: true, now: 3)
        XCTAssertFalse(line.visible)
        _ = line.update(report: "behind", allowed: false, now: 4)
        XCTAssertFalse(line.visible, "hidden while the picker or the popover is open")
    }

    func testLockedHostCover() {
        // The phones' rule: a locked screen streams its lock screen (no cover); another user covers; then Unlocking….
        XCTAssertNil(LockedMac.shade(nil, list: .screenLocked, view: false))
        let other = LockedMac.shade(nil, list: .otherUser, view: false)
        XCTAssertEqual(other, .locked(.otherUser))
        XCTAssertNil(LockedMac.shade(nil, list: .otherUser, view: true), "the off-console view's picture is live")
        let unlocking = LockedMac.shade(other, list: nil, view: false)
        XCTAssertEqual(unlocking, .unlocking)
        XCTAssertEqual(LockedMac.shade(unlocking, frameIsKeyframe: false), .unlocking)
        XCTAssertNil(LockedMac.shade(unlocking, frameIsKeyframe: true), "the first keyframe ends it")
        XCTAssertEqual(LockedMac.title(mac: "Studio", shade: .unlocking), "Unlocking…")
        XCTAssertEqual(LockShadeView.words(LockedMac.title(mac: "Studio", shade: .locked(.otherUser)), pc: true),
                       "Another user started controlling this PC.")
        XCTAssertEqual(LockShadeView.words(LockedMac.title(mac: "Studio", shade: .locked(.otherUser)), pc: false),
                       "Another user started controlling this Mac.")
    }
}
