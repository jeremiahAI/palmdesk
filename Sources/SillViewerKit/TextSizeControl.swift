import SwiftUI
@_spi(iOSApp) import SillClientCore
import StreamProtocol

/// Aa, the phones' Text Size (TextScale, issue #179), in the stream toolbar: the scale this window asks the host
/// to size a streamed window at, sent in the viewport (kind 9) as the phones send it. Off and 0.5× to 1.5× in 0.25
/// steps, Off only where the host leaves an unscaled window alone (`TextScale.offersOff`; never a PC host, which
/// fits a streamed window at 1× with no scale). Usable only while a window streams (`TextScale.selectable`):
/// elsewhere it is muted and its menu says why, and it keeps its scale for the next window. The host puts the window back
/// when Aa goes Off, the stream moves on, or the session ends (WindowRestore on a Mac, the sizer on a PC).
struct ViewerTextSize: Equatable {
    var scale: Double?
    var offersOff: Bool
    var available: Bool
    var unavailableHint: String

    init(scale: Double?, offersOff: Bool, available: Bool, unavailableHint: String = TextScale.unavailableHint) {
        self.scale = scale; self.offersOff = offersOff; self.available = available; self.unavailableHint = unavailableHint
    }

    init(scale: Double?, state: SillClient.State) {
        self.init(scale: scale, offersOff: Self.offersOff(client: state.textScaleOffersOff, hostOS: state.hostOS),
                  available: state.textScaleSelectable, unavailableHint: state.textScaleUnavailableHint)
    }

    /// The phones' rule, and never on a PC host: it sizes a window with no scale at 1×, so Off would be 1× twice.
    static func offersOff(client: Bool, hostOS: String) -> Bool { client && hostOS != "windows" }

    var detents: [Double] { TextScale.detents(offered: offersOff) }
    /// Where the menu's tick is: the scale, Off's place for none, or 1× for none where Off is not offered.
    var position: Double { TextScale.position(of: scale, offered: offersOff) }
    var title: String { TextScale.title(at: position) }
    /// The toolbar's label: "Aa" untouched or Off, else the scale ("1.25×"), as Android's Aa shows it.
    var label: String { scale == nil ? "Aa" : TextScale.title(at: position) }
    var help: String { available ? "Text Size: \(title)" : "Text Size · \(unavailableHint)" }
}

struct TextSizeControl: View {
    let model: ViewerTextSize
    let set: (Double?) -> Void

    var body: some View {
        Menu {
            if model.available {
                Picker("Text Size", selection: Binding(get: { model.position }, set: { set(TextScale.scale(at: $0)) })) {
                    ForEach(model.detents, id: \.self) { Text(TextScale.title(at: $0)).tag($0) }
                }
                .pickerStyle(.inline)
                Divider()
                Text(model.offersOff ? "Sizes the streamed window so its text shows at this scale here. Off leaves it as it is."
                                     : "Sizes the streamed window so its text shows at this scale here.")
            } else {
                // Like Sound with Send Audio off: the menu says why rather than a control that does nothing.
                Text("Text Size: \(model.title)")
                Text(model.unavailableHint)
            }
        } label: {
            Text(model.label).font(.system(size: 13, weight: .semibold)).monospacedDigit()
                .foregroundStyle(!model.available ? ViewerStyle.muted : model.scale != nil ? ViewerStyle.accent : ViewerStyle.text)
                .frame(minWidth: 28).frame(height: 28).contentShape(Rectangle())
        }
        .menuIndicator(.hidden).fixedSize()
        .help(model.help)
        .accessibilityLabel("Text Size")
        .accessibilityValue(TextScale.spoken(at: model.position))
        .accessibilityHint(model.available ? "" : model.unavailableHint)
    }
}
