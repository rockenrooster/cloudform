package io.github.rockenrooster.cloudform.ui.settings

import android.widget.Toast
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.TrashRow
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.Loading
import io.github.rockenrooster.cloudform.ui.StateMessage
import io.github.rockenrooster.cloudform.ui.formatBytes
import io.github.rockenrooster.cloudform.ui.relativeTime
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import kotlinx.coroutines.launch

/** What this account deleted, waiting in the Trash on the PC; Restore puts one back where it was. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TrashScreen() {
    val ctx = LocalContext.current
    val g = ctx.graph
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    var rows by remember { mutableStateOf<List<TrashRow>?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf<Long?>(null) }
    var reload by remember { mutableIntStateOf(0) }

    LaunchedEffect(reload) {
        try {
            rows = g.core.trashEntries().sortedByDescending { it.deletedAt }
            error = null
        } catch (e: FfiException) {
            g.session.check(e)
            error = e.plain()
        }
    }

    fun restore(t: TrashRow) {
        busy = t.id
        scope.launch {
            try {
                g.core.restoreTrash(t.id)
                Toast.makeText(ctx, "Put back in ${t.folder.ifEmpty { "its library" }}", Toast.LENGTH_LONG).show()
                runCatching { g.core.syncListing() }
                g.listingChanged.value++
                reload++
            } catch (e: FfiException) {
                g.session.check(e)
                Toast.makeText(ctx, e.plain(), Toast.LENGTH_LONG).show()
            } finally {
                busy = null
            }
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Trash") },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
            )
        },
    ) { pad ->
        val list = rows
        val err = error
        when {
            list == null && err != null ->
                StateMessage(Icons.Outlined.CloudOff, "Can't reach your PC", err, Modifier.padding(pad), action = "Try again") { reload++ }
            list == null -> Loading(Modifier.padding(pad))
            list.isEmpty() ->
                StateMessage(
                    Icons.Outlined.Delete, "Trash is empty",
                    "Photos you delete wait here, on your PC, for 30 days, so you can put them back.",
                    Modifier.padding(pad),
                )
            else -> LazyColumn(Modifier.fillMaxSize().padding(pad), contentPadding = PaddingValues(bottom = Tokens.Space.xl)) {
                item {
                    Text(
                        "What you deleted waits here, on your PC, until its time runs out. Restore puts it back where it was.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.sm),
                    )
                }
                items(list, key = { it.id }) { t ->
                    val days = ((t.purgeAt - System.currentTimeMillis() + 86_399_999L) / 86_400_000L).coerceAtLeast(0)
                    ListItem(
                        leadingContent = { Icon(if (t.isDir) Icons.Outlined.Folder else Icons.Outlined.Image, null) },
                        headlineContent = { Text(t.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        supportingContent = {
                            Text(
                                listOf(
                                    t.folder.ifEmpty { "Library" },
                                    formatBytes(t.size.toLong()),
                                    "deleted ${relativeTime(t.deletedAt)}",
                                    when (days) { 0L -> "goes today"; 1L -> "1 day left"; else -> "$days days left" },
                                ).joinToString(" · "),
                                maxLines = 2,
                            )
                        },
                        trailingContent = {
                            OutlinedButton(onClick = { restore(t) }, enabled = busy == null) { Text("Restore") }
                        },
                    )
                }
            }
        }
    }
}
