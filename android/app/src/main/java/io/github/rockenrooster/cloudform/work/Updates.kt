package io.github.rockenrooster.cloudform.work

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.ProcessLifecycleOwner
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.WorkerParameters
import io.github.rockenrooster.cloudform.BuildConfig
import io.github.rockenrooster.cloudform.R
import io.github.rockenrooster.cloudform.core.AppUpdate
import io.github.rockenrooster.cloudform.core.DownloadListener
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.io.File

/** In-app updates from the paired server: appLatest → verified download → PackageInstaller session. */
object Updater {
    sealed interface State {
        data object Idle : State
        data object Checking : State
        data object UpToDate : State
        data class Available(val update: AppUpdate) : State
        data class Downloading(val update: AppUpdate, val done: Long, val total: Long) : State
        /** Downloaded while the app was open: it installs when the app goes to the background. */
        data class Ready(val update: AppUpdate) : State
        data object Installing : State
        /** Android's "install this update?" screen is waiting for the user (it couldn't show, or they left it). */
        data class Confirm(val update: AppUpdate?) : State
        data object NeedsPermission : State
        data class Failed(val message: String) : State
    }

    val state = MutableStateFlow<State>(State.Idle)

    /** Android's confirmation screen for the install in progress, kept to show it again. */
    @Volatile private var pendingConfirm: Intent? = null
    @Volatile private var installing: AppUpdate? = null
    @Volatile private var installingSince = 0L

    private fun startInstalling(u: AppUpdate?) {
        installing = u
        installingSince = SystemClock.elapsedRealtime()
        pendingConfirm = null
        state.value = State.Installing
    }

    private fun inForeground() = ProcessLifecycleOwner.get().lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)

    suspend fun check(ctx: Context): AppUpdate? {
        val g = ctx.graph
        state.value = State.Checking
        val u = try {
            g.core.appLatest()
        } catch (e: FfiException) {
            g.session.check(e)
            state.value = State.Failed(e.plain())
            return null
        }
        return if (u.versionCode > BuildConfig.VERSION_CODE) u.also { state.value = State.Available(it) }
        else null.also { state.value = State.UpToDate }
    }

    /**
     * Downloads (BLAKE3-checked by the core) and starts the install. Returns false when Android needs
     * permission first. [byUser]: the user asked for it, so it installs now and the app reopens after;
     * otherwise an app that's open isn't closed under the user: it installs once the app is left.
     */
    suspend fun downloadAndInstall(ctx: Context, u: AppUpdate, byUser: Boolean = false): Boolean =
        // One at a time: the daily check, the server's nudge and the button can all fire together, and
        // each clears out other downloads before starting its own.
        busy.withLock { downloadAndInstallNow(ctx, u, byUser) }

    private val busy = Mutex()

    private suspend fun downloadAndInstallNow(ctx: Context, u: AppUpdate, byUser: Boolean): Boolean {
        val dir = File(ctx.cacheDir, "updates").apply { mkdirs() }
        val apk = File(dir, "cloudform-${u.versionCode}.apk")
        dir.listFiles()?.filter { it != apk }?.forEach { it.delete() }
        if (!apk.isFile) {
            ctx.graph.core.downloadVerified(u.url, apk.absolutePath, u.blake3, object : DownloadListener {
                override fun onProgress(done: ULong, total: ULong?) {
                    state.value = State.Downloading(u, done.toLong(), (total ?: u.size).toLong())
                }
            })
        }
        if (!ctx.packageManager.canRequestPackageInstalls()) {
            state.value = State.NeedsPermission
            val s = ctx.graph.settings
            if (!s.unknownSourcesExplained) {
                s.unknownSourcesExplained = true
                Notifications.post(
                    ctx, Notifications.ID_UPDATE,
                    NotificationCompat.Builder(ctx, Notifications.CH_UPDATES)
                        .setSmallIcon(R.drawable.ic_stat_photo)
                        .setContentTitle("Allow Cloudform to update itself")
                        .setContentText("Version ${u.versionName} is ready. Tap, then turn on \"Allow from this source\".")
                        .setContentIntent(PendingIntent.getActivity(ctx, 7, unknownSourcesIntent(ctx), PendingIntent.FLAG_IMMUTABLE))
                        .setAutoCancel(true)
                        .build(),
                )
            }
            return false
        }
        if (!byUser && inForeground()) {
            state.value = State.Ready(u)
            return true
        }
        startInstalling(u)
        install(ctx, apk, reopen = byUser)
        return true
    }

    /** The app went to the background: install an update that was waiting for that. */
    fun installWaiting(ctx: Context) {
        val u = (state.value as? State.Ready)?.update ?: return
        val apk = File(File(ctx.cacheDir, "updates"), "cloudform-${u.versionCode}.apk")
        if (!apk.isFile) return
        startInstalling(u)
        ctx.graph.scope.launch(Dispatchers.IO) {
            runCatching { install(ctx, apk, reopen = false) }.onFailure {
                Log.w("Updater", "install failed", it)
                state.value = State.Failed(it.message ?: "The update didn't install.")
            }
        }
    }

    /** Installer results (from [InstallReceiver]). */
    fun onStatus(ctx: Context, intent: Intent) {
        when (val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                val confirm = if (Build.VERSION.SDK_INT >= 33) intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
                else @Suppress("DEPRECATION") intent.getParcelableExtra(Intent.EXTRA_INTENT)
                confirm ?: return
                confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                pendingConfirm = confirm
                if (inForeground()) {
                    ctx.startActivity(confirm)
                } else {
                    // Android won't show it from the background: the app and a notification offer it.
                    state.value = State.Confirm(installing)
                    Notifications.post(
                        ctx, Notifications.ID_UPDATE,
                        NotificationCompat.Builder(ctx, Notifications.CH_UPDATES)
                            .setSmallIcon(R.drawable.ic_stat_photo)
                            .setContentTitle("Cloudform update ready")
                            .setContentText("Tap to install the new version.")
                            .setContentIntent(PendingIntent.getActivity(ctx, 8, confirm, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
                            .setAutoCancel(true)
                            .build(),
                    )
                }
            }
            PackageInstaller.STATUS_SUCCESS -> Unit // this process is replaced; MY_PACKAGE_REPLACED takes over
            else -> {
                pendingConfirm = null
                ctx.graph.settings.reopenAfterUpdate = false
                val msg = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE) ?: "status $status"
                Log.w("Updater", "install failed: $msg")
                state.value = State.Failed("The update didn't install ($msg).")
            }
        }
    }

    /** Shows Android's "install this update?" screen again. */
    fun confirm(ctx: Context) {
        val i = pendingConfirm ?: run {
            state.value = State.Idle
            return
        }
        installingSince = SystemClock.elapsedRealtime()
        state.value = State.Installing
        ctx.startActivity(i)
    }

    /**
     * The app is in front again. An install waiting for the user's OK (they left Android's screen) says so,
     * with a button, instead of "Installing" forever; one that went quiet lets them check again.
     */
    fun resumed() {
        if (state.value != State.Installing) return
        val waited = SystemClock.elapsedRealtime() - installingSince
        when {
            pendingConfirm != null && waited > 2_000 -> state.value = State.Confirm(installing)
            pendingConfirm == null && waited > 60_000 -> state.value = State.Idle
        }
    }

    /** The app is open again after an update: no need for the "tap to open" fallback. */
    fun reopened(ctx: Context) {
        ctx.graph.settings.reopenAfterUpdate = false
        NotificationManagerCompat.from(ctx).cancel(Notifications.ID_UPDATE)
    }

    fun unknownSourcesIntent(ctx: Context) =
        Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${ctx.packageName}")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    private fun install(ctx: Context, apk: File, reopen: Boolean) {
        val installer = ctx.packageManager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
            setAppPackageName(ctx.packageName)
            setSize(apk.length())
            if (Build.VERSION.SDK_INT >= 31) setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
        }
        val id = installer.createSession(params)
        installer.openSession(id).use { session ->
            session.openWrite("cloudform.apk", 0, apk.length()).use { out ->
                apk.inputStream().use { it.copyTo(out) }
                session.fsync(out)
            }
            // Android closes the app to replace it and won't let it reopen itself from the background,
            // so an update the user started ends with a "tap to open" notification instead.
            if (reopen) ctx.graph.settings.markReopenAfterUpdate()
            val result = PendingIntent.getBroadcast(
                ctx, id, Intent(ctx, InstallReceiver::class.java),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE, // the installer fills in the status extras
            )
            session.commit(result.intentSender)
        }
    }
}

/** Daily check (unmetered), plus one-off runs when the server reports a newer build. */
class UpdateWorker(ctx: Context, params: WorkerParameters) : CoroutineWorker(ctx, params) {
    override suspend fun doWork(): Result {
        if (!applicationContext.graph.session.isPaired) return Result.success()
        // Already downloaded and waiting (to leave the app, or for the user's OK): nothing to redo.
        val now = Updater.state.value
        if (now is Updater.State.Ready || now is Updater.State.Confirm || now == Updater.State.Installing) return Result.success()
        val u = Updater.check(applicationContext) ?: return Result.success()
        return try {
            Updater.downloadAndInstall(applicationContext, u)
            Result.success()
        } catch (e: Exception) {
            Log.w("Updater", "update failed", e)
            Updater.state.value = Updater.State.Failed(e.plain())
            if (runAttemptCount < 3) Result.retry() else Result.failure()
        }
    }
}

class InstallReceiver : BroadcastReceiver() {
    override fun onReceive(ctx: Context, intent: Intent) = Updater.onStatus(ctx, intent)
}

/** The phone restarted: reschedule, and carry on with a backlog a restart interrupted. */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(ctx: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_BOOT_COMPLETED || !ctx.graph.session.isPaired) return
        Scheduler.ensure(ctx)
        Scheduler.resume(ctx, ExistingWorkPolicy.REPLACE)
    }
}

/**
 * After an update: reschedule work and drop the downloaded APK. If the user started the update, they
 * just watched the app close: a pop-up notification takes them straight back.
 */
class PackageReplacedReceiver : BroadcastReceiver() {
    override fun onReceive(ctx: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        Scheduler.ensure(ctx)
        File(ctx.cacheDir, "updates").deleteRecursively()
        val s = ctx.graph.settings
        if (!s.reopenAfterUpdate) return
        s.reopenAfterUpdate = false
        Notifications.post(
            ctx, Notifications.ID_UPDATE,
            NotificationCompat.Builder(ctx, Notifications.CH_UPDATED)
                .setSmallIcon(R.drawable.ic_stat_photo)
                .setContentTitle("Cloudform updated to ${BuildConfig.VERSION_NAME}")
                .setContentText("Tap to open it again.")
                .setPriority(NotificationCompat.PRIORITY_HIGH)
                .setContentIntent(Notifications.openApp(ctx))
                .setAutoCancel(true)
                .build(),
        )
    }
}

