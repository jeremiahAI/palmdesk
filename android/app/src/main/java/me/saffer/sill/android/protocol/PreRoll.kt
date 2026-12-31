package me.saffer.sill.android.protocol

import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * The last second heard while Mic is on and nothing on the Mac listens yet (Sources/StreamProtocol/PreRoll.swift):
 * it goes first, so the first word is heard. In memory only, 48 kHz mono. One thread's.
 */
class PreRoll(seconds: Double = 1.0) {
    class Kept(val samples: FloatArray, /** When the first of them was heard, seconds. */ val at: Double)

    private val ring = FloatArray((seconds * RATE).roundToInt())
    private var next = 0
    private var count = 0
    /** When the sample after the last one is due. */
    private var end = 0.0

    fun push(mono: FloatArray, at: Double) {
        if (mono.isEmpty() || !at.isFinite()) return
        if (abs(at - end) > GAP) clear()
        for (i in max(0, mono.size - ring.size) until mono.size) {
            ring[next] = mono[i]
            next = (next + 1) % ring.size
        }
        count = min(ring.size, count + mono.size)
        end = at + mono.size / RATE
    }

    /** The newest `last` seconds, taken once; nil when nothing is kept. */
    fun drain(last: Double = 0.6): Kept? {
        val n = min(count, (last * RATE).roundToInt())
        val from = next - n + ring.size
        val taken = FloatArray(max(0, n)) { ring[(from + it) % ring.size] }
        clear()
        return if (taken.isEmpty()) null else Kept(taken, end - taken.size / RATE)
    }

    fun clear() { count = 0 }

    private companion object {
        /** Two buffers further apart than this do not follow each other. */
        const val GAP = 0.05
        const val RATE = MicrophoneCodec.SAMPLE_RATE.toDouble()
    }
}
