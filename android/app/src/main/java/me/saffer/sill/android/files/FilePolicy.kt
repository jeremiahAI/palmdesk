package me.saffer.sill.android.files

import me.saffer.sill.android.crypto.SafeText
import java.text.BreakIterator
import java.text.Normalizer

// The rules of files and photos between a device and the Mac (Sources/StreamProtocol/FilePolicy.swift,
// docs/files-plan.md §6): who may offer and when, how each end answers, what a name from the other end
// becomes, how much of a file may be on its way at once, each transfer's ledger at its sender and its
// receiver, and the words both ends show. Pure: tested on the JVM. Times are seconds on a monotonic clock.

object FilePolicy {
    /** `WindowList.files` from a host that takes files from a paired device. */
    const val TAKES = 1
    /** `WindowList.files` from a host that also gives files to one (Get Files). */
    const val GIVES = 2
    /** `Hello.files` from a device that takes files from the Mac. */
    const val DEVICE_TAKES = 1
    const val MAX_FILES = 500
    /** 100 GB, as Finder counts them. */
    const val MAX_BYTES = 100_000_000_000L
    const val ANSWER_WAIT = 60.0
    const val STALL_LIMIT = 30.0
    const val PANEL_LIMIT = 180.0
    const val PICK_SLACK = 30.0

    /** An offer as a receiver judges it: its files in order, their total (saturating), where it let go. */
    data class Offer(val transfer: Long, val files: List<FileTransfer.File>, val total: Long, val drop: FileTransfer.Point?, val asked: Boolean)

    /** A kind 49 `offer` as this build takes it: nil with no transfer, no files, or one id twice. */
    fun offer(t: FileTransfer): Offer? {
        if (t.knownOp != FileOp.OFFER) return null
        val transfer = t.transfer ?: return null
        val files = t.files?.takeIf { it.isNotEmpty() } ?: return null
        if (files.map { it.id }.toSet().size != files.size) return null
        var total = 0L
        for (f in files) total = if (total > Long.MAX_VALUE - f.size) Long.MAX_VALUE else total + f.size
        val drop = t.drop?.takeIf { it.x.isFinite() && it.y.isFinite() }
        return Offer(transfer, files, total, drop, t.asked == true)
    }

    /** What the device's Files rows say (docs/files-plan.md §9). */
    enum class Offering { HIDDEN, OLDER, OFF, NOT_PAIRED, BUSY, YES }

    fun deviceOffers(connected: Boolean, hostFiles: Int?, hostVersion: String?, locked: Boolean, sessionPaired: Boolean?, sending: Boolean): Offering {
        if (!connected || locked) return Offering.HIDDEN
        val files = hostFiles ?: return if (hostVersion == null) Offering.HIDDEN else Offering.OLDER
        if (files < TAKES) return Offering.OFF
        if (sessionPaired != true) return Offering.NOT_PAIRED
        return if (sending) Offering.BUSY else Offering.YES
    }

    /** Get Files from ‹Mac›…: hidden unless the Mac gives files (`files` 2). */
    fun deviceGets(connected: Boolean, hostFiles: Int?, locked: Boolean, sessionPaired: Boolean?, receiving: Boolean): Offering {
        if (!connected || locked || hostFiles == null || hostFiles < GIVES) return Offering.HIDDEN
        if (sessionPaired != true) return Offering.NOT_PAIRED
        return if (receiving) Offering.BUSY else Offering.YES
    }

    /** Whether the Mac's offer answers this device's own pick, so it is taken without asking. */
    fun askedFor(offer: Offer, pick: Long?, pickedAt: Double?, now: Double): Boolean {
        if (!offer.asked || pick == null || offer.transfer != pick || pickedAt == null) return false
        return now - pickedAt <= PANEL_LIMIT + PICK_SLACK
    }

    sealed class DeviceAnswer {
        data object Accept : DeviceAnswer()
        data object Ask : DeviceAnswer()
        data class Refuse(val why: FileReason) : DeviceAnswer()
    }

    fun deviceAnswers(offer: Offer, receiving: Boolean, askBefore: Boolean, askedFor: Boolean): DeviceAnswer = when {
        receiving -> DeviceAnswer.Refuse(FileReason.BUSY)
        offer.files.size > MAX_FILES -> DeviceAnswer.Refuse(FileReason.TOO_MANY)
        offer.total > MAX_BYTES -> DeviceAnswer.Refuse(FileReason.TOO_BIG)
        askedFor -> DeviceAnswer.Accept
        askBefore -> DeviceAnswer.Ask
        else -> DeviceAnswer.Accept
    }
}

/** A file's name from the other end (§6.2): one path component, never hidden, never empty, at most MAX_BYTES. */
object FileNames {
    const val MAX_BYTES = 200
    const val MAX_EXTENSION_BYTES = 16
    const val FALLBACK = "File"
    const val UNIQUE_TRIES = 9_999

    private fun utf8(s: String) = s.toByteArray(Charsets.UTF_8).size

    /** Unicode's White_Space, as Swift's `isWhitespace`. */
    private fun isWhite(cp: Int) = cp in 0x09..0x0D || cp == 0x20 || cp == 0x85 || cp == 0xA0 || cp == 0x1680 ||
        cp in 0x2000..0x200A || cp == 0x2028 || cp == 0x2029 || cp == 0x202F || cp == 0x205F || cp == 0x3000

    fun clean(name: String): String {
        val sb = StringBuilder()
        var i = 0
        while (i < name.length) {
            val cp = name.codePointAt(i)
            i += Character.charCount(cp)
            if (cp == 0 || cp == '/'.code || cp == ':'.code) { sb.append('-'); continue }
            when (Character.getType(cp).toByte()) {
                Character.CONTROL, Character.FORMAT, Character.LINE_SEPARATOR, Character.PARAGRAPH_SEPARATOR -> continue
                // A lone surrogate is no scalar: Swift's String never holds one; dropped.
                Character.SURROGATE -> continue
                else -> sb.appendCodePoint(cp)
            }
        }
        var out = trimmed(Normalizer.normalize(sb, Normalizer.Form.NFC))
        if (out.startsWith(".")) out = FALLBACK + out
        if (out.isEmpty()) out = FALLBACK
        out = cut(out)
        return out.ifEmpty { FALLBACK }
    }

    internal fun trimmed(s: String): String {
        val cps = s.codePoints().toArray().toMutableList()
        while (cps.isNotEmpty() && isWhite(cps.first())) cps.removeAt(0)
        while (cps.isNotEmpty() && (isWhite(cps.last()) || cps.last() == '.'.code)) cps.removeAt(cps.size - 1)
        return String(cps.toIntArray(), 0, cps.size)
    }

    /** What follows the last dot, when that dot is not the first scalar and the extension is 1–16 bytes. */
    internal fun split(name: String): Pair<String, String?> {
        val dot = name.lastIndexOf('.')
        if (dot <= 0 || dot >= name.length - 1) return name to null
        val ext = name.substring(dot + 1)
        if (utf8(ext) > MAX_EXTENSION_BYTES) return name to null
        return name.substring(0, dot) to ext
    }

    internal fun cut(name: String): String {
        if (utf8(name) <= MAX_BYTES) return name
        val (base, ext) = split(name)
        val budget = ext?.let { MAX_BYTES - utf8(it) - 1 } ?: MAX_BYTES
        val kept = StringBuilder()
        var used = 0
        val it = BreakIterator.getCharacterInstance().apply { setText(base) }
        var start = it.first()
        var end = it.next()
        while (end != BreakIterator.DONE) {
            val c = base.substring(start, end)
            val n = utf8(c)
            if (used + n > budget) break
            kept.append(c); used += n
            start = end; end = it.next()
        }
        if (kept.isEmpty() && ext != null) kept.append(FALLBACK)
        return trimmed(if (ext != null) "$kept.$ext" else kept.toString())
    }

    /** `name`, or "name 2.ext", "name 3.ext"… whichever `taken` says is free; nil after UNIQUE_TRIES. */
    fun unique(name: String, taken: (String) -> Boolean): String? {
        if (!taken(name)) return name
        val (base, ext) = split(name)
        for (n in 2..UNIQUE_TRIES + 1) {
            val candidate = if (ext != null) "$base $n.$ext" else "$name $n"
            if (!taken(candidate)) return candidate
        }
        return null
    }
}

/** How much of a file may be on its way at once (§6.3). */
object FileFlow {
    const val CHUNK_BYTES = 64 * 1024
    const val HOME_IDLE = 512 * 1024
    const val SHARED = 128 * 1024
    const val TIGHT = 64 * 1024
    const val ACTIVE_FOR = 1.0

    fun window(away: Boolean, active: Boolean, linkBehind: Boolean): Int = when {
        linkBehind || (away && active) -> TIGHT
        away || active -> SHARED
        else -> HOME_IDLE
    }

    fun active(lastInput: Double?, now: Double): Boolean = lastInput != null && now - lastInput < ACTIVE_FOR

    fun maySend(inFlight: Long, count: Int, window: Int): Boolean = inFlight == 0L || inFlight + maxOf(0, count) <= maxOf(0, window)
}

/**
 * One transfer as its receiver keeps it (FilePolicy.swift's FileReceiver): driven by events, it returns what
 * its owner does, in order. The owner performs `Write` and `Finish`, and when either fails skips the actions
 * after it and calls `stop`.
 */
class FileReceiver(offer: FilePolicy.Offer, val place: String, now: Double) {
    sealed class Phase {
        data object Asking : Phase()
        data object Receiving : Phase()
        data object Done : Phase()
        data class Cancelled(val reason: String) : Phase()
    }

    class Entry(val id: Long, val name: String, val size: Long) {
        var written = 0L; internal set
        var kept: String? = null; internal set
    }

    sealed class Action {
        data class Send(val t: FileTransfer) : Action()
        data class Open(val file: Long) : Action()
        data class Write(val file: Long, val offset: Long, val count: Int) : Action()
        data class Finish(val file: Long, val sha256: String) : Action()
        data object DeletePartials : Action()
        data class Completed(val names: List<String>) : Action()
        data class Stopped(val reason: String, val byPeer: Boolean) : Action()
    }

    sealed class Finished {
        data class Kept(val name: String) : Finished()
        data object Damaged : Finished()
        data class Failed(val reason: FileReason) : Finished()
    }

    val transfer = offer.transfer
    val files = offer.files.map { Entry(it.id, FileNames.clean(it.name), it.size) }
    var phase: Phase = Phase.Asking; private set
    var current = 0; private set
    var lastProgress = now; private set

    val isOver get() = phase == Phase.Done || phase is Phase.Cancelled
    val takesParts get() = phase == Phase.Receiving
    val keptNames get() = files.mapNotNull { it.kept }
    val bytesWritten get() = files.sumOf { it.written }
    val totalBytes get() = files.fold(0L) { a, f -> if (a > Long.MAX_VALUE - f.size) Long.MAX_VALUE else a + f.size }

    fun accept(now: Double): List<Action> {
        if (phase != Phase.Asking) return emptyList()
        phase = Phase.Receiving
        lastProgress = now
        return listOf(Action.Send(FileTransfer.accepted(transfer)), Action.Open(files[0].id))
    }

    fun decline(reason: FileReason): List<Action> {
        if (phase != Phase.Asking) return emptyList()
        phase = Phase.Cancelled(reason.wire)
        return listOf(Action.Send(FileTransfer.refused(transfer, reason)), Action.Stopped(reason.wire, byPeer = false))
    }

    fun part(id: Long, total: Long, offset: Long, count: Int, now: Double): List<Action> {
        if (phase != Phase.Receiving) return emptyList()
        val f = files[current]
        if (id != f.id || total != f.size || offset != f.written || count <= 0 || count > FileChunk.MAX_BYTES ||
            count.toLong() > f.size - f.written) return stop(FileReason.DAMAGED, tellPeer = true)
        f.written += count
        lastProgress = now
        return listOf(Action.Write(id, offset, count), Action.Send(FileTransfer.ack(transfer, id, offset + count)))
    }

    fun end(file: Long?, sha256: String?, now: Double): List<Action> {
        if (phase != Phase.Receiving) return emptyList()
        val f = files[current]
        if (file != f.id || f.written != f.size || sha256 == null || Base64URL.decode(sha256)?.size != 32)
            return stop(FileReason.DAMAGED, tellPeer = true)
        lastProgress = now
        return listOf(Action.Finish(f.id, sha256))
    }

    fun finished(file: Long, result: Finished, now: Double): List<Action> {
        if (phase != Phase.Receiving || files[current].id != file) return emptyList()
        return when (result) {
            Finished.Damaged -> stop(FileReason.DAMAGED, tellPeer = true)
            is Finished.Failed -> stop(result.reason, tellPeer = true)
            is Finished.Kept -> {
                files[current].kept = result.name
                current++
                lastProgress = now
                if (current < files.size) return listOf(Action.Open(files[current].id))
                phase = Phase.Done
                val names = keptNames
                listOf(Action.Send(FileTransfer.done(transfer, names, place)), Action.Completed(names))
            }
        }
    }

    fun peerCancelled(reason: String?): List<Action> {
        if (isOver) return emptyList()
        val why = reason ?: FileReason.LOST.wire
        phase = Phase.Cancelled(why)
        return listOf(Action.DeletePartials, Action.Stopped(why, byPeer = true))
    }

    fun stop(reason: FileReason, tellPeer: Boolean): List<Action> {
        if (isOver) return emptyList()
        phase = Phase.Cancelled(reason.wire)
        val out = mutableListOf<Action>(Action.DeletePartials)
        if (tellPeer) out += Action.Send(FileTransfer.cancel(transfer, reason))
        out += Action.Stopped(reason.wire, byPeer = false)
        return out
    }

    fun tick(now: Double): List<Action> = when {
        phase == Phase.Asking && now - lastProgress >= FilePolicy.ANSWER_WAIT -> stop(FileReason.NO_ANSWER, tellPeer = true)
        phase == Phase.Receiving && now - lastProgress >= FilePolicy.STALL_LIMIT -> stop(FileReason.STALLED, tellPeer = true)
        else -> emptyList()
    }
}

/**
 * One transfer as its sender keeps it (FilePolicy.swift's FileSender): its owner sends the offer, then asks
 * `next` for a part or an end whenever the window may have room, and passes on the receiver's messages and the clock.
 */
class FileSender(val transfer: Long, val files: List<Entry>, now: Double) {
    data class Entry(val id: Long, val size: Long)

    sealed class Phase {
        data object Offering : Phase()
        data object Sending : Phase()
        /** Every part and end sent: waiting for the receiver's `done`. */
        data object Finishing : Phase()
        data object Done : Phase()
        data class Cancelled(val reason: String) : Phase()
    }

    sealed class Action {
        data class Send(val t: FileTransfer) : Action()
        data class SendPart(val file: Long, val offset: Long, val count: Int) : Action()
        data class SendEnd(val file: Long) : Action()
        data class Completed(val t: FileTransfer) : Action()
        data class Stopped(val reason: String, val byPeer: Boolean) : Action()
    }

    var phase: Phase = Phase.Offering; private set
    var current = 0; private set
    var sentInFile = 0L; private set
    var sentTotal = 0L; private set
    var ackedTotal = 0L; private set
    val offeredAt = now
    var lastProgress = now; private set
    private val starts: List<Long> = files.runningFold(0L) { a, f -> a + f.size }.dropLast(1)

    val isOver get() = phase == Phase.Done || phase is Phase.Cancelled
    val totalBytes get() = files.sumOf { it.size }
    /** Files surely whole at the receiver, which writes them in order: those before the last one with bytes written. */
    val arrivedCount get() = if (phase == Phase.Done) files.size else maxOf(0, starts.indexOfLast { ackedTotal > it })
    val inFlight get() = sentTotal - ackedTotal

    fun answered(t: FileTransfer, now: Double): List<Action> {
        if (phase != Phase.Offering) return emptyList()
        if (t.accept == true) {
            phase = if (files.isEmpty()) Phase.Finishing else Phase.Sending
            lastProgress = now
            return emptyList()
        }
        val why = t.reason ?: FileReason.DECLINED.wire
        phase = Phase.Cancelled(why)
        return listOf(Action.Stopped(why, byPeer = true))
    }

    fun next(window: Int, chunk: Int = FileFlow.CHUNK_BYTES): Action? {
        if (phase != Phase.Sending || current >= files.size) return null
        val f = files[current]
        if (sentInFile < f.size) {
            val count = minOf(maxOf(1, chunk).toLong(), f.size - sentInFile).toInt()
            if (!FileFlow.maySend(inFlight, count, window)) return null
            val part = Action.SendPart(f.id, sentInFile, count)
            sentInFile += count
            sentTotal += count
            return part
        }
        current++
        sentInFile = 0
        if (current == files.size) phase = Phase.Finishing
        return Action.SendEnd(f.id)
    }

    fun acked(file: Long?, offset: Long?, now: Double): List<Action> {
        if (phase != Phase.Sending && phase != Phase.Finishing) return emptyList()
        val k = files.indexOfFirst { it.id == file }
        if (file == null || offset == null || k < 0 || offset > files[k].size) return stop(FileReason.DAMAGED, tellPeer = true)
        val at = starts[k] + offset
        if (at < ackedTotal || at > sentTotal) return stop(FileReason.DAMAGED, tellPeer = true)
        ackedTotal = at
        lastProgress = now
        return emptyList()
    }

    fun done(t: FileTransfer): List<Action> {
        if (isOver) return emptyList()
        if (phase != Phase.Finishing || ackedTotal != sentTotal || sentTotal != totalBytes || t.kept?.size != files.size)
            return stop(FileReason.DAMAGED, tellPeer = true)
        phase = Phase.Done
        return listOf(Action.Completed(t))
    }

    fun peerCancelled(reason: String?): List<Action> {
        if (isOver) return emptyList()
        val why = reason ?: FileReason.LOST.wire
        phase = Phase.Cancelled(why)
        return listOf(Action.Stopped(why, byPeer = true))
    }

    fun stop(reason: FileReason, tellPeer: Boolean): List<Action> {
        if (isOver) return emptyList()
        phase = Phase.Cancelled(reason.wire)
        val out = mutableListOf<Action>()
        if (tellPeer) out += Action.Send(FileTransfer.cancel(transfer, reason))
        out += Action.Stopped(reason.wire, byPeer = false)
        return out
    }

    fun tick(now: Double): List<Action> = when {
        phase == Phase.Offering && now - offeredAt >= FilePolicy.ANSWER_WAIT -> stop(FileReason.NO_ANSWER, tellPeer = true)
        (phase == Phase.Sending || phase == Phase.Finishing) && now - lastProgress >= FilePolicy.STALL_LIMIT ->
            stop(FileReason.STALLED, tellPeer = true)
        else -> emptyList()
    }
}

/** The words both ends show for a transfer (FilePolicy.swift's FilesCopy): the reasons and sizes. */
object FilesCopy {
    const val DEFAULT_PLACE = "Downloads"

    fun reasonLine(reason: String, mac: String, device: String, name: String? = null, message: String? = null): String {
        val file = name?.let { "“$it”" } ?: "The file"
        return when (FileReason.of(reason)) {
            FileReason.OFF -> "$mac doesn’t take files now."
            FileReason.NOT_PAIRED -> "Files go only between paired devices."
            FileReason.LOCKED -> "$mac is locked. Unlock it to send files."
            FileReason.BUSY -> "Another transfer with $mac is still going. Try again when it’s done."
            FileReason.TOO_MANY -> "That’s more than ${FilePolicy.MAX_FILES} files. Send fewer at a time."
            FileReason.TOO_BIG -> "That’s more than ${FilePolicy.MAX_BYTES / 1_000_000_000} GB. Send less at a time."
            FileReason.NO_ROOM -> "There isn’t enough room on $mac for these files."
            FileReason.RATE -> "Too many at once. Try again in a moment."
            FileReason.DECLINED -> "$device declined the files."
            FileReason.NO_ANSWER -> "Nobody answered on $device."
            FileReason.STALLED -> "The transfer stopped moving. Send it again."
            FileReason.DAMAGED -> "$file didn’t arrive whole. Send it again."
            FileReason.LOST -> "The connection to $mac ended. Send it again."
            FileReason.CANT_SAVE -> "$mac couldn’t save ${name?.let { "“$it”" } ?: "the files"}."
            FileReason.CANT_READ -> "Palmstation couldn’t read ${name?.let { "“$it”" } ?: "the file"} on this $device."
            FileReason.NOTHING_CHOSEN -> "No files were chosen on $mac."
            FileReason.BACKGROUND -> "Sending stopped when Palmstation left the screen. Send it again."
            FileReason.CANCELLED -> "The transfer was stopped."
            null -> SafeText.label(message ?: "", 200).ifEmpty { "$mac couldn’t take the files." }
        }
    }

    /** "12.3 MB", "512 KB", "1 byte": decimal, as Finder's ByteCountFormatter counts (KB whole, MB one place, GB two). */
    fun size(bytes: Long): String {
        if (bytes == 1L) return "1 byte"
        if (bytes < 1_000) return "$bytes bytes"
        val b = bytes.toDouble()
        for ((scale, unit, places) in listOf(Triple(1e12, "TB", 2), Triple(1e9, "GB", 2), Triple(1e6, "MB", 1), Triple(1e3, "KB", 0))) {
            if (b >= scale) {
                val v = java.math.BigDecimal(b / scale).setScale(places, java.math.RoundingMode.HALF_UP).stripTrailingZeros()
                return v.toPlainString() + " " + unit
            }
        }
        return "$bytes bytes"
    }
}
