package io.github.rockenrooster.cloudform.text

import androidx.compose.runtime.mutableStateOf

/**
 * The app's words for the PC, by who holds the phone. Everyone reads "Cloud" for where files are
 * kept. Only an admin, who looks after the computer, reads "your PC" for the computer itself (is it
 * on, its drives, "open CloudForm on…"); everyone else reads "Cloud" there too.
 */
data class Words(val admin: Boolean) {
    /** Where files are kept: "Cloud", for everyone. */
    val cloud get() = "Cloud"

    /** The computer, mid-sentence: "your PC" for an admin, "Cloud" for everyone else. */
    val pc get() = if (admin) "your PC" else "Cloud"

    /** The computer, starting a sentence. */
    val pcStart get() = if (admin) "Your PC" else "Cloud"

    companion object {
        private val state = mutableStateOf(Words(false))

        /**
         * The words for this phone's account, kept by Settings (pairing, then each heartbeat). Read
         * in Compose, a screen redraws when it changes.
         */
        var current: Words
            get() = state.value
            set(v) {
                state.value = v
            }
    }
}
