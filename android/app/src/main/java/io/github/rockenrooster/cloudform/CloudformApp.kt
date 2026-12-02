package io.github.rockenrooster.cloudform

import android.app.Application
import android.content.Context
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader
import coil3.disk.DiskCache
import coil3.memory.MemoryCache
import coil3.network.okhttp.OkHttpNetworkFetcherFactory
import coil3.request.crossfade
import io.github.rockenrooster.cloudform.core.CloudformCore
import io.github.rockenrooster.cloudform.data.LocalThumbFetcher
import io.github.rockenrooster.cloudform.data.Session
import io.github.rockenrooster.cloudform.data.Settings
import io.github.rockenrooster.cloudform.work.BackupRunner
import io.github.rockenrooster.cloudform.data.FileUploads
import io.github.rockenrooster.cloudform.work.Notifications
import io.github.rockenrooster.cloudform.work.Scheduler
import io.github.rockenrooster.cloudform.work.Updater
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import okhttp3.OkHttpClient
import okio.Path.Companion.toOkioPath
import java.util.concurrent.TimeUnit

class CloudformApp : Application(), SingletonImageLoader.Factory {
    lateinit var graph: Graph
        private set

    override fun onCreate() {
        super.onCreate()
        TlsInit.install(this)
        graph = Graph(this)
        Notifications.createChannels(this)
        FileUploads.createChannel(this)
        graph.session.restore()
        // Files left going up when the app last stopped carry on.
        if (graph.session.isPaired) FileUploads.start(this)
        // Copies of PC files opened or sent to other apps: kept a day, then cleared.
        graph.scope.launch(Dispatchers.IO) {
            val day = System.currentTimeMillis() - 24 * 3600 * 1000L
            listOf("open", "shared").forEach { d ->
                cacheDir.resolve(d).walkBottomUp().forEach { f -> if (f.lastModified() < day) f.delete() }
            }
        }
        Scheduler.ensure(this)
        // An update downloaded while the app was open installs once it's left (never under the user).
        ProcessLifecycleOwner.get().lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStop(owner: LifecycleOwner) = Updater.installWaiting(this@CloudformApp)
            override fun onStart(owner: LifecycleOwner) {
                Updater.resumed()
                graph.scope.launch(Dispatchers.IO) { runCatching { graph.backup.refreshDevice() } }
            }
        })
    }

    /** Grid thumbnails and the hero image (Coil's singleton). The viewer has its own loader. */
    override fun newImageLoader(context: PlatformContext): ImageLoader = graph.thumbLoader
}

val Context.graph: Graph get() = (applicationContext as CloudformApp).graph

/** App-wide singletons. Plain fields instead of a DI framework: there is one of each. */
class Graph(val app: Application) {
    val settings = Settings(app)

    /** Loads libcf_ffi.so and opens the core database (cheap; first use is on app start). */
    val core: CloudformCore by lazy {
        CloudformCore(app.filesDir.absolutePath).also { it.setAppInfo(BuildConfig.VERSION_NAME, BuildConfig.VERSION_CODE.toLong()) }
    }

    val session = Session(this)

    /** Bumped when the local listing changes (a sync brought changes, or photos were deleted here), so lists reload. */
    val listingChanged = MutableStateFlow(0)

    private val syncLock = Mutex()

    /** Brings the local listing up to date with the PC, one sync at a time (Photos, backups and Trash all ask). */
    suspend fun syncListing(): ULong = syncLock.withLock { core.syncListing() }.also { if (it > 0uL) listingChanged.value++ }

    /** Long-lived work that must not be cancelled with a screen or a worker (e.g. winding down a backup). */
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    val backup = BackupRunner(this)

    /** Adds the device token to requests for the paired server only. */
    val http: OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(60, TimeUnit.SECONDS)
        .addInterceptor { chain ->
            val req = chain.request()
            val token = session.token
            val url = req.url.toString()
            val base = session.serverUrls.firstOrNull { url.startsWith(it) }
            if (token != null && base != null) {
                // URLs built before a failover still point at the old address: send them to the live one.
                val active = session.serverUrl ?: base
                chain.proceed(req.newBuilder().url(active + url.removePrefix(base)).header("Authorization", "Bearer $token").build())
            } else {
                chain.proceed(req)
            }
        }
        .build()

    val thumbLoader: ImageLoader by lazy {
        ImageLoader.Builder(app)
            .components {
                add(OkHttpNetworkFetcherFactory(callFactory = { http }))
                add(LocalThumbFetcher.Factory(app))
                add(LocalThumbFetcher.Keyer)
            }
            .memoryCache { MemoryCache.Builder().maxSizePercent(app, 0.25).build() }
            .diskCache { DiskCache.Builder().directory(app.cacheDir.resolve("thumbs").toOkioPath()).maxSizeBytes(1L shl 30).build() }
            .crossfade(false)
            .build()
    }

    /** Previews and originals: separate disk cache so big files never evict grid thumbnails. */
    val viewerLoader: ImageLoader by lazy {
        thumbLoader.newBuilder()
            .diskCache { DiskCache.Builder().directory(app.cacheDir.resolve("viewer").toOkioPath()).maxSizeBytes(512L shl 20).build() }
            .build()
    }
}
