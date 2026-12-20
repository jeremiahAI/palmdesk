import XCTest
@testable import SillViewerKit

final class ViewerPresentationTests: XCTestCase {
    func testOwnHostFilteringAndOverride() {
        let own = ViewerDevice(id: "own", name: "This Mac", nearbyID: "bonjour")
        let other = ViewerDevice(id: "other", name: "This Mac")
        XCTAssertEqual(ViewerDevices.merge(nearby: [own, other], saved: [own], ownID: "own", allowSelf: false), [other])
        XCTAssertEqual(ViewerDevices.merge(nearby: [own], saved: [own], ownID: "own", allowSelf: true), [own])
        XCTAssertEqual(ViewerDevices.merge(nearby: [own], saved: [], ownID: nil, allowSelf: false), [own])
    }
    func testMergesByIdentityRatherThanName() {
        let date = Date(timeIntervalSince1970: 123)
        let saved = ViewerDevice(id: "a", name: "Old name", lastConnected: date, platform: "windows")
        let nearby = ViewerDevice(id: "a", name: "Office", nearbyID: "service")
        let namesake = ViewerDevice(id: "b", name: "Office", nearbyID: "another")
        let merged = ViewerDevices.merge(nearby: [nearby, namesake], saved: [saved], ownID: nil, allowSelf: false)
        XCTAssertEqual(merged.count, 2)
        let device = merged.first { $0.id == "a" }
        XCTAssertEqual(device?.name, "Office")
        XCTAssertEqual(device?.nearbyID, "service")
        XCTAssertEqual(device?.lastConnected, date)
        XCTAssertEqual(device?.platform, "windows")
    }
    func testAddressHostsRememberNewestOncePerHostAndLeavePairedOnes() {
        let t = Date(timeIntervalSince1970: 1_000)
        let pc = AddressHost(id: "pc", name: "PC", address: "100.64.0.9", lastConnected: t)
        let paired = AddressHost(id: "paired", name: "Mac", address: "100.64.0.8", lastConnected: t)
        let again = AddressHost(id: "pc", name: "PC", address: "pc.example:7455", lastConnected: t.addingTimeInterval(60))
        let list = ViewerDevices.remembering(again, in: [pc, paired], savedIDs: ["paired"])
        XCTAssertEqual(list, [again])
        let many = (0..<30).map { AddressHost(id: "h\($0)", name: "H", address: "a", lastConnected: t) }
        XCTAssertEqual(ViewerDevices.remembering(pc, in: many, savedIDs: []).count, ViewerDevices.addressHostsLimit)
        XCTAssertEqual(ViewerDevices.remembering(pc, in: many, savedIDs: []).first, pc)
        XCTAssertEqual(ViewerDevices.decodeAddressHosts(ViewerDevices.encodeAddressHosts([pc, paired])), [pc, paired])
        XCTAssertEqual(ViewerDevices.decodeAddressHosts(""), [])
        XCTAssertEqual(ViewerDevices.decodeAddressHosts("not json"), [])
    }
    func testForgetTakesOnlyThatHostAndOnlyWhatIsSaved() {
        let t = Date(timeIntervalSince1970: 1_000)
        let pc = AddressHost(id: "pc", name: "PC", address: "100.64.0.9", lastConnected: t)
        let studio = AddressHost(id: "studio", name: "Studio", address: "studio.example", lastConnected: t)
        XCTAssertEqual(ViewerDevices.forgetting("pc", in: [pc, studio]), [studio])
        XCTAssertEqual(ViewerDevices.forgetting("gone", in: [pc, studio]), [pc, studio])
        // A pairing or a remembered address can be forgotten; a device only seen nearby has nothing to forget.
        XCTAssertTrue(ViewerDevices.canForget(ViewerDevice(id: "mac", name: "Mac", nearbyID: "svc"), savedIDs: ["mac"]))
        XCTAssertTrue(ViewerDevices.canForget(ViewerDevice(id: "pc", name: "PC", address: "100.64.0.9"), savedIDs: []))
        XCTAssertFalse(ViewerDevices.canForget(ViewerDevice(id: "near", name: "Near", nearbyID: "svc"), savedIDs: ["mac"]))
    }
    func testAddressRowKeepsItsAddressWhenSeenNearby() {
        let row = ViewerDevice(id: "pc", name: "PC", platform: "windows", address: "100.64.0.9")
        let nearby = ViewerDevice(id: "pc", name: "PC", nearbyID: "service")
        let merged = ViewerDevices.merge(nearby: [nearby], saved: [row], ownID: nil, allowSelf: false)
        XCTAssertEqual(merged.first?.address, "100.64.0.9")
        XCTAssertEqual(merged.first?.nearbyID, "service")
        XCTAssertEqual(ViewerDevices.symbol(platform: merged.first?.platform), "pc")
    }
    func testRTTThresholds() {
        XCTAssertEqual(ConnectionQuality(rtt: nil), .unknown)
        XCTAssertEqual(ConnectionQuality(rtt: -1), .unknown)
        for value in [0, 24, 39] { XCTAssertEqual(ConnectionQuality(rtt: value), .green) }
        for value in [40, 119] { XCTAssertEqual(ConnectionQuality(rtt: value), .amber) }
        for value in [120, 500] { XCTAssertEqual(ConnectionQuality(rtt: value), .red) }
    }
    func testPairingCodeFormatting() {
        for (input, output) in [("", ""), ("12", "12"), ("1234", "123 4"), ("123456789012", "123 456 789 012"), ("123 456-789 012999", "123 456 789 012"), ("abc１２３123", "123")] {
            XCTAssertEqual(ViewerDevices.pairingCode(input), output)
            XCTAssertEqual(ViewerDevices.pairingCode(output), output)
        }
    }
    func testAddressActions() {
        XCTAssertEqual(ViewerDevices.addressAction(address: "", code: ""), .invalid("Enter an address."))
        XCTAssertEqual(ViewerDevices.addressAction(address: "  \n", code: "123456789012"), .invalid("Enter an address."))
        XCTAssertEqual(ViewerDevices.addressAction(address: " SILL://pair?example ", code: "123"), .link("SILL://pair?example"))
        XCTAssertEqual(ViewerDevices.addressAction(address: "sill:example", code: ""), .link("sill:example"))
        XCTAssertEqual(ViewerDevices.addressAction(address: " 192.168.1.20:52369 ", code: ""), .connect(address: "192.168.1.20:52369"))
        XCTAssertEqual(ViewerDevices.addressAction(address: "host", code: " \n"), .connect(address: "host"))
        for code in ["123456789012", "123 456 789 012", "123-456-789-012"] {
            XCTAssertEqual(ViewerDevices.addressAction(address: " host:7455 ", code: code), .pair(code: "123456789012", address: "host:7455"))
        }
        for count in 1...11 {
            assertInvalidCode(String(repeating: "1", count: count))
        }
        for code in ["1234567890123", "abcdefghijkl", "１２３４５６７８９０１２", "123456789012x", "---"] {
            assertInvalidCode(code)
        }
    }
    private func assertInvalidCode(_ code: String, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(ViewerDevices.addressAction(address: "host", code: code),
                       .invalid("A pairing code has 12 digits. Leave it empty if this device is already paired."), file: file, line: line)
    }
    func testPlatformSymbols() {
        let cases: [(String?, String)] = [
            (nil, "desktopcomputer"), ("", "desktopcomputer"), ("unknown", "desktopcomputer"),
            ("windows", "pc"), ("Windows 11", "pc"), ("WIN32", "pc"), ("Microsoft Windows NT", "pc"),
            ("iphone", "iphone"), ("iPhone 16 Pro", "iphone"), ("iOS 18", "iphone"),
            ("ipados", "ipad"), ("iPad Pro", "ipad"), ("iPad / iOS", "ipad"),
            ("laptop", "laptopcomputer"), ("MacBook Pro", "laptopcomputer"), ("macOS laptop", "laptopcomputer"),
            ("macos", "desktopcomputer"), ("macOS 15.2", "desktopcomputer"), ("Mac mini", "desktopcomputer")
        ]
        for (platform, symbol) in cases {
            XCTAssertEqual(ViewerDevices.symbol(platform: platform), symbol, "Platform: \(platform ?? "nil")")
        }
    }
    func testEndedLine() {
        XCTAssertEqual(ViewerDevices.endedLine(status: "Looking for computers on this network", name: "terra"), "Disconnected from terra.")
        XCTAssertEqual(ViewerDevices.endedLine(status: "", name: "terra"), "Disconnected from terra.")
        XCTAssertEqual(ViewerDevices.endedLine(status: "Connection refused", name: "terra"), "Connection refused")
    }

    func testAttemptEndedIgnoresTheLastAttemptsFailure() {
        XCTAssertTrue(ViewerDevices.attemptEnded(status: "Connection failed", atStart: nil))
        XCTAssertTrue(ViewerDevices.attemptEnded(status: "Connection refused", atStart: "Connecting to terra…"))
        XCTAssertFalse(ViewerDevices.attemptEnded(status: "Connection failed", atStart: "Connection failed"))
        XCTAssertFalse(ViewerDevices.attemptEnded(status: "Connecting to terra…", atStart: nil))
    }
}
