package me.saffer.sill.android.files

import me.saffer.sill.android.protocol.Kind
import java.io.InputStream
import java.security.MessageDigest

/**
 * This device's transfers with the Mac (Sources/SillClientCore/DeviceFiles.swift; the Rust viewer's
 * transfer.rs): one outgoing transfer at a time (offer, wait for the answer, parts within the Mac's window
 * behind the picture and input, each file's SHA-256, the result, a cancel), one incoming (asked about, or
 * taken at once for this device's own pick, staged until whole and checked, kept under a free name).
 *
 * The rules are FilePolicy's ledgers; this only reads, writes and sends, through [Link], [Source] and
 * [Inbox], so it runs on the JVM in the tests. Not thread safe: its owner calls it on one thread.
 */
class Transfers(
    private val link: Link,
    private val inbox: Inbox,
    private val clock: () -> Double,
    private val random: () -> Long = { java.security.SecureRandom().nextInt().toLong() and 0xFFFFFFFFL },
) {
    /** The session's connection, as the transfers see it. `session`: whose it is (a new connection is another). */
    interface Link {
        /** The live session, or nil: a transfer on another stops `lost`. */
        val current: Any?
        /** A kind 49 on the person's lane: never waits behind a file's parts. */
        fun send(session: Any, kind: Int, payload: ByteArray)
        /** A kind 34 (or the kind 49 that must follow parts in order) on the file lane, behind everything else. */
        fun sendFile(session: Any, kind: Int, payload: ByteArray): Sent
        /** A kind 49 that must not pass what the file lane still holds (a cancel after its offer). */
        fun sendAfterFile(session: Any, kind: Int, payload: ByteArray)
        /** The person's last input to the Mac (the clock's seconds), for FileFlow.active. */
        val lastInputAt: Double?
    }

    enum class Sent { SENT, LATER, GONE }

    /** A file to send. */
    interface Source {
        val name: String
        val type: String?
        /** Its size, or nil when it cannot be read; throws nothing. */
        fun size(): Long?
        val isFolder: Boolean get() = false
        fun open(): InputStream?
        /** Called once the transfer is over (a copy of Palmdesk's own is deleted). */
        fun release() {}
    }

    /** Where incoming files are staged and kept. */
    interface Inbox {
        interface Part
        sealed class Failure : Exception() {
            class NoRoom : Failure()
            class CantSave : Failure()
            class Damaged : Failure()
        }
        /** Where kept files are, in this device's words (the `done`'s `place`). */
        val place: String
        fun open(transfer: Long, file: Long, name: String, size: Long): Part
        fun write(part: Part, bytes: ByteArray, from: Int, count: Int)
        /** Checks the size and the SHA-256 (base64url), keeps it under a free name, and returns that name. */
        fun finish(part: Part, size: Long, sha256: String, name: String): String
        fun discard(part: Part)
    }

    data class Context(val away: Boolean = false, val linkBehind: Boolean = false, val askBefore: Boolean = true)

    var context = Context()
    var onOutgoing: ((OutgoingFiles) -> Unit)? = null
    var onIncoming: ((IncomingFiles) -> Unit)? = null
    /** A second send while one runs: dropped, and said. */
    var onDropped: (() -> Unit)? = null
    /** For the tests: a fixed window. */
    var windowOverride: Int? = null

    private class Outgoing(val serial: Int, val session: Any, val sources: List<Source>, val files: List<FileTransfer.File>, val sender: FileSender, var snapshot: OutgoingFiles) {
        var held: Pair<Int, ByteArray>? = null
        /** The file lane took the offer. */
        var offered = false
        var reading: Pair<Int, InputStream>? = null
        var readAt = 0L
        var hash: MessageDigest = MessageDigest.getInstance("SHA-256")
        var published = 0.0
    }

    private class Incoming(val serial: Int, val session: Any, val receiver: FileReceiver, var snapshot: IncomingFiles) {
        var part: Inbox.Part? = null
        var published = 0.0
    }

    private class Pick(val transfer: Long, val at: Double, val session: Any, val serial: Int)

    private var out: Outgoing? = null
    private var inn: Incoming? = null
    private var pick: Pick? = null
    private var serials = 0
    private var inSerials = 0

    val sending: Boolean get() = out != null
    val receiving: Boolean get() = inn != null || pick != null
    /** Whether the clock must run (`tick` every quarter second). */
    val busy: Boolean get() = out != null || inn != null || pick != null
    val progress: Triple<Long, Long, Int>? get() = out?.let { Triple(it.sender.sentTotal, it.sender.ackedTotal, window(clock())) }

    // MARK: Sending

    fun send(sources: List<Source>, session: Any) {
        serials++
        val serial = serials
        if (out != null || sources.isEmpty()) {
            sources.forEach { it.release() }
            if (sources.isNotEmpty()) onDropped?.invoke()
            return
        }
        val now = clock()
        val names = sources.map { FileNames.clean(it.name) }
        var snapshot = OutgoingFiles(serial, OutgoingFiles.Phase.Preparing, names, 0, 0, now)
        onOutgoing?.invoke(snapshot)
        val sizes = ArrayList<Long>()
        for ((i, s) in sources.withIndex()) {
            val size = if (s.isFolder) null else s.size()
            if (size == null || size < 0) {
                val why = if (s.isFolder) DeviceFilesCopy.FOLDER_REASON else FileReason.CANT_READ.wire
                sources.forEach { it.release() }
                onOutgoing?.invoke(snapshot.copy(phase = OutgoingFiles.Phase.Stopped(why, null, false, names[i]), since = clock()))
                return
            }
            sizes += size
        }
        val total = sizes.fold(0L) { a, b -> if (a > Long.MAX_VALUE - b) Long.MAX_VALUE else a + b }
        snapshot = snapshot.copy(total = total)
        val tooMany = sizes.size > FilePolicy.MAX_FILES
        val tooBig = total > FilePolicy.MAX_BYTES
        val ids = ids(sizes.size)
        val files = sources.indices.map { FileTransfer.File(ids[it], names[it], sizes[it], sources[it].type) }
        val transfer = nonZero()
        val payload = FileTransfer.offer(transfer, files).payload
        if (tooMany || tooBig || payload == null) {
            sources.forEach { it.release() }
            val why = if (tooBig) FileReason.TOO_BIG else FileReason.TOO_MANY
            onOutgoing?.invoke(snapshot.copy(phase = OutgoingFiles.Phase.Stopped(why.wire, null, false, null), since = clock()))
            return
        }
        val sender = FileSender(transfer, files.map { FileSender.Entry(it.id, it.size) }, now)
        val o = Outgoing(serial, session, sources, files, sender, snapshot.copy(phase = OutgoingFiles.Phase.Offering, since = now))
        out = o
        // The offer goes on the file lane, and a cancel behind it (`sendAfterFile`): the Mac would ignore one that
        // came first, then take the offer.
        o.held = Kind.FILE_TRANSFER to payload
        publish(o, now)
        pump(o)
    }

    fun cancel() {
        val o = out ?: return
        perform(o.sender.stop(FileReason.CANCELLED, tellPeer = true), o)
    }

    /** This end stops everything: the session ended (`lost`, not told), the Mac locked, the app left. */
    fun stop(reason: FileReason, tellPeer: Boolean) {
        inn?.let { perform(it.receiver.stop(reason, tellPeer), it) }
        if (pick != null) endPick(reason.wire, byPeer = false, tellPeer = tellPeer)
        out?.let { perform(it.sender.stop(reason, tellPeer), it) }
    }

    /** The file lane has room again. */
    fun roomCame() { out?.let(::pump) }

    private fun window(now: Double): Int = windowOverride
        ?: FileFlow.window(context.away, FileFlow.active(link.lastInputAt, now), context.linkBehind)

    private fun pump(o: Outgoing) {
        while (out === o) {
            o.held?.let { (kind, data) ->
                when (link.sendFile(o.session, kind, data)) {
                    Sent.SENT -> { o.held = null; o.offered = true }
                    Sent.LATER -> return
                    Sent.GONE -> { perform(o.sender.stop(FileReason.LOST, tellPeer = false), o); return }
                }
            }
            if (o.sender.phase == FileSender.Phase.Offering) return
            when (val a = o.sender.next(window(clock())) ?: return) {
                is FileSender.Action.SendPart -> {
                    val bytes = read(o, a.file, a.offset, a.count)
                    if (bytes == null) {
                        perform(o.sender.stop(FileReason.CANT_READ, tellPeer = true), o, name = nameOf(o, a.file))
                        return
                    }
                    val size = o.files.first { it.id == a.file }.size
                    o.held = Kind.FILE_CHUNK to FileChunk.pack(a.file, "", size, a.offset, bytes)
                }
                is FileSender.Action.SendEnd -> {
                    // A provider can list less than the file holds: never a cut file sent as whole.
                    if (!atEnd(o, a.file)) { perform(o.sender.stop(FileReason.CANT_READ, tellPeer = true), o, name = nameOf(o, a.file)); return }
                    val digest = Base64URL.encode(o.hash.digest())
                    o.hash = MessageDigest.getInstance("SHA-256")
                    o.reading?.second?.let { runCatching { it.close() } }
                    o.reading = null
                    val payload = FileTransfer.end(o.sender.transfer, a.file, digest).payload ?: return
                    o.held = Kind.FILE_TRANSFER to payload
                    if (o.sender.phase == FileSender.Phase.Finishing) phase(o, OutgoingFiles.Phase.Finishing, clock())
                }
                else -> return
            }
        }
    }

    private fun nameOf(o: Outgoing, file: Long): String? = o.files.indexOfFirst { it.id == file }.takeIf { it >= 0 }?.let { o.snapshot.names[it] }

    /** The file's stream, opened at its first part (an empty one's at its end). */
    private fun stream(o: Outgoing, file: Long): InputStream? {
        val index = o.files.indexOfFirst { it.id == file }
        if (index < 0) return null
        if (o.reading?.first != index) {
            o.reading?.second?.let { runCatching { it.close() } }
            o.reading = null
            val input = runCatching { o.sources[index].open() }.getOrNull() ?: return null
            o.reading = index to input
            o.readAt = 0
        }
        return o.reading?.second
    }

    /** Whether the file ends where its listed size says. */
    private fun atEnd(o: Outgoing, file: Long): Boolean {
        val input = stream(o, file) ?: return false
        return runCatching { input.read() < 0 }.getOrDefault(false)
    }

    private fun read(o: Outgoing, file: Long, offset: Long, count: Int): ByteArray? {
        val input = stream(o, file) ?: return null
        if (o.readAt != offset) return null
        val buf = ByteArray(count)
        var got = 0
        try {
            while (got < count) {
                val n = input.read(buf, got, count - got)
                if (n < 0) return null
                got += n
            }
        } catch (e: Exception) {
            return null
        }
        o.readAt += count
        o.hash.update(buf)
        return buf
    }

    private fun perform(actions: List<FileSender.Action>, o: Outgoing, message: String? = null, name: String? = null) {
        for (a in actions) when (a) {
            // Before the lane has taken the offer, the Mac knows of nothing to cancel.
            is FileSender.Action.Send -> if (o.offered) a.t.payload?.let { link.sendAfterFile(o.session, Kind.FILE_TRANSFER, it) }
            is FileSender.Action.Completed -> {
                o.snapshot = o.snapshot.copy(acked = o.sender.ackedTotal, arrived = o.sender.arrivedCount)
                phase(o, OutgoingFiles.Phase.Done(a.t), clock())
                finish(o)
            }
            is FileSender.Action.Stopped -> {
                o.snapshot = o.snapshot.copy(acked = o.sender.ackedTotal, arrived = o.sender.arrivedCount)
                phase(o, OutgoingFiles.Phase.Stopped(a.reason, message, a.byPeer, name), clock())
                finish(o)
            }
            else -> Unit
        }
    }

    private fun phase(o: Outgoing, p: OutgoingFiles.Phase, now: Double) {
        if (o.snapshot.phase == p) return
        o.snapshot = o.snapshot.copy(phase = p, since = now)
        publish(o, now)
    }

    private fun publish(o: Outgoing, now: Double) { o.published = now; onOutgoing?.invoke(o.snapshot) }

    private fun finish(o: Outgoing) {
        o.reading?.second?.let { runCatching { it.close() } }
        o.reading = null
        o.held = null
        o.sources.forEach { it.release() }
        if (out === o) out = null
    }

    // MARK: From the Mac

    /** A kind 49 from the Mac. */
    fun received(t: FileTransfer, session: Any) {
        when (t.knownOp) {
            FileOp.OFFER -> { incomingOffer(t, session); return }
            FileOp.END -> {
                val i = inn
                if (i != null && i.session === session && i.receiver.transfer == t.transfer) perform(i.receiver.end(t.file, t.sha256, clock()), i)
                return
            }
            FileOp.CANCEL -> {
                val i = inn
                if (i != null && i.session === session && i.receiver.transfer == t.transfer) { perform(i.receiver.peerCancelled(t.reason), i, t.message); return }
                val p = pick
                if (p != null && p.session === session && p.transfer == t.transfer) {
                    endPick(t.reason ?: FileReason.NOTHING_CHOSEN.wire, byPeer = true, tellPeer = false, message = t.message); return
                }
            }
            else -> Unit
        }
        val o = out ?: return
        if (o.session !== session || t.transfer != o.sender.transfer) return
        val now = clock()
        when (t.knownOp) {
            FileOp.ANSWER -> {
                perform(o.sender.answered(t, now), o, message = t.message)
                if (o.sender.phase == FileSender.Phase.Sending || o.sender.phase == FileSender.Phase.Finishing) phase(o, OutgoingFiles.Phase.Sending, now)
                pump(o)
            }
            FileOp.ACK -> {
                perform(o.sender.acked(t.file, t.offset, now), o)
                if (out !== o) return
                o.snapshot = o.snapshot.copy(acked = o.sender.ackedTotal)
                if (now - o.published >= PUBLISH_EVERY) publish(o, now)
                pump(o)
            }
            FileOp.DONE -> perform(o.sender.done(t), o)
            FileOp.CANCEL -> perform(o.sender.peerCancelled(t.reason), o, message = t.message)
            else -> Unit
        }
    }

    /** A kind 34 from the Mac. */
    fun receivedPart(payload: ByteArray, session: Any) {
        val i = inn ?: return
        if (i.session !== session || !i.receiver.takesParts) return
        val p = FileChunk.unpack(payload) ?: return
        perform(i.receiver.part(p.id, p.total, p.offset, p.bytes.size, clock()), i, bytes = p.bytes)
    }

    private fun incomingOffer(t: FileTransfer, session: Any) {
        val now = clock()
        val transfer = t.transfer ?: return
        val o = FilePolicy.offer(t)
        if (o == null) { FileTransfer.refused(transfer, FileReason.DAMAGED).payload?.let { link.send(session, Kind.FILE_TRANSFER, it) }; return }
        val p = pick
        val asked = p != null && p.session === session && FilePolicy.askedFor(o, p.transfer, p.at, now)
        val answer = FilePolicy.deviceAnswers(o, receiving = inn != null, askBefore = context.askBefore, askedFor = asked)
        if (answer is FilePolicy.DeviceAnswer.Refuse) {
            FileTransfer.refused(transfer, answer.why).payload?.let { link.send(session, Kind.FILE_TRANSFER, it) }
            return
        }
        val serial = if (asked && p != null) { pick = null; p.serial } else { inSerials++; inSerials }
        val receiver = FileReceiver(o, inbox.place, now)
        val i = Incoming(serial, session, receiver, IncomingFiles(serial, IncomingFiles.Phase.Asking, receiver.files.map { it.name }, o.total, 0, now, asked))
        inn = i
        if (answer == FilePolicy.DeviceAnswer.Accept) perform(receiver.accept(now), i) else publish(i, now)
    }

    fun acceptIncoming() { val i = inn ?: return; if (i.receiver.phase == FileReceiver.Phase.Asking) perform(i.receiver.accept(clock()), i) }
    fun declineIncoming() { val i = inn ?: return; if (i.receiver.phase == FileReceiver.Phase.Asking) perform(i.receiver.decline(FileReason.DECLINED), i) }
    fun cancelIncoming() {
        inn?.let { perform(it.receiver.stop(FileReason.CANCELLED, tellPeer = true), it); return }
        if (pick != null) endPick(FileReason.CANCELLED.wire, byPeer = false, tellPeer = true)
    }

    /** Get Files from ‹Mac›…: asks the Mac for its Open panel; its offer for this transfer is taken without asking. */
    fun pickFiles(session: Any) {
        if (pick != null || inn != null) return
        val transfer = nonZero()
        val payload = FileTransfer.pick(transfer).payload ?: return
        inSerials++
        val now = clock()
        pick = Pick(transfer, now, session, inSerials)
        link.send(session, Kind.FILE_TRANSFER, payload)
        onIncoming?.invoke(IncomingFiles(inSerials, IncomingFiles.Phase.Picking, emptyList(), 0, 0, now, asked = true))
    }

    private fun perform(actions: List<FileReceiver.Action>, i: Incoming, message: String? = null, bytes: ByteArray = ByteArray(0)) {
        val now = clock()
        for (a in actions) when (a) {
            is FileReceiver.Action.Send -> {
                a.t.payload?.let { link.send(i.session, Kind.FILE_TRANSFER, it) }
                if (a.t.knownOp == FileOp.ANSWER && a.t.accept == true) phase(i, IncomingFiles.Phase.Receiving, now)
            }
            is FileReceiver.Action.Open -> {
                val e = i.receiver.files.first { it.id == a.file }
                try { i.part = inbox.open(i.receiver.transfer, a.file, e.name, e.size) } catch (x: Exception) { fail(i, x); return }
            }
            is FileReceiver.Action.Write -> {
                val part = i.part
                if (part == null || a.count != bytes.size) { fail(i, Inbox.Failure.CantSave()); return }
                try { inbox.write(part, bytes, 0, bytes.size) } catch (x: Exception) { fail(i, x); return }
                i.snapshot = i.snapshot.copy(written = i.receiver.bytesWritten)
                if (now - i.published >= PUBLISH_EVERY) publish(i, now)
            }
            is FileReceiver.Action.Finish -> {
                val part = i.part
                val entry = i.receiver.files.firstOrNull { it.id == a.file }
                if (part == null || entry == null) { fail(i, Inbox.Failure.CantSave()); return }
                i.part = null
                val result = try {
                    FileReceiver.Finished.Kept(inbox.finish(part, entry.size, a.sha256, entry.name))
                } catch (x: Inbox.Failure.Damaged) {
                    FileReceiver.Finished.Damaged
                } catch (x: Inbox.Failure.NoRoom) {
                    FileReceiver.Finished.Failed(FileReason.NO_ROOM)
                } catch (x: Exception) {
                    FileReceiver.Finished.Failed(FileReason.CANT_SAVE)
                }
                perform(i.receiver.finished(a.file, result, now), i)
                return
            }
            FileReceiver.Action.DeletePartials -> { i.part?.let { runCatching { inbox.discard(it) } }; i.part = null }
            is FileReceiver.Action.Completed -> {
                i.snapshot = i.snapshot.copy(written = i.receiver.bytesWritten, arrived = a.names.size)
                phase(i, IncomingFiles.Phase.Done(a.names), now)
                finishIncoming(i)
            }
            is FileReceiver.Action.Stopped -> {
                val name = i.receiver.files.getOrNull(i.receiver.current)?.name
                i.snapshot = i.snapshot.copy(arrived = i.receiver.keptNames.size)
                phase(i, IncomingFiles.Phase.Stopped(a.reason, message, a.byPeer, name), now)
                finishIncoming(i)
            }
        }
    }

    private fun fail(i: Incoming, error: Exception) {
        perform(i.receiver.stop(if (error is Inbox.Failure.NoRoom) FileReason.NO_ROOM else FileReason.CANT_SAVE, tellPeer = true), i)
    }

    private fun phase(i: Incoming, p: IncomingFiles.Phase, now: Double) {
        if (i.snapshot.phase == p) return
        i.snapshot = i.snapshot.copy(phase = p, since = now)
        publish(i, now)
    }

    private fun publish(i: Incoming, now: Double) { i.published = now; onIncoming?.invoke(i.snapshot) }

    private fun finishIncoming(i: Incoming) {
        i.part?.let { runCatching { inbox.discard(it) } }
        i.part = null
        if (inn === i) inn = null
    }

    private fun endPick(reason: String, byPeer: Boolean, tellPeer: Boolean, message: String? = null) {
        val p = pick ?: return
        pick = null
        if (tellPeer) FileTransfer.cancel(p.transfer, FileReason.CANCELLED).payload?.let { link.send(p.session, Kind.FILE_TRANSFER, it) }
        onIncoming?.invoke(IncomingFiles(p.serial, IncomingFiles.Phase.Stopped(reason, message, byPeer, null), emptyList(), 0, 0, clock(), asked = true))
    }

    // MARK: The clock

    /** Every TICK_EVERY while `busy`: the ledgers' time limits, a connection gone, and the window's room. */
    fun tick() {
        val now = clock()
        inn?.let { i ->
            if (link.current !== i.session) perform(i.receiver.stop(FileReason.LOST, tellPeer = false), i)
            else {
                perform(i.receiver.tick(now), i)
                if (inn === i && i.snapshot.written != i.receiver.bytesWritten) { i.snapshot = i.snapshot.copy(written = i.receiver.bytesWritten); publish(i, now) }
            }
        }
        pick?.let { p ->
            if (link.current !== p.session) endPick(FileReason.LOST.wire, byPeer = false, tellPeer = false)
            else if (now - p.at > FilePolicy.PANEL_LIMIT + FilePolicy.PICK_SLACK) endPick(FileReason.NO_ANSWER.wire, byPeer = false, tellPeer = true)
        }
        val o = out ?: return
        if (link.current !== o.session) { perform(o.sender.stop(FileReason.LOST, tellPeer = false), o); return }
        perform(o.sender.tick(now), o)
        if (out !== o) return
        if (o.snapshot.acked != o.sender.ackedTotal) { o.snapshot = o.snapshot.copy(acked = o.sender.ackedTotal); publish(o, now) }
        pump(o)
    }

    private fun nonZero(): Long { while (true) { val v = random() and 0xFFFFFFFFL; if (v != 0L) return v } }

    private fun ids(n: Int): List<Long> {
        val seen = HashSet<Long>()
        val out = ArrayList<Long>(n)
        while (out.size < n) { val id = nonZero(); if (seen.add(id)) out += id }
        return out
    }

    companion object {
        const val PUBLISH_EVERY = 0.1
        const val TICK_EVERY = 0.25
    }
}
