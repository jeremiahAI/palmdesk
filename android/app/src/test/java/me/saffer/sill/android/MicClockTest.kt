package me.saffer.sill.android

import me.saffer.sill.android.audio.MicClock
import org.junit.Assert.assertEquals
import org.junit.Test

class MicClockTest {
    private val clock = MicClock()
    private var next = 100.0

    /** A 20 ms buffer the recorder says was heard `off` seconds from where the last one ended. */
    private fun buffer(off: Double): Double = (clock.heard(960, next + off) - next).also { next += 0.02 }

    @Test fun aSteadyRecorderIsBelieved() {
        for (off in listOf(0.0, 0.004, -0.009, 0.02, 0.0)) assertEquals(off, buffer(off), 1e-6)
    }

    /** Seen on a busy phone: the recorder's clock 170 ms ahead for three buffers, then right again. */
    @Test fun aJumpThatGoesBackIsNoHole() {
        repeat(5) { buffer(0.0) }
        for (off in listOf(0.172, 0.2, 0.136)) assertEquals(0.0, buffer(off), 1e-6)
        assertEquals(0.0, buffer(0.0), 1e-6)
        for (off in listOf(-0.08, -0.06)) assertEquals(0.0, buffer(off), 1e-6)
        assertEquals(0.0, buffer(0.0), 1e-6)
    }

    @Test fun aHoleThatStaysIsBelieved() {
        repeat(5) { buffer(0.0) }
        val said = List(20) { buffer(0.2) }
        assertEquals(0.0, said[13], 1e-6)
        assertEquals(0.2, said[15], 1e-6)
        assertEquals(0.2, said[19], 1e-6)
    }

    @Test fun everyJumpWaitsItsOwnTime() {
        buffer(0.0)
        repeat(10) { assertEquals(0.0, buffer(0.2), 1e-6) }
        buffer(0.0)
        repeat(10) { assertEquals(0.0, buffer(0.2), 1e-6) }
    }

    /** The recorder stood still: nothing to wait for. */
    @Test fun aLongStopIsBelievedAtOnce() {
        buffer(0.0)
        assertEquals(3.0, buffer(3.0), 1e-6)
        assertEquals(-5.0, buffer(-5.0), 1e-6)
    }
}
