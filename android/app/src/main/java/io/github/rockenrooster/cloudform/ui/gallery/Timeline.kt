package io.github.rockenrooster.cloudform.ui.gallery

import android.app.Application
import android.os.SystemClock
import androidx.compose.foundation.lazy.grid.LazyGridScope
import java.time.LocalDate
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.layout.LazyLayoutCacheWindow
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.FrameRateCategory
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.preferredFrameRate
import androidx.compose.ui.unit.dp
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import io.github.rockenrooster.cloudform.Graph
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.ListFilter
import io.github.rockenrooster.cloudform.core.MediaItem
import io.github.rockenrooster.cloudform.core.MonthCount
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.LocalViewer
import io.github.rockenrooster.cloudform.ui.isUnmetered
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.ui.viewer.ViewerRequest
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.time.YearMonth
import java.time.format.DateTimeFormatter
import java.util.Arrays
import kotlin.math.max
import kotlin.math.min

/** Month sections over the listing: one header entry plus `count` cells per month, newest first. */
class TimelineLayout(months: List<MonthCount>) {
    private val n = months.size
    /** Grid index of each month header. */
    val starts = IntArray(n)
    /** Global item offset of each month's first item. */
    val itemStarts = IntArray(n)
    private val yyyymm = IntArray(n)
    val labels: Array<String>
    val totalItems: Int
    val totalEntries: Int

    init {
        val fmt = DateTimeFormatter.ofPattern("LLLL yyyy")
        var e = 0
        var o = 0
        val l = Array(n) { "" }
        months.forEachIndexed { i, m ->
            starts[i] = e
            itemStarts[i] = o
            val ym = runCatching { YearMonth.parse(m.key) }.getOrNull()
            yyyymm[i] = ym?.let { it.year * 100 + it.monthValue } ?: 0
            l[i] = ym?.format(fmt) ?: "Undated"
            e += 1 + m.count.toInt()
            o += m.count.toInt()
        }
        labels = l
        totalEntries = e
        totalItems = o
    }

    private fun floorIndex(a: IntArray, v: Int): Int {
        val r = Arrays.binarySearch(a, v)
        return if (r >= 0) r else -r - 2
    }

    fun monthOfEntry(entry: Int) = floorIndex(starts, entry).coerceAtLeast(0)
    fun isHeader(entry: Int) = n > 0 && starts[monthOfEntry(entry)] == entry
    fun itemOfEntry(entry: Int): Int { val m = monthOfEntry(entry); return itemStarts[m] + entry - starts[m] - 1 }
    fun entryOfItem(item: Int): Int { val m = floorIndex(itemStarts, item).coerceAtLeast(0); return starts[m] + 1 + item - itemStarts[m] }
    fun year(month: Int) = yyyymm[month] / 100

    /** Stable keys that don't need the data loaded: month + position in month. */
    fun key(entry: Int): Long { val m = monthOfEntry(entry); return yyyymm[m] * 1_000_000L + (entry - starts[m]) }
}

/**
 * Paged access to the local listing copy. Pages load on IO (with their thumbhash placeholders decoded there);
 * composition only reads state. Each page is its own state, so a load recomposes just that page's cells.
 */
@Stable
class TimelineSource(private val g: Graph, private val scope: CoroutineScope, val filter: ListFilter = ListFilter(null, false, null, null)) {
    var layout by mutableStateOf(TimelineLayout(emptyList()))
        private set
    var loaded by mutableStateOf(false)
        private set
    private var generation = 0

    private class Page(val items: MutableState<List<MediaItem>?>) {
        var gen = -1
        var loading = false
    }

    private val pages = object : LinkedHashMap<Int, Page>(64, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Int, Page>?) = size > MAX_PAGES
    }

    /** Main thread only. Returns null (and starts a load) when the page isn't here yet. */
    fun item(offset: Int): MediaItem? {
        if (offset < 0 || offset >= layout.totalItems) return null
        val p = offset / PAGE
        val page = pages.getOrPut(p) { Page(mutableStateOf(null)) }
        if (page.gen != generation && !page.loading) load(p, page)
        return page.items.value?.getOrNull(offset - p * PAGE)
    }

    /** Loads the pages covering [from, to] ahead of a fling. */
    fun prefetch(from: Int, to: Int) {
        val last = min(to, layout.totalItems - 1)
        if (last < 0) return
        for (p in max(0, from) / PAGE..last / PAGE) item(p * PAGE)
    }

    private fun load(p: Int, page: Page) {
        page.loading = true
        val gen = generation
        scope.launch {
            val items = withContext(Dispatchers.IO) {
                runCatching { g.core.items(filter, (p.toLong() * PAGE).toULong(), PAGE.toUInt()) }.getOrNull()
                    ?.also(Placeholders::warm)
            }
            page.loading = false
            if (items != null && gen == generation) {
                page.gen = gen
                page.items.value = items
            }
        }
    }

    /** The uids of items [from, to) (a whole month, say), read from the listing copy. */
    suspend fun uids(from: Int, to: Int): List<String> = withContext(Dispatchers.IO) {
        runCatching { g.core.items(filter, from.toULong(), (to - from).coerceAtLeast(0).toUInt()).map { it.uid } }.getOrDefault(emptyList())
    }

    /** Re-reads month counts; cached pages stay visible until their refresh lands. */
    suspend fun reload() {
        val months = withContext(Dispatchers.IO) { runCatching { g.core.monthCounts(filter) }.getOrNull() } ?: return
        generation++
        layout = TimelineLayout(months)
        loaded = true
    }

    companion object {
        const val PAGE = 256
        private const val MAX_PAGES = 48
    }
}

class TimelineViewModel(app: Application) : AndroidViewModel(app) {
    private val g = app.graph
    val source = TimelineSource(g, viewModelScope)
    var syncing by mutableStateOf(false)
        private set
    var syncError by mutableStateOf<String?>(null)
        private set
    /** "On this day" in earlier years, nearest year first (empty when there's none, or while picking). */
    var memories by mutableStateOf<List<Memory>>(emptyList())
        private set

    /** Selected uids (a map used as an observable set). */
    val selection = mutableStateMapOf<String, Boolean>()

    private var syncedAt = 0L

    init {
        viewModelScope.launch {
            source.reload()
            loadMemories()
            sync()
        }
        viewModelScope.launch {
            g.listingChanged.drop(1).collect {
                source.reload()
                loadMemories()
            }
        }
    }

    /** A sync unless one finished in the last half minute (screens call this whenever they show). */
    fun refresh() {
        if (memoriesDay != LocalDate.now()) viewModelScope.launch { loadMemories() } // a new day: new memories
        if (SystemClock.elapsedRealtime() - syncedAt > 30_000) sync()
    }

    private var memoriesDay: LocalDate? = null

    private suspend fun loadMemories() {
        if (source.filter != ListFilter(null, false, null, null)) return // only the main timeline has them
        val today = LocalDate.now()
        val items = withContext(Dispatchers.IO) {
            runCatching { g.core.onThisDay(today.monthValue.toUInt(), today.dayOfMonth.toUInt(), today.year) }.getOrDefault(emptyList())
        }
        memoriesDay = today
        memories = memoriesOf(items, today)
    }

    fun sync() {
        if (syncing) return
        syncing = true // before the launch: a second call in the same frame must see it
        viewModelScope.launch {
            try {
                g.syncListing() // reloads through listingChanged when anything changed
                syncError = null
                syncedAt = SystemClock.elapsedRealtime()
                if (!source.loaded) source.reload()
            } catch (e: FfiException) {
                g.session.check(e)
                syncError = e.plain()
            } finally {
                syncing = false
            }
        }
    }
}

/** The timeline grid: month headers, pinch for density, long-press + drag selection, fast scrubber. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun TimelineGrid(
    source: TimelineSource,
    selection: MutableMap<String, Boolean>,
    server: String,
    modifier: Modifier = Modifier,
    pickMode: Boolean = false,
    contentPadding: PaddingValues = PaddingValues(0.dp),
    /** Rows above the months (the memories); [headerCount] says how many. */
    headerCount: Int = 0,
    header: LazyGridScope.() -> Unit = {},
) {
    val ctx = androidx.compose.ui.platform.LocalContext.current
    val settings = ctx.graph.settings
    val viewer = LocalViewer.current
    val haptics = LocalHapticFeedback.current
    val layout = source.layout
    val prefetchScreens = remember { (if (isUnmetered(ctx)) settings.prefetchWifi else settings.prefetchMobile).coerceIn(0, 5) }
    // Compose ahead of the fling (thumbnails start loading early); behind keeps a little for reversals.
    val state = rememberLazyGridState(cacheWindow = LazyLayoutCacheWindow(aheadFraction = max(0.5f, prefetchScreens.toFloat()), behindFraction = 0.5f))
    val pinch = rememberGridPinch(state)
    val columns = pinch.columns
    var coords by remember { mutableStateOf<LayoutCoordinates?>(null) }
    var width by remember { mutableIntStateOf(1080) }
    val px = cellPx(width, columns)
    val selecting = pickMode || selection.isNotEmpty()
    val scope = rememberCoroutineScope()

    // Listing pages ahead of the viewport (the cache window covers images; this covers the rows themselves).
    LaunchedEffect(state, layout) {
        snapshotFlow { state.firstVisibleItemIndex }.collectLatest { first ->
            val visible = max(1, state.layoutInfo.visibleItemsInfo.size)
            val from = layout.itemOfEntry(max(0, first - headerCount - visible))
            source.prefetch(from, from + visible * (2 + prefetchScreens))
        }
    }

    fun toggle(item: MediaItem) {
        if (selection.remove(item.uid) == null) selection[item.uid] = true
    }

    Box(modifier.fillMaxSize().clipToBounds()) {
        LazyVerticalGrid(
            columns = GridCells.Fixed(columns),
            state = state,
            contentPadding = contentPadding,
            horizontalArrangement = Arrangement.spacedBy(Tokens.Grid.gap),
            verticalArrangement = Arrangement.spacedBy(Tokens.Grid.gap),
            modifier = Modifier
                .fillMaxSize()
                .testTag("timeline")
                .preferredFrameRate(FrameRateCategory.High) // a vote only while the grid draws (scrolling)
                .onSizeChanged { width = it.width }
                .onGloballyPositioned { coords = it }
                .pinchColumns(pinch)
                .dragSelect(state, selection, haptics, layout to headerCount) { i ->
                    val e = i - headerCount
                    if (e < 0 || layout.isHeader(e)) null else source.item(layout.itemOfEntry(e))?.uid
                }
                .pinchScale(pinch),
        ) {
            header()
            items(
                count = layout.totalEntries,
                key = layout::key,
                span = { if (layout.isHeader(it)) GridItemSpan(maxLineSpan) else GridItemSpan(1) },
                contentType = { if (layout.isHeader(it)) HEADER else CELL },
            ) { entry ->
                val m = layout.monthOfEntry(entry)
                if (layout.starts[m] == entry) {
                    // While picking, the month's title picks or unpicks the whole month.
                    val end = if (m + 1 < layout.starts.size) layout.itemStarts[m + 1] else layout.totalItems
                    val all = selecting && (layout.itemStarts[m] until end).all { o -> source.item(o)?.uid?.let(selection::containsKey) == true }
                    SectionHeader(layout.labels[m], picked = if (selecting) all else null) {
                        scope.launch {
                            val uids = source.uids(layout.itemStarts[m], end)
                            if (all) uids.forEach { selection.remove(it) } else uids.forEach { selection[it] = true }
                        }
                    }
                } else {
                    val offset = layout.itemStarts[m] + entry - layout.starts[m] - 1
                    val item = source.item(offset)
                    PhotoCell(
                        item = item,
                        server = server,
                        px = px,
                        selecting = selecting,
                        selected = selecting && item != null && selection.containsKey(item.uid),
                        onLongClick = if (pickMode || item == null) null else {
                            { if (!selection.containsKey(item.uid)) selection[item.uid] = true }
                        },
                        onClick = {
                            if (item == null) return@PhotoCell
                            if (selecting) {
                                toggle(item)
                            } else {
                                val request = ViewerRequest(
                                    count = layout.totalItems,
                                    itemAt = source::item,
                                    thumbPx = px,
                                    reveal = { i -> state.reveal(layout.entryOfItem(i) + headerCount, coords, columns) },
                                )
                                viewer.open(request, offset, state.cellRect(entry + headerCount, coords))
                            }
                        },
                    )
                }
            }
        }
        Scrubber(state, layout, Modifier.align(Alignment.TopEnd).padding(contentPadding), headerCount)
    }
    // Rows that appear above an untouched grid (memories load after the months) show, not scroll off.
    LaunchedEffect(headerCount) {
        if (headerCount > 0 && state.firstVisibleItemIndex <= headerCount && state.firstVisibleItemScrollOffset == 0) state.scrollToItem(0)
    }
}
