package io.github.rockenrooster.cloudform.ui.gallery

import android.content.Context
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.VolumeOff
import androidx.compose.material.icons.automirrored.filled.VolumeUp
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.media3.common.MediaItem as ExoItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.PlayerView
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import io.github.rockenrooster.cloudform.core.MediaItem
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.describe
import io.github.rockenrooster.cloudform.ui.formatDay
import io.github.rockenrooster.cloudform.ui.isUnmetered
import io.github.rockenrooster.cloudform.ui.originalUrl
import io.github.rockenrooster.cloudform.ui.previewUrl
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.ui.thumbRequest
import kotlin.math.roundToInt
import kotlinx.coroutines.android.awaitFrame
import kotlinx.coroutines.launch

/** How long a photo shows before the next one. */
private const val PHOTO_MS = 5_000

/**
 * Memories full screen, story style: a bar per photo or video at the top fills while it shows, then
 * the next one comes (a video plays to its end). Tap the right side for the next, the left side for
 * the one before; hold to pause; swipe sideways for another year; swipe down or Back to close.
 */
@Composable
fun MemoryViewer(memories: List<Memory>, start: Int, server: String, onClose: () -> Unit) {
    val scope = rememberCoroutineScope()
    val pager = rememberPagerState(initialPage = start.coerceIn(0, (memories.size - 1).coerceAtLeast(0))) { memories.size }
    var held by remember { mutableStateOf(false) }
    var resumed by remember { mutableStateOf(true) }
    var muted by remember { mutableStateOf(true) }
    val dragY = remember { Animatable(0f) }
    LifecycleResumeEffect(Unit) {
        resumed = true
        onPauseOrDispose { resumed = false } // the app left the screen: everything waits
    }
    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        // Full screen while it plays: the system bars step aside (a swipe from the edge shows them).
        val view = LocalView.current
        DisposableEffect(view) {
            val bars = (view.parent as? DialogWindowProvider)?.window?.let { WindowCompat.getInsetsController(it, view) }
            bars?.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            bars?.hide(WindowInsetsCompat.Type.systemBars())
            onDispose { bars?.show(WindowInsetsCompat.Type.systemBars()) }
        }
        Box(
            Modifier.fillMaxSize()
                .drawBehind { drawRect(Color.Black.copy(alpha = (1f - dragY.value / size.height * 1.5f).coerceIn(0f, 1f))) }
                .pointerInput(Unit) {
                    // Pull down to close; a short pull springs back.
                    detectVerticalDragGestures(
                        onDragEnd = { if (dragY.value > size.height * 0.2f) onClose() else scope.launch { dragY.animateTo(0f) } },
                        onDragCancel = { scope.launch { dragY.animateTo(0f) } },
                    ) { change, dy ->
                        change.consume()
                        scope.launch { dragY.snapTo((dragY.value + dy).coerceAtLeast(0f)) }
                    }
                }
                .offset { IntOffset(0, dragY.value.roundToInt()) },
        ) {
            HorizontalPager(pager, modifier = Modifier.fillMaxSize()) { page ->
                MemoryStory(
                    memories[page], server,
                    active = page == pager.currentPage && !pager.isScrollInProgress,
                    held = held,
                    waiting = !resumed || dragY.value > 0f,
                    muted = muted,
                    onHold = { held = it },
                    onSound = { muted = !muted },
                    onEnd = { if (page < memories.lastIndex) scope.launch { pager.animateScrollToPage(page + 1) } else onClose() },
                    onStart = { if (page > 0) scope.launch { pager.animateScrollToPage(page - 1) } },
                    onClose = onClose,
                )
            }
        }
    }
}

/** One year's memory: its items one at a time, with the bars and the title on top. */
@Composable
private fun MemoryStory(
    m: Memory,
    server: String,
    active: Boolean,
    held: Boolean,
    waiting: Boolean,
    muted: Boolean,
    onHold: (Boolean) -> Unit,
    onSound: () -> Unit,
    onEnd: () -> Unit,
    onStart: () -> Unit,
    onClose: () -> Unit,
) {
    val ctx = LocalContext.current
    val g = ctx.graph
    var index by remember { mutableIntStateOf(0) }
    LaunchedEffect(active) { if (!active) index = 0 } // another year came up: this one starts over next time
    val item = m.items[index.coerceIn(0, m.items.lastIndex)]
    val progress = remember(index) { Animatable(0f) }
    val end by rememberUpdatedState(onEnd)
    val start by rememberUpdatedState(onStart)
    fun next() = if (index < m.items.lastIndex) index++ else end()
    fun previous() = if (index > 0) index-- else start()
    val running = active && !held && !waiting

    // A photo's bar fills over five seconds (after a pause, from where it stopped), then the next comes.
    if (!item.isVideo) {
        LaunchedEffect(index, running) {
            if (!running) return@LaunchedEffect
            progress.animateTo(1f, tween(((1f - progress.value) * PHOTO_MS).roundToInt(), easing = LinearEasing))
            next()
        }
    }
    // The next photo loads while this one shows.
    LaunchedEffect(index, active) {
        if (active) m.items.getOrNull(index + 1)?.takeIf { !it.isVideo }?.let { g.viewerLoader.enqueue(storyRequest(ctx, server, it)) }
    }

    Box(
        Modifier.fillMaxSize().pointerInput(m) {
            detectTapGestures(
                onPress = {
                    onHold(true)
                    tryAwaitRelease()
                    onHold(false)
                },
                onLongPress = { }, // a hold only pauses: letting go mustn't count as a tap
                onTap = { pos -> if (pos.x < size.width / 3f) previous() else next() },
            )
        },
    ) {
        Crossfade(targetState = index, animationSpec = tween(250), label = "memory") { i ->
            val shown = m.items[i.coerceIn(0, m.items.lastIndex)]
            if (shown.isVideo) {
                MemoryVideo(shown, server, running = running && i == index, muted = muted, progress = progress.takeIf { i == index }, onEnded = ::next)
            } else {
                MemoryPhoto(shown, server, zoom = { if (i == index) progress.value else 0f })
            }
        }
        // The bars and the title; held down, they step aside (only after a moment, so taps don't flicker them).
        val chrome by animateFloatAsState(if (held) 0f else 1f, if (held) tween(200, delayMillis = 200) else tween(150), label = "chrome")
        Column(
            Modifier.fillMaxWidth().alpha(chrome)
                .background(Brush.verticalGradient(listOf(Color.Black.copy(alpha = 0.6f), Color.Transparent)))
                .windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
                .padding(horizontal = Tokens.Space.md, vertical = Tokens.Space.md),
        ) {
            Bars(m.items.size, index) { progress.value }
            Row(Modifier.padding(top = Tokens.Space.sm), verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(m.title, color = Color.White, style = MaterialTheme.typography.titleMedium)
                    Text(formatDay(item.takenAt, item.tz), color = Color.White.copy(alpha = 0.8f), style = MaterialTheme.typography.bodySmall)
                }
                if (item.isVideo) {
                    IconButton(onClick = onSound) {
                        Icon(
                            if (muted) Icons.AutoMirrored.Filled.VolumeOff else Icons.AutoMirrored.Filled.VolumeUp,
                            if (muted) "Turn sound on" else "Turn sound off",
                            tint = Color.White,
                        )
                    }
                }
                IconButton(onClick = onClose) { Icon(Icons.Filled.Close, "Close", tint = Color.White) }
            }
        }
    }
}

/** A bar per item: the ones seen are full, this one fills as it plays, the rest wait. */
@Composable
private fun Bars(count: Int, index: Int, progress: () -> Float) {
    Row(Modifier.fillMaxWidth().height(3.dp), horizontalArrangement = Arrangement.spacedBy(3.dp)) {
        repeat(count) { i ->
            Box(
                Modifier.weight(1f).fillMaxHeight().clip(RoundedCornerShape(50))
                    .background(Color.White.copy(alpha = 0.35f))
                    .drawBehind {
                        val f = when {
                            i < index -> 1f
                            i > index -> 0f
                            else -> progress()
                        }
                        drawRect(Color.White, size = Size(size.width * f, size.height))
                    },
            )
        }
    }
}

/** A photo, fitted, over a blurred and dimmed copy of itself; it drifts closer while it shows. */
@Composable
private fun MemoryPhoto(item: MediaItem, server: String, zoom: () -> Float) {
    val ctx = LocalContext.current
    val g = ctx.graph
    Box(Modifier.fillMaxSize()) {
        Backdrop(item, server)
        val drift = Modifier.fillMaxSize().graphicsLayer {
            val s = 1f + 0.06f * zoom()
            scaleX = s
            scaleY = s
        }
        // The grid's thumbnail at once (memory cache), the sharp one over it when it lands.
        AsyncImage(thumbRequest(ctx, server, item, 384), null, contentScale = ContentScale.Fit, modifier = drift)
        AsyncImage(storyRequest(ctx, server, item), describe(item), contentScale = ContentScale.Fit, imageLoader = g.viewerLoader, modifier = drift)
    }
}

/** Behind a photo or video: the same picture, blurred and dimmed, so the frame is never bare bars. */
@Composable
private fun Backdrop(item: MediaItem, server: String) {
    val ctx = LocalContext.current
    AsyncImage(thumbRequest(ctx, server, item, 256), null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize().blur(48.dp))
    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.5f)))
}

/** A video, played from the PC (sound off until asked); its bar follows the playback, and its end moves on. */
@Composable
private fun MemoryVideo(item: MediaItem, server: String, running: Boolean, muted: Boolean, progress: Animatable<Float, *>?, onEnded: () -> Unit) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val ended by rememberUpdatedState(onEnded)
    val player = remember(item.uid) {
        val http = DefaultHttpDataSource.Factory()
            .setDefaultRequestProperties(g.session.token?.let { mapOf("Authorization" to "Bearer $it") } ?: emptyMap())
        ExoPlayer.Builder(ctx).setMediaSourceFactory(DefaultMediaSourceFactory(http)).build().apply {
            setMediaItem(ExoItem.fromUri(originalUrl(server, item.uid)))
            prepare()
        }
    }
    DisposableEffect(player) {
        val listener = object : Player.Listener {
            override fun onPlaybackStateChanged(state: Int) {
                if (state == Player.STATE_ENDED) ended()
            }

            override fun onPlayerError(error: PlaybackException) = ended() // can't play (PC away): skip it
        }
        player.addListener(listener)
        onDispose {
            player.removeListener(listener)
            player.release()
        }
    }
    LaunchedEffect(running) { player.playWhenReady = running }
    LaunchedEffect(muted) { player.volume = if (muted) 0f else 1f }
    if (progress != null) {
        LaunchedEffect(player) {
            while (true) {
                val d = player.duration
                if (d > 0) progress.snapTo((player.currentPosition.toFloat() / d).coerceIn(0f, 1f))
                awaitFrame()
            }
        }
    }
    Box(Modifier.fillMaxSize()) {
        Backdrop(item, server)
        AsyncImage(thumbRequest(ctx, server, item, 384), null, contentScale = ContentScale.Fit, modifier = Modifier.fillMaxSize())
        AndroidView(
            factory = { c ->
                PlayerView(c).apply {
                    useController = false
                    resizeMode = AspectRatioFrameLayout.RESIZE_MODE_FIT
                    setShutterBackgroundColor(android.graphics.Color.TRANSPARENT) // the thumbnail shows until the first frame
                    this.player = player
                    contentDescription = describe(item)
                }
            },
            modifier = Modifier.fillMaxSize(),
        )
    }
}

/** Sharp enough for a phone screen without waiting on an original: 2160 px on Wi-Fi, the mobile setting otherwise. */
private fun storyRequest(ctx: Context, server: String, item: MediaItem): ImageRequest {
    val q = if (isUnmetered(ctx)) "2160" else ctx.graph.settings.qualityMobile.takeIf { it != "original" } ?: "2160"
    return ImageRequest.Builder(ctx).data(previewUrl(server, item.uid, q)).build()
}
