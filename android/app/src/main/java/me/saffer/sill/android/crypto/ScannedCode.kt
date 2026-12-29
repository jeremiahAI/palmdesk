package me.saffer.sill.android.crypto

import java.security.MessageDigest
import me.saffer.sill.android.protocol.HostWords

/**
 * What a QR code the camera read means to the screen that scanned it. The code is the Mac's
 * sill://pair link (PairLink): the Mac's key, a one-time 16-byte secret, its name and port, and,
 * for a window the Mac's user opened, its addresses. The secret lives as long as the Mac's pairing
 * window (5 minutes, one device, five wrong tries) and is never logged or kept.
 *
 * Scanning on a Mac's own "Enter the Code" sheet pins the link to that Mac: a code from another
 * Mac (on the next desk, or a photo of someone else's screen) is refused here, before anything is
 * dialed, and the scanner keeps looking.
 */
object ScannedCode {
    sealed class Outcome {
        /** A link to pair with. */
        data class Pair(val link: PairLink) : Outcome()
        /** Not one to act on: the words under the viewfinder. Scanning goes on. */
        data class Refused(val message: String) : Outcome()
    }

    const val NOT_PALMDESK = "That’s not a pairing code from Palmstation or Sill."

    /**
     * `text` as the camera read it. `expectedMac` and `expectedName`: the Mac whose sheet this is
     * (its key from the ask's TLS session, its Bonjour name); null on Add a Mac, where any Mac's
     * code will do.
     */
    fun read(text: String, expectedMac: ByteArray? = null, expectedName: String? = null, expectedOS: String? = null): Outcome {
        if (!text.trim().lowercase().startsWith("sill://")) return Outcome.Refused(NOT_PALMDESK)
        val link = when (val r = PairLink.parse(text)) {
            is PairLink.Companion.Result.Ok -> r.link
            is PairLink.Companion.Result.Failed -> return Outcome.Refused(r.why)
        }
        if (expectedMac != null && !MessageDigest.isEqual(link.fingerprint, expectedMac)) {
            val target = HostWords.thisHost(expectedName, expectedOS)
            val from = if (link.name == expectedName) "another ${HostWords.kind(HostWords.effectiveOS(link.os))}" else link.name
            return Outcome.Refused("That code is from $from. Scan the one on $target.")
        }
        return Outcome.Pair(link)
    }
}
