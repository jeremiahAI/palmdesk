import XCTest
import StreamProtocol
@testable import SillViewerKit

final class SourcePickerTests: XCTestCase {
    private let windows = [
        WindowInfo(id: 1, title: "Inbox", appName: "Mail", bundleID: "mail", width: 1200, height: 800),
        WindowInfo(id: 2, title: "Sill — GitHub", appName: "Safari", bundleID: "safari", width: 1400, height: 900),
        WindowInfo(id: 3, title: "Docs", appName: "Safari", bundleID: "safari", width: 1400, height: 900),
        WindowInfo(id: 4, title: "Notes", appName: "Notes", bundleID: "notes", width: 800, height: 600),
        WindowInfo(id: 5, title: "Café plan", appName: "Safari", bundleID: "safari", width: 1400, height: 900),
    ]
    private let apps = [AppInfo(name: "Xcode", bundleID: "xcode"), AppInfo(name: "Mail", bundleID: "mail"),
                        AppInfo(name: "Calendar", bundleID: "calendar")]

    private func model(_ active: StreamSource = .desktop, filter: String = "", all: Bool = false, locked: Bool = false) -> SourcePickerModel {
        SourcePickerModel(windows: windows, apps: apps, active: active, filter: filter, showAllApps: all, locked: locked)
    }

    func testGroupsByAppInHostOrderWithTheShownAppFirst() {
        XCTAssertEqual(model().sections.map(\.id), ["", "mail", "safari", "notes"])
        XCTAssertEqual(model().sections[2].items, [.window(2), .window(3), .window(5)])
        XCTAssertEqual(model(.window(4)).sections.map(\.id), ["", "notes", "mail", "safari"])
    }

    func testCaptureKeyboardComesBackAfterThePickerUnlessChangedMeanwhile() {
        var pause = SourcePickerModel.CapturePause()
        pause.opened(capture: true)
        XCTAssertTrue(pause.closed())
        XCTAssertFalse(pause.closed(), "put back once")
        pause.opened(capture: false)
        XCTAssertFalse(pause.closed())
        pause.opened(capture: true)
        pause.changedByHand()
        XCTAssertFalse(pause.closed(), "a choice made while the picker is open stays")
    }

    func testAppsWithoutABundleIDKeepTheirOwnSections() {
        let loose = [WindowInfo(id: 1, title: "One", appName: "Alpha", bundleID: "", width: 800, height: 600),
                     WindowInfo(id: 2, title: "Two", appName: "Beta", bundleID: "", width: 800, height: 600)]
        let m = SourcePickerModel(windows: loose, apps: [], active: .desktop, filter: "", showAllApps: false, locked: false)
        XCTAssertEqual(m.sections.map(\.title), ["Desktop", "Alpha", "Beta"])
        XCTAssertEqual(m.sections.filter { $0.id == SourcePickerModel.desktopID }.count, 1)
    }

    func testAppsToOpenOnlyWhenAskedOrFilteringAndNeverOpenOnes() {
        XCTAssertFalse(model().sections.contains { $0.id == SourcePickerModel.appsID })
        let all = model(all: true).sections.last
        XCTAssertEqual(all?.items, [.app("calendar"), .app("xcode")])
        XCTAssertEqual(model(filter: "xc").sections.map(\.id), ["apps"])
    }

    func testFilterMatchesTitlesAndAppNamesIgnoringCaseAndAccents() {
        XCTAssertEqual(model(filter: "cafe").items, [.window(5)])
        XCTAssertEqual(model(filter: "SAFARI").items, [.window(2), .window(3), .window(5)])
        XCTAssertEqual(model(filter: "desk").items, [.desktop])
        XCTAssertEqual(model(filter: "  ").sections.count, 4)
        XCTAssertTrue(model(filter: "zzz").items.isEmpty)
    }

    func testLockedHostListsOnlyTheDesktop() {
        XCTAssertEqual(model(locked: true).items, [.desktop])
        XCTAssertEqual(model(all: true, locked: true).items, [.desktop])
    }

    func testStartsOnTheShownSource() {
        XCTAssertEqual(model().start(active: .window(3)), .window(3))
        XCTAssertEqual(model().start(active: .desktop), .desktop)
        XCTAssertEqual(model(filter: "notes").start(active: .window(3)), .window(4))
        XCTAssertNil(model(filter: "zzz").start(active: .desktop))
    }

    func testArrowsMoveThroughTheGridAndStopAtTheEnds() {
        let m = model()   // rows at 2 columns: [desktop] [1] [2 3] [5] [4]
        XCTAssertEqual(m.move(.desktop, .left, columns: 2), .desktop)
        XCTAssertEqual(m.move(.desktop, .right, columns: 2), .window(1))
        XCTAssertEqual(m.move(.window(1), .down, columns: 2), .window(2))
        XCTAssertEqual(m.move(.window(3), .down, columns: 2), .window(5))   // the shorter row's last tile
        XCTAssertEqual(m.move(.window(5), .up, columns: 2), .window(2))
        XCTAssertEqual(m.move(.window(4), .down, columns: 2), .window(4))
        XCTAssertEqual(m.move(.desktop, .up, columns: 2), .desktop)
        XCTAssertEqual(m.move(.window(3), .last, columns: 2), .window(4))
        XCTAssertEqual(m.move(.window(3), .first, columns: 2), .desktop)
        XCTAssertEqual(m.move(nil, .down, columns: 2), .desktop)
        XCTAssertEqual(m.move(.window(3), .up, columns: 0), .window(2))     // no columns is one
    }

    func testColumnsAndLabels() {
        XCTAssertEqual(SourcePickerModel.columns(width: 600, minimum: 168, spacing: 14), 3)
        XCTAssertEqual(SourcePickerModel.columns(width: 100, minimum: 168, spacing: 14), 1)
        XCTAssertEqual(SourcePickerModel.label(active: .desktop, windows: windows, displays: 3, display: 2), "Display 2 of 3")
        XCTAssertEqual(SourcePickerModel.label(active: .desktop, windows: windows, displays: 1, display: 1), "Desktop")
        XCTAssertEqual(SourcePickerModel.label(active: .window(1), windows: windows, displays: nil, display: nil), "Mail \u{2014} Inbox")
        XCTAssertEqual(SourcePickerModel.label(active: .window(99), windows: windows, displays: nil, display: nil), "Source")
        XCTAssertEqual(SourcePickerModel.spoken(windows[0], showing: true), "Mail window: Inbox, showing now")
    }
}
