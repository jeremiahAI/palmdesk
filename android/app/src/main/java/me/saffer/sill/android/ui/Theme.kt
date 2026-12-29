package me.saffer.sill.android.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.SwitchDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.semantics.Role

/** Palmdesk's dark palette. The native theme mirrors the accent for Android Views. */
object SillColors {
    val accent = Color(0xFFA9F0C8)
    val accentPressed = Color(0xFF93E2B6)
    val pine = Color(0xFF0C3B2B)
    val background = Color(0xFF000000)
    val coal = Color(0xFF161616)
    val ash = Color(0xFF2E2E2E)
    val coalRaised = Color(0xFF1F1F1F)
    val snow = Color(0xFFF4F4F2)
    val smoke = Color(0xFF9C9C99)
    val surface = coal
    val surfaceHigh = coalRaised
    val card = coalRaised
    val bar = coal
    val outline = ash
    val secondaryText = smoke
    val tertiaryText = smoke.copy(alpha = 0.65f)
    val danger = Color(0xFFFF6B5E)
    val close = Color(0xFFFF5F57)
    val minimize = Color(0xFFFEBC2E)
    val zoom = Color(0xFF28C840)
}

@Composable
fun SillTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = darkColorScheme(
            // White, not mint: text buttons and focus rings take this. Mint is asked for by name where
            // something is live (liveSwitchColors, pairingButtonColors, the ring on the open window).
            primary = SillColors.snow,
            onPrimary = SillColors.background,
            primaryContainer = SillColors.ash,
            onPrimaryContainer = SillColors.snow,
            inversePrimary = SillColors.pine,
            secondary = SillColors.smoke,
            onSecondary = SillColors.background,
            secondaryContainer = SillColors.ash,
            onSecondaryContainer = SillColors.snow,
            tertiary = SillColors.smoke,
            onTertiary = SillColors.background,
            tertiaryContainer = SillColors.ash,
            onTertiaryContainer = SillColors.snow,
            background = SillColors.background,
            surface = SillColors.surface,
            onBackground = SillColors.snow,
            onSurface = SillColors.snow,
            surfaceVariant = SillColors.surfaceHigh,
            onSurfaceVariant = SillColors.smoke,
            surfaceTint = SillColors.coal,
            surfaceContainerLowest = SillColors.background,
            surfaceContainerLow = SillColors.coal,
            surfaceContainer = SillColors.surface,
            surfaceContainerHigh = SillColors.surfaceHigh,
            surfaceContainerHighest = SillColors.ash,
            outline = SillColors.outline,
            outlineVariant = SillColors.outline,
            error = SillColors.danger,
        ),
        typography = Typography(),
        content = content,
    )
}


@Composable
internal fun pairingButtonColors(interaction: MutableInteractionSource, primary: Boolean = true) =
    if (primary) {
        val pressed by interaction.collectIsPressedAsState()
        ButtonDefaults.buttonColors(
            containerColor = if (pressed) SillColors.accentPressed else SillColors.accent,
            contentColor = SillColors.pine,
        )
    } else {
        ButtonDefaults.buttonColors(containerColor = SillColors.ash, contentColor = SillColors.snow)
    }

/** A switch that is on is mint, while the text buttons around it stay white. */
@Composable
internal fun liveSwitchColors() = SwitchDefaults.colors(
    checkedTrackColor = SillColors.accent,
    checkedThumbColor = SillColors.pine,
    checkedBorderColor = SillColors.accent,
    // Off: the theme's outline is ash, the track's own colour, so the knob and edge are named here.
    uncheckedTrackColor = SillColors.coal,
    uncheckedThumbColor = SillColors.smoke,
    uncheckedBorderColor = SillColors.smoke,
)

/** A control on the stream screen: pine while it is on, so several lit at once still read at a glance. */
@Composable
internal fun Modifier.streamControl(
    shape: Shape,
    selected: Boolean = false,
    enabled: Boolean = true,
    hint: String? = null,
    role: Role? = null,
    fill: Color = SillColors.coal,
    pressedFill: Color = SillColors.ash,
    onClick: () -> Unit,
): Modifier {
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    return clip(shape)
        .background(if (selected) SillColors.pine else if (pressed) pressedFill else fill)
        .clickable(interactionSource = interaction, indication = LocalIndication.current,
            enabled = enabled, onClickLabel = hint, role = role, onClick = onClick)
}
