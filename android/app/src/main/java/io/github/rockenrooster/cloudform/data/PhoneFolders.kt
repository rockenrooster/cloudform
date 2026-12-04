package io.github.rockenrooster.cloudform.data

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/**
 * Folders of other files on this phone (Documents, Download, ...) that the user picked once with
 * Android's folder picker. Each pick grants that folder alone: no all-files permission. A picked
 * folder can be kept backed up, one way: new and changed files go to a folder on the PC on the
 * backup schedule and network rules; nothing is ever deleted on either side.
 */
object PhoneFolders {
    data class Picked(
        val uri: String,
        val name: String,
        /** Kept backed up into this library and folder; null: not backed up. */
        val lib: Long? = null,
        val libName: String = "",
        val dir: String = "",
    )

    data class Doc(val id: String, val name: String, val isDir: Boolean, val size: Long, val modified: Long, val mime: String)

    private const val TAG = "PhoneFolders"
    private const val PREFS = "phone_folders"
    private const val ADOPTED = "origins_adopted"

    private fun prefs(ctx: Context) = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    fun all(ctx: Context): List<Picked> = runCatching {
        val a = JSONArray(prefs(ctx).getString("picked", "[]"))
        (0 until a.length()).map { i ->
            val o = a.getJSONObject(i)
            Picked(
                o.getString("uri"), o.getString("name"),
                if (o.has("lib") && !o.isNull("lib")) o.getLong("lib") else null,
                o.optString("lib_name"), o.optString("dir"),
            )
        }
    }.getOrDefault(emptyList())

    private fun save(ctx: Context, list: List<Picked>) {
        val a = JSONArray()
        list.forEach { a.put(JSONObject().put("uri", it.uri).put("name", it.name).put("lib", it.lib ?: JSONObject.NULL).put("lib_name", it.libName).put("dir", it.dir)) }
        prefs(ctx).edit().putString("picked", a.toString()).apply()
    }

    /** Adds a folder the picker returned, keeping read access to it across restarts. */
    fun add(ctx: Context, tree: Uri): Picked {
        runCatching { ctx.contentResolver.takePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
        val name = runCatching {
            ctx.contentResolver.query(docUri(tree, rootId(tree)), arrayOf(Document.COLUMN_DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(0) else null
            }
        }.getOrNull() ?: tree.lastPathSegment?.substringAfterLast(':')?.substringAfterLast('/') ?: "Folder"
        val p = Picked(tree.toString(), name)
        save(ctx, all(ctx).filterNot { it.uri == p.uri } + p)
        return p
    }

    fun remove(ctx: Context, uri: String) {
        runCatching { ctx.contentResolver.releasePersistableUriPermission(Uri.parse(uri), Intent.FLAG_GRANT_READ_URI_PERMISSION) }
        synchronized(records) {
            save(ctx, all(ctx).filterNot { it.uri == uri })
            manifest(ctx, uri).delete()
        }
    }

    /**
     * Keeps [uri] backed up into [dir] in library [lib] (null stops it). The folder's record of what
     * went is about one place: stopped, or backing up somewhere else now, it starts over, so the
     * whole folder goes to the new place.
     */
    fun setBackup(ctx: Context, uri: String, lib: Long?, libName: String, dir: String) = synchronized(records) {
        val before = all(ctx).firstOrNull { it.uri == uri }
        save(ctx, all(ctx).map { if (it.uri == uri) it.copy(lib = lib, libName = libName, dir = dir) else it })
        if (!samePlace(before, lib, dir)) manifest(ctx, uri).delete()
    }

    /** Whether a folder that backed up as [before] still backs up to the same place, into [dir] of [lib]. */
    internal fun samePlace(before: Picked?, lib: Long?, dir: String): Boolean = lib != null && before?.lib == lib && before.dir == dir

    fun rootId(tree: Uri): String = DocumentsContract.getTreeDocumentId(tree)

    fun docUri(tree: Uri, id: String): Uri = DocumentsContract.buildDocumentUriUsingTree(tree, id)

    /** What's in folder [id] of picked folder [tree], folders first. */
    fun children(ctx: Context, tree: Uri, id: String): List<Doc> {
        val cols = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE, Document.COLUMN_SIZE, Document.COLUMN_LAST_MODIFIED)
        val out = mutableListOf<Doc>()
        ctx.contentResolver.query(DocumentsContract.buildChildDocumentsUriUsingTree(tree, id), cols, null, null, null)?.use { c ->
            while (c.moveToNext()) {
                val mime = c.getString(2) ?: ""
                out += Doc(
                    c.getString(0), c.getString(1) ?: "file", mime == Document.MIME_TYPE_DIR,
                    if (c.isNull(3)) 0 else c.getLong(3), if (c.isNull(4)) 0 else c.getLong(4), mime,
                )
            }
        }
        return out.sortedWith(compareBy({ !it.isDir }, { it.name.lowercase() }))
    }

    /** One at a time on the folders' records: the sender, the upload list and a folder's own settings all change them. */
    private val records = Any()

    /** One pass over the folders at a time: a second one waits, then finds the first one's files on the list. */
    private val passes = Any()

    /** What was sent from a picked folder: document id → "size:modified". */
    private fun manifest(ctx: Context, uri: String) = File(ctx.filesDir, "phone-folders/${uri.hashCode().toUInt()}.json")

    private fun readManifest(f: File): MutableMap<String, String> = runCatching {
        val o = JSONObject(f.readText())
        o.keys().asSequence().associateWith { o.getString(it) }.toMutableMap()
    }.getOrDefault(mutableMapOf())

    private fun writeManifest(f: File, m: Map<String, String>) {
        f.parentFile?.mkdirs()
        val o = JSONObject()
        m.forEach { (k, v) -> o.put(k, v) }
        runCatching { f.writeAtomically(o.toString()) }
    }

    /** How a file was when it went: a change in either makes it go again. */
    fun stamp(d: Doc) = "${d.size}:${d.modified}"

    /**
     * Whether a folder's file goes up now, into [dir] of library [lib]. Not when it's on the upload
     * list already ([listed]: waiting, sending or failed, or sent to that very place as it is now),
     * and not when the folder's record has it as it is now ([sent]: document id → stamp).
     */
    fun shouldQueue(d: Doc, sent: Map<String, String>, listed: FileUploads.FolderFiles, lib: Long, dir: String): Boolean =
        !d.isDir && d.id !in listed.waiting && sent[d.id] != stamp(d) && FileUploads.Went(d.id, stamp(d), lib, dir) !in listed.sent

    /**
     * Queues the new and changed files of every backed-up folder (a changed file goes up as a new
     * copy; nothing on the PC is replaced or deleted). A file counts as sent only once its upload
     * is done ([keepSent]), so one cancelled or failed goes again with the next pass. Files still
     * waiting to go where a folder backed up to before go where it backs up now. Returns how many
     * it queued.
     *
     * Nothing goes twice: the PC knows a file sent again, but only once it has come all the way.
     * The folder's record is written in batches while files go up, and a pass can run meanwhile (or
     * after the app was stopped mid-run): what the upload list shows as sent to the same place
     * counts as much as the record.
     */
    fun queueChanges(ctx: Context): Int = synchronized(passes) {
        FileUploads.load(ctx)
        var queued = 0
        for (p in all(ctx)) {
            val lib = p.lib ?: continue
            val tree = Uri.parse(p.uri)
            // Files still waiting to go where the folder backed up to before go where it backs up now.
            FileUploads.dropMisplaced(ctx, p.uri, lib, p.dir)
            // The list before the record: a sent file leaves the list only once the record has it.
            val listed = FileUploads.fromFolder(p.uri, lib, p.dir)
            val sent = readManifest(manifest(ctx, p.uri))
            val batch = mutableListOf<Triple<String, Triple<Uri, String, Long>, FileUploads.Origin>>() // dir on the PC, file, origin
            fun walk(id: String, rel: String, depth: Int) {
                if (depth > 20) return
                val kids = runCatching { children(ctx, tree, id) }.getOrElse {
                    Log.w(TAG, "can't read ${p.name}/$rel", it)
                    return
                }
                val to = joinPath(p.dir, rel)
                for (d in kids) {
                    if (d.isDir) walk(d.id, joinPath(rel, d.name), depth + 1)
                    else if (shouldQueue(d, sent, listed, lib, to)) {
                        batch += Triple(to, Triple(docUri(tree, d.id), d.name, d.size), FileUploads.Origin(p.uri, d.id, stamp(d)))
                    }
                }
            }
            walk(rootId(tree), "", 0)
            batch.groupBy { it.first }.forEach { (dir, files) ->
                FileUploads.add(ctx, lib, dir, files.map { it.second }, send = false, origins = files.map { it.third })
            }
            queued += batch.size
        }
        queued
    }

    /** These folder files arrived on the PC: they count as sent (in folders still kept backed up). */
    private fun markSent(ctx: Context, arrived: List<FileUploads.Origin>) {
        if (arrived.isEmpty()) return
        synchronized(records) {
            val kept = all(ctx).filter { it.lib != null }.map { it.uri }.toSet()
            arrived.groupBy { it.folder }.forEach { (folder, files) ->
                if (folder !in kept) return@forEach // backup off: turned on again, it sends everything
                val f = manifest(ctx, folder)
                val m = readManifest(f)
                if (files.all { m[it.doc] == it.stamp }) return@forEach
                files.forEach { m[it.doc] = it.stamp }
                writeManifest(f, m)
            }
        }
    }

    /**
     * These folder files are sent: their folders' records get them. The sender calls this in batches
     * while it sends, and "Clear finished" before they leave the list (from then on the record is all
     * that keeps them from going again). Only those that went where their folder backs up to now.
     */
    fun keepSent(ctx: Context, done: List<FileUploads.Item>) {
        if (done.isEmpty()) return
        synchronized(records) { markSent(ctx, sentHere(done, all(ctx))) }
    }

    /** Of [done], the files that went where their folder (in [folders]) backs up to now. */
    internal fun sentHere(done: List<FileUploads.Item>, folders: List<Picked>): List<FileUploads.Origin> {
        val kept = folders.filter { it.lib != null }.associateBy { it.uri }
        return done.mapNotNull { item ->
            val p = kept[item.origin?.folder] ?: return@mapNotNull null
            item.origin.takeIf { FileUploads.goesInto(item, p.lib!!, p.dir) }
        }
    }

    /**
     * Once: folder files still on the upload list from before a file counted as sent only on arrival.
     * Each learns where it came from, and its folder stops counting it as sent. Null when there was
     * nothing to do (or it was done before).
     */
    fun adopt(ctx: Context, items: List<FileUploads.Item>): List<FileUploads.Item>? {
        val prefs = prefs(ctx)
        if (prefs.getBoolean(ADOPTED, false)) return null
        prefs.edit().putBoolean(ADOPTED, true).apply()
        var out = items
        synchronized(records) {
            for (p in all(ctx).filter { it.lib != null }) {
                val tree = Uri.parse(p.uri)
                val f = manifest(ctx, p.uri)
                val m = readManifest(f)
                var changed = false
                out = out.map { item ->
                    if (item.origin != null || item.state == FileUploads.State.Done) return@map item
                    val doc = runCatching { DocumentsContract.getDocumentId(Uri.parse(item.uri)) }.getOrNull() ?: return@map item
                    val stamp = m[doc]
                    if (stamp == null || docUri(tree, doc).toString() != item.uri) return@map item
                    m.remove(doc)
                    changed = true
                    item.copy(origin = FileUploads.Origin(p.uri, doc, stamp))
                }
                if (changed) writeManifest(f, m)
            }
        }
        return out.takeIf { it != items }
    }
}
