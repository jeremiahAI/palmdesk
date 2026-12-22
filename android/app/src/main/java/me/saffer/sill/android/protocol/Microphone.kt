package me.saffer.sill.android.protocol

import me.saffer.sill.android.audio.AudioCodec
import me.saffer.sill.android.audio.AudioFormat
import me.saffer.sill.android.audio.AudioMessage
import me.saffer.sill.android.audio.AudioPackets
import org.json.JSONException
import org.json.JSONObject
import java.util.Base64
import java.util.UUID

// This device's microphone as Palmdesk Microphone on the Mac (kind 48; Sources/StreamProtocol/Microphone.swift).
// Device → host only, and only to a host whose window list says `microphone` 1 or more. A payload's first byte
// says what follows: type 1, JSON `MicrophoneFormat`; type 2, `AudioPackets`, kind 43's layout byte for byte;
// type 3, nothing: the microphone is off. A writer refuses what the Mac would drop rather than cutting it.
//
// Pure: unit tested on the JVM against the fixtures the Mac's own check writes.

/** Generation 1's codec and bounds. */
object MicrophoneCodec {
    /** What the window list's `microphone` says for this layout. */
    const val GENERATION = 1
    const val SAMPLE_RATE = 48_000
    const val CHANNELS = 1
    val PACKET_SIZES = listOf(480L, 512L)
    val PRIMINGS = 0L..2048L
    val COOKIE_BYTES = 1..256
    val BITRATES = 8_000L..320_000L
    val EPOCHS = 0L..65_535L
    private val makes = listOf(AudioCodec.AAC_ELD)

    /** The first of the Mac's list (best first) that this device makes; nil: send it nothing. */
    fun choose(taken: List<String>?): String? = taken?.firstOrNull { it in makes }
}

/** Type 1: this device offers its microphone, and with a codec the format of the epoch whose packets follow. */
data class MicrophoneFormat(
    val format: AudioFormat = AudioFormat(),
    /** The person just turned Mic on: this device takes over from any other. Never on a reconnect. */
    val claim: Boolean? = null,
    /** The tap that asks the Mac to change its input; the Mac's answer names it. */
    val inputRequest: UUID? = null,
    /** The offer stands, but no sound comes now: one of the reasons below. */
    val pause: String? = null,
) {
    /** `pause` as this build reads it: a reason it does not know is `UNAVAILABLE`. */
    val knownPause get() = pause?.let { if (it in PAUSES) it else UNAVAILABLE }

    val isValid: Boolean
        get() {
            val f = format
            if (f.sampleRate != null && f.sampleRate != MicrophoneCodec.SAMPLE_RATE.toLong()) return false
            if (f.channels != null && f.channels != MicrophoneCodec.CHANNELS.toLong()) return false
            if (f.framesPerPacket != null && f.framesPerPacket !in MicrophoneCodec.PACKET_SIZES) return false
            if (f.primingFrames != null && f.primingFrames !in MicrophoneCodec.PRIMINGS) return false
            if (f.bitrate != null && f.bitrate !in MicrophoneCodec.BITRATES) return false
            if (f.epoch != null && f.epoch !in MicrophoneCodec.EPOCHS) return false
            if (f.cookie != null && f.cookie.size !in MicrophoneCodec.COOKIE_BYTES) return false
            return f.codec == null || f.codec == AudioCodec.AAC_ELD && f.sampleRate != null && f.channels != null &&
                f.framesPerPacket != null && f.primingFrames != null && f.epoch != null && f.cookie != null
        }

    internal fun json(): String = JSONObject()
        .putOpt("codec", format.codec).putOpt("sampleRate", format.sampleRate).putOpt("channels", format.channels)
        .putOpt("framesPerPacket", format.framesPerPacket).putOpt("primingFrames", format.primingFrames)
        .putOpt("bitrate", format.bitrate).putOpt("epoch", format.epoch)
        .putOpt("cookie", format.cookie?.let { Base64.getEncoder().encodeToString(it) })
        .putOpt("source", format.source).putOpt("app", format.app)
        .putOpt("claim", claim).putOpt("inputRequest", inputRequest?.toString()).putOpt("pause", pause)
        .toString()

    companion object {
        /** Palmdesk is not in front. */
        const val BACKGROUND = "background"
        /** A call or another app has the microphone. */
        const val BUSY = "busy"
        /** There is no microphone to use now. */
        const val UNAVAILABLE = "unavailable"
        private val PAUSES = listOf(BACKGROUND, BUSY, UNAVAILABLE)

        fun epoch(epoch: Int, primingFrames: Int, cookie: ByteArray, bitrate: Int, framesPerPacket: Int) = MicrophoneFormat(
            AudioFormat(AudioCodec.AAC_ELD, MicrophoneCodec.SAMPLE_RATE.toLong(), MicrophoneCodec.CHANNELS.toLong(),
                framesPerPacket.toLong(), primingFrames.toLong(), bitrate.toLong(), epoch.toLong(), cookie),
        )

        /** As Swift's decoder reads it: a value of the wrong type fails the whole format. */
        internal fun parseJson(bytes: ByteArray): MicrophoneFormat? {
            val format = AudioFormat.parseJson(bytes) ?: return null
            return try {
                val o = JSONObject(String(bytes, Charsets.UTF_8))
                fun value(key: String) = if (o.isNull(key)) null else o.get(key)
                MicrophoneFormat(
                    format,
                    claim = value("claim")?.let { it as? Boolean ?: return null },
                    inputRequest = value("inputRequest")?.let { uuid(it as? String) ?: return null },
                    pause = value("pause")?.let { it as? String ?: return null },
                )
            } catch (_: JSONException) {
                null
            }
        }
    }
}

/** A UUID as Swift reads one, in either case; Java's own parser takes shortened groups too. */
internal fun uuid(text: String?): UUID? =
    if (text?.length != 36) null else try { UUID.fromString(text) } catch (_: IllegalArgumentException) { null }

sealed interface MicrophoneMessage {
    data class Format(val format: MicrophoneFormat) : MicrophoneMessage
    data class Packets(val packets: AudioPackets) : MicrophoneMessage
    data object End : MicrophoneMessage

    /** The payload, its type byte first; nil for what the Mac would drop. */
    fun serialized(): ByteArray? = when (this) {
        is Format -> if (!format.isValid) null else
            (byteArrayOf(TYPE_FORMAT) + format.json().toByteArray()).takeIf { it.size <= AudioMessage.MAX_FORMAT_PAYLOAD }
        is Packets -> if (packets.packets.size !in 1..255 || packets.packets.any { it.size > 0xFFFF }) null else
            packets.serialized().takeIf { it.size <= AudioMessage.MAX_PACKETS_PAYLOAD }
        End -> byteArrayOf(TYPE_END)
    }

    companion object {
        const val TYPE_FORMAT: Byte = 1
        const val TYPE_PACKETS: Byte = 2
        const val TYPE_END: Byte = 3

        /** Nil for a type this build does not know and for anything malformed. Never throws. */
        fun parse(payload: ByteArray): MicrophoneMessage? = when (payload.firstOrNull()) {
            TYPE_FORMAT -> if (payload.size > AudioMessage.MAX_FORMAT_PAYLOAD) null else
                MicrophoneFormat.parseJson(payload.copyOfRange(1, payload.size))?.takeIf { it.isValid }?.let { Format(it) }
            TYPE_PACKETS -> (AudioMessage.parse(payload) as? AudioMessage.Packets)?.let { Packets(it.packets) }
            TYPE_END -> if (payload.size == 1) End else null
            else -> null
        }
    }
}

/** The Mac's kind 16 `microphone` for this connection (HostSettings.swift). */
data class MicrophoneState(
    val state: String,
    /** What the Mac takes, best first. */
    val codecs: List<String>? = null,
    /** With `ANOTHER`: that device's name. */
    val device: String? = null,
    /** Palmdesk Microphone is the Mac's input for `inputRequest`; nil from a Mac that cannot switch it. */
    val defaultInput: Boolean? = null,
    val inputRequest: UUID? = null,
) {
    /** A word this build does not know reads as `OFF`. */
    val knownState get() = if (state in STATES) state else OFF
    /** An app on the Mac listens: send now. */
    val wanted get() = state == IN_USE
    val takesOffers get() = state == IDLE || state == ANOTHER || state == IN_USE

    companion object {
        const val OFF = "off"
        const val NOT_READY = "notReady"
        const val UNPAIRED = "unpaired"
        const val REFUSED = "refused"
        const val IDLE = "idle"
        const val ANOTHER = "another"
        const val IN_USE = "inUse"
        private val STATES = setOf(OFF, NOT_READY, UNPAIRED, REFUSED, IDLE, ANOTHER, IN_USE)

        fun parse(o: JSONObject?): MicrophoneState? {
            val state = o?.optStringOrNull("state") ?: return null
            return MicrophoneState(
                state, o.optJSONArray("codecs")?.let { list -> (0 until list.length()).map { list.optString(it) } },
                o.optStringOrNull("device"), o.optBooleanOrNull("defaultInput"), uuid(o.optStringOrNull("inputRequest")),
            )
        }
    }
}
