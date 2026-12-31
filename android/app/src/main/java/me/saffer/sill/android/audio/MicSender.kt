package me.saffer.sill.android.audio

import me.saffer.sill.android.protocol.MicrophoneFormat
import me.saffer.sill.android.protocol.MicrophoneMessage
import me.saffer.sill.android.protocol.PreRoll
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.random.Random

/** How the microphone sounds: Call takes the echo out of a conversation, Clean leaves the sound as it is. */
enum class MicMode(val bitrate: Int) { CALL(64_000), CLEAN(128_000) }

/** Mono 48 kHz in, codec packets out, in order; packet n decodes from `primingFrames` before sample n × `framesPerPacket`. */
interface MicEncoder {
    val framesPerPacket: Int
    val primingFrames: Int
    val cookie: ByteArray
    /** Null: it broke, and gives nothing more. */
    fun encode(mono: FloatArray): List<ByteArray>?
    fun release()
}

/**
 * What the phone hears on its way to the Mac (kind 48; iOSClient's MicrophoneSender). Until something on the Mac
 * listens, the last second is kept here and nothing is encoded. Then a new epoch: its format, the last 0.6 s kept,
 * and the sound as it comes. `send` takes a payload, when its first sample was heard (wall clock, seconds) and
 * whether it must go whole (the format and the first words) or may be skipped when the line is behind.
 *
 * `captured` on the recorder's thread; the rest from any.
 */
class MicSender(
    private val encoder: (MicMode) -> MicEncoder?,
    private val send: (payload: ByteArray, atWallTime: Double, kept: Boolean) -> Boolean,
) {
    private class Wanted(val mode: MicMode)
    @Volatile private var wanted: Wanted? = null

    private class Recording(val wanted: Wanted, val encoder: MicEncoder, val epoch: Int) {
        var formatSent = false
        var seq = 0L
        /** Samples given to the encoder, and each buffer's first with the time it was heard. */
        var samples = 0L
        val anchors = ArrayDeque<Pair<Long, Double>>()
        var end = Double.NaN
        fun time(sample: Long): Double =
            (anchors.lastOrNull { it.first <= sample } ?: anchors.first()).let { it.second + (sample - it.first) / RATE }
    }
    private var recording: Recording? = null
    private val before = PreRoll()
    /** The epoch before the first: any, so two launches rarely meet the Mac with the same. */
    private var epoch = Random.nextInt(0x10000)
    private var refused: Wanted? = null

    /** This phone could not make an encoder for what was asked last, or it broke. */
    val failed: Boolean get() = refused != null && refused === wanted

    fun setSending(on: Boolean, mode: MicMode) {
        if (!on) wanted = null else if (wanted?.mode != mode) wanted = Wanted(mode)
    }

    @Synchronized fun captured(mono: FloatArray, atWallTime: Double) {
        if (mono.isEmpty() || !atWallTime.isFinite()) return
        val want = wanted
        if (recording?.wanted !== want) end()
        val going = recording
        if (going != null && going.formatSent && !(atWallTime - going.end in -SLIP..LONGEST_HOLE)) end()
        if (want == null) return before.push(mono, atWallTime)

        val r = recording ?: start(want) ?: return before.push(mono, atWallTime)
        if (!r.formatSent) {
            val format = MicrophoneFormat.epoch(r.epoch, r.encoder.primingFrames, r.encoder.cookie, want.mode.bitrate, r.encoder.framesPerPacket)
            val payload = MicrophoneMessage.Format(format).serialized()
            // Sound the Mac cannot read yet waits with the rest.
            if (payload == null || !send(payload, atWallTime, true)) return before.push(mono, atWallTime)
            r.formatSent = true
            before.drain()?.let { hear(r, it.samples, it.at, kept = true) }
        }
        val hole = atWallTime - r.end
        if (hole > SLIP) hear(r, FloatArray((hole * RATE).roundToInt()), r.end, kept = false)
        if (recording !== r) return
        hear(r, mono, atWallTime, kept = false)
    }

    @Synchronized fun stop() {
        wanted = null
        end()
        before.clear()
    }

    private fun start(want: Wanted): Recording? {
        if (refused === want) return null
        val made = encoder(want.mode)
        if (made == null) { refused = want; return null }
        epoch = (epoch + 1) and 0xFFFF
        return Recording(want, made, epoch).also { recording = it }
    }

    private fun end() {
        recording?.encoder?.release()
        recording = null
    }

    private fun hear(r: Recording, mono: FloatArray, at: Double, kept: Boolean) {
        r.anchors.addLast(r.samples to at)
        r.samples += mono.size
        r.end = at + mono.size / RATE
        val encoded = r.encoder.encode(mono)
        if (encoded == null) { refused = r.wanted; return end() }
        for (packets in encoded.chunked(MAX_PACKETS)) {
            val stamp = r.time(r.seq * r.encoder.framesPerPacket - r.encoder.primingFrames)
            val message = AudioPackets(epoch = r.epoch, seq = r.seq, segmentStart = r.seq == 0L, packets = packets)
            r.seq += packets.size
            MicrophoneMessage.Packets(message).serialized()?.let { send(it, stamp, kept) }
        }
        val next = r.seq * r.encoder.framesPerPacket - r.encoder.primingFrames
        while (r.anchors.size > 1 && r.anchors[1].first <= next) r.anchors.removeFirst()
    }

    private companion object {
        const val RATE = 48_000.0
        const val MAX_PACKETS = 40
        /** A buffer this far from where the last one ended still follows it: the recorder's clock is not exact. */
        const val SLIP = 0.03
        /** A longer hole than this in the recording begins another. */
        const val LONGEST_HOLE = 1.0
    }
}
