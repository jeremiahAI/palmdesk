package me.saffer.sill.android.ui.input

import me.saffer.sill.android.ui.input.TouchHold.Send
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Hold, Then Drag: the same rules as iOS's TouchHold (Tests/checks/touch-hold). */
class TouchHoldTest {
    @Test fun offRightClicksAtOnceAndHoldsNothing() {
        val h = TouchHold()
        assertEquals(listOf(Send.RightClick(0.2, 0.3)), h.began(0.2, 0.3, drags = false))
        assertFalse(h.held)
        assertEquals(emptyList<Send>(), h.moved(0.5, 0.5, 40.0))
        assertEquals(emptyList<Send>(), h.ended(0.5, 0.5))
    }

    @Test fun liftedInPlaceRightClicksWherePressed() {
        val h = TouchHold()
        assertEquals(emptyList<Send>(), h.began(0.2, 0.3, drags = true))
        assertTrue(h.held)
        assertEquals(emptyList<Send>(), h.moved(0.21, 0.3, 8.0))
        assertEquals(listOf(Send.RightClick(0.2, 0.3)), h.ended(0.21, 0.3))
        assertFalse(h.held)
    }

    @Test fun movedPastTheSlopDragsFromThePress() {
        val h = TouchHold()
        h.began(0.2, 0.3, drags = true)
        assertEquals(listOf(Send.LeftDown(0.2, 0.3), Send.Move(0.3, 0.3)), h.moved(0.3, 0.3, 8.1))
        assertTrue(h.dragging)
        assertEquals(listOf(Send.Move(0.25, 0.3)), h.moved(0.25, 0.3, 4.0))
        assertEquals(listOf(Send.LeftUp(0.4, 0.5)), h.ended(0.4, 0.5))
        assertFalse(h.dragging)
    }

    @Test fun cancelLetsADragGoWhereItWas() {
        val h = TouchHold()
        h.began(0.2, 0.3, drags = true)
        h.moved(0.6, 0.7, 30.0)
        assertEquals(listOf(Send.LeftUp(0.6, 0.7)), h.cancelled())
        assertEquals(emptyList<Send>(), h.cancelled())
        h.began(0.2, 0.3, drags = true)
        assertEquals(emptyList<Send>(), h.cancelled())
    }

    @Test fun travelIsInDp() {
        assertEquals(10.0, TouchHold.travel(18f, 24f, 3f), 1e-9)
    }
}
