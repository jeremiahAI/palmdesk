package me.saffer.sill.android.protocol

import java.util.UUID

/**
 * The phone's half of Sources/StreamProtocol/MicrophonePolicy.swift, rule for rule: when it offers its microphone,
 * records and sends, and when a tap on Mic ends. Pure; the Mac's half is Swift's alone.
 */
object MicrophonePolicy {
    /** How long a short gap is held, as the Mac holds it (`Host.grace`), seconds. */
    const val GRACE = 10.0
    /** Live messages that may wait for the connection: 0.2 s of MicCapture's 20 ms. Past it one is skipped, since a late word is worse. */
    private const val MAX_UNSENT_MESSAGES = 10

    /** Everything the rules read. */
    data class Device(
        /** Mic is on: in memory only, off at every launch. */
        val on: Boolean = false,
        /** Android's microphone permission. */
        val allowed: Boolean = false,
        val connected: Boolean = false,
        /** The window list's `microphone` and `locked`. */
        val list: Int? = null,
        val locked: Boolean = false,
        /** The Mac's word for this connection; nil before one came. */
        val state: MicrophoneState? = null,
        /** Palmdesk is in front. */
        val foreground: Boolean = true,
        /** A call, or another app, has the microphone. */
        val interrupted: Boolean = false,
        val inputAvailable: Boolean = true,
    )

    fun macTakes(d: Device) = d.connected && (d.list ?: 0) >= MicrophoneCodec.GENERATION && !d.locked

    fun offers(d: Device) = d.on && d.allowed && macTakes(d) && d.state?.takesOffers != false

    /** Why no sound comes while the offer stands, the first that applies. */
    fun pause(d: Device): String? = when {
        !d.foreground -> MicrophoneFormat.BACKGROUND
        d.interrupted -> MicrophoneFormat.BUSY
        !d.inputAvailable -> MicrophoneFormat.UNAVAILABLE
        else -> null
    }

    fun codec(d: Device) = MicrophoneCodec.choose(d.state?.codecs)

    /**
     * Palmdesk is in front: started, and none of its windows without the person's touch, as under the notification
     * shade or a system prompt. Beside another app (split screen) it is, whichever of the two is in use.
     */
    fun inFront(started: Boolean, focused: Boolean, besideAnother: Boolean) = started && (focused || besideAnother)

    /** Record now: the whole time Mic is on, through a lost connection too, so the first word is kept. */
    fun captures(d: Device, on: Boolean) = on && d.allowed && pause(d) == null

    /** What is recorded goes to the Mac now: an app there listens. */
    fun sends(d: Device, on: Boolean) =
        captures(d, on) && offers(d.copy(on = on)) && d.state?.wanted == true && codec(d) != null

    /** How many messages may wait when one is sent; nil: any. What was kept goes whole: the first word is in it. */
    fun unsentAtMost(kept: Boolean): Int? = if (kept) null else MAX_UNSENT_MESSAGES
}

/**
 * A tap on Mic, until it is off. A short gap (the connection lost, Palmdesk not in front) is held; anything else
 * ends it, and only a new tap starts another.
 */
class InputTap {
    enum class Why { OFF, ANOTHER, BUSY, MAC_LOCKED, LOST, NOT_PAIRED }

    sealed interface Outcome {
        data object Keep : Outcome
        data object Hold : Outcome
        data class Stop(val why: Why) : Outcome
        /** The Mac did not make Palmdesk Microphone its input. */
        data object Failed : Outcome
    }

    val token: UUID = UUID.randomUUID()
    /** The Mac has said this tap is its input. */
    var selected = false
        private set
    /** When the gap it is in began. */
    private var heldSince: Double? = null
    /** On a new connection the Mac has not confirmed it on. */
    private var renewing = false
    private var ended: Why? = null

    /** The session moved to a new connection: the Mac's next word may come before it reads the renewal. */
    fun moved() { renewing = true }

    fun update(d: MicrophonePolicy.Device, streaming: Boolean, now: Double): Outcome {
        ended?.let { return Outcome.Stop(it) }
        val next = judge(d, streaming)
        // A return counts too: frozen through the gap, nothing looked until now.
        if (next == Outcome.Keep || next == Outcome.Hold) heldSince?.let {
            if (now - it >= MicrophonePolicy.GRACE) return Outcome.Stop(Why.LOST).also { ended = Why.LOST }
        }
        when (next) {
            Outcome.Keep -> heldSince = null
            Outcome.Hold -> heldSince = heldSince ?: now
            is Outcome.Stop -> ended = next.why
            Outcome.Failed -> ended = Why.OFF
        }
        return next
    }

    private fun judge(d: MicrophonePolicy.Device, streaming: Boolean): Outcome {
        if (!d.on || !d.allowed) return Outcome.Stop(Why.OFF)
        if (d.interrupted || !d.inputAvailable) return Outcome.Stop(Why.BUSY)
        if (d.locked) return Outcome.Stop(Why.MAC_LOCKED)
        val state = d.state
        if (!d.connected || state == null) {
            if (!selected) return Outcome.Stop(Why.LOST)
            renewing = true
            return Outcome.Hold
        }
        if (!MicrophonePolicy.macTakes(d)) return Outcome.Stop(Why.OFF)
        when (state.knownState) {
            MicrophoneState.UNPAIRED -> return Outcome.Stop(Why.NOT_PAIRED)
            MicrophoneState.OFF, MicrophoneState.NOT_READY -> return Outcome.Stop(Why.OFF)
            MicrophoneState.REFUSED -> return Outcome.Stop(Why.LOST)
            MicrophoneState.ANOTHER -> if (selected) return Outcome.Stop(Why.ANOTHER)
        }
        val active = state.defaultInput
        if (MicrophonePolicy.codec(d) == null || active == null) return Outcome.Stop(Why.LOST)
        if (state.inputRequest == token) {
            // Someone chose another input on the Mac, or it could not switch.
            if (!active) return if (selected) Outcome.Stop(Why.OFF) else Outcome.Failed
            selected = true
            renewing = false
        } else if (selected && !renewing) {
            return Outcome.Stop(Why.LOST)
        }
        return if (d.foreground && streaming && !renewing) Outcome.Keep else Outcome.Hold
    }
}

/** What one connection has said of the microphone, and what it owes. A new connection starts a new one. */
class DeviceLink {
    /** The messages to send now, and whether the claim went with them. */
    data class Step(val send: List<MicrophoneMessage>, val claimed: Boolean)

    private var offered = false
    private var pauseSent: String? = null
    private var ended = false
    private var endedRequest: UUID? = null

    fun step(d: MicrophonePolicy.Device, claimOwed: Boolean, inputRequest: UUID? = null): Step {
        if (!MicrophonePolicy.macTakes(d)) {
            // What was offered is offered again once the Mac takes it.
            offered = false; pauseSent = null; ended = false; endedRequest = null
            return NOTHING
        }
        if (MicrophonePolicy.offers(d)) {
            ended = false; endedRequest = null
            val pause = MicrophonePolicy.pause(d)
            if (offered && pause == pauseSent && !claimOwed) return NOTHING
            val first = !offered
            offered = true
            pauseSent = pause
            // On a new connection the same tap goes with the first offer, without a claim: the Mac goes on with it
            // if it still holds it, and never takes it back from another device.
            val asks = if (claimOwed) pause == null && d.state?.defaultInput != null else first
            val format = MicrophoneFormat(claim = if (claimOwed) true else null, inputRequest = inputRequest.takeIf { asks }, pause = pause)
            return Step(listOf(MicrophoneMessage.Format(format)), claimOwed)
        }
        // The Mac may still hold an input for a tap that is over: it is given back once.
        val request = d.state?.inputRequest
        val holds = d.state?.wanted == true || d.state?.defaultInput == true || request != null
        val ends = offered && (!d.on || !d.allowed) || holds && (!ended || request != endedRequest)
        ended = holds
        endedRequest = request
        offered = false
        pauseSent = null
        return if (ends) Step(listOf(MicrophoneMessage.End), false) else NOTHING
    }

    private companion object {
        val NOTHING = Step(emptyList(), false)
    }
}
