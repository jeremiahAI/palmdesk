package me.saffer.sill.android

import me.saffer.sill.android.net.FileLane
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FileLaneTest {
    private val offer = byteArrayOf(1, 2)
    private val cancel = byteArrayOf(3)

    @Test fun oneMessageAtATime() {
        val lane = FileLane()
        assertTrue(lane.put(offer))
        assertFalse(lane.put(cancel))
        assertArrayEquals(offer, lane.take())
        assertFalse(lane.put(cancel))                          // still being written
        lane.written()
        assertTrue(lane.put(cancel))
    }

    @Test fun whatFollowsAWaitingMessageGoesOutBehindIt() {
        val lane = FileLane()
        lane.put(offer)
        assertTrue(lane.follow(cancel))
        assertArrayEquals(byteArrayOf(1, 2, 3), lane.take())
    }

    @Test fun nothingWaitingLeavesItToTheQueue() {
        val lane = FileLane()
        assertFalse(lane.follow(cancel))
        assertNull(lane.take())
        lane.put(offer); lane.take()
        assertFalse(lane.follow(cancel))                       // the offer is on its way already
    }
}
