package me.saffer.sill.android

import me.saffer.sill.android.client.ScreenResume
import me.saffer.sill.android.client.ScreenResume.Memory
import me.saffer.sill.android.client.ScreenResume.Plan
import me.saffer.sill.android.client.ScreenResume.Source
import me.saffer.sill.android.protocol.StreamSource
import me.saffer.sill.android.protocol.WindowInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The screen a session ended on, shown again by the next session to the same Mac (iOS: Tests/checks/screen-resume). */
class ScreenResumeTest {
    private fun w(id: Long, bundle: String, title: String) = WindowInfo(id, title, bundle, bundle, 1200, 800)
    private val claude = w(41, "com.anthropic.claudefordesktop", "Claude")
    private val safari = w(7, "com.apple.Safari", "Start Page")
    private val list = listOf(safari, claude)
    private val t0 = 1_800_000_000_000L
    private val kept = Memory("M1", "Studio", Source.Window(41, claude.bundleID, "Claude"), true, t0)
    private fun plan(m: Memory?, id: String? = "M1", name: String = "Studio", windows: List<WindowInfo> = list,
                     active: StreamSource = StreamSource.None, now: Long = t0 + 30_000) =
        ScreenResume.plan(m, id, name, windows, active, now)

    @Test fun keepsTheWindowAndFullScreen() {
        assertEquals(kept, ScreenResume.remember("M1", "Studio", StreamSource.Window(41), list, true, t0))
        assertEquals(Memory(null, "Studio", Source.Desktop, true, t0), ScreenResume.remember(null, "Studio", StreamSource.Desktop, emptyList(), true, t0))
        assertNull(ScreenResume.remember("M1", "Studio", StreamSource.None, list, true, t0))
        assertNull(ScreenResume.remember("M1", "Studio", StreamSource.Window(99), list, true, t0))
        assertNull(ScreenResume.remember(null, "", StreamSource.Desktop, list, true, t0))
    }

    @Test fun expiresAndLeavesOtherMacsMemory() {
        assertFalse(ScreenResume.expired(kept, t0 + ScreenResume.KEEP_FOR_MS))
        assertTrue(ScreenResume.expired(kept, t0 + ScreenResume.KEEP_FOR_MS + 1))
        assertTrue(ScreenResume.expired(kept, t0 - 1))
        val other = Memory("M2", "Mini", Source.Desktop, true, t0)
        assertEquals(kept, ScreenResume.kept(other, kept, "M1", "Studio"))
        assertEquals(other, ScreenResume.kept(other, null, "M1", "Studio"))
        assertNull(ScreenResume.kept(kept, null, "M1", "Studio"))
        assertNull(ScreenResume.forget(kept, "M1", "Studio"))
        assertEquals(other, ScreenResume.forget(other, "M1", "Studio"))
        assertNull(ScreenResume.forget(other, null, ""))
    }

    @Test fun backFromTheBackgroundTheSameWindowInFullScreen() {
        assertEquals(Plan(StreamSource.Window(41), StreamSource.Window(41)), plan(kept))
        assertEquals(Plan(StreamSource.Window(41), null), plan(kept.copy(fullScreen = false)))
        assertEquals(Plan(StreamSource.Window(41), StreamSource.Window(41)), plan(kept, now = t0 + ScreenResume.KEEP_FOR_MS))
    }

    @Test fun nothingForAnotherMacAnOldMemoryOrAClockSetBack() {
        assertEquals(Plan(null, null), plan(null))
        assertEquals(Plan(null, null), plan(kept, id = "M2"))
        assertEquals(Plan(StreamSource.Window(41), StreamSource.Window(41)), plan(kept, id = null))
        assertEquals(Plan(null, null), plan(kept, id = null, name = "Other"))
        assertEquals(Plan(null, null), plan(kept, now = t0 + ScreenResume.KEEP_FOR_MS + 1))
        assertEquals(Plan(null, null), plan(kept, now = t0 - 1))
        assertTrue(ScreenResume.sameMac(kept, "M1", "Renamed"))
        assertFalse(ScreenResume.sameMac(Memory(null, "", Source.Desktop, false, t0), null, ""))
    }

    @Test fun aWindowGoneFallsBack() {
        assertEquals(Plan(StreamSource.Window(77), StreamSource.Window(77)), plan(kept, windows = listOf(safari, w(77, claude.bundleID, "Claude"))))
        assertEquals(StreamSource.Window(81), plan(kept, windows = listOf(w(80, claude.bundleID, "Settings"), w(81, claude.bundleID, "Claude"))).pick)
        assertEquals(StreamSource.Window(90), plan(kept, windows = listOf(safari, w(90, claude.bundleID, "New chat"))).pick)
        assertEquals(Plan(null, null), plan(kept, windows = listOf(w(91, claude.bundleID, "A"), w(92, claude.bundleID, "B"))))
        assertEquals(Plan(null, null), plan(kept, windows = listOf(safari)))
        assertEquals(Plan(null, null), plan(kept, windows = listOf(w(41, "com.apple.Notes", "Claude"))))
        assertNull(ScreenResume.match(5, "", "x", listOf(w(6, "", "x"))))
    }

    @Test fun anotherDevicesStreamIsLeftAsItIs() {
        assertEquals(Plan(null, StreamSource.Window(41)), plan(kept, active = StreamSource.Window(41)))
        assertEquals(Plan(null, null), plan(kept, active = StreamSource.Desktop))
    }

    @Test fun survivesARelaunch() {
        assertEquals(kept, ScreenResume.decode(ScreenResume.encode(kept)))
        val desk = Memory(null, "Studio", Source.Desktop, false, t0)
        assertEquals(desk, ScreenResume.decode(ScreenResume.encode(desk)))
        assertNull(ScreenResume.decode("not json"))
        assertNull(ScreenResume.decode(null))
    }
}
