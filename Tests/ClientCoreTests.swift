import Foundation
import Network
import XCTest
import Testing
import Security
import StreamProtocol
@_spi(iOSApp) @testable import SillClientCore

final class ClientCoreTests: XCTestCase {
    private final class RecordingLink: SillLink {
        var peerFingerprint: Data? = Data(repeating: 7, count: 32)
        var alpn: String? = "sill/1"
        var sent: [(Data, SillLane)] = []
        var completions: [(Error?) -> Void] = []
        var closeReason: String?
        var receive: ((StreamHeader, Data) -> Void)?
        func send(_ message: StreamMessage, lane: SillLane, completion: @escaping (Error?) -> Void) {
            sent.append((message.serialized(), lane)); completions.append(completion)
        }
        func messages(stillReads: @escaping () -> Bool, onBytes: @escaping (Int) -> Void,
                      onMessage: @escaping (StreamHeader, Data) -> Void, onEnd: @escaping (SillLinkEnd) -> Void) {
            receive = { header, data in
                guard stillReads() else { return }
                onBytes(StreamMessage.headerLength + data.count); onMessage(header, data)
            }
        }
        func close(reason: String) { closeReason = reason }
        func finishSends() {
            let work = completions; completions = []; work.forEach { $0(nil) }
        }
    }
    private func frame(_ n: Int) -> Data {
        StreamMessage(kind: .input, timestamp: Double(n), isKeyframe: false,
                      payload: try! {
                          let encoder = JSONEncoder(); encoder.outputFormatting = [.sortedKeys]
                          return try encoder.encode(InputEvent.key(hidUsage: UInt16(n), down: true, modifiers: 0))
                      }()).serialized()
    }

    func testLinkPreservesFramingAndLanes() throws {
        let link: any SillLink = RecordingLink()
        let recording = try XCTUnwrap(link as? RecordingLink)
        let bytes = frame(6)
        link.sendFramed(bytes, lane: .input, completion: { XCTAssertNil($0) })
        XCTAssertEqual(recording.sent.first?.0, bytes)
        XCTAssertEqual(recording.sent.first?.1, .input)
        for lane in SillLane.allCases { link.send(.ping, payload: Data([1]), lane: lane) }
        XCTAssertEqual(recording.sent.map(\.1), [.input, .control, .input, .video, .audio, .bulk])
        XCTAssertEqual(link.alpn, "sill/1")
        XCTAssertEqual(link.peerFingerprint?.count, 32)
        link.close(reason: "finished")
        XCTAssertEqual(recording.closeReason, "finished")
        recording.finishSends()
    }

    func testReceiveRouting() throws {
        let link = RecordingLink()
        var received: [SillLane] = []
        link.messagesByLane(stillReads: { true }, onBytes: { _ in }, onMessage: { lane,_,_ in received.append(lane) }, onEnd: { _ in })
        for kind in [StreamMessageKind.windowList,.frame,.audio,.input,.hello] {
            let frame = StreamMessage(kind: kind,timestamp: 0,isKeyframe: false,payload: Data()).serialized()
            link.receive?(try XCTUnwrap(StreamMessage.parseHeader(frame)),Data())
        }
        XCTAssertEqual(received,[.control,.video,.audio,.input,.control])
    }

    func testHandoverFencesKeepInputOrderWithoutSockets() throws {
        // Connections identify routes only. They are never started and open no sockets.
        let old = NWConnection(host: "127.0.0.1", port: 7455, using: .tcp)
        let new = NWConnection(host: "127.0.0.1", port: 7456, using: .tcp)
        let first = RecordingLink(), second = RecordingLink()
        let session = SessionLink(makeTransport: { $0 === old ? first : second })
        session.connection = old
        session.send(frame(1))
        let nonce = Data([8, 9, 10])
        let fence = StreamMessage(kind: .ping, timestamp: 42, isKeyframe: false, payload: nonce).serialized()
        session.handOver(from: old, to: new, fencePing: fence, nonce: nonce)
        session.send(frame(2)); session.send(frame(3))
        XCTAssertEqual(first.sent.map(\.0), [frame(1), fence])
        XCTAssertTrue(second.sent.isEmpty)
        XCTAssertEqual(session.inputsOnSession, 2)
        XCTAssertNil(session.fenceReturned(Data([0]), on: old))
        let released = try XCTUnwrap(session.fenceReturned(nonce, on: old))
        XCTAssertTrue(released.clear)
        XCTAssertEqual(released.close.count, 1)
        XCTAssertEqual(second.sent.map(\.0), [frame(2), frame(3)])
        session.send(frame(4))
        XCTAssertEqual(second.sent.map(\.0), [frame(2), frame(3), frame(4)])
        first.finishSends(); second.finishSends()
        XCTAssertTrue(session.pendingBytes.values.allSatisfy { $0 == 0 })
    }

    func testHoldAdoptsBeforeLaterInputWithoutSockets() throws {
        let old = NWConnection(host: "127.0.0.1", port: 7455, using: .tcp)
        let new = NWConnection(host: "127.0.0.1", port: 7456, using: .tcp)
        let transport = RecordingLink()
        let session = SessionLink(makeTransport: { _ in transport })
        session.connection = old
        XCTAssertTrue(session.hold(old))
        session.send(frame(1)); session.send(frame(2))
        XCTAssertTrue(transport.sent.isEmpty)
        XCTAssertTrue(try XCTUnwrap(session.adopt(new)).clear)
        session.send(frame(3))
        XCTAssertEqual(transport.sent.map(\.0), [frame(1), frame(2), frame(3)])
        XCTAssertEqual(session.inputsOnSession, 3)
        transport.finishSends()
    }
}

struct TypedAddressDialPolicyTests {
    @Test func typedAddressStartsWithTLS() {
        #expect(TypedAddressDialPolicy.initialTrust() == .open(seen: nil))
    }

    @Test func customPortRetriesOnlyBeforeTLSReady() {
        let failures: [NWError] = [
            .tls(errSSLProtocol), .tls(errSSLNegotiation), .tls(errSSLPeerHandshakeFail), .tls(errSSLHandshakeFail), .tls(errSSLPeerProtocolVersion),
            .tls(errSSLClosedGraceful), .tls(errSSLClosedAbort), .tls(errSSLClosedNoNotify), .tls(errSSLRecordOverflow),
            .tls(errSSLUnexpectedRecord), .posix(.ECONNRESET), .posix(.ECONNABORTED), .posix(.EPROTO)
        ]
        for error in failures {
            #expect(TypedAddressDialPolicy.permitsPlainRetry(port: 17455, trust: .open(seen: nil), wasReady: false, error: error))
            #expect(!TypedAddressDialPolicy.permitsPlainRetry(port: 17455, trust: .open(seen: nil), wasReady: true, error: error))
            for port: Int? in [nil, 7455] {
                #expect(!TypedAddressDialPolicy.permitsPlainRetry(port: port, trust: .open(seen: nil), wasReady: false, error: error))
            }
            // Plain retry cannot itself retry; saved and session pins never downgrade.
            for trust: DiscoveryPolicy.HomeTrust in [.plain, .saved(pin: Data([1])), .open(seen: Data([1]))] {
                #expect(!TypedAddressDialPolicy.permitsPlainRetry(port: 17455, trust: trust, wasReady: false, error: error))
            }
        }
    }

    @Test func transportAndCertificateFailuresDoNotRetry() {
        let failures: [NWError] = [
            .posix(.ECONNREFUSED), .posix(.ETIMEDOUT), .posix(.ENETUNREACH), .dns(-65538),
            .tls(errSSLBadCert), .tls(errSSLPeerBadCert), .tls(errSSLXCertChainInvalid),
            .tls(errSSLUnknownRootCert), .tls(errSSLCertExpired), .tls(errSSLPeerCertUnknown)
        ]
        for error in failures {
            #expect(!TypedAddressDialPolicy.permitsPlainRetry(port: 17455, trust: .open(seen: nil), wasReady: false, error: error))
        }
    }
}

@Test func hostOSComesFromTXTRecord() {
    #expect(HostOSTXT.os(NWTXTRecord(["r": "tag", "os": "Windows"])) == "windows")
    #expect(HostOSTXT.os(NWTXTRecord(["r": "tag"])) == nil)
    #expect(HostOSTXT.os(NWTXTRecord(["os": ""])) == nil)
}


@Test func viewerReconnectFollowsGoodbyePolicy() {
    func route(_ goodbye: Goodbye?, saved: Bool = true, bonjour: String? = nil, typed: String? = nil) -> ViewerReconnectPolicy.Route {
        let outcome = GoodbyePolicy.outcome(goodbye, mac: "Studio", device: "Mac", saved: saved)
        return ViewerReconnectPolicy.route(pending: outcome.reconnect, saved: saved, bonjourName: bonjour, typedAddress: typed)
    }
    // A plain loss, a quit, a host that turned its doors off or was busy: the client's own reconnect.
    for reason in [nil, Goodbye.quit, Goodbye.remoteOff, Goodbye.internetOff, Goodbye.busy] {
        #expect(route(reason.map { Goodbye(reason: $0) }) == .client, "\(reason ?? "loss")")
    }
    // Removed, a new pairing needed, an update that does not ask to come back: never.
    #expect(route(Goodbye(reason: Goodbye.removed)) == .none)
    #expect(route(Goodbye(reason: Goodbye.pairingRequired)) == .none)
    #expect(route(Goodbye(reason: Goodbye.update)) == .none)
    #expect(route(Goodbye(reason: Goodbye.update, reconnect: true)) == .client)
    // A host saved nowhere and seen on no network: only the address this session typed.
    #expect(route(nil, saved: false, typed: "studio.local:7460") == .address("studio.local:7460"))
    #expect(route(nil, saved: false, bonjour: "Studio", typed: "studio.local") == .client)
    #expect(route(nil, saved: false) == .none)
    #expect(route(Goodbye(reason: Goodbye.removed), saved: false, typed: "studio.local") == .none)
}

@Test func viewerReconnectBacksOffThenStops() {
    #expect((0..<6).map { ViewerReconnectPolicy.addressDelay(failures: $0) } == [2, 4, 8, 10, 10, 10])
    #expect(ViewerReconnectPolicy.addressDelay(failures: -1) == 2)
    #expect(ViewerReconnectPolicy.cap == 120)
    #expect(ViewerReconnectPolicy.stoppedLine(host: "Studio") == "Stopped trying to reach Studio.")
    // The end's words stay up between dials, whatever the client's status says; a dial shows none.
    let lost = "Studio disconnected. Sill will reconnect when it can reach it."
    #expect(ViewerReconnectPolicy.line(lost: lost, dialing: false) == lost)
    #expect(ViewerReconnectPolicy.line(lost: lost, dialing: true) == "")
}

final class QuietPicturesTests: XCTestCase {
    func testKeptPictureGoesOnceTheStreamShowsAgain() {
        var pictures = QuietPictures<String>()
        pictures.took("Mail at 9:00", of: "mac")
        XCTAssertEqual(pictures["mac"], "Mail at 9:00")
        pictures.live("mac")
        XCTAssertNil(pictures["mac"])
    }

    func testLiveStreamLeavesOtherMacsPictures() {
        var pictures = QuietPictures<String>()
        pictures.took("Mail", of: "mac")
        pictures.took("Notes", of: "studio")
        pictures.live("mac")
        XCTAssertEqual(pictures["studio"], "Notes")
        XCTAssertNil(pictures[nil])
    }

    func testInterruptionWhileFadingShowsTheFreshPicture() {
        XCTAssertEqual(QuietPictures.atInterruption(current: "old", fresh: "now", waiting: false), "now")
    }

    func testInterruptionWithNoCopyLeavesTheLayersFrameInView() {
        XCTAssertNil(QuietPictures<String>.atInterruption(current: "old", fresh: nil, waiting: false))
    }

    func testInterruptionDuringAWaitKeepsWhatCoversIt() {
        XCTAssertEqual(QuietPictures.atInterruption(current: "thumbnail", fresh: "now", waiting: true), "thumbnail")
        XCTAssertEqual(QuietPictures.atInterruption(current: nil, fresh: "now", waiting: true), "now")
    }
}

final class QuietLoadingTests: XCTestCase {
    func testQuickWaitNeverShows() {
        var loading = QuietLoading()
        loading.begin(.reconnect, now: 1)
        loading.displayed(now: 1.39)
        XCTAssertNil(loading.indicator)
        XCTAssertTrue(loading.fading)
        loading.finishFade()
        XCTAssertFalse(loading.fading)
    }

    func testPillDelayAndMinimumVisibleTime() {
        var loading = QuietLoading()
        loading.begin(.reconnect, now: 0)
        loading.tick(now: 0.399)
        XCTAssertNil(loading.indicator)
        loading.tick(now: 0.4)
        XCTAssertEqual(loading.indicator, .reconnect)
        loading.displayed(now: 0.45)
        loading.tick(now: 0.89)
        XCTAssertEqual(loading.indicator, .reconnect)
        loading.tick(now: 0.9)
        XCTAssertNil(loading.indicator)
    }

    func testResizeAndSourceTimeouts() {
        var loading = QuietLoading()
        loading.begin(.viewport, now: 0)
        loading.tick(now: 0.3)
        XCTAssertEqual(loading.indicator, .viewport)
        loading.tick(now: 3)
        XCTAssertNil(loading.wait)
        XCTAssertNil(loading.indicator)
        XCTAssertEqual(loading.pictureKind, .viewport)
        loading.begin(.window, now: 4)
        loading.tick(now: 4.3)
        XCTAssertEqual(loading.indicator, .window)
        loading.tick(now: 8)
        XCTAssertNil(loading.wait)
    }

    func testFirstPictureAndChangingWaitKeepMinimum() {
        var loading = QuietLoading()
        loading.begin(.firstPicture, now: 0)
        XCTAssertEqual(loading.indicator, .firstPicture)
        loading.begin(.reconnect, now: 0.1)
        loading.tick(now: 0.49)
        XCTAssertEqual(loading.indicator, .firstPicture)
        loading.tick(now: 0.5)
        XCTAssertEqual(loading.indicator, .reconnect)
        loading.displayed(now: 0.55)
        loading.tick(now: 0.99)
        XCTAssertEqual(loading.indicator, .reconnect)
        loading.tick(now: 1.0)
        XCTAssertNil(loading.indicator)
    }

    func testPanelWaitsUntilListsArrive() {
        var loading = QuietLoading()
        loading.begin(.panel, now: 0)
        loading.tick(now: 0.3)
        loading.tick(now: 20)
        XCTAssertEqual(loading.indicator, .panel)
        loading.displayed(now: 21)
        XCTAssertNil(loading.indicator)
    }
}
