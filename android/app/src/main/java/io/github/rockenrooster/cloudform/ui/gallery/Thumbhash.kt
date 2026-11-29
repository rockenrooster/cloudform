package io.github.rockenrooster.cloudform.ui.gallery

import android.graphics.Bitmap
import android.util.LruCache
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import io.github.rockenrooster.cloudform.core.MediaItem
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Kotlin port of the thumbhash decoder (github.com/evanw/thumbhash, MIT).
 * Pure Kotlin so it runs in unit tests; Android wrapping is in [Placeholders].
 */
object ThumbHash {
    class Image(val width: Int, val height: Int, val argb: IntArray)

    private fun u(hash: ByteArray, i: Int) = hash[i].toInt() and 0xFF

    fun aspectRatio(hash: ByteArray): Float {
        val header = u(hash, 3)
        val hasAlpha = (u(hash, 2) and 0x80) != 0
        val isLandscape = (u(hash, 4) and 0x80) != 0
        val lx = if (isLandscape) (if (hasAlpha) 5 else 7) else header and 7
        val ly = if (isLandscape) header and 7 else (if (hasAlpha) 5 else 7)
        return lx.toFloat() / ly
    }

    /** Average colour as ARGB, from the DC terms only (no decode). */
    fun averageArgb(hash: ByteArray): Int {
        val header = u(hash, 0) or (u(hash, 1) shl 8) or (u(hash, 2) shl 16)
        val l = (header and 63) / 63.0
        val p = ((header shr 6) and 63) / 31.5 - 1
        val q = ((header shr 12) and 63) / 31.5 - 1
        val hasAlpha = (header shr 23) != 0
        val a = if (hasAlpha) (u(hash, 5) and 15) / 15.0 else 1.0
        return argb(l, p, q, a)
    }

    private fun argb(l: Double, p: Double, q: Double, a: Double): Int {
        val b = l - 2.0 / 3.0 * p
        val r = (3 * l - b + q) / 2
        val g = r - q
        fun c(v: Double) = (255 * min(1.0, max(0.0, v))).roundToInt()
        return (c(a) shl 24) or (c(r) shl 16) or (c(g) shl 8) or c(b)
    }

    fun decode(hash: ByteArray): Image {
        val header24 = u(hash, 0) or (u(hash, 1) shl 8) or (u(hash, 2) shl 16)
        val header16 = u(hash, 3) or (u(hash, 4) shl 8)
        val lDc = (header24 and 63) / 63.0
        val pDc = ((header24 shr 6) and 63) / 31.5 - 1
        val qDc = ((header24 shr 12) and 63) / 31.5 - 1
        val lScale = ((header24 shr 18) and 31) / 31.0
        val hasAlpha = (header24 shr 23) != 0
        val pScale = ((header16 shr 3) and 63) / 63.0
        val qScale = ((header16 shr 9) and 63) / 63.0
        val isLandscape = (header16 shr 15) != 0
        val lx = max(3, if (isLandscape) (if (hasAlpha) 5 else 7) else header16 and 7)
        val ly = max(3, if (isLandscape) header16 and 7 else (if (hasAlpha) 5 else 7))
        val aDc = if (hasAlpha) (u(hash, 5) and 15) / 15.0 else 1.0
        val aScale = (u(hash, 5) shr 4) / 15.0

        val acStart = if (hasAlpha) 6 else 5
        var acIndex = 0
        fun channel(nx: Int, ny: Int, scale: Double): DoubleArray {
            val ac = ArrayList<Double>()
            for (cy in 0 until ny) {
                var cx = if (cy > 0) 0 else 1
                while (cx * ny < nx * (ny - cy)) {
                    val v = (u(hash, acStart + (acIndex shr 1)) shr ((acIndex and 1) shl 2)) and 15
                    ac += (v / 7.5 - 1) * scale
                    acIndex++
                    cx++
                }
            }
            return ac.toDoubleArray()
        }
        val lAc = channel(lx, ly, lScale)
        val pAc = channel(3, 3, pScale * 1.25)
        val qAc = channel(3, 3, qScale * 1.25)
        val aAc = if (hasAlpha) channel(5, 5, aScale) else DoubleArray(0)

        val ratio = aspectRatio(hash)
        val w = (if (ratio > 1) 32f else 32f * ratio).roundToInt().coerceAtLeast(1)
        val h = (if (ratio > 1) 32f / ratio else 32f).roundToInt().coerceAtLeast(1)
        val nx = max(lx, if (hasAlpha) 5 else 3)
        val ny = max(ly, if (hasAlpha) 5 else 3)
        // Cosine tables: fx depends only on x, fy only on y.
        val fxs = Array(w) { x -> DoubleArray(nx) { cx -> cos(PI / w * (x + 0.5) * cx) } }
        val fys = Array(h) { y -> DoubleArray(ny) { cy -> cos(PI / h * (y + 0.5) * cy) } }
        val out = IntArray(w * h)
        var i = 0
        for (y in 0 until h) {
            val fy = fys[y]
            for (x in 0 until w) {
                val fx = fxs[x]
                var l = lDc
                var p = pDc
                var q = qDc
                var a = aDc
                var j = 0
                for (cy in 0 until ly) {
                    var cx = if (cy > 0) 0 else 1
                    val fy2 = fy[cy] * 2
                    while (cx * ly < lx * (ly - cy)) {
                        l += lAc[j++] * fx[cx] * fy2
                        cx++
                    }
                }
                j = 0
                for (cy in 0 until 3) {
                    var cx = if (cy > 0) 0 else 1
                    val fy2 = fy[cy] * 2
                    while (cx < 3 - cy) {
                        val f = fx[cx] * fy2
                        p += pAc[j] * f
                        q += qAc[j] * f
                        j++
                        cx++
                    }
                }
                if (hasAlpha) {
                    j = 0
                    for (cy in 0 until 5) {
                        var cx = if (cy > 0) 0 else 1
                        val fy2 = fy[cy] * 2
                        while (cx < 5 - cy) {
                            a += aAc[j++] * fx[cx] * fy2
                            cx++
                        }
                    }
                }
                out[i++] = argb(l, p, q, a)
            }
        }
        return Image(w, h, out)
    }
}

/**
 * Decoded placeholders, keyed by uid. Filled off the main thread when a page of the listing loads,
 * so the grid only ever does a memory lookup while scrolling.
 */
object Placeholders {
    private val bitmaps = LruCache<String, ImageBitmap>(1500) // ~32×32 px each: a few MB

    fun get(uid: String): ImageBitmap? = bitmaps.get(uid)

    /** Call on a background thread. */
    fun warm(items: List<MediaItem>) {
        for (it in items) {
            val hash = it.thumbhash ?: continue
            if (bitmaps.get(it.uid) != null) continue
            val bytes = runCatching { java.util.Base64.getDecoder().decode(hash) }.getOrNull() ?: continue
            if (bytes.size < 5) continue
            val img = runCatching { ThumbHash.decode(bytes) }.getOrNull() ?: continue
            bitmaps.put(it.uid, Bitmap.createBitmap(img.argb, img.width, img.height, Bitmap.Config.ARGB_8888).asImageBitmap())
        }
    }

    /** Flat average colour (no decode) for cells whose placeholder was evicted. */
    fun average(item: MediaItem): Int {
        val hash = item.thumbhash ?: return 0xFF1B1F27.toInt()
        val bytes = runCatching { java.util.Base64.getDecoder().decode(hash) }.getOrNull() ?: return 0xFF1B1F27.toInt()
        return if (bytes.size >= 6) ThumbHash.averageArgb(bytes) else 0xFF1B1F27.toInt()
    }
}
