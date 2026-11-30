package io.github.rockenrooster.cloudform.ui.gallery

import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.LibraryAdd
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import io.github.rockenrooster.cloudform.ui.albums.AddToAlbumSheet
import io.github.rockenrooster.cloudform.ui.share.ShareSheet
import io.github.rockenrooster.cloudform.ui.theme.Tokens

/**
 * The top bar while photos are picked, on every photo grid: how many, clear (Back clears too), and
 * what to do with them: share, add to an album, delete (set apart, so a stray tap misses it).
 * [onDeleted] runs after a delete, for screens that show a list of their own.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SelectionBar(selection: MutableMap<String, Boolean>, onDeleted: () -> Unit = {}) {
    val ctx = LocalContext.current
    var sharing by remember { mutableStateOf<List<String>?>(null) }
    var adding by remember { mutableStateOf<List<String>?>(null) }
    val delete = rememberPhoneDelete(onDone = {
        selection.clear()
        onDeleted()
    })
    val picked = selection.keys.toList()
    BackHandler { selection.clear() }
    TopAppBar(
        title = { Text("${picked.size} selected") },
        navigationIcon = { IconButton(onClick = { selection.clear() }) { Icon(Icons.Filled.Close, "Clear selection") } },
        actions = {
            IconButton(onClick = { sharing = picked }) { Icon(Icons.Outlined.Share, "Share") }
            IconButton(onClick = { adding = picked }) { Icon(Icons.Outlined.LibraryAdd, "Add to album") }
            VerticalDivider(Modifier.height(24.dp).padding(horizontal = Tokens.Space.xs))
            IconButton(onClick = { delete(picked) }) { Icon(Icons.Outlined.Delete, "Delete") }
        },
        colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.secondaryContainer),
    )
    sharing?.let { uids -> ShareSheet(uids, null, null) { sharing = null } }
    adding?.let { uids ->
        AddToAlbumSheet(uids, onDismiss = { adding = null }) { done ->
            adding = null
            selection.clear()
            Toast.makeText(ctx, done, Toast.LENGTH_SHORT).show()
        }
    }
}
