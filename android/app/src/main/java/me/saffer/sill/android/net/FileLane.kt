package me.saffer.sill.android.net

/**
 * The session's one place for a transfer's message, written only when nothing else waits. Thread safe: the
 * engine fills it, the writer empties it.
 */
class FileLane {
    private var held: ByteArray? = null
    private var writing = false

    /** Takes `message`, or false while another waits or is being written. */
    @Synchronized fun put(message: ByteArray): Boolean {
        if (held != null || writing) return false
        held = message
        return true
    }

    /** Adds `message` behind the one that waits; false when none does, and the ordinary queue keeps the order. */
    @Synchronized fun follow(message: ByteArray): Boolean {
        val first = held ?: return false
        held = first + message
        return true
    }

    /** What to write now; `written` once it is. */
    @Synchronized fun take(): ByteArray? = held?.also { held = null; writing = true }

    @Synchronized fun written() { writing = false }
}
