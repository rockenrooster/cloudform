package io.github.rockenrooster.cloudform.data

import io.github.rockenrooster.cloudform.data.FileUploads.State
import org.junit.Assert.assertEquals
import org.junit.Test

/** What the upload list knows of a kept-backed-up folder's files: which still have to go, and which went. */
class FileUploadsTest {
    private fun item(doc: String?, state: State, folder: String = "tree", stamp: String = "10:100") = FileUploads.Item(
        "$doc-$state-$stamp", "content://docs/$doc", "$doc.txt", 10, 1, "Docs",
        state = state, origin = doc?.let { FileUploads.Origin(folder, it, stamp) },
    )

    @Test
    fun waitingSendingAndFailedStillHaveToGo() {
        val f = FileUploads.folderFiles(listOf(item("a", State.Queued), item("b", State.Sending), item("c", State.Failed), item("d", State.Done)), "tree")
        assertEquals(setOf("a", "b", "c"), f.waiting)
        assertEquals(setOf(FileUploads.Went("d", "10:100", 1, "Docs")), f.sent)
    }

    @Test
    fun onlyTheFoldersOwnFilesCount() {
        // Another folder's files, and files picked by hand (no folder), say nothing about this one.
        val f = FileUploads.folderFiles(listOf(item("a", State.Queued, folder = "other"), item("b", State.Done, folder = "other"), item(null, State.Done)), "tree")
        assertEquals(emptySet<String>(), f.waiting)
        assertEquals(emptySet<FileUploads.Went>(), f.sent)
    }

    @Test
    fun aFileSentAndChangedAndQueuedAgainIsBoth() {
        val f = FileUploads.folderFiles(listOf(item("a", State.Done), item("a", State.Queued, stamp = "11:200")), "tree")
        assertEquals(setOf("a"), f.waiting)
        assertEquals(setOf(FileUploads.Went("a", "10:100", 1, "Docs")), f.sent)
    }
}
