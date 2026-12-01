package io.github.rockenrooster.cloudform.ui.albums

import android.net.Uri
import android.widget.Toast
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.PhotoAlbum
import androidx.compose.material.icons.outlined.RemoveCircleOutline
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import io.github.rockenrooster.cloudform.core.Album
import io.github.rockenrooster.cloudform.core.AlbumPage
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.MediaItem
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.DangerConfirm
import io.github.rockenrooster.cloudform.ui.Loading
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.PhotoPress
import io.github.rockenrooster.cloudform.ui.StateMessage
import io.github.rockenrooster.cloudform.ui.plural
import io.github.rockenrooster.cloudform.ui.gallery.PhotoGrid
import io.github.rockenrooster.cloudform.ui.gallery.SelectionBar
import io.github.rockenrooster.cloudform.ui.gallery.SectionHeader
import io.github.rockenrooster.cloudform.ui.gallery.TimelineGrid
import io.github.rockenrooster.cloudform.ui.gallery.TimelineViewModel
import io.github.rockenrooster.cloudform.ui.gallery.fullWidth
import io.github.rockenrooster.cloudform.ui.share.ShareSheet
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import kotlinx.coroutines.launch

/** Load state for screens that need the server. */
sealed interface Load<out T> {
    data object Loading : Load<Nothing>
    data class Ready<T>(val value: T) : Load<T>
    data class Failed(val message: String) : Load<Nothing>
}

private fun coverUrl(server: String, a: Album) = a.cover?.let { "$server/api/v1/media/$it/thumb?v=${a.coverThumbV ?: 0u}" }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AlbumsScreen(padding: PaddingValues) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val server = g.session.serverUrl ?: return
    var state by remember { mutableStateOf<Load<List<Album>>>(Load.Loading) }
    var reload by remember { mutableIntStateOf(0) }
    var refreshing by remember { mutableStateOf(false) }
    LaunchedEffect(reload) {
        state = try {
            Load.Ready(g.core.albums())
        } catch (e: FfiException) {
            g.session.check(e)
            // A pull that fails keeps the albums already shown; the first load shows the error.
            (state as? Load.Ready)?.also { Toast.makeText(ctx, e.plain(), Toast.LENGTH_LONG).show() } ?: Load.Failed(e.plain())
        }
        refreshing = false
    }
    Scaffold(
        modifier = Modifier.padding(bottom = padding.calculateBottomPadding()),
        topBar = {
            TopAppBar(
                title = { Text("Albums") },
                actions = {
                    TextButton(onClick = { nav.navigate("albums/new") }) {
                        Icon(Icons.Outlined.Add, null)
                        Text(" New album")
                    }
                },
            )
        },
    ) { pad ->
        when (val s = state) {
            Load.Loading -> Loading(Modifier.padding(pad))
            is Load.Failed -> StateMessage(Icons.Outlined.CloudOff, "Can't load albums", s.message, Modifier.padding(pad), "Try again") { reload++ }
            is Load.Ready -> if (s.value.isEmpty()) {
                StateMessage(
                    Icons.Outlined.PhotoAlbum, "No albums yet",
                    "Make one with New album above, in the web app, or by creating a subfolder in a year folder on your PC.",
                    Modifier.padding(pad),
                )
            } else {
                PullToRefreshBox(isRefreshing = refreshing, onRefresh = { refreshing = true; reload++ }, modifier = Modifier.padding(top = pad.calculateTopPadding())) {
                    LazyVerticalGrid(
                        columns = GridCells.Adaptive(160.dp),
                        contentPadding = PaddingValues(Tokens.Space.md, Tokens.Space.sm, Tokens.Space.md, Tokens.Space.xl),
                        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.md),
                        verticalArrangement = Arrangement.spacedBy(Tokens.Space.lg),
                        modifier = Modifier.fillMaxSize(),
                    ) {
                        items(s.value, key = { it.id }) { a -> AlbumCard(a, server) { nav.navigate(albumRoute(a.id)) } }
                    }
                }
            }
        }
    }
}

@Composable
private fun AlbumCard(a: Album, server: String, onClick: () -> Unit) {
    val ctx = LocalContext.current
    Column(Modifier.clickable(role = Role.Button, onClick = onClick), verticalArrangement = Arrangement.spacedBy(Tokens.Space.xs)) {
        Surface(shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainer, modifier = Modifier.fillMaxWidth().aspectRatio(1f)) {
            val url = coverUrl(server, a)
            if (url != null) {
                AsyncImage(ImageRequest.Builder(ctx).data(url).size(512).build(), null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
            } else {
                Box(contentAlignment = Alignment.Center) { Icon(Icons.Outlined.PhotoAlbum, null, Modifier.size(40.dp)) }
            }
        }
        Text(a.name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (a.kind == "folder") Icon(Icons.Outlined.Folder, "Folder album", Modifier.size(16.dp).padding(end = Tokens.Space.xxs), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(
                (if (a.kind == "folder") "Folder · " else "") + plural(a.count, "item"),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/** An album's route: its id holds ':' and '/', so it's encoded (Navigation decodes it). */
fun albumRoute(id: String) = "album/${Uri.encode(id)}"

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AlbumScreen(id: String) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    val server = g.session.serverUrl ?: return
    var state by remember { mutableStateOf<Load<AlbumPage>>(Load.Loading) }
    var reload by remember { mutableIntStateOf(0) }
    var share by remember { mutableStateOf(false) }
    var unlinking by remember { mutableStateOf(false) }
    val selection = remember { mutableStateMapOf<String, Boolean>() }
    LaunchedEffect(reload) {
        state = try {
            Load.Ready(g.core.albumPage(id))
        } catch (e: FfiException) {
            g.session.check(e)
            Load.Failed(e.plain())
        }
    }
    val page = (state as? Load.Ready)?.value
    Scaffold(
        topBar = {
            if (selection.isNotEmpty()) SelectionBar(selection) { reload++ } else TopAppBar(
                title = { Text(page?.album?.name ?: "Album", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
                actions = {
                    IconButton(onClick = { share = true }) { Icon(Icons.Outlined.Share, "Share album") }
                    if (page?.album?.linked == true) {
                        IconButton(onClick = { unlinking = true }) { Icon(Icons.Outlined.RemoveCircleOutline, "Remove from Albums") }
                    }
                },
            )
        },
    ) { pad ->
        when (val s = state) {
            Load.Loading -> Loading(Modifier.padding(pad))
            is Load.Failed -> StateMessage(Icons.Outlined.CloudOff, "Can't open this album", s.message, Modifier.padding(pad), "Try again") { reload++ }
            is Load.Ready -> if (s.value.items.isEmpty() && s.value.subalbums.isEmpty()) {
                StateMessage(Icons.Outlined.PhotoAlbum, "This album is empty", "Add photos from the timeline: long-press to select, then Add to album.", Modifier.padding(pad))
            } else {
                PhotoGrid(s.value.items, server, selection = selection, contentPadding = pad) {
                    // Sub-albums: the album's subfolders, each opening as an album of its own.
                    if (s.value.subalbums.isNotEmpty()) {
                        fullWidth("subs-h") { SectionHeader("Albums inside") }
                        s.value.subalbums.forEach { a ->
                            fullWidth("sub:${a.id}") {
                                ListItem(
                                    leadingContent = {
                                        Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainer, modifier = Modifier.size(56.dp)) {
                                            val url = coverUrl(server, a)
                                            if (url != null) {
                                                AsyncImage(ImageRequest.Builder(ctx).data(url).size(192).build(), null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
                                            } else {
                                                Box(contentAlignment = Alignment.Center) { Icon(Icons.Outlined.Folder, null) }
                                            }
                                        }
                                    },
                                    headlineContent = { Text(a.name) },
                                    supportingContent = { Text(plural(a.count, "item")) },
                                    modifier = Modifier.clickable { nav.navigate(albumRoute(a.id)) },
                                )
                            }
                        }
                        if (s.value.items.isNotEmpty()) fullWidth("items-h") { SectionHeader("Photos and videos here") }
                    }
                }
            }
        }
    }
    if (share) ShareSheet(uids = emptyList(), albumId = id, single = null, onDismiss = { share = false })
    if (unlinking) {
        DangerConfirm(
            title = "Remove “${page?.album?.name ?: "this album"}” from Albums?",
            text = "Only the album goes. The folder and its photos stay exactly as they are, in Folders.",
            confirm = "Remove",
            onConfirm = {
                unlinking = false
                scope.launch {
                    try {
                        g.core.removeAlbum(id)
                        nav.popBackStack()
                    } catch (e: FfiException) {
                        g.session.check(e)
                        Toast.makeText(ctx, e.plain(), Toast.LENGTH_LONG).show()
                    }
                }
            },
            onDismiss = { unlinking = false },
        )
    }
}

/** Create album: name it, pick photos, one "Move into a folder" switch. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CreateAlbumScreen() {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val server = g.session.serverUrl ?: return
    val picker: TimelineViewModel = viewModel(key = "album-picker")
    var name by rememberSaveable { mutableStateOf("") }
    var move by rememberSaveable { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val count = picker.selection.size
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("New album") },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
            )
        },
        bottomBar = {
            Surface(tonalElevation = 3.dp) {
                Column(Modifier.fillMaxWidth().navigationBarsPadding().padding(Tokens.Space.md)) {
                    error?.let { Text(it, color = LocalExtraColors.current.danger, modifier = Modifier.padding(bottom = Tokens.Space.sm)) }
                    Button(
                        enabled = name.isNotBlank() && !busy,
                        modifier = Modifier.fillMaxWidth(),
                        onClick = {
                            busy = true
                            scope.launch {
                                try {
                                    val a = g.core.createAlbum(name.trim(), picker.selection.keys.toList(), move)
                                    picker.selection.clear()
                                    nav.popBackStack()
                                    nav.navigate(albumRoute(a.id))
                                } catch (e: FfiException) {
                                    g.session.check(e)
                                    error = e.plain()
                                } finally {
                                    busy = false
                                }
                            }
                        },
                    ) { Text(if (count == 0) "Create empty album" else "Create album with $count") }
                }
            }
        },
    ) { pad ->
        Column(Modifier.padding(pad)) {
            OutlinedTextField(
                value = name, onValueChange = { name = it }, label = { Text("Album name") }, singleLine = true,
                modifier = Modifier.fillMaxWidth().padding(horizontal = Tokens.Space.md),
            )
            ListItem(
                headlineContent = { Text("Move into a folder") },
                supportingContent = {
                    Text(
                        if (move) "Photos move into a subfolder of their year folder on your PC, named after the album."
                        else "Photos stay where they are on your PC. No copies are made.",
                    )
                },
                trailingContent = { Switch(checked = move, onCheckedChange = { move = it }) },
                modifier = Modifier.clickable(role = Role.Switch) { move = !move },
            )
            Text(
                if (count == 0) "Tap photos to add them" else "$count selected",
                style = MaterialTheme.typography.labelLarge,
                modifier = Modifier.padding(horizontal = Tokens.Space.md, vertical = Tokens.Space.sm),
            )
            when {
                !picker.source.loaded || (picker.source.layout.totalItems == 0 && picker.syncing) -> Loading(label = "Loading your photos…")
                picker.source.layout.totalItems == 0 -> StateMessage(
                    Icons.Outlined.PhotoAlbum, "No photos to pick yet",
                    "You can still make an empty album and add photos later.",
                )
                else -> TimelineGrid(picker.source, picker.selection, server, pickMode = true)
            }
        }
    }
}

/** Add to an existing album, or make a new one with these items. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AddToAlbumSheet(uids: List<String>, onDismiss: () -> Unit, onDone: (String) -> Unit) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val scope = rememberCoroutineScope()
    var state by remember { mutableStateOf<Load<List<Album>>>(Load.Loading) }
    var creating by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) } // adding: one tap, one add
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) {
        state = try {
            Load.Ready(g.core.albums().filter { it.editable })
        } catch (e: FfiException) {
            g.session.check(e)
            Load.Failed(e.plain())
        }
    }
    fun add(albumId: String, albumName: String) {
        busy = true
        error = null
        scope.launch {
            try {
                g.core.addToAlbum(albumId, uids)
                onDone("Added to $albumName")
            } catch (e: FfiException) {
                g.session.check(e)
                error = e.plain()
            } finally {
                busy = false
            }
        }
    }
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Text("Add to album", style = MaterialTheme.typography.titleLarge, modifier = Modifier.padding(horizontal = Tokens.Space.lg))
        if (busy) LinearProgressIndicator(Modifier.fillMaxWidth().padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.sm))
        error?.let { Text(it, color = LocalExtraColors.current.danger, modifier = Modifier.padding(Tokens.Space.lg)) }
        when (val s = state) {
            Load.Loading -> Box(Modifier.fillMaxWidth().padding(Tokens.Space.xl), Alignment.Center) { androidx.compose.material3.CircularProgressIndicator() }
            is Load.Failed -> Text(s.message, Modifier.padding(Tokens.Space.lg))
            is Load.Ready -> LazyColumn(Modifier.padding(bottom = Tokens.Space.xl)) {
                item {
                    ListItem(
                        leadingContent = { Icon(Icons.Outlined.Add, null) },
                        headlineContent = { Text("New album…") },
                        modifier = Modifier.clickable(enabled = !busy, interactionSource = null, indication = PhotoPress) { creating = true },
                    )
                }
                items(s.value, key = { it.id }) { a ->
                    ListItem(
                        leadingContent = { Icon(if (a.kind == "folder") Icons.Outlined.Folder else Icons.Outlined.PhotoAlbum, null) },
                        headlineContent = { Text(a.name) },
                        supportingContent = { Text(plural(a.count, "item")) },
                        modifier = Modifier.clickable(enabled = !busy) { add(a.id, a.name) },
                    )
                }
            }
        }
    }
    if (creating) NewAlbumDialog(onDismiss = { creating = false }) { name, move ->
        creating = false
        busy = true
        error = null
        scope.launch {
            try {
                val a = g.core.createAlbum(name, uids, move)
                onDone("Added to ${a.name}")
            } catch (e: FfiException) {
                g.session.check(e)
                error = e.plain()
            } finally {
                busy = false
            }
        }
    }
}

@Composable
private fun NewAlbumDialog(onDismiss: () -> Unit, onCreate: (String, Boolean) -> Unit) {
    var name by remember { mutableStateOf("") }
    var move by remember { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("New album") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                OutlinedTextField(name, { name = it }, label = { Text("Album name") }, singleLine = true)
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("Move into a folder")
                        Text("Off: photos stay where they are.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Switch(move, { move = it })
                }
            }
        },
        confirmButton = { TextButton(enabled = name.isNotBlank(), onClick = { onCreate(name.trim(), move) }) { Text("Create") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}
