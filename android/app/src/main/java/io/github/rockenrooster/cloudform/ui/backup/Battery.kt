package io.github.rockenrooster.cloudform.ui.backup

import android.annotation.SuppressLint
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.outlined.RadioButtonUnchecked
import androidx.compose.material3.Checkbox
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.lifecycle.compose.LifecycleResumeEffect
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens

/** A manual step from dontkillmyapp.com; `intents` are tried in order, then the app's settings page. */
private class OemStep(val id: String, val title: String, val body: String, val intents: List<Intent> = emptyList())

private fun component(pkg: String, cls: String) = Intent().setComponent(ComponentName(pkg, cls))

private class Oem(val name: String, val slug: String, val steps: List<OemStep>)

/** Vendor-specific background limits (dontkillmyapp.com), detected from Build.MANUFACTURER. */
private fun oem(): Oem? = when (Build.MANUFACTURER.lowercase()) {
    "oneplus", "oppo", "realme" -> Oem(
        "OnePlus, OPPO and realme (OxygenOS / ColorOS)", Build.MANUFACTURER.lowercase(),
        listOf(
            OemStep(
                "oem-background", "Allow background activity",
                "App info → Battery: choose \"Allow background activity\" (or Unrestricted). This setting can switch itself back after system updates, so check it again if backups stall.",
            ),
            OemStep(
                "oem-autolaunch", "Turn on auto-launch",
                "Settings → Apps → Auto launch: switch CloudForm on, so it can start after a restart.",
                listOf(
                    component("com.oplus.safecenter", "com.oplus.safecenter.startupapp.StartupAppListActivity"),
                    component("com.coloros.safecenter", "com.coloros.safecenter.startupapp.StartupAppListActivity"),
                    component("com.coloros.safecenter", "com.coloros.safecenter.permission.startup.StartupAppListActivity"),
                    component("com.oneplus.security", "com.oneplus.security.chainlaunch.view.ChainLaunchAppListActivity"),
                ),
            ),
            OemStep("oem-lock", "Lock CloudForm in Recents", "Open Recents, tap the menu on CloudForm's card (or swipe it down) and choose Lock, so clearing apps doesn't stop it."),
        ),
    )
    "samsung" -> Oem(
        "Samsung (One UI)", "samsung",
        listOf(
            OemStep(
                "oem-never-sleep", "Add to \"Never sleeping apps\"",
                "Settings → Battery → Background usage limits → Never sleeping apps → add CloudForm.",
                listOf(component("com.samsung.android.lool", "com.samsung.android.sm.battery.ui.BatteryActivity")),
            ),
        ),
    )
    "xiaomi", "redmi", "poco" -> Oem(
        "Xiaomi (MIUI / HyperOS)", "xiaomi",
        listOf(
            OemStep(
                "oem-autostart", "Turn on Autostart", "Security → Permissions → Autostart: switch CloudForm on.",
                listOf(component("com.miui.securitycenter", "com.miui.permcenter.autostart.AutoStartManagementActivity")),
            ),
            OemStep("oem-saver", "Battery saver: No restrictions", "App info → Battery saver → No restrictions."),
            OemStep("oem-lock", "Lock CloudForm in Recents", "Open Recents, long-press CloudForm's card and tap the lock."),
        ),
    )
    "huawei", "honor" -> Oem(
        "Huawei and Honor (EMUI)", Build.MANUFACTURER.lowercase(),
        listOf(
            OemStep(
                "oem-launch", "App launch: manage manually",
                "Settings → Battery → App launch → CloudForm: turn off \"Manage automatically\" and allow all three options.",
                listOf(
                    component("com.huawei.systemmanager", "com.huawei.systemmanager.startupmgr.ui.StartupNormalAppListActivity"),
                    component("com.huawei.systemmanager", "com.huawei.systemmanager.optimize.process.ProtectActivity"),
                ),
            ),
        ),
    )
    else -> null
}

private fun appDetails(ctx: Context) =
    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${ctx.packageName}"))

private fun launchFirst(ctx: Context, intents: List<Intent>) {
    for (i in intents + appDetails(ctx)) {
        if (runCatching { ctx.startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }.isSuccess) return
    }
}

@SuppressLint("BatteryLife") // a sideloaded backup app is exactly the case this exemption exists for
private fun requestExemption(ctx: Context) = launchFirst(
    ctx,
    listOf(
        Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${ctx.packageName}")),
        Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS),
    ),
)

fun isBatteryExempt(ctx: Context) = ctx.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(ctx.packageName)

/** The battery checklist: the system exemption plus the phone maker's own switches. */
@Composable
fun BatteryChecklist(modifier: Modifier = Modifier) {
    val ctx = LocalContext.current
    val settings = ctx.graph.settings
    var exempt by remember { mutableStateOf(isBatteryExempt(ctx)) }
    LifecycleResumeEffect(Unit) {
        exempt = isBatteryExempt(ctx)
        onPauseOrDispose { }
    }
    val vendor = remember { oem() }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Tokens.Space.md)) {
        Text(
            "Android and many phone makers stop apps in the background to save battery. These steps keep CloudForm " +
                "running so new photos back up on their own. CloudForm warns you if backups stall for 3 days.",
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        CheckCard(
            done = exempt,
            title = "Let CloudForm run in the background",
            body = if (exempt) "Done: battery optimisation is off for CloudForm." else "Turns off battery optimisation for CloudForm only. Uploads run in short bursts, mostly on Wi-Fi.",
            action = if (exempt) null else "Allow",
            onAction = { requestExemption(ctx) },
        )
        if (vendor != null) {
            Text("On ${vendor.name}", style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(top = Tokens.Space.sm))
            vendor.steps.forEach { step ->
                val done = step.id in settings.batteryDone
                CheckCard(
                    done = done,
                    title = step.title,
                    body = step.body,
                    action = "Open settings",
                    onAction = { launchFirst(ctx, step.intents) },
                    onToggle = { settings.batteryDone = if (done) settings.batteryDone - step.id else settings.batteryDone + step.id },
                )
            }
        }
        TextButton(onClick = {
            runCatching {
                ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("https://dontkillmyapp.com/" + (vendor?.slug ?: ""))).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            }
        }) { Text("Why this matters (dontkillmyapp.com)") }
    }
}

@Composable
private fun CheckCard(done: Boolean, title: String, body: String, action: String?, onAction: () -> Unit, onToggle: (() -> Unit)? = null) {
    val extra = LocalExtraColors.current
    OutlinedCard(Modifier.fillMaxWidth()) {
        // One step, one stop for TalkBack, which reads whether it's done with its words (the button
        // stays a stop of its own). A step the user ticks is one checkbox: the whole card ticks it.
        val step = if (onToggle != null) Modifier.toggleable(done, role = Role.Checkbox) { onToggle() } else Modifier.semantics(mergeDescendants = true) {}
        Row(step.padding(Tokens.Space.md), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.md)) {
            if (onToggle != null) {
                Checkbox(checked = done, onCheckedChange = null, modifier = Modifier.minimumInteractiveComponentSize())
            } else {
                Icon(
                    if (done) Icons.Filled.CheckCircle else Icons.Outlined.RadioButtonUnchecked,
                    if (done) "Done" else "Not done",
                    tint = if (done) extra.success else MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(top = Tokens.Space.xxs),
                )
            }
            Column(Modifier.weight(1f)) {
                Text(title, style = MaterialTheme.typography.titleMedium)
                Text(body, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (action != null) {
                    FilledTonalButton(onClick = onAction, modifier = Modifier.padding(top = Tokens.Space.sm).align(Alignment.Start)) { Text(action) }
                }
            }
        }
    }
}
