import Foundation
import XCTest
import StreamProtocol
@testable import SillClientCore

/// The Mac viewer's sound and clipboard rules (ViewerSync.swift): the per-host mute, the host's sound state,
/// when this Mac's clipboard is sent, when a host's copy is written, and the 10-minute expiry.
final class ViewerSyncTests: XCTestCase {
    private var suite: String!
    private var defaults: UserDefaults!

    override func setUp() {
        suite = "ViewerSyncTests.\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suite)
    }
    override func tearDown() { defaults.removePersistentDomain(forName: suite) }

    func testMuteIsKeptPerHost() {
        let store = SoundMuteStore(defaults: defaults)
        XCTAssertFalse(store.muted(host: "A"), "a host never muted plays")
        store.set(true, host: "A")
        XCTAssertTrue(store.muted(host: "A"))
        XCTAssertFalse(store.muted(host: "B"), "muting one host leaves another")
        XCTAssertTrue(SoundMuteStore(defaults: defaults).muted(host: "A"), "kept across launches")
        store.set(false, host: "A")
        XCTAssertFalse(store.muted(host: "A"))
        XCTAssertNil(defaults.object(forKey: "Palmdesk.soundMuted"), "never the phones' one global key")
    }

    func testMuteGoesWithForgetAndFollowsANewKey() {
        let store = SoundMuteStore(defaults: defaults)
        store.set(true, host: "A")
        store.forget(host: "A")
        XCTAssertNil(defaults.object(forKey: SoundMuteStore.prefix + "A"), "Forget leaves no Mute behind")
        // The same Mac under a newer key keeps its Mute; the retired record's key goes.
        store.set(true, host: "old")
        store.carry(from: "old", to: "new")
        XCTAssertTrue(store.muted(host: "new"))
        XCTAssertNil(defaults.object(forKey: SoundMuteStore.prefix + "old"))
        // A record kept with a Mute of its own keeps it.
        store.set(true, host: "old2"); store.set(false, host: "new2")
        store.carry(from: "old2", to: "new2")
        XCTAssertFalse(store.muted(host: "new2"))
    }

    func testHostSound() {
        XCTAssertEqual(HostSound(hasSound: false, sendAudio: true), .none)
        XCTAssertEqual(HostSound(hasSound: true, sendAudio: nil), .none)
        XCTAssertEqual(HostSound(hasSound: true, sendAudio: true), .sending)
        XCTAssertEqual(HostSound(hasSound: true, sendAudio: false), .off)
    }

    private func sends(_ change: Int, dealt: Int? = nil, on: Bool = true, host: Int? = 1, connected: Bool = true,
                       types: [String] = ["public.utf8-plain-text"]) -> Bool {
        ViewerClipboard.sends(changeCount: change, dealt: dealt, switchOn: on, hostClipboard: host,
                              connected: connected, types: types)
    }

    func testClipboardSendsOnlyNewCopies() {
        XCTAssertTrue(sends(5))
        XCTAssertTrue(sends(6, dealt: 5), "a copy made since the last one goes")
        XCTAssertFalse(sends(5, dealt: 5), "the same copy never goes twice")
    }

    func testHostsOwnCopyNeverEchoesBack() {
        // Writing the host's copy here marks its change count dealt, so the window's next look does not
        // send it straight back.
        let written = 42
        XCTAssertFalse(sends(written, dealt: written))
    }

    func testClipboardSendRules() {
        XCTAssertFalse(sends(5, on: false), "Share Clipboard off")
        XCTAssertFalse(sends(5, host: nil), "a host that takes no clipboard")
        XCTAssertFalse(sends(5, connected: false))
        for type in ViewerClipboard.privateTypes {
            XCTAssertFalse(sends(5, types: ["public.utf8-plain-text", type]), type)
        }
    }

    func testHostCopyIsWrittenOnlyInFrontOrJustAfter() {
        XCTAssertTrue(ViewerClipboard.writes(inFront: true, leftFrontAt: nil, now: 100))
        XCTAssertFalse(ViewerClipboard.writes(inFront: false, leftFrontAt: nil, now: 100))
        XCTAssertTrue(ViewerClipboard.writes(inFront: false, leftFrontAt: 99, now: 100))
        XCTAssertTrue(ViewerClipboard.writes(inFront: false, leftFrontAt: 98, now: 100), "the grace's edge")
        XCTAssertFalse(ViewerClipboard.writes(inFront: false, leftFrontAt: 97, now: 100))
    }

    func testExpiry() {
        let t = Date(timeIntervalSince1970: 1_000)
        let record = PasteboardExpiry(changeCount: 7, expires: t.addingTimeInterval(ClipboardPolicy.deviceExpiry))
        XCTAssertEqual(ClipboardPolicy.deviceExpiry, 600, "ten minutes, as on the phones")
        XCTAssertEqual(record.step(changeCount: 7, at: t), .wait(600))
        XCTAssertEqual(record.step(changeCount: 7, at: t.addingTimeInterval(600)), .clear)
        XCTAssertEqual(record.step(changeCount: 7, at: t.addingTimeInterval(3600)), .clear, "after a relaunch")
        XCTAssertEqual(record.step(changeCount: 8, at: t.addingTimeInterval(600)), .forget,
                       "something else copied since is never cleared")
        let data = try! JSONEncoder().encode(record)
        XCTAssertEqual(try! JSONDecoder().decode(PasteboardExpiry.self, from: data), record)
    }
}
