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
import kotlinx.coroutines.launch
import java.time.Instant
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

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

/** A thin banner at the top of a screen (offline, paused, warnings). */
@Composable
fun Banner(text: String, color: Color, modifier: Modifier = Modifier, onClick: (() -> Unit)? = null) {
    Surface(
        color = color.copy(alpha = 0.16f),
        contentColor = MaterialTheme.colorScheme.onSurface,
        shape = MaterialTheme.shapes.medium,
        onClick = onClick ?: {},
        enabled = onClick != null,
        modifier = modifier.fillMaxWidth().padding(horizontal = Tokens.Space.md, vertical = Tokens.Space.xs),
    ) {
        Text(text, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(Tokens.Space.md))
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
fun originalUrl(server: String, uid: String) = "$server/api/v1/media/$uid/original"
fun previewUrl(server: String, uid: String, size: String) = "$server/api/v1/media/$uid/preview?size=$size"

/** The grid thumbnail request. The hero and the viewer placeholder reuse it, so they hit the memory cache. */
fun thumbRequest(ctx: Context, server: String, item: MediaItem, px: Int): ImageRequest =
    ImageRequest.Builder(ctx).data(thumbUrl(server, item)).size(px).memoryCacheKey("t:${item.uid}:${item.thumbV}:$px").build()

fun thumbCacheKey(item: MediaItem, px: Int) = "t:${item.uid}:${item.thumbV}:$px"

// --- network ------------------------------------------------------------------

/** Wi-Fi / Ethernet (or any unmetered network) counts as "Wi-Fi" for viewing quality. */
fun isUnmetered(ctx: Context): Boolean {
    val cm = ctx.getSystemService(ConnectivityManager::class.java)
    val caps = cm.getNetworkCapabilities(cm.activeNetwork) ?: return false
    return caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
}

// --- formatting -----------------------------------------------------------------

/** 1.2 TB, 20 GB, 4.4 MB, 185 KB: decimal units, as Android and the web app show sizes. */
fun formatBytes(bytes: Long): String {
    val units = arrayOf("B", "KB", "MB", "GB", "TB")
    var v = bytes.toDouble()
    var i = 0
    while (v >= 1000 && i < units.lastIndex) {
        v /= 1000
        i++
    }
    return if (i == 0) "$bytes B" else String.format(Locale.getDefault(), if (v < 10) "%.1f %s" else "%.0f %s", v, units[i])
}

/** Date and time as they were where the photo was taken (no raw UTC offset in the text). */
fun formatTaken(takenAt: Long, tzMinutes: Int?, style: FormatStyle = FormatStyle.MEDIUM): String {
    val zone = tzMinutes?.let { ZoneOffset.ofTotalSeconds(it * 60) } ?: ZoneId.systemDefault()
    val local = Instant.ofEpochMilli(takenAt).atZone(zone).toLocalDateTime()
    return DateTimeFormatter.ofLocalizedDateTime(style, FormatStyle.SHORT).format(local)
}

fun formatDay(takenAt: Long, tzMinutes: Int?): String {
    val zone = tzMinutes?.let { ZoneOffset.ofTotalSeconds(it * 60) } ?: ZoneId.systemDefault()
    return DateTimeFormatter.ofLocalizedDate(FormatStyle.LONG).withZone(zone).format(Instant.ofEpochMilli(takenAt))
}

fun relativeTime(ms: Long): String {
    if (ms <= 0) return "never"
    val now = System.currentTimeMillis()
    // Under a minute, or a moment ahead (the PC's clock can run ahead of the phone's): not "In 0 minutes".
    if (now - ms < DateUtils.MINUTE_IN_MILLIS) return "just now"
    return DateUtils.getRelativeTimeSpanString(ms, now, DateUtils.MINUTE_IN_MILLIS).toString()
}

/** 1234 → "1,234", grouped the phone's way. */
fun grouped(n: Long): String = String.format(Locale.getDefault(), "%,d", n)
fun grouped(n: ULong): String = grouped(n.toLong())

/** "1 photo", "2 photos", "1,234 photos". */
fun plural(n: Long, one: String, many: String = one + "s"): String = if (n == 1L) "1 $one" else "${grouped(n)} $many"
fun plural(n: ULong, one: String, many: String = one + "s"): String = plural(n.toLong(), one, many)
fun plural(n: Int, one: String, many: String = one + "s"): String = plural(n.toLong(), one, many)

fun formatDuration(ms: Long): String {
    val s = ms / 1000
    return if (s >= 3600) String.format(Locale.ROOT, "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60)
    else String.format(Locale.ROOT, "%d:%02d", s / 60, s % 60)
}

/** TalkBack label for a grid cell. */
fun describe(item: MediaItem): String {
    val kind = if (item.isVideo) "Video" + (item.durationMs?.let { ", ${formatDuration(it.toLong())}" } ?: "") else "Photo"
    return "$kind, ${formatDay(item.takenAt, item.tz)}" + if (item.favorite) ", favorite" else ""
}

/** Cloudform's mark: the launcher icon's own layers (its visible part is the middle 72 of 108 units). */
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
    LaunchedEffect(Unit) { arm.animateTo(1f, tween(1000, easing = LinearEasing)) }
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
