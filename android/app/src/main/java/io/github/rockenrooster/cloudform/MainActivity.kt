package io.github.rockenrooster.cloudform

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import android.view.View
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.mutableStateOf
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsAnimationCompat
import androidx.core.view.WindowInsetsCompat
import androidx.metrics.performance.JankStats
import io.github.rockenrooster.cloudform.ui.CloudformRoot
import io.github.rockenrooster.cloudform.ui.Smoothness
import io.github.rockenrooster.cloudform.work.Updater
import android.view.KeyEvent
import android.widget.Toast
import io.github.rockenrooster.cloudform.data.Session
import io.github.rockenrooster.cloudform.ui.Routes
import io.github.rockenrooster.cloudform.ui.theme.ThemeMode

/** The screens a `cloudform://open/<route>` link may open (the ones notifications point at). */
private val OPEN_ROUTES = setOf(Routes.BACKUP, Routes.BATTERY, Routes.UPLOADS)

class MainActivity : ComponentActivity() {
    /** A `cloudform://pair?...` link (from the web app's pairing page, or tapped elsewhere). */
    private val pendingLink = mutableStateOf<String?>(null)

    /** A screen to open, from a notification (`cloudform://open/<route>`). */
    private val openRoute = mutableStateOf<String?>(null)

    private var jank: JankStats? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        // Light status-bar icons on the dark-first theme; follow the phone only when asked to.
        when (ThemeMode.of(graph.settings.theme)) {
            ThemeMode.Light -> enableEdgeToEdge(
                statusBarStyle = SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT),
                navigationBarStyle = SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT),
            )
            ThemeMode.System -> enableEdgeToEdge()
            ThemeMode.Dark -> enableEdgeToEdge(
                statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
                navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
            )
        }
        super.onCreate(savedInstanceState)
        Updater.reopened(this)
        if (savedInstanceState == null) handle(intent)
        setContent { CloudformRoot(pendingLink, openRoute) }
        stableBars(findViewById(android.R.id.content))
        jank = JankStats.createAndTrack(window) { Smoothness.record(it) }
    }

    /**
     * The app lays out against the status and navigation bars' stable size: when a viewer hides
     * them, nothing behind it moves, and a photo flies back to exactly where it came from.
     */
    private fun stableBars(content: View) {
        val types = intArrayOf(WindowInsetsCompat.Type.statusBars(), WindowInsetsCompat.Type.navigationBars(), WindowInsetsCompat.Type.captionBar())
        fun stable(i: WindowInsetsCompat) =
            WindowInsetsCompat.Builder(i).apply { types.forEach { setInsets(it, i.getInsetsIgnoringVisibility(it)) } }.build()
        ViewCompat.setOnApplyWindowInsetsListener(content) { _, i -> stable(i) }
        // While the bars slide in or out too.
        ViewCompat.setWindowInsetsAnimationCallback(
            content,
            object : WindowInsetsAnimationCompat.Callback(DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                override fun onProgress(insets: WindowInsetsCompat, running: MutableList<WindowInsetsAnimationCompat>) = stable(insets)
            },
        )
    }

    /** Casting: the volume keys move the TV's volume. */
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val up = when (event.keyCode) {
            KeyEvent.KEYCODE_VOLUME_UP -> true
            KeyEvent.KEYCODE_VOLUME_DOWN -> false
            else -> return super.dispatchKeyEvent(event)
        }
        val casting = graph.casting
        if (!casting.isConnected) return super.dispatchKeyEvent(event)
        if (event.action == KeyEvent.ACTION_DOWN) casting.volume(up)
        return true
    }

    override fun onResume() {
        super.onResume()
        jank?.isTrackingEnabled = true
    }

    override fun onPause() {
        super.onPause()
        jank?.isTrackingEnabled = false
        Smoothness.log()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    private fun handle(intent: Intent?) {
        val uri = intent?.data ?: return
        if (uri.scheme != "cloudform") return
        when (uri.host) {
            "pair" -> if (graph.session.state.value is Session.State.Paired && graph.settings.onboarded) {
                // Onboarding, which reads these, isn't showing: say why nothing happens.
                Toast.makeText(this, "This phone is already paired. To pair it again, sign out of it first (Account).", Toast.LENGTH_LONG).show()
            } else {
                pendingLink.value = uri.toString()
            }
            // Any app can send this activity a link: only the screens notifications open, nothing else.
            "open" -> uri.path?.trim('/')?.takeIf { it in OPEN_ROUTES }?.let { openRoute.value = it }
        }
    }
}
