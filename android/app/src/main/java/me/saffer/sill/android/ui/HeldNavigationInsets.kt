package me.saffer.sill.android.ui

/** Keeps the keyboard's navigation bar out of the picture's measurements. All sides are in pixels. */
internal object HeldNavigationInsets {
    data class Insets(val left: Int = 0, val top: Int = 0, val right: Int = 0, val bottom: Int = 0)

    data class Side(val held: Int, val pending: Change? = null)
    data class Change(val size: Int, val dueAt: Long)

    /** [settlesAt]: until then after the keyboard leaves, its bar may still be coming or going. */
    data class State(val left: Side, val top: Side, val right: Side, val bottom: Side,
                     val keyboardUp: Boolean = false, val settlesAt: Long = 0) {
        val insets get() = Insets(left.held, top.held, right.held, bottom.held)
        val nextUpdateAt get() = listOfNotNull(left.pending?.dueAt, top.pending?.dueAt,
            right.pending?.dueAt, bottom.pending?.dueAt).minOrNull()
    }

    const val SETTLE_MS = 600L

    fun start(insets: Insets, keyboardUp: Boolean): State {
        val initial = if (keyboardUp) Insets() else insets
        return State(Side(initial.left), Side(initial.top), Side(initial.right), Side(initial.bottom), keyboardUp)
    }

    /**
     * Frozen while the keyboard is up. With it away a bar that goes is taken at once and one that comes only
     * after it has stayed [SETTLE_MS]; just after the keyboard closes, both wait.
     */
    fun update(state: State, insets: Insets, keyboardUp: Boolean, now: Long): State {
        val settlesAt = if (state.keyboardUp && !keyboardUp) now + SETTLE_MS else state.settlesAt
        fun side(previous: Side, size: Int): Side {
            if (keyboardUp || size == previous.held) return Side(previous.held)
            if (size < previous.held && now >= settlesAt) return Side(size)
            val change = previous.pending?.takeIf { it.size == size } ?: Change(size, now + SETTLE_MS)
            return if (now >= change.dueAt) Side(size) else Side(previous.held, change)
        }
        return State(side(state.left, insets.left), side(state.top, insets.top),
            side(state.right, insets.right), side(state.bottom, insets.bottom), keyboardUp, settlesAt)
    }
}
