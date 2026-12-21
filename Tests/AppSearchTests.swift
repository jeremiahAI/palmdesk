import XCTest
@_spi(iOSApp) @testable import SillClientCore

final class AppSearchTests: XCTestCase {
    func testScores() {
        XCTAssertEqual(AppSearch.score("Code", "code"), 0)
        XCTAssertEqual(AppSearch.score("Codex", "code"), 1)
        XCTAssertEqual(AppSearch.score("Wireless Code review", "code"), 2)
        XCTAssertEqual(AppSearch.score("Xcode", "code"), 3)
        XCTAssertNil(AppSearch.score("Mail", "code"))
        XCTAssertEqual(AppSearch.score("Anything", "  "), 0)
    }

    func testBestMatchFirstAndTiesKeepTheirOrder() {
        let names = ["Wireless Code review", "Xcode", "Code", "Codex", "Mail", "Code Helper"]
        XCTAssertEqual(AppSearch.ranked(names, "code") { [$0] }, ["Code", "Codex", "Code Helper", "Wireless Code review", "Xcode"])
    }

    func testEmptySearchKeepsEverythingInOrder() {
        XCTAssertEqual(AppSearch.ranked(["b", "a"], "") { [$0] }, ["b", "a"])
    }
}
