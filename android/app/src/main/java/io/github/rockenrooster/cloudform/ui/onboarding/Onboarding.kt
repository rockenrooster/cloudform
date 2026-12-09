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
import androidx.compose.material.icons.outlined.Keyboard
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
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coil3.compose.AsyncImage
import io.github.rockenrooster.cloudform.core.FfiException
import io.github.rockenrooster.cloudform.core.LoginResult
import io.github.rockenrooster.cloudform.core.pairLink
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
import io.github.rockenrooster.cloudform.text.plural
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
import io.github.rockenrooster.cloudform.ui.backup.BatteryChecklist
import io.github.rockenrooster.cloudform.ui.backup.PhoneFolderPicker

private enum class Step { Welcome, Scan, Enter, SignIn, Permissions, Battery, Folders, Done }

/** First run: welcome → pair (QR / code or link / password) → permissions → battery → phone folders → done. */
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

    // A cloudform://pair link (from the web app's pairing page, or tapped elsewhere) lands here.
    val link = pendingLink.value
    LaunchedEffect(link) {
        if (link != null && link.startsWith("cloudform://pair") && !paired) {
            pasted = link
            scanned = false
            step = Step.Enter
        }
        pendingLink.value = null
    }
    LaunchedEffect(paired) {
        if (paired && step.ordinal < Step.Permissions.ordinal) step = Step.Permissions
    }

    val back: Step? = when (step) {
        Step.Scan, Step.Enter, Step.SignIn -> Step.Welcome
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
                onEnter = { pasted = ""; scanned = false; step = Step.Enter },
                onSignIn = { step = Step.SignIn },
            )
            Step.Scan -> ScanStep(onBack = { step = Step.Welcome }, onEnter = { pasted = ""; scanned = false; step = Step.Enter }) { pasted = it; scanned = true; step = Step.Enter }
            Step.Enter -> EnterStep(initial = pasted, auto = scanned, onBack = { step = Step.Welcome })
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
private fun Welcome(reason: String, onScan: () -> Unit, onEnter: () -> Unit, onSignIn: () -> Unit) {
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(Tokens.Space.xl),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.lg, Alignment.CenterVertically),
    ) {
        AppMark(104.dp)
        Text("CloudForm", style = MaterialTheme.typography.displaySmall, modifier = Modifier.semantics { heading() })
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
            TextButton(onClick = onEnter, modifier = Modifier.fillMaxWidth()) {
                IconLabel(Icons.Outlined.Keyboard, "Enter a pairing code")
            }
        }
        Text(
            "The code is in CloudForm's web app: Settings → Devices → Pair a phone.",
            style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun ScanStep(onBack: () -> Unit, onEnter: () -> Unit, onCode: (String) -> Unit) {
    val ctx = LocalContext.current
    var granted by remember { mutableStateOf(ContextCompat.checkSelfPermission(ctx, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted = it }
    LaunchedEffect(Unit) { if (!granted) launcher.launch(Manifest.permission.CAMERA) }
    var code by remember { mutableStateOf<String?>(null) } // read: a tick shows, then pairing starts
    var other by remember { mutableStateOf<String?>(null) } // a code read that doesn't pair: what it is
    var slow by remember { mutableStateOf(false) } // nothing read for a while: how to help it along
    var torch by remember { mutableStateOf(false) }
    var hasTorch by remember { mutableStateOf(false) }
    val haptics = LocalHapticFeedback.current
    LaunchedEffect(code) {
        val c = code ?: return@LaunchedEffect
        haptics.performHapticFeedback(HapticFeedbackType.Confirm)
        delay(700)
        onCode(c)
    }
    LaunchedEffect(granted) {
        if (granted) {
            delay(8_000)
            slow = true
        }
    }
    Page("Scan the pairing code", onBack, step = 1) {
        Text(
            "In CloudForm's web app, open Settings → Devices → Pair a phone, then point the camera at the code.",
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Box(Modifier.fillMaxWidth().aspectRatio(1f).clip(MaterialTheme.shapes.large), contentAlignment = Alignment.Center) {
            if (granted) {
                QrScanner(
                    onCode = { text ->
                        if (code == null) {
                            // Only a pairing link pairs; any other code (a sign-in code, a website) says what it is.
                            try {
                                pairLink(text)
                                code = text
                            } catch (e: FfiException) {
                                other = e.plain()
                            }
                        }
                    },
                    modifier = Modifier.fillMaxSize(),
                    torch = torch && code == null,
                    onTorchAvailable = { hasTorch = it },
                )
                ScanFrame(Modifier.fillMaxSize())
                Text(
                    when {
                        code != null -> "Got it"
                        other != null -> "That isn't a pairing code"
                        slow -> "Move until the code looks sharp, or tap it to focus"
                        else -> "Point the camera at the code"
                    },
                    color = Color.White, style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center, maxLines = 2, overflow = TextOverflow.Ellipsis,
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
                        Text("CloudForm needs the camera to read the code.", textAlign = TextAlign.Center)
                        Button(onClick = { launcher.launch(Manifest.permission.CAMERA) }) { Text("Allow camera") }
                    }
                }
            }
        }
        if (code == null) other?.let { Callout(it, Tone.Warning) }
        TextButton(onClick = onEnter) { Text("Enter the code instead") }
    }
}

/**
 * The scanner's frame: aim the code into the clear square, the rest is dimmed. It needn't fill it
 * (the whole picture is read), and a smaller square keeps the phone back where it can focus.
 */
@Composable
private fun ScanFrame(modifier: Modifier) {
    Canvas(modifier) {
        val side = size.minDimension * 0.6f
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

/**
 * Pairing without the camera: the address and code the web app shows under its QR code, or a whole
 * pairing link (pasted, or opened from the web app's pairing page). A code scanned on the last
 * step comes here too, and pairs at once.
 */
@Composable
private fun EnterStep(initial: String, auto: Boolean, onBack: () -> Unit) {
    val ctx = LocalContext.current
    val g = ctx.graph
    val scope = rememberCoroutineScope()
    var address by rememberSaveable(initial) { mutableStateOf(initial) }
    var code by rememberSaveable { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    // A whole link carries its code; a bare address needs the code typed.
    val whole = wholePairLink(address)
    val typed = address.trim()
    // Only a web address can take a typed code (not, say, a sign-in app's otpauth:// link).
    val web = !typed.contains("://") || typed.startsWith("http://", ignoreCase = true) || typed.startsWith("https://", ignoreCase = true)
    val link = if (web || whole != null) pairLinkFrom(address, code) else null
    // Some other link (the app's download page, a setup link): say what it is. A web one still
    // gives the address, so the code typed below pairs.
    val note = remember(typed, whole) {
        if (whole == null && typed.contains("://")) runCatching { pairLink(typed) }.exceptionOrNull()?.let { (it as? FfiException)?.plain() ?: it.message } else null
    }
    // Read, not used: where it pairs, or what's wrong with it.
    val parsed = remember(link) { link?.let { runCatching { pairLink(it) } } }
    val server = parsed?.getOrNull()?.serverUrl
    val host = server?.let { runCatching { Uri.parse(it).host }.getOrNull() }
    val problem = parsed?.exceptionOrNull()?.let { e ->
        if (whole != null) (e as? FfiException)?.plain() ?: e.message
        else "That address doesn't look right. It's under the QR code in the web app, like 192.168.1.20:8420."
    }
    fun pair() {
        val l = link ?: return
        if (busy || problem != null) return
        busy = true
        error = null
        scope.launch {
            try {
                g.session.save(g.core.pair(l, g.session.hello()))
            } catch (e: FfiException) {
                error = when (e) {
                    is FfiException.Network ->
                        "Can't reach CloudForm at ${server ?: "that address"}. Check the address, that CloudForm is running, and that this phone is on the same network."
                    // A code that expired or was used already: the server says which, and what to do.
                    is FfiException.Unauthorized -> e.reason
                    else -> e.plain()
                }
            } finally {
                busy = false
            }
        }
    }
    LaunchedEffect(Unit) { if (auto && whole != null) pair() }
    Page("Enter the pairing code", onBack, step = 1) {
        Text(
            "In CloudForm's web app, open Settings → Devices → Pair a phone: the address and code are under the QR code. A pairing link works here too.",
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        OutlinedTextField(
            value = address, onValueChange = { address = it; error = null }, label = { Text("Address or pairing link") },
            placeholder = { Text("192.168.1.20:8420") },
            modifier = Modifier.fillMaxWidth(), singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, autoCorrectEnabled = false, imeAction = if (whole == null) ImeAction.Next else ImeAction.Go),
            keyboardActions = KeyboardActions(onGo = { pair() }),
        )
        note?.let { Callout(if (web) "$it Or type the code shown there below." else it, if (web) Tone.Info else Tone.Error) }
        if (whole == null && web) {
            OutlinedTextField(
                value = code, onValueChange = { code = it; error = null }, label = { Text("Code") },
                placeholder = { Text("ABCD-EFGH") },
                modifier = Modifier.fillMaxWidth(), singleLine = true,
                keyboardOptions = KeyboardOptions(
                    keyboardType = KeyboardType.Ascii, capitalization = KeyboardCapitalization.Characters,
                    autoCorrectEnabled = false, imeAction = ImeAction.Go,
                ),
                keyboardActions = KeyboardActions(onGo = { pair() }),
            )
        }
        when {
            problem != null -> Callout(problem, Tone.Error)
            whole != null && host != null && !auto ->
                Callout("This pairs with CloudForm at $host. Pair only with a CloudForm you trust: this phone's photos back up to it.")
        }
        error?.let { Callout(it, Tone.Error) }
        Button(enabled = !busy && link != null && problem == null, onClick = ::pair, modifier = Modifier.fillMaxWidth().height(52.dp)) {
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
                    e is FfiException.Network -> "Can't reach CloudForm at ${server.trim()}. Check the address, and that this phone is on the same network."
                    e is FfiException.Server && e.code == "mfa_setup_required" -> "Set up two-step sign-in in CloudForm's web app first, or pair with the QR code while at home."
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

    Page("Let CloudForm see your photos", step = 2) {
        PermissionRow(
            Icons.Outlined.PhotoLibrary, "Photos and videos", "Needed to back them up.",
            when (access) { MediaAccess.Full -> "Allowed"; MediaAccess.Partial -> "Only some"; MediaAccess.None -> "Not allowed" },
            ok = access == MediaAccess.Full,
        )
        if (access == MediaAccess.Partial) {
            Callout(
                "CloudForm can only see the photos you picked. New photos won't be backed up. " +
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
