package io.github.rockenrooster.cloudform.ui.gallery

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Favorite
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.outlined.Circle
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toOffset
import androidx.compose.ui.unit.toSize
import coil3.compose.AsyncImage
import io.github.rockenrooster.cloudform.core.MediaItem
import io.github.rockenrooster.cloudform.ui.LocalViewer
import io.github.rockenrooster.cloudform.ui.PhotoPress
import io.github.rockenrooster.cloudform.ui.describe
import io.github.rockenrooster.cloudform.ui.formatDuration
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.ui.thumbRequest
import io.github.rockenrooster.cloudform.ui.viewer.ViewerRequest
import kotlinx.coroutines.android.awaitFrame

private val EmptyCell = Color(0xFF1B1F27)

/**
 * One square grid cell. Hot path while scrolling: no I/O, no FFI; the placeholder is a memory lookup and the
 * thumbnail decodes off the main thread in Coil.
 */
@Composable
fun PhotoCell(
    item: MediaItem?,
    server: String,
    px: Int,
    selecting: Boolean,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    /** Starts a selection: also reachable from TalkBack ("double-tap and hold"). */
    onLongClick: (() -> Unit)? = null,
) {
    val placeholder = item?.let { Placeholders.get(it.uid) }
    val average = remember(item?.uid) { item?.let { Color(Placeholders.average(it)) } ?: EmptyCell }
    Box(
        modifier
            .aspectRatio(1f)
            .drawBehind {
                if (placeholder != null) {
                    drawImage(placeholder, dstSize = IntSize(size.width.toInt(), size.height.toInt()), filterQuality = FilterQuality.Low)
                } else {
                    drawRect(average)
                }
            }
            .then(
                if (item == null) Modifier
                else Modifier
                    .combinedClickable(
                        interactionSource = null,
                        indication = PhotoPress,
                        hapticFeedbackEnabled = false, // the grid's own long-press buzzes once
                        onLongClick = onLongClick,
                        onClick = onClick,
                    )
                    .semantics {
                        contentDescription = describe(item)
                        if (selecting) this.selected = selected
                    },
            ),
    ) {
        if (item == null) return@Box
        val ctx = LocalContext.current
        val request = remember(item.uid, item.thumbV, px) { thumbRequest(ctx, server, item, px) }
        AsyncImage(model = request, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
        if (item.isVideo) {
            Row(
                Modifier.align(Alignment.TopEnd).padding(Tokens.Space.xs)
                    .background(Color.Black.copy(alpha = 0.55f), MaterialTheme.shapes.small)
                    .padding(horizontal = Tokens.Space.xs, vertical = Tokens.Space.xxs),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(Icons.Filled.PlayArrow, null, Modifier.size(14.dp), tint = Color.White)
                item.durationMs?.let { Text(formatDuration(it.toLong()), color = Color.White, style = MaterialTheme.typography.labelSmall) }
            }
        }
        if (item.favorite && !selecting) {
            Icon(Icons.Filled.Favorite, null, Modifier.align(Alignment.BottomStart).padding(Tokens.Space.xs).size(16.dp), tint = Color.White)
        }
        if (selecting) SelectionMark(selected, Modifier.align(Alignment.TopStart))
    }
}

@Composable
fun SelectionMark(selected: Boolean, modifier: Modifier = Modifier) {
    val extra = LocalExtraColors.current
    if (selected) {
        Box(Modifier.fillMaxSize().background(extra.selection))
        Icon(
            Icons.Filled.CheckCircle, null,
            modifier.padding(Tokens.Space.xs).size(24.dp).background(Color.White, CircleShape),
            tint = MaterialTheme.colorScheme.primary,
        )
    } else {
        Icon(Icons.Outlined.Circle, null, modifier.padding(Tokens.Space.xs).size(24.dp), tint = Color.White)
    }
}

/**
 * A month (or section) title. With [picked] set (while picking), it shows whether everything under it is
 * picked, and a tap anywhere on it picks or unpicks the lot.
 */
@Composable
fun SectionHeader(text: String, modifier: Modifier = Modifier, picked: Boolean? = null, onPick: () -> Unit = {}) {
    Row(
        modifier.fillMaxWidth()
            .then(if (picked == null) Modifier else Modifier.clickable(role = Role.Checkbox, onClickLabel = if (picked) "Unpick all" else "Pick all", onClick = onPick))
            .padding(start = Tokens.Space.md, end = Tokens.Space.md, top = Tokens.Space.lg, bottom = Tokens.Space.sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text, style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f).semantics { heading() })
        if (picked != null) {
            Icon(
                if (picked) Icons.Filled.CheckCircle else Icons.Outlined.Circle,
                null,
                Modifier.size(24.dp),
                tint = if (picked) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/** Cell bounds in root coordinates, for the viewer's grow/shrink animation. */
fun LazyGridState.cellRect(index: Int, coords: LayoutCoordinates?): Rect? {
    val c = coords?.takeIf { it.isAttached } ?: return null
    val info = layoutInfo.visibleItemsInfo.firstOrNull { it.index == index } ?: return null
    return Rect(c.positionInRoot() + info.offset.toOffset(), info.size.toSize())
}

/** Scrolls `index` into view if needed, then returns its bounds. */
suspend fun LazyGridState.reveal(index: Int, coords: LayoutCoordinates?, columns: Int): Rect? {
    val info = layoutInfo
    val fully = info.visibleItemsInfo.any {
        it.index == index && it.offset.y >= 0 && it.offset.y + it.size.height <= info.viewportEndOffset - info.afterContentPadding
    }
    if (!fully) {
        scrollToItem((index - columns * 2).coerceAtLeast(0))
        awaitFrame()
    }
    return cellRect(index, coords)
}

/** Grid cell size in px for thumbnail requests, rounded up so density changes reuse cache entries. */
fun cellPx(widthPx: Int, columns: Int): Int = ((widthPx / columns.coerceAtLeast(1)) + 63) / 64 * 64

/**
 * A grid over an in-memory list (albums, folders, search) with the timeline's gestures: pinch for
 * density, the scrubber, and (given a [selection]) long-press + drag to pick. Tap opens the viewer,
 * or picks while picking. [header] items (sub-albums, folders) come first.
 */
@Composable
fun PhotoGrid(
    items: List<MediaItem>,
    server: String,
    modifier: Modifier = Modifier,
    selection: MutableMap<String, Boolean>? = null,
    contentPadding: PaddingValues = PaddingValues(0.dp),
    header: LazyGridScope.() -> Unit = {},
    /** Full-width items after the photos; [footerCount] says how many, so grid indexes stay right. */
    footerCount: Int = 0,
    footer: LazyGridScope.() -> Unit = {},
) {
    val viewer = LocalViewer.current
    val haptics = LocalHapticFeedback.current
    val state = rememberLazyGridState()
    val pinch = rememberGridPinch(state)
    val columns = pinch.columns
    var coords by remember { mutableStateOf<LayoutCoordinates?>(null) }
    var width by remember { mutableIntStateOf(1080) }
    val px = cellPx(width, columns)
    // Header items come first; count them so list index <-> grid index stays right.
    val total by remember(state) { derivedStateOf { state.layoutInfo.totalItemsCount } }
    val headers = (total - items.size - footerCount).coerceAtLeast(0)
    val sel = selection
    val selecting = sel != null && sel.isNotEmpty()
    Box(modifier.fillMaxSize().clipToBounds()) {
        LazyVerticalGrid(
            columns = GridCells.Fixed(columns),
            state = state,
            contentPadding = contentPadding,
            horizontalArrangement = Arrangement.spacedBy(Tokens.Grid.gap),
            verticalArrangement = Arrangement.spacedBy(Tokens.Grid.gap),
            modifier = Modifier.fillMaxSize().onSizeChanged { width = it.width }.onGloballyPositioned { coords = it }
                .pinchColumns(pinch)
                .then(if (sel == null) Modifier else Modifier.dragSelect(state, sel, haptics, items to headers) { i -> items.getOrNull(i - headers)?.uid })
                .pinchScale(pinch),
        ) {
            header()
            itemsIndexed(items, key = { _, it -> it.uid }, contentType = { _, _ -> CELL }) { i, item ->
                PhotoCell(
                    item, server, px,
                    selecting = selecting,
                    selected = selecting && sel?.containsKey(item.uid) == true,
                    onLongClick = if (sel == null) null else ({ if (!sel.containsKey(item.uid)) sel[item.uid] = true }),
                    onClick = {
                        if (sel != null && sel.isNotEmpty()) {
                            if (sel.remove(item.uid) == null) sel[item.uid] = true
                        } else {
                            val request = ViewerRequest(
                                count = items.size,
                                itemAt = items::getOrNull,
                                thumbPx = px,
                                reveal = { index -> state.reveal(index + headers, coords, columns) },
                            )
                            viewer.open(request, i, state.cellRect(i + headers, coords))
                        }
                    },
                )
            }
            footer()
        }
        Scrubber(
            state, total, items,
            marks = { yearMarks(total, items.asSequence().mapIndexed { i, it -> (i + headers) to yearOf(it.takenAt, it.tz) }) },
            labelAt = { e -> items.getOrNull(e - headers)?.let { monthLabel(it.takenAt, it.tz) } ?: "" },
            modifier = Modifier.align(Alignment.TopEnd).padding(contentPadding),
        )
    }
}

/** Full-width grid item. */
fun LazyGridScope.fullWidth(key: Any, content: @Composable () -> Unit) =
    item(key = key, span = { GridItemSpan(maxLineSpan) }, contentType = 0) { content() }
