package io.github.rockenrooster.cloudform.ui.albums

import android.app.Application
import android.net.Uri
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.outlined.Sort
import androidx.activity.compose.BackHandler
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.Wallpaper
import androidx.compose.material.icons.filled.Favorite
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.FavoriteBorder
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.NewReleases
import androidx.compose.material.icons.outlined.PhoneAndroid
import androidx.compose.material.icons.outlined.PhotoAlbum
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.RemoveCircleOutline
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.SmartDisplay
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.foundation.selection.toggleable
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import io.github.rockenrooster.cloudform.core.Album
import io.github.rockenrooster.cloudform.core.AlbumPage
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.ListFilter
import io.github.rockenrooster.cloudform.core.MediaItem
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.ui.DangerConfirm
import io.github.rockenrooster.cloudform.ui.GroupHeader
import io.github.rockenrooster.cloudform.ui.ListItem
import io.github.rockenrooster.cloudform.ui.Loading
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.LocalSnack
import io.github.rockenrooster.cloudform.ui.RefreshBox
import io.github.rockenrooster.cloudform.ui.StateMessage
import io.github.rockenrooster.cloudform.ui.Toggle
import io.github.rockenrooster.cloudform.ui.gallery.ListSource
import io.github.rockenrooster.cloudform.ui.gallery.SelectionActions
import io.github.rockenrooster.cloudform.ui.gallery.SelectionBar
import io.github.rockenrooster.cloudform.ui.gallery.TimelineGrid
import io.github.rockenrooster.cloudform.ui.gallery.TimelineViewModel
import io.github.rockenrooster.cloudform.ui.gallery.fullWidth
import io.github.rockenrooster.cloudform.ui.gallery.rememberPhotoGridState
import io.github.rockenrooster.cloudform.text.grouped
import io.github.rockenrooster.cloudform.text.plural
import io.github.rockenrooster.cloudform.ui.previewUrl
import io.github.rockenrooster.cloudform.ui.share.ShareSheet
import io.github.rockenrooster.cloudform.ui.sharedPicture
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import io.github.rockenrooster.cloudform.ui.IconLabel
import io.github.rockenrooster.cloudform.ui.theme.LocalKindColors
import io.github.rockenrooster.cloudform.ui.settings.AccountButton
import io.github.rockenrooster.cloudform.ui.Routes

/** Load state for screens that need the server. */
sealed interface Load<out T> {
    data object Loading : Load<Nothing>
    data class Ready<T>(val value: T) : Load<T>
    data class Failed(val message: String) : Load<Nothing>
}

private fun coverUrl(server: String, a: Album) = a.cover?.let { "$server/api/v1/media/$it/thumb?v=${a.coverThumbV ?: 0u}" }

/** The cover as the album grid shows it; the album's own header starts from this one (it's in memory). */
private fun coverKey(a: Album) = "cover:${a.id}:${a.cover}:${a.coverThumbV}"

private fun coverShared(a: Album) = "album-cover:${a.id}"

private val dayMonth = DateTimeFormatter.ofPattern("MMM d")
private val dayMonthYear = DateTimeFormatter.ofPattern("MMM d, yyyy")
private val monthYear = DateTimeFormatter.ofPattern("MMM yyyy")

/** "Nov 28, 2026", "Nov 3 – 28, 2026", "Mar 3 – Nov 28, 2026" or "Mar 2024 – Nov 2026". */
internal fun dateRange(start: Long?, end: Long?): String? {
    if (start == null || end == null) return null
    val zone = ZoneId.systemDefault()
    val a = Instant.ofEpochMilli(minOf(start, end)).atZone(zone).toLocalDate()
    val b = Instant.ofEpochMilli(maxOf(start, end)).atZone(zone).toLocalDate()
    return when {
        a == b -> dayMonthYear.format(a)
        a.year == b.year && a.month == b.month -> "${dayMonth.format(a)} – ${b.dayOfMonth}, ${b.year}"
        a.year == b.year -> "${dayMonth.format(a)} – ${dayMonthYear.format(b)}"
        else -> "${monthYear.format(a)} – ${monthYear.format(b)}"
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AlbumsScreen(padding: PaddingValues) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val snack = LocalSnack.current
    val server = g.session.serverUrl ?: return
    var state by remember { mutableStateOf<Load<List<Album>>>(Load.Loading) }
    var reload by remember { mutableIntStateOf(0) }
    var refreshing by remember { mutableStateOf(false) }
    val albumsChanged by g.albumsChanged.collectAsStateWithLifecycle()
    LaunchedEffect(reload, albumsChanged) {
        state = try {
            Load.Ready(g.core.albums())
        } catch (e: FfiException) {
            g.session.check(e)
            // A pull that fails keeps the albums already shown; the first load shows the error.
            (state as? Load.Ready)?.also { snack.show(e.plain()) } ?: Load.Failed(e.plain())
        }
        refreshing = false
    }
    val bar = TopAppBarDefaults.pinnedScrollBehavior()
    val bottom = padding.calculateBottomPadding()
    Scaffold(
        modifier = Modifier.padding(bottom = bottom).consumeWindowInsets(PaddingValues(bottom = bottom)).nestedScroll(bar.nestedScrollConnection),
        topBar = {
            TopAppBar(
                title = { Text("Albums") },
                actions = {
                    TextButton(onClick = { nav.navigate(Routes.NEW_ALBUM) }) {
                        IconLabel(Icons.Outlined.Add, "New album")
                    }
                    AccountButton()
                },
                scrollBehavior = bar,
            )
        },
    ) { pad ->
        RefreshBox(refreshing = refreshing, onRefresh = { refreshing = true; reload++ }, modifier = Modifier.padding(top = pad.calculateTopPadding())) {
            LazyVerticalGrid(
                columns = GridCells.Adaptive(160.dp),
                contentPadding = PaddingValues(Tokens.Space.md, Tokens.Space.sm, Tokens.Space.md, Tokens.Space.xl),
                horizontalArrangement = Arrangement.spacedBy(Tokens.Space.md),
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.lg),
                modifier = Modifier.fillMaxSize(),
            ) {
                item(key = "collections", span = { GridItemSpan(maxLineSpan) }) { Collections() }
                item(key = "albums-h", span = { GridItemSpan(maxLineSpan) }) {
                    Text(
                        "Albums", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary,
                        modifier = Modifier.padding(top = Tokens.Space.sm),
                    )
                }
                when (val s = state) {
                    Load.Loading -> item(key = "loading", span = { GridItemSpan(maxLineSpan) }) { Box(Modifier.height(200.dp)) { Loading() } }
                    is Load.Failed -> item(key = "failed", span = { GridItemSpan(maxLineSpan) }) {
                        Box(Modifier.height(320.dp)) { StateMessage(Icons.Outlined.CloudOff, "Can't load albums", s.message, action = "Try again") { reload++ } }
                    }
                    is Load.Ready -> if (s.value.isEmpty()) {
                        item(key = "empty", span = { GridItemSpan(maxLineSpan) }) {
                            Box(Modifier.height(320.dp)) {
                                StateMessage(
                                    Icons.Outlined.PhotoAlbum, "No albums yet",
                                    if (Words.current.admin) "Make one with New album above, in the web app, or by creating a subfolder in a year folder on your PC."
                                    else "Make one with New album above, or in the web app.",
                                )
                            }
                        }
                    } else {
                        items(s.value, key = { it.id }) { a -> AlbumCard(a, server) { nav.navigate(Routes.album(a.id)) } }
                    }
                }
            }
        }
    }
}

/** The row over the albums: the collections every library has (favorites, videos, ...) one tap away. */
@Composable
private fun Collections() {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val changed by g.listingChanged.collectAsStateWithLifecycle()
    val counts by produceState<Pair<ULong, ULong>?>(null, changed) {
        value = withContext(Dispatchers.IO) {
            runCatching { g.core.itemCount(ListFilter(favoritesOnly = true)) to g.core.itemCount(ListFilter(kind = "video")) }.getOrNull()
        }
    }
    val accent = MaterialTheme.colorScheme.tertiary
    // Three that share the width: nothing hides off the edge. (On this phone and Trash are on Account.)
    Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
        CollectionTile(Icons.Filled.Favorite, accent, "Favorites", counts?.first?.let { plural(it, "item") }, Modifier.weight(1f)) { nav.navigate(Routes.collection(Collection.Favorites)) }
        CollectionTile(Icons.Outlined.SmartDisplay, LocalKindColors.current.movie, "Videos", counts?.second?.let { plural(it, "video") }, Modifier.weight(1f)) { nav.navigate(Routes.collection(Collection.Videos)) }
        CollectionTile(Icons.Outlined.NewReleases, LocalKindColors.current.picture, "Recent", "Newest first", Modifier.weight(1f)) { nav.navigate(Routes.collection(Collection.Recent)) }
    }
}

@Composable
private fun CollectionTile(icon: ImageVector, tint: Color, label: String, detail: String?, modifier: Modifier, onClick: () -> Unit) {
    Surface(onClick = onClick, shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainerLow, modifier = modifier) {
        Column(Modifier.padding(Tokens.Space.md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.xs)) {
            Box(Modifier.size(40.dp).background(tint.copy(alpha = 0.16f), CircleShape), contentAlignment = Alignment.Center) {
                Icon(icon, null, tint = tint)
            }
            Spacer(Modifier.height(Tokens.Space.xs))
            Text(label, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(detail ?: " ", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
        }
    }
}

@Composable
private fun AlbumCard(a: Album, server: String, onClick: () -> Unit) {
    val ctx = LocalContext.current
    Column(Modifier.clickable(role = Role.Button, onClick = onClick), verticalArrangement = Arrangement.spacedBy(Tokens.Space.xs)) {
        Surface(
            shape = MaterialTheme.shapes.large,
            color = MaterialTheme.colorScheme.surfaceContainer,
            modifier = Modifier.fillMaxWidth().aspectRatio(1f).sharedPicture(coverShared(a), MaterialTheme.shapes.large),
        ) {
            val url = coverUrl(server, a)
            if (url != null) {
                AsyncImage(ImageRequest.Builder(ctx).data(url).size(512).memoryCacheKey(coverKey(a)).build(), null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
            } else {
                Box(contentAlignment = Alignment.Center) { Icon(Icons.Outlined.PhotoAlbum, null, Modifier.size(40.dp)) }
            }
        }
        Text(a.name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (a.kind == "folder") Icon(Icons.Outlined.Folder, "Folder album", Modifier.size(16.dp).padding(end = Tokens.Space.xxs), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(
                plural(a.count, "item") + (yearSpan(a)?.let { " · $it" } ?: ""),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1,
            )
        }
    }
}

/** "2026" or "2024–2026": the years an album's photos span. */
private fun yearSpan(a: Album): String? {
    val zone = ZoneId.systemDefault()
    val from = a.start?.let { Instant.ofEpochMilli(it).atZone(zone).year } ?: return null
    val to = a.end?.let { Instant.ofEpochMilli(it).atZone(zone).year } ?: from
    return if (from == to) "$from" else "${minOf(from, to)}–${maxOf(from, to)}"
}

/** What is open over an album, one at a time: its menu, a dialog, or picking the cover. */
private enum class AlbumOver { Menu, Share, Rename, Delete, Unlink, PickCover }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AlbumScreen(id: String) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val snack = LocalSnack.current
    val scope = rememberCoroutineScope()
    val server = g.session.serverUrl ?: return
    var state by remember { mutableStateOf<Load<AlbumPage>>(Load.Loading) }
    var reload by remember { mutableIntStateOf(0) }
    var over by rememberSaveable { mutableStateOf<AlbumOver?>(null) } // the menu, a dialog, or picking the cover
    val pickingCover = over == AlbumOver.PickCover
    var oldestFirst by rememberSaveable { mutableStateOf(false) }
    val selection = remember { mutableStateMapOf<String, Boolean>() }
    val coverPick = remember { mutableStateMapOf<String, Boolean>() }
    LaunchedEffect(reload) {
        state = try {
            Load.Ready(g.core.albumPage(id))
        } catch (e: FfiException) {
            g.session.check(e)
            (state as? Load.Ready)?.also { snack.show(e.plain()) } ?: Load.Failed(e.plain())
        }
    }
    // Back from adding photos (or from another app): show what's in it now. Not on its first showing.
    var shown by remember { mutableStateOf(false) }
    LifecycleResumeEffect(Unit) {
        if (shown) reload++
        shown = true
        onPauseOrDispose { }
    }
    val page = (state as? Load.Ready)?.value
    val album = page?.album
    // Photos can go in unless it's a folder shown as it is (the PC refuses those) or not this account's.
    val canAdd = album != null && album.editable && !album.linked
    // A phone renames and re-covers curated albums this account made, or ones whose owner lets others
    // change their albums; it deletes only its own (the PC checks too). Folder albums are folders on
    // disk, so those wait for a browser.
    val mine = album != null && album.kind == "curated" && album.owner == g.settings.userName
    val canChange = mine || (album != null && album.kind == "curated" && album.editable && !album.removable)
    fun changed(text: String) {
        g.albumsChanged.value++
        reload++
        snack.show(text)
    }
    // Change cover: the next photo tapped becomes the cover.
    LaunchedEffect(coverPick.size) {
        val uid = coverPick.keys.firstOrNull() ?: return@LaunchedEffect
        coverPick.clear()
        over = null
        try {
            g.core.setAlbumCover(id, uid)
            changed("Cover changed")
        } catch (e: FfiException) {
            g.session.check(e)
            snack.show(e.plain())
        }
    }
    BackHandler(pickingCover) { over = null }
    val gridState = rememberPhotoGridState()
    // The name moves up into the bar once the header has scrolled away.
    val scrolledPast by remember { derivedStateOf { gridState.firstVisibleItemIndex > 0 } }
    val titleAlpha by animateFloatAsState(if (scrolledPast) 1f else 0f, label = "title")
    val bar = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(bar.nestedScrollConnection),
        topBar = {
            if (pickingCover) TopAppBar(
                title = { Text("Tap a photo for the cover") },
                navigationIcon = { IconButton(onClick = { over = null }) { Icon(Icons.Filled.Close, "Cancel") } },
                colors = TopAppBarDefaults.topAppBarColors(
                    containerColor = MaterialTheme.colorScheme.secondaryContainer,
                    titleContentColor = MaterialTheme.colorScheme.onSecondaryContainer,
                    navigationIconContentColor = MaterialTheme.colorScheme.onSecondaryContainer,
                ),
            ) else if (selection.isNotEmpty()) SelectionBar(selection) else TopAppBar(
                title = { Text(album?.name ?: "", maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.alpha(titleAlpha)) },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
                actions = {
                    IconButton(onClick = { over = AlbumOver.Share }) { Icon(Icons.Outlined.Share, "Share album") }
                    IconButton(onClick = { over = AlbumOver.Menu }) { Icon(Icons.Outlined.MoreVert, "More for this album") }
                    DropdownMenu(expanded = over == AlbumOver.Menu, onDismissRequest = { over = null }) {
                        listOf(false to "Newest first", true to "Oldest first").forEach { (oldest, label) ->
                            DropdownMenuItem(
                                text = { Text(label) },
                                leadingIcon = { Icon(Icons.AutoMirrored.Outlined.Sort, null) },
                                trailingIcon = { if (oldestFirst == oldest) Icon(Icons.Filled.Check, "In use") },
                                onClick = { over = null; oldestFirst = oldest },
                            )
                        }
                        if (canChange) {
                            HorizontalDivider()
                            DropdownMenuItem(
                                text = { Text("Rename") },
                                leadingIcon = { Icon(Icons.Outlined.Edit, null) },
                                onClick = { over = AlbumOver.Rename },
                            )
                            if (page.items.isNotEmpty()) {
                                DropdownMenuItem(
                                    text = { Text("Change cover") },
                                    leadingIcon = { Icon(Icons.Outlined.Wallpaper, null) },
                                    onClick = { selection.clear(); over = AlbumOver.PickCover },
                                )
                            }
                        }
                        if (mine) {
                            // Set apart, and red: it's the one that ends something.
                            HorizontalDivider()
                            DropdownMenuItem(
                                text = { Text("Delete album", color = LocalExtraColors.current.danger) },
                                leadingIcon = { Icon(Icons.Outlined.Delete, null, tint = LocalExtraColors.current.danger) },
                                onClick = { over = AlbumOver.Delete },
                            )
                        }
                        if (album?.linked == true) {
                            HorizontalDivider()
                            DropdownMenuItem(
                                text = { Text("Remove from Albums") },
                                leadingIcon = { Icon(Icons.Outlined.RemoveCircleOutline, null) },
                                onClick = { over = AlbumOver.Unlink },
                            )
                        }
                    }
                },
                scrollBehavior = bar,
            )
        },
        bottomBar = { if (selection.isNotEmpty() && !pickingCover) SelectionActions(selection) { reload++ } },
    ) { pad ->
        when (val s = state) {
            Load.Loading -> Loading(Modifier.padding(pad))
            is Load.Failed -> StateMessage(Icons.Outlined.CloudOff, "Can't open this album", s.message, Modifier.padding(pad), "Try again") { reload++ }
            is Load.Ready -> {
                val p = s.value
                val items = remember(p.items, oldestFirst) { if (oldestFirst) p.items.sortedBy { it.takenAt } else p.items.sortedByDescending { it.takenAt } }
                val source = remember(items) { ListSource(items) }
                val subs = p.subalbums
                val header: @Composable () -> Unit = {
                    AlbumHeader(p.album, server, onAdd = if (canAdd) ({ nav.navigate(Routes.addToAlbum(id)) }) else null, onShare = { over = AlbumOver.Share })
                }
                if (items.isEmpty() && subs.isEmpty()) {
                    Column(Modifier.padding(pad)) {
                        header()
                        StateMessage(
                            Icons.Outlined.PhotoLibrary, "This album is empty",
                            if (canAdd) "Add photos from your library, or pick some in Photos and choose Add to album." else "Photos added to this album show here.",
                            action = if (canAdd) "Add photos" else null,
                        ) { nav.navigate(Routes.addToAlbum(id)) }
                    }
                } else {
                    val headerRows = 1 + (if (subs.isNotEmpty()) 1 + subs.size + (if (items.isNotEmpty()) 1 else 0) else 0)
                    TimelineGrid(
                        source, if (pickingCover) coverPick else selection, server, contentPadding = pad, state = gridState, headerCount = headerRows,
                        pickMode = pickingCover,
                        header = {
                            fullWidth("album-header") { header() }
                            // Sub-albums: the album's subfolders, each opening as an album of its own.
                            if (subs.isNotEmpty()) {
                                fullWidth("subs-h") { GroupHeader("Albums inside") }
                                subs.forEach { a ->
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
                                            modifier = Modifier.clickable { nav.navigate(Routes.album(a.id)) },
                                        )
                                    }
                                }
                                if (items.isNotEmpty()) fullWidth("items-h") { GroupHeader("Photos and videos here") }
                            }
                        },
                    )
                }
            }
        }
    }
    if (over == AlbumOver.Share) ShareSheet(uids = emptyList(), albumId = id, single = null, onDismiss = { over = null })
    if (over == AlbumOver.Rename && album != null) {
        NameDialog("Rename album", album.name, onDismiss = { over = null }) { name ->
            over = null
            if (name != album.name) scope.launch {
                try {
                    g.core.renameAlbum(id, name)
                    changed("Renamed to “$name”")
                } catch (e: FfiException) {
                    g.session.check(e)
                    snack.show(e.plain())
                }
            }
        }
    }
    if (over == AlbumOver.Delete && page != null) {
        val a = page.album
        val uids = page.items.map { it.uid }
        DangerConfirm(
            title = "Delete “${a.name}”?",
            text = "Only the album goes: its ${plural(a.count, "photo or video", "photos and videos")} stay exactly where they are in Cloud. You can undo this right after.",
            confirm = "Delete album",
            onConfirm = {
                over = null
                scope.launch {
                    try {
                        g.core.removeAlbum(id)
                        g.albumsChanged.value++
                        nav.popBackStack()
                        snack.show("Deleted “${a.name}”", "Undo") {
                            // The app's scope: the undo still happens once this screen is gone.
                            g.scope.launch {
                                try {
                                    val back = g.core.createAlbum(a.name, uids, false)
                                    a.cover?.let { runCatching { g.core.setAlbumCover(back.id, it) } }
                                    g.albumsChanged.value++
                                    snack.show("“${a.name}” is back", "View") { nav.navigate(Routes.album(back.id)) }
                                } catch (e: FfiException) {
                                    snack.show(e.plain())
                                }
                            }
                        }
                    } catch (e: FfiException) {
                        g.session.check(e)
                        snack.show(e.plain())
                    }
                }
            },
            onDismiss = { over = null },
        )
    }
    if (over == AlbumOver.Unlink) {
        DangerConfirm(
            title = "Remove “${album?.name ?: "this album"}” from Albums?",
            text = "Only the album goes. The folder and its photos stay exactly as they are, in Files.",
            confirm = "Remove",
            onConfirm = {
                over = null
                scope.launch {
                    try {
                        g.core.removeAlbum(id)
                        nav.popBackStack()
                    } catch (e: FfiException) {
                        g.session.check(e)
                        snack.show(e.plain())
                    }
                }
            },
            onDismiss = { over = null },
        )
    }
}

/** The top of an album: its cover (grown from the card it was opened from), name, dates and actions. */
@Composable
private fun AlbumHeader(a: Album, server: String, onAdd: (() -> Unit)?, onShare: () -> Unit) {
    val ctx = LocalContext.current
    Column(Modifier.fillMaxWidth().padding(horizontal = Tokens.Space.md).padding(top = Tokens.Space.xs, bottom = Tokens.Space.md)) {
        Surface(
            shape = MaterialTheme.shapes.extraLarge,
            color = MaterialTheme.colorScheme.surfaceContainer,
            modifier = Modifier.fillMaxWidth().aspectRatio(16f / 9f).sharedPicture(coverShared(a), MaterialTheme.shapes.extraLarge),
        ) {
            val cover = a.cover
            if (cover != null) {
                AsyncImage(
                    ImageRequest.Builder(ctx).data(previewUrl(server, cover, "1080", a.coverThumbV)).placeholderMemoryCacheKey(coverKey(a)).build(),
                    null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize(),
                )
            } else {
                Box(contentAlignment = Alignment.Center) { Icon(Icons.Outlined.PhotoAlbum, null, Modifier.size(48.dp)) }
            }
        }
        Spacer(Modifier.height(Tokens.Space.md))
        Text(a.name, style = MaterialTheme.typography.headlineSmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
        Text(
            listOfNotNull(dateRange(a.start, a.end), plural(a.count, "item"), if (a.kind == "folder") "Folder in Cloud" else null).joinToString(" · "),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Row(Modifier.padding(top = Tokens.Space.md), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
            if (onAdd != null) {
                FilledTonalButton(onClick = onAdd) {
                    IconLabel(Icons.Outlined.Add, "Add photos")
                }
            }
            OutlinedButton(onClick = onShare) {
                IconLabel(Icons.Outlined.Share, "Share")
            }
        }
    }
}

/** Pick photos from the library to add to an album (a folder album moves them into its folder). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AddPhotosScreen(albumId: String) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val snack = LocalSnack.current
    val server = g.session.serverUrl ?: return
    val picker: TimelineViewModel = viewModel(key = "add-to:$albumId")
    val album by produceState<Album?>(null) { value = runCatching { g.core.albums() }.getOrNull()?.firstOrNull { it.id == albumId } }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val count = picker.selection.size
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(album?.let { "Add to “${it.name}”" } ?: "Add photos", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
            )
        },
        bottomBar = {
            Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
                Column(Modifier.fillMaxWidth().navigationBarsPadding().padding(Tokens.Space.md)) {
                    if (album?.kind == "folder") {
                        Text(
                            "They move into this album's folder in Cloud.",
                            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(bottom = Tokens.Space.sm),
                        )
                    }
                    error?.let { Text(it, color = LocalExtraColors.current.danger, modifier = Modifier.padding(bottom = Tokens.Space.sm)) }
                    Button(
                        enabled = count > 0 && !busy,
                        modifier = Modifier.fillMaxWidth(),
                        onClick = {
                            busy = true
                            scope.launch {
                                try {
                                    val a = g.core.addToAlbum(albumId, picker.selection.keys.toList())
                                    picker.selection.clear()
                                    g.albumsChanged.value++
                                    snack.show("Added ${plural(count, "item")} to ${a.name}")
                                    nav.popBackStack()
                                } catch (e: FfiException) {
                                    g.session.check(e)
                                    error = e.plain()
                                } finally {
                                    busy = false
                                }
                            }
                        },
                    ) { Text(if (count == 0) "Tap photos to add them" else "Add ${plural(count, "item")}") }
                }
            }
        },
    ) { pad ->
        Box(Modifier.padding(pad)) {
            when {
                !picker.source.loaded -> Loading(label = "Loading your photos…")
                picker.source.totalItems == 0 -> StateMessage(Icons.Outlined.PhotoLibrary, "No photos to add yet", "Photos show here once ${Words.current.pc} has scanned its folders.")
                else -> TimelineGrid(picker.source, picker.selection, server, pickMode = true)
            }
        }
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
            Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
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
                                    g.albumsChanged.value++
                                    nav.popBackStack()
                                    nav.navigate(Routes.album(a.id))
                                } catch (e: FfiException) {
                                    g.session.check(e)
                                    error = e.plain()
                                } finally {
                                    busy = false
                                }
                            }
                        },
                    ) { Text(if (count == 0) "Create empty album" else "Create album with ${plural(count, "item")}") }
                }
            }
        },
    ) { pad ->
        Column(Modifier.padding(pad)) {
            OutlinedTextField(
                value = name, onValueChange = { name = it }, label = { Text("Album name") }, singleLine = true,
                modifier = Modifier.fillMaxWidth().padding(horizontal = Tokens.Space.md),
            )
            Toggle(
                "Move into a folder",
                if (move) "Photos move into a subfolder of their year folder in Cloud, named after the album."
                else "Photos stay where they are in Cloud. No copies are made.",
                move,
            ) { move = it }
            Text(
                if (count == 0) "Tap photos to add them" else "${grouped(count.toLong())} selected",
                style = MaterialTheme.typography.labelLarge,
                modifier = Modifier.padding(horizontal = Tokens.Space.md, vertical = Tokens.Space.sm),
            )
            when {
                !picker.source.loaded || (picker.source.totalItems == 0 && picker.syncing) -> Loading(label = "Loading your photos…")
                picker.source.totalItems == 0 -> StateMessage(
                    Icons.Outlined.PhotoAlbum, "No photos to pick yet",
                    "You can still make an empty album and add photos later.",
                )
                else -> TimelineGrid(picker.source, picker.selection, server, pickMode = true)
            }
        }
    }
}

/**
 * A collection every library has: Favorites, Videos, a year (from Search), or Recently added (the
 * newest arrivals, by when they came, not when they were taken).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CollectionScreen(kind: Collection, year: Int = 0) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val server = g.session.serverUrl ?: return
    val title = when (kind) {
        Collection.Favorites -> "Favorites"
        Collection.Videos -> "Videos"
        Collection.Recent -> "Recently added"
        Collection.Year -> year.toString()
    }
    val app = ctx.applicationContext as Application
    val vm: TimelineViewModel? = if (kind == Collection.Recent) null else viewModel(key = "$kind:$year") { TimelineViewModel(app, filterFor(kind, year)) }
    val recent by produceRecent(kind == Collection.Recent)
    val ownSelection = remember { mutableStateMapOf<String, Boolean>() }
    val selection = vm?.selection ?: ownSelection
    val total = vm?.source?.totalItems ?: recent?.size ?: 0
    val loaded = vm?.source?.loaded ?: (recent != null)
    val bar = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(bar.nestedScrollConnection),
        topBar = {
            if (selection.isNotEmpty()) SelectionBar(selection) else TopAppBar(
                title = {
                    Column {
                        Text(title)
                        if (loaded && total > 0) Text(plural(total, "item"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
                scrollBehavior = bar,
            )
        },
        bottomBar = { if (selection.isNotEmpty()) SelectionActions(selection) },
    ) { pad ->
        when {
            !loaded -> Loading(Modifier.padding(pad))
            total == 0 -> when (kind) {
                Collection.Favorites -> StateMessage(Icons.Outlined.FavoriteBorder, "No favorites yet", "Tap the heart on a photo or video to keep it here.", Modifier.padding(pad))
                Collection.Videos -> StateMessage(Icons.Outlined.SmartDisplay, "No videos yet", "Videos from Cloud and this phone show here.", Modifier.padding(pad))
                Collection.Recent -> StateMessage(Icons.Outlined.NewReleases, "Nothing here yet", "The newest photos and videos in Cloud show here.", Modifier.padding(pad))
                Collection.Year -> StateMessage(Icons.Outlined.PhotoLibrary, "Nothing from $year", null, Modifier.padding(pad))
            }
            vm != null -> TimelineGrid(vm.source, selection, server, contentPadding = pad)
            else -> {
                val source = remember(recent) { ListSource(recent.orEmpty(), flatTitle = "Newest first") }
                TimelineGrid(source, selection, server, contentPadding = pad)
            }
        }
    }
}

/** A year in the photos' local time, the way the timeline counts days. */
/** The ready-made collections: Favorites, Videos, Recently added, and a year. */
enum class Collection { Favorites, Videos, Recent, Year }

private fun filterFor(kind: Collection, year: Int): ListFilter = when (kind) {
    Collection.Favorites -> ListFilter(favoritesOnly = true)
    Collection.Videos -> ListFilter(kind = "video")
    else -> ListFilter(
        takenFrom = LocalDate.of(year, 1, 1).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli(),
        takenTo = LocalDate.of(year + 1, 1, 1).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli(),
    )
}

/** The newest arrivals from the listing copy (offline), refreshed when the listing changes. */
@Composable
private fun produceRecent(on: Boolean): androidx.compose.runtime.State<List<MediaItem>?> {
    val g = LocalContext.current.graph
    val changed by g.listingChanged.collectAsStateWithLifecycle()
    return produceState<List<MediaItem>?>(null, on, changed) {
        if (on) value = withContext(Dispatchers.IO) { runCatching { g.core.recentlyAdded(ListFilter(), 500u) }.getOrDefault(emptyList()) }
    }
}

/** Add to an existing album, or make a new one with these items. [onDone] gets the message and the album. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AddToAlbumSheet(uids: List<String>, onDismiss: () -> Unit, onDone: (String, String?) -> Unit) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val server = g.session.serverUrl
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
                g.albumsChanged.value++
                onDone("Added to $albumName", albumId)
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
                        leadingContent = {
                            Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.primaryContainer, modifier = Modifier.size(48.dp)) {
                                Box(contentAlignment = Alignment.Center) { Icon(Icons.Outlined.Add, null, tint = MaterialTheme.colorScheme.onPrimaryContainer) }
                            }
                        },
                        headlineContent = { Text("New album…") },
                        modifier = Modifier.clickable(enabled = !busy) { creating = true },
                    )
                }
                items(s.value, key = { it.id }) { a ->
                    ListItem(
                        leadingContent = {
                            Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainer, modifier = Modifier.size(48.dp)) {
                                val url = server?.let { coverUrl(it, a) }
                                if (url != null) {
                                    AsyncImage(ImageRequest.Builder(ctx).data(url).size(192).build(), null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
                                } else {
                                    Box(contentAlignment = Alignment.Center) { Icon(if (a.kind == "folder") Icons.Outlined.Folder else Icons.Outlined.PhotoAlbum, null) }
                                }
                            }
                        },
                        headlineContent = { Text(a.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        supportingContent = { Text(plural(a.count, "item") + if (a.kind == "folder") " · moves into its folder" else "") },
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
                g.albumsChanged.value++
                onDone("Added to ${a.name}", a.id)
            } catch (e: FfiException) {
                g.session.check(e)
                error = e.plain()
            } finally {
                busy = false
            }
        }
    }
}

/** Rename: the box opens focused with the old name selected, so typing replaces it. */
@Composable
private fun NameDialog(title: String, start: String, onDismiss: () -> Unit, onDone: (String) -> Unit) {
    var value by remember { mutableStateOf(TextFieldValue(start, TextRange(0, start.length))) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            OutlinedTextField(
                value, { value = it }, label = { Text("Album name") }, singleLine = true,
                modifier = Modifier.focusRequester(focus),
            )
        },
        confirmButton = { TextButton(enabled = value.text.isNotBlank(), onClick = { onDone(value.text.trim()) }) { Text("Rename") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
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
                // The whole row flips it, like every other switch row.
                Row(
                    Modifier.fillMaxWidth().toggleable(move, role = Role.Switch) { move = it },
                    horizontalArrangement = Arrangement.spacedBy(Tokens.Space.md),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text("Move into a folder")
                        Text("Off: photos stay where they are.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Switch(move, null)
                }
            }
        },
        confirmButton = { TextButton(enabled = name.isNotBlank(), onClick = { onCreate(name.trim(), move) }) { Text("Create") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}
