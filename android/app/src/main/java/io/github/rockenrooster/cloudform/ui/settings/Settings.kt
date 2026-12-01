package io.github.rockenrooster.cloudform.ui.settings

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.outlined.Logout
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.BatteryChargingFull
import androidx.compose.material.icons.outlined.CloudSync
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.SystemUpdate
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.rockenrooster.cloudform.BuildConfig
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.ServerUpdate
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.DangerConfirm
import io.github.rockenrooster.cloudform.ui.LocalNav
import io.github.rockenrooster.cloudform.ui.backup.foldersSummary
import io.github.rockenrooster.cloudform.ui.Smoothness
import io.github.rockenrooster.cloudform.ui.formatBytes
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.work.Scheduler
import io.github.rockenrooster.cloudform.work.Updater
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private val intervals = listOf("15" to "15 min", "60" to "1 hour", "120" to "2 hours", "360" to "6 hours", "1440" to "1 day")

private val qualities = listOf("original" to "Original", "1080" to "1080 px", "1600" to "1600 px", "2160" to "2160 px", "4096" to "4096 px")

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen() {
    val ctx = LocalContext.current
    val g = ctx.graph
    val s = g.settings
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    val device by g.backup.device.collectAsStateWithLifecycle()
    // Fresh from the PC: whether this is an admin's phone (the PC section) and its name.
    LaunchedEffect(Unit) { runCatching { g.backup.refreshDevice() } }
    var confirmSignOut by remember { mutableStateOf(false) }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Settings") },
                navigationIcon = { IconButton(onClick = { nav.popBackStack() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
            )
        },
    ) { pad ->
        Column(Modifier.fillMaxSize().padding(pad).verticalScroll(rememberScrollState())) {
            Section("Server")
            ListItem(
                headlineContent = { Text(s.serverName.ifEmpty { "Cloudform" }) },
                supportingContent = { Text("${s.serverUrl}\nSigned in as ${s.userName}" + (device?.deviceName?.let { " · this phone is “$it”" } ?: "")) },
            )

            Section("Backup")
            Toggle("Back up over mobile data", "Off: backups wait for Wi-Fi.", s.backupMobileData) {
                s.backupMobileData = it
                Scheduler.reschedule(ctx)
            }
            Toggle("Only while charging", "Saves battery during big first backups. Back up now still runs any time.", s.backupChargingOnly) {
                s.backupChargingOnly = it
                Scheduler.reschedule(ctx)
            }
            Choice("Also check for new photos every", intervals, s.backupEveryMinutes.toString()) {
                s.backupEveryMinutes = it.toInt()
                Scheduler.ensure(ctx)
            }
            Text(
                "New photos back up a minute or two after you take them, and anything waiting starts as soon as " +
                    (if (s.backupMobileData) "the phone is online" else "Wi-Fi connects") +
                    (if (s.backupChargingOnly) " and the phone charges" else "") + ". This check catches anything missed.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.xs),
            )
            Link(Icons.Outlined.CloudSync, "Backup status", "What's backed up, what's waiting, and why") { nav.navigate("backup") }
            Link(Icons.Outlined.Folder, "Phone folders", foldersSummary(s)) { nav.navigate("phone-folders") }
            Link(Icons.Outlined.BatteryChargingFull, "Battery checklist", "Keep your phone from stopping backups") { nav.navigate("battery") }
            Link(Icons.Outlined.Delete, "Trash", "Put back photos you deleted") { nav.navigate("trash") }

            Section("Viewing")
            Choice("Photos on Wi-Fi", qualities, s.qualityWifi) { s.qualityWifi = it }
            Choice("Photos on mobile data", qualities, s.qualityMobile) { s.qualityMobile = it }
            Steps("Preload on Wi-Fi", s.prefetchWifi) { s.prefetchWifi = it }
            Steps("Preload on mobile data", s.prefetchMobile) { s.prefetchMobile = it }
            Text(
                "When you swipe through photos, the ones next to the one you're looking at load in advance, " +
                    "so they show at once. More uses more data; Off loads each photo when you reach it. " +
                    "Videos always play at full quality, straight from your PC.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.xs),
            )
            Choice("Theme", listOf("dark" to "Dark", "light" to "Light", "system" to "Like the phone"), s.theme) { s.theme = it }

            Section("App")
            AppUpdates()

            Section("Storage on this phone")
            AppStorage()

            if (device?.admin == true) {
                Section("Cloudform on your PC")
                PcUpdates()
                PcCacheUsage()
            }

            HorizontalDivider(Modifier.padding(vertical = Tokens.Space.md))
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

@Composable
private fun AppUpdates() {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val state by Updater.state.collectAsStateWithLifecycle()
    var tapped by remember { mutableStateOf<Updater.State?>(null) } // the state a button was pressed in
    LaunchedEffect(state) { if (state != tapped) tapped = null } // it moved on: the next offer is tappable again
    Column(Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
        Text("Cloudform ${BuildConfig.VERSION_NAME}", style = MaterialTheme.typography.titleMedium)
        if (Smoothness.frames > 0) {
            Text(
                "Smoothness this session: %.1f%% of %,d frames on time".format(Smoothness.onTime, Smoothness.frames),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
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
                LinearProgressIndicator(progress = { if (st.total > 0) st.done.toFloat() / st.total else 0f })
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
            Updater.State.Checking -> Text("Checking…", color = MaterialTheme.colorScheme.onSurfaceVariant)
            Updater.State.UpToDate -> Text("You have the newest version.", color = MaterialTheme.colorScheme.onSurfaceVariant)
            is Updater.State.Failed -> Text(st.message, color = LocalExtraColors.current.warning)
            Updater.State.Idle -> Text("Updates install by themselves after your PC updates.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (state !is Updater.State.Downloading && state != Updater.State.Installing) {
            OutlinedButton(enabled = state != Updater.State.Checking, onClick = { scope.launch { Updater.check(ctx) } }) { Text("Check for updates") }
        }
    }
}

/** Admins: the PC's Cloudform version, and updating it from here (it restarts into the new one). */
@Composable
private fun PcUpdates() {
    val ctx = LocalContext.current
    val g = ctx.graph
    val scope = rememberCoroutineScope()
    var st by remember { mutableStateOf<ServerUpdate?>(null) }
    var busy by remember { mutableStateOf(false) }
    var installing by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(Unit) {
        try {
            st = g.core.serverUpdate()
        } catch (e: FfiException) {
            g.session.check(e)
            message = e.plain()
        }
    }

    fun check() {
        busy = true
        message = null
        scope.launch {
            try {
                st = g.core.serverUpdateCheck()
            } catch (e: FfiException) {
                g.session.check(e)
                message = e.plain()
            } finally {
                busy = false
            }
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

    Column(Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
        val u = st
        val muted = MaterialTheme.colorScheme.onSurfaceVariant
        when {
            installing || u?.state == "installing" -> Text("Updating your PC… Cloudform there restarts in a moment.")
            u == null -> if (message == null) Text("Checking…", color = muted)
            u.state == "downloading" -> Text("Downloading ${u.latest ?: "the new version"} on your PC…", color = muted)
            u.latest != null -> {
                Text("Version ${u.latest} is ready for your PC (it has ${u.current}). It installs by itself at night, or now:")
                Button(onClick = { install() }, enabled = !busy && u.supervised) {
                    Icon(Icons.Outlined.SystemUpdate, null)
                    Text("  Update your PC now")
                }
            }
            u.state == "failed" -> Text(u.lastError ?: "The last update check didn't work.", color = LocalExtraColors.current.warning)
            else -> Text("Cloudform ${u.current} · up to date", color = muted)
        }
        if (u != null && !u.supervised) {
            Text("Cloudform on your PC was started by hand, so it can't update itself.", style = MaterialTheme.typography.bodySmall, color = muted)
        }
        message?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
        if (!installing) {
            OutlinedButton(onClick = { check() }, enabled = !busy) { Text("Check for updates") }
        }
    }
}

@Composable
private fun Section(title: String) {
    Text(
        title,
        style = MaterialTheme.typography.labelLarge,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier.padding(start = Tokens.Space.lg, top = Tokens.Space.xl, bottom = Tokens.Space.xs).semantics { heading() },
    )
}

@Composable
private fun Toggle(title: String, body: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    ListItem(
        headlineContent = { Text(title) },
        supportingContent = { Text(body) },
        trailingContent = { Switch(checked = checked, onCheckedChange = onChange) },
        modifier = Modifier.clickable { onChange(!checked) },
    )
}

@Composable
private fun Link(icon: androidx.compose.ui.graphics.vector.ImageVector, title: String, body: String, onClick: () -> Unit) {
    ListItem(
        headlineContent = { Text(title) },
        supportingContent = { Text(body) },
        leadingContent = { Icon(icon, null) },
        modifier = Modifier.clickable(onClick = onClick),
    )
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Choice(title: String, options: List<Pair<String, String>>, value: String, onPick: (String) -> Unit) {
    Column(Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.sm)) {
        Text(title, style = MaterialTheme.typography.bodyLarge)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
            options.forEach { (key, label) ->
                FilterChip(selected = value == key, onClick = { onPick(key) }, label = { Text(label) })
            }
        }
    }
}

@Composable
private fun Steps(title: String, value: Int, onChange: (Int) -> Unit) {
    Column(Modifier.padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.xs)) {
        Text(
            "$title: " + if (value == 0) "Off" else "$value photo${if (value == 1) "" else "s"} each side",
            style = MaterialTheme.typography.bodyLarge,
        )
        Slider(value = value.toFloat(), onValueChange = { onChange(it.toInt()) }, valueRange = 0f..5f, steps = 4)
    }
}
