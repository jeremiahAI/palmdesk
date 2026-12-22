package me.saffer.sill.android.clipboard

import kotlin.math.sqrt

/**
 * An image as the clipboard sends it (generation 2; Sources/StreamProtocol/ClipboardImage.swift): a PNG
 * or JPEG within the cap as it is, anything else the codec reads (HEIC, WebP, GIF) or anything bigger
 * re-encoded to fit (`Clipboard.MAX_IMAGE_BYTES` at home, `ClipboardPolicy.AWAY_IMAGE_BYTES` away).
 *
 * - Upright: every re-encoding is drawn with the source's orientation applied (the codec's job), since
 *   what it writes carries no orientation tag. A PNG or JPEG that goes as it is keeps its tag.
 * - Photographs (JPEG, HEIC, HEIF) are re-encoded as JPEG at 0.85; anything else as PNG when that fits,
 *   else as JPEG. A PNG over the cap is not encoded as PNG again.
 * - A JPEG of an image with transparency is drawn on white first (the codec's job).
 * - Too big at full size: scaled down, its longer side shrunk by the square root of how far over the cap
 *   it came, with a tenth more, and by half at most each time; at most 8 tries, never under 16 pixels.
 *
 * Pure: the decoding and encoding are the codec's (Android's Bitmap in ClipboardSync; a fake in the tests).
 */
object ClipboardImage {
    /** Reads and writes images; every method may fail with nil. */
    interface Codec {
        /** The source's pixel size, upright, or nil when it cannot be read. */
        fun size(data: ByteArray): Pair<Int, Int>?
        /** The source's MIME type as the codec reads it ("image/jpeg", "image/heic", "image/png"…), nil if unknown. */
        fun mime(data: ByteArray): String?
        /** The source upright, its longer side at most `longerSide`, as PNG. */
        fun png(data: ByteArray, longerSide: Int): ByteArray?
        /** The source upright, its longer side at most `longerSide`, on white, as JPEG at `quality` (0–1). */
        fun jpeg(data: ByteArray, longerSide: Int, quality: Double): ByteArray?
    }

    const val QUALITY = 0.85
    const val TRIES = 8
    const val MIN_SIDE = 16

    /**
     * `data` ready to send within `max` bytes, as above; nil when the codec cannot read it, nothing fits, or the
     * device has no memory for its pixels (a 200-megapixel picture takes 800 MB).
     */
    fun fitted(data: ByteArray, max: Int = Clipboard.MAX_IMAGE_BYTES, codec: Codec): ByteArray? =
        try { fit(data, max, codec) } catch (e: OutOfMemoryError) { null }

    private fun fit(data: ByteArray, max: Int, codec: Codec): ByteArray? {
        if (data.size <= max && Clipboard.imageType(data) != null) return data
        val (w, h) = codec.size(data) ?: return null
        if (w <= 0 || h <= 0) return null
        val longer = maxOf(w, h)
        val type = codec.mime(data)
        if (!isPhotograph(type) && type != "image/png") {
            val png = codec.png(data, longer)
            if (png != null && png.size <= max) return png
        }
        var side = longer.toDouble()
        repeat(TRIES) {
            val jpeg = codec.jpeg(data, side.toInt(), QUALITY) ?: return null
            if (jpeg.size <= max) return jpeg
            side *= maxOf(0.5, sqrt(max.toDouble() / jpeg.size) * 0.9)
            if (side < MIN_SIDE) return null
        }
        return null
    }

    /** A photograph's types: re-encoded as JPEG, never tried as PNG first. */
    fun isPhotograph(mime: String?): Boolean = mime in setOf("image/jpeg", "image/heic", "image/heif")
}
