package me.saffer.sill.android.ui.scan

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import android.util.Size
import android.view.HapticFeedbackConstants
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.FlashlightOff
import androidx.compose.material.icons.filled.FlashlightOn
import androidx.compose.material.icons.filled.NoPhotography
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size as GSize
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.min
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import kotlinx.coroutines.delay
import me.saffer.sill.android.ui.SillColors
import java.util.concurrent.Executors

private val Warning = Color(0xFFFFB15E)

/**
 * The QR scanner, full screen over everything: the camera behind a dimmed screen with one clear
 * square, corner marks, and one line of help ("Point at the code on MacBook Pro"). CameraX and
 * ZXing's core reader, so it works without Google Play services.
 *
 * The camera is asked for the first time the scanner opens (the person just tapped Scan Code). A
 * refusal shows why and offers Settings and the typed code; coming back from Settings with the
 * camera allowed starts it.
 *
 * `onScanned` judges each new code (ScannedCode): words to show under the square, scanning on;
 * or null, taken, and the caller closes the scanner. A refused code is not judged again while it
 * stays in view.
 */
@Composable
fun QrScanner(
    macName: String?,
    onScanned: (String) -> String?,
    onClose: () -> Unit,
    onEnterCode: (() -> Unit)? = null,
) {
    Dialog(
        onDismissRequest = onClose,
        properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        val context = LocalContext.current
        var access by remember { mutableStateOf(cameraAccess(context)) }
        // Counts answers, so a second refusal (now "don't ask again") redraws Refused even though
        // access stays REFUSED: Allow Camera becomes Open Settings.
        var answers by remember { mutableIntStateOf(0) }
        val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            context.getSharedPreferences("scanner", Context.MODE_PRIVATE).edit().putBoolean("asked", true).apply()
            access = if (granted) Access.ALLOWED else Access.REFUSED
            answers++
        }
        LaunchedEffect(Unit) { if (access == Access.NOT_ASKED) ask.launch(Manifest.permission.CAMERA) }
        // Back from Settings: the camera may be allowed now.
        val lifecycle = LocalLifecycleOwner.current.lifecycle
        DisposableEffect(lifecycle) {
            val observer = LifecycleEventObserver { _, e ->
                if (e == Lifecycle.Event.ON_RESUME && cameraAccess(context) == Access.ALLOWED) access = Access.ALLOWED
            }
            lifecycle.addObserver(observer)
            onDispose { lifecycle.removeObserver(observer) }
        }

        Box(Modifier.fillMaxSize().background(Color(0xFF0B0C0D))) {
            when (access) {
                Access.ALLOWED -> LiveScanner(macName, onScanned)
                Access.REFUSED -> key(answers) { Refused(onEnterCode, askAgain = { ask.launch(Manifest.permission.CAMERA) }) }
                Access.NOT_ASKED -> Unit
            }
            Row(
                Modifier.safeDrawingPadding().padding(horizontal = 12.dp, vertical = 8.dp).fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                RoundIcon(Icons.Filled.Close, "Close", onClose)
                Text("Scan Code", color = Color.White, fontSize = 17.sp, fontWeight = FontWeight.SemiBold,
                    textAlign = TextAlign.Center, modifier = Modifier.weight(1f))
                Spacer(Modifier.size(48.dp))
            }
            if (onEnterCode != null && access != Access.REFUSED) {
                Box(Modifier.align(Alignment.BottomCenter).safeDrawingPadding().padding(24.dp).widthIn(max = 480.dp).fillMaxWidth()) {
                    WideButton("Enter Code Instead", primary = false, onClick = onEnterCode)
                }
            }
        }
    }
}

private tailrec fun Context.findActivity(): android.app.Activity? = when (this) {
    is android.app.Activity -> this
    is android.content.ContextWrapper -> baseContext.findActivity()
    else -> null
}

private enum class Access { NOT_ASKED, ALLOWED, REFUSED }

private fun cameraAccess(context: Context): Access {
    if (ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) return Access.ALLOWED
    val asked = context.getSharedPreferences("scanner", Context.MODE_PRIVATE).getBoolean("asked", false)
    return if (asked) Access.REFUSED else Access.NOT_ASKED
}

@Composable
private fun LiveScanner(macName: String?, onScanned: (String) -> String?) {
    val context = LocalContext.current
    val view = LocalView.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val judge by rememberUpdatedState(onScanned)
    var refusal by remember { mutableStateOf<String?>(null) }
    var refusalToken by remember { mutableIntStateOf(0) }
    var taken by remember { mutableStateOf(false) }
    var camera by remember { mutableStateOf<Camera?>(null) }
    var torch by remember { mutableStateOf(false) }
    val lastRefused = remember { arrayOf<String?>(null) }

    LaunchedEffect(refusalToken) {
        if (refusalToken == 0) return@LaunchedEffect
        delay(3000)
        refusal = null
        lastRefused[0] = null
    }

    val previewView = remember { PreviewView(context).apply { scaleType = PreviewView.ScaleType.FILL_CENTER } }
    DisposableEffect(lifecycleOwner) {
        val executor = Executors.newSingleThreadExecutor()
        val decoder = QrDecoder()
        val main = ContextCompat.getMainExecutor(context)
        val future = ProcessCameraProvider.getInstance(context)
        var provider: ProcessCameraProvider? = null
        var disposed = false
        val preview = Preview.Builder().build().also { it.surfaceProvider = previewView.surfaceProvider }
        val analysis = ImageAnalysis.Builder()
            .setResolutionSelector(
                ResolutionSelector.Builder()
                    .setResolutionStrategy(ResolutionStrategy(Size(1280, 720), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER))
                    .build(),
            )
            .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
            .build()
        analysis.setAnalyzer(executor) { image ->
            image.use {
                val plane = it.planes[0]
                val buffer = plane.buffer
                val bytes = ByteArray(buffer.remaining()).also { b -> buffer.get(b) }
                val text = decoder.decode(bytes, it.width, it.height, plane.rowStride) ?: return@use
                main.execute {
                    if (taken || text == lastRefused[0]) return@execute
                    val words = judge(text)
                    if (words == null) {
                        taken = true
                        view.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
                    } else {
                        lastRefused[0] = text
                        refusal = words
                        refusalToken++
                        view.performHapticFeedback(HapticFeedbackConstants.REJECT)
                    }
                }
            }
        }
        future.addListener({
            // Closed before CameraX was ready: binding now would leave the camera on with no scanner.
            if (disposed) return@addListener
            provider = future.get()
            runCatching {
                provider?.unbindAll()
                camera = provider?.bindToLifecycle(lifecycleOwner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
            }.onFailure { refusal = "The camera couldn’t start. Enter the code instead." }
        }, main)
        onDispose {
            disposed = true
            runCatching { camera?.cameraControl?.enableTorch(false) }
            provider?.unbind(preview, analysis)
            analysis.clearAnalyzer()
            executor.shutdown()
        }
    }

    val frameColor by animateColorAsState(
        when { taken -> SillColors.accent; refusal != null -> Warning; else -> Color.White }, label = "frame",
    )
    BoxWithConstraints(Modifier.fillMaxSize()) {
        AndroidView({ previewView }, Modifier.fillMaxSize())
        val side = min(min(maxWidth, maxHeight) * 0.68f, 300.dp)
        val top = (maxHeight - side) / 2 - 24.dp
        val density = LocalDensity.current
        Canvas(Modifier.fillMaxSize().graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen)) {
            val s = with(density) { side.toPx() }
            val t = with(density) { top.toPx() }
            val l = (size.width - s) / 2
            val r = 24.dp.toPx()
            drawRect(Color.Black.copy(alpha = 0.58f))
            drawRoundRect(Color.Transparent, Offset(l, t), GSize(s, s), CornerRadius(r), blendMode = BlendMode.Clear)
            val arm = s * 0.2f
            val path = Path().apply {
                // Each corner: along the top or bottom edge, round the corner, down or up the side.
                moveTo(l, t + arm); lineTo(l, t + r); quadraticTo(l, t, l + r, t); lineTo(l + arm, t)
                moveTo(l + s - arm, t); lineTo(l + s - r, t); quadraticTo(l + s, t, l + s, t + r); lineTo(l + s, t + arm)
                moveTo(l + s, t + s - arm); lineTo(l + s, t + s - r); quadraticTo(l + s, t + s, l + s - r, t + s); lineTo(l + s - arm, t + s)
                moveTo(l + arm, t + s); lineTo(l + r, t + s); quadraticTo(l, t + s, l, t + s - r); lineTo(l, t + s - arm)
            }
            drawPath(path, frameColor, style = Stroke(width = 4.dp.toPx(), cap = StrokeCap.Round))
        }
        Box(
            Modifier.offset(y = top).size(side).align(Alignment.TopCenter)
                .semantics { contentDescription = "Camera. Point it at the code on ${macName ?: "your computer"}." },
        )
        Text(
            text = refusal ?: if (taken) "Pairing…" else "Point at the code on ${macName ?: "your computer"}",
            color = if (refusal != null) Warning else Color.White,
            fontSize = 16.sp, lineHeight = 22.sp, textAlign = TextAlign.Center,
            modifier = Modifier.align(Alignment.TopCenter).offset(y = top + side + 24.dp).padding(horizontal = 32.dp)
                .semantics { liveRegion = LiveRegionMode.Polite },
        )
        if (camera?.cameraInfo?.hasFlashUnit() == true) {
            Box(Modifier.align(Alignment.TopEnd).safeDrawingPadding().padding(horizontal = 12.dp, vertical = 8.dp)) {
                RoundIcon(if (torch) Icons.Filled.FlashlightOn else Icons.Filled.FlashlightOff, if (torch) "Torch off" else "Torch on") {
                    torch = !torch
                    camera?.cameraControl?.enableTorch(torch)
                }
            }
        }
    }
}

@Composable
private fun Refused(onEnterCode: (() -> Unit)?, askAgain: () -> Unit) {
    val context = LocalContext.current
    // Android still lets the app ask (refused once, not "don't ask again"): ask; else Settings.
    val canAsk = context.findActivity()?.shouldShowRequestPermissionRationale(Manifest.permission.CAMERA) == true
    Box(Modifier.fillMaxSize().safeDrawingPadding().padding(24.dp)) {
        Column(
            Modifier.align(Alignment.Center).widthIn(max = 420.dp).padding(bottom = 120.dp),
            horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Box(Modifier.size(72.dp).background(SillColors.surfaceHigh, CircleShape), contentAlignment = Alignment.Center) {
                Icon(Icons.Filled.NoPhotography, null, tint = SillColors.accent, modifier = Modifier.size(32.dp))
            }
            Text("Palmdesk can’t use the camera", color = Color.White, fontSize = 21.sp, fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center)
            Text(if (canAsk) "Allow the camera to scan the code, or type the 12-digit code instead." else "Allow it in Settings to scan, or type the 12-digit code instead.", color = SillColors.secondaryText,
                fontSize = 15.sp, lineHeight = 21.sp, textAlign = TextAlign.Center)
        }
        Column(Modifier.align(Alignment.BottomCenter).widthIn(max = 480.dp).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            if (canAsk) WideButton("Allow Camera", primary = true, onClick = askAgain)
            else WideButton("Open Settings", primary = true) {
                context.startActivity(
                    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null))
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                )
            }
            if (onEnterCode != null) WideButton("Enter Code Instead", primary = false, onClick = onEnterCode)
        }
    }
}

@Composable
internal fun WideButton(text: String, primary: Boolean, enabled: Boolean = true, icon: (@Composable () -> Unit)? = null, onClick: () -> Unit) {
    Button(
        onClick = onClick, enabled = enabled, shape = RoundedCornerShape(14.dp),
        colors = if (primary) ButtonDefaults.buttonColors(containerColor = SillColors.accent, contentColor = Color(0xFF0B1A3D))
        else ButtonDefaults.buttonColors(containerColor = Color.White.copy(alpha = 0.12f), contentColor = Color.White),
        modifier = Modifier.fillMaxWidth().height(52.dp),
    ) {
        if (icon != null) { icon(); Spacer(Modifier.size(10.dp)) }
        Text(text, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
    }
}

@Composable
private fun RoundIcon(icon: androidx.compose.ui.graphics.vector.ImageVector, label: String, onClick: () -> Unit) {
    IconButton(
        onClick = onClick, modifier = Modifier.size(48.dp),
        colors = IconButtonDefaults.iconButtonColors(containerColor = Color.Black.copy(alpha = 0.45f), contentColor = Color.White),
    ) { Icon(icon, label, Modifier.size(22.dp)) }
}
