package me.saffer.sill.android.clipboard

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ImageDecoder
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer

/**
 * ClipboardImage's codec on Android: ImageDecoder, which applies the source's orientation (EXIF for
 * JPEG and HEIF) as it decodes, so what is written is upright; Bitmap.compress writes PNG and JPEG.
 * Any thread, never the main one for a big image.
 */
object BitmapCodec : ClipboardImage.Codec {
    private class Header(val width: Int, val height: Int, val mime: String?)

    private fun header(data: ByteArray): Header? {
        var out: Header? = null
        // Decoding the header alone: the listener throws to stop before any pixel (however the decoder wraps it).
        try {
            ImageDecoder.decodeDrawable(ImageDecoder.createSource(ByteBuffer.wrap(data))) { _, info, _ ->
                out = Header(info.size.width, info.size.height, info.mimeType)
                throw HeaderRead()
            }
        } catch (ignored: Exception) { }
        return out
    }

    private class HeaderRead : RuntimeException()

    override fun size(data: ByteArray): Pair<Int, Int>? = header(data)?.let { it.width to it.height }

    override fun mime(data: ByteArray): String? = header(data)?.mime

    private fun decode(data: ByteArray, longerSide: Int): Bitmap? = runCatching {
        ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(data))) { decoder, info, _ ->
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            val w = info.size.width; val h = info.size.height
            val longer = maxOf(w, h)
            if (longerSide in 1 until longer) {
                val scale = longerSide.toDouble() / longer
                decoder.setTargetSize(maxOf(1, (w * scale).toInt()), maxOf(1, (h * scale).toInt()))
            }
        }
    }.getOrNull()

    override fun png(data: ByteArray, longerSide: Int): ByteArray? {
        val bmp = decode(data, longerSide) ?: return null
        return try { compress(bmp, Bitmap.CompressFormat.PNG, 100) } finally { bmp.recycle() }
    }

    override fun jpeg(data: ByteArray, longerSide: Int, quality: Double): ByteArray? {
        val bmp = decode(data, longerSide) ?: return null
        // A JPEG has no transparency: drawn on white, or its transparent areas come out black.
        val flat = if (bmp.hasAlpha()) {
            Bitmap.createBitmap(bmp.width, bmp.height, Bitmap.Config.ARGB_8888).also { c ->
                Canvas(c).apply { drawColor(Color.WHITE); drawBitmap(bmp, 0f, 0f, null) }
            }
        } else bmp
        return try {
            compress(flat, Bitmap.CompressFormat.JPEG, (quality * 100).toInt().coerceIn(0, 100))
        } finally {
            if (flat !== bmp) flat.recycle()
            bmp.recycle()
        }
    }

    private fun compress(bmp: Bitmap, format: Bitmap.CompressFormat, quality: Int): ByteArray? {
        val out = ByteArrayOutputStream()
        return if (bmp.compress(format, quality, out)) out.toByteArray() else null
    }
}
