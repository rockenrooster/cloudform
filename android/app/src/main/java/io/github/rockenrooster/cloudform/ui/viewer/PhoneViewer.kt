package io.github.rockenrooster.cloudform.ui.viewer

import android.content.Context
import android.content.Intent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.filled.CloudDone
import androidx.compose.material.icons.filled.PlayCircle
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.CloudSync
import androidx.compose.material.icons.outlined.CloudUpload
import androidx.compose.material.icons.outlined.Event
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.Videocam
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import io.github.rockenrooster.cloudform.data.LocalThumb
import io.github.rockenrooster.cloudform.data.PhoneItem
import io.github.rockenrooster.cloudform.text.dayTitle
import io.github.rockenrooster.cloudform.text.formatBytes
import io.github.rockenrooster.cloudform.text.formatDay
import io.github.rockenrooster.cloudform.text.formatDuration
import io.github.rockenrooster.cloudform.text.formatTaken
import io.github.rockenrooster.cloudform.text.formatTime
import io.github.rockenrooster.cloudform.text.takenLocal
import io.github.rockenrooster.cloudform.ui.LocalSnack
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import java.time.format.FormatStyle
import kotlin.math.max

/** Pictures this app draws itself (any video is tried: a phone's own camera's always play). */
private val PICTURES = setOf("image/jpeg", "image/png", "image/webp", "image/gif", "image/heic", "image/heif", "image/avif", "image/bmp")

/** Shown in [PhoneViewer] rather than in another app. */
fun viewableHere(mime: String?) = mime != null && (mime.lowercase() in PICTURES || mime.startsWith("video/"))

/** The placeholders' size: small, so they come at once (the picture itself follows). */
private const val THUMB_PX = 384

/**
 * This phone's photos and videos full screen (Files → This phone, and Backup's phone list): swipe
 * between them, pinch to zoom, videos play. The photo viewer's own pieces: its header, zoom, tiles
 * and drag down to close. Share sends one to another app; ⋮ opens it in one. With [backedUp] (a photo
 * folder's), a tile says whether each is in Cloud, and one that isn't goes up from it ([onBackUp]).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PhoneViewer(
    items: List<PhoneItem>,
    start: Int,
    onClose: () -> Unit,
    backedUp: Set<String>? = null,
    onBackUp: ((PhoneItem) -> Unit)? = null,
) {
    val ctx = LocalContext.current
    val snack = LocalSnack.current
    val haptics = LocalHapticFeedback.current
    val pager = rememberPagerState(start.coerceIn(0, max(0, items.size - 1))) { items.size }
    var zoomed by remember { mutableStateOf(false) }
    var row by remember { mutableIntStateOf(0) }
    var bars by remember { mutableStateOf(true) } // the header and the tiles: a tap flips them
    var menu by remember { mutableStateOf(false) } // the ⋮ menu is open
    var info by remember { mutableStateOf(false) }
    val sending = remember { mutableStateMapOf<String, Boolean>() } // sent up from here, not in Cloud yet
    DismissableViewer(onClose, dismissEnabled = !zoomed) {
        FreeRotationOnClose()
        ViewerWindow(bars)
        HorizontalPager(pager, Modifier.fillMaxSize(), key = { items[it].localId }, userScrollEnabled = !zoomed) { i ->
            val item = items[i]
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                when {
                    item.isVideo && pager.currentPage == i -> {
                        val player = rememberPcPlayer(item.localId, item.localId) // its content: address
                        VideoSurface(player, rowHeight = row, description = spoken(item), shown = bars, onShown = { bars = it }, hold = menu || info)
                    }
                    item.isVideo -> {
                        AsyncImage(LocalThumb(item.uri, THUMB_PX), null, contentScale = ContentScale.Fit, modifier = Modifier.fillMaxSize())
                        Icon(Icons.Filled.PlayCircle, "Video", Modifier.size(64.dp), tint = Color.White)
                    }
                    else -> ZoomPhoto(
                        ImageRequest.Builder(ctx).data(item.uri).build(),
                        LocalThumb(item.uri, THUMB_PX),
                        spoken(item),
                        isCurrent = pager.currentPage == i,
                        onTap = { bars = !bars },
                        onZoomed = { zoomed = it },
                    )
                }
            }
        }
        val cur = items.getOrNull(pager.currentPage)
        AnimatedVisibility(bars, enter = barEnter(top = true), exit = barExit(top = true)) {
            ViewerHeader(
                cur?.let { dayTitle(takenLocal(it.takenAt, null).toLocalDate()) }.orEmpty(),
                cur?.let { listOf(formatTime(it.takenAt, null), it.name).filter(String::isNotEmpty).joinToString(" · ") },
                onClose,
            ) {
                RotateButton()
                if (cur != null) {
                    ViewerMenu(menu, { menu = it }) {
                        DropdownMenuItem(
                            text = { Text("Open in another app") },
                            leadingIcon = { Icon(Icons.AutoMirrored.Outlined.OpenInNew, null) },
                            onClick = {
                                menu = false
                                openElsewhere(ctx, cur) { snack.show(it) }
                            },
                        )
                    }
                }
            }
        }
        if (cur != null) {
            AnimatedVisibility(bars, Modifier.align(Alignment.BottomCenter), enter = barEnter(top = false), exit = barExit(top = false)) {
                ViewerActions(if (cur.isVideo) VideoBarColor else Color.Black.copy(alpha = 0.45f), onHeight = { row = it }) {
                    ChromeAction(Icons.Outlined.Share, "Share") { share(ctx, cur) { snack.show(it) } }
                    if (backedUp != null) {
                        when {
                            cur.localId in backedUp -> ChromeAction(Icons.Filled.CloudDone, "In Cloud", enabled = false) {}
                            cur.localId in sending -> ChromeAction(Icons.Outlined.CloudSync, "Backing up", enabled = false) {}
                            onBackUp != null -> ChromeAction(Icons.Outlined.CloudUpload, "Back up") {
                                sending[cur.localId] = true
                                haptics.performHapticFeedback(HapticFeedbackType.Confirm)
                                onBackUp(cur)
                            }
                            else -> ChromeAction(Icons.Outlined.CloudOff, "Not in Cloud", enabled = false) {}
                        }
                    }
                    ChromeAction(Icons.Outlined.Info, "Info") { info = true }
                }
            }
        }
    }
    // Outside the viewer's own window, so the sheet opens over it rather than under it.
    val shown = items.getOrNull(pager.currentPage)
    if (info && shown != null) {
        ModalBottomSheet(onDismissRequest = { info = false }) {
            PhoneInfo(shown, backedUp?.let { shown.localId in it || shown.localId in sending })
        }
    }
}

/** A phone photo's details: when, its file, where it is on the phone, and whether it's in Cloud. */
@Composable
private fun PhoneInfo(item: PhoneItem, inCloud: Boolean?) {
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = Tokens.Space.xl)) {
        InfoRow(Icons.Outlined.Event, formatTaken(item.takenAt, null, FormatStyle.FULL), if (item.dateTaken == null) "When the file was last changed" else null)
        InfoRow(
            if (item.isVideo) Icons.Outlined.Videocam else Icons.Outlined.Image,
            item.name,
            listOfNotNull(formatBytes(item.size), item.durationMs?.let { formatDuration(it) }).joinToString(" · "),
        )
        item.sourceDir?.trimEnd('/')?.takeIf { it.isNotEmpty() }?.let { InfoRow(Icons.Outlined.Folder, it, "On this phone") }
        if (inCloud != null) {
            InfoRow(if (inCloud) Icons.Filled.CloudDone else Icons.Outlined.CloudOff, if (inCloud) "In Cloud" else "Not backed up yet", null)
        }
    }
}

/** What TalkBack says for it. */
private fun spoken(item: PhoneItem) =
    (if (item.isVideo) "Video" + (item.durationMs?.let { ", ${formatDuration(it)}" } ?: "") else "Photo") + ", " + formatDay(item.takenAt, null)

private fun typeOf(item: PhoneItem) = item.mime ?: if (item.isVideo) "video/*" else "image/*"

/** Sends it to another app (a message, an email...). */
private fun share(ctx: Context, item: PhoneItem, say: (String) -> Unit) {
    val send = Intent(Intent.ACTION_SEND).setType(typeOf(item)).putExtra(Intent.EXTRA_STREAM, item.uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    runCatching { ctx.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
        .onFailure { say("No app on this phone can take it.") }
}

/** Opens it in another app (to edit it, say), as the phone would. */
private fun openElsewhere(ctx: Context, item: PhoneItem, say: (String) -> Unit) {
    val view = Intent(Intent.ACTION_VIEW).setDataAndType(item.uri, typeOf(item)).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    runCatching { ctx.startActivity(Intent.createChooser(view, "Open “${item.name}” with").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
        .onFailure { say("No app on this phone can open it.") }
}
