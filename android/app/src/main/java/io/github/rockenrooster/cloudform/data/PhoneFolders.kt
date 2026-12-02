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
        save(ctx, all(ctx).filterNot { it.uri == uri })
        manifest(ctx, uri).delete()
    }

    /** Keeps [uri] backed up into [dir] in library [lib] (null stops it). */
    fun setBackup(ctx: Context, uri: String, lib: Long?, libName: String, dir: String) {
        save(ctx, all(ctx).map { if (it.uri == uri) it.copy(lib = lib, libName = libName, dir = dir) else it })
        if (lib == null) manifest(ctx, uri).delete()
    }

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
        runCatching { f.writeText(o.toString()) }
    }

    /**
     * Queues the new and changed files of every backed-up folder (a changed file goes up as a new
     * copy; nothing on the PC is replaced or deleted). Returns how many it queued.
     */
    fun queueChanges(ctx: Context): Int {
        var queued = 0
        for (p in all(ctx)) {
            val lib = p.lib ?: continue
            val tree = Uri.parse(p.uri)
            val mf = manifest(ctx, p.uri)
            val sent = readManifest(mf)
            val batch = mutableListOf<Pair<String, Triple<Uri, String, Long>>>() // dir on the PC → file
            fun walk(id: String, rel: String, depth: Int) {
                if (depth > 20) return
                val kids = runCatching { children(ctx, tree, id) }.getOrElse {
                    Log.w(TAG, "can't read ${p.name}/$rel", it)
                    return
                }
                for (d in kids) {
                    if (d.isDir) walk(d.id, joinPath(rel, d.name), depth + 1)
                    else if (sent[d.id] != "${d.size}:${d.modified}") {
                        batch += joinPath(p.dir, rel) to Triple(docUri(tree, d.id), d.name, d.size)
                        sent[d.id] = "${d.size}:${d.modified}"
                    }
                }
            }
            walk(rootId(tree), "", 0)
            batch.groupBy({ it.first }, { it.second }).forEach { (dir, files) -> FileUploads.add(ctx, lib, dir, files, send = false) }
            if (batch.isNotEmpty()) writeManifest(mf, sent)
            queued += batch.size
        }
        return queued
    }
}
