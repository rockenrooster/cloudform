package io.github.rockenrooster.cloudform.data

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.os.SystemClock
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.widget.Toast
import androidx.core.app.NotificationCompat
import io.github.rockenrooster.cloudform.R
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.work.Notifications
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import okhttp3.Request
import java.io.IOException
import java.util.concurrent.atomic.AtomicInteger

/** A file on the PC, as "Save to phone" takes it: where it is, what it's called, its type. */
data class PcFile(val url: String, val name: String, val mime: String)

/**
 * "Save to phone", the one way the app keeps copies of PC files on the phone: from a viewer's ⋮,
 * the photo and file selection bars, and the Files viewer. Each goes where its kind goes (photos in
 * Pictures/Cloudform, videos in Movies/Cloudform, anything else in Download/Cloudform), or where the
 * user picked ("Save to…"). In the background with one notification, so leaving the screen doesn't
 * stop it; a half-written copy is removed.
 */
object Downloads {
    private const val CHANNEL = "downloads"
    private val ids = AtomicInteger(4200)

    fun createChannel(ctx: Context) {
        ctx.getSystemService(NotificationManager::class.java)
            .createNotificationChannel(NotificationChannel(CHANNEL, "Saving to this phone", NotificationManager.IMPORTANCE_LOW))
    }

    /** Where a kind of file goes on the phone. */
    fun folderFor(mime: String) = when {
        mime.startsWith("image/") -> Environment.DIRECTORY_PICTURES
        mime.startsWith("video/") -> Environment.DIRECTORY_MOVIES
        else -> Environment.DIRECTORY_DOWNLOADS
    } + "/Cloudform"

    /** Saves [files] in the phone's own folders, by kind. */
    fun save(ctx: Context, files: List<PcFile>) {
        if (files.isEmpty()) return
        val app = ctx.applicationContext
        val what = if (files.size == 1) "“${files[0].name}”" else "${files.size} files"
        Toast.makeText(app, "Saving $what to this phone", Toast.LENGTH_SHORT).show()
        run(app, files, what) { f -> made(app, f) }
    }

    /** "Save to…": [f] into [to], a document the user picked. */
    fun saveTo(ctx: Context, f: PcFile, to: Uri) {
        val app = ctx.applicationContext
        Toast.makeText(app, "Saving “${f.name}”", Toast.LENGTH_SHORT).show()
        run(app, listOf(f), "“${f.name}”") { to }
    }

    /** A new, pending entry in the folder [f]'s kind goes to. */
    private fun made(ctx: Context, f: PcFile): Uri {
        val collection = when {
            f.mime.startsWith("image/") -> MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
            f.mime.startsWith("video/") -> MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
            else -> MediaStore.Downloads.EXTERNAL_CONTENT_URI
        }
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, f.name)
            put(MediaStore.MediaColumns.MIME_TYPE, f.mime)
            put(MediaStore.MediaColumns.RELATIVE_PATH, folderFor(f.mime))
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        return ctx.contentResolver.insert(collection, values) ?: refused()
    }

    // What went wrong here has words of its own, so none of it is thrown as an IOException: those
    // all read as "Can't reach your PC" ([plain]), which is only true of a broken connection.
    private fun refused(): Nothing = error("This phone wouldn't take the file.")

    private fun run(app: Context, files: List<PcFile>, what: String, target: (PcFile) -> Uri) {
        val g = app.graph
        val id = ids.incrementAndGet()
        g.scope.launch(Dispatchers.IO) {
            var saved = 0
            var last: Pair<Uri, PcFile>? = null
            var why: String? = null
            files.forEachIndexed { i, f ->
                note(app, id, what, i, files.size, 0, 0)
                var uri: Uri? = null
                try {
                    uri = target(f)
                    copy(app, f, uri) { done, total -> note(app, id, what, i, files.size, done, total) }
                    if (uri.authority == MediaStore.AUTHORITY) {
                        app.contentResolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
                    }
                    saved++
                    last = uri to f
                } catch (e: Exception) {
                    // Our own half-written copy: it never was a file on this phone.
                    uri?.let { u ->
                        runCatching { if (u.authority == MediaStore.AUTHORITY) app.contentResolver.delete(u, null, null) else DocumentsContract.deleteDocument(app.contentResolver, u) }
                    }
                    why = e.plain()
                }
            }
            done(app, id, files, saved, last, why)
        }
    }

    private fun copy(ctx: Context, f: PcFile, to: Uri, onBytes: (Long, Long) -> Unit) {
        ctx.graph.http.newCall(Request.Builder().url(f.url).build()).execute().use { resp ->
            // A 401 is this phone signed out: the app's own client has asked the core, which takes it to pairing.
            if (!resp.isSuccessful) error(if (resp.code == 401) SIGNED_OUT else "It couldn't be fetched (error ${resp.code}).")
            val body = resp.body ?: error("Nothing came.")
            val total = body.contentLength()
            var done = 0L
            var shown = 0L
            (runCatching { ctx.contentResolver.openOutputStream(to, "wt") }.getOrNull() ?: refused()).use { out ->
                body.byteStream().use { inp ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val n = inp.read(buf)
                        if (n < 0) break
                        // The phone's own side failing (its storage is full, say) isn't the PC being out of reach.
                        try {
                            out.write(buf, 0, n)
                        } catch (e: IOException) {
                            refused()
                        }
                        done += n
                        if (SystemClock.uptimeMillis() - shown > 700) {
                            shown = SystemClock.uptimeMillis()
                            onBytes(done, total)
                        }
                    }
                }
            }
        }
    }

    private fun base(ctx: Context) = NotificationCompat.Builder(ctx, CHANNEL).setSmallIcon(R.drawable.ic_stat_photo).setOnlyAlertOnce(true)

    private fun note(ctx: Context, id: Int, what: String, i: Int, n: Int, done: Long, total: Long) {
        // One file: its bytes; several: how many are done.
        val (max, at, unknown) = if (n == 1) Triple(100, if (total > 0) (done * 100 / total).toInt() else 0, total <= 0) else Triple(n, i, false)
        Notifications.post(
            ctx, id,
            base(ctx).setContentTitle("Saving $what to this phone").setOngoing(true).setProgress(max, at, unknown)
                .apply { if (n > 1) setContentText("${i + 1} of $n") }.build(),
        )
    }

    private fun done(ctx: Context, id: Int, files: List<PcFile>, saved: Int, last: Pair<Uri, PcFile>?, why: String?) {
        val n = files.size
        val title = when {
            saved == n && n == 1 -> "Saved “${files[0].name}”"
            saved == n -> "Saved $n files to this phone"
            saved == 0 && n == 1 -> "Couldn't save “${files[0].name}”"
            saved == 0 -> "Couldn't save the $n files"
            else -> "Saved $saved of $n files"
        }
        val text = when {
            why != null -> why
            n == 1 -> "In ${folderFor(files[0].mime)} · tap to open"
            else -> files.map { folderFor(it.mime) }.distinct().joinToString(", ", prefix = "In ")
        }
        val b = base(ctx).setContentTitle(title).setContentText(text).setAutoCancel(true)
        // One file saved: tapping opens it.
        if (n == 1 && last != null) {
            val open = Intent(Intent.ACTION_VIEW).setDataAndType(last.first, last.second.mime)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            b.setContentIntent(PendingIntent.getActivity(ctx, id, open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
        }
        Notifications.post(ctx, id, b.build())
    }
}
