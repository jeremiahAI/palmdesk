package me.saffer.sill.android

import me.saffer.sill.android.audio.EldConfig
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test

/** The cookie the Mac's decoder takes, made from what Android's encoder gives (its bare `csd-0`). */
class EldConfigTest {
    private val asc = byteArrayOf(0xf8.toByte(), 0xe6.toByte(), 0x20, 0)

    @Test fun wrappedForTheMacAndBack() {
        val wrapped = EldConfig.esDescriptor(asc)
        // As the Mac's own decoder was proven to take it: ES_Descriptor, DecoderConfig, the config, SLConfig.
        assertEquals("031b0000000413401500000000000000000000000504f8e62000060102", wrapped.joinToString("") { "%02x".format(it) })
        assertArrayEquals(asc, EldConfig.audioSpecificConfig(wrapped))
        assertEquals(EldConfig.Info(39, 48000, 1, 512, false), EldConfig.parse(asc))
    }
}
