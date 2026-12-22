package me.saffer.sill.android

import me.saffer.sill.android.files.Base64URL
import me.saffer.sill.android.files.FileChunk
import me.saffer.sill.android.files.FileOp
import me.saffer.sill.android.files.FileReason
import me.saffer.sill.android.files.FileTransfer
import me.saffer.sill.android.files.IncomingFiles
import me.saffer.sill.android.files.OutgoingFiles
import me.saffer.sill.android.files.Transfers
import me.saffer.sill.android.protocol.Kind
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.security.MessageDigest

/** The transfer engine against a fake link, sources and inbox: the sender's and receiver's whole runs. */
class TransfersTest {
    private class FakeLink : Transfers.Link {
        val session = Any()
        override var current: Any? = session
        val control = mutableListOf<FileTransfer>()
        val lane = mutableListOf<Pair<Int, ByteArray>>()
        var room = Int.MAX_VALUE
        override val lastInputAt: Double? = null
        override fun send(session: Any, kind: Int, payload: ByteArray) {
            assertEquals(Kind.FILE_TRANSFER, kind); control += FileTransfer.parse(payload)!!
        }
        override fun sendFile(session: Any, kind: Int, payload: ByteArray): Transfers.Sent {
            if (current !== session) return Transfers.Sent.GONE
            if (room <= 0) return Transfers.Sent.LATER
            room--; lane += kind to payload; return Transfers.Sent.SENT
        }
        /** What the engine asked to keep behind the file lane. */
        val behind = mutableListOf<FileTransfer>()
        override fun sendAfterFile(session: Any, kind: Int, payload: ByteArray) { behind += FileTransfer.parse(payload)!!; send(session, kind, payload) }
        fun laneMessages() = lane.filter { it.first == Kind.FILE_TRANSFER }.map { FileTransfer.parse(it.second)!! }
        fun parts() = lane.filter { it.first == Kind.FILE_CHUNK }.map { FileChunk.unpack(it.second)!! }
    }

    private class Src(override val name: String, val data: ByteArray?, val listed: Long? = data?.size?.toLong()) : Transfers.Source {
        var released = false
        override val type: String? = null
        override fun size() = listed
        override fun open() = data?.let { ByteArrayInputStream(it) }
        override fun release() { released = true }
    }

    private class FakeInbox : Transfers.Inbox {
        class P(val name: String) : Transfers.Inbox.Part { val out = ByteArrayOutputStream() }
        val kept = mutableMapOf<String, ByteArray>()
        var discarded = 0
        override val place = "Downloads"
        override fun open(transfer: Long, file: Long, name: String, size: Long) = P(name)
        override fun write(part: Transfers.Inbox.Part, bytes: ByteArray, from: Int, count: Int) { (part as P).out.write(bytes, from, count) }
        override fun finish(part: Transfers.Inbox.Part, size: Long, sha256: String, name: String): String {
            val b = (part as P).out.toByteArray()
            if (b.size.toLong() != size || Base64URL.encode(sha(b)) != sha256) throw Transfers.Inbox.Failure.Damaged()
            kept[name] = b; return name
        }
        override fun discard(part: Transfers.Inbox.Part) { discarded++ }
    }

    private var now = 100.0
    private val link = FakeLink()
    private val inbox = FakeInbox()
    private var next = 0L
    private val engine = Transfers(link, inbox, { now }, { ++next }).apply { windowOverride = 512 * 1024 }
    private val outs = mutableListOf<OutgoingFiles>()
    private val ins = mutableListOf<IncomingFiles>()
    init { engine.onOutgoing = { outs += it }; engine.onIncoming = { ins += it } }

    private fun mac(t: FileTransfer) = engine.received(FileTransfer.parse(t.payload!!)!!, link.session)

    companion object { fun sha(b: ByteArray): ByteArray = MessageDigest.getInstance("SHA-256").digest(b) }

    // MARK: Sending

    @Test fun offerAcceptPartsHashDone() {
        val a = ByteArray(150_000) { (it % 251).toByte() }
        val b = "hello".toByteArray()
        val srcs = listOf(Src("a.bin", a), Src("dir/b.txt", b))
        engine.send(srcs, link.session)
        val offer = link.laneMessages().single()
        assertEquals(FileOp.OFFER, offer.knownOp)
        assertEquals(listOf("a.bin", "dir-b.txt"), offer.files!!.map { it.name })
        assertEquals(listOf(150_000L, 5L), offer.files!!.map { it.size })
        assertTrue(link.parts().isEmpty())                     // nothing before the answer
        assertEquals(OutgoingFiles.Phase.Offering, outs.last().phase)

        mac(FileTransfer.accepted(offer.transfer!!))
        val parts = link.parts()
        assertEquals(listOf(65536, 65536, 18928, 5), parts.map { it.bytes.size })
        assertArrayEquals(a, parts.take(3).fold(ByteArray(0)) { acc, p -> acc + p.bytes })
        val ends = link.laneMessages().filter { it.knownOp == FileOp.END }
        assertEquals(listOf(Base64URL.encode(sha(a)), Base64URL.encode(sha(b))), ends.map { it.sha256 })
        // The end follows its file's last part on the same lane.
        val kinds = link.lane.map { it.first }
        assertEquals(listOf(49, 34, 34, 34, 49, 34, 49), kinds)

        mac(FileTransfer.ack(offer.transfer!!, offer.files!![0].id, 150_000))
        mac(FileTransfer.ack(offer.transfer!!, offer.files!![1].id, 5))
        mac(FileTransfer.done(offer.transfer!!, listOf("a.bin", "dir-b.txt"), "Downloads"))
        assertTrue(outs.last().phase is OutgoingFiles.Phase.Done)
        assertFalse(engine.sending)
        assertTrue(srcs.all { it.released })
    }

    @Test fun windowHoldsPartsUntilAcked() {
        engine.windowOverride = 64 * 1024
        engine.send(listOf(Src("big", ByteArray(200_000))), link.session)
        val offer = link.laneMessages().single()
        mac(FileTransfer.accepted(offer.transfer!!))
        assertEquals(1, link.parts().size)
        mac(FileTransfer.ack(offer.transfer!!, offer.files!![0].id, 65536))
        assertEquals(2, link.parts().size)
    }

    @Test fun backpressureWaitsForRoom() {
        link.room = 1
        engine.send(listOf(Src("x", ByteArray(10))), link.session)
        val offer = link.laneMessages().single()
        mac(FileTransfer.accepted(offer.transfer!!))
        assertEquals(0, link.parts().size)
        link.room = 10
        engine.roomCame()
        assertEquals(1, link.parts().size)
    }

    @Test fun declined() {
        engine.send(listOf(Src("x", ByteArray(10))), link.session)
        val offer = link.laneMessages().single()
        mac(FileTransfer.refused(offer.transfer!!, FileReason.DECLINED))
        val p = outs.last().phase as OutgoingFiles.Phase.Stopped
        assertEquals("declined", p.reason); assertTrue(p.byPeer)
        assertFalse(engine.sending); assertTrue(link.parts().isEmpty())
    }

    @Test fun cancelTellsTheMac() {
        engine.send(listOf(Src("x", ByteArray(10))), link.session)
        engine.cancel()
        assertEquals(FileReason.CANCELLED, link.control.single().knownReason)
        assertEquals("cancelled", (outs.last().phase as OutgoingFiles.Phase.Stopped).reason)
        assertFalse(engine.sending)
    }

    @Test fun cancelStaysBehindItsOffer() {
        engine.send(listOf(Src("x", ByteArray(10))), link.session)
        engine.cancel()
        assertEquals(FileReason.CANCELLED, link.behind.single().knownReason)
    }

    @Test fun cancelBeforeTheOfferWentSaysNothing() {
        link.room = 0
        engine.send(listOf(Src("x", ByteArray(10))), link.session)
        engine.cancel()
        link.room = 10; engine.roomCame()
        assertTrue(link.control.isEmpty()); assertTrue(link.lane.isEmpty())
        assertEquals("cancelled", (outs.last().phase as OutgoingFiles.Phase.Stopped).reason)
    }

    @Test fun aFileLongerThanItsListedSizeIsNeverSentAsWhole() {
        for (listed in listOf(0L, 5L)) {
            engine.send(listOf(Src("log", ByteArray(10), listed)), link.session)
            mac(FileTransfer.accepted(link.laneMessages().last().transfer!!))
            val p = outs.last().phase as OutgoingFiles.Phase.Stopped
            assertEquals("cantRead", p.reason); assertEquals("log", p.name)
            assertEquals(FileReason.CANT_READ, link.control.last().knownReason)
            assertTrue(link.laneMessages().none { it.knownOp == FileOp.END })
        }
    }

    @Test fun anEmptyFileGoes() {
        engine.send(listOf(Src("empty", ByteArray(0))), link.session)
        mac(FileTransfer.accepted(link.laneMessages().single().transfer!!))
        assertEquals(FileOp.END, link.laneMessages().last().knownOp)
    }

    @Test fun tooManyNeverOffers() {
        engine.send((1..501).map { Src("f$it", ByteArray(1)) }, link.session)
        assertEquals("tooMany", (outs.last().phase as OutgoingFiles.Phase.Stopped).reason)
        assertTrue(link.lane.isEmpty())
    }

    @Test fun unreadableStopsBeforeOffer() {
        engine.send(listOf(Src("gone", null)), link.session)
        val p = outs.last().phase as OutgoingFiles.Phase.Stopped
        assertEquals("cantRead", p.reason); assertEquals("gone", p.name)
    }

    @Test fun lockStopsAndTells() {
        engine.send(listOf(Src("x", ByteArray(10))), link.session)
        engine.stop(FileReason.LOCKED, tellPeer = true)
        assertEquals(FileReason.LOCKED, link.control.single().knownReason)
        assertEquals("locked", (outs.last().phase as OutgoingFiles.Phase.Stopped).reason)
    }

    @Test fun noAnswerAndSessionGone() {
        engine.send(listOf(Src("x", ByteArray(10))), link.session)
        now += 61; engine.tick()
        assertEquals("noAnswer", (outs.last().phase as OutgoingFiles.Phase.Stopped).reason)
        engine.send(listOf(Src("y", ByteArray(10))), link.session)
        link.current = Any(); engine.tick()
        assertEquals("lost", (outs.last().phase as OutgoingFiles.Phase.Stopped).reason)
    }

    @Test fun secondSendWhileBusyIsDropped() {
        var dropped = 0
        engine.onDropped = { dropped++ }
        engine.send(listOf(Src("x", ByteArray(10))), link.session)
        val second = Src("y", ByteArray(1))
        engine.send(listOf(second), link.session)
        assertEquals(1, dropped); assertTrue(second.released)
    }

    // MARK: Receiving

    private fun offerFromMac(transfer: Long, files: List<Pair<String, ByteArray>>, asked: Boolean = false): List<FileTransfer.File> {
        val list = files.mapIndexed { i, (n, b) -> FileTransfer.File(i + 1L, n, b.size.toLong()) }
        mac(FileTransfer.offer(transfer, list, asked = asked))
        return list
    }

    private fun sendFromMac(transfer: Long, f: FileTransfer.File, data: ByteArray) {
        var at = 0
        while (at < data.size) {
            val n = minOf(65536, data.size - at)
            engine.receivedPart(FileChunk.pack(f.id, "", f.size, at.toLong(), data.copyOfRange(at, at + n)), link.session)
            at += n
        }
        mac(FileTransfer.end(transfer, f.id, Base64URL.encode(sha(data))))
    }

    @Test fun askAcceptReceiveKeep() {
        val data = ByteArray(100_000) { it.toByte() }
        val files = offerFromMac(9, listOf("Report.pdf" to data, "/etc:x" to "hi".toByteArray()))
        assertEquals(IncomingFiles.Phase.Asking, ins.last().phase)
        assertTrue(link.control.isEmpty())
        engine.acceptIncoming()
        assertEquals(true, link.control.single().accept)
        sendFromMac(9, files[0], data)
        sendFromMac(9, files[1], "hi".toByteArray())
        val done = link.control.last()
        assertEquals(FileOp.DONE, done.knownOp)
        assertEquals(listOf("Report.pdf", "-etc-x"), done.kept)
        assertEquals("Downloads", done.place)
        assertArrayEquals(data, inbox.kept["Report.pdf"])
        assertEquals(listOf(65536L, 100_000L), link.control.filter { it.knownOp == FileOp.ACK && it.file == 1L }.map { it.offset })
        assertEquals(IncomingFiles.Phase.Done(listOf("Report.pdf", "-etc-x")), ins.last().phase)
        assertFalse(engine.receiving)
    }

    @Test fun declineIncoming() {
        offerFromMac(9, listOf("a" to ByteArray(1)))
        engine.declineIncoming()
        assertEquals(FileReason.DECLINED, link.control.single().knownReason)
        assertEquals(false, link.control.single().accept)
        assertFalse(engine.receiving)
    }

    @Test fun damagedHashCancels() {
        val files = offerFromMac(9, listOf("a" to ByteArray(10)))
        engine.acceptIncoming()
        engine.receivedPart(FileChunk.pack(1, "", 10, 0, ByteArray(10)), link.session)
        mac(FileTransfer.end(9, files[0].id, Base64URL.encode(sha(ByteArray(10) { 1 }))))
        assertEquals(FileReason.DAMAGED, link.control.last().knownReason)
        assertTrue(inbox.kept.isEmpty())
        assertEquals("damaged", (ins.last().phase as IncomingFiles.Phase.Stopped).reason)
    }

    @Test fun tooManyAndBusyRefused() {
        mac(FileTransfer.offer(3, (1L..501L).map { FileTransfer.File(it, "f", 1) }))
        assertEquals(FileReason.TOO_MANY, link.control.last().knownReason)
        offerFromMac(4, listOf("a" to ByteArray(1)))
        offerFromMac(5, listOf("b" to ByteArray(1)))
        assertEquals(FileReason.BUSY, link.control.last().knownReason)
        assertEquals(5L, link.control.last().transfer)
    }

    @Test fun pickedFilesComeWithoutAsking() {
        engine.pickFiles(link.session)
        val pick = link.control.single()
        assertEquals(FileOp.PICK, pick.knownOp)
        assertEquals(IncomingFiles.Phase.Picking, ins.last().phase)
        offerFromMac(pick.transfer!!, listOf("a" to ByteArray(3)), asked = true)
        assertEquals(true, link.control.last().accept)
        assertEquals(IncomingFiles.Phase.Receiving, ins.last().phase)
        assertEquals(ins.first().serial, ins.last().serial)
    }

    @Test fun macCancelsAndLockStopsReceiving() {
        offerFromMac(9, listOf("a" to ByteArray(100)))
        engine.acceptIncoming()
        engine.receivedPart(FileChunk.pack(1, "", 100, 0, ByteArray(10)), link.session)
        mac(FileTransfer.cancel(9, FileReason.CANCELLED))
        assertEquals(1, inbox.discarded)
        assertTrue((ins.last().phase as IncomingFiles.Phase.Stopped).byPeer)
        offerFromMac(10, listOf("b" to ByteArray(100)))
        engine.acceptIncoming()
        engine.stop(FileReason.LOCKED, tellPeer = true)
        assertEquals(FileReason.LOCKED, link.control.last().knownReason)
        assertFalse(engine.receiving)
    }
}
