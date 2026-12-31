package me.saffer.sill.android

import android.content.Intent
import me.saffer.sill.android.files.Shares
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SharesTest {
    private val own = "dev.palmdesk.android"

    @Test fun anotherAppsFilesOnly() {
        assertTrue(Shares.takes("content", "media", own))
        assertTrue(Shares.takes("content", "com.android.providers.downloads.documents", own))
        assertTrue(Shares.takes("content", "dev.palmdesk.androidphotos", own))
        assertFalse(Shares.takes("file", null, own))
        assertFalse(Shares.takes("file", "", own))
        assertFalse(Shares.takes(null, null, own))
        assertFalse(Shares.takes("content", null, own))
        assertFalse(Shares.takes("content", "$own.files", own))
        assertFalse(Shares.takes("content", "0@$own.files", own))
        assertFalse(Shares.takes("CONTENT", "Dev.Palmdesk.Android.files", own))
    }

    @Test fun aShareIsActedOnOnce() {
        val key = Shares.key(60, listOf("content://media/21"))
        fun isNew(restored: Boolean = false, flags: Int = 0, handled: String? = null) = Shares.isNew(restored, flags, key, handled)
        assertTrue(isNew())
        assertTrue(isNew(flags = Intent.FLAG_ACTIVITY_NEW_TASK))
        assertFalse(isNew(restored = true))
        assertFalse(isNew(flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY))
        assertFalse(isNew(handled = key))                      // killed before its state was saved
        assertTrue(isNew(handled = Shares.key(61, listOf("content://media/21"))))    // the same file, shared afresh
        assertTrue(isNew(handled = Shares.key(60, listOf("content://media/22"))))
    }
}
