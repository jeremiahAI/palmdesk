package me.saffer.sill.android.ui

import me.saffer.sill.android.protocol.AppInfo
import me.saffer.sill.android.protocol.WindowInfo
import me.saffer.sill.android.ui.AppsList.Row
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AppsListTest {
    private fun w(id: Long, title: String, app: String) = WindowInfo(id, title, app, "b.$app", 800, 600)
    private fun a(name: String) = AppInfo(name, "b.$name")

    private val windows = listOf(w(1, "Inbox", "Mail"), w(2, "notes.md", "Code"), w(3, "Downloads", "Finder"))
    private val apps = listOf(a("Safari"), a("Calendar"), a("Music"))

    @Test fun withNoSearchTheDesktopAndFrontmostWindowSitNearestTheField() {
        assertEquals(
            listOf(Row.Desktop, Row.Window(windows[0]), Row.Window(windows[1]), Row.Window(windows[2]), Row.Header("Open now"),
                Row.App(a("Calendar")), Row.App(a("Music")), Row.App(a("Safari")), Row.Header("All apps")),
            AppsList.rows(windows, apps, ""),
        )
    }

    @Test fun eachHeaderComesAfterItsRowsSoItIsDrawnAboveThem() {
        val rows = AppsList.rows(windows, emptyList(), "")
        assertEquals(Row.Header("Open now"), rows.last())
        assertEquals(Row.Desktop, rows.first())
    }

    @Test fun theBestMatchIsNearestTheField() {
        val list = listOf(w(1, "Wireless Code review", "Chrome"), w(2, "Code", "Code"), w(3, "readme", "Codex"))
        assertEquals(listOf(Row.Window(list[1]), Row.Window(list[2]), Row.Window(list[0]), Row.Header("Open now")),
            AppsList.rows(list, emptyList(), "code"))
    }

    @Test fun aBetterSectionComesFirstWhileSearching() {
        // "Music" names an app exactly; the only window hit is inside a title.
        val rows = AppsList.rows(listOf(w(1, "My music library", "Finder")), apps, "music")
        assertEquals(listOf(Row.App(a("Music")), Row.Header("All apps"), Row.Window(w(1, "My music library", "Finder")), Row.Header("Open now")), rows)
    }

    @Test fun theDesktopIsAResultToo() {
        assertEquals(listOf(Row.Desktop), AppsList.rows(windows, apps, "desk"))
    }

    @Test fun nothingMatchingSaysSo() {
        assertEquals(listOf(Row.NoMatch("zzz")), AppsList.rows(windows, apps, "  zzz "))
    }

    @Test fun scores() {
        assertEquals(0, AppsList.score("Code", "code"))
        assertEquals(1, AppsList.score("Codex", "code"))
        assertEquals(2, AppsList.score("Wireless Code review", "code"))
        assertEquals(3, AppsList.score("Xcode", "code"))
        assertNull(AppsList.score("Mail", "code"))
    }
}
