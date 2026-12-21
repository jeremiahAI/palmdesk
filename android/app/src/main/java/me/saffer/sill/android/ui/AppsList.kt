package me.saffer.sill.android.ui

import me.saffer.sill.android.protocol.AppInfo
import me.saffer.sill.android.protocol.WindowInfo

/**
 * The Apps panel's rows, nearest the search field first: the field sits at the panel's foot, under the
 * thumb, and the list is drawn bottom-up (a LazyColumn with reverseLayout), so row 0 is the one just above
 * the field. With no search, the Desktop, then Open now in the host's front-to-back order (the frontmost
 * window nearest), then All apps from A; each header comes after its rows, so it shows above them.
 * While searching, the best match is nearest: within a section by [score], and the sections by their best.
 */
object AppsList {
    sealed class Row {
        data object Desktop : Row()
        data class Header(val text: String) : Row()
        data class Window(val window: WindowInfo) : Row()
        data class App(val app: AppInfo) : Row()
        data class NoMatch(val query: String) : Row()
    }

    /** How well [text] answers [query], lower is better: 0 the whole name, 1 its start, 2 a word's start, 3 inside it; null no match. */
    fun score(text: String, query: String): Int? {
        val q = query.trim()
        if (q.isEmpty()) return 0
        val i = text.indexOf(q, ignoreCase = true)
        return when {
            i < 0 -> null
            text.length == q.length -> 0
            i == 0 -> 1
            (1..text.length - q.length).any { j -> !text[j - 1].isLetterOrDigit() && text.regionMatches(j, q, 0, q.length, ignoreCase = true) } -> 2
            else -> 3
        }
    }

    fun rows(windows: List<WindowInfo>, apps: List<AppInfo>, query: String, desktop: Boolean = true): List<Row> {
        val q = query.trim()
        fun best(vararg texts: String) = texts.mapNotNull { score(it, q) }.minOrNull()
        val hitWindows = windows.mapNotNull { w -> best(w.title, w.appName)?.let { w to it } }.sortedBy { it.second }
        val hitApps = apps.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.name }).mapNotNull { a -> score(a.name, q)?.let { a to it } }.sortedBy { it.second }
        val desktopScore = if (desktop) score("Desktop", q) else null

        // A section: its rows nearest-first, then its header (drawn above them), and its best score.
        val sections = buildList {
            desktopScore?.let { add(Triple(it, 0, listOf<Row>(Row.Desktop))) }
            if (hitWindows.isNotEmpty())
                add(Triple(hitWindows.first().second, 1, hitWindows.map { Row.Window(it.first) } + Row.Header("Open now")))
            if (hitApps.isNotEmpty())
                add(Triple(hitApps.first().second, 2, hitApps.map { Row.App(it.first) } + Row.Header("All apps")))
        }
        val ordered = if (q.isEmpty()) sections else sections.sortedWith(compareBy({ it.first }, { it.second }))
        val list = ordered.flatMap { it.third }
        return if (q.isNotEmpty() && list.isEmpty()) listOf(Row.NoMatch(q)) else list
    }
}
