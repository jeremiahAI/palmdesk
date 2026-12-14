import XCTest
@_spi(iOSApp) import SillClientCore
@testable import SillViewerKit

/// The Mac viewer's Devices pane groups (ViewerDevices.sections, ViewerDevices.matches): the phones' groups in their
/// order first, then the pane's own Nearby and Saved for the rest.
final class ViewerGroupsTests: XCTestCase {
    private func device(_ id: String, _ name: String, nearby: Bool = false) -> ViewerDevice {
        ViewerDevice(id: id, name: name, nearbyID: nearby ? "n-\(id)" : nil)
    }

    func testNoGroupsKeepsNearbyAndSaved() {
        let all = [device("a", "Alpha", nearby: true), device("b", "Beta")]
        let s = ViewerDevices.sections(all, savedIDs: ["a", "b"], groups: [:])
        XCTAssertTrue(s.groups.isEmpty)
        XCTAssertEqual(s.nearby.map(\.id), ["a"])
        XCTAssertEqual(s.saved.map(\.id), ["b"])
    }

    func testGroupsComeFirstInThePhonesOrder() {
        let all = [device("a", "Alpha", nearby: true), device("b", "Beta"), device("c", "Gamma"),
                   device("d", "Delta"), device("e", "Eps", nearby: true)]
        let groups = ["a": "Work", "b": "Lab", "c": "Home", "d": "Work"]
        let s = ViewerDevices.sections(all, savedIDs: ["a", "b", "c", "d"], groups: groups)
        XCTAssertEqual(s.groups.map(\.title), ["Home", "Work", "Lab"], "presets in order, then other names")
        XCTAssertEqual(s.groups[1].devices.map(\.id), ["a", "d"], "a group keeps the list's own order, nearby or not")
        XCTAssertEqual(s.nearby.map(\.id), ["e"])
        XCTAssertTrue(s.saved.isEmpty)
    }

    func testOnlyASavedPairingHasAGroup() {
        // A host only nearby, or reached by address, is no saved Mac: a group stored for its ID is ignored.
        let all = [device("a", "Alpha", nearby: true), ViewerDevice(id: "b", name: "Beta", address: "10.0.0.2:7455")]
        let s = ViewerDevices.sections(all, savedIDs: [], groups: ["a": "Home", "b": "Work"])
        XCTAssertTrue(s.groups.isEmpty)
        XCTAssertEqual(s.nearby.map(\.id), ["a"])
        XCTAssertEqual(s.saved.map(\.id), ["b"])
    }

    func testUncleanStoredNamesAreThePresets() {
        let s = ViewerDevices.sections([device("a", "Alpha"), device("b", "Beta")], savedIDs: ["a", "b"],
                                       groups: ["a": "  work ", "b": "Other"])
        XCTAssertEqual(s.groups.map(\.title), ["Work"])
        XCTAssertEqual(s.saved.map(\.id), ["b"], "Other is no group")
    }

    func testSearchMatchesNameOrGroup() {
        let d = device("a", "Studio")
        XCTAssertTrue(ViewerDevices.matches(d, query: "", group: nil))
        XCTAssertTrue(ViewerDevices.matches(d, query: " stu ", group: nil))
        XCTAssertTrue(ViewerDevices.matches(d, query: "work", group: "Work"))
        XCTAssertFalse(ViewerDevices.matches(d, query: "work", group: nil))
        XCTAssertFalse(ViewerDevices.matches(d, query: "home", group: "Work"))
    }
}
