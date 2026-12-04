package io.github.rockenrooster.cloudform.ui.gallery

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Favorite
import androidx.compose.material.icons.outlined.Circle
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalContext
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
import io.github.rockenrooster.cloudform.ui.PhotoPress
import io.github.rockenrooster.cloudform.ui.PictureMark
import io.github.rockenrooster.cloudform.ui.VideoBadge
import io.github.rockenrooster.cloudform.ui.describe
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.ui.thumbRequest
import kotlinx.coroutines.android.awaitFrame

/**
 * How picked a cell is, 0 to 1, animated; null while nothing is being picked (no extra layer then, so
 * scrolling an ordinary grid costs nothing more).
 */
@Composable
fun rememberPick(selecting: Boolean, selected: Boolean): State<Float>? =
    if (selecting) animateFloatAsState(if (selected) 1f else 0f, tween(Tokens.Motion.base), label = "pick") else null

/** A picked cell's ground: the selection tint shows around the picture as it steps in. */
fun Modifier.pickGround(pick: State<Float>?, tint: Color): Modifier =
    if (pick == null) this else drawBehind { if (pick.value > 0f) drawRect(tint) }

/** A picked picture steps in from the cell's edges with rounded corners (read in the draw phase only). */
fun Modifier.pickInset(pick: State<Float>?): Modifier = if (pick == null) this else graphicsLayer {
    val p = pick.value
    val s = 1f - 0.16f * p
    scaleX = s
    scaleY = s
    if (p > 0f) {
        shape = RoundedCornerShape(12.dp * p)
        clip = true
    }
}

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
    val empty = MaterialTheme.colorScheme.surfaceContainer
    val average = remember(item?.uid, empty) { item?.let { Color(Placeholders.average(it)) } ?: empty }
    val pick = rememberPick(selecting, selected)
    val ground = MaterialTheme.colorScheme.secondaryContainer
    Box(
        modifier
            .aspectRatio(1f)
            .pickGround(pick, ground)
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
        Box(
            Modifier.fillMaxSize().pickInset(pick).drawBehind {
                if (placeholder != null) {
                    drawImage(placeholder, dstSize = IntSize(size.width.toInt(), size.height.toInt()), filterQuality = FilterQuality.Low)
                } else {
                    drawRect(average)
                }
            },
        ) {
            if (item == null) return@Box
            val ctx = LocalContext.current
            val request = remember(item.uid, item.thumbV, px) { thumbRequest(ctx, server, item, px) }
            AsyncImage(model = request, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
            if (item.isVideo) VideoBadge(item.durationMs?.toLong(), Modifier.align(Alignment.TopEnd))
            if (item.favorite && !selecting) {
                PictureMark(Icons.Filled.Favorite, Tokens.Dark.accent, Modifier.align(Alignment.BottomStart))
            }
        }
        if (item != null && selecting) SelectionMark(selected, Modifier.align(Alignment.TopStart))
    }
}

/** The pick mark in a cell's corner: an empty ring, or a filled check once picked. */
@Composable
fun SelectionMark(selected: Boolean, modifier: Modifier = Modifier) {
    if (selected) {
        Icon(
            Icons.Filled.CheckCircle, null,
            modifier.padding(Tokens.Space.xs).size(24.dp).background(Color.White, CircleShape),
            tint = MaterialTheme.colorScheme.primary,
        )
    } else {
        Icon(
            Icons.Outlined.Circle, null,
            modifier.padding(Tokens.Space.xs).size(24.dp).background(Color.Black.copy(alpha = 0.2f), CircleShape),
            tint = Color.White,
        )
    }
}

/**
 * A day's or month's title in a grid. With [picked] set (while picking), it shows whether everything
 * under it is picked, and a tap anywhere on it picks or unpicks the lot.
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

/** Full-width grid item. */
fun LazyGridScope.fullWidth(key: Any, content: @Composable () -> Unit) =
    item(key = key, span = { GridItemSpan(maxLineSpan) }, contentType = 0) { content() }
