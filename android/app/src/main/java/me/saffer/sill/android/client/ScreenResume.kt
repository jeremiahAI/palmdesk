package me.saffer.sill.android.client

import me.saffer.sill.android.protocol.StreamSource
import me.saffer.sill.android.protocol.WindowInfo
import org.json.JSONObject

/**
 * What the screen showed when a session ended by itself, and how the next session to that Mac shows it
 * again (iOS: SillClientCore's ScreenResume, the same rules; `ScreenResumeTest`).
 *
 * A tablet in full screen on one Mac window goes to the background: after its 15 s grace the session is let
 * go, the Mac, with no device left, stops the stream, and the return's reconnect used to start on the
 * Desktop with the controls shown. Now the session's end keeps the window (its ID, its app and title for a
 * window listed under a new ID), or the Desktop, and full screen; the next session to the same Mac picks it
 * on its first list when nothing streams there, and full screen comes back once it streams. A window that is
 * gone falls back to the app's window with the same title, then the app's only window, then the Desktop. A
 * Disconnect the person chose forgets it, and so does [KEEP_FOR_MS] without a session.
 */
object ScreenResume {
    /** How long a memory lasts without a session. */
    const val KEEP_FOR_MS = 12L * 60 * 60 * 1000

    /** The SharedPreferences key it is kept under, so it outlives the app. */
    const val PREF_KEY = "screenResume"

    sealed class Source {
        data object Desktop : Source()
        data class Window(val id: Long, val bundleID: String, val title: String) : Source()
    }

    data class Memory(val macID: String?, val macName: String, val source: Source, val fullScreen: Boolean, val endedAt: Long)

    /** [pick] is asked for when nothing streams (null: the usual Desktop); full screen comes back for [fullScreenFor]. */
    data class Plan(val pick: StreamSource?, val fullScreenFor: StreamSource?)

    private val NOTHING = Plan(null, null)

    /** The same saved ID when both know one, else the same name, never an empty one. */
    fun sameMac(memory: Memory, macID: String?, macName: String): Boolean {
        val a = memory.macID
        if (!a.isNullOrEmpty() && !macID.isNullOrEmpty()) return a == macID
        return macName.isNotEmpty() && memory.macName == macName
    }

    /** A session ends with [active] streaming: what is kept. Nothing streaming, an unlisted window or no Mac to tell it by: nothing. */
    fun remember(macID: String?, macName: String, active: StreamSource, windows: List<WindowInfo>, fullScreen: Boolean, now: Long): Memory? {
        if (macName.isEmpty() && macID.isNullOrEmpty()) return null
        return when (active) {
            StreamSource.None -> null
            StreamSource.Desktop -> Memory(macID, macName, Source.Desktop, fullScreen, now)
            is StreamSource.Window -> windows.firstOrNull { it.id == active.id }?.let {
                Memory(macID, macName, Source.Window(active.id, it.bundleID, it.title), fullScreen, now)
            }
        }
    }

    /** Older than [KEEP_FOR_MS], or from the future (a clock set back): it plans nothing, and is dropped rather than keep a window's title. */
    fun expired(memory: Memory, now: Long): Boolean {
        val age = now - memory.endedAt
        return age < 0 || age > KEEP_FOR_MS
    }

    /** What is kept once a session with the Mac ends and [remember] gave [ended]: that, or with nothing of its own, no memory of this Mac; another Mac's stays. */
    fun kept(stored: Memory?, ended: Memory?, macID: String?, macName: String): Memory? {
        if (ended != null) return ended
        return stored?.takeUnless { sameMac(it, macID, macName) }
    }

    /** A Disconnect the person chose: this Mac's memory goes, another's stays; one from no Mac it can name forgets all of it. */
    fun forget(stored: Memory?, macID: String?, macName: String): Memory? {
        if (macName.isEmpty() && macID.isNullOrEmpty()) return null
        return stored?.takeUnless { sameMac(it, macID, macName) }
    }

    /** A session's first list: what to pick and when full screen comes back. [active] streaming is left as it is. */
    fun plan(memory: Memory?, macID: String?, macName: String, windows: List<WindowInfo>, active: StreamSource, now: Long): Plan {
        if (memory == null || !sameMac(memory, macID, macName)) return NOTHING
        if (expired(memory, now)) return NOTHING
        val found: StreamSource = when (val s = memory.source) {
            Source.Desktop -> StreamSource.Desktop
            is Source.Window -> match(s.id, s.bundleID, s.title, windows)?.let { StreamSource.Window(it) } ?: return NOTHING
        }
        if (active != StreamSource.None) return Plan(null, if (memory.fullScreen && active == found) found else null)
        return Plan(found, if (memory.fullScreen) found else null)
    }

    /** The same ID of the same app; else the app's window with the same title; else the app's only window. */
    fun match(id: Long, bundleID: String, title: String, windows: List<WindowInfo>): Long? {
        windows.firstOrNull { it.id == id && it.bundleID == bundleID }?.let { return it.id }
        val app = windows.filter { it.bundleID == bundleID && bundleID.isNotEmpty() }
        app.firstOrNull { it.title == title }?.let { return it.id }
        return if (app.size == 1) app[0].id else null
    }

    fun encode(m: Memory?): String? = m?.let {
        val o = JSONObject().put("macName", it.macName).put("fullScreen", it.fullScreen).put("endedAt", it.endedAt)
        it.macID?.let { id -> o.put("macID", id) }
        when (val s = it.source) {
            Source.Desktop -> o.put("desktop", true)
            is Source.Window -> o.put("window", s.id).put("bundleID", s.bundleID).put("title", s.title)
        }
        o.toString()
    }

    fun decode(text: String?): Memory? = try {
        text?.let {
            val o = JSONObject(it)
            val source = if (o.optBoolean("desktop")) Source.Desktop
                else Source.Window(o.getLong("window"), o.getString("bundleID"), o.getString("title"))
            Memory(if (o.has("macID")) o.getString("macID") else null, o.getString("macName"), source,
                o.getBoolean("fullScreen"), o.getLong("endedAt"))
        }
    } catch (_: Exception) { null }
}
