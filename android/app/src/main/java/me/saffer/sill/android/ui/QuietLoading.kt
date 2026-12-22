package me.saffer.sill.android.ui

import android.provider.Settings
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.*
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ColorMatrix
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import me.saffer.sill.android.client.DelayedShow

@Composable
fun reduceMotion(): Boolean = Settings.Global.getFloat(
    LocalContext.current.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f
) == 0f

@Composable
fun delayedVisible(waiting: Boolean, delayMs: Long = 300): Boolean {
    val timing = remember { DelayedShow(delayMs) }
    var visible by remember { mutableStateOf(false) }
    LaunchedEffect(waiting) {
        do {
            visible = timing.update(waiting, android.os.SystemClock.elapsedRealtime())
            if (visible == waiting) break
            delay(20)
        } while (true)
    }
    return visible
}

@Composable
fun LoadingPill(text: String, quiet: Boolean, onTryNow: () -> Unit, onDisconnect: () -> Unit,
                modifier: Modifier = Modifier, visible: Boolean = true) {
    val reduced = reduceMotion()
    val duration = if (reduced) 0 else 200
    val slide = with(LocalDensity.current) { 4.dp.roundToPx() }
    AnimatedVisibility(visible, modifier,
        enter = fadeIn(tween(duration, easing = LinearOutSlowInEasing)) +
            slideInVertically(tween(duration, easing = LinearOutSlowInEasing)) { if (reduced) 0 else -slide },
        exit = fadeOut(tween(duration, easing = LinearOutSlowInEasing))) {
        val shape = RoundedCornerShape(18.dp)
        Column(Modifier.widthIn(max = 400.dp).shadow(18.dp, shape).clip(shape)
            .background(Color(0xF0202226)).border(1.dp, Color.White.copy(alpha = .08f), shape)
            .padding(start = 10.dp, end = 12.dp, top = 7.dp, bottom = 7.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (quiet) Text("☾", color = SillColors.accent, fontSize = 16.sp)
                else LoadingArc(12)
                Text(text, color = Color.White, fontSize = 13.sp)
            }
            if (quiet) Row(Modifier.align(Alignment.End), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Box(Modifier.height(32.dp).clip(RoundedCornerShape(16.dp)).clickable(onClick = onDisconnect)
                    .padding(horizontal = 12.dp), contentAlignment = Alignment.Center) {
                    Text("Disconnect", color = SillColors.secondaryText, fontSize = 13.sp)
                }
                Box(Modifier.height(32.dp).clip(RoundedCornerShape(16.dp)).background(SillColors.accent)
                    .clickable(onClick = onTryNow).padding(horizontal = 12.dp), contentAlignment = Alignment.Center) {
                    Text("Try now", color = Color(0xFF0B1A3D), fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                }
            }
        }
    }
}

@Composable
private fun LoadingArc(diameter: Int) {
    if (reduceMotion()) CircularProgressIndicator(progress = { .25f }, modifier = Modifier.size(diameter.dp),
        color = SillColors.accent, trackColor = SillColors.accent.copy(alpha = .25f), strokeWidth = 2.dp)
    else CircularProgressIndicator(Modifier.size(diameter.dp), color = SillColors.accent,
        trackColor = SillColors.accent.copy(alpha = .25f), strokeWidth = 2.dp)
}

@Composable
fun Hairline(visible: Boolean, modifier: Modifier = Modifier) {
    val reduced = reduceMotion()
    AnimatedVisibility(visible, modifier, enter = fadeIn(tween(if (reduced) 0 else 200)),
        exit = fadeOut(tween(if (reduced) 0 else 200))) {
        val position = if (reduced) .34f else {
            val transition = rememberInfiniteTransition(label = "loading")
            val value by transition.animateFloat(-.32f, 1f,
                infiniteRepeatable(tween(1100, easing = FastOutSlowInEasing)), label = "segment")
            value
        }
        Canvas(Modifier.fillMaxWidth().height(2.dp).clip(RoundedCornerShape(0.dp))) {
            drawRect(SillColors.accent, Offset(size.width * position, 0f), Size(size.width * .32f, size.height))
        }
    }
}

@Composable
fun BlockingCard(mac: String, line: String, onCancel: () -> Unit, modifier: Modifier = Modifier) {
    val shape = RoundedCornerShape(14.dp)
    Column(modifier.clip(shape).background(SillColors.bar.copy(alpha = .92f))
        .border(1.dp, Color.White.copy(alpha = .08f), shape).padding(horizontal = 20.dp, vertical = 16.dp),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        LoadingArc(20)
        Text("Connecting to $mac", fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
        Text(line, color = SillColors.secondaryText, fontSize = 13.sp)
        TextButton(onClick = onCancel) { Text("Cancel", color = SillColors.accent) }
    }
}

fun staleFilter(amount: Float = 1f): ColorFilter = pictureFilter(1f - .38f * amount, 1f - .4f * amount)
fun tileFilter(): ColorFilter = pictureFilter(.45f, 1f)

private fun pictureFilter(brightness: Float, saturation: Float): ColorFilter {
    val matrix = ColorMatrix().apply { setToSaturation(saturation) }
    for (row in 0..2) for (column in 0..3) matrix[row, column] *= brightness
    return ColorFilter.colorMatrix(matrix)
}
