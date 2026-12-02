package io.github.rockenrooster.cloudform.ui.files

import android.content.Intent
import android.net.Uri
import android.provider.Settings
import android.widget.Toast
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.CloudDone
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Cloud
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.CloudUpload
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.FolderOff
import androidx.compose.material.icons.outlined.PhoneAndroid
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.TaskAlt
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coil3.compose.AsyncImage
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.MediaLibrary
import io.github.rockenrooster.cloudform.data.Bucket
import io.github.rockenrooster.cloudform.data.FileUploads
import io.github.rockenrooster.cloudform.data.LocalThumb
import io.github.rockenrooster.cloudform.data.MediaAccess
import io.github.rockenrooster.cloudform.data.PhoneMedia
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.Banner
import io.github.rockenrooster.cloudform.ui.Loading
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.StateMessage
import io.github.rockenrooster.cloudform.ui.backup.phoneFolderRoute
import io.github.rockenrooster.cloudform.ui.formatBytes
import io.github.rockenrooster.cloudform.ui.plural
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** A folder in a library on the PC (Cloud side of Files). */
fun folderRoute(libraryId: Long, dir: String) = "folder/$libraryId?dir=${Uri.encode(dir)}"

@Composable
internal fun Section(title: String) {
    Text(
        title,
        style = MaterialTheme.typography.labelLarge,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier.padding(start = Tokens.Space.lg, top = Tokens.Space.lg, bottom = Tokens.Space.xs).semantics { heading() },
    )
}

/**
 * Files: every folder in one place. Cloud is the libraries on the PC (photos and documents alike);
 * This phone is the phone's own folders. The switch remembers the last side opened.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FilesScreen(padding: PaddingValues) {
    val g = LocalContext.current.graph
    var side by remember { mutableStateOf(g.settings.filesSide) }
    Scaffold(modifier = Modifier.padding(bottom = padding.calculateBottomPadding()), topBar = { TopAppBar(title = { Text("Files") }) }) { pad ->
        Column(Modifier.padding(top = pad.calculateTopPadding()).fillMaxSize()) {
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.xs)) {
                listOf("cloud" to "Cloud", "phone" to "This phone").forEachIndexed { i, (key, label) ->
                    SegmentedButton(
                        selected = side == key,
                        onClick = {
                            side = key
                            g.settings.filesSide = key
                        },
                        shape = SegmentedButtonDefaults.itemShape(i, 2),
                        icon = { SegmentedButtonDefaults.Icon(side == key) { Icon(if (i == 0) Icons.Outlined.Cloud else Icons.Outlined.PhoneAndroid, null, Modifier.size(18.dp)) } },
                    ) { Text(label) }
                }
            }
            if (side == "cloud") CloudSide() else PhoneSide()
        }
    }
}

/** The libraries this account sees on the PC, photo and Files libraries in one list. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CloudSide() {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    var reload by remember { mutableIntStateOf(0) }
    var refreshing by remember { mutableStateOf(false) }
    val uploads by FileUploads.items.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { FileUploads.load(ctx) }
    val libraries by produceState<List<MediaLibrary>?>(null, reload) {
        if (reload > 0) {
            try {
                g.syncListing()
            } catch (e: FfiException) {
                g.session.check(e)
                Toast.makeText(ctx, e.plain(), Toast.LENGTH_LONG).show()
            }
        }
        value = withContext(Dispatchers.IO) { runCatching { g.core.libraries() }.getOrDefault(emptyList()) }
        refreshing = false
    }
    PullToRefreshBox(isRefreshing = refreshing, onRefresh = { refreshing = true; reload++ }, modifier = Modifier.fillMaxSize()) {
        val libs = libraries
        when {
            libs == null -> Loading()
            libs.isEmpty() -> StateMessage(Icons.Outlined.FolderOff, "No folders yet", "Your PC's library folders show up here after the first sync. Pull down to check again.")
            else -> LazyColumn(Modifier.fillMaxSize()) {
                val active = uploads.count { it.state == FileUploads.State.Queued || it.state == FileUploads.State.Sending }
                val failed = uploads.count { it.state == FileUploads.State.Failed }
                if (active > 0 || failed > 0) {
                    item(key = "uploads") {
                        Banner(
                            if (active > 0) "Sending ${plural(active, "file")} to your PC…" else "${plural(failed, "file")} didn't go to your PC. Tap to see.",
                            if (failed > 0 && active == 0) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary,
                        ) { nav.navigate("uploads") }
                    }
                }
                items(libs.sortedWith(compareBy({ it.kind == "files" }, { it.name.lowercase() })), key = { it.id }) { lib ->
                    ListItem(
                        leadingContent = {
                            Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.primaryContainer, modifier = Modifier.size(48.dp)) {
                                Box(contentAlignment = Alignment.Center) {
                                    Icon(if (lib.kind == "files") Icons.Outlined.Folder else Icons.Outlined.PhotoLibrary, null, tint = MaterialTheme.colorScheme.onPrimaryContainer)
                                }
                            }
                        },
                        headlineContent = { Text(lib.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        supportingContent = {
                            Text(
                                (if (lib.kind == "files") "Files" else plural(lib.itemCount, "photo or video", "photos and videos")) +
                                    (if (!lib.online) " · drive not connected on the PC" else "") + (if (!lib.writable) " · read-only" else ""),
                            )
                        },
                        modifier = Modifier.clickable { nav.navigate(folderRoute(lib.id, "")) },
                    )
                }
            }
        }
    }
}

/** A phone folder: its newest photo, name, size, and whether it backs up. */
@Composable
private fun PhoneFolderRow(b: Bucket, following: Boolean, onClick: () -> Unit) {
    val extra = LocalExtraColors.current
    ListItem(
        leadingContent = {
            Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainer, modifier = Modifier.size(56.dp)) {
                b.cover?.let { AsyncImage(LocalThumb(it, 192), null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize()) }
            }
        },
        headlineContent = { Text(b.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        supportingContent = { Text(plural(b.count, "item") + if (following) " · backs up" else " · not backed up") },
        trailingContent = {
            Icon(
                if (following) Icons.Filled.CloudDone else Icons.Outlined.CloudOff,
                if (following) "Backs up" else "Not backed up",
                tint = if (following) extra.success else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        },
        modifier = Modifier.clickable(onClick = onClick),
    )
}

/** This phone's own folders: its photo folders (backed up or not) and, from there, everything else. */
@Composable
private fun PhoneSide() {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val phoneFolders by produceState<List<Bucket>?>(null) {
        value = withContext(Dispatchers.IO) { runCatching { PhoneMedia.buckets(ctx) }.getOrDefault(emptyList()) }
    }
    val canSee = PhoneMedia.access(ctx) != MediaAccess.None
    LazyColumn(Modifier.fillMaxSize()) {
        item(key = "media") { Section("Photos and videos") }
        if (!canSee) {
            item(key = "media-access") {
                ListItem(
                    leadingContent = { Icon(Icons.Outlined.PhoneAndroid, null) },
                    headlineContent = { Text("Cloudform can't see this phone's photos") },
                    supportingContent = { Text("Allow Photos and videos in Settings to browse its folders here.") },
                    modifier = Modifier.clickable {
                        ctx.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${ctx.packageName}")))
                    },
                )
            }
        } else if (phoneFolders?.isEmpty() == true) {
            item(key = "media-none") {
                ListItem(leadingContent = { Icon(Icons.Outlined.PhoneAndroid, null) }, headlineContent = { Text("No photos or videos on this phone") })
            }
        } else if (phoneFolders == null) {
            item(key = "media-loading") { Box(Modifier.fillMaxWidth().padding(Tokens.Space.lg)) { LinearProgressIndicator(Modifier.fillMaxWidth()) } }
        }
        items(phoneFolders.orEmpty(), key = { "b:" + it.id }) { b -> PhoneFolderRow(b, following = b.id in g.settings.buckets) { nav.navigate(phoneFolderRoute(b.id, b.name)) } }
        phoneDocumentFolders(this, ctx, nav)
    }
}

/** Files going up to the PC: progress, and a retry for any that didn't make it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun UploadsScreen() {
    val ctx = LocalContext.current
    val nav = LocalNav.current
    LaunchedEffect(Unit) { FileUploads.load(ctx) }
    val items by FileUploads.items.collectAsStateWithLifecycle()
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Sending to your PC") },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
                actions = {
                    if (items.any { it.state == FileUploads.State.Done || it.state == FileUploads.State.Failed }) {
                        TextButton(onClick = { FileUploads.clearFinished(ctx) }) { Text("Clear finished") }
                    }
                },
            )
        },
    ) { pad ->
        if (items.isEmpty()) {
            StateMessage(Icons.Outlined.CloudUpload, "Nothing is being sent", "Files you upload from this phone show here until they're on your PC.", Modifier.padding(pad))
        } else {
            LazyColumn(Modifier.padding(pad).fillMaxSize()) {
                items(items.asReversed(), key = { it.id }) { u ->
                    ListItem(
                        leadingContent = {
                            Icon(
                                when (u.state) {
                                    FileUploads.State.Done -> Icons.Outlined.TaskAlt
                                    FileUploads.State.Failed -> Icons.Outlined.ErrorOutline
                                    else -> Icons.Outlined.CloudUpload
                                },
                                null,
                                tint = if (u.state == FileUploads.State.Failed) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary,
                            )
                        },
                        headlineContent = { Text(u.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        supportingContent = {
                            Column {
                                Text(
                                    when (u.state) {
                                        FileUploads.State.Done -> "On your PC · ${formatBytes(u.size)}"
                                        FileUploads.State.Failed -> u.error ?: "Didn't send"
                                        FileUploads.State.Sending -> "${formatBytes(u.sent)} of ${formatBytes(u.size)}"
                                        FileUploads.State.Queued -> "Waiting · ${formatBytes(u.size)}"
                                    },
                                    color = if (u.state == FileUploads.State.Failed) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                                if (u.state == FileUploads.State.Sending || u.state == FileUploads.State.Queued) {
                                    LinearProgressIndicator(progress = { if (u.size > 0) u.sent.toFloat() / u.size else 0f }, modifier = Modifier.fillMaxWidth().padding(top = 6.dp))
                                }
                            }
                        },
                        trailingContent = {
                            when (u.state) {
                                FileUploads.State.Failed -> IconButton(onClick = { FileUploads.retry(ctx, u.id) }) { Icon(Icons.Outlined.Refresh, "Try ${u.name} again") }
                                FileUploads.State.Queued -> IconButton(onClick = { FileUploads.cancel(ctx, u.id) }) { Icon(Icons.Outlined.Close, "Don't send ${u.name}") }
                                else -> {}
                            }
                        },
                    )
                }
            }
        }
    }
}
