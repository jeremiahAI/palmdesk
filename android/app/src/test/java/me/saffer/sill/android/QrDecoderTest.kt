package me.saffer.sill.android

import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.qrcode.QRCodeWriter
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel
import me.saffer.sill.android.ui.scan.QrDecoder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class QrDecoderTest {
    // A link as long as a real one with five addresses (about 230 bytes: version 11 at level M).
    private val link = "sill://pair?v=1&m=9MAGJQ55FET6EQ97&k=TRUJXKV7tGddJ4fdpWDw5VxaoJJ6CCrGSdJ58SYXv4M&s=XAs4dXaCYc9mS0w-czOAmQ" +
        "&n=Tom%E2%80%99s%20Mac%20mini&p=47455&a=192.168.1.20&a=100.101.102.103&a=%5Bfd7a:115c:a1e0::1234%5D&a=mac.tail1234.ts.net"

    /** A camera-sized Y plane: the code drawn at `side` px in the middle, rows padded to `stride`. */
    private fun frame(width: Int, height: Int, side: Int, stride: Int = width, dark: Boolean = false): ByteArray {
        val m = QRCodeWriter().encode(link, BarcodeFormat.QR_CODE, side, side,
            mapOf(EncodeHintType.ERROR_CORRECTION to ErrorCorrectionLevel.M, EncodeHintType.MARGIN to 4))
        val light = if (dark) 30 else 220
        val ink = if (dark) 230 else 25
        val out = ByteArray(stride * height) { 120 }
        val left = (width - m.width) / 2
        val top = (height - m.height) / 2
        for (y in 0 until m.height) for (x in 0 until m.width) {
            out[(top + y) * stride + left + x] = (if (m[x, y]) ink else light).toByte()
        }
        return out
    }

    @Test fun readsACodeInTheMiddle() {
        assertEquals(link, QrDecoder().decode(frame(1280, 720, 560), 1280, 720))
    }

    @Test fun readsPaddedRows() {
        assertEquals(link, QrDecoder().decode(frame(1280, 720, 560, stride = 1344), 1280, 720, 1344))
    }

    @Test fun readsALightOnDarkCode() {
        assertEquals(link, QrDecoder().decode(frame(1280, 720, 560, dark = true), 1280, 720))
    }

    @Test fun nothingInAnEmptyFrame() {
        assertNull(QrDecoder().decode(ByteArray(1280 * 720) { 120 }, 1280, 720))
    }
}
