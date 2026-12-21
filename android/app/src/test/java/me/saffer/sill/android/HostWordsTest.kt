package me.saffer.sill.android

import me.saffer.sill.android.crypto.MacId
import me.saffer.sill.android.net.HomeMac
import me.saffer.sill.android.net.HomeRecord
import me.saffer.sill.android.net.SavedMac
import me.saffer.sill.android.protocol.HostWords
import me.saffer.sill.android.protocol.MacInfo
import org.junit.Assert.*
import org.junit.Test

class HostWordsTest {
    @Test fun wordsUseNameThenOS() {
        assertEquals("Mac", HostWords.kind("macos"))
        assertEquals("PC", HostWords.kind("windows"))
        assertEquals("computer", HostWords.kind(null))
        assertEquals("computer", HostWords.kind("future"))
        assertEquals("Mac", HostWords.displayName(null, HostWords.effectiveOS(null)))
        assertEquals("Computer", HostWords.displayName("", null))
        assertEquals("the PC", HostWords.the(null, "windows"))
        assertEquals("your computer", HostWords.your(null, null))
        assertEquals("this Mac", HostWords.thisHost(null, "macos"))
        assertEquals("Studio", HostWords.the("Studio", "windows"))
        assertEquals("studio", HostWords.subject("studio", "windows"))
    }

    @Test fun txtReadsOSAlongsideDoorAndTag() {
        val attrs = mapOf("p" to "0".toByteArray(), "r" to "tag".toByteArray())
        val old = HomeRecord.parse(attrs)
        assertEquals(HomeMac.Door.OPEN, old.door)
        assertEquals("tag", old.tag)
        assertNull(old.os)
        assertEquals("windows", HomeRecord.parse(attrs + ("os" to "windows".toByteArray())).os)
        assertEquals("macos", HomeRecord.parse(attrs + ("os" to "macos".toByteArray())).os)
    }

    @Test fun signedInfoReadsOSAndUsesLegacyDefault() {
        val old = MacInfo.parse("""{"macID":"id"}""".toByteArray())!!
        assertNull(old.os)
        assertEquals("Mac", old.name)
        val pc = MacInfo.parse("""{"macID":"id","os":"windows","name":""}""".toByteArray())!!
        assertEquals("windows", pc.os)
        assertEquals("PC", pc.name)
        val named = MacInfo.parse("""{"macID":"id","os":"windows","name":"Studio"}""".toByteArray())!!
        assertEquals("Studio", named.name)
    }

    @Test fun savedOSRoundTripsAndOldRecordsStillLoad() {
        val mac = SavedMac(MacId.make(ByteArray(32)), ByteArray(32), "Studio", null, 7455,
            emptyList(), emptyList(), 0.0, null, 0.0, null)
        val old = mac.toJson()
        assertFalse(old.has("os"))
        assertEquals(mac, SavedMac.fromJson(old))
        assertEquals("macos", SavedMac.fromJson(old)!!.effectiveOS)
        val pc = mac.copy(os = "windows")
        assertEquals(pc, SavedMac.fromJson(pc.toJson()))
        assertEquals("windows", SavedMac.fromJson(pc.toJson())!!.effectiveOS)
        assertEquals("PC", SavedMac.fromJson(pc.toJson().apply { remove("name") })!!.name)
    }
}
