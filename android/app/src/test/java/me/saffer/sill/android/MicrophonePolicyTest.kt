package me.saffer.sill.android

import me.saffer.sill.android.protocol.DeviceLink
import me.saffer.sill.android.protocol.InputTap
import me.saffer.sill.android.protocol.InputTap.Outcome
import me.saffer.sill.android.protocol.InputTap.Why
import me.saffer.sill.android.protocol.MicrophoneFormat
import me.saffer.sill.android.protocol.MicrophoneMessage
import me.saffer.sill.android.protocol.MicrophonePolicy
import me.saffer.sill.android.protocol.MicrophonePolicy.Device
import me.saffer.sill.android.protocol.MicrophoneState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.UUID

/** The phone's rules (MicrophonePolicy.swift), row for row as Tests/checks/microphone has them. */
class MicrophonePolicyTest {
    private val taken = listOf("aac-eld")
    private val connected = Device(on = true, allowed = true, connected = true, list = 1,
        state = MicrophoneState(MicrophoneState.IDLE, taken, defaultInput = false))

    private fun offer(claim: Boolean? = null, pause: String? = null, request: UUID? = null) =
        MicrophoneMessage.Format(MicrophoneFormat(claim = claim, inputRequest = request, pause = pause))

    /** A tap the Mac confirmed, and what the phone reads then. */
    private fun selected(): Pair<InputTap, Device> {
        val tap = InputTap()
        val d = connected.copy(state = connected.state!!.copy(defaultInput = true, inputRequest = tap.token))
        assertEquals(Outcome.Keep, tap.update(d, streaming = true, now = 0.0))
        assertTrue(tap.selected)
        return tap to d
    }

    @Test fun anOlderMacOrOneThatIsOffHearsNothing() {
        for (d in listOf(connected.copy(list = null), connected.copy(list = 0), connected.copy(locked = true), connected.copy(connected = false))) {
            val link = DeviceLink()
            assertTrue(link.step(d, claimOwed = true, inputRequest = UUID.randomUUID()).send.isEmpty())
            assertTrue(link.step(d.copy(on = false), claimOwed = false).send.isEmpty())
            assertFalse(MicrophonePolicy.sends(d.copy(state = MicrophoneState(MicrophoneState.IN_USE, taken)), on = true))
        }
        val unknown = connected.copy(state = MicrophoneState("later", taken, defaultInput = false))
        assertEquals("a word from a later Mac", Outcome.Stop(Why.OFF), InputTap().update(unknown, streaming = true, now = 0.0))
        assertTrue(DeviceLink().step(unknown, claimOwed = true).send.isEmpty())
    }

    @Test fun aTapAsksForTheMacsInputOnce() {
        val token = UUID.randomUUID()
        val link = DeviceLink()
        val step = link.step(connected, claimOwed = true, inputRequest = token)
        assertEquals(listOf(offer(claim = true, request = token)), step.send)
        assertTrue(step.claimed)
        assertTrue("once", link.step(connected, claimOwed = false, inputRequest = token).send.isEmpty())
        val older = connected.copy(state = MicrophoneState(MicrophoneState.IDLE, taken))
        assertEquals("a Mac that cannot switch", listOf(offer(claim = true)), DeviceLink().step(older, claimOwed = true, inputRequest = token).send)
        assertEquals("paused", listOf(offer(pause = MicrophoneFormat.BACKGROUND)), link.step(connected.copy(foreground = false), claimOwed = false).send)
        assertEquals("off", listOf(MicrophoneMessage.End), link.step(connected.copy(on = false), claimOwed = false).send)
        assertTrue("once", link.step(connected.copy(on = false), claimOwed = false).send.isEmpty())
    }

    @Test fun anInputNobodyHoldsIsGivenBackOnce() {
        val link = DeviceLink()
        fun off(request: UUID) = connected.copy(on = false, state = connected.state!!.copy(defaultInput = true, inputRequest = request))
        val first = off(UUID.randomUUID())
        assertEquals(listOf(MicrophoneMessage.End), link.step(first, claimOwed = false).send)
        assertTrue(link.step(first, claimOwed = false).send.isEmpty())
        assertEquals("another one", listOf(MicrophoneMessage.End), link.step(off(UUID.randomUUID()), claimOwed = false).send)
    }

    @Test fun theMacConfirmsATap() {
        val tap = InputTap()
        val other = connected.copy(state = connected.state!!.copy(inputRequest = UUID.randomUUID()))
        assertEquals("a late reply to another tap", Outcome.Keep, tap.update(other, streaming = true, now = 0.0))
        assertFalse(tap.selected)
        assertEquals("refused", Outcome.Failed, tap.update(connected.copy(state = connected.state!!.copy(inputRequest = tap.token)), streaming = true, now = 0.0))
        selected()
        val another = connected.copy(state = MicrophoneState(MicrophoneState.ANOTHER, taken, "B", defaultInput = false))
        assertEquals("a tap may take it from another", Outcome.Keep, InputTap().update(another, streaming = true, now = 0.0))
        assertEquals("a Mac that cannot switch", Outcome.Stop(Why.LOST),
            InputTap().update(connected.copy(state = MicrophoneState(MicrophoneState.IDLE, taken)), streaming = true, now = 0.0))
        assertEquals("never confirmed: nothing to hold", Outcome.Stop(Why.LOST),
            InputTap().update(connected.copy(connected = false, state = null), streaming = true, now = 0.0))
    }

    @Test fun whatStopsItAtOnceAndOnlyANewTapStartsIt() {
        fun state(word: String, device: String? = null): (Device) -> Device = { it.copy(state = MicrophoneState(word, taken, device)) }
        val stops: List<Pair<Why, (Device) -> Device>> = listOf(
            Why.OFF to { it.copy(on = false) }, Why.OFF to { it.copy(allowed = false) },
            Why.MAC_LOCKED to { it.copy(locked = true) }, Why.BUSY to { it.copy(interrupted = true) }, Why.BUSY to { it.copy(inputAvailable = false) },
            Why.BUSY to { it.copy(interrupted = true, foreground = false) }, Why.BUSY to { it.copy(interrupted = true, connected = false) },
            Why.ANOTHER to state(MicrophoneState.ANOTHER, "B"), Why.NOT_PAIRED to state(MicrophoneState.UNPAIRED),
            Why.OFF to state(MicrophoneState.OFF), Why.OFF to state(MicrophoneState.NOT_READY), Why.OFF to { it.copy(list = 0) },
            Why.LOST to state(MicrophoneState.REFUSED), Why.OFF to { it.copy(state = it.state!!.copy(defaultInput = false)) },
            Why.LOST to { it.copy(state = it.state!!.copy(inputRequest = null)) },
        )
        stops.forEachIndexed { n, (why, change) ->
            val (tap, d) = selected()
            assertEquals("stop $n", Outcome.Stop(why), tap.update(change(d), streaming = true, now = 1.0))
            assertEquals("stop $n: only a new tap turns it on", Outcome.Stop(why), tap.update(d, streaming = true, now = 2.0))
        }
    }

    @Test fun aShortGapIsHeldForTenSeconds() {
        val gaps: List<(Device) -> Device> = listOf(
            { it.copy(connected = false, list = null, state = null) }, { it.copy(state = null) }, { it.copy(foreground = false) })
        gaps.forEachIndexed { n, gap ->
            val (gone, d) = selected()
            assertEquals("gap $n", Outcome.Hold, gone.update(gap(d), streaming = true, now = 100.0))
            assertEquals("gap $n", Outcome.Hold, gone.update(gap(d), streaming = true, now = 109.9))
            assertEquals("gap $n: off at 10 s", Outcome.Stop(Why.LOST), gone.update(gap(d), streaming = true, now = 110.0))
            assertEquals("gap $n: for good", Outcome.Stop(Why.LOST), gone.update(d, streaming = true, now = 111.0))

            val (late, l) = selected()
            late.update(gap(l), streaming = true, now = 100.0)
            assertEquals("gap $n: back too late, nothing having looked", Outcome.Stop(Why.LOST), late.update(l, streaming = true, now = 160.0))

            val (back, e) = selected()
            back.update(gap(e), streaming = true, now = 100.0)
            assertEquals("gap $n: back in time", Outcome.Keep, back.update(e, streaming = true, now = 109.95))
            assertEquals("gap $n: the next has its own ten", Outcome.Hold, back.update(gap(e), streaming = true, now = 115.0))
            assertEquals("gap $n", Outcome.Hold, back.update(gap(e), streaming = true, now = 124.9))
        }
        val (tap, d) = selected()
        assertEquals("no stream for a moment", Outcome.Hold, tap.update(d, streaming = false, now = 1.0))
        assertEquals(Outcome.Keep, tap.update(d, streaming = true, now = 2.0))
    }

    @Test fun aNewConnectionRenewsTheSameTap() {
        val (tap, d) = selected()
        assertEquals(Outcome.Hold, tap.update(d.copy(connected = false, state = null), streaming = true, now = 1.0))
        assertEquals("connected, not confirmed yet", Outcome.Hold, tap.update(connected, streaming = true, now = 4.0))
        assertEquals(Outcome.Keep, tap.update(d, streaming = true, now = 4.2))
        assertEquals("then dropped by the Mac", Outcome.Stop(Why.LOST), tap.update(connected, streaming = true, now = 5.0))

        val (moved, e) = selected()
        moved.moved()
        assertEquals("a move too", Outcome.Hold, moved.update(connected, streaming = true, now = 1.0))
        assertEquals(Outcome.Keep, moved.update(e, streaming = true, now = 1.1))

        val (beaten, _) = selected()
        beaten.moved()
        assertEquals("B took over meanwhile and keeps it", Outcome.Stop(Why.ANOTHER),
            beaten.update(connected.copy(state = MicrophoneState(MicrophoneState.ANOTHER, taken, "B")), streaming = true, now = 1.0))

        val fresh = connected.copy(state = null)
        val link = DeviceLink()
        assertEquals("without a claim", listOf(offer(request = tap.token)), link.step(fresh, claimOwed = false, inputRequest = tap.token).send)
        assertTrue("once", link.step(fresh, claimOwed = false, inputRequest = tap.token).send.isEmpty())
        val behind = DeviceLink()
        assertEquals("from the background", listOf(offer(pause = MicrophoneFormat.BACKGROUND, request = tap.token)),
            behind.step(fresh.copy(foreground = false), claimOwed = false, inputRequest = tap.token).send)
        assertEquals("back in front", listOf(offer()), behind.step(fresh, claimOwed = false, inputRequest = tap.token).send)
    }

    @Test fun itRecordsWhileOnAndSendsWhileWanted() {
        assertTrue("before an app listens", MicrophonePolicy.captures(connected, on = true))
        assertFalse(MicrophonePolicy.sends(connected, on = true))
        assertFalse(MicrophonePolicy.captures(connected, on = false))
        assertTrue("through a lost connection", MicrophonePolicy.captures(connected.copy(connected = false), on = true))
        assertFalse("never in the background", MicrophonePolicy.captures(connected.copy(foreground = false), on = true))
        val wanted = connected.copy(state = MicrophoneState(MicrophoneState.IN_USE, taken))
        assertTrue(MicrophonePolicy.sends(wanted, on = true))
        assertFalse(MicrophonePolicy.sends(wanted, on = false))
        assertFalse("a codec this does not make", MicrophonePolicy.sends(connected.copy(state = MicrophoneState(MicrophoneState.IN_USE, listOf("later"))), on = true))
        assertFalse("a call", MicrophonePolicy.captures(wanted.copy(interrupted = true), on = true))
        assertFalse(MicrophonePolicy.sends(wanted.copy(interrupted = true), on = true))
        assertEquals("what was kept goes whole", null, MicrophonePolicy.unsentAtMost(kept = true))
        assertEquals("0.2 s of 20 ms messages", 10, MicrophonePolicy.unsentAtMost(kept = false))
    }

    @Test fun inFrontIsStartedWithNothingOverIt() {
        assertTrue(MicrophonePolicy.inFront(started = true, focused = true, besideAnother = false))
        assertFalse("the notification shade, a system prompt", MicrophonePolicy.inFront(started = true, focused = false, besideAnother = false))
        assertTrue("split screen: the other app is in use, this one still shows", MicrophonePolicy.inFront(started = true, focused = false, besideAnother = true))
        assertFalse(MicrophonePolicy.inFront(started = false, focused = true, besideAnother = true))
    }
}
