package me.saffer.sill.android.ui.input

import kotlin.math.min

/**
 * How far the picture slides up while the keyboard is up, instead of the Mac's window being resized: just
 * enough to keep what is being typed into between the pane's top and the keyboard. Pane pixels throughout,
 * y down; `keyboard` is how much of the pane's bottom the keyboard covers. The last tap can anchor
 * the slide without field or caret frames, including when the keyboard opens by its button.
 */
object KeyboardSlide {
    /**
     * Full screen's keys strip (esc, tab, the modifiers, the arrows) sits on top of the keyboard while the
     * picture keeps at least a third of the room above it; otherwise it stays away (a short landscape
     * phone), and the keyboard alone covers the picture.
     */
    fun keysStripFits(room: Double, keyboard: Double, strip: Double): Boolean =
        room > 0 && keyboard > 0 && room - keyboard - strip >= room / 3

    /** A vertical span of the pane. */
    data class Span(val top: Double, val bottom: Double) { val height get() = bottom - top }

    /**
     * What to keep in view: the whole field when it fits above the keyboard (a one-line field, a composer
     * that grows); in a taller one (an editor, a long draft) the caret's line, else the tapped line, else
     * the field's top.
     */
    fun anchor(field: Span?, caret: Span?, tap: Span?, room: Double): Span? = when {
        field != null && field.height <= room -> field
        caret != null -> caret
        tap != null -> tap
        field != null -> Span(field.top, field.top + min(field.height, room))
        else -> null
    }

    /**
     * The slide that hides nothing: the picture up through the empty band above it (a letterboxed picture,
     * upright) until its bottom sits on the keyboard, never past the pane's top. So the whole picture shows
     * above the keyboard whenever it fits, with or without a text field to follow.
     */
    fun freeLift(picture: Span?, paneH: Double, keyboard: Double): Double {
        if (picture == null || keyboard <= 0 || paneH <= 0) return 0.0
        return min(picture.bottom - (paneH - keyboard), picture.top).coerceAtLeast(0.0)
    }

    /**
     * The slide from `current`: unchanged while the anchor is in view, else the least move that brings it
     * back, `margin` clear of the keyboard and of the pane's top; never down, never less than [freeLift]
     * of `picture`, and never more than the keyboard covers. No keyboard: none.
     */
    fun offset(anchor: Span?, current: Double, paneH: Double, keyboard: Double, margin: Double, picture: Span? = null): Double {
        if (keyboard <= 0 || paneH <= 0) return 0.0
        val cap = min(keyboard, paneH)
        val free = freeLift(picture, paneH, keyboard)
        anchor ?: return maxOf(current, free).coerceIn(0.0, cap)
        val keyboardTop = paneH - keyboard
        var o = current
        if (anchor.bottom - o > keyboardTop - margin) o = anchor.bottom + margin - keyboardTop
        if (anchor.top - o < margin) o = anchor.top - margin
        return maxOf(o, free).coerceIn(0.0, cap)
    }
}
