package io.github.rockenrooster.cloudform.ui.backup

import android.app.Activity
import android.content.Context
import android.os.BatteryManager
import android.provider.MediaStore
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.CloudDone
import androidx.compose.material.icons.outlined.BatteryAlert
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.CloudSync
import androidx.compose.material.icons.outlined.CloudUpload
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.PauseCircle
import androidx.compose.material.icons.outlined.PhoneAndroid
import androidx.compose.material.icons.outlined.PlayArrow
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coil3.compose.AsyncImage
import io.github.rockenrooster.cloudform.core.BackupPhase
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.data.LocalThumb
import io.github.rockenrooster.cloudform.data.MediaAccess
import io.github.rockenrooster.cloudform.data.PhoneItem
import io.github.rockenrooster.cloudform.data.PhoneMedia
import io.github.rockenrooster.cloudform.data.Settings
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.DangerConfirm
import io.github.rockenrooster.cloudform.ui.Loading
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.PhotoPress
import io.github.rockenrooster.cloudform.ui.StateMessage
import io.github.rockenrooster.cloudform.ui.formatBytes
import io.github.rockenrooster.cloudform.ui.grouped
import io.github.rockenrooster.cloudform.ui.plural
import io.github.rockenrooster.cloudform.ui.gallery.SelectionMark
import io.github.rockenrooster.cloudform.ui.gallery.cellPx
import io.github.rockenrooster.cloudform.ui.isUnmetered
import io.github.rockenrooster.cloudform.ui.onboarding.Notice
import io.github.rockenrooster.cloudform.ui.onboarding.PhoneFolderPicker
import io.github.rockenrooster.cloudform.ui.onboarding.isBatteryExempt
import io.github.rockenrooster.cloudform.ui.relativeTime
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.work.BackupRunner
import io.github.rockenrooster.cloudform.work.STALL_MS
import io.github.rockenrooster.cloudform.work.Scheduler
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What the backup is doing right now, in plain words. Shared by the status screen and the Photos top bar. */
data class BackupHeadline(val icon: ImageVector, val title: String, val detail: String, val tone: Tone) {
    enum class Tone { Good, Busy, Waiting, Problem }
}

@Composable
fun rememberBackupHeadline(): BackupHeadline {
    val ctx = LocalContext.current
    val g = ctx.graph
    val s = g.settings
    val progress by g.backup.progress.collectAsStateWithLifecycle()
    val queue by g.backup.queue.collectAsStateWithLifecycle()
    val running by g.backup.running.collectAsStateWithLifecycle()
    // Every few seconds: new photos and the queue, and what isn't a flow (Wi-Fi, charging, "Checked 2 minutes ago").
    var tick by remember { mutableIntStateOf(0) }
    LaunchedEffect(Unit) { while (true) { g.backup.scan(); tick++; delay(5_000) } }
    val pending = queue?.pending ?: 0uL
    val failed = queue?.failed ?: 0uL
    val size = formatBytes((queue?.pendingBytes ?: 0uL).toLong())
    val now = remember(tick) { System.currentTimeMillis() }
    val p = progress
    return when {
        PhoneMedia.access(ctx) == MediaAccess.None -> BackupHeadline(Icons.Outlined.ErrorOutline, "Cloudform can't see your photos", "Allow Photos and videos in Settings so backups can run.", BackupHeadline.Tone.Problem)
        p != null -> BackupHeadline(
            Icons.Outlined.CloudSync,
            if (p.total > 0uL) "Backing up ${p.done} of ${p.total}" else "Backing up",
            when (p.phase) {
                BackupPhase.HASHING -> "Checking files" + (p.current?.let { ": $it" } ?: "")
                BackupPhase.CHECKING -> "Asking your PC what it already has"
                else -> p.current ?: "Uploading"
            } + if (p.bytesTotal > 0uL) " · ${formatBytes(p.bytesDone.toLong())} of ${formatBytes(p.bytesTotal.toLong())}" else "",
            BackupHeadline.Tone.Busy,
        )
        running -> BackupHeadline(Icons.Outlined.CloudSync, "Checking for new photos", "Looking through your chosen folders.", BackupHeadline.Tone.Busy)
        s.pausedReason.isNotEmpty() -> BackupHeadline(Icons.Outlined.PauseCircle, "Paused by your PC", s.pausedReason, BackupHeadline.Tone.Problem)
        s.lastRunAt > 0 && now - s.lastRunAt > STALL_MS -> BackupHeadline(
            Icons.Outlined.BatteryAlert, "Backups have stalled",
            "Cloudform hasn't been able to run for ${(now - s.lastRunAt) / 86_400_000} days. Check the battery settings.", BackupHeadline.Tone.Problem,
        )
        s.buckets.isEmpty() && !s.autoFolders -> BackupHeadline(Icons.Outlined.Folder, "No phone folders chosen", "Nothing on this phone backs up until you choose folders.", BackupHeadline.Tone.Problem)
        pending > 0uL && !s.backupMobileData && !isUnmetered(ctx) -> BackupHeadline(Icons.Outlined.CloudUpload, "Waiting for Wi-Fi", "${grouped(pending)} to back up ($size). Mobile data is off for backups.", BackupHeadline.Tone.Waiting)
        pending > 0uL && s.backupChargingOnly && !isCharging(ctx) -> BackupHeadline(Icons.Outlined.CloudUpload, "Waiting for charging", "${grouped(pending)} to back up ($size). Backups run while the phone charges.", BackupHeadline.Tone.Waiting)
        pending > 0uL && s.lastRunError.isNotEmpty() -> BackupHeadline(
            Icons.Outlined.CloudOff, "Couldn't back up",
            "${grouped(pending)} waiting. ${s.lastRunError} Cloudform tries again by itself.", BackupHeadline.Tone.Problem,
        )
        pending > 0uL -> BackupHeadline(Icons.Outlined.CloudUpload, "${grouped(pending)} waiting to back up", "$size. Starts shortly, or tap Back up now.", BackupHeadline.Tone.Waiting)
        failed > 0uL -> BackupHeadline(
            Icons.Outlined.ErrorOutline, "${plural(failed, "file")} couldn't back up",
            queue?.lastError ?: "Tap Retry to try again.", BackupHeadline.Tone.Problem,
        )
        s.buckets.isEmpty() -> BackupHeadline(Icons.Filled.CloudDone, "Nothing to back up yet", "New photos back up once there are some on this phone.", BackupHeadline.Tone.Good)
        s.lastBackupAt <= 0 -> BackupHeadline(Icons.Outlined.CloudUpload, "Not backed up yet", "The first backup starts shortly, or tap Back up now.", BackupHeadline.Tone.Waiting)
        else -> BackupHeadline(
            Icons.Filled.CloudDone, "Backed up",
            "Everything in your chosen folders is on your PC. Checked ${relativeTime(s.lastBackupAt)}.", BackupHeadline.Tone.Good,
        )
    }
}

private fun isCharging(ctx: Context) = ctx.getSystemService(BatteryManager::class.java).isCharging

/** Which phone folders back up, in a few words. */
fun foldersSummary(s: Settings): String = when {
    s.buckets.size == 1 -> "1 folder backs up"
    s.buckets.isNotEmpty() -> "${s.buckets.size} folders back up"
    s.autoFolders -> "Camera and screenshots, once there are photos"
    else -> "None chosen: nothing backs up"
}

@Composable
fun toneColor(t: BackupHeadline.Tone): Color {
    val extra = LocalExtraColors.current
    return when (t) {
        BackupHeadline.Tone.Good -> extra.success
        BackupHeadline.Tone.Busy -> MaterialTheme.colorScheme.primary
        BackupHeadline.Tone.Waiting -> MaterialTheme.colorScheme.onSurfaceVariant
        BackupHeadline.Tone.Problem -> extra.warning
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BackupStatusScreen() {
    val ctx = LocalContext.current
    val g = ctx.graph
    val s = g.settings
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    val headline = rememberBackupHeadline()
    val progress by g.backup.progress.collectAsStateWithLifecycle()
    val queue by g.backup.queue.collectAsStateWithLifecycle()
    val device by g.backup.device.collectAsStateWithLifecycle()
    val running by g.backup.running.collectAsStateWithLifecycle()
    val outcome by g.backup.outcome.collectAsStateWithLifecycle()
    // "Back up now" (or Retry): what it's doing, then how the pass it started ended. That stays a
    // little while (longer for a problem); after that the card above says it all.
    var tappedAt by remember { mutableLongStateOf(0L) }
    var startText by remember { mutableStateOf("") }
    // The first pass to end after the tap answers it (when Wi-Fi returns, a waiting pass may run
    // first and do the work; a second one would only say there's nothing left).
    var result by remember { mutableStateOf<BackupRunner.Outcome?>(null) }
    LaunchedEffect(outcome) {
        val o = outcome
        if (result == null && tappedAt > 0 && o != null && o.startedAt >= tappedAt) result = o
    }
    LaunchedEffect(result) {
        val r = result ?: return@LaunchedEffect
        delay(if (r.problem) 20_000 else 8_000)
        tappedAt = 0
        result = null
    }
    fun started(text: String) {
        tappedAt = System.currentTimeMillis()
        startText = text
        result = null
    }
    val shown = result
    val note: Pair<String, Boolean>? = when {
        tappedAt == 0L -> null
        shown != null -> shown.message to shown.problem
        progress != null -> "It keeps going if you leave the app." to false
        running -> null // the card says it's checking
        !s.backupMobileData && !isUnmetered(ctx) -> "Starts as soon as Wi-Fi connects (backups don't use mobile data; see Settings)." to false
        else -> startText to false
    }
    val idle = progress == null && !running && (tappedAt == 0L || shown != null)

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Backup") },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
            )
        },
    ) { pad ->
        Column(
            Modifier.padding(pad).fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Tokens.Space.lg),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.md),
        ) {
            val tone = toneColor(headline.tone)
            Surface(color = tone.copy(alpha = 0.12f), shape = MaterialTheme.shapes.large, modifier = Modifier.fillMaxWidth()) {
                Column(Modifier.padding(Tokens.Space.lg), verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.md)) {
                        Icon(headline.icon, null, Modifier.size(32.dp), tint = tone)
                        Text(headline.title, style = MaterialTheme.typography.titleLarge)
                    }
                    Text(headline.detail, style = MaterialTheme.typography.bodyMedium)
                    progress?.let { p ->
                        if (p.bytesTotal > 0uL) LinearProgressIndicator(progress = { (p.bytesDone.toDouble() / p.bytesTotal.toDouble()).toFloat() }, modifier = Modifier.fillMaxWidth())
                        else LinearProgressIndicator(Modifier.fillMaxWidth())
                    }
                    val small = listOfNotNull(
                        if (headline.tone != BackupHeadline.Tone.Good && s.lastBackupAt > 0) "Fully backed up ${relativeTime(s.lastBackupAt)}" else null,
                        device?.let { "${grouped(it.backedUpCount)} from this phone on your PC" },
                    ).joinToString(" · ")
                    if (small.isNotEmpty()) {
                        Text(small, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                Button(enabled = idle, onClick = { started("Starting… It keeps going if you leave the app."); Scheduler.backUpNow(ctx) }) {
                    Icon(Icons.Outlined.PlayArrow, null)
                    Text(" Back up now")
                }
                val failed = queue?.failed ?: 0uL
                if (failed > 0uL) {
                    FilledTonalButton(enabled = idle, onClick = {
                        scope.launch {
                            val n = withContext(Dispatchers.IO) { runCatching { g.core.retryFailed() }.getOrDefault(0uL) }
                            g.backup.refreshQueue()
                            started("Trying ${plural(n, "file")} again…")
                            Scheduler.backUpNow(ctx)
                        }
                    }) { Text("Retry ${grouped(failed)} failed") }
                }
            }
            note?.let { (text, problem) -> Notice(text, warning = problem) }

            val q = queue
            OutlinedCard(Modifier.fillMaxWidth()) {
                Stat("On this phone and backed up", grouped(q?.done ?: 0uL))
                Stat("Waiting", grouped(q?.pending ?: 0uL) + if ((q?.pendingBytes ?: 0uL) > 0uL) " · ${formatBytes(q!!.pendingBytes.toLong())}" else "")
                if ((q?.failed ?: 0uL) > 0uL) Stat("Couldn't back up", grouped(q!!.failed) + (q.lastError?.let { "\n$it" } ?: ""))
            }

            Text("Settings", style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(top = Tokens.Space.sm))
            OutlinedCard(Modifier.fillMaxWidth()) {
                ListItem(
                    leadingContent = { Icon(Icons.Outlined.Folder, null) },
                    headlineContent = { Text("Phone folders") },
                    supportingContent = { Text(foldersSummary(s)) },
                    modifier = Modifier.clickable { nav.navigate("phone-folders") },
                )
                ListItem(
                    leadingContent = { Icon(Icons.Outlined.Tune, null) },
                    headlineContent = { Text("When to back up") },
                    supportingContent = {
                        Text((if (s.backupMobileData) "Wi-Fi or mobile data" else "Wi-Fi only") + (if (s.backupChargingOnly) " · only while charging" else " · any battery level"))
                    },
                    modifier = Modifier.clickable { nav.navigate("settings") },
                )
                ListItem(
                    leadingContent = { Icon(Icons.Outlined.BatteryAlert, null) },
                    headlineContent = { Text("Battery checklist") },
                    supportingContent = { Text(if (isBatteryExempt(ctx)) "Background use allowed" else "Background use is limited: backups may stall") },
                    modifier = Modifier.clickable { nav.navigate("battery") },
                )
                ListItem(
                    leadingContent = { Icon(Icons.Outlined.PhoneAndroid, null) },
                    headlineContent = { Text("On this phone") },
                    supportingContent = { Text("See what's backed up, and free up space") },
                    modifier = Modifier.clickable { nav.navigate("phone") },
                )
            }
            Box(Modifier.navigationBarsPadding().padding(bottom = Tokens.Space.lg))
        }
    }
}

@Composable
private fun Stat(label: String, value: String) {
    ListItem(overlineContent = { Text(label) }, headlineContent = { Text(value) })
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PhoneFoldersScreen() {
    val ctx = LocalContext.current
    val nav = LocalNav.current
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Phone folders") },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
            )
        },
    ) { pad ->
        Column(Modifier.padding(pad).verticalScroll(rememberScrollState()).padding(Tokens.Space.lg)) {
            PhoneFolderPicker(saveLabel = "Save", emptyLabel = "Save: nothing backs up") {
                Scheduler.reschedule(ctx)
                nav.popBackStack()
            }
        }
    }
}

/** "On this phone": the phone's own photos with backed-up badges, and Free up space. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PhoneScreen() {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    var items by remember { mutableStateOf<List<PhoneItem>?>(null) }
    var backedUp by remember { mutableStateOf<Map<String, Boolean>>(emptyMap()) }
    var reload by remember { mutableIntStateOf(0) }
    var freeing by remember { mutableStateOf(false) }
    val selection = remember { mutableStateMapOf<String, PhoneItem>() }
    var busy by remember { mutableStateOf<String?>(null) }
    var message by remember { mutableStateOf<String?>(null) }
    var confirm by remember { mutableStateOf<List<PhoneItem>?>(null) }
    var pendingDelete by remember { mutableStateOf<List<PhoneItem>>(emptyList()) }

    LaunchedEffect(reload) {
        val list = withContext(Dispatchers.IO) { runCatching { PhoneMedia.phoneItems(ctx, g.settings.buckets) }.getOrDefault(emptyList()) }
        val flags = withContext(Dispatchers.IO) {
            runCatching { list.chunked(1000).flatMap { c -> g.core.backedUp(c.map { it.localId }) } }.getOrDefault(emptyList())
        }
        backedUp = list.zip(flags) { i, f -> i.localId to f }.toMap()
        items = list
    }

    val deleter = rememberLauncherForActivityResult(ActivityResultContracts.StartIntentSenderForResult()) { r ->
        if (r.resultCode == Activity.RESULT_OK) {
            message = "Freed ${formatBytes(pendingDelete.sumOf { it.size })} on this phone. Your PC keeps its copies."
            selection.clear()
            freeing = false
            reload++
        } else {
            message = "Nothing was deleted."
        }
    }

    fun verifyAndDelete(chosen: List<PhoneItem>) {
        busy = "Checking with your PC that it still has these…"
        scope.launch {
            try {
                val verified = g.core.verifyForFreeUp(chosen.map { it.localId }).toSet()
                val ok = chosen.filter { it.localId in verified }
                val kept = chosen.size - ok.size
                if (ok.isEmpty()) {
                    message = "Your PC couldn't confirm these files yet, so nothing was deleted."
                } else {
                    pendingDelete = ok
                    if (kept > 0) message = "${plural(kept, "file")} couldn't be confirmed on your PC, so ${if (kept == 1) "it stays" else "they stay"} on this phone."
                    val request = MediaStore.createDeleteRequest(ctx.contentResolver, ok.map { it.uri })
                    deleter.launch(IntentSenderRequest.Builder(request.intentSender).build())
                }
            } catch (e: FfiException) {
                g.session.check(e)
                message = e.plain()
            } finally {
                busy = null
            }
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(if (freeing) "${selection.size} selected" else "On this phone") },
                navigationIcon = {
                    IconButton(onClick = { if (freeing) { freeing = false; selection.clear() } else nav.popBackStack() }) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, if (freeing) "Cancel" else "Back")
                    }
                },
                actions = {
                    if (!freeing) TextButton(onClick = { freeing = true }) { Text("Free up space") }
                    else TextButton(onClick = {
                        items.orEmpty().filter { backedUp[it.localId] == true }.forEach { selection[it.localId] = it }
                    }) { Text("Select backed up") }
                },
            )
        },
        bottomBar = {
            if (freeing) {
                Surface(tonalElevation = 3.dp) {
                    Column(Modifier.fillMaxWidth().navigationBarsPadding().padding(Tokens.Space.md)) {
                        Text(
                            "Deletes only the phone copies your PC confirms it still has. Android asks once to confirm.",
                            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Button(
                            enabled = selection.isNotEmpty() && busy == null,
                            onClick = { confirm = selection.values.toList() },
                            modifier = Modifier.fillMaxWidth().padding(top = Tokens.Space.sm),
                        ) { Text("Free up ${formatBytes(selection.values.sumOf { it.size })}") }
                    }
                }
            }
        },
    ) { pad ->
        val list = items
        Column(Modifier.padding(pad)) {
            busy?.let { Notice(it, modifier = Modifier.padding(Tokens.Space.md)) }
            message?.let { Notice(it, modifier = Modifier.padding(horizontal = Tokens.Space.md, vertical = Tokens.Space.xs)) }
            when {
                list == null -> Loading()
                g.settings.buckets.isEmpty() -> StateMessage(Icons.Outlined.Folder, "No phone folders chosen", "Choose which folders back up first.", action = "Choose folders") { nav.navigate("phone-folders") }
                list.isEmpty() -> StateMessage(Icons.Outlined.PhoneAndroid, "Nothing here", "The folders you chose have no photos or videos.")
                else -> {
                    var width by remember { mutableIntStateOf(1080) }
                    val px = cellPx(width, 4)
                    val extra = LocalExtraColors.current
                    LazyVerticalGrid(
                        columns = GridCells.Fixed(4),
                        horizontalArrangement = Arrangement.spacedBy(Tokens.Grid.gap),
                        verticalArrangement = Arrangement.spacedBy(Tokens.Grid.gap),
                        contentPadding = PaddingValues(bottom = Tokens.Space.xl),
                        modifier = Modifier.fillMaxSize().onSizeChanged { width = it.width },
                    ) {
                        itemsIndexed(list, key = { _, it -> it.localId }) { _, item ->
                            val done = backedUp[item.localId] == true
                            val selected = selection.containsKey(item.localId)
                            Box(
                                Modifier.aspectRatio(1f)
                                    .clickable(interactionSource = null, indication = PhotoPress, enabled = freeing && done) {
                                        if (selected) selection.remove(item.localId) else selection[item.localId] = item
                                    }
                                    .semantics { contentDescription = (if (item.isVideo) "Video" else "Photo") + if (done) ", backed up" else ", not backed up yet" },
                            ) {
                                AsyncImage(LocalThumb(item.uri, px), null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
                                Icon(
                                    if (done) Icons.Filled.CloudDone else Icons.Outlined.CloudUpload,
                                    null,
                                    Modifier.align(Alignment.BottomEnd).padding(Tokens.Space.xs).size(20.dp),
                                    tint = if (done) extra.success else Color.White,
                                )
                                if (freeing && done) SelectionMark(selected, Modifier.align(Alignment.TopStart))
                            }
                        }
                    }
                }
            }
        }
    }

    confirm?.let { chosen ->
        DangerConfirm(
            title = "Free up ${formatBytes(chosen.sumOf { it.size })}?",
            text = "Deletes ${plural(chosen.size, "file")} from this phone. Your PC checks each one first: " +
                "only copies it confirms are removed here, and your PC keeps everything.",
            confirm = "Check and free up",
            onConfirm = {
                confirm = null
                verifyAndDelete(chosen)
            },
            onDismiss = { confirm = null },
        )
    }
}
