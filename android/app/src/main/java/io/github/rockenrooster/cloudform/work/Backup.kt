package io.github.rockenrooster.cloudform.work

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import android.util.Log
import androidx.annotation.RequiresApi
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.ForegroundInfo
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import io.github.rockenrooster.cloudform.BuildConfig
import io.github.rockenrooster.cloudform.Graph
import io.github.rockenrooster.cloudform.MainActivity
import io.github.rockenrooster.cloudform.R
import io.github.rockenrooster.cloudform.core.BackupListener
import io.github.rockenrooster.cloudform.core.BackupPhase
import io.github.rockenrooster.cloudform.core.BackupProgress
import io.github.rockenrooster.cloudform.core.BackupResult
import io.github.rockenrooster.cloudform.core.DeviceState
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.QueueState
import io.github.rockenrooster.cloudform.core.ServerAlert
import io.github.rockenrooster.cloudform.data.MediaAccess
import io.github.rockenrooster.cloudform.data.MediaOpener
import io.github.rockenrooster.cloudform.data.FileUploads
import io.github.rockenrooster.cloudform.data.PhoneFolders
import io.github.rockenrooster.cloudform.data.PhoneMedia
import io.github.rockenrooster.cloudform.data.Settings
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.text.grouped
import io.github.rockenrooster.cloudform.text.plural
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.time.Duration
import java.util.concurrent.TimeUnit
import android.os.BatteryManager
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.ProcessLifecycleOwner
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.flow.combine
import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.isUnmetered
import io.github.rockenrooster.cloudform.text.relativeTime

private const val TAG = "Backup"
internal const val DAY = 24 * 60 * 60 * 1000L
const val STALL_MS = 3 * DAY

/**
 * One backup pass, shared by every trigger (periodic work, new-media trigger, "Back up now"):
 * heartbeat + alerts, MediaStore generation delta → enqueue, then upload. Safe to stop at any time:
 * the core resumes from the last confirmed chunk.
 */
class BackupRunner(private val g: Graph) {
    private val mutex = Mutex()
    private val _progress = MutableStateFlow<BackupProgress?>(null)
    /** Live progress while a run uploads; null when idle. */
    val progress: StateFlow<BackupProgress?> = _progress
    val queue = MutableStateFlow<QueueState?>(null)
    val device = MutableStateFlow<DeviceState?>(null)
    /** A pass is running (checking, scanning or uploading). */
    val running = MutableStateFlow(false)
    /** How the last pass ended, in plain words; "Back up now" shows the one it started. */
    val outcome = MutableStateFlow<Outcome?>(null)

    private val _headline = MutableStateFlow(headlineNow())

    /** What the backup is doing, for every screen that shows it: one source ([watchHeadline]). */
    val headline: StateFlow<BackupHeadline> = _headline

    /**
     * While the app is in front, and only then: new photos and the queue every 5 seconds, and the
     * headline after every change (an upload's progress, the queue, a pass starting or ending).
     */
    fun watchHeadline() {
        val owner = ProcessLifecycleOwner.get()
        owner.lifecycleScope.launch {
            owner.repeatOnLifecycle(Lifecycle.State.STARTED) {
                launch { combine(progress, queue, running) { _, _, _ -> }.collect { refreshHeadline() } }
                while (true) {
                    scan()
                    refreshHeadline()
                    delay(5_000)
                }
            }
        }
    }

    fun refreshHeadline() {
        _headline.value = headlineNow()
    }

    private fun headlineNow(): BackupHeadline {
        val s = g.settings
        val q = queue.value
        val now = System.currentTimeMillis()
        val upload = progress.value?.let {
            Upload(
                it.done.toLong(), it.total.toLong(), it.bytesDone.toLong(), it.bytesTotal.toLong(),
                hashing = it.phase == BackupPhase.HASHING, checking = it.phase == BackupPhase.CHECKING, current = it.current,
            )
        }
        val access = PhoneMedia.access(g.app)
        val facts = BackupFacts(
            seesPhotos = access != MediaAccess.None,
            partial = access == MediaAccess.Partial,
            upload = upload,
            running = running.value,
            pausedReason = s.pausedReason,
            sinceRun = if (s.lastRunAt > 0) now - s.lastRunAt else 0,
            noFolders = s.buckets.isEmpty(),
            autoFolders = s.autoFolders,
            pending = (q?.pending ?: 0uL).toLong(),
            pendingBytes = (q?.pendingBytes ?: 0uL).toLong(),
            failed = (q?.failed ?: 0uL).toLong(),
            lastError = q?.lastError,
            mobileDataAllowed = s.backupMobileData,
            onWifi = isUnmetered(g.app),
            chargingOnly = s.backupChargingOnly,
            charging = g.app.getSystemService(BatteryManager::class.java).isCharging,
            lastRunError = s.lastRunError,
            everBackedUp = s.lastBackupAt > 0,
            checked = relativeTime(s.lastBackupAt),
        )
        return headlineOf(facts, Words.current)
    }
    private var offline = false // set by upload(), read under the mutex

    class Outcome(val startedAt: Long, val message: String, val problem: Boolean)

    /** One pass. False if the PC couldn't be reached with files still to send (try again once online). */
    suspend fun run(): Boolean {
        if (!g.session.isPaired) return true
        return mutex.withLock {
            running.value = true
            try {
                pass()
            } finally {
                running.value = false
            }
        }
    }

    private suspend fun pass(): Boolean {
        offline = false
        val s = g.settings
        val started = System.currentTimeMillis()
        val previousRun = s.lastRunAt
        s.lastRunAt = started
        val status = heartbeat()
        val access = PhoneMedia.access(g.app)
        val canSee = access != MediaAccess.None
        if (canSee) runCatching { enqueueDelta() }.onFailure { Log.w(TAG, "scan failed", it) }
        if (canSee) runCatching { lookForFolders() }.onFailure { Log.w(TAG, "folders", it) }
        refreshQueue()
        val pending = queue.value?.pending ?: 0uL
        val result = if (pending > 0uL && status?.backupReady != false) upload() else null
        refreshQueue()
        val left = queue.value?.pending ?: 0uL
        if (result != null && result.uploaded + result.alreadyThere > 0uL) {
            heartbeat() // the PC's view (backed-up count, last backup) after anything was sent
            if (result.uploaded > 0uL) runCatching { g.syncListing() } // new photos show in Photos without a pull
        }
        // The PC answered and nothing is left to send or stuck: this phone is backed up as of now
        // (not while Android shows it only some photos: the rest never reach the queue).
        if (access == MediaAccess.Full && left == 0uL && (queue.value?.failed ?: 0uL) == 0uL && (status != null || result != null)) {
            s.lastBackupAt = System.currentTimeMillis()
            s.lastRunError = ""
        }
        // Picked phone folders kept backed up: their new and changed files, on the same schedule and rules.
        if (status != null) {
            runCatching {
                PhoneFolders.queueChanges(g.app)
                FileUploads.runAll(g.app)
            }.onFailure { Log.w(TAG, "phone folders", it) }
        }
        val (message, problem) = describe(status, result, pending, left)
        outcome.value = Outcome(started, message, problem)
        checkStall(previousRun)
        // Backups run unseen: say it in a notification too (once a week) while only picked photos can.
        if (access == MediaAccess.Partial && System.currentTimeMillis() - s.partialWarnedAt > 7 * DAY) {
            s.partialWarnedAt = System.currentTimeMillis()
            Notifications.partial(g.app)
        }
        return !offline
    }

    /** The end of a pass in plain words, for "Back up now"; true when something needs attention. */
    private fun describe(status: DeviceState?, result: BackupResult?, pending: ULong, left: ULong): Pair<String, Boolean> {
        val s = g.settings
        val failed = queue.value?.failed ?: 0uL
        return when {
            PhoneMedia.access(g.app) == MediaAccess.None -> "CloudForm can't see your photos. Allow Photos and videos in Settings." to true
            PhoneMedia.access(g.app) == MediaAccess.Partial ->
                "Android lets CloudForm see only the photos you picked, so new ones don't back up. Allow all photos and videos on the Backup screen." to true
            s.buckets.isEmpty() && !s.autoFolders -> "No phone folders are chosen, so nothing backs up. Choose them under Phone folders." to true
            s.buckets.isEmpty() -> "There are no photos on this phone yet. New ones back up on their own." to false
            s.pausedReason.isNotEmpty() -> "${Words.current.pcStart} has paused backups. ${s.pausedReason}" to true
            result == null && pending > 0uL ->
                (if (offline) "Couldn't reach ${Words.current.pc}." else "Couldn't back up. ${s.lastRunError}") +
                    " It tries again by itself (${grouped(pending)} waiting)." to true
            result == null ->
                if (status == null) "Nothing new to back up, but ${Words.current.pc} didn't answer just now." to true
                else "Everything is already in Cloud." to false
            left > 0uL && failed > 0uL -> "${plural(failed, "file")} couldn't back up. ${queue.value?.lastError.orEmpty()}".trim() to true
            left > 0uL -> (if (result.uploaded > 0uL) "Backed up ${grouped(result.uploaded)}, " else "") +
                "${grouped(left)} still to go. It carries on by itself." to false
            result.uploaded > 0uL -> "Backed up ${plural(result.uploaded, "new photo or video", "new photos and videos")}." to false
            else -> "Everything is already in Cloud." to false
        }
    }

    /**
     * Finds new photos now, on the phone alone (no network), so what's waiting shows on screen
     * before a pass can run (no Wi-Fi yet, say). Skipped while a pass runs: it scans anyway.
     */
    suspend fun scan() {
        if (g.session.isPaired && PhoneMedia.access(g.app) != MediaAccess.None && mutex.tryLock()) {
            try {
                runCatching { enqueueDelta() }.onFailure { Log.w(TAG, "scan failed", it) }
            } finally {
                mutex.unlock()
            }
        }
        refreshQueue()
    }

    suspend fun refreshQueue() {
        queue.value = runCatching { withContext(Dispatchers.IO) { g.core.queueState() } }.getOrNull()
    }

    /**
     * What the PC says about this phone (its name, whether its account is an admin's, alerts, app
     * updates), fetched now rather than at the next backup pass: the app just opened, or Settings did.
     */
    suspend fun refreshDevice() {
        if (g.session.isPaired) heartbeat()
    }

    /** Heartbeat: server alerts → notifications, app update, whether the PC can take backups. */
    private suspend fun heartbeat(): DeviceState? {
        val st = try {
            g.core.deviceStatus()
        } catch (e: FfiException) {
            g.session.check(e)
            return null
        }
        device.value = st
        g.settings.admin = st.admin
        g.settings.canEditPhotos = st.canEditPhotos
        g.session.updateAlternates(st.altUrls)
        val s = g.settings
        s.pausedReason = if (st.backupReady) "" else st.backupBlockedReason ?: "Backups can't run right now."
        st.lastBackupAt?.let { if (it > s.lastBackupAt) s.lastBackupAt = it }
        notifyAlerts(st.alerts)
        if ((st.appUpdate?.versionCode ?: 0) > BuildConfig.VERSION_CODE) Scheduler.downloadUpdate(g.app)
        return st
    }

    private fun notifyAlerts(alerts: List<ServerAlert>) {
        val s = g.settings
        val seen = s.notifiedAlerts
        alerts.filter { it.id.toString() !in seen }.forEach { Notifications.alert(g.app, it) }
        s.notifiedAlerts = alerts.map { it.id.toString() }.toSet() // only current ids, so the set never grows
    }

    private suspend fun enqueueDelta() = withContext(Dispatchers.IO) {
        val s = g.settings
        // Photos it couldn't see before (only picked ones, or none) are all behind the scan's saved
        // place: once it sees every photo, the scan starts over (backed-up ones are skipped).
        val access = PhoneMedia.access(g.app)
        if (access == MediaAccess.Full && s.mediaAccess != MediaAccess.Full.name) s.mediaGenerations = emptySet()
        s.mediaAccess = access.name
        val (items, marks) = PhoneMedia.delta(g.app, g.settings)
        items.chunked(2000).forEach { g.core.enqueue(it) } // coarse FFI batches
        g.settings.mediaGenerations = marks
    }

    /** Says once that a folder that came since doesn't back up; looks only when the phone's media changed. */
    private suspend fun lookForFolders() = withContext(Dispatchers.IO) {
        if (PhoneMedia.generations(g.app) == g.settings.foldersLookedAt) return@withContext
        val found = PhoneMedia.lookAtFolders(g.app, g.settings).second
        if (found.isNotEmpty()) Notifications.folders(g.app, found.map { it.name })
    }

    private suspend fun upload(): BackupResult? {
        val s = g.settings
        return try {
            val r = runCore()
            val stopped = r.stoppedReason
            // A stop we caused (cancel, another run) isn't a pause on the PC.
            s.pausedReason = if (stopped == null || stopped.startsWith("Stopped") || stopped.contains("already running")) "" else stopped
            if (r.uploaded + r.alreadyThere > 0uL || r.remaining == 0uL) s.lastBackupAt = System.currentTimeMillis()
            s.lastRunError = ""
            r
        } catch (e: FfiException.Paused) {
            s.pausedReason = e.reason
            null
        } catch (e: FfiException) {
            g.session.check(e)
            s.lastRunError = e.plain()
            offline = e is FfiException.Network
            null
        }
    }

    private suspend fun runCore(): BackupResult {
        // A stopped run winds down at the next chunk; the core runs one backup at a time.
        while (g.core.isBackingUp()) delay(500)
        val listener = object : BackupListener {
            override fun onProgress(progress: BackupProgress) {
                _progress.value = progress.takeIf { it.phase != BackupPhase.DONE }
            }
        }
        val opener = MediaOpener(g.app.contentResolver, PhoneMedia.hasLocationAccess(g.app))
        // Not a child of the caller: if the worker is stopped we ask the core to stop instead of dropping its
        // future mid-call (a dropped run_backup future leaves the core thinking a backup is still running).
        val run = g.scope.async { g.core.runBackup(opener, listener) }
        return try {
            run.await()
        } catch (e: CancellationException) {
            g.core.cancelBackup()
            throw e
        } finally {
            _progress.value = null
        }
    }

    private fun checkStall(previousRun: Long) {
        val s = g.settings
        val now = System.currentTimeMillis()
        val pending = (queue.value?.pending ?: 0uL) > 0uL
        val starved = previousRun > 0 && now - previousRun > STALL_MS // the OS kept us from running at all
        val stuck = pending && s.lastBackupAt > 0 && now - s.lastBackupAt > STALL_MS
        if ((starved || stuck) && now - s.stallWarnedAt > DAY) {
            s.stallWarnedAt = now
            Notifications.stall(g.app)
        }
    }
}

/** Every WorkManager-driven run: periodic, new-media trigger, and "Back up now" below Android 14. */
class BackupWorker(ctx: Context, params: WorkerParameters) : CoroutineWorker(ctx, params) {
    override suspend fun doWork(): Result {
        val g = applicationContext.graph
        if (Scheduler.TAG_TRIGGER in tags) Scheduler.scheduleMediaTrigger(applicationContext, ExistingWorkPolicy.APPEND_OR_REPLACE)
        else Scheduler.scheduleMediaTrigger(applicationContext, ExistingWorkPolicy.KEEP) // heal a broken trigger chain
        val now = Scheduler.TAG_NOW in tags
        val resume = Scheduler.TAG_RESUME in tags
        val ticker = if (now) g.scope.launch { showProgress(applicationContext, g) } else null
        var reached = true
        try {
            reached = g.backup.run()
        } finally {
            ticker?.cancel()
            if (now) NotificationManagerCompat.from(applicationContext).cancel(Notifications.ID_BACKUP)
            // Wi-Fi dropped or the PC was asleep mid-backlog, or Android stopped this run: carry on as soon as
            // the network allows, not at the next new photo or periodic run.
            if ((!reached || isStopped) && !resume) Scheduler.resume(applicationContext)
        }
        return if (!reached && resume) Result.retry() else Result.success()
    }

    // Only used for expedited work on Android 11 (it runs as a foreground service there).
    override suspend fun getForegroundInfo() =
        ForegroundInfo(Notifications.ID_BACKUP, Notifications.backupProgress(applicationContext, null))
}

private suspend fun showProgress(ctx: Context, g: Graph) {
    g.backup.progress.collect { p ->
        Notifications.post(ctx, Notifications.ID_BACKUP, Notifications.backupProgress(ctx, p))
        delay(500) // throttle: StateFlow keeps only the latest value
    }
}

/** "Back up now" and the first big backlog on Android 14+: a user-initiated data transfer job. */
@RequiresApi(34)
class BackupJobService : JobService() {
    private var job: Job? = null

    override fun onStartJob(params: JobParameters): Boolean {
        val g = graph
        setNotification(params, Notifications.ID_BACKUP, Notifications.backupProgress(this, null), JOB_END_NOTIFICATION_POLICY_REMOVE)
        job = g.scope.launch {
            val ticker = launch { showProgress(this@BackupJobService, g) }
            try {
                if (!g.backup.run()) Scheduler.resume(this@BackupJobService)
            } finally {
                ticker.cancel()
                jobFinished(params, false)
            }
        }
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        job?.cancel()
        return params.stopReason != JobParameters.STOP_REASON_USER // reschedule unless the user stopped it
    }
}

object Scheduler {
    const val TAG_TRIGGER = "backup-trigger"
    const val TAG_NOW = "backup-now"
    const val TAG_RESUME = "backup-resume"
    private const val PERIODIC = "backup-periodic"
    private const val MEDIA = "backup-media"
    private const val NOW = "backup-now"
    private const val RESUME = "backup-resume"
    private const val UPDATES = "updates-daily"
    private const val UPDATE_NOW = "update-download"
    private const val JOB_BACKUP_NOW = 42

    private fun constraints(s: Settings) = Constraints.Builder()
        .setRequiredNetworkType(if (s.backupMobileData) NetworkType.CONNECTED else NetworkType.UNMETERED)
        .setRequiresCharging(s.backupChargingOnly)

    /** Called on app start, after pairing, after an update and when backup settings change. */
    fun ensure(ctx: Context) {
        val g = ctx.graph
        if (!g.session.isPaired) return
        val wm = WorkManager.getInstance(ctx)
        wm.enqueueUniquePeriodicWork(
            PERIODIC, ExistingPeriodicWorkPolicy.UPDATE,
            PeriodicWorkRequestBuilder<BackupWorker>(g.settings.backupEveryMinutes.coerceAtLeast(15).toLong(), TimeUnit.MINUTES)
                .setConstraints(constraints(g.settings).build()).build(),
        )
        scheduleMediaTrigger(ctx, ExistingWorkPolicy.KEEP)
        wm.enqueueUniquePeriodicWork(
            UPDATES, ExistingPeriodicWorkPolicy.KEEP,
            PeriodicWorkRequestBuilder<UpdateWorker>(1, TimeUnit.DAYS)
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.UNMETERED).build()).build(),
        )
    }

    /**
     * Carry on with an interrupted backlog as soon as the backup conditions allow, instead of at the
     * next periodic run: after a reboot (a "Back up now" job doesn't survive one), or when Wi-Fi
     * dropped or the PC couldn't be reached mid-backlog. While the PC stays unreachable it retries
     * with backoff (30 s, doubling, up to 5 h). Uploads resume from where the PC's copy ends.
     */
    fun resume(ctx: Context, policy: ExistingWorkPolicy = ExistingWorkPolicy.KEEP) {
        WorkManager.getInstance(ctx).enqueueUniqueWork(
            RESUME, policy,
            OneTimeWorkRequestBuilder<BackupWorker>().setConstraints(constraints(ctx.graph.settings).build())
                .addTag(TAG_RESUME).build(),
        )
    }

    /**
     * Backup settings changed: apply the new conditions to pending work, and run a pass under them
     * (mobile data just allowed, or new folders chosen: what waits goes now, not at the next photo).
     */
    fun reschedule(ctx: Context) {
        if (!ctx.graph.session.isPaired) return
        ensure(ctx)
        scheduleMediaTrigger(ctx, ExistingWorkPolicy.REPLACE)
        resume(ctx, ExistingWorkPolicy.REPLACE)
    }

    /** Content-URI triggers are one-shot, so each triggered run appends the next one. */
    fun scheduleMediaTrigger(ctx: Context, policy: ExistingWorkPolicy) {
        val c = constraints(ctx.graph.settings)
            .addContentUriTrigger(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, true)
            .addContentUriTrigger(MediaStore.Video.Media.EXTERNAL_CONTENT_URI, true)
            .setTriggerContentUpdateDelay(Duration.ofSeconds(10))
            .setTriggerContentMaxDelay(Duration.ofMinutes(2))
            .build()
        WorkManager.getInstance(ctx).enqueueUniqueWork(
            MEDIA, policy, OneTimeWorkRequestBuilder<BackupWorker>().setConstraints(c).addTag(TAG_TRIGGER).build(),
        )
    }

    /** "Back up now" (call from the foreground). */
    fun backUpNow(ctx: Context) {
        val s = ctx.graph.settings
        if (Build.VERSION.SDK_INT >= 34 && runCatching { scheduleUserInitiated(ctx, s) }.getOrDefault(false)) return
        WorkManager.getInstance(ctx).enqueueUniqueWork(
            NOW, ExistingWorkPolicy.KEEP,
            OneTimeWorkRequestBuilder<BackupWorker>()
                .setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
                .setConstraints(Constraints.Builder().setRequiredNetworkType(if (s.backupMobileData) NetworkType.CONNECTED else NetworkType.UNMETERED).build())
                .addTag(TAG_NOW)
                .build(),
        )
    }

    @RequiresApi(34)
    private fun scheduleUserInitiated(ctx: Context, s: Settings): Boolean {
        val net = NetworkRequest.Builder()
            .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
            .apply { if (!s.backupMobileData) addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) }
            .build()
        val pendingBytes = ctx.graph.backup.queue.value?.pendingBytes?.toLong() ?: JobInfo.NETWORK_BYTES_UNKNOWN.toLong()
        val job = JobInfo.Builder(JOB_BACKUP_NOW, ComponentName(ctx, BackupJobService::class.java))
            .setUserInitiated(true)
            .setRequiredNetwork(net)
            .setEstimatedNetworkBytes(pendingBytes, 0)
            .build()
        return ctx.getSystemService(JobScheduler::class.java).schedule(job) == JobScheduler.RESULT_SUCCESS
    }

    fun downloadUpdate(ctx: Context) {
        WorkManager.getInstance(ctx).enqueueUniqueWork(
            UPDATE_NOW, ExistingWorkPolicy.KEEP,
            OneTimeWorkRequestBuilder<UpdateWorker>()
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.UNMETERED).build()).build(),
        )
    }

    fun cancelAll(ctx: Context) {
        val wm = WorkManager.getInstance(ctx)
        listOf(PERIODIC, MEDIA, NOW, RESUME, UPDATES, UPDATE_NOW).forEach(wm::cancelUniqueWork)
        if (Build.VERSION.SDK_INT >= 34) ctx.getSystemService(JobScheduler::class.java).cancel(JOB_BACKUP_NOW)
    }
}

object Notifications {
    const val ID_BACKUP = 1
    private const val ID_STALL = 2
    const val ID_UPDATE = 3
    private const val ID_PARTIAL = 4
    private const val ID_FOLDERS = 5
    private const val CH_BACKUP = "backup"
    private const val CH_ALERTS = "alerts"
    const val CH_UPDATES = "updates"
    const val CH_UPDATED = "updated"

    fun createChannels(ctx: Context) {
        val nm = ctx.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannels(
            listOf(
                NotificationChannel(CH_BACKUP, "Backup progress", NotificationManager.IMPORTANCE_LOW),
                NotificationChannel(CH_ALERTS, "Alerts from ${Words.current.pc}", NotificationManager.IMPORTANCE_DEFAULT),
                NotificationChannel(CH_UPDATES, "App updates", NotificationManager.IMPORTANCE_DEFAULT),
                NotificationChannel(CH_UPDATED, "Updated: open again", NotificationManager.IMPORTANCE_HIGH),
            ),
        )
    }

    fun openApp(ctx: Context, route: String? = null): PendingIntent = PendingIntent.getActivity(
        ctx, route.hashCode(),
        Intent(ctx, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP
            if (route != null) data = Uri.parse("cloudform://open/$route")
        },
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    fun backupProgress(ctx: Context, p: BackupProgress?): Notification {
        val b = NotificationCompat.Builder(ctx, CH_BACKUP)
            .setSmallIcon(R.drawable.ic_stat_photo)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(openApp(ctx, "backup"))
        if (p == null || p.total == 0uL) {
            return b.setContentTitle("Getting ready to back up").setProgress(0, 0, true).build()
        }
        val pct = if (p.bytesTotal > 0uL) (p.bytesDone.toDouble() / p.bytesTotal.toDouble() * 1000).toInt() else 0
        return b.setContentTitle("Backing up ${p.done} of ${p.total}")
            .setContentText(p.current ?: when (p.phase) { BackupPhase.HASHING -> "Checking files"; BackupPhase.CHECKING -> "Asking ${Words.current.pc} what it has"; else -> "" })
            .setProgress(1000, pct.coerceIn(0, 1000), false)
            .build()
    }

    fun alert(ctx: Context, a: ServerAlert) = post(
        ctx, 1000 + (a.id % 100_000).toInt(),
        NotificationCompat.Builder(ctx, CH_ALERTS)
            .setSmallIcon(R.drawable.ic_stat_photo)
            .setContentTitle(a.title)
            .setContentText(a.detail)
            .setStyle(NotificationCompat.BigTextStyle().bigText(a.detail))
            .setContentIntent(openApp(ctx, "backup"))
            .setAutoCancel(true)
            .build(),
    )

    fun stall(ctx: Context) = post(
        ctx, ID_STALL,
        NotificationCompat.Builder(ctx, CH_ALERTS)
            .setSmallIcon(R.drawable.ic_stat_photo)
            .setContentTitle("Backups have stalled")
            .setContentText("Nothing has backed up for 3 days. Your phone may be stopping CloudForm in the background.")
            .setStyle(NotificationCompat.BigTextStyle().bigText("Nothing has backed up for 3 days. Your phone may be stopping CloudForm in the background. Tap to check the battery settings."))
            .setContentIntent(openApp(ctx, "battery"))
            .setAutoCancel(true)
            .build(),
    )

    fun partial(ctx: Context) = post(
        ctx, ID_PARTIAL,
        NotificationCompat.Builder(ctx, CH_ALERTS)
            .setSmallIcon(R.drawable.ic_stat_photo)
            .setContentTitle("New photos aren't backing up")
            .setContentText("Android lets CloudForm see only the photos you picked.")
            .setStyle(NotificationCompat.BigTextStyle().bigText("Android lets CloudForm see only the photos you picked, so new photos don't back up. Tap to allow all photos and videos."))
            .setContentIntent(openApp(ctx, "backup"))
            .setAutoCancel(true)
            .build(),
    )

    /** Phone folders that are new and don't back up: Backup asks about each. */
    fun folders(ctx: Context, names: List<String>) {
        val quoted = names.joinToString(", ") { "“$it”" }
        val text = if (names.size == 1) "Photos in this new phone folder stay only on this phone. Tap to back it up too."
        else "Photos in these new phone folders stay only on this phone: $quoted. Tap to back them up too."
        post(
            ctx, ID_FOLDERS,
            NotificationCompat.Builder(ctx, CH_ALERTS)
                .setSmallIcon(R.drawable.ic_stat_photo)
                .setContentTitle(if (names.size == 1) "$quoted isn't backed up" else "${names.size} folders aren't backed up")
                .setContentText(text)
                .setStyle(NotificationCompat.BigTextStyle().bigText(text))
                .setContentIntent(openApp(ctx, "backup"))
                .setAutoCancel(true)
                .build(),
        )
    }

    /** Backup is open and asks the same. */
    fun dropFolders(ctx: Context) = NotificationManagerCompat.from(ctx).cancel(ID_FOLDERS)

    @SuppressLint("MissingPermission")
    fun post(ctx: Context, id: Int, n: Notification) {
        val nm = NotificationManagerCompat.from(ctx)
        if (nm.areNotificationsEnabled()) nm.notify(id, n)
    }
}
