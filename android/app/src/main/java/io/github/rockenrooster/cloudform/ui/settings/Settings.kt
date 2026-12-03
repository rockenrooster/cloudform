package io.github.rockenrooster.cloudform.ui.settings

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
import io.github.rockenrooster.cloudform.ui.CardGroup
import io.github.rockenrooster.cloudform.ui.DangerConfirm
import io.github.rockenrooster.cloudform.ui.GroupHeader
import io.github.rockenrooster.cloudform.ui.Hint
import io.github.rockenrooster.cloudform.ui.ListItem
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.Smoothness
import io.github.rockenrooster.cloudform.ui.backup.foldersSummary
import io.github.rockenrooster.cloudform.ui.formatBytes
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.work.Scheduler
import io.github.rockenrooster.cloudform.work.Updater
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import androidx.compose.ui.unit.dp

private val intervals = listOf("15" to "15 minutes", "60" to "1 hour", "120" to "2 hours", "360" to "6 hours", "1440" to "1 day")

private val qualities = listOf("original" to "Original", "1080" to "1080 px", "1600" to "1600 px", "2160" to "2160 px", "4096" to "4096 px")

private val themes = listOf("dark" to "Dark", "light" to "Light", "system" to "Like the phone")

private fun labelOf(options: List<Pair<String, String>>, key: String) = options.firstOrNull { it.first == key }?.second ?: key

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

/** Settings: who's signed in, then one row per page, then signing out. */
@Composable
fun SettingsScreen() {
    val ctx = LocalContext.current
    val g = ctx.graph
    val s = g.settings
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    val device by g.backup.device.collectAsStateWithLifecycle()
    val update by Updater.state.collectAsStateWithLifecycle()
    // Fresh from the PC: this phone's name there, and whether it's an admin's (the PC's parts of Storage and About).
    LaunchedEffect(Unit) { runCatching { g.backup.refreshDevice() } }
    var confirmSignOut by remember { mutableStateOf(false) }

    Page("Settings") {
        // Who and where.
        Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.large, modifier = Modifier.fillMaxWidth().padding(horizontal = Tokens.Space.md, vertical = Tokens.Space.sm)) {
            Row(Modifier.padding(Tokens.Space.lg), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.md)) {
                Box(Modifier.size(48.dp).background(MaterialTheme.colorScheme.primaryContainer, CircleShape), contentAlignment = Alignment.Center) {
                    Text(
                        s.userName.trim().take(1).uppercase().ifEmpty { "?" },
                        style = MaterialTheme.typography.titleLarge, color = MaterialTheme.colorScheme.onPrimaryContainer,
                    )
                }
                Column(Modifier.weight(1f)) {
                    Text(s.userName.ifEmpty { "Signed in" }, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(
                        "${s.serverName.ifEmpty { "Cloudform" }} · ${s.serverUrl.substringAfter("://")}",
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                    device?.deviceName?.let {
                        Text("This phone: $it", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
        CardGroup {
            NavRow(
                Icons.Outlined.CloudSync, "Backup",
                (if (s.backupMobileData) "Wi-Fi or mobile data" else "Wi-Fi only") + " · " + foldersSummary(s),
            ) { nav.navigate("settings/backup") }
            NavRow(
                Icons.Outlined.Image, "Viewing",
                "${labelOf(qualities, s.qualityWifi)} on Wi-Fi · ${labelOf(qualities, s.qualityMobile)} on mobile data",
            ) { nav.navigate("settings/viewing") }
            NavRow(Icons.Outlined.Palette, "Appearance", labelOf(themes, s.theme)) { nav.navigate("settings/appearance") }
            NavRow(Icons.Outlined.Storage, "Storage", "Space on this phone" + (if (device?.admin == true) " and your PC" else "") + ", and the Trash") { nav.navigate("settings/storage") }
            NavRow(
                Icons.Outlined.Info, "About and updates",
                "Cloudform ${BuildConfig.VERSION_NAME}" + when (update) {
                    is Updater.State.Available, is Updater.State.Ready, is Updater.State.Confirm -> " · update ready"
                    else -> ""
                },
            ) { nav.navigate("settings/about") }
        }
        Spacer(Modifier.height(Tokens.Space.sm))
        CardGroup {
            ListItem(
                headlineContent = { Text("Sign out of this phone", color = LocalExtraColors.current.danger) },
                supportingContent = { Text("Photos already on your PC stay there.") },
                leadingContent = { Icon(Icons.AutoMirrored.Outlined.Logout, null, tint = LocalExtraColors.current.danger) },
                modifier = Modifier.clickable { confirmSignOut = true },
            )
        }
    }
    if (confirmSignOut) {
        DangerConfirm(
            title = "Sign out?",
            text = "This phone stops backing up until you pair it again. Nothing is deleted on your PC or this phone.",
            confirm = "Sign out",
            onConfirm = {
                confirmSignOut = false
                scope.launch { g.session.signOut() }
            },
            onDismiss = { confirmSignOut = false },
        )
    }
}

/** One page of Settings, by its route's name. */
@Composable
fun SettingsPage(page: String) {
    when (page) {
        "backup" -> BackupPage()
        "viewing" -> ViewingPage()
        "appearance" -> AppearancePage()
        "storage" -> StoragePage()
        else -> AboutPage()
    }
}

@Composable
private fun BackupPage() {
    val ctx = LocalContext.current
    val s = ctx.graph.settings
    val nav = LocalNav.current
    Page("Backup") {
        GroupHeader("When")
        CardGroup {
            Toggle("Back up over mobile data", "Off: backups wait for Wi-Fi.", s.backupMobileData) {
                s.backupMobileData = it
                Scheduler.reschedule(ctx)
            }
            Toggle("Only while charging", "Saves battery during big first backups. Back up now still runs any time.", s.backupChargingOnly) {
                s.backupChargingOnly = it
                Scheduler.reschedule(ctx)
            }
            DropdownRow("Also check for new photos every", intervals, s.backupEveryMinutes.toString()) {
                s.backupEveryMinutes = it.toInt()
                Scheduler.ensure(ctx)
            }
        }
        Hint(
            "New photos back up a minute or two after you take them, and anything waiting starts as soon as " +
                (if (s.backupMobileData) "the phone is online" else "Wi-Fi connects") +
                (if (s.backupChargingOnly) " and the phone charges" else "") + ". The check catches anything missed.",
        )
        GroupHeader("What")
        CardGroup {
            NavRow(Icons.Outlined.CloudSync, "Backup status", "What's backed up, what's waiting, and why") { nav.navigate("backup") }
            NavRow(Icons.Outlined.Folder, "Phone folders", foldersSummary(s)) { nav.navigate("phone-folders") }
            NavRow(Icons.Outlined.BatteryChargingFull, "Battery checklist", "Keep your phone from stopping backups") { nav.navigate("battery") }
        }
    }
}

@Composable
private fun ViewingPage() {
    val s = LocalContext.current.graph.settings
    Page("Viewing") {
        GroupHeader("Photo quality")
        CardGroup {
            DropdownRow("On Wi-Fi", qualities, s.qualityWifi) { s.qualityWifi = it }
            DropdownRow("On mobile data", qualities, s.qualityMobile) { s.qualityMobile = it }
        }
        Hint("Original is the file as it is on your PC; the others are made to fit the screen and load faster. Videos always play at full quality, straight from your PC.")
        GroupHeader("Preloading")
        CardGroup {
            Steps("On Wi-Fi", s.prefetchWifi) { s.prefetchWifi = it }
            Steps("On mobile data", s.prefetchMobile) { s.prefetchMobile = it }
        }
        Hint("When you swipe through photos, the ones next to the one you're looking at load in advance, so they show at once. More uses more data; Off loads each photo when you reach it.")
    }
}

@Composable
private fun AppearancePage() {
    val s = LocalContext.current.graph.settings
    Page("Appearance") {
        GroupHeader("Theme")
        CardGroup {
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(Tokens.Space.md)) {
                themes.forEachIndexed { i, (key, label) ->
                    SegmentedButton(
                        selected = s.theme == key,
                        onClick = { s.theme = key },
                        shape = SegmentedButtonDefaults.itemShape(i, themes.size),
                        icon = { SegmentedButtonDefaults.Icon(s.theme == key) },
                    ) { Text(label, maxLines = 1) }
                }
            }
        }
        Hint("Like the phone follows the phone's own dark theme setting, day and night.")
    }
}

@Composable
private fun StoragePage() {
    val g = LocalContext.current.graph
    val nav = LocalNav.current
    val device by g.backup.device.collectAsStateWithLifecycle()
    Page("Storage") {
        GroupHeader("On this phone")
        CardGroup { AppStorage() }
        if (device?.admin == true) {
            GroupHeader("On your PC")
            CardGroup { PcCacheUsage() }
        }
        GroupHeader("Trash")
        CardGroup {
            NavRow(Icons.Outlined.Delete, "Trash", "Put back photos and files you deleted") { nav.navigate("trash") }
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
        Hint("Updates install by themselves: your PC at night, then this phone after it.")
        // One button for both: the phone's app and, for an admin, Cloudform on the PC.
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
        Text("Cloudform ${BuildConfig.VERSION_NAME}", style = MaterialTheme.typography.titleMedium)
        when (val st = state) {
            is Updater.State.Available -> {
                Text("Version ${st.update.versionName} is ready (${formatBytes(st.update.size.toLong())}).")
                Button(enabled = tapped != st, onClick = { tapped = st; scope.launch { Updater.downloadAndInstall(ctx, st.update, byUser = true) } }) {
                    Icon(Icons.Outlined.SystemUpdate, null)
                    Text("  Update now")
                }
            }
            is Updater.State.Downloading -> {
                Text("Downloading ${st.update.versionName}…")
                LinearProgressIndicator(progress = { if (st.total > 0) st.done.toFloat() / st.total else 0f }, modifier = Modifier.fillMaxWidth())
            }
            is Updater.State.Ready -> {
                Text("Version ${st.update.versionName} is downloaded. It installs when you leave the app, or now:")
                Button(enabled = tapped != st, onClick = { tapped = st; scope.launch { Updater.downloadAndInstall(ctx, st.update, byUser = true) } }) {
                    Icon(Icons.Outlined.SystemUpdate, null)
                    Text("  Restart and update")
                }
            }
            Updater.State.Installing -> Text("Installing… Cloudform closes for a moment; tap the notification to open it again.")
            is Updater.State.Confirm -> {
                Text((st.update?.let { "Version ${it.versionName}" } ?: "An update") + " is downloaded and waits for your OK to install.")
                Button(onClick = { Updater.confirm(ctx) }) {
                    Icon(Icons.Outlined.SystemUpdate, null)
                    Text("  Install")
                }
            }
            Updater.State.NeedsPermission -> {
                Text("Android needs your OK once before Cloudform can update itself.")
                Button(onClick = { ctx.startActivity(Updater.unknownSourcesIntent(ctx)) }) { Text("Allow updates") }
            }
            Updater.State.Checking -> Text("Checking…", color = muted)
            Updater.State.UpToDate -> Text("You have the newest version.", color = muted)
            is Updater.State.Failed -> Text(st.message, color = LocalExtraColors.current.warning)
            Updater.State.Idle -> Text("Updates itself after your PC updates.", color = muted)
        }
    }
}

/** Admins: the PC's Cloudform version, and updating it from here (it restarts into the new one). [check] > 0 asks again. */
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
                        message = "Your PC is on Cloudform ${now.current} now."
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
        Text("Cloudform on your PC", style = MaterialTheme.typography.titleMedium)
        when {
            installing || u?.state == "installing" -> Text("Updating your PC… Cloudform there restarts in a moment.")
            u == null || busy -> if (message == null) Text("Checking…", color = muted)
            u.state == "downloading" -> Text("Downloading ${u.latest ?: "the new version"} on your PC…", color = muted)
            u.latest != null -> {
                Text("Version ${u.latest} is ready for your PC (it has ${u.current}). It installs by itself at night, or now:")
                Button(onClick = { install() }, enabled = !busy && u.supervised) {
                    Icon(Icons.Outlined.SystemUpdate, null)
                    Text("  Update your PC now")
                }
            }
            u.state == "failed" -> Text(u.lastError ?: "The last update check didn't work.", color = LocalExtraColors.current.warning)
            else -> Text("Version ${u.current} · up to date", color = muted)
        }
        if (u != null && !u.supervised) {
            Text("Cloudform on your PC was started by hand, so it can't update itself.", style = MaterialTheme.typography.bodySmall, color = muted)
        }
        message?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
    }
}

/** A row that opens another page: icon, name, what's set there now, and a chevron. */
@Composable
private fun NavRow(icon: ImageVector, title: String, summary: String, onClick: () -> Unit) {
    ListItem(
        headlineContent = { Text(title) },
        supportingContent = { Text(summary, maxLines = 2, overflow = TextOverflow.Ellipsis) },
        leadingContent = { Icon(icon, null, tint = MaterialTheme.colorScheme.primary) },
        trailingContent = { Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, null, tint = MaterialTheme.colorScheme.onSurfaceVariant) },
        modifier = Modifier.clickable(onClick = onClick),
    )
}

@Composable
private fun Toggle(title: String, body: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    ListItem(
        headlineContent = { Text(title) },
        supportingContent = { Text(body) },
        trailingContent = { Switch(checked = checked, onCheckedChange = onChange) },
        modifier = Modifier.clickable(role = Role.Switch) { onChange(!checked) },
    )
}

/** One choice out of a few: the current one on the right; tapping the row opens the list. */
@Composable
private fun DropdownRow(title: String, options: List<Pair<String, String>>, value: String, onPick: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    ListItem(
        headlineContent = { Text(title) },
        trailingContent = {
            Box {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(labelOf(options, value), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                    Icon(Icons.Filled.ArrowDropDown, null, tint = MaterialTheme.colorScheme.primary)
                }
                DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                    options.forEach { (key, label) ->
                        DropdownMenuItem(
                            text = { Text(label) },
                            trailingIcon = { if (key == value) Icon(Icons.Filled.Check, "In use") },
                            onClick = {
                                open = false
                                onPick(key)
                            },
                        )
                    }
                }
            }
        },
        modifier = Modifier.clickable(role = Role.DropdownList) { open = true },
    )
}

@Composable
private fun Steps(title: String, value: Int, onChange: (Int) -> Unit) {
    Column(Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.sm)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(title, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
            Text(
                if (value == 0) "Off" else "$value photo${if (value == 1) "" else "s"} each side",
                style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary,
            )
        }
        Slider(value = value.toFloat(), onValueChange = { onChange(it.toInt()) }, valueRange = 0f..5f, steps = 4)
    }
}
