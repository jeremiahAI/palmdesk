package me.saffer.sill.android.ui

/**
 * Which arrangement a phone held upright draws (StreamScreen), and whether row 1 has room for the Trackpad
 * button (iOS: PhonePortraitLayout's `trackpadOff` and `trackpadButton`).
 *
 * - [Kind.STANDARD]: the picture in a 16:10 pane, row 1, the thumbnails, the key row and the trackpad.
 * - [Kind.LARGER]: Larger Picture, while its switch is on and a window streams: no thumbnails, the picture down to
 *   where the keyboard comes up, the trackpad the keyboard's footprint.
 * - [Kind.TRACKPAD_OFF]: the trackpad turned off (Trackpad in row 1, or This Phone › Trackpad): the trackpad and
 *   the key row go and the picture takes their room, with row 1 and the thumbnails under it. The viewport is the
 *   picture's whole box, so the Mac fits windows (and Aa) to the taller room; the Desktop, which never resizes,
 *   is fitted into it. It wins over Larger Picture, which only rearranges around a trackpad.
 *
 * The Trackpad button is in row 1 wherever every button keeps a touch target's width ([MIN_BUTTON]), except
 * with Larger Picture, whose row already holds Menus; elsewhere This Phone › Trackpad turns it on and off.
 */
object PhoneArrangement {
    enum class Kind { STANDARD, LARGER, TRACKPAD_OFF }

    /** Larger Picture needs room for six buttons (StreamScreen's old rule). */
    const val LARGER_MIN_WIDTH = 332.0
    /** A touch target's least width, dp. */
    const val MIN_BUTTON = 44.0
    /** PhoneButtons' row: 8 dp in from each side, 8 dp between buttons. */
    const val ROW_INSET = 8.0
    const val GAP = 8.0
    /** With Mic, one button more: closer together and a little narrower, so Trackpad keeps its place at 384 dp. */
    const val GAP_WITH_MIC = 6.0
    const val MIN_BUTTON_WITH_MIC = 40.0

    fun kind(trackpadShown: Boolean, largerSwitch: Boolean, windowStreaming: Boolean, widthDp: Double): Kind = when {
        !trackpadShown -> Kind.TRACKPAD_OFF
        largerSwitch && windowStreaming && widthDp >= LARGER_MIN_WIDTH -> Kind.LARGER
        else -> Kind.STANDARD
    }

    /** Each of [count] buttons' width across a row [widthDp] wide. */
    fun buttonWidth(widthDp: Double, count: Int, gap: Double = GAP): Double =
        if (count <= 0) 0.0 else (widthDp - 2 * ROW_INSET - gap * (count - 1)) / count

    /** Whether row 1 shows the Trackpad button beside its [others] (Apps, Aa, Keyboard, Mic, Desktop, Settings, Menus). */
    fun trackpadButton(kind: Kind, widthDp: Double, others: Int, mic: Boolean = false): Boolean = kind != Kind.LARGER &&
        if (mic) buttonWidth(widthDp, others + 1, GAP_WITH_MIC) >= MIN_BUTTON_WITH_MIC
        else buttonWidth(widthDp, others + 1) >= MIN_BUTTON

    /**
     * The trackpad off and the keyboard up: how many px of the picture's foot the keyboard and the key row over it
     * cover, for the picture's slide (VideoPanel's `keyboard`); 0 with nothing covered.
     */
    fun coveredPx(pictureBottomPx: Float, keyboardTopPx: Float, keyRowPx: Float): Int =
        maxOf(0f, pictureBottomPx - (keyboardTopPx - keyRowPx)).toInt()

    /** The Trackpad button's words. */
    const val BUTTON = "Trackpad"
    fun buttonAction(shown: Boolean): String = if (shown) "Hide the trackpad" else "Show the trackpad"
    const val SWITCH = "Trackpad"
    const val NOTE = "Off, held upright, the picture takes the trackpad’s room and you touch it directly; the buttons and window thumbnails stay under it."
}
