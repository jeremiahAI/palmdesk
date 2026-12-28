package me.saffer.sill.android.audio

import android.content.Context
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.Build
import android.util.Log
import androidx.annotation.RequiresApi

/** The Mac's sound while this phone is its microphone: whether it plays here, and where a call goes. Pure. */
object MicRoute {
    private val HEADSETS = listOf(AudioDeviceInfo.TYPE_BLE_HEADSET, AudioDeviceInfo.TYPE_BLUETOOTH_SCO,
        AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_USB_HEADSET, AudioDeviceInfo.TYPE_HEARING_AID, AudioDeviceInfo.TYPE_WIRED_HEADPHONES)
    /** What the phone's own microphone does not hear. A Bluetooth speaker says the same as Bluetooth headphones. */
    private val HEADPHONES = HEADSETS + AudioDeviceInfo.TYPE_BLUETOOTH_A2DP

    /**
     * Any call but our own stops the Mac's sound, as it always has. Clean takes no echo out, so then the sound
     * plays only on headphones.
     */
    fun plays(mic: MicMode?, muted: Boolean, headphones: Boolean, audioMode: Int, ownsMode: Boolean): Boolean = when {
        muted -> false
        audioMode == AudioManager.MODE_NORMAL -> mic != MicMode.CLEAN || headphones
        else -> audioMode == AudioManager.MODE_IN_COMMUNICATION && mic == MicMode.CALL && ownsMode
    }

    fun headphones(types: List<Int>): Boolean = types.any { it in HEADPHONES }

    /** Which of these a call goes to: a headset, else the loudspeaker (the phone is in a hand, not at an ear). */
    fun callDevice(types: List<Int>): Int? =
        (HEADSETS + AudioDeviceInfo.TYPE_BUILTIN_SPEAKER).firstNotNullOfOrNull { type -> types.indexOf(type).takeIf { it >= 0 } }
}

/**
 * The phone in a call of our own (Mic in Call mode): the echo canceller and a headset's microphone work only then.
 * `leave` puts back everything `enter` changed, each on its own, so one that fails keeps nothing else.
 */
internal class CallAudio(context: Context) {
    private val audioManager = context.getSystemService(AudioManager::class.java)
    private var speakerBefore: Boolean? = null
    private var sco = false

    /** The phone is in our own call: its audio mode is no reason to stop the Mac's sound. */
    var on = false
        private set

    fun enter() {
        if (on) return
        on = attempt("the call's mode") { audioManager.mode = AudioManager.MODE_IN_COMMUNICATION }
        if (on) route()
    }

    /** The headset or the loudspeaker, now and each time one comes or goes. */
    fun route() {
        if (!on) return
        if (Build.VERSION.SDK_INT >= 31) routeNow() else routeBefore31()
    }

    fun leave() {
        if (!on) return
        if (Build.VERSION.SDK_INT >= 31) attempt("the route back") { audioManager.clearCommunicationDevice() } else leaveBefore31()
        attempt("the mode back") { audioManager.mode = AudioManager.MODE_NORMAL }
        on = false
    }

    @RequiresApi(31) private fun routeNow() {
        attempt("the call's route") {
            val devices = audioManager.availableCommunicationDevices
            val device = MicRoute.callDevice(devices.map { it.type })?.let(devices::get) ?: return@attempt
            if (audioManager.communicationDevice?.id != device.id) audioManager.setCommunicationDevice(device)
        }
    }

    @Suppress("DEPRECATION") private fun routeBefore31() {
        attempt("the call's route") {
            val types = audioManager.getDevices(AudioManager.GET_DEVICES_OUTPUTS).map { it.type }
            val bluetooth = AudioDeviceInfo.TYPE_BLUETOOTH_SCO in types && audioManager.isBluetoothScoAvailableOffCall
            if (bluetooth != sco) {
                sco = bluetooth
                if (bluetooth) audioManager.startBluetoothSco() else audioManager.stopBluetoothSco()
                audioManager.isBluetoothScoOn = bluetooth
            }
            if (speakerBefore == null) speakerBefore = audioManager.isSpeakerphoneOn
            audioManager.isSpeakerphoneOn = !MicRoute.headphones(types)
        }
    }

    @Suppress("DEPRECATION") private fun leaveBefore31() {
        if (sco) {
            sco = false
            attempt("Bluetooth back") { audioManager.isBluetoothScoOn = false; audioManager.stopBluetoothSco() }
        }
        speakerBefore?.let { was -> attempt("the speaker back") { audioManager.isSpeakerphoneOn = was } }
        speakerBefore = null
    }

    private inline fun attempt(what: String, block: () -> Unit): Boolean =
        runCatching(block).onFailure { Log.w("Palmdesk", "audio: not $what: $it") }.isSuccess
}
