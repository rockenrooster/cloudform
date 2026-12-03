package io.github.rockenrooster.cloudform.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** What a kept-backed-up folder queues: new and changed files, never one already on the list. */
class PhoneFoldersTest {
    private fun file(id: String, size: Long = 10, modified: Long = 100) = PhoneFolders.Doc(id, "$id.txt", false, size, modified, "text/plain")

    @Test
    fun aNewFileGoes() {
        assertTrue(PhoneFolders.shouldQueue(file("a"), sent = emptyMap(), waiting = emptySet()))
    }

    @Test
    fun aFileSentAsItIsStays() {
        assertFalse(PhoneFolders.shouldQueue(file("a"), sent = mapOf("a" to "10:100"), waiting = emptySet()))
    }

    @Test
    fun aChangedFileGoesAgain() {
        assertTrue(PhoneFolders.shouldQueue(file("a", size = 11), sent = mapOf("a" to "10:100"), waiting = emptySet()))
        assertTrue(PhoneFolders.shouldQueue(file("a", modified = 101), sent = mapOf("a" to "10:100"), waiting = emptySet()))
    }

    @Test
    fun aFileAlreadyOnTheListIsNotQueuedTwice() {
        assertFalse(PhoneFolders.shouldQueue(file("a"), sent = emptyMap(), waiting = setOf("a")))
    }

    @Test
    fun aCancelledFileGoesWithTheNextPass() {
        // Cancelled: off the list and never marked sent, so the next pass queues it again.
        assertTrue(PhoneFolders.shouldQueue(file("a"), sent = emptyMap(), waiting = emptySet()))
    }

    @Test
    fun foldersAreWalkedNotQueued() {
        val dir = PhoneFolders.Doc("d", "Photos", true, 0, 0, "vnd.android.document/directory")
        assertFalse(PhoneFolders.shouldQueue(dir, sent = emptyMap(), waiting = emptySet()))
    }

    @Test
    fun theStampIsSizeAndTime() {
        assertEquals("10:100", PhoneFolders.stamp(file("a")))
    }
}
