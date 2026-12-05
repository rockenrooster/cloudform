package io.github.rockenrooster.cloudform.ui.gallery

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.LibraryAdd
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.dp
import io.github.rockenrooster.cloudform.ui.LocalChrome
import io.github.rockenrooster.cloudform.ui.ActionLabel
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.LocalSnack
import io.github.rockenrooster.cloudform.ui.albums.AddToAlbumSheet
import io.github.rockenrooster.cloudform.text.grouped
import io.github.rockenrooster.cloudform.ui.share.ShareSheet
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import androidx.compose.material.icons.outlined.Download
import androidx.compose.ui.platform.LocalContext
import androidx.compose.runtime.rememberCoroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.Dispatchers
import android.content.Context
import androidx.compose.material.icons.outlined.Rotate90DegreesCw
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.text.plural
import io.github.rockenrooster.cloudform.ui.turnable
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.data.Downloads
import io.github.rockenrooster.cloudform.data.PcFile
import io.github.rockenrooster.cloudform.ui.originalUrl
import io.github.rockenrooster.cloudform.ui.Routes

/**
 * The top bar while things are picked, on every grid: how many (the number rolls as it changes) and
 * clear (Back clears too). [actions] go on the right (Select all, say).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SelectionBar(count: Int, onClear: () -> Unit, actions: @Composable RowScope.() -> Unit = {}) {
    BackHandler(onBack = onClear)
    TopAppBar(
        title = {
            AnimatedContent(
                targetState = count,
                transitionSpec = {
                    val up = targetState > initialState
                    (slideInVertically(tween(Tokens.Motion.slow)) { if (up) it else -it } + fadeIn()) togetherWith
                        (slideOutVertically(tween(Tokens.Motion.slow)) { if (up) -it else it } + fadeOut())
                },
                label = "count",
            ) { n -> Text("${grouped(n.toLong())} selected") }
        },
        navigationIcon = { IconButton(onClick = onClear) { Icon(Icons.Filled.Close, "Clear selection") } },
        actions = actions,
        colors = TopAppBarDefaults.topAppBarColors(
            containerColor = MaterialTheme.colorScheme.secondaryContainer,
            scrolledContainerColor = MaterialTheme.colorScheme.secondaryContainer,
            titleContentColor = MaterialTheme.colorScheme.onSecondaryContainer,
            navigationIconContentColor = MaterialTheme.colorScheme.onSecondaryContainer,
            actionIconContentColor = MaterialTheme.colorScheme.onSecondaryContainer,
        ),
    )
}

@Composable
fun SelectionBar(selection: MutableMap<String, Boolean>) = SelectionBar(selection.size, onClear = { selection.clear() })

/**
 * The action bar under picked photos, in the tab bar's place (it steps aside while this shows):
 * Share, Add to album, and Delete set apart past a divider so a stray tap misses it. [onDeleted] runs
 * after a delete, for screens that show a list of their own.
 */
@Composable
fun SelectionActions(selection: MutableMap<String, Boolean>, onDeleted: () -> Unit = {}) {
    val nav = LocalNav.current
    val snack = LocalSnack.current
    val chrome = LocalChrome.current
    DisposableEffect(Unit) {
        chrome.selectionBars++
        onDispose { chrome.selectionBars-- }
    }
    var sharing by remember { mutableStateOf<List<String>?>(null) }
    var adding by remember { mutableStateOf<List<String>?>(null) }
    var rotating by remember { mutableStateOf(false) }
    val delete = rememberPhoneDelete(onDone = {
        selection.clear()
        onDeleted()
    })
    val picked = selection.keys.toList()
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    ActionBar {
        BarAction(Icons.Outlined.Share, "Share") { sharing = picked }
        BarAction(Icons.Outlined.Download, "Save") {
            scope.launch {
                val g = ctx.graph
                val server = g.session.serverUrl ?: return@launch
                val known = withContext(Dispatchers.IO) { picked.mapNotNull { uid -> runCatching { g.core.item(uid) }.getOrNull()?.let { uid to it } } }
                // Picked where the PC answers (a search, say) before the phone's own listing has them:
                // nothing to save those from yet. They stay picked for the next try, and it says so.
                val left = picked.size - known.size
                if (known.isEmpty()) {
                    snack.show("This phone's copy of your library doesn't have ${if (left == 1) "it" else "these"} yet. Pull down on Photos to refresh, then try again.")
                    return@launch
                }
                Downloads.save(ctx, known.map { (_, it) -> PcFile(originalUrl(server, it.uid, it.thumbV), it.path.substringAfterLast('/').ifEmpty { it.uid }, it.mime) })
                known.forEach { (uid, _) -> selection.remove(uid) }
                if (left > 0) {
                    snack.show(
                        if (left == 1) "One of these isn't in this phone's copy of your library yet, so it wasn't saved. It's still picked: pull down on Photos to refresh, then try again."
                        else "${grouped(left.toLong())} of these aren't in this phone's copy of your library yet, so they weren't saved. They're still picked: pull down on Photos to refresh, then try again.",
                    )
                }
            }
        }
        BarAction(Icons.Outlined.LibraryAdd, "Add to album") { adding = picked }
        if (ctx.graph.settings.canEditPhotos) {
            BarAction(Icons.Outlined.Rotate90DegreesCw, "Rotate", enabled = !rotating) {
                rotating = true
                scope.launch {
                    try {
                        snack.show(rotatePicked(ctx, picked))
                    } finally {
                        rotating = false
                    }
                }
            }
        }
        VerticalDivider(Modifier.height(32.dp).padding(horizontal = Tokens.Space.xs))
        BarAction(Icons.Outlined.Delete, "Delete", danger = true) { delete(picked) }
    }
    sharing?.let { uids -> ShareSheet(uids, null, null) { sharing = null } }
    adding?.let { uids ->
        AddToAlbumSheet(uids, onDismiss = { adding = null }) { done, albumId ->
            adding = null
            selection.clear()
            if (albumId != null) snack.show(done, "View") { nav.navigate(Routes.album(albumId)) } else snack.show(done)
        }
    }
}

/**
 * Turns the picked photos and videos a quarter turn clockwise on the PC (the ones that can be), two at
 * a time; they stay picked, to turn again. What happened, in plain words.
 */
private suspend fun rotatePicked(ctx: Context, picked: List<String>): String {
    val g = ctx.graph
    val items = withContext(Dispatchers.IO) { picked.mapNotNull { uid -> runCatching { g.core.item(uid) }.getOrNull() } }
    val can = items.filter(::turnable)
    if (can.isEmpty()) return "These can't be turned here: only JPEG, HEIC and AVIF photos and MP4 or MOV videos can."
    val gate = Semaphore(2)
    val failures = coroutineScope {
        can.map { item ->
            async {
                gate.withPermit {
                    try {
                        g.core.rotate(item.uid, 90)
                        null
                    } catch (e: FfiException) {
                        g.session.check(e)
                        if (e is FfiException.Server && e.status.toInt() == 403) g.settings.canEditPhotos = false
                        e
                    }
                }
            }
        }.awaitAll().filterNotNull()
    }
    val done = can.size - failures.size
    if (done > 0) g.listingChanged.value++
    val skipped = picked.size - can.size
    return when {
        failures.isNotEmpty() && done == 0 -> failures.first().plain()
        failures.isNotEmpty() -> "Turned ${plural(done, "photo or video", "photos and videos")}; ${grouped(failures.size.toLong())} couldn't be. ${failures.first().plain()}"
        skipped > 0 -> "Turned ${plural(done, "photo or video", "photos and videos")}. ${plural(skipped, "item")} can't be turned here."
        else -> "Turned ${plural(done, "photo or video", "photos and videos")}."
    }
}

/** A bar of labelled actions at the foot of the screen, above the navigation bar. */
@Composable
fun ActionBar(content: @Composable RowScope.() -> Unit) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
        Row(
            // One height for all: a name that needs a second line makes every button that tall.
            Modifier.fillMaxWidth().navigationBarsPadding().padding(horizontal = Tokens.Space.sm, vertical = Tokens.Space.xs)
                .height(IntrinsicSize.Min),
            verticalAlignment = Alignment.CenterVertically,
            content = content,
        )
    }
}

/** One labelled action in an [ActionBar]: an icon over its name, plainly lit while pressed. */
@Composable
fun RowScope.BarAction(icon: ImageVector, label: String, danger: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
    val tint = when {
        !enabled -> MaterialTheme.colorScheme.onSurface.copy(alpha = 0.38f)
        danger -> LocalExtraColors.current.danger
        else -> MaterialTheme.colorScheme.onSurface
    }
    Surface(
        onClick = onClick,
        enabled = enabled,
        shape = MaterialTheme.shapes.large,
        color = Color.Transparent,
        contentColor = tint,
        modifier = Modifier.weight(1f).fillMaxHeight().heightIn(min = 60.dp),
    ) {
        // A little room inside, so a two-line name stays clear of the pressed light's edge.
        Column(
            Modifier.padding(Tokens.Space.xs),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center,
        ) {
            Icon(icon, null, Modifier.size(24.dp))
            ActionLabel(label, MaterialTheme.typography.labelMedium)
        }
    }
}
