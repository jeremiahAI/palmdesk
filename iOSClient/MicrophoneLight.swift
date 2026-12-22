@_spi(iOSApp) import SillClientCore
import StreamProtocol
import SwiftUI

/// The sign over the stream while the Mac hears this device's microphone (docs/microphone-plan.md §8): while this
/// window records and the Mac says `inUse`, a small capsule with the microphone and its word in the corner across
/// from the recording light, over both stream screens and Full Screen. Never hidden by a setting: it is how the
/// person sees, in Sill itself, that their microphone is live on the Mac (iOS's own dot is gone in Full Screen).
struct MicrophoneLight: View {
    @ObservedObject var client: StreamClient

    /// The harness's photos (`-SillMicCase inuse`): the mock records nothing, so the sign is shown as if it did.
    #if DEBUG
    static var debugShown = false
    #else
    static let debugShown = false
    #endif

    var body: some View {
        if client.micRecording || Self.debugShown, client.micState?.state == MicrophoneState.inUse {
            HStack(spacing: 5) {
                Image(systemName: "mic.fill")
                    .font(.system(size: 11, weight: .semibold))
                Text(MicrophonePolicy.Copy.light)
                    .font(.system(size: 13, weight: .semibold))
                    .lineLimit(1)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 5)
            .background(.black.opacity(0.55), in: Capsule())
            .foregroundStyle(Color.orange)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(MicrophonePolicy.Copy.lightSpoken(mac: client.macName.isEmpty ? "Your Mac" : client.macName))
            .padding(10)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing)
            .allowsHitTesting(false)
        }
    }
}
