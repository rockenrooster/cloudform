package io.github.rockenrooster.cloudform.ui.gallery

import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitLongPressOrCancellation
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.UnfoldMore
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import io.github.rockenrooster.cloudform.data.Settings
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import java.time.Instant
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sqrt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.android.awaitFrame
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import android.view.accessibility.AccessibilityManager
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription

// What every photo grid shares: the pinch for density, long-press + drag selection, the fast scrubber.

/** Grid content types: full-width headers and photo cells (only cells take part in selection). */
const val HEADER = 0
const val CELL = 1
const val MIN_COLUMNS = 2
const val MAX_COLUMNS = 7

/** The grid index of the photo cell under [pos] (grid coordinates), if any. */
fun LazyGridState.cellAt(pos: Offset): Int? = layoutInfo.visibleItemsInfo.firstOrNull {
    pos.x >= it.offset.x && pos.x < it.offset.x + it.size.width && pos.y >= it.offset.y && pos.y < it.offset.y + it.size.height
}?.takeIf { it.contentType == CELL }?.index

/**
 * Long-press starts a selection; dragging extends it across cells as a range, auto-scrolling at the
 * top and bottom edges. [keyAt] is the selectable key at a grid index: null for headers and for cells
 * that can't be picked (a long-press on one does nothing; a range skips them). [key] restarts the
 * gesture when what [keyAt] reads changes.
 */
fun Modifier.dragSelect(
    state: LazyGridState,
    selection: MutableMap<String, Boolean>,
    haptics: HapticFeedback,
    key: Any?,
    keyAt: (Int) -> String?,
): Modifier = pointerInput(key) {
    coroutineScope {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            val long = awaitLongPressOrCancellation(down.id) ?: return@awaitEachGesture
            val anchor = state.cellAt(long.position)?.takeIf { keyAt(it) != null } ?: return@awaitEachGesture
            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
            long.consume()
            val initial = selection.keys.toSet()
            var dragged = emptySet<String>()
            var last = -1
            var pointer = long.position
            fun extendTo(i: Int) {
                if (i == last) return
                last = i
                val now = (min(anchor, i)..max(anchor, i)).mapNotNullTo(HashSet()) { keyAt(it) }
                (dragged - now).forEach { if (it !in initial) selection.remove(it) }
                now.forEach { selection[it] = true }
                if (now.size != dragged.size && dragged.isNotEmpty()) haptics.performHapticFeedback(HapticFeedbackType.SegmentFrequentTick)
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
                        state.cellAt(pointer)?.let(::extendTo)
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
                    state.cellAt(pointer)?.let(::extendTo)
                }
            } finally {
                scroller.cancel()
            }
        }
    }
}

/**
 * Pinch to change a grid's column count (one setting for every photo grid). The grid follows the
 * fingers (scaled about where the pinch started), moves to the next column count the moment a photo
 * reaches that size, and eases onto the nearest one when let go. The photo under the fingers stays
 * where it is through each change.
 */
@Stable
class GridPinch(
    private val state: LazyGridState,
    private val scope: CoroutineScope,
    private val settings: Settings,
    private val haptics: HapticFeedback,
) {
    var zoom by mutableFloatStateOf(1f)
        private set
    var at by mutableStateOf(Offset.Zero)
        private set
    private var settling: Job? = null

    /** Grid index under the pinch in a [from]-column grid → its index in a [to]-column one (they can differ). */
    var remap: ((index: Int, from: Int, to: Int) -> Int)? = null

    val columns: Int get() = settings.gridColumns.coerceIn(MIN_COLUMNS, MAX_COLUMNS)

    private fun switch(from: Int, to: Int) {
        val info = state.layoutInfo
        val p = Offset(at.x, at.y - info.beforeContentPadding)
        val hit = info.visibleItemsInfo.firstOrNull {
            p.y >= it.offset.y && p.y < it.offset.y + it.size.height && p.x >= it.offset.x && p.x < it.offset.x + it.size.width
        } ?: info.visibleItemsInfo.firstOrNull { p.y >= it.offset.y && p.y < it.offset.y + it.size.height }
        if (hit != null) {
            // Its top moves to where the new size puts it, seen from the pinch point.
            val top = p.y + (hit.offset.y - p.y) * from.toFloat() / to
            state.requestScrollToItem(remap?.invoke(hit.index, from, to) ?: hit.index, -top.roundToInt())
        }
        settings.gridColumns = to
        haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
    }

    private fun settle(cols: Int) {
        val s = zoom
        val to = when {
            cols > MIN_COLUMNS && s > sqrt(cols / (cols - 1f)) -> cols - 1
            cols < MAX_COLUMNS && s < sqrt(cols / (cols + 1f)) -> cols + 1
            else -> cols
        }
        val start = if (to != cols) {
            switch(cols, to)
            s * to / cols
        } else {
            s
        }
        zoom = start
        settling = scope.launch {
            animate(start, 1f, animationSpec = spring(stiffness = Spring.StiffnessMedium)) { v, _ -> zoom = v }
        }
    }

    /** Two fingers never scroll the grid. */
    internal suspend fun PointerInputScope.track() {
        awaitEachGesture {
            awaitFirstDown(requireUnconsumed = false)
            var cols = 0 // set when a second finger lands
            do {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                if (event.changes.count { it.pressed } >= 2) {
                    if (cols == 0) {
                        cols = columns
                        settling?.cancel()
                        at = event.calculateCentroid(useCurrent = true)
                    }
                    event.changes.forEach { it.consume() }
                    var s = zoom * event.calculateZoom()
                    if (cols > MIN_COLUMNS && s >= cols / (cols - 1f)) {
                        switch(cols, cols - 1)
                        s *= (cols - 1f) / cols
                        cols--
                    } else if (cols < MAX_COLUMNS && s <= cols / (cols + 1f)) {
                        switch(cols, cols + 1)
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
}

@Composable
fun rememberGridPinch(state: LazyGridState): GridPinch {
    val settings = LocalContext.current.graph.settings
    val scope = rememberCoroutineScope()
    val haptics = LocalHapticFeedback.current
    return remember(state) { GridPinch(state, scope, settings, haptics) }
}

/** The pinch gesture; put it before [dragSelect] and [pinchScale] last in the grid's modifiers. */
fun Modifier.pinchColumns(p: GridPinch): Modifier = pointerInput(p) { with(p) { track() } }

fun Modifier.pinchScale(p: GridPinch): Modifier = graphicsLayer {
    scaleX = p.zoom
    scaleY = p.zoom
    transformOrigin = TransformOrigin(
        if (size.width > 0f) p.at.x / size.width else 0.5f,
        if (size.height > 0f) p.at.y / size.height else 0.5f,
    )
}

private val monthFormat = DateTimeFormatter.ofPattern("LLLL yyyy")

private fun taken(takenAt: Long, tzMinutes: Int?) =
    Instant.ofEpochMilli(takenAt).atZone(tzMinutes?.let { ZoneOffset.ofTotalSeconds(it * 60) } ?: ZoneId.systemDefault())

/** "November 2026", as it was where the photo was taken when the offset is known. */
fun monthLabel(takenAt: Long, tzMinutes: Int?): String = monthFormat.format(taken(takenAt, tzMinutes))

fun yearOf(takenAt: Long, tzMinutes: Int?): Int = taken(takenAt, tzMinutes).year

/** Year labels for the scrubber: the first entry of each year and its place along the track. */
fun yearMarks(total: Int, years: Sequence<Pair<Int, Int>>): List<Pair<String, Float>> {
    if (total == 0) return emptyList()
    val out = mutableListOf<Pair<String, Float>>()
    var lastYear = -1
    for ((entry, year) in years) {
        if (year != lastYear) {
            lastYear = year
            out += year.toString() to entry.toFloat() / total
        }
    }
    // Keep labels from piling up: at most one every 4% of the track.
    val spaced = mutableListOf<Pair<String, Float>>()
    for (mark in out) if (spaced.isEmpty() || mark.second - spaced.last().second > 0.04f) spaced += mark
    return spaced
}

/**
 * The month a request to set the scrubber to [v] lands on, from month [now] of 0..[last]. TalkBack's
 * swipe asks for one step on or back; with only two months Compose sees no steps between them and
 * asks for a twentieth of the way, which would round back to the same month. So a move always goes
 * at least one month.
 */
internal fun scrubberMonth(v: Float, now: Int, last: Int): Int = when {
    v > now -> maxOf(v.roundToInt(), now + 1)
    v < now -> minOf(v.roundToInt(), now - 1)
    else -> now
}.coerceIn(0, last)

/** TalkBack (touch exploration) is on: follows it being turned on or off. */
@Composable
private fun rememberTalkBack(): Boolean {
    val am = LocalContext.current.getSystemService(AccessibilityManager::class.java)
    var on by remember { mutableStateOf(am?.isTouchExplorationEnabled == true) }
    DisposableEffect(am) {
        val listener = AccessibilityManager.TouchExplorationStateChangeListener { on = it }
        am?.addTouchExplorationStateChangeListener(listener)
        onDispose { am?.removeTouchExplorationStateChangeListener(listener) }
    }
    return on
}

/** The scrubber over month sections ([headerCount] rows, like the memories, come first). */
@Composable
fun Scrubber(state: LazyGridState, layout: TimelineLayout, modifier: Modifier, headerCount: Int = 0) = Scrubber(
    state, layout.totalEntries + headerCount, layout to headerCount,
    marks = {
        yearMarks(layout.totalEntries + headerCount, layout.starts.indices.asSequence().map { (layout.starts[it] + headerCount) to layout.year(it) })
    },
    labelAt = { layout.monthLabel(layout.monthOfEntry(max(0, it - headerCount))) },
    months = {
        // Where each month starts (day sections of one month count once).
        buildList {
            for (i in layout.starts.indices) {
                val label = layout.monthLabel(i)
                if (lastOrNull()?.second != label) add(layout.starts[i] + headerCount to label)
            }
        }
    },
    modifier = modifier,
)

/**
 * Fast scrubber: a handle on the right edge that maps its position to the whole grid, so one drag
 * crosses years. Shown while scrolling; touch only the handle, so edge scrolling still scrolls the
 * grid. [labelAt] names where an entry is (its month); [marks] are the year labels along the track.
 * [key] changes when the content does. For TalkBack it stays out and is a control whose value is the
 * month: swipe up or down to go a month on or back ([months]: where each starts, and its name).
 */
@Composable
fun Scrubber(
    state: LazyGridState,
    total: Int,
    key: Any?,
    marks: () -> List<Pair<String, Float>>,
    labelAt: (Int) -> String,
    months: () -> List<Pair<Int, String>>,
    modifier: Modifier,
) {
    if (total < 300) return
    val talkBack = rememberTalkBack()
    var dragging by remember { mutableStateOf(false) }
    var dragFraction by remember { mutableFloatStateOf(0f) }
    var shown by remember { mutableStateOf(false) }
    val scrolling = state.isScrollInProgress
    LaunchedEffect(scrolling, dragging, talkBack) {
        if (scrolling || dragging || talkBack) shown = true else { delay(1500); shown = false }
    }
    val alpha by animateFloatAsState(if (shown) 1f else 0f, label = "scrubber")
    if (alpha == 0f && !shown) return
    val years = remember(key) { marks() }
    val monthStarts = remember(key) { months() }
    // The month the grid is in now (changes only when the month does).
    val monthNow by remember(key) {
        derivedStateOf {
            val at = state.firstVisibleItemIndex
            monthStarts.indexOfLast { it.first <= at }.coerceAtLeast(0)
        }
    }
    val target = remember { mutableIntStateOf(-1) }
    LaunchedEffect(key) {
        snapshotFlow { target.intValue }.collectLatest { if (it >= 0) state.scrollToItem(it) }
    }
    val density = LocalDensity.current
    val haptics = LocalHapticFeedback.current
    var lastLabel by remember { mutableStateOf("") }
    val handle = 48.dp
    BoxWithConstraints(modifier.fillMaxHeight().width(120.dp).alpha(alpha)) {
        val trackPx = with(density) { (maxHeight - handle).toPx() }.coerceAtLeast(1f)
        fun fraction() = if (dragging) dragFraction else state.firstVisibleItemIndex.toFloat() / max(1, total - 1)
        if (dragging) {
            years.forEach { (label, f) ->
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
            val month = labelAt((dragFraction * (total - 1)).toInt())
            if (month.isNotEmpty()) {
                Surface(
                    color = MaterialTheme.colorScheme.primaryContainer,
                    shape = RoundedCornerShape(Tokens.Radius.full),
                    modifier = Modifier.align(Alignment.TopEnd)
                        .offset { IntOffset(-with(density) { 56.dp.roundToPx() }, (dragFraction * trackPx).toInt()) },
                ) {
                    Text(month, Modifier.padding(horizontal = Tokens.Space.md, vertical = Tokens.Space.sm), style = MaterialTheme.typography.labelLarge)
                }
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
                .semantics {
                    contentDescription = "Jump to a month"
                    if (monthStarts.size > 1) {
                        stateDescription = monthStarts[monthNow].second
                        progressBarRangeInfo = ProgressBarRangeInfo(monthNow.toFloat(), 0f..monthStarts.lastIndex.toFloat(), steps = monthStarts.size - 2)
                        setProgress { v ->
                            target.intValue = monthStarts[scrubberMonth(v, monthNow, monthStarts.lastIndex)].first
                            true
                        }
                    }
                }
                .pointerInput(key) {
                    detectVerticalDragGestures(
                        onDragStart = { dragFraction = fraction(); dragging = true; lastLabel = "" },
                        onDragEnd = { dragging = false },
                        onDragCancel = { dragging = false },
                    ) { change, dy ->
                        change.consume()
                        dragFraction = (dragFraction + dy / trackPx).coerceIn(0f, 1f)
                        val entry = (dragFraction * (total - 1)).toInt()
                        if (abs(entry - target.intValue) > 0) target.intValue = entry
                        val label = labelAt(entry)
                        if (label != lastLabel) {
                            if (lastLabel.isNotEmpty()) haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
                            lastLabel = label
                        }
                    }
                },
        ) {
            androidx.compose.foundation.layout.Box(contentAlignment = Alignment.Center) { Icon(Icons.Filled.UnfoldMore, null) }
        }
    }
}
