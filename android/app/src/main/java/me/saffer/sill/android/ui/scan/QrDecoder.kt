package me.saffer.sill.android.ui.scan

import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader

/**
 * QR codes from a camera frame's luminance (the Y plane CameraX hands ImageAnalysis), with ZXing's
 * core reader: no Google Play services, no network. Plain JVM code, so the unit tests feed it
 * frames ZXing itself drew.
 */
class QrDecoder {
    private val reader = QRCodeReader()
    private val hints = mapOf(
        DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE),
        DecodeHintType.TRY_HARDER to true,
        DecodeHintType.CHARACTER_SET to "UTF-8",
    )

    /**
     * The text of a QR code in the middle of the frame, or null. `luma`: `rowStride` bytes a row,
     * `height` rows, the first `width` of each used. Only the centred square the viewfinder marks
     * (plus a margin) is searched, so a code elsewhere on the screen behind is not picked up first.
     * A dark-on-light code is tried, then the inverse (a Mac in dark mode can draw one).
     */
    fun decode(luma: ByteArray, width: Int, height: Int, rowStride: Int = width): String? {
        val side = (minOf(width, height) * 0.85).toInt()
        val left = (width - side) / 2
        val top = (height - side) / 2
        val source = PlanarYUVLuminanceSource(luma, rowStride, height, left, top, side, side, false)
        return attempt(BinaryBitmap(HybridBinarizer(source))) ?: attempt(BinaryBitmap(HybridBinarizer(source.invert())))
    }

    private fun attempt(bitmap: BinaryBitmap): String? = try {
        reader.decode(bitmap, hints).text
    } catch (_: ReaderException) {
        null
    } finally {
        reader.reset()
    }
}
