package me.saffer.sill.android.ui.input

import kotlin.math.hypot

/**
 * The picture's touch and hold (iOS: SillClientCore's TouchHold, the same rules): one finger held [PRESS_MS] and
 * lifted where it was pressed is a right click there; held and then moved past [SLOP_DP] it drags with the left
 * button, from where it was pressed to where it lifts, so a window, a slider or a selection moves under the
 * finger. Without a trackpad (PhoneArrangement.Kind.TRACKPAD_OFF, full screen) this is the only drag a finger has.
 * Behind This Phone › Hold, Then Drag, on unless turned off: off, the hold right-clicks at once, as before.
 * Points are the frame fractions DirectTouchView sends; [moved] takes the finger's travel in dp from the press.
 */
class TouchHold {
    sealed class Send {
        data class LeftDown(val x: Double, val y: Double) : Send()
        data class Move(val x: Double, val y: Double) : Send()
        data class LeftUp(val x: Double, val y: Double) : Send()
        data class RightClick(val x: Double, val y: Double) : Send()
    }

    private var start: Pair<Double, Double>? = null
    private var last = 0.5 to 0.5
    var dragging = false; private set
    val held: Boolean get() = start != null

    /** The hold recognized at [x], [y]: off ([drags] false), a right click at once and nothing held. */
    fun began(x: Double, y: Double, drags: Boolean): List<Send> {
        if (!drags) return listOf(Send.RightClick(x, y))
        start = x to y; last = x to y
        return emptyList()
    }

    /** The finger at [x], [y], [travelDp] from where it was pressed. */
    fun moved(x: Double, y: Double, travelDp: Double): List<Send> {
        val s = start ?: return emptyList()
        last = x to y
        if (dragging) return listOf(Send.Move(x, y))
        if (travelDp <= SLOP_DP) return emptyList()
        dragging = true
        return listOf(Send.LeftDown(s.first, s.second), Send.Move(x, y))
    }

    fun ended(x: Double, y: Double): List<Send> {
        val s = start ?: return emptyList()
        val out = if (dragging) listOf(Send.LeftUp(x, y)) else listOf(Send.RightClick(s.first, s.second))
        reset(); return out
    }

    /** Cancelled, a second finger, or the view gone: a drag's button goes up where the finger last was, nothing clicks. */
    fun cancelled(): List<Send> {
        if (start == null) return emptyList()
        val out = if (dragging) listOf(Send.LeftUp(last.first, last.second)) else emptyList()
        reset(); return out
    }

    private fun reset() { start = null; dragging = false }

    companion object {
        const val PRESS_MS = 450L
        const val SLOP_DP = 8.0
        const val TITLE = "Hold, Then Drag"
        const val FOOTNOTE = "Touch and hold a moment, then move your finger to drag what’s under it: a window, a slider or a selection. Lift without moving to right-click. Off, touch and hold right-clicks at once."

        /** The finger's travel in dp. */
        fun travel(dxPx: Float, dyPx: Float, density: Float): Double = hypot(dxPx.toDouble(), dyPx.toDouble()) / density
    }
}
