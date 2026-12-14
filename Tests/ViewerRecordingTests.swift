import XCTest
@_spi(iOSApp) import SillClientCore
@testable import SillViewerKit

/// The Mac viewer's recording (RecordControl.swift, ViewerRecordings): the phones' light and words, the Mac's folder.
final class ViewerRecordingTests: XCTestCase {
    func testTheLightIsThePhones() {
        let on = ViewerRecording(status: RecordingStatus(phase: .recording, seconds: 42, bytes: 126_000_000), row: .stop)
        XCTAssertEqual(on.lightText, "0:42 · 126 MB")
        let low = ViewerRecording(status: RecordingStatus(phase: .recording, seconds: 3_723, bytes: 1_400_000_000, minutesLeft: 4), row: .stop)
        XCTAssertEqual(low.lightText, "1:02:03 · 1.4 GB · 4 min left")
        let starting = ViewerRecording(status: RecordingStatus(phase: .starting), row: .stop)
        XCTAssertNil(starting.seconds)
        XCTAssertEqual(starting.lightText, RecordingPolicy.Copy.starting)
    }

    func testStartIsDimmedWithItsReason() {
        XCTAssertEqual(ViewerRecording(row: .startDimmed(.nothingStreams)).dimmedHint, "Pick a window or the Desktop first.")
        XCTAssertNil(ViewerRecording(row: .start).dimmedHint)
    }

    func testTheNoteSaysMoviesAndSleep() {
        func note(_ ending: RecordingPolicy.Ending, movies: Int = 1) -> String? {
            RecordingPolicy.Copy.note(ending, movies: movies, failure: nil, device: "Mac", mac: "Studio", macTakesAsks: true,
                                      place: ViewerRecordings.place, leftWhy: ViewerRecordings.sleepWords)
        }
        XCTAssertEqual(note(.stop), "Saved to Movies › Sill Recordings.")
        XCTAssertEqual(note(.stop, movies: 2), "Saved 2 movies to Movies › Sill Recordings, one for each picture size.")
        XCTAssertEqual(note(.leftScreen), "Your recording was saved when this Mac went to sleep. It’s in Movies › Sill Recordings.")
        XCTAssertEqual(note(.space), "Recording stopped: this Mac is almost out of space. What was recorded is in Movies › Sill Recordings.")
        // The phones' words are unchanged.
        XCTAssertEqual(RecordingPolicy.Copy.note(.leftScreen, movies: 1, failure: nil, device: "iPad", mac: nil, macTakesAsks: true),
                       "Your recording was saved when Sill left the screen. It’s in Files › Sill Recordings.")
    }

    func testTheFolderIsMoviesUnlessATestNamesOne() {
        if ProcessInfo.processInfo.environment["SILL_TEST_RECORDINGS"] == nil {
            XCTAssertEqual(ViewerRecordings.folder.lastPathComponent, "Sill Recordings")
            XCTAssertEqual(ViewerRecordings.folder.deletingLastPathComponent().lastPathComponent, "Movies")
        }
        XCTAssertNotNil(ViewerRecordings.availableCapacity())
    }
}
