package me.saffer.sill.android

import me.saffer.sill.android.client.QuietLoading.Picture
import me.saffer.sill.android.client.QuietPictures
import org.junit.Assert.*
import org.junit.Test

class QuietPicturesTest {
    private val pictures = QuietPictures<String>()

    /** The link falls behind long after a window switch: the copy made at the switch is of another window. */
    @Test fun aStallNeverShowsACopyFromBeforeTheStreamCameBack() {
        pictures.took("mac", "window A", waiting = true)
        pictures.live("mac"); pictures.uncover()          // window B streams for minutes
        pictures.begin("mac")
        assertNull(pictures.standIn(Picture.SHARP, null))  // the screen's own last frame stays
    }

    @Test fun aStallNeverShowsTheLastSessionsTile() {
        pictures.saved("yesterday")
        pictures.live("mac")
        pictures.saved("yesterday")                        // the reconnect's dial reads it again
        pictures.begin("mac")
        assertNull(pictures.standIn(Picture.SHARP, null))
        assertNull(pictures.standIn(Picture.STALE, null))
    }

    @Test fun aSharpStandInIsNeverTheTile() {
        pictures.saved("yesterday")
        assertNull(pictures.standIn(Picture.SHARP, null))
        assertEquals("yesterday", pictures.standIn(Picture.TILE, null))
        assertEquals("yesterday", pictures.standIn(Picture.STALE, null))
    }

    @Test fun aCopyMadeAsTheScreenGoesCoversTheWait() {
        pictures.live("mac")
        pictures.took("mac", "last frame", waiting = false)
        pictures.begin("mac")
        assertEquals("last frame", pictures.standIn(Picture.STALE, null))
        pictures.took("mac", "later frame", waiting = true)
        assertEquals("later frame", pictures.standIn(Picture.STALE, null))
    }

    /** A pause's copy that comes once the stream is back on screen. */
    @Test fun aCopyThatComesAfterTheStreamIsDropped() {
        val since = pictures.showing
        pictures.live("mac")
        pictures.took("mac", "at the pause", waiting = false, since = since)
        assertFalse(pictures.has("mac"))
    }

    /** A locked Mac's session ends: neither what was kept nor a copy on its way shows during the reconnect. */
    @Test fun aLockedMacsPictureIsForgotten() {
        val since = pictures.showing
        pictures.took("mac", "desktop", waiting = true)
        pictures.forget("mac")
        pictures.took("mac", "desktop", waiting = true, since = since)
        pictures.begin("mac")
        assertNull(pictures.standIn(Picture.STALE, null))
    }

    /** The first picture of a session: the tile fades out over it, and goes for good once it has. */
    @Test fun theTileStaysWhileItFadesOut() {
        pictures.saved("yesterday")
        pictures.live("mac")
        assertEquals("yesterday", pictures.standIn(Picture.TILE, null))
        pictures.uncover()
        assertNull(pictures.standIn(Picture.TILE, null))
    }

    @Test fun aWaitDuringTheTilesFadeDropsIt() {
        pictures.saved("yesterday")
        pictures.live("mac")
        pictures.begin("mac")
        assertNull(pictures.standIn(Picture.STALE, null))
    }

    @Test fun aNewSessionMayShowItsTileAgain() {
        pictures.live("mac")
        pictures.begins()
        pictures.saved("yesterday")
        assertEquals("yesterday", pictures.standIn(Picture.TILE, null))
    }

    @Test fun eachMacKeepsItsOwn() {
        pictures.took("one", "one's", waiting = false)
        pictures.live("two")
        assertTrue(pictures.has("one"))
        pictures.begin("two")
        assertNull(pictures.shown)
    }
}
