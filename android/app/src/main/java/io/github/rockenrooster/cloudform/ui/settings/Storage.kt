package io.github.rockenrooster.cloudform.ui.settings

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.PcCache
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.text.formatBytes
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** A part of a whole, for [UsageBar]. */
class UsagePart(val name: String, val bytes: Long, val color: Color)

/**
 * The parts' colours: a categorical set validated for colour-blind separation on both themes. The
 * last one is a neutral grey, for "other".
 */
@Composable
private fun partColors(): List<Color> =
    if (MaterialTheme.colorScheme.background.luminance() < 0.5f) {
        listOf(Color(0xFF3987E5), Color(0xFFD95926), Color(0xFF199E70), Color(0xFF4A5363))
    } else {
        listOf(Color(0xFF2A78D6), Color(0xFFEB6834), Color(0xFF1BAF7A), Color(0xFFAEB6C2))
    }

/** One whole split into parts: a thin bar (2 dp of background between parts) and a legend with each part's size. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun UsageBar(parts: List<UsagePart>, modifier: Modifier = Modifier) {
    val total = parts.sumOf { it.bytes }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
        Row(
            Modifier.fillMaxWidth().height(8.dp).clip(RoundedCornerShape(50))
                .then(if (total == 0L) Modifier.background(MaterialTheme.colorScheme.surfaceContainerHigh) else Modifier)
                .semantics { contentDescription = parts.joinToString("; ") { "${it.name} ${formatBytes(it.bytes)}" } },
            horizontalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            // A sliver stays visible (1% of the bar), however small its part.
            parts.filter { it.bytes > 0 }.forEach { p ->
                Box(Modifier.weight(maxOf(p.bytes.toFloat(), total * 0.01f)).fillMaxHeight().background(p.color))
            }
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.lg), verticalArrangement = Arrangement.spacedBy(Tokens.Space.xs)) {
            parts.forEach { p ->
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.xs)) {
                    Box(Modifier.size(8.dp).clip(CircleShape).background(p.color))
                    Text(p.name, style = MaterialTheme.typography.bodySmall)
                    Text(formatBytes(p.bytes), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}

/** Admins: the PC's cache folder, by part, and the room left on its drive. */
@Composable
fun PcCacheUsage() {
    val g = LocalContext.current.graph
    val colors = partColors()
    var u by remember { mutableStateOf<PcCache?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) {
        try {
            u = g.core.pcCache()
        } catch (e: FfiException) {
            g.session.check(e)
            error = e.plain()
        }
    }
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Column(Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
        val c = u
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Cache folder", style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
            if (c != null) Text(formatBytes(c.totalBytes.toLong()), style = MaterialTheme.typography.bodyLarge)
        }
        when {
            c != null -> {
                UsageBar(
                    listOf(
                        UsagePart("Grid thumbnails", c.thumbsBytes.toLong(), colors[0]),
                        UsagePart("Viewer previews", c.previewsBytes.toLong(), colors[1]),
                        UsagePart("Photo index", c.indexBytes.toLong(), colors[2]),
                        UsagePart("Other", c.otherBytes.toLong(), colors[3]),
                    ),
                )
                Text(
                    "Previews use ${formatBytes(c.previewsBytes.toLong())} of the ${formatBytes(c.previewCapBytes.toLong())} allowed." +
                        (c.freeBytes?.let { " ${formatBytes(it.toLong())} free on its drive." } ?: ""),
                    style = MaterialTheme.typography.bodySmall, color = muted,
                )
            }
            error != null -> Text(error!!, style = MaterialTheme.typography.bodySmall, color = muted)
            else -> Text("Measuring…", style = MaterialTheme.typography.bodySmall, color = muted)
        }
    }
}

/** What Cloudform keeps on this phone, by part (the app itself not counted). */
private class AppUsage(val pictures: Long, val index: Long, val other: Long) {
    val total get() = pictures + index + other
}

private fun sizeOf(f: File): Long = if (f.isFile) f.length() else f.listFiles()?.sumOf(::sizeOf) ?: 0L

private suspend fun appUsage(ctx: Context): AppUsage = withContext(Dispatchers.IO) {
    val pictures = sizeOf(File(ctx.cacheDir, "thumbs")) + sizeOf(File(ctx.cacheDir, "viewer"))
    val index = sizeOf(ctx.filesDir) // the listing copy and the backup queue
    AppUsage(pictures, index, (sizeOf(ctx.dataDir) - pictures - index).coerceAtLeast(0))
}

/** This phone: Cloudform's own space, and clearing the picture cache. */
@Composable
fun AppStorage() {
    val ctx = LocalContext.current
    val g = ctx.graph
    val scope = rememberCoroutineScope()
    val colors = partColors()
    var u by remember { mutableStateOf<AppUsage?>(null) }
    var reload by remember { mutableIntStateOf(0) }
    var confirm by rememberSaveable { mutableStateOf(false) }
    var clearing by remember { mutableStateOf(false) }
    LaunchedEffect(reload) { u = appUsage(ctx) }
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Column(Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
        val a = u
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Cloudform's data", style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
            if (a != null) Text(formatBytes(a.total), style = MaterialTheme.typography.bodyLarge)
        }
        if (a == null) {
            Text("Measuring…", style = MaterialTheme.typography.bodySmall, color = muted)
        } else {
            UsageBar(
                listOf(
                    UsagePart("Pictures from Cloud", a.pictures, colors[0]),
                    UsagePart("Photo index", a.index, colors[2]),
                    UsagePart("Other", a.other, colors[3]),
                ),
            )
            Text(
                "Pictures are kept so the gallery scrolls fast and works offline (up to 1.5 GB); they load again from Cloud when needed. " +
                    "The index lists your library and what's backed up.",
                style = MaterialTheme.typography.bodySmall, color = muted,
            )
            OutlinedButton(enabled = a.pictures > 0 && !clearing, onClick = { confirm = true }) {
                Text(if (clearing) "Clearing…" else "Clear picture cache")
            }
        }
    }
    if (confirm) {
        AlertDialog(
            onDismissRequest = { confirm = false },
            title = { Text("Clear the picture cache?") },
            text = {
                Text(
                    "Frees ${formatBytes(u?.pictures ?: 0)} on this phone. Thumbnails and photos load again from Cloud as you look at them, " +
                        "which uses mobile data when you're away from Wi-Fi. Nothing is deleted anywhere else.",
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    confirm = false
                    clearing = true
                    scope.launch {
                        withContext(Dispatchers.IO) {
                            g.thumbLoader.diskCache?.clear()
                            g.viewerLoader.diskCache?.clear()
                        }
                        g.thumbLoader.memoryCache?.clear()
                        clearing = false
                        reload++
                    }
                }) { Text("Clear") }
            },
            dismissButton = { TextButton(onClick = { confirm = false }) { Text("Cancel") } },
        )
    }
}
