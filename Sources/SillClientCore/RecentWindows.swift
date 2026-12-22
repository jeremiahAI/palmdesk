import Foundation
import StreamProtocol

/// The windows this device streamed, the latest first, for the Apps drawer's Open now (Android's
/// RecentWindows, the same rules). The host lists windows in the order it first saw them, never by use.
@_spi(iOSApp) public enum RecentWindows {
    /// How many windows are remembered for one computer.
    static let limit = 64

    static func used(_ recent: [UInt32], _ id: UInt32) -> [UInt32] {
        Array(([id] + recent.filter { $0 != id }).prefix(limit))
    }

    /// The latest used first; then the windows never streamed here, the newest opened first (the host
    /// lists the oldest first).
    public static func latestFirst(_ windows: [WindowInfo], recent: [UInt32]) -> [WindowInfo] {
        let used = recent.compactMap { id in windows.first { $0.id == id } }
        return used + windows.reversed().filter { !recent.contains($0.id) }
    }
}
