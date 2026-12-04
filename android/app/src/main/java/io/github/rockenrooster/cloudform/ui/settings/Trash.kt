package io.github.rockenrooster.cloudform.ui.settings

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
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
import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.ui.ListItem
import androidx.compose.material3.MaterialTheme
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
import coil3.compose.AsyncImage
import io.github.rockenrooster.cloudform.ui.viewer.VideoBarColor
import io.github.rockenrooster.cloudform.ui.viewer.ChromeAction
import io.github.rockenrooster.cloudform.ui.viewer.DismissableViewer
import io.github.rockenrooster.cloudform.ui.viewer.ViewerActions
import io.github.rockenrooster.cloudform.ui.viewer.ViewerHeader
import io.github.rockenrooster.cloudform.ui.viewer.ViewerWindow
import io.github.rockenrooster.cloudform.ui.viewer.ZoomPhoto
import io.github.rockenrooster.cloudform.ui.viewer.barEnter
import io.github.rockenrooster.cloudform.ui.viewer.barExit
import io.github.rockenrooster.cloudform.ui.Hint
import io.github.rockenrooster.cloudform.ui.LocalSnack
import io.github.rockenrooster.cloudform.ui.VideoBadge
import androidx.compose.material.icons.outlined.RestoreFromTrash
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.ui.input.nestedscroll.nestedScroll
import io.github.rockenrooster.cloudform.ui.viewer.VideoSurface
import io.github.rockenrooster.cloudform.ui.viewer.rememberPcPlayer
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.TrashRow
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.Loading
import io.github.rockenrooster.cloudform.ui.StateMessage
import io.github.rockenrooster.cloudform.text.formatBytes
import io.github.rockenrooster.cloudform.text.relativeTime
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import kotlinx.coroutines.launch
import me.saket.telephoto.zoomable.ZoomSpec
import me.saket.telephoto.zoomable.coil3.ZoomableAsyncImage
import me.saket.telephoto.zoomable.rememberZoomableImageState
import me.saket.telephoto.zoomable.rememberZoomableState
import io.github.rockenrooster.cloudform.ui.viewer.FreeRotationOnClose
import io.github.rockenrooster.cloudform.ui.viewer.RotateButton
import io.github.rockenrooster.cloudform.ui.Callout
import io.github.rockenrooster.cloudform.ui.Tone
import androidx.compose.foundation.combinedClickable
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.outlined.RadioButtonUnchecked
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.TextButton
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import io.github.rockenrooster.cloudform.ui.gallery.ActionBar
import io.github.rockenrooster.cloudform.ui.gallery.BarAction
import io.github.rockenrooster.cloudform.ui.gallery.SelectionBar
import io.github.rockenrooster.cloudform.text.plural

/** A picture of a deleted file, made on the PC: small for the list, viewer-sized when opened. */
private fun trashPicture(server: String, id: Long, size: Int) = "$server/api/v1/trash/$id/preview?size=$size"

private fun trashOriginal(server: String, id: Long) = "$server/api/v1/trash/$id/original"

private val VIDEO = Regex("""\.(mp4|mov|m4v|3gp|3g2|mkv|webm|avi)$""", RegexOption.IGNORE_CASE)

private val TrashRow.isVideo get() = VIDEO.containsMatchIn(name)

/**
 * What this account deleted, waiting in Cloud's Trash. Tap one to see it (Restore is there too);
 * touch and hold to pick several, then one Restore puts them all back where they were.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TrashScreen() {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val snack = LocalSnack.current
    val scope = rememberCoroutineScope()
    val server = g.session.serverUrl
    var rows by remember { mutableStateOf<List<TrashRow>?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var reload by remember { mutableIntStateOf(0) }
    var open by remember { mutableStateOf<TrashRow?>(null) }
    val sel = remember { mutableStateMapOf<Long, TrashRow>() }
    var restoring by remember { mutableStateOf<Pair<Int, Int>?>(null) } // which one of how many, while putting back

    LaunchedEffect(reload) {
        try {
            rows = g.core.trashEntries().sortedByDescending { it.deletedAt }
            error = null
        } catch (e: FfiException) {
            g.session.check(e)
            error = e.plain()
        }
    }

    /** Puts [items] back one after another, then brings the library up to date once. */
    fun restore(items: List<TrashRow>) {
        if (restoring != null || items.isEmpty()) return
        scope.launch {
            var done = 0
            var why: String? = null
            items.forEachIndexed { i, t ->
                restoring = i to items.size
                try {
                    g.core.restoreTrash(t.id)
                    done++
                } catch (e: FfiException) {
                    g.session.check(e)
                    why = e.plain()
                }
            }
            restoring = null
            sel.clear()
            open = null
            if (done > 0) {
                // A file put back in Files changes no photo: its folder reloads all the same.
                if (runCatching { g.syncListing() }.getOrDefault(0uL) == 0uL) g.listingChanged.value++
            }
            reload++
            snack.show(
                when {
                    why == null && items.size == 1 -> "Put back in ${items[0].folder.ifEmpty { "its library" }}"
                    why == null -> "Put back ${plural(done, "item")} where they were"
                    done == 0 -> why.orEmpty()
                    else -> "Put back $done of ${items.size}. $why"
                },
            )
        }
    }

    fun toggle(t: TrashRow) {
        if (sel.remove(t.id) == null) sel[t.id] = t
    }

    val selecting = sel.isNotEmpty()
    val bar = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(bar.nestedScrollConnection),
        topBar = {
            if (selecting) {
                SelectionBar(sel.size, onClear = { if (restoring == null) sel.clear() }) {
                    val all = rows.orEmpty()
                    if (sel.size < all.size && restoring == null) TextButton(onClick = { all.forEach { sel[it.id] = it } }) { Text("Select all") }
                }
            } else {
                TopAppBar(
                    title = { Text("Trash") },
                    navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
                    scrollBehavior = bar,
                )
            }
        },
        bottomBar = {
            if (selecting) {
                Column {
                    restoring?.let { (i, n) -> LinearProgressIndicator(progress = { (i + 1f) / n }, Modifier.fillMaxWidth()) }
                    ActionBar {
                        BarAction(
                            Icons.Outlined.RestoreFromTrash,
                            restoring?.let { (i, n) -> "Putting back ${i + 1} of $n…" } ?: "Restore",
                            enabled = restoring == null,
                        ) { restore(sel.values.sortedByDescending { it.deletedAt }) }
                    }
                }
            }
        },
    ) { pad ->
        val list = rows
        val err = error
        // Showing the last list when a reload (after a restore) didn't reach Cloud: said in the list's flow.
        val stale: @Composable () -> Unit = {
            if (list != null && err != null) {
                Callout(err, Tone.Warning, Modifier.padding(Tokens.Space.md), action = "Try again") { reload++ }
            }
        }
        when {
            list == null && err != null ->
                StateMessage(Icons.Outlined.CloudOff, "Can't reach ${Words.current.pc}", err, Modifier.padding(pad), action = "Try again") { reload++ }
            list == null -> Loading(Modifier.padding(pad))
            list.isEmpty() -> Column(Modifier.padding(pad)) {
                stale()
                StateMessage(
                    Icons.Outlined.Delete, "Trash is empty",
                    "Photos and files you delete wait here, in Cloud, for a while, so you can put them back.",
                )
            }
            else -> LazyColumn(Modifier.fillMaxSize().padding(pad), contentPadding = PaddingValues(bottom = Tokens.Space.xl)) {
                if (err != null) item(key = "stale") { stale() }
                item {
                    Hint("What you deleted waits here, in Cloud, until its time runs out. Tap one to see it, or touch and hold to pick some to put back.")
                }
                items(list, key = { it.id }) { t ->
                    val days = ((t.purgeAt - System.currentTimeMillis() + 86_399_999L) / 86_400_000L).coerceAtLeast(0)
                    val selected = sel.containsKey(t.id)
                    val opens = !t.isDir && server != null
                    ListItem(
                        modifier = Modifier
                            .combinedClickable(
                                enabled = restoring == null,
                                onClickLabel = if (selecting || !opens) "Select" else "Open",
                                onLongClickLabel = "Select",
                                // A folder can't be opened here: a tap picks it.
                                onClick = { if (selecting || !opens) toggle(t) else open = t },
                                onLongClick = { toggle(t) },
                            )
                            .semantics { if (selecting) this.selected = selected },
                        leadingContent = {
                            if (opens && server != null) Thumb(server, t) else Icon(if (t.isDir) Icons.Outlined.Folder else Icons.Outlined.Image, null)
                        },
                        headlineContent = { Text(t.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        // Where it was and how big; then when it was deleted and how long it stays.
                        supportingContent = {
                            Column {
                                Text("${t.folder.ifEmpty { "Library" }} · ${formatBytes(t.size.toLong())}", maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text(
                                    "Deleted ${relativeTime(t.deletedAt)} · " + when (days) { 0L -> "goes today"; 1L -> "1 day left"; else -> "$days days left" },
                                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                                )
                            }
                        },
                        trailingContent = if (selecting) {
                            {
                                Icon(
                                    if (selected) Icons.Filled.CheckCircle else Icons.Outlined.RadioButtonUnchecked, null,
                                    tint = if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline,
                                )
                            }
                        } else null,
                        colors = ListItemDefaults.colors(containerColor = if (selected) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent),
                    )
                }
            }
        }
    }

    val shown = open
    if (shown != null && server != null) {
        TrashViewer(shown, server, restoring == null, onRestore = { restore(listOf(shown)) }, onClose = { open = null })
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
        if (t.isVideo) VideoBadge(null, Modifier.align(Alignment.TopEnd))
    }
}

/** A deleted photo full screen (pinch to zoom), or a deleted video playing; Restore from here too. */
@Composable
private fun TrashViewer(t: TrashRow, server: String, canRestore: Boolean, onRestore: () -> Unit, onClose: () -> Unit) {
    val g = LocalContext.current.graph
    // The photo viewer's own pieces: the same header, tiles and drag-down-to-close.
    var zoomed by remember { mutableStateOf(false) }
    DismissableViewer(onClose, dismissEnabled = !zoomed) {
        var row by remember { mutableIntStateOf(0) } // the Restore row's height: a video's time bar sits on it
        var bars by remember { mutableStateOf(true) } // the header and Restore: a tap flips them
        FreeRotationOnClose()
        ViewerWindow(bars)
        if (t.isVideo) {
            TrashVideo(trashOriginal(server, t.id), row, bars) { bars = it }
        } else {
            var failed by remember { mutableStateOf(false) }
            if (failed) {
                Column(Modifier.align(Alignment.Center).padding(Tokens.Space.xl), horizontalAlignment = Alignment.CenterHorizontally) {
                    Icon(Icons.Outlined.Image, null, Modifier.size(48.dp), tint = Color.White.copy(alpha = 0.7f))
                    Text("No picture of this file. Restore it, then open it in Files.", color = Color.White, textAlign = TextAlign.Center)
                }
            }
            ZoomPhoto(
                trashPicture(server, t.id, 2160), trashPicture(server, t.id, 360), t.name,
                onTap = { bars = !bars }, onZoomed = { zoomed = it }, onError = { failed = true },
            )
        }
        AnimatedVisibility(bars, enter = barEnter(top = true), exit = barExit(top = true)) {
            ViewerHeader(t.name, "Deleted ${relativeTime(t.deletedAt)} · in Cloud's Trash", onClose) { RotateButton() }
        }
        AnimatedVisibility(bars, Modifier.align(Alignment.BottomCenter), enter = barEnter(top = false), exit = barExit(top = false)) {
            ViewerActions(if (t.isVideo) VideoBarColor else Color.Black.copy(alpha = 0.45f), onHeight = { row = it }) {
                ChromeAction(Icons.Outlined.RestoreFromTrash, "Restore", enabled = canRestore, onClick = onRestore)
            }
        }
    }
}

/** Streams the deleted video from the PC. */
@Composable
private fun TrashVideo(url: String, row: Int, bars: Boolean, onBars: (Boolean) -> Unit) {
    val ctx = LocalContext.current
    val player = rememberPcPlayer(url, url)
    // Centered on the screen; only the time bar is lifted, onto the Restore row below it.
    VideoSurface(player, rowHeight = row, shown = bars, onShown = onBars)
}
