import Foundation

/// A desktop viewer's automatic reconnect (SillClient), with the phones' rules: whether a session's end
/// reconnects at all is GoodbyePolicy's (StreamClient's `reconnect` is set only when its outcome says so: never
/// after Disconnect, a Mac that removed this device, one that now asks it to pair, or one that wants Sill
/// updated without asking for a reconnect); how is StreamClient's automatic reconnect (a nearby row at once, a
/// saved host's remote door after 2, 4, 8, then every 10 s: DiscoveryPolicy.redialRow, remoteRetry). What a
/// viewer adds: a host reached only by its typed address, which that reconnect cannot find, is dialed again at
/// that address on the remote door's schedule; and the window gives up `cap` after the loss, back to its ended
/// screen. Pure: Foundation only.
public enum ViewerReconnectPolicy {
    /// How long after the loss the window keeps its "Reconnecting" overlay: the phones' remote dials stop then
    /// too (DiscoveryPolicy.redialWindow).
    public static let cap = DiscoveryPolicy.redialWindow

    /// Who dials during the reconnect.
    public enum Route: Equatable {
        /// StreamClient's own reconnect: the host is saved, or it has a Bonjour name to find it by.
        case client
        /// The viewer, at the address the person typed.
        case address(String)
        /// Nobody: the session's end does not reconnect, or there is nowhere to dial.
        case none
    }

    /// The route after a loss. `pending`: StreamClient set a reconnect (GoodbyePolicy said this end reconnects);
    /// `saved`: the host is a saved pairing; `bonjourName`: the name its reconnect looks for on the network;
    /// `typedAddress`: the address this session dialed, if it dialed one.
    public static func route(pending: Bool, saved: Bool, bonjourName: String?, typedAddress: String?) -> Route {
        guard pending else { return .none }
        if saved || !(bonjourName ?? "").isEmpty { return .client }
        if let typedAddress, !typedAddress.isEmpty { return .address(typedAddress) }
        return .none
    }

    /// The wait before the next dial at a typed address after `failures` dials that did not connect (0: the
    /// first, after the loss): 2, 4, 8, then every 10 s, as a saved host's remote door.
    public static func addressDelay(failures: Int) -> Double {
        let retry = DiscoveryPolicy.remoteRetry
        return retry[min(max(failures, 0), retry.count - 1)]
    }

    /// The ended screen's line once the window gave up.
    public static func stoppedLine(host: String) -> String { "Stopped trying to reach \(host)." }
    /// The overlay's line under "Reconnecting to ‹Host›…": the session's end in its own words between dials, none
    /// while a dial is under way, which the title already says.
    public static func line(lost: String, dialing: Bool) -> String { dialing ? "" : lost }
}
