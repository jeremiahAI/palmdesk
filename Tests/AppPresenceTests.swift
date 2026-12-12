import XCTest
@testable import SillViewerKit

final class AppPresenceTests: XCTestCase {
    func testShowInDockDefaultsOn() {
        XCTAssertTrue(AppPresence.showsInDock(saved: nil))
        XCTAssertTrue(AppPresence.showsInDock(saved: true))
        XCTAssertFalse(AppPresence.showsInDock(saved: false))
        XCTAssertFalse(AppPresence.showsInDock(saved: NSNumber(value: 0)))
        XCTAssertTrue(AppPresence.showsInDock(saved: "garbage"))
        XCTAssertFalse(AppPresence.showsInDock(saved: "0"))       // -showInDock 0
        XCTAssertFalse(AppPresence.showsInDock(saved: "NO"))
        XCTAssertTrue(AppPresence.showsInDock(saved: "1"))
    }
    func testDefaultsRoundTrip() {
        let defaults = UserDefaults(suiteName: "AppPresenceTests-\(UUID())")!
        XCTAssertTrue(AppPresence.showsInDock(saved: defaults.object(forKey: AppPresence.showInDockKey)))
        defaults.set(false, forKey: AppPresence.showInDockKey)
        XCTAssertFalse(AppPresence.showsInDock(saved: defaults.object(forKey: AppPresence.showInDockKey)))
    }
    func testFourCC() {
        XCTAssertEqual(AppPresence.openApplicationEvent, 0x6F61_7070)   // 'oapp', kAEOpenApplication
        XCTAssertEqual(AppPresence.launchedAsLoginItem, 0x6C67_6974)    // 'lgit', keyAELaunchedAsLogInItem
        XCTAssertEqual(AppPresence.launchedAsServiceItem, 0x7376_6974)  // 'svit', keyAELaunchedAsServiceItem
    }
    func testLoginLaunchDetection() {
        let oapp = AppPresence.openApplicationEvent
        XCTAssertTrue(AppPresence.isLoginLaunch(eventID: oapp, launchedAs: AppPresence.launchedAsLoginItem))
        XCTAssertTrue(AppPresence.isLoginLaunch(eventID: oapp, launchedAs: AppPresence.launchedAsServiceItem))
        XCTAssertFalse(AppPresence.isLoginLaunch(eventID: oapp, launchedAs: nil))          // Dock, Finder, `open`
        XCTAssertFalse(AppPresence.isLoginLaunch(eventID: oapp, launchedAs: AppPresence.fourCC("xxxx")))
        XCTAssertFalse(AppPresence.isLoginLaunch(eventID: nil, launchedAs: nil))            // from Terminal
        XCTAssertFalse(AppPresence.isLoginLaunch(eventID: AppPresence.fourCC("odoc"), launchedAs: AppPresence.launchedAsLoginItem))
        XCTAssertTrue(AppPresence.isLoginLaunch(eventID: nil, launchedAs: nil, environment: ["SILL_TEST_LOGIN_LAUNCH": "1"]))
        XCTAssertFalse(AppPresence.isLoginLaunch(eventID: nil, launchedAs: nil, environment: ["SILL_TEST_LOGIN_LAUNCH": "0"]))
    }
    func testLaunchShowsConnect() {
        XCTAssertTrue(AppPresence.launchShowsConnect(showInDock: true, loginLaunch: false, followsAnotherSill: false, arguments: []))
        XCTAssertFalse(AppPresence.launchShowsConnect(showInDock: true, loginLaunch: true, followsAnotherSill: false, arguments: []))
        XCTAssertFalse(AppPresence.launchShowsConnect(showInDock: true, loginLaunch: false, followsAnotherSill: true, arguments: []))
        XCTAssertFalse(AppPresence.launchShowsConnect(showInDock: false, loginLaunch: false, followsAnotherSill: false, arguments: []))
        XCTAssertTrue(AppPresence.launchShowsConnect(showInDock: false, loginLaunch: true, followsAnotherSill: true, arguments: ["--show-devices"]))
    }
    func testDockIconAndReopen() {
        XCTAssertTrue(AppPresence.wantsDockIcon(showInDock: true, viewerWindowsOpen: false))
        XCTAssertTrue(AppPresence.wantsDockIcon(showInDock: false, viewerWindowsOpen: true))
        XCTAssertFalse(AppPresence.wantsDockIcon(showInDock: false, viewerWindowsOpen: false))
        XCTAssertEqual(AppPresence.reopen(showInDock: true), .connect)
        XCTAssertEqual(AppPresence.reopen(showInDock: false), .settings)
    }
}
