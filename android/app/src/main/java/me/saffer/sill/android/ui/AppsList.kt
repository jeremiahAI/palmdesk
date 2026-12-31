package me.saffer.sill.android.ui

import me.saffer.sill.android.protocol.AppInfo
import me.saffer.sill.android.protocol.WindowInfo

/**
 * The Apps panel's groups, nearest the search field first: the field sits at the panel's foot, under the
 * thumb, and the list is drawn bottom-up (a LazyColumn with reverseLayout), so the first group is the one just
 * above the field and each group's first row is its nearest. Each group is drawn as a card of its own, the
 * Desktop's with no heading. With no search: the Desktop, then Open now by last use (RecentWindows, the latest
 * nearest), then All apps from A. While searching, the best match is nearest: within a
 * group by [score], and the groups by their best.
 */
object AppsList {
    sealed class Row {
        data object Desktop : Row()
        data class Window(val window: WindowInfo) : Row()
        data class App(val app: AppInfo) : Row()
    }

    enum class Kind(val heading: String?) { DESKTOP(null), OPEN("Open now"), ALL("All apps") }

    data class Group(val kind: Kind, val rows: List<Row>)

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

    /** [windows]: the latest used first. */
    fun groups(windows: List<WindowInfo>, apps: List<AppInfo>, query: String, desktop: Boolean = true): List<Group> {
        val q = query.trim()
        fun best(vararg texts: String) = texts.mapNotNull { score(it, q) }.minOrNull()
        val hitWindows = windows.mapNotNull { w -> best(w.title, w.appName)?.let { w to it } }.sortedBy { it.second }
        val hitApps = apps.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.name })
            .mapNotNull { a -> score(a.name, q)?.let { a to it } }.sortedBy { it.second }
        val scored = buildList {
            if (desktop) score("Desktop", q)?.let { add(it to Group(Kind.DESKTOP, listOf(Row.Desktop))) }
            if (hitWindows.isNotEmpty()) add(hitWindows.first().second to Group(Kind.OPEN, hitWindows.map { Row.Window(it.first) }))
            if (hitApps.isNotEmpty()) add(hitApps.first().second to Group(Kind.ALL, hitApps.map { Row.App(it.first) }))
        }
        // Ties keep the order above: the Desktop, then Open now, then All apps.
        return (if (q.isEmpty()) scored else scored.sortedBy { it.first }).map { it.second }
    }
}
