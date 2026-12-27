package io.github.rockenrooster.cloudform.data

import android.Manifest
import android.content.ContentResolver
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import android.provider.MediaStore.Files.FileColumns
import android.util.Size
import androidx.core.content.ContextCompat
import coil3.ImageLoader
import coil3.asImage
import coil3.decode.DataSource
import coil3.fetch.FetchResult
import coil3.fetch.Fetcher
import coil3.fetch.ImageFetchResult
import coil3.request.Options
import io.github.rockenrooster.cloudform.core.FileOpener
import io.github.rockenrooster.cloudform.core.LocalMedia
import io.github.rockenrooster.cloudform.core.OpenException
import java.io.FileNotFoundException

/** A phone folder (MediaStore bucket). */
data class Bucket(val id: String, val name: String, val path: String, val count: Int, val cover: Uri?)

/**
 * A photo or video on this phone. `localId` is its content URI, the id the core knows it by.
 * [takenAt] is for showing (date taken, else last changed); [dateTaken] is MediaStore's own.
 */
data class PhoneItem(
    val uri: Uri,
    val isVideo: Boolean,
    val takenAt: Long,
    val size: Long,
    val name: String,
    val mime: String? = null,
    val modifiedAt: Long = 0,
    val dateTaken: Long? = null,
    val sourceDir: String? = null,
    val durationMs: Long? = null,
) {
    val localId: String get() = uri.toString()

    /** For the backup queue, the same as a scan would queue it (its folder picks its place on the PC). */
    fun toLocal() = LocalMedia(
        localId = localId, name = name.ifEmpty { "unnamed" }, size = size.toULong(), modifiedAt = modifiedAt,
        takenAt = dateTaken, mime = mime, sourceDir = sourceDir,
    )
}

enum class MediaAccess { Full, Partial, None }

/** The phone's folders after a look at them: [known] from now on, [open] to be asked about, [found] just now. */
internal data class FolderLook(val known: Set<String>, val open: Set<String>, val found: List<Bucket>)

/**
 * Another camera app or WhatsApp, set up later, makes a folder that would have been ticked at the
 * start. It doesn't back up by itself, so someone is asked about it, until they decide. The [first]
 * look asks about what's there as well, but calls none of it found: that may have been left out on
 * purpose. While nothing is [chosen] to back up, nobody is asked.
 */
internal fun folderLook(all: List<Bucket>, chosen: Set<String>, known: Set<String>, open: Set<String>, first: Boolean): FolderLook {
    val missing = if (chosen.isEmpty()) emptySet() else PhoneMedia.defaultBuckets(all) - chosen
    val new = missing - known
    return FolderLook(
        known = known + all.map { it.id },
        open = (open intersect missing) + new,
        found = if (first) emptyList() else all.filter { it.id in new },
    )
}

object PhoneMedia {
    private val COLLECTION_TYPES = "${FileColumns.MEDIA_TYPE} IN (${FileColumns.MEDIA_TYPE_IMAGE}, ${FileColumns.MEDIA_TYPE_VIDEO})"

    fun access(ctx: Context): MediaAccess {
        fun granted(p: String) = ContextCompat.checkSelfPermission(ctx, p) == PackageManager.PERMISSION_GRANTED
        return when {
            Build.VERSION.SDK_INT >= 33 && granted(Manifest.permission.READ_MEDIA_IMAGES) && granted(Manifest.permission.READ_MEDIA_VIDEO) -> MediaAccess.Full
            Build.VERSION.SDK_INT < 33 && granted(Manifest.permission.READ_EXTERNAL_STORAGE) -> MediaAccess.Full
            Build.VERSION.SDK_INT >= 34 && granted(Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED) -> MediaAccess.Partial
            Build.VERSION.SDK_INT >= 33 && (granted(Manifest.permission.READ_MEDIA_IMAGES) || granted(Manifest.permission.READ_MEDIA_VIDEO)) -> MediaAccess.Partial
            else -> MediaAccess.None
        }
    }

    fun mediaPermissions(): Array<String> = when {
        Build.VERSION.SDK_INT >= 34 -> arrayOf(
            Manifest.permission.READ_MEDIA_IMAGES, Manifest.permission.READ_MEDIA_VIDEO,
            Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED, Manifest.permission.ACCESS_MEDIA_LOCATION,
        )
        Build.VERSION.SDK_INT >= 33 -> arrayOf(
            Manifest.permission.READ_MEDIA_IMAGES, Manifest.permission.READ_MEDIA_VIDEO, Manifest.permission.ACCESS_MEDIA_LOCATION,
        )
        else -> arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE, Manifest.permission.ACCESS_MEDIA_LOCATION)
    }

    fun hasLocationAccess(ctx: Context) =
        ContextCompat.checkSelfPermission(ctx, Manifest.permission.ACCESS_MEDIA_LOCATION) == PackageManager.PERMISSION_GRANTED

    private fun itemUri(volume: String, id: Long, mediaType: Int): Uri =
        if (mediaType == FileColumns.MEDIA_TYPE_VIDEO) MediaStore.Video.Media.getContentUri(volume, id)
        else MediaStore.Images.Media.getContentUri(volume, id)

    /** Phone folders that hold photos or videos, biggest first. */
    fun buckets(ctx: Context): List<Bucket> {
        data class Acc(val name: String, val path: String, var count: Int, val cover: Uri)
        val map = LinkedHashMap<String, Acc>()
        for (volume in MediaStore.getExternalVolumeNames(ctx)) {
            ctx.contentResolver.query(
                MediaStore.Files.getContentUri(volume),
                arrayOf(FileColumns._ID, FileColumns.MEDIA_TYPE, FileColumns.BUCKET_ID, FileColumns.BUCKET_DISPLAY_NAME, FileColumns.RELATIVE_PATH),
                COLLECTION_TYPES, null, "${FileColumns.DATE_MODIFIED} DESC",
            )?.use { c ->
                while (c.moveToNext()) {
                    val bucket = c.getString(2) ?: continue
                    val acc = map.getOrPut(bucket) {
                        val path = (c.getString(4) ?: "").trimEnd('/')
                        Acc(c.getString(3) ?: path.substringAfterLast('/').ifEmpty { "Phone storage" }, path, 0, itemUri(volume, c.getLong(0), c.getInt(1)))
                    }
                    acc.count++
                }
            }
        }
        return map.map { (id, a) -> Bucket(id, a.name, a.path, a.count, a.cover) }.sortedByDescending { it.count }
    }

    /** Folders backed up by default: camera, screenshots and WhatsApp media. */
    fun defaultBuckets(all: List<Bucket>): Set<String> = all.filter { b ->
        val p = b.path.lowercase()
        p.startsWith("dcim/") || p.endsWith("/screenshots") || p.endsWith("whatsapp images") || p.endsWith("whatsapp video")
    }.map { it.id }.toSet()

    /**
     * Looks for folders that came later and don't back up ([folderLook]); what it finds stays in
     * [Settings.openFolders]. All folders there are, and those found just now (none while Android shows
     * only some photos).
     */
    fun lookAtFolders(ctx: Context, s: Settings): Pair<List<Bucket>, List<Bucket>> {
        val at = generations(ctx)
        val all = buckets(ctx)
        if (access(ctx) != MediaAccess.Full) return all to emptyList()
        val look = folderLook(all, s.buckets, s.knownFolders, s.openFolders, first = s.foldersLookedAt.isEmpty())
        s.knownFolders = look.known
        s.openFolders = look.open
        s.foldersLookedAt = at
        return all to look.found
    }

    /** What changes whenever the phone's photos and videos do: "volume|version|generation". */
    fun generations(ctx: Context): Set<String> =
        MediaStore.getExternalVolumeNames(ctx).map { v -> "$v|${MediaStore.getVersion(ctx, v)}|${MediaStore.getGeneration(ctx, v)}" }.toSet()

    /**
     * New or edited media in the chosen folders since the last run (MediaStore generations).
     * Returns the items and the generation marks to store once they are safely queued.
     */
    fun delta(ctx: Context, settings: Settings): Pair<List<LocalMedia>, Set<String>> {
        if (settings.autoFolders) {
            defaultBuckets(buckets(ctx)).takeIf { it.isNotEmpty() }?.let {
                settings.buckets = it
                settings.autoFolders = false
            }
        }
        val buckets = settings.buckets
        if (buckets.isEmpty()) return emptyList<LocalMedia>() to settings.mediaGenerations
        val stored = settings.mediaGenerations.associate { s ->
            val (vol, ver, gen) = s.split('|')
            vol to (ver to gen.toLong())
        }
        val items = mutableListOf<LocalMedia>()
        val marks = mutableSetOf<String>()
        for (volume in MediaStore.getExternalVolumeNames(ctx)) {
            val version = MediaStore.getVersion(ctx, volume)
            val generation = MediaStore.getGeneration(ctx, volume) // read before querying: nothing slips between
            val since = stored[volume]?.takeIf { it.first == version }?.second ?: 0L
            if (since == generation) { // nothing on this volume changed (asked every few seconds while the app is open)
                marks += "$volume|$version|$generation"
                continue
            }
            // A file still being written shows up with size 0; never move the mark past it, or it
            // would be skipped for good once it's complete.
            var mark = generation
            val placeholders = buckets.joinToString(",") { "?" }
            ctx.contentResolver.query(
                MediaStore.Files.getContentUri(volume),
                arrayOf(
                    FileColumns._ID, FileColumns.MEDIA_TYPE, FileColumns.DISPLAY_NAME, FileColumns.SIZE,
                    FileColumns.DATE_MODIFIED, FileColumns.DATE_TAKEN, FileColumns.MIME_TYPE, FileColumns.RELATIVE_PATH,
                    FileColumns.GENERATION_MODIFIED,
                ),
                "$COLLECTION_TYPES AND ${FileColumns.BUCKET_ID} IN ($placeholders) AND ${FileColumns.GENERATION_MODIFIED} > ?",
                (buckets.toList() + since.toString()).toTypedArray(),
                null,
            )?.use { c ->
                while (c.moveToNext()) {
                    val size = c.getLong(3)
                    if (size <= 0) {
                        mark = minOf(mark, c.getLong(8) - 1)
                        continue
                    }
                    items += LocalMedia(
                        localId = itemUri(volume, c.getLong(0), c.getInt(1)).toString(),
                        name = c.getString(2) ?: "unnamed",
                        size = size.toULong(),
                        modifiedAt = c.getLong(4) * 1000,
                        takenAt = c.getLong(5).takeIf { it > 0 },
                        mime = c.getString(6),
                        sourceDir = c.getString(7)?.trimEnd('/'),
                    )
                }
            }
            marks += "$volume|$version|$mark"
        }
        return items to marks
    }

    /** Media in the chosen folders, newest first, for the "On this phone" grid. */
    fun phoneItems(ctx: Context, buckets: Set<String>): List<PhoneItem> {
        if (buckets.isEmpty()) return emptyList()
        val out = mutableListOf<PhoneItem>()
        for (volume in MediaStore.getExternalVolumeNames(ctx)) {
            ctx.contentResolver.query(
                MediaStore.Files.getContentUri(volume),
                arrayOf(
                    FileColumns._ID, FileColumns.MEDIA_TYPE, FileColumns.DATE_TAKEN, FileColumns.DATE_MODIFIED, FileColumns.SIZE,
                    FileColumns.DISPLAY_NAME, FileColumns.MIME_TYPE, FileColumns.RELATIVE_PATH, FileColumns.DURATION,
                ),
                "$COLLECTION_TYPES AND ${FileColumns.BUCKET_ID} IN (${buckets.joinToString(",") { "?" }})",
                buckets.toTypedArray(), null,
            )?.use { c ->
                while (c.moveToNext()) {
                    val type = c.getInt(1)
                    val taken = c.getLong(2).takeIf { it > 0 }
                    out += PhoneItem(
                        uri = itemUri(volume, c.getLong(0), type),
                        isVideo = type == FileColumns.MEDIA_TYPE_VIDEO,
                        takenAt = taken ?: (c.getLong(3) * 1000),
                        size = c.getLong(4),
                        name = c.getString(5) ?: "",
                        mime = c.getString(6),
                        modifiedAt = c.getLong(3) * 1000,
                        dateTaken = taken,
                        sourceDir = c.getString(7)?.trimEnd('/'),
                        durationMs = if (c.isNull(8)) null else c.getLong(8).takeIf { it > 0 },
                    )
                }
            }
        }
        return out.sortedByDescending { it.takenAt }
    }
}

/**
 * Opens phone files for the Rust core: MediaStore with `setRequireOriginal` (keeps GPS), detached fd.
 * Refuses rather than uploading a copy with the location stripped.
 */
class MediaOpener(private val resolver: ContentResolver, private val hasLocation: Boolean) : FileOpener {
    override fun openFd(localId: String): Int {
        if (!hasLocation) throw OpenException.Failed("Allow \"Media location\" for CloudForm so photo locations are kept, then retry.")
        val uri = Uri.parse(localId)
        return try {
            val pfd = resolver.openFileDescriptor(MediaStore.setRequireOriginal(uri), "r") ?: throw OpenException.Gone()
            pfd.detachFd()
        } catch (e: FileNotFoundException) {
            throw OpenException.Gone()
        } catch (e: IllegalArgumentException) {
            throw OpenException.Gone()
        } catch (e: SecurityException) {
            throw OpenException.Failed("CloudForm isn't allowed to read this file. Check the Photos and videos permission.")
        } catch (e: UnsupportedOperationException) {
            throw OpenException.Failed("Allow \"Media location\" for CloudForm so photo locations are kept, then retry.")
        }
    }
}

/** Coil model for a phone item's thumbnail, served by MediaStore's own thumbnail cache. */
data class LocalThumb(val uri: Uri, val px: Int)

class LocalThumbFetcher(private val resolver: ContentResolver, private val data: LocalThumb) : Fetcher {
    override suspend fun fetch(): FetchResult {
        val bmp = resolver.loadThumbnail(data.uri, Size(data.px, data.px), null)
        return ImageFetchResult(image = bmp.asImage(), isSampled = true, dataSource = DataSource.DISK)
    }

    class Factory(private val ctx: Context) : Fetcher.Factory<LocalThumb> {
        override fun create(data: LocalThumb, options: Options, imageLoader: ImageLoader): Fetcher =
            LocalThumbFetcher(ctx.contentResolver, data)
    }

    object Keyer : coil3.key.Keyer<LocalThumb> {
        override fun key(data: LocalThumb, options: Options) = "local:${data.uri}:${data.px}"
    }
}
