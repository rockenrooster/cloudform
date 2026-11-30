package io.github.rockenrooster.cloudform.ui.gallery

import android.app.Application
import android.os.SystemClock
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitLongPressOrCancellation
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.layout.LazyLayoutCacheWindow
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.UnfoldMore
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.FrameRateCategory
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.preferredFrameRate
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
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
import kotlin.math.roundToInt
import kotlin.math.sqrt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.android.awaitFrame
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.time.YearMonth
import java.time.format.DateTimeFormatter
import java.util.Arrays
import kotlin.math.abs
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
    /** Selected uids (a map used as an observable set). */
    val selection = mutableStateMapOf<String, Boolean>()

    private var syncedAt = 0L

    init {
        viewModelScope.launch {
            source.reload()
            sync()
        }
        viewModelScope.launch { g.listingChanged.drop(1).collect { source.reload() } }
    }

    /** A sync unless one finished in the last half minute (screens call this whenever they show). */
    fun refresh() {
        if (SystemClock.elapsedRealtime() - syncedAt > 30_000) sync()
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
) {
    val ctx = androidx.compose.ui.platform.LocalContext.current
    val settings = ctx.graph.settings
    val viewer = LocalViewer.current
    val haptics = LocalHapticFeedback.current
    val layout = source.layout
    val columns = settings.gridColumns.coerceIn(MIN_COLUMNS, MAX_COLUMNS)
    val prefetchScreens = remember { (if (isUnmetered(ctx)) settings.prefetchWifi else settings.prefetchMobile).coerceIn(0, 5) }
    // Compose ahead of the fling (thumbnails start loading early); behind keeps a little for reversals.
    val state = rememberLazyGridState(cacheWindow = LazyLayoutCacheWindow(aheadFraction = max(0.5f, prefetchScreens.toFloat()), behindFraction = 0.5f))
    var coords by remember { mutableStateOf<LayoutCoordinates?>(null) }
    var width by remember { mutableIntStateOf(1080) }
    val px = cellPx(width, columns)
    val selecting = pickMode || selection.isNotEmpty()

    // Listing pages ahead of the viewport (the cache window covers images; this covers the rows themselves).
    LaunchedEffect(state, layout) {
        snapshotFlow { state.firstVisibleItemIndex }.collectLatest { first ->
            val visible = max(1, state.layoutInfo.visibleItemsInfo.size)
            val from = layout.itemOfEntry(max(0, first - visible))
            source.prefetch(from, from + visible * (2 + prefetchScreens))
        }
    }

    fun toggle(item: MediaItem) {
        if (selection.remove(item.uid) == null) selection[item.uid] = true
    }

    fun offsetAt(pos: Offset): Int? {
        val info = state.layoutInfo.visibleItemsInfo.firstOrNull {
            pos.x >= it.offset.x && pos.x < it.offset.x + it.size.width && pos.y >= it.offset.y && pos.y < it.offset.y + it.size.height
        } ?: return null
        return if (info.contentType == CELL) layout.itemOfEntry(info.index) else null
    }

    val columnsNow by rememberUpdatedState(columns)

    // Pinch: the grid follows the fingers (scaled about where the pinch started), moves to the next
    // column count the moment a photo reaches that size, and eases onto the nearest one when let go.
    // The photo under the fingers stays where it is through each change.
    var zoom by remember { mutableFloatStateOf(1f) }
    var zoomAt by remember { mutableStateOf(Offset.Zero) }
    var settling by remember { mutableStateOf<Job?>(null) }
    val scope = rememberCoroutineScope()

    fun switchColumns(from: Int, to: Int) {
        val info = state.layoutInfo
        val at = Offset(zoomAt.x, zoomAt.y - info.beforeContentPadding)
        val hit = info.visibleItemsInfo.firstOrNull {
            at.y >= it.offset.y && at.y < it.offset.y + it.size.height && at.x >= it.offset.x && at.x < it.offset.x + it.size.width
        } ?: info.visibleItemsInfo.firstOrNull { at.y >= it.offset.y && at.y < it.offset.y + it.size.height }
        if (hit != null) {
            // Its top moves to where the new size puts it, seen from the pinch point.
            val top = at.y + (hit.offset.y - at.y) * from.toFloat() / to
            state.requestScrollToItem(hit.index, -top.roundToInt())
        }
        settings.gridColumns = to
    }

    fun settle(cols: Int) {
        val s = zoom
        val to = when {
            cols > MIN_COLUMNS && s > sqrt(cols / (cols - 1f)) -> cols - 1
            cols < MAX_COLUMNS && s < sqrt(cols / (cols + 1f)) -> cols + 1
            else -> cols
        }
        val start = if (to != cols) {
            switchColumns(cols, to)
            s * to / cols
        } else {
            s
        }
        zoom = start
        settling = scope.launch {
            animate(start, 1f, animationSpec = spring(stiffness = Spring.StiffnessMedium)) { v, _ -> zoom = v }
        }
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
                .pointerInput(Unit) {
                    // Pinch to change density; two fingers never scroll the grid.
                    awaitEachGesture {
                        awaitFirstDown(requireUnconsumed = false)
                        var cols = 0 // set when a second finger lands
                        do {
                            val event = awaitPointerEvent(PointerEventPass.Initial)
                            if (event.changes.count { it.pressed } >= 2) {
                                if (cols == 0) {
                                    cols = columnsNow
                                    settling?.cancel()
                                    zoomAt = event.calculateCentroid(useCurrent = true)
                                }
                                event.changes.forEach { it.consume() }
                                var s = zoom * event.calculateZoom()
                                if (cols > MIN_COLUMNS && s >= cols / (cols - 1f)) {
                                    switchColumns(cols, cols - 1)
                                    s *= (cols - 1f) / cols
                                    cols--
                                } else if (cols < MAX_COLUMNS && s <= cols / (cols + 1f)) {
                                    switchColumns(cols, cols + 1)
                                    s *= (cols + 1f) / cols
                                    cols++
                                }
                                // A little give past the biggest and smallest grids; it springs back.
                                zoom = s.coerceIn(if (cols >= MAX_COLUMNS) 0.85f else 0.5f, if (cols <= MIN_COLUMNS) 1.2f else 2f)
                            }
                        } while (event.changes.any { it.pressed })
                        if (cols != 0) settle(cols)
                    }
                }
                .pointerInput(layout) {
                    // Long-press starts a selection; dragging extends it across cells, auto-scrolling at the edges.
                    coroutineScope {
                        awaitEachGesture {
                            val down = awaitFirstDown(requireUnconsumed = false)
                            val long = awaitLongPressOrCancellation(down.id) ?: return@awaitEachGesture
                            val anchor = offsetAt(long.position) ?: return@awaitEachGesture
                            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                            long.consume()
                            val initial = selection.keys.toSet()
                            var dragged = emptySet<String>()
                            var last = -1
                            var pointer = long.position
                            fun extendTo(o: Int) {
                                if (o == last) return
                                last = o
                                val now = (min(anchor, o)..max(anchor, o)).mapNotNullTo(HashSet()) { source.item(it)?.uid }
                                (dragged - now).forEach { if (it !in initial) selection.remove(it) }
                                now.forEach { selection[it] = true }
                                dragged = now
                            }
                            extendTo(anchor)
                            val edge = 64.dp.toPx()
                            val scroller = launch {
                                while (true) {
                                    val dy = when {
                                        pointer.y < edge -> -(edge - pointer.y) / 3
                                        pointer.y > size.height - edge -> (pointer.y - (size.height - edge)) / 3
                                        else -> 0f
                                    }
                                    if (dy != 0f) {
                                        state.scrollBy(dy)
                                        offsetAt(pointer)?.let(::extendTo)
                                    }
                                    awaitFrame()
                                }
                            }
                            try {
                                while (true) {
                                    val event = awaitPointerEvent(PointerEventPass.Initial)
                                    val change = event.changes.firstOrNull { it.id == long.id } ?: break
                                    if (!change.pressed) break
                                    pointer = change.position
                                    change.consume()
                                    offsetAt(pointer)?.let(::extendTo)
                                }
                            } finally {
                                scroller.cancel()
                            }
                        }
                    }
                }
                .graphicsLayer {
                    scaleX = zoom
                    scaleY = zoom
                    transformOrigin = TransformOrigin(
                        if (size.width > 0f) zoomAt.x / size.width else 0.5f,
                        if (size.height > 0f) zoomAt.y / size.height else 0.5f,
                    )
                },
        ) {
            items(
                count = layout.totalEntries,
                key = layout::key,
                span = { if (layout.isHeader(it)) GridItemSpan(maxLineSpan) else GridItemSpan(1) },
                contentType = { if (layout.isHeader(it)) HEADER else CELL },
            ) { entry ->
                val m = layout.monthOfEntry(entry)
                if (layout.starts[m] == entry) {
                    SectionHeader(layout.labels[m])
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
                                    reveal = { i -> state.reveal(layout.entryOfItem(i), coords, columns) },
                                )
                                viewer.open(request, offset, state.cellRect(entry, coords))
                            }
                        },
                    )
                }
            }
        }
        Scrubber(state, layout, Modifier.align(Alignment.TopEnd).padding(contentPadding))
    }
}

private const val HEADER = 0
private const val CELL = 1
const val MIN_COLUMNS = 2
const val MAX_COLUMNS = 7

/** Year labels for the scrubber: the first month of each year and its position along the timeline. */
private fun yearMarks(layout: TimelineLayout): List<Pair<String, Float>> {
    if (layout.totalEntries == 0) return emptyList()
    val out = mutableListOf<Pair<String, Float>>()
    var lastYear = -1
    for (m in layout.starts.indices) {
        val y = layout.year(m)
        if (y != lastYear) {
            lastYear = y
            out += y.toString() to layout.starts[m].toFloat() / layout.totalEntries
        }
    }
    // Keep labels from piling up: at most one every 4% of the track.
    val spaced = mutableListOf<Pair<String, Float>>()
    for (mark in out) if (spaced.isEmpty() || mark.second - spaced.last().second > 0.04f) spaced += mark
    return spaced
}

/**
 * Fast scrubber: a handle on the right edge that maps its position to the whole timeline, so one drag
 * crosses years. Shown while scrolling; touch only the handle, so edge scrolling still scrolls the grid.
 */
@Composable
private fun Scrubber(state: LazyGridState, layout: TimelineLayout, modifier: Modifier) {
    if (layout.totalEntries < 300) return
    val scope = rememberCoroutineScope()
    var dragging by remember { mutableStateOf(false) }
    var dragFraction by remember { mutableFloatStateOf(0f) }
    var shown by remember { mutableStateOf(false) }
    val scrolling = state.isScrollInProgress
    LaunchedEffect(scrolling, dragging) {
        if (scrolling || dragging) shown = true else { delay(1500); shown = false }
    }
    val alpha by animateFloatAsState(if (shown) 1f else 0f, label = "scrubber")
    if (alpha == 0f && !shown) return
    val marks = remember(layout) { yearMarks(layout) }
    val target = remember { mutableIntStateOf(-1) }
    LaunchedEffect(layout) {
        snapshotFlow { target.intValue }.collectLatest { if (it >= 0) state.scrollToItem(it) }
    }
    val density = LocalDensity.current
    val handle = 48.dp
    BoxWithConstraints(modifier.fillMaxHeight().width(120.dp).alpha(alpha)) {
        val trackPx = with(density) { (maxHeight - handle).toPx() }.coerceAtLeast(1f)
        fun fraction() = if (dragging) dragFraction else state.firstVisibleItemIndex.toFloat() / max(1, layout.totalEntries - 1)
        if (dragging) {
            marks.forEach { (label, f) ->
                Text(
                    label,
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurface,
                    modifier = Modifier.align(Alignment.TopEnd)
                        .offset { IntOffset(-with(density) { 56.dp.roundToPx() }, (f * trackPx).toInt()) }
                        .background(MaterialTheme.colorScheme.surfaceContainerHigh, RoundedCornerShape(Tokens.Radius.sm))
                        .padding(horizontal = Tokens.Space.sm, vertical = Tokens.Space.xxs),
                )
            }
            val month = layout.labels.getOrNull(layout.monthOfEntry((dragFraction * (layout.totalEntries - 1)).toInt())) ?: ""
            Surface(
                color = MaterialTheme.colorScheme.primaryContainer,
                shape = RoundedCornerShape(Tokens.Radius.full),
                modifier = Modifier.align(Alignment.TopEnd)
                    .offset { IntOffset(-with(density) { 56.dp.roundToPx() }, (dragFraction * trackPx).toInt()) },
            ) {
                Text(month, Modifier.padding(horizontal = Tokens.Space.md, vertical = Tokens.Space.sm), style = MaterialTheme.typography.labelLarge)
            }
        }
        Surface(
            color = MaterialTheme.colorScheme.surfaceContainerHighest,
            contentColor = MaterialTheme.colorScheme.onSurface,
            shape = RoundedCornerShape(topStart = Tokens.Radius.full, bottomStart = Tokens.Radius.full),
            shadowElevation = 4.dp,
            modifier = Modifier.align(Alignment.TopEnd)
                .offset { IntOffset(0, (fraction() * trackPx).toInt()) }
                .size(width = 40.dp, height = handle)
                .semantics { contentDescription = "Date scrubber" }
                .pointerInput(layout) {
                    detectVerticalDragGestures(
                        onDragStart = { dragFraction = fraction(); dragging = true },
                        onDragEnd = { dragging = false },
                        onDragCancel = { dragging = false },
                    ) { change, dy ->
                        change.consume()
                        dragFraction = (dragFraction + dy / trackPx).coerceIn(0f, 1f)
                        val entry = (dragFraction * (layout.totalEntries - 1)).toInt()
                        if (abs(entry - target.intValue) > 0) target.intValue = entry
                    }
                },
        ) {
            Box(contentAlignment = Alignment.Center) { Icon(Icons.Filled.UnfoldMore, null) }
        }
    }
}
