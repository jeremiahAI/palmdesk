package me.saffer.sill.android.files

import me.saffer.sill.android.crypto.SafeText

/** An outgoing transfer as the chip and the rows show it (FilesCopy+Device.swift's OutgoingFiles). */
data class OutgoingFiles(val serial: Int, val phase: Phase, val names: List<String>, val total: Long, val acked: Long, val since: Double) {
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

    companion object {
        /** A transfer shown before DeviceFiles has it (a share's own refusal). */
        const val LOCAL_SERIAL = 0
    }
}

/** An incoming transfer as the chip shows it (FilesCopy+Device.swift's IncomingFiles). */
data class IncomingFiles(
    val serial: Int, val phase: Phase, val names: List<String>, val total: Long, val written: Long, val since: Double, val asked: Boolean,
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

/** The device's words for files (FilesCopy+Device.swift), with Android's places. */
object DeviceFilesCopy {
    const val FOLDER_REASON = "folder"
    const val RESULT_LIFETIME = 6.0
    const val INCOMING_RESULT_LIFETIME = 12.0
    const val CANCEL = "Cancel"
    const val CANCEL_SPOKEN = "Cancel sending"
    const val ACCEPT = "Accept"
    const val DECLINE = "Decline"
    const val SHOW = "Show"
    const val CANCEL_RECEIVING_SPOKEN = "Cancel receiving"
    const val CANCEL_PICK_SPOKEN = "Stop asking for files"
    const val ASK_BEFORE_TITLE = "Ask Before Receiving Files"
    /** Where received files go, in the device's words (and the `done`'s `place`). */
    const val PLACE = "Downloads › Palmdesk"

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
            "Files and photos you send go to ${FilesCopy.DEFAULT_PLACE} on $mac, or to the folder chosen in Palmdesk’s Settings there. They go as they are: photos and videos as originals."
        FilePolicy.Offering.NOT_PAIRED -> "Files go only between paired devices. Pair this $device with $mac to send files."
        FilePolicy.Offering.OFF -> "$mac doesn’t take files now. Turn on Share files with devices in Palmdesk’s Settings on $mac."
        FilePolicy.Offering.OLDER -> "To send files, update Palmdesk on $mac."
    }

    fun receiveFootnote(askBefore: Boolean, mac: String): String {
        var out = "Files from $mac go to $PLACE, photos to Pictures › Palmdesk and videos to Movies › Palmdesk."
        out += if (askBefore) " Palmdesk asks before saving files $mac sends you; files you get with Get Files come at once."
        else " Files $mac sends you are saved without asking."
        return out
    }

    fun what(names: List<String>) = if (names.size == 1) "“${names[0]}”" else "${names.size} files"

    fun percent(fraction: Double): String {
        val f = if (fraction.isFinite()) fraction.coerceIn(0.0, 1.0) else 0.0
        return "${Math.floor(f * 100).toInt()}%"
    }

    // MARK: Sending

    fun title(s: OutgoingFiles, mac: String, device: String): String = when (val p = s.phase) {
        OutgoingFiles.Phase.Preparing -> "Getting ${what(s.names)} ready…"
        OutgoingFiles.Phase.Offering, OutgoingFiles.Phase.Sending, OutgoingFiles.Phase.Finishing -> "Sending ${what(s.names)} to $mac"
        is OutgoingFiles.Phase.Done -> saved(p.t, s.names.size, mac)
        is OutgoingFiles.Phase.Stopped -> stopped(p.reason, p.message, p.byPeer, p.name, mac, device)
    }

    fun detail(s: OutgoingFiles, mac: String): String? = when (s.phase) {
        OutgoingFiles.Phase.Preparing -> "Reading the files…"
        OutgoingFiles.Phase.Offering -> "Waiting for $mac…"
        OutgoingFiles.Phase.Sending, OutgoingFiles.Phase.Finishing -> percent(s.fraction)
        else -> null
    }

    fun saved(t: FileTransfer, count: Int, mac: String): String {
        val place = SafeText.label(t.place ?: "", 120).ifEmpty { FilesCopy.DEFAULT_PLACE }
        return if (count == 1) "Saved in $place on $mac." else "Saved $count files in $place on $mac."
    }

    fun stopped(reason: String, message: String?, byPeer: Boolean, name: String?, mac: String, device: String): String {
        if (reason == FOLDER_REASON) return "${name?.let { "“$it”" } ?: "That"} is a folder. Palmdesk sends files, not folders."
        if (reason == FileReason.CANCELLED.wire) return if (byPeer) "$mac stopped the transfer." else "Sending stopped."
        return FilesCopy.reasonLine(reason, mac, device, name, message)
    }

    fun warns(s: OutgoingFiles): Boolean {
        val p = s.phase as? OutgoingFiles.Phase.Stopped ?: return false
        return !(p.reason == FileReason.CANCELLED.wire && !p.byPeer)
    }

    fun announcement(s: OutgoingFiles, mac: String, device: String): String? = when (s.phase) {
        OutgoingFiles.Phase.Offering -> "Sending ${what(s.names)} to $mac."
        is OutgoingFiles.Phase.Done, is OutgoingFiles.Phase.Stopped -> title(s, mac, device)
        else -> null
    }

    fun sendShared(names: List<String>, mac: String) = "Send ${what(names)} to $mac?"
    fun sharedWaits(names: List<String>) = "Connect to a Mac to send ${what(names)}."

    // MARK: Receiving

    fun incomingTitle(i: IncomingFiles, mac: String, device: String): String = when (val p = i.phase) {
        IncomingFiles.Phase.Picking -> "Choose files on $mac"
        IncomingFiles.Phase.Asking -> "$mac wants to send you ${what(i.names)} (${FilesCopy.size(i.total)})."
        IncomingFiles.Phase.Receiving -> "Receiving ${what(i.names)} from $mac"
        is IncomingFiles.Phase.Done ->
            if (p.kept.size == 1) "“${p.kept[0]}” from $mac is in Downloads › Palmdesk." else "${p.kept.size} files from $mac are in Downloads › Palmdesk."
        is IncomingFiles.Phase.Stopped -> incomingStopped(p.reason, p.message, p.byPeer, p.name, i.names, mac, device)
    }

    fun incomingDetail(i: IncomingFiles): String? = if (i.phase == IncomingFiles.Phase.Receiving) percent(i.fraction) else null

    fun incomingStopped(reason: String, message: String?, byPeer: Boolean, name: String?, names: List<String>, mac: String, device: String): String {
        val file = name?.let { "“$it”" } ?: what(names)
        return when (FileReason.of(reason)) {
            FileReason.CANCELLED -> if (byPeer) "$mac stopped the transfer." else "Receiving stopped."
            FileReason.NO_ROOM -> if (!byPeer) "There isn’t enough room on this $device for $file." else FilesCopy.reasonLine(reason, mac, device, name, message)
            FileReason.CANT_SAVE -> if (!byPeer) "Palmdesk couldn’t save $file on this $device." else FilesCopy.reasonLine(reason, mac, device, name, message)
            FileReason.LOST -> "The connection to $mac ended before $file came."
            FileReason.STALLED -> "The transfer from $mac stopped moving."
            FileReason.DAMAGED -> "$file didn’t arrive whole."
            FileReason.BACKGROUND -> "Receiving stopped when Palmdesk left the screen."
            FileReason.LOCKED -> "$mac locked, so the transfer stopped."
            FileReason.OFF -> "$mac doesn’t share files now."
            else -> FilesCopy.reasonLine(reason, mac, device, name, message)
        }
    }

    /** A decline or no answer of this device's own shows nothing: the person knows. */
    fun incomingEndShown(i: IncomingFiles): Boolean {
        val p = i.phase as? IncomingFiles.Phase.Stopped ?: return true
        return p.byPeer || (p.reason != FileReason.DECLINED.wire && p.reason != FileReason.NO_ANSWER.wire)
    }

    fun incomingWarns(i: IncomingFiles): Boolean {
        val p = i.phase as? IncomingFiles.Phase.Stopped ?: return false
        return !(p.reason == FileReason.CANCELLED.wire && !p.byPeer)
    }

    fun incomingAnnouncement(i: IncomingFiles, mac: String, device: String): String? = when (i.phase) {
        IncomingFiles.Phase.Picking -> "Choose files on $mac."
        IncomingFiles.Phase.Asking -> "$mac wants to send you ${what(i.names)}."
        IncomingFiles.Phase.Receiving -> "Receiving ${what(i.names)} from $mac."
        else -> if (incomingEndShown(i)) incomingTitle(i, mac, device) else null
    }

    enum class Chip { NONE, OUTGOING, INCOMING }

    /** Which transfer the one chip shows: a question first, then what runs, then the latest end. */
    fun chip(out: OutgoingFiles?, incoming: IncomingFiles?): Chip {
        if (incoming != null && (incoming.phase == IncomingFiles.Phase.Asking || incoming.phase == IncomingFiles.Phase.Picking)) return Chip.INCOMING
        if (out != null && !out.isOver) return Chip.OUTGOING
        if (incoming != null && !incoming.isOver) return Chip.INCOMING
        val shownIn = incoming?.takeIf { incomingEndShown(it) }
        return when {
            out != null && shownIn != null -> if (shownIn.since > out.since) Chip.INCOMING else Chip.OUTGOING
            out != null -> Chip.OUTGOING
            shownIn != null -> Chip.INCOMING
            else -> Chip.NONE
        }
    }
}
