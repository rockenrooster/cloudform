package io.github.rockenrooster.cloudform.ui.onboarding

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.outlined.Notifications
import androidx.compose.material.icons.outlined.Password
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.Place
import androidx.compose.material.icons.outlined.QrCodeScanner
import androidx.compose.material.icons.outlined.Warning
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.ui.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coil3.compose.AsyncImage
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.LoginResult
import io.github.rockenrooster.cloudform.data.Bucket
import io.github.rockenrooster.cloudform.data.LocalThumb
import io.github.rockenrooster.cloudform.data.MediaAccess
import io.github.rockenrooster.cloudform.data.PhoneMedia
import io.github.rockenrooster.cloudform.data.Session
import io.github.rockenrooster.cloudform.data.plain
import io.github.rockenrooster.cloudform.R
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.ui.AppMark
import io.github.rockenrooster.cloudform.work.BackupHeadline
import io.github.rockenrooster.cloudform.ui.backup.image
import io.github.rockenrooster.cloudform.ui.backup.rememberBackupHeadline
import io.github.rockenrooster.cloudform.ui.backup.toneColor
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import io.github.rockenrooster.cloudform.ui.plural
import io.github.rockenrooster.cloudform.ui.theme.LocalExtraColors
import io.github.rockenrooster.cloudform.ui.theme.Tokens
import io.github.rockenrooster.cloudform.work.Scheduler
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import io.github.rockenrooster.cloudform.ui.Callout
import io.github.rockenrooster.cloudform.ui.Tone
import io.github.rockenrooster.cloudform.ui.IconLabel
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.semantics.contentType
import io.github.rockenrooster.cloudform.ui.PasswordField
import androidx.compose.animation.fadeIn
import androidx.compose.animation.scaleIn
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.filled.FlashlightOff
import androidx.compose.material.icons.filled.FlashlightOn
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.style.TextOverflow
import kotlinx.coroutines.delay

private enum class Step { Welcome, Scan, Paste, SignIn, Permissions, Battery, Folders, Done }

/** First run: welcome → pair (QR / link / password) → permissions → battery → phone folders → done. */
@Composable
fun Onboarding(pendingLink: MutableState<String?>) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val session by g.session.state.collectAsStateWithLifecycle()
    val paired = session is Session.State.Paired
    var step by rememberSaveable { mutableStateOf(if (paired) Step.Permissions else Step.Welcome) }
    var pasted by rememberSaveable { mutableStateOf("") }
    // Scanned here: pair at once. From a link (any website or app can open one): show where it goes first.
    var scanned by rememberSaveable { mutableStateOf(false) }
    var folders by rememberSaveable { mutableStateOf<Set<String>?>(null) } // kept when you step back and come again

    // A cloudform://pair link (QR scanned by the camera app, or tapped) lands here.
    val link = pendingLink.value
    LaunchedEffect(link) {
        if (link != null && link.startsWith("cloudform://pair") && !paired) {
            pasted = link
            scanned = false
            step = Step.Paste
        }
        pendingLink.value = null
    }
    LaunchedEffect(paired) {
        if (paired && step.ordinal < Step.Permissions.ordinal) step = Step.Permissions
    }

    val back: Step? = when (step) {
        Step.Scan, Step.Paste, Step.SignIn -> Step.Welcome
        Step.Battery -> Step.Permissions
        Step.Folders -> Step.Battery
        else -> null
    }
    BackHandler(enabled = back != null) { back?.let { step = it } }

    AnimatedContent(step, label = "onboarding", modifier = Modifier.fillMaxSize().safeDrawingPadding().imePadding()) { s ->
        when (s) {
            Step.Welcome -> Welcome(
                reason = g.settings.signedOutReason,
                onScan = { step = Step.Scan },
                onPaste = { step = Step.Paste },
                onSignIn = { step = Step.SignIn },
            )
            Step.Scan -> ScanStep(onBack = { step = Step.Welcome }, onPaste = { scanned = false; step = Step.Paste }) { pasted = it; scanned = true; step = Step.Paste }
            Step.Paste -> PasteStep(initial = pasted, auto = scanned, onBack = { step = Step.Welcome })
            Step.SignIn -> SignInStep(onBack = { step = Step.Welcome })
            Step.Permissions -> PermissionsStep { step = Step.Battery }
            Step.Battery -> Page(title = "Keep backups running", onBack = { step = Step.Permissions }, step = 3) {
                BatteryChecklist()
                Button(onClick = { step = Step.Folders }, modifier = Modifier.fillMaxWidth()) { Text("Continue") }
            }
            Step.Folders -> Page(title = "Choose phone folders", onBack = { step = Step.Battery }, step = 4, scroll = false) {
                PhoneFolderPicker(folders, { folders = it }, "Start backing up", "Continue without backups", Modifier.weight(1f)) {
                    Scheduler.ensure(ctx)
                    Scheduler.backUpNow(ctx) // the first backlog runs as a user-initiated transfer
                    step = Step.Done
                }
            }
            Step.Done -> DoneStep(backingUp = g.settings.buckets.isNotEmpty() || g.settings.autoFolders) { g.settings.onboarded = true }
        }
    }
}

/** The four steps of setting up: connect, permissions, battery, folders. */
private const val STEPS = 4

/** Where setup is: one bar per step, the done ones and this one filled, and "Step 2 of 4" for TalkBack. */
@Composable
private fun StepBar(step: Int) {
    Row(
        Modifier.fillMaxWidth().padding(vertical = Tokens.Space.xs).clearAndSetSemantics { contentDescription = "Step $step of $STEPS" },
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.xs),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        for (i in 1..STEPS) {
            Box(
                Modifier.weight(1f).height(4.dp).clip(RoundedCornerShape(50))
                    .background(if (i <= step) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceContainerHigh),
            )
        }
        Text("$step of $STEPS", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(start = Tokens.Space.sm))
    }
}

/** Scrollable onboarding page with a title, optional back arrow, and where it is in setup ([step]). */
@Composable
private fun Page(title: String, onBack: (() -> Unit)? = null, step: Int? = null, scroll: Boolean = true, content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier.fillMaxSize().then(if (scroll) Modifier.verticalScroll(rememberScrollState()) else Modifier)
            .padding(horizontal = Tokens.Space.lg, vertical = Tokens.Space.md),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.md),
    ) {
        if (step != null) StepBar(step)
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (onBack != null) IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") }
            Text(title, style = MaterialTheme.typography.headlineSmall, modifier = Modifier.semantics { heading() })
        }
        content()
    }
}

@Composable
private fun Welcome(reason: String, onScan: () -> Unit, onPaste: () -> Unit, onSignIn: () -> Unit) {
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(Tokens.Space.xl),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.lg, Alignment.CenterVertically),
    ) {
        AppMark(104.dp)
        Text("Cloudform", style = MaterialTheme.typography.displaySmall, modifier = Modifier.semantics { heading() })
        Text(
            "Back up this phone to your own Cloud, and browse your whole library here.",
            style = MaterialTheme.typography.bodyLarge, textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (reason.isNotEmpty()) Callout(reason, Tone.Warning)
        Spacer(Modifier.height(Tokens.Space.sm))
        Column(Modifier.widthIn(max = 420.dp).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
            Button(onClick = onScan, modifier = Modifier.fillMaxWidth().height(52.dp)) {
                IconLabel(Icons.Outlined.QrCodeScanner, "Scan pairing code")
            }
            OutlinedButton(onClick = onSignIn, modifier = Modifier.fillMaxWidth().height(52.dp)) {
                IconLabel(Icons.Outlined.Password, "Sign in with password")
            }
            TextButton(onClick = onPaste, modifier = Modifier.fillMaxWidth()) {
                IconLabel(Icons.Outlined.Link, "Paste a pairing link")
            }
        }
        Text(
            "Open Cloudform in a web browser and choose Devices → Pair a phone.",
            style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun ScanStep(onBack: () -> Unit, onPaste: () -> Unit, onCode: (String) -> Unit) {
    val ctx = LocalContext.current
    var granted by remember { mutableStateOf(ContextCompat.checkSelfPermission(ctx, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted = it }
    LaunchedEffect(Unit) { if (!granted) launcher.launch(Manifest.permission.CAMERA) }
    var code by remember { mutableStateOf<String?>(null) } // read: a tick shows, then pairing starts
    var torch by remember { mutableStateOf(false) }
    var hasTorch by remember { mutableStateOf(false) }
    val haptics = LocalHapticFeedback.current
    LaunchedEffect(code) {
        val c = code ?: return@LaunchedEffect
        haptics.performHapticFeedback(HapticFeedbackType.Confirm)
        delay(700)
        onCode(c)
    }
    Page("Scan the pairing code", onBack, step = 1) {
        Text(
            "Open Cloudform in a web browser, choose Devices → Pair a phone, then point the camera at the code.",
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Box(Modifier.fillMaxWidth().aspectRatio(1f).clip(MaterialTheme.shapes.large), contentAlignment = Alignment.Center) {
            if (granted) {
                QrScanner(
                    onCode = { text -> if (code == null && text.startsWith("cloudform://pair")) code = text },
                    modifier = Modifier.fillMaxSize(),
                    torch = torch && code == null,
                    onTorchAvailable = { hasTorch = it },
                )
                ScanFrame(Modifier.fillMaxSize())
                Text(
                    if (code == null) "Fit the code inside the frame" else "Got it",
                    color = Color.White, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.align(Alignment.BottomCenter).padding(Tokens.Space.md),
                )
                if (hasTorch && code == null) {
                    IconButton(
                        onClick = { torch = !torch },
                        modifier = Modifier.align(Alignment.TopEnd).padding(Tokens.Space.sm).background(Color.Black.copy(alpha = 0.55f), CircleShape),
                    ) {
                        Icon(if (torch) Icons.Filled.FlashlightOff else Icons.Filled.FlashlightOn, if (torch) "Turn the light off" else "Turn the light on", tint = Color.White)
                    }
                }
                // Over the picture (not the page's column): the plain AnimatedVisibility.
                androidx.compose.animation.AnimatedVisibility(code != null, enter = scaleIn() + fadeIn()) {
                    Icon(
                        Icons.Filled.CheckCircle, "Code read",
                        Modifier.size(88.dp).background(Color.White, CircleShape),
                        tint = LocalExtraColors.current.success,
                    )
                }
            } else {
                Surface(color = MaterialTheme.colorScheme.surfaceContainer, modifier = Modifier.fillMaxSize()) {
                    Column(Modifier.padding(Tokens.Space.lg), verticalArrangement = Arrangement.spacedBy(Tokens.Space.md, Alignment.CenterVertically), horizontalAlignment = Alignment.CenterHorizontally) {
                        Text("Cloudform needs the camera to read the code.", textAlign = TextAlign.Center)
                        Button(onClick = { launcher.launch(Manifest.permission.CAMERA) }) { Text("Allow camera") }
                    }
                }
            }
        }
        TextButton(onClick = onPaste) { Text("Paste a pairing link instead") }
    }
}

/** The scanner's frame: the code goes in the clear square, the rest is dimmed. */
@Composable
private fun ScanFrame(modifier: Modifier) {
    Canvas(modifier) {
        val side = size.minDimension * 0.7f
        val corner = Offset((size.width - side) / 2, (size.height - side) / 2)
        val radius = CornerRadius(24.dp.toPx())
        val hole = RoundRect(Rect(corner, Size(side, side)), radius)
        drawPath(
            Path().apply {
                fillType = PathFillType.EvenOdd
                addRect(Rect(Offset.Zero, size))
                addRoundRect(hole)
            },
            Color.Black.copy(alpha = 0.45f),
        )
        drawRoundRect(Color.White, corner, Size(side, side), radius, style = Stroke(3.dp.toPx()))
    }
}

@Composable
private fun PasteStep(initial: String, auto: Boolean, onBack: () -> Unit) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val scope = rememberCoroutineScope()
    var text by rememberSaveable { mutableStateOf(initial) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    fun pair() {
        busy = true
        error = null
        scope.launch {
            try {
                g.session.save(g.core.pair(text.trim(), g.session.hello()))
            } catch (e: FfiException) {
                val server = runCatching { Uri.parse(text.trim()).getQueryParameter("server") }.getOrNull()
                error = if (e is FfiException.Network && server != null) {
                    "Can't reach Cloudform at $server. Check that it's running and this phone is on the same network."
                } else e.plain()
            } finally {
                busy = false
            }
        }
    }
    // A code scanned here pairs straight away; a link from elsewhere waits for Pair, with its server shown.
    LaunchedEffect(Unit) { if (auto && initial.startsWith("cloudform://pair")) pair() }
    val host = runCatching { Uri.parse(Uri.parse(text.trim()).getQueryParameter("server")).host }.getOrNull()
    Page("Pair this phone", onBack, step = 1) {
        Text("Paste the link shown under the QR code in the web app. It starts with cloudform://pair", color = MaterialTheme.colorScheme.onSurfaceVariant)
        OutlinedTextField(
            value = text, onValueChange = { text = it }, label = { Text("Pairing link") },
            modifier = Modifier.fillMaxWidth(), singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
            keyboardActions = KeyboardActions(onGo = { if (!busy && text.isNotBlank()) pair() }),
        )
        if (host != null && !auto) Callout("This pairs with Cloudform at $host. Pair only with a Cloudform you trust: this phone's photos back up to it.")
        error?.let { Callout(it, Tone.Error) }
        Button(enabled = !busy && text.isNotBlank(), onClick = ::pair, modifier = Modifier.fillMaxWidth().height(52.dp)) {
            if (busy) CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp) else Text(host?.let { "Pair with $it" } ?: "Pair")
        }
    }
}

@Composable
private fun SignInStep(onBack: () -> Unit) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val scope = rememberCoroutineScope()
    var server by rememberSaveable { mutableStateOf("http://") }
    var user by rememberSaveable { mutableStateOf("") }
    var pass by remember { mutableStateOf("") }
    var mfaToken by rememberSaveable { mutableStateOf<String?>(null) }
    var methods by rememberSaveable { mutableStateOf(listOf<String>()) }
    var recovery by rememberSaveable { mutableStateOf(false) }
    var code by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }

    fun handle(r: LoginResult) {
        when (r) {
            is LoginResult.Paired -> g.session.save(r.pairing)
            is LoginResult.MfaRequired -> {
                mfaToken = r.mfaToken
                methods = r.methods
                recovery = "totp" !in r.methods && "recovery" in r.methods
                if ("totp" !in r.methods && "recovery" !in r.methods) {
                    error = "This account signs in with a passkey. Pair with the QR code from the web app instead."
                }
            }
        }
    }

    fun run(block: suspend () -> LoginResult) {
        busy = true
        error = null
        scope.launch {
            try {
                handle(block())
            } catch (e: FfiException) {
                error = when {
                    e is FfiException.Network -> "Can't reach Cloudform at ${server.trim()}. Check the address, and that this phone is on the same network."
                    e is FfiException.Server && e.code == "mfa_setup_required" -> "Set up two-step sign-in in Cloudform's web app first, or pair with the QR code while at home."
                    else -> e.plain()
                }
            } finally {
                busy = false
            }
        }
    }

    // Checked when they run: the keyboard's Done can hold an older copy of these functions.
    fun canSignIn() = !busy && server.substringAfter("://").isNotBlank() && user.isNotBlank() && pass.isNotEmpty()

    fun signIn() {
        if (!canSignIn()) return
        server = withScheme(server)
        run { g.core.login(server, user.trim(), pass, g.session.hello()) }
    }

    fun canVerify() = !busy && code.isNotBlank()

    fun verify() {
        val t = mfaToken
        if (canVerify() && t != null) run { g.core.loginMfa(server.trim(), t, if (recovery) "recovery" else "totp", code.trim()) }
    }

    val token = mfaToken

    Page(if (token == null) "Sign in" else "Two-step sign-in", onBack = { if (token != null) mfaToken = null else onBack() }, step = 1) {
        if (token == null) {
            OutlinedTextField(
                server, { server = it }, label = { Text("Server address") }, singleLine = true,
                supportingText = { Text("For example http://192.168.1.20:8420") },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Next),
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                user, { user = it }, label = { Text("Username") }, singleLine = true,
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Next),
                modifier = Modifier.fillMaxWidth().semantics { contentType = ContentType.Username },
            )
            PasswordField(pass, { pass = it }, "Password", Modifier.fillMaxWidth(), autofill = ContentType.Password, onDone = ::signIn)
            error?.let { Callout(it, Tone.Error) }
            Button(
                enabled = canSignIn(),
                onClick = ::signIn,
                modifier = Modifier.fillMaxWidth().height(52.dp),
            ) { if (busy) CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp) else Text("Sign in") }
        } else {
            Text(
                if (recovery) "Enter one of your recovery codes. Each code works once."
                else "Enter the 6-digit code from your authenticator app.",
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            OutlinedTextField(
                code, { code = it }, label = { Text(if (recovery) "Recovery code" else "6-digit code") }, singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = if (recovery) KeyboardType.Ascii else KeyboardType.NumberPassword, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { verify() }),
                modifier = Modifier.fillMaxWidth(),
            )
            error?.let { Callout(it, Tone.Error) }
            Button(
                enabled = canVerify(),
                onClick = ::verify,
                modifier = Modifier.fillMaxWidth().height(52.dp),
            ) { if (busy) CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp) else Text("Verify") }
            if ("totp" in methods && "recovery" in methods) {
                TextButton(onClick = { recovery = !recovery; code = "" }) {
                    Text(if (recovery) "Use the authenticator app instead" else "Use a recovery code instead")
                }
            }
        }
    }
}

/** "192.168.1.20:8420" → http (a PC at home answers on an address and port); a bare name → https. */
private fun withScheme(address: String): String {
    val a = address.trim()
    if (a.contains("://")) return a
    val host = a.substringBefore('/')
    val local = host.contains(':') || host.substringBefore(':').all { it.isDigit() || it == '.' } ||
        host == "localhost" || host.endsWith(".local") || host.endsWith(".lan")
    return (if (local) "http://" else "https://") + a
}

@Composable
private fun PermissionsStep(onNext: () -> Unit) {
    val ctx = LocalContext.current
    fun notifGranted() = Build.VERSION.SDK_INT < 33 ||
        ContextCompat.checkSelfPermission(ctx, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
    var access by remember { mutableStateOf(PhoneMedia.access(ctx)) }
    var location by remember { mutableStateOf(PhoneMedia.hasLocationAccess(ctx)) }
    var notifications by remember { mutableStateOf(notifGranted()) }
    var asked by rememberSaveable { mutableStateOf(false) }
    fun refresh() {
        access = PhoneMedia.access(ctx)
        location = PhoneMedia.hasLocationAccess(ctx)
        notifications = notifGranted()
    }
    LifecycleResumeEffect(Unit) {
        refresh()
        onPauseOrDispose { }
    }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { refresh(); asked = true }
    val wanted = PhoneMedia.mediaPermissions() + if (Build.VERSION.SDK_INT >= 33) arrayOf(Manifest.permission.POST_NOTIFICATIONS) else emptyArray()
    val allGood = access == MediaAccess.Full && location && notifications
    fun openAppSettings() = ctx.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${ctx.packageName}")))

    Page("Let Cloudform see your photos", step = 2) {
        PermissionRow(
            Icons.Outlined.PhotoLibrary, "Photos and videos", "Needed to back them up.",
            when (access) { MediaAccess.Full -> "Allowed"; MediaAccess.Partial -> "Only some"; MediaAccess.None -> "Not allowed" },
            ok = access == MediaAccess.Full,
        )
        if (access == MediaAccess.Partial) {
            Callout(
                "Cloudform can only see the photos you picked. New photos won't be backed up. " +
                    "Tap Allow and choose \"Allow all\".",
                Tone.Warning,
            )
        }
        PermissionRow(Icons.Outlined.Place, "Photo locations", "Keeps where each photo was taken in the backup.", if (location) "Allowed" else "Not allowed", location)
        if (Build.VERSION.SDK_INT >= 33) {
            PermissionRow(Icons.Outlined.Notifications, "Notifications", if (Words.current.admin) "Backup progress, and alerts from your PC such as a missing drive." else "Backup progress, and alerts from Cloud.", if (notifications) "Allowed" else "Not allowed", notifications)
        }
        if (!allGood) {
            Button(
                onClick = { if (asked && access != MediaAccess.Partial) openAppSettings() else launcher.launch(wanted) },
                modifier = Modifier.fillMaxWidth().height(52.dp),
            ) { Text(if (asked && access != MediaAccess.Partial) "Open settings" else "Allow") }
        }
        if (allGood) Button(onClick = onNext, modifier = Modifier.fillMaxWidth().height(52.dp)) { Text("Continue") }
        else if (access != MediaAccess.None) TextButton(onClick = onNext, modifier = Modifier.fillMaxWidth()) { Text("Continue anyway") }
    }
}

@Composable
private fun PermissionRow(icon: androidx.compose.ui.graphics.vector.ImageVector, title: String, body: String, status: String, ok: Boolean) {
    val extra = LocalExtraColors.current
    OutlinedCard(Modifier.fillMaxWidth()) {
        ListItem(
            leadingContent = { Icon(icon, null) },
            headlineContent = { Text(title) },
            supportingContent = { Text(body) },
            trailingContent = {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Icon(if (ok) Icons.Filled.CheckCircle else Icons.Outlined.ErrorOutline, null, Modifier.size(18.dp), tint = if (ok) extra.success else extra.warning)
                    Spacer(Modifier.width(Tokens.Space.xs))
                    Text(status, style = MaterialTheme.typography.labelLarge)
                }
            },
        )
    }
}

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
        value = withContext(Dispatchers.IO) { runCatching { PhoneMedia.buckets(ctx) }.getOrDefault(emptyList()) }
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
}

@Composable
private fun DoneStep(backingUp: Boolean, onDone: () -> Unit) {
    val extra = LocalExtraColors.current
    Column(
        Modifier.fillMaxSize().padding(Tokens.Space.xl),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.lg, Alignment.CenterVertically),
    ) {
        Icon(Icons.Filled.CheckCircle, null, Modifier.size(72.dp), tint = extra.success)
        Text("You're all set", style = MaterialTheme.typography.headlineSmall, modifier = Modifier.semantics { heading() })
        Text(
            if (backingUp) "Your first backup has started. You can close the app: new photos back up on their own over Wi-Fi."
            else "Nothing on this phone backs up for now. Choose folders any time under Backup.",
            textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        // The first backup, live: what it's doing and how far it is.
        if (backingUp) {
            val h = rememberBackupHeadline()
            Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.large, modifier = Modifier.widthIn(max = 420.dp).fillMaxWidth()) {
                Column(Modifier.padding(Tokens.Space.lg), verticalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.sm)) {
                        Icon(h.image, null, tint = toneColor(h.tone))
                        Text(h.title, style = MaterialTheme.typography.titleMedium)
                    }
                    Text(h.detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2)
                    when {
                        h.progress != null -> LinearProgressIndicator(progress = { h.progress }, modifier = Modifier.fillMaxWidth())
                        h.tone == BackupHeadline.Tone.Busy -> LinearProgressIndicator(Modifier.fillMaxWidth())
                    }
                }
            }
        }
        Button(onClick = onDone, modifier = Modifier.widthIn(min = 240.dp).height(52.dp)) { Text("Open my photos") }
    }
}
