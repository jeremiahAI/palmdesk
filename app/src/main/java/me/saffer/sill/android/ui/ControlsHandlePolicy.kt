package me.saffer.sill.android.ui

/**
 * Full screen's controls handle (iOS: ControlsHandlePolicy in FullScreen.swift, the same rules): a small
 * pill resting on an edge of the screen, dragged to any edge and snapped there, faded after a few idle
 * seconds. Plain numbers, so the JVM tests check it without Compose.
 */
object ControlsHandlePolicy {
    enum class Edge { LEFT, RIGHT, TOP, BOTTOM }

    /** An edge, and how far along it the handle's centre sits: 0 at the top or left end, 1 at the other. */
    data class Spot(val edge: Edge, val along: Float)

    val DEFAULT = Spot(Edge.RIGHT, 0.35f)
    const val FADE_AFTER_MS = 3000L
    const val FADED_ALPHA = 0.3f
    const val SHOWN_ALPHA = 0.85f

    val Edge.isSide: Boolean get() = this == Edge.LEFT || this == Edge.RIGHT

    /** The edge nearest a handle dropped with its centre at (cx, cy) in a w × h room, and how far along it. */
    fun snap(cx: Float, cy: Float, w: Float, h: Float): Spot {
        if (w <= 0f || h <= 0f) return DEFAULT
        val distances = listOf(Edge.LEFT to cx, Edge.RIGHT to w - cx, Edge.TOP to cy, Edge.BOTTOM to h - cy)
        val edge = distances.minBy { it.second }.first
        val along = if (edge.isSide) cy / h else cx / w
        return Spot(edge, along.coerceIn(0f, 1f))
    }

    /** The pill's width and height on `edge`: long along the edge, short across it. */
    fun size(edge: Edge, long: Float, short: Float): Pair<Float, Float> = if (edge.isSide) short to long else long to short

    /** What the room keeps clear: the gesture bar or home indicator, the camera cutout. */
    data class Insets(val left: Float = 0f, val top: Float = 0f, val right: Float = 0f, val bottom: Float = 0f)

    /**
     * The top-left of a hw × hh handle at `spot` in a w × h room: `margin` inside the kept-clear edge, and
     * along the edge as far as the room allows, so it never sits on the gesture bar or under the cutout.
     */
    fun place(spot: Spot, w: Float, h: Float, hw: Float, hh: Float, clear: Insets, margin: Float): Pair<Float, Float> {
        val minX = clear.left + margin
        val maxX = maxOf(minX, w - clear.right - margin - hw)
        val minY = clear.top + margin
        val maxY = maxOf(minY, h - clear.bottom - margin - hh)
        val x = when (spot.edge) {
            Edge.LEFT -> minX
            Edge.RIGHT -> maxX
            else -> (spot.along * w - hw / 2).coerceIn(minX, maxX)
        }
        val y = when (spot.edge) {
            Edge.TOP -> minY
            Edge.BOTTOM -> maxY
            else -> (spot.along * h - hh / 2).coerceIn(minY, maxY)
        }
        return x to y
    }

    /**
     * The top-left of the opened row (rw × rh) beside a handle at (hx, hy) of hw × hh: into the room from
     * the handle's edge, `gap` away, centred on the handle and kept inside the room's clear area.
     */
    fun rowPlace(edge: Edge, hx: Float, hy: Float, hw: Float, hh: Float, rw: Float, rh: Float,
                 w: Float, h: Float, clear: Insets, gap: Float): Pair<Float, Float> {
        val minX = clear.left + gap
        val maxX = maxOf(minX, w - clear.right - gap - rw)
        val minY = clear.top + gap
        val maxY = maxOf(minY, h - clear.bottom - gap - rh)
        val (x, y) = when (edge) {
            Edge.LEFT -> (hx + hw + gap) to (hy + hh / 2 - rh / 2)
            Edge.RIGHT -> (hx - gap - rw) to (hy + hh / 2 - rh / 2)
            Edge.TOP -> (hx + hw / 2 - rw / 2) to (hy + hh + gap)
            Edge.BOTTOM -> (hx + hw / 2 - rw / 2) to (hy - gap - rh)
        }
        return x.coerceIn(minX, maxX) to y.coerceIn(minY, maxY)
    }

    /** Whether the handle is faded: idle for [FADE_AFTER_MS], and its row closed. */
    fun faded(idleMs: Long, open: Boolean): Boolean = !open && idleMs >= FADE_AFTER_MS

    /** Zoom's button: the picture's scale, and whether a tap (back to 1×) does anything. */
    fun zoomLabel(scale: Double): String =
        if (scale <= 1.0 + 1e-3) "1×" else "%.1f×".format(java.util.Locale.ROOT, scale)

    fun encode(spot: Spot): String = "${spot.edge.name}:${spot.along}"

    fun decode(text: String?): Spot {
        val parts = text?.split(":") ?: return DEFAULT
        if (parts.size != 2) return DEFAULT
        val edge = Edge.entries.firstOrNull { it.name == parts[0] } ?: return DEFAULT
        val along = parts[1].toFloatOrNull()?.takeIf { it.isFinite() } ?: return DEFAULT
        return Spot(edge, along.coerceIn(0f, 1f))
    }
}
