package me.saffer.sill.android

import me.saffer.sill.android.ui.ControlsHandlePolicy
import me.saffer.sill.android.ui.ControlsHandlePolicy.Edge
import me.saffer.sill.android.ui.ControlsHandlePolicy.Insets
import me.saffer.sill.android.ui.ControlsHandlePolicy.Spot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Full screen's controls handle: snapping, placing clear of the gesture bar, the row, fading, memory. */
class ControlsHandlePolicyTest {
    @Test fun snapsToTheNearestEdge() {
        assertEquals(Spot(Edge.LEFT, 0.5f), ControlsHandlePolicy.snap(10f, 500f, 400f, 1000f))
        assertEquals(Spot(Edge.RIGHT, 0.25f), ControlsHandlePolicy.snap(395f, 250f, 400f, 1000f))
        assertEquals(Spot(Edge.TOP, 0.5f), ControlsHandlePolicy.snap(200f, 5f, 400f, 1000f))
        assertEquals(Spot(Edge.BOTTOM, 0.75f), ControlsHandlePolicy.snap(300f, 990f, 400f, 1000f))
    }

    @Test fun snapClampsAPointDraggedOffTheRoom() {
        assertEquals(Spot(Edge.LEFT, 0f), ControlsHandlePolicy.snap(-50f, -10f, 400f, 1000f))
        assertEquals(ControlsHandlePolicy.DEFAULT, ControlsHandlePolicy.snap(1f, 1f, 0f, 0f))
    }

    @Test fun placesClearOfTheGestureBarAndCutout() {
        val clear = Insets(left = 30f, top = 40f, right = 0f, bottom = 48f)
        // On the bottom edge: above the gesture bar.
        val (_, y) = ControlsHandlePolicy.place(Spot(Edge.BOTTOM, 0.5f), 400f, 1000f, 60f, 24f, clear, 4f)
        assertEquals(1000f - 48f - 4f - 24f, y)
        // On the left edge: right of the cutout.
        val (x, _) = ControlsHandlePolicy.place(Spot(Edge.LEFT, 0.5f), 400f, 1000f, 24f, 60f, clear, 4f)
        assertEquals(34f, x)
        // At the very bottom of a side edge: still above the gesture bar.
        val (_, low) = ControlsHandlePolicy.place(Spot(Edge.RIGHT, 1f), 400f, 1000f, 24f, 60f, clear, 4f)
        assertEquals(1000f - 48f - 4f - 60f, low)
        val (rx, _) = ControlsHandlePolicy.place(Spot(Edge.RIGHT, 0.5f), 400f, 1000f, 24f, 60f, clear, 4f)
        assertEquals(400f - 4f - 24f, rx)
    }

    @Test fun pillIsLongAlongItsEdge() {
        assertEquals(24f to 60f, ControlsHandlePolicy.size(Edge.LEFT, 60f, 24f))
        assertEquals(60f to 24f, ControlsHandlePolicy.size(Edge.BOTTOM, 60f, 24f))
    }

    @Test fun rowOpensIntoTheRoomAndStaysInside() {
        val clear = Insets(bottom = 48f)
        // From the right edge, to its left, centred on the handle.
        assertEquals(96f to 470f, ControlsHandlePolicy.rowPlace(Edge.RIGHT, 372f, 470f, 24f, 60f, 268f, 60f, 400f, 1000f, clear, 8f))
        // From the bottom, above the handle, pulled back inside the room on the right.
        val (x, y) = ControlsHandlePolicy.rowPlace(Edge.BOTTOM, 330f, 924f, 60f, 24f, 268f, 60f, 400f, 1000f, clear, 8f)
        assertEquals(400f - 8f - 268f, x)
        assertEquals(924f - 8f - 60f, y)
        // From the top, below it.
        assertEquals(36f + 8f, ControlsHandlePolicy.rowPlace(Edge.TOP, 170f, 12f, 60f, 24f, 268f, 60f, 400f, 1000f, clear, 8f).second)
    }

    @Test fun fadesAfterThreeIdleSecondsUnlessOpen() {
        assertFalse(ControlsHandlePolicy.faded(2999, open = false))
        assertTrue(ControlsHandlePolicy.faded(3000, open = false))
        assertFalse(ControlsHandlePolicy.faded(60_000, open = true))
    }

    @Test fun zoomLabel() {
        assertEquals("1×", ControlsHandlePolicy.zoomLabel(1.0))
        assertEquals("2.5×", ControlsHandlePolicy.zoomLabel(2.5))
    }

    @Test fun remembersItsSpot() {
        val spot = Spot(Edge.TOP, 0.42f)
        assertEquals(spot, ControlsHandlePolicy.decode(ControlsHandlePolicy.encode(spot)))
        assertEquals(ControlsHandlePolicy.DEFAULT, ControlsHandlePolicy.decode(null))
        assertEquals(ControlsHandlePolicy.DEFAULT, ControlsHandlePolicy.decode("SIDEWAYS:0.5"))
        assertEquals(ControlsHandlePolicy.DEFAULT, ControlsHandlePolicy.decode("LEFT:NaN"))
        assertEquals(Spot(Edge.LEFT, 1f), ControlsHandlePolicy.decode("LEFT:7"))
    }
}
