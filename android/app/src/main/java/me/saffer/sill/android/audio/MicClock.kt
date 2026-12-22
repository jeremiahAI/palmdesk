package me.saffer.sill.android.audio

import kotlin.math.abs

/**
 * When each buffer was heard. On a busy phone the recorder's own clock jumps 100 ms or more for a few buffers and
 * comes back, with no sound missing. So a buffer follows the last one until the recorder has disagreed for LASTING
 * seconds, or by more than LONG. Seconds, of any one clock.
 */
class MicClock {
    private var end = Double.NaN
    /** How long the recorder has disagreed. */
    private var apart = 0.0

    /** The time of a buffer's first sample, which the recorder says was heard `at`. */
    fun heard(frames: Int, at: Double): Double {
        val length = frames / RATE
        val off = abs(at - end)
        apart = if (off > SLIP) apart + length else 0.0
        val first = if (end.isNaN() || off <= SLIP || off > LONG || apart > LASTING) at.also { apart = 0.0 } else end
        end = first + length
        return first
    }

    private companion object {
        const val RATE = 48_000.0
        const val SLIP = 0.03
        const val LONG = 1.0
        const val LASTING = 0.3
    }
}
