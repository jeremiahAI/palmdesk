package me.saffer.sill.android.client

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import me.saffer.sill.android.audio.MicMode
import me.saffer.sill.android.protocol.DeviceLink
import me.saffer.sill.android.protocol.InputTap
import me.saffer.sill.android.protocol.MicrophoneMessage
import me.saffer.sill.android.protocol.MicrophonePolicy
import me.saffer.sill.android.protocol.MicrophoneState

/** What the Mic button shows. */
sealed interface MicUi {
    /** This Mac says nothing of a microphone (an older Palmdesk). */
    data object Hidden : MicUi
    /** Its microphone is not installed, or off. */
    data object NotSetUp : MicUi
    /** `why`: what ended the last tap; null when there was none. */
    data class Off(val why: Why?) : MicUi { enum class Why { YOU, LOST, ANOTHER, FAILED, NOT_PAIRED } }
    data object Asking : MicUi
    data object Connecting : MicUi
    data object On : MicUi
    /** A short gap: the Mac waits ten seconds for this phone. */
    data object Held : MicUi
    /** Android does not let Palmdesk record. */
    data object Denied : MicUi
}

/**
 * The Mic button: MicrophonePolicy's rules, applied to what the client sees each time it changes. On only once the
 * Mac says this tap is its input; off at every launch, and only a tap turns it on. Main thread.
 */
class MicController(private val device: Device) {
    enum class Permission { GRANTED, ASK, BLOCKED }

    /** The phone. */
    interface Device {
        /** Seconds, counting while the phone sleeps. */
        fun now(): Double
        fun after(seconds: Double, run: () -> Unit)
        fun permission(): Permission
        /** Answered with `answered`. */
        fun askPermission()
        fun openSettings()
        /** False: no microphone to be had. */
        fun record(mode: MicMode): Boolean
        fun stopRecording()
        /** What is recorded goes to the Mac, or is kept for when it does. */
        fun setSending(on: Boolean, mode: MicMode)
        var savedMode: MicMode
    }

    /** One connection to the Mac, compared by identity. */
    interface Link { fun send(message: MicrophoneMessage) }

    /** What the client knows now. `link` from its first window list. */
    data class Seen(
        val link: Link? = null, val onStream: Boolean = false, val list: Int? = null, val locked: Boolean = false,
        val state: MicrophoneState? = null, val foreground: Boolean = true,
    )

    /** What is told for a few seconds. */
    enum class Said(val seconds: Double) {
        ON(4.0), OFF_BY_YOU(4.0), OFF(4.0), OFF_ANOTHER(4.0), FAILED(4.0), NOT_PAIRED(4.0), NOT_SET_UP(6.0), NOT_ALLOWED(8.0)
    }

    var state: MicUi by mutableStateOf(MicUi.Hidden)
        private set
    var said: Said? by mutableStateOf(null)
        private set
    var mode: MicMode by mutableStateOf(device.savedMode)
        private set
    /** The screen stays awake: the phone would lock and take the microphone away. */
    val holdsScreen get() = tap != null
    var onChange: () -> Unit = {}

    private var seen = Seen()
    private var offers = DeviceLink()
    private var tap: InputTap? = null
    private var claimOwed = false
    private var holding = false
    private var recording: MicMode? = null
    private var micGone = false
    private var asking = false
    private var refused = false
    private var why: MicUi.Off.Why? = null
    /** This Mac takes a microphone: the button stays through a reconnect. */
    private var shown = false
    private var words = 0

    fun saw(now: Seen) {
        if (now.link !== seen.link) {
            offers = DeviceLink()
            if (now.link != null) tap?.moved()
        }
        if (now.foreground && !seen.foreground && refused && device.permission() == Permission.GRANTED) refused = false
        if (now.link != null && !now.locked) shown = now.list != null
        seen = now
        step()
    }

    fun tap() {
        when (state) {
            MicUi.Hidden, MicUi.Asking -> return
            MicUi.NotSetUp -> say(Said.NOT_SET_UP)
            MicUi.Connecting, MicUi.On, MicUi.Held -> end(MicUi.Off.Why.YOU)
            is MicUi.Off, MicUi.Denied -> when (device.permission()) {
                Permission.GRANTED -> begin()
                Permission.ASK -> { asking = true; said = null; device.askPermission() }
                Permission.BLOCKED -> if (refused) device.openSettings() else { refused = true; say(Said.NOT_ALLOWED) }
            }
        }
        show()
    }

    fun openSettings() = device.openSettings()

    /** Android's prompt was answered. */
    fun answered(granted: Boolean) {
        if (!asking) return
        asking = false
        if (granted) begin() else { refused = true; say(Said.NOT_ALLOWED) }
        show()
    }

    @JvmName("chooseMode")
    fun setMode(mode: MicMode) {
        if (mode == this.mode) return
        this.mode = mode
        device.savedMode = mode
        step()
        if (state == MicUi.On) say(Said.ON)
    }

    /** A call or another app took the microphone, or it stopped working. */
    fun lost() {
        if (tap == null) return
        micGone = true
        step()
    }

    /** The Mac said it is going: nothing there to hold it for. */
    fun macLeft() { if (tap != null) end(MicUi.Off.Why.LOST) }

    /** The person left the stream: before the connection closes. */
    fun left() {
        asking = false
        finish(null)
        said = null
        shown = false
        show()
    }

    private fun begin() {
        val t = InputTap()
        tap = t
        claimOwed = true
        refused = false
        why = null
        said = null
        device.after(CONFIRM) { if (tap === t && !t.selected) end(MicUi.Off.Why.FAILED) }
        step()
    }

    private fun seenByRules() = MicrophonePolicy.Device(
        on = tap != null, allowed = tap != null && device.permission() == Permission.GRANTED,
        connected = seen.link != null, list = seen.list, locked = seen.locked, state = seen.state,
        foreground = seen.foreground, interrupted = micGone,
    )

    private fun step() {
        val t = tap
        when (val next = t?.update(seenByRules(), seen.onStream, device.now())) {
            null -> Unit
            InputTap.Outcome.Keep -> holding = false
            InputTap.Outcome.Hold -> if (!holding) {
                holding = true
                device.after(MicrophonePolicy.GRACE + 0.05) { if (tap === t) step() }
            }
            is InputTap.Outcome.Stop -> return end(when {
                next.why == InputTap.Why.ANOTHER -> MicUi.Off.Why.ANOTHER
                next.why == InputTap.Why.NOT_PAIRED -> MicUi.Off.Why.NOT_PAIRED
                t.selected -> MicUi.Off.Why.LOST
                else -> MicUi.Off.Why.FAILED
            })
            InputTap.Outcome.Failed -> return end(MicUi.Off.Why.FAILED)
        }
        if (!run()) return end(MicUi.Off.Why.FAILED)
        show()
    }

    /** The recording and the messages, as the rules have them now. False: the microphone gave nothing. */
    private fun run(): Boolean {
        val d = seenByRules()
        val wanted = mode.takeIf { MicrophonePolicy.captures(d, d.on) }
        if (wanted != recording) {
            if (recording != null) device.stopRecording()
            recording = wanted
            if (wanted != null && !device.record(wanted)) { recording = null; return false }
        }
        val step = offers.step(d, claimOwed, tap?.token)
        if (step.claimed) claimOwed = false
        step.send.forEach { seen.link?.send(it) }
        if (recording != null) device.setSending(MicrophonePolicy.sends(d, d.on), mode)
        return true
    }

    private fun end(because: MicUi.Off.Why) {
        finish(because)
        say(when (because) {
            MicUi.Off.Why.YOU -> Said.OFF_BY_YOU
            MicUi.Off.Why.LOST -> Said.OFF
            MicUi.Off.Why.ANOTHER -> Said.OFF_ANOTHER
            MicUi.Off.Why.FAILED -> Said.FAILED
            MicUi.Off.Why.NOT_PAIRED -> Said.NOT_PAIRED
        })
        show()
    }

    private fun finish(because: MicUi.Off.Why?) {
        tap = null
        claimOwed = false
        holding = false
        micGone = false
        why = because
        run()
    }

    private fun show() {
        val was = state
        val t = tap
        state = when {
            asking -> MicUi.Asking
            t != null -> if (!t.selected) MicUi.Connecting else if (holding) MicUi.Held else MicUi.On
            !shown -> MicUi.Hidden
            seen.link != null && !seen.locked && (seen.list == 0 || seen.state?.knownState.let { it == MicrophoneState.OFF || it == MicrophoneState.NOT_READY }) -> MicUi.NotSetUp
            refused -> MicUi.Denied
            else -> MicUi.Off(why)
        }
        if (state == MicUi.On && was != MicUi.On) say(Said.ON)
        if (state != was) onChange()
    }

    private fun say(what: Said) {
        said = what
        val mine = ++words
        device.after(what.seconds) { if (words == mine) said = null }
    }

    private companion object {
        /** The Mac's word on a tap comes within this, seconds. */
        const val CONFIRM = 5.0
    }
}
