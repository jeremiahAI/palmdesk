package me.saffer.sill.android

import me.saffer.sill.android.audio.MicEncoder
import me.saffer.sill.android.audio.MicMode
import me.saffer.sill.android.audio.MicSender
import me.saffer.sill.android.protocol.MicrophoneFormat
import me.saffer.sill.android.protocol.MicrophoneMessage
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** What goes to the Mac of what the phone hears (audio/MicSender.kt), with an encoder that only counts. */
class MicSenderTest {
    /** One packet for each 512 samples, holding the first of them. */
    private class Counting(val mode: MicMode) : MicEncoder {
        override val framesPerPacket = 512
        override val primingFrames = 256
        override val cookie = byteArrayOf(1, 2)
        var released = false
        var broken = false
        val heard = ArrayList<Float>()
        private var made = 0
        override fun encode(mono: FloatArray): List<ByteArray>? {
            if (broken) return null
            heard += mono.asList()
            return buildList {
                while ((made + 1) * 512 <= heard.size) add(heard[made++ * 512].toInt().let { byteArrayOf((it shr 16).toByte(), (it shr 8).toByte(), it.toByte()) })
            }
        }
        override fun release() { released = true }
    }

    private class Sent(val message: MicrophoneMessage, val at: Double, val kept: Boolean)

    private val encoders = ArrayList<Counting>()
    private val tried = ArrayList<Sent>()
    private var refuse: (Sent) -> Boolean = { false }
    private var works = true
    private val sender = MicSender({ mode -> if (works) Counting(mode).also { encoders += it } else null }) { payload, at, kept ->
        Sent(MicrophoneMessage.parse(payload)!!, at, kept).let { tried += it; !refuse(it) }
    }

    private var sample = 0
    private var clock = 1_000.0
    /** 100 ms of sound, each sample its own number. */
    private fun hear(buffers: Int = 1) = repeat(buffers) {
        sender.captured(FloatArray(4_800) { (sample + it).toFloat() }, clock)
        sample += 4_800
        clock += 0.1
    }

    private val formats get() = tried.mapNotNull { (it.message as? MicrophoneMessage.Format)?.format }
    private val packets get() = tried.filter { it.message is MicrophoneMessage.Packets }
    private fun Sent.p() = (message as MicrophoneMessage.Packets).packets
    private fun value(b: ByteArray) = (b[0].toInt() and 255 shl 16) or (b[1].toInt() and 255 shl 8) or (b[2].toInt() and 255)

    @Test fun anEncoderThatBreaksIsAFailure() {
        sender.setSending(true, MicMode.CALL)
        hear(2)
        assertFalse(sender.failed)
        encoders.last().broken = true
        hear()
        assertTrue("Mic must not stay on with nothing sent", sender.failed)
        assertTrue(encoders.last().released)
        val sent = tried.size
        hear(3)
        assertEquals("not tried again by itself", 1, encoders.size)
        assertEquals(sent, tried.size)
    }

    @Test fun nothingIsEncodedUntilTheMacListens() {
        hear(30)
        assertTrue(tried.isEmpty() && encoders.isEmpty())
    }

    @Test fun theFirstWordGoesFirst() {
        hear(30)
        sender.setSending(true, MicMode.CLEAN)
        hear(5)
        val format = tried.first().message as MicrophoneMessage.Format
        assertEquals(MicrophoneFormat.epoch(format.format.format.epoch!!.toInt(), 256, byteArrayOf(1, 2), 128_000, 512), format.format)
        assertEquals(1, formats.size)
        assertEquals("one clean encoder", listOf(MicMode.CLEAN), encoders.map { it.mode })
        // 0.6 s before the buffer that found the Mac listening, then all of it, in order and once.
        val from = 30 * 4_800 - 28_800
        assertEquals((from until 35 * 4_800).map { it.toFloat() }, encoders[0].heard)
        var seq = 0L
        for ((i, m) in packets.withIndex()) {
            val p = m.p()
            assertEquals("unbroken", seq, p.seq)
            assertEquals(format.format.format.epoch!!.toInt(), p.epoch)
            assertEquals("a segment starts once", i == 0, p.segmentStart)
            assertTrue("at most 40", p.packets.size in 1..40)
            p.packets.forEachIndexed { k, b -> assertEquals(from + (seq.toInt() + k) * 512, value(b)) }
            // The first sample its packets decode to is the encoder's own delay before the first it was given.
            assertEquals(1_000.0 + (from + seq * 512 - 256) / 48_000.0, m.at, 1e-6)
            seq += p.packets.size
        }
        assertEquals((28_800L + 5 * 4_800) / 512, seq)
        assertTrue("what was kept goes whole", tried.takeWhile { it.kept }.sumOf { (it.message as? MicrophoneMessage.Packets)?.packets?.packets?.size ?: 0 } >= 28_800 / 512)
        assertFalse("live sound may be skipped", tried.last().kept)
    }

    @Test fun stoppingAndStartingIsANewRecording() {
        sender.setSending(true, MicMode.CALL)
        hear(3)
        sender.setSending(false, MicMode.CALL)
        val before = tried.size
        hear(4)
        assertEquals("nothing while off", before, tried.size)
        assertTrue(encoders[0].released)
        sender.setSending(true, MicMode.CALL)
        hear()
        assertEquals(2, formats.size)
        assertEquals("a new epoch", (formats[0].format.epoch!! + 1) and 0xFFFF, formats[1].format.epoch)
        val first = packets.first { it.p().epoch.toLong() == formats[1].format.epoch }.p()
        assertEquals(0L, first.seq)
        assertTrue(first.segmentStart)
        assertEquals("only what was not sent before", (3 * 4_800).toFloat(), encoders[1].heard.first())

        sender.setSending(true, MicMode.CLEAN)
        hear()
        assertEquals("another mode too", listOf(MicMode.CALL, MicMode.CALL, MicMode.CLEAN), encoders.map { it.mode })
        assertEquals(3, formats.size)
        sender.stop()
        assertTrue(encoders.all { it.released })
        hear(20)
        assertEquals("off for good until asked", 3, encoders.size)
    }

    @Test fun aSkippedMessageLeavesItsNumbersOut() {
        sender.setSending(true, MicMode.CALL)
        hear(2)
        refuse = { true }
        hear()
        val skipped = packets.last().p()
        refuse = { false }
        hear()
        assertEquals(skipped.seq + skipped.packets.size, packets.last().p().seq)
        assertFalse(packets.last().p().segmentStart)
        assertEquals("no new format", 1, formats.size)
    }

    @Test fun soundNeverGoesBeforeItsFormat() {
        refuse = { it.message is MicrophoneMessage.Format }
        sender.setSending(true, MicMode.CALL)
        hear(2)
        assertTrue(packets.isEmpty())
        refuse = { false }
        hear()
        assertTrue(tried[tried.indexOfFirst { it.message is MicrophoneMessage.Packets } - 1].message is MicrophoneMessage.Format)
    }

    @Test fun aHoleInTheRecordingIsSilence() {
        sender.setSending(true, MicMode.CALL)
        hear(2)
        clock += 0.3
        hear()
        assertEquals("the hole's 300 ms", 3 * 4_800 + 14_400, encoders[0].heard.size)
        assertTrue(encoders[0].heard.subList(9_600, 24_000).all { it == 0f })
        clock += 5.0
        hear()
        assertEquals("a long one starts again", 2, encoders.size)
    }

    @Test fun aPhoneWithoutTheEncoderSendsNothingAndAsksOnce() {
        works = false
        var asked = 0
        val none = MicSender({ asked++; null }) { _, _, _ -> throw AssertionError("nothing to send") }
        none.setSending(true, MicMode.CALL)
        repeat(5) { none.captured(FloatArray(4_800), 1.0 + it / 10.0) }
        assertEquals(1, asked)
        none.setSending(false, MicMode.CALL)
        none.setSending(true, MicMode.CALL)
        none.captured(FloatArray(4_800), 2.0)
        assertEquals("the next time it is asked again", 2, asked)
    }
}
