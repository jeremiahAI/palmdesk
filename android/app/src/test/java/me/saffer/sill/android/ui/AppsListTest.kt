package me.saffer.sill.android.ui

import me.saffer.sill.android.protocol.AppInfo
import me.saffer.sill.android.protocol.WindowInfo
import me.saffer.sill.android.ui.AppsList.Group
import me.saffer.sill.android.ui.AppsList.Kind
import me.saffer.sill.android.ui.AppsList.Row
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AppsListTest {
    private fun w(id: Long, title: String, app: String) = WindowInfo(id, title, app, "b.$app", 800, 600)
    private fun a(name: String) = AppInfo(name, "b.$name")

    private val windows = listOf(w(1, "Inbox", "Mail"), w(2, "notes.md", "Code"), w(3, "Downloads", "Finder"))
    private val apps = listOf(a("Safari"), a("Calendar"), a("Music"))

    @Test fun withNoSearchTheDesktopThenOpenNowThenAllAppsFromA() {
        assertEquals(
            listOf(
                Group(Kind.DESKTOP, listOf(Row.Desktop)),
                Group(Kind.OPEN, windows.map { Row.Window(it) }),
                Group(Kind.ALL, listOf(Row.App(a("Calendar")), Row.App(a("Music")), Row.App(a("Safari")))),
            ),
            AppsList.groups(windows, apps, ""),
        )
    }

    @Test fun onlyTheListedGroupsHaveHeadings() {
        assertNull(Kind.DESKTOP.heading)
        assertEquals("Open now", Kind.OPEN.heading)
        assertEquals("All apps", Kind.ALL.heading)
    }

    @Test fun theBestMatchIsNearestTheField() {
        val list = listOf(w(1, "Wireless Code review", "Chrome"), w(2, "Code", "Code"), w(3, "readme", "Codex"))
        assertEquals(listOf(Group(Kind.OPEN, listOf(Row.Window(list[1]), Row.Window(list[2]), Row.Window(list[0])))),
            AppsList.groups(list, emptyList(), "code"))
    }

    @Test fun aBetterGroupComesFirstWhileSearching() {
        // "Music" names an app exactly; the only window hit is at a word's start in a title.
        val window = w(1, "My music library", "Finder")
        assertEquals(listOf(Kind.ALL, Kind.OPEN), AppsList.groups(listOf(window), apps, "music").map { it.kind })
    }

    @Test fun tiesKeepTheDesktopOpenNowAllAppsOrder() {
        assertEquals(listOf(Kind.OPEN, Kind.ALL), AppsList.groups(listOf(w(1, "x", "Finder")), listOf(a("Find My")), "fin").map { it.kind })
    }

    @Test fun theDesktopIsAResultToo() {
        assertEquals(listOf(Group(Kind.DESKTOP, listOf(Row.Desktop))), AppsList.groups(windows, apps, "desk"))
    }

    @Test fun nothingMatchingLeavesNoGroups() {
        assertEquals(emptyList<Group>(), AppsList.groups(windows, apps, "  zzz "))
    }

    @Test fun scores() {
        assertEquals(0, AppsList.score("Code", "code"))
        assertEquals(1, AppsList.score("Codex", "code"))
        assertEquals(2, AppsList.score("Wireless Code review", "code"))
        assertEquals(3, AppsList.score("Xcode", "code"))
        assertNull(AppsList.score("Mail", "code"))
    }
}
