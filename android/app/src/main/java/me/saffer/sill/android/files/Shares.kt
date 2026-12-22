package me.saffer.sill.android.files

import android.content.Intent

/**
 * What Palmdesk takes from another app's share sheet (MainActivity's SEND filters, open to every app on the
 * device). Palmdesk opens what is shared with its own rights, so an address may only be another app's.
 * Pure: strings and flags, tested on the JVM.
 */
object Shares {
    /**
     * Whether a shared address is another app's to give: a content address whose provider is not one of
     * Palmdesk's. A file address, or Palmdesk's own provider, could name Palmdesk's private files. A user's
     * number before the authority (`0@…`) is left out, as the system leaves it out.
     */
    fun takes(scheme: String?, authority: String?, packageName: String): Boolean {
        if (!scheme.equals("content", ignoreCase = true)) return false
        val provider = authority?.substringAfterLast('@')?.lowercase().orEmpty()
        val own = packageName.lowercase()
        return provider.isNotEmpty() && provider != own && !provider.startsWith("$own.")
    }

    /**
     * Whether an activity's launch intent is a share made just now. A restored activity and one opened from
     * Recents carry the intent they first had, whose files were sent then. Android restores nothing when it killed
     * the process before the activity's state was saved, so the last share acted on is remembered too (`key`).
     */
    fun isNew(restored: Boolean, flags: Int, key: String, handled: String?): Boolean =
        !restored && flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0 && key != handled

    /** A launch share by its task and files: the same files shared afresh start a new task, with a new number. */
    fun key(taskId: Int, uris: List<String>): String = "$taskId ${uris.joinToString(" ")}"
}
