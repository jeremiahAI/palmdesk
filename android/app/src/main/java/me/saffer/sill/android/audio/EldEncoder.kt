package me.saffer.sill.android.audio

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.util.Log
import java.nio.ByteOrder
import kotlin.math.roundToInt

/**
 * The microphone's sound as AAC-ELD: 48 kHz mono, no SBR, with the platform's own encoder (Fraunhofer's FDK, on
 * every Android 10+) in its synchronous mode. Not one thread's, but one at a time.
 *
 * The cookie is known only once the encoder has worked, so `create` gives it one packet of silence and drops what
 * comes out: what follows is as if the recording began there.
 */
internal class EldEncoder private constructor(private val codec: MediaCodec) : MicEncoder {
    override val framesPerPacket = FRAMES
    override val primingFrames = PRIMING
    override var cookie = ByteArray(0)
        private set
    private val info = MediaCodec.BufferInfo()
    private var fed = 0L
    private var made = 0L
    private var broken = false

    override fun encode(mono: FloatArray): List<ByteArray> {
        if (broken) return emptyList()
        return try { run(mono, OUTPUT_WAIT_NS) } catch (e: Exception) {
            Log.w(TAG, "mic: encoding failed: $e")
            broken = true
            emptyList()
        }
    }

    private fun run(mono: FloatArray, waitNs: Long): List<ByteArray> {
        val out = ArrayList<ByteArray>()
        var at = 0
        val deadline = System.nanoTime() + waitNs
        while (at < mono.size) {
            val index = codec.dequeueInputBuffer(1_000)
            if (index < 0) {
                drain(out, 1_000)
                check(System.nanoTime() < deadline + STUCK_NS) { "the encoder takes nothing" }
                continue
            }
            val buffer = codec.getInputBuffer(index)!!.apply { clear() }.order(ByteOrder.nativeOrder())
            val n = minOf(mono.size - at, buffer.remaining() / 2, FRAMES)
            for (i in at until at + n) buffer.putShort((mono[i] * 32_767f).roundToInt().coerceIn(-32_768, 32_767).toShort())
            codec.queueInputBuffer(index, 0, n * 2, fed * 1_000_000 / 48_000, 0)
            at += n
            fed += n
            drain(out, 0)
        }
        while (made < fed / FRAMES && System.nanoTime() < deadline) drain(out, 1_000)
        return out
    }

    private fun drain(out: MutableList<ByteArray>, firstWaitUs: Long) {
        var wait = firstWaitUs
        while (true) {
            val index = codec.dequeueOutputBuffer(info, wait)
            wait = 0
            when {
                index == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED ->
                    codec.outputFormat.getByteBuffer("csd-0")?.let { b -> config(ByteArray(b.remaining()).also(b::get)) }
                index < 0 -> return
                else -> {
                    val b = codec.getOutputBuffer(index)!!
                    b.position(info.offset)
                    val bytes = ByteArray(info.size).also(b::get)
                    codec.releaseOutputBuffer(index, false)
                    if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) config(bytes)
                    else if (bytes.isNotEmpty()) { out += bytes; made++ }
                }
            }
        }
    }

    private fun config(asc: ByteArray) {
        if (EldConfig.parse(asc) == EldConfig.Info(EldConfig.AOT_ELD, 48_000, 1, FRAMES, false)) cookie = EldConfig.esDescriptor(asc)
    }

    override fun release() {
        broken = true
        runCatching { codec.stop() }
        runCatching { codec.release() }
    }

    companion object {
        private const val TAG = "Palmdesk"
        private const val FRAMES = 512
        /** ELD's own delay without SBR: half a packet. */
        private const val PRIMING = 256
        private const val OUTPUT_WAIT_NS = 10_000_000L
        private const val START_WAIT_NS = 300_000_000L
        private const val STUCK_NS = 200_000_000L
        private const val FDK = "c2.android.aac.encoder"

        /** A working encoder, or nil when this device has none that makes AAC-ELD. Blocking (some ms). */
        fun create(mode: MicMode): EldEncoder? = encoders().firstNotNullOfOrNull { make(it, mode) }

        private fun encoders(): List<String> = runCatching {
            MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.filter { info ->
                info.isEncoder && !info.isAlias && info.supportedTypes.any { it.equals(MediaFormat.MIMETYPE_AUDIO_AAC, ignoreCase = true) }
            }.map { it.name }.sortedByDescending { it == FDK }
        }.getOrDefault(emptyList())

        private fun make(name: String, mode: MicMode): EldEncoder? {
            var codec: MediaCodec? = null
            return try {
                codec = MediaCodec.createByCodecName(name)
                val format = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, 48_000, 1)
                format.setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectELD)
                format.setInteger(MediaFormat.KEY_AAC_SBR_MODE, 0)
                format.setInteger(MediaFormat.KEY_BIT_RATE, mode.bitrate)
                format.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 4_096)
                codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                codec.start()
                val encoder = EldEncoder(codec)
                val first = encoder.run(FloatArray(FRAMES), START_WAIT_NS)
                check(first.size == 1 && encoder.cookie.isNotEmpty()) { "${first.size} packets of one, cookie ${encoder.cookie.size}" }
                encoder
            } catch (e: Exception) {
                Log.w(TAG, "mic: $name does not make AAC-ELD: $e")
                runCatching { codec?.release() }
                null
            }
        }
    }
}
