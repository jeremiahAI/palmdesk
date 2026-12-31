package me.saffer.sill.android.client

import me.saffer.sill.android.protocol.WindowInfo

/**
 * The windows this device streamed, the latest first, for the Apps panel's Open now (iOS: SillClientCore's
 * RecentWindows, the same rules). The host lists windows in the order it first saw them, never by use.
 */
object RecentWindows {
    /** How many windows are remembered for one computer. */
    const val LIMIT = 64

    fun used(recent: List<Long>, id: Long): List<Long> = (listOf(id) + recent.filter { it != id }).take(LIMIT)

    /** The latest used first; then the windows never streamed here, the newest opened first (the host lists the oldest first). */
    fun latestFirst(windows: List<WindowInfo>, recent: List<Long>): List<WindowInfo> {
        val at = recent.withIndex().associate { it.value to it.index }
        return windows.asReversed().sortedBy { at[it.id] ?: Int.MAX_VALUE }
    }

    fun encode(recent: List<Long>): String = recent.joinToString(",")
    fun decode(text: String?): List<Long> = text.orEmpty().split(',').mapNotNull { it.toLongOrNull() }.distinct().take(LIMIT)
}
