import XCTest
import StreamProtocol
@_spi(iOSApp) import SillClientCore
@testable import SillViewerKit

/// The Mac viewer's Stream Settings popover (StreamSettingsPanel.swift): what each row shows, and that a control
/// sends exactly the phones' change through the phones' ledger.
final class ViewerSettingsTests: XCTestCase {
    private func state(sendAudio: Bool? = true, vdAvailable: Bool = true, virtualDisplay: Bool = false,
                       paired: Bool? = true, virtualDesktop: Bool? = false, persistent: Bool = true) -> HostSettingsState {
        var s = HostSettingsState(settings: StreamSettings(maxFPS: 60, bitrate: QualityPreset.balanced.rawValue, captureScale: 2,
                                                           prioritizeSpeed: false, virtualDisplay: virtualDisplay, directWireless: true,
                                                           sendAudio: sendAudio, virtualDesktop: virtualDesktop,
                                                           virtualDesktopApps: virtualDesktop == nil ? nil : true),
                                  persistent: persistent, virtualDisplayAvailable: vdAvailable,
                                  virtualDisplayNote: vdAvailable ? nil : "Needs --virtual-display.",
                                  softwareEncoder: false, sessionPaired: paired)
        s.virtualDesktopState = virtualDesktop == nil ? nil : VirtualDesktopState(available: true, shown: false)
        return s
    }
    private func model(_ s: HostSettingsState?, pending: Set<SettingsField> = [], waited: Bool = false) -> ViewerSettings {
        ViewerSettings(host: s, shown: s?.settings, pending: pending, problem: nil, hostName: "Studio",
                       hasSound: s?.settings.sendAudio != nil, muted: false, waitedLong: waited)
    }

    func testLoadingThenOlderHost() {
        XCTAssertEqual(model(nil).phase, .loading)
        XCTAssertEqual(model(nil, waited: true).phase, .older, "no settings after a while: a host too old to take them")
        XCTAssertEqual(model(state()).phase, .ready)
    }

    func testStreamRowsShowTheHostsValues() {
        let m = model(state())
        XCTAssertEqual(m.bitrate, QualityPreset.balanced.rawValue)
        XCTAssertEqual(m.qualityName, "Balanced")
        XCTAssertEqual(m.qualities.map(\.bitrate), QualityPreset.allCases.map(\.rawValue), "exactly the host menu's choices")
        XCTAssertEqual(m.captureScale, 2)
        XCTAssertEqual(m.maxFPS, 60)
    }

    func testPCHostGetsItsOwnChoices() {
        var s = state()
        s.os = "windows"
        s.settings.captureScale = 0.75
        s.settings.maxFPS = 30
        s.settings.bitrate = 15_000_000
        let m = model(s)
        XCTAssertEqual(m.scales.map(\.value), [0.5, 0.75, 1], "a PC host's Half, three quarters and Full")
        XCTAssertEqual(m.rates, [30, 60, 120])
        XCTAssertEqual(m.qualities.map(\.bitrate), [8_000_000, 15_000_000, 40_000_000])
        XCTAssertEqual(m.qualityName, "Standard")
        XCTAssertEqual(model(state()).scales.map(\.value), [2, 1], "a Mac's Retina and Standard")
        XCTAssertEqual(model(state()).rates, [60, 120])
    }

    func testHandSetBitrateIsShownNeverOffered() {
        var s = state()
        s.settings.bitrate = 12_000_000
        let m = model(s)
        XCTAssertEqual(m.qualities.last?.bitrate, 12_000_000)
        XCTAssertEqual(m.qualities.count, QualityPreset.allCases.count + 1)
    }

    func testVirtualDisplayDisabledOnlyWhileOffAndUnavailable() {
        XCTAssertNil(model(state(vdAvailable: false)).virtualDisplay, "a Mac's command-line remedy is no row")
        var windows = state(vdAvailable: false)
        windows.os = "windows"
        XCTAssertEqual(model(windows).virtualDisplay?.enabled, false, "a Windows host's driver note stays, disabled")
        XCTAssertEqual(model(windows).virtualDisplay?.note, "Needs --virtual-display.")
        XCTAssertEqual(model(state(vdAvailable: false, virtualDisplay: true)).virtualDisplay?.enabled, true, "on can always be turned off")
        XCTAssertEqual(model(state()).virtualDisplay?.enabled, true)
    }

    func testVirtualDesktopOnlyFromAPairedSession() {
        XCTAssertNil(model(state(virtualDesktop: nil)).virtualDesktop, "a host without it shows no row")
        let unpaired = model(state(paired: false)).virtualDesktop
        XCTAssertEqual(unpaired?.enabled, false)
        XCTAssertEqual(unpaired?.note, VirtualDesktopWords.unpaired(mac: "Studio"))
        XCTAssertEqual(model(state()).virtualDesktop?.enabled, true)
        XCTAssertEqual(model(state()).virtualDesktopApps?.enabled, false, "Open Apps means nothing while it is off")
        XCTAssertEqual(model(state(virtualDesktop: true)).virtualDesktopApps?.enabled, true)
    }

    func testSoundGroup() {
        XCTAssertNil(model(state(sendAudio: nil)).sendAudio, "a host without sound: no group")
        XCTAssertEqual(model(state(sendAudio: false)).sendAudio?.on, false)
        XCTAssertEqual(model(state(sendAudio: true)).sendAudio?.enabled, true)
    }

    func testFooterSaysWhenTheHostKeepsNothing() {
        XCTAssertFalse(model(state()).footer.contains("SillHost"))
        XCTAssertTrue(model(state(persistent: false)).footer.contains("SillHost keeps these until it quits."))
    }

    func testPendingFieldShowsItsSpinner() {
        let m = model(state(), pending: [.prioritizeSpeed])
        XCTAssertTrue(m.prioritizeSpeed.pending)
        XCTAssertEqual(m.virtualDisplay?.pending, false)
    }

    /// A control's change goes through the phones' ledger: the pick shows at once and waits for its answer,
    /// and an answer that keeps the old value is a refusal.
    func testControlsSendThePhonesChangeThroughTheLedger() throws {
        XCTAssertEqual(ViewerSettings.change(.maxFPS, 120), HostSettingsChange(maxFPS: 120))
        XCTAssertEqual(ViewerSettings.change(.captureScale, 1.0), HostSettingsChange(captureScale: 1))
        XCTAssertEqual(ViewerSettings.change(.bitrate, QualityPreset.pro.rawValue), HostSettingsChange(bitrate: QualityPreset.pro.rawValue))
        XCTAssertEqual(ViewerSettings.change(.sendAudio, false), HostSettingsChange(sendAudio: false))
        XCTAssertNil(ViewerSettings.change(.maxFPS, "60"), "a value of the wrong type sends nothing")

        var ledger = SettingsLedger()
        _ = ledger.receive(state())
        let change = try XCTUnwrap(ViewerSettings.change(.maxFPS, 120))
        let out = try XCTUnwrap(ledger.pick(change, token: 7, now: 0))
        XCTAssertEqual(out, HostSettingsChange(token: 7, maxFPS: 120), "that field alone, as an absolute value")
        let shown = model(ledger.host, pending: Set(SettingsField.allCases.filter { ledger.pendingSince($0) != nil }))
        XCTAssertTrue(shown.pending.contains(.maxFPS))
        XCTAssertEqual(model(ledger.host.map { var h = $0; h.settings = ledger.displayed!; return h }).maxFPS, 120, "shown at once")
        XCTAssertNil(ledger.pick(HostSettingsChange(maxFPS: 120), token: 8, now: 0), "the same pick twice sends nothing")
        var answer = state()
        answer.answering = 7
        XCTAssertEqual(ledger.receive(answer), [.maxFPS], "the host kept 60: refused")
        XCTAssertNil(ledger.pendingSince(.maxFPS))
    }
}
