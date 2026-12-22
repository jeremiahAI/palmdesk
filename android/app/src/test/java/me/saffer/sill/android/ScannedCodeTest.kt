package me.saffer.sill.android

import me.saffer.sill.android.crypto.Base64Url
import me.saffer.sill.android.crypto.MacId
import me.saffer.sill.android.crypto.ScannedCode
import me.saffer.sill.android.crypto.sha256
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ScannedCodeTest {
    private val macKey = sha256("MacBook Pro".toByteArray())
    private val otherKey = sha256("Studio iMac".toByteArray())
    private val secret = ByteArray(16) { (it * 11 + 5).toByte() }

    /** A link as the Mac's PairLink.url writes it. */
    private fun link(
        key: ByteArray = macKey, name: String = "MacBook%20Pro", s: ByteArray = secret, port: String = "47455",
        m: String = MacId.make(key), extra: String = "",
    ) = "sill://pair?v=1&m=$m&k=${Base64Url.encode(key)}&s=${Base64Url.encode(s)}&n=$name&p=$port$extra"

    private fun refused(outcome: ScannedCode.Outcome): String =
        (outcome as? ScannedCode.Outcome.Refused)?.message ?: throw AssertionError("expected a refusal, got $outcome")

    @Test fun aGoodCodeOnAddAMac() {
        val r = ScannedCode.read(link(extra = "&a=192.168.1.20&a=100.101.102.103")) as ScannedCode.Outcome.Pair
        assertArrayEquals(macKey, r.link.fingerprint)
        assertArrayEquals(secret, r.link.secret)
        assertEquals("MacBook Pro", r.link.name)
        assertEquals(47455, r.link.port)
        assertEquals(listOf("192.168.1.20", "100.101.102.103"), r.link.addresses)
    }

    @Test fun theMacsOwnCodeOnItsSheet() {
        // A window a device opened names no address: the device pairs at the door it asked on.
        val r = ScannedCode.read("  ${link()}\n", expectedMac = macKey.copyOf(), expectedName = "MacBook Pro")
        assertTrue(r is ScannedCode.Outcome.Pair)
    }

    @Test fun aCodeFromAnotherMacIsRefusedBeforeDialing() {
        val msg = refused(ScannedCode.read(link(key = otherKey, name = "Studio%20iMac"), macKey, "MacBook Pro"))
        assertEquals("That code is from Studio iMac. Scan the one on MacBook Pro.", msg)
        // Two Macs with one name: the words don't pretend it is the same one.
        assertEquals("That code is from another Mac. Scan the one on MacBook Pro.",
            refused(ScannedCode.read(link(key = otherKey), macKey, "MacBook Pro")))
        // Another Mac's key with a Mac ID made to match it is still another Mac.
        assertTrue(ScannedCode.read(link(key = otherKey, m = MacId.make(otherKey)), macKey, "MacBook Pro") is ScannedCode.Outcome.Refused)
    }

    @Test fun tamperedCodesAreRefused() {
        val damaged = "The pairing link is damaged."
        // The key swapped under the Mac ID: m is no longer k's Mac ID.
        assertEquals(damaged, refused(ScannedCode.read(link(m = MacId.make(macKey), key = otherKey))))
        // One character of the Mac ID changed.
        val m = MacId.make(macKey)
        assertEquals(damaged, refused(ScannedCode.read(link(m = m.dropLast(1) + if (m.last() == '0') "1" else "0"))))
        // A secret cut short, or two of them.
        assertEquals(damaged, refused(ScannedCode.read(link(s = secret.copyOf(15)))))
        assertEquals(damaged, refused(ScannedCode.read(link(extra = "&s=${Base64Url.encode(secret)}"))))
        // A key with padding or the wrong length.
        assertEquals(damaged, refused(ScannedCode.read(link().replace(Base64Url.encode(macKey), Base64Url.encode(macKey) + "="))))
        assertEquals(damaged, refused(ScannedCode.read(link().replace(Base64Url.encode(macKey), Base64Url.encode(macKey.copyOf(31))))))
        // No port, or one out of range.
        assertEquals(damaged, refused(ScannedCode.read(link(port = ""))))
        assertEquals(damaged, refused(ScannedCode.read(link(port = "70000"))))
        assertEquals(damaged, refused(ScannedCode.read(link(port = "-1"))))
    }

    @Test fun otherVersionsAndOtherCodes() {
        assertTrue(refused(ScannedCode.read(link().replace("v=1", "v=2"))).contains("newer version"))
        assertTrue(refused(ScannedCode.read(link().replace("v=1&", ""))).contains("newer version"))
        assertEquals(ScannedCode.NOT_PALMDESK, refused(ScannedCode.read("https://example.com/?v=1")))
        assertEquals(ScannedCode.NOT_PALMDESK, refused(ScannedCode.read("WIFI:T:WPA;S:Home;P:secret;;")))
        assertEquals(ScannedCode.NOT_PALMDESK, refused(ScannedCode.read("")))
        assertTrue(ScannedCode.read("sill://connect?v=1") is ScannedCode.Outcome.Refused)
    }

    @Test fun theMacsNameIsCleaned() {
        // A bidirectional override in the name never reaches the screen.
        val r = ScannedCode.read(link(name = "Mac%E2%80%AE%20mini")) as ScannedCode.Outcome.Pair
        assertEquals("Mac mini", r.link.name)
        val msg = refused(ScannedCode.read(link(key = otherKey, name = "Evil%E2%80%AE%20Mac"), macKey, "MacBook Pro"))
        assertEquals("That code is from Evil Mac. Scan the one on MacBook Pro.", msg)
    }
}
