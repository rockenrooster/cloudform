@file:kotlin.OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class) // the bars' stable insets

package io.github.rockenrooster.cloudform.ui.viewer

import androidx.annotation.OptIn
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsIgnoringVisibility
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import androidx.media3.cast.MediaRouteButton
import androidx.media3.common.util.UnstableApi
import com.google.android.gms.cast.MediaSeekOptions
import com.google.android.gms.cast.framework.media.RemoteMediaClient
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.text.formatDuration
import android.view.ContextThemeWrapper
import androidx.compose.ui.graphics.luminance
import io.github.rockenrooster.cloudform.R

/** The cast button (Chromecast, Google TV): pick a TV, or stop casting. Nothing where Cast can't work. */
@OptIn(UnstableApi::class)
@Composable
fun CastButton(tint: Color = Color.White) {
    val ctx = LocalContext.current
    val casting = ctx.graph.casting
    if (!casting.available) return
    LaunchedEffect(Unit) { casting.start(ctx) }
    // The device picker is MediaRouter's own dialog: the app's colours reach it through this theme.
    val dark = MaterialTheme.colorScheme.background.luminance() < 0.5f
    val themed = remember(ctx, dark) { ContextThemeWrapper(ctx, if (dark) R.style.ThemeOverlay_Cloudform_Cast_Dark else R.style.ThemeOverlay_Cloudform_Cast_Light) }
    CompositionLocalProvider(LocalContext provides themed, LocalContentColor provides tint) { MediaRouteButton(Modifier.size(48.dp)) }
}

/**
 * A video playing on the TV. Its picture stays here (drawn under this), with play/pause and a time
 * bar that steer the TV; the time bar sits on the viewer's row of buttons ([rowHeight] pixels).
 */
@Composable
fun TvVideo(tv: String, rowHeight: Int) {
    val client = LocalContext.current.graph.casting.client ?: return
    var playing by remember(client) { mutableStateOf(client.isPlaying || client.isBuffering) }
    var at by remember(client) { mutableLongStateOf(client.approximateStreamPosition) }
    var length by remember(client) { mutableLongStateOf(client.streamDuration) }
    var seeking by remember { mutableStateOf(false) }
    var to by remember { mutableFloatStateOf(0f) }
    DisposableEffect(client) {
        val progress = RemoteMediaClient.ProgressListener { p, d ->
            at = p
            length = d
        }
        val status = object : RemoteMediaClient.Callback() {
            override fun onStatusUpdated() {
                playing = client.isPlaying || client.isBuffering
            }
        }
        client.addProgressListener(progress, 500)
        client.registerCallback(status)
        onDispose {
            client.removeProgressListener(progress)
            client.unregisterCallback(status)
        }
    }
    Box(Modifier.fillMaxSize()) {
        Column(Modifier.align(Alignment.Center), horizontalAlignment = Alignment.CenterHorizontally) {
            IconButton(
                onClick = { client.togglePlayback() },
                modifier = Modifier.size(72.dp).background(Color.Black.copy(alpha = 0.55f), CircleShape),
            ) {
                Icon(if (playing) Icons.Filled.Pause else Icons.Filled.PlayArrow, if (playing) "Pause on $tv" else "Play on $tv", Modifier.size(40.dp), tint = Color.White)
            }
            Text(
                "Playing on $tv",
                color = Color.White,
                style = MaterialTheme.typography.labelLarge,
                modifier = Modifier.padding(top = 12.dp).background(Color.Black.copy(alpha = 0.55f), MaterialTheme.shapes.small).padding(horizontal = 10.dp, vertical = 4.dp),
            )
        }
        val lift = with(LocalDensity.current) { rowHeight.toDp() }
        Column(
            Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(bottom = lift)
                .then(if (rowHeight == 0) Modifier.windowInsetsPadding(WindowInsets.navigationBarsIgnoringVisibility) else Modifier)
                .background(VideoBarColor).padding(horizontal = 16.dp),
        ) {
            val f = if (length > 0) (at.toFloat() / length).coerceIn(0f, 1f) else 0f
            Slider(
                value = if (seeking) to else f,
                onValueChange = {
                    seeking = true
                    to = it
                },
                onValueChangeFinished = {
                    client.seek(MediaSeekOptions.Builder().setPosition((to * length).toLong()).build())
                    seeking = false
                },
                enabled = length > 0,
                colors = SliderDefaults.colors(thumbColor = Color.White, activeTrackColor = Color.White, inactiveTrackColor = Color.White.copy(alpha = 0.3f)),
            )
            Row(Modifier.fillMaxWidth().padding(bottom = 6.dp), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(formatDuration(if (seeking) (to * length).toLong() else at), color = Color.White, style = MaterialTheme.typography.labelMedium)
                Text(formatDuration(length), color = Color.White.copy(alpha = 0.7f), style = MaterialTheme.typography.labelMedium)
            }
        }
    }
}
