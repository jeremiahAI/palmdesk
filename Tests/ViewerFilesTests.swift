import Foundation
import XCTest
import StreamProtocol
@_spi(iOSApp) @testable import SillClientCore

/// The Mac viewer's files (ViewerFiles.swift): where a host's files go, the word `done` tells the host, and what
/// the chip under the toolbar shows and offers in each phase either way.
final class ViewerFilesTests: XCTestCase {
    private let host = "Studio PC"

    private func out(_ phase: OutgoingFiles.Phase, names: [String] = ["a.txt"], acked: UInt64 = 0, since: Double = 1) -> OutgoingFiles {
        OutgoingFiles(serial: 3, phase: phase, names: names, total: 100, acked: acked, since: since)
    }
    private func incoming(_ phase: IncomingFiles.Phase, names: [String] = ["b.pdf"], written: UInt64 = 0, since: Double = 2) -> IncomingFiles {
        IncomingFiles(serial: 4, phase: phase, names: names, total: 200, written: written, since: since, asked: true,
                      folder: URL(fileURLWithPath: "/tmp/dl", isDirectory: true))
    }

    func testInboxKeepsFilesInDownloadsAndSaysSo() {
        let inbox = ViewerFiles.inbox
        XCTAssertEqual(inbox.folder("Any Host"), ViewerFiles.downloads, "every host's files go straight to Downloads")
        XCTAssertEqual(inbox.place?("Any Host"), "Downloads", "the host's Activity says Downloads, not the phones' Files › Sill")
        XCTAssertNotEqual(inbox.staging.standardizedFileURL, SillDocuments.incoming.standardizedFileURL,
                          "never the host's own staging: Sill.app is a host too, and staging is cleared before each transfer")
        let other = ViewerFiles.inbox
        XCTAssertNotEqual(inbox.staging, other.staging, "two streams receiving at once never share a staging folder")
        XCTAssertEqual(inbox.staging.deletingLastPathComponent().standardizedFileURL, ViewerFiles.staging.standardizedFileURL)
    }

    func testNoChipWithoutATransfer() {
        XCTAssertNil(ViewerFiles.chip(out: nil, incoming: nil, host: host))
    }

    func testSendingChipWaitsThenShowsABarAndCancel() {
        let offering = ViewerFiles.chip(out: out(.offering), incoming: nil, host: host)!
        XCTAssertEqual(offering.title, "Sending “a.txt” to \(host)")
        XCTAssertEqual(offering.detail, "Waiting for \(host)…")
        XCTAssertTrue(offering.waiting)
        XCTAssertNil(offering.fraction)
        XCTAssertEqual(offering.buttons, [.cancel])

        let sending = ViewerFiles.chip(out: out(.sending, acked: 42), incoming: nil, host: host)!
        XCTAssertEqual(sending.fraction ?? -1, 0.42, accuracy: 0.0001)
        XCTAssertEqual(sending.detail, "42%")
        XCTAssertFalse(sending.waiting)
        XCTAssertEqual(sending.buttons, [.cancel])
    }

    func testSentChipSaysWhereTheHostKeptThem() {
        let done = FileTransfer(op: "done", transfer: 1, place: "Downloads\\Sill")
        let chip = ViewerFiles.chip(out: out(.done(done), names: ["a.txt", "b.txt"]), incoming: nil, host: host)!
        XCTAssertEqual(chip.title, "Saved 2 files in Downloads\\Sill on \(host).")
        XCTAssertTrue(chip.done)
        XCTAssertFalse(chip.warns)
        XCTAssertEqual(chip.buttons, [])
    }

    func testStoppedSendWarnsButOwnCancelDoesNot() {
        let folder = ViewerFiles.chip(out: out(.stopped(reason: DeviceFilesCopy.folderReason, message: nil, byPeer: false, name: "Photos")),
                                      incoming: nil, host: host)!
        XCTAssertEqual(folder.title, "“Photos” is a folder. Sill sends files, not folders.")
        XCTAssertTrue(folder.warns)
        let off = ViewerFiles.chip(out: out(.stopped(reason: FileReason.off.rawValue, message: nil, byPeer: true, name: nil)), incoming: nil, host: host)!
        XCTAssertTrue(off.warns)
        let cancelled = ViewerFiles.chip(out: out(.stopped(reason: FileReason.cancelled.rawValue, message: nil, byPeer: false, name: nil)),
                                         incoming: nil, host: host)!
        XCTAssertEqual(cancelled.title, "Sending stopped.")
        XCTAssertFalse(cancelled.warns)
    }

    func testGetFilesWaitsForTheHostsPanel() {
        let chip = ViewerFiles.chip(out: nil, incoming: incoming(.picking, names: []), host: host)!
        XCTAssertEqual(chip.title, "Choose files on \(host)")
        XCTAssertEqual(chip.detail, "Waiting for \(host)…")
        XCTAssertTrue(chip.waiting)
        XCTAssertEqual(chip.buttons, [.cancel])
    }

    func testAnOfferFromTheHostAsksWithDeclineAndAccept() {
        let chip = ViewerFiles.chip(out: nil, incoming: incoming(.asking), host: host)!
        XCTAssertTrue(chip.title.hasPrefix("\(host) wants to send you “b.pdf”"))
        XCTAssertEqual(chip.detail, "It goes to Downloads.")
        XCTAssertEqual(chip.buttons, [.decline, .accept])
    }

    func testReceivedFilesAreInDownloadsWithShowInFinder() {
        let receiving = ViewerFiles.chip(out: nil, incoming: incoming(.receiving, written: 50), host: host)!
        XCTAssertEqual(receiving.fraction ?? -1, 0.25, accuracy: 0.0001)
        XCTAssertEqual(receiving.buttons, [.cancel])
        let one = ViewerFiles.chip(out: nil, incoming: incoming(.done(["b.pdf"])), host: host)!
        XCTAssertEqual(one.title, "“b.pdf” from \(host) is in Downloads.")
        XCTAssertEqual(one.buttons, [.showInFinder])
        XCTAssertEqual(one.kept.map(\.path), ["/tmp/dl/b.pdf"])
        let two = ViewerFiles.chip(out: nil, incoming: incoming(.done(["b.pdf", "b 2.pdf"]), names: ["b.pdf", "b.pdf"]), host: host)!
        XCTAssertEqual(two.title, "2 files from \(host) are in Downloads.")
        XCTAssertEqual(two.kept.count, 2)
    }

    func testReceiveStoppedInThisMacsWords() {
        let full = ViewerFiles.chip(out: nil, incoming: incoming(.stopped(reason: FileReason.noRoom.rawValue, message: nil, byPeer: false, name: "b.pdf")),
                                    host: host)!
        XCTAssertEqual(full.title, "There isn’t enough room on this Mac for “b.pdf”.")
        XCTAssertTrue(full.warns)
        XCTAssertEqual(full.buttons, [])
    }

    func testAQuestionFromTheHostComesFirst() {
        let chip = ViewerFiles.chip(out: out(.sending, acked: 10), incoming: incoming(.asking), host: host)!
        XCTAssertTrue(chip.id.hasPrefix("in-"), "the host's question waits for the person, so it shows over a send under way")
    }
}
