package io.github.rockenrooster.cloudform.ui.share

import android.content.ClipData
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.os.Environment
import android.provider.MediaStore
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Download
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.automirrored.outlined.Send
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.toClipEntry
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.core.content.FileProvider
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.MediaItem
import io.github.rockenrooster.cloudform.core.ShareLink
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.ui.ChoiceChip
import io.github.rockenrooster.cloudform.ui.LocalSnack
import io.github.rockenrooster.cloudform.ui.originalUrl
import io.github.rockenrooster.cloudform.ui.plural
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.Request
import java.io.File
import java.io.IOException
import io.github.rockenrooster.cloudform.ui.IconLabel

private val EXPIRY = listOf("No expiry" to null, "1 day" to 1L, "1 week" to 7L, "30 days" to 30L)

/**
 * One tap makes a link; expiry and password are one more tap away (Options). For a single item, "Send to
 * other apps" shares the full-quality original instead.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ShareSheet(uids: List<String>, albumId: String?, single: MediaItem?, onDismiss: () -> Unit) {
    val ctx = LocalContext.current
    val g = ctx.graph
    // One item picked in a grid: look it up (local listing) to name it and offer the original.
    val one = single ?: remember(uids, albumId) {
        if (albumId == null && uids.size == 1) runCatching { g.core.item(uids[0]) }.getOrNull() else null
    }
    val scope = rememberCoroutineScope()
    val clipboard = LocalClipboard.current
    var options by remember { mutableStateOf(false) }
    var expiryDays by remember { mutableStateOf<Long?>(null) }
    var password by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var link by remember { mutableStateOf<ShareLink?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var copied by remember { mutableStateOf(false) }
    val snack = LocalSnack.current

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(Modifier.fillMaxWidth().padding(horizontal = Tokens.Space.lg).padding(bottom = Tokens.Space.xl), verticalArrangement = Arrangement.spacedBy(Tokens.Space.md)) {
            val what = when {
                albumId != null -> "this album"
                uids.size == 1 -> if (one?.isVideo == true) "this video" else "this photo"
                else -> plural(uids.size, "item")
            }
            Text("Share $what", style = MaterialTheme.typography.titleLarge)
            val made = link
            if (made == null) {
                Text(
                    "Anyone with the link can view and download in a browser, no account needed. " +
                        (expiryDays?.let { "Expires in ${EXPIRY.first { e -> e.second == it }.first.lowercase()}" } ?: "No expiry") +
                        if (password.isNotEmpty()) ", password protected." else ", no password.",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (options) {
                    Text("Expires", style = MaterialTheme.typography.labelLarge)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                        EXPIRY.forEach { (label, days) -> ChoiceChip(expiryDays == days, label) { expiryDays = days } }
                    }
                    OutlinedTextField(
                        value = password, onValueChange = { password = it },
                        label = { Text("Password (optional)") }, singleLine = true,
                        visualTransformation = PasswordVisualTransformation(),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm), verticalAlignment = Alignment.CenterVertically) {
                    Button(
                        enabled = !busy,
                        onClick = {
                            busy = true
                            error = null
                            scope.launch {
                                try {
                                    val expires = expiryDays?.let { System.currentTimeMillis() + it * 86_400_000L }
                                    link = g.core.createShare(uids, albumId, expires, password.ifEmpty { null })
                                } catch (e: FfiException) {
                                    g.session.check(e)
                                    error = e.plain()
                                } finally {
                                    busy = false
                                }
                            }
                        },
                    ) {
                        IconLabel(Icons.Outlined.Link, "Create link")
                    }
                    if (!options) TextButton(onClick = { options = true }) { Text("Expiry & password") }
                }
            } else {
                Text(made.url, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.primary)
                if (homeOnly(made.url)) {
                    Text(
                        "This link works only on your home network, and phones ask for \"nearby devices\" access to open it. " +
                            if (Words.current.admin) "Set your Public address in Cloudform on your PC (Settings → Network) so links work anywhere."
                            else "Ask the person who runs Cloudform to set a Public address so links work anywhere.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                    FilledTonalButton(onClick = {
                        scope.launch { clipboard.setClipEntry(ClipData.newPlainText("Cloudform link", made.url).toClipEntry()) }
                        copied = true
                    }) {
                        Icon(Icons.Outlined.ContentCopy, null)
                        Text(if (copied) "  Copied" else "  Copy")
                    }
                    OutlinedButton(onClick = {
                        ctx.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, made.url), null))
                    }) {
                        IconLabel(Icons.Outlined.Share, "Share link")
                    }
                }
            }
            if (one != null && made == null) {
                OutlinedButton(enabled = !busy, onClick = {
                    busy = true
                    error = null
                    scope.launch {
                        try {
                            sendOriginal(ctx, one)
                            onDismiss()
                        } catch (e: Exception) {
                            error = e.plain()
                        } finally {
                            busy = false
                        }
                    }
                }) {
                    IconLabel(Icons.AutoMirrored.Outlined.Send, "Send to other apps (full quality)")
                }
            }
            if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
            error?.let { Text(it, color = LocalExtraColors.current.danger) }
        }
    }
}

/** Downloads the original (with the device token) into cache, then hands it to ACTION_SEND via FileProvider. */
private suspend fun sendOriginal(ctx: Context, item: MediaItem) {
    val g = ctx.graph
    val server = g.session.serverUrl ?: throw IOException("Not paired")
    val file = withContext(Dispatchers.IO) {
        val dir = File(ctx.cacheDir, "shared").apply { deleteRecursively(); mkdirs() }
        val f = File(dir, item.path.substringAfterLast('/').ifEmpty { item.uid })
        g.http.newCall(Request.Builder().url(originalUrl(server, item.uid)).build()).execute().use { r ->
            if (!r.isSuccessful) throw IOException("${Words.current.pcStart} couldn't send this file (error ${r.code}).")
            r.body!!.byteStream().use { input -> f.outputStream().use { input.copyTo(it) } }
        }
        f
    }
    val uri = FileProvider.getUriForFile(ctx, "${ctx.packageName}.files", file)
    val send = Intent(Intent.ACTION_SEND).setType(item.mime).putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    ctx.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
}

/**
 * Saves originals into the phone's gallery (Pictures/Cloudform, videos in Movies/Cloudform); returns
 * how many made it. Android dates each from the file's own record (a camera's photo shows on its day;
 * one without a date shows as saved today). Phone folders back up only when picked, so these don't go
 * back to the PC on their own (and the PC would know them anyway).
 */
/** A link that works only at home: localhost, or a private or link-local network address. */
private fun homeOnly(url: String): Boolean {
    val h = runCatching { android.net.Uri.parse(url).host }.getOrNull()?.trim('[', ']')?.lowercase() ?: return false
    return h == "localhost" || h.endsWith(".local") || h.startsWith("127.") || h.startsWith("10.") ||
        h.startsWith("192.168.") || Regex("^172\\.(1[6-9]|2\\d|3[01])\\.").containsMatchIn(h) ||
        h.startsWith("169.254.") || h == "::1" || h.startsWith("fc") || h.startsWith("fd") || h.startsWith("fe80")
}
