package io.github.rockenrooster.cloudform.ui.search

import org.junit.Assert.assertEquals
import org.junit.Test

/** What stands above a search's photos: a count, or that they aren't all. */
class FoundTextTest {
    @Test
    fun allOfThemAreCounted() {
        assertEquals("1 photo or video found", foundText(1, 1, more = false))
        assertEquals("499 photos and videos found", foundText(499, 499, more = false))
        assertEquals("12 of 499 found", foundText(12, 499, more = false))
    }

    @Test
    fun onlyTheNewestAreNotCalledAll() {
        assertEquals("The newest 500 are shown. Add a word or a date to find older ones.", foundText(500, 500, more = true))
        assertEquals("12 of the newest 500. Add a word or a date to find older ones.", foundText(12, 500, more = true))
    }
}
