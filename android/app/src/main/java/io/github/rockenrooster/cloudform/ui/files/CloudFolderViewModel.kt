package io.github.rockenrooster.cloudform.ui.files

import android.app.Application
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.Folder
import io.github.rockenrooster.cloudform.core.FolderEntry
import io.github.rockenrooster.cloudform.core.MediaItem
import io.github.rockenrooster.cloudform.core.MediaLibrary
import io.github.rockenrooster.cloudform.data.Cloud
import io.github.rockenrooster.cloudform.data.Downloads
import io.github.rockenrooster.cloudform.data.PcFile
import io.github.rockenrooster.cloudform.data.isPicture
import io.github.rockenrooster.cloudform.data.joinPath
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.gallery.Placeholders
import io.github.rockenrooster.cloudform.text.plural
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import kotlin.coroutines.coroutineContext
import io.github.rockenrooster.cloudform.core.CloudEntry
import io.github.rockenrooster.cloudform.core.CloudListing
import io.github.rockenrooster.cloudform.core.DownloadListener

/** What a download or open is doing right now, for the progress dialog. */
internal class Busy(val text: String, val job: Job? = null) {
    var done by mutableStateOf(0L)
    var total by mutableStateOf(0L)
}

/** One dialog at a time over a folder. */
internal sealed interface FolderDialog {
    data object NewFolder : FolderDialog
    data object RequestFiles : FolderDialog
    data class Rename(val entry: CloudEntry) : FolderDialog
    data class Move(val entries: List<CloudEntry>) : FolderDialog
    data class Share(val entries: List<CloudEntry>) : FolderDialog
    data class Delete(val entries: List<CloudEntry>) : FolderDialog
}

/** What the folder asks its screen to show: a message, or "moved to the Trash" with an Undo. */
internal sealed interface FolderEvent {
    class Say(val text: String) : FolderEvent
    class Trashed(val count: Int, val ids: List<Long>) : FolderEvent
}

/** A folder's contents in the order picked, split the way the screen shows them (worked out off the main thread). */
internal class FolderView(
    val entries: List<CloudEntry> = emptyList(),
    /** Subfolders: from the PC, or offline the ones the phone knows. */
    val dirs: List<CloudEntry> = emptyList(),
    val covers: Map<String, FolderEntry> = emptyMap(),
    /** A photo library's photos the phone knows. */
    val items: List<MediaItem> = emptyList(),
    /** A Files library's pictures. */
    val media: List<CloudEntry> = emptyList(),
    val others: List<CloudEntry> = emptyList(),
    /** Every picture, for the swipe viewer when shown as a list. */
    val pictures: List<CloudEntry> = emptyList(),
)

/**
 * A folder in Cloud, kept apart from its screen: the listing (from the PC, and what the phone knows
 * offline), its order, what's picked, the dialog that's open and the work done on them. One per
 * folder on the back stack, so a picked set or a dialog outlives a trip to another screen.
 */
internal class CloudFolderViewModel(app: Application, val libraryId: Long, val dir: String) : AndroidViewModel(app) {
    private val g = app.graph

    var library by mutableStateOf<MediaLibrary?>(null)
        private set
    var listing by mutableStateOf<CloudListing?>(null)
        private set
    var local by mutableStateOf<Folder?>(null)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    var refreshing by mutableStateOf(false)
        private set
    var view by mutableStateOf(FolderView())
        private set

    // What came in last, from the PC and from the phone's own index. The screen gets them ([listing],
    // [local]) together with their [view], once that's worked out.
    private var gotListing by mutableStateOf<CloudListing?>(null)
    private var gotLocal by mutableStateOf<Folder?>(null)

    val sel = mutableStateMapOf<String, CloudEntry>()
    val mediaSel = mutableStateMapOf<String, Boolean>()
    var busy by mutableStateOf<Busy?>(null)
        private set
    var dialog by mutableStateOf<FolderDialog?>(null)
    var viewing by mutableStateOf<Int?>(null)

    /** Shown the other way round (grid or list), remembered for the folder while the app runs. */
    var flipped by mutableStateOf(flippedViews["$libraryId/$dir"])
        private set

    val events = Channel<FolderEvent>(Channel.BUFFERED)
    private val reloads = MutableStateFlow(0)

    val photoLib get() = library?.kind != "files"
    val writable get() = listing?.writable ?: (library?.writable == true)

    /** Mostly documents: a list. Mostly photos (or only folders): a grid. Either can be flipped. */
    val asList get() = listing != null && (flipped ?: (view.others.size > (if (photoLib) view.items.size else view.media.size)))

    /** What the swipe viewer shows: a Files library's photos, or any library's when shown as a list. */
    val viewable get() = if (asList) view.pictures else view.media

    init {
        viewModelScope.launch {
            library = withContext(Dispatchers.IO) { runCatching { g.core.libraries() }.getOrNull()?.firstOrNull { it.id == libraryId } }
            reloads.combine(g.listingChanged) { a, b -> a to b }.collectLatest { load() }
        }
        // Sorted and split whenever the listing or the order changes.
        viewModelScope.launch {
            snapshotFlow { Triple(gotListing, gotLocal, g.settings.filesSort) }.collectLatest { (l, f, sort) ->
                val v = withContext(Dispatchers.Default) { split(l, f, sort, photoLib) }
                // All at once: a listing shown before its view would look like an empty folder for a moment.
                listing = l
                local = f
                view = v
            }
        }
    }

    private suspend fun load() {
        if (photoLib) gotLocal = withContext(Dispatchers.IO) { runCatching { g.core.folder(libraryId, dir) }.getOrNull()?.also { Placeholders.warm(it.items) } }
        try {
            gotListing = g.core.files(libraryId, dir)
            error = null
        } catch (e: CancellationException) {
            throw e // a newer load took over: it's not an error, and the newer one ends the pull
        } catch (e: Exception) {
            if (e is FfiException) g.session.check(e)
            error = e.plain()
            if (refreshing) say(e.plain())
        }
        refreshing = false
    }

    fun reload() {
        reloads.value++
    }

    fun refresh() {
        refreshing = true
        reload()
    }

    fun flip() {
        flipped = !asList
        flippedViews["$libraryId/$dir"] = flipped == true
    }

    fun pathOf(e: CloudEntry) = joinPath(dir, e.name)

    fun toggle(e: CloudEntry) {
        if (sel.remove(e.name) == null) sel[e.name] = e
    }

    private fun say(text: String) {
        events.trySend(FolderEvent.Say(text))
    }

    /** Does [f]; then says [done], clears the picks and reloads. */
    private fun act(done: String?, f: suspend () -> Unit) = viewModelScope.launch {
        try {
            f()
            if (done != null) say(done)
            sel.clear()
            reload()
        } catch (e: Exception) {
            say(e.plain())
        }
    }

    fun makeFolder(name: String) = act("Made “$name”") { g.core.makeFolder(libraryId, dir, name) }

    fun rename(e: CloudEntry, name: String) {
        if (name != e.name) act("Renamed") { g.core.renameFile(libraryId, pathOf(e), name) }
    }

    fun move(list: List<CloudEntry>, dest: String) = act("Moved ${plural(list.size, "item")}") { g.core.moveFiles(libraryId, list.map(::pathOf), dest) }

    fun showInAlbums(title: String) = act("“$title” is in Albums now") { g.core.linkFolder(libraryId, dir) }

    fun shareFolder(title: String) = act(null) { shareLink(getApplication(), title, g.core.linkFile(libraryId, dir, true)) }

    fun link(e: CloudEntry) = act(null) { shareLink(getApplication(), e.name, g.core.linkFile(libraryId, pathOf(e), e.isDir)) }

    fun requestFiles(title: String, note: String, expiresAt: Long?, maxBytes: Long?, perPerson: Boolean, password: String) = act(null) {
        val url = g.core.requestFiles(
            libraryId, dir, title, note.trim().ifEmpty { null }, expiresAt, maxBytes?.toULong(), perPerson, password.ifEmpty { null },
        )
        shareLink(getApplication(), title, url)
    }

    /** Saves the picked files on the phone ("Save to phone"). */
    fun savePicked() {
        val server = g.session.serverUrl ?: return
        Downloads.save(getApplication(), sel.values.filter { !it.isDir }.map { PcFile(Cloud.fileUrl(server, libraryId, pathOf(it)), it.name, mimeOf(it.name)) })
        sel.clear()
    }

    fun save(e: CloudEntry) {
        val server = g.session.serverUrl ?: return
        Downloads.save(getApplication(), listOf(PcFile(Cloud.fileUrl(server, libraryId, pathOf(e)), e.name, mimeOf(e.name))))
    }

    /** Downloads [es] into [into] (a cache folder), showing progress; null if it was cancelled or failed. */
    private suspend fun fetch(es: List<CloudEntry>, into: File, text: String): List<File>? {
        val b = Busy(text, coroutineContext[Job])
        busy = b
        var going: File? = null // the one coming down now
        return try {
            es.map { e ->
                val f = File(into, "${libraryId}_${pathOf(e).hashCode()}_${e.modifiedAt}/${e.name}")
                if (!f.exists() || f.length() != e.size) {
                    f.parentFile?.listFiles()?.forEach { it.delete() }
                    going = f
                    g.core.downloadFile(
                        libraryId, pathOf(e), f.absolutePath,
                        object : DownloadListener {
                            override fun onProgress(done: ULong, total: ULong?) {
                                b.done = done.toLong()
                                b.total = total?.toLong()?.takeIf { it > 0 } ?: e.size
                            }
                        },
                    )
                    going = null
                }
                f
            }
        } catch (e: CancellationException) {
            null
        } catch (e: Exception) {
            say(e.plain())
            null
        } finally {
            // Stopped halfway (cancelled, or the connection went): half a file is of no use to keep.
            going?.parentFile?.listFiles()?.forEach { it.delete() }
            busy = null
        }
    }

    fun cancelBusy() {
        busy?.job?.cancel()
        busy = null
    }

    /** A file (not a folder: the screen opens those): pictures in the swipe viewer, the rest in a phone app. */
    fun open(e: CloudEntry) {
        if ((asList || !photoLib) && isPicture(e.name)) {
            viewing = viewable.indexOf(e).coerceAtLeast(0)
            return
        }
        viewModelScope.launch {
            val f = fetch(listOf(e), File(getApplication<Application>().cacheDir, "open"), "Opening “${e.name}”")?.firstOrNull() ?: return@launch
            openOnPhone(getApplication(), f, ::say)
        }
    }

    /** Share as a copy to another app. */
    fun send(files: List<CloudEntry>) = viewModelScope.launch {
        val text = if (files.size == 1) "Getting “${files[0].name}” ready" else "Getting ${plural(files.size, "file")} ready"
        val got = fetch(files, File(getApplication<Application>().cacheDir, "shared"), text) ?: return@launch
        shareFiles(getApplication(), got)
    }

    /**
     * A phone renames and moves only what this account added (like it deletes): checks first, so a
     * dialog never opens just to be refused.
     */
    private fun ifOwned(list: List<CloudEntry>, what: String, then: () -> Unit) = viewModelScope.launch {
        try {
            val refused = g.core.refusedDeletes(libraryId, list.map(::pathOf))
            when {
                refused.isEmpty() -> then()
                refused.size == list.size -> say("From a phone you can $what only what you added. Do the others in Cloudform in a browser.")
                else -> say("${plural(refused.size, "of these isn't", "of these aren't")} yours: from a phone you can $what only what you added. Pick just yours, or use a browser.")
            }
        } catch (e: Exception) {
            say(e.plain())
        }
    }

    fun askRename() = sel.values.first().let { e -> ifOwned(listOf(e), "rename") { dialog = FolderDialog.Rename(e) } }

    fun askMove() = sel.values.toList().let { list -> ifOwned(list, "move") { dialog = FolderDialog.Move(list) } }

    /** Delete: only what this account may (the PC says which); the rest waits for a browser. */
    fun askDelete(list: List<CloudEntry>) = viewModelScope.launch {
        try {
            val refused = g.core.refusedDeletes(libraryId, list.map(::pathOf)).toSet()
            val ok = list.filter { pathOf(it) !in refused }
            if (ok.isEmpty()) say("From a phone you can delete only what you added. Delete the others in Cloudform in a browser.")
            else dialog = FolderDialog.Delete(ok)
        } catch (e: Exception) {
            say(e.plain())
        }
    }

    fun delete(list: List<CloudEntry>) = viewModelScope.launch {
        try {
            val ids = g.core.deleteFiles(libraryId, list.map(::pathOf))
            sel.clear()
            reload()
            events.send(FolderEvent.Trashed(list.size, ids))
        } catch (e: Exception) {
            say(e.plain())
        }
    }
}

/** Folders shown the other way round (grid or list), remembered while the app runs. */
private val flippedViews = mutableMapOf<String, Boolean>()

/** Folders first, then by the order picked in the menu (remembered for every folder); split for the screen. */
private fun split(listing: CloudListing?, local: Folder?, sort: String, photoLib: Boolean): FolderView {
    val entries = listing?.entries.orEmpty().sortedWith(
        when (sort) {
            "newest" -> compareBy<CloudEntry>({ !it.isDir }, { -it.modifiedAt }, { it.name.lowercase() })
            "size" -> compareBy({ !it.isDir }, { -it.size }, { it.name.lowercase() })
            else -> compareBy({ !it.isDir }, { it.name.lowercase() })
        },
    )
    return FolderView(
        entries = entries,
        // Offline: the folders the phone knows from its own index.
        dirs = if (listing != null) entries.filter { it.isDir } else local?.dirs.orEmpty().map { CloudEntry(it.name, true, 0, 0, null, null) },
        covers = local?.dirs.orEmpty().associateBy { it.name },
        items = local?.items.orEmpty(),
        media = if (photoLib) emptyList() else entries.filter { !it.isDir && isPicture(it.name) },
        others = entries.filter { !it.isDir && (if (photoLib) it.uid == null else !isPicture(it.name)) },
        pictures = entries.filter { !it.isDir && isPicture(it.name) },
    )
}
