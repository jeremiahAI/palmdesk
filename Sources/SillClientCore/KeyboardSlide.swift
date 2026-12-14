import CoreGraphics

/// How far full screen's picture slides up while the keyboard is up, instead of the Mac's window being
/// resized: just enough to keep what is being typed into between the room's top and the keyboard. The
/// host sends the field's and the caret's frames with text focus (TextFocus `field`, `caret`); with none,
/// the line this device last pressed stands in. Points of the picture's pane throughout, y down; `keyboard`
/// is how much of the pane's bottom the keyboard covers. Android's `KeyboardSlide` is the same rule.
@_spi(iOSApp) public enum KeyboardSlide {
    /// A vertical span of the pane.
    public struct Span: Equatable, Sendable {
        public var top: CGFloat, bottom: CGFloat
        public init(top: CGFloat, bottom: CGFloat) { self.top = top; self.bottom = bottom }
        public var height: CGFloat { bottom - top }
    }

    /// What to keep in view: the whole field when it fits above the keyboard (a one-line field, a composer
    /// that grows); in a taller one (an editor, a long draft) the caret's line, else the pressed line, else
    /// the field's top.
    public static func anchor(field: Span?, caret: Span?, press: Span?, room: CGFloat) -> Span? {
        if let field, field.height <= room { return field }
        if let caret { return caret }
        if let press { return press }
        if let field { return Span(top: field.top, bottom: field.top + min(field.height, room)) }
        return nil
    }

    /// The slide that hides nothing: the picture up through the empty band above it (a letterboxed picture,
    /// upright) until its bottom sits on the keyboard, never past the pane's top. So the whole picture shows
    /// above the keyboard whenever it fits, with or without a text field to follow.
    public static func freeLift(picture: Span?, paneHeight: CGFloat, keyboard: CGFloat) -> CGFloat {
        guard let picture, keyboard > 0, paneHeight > 0 else { return 0 }
        return max(0, min(picture.bottom - (paneHeight - keyboard), picture.top))
    }

    /// The slide from `current`: unchanged while the anchor is in view, else the least move that brings it
    /// back, `margin` clear of the keyboard and of the pane's top; never down, never less than ``freeLift``
    /// of `picture`, and never more than the keyboard covers. No keyboard: none.
    public static func offset(anchor: Span?, current: CGFloat, paneHeight: CGFloat, keyboard: CGFloat, margin: CGFloat,
                              picture: Span? = nil) -> CGFloat {
        guard keyboard > 0, paneHeight > 0 else { return 0 }
        let cap = min(keyboard, paneHeight)
        let free = freeLift(picture: picture, paneHeight: paneHeight, keyboard: keyboard)
        guard let anchor else { return min(max(current, free, 0), cap) }
        let keyboardTop = paneHeight - keyboard
        var o = current
        if anchor.bottom - o > keyboardTop - margin { o = anchor.bottom + margin - keyboardTop }
        if anchor.top - o < margin { o = anchor.top - margin }
        return min(max(o, free, 0), cap)
    }

    /// The pressed line's span around `y`: about a line of text, a little more below than above.
    public static func pressSpan(y: CGFloat, margin: CGFloat) -> Span { Span(top: y - margin * 1.5, bottom: y + margin * 2) }
    /// Clear of the keyboard and of the top, in points.
    public static let margin: CGFloat = 12

    /// Full screen's keys strip (esc, tab, the modifiers, the arrows) on top of the keyboard: this tall.
    public static let strip: CGFloat = 48

    /// Whether the strip sits on the keyboard: only while the picture keeps at least a third of the room
    /// above it (not on a short landscape phone, where the keyboard alone covers enough).
    public static func keysStripFits(room: CGFloat, keyboard: CGFloat, strip: CGFloat) -> Bool {
        room > 0 && keyboard > 0 && room - keyboard - strip >= room / 3
    }
}
