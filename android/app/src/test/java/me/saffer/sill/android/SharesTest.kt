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
        assertTrue(Shares.isNew(restored = false, flags = 0))
        assertTrue(Shares.isNew(restored = false, flags = Intent.FLAG_ACTIVITY_NEW_TASK))
        assertFalse(Shares.isNew(restored = true, flags = 0))
        assertFalse(Shares.isNew(restored = false, flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY))
    }
}
