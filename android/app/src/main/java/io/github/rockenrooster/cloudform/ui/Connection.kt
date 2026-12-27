package io.github.rockenrooster.cloudform.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CloudDone
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.CloudSync
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.rockenrooster.cloudform.data.Link
import io.github.rockenrooster.cloudform.data.LinkWords
import io.github.rockenrooster.cloudform.data.linkWords
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.text.relativeTime
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens

@Composable
fun rememberLink(): Link = LocalContext.current.graph.connection.state.collectAsStateWithLifecycle().value

@Composable
private fun wordsFor(link: Link): LinkWords {
    val at = LocalContext.current.graph.settings.lastConnectedAt
    return linkWords(link, Words.current, if (at > 0) relativeTime(at) else null)
}

@Composable
private fun linkColor(link: Link): Color = when {
    link is Link.Connected -> LocalExtraColors.current.success
    link.isOffline -> LocalExtraColors.current.warning
    else -> MaterialTheme.colorScheme.onSurfaceVariant
}

/** On the account picture: a green dot while the PC answers, a crossed-out cloud when it doesn't. */
@Composable
fun LinkBadge(link: Link, modifier: Modifier = Modifier) {
    val ground = modifier.background(MaterialTheme.colorScheme.background, CircleShape).padding(2.dp)
    if (link.isOffline) Icon(Icons.Outlined.CloudOff, null, ground.size(13.dp), tint = linkColor(link))
    else Box(ground.size(8.dp).background(linkColor(link), CircleShape))
}

/** Account: whether the PC answers, where and how fast, and a way to ask again. */
@Composable
fun LinkRow(modifier: Modifier = Modifier) {
    val g = LocalContext.current.graph
    val link = rememberLink()
    val w = wordsFor(link)
    Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.md)) {
        Icon(
            when {
                link is Link.Connected -> Icons.Filled.CloudDone
                link.isOffline -> Icons.Outlined.CloudOff
                else -> Icons.Outlined.CloudSync
            },
            null, tint = linkColor(link),
        )
        Column(Modifier.weight(1f).semantics(mergeDescendants = true) {}) {
            Text(w.title, style = MaterialTheme.typography.titleSmall)
            Text(w.detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        TextButton(enabled = link !is Link.Checking, onClick = { g.connection.check() }) { Text("Check") }
    }
}

/** The room [LinkStrip] takes above the tabs now: messages at the foot of the screen stay clear of it. */
@Composable
fun linkStripHeight() = when {
    rememberLink().showsTrouble -> 40.dp
    LocalContext.current.graph.settings.showSpeed -> 24.dp
    else -> 0.dp
}

/**
 * A thin line above the tabs. Not there while all is well; when the PC doesn't answer it says so,
 * and a tap asks again. With "Show transfer speed" on it's always there, with the live speeds.
 */
@Composable
fun LinkStrip() {
    val g = LocalContext.current.graph
    val link = rememberLink()
    val offline = link.showsTrouble
    AnimatedVisibility(offline || g.settings.showSpeed, enter = expandVertically(), exit = shrinkVertically()) {
        val w = wordsFor(link)
        val ground = MaterialTheme.colorScheme.surfaceContainer
        Surface(color = if (offline) linkColor(link).copy(alpha = 0.16f).compositeOver(ground) else ground) {
            Row(
                Modifier.fillMaxWidth()
                    .then(if (link.isOffline) Modifier.clickable(role = Role.Button, onClickLabel = "Check again") { g.connection.check() } else Modifier)
                    .heightIn(min = if (offline) 40.dp else 24.dp)
                    .padding(horizontal = Tokens.Space.lg),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm),
            ) {
                if (offline) Icon(if (link.isOffline) Icons.Outlined.CloudOff else Icons.Outlined.CloudSync, null, Modifier.size(18.dp), tint = linkColor(link))
                else Box(Modifier.size(8.dp).background(linkColor(link), CircleShape))
                Text(
                    if (link is Link.Connected) "Connected" else w.title,
                    Modifier.weight(1f).semantics { if (offline) liveRegion = LiveRegionMode.Polite },
                    style = MaterialTheme.typography.labelMedium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                if (link.isOffline) Text("Check again", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                else if (!offline) SpeedText()
            }
        }
    }
}

/** "↑ 4.2 MB/s  ↓ 12 KB/s" right now, when "Show transfer speed" is on; nothing otherwise. */
@Composable
fun SpeedText(modifier: Modifier = Modifier) {
    val g = LocalContext.current.graph
    if (!g.settings.showSpeed) return
    val r by g.traffic.rates.collectAsStateWithLifecycle()
    Text(
        r.toString(), modifier, maxLines = 1,
        // Figures of one width: the line doesn't tremble as they change.
        style = MaterialTheme.typography.labelMedium.copy(fontFeatureSettings = "tnum"), color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}
