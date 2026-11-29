package io.github.rockenrooster.cloudform.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LocalRippleConfiguration
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RippleConfiguration
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.material.ripple.RippleAlpha
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.TextUnit

/** Token colours Material 3 has no slot for. */
@Immutable
data class ExtraColors(val success: Color, val warning: Color, val danger: Color, val faint: Color, val selection: Color, val scrim: Color)

val LocalExtraColors = staticCompositionLocalOf { darkExtra }

private val darkExtra = Tokens.Dark.run { ExtraColors(success, warning, danger, textFaint, selection, scrim) }
private val lightExtra = Tokens.Light.run { ExtraColors(success, warning, danger, textFaint, selection, scrim) }

private val darkScheme: ColorScheme = Tokens.Dark.run {
    darkColorScheme(
        primary = primary, onPrimary = onPrimary, primaryContainer = primaryContainer, onPrimaryContainer = onPrimaryContainer,
        secondary = primaryStrong, onSecondary = onPrimary, secondaryContainer = surface3, onSecondaryContainer = text,
        tertiary = accent, onTertiary = onPrimary,
        background = bg, onBackground = text, surface = surface, onSurface = text,
        surfaceVariant = surface2, onSurfaceVariant = textMuted,
        surfaceContainerLowest = bg, surfaceContainerLow = surface, surfaceContainer = surface2,
        surfaceContainerHigh = surface3, surfaceContainerHighest = surface3, surfaceBright = surface3, surfaceDim = bg,
        outline = outlineStrong, outlineVariant = outline, error = danger, onError = onPrimary,
        scrim = scrim, inverseSurface = text, inverseOnSurface = bg, inversePrimary = primaryStrong,
    )
}

private val lightScheme: ColorScheme = Tokens.Light.run {
    lightColorScheme(
        primary = primary, onPrimary = onPrimary, primaryContainer = primaryContainer, onPrimaryContainer = onPrimaryContainer,
        secondary = primaryStrong, onSecondary = onPrimary, secondaryContainer = surface3, onSecondaryContainer = text,
        tertiary = accent, onTertiary = onPrimary,
        background = bg, onBackground = text, surface = surface, onSurface = text,
        surfaceVariant = surface2, onSurfaceVariant = textMuted,
        surfaceContainerLowest = surface, surfaceContainerLow = bg, surfaceContainer = surface2,
        surfaceContainerHigh = surface3, surfaceContainerHighest = surface3, surfaceBright = surface, surfaceDim = surface3,
        outline = outlineStrong, outlineVariant = outline, error = danger, onError = onPrimary,
        scrim = scrim, inverseSurface = text, inverseOnSurface = bg, inversePrimary = Tokens.Dark.primary,
    )
}

private fun style(size: TextUnit, line: TextUnit, weight: Int) = TextStyle(fontSize = size, lineHeight = line, fontWeight = FontWeight(weight))

private val typography = Tokens.Type.run {
    val display = style(displaySize, displayLine, displayWeight)
    val headline = style(headlineSize, headlineLine, headlineWeight)
    val title = style(titleSize, titleLine, titleWeight)
    val body = style(bodySize, bodyLine, bodyWeight)
    val label = style(labelSize, labelLine, labelWeight)
    val caption = style(captionSize, captionLine, captionWeight)
    Typography(
        displayLarge = display, displayMedium = display, displaySmall = display,
        headlineLarge = headline, headlineMedium = headline, headlineSmall = headline,
        titleLarge = title, titleMedium = title.copy(fontSize = bodySize, lineHeight = bodyLine), titleSmall = label,
        bodyLarge = body, bodyMedium = body, bodySmall = caption,
        labelLarge = label, labelMedium = label, labelSmall = caption,
    )
}

private val shapes = Tokens.Radius.run {
    Shapes(
        extraSmall = RoundedCornerShape(sm), small = RoundedCornerShape(sm), medium = RoundedCornerShape(md),
        large = RoundedCornerShape(lg), extraLarge = RoundedCornerShape(xl),
    )
}

/** Stronger than Material's default state layers: pressed states must be obvious. */
@OptIn(ExperimentalMaterial3Api::class)
private val ripple = RippleConfiguration(rippleAlpha = RippleAlpha(draggedAlpha = 0.24f, focusedAlpha = 0.24f, hoveredAlpha = 0.16f, pressedAlpha = 0.32f))

/** Dark-first; "light" and "system" are options in Settings. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CloudformTheme(mode: String, content: @Composable () -> Unit) {
    val dark = when (mode) {
        "light" -> false
        "system" -> isSystemInDarkTheme()
        else -> true
    }
    MaterialTheme(colorScheme = if (dark) darkScheme else lightScheme, typography = typography, shapes = shapes) {
        CompositionLocalProvider(
            LocalExtraColors provides if (dark) darkExtra else lightExtra,
            LocalRippleConfiguration provides ripple,
            content = content,
        )
    }
}
