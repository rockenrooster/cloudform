package io.github.rockenrooster.cloudform.ui

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.text.format.DateUtils
import androidx.compose.foundation.IndicationNodeFactory
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.TextButton
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.node.invalidateDraw
import androidx.compose.ui.Modifier.Node
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.foundation.text.modifiers.TextAutoSizeLayoutScope
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.Dp
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.res.painterResource
import io.github.rockenrooster.cloudform.R
import coil3.request.ImageRequest
import io.github.rockenrooster.cloudform.core.MediaItem
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import androidx.compose.animation.AnimatedVisibilityScope
import androidx.compose.animation.ExperimentalSharedTransitionApi
import androidx.compose.animation.SharedTransitionScope
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Done
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ListItemColors
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import java.time.LocalDateTime
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import java.time.LocalDate
import java.time.Instant
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.Warning
import androidx.compose.material3.FilledTonalButton
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Check
import androidx.compose.material3.Switch
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.foundation.clickable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import io.github.rockenrooster.cloudform.text.formatDay
import io.github.rockenrooster.cloudform.text.formatDuration

/** Designed empty / error / offline state: icon, one-line title, plain-words body, optional action. */
@Composable
fun StateMessage(
    icon: ImageVector,
    title: String,
    body: String? = null,
    modifier: Modifier = Modifier,
    action: String? = null,
    onAction: () -> Unit = {},
) {
    Box(modifier.fillMaxSize().padding(Tokens.Space.xl), contentAlignment = Alignment.Center) {
        Column(
            Modifier.widthIn(max = 420.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.md),
        ) {
            Surface(shape = MaterialTheme.shapes.extraLarge, color = MaterialTheme.colorScheme.surfaceContainer) {
                Icon(icon, contentDescription = null, Modifier.padding(Tokens.Space.lg).size(36.dp), tint = MaterialTheme.colorScheme.primary)
            }
            Text(title, style = MaterialTheme.typography.titleLarge, textAlign = TextAlign.Center, modifier = Modifier.semantics { heading() })
            if (body != null) {
                Text(body, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center)
            }
            if (action != null) Button(onClick = onAction, modifier = Modifier.padding(top = Tokens.Space.sm)) { Text(action) }
        }
    }
}

@Composable
fun Loading(modifier: Modifier = Modifier, label: String? = null) {
    Box(modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Tokens.Space.md)) {
            CircularProgressIndicator()
            if (label != null) Text(label, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

// --- rows, groups, hints ----------------------------------------------------------

/**
 * Material's list row without a box of its own: it takes the colour of what it sits on (the page, a
 * card or a sheet), so lists never end in a visible edge.
 */
@Composable
fun ListItem(
    headlineContent: @Composable () -> Unit,
    modifier: Modifier = Modifier,
    overlineContent: (@Composable () -> Unit)? = null,
    supportingContent: (@Composable () -> Unit)? = null,
    leadingContent: (@Composable () -> Unit)? = null,
    trailingContent: (@Composable () -> Unit)? = null,
    colors: ListItemColors = ListItemDefaults.colors(containerColor = Color.Transparent),
) = androidx.compose.material3.ListItem(
    headlineContent = headlineContent,
    modifier = modifier,
    overlineContent = overlineContent,
    supportingContent = supportingContent,
    leadingContent = leadingContent,
    trailingContent = trailingContent,
    colors = colors,
)

/**
 * A password box with an eye to show what's typed. [autofill] marks it for password managers: for
 * signing in, not for a link's own password. [onDone] runs from the keyboard's Done.
 */
@Composable
fun PasswordField(
    value: String,
    onValueChange: (String) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    autofill: ContentType? = null,
    onDone: (() -> Unit)? = null,
) {
    var shown by rememberSaveable { mutableStateOf(false) }
    OutlinedTextField(
        value = value, onValueChange = onValueChange, label = { Text(label) }, singleLine = true,
        visualTransformation = if (shown) VisualTransformation.None else PasswordVisualTransformation(),
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = if (onDone != null) ImeAction.Done else ImeAction.Default),
        keyboardActions = KeyboardActions(onDone = onDone?.let { f -> { f() } }),
        trailingIcon = {
            IconButton(onClick = { shown = !shown }) {
                Icon(if (shown) Icons.Outlined.VisibilityOff else Icons.Outlined.Visibility, if (shown) "Hide password" else "Show password")
            }
        },
        modifier = modifier.then(if (autofill != null) Modifier.semantics { contentType = autofill } else Modifier),
    )
}

/** The title over a group of rows on a list page (Settings, Files, a folder's subfolders): small and blue. */
@Composable
fun GroupHeader(title: String, modifier: Modifier = Modifier) {
    Text(
        title,
        style = MaterialTheme.typography.labelLarge,
        color = MaterialTheme.colorScheme.primary,
        modifier = modifier.fillMaxWidth()
            .padding(start = Tokens.Space.lg, end = Tokens.Space.lg, top = Tokens.Space.lg, bottom = Tokens.Space.sm)
            .semantics { heading() },
    )
}

/** Helper text under a setting or over a list: one size and colour everywhere. */
@Composable
fun Hint(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.xs),
    )
}

/** Rows that belong together, on one rounded card a step up from the page. */
@Composable
fun CardGroup(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = MaterialTheme.shapes.large,
        modifier = modifier.fillMaxWidth().padding(horizontal = Tokens.Space.md),
    ) {
        Column(Modifier.padding(vertical = Tokens.Space.xs), content = content)
    }
}

// --- the frame around screens ----------------------------------------------------

/**
 * Short messages at the foot of the screen, above the tab bar and the viewer's buttons, with an
 * action where one helps ("Undo", "View"). One at a time: a new one replaces the last.
 */
@Stable
class Snack(private val scope: CoroutineScope) {
    val host = SnackbarHostState()

    fun show(text: String, action: String? = null, onAction: () -> Unit = {}) {
        scope.launch {
            host.currentSnackbarData?.dismiss()
            val long = action != null || text.length > 60
            if (host.showSnackbar(text, action, duration = if (long) SnackbarDuration.Long else SnackbarDuration.Short) == SnackbarResult.ActionPerformed) {
                onAction()
            }
        }
    }
}

val LocalSnack = staticCompositionLocalOf<Snack> { error("No snackbar host") }

/** What screens tell the frame around them: while photos are picked, their action bar takes the tab bar's place. */
@Stable
class Chrome {
    var selectionBars by mutableIntStateOf(0)
}

val LocalChrome = staticCompositionLocalOf { Chrome() }

/** The shared-element scope and the screen's own enter/exit scope, for covers that grow into their screen. */
@OptIn(ExperimentalSharedTransitionApi::class)
val LocalShared = staticCompositionLocalOf<SharedTransitionScope?> { null }
val LocalScreenScope = staticCompositionLocalOf<AnimatedVisibilityScope?> { null }

/** Marks a picture that moves between two screens (an album's cover into the album's header). */
@OptIn(ExperimentalSharedTransitionApi::class)
@Composable
fun Modifier.sharedPicture(key: String, shape: Shape): Modifier {
    val shared = LocalShared.current ?: return this
    val scope = LocalScreenScope.current ?: return this
    return with(shared) {
        this@sharedPicture.sharedElement(
            rememberSharedContentState(key),
            scope,
            clipInOverlayDuringTransition = OverlayClip(shape),
        )
    }
}

/** Pull to refresh, with a light tick when the pull is far enough to let go. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RefreshBox(refreshing: Boolean, onRefresh: () -> Unit, modifier: Modifier = Modifier, content: @Composable BoxScope.() -> Unit) {
    val state = rememberPullToRefreshState()
    val haptics = LocalHapticFeedback.current
    LaunchedEffect(state) {
        snapshotFlow { state.distanceFraction >= 1f }.distinctUntilChanged().collect { ready ->
            if (ready) haptics.performHapticFeedback(HapticFeedbackType.GestureThresholdActivate)
        }
    }
    PullToRefreshBox(isRefreshing = refreshing, onRefresh = onRefresh, modifier = modifier, state = state, content = content)
}

/** One choice of a few, as a chip: the chosen one gets a check, so "on" never rests on colour alone. */
@Composable
fun ChoiceChip(selected: Boolean, label: String, onClick: () -> Unit) {
    FilterChip(
        selected = selected,
        onClick = onClick,
        label = { Text(label) },
        leadingIcon = if (selected) {
            { Icon(Icons.Filled.Done, null, Modifier.size(FilterChipDefaults.IconSize)) }
        } else null,
    )
}

// --- marks on pictures -------------------------------------------------------------

/** The one video mark for every grid: a dark pill with ▶ and the length when it's known. */
@Composable
fun VideoBadge(durationMs: Long?, modifier: Modifier = Modifier) {
    Row(
        modifier.padding(Tokens.Space.xs)
            .background(Color.Black.copy(alpha = 0.55f), MaterialTheme.shapes.small)
            .padding(horizontal = Tokens.Space.xs, vertical = Tokens.Space.xxs),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Filled.PlayArrow, null, Modifier.size(14.dp), tint = Color.White)
        if (durationMs != null) Text(formatDuration(durationMs), color = Color.White, style = MaterialTheme.typography.labelSmall)
    }
}

/** A small status mark on a picture (backed up or not), on the same dark pill so it reads on any photo. */
@Composable
fun PictureMark(icon: ImageVector, tint: Color, modifier: Modifier = Modifier) {
    Icon(
        icon, null,
        modifier.padding(Tokens.Space.xs).background(Color.Black.copy(alpha = 0.55f), CircleShape).padding(3.dp).size(14.dp),
        tint = tint,
    )
}

// --- rows shared by Account, Backup and the other settings pages -----------------------

/** A row that opens another page: icon, name, what's set there now, and a chevron. */
@Composable
fun NavRow(icon: ImageVector, title: String, summary: String, onClick: () -> Unit) {
    ListItem(
        headlineContent = { Text(title) },
        supportingContent = { Text(summary, maxLines = 2, overflow = TextOverflow.Ellipsis) },
        leadingContent = { Icon(icon, null, tint = MaterialTheme.colorScheme.primary) },
        trailingContent = { Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, null, tint = MaterialTheme.colorScheme.onSurfaceVariant) },
        modifier = Modifier.clickable(onClick = onClick),
    )
}

/**
 * A setting that's on or off. The whole row is the switch: one stop for TalkBack, which says on or
 * off with the name (a switch with its own handler was a second stop, with no name, and the row had
 * no on or off). The switch keeps the room it took as a button, so rows look as they did.
 */
@Composable
fun Toggle(title: String, body: String, checked: Boolean, icon: ImageVector? = null, onChange: (Boolean) -> Unit) {
    ListItem(
        headlineContent = { Text(title) },
        supportingContent = { Text(body) },
        leadingContent = icon?.let { { Icon(it, null, tint = MaterialTheme.colorScheme.primary) } },
        trailingContent = { Switch(checked = checked, onCheckedChange = null, modifier = Modifier.minimumInteractiveComponentSize()) },
        modifier = Modifier.toggleable(checked, role = Role.Switch, onValueChange = onChange),
    )
}

/** One choice out of a few: the current one on the right; tapping the row opens the list. */
@Composable
fun DropdownRow(title: String, options: List<Pair<String, String>>, value: String, icon: ImageVector? = null, onPick: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    ListItem(
        headlineContent = { Text(title) },
        leadingContent = icon?.let { { Icon(it, null, tint = MaterialTheme.colorScheme.primary) } },
        trailingContent = {
            Box {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(labelOf(options, value), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                    Icon(Icons.Filled.ArrowDropDown, null, tint = MaterialTheme.colorScheme.primary)
                }
                DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                    options.forEach { (key, label) ->
                        DropdownMenuItem(
                            text = { Text(label) },
                            trailingIcon = { if (key == value) Icon(Icons.Filled.Check, "In use") },
                            onClick = {
                                open = false
                                onPick(key)
                            },
                        )
                    }
                }
            }
        },
        modifier = Modifier.clickable(role = Role.DropdownList) { open = true },
    )
}

/** The label of [key] among [options] (key → label), or the key itself. */
fun labelOf(options: List<Pair<String, String>>, key: String) = options.firstOrNull { it.first == key }?.second ?: key

/** A button's icon and words, sized and spaced the way Material spaces them (no leading spaces in the words). */
@Composable
fun IconLabel(icon: ImageVector, text: String) {
    Icon(icon, null, Modifier.size(ButtonDefaults.IconSize))
    Spacer(Modifier.width(ButtonDefaults.IconSpacing))
    Text(text)
}

/** How a [Callout] reads: news, something to see to, or something wrong. */
enum class Tone { Info, Warning, Error }

/**
 * The one boxed message the app writes inline: notices, warnings and errors alike. An icon for
 * its [tone] (or [icon]), an optional [title], the [text], and an optional [action] button.
 * Opaque, so it never shows the screen through it; it sits in the screen's flow, never over it.
 */
@Composable
fun Callout(
    text: String,
    tone: Tone = Tone.Info,
    modifier: Modifier = Modifier,
    title: String? = null,
    icon: ImageVector? = null,
    /** More than one thing to do about it: a row of buttons under the text. */
    buttons: (@Composable RowScope.() -> Unit)? = null,
    action: String? = null,
    onAction: () -> Unit = {},
) {
    val accent = when (tone) {
        Tone.Info -> MaterialTheme.colorScheme.primary
        Tone.Warning -> LocalExtraColors.current.warning
        Tone.Error -> MaterialTheme.colorScheme.error
    }
    Surface(
        color = accent.copy(alpha = 0.14f).compositeOver(MaterialTheme.colorScheme.surface),
        contentColor = MaterialTheme.colorScheme.onSurface,
        shape = MaterialTheme.shapes.large,
        modifier = modifier.fillMaxWidth(),
    ) {
        Row(Modifier.padding(Tokens.Space.md), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.md)) {
            Icon(
                icon ?: when (tone) {
                    Tone.Info -> Icons.Outlined.Info
                    Tone.Warning -> Icons.Outlined.Warning
                    Tone.Error -> Icons.Outlined.ErrorOutline
                },
                null, tint = accent,
            )
            Column(Modifier.weight(1f)) {
                title?.let { Text(it, style = MaterialTheme.typography.titleSmall) }
                Text(text, style = MaterialTheme.typography.bodyMedium)
                buttons?.let {
                    Row(Modifier.fillMaxWidth().padding(top = Tokens.Space.sm), Arrangement.spacedBy(Tokens.Space.sm, Alignment.End), content = it)
                }
            }
            if (action != null) FilledTonalButton(onClick = onAction) { Text(action) }
        }
    }
}

/**
 * Pressed state for photo cells: a dark scrim plus a light outline, visible on any photo.
 * A node-based indication, created lazily only when a cell is actually touched.
 */
object PhotoPress : IndicationNodeFactory {
    override fun create(interactionSource: InteractionSource): DelegatableNode = PressNode(interactionSource)
    override fun equals(other: Any?) = other === this
    override fun hashCode() = 1

    private class PressNode(private val source: InteractionSource) : Node(), DrawModifierNode {
        private var pressed = false
        override fun onAttach() {
            coroutineScope.launch {
                var count = 0
                source.interactions.collect { i ->
                    when (i) {
                        is PressInteraction.Press -> count++
                        is PressInteraction.Release, is PressInteraction.Cancel -> count--
                    }
                    val now = count > 0
                    if (now != pressed) { pressed = now; invalidateDraw() }
                }
            }
        }

        override fun ContentDrawScope.draw() {
            drawContent()
            if (pressed) {
                drawRect(Color.Black.copy(alpha = 0.35f))
                drawRect(Color.White.copy(alpha = 0.9f), style = androidx.compose.ui.graphics.drawscope.Stroke(width = 3.dp.toPx()))
            }
        }
    }
}

// --- media URLs --------------------------------------------------------------

fun thumbUrl(server: String, item: MediaItem) = "$server/api/v1/media/${item.uid}/thumb?v=${item.thumbV}"
/** [v] (the item's thumbnail version) only keeps caches honest: a turned photo gets a new one. */
fun originalUrl(server: String, uid: String, v: UInt? = null) = "$server/api/v1/media/$uid/original" + (v?.let { "?v=$it" } ?: "")
fun previewUrl(server: String, uid: String, size: String, v: UInt? = null) = "$server/api/v1/media/$uid/preview?size=$size" + (v?.let { "&v=$it" } ?: "")

/** Kinds of file that turn without being re-encoded (EXIF Orientation, HEIF `irot`, a video track's matrix). */
private val TURNABLE = setOf("image/jpeg", "image/heic", "image/heif", "image/avif", "video/mp4", "video/quicktime", "video/3gpp")

/** Can this be turned the right way up (its kind; the account and folder are the PC's to say)? */
fun turnable(item: MediaItem) = item.mime in TURNABLE

/** The grid thumbnail request. The hero and the viewer placeholder reuse it, so they hit the memory cache. */
fun thumbRequest(ctx: Context, server: String, item: MediaItem, px: Int): ImageRequest =
    ImageRequest.Builder(ctx).data(thumbUrl(server, item)).size(px).memoryCacheKey("t:${item.uid}:${item.thumbV}:$px").build()

fun thumbCacheKey(item: MediaItem, px: Int) = "t:${item.uid}:${item.thumbV}:$px"

// --- network ------------------------------------------------------------------

/** TalkBack label for a grid cell. */
fun describe(item: MediaItem): String {
    val kind = if (item.isVideo) "Video" + (item.durationMs?.let { ", ${formatDuration(it.toLong())}" } ?: "") else "Photo"
    return "$kind, ${formatDay(item.takenAt, item.tz)}" + if (item.favorite) ", favorite" else ""
}

/** CloudForm's mark: the launcher icon's own layers (its visible part is the middle 72 of 108 units). */
@Composable
fun AppMark(size: Dp, modifier: Modifier = Modifier) {
    Box(
        modifier.size(size).clip(RoundedCornerShape(size * 0.27f)).background(colorResource(R.color.ic_launcher_background)),
        contentAlignment = Alignment.Center,
    ) {
        Image(painterResource(R.drawable.ic_launcher_foreground), null, Modifier.requiredSize(size * 1.5f))
    }
}

/** Fills the parent width; used for full-width buttons. */
val FullWidth = Modifier.fillMaxWidth()

/** How long a destructive button stays disarmed before it can be pressed (no accidental double tap). */
private const val ARM_MS = 1000

/**
 * Confirms something that deletes or ends. Cancel is the safe side; the red button works only once
 * the bar under the text has filled (a second), so a double tap or a stray touch can't confirm.
 */
@Composable
fun DangerConfirm(
    title: String,
    text: String,
    confirm: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    val arm = remember { Animatable(0f) }
    LaunchedEffect(Unit) { arm.animateTo(1f, tween(ARM_MS, easing = LinearEasing)) }
    val armed = arm.value >= 1f
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.md)) {
                Text(text)
                // Faded out, not removed, when full: the buttons mustn't jump as they come on.
                LinearProgressIndicator(progress = { arm.value }, modifier = Modifier.fillMaxWidth().alpha(if (armed) 0f else 1f))
            }
        },
        confirmButton = {
            TextButton(
                onClick = onConfirm,
                enabled = armed,
                colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error),
            ) { Text(confirm) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

/**
 * The name under an action's icon (the viewer's tiles, the selection bars): up to two lines,
 * broken between words. A word too wide for its button even on a line of its own (a big font in a
 * narrow tile: "Favorite" at twice the size) makes the name a little smaller instead of splitting
 * it ("Favorit/e").
 */
@Composable
fun ActionLabel(label: String, style: TextStyle, color: Color = Color.Unspecified) {
    val fit = remember(style.fontSize) { WholeWords(style.fontSize) }
    // A line height in em follows the size the name ends up at.
    val shaped = remember(style) {
        if (style.fontSize.isSp && style.lineHeight.isSp) style.copy(lineHeight = (style.lineHeight.value / style.fontSize.value).em) else style
    }
    Text(label, color = color, style = shaped, autoSize = fit, maxLines = 2, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center)
}

/** [ActionLabel]'s sizing: [size] when every word stays whole, else the first step down that keeps them so (no smaller than 60%). */
private class WholeWords(private val size: TextUnit) : TextAutoSize {
    override fun TextAutoSizeLayoutScope.getFontSize(constraints: Constraints, text: AnnotatedString): TextUnit {
        if (!size.isSp) return size
        val least = size * 0.6f
        var s = size
        while (s > least) {
            val r = performLayout(constraints, text, s)
            val split = (0 until r.lineCount - 1).any { line ->
                val end = r.getLineEnd(line)
                end in 1 until text.length && !text[end - 1].isWhitespace() && !text[end].isWhitespace()
            }
            if (!split && !r.hasVisualOverflow) return s
            s *= 0.9f
        }
        return least
    }

    override fun equals(other: Any?) = other is WholeWords && other.size == size
    override fun hashCode() = size.hashCode()
}
