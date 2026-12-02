package io.github.rockenrooster.cloudform.ui.viewer

import android.view.LayoutInflater
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import androidx.annotation.OptIn
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.ui.PlayerView
import io.github.rockenrooster.cloudform.R

/**
 * A video filling its box, centered exactly like its thumbnail: the controls never push the frame
 * around. The shade and the play button cover the whole video; only the time bar and the row under
 * it are lifted, by [controlsBottom] plus the navigation bar, clear of whatever buttons sit below.
 * Drawn as an ordinary view, so it follows drag-to-close.
 */
@OptIn(UnstableApi::class)
@Composable
fun VideoSurface(
    player: Player,
    modifier: Modifier = Modifier,
    controls: Boolean = true,
    controlsBottom: Dp = 0.dp,
    description: String? = null,
    onControls: ((Boolean) -> Unit)? = null,
) {
    val density = LocalDensity.current
    val nav = WindowInsets.navigationBars
    val side = LocalLayoutDirection.current
    val left = nav.getLeft(density, side)
    val right = nav.getRight(density, side)
    val bottom = with(density) { controlsBottom.roundToPx() } + nav.getBottom(density)
    AndroidView(
        factory = { c ->
            (LayoutInflater.from(c).inflate(R.layout.video_player, null) as PlayerView).apply {
                useController = controls
                setShowNextButton(false)
                setShowPreviousButton(false)
                setErrorMessageProvider(VideoProblem)
                if (onControls != null) setControllerVisibilityListener(PlayerView.ControllerVisibilityListener { v -> onControls(v == View.VISIBLE) })
                contentDescription = description
                tag = barBox()
            }
        },
        update = { v ->
            v.player = player
            (v.tag as? View)?.let { box ->
                val lp = box.layoutParams as ViewGroup.MarginLayoutParams
                if (lp.leftMargin != left || lp.rightMargin != right || lp.bottomMargin != bottom) {
                    lp.setMargins(left, 0, right, bottom)
                    box.layoutParams = lp
                }
            }
        },
        modifier = modifier.fillMaxSize(),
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
