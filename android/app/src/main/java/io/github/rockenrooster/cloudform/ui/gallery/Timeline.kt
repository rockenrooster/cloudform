package io.github.rockenrooster.cloudform.ui.gallery

import android.app.Application
import android.os.SystemClock
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.layout.LazyLayoutCacheWindow
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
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
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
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
import io.github.rockenrooster.cloudform.text.dayTitle
import io.github.rockenrooster.cloudform.isUnmetered
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.ui.viewer.ViewerRequest
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.time.Instant
import java.time.LocalDate
import java.time.YearMonth
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.util.Arrays
import kotlin.math.max
import kotlin.math.min

/** Grids with this many columns or fewer get a title for each day; denser ones, one for each month. */
const val DAY_COLUMNS = 4

private val monthTitle = DateTimeFormatter.ofPattern("LLLL yyyy")

/**
 * Sections over a listing, in the listing's order: one header entry plus `count` cells per section.
 * A section key is a day (`YYYY-MM-DD`), a month (`YYYY-MM`) or, for a list that isn't by date, its
 * title. Day titles read "Today", "Yesterday", "Sat, Nov 28".
 */
class TimelineLayout(sections: List<MonthCount>, today: LocalDate = LocalDate.now()) {
    private val n = sections.size
    /** Grid index of each section header. */
    val starts = IntArray(n)
    /** Global item offset of each section's first item. */
    val itemStarts = IntArray(n)
    /** yyyymm or yyyymmdd (0 when the key isn't a date): stable keys and the year. */
    private val dates = IntArray(n)
    private val days = BooleanArray(n)
    val labels: Array<String>
    val totalItems: Int
    val totalEntries: Int
    /** Keys from dates stay put across reloads; a list with a date twice (another order) numbers its sections. */
    private val dateKeys: Boolean

    init {
        var e = 0
        var o = 0
        val l = Array(n) { "" }
        sections.forEachIndexed { i, s ->
            starts[i] = e
            itemStarts[i] = o
            val day = if (s.key.length == 10) runCatching { LocalDate.parse(s.key) }.getOrNull() else null
            val month = if (day == null && s.key.length == 7) runCatching { YearMonth.parse(s.key) }.getOrNull() else null
            when {
                day != null -> {
                    days[i] = true
                    dates[i] = day.year * 10000 + day.monthValue * 100 + day.dayOfMonth
                    l[i] = dayTitle(day, today)
                }
                month != null -> {
                    dates[i] = month.year * 100 + month.monthValue
                    l[i] = month.format(monthTitle)
                }
                else -> l[i] = s.key.ifEmpty { "Undated" }
            }
            e += 1 + s.count.toInt()
            o += s.count.toInt()
        }
        labels = l
        totalEntries = e
        totalItems = o
        dateKeys = dates.all { it != 0 } && dates.distinct().size == n
    }

    private fun floorIndex(a: IntArray, v: Int): Int {
        val r = Arrays.binarySearch(a, v)
        return if (r >= 0) r else -r - 2
    }

    /** The section an entry is in (a month or a day). */
    fun monthOfEntry(entry: Int) = floorIndex(starts, entry).coerceAtLeast(0)
    fun isHeader(entry: Int) = n > 0 && starts[monthOfEntry(entry)] == entry
    // An empty layout (a folder of only subfolders, a filter that matches nothing) has no sections to index.
    fun itemOfEntry(entry: Int): Int { if (n == 0) return 0; val m = monthOfEntry(entry); return itemStarts[m] + entry - starts[m] - 1 }
    fun entryOfItem(item: Int): Int { if (n == 0) return 0; val m = floorIndex(itemStarts, item).coerceAtLeast(0); return starts[m] + 1 + item - itemStarts[m] }
    fun year(section: Int) = if (days[section]) dates[section] / 10000 else dates[section] / 100

    /** "November 2026" for a day's or a month's section: what the scrubber and the floating date say. */
    fun monthLabel(section: Int): String {
        if (section !in 0 until n) return ""
        val d = dates[section]
        return if (days[section]) YearMonth.of(d / 10000, d / 100 % 100).format(monthTitle) else labels[section]
    }

    /** Stable keys that don't need the data loaded: the section + the position in it. */
    fun key(entry: Int): Long {
        val m = monthOfEntry(entry)
        return (if (dateKeys) dates[m].toLong() else m.toLong()) * 1_000_000L + (entry - starts[m])
    }
}

/** Months from days (both newest first): the month layout without asking the core twice. */
fun monthsOf(days: List<MonthCount>): List<MonthCount> {
    val out = ArrayList<MonthCount>()
    for (d in days) {
        val m = d.key.take(7)
        val last = out.lastOrNull()
        if (last != null && last.key == m) out[out.lastIndex] = MonthCount(m, last.count + d.count) else out += MonthCount(m, d.count)
    }
    return out
}

/** What a sectioned photo grid shows: its sections (by day or by month) and the items in them. */
@Stable
interface GridSource {
    fun layout(days: Boolean): TimelineLayout
    fun item(offset: Int): MediaItem?
    suspend fun uids(from: Int, to: Int): List<String>
    fun prefetch(from: Int, to: Int) {}
}

/**
 * Paged access to the local listing copy. Pages load on IO (with their thumbhash placeholders decoded there);
 * composition only reads state. Each page is its own state, so a load recomposes just that page's cells.
 */
/** The phone's own UTC offset in minutes: photos with none of their own (most videos) count by the phone's day. */
fun localOffsetMinutes(): Int = java.time.ZonedDateTime.now().offset.totalSeconds / 60

@Stable
class TimelineSource(private val g: Graph, private val scope: CoroutineScope, filter: ListFilter = ListFilter()) : GridSource {
    val filter: ListFilter = if (filter.localTz != null) filter else filter.copy(localTz = localOffsetMinutes())
    private var dayLayout by mutableStateOf(TimelineLayout(emptyList()))
    private var monthLayout by mutableStateOf(TimelineLayout(emptyList()))
    override fun layout(days: Boolean) = if (days) dayLayout else monthLayout
    val totalItems: Int get() = monthLayout.totalItems
    var loaded by mutableStateOf(false)
        private set
    // Read where tiles ask for their items, so a reload makes the tiles on screen ask again.
    private var generation by mutableIntStateOf(0)

    private class Page(val items: MutableState<List<MediaItem>?>) {
        var gen = -1
        var loading = false
    }

    private val pages = object : LinkedHashMap<Int, Page>(64, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Int, Page>?) = size > MAX_PAGES
    }

    /** Main thread only. Returns null (and starts a load) when the page isn't here yet. */
    override fun item(offset: Int): MediaItem? {
        if (offset < 0 || offset >= totalItems) return null
        val p = offset / PAGE
        val page = pages.getOrPut(p) { Page(mutableStateOf(null)) }
        if (page.gen != generation && !page.loading) load(p, page)
        return page.items.value?.getOrNull(offset - p * PAGE)
    }

    /** Loads the pages covering [from, to] ahead of a fling. */
    override fun prefetch(from: Int, to: Int) {
        val last = min(to, totalItems - 1)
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
            } else if (items != null && pages[p] === page) {
                // A reload came while this was on its way (a sync landed): read the page again, or
                // it would stay empty until something else asked for it.
                load(p, page)
            }
        }
    }

    /** The uids of items [from, to) (a whole section, say), read from the listing copy. */
    override suspend fun uids(from: Int, to: Int): List<String> = withContext(Dispatchers.IO) {
        runCatching { g.core.items(filter, from.toULong(), (to - from).coerceAtLeast(0).toUInt()).map { it.uid } }.getOrDefault(emptyList())
    }

    /** Re-reads the day counts (months come from them); cached pages stay visible until their refresh lands. */
    suspend fun reload() {
        val days = withContext(Dispatchers.IO) { runCatching { g.core.dayCounts(filter) }.getOrNull() } ?: return
        generation++
        dayLayout = TimelineLayout(days)
        monthLayout = TimelineLayout(monthsOf(days))
        loaded = true
    }

    companion object {
        const val PAGE = 256
        private const val MAX_PAGES = 48
    }
}

/**
 * A list already in memory (search results, an album, a folder) as sections by day or month, in the
 * list's own order. [flatTitle] makes it one section under that title (a list that isn't by date).
 */
@Stable
class ListSource(val items: List<MediaItem>, flatTitle: String? = null) : GridSource {
    private val dayRuns = if (flatTitle != null) emptyList() else runs { localDate(it.takenAt, it.tz).toString() }
    private val days = if (flatTitle != null) flat(flatTitle) else TimelineLayout(dayRuns)
    private val months = if (flatTitle != null) days else TimelineLayout(monthsOf(dayRuns))
    override fun layout(days: Boolean) = if (days) this.days else months
    override fun item(offset: Int): MediaItem? = items.getOrNull(offset)
    override suspend fun uids(from: Int, to: Int): List<String> {
        val a = from.coerceIn(0, items.size)
        return items.subList(a, to.coerceIn(a, items.size)).map { it.uid }
    }

    private fun flat(title: String) = TimelineLayout(if (items.isEmpty()) emptyList() else listOf(MonthCount(title, items.size.toULong())))

    private fun runs(keyOf: (MediaItem) -> String): List<MonthCount> {
        val out = ArrayList<MonthCount>()
        var key: String? = null
        var count = 0uL
        for (i in items) {
            val k = keyOf(i)
            if (k != key) {
                if (key != null) out += MonthCount(key, count)
                key = k
                count = 0uL
            }
            count++
        }
        if (key != null) out += MonthCount(key, count)
        return out
    }
}

/** The day a photo was taken where it was taken (the phone's zone when that isn't known). */
fun localDate(takenAt: Long, tzMinutes: Int?): LocalDate =
    Instant.ofEpochMilli(takenAt).atZone(tzMinutes?.let { ZoneOffset.ofTotalSeconds(it * 60) } ?: ZoneId.systemDefault()).toLocalDate()

class TimelineViewModel(app: Application, private val filter: ListFilter) : AndroidViewModel(app) {
    constructor(app: Application) : this(app, ListFilter())

    private val g = app.graph
    val source = TimelineSource(g, viewModelScope, filter)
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
        if (memoriesDay != LocalDate.now()) {
            // A new day: new memories, and "Today" and "Yesterday" move on.
            viewModelScope.launch {
                source.reload()
                loadMemories()
            }
        }
        if (SystemClock.elapsedRealtime() - syncedAt > 30_000) sync()
    }

    private var memoriesDay: LocalDate? = null

    private suspend fun loadMemories() {
        val today = LocalDate.now()
        memoriesDay = today
        if (filter != ListFilter()) return // only the main timeline has them
        val items = withContext(Dispatchers.IO) {
            runCatching { g.core.onThisDay(today.monthValue.toUInt(), today.dayOfMonth.toUInt(), today.year, localOffsetMinutes()) }.getOrDefault(emptyList())
        }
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

/** A photo grid's scroll state, composing ahead of a fling as far as the preload setting says. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun rememberPhotoGridState(): LazyGridState {
    val ctx = LocalContext.current
    val ahead = remember { aheadScreens(ctx) }
    return rememberLazyGridState(cacheWindow = LazyLayoutCacheWindow(aheadFraction = max(0.5f, ahead.toFloat()), behindFraction = 0.5f))
}

private fun aheadScreens(ctx: android.content.Context): Int {
    val s = ctx.graph.settings
    return (if (isUnmetered(ctx)) s.prefetchWifi else s.prefetchMobile).coerceIn(0, 5)
}

/**
 * Every photo grid: titles by day (or by month in a dense grid), pinch for density, long-press + drag
 * selection, the fast scrubber and a floating date while scrolling. [header] rows come first
 * ([headerCount] of them: memories, sub-albums, folders); [footer] rows come after the photos.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun TimelineGrid(
    source: GridSource,
    selection: MutableMap<String, Boolean>,
    server: String,
    modifier: Modifier = Modifier,
    pickMode: Boolean = false,
    contentPadding: PaddingValues = PaddingValues(0.dp),
    state: LazyGridState = rememberPhotoGridState(),
    headerCount: Int = 0,
    header: LazyGridScope.() -> Unit = {},
    footer: LazyGridScope.() -> Unit = {},
) {
    val ctx = LocalContext.current
    val viewer = LocalViewer.current
    val haptics = LocalHapticFeedback.current
    val prefetchScreens = remember { aheadScreens(ctx) }
    val pinch = rememberGridPinch(state)
    val columns = pinch.columns
    val layout = source.layout(columns <= DAY_COLUMNS)
    // Crossing between day and month titles moves every row: keep the photo under the fingers in place.
    SideEffect {
        pinch.remap = { index, from, to -> remapEntry(source, index - headerCount, from, to)?.plus(headerCount) ?: index }
    }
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
                    if (e < 0 || e >= layout.totalEntries || layout.isHeader(e)) null else source.item(layout.itemOfEntry(e))?.uid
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
                    // While picking, a section's title picks or unpicks all of it.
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
            footer()
        }
        FloatingDate(state, layout, headerCount, Modifier.align(Alignment.TopCenter).padding(contentPadding).padding(top = Tokens.Space.sm))
        Scrubber(state, layout, Modifier.align(Alignment.TopEnd).padding(contentPadding), headerCount)
    }
    // Rows that appear above an untouched grid (memories load after the months) show, not scroll off.
    LaunchedEffect(headerCount) {
        if (headerCount > 0 && state.firstVisibleItemIndex <= headerCount && state.firstVisibleItemScrollOffset == 0) state.scrollToItem(0)
    }
}

/** Where entry [e] of the [from]-column layout is in the [to]-column one (they differ across [DAY_COLUMNS]). */
private fun remapEntry(source: GridSource, e: Int, from: Int, to: Int): Int? {
    val a = source.layout(from <= DAY_COLUMNS)
    val b = source.layout(to <= DAY_COLUMNS)
    if (a === b || e < 0 || e >= a.totalEntries || b.totalItems == 0) return null
    val item = if (a.isHeader(e)) a.itemStarts[a.monthOfEntry(e)] else a.itemOfEntry(e)
    return b.entryOfItem(item.coerceIn(0, b.totalItems - 1))
}

/** The month of the rows at the top, shown while the grid scrolls (titles scroll away; this stays). */
@Composable
private fun FloatingDate(state: LazyGridState, layout: TimelineLayout, headerCount: Int, modifier: Modifier) {
    val scrolling = state.isScrollInProgress
    var shown by remember { mutableStateOf(false) }
    LaunchedEffect(scrolling) {
        if (scrolling) shown = true else { delay(1000); shown = false }
    }
    val label by remember(layout, headerCount) {
        derivedStateOf {
            val e = state.firstVisibleItemIndex - headerCount
            // Not at the very top, where the first title is right there.
            if (e < 0 || layout.totalEntries == 0 || (e == 0 && state.firstVisibleItemScrollOffset == 0)) null
            else layout.monthLabel(layout.monthOfEntry(min(e, layout.totalEntries - 1)))
        }
    }
    val alpha by animateFloatAsState(if (shown && label != null) 1f else 0f, label = "date")
    if (alpha > 0f) {
        Surface(
            color = MaterialTheme.colorScheme.surfaceContainerHigh,
            contentColor = MaterialTheme.colorScheme.onSurface,
            shape = MaterialTheme.shapes.extraLarge,
            shadowElevation = 3.dp,
            modifier = modifier.alpha(alpha),
        ) {
            Text(label.orEmpty(), style = MaterialTheme.typography.labelLarge, modifier = Modifier.padding(horizontal = Tokens.Space.md, vertical = Tokens.Space.xs + Tokens.Space.xxs))
        }
    }
}
