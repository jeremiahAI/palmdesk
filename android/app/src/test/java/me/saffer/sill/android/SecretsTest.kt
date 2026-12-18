package me.saffer.sill.android

import me.saffer.sill.android.clipboard.Clipboard
import me.saffer.sill.android.clipboard.ClipboardPolicy
import me.saffer.sill.android.protocol.Kind
import me.saffer.sill.android.protocol.Payloads
import me.saffer.sill.android.protocol.SecretText
import me.saffer.sill.android.protocol.SystemPrompt
import me.saffer.sill.android.protocol.Wire
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** Kinds 65 and 66 (Sources/StreamProtocol/Secrets.swift), against the shared fixtures in Tests/Fixtures/wire. */
class SecretsTest {
    private val wire: File by lazy {
        generateSequence(File(System.getProperty("user.dir")!!).absoluteFile) { it.parentFile }
            .map { File(it, "Tests/Fixtures/wire") }.first { it.isDirectory }
    }
    private fun fixture(name: String): ByteArray = File(wire, "$name.hex").readText().trim().chunked(2).map { it.toInt(16).toByte() }.toByteArray()
    private fun payloadOf(frame: ByteArray) = frame.copyOfRange(Wire.HEADER_LENGTH, frame.size)
    private val fixtureClock = 1765300000.5

    @Test fun kinds() {
        assertEquals(65, Kind.SYSTEM_PROMPT)
        assertEquals(66, Kind.SECRET_TEXT)
        assertEquals(65, fixture("system-prompt-baseline")[0].toInt())
        assertEquals(66, fixture("secret-text")[0].toInt())
    }

    @Test fun helloOptsIn() {
        assertEquals(1, JSONObject(Payloads.hello("0.7", "9", "Pixel", secrets = SystemPrompt.GENERATION)).getInt("secrets"))
        assertFalse(JSONObject(Payloads.hello("0.7", "9", "Pixel")).has("secrets"))
    }

    @Test fun readsTheFixtures() {
        assertEquals(SystemPrompt(up = false), SystemPrompt.parse(payloadOf(fixture("system-prompt-baseline"))))
        assertEquals(SystemPrompt(up = true, kind = SystemPrompt.Kind.TOUCH_ID, display = 1),
            SystemPrompt.parse(payloadOf(fixture("system-prompt-touch-id"))))
        assertEquals(SystemPrompt(up = false, result = SystemPrompt.Result.NOT_PASSWORD_FIELD),
            SystemPrompt.parse(payloadOf(fixture("system-prompt-result"))))
    }

    @Test fun aNewerKindIsOther() {
        assertEquals(SystemPrompt.Kind.OTHER, SystemPrompt.parse("""{"up":true,"kind":"smartCard"}""".toByteArray())!!.kind)
        assertEquals(SystemPrompt.Kind.PASSWORD, SystemPrompt.parse("""{"up":true,"kind":"password"}""".toByteArray())!!.kind)
        // Kind and display mean nothing once the sheet is gone; an unknown result is left out.
        assertEquals(SystemPrompt(up = false), SystemPrompt.parse("""{"up":false,"kind":"password","display":2,"result":"later"}""".toByteArray()))
        assertNull(SystemPrompt.parse("{}".toByteArray()))
        assertNull(SystemPrompt.parse("""{"up":"yes"}""".toByteArray()))
    }

    @Test fun writesTheFixtures() {
        assertArrayEquals(fixture("secret-text"),
            Wire.encode(Kind.SECRET_TEXT, SecretText.encode("correct horse".toCharArray()), timestamp = fixtureClock))
        assertArrayEquals(fixture("secret-text-no-enter"),
            Wire.encode(Kind.SECRET_TEXT, SecretText.encode("correct horse".toCharArray(), enter = false), timestamp = fixtureClock))
    }

    @Test fun escapesAndEncodesLikeJson() {
        val tricky = "q\"\\\n é€😀"
        val o = JSONObject(String(SecretText.encode(tricky.toCharArray()), Charsets.UTF_8))
        assertEquals(tricky, o.getString("text"))
        assertFalse(o.has("enter"))
        assertFalse(JSONObject(String(SecretText.encode("x".toCharArray(), enter = false), Charsets.UTF_8)).getBoolean("enter"))
    }

    @Test fun clipboardSensitive() {
        assertEquals(true, Clipboard.decode("""{"text":"pw","sensitive":true}""".toByteArray())!!.sensitive)
        assertNull(Clipboard.decode("""{"text":"pw"}""".toByteArray())!!.sensitive)
        assertNull(Clipboard.decode("""{"text":"pw","sensitive":"yes"}""".toByteArray()))
        assertTrue(JSONObject(String(ClipboardPolicy.payload("pw", sensitive = true)!!)).getBoolean("sensitive"))
        assertFalse(JSONObject(String(ClipboardPolicy.payload("pw")!!)).has("sensitive"))
    }
}
