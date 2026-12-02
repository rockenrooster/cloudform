package io.github.rockenrooster.cloudform.ui.viewer

import android.app.Activity
import android.content.Intent
import android.net.Uri
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Favorite
import androidx.compose.material.icons.filled.PlayCircle
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.FavoriteBorder
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.LibraryAdd
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.lerp
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat
import androidx.media3.common.ErrorMessageProvider
import androidx.media3.common.MediaItem as ExoItem
import androidx.media3.common.PlaybackException
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.ItemInfo
import io.github.rockenrooster.cloudform.core.MediaItem
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.albums.AddToAlbumSheet
import io.github.rockenrooster.cloudform.ui.describe
import io.github.rockenrooster.cloudform.ui.formatBytes
import io.github.rockenrooster.cloudform.ui.formatDuration
import io.github.rockenrooster.cloudform.ui.formatTaken
import io.github.rockenrooster.cloudform.ui.gallery.rememberPhoneDelete
import io.github.rockenrooster.cloudform.ui.isUnmetered
import io.github.rockenrooster.cloudform.ui.originalUrl
import io.github.rockenrooster.cloudform.ui.previewUrl
import io.github.rockenrooster.cloudform.ui.share.ShareSheet
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.ui.thumbRequest
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import me.saket.telephoto.zoomable.ZoomSpec
import me.saket.telephoto.zoomable.coil3.ZoomableAsyncImage
import me.saket.telephoto.zoomable.rememberZoomableImageState
import me.saket.telephoto.zoomable.rememberZoomableState
import java.time.format.FormatStyle
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** What the viewer pages through. `reveal` scrolls the source grid to an index and returns that cell's bounds. */
@Stable
class ViewerRequest(
    val count: Int,
    val itemAt: (Int) -> MediaItem?,
    val thumbPx: Int,
    val reveal: suspend (Int) -> Rect?,
)

@Stable
class ViewerController {
    var request by mutableStateOf<ViewerRequest?>(null)
        private set
    var start = 0
        private set
    var origin: Rect? = null
        private set

    fun open(request: ViewerRequest, start: Int, from: Rect?) {
        this.start = start
        this.origin = from
        this.request = request
    }

    fun dismiss() {
        request = null
    }
}

private fun easing(c: FloatArray) = CubicBezierEasing(c[0], c[1], c[2], c[3])
private val Emphasized = easing(Tokens.Motion.easeEmphasized)
private val Standard = easing(Tokens.Motion.easeStandard)

/** Drawn above the whole app, so the grid underneath stays composed and keeps its scroll position. */
@Composable
fun ViewerOverlay(viewer: ViewerController) {
    val request = viewer.request ?: return
    key(request) { Viewer(request, viewer) }
}

/** The photo's rect when fitted on a screen of `screen` size. */
private fun fitRect(item: MediaItem?, screen: Size): Rect {
    val w = item?.width?.toFloat()?.takeIf { it > 0 } ?: 1f
    val h = item?.height?.toFloat()?.takeIf { it > 0 } ?: 1f
    val scale = min(screen.width / w, screen.height / h)
    val size = Size(w * scale, h * scale)
    return Rect(Offset((screen.width - size.width) / 2, (screen.height - size.height) / 2), size)
}

private fun Rect.scaled(s: Float, dy: Float): Rect {
    val c = center
    return Rect(Offset(c.x - width * s / 2, c.y - height * s / 2 + dy), Size(width * s, height * s))
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Viewer(request: ViewerRequest, viewer: ViewerController) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val server = g.session.serverUrl ?: return
    val scope = rememberCoroutineScope()
    val pager = rememberPagerState(initialPage = viewer.start.coerceIn(0, max(0, request.count - 1))) { request.count }
    val wifi = remember { isUnmetered(ctx) }
    val quality = if (wifi) g.settings.qualityWifi else g.settings.qualityMobile
    val prefetch = (if (wifi) g.settings.prefetchWifi else g.settings.prefetchMobile).coerceIn(0, 5)

    // Hero: the thumbnail grows from its cell (progress 0 → 1) and shrinks back on close.
    // Animated values are read only in layout/draw lambdas, so animation frames don't recompose the viewer.
    val progress = remember { Animatable(if (viewer.origin == null) 1f else 0f) }
    var heroFrom by remember { mutableStateOf(viewer.origin) }
    var heroTo by remember { mutableStateOf<Rect?>(null) }
    var closing by remember { mutableStateOf(false) }
    val dragY = remember { mutableFloatStateOf(0f) }
    val back = remember { mutableFloatStateOf(0f) }
    var chrome by remember { mutableStateOf(true) }
    var actions by remember { mutableIntStateOf(0) } // the action row's height: a video's time bar sits on it
    var zoomed by remember { mutableStateOf(false) }
    var sheet by remember { mutableStateOf<String?>(null) } // "info" | "share" | "album"
    val favorites = remember { mutableStateMapOf<String, Boolean>() }
    var message by remember { mutableStateOf<String?>(null) }
    val deletePhotos = rememberPhoneDelete(onDone = { viewer.dismiss() })
    val settled by remember { derivedStateOf { progress.value == 1f && !closing } }
    val heroVisible by remember { derivedStateOf { progress.value < 1f || closing } }
    val dragging by remember { derivedStateOf { dragY.floatValue > 0f } }

    // Light status-bar icons over the black viewer, whatever the app theme.
    val view = LocalView.current
    DisposableEffect(Unit) {
        val window = (view.context as? Activity)?.window
        val controller = window?.let { WindowCompat.getInsetsController(it, view) }
        val wasLight = controller?.isAppearanceLightStatusBars ?: false
        controller?.isAppearanceLightStatusBars = false
        onDispose { controller?.isAppearanceLightStatusBars = wasLight }
    }

    BoxWithConstraints(Modifier.fillMaxSize()) {
        val screen = Size(constraints.maxWidth.toFloat(), constraints.maxHeight.toFloat())
        val current = request.itemAt(pager.currentPage)
        fun dragFraction() = (dragY.floatValue / screen.height).coerceIn(0f, 1f)
        fun contentScale() = (1f - back.floatValue * 0.1f) * (1f - dragFraction() * 0.35f)

        LaunchedEffect(Unit) {
            heroTo = fitRect(current, screen)
            if (progress.value < 1f) progress.animateTo(1f, tween(Tokens.Motion.slow, easing = Emphasized))
        }

        fun close() {
            if (closing) return
            val index = pager.currentPage
            heroTo = fitRect(request.itemAt(index), screen).scaled(contentScale(), dragY.floatValue)
            closing = true
            scope.launch {
                heroFrom = request.reveal(index)
                progress.snapTo(1f)
                progress.animateTo(0f, tween(Tokens.Motion.base, easing = Standard))
                viewer.dismiss()
            }
        }

        PredictiveBackHandler(enabled = !closing) { events ->
            try {
                events.collect { back.floatValue = it.progress }
                close()
            } catch (e: CancellationException) {
                back.floatValue = 0f
                throw e
            }
        }

        Box(
            Modifier.fillMaxSize().drawBehind {
                val p = progress.value
                val a = if (closing) p else p * (1f - dragFraction() * 0.8f) * (1f - back.floatValue * 0.4f)
                drawRect(Color.Black.copy(alpha = a.coerceIn(0f, 1f)))
            },
        )

        if (!closing) {
            HorizontalPager(
                state = pager,
                beyondViewportPageCount = prefetch,
                userScrollEnabled = !zoomed,
                modifier = Modifier
                    .fillMaxSize()
                    .graphicsLayer {
                        alpha = if (progress.value < 1f) 0f else 1f
                        translationY = dragY.floatValue
                        val s = contentScale()
                        scaleX = s
                        scaleY = s
                    }
                    .draggable(
                        orientation = Orientation.Vertical,
                        enabled = !zoomed,
                        state = rememberDraggableState { dy -> dragY.floatValue = max(0f, dragY.floatValue + dy) },
                        onDragStopped = { velocity ->
                            if (dragY.floatValue > screen.height * 0.12f || velocity > 1800f) close()
                            else Animatable(dragY.floatValue).animateTo(0f, tween(Tokens.Motion.fast)) { dragY.floatValue = value }
                        },
                    ),
            ) { page ->
                val item = request.itemAt(page)
                val isCurrent = page == pager.settledPage
                when {
                    item == null -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator(color = Color.White) }
                    item.isVideo -> VideoPage(item, server, request.thumbPx, isCurrent, g.session.token, actions, onChrome = { chrome = it })
                    else -> PhotoPage(item, server, request.thumbPx, quality, isCurrent, onTap = { chrome = !chrome }, onZoomed = { zoomed = it })
                }
            }
        }

        val heroItem = current
        if (heroVisible && heroItem != null) {
            val from = heroFrom
            val to = heroTo ?: fitRect(heroItem, screen)
            AsyncImage(
                model = thumbRequest(ctx, server, heroItem, request.thumbPx),
                contentDescription = null,
                contentScale = ContentScale.Crop,
                modifier = Modifier
                    .graphicsLayer { if (from == null) alpha = progress.value }
                    .layout { measurable, constraints ->
                        val r = if (from == null) to else lerp(from, to, progress.value)
                        val placeable = measurable.measure(
                            Constraints.fixed(r.width.roundToInt().coerceAtLeast(1), r.height.roundToInt().coerceAtLeast(1)),
                        )
                        layout(constraints.maxWidth, constraints.maxHeight) { placeable.place(r.left.roundToInt(), r.top.roundToInt()) }
                    },
            )
        }

        AnimatedVisibility(visible = chrome && settled && !dragging, enter = fadeIn(), exit = fadeOut()) {
            Box(Modifier.fillMaxSize()) {
                // Where black shows above or below the picture, the bars are solid black: part of that band,
                // never a see-through strip across the picture's edge. Over a picture that reaches the
                // screen's edge they stay see-through.
                val pic = current?.let { fitRect(it, screen) }
                val headerColor by animateColorAsState(
                    if (pic != null && pic.top >= 1f) Color.Black else Color.Black.copy(alpha = 0.45f),
                    label = "header",
                )
                Row(
                    Modifier.fillMaxWidth().background(headerColor).statusBarsPadding()
                        .padding(horizontal = Tokens.Space.xs, vertical = Tokens.Space.xs),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    IconButton(onClick = ::close) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Close", tint = Color.White) }
                    current?.let {
                        Column(Modifier.weight(1f)) {
                            Text(formatTaken(it.takenAt, it.tz, FormatStyle.LONG), color = Color.White, style = MaterialTheme.typography.titleMedium)
                            Text(it.path.substringAfterLast('/'), color = Color.White.copy(alpha = 0.7f), style = MaterialTheme.typography.bodySmall, maxLines = 1)
                        }
                        // Up here, away from Share and Favorite below: only for what this phone backed up.
                        if (it.originDevice != null && it.originDevice == g.settings.deviceId) {
                            IconButton(onClick = { deletePhotos(listOf(it.uid)) }) {
                                Icon(Icons.Outlined.Delete, "Delete", tint = Color.White)
                            }
                        }
                    }
                }
                if (current != null) {
                    val fav = favorites[current.uid] ?: current.favorite
                    // Under a video's time bar, as dark as the player's own bar: one panel, no lighter strip.
                    val rowColor by animateColorAsState(
                        when {
                            pic != null && pic.bottom <= screen.height - 1f -> Color.Black
                            current.isVideo -> VideoBarColor
                            else -> Color.Black.copy(alpha = 0.45f)
                        },
                        label = "row",
                    )
                    // The tiles are see-through, so a picture's bottom edge must not run across them. When
                    // the black band under the picture is about their height, sit their tops right on its
                    // edge: worked out from the picture and this phone's own navigation bar, not guessed.
                    val density = LocalDensity.current
                    val nav = WindowInsets.navigationBars.getBottom(density)
                    val lift by animateDpAsState(
                        with(density) {
                            val rise = screen.height - (pic?.bottom ?: screen.height) - nav - TileTop.toPx()
                            when {
                                rise > 32.dp.toPx() -> Tokens.Space.xs // the picture ends well above: tiles stay low
                                rise < 0f -> 0.dp // no room under the picture: as low as they go
                                else -> rise.toDp()
                            }
                        },
                        label = "tiles",
                    )
                    Row(
                        Modifier.align(Alignment.BottomCenter).fillMaxWidth().background(rowColor)
                            .onSizeChanged { actions = it.height }
                            .navigationBarsPadding().padding(start = Tokens.Space.md, end = Tokens.Space.md, bottom = lift),
                        horizontalArrangement = Arrangement.Center,
                    ) {
                        // Four equal buttons; on a wide screen they stay a hand's width, centered.
                        Row(Modifier.widthIn(max = 560.dp), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                        ChromeAction(Icons.Outlined.Share, "Share") { sheet = "share" }
                        ChromeAction(if (fav) Icons.Filled.Favorite else Icons.Outlined.FavoriteBorder, "Favorite") {
                            val uid = current.uid
                            favorites[uid] = !fav // optimistic; the core updates its local copy before the server answers
                            scope.launch {
                                try {
                                    g.core.setFavorite(uid, !fav)
                                } catch (e: FfiException) {
                                    g.session.check(e)
                                    favorites[uid] = fav
                                    message = e.plain()
                                }
                            }
                        }
                        ChromeAction(Icons.Outlined.LibraryAdd, "Add to album") { sheet = "album" }
                        ChromeAction(Icons.Outlined.Info, "Info") { sheet = "info" }
                        }
                    }
                }
            }
        }

        message?.let {
            LaunchedEffect(it) { delay(3000); message = null }
            Text(
                it, color = Color.White,
                modifier = Modifier.align(Alignment.Center).background(Color.Black.copy(alpha = 0.75f), MaterialTheme.shapes.medium).padding(Tokens.Space.md),
            )
        }

        val item = current
        if (item != null) when (sheet) {
            "info" -> ModalBottomSheet(onDismissRequest = { sheet = null }) { InfoPanel(item) }
            "share" -> ShareSheet(uids = listOf(item.uid), albumId = null, single = item, onDismiss = { sheet = null })
            "album" -> AddToAlbumSheet(uids = listOf(item.uid), onDismiss = { sheet = null }, onDone = { message = it; sheet = null })
        }
    }
}

/** A tile's top above the bottom of its touch area: the 40 dp tile plus 4 dp under it. */
private val TileTop = 44.dp

/**
 * One of the viewer's actions: a faint tile so it reads as a button, plainly lit while pressed.
 * Fixed sizes (a 40 dp tile at the top of a 44 dp touch area) so [TileTop] holds, the row starts
 * right at the tiles' tops, and it can set them exactly on a picture's edge.
 */
@Composable
private fun RowScope.ChromeAction(icon: ImageVector, label: String, onClick: () -> Unit) {
    val press = remember { MutableInteractionSource() }
    val pressed by press.collectIsPressedAsState()
    Box(
        Modifier.weight(1f).height(TileTop).clickable(interactionSource = press, indication = null, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.TopCenter,
    ) {
        Column(
            Modifier.fillMaxWidth().height(40.dp)
                .background(Color.White.copy(alpha = if (pressed) 0.24f else 0.08f), MaterialTheme.shapes.medium),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center,
        ) {
            Icon(icon, null, Modifier.size(20.dp), tint = Color.White)
            Text(label, color = Color.White, style = MaterialTheme.typography.labelSmall.copy(lineHeight = 14.sp), maxLines = 1)
        }
    }
}

@Composable
private fun PhotoPage(
    item: MediaItem,
    server: String,
    thumbPx: Int,
    quality: String,
    isCurrent: Boolean,
    onTap: () -> Unit,
    onZoomed: (Boolean) -> Unit,
) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val zoom = rememberZoomableState(zoomSpec = ZoomSpec(maxZoomFactor = 6f))
    val image = rememberZoomableImageState(zoom)
    if (isCurrent) {
        LaunchedEffect(zoom) { snapshotFlow { (zoom.zoomFraction ?: 0f) > 0.01f }.collect(onZoomed) }
    }
    val model = remember(item.uid, quality) {
        ImageRequest.Builder(ctx)
            .data(if (quality == "original") originalUrl(server, item.uid) else previewUrl(server, item.uid, quality))
            .build()
    }
    Box(Modifier.fillMaxSize()) {
        // The grid thumbnail shows at once (no loading wall) until the full image is on screen.
        if (!image.isImageDisplayed) {
            AsyncImage(thumbRequest(ctx, server, item, thumbPx), null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
        }
        ZoomableAsyncImage(
            model = model,
            contentDescription = describe(item),
            state = image,
            imageLoader = g.viewerLoader,
            modifier = Modifier.fillMaxSize(),
            onClick = { onTap() },
        )
    }
}

/** What the player shows when a video won't play, in plain words. */
val VideoProblem = ErrorMessageProvider<PlaybackException> { e ->
    android.util.Pair.create(
        0,
        if (e.errorCode in 2000..2999) "This video can't play right now: your PC can't be reached."
        else "This video can't play on this phone.",
    )
}

/** Full-quality video, streamed from the original with the device token (Range requests for seeking). */
@Composable
private fun VideoPage(item: MediaItem, server: String, thumbPx: Int, isCurrent: Boolean, token: String?, actions: Int, onChrome: (Boolean) -> Unit) {
    val ctx = LocalContext.current
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        AsyncImage(thumbRequest(ctx, server, item, thumbPx), null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
        if (!isCurrent) {
            Icon(Icons.Filled.PlayCircle, "Video", Modifier.size(64.dp), tint = Color.White)
            return@Box
        }
        val player = remember(item.uid) {
            val http = DefaultHttpDataSource.Factory()
                .setDefaultRequestProperties(token?.let { mapOf("Authorization" to "Bearer $it") } ?: emptyMap())
            ExoPlayer.Builder(ctx).setMediaSourceFactory(DefaultMediaSourceFactory(http)).build().apply {
                setMediaItem(ExoItem.fromUri(originalUrl(server, item.uid)))
                prepare()
                playWhenReady = true
            }
        }
        DisposableEffect(player) { onDispose { player.release() } }
        // Centered like its thumbnail; only the time bar is lifted, onto the viewer's action row.
        VideoSurface(player, rowHeight = actions, description = describe(item), onControls = onChrome)
    }
}

@Composable
private fun InfoPanel(item: MediaItem) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val info by produceState<Result<ItemInfo>?>(null, item.uid) {
        value = runCatching { g.core.itemInfo(item.uid) }.onFailure { g.session.check(it) }
    }
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = Tokens.Space.xl)) {
        val i = info?.getOrNull()
        InfoRow("Taken", formatTaken(item.takenAt, item.tz, FormatStyle.FULL) + (i?.dateSource?.let { "\nDate from $it" } ?: ""))
        InfoRow("File", i?.name ?: item.path.substringAfterLast('/'))
        InfoRow("Size", "${formatBytes(item.size.toLong())} · ${item.width} × ${item.height}" + (item.durationMs?.let { " · ${formatDuration(it.toLong())}" } ?: ""))
        i?.camera?.let { InfoRow("Camera", it) }
        val lat = i?.lat
        val lon = i?.lon
        if (lat != null && lon != null) {
            ListItem(
                overlineContent = { Text("Place") },
                headlineContent = { Text(String.format(java.util.Locale.ROOT, "%.5f, %.5f", lat, lon)) },
                trailingContent = {
                    TextButton(onClick = { runCatching { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("geo:$lat,$lon?q=$lat,$lon"))) } }) {
                        Text("Open map")
                    }
                },
            )
        }
        InfoRow("Folder", (i?.libraryName?.let { "$it / " } ?: "") + item.path.substringBeforeLast('/', ""))
        i?.originDeviceName?.let { InfoRow("Backed up from", it) }
        val albums = i?.albumIds?.size ?: 0
        if (albums > 0) InfoRow("Albums", if (albums == 1) "In 1 album" else "In $albums albums")
        when {
            info == null -> Box(Modifier.fillMaxWidth().padding(Tokens.Space.lg), Alignment.Center) { CircularProgressIndicator() }
            info?.isFailure == true -> Text(
                "More details need a connection to your PC. " + (info?.exceptionOrNull()?.plain() ?: ""),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(Tokens.Space.lg),
            )
        }
    }
}

@Composable
private fun InfoRow(label: String, value: String) {
    ListItem(overlineContent = { Text(label) }, headlineContent = { Text(value) })
}
