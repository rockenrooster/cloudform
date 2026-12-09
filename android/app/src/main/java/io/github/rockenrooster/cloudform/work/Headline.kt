package io.github.rockenrooster.cloudform.work

import io.github.rockenrooster.cloudform.text.Words
import io.github.rockenrooster.cloudform.text.formatBytes
import io.github.rockenrooster.cloudform.text.grouped
import io.github.rockenrooster.cloudform.text.plural

/**
 * What the backup is doing right now, in plain words: the Photos and Account bars, and the Backup
 * screen. [progress] is how far an upload is (0 to 1), when that's known.
 */
data class BackupHeadline(val icon: Icon, val title: String, val detail: String, val tone: Tone, val progress: Float? = null) {
    enum class Tone { Good, Busy, Waiting, Problem }

    /** Which picture goes with it (the screens draw it). */
    enum class Icon { NoAccess, Syncing, Paused, Battery, Folder, Upload, Offline, Failed, Done }
}

/** An upload in progress, as the headline needs it. */
data class Upload(
    val done: Long,
    val total: Long,
    val bytesDone: Long,
    val bytesTotal: Long,
    val hashing: Boolean,
    val checking: Boolean,
    val current: String?,
)

/** Everything the headline depends on, read in one place (BackupRunner.headline). */
data class BackupFacts(
    val seesPhotos: Boolean,
    val upload: Upload?,
    val running: Boolean,
    val pausedReason: String,
    /** How long since the last pass ran at all (0: never ran). */
    val sinceRun: Long,
    val noFolders: Boolean,
    val autoFolders: Boolean,
    val pending: Long,
    val pendingBytes: Long,
    val failed: Long,
    val lastError: String?,
    val mobileDataAllowed: Boolean,
    val onWifi: Boolean,
    val chargingOnly: Boolean,
    val charging: Boolean,
    val lastRunError: String,
    val everBackedUp: Boolean,
    /** "2 minutes ago": when the phone was last fully backed up. */
    val checked: String,
    /** Android lets the app see only photos the user picked ("Select photos"): new ones never back up. */
    val partial: Boolean = false,
)

/** The one ladder that says what the backup is doing (unit-tested branch by branch). */
fun headlineOf(f: BackupFacts, w: Words): BackupHeadline {
    val size = formatBytes(f.pendingBytes)
    val u = f.upload
    return when {
        !f.seesPhotos -> BackupHeadline(
            BackupHeadline.Icon.NoAccess, "CloudForm can't see your photos",
            "Allow Photos and videos in Settings so backups can run.", BackupHeadline.Tone.Problem,
        )
        u != null -> BackupHeadline(
            BackupHeadline.Icon.Syncing,
            if (u.total > 0) "Backing up ${u.done} of ${u.total}" else "Backing up",
            when {
                u.hashing -> "Checking files" + (u.current?.let { ": $it" } ?: "")
                u.checking -> "Asking ${w.pc} what it already has"
                else -> u.current ?: "Uploading"
            } + if (u.bytesTotal > 0) " · ${formatBytes(u.bytesDone)} of ${formatBytes(u.bytesTotal)}" else "",
            BackupHeadline.Tone.Busy,
            progress = when {
                u.bytesTotal > 0 -> (u.bytesDone.toDouble() / u.bytesTotal).toFloat().coerceIn(0f, 1f)
                u.total > 0 -> (u.done.toDouble() / u.total).toFloat().coerceIn(0f, 1f)
                else -> null
            },
        )
        f.running -> BackupHeadline(BackupHeadline.Icon.Syncing, "Checking for new photos", "Looking through your chosen folders.", BackupHeadline.Tone.Busy)
        f.partial -> BackupHeadline(
            BackupHeadline.Icon.NoAccess, "Only photos you picked back up",
            "Android lets CloudForm see only the photos you chose, so new ones don't back up. Allow all photos and videos.",
            BackupHeadline.Tone.Problem,
        )
        f.pausedReason.isNotEmpty() -> BackupHeadline(BackupHeadline.Icon.Paused, "Paused by ${w.pc}", f.pausedReason, BackupHeadline.Tone.Problem)
        f.sinceRun > STALL_MS -> BackupHeadline(
            BackupHeadline.Icon.Battery, "Backups have stalled",
            "CloudForm hasn't been able to run for ${f.sinceRun / DAY} days. Check the battery settings.", BackupHeadline.Tone.Problem,
        )
        f.noFolders && !f.autoFolders -> BackupHeadline(
            BackupHeadline.Icon.Folder, "No phone folders chosen", "Nothing on this phone backs up until you choose folders.", BackupHeadline.Tone.Problem,
        )
        f.pending > 0 && !f.mobileDataAllowed && !f.onWifi -> BackupHeadline(
            BackupHeadline.Icon.Upload, "Waiting for Wi-Fi", "${grouped(f.pending)} to back up ($size). Mobile data is off for backups.", BackupHeadline.Tone.Waiting,
        )
        f.pending > 0 && f.chargingOnly && !f.charging -> BackupHeadline(
            BackupHeadline.Icon.Upload, "Waiting for charging", "${grouped(f.pending)} to back up ($size). Backups run while the phone charges.", BackupHeadline.Tone.Waiting,
        )
        f.pending > 0 && f.lastRunError.isNotEmpty() -> BackupHeadline(
            BackupHeadline.Icon.Offline, "Couldn't back up",
            "${grouped(f.pending)} waiting. ${f.lastRunError} CloudForm tries again by itself.", BackupHeadline.Tone.Problem,
        )
        f.pending > 0 -> BackupHeadline(
            BackupHeadline.Icon.Upload, "${grouped(f.pending)} waiting to back up", "$size. Starts shortly, or tap Back up now.", BackupHeadline.Tone.Waiting,
        )
        f.failed > 0 -> BackupHeadline(
            BackupHeadline.Icon.Failed, "${plural(f.failed, "file")} couldn't back up", f.lastError ?: "Tap Retry to try again.", BackupHeadline.Tone.Problem,
        )
        f.noFolders -> BackupHeadline(BackupHeadline.Icon.Done, "Nothing to back up yet", "New photos back up once there are some on this phone.", BackupHeadline.Tone.Good)
        !f.everBackedUp -> BackupHeadline(BackupHeadline.Icon.Upload, "Not backed up yet", "The first backup starts shortly, or tap Back up now.", BackupHeadline.Tone.Waiting)
        else -> BackupHeadline(
            BackupHeadline.Icon.Done, "Backed up",
            "Everything in your chosen folders is in ${w.cloud}. Checked ${f.checked}.", BackupHeadline.Tone.Good,
        )
    }
}
