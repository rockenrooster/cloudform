package io.github.rockenrooster.cloudform.data

import android.net.Uri
import io.github.rockenrooster.cloudform.Graph
import io.github.rockenrooster.cloudform.text.Words
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException

/** One thing in a folder on the PC: a subfolder, or a file (with its gallery id when it's a photo the gallery knows). */
data class CloudEntry(
    val name: String,
    val isDir: Boolean,
    val size: Long,
    val modifiedAt: Long,
    val uid: String?,
    val thumbV: Long?,
    /** A folder: how many things are directly in it (newer PCs say; up to 10,000). */
    val items: Int? = null,
)

data class CloudListing(val libraryId: Long, val path: String, val writable: Boolean, val entries: List<CloudEntry>)

/** A refusal from the server, in its own words. */
class CloudException(message: String, val status: Int) : IOException(message)

private val PICTURES = Regex("""\.(jpe?g|png|webp|gif|heic|heif|avif|mp4|m4v|mov|3gp|mkv|webm)$""", RegexOption.IGNORE_CASE)
private val VIDEOS = Regex("""\.(mp4|m4v|mov|3gp|mkv|webm)$""", RegexOption.IGNORE_CASE)

/** A photo or video the PC can draw a picture of. */
fun isPicture(name: String) = PICTURES.containsMatchIn(name)
fun isVideo(name: String) = VIDEOS.containsMatchIn(name)

fun joinPath(a: String, b: String) = if (a.isEmpty()) b else "$a/$b"

/**
 * Files on the PC (`/api/v1/files...`), with this phone's token: list, open, upload, rename, move,
 * delete (to the Trash; only what this account added) and links.
 */
object Cloud {
    private val JSON = "application/json".toMediaType()

    private fun base(g: Graph) = g.session.serverUrl ?: throw CloudException("This phone isn't paired yet.", 0)

    private fun enc(s: String) = Uri.encode(s)

    fun thumbUrl(server: String, lib: Long, path: String, v: Long, size: Int = 360) =
        "$server/api/v1/files/thumb?library_id=$lib&path=${enc(path)}&size=$size&v=$v"

    fun fileUrl(server: String, lib: Long, path: String, inline: Boolean = false) =
        "$server/api/v1/files/download?library_id=$lib&path=${enc(path)}" + if (inline) "&inline=1" else ""

    private fun call(g: Graph, method: String, path: String, body: RequestBody? = null): String {
        val req = Request.Builder().url(base(g) + path).method(method, body).build()
        g.http.newCall(req).execute().use { r ->
            val text = r.body?.string().orEmpty()
            if (!r.isSuccessful) throw refusal(r.code, text)
            return text
        }
    }

    /** The server's own words for a refusal; a signed-out phone is told so plainly. */
    private fun refusal(code: Int, body: String): CloudException {
        if (code == 401) return CloudException("This phone isn't signed in any more. Pair it again.", code)
        val msg = runCatching { JSONObject(body).optString("message") }.getOrNull()?.takeIf { it.isNotBlank() }
        return CloudException(msg ?: "${Words.current.pcStart} said no ($code).", code)
    }

    private fun post(g: Graph, path: String, json: JSONObject) = call(g, "POST", path, json.toString().toRequestBody(JSON))

    /** A key the TV reads media with while this phone casts (the PC's cast.rs): the key, and when it ends. */
    fun castKey(g: Graph): Pair<String, Long> = JSONObject(post(g, "/api/v1/cast", JSONObject())).let { it.getString("key") to it.getLong("expires_at") }

    /** Stopped casting: the keys stop working now. */
    fun endCast(g: Graph) {
        call(g, "DELETE", "/api/v1/cast")
    }

    suspend fun list(g: Graph, lib: Long, path: String): CloudListing = withContext(Dispatchers.IO) {
        val o = JSONObject(call(g, "GET", "/api/v1/files?library_id=$lib&path=${enc(path)}"))
        val a = o.getJSONArray("entries")
        CloudListing(
            o.getLong("library_id"), o.optString("path"), o.optBoolean("writable"),
            (0 until a.length()).map { i ->
                val e = a.getJSONObject(i)
                CloudEntry(
                    e.getString("name"), e.getBoolean("is_dir"), e.optLong("size"), e.optLong("modified_at"),
                    e.optString("uid").takeIf { e.has("uid") && !e.isNull("uid") && it.isNotEmpty() },
                    if (e.has("thumb_v") && !e.isNull("thumb_v")) e.getLong("thumb_v") else null,
                    if (e.has("items") && !e.isNull("items")) e.getInt("items") else null,
                )
            },
        )
    }

    suspend fun mkdir(g: Graph, lib: Long, path: String, name: String) = withContext(Dispatchers.IO) {
        post(g, "/api/v1/files/mkdir", JSONObject().put("library_id", lib).put("path", path).put("name", name))
        Unit
    }

    suspend fun rename(g: Graph, lib: Long, path: String, newName: String) = withContext(Dispatchers.IO) {
        post(g, "/api/v1/files/rename", JSONObject().put("library_id", lib).put("path", path).put("new_name", newName))
        Unit
    }

    suspend fun move(g: Graph, lib: Long, paths: List<String>, dest: String) = withContext(Dispatchers.IO) {
        post(g, "/api/v1/files/move", JSONObject().put("library_id", lib).put("paths", JSONArray(paths)).put("dest", dest))
        Unit
    }

    /** Which of [paths] this phone may not delete (on a phone: only what this account added). */
    suspend fun refused(g: Graph, lib: Long, paths: List<String>): List<String> = withContext(Dispatchers.IO) {
        val o = JSONObject(post(g, "/api/v1/files/delete", JSONObject().put("library_id", lib).put("paths", JSONArray(paths)).put("dry_run", true)))
        val a = o.getJSONArray("refused")
        (0 until a.length()).map { a.getString(it) }
    }

    /** Moves them to the Trash on the PC; returns the Trash entries (restoring them is the undo). */
    suspend fun delete(g: Graph, lib: Long, paths: List<String>): List<Long> = withContext(Dispatchers.IO) {
        val o = JSONObject(post(g, "/api/v1/files/delete", JSONObject().put("library_id", lib).put("paths", JSONArray(paths))))
        val a = o.getJSONArray("trash_ids")
        (0 until a.length()).map { a.getLong(it) }
    }

    suspend fun restore(g: Graph, trashId: Long) = withContext(Dispatchers.IO) {
        call(g, "POST", "/api/v1/trash/$trashId/restore", ByteArray(0).toRequestBody(JSON))
        Unit
    }

    /** A share link for a file or folder; returns its URL. */
    suspend fun link(g: Graph, lib: Long, path: String, isDir: Boolean): String = withContext(Dispatchers.IO) {
        val target = if (isDir) JSONObject().put("type", "folder").put("library_id", lib).put("dir", path)
        else JSONObject().put("type", "file").put("library_id", lib).put("path", path)
        JSONObject(post(g, "/api/v1/shares", JSONObject().put("target", target))).getString("url")
    }

    /** An upload link into [dir]; returns its URL. */
    suspend fun requestFiles(
        g: Graph, lib: Long, dir: String, title: String, note: String, expiresAt: Long?, maxBytes: Long?, perPerson: Boolean, password: String,
    ): String = withContext(Dispatchers.IO) {
        val body = JSONObject()
            .put("target", JSONObject().put("type", "drop").put("library_id", lib).put("dir", dir))
            .put("title", title).put("allow_download", false).put("per_person", perPerson)
        if (note.isNotBlank()) body.put("note", note.trim())
        if (expiresAt != null) body.put("expires_at", expiresAt)
        if (maxBytes != null) body.put("max_bytes", maxBytes)
        if (password.isNotEmpty()) body.put("password", password)
        JSONObject(post(g, "/api/v1/shares", body)).getString("url")
    }

    /** Downloads a file to [dest] (replaced only once it's complete). */
    suspend fun download(g: Graph, lib: Long, path: String, dest: File, onProgress: (Long, Long) -> Unit = { _, _ -> }) = withContext(Dispatchers.IO) {
        val req = Request.Builder().url(fileUrl(base(g), lib, path)).build()
        g.http.newCall(req).execute().use { r ->
            if (!r.isSuccessful) {
                val msg = runCatching { JSONObject(r.body?.string().orEmpty()).optString("message") }.getOrNull()?.takeIf { it.isNotBlank() }
                throw CloudException(msg ?: "Couldn't download it (${r.code}).", r.code)
            }
            val body = r.body ?: throw CloudException("${Words.current.pcStart} sent nothing.", r.code)
            val total = body.contentLength()
            dest.parentFile?.mkdirs()
            val part = File(dest.path + ".part")
            body.byteStream().use { input ->
                part.outputStream().use { out ->
                    val buf = ByteArray(256 * 1024)
                    var done = 0L
                    while (true) {
                        val n = input.read(buf)
                        if (n < 0) break
                        out.write(buf, 0, n)
                        done += n
                        onProgress(done, total)
                    }
                }
            }
            if (!part.renameTo(dest)) {
                part.copyTo(dest, overwrite = true)
                part.delete()
            }
        }
    }

    /** Starts an upload of [size] bytes named [name] into [dir]; returns its id and where to go on from. */
    fun uploadStart(g: Graph, lib: Long, dir: String, name: String, size: Long): Pair<String, Long> {
        val o = JSONObject(post(g, "/api/v1/files/uploads", JSONObject().put("library_id", lib).put("dir", dir).put("name", name).put("size", size)))
        return o.getString("upload_id") to o.getLong("offset")
    }

    /** Sends one chunk; returns the server's new offset. A 409 carries the offset it really has. */
    fun uploadChunk(g: Graph, id: String, offset: Long, bytes: ByteArray, len: Int): Long {
        val req = Request.Builder().url(base(g) + "/api/v1/files/uploads/$id?offset=$offset")
            .put(bytes.toRequestBody("application/octet-stream".toMediaType(), 0, len)).build()
        g.http.newCall(req).execute().use { r ->
            val text = r.body?.string().orEmpty()
            if (r.code == 409) {
                val at = runCatching { JSONObject(text).getJSONObject("detail").getLong("offset") }.getOrNull()
                if (at != null) return at
            }
            if (!r.isSuccessful) {
                val msg = runCatching { JSONObject(text).optString("message") }.getOrNull()?.takeIf { it.isNotBlank() }
                throw CloudException(msg ?: "${Words.current.pcStart} said no (${r.code}).", r.code)
            }
            return JSONObject(text).getLong("offset")
        }
    }

    /** Finishes an upload; returns where it landed (a clash gets a new name). */
    fun uploadCommit(g: Graph, id: String): String =
        JSONObject(call(g, "POST", "/api/v1/files/uploads/$id/commit", ByteArray(0).toRequestBody(JSON))).getString("path")
}
