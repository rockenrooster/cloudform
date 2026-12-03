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

/** A file on the PC, as a viewer's ⋮ menu offers it: where it is, what it's called, its type. */
data class PcFile(val url: String, val name: String, val mime: String)

/**
 * Copies of PC files kept on this phone from a viewer's ⋮ menu: in Downloads/Cloudform, or where
 * the user picked ("Save to…"). They go in the background with a notification, so closing the
 * viewer doesn't stop them; a half-written copy is removed.
 */
object Downloads {
    private const val CHANNEL = "downloads"
    private const val FOLDER = "Downloads/Cloudform"
    private val ids = AtomicInteger(4200)

    fun createChannel(ctx: Context) {
        ctx.getSystemService(NotificationManager::class.java)
            .createNotificationChannel(NotificationChannel(CHANNEL, "Saving to this phone", NotificationManager.IMPORTANCE_LOW))
    }

    /** [to]: a document the user picked; null for Downloads/Cloudform. */
    fun start(ctx: Context, f: PcFile, to: Uri?) {
        val app = ctx.applicationContext
        val g = app.graph
        val id = ids.incrementAndGet()
        Toast.makeText(app, if (to == null) "Saving “${f.name}” in $FOLDER" else "Saving “${f.name}”", Toast.LENGTH_SHORT).show()
        g.scope.launch(Dispatchers.IO) {
            val r = app.contentResolver
            var made: Uri? = null
            try {
                val target = to ?: r.insert(
                    MediaStore.Downloads.EXTERNAL_CONTENT_URI,
                    ContentValues().apply {
                        put(MediaStore.Downloads.DISPLAY_NAME, f.name)
                        put(MediaStore.Downloads.MIME_TYPE, f.mime)
                        put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/Cloudform")
                        put(MediaStore.Downloads.IS_PENDING, 1)
                    },
                ).also { made = it } ?: throw IOException("This phone wouldn't take the file.")
                g.http.newCall(Request.Builder().url(f.url).build()).execute().use { resp ->
                    if (!resp.isSuccessful) throw IOException("Your PC couldn't send it (error ${resp.code}).")
                    val body = resp.body ?: throw IOException("Your PC sent nothing.")
                    val total = body.contentLength()
                    var done = 0L
                    var shown = 0L
                    (r.openOutputStream(target, "wt") ?: throw IOException("This phone wouldn't take the file.")).use { out ->
                        body.byteStream().use { inp ->
                            val buf = ByteArray(64 * 1024)
                            while (true) {
                                val n = inp.read(buf)
                                if (n < 0) break
                                out.write(buf, 0, n)
                                done += n
                                if (SystemClock.uptimeMillis() - shown > 700) {
                                    shown = SystemClock.uptimeMillis()
                                    note(app, id, f, done, total)
                                }
                            }
                        }
                    }
                }
                made?.let { r.update(it, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null) }
                done(app, id, f, target, if (to == null) "In $FOLDER · tap to open" else "Tap to open")
            } catch (e: Exception) {
                // Our own half-written copy: it never was a file on this phone.
                made?.let { runCatching { r.delete(it, null, null) } }
                if (to != null) runCatching { DocumentsContract.deleteDocument(r, to) }
                failed(app, id, f, e.plain())
            }
        }
    }

    private fun base(ctx: Context) = NotificationCompat.Builder(ctx, CHANNEL).setSmallIcon(R.drawable.ic_stat_photo).setOnlyAlertOnce(true)

    private fun note(ctx: Context, id: Int, f: PcFile, done: Long, total: Long) {
        val pct = if (total > 0) (done * 100 / total).toInt() else 0
        Notifications.post(
            ctx, id,
            base(ctx).setContentTitle("Saving “${f.name}”").setOngoing(true).setProgress(100, pct, total <= 0).build(),
        )
    }

    private fun done(ctx: Context, id: Int, f: PcFile, uri: Uri, text: String) {
        val open = Intent(Intent.ACTION_VIEW).setDataAndType(uri, f.mime)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        Notifications.post(
            ctx, id,
            base(ctx).setContentTitle("Saved “${f.name}”").setContentText(text).setAutoCancel(true)
                .setContentIntent(PendingIntent.getActivity(ctx, id, open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
                .build(),
        )
    }

    private fun failed(ctx: Context, id: Int, f: PcFile, why: String) {
        Notifications.post(ctx, id, base(ctx).setContentTitle("Couldn't save “${f.name}”").setContentText(why).setAutoCancel(true).build())
    }
}
