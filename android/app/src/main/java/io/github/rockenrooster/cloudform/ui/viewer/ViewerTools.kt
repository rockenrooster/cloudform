package io.github.rockenrooster.cloudform.ui.viewer

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContract
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.outlined.Download
import androidx.compose.material.icons.outlined.SaveAs
import androidx.compose.material.icons.outlined.ScreenRotation
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import io.github.rockenrooster.cloudform.data.Downloads
import io.github.rockenrooster.cloudform.data.PcFile
import io.github.rockenrooster.cloudform.ui.theme.underViewer

/** A viewer's ⋮ at its top right. [open] is the viewer's own, so a playing video's bars wait while it's open. */
@Composable
fun ViewerMenu(open: Boolean, onOpen: (Boolean) -> Unit, content: @Composable ColumnScope.() -> Unit) {
    Box {
        IconButton(onClick = { onOpen(true) }) { Icon(Icons.Filled.MoreVert, "More", tint = Color.White) }
        DropdownMenu(expanded = open, onDismissRequest = { onOpen(false) }, content = content)
    }
}

/** The two ways to keep a copy on this phone, for any viewer's ⋮ menu: its own folders, or one you pick. */
@Composable
fun SaveItems(file: PcFile, save: (PcFile, Boolean) -> Unit, close: () -> Unit) {
    DropdownMenuItem(
        text = { Text("Save to phone") },
        leadingIcon = { Icon(Icons.Outlined.Download, null) },
        onClick = { close(); save(file, false) },
    )
    DropdownMenuItem(
        text = { Text("Save to…") },
        leadingIcon = { Icon(Icons.Outlined.SaveAs, null) },
        onClick = { close(); save(file, true) },
    )
}

/**
 * "Save to phone" (its own folders: Pictures, Movies or Download, by kind) or, with `pick`, "Save
 * to…" a folder and name the user chooses. Kept by the viewer, not its menu: the picker's answer must find it even if the bars hid
 * meanwhile.
 */
@Composable
fun rememberPhoneSave(): (PcFile, Boolean) -> Unit {
    val ctx = LocalContext.current
    var waiting by remember { mutableStateOf<PcFile?>(null) }
    val picker = rememberLauncherForActivityResult(SaveAs) { uri ->
        val f = waiting
        waiting = null
        if (uri != null && f != null) Downloads.saveTo(ctx, f, uri)
    }
    return { f, pick ->
        if (pick) {
            waiting = f
            picker.launch(f)
        } else {
            Downloads.save(ctx, listOf(f))
        }
    }
}

/** The system's "save as": a folder and a name, any app's storage included. */
private object SaveAs : ActivityResultContract<PcFile, Uri?>() {
    override fun createIntent(context: Context, input: PcFile): Intent =
        Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType(input.mime).putExtra(Intent.EXTRA_TITLE, input.name)

    override fun parseResult(resultCode: Int, intent: Intent?): Uri? = intent?.data?.takeIf { resultCode == Activity.RESULT_OK }
}

/**
 * Landscape on demand, and back: for phones with auto-rotate off. The way it holds lasts while the
 * viewer is open ([FreeRotationOnClose]).
 */
@Composable
fun RotateButton() {
    val activity = LocalContext.current.activity() ?: return
    val landscape = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    IconButton(
        onClick = {
            // Landscape either way up, as the phone is held; portrait upright.
            activity.requestedOrientation =
                if (landscape) ActivityInfo.SCREEN_ORIENTATION_PORTRAIT else ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        },
    ) {
        Icon(Icons.Outlined.ScreenRotation, if (landscape) "Turn to portrait" else "Turn to landscape", tint = Color.White)
    }
}

/** In a viewer (composed while it's open): when it closes, the screen follows the phone's own rotation setting again. */
@Composable
fun FreeRotationOnClose() {
    val activity = LocalContext.current.activity()
    DisposableEffect(activity) { onDispose { activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED } }
}

/**
 * A full-screen viewer's window: the phone's status and navigation bars come and go with the
 * viewer's own bars ([visible]), with light icons over the black. Everything lays out against the
 * bars' stable size (MainActivity, [ViewerHeader]), so nothing moves when they go.
 */
@Composable
fun ViewerWindow(visible: Boolean) {
    val view = LocalView.current
    // A viewer in a dialog has a window of its own; the photo viewer shares the activity's.
    val window = (view.parent as? DialogWindowProvider)?.window ?: view.context.activity()?.window ?: return
    val bars = remember(window) { WindowCompat.getInsetsController(window, view) }
    // The app's own bars have dark icons on the light theme. As the theme is when the viewer closes,
    // not as it was when it opened: the phone may have gone dark or light meanwhile.
    val lightTheme by rememberUpdatedState(MaterialTheme.colorScheme.background.luminance() > 0.5f)
    DisposableEffect(bars) {
        underViewer += window
        bars.isAppearanceLightStatusBars = false
        bars.isAppearanceLightNavigationBars = false
        bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        onDispose {
            underViewer -= window
            bars.show(WindowInsetsCompat.Type.systemBars())
            bars.isAppearanceLightStatusBars = lightTheme
            bars.isAppearanceLightNavigationBars = lightTheme
        }
    }
    LaunchedEffect(bars, visible) {
        if (visible) bars.show(WindowInsetsCompat.Type.systemBars()) else bars.hide(WindowInsetsCompat.Type.systemBars())
    }
}

/** The activity behind a context (a dialog's context wraps it). */
private fun Context.activity(): Activity? = generateSequence(this) { (it as? ContextWrapper)?.baseContext }.filterIsInstance<Activity>().firstOrNull()
