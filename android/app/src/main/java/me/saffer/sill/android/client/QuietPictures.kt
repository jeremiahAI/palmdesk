package me.saffer.sill.android.client

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * The pictures that can stand in while the next one comes. `shown` covers the screen; `kept` is the last
 * picture taken of each Mac's stream, and `tile` the one saved by an earlier session. Main thread.
 */
class QuietPictures<T : Any> {
    private val kept = HashMap<String, T>()
    var shown by mutableStateOf<T?>(null); private set
    var tile by mutableStateOf<T?>(null); private set
    /** This session's stream has shown: the tile is from before it. */
    private var streamed = false

    /** Goes up as the stream shows: a copy asked for before then is old by the time it comes. */
    var showing = 0; private set

    /** A new session begins, not a reconnect of the one before: its tile may stand in until it streams. */
    fun begins() { streamed = false; tile = null }

    /** The tile saved by an earlier session was read. */
    fun saved(picture: T?) { if (!streamed) tile = picture }

    fun has(mac: String) = kept[mac] != null

    /** A wait begins: what was kept covers the screen; with nothing kept, the screen's own last frame stays. */
    fun begin(mac: String?) { shown = kept[mac]; dropOldTile() }

    /**
     * The picture on the screen was copied, asked for when `showing` was `since`. `waiting`: it covers the
     * screen from now on.
     */
    fun took(mac: String, picture: T, waiting: Boolean, since: Int = showing) {
        if (since != showing) return
        kept[mac] = picture
        if (waiting) shown = picture
    }

    /**
     * The stream itself is what the person sees again: every copy is older than the screen from here on, so
     * none is left to cover it at the next stall (it was a window from minutes before). What covers it now stays
     * until `uncover`, to fade out.
     */
    fun live(mac: String?) {
        kept.remove(mac)
        streamed = true
        showing++
    }

    fun uncover() { shown = null; dropOldTile() }

    private fun dropOldTile() { if (streamed) tile = null }

    /** Nothing of this Mac's is kept or shown, a copy still on its way included: it was locked, or removed. */
    fun forget(mac: String?) {
        kept.remove(mac)
        shown = null
        showing++
    }

    fun standIn(picture: QuietLoading.Picture, thumbnail: T?): T? = when (picture) {
        QuietLoading.Picture.NONE -> null
        QuietLoading.Picture.THUMBNAIL -> thumbnail ?: shown
        QuietLoading.Picture.SHARP -> shown
        QuietLoading.Picture.TILE -> tile
        QuietLoading.Picture.STALE -> shown ?: tile
    }
}
