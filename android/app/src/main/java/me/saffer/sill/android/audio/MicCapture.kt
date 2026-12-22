package me.saffer.sill.android.audio

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioDeviceInfo
import android.media.AudioFormat as PcmFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioRecordingConfiguration
import android.media.AudioTimestamp
import android.media.MediaRecorder
import android.media.audiofx.AcousticEchoCanceler
import android.os.Process
import android.util.Log
import kotlin.math.abs

/**
 * The phone's microphone, 48 kHz mono in 20 ms buffers, each with the wall clock time of its first sample. Call
 * records as a phone call does, echo taken out, from whatever MacSound.setMic routed the call to; Clean records the
 * phone's own microphone with nothing done to the sound. The caller holds RECORD_AUDIO.
 *
 * `onBuffer` on the recorder's thread, `onLost` on any: another app took the microphone, or it stopped working.
 * `start` and `stop` from one thread.
 */
class MicCapture(context: Context, private val onBuffer: (FloatArray, Double) -> Unit, private val onLost: (Lost) -> Unit) {
    enum class Lost { BUSY, UNAVAILABLE }

    private val audioManager = context.applicationContext.getSystemService(AudioManager::class.java)
    private var running: Running? = null

    /** False when the phone gives no microphone. */
    fun start(mode: MicMode): Boolean {
        stop()
        val record = open(mode) ?: return false
        running = Running(record, mode).also { it.start() }
        return true
    }

    fun stop() {
        running?.stop()
        running = null
    }

    @SuppressLint("MissingPermission")
    private fun open(mode: MicMode): AudioRecord? {
        val source = when {
            mode == MicMode.CALL -> MediaRecorder.AudioSource.VOICE_COMMUNICATION
            audioManager?.getProperty(AudioManager.PROPERTY_SUPPORT_AUDIO_SOURCE_UNPROCESSED) == "true" -> MediaRecorder.AudioSource.UNPROCESSED
            else -> MediaRecorder.AudioSource.VOICE_RECOGNITION
        }
        var record: AudioRecord? = null
        return try {
            val least = AudioRecord.getMinBufferSize(RATE, PcmFormat.CHANNEL_IN_MONO, PcmFormat.ENCODING_PCM_FLOAT)
            record = AudioRecord.Builder()
                .setAudioSource(source)
                .setAudioFormat(PcmFormat.Builder().setEncoding(PcmFormat.ENCODING_PCM_FLOAT).setSampleRate(RATE)
                    .setChannelMask(PcmFormat.CHANNEL_IN_MONO).build())
                .setBufferSizeInBytes(maxOf(least, BUFFER * 4 * 8))
                .build()
            if (mode == MicMode.CLEAN) {
                audioManager?.getDevices(AudioManager.GET_DEVICES_INPUTS)?.firstOrNull { it.type == AudioDeviceInfo.TYPE_BUILTIN_MIC }
                    ?.let { record.preferredDevice = it }
            }
            record.startRecording()
            check(record.recordingState == AudioRecord.RECORDSTATE_RECORDING) { "it did not start" }
            record
        } catch (e: Exception) {
            Log.w(TAG, "mic: no recording: $e")
            runCatching { record?.release() }
            null
        }
    }

    private inner class Running(private val record: AudioRecord, mode: MicMode) {
        @Volatile private var on = true
        private val echo = if (mode == MicMode.CALL && AcousticEchoCanceler.isAvailable()) {
            runCatching { AcousticEchoCanceler.create(record.audioSessionId)?.apply { enabled = true } }.getOrNull()
        } else null
        private val silenced = object : AudioManager.AudioRecordingCallback() {
            override fun onRecordingConfigChanged(configs: List<AudioRecordingConfiguration>) {
                if (configs.any { it.clientAudioSessionId == record.audioSessionId && it.isClientSilenced }) lost(Lost.BUSY)
            }
        }
        private val reader = Thread({ read() }, "palmdesk.mic")

        fun start() {
            runCatching { record.registerAudioRecordingCallback({ it.run() }, silenced) }
            reader.start()
        }

        fun stop() {
            on = false
            runCatching { record.unregisterAudioRecordingCallback(silenced) }
            runCatching { record.stop() }   // lets a waiting read go; the reader releases it
        }

        private fun lost(why: Lost) {
            if (!on) return
            on = false
            Log.i(TAG, "mic: lost ($why)")
            onLost(why)
        }

        private fun read() {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            val buffer = FloatArray(BUFFER)
            val stamp = AudioTimestamp()
            var frames = 0L
            var wall = wallOffset()
            while (on) {
                val n = record.read(buffer, 0, BUFFER, AudioRecord.READ_BLOCKING)
                if (n <= 0) { if (on) lost(Lost.UNAVAILABLE); break }
                val now = System.nanoTime()
                val known = record.getTimestamp(stamp, AudioTimestamp.TIMEBASE_MONOTONIC) == AudioRecord.SUCCESS
                val heard = if (known) stamp.nanoTime + (frames - stamp.framePosition) * 1_000_000_000L / RATE
                    else now - n * 1_000_000_000L / RATE
                frames += n
                // Read again only once it has moved: a clock in milliseconds must not shake every stamp.
                wallOffset().let { if (abs(it - wall) > 0.005) wall = it }
                if (on) onBuffer(buffer.copyOf(n), heard / 1e9 + wall)
            }
            runCatching { echo?.release() }
            runCatching { record.release() }
        }

        private fun wallOffset() = System.currentTimeMillis() / 1e3 - System.nanoTime() / 1e9
    }

    private companion object {
        const val TAG = "Palmdesk"
        const val RATE = 48_000
        const val BUFFER = 960
    }
}
