package io.github.rockenrooster.cloudform.ui.backup

import android.app.Activity
import android.app.PendingIntent
import android.content.ContentResolver
import android.net.Uri
import android.util.Log
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext

/** This in groups of at most [files], and of at most [bytes] in all (a bigger one goes alone). In the same order. */
internal fun <T> List<T>.inPortions(files: Int, bytes: Long = Long.MAX_VALUE, size: (T) -> Long = { 0 }): List<List<T>> {
    val out = mutableListOf<MutableList<T>>()
    var held = 0L
    for (t in this) {
        if (out.isEmpty() || out.last().size >= files || held + size(t) > bytes) {
            out += mutableListOf<T>()
            held = 0
        }
        out.last() += t
        held += size(t)
    }
    return out
}

/**
 * Android's own question before photos of other apps are deleted, asked in parts. One question can't hold more
 * than about 5,000: it then never appears, and the app isn't told either. So thousands are asked about 2,000 at
 * a time, one after the other, until somebody says no.
 */
@Stable
internal class AndroidAsk {
    private var parts = emptyList<List<Uri>>()

    /** Which part is being asked about, from 1 (0: none), and of how many. */
    var part by mutableIntStateOf(0)
        private set
    val of: Int get() = parts.size

    fun ask(uris: List<Uri>) {
        parts = uris.inPortions(2_000)
        part = if (parts.isEmpty()) 0 else 1
    }

    internal fun now(): List<Uri> = parts[part - 1]

    /** After an answer: goes on to the next part, or ends. How many were allowed in all, once it's the end. */
    internal fun answered(yes: Boolean): Int? {
        if (yes && part < parts.size) {
            part++
            return null
        }
        val allowed = parts.take(if (yes) part else part - 1).sumOf { it.size }
        part = 0
        return allowed
    }
}

/**
 * [question] is the one to ask (MediaStore's delete or trash request). [onEnd] gets how many files were allowed, from
 * the first, and whether Android refused to ask at all.
 */
@Composable
internal fun rememberAndroidAsk(question: (ContentResolver, List<Uri>) -> PendingIntent, onEnd: (allowed: Int, refused: Boolean) -> Unit): AndroidAsk {
    val resolver = LocalContext.current.contentResolver
    val ask = remember { AndroidAsk() }
    val end by rememberUpdatedState(onEnd)
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.StartIntentSenderForResult()) { r ->
        if (ask.part > 0) ask.answered(r.resultCode == Activity.RESULT_OK)?.let { end(it, false) }
    }
    LaunchedEffect(ask.part) {
        if (ask.part == 0) return@LaunchedEffect
        val sender = runCatching { question(resolver, ask.now()).intentSender }.getOrElse {
            Log.w("AndroidAsk", "couldn't ask", it)
            ask.answered(false)?.let { allowed -> end(allowed, true) }
            return@LaunchedEffect
        }
        launcher.launch(IntentSenderRequest.Builder(sender).build())
    }
    return ask
}
