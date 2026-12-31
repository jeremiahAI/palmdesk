package me.saffer.sill.android

import me.saffer.sill.android.audio.MicMode
import me.saffer.sill.android.client.MicController
import me.saffer.sill.android.client.MicController.Permission
import me.saffer.sill.android.client.MicController.Seen
import me.saffer.sill.android.client.MicUi
import me.saffer.sill.android.client.MicUi.Off.Why
import me.saffer.sill.android.protocol.MicrophoneFormat
import me.saffer.sill.android.protocol.MicrophoneMessage
import me.saffer.sill.android.protocol.MicrophoneState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.UUID

/** The Mic button from a tap to off, with a Mac, a microphone and a clock made here. */
class MicControllerTest {
    private class Phone : MicController.Device {
        var time = 100.0
        var may = Permission.GRANTED
        var asked = 0
        var settingsOpened = 0
        var hasMic = true
        val log = mutableListOf<String>()
        var recording: MicMode? = null
        var sending: MicMode? = null
        override var savedMode: MicMode = MicMode.CALL
        private val timers = mutableListOf<Pair<Double, () -> Unit>>()

        override fun now() = time
        override fun after(seconds: Double, run: () -> Unit) { timers += (time + seconds) to run }
        override fun permission() = may
        override fun askPermission() { asked++ }
        override fun openSettings() { settingsOpened++ }
        override fun record(mode: MicMode): Boolean { log += "record $mode"; recording = mode.takeIf { hasMic }; return hasMic }
        override fun stopRecording() { if (recording != null) log += "stop"; recording = null; sending = null }
        override fun setSending(on: Boolean, mode: MicMode) { sending = mode.takeIf { on } }

        fun pass(seconds: Double) {
            val end = time + seconds
            while (true) {
                val next = timers.filter { it.first <= end }.minByOrNull { it.first } ?: break
                timers -= next
                time = maxOf(time, next.first)
                next.second()
            }
            time = end
        }
        /** The app frozen: the clock goes on, no timer runs. */
        fun frozen(seconds: Double) { time += seconds }
    }

    private class Link : MicController.Link {
        val sent = mutableListOf<MicrophoneMessage>()
        override fun send(message: MicrophoneMessage) { sent += message }
        val request: UUID? get() = sent.filterIsInstance<MicrophoneMessage.Format>().last().format.inputRequest
        val offers get() = sent.filterIsInstance<MicrophoneMessage.Format>().map { it.format }
        val ended get() = sent.lastOrNull() == MicrophoneMessage.End
    }

    private val taken = listOf("aac-eld")
    private val idle = MicrophoneState(MicrophoneState.IDLE, taken, defaultInput = false)
    private val phone = Phone()
    private val link = Link()
    private val mic = MicController(phone)
    private var seen = Seen(link = link, onStream = true, list = 1, state = idle)

    private fun see(change: (Seen) -> Seen) { seen = change(seen); mic.saw(seen) }
    private fun ready() = mic.saw(seen)
    private fun confirms(to: Link = link, word: String = MicrophoneState.IDLE) =
        see { it.copy(state = idle.copy(state = word, defaultInput = true, inputRequest = to.request)) }
    private fun turnOn() { ready(); mic.tap(); confirms(); assertEquals(MicUi.On, mic.state) }

    @Test fun anOlderMacShowsNoButton() {
        see { it.copy(list = null, state = null) }
        assertEquals(MicUi.Hidden, mic.state)
        mic.tap()
        assertEquals(MicUi.Hidden, mic.state)
        assertTrue(link.sent.isEmpty())
        assertEquals(0, phone.asked)
    }

    @Test fun aMacNotSetUpSaysSo() {
        for (word in listOf(MicrophoneState.OFF, MicrophoneState.NOT_READY)) {
            see { it.copy(state = MicrophoneState(word, taken)) }
            assertEquals(MicUi.NotSetUp, mic.state)
            mic.tap()
            assertEquals(MicUi.NotSetUp, mic.state)
            assertNotNull("a tap says what to do", mic.said)
        }
        // Such a Mac says 0 in its window list, and nothing in its settings.
        see { it.copy(list = 0, state = null) }
        assertEquals(MicUi.NotSetUp, mic.state)
        assertNull(phone.recording)
        assertTrue(link.sent.isEmpty())
    }

    @Test fun theButtonStaysThroughAReconnectAndGoesWithTheMac() {
        ready()
        see { it.copy(link = null, onStream = false, list = null, state = null) }
        assertEquals(MicUi.Off(null), mic.state)
        mic.left()
        assertEquals(MicUi.Hidden, mic.state)
    }

    @Test fun theFirstTapAsksThenConnectsThenIsOn() {
        phone.may = Permission.ASK
        ready()
        assertEquals(MicUi.Off(null), mic.state)
        mic.tap()
        assertEquals(MicUi.Asking, mic.state)
        assertEquals(1, phone.asked)
        assertNull("nothing is heard before the answer", phone.recording)
        mic.tap()
        assertEquals("one prompt", 1, phone.asked)

        phone.may = Permission.GRANTED
        mic.answered(true)
        assertEquals(MicUi.Connecting, mic.state)
        assertEquals("the first word is kept", MicMode.CALL, phone.recording)
        assertEquals(true, link.offers.single().claim)
        assertNotNull(link.request)

        see { it.copy(state = idle.copy(defaultInput = true, inputRequest = UUID.randomUUID())) }
        assertEquals("another request", MicUi.Connecting, mic.state)
        see { it.copy(state = idle.copy(defaultInput = true)) }
        assertEquals("no request", MicUi.Connecting, mic.state)
        confirms()
        assertEquals(MicUi.On, mic.state)
        assertNull("nobody listens yet", phone.sending)
        confirms(word = MicrophoneState.IN_USE)
        assertEquals(MicMode.CALL, phone.sending)
        confirms()
        assertNull(phone.sending)
        assertEquals("one claim", 1, link.offers.size)
    }

    @Test fun aMacThatDoesNotSwitchLeavesItOff() {
        ready(); mic.tap()
        phone.pass(4.9)
        assertEquals(MicUi.Connecting, mic.state)
        phone.pass(0.2)
        assertEquals(MicUi.Off(Why.FAILED), mic.state)
        assertNull(phone.recording)
        assertTrue(link.ended)

        mic.tap()
        see { it.copy(state = idle.copy(defaultInput = false, inputRequest = link.request)) }
        assertEquals("the Mac said no", MicUi.Off(Why.FAILED), mic.state)

        turnOn()
        phone.pass(20.0)
        assertEquals("the earlier taps' timers", MicUi.On, mic.state)
    }

    @Test fun deniedForGoodExplainsAndOpensSettings() {
        phone.may = Permission.ASK
        ready(); mic.tap()
        phone.may = Permission.BLOCKED
        mic.answered(false)
        assertEquals(MicUi.Denied, mic.state)
        assertEquals(MicController.Said.NOT_ALLOWED, mic.said)
        assertEquals(0, phone.settingsOpened)
        mic.tap()
        assertEquals(1, phone.settingsOpened)
        assertEquals("no prompt Android would not show", 1, phone.asked)

        phone.may = Permission.GRANTED
        see { it.copy(foreground = false) }
        see { it.copy(foreground = true) }
        assertEquals("allowed in Settings", MicUi.Off(null), mic.state)
        assertNull("it never turns itself on", phone.recording)
    }

    @Test fun deniedOnceIsAskedAgain() {
        phone.may = Permission.ASK
        ready(); mic.tap(); mic.answered(false)
        assertEquals(MicUi.Denied, mic.state)
        mic.tap()
        assertEquals(MicUi.Asking, mic.state)
        assertEquals(2, phone.asked)
        assertEquals(0, phone.settingsOpened)
    }

    @Test fun anAnswerAfterLeavingTurnsNothingOn() {
        phone.may = Permission.ASK
        ready(); mic.tap()
        mic.left()
        phone.may = Permission.GRANTED
        mic.answered(true)
        assertNull(phone.recording)
        ready()
        assertEquals(MicUi.Off(null), mic.state)
    }

    @Test fun tappedOffGivesTheMacItsMicBack() {
        turnOn(); mic.tap()
        assertEquals(MicUi.Off(Why.YOU), mic.state)
        assertNull(phone.recording)
        assertTrue(link.ended)
        assertEquals(MicController.Said.OFF_BY_YOU, mic.said)
        phone.pass(10.0)
        assertNull("said, then gone", mic.said)
    }

    @Test fun leavingTheStreamIsOffAtOnce() {
        turnOn(); mic.left()
        assertNull(phone.recording)
        assertTrue("said before the connection goes", link.ended)
        ready()
        assertEquals(MicUi.Off(null), mic.state)
    }

    @Test fun inTheBackgroundItIsHeldForTenSeconds() {
        turnOn()
        see { it.copy(foreground = false) }
        assertEquals(MicUi.Held, mic.state)
        assertNull("Android gives a background app no microphone", phone.recording)
        assertEquals(MicrophoneFormat.BACKGROUND, link.offers.last().pause)
        phone.pass(9.0)
        see { it.copy(foreground = true) }
        assertEquals(MicUi.On, mic.state)
        assertEquals(MicMode.CALL, phone.recording)
        assertNull(link.offers.last().pause)

        see { it.copy(foreground = false) }
        phone.pass(10.5)
        assertEquals(MicUi.Off(Why.LOST), mic.state)
        assertTrue(link.ended)
        see { it.copy(foreground = true) }
        assertEquals("only a tap turns it on", MicUi.Off(Why.LOST), mic.state)
        assertNull(phone.recording)
    }

    @Test fun frozenLongerThanTheHoldItIsOff() {
        turnOn()
        see { it.copy(foreground = false) }
        phone.frozen(60.0)
        see { it.copy(foreground = true) }
        assertEquals(MicUi.Off(Why.LOST), mic.state)
        assertNull(phone.recording)
    }

    @Test fun aNewConnectionCarriesTheSameTapOn() {
        turnOn()
        val request = link.request
        see { it.copy(link = null, onStream = false, list = null, state = null) }
        assertEquals(MicUi.Held, mic.state)
        assertEquals("the next word is kept", MicMode.CALL, phone.recording)
        phone.pass(4.0)
        val next = Link()
        see { it.copy(link = next, onStream = true, list = 1) }
        assertEquals(request, next.request)
        assertNull("a renewal takes nothing from another phone", next.offers.single().claim)
        see { it.copy(state = idle) }
        assertEquals("the Mac has not read it yet", MicUi.Held, mic.state)
        confirms(next)
        assertEquals(MicUi.On, mic.state)
        phone.pass(20.0)
        assertEquals(MicUi.On, mic.state)

        see { it.copy(link = null, onStream = false, list = null, state = null) }
        phone.pass(10.5)
        assertEquals(MicUi.Off(Why.LOST), mic.state)
        assertNull(phone.recording)
    }

    @Test fun whatEndsItSaysWhy() {
        turnOn()
        see { it.copy(state = MicrophoneState(MicrophoneState.ANOTHER, taken, "Tablet", defaultInput = false)) }
        assertEquals(MicUi.Off(Why.ANOTHER), mic.state)
        assertEquals(MicController.Said.OFF_ANOTHER, mic.said)
        see { it.copy(state = idle) }
        turnOn()
        see { it.copy(locked = true, list = null, state = null) }
        assertEquals(MicUi.Off(Why.LOST), mic.state)
        see { it.copy(locked = false, list = 1, state = idle) }
        turnOn()
        mic.lost()
        assertEquals("a call took the microphone", MicUi.Off(Why.LOST), mic.state)
        assertNull(phone.recording)
        turnOn()
    }

    @Test fun anUnpairedPhoneIsToldSo() {
        see { it.copy(state = MicrophoneState(MicrophoneState.UNPAIRED, taken)) }
        mic.tap()
        assertEquals(MicUi.Off(Why.NOT_PAIRED), mic.state)
        assertNull(phone.recording)
        assertTrue(link.sent.isEmpty())
    }

    @Test fun aPhoneWithNoMicrophoneToGiveStaysOff() {
        phone.hasMic = false
        ready(); mic.tap()
        assertEquals(MicUi.Off(Why.FAILED), mic.state)
        phone.hasMic = true
        turnOn()
    }

    @Test fun theModeIsKeptAndMayChangeWhileOn() {
        ready()
        assertEquals(MicMode.CALL, mic.mode)
        mic.setMode(MicMode.CLEAN)
        assertEquals(MicMode.CLEAN, phone.savedMode)
        assertNull("choosing a mode turns nothing on", phone.recording)
        turnOn()
        confirms(word = MicrophoneState.IN_USE)
        assertEquals(MicMode.CLEAN, phone.sending)
        mic.setMode(MicMode.CALL)
        assertEquals(MicMode.CALL, phone.recording)
        assertEquals(MicMode.CALL, phone.sending)
        assertEquals(MicUi.On, mic.state)
        mic.setMode(MicMode.CLEAN)

        val launched = MicController(phone)
        launched.saw(seen)
        assertEquals(MicMode.CLEAN, launched.mode)
        assertEquals("off at every launch", MicUi.Off(null), launched.state)
        assertFalse(launched.holdsScreen)
    }

    @Test fun theScreenStaysAwakeWhileItIsOn() {
        ready(); assertFalse(mic.holdsScreen)
        turnOn(); assertTrue(mic.holdsScreen)
        mic.tap(); assertFalse(mic.holdsScreen)
    }
}
