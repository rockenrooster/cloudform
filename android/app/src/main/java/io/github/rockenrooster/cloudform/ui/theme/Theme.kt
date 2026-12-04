package io.github.rockenrooster.cloudform.ui.theme

import android.app.Activity
import android.view.Window
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat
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

/** Token colours Material 3 has no slot for. (The faint text token stays off: it's under 4.5:1 on both themes.) */
@Immutable
data class ExtraColors(val success: Color, val warning: Color, val danger: Color, val selection: Color, val scrim: Color)

val LocalExtraColors = staticCompositionLocalOf { darkExtra }

/**
 * Colours by kind of file, for the Files tab's tiles and the Albums tiles: each at least 3:1 on its
 * own tinted tile (16% of itself over the background), in both themes.
 */
data class KindColors(
    val pdf: Color,
    val doc: Color,
    val sheet: Color,
    val slides: Color,
    val zip: Color,
    val audio: Color,
    val movie: Color,
    val picture: Color,
    val code: Color,
    val app: Color,
)

private val darkKinds = KindColors(
    pdf = Color(0xFFE5534B), doc = Color(0xFF4C8DF6), sheet = Color(0xFF2DA44E), slides = Color(0xFFE8772E), zip = Color(0xFFC9A227),
    audio = Color(0xFF9B6BDF), movie = Color(0xFFD6589A), picture = Color(0xFF1FA2A6), code = Color(0xFF7D8CA3), app = Color(0xFF3DDC84),
)
private val lightKinds = KindColors(
    pdf = Color(0xFFCE4B44), doc = Color(0xFF4179D4), sheet = Color(0xFF268A42), slides = Color(0xFFBA5F25), zip = Color(0xFF91751C),
    audio = Color(0xFF8F62CD), movie = Color(0xFFC14F8B), picture = Color(0xFF198588), code = Color(0xFF6E7B8F), app = Color(0xFF268852),
)

val LocalKindColors = staticCompositionLocalOf { darkKinds }

private val darkExtra = Tokens.Dark.run { ExtraColors(success, warning, danger, selection, scrim) }
private val lightExtra = Tokens.Light.run { ExtraColors(success, warning, danger, selection, scrim) }

// One tone for the page: top bars, lists and the page itself are all `background`, so nothing reads as a
// box of its own. Raised things step up from it: cards and sheets (surfaceContainerLow), the tab bar,
// menus and a top bar with content under it (surfaceContainer), dialogs (surfaceContainerHigh).
// Selected chips, segments and the tab pill use the blue container, so "on" never looks like "off".
private val darkScheme: ColorScheme = Tokens.Dark.run {
    darkColorScheme(
        primary = primary, onPrimary = onPrimary, primaryContainer = primaryContainer, onPrimaryContainer = onPrimaryContainer,
        secondary = primaryStrong, onSecondary = onPrimary, secondaryContainer = primaryContainer, onSecondaryContainer = onPrimaryContainer,
        tertiary = accent, onTertiary = onPrimary,
        background = bg, onBackground = text, surface = bg, onSurface = text,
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
        secondary = primaryStrong, onSecondary = onPrimary, secondaryContainer = primaryContainer, onSecondaryContainer = onPrimaryContainer,
        tertiary = accent, onTertiary = onPrimary,
        background = bg, onBackground = text, surface = bg, onSurface = text,
        surfaceVariant = surface2, onSurfaceVariant = textMuted,
        surfaceContainerLowest = surface, surfaceContainerLow = surface, surfaceContainer = surface2,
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
    // One step under body: a list row's second line, read as support to its first.
    val support = style(supportSize, supportLine, supportWeight)
    val label = style(labelSize, labelLine, labelWeight)
    val caption = style(captionSize, captionLine, captionWeight)
    Typography(
        displayLarge = display, displayMedium = display, displaySmall = display,
        headlineLarge = headline, headlineMedium = headline, headlineSmall = headline,
        titleLarge = title, titleMedium = title.copy(fontSize = bodySize, lineHeight = bodyLine), titleSmall = label,
        bodyLarge = body, bodyMedium = support, bodySmall = caption,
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

/** The app's look, as kept in Settings ([key]): dark first. */
enum class ThemeMode(val key: String, val label: String) {
    Dark("dark", "Dark"),
    Light("light", "Light"),
    System("system", "Like the phone"),
    ;

    companion object {
        fun of(key: String) = entries.firstOrNull { it.key == key } ?: Dark
    }
}

/**
 * Windows with a full-screen viewer open over them right now: their bars' icons stay light, over its
 * black, whatever the theme. The viewer sets them when it opens and puts the theme's own back when it
 * closes; in between, whatever sets them again has to know (see [CloudformTheme]).
 */
internal val underViewer: MutableSet<Window> = java.util.Collections.newSetFromMap(java.util.WeakHashMap())

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CloudformTheme(mode: ThemeMode, content: @Composable () -> Unit) {
    val dark = when (mode) {
        ThemeMode.Light -> false
        ThemeMode.System -> isSystemInDarkTheme()
        ThemeMode.Dark -> true
    }
    // Status and navigation bar icons follow the theme as it changes (the activity set them only once,
    // so switching to Light in Settings left white icons on a white bar until a restart). And they're
    // set again after every configuration change the activity handles itself (a rotation, the phone
    // going dark, a new font size): on each of those androidx's edge-to-edge puts back the look it was
    // given at start, which is the wrong one after a theme change, and always over an open photo.
    val view = LocalView.current
    val configuration = LocalConfiguration.current
    LaunchedEffect(dark, configuration) {
        val window = (view.context as? Activity)?.window ?: return@LaunchedEffect
        val darkIcons = !dark && window !in underViewer
        WindowCompat.getInsetsController(window, view).run {
            isAppearanceLightStatusBars = darkIcons
            isAppearanceLightNavigationBars = darkIcons
        }
    }
    MaterialTheme(colorScheme = if (dark) darkScheme else lightScheme, typography = typography, shapes = shapes) {
        CompositionLocalProvider(
            LocalExtraColors provides if (dark) darkExtra else lightExtra,
            LocalKindColors provides if (dark) darkKinds else lightKinds,
            LocalRippleConfiguration provides ripple,
            content = content,
        )
    }
}
