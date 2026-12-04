package io.github.rockenrooster.cloudform.data

import android.net.Uri

private val PICTURES = Regex("""\.(jpe?g|png|webp|gif|heic|heif|avif|mp4|m4v|mov|3gp|mkv|webm)$""", RegexOption.IGNORE_CASE)
private val VIDEOS = Regex("""\.(mp4|m4v|mov|3gp|mkv|webm)$""", RegexOption.IGNORE_CASE)

/** A photo or video the PC can draw a picture of. */
fun isPicture(name: String) = PICTURES.containsMatchIn(name)
fun isVideo(name: String) = VIDEOS.containsMatchIn(name)

fun joinPath(a: String, b: String) = if (a.isEmpty()) b else "$a/$b"

/**
 * Addresses of files in a library, for what streams them itself: pictures (Coil), videos (the
 * player) and the TV. Everything else about Files goes through the core (`CloudformCore.files`...).
 */
object Cloud {
    private fun enc(s: String) = Uri.encode(s)

    fun thumbUrl(server: String, lib: Long, path: String, v: Long, size: Int = 360) =
        "$server/api/v1/files/thumb?library_id=$lib&path=${enc(path)}&size=$size&v=$v"

    fun fileUrl(server: String, lib: Long, path: String, inline: Boolean = false) =
        "$server/api/v1/files/download?library_id=$lib&path=${enc(path)}" + if (inline) "&inline=1" else ""
}
