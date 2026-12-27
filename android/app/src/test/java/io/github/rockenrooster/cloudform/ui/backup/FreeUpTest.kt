package io.github.rockenrooster.cloudform.ui.backup

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Thousands of photos are freed in parts, and what's said afterwards is what happened. */
class FreeUpTest {
    @Test
    fun aPartHoldsSoManyFilesAndBytes() {
        assertEquals(emptyList<List<Int>>(), emptyList<Int>().inPortions(3))
        assertEquals(listOf(listOf(1, 2, 3), listOf(4, 5, 6), listOf(7)), (1..7).toList().inPortions(3))
        // At most 10 bytes together; the one of 25 goes alone, and what follows starts anew.
        val sizes = listOf(4L, 4L, 4L, 25L, 9L, 1L, 1L)
        assertEquals(listOf(listOf(4L, 4L), listOf(4L), listOf(25L), listOf(9L, 1L), listOf(1L)), sizes.inPortions(100, 10) { it })
    }

    @Test
    fun everyFileIsInOnePartInOrder() {
        val all = (0 until 6_000).toList()
        val parts = all.inPortions(200, 1_000_000_000) { if (it % 50 == 0) 700_000_000 else 4_000_000 }
        assertEquals(all, parts.flatten())
        assertTrue(parts.all { p -> p.size in 1..200 })
    }

    @Test
    fun whatHappenedIsSaid() {
        assertEquals("Nothing was deleted.", freedText(0, all = false, kept = 0))
        assertEquals("Freed 2.0 MB on this phone. Cloud keeps its copies.", freedText(2_000_000, all = true, kept = 0))
        assertEquals("Freed 2.0 MB on this phone. Cloud keeps its copies. The rest is still here.", freedText(2_000_000, all = false, kept = 0))
        assertEquals(
            "Freed 2.0 MB on this phone. Cloud keeps its copies. 1 file couldn't be confirmed in Cloud, so it stays on this phone.",
            freedText(2_000_000, all = true, kept = 1),
        )
    }
}
