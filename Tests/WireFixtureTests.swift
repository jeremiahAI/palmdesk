import Foundation
import XCTest
import CryptoKit
@testable import StreamProtocol

final class WireFixtureTests: XCTestCase {
    private let folder = Bundle.module.resourceURL!.appendingPathComponent("wire")
    private func hex(_ s: String) throws -> Data {
        let chars = Array(s.filter { !$0.isWhitespace })
        XCTAssertEqual(chars.count % 2, 0)
        return try Data(stride(from: 0, to: chars.count, by: 2).map {
            try XCTUnwrap(UInt8(String(chars[$0...$0+1]), radix: 16))
        })
    }
    private func equalJSON(_ a: Data, _ b: Data) throws {
        XCTAssertEqual(try JSONSerialization.jsonObject(with: a) as? NSObject,
                       try JSONSerialization.jsonObject(with: b) as? NSObject)
    }
    private func roundtrip<T: Codable>(_ type: T.Type, _ data: Data) throws {
        try equalJSON(JSONEncoder().encode(JSONDecoder().decode(type, from: data)), data)
    }
    func testLegacyOptionalFields() throws {
        XCTAssertEqual(try JSONDecoder().decode(Hello.self, from: Data("{}".utf8)), Hello())
        let info = MacInfo(macID: "fixture", name: "Old Mac", issuedAt: 0, remoteAccess: false,
                           remotePort: 7455, internet: false, addresses: [])
        XCTAssertEqual(try JSONDecoder().decode(MacInfo.self, from: Wire.encode(info)).effectiveOS, "macos")
        XCTAssertNil((try JSONSerialization.jsonObject(with: Wire.encode(info)) as? [String: Any])?["os"])
        let metadata = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: folder.appendingPathComponent("host-settings-windows.json"))) as? [String: Any])
        var settings = try XCTUnwrap(metadata["payload"] as? [String: Any])
        settings.removeValue(forKey: "os")
        let old = try JSONDecoder().decode(HostSettingsState.self, from: JSONSerialization.data(withJSONObject: settings))
        XCTAssertNil(old.os); XCTAssertEqual(old.effectiveOS, "macos")
        struct OldHello: Decodable { var appVersion: String? }
        XCTAssertEqual(try JSONDecoder().decode(OldHello.self, from: Wire.encode(Hello(appVersion: "1", platform: "windows", keys: "exact"))).appVersion, "1")
        XCTAssertEqual(try JSONDecoder().decode(TextFocus.self, from: Data("{\"editable\":true}".utf8)), TextFocus(editable: true))
    }

    func testCanonicalPairs() throws {
        let files = try FileManager.default.contentsOfDirectory(atPath: folder.path)
        let hexNames = Set(files.filter { $0.hasSuffix(".hex") }.map { String($0.dropLast(4)) })
        let jsonNames = Set(files.filter { $0.hasSuffix(".json") }.map { String($0.dropLast(5)) })
        XCTAssertEqual(hexNames, jsonNames, "Unpaired fixture")
        XCTAssertEqual(hexNames.count, 21)
        for name in hexNames.sorted() {
            let metadata = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: folder.appendingPathComponent(name+".json"))) as? [String: Any])
            let frame = try hex(String(contentsOf: folder.appendingPathComponent(name+".hex"), encoding: .utf8))
            let kind = try XCTUnwrap(metadata["kind"] as? UInt8)
            let timestamp = try XCTUnwrap(metadata["timestamp"] as? Double)
            let keyframe = try XCTUnwrap(metadata["keyframe"] as? Bool)
            let payload = Data(frame.dropFirst(14))
            // Reconstruct all fourteen header bytes independently, including the actual payload length.
            var header = Data([kind])
            var clock = timestamp.bitPattern.bigEndian
            withUnsafeBytes(of: &clock) { header.append(contentsOf: $0) }
            header.append(keyframe ? 1 : 0)
            var length = UInt32(payload.count).bigEndian
            withUnsafeBytes(of: &length) { header.append(contentsOf: $0) }
            XCTAssertEqual(Data(frame.prefix(14)), header, name)
            let parsed = try XCTUnwrap(StreamMessage.parseHeader(frame))
            XCTAssertEqual(parsed.payloadLength, payload.count)
            XCTAssertEqual(StreamMessage(kind: parsed.kind, timestamp: timestamp, isKeyframe: keyframe, payload: payload).serialized(), frame)
            if let json = metadata["payload"] {
                try equalJSON(payload, JSONSerialization.data(withJSONObject: json))
                switch kind {
                case 23: try roundtrip(Hello.self, payload)
                case 16: try roundtrip(HostSettingsState.self, payload)
                case 64: try roundtrip(TextFocus.self, payload)
                case 65: try roundtrip(SystemPrompt.self, payload)
                case 66: try roundtrip(SecretText.self, payload)
                case 67: try roundtrip(PromptAction.self, payload)
                case 8: try roundtrip(InputEvent.self, payload)
                case 18:
                    try roundtrip(SignedMacInfo.self, payload)
                    let signed = try JSONDecoder().decode(SignedMacInfo.self, from: payload)
                    let original = try XCTUnwrap(Data(base64Encoded: signed.info))
                    let key = try P256.Signing.PrivateKey(rawRepresentation: Data(repeating: 1, count: 32)).publicKey
                    XCTAssertEqual(try XCTUnwrap(Data(base64Encoded: signed.key)), key.x963Representation)
                    XCTAssertTrue(key.isValidSignature(try P256.Signing.ECDSASignature(derRepresentation: XCTUnwrap(Data(base64Encoded: signed.sig))), for: original))
                    XCTAssertEqual(try JSONDecoder().decode(MacInfo.self, from: original).os, "windows")
                    XCTAssertNotNil(signed.verified())
                    try roundtrip(MacInfo.self, original)
                default: XCTFail("Unhandled JSON fixture \(kind)")
                }
            } else {
                let binary = try XCTUnwrap(metadata["binary"] as? [String: Any])
                XCTAssertEqual(kind, 14)
                var rebuilt = Data()
                for (index, field) in ["hotX", "hotY", "width", "height"].enumerated() {
                    let expected = try XCTUnwrap(binary[field] as? Double)
                    let bits = payload[index*4..<index*4+4].reduce(UInt32(0)) { ($0 << 8) | UInt32($1) }
                    XCTAssertEqual(Float(bitPattern: bits), Float(expected))
                    var encoded = Float(expected).bitPattern.bigEndian
                    withUnsafeBytes(of: &encoded) { rebuilt.append(contentsOf: $0) }
                }
                let png = try hex(XCTUnwrap(binary["png"] as? String))
                XCTAssertEqual(Data(payload.dropFirst(16)), png)
                rebuilt.append(png)
                XCTAssertEqual(rebuilt, payload)
            }
        }
    }
}
