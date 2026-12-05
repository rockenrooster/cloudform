@file:kotlin.OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class) // the bars' stable insets

package io.github.rockenrooster.cloudform.ui.viewer

import android.content.Context
import android.os.SystemClock
import android.view.LayoutInflater
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import androidx.annotation.OptIn
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBarsIgnoringVisibility
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.okhttp.OkHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.ui.PlayerView
import io.github.rockenrooster.cloudform.R
import io.github.rockenrooster.cloudform.graph
import kotlinx.coroutines.delay

/** A film's sound: other apps' music pauses while it plays, and it pauses for a call. */
val MovieAudio: AudioAttributes = AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build()

/**
 * A player for a video on the PC, prepared. It streams through the app's HTTP client, which adds the
 * device token (only for an address known to be the PC) and follows a failover; seeking uses Range.
 * A `content:` address plays a video on this phone instead.
 * With [focus] it takes the sound over from other apps while it plays (off for a muted memory);
 * pulling out headphones pauses it.
 */
@OptIn(UnstableApi::class)
fun pcPlayer(ctx: Context, url: String, focus: Boolean = true): ExoPlayer =
    ExoPlayer.Builder(ctx)
        .setMediaSourceFactory(DefaultMediaSourceFactory(DefaultDataSource.Factory(ctx, OkHttpDataSource.Factory(ctx.graph.http))))
        .setAudioAttributes(MovieAudio, focus)
        .setHandleAudioBecomingNoisy(true)
        .build()
        .apply {
            setMediaItem(MediaItem.fromUri(url))
            prepare()
        }

/**
 * A playing [pcPlayer] for [url] while this is on screen (a new one when [key] changes): released
 * with it, and paused when the app leaves the screen, so nothing plays on behind the user's back.
 */
@Composable
fun rememberPcPlayer(key: Any, url: String): ExoPlayer {
    val ctx = LocalContext.current
    val player = remember(key) { pcPlayer(ctx, url).apply { playWhenReady = true } }
    val owner = LocalLifecycleOwner.current
    DisposableEffect(player, owner) {
        val leave = LifecycleEventObserver { _, e -> if (e == Lifecycle.Event.ON_STOP) player.pause() }
        owner.lifecycle.addObserver(leave)
        onDispose {
            owner.lifecycle.removeObserver(leave)
            player.release()
        }
    }
    return player
}

/**
 * The player's own bar behind the time and settings (Media3's exo_bottom_bar_background). A row of
 * buttons right under it takes this color too, so the two read as one panel, not a lighter strip of
 * video between them.
 */
val VideoBarColor = Color(0xB0000000)

/** How long a playing video's controls, and the viewer's bars with them, stay after the last touch. */
private const val CONTROLS_MS = 3000L

/**
 * A video filling its box, centered exactly like its thumbnail: the controls never push the frame
 * around. The shade and the play button cover the whole video; only the time bar and the row under
 * it are lifted, to sit right on top of the row of buttons at the bottom of the screen ([rowHeight]
 * pixels tall, its navigation-bar padding included) or else just above the navigation bar.
 * Drawn as an ordinary view, so it follows drag-to-close.
 *
 * The controls come and go with the viewer's bars: [shown] is both, a tap flips it ([onShown]).
 * Timed here rather than by the player, which hides its bar first and its time line two seconds
 * later: playing, all of it goes at once a few seconds after the last touch; paused, or while
 * [hold] (a menu is open), it stays.
 */
@OptIn(UnstableApi::class)
@Composable
fun VideoSurface(
    player: Player,
    modifier: Modifier = Modifier,
    controls: Boolean = true,
    rowHeight: Int = 0,
    description: String? = null,
    shown: Boolean = true,
    onShown: (Boolean) -> Unit = {},
    hold: Boolean = false,
) {
    val isShown by rememberUpdatedState(shown)
    val setShown by rememberUpdatedState(onShown)
    var playing by remember(player) { mutableStateOf(player.isPlaying) }
    DisposableEffect(player) {
        val l = object : Player.Listener {
            override fun onIsPlayingChanged(isPlaying: Boolean) {
                playing = isPlaying
            }
        }
        player.addListener(l)
        onDispose { player.removeListener(l) }
    }
    val touched = remember { longArrayOf(0) } // uptime of the last touch (scrubbing keeps them up)
    LaunchedEffect(shown, playing, hold) {
        if (!shown || !playing || hold) return@LaunchedEffect
        touched[0] = SystemClock.uptimeMillis()
        while (true) {
            val left = touched[0] + CONTROLS_MS - SystemClock.uptimeMillis()
            if (left <= 0) break
            delay(left)
        }
        setShown(false)
    }
    val density = LocalDensity.current
    val nav = WindowInsets.navigationBarsIgnoringVisibility
    val side = LocalLayoutDirection.current
    val left = nav.getLeft(density, side)
    val right = nav.getRight(density, side)
    val bottom = maxOf(rowHeight, nav.getBottom(density))
    AndroidView(
        factory = { c ->
            (LayoutInflater.from(c).inflate(R.layout.video_player, null) as PlayerView).apply {
                useController = controls
                controllerShowTimeoutMs = 0 // timed above
                controllerHideOnTouch = false // a tap flips [shown] instead, bars and all
                setShowNextButton(false)
                setShowPreviousButton(false)
                setErrorMessageProvider(VideoProblem)
                // The player shows them by itself too: paused, ended, or a problem. (It reports "visible"
                // at every step of its animations, the start of hiding too: only a real change counts.
                // Hiding is always asked from here.)
                var was = View.GONE
                setControllerVisibilityListener(
                    PlayerView.ControllerVisibilityListener { v ->
                        if (v == View.VISIBLE && was != View.VISIBLE) setShown(true)
                        was = v
                    },
                )
                if (controls) setOnClickListener { setShown(!isShown) }
                contentDescription = description
                tag = barBox()
            }
        },
        update = { v ->
            v.player = player
            if (shown) v.showController() else v.hideController()
            (v.tag as? View)?.let { box ->
                val lp = box.layoutParams as ViewGroup.MarginLayoutParams
                if (lp.leftMargin != left || lp.rightMargin != right || lp.bottomMargin != bottom) {
                    lp.setMargins(left, 0, right, bottom)
                    box.layoutParams = lp
                }
            }
        },
        modifier = modifier.fillMaxSize().pointerInput(Unit) {
            awaitPointerEventScope {
                while (true) {
                    awaitPointerEvent(PointerEventPass.Initial)
                    touched[0] = SystemClock.uptimeMillis()
                }
            }
        },
    )
}

/**
 * Moves the player's time bar and the rows under it into a box of their own, which [VideoSurface]
 * lifts. The box also clips their slide-out when the controls hide, the way the screen's edge would.
 * (Padding the whole controller instead clips its shade and squeezes it into its smallest layout.)
 */
@OptIn(UnstableApi::class)
private fun PlayerView.barBox(): View? {
    val controls = findViewById<ViewGroup>(androidx.media3.ui.R.id.exo_controller) ?: return null
    val box = FrameLayout(context)
    for (id in intArrayOf(androidx.media3.ui.R.id.exo_bottom_bar, androidx.media3.ui.R.id.exo_progress, androidx.media3.ui.R.id.exo_minimal_controls)) {
        val bar = controls.findViewById<View>(id) ?: continue
        (bar.parent as ViewGroup).removeView(bar)
        box.addView(bar, bar.layoutParams)
    }
    // Just above the shade, under the play button.
    controls.addView(box, 1, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
    return box
}
