package io.github.rockenrooster.cloudform.ui.search

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Clear
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.ImageSearch
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.SearchOff
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.input.ImeAction
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.MediaItem
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.Loading
import io.github.rockenrooster.cloudform.ui.StateMessage
import io.github.rockenrooster.cloudform.ui.albums.Load
import io.github.rockenrooster.cloudform.ui.gallery.PhotoGrid
import io.github.rockenrooster.cloudform.ui.gallery.SelectionBar
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.MaterialTheme
import io.github.rockenrooster.cloudform.ui.gallery.Placeholders
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/** Search by file name, folder and date (on the server). */
@Composable
fun SearchScreen(padding: PaddingValues) {
    val g = LocalContext.current.graph
    val server = g.session.serverUrl ?: return
    val keyboard = LocalSoftwareKeyboardController.current
    var query by rememberSaveable { mutableStateOf("") }
    var submit by remember { mutableIntStateOf(0) }
    var state by remember { mutableStateOf<Load<List<MediaItem>>?>(null) }
    val selection = remember { mutableStateMapOf<String, Boolean>() }
    LaunchedEffect(query, submit) {
        val q = query.trim()
        if (q.length < 2) { state = null; return@LaunchedEffect }
        delay(350) // debounce typing
        state = Load.Loading
        state = try {
            Load.Ready(g.core.search(q).also { withContext(Dispatchers.IO) { Placeholders.warm(it) } })
        } catch (e: FfiException) {
            g.session.check(e)
            Load.Failed(e.plain())
        }
    }
    Column(Modifier.padding(bottom = padding.calculateBottomPadding())) {
        Box {
        OutlinedTextField(
            value = query,
            onValueChange = { query = it },
            placeholder = { Text("File name, folder or date") },
            leadingIcon = { Icon(Icons.Outlined.Search, null) },
            trailingIcon = { if (query.isNotEmpty()) IconButton(onClick = { query = "" }) { Icon(Icons.Outlined.Clear, "Clear search") } },
            singleLine = true,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { submit++; keyboard?.hide() }),
            modifier = Modifier.fillMaxWidth().statusBarsPadding().padding(Tokens.Space.md),
        )
        if (selection.isNotEmpty()) {
            Box(Modifier.matchParentSize().background(MaterialTheme.colorScheme.secondaryContainer)) { SelectionBar(selection) { submit++ } }
        }
        }
        when (val s = state) {
            null -> StateMessage(Icons.Outlined.ImageSearch, "Search your library", "Try a file name like IMG_2034, a folder like Beach trip, or a date like 2024-07.")
            Load.Loading -> Loading()
            is Load.Failed -> StateMessage(Icons.Outlined.CloudOff, "Search needs your PC", s.message, action = "Try again") { submit++ }
            is Load.Ready -> if (s.value.isEmpty()) StateMessage(Icons.Outlined.SearchOff, "Nothing found", "No file names, folders or dates match \"${query.trim()}\".")
            else PhotoGrid(s.value, server, selection = selection)
        }
    }
}
