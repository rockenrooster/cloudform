package io.github.rockenrooster.cloudform

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.mutableStateOf
import io.github.rockenrooster.cloudform.ui.CloudformRoot

class MainActivity : ComponentActivity() {
    /** A `cloudform://pair?...` link (QR code opened by the camera app, or tapped). */
    private val pendingLink = mutableStateOf<String?>(null)

    /** A screen to open, from a notification (`cloudform://open/<route>`). */
    private val openRoute = mutableStateOf<String?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) handle(intent)
        setContent { CloudformRoot(pendingLink, openRoute) }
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
