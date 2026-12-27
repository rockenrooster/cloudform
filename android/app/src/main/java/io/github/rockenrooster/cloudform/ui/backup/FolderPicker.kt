package io.github.rockenrooster.cloudform.ui.backup

import android.provider.Settings
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import io.github.rockenrooster.cloudform.ui.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import io.github.rockenrooster.cloudform.data.Bucket
import io.github.rockenrooster.cloudform.data.LocalThumb
import io.github.rockenrooster.cloudform.data.PhoneMedia
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.text.plural
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import io.github.rockenrooster.cloudform.ui.Callout

/**
 * Which phone folders back up: in onboarding and Backup → Phone folders. The ticks ([selected], null
 * until one changes) are kept by the screen; the folders scroll and the button stays at the bottom.
 */
@Composable
fun PhoneFolderPicker(
    selected: Set<String>?,
    onSelect: (Set<String>) -> Unit,
    saveLabel: String,
    emptyLabel: String,
    modifier: Modifier = Modifier,
    onSaved: () -> Unit,
) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val buckets by produceState<List<Bucket>?>(null) {
        value = withContext(Dispatchers.IO) { runCatching { PhoneMedia.lookAtFolders(ctx, g.settings).first }.getOrDefault(emptyList()) }
    }
    val list = buckets
    if (list == null) {
        Box(modifier.fillMaxWidth().padding(Tokens.Space.xl), Alignment.Center) { CircularProgressIndicator() }
        return
    }
    // First time: the usual folders are ticked. Later: exactly what was saved (even none).
    val chosen = selected ?: if (g.settings.onboarded) g.settings.buckets else g.settings.buckets.ifEmpty { PhoneMedia.defaultBuckets(list) }
    Column(modifier) {
      Column(Modifier.weight(1f).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
        Text(
            "New photos and videos in the ticked folders back up automatically." +
                if (g.settings.onboarded) "" else " Camera, screenshots and WhatsApp media are ticked for you.",
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (list.isEmpty()) Callout("No photos or videos on this phone yet. The camera and screenshot folders back up once they have some; you can change that later in Backup.")
        list.forEach { b ->
            val on = b.id in chosen
            ListItem(
                leadingContent = {
                    Surface(shape = MaterialTheme.shapes.small, color = MaterialTheme.colorScheme.surfaceContainer, modifier = Modifier.size(48.dp)) {
                        b.cover?.let { AsyncImage(LocalThumb(it, 128), null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize()) }
                    }
                },
                headlineContent = { Text(b.name) },
                supportingContent = { Text(listOf(b.path, plural(b.count, "item")).filter { it.isNotEmpty() }.joinToString(" · ")) },
                trailingContent = { Checkbox(checked = on, onCheckedChange = null) },
                // Ticked or not, as TalkBack says it.
                modifier = Modifier.toggleable(on, role = Role.Checkbox) { onSelect(if (on) chosen - b.id else chosen + b.id) },
            )
        }
      }
        Button(
            onClick = {
                saveFolders(g.settings, chosen, none = list.isEmpty())
                onSaved()
            },
            modifier = Modifier.fillMaxWidth().padding(top = Tokens.Space.md).height(52.dp),
        ) { Text(if (chosen.isEmpty() && list.isNotEmpty()) emptyLabel else saveLabel) }
    }
}

/** Keeps the ticked phone folders. [none]: the phone has none yet, so the usual ones are taken when they appear. */
fun saveFolders(s: io.github.rockenrooster.cloudform.data.Settings, chosen: Set<String>, none: Boolean) {
    if (chosen != s.buckets) {
        s.buckets = chosen
        s.mediaGenerations = emptySet() // rescan everything in the new set (done items are skipped)
    }
    s.autoFolders = none
    s.openFolders = emptySet() // They were all there to be ticked.
}
