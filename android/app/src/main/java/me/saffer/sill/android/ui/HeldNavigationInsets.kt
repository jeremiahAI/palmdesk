package me.saffer.sill.android.ui

/** Keeps the keyboard's navigation bar out of the picture's measurements. All sides are in pixels. */
internal object HeldNavigationInsets {
    data class Insets(val left: Int = 0, val top: Int = 0, val right: Int = 0, val bottom: Int = 0)

    data class Side(val held: Int, val pending: Rise? = null)
    data class Rise(val size: Int, val dueAt: Long)

    data class State(val left: Side, val top: Side, val right: Side, val bottom: Side) {
        val insets get() = Insets(left.held, top.held, right.held, bottom.held)
        val nextUpdateAt get() = listOfNotNull(left.pending?.dueAt, top.pending?.dueAt,
            right.pending?.dueAt, bottom.pending?.dueAt).minOrNull()
    }

    fun start(insets: Insets, keyboardUp: Boolean): State {
        val initial = if (keyboardUp) Insets() else insets
        return State(Side(initial.left), Side(initial.top), Side(initial.right), Side(initial.bottom))
    }

    fun update(state: State, insets: Insets, keyboardUp: Boolean, now: Long): State {
        fun side(previous: Side, size: Int): Side {
            if (keyboardUp) return Side(previous.held)
            if (size <= previous.held) return Side(size)
            val rise = previous.pending?.takeIf { it.size == size } ?: Rise(size, now + 600)
            return if (now >= rise.dueAt) Side(size) else Side(previous.held, rise)
        }
        return State(side(state.left, insets.left), side(state.top, insets.top),
            side(state.right, insets.right), side(state.bottom, insets.bottom))
    }
}
