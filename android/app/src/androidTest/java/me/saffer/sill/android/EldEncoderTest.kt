package me.saffer.sill.android

import androidx.test.ext.junit.runners.AndroidJUnit4
import me.saffer.sill.android.audio.EldConfig
import me.saffer.sill.android.audio.EldDecoder
import me.saffer.sill.android.audio.EldEncoder
import me.saffer.sill.android.audio.MicMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.Executors
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.sin
import kotlin.math.sqrt

/** This device's own encoder, read back by its decoder: the tone, its place in time and the bitrate. */
@RunWith(AndroidJUnit4::class)
class EldEncoderTest {
    @Test fun call() = roundTrip(MicMode.CALL)
    @Test fun clean() = roundTrip(MicMode.CLEAN)

    private fun roundTrip(mode: MicMode) {
        val encoder = EldEncoder.create(mode)
        assertNotNull("this device encodes AAC-ELD", encoder)
        encoder!!
        val asc = EldConfig.audioSpecificConfig(encoder.cookie)!!
        assertEquals(EldConfig.Info(39, 48_000, 1, encoder.framesPerPacket, false), EldConfig.parse(asc))

        // Two seconds of 440 Hz that begins at 0.5 s, in the recorder's 100 ms buffers.
        val start = 24_000
        val packets = (0 until 20).flatMap { b ->
            encoder.encode(FloatArray(4_800) { i -> (b * 4_800 + i).let { n -> if (n < start) 0f else (0.5 * sin(2 * PI * 440 * (n - start) / 48_000)).toFloat() } })!!
        }
        encoder.release()
        assertTrue("within four packets of all of it: ${packets.size}", packets.size in 96_000 / encoder.framesPerPacket - 4..96_000 / encoder.framesPerPacket)
        val kbps = packets.takeLast(50).sumOf { it.size } * 8 / (50.0 * encoder.framesPerPacket / 48_000) / 1000
        assertTrue("about ${mode.bitrate}: $kbps", kbps in mode.bitrate * 0.6 / 1000..mode.bitrate * 1.3 / 1000)

        val maker = Executors.newSingleThreadExecutor()
        val decoder = EldDecoder.create(EldDecoder.findDecoder()!!, asc, encoder.framesPerPacket, maker)!!
        val sound = packets.flatMap { decoder.decode(it)?.first?.asList() ?: List(encoder.framesPerPacket) { 0f } }.drop(encoder.primingFrames)
        decoder.release()
        maker.shutdown()
        val onset = sound.indexOfFirst { abs(it) > 0.1 }
        assertTrue("it begins where it did: $onset", abs(onset - start) < 100)
        val steady = sound.subList(48_000, 86_400)
        val rms = sqrt(steady.sumOf { it.toDouble() * it } / steady.size)
        assertEquals("as loud", 0.5 / sqrt(2.0), rms, 0.03)
        val crossings = steady.zipWithNext().count { (a, b) -> a < 0 && b >= 0 }
        assertEquals("440 Hz", 352.0, crossings.toDouble(), 2.0)
    }
}
