package io.github.rockenrooster.cloudform.text

import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext
import io.github.rockenrooster.cloudform.graph
import io.github.rockenrooster.cloudform.Graph

/**
 * The app's words for the PC, by who holds the phone. Everyone reads "Cloud" for where files are
 * kept. Only an admin, who looks after the computer, reads "your PC" for the computer itself (is it
 * on, its drives, "open Cloudform on…"); everyone else reads "Cloud" there too.
 */
class Words(val admin: Boolean) {
    /** Where files are kept: "Cloud", for everyone. */
    val cloud get() = "Cloud"

    /** The computer, mid-sentence: "your PC" for an admin, "Cloud" for everyone else. */
    val pc get() = if (admin) "your PC" else "Cloud"

    /** The computer, starting a sentence. */
    val pcStart get() = if (admin) "Your PC" else "Cloud"

    companion object {
        /** Outside Compose (notifications, workers): from the last heartbeat. */
        fun of(g: Graph) = Words(g.settings.admin)
    }
}

/** The words for this phone's account; follows the heartbeat (an account made admin, or not). */
@Composable
fun words(): Words = Words(LocalContext.current.graph.settings.admin)
