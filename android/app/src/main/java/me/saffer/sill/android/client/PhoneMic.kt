package me.saffer.sill.android.client

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Handler
import android.os.SystemClock
import android.provider.Settings
import me.saffer.sill.android.audio.EldEncoder
import me.saffer.sill.android.audio.MicCapture
import me.saffer.sill.android.audio.MicMode
import me.saffer.sill.android.audio.MicSender
import me.saffer.sill.android.net.Session
import me.saffer.sill.android.protocol.MicrophonePolicy

/** MicController's phone: the recorder, the Mac's sound beside it, and Android's permission. Main thread. */
class PhoneMic(
    private val app: Context,
    private val prefs: SharedPreferences,
    private val main: Handler,
    private val sound: () -> SoundPlayer?,
    private val session: () -> Session?,
    private val lost: () -> Unit,
) : MicController.Device {
    /** Shows Android's prompt; the screen in front sets it. */
    var prompt: () -> Unit = {}

    private val sender = MicSender(EldEncoder::create) { payload, at, kept ->
        session()?.sendMicrophone(payload, at, MicrophonePolicy.unsentAtMost(kept)) ?: false
    }
    private val capture = MicCapture(app, onBuffer = { mono, at ->
        sender.captured(mono, at)
        if (sender.failed) main.post { lost() }
    }, onLost = { main.post { lost() } })

    override fun now() = SystemClock.elapsedRealtime() / 1000.0
    override fun after(seconds: Double, run: () -> Unit) { main.postDelayed(run, (seconds * 1000).toLong()) }

    override fun permission(): MicController.Permission = when {
        app.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED -> MicController.Permission.GRANTED
        prefs.getBoolean(BLOCKED, false) -> MicController.Permission.BLOCKED
        else -> MicController.Permission.ASK
    }

    override fun askPermission() = prompt()

    /**
     * Android's prompt was answered. It never says "denied for good" by name: after one refusal it says it may ask
     * again, and after the second it says it may not. A prompt only dismissed reads as "may not" too, so it counts
     * only after a refusal.
     */
    fun answered(granted: Boolean, mayAskAgain: Boolean) = prefs.edit().apply {
        if (granted) { remove(REFUSED); remove(BLOCKED) }
        else if (mayAskAgain) putBoolean(REFUSED, true)
        else if (prefs.getBoolean(REFUSED, false)) putBoolean(BLOCKED, true)
    }.apply()

    override fun openSettings() {
        val page = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", app.packageName, null))
        runCatching { app.startActivity(page.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
    }

    override fun record(mode: MicMode): Boolean {
        sound()?.setMic(mode)
        return capture.start(mode).also { if (!it) sound()?.setMic(null) }
    }

    override fun stopRecording() {
        capture.stop()
        sender.stop()
        sound()?.setMic(null)
    }

    override fun setSending(on: Boolean, mode: MicMode) = sender.setSending(on, mode)

    override var savedMode: MicMode
        get() = MicMode.entries.firstOrNull { it.name == prefs.getString(MODE, null) } ?: MicMode.CALL
        set(value) = prefs.edit().putString(MODE, value.name).apply()

    private companion object {
        const val MODE = "micMode"
        const val REFUSED = "micRefusedOnce"
        const val BLOCKED = "micBlocked"
    }
}
