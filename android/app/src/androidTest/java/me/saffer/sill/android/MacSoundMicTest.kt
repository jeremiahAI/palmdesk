package me.saffer.sill.android

import android.app.Activity
import android.media.AudioAttributes
import android.media.AudioManager
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import me.saffer.sill.android.audio.AudioPackets
import me.saffer.sill.android.audio.EldEncoder
import me.saffer.sill.android.audio.MacSound
import me.saffer.sill.android.audio.MicMode
import me.saffer.sill.android.audio.MicRoute
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeFalse
import org.junit.Test
import org.junit.runner.RunWith
import java.util.Base64
import kotlin.concurrent.thread
import kotlin.math.PI
import kotlin.math.sin

/**
 * The Mac's sound on a real phone while the microphone goes on and off: which output it plays on, and that the
 * phone is left as it was. Quiet: the tone is 50 dB down. Not with headphones on, nor in a call.
 */
@RunWith(AndroidJUnit4::class)
class MacSoundMicTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val audio = context.getSystemService(AudioManager::class.java)
    private val sound = MacSound(context)
    @Volatile private var playing = true

    @After fun away() { playing = false; sound.setMic(null); Thread.sleep(200); sound.release() }

    /** What the Mac would send, as it would. */
    private fun play() = thread {
        val encoder = EldEncoder.create(MicMode.CLEAN)!!
        val format = JSONObject().put("codec", "aac-eld").put("sampleRate", 48_000).put("channels", 2).put("framesPerPacket", 512)
            .put("primingFrames", encoder.primingFrames).put("epoch", 7).put("cookie", Base64.getEncoder().encodeToString(encoder.cookie))
        sound.onMessage(byteArrayOf(1) + format.toString().toByteArray(), System.currentTimeMillis() / 1e3)
        val from = System.nanoTime()
        var n = 0L
        var seq = 0L
        while (playing) {
            val packets = encoder.encode(FloatArray(512) { i -> (0.003 * sin(2 * PI * 440 * (n + i) / 48_000)).toFloat() })!!
            n += 512
            for (p in packets) {
                sound.onMessage(AudioPackets(7, seq, seq == 0L, listOf(p)).serialized(), System.currentTimeMillis() / 1e3)
                seq++
            }
            Thread.sleep(maxOf(0, (from + n * 1_000_000_000L / 48_000 - System.nanoTime()) / 1_000_000))
        }
        encoder.release()
    }

    private fun usages() = audio.activePlaybackConfigurations.map { it.audioAttributes.usage }
        .filter { it == AudioAttributes.USAGE_MEDIA || it == AudioAttributes.USAGE_VOICE_COMMUNICATION }
    private fun settles(what: String, expected: Any?, read: () -> Any?) {
        val until = System.nanoTime() + 4_000_000_000L
        while (read() != expected && System.nanoTime() < until) Thread.sleep(20)
        assertEquals(what, expected, read())
    }

    @Test fun onAndOffFiveTimesInEachMode() {
        assumeFalse(MicRoute.headphones(audio.getDevices(AudioManager.GET_DEVICES_OUTPUTS).map { it.type }))
        settles("nothing else plays", emptyList<Int>(), ::usages)
        val before = audio.mode to audio.communicationDevice?.type
        InstrumentationRegistry.getInstrumentation().startActivitySync(
            android.content.Intent(context, MainActivity::class.java).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK)).let { screen: Activity ->
            play()
            settles("it plays", listOf(AudioAttributes.USAGE_MEDIA), ::usages)
            for (round in 1..5) {
                sound.setMic(MicMode.CALL)
                settles("$round: in a call", listOf(AudioAttributes.USAGE_VOICE_COMMUNICATION), ::usages)
                assertEquals(AudioManager.MODE_IN_COMMUNICATION, audio.mode)
                assertEquals("the loudspeaker", android.media.AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, audio.communicationDevice?.type)
                sound.setMic(null)
                settles("$round: back after a call", listOf(AudioAttributes.USAGE_MEDIA), ::usages)
                settles("$round: the phone as it was", before) { audio.mode to audio.communicationDevice?.type }
                sound.setMic(MicMode.CLEAN)
                settles("$round: Clean is silent on the speaker", emptyList<Int>(), ::usages)
                sound.setMic(null)
                settles("$round: back after Clean", listOf(AudioAttributes.USAGE_MEDIA), ::usages)
            }
            sound.setMic(MicMode.CALL)
            settles("in a call", AudioManager.MODE_IN_COMMUNICATION) { audio.mode }
            sound.setMic(MicMode.CLEAN)
            settles("from Call to Clean", before) { audio.mode to audio.communicationDevice?.type }
            settles("silent", emptyList<Int>(), ::usages)
            screen.finish()
        }
    }
}
