package me.saffer.sill.android

import me.saffer.sill.android.files.FileReason
import me.saffer.sill.android.files.FileSender
import me.saffer.sill.android.files.FileTransfer
import me.saffer.sill.android.files.FilesCard
import me.saffer.sill.android.files.FilesCard.Act
import me.saffer.sill.android.files.FilesCard.Mark
import me.saffer.sill.android.files.FilesNotice
import me.saffer.sill.android.files.HeldFiles
import me.saffer.sill.android.files.IncomingFiles
import me.saffer.sill.android.files.OutgoingFiles
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The files' card: what it says and offers in every state, and which transfer it shows. */
class FilesCardTest {
    private val photos = List(8) { "IMG_$it.jpg" }
    private val docs = listOf("Plan.pdf", "Budget.xlsx", "Notes.txt")
    private fun out(p: OutgoingFiles.Phase, names: List<String> = photos, acked: Long = 0, arrived: Int = 0, since: Double = 1.0) =
        OutgoingFiles(1, p, names, 18_000_000, acked, since, arrived)
    private fun inn(p: IncomingFiles.Phase, names: List<String> = docs, written: Long = 0, arrived: Int = 0, since: Double = 1.0) =
        IncomingFiles(1, p, names, 120_000_000, written, since, false, arrived)
    private fun outStop(r: FileReason, arrived: Int = 0, byPeer: Boolean = false, names: List<String> = photos) =
        out(OutgoingFiles.Phase.Stopped(r.wire, null, byPeer, null), names, arrived = arrived)
    private fun inStop(r: FileReason, arrived: Int = 0, byPeer: Boolean = false) = inn(IncomingFiles.Phase.Stopped(r.wire, null, byPeer, null), arrived = arrived)
    private fun card(o: OutgoingFiles? = null, i: IncomingFiles? = null, held: HeldFiles<Int>? = null, notice: FilesNotice? = null, locked: Boolean = false) =
        FilesCard.of(o, i, held, notice, "MacBook Pro", locked, canShow = true, device = "tablet")
    private fun held(n: Int, mac: String? = "MacBook Pro") = HeldFiles(List(n) { it }, photos.take(n), mac?.let { "id" }, mac)
    private fun FilesCard?.says() = this?.let { it.title to it.detail }

    @Test fun sendingFromPickToSaved() {
        assertEquals("Getting 8 photos ready" to "To MacBook Pro", card(out(OutgoingFiles.Phase.Preparing)).says())
        val going = card(out(OutgoingFiles.Phase.Sending, acked = 11_200_000))!!
        assertEquals("Sending 8 photos to MacBook Pro" to "62% · 11.2 MB of 18 MB", going.says())
        assertEquals(Act.CANCEL_SENDING, going.close)
        assertNull(going.lifetime)
        val done = card(out(OutgoingFiles.Phase.Done(FileTransfer(op = "done", place = "Client work")), arrived = 8))!!
        assertEquals("8 photos sent" to "In Client work on MacBook Pro", done.says())
        assertEquals(Mark.DONE, done.mark)
        assertNotNull(done.lifetime)
    }

    @Test fun waitingSaysWhatItWaitsFor() {
        assertEquals("8 photos ready to send" to "They’ll go once MacBook Pro is back", card(held = held(8)).says())
        assertEquals("1 photo ready to send" to "It’ll go once MacBook Pro is unlocked", card(held = held(1), locked = true).says())
        assertEquals("They’ll go once you connect to a computer", card(held = held(2, mac = null))!!.detail)
        assertEquals(Act.CANCEL_WAITING, card(held = held(8))!!.close)
    }

    @Test fun aDropOffersTryAgainAndStays() {
        val c = card(outStop(FileReason.LOST, arrived = 3))!!
        assertEquals("The connection dropped" to "5 of 8 photos didn’t reach MacBook Pro", c.says())
        assertEquals(listOf(Act.DISMISS, Act.RETRY), c.buttons)
        assertNull(c.lifetime)
        assertEquals("The photo didn’t reach MacBook Pro", card(outStop(FileReason.LOST, names = photos.take(1)))!!.detail)
        assertEquals("None of the 8 photos reached MacBook Pro", card(outStop(FileReason.STALLED))!!.detail)
    }

    @Test fun endsSaidInPlainWords() {
        assertEquals("Sending cancelled" to "3 of 8 photos had already arrived", card(outStop(FileReason.CANCELLED, arrived = 3)).says())
        assertEquals("Cancelled on MacBook Pro" to "Nothing was sent", card(outStop(FileReason.CANCELLED, byPeer = true)).says())
        assertEquals("MacBook Pro is out of space" to "8 photos need 18 MB", card(outStop(FileReason.NO_ROOM, byPeer = true)).says())
        assertEquals("MacBook Pro isn’t taking files", card(outStop(FileReason.OFF, byPeer = true))!!.title)
        assertEquals("One transfer at a time", card(out(OutgoingFiles.Phase.Sending), notice = FilesNotice.BUSY)!!.title)
    }

    @Test fun receivingFromQuestionToSaved() {
        val ask = card(i = inn(IncomingFiles.Phase.Asking))!!
        assertEquals("MacBook Pro wants to send 3 files" to "120 MB", ask.says())
        assertEquals(listOf(Act.DECLINE, Act.ACCEPT), ask.buttons)
        assertNull(ask.close)
        assertEquals("3 files from MacBook Pro" to "38% · 46 MB of 120 MB", card(i = inn(IncomingFiles.Phase.Receiving, written = 46_000_000)).says())
        val done = card(i = inn(IncomingFiles.Phase.Done(docs)))!!
        assertEquals("3 files from MacBook Pro" to "Saved in Downloads", done.says())
        assertEquals(listOf(Act.SHOW), done.buttons)
        // Photos and videos have their own places on Android.
        assertEquals("Saved in Pictures", card(i = inn(IncomingFiles.Phase.Done(photos), photos))!!.detail)
        assertEquals("Saved on this tablet", card(i = inn(IncomingFiles.Phase.Done(docs), docs + photos))!!.detail)
        assertEquals("The connection dropped" to "1 of 3 files arrived", card(i = inStop(FileReason.LOST, arrived = 1)).says())
        assertEquals(emptyList<Act>(), card(i = inStop(FileReason.LOST))!!.buttons)
    }

    @Test fun thisDevicesOwnDeclineIsSilent() {
        assertNull(card(i = inStop(FileReason.DECLINED)))
        assertNull(card(i = inStop(FileReason.NO_ANSWER)))
        assertNull(card())
    }

    @Test fun everyReasonHasWords() {
        for (r in FileReason.entries) for (peer in listOf(true, false)) {
            val o = card(outStop(r, byPeer = peer))!!
            assertTrue("$r", o.title.isNotBlank() && o.detail.isNotBlank())
            assertTrue("$r leaves, or can be answered", o.lifetime != null || Act.DISMISS in o.buttons)
            card(i = inStop(r, byPeer = peer))?.let { assertTrue("$r in", it.title.isNotBlank() && it.detail.isNotBlank() && it.lifetime != null) }
        }
        val newer = card(out(OutgoingFiles.Phase.Stopped("brandNew", "Own words", true, null)))!!
        assertEquals("Own words", newer.detail)
    }

    @Test fun whichTransferShows() {
        val sending = out(OutgoingFiles.Phase.Sending)
        assertEquals("a question comes first", listOf(Act.DECLINE, Act.ACCEPT), card(sending, inn(IncomingFiles.Phase.Asking), notice = FilesNotice.BUSY)!!.buttons)
        assertEquals("what moves, over an end", "Sending 8 photos to MacBook Pro", card(sending, inn(IncomingFiles.Phase.Done(docs), since = 9.0))!!.title)
        assertEquals("what waits, over an end", Mark.AWAY, card(outStop(FileReason.LOST), held = held(2))!!.mark)
        val sent = out(OutgoingFiles.Phase.Done(FileTransfer(op = "done")), since = 1.0)
        assertEquals("the latest end", "3 files from MacBook Pro", card(sent, inn(IncomingFiles.Phase.Done(docs), since = 2.0))!!.title)
        assertEquals("an end that says nothing gives way", "8 photos sent", card(sent, inStop(FileReason.DECLINED).copy(since = 2.0))!!.title)
    }

    @Test fun arrivedCountsOnlyWholeFiles() {
        val s = FileSender(1, listOf(10L, 10L, 10L).mapIndexed { k, n -> FileSender.Entry(k + 1L, n) }, 0.0)
        s.answered(FileTransfer(op = "answer", transfer = 1, accept = true), 0.0)
        while (s.next(1_000) != null) Unit
        assertEquals(0, s.arrivedCount)
        s.acked(1, 10, 1.0); assertEquals("its end not yet known", 0, s.arrivedCount)
        s.acked(2, 4, 1.0); assertEquals(1, s.arrivedCount)
        s.acked(3, 1, 1.0); assertEquals(2, s.arrivedCount)
    }
}
