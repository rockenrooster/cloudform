package io.github.rockenrooster.cloudform.ui.files

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.PlayCircle
import androidx.compose.material.icons.outlined.Archive
import androidx.compose.material.icons.outlined.AudioFile
import androidx.compose.material.icons.outlined.CreateNewFolder
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Download
import androidx.compose.material.icons.automirrored.outlined.DriveFileMove
import androidx.compose.material.icons.outlined.DriveFileRenameOutline
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.FolderOff
import androidx.compose.material.icons.outlined.GridView
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material.icons.outlined.InsertDriveFile
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.MoveToInbox
import androidx.compose.material.icons.outlined.PhotoAlbum
import androidx.compose.material.icons.outlined.RadioButtonUnchecked
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.Upload
import androidx.compose.material.icons.outlined.Videocam
import androidx.compose.material.icons.automirrored.outlined.ViewList
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.ui.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.FileProvider
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.media3.common.util.UnstableApi
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import io.github.rockenrooster.cloudform.ui.viewer.VideoSurface
import io.github.rockenrooster.cloudform.ui.viewer.ViewerWindow
import io.github.rockenrooster.cloudform.ui.viewer.rememberPcPlayer
import io.github.rockenrooster.cloudform.ui.ChoiceChip
import io.github.rockenrooster.cloudform.ui.GroupHeader
import io.github.rockenrooster.cloudform.ui.LocalSnack
import io.github.rockenrooster.cloudform.ui.PhotoPress
import io.github.rockenrooster.cloudform.ui.RefreshBox
import io.github.rockenrooster.cloudform.ui.VideoBadge
import io.github.rockenrooster.cloudform.ui.gallery.ListSource
import io.github.rockenrooster.cloudform.ui.gallery.SelectionActions
import io.github.rockenrooster.cloudform.ui.gallery.SelectionMark
import io.github.rockenrooster.cloudform.ui.gallery.TimelineGrid
import io.github.rockenrooster.cloudform.ui.gallery.pickGround
import io.github.rockenrooster.cloudform.ui.gallery.pickInset
import io.github.rockenrooster.cloudform.ui.gallery.rememberPick
import io.github.rockenrooster.cloudform.ui.viewer.ChromeAction
import io.github.rockenrooster.cloudform.ui.viewer.DismissableViewer
import io.github.rockenrooster.cloudform.ui.viewer.VideoBarColor
import io.github.rockenrooster.cloudform.ui.viewer.ViewerActions
import io.github.rockenrooster.cloudform.ui.viewer.ViewerHeader
import io.github.rockenrooster.cloudform.ui.viewer.ZoomPhoto
import io.github.rockenrooster.cloudform.ui.viewer.barEnter
import io.github.rockenrooster.cloudform.ui.viewer.barExit
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.outlined.Sort
import androidx.compose.material.icons.filled.Check
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.VerticalDivider
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.Folder
import io.github.rockenrooster.cloudform.data.Cloud
import io.github.rockenrooster.cloudform.data.CloudEntry
import io.github.rockenrooster.cloudform.data.CloudListing
import io.github.rockenrooster.cloudform.data.FileUploads
import io.github.rockenrooster.cloudform.data.isPicture
import io.github.rockenrooster.cloudform.data.isVideo
import io.github.rockenrooster.cloudform.data.joinPath
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.DangerConfirm
import io.github.rockenrooster.cloudform.ui.Loading
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.StateMessage
import io.github.rockenrooster.cloudform.ui.formatBytes
import io.github.rockenrooster.cloudform.ui.gallery.Placeholders
import io.github.rockenrooster.cloudform.ui.gallery.SectionHeader
import io.github.rockenrooster.cloudform.ui.gallery.SelectionBar
import io.github.rockenrooster.cloudform.ui.gallery.fullWidth
import io.github.rockenrooster.cloudform.ui.plural
import io.github.rockenrooster.cloudform.ui.relativeTime
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.ui.thumbRequest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import io.github.rockenrooster.cloudform.data.PcFile
import io.github.rockenrooster.cloudform.ui.viewer.FreeRotationOnClose
import io.github.rockenrooster.cloudform.ui.viewer.RotateButton
import io.github.rockenrooster.cloudform.ui.viewer.SaveItems
import io.github.rockenrooster.cloudform.ui.viewer.ViewerMenu
import io.github.rockenrooster.cloudform.ui.viewer.rememberPhoneSave
import androidx.compose.runtime.collectAsState
import io.github.rockenrooster.cloudform.ui.viewer.CastButton
import io.github.rockenrooster.cloudform.ui.viewer.TvVideo
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.width
import io.github.rockenrooster.cloudform.data.Downloads
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material.icons.automirrored.outlined.Send
import io.github.rockenrooster.cloudform.ui.gallery.ActionBar
import io.github.rockenrooster.cloudform.ui.gallery.BarAction
import io.github.rockenrooster.cloudform.ui.LocalChrome
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import io.github.rockenrooster.cloudform.ui.PasswordField
import io.github.rockenrooster.cloudform.ui.Routes

/** What a download or open is doing right now, for the progress dialog. */
private class Busy(val text: String, val job: Job? = null) {
    var done by mutableStateOf(0L)
    var total by mutableStateOf(0L)
}

/**
 * A folder on the PC, in any library. Subfolders first, then photos and videos, then other files.
 * Photo libraries show the photos the phone already knows (instantly, even offline) in the gallery
 * grid with its viewer; Files libraries' photos are drawn by the PC on request.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalFoundationApi::class)
@Composable
fun CloudFolderScreen(libraryId: Long, dir: String) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val server = g.session.serverUrl ?: return
    val scope = rememberCoroutineScope()
    val snack = LocalSnack.current
    var reload by remember { mutableIntStateOf(0) }
    var refreshing by remember { mutableStateOf(false) }
    val library = remember(libraryId) { runCatching { g.core.libraries() }.getOrNull()?.firstOrNull { it.id == libraryId } }
    val photoLib = library?.kind != "files"
    var listing by remember { mutableStateOf<CloudListing?>(null) }
    var local by remember { mutableStateOf<Folder?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    val changed by g.listingChanged.collectAsStateWithLifecycle()
    LaunchedEffect(libraryId, dir, reload, changed) {
        if (photoLib) local = withContext(Dispatchers.IO) { runCatching { g.core.folder(libraryId, dir) }.getOrNull()?.also { Placeholders.warm(it.items) } }
        try {
            listing = Cloud.list(g, libraryId, dir)
            error = null
        } catch (e: Exception) {
            if (e is FfiException) g.session.check(e)
            error = e.plain()
            if (refreshing) snack.show(e.plain())
        }
        refreshing = false
    }
    val title = dir.substringAfterLast('/').ifEmpty { library?.name ?: "Folder" }
    val writable = listing?.writable ?: (library?.writable == true)
    // Folders first, then by the order picked in the menu (remembered for every folder).
    val sort = g.settings.filesSort
    val entries = listing?.entries.orEmpty().sortedWith(
        when (sort) {
            "newest" -> compareBy<CloudEntry>({ !it.isDir }, { -it.modifiedAt }, { it.name.lowercase() })
            "size" -> compareBy({ !it.isDir }, { -it.size }, { it.name.lowercase() })
            else -> compareBy({ !it.isDir }, { it.name.lowercase() })
        },
    )
    // Offline: the folders the phone knows from its own index.
    val dirs = if (listing != null) entries.filter { it.isDir } else local?.dirs.orEmpty().map { CloudEntry(it.name, true, 0, 0, null, null) }
    val covers = local?.dirs.orEmpty().associateBy { it.name }
    val items = local?.items.orEmpty()
    val media = if (photoLib) emptyList() else entries.filter { !it.isDir && isPicture(it.name) }
    val others = entries.filter { !it.isDir && (if (photoLib) it.uid == null else !isPicture(it.name)) }
    // Mostly documents: a list. Mostly photos (or only folders): a grid. Either can be flipped.
    val viewKey = "$libraryId/$dir"
    var flipped by remember(viewKey) { mutableStateOf(flippedViews[viewKey]) }
    val asList = listing != null && (flipped ?: (others.size > (if (photoLib) items.size else media.size)))
    // What the swipe viewer shows: a Files library's photos, or any library's when shown as a list.
    val viewable = if (asList) entries.filter { !it.isDir && isPicture(it.name) } else media

    val sel = remember { mutableStateMapOf<String, CloudEntry>() }
    val mediaSel = remember { mutableStateMapOf<String, Boolean>() }
    LaunchedEffect(sel.size) { if (sel.isNotEmpty()) mediaSel.clear() }
    LaunchedEffect(mediaSel.size) { if (mediaSel.isNotEmpty()) sel.clear() }
    LaunchedEffect(libraryId, dir) { sel.clear() }
    BackHandler(sel.isNotEmpty()) { sel.clear() }

    var busy by remember { mutableStateOf<Busy?>(null) }
    var naming by remember { mutableStateOf<CloudEntry?>(null) }
    var newFolder by remember { mutableStateOf(false) }
    var moving by remember { mutableStateOf<List<CloudEntry>?>(null) }
    var sharing by remember { mutableStateOf<List<CloudEntry>?>(null) } // Share was tapped: these
    var deleting by remember { mutableStateOf<List<CloudEntry>?>(null) }
    var requesting by remember { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    var viewing by remember { mutableStateOf<Int?>(null) }
    val pathOf = { e: CloudEntry -> joinPath(dir, e.name) }

    fun say(text: String) = snack.show(text)

    fun act(done: String?, f: suspend () -> Unit) = scope.launch {
        try {
            f()
            if (done != null) say(done)
            sel.clear()
            reload++
        } catch (e: Exception) {
            say(e.plain())
        }
    }

    /** Downloads [es] into [into] (a cache folder), showing progress; null if it was cancelled or failed. */
    suspend fun fetch(es: List<CloudEntry>, into: File, text: String): List<File>? {
        val b = Busy(text, kotlin.coroutines.coroutineContext[Job])
        busy = b
        return try {
            es.map { e ->
                val f = File(into, "${libraryId}_${pathOf(e).hashCode()}_${e.modifiedAt}/${e.name}")
                if (!f.exists() || f.length() != e.size) {
                    f.parentFile?.listFiles()?.forEach { it.delete() }
                    Cloud.download(g, libraryId, pathOf(e), f) { d, t -> b.done = d; b.total = if (t > 0) t else e.size }
                }
                f
            }
        } catch (e: kotlinx.coroutines.CancellationException) {
            null
        } catch (e: Exception) {
            say(e.plain())
            null
        } finally {
            busy = null
        }
    }

    fun open(e: CloudEntry) {
        if (e.isDir) {
            nav.navigate(Routes.folder(libraryId, pathOf(e)))
            return
        }
        if ((asList || !photoLib) && isPicture(e.name)) {
            viewing = viewable.indexOf(e).coerceAtLeast(0)
            return
        }
        scope.launch {
            val f = fetch(listOf(e), File(ctx.cacheDir, "open"), "Opening “${e.name}”")?.firstOrNull() ?: return@launch
            openOnPhone(ctx, f, ::say)
        }
    }

    /**
     * A phone renames and moves only what this account added (like it deletes): checks first, so a
     * dialog never opens just to be refused.
     */
    fun ifOwned(list: List<CloudEntry>, what: String, then: () -> Unit) {
        scope.launch {
            try {
                val refused = Cloud.refused(g, libraryId, list.map(pathOf))
                when {
                    refused.isEmpty() -> then()
                    refused.size == list.size -> say("From a phone you can $what only what you added. Do the others in Cloudform in a browser.")
                    else -> say("${plural(refused.size, "of these isn't", "of these aren't")} yours: from a phone you can $what only what you added. Pick just yours, or use a browser.")
                }
            } catch (e: Exception) {
                say(e.plain())
            }
        }
    }

    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isEmpty()) return@rememberLauncherForActivityResult
        val files = uris.mapNotNull { u ->
            runCatching { ctx.contentResolver.takePersistableUriPermission(u, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
            describe(ctx, u)?.let { (name, size) -> Triple(u, name, size) }
        }
        FileUploads.add(ctx, libraryId, dir, files)
        snack.show("Sending ${plural(files.size, "file")} to “$title”. You can leave the app.", "See") { nav.navigate(Routes.UPLOADS) }
    }

    // Delete: only what this account may (the PC says which); the rest waits for a browser.
    fun askDelete(list: List<CloudEntry>) {
        scope.launch {
            try {
                val refused = Cloud.refused(g, libraryId, list.map(pathOf)).toSet()
                val ok = list.filter { pathOf(it) !in refused }
                if (ok.isEmpty()) say("From a phone you can delete only what you added. Delete the others in Cloudform in a browser.")
                else deleting = ok
            } catch (e: Exception) {
                say(e.plain())
            }
        }
    }
    val bar = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(bar.nestedScrollConnection),
        bottomBar = {
            when {
                mediaSel.isNotEmpty() -> SelectionActions(mediaSel) { reload++ }
                sel.isNotEmpty() -> FilesActions(
                    picked = sel.values.toList(),
                    writable = writable,
                    onSave = {
                        Downloads.save(ctx, sel.values.filter { !it.isDir }.map { PcFile(Cloud.fileUrl(server, libraryId, pathOf(it)), it.name, mimeOf(it.name)) })
                        sel.clear()
                    },
                    onShare = { sharing = sel.values.toList() },
                    onRename = { sel.values.first().let { e -> ifOwned(listOf(e), "rename") { naming = e } } },
                    onMove = { sel.values.toList().let { list -> ifOwned(list, "move") { moving = list } } },
                    onDelete = { askDelete(sel.values.toList()) },
                )
            }
        },
        topBar = {
            when {
                mediaSel.isNotEmpty() -> SelectionBar(mediaSel)
                sel.isNotEmpty() -> SelectionBar(sel.size, onClear = { sel.clear() })
                else -> TopAppBar(
                    title = { Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
                    scrollBehavior = bar,
                    actions = {
                        if (writable && listing != null) {
                            IconButton(onClick = { pick.launch(arrayOf("*/*")) }) { Icon(Icons.Outlined.Upload, "Upload files here") }
                            IconButton(onClick = { newFolder = true }) { Icon(Icons.Outlined.CreateNewFolder, "New folder") }
                        }
                        IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, "More for this folder") }
                        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                            if (listing != null) {
                                DropdownMenuItem(text = { Text("Share a link to this folder") }, leadingIcon = { Icon(Icons.Outlined.Link, null) }, onClick = {
                                    menu = false
                                    act(null) { shareLink(ctx, title, Cloud.link(g, libraryId, dir, true)) }
                                })
                            }
                            if (writable && listing != null) {
                                DropdownMenuItem(text = { Text("Request files") }, leadingIcon = { Icon(Icons.Outlined.MoveToInbox, null) }, onClick = {
                                    menu = false
                                    requesting = true
                                })
                            }
                            if (photoLib && dir.isNotEmpty()) {
                                DropdownMenuItem(text = { Text("Show in Albums") }, leadingIcon = { Icon(Icons.Outlined.PhotoAlbum, null) }, onClick = {
                                    menu = false
                                    act("“$title” is in Albums now") { g.core.linkFolder(libraryId, dir) }
                                })
                            }
                            if (listing != null) {
                                DropdownMenuItem(
                                    text = { Text(if (asList) "Show as a grid" else "Show as a list") },
                                    leadingIcon = { Icon(if (asList) Icons.Outlined.GridView else Icons.AutoMirrored.Outlined.ViewList, null) },
                                    onClick = {
                                        menu = false
                                        flipped = !asList
                                        flippedViews[viewKey] = !asList
                                    },
                                )
                            }
                            if (listing != null) {
                                HorizontalDivider()
                                listOf("name" to "Sort by name", "newest" to "Newest first", "size" to "Biggest first").forEach { (key, label) ->
                                    DropdownMenuItem(
                                        text = { Text(label) },
                                        leadingIcon = { Icon(Icons.AutoMirrored.Outlined.Sort, null) },
                                        trailingIcon = { if (sort == key) Icon(Icons.Filled.Check, "In use") },
                                        onClick = {
                                            menu = false
                                            g.settings.filesSort = key
                                        },
                                    )
                                }
                            }
                        }
                    },
                )
            }
        },
    ) { pad ->
        val nothing = dirs.isEmpty() && items.isEmpty() && media.isEmpty() && others.isEmpty()
        when {
            listing == null && local == null && error != null ->
                StateMessage(Icons.Outlined.FolderOff, "Can't open this folder", error, Modifier.padding(pad), "Try again") { reload++ }
            listing == null && local == null -> Loading(Modifier.padding(pad))
            nothing && listing != null -> StateMessage(
                Icons.Outlined.Folder, "This folder is empty",
                if (writable) "Upload files from this phone with the button at the top." else null, Modifier.padding(pad),
            )
            else -> RefreshBox(refreshing = refreshing, onRefresh = { refreshing = true; reload++ }, modifier = Modifier.padding(top = pad.calculateTopPadding())) {
                // The box sits under the bar (so the pull shows); what scrolls in it pads only the foot.
                @Suppress("NAME_SHADOWING") val pad = PaddingValues(bottom = pad.calculateBottomPadding())
                val selecting = sel.isNotEmpty()
                val crumbs: @Composable () -> Unit = { Breadcrumbs(libraryId, library?.name ?: "Library", dir) }
                val note: @Composable () -> Unit = {
                    if (error != null && listing == null) {
                        Text(
                            "Offline: showing the photos this phone knows. Other files show when ${Words.current.pc} is back.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.sm),
                        )
                    } else if (listing?.writable == false) {
                        Row(Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.sm), verticalAlignment = Alignment.CenterVertically) {
                            Icon(Icons.Outlined.Lock, null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                            Spacer(Modifier.width(Tokens.Space.xs))
                            Text("Read-only: browse, open and share here.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
                val rowFor: @Composable (CloudEntry) -> Unit = { e ->
                    EntryRow(
                        e, server, libraryId, pathOf(e), cover = covers[e.name]?.cover, count = covers[e.name]?.count?.toInt() ?: e.items,
                        selected = sel.containsKey(e.name), selecting = selecting,
                        onClick = { if (selecting) toggle(sel, e) else open(e) },
                        onLongClick = { toggle(sel, e) },
                    )
                }
                if (asList) {
                    LazyColumn(Modifier.fillMaxSize(), contentPadding = pad) {
                        item(key = "crumbs") { crumbs() }
                        item(key = "note") { note() }
                        items(entries, key = { (if (it.isDir) "d:" else "f:") + it.name }) { e -> rowFor(e) }
                    }
                } else if (photoLib) {
                    val source = remember(items) { ListSource(items) }
                    // "Photos and videos" only when something else is listed too; alone, the day titles say it.
                    val photosTitle = items.isNotEmpty() && (dirs.isNotEmpty() || others.isNotEmpty())
                    val headerRows = 2 + (if (dirs.isNotEmpty()) 1 + dirs.size else 0) + (if (photosTitle) 1 else 0)
                    TimelineGrid(
                        source, mediaSel, server, contentPadding = pad, headerCount = headerRows,
                        header = {
                            fullWidth("crumbs") { crumbs() }
                            fullWidth("note") { note() }
                            if (dirs.isNotEmpty()) {
                                fullWidth("dirs-h") { GroupHeader("Folders") }
                                dirs.forEach { d -> fullWidth("dir:${d.name}") { rowFor(d) } }
                            }
                            if (photosTitle) fullWidth("items-h") { GroupHeader("Photos and videos") }
                        },
                        footer = {
                            if (others.isNotEmpty()) {
                                fullWidth("files-h") { GroupHeader("Files") }
                                others.forEach { e -> fullWidth("file:${e.name}") { rowFor(e) } }
                            }
                        },
                    )
                } else {
                    LazyVerticalGrid(GridCells.Adaptive(112.dp), contentPadding = pad, modifier = Modifier.fillMaxSize()) {
                        fullWidth("crumbs") { crumbs() }
                        fullWidth("note") { note() }
                        if (dirs.isNotEmpty()) {
                            fullWidth("dirs-h") { GroupHeader("Folders") }
                            dirs.forEach { d -> fullWidth("dir:${d.name}") { rowFor(d) } }
                        }
                        if (media.isNotEmpty()) {
                            fullWidth("media-h") { GroupHeader("Photos and videos") }
                            items(media, key = { "m:" + it.name }) { m ->
                                MediaCell(
                                    m, server, libraryId, pathOf(m), selected = sel.containsKey(m.name), selecting = selecting,
                                    onClick = { if (selecting) toggle(sel, m) else open(m) },
                                    onLongClick = { toggle(sel, m) },
                                )
                            }
                        }
                        if (others.isNotEmpty()) {
                            fullWidth("files-h") { GroupHeader("Files") }
                            others.forEach { e -> fullWidth("file:${e.name}") { rowFor(e) } }
                        }
                    }
                }
            }
        }
    }

    busy?.let { b -> BusyDialog(b) { b.job?.cancel(); busy = null } }

    if (newFolder) {
        NameDialog("New folder", "Folder name", "", "Create", onDismiss = { newFolder = false }) { name ->
            newFolder = false
            act("Made “$name”") { Cloud.mkdir(g, libraryId, dir, name) }
        }
    }
    naming?.let { e ->
        NameDialog(if (e.isDir) "Rename folder" else "Rename file", "New name", e.name, "Rename", onDismiss = { naming = null }) { name ->
            naming = null
            if (name != e.name) act("Renamed") { Cloud.rename(g, libraryId, pathOf(e), name) }
        }
    }
    moving?.let { list ->
        MoveDialog(libraryId, library?.name ?: "Library", dir, list.map(pathOf), onDismiss = { moving = null }) { dest ->
            moving = null
            act("Moved ${plural(list.size, "item")}") { Cloud.move(g, libraryId, list.map(pathOf), dest) }
        }
    }
    deleting?.let { list ->
        DangerConfirm(
            title = if (list.size == 1) "Move “${list[0].name}” to the Trash?" else "Move ${plural(list.size, "item")} to the Trash?",
            text = "They go to the Trash. You can undo this right after, or restore them from the Trash for a while." +
                (if (list.any { it.isDir }) " Folders go with everything inside them." else "") +
                (if (list.size < sel.size) " The others stay: from a phone you delete only what you added." else ""),
            confirm = "Move to Trash",
            onConfirm = {
                deleting = null
                scope.launch {
                    try {
                        val ids = Cloud.delete(g, libraryId, list.map(pathOf))
                        sel.clear()
                        reload++
                        snack.show("Moved ${plural(list.size, "item")} to the Trash", "Undo") {
                            // The app's scope: the undo still happens if this folder was left meanwhile.
                            g.scope.launch {
                                try {
                                    ids.forEach { Cloud.restore(g, it) }
                                    g.listingChanged.value++
                                    snack.show("Put back")
                                } catch (e: Exception) {
                                    snack.show(e.plain())
                                }
                            }
                        }
                    } catch (e: Exception) {
                        say(e.plain())
                    }
                }
            },
            onDismiss = { deleting = null },
        )
    }
    if (requesting) {
        RequestFilesDialog(title, onDismiss = { requesting = false }) { t, note, expiresAt, maxBytes, perPerson, password ->
            requesting = false
            act(null) {
                val url = Cloud.requestFiles(g, libraryId, dir, t, note, expiresAt, maxBytes, perPerson, password)
                shareLink(ctx, t, url)
            }
        }
    }
    // Share means one thing: a link, or a copy to another app (the selection and the viewer alike).
    fun send(files: List<CloudEntry>) = scope.launch {
        val got = fetch(files, File(ctx.cacheDir, "shared"), if (files.size == 1) "Getting “${files[0].name}” ready" else "Getting ${plural(files.size, "file")} ready") ?: return@launch
        shareFiles(ctx, got)
    }
    fun link(e: CloudEntry) = act(null) { shareLink(ctx, e.name, Cloud.link(g, libraryId, pathOf(e), e.isDir)) }
    sharing?.let { list ->
        val files = list.filter { !it.isDir }
        FileShareSheet(
            onLink = if (list.size == 1) ({ link(list[0]) }) else null,
            onSend = if (files.isNotEmpty()) ({ send(files) }) else null,
        ) { sharing = null }
    }
    viewing?.let { start ->
        CloudViewer(
            server, libraryId, viewable.map { it to pathOf(it) }, start,
            onShare = { e -> sharing = listOf(e) },
            onSave = { e -> Downloads.save(ctx, listOf(PcFile(Cloud.fileUrl(server, libraryId, pathOf(e)), e.name, mimeOf(e.name)))) },
        ) { viewing = null }
    }
}

/** Folders shown the other way round (grid or list), remembered while the app runs. */
private val flippedViews = mutableMapOf<String, Boolean>()

private fun toggle(sel: MutableMap<String, CloudEntry>, e: CloudEntry) {
    if (sel.remove(e.name) == null) sel[e.name] = e
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun EntryRow(
    e: CloudEntry,
    server: String,
    lib: Long,
    path: String,
    cover: io.github.rockenrooster.cloudform.core.MediaItem?,
    /** A folder: how many things are in it, when known. */
    count: Int?,
    selected: Boolean,
    selecting: Boolean,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
) {
    val ctx = LocalContext.current
    ListItem(
        leadingContent = {
            FileTile(e.name, e.isDir) {
                when {
                    cover != null -> AsyncImage(thumbRequest(ctx, server, cover, 192), null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
                    !e.isDir && isPicture(e.name) ->
                        AsyncImage(Cloud.thumbUrl(server, lib, path, e.modifiedAt), null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
                }
            }
        },
        headlineContent = { Text(e.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        supportingContent = {
            // "12 items · 2 days ago" for a folder, "2 days ago · 4.4 MB" for a file.
            val parts = listOfNotNull(
                if (e.isDir) count?.let { if (it >= 10_000) "10,000+ items" else plural(it, "item") } else null,
                e.modifiedAt.takeIf { it > 0 }?.let(::relativeTime),
                if (e.isDir) null else formatBytes(e.size),
            )
            if (parts.isNotEmpty()) Text(parts.joinToString(" · "), maxLines = 1)
        },
        trailingContent = if (selecting) {
            { Icon(if (selected) Icons.Filled.CheckCircle else Icons.Outlined.RadioButtonUnchecked, if (selected) "Selected" else "Not selected", tint = if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline) }
        } else null,
        colors = androidx.compose.material3.ListItemDefaults.colors(
            containerColor = if (selected) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent,
        ),
        modifier = Modifier.combinedClickable(onClick = onClick, onLongClick = onLongClick, onLongClickLabel = "Select"),
    )
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun MediaCell(e: CloudEntry, server: String, lib: Long, path: String, selected: Boolean, selecting: Boolean, onClick: () -> Unit, onLongClick: () -> Unit) {
    val pick = rememberPick(selecting, selected)
    Box(
        Modifier.padding(1.dp).aspectRatio(1f)
            .pickGround(pick, MaterialTheme.colorScheme.secondaryContainer)
            .combinedClickable(interactionSource = null, indication = PhotoPress, onClick = onClick, onLongClick = onLongClick, onLongClickLabel = "Select")
            .semantics { contentDescription = e.name; if (selecting) this.selected = selected },
    ) {
        Box(Modifier.fillMaxSize().pickInset(pick).background(MaterialTheme.colorScheme.surfaceContainer), contentAlignment = Alignment.Center) {
            Icon(if (isVideo(e.name)) Icons.Outlined.Videocam else Icons.Outlined.Image, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            AsyncImage(Cloud.thumbUrl(server, lib, path, e.modifiedAt), null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
            if (isVideo(e.name)) VideoBadge(null, Modifier.align(Alignment.TopEnd))
        }
        if (selecting) SelectionMark(selected, Modifier.align(Alignment.TopStart))
    }
}

/**
 * Where this folder is: the library, then each folder down to this one. Tapping one goes back up to
 * it (through the folders already open when they're on the way, else straight there).
 */
@Composable
private fun Breadcrumbs(libraryId: Long, libraryName: String, dir: String) {
    if (dir.isEmpty()) return
    val nav = LocalNav.current
    val parts = dir.split('/')
    fun goTo(target: String) {
        val stack = nav.currentBackStack.value
        val keep = stack.lastOrNull {
            it.destination.route == "folder/{lib}?dir={dir}" && it.arguments?.getLong("lib") == libraryId && it.arguments?.getString("dir").orEmpty() == target
        }
        if (keep != null) {
            while (nav.currentBackStackEntry != keep && nav.popBackStack()) continue
        } else {
            nav.navigate(Routes.folder(libraryId, target))
        }
    }
    // Deep down, the row starts at its end: the folder you're in shows, the way up scrolls.
    val state = rememberLazyListState()
    LaunchedEffect(dir) { state.scrollToItem(parts.size * 2) }
    LazyRow(
        state = state,
        contentPadding = PaddingValues(horizontal = Tokens.Space.md),
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.fillMaxWidth(),
    ) {
        item { Crumb(libraryName) { goTo("") } }
        parts.forEachIndexed { i, name ->
            item {
                Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            item {
                if (i == parts.lastIndex) Crumb(name, current = true) {}
                else Crumb(name) { goTo(parts.take(i + 1).joinToString("/")) }
            }
        }
    }
}

@Composable
private fun Crumb(name: String, current: Boolean = false, onClick: () -> Unit) {
    Text(
        name,
        style = MaterialTheme.typography.labelLarge,
        color = if (current) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.primary,
        maxLines = 1,
        modifier = Modifier.minimumInteractiveComponentSize().clip(MaterialTheme.shapes.small)
            .then(if (current) Modifier else Modifier.clickable(role = Role.Button, onClick = onClick))
            .padding(horizontal = Tokens.Space.sm, vertical = Tokens.Space.sm),
    )
}

/**
 * The bar under picked files, like the one under picked photos: Share, Save and More, then Delete
 * past a line, so a tap meant for the others can't land on it.
 */
@Composable
private fun FilesActions(
    picked: List<CloudEntry>,
    writable: Boolean,
    onSave: () -> Unit,
    onShare: () -> Unit,
    onRename: () -> Unit,
    onMove: () -> Unit,
    onDelete: () -> Unit,
) {
    val chrome = LocalChrome.current
    DisposableEffect(Unit) {
        chrome.selectionBars++
        onDispose { chrome.selectionBars-- }
    }
    var more by remember { mutableStateOf(false) }
    val files = picked.count { !it.isDir }
    ActionBar {
        BarAction(Icons.Outlined.Share, "Share", enabled = files > 0 || picked.size == 1, onClick = onShare)
        BarAction(Icons.Outlined.Download, "Save", enabled = files > 0, onClick = onSave)
        if (writable) {
            Box(Modifier.weight(1f)) {
                Row { BarAction(Icons.Outlined.MoreVert, "More") { more = true } } // the menu opens from it
                DropdownMenu(expanded = more, onDismissRequest = { more = false }) {
                    if (picked.size == 1) {
                        DropdownMenuItem(text = { Text("Rename") }, leadingIcon = { Icon(Icons.Outlined.DriveFileRenameOutline, null) }, onClick = { more = false; onRename() })
                    }
                    DropdownMenuItem(text = { Text("Move") }, leadingIcon = { Icon(Icons.AutoMirrored.Outlined.DriveFileMove, null) }, onClick = { more = false; onMove() })
                }
            }
            VerticalDivider(Modifier.height(32.dp).padding(horizontal = Tokens.Space.xs))
            BarAction(Icons.Outlined.Delete, "Delete", danger = true, onClick = onDelete)
        }
    }
}

/** Share, in Files: a link anyone can open, or a copy sent to another app. A row shows only when it can work. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun FileShareSheet(onLink: (() -> Unit)?, onSend: (() -> Unit)?, onDismiss: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(Modifier.padding(bottom = Tokens.Space.lg)) {
            onLink?.let { go ->
                ListItem(
                    leadingContent = { Icon(Icons.Outlined.Link, null) },
                    headlineContent = { Text("Create link") },
                    supportingContent = { Text("Anyone with the link can open it") },
                    modifier = Modifier.clickable { onDismiss(); go() },
                )
            }
            onSend?.let { go ->
                ListItem(
                    leadingContent = { Icon(Icons.AutoMirrored.Outlined.Send, null) },
                    headlineContent = { Text("Send to another app") },
                    supportingContent = { Text("A copy, at full quality") },
                    modifier = Modifier.clickable { onDismiss(); go() },
                )
            }
        }
    }
}

@Composable
private fun BusyDialog(b: Busy, onCancel: () -> Unit) {
    AlertDialog(
        onDismissRequest = {},
        title = { Text(b.text) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                if (b.total > 0) {
                    LinearProgressIndicator(progress = { (b.done.toFloat() / b.total).coerceIn(0f, 1f) }, modifier = Modifier.fillMaxWidth())
                    Text("${formatBytes(b.done)} of ${formatBytes(b.total)}", style = MaterialTheme.typography.bodySmall)
                } else {
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                }
            }
        },
        confirmButton = {},
        dismissButton = { if (b.job != null) TextButton(onClick = onCancel) { Text("Cancel") } },
    )
}

/** A name to type: it opens focused with the old name selected up to its extension, so typing replaces it. */
@Composable
private fun NameDialog(title: String, label: String, start: String, confirm: String, onDismiss: () -> Unit, onDone: (String) -> Unit) {
    val stem = start.lastIndexOf('.').takeIf { it > 0 } ?: start.length
    var value by remember { mutableStateOf(TextFieldValue(start, TextRange(0, stem))) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    val name = value.text
    val ok = name.isNotBlank() && !name.contains('/') && !name.contains('\\')
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            OutlinedTextField(
                value, { value = it }, label = { Text(label) }, singleLine = true, isError = name.isNotEmpty() && !ok,
                modifier = Modifier.focusRequester(focus),
            )
        },
        confirmButton = { TextButton(onClick = { onDone(name.trim()) }, enabled = ok) { Text(confirm) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

/** Pick a folder in the same library to move things into. */
@Composable
private fun MoveDialog(lib: Long, libName: String, start: String, moving: List<String>, onDismiss: () -> Unit, onPick: (String) -> Unit) {
    val g = LocalContext.current.graph
    var at by remember { mutableStateOf(start) }
    var dirs by remember { mutableStateOf<List<String>?>(null) }
    var err by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(at) {
        dirs = null
        err = null
        try {
            dirs = Cloud.list(g, lib, at).entries.filter { it.isDir }.map { it.name }.sortedBy { it.lowercase() }
        } catch (e: Exception) {
            err = e.plain()
        }
    }
    val inside = { p: String -> moving.any { p == it || p.startsWith("$it/") } }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Move to…") },
        text = {
            Column {
                Text(if (at.isEmpty()) libName else "$libName / $at", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                Box(Modifier.heightIn(min = 120.dp, max = 360.dp)) {
                    val list = dirs
                    val problem = err
                    when {
                        problem != null -> Text(problem, color = MaterialTheme.colorScheme.error)
                        list == null -> LinearProgressIndicator(Modifier.fillMaxWidth().padding(top = Tokens.Space.md))
                        else -> LazyColumn {
                            if (at.isNotEmpty()) item {
                                ListItem(
                                    headlineContent = { Text("Up a folder") },
                                    leadingContent = { Icon(Icons.AutoMirrored.Filled.ArrowBack, null) },
                                    modifier = Modifier.clickable { at = at.substringBeforeLast('/', "") },
                                )
                            }
                            items(list) { d ->
                                val p = joinPath(at, d)
                                ListItem(
                                    headlineContent = { Text(d, color = if (inside(p)) MaterialTheme.colorScheme.outline else MaterialTheme.colorScheme.onSurface) },
                                    leadingContent = { Icon(Icons.Outlined.Folder, null) },
                                    modifier = if (inside(p)) Modifier else Modifier.clickable { at = p },
                                )
                            }
                            if (list.isEmpty()) item { Text("No folders in here.", color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(Tokens.Space.md)) }
                        }
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = { onPick(at) }, enabled = at != start && !inside(at)) { Text("Move here") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

/** An upload link into this folder: anyone with it sends files here, never seeing what's in it. */
@Composable
private fun RequestFilesDialog(
    folder: String,
    onDismiss: () -> Unit,
    onMake: (title: String, note: String, expiresAt: Long?, maxBytes: Long?, perPerson: Boolean, password: String) -> Unit,
) {
    var title by remember { mutableStateOf("Files for $folder") }
    var note by remember { mutableStateOf("") }
    var days by remember { mutableIntStateOf(7) }
    var gb by remember { mutableIntStateOf(10) }
    var perPerson by remember { mutableStateOf(false) }
    var password by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Request files") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm), modifier = Modifier.verticalScroll(rememberScrollState())) {
                Text("Anyone with the link can send files into “$folder”, without seeing what's there.", style = MaterialTheme.typography.bodySmall)
                OutlinedTextField(title, { title = it }, label = { Text("Title they see") }, singleLine = true)
                OutlinedTextField(note, { note = it }, label = { Text("A note for them (optional)") }, minLines = 2)
                Text("Works for", style = MaterialTheme.typography.labelLarge)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.xs)) {
                    listOf(1 to "1 day", 7 to "7 days", 30 to "30 days", 0 to "Never").forEach { (d, l) -> ChoiceChip(days == d, l) { days = d } }
                }
                Text("Room for", style = MaterialTheme.typography.labelLarge)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.xs)) {
                    listOf(1 to "1 GB", 10 to "10 GB", 50 to "50 GB", 0 to "No limit").forEach { (n, l) -> ChoiceChip(gb == n, l) { gb = n } }
                }
                PasswordField(password, { password = it }, "Password (optional)")
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("A folder for each person")
                        Text("Each sender's files go in a folder named after them.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Switch(perPerson, { perPerson = it })
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    onMake(
                        title.trim().ifEmpty { "Files for $folder" }, note,
                        if (days == 0) null else System.currentTimeMillis() + days * 86_400_000L,
                        if (gb == 0) null else gb * 1_000_000_000L, perPerson, password,
                    )
                },
            ) { Text("Make the link") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

/**
 * Photos and videos of a Files library, full screen: swipe between them; videos stream from the PC.
 * The photo viewer's own pieces: its header, zoom, tiles, and drag down to close.
 */
@androidx.annotation.OptIn(UnstableApi::class)
@Composable
private fun CloudViewer(
    server: String,
    lib: Long,
    files: List<Pair<CloudEntry, String>>,
    start: Int,
    onShare: (CloudEntry) -> Unit,
    onSave: (CloudEntry) -> Unit,
    onClose: () -> Unit,
) {
    val ctx = LocalContext.current
    val pager = rememberPagerState(start) { files.size }
    val size = if (ctx.resources.displayMetrics.widthPixels > 1400) 2160 else 1600
    var zoomed by remember { mutableStateOf(false) }
    var row by remember { mutableIntStateOf(0) }
    var bars by remember { mutableStateOf(true) } // the header and the buttons: a tap flips them
    var menu by remember { mutableStateOf(false) } // the ⋮ menu is open
    val save = rememberPhoneSave()
    val casting = ctx.graph.casting
    val tv by casting.tv.collectAsState() // casting: the TV shows what's open here
    LaunchedEffect(pager.settledPage, tv) {
        val (e, path) = files.getOrNull(pager.settledPage) ?: return@LaunchedEffect
        if (tv != null) casting.showFile(lib, path, e.name, isVideo(e.name), mimeOf(e.name), e.modifiedAt)
    }
    DismissableViewer(onClose, dismissEnabled = !zoomed) {
        FreeRotationOnClose()
        ViewerWindow(bars)
        HorizontalPager(pager, Modifier.fillMaxSize(), key = { files[it].second }, userScrollEnabled = !zoomed) { i ->
            val (e, path) = files[i]
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                if (isVideo(e.name) && pager.currentPage == i && tv != null) {
                    AsyncImage(Cloud.thumbUrl(server, lib, path, e.modifiedAt, size), e.name, contentScale = ContentScale.Fit, modifier = Modifier.fillMaxSize())
                    TvVideo(tv!!, row)
                } else if (isVideo(e.name) && pager.currentPage == i) {
                    val player = rememberPcPlayer(path, Cloud.fileUrl(server, lib, path, inline = true))
                    VideoSurface(player, rowHeight = row, description = e.name, shown = bars, onShown = { bars = it }, hold = menu)
                } else if (isVideo(e.name)) {
                    AsyncImage(Cloud.thumbUrl(server, lib, path, e.modifiedAt, size), e.name, contentScale = ContentScale.Fit, modifier = Modifier.fillMaxSize())
                    Icon(Icons.Filled.PlayCircle, "Video", Modifier.size(64.dp), tint = Color.White)
                } else {
                    ZoomPhoto(
                        ImageRequest.Builder(ctx).data(Cloud.thumbUrl(server, lib, path, e.modifiedAt, size)).build(),
                        Cloud.thumbUrl(server, lib, path, e.modifiedAt),
                        e.name,
                        isCurrent = pager.currentPage == i,
                        onTap = { bars = !bars },
                        onZoomed = { zoomed = it },
                    )
                }
            }
        }
        val cur = files.getOrNull(pager.currentPage)?.first
        AnimatedVisibility(bars, enter = barEnter(top = true), exit = barExit(top = true)) {
            ViewerHeader(cur?.name.orEmpty(), "${pager.currentPage + 1} of ${files.size}", onClose) {
                CastButton()
                RotateButton()
                files.getOrNull(pager.currentPage)?.let { (e, path) ->
                    ViewerMenu(menu, { menu = it }) {
                        SaveItems(PcFile(Cloud.fileUrl(server, lib, path), e.name, mimeOf(e.name)), save) { menu = false }
                    }
                }
            }
        }
        if (cur != null) {
            AnimatedVisibility(bars, Modifier.align(Alignment.BottomCenter), enter = barEnter(top = false), exit = barExit(top = false)) {
                ViewerActions(if (isVideo(cur.name)) VideoBarColor else Color.Black.copy(alpha = 0.45f), onHeight = { row = it }) {
                    ChromeAction(Icons.Outlined.Share, "Share") { onShare(cur) }
                    ChromeAction(Icons.Outlined.Download, "Save") { onSave(cur) }
                }
            }
        }
    }
}

/** A picked document's name and size. */
internal fun describe(ctx: Context, u: Uri): Pair<String, Long>? = runCatching {
    ctx.contentResolver.query(u, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
        if (!c.moveToFirst()) return@use null
        val name = c.getString(0) ?: u.lastPathSegment ?: "file"
        val size = if (c.isNull(1)) -1L else c.getLong(1)
        if (size < 0) null else name to size
    }
}.getOrNull()

private fun mimeOf(f: File): String = mimeOf(f.name)

private fun mimeOf(name: String): String =
    MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "application/octet-stream"

/** Opens a downloaded file in whatever app on the phone handles it ([say] tells when none does). */
internal fun openOnPhone(ctx: Context, f: File, say: (String) -> Unit) {
    val uri = FileProvider.getUriForFile(ctx, "${ctx.packageName}.files", f)
    val intent = Intent(Intent.ACTION_VIEW).setDataAndType(uri, mimeOf(f)).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    try {
        ctx.startActivity(Intent.createChooser(intent, "Open “${f.name}” with").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    } catch (_: ActivityNotFoundException) {
        say("No app on this phone opens .${f.extension} files. Save it, or open it in the web app on a computer.")
    }
}

/** Copies a downloaded file into Downloads/Cloudform. */
private fun shareFiles(ctx: Context, files: List<File>) {
    val uris = ArrayList(files.map { FileProvider.getUriForFile(ctx, "${ctx.packageName}.files", it) })
    val send = if (uris.size == 1) {
        Intent(Intent.ACTION_SEND).setType(mimeOf(files[0])).putExtra(Intent.EXTRA_STREAM, uris[0])
    } else {
        Intent(Intent.ACTION_SEND_MULTIPLE).setType("*/*").putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
    }
    send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    send.clipData = ClipData.newRawUri(null, uris[0]).apply { uris.drop(1).forEach { addItem(ClipData.Item(it)) } }
    ctx.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}

/** Copies a link and offers the phone's share sheet for it. */
private fun shareLink(ctx: Context, title: String, url: String) {
    ctx.getSystemService(ClipboardManager::class.java)?.setPrimaryClip(ClipData.newPlainText("Link", url))
    ctx.startActivity(
        Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, url).putExtra(Intent.EXTRA_SUBJECT, title), "Link copied. Send it with")
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
    )
}

