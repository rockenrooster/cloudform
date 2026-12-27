package io.github.rockenrooster.cloudform.data

import org.junit.Assert.assertEquals
import org.junit.Test

/** Which phone folders someone is asked about: usual ones that came later and don't back up. */
class FolderLookTest {
    private val camera = Bucket("1", "Camera", "DCIM/Camera", 10, null)
    private val shots = Bucket("2", "Screenshots", "Pictures/Screenshots", 5, null)
    private val open = Bucket("3", "OpenCamera", "DCIM/OpenCamera", 3, null)
    private val whatsapp = Bucket("4", "WhatsApp Images", "Android/media/com.whatsapp/WhatsApp/Media/WhatsApp Images", 7, null)
    private val memes = Bucket("5", "Memes", "Pictures/Memes", 9, null)

    /** Looks one after the other, like the app's. */
    private class Phone(var chosen: Set<String>) {
        var known = emptySet<String>()
        var asked = emptySet<String>()
        private var first = true

        fun look(vararg all: Bucket): List<String> {
            val l = folderLook(all.toList(), chosen, known, asked, first)
            known = l.known
            asked = l.open
            first = false
            return l.found.map { it.name }
        }
    }

    @Test
    fun aCameraAppInstalledLaterIsFoundOnce() {
        val p = Phone(setOf("1", "2"))
        assertEquals(emptyList<String>(), p.look(camera, shots))
        assertEquals(listOf("OpenCamera"), p.look(camera, shots, open))
        assertEquals("said once", emptyList<String>(), p.look(camera, shots, open))
        assertEquals("asked until it's decided", setOf("3"), p.asked)
    }

    @Test
    fun backedUpOrLeftOutEndsTheMatter() {
        val p = Phone(setOf("1"))
        p.look(camera)
        assertEquals(listOf("OpenCamera", "WhatsApp Images"), p.look(camera, open, whatsapp))
        p.chosen += "3" // Back it up
        p.asked -= "4" // Leave it out
        assertEquals(emptyList<String>(), p.look(camera, open, whatsapp))
        assertEquals(emptySet<String>(), p.asked)
        // Also when it was away meanwhile (WhatsApp set up again, a card taken out).
        p.look(camera)
        assertEquals(emptyList<String>(), p.look(camera, open, whatsapp))
        assertEquals(emptySet<String>(), p.asked)
    }

    @Test
    fun otherFoldersAreNobodysBusiness() {
        val p = Phone(setOf("1"))
        p.look(camera)
        assertEquals(emptyList<String>(), p.look(camera, memes))
        assertEquals(emptySet<String>(), p.asked)
    }

    @Test
    fun whatWasThereBeforeIsAskedAboutButNotCalledNew() {
        val p = Phone(setOf("1"))
        assertEquals(emptyList<String>(), p.look(camera, shots, open))
        assertEquals(setOf("2", "3"), p.asked)
    }

    @Test
    fun aFolderThatIsGoneIsNotAskedAbout() {
        val p = Phone(setOf("1"))
        p.look(camera)
        p.look(camera, open)
        p.look(camera)
        assertEquals(emptySet<String>(), p.asked)
    }

    @Test
    fun thePhonesFirstPhotosComeAfterSetUp() {
        // Set up with no photos: the camera's folder is taken when it appears; screenshots come later still.
        val p = Phone(emptySet())
        p.look()
        p.chosen = setOf("1")
        p.look(camera)
        assertEquals(listOf("Screenshots"), p.look(camera, shots))
    }

    @Test
    fun whoeverBacksUpNothingIsNotAsked() {
        val p = Phone(emptySet())
        p.look(camera)
        assertEquals(emptyList<String>(), p.look(camera, shots))
        assertEquals(emptySet<String>(), p.asked)
        p.chosen = setOf("1") // The picker showed them all: screenshots were left out.
        assertEquals(emptyList<String>(), p.look(camera, shots))
        assertEquals(emptySet<String>(), p.asked)
    }
}
