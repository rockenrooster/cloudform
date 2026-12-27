package io.github.rockenrooster.cloudform.data

import io.github.rockenrooster.cloudform.data.FileUploads.State
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

/**
 * What the upload list knows of a kept-backed-up folder's files: which still have to go, which went,
 * and which wait to go somewhere the folder doesn't back up to any more.
 */
class FileUploadsTest {
    private fun item(doc: String?, state: State, folder: String = "tree", stamp: String = "10:100", lib: Long = 1, dir: String = "Docs") = FileUploads.Item(
        "$doc-$state-$stamp", "content://docs/$doc", "$doc.txt", 10, lib, dir,
        state = state, origin = doc?.let { FileUploads.Origin(folder, it, stamp) },
    )

    @Test
    fun waitingSendingAndFailedStillHaveToGo() {
        val f = FileUploads.folderFiles(listOf(item("a", State.Queued), item("b", State.Sending), item("c", State.Failed), item("d", State.Done)), "tree", 1, "Docs")
        assertEquals(setOf("a", "b", "c"), f.waiting)
        assertEquals(setOf(FileUploads.Went("d", "10:100", 1, "Docs")), f.sent)
    }

    @Test
    fun onlyTheFoldersOwnFilesCount() {
        // Another folder's files, and files picked by hand (no folder), say nothing about this one.
        val f = FileUploads.folderFiles(listOf(item("a", State.Queued, folder = "other"), item("b", State.Done, folder = "other"), item(null, State.Done)), "tree", 1, "Docs")
        assertEquals(emptySet<String>(), f.waiting)
        assertEquals(emptySet<FileUploads.Went>(), f.sent)
    }

    @Test
    fun aFileGoesIntoItsFolderAndTheFoldersInIt() {
        assertTrue(FileUploads.goesInto(item("a", State.Queued), 1, "Docs"))
        assertTrue(FileUploads.goesInto(item("a", State.Queued, dir = "Docs/Taxes"), 1, "Docs"))
        assertTrue(FileUploads.goesInto(item("a", State.Queued), 1, ""))
        assertFalse(FileUploads.goesInto(item("a", State.Queued, dir = "Docs2"), 1, "Docs"))
        assertFalse(FileUploads.goesInto(item("a", State.Queued), 2, "Docs"))
    }

    @Test
    fun filesWaitingForTheOldPlaceGoToTheNewOne() {
        // The folder backed up into Docs; now it backs up into Papers. The one being sent finishes
        // where it was going, and what went stays on the list as it went.
        val items = listOf(
            item("queued", State.Queued), item("failed", State.Failed), item("sending", State.Sending), item("done", State.Done),
            item("there", State.Queued, dir = "Papers/Sub"), item("other", State.Queued, folder = "other"), item(null, State.Queued),
        )
        assertEquals(listOf("queued", "failed"), FileUploads.misplaced(items, "tree", 1, "Papers").map { it.origin?.doc })
    }

    @Test
    fun aFileBeingSentToTheOldPlaceGoesToTheNewOneToo() {
        // The folder backs up into Papers now: the file going to Docs finishes there, and goes again.
        val f = FileUploads.folderFiles(listOf(item("a", State.Sending), item("b", State.Sending, dir = "Papers")), "tree", 1, "Papers")
        assertEquals(setOf("b"), f.waiting)
    }

    @Test
    fun aFileSentAndChangedAndQueuedAgainIsBoth() {
        val f = FileUploads.folderFiles(listOf(item("a", State.Done), item("a", State.Queued, stamp = "11:200")), "tree", 1, "Docs")
        assertEquals(setOf("a"), f.waiting)
        assertEquals(setOf(FileUploads.Went("a", "10:100", 1, "Docs")), f.sent)
    }

    @Test
    fun theListIsReadOnceAndNobodyGoesOnWithoutIt() {
        val once = Once()
        val reads = AtomicInteger()
        var list = emptyList<String>()
        val seen = ConcurrentLinkedQueue<List<String>>()
        val go = CountDownLatch(1)
        val all = List(8) {
            thread {
                go.await()
                once.run {
                    reads.incrementAndGet()
                    Thread.sleep(50)
                    list = listOf("a", "b")
                }
                seen += list
            }
        }
        go.countDown()
        all.forEach { it.join() }
        assertEquals(1, reads.get())
        assertEquals(List(8) { listOf("a", "b") }, seen.toList())
    }
}
