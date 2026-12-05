package io.github.rockenrooster.cloudform.ui.gallery

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import io.github.rockenrooster.cloudform.core.MediaItem
import io.github.rockenrooster.cloudform.ui.PhotoPress
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.text.plural
import io.github.rockenrooster.cloudform.ui.previewUrl
import io.github.rockenrooster.cloudform.ui.thumbRequest
import java.time.LocalDate

/** "On this day", one year back: its photos and videos in the order they happened. */
class Memory(val yearsAgo: Int, val items: List<MediaItem>) {
    val title get() = if (yearsAgo == 1) "1 year ago" else "$yearsAgo years ago"
}

/** Groups "on this day" items (newest first) into one memory per year back, nearest year first. */
fun memoriesOf(items: List<MediaItem>, today: LocalDate): List<Memory> =
    items.groupBy { yearOf(it.takenAt, it.tz) }
        .map { (year, list) -> Memory(today.year - year, list.reversed()) }
        .filter { it.yearsAgo > 0 }
        .sortedBy { it.yearsAgo }

/** The memories at the top of Photos: a row of cards, or one wide card when there's just one (lower with only a photo or two). */
@Composable
fun MemoriesLane(memories: List<Memory>, server: String, onOpen: (Memory) -> Unit) {
    if (memories.size == 1) {
        val m = memories[0]
        MemoryCard(
            m, server,
            Modifier.padding(horizontal = Tokens.Space.md, vertical = Tokens.Space.sm).fillMaxWidth().height(if (m.items.size < 3) 120.dp else 184.dp),
            wide = true,
        ) { onOpen(m) }
        return
    }
    LazyRow(
        contentPadding = PaddingValues(horizontal = Tokens.Space.md, vertical = Tokens.Space.sm),
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm),
    ) {
        items(memories, key = { it.yearsAgo }) { m -> MemoryCard(m, server, Modifier.size(width = 116.dp, height = 168.dp)) { onOpen(m) } }
    }
}

@Composable
private fun MemoryCard(m: Memory, server: String, modifier: Modifier, wide: Boolean = false, onClick: () -> Unit) {
    val ctx = LocalContext.current
    val cover = m.items.firstOrNull { !it.isVideo } ?: m.items.first()
    Box(
        modifier
            .clip(RoundedCornerShape(Tokens.Radius.lg))
            .background(MaterialTheme.colorScheme.surfaceContainer)
            .clickable(interactionSource = null, indication = PhotoPress, role = Role.Button, onClick = onClick)
            .semantics { contentDescription = "${m.title}, ${plural(m.items.size, "photo or video", "photos and videos")}" },
    ) {
        // The wide card is a screen across: the viewer's preview size, not the grid's thumbnail.
        AsyncImage(
            if (wide) previewUrl(server, cover.uid, "1080", cover.thumbV) else thumbRequest(ctx, server, cover, 384),
            null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize(),
        )
        // Dark at the foot so the white title reads on any photo.
        Box(Modifier.fillMaxSize().background(Brush.verticalGradient(0.45f to Color.Transparent, 1f to Color.Black.copy(alpha = 0.7f))))
        Column(Modifier.align(Alignment.BottomStart).padding(if (wide) Tokens.Space.lg else Tokens.Space.sm)) {
            Text(
                if (wide) "On this day · ${m.title}" else m.title,
                color = Color.White, style = if (wide) MaterialTheme.typography.titleLarge else MaterialTheme.typography.titleSmall,
            )
            Text(
                if (wide) "${yearLabel(m)} · ${plural(m.items.size, "photo or video", "photos and videos")}" else yearLabel(m),
                color = Color.White.copy(alpha = 0.8f),
                style = if (wide) MaterialTheme.typography.bodyMedium else MaterialTheme.typography.labelSmall,
            )
        }
    }
}

private fun yearLabel(m: Memory): String = m.items.firstOrNull()?.let { yearOf(it.takenAt, it.tz).toString() } ?: ""
