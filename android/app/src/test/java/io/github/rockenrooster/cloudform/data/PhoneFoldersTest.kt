package io.github.rockenrooster.cloudform.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** What a kept-backed-up folder queues: new and changed files, never one on the list already or sent as it is. */
class PhoneFoldersTest {
    private fun file(id: String, size: Long = 10, modified: Long = 100) = PhoneFolders.Doc(id, "$id.txt", false, size, modified, "text/plain")

    private fun listed(waiting: Set<String> = emptySet(), sent: Set<FileUploads.Went> = emptySet()) = FileUploads.FolderFiles(waiting, sent)

    private fun went(doc: String, stamp: String = "10:100", lib: Long = 1, dir: String = "Docs") = FileUploads.Went(doc, stamp, lib, dir)

    /** Whether [d] goes up now, into Docs of library 1. */
    private fun goes(d: PhoneFolders.Doc, sent: Map<String, String> = emptyMap(), listed: FileUploads.FolderFiles = listed()) =
        PhoneFolders.shouldQueue(d, sent, listed, lib = 1, dir = "Docs")

    @Test
    fun aNewFileGoes() {
        assertTrue(goes(file("a")))
    }

    @Test
    fun aFileSentAsItIsStays() {
        assertFalse(goes(file("a"), sent = mapOf("a" to "10:100")))
    }

    @Test
    fun aChangedFileGoesAgain() {
        assertTrue(goes(file("a", size = 11), sent = mapOf("a" to "10:100")))
        assertTrue(goes(file("a", modified = 101), sent = mapOf("a" to "10:100")))
    }

    @Test
    fun aFileAlreadyOnTheListIsNotQueuedTwice() {
        assertFalse(goes(file("a"), listed = listed(waiting = setOf("a"))))
    }

    @Test
    fun aCancelledFileGoesWithTheNextPass() {
        // Cancelled: off the list and never marked sent, so the next pass queues it again.
        assertTrue(goes(file("a")))
    }

    @Test
    fun aFileTheListShowsAsSentIsNotSentAgain() {
        // It arrived, and its folder's record doesn't have it yet (it's written in batches): the list knows.
        assertFalse(goes(file("a"), listed = listed(sent = setOf(went("a")))))
    }

    @Test
    fun aFileChangedSinceTheListSentItGoesAgain() {
        assertTrue(goes(file("a", size = 11), listed = listed(sent = setOf(went("a")))))
    }

    @Test
    fun anOlderSendStillOnTheListDoesntSendTheNewerOneAgain() {
        // Sent, changed, sent again: the list still shows the first time, the record has the second.
        assertFalse(goes(file("a", size = 11), sent = mapOf("a" to "11:100"), listed = listed(sent = setOf(went("a")))))
    }

    @Test
    fun aFileTheListSentSomewhereElseGoesToTheNewPlace() {
        // The folder backs up to another place now: what went to the old one says nothing about this one.
        assertTrue(goes(file("a"), listed = listed(sent = setOf(went("a", dir = "Old")))))
        assertTrue(goes(file("a"), listed = listed(sent = setOf(went("a", lib = 2)))))
    }

    @Test
    fun foldersAreWalkedNotQueued() {
        val dir = PhoneFolders.Doc("d", "Photos", true, 0, 0, "vnd.android.document/directory")
        assertFalse(goes(dir))
    }

    private fun picked(lib: Long?, dir: String = "Docs", uri: String = "tree") = PhoneFolders.Picked(uri, "Docs", lib, "Family files", dir)

    @Test
    fun theRecordStaysOnlyForTheSamePlace() {
        assertTrue(PhoneFolders.samePlace(picked(1), 1, "Docs"))
        // Somewhere else, stopped, or kept backed up for the first time: the record starts over.
        assertFalse(PhoneFolders.samePlace(picked(1), 1, "Papers"))
        assertFalse(PhoneFolders.samePlace(picked(1), 2, "Docs"))
        assertFalse(PhoneFolders.samePlace(picked(1), null, ""))
        assertFalse(PhoneFolders.samePlace(picked(null, ""), 1, "Docs"))
        assertFalse(PhoneFolders.samePlace(null, 1, "Docs"))
    }

    @Test
    fun onlyFilesThatWentWhereTheirFolderBacksUpNowCountAsSent() {
        fun done(doc: String, lib: Long = 1, dir: String = "Docs", folder: String = "tree") = FileUploads.Item(
            doc, "content://docs/$doc", "$doc.txt", 10, lib, dir, state = FileUploads.State.Done, origin = FileUploads.Origin(folder, doc, "10:100"),
        )
        val folders = listOf(picked(1), picked(null, "", uri = "stopped"))
        val sent = PhoneFolders.sentHere(
            listOf(done("here"), done("sub", dir = "Docs/Taxes"), done("old", dir = "Old"), done("lib2", lib = 2), done("stopped", folder = "stopped"), done("gone", folder = "gone")),
            folders,
        )
        assertEquals(listOf("here", "sub"), sent.map { it.doc })
    }

    @Test
    fun theStampIsSizeAndTime() {
        assertEquals("10:100", PhoneFolders.stamp(file("a")))
    }
}
