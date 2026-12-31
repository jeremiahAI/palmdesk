package me.saffer.sill.android.files

/** An outgoing transfer as the card shows it (FilesCopy+Device.swift's OutgoingFiles). */
data class OutgoingFiles(val serial: Int, val phase: Phase, val names: List<String>, val total: Long, val acked: Long, val since: Double,
    /** Files whole on the Mac, once it ended. */
    val arrived: Int = 0,
) {
    sealed class Phase {
        data object Preparing : Phase()
        data object Offering : Phase()
        data object Sending : Phase()
        data object Finishing : Phase()
        data class Done(val t: FileTransfer) : Phase()
        data class Stopped(val reason: String, val message: String?, val byPeer: Boolean, val name: String?) : Phase()
    }

    val isOver get() = phase is Phase.Done || phase is Phase.Stopped
    val fraction: Double get() = if (phase is Phase.Done) 1.0 else if (total == 0L) 0.0 else minOf(1.0, acked.toDouble() / total)
}

/** An incoming transfer as the card shows it (FilesCopy+Device.swift's IncomingFiles). */
data class IncomingFiles(
    val serial: Int, val phase: Phase, val names: List<String>, val total: Long, val written: Long, val since: Double, val asked: Boolean,
    /** Files kept on this device, once it ended. */
    val arrived: Int = 0,
) {
    sealed class Phase {
        data object Picking : Phase()
        data object Asking : Phase()
        data object Receiving : Phase()
        data class Done(val kept: List<String>) : Phase()
        data class Stopped(val reason: String, val message: String?, val byPeer: Boolean, val name: String?) : Phase()
    }

    val isOver get() = phase is Phase.Done || phase is Phase.Stopped
    val fraction: Double get() = if (phase is Phase.Done) 1.0 else if (total == 0L) 0.0 else minOf(1.0, written.toDouble() / total)
}

/** Settings' words for files (FilesCopy+Device.swift), with Android's places. The card's are FilesCard's. */
object DeviceFilesCopy {
    const val FOLDER_REASON = "folder"
    const val ASK_BEFORE_TITLE = "Ask Before Receiving Files"
    /** Where received files go, in the device's words (and the `done`'s `place`). */
    const val PLACE = "Downloads"

    fun sendFiles(mac: String) = "Send Files to $mac…"
    fun sendPhotos(mac: String) = "Send Photos to $mac…"
    fun getFiles(mac: String) = "Get Files from $mac…"

    data class Rows(val shown: Boolean, val enabled: Boolean)

    fun rows(o: FilePolicy.Offering) = when (o) {
        FilePolicy.Offering.HIDDEN -> Rows(false, false)
        FilePolicy.Offering.YES -> Rows(true, true)
        else -> Rows(true, false)
    }

    fun footnote(o: FilePolicy.Offering, mac: String, device: String): String? = when (o) {
        FilePolicy.Offering.HIDDEN -> null
        FilePolicy.Offering.YES, FilePolicy.Offering.BUSY ->
            "Files and photos you send go to ${FilesCopy.DEFAULT_PLACE} on $mac, or to the folder chosen in Palmstation’s Settings there. They go as they are: photos and videos as originals."
        FilePolicy.Offering.NOT_PAIRED -> "Files go only between paired devices. Pair this $device with $mac to send files."
        FilePolicy.Offering.OFF -> "$mac doesn’t take files now. Turn on Share files with devices in Palmstation’s Settings on $mac."
        FilePolicy.Offering.OLDER -> "To send files, update Palmstation on $mac."
    }

    fun receiveFootnote(askBefore: Boolean, mac: String): String {
        var out = "Files from $mac go to $PLACE, photos to Pictures and videos to Movies."
        out += if (askBefore) " Palmstation asks before saving files $mac sends you; files you get with Get Files come at once."
        else " Files $mac sends you are saved without asking."
        return out
    }

    fun percent(fraction: Double): String {
        val f = if (fraction.isFinite()) fraction.coerceIn(0.0, 1.0) else 0.0
        return "${Math.floor(f * 100).toInt()}%"
    }
}
