package me.saffer.sill.android.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material.icons.filled.Mic
import androidx.compose.material.icons.filled.MicOff
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import me.saffer.sill.android.audio.MicMode
import me.saffer.sill.android.client.MicController
import me.saffer.sill.android.client.MicUi

/** The Mic button's words and colours in each state. */
object MicLook {
    val ON_TEXT = SillColors.pine
    val HELD = Color(0xFFFFCF66)

    class Look(val icon: ImageVector, val fill: Color?, val tint: Color, val label: String)

    /** `fill`: null keeps the button's own background. */
    fun of(state: MicUi): Look = when (state) {
        MicUi.On -> Look(Icons.Filled.Mic, SillColors.accent, ON_TEXT, "Mic on")
        MicUi.Asking, MicUi.Connecting -> Look(Icons.Filled.Mic, SillColors.accent.copy(alpha = 0.25f), SillColors.accent, "Mic")
        MicUi.Held -> Look(Icons.Filled.Mic, Color(0xFF4A3A16), HELD, "Mic")
        MicUi.NotSetUp, MicUi.Denied -> Look(Icons.Filled.MicOff, null, SillColors.secondaryText, "Mic")
        is MicUi.Off, MicUi.Hidden -> Look(Icons.Filled.Mic, null, SillColors.snow, "Mic")
    }

    fun name(mode: MicMode) = if (mode == MicMode.CALL) "Call" else "Clean"
    fun about(mode: MicMode) = if (mode == MicMode.CALL) "Removes echo" else "For recording. Sound plays on headphones only"

    /** What a screen reader says after "Mic". */
    fun spoken(state: MicUi, mode: MicMode) = when (state) {
        MicUi.On -> "On, ${name(mode)}"
        MicUi.Asking, MicUi.Connecting -> "Connecting"
        MicUi.Held -> "Reconnecting"
        MicUi.NotSetUp -> "Not set up on your Mac"
        MicUi.Denied -> "Not allowed"
        is MicUi.Off, MicUi.Hidden -> "Off, ${name(mode)}"
    }

    fun words(said: MicController.Said) = when (said) {
        MicController.Said.ON -> "Mic on"
        MicController.Said.OFF_BY_YOU -> "Mic off. Your Mac is back on its own mic, so a call can still hear you."
        MicController.Said.OFF -> "Mic off. Your Mac is back on its own mic."
        MicController.Said.OFF_ANOTHER -> "Mic off. Another device is your Mac’s mic now."
        MicController.Said.FAILED -> "The mic didn’t turn on. Try again."
        MicController.Said.NOT_PAIRED -> "Pair this device with your Mac to use its mic."
        MicController.Said.NOT_SET_UP -> "Set up the mic on your Mac first: Palmstation › Settings › Streaming."
        MicController.Said.NOT_ALLOWED -> "Palmstation isn’t allowed to use the mic."
    }
}

/** A tap turns Mic on or off; a hold opens Call and Clean. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun MicTap(mic: MicController, modifier: Modifier, content: @Composable () -> Unit) {
    var menu by remember { mutableStateOf(false) }
    Box(
        modifier.combinedClickable(role = Role.Button, onLongClickLabel = "Choose Call or Clean", onLongClick = { menu = true }, onClick = mic::tap)
            .semantics { contentDescription = "Mic"; stateDescription = MicLook.spoken(mic.state, mic.mode) },
        contentAlignment = Alignment.Center,
    ) {
        content()
        MicMenu(mic, menu) { menu = false }
    }
}

/** Row 1 of a phone upright. */
@Composable
fun RowScope.MicWideButton(mic: MicController) {
    val look = MicLook.of(mic.state)
    MicTap(mic, Modifier.weight(1f).height(50.dp).clip(RoundedCornerShape(12.dp)).background(look.fill ?: SillColors.surfaceHigh)) {
        Column(Modifier.clearAndSetSemantics {}, horizontalAlignment = Alignment.CenterHorizontally) {
            Icon(look.icon, null, Modifier.size(22.dp), tint = look.tint)
            Text(look.label, fontSize = 10.sp, maxLines = 1, color = if (look.fill == null) SillColors.secondaryText else look.tint,
                fontWeight = if (mic.state == MicUi.On) FontWeight.SemiBold else FontWeight.Normal)
        }
    }
}

/** The bar sideways and on a tablet. */
@Composable
fun MicBarButton(mic: MicController) {
    val look = MicLook.of(mic.state)
    MicTap(mic, Modifier.padding(horizontal = 2.dp).size(44.dp).clip(RoundedCornerShape(10.dp)).background(look.fill ?: Color.Transparent)) {
        Icon(look.icon, null, Modifier.size(24.dp), tint = look.tint)
    }
}

/** Full screen, where the buttons are hidden: this phone is being heard. */
@Composable
fun MicBadge(mic: MicController, modifier: Modifier) {
    if (mic.state != MicUi.On && mic.state != MicUi.Held) return
    val look = MicLook.of(mic.state)
    Box(modifier.size(32.dp).shadow(4.dp, CircleShape).background(look.fill ?: SillColors.accent, CircleShape)
        .semantics { contentDescription = "Mic, ${MicLook.spoken(mic.state, mic.mode)}" }, contentAlignment = Alignment.Center) {
        Icon(look.icon, null, Modifier.size(18.dp), tint = look.tint)
    }
}

/** What Mic is doing, over the picture: while it connects or is held, and for a few seconds after a change. */
@Composable
fun MicPill(mic: MicController, modifier: Modifier = Modifier) {
    val said = mic.said
    val state = mic.state
    val text = when {
        state == MicUi.Connecting -> "Connecting…"
        state == MicUi.Held -> "Reconnecting the mic…"
        said != null -> MicLook.words(said)
        else -> return
    }
    var menu by remember { mutableStateOf(false) }
    Row(
        modifier.shadow(6.dp, RoundedCornerShape(22.dp)).background(SillColors.coal, RoundedCornerShape(22.dp))
            .heightIn(min = 44.dp).padding(horizontal = 16.dp).semantics { liveRegion = LiveRegionMode.Polite },
        horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically,
    ) {
        when (state) {
            MicUi.On -> SillColors.accent
            MicUi.Held -> MicLook.HELD
            else -> null
        }?.let { Box(Modifier.size(8.dp).background(it, CircleShape)) }
        Text(text, Modifier.weight(1f, fill = false).padding(vertical = 11.dp), fontSize = 14.sp, lineHeight = 20.sp, color = SillColors.snow)
        if (state == MicUi.On) Box {
            PillButton(MicLook.name(mic.mode), chevron = true) { menu = true }
            MicMenu(mic, menu) { menu = false }
        } else if (said == MicController.Said.NOT_ALLOWED) PillButton("Open Settings", onClick = mic::openSettings)
    }
}

@Composable
private fun PillButton(text: String, chevron: Boolean = false, onClick: () -> Unit) {
    Row(Modifier.heightIn(min = 44.dp).clickable(role = Role.Button, onClick = onClick).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(text, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = SillColors.snow, maxLines = 1)
        if (chevron) Icon(Icons.Filled.ExpandMore, null, Modifier.size(18.dp), tint = SillColors.snow)
    }
}

private val MENU_WIDTH = 264.dp

@Composable
private fun BoxScope.MicMenu(mic: MicController, open: Boolean, onDone: () -> Unit) {
    // From its button's left edge, or as far right as keeps 8 dp from the screen's edge.
    val density = LocalDensity.current
    val screen = LocalWindowInfo.current.containerSize.width
    var left by remember { mutableFloatStateOf(0f) }
    Box(Modifier.matchParentSize().onGloballyPositioned { left = it.positionInWindow().x })
    val x = with(density) { (screen - left).toDp() } - MENU_WIDTH - 8.dp
    DropdownMenu(open, onDone, Modifier.width(MENU_WIDTH), offset = DpOffset(x.coerceAtMost(0.dp), 6.dp), shape = RoundedCornerShape(14.dp), containerColor = SillColors.card) {
        for (mode in MicMode.entries) {
            val chosen = mic.mode == mode
            Row(Modifier.clickable(role = Role.RadioButton) { mic.setMode(mode); onDone() }.semantics(mergeDescendants = true) { selected = chosen }
                .heightIn(min = 60.dp).padding(horizontal = 14.dp, vertical = 10.dp), horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(20.dp)) { if (chosen) Icon(Icons.Filled.Check, null, tint = SillColors.accent) }
                Column(Modifier.weight(1f)) {
                    Text(MicLook.name(mode), fontSize = 16.sp, lineHeight = 22.sp, color = SillColors.snow)
                    Text(MicLook.about(mode), fontSize = 13.sp, lineHeight = 18.sp, color = SillColors.secondaryText)
                }
            }
        }
    }
}
