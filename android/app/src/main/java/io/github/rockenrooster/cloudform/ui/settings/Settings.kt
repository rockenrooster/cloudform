package io.github.rockenrooster.cloudform.ui.settings

import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.outlined.Logout
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.outlined.BatteryChargingFull
import androidx.compose.material.icons.outlined.CloudSync
import androidx.compose.material.icons.outlined.DarkMode
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.Palette
import androidx.compose.material.icons.outlined.Speed
import androidx.compose.material.icons.outlined.Storage
import androidx.compose.material.icons.outlined.SystemUpdate
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.rockenrooster.cloudform.BuildConfig
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.ServerUpdate
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.ui.CardGroup
import io.github.rockenrooster.cloudform.ui.DangerConfirm
import io.github.rockenrooster.cloudform.ui.GroupHeader
import io.github.rockenrooster.cloudform.ui.Hint
import io.github.rockenrooster.cloudform.ui.ListItem
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.Smoothness
import io.github.rockenrooster.cloudform.ui.backup.foldersSummary
import io.github.rockenrooster.cloudform.text.formatBytes
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.work.Scheduler
import io.github.rockenrooster.cloudform.work.Updater
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import androidx.compose.ui.unit.dp
import io.github.rockenrooster.cloudform.ui.IconLabel
import io.github.rockenrooster.cloudform.ui.NavRow
import io.github.rockenrooster.cloudform.ui.Toggle
import io.github.rockenrooster.cloudform.ui.DropdownRow
import io.github.rockenrooster.cloudform.ui.labelOf
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material.icons.outlined.PlayArrow
import androidx.compose.material.icons.outlined.PhoneAndroid
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import io.github.rockenrooster.cloudform.ui.backup.rememberBackupHeadline
import io.github.rockenrooster.cloudform.ui.backup.image
import io.github.rockenrooster.cloudform.ui.backup.toneColor
import io.github.rockenrooster.cloudform.work.BackupHeadline
import io.github.rockenrooster.cloudform.ui.LinkBadge
import io.github.rockenrooster.cloudform.ui.LinkRow
import io.github.rockenrooster.cloudform.ui.Routes
import io.github.rockenrooster.cloudform.ui.rememberLink
import io.github.rockenrooster.cloudform.data.Link
import io.github.rockenrooster.cloudform.ui.theme.ThemeMode
import io.github.rockenrooster.cloudform.text.plural

private val qualities = listOf("original" to "Original", "1080" to "1080 px", "1600" to "1600 px", "2160" to "2160 px", "4096" to "4096 px")

private val themes = ThemeMode.entries.map { it.key to it.label }

/** A settings page: a title, back, and its groups, scrolling under a bar that tints once it does. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Page(title: String, content: @Composable ColumnScope.() -> Unit) {
    val nav = LocalNav.current
    val bar = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        modifier = Modifier.nestedScroll(bar.nestedScrollConnection),
        topBar = {
            TopAppBar(
                title = { Text(title) },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
                scrollBehavior = bar,
            )
        },
    ) { pad ->
        Column(
            Modifier.fillMaxSize().padding(pad).verticalScroll(rememberScrollState()).padding(bottom = Tokens.Space.xl),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.xs),
            content = content,
        )
    }
}

/**
 * Account: who's signed in, the backup at a glance (Back up now right there), what's on this phone
 * and in the Trash, then the settings, then signing out. Every tab's account button opens it.
 */
@Composable
fun AccountScreen() {
    val ctx = LocalContext.current
    val g = ctx.graph
    val s = g.settings
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    val device by g.backup.device.collectAsStateWithLifecycle()
    val update by Updater.state.collectAsStateWithLifecycle()
    val running by g.backup.running.collectAsStateWithLifecycle()
    val headline = rememberBackupHeadline()
    // Fresh from the PC: this phone's name there, and whether it's an admin's (the PC's parts of Storage and About).
    LaunchedEffect(Unit) { runCatching { g.backup.refreshDevice() } }
    var confirmSignOut by rememberSaveable { mutableStateOf(false) }

    Page("Account") {
        // Who and where.
        Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.large, modifier = Modifier.fillMaxWidth().padding(horizontal = Tokens.Space.md, vertical = Tokens.Space.sm)) {
            Column {
                Row(Modifier.padding(Tokens.Space.lg), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.md)) {
                    Initial(s.userName, 48.dp, MaterialTheme.typography.titleLarge)
                    Column(Modifier.weight(1f)) {
                        Text(s.userName.ifEmpty { "Signed in" }, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(
                            s.serverName.ifEmpty { "CloudForm" },
                            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                        device?.deviceName?.let {
                            Text("This phone: $it", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
                LinkRow(Modifier.padding(start = Tokens.Space.lg, end = Tokens.Space.sm, bottom = Tokens.Space.sm))
            }
        }
        // The backup at a glance: the card opens Backup; Back up now works from here.
        Surface(
            onClick = { nav.navigate(Routes.BACKUP) },
            color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.large,
            modifier = Modifier.fillMaxWidth().padding(horizontal = Tokens.Space.md),
        ) {
            Column(Modifier.padding(Tokens.Space.lg), verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.md)) {
                    Icon(headline.image, null, tint = toneColor(headline.tone))
                    Column(Modifier.weight(1f)) {
                        Text(headline.title, style = MaterialTheme.typography.titleMedium)
                        Text(headline.detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    }
                    Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                val p = headline.progress
                when {
                    p != null -> LinearProgressIndicator(progress = { p }, modifier = Modifier.fillMaxWidth())
                    headline.tone == BackupHeadline.Tone.Busy -> LinearProgressIndicator(Modifier.fillMaxWidth())
                }
                Button(enabled = !running, onClick = { Scheduler.backUpNow(ctx) }) { IconLabel(Icons.Outlined.PlayArrow, "Back up now") }
            }
        }
        CardGroup(Modifier.padding(top = Tokens.Space.sm)) {
            NavRow(Icons.Outlined.PhoneAndroid, "On this phone", "Free up space") { nav.navigate(Routes.PHONE) }
            NavRow(Icons.Outlined.Delete, "Trash", "Put back photos and files you deleted") { nav.navigate(Routes.TRASH) }
        }
        // Albums this account made: shown to everyone who sees their photos, and changeable by them,
        // only when turned on here (or by an admin in the web app).
        device?.let { d ->
            var share by remember(d.shareAlbums) { mutableStateOf(d.shareAlbums) }
            var edit by remember(d.shareAlbumsEdit) { mutableStateOf(d.shareAlbumsEdit) }
            fun save(sh: Boolean, ed: Boolean) {
                val before = share to edit
                share = sh
                edit = ed
                scope.launch {
                    try {
                        g.core.setAlbumSharing(sh, ed)
                        g.albumsChanged.value++
                        runCatching { g.backup.refreshDevice() }
                    } catch (e: FfiException) {
                        share = before.first
                        edit = before.second
                        g.session.check(e)
                        Toast.makeText(ctx, e.plain(), Toast.LENGTH_LONG).show()
                    }
                }
            }
            GroupHeader("Albums")
            CardGroup {
                Toggle("Share my albums", "Everyone who sees the photos in an album you made sees the album too.", share) { save(it, edit && it) }
                if (share) {
                    Toggle(
                        "Let them change my albums",
                        "They can rename them, pick covers, and add or take out photos, but not delete them.",
                        edit,
                    ) { save(true, it) }
                }
            }
        }
        GroupHeader("Settings")
        CardGroup {
            NavRow(
                Icons.Outlined.Image, "Viewing",
                "${labelOf(qualities, s.qualityWifi)} on Wi-Fi · ${labelOf(qualities, s.qualityMobile)} on mobile data",
            ) { nav.navigate(Routes.settings(SettingsPage.Viewing)) }
            DropdownRow("Theme", themes, s.theme, icon = Icons.Outlined.Palette) { s.theme = it }
            Toggle("Show transfer speed", "Live upload and download speed, in a thin line above the tabs.", s.showSpeed, Icons.Outlined.Speed) { s.showSpeed = it }
            NavRow(Icons.Outlined.Storage, "Storage", "Space on this phone" + if (device?.admin == true) " and your PC" else "") { nav.navigate(Routes.settings(SettingsPage.Storage)) }
            NavRow(
                Icons.Outlined.Info, "About and updates",
                "CloudForm ${BuildConfig.VERSION_NAME}" + when (update) {
                    is Updater.State.Available, is Updater.State.Ready, is Updater.State.Confirm -> " · update ready"
                    else -> ""
                },
            ) { nav.navigate(Routes.settings(SettingsPage.About)) }
        }
        Spacer(Modifier.height(Tokens.Space.sm))
        CardGroup {
            ListItem(
                headlineContent = { Text("Sign out of this phone", color = LocalExtraColors.current.danger) },
                supportingContent = { Text("Photos already in Cloud stay there.") },
                leadingContent = { Icon(Icons.AutoMirrored.Outlined.Logout, null, tint = LocalExtraColors.current.danger) },
                modifier = Modifier.clickable { confirmSignOut = true },
            )
        }
    }
    if (confirmSignOut) {
        DangerConfirm(
            title = "Sign out?",
            text = "This phone stops backing up until you pair it again. Nothing is deleted in Cloud or on this phone.",
            confirm = "Sign out",
            onConfirm = {
                confirmSignOut = false
                scope.launch { g.session.signOut() }
            },
            onDismiss = { confirmSignOut = false },
        )
    }
}

/** The account's initial in a circle. */
@Composable
private fun Initial(name: String, size: Dp, style: TextStyle) {
    Box(Modifier.size(size).background(MaterialTheme.colorScheme.primaryContainer, CircleShape), contentAlignment = Alignment.Center) {
        Text(name.trim().take(1).uppercase().ifEmpty { "?" }, style = style, color = MaterialTheme.colorScheme.onPrimaryContainer)
    }
}

/**
 * Every tab's way to the Account screen: your initial in a circle, with a ring while a backup
 * uploads, a warning dot when something needs you, and whether the PC answers (LinkBadge).
 * Read out as "Account. Connected. Backup: …".
 */
@Composable
fun AccountButton() {
    val g = LocalContext.current.graph
    val nav = LocalNav.current
    val h = rememberBackupHeadline()
    val link = rememberLink()
    val linked = if (link is Link.Connected) "Connected" else if (link.isOffline) "Not connected" else "Connecting"
    IconButton(onClick = { nav.navigate(Routes.ACCOUNT) }, modifier = Modifier.semantics { contentDescription = "Account. $linked. Backup: ${h.title}" }) {
        // Said once, by that description: not the initial ("capital G") or the ring's percent as well.
        Box(Modifier.size(40.dp).clearAndSetSemantics {}, contentAlignment = Alignment.Center) {
            if (h.tone == BackupHeadline.Tone.Busy) {
                val p = h.progress
                if (p != null) CircularProgressIndicator(progress = { p }, Modifier.size(38.dp), strokeWidth = 2.dp)
                else CircularProgressIndicator(Modifier.size(38.dp), strokeWidth = 2.dp)
            }
            Initial(g.settings.userName, 30.dp, MaterialTheme.typography.labelLarge)
            if (h.tone == BackupHeadline.Tone.Problem) {
                Box(
                    // Inside the button's round edge, which cuts off what sticks out.
                    Modifier.align(Alignment.TopEnd).offset((-3).dp, 3.dp).size(12.dp)
                        .background(MaterialTheme.colorScheme.background, CircleShape).padding(2.dp)
                        .background(LocalExtraColors.current.warning, CircleShape),
                )
            }
            LinkBadge(link, Modifier.align(Alignment.BottomEnd).offset((-3).dp, (-3).dp))
        }
    }
}

/** One page of Settings, by its route's name. */
@Composable
fun SettingsPageScreen(page: SettingsPage) {
    when (page) {
        SettingsPage.Viewing -> ViewingPage()
        SettingsPage.Storage -> StoragePage()
        SettingsPage.About -> AboutPage()
    }
}

/** The pages under Account → Settings. */
enum class SettingsPage { Viewing, Storage, About }

@Composable
private fun ViewingPage() {
    val s = LocalContext.current.graph.settings
    Page("Viewing") {
        GroupHeader("Photo quality")
        CardGroup {
            DropdownRow("On Wi-Fi", qualities, s.qualityWifi) { s.qualityWifi = it }
            DropdownRow("On mobile data", qualities, s.qualityMobile) { s.qualityMobile = it }
        }
        Hint("Original is the file as it is in Cloud; the others are made to fit the screen and load faster. Videos always play at full quality, straight from Cloud.")
        GroupHeader("Preloading")
        CardGroup {
            Steps("On Wi-Fi", s.prefetchWifi) { s.prefetchWifi = it }
            Steps("On mobile data", s.prefetchMobile) { s.prefetchMobile = it }
        }
        Hint("When you swipe through photos, the ones next to the one you're looking at load in advance, so they show at once. More uses more data; Off loads each photo when you reach it.")
    }
}

@Composable
private fun StoragePage() {
    val g = LocalContext.current.graph
    val device by g.backup.device.collectAsStateWithLifecycle()
    Page("Storage") {
        GroupHeader("On this phone")
        CardGroup { AppStorage() }
        if (device?.admin == true) {
            GroupHeader("On your PC")
            CardGroup { PcCacheUsage() }
        }
    }
}

@Composable
private fun AboutPage() {
    val ctx = LocalContext.current
    val g = ctx.graph
    val scope = rememberCoroutineScope()
    val device by g.backup.device.collectAsStateWithLifecycle()
    val state by Updater.state.collectAsStateWithLifecycle()
    var pcCheck by remember { mutableIntStateOf(0) }
    val admin = device?.admin == true
    Page("About and updates") {
        GroupHeader("This phone")
        CardGroup { AppUpdates() }
        if (admin) {
            GroupHeader("Your PC")
            CardGroup { PcUpdates(pcCheck) }
        }
        Hint("Updates install by themselves: ${Words.current.pc} at night, then this phone after it.")
        // One button for both: the phone's app and, for an admin, CloudForm on the PC.
        if (state !is Updater.State.Downloading && state != Updater.State.Installing) {
            OutlinedButton(
                enabled = state != Updater.State.Checking,
                onClick = {
                    scope.launch { Updater.check(ctx) }
                    if (admin) pcCheck++
                },
                modifier = Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.sm),
            ) { Text("Check for updates") }
        }
        if (Smoothness.frames > 0) {
            GroupHeader("Diagnostics")
            Hint("Smoothness this session: %.1f%% of %,d frames on time".format(Smoothness.onTime, Smoothness.frames))
        }
    }
}

/** This phone's app: its version and where an update is. */
@Composable
private fun AppUpdates() {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val state by Updater.state.collectAsStateWithLifecycle()
    var tapped by remember { mutableStateOf<Updater.State?>(null) } // the state a button was pressed in
    LaunchedEffect(state) { if (state != tapped) tapped = null } // it moved on: the next offer is tappable again
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Column(Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
        Text("CloudForm ${BuildConfig.VERSION_NAME}", style = MaterialTheme.typography.titleMedium)
        when (val st = state) {
            is Updater.State.Available -> {
                Text("Version ${st.update.versionName} is ready (${formatBytes(st.update.size.toLong())}).")
                Button(enabled = tapped != st, onClick = { tapped = st; scope.launch { Updater.downloadAndInstall(ctx, st.update, byUser = true) } }) {
                    IconLabel(Icons.Outlined.SystemUpdate, "Update now")
                }
            }
            is Updater.State.Downloading -> {
                Text("Downloading ${st.update.versionName}…")
                LinearProgressIndicator(progress = { if (st.total > 0) st.done.toFloat() / st.total else 0f }, modifier = Modifier.fillMaxWidth())
            }
            is Updater.State.Ready -> {
                Text("Version ${st.update.versionName} is downloaded. It installs when you leave the app, or now:")
                Button(enabled = tapped != st, onClick = { tapped = st; scope.launch { Updater.downloadAndInstall(ctx, st.update, byUser = true) } }) {
                    IconLabel(Icons.Outlined.SystemUpdate, "Restart and update")
                }
            }
            Updater.State.Installing -> Text("Installing… CloudForm closes for a moment; tap the notification to open it again.")
            is Updater.State.Confirm -> {
                Text((st.update?.let { "Version ${it.versionName}" } ?: "An update") + " is downloaded and waits for your OK to install.")
                Button(onClick = { Updater.confirm(ctx) }) {
                    IconLabel(Icons.Outlined.SystemUpdate, "Install")
                }
            }
            Updater.State.NeedsPermission -> {
                Text("Android needs your OK once before CloudForm can update itself.")
                Button(onClick = { ctx.startActivity(Updater.unknownSourcesIntent(ctx)) }) { Text("Allow updates") }
            }
            Updater.State.Checking -> Text("Checking…", color = muted)
            Updater.State.UpToDate -> Text("You have the newest version.", color = muted)
            is Updater.State.Failed -> Text(st.message, color = LocalExtraColors.current.warning)
            Updater.State.Idle -> Text("Updates itself after ${Words.current.pc} updates.", color = muted)
        }
    }
}

/** Admins: the PC's CloudForm version, and updating it from here (it restarts into the new one). [check] > 0 asks again. */
@Composable
private fun PcUpdates(check: Int) {
    val g = LocalContext.current.graph
    val scope = rememberCoroutineScope()
    var st by remember { mutableStateOf<ServerUpdate?>(null) }
    var busy by remember { mutableStateOf(false) }
    var installing by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(check) {
        if (check > 0) busy = true
        message = null
        try {
            st = if (check > 0) g.core.serverUpdateCheck() else g.core.serverUpdate()
        } catch (e: FfiException) {
            g.session.check(e)
            message = e.plain()
        } finally {
            busy = false
        }
    }

    fun install() {
        busy = true
        message = null
        scope.launch {
            try {
                val before = st?.current
                st = g.core.serverUpdateInstall()
                installing = true
                // The PC restarts into the new version: wait for it to answer again (up to 3 minutes).
                repeat(60) {
                    delay(3_000)
                    val now = try {
                        g.core.serverUpdate()
                    } catch (e: FfiException) {
                        null
                    }
                    if (now != null && now.current != before && now.state != "installing") {
                        st = now
                        message = "Your PC is on CloudForm ${now.current} now."
                        return@launch
                    }
                }
                message = "Your PC hasn't answered yet. If the new version doesn't start, it goes back to the old one by itself."
            } catch (e: FfiException) {
                g.session.check(e)
                message = e.plain()
            } finally {
                installing = false
                busy = false
            }
        }
    }

    Column(Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
        val u = st
        val muted = MaterialTheme.colorScheme.onSurfaceVariant
        Text("CloudForm on your PC", style = MaterialTheme.typography.titleMedium)
        when {
            installing || u?.state == "installing" -> Text("Updating your PC… CloudForm there restarts in a moment.")
            u == null || busy -> if (message == null) Text("Checking…", color = muted)
            u.state == "downloading" -> Text("Downloading ${u.latest ?: "the new version"} on your PC…", color = muted)
            u.latest != null -> {
                Text("Version ${u.latest} is ready for your PC (it has ${u.current}). It installs by itself at night, or now:")
                Button(onClick = { install() }, enabled = !busy && u.supervised) {
                    IconLabel(Icons.Outlined.SystemUpdate, "Update your PC now")
                }
            }
            u.state == "failed" -> Text(u.lastError ?: "The last update check didn't work.", color = LocalExtraColors.current.warning)
            else -> Text("Version ${u.current} · up to date", color = muted)
        }
        if (u != null && !u.supervised) {
            Text("CloudForm on your PC was started by hand, so it can't update itself.", style = MaterialTheme.typography.bodySmall, color = muted)
        }
        message?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
    }
}

@Composable
private fun Steps(title: String, value: Int, onChange: (Int) -> Unit) {
    Column(Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.sm)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(title, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
            Text(
                if (value == 0) "Off" else "${plural(value, "photo")} each side",
                style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary,
            )
        }
        Slider(value = value.toFloat(), onValueChange = { onChange(it.toInt()) }, valueRange = 0f..5f, steps = 4)
    }
}
