package io.github.rockenrooster.cloudform.ui.files

import android.net.Uri
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.ui.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.rockenrooster.cloudform.core.MediaLibrary
import io.github.rockenrooster.cloudform.data.Cloud
import io.github.rockenrooster.cloudform.data.FileUploads
import io.github.rockenrooster.cloudform.data.joinPath
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.GroupHeader
import io.github.rockenrooster.cloudform.ui.StateMessage
import io.github.rockenrooster.cloudform.text.plural
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

/**
 * Pick a folder on the PC that can take files: a writable library, then any folder in it. [action]
 * names the button ("Send here"); [busy] shows progress and holds the button while it works.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CloudPicker(
    title: String,
    subtitle: String,
    action: String,
    busy: Float? = null,
    onCancel: () -> Unit,
    onPick: (MediaLibrary, String) -> Unit,
) {
    val g = LocalContext.current.graph
    // Read off the screen's thread: the phone's database can be busy with a backup.
    val libraries by produceState<List<MediaLibrary>?>(null) {
        value = withContext(Dispatchers.IO) { runCatching { g.core.libraries() }.getOrDefault(emptyList()).filter { it.writable } }
    }
    var lib by remember { mutableStateOf<MediaLibrary?>(null) }
    var at by remember { mutableStateOf("") }
    var dirs by remember { mutableStateOf<List<String>?>(null) }
    var err by remember { mutableStateOf<String?>(null) }
    var retry by remember { mutableIntStateOf(0) }
    LaunchedEffect(lib, at, retry) {
        val l = lib ?: return@LaunchedEffect
        dirs = null
        err = null
        try {
            dirs = g.core.files(l.id, at).entries.filter { it.isDir }.map { it.name }.sortedBy { it.lowercase() }
        } catch (e: Exception) {
            err = e.plain()
        }
    }
    fun up() {
        if (at.isEmpty()) lib = null else at = at.substringBeforeLast('/', "")
    }
    BackHandler(lib != null) { up() }
    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Column {
                        Text(lib?.let { if (at.isEmpty()) it.name else at.substringAfterLast('/') } ?: title, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(subtitle, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                },
                navigationIcon = {
                    if (lib == null) IconButton(onClick = onCancel) { Icon(Icons.Filled.Close, "Cancel") }
                    else IconButton(onClick = { up() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Up a folder") }
                },
            )
        },
        bottomBar = {
            val l = lib
            if (l != null) {
                Surface(tonalElevation = 3.dp) {
                    Row(Modifier.fillMaxWidth().navigationBarsPadding().padding(Tokens.Space.md), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                        OutlinedButton(onClick = onCancel, modifier = Modifier.weight(1f)) { Text("Cancel") }
                        Button(enabled = busy == null, modifier = Modifier.weight(1f), onClick = { onPick(l, at) }) {
                            Text(if (busy != null) "Getting them ready…" else action)
                        }
                    }
                }
            }
        },
    ) { pad ->
        val l = lib
        val libs = libraries
        when {
            !g.session.isPaired -> StateMessage(Icons.Outlined.CloudOff, "This phone isn't paired yet", "Open CloudForm and pair this phone first.", Modifier.padding(pad), "Close", onCancel)
            l == null && libs == null -> LinearProgressIndicator(Modifier.padding(pad).fillMaxWidth())
            l == null && libs.isNullOrEmpty() -> StateMessage(
                Icons.Outlined.Folder, "No folder to send to", "None of your library folders can take files." + if (Words.current.admin) "" else " Ask the person who runs CloudForm.",
                Modifier.padding(pad), "Close", onCancel,
            )
            l == null -> LazyColumn(Modifier.padding(pad).fillMaxSize()) {
                item { GroupHeader("Pick where they go") }
                items(libs.orEmpty(), key = { it.id }) { x ->
                    ListItem(
                        leadingContent = { Icon(if (x.kind == "files") Icons.Outlined.Folder else Icons.Outlined.PhotoLibrary, null) },
                        headlineContent = { Text(x.name) },
                        modifier = Modifier.clickable { lib = x; at = "" },
                    )
                }
            }
            else -> Column(Modifier.padding(pad).fillMaxSize()) {
                busy?.let { LinearProgressIndicator(progress = { it }, modifier = Modifier.fillMaxWidth()) }
                val list = dirs
                when {
                    err != null -> StateMessage(Icons.Outlined.CloudOff, "${Words.current.pcStart} is out of reach", err, action = "Try again") { retry++ }
                    list == null -> LinearProgressIndicator(Modifier.fillMaxWidth())
                    else -> LazyColumn(Modifier.fillMaxSize()) {
                        if (list.isEmpty()) item {
                            Text("No folders in here. Choose this one, or go back up.", color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(Tokens.Space.lg))
                        }
                        items(list, key = { it }) { d ->
                            ListItem(
                                leadingContent = { Icon(Icons.Outlined.Folder, null, tint = MaterialTheme.colorScheme.primary) },
                                headlineContent = { Text(d, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                modifier = Modifier.clickable { at = joinPath(at, d) },
                            )
                        }
                    }
                }
            }
        }
    }
}

/**
 * Files shared to CloudForm from another app: pick a folder on the PC, then they're copied into the
 * app (the other app's permission to read them doesn't last) and sent from there.
 */
@Composable
fun SendToScreen(uris: List<Uri>, onDone: () -> Unit) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    var copying by remember { mutableStateOf<Float?>(null) }
    CloudPicker("Send to Cloud", plural(uris.size, "file"), "Send here", copying, onCancel = onDone) { lib, at ->
        scope.launch {
            copying = 0f
            val files = withContext(Dispatchers.IO) {
                uris.mapIndexedNotNull { i, u ->
                    copying = i.toFloat() / uris.size
                    val name = describe(ctx, u)?.first ?: u.lastPathSegment ?: "file"
                    runCatching {
                        val dest = File(FileUploads.outbox(ctx), "${System.nanoTime()}-$i/$name")
                        dest.parentFile?.mkdirs()
                        ctx.contentResolver.openInputStream(u)?.use { input -> dest.outputStream().use { input.copyTo(it) } } ?: return@runCatching null
                        // The copy keeps the file's own date, for its copy on the PC.
                        FileUploads.modifiedAt(ctx, u)?.let(dest::setLastModified)
                        Triple(Uri.fromFile(dest), name, dest.length())
                    }.getOrNull()
                }
            }
            copying = null
            if (files.isEmpty()) {
                Toast.makeText(ctx, "These files can't be read. Try sharing them again.", Toast.LENGTH_LONG).show()
                return@launch
            }
            FileUploads.add(ctx, lib.id, at, files)
            val where = if (at.isEmpty()) lib.name else at.substringAfterLast('/')
            Toast.makeText(ctx, "Sending ${plural(files.size, "file")} to “$where”. You can leave the app.", Toast.LENGTH_LONG).show()
            onDone()
        }
    }
}
