package me.saffer.sill.android

import me.saffer.sill.android.client.DelayedShow
import me.saffer.sill.android.client.QuietLoading
import me.saffer.sill.android.client.QuietLoading.Indicator
import me.saffer.sill.android.client.QuietLoading.Picture
import me.saffer.sill.android.client.QuietLoading.Wait
import org.junit.Assert.*
import org.junit.Test

class QuietLoadingTest {
    @Test fun shortWaitNeverShowsAndVisibleWaitLingers() {
        val show = DelayedShow(300)
        assertFalse(show.update(true, 0))
        assertFalse(show.update(false, 299))
        assertFalse(show.update(true, 400))
        assertTrue(show.update(true, 700))
        assertTrue(show.update(false, 1199))
        assertFalse(show.update(false, 1200))
    }

    @Test fun reconnectKeepsStalePictureThroughQuietAndFadesAfterFrame() {
        val state = QuietLoading()
        state.start(Wait.LINK, 0, true)
        assertEquals(QuietLoading.Draw(Indicator.NONE, Picture.STALE, false), state.draw(399))
        assertEquals(Indicator.PILL, state.draw(400).indicator)
        assertEquals(Indicator.QUIET_PILL, state.draw(1000, quiet = true).indicator)
        state.firstFrame(1100)
        assertTrue(state.draw(1100).crossfade)
        assertEquals(Picture.STALE, state.draw(1319).picture)
        assertEquals(Picture.NONE, state.draw(1320).picture)
    }

    @Test fun appLaunchShowsHairlineOverLivePictureAfterDrawerCloses() {
        val state = QuietLoading()
        state.start(Wait.APP, 0, true)
        assertEquals(QuietLoading.Draw(Indicator.NONE, Picture.SHARP, false), state.draw(299))
        assertEquals(QuietLoading.Draw(Indicator.HAIRLINE, Picture.SHARP, false), state.draw(300))
        assertEquals(QuietLoading.Draw(Indicator.NONE, Picture.NONE, false), state.draw(4000))
    }

    @Test fun firstConnectionUsesCardAndTileUntilFrame() {
        val state = QuietLoading()
        state.start(Wait.FIRST, 0, false)
        assertEquals(QuietLoading.Draw(Indicator.CARD, Picture.TILE, false), state.draw(0))
        state.firstFrame(100)
        assertEquals(Picture.NONE, state.draw(100, reduceMotion = true).picture)
    }

    @Test fun confirmedSourceKeepsItsThumbnailUntilPictureArrives() {
        val state = QuietLoading()
        state.start(Wait.SOURCE, 0, true, thumbnail = true)
        state.sourceArrived()
        assertEquals(Picture.THUMBNAIL, state.draw(4000).picture)
        state.firstFrame(5000)
        assertTrue(state.draw(5000).crossfade)
        assertEquals(Picture.NONE, state.draw(5220).picture)
    }

    @Test fun windowThumbnailAndSharpResizeHaveFallbacks() {
        val state = QuietLoading()
        state.start(Wait.SOURCE, 0, true, thumbnail = true)
        assertEquals(Picture.THUMBNAIL, state.draw(299).picture)
        assertEquals(Indicator.HAIRLINE, state.draw(300).indicator)
        assertEquals(Picture.NONE, state.draw(4000).picture)
        state.start(Wait.SCALE, 5000, true)
        state.pictureInterrupted(5100, true)
        assertEquals(Picture.SHARP, state.draw(5300).picture)
        assertEquals(Picture.NONE, state.draw(8000).picture)
    }
}
