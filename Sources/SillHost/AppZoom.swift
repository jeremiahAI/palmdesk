import CoreGraphics
import Foundation

/// Aa's scale made up with the app's own zoom where the app will not take the window size Aa asks.
///
/// Aa sizes the streamed window to the device's panel divided by its scale: a smaller window for larger
/// text. An app with a minimum width refuses the size, and PanelShape asks the device's shape at the
/// smallest size it takes instead, so every scale whose window would be narrower than that minimum gives
/// the same window and the same picture. Claude (an Electron app, 600 pt at the least) on a Galaxy S25
/// Ultra (a 384×798 panel) streamed 600×1247 at 0.75×, 1×, 1.25× and 1.5× alike, and Aa did nothing that
/// could be seen (Sill.log, 2026-12-18: "Claude keeps 600×532 pt (asked 256×532)").
///
/// What the window could not do, the app's View › Zoom In does: an Electron app scales its page by
/// `step` (1.2^0.5, Electron's and Claude's ZOOM_LEVEL_STEP of 0.5) a press, and the window keeps its
/// size. So the host presses it as many times as make up the ratio of the window it got to the window it
/// asked for, and presses Zoom Out as many times to take it back (`AppZoomer`).
///
/// Pure: AppZoomer and the app-zoom check ask here.
enum AppZoom {
    /// One press of Zoom In: Electron's zoom level 0.5, 1.2^0.5.
    static let step = 1.0954451150103321
    /// The most presses the host makes: 1.2^5 ≈ 2.5×, past which a page has room for little.
    static let maxPresses = 10

    /// How many presses of Zoom In make up the scale the app refused: the window asked (`asked`, the
    /// panel at Aa's scale) against the one it took (`took`), on the side that kept closer to the ask
    /// (an app that kept a wider minimum is reshaped taller, PanelShape, and both sides grow alike).
    /// None when the window is less than half a press larger than the ask (or smaller), or a size is
    /// not usable.
    static func presses(asked: CGSize, took: CGSize) -> Int {
        guard asked.width > 0, asked.height > 0, took.width > 0, took.height > 0,
              asked.width.isFinite, asked.height.isFinite, took.width.isFinite, took.height.isFinite else { return 0 }
        let ratio = Double(min(took.width / asked.width, took.height / asked.height))
        let n = (log(ratio) / log(step)).rounded()
        return Int(min(max(n, 0), Double(maxPresses)))
    }

    /// The window the host asks for a panel at Aa's scale, for `presses`: the virtual display's ask
    /// (no scale is 1× there, VirtualDisplaySize.windowSize), or regular mode's, where no scale leaves
    /// the window alone and asks nothing.
    static func asked(panel: CGSize, scale: Double?, onVirtualDisplay: Bool) -> CGSize? {
        guard panel.width > 0, panel.height > 0, panel.width.isFinite, panel.height.isFinite else { return nil }
        guard let s = scale ?? (onVirtualDisplay ? 1 : nil), s > 0, s.isFinite else { return nil }
        return CGSize(width: (panel.width / s).rounded(), height: (panel.height / s).rounded())
    }

    /// Whether the streamed window's refusal is Aa's to make up: a window the host sized (`fitted`, regular
    /// mode) or staged on the virtual display (`staged`), and not one in full screen there. Full screen is
    /// AppKit's word (`axFullScreen`), or the stage's record that it captured a full-screen Space
    /// (`stageFullScreen`) while the window still covers 90 % of the display (`coverage`, the stage's
    /// fallback for the frame AppKit reports mid-transition). Covering the display alone is not full
    /// screen: a window that keeps a minimum as wide as the display the host built around it covers 98 %
    /// of it, and Aa did nothing for Claude kept at 1987 pt (Sill.log, 2026-12-18: "Claude keeps
    /// 1987×400 pt (asked 294×184)", the display 1987×1274). A window tiled to fill the virtual display
    /// counts as sized too: the host resizes a staged window at every select, and nobody tiles on that display.
    static func makesUp(staged: Bool, fitted: Bool, axFullScreen: Bool, stageFullScreen: Bool, coverage: Double) -> Bool {
        guard staged else { return fitted }
        if axFullScreen { return false }
        return !(stageFullScreen && coverage >= 0.9)
    }

    /// Whether the app's focused window (Accessibility, `axTitle`) is the streamed window, whose presses are
    /// owed: their frames agree, and so do their titles where both have one. The streamed window's title is
    /// the window server's now (`serverTitle`), never one kept from an earlier press: Claude names its one
    /// window after the open conversation, and with the first press's title kept, every other conversation
    /// was another window and Aa pressed nothing (Palmdesk.log, 2026-12-20: presses only while the title was
    /// "Sill remote desktop: Android client test", none for 1.25× and 1.5× in "CRM WhatsApp group review").
    /// The title still tells two windows of one app at one frame apart (stacked new windows).
    static func isStreamed(axTitle: String?, serverTitle: String?, framesAgree: Bool) -> Bool {
        guard framesAgree else { return false }
        guard let axTitle, !axTitle.isEmpty, let serverTitle, !serverTitle.isEmpty else { return true }
        return axTitle == serverTitle
    }

    /// Actual Size's command key, ⌘0: pressed only to take the presses back from an app that was at its own
    /// size before them (AppZoomer), never to zoom.
    static func isActualSize(cmdChar: String?, modifiers: Int?) -> Bool { modifiers == 0 && cmdChar == "0" }

    /// The presses to make now: Zoom In for a positive count, Zoom Out for a negative one.
    static func change(applied: Int, wanted: Int) -> Int { wanted - applied }

    /// A menu item's command key that zooms: Zoom In's "+" (Claude's) or "=" (Electron's default role),
    /// Zoom Out's "-", with ⌘ alone (AXMenuItemCmdModifiers 0). Nil for anything else.
    static func direction(cmdChar: String?, modifiers: Int?) -> Int? {
        guard modifiers == 0, let cmdChar else { return nil }
        switch cmdChar {
        case "+", "=": return 1
        case "-": return -1
        default: return nil
        }
    }
}
