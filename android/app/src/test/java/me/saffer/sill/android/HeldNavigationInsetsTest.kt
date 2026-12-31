package me.saffer.sill.android

import me.saffer.sill.android.ui.HeldNavigationInsets
import me.saffer.sill.android.ui.HeldNavigationInsets.Insets
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class HeldNavigationInsetsTest {
    private val zero = Insets()
    private val bar = Insets(bottom = 24)

    @Test fun startsFromTheWindowInsetsUnlessTheKeyboardIsUp() {
        val rotated = Insets(left = 48, top = 12)
        assertEquals(rotated, HeldNavigationInsets.start(rotated, keyboardUp = false).insets)
        assertEquals(zero, HeldNavigationInsets.start(rotated, keyboardUp = true).insets)
    }

    @Test fun aBarThatLingersAfterClosingNeverChangesThePicture() {
        var state = HeldNavigationInsets.start(zero, keyboardUp = false)
        state = HeldNavigationInsets.update(state, bar, keyboardUp = true, now = 100)
        assertEquals(zero, state.insets)
        state = HeldNavigationInsets.update(state, bar, keyboardUp = false, now = 200)
        assertEquals(zero, state.insets)
        assertEquals(800L, state.nextUpdateAt)
        state = HeldNavigationInsets.update(state, zero, keyboardUp = false, now = 240)
        assertEquals(zero, state.insets)
        assertNull(state.nextUpdateAt)
    }

    @Test fun aBarThatLeavesWithTheKeyboardAndComesBackNeverChangesThePicture() {
        var state = HeldNavigationInsets.start(bar, keyboardUp = false)
        state = HeldNavigationInsets.update(state, zero, keyboardUp = true, now = 100)
        state = HeldNavigationInsets.update(state, zero, keyboardUp = false, now = 200)
        assertEquals(bar, state.insets)
        state = HeldNavigationInsets.update(state, bar, keyboardUp = false, now = 260)
        assertEquals(bar, state.insets)
        assertNull(state.nextUpdateAt)
        state = HeldNavigationInsets.update(state, zero, keyboardUp = false, now = 900)
        assertEquals(zero, state.insets)
    }

    @Test fun aPersistentBarIsAcceptedAtSixHundredMilliseconds() {
        var state = HeldNavigationInsets.start(zero, keyboardUp = false)
        state = HeldNavigationInsets.update(state, bar, keyboardUp = false, now = 100)
        state = HeldNavigationInsets.update(state, bar, keyboardUp = false, now = 699)
        assertEquals(zero, state.insets)
        state = HeldNavigationInsets.update(state, bar, keyboardUp = false, now = 700)
        assertEquals(bar, state.insets)
        assertNull(state.nextUpdateAt)
    }

    @Test fun smallerSidesApplyAtOnceWhileLargerSidesWaitIndependently() {
        var state = HeldNavigationInsets.start(Insets(left = 48, top = 12), keyboardUp = false)
        state = HeldNavigationInsets.update(state, Insets(top = 8, right = 40), keyboardUp = false, now = 0)
        assertEquals(Insets(top = 8), state.insets)
        state = HeldNavigationInsets.update(state, Insets(top = 8, right = 40, bottom = 24), keyboardUp = false, now = 250)
        state = HeldNavigationInsets.update(state, Insets(top = 8, right = 40, bottom = 24), keyboardUp = false, now = 600)
        assertEquals(Insets(top = 8, right = 40), state.insets)
        assertEquals(850L, state.nextUpdateAt)
    }

    @Test fun aDifferentRiseOrReopeningTheKeyboardRestartsTheWait() {
        var state = HeldNavigationInsets.start(bar, keyboardUp = false)
        state = HeldNavigationInsets.update(state, Insets(bottom = 50), keyboardUp = false, now = 0)
        state = HeldNavigationInsets.update(state, Insets(bottom = 48), keyboardUp = false, now = 500)
        assertEquals(1100L, state.nextUpdateAt)
        state = HeldNavigationInsets.update(state, zero, keyboardUp = true, now = 1099)
        assertEquals(bar, state.insets)
        assertNull(state.nextUpdateAt)
        state = HeldNavigationInsets.update(state, Insets(bottom = 48), keyboardUp = false, now = 1200)
        assertEquals(1800L, state.nextUpdateAt)
    }
}
