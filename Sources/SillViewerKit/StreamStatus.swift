import AppKit
import SwiftUI
@_spi(iOSApp) import SillClientCore
import StreamProtocol

/// What the stream window says of the link and of a locked host, from plain values: the phones' words and rules
/// (AwayCopy, LinkLine and LockedMac in SillClientCore and StreamProtocol), so a Mac at home and away reads the same
/// on every device. Tested without a view (Tests/ViewerLinkStatusTests.swift); drawn without a session
/// (`StreamToolbarPreviews`).
package struct ViewerLinkStatus: Equatable {
    /// The line under the toolbar: the off-console view's, else the link's while it cannot keep up
    /// (`AwayCopy.streamLine`). The window's LinkLine decides when it shows.
    package var streamLine: String?
    /// Lines for `streamLine`: three for the off-console view's, two for the link's.
    package var streamLineLines = 2
    /// "Away: Low · Standard" or "Home quality: … (a device at home is connected)", and VoiceOver's words, while the
    /// host counts this connection as away; nil at home and from a host that sends no `away`.
    package var away: (text: String, spoken: String)?

    package init(host: HostSettingsState?, hostName: String, lockView: Bool, pc: Bool = false) {
        let mac = hostName.isEmpty ? (pc ? "the PC" : "the Mac") : hostName
        if lockView {
            streamLine = LockedMac.viewLine
            streamLineLines = 3
        } else {
            streamLine = AwayCopy.streamLine(link: host?.link, away: host?.away, mac: mac)
        }
        away = AwayCopy.headerLine(host?.away)
    }

    package static func == (a: Self, b: Self) -> Bool {
        a.streamLine == b.streamLine && a.streamLineLines == b.streamLineLines && a.away?.text == b.away?.text
    }
}

/// The toolbar's round-trip chip: the colour dot and the milliseconds, and "Away" before them while the host counts
/// this connection as away (the away line in its tooltip and for VoiceOver).
struct LinkChip: View {
    let rttMs: Int?
    var away: (text: String, spoken: String)?

    var body: some View {
        HStack(spacing: 5) {
            if away != nil {
                Text("Away").font(.system(size: 10, weight: .semibold)).foregroundStyle(ViewerStyle.text)
                    .padding(.horizontal, 5).padding(.vertical, 1)
                    .overlay(Capsule().strokeBorder(ViewerStyle.accent.opacity(0.6)))
            }
            Circle().fill(color).frame(width: 6, height: 6)
            Text(rttMs.map { "\($0) ms" } ?? "— ms").font(.caption.monospacedDigit())
        }
        .help(away?.text ?? "Round trip time")
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Round trip time")
        .accessibilityValue((rttMs.map { "\($0) milliseconds" } ?? "unknown") + (away?.spoken ?? ""))
    }
    private var color: Color {
        switch ConnectionQuality(rtt: rttMs) {
        case .unknown: return .gray
        case .green: return .green
        case .amber: return .orange
        case .red: return .red
        }
    }
}

/// The link's line under the toolbar while the link cannot carry the quality, or the off-console view's: a capsule
/// as the clipboard's note is, in the bar's material; it takes no click meant for the host. The phones' LinkLine
/// times it (it comes at once, goes 2 s after the report clears, hidden while the picker or the popover is open).
struct LinkLineView: View {
    let text: String
    var lines = 2
    var body: some View {
        HStack(spacing: 7) {
            Image(systemName: lines == 3 ? "person.2" : "wifi.exclamationmark").foregroundStyle(lines == 3 ? ViewerStyle.muted : Color.orange)
                .accessibilityHidden(true)
            Text(text).font(.system(size: 12, weight: .medium)).foregroundStyle(ViewerStyle.text)
                .multilineTextAlignment(.leading)
                .lineLimit(lines).fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, 14).padding(.vertical, 8)
        .background(ViewerStyle.card, in: Capsule()).environment(\.colorScheme, .dark)
        .frame(maxWidth: 520)
        .allowsHitTesting(false)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isStaticText)
    }
}

/// What covers the stream while the host shows nothing of itself (`SillClient.State.lockShade`, LockedMac; the
/// phones' LockedMacShade): an opaque panel with why, then after the unlock "Unlocking…" until the picture's first
/// keyframe. The picture under it was cleared as the cover came (`onBlank`). A locked screen alone has no cover: the
/// host streams its lock screen, and the source picker says why there are no windows. It takes no click.
struct LockShadeView: View {
    let shade: LockedMac.Shade
    let hostName: String
    let paired: Bool?
    /// A PC host: the phones' words name "this Mac"; a PC's say "this PC".
    var pc = false

    var body: some View {
        ZStack {
            Color(nsColor: ViewerStyle.windowBackground)
            VStack(spacing: 10) {
                if shade == .unlocking {
                    ProgressView().controlSize(.small).tint(ViewerStyle.accent).frame(height: 30)
                } else {
                    Image(systemName: shade == .locked(.otherUser) ? "person.2.fill" : "lock.fill")
                        .font(.system(size: 28)).foregroundStyle(ViewerStyle.muted)
                        .frame(height: 30)
                        .accessibilityHidden(true)
                }
                Text(Self.words(LockedMac.title(mac: hostName, shade: shade), pc: pc))
                    .font(.system(size: 15, weight: .semibold)).foregroundStyle(ViewerStyle.text)
                    .multilineTextAlignment(.center)
                if let detail = LockedMac.detail(shade: shade, paired: paired) {
                    Text(Self.words(detail, pc: pc)).font(.system(size: 13)).foregroundStyle(ViewerStyle.muted)
                        .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(24)
            .frame(maxWidth: 440)
            .accessibilityElement(children: .combine)
        }
        .allowsHitTesting(false)
    }

    static func words(_ text: String, pc: Bool) -> String {
        pc ? text.replacingOccurrences(of: "this Mac", with: "this PC") : text
    }
}
