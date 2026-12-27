package io.github.rockenrooster.cloudform

import android.app.Application
import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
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
import io.github.rockenrooster.cloudform.data.Connection
import io.github.rockenrooster.cloudform.data.Session
import io.github.rockenrooster.cloudform.data.Traffic
import io.github.rockenrooster.cloudform.data.Settings
import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.work.BackupRunner
import io.github.rockenrooster.cloudform.data.Casting
import io.github.rockenrooster.cloudform.data.Downloads
import io.github.rockenrooster.cloudform.data.FileUploads
import io.github.rockenrooster.cloudform.work.Notifications
import io.github.rockenrooster.cloudform.work.Scheduler
import io.github.rockenrooster.cloudform.work.Updater
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import okhttp3.Dispatcher
import okhttp3.OkHttpClient
import okio.Path.Companion.toOkioPath
import java.io.IOException
import java.util.concurrent.TimeUnit
import android.net.NetworkCapabilities

class CloudformApp : Application(), SingletonImageLoader.Factory {
    lateinit var graph: Graph
        private set

    override fun onCreate() {
        super.onCreate()
        TlsInit.install(this)
        graph = Graph(this)
        Notifications.createChannels(this)
        FileUploads.createChannel(this)
        Downloads.createChannel(this)
        graph.session.restore()
        graph.backup.watchHeadline()
        // Another network: plain-HTTP addresses are asked who they are again before the token goes there.
        getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = changed(true)
            override fun onLost(network: Network) = changed(false)
            private fun changed(there: Boolean) {
                graph.core.networkChanged()
                graph.connection.network(there)
            }
        })
        // Files left going up when the app last stopped carry on. Not on this thread: the list may be long.
        if (graph.session.isPaired) graph.scope.launch(Dispatchers.IO) { FileUploads.start(this@CloudformApp) }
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
            override fun onStop(owner: LifecycleOwner) {
                graph.connection.stop()
                Updater.installWaiting(this@CloudformApp)
            }
            override fun onStart(owner: LifecycleOwner) {
                graph.connection.start()
                Updater.resumed()
                graph.scope.launch(Dispatchers.IO) { runCatching { graph.backup.refreshDevice() } }
            }
        })
    }

    /** Grid thumbnails and the hero image (Coil's singleton). The viewer has its own loader. */
    override fun newImageLoader(context: PlatformContext): ImageLoader = graph.thumbLoader
}

val Context.graph: Graph get() = (applicationContext as CloudformApp).graph

/**
 * Whether [url] is on the server at [base]: the same address, then a path, query or nothing. A bare
 * prefix isn't enough ("https://cloud.example.com.other.net" starts with "https://cloud.example.com").
 */
internal fun under(url: String, base: String): Boolean =
    url.startsWith(base) && (base.endsWith('/') || url.length == base.length || url[base.length] in "/?#")

/** App-wide singletons. Plain fields instead of a DI framework: there is one of each. */
class Graph(val app: Application) {
    val settings = Settings(app)

    /** Loads libcf_ffi.so and opens the core database (cheap; first use is on app start). */
    val core: CloudformCore by lazy {
        CloudformCore(app.filesDir.absolutePath).also { it.setAppInfo(BuildConfig.VERSION_NAME, BuildConfig.VERSION_CODE.toLong()) }
    }

    val session = Session(this)

    /** Whether the PC answers right now. */
    val connection = Connection(this)

    /** Google Cast: the TV shows what the viewer shows (nothing where Play services is missing). */
    val casting = Casting(this)

    /** Bumped when the local listing changes (a sync brought changes, or photos were deleted here), so lists reload. */
    val listingChanged = MutableStateFlow(0)

    /** Bumped when an album is made, renamed, given a cover or deleted here, so the Albums list reloads. */
    val albumsChanged = MutableStateFlow(0)

    private val syncLock = Mutex()

    /** Brings the local listing up to date with the PC, one sync at a time (Photos, backups and Trash all ask). */
    suspend fun syncListing(): ULong = syncLock.withLock { core.syncListing() }.also { if (it > 0uL) listingChanged.value++ }

    /** Long-lived work that must not be cancelled with a screen or a worker (e.g. winding down a backup). */
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    val backup = BackupRunner(this)

    /** How fast the app is sending and receiving. */
    val traffic = Traffic(this)

    /**
     * Adds the device token to requests for the paired server only, sent to an address known to be
     * it (HTTPS, or a plain-HTTP one that proved it's the paired server on this network).
     */
    val http: OkHttpClient = OkHttpClient.Builder()
        // A screenful of thumbnails at once, not five at a time: away from home each takes a round trip.
        .dispatcher(Dispatcher().apply { maxRequestsPerHost = 16 })
        .connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(60, TimeUnit.SECONDS)
        .addInterceptor { chain ->
            val req = chain.request()
            val token = session.token
            val url = req.url.toString()
            val base = session.serverUrls.firstOrNull { under(url, it) }
            if (token != null && base != null) {
                // URLs built before a failover still point at the old address: send them to the live one.
                val active = core.verifiedServerUrl() ?: runBlocking { core.ensureVerifiedServerUrl() }
                    ?: throw IOException("${Words.current.pcStart} can't be reached from this network.")
                val sent = req.newBuilder().url(active + url.removePrefix(base)).header("Authorization", "Bearer $token").build()
                try {
                    chain.proceed(sent)
                } catch (e: IOException) {
                    if (!chain.call().isCanceled()) connection.doubt()
                    throw e
                }.also { if (it.code == 401) session.confirmSignedOut() } // refused: the core says whether we're signed out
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

/** Wi-Fi / Ethernet (or any unmetered network) counts as "Wi-Fi" for viewing quality. */
fun isUnmetered(ctx: Context): Boolean {
    val cm = ctx.getSystemService(ConnectivityManager::class.java)
    val caps = cm.getNetworkCapabilities(cm.activeNetwork) ?: return false
    return caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
}
