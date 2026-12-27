package io.github.rockenrooster.cloudform.data

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.util.Log
import androidx.annotation.RequiresApi
import androidx.core.app.NotificationCompat
import io.github.rockenrooster.cloudform.R
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.work.Notifications
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.InputStream
import io.github.rockenrooster.cloudform.text.plural
import io.github.rockenrooster.cloudform.core.FfiException

/** Something to be done once, however many ask for it at the same time: they all wait until it's done. */
internal class Once {
    @Volatile private var done = false

    fun run(work: () -> Unit) {
        if (done) return
        synchronized(this) {
            if (done) return
            work()
            done = true
        }
    }
}

/**
 * Files going up to the PC from this phone: picked in Files, or shared to CloudForm from another app.
 * Kept on disk so they carry on after the app closes, and each one resumes where the PC says it got to.
 * On Android 14+ they run as a user-initiated transfer, so leaving the app doesn't stop them.
 */
object FileUploads {
    enum class State { Queued, Sending, Done, Failed }

    data class Item(
        val id: String,
        val uri: String,
        val name: String,
        val size: Long,
        val lib: Long,
        val dir: String,
        val uploadId: String? = null,
        val sent: Long = 0,
        val state: State = State.Queued,
        val error: String? = null,
        /** Where it landed on the PC. */
        val path: String? = null,
        /** A kept-backed-up phone folder's file: it counts as sent there once this is done. */
        val origin: Origin? = null,
    )

    /** A file of a kept-backed-up phone folder ([PhoneFolders]): the folder, the file, and its "size:modified". */
    data class Origin(val folder: String, val doc: String, val stamp: String)

    private const val TAG = "FileUploads"
    /**
     * How much of a file goes in one piece. A piece counts once all of it has arrived: on a connection
     * that keeps dropping, big ones may never get through; on a good one, small ones waste time.
     */
    private var piece = 2 * 1024 * 1024
    private const val SMALLEST = 256 * 1024
    private const val BIGGEST = 8 * 1024 * 1024

    private fun smaller() {
        piece = maxOf(SMALLEST, piece / 2)
    }

    private fun arrived(tookMs: Long) {
        if (tookMs < 2_000) piece = minOf(BIGGEST, piece * 2) else if (tookMs > 15_000) smaller()
    }
    private const val CHANNEL = "uploads"
    const val NOTIFICATION_ID = 7
    private const val JOB_ID = 4107

    private val _items = MutableStateFlow<List<Item>>(emptyList())
    val items: StateFlow<List<Item>> = _items
    private val lock = Mutex()
    private var runner: Job? = null
    private val loaded = Once()
    private val saving = Any()

    private fun file(ctx: Context) = File(ctx.filesDir, "file-uploads.json")

    /** Copies of files shared from other apps wait here until they're sent. */
    fun outbox(ctx: Context) = File(ctx.cacheDir, "outbox").apply { mkdirs() }

    /**
     * A file's own modified time (ms), which its copy on the PC keeps: from a document's or
     * MediaStore's record, or a file's own date. Null when nothing says.
     */
    fun modifiedAt(ctx: Context, uri: Uri): Long? = runCatching {
        when (uri.scheme) {
            "file" -> uri.path?.let { File(it).lastModified() }
            "content" -> ctx.contentResolver.query(uri, null, null, null, null)?.use { c ->
                if (!c.moveToFirst()) return@use null
                fun long(column: String) = c.getColumnIndex(column).takeIf { it >= 0 && !c.isNull(it) }?.let(c::getLong)
                long(DocumentsContract.Document.COLUMN_LAST_MODIFIED) ?: long(MediaStore.MediaColumns.DATE_MODIFIED)?.times(1000)
            }
            else -> null
        }
    }.getOrNull()?.takeIf { it > 0 }

    /** Reads the list, the first time anyone asks for it; whoever asks meanwhile waits for it. */
    fun load(ctx: Context) = loaded.run {
        _items.value = runCatching {
            val a = JSONArray(file(ctx).readText())
            (0 until a.length()).map { i ->
                val o = a.getJSONObject(i)
                Item(
                    o.getString("id"), o.getString("uri"), o.getString("name"), o.getLong("size"), o.getLong("lib"), o.getString("dir"),
                    o.optString("upload_id").ifEmpty { null }, o.optLong("sent"), State.valueOf(o.optString("state", "Queued")),
                    o.optString("error").ifEmpty { null }, o.optString("path").ifEmpty { null },
                    o.optString("origin_doc").ifEmpty { null }?.let { Origin(o.getString("origin_folder"), it, o.getString("origin_stamp")) },
                ).let { if (it.state == State.Sending) it.copy(state = State.Queued) else it }
            }
        }.getOrDefault(emptyList())
        // Once, after the update that made folders count a file as sent only when it is: the files
        // still waiting learn where they came from, and their folders stop counting them as sent.
        PhoneFolders.adopt(ctx, _items.value)?.let {
            _items.value = it
            save(ctx)
        }
    }

    private var savedAt = 0L

    private fun save(ctx: Context) = synchronized(saving) { // so an older list never lands on a newer one
        savedAt = SystemClock.elapsedRealtime()
        val a = JSONArray()
        _items.value.forEach {
            val o = JSONObject().put("id", it.id).put("uri", it.uri).put("name", it.name).put("size", it.size).put("lib", it.lib).put("dir", it.dir)
                .put("upload_id", it.uploadId ?: "").put("sent", it.sent).put("state", it.state.name).put("error", it.error ?: "").put("path", it.path ?: "")
            it.origin?.let { g -> o.put("origin_folder", g.folder).put("origin_doc", g.doc).put("origin_stamp", g.stamp) }
            a.put(o)
        }
        runCatching { file(ctx).writeAtomically(a.toString()) }
        Unit
    }

    /**
     * While files go up the list on disk follows every few seconds, not with each file: it's written
     * whole, and with thousands waiting that was more to write than the files were. What a crash
     * leaves out goes again, and the PC knows a file it has.
     */
    private fun saveSoon(ctx: Context) {
        if (SystemClock.elapsedRealtime() - savedAt > 3_000) save(ctx)
    }

    private fun update(ctx: Context, id: String, persist: Boolean = true, f: (Item) -> Item) {
        _items.update { list -> list.map { if (it.id == id) f(it) else it } }
        if (persist) save(ctx)
    }

    /**
     * Queues files ([uri], name, size) for [dir] in library [lib], and (unless told not to) starts
     * sending. [origins], when given, line up with [files] (a kept-backed-up folder's files).
     */
    fun add(ctx: Context, lib: Long, dir: String, files: List<Triple<Uri, String, Long>>, send: Boolean = true, origins: List<Origin?> = emptyList()) {
        load(ctx)
        val now = System.nanoTime()
        _items.update { it + files.mapIndexed { i, (u, n, s) -> Item("$now-$i-${n.hashCode()}", u.toString(), n, s, lib, dir, origin = origins.getOrNull(i)) } }
        save(ctx)
        if (send) start(ctx)
    }

    /**
     * What the list knows of a phone folder's files: those still to go where it backs up to ([waiting]:
     * document ids of the waiting, sending and failed), and those that went ([sent]).
     */
    class FolderFiles(val waiting: Set<String>, val sent: Set<Went>)

    /** A folder file that went: the document, how it was then (its stamp), and where to on the PC. */
    data class Went(val doc: String, val stamp: String, val lib: Long, val dir: String)

    /** Phone folder [folder]'s files as the list has them now; it backs up into [dir] of library [lib]. */
    fun fromFolder(folder: String, lib: Long, dir: String): FolderFiles = folderFiles(_items.value, folder, lib, dir)

    internal fun folderFiles(items: List<Item>, folder: String, lib: Long, dir: String): FolderFiles {
        val (done, toGo) = items.filter { it.origin?.folder == folder }.partition { it.state == State.Done }
        return FolderFiles(
            // One still being sent to where the folder backed up to before goes to the new place too.
            waiting = toGo.filter { goesInto(it, lib, dir) }.mapNotNull { it.origin?.doc }.toSet(),
            sent = done.mapNotNull { item -> item.origin?.let { Went(it.doc, it.stamp, item.lib, item.dir) } }.toSet(),
        )
    }

    /** Whether [item] goes into [dir] of library [lib], or into a folder in it. */
    internal fun goesInto(item: Item, lib: Long, dir: String): Boolean =
        item.lib == lib && (dir.isEmpty() || item.dir == dir || item.dir.startsWith("$dir/"))

    /**
     * Phone folder [folder]'s files waiting to go (or that failed) to a place it doesn't back up to
     * any more: it backs up into [dir] of library [lib] now. One being sent finishes where it was going.
     */
    internal fun misplaced(items: List<Item>, folder: String, lib: Long, dir: String): List<Item> =
        items.filter { it.origin?.folder == folder && (it.state == State.Queued || it.state == State.Failed) && !goesInto(it, lib, dir) }

    /** Takes [misplaced] files off the list: the folder's pass then queues them for where it backs up now. */
    fun dropMisplaced(ctx: Context, folder: String, lib: Long, dir: String): Int {
        load(ctx)
        val gone = misplaced(_items.value, folder, lib, dir)
        if (gone.isEmpty()) return 0
        gone.forEach { dropCopy(ctx, it) }
        _items.update { it - gone.toSet() }
        save(ctx)
        return gone.size
    }

    fun retry(ctx: Context, id: String) {
        update(ctx, id) { it.copy(state = State.Queued, error = null) }
        start(ctx)
    }

    /** Forgets finished ones (and failed ones the user let go). */
    fun clearFinished(ctx: Context) {
        val gone = _items.value.filter { it.state == State.Done || it.state == State.Failed }
        // A sent folder file leaves the list only once its folder's record has it: the record is
        // written in batches while sending, and until then the list is what keeps it from going again.
        PhoneFolders.keepSent(ctx, gone.filter { it.state == State.Done })
        gone.forEach { dropCopy(ctx, it) }
        _items.update { it - gone.toSet() }
        save(ctx)
        dropNoticeIfIdle(ctx)
    }

    /** Takes a file off the list. True when it's a kept-backed-up folder's: the next backup sends it after all. */
    fun cancel(ctx: Context, id: String): Boolean {
        val item = _items.value.firstOrNull { it.id == id }
        item?.let { dropCopy(ctx, it) }
        _items.update { list -> list.filterNot { it.id == id } }
        save(ctx)
        dropNoticeIfIdle(ctx)
        return item?.origin != null
    }

    /** A "waiting" or "didn't go" notice mustn't outlive the files it was about. */
    private fun dropNoticeIfIdle(ctx: Context) {
        if (_items.value.none { it.state == State.Queued || it.state == State.Sending || it.state == State.Failed }) {
            ctx.getSystemService(NotificationManager::class.java).cancel(NOTIFICATION_ID)
        }
    }

    private fun dropCopy(ctx: Context, it: Item) {
        val u = Uri.parse(it.uri)
        if (u.scheme == "file" && u.path?.startsWith(outbox(ctx).path) == true) File(u.path!!).delete()
    }

    /** Sends whatever is queued: as a user-initiated transfer on Android 14+, else while the app runs. */
    fun start(ctx: Context) {
        load(ctx)
        if (_items.value.none { it.state == State.Queued }) return
        if (Build.VERSION.SDK_INT >= 34 && scheduleJob(ctx)) return
        val g = ctx.applicationContext.graph
        if (runner?.isActive == true) return
        runner = g.scope.launch {
            // ponytail: retries every 2 minutes while the app's process lives; the job above covers Android 14+.
            while (!runAll(ctx.applicationContext)) delay(120_000)
        }
    }

    @RequiresApi(34)
    private fun scheduleJob(ctx: Context): Boolean {
        val net = NetworkRequest.Builder().addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET).build()
        val bytes = _items.value.filter { it.state == State.Queued }.sumOf { it.size - it.sent }
        val job = JobInfo.Builder(JOB_ID, ComponentName(ctx, FileUploadJobService::class.java))
            .setUserInitiated(true)
            .setRequiredNetwork(net)
            .setEstimatedNetworkBytes(0, bytes)
            .build()
        return runCatching { ctx.getSystemService(JobScheduler::class.java).schedule(job) == JobScheduler.RESULT_SUCCESS }
            .onFailure { Log.w(TAG, "couldn't schedule the upload job", it) }
            .getOrDefault(false)
    }

    /**
     * Sends every queued file, one at a time. Returns false if the PC couldn't be reached (or had a
     * hiccup) with files still waiting: they stay queued, with what the PC has, for the next try.
     * With nothing queued it does nothing, quietly (every backup pass asks).
     */
    suspend fun runAll(ctx: Context): Boolean = lock.withLock {
        load(ctx)
        val g = ctx.graph
        var reached = true
        var tried = 0
        var sent = 0
        // Folder files count as sent in their folder only now that they are: in batches, and at the end.
        // And only where the folder backs up to now (one that went on to the old place after "Back up
        // somewhere else" goes again, to the new one).
        val arrived = mutableListOf<Item>()
        fun record() {
            if (arrived.isEmpty()) return
            PhoneFolders.keepSent(ctx, arrived.toList())
            arrived.clear()
        }
        try {
            while (true) {
                val next = _items.value.firstOrNull { it.state == State.Queued } ?: break
                tried++
                update(ctx, next.id, persist = false) { it.copy(state = State.Sending, error = null) }
                saveSoon(ctx)
                notify(ctx)
                try {
                    val path = send(ctx, g, next.id)
                    // A shared file's copy goes only once the list on disk says it went.
                    val copy = next.uri.startsWith("file:")
                    update(ctx, next.id, persist = copy) { it.copy(state = State.Done, path = path, sent = it.size) }
                    dropCopy(ctx, next)
                    sent++
                    if (next.origin != null) {
                        arrived += next
                        if (arrived.size >= 25) record()
                    }
                } catch (e: CancellationException) {
                    update(ctx, next.id) { it.copy(state = State.Queued) }
                    throw e
                } catch (e: FfiException.Server) {
                    if (e.status.toInt() >= 500 || e.status.toInt() == 408 || e.status.toInt() == 429) {
                        // The PC is busy or restarting: try again later, from where it got to.
                        update(ctx, next.id) { it.copy(state = State.Queued, error = e.plain()) }
                        reached = false
                        break
                    }
                    update(ctx, next.id) { it.copy(state = State.Failed, error = e.plain()) }
                } catch (e: FfiException.Paused) {
                    // A drive that's away or full comes back; a read-only folder doesn't.
                    if (e.code == "read_only") {
                        update(ctx, next.id) { it.copy(state = State.Failed, error = e.plain()) }
                    } else {
                        update(ctx, next.id) { it.copy(state = State.Queued, error = e.plain()) }
                        reached = false
                        break
                    }
                } catch (e: Unsendable) {
                    update(ctx, next.id) { it.copy(state = State.Failed, error = e.message) }
                } catch (e: FfiException.Unauthorized) {
                    // Signed out on the PC: back to pairing; once paired again, "try again" sends it.
                    g.session.check(e)
                    update(ctx, next.id) { it.copy(state = State.Failed, error = e.plain()) }
                } catch (e: FfiException.NotPaired) {
                    // Nothing goes until this phone is paired again; waiting would only retry forever.
                    update(ctx, next.id) { it.copy(state = State.Failed, error = e.plain()) }
                } catch (e: Exception) {
                    // Lost connection and the like: back in the queue, keeping what the PC already has.
                    update(ctx, next.id) { it.copy(state = State.Queued, error = e.plain()) }
                    reached = false
                    break
                }
            }
        } finally {
            if (tried > 0) save(ctx)
            record()
        }
        if (tried == 0) return@withLock true
        if (sent > 0) g.listingChanged.value++
        notify(ctx, finished = reached, sent = sent)
        reached
    }

    /** A file this phone can't send (gone, or changed while sending): it fails instead of waiting. */
    private class Unsendable(message: String) : Exception(message)

    /** Sends one file through the core, chunk by chunk, from where the PC got to; the path it landed at. */
    private suspend fun send(ctx: Context, g: io.github.rockenrooster.cloudform.Graph, id: String, fresh: Boolean = false): String = withContext(Dispatchers.IO) {
        val item = _items.value.first { it.id == id }
        var offset = if (fresh) 0L else item.sent
        try {
            val uploadId: String = (if (fresh) null else item.uploadId) ?: run {
                val u = g.core.fileUploadStart(item.lib, item.dir, item.name, item.size.toULong(), modifiedAt(ctx, Uri.parse(item.uri)))
                offset = u.offset.toLong()
                // Kept at once for a file of several pieces: it resumes by this after a crash.
                update(ctx, id, persist = item.size > piece) { it.copy(uploadId = u.uploadId, sent = offset) }
                u.uploadId
            }
            while (true) {
                var again = false
                val input: InputStream = ctx.contentResolver.openInputStream(Uri.parse(item.uri))
                    ?: throw Unsendable("“${item.name}” can't be read any more.")
                input.use { s ->
                    skipFully(s, offset)
                    var buf = ByteArray(0)
                    var lastNote = 0L
                    while (offset < item.size) {
                        val want = minOf(piece.toLong(), item.size - offset).toInt()
                        if (buf.size < want) buf = ByteArray(want)
                        val n = readFully(s, buf, want)
                        if (n <= 0) throw Unsendable("“${item.name}” got shorter while it was sending.")
                        val began = SystemClock.elapsedRealtime()
                        val at = g.core.fileUploadChunk(uploadId, offset.toULong(), if (n == buf.size) buf else buf.copyOf(n)).toLong()
                        arrived(SystemClock.elapsedRealtime() - began)
                        if (at != offset + n) {
                            // The PC holds a different amount than we thought: go on from what it has.
                            offset = at
                            update(ctx, id) { it.copy(sent = at) }
                            again = true
                            return@use
                        }
                        offset = at
                        update(ctx, id, persist = false) { it.copy(sent = at) }
                        if (System.currentTimeMillis() - lastNote > 700) {
                            lastNote = System.currentTimeMillis()
                            saveSoon(ctx)
                            notify(ctx)
                        }
                    }
                }
                if (!again) break
            }
            g.core.fileUploadCommit(uploadId)
        } catch (e: FfiException.Network) {
            smaller()
            throw e
        } catch (e: FfiException.Server) {
            // The PC let go of an upload left too long: once, start it again from the beginning.
            if (e.status.toInt() == 404 && !fresh && item.uploadId != null) send(ctx, g, id, fresh = true) else throw e
        }
    }

    private fun skipFully(s: InputStream, n: Long) {
        var left = n
        val buf = ByteArray(64 * 1024)
        while (left > 0) {
            val k = s.skip(left)
            if (k > 0) {
                left -= k
                continue
            }
            val r = s.read(buf, 0, minOf(buf.size.toLong(), left).toInt())
            if (r < 0) break
            left -= r
        }
    }

    private fun readFully(s: InputStream, buf: ByteArray, want: Int): Int {
        var got = 0
        while (got < want) {
            val r = s.read(buf, got, want - got)
            if (r < 0) break
            got += r
        }
        return got
    }

    fun createChannel(ctx: Context) {
        ctx.getSystemService(NotificationManager::class.java)
            .createNotificationChannel(NotificationChannel(CHANNEL, "Files going to Cloud", NotificationManager.IMPORTANCE_LOW))
    }

    /** [sent]: how many went in the run that just [finished] (older ones may still be listed). */
    fun notification(ctx: Context, finished: Boolean = false, sent: Int = 0): Notification {
        val all = _items.value
        val active = all.filter { it.state == State.Queued || it.state == State.Sending }
        val failed = all.count { it.state == State.Failed }
        val b = NotificationCompat.Builder(ctx, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_photo)
            .setContentIntent(Notifications.openApp(ctx, "uploads"))
            .setOnlyAlertOnce(true)
        if (!finished && active.isNotEmpty() && active.none { it.state == State.Sending }) {
            b.setContentTitle("${plural(active.size, "file")} waiting to go to Cloud")
                .setContentText("They go as soon as ${Words.current.pc} can be reached.")
        } else if (!finished && active.isNotEmpty()) {
            val cur = all.firstOrNull { it.state == State.Sending } ?: active.first()
            val total = active.sumOf { it.size } + 1
            val bytes = active.sumOf { it.sent }
            b.setContentTitle("Sending ${plural(active.size, "file")} to Cloud")
                .setContentText(cur.name)
                .setProgress(1000, (bytes * 1000 / total).toInt(), false)
                .setOngoing(true)
        } else {
            b.setContentTitle(if (failed > 0) "${plural(failed, "file")} didn't go to Cloud" else "Sent ${plural(sent, "file")} to Cloud")
                .setContentText(if (failed > 0) "Tap to try them again." else "They're in Files.")
                .setAutoCancel(true)
        }
        return b.build()
    }

    /** The notice posted last: the job hands it back to Android as it ends (see FileUploadJobService). */
    @Volatile var lastNotice: Notification? = null
        private set

    private fun notify(ctx: Context, finished: Boolean = false, sent: Int = 0) {
        runCatching { Notifications.post(ctx, NOTIFICATION_ID, notification(ctx, finished, sent).also { lastNotice = it }) }
    }
}

/** Replaces the file in one step (a temporary file, then a rename): a crash mid-write can't leave it half there. */
internal fun File.writeAtomically(text: String) {
    val tmp = File(parentFile, "$name.tmp")
    tmp.writeText(text)
    if (!tmp.renameTo(this)) {
        delete()
        tmp.renameTo(this)
    }
}

/** Android 14+: file uploads as a user-initiated data transfer, so they finish after the app closes. */
@RequiresApi(34)
class FileUploadJobService : JobService() {
    private var job: Job? = null

    override fun onStartJob(params: JobParameters): Boolean {
        val g = graph
        // A fresh process hasn't read the list yet; and Android may run the job again after the
        // files were taken off it: then there's nothing to send or show.
        FileUploads.load(this)
        if (FileUploads.items.value.none { it.state == FileUploads.State.Queued }) return false
        FileUploads.createChannel(this)
        setNotification(params, FileUploads.NOTIFICATION_ID, FileUploads.notification(this), JOB_END_NOTIFICATION_POLICY_DETACH)
        job = g.scope.launch {
            var again = false
            try {
                // Couldn't reach the PC: Android runs the job again once there's a network.
                again = !FileUploads.runAll(this@FileUploadJobService)
            } finally {
                // Android keeps the job's own notice once it ends, and it can land after ours: make it
                // the last one posted, or a sent file would still read "waiting".
                FileUploads.lastNotice?.let {
                    runCatching { setNotification(params, FileUploads.NOTIFICATION_ID, it, JOB_END_NOTIFICATION_POLICY_DETACH) }
                }
                jobFinished(params, again)
            }
        }
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        job?.cancel()
        return params.stopReason != JobParameters.STOP_REASON_USER
    }
}
