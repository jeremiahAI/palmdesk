import Foundation
import SwiftUI
@_spi(iOSApp) import SillClientCore

struct ViewerDevice: Identifiable, Equatable {
    let id: String
    var name: String
    var nearbyID: String?
    var lastConnected: Date?
    var platform: String?
    /// The address a host reached only by address was last dialed at: it has no saved pairing on
    /// this Mac (it trusted this Mac's key without one), so its row dials that address again.
    var address: String?
}

/// A host this viewer reached by a typed address without a pairing saved here. The core saves a host
/// only after a pairing (`SavedMac`); this viewer-only list keeps such a host as a row too.
struct AddressHost: Codable, Equatable {
    var id: String
    var name: String
    var address: String
    var lastConnected: Date
}

enum ViewerDevices {
    enum AddressAction: Equatable {
        case link(String)
        case pair(code: String, address: String)
        case connect(address: String)
        case invalid(String)
    }

    static func addressAction(address: String, code: String) -> AddressAction {
        let address = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !address.isEmpty else { return .invalid("Enter an address.") }
        if address.lowercased().hasPrefix("sill:") { return .link(address) }
        let code = code.trimmingCharacters(in: .whitespacesAndNewlines)
        if code.isEmpty { return .connect(address: address) }
        let digits = code.filter { $0.isASCII && $0.isNumber }
        guard digits.count == 12, code.allSatisfy({ ($0.isASCII && $0.isNumber) || $0.isWhitespace || $0 == "-" }) else {
            return .invalid("A pairing code has 12 digits. Leave it empty if this device is already paired.")
        }
        return .pair(code: digits, address: address)
    }

    /// The ended screen's line: the client's own reason, or plain words when all it has is the
    /// idle search line it falls back to after a disconnect.
    static func endedLine(status: String, name: String) -> String {
        let idle = status.isEmpty || status.localizedCaseInsensitiveContains("looking for")
        return idle ? "Disconnected from \(name)." : status
    }
    /// Whether the client's status ends a connection attempt. A failure line the client still showed
    /// when the attempt began (`atStart`) belongs to the last attempt, so it ends nothing.
    static func attemptEnded(status: String, atStart: String?) -> Bool {
        guard status != atStart else { return false }
        let status = status.lowercased()
        return status.contains("failed") || status.contains("disconnected") || status.contains("refused")
    }
    static let addressHostsKey = "ViewerAddressHosts"
    static let addressHostsLimit = 20
    static func decodeAddressHosts(_ raw: String) -> [AddressHost] {
        (try? JSONDecoder().decode([AddressHost].self, from: Data(raw.utf8))) ?? []
    }
    static func encodeAddressHosts(_ hosts: [AddressHost]) -> String {
        (try? JSONEncoder().encode(hosts)).flatMap { String(data: $0, encoding: .utf8) } ?? ""
    }
    /// The newest first, one per host ID; a paired host is the core's to keep, so it is left out.
    static func remembering(_ host: AddressHost, in hosts: [AddressHost], savedIDs: Set<String>) -> [AddressHost] {
        let others = hosts.filter { $0.id != host.id && !savedIDs.contains($0.id) }
        return Array(([host] + others).prefix(addressHostsLimit))
    }
    /// The address hosts without the one forgotten.
    static func forgetting(_ id: String, in hosts: [AddressHost]) -> [AddressHost] { hosts.filter { $0.id != id } }
    /// Whether a device has anything to forget: a saved pairing or a remembered address. A device only seen
    /// nearby has neither.
    static func canForget(_ device: ViewerDevice, savedIDs: Set<String>) -> Bool {
        device.address != nil || savedIDs.contains(device.id)
    }
    /// Forget's confirmation, under "Forget “‹Name›”?".
    static func forgetMessage(saved: Bool) -> String {
        saved ? "This Mac will remove its pairing and saved preview. To connect again, you\u{2019}ll need a new pairing code."
              : "This Mac will remove its address and saved preview."
    }
    static func merge(nearby: [ViewerDevice], saved: [ViewerDevice], ownID: String?, allowSelf: Bool) -> [ViewerDevice] {
        var devices: [String: ViewerDevice] = [:]
        for device in saved + nearby where allowSelf || ownID == nil || device.id != ownID {
            var merged = device
            if let old = devices[device.id] {
                merged.lastConnected = merged.lastConnected ?? old.lastConnected
                merged.platform = merged.platform ?? old.platform
                merged.nearbyID = merged.nearbyID ?? old.nearbyID
                merged.address = merged.address ?? old.address
            }
            devices[device.id] = merged
        }
        return devices.values.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }
    /// The Devices pane's sections. Saved hosts with a group come first, one section per group in the phones'
    /// order (ConnectionList.sections: Home, Work, Personal, then other names as Finder sorts them), each keeping the
    /// list's own order. The rest stay under the pane's own Nearby and Saved headings. Only a saved pairing has a
    /// group, as on the phones. A host only nearby, or reached by address, has none.
    struct Sections: Equatable {
        var groups: [(title: String, devices: [ViewerDevice])]
        var nearby: [ViewerDevice]
        var saved: [ViewerDevice]
        static func == (a: Sections, b: Sections) -> Bool {
            a.groups.map(\.title) == b.groups.map(\.title) && a.groups.map(\.devices) == b.groups.map(\.devices)
                && a.nearby == b.nearby && a.saved == b.saved
        }
    }
    static func sections(_ devices: [ViewerDevice], savedIDs: Set<String>, groups: [String: String]) -> Sections {
        let split = ConnectionList.sections(for: devices, macID: { savedIDs.contains($0.id) ? $0.id : nil }, groups: groups)
        let named = split.filter { $0.title != nil && $0.title != ConnectionList.otherTitle }
        let grouped = Set(named.flatMap { $0.items.map(\.id) })
        let rest = devices.filter { !grouped.contains($0.id) }
        return Sections(groups: named.map { ($0.title ?? "", $0.items) },
                        nearby: rest.filter { $0.nearbyID != nil }, saved: rest.filter { $0.nearbyID == nil })
    }
    /// The search field's match: the device's name, or the name of the group it is in ("work" finds the Work section).
    static func matches(_ device: ViewerDevice, query: String, group: String?) -> Bool {
        let q = query.trimmingCharacters(in: .whitespaces)
        guard !q.isEmpty else { return true }
        return device.name.localizedCaseInsensitiveContains(q) || (group?.localizedCaseInsensitiveContains(q) ?? false)
    }
    static func symbol(platform: String?) -> String {
        let platform = platform?.lowercased() ?? ""
        if platform.contains("ipad") { return "ipad" }
        if platform.contains("ios") || platform.contains("iphone") { return "iphone" }
        if platform.contains("macbook") || platform.contains("laptop") { return "laptopcomputer" }
        if platform.contains("mac") { return "desktopcomputer" }
        if platform.contains("win") { return "pc" }
        return "desktopcomputer"
    }
    /// Each kind of device's colour (tiles, rows, the inspector): Macs blue, PCs teal, iPhones and iPads pink.
    static func tint(platform: String?) -> Color {
        switch symbol(platform: platform) {
        case "pc": .teal
        case "iphone", "ipad": .pink
        default: .blue
        }
    }
    static func pairingCode(_ raw: String) -> String {
        let digits = Array(raw.filter { $0.isASCII && $0.isNumber }.prefix(12))
        return stride(from: 0, to: digits.count, by: 3).map { String(digits[$0..<min($0 + 3, digits.count)]) }.joined(separator: " ")
    }
}

enum ConnectionQuality: Equatable {
    case unknown, green, amber, red
    init(rtt: Int?) {
        guard let rtt, rtt >= 0 else { self = .unknown; return }
        self = rtt < 40 ? .green : rtt < 120 ? .amber : .red
    }
}
