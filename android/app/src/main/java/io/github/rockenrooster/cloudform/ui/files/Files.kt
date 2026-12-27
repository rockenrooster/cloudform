package io.github.rockenrooster.cloudform.ui.files

import android.content.Intent
import android.net.Uri
import android.provider.Settings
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
import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.ui.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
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
import io.github.rockenrooster.cloudform.ui.GroupHeader
import io.github.rockenrooster.cloudform.ui.LocalSnack
import io.github.rockenrooster.cloudform.ui.RefreshBox
import io.github.rockenrooster.cloudform.data.isPicture
import io.github.rockenrooster.cloudform.data.isVideo
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.material.icons.outlined.Android
import androidx.compose.material.icons.outlined.AudioFile
import androidx.compose.material.icons.outlined.Code
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.FolderZip
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material.icons.automirrored.outlined.InsertDriveFile
import androidx.compose.material.icons.outlined.PictureAsPdf
import androidx.compose.material.icons.outlined.Slideshow
import androidx.compose.material.icons.outlined.TableChart
import androidx.compose.material.icons.outlined.Videocam
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.nestedscroll.nestedScroll
import io.github.rockenrooster.cloudform.ui.Loading
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.SpeedText
import io.github.rockenrooster.cloudform.ui.StateMessage
import io.github.rockenrooster.cloudform.text.formatBytes
import io.github.rockenrooster.cloudform.text.plural
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import io.github.rockenrooster.cloudform.ui.Callout
import io.github.rockenrooster.cloudform.ui.Tone
import io.github.rockenrooster.cloudform.ui.theme.KindColors
import io.github.rockenrooster.cloudform.ui.theme.LocalKindColors
import io.github.rockenrooster.cloudform.ui.settings.AccountButton
import io.github.rockenrooster.cloudform.ui.Routes

/** A kind of file: its icon, and its colour from the theme's [KindColors] (light or dark). */
private class FileKind(val icon: ImageVector, val color: (KindColors) -> Color)

private val Pdf = FileKind(Icons.Outlined.PictureAsPdf) { it.pdf }
private val Doc = FileKind(Icons.Outlined.Description) { it.doc }
private val Sheet = FileKind(Icons.Outlined.TableChart) { it.sheet }
private val Slides = FileKind(Icons.Outlined.Slideshow) { it.slides }
private val Zip = FileKind(Icons.Outlined.FolderZip) { it.zip }
private val Audio = FileKind(Icons.Outlined.AudioFile) { it.audio }
private val Movie = FileKind(Icons.Outlined.Videocam) { it.movie }
private val Picture = FileKind(Icons.Outlined.Image) { it.picture }
private val Code = FileKind(Icons.Outlined.Code) { it.code }
private val App = FileKind(Icons.Outlined.Android) { it.app }
private val Other = FileKind(Icons.AutoMirrored.Outlined.InsertDriveFile) { it.code }

private fun kindOf(name: String, mime: String?): FileKind {
    val ext = name.substringAfterLast('.', "").lowercase()
    return when {
        ext == "pdf" || mime == "application/pdf" -> Pdf
        ext in setOf("doc", "docx", "odt", "rtf", "txt", "md", "pages") || mime?.startsWith("text/plain") == true -> Doc
        ext in setOf("xls", "xlsx", "ods", "csv", "numbers") -> Sheet
        ext in setOf("ppt", "pptx", "odp", "key") -> Slides
        ext in setOf("zip", "7z", "rar", "tar", "gz", "bz2", "xz") -> Zip
        ext in setOf("mp3", "m4a", "aac", "wav", "ogg", "oga", "opus", "flac") || mime?.startsWith("audio/") == true -> Audio
        isVideo(name) || mime?.startsWith("video/") == true -> Movie
        isPicture(name) || mime?.startsWith("image/") == true -> Picture
        ext in setOf("html", "htm", "svg", "json", "xml", "js", "ts", "css", "py", "kt", "rs", "sh", "ps1") -> Code
        ext == "apk" -> App
        else -> Other
    }
}

/**
 * A file's or folder's picture in a list: a tile tinted by kind (PDFs red, documents blue, sheets green,
 * ...), so a folder of files reads at a glance. [content] draws over it (a thumbnail, when there is one).
 */
@Composable
internal fun FileTile(name: String, isDir: Boolean, mime: String? = null, content: @Composable () -> Unit = {}) {
    val k = if (isDir) null else kindOf(name, mime)
    val color = k?.color?.invoke(LocalKindColors.current) ?: MaterialTheme.colorScheme.primary
    Surface(shape = MaterialTheme.shapes.medium, color = color.copy(alpha = 0.16f), modifier = Modifier.size(48.dp)) {
        Box(contentAlignment = Alignment.Center) {
            Icon(k?.icon ?: Icons.Outlined.Folder, null, tint = color)
            content()
        }
    }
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
    val bar = TopAppBarDefaults.pinnedScrollBehavior()
    val bottom = padding.calculateBottomPadding()
    Scaffold(
        modifier = Modifier.padding(bottom = bottom).consumeWindowInsets(PaddingValues(bottom = bottom)).nestedScroll(bar.nestedScrollConnection),
        topBar = { TopAppBar(title = { Text("Files") }, actions = { AccountButton() }, scrollBehavior = bar) },
    ) { pad ->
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
    val snack = LocalSnack.current
    var reload by remember { mutableIntStateOf(0) }
    var refreshing by remember { mutableStateOf(false) }
    val uploads by FileUploads.items.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { withContext(Dispatchers.IO) { FileUploads.load(ctx) } }
    val libraries by produceState<List<MediaLibrary>?>(null, reload) {
        if (reload > 0) {
            try {
                g.syncListing()
            } catch (e: FfiException) {
                g.session.check(e)
                snack.show(e.plain())
            }
        }
        value = withContext(Dispatchers.IO) { runCatching { g.core.libraries() }.getOrDefault(emptyList()) }
        refreshing = false
    }
    RefreshBox(refreshing = refreshing, onRefresh = { refreshing = true; reload++ }, modifier = Modifier.fillMaxSize()) {
        val libs = libraries
        when {
            libs == null -> Loading()
            libs.isEmpty() -> StateMessage(Icons.Outlined.FolderOff, "No folders yet", "Your library folders show up here after the first sync. Pull down to check again.")
            else -> LazyColumn(Modifier.fillMaxSize()) {
                val active = uploads.count { it.state == FileUploads.State.Queued || it.state == FileUploads.State.Sending }
                val failed = uploads.count { it.state == FileUploads.State.Failed }
                if (active > 0 || failed > 0) {
                    item(key = "uploads") {
                        Callout(
                            if (active > 0) "Sending ${plural(active, "file")} to Cloud…" else "${plural(failed, "file")} didn't go to Cloud.",
                            if (failed > 0 && active == 0) Tone.Error else Tone.Info,
                            Modifier.padding(horizontal = Tokens.Space.md, vertical = Tokens.Space.xs),
                            action = "See",
                        ) { nav.navigate(Routes.UPLOADS) }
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
                                    (if (lib.online) "" else if (Words.current.admin) " · drive not connected to your PC" else " · not available right now") + (if (!lib.writable) " · read-only" else ""),
                            )
                        },
                        modifier = Modifier.clickable { nav.navigate(Routes.folder(lib.id, "")) },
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
        item(key = "media") { GroupHeader("Photos and videos") }
        if (!canSee) {
            item(key = "media-access") {
                ListItem(
                    leadingContent = { Icon(Icons.Outlined.PhoneAndroid, null) },
                    headlineContent = { Text("CloudForm can't see this phone's photos") },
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
        items(phoneFolders.orEmpty(), key = { "b:" + it.id }) { b -> PhoneFolderRow(b, following = b.id in g.settings.buckets) { nav.navigate(Routes.phoneFolder(b.id, b.name)) } }
        phoneDocumentFolders(this, ctx, nav)
    }
}

/** Files going up to the PC: progress, and a retry for any that didn't make it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun UploadsScreen() {
    val snack = LocalSnack.current
    val ctx = LocalContext.current
    val nav = LocalNav.current
    LaunchedEffect(Unit) { withContext(Dispatchers.IO) { FileUploads.load(ctx) } }
    val items by FileUploads.items.collectAsStateWithLifecycle()
    val bar = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(bar.nestedScrollConnection),
        topBar = {
            TopAppBar(
                scrollBehavior = bar,
                title = { Text("Sending to Cloud") },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
                actions = {
                    SpeedText(Modifier.padding(end = Tokens.Space.sm))
                    if (items.any { it.state == FileUploads.State.Done || it.state == FileUploads.State.Failed }) {
                        TextButton(onClick = { FileUploads.clearFinished(ctx) }) { Text("Clear finished") }
                    }
                },
            )
        },
    ) { pad ->
        if (items.isEmpty()) {
            StateMessage(Icons.Outlined.CloudUpload, "Nothing is being sent", "Files you upload from this phone show here until they're in Cloud.", Modifier.padding(pad))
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
                                        FileUploads.State.Done -> "In Cloud · ${formatBytes(u.size)}"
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
                                FileUploads.State.Queued -> IconButton(
                                    onClick = {
                                        // A kept-backed-up folder's file isn't skipped for good: say so.
                                        if (FileUploads.cancel(ctx, u.id)) snack.show("Not now: it goes with the next backup.")
                                    },
                                ) { Icon(Icons.Outlined.Close, "Don't send ${u.name}") }
                                else -> {}
                            }
                        },
                    )
                }
            }
        }
    }
}
