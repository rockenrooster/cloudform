package io.github.rockenrooster.cloudform.ui.files

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.CloudDone
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.CloudUpload
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.FolderOff
import androidx.compose.material.icons.outlined.InsertDriveFile
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.RadioButtonUnchecked
import androidx.compose.material.icons.outlined.Sync
import androidx.compose.material.icons.outlined.SyncDisabled
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import io.github.rockenrooster.cloudform.ui.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.navigation.NavHostController
import io.github.rockenrooster.cloudform.data.FileUploads
import io.github.rockenrooster.cloudform.data.PhoneFolders
import io.github.rockenrooster.cloudform.data.PhoneItem
import io.github.rockenrooster.cloudform.ui.viewer.PhoneViewer
import io.github.rockenrooster.cloudform.ui.viewer.viewableHere
import io.github.rockenrooster.cloudform.data.joinPath
import io.github.rockenrooster.cloudform.ui.GroupHeader
import io.github.rockenrooster.cloudform.ui.Loading
import io.github.rockenrooster.cloudform.ui.LocalSnack
import io.github.rockenrooster.cloudform.ui.gallery.SelectionBar
import androidx.compose.material3.ButtonDefaults
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.nestedscroll.nestedScroll
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.StateMessage
import io.github.rockenrooster.cloudform.text.formatBytes
import io.github.rockenrooster.cloudform.text.plural
import io.github.rockenrooster.cloudform.text.relativeTime
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.graph
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import io.github.rockenrooster.cloudform.ui.IconLabel
import io.github.rockenrooster.cloudform.ui.Routes

/** This phone's other files: the folders picked so far, and a way to add one. */
internal fun phoneDocumentFolders(scope: LazyListScope, ctx: Context, nav: NavHostController) {
    scope.item(key = "docs") { GroupHeader("Other files") }
    scope.item(key = "docs-list") { PickedFolders(nav) }
}

@Composable
private fun PickedFolders(nav: NavHostController) {
    val ctx = LocalContext.current
    var picked by remember { mutableStateOf(PhoneFolders.all(ctx)) }
    val extra = LocalExtraColors.current
    val add = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { tree ->
        if (tree != null) {
            val p = PhoneFolders.add(ctx, tree)
            picked = PhoneFolders.all(ctx)
            nav.navigate(Routes.phoneDocs(p.uri, PhoneFolders.rootId(tree), p.name))
        }
    }
    androidx.compose.foundation.layout.Column {
        picked.forEach { p ->
            ListItem(
                leadingContent = { Icon(Icons.Outlined.Folder, null, tint = MaterialTheme.colorScheme.primary) },
                headlineContent = { Text(p.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                supportingContent = { Text(if (p.lib != null) "Kept backed up to ${p.libName}/${p.dir}" else "Not backed up", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                trailingContent = {
                    Icon(
                        if (p.lib != null) Icons.Filled.CloudDone else Icons.Outlined.CloudOff,
                        if (p.lib != null) "Kept backed up" else "Not backed up",
                        tint = if (p.lib != null) extra.success else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                },
                modifier = Modifier.clickable { nav.navigate(Routes.phoneDocs(p.uri, PhoneFolders.rootId(Uri.parse(p.uri)), p.name)) },
            )
        }
        ListItem(
            leadingContent = { Icon(Icons.Outlined.Add, null, tint = MaterialTheme.colorScheme.primary) },
            headlineContent = { Text("Add a folder", color = MaterialTheme.colorScheme.primary) },
            supportingContent = { Text(if (picked.isEmpty()) "Documents, Download or any other: Android asks which, and Cloudform sees only that one." else "Android asks which; Cloudform sees only that one.") },
            modifier = Modifier.clickable { add.launch(null) },
        )
    }
}

/**
 * A folder on this phone (inside one picked with Android's folder picker): open its files here,
 * send some to the PC, or keep the whole folder backed up, one way.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalFoundationApi::class)
@Composable
fun PhoneDocsScreen(treeUri: String, docId: String, name: String) {
    val ctx = LocalContext.current
    val nav = LocalNav.current
    val snack = LocalSnack.current
    val tree = remember(treeUri) { Uri.parse(treeUri) }
    val atRoot = docId == PhoneFolders.rootId(tree)
    var reload by remember { mutableIntStateOf(0) }
    var docs by remember { mutableStateOf<List<PhoneFolders.Doc>?>(null) }
    var failed by remember { mutableStateOf(false) }
    var picked by remember { mutableStateOf(PhoneFolders.all(ctx).firstOrNull { it.uri == treeUri }) }
    LaunchedEffect(treeUri, docId, reload) {
        docs = withContext(Dispatchers.IO) { runCatching { PhoneFolders.children(ctx, tree, docId) }.getOrNull() }
        failed = docs == null
    }
    val sel = remember { mutableStateMapOf<String, PhoneFolders.Doc>() }
    var menu by remember { mutableStateOf(false) }
    // Its photos and videos open in the viewer (swiping through them); other files in another app.
    val media = remember(docs) {
        docs.orEmpty().filter { !it.isDir && viewableHere(it.mime) }.map { d ->
            PhoneItem(PhoneFolders.docUri(tree, d.id), d.mime.startsWith("video/"), d.modified, d.size, d.name, d.mime, modifiedAt = d.modified)
        }
    }
    var viewing by remember { mutableStateOf<Int?>(null) }
    var choosing by remember { mutableStateOf<String?>(null) } // "upload" | "backup"
    val bar = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(bar.nestedScrollConnection),
        topBar = {
            if (sel.isNotEmpty()) {
                SelectionBar(sel.size, onClear = { sel.clear() }) {
                    TextButton(onClick = { choosing = "upload" }, colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.onSecondaryContainer)) {
                        IconLabel(Icons.Outlined.CloudUpload, "Upload to Cloud")
                    }
                }
            } else {
                TopAppBar(
                    scrollBehavior = bar,
                    title = { Text(name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
                    actions = {
                        if (atRoot) {
                            IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, "More for this folder") }
                            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                                DropdownMenuItem(
                                    text = { Text(if (picked?.lib != null) "Back up somewhere else" else "Keep backed up…") },
                                    leadingIcon = { Icon(Icons.Outlined.Sync, null) },
                                    onClick = { menu = false; choosing = "backup" },
                                )
                                if (picked?.lib != null) {
                                    DropdownMenuItem(text = { Text("Stop backing up") }, leadingIcon = { Icon(Icons.Outlined.SyncDisabled, null) }, onClick = {
                                        menu = false
                                        PhoneFolders.setBackup(ctx, treeUri, null, "", "")
                                        picked = PhoneFolders.all(ctx).firstOrNull { it.uri == treeUri }
                                        snack.show("“$name” doesn't back up any more. What's in Cloud stays.")
                                    })
                                }
                                DropdownMenuItem(text = { Text("Remove from Files") }, leadingIcon = { Icon(Icons.Outlined.FolderOff, null) }, onClick = {
                                    menu = false
                                    PhoneFolders.remove(ctx, treeUri)
                                    snack.show("“$name” is off the list. Nothing on this phone or in Cloud changed.")
                                    nav.popBackStack()
                                })
                            }
                        }
                    },
                )
            }
        },
    ) { pad ->
        val list = docs
        when {
            failed -> StateMessage(Icons.Outlined.FolderOff, "Can't open this folder", "Android no longer lets Cloudform read it. Remove it and add it again.", Modifier.padding(pad), "Try again") { reload++ }
            list == null -> Loading(Modifier.padding(pad))
            list.isEmpty() -> StateMessage(Icons.Outlined.Folder, "This folder is empty", null, Modifier.padding(pad))
            else -> LazyColumn(Modifier.padding(pad).fillMaxSize()) {
                val backup = picked?.takeIf { it.lib != null }
                if (atRoot && backup != null) item(key = "backup") {
                    Text(
                        "Kept backed up to ${backup.libName}/${backup.dir}: new and changed files go up on the backup schedule. Nothing is ever deleted.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                    )
                }
                items(list, key = { it.id }) { d ->
                    val selected = sel.containsKey(d.id)
                    ListItem(
                        leadingContent = { FileTile(d.name, d.isDir, d.mime) },
                        headlineContent = { Text(d.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        supportingContent = { if (d.modified > 0) Text(relativeTime(d.modified) + if (d.isDir) "" else " · ${formatBytes(d.size)}") },
                        trailingContent = if (sel.isNotEmpty() && !d.isDir) {
                            { Icon(if (selected) Icons.Filled.CheckCircle else Icons.Outlined.RadioButtonUnchecked, null, tint = if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline, modifier = Modifier.size(24.dp)) }
                        } else null,
                        colors = ListItemDefaults.colors(containerColor = if (selected) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent),
                        modifier = Modifier.combinedClickable(
                            onClick = {
                                when {
                                    sel.isNotEmpty() && !d.isDir -> if (sel.remove(d.id) == null) sel[d.id] = d
                                    d.isDir -> nav.navigate(Routes.phoneDocs(treeUri, d.id, d.name))
                                    viewableHere(d.mime) -> viewing = media.indexOfFirst { it.uri == PhoneFolders.docUri(tree, d.id) }.coerceAtLeast(0)
                                    else -> openDoc(ctx, PhoneFolders.docUri(tree, d.id), d.mime, d.name) { snack.show(it) }
                                }
                            },
                            onLongClick = { if (!d.isDir && sel.remove(d.id) == null) sel[d.id] = d },
                            onLongClickLabel = "Select",
                        ),
                    )
                }
            }
        }
    }
    viewing?.let { start -> PhoneViewer(media, start, onClose = { viewing = null }) }
    choosing?.let { what ->
        Dialog(onDismissRequest = { choosing = null }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
            if (what == "upload") {
                CloudPicker("Upload to Cloud", plural(sel.size, "file"), "Send here", onCancel = { choosing = null }) { lib, at ->
                    val files = sel.values.map { Triple(PhoneFolders.docUri(tree, it.id), it.name, it.size) }
                    FileUploads.add(ctx, lib.id, at, files)
                    snack.show("Sending ${plural(files.size, "file")} to Cloud. You can leave the app.", "See") { nav.navigate(Routes.UPLOADS) }
                    sel.clear()
                    choosing = null
                }
            } else {
                CloudPicker("Keep “$name” backed up", "It goes in a folder named “$name” in the folder you pick", "Back up here", onCancel = { choosing = null }) { lib, at ->
                    val dest = joinPath(at, name)
                    PhoneFolders.setBackup(ctx, treeUri, lib.id, lib.name, dest)
                    picked = PhoneFolders.all(ctx).firstOrNull { it.uri == treeUri }
                    choosing = null
                    // Reading a whole folder takes a while when it's big, and waits its turn when a backup
                    // is reading it too: off the screen's thread, and to the end even if this screen is left.
                    val app = ctx.applicationContext
                    app.graph.scope.launch {
                        val n = withContext(Dispatchers.IO) { PhoneFolders.queueChanges(app) }
                        withContext(Dispatchers.Main) { FileUploads.start(app) }
                        snack.show("“$name” backs up to ${lib.name}/$dest. ${if (n > 0) "Sending ${plural(n, "file")} now; then" else "From now on,"} new and changed files go up on the backup schedule.")
                    }
                }
            }
        }
    }
}

/** Opens a document on this phone in whatever app handles it ([say] tells when none does). */
private fun openDoc(ctx: Context, uri: Uri, mime: String, name: String, say: (String) -> Unit) {
    val intent = Intent(Intent.ACTION_VIEW).setDataAndType(uri, mime.ifEmpty { "*/*" }).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    try {
        ctx.startActivity(Intent.createChooser(intent, "Open “$name” with").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    } catch (_: ActivityNotFoundException) {
        say("No app on this phone opens this kind of file.")
    }
}
