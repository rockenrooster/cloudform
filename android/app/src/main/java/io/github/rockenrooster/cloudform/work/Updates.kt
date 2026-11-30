package io.github.rockenrooster.cloudform.work

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.util.Log
import androidx.core.app.NotificationCompat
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
import kotlinx.coroutines.flow.MutableStateFlow
import java.io.File

/** In-app updates from the paired server: appLatest → verified download → PackageInstaller session. */
object Updater {
    sealed interface State {
        data object Idle : State
        data object Checking : State
        data object UpToDate : State
        data class Available(val update: AppUpdate) : State
        data class Downloading(val update: AppUpdate, val done: Long, val total: Long) : State
        data object Installing : State
        data object NeedsPermission : State
        data class Failed(val message: String) : State
    }

    val state = MutableStateFlow<State>(State.Idle)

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

    /** Downloads (BLAKE3-checked by the core) and starts the install. Returns false when Android needs permission first. */
    suspend fun downloadAndInstall(ctx: Context, u: AppUpdate): Boolean {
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
                        .setSmallIcon(R.drawable.ic_stat_cloud)
                        .setContentTitle("Allow Cloudform to update itself")
                        .setContentText("Version ${u.versionName} is ready. Tap, then turn on \"Allow from this source\".")
                        .setContentIntent(PendingIntent.getActivity(ctx, 7, unknownSourcesIntent(ctx), PendingIntent.FLAG_IMMUTABLE))
                        .setAutoCancel(true)
                        .build(),
                )
            }
            return false
        }
        state.value = State.Installing
        install(ctx, apk)
        return true
    }

    fun unknownSourcesIntent(ctx: Context) =
        Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${ctx.packageName}")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    private fun install(ctx: Context, apk: File) {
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
    override fun onReceive(ctx: Context, intent: Intent) {
        when (val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                val confirm = if (Build.VERSION.SDK_INT >= 33) intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
                else @Suppress("DEPRECATION") intent.getParcelableExtra(Intent.EXTRA_INTENT)
                confirm ?: return
                confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                if (ProcessLifecycleOwner.get().lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) {
                    ctx.startActivity(confirm)
                } else {
                    Notifications.post(
                        ctx, Notifications.ID_UPDATE,
                        NotificationCompat.Builder(ctx, Notifications.CH_UPDATES)
                            .setSmallIcon(R.drawable.ic_stat_cloud)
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
                val msg = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE) ?: "status $status"
                Log.w("Updater", "install failed: $msg")
                Updater.state.value = Updater.State.Failed("The update didn't install ($msg).")
            }
        }
    }
}

/** The phone restarted: reschedule, and carry on with a backlog a restart interrupted. */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(ctx: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_BOOT_COMPLETED || !ctx.graph.session.isPaired) return
        Scheduler.ensure(ctx)
        Scheduler.resume(ctx, ExistingWorkPolicy.REPLACE)
    }
}

/** After an update: reschedule work and drop the downloaded APK. */
class PackageReplacedReceiver : BroadcastReceiver() {
    override fun onReceive(ctx: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        Scheduler.ensure(ctx)
        File(ctx.cacheDir, "updates").deleteRecursively()
    }
}
