package io.github.rockenrooster.cloudform.ui.search

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Done
import androidx.compose.material.icons.filled.Favorite
import androidx.compose.material.icons.outlined.Clear
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.History
import androidx.compose.material.icons.outlined.NewReleases
import androidx.compose.material.icons.outlined.PhotoAlbum
import androidx.compose.material.icons.outlined.Screenshot
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.SearchOff
import androidx.compose.material.icons.outlined.SmartDisplay
import androidx.compose.material3.AssistChip
import androidx.compose.material3.AssistChipDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import io.github.rockenrooster.cloudform.core.Album
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.ListFilter
import io.github.rockenrooster.cloudform.core.SearchHits
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.ui.GroupHeader
import io.github.rockenrooster.cloudform.ui.Hint
import io.github.rockenrooster.cloudform.ui.ListItem
import io.github.rockenrooster.cloudform.ui.Loading
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.StateMessage
import io.github.rockenrooster.cloudform.ui.albums.Load
import io.github.rockenrooster.cloudform.ui.gallery.ListSource
import io.github.rockenrooster.cloudform.ui.gallery.localOffsetMinutes
import io.github.rockenrooster.cloudform.ui.gallery.Placeholders
import io.github.rockenrooster.cloudform.ui.gallery.SelectionActions
import io.github.rockenrooster.cloudform.ui.gallery.SelectionBar
import io.github.rockenrooster.cloudform.ui.gallery.TimelineGrid
import io.github.rockenrooster.cloudform.ui.gallery.fullWidth
import io.github.rockenrooster.cloudform.text.grouped
import io.github.rockenrooster.cloudform.text.plural
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.ui.thumbRequest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import io.github.rockenrooster.cloudform.ui.settings.AccountButton
import io.github.rockenrooster.cloudform.ui.Routes
import io.github.rockenrooster.cloudform.ui.albums.Collection

private val FILTERS = listOf("all" to "All", "photos" to "Photos", "videos" to "Videos", "favorites" to "Favorites")

/** Search by file name, folder and date (on the server); before typing, ways in that need no typing. */
@Composable
fun SearchScreen(padding: PaddingValues) {
    val g = LocalContext.current.graph
    val server = g.session.serverUrl ?: return
    val keyboard = LocalSoftwareKeyboardController.current
    var query by rememberSaveable { mutableStateOf("") }
    var submit by remember { mutableIntStateOf(0) }
    var state by remember { mutableStateOf<Load<SearchHits>?>(null) }
    var filter by rememberSaveable { mutableStateOf("all") }
    val selection = remember { mutableStateMapOf<String, Boolean>() }
    // A change in the library (photos turned, deleted) shows in the results already on screen.
    val changed by g.listingChanged.collectAsStateWithLifecycle()
    var shownFor by remember { mutableStateOf("") } // what the results on screen were found for
    LaunchedEffect(query, submit, changed) {
        val q = query.trim()
        if (q.length < 2) { state = null; return@LaunchedEffect }
        // Fetched again in place: the results stay on screen until the new ones are here.
        val again = q == shownFor && state is Load.Ready
        if (!again) {
            delay(350) // debounce typing
            state = Load.Loading
        }
        state = try {
            Load.Ready(g.core.search(q).also { withContext(Dispatchers.IO) { Placeholders.warm(it.items) } }).also { shownFor = q }
        } catch (e: FfiException) {
            g.session.check(e)
            if (again) return@LaunchedEffect
            Load.Failed(e.plain())
        }
    }
    fun keep(q: String) {
        val t = q.trim()
        if (t.length < 2) return
        g.settings.recentSearches = (listOf(t) + recentSearches(g.settings.recentSearches).filter { !it.equals(t, ignoreCase = true) }).take(8).joinToString("\n")
    }
    fun searchFor(q: String) {
        query = q
        filter = "all"
        keep(q)
        submit++
        keyboard?.hide()
    }
    val bottom = padding.calculateBottomPadding()
    Scaffold(
        modifier = Modifier.padding(bottom = bottom).consumeWindowInsets(PaddingValues(bottom = bottom)),
        topBar = {
            if (selection.isNotEmpty()) {
                SelectionBar(selection)
            } else {
                Row(Modifier.fillMaxWidth().statusBarsPadding().padding(start = Tokens.Space.md, end = Tokens.Space.xs), verticalAlignment = Alignment.CenterVertically) {
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    placeholder = { Text("File name, folder or date") },
                    leadingIcon = { Icon(Icons.Outlined.Search, null) },
                    trailingIcon = { if (query.isNotEmpty()) IconButton(onClick = { query = "" }) { Icon(Icons.Outlined.Clear, "Clear search") } },
                    singleLine = true,
                    shape = MaterialTheme.shapes.extraLarge,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                    keyboardActions = KeyboardActions(onSearch = { searchFor(query) }),
                    modifier = Modifier.weight(1f).padding(vertical = Tokens.Space.md),
                )
                AccountButton()
                }
            }
        },
        bottomBar = { if (selection.isNotEmpty()) SelectionActions(selection) { submit++ } },
    ) { pad ->
        Box(Modifier.padding(pad)) {
            when (val s = state) {
                null -> Suggestions(onSearch = ::searchFor)
                Load.Loading -> Loading()
                is Load.Failed -> StateMessage(Icons.Outlined.CloudOff, "Search needs ${Words.current.pc}", s.message, action = "Try again") { submit++ }
                is Load.Ready -> Results(s.value, query.trim(), filter, { filter = it }, selection, server) { keep(query) }
            }
        }
    }
}

private fun recentSearches(stored: String) = stored.split('\n').filter { it.isNotBlank() }

/** Before typing: collections, years, folders and the last searches, each one tap away. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Suggestions(onSearch: (String) -> Unit) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val server = g.session.serverUrl
    val years by produceState(emptyList<Pair<Int, Long>>()) {
        value = withContext(Dispatchers.IO) {
            runCatching { g.core.monthCounts(ListFilter(localTz = localOffsetMinutes())) }.getOrDefault(emptyList())
                .groupBy { it.key.take(4).toIntOrNull() ?: 0 }.filterKeys { it > 0 }
                .map { (y, months) -> y to months.sumOf { it.count.toLong() } }
                .sortedByDescending { it.first }
        }
    }
    val folders by produceState(emptyList<Pair<Long, io.github.rockenrooster.cloudform.core.FolderEntry>>()) {
        value = withContext(Dispatchers.IO) {
            runCatching {
                g.core.libraries().filter { it.kind != "files" }.flatMap { lib -> g.core.folder(lib.id, "").dirs.map { lib.id to it } }
            }.getOrDefault(emptyList())
        }
    }
    var recent by remember { mutableStateOf(recentSearches(g.settings.recentSearches)) }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = Tokens.Space.xl)) {
        item(key = "quick") {
            FlowRow(Modifier.padding(horizontal = Tokens.Space.md), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                QuickChip(Icons.Filled.Favorite, "Favorites") { nav.navigate(Routes.collection(Collection.Favorites)) }
                QuickChip(Icons.Outlined.SmartDisplay, "Videos") { nav.navigate(Routes.collection(Collection.Videos)) }
                QuickChip(Icons.Outlined.NewReleases, "Recently added") { nav.navigate(Routes.collection(Collection.Recent)) }
                QuickChip(Icons.Outlined.Screenshot, "Screenshots") { onSearch("Screenshot") }
            }
        }
        if (recent.isNotEmpty()) {
            item(key = "recent-h") {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    GroupHeader("Recent searches", Modifier.weight(1f))
                    TextButton(onClick = { g.settings.recentSearches = ""; recent = emptyList() }, modifier = Modifier.padding(end = Tokens.Space.sm)) { Text("Clear") }
                }
            }
            items(recent, key = { "r:$it" }) { q ->
                ListItem(
                    leadingContent = { Icon(Icons.Outlined.History, null, tint = MaterialTheme.colorScheme.onSurfaceVariant) },
                    headlineContent = { Text(q, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    modifier = Modifier.clickable { onSearch(q) },
                )
            }
        }
        if (years.isNotEmpty()) {
            item(key = "years-h") { GroupHeader("Years") }
            item(key = "years") {
                FlowRow(Modifier.padding(horizontal = Tokens.Space.md), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                    years.forEach { (y, n) ->
                        AssistChip(onClick = { nav.navigate(Routes.collection(Collection.Year, y)) }, label = { Text("$y · ${grouped(n)}") })
                    }
                }
            }
        }
        if (folders.isNotEmpty()) {
            item(key = "folders-h") { GroupHeader("Folders") }
            item(key = "folders") {
                LazyRow(contentPadding = PaddingValues(horizontal = Tokens.Space.md), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                    items(folders, key = { (lib, d) -> "$lib:${d.dir}" }) { (lib, d) ->
                        Column(Modifier.width(112.dp).clickable { nav.navigate(Routes.folder(lib, d.dir)) }, verticalArrangement = Arrangement.spacedBy(Tokens.Space.xs)) {
                            Surface(shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainer, modifier = Modifier.size(112.dp)) {
                                val cover = d.cover
                                if (cover != null && server != null) {
                                    AsyncImage(thumbRequest(ctx, server, cover, 256), null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
                                } else {
                                    Box(contentAlignment = Alignment.Center) { Icon(Icons.Outlined.Folder, null) }
                                }
                            }
                            Text(d.name, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(plural(d.count, "item"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
            }
        }
        item(key = "hint") {
            Hint("Or type a file name like IMG_2034, a folder like Beach trip, or a date like 2024-07.", Modifier.padding(top = Tokens.Space.lg))
        }
    }
}

@Composable
private fun QuickChip(icon: ImageVector, label: String, onClick: () -> Unit) {
    AssistChip(
        onClick = onClick,
        label = { Text(label) },
        leadingIcon = { Icon(icon, null, Modifier.size(AssistChipDefaults.IconSize)) },
    )
}

/** How many a search found ([shown] of them, with a filter). [more]: they're only the newest, so it's no count. */
internal fun foundText(shown: Int, found: Int, more: Boolean): String {
    val all = grouped(found.toLong())
    return when {
        more && shown == found -> "The newest $all are shown. Add a word or a date to find older ones."
        more -> "${grouped(shown.toLong())} of the newest $all. Add a word or a date to find older ones."
        shown == found -> plural(found, "photo or video", "photos and videos") + " found"
        else -> "${grouped(shown.toLong())} of $all found"
    }
}

/**
 * What a search found: how many, a filter (all, photos, videos, favorites), folders and albums by
 * name, then the photos by day. [onOpen] keeps the search in Recent once something is opened.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Results(
    hits: SearchHits,
    query: String,
    filter: String,
    onFilter: (String) -> Unit,
    selection: MutableMap<String, Boolean>,
    server: String,
    onOpen: () -> Unit,
) {
    val g = LocalContext.current.graph
    val nav = LocalNav.current
    val albums by produceState(emptyList<Album>(), query) {
        value = runCatching { g.core.albums() }.getOrDefault(emptyList()).filter { it.name.contains(query, ignoreCase = true) }
    }
    val shown = remember(hits, filter) {
        when (filter) {
            "photos" -> hits.items.filter { !it.isVideo }
            "videos" -> hits.items.filter { it.isVideo }
            "favorites" -> hits.items.filter { it.favorite }
            else -> hits.items
        }
    }
    if (hits.items.isEmpty() && hits.folders.isEmpty() && albums.isEmpty()) {
        StateMessage(Icons.Outlined.SearchOff, "Nothing found", "No file names, folders or dates match “$query”. Try part of a name, or a date like 2024-07.")
        return
    }
    val source = remember(shown) { ListSource(shown) }
    val rows = 1 + (if (hits.folders.isNotEmpty()) 1 else 0) + (if (albums.isNotEmpty()) 1 else 0)
    TimelineGrid(
        source, selection, server, headerCount = rows,
        contentPadding = PaddingValues(bottom = Tokens.Space.xl),
        header = {
            fullWidth("count") {
                Column {
                    Text(
                        foundText(shown.size, hits.items.size, hits.more),
                        style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.xs),
                    )
                    Row(Modifier.padding(horizontal = Tokens.Space.md), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                        FILTERS.forEach { (key, label) ->
                            FilterChip(
                                selected = filter == key,
                                onClick = { onFilter(key) },
                                label = { Text(label) },
                                leadingIcon = if (filter == key) {
                                    { Icon(Icons.Filled.Done, null, Modifier.size(FilterChipDefaults.IconSize)) }
                                } else null,
                            )
                        }
                    }
                }
            }
            if (hits.folders.isNotEmpty()) {
                fullWidth("folders") {
                    LazyRow(contentPadding = PaddingValues(horizontal = Tokens.Space.md), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                        items(hits.folders, key = { "${it.libraryId}:${it.dir}" }) { f ->
                            AssistChip(
                                onClick = { onOpen(); nav.navigate(Routes.folder(f.libraryId, f.dir)) },
                                label = { Text("${f.dir.substringAfterLast('/')} · ${grouped(f.count.toLong())}", maxLines = 1) },
                                leadingIcon = { Icon(Icons.Outlined.Folder, null, Modifier.size(AssistChipDefaults.IconSize)) },
                            )
                        }
                    }
                }
            }
            if (albums.isNotEmpty()) {
                fullWidth("albums") {
                    LazyRow(contentPadding = PaddingValues(horizontal = Tokens.Space.md), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                        items(albums, key = { it.id }) { a ->
                            AssistChip(
                                onClick = { onOpen(); nav.navigate(Routes.album(a.id)) },
                                label = { Text(a.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                leadingIcon = { Icon(Icons.Outlined.PhotoAlbum, null, Modifier.size(AssistChipDefaults.IconSize)) },
                            )
                        }
                    }
                }
            }
        },
    )
}
