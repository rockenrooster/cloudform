package io.github.rockenrooster.cloudform.ui.settings

import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.PlayCircle
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.media3.common.MediaItem as ExoItem
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import coil3.compose.AsyncImage
import io.github.rockenrooster.cloudform.ui.viewer.VideoBarColor
import io.github.rockenrooster.cloudform.ui.viewer.VideoSurface
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.TrashRow
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.Banner
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.Loading
import io.github.rockenrooster.cloudform.ui.StateMessage
import io.github.rockenrooster.cloudform.ui.formatBytes
import io.github.rockenrooster.cloudform.ui.relativeTime
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import kotlinx.coroutines.launch
import me.saket.telephoto.zoomable.ZoomSpec
import me.saket.telephoto.zoomable.coil3.ZoomableAsyncImage
import me.saket.telephoto.zoomable.rememberZoomableImageState
import me.saket.telephoto.zoomable.rememberZoomableState

/** A picture of a deleted file, made on the PC: small for the list, viewer-sized when opened. */
private fun trashPicture(server: String, id: Long, size: Int) = "$server/api/v1/trash/$id/preview?size=$size"

private fun trashOriginal(server: String, id: Long) = "$server/api/v1/trash/$id/original"

private val VIDEO = Regex("""\.(mp4|mov|m4v|3gp|3g2|mkv|webm|avi)$""", RegexOption.IGNORE_CASE)

private val TrashRow.isVideo get() = VIDEO.containsMatchIn(name)

/** What this account deleted, waiting in the Trash on the PC; Restore puts one back where it was. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TrashScreen() {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    val server = g.session.serverUrl
    var rows by remember { mutableStateOf<List<TrashRow>?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf<Long?>(null) }
    var reload by remember { mutableIntStateOf(0) }
    var open by remember { mutableStateOf<TrashRow?>(null) }

    LaunchedEffect(reload) {
        try {
            rows = g.core.trashEntries().sortedByDescending { it.deletedAt }
            error = null
        } catch (e: FfiException) {
            g.session.check(e)
            error = e.plain()
        }
    }

    fun restore(t: TrashRow) {
        busy = t.id
        scope.launch {
            try {
                g.core.restoreTrash(t.id)
                Toast.makeText(ctx, "Put back in ${t.folder.ifEmpty { "its library" }}", Toast.LENGTH_LONG).show()
                open = null
                runCatching { g.core.syncListing() }
                g.listingChanged.value++
                reload++
            } catch (e: FfiException) {
                g.session.check(e)
                Toast.makeText(ctx, e.plain(), Toast.LENGTH_LONG).show()
            } finally {
                busy = null
            }
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Trash") },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
            )
        },
    ) { pad ->
        val list = rows
        val err = error
        if (list != null && err != null) {
            // Showing the last list; a reload (after a restore) didn't reach the PC.
            Banner(err, LocalExtraColors.current.warning, Modifier.padding(pad)) { reload++ }
        }
        when {
            list == null && err != null ->
                StateMessage(Icons.Outlined.CloudOff, "Can't reach your PC", err, Modifier.padding(pad), action = "Try again") { reload++ }
            list == null -> Loading(Modifier.padding(pad))
            list.isEmpty() ->
                StateMessage(
                    Icons.Outlined.Delete, "Trash is empty",
                    "Photos you delete wait here, on your PC, for a while, so you can put them back.",
                    Modifier.padding(pad),
                )
            else -> LazyColumn(Modifier.fillMaxSize().padding(pad), contentPadding = PaddingValues(bottom = Tokens.Space.xl)) {
                item {
                    Text(
                        "What you deleted waits here, on your PC, until its time runs out. Tap one to see it; Restore puts it back where it was.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.sm),
                    )
                }
                items(list, key = { it.id }) { t ->
                    val days = ((t.purgeAt - System.currentTimeMillis() + 86_399_999L) / 86_400_000L).coerceAtLeast(0)
                    ListItem(
                        modifier = if (t.isDir || server == null) Modifier else Modifier.clickable { open = t },
                        leadingContent = {
                            if (t.isDir || server == null) {
                                Icon(if (t.isDir) Icons.Outlined.Folder else Icons.Outlined.Image, null)
                            } else {
                                Thumb(server, t)
                            }
                        },
                        headlineContent = { Text(t.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        supportingContent = {
                            Text(
                                listOf(
                                    t.folder.ifEmpty { "Library" },
                                    formatBytes(t.size.toLong()),
                                    "deleted ${relativeTime(t.deletedAt)}",
                                    when (days) { 0L -> "goes today"; 1L -> "1 day left"; else -> "$days days left" },
                                ).joinToString(" · "),
                                maxLines = 2,
                            )
                        },
                        trailingContent = {
                            OutlinedButton(onClick = { restore(t) }, enabled = busy == null) { Text("Restore") }
                        },
                    )
                }
            }
        }
    }

    val shown = open
    if (shown != null && server != null) {
        TrashViewer(shown, server, busy == null, onRestore = { restore(shown) }, onClose = { open = null })
    }
}

/** The list's small picture; the icon shows until it loads (or for a file without one). */
@Composable
private fun Thumb(server: String, t: TrashRow) {
    Box(
        Modifier.size(56.dp).clip(RoundedCornerShape(8.dp)).background(MaterialTheme.colorScheme.surfaceVariant),
        contentAlignment = Alignment.Center,
    ) {
        Icon(Icons.Outlined.Image, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        AsyncImage(trashPicture(server, t.id, 360), null, Modifier.matchParentSize(), contentScale = ContentScale.Crop)
        if (t.isVideo) Icon(Icons.Filled.PlayCircle, null, Modifier.size(24.dp), tint = Color.White)
    }
}

/** A deleted photo full screen (pinch to zoom), or a deleted video playing; Restore from here too. */
@Composable
private fun TrashViewer(t: TrashRow, server: String, canRestore: Boolean, onRestore: () -> Unit, onClose: () -> Unit) {
    val g = LocalContext.current.graph
    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        Box(Modifier.fillMaxSize().background(Color.Black)) {
            var row by remember { mutableIntStateOf(0) } // the Restore row's height: a video's time bar sits on it
            if (t.isVideo) {
                TrashVideo(trashOriginal(server, t.id), g.session.token, row)
            } else {
                val image = rememberZoomableImageState(rememberZoomableState(zoomSpec = ZoomSpec(maxZoomFactor = 6f)))
                var failed by remember { mutableStateOf(false) }
                if (failed) {
                    Column(Modifier.align(Alignment.Center).padding(Tokens.Space.xl), horizontalAlignment = Alignment.CenterHorizontally) {
                        Icon(Icons.Outlined.Image, null, Modifier.size(48.dp), tint = Color.White.copy(alpha = 0.7f))
                        Text("No picture of this file. Restore it to open it on your PC.", color = Color.White, textAlign = TextAlign.Center)
                    }
                } else if (!image.isImageDisplayed) {
                    AsyncImage(trashPicture(server, t.id, 360), null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit, onError = { failed = true })
                }
                ZoomableAsyncImage(
                    model = trashPicture(server, t.id, 2160),
                    contentDescription = t.name,
                    state = image,
                    imageLoader = g.viewerLoader,
                    modifier = Modifier.fillMaxSize(),
                )
            }
            Row(
                Modifier.fillMaxWidth().background(Color.Black.copy(alpha = 0.45f)).statusBarsPadding()
                    .padding(horizontal = Tokens.Space.sm, vertical = Tokens.Space.xs),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(onClick = onClose) { Icon(Icons.Filled.Close, "Close", tint = Color.White) }
                Text(t.name, color = Color.White, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            }
            Row(
                Modifier.align(Alignment.BottomCenter).fillMaxWidth()
                    .background(if (t.isVideo) VideoBarColor else Color.Black.copy(alpha = 0.45f)) // one panel with the time bar
                    .onSizeChanged { row = it.height }
                    .navigationBarsPadding().padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.sm),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    "Deleted ${relativeTime(t.deletedAt)} · in the Trash on your PC",
                    color = Color.White.copy(alpha = 0.85f),
                    style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.weight(1f),
                )
                Button(onClick = onRestore, enabled = canRestore) { Text("Restore") }
            }
        }
    }
}

/** Streams the deleted video from the PC with the device token (seeking uses Range requests). */
@Composable
private fun TrashVideo(url: String, token: String?, row: Int) {
    val ctx = LocalContext.current
    val player = remember(url) {
        val http = DefaultHttpDataSource.Factory()
            .setDefaultRequestProperties(token?.let { mapOf("Authorization" to "Bearer $it") } ?: emptyMap())
        ExoPlayer.Builder(ctx).setMediaSourceFactory(DefaultMediaSourceFactory(http)).build().apply {
            setMediaItem(ExoItem.fromUri(url))
            prepare()
            playWhenReady = true
        }
    }
    DisposableEffect(player) { onDispose { player.release() } }
    // Centered on the screen; only the time bar is lifted, onto the Restore row below it.
    VideoSurface(player, rowHeight = row)
}
