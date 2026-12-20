package me.saffer.sill.android.ui.input

import me.saffer.sill.android.client.Keys
import me.saffer.sill.android.protocol.KeyMods
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A latched ⌃, ⌥ or ⌘ and the software keyboard's next character (2026-12-20: "pressing a special key and a
 * letter doesn't handle it like a combination"). Two ways it was typed as text, the latch spent on it:
 * a character with shift on its key (⌃ then + typed a +), and a letter a Latin keyboard added to the word
 * it was composing (SwiftKey composes every word).
 */
class LatchedShortcutTest {
    private val cmd = KeyMods.COMMAND
    private val ctrl = KeyMods.CONTROL

    @Test fun shiftedCharactersAreTheirKeyWithShift() {
        assertEquals(0x2E to KeyMods.SHIFT, Keys.shortcutKey('+'))
        assertEquals(0x2E to 0L, Keys.shortcutKey('='))
        assertEquals(0x2D to KeyMods.SHIFT, Keys.shortcutKey('_'))
        assertEquals(0x38 to KeyMods.SHIFT, Keys.shortcutKey('?'))
        assertEquals(0x1E to KeyMods.SHIFT, Keys.shortcutKey('!'))
        assertEquals(0x27 to KeyMods.SHIFT, Keys.shortcutKey(')'))
        assertEquals(0x34 to KeyMods.SHIFT, Keys.shortcutKey('"'))
        assertEquals(0x31 to KeyMods.SHIFT, Keys.shortcutKey('|'))
        assertEquals(0x37 to KeyMods.SHIFT, Keys.shortcutKey('>'))
        assertEquals(0x35 to KeyMods.SHIFT, Keys.shortcutKey('~'))
    }

    @Test fun lettersAreTheirKeyWhateverTheCase() {
        assertEquals(0x04 to 0L, Keys.shortcutKey('a'))
        assertEquals(0x04 to 0L, Keys.shortcutKey('A'))
        assertEquals(0x06 to 0L, Keys.shortcutKey('c'))
    }

    @Test fun noUsKeyStaysText() {
        assertNull(Keys.shortcutKey('é'))
        assertNull(Keys.shortcutKey('£'))
        assertNull(LatchedShortcut.key("😀", cmd))
    }

    @Test fun ctrlPlusIsCtrlShiftEquals() {
        assertEquals(0x2E to KeyMods.SHIFT, LatchedShortcut.key("+", ctrl))
        assertEquals(0x04 to 0L, LatchedShortcut.key("a", cmd))
        assertEquals(Keys.BACKSPACE to 0L, LatchedShortcut.key("\u0008", cmd))
    }

    @Test fun nothingLatchedOrShiftAloneIsText() {
        assertNull(LatchedShortcut.key("a", 0L))
        assertNull(LatchedShortcut.key("a", KeyMods.SHIFT))
        assertNull(LatchedShortcut.key("ab", cmd))
    }

    private fun composing(word: String): ImeDocument {
        val d = ImeDocument()
        for (i in 1..word.length) d.setComposingText(word.substring(0, i), 1, latinTyping = true)
        assertTrue("a live composition", d.liveRegion != null)
        return d
    }

    @Test fun aLetterAddedToAComposingWordIsTheShortcut() {
        val d = composing("hello")
        assertEquals(0x04 to 0L, LatchedShortcut.onLive(d, "helloa", cmd))
        assertEquals(0x2E to KeyMods.SHIFT, LatchedShortcut.onLive(d, "hello+", ctrl))
    }

    @Test fun aComposingWordWithoutALatchIsTyping() {
        val d = composing("hello")
        assertNull(LatchedShortcut.onLive(d, "helloa", 0L))
    }

    @Test fun aCorrectionOrSeveralCharactersIsNotAShortcut() {
        val d = composing("hello")
        assertNull(LatchedShortcut.onLive(d, "hellp", cmd))
        assertNull(LatchedShortcut.onLive(d, "helloab", cmd))
        assertNull(LatchedShortcut.onLive(d, "hello", cmd))
        assertNull(LatchedShortcut.onLive(ImeDocument(), "a", cmd))
    }

    @Test fun aLiveWordAcceptedAsItStandsSendsNothing() {
        // SwiftKey commits the word it composed before a symbol: nothing for the Mac, so the latch stays.
        val d = composing("hello")
        assertEquals(emptyList<TextComposition.Output>(), d.commitText("hello"))
    }
}
