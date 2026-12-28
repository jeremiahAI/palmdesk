package me.saffer.sill.android

import me.saffer.sill.android.protocol.TextFocus
import me.saffer.sill.android.ui.input.KeyboardSlide
import me.saffer.sill.android.ui.input.KeyboardSlide.Span
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The picture slides above the keyboard (KeyboardSlide), and kind 64's optional frames. */
class KeyboardSlideTest {
    // A 1000 px pane with a 400 px keyboard: 600 px above it, 10 px margin.
    private fun slide(a: Span?, current: Double = 0.0, keyboard: Double = 400.0) = KeyboardSlide.offset(a, current, 1000.0, keyboard, 10.0)

    // A 1000-high pane, the picture letterboxed at 300..700, a 400 keyboard (top at 600).
    @Test fun theLetterboxedPictureSitsOnTheKeyboard() {
        assertEquals(100.0, KeyboardSlide.offset(null, 0.0, 1000.0, 400.0, 12.0, picture = Span(300.0, 700.0)), 1e-9)
    }
    @Test fun neverPastThePaneTop() =
        assertEquals(100.0, KeyboardSlide.freeLift(Span(100.0, 900.0), 1000.0, 600.0), 1e-9)
    @Test fun aPictureAlreadyClearIsLeft() =
        assertEquals(0.0, KeyboardSlide.freeLift(Span(0.0, 500.0), 1000.0, 400.0), 1e-9)
    @Test fun aFieldNeedingMoreStillWins() {
        // The field at 760..800 needs 212 (800 + 12 - 600); the free lift is 100.
        assertEquals(212.0, KeyboardSlide.offset(Span(760.0, 800.0), 0.0, 1000.0, 400.0, 12.0, picture = Span(300.0, 700.0)), 1e-9)
    }
    @Test fun aFieldNeedingLessKeepsTheFreeLift() =
        assertEquals(100.0, KeyboardSlide.offset(Span(350.0, 380.0), 0.0, 1000.0, 400.0, 12.0, picture = Span(300.0, 700.0)), 1e-9)
    @Test fun noKeyboardNoLift() = assertEquals(0.0, KeyboardSlide.offset(null, 50.0, 1000.0, 0.0, 12.0, picture = Span(300.0, 700.0)), 1e-9)
    @Test fun keysStripWhereThePictureKeepsAThird() {
        assertEquals(true, KeyboardSlide.keysStripFits(2340.0, 900.0, 150.0))
        assertEquals("a short landscape phone: no strip", false, KeyboardSlide.keysStripFits(1080.0, 600.0, 150.0))
        assertEquals("exactly a third left: strip", true, KeyboardSlide.keysStripFits(900.0, 450.0, 150.0))
        assertEquals("no keyboard: no strip", false, KeyboardSlide.keysStripFits(2340.0, 0.0, 150.0))
    }

    @Test fun aFieldAboveTheKeyboardStays() = assertEquals(0.0, slide(Span(100.0, 140.0)), 0.0)
    @Test fun aFieldUnderTheKeyboardRisesJustAboveIt() = assertEquals(350.0, slide(Span(900.0, 940.0)), 0.0)
    @Test fun neverMoreThanTheKeyboard() = assertEquals(400.0, slide(Span(980.0, 1200.0)), 0.0)
    @Test fun noKeyboardNoSlide() = assertEquals(0.0, slide(Span(900.0, 940.0), current = 300.0, keyboard = 0.0), 0.0)
    @Test fun inViewKeepsTheCurrentSlide() = assertEquals(300.0, slide(Span(700.0, 720.0), current = 300.0), 0.0)
    @Test fun aCaretBelowMovesUpByTheLeast() = assertEquals(340.0, slide(Span(900.0, 930.0), current = 300.0), 0.0)
    @Test fun aCaretAboveMovesDown() = assertEquals(190.0, slide(Span(200.0, 220.0), current = 300.0), 0.0)
    @Test fun neverBelowZero() = assertEquals(0.0, slide(Span(5.0, 20.0), current = 100.0), 0.0)
    @Test fun noAnchorKeepsTheSlide() = assertEquals(120.0, slide(null, current = 120.0), 0.0)

    @Test fun aFittingFieldIsTheAnchor() {
        val field = Span(700.0, 900.0)
        assertEquals(field, KeyboardSlide.anchor(field, Span(720.0, 740.0), null, 580.0))
    }
    @Test fun aTallFieldFollowsTheCaret() {
        val caret = Span(820.0, 840.0)
        assertEquals(caret, KeyboardSlide.anchor(Span(0.0, 990.0), caret, Span(500.0, 540.0), 580.0))
    }
    @Test fun aTallFieldWithoutCaretKeepsTheTap() {
        val tap = Span(500.0, 540.0)
        assertEquals(tap, KeyboardSlide.anchor(Span(0.0, 990.0), null, tap, 580.0))
    }
    @Test fun aTallFieldAloneKeepsItsTop() = assertEquals(Span(10.0, 590.0), KeyboardSlide.anchor(Span(10.0, 990.0), null, null, 580.0))
    @Test fun noFrameKeepsTheTap() = assertEquals(Span(1.0, 2.0), KeyboardSlide.anchor(null, null, Span(1.0, 2.0), 580.0))
    @Test fun nothingIsNoAnchor() = assertNull(KeyboardSlide.anchor(null, null, null, 580.0))

    private val tallPicture = Span(100.0, 900.0)
    private fun tapSlide(tap: Span?): Double {
        val anchor = KeyboardSlide.anchor(null, null, tap, 576.0)
        return KeyboardSlide.offset(anchor, 0.0, 1000.0, 400.0, 12.0, picture = tallPicture)
    }

    @Test fun aLowTapWithoutFramesClearsTheKeyboard() {
        val low = Span(832.0, 874.0)
        assertEquals(600.0 - 12.0, low.bottom - tapSlide(low), 0.0)
    }
    @Test fun aVisibleTapNeedsOnlyTheFreeLift() =
        assertEquals(KeyboardSlide.freeLift(tallPicture, 1000.0, 400.0), tapSlide(Span(382.0, 424.0)), 0.0)
    @Test fun noFramesOrTapNeedsOnlyTheFreeLift() =
        assertEquals(KeyboardSlide.freeLift(tallPicture, 1000.0, 400.0), tapSlide(null), 0.0)

    @Test fun framesParse() {
        val f = TextFocus.parse("""{"editable":true,"field":{"x":0.1,"y":0.5,"w":0.8,"h":0.1},"caret":{"x":0.2,"y":0.52,"w":0,"h":0.02}}""".toByteArray())!!
        assertEquals(TextFocus.Frame(0.1, 0.5, 0.8, 0.1), f.field)
        assertEquals(0.6, f.field!!.bottom, 1e-9)
        assertEquals(0.0, f.caret!!.w, 0.0)
    }
    @Test fun noFramesAsBefore() = assertNull(TextFocus.parse("""{"editable":true}""".toByteArray())!!.field)
    @Test fun aMalformedFrameIsDropped() {
        val f = TextFocus.parse("""{"editable":true,"field":{"x":0.1},"caret":"x"}""".toByteArray())!!
        assertEquals(true, f.editable); assertNull(f.field); assertNull(f.caret)
    }
    @Test fun notEditableCarriesNoFrame() =
        assertNull(TextFocus.parse("""{"editable":false,"field":{"x":0.1,"y":0.5,"w":0.8,"h":0.1}}""".toByteArray())!!.field)
}
