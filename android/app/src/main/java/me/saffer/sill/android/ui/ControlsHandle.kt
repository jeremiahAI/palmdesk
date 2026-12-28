package me.saffer.sill.android.ui

import android.graphics.RectF
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.mandatorySystemGestures
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Apps
import androidx.compose.material.icons.filled.FullscreenExit
import androidx.compose.material.icons.filled.Keyboard
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import me.saffer.sill.android.client.MicController
import me.saffer.sill.android.client.MicUi
import me.saffer.sill.android.ui.ControlsHandlePolicy.isSide
import kotlin.math.roundToInt

/**
 * The handle's rectangle in the window, for FullScreenControls: a touch that starts on it is the handle's,
 * never the left edge's swipe in. Main thread.
 */
object ControlsHandleArea { var rect: RectF? = null }

private val PILL_LONG = 52.dp
private val PILL_SHORT = 22.dp
private val PILL_TOUCH = 44.dp
private val ROW_BUTTON = 52.dp
/** Keyboard, Apps, Zoom, Text Size, Exit Full Screen, Settings; and Mic where the Mac takes one. */
private const val ROW_COUNT = 6
private val EDGE_MARGIN = 4.dp
private val ROW_GAP = 8.dp

/**
 * Full screen's controls handle (iOS: ControlsHandle in FullScreen.swift, the same design): a small
 * see-through pill on an edge. Drag it to any edge and it snaps there, remembered on this device; idle 3 s,
 * it fades. A tap opens a row of Keyboard, Apps, Zoom, Text Size, Exit Full Screen and Settings; a tap anywhere else
 * closes the row. Kept clear of the gesture bar and the camera cutout.
 */
@Composable
fun ControlsHandle(
    spot: ControlsHandlePolicy.Spot,
    onSpot: (ControlsHandlePolicy.Spot) -> Unit,
    keyboardUp: Boolean,
    zoomScale: Double,
    onKeyboard: () -> Unit,
    onApps: () -> Unit,
    onZoom: () -> Unit,
    /** Text size (TextScale): its title (the size, or "Aa" while the window is left alone), and whether it applies. */
    scaleTitle: String,
    scaleEnabled: Boolean,
    onScale: () -> Unit,
    mic: MicController?,
    onExit: () -> Unit,
    onSettings: () -> Unit,
) {
    val density = LocalDensity.current
    val direction = LocalLayoutDirection.current
    val keepClear = WindowInsets.mandatorySystemGestures.union(WindowInsets.displayCutout)
    val clear = with(density) {
        ControlsHandlePolicy.Insets(
            left = keepClear.getLeft(this, direction).toFloat(), top = keepClear.getTop(this).toFloat(),
            right = keepClear.getRight(this, direction).toFloat(), bottom = keepClear.getBottom(this).toFloat())
    }
    var open by remember { mutableStateOf(false) }
    var drag by remember { mutableStateOf<Offset?>(null) }
    var touchedAt by remember { mutableLongStateOf(System.currentTimeMillis()) }
    var faded by remember { mutableStateOf(false) }
    LaunchedEffect(touchedAt, open) {
        faded = false
        if (open) return@LaunchedEffect
        delay(ControlsHandlePolicy.FADE_AFTER_MS)
        faded = ControlsHandlePolicy.faded(System.currentTimeMillis() - touchedAt, open)
    }
    val alpha by animateFloatAsState(
        if (faded) ControlsHandlePolicy.FADED_ALPHA else ControlsHandlePolicy.SHOWN_ALPHA, tween(if (faded) 600 else 150), label = "handle")
    DisposableEffect(Unit) { onDispose { ControlsHandleArea.rect = null } }

    BoxWithConstraints(Modifier.fillMaxSize()) {
        val w = constraints.maxWidth.toFloat()
        val h = constraints.maxHeight.toFloat()
        val px = { d: androidx.compose.ui.unit.Dp -> with(density) { d.toPx() } }
        // While dragged, the pill lies along the edge nearest the finger.
        val shown = drag?.let { ControlsHandlePolicy.snap(it.x, it.y, w, h) } ?: spot
        val (pw, ph) = ControlsHandlePolicy.size(shown.edge, px(PILL_LONG), px(PILL_SHORT))
        // The touch target is larger than the pill drawn.
        val (tw, th) = ControlsHandlePolicy.size(shown.edge, px(PILL_LONG) + px(8.dp), px(PILL_TOUCH))
        val (rx, ry) = drag?.let { (it.x - tw / 2) to (it.y - th / 2) }
            ?: ControlsHandlePolicy.place(spot, w, h, tw, th, clear, px(EDGE_MARGIN))

        if (open) Box(Modifier.fillMaxSize().pointerInput(Unit) { detectTapGestures { open = false; touchedAt = System.currentTimeMillis() } })

        Box(
            Modifier.offset { IntOffset(rx.roundToInt(), ry.roundToInt()) }
                .size(with(density) { tw.toDp() }, with(density) { th.toDp() })
                .onGloballyPositioned { c -> c.boundsInWindow().let { ControlsHandleArea.rect = RectF(it.left, it.top, it.right, it.bottom) } }
                .pointerInput(w, h) {
                    detectTapGestures { open = !open; touchedAt = System.currentTimeMillis() }
                }
                .pointerInput(w, h, spot) {
                    detectDragGestures(
                        onDragStart = { at -> open = false; drag = Offset(rx + at.x, ry + at.y); touchedAt = System.currentTimeMillis() },
                        onDrag = { change, amount -> change.consume(); drag = drag?.plus(amount) },
                        onDragEnd = { drag?.let { onSpot(ControlsHandlePolicy.snap(it.x, it.y, w, h)) }; drag = null; touchedAt = System.currentTimeMillis() },
                        onDragCancel = { drag = null },
                    )
                }
                .semantics {
                    contentDescription = "Palmdesk’s controls"
                    onClick(if (open) "Close" else "Open") { open = !open; touchedAt = System.currentTimeMillis(); true }
                },
            contentAlignment = Alignment.Center,
        ) {
            Box(Modifier.size(with(density) { pw.toDp() }, with(density) { ph.toDp() }).alpha(alpha)
                .clip(RoundedCornerShape(50)).background(Color(0xB3202226))
                .border(1.dp, Color(0x40FFFFFF), RoundedCornerShape(50)), contentAlignment = Alignment.Center) {
                // Three grip dots across the pill's long side.
                val dots: @Composable () -> Unit = { repeat(3) { Box(Modifier.size(3.dp).clip(RoundedCornerShape(50)).background(Color(0xCCFFFFFF))) } }
                if (shown.edge.isSide) Column(verticalArrangement = Arrangement.spacedBy(4.dp)) { dots() }
                else Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) { dots() }
            }
        }

        val count = ROW_COUNT + if (mic != null) 1 else 0
        // Seven do not fit a phone upright at full size.
        val button = minOf(ROW_BUTTON, (maxWidth - ROW_GAP * 2 - 8.dp * 2 - 4.dp * (count - 1)) / count)
        val rw = px(button) * count + px(8.dp) * 2 + px(4.dp) * (count - 1)
        val rh = px(ROW_BUTTON) + px(8.dp) * 2
        val (ox, oy) = ControlsHandlePolicy.rowPlace(spot.edge, rx, ry, tw, th, rw, rh, w, h, clear, px(ROW_GAP))
        AnimatedVisibility(open && drag == null, enter = fadeIn(tween(120)) + scaleIn(initialScale = 0.92f),
            exit = fadeOut(tween(100)) + scaleOut(targetScale = 0.92f),
            modifier = Modifier.offset { IntOffset(ox.roundToInt(), oy.roundToInt()) }) {
            Row(Modifier.clip(RoundedCornerShape(18.dp)).background(Color(0xF5202226))
                .border(1.dp, Color(0x33FFFFFF), RoundedCornerShape(18.dp)).padding(8.dp),
                horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                val act = { f: () -> Unit -> { open = false; touchedAt = System.currentTimeMillis(); f() } }
                HandleButton(Icons.Filled.Keyboard, if (keyboardUp) "Hide Keyboard" else "Keyboard", lit = keyboardUp, width = button, onClick = act(onKeyboard))
                if (mic != null) {
                    val on = mic.state == MicUi.On || mic.state == MicUi.Held || mic.state == MicUi.Connecting
                    HandleButton(MicLook.of(mic.state).icon, "Mic, ${MicLook.spoken(mic.state, mic.mode)}", lit = on, width = button,
                        hint = if (on) "Turn off" else "Turn on", onClick = act(mic::tap))
                }
                HandleButton(Icons.Filled.Apps, "Apps", width = button, onClick = act(onApps))
                HandleButton(null, "Zoom", label = ControlsHandlePolicy.zoomLabel(zoomScale), lit = zoomScale > 1.0 + 1e-3, width = button,
                    hint = if (zoomScale > 1.0 + 1e-3) "Back to 1×" else "Zoom to 2×", onClick = act(onZoom))
                // "Aa" whatever the size, not its "1×" next to Zoom's; the size is in its spoken name.
                HandleButton(null, "Text Size, $scaleTitle", label = "Aa", enabled = scaleEnabled, width = button,
                    hint = if (scaleEnabled) "Change the window's text size" else null, onClick = act(onScale))
                HandleButton(Icons.Filled.FullscreenExit, "Exit Full Screen", width = button, onClick = act(onExit))
                HandleButton(Icons.Filled.Tune, "Settings", width = button, onClick = act(onSettings))
            }
        }
    }
}

@Composable
private fun HandleButton(icon: ImageVector?, description: String, lit: Boolean = false, label: String? = null,
                         enabled: Boolean = true, hint: String? = null, width: androidx.compose.ui.unit.Dp = ROW_BUTTON, onClick: () -> Unit) {
    Box(
        Modifier.size(width, ROW_BUTTON).clip(RoundedCornerShape(12.dp)).alpha(if (enabled) 1f else 0.45f)
            .background(if (lit) SillColors.accent.copy(alpha = 0.25f) else Color.Transparent)
            .clickable(enabled = enabled, onClickLabel = hint, onClick = onClick)
            .semantics { contentDescription = description },
        contentAlignment = Alignment.Center,
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            val tint = if (lit) SillColors.accent else Color.White
            if (icon != null) Icon(icon, null, Modifier.size(22.dp), tint = tint)
            else Text(label ?: description, fontWeight = FontWeight.SemiBold, fontSize = 15.sp, color = tint)
            Text(if (description == "Exit Full Screen") "Exit" else description.removePrefix("Hide ").substringBefore(", "), fontSize = 9.sp,
                color = SillColors.secondaryText, maxLines = 1)
        }
    }
}
