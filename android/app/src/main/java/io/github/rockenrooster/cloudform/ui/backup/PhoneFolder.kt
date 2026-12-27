package io.github.rockenrooster.cloudform.ui.backup

import android.content.Context
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.outlined.CloudUpload
import androidx.compose.material.icons.outlined.PhoneAndroid
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.rockenrooster.cloudform.data.PhoneItem
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.LocalNav
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.ui.input.nestedscroll.nestedScroll
import io.github.rockenrooster.cloudform.ui.Loading
import io.github.rockenrooster.cloudform.ui.StateMessage
import io.github.rockenrooster.cloudform.text.formatBytes
import io.github.rockenrooster.cloudform.text.grouped
import io.github.rockenrooster.cloudform.text.plural
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.work.Scheduler
import java.time.Instant
import java.time.ZoneId
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import io.github.rockenrooster.cloudform.ui.Callout
import io.github.rockenrooster.cloudform.ui.Tone
import io.github.rockenrooster.cloudform.ui.IconLabel
import io.github.rockenrooster.cloudform.ui.viewer.PhoneViewer

/**
 * One phone folder, backed up or not: its photos by month with backed-up marks. Back the folder up
 * (or stop), or pick photos to back up just those, or to free their space once they're on the PC.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PhoneFolderScreen(bucketId: String, name: String) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val s = g.settings
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    var items by remember { mutableStateOf<List<PhoneItem>?>(null) }
    var backedUp by remember { mutableStateOf<Set<String>>(emptySet()) }
    var reload by remember { mutableIntStateOf(0) }
    val selection = remember { mutableStateMapOf<String, Boolean>() }
    var message by remember { mutableStateOf<String?>(null) }
    var asking by remember { mutableStateOf<Boolean?>(null) } // true: back the folder up, false: stop
    var viewing by remember { mutableStateOf<Int?>(null) } // open in the viewer, from this index
    val device by g.backup.device.collectAsStateWithLifecycle()
    val freeUp = rememberFreeUp(onFreed = {
        selection.clear()
        reload++
    })

    LaunchedEffect(reload) {
        val (list, done) = loadPhoneItems(ctx, setOf(bucketId))
        backedUp = done
        items = list
    }
    LaunchedEffect(Unit) { g.backup.outcome.drop(1).collect { reload++ } }

    val list = items.orEmpty()
    val following = bucketId in s.buckets
    val byId = remember(list) { list.associateBy { it.localId } }
    val layout = remember(list) { phoneLayout(list) }
    val picked = selection.keys.mapNotNull { byId[it] }
    val toBackUp = picked.filter { it.localId !in backedUp }
    val toFree = picked.filter { it.localId in backedUp }
    val selecting = selection.isNotEmpty()
    val onPc = list.count { it.localId in backedUp }
    // Where this folder's photos land on the PC, by this phone's backup folder setting there.
    val newest = list.firstOrNull()
    val dest = device?.backupTemplate?.let { t -> newest?.let { destinationOf(t, it.takenAt, device?.deviceName ?: "Phone", it.sourceDir ?: name) } }
    val perFolder = device?.backupTemplate?.contains("{source}") == true

    fun backUp(chosen: List<PhoneItem>) {
        scope.launch {
            val n = withContext(Dispatchers.IO) { runCatching { g.core.enqueue(chosen.filter { it.size > 0 }.map { it.toLocal() }) }.getOrDefault(0uL) }
            Scheduler.backUpNow(ctx)
            selection.clear()
            message = if (n > 0uL) (if (n == 1uL) "It starts" else "${grouped(n)} start") + " backing up to Cloud" + (dest?.let { ", into “$it”." } ?: ".")
            else "Those are already on their way to Cloud."
        }
    }

    val bar = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(bar.nestedScrollConnection),
        topBar = {
            if (!selecting) {
                TopAppBar(
                    scrollBehavior = bar,
                    title = { Text(name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
                    actions = {
                        if (following) {
                            TextButton(onClick = { asking = false }) { Text("Stop backing up") }
                        } else {
                            TextButton(enabled = list.isNotEmpty(), onClick = { asking = true }) {
                                IconLabel(Icons.Outlined.CloudUpload, "Back up folder")
                            }
                        }
                    },
                )
            } else {
                PickingBar(picked.size, all = picked.size >= list.size, onClear = { selection.clear() }, onAll = { list.forEach { selection[it.localId] = true } })
            }
        },
        bottomBar = {
            if (selecting) {
                PickingActions {
                    Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm), modifier = Modifier.fillMaxWidth()) {
                        if (toBackUp.isNotEmpty()) {
                            Button(onClick = { backUp(toBackUp) }, modifier = Modifier.weight(1f)) {
                                Text("Back up ${grouped(toBackUp.size.toLong())}")
                            }
                        }
                        if (toFree.isNotEmpty()) {
                            OutlinedButton(enabled = freeUp.busy == null, onClick = { freeUp.ask(toFree) }, modifier = Modifier.weight(1f)) {
                                Text("Free up ${formatBytes(toFree.sumOf { it.size })}")
                            }
                        }
                    }
                }
            }
        },
    ) { pad ->
        Column(Modifier.padding(pad)) {
            freeUp.Notices()
            message?.let { Callout(it, modifier = Modifier.padding(horizontal = Tokens.Space.md, vertical = Tokens.Space.xs)) }
            when {
                items == null -> Loading()
                list.isEmpty() -> StateMessage(Icons.Outlined.PhoneAndroid, "Nothing here", "This folder has no photos or videos.")
                else -> {
                    Summary(
                        (if (following) "Backs up to Cloud" else "Not backed up") +
                            " · ${grouped(onPc.toLong())} of ${plural(list.size, "photo or video", "photos and videos")} in Cloud",
                    )
                    PhoneGrid(
                        list, layout, backedUp, selection,
                        canPick = { true },
                        cantPick = "",
                        onOpen = { viewing = list.indexOf(it) },
                    )
                }
            }
        }
    }

    viewing?.let { start ->
        PhoneViewer(list, start, onClose = { viewing = null }, backedUp = backedUp, onBackUp = { backUp(listOf(it)) })
    }

    asking?.let { start ->
        val size = formatBytes(list.filter { it.localId !in backedUp }.sumOf { it.size })
        AlertDialog(
            onDismissRequest = { asking = null },
            title = { Text(if (start) "Back up “$name”?" else "Stop backing up “$name”?") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                    if (start) {
                        Text("What's in it ($size not in Cloud yet) starts backing up now, and new photos in it from then on.")
                        dest?.let { Text("In Cloud they go to “$it”.") }
                        if (device != null && !perFolder) {
                            Text("To keep each phone folder apart there, set this phone's folder to {year}/{source} in CloudForm's web app (Settings → Devices).")
                        }
                    } else {
                        Text("New photos in it stay on this phone only. Everything already in Cloud stays there.")
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    asking = null
                    if (start) {
                        backUpFolder(ctx, bucketId)
                        message = "“$name” backs up to Cloud now."
                    } else {
                        s.buckets = s.buckets - bucketId
                        message = "“$name” doesn't back up any more. What's in Cloud stays there."
                    }
                }) { Text(if (start) "Back up" else "Stop backing up") }
            },
            dismissButton = { TextButton(onClick = { asking = null }) { Text("Cancel") } },
        )
    }
}

/** Backs a phone folder up from now on, with what's in it already. */
internal fun backUpFolder(ctx: Context, id: String) {
    val s = ctx.graph.settings
    s.buckets = s.buckets + id
    s.autoFolders = false
    s.openFolders = s.openFolders - id
    s.mediaGenerations = emptySet() // rescan the set: what's already done is skipped
    Scheduler.backUpNow(ctx)
}

/** Where a phone file lands on the PC: the backup folder template with its tokens filled in (as the PC does). */
internal fun destinationOf(template: String, takenAt: Long, device: String, sourceDir: String): String {
    val d = Instant.ofEpochMilli(takenAt).atZone(ZoneId.systemDefault())
    val source = sourceDir.trimEnd('/').substringAfterLast('/').ifEmpty { "Phone" }
    return template.ifBlank { "{year}" }
        .replace("{year}", "%04d".format(d.year))
        .replace("{month}", "%02d".format(d.monthValue))
        .replace("{device}", device)
        .replace("{source}", source)
        .trim('/')
}
