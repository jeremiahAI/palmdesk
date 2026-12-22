package me.saffer.sill.android

import me.saffer.sill.android.ui.PhoneArrangement
import me.saffer.sill.android.ui.PhoneArrangement.Kind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Which arrangement a phone upright draws, and where row 1 has room for the Trackpad button. */
class PhoneArrangementTest {
    @Test fun trackpadOffWinsOverLargerPicture() {
        assertEquals(Kind.TRACKPAD_OFF, PhoneArrangement.kind(trackpadShown = false, largerSwitch = true, windowStreaming = true, widthDp = 384.0))
        assertEquals(Kind.TRACKPAD_OFF, PhoneArrangement.kind(false, false, false, 300.0))
    }

    @Test fun largerPictureNeedsAWindowAndRoom() {
        assertEquals(Kind.LARGER, PhoneArrangement.kind(true, true, true, 332.0))
        assertEquals(Kind.STANDARD, PhoneArrangement.kind(true, true, true, 331.0))
        assertEquals(Kind.STANDARD, PhoneArrangement.kind(true, true, false, 384.0))
        assertEquals(Kind.STANDARD, PhoneArrangement.kind(true, false, true, 384.0))
    }

    @Test fun buttonWidthKeepsInsetsAndGaps() {
        // 384 dp: 384 - 16 - 5 * 8 = 328, six buttons of 54.67.
        assertEquals(328.0 / 6, PhoneArrangement.buttonWidth(384.0, 6), 1e-9)
        assertEquals(0.0, PhoneArrangement.buttonWidth(384.0, 0), 1e-9)
    }

    @Test fun trackpadButtonOnlyWhereItFits() {
        // A Galaxy S25 (384 dp): six buttons, and seven with Menus, keep 44 dp.
        assertTrue(PhoneArrangement.trackpadButton(Kind.STANDARD, 384.0, 5))
        assertTrue(PhoneArrangement.trackpadButton(Kind.TRACKPAD_OFF, 384.0, 6))
        // 360 dp with Menus: seven at 40.6 dp, too narrow.
        assertFalse(PhoneArrangement.trackpadButton(Kind.STANDARD, 360.0, 6))
        // 312 dp, six buttons: 42.7 (320 dp is just 44).
        assertFalse(PhoneArrangement.trackpadButton(Kind.STANDARD, 312.0, 5))
        // Larger Picture's row already holds Menus.
        assertFalse(PhoneArrangement.trackpadButton(Kind.LARGER, 412.0, 5))
    }

    @Test fun trackpadKeepsItsPlaceBesideMic() {
        // 384 dp with Menus and Mic: eight buttons of 40.75.
        assertTrue(PhoneArrangement.trackpadButton(Kind.STANDARD, 384.0, 7, mic = true))
        assertFalse(PhoneArrangement.trackpadButton(Kind.STANDARD, 360.0, 7, mic = true))
        assertFalse(PhoneArrangement.trackpadButton(Kind.LARGER, 412.0, 6, mic = true))
    }

    @Test fun keyboardCoverOfThePicture() {
        // Picture to 1500 px, keyboard top 1200, key row 130 px: 430 px covered.
        assertEquals(430, PhoneArrangement.coveredPx(1500f, 1200f, 130f))
        assertEquals(0, PhoneArrangement.coveredPx(900f, 1200f, 130f))
    }
}
