@_spi(iOSApp) import SillClientCore
import StreamProtocol
import SwiftUI

// The Mic button and what it says (MicController): this device as the Mac's microphone. Android's MicButton.kt is the
// same design.

/// The button's look and words in each state.
enum MicLook {
    static let onText = Color(hex: 0x0B1A3D)
    static let held = Color(hex: 0xFFCF66)

    /// `fill` nil: the button's own background.
    struct Look { let symbol: String, fill: Color?, tint: Color, label: String }

    static func of(_ state: MicButtonState) -> Look {
        switch state {
        case .on: Look(symbol: "mic.fill", fill: Palette.accent, tint: onText, label: "Mic on")
        case .asking, .connecting: Look(symbol: "mic", fill: Palette.accent.opacity(0.25), tint: Palette.accent, label: "Mic")
        case .held: Look(symbol: "mic.fill", fill: Color(hex: 0x4A3A16), tint: held, label: "Mic")
        case .notSetUp, .denied: Look(symbol: "mic.slash", fill: nil, tint: Palette.text.opacity(0.72), label: "Mic")
        case .off, .hidden: Look(symbol: "mic", fill: nil, tint: Palette.text, label: "Mic")
        }
    }

    static func name(_ mode: MicrophoneMode) -> String { mode == .call ? "Call" : "Clean" }
    static func about(_ mode: MicrophoneMode) -> String { mode == .call ? "Removes echo" : "For recording. Sound plays on headphones only" }

    /// What VoiceOver says after "Mic".
    static func spoken(_ state: MicButtonState, _ mode: MicrophoneMode) -> String {
        switch state {
        case .on: "On, \(name(mode))"
        case .asking, .connecting: "Connecting"
        case .held: "Reconnecting"
        case .notSetUp: "Not set up on your Mac"
        case .denied: "Not allowed"
        case .off, .hidden: "Off, \(name(mode))"
        }
    }

    static func words(_ said: MicController.Said) -> String {
        switch said {
        case .on: "Mic on"
        case .offByYou: "Mic off. Your Mac is back on its own mic, so a call can still hear you."
        case .off: "Mic off. Your Mac is back on its own mic."
        case .offAnother: "Mic off. Another device is your Mac’s mic now."
        case .failed: "The mic didn’t turn on. Try again."
        case .notPaired: "Pair this device with your Mac to use its mic."
        case .notSetUp: "Set up the mic on your Mac first: Palmdesk › Settings › Streaming."
        case .notAllowed: "Palmdesk isn’t allowed to use the mic."
        }
    }

    /// What the pill says now, if anything.
    static func words(_ mic: MicController) -> String? {
        switch mic.state {
        case .connecting: "Connecting…"
        case .held: "Reconnecting the mic…"
        default: mic.said.map(words)
        }
    }
}

/// Call and Clean, the chosen one checked.
private struct MicModes: View {
    @ObservedObject var mic: MicController

    var body: some View {
        Picker("Mic", selection: Binding(get: { mic.mode }, set: { mic.setMode($0) })) {
            ForEach([MicrophoneMode.call, .clean], id: \.self) { mode in
                Button {} label: {
                    Text(MicLook.name(mode))
                    Text(MicLook.about(mode))
                }
                .tag(mode)
            }
        }
        .pickerStyle(.inline)
        .labelsHidden()
    }
}

/// Every stream screen's Mic button, after Keyboard: a tap turns Mic on or off, a hold opens Call and Clean.
struct MicButton: View {
    @ObservedObject var mic: MicController
    let width: CGFloat
    let height: CGFloat
    var radius: CGFloat = 16
    var icon: CGFloat = 22
    var spacing: CGFloat = 4
    /// The phone's fixed box for the symbol (PortraitMetrics.phoneIconBox).
    var iconBox: CGFloat?

    var body: some View {
        let look = MicLook.of(mic.state)
        Menu {
            MicModes(mic: mic)
        } label: {
            VStack(spacing: spacing) {
                Image(systemName: look.symbol)
                    .font(.system(size: icon))
                    .foregroundStyle(look.tint)
                    .frame(height: iconBox)
                Text(look.label)
                    .font(.system(size: 11, weight: mic.state == .on ? .semibold : .medium))
                    .foregroundStyle(look.fill == nil ? Palette.barLabel : look.tint)
                    .lineLimit(1)
                    .minimumScaleFactor(0.85)
            }
            .frame(width: width, height: height)
            .background(RoundedRectangle(cornerRadius: radius, style: .continuous).fill(look.fill ?? Palette.control))
            .contentShape(Rectangle())
        } primaryAction: {
            mic.press()
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel("Mic")
        .accessibilityValue(MicLook.spoken(mic.state, mic.mode))
        .accessibilityHint("Beta. Hold to choose Call or Clean")
        .accessibilityShowsLargeContentViewer { Label(look.label, systemImage: look.symbol) }
    }
}

/// Full screen, where the buttons are hidden: this device is being heard.
struct MicBadge: View {
    @ObservedObject var mic: MicController

    var body: some View {
        if mic.state == .on || mic.state == .held {
            let look = MicLook.of(mic.state)
            Image(systemName: look.symbol)
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(look.tint)
                .frame(width: 32, height: 32)
                .background(Circle().fill(look.fill ?? Palette.accent))
                .shadow(color: .black.opacity(0.4), radius: 4, y: 1)
                .accessibilityElement()
                .accessibilityLabel("Mic, \(MicLook.spoken(mic.state, mic.mode))")
                .allowsHitTesting(false)
        }
    }
}

/// What Mic is doing, over the picture's foot (its head while the keyboard covers that): while it connects or is held,
/// and for a few seconds after a change.
struct MicPill: View {
    @ObservedObject var mic: MicController
    var atTop = false
    /// Full screen: clear of the home indicator.
    var hidden = false

    var body: some View {
        let words = MicLook.words(mic)
        ZStack {
            if let words { pill(words).transition(.opacity) }
        }
        .animation(.easeOut(duration: 0.18), value: words)
        .padding(.horizontal, 12)
        .padding(.vertical, hidden ? 28 : 12)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: atTop ? .top : .bottom)
        .onChange(of: words) { _, now in
            if let now { AccessibilityNotification.Announcement(now).post() }
        }
    }

    private func pill(_ words: String) -> some View {
        HStack(spacing: 10) {
            if let dot = mic.state == .on ? Color(hex: 0x5BD778) : mic.state == .held ? MicLook.held : nil {
                Circle().fill(dot).frame(width: 8, height: 8).accessibilityHidden(true)
            }
            Text(words)
                .font(.system(size: 14))
                .foregroundStyle(.white)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.vertical, 11)
            if mic.state == .on {
                BetaTag()
                Menu {
                    MicModes(mic: mic)
                } label: {
                    HStack(spacing: 4) {
                        Text(MicLook.name(mic.mode))
                        Image(systemName: "chevron.down").font(.system(size: 11, weight: .semibold))
                    }
                    .modifier(PillAction())
                }
                .menuStyle(.button)
                .buttonStyle(.plain)
                .menuIndicator(.hidden)
                .accessibilityLabel("\(MicLook.name(mic.mode)). Choose Call or Clean")
            } else if mic.said == .notAllowed {
                Button("Open Settings") { mic.openSettings() }
                    .buttonStyle(.plain)
                    .modifier(PillAction())
            }
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 44)
        .background(RoundedRectangle(cornerRadius: 22, style: .continuous).fill(Color(hex: 0x2A2C30)))
        .shadow(color: .black.opacity(0.35), radius: 6, y: 2)
        .frame(maxWidth: 480)
        .fixedSize(horizontal: false, vertical: true)
    }

    private struct PillAction: ViewModifier {
        func body(content: Content) -> some View {
            content
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(Palette.accent)
                .lineLimit(1)
                .fixedSize()
                .padding(.horizontal, 6)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
        }
    }
}
