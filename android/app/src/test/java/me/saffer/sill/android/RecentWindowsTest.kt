package me.saffer.sill.android

import me.saffer.sill.android.client.RecentWindows
import me.saffer.sill.android.protocol.WindowInfo
import org.junit.Assert.assertEquals
import org.junit.Test

class RecentWindowsTest {
    private val windows = (1L..5L).map { WindowInfo(it, "t$it", "a$it", "b$it", 800, 600) }
    private fun order(recent: List<Long>) = RecentWindows.latestFirst(windows, recent).map { it.id }

    @Test fun theLatestUsedComesFirstThenTheNewestOpened() = assertEquals(listOf(2L, 4L, 5L, 3L, 1L), order(listOf(2, 4)))
    @Test fun withNothingUsedTheNewestOpenedComesFirst() = assertEquals(listOf(5L, 4L, 3L, 2L, 1L), order(emptyList()))
    @Test fun aClosedWindowIsSkipped() = assertEquals(listOf(3L, 5L, 4L, 2L, 1L), order(listOf(99, 3)))

    @Test fun usingAWindowMovesItToTheFront() {
        assertEquals(listOf(3L, 1L, 2L), RecentWindows.used(listOf(1, 2, 3), 3))
        assertEquals(RecentWindows.LIMIT, RecentWindows.used((1L..64L).toList(), 100).size)
    }

    @Test fun itSurvivesBeingSaved() {
        assertEquals(listOf(4294967295L, 7L), RecentWindows.decode(RecentWindows.encode(listOf(4294967295L, 7L))))
        assertEquals(emptyList<Long>(), RecentWindows.decode(null))
        assertEquals(listOf(7L), RecentWindows.decode("x,7,7,"))
    }
}
