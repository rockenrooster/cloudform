package io.github.rockenrooster.cloudform.ui.folders

import android.widget.Toast
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.FolderOff
import androidx.compose.material.icons.outlined.PhotoAlbum
import androidx.compose.material.icons.outlined.Storage
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.setValue
import io.github.rockenrooster.cloudform.core.FfiException
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import io.github.rockenrooster.cloudform.core.Folder
import io.github.rockenrooster.cloudform.core.MediaLibrary
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.Loading
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.StateMessage
import io.github.rockenrooster.cloudform.ui.albums.Load
import io.github.rockenrooster.cloudform.ui.plural
import io.github.rockenrooster.cloudform.ui.gallery.PhotoGrid
import io.github.rockenrooster.cloudform.ui.gallery.SelectionBar
import androidx.compose.runtime.mutableStateMapOf
import io.github.rockenrooster.cloudform.ui.gallery.Placeholders
import io.github.rockenrooster.cloudform.ui.gallery.SectionHeader
import io.github.rockenrooster.cloudform.ui.gallery.fullWidth
import io.github.rockenrooster.cloudform.ui.thumbRequest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import android.net.Uri
import androidx.compose.runtime.mutableIntStateOf

fun folderRoute(libraryId: Long, dir: String) = "folder/$libraryId?dir=${Uri.encode(dir)}"

/** Libraries → folders, from the local listing copy, so it works offline. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FoldersScreen(padding: PaddingValues) {
    val g = LocalContext.current.graph
    val nav = LocalNav.current
    val ctx = LocalContext.current
    var reload by remember { mutableIntStateOf(0) }
    var refreshing by remember { mutableStateOf(false) }
    // From the listing copy on the phone (works offline); a pull asks the PC first.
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
    Scaffold(modifier = Modifier.padding(bottom = padding.calculateBottomPadding()), topBar = { TopAppBar(title = { Text("Folders") }) }) { pad ->
        val libs = libraries
        PullToRefreshBox(isRefreshing = refreshing, onRefresh = { refreshing = true; reload++ }, modifier = Modifier.padding(top = pad.calculateTopPadding())) {
        when {
            libs == null -> Loading()
            libs.isEmpty() -> Box(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                StateMessage(
                    Icons.Outlined.FolderOff, "No folders yet",
                    "Your PC's library folders show up here after the first sync. Pull down to check again.",
                )
            }
            else -> LazyColumn(Modifier.fillMaxSize()) {
                items(libs, key = { it.id }) { lib ->
                    ListItem(
                        leadingContent = { Icon(Icons.Outlined.Storage, null) },
                        headlineContent = { Text(lib.name) },
                        supportingContent = {
                            Text(plural(lib.itemCount, "item") + (if (!lib.online) " · drive not connected on the PC" else "") + (if (!lib.writable) " · read-only" else ""))
                        },
                        modifier = Modifier.clickable { nav.navigate(folderRoute(lib.id, "")) },
                    )
                }
            }
        }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FolderScreen(libraryId: Long, dir: String) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val server = g.session.serverUrl ?: return
    var reload by remember { mutableIntStateOf(0) }
    val folder by produceState<Load<Folder>>(Load.Loading, libraryId, dir, reload) {
        value = withContext(Dispatchers.IO) {
            runCatching { g.core.folder(libraryId, dir) }
                .fold({ Load.Ready(it.also { f -> Placeholders.warm(f.items) }) }, { Load.Failed(it.plain()) })
        }
    }
    val libraryName by produceState("Folder", libraryId) {
        value = withContext(Dispatchers.IO) { runCatching { g.core.libraries() }.getOrNull()?.firstOrNull { it.id == libraryId }?.name } ?: "Folder"
    }
    val title = dir.substringAfterLast('/').ifEmpty { libraryName }
    val scope = rememberCoroutineScope()
    var menuFor by remember { mutableStateOf<String?>(null) }
    val selection = remember { mutableStateMapOf<String, Boolean>() }
    Scaffold(
        topBar = {
            if (selection.isNotEmpty()) SelectionBar(selection) { reload++ } else TopAppBar(
                title = { Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
            )
        },
    ) { pad ->
        val f = (folder as? Load.Ready)?.value
        when {
            folder is Load.Failed -> StateMessage(Icons.Outlined.FolderOff, "Can't open this folder", (folder as Load.Failed).message, Modifier.padding(pad), "Try again") { reload++ }
            f == null -> Loading(Modifier.padding(pad))
            f.dirs.isEmpty() && f.items.isEmpty() -> StateMessage(Icons.Outlined.Folder, "This folder is empty", null, Modifier.padding(pad))
            else -> PhotoGrid(f.items, server, selection = selection, contentPadding = pad) {
                if (f.dirs.isNotEmpty()) {
                    fullWidth("dirs-h") { SectionHeader("Folders") }
                    f.dirs.forEach { d ->
                        fullWidth("dir:${d.dir}") {
                            ListItem(
                                leadingContent = {
                                    Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainer, modifier = Modifier.size(56.dp)) {
                                        val cover = d.cover
                                        if (cover != null) {
                                            AsyncImage(thumbRequest(ctx, server, cover, 192), null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
                                        } else {
                                            Box(contentAlignment = Alignment.Center) { Icon(Icons.Outlined.Folder, null) }
                                        }
                                    }
                                },
                                headlineContent = { Text(d.name) },
                                supportingContent = { Text(plural(d.count, "item")) },
                                trailingContent = {
                                    // Long-press: show this folder in Albums, as it is (its subfolders become sub-albums).
                                    DropdownMenu(expanded = menuFor == d.dir, onDismissRequest = { menuFor = null }) {
                                        DropdownMenuItem(
                                            text = { Text("Show in Albums") },
                                            leadingIcon = { Icon(Icons.Outlined.PhotoAlbum, null) },
                                            onClick = {
                                                menuFor = null
                                                scope.launch {
                                                    val text = try {
                                                        g.core.linkFolder(libraryId, d.dir)
                                                        "“${d.name}” is in Albums now"
                                                    } catch (e: FfiException) {
                                                        g.session.check(e)
                                                        e.plain()
                                                    }
                                                    Toast.makeText(ctx, text, Toast.LENGTH_LONG).show()
                                                }
                                            },
                                        )
                                    }
                                },
                                modifier = Modifier.combinedClickable(
                                    onClick = { nav.navigate(folderRoute(libraryId, d.dir)) },
                                    onLongClick = { menuFor = d.dir },
                                    onLongClickLabel = "Show in Albums",
                                ),
                            )
                        }
                    }
                    if (f.items.isNotEmpty()) fullWidth("items-h") { SectionHeader("Photos and videos here") }
                }
            }
        }
    }
}
