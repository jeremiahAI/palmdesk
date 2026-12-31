package me.saffer.sill.android

import me.saffer.sill.android.protocol.PreRoll
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The last second heard before an app on the Mac listens (Sources/StreamProtocol/PreRoll.swift). */
class PreRollTest {
    private fun buffer(from: Int, count: Int = 4_800) = FloatArray(count) { (from + it).toFloat() }

    @Test fun theNewestSoundIsKeptAndTakenOnce() {
        val kept = PreRoll()
        assertNull("nothing yet", kept.drain())
        for (i in 0 until 25) kept.push(buffer(i * 4_800), 100 + i * 0.1)
        val got = kept.drain()!!
        assertEquals("0.6 s", 28_800, got.samples.size)
        assertEquals("the newest", 119_999f, got.samples.last())
        assertEquals("in order", 91_200f, got.samples.first())
        assertEquals("and when it began", 101.9, got.at, 1e-6)
        assertNull("taken once", kept.drain())
    }

    @Test fun neverMoreThanASecond() {
        val kept = PreRoll()
        for (i in 0 until 25) kept.push(buffer(i * 4_800), i * 0.1)
        assertEquals(48_000, kept.drain(5.0)!!.samples.size)
        kept.push(buffer(0, 60_000), 10.0)
        val one = kept.drain(5.0)!!
        assertEquals("one long buffer", 48_000, one.samples.size)
        assertEquals(59_999f, one.samples.last())
        assertEquals(10.25, one.at, 1e-6)
    }

    @Test fun aGapStartsAgain() {
        val kept = PreRoll()
        kept.push(buffer(0), 1.0)
        kept.push(buffer(4_800), 1.14)
        assertEquals("40 ms late follows on", 9_600, kept.drain()!!.samples.size)
        kept.push(buffer(0), 1.0)
        kept.push(buffer(4_800), 1.2)
        val got = kept.drain()!!
        assertEquals("100 ms apart does not", 4_800, got.samples.size)
        assertEquals(1.2, got.at, 1e-6)
        kept.push(buffer(0), 1.0)
        kept.clear()
        assertNull(kept.drain())
    }
}
