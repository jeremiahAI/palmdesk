package me.saffer.sill.android.files

import me.saffer.sill.android.crypto.SafeText

/** What was chosen while the Mac could not take it, and which Mac it is for (nil: the first one connected). */
data class HeldFiles<T>(val items: List<T>, val names: List<String>, val macID: String?, val mac: String?)

/** A send that could not start, said for a few seconds. */
enum class FilesNotice { NOT_TAKING, BUSY }

/**
 * The one card for files on their way (FilesUi's FilesCardView): over the stream, its panels and the connect
 * screen alike. Everything it says and offers, decided here from the transfers' state.
 */
data class FilesCard(
    /** The same key: the same card, moving on. TalkBack hears a card once per key. */
    val key: String,
    val mark: Mark,
    val title: String,
    val detail: String,
    /** The ring's fill; nil turns while the card waits. */
    val fraction: Double? = null,
    val buttons: List<Act> = emptyList(),
    /** What × does; nil for a question, whose buttons answer it. */
    val close: Act? = Act.DISMISS,
    /** Seconds on screen before it leaves by itself; nil stays. */
    val lifetime: Double? = null,
) {
    enum class Mark { SENDING, RECEIVING, AWAY, LOCKED, CHOOSE, DONE, WARNING, STOPPED }

    enum class Act(val label: String, val spoken: String = label) {
        DECLINE("Decline"), ACCEPT("Accept"), SHOW("Show"), RETRY("Try Again"), DISMISS("Dismiss"),
        CANCEL_WAITING("Cancel", "Cancel sending"), CANCEL_SENDING("Cancel", "Cancel sending"), CANCEL_RECEIVING("Cancel", "Cancel receiving"),
    }

    companion object {
        private const val DONE_LIFE = 7.0
        private const val SHOW_LIFE = 12.0
        private const val WARNING_LIFE = 12.0

        /** A question first, then a refusal just now, then what moves, then what waits, then the latest end. */
        fun of(
            out: OutgoingFiles?, incoming: IncomingFiles?, held: HeldFiles<*>?, notice: FilesNotice?,
            mac: String, macLocked: Boolean, canShow: Boolean, device: String,
        ): FilesCard? {
            if (incoming != null && (incoming.phase == IncomingFiles.Phase.Asking || incoming.phase == IncomingFiles.Phase.Picking)) return of(incoming, mac, canShow, device)
            if (notice != null) return of(notice, mac)
            if (out != null && !out.isOver) return of(out, mac)
            if (incoming != null && !incoming.isOver) return of(incoming, mac, canShow, device)
            if (held != null) return of(held, macLocked)
            val inCard = incoming?.let { of(it, mac, canShow, device) }
            if (out == null || (inCard != null && incoming.since > out.since)) return inCard
            return of(out, mac)
        }

        private fun of(n: FilesNotice, mac: String) = when (n) {
            FilesNotice.NOT_TAKING -> FilesCard("notice-off", Mark.WARNING, "$mac isn’t taking files", "Turn on file sharing in Palmstation there", lifetime = WARNING_LIFE)
            FilesNotice.BUSY -> FilesCard("notice-busy", Mark.WARNING, "One transfer at a time", "Send these when this one is done", lifetime = 5.0)
        }

        private fun of(h: HeldFiles<*>, macLocked: Boolean): FilesCard {
            val they = if (h.names.size == 1) "It’ll" else "They’ll"
            val mac = h.mac
            return FilesCard(
                "held-$macLocked", if (macLocked) Mark.LOCKED else Mark.AWAY, "${FilesWords.counted(h.names)} ready to send",
                when {
                    mac == null -> "$they go once you connect to a computer"
                    macLocked -> "$they go once $mac is unlocked"
                    else -> "$they go once $mac is back"
                },
                close = Act.CANCEL_WAITING,
            )
        }

        private fun of(s: OutgoingFiles, mac: String): FilesCard {
            val files = FilesWords.counted(s.names)
            val key = "out-${s.serial}-${s.phase::class.simpleName}"
            return when (val p = s.phase) {
                OutgoingFiles.Phase.Preparing -> FilesCard(key, Mark.SENDING, "Getting $files ready", "To $mac", close = null)
                OutgoingFiles.Phase.Offering, OutgoingFiles.Phase.Sending, OutgoingFiles.Phase.Finishing -> FilesCard(
                    "out-${s.serial}", Mark.SENDING, "Sending $files to $mac", FilesWords.progress(s.fraction, s.acked, s.total),
                    fraction = s.fraction, close = Act.CANCEL_SENDING)
                is OutgoingFiles.Phase.Done -> FilesCard(key, Mark.DONE, "$files sent",
                    "In ${SafeText.label(p.t.place ?: "", 120).ifEmpty { FilesCopy.DEFAULT_PLACE }} on $mac", lifetime = DONE_LIFE)
                is OutgoingFiles.Phase.Stopped -> stopped(s, p, key, files, mac)
            }
        }

        private fun stopped(s: OutgoingFiles, p: OutgoingFiles.Phase.Stopped, key: String, files: String, mac: String): FilesCard {
            val left = s.names.size - s.arrived
            val one = s.names.size == 1
            val noun = FilesWords.noun(s.names)
            val missing = when {
                one -> "The $noun didn’t reach $mac"
                s.arrived == 0 -> "None of the $files reached $mac"
                else -> "$left of $files didn’t reach $mac"
            }
            // One the person can start again as it is stays until they answer.
            fun again(title: String, detail: String = missing) =
                FilesCard(key, Mark.WARNING, title, detail, buttons = listOf(Act.DISMISS, Act.RETRY), close = null)
            fun warn(title: String, detail: String) = FilesCard(key, Mark.WARNING, title, detail, lifetime = WARNING_LIFE)
            val file = p.name?.let { "“$it”" } ?: "the $noun"
            if (p.reason == DeviceFilesCopy.FOLDER_REASON) return warn("${p.name?.let { "“$it”" } ?: "That"} is a folder", "Choose the files inside it")
            return when (FileReason.of(p.reason)) {
                FileReason.CANCELLED -> FilesCard(key, Mark.STOPPED, if (p.byPeer) "Cancelled on $mac" else "Sending cancelled",
                    if (s.arrived == 0) "Nothing was sent" else "${s.arrived} of $files had already arrived", lifetime = DONE_LIFE)
                FileReason.DECLINED -> FilesCard(key, Mark.STOPPED, "$mac declined", "Nothing was sent", lifetime = DONE_LIFE)
                FileReason.LOST -> again("The connection dropped")
                FileReason.LOCKED -> again("$mac is locked")
                FileReason.BACKGROUND -> again("Sending stopped")
                FileReason.NO_ANSWER -> again("No answer from $mac")
                FileReason.BUSY -> again("$mac is busy with another transfer")
                FileReason.CANT_SAVE -> again("$mac couldn’t save the $noun", "Check the folder for received files there")
                FileReason.NO_ROOM -> warn("$mac is out of space", "$files ${if (one) "needs" else "need"} ${FilesCopy.size(s.total)}")
                FileReason.OFF -> of(FilesNotice.NOT_TAKING, mac).copy(key = key)
                FileReason.NOT_PAIRED -> warn("$mac isn’t paired", "Pair with it to share files")
                FileReason.TOO_MANY -> warn("Too many files", "Send up to ${FilePolicy.MAX_FILES} at a time")
                FileReason.TOO_BIG -> warn("That’s too much at once", "Send up to ${FilesCopy.size(FilePolicy.MAX_BYTES)} at a time")
                FileReason.CANT_READ -> warn("Couldn’t read $file", missing)
                FileReason.STALLED, FileReason.DAMAGED, FileReason.RATE, FileReason.NOTHING_CHOSEN -> again("The transfer stopped")
                // A newer Mac's own words.
                null -> again("The transfer stopped", p.message?.let { SafeText.label(it, 120) }?.ifEmpty { null } ?: missing)
            }
        }

        private fun of(i: IncomingFiles, mac: String, canShow: Boolean, device: String): FilesCard? {
            val files = FilesWords.counted(i.names)
            val one = i.names.size == 1
            val key = "in-${i.serial}-${i.phase::class.simpleName}"
            return when (val p = i.phase) {
                IncomingFiles.Phase.Picking -> FilesCard(key, Mark.CHOOSE, "Choose files on $mac", "The window is open there", close = Act.CANCEL_RECEIVING)
                IncomingFiles.Phase.Asking -> FilesCard(key, Mark.RECEIVING, "$mac wants to send ${if (one) i.names[0] else files}",
                    FilesCopy.size(i.total), fraction = 0.0, buttons = listOf(Act.DECLINE, Act.ACCEPT), close = null)
                IncomingFiles.Phase.Receiving -> FilesCard(key, Mark.RECEIVING, "$files from $mac", FilesWords.progress(i.fraction, i.written, i.total),
                    fraction = i.fraction, close = Act.CANCEL_RECEIVING)
                is IncomingFiles.Phase.Done -> FilesCard(key, Mark.DONE, if (one) i.names[0] else "$files from $mac",
                    "Saved ${FilesWords.savedIn(i.names, device)}", buttons = if (canShow) listOf(Act.SHOW) else emptyList(), lifetime = SHOW_LIFE)
                is IncomingFiles.Phase.Stopped -> incomingStopped(i, p, key, files, mac, canShow, device)
            }
        }

        private fun incomingStopped(i: IncomingFiles, p: IncomingFiles.Phase.Stopped, key: String, files: String, mac: String, canShow: Boolean, device: String): FilesCard? {
            val one = i.names.size == 1
            val noun = FilesWords.noun(i.names)
            val arrived = when {
                i.names.isEmpty() -> "Nothing was sent"
                one -> "The $noun didn’t arrive"
                i.arrived == 0 -> "None of the $files arrived"
                else -> "${i.arrived} of $files arrived"
            }
            val show = if (canShow && i.arrived > 0) listOf(Act.SHOW) else emptyList()
            fun warn(title: String, detail: String = arrived) = FilesCard(key, Mark.WARNING, title, detail, buttons = show, lifetime = WARNING_LIFE)
            return when (FileReason.of(p.reason)) {
                // This device's own answer: the person knows. The Mac's: it is said.
                FileReason.DECLINED -> if (p.byPeer) FilesCard(key, Mark.STOPPED, "$mac declined", arrived, lifetime = DONE_LIFE) else null
                FileReason.NO_ANSWER -> if (p.byPeer) warn("No answer from $mac") else null
                FileReason.NOTHING_CHOSEN -> FilesCard(key, Mark.STOPPED, "No files chosen", "The window was closed on $mac", lifetime = DONE_LIFE)
                FileReason.CANCELLED -> when {
                    p.byPeer -> FilesCard(key, Mark.STOPPED, "Cancelled on $mac", arrived, buttons = show, lifetime = DONE_LIFE)
                    i.names.isEmpty() -> null
                    else -> FilesCard(key, Mark.STOPPED, "Cancelled", arrived, buttons = show, lifetime = DONE_LIFE)
                }
                FileReason.NO_ROOM -> if (p.byPeer) warn("The transfer stopped")
                    else warn("Not enough space on this $device", "The ${if (one) noun else files} ${if (one) "needs" else "need"} ${FilesCopy.size(i.total)}")
                FileReason.CANT_SAVE -> warn("Couldn’t save the $noun")
                FileReason.LOST -> warn("The connection dropped")
                FileReason.LOCKED -> warn("$mac is locked")
                FileReason.OFF -> warn("$mac isn’t sharing files", "Turn on file sharing in Palmstation there")
                FileReason.NOT_PAIRED -> warn("$mac isn’t paired", "Pair with it to share files")
                FileReason.BUSY -> warn("$mac is busy with another transfer")
                FileReason.CANT_READ -> warn("$mac couldn’t read the $noun")
                FileReason.TOO_MANY -> warn("Too many files", "Get up to ${FilePolicy.MAX_FILES} at a time")
                FileReason.TOO_BIG -> warn("That’s too much at once", "Get up to ${FilesCopy.size(FilePolicy.MAX_BYTES)} at a time")
                FileReason.STALLED, FileReason.DAMAGED, FileReason.RATE, FileReason.BACKGROUND -> warn("The transfer stopped")
                null -> warn("The transfer stopped", p.message?.let { SafeText.label(it, 120) }?.ifEmpty { null } ?: arrived)
            }
        }
    }
}

/** How files are counted: "8 photos", "1 video", "3 files". */
object FilesWords {
    private val photos = setOf("jpg", "jpeg", "png", "heic", "heif", "gif", "webp", "avif", "bmp", "tif", "tiff", "dng", "raw")
    private val videos = setOf("mp4", "mov", "m4v", "mkv", "webm", "3gp", "avi")

    private fun all(names: List<String>, kinds: Set<String>) = names.isNotEmpty() && names.all { it.substringAfterLast('.', "").lowercase() in kinds }
    fun arePhotos(names: List<String>) = all(names, photos)
    fun areVideos(names: List<String>) = all(names, videos)

    fun noun(names: List<String>): String {
        val one = when { arePhotos(names) -> "photo"; areVideos(names) -> "video"; else -> "file" }
        return if (names.size == 1) one else one + "s"
    }

    fun counted(names: List<String>) = "${names.size} ${noun(names)}"

    fun progress(fraction: Double, moved: Long, total: Long) = "${DeviceFilesCopy.percent(fraction)} · ${FilesCopy.size(moved)} of ${FilesCopy.size(total)}"

    /** Where received files went: photos and videos have their own places on Android (MediaInbox). */
    fun savedIn(names: List<String>, device: String): String {
        val places = names.map { listOf(it) }.map { if (arePhotos(it)) "Pictures" else if (areVideos(it)) "Movies" else DeviceFilesCopy.PLACE }.toSet()
        return places.singleOrNull()?.let { "in $it" } ?: "on this $device"
    }
}
