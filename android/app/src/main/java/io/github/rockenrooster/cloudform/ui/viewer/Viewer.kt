@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class) // the bars' stable insets

package io.github.rockenrooster.cloudform.ui.viewer

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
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
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsIgnoringVisibility
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsIgnoringVisibility
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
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
import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.ui.ListItem
import io.github.rockenrooster.cloudform.ui.ActionLabel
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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.media3.common.ErrorMessageProvider
import androidx.media3.common.PlaybackException
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.ItemInfo
import io.github.rockenrooster.cloudform.core.MediaItem
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.albums.AddToAlbumSheet
import io.github.rockenrooster.cloudform.text.dayTitle
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.LocalSnack
import io.github.rockenrooster.cloudform.core.Album
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.material.icons.outlined.Event
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material.icons.outlined.PhoneAndroid
import androidx.compose.material.icons.outlined.PhotoAlbum
import androidx.compose.material.icons.outlined.PhotoCamera
import androidx.compose.material.icons.outlined.Place
import androidx.compose.material.icons.outlined.Videocam
import androidx.compose.material3.AssistChip
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import io.github.rockenrooster.cloudform.ui.describe
import io.github.rockenrooster.cloudform.text.formatBytes
import io.github.rockenrooster.cloudform.text.formatDuration
import io.github.rockenrooster.cloudform.text.formatTaken
import io.github.rockenrooster.cloudform.text.formatTime
import io.github.rockenrooster.cloudform.ui.gallery.rememberPhoneDelete
import io.github.rockenrooster.cloudform.isUnmetered
import io.github.rockenrooster.cloudform.ui.originalUrl
import io.github.rockenrooster.cloudform.ui.previewUrl
import io.github.rockenrooster.cloudform.ui.share.ShareSheet
import io.github.rockenrooster.cloudform.text.takenLocal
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
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import io.github.rockenrooster.cloudform.data.PcFile
import androidx.compose.runtime.collectAsState
import io.github.rockenrooster.cloudform.ui.Routes
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.material.icons.outlined.Rotate90DegreesCw
import androidx.compose.runtime.snapshots.Snapshot
import coil3.imageLoader
import io.github.rockenrooster.cloudform.ui.turnable
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlin.math.abs
import kotlin.math.sin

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
    var tiles by remember { mutableIntStateOf(0) } // the tiles' own height (they grow with the font)
    var zoomed by remember { mutableStateOf(false) }
    var sheet by rememberSaveable { mutableStateOf<Sheet?>(null) }
    var menu by remember { mutableStateOf(false) } // the ⋮ menu is open
    val save = rememberPhoneSave()
    FreeRotationOnClose()
    val tv by g.casting.tv.collectAsState() // casting: the TV shows what's open here
    val favorites = remember { mutableStateMapOf<String, Boolean>() }
    val snack = LocalSnack.current
    val nav = LocalNav.current
    val haptics = LocalHapticFeedback.current
    val deletePhotos = rememberPhoneDelete(onDone = { viewer.dismiss() })
    // Turning (accounts that may edit photos): a tap turns the picture at once, taps in a row add up,
    // and the PC is asked once they stop, for the total. Its answer (the turned file's new picture)
    // then takes over, fetched first so nothing flashes. Sent from the app's own scope, so closing
    // the viewer right after a tap still turns the file.
    val turned = remember { mutableStateMapOf<String, MediaItem>() } // as the PC gave them back
    val turns = remember { mutableStateMapOf<String, Int>() } // quarter turns shown on top of the picture as loaded
    val queued = remember { mutableMapOf<String, Int>() } // quarter turns not sent yet
    val sending = remember { mutableSetOf<String>() }
    val timers = remember { mutableMapOf<String, Job>() }
    val gone = remember { booleanArrayOf(false) }
    fun live(item: MediaItem?) = item?.let { turned[it.uid] ?: it }

    /** Fetches a turned item's pictures (its thumbnail and what the viewer shows), so they're ready. */
    suspend fun preload(it: MediaItem) {
        runCatching {
            ctx.imageLoader.execute(thumbRequest(ctx, server, it, request.thumbPx))
            if (!it.isVideo) {
                val url = if (quality == "original") originalUrl(server, it.uid, it.thumbV) else previewUrl(server, it.uid, quality, it.thumbV)
                g.viewerLoader.execute(ImageRequest.Builder(ctx).data(url).build())
            }
        }
    }

    suspend fun send(uid: String) {
        if (uid in sending) return
        val q = (queued.remove(uid) ?: 0).mod(4)
        if (q == 0) {
            turns.remove(uid) // whole turns: the same picture
            return
        }
        sending += uid
        try {
            val now = g.core.rotate(uid, q * 90)
            preload(now)
            Snapshot.withMutableSnapshot {
                turned[uid] = now
                turns[uid] = (turns[uid] ?: 0) - q
            }
            if (gone[0]) g.listingChanged.value++
        } catch (e: FfiException) {
            g.session.check(e)
            if (e is FfiException.Server && e.status.toInt() == 403) g.settings.canEditPhotos = false
            queued.remove(uid)
            turns.remove(uid)
            snack.show(e.plain())
        } finally {
            sending -= uid
        }
        // Taps while it was on its way, or whole turns to tidy away.
        if (queued.containsKey(uid) || (turns[uid] ?: 0) != 0) send(uid)
    }

    fun rotate(item: MediaItem) {
        val uid = item.uid
        turns[uid] = (turns[uid] ?: 0) + 1
        queued[uid] = (queued[uid] ?: 0) + 1
        haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
        timers[uid]?.cancel()
        timers[uid] = scope.launch {
            delay(900)
            g.scope.launch(Dispatchers.Main) { send(uid) }
        }
    }

    // Hearts changed here show in Favorites (and every grid) once the viewer closes, not under the
    // finger while paging: the grids reload then. So do turned photos; turns still waiting go now.
    DisposableEffect(Unit) {
        onDispose {
            gone[0] = true
            timers.values.forEach { it.cancel() }
            queued.keys.toList().forEach { uid -> g.scope.launch(Dispatchers.Main) { send(uid) } }
            if (favorites.isNotEmpty() || turned.isNotEmpty()) g.listingChanged.value++
        }
    }
    val settled by remember { derivedStateOf { progress.value == 1f && !closing } }
    val heroVisible by remember { derivedStateOf { progress.value < 1f || closing } }
    val dragging by remember { derivedStateOf { dragY.floatValue != 0f } }

    BoxWithConstraints(Modifier.fillMaxSize()) {
        val screen = Size(constraints.maxWidth.toFloat(), constraints.maxHeight.toFloat())
        val current = live(request.itemAt(pager.currentPage))
        val settledItem = live(request.itemAt(pager.settledPage))
        LaunchedEffect(settledItem?.uid, tv) { if (tv != null) settledItem?.let { g.casting.show(it) } }
        fun dragFraction() = (dragY.floatValue / screen.height).coerceIn(0f, 1f) // a drag up doesn't fade or shrink
        fun contentScale() = (1f - back.floatValue * 0.1f) * (1f - dragFraction() * 0.35f)

        LaunchedEffect(Unit) {
            heroTo = fitRect(current, screen)
            if (progress.value < 1f) progress.animateTo(1f, tween(Tokens.Motion.slow, easing = Emphasized))
        }

        fun close() {
            if (closing) return
            val index = pager.currentPage
            heroTo = fitRect(live(request.itemAt(index)), screen).scaled(contentScale(), dragY.floatValue)
            closing = true
            scope.launch {
                heroFrom = request.reveal(index)
                progress.snapTo(1f)
                progress.animateTo(0f, tween(Tokens.Motion.base, easing = Standard))
                viewer.dismiss()
            }
        }

        ViewerWindow(chrome && !closing)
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
                        // Down closes; up (held back to a third of the finger) opens the photo's details.
                        state = rememberDraggableState { dy ->
                            dragY.floatValue = (dragY.floatValue + if (dragY.floatValue < 0f || (dragY.floatValue == 0f && dy < 0f)) dy / 3 else dy)
                                .coerceAtLeast(-screen.height * 0.08f)
                        },
                        onDragStopped = { velocity ->
                            val y = dragY.floatValue
                            when {
                                y > screen.height * 0.12f || (y > 0f && velocity > 1800f) -> close()
                                y < -screen.height * 0.03f || (y < 0f && velocity < -1200f) -> {
                                    sheet = Sheet.Info
                                    Animatable(y).animateTo(0f, tween(Tokens.Motion.base)) { dragY.floatValue = value }
                                }
                                else -> Animatable(y).animateTo(0f, tween(Tokens.Motion.fast)) { dragY.floatValue = value }
                            }
                        },
                    ),
            ) { page ->
                val item = live(request.itemAt(page))
                val isCurrent = page == pager.settledPage
                when {
                    item == null -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator(color = Color.White) }
                    else -> TurnBox(item, turns[item.uid] ?: 0, screen) {
                        if (item.isVideo) VideoPage(item, server, request.thumbPx, isCurrent, actions, chrome, menu, tv, onChrome = { chrome = it })
                        else PhotoPage(item, server, request.thumbPx, quality, isCurrent, onTap = { chrome = !chrome }, onZoomed = { zoomed = it })
                    }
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

        // Each bar brings its own slide (see barEnter): the header up, the buttons down.
        AnimatedVisibility(visible = chrome && settled && !dragging, enter = EnterTransition.None, exit = ExitTransition.None) {
            Box(Modifier.fillMaxSize()) {
                // Where black shows above or below the picture, the bars are solid black: part of that band,
                // never a see-through strip across the picture's edge. Over a picture that reaches the
                // screen's edge they stay see-through.
                val pic = current?.let { fitRect(it, screen) }
                val headerColor by animateColorAsState(
                    if (pic != null && pic.top >= 1f) Color.Black else Color.Black.copy(alpha = 0.45f),
                    label = "header",
                )
                ViewerHeader(
                    title = current?.let { dayTitle(takenLocal(it.takenAt, it.tz).toLocalDate()) }.orEmpty(),
                    subtitle = current?.let { listOf(formatTime(it.takenAt, it.tz), it.path.substringAfterLast('/')).filter(String::isNotEmpty).joinToString(" · ") },
                    color = headerColor,
                    onClose = ::close,
                    modifier = Modifier.animateEnterExit(barEnter(top = true), barExit(top = true)),
                ) {
                    CastButton()
                    RotateButton()
                    ViewerMenu(menu, { menu = it }) {
                        current?.let { item ->
                            val name = item.path.substringAfterLast('/').ifEmpty { item.uid }
                            SaveItems(PcFile(originalUrl(server, item.uid, item.thumbV), name, item.mime), save) { menu = false }
                            // Away from Share and Favorite, below a line and its own confirmation: only for
                            // what this phone backed up.
                            if (item.originDevice != null && item.originDevice == g.settings.deviceId) {
                                HorizontalDivider()
                                DropdownMenuItem(
                                    text = { Text("Delete", color = MaterialTheme.colorScheme.error) },
                                    leadingIcon = { Icon(Icons.Outlined.Delete, null, tint = MaterialTheme.colorScheme.error) },
                                    onClick = { menu = false; deletePhotos(listOf(item.uid)) },
                                )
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
                    val nav = WindowInsets.navigationBarsIgnoringVisibility.getBottom(density)
                    val lift by animateDpAsState(
                        with(density) {
                            val gap = Tokens.Space.xs.toPx() // under the tiles, always
                            val rise = screen.height - (pic?.bottom ?: screen.height) - nav - tiles - gap
                            when {
                                tiles == 0 -> Tokens.Space.xs // not measured yet
                                rise > 32.dp.toPx() -> Tokens.Space.xs // the picture ends well above: tiles stay low
                                rise < 0f -> Tokens.Space.xs // no room under the picture: as low as they go
                                else -> (rise + gap).toDp()
                            }
                        },
                        label = "tiles",
                    )
                    Row(
                        Modifier.align(Alignment.BottomCenter).animateEnterExit(barEnter(top = false), barExit(top = false))
                            .fillMaxWidth().background(rowColor)
                            .onSizeChanged { actions = it.height }
                            .windowInsetsPadding(WindowInsets.navigationBarsIgnoringVisibility)
                            .padding(start = Tokens.Space.md, end = Tokens.Space.md, bottom = lift),
                        horizontalArrangement = Arrangement.Center,
                    ) {
                        // Four equal buttons; on a wide screen they stay a hand's width, centered.
                        Row(
                            Modifier.widthIn(max = 560.dp).height(IntrinsicSize.Min).onSizeChanged { tiles = it.height },
                            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm),
                        ) {
                        ChromeAction(Icons.Outlined.Share, "Share") { sheet = Sheet.Share }
                        ChromeAction(if (fav) Icons.Filled.Favorite else Icons.Outlined.FavoriteBorder, "Favorite", on = fav) {
                            val uid = current.uid
                            favorites[uid] = !fav // optimistic; the core updates its local copy before the server answers
                            haptics.performHapticFeedback(if (fav) HapticFeedbackType.ToggleOff else HapticFeedbackType.ToggleOn)
                            scope.launch {
                                try {
                                    g.core.setFavorite(uid, !fav)
                                } catch (e: FfiException) {
                                    g.session.check(e)
                                    favorites[uid] = fav
                                    snack.show(e.plain())
                                }
                            }
                        }
                        ChromeAction(Icons.Outlined.LibraryAdd, "Add to album") { sheet = Sheet.Album }
                        // A quarter turn clockwise per tap, for accounts that may edit photos.
                        if (g.settings.canEditPhotos && turnable(current)) {
                            ChromeAction(Icons.Outlined.Rotate90DegreesCw, "Rotate") { rotate(current) }
                        }
                        ChromeAction(Icons.Outlined.Info, "Info") { sheet = Sheet.Info }
                        }
                    }
                }
            }
        }

        val item = current
        if (item != null) when (sheet) {
            Sheet.Info -> ModalBottomSheet(onDismissRequest = { sheet = null }) {
                InfoPanel(item) { route ->
                    sheet = null
                    viewer.dismiss()
                    nav.navigate(route)
                }
            }
            Sheet.Share -> ShareSheet(uids = listOf(item.uid), albumId = null, single = item, onDismiss = { sheet = null })
            Sheet.Album -> AddToAlbumSheet(uids = listOf(item.uid), onDismiss = { sheet = null }) { done, albumId ->
                sheet = null
                if (albumId != null) snack.show(done, "View") { viewer.dismiss(); nav.navigate(Routes.album(albumId)) } else snack.show(done)
            }
            null -> Unit
        }
    }
}

/**
 * A page shown [turn] quarter turns clockwise on top of its picture (while the PC turns the file
 * itself), fitted to the screen. Turning on animates; the PC's turned picture takes over at once.
 */
@Composable
private fun TurnBox(item: MediaItem, turn: Int, screen: Size, content: @Composable () -> Unit) {
    val angle = remember(item.uid) { Animatable(turn * 90f) }
    LaunchedEffect(turn) {
        val to = turn * 90f
        if (to > angle.targetValue) angle.animateTo(to, tween(Tokens.Motion.base, easing = Standard)) else angle.snapTo(to)
    }
    // On its side, the picture fits the screen by its other sides.
    val fit = fitRect(item, screen)
    val sideways = min(screen.width / fit.height, screen.height / fit.width)
    Box(
        Modifier.fillMaxSize().graphicsLayer {
            val a = angle.value
            if (a != 0f) {
                rotationZ = a
                val s = 1f + (sideways - 1f) * abs(sin(Math.toRadians(a.toDouble())).toFloat())
                scaleX = s
                scaleY = s
            }
        },
    ) { content() }
}

/** The sheets over the photo viewer. */
private enum class Sheet { Info, Share, Album }

/** A viewer's bars come and go like a video's own controls, at their pace: the top one up, the bottom one down. */
private const val BAR_MS = 250

fun barEnter(top: Boolean) = slideInVertically(tween(BAR_MS)) { if (top) -it else it } + fadeIn(tween(BAR_MS))

fun barExit(top: Boolean) = slideOutVertically(tween(BAR_MS)) { if (top) -it else it } + fadeOut(tween(BAR_MS))

/**
 * The top of every full-screen viewer (photos, a folder's files, the Trash): back, what it is, and
 * actions on the right. [color] is the bar's ground (see-through over a picture, solid over black).
 */
@Composable
fun ViewerHeader(
    title: String,
    subtitle: String?,
    onClose: () -> Unit,
    color: Color = Color.Black.copy(alpha = 0.45f),
    modifier: Modifier = Modifier,
    actions: @Composable RowScope.() -> Unit = {},
) {
    Row(
        modifier.fillMaxWidth().background(color).windowInsetsPadding(WindowInsets.statusBarsIgnoringVisibility)
            .padding(horizontal = Tokens.Space.xs, vertical = Tokens.Space.xs),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(onClick = onClose) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Close", tint = Color.White) }
        Column(Modifier.weight(1f)) {
            Text(title, color = Color.White, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (!subtitle.isNullOrEmpty()) {
                Text(subtitle, color = Color.White.copy(alpha = 0.7f), style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        actions()
    }
}

/**
 * The row of action tiles at the foot of a viewer. [color] is its ground; [onHeight] reports its
 * height (a video's time bar sits on it).
 */
@Composable
fun ViewerActions(color: Color, modifier: Modifier = Modifier, onHeight: (Int) -> Unit = {}, content: @Composable RowScope.() -> Unit) {
    Row(
        modifier.fillMaxWidth().background(color).onSizeChanged { onHeight(it.height) }
            .windowInsetsPadding(WindowInsets.navigationBarsIgnoringVisibility)
            .padding(start = Tokens.Space.md, end = Tokens.Space.md, bottom = Tokens.Space.xs),
        horizontalArrangement = Arrangement.Center,
    ) {
        Row(
            Modifier.widthIn(max = 560.dp).height(IntrinsicSize.Min),
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm),
            content = content,
        )
    }
}

/**
 * One of a viewer's actions: a faint tile so it reads as a button, plainly lit while pressed. At
 * least 48 dp, taller with a bigger font; its row (IntrinsicSize.Min) keeps them all one height,
 * and the photo viewer measures it to set the tiles on a picture's edge.
 */
@Composable
fun RowScope.ChromeAction(icon: ImageVector, label: String, enabled: Boolean = true, on: Boolean? = null, onClick: () -> Unit) {
    val press = remember { MutableInteractionSource() }
    val pressed by press.collectIsPressedAsState()
    val ink = if (enabled) Color.White else Color.White.copy(alpha = 0.4f)
    Column(
        Modifier.weight(1f).fillMaxHeight().heightIn(min = 48.dp)
            .background(Color.White.copy(alpha = if (pressed) 0.24f else 0.08f), MaterialTheme.shapes.medium)
            .clickable(interactionSource = press, indication = null, enabled = enabled, role = if (on != null) Role.Switch else Role.Button, onClick = onClick)
            // A toggle (the heart) says whether it's on.
            .then(if (on != null) Modifier.semantics { stateDescription = if (on) "On" else "Off" } else Modifier)
            .padding(horizontal = Tokens.Space.xs, vertical = Tokens.Space.xs),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        // A favorite's heart is in the accent colour (the chrome is always dark).
        Icon(icon, null, Modifier.size(20.dp), tint = if (on == true && enabled) Tokens.Dark.accent else ink)
        ActionLabel(label, MaterialTheme.typography.labelSmall, ink)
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
    val model = remember(item.uid, item.thumbV, quality) {
        ImageRequest.Builder(ctx)
            .data(if (quality == "original") originalUrl(server, item.uid, item.thumbV) else previewUrl(server, item.uid, quality, item.thumbV))
            .build()
    }
    ZoomPhoto(model, thumbRequest(ctx, server, item, thumbPx), describe(item), isCurrent, onTap, onZoomed)
}

/**
 * A picture full screen: pinch and double-tap to zoom (up to 6×). [placeholder] (the grid's
 * thumbnail, already in memory) shows at once until the full picture is on screen.
 */
@Composable
fun ZoomPhoto(
    model: Any,
    placeholder: Any?,
    description: String?,
    isCurrent: Boolean = true,
    onTap: () -> Unit = {},
    onZoomed: (Boolean) -> Unit = {},
    onError: () -> Unit = {},
) {
    val g = LocalContext.current.graph
    val zoom = rememberZoomableState(zoomSpec = ZoomSpec(maxZoomFactor = 6f))
    val image = rememberZoomableImageState(zoom)
    if (isCurrent) {
        LaunchedEffect(zoom) { snapshotFlow { (zoom.zoomFraction ?: 0f) > 0.01f }.collect(onZoomed) }
    }
    Box(Modifier.fillMaxSize()) {
        if (!image.isImageDisplayed && placeholder != null) {
            AsyncImage(placeholder, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit, onError = { onError() })
        }
        ZoomableAsyncImage(
            model = model,
            contentDescription = description,
            state = image,
            imageLoader = g.viewerLoader,
            modifier = Modifier.fillMaxSize(),
            onClick = { onTap() },
        )
    }
}

/**
 * A full-screen viewer in a dialog of its own (a folder's files, the Trash) that closes the way the
 * photo viewer does: drag it down and let go. The black ground fades as it goes.
 */
@Composable
fun DismissableViewer(onClose: () -> Unit, dismissEnabled: Boolean = true, content: @Composable BoxScope.() -> Unit) {
    val scope = rememberCoroutineScope()
    val dragY = remember { Animatable(0f) }
    androidx.compose.ui.window.Dialog(
        onDismissRequest = onClose,
        properties = androidx.compose.ui.window.DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        BoxWithConstraints(Modifier.fillMaxSize()) {
            val height = constraints.maxHeight.toFloat().coerceAtLeast(1f)
            Box(Modifier.fillMaxSize().drawBehind { drawRect(Color.Black.copy(alpha = (1f - dragY.value / height * 1.6f).coerceIn(0f, 1f))) })
            Box(
                Modifier.fillMaxSize()
                    .graphicsLayer { translationY = dragY.value; val s = 1f - (dragY.value / height * 0.3f).coerceIn(0f, 0.3f); scaleX = s; scaleY = s }
                    .draggable(
                        orientation = Orientation.Vertical,
                        enabled = dismissEnabled,
                        state = rememberDraggableState { dy -> scope.launch { dragY.snapTo(max(0f, dragY.value + dy)) } },
                        onDragStopped = { v ->
                            if (dragY.value > height * 0.12f || v > 1800f) onClose()
                            else dragY.animateTo(0f, tween(Tokens.Motion.base))
                        },
                    ),
                content = content,
            )
        }
    }
}

/** What the player shows when a video won't play, in plain words. */
val VideoProblem = ErrorMessageProvider<PlaybackException> { e ->
    android.util.Pair.create(
        0,
        if (e.errorCode in 2000..2999) "This video can't play right now: ${Words.current.pc} can't be reached."
        else "This video can't play on this phone.",
    )
}

/** Full-quality video, streamed from the original. */
@Composable
private fun VideoPage(
    item: MediaItem,
    server: String,
    thumbPx: Int,
    isCurrent: Boolean,
    actions: Int,
    chrome: Boolean,
    hold: Boolean,
    tv: String?,
    onChrome: (Boolean) -> Unit,
) {
    val ctx = LocalContext.current
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        AsyncImage(thumbRequest(ctx, server, item, thumbPx), null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
        if (!isCurrent) {
            Icon(Icons.Filled.PlayCircle, "Video", Modifier.size(64.dp), tint = Color.White)
            return@Box
        }
        if (tv != null) {
            TvVideo(tv, actions)
            return@Box
        }
        val player = rememberPcPlayer("${item.uid}:${item.thumbV}", originalUrl(server, item.uid, item.thumbV))
        // Centered like its thumbnail; only the time bar is lifted, onto the viewer's action row.
        VideoSurface(player, rowHeight = actions, description = describe(item), shown = chrome, onShown = onChrome, hold = hold)
    }
}

/** Where a photo's date came from, in plain words (null when it's the camera's own: nothing to say). */
private fun dateSource(source: String?): String? = when (source) {
    "exif", null -> null
    "video" -> "From the video's own record"
    "filename" -> "From the file's name"
    "file" -> "From the file's date: it has no camera date"
    else -> null
}

/**
 * A photo's details: when, what file, which camera, where, which folder (tap to go there), which
 * phone backed it up and which albums it's in (tap one to open it). [onOpen] takes a route.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun InfoPanel(item: MediaItem, onOpen: (String) -> Unit) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val info by produceState<Result<ItemInfo>?>(null, item.uid) {
        value = runCatching { g.core.itemInfo(item.uid) }.onFailure { g.session.check(it) }
    }
    val albumIds = info?.getOrNull()?.albumIds.orEmpty()
    val albums by produceState(emptyList<Album>(), albumIds) {
        if (albumIds.isNotEmpty()) value = runCatching { g.core.albums() }.getOrDefault(emptyList()).filter { it.id in albumIds }
    }
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = Tokens.Space.xl)) {
        val i = info?.getOrNull()
        InfoRow(Icons.Outlined.Event, formatTaken(item.takenAt, item.tz, FormatStyle.FULL), dateSource(i?.dateSource))
        val megapixels = if (!item.isVideo && item.width.toLong() * item.height.toLong() >= 1_000_000) {
            String.format(java.util.Locale.getDefault(), " · %.0f MP", item.width.toDouble() * item.height.toDouble() / 1e6)
        } else ""
        InfoRow(
            if (item.isVideo) Icons.Outlined.Videocam else Icons.Outlined.Image,
            i?.name ?: item.path.substringAfterLast('/'),
            "${formatBytes(item.size.toLong())} · ${item.width} × ${item.height}$megapixels" + (item.durationMs?.let { " · ${formatDuration(it.toLong())}" } ?: ""),
        )
        i?.camera?.let { InfoRow(Icons.Outlined.PhotoCamera, it, null) }
        val lat = i?.lat
        val lon = i?.lon
        if (lat != null && lon != null) {
            InfoRow(Icons.Outlined.Place, String.format(java.util.Locale.ROOT, "%.5f, %.5f", lat, lon), null) {
                TextButton(onClick = { runCatching { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("geo:$lat,$lon?q=$lat,$lon"))) } }) {
                    Text("Open map")
                }
            }
        }
        val dir = item.path.substringBeforeLast('/', "")
        InfoRow(Icons.Outlined.Folder, (i?.libraryName?.let { "$it / " } ?: "") + dir.ifEmpty { "(top folder)" }, null) {
            TextButton(onClick = { onOpen(Routes.folder(item.libraryId, dir)) }) { Text("Show") }
        }
        i?.originDeviceName?.let {
            val here = item.originDevice != null && item.originDevice == g.settings.deviceId
            InfoRow(Icons.Outlined.PhoneAndroid, it, if (here) "Backed up from this phone" else "Backed up from another device")
        }
        if (albums.isEmpty() && albumIds.isNotEmpty()) {
            // Names need the PC; offline, at least how many.
            InfoRow(Icons.Outlined.PhotoAlbum, if (albumIds.size == 1) "In 1 album" else "In ${albumIds.size} albums", null)
        }
        if (albums.isNotEmpty()) {
            Row(Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.sm), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.lg)) {
                Icon(Icons.Outlined.PhotoAlbum, null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = Tokens.Space.sm))
                FlowRow(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                    albums.forEach { a ->
                        AssistChip(onClick = { onOpen(Routes.album(a.id)) }, label = { Text(a.name, maxLines = 1, overflow = TextOverflow.Ellipsis) })
                    }
                }
            }
        }
        when {
            info == null -> Box(Modifier.fillMaxWidth().padding(Tokens.Space.lg), Alignment.Center) { CircularProgressIndicator() }
            info?.isFailure == true -> Text(
                "More details need a connection to ${Words.current.pc}. " + (info?.exceptionOrNull()?.plain() ?: ""),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(Tokens.Space.lg),
            )
        }
    }
}

@Composable
internal fun InfoRow(icon: ImageVector, value: String, detail: String?, action: (@Composable () -> Unit)? = null) {
    ListItem(
        leadingContent = { Icon(icon, null, tint = MaterialTheme.colorScheme.onSurfaceVariant) },
        headlineContent = { Text(value) },
        supportingContent = detail?.let { { Text(it) } },
        trailingContent = action,
    )
}
