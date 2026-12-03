package io.github.rockenrooster.cloudform.ui.backup

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.BatteryManager
import android.os.SystemClock
import android.provider.MediaStore
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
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
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.CloudDone
import androidx.compose.material.icons.filled.PlayArrow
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
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coil3.compose.AsyncImage
import io.github.rockenrooster.cloudform.core.BackupPhase
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.MonthCount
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
import io.github.rockenrooster.cloudform.ui.LocalSnack
import io.github.rockenrooster.cloudform.ui.LocalChrome
import androidx.compose.runtime.DisposableEffect
import io.github.rockenrooster.cloudform.ui.PhotoPress
import io.github.rockenrooster.cloudform.ui.StateMessage
import io.github.rockenrooster.cloudform.ui.formatBytes
import io.github.rockenrooster.cloudform.ui.formatDay
import io.github.rockenrooster.cloudform.ui.gallery.CELL
import io.github.rockenrooster.cloudform.ui.gallery.HEADER
import io.github.rockenrooster.cloudform.ui.gallery.Scrubber
import io.github.rockenrooster.cloudform.ui.gallery.SectionHeader
import io.github.rockenrooster.cloudform.ui.gallery.SelectionBar
import io.github.rockenrooster.cloudform.ui.gallery.SelectionMark
import io.github.rockenrooster.cloudform.ui.gallery.pickGround
import io.github.rockenrooster.cloudform.ui.gallery.pickInset
import io.github.rockenrooster.cloudform.ui.gallery.rememberPick
import io.github.rockenrooster.cloudform.ui.PictureMark
import io.github.rockenrooster.cloudform.ui.VideoBadge
import io.github.rockenrooster.cloudform.ui.ListItem
import androidx.compose.material3.ButtonDefaults
import io.github.rockenrooster.cloudform.ui.gallery.TimelineLayout
import io.github.rockenrooster.cloudform.ui.gallery.cellPx
import io.github.rockenrooster.cloudform.ui.gallery.dragSelect
import io.github.rockenrooster.cloudform.ui.gallery.pinchColumns
import io.github.rockenrooster.cloudform.ui.gallery.pinchScale
import io.github.rockenrooster.cloudform.ui.gallery.rememberGridPinch
import io.github.rockenrooster.cloudform.ui.grouped
import io.github.rockenrooster.cloudform.ui.isUnmetered
import io.github.rockenrooster.cloudform.ui.onboarding.Notice
import io.github.rockenrooster.cloudform.ui.onboarding.PhoneFolderPicker
import io.github.rockenrooster.cloudform.ui.onboarding.isBatteryExempt
import io.github.rockenrooster.cloudform.ui.plural
import io.github.rockenrooster.cloudform.ui.relativeTime
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.work.BackupRunner
import io.github.rockenrooster.cloudform.work.STALL_MS
import io.github.rockenrooster.cloudform.work.Scheduler
import java.time.Instant
import java.time.YearMonth
import java.time.ZoneId
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * What the backup is doing right now, in plain words. Shared by the status screen and the Photos top bar.
 * [progress] is how far an upload is (0 to 1), when that's known.
 */
data class BackupHeadline(val icon: ImageVector, val title: String, val detail: String, val tone: Tone, val progress: Float? = null) {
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
            progress = when {
                p.bytesTotal > 0uL -> (p.bytesDone.toDouble() / p.bytesTotal.toDouble()).toFloat().coerceIn(0f, 1f)
                p.total > 0uL -> (p.done.toDouble() / p.total.toDouble()).toFloat().coerceIn(0f, 1f)
                else -> null
            },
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
    // Upload speed and time left: measured from where this upload was when it started sending.
    var mark by remember { mutableStateOf<Pair<Long, Long>?>(null) }
    val uploading = progress?.phase == BackupPhase.UPLOADING
    LaunchedEffect(uploading) { mark = progress?.takeIf { uploading }?.let { SystemClock.elapsedRealtime() to it.bytesDone.toLong() } }
    val pace = progress?.let { p ->
        mark?.let { m -> pace(p.bytesDone.toLong() - m.second, SystemClock.elapsedRealtime() - m.first, (p.bytesTotal.toLong() - p.bytesDone.toLong()).coerceAtLeast(0)) }
    }
    val bar = TopAppBarDefaults.pinnedScrollBehavior()

    Scaffold(
        modifier = Modifier.nestedScroll(bar.nestedScrollConnection),
        topBar = {
            TopAppBar(
                title = { Text("Backup") },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
                scrollBehavior = bar,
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
                    pace?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                    if (headline.tone != BackupHeadline.Tone.Good && s.lastBackupAt > 0) {
                        Text("Fully backed up ${relativeTime(s.lastBackupAt)}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
            // Backups stall when Android stops the app: say so up here, with the way to fix it.
            if (!isBatteryExempt(ctx)) {
                Surface(color = LocalExtraColors.current.warning.copy(alpha = 0.14f), shape = MaterialTheme.shapes.large, modifier = Modifier.fillMaxWidth()) {
                    Row(Modifier.padding(Tokens.Space.md), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.md)) {
                        Icon(Icons.Outlined.BatteryAlert, null, tint = LocalExtraColors.current.warning)
                        Column(Modifier.weight(1f)) {
                            Text("Android may stop backups", style = MaterialTheme.typography.titleSmall)
                            Text("Background use is limited for Cloudform, so new photos can wait until you open the app.", style = MaterialTheme.typography.bodySmall)
                        }
                        FilledTonalButton(onClick = { nav.navigate("battery") }) { Text("Fix") }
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
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                StatTile(grouped(q?.done ?: 0uL), "backed up from this phone's folders", Modifier.weight(1f))
                StatTile(
                    grouped(q?.pending ?: 0uL),
                    if ((q?.pendingBytes ?: 0uL) > 0uL) "waiting · ${formatBytes(q!!.pendingBytes.toLong())}" else "waiting",
                    Modifier.weight(1f),
                )
                if ((q?.failed ?: 0uL) > 0uL) StatTile(grouped(q!!.failed), "couldn't back up", Modifier.weight(1f), problem = true)
            }
            q?.lastError?.takeIf { (q.failed) > 0uL }?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            // The PC counts files that came from this phone; ones it already had weren't copied again.
            device?.takeIf { it.backedUpCount != (q?.done ?: 0uL) }?.let { d ->
                Text(
                    "Your PC holds ${plural(d.backedUpCount, "file")} that came from this phone. Photos it already had aren't copied twice, so the numbers can differ.",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            Text("Settings", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary, modifier = Modifier.padding(top = Tokens.Space.sm))
            Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.large, modifier = Modifier.fillMaxWidth()) { Column {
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
                    modifier = Modifier.clickable { nav.navigate("settings/backup") },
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
            } }
            Box(Modifier.navigationBarsPadding().padding(bottom = Tokens.Space.lg))
        }
    }
}

/** One number that matters, big, with what it counts under it. */
@Composable
private fun StatTile(value: String, label: String, modifier: Modifier = Modifier, problem: Boolean = false) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.large, modifier = modifier) {
        Column(Modifier.padding(Tokens.Space.md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.xxs)) {
            Text(value, style = MaterialTheme.typography.headlineMedium, color = if (problem) LocalExtraColors.current.warning else MaterialTheme.colorScheme.onSurface)
            Text(label, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

/** "2.1 MB/s · about 3 min left", once there's been enough of an upload to tell. */
internal fun pace(sent: Long, elapsedMs: Long, left: Long): String? {
    if (elapsedMs < 3_000 || sent <= 0) return null
    val perSecond = sent * 1000 / elapsedMs
    if (perSecond <= 0) return null
    val seconds = left / perSecond
    val time = when {
        seconds < 60 -> "less than a minute left"
        seconds < 3600 -> "about ${(seconds + 30) / 60} min left"
        else -> "about ${seconds / 3600} h ${(seconds % 3600) / 60} min left"
    }
    return "${formatBytes(perSecond)}/s · $time"
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PhoneFoldersScreen() {
    val ctx = LocalContext.current
    val nav = LocalNav.current
    val bar = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(bar.nestedScrollConnection),
        topBar = {
            TopAppBar(
                scrollBehavior = bar,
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

/**
 * "On this phone": the phone's own photos by month, each marked backed up or not, with the gallery's
 * gestures (pinch, long-press + drag to pick, the scrubber). Picking backed-up ones frees their space.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PhoneScreen() {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val snack = LocalSnack.current
    var items by remember { mutableStateOf<List<PhoneItem>?>(null) }
    var backedUp by remember { mutableStateOf<Set<String>>(emptySet()) }
    var reload by remember { mutableIntStateOf(0) }
    val selection = remember { mutableStateMapOf<String, Boolean>() }
    val freeUp = rememberFreeUp(onFreed = {
        selection.clear()
        reload++
    })

    LaunchedEffect(reload) {
        val (list, done) = loadPhoneItems(ctx, g.settings.buckets)
        backedUp = done
        items = list
    }
    // A backup pass just ended: what's backed up may have changed.
    LaunchedEffect(Unit) { g.backup.outcome.drop(1).collect { reload++ } }

    val list = items.orEmpty()
    val byId = remember(list) { list.associateBy { it.localId } }
    val layout = remember(list) { phoneLayout(list) }
    val freeable = remember(list, backedUp) { list.filter { it.localId in backedUp } }
    val picked = selection.keys.mapNotNull { byId[it] }
    val selecting = selection.isNotEmpty()
    fun pickAll() = freeable.forEach { selection[it.localId] = true }

    val bar = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(bar.nestedScrollConnection),
        topBar = {
            if (!selecting) {
                TopAppBar(
                    scrollBehavior = bar,
                    title = { Text("On this phone") },
                    navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
                    actions = { TextButton(enabled = freeable.isNotEmpty() && freeUp.busy == null, onClick = ::pickAll) { Text("Free up space") } },
                )
            } else {
                PickingBar(picked.size, all = picked.size >= freeable.size, onClear = { selection.clear() }, onAll = ::pickAll)
            }
        },
        bottomBar = {
            if (selecting) {
                PickingActions {
                    Button(
                        enabled = picked.isNotEmpty() && freeUp.busy == null,
                        onClick = { freeUp.ask(picked) },
                        modifier = Modifier.fillMaxWidth(),
                    ) { Text("Free up ${formatBytes(picked.sumOf { it.size })}") }
                }
            }
        },
    ) { pad ->
        Column(Modifier.padding(pad)) {
            freeUp.Notices()
            when {
                items == null -> Loading()
                g.settings.buckets.isEmpty() -> StateMessage(Icons.Outlined.Folder, "No phone folders chosen", "Choose which folders back up first.", action = "Choose folders") { nav.navigate("phone-folders") }
                list.isEmpty() -> StateMessage(Icons.Outlined.PhoneAndroid, "Nothing here", "The folders you chose have no photos or videos.")
                else -> {
                    Summary(
                        listOfNotNull(
                            plural(list.size, "photo or video", "photos and videos"),
                            "${grouped(freeable.size.toLong())} backed up",
                            freeable.takeIf { it.isNotEmpty() }?.let { "${formatBytes(it.sumOf { i -> i.size })} can be freed" },
                        ).joinToString(" · "),
                    )
                    PhoneGrid(
                        list, layout, backedUp, selection,
                        canPick = { it.localId in backedUp },
                        cantPick = "Not backed up yet, so it stays on this phone.",
                        onOpen = { openOnPhone(ctx, it) { m -> snack.show(m) } },
                    )
                }
            }
        }
    }
}

/** The phone's items in [buckets] (newest first) and which of them are on the PC. */
internal suspend fun loadPhoneItems(ctx: Context, buckets: Set<String>): Pair<List<PhoneItem>, Set<String>> = withContext(Dispatchers.IO) {
    val g = ctx.graph
    val list = runCatching { PhoneMedia.phoneItems(ctx, buckets) }.getOrDefault(emptyList())
    val flags = runCatching { list.chunked(1000).flatMap { c -> g.core.backedUp(c.map { it.localId }) } }.getOrDefault(emptyList())
    list to list.zip(flags).filter { it.second }.mapTo(HashSet()) { it.first.localId }
}

/** Opens a phone photo or video in the phone's own viewer ([say] tells when nothing can). */
internal fun openOnPhone(ctx: Context, item: PhoneItem, say: (String) -> Unit) {
    val view = Intent(Intent.ACTION_VIEW)
        .setDataAndType(item.uri, if (item.isVideo) "video/*" else "image/*")
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    runCatching { ctx.startActivity(view) }.onFailure { say("No app on this phone can open it.") }
}

/** A quiet line of totals over a phone grid. It stays while picking, so the grid never jumps. */
@Composable
internal fun Summary(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = Tokens.Space.md, vertical = Tokens.Space.xs),
    )
}

/** The top bar while phone photos are picked: how many, clear, and select all (or none). */
@Composable
internal fun PickingBar(count: Int, all: Boolean, onClear: () -> Unit, onAll: () -> Unit) {
    SelectionBar(count, onClear) {
        TextButton(onClick = { if (all) onClear() else onAll() }, colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.onSecondaryContainer)) {
            Text(if (all) "Select none" else "Select all")
        }
    }
}

/** The bar under picked phone photos: what freeing does, then the buttons. */
@Composable
internal fun PickingActions(content: @Composable () -> Unit) {
    val chrome = LocalChrome.current
    DisposableEffect(Unit) {
        chrome.selectionBars++ // snackbars sit above this bar, not over its buttons
        onDispose { chrome.selectionBars-- }
    }
    Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
        Column(
            Modifier.fillMaxWidth().navigationBarsPadding().padding(Tokens.Space.md),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm),
        ) { content() }
    }
}

/**
 * Freeing phone space: confirm, let the PC check it still has each file, then Android's own delete
 * prompt. Only copies the PC confirms are removed; the PC keeps everything.
 */
@Stable
internal class FreeUp {
    var busy by mutableStateOf<String?>(null)
    var message by mutableStateOf<String?>(null)
    var asking by mutableStateOf<List<PhoneItem>?>(null)

    fun ask(chosen: List<PhoneItem>) {
        asking = chosen
    }

    @Composable
    fun Notices() {
        busy?.let { Notice(it, modifier = Modifier.padding(Tokens.Space.md)) }
        message?.let { Notice(it, modifier = Modifier.padding(horizontal = Tokens.Space.md, vertical = Tokens.Space.xs)) }
    }
}

@Composable
internal fun rememberFreeUp(onFreed: () -> Unit): FreeUp {
    val ctx = LocalContext.current
    val g = ctx.graph
    val scope = rememberCoroutineScope()
    val f = remember { FreeUp() }
    val freed by rememberUpdatedState(onFreed)
    var pending by remember { mutableStateOf<List<PhoneItem>>(emptyList()) }
    val deleter = rememberLauncherForActivityResult(ActivityResultContracts.StartIntentSenderForResult()) { r ->
        if (r.resultCode == Activity.RESULT_OK) {
            f.message = "Freed ${formatBytes(pending.sumOf { it.size })} on this phone. Your PC keeps its copies."
            freed()
        } else {
            f.message = "Nothing was deleted."
        }
    }
    f.asking?.let { chosen ->
        DangerConfirm(
            title = "Free up ${formatBytes(chosen.sumOf { it.size })}?",
            text = "Deletes ${plural(chosen.size, "file")} from this phone. Your PC checks each one first: " +
                "only copies it confirms are removed here, and your PC keeps everything.",
            confirm = "Check and free up",
            onConfirm = {
                f.asking = null
                f.busy = "Checking with your PC that it still has these…"
                f.message = null
                scope.launch {
                    try {
                        val verified = g.core.verifyForFreeUp(chosen.map { it.localId }).toSet()
                        val ok = chosen.filter { it.localId in verified }
                        val kept = chosen.size - ok.size
                        if (ok.isEmpty()) {
                            f.message = "Your PC couldn't confirm these files yet, so nothing was deleted."
                        } else {
                            pending = ok
                            if (kept > 0) f.message = "${plural(kept, "file")} couldn't be confirmed on your PC, so ${if (kept == 1) "it stays" else "they stay"} on this phone."
                            val request = MediaStore.createDeleteRequest(ctx.contentResolver, ok.map { it.uri })
                            deleter.launch(IntentSenderRequest.Builder(request.intentSender).build())
                        }
                    } catch (e: FfiException) {
                        g.session.check(e)
                        f.message = e.plain()
                    } finally {
                        f.busy = null
                    }
                }
            },
            onDismiss = { f.asking = null },
        )
    }
    return f
}

/** Month sections over the phone's items (newest first, as [PhoneMedia.phoneItems] sorts them). */
internal fun phoneLayout(items: List<PhoneItem>): TimelineLayout {
    val zone = ZoneId.systemDefault()
    val months = ArrayList<MonthCount>()
    var key = ""
    var n = 0uL
    for (i in items) {
        val k = YearMonth.from(Instant.ofEpochMilli(i.takenAt).atZone(zone)).toString()
        if (k != key) {
            if (n > 0uL) months += MonthCount(key, n)
            key = k
            n = 0uL
        }
        n++
    }
    if (n > 0uL) months += MonthCount(key, n)
    return TimelineLayout(months)
}

/**
 * A grid of phone photos with backed-up marks and the gallery's gestures. Only [canPick] ones can be
 * picked (the rest are dimmed while picking; tapping one says [cantPick]).
 */
@Composable
internal fun PhoneGrid(
    list: List<PhoneItem>,
    layout: TimelineLayout,
    backedUp: Set<String>,
    selection: MutableMap<String, Boolean>,
    canPick: (PhoneItem) -> Boolean,
    cantPick: String,
    onOpen: (PhoneItem) -> Unit,
) {
    val snack = LocalSnack.current
    val haptics = LocalHapticFeedback.current
    val state = rememberLazyGridState()
    val pinch = rememberGridPinch(state)
    val columns = pinch.columns
    var width by remember { mutableIntStateOf(1080) }
    val px = cellPx(width, columns)
    val selecting = selection.isNotEmpty()
    val pick by rememberUpdatedState(canPick)
    Box(Modifier.fillMaxSize().clipToBounds()) {
        LazyVerticalGrid(
            columns = GridCells.Fixed(columns),
            state = state,
            horizontalArrangement = Arrangement.spacedBy(Tokens.Grid.gap),
            verticalArrangement = Arrangement.spacedBy(Tokens.Grid.gap),
            contentPadding = PaddingValues(bottom = Tokens.Space.xl),
            modifier = Modifier.fillMaxSize().onSizeChanged { width = it.width }
                .pinchColumns(pinch)
                .dragSelect(state, selection, haptics, layout to backedUp) { i ->
                    if (layout.isHeader(i)) null else list.getOrNull(layout.itemOfEntry(i))?.takeIf(pick)?.localId
                }
                .pinchScale(pinch),
        ) {
            items(
                count = layout.totalEntries,
                key = layout::key,
                span = { if (layout.isHeader(it)) GridItemSpan(maxLineSpan) else GridItemSpan(1) },
                contentType = { if (layout.isHeader(it)) HEADER else CELL },
            ) { entry ->
                val m = layout.monthOfEntry(entry)
                if (layout.starts[m] == entry) {
                    val end = if (m + 1 < layout.starts.size) layout.itemStarts[m + 1] else layout.totalItems
                    val month = list.subList(layout.itemStarts[m], end).filter(canPick)
                    val all = month.isNotEmpty() && month.all { selection.containsKey(it.localId) }
                    SectionHeader(layout.labels[m], picked = if (selecting && month.isNotEmpty()) all else null) {
                        if (all) month.forEach { selection.remove(it.localId) } else month.forEach { selection[it.localId] = true }
                    }
                } else {
                    val item = list[layout.itemOfEntry(entry)]
                    val ok = canPick(item)
                    PhoneCell(
                        item, item.localId in backedUp, px, selecting, ok,
                        selected = selection.containsKey(item.localId),
                        onClick = {
                            when {
                                !selecting -> onOpen(item)
                                ok -> if (selection.remove(item.localId) == null) selection[item.localId] = true
                                else -> snack.show(cantPick)
                            }
                        },
                        onLongClick = if (ok) ({ selection[item.localId] = true }) else null,
                    )
                }
            }
        }
        Scrubber(state, layout, Modifier.align(Alignment.TopEnd))
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun PhoneCell(
    item: PhoneItem,
    done: Boolean,
    px: Int,
    selecting: Boolean,
    canPick: Boolean,
    selected: Boolean,
    onClick: () -> Unit,
    onLongClick: (() -> Unit)?,
) {
    val extra = LocalExtraColors.current
    val pick = rememberPick(selecting && canPick, selected)
    Box(
        Modifier.aspectRatio(1f)
            .pickGround(pick, MaterialTheme.colorScheme.secondaryContainer)
            .combinedClickable(interactionSource = null, indication = PhotoPress, hapticFeedbackEnabled = false, onLongClick = onLongClick, onClick = onClick)
            .semantics {
                contentDescription = (if (item.isVideo) "Video" else "Photo") + ", " + formatDay(item.takenAt, null) +
                    if (done) ", backed up" else ", not backed up"
                if (selecting && canPick) this.selected = selected
            },
    ) {
        Box(Modifier.fillMaxSize().pickInset(pick).background(MaterialTheme.colorScheme.surfaceContainer)) {
            AsyncImage(LocalThumb(item.uri, px), null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
            if (item.isVideo) VideoBadge(item.durationMs, Modifier.align(Alignment.TopEnd))
            if (selecting && !canPick) Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.5f)))
            PictureMark(
                if (done) Icons.Filled.CloudDone else Icons.Outlined.CloudUpload,
                if (done) extra.success else Color.White,
                Modifier.align(Alignment.BottomEnd),
            )
        }
        if (selecting && canPick) SelectionMark(selected, Modifier.align(Alignment.TopStart))
    }
}
