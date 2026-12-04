package io.github.rockenrooster.cloudform.ui.gallery

import android.app.Activity
import android.content.Context
import android.net.Uri
import android.provider.MediaStore
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.MediaItem
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.DangerConfirm
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.LocalSnack
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import io.github.rockenrooster.cloudform.ui.Routes

/**
 * Deleting mistaken pictures from this phone, for the viewer and the selection bar. Only photos this
 * phone backed up in the last 30 days qualify (the PC checks); their PC copies go to the Trash there
 * (Account → Trash puts them back), then Android asks before this phone's own copies go to its trash.
 * Returns the function to call with the uids picked; [onDone] runs once something was deleted.
 */
@Composable
fun rememberPhoneDelete(onDone: () -> Unit): (List<String>) -> Unit {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val snack = LocalSnack.current
    val scope = rememberCoroutineScope()
    val done by rememberUpdatedState(onDone)
    var asking by remember { mutableStateOf<DeleteAsk?>(null) }
    var count by remember { mutableIntStateOf(1) } // how many the last delete took, for its message

    fun say(text: String) = snack.show(text)

    /** Deleted: where to put it back is one tap away. */
    fun saidDeleted(text: String) = snack.show(text, "Trash") { nav.navigate(Routes.TRASH) }

    val phoneTrash = rememberLauncherForActivityResult(ActivityResultContracts.StartIntentSenderForResult()) { r ->
        saidDeleted(
            if (r.resultCode == Activity.RESULT_OK) deleted(count)
            else if (count == 1) "In Cloud's Trash. The phone's copy stays."
            else "In Cloud's Trash. The phone's copies stay.",
        )
        done()
    }

    asking?.let { a ->
        DangerConfirm(
            title = a.title(),
            text = a.text(),
            confirm = "Delete",
            onConfirm = {
                asking = null
                scope.launch {
                    try {
                        val trashed = g.core.trashItems(a.items.map { it.uid })
                        if (trashed.isEmpty()) {
                            say("Nothing was deleted.")
                            return@launch
                        }
                        count = trashed.size
                        g.listingChanged.value++
                        val local = withContext(Dispatchers.IO) {
                            trashed.mapNotNull { t -> t.localId?.let(Uri::parse) }.filter { stillOnPhone(ctx, it) }
                        }
                        if (local.isNotEmpty()) {
                            val request = MediaStore.createTrashRequest(ctx.contentResolver, local, true)
                            phoneTrash.launch(IntentSenderRequest.Builder(request.intentSender).build())
                        } else {
                            saidDeleted(deleted(count))
                            done()
                        }
                    } catch (e: FfiException) {
                        g.session.check(e)
                        say(e.plain())
                    }
                }
            },
            onDismiss = { asking = null },
        )
    }

    return remember {
        { uids: List<String> ->
            scope.launch {
                val me = g.settings.deviceId
                val items = withContext(Dispatchers.IO) { uids.mapNotNull { runCatching { g.core.item(it) }.getOrNull() } }
                val mine = items.filter { it.originDevice == me }
                val allowed = if (mine.isEmpty()) {
                    emptySet()
                } else {
                    try {
                        g.core.trashCheck(mine.map { it.uid }).allowed.map { it.uid }.toSet()
                    } catch (e: FfiException) {
                        g.session.check(e)
                        say(e.plain())
                        return@launch
                    }
                }
                val chosen = items.filter { it.uid in allowed }
                if (chosen.isEmpty()) {
                    say("This phone can delete only photos it backed up in the last 30 days.")
                } else {
                    asking = DeleteAsk(chosen, uids.size - chosen.size)
                }
            }
        }
    }
}

private fun deleted(n: Int) =
    if (n == 1) "Deleted. You can put it back from the Trash." else "Deleted $n. You can put them back from the Trash."

private class DeleteAsk(val items: List<MediaItem>, val others: Int) {
    fun title(): String {
        val videos = items.count { it.isVideo }
        val photos = items.size - videos
        if (items.size == 1) return if (videos == 1) "Delete this video?" else "Delete this photo?"
        val noun = when {
            videos == 0 -> "photos"
            photos == 0 -> "videos"
            else -> "photos and videos"
        }
        return "Delete ${items.size} $noun?"
    }

    fun text(): String {
        val one = items.size == 1
        val main = if (one) {
            "It moves to Cloud's Trash, where you can put it back (Account → Trash). " +
                "If it's still on this phone, Android asks about this phone's copy next."
        } else {
            "They move to Cloud's Trash, where you can put them back (Account → Trash). " +
                "Android then asks about this phone's copies."
        }
        val rest = when (others) {
            0 -> ""
            1 -> " 1 other you picked stays: this phone can delete only what it backed up in the last 30 days."
            else -> " $others others you picked stay: this phone can delete only what it backed up in the last 30 days."
        }
        return main + rest
    }
}

internal fun stillOnPhone(ctx: Context, uri: Uri): Boolean = runCatching {
    ctx.contentResolver.query(uri, arrayOf(MediaStore.MediaColumns._ID), null, null, null)?.use { it.moveToFirst() } == true
}.getOrDefault(false)
