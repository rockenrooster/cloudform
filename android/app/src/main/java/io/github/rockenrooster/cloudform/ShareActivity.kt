package io.github.rockenrooster.cloudform

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.ui.Modifier
import androidx.compose.foundation.layout.fillMaxSize
import androidx.core.content.IntentCompat
import io.github.rockenrooster.cloudform.ui.files.SendToScreen
import io.github.rockenrooster.cloudform.ui.theme.CloudformTheme
import io.github.rockenrooster.cloudform.ui.theme.ThemeMode

/** "Share → CloudForm" from any app: pick a folder on the PC, and the files go there. */
class ShareActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val uris = shared(intent)
        if (uris.isEmpty()) {
            Toast.makeText(this, "Nothing to send.", Toast.LENGTH_SHORT).show()
            finish()
            return
        }
        setContent {
            CloudformTheme(ThemeMode.of(graph.settings.theme)) {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    SendToScreen(uris) { finish() }
                }
            }
        }
    }

    /** What another app shared: content:// links only. A file:// link could name CloudForm's own private files. */
    private fun shared(i: Intent?): List<Uri> = when (i?.action) {
        Intent.ACTION_SEND -> listOfNotNull(IntentCompat.getParcelableExtra(i, Intent.EXTRA_STREAM, Uri::class.java))
        Intent.ACTION_SEND_MULTIPLE -> IntentCompat.getParcelableArrayListExtra(i, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
        else -> emptyList()
    }.filter { it.scheme == "content" && it.authority != "$packageName.files" }
}
