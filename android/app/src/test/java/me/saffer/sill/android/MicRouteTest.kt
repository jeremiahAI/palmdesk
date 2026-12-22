package me.saffer.sill.android

import android.media.AudioDeviceInfo
import android.media.AudioManager
import me.saffer.sill.android.audio.MicMode
import me.saffer.sill.android.audio.MicRoute
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Whether the Mac's sound plays while the phone is its microphone, and where a call goes (audio/MicRoute.kt). */
class MicRouteTest {
    private fun plays(mic: MicMode?, mode: Int = AudioManager.MODE_NORMAL, owns: Boolean = false, headphones: Boolean = false, muted: Boolean = false) =
        MicRoute.plays(mic, muted, headphones, mode, owns)

    @Test fun ourOwnCallIsNotACall() {
        assertTrue(plays(MicMode.CALL, AudioManager.MODE_IN_COMMUNICATION, owns = true))
        assertTrue("before the mode has changed", plays(MicMode.CALL, owns = true))
    }

    @Test fun aRealCallStopsIt() {
        for (mic in listOf(null, MicMode.CALL, MicMode.CLEAN)) for (headphones in listOf(false, true)) {
            assertFalse("$mic", plays(mic, AudioManager.MODE_IN_CALL, owns = mic == MicMode.CALL, headphones = headphones))
            assertFalse("$mic, ringing", plays(mic, AudioManager.MODE_RINGTONE, owns = mic == MicMode.CALL, headphones = headphones))
        }
    }

    @Test fun anotherAppsCallStopsItAsBefore() {
        assertFalse(plays(null, AudioManager.MODE_IN_COMMUNICATION))
        assertFalse(plays(MicMode.CLEAN, AudioManager.MODE_IN_COMMUNICATION, headphones = true))
        assertFalse("the mode was refused us", plays(MicMode.CALL, AudioManager.MODE_IN_COMMUNICATION, owns = false))
        assertTrue(plays(null))
    }

    @Test fun cleanPlaysOnlyWhereTheMicrophoneCannotHearIt() {
        assertFalse(plays(MicMode.CLEAN))
        assertTrue(plays(MicMode.CLEAN, headphones = true))
    }

    @Test fun mutedIsMuted() {
        for (mic in listOf(null, MicMode.CALL, MicMode.CLEAN))
            assertFalse(plays(mic, owns = mic == MicMode.CALL, headphones = true, muted = true))
    }

    @Test fun aCallGoesToTheHeadsetElseTheLoudspeaker() {
        val phone = listOf(AudioDeviceInfo.TYPE_BUILTIN_EARPIECE, AudioDeviceInfo.TYPE_BUILTIN_SPEAKER)
        assertEquals(1, MicRoute.callDevice(phone))
        assertEquals("a Bluetooth headset", 2, MicRoute.callDevice(phone + AudioDeviceInfo.TYPE_BLUETOOTH_SCO))
        assertEquals("a wired one", 2, MicRoute.callDevice(phone + AudioDeviceInfo.TYPE_WIRED_HEADSET))
        assertEquals("a tablet with no earpiece", 0, MicRoute.callDevice(listOf(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER)))
        assertEquals("nothing known", null, MicRoute.callDevice(listOf(AudioDeviceInfo.TYPE_TELEPHONY)))
    }

    @Test fun whatCountsAsHeadphones() {
        assertTrue(MicRoute.headphones(listOf(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, AudioDeviceInfo.TYPE_BLUETOOTH_A2DP)))
        assertTrue(MicRoute.headphones(listOf(AudioDeviceInfo.TYPE_WIRED_HEADPHONES)))
        assertFalse(MicRoute.headphones(listOf(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, AudioDeviceInfo.TYPE_BUILTIN_EARPIECE, AudioDeviceInfo.TYPE_TELEPHONY)))
        assertFalse("a speaker the mic would hear", MicRoute.headphones(listOf(AudioDeviceInfo.TYPE_BLE_SPEAKER)))
    }
}
