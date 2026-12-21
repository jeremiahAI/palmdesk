package me.saffer.sill.android.client

/** Times are monotonic milliseconds. */
class DelayedShow(private val delay: Long, private val minimum: Long = 500) {
    private var started: Long? = null
    private var shown: Long? = null

    fun update(waiting: Boolean, now: Long): Boolean {
        if (waiting) {
            if (started == null) started = now
            if (shown == null && now - started!! >= delay) shown = now
        } else {
            started = null
            if (shown?.let { now - it >= minimum } == true) shown = null
        }
        return shown != null
    }
}

class QuietLoading {
    enum class Wait { FIRST, LINK, SOURCE, SCALE, INTERRUPTED, UNLOCK, APP }
    enum class Indicator { NONE, PILL, QUIET_PILL, HAIRLINE, CARD }
    enum class Picture { NONE, STALE, THUMBNAIL, SHARP, TILE }
    data class Draw(val indicator: Indicator, val picture: Picture, val crossfade: Boolean)

    var wait: Wait? = null
        private set
    private var started = 0L
    private var picture = Picture.NONE
    private var fadingAt: Long? = null
    private var sourceArrived = false
    private var pill = DelayedShow(400)
    private var line = DelayedShow(300)
    private var lastQuiet = false

    fun start(kind: Wait, now: Long, hasPicture: Boolean, thumbnail: Boolean = false) {
        if (kind == wait && kind in listOf(Wait.FIRST, Wait.LINK, Wait.INTERRUPTED)) return
        wait = kind
        sourceArrived = false
        started = now
        fadingAt = null
        picture = when {
            kind == Wait.FIRST && !hasPicture -> Picture.TILE
            kind == Wait.LINK -> Picture.STALE
            thumbnail -> Picture.THUMBNAIL
            hasPicture || kind != Wait.FIRST -> Picture.SHARP
            else -> Picture.NONE
        }
        pill.update(kind == Wait.LINK, now)
        line.update(kind in pictureWaits, now)
    }

    fun pictureInterrupted(now: Long, hasPicture: Boolean) {
        if (wait == null) start(Wait.INTERRUPTED, now, hasPicture)
    }

    fun sourceArrived() { sourceArrived = true }

    fun firstFrame(now: Long) {
        if (wait == null) return
        wait = null
        if (picture != Picture.NONE) fadingAt = now
    }

    fun needsTick(now: Long): Boolean = fadingAt != null ||
        wait in pictureWaits && (now - started <= 300 || wait == Wait.SCALE || wait == Wait.SOURCE && !sourceArrived) ||
        wait == Wait.APP || wait == Wait.LINK && now - started <= 400

    fun clear() {
        wait = null
        picture = Picture.NONE
        fadingAt = null
        pill = DelayedShow(400)
        line = DelayedShow(300)
        lastQuiet = false
    }

    fun draw(now: Long, quiet: Boolean = false, reduceMotion: Boolean = false): Draw {
        val timeout = when (wait) {
            Wait.SOURCE -> if (sourceArrived) null else 4000L
            Wait.APP -> 4000L
            Wait.SCALE -> 3000L
            else -> null
        }
        if (timeout != null && now - started >= timeout) {
            wait = null
            picture = Picture.NONE
        }
        if (fadingAt?.let { reduceMotion || now - it >= 220 } == true) {
            picture = Picture.NONE
            fadingAt = null
        }
        if (wait == Wait.LINK) lastQuiet = quiet
        val showPill = pill.update(wait == Wait.LINK, now)
        val showLine = line.update(wait in pictureWaits, now)
        val indicator = when {
            wait == Wait.FIRST -> Indicator.CARD
            showPill -> if (lastQuiet) Indicator.QUIET_PILL else Indicator.PILL
            showLine -> Indicator.HAIRLINE
            else -> Indicator.NONE
        }
        return Draw(indicator, picture, fadingAt != null)
    }

    companion object {
        private val pictureWaits = setOf(Wait.SOURCE, Wait.SCALE, Wait.INTERRUPTED, Wait.APP)
    }
}
