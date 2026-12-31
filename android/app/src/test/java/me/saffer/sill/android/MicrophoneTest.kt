package me.saffer.sill.android

import me.saffer.sill.android.audio.AudioFormat
import me.saffer.sill.android.audio.AudioPackets
import me.saffer.sill.android.protocol.HostSettingsState
import me.saffer.sill.android.protocol.Kind
import me.saffer.sill.android.protocol.MicrophoneCodec
import me.saffer.sill.android.protocol.MicrophoneFormat
import me.saffer.sill.android.protocol.MicrophoneMessage
import me.saffer.sill.android.protocol.MicrophoneState
import me.saffer.sill.android.protocol.WindowList
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.util.UUID

/** Kind 48 (Sources/StreamProtocol/Microphone.swift), against the fixtures the Mac's own check writes. */
class MicrophoneTest {
    private val wire = generateSequence(File("").absoluteFile) { it.parentFile }
        .map { File(it, "Tests/Fixtures/wire") }.first { it.isDirectory }

    private fun fixture(name: String): ByteArray = File(wire, "microphone-$name.hex").readText().trim().chunked(2).map { it.toInt(16).toByte() }
        .toByteArray().also { assertEquals(Kind.MICROPHONE, it[0].toInt()) }.let { it.copyOfRange(14, it.size) }

    private val asc = byteArrayOf(0xf8.toByte(), 0xe6.toByte(), 0x20, 0)
    private val ask = UUID.fromString("3f2504e0-4f89-41d3-9a0c-0305e82c3301")

    @Test fun theMacAndThisReadAndWriteTheSame() {
        val packets = AudioPackets(3, 40, true, listOf(byteArrayOf(1, 2, 3), byteArrayOf(-1), ByteArray(85) { 7 }))
        val cases = mapOf(
            "format" to MicrophoneMessage.Format(MicrophoneFormat.epoch(3, primingFrames = 256, cookie = asc, bitrate = 128_000, framesPerPacket = 512)),
            "claim" to MicrophoneMessage.Format(MicrophoneFormat(claim = true, inputRequest = ask)),
            "pause" to MicrophoneMessage.Format(MicrophoneFormat(pause = MicrophoneFormat.BACKGROUND)),
            "packets" to MicrophoneMessage.Packets(packets),
            "end" to MicrophoneMessage.End,
        )
        for ((name, message) in cases) {
            val bytes = fixture(name)
            assertEquals(name, message, MicrophoneMessage.parse(bytes))
            val written = message.serialized()!!
            if (message is MicrophoneMessage.Format) {
                assertEquals(name, bytes[0], written[0])
                assertEquals("$name by value", json(bytes), json(written))
            } else {
                assertArrayEquals(name, bytes, written)
            }
        }
    }

    private fun json(payload: ByteArray): Map<String, String> = JSONObject(String(payload, 1, payload.size - 1)).let { o ->
        o.keys().asSequence().associateWith { key -> o.get(key).toString().let { if (key == "inputRequest") it.lowercase() else it } }
    }

    @Test fun nothingTheMacWouldDropIsWritten() {
        fun epoch(n: Int = 1, priming: Int = 0, cookie: ByteArray = asc, bitrate: Int = 64_000, frames: Int = 512) =
            MicrophoneMessage.Format(MicrophoneFormat.epoch(n, priming, cookie, bitrate, frames)).serialized()
        assertNotNull(epoch())
        assertNotNull("an offer alone", MicrophoneMessage.Format(MicrophoneFormat()).serialized())
        assertNull("frames", epoch(frames = 1024))
        assertNull("epoch", epoch(n = 65_536))
        assertNull("priming", epoch(priming = 2049))
        assertNull("no cookie", epoch(cookie = ByteArray(0)))
        assertNull("a long cookie", epoch(cookie = ByteArray(257)))
        assertNull("bitrate", epoch(bitrate = 320_001))
        assertNull("half a format", MicrophoneMessage.Format(MicrophoneFormat(AudioFormat(codec = "aac-eld"))).serialized())
        assertNull("no packets", MicrophoneMessage.Packets(AudioPackets(1, 0, true, emptyList())).serialized())
        assertNull("too many", MicrophoneMessage.Packets(AudioPackets(1, 0, true, List(256) { byteArrayOf(1) })).serialized())
        assertNull("past 16 KB", MicrophoneMessage.Packets(AudioPackets(1, 0, true, listOf(ByteArray(16_384)))).serialized())
    }

    @Test fun whatAReaderRefuses() {
        assertNull(MicrophoneMessage.parse(ByteArray(0)))
        assertNull("an unknown type", MicrophoneMessage.parse(byteArrayOf(4)))
        assertNull("an end with more", MicrophoneMessage.parse(byteArrayOf(3, 0)))
        assertNull("not JSON", MicrophoneMessage.parse(byteArrayOf(1) + "x".toByteArray()))
        assertNull("a claim that is a word", MicrophoneMessage.parse(byteArrayOf(1) + """{"claim":"yes"}""".toByteArray()))
        assertEquals("a later key", MicrophoneMessage.Format(MicrophoneFormat()), MicrophoneMessage.parse(byteArrayOf(1) + """{"later":1}""".toByteArray()))
        assertEquals("a later reason", MicrophoneFormat.UNAVAILABLE, MicrophoneFormat(pause = "later").knownPause)
    }

    @Test fun whatTheMacSays() {
        val list = """{"macName":"M","windows":[],"active":{}"""
        assertEquals(1, WindowList.parse("$list,\"microphone\":1}".toByteArray())!!.microphone)
        assertEquals(0, WindowList.parse("$list,\"microphone\":0}".toByteArray())!!.microphone)
        assertNull("an older Mac", WindowList.parse("$list}".toByteArray())!!.microphone)

        fun settings(microphone: String) = HostSettingsState.parse(("""{"settings":{"maxFPS":60,"bitrate":1,"captureScale":1,""" +
            """"prioritizeSpeed":false,"virtualDisplay":false}$microphone}""").toByteArray())!!.microphone
        assertNull("an older Mac", settings(""))
        val state = settings(""","microphone":{"state":"inUse","codecs":["aac-eld"],"defaultInput":true,"inputRequest":"3F2504E0-4F89-41D3-9A0C-0305E82C3301"}""")!!
        assertEquals(MicrophoneState(MicrophoneState.IN_USE, listOf("aac-eld"), null, true, ask), state)
        assertEquals("B", settings(""","microphone":{"state":"another","device":"B"}""")!!.device)
        val later = settings(""","microphone":{"state":"later","codecs":["aac-eld"]}""")!!
        assertEquals("a word this build does not know", MicrophoneState.OFF, later.knownState)
        assertTrue(!later.takesOffers && !later.wanted)
        assertNull("not even a state", settings(""","microphone":{}"""))
    }

    @Test fun theCodecIsTheMacsFirstThatThisMakes() {
        assertEquals("aac-eld", MicrophoneCodec.choose(listOf("later", "aac-eld")))
        assertNull(MicrophoneCodec.choose(listOf("later")))
        assertNull(MicrophoneCodec.choose(null))
    }
}
