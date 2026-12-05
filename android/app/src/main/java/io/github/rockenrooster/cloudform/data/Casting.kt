package io.github.rockenrooster.cloudform.data

import android.content.Context
import android.util.Log
import com.google.android.gms.cast.CastMediaControlIntent
import com.google.android.gms.cast.MediaInfo
import com.google.android.gms.cast.MediaLoadRequestData
import com.google.android.gms.cast.framework.CastContext
import com.google.android.gms.cast.framework.CastOptions as GmsCastOptions
import com.google.android.gms.cast.framework.CastSession
import com.google.android.gms.cast.framework.OptionsProvider
import com.google.android.gms.cast.framework.SessionManagerListener
import com.google.android.gms.cast.framework.SessionProvider
import com.google.android.gms.cast.framework.media.CastMediaOptions
import com.google.android.gms.cast.framework.media.RemoteMediaClient
import com.google.android.gms.common.ConnectionResult
import com.google.android.gms.common.GoogleApiAvailability
import io.github.rockenrooster.cloudform.Graph
import io.github.rockenrooster.cloudform.core.MediaItem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.concurrent.Executors
import com.google.android.gms.cast.MediaMetadata as CastMetadata

/**
 * Google's Default Media Receiver plays what we send: photos and videos alike, no receiver app of
 * our own. Cast's own notification and media session stay off (the viewer is the remote).
 */
class CastOptions : OptionsProvider {
    override fun getCastOptions(context: Context): GmsCastOptions = GmsCastOptions.Builder()
        .setReceiverApplicationId(CastMediaControlIntent.DEFAULT_MEDIA_RECEIVER_APPLICATION_ID)
        .setStopReceiverApplicationWhenEndingSession(true) // "Stop casting" clears the TV
        .setCastMediaOptions(CastMediaOptions.Builder().setMediaSessionEnabled(false).setNotificationOptions(null).build())
        .build()

    override fun getAdditionalSessionProviders(context: Context): List<SessionProvider>? = null
}

/**
 * Casting to a TV (Chromecast, Google TV): the TV shows what the viewer shows. The TV's player
 * fetches each photo or video straight from the PC, at the address this phone uses, with a cast key
 * in the URL (the PC's cast.rs), never this phone's token; the key stops when casting stops.
 * Nothing here is touched where Google Play services is missing.
 */
class Casting(private val g: Graph) {
    val available: Boolean = runCatching {
        GoogleApiAvailability.getInstance().isGooglePlayServicesAvailable(g.app) == ConnectionResult.SUCCESS
    }.getOrDefault(false)

    private val _tv = MutableStateFlow<String?>(null)

    /** The TV's name while connected (or reconnecting). */
    val tv: StateFlow<String?> = _tv

    private var cast: CastContext? = null
    private var started = false

    @Volatile private var key: Pair<String, Long>? = null // the cast key and when it ends
    private var shown: String? = null // what the TV shows now (a media uid)

    private val session: CastSession? get() = cast?.sessionManager?.currentCastSession?.takeIf { it.isConnected }

    /** The TV's player, while connected: play, pause, seek, where it is. */
    val client: RemoteMediaClient? get() = session?.remoteMediaClient

    /** Starts following cast sessions (main thread; once, when the first cast button shows). */
    fun start(ctx: Context) {
        if (!available || started) return
        started = true
        CastContext.getSharedInstance(ctx.applicationContext, Executors.newSingleThreadExecutor())
            .addOnSuccessListener { c ->
                cast = c
                c.sessionManager.addSessionManagerListener(Watcher(), CastSession::class.java)
                c.sessionManager.currentCastSession?.takeIf { it.isConnected }?.let(::connected)
            }
            .addOnFailureListener { Log.w(TAG, "Cast isn't available", it) }
    }

    /**
     * Puts [item] on the TV (photos at TV size, videos as they are, playing). Cheap to call again:
     * what's already there isn't sent twice.
     */
    suspend fun show(item: MediaItem) = put("${item.uid}:${item.thumbV}", item.isVideo, item.mime, item.path.substringAfterLast('/')) { base ->
        // The version too: a photo turned since is a new picture for the TV (and its cache).
        if (item.isVideo) "$base/api/v1/media/${item.uid}/original?v=${item.thumbV}" else "$base/api/v1/media/${item.uid}/preview?size=2160&v=${item.thumbV}"
    }

    /** A photo or video in a Files library ([modified]: its time, which names its picture). */
    suspend fun showFile(lib: Long, path: String, name: String, video: Boolean, mime: String, modified: Long) =
        put("$lib/$path", video, mime, name) { base ->
            if (video) Cloud.fileUrl(base, lib, path, inline = true) else Cloud.thumbUrl(base, lib, path, modified, 2160)
        }

    private suspend fun put(id: String, video: Boolean, mime: String, title: String, url: (String) -> String) {
        if (session == null || shown == id) return
        val k = keyNow() ?: return
        // The address this phone uses (checked to be the PC): the TV, on the same network, reaches it too.
        val base = g.core.ensureVerifiedServerUrl() ?: return
        val u = url(base).let { it + (if ('?' in it) "&" else "?") + "cast=$k" }
        val meta = CastMetadata(if (video) CastMetadata.MEDIA_TYPE_MOVIE else CastMetadata.MEDIA_TYPE_PHOTO)
        meta.putString(CastMetadata.KEY_TITLE, title)
        val info = MediaInfo.Builder(u)
            .setContentUrl(u)
            .setContentType(castType(video, mime))
            .setStreamType(MediaInfo.STREAM_TYPE_BUFFERED)
            .setMetadata(meta)
            .build()
        val c = client ?: return
        c.load(MediaLoadRequestData.Builder().setMediaInfo(info).setAutoplay(true).build())
        shown = id
    }

    /** The volume keys move the TV's volume while casting; true when they did. */
    fun volume(up: Boolean): Boolean {
        val s = session ?: return false
        runCatching { s.volume = (s.volume + if (up) 0.05 else -0.05).coerceIn(0.0, 1.0) }
        return true
    }

    val isConnected: Boolean get() = session != null

    /** A key with hours left (a day each; asked again once half is gone, so a playing film keeps working). */
    private suspend fun keyNow(): String? {
        val now = System.currentTimeMillis()
        key?.let { (k, ends) -> if (ends - now > 12 * 3600_000L) return k }
        return runCatching { g.core.castKey().let { it.key to it.expiresAt } }
            .onFailure { Log.w(TAG, "No cast key", it) }
            .getOrNull()
            ?.also { key = it }
            ?.first
    }

    private fun connected(s: CastSession) {
        _tv.value = s.castDevice?.friendlyName ?: "your TV"
        shown = null // a new session: the viewer sends what it shows
    }

    private fun ended() {
        _tv.value = null
        shown = null
        if (key == null) return
        key = null
        g.scope.launch { runCatching { g.core.endCast() } }
    }

    private inner class Watcher : SessionManagerListener<CastSession> {
        override fun onSessionStarted(session: CastSession, sessionId: String) = connected(session)
        override fun onSessionResumed(session: CastSession, wasSuspended: Boolean) = connected(session)
        override fun onSessionEnded(session: CastSession, error: Int) = ended()
        override fun onSessionStartFailed(session: CastSession, error: Int) = ended()
        override fun onSessionResumeFailed(session: CastSession, error: Int) = ended()
        override fun onSessionStarting(session: CastSession) {}
        override fun onSessionEnding(session: CastSession) {}
        override fun onSessionResuming(session: CastSession, sessionId: String) {}
        override fun onSessionSuspended(session: CastSession, reason: Int) {}
    }

    private companion object {
        const val TAG = "Casting"

        /** What the TV's player is told: photos come as pictures; a MOV is an MP4 to a TV. */
        fun castType(video: Boolean, mime: String): String = when {
            !video -> "image/jpeg"
            mime == "video/quicktime" -> "video/mp4"
            mime.startsWith("video/") -> mime
            else -> "video/mp4"
        }
    }
}
