import StreamProtocol
import XCTest
@_spi(iOSApp) @testable import SillClientCore

final class RecentWindowsTests: XCTestCase {
    private let windows = (1...5).map { WindowInfo(id: UInt32($0), title: "t", appName: "a", bundleID: "b", width: 800, height: 600) }
    private func order(_ recent: [UInt32]) -> [UInt32] { RecentWindows.latestFirst(windows, recent: recent).map(\.id) }

    func testLatestUsedFirstThenNewestOpened() {
        XCTAssertEqual(order([2, 4]), [2, 4, 5, 3, 1])
        XCTAssertEqual(order([]), [5, 4, 3, 2, 1])
        XCTAssertEqual(order([99, 3]), [3, 5, 4, 2, 1])
    }

    func testUsingAWindowMovesItToTheFront() {
        XCTAssertEqual(RecentWindows.used([1, 2, 3], 3), [3, 1, 2])
        XCTAssertEqual(RecentWindows.used(Array(1...64), 100).count, RecentWindows.limit)
    }
}
