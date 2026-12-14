import XCTest
import StreamProtocol
@testable import SillViewerKit

/// The Mac viewer's Aa (TextSizeControl.swift): the phones' detents and labels, Off only where it means something.
final class ViewerTextSizeTests: XCTestCase {
    func testPhonesDetentsWithOff() {
        let m = ViewerTextSize(scale: nil, offersOff: true, available: true)
        XCTAssertEqual(m.detents, [TextScale.off, 0.5, 0.75, 1, 1.25, 1.5])
        XCTAssertEqual(m.position, TextScale.off)
        XCTAssertEqual(m.title, "Off")
        XCTAssertEqual(m.label, "Aa")
    }

    func testAPickedScaleShowsOnTheButton() {
        let m = ViewerTextSize(scale: 1.25, offersOff: true, available: true)
        XCTAssertEqual(m.label, "1.25×")
        XCTAssertEqual(m.help, "Text Size: 1.25×")
    }

    func testNoOffOnAPCHostOrTheVirtualDisplay() {
        XCTAssertFalse(ViewerTextSize.offersOff(client: true, hostOS: "windows"), "a PC host fits an unscaled window at 1×")
        XCTAssertFalse(ViewerTextSize.offersOff(client: false, hostOS: "macos"), "the Mac's virtual display: none is 1×")
        XCTAssertTrue(ViewerTextSize.offersOff(client: true, hostOS: "macos"))
        let m = ViewerTextSize(scale: nil, offersOff: false, available: true)
        XCTAssertEqual(m.detents, TextScale.scales)
        XCTAssertEqual(m.position, 1, "untouched without Off sits at 1×")
        XCTAssertEqual(m.label, "Aa")
    }

    func testDimmedSaysWhyAndKeepsItsScale() {
        let m = ViewerTextSize(scale: 0.75, offersOff: true, available: false)
        XCTAssertEqual(m.position, 0.75)
        XCTAssertEqual(m.help, "Text Size · Available for a window.")
    }
}
