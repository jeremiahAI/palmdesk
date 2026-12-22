package me.saffer.sill.android

import me.saffer.sill.android.clipboard.Clipboard
import me.saffer.sill.android.clipboard.ClipboardImage
import me.saffer.sill.android.clipboard.ClipboardPolicy
import me.saffer.sill.android.clipboard.ClipboardPolicy.DeviceSend
import me.saffer.sill.android.clipboard.ClipboardPolicy.Subscription
import me.saffer.sill.android.protocol.Kind
import me.saffer.sill.android.protocol.Wire
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/** The clipboard's images (generation 2): ClipboardPolicy.swift's and ClipboardImage.swift's rules. */
class ClipboardImageTest {
    private val P = ClipboardPolicy
    private val pngHead = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A)
    private fun png(size: Int) = ByteArray(size).also { pngHead.copyInto(it) }
    private fun jpeg(size: Int) = ByteArray(size).also { it[0] = 0xFF.toByte(); it[1] = 0xD8.toByte(); it[2] = 0xFF.toByte() }
    private fun s(b: ByteArray) = String(b, Charsets.UTF_8)

    @Test fun subscriptions() {
        assertEquals("{}", s(P.subscription(images = false)))
        assertEquals("""{"accepts":2}""", s(P.subscription(images = true)))
        assertEquals(2, Clipboard.decode(P.subscription(true))?.accepts)
        assertNull(Clipboard.decode(P.subscription(false))?.accepts)
        // A host of generation 1 reads it as a subscription.
        assertEquals(ClipboardPolicy.FromDevice.Subscribe, P.fromDevice(P.subscription(true)))
    }

    @Test fun subscribesAgainWhenIncludeImagesMoves() {
        assertEquals(Subscription.SUBSCRIBE to true, P.deviceSubscription(2, true, false, imagesOn = true))
        assertEquals(Subscription.NONE to true, P.deviceSubscription(2, true, true, imagesOn = true, subscribedImages = true))
        assertEquals(Subscription.SUBSCRIBE to true, P.deviceSubscription(2, true, true, imagesOn = false, subscribedImages = true))
        assertEquals(Subscription.SUBSCRIBE to true, P.deviceSubscription(1, true, true, imagesOn = true, subscribedImages = false))
        assertEquals(Subscription.STOP to false, P.deviceSubscription(2, false, true, imagesOn = true, subscribedImages = true))
        assertEquals(Subscription.NONE to false, P.deviceSubscription(null, true, true, imagesOn = true, subscribedImages = true))
    }

    @Test fun imageTypes() {
        assertEquals(Clipboard.Companion.ImageType.PNG, Clipboard.imageType(png(10)))
        assertEquals(Clipboard.Companion.ImageType.JPEG, Clipboard.imageType(jpeg(10)))
        assertNull(Clipboard.imageType(byteArrayOf(0x47, 0x49, 0x46, 0x38)))
        assertNull(Clipboard.imageType(ByteArray(0)))
    }

    @Test fun imagePayloadIsStandardBase64() {
        val img = jpeg(300)
        val data = P.payload(image = img)!!
        val o = JSONObject(s(data))
        assertEquals(java.util.Base64.getEncoder().encodeToString(img), o.getString("image"))
        assertArrayEquals(img, Clipboard.decode(data)?.image)
        assertNull(P.payload(image = ByteArray(10)))
        assertNull(P.payload(image = png(Clipboard.MAX_IMAGE_BYTES + 1)))
        assertTrue(P.payload(image = png(Clipboard.MAX_IMAGE_BYTES))!!.size <= P.MAX_CLIPBOARD_PAYLOAD)
    }

    @Test fun deviceWritesImageOnlyWithBothSwitchesFromAnImageHost() {
        val clip = Clipboard(image = png(100))
        assertArrayEquals(clip.image, P.deviceWritesImage(clip, switchOn = true, imagesOn = true, hostClipboard = 2))
        assertNull(P.deviceWritesImage(clip, switchOn = false, imagesOn = true, hostClipboard = 2))
        assertNull(P.deviceWritesImage(clip, switchOn = true, imagesOn = false, hostClipboard = 2))
        assertNull(P.deviceWritesImage(clip, switchOn = true, imagesOn = true, hostClipboard = 1))
        assertNull(P.deviceWritesImage(Clipboard(image = ByteArray(9)), true, true, 2))
        assertNull(P.deviceWritesImage(Clipboard(text = "x"), true, true, 2))
    }

    @Test fun deviceSendsImageWithinItsCap() {
        val home = png(P.AWAY_IMAGE_BYTES + 1)
        assertTrue(P.deviceSendsImage(home, true, 2, true, true, away = false) is DeviceSend.Send)
        assertEquals(DeviceSend.TooLong, P.deviceSendsImage(home, true, 2, true, true, away = true))
        assertEquals(DeviceSend.Nothing, P.deviceSendsImage(home, true, 1, true, true, away = false))
        assertEquals(DeviceSend.Nothing, P.deviceSendsImage(home, true, 2, true, false, away = false))
        assertEquals(DeviceSend.Nothing, P.deviceSendsImage(home, false, 2, true, true, away = false))
        assertEquals(DeviceSend.TooLong, P.deviceSendsImage(ByteArray(10), true, 2, true, true, away = false))
        assertEquals(8 shl 20, P.imageCap(false)); assertEquals(2 shl 20, P.imageCap(true))
    }

    @Test fun chipOffersAnImageOnlyWhenImagesGo() {
        assertTrue(P.offersChip(true, 2, true, false, 5, null, hasImages = true, imagesOn = true))
        assertFalse(P.offersChip(true, 2, true, false, 5, null, hasImages = true, imagesOn = false))
        assertFalse(P.offersChip(true, 1, true, false, 5, null, hasImages = true, imagesOn = true))
        assertFalse(P.offersChip(true, 2, true, false, 5, 5, hasImages = true, imagesOn = true))
    }

    @Test fun receiptWaitsForTheBytes() {
        assertEquals(4.0, P.receiptWait(null), 1e-9)
        assertEquals(4.0 + 1.0, P.receiptWait(100, 250_000), 1e-9)
        assertTrue(P.showsSending(256 * 1024 + 1)); assertFalse(P.showsSending(256 * 1024))
    }

    @Test fun deviceTakesBigClipboardsFromTheHost() {
        assertEquals(12 shl 20, Wire.maxHostPayload(Kind.CLIPBOARD))
        assertEquals(4 shl 20, Wire.maxHostPayload(Kind.FILE_TRANSFER))
        assertEquals(32 shl 20, Wire.maxHostPayload(Kind.FRAME))
    }

    @Test fun pasteIsEnabledForAPictureOnceTheMacTakesThem() {
        fun paste(text: Boolean = false, image: Boolean = false, on: Boolean = true, host: Boolean = true) =
            ClipboardPolicy.pasteEnabled(text, image, on, host)
        assertTrue(paste(text = true, on = false, host = false))
        assertTrue(paste(image = true))
        assertFalse(paste(image = true, host = false))
        assertFalse(paste(image = true, on = false))
        assertFalse(paste())
    }

    @Test fun aNewerCopyOvertakesAPictureStillBeingKept() {
        val arrivals = ClipboardPolicy.Arrivals()
        val picture = arrivals.came()
        assertTrue(arrivals.isNewest(picture))
        val text = arrivals.came()
        assertFalse(arrivals.isNewest(picture)); assertTrue(arrivals.isNewest(text))
    }

    @Test fun acceptsMustBeANumber() {
        assertNull(Clipboard.decode("""{"accepts":"2"}""".toByteArray()))
        assertEquals(Clipboard(text = "a", accepts = 2), Clipboard.decode("""{"text":"a","accepts":2}""".toByteArray()))
    }

    // MARK: ClipboardImage.fitted

    /** A codec whose encodings are as big as their pixels say: `bytesPerPixel` each, and it records its calls. */
    private class FakeCodec(val w: Int, val h: Int, val mime: String?, val pngPerPixel: Double, val jpegPerPixel: Double) : ClipboardImage.Codec {
        val calls = mutableListOf<String>()
        override fun size(data: ByteArray) = if (w > 0) w to h else null
        override fun mime(data: ByteArray) = mime
        private fun pixels(side: Int): Double { val scale = minOf(1.0, side.toDouble() / maxOf(w, h)); return w * scale * h * scale }
        override fun png(data: ByteArray, longerSide: Int): ByteArray { calls += "png $longerSide"; return png((pixels(longerSide) * pngPerPixel).toInt()) }
        override fun jpeg(data: ByteArray, longerSide: Int, quality: Double): ByteArray {
            calls += "jpeg $longerSide"; return jpeg((pixels(longerSide) * jpegPerPixel).toInt().coerceAtLeast(3))
        }
        private fun png(n: Int) = ByteArray(n.coerceAtLeast(8)).also { byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A).copyInto(it) }
        private fun jpeg(n: Int) = ByteArray(n).also { it[0] = 0xFF.toByte(); it[1] = 0xD8.toByte(); it[2] = 0xFF.toByte() }
    }

    @Test fun aPngOrJpegWithinTheCapGoesAsItIs() {
        val codec = FakeCodec(10, 10, "image/png", 1.0, 1.0)
        val img = png(1000)
        assertSame(img, ClipboardImage.fitted(img, 1000, codec))
        assertTrue(codec.calls.isEmpty())
    }

    @Test fun aScreenshotIsPngWhenThatFits() {
        val codec = FakeCodec(100, 50, "image/webp", 0.5, 0.1)
        val out = ClipboardImage.fitted(ByteArray(9000), 4000, codec)!!
        assertEquals(Clipboard.Companion.ImageType.PNG, Clipboard.imageType(out))
        assertEquals(listOf("png 100"), codec.calls)
    }

    @Test fun aPhotographIsJpegNeverPng() {
        val codec = FakeCodec(100, 50, "image/heic", 0.5, 0.1)
        val out = ClipboardImage.fitted(ByteArray(9000), 4000, codec)!!
        assertEquals(Clipboard.Companion.ImageType.JPEG, Clipboard.imageType(out))
        assertEquals(listOf("jpeg 100"), codec.calls)
    }

    @Test fun aPngOverTheCapIsNotPngAgain() {
        val codec = FakeCodec(100, 100, "image/png", 0.5, 0.1)
        val out = ClipboardImage.fitted(png(20_000), 2000, codec)!!
        assertEquals(Clipboard.Companion.ImageType.JPEG, Clipboard.imageType(out))
        assertEquals("jpeg 100", codec.calls.first())
    }

    @Test fun tooBigIsScaledDownByTheSquareRootAndATenth() {
        val codec = FakeCodec(4000, 3000, "image/jpeg", 3.0, 1.0)
        val max = 1_000_000
        val out = ClipboardImage.fitted(jpeg(max + 1), max, codec)!!
        assertTrue(out.size <= max)
        // 12 MP at 1 byte a pixel: the first try is 12 MB; the side shrinks by max(0.5, sqrt(1/12)·0.9).
        assertEquals("jpeg 4000", codec.calls[0])
        assertEquals("jpeg 2000", codec.calls[1])
        assertEquals("jpeg 1039", codec.calls[2])
        assertEquals(3, codec.calls.size)
    }

    @Test fun noMemoryForThePixelsIsNil() {
        val codec = object : ClipboardImage.Codec {
            override fun size(data: ByteArray) = 20_000 to 10_000
            override fun mime(data: ByteArray): String? = "image/webp"
            override fun png(data: ByteArray, longerSide: Int): ByteArray? = throw OutOfMemoryError()
            override fun jpeg(data: ByteArray, longerSide: Int, quality: Double): ByteArray? = throw OutOfMemoryError()
        }
        assertNull(ClipboardImage.fitted(ByteArray(100), 1000, codec))
    }

    @Test fun nothingFitsOrNothingReads() {
        assertNull(ClipboardImage.fitted(ByteArray(100), 50, FakeCodec(0, 0, null, 1.0, 1.0)))
        // Never under 16 pixels: a codec whose JPEG never gets small enough.
        val stubborn = object : ClipboardImage.Codec {
            var tries = 0
            override fun size(data: ByteArray) = 1000 to 1000
            override fun mime(data: ByteArray) = "image/jpeg"
            override fun png(data: ByteArray, longerSide: Int): ByteArray? = null
            override fun jpeg(data: ByteArray, longerSide: Int, quality: Double): ByteArray { tries++; return ByteArray(10_000).also { it[0] = 0xFF.toByte() } }
        }
        assertNull(ClipboardImage.fitted(ByteArray(20_000), 100, stubborn))
        assertTrue(stubborn.tries <= ClipboardImage.TRIES)
    }
}
