package me.saffer.sill.android

import android.content.Intent
import android.os.Bundle
import android.util.Log
import android.view.WindowManager
import androidx.fragment.app.FragmentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import me.saffer.sill.android.client.SillClient
import me.saffer.sill.android.crypto.PairLink
import me.saffer.sill.android.ui.ConnectScreen
import me.saffer.sill.android.ui.SillTheme
import me.saffer.sill.android.ui.StreamScreen

class MainActivity : FragmentActivity() {
    private lateinit var client: SillClient
    private var fullScreen by mutableStateOf(false)
    private var streaming = false
    private lateinit var fullScreenControls: me.saffer.sill.android.ui.FullScreenControls

    private fun changeFullScreen(on: Boolean) {
        fullScreen = on
        if (::client.isInitialized) client.controlsHiddenChanged(on)
        fullScreenControls.enabled = on
        immersive(streaming)
    }

    override fun dispatchTouchEvent(event: android.view.MotionEvent): Boolean =
        if (::fullScreenControls.isInitialized) fullScreenControls.dispatch(event) { super.dispatchTouchEvent(it) }
        else super.dispatchTouchEvent(event)

    private val askForMic = registerForActivityResult(androidx.activity.result.contract.ActivityResultContracts.RequestPermission()) { granted ->
        client.phoneMic.answered(granted, mayAskAgain = shouldShowRequestPermissionRationale(android.Manifest.permission.RECORD_AUDIO))
        client.onCovered(false)   // its prompt took the focus, and the answer comes before that is back
        client.mic.answered(granted)
    }

    /** A sill://pair link another app handed over: always confirmed first (iOS does the same). */
    private var pendingLink by mutableStateOf<String?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        client = SillClient.get(this)
        fullScreenControls = me.saffer.sill.android.ui.FullScreenControls(this,
            shakeEnabled = { client.shakeShowsControls }, showControls = { changeFullScreen(false) })
        changeFullScreen(savedInstanceState?.getBoolean("fullScreen") == true)
        client.phoneMic.prompt = { askForMic.launch(android.Manifest.permission.RECORD_AUDIO) }
        if (client.clipboard == null) client.clipboard = me.saffer.sill.android.clipboard.ClipboardSync(applicationContext)
        if (client.files == null) client.files = me.saffer.sill.android.files.DeviceFiles(applicationContext)
        if (client.sound == null) client.sound = me.saffer.sill.android.audio.MacSound(applicationContext).also { it.onHeadphonesOut = client::headphonesOut }
        handle(intent, launch = true, restored = savedInstanceState != null)
        setContent {
            SillTheme {
                androidx.compose.material3.Surface(color = androidx.compose.ui.graphics.Color.Black, contentColor = androidx.compose.ui.graphics.Color.White) {
                    SillApp(client, pendingLink, onLinkAnswered = { pendingLink = null }, onStreaming = { streaming = it; if (!it) changeFullScreen(false); immersive(it) }, onHoldAwake = ::holdAwake,
                        fullScreen = fullScreen, onFullScreen = ::changeFullScreen)
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    override fun onStart() {
        super.onStart()
        client.onForeground()
        started = true
        window.decorView.postDelayed(lookOver, 300)
        fullScreenControls.start()
    }

    /**
     * Whether anything is over Palmdesk. A window of its own (a sheet, a menu) has the focus instead of this one, and
     * only this one is told, so it is looked at again until the focus is back here. Once is not enough to count: the
     * focus is nobody's for a moment as it moves from one to the other.
     */
    private var started = false
    private var misses = 0
    private val lookOver = object : Runnable {
        override fun run() {
            window.decorView.removeCallbacks(this)
            val focused = android.view.inspector.WindowInspector.getGlobalWindowViews().any { it.hasWindowFocus() }
            val inFront = me.saffer.sill.android.protocol.MicrophonePolicy.inFront(started, focused, isInMultiWindowMode)
            misses = if (inFront) 0 else misses + 1
            if (inFront) client.onCovered(false) else if (misses > 1) client.onCovered(true)
            if (!hasWindowFocus() && started) window.decorView.postDelayed(this, 300)
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) immersive(streaming)
        lookOver.run()
        (client.clipboard as? me.saffer.sill.android.clipboard.ClipboardSync)?.onFocusChanged(hasFocus)
    }

    override fun onResume() {
        super.onResume()
        client.onResuming()
    }

    override fun onPause() {
        client.onPausing()
        super.onPause()
    }

    override fun onStop() {
        started = false
        fullScreenControls.stop()
        super.onStop()
        client.onStopped(changingConfigurations = isChangingConfigurations)
        if (isChangingConfigurations) client.onConfigurationLeaving()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        outState.putBoolean("fullScreen", fullScreen)
        super.onSaveInstanceState(outState)
    }

    /** `launch`: the intent the activity was made with, which an earlier run of it may have acted on already. */
    private fun handle(intent: Intent?, launch: Boolean = false, restored: Boolean = false) {
        intent ?: return
        intent.data?.takeIf { it.scheme == "sill" }?.let { pendingLink = it.toString() }
        // Shared from another app: any file, one or many (DeviceFiles.share).
        if (intent.action == Intent.ACTION_SEND || intent.action == Intent.ACTION_SEND_MULTIPLE) {
            val uris = if (intent.action == Intent.ACTION_SEND)
                listOfNotNull(androidx.core.content.IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, android.net.Uri::class.java))
            else androidx.core.content.IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, android.net.Uri::class.java).orEmpty()
            if (!launch || newLaunchShare(intent, uris, restored)) client.files?.share(uris.filter { me.saffer.sill.android.files.Shares.takes(it.scheme, it.authority, packageName) })
        }
        if (!BuildConfig.DEBUG) return
        // DEBUG only: drive pairing and connecting from adb (the iOS harness's -SillPairURL and -SillConnect).
        if (intent.getBooleanExtra("forget", false)) client.savedMacs.forEach { client.forget(it) }
        intent.getStringExtra("pairUrl")?.let { Log.i("Palmdesk", "debug: pairing by link"); client.pairWithLink(it, intent.getStringExtra("pairAddress")) }
        val code = intent.getStringExtra("pairCode")
        val address = intent.getStringExtra("pairAddress")
        if (code != null && address != null && intent.getStringExtra("pairUrl") == null) client.pairWithCode(address, code)
        if (intent.getBooleanExtra("connect", false)) client.savedMacs.firstOrNull()?.let { client.connect(it) }
        if (intent.hasExtra("hud")) client.setHud(intent.getBooleanExtra("hud", false))
        intent.getStringExtra("serviceType")?.let { type ->
            client.debugDiscovery(type, intent.getStringExtra("homeOverride")?.let { me.saffer.sill.android.net.Endpoint.parse(it, 0) })
        }
        intent.getStringExtra("tapHome")?.let { name -> client.homeMacs.firstOrNull { it.serviceName.startsWith(name) }?.let(client::tapHome) }
        intent.getStringExtra("homeCode")?.let { client.pairHomeCode(it) }
    }

    /** Whether the launch intent's share is new (Shares.isNew), remembered at once if so. */
    private fun newLaunchShare(intent: Intent, uris: List<android.net.Uri>, restored: Boolean): Boolean {
        val prefs = getSharedPreferences("shares", MODE_PRIVATE)
        val key = me.saffer.sill.android.files.Shares.key(taskId, uris.map { it.toString() })
        if (!me.saffer.sill.android.files.Shares.isNew(restored, intent.flags, key, prefs.getString("handled", null))) return false
        prefs.edit().putString("handled", key).commit()     // on disk before anything goes, whatever ends the process
        return true
    }

    /** While streaming: no system bars (a swipe brings them back for a moment). */
    private fun immersive(on: Boolean) {
        val c = WindowCompat.getInsetsController(window, window.decorView)
        if (on) {
            c.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            c.hide(WindowInsetsCompat.Type.systemBars())
        } else {
            c.show(WindowInsetsCompat.Type.systemBars())
        }
    }

    /**
     * The screen stays on while a stream is used (DeviceIdlePolicy): until 10 minutes after the last
     * use, then the device's own screen timeout applies, and the session ends as it always did.
     */
    private fun holdAwake(on: Boolean) {
        if (on) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }
}

@Composable
fun SillApp(client: SillClient, pendingLink: String?, onLinkAnswered: () -> Unit, onStreaming: (Boolean) -> Unit, onHoldAwake: (Boolean) -> Unit, fullScreen: Boolean = false, onFullScreen: (Boolean) -> Unit = {}) {
    val phase = client.phase
    val streaming = phase is SillClient.Phase.Streaming || (phase is SillClient.Phase.Connecting && phase.reconnecting)
    LaunchedEffect(streaming) { onStreaming(streaming) }
    val holdAwake = client.holdAwake
    LaunchedEffect(holdAwake) { onHoldAwake(holdAwake) }
    androidx.compose.foundation.layout.Box {
        if (streaming) StreamScreen(client, fullScreen, onFullScreen) else ConnectScreen(client)
        me.saffer.sill.android.files.FilesCardHost(client, androidx.compose.ui.Modifier.align(androidx.compose.ui.Alignment.TopCenter))
    }

    if (pendingLink != null) {
        val name = (PairLink.parse(pendingLink) as? PairLink.Companion.Result.Ok)?.link?.name
        AlertDialog(
            onDismissRequest = onLinkAnswered,
            title = { Text(if (name != null) "Pair with $name?" else "Not a pairing link from Palmstation or Sill") },
            text = { Text(if (name != null) "A link asks this device to pair with $name. Pair only if you opened it from your own computer." else "The link couldn’t be read.") },
            confirmButton = {
                if (name != null) TextButton(onClick = { onLinkAnswered(); client.pairWithLink(pendingLink) }) { Text("Pair") }
            },
            dismissButton = { TextButton(onClick = onLinkAnswered) { Text("Cancel") } },
        )
    }
}
