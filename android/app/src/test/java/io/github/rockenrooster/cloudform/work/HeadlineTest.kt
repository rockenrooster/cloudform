package io.github.rockenrooster.cloudform.work

import io.github.rockenrooster.cloudform.text.Words
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The backup headline, one branch at a time (the first one that holds wins). */
class HeadlineTest {
    private val ok = BackupFacts(
        seesPhotos = true, upload = null, running = false, pausedReason = "", sinceRun = 60_000, noFolders = false,
        autoFolders = false, pending = 0, pendingBytes = 0, failed = 0, lastError = null, mobileDataAllowed = false,
        onWifi = true, chargingOnly = false, charging = false, lastRunError = "", everBackedUp = true, checked = "2 minutes ago",
    )
    private val admin = Words(admin = true)
    private val member = Words(admin = false)

    private fun title(f: BackupFacts, w: Words = admin) = headlineOf(f, w).title

    @Test fun backedUp() {
        val h = headlineOf(ok, member)
        assertEquals("Backed up", h.title)
        assertEquals("Everything in your chosen folders is in Cloud. Checked 2 minutes ago.", h.detail)
        assertEquals(BackupHeadline.Tone.Good, h.tone)
    }

    @Test fun cantSeePhotos() = assertEquals("Cloudform can't see your photos", title(ok.copy(seesPhotos = false, running = true)))

    @Test fun uploading() {
        val h = headlineOf(ok.copy(upload = Upload(3, 10, 50, 100, hashing = false, checking = false, current = "IMG_1.jpg")), admin)
        assertEquals("Backing up 3 of 10", h.title)
        assertEquals(0.5f, h.progress!!, 0.001f)
        assertTrue(h.detail.startsWith("IMG_1.jpg · "))
    }

    @Test fun askingWhatItHasSaysPcOnlyToAnAdmin() {
        val f = ok.copy(upload = Upload(0, 0, 0, 0, hashing = false, checking = true, current = null))
        assertEquals("Asking your PC what it already has", headlineOf(f, admin).detail)
        assertEquals("Asking Cloud what it already has", headlineOf(f, member).detail)
    }

    @Test fun checking() = assertEquals("Checking for new photos", title(ok.copy(running = true)))
    @Test fun onlyPickedPhotos() {
        val h = headlineOf(ok.copy(partial = true), member)
        assertEquals("Only photos you picked back up", h.title)
        assertEquals(BackupHeadline.Tone.Problem, h.tone)
    }
    @Test fun paused() = assertEquals("Paused by your PC", title(ok.copy(pausedReason = "The drive is full.")))
    @Test fun stalled() = assertEquals("Backups have stalled", title(ok.copy(sinceRun = 4 * DAY)))
    @Test fun noFolders() = assertEquals("No phone folders chosen", title(ok.copy(noFolders = true)))
    @Test fun waitingForWifi() = assertEquals("Waiting for Wi-Fi", title(ok.copy(pending = 5, onWifi = false)))
    @Test fun mobileDataAllowed() = assertEquals("5 waiting to back up", title(ok.copy(pending = 5, onWifi = false, mobileDataAllowed = true)))
    @Test fun waitingForCharging() = assertEquals("Waiting for charging", title(ok.copy(pending = 5, chargingOnly = true)))
    @Test fun couldntBackUp() = assertEquals("Couldn't back up", title(ok.copy(pending = 5, lastRunError = "No network.")))
    @Test fun waiting() = assertEquals("5 waiting to back up", title(ok.copy(pending = 5)))
    @Test fun failed() = assertEquals("2 files couldn't back up", title(ok.copy(failed = 2)))
    @Test fun nothingYet() = assertEquals("Nothing to back up yet", title(ok.copy(noFolders = true, autoFolders = true)))
    @Test fun notYet() = assertEquals("Not backed up yet", title(ok.copy(everBackedUp = false)))
}
