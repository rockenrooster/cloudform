package io.github.rockenrooster.cloudform

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.mutableStateOf
import androidx.metrics.performance.JankStats
import io.github.rockenrooster.cloudform.ui.CloudformRoot
import io.github.rockenrooster.cloudform.ui.Smoothness
import io.github.rockenrooster.cloudform.work.Updater

class MainActivity : ComponentActivity() {
    /** A `cloudform://pair?...` link (QR code opened by the camera app, or tapped). */
    private val pendingLink = mutableStateOf<String?>(null)

    /** A screen to open, from a notification (`cloudform://open/<route>`). */
    private val openRoute = mutableStateOf<String?>(null)

    private var jank: JankStats? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        // Light status-bar icons on the dark-first theme; follow the phone only when asked to.
        when (graph.settings.theme) {
            "light" -> enableEdgeToEdge(
                statusBarStyle = SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT),
                navigationBarStyle = SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT),
            )
            "system" -> enableEdgeToEdge()
            else -> enableEdgeToEdge(
                statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
                navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
            )
        }
        super.onCreate(savedInstanceState)
        Updater.reopened(this)
        if (savedInstanceState == null) handle(intent)
        setContent { CloudformRoot(pendingLink, openRoute) }
        jank = JankStats.createAndTrack(window) { Smoothness.record(it) }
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
            "pair" -> pendingLink.value = uri.toString()
            "open" -> uri.path?.trim('/')?.takeIf { it.isNotEmpty() }?.let { openRoute.value = it }
        }
    }
}
