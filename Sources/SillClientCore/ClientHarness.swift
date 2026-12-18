import Foundation
import Network

@_spi(iOSApp) public enum ClientHarness {
    public static func refusal(endpoint: NWEndpoint?, hostVersion: String?) -> String? {
        guard let endpoint, isLoopback(endpoint) else {
            return "the session was not dialled to a loopback address (-SillConnect 127.0.0.1:PORT)"
        }
        if let hostVersion { return "the host says it is Palmdesk \(hostVersion), which posts input to this Mac" }
        return nil
    }

    /// An address on this Mac's loopback: 127.0.0.0/8, ::1 (also as an IPv4-mapped address), or
    /// the name localhost.
    public static func isLoopback(_ endpoint: NWEndpoint) -> Bool {
        guard case .hostPort(let host, _) = endpoint else { return false }
        switch host {
        case .ipv4(let address): return address.isLoopback
        case .ipv6(let address): return address.isLoopback || address.asIPv4?.isLoopback == true
        case .name(let name, _): return name.lowercased() == "localhost"
        @unknown default: return false
        }
    }
}
